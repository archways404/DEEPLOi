"""Review and interrupted-rollback checks for native Full maintenance."""

from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "full"))
import maintain


PREVIOUS = {"k3s_version": "v1.37.2+k3s1", "k3s_sha256": "a" * 64}
UPGRADE = {"k3s_version": "v1.37.3+k3s1", "k3s_sha256": "b" * 64}
METADATA = {
    "cluster_id": "managed-cluster",
    "node_name": "native-node",
    "advertise_address": "192.168.1.30",
    "created_at": "2026-12-04T20:00:00+00:00",
    "boot_id": "backup-boot",
}
HOST = {"boot_id": "backup-boot"}


class MaintenanceTests(unittest.TestCase):
    def plan(self, action, archive="c" * 64, current=PREVIOUS, host=HOST, journal=None):
        return maintain.transition_plan(action, METADATA, archive, PREVIOUS, UPGRADE, current, host, journal)

    def test_review_binds_confirmation_to_archive_and_action(self):
        checkpoint, upgrade = self.plan("upgrade")
        self.assertNotEqual(upgrade["confirmation"], self.plan("upgrade", archive="d" * 64)[1]["confirmation"])
        journal = {"phase": "upgraded", "checkpoint": checkpoint}
        _, rollback = self.plan("rollback", current=UPGRADE, journal=journal)
        self.assertTrue(rollback["confirmation"].startswith("rollback:"))
        self.assertNotEqual(upgrade["confirmation"], rollback["confirmation"])
        with self.assertRaisesRegex(ValueError, "exact checkpoint"):
            self.plan("rollback", archive="d" * 64, current=UPGRADE, journal=journal)

    def test_upgrade_requires_current_boot_and_original_version(self):
        with self.assertRaisesRegex(ValueError, "cold maintenance window"):
            self.plan("upgrade", host={"boot_id": "new-boot"})
        with self.assertRaisesRegex(ValueError, "installed k3s version"):
            self.plan("upgrade", current=UPGRADE)
        with self.assertRaisesRegex(ValueError, "Complete its rollback"):
            self.plan("upgrade", journal={"phase": "upgrading"})

    def test_live_database_rejects_linked_sqlite_sidecars(self):
        with tempfile.TemporaryDirectory() as temporary:
            database = Path(temporary) / "deplj.db"
            database.touch()
            with patch.object(maintain, "DATABASE", database):
                maintain.check_live_database()
                database.with_name("deplj.db-wal").symlink_to(database)
                with self.assertRaisesRegex(ValueError, "regular SQLite sidecar"):
                    maintain.check_live_database()

    def test_rollback_resumes_after_preserving_live_state(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            data = root / "archive"
            (data / "storage").mkdir(parents=True)
            (data / "storage" / "marker").write_text("checkpoint")
            destination = root / "storage"
            saved = root / "storage.before-deplj-rollback-0123456789ab"
            saved.mkdir()
            (saved / "marker").write_text("after upgrade")
            journal = {"rollback_id": "0123456789ab", "paths": {
                "storage": {"existed": True, "complete": False},
            }}

            def local_command(command, *args):
                if command == "cp":
                    shutil.copytree(args[-2], args[-1])

            with patch.object(maintain, "RESTORE_PATHS", {"storage": destination}), \
                 patch.object(maintain, "save_journal"), patch.object(maintain, "command", local_command):
                maintain.rollback_paths(data, journal)
                maintain.rollback_paths(data, journal)

            self.assertTrue(journal["paths"]["storage"]["complete"])
            self.assertEqual((destination / "marker").read_text(), "checkpoint")
            self.assertEqual((saved / "marker").read_text(), "after upgrade")


if __name__ == "__main__":
    unittest.main()
