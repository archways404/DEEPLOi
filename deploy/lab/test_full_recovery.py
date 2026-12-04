"""Archive boundary tests for the root-only native Full recovery command."""

import importlib.util
import io
import json
from pathlib import Path
import tarfile
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parent.parent / "full/recovery.py"
SPEC = importlib.util.spec_from_file_location("full_recovery", SCRIPT)
recovery = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(recovery)


def file(name, payload):
    entry = tarfile.TarInfo(name)
    entry.size = len(payload)
    return entry, io.BytesIO(payload)


def directory(name):
    entry = tarfile.TarInfo(name)
    entry.mode = 0o755
    entry.type = tarfile.DIRTYPE
    return entry, None


def link(name, target, type=tarfile.SYMTYPE):
    entry = tarfile.TarInfo(name)
    entry.type = type
    entry.linkname = target
    return entry, None


FIXTURE = [
    file("manifest.json", json.dumps({"schema": 1}).encode()),
    directory("control-plane"),
    directory("operations"),
    directory("server"),
    directory("server/db"),
    file("server/db/state.db", b"datastore"),
    file("server/token", b"server token"),
    directory("node"),
    file("node/password", b"node password"),
    file("master-key", b"master key"),
    file("setup-token", b"setup token"),
]


class RecoveryArchiveTests(unittest.TestCase):
    def unpack(self, directory, entries):
        path = directory / "backup.tar"
        with tarfile.open(path, "w") as archive:
            for entry, payload in entries:
                if payload is not None:
                    payload.seek(0)
                archive.addfile(entry, payload)
        output = directory / "output"
        metadata = recovery.unpack(path, output)
        return metadata, output

    def test_round_trip_accepts_k3s_token_alias_and_volume_hardlink(self):
        with tempfile.TemporaryDirectory() as temporary:
            metadata, output = self.unpack(Path(temporary), FIXTURE + [
                link("server/node-token", "/var/lib/rancher/k3s/server/token"),
                directory("storage"),
                file("storage/data", b"persistent data"),
                link("storage/same-data", "storage/data", tarfile.LNKTYPE),
            ])
            self.assertEqual(metadata, {"schema": 1})
            self.assertEqual((output / "server/node-token").read_bytes(), b"server token")
            self.assertEqual((output / "storage/same-data").read_bytes(), b"persistent data")

    def test_rejects_paths_and_links_outside_their_root(self):
        attacks = [
            [file("../outside", b"unexpected")],
            [file("/etc/deplj/deplj.env", b"unexpected")],
            [file("server/../outside", b"unexpected")],
            [link("server/escape", "../operations")],
            [link("server/escape", "node/password", tarfile.LNKTYPE)],
            [link("server/alias", "db"), file("server/alias/payload", b"unexpected")],
            [link("server/db/alias", ".."), link("server/escape", "db/alias/../operations")],
            [file("server/token", b"duplicate")],
        ]
        for entries in attacks:
            with self.subTest(path=entries[-1][0].name), tempfile.TemporaryDirectory() as temporary:
                with self.assertRaises(ValueError):
                    self.unpack(Path(temporary), FIXTURE + entries)

    def test_rejects_a_missing_node_password(self):
        entries = [entry for entry in FIXTURE if entry[0].name != "node/password"]
        with tempfile.TemporaryDirectory() as temporary, self.assertRaisesRegex(ValueError, "node/password"):
            self.unpack(Path(temporary), entries)


if __name__ == "__main__":
    unittest.main()
