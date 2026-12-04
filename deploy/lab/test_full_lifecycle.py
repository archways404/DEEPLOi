"""Filesystem boundaries and resume behavior of native Full operations."""

from pathlib import Path
import copy
import stat
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "full"))
import lifecycle


METADATA = {
    "cluster_id": "managed-cluster",
    "node_name": "native-node",
    "advertise_address": "192.168.1.30",
    "created_at": "2026-12-04T20:00:00+00:00",
}
IDENTITY = {"k3s_version": "v1.37.2+k3s1", "k3s_sha256": "a" * 64}
HOST = {"boot_id": "test-boot"}


class LifecycleTests(unittest.TestCase):
    def plan(self, action, files):
        return lifecycle.build_plan(action, METADATA, "c" * 64, IDENTITY, HOST, files)

    def test_confirmed_repair_replaces_damaged_file_and_resumes(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary).resolve() / "native-config"
            path.write_bytes(b"damaged")
            files = {path: (b"reviewed content", 0o600)}
            plan = self.plan("repair", files)
            lifecycle.validate_plan(plan, files)
            change = plan["changes"][0]
            lifecycle.replace_component(path, *files[path], change)
            lifecycle.replace_component(path, *files[path], change)
            self.assertEqual(path.read_bytes(), b"reviewed content")
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)
            self.assertEqual(Path(change["retain_at"]).read_bytes(), b"damaged")

    def test_repair_refuses_file_drift_and_symlinks(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            path = root / "native-config"
            path.write_bytes(b"reviewed damaged file")
            files = {path: (b"replacement", 0o600)}
            plan = self.plan("repair", files)
            path.write_bytes(b"unexpected change")
            with self.assertRaisesRegex(ValueError, "changed after review"):
                lifecycle.replace_component(path, *files[path], plan["changes"][0])
            self.assertEqual(path.read_bytes(), b"unexpected change")
            link = root / "linked-config"
            link.symlink_to(path)
            with self.assertRaisesRegex(ValueError, "symbolic links"):
                self.plan("repair", {link: (b"replacement", 0o600)})

    def test_uninstall_retains_data_and_resumes_without_touching_siblings(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            path = root / "native-storage"
            path.mkdir()
            (path / "marker").write_bytes(b"PVC data")
            sibling = root / "unrelated-kubernetes"
            sibling.mkdir()
            (sibling / "marker").write_bytes(b"other data")
            with patch.object(lifecycle, "RETIRE", {path: "directory"}):
                plan = self.plan("uninstall", {})
                lifecycle.validate_plan(plan, {})
                change = plan["changes"][0]
                lifecycle.retire_component(path, "directory", change)
                lifecycle.retire_component(path, "directory", change)
                self.assertFalse(path.exists())
                self.assertEqual((Path(change["retain_at"]) / "marker").read_bytes(), b"PVC data")
                self.assertEqual((sibling / "marker").read_bytes(), b"other data")

    def test_resume_rejects_an_off_plan_retention_path(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary).resolve() / "native-unit"
            path.write_bytes(b"binary")
            with patch.object(lifecycle, "RETIRE", {path: "file"}):
                plan = copy.deepcopy(self.plan("uninstall", {}))
                plan["changes"][0]["retain_at"] = str(path.with_name("elsewhere"))
                plan["confirmation"] = lifecycle.plan_confirmation(plan)
                with self.assertRaisesRegex(ValueError, "outside the native plan"):
                    lifecycle.validate_plan(plan, {})


if __name__ == "__main__":
    unittest.main()
