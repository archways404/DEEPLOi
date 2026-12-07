"""Review and interrupted-upgrade recovery checks for native Full maintenance."""

from contextlib import closing
from pathlib import Path
import shutil
import sqlite3
import subprocess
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

    def test_rollback_rejects_a_checkpoint_from_before_credential_rotation(self):
        with tempfile.TemporaryDirectory() as temporary:
            checkpoint = Path(temporary) / "checkpoint.db"
            current = Path(temporary) / "current.db"
            with closing(sqlite3.connect(checkpoint)) as db, db:
                db.executescript("""
                    CREATE TABLE clusters (id TEXT, kubeconfig_secret_id TEXT);
                    CREATE TABLE secrets (id TEXT, nonce BLOB, ciphertext BLOB);
                    INSERT INTO clusters VALUES ('managed-cluster', 'credential');
                    INSERT INTO secrets VALUES ('credential', x'01', x'02');
                """)
            shutil.copyfile(checkpoint, current)
            with patch.object(maintain, "DATABASE", current):
                maintain.require_rollback_credential(checkpoint, "managed-cluster")
                with closing(sqlite3.connect(current)) as db, db:
                    db.execute("UPDATE secrets SET ciphertext = x'03'")
                with self.assertRaisesRegex(ValueError, "restore old token secrets"):
                    maintain.require_rollback_credential(checkpoint, "managed-cluster")

    def test_rollback_detects_revocation_even_when_vault_credential_did_not_change(self):
        with tempfile.TemporaryDirectory() as temporary:
            checkpoint = Path(temporary) / "checkpoint.db"
            current = Path(temporary) / "current.db"
            with closing(sqlite3.connect(checkpoint)) as db, db:
                db.executescript("""
                    CREATE TABLE clusters (id TEXT, kubeconfig_secret_id TEXT);
                    CREATE TABLE secrets (id TEXT, nonce BLOB, ciphertext BLOB);
                    CREATE TABLE managed_cluster_credential_rotations (
                        cluster_id TEXT, generation TEXT, previous_generation TEXT,
                        previous_fingerprint TEXT, plan_id TEXT, phase TEXT
                    );
                    INSERT INTO clusters VALUES ('managed-cluster', 'credential');
                    INSERT INTO secrets VALUES ('credential', x'01', x'02');
                    INSERT INTO managed_cluster_credential_rotations
                    VALUES ('managed-cluster', 'new', 'old', 'digest', 'plan', 'switched');
                """)
            shutil.copyfile(checkpoint, current)
            with closing(sqlite3.connect(current)) as db, db:
                db.execute("UPDATE managed_cluster_credential_rotations SET phase = 'completed'")
            with patch.object(maintain, "DATABASE", current):
                with self.assertRaisesRegex(ValueError, "restore old token secrets"):
                    maintain.require_rollback_credential(checkpoint, "managed-cluster")

    def test_version_change_waits_for_interrupted_native_lifecycle(self):
        with tempfile.TemporaryDirectory() as temporary:
            journal = Path(temporary) / "native-lifecycle.json"
            with patch.object(maintain, "NATIVE_LIFECYCLE_JOURNAL", journal):
                journal.write_text('{"schema": 1, "phase": "applying"}')
                with self.assertRaisesRegex(ValueError, "pending native repair or uninstall"):
                    maintain.require_no_pending_lifecycle()
                journal.write_text('{"schema": 1, "phase": "completed"}')
                maintain.require_no_pending_lifecycle()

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

    def test_interrupted_upgrade_rolls_back_using_the_persisted_checkpoint(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            journal_path = root / "transition.json"
            data = root / "archive"
            storage = root / "storage"
            storage.mkdir()
            (storage / "marker").write_text("interrupted state")
            (data / "storage").mkdir(parents=True)
            (data / "storage" / "marker").write_text("checkpoint state")
            checkpoint, upgrade = self.plan("upgrade")

            def local_command(command, *args):
                if command == "cp":
                    shutil.copytree(args[-2], args[-1])

            with (
                patch.object(maintain, "JOURNAL", journal_path),
                patch.object(maintain, "RESTORE_PATHS", {"storage": storage}),
                patch.object(maintain, "command", local_command),
                patch.object(maintain, "record_cluster") as record_cluster,
                patch.object(maintain, "install_pin") as install_pin,
                patch.object(maintain, "verify_k3s",
                             side_effect=[subprocess.TimeoutExpired("k3s readiness", 1), None]),
                patch.object(maintain, "start_full_services") as start_services,
            ):
                with self.assertRaises(subprocess.TimeoutExpired):
                    maintain.apply_transition(upgrade, checkpoint, UPGRADE, root / "new-k3s", data, None)
                journal = maintain.load_journal()
                self.assertEqual(journal["phase"], "upgrading")
                self.assertEqual(journal["checkpoint"], checkpoint)
                start_services.assert_not_called()
                with self.assertRaisesRegex(ValueError, "exact checkpoint"):
                    self.plan("rollback", archive="d" * 64, current=UPGRADE, journal=journal)

                _, rollback = self.plan("rollback", current=UPGRADE, journal=journal)
                maintain.apply_transition(rollback, checkpoint, PREVIOUS, root / "old-k3s", data, journal)
                self.assertEqual(maintain.load_journal()["phase"], "rolled_back")
                self.assertEqual((storage / "marker").read_text(), "checkpoint state")
                [preserved] = root.glob("storage.before-deplj-rollback-*")
                self.assertEqual((preserved / "marker").read_text(), "interrupted state")
                self.assertEqual(install_pin.call_args.args, (root / "old-k3s", PREVIOUS))
                self.assertEqual(record_cluster.call_args.args, (rollback, PREVIOUS, "healthy"))
                start_services.assert_called_once_with(maintain.UNITS)


if __name__ == "__main__":
    unittest.main()
