#!/usr/bin/env python3
"""Regression tests for the reviewed native worker removal boundary."""

from datetime import datetime, timedelta, timezone
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "full"))
import remove_worker as removal

TIME = datetime(2026, 12, 4, 12, tzinfo=timezone.utc)
POD = {"namespace": "apps", "name": "web", "uid": "pod-uid"}
PLAN = {"node": "worker", "node_uid": "worker-uid", "workloads": [POD], "blockers": [],
        "reviewed_at": TIME.isoformat()}
JOURNAL = Path("/journal/worker.json")
RETIRED = Path("/journal/worker.retired")


def node(*, name="worker", uid="worker-uid", ready=False, cordoned=True):
    return {
        "metadata": {"name": name, "uid": uid, "resourceVersion": "19",
                     "labels": {"kubernetes.io/hostname": name}},
        "spec": {"unschedulable": cordoned},
        "status": {"conditions": [{"type": "Ready", "status": "True" if ready else "Unknown"}]},
    }


def saved(phase="drained"):
    return {"node_uid": PLAN["node_uid"], "removal": {"plan_id": removal.plan_id(PLAN), "phase": phase}}


class WorkerRemovalTests(unittest.TestCase):
    def test_worker_uid_must_match_enrollment(self):
        with patch.object(removal, "kubectl") as kubectl:
            with self.assertRaisesRegex(ValueError, "replaced"):
                removal.remove(node(uid="replacement"), saved(), JOURNAL, RETIRED, PLAN)
        kubectl.assert_not_called()

    def test_local_pv_is_blocked_unless_all_terms_exclude_worker(self):
        target = node()
        other = {"matchExpressions": [{"key": "kubernetes.io/hostname", "operator": "In", "values": ["server"]}]}
        uncertain = {"matchExpressions": [{"key": "pool", "operator": "In", "values": ["server"]}]}

        def volume(terms):
            return {"spec": {"hostPath": {"path": "/local-storage"},
                             "nodeAffinity": {"required": {"nodeSelectorTerms": terms}}}}

        self.assertTrue(removal.local_volume_elsewhere(volume([other]), target))
        self.assertFalse(removal.local_volume_elsewhere(volume([other, uncertain]), target))
        self.assertFalse(removal.local_volume_elsewhere(volume([]), target))

    def test_new_workload_fails_before_cordon(self):
        with patch.object(removal, "inspect", return_value=([{**POD, "uid": "different"}], [])), \
                patch.object(removal, "store_progress") as write, patch.object(removal, "cordon") as cordon:
            with self.assertRaisesRegex(ValueError, "new Pods"):
                removal.drain(node(ready=True, cordoned=False), saved(), JOURNAL, PLAN,
                              [node(name="server", uid="server-uid", ready=True, cordoned=False)])
        write.assert_not_called()
        cordon.assert_not_called()

    def test_eviction_is_uid_guarded_without_direct_pod_deletion(self):
        with patch.object(removal, "inspect", side_effect=[([POD], []), ([POD], []), ([], [])]), \
                patch.object(removal, "nodes", return_value=[node()]), \
                patch.object(removal, "attached_volumes", return_value=[]), \
                patch.object(removal, "store_progress") as write, patch.object(removal, "kubectl") as kubectl:
            result = removal.drain(node(), saved(), JOURNAL, PLAN,
                                   [node(name="server", uid="server-uid", ready=True, cordoned=False)])
        self.assertEqual(result["phase"], "drained")
        args, kwargs = kubectl.call_args
        self.assertEqual(args, ("create", "--raw", "/api/v1/namespaces/apps/pods/web/eviction", "-f", "-"))
        self.assertEqual(kwargs["payload"]["deleteOptions"]["preconditions"], {"uid": "pod-uid"})
        self.assertEqual([call.args[-1] for call in write.call_args_list], ["draining", "drained"])

    def test_drain_waits_for_volume_attachments_before_shutdown(self):
        with patch.object(removal, "inspect", return_value=([], [])), \
                patch.object(removal, "nodes", return_value=[node()]), \
                patch.object(removal, "attached_volumes", return_value=["csi-volume"]), \
                patch.object(removal, "store_progress") as write:
            result = removal.drain(node(), saved(), JOURNAL, PLAN,
                                   [node(name="server", uid="server-uid", ready=True, cordoned=False)])
        self.assertEqual(result["phase"], "draining")
        self.assertEqual(result["attached_volumes"], ["csi-volume"])
        self.assertEqual(write.call_args.args[-1], "draining")

    def test_refuses_ready_worker_or_recent_heartbeat(self):
        with patch.object(removal, "now", return_value=TIME), patch.object(removal, "kubectl") as kubectl:
            with self.assertRaisesRegex(ValueError, "stop and disable"):
                removal.remove(node(ready=True), saved(), JOURNAL, RETIRED, PLAN)
            kubectl.assert_not_called()
            kubectl.return_value = b'{"spec":{"renewTime":"2026-12-04T11:59:55Z"}}'
            with self.assertRaisesRegex(ValueError, "heartbeat is recent"):
                removal.remove(node(), saved(), JOURNAL, RETIRED, PLAN)
            self.assertEqual(kubectl.call_count, 1)

    def test_delete_uses_uid_and_version_and_only_then_retires(self):
        lease = removal.encoded({"spec": {"renewTime": (TIME - timedelta(seconds=90)).isoformat()}})
        with patch.object(removal, "now", return_value=TIME), \
                patch.object(removal, "inspect", return_value=([], [])), \
                patch.object(removal, "list_resources", return_value=[]), \
                patch.object(removal, "kubectl", side_effect=[lease, b"{}"]) as kubectl, \
                patch.object(removal, "nodes", return_value=[]), \
                patch.object(removal, "store_progress") as write, \
                patch.object(Path, "rename") as rename, patch.object(removal, "sync_directory"):
            result = removal.remove(node(), saved(), JOURNAL, RETIRED, PLAN)
        self.assertEqual(result["phase"], "removed")
        args, kwargs = kubectl.call_args
        self.assertEqual(args, ("delete", "--raw", "/api/v1/nodes/worker", "-f", "-"))
        self.assertEqual(kwargs["payload"]["preconditions"], {"uid": "worker-uid", "resourceVersion": "19"})
        self.assertEqual(write.call_args.args[-1], "deleting")
        rename.assert_called_once_with(RETIRED)

    def test_resume_only_when_deletion_was_journaled(self):
        with patch.object(removal, "nodes", return_value=[]), patch.object(removal, "kubectl") as kubectl, \
                patch.object(Path, "rename"), patch.object(removal, "sync_directory"):
            with self.assertRaisesRegex(ValueError, "outside this review"):
                removal.remove(None, saved(), JOURNAL, RETIRED, PLAN)
            result = removal.remove(None, saved("deleting"), JOURNAL, RETIRED, PLAN)
        self.assertEqual(result["phase"], "removed")
        kubectl.assert_not_called()


if __name__ == "__main__":
    unittest.main()
