#!/usr/bin/env python3
"""Regression tests for the native enrollment review and credential boundary."""

import argparse
from datetime import datetime, timedelta, timezone
import hashlib
import io
import json
import os
from pathlib import Path
from types import SimpleNamespace
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "full"))
import enroll
import recovery

TIME = datetime(2026, 12, 4, 12, tzinfo=timezone.utc)
VERSION = "v1.37.2+k3s1"
PLAN = {
    "schema": 1, "cluster_id": "cluster-id", "server": "https://192.168.10.2:6443",
    "server_node": "server", "ca_hash": "a" * 64, "node": "worker", "address": "192.168.10.3",
    "k3s_version": VERSION, "k3s_sha256": "b" * 64, "nonce": "abc123",
    "reviewed_at": TIME.isoformat(), "ticket_ttl_minutes": 20,
}
TICKET = {"plan": PLAN, "token": "K10" + "a" * 64 + "::abc123." + "c" * 16,
          "expires_at": (TIME + timedelta(minutes=20)).isoformat()}


def member(*, name="worker", ip="192.168.10.3", labels=None, uid="node-uid"):
    return {
        "metadata": {"name": name, "labels": labels or {}, "uid": uid,
                     "creationTimestamp": "2026-12-04T12:01:00Z"},
        "status": {"addresses": [{"type": "InternalIP", "address": ip}],
                   "conditions": [{"type": "Ready", "status": "True"}],
                   "nodeInfo": {"kubeletVersion": VERSION}},
    }


class EnrollmentTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name)
        self.receipts = self.directory / "receipts"
        self.receipts.mkdir()
        self.journal = self.receipts / "worker.json"
        self.ticket = self.directory / "join.json"
        self.identifier = enroll.plan_id(PLAN)
        self.args = argparse.Namespace(ticket=self.ticket, confirm="enroll:" + self.identifier)
        self.saved = {"plan": PLAN, "phase": "issued", "expires_at": TICKET["expires_at"],
                      "ticket_sha256": hashlib.sha256(enroll.encoded(TICKET)).hexdigest()}
        # Exercise file modes under the unprivileged CI account.
        original_fstat = os.fstat

        def rooted(fd):
            entry = original_fstat(fd)
            return SimpleNamespace(st_mode=entry.st_mode, st_uid=0)

        for change in (
            patch.object(enroll, "secure_parent"),
            patch.object(enroll.os, "fstat", side_effect=rooted),
            patch.object(enroll, "now", return_value=TIME + timedelta(minutes=1)),
            patch("sys.stdout", new_callable=io.StringIO),
        ):
            change.start()
            self.addCleanup(change.stop)

    def write(self, path, document):
        path.write_bytes(enroll.encoded(document))
        path.chmod(0o600)

    def test_bad_confirmation_and_duplicate_ip_do_not_issue(self):
        with patch.object(enroll, "kubectl") as kubectl:
            with self.assertRaisesRegex(ValueError, "exact reviewed"):
                enroll.issue(argparse.Namespace(confirm="wrong"), PLAN, TIME, [], self.journal)
            with self.assertRaisesRegex(ValueError, "already belongs"):
                enroll.issue(self.args, PLAN, TIME, [member(name="other")], self.journal)
            kubectl.assert_not_called()
        self.assertFalse(self.ticket.exists())
        self.assertFalse(self.journal.exists())

    def test_retries_issue_after_interruption_before_journal(self):
        self.write(self.ticket, TICKET)
        observed = []

        def observe(plan, ticket):
            receipt = json.loads(self.journal.read_text())
            self.assertNotIn(TICKET["token"], self.journal.read_text())
            self.assertEqual(receipt["phase"], "issued")
            observed.append((plan, ticket))

        with patch.object(enroll, "live_secret", return_value=None), patch.object(enroll, "create_token", observe):
            enroll.issue(self.args, PLAN, TIME, [], self.journal)
        self.assertEqual(observed, [(PLAN, TICKET)])
        self.assertNotIn(TICKET["token"], sys.stdout.getvalue())

    def test_api_receives_only_agent_bootstrap_material_on_stdin(self):
        with patch.object(enroll, "kubectl") as kubectl:
            enroll.create_token(PLAN, TICKET)
        args, kwargs = kubectl.call_args
        self.assertEqual(args, ("create", "-f", "-", "-o", "name"))
        secret = kwargs["payload"]
        self.assertEqual(secret["type"], "bootstrap.kubernetes.io/token")
        self.assertEqual(secret["stringData"]["expiration"], "2026-12-04T12:20:00Z")
        self.assertEqual(secret["stringData"]["usage-bootstrap-authentication"], "true")
        self.assertNotIn("auth-extra-groups", secret["stringData"])

    def test_verify_rejects_wrong_ip_control_plane_and_changed_uid(self):
        self.write(self.journal, self.saved)
        args = argparse.Namespace(action="verify")
        with patch.object(enroll, "revoke_token") as revoke:
            for node in [member(ip="192.168.10.9"), member(labels={"node-role.kubernetes.io/etcd": ""})]:
                with self.assertRaisesRegex(ValueError, "expected address and version"):
                    enroll.finish(args, PLAN, [node], self.journal)
            revoke.assert_not_called()
            enroll.finish(args, PLAN, [member()], self.journal)
            revoke.assert_called_once_with(PLAN)
            with self.assertRaisesRegex(ValueError, "identity changed"):
                enroll.finish(args, PLAN, [member(uid="replaced")], self.journal)

    def test_cancel_rechecks_membership_then_prevents_replaying_plan(self):
        self.write(self.journal, self.saved)
        args = argparse.Namespace(action="cancel", confirm="cancel:" + self.identifier)
        with patch.object(enroll, "revoke_token"), patch.object(enroll, "nodes", side_effect=[[member()], []]):
            with self.assertRaisesRegex(ValueError, "appeared during retirement"):
                enroll.finish(args, PLAN, [], self.journal)
            self.assertTrue(self.journal.is_file())
            enroll.finish(args, PLAN, [], self.journal)
            enroll.finish(args, PLAN, [], self.journal)
        self.assertFalse(self.journal.exists())
        with self.assertRaisesRegex(ValueError, "been retired"):
            enroll.issue(self.args, PLAN, TIME, [], self.journal)

    def test_expired_ticket_never_starts_install(self):
        self.write(self.ticket, TICKET)
        with patch.object(enroll, "now", return_value=TIME + timedelta(minutes=20)), \
                patch.object(enroll, "install_once") as install:
            with self.assertRaisesRegex(ValueError, "expired"):
                enroll.join(argparse.Namespace(ticket=self.ticket, plan_id=self.identifier),
                            {VERSION: (None, "b" * 64)})
            install.assert_not_called()

    def test_worker_artifact_is_rehashed_before_publication(self):
        artifact = self.directory / "k3s-artifact"
        installed = self.directory / "k3s"
        artifact.write_bytes(b"fixture k3s")
        with self.assertRaisesRegex(ValueError, "does not match the reviewed pin"):
            enroll.install_once(installed, 0o755, artifact=(artifact, "0" * 64))
        self.assertFalse(installed.exists())
        enroll.install_once(installed, 0o755, artifact=(artifact, enroll.digest(artifact)))
        self.assertEqual(installed.read_bytes(), artifact.read_bytes())
        self.assertEqual(installed.stat().st_mode & 0o777, 0o755)

    def test_public_ticket_permissions_are_rejected(self):
        self.write(self.ticket, TICKET)
        self.ticket.chmod(0o644)
        with self.assertRaisesRegex(ValueError, "mode 0600"):
            enroll.read_private(self.ticket)

    def test_issued_and_verified_workers_block_cold_maintenance(self):
        for phase in ("issued", "verified"):
            self.write(self.journal, {**self.saved, "phase": phase})
            with patch.object(recovery, "NATIVE_ENROLLMENTS", self.receipts), \
                    patch.object(recovery, "command") as command:
                with self.assertRaisesRegex(ValueError, "requires a single node"):
                    recovery.offline_source()
                command.assert_not_called()


if __name__ == "__main__":
    unittest.main()
