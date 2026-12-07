"""Review archive isolation and round-trip worker-local data."""

import importlib.util
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

full = Path(__file__).resolve().parents[1] / "full"
sys.path.insert(0, str(full))
spec = importlib.util.spec_from_file_location("worker_storage", full / "worker-storage.py")
worker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(worker)


class WorkerStorageTests(unittest.TestCase):
    def test_round_trip_requires_the_original_enrollment_and_pin(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            storage = root / "storage"
            volume = storage / "pvc-test"
            volume.mkdir(parents=True)
            (volume / "marker").write_text("worker data")
            (volume / "link").symlink_to("marker")
            identity = {"schema": 1, "type": "worker-local-path", "plan_id": "original", "k3s_sha256": "pinned"}
            archive = root / "worker.tar"
            with patch.object(worker, "STORAGE", storage), archive.open("wb") as stream:
                worker.pack(stream, identity)
            recovered = root / "recovered"
            recovered.mkdir()
            with self.assertRaisesRegex(ValueError, "different worker enrollment or k3s pin"):
                worker.unpack(archive, recovered, {**identity, "plan_id": "different"})
            self.assertEqual(list(recovered.iterdir()), [])
            worker.unpack(archive, recovered, identity)
            self.assertEqual((recovered / "storage/pvc-test/link").read_text(), "worker data")

    def test_archive_rejects_non_storage_entries_and_escaping_links(self):
        entry = tarfile.TarInfo("node/password")
        with self.assertRaisesRegex(ValueError, "Unexpected entry"):
            worker.storage_entry(entry, {})
        entry = tarfile.TarInfo("storage/link")
        entry.type = tarfile.SYMTYPE
        entry.linkname = "../outside"
        with self.assertRaisesRegex(ValueError, "crosses"):
            worker.storage_entry(entry, {"storage": "directory"})


if __name__ == "__main__":
    unittest.main()
