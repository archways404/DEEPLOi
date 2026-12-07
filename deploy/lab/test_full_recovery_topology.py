"""Verify the recovery inventory treats incomplete topology as unsafe."""

import importlib.util
from pathlib import Path
import sys
import unittest

full = Path(__file__).resolve().parents[1] / "full"
sys.path.insert(0, str(full))
spec = importlib.util.spec_from_file_location("recovery_topology", full / "recovery-topology.py")
topology = importlib.util.module_from_spec(spec)
spec.loader.exec_module(topology)


def node(name, uid, address):
    return {
        "metadata": {"name": name, "uid": uid, "labels": {"kubernetes.io/hostname": name}},
        "status": {
            "addresses": [{"type": "InternalIP", "address": address}],
            "nodeInfo": {"kubeletVersion": "v1.37.2+k3s1"},
            "conditions": [{"type": "Ready", "status": "True"}],
        },
    }


class RecoveryTopologyTests(unittest.TestCase):
    def setUp(self):
        self.context = {
            "cluster_id": "cluster", "server": "https://192.0.2.10:6443", "server_node": "server",
            "ca_hash": "ca-pin", "k3s_version": "v1.37.2+k3s1", "k3s_sha256": "expected-pin",
        }
        self.server = node("server", "server-uid", "192.0.2.10")
        self.worker = node("worker", "worker-uid", "192.0.2.11")
        self.record = {
            "plan": {**self.context, "node": "worker", "address": "192.0.2.11", "nonce": "nonce"},
            "phase": "verified",
            "node_uid": "worker-uid",
        }

    def test_inventory_lists_verified_workers_and_possible_local_volume_nodes(self):
        local = {"metadata": {"name": "local"}, "spec": {
            "storageClassName": "local-path", "hostPath": {"path": "/private/path"},
            "claimRef": {"namespace": "app", "name": "data"},
            "nodeAffinity": {"required": {"nodeSelectorTerms": [{"matchExpressions": [{
                "key": "kubernetes.io/hostname", "operator": "In", "values": ["worker"],
            }]}]}},
        }}
        external = {"metadata": {"name": "external"}, "spec": {"csi": {"driver": "example.test"}}}
        state = topology.review(self.context, [self.server, self.worker], {"worker": self.record}, [local, external])
        self.assertTrue(state["single_node_cold_maintenance_blocked_by_topology"])
        self.assertEqual(state["other_nodes"][0]["enrollment"], "verified")
        self.assertEqual(state["persistent_volumes"][0]["recovery"], "storage_provider")
        self.assertEqual(state["persistent_volumes"][1]["possible_nodes"], ["worker"])
        self.assertEqual(state["persistent_volumes"][1]["claim"], "app/data")
        self.assertNotIn("/private/path", str(state))
        self.assertNotIn("ca-pin", str(state))
        self.assertNotIn("nonce", str(state))

    def test_missing_replaced_and_untracked_workers_block_single_node_maintenance(self):
        for members, records, wanted in [
            ([self.server], {"worker": self.record}, "missing"),
            ([self.server, {**self.worker, "metadata": {"name": "worker", "uid": "new-uid"}}],
             {"worker": self.record}, "identity_changed"),
            ([self.server, self.worker], {}, "untracked"),
        ]:
            with self.subTest(wanted=wanted):
                state = topology.review(self.context, members, records, [])
                self.assertTrue(state["single_node_cold_maintenance_blocked_by_topology"])
                self.assertEqual(state["other_nodes"][0]["enrollment"], wanted)
        state = topology.review(self.context, [self.server], {}, [])
        self.assertFalse(state["single_node_cold_maintenance_blocked_by_topology"])

    def test_ambiguous_volume_affinity_keeps_all_possible_nodes(self):
        volume = {"metadata": {"name": "ambiguous"}, "spec": {"local": {"path": "/data"}}}
        state = topology.review(self.context, [self.server, self.worker], {}, [volume])
        self.assertEqual(state["persistent_volumes"][0]["possible_nodes"], ["server", "worker"])


if __name__ == "__main__":
    unittest.main()
