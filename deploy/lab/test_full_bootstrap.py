import contextlib
import io
import subprocess
import unittest
from unittest.mock import patch

from verify_full_bootstrap import verify_service_restarts


class FullRestartTests(unittest.TestCase):
    def setUp(self):
        self.cluster_id = "1b1581af-d526-4a81-900a-25a885836c17"
        self.origin = "http://127.0.0.1:8080"
        self.running = True
        self.commands = []
        self.listener_pid = 42
        self.offline_owner = True

    def request(self, path, body=None, timeout=None):
        if path == "/clusters":
            return {"items": [{"id": self.cluster_id, "ownership_class": "managed"}]}
        if path == "/auth/me":
            return {"user": {"username": "owner" if self.running or self.offline_owner else "missing"}}
        if path == f"/clusters/{self.cluster_id}/test":
            return {"reachable": self.running}
        raise AssertionError(path)

    def subprocess(self, args, **kwargs):
        if args == ["systemd-detect-virt", "--container"]:
            return subprocess.CompletedProcess(args, 1)
        if args[0] == "ss":
            return subprocess.CompletedProcess(args, 0, stdout=f"127.0.0.1:8080 users:((deplj,pid={self.listener_pid},fd=3))")
        if args[1] == "show":
            return subprocess.CompletedProcess(args, 0, stdout="42\n")
        self.commands.append(args[1:])
        if args[1] == "stop":
            self.running = False
        elif args[1] == "start":
            self.running = True
        return subprocess.CompletedProcess(args, 0)

    def verify(self):
        with patch("verify_full_bootstrap.os.geteuid", return_value=0), patch(
            "verify_full_bootstrap.subprocess.run", side_effect=self.subprocess
        ), contextlib.redirect_stdout(io.StringIO()):
            return verify_service_restarts(self, self.cluster_id, "owner")

    def test_restart_reuses_managed_registration(self):
        self.assertEqual(self.verify(), 0)
        self.assertEqual(self.commands, [
            ["restart", "deplj.service"], ["stop", "k3s.service"], ["start", "--no-block", "k3s.service"],
        ])

    def test_restarts_k3s_when_offline_check_fails(self):
        self.offline_owner = False
        with self.assertRaisesRegex(RuntimeError, "lost its owner session"):
            self.verify()
        self.assertTrue(self.running)
        self.assertEqual(self.commands[-1], ["start", "--no-block", "k3s.service"])

    def test_rejects_an_origin_owned_by_a_different_process(self):
        self.listener_pid = 99
        with self.assertRaisesRegex(RuntimeError, "origin must be served by this host"):
            self.verify()
        self.assertEqual(self.commands, [])
