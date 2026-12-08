#!/usr/bin/env python3
"""Archive and recover local-path storage on an offline enrolled k3s worker."""

import argparse
import io
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import tarfile
import tempfile

from enroll import AGENT_RECEIPT, AGENT_UNIT, read_private, secure_parent
from recovery import (
    DATA, FULL, K3S_CONFIG, K3S_UNIT, archive_member, bundle_artifacts, command,
    digest, installed_identity, offline_environment, require, require_cold_host,
    require_scoped_link, sync_directory, validate_location,
)

STORAGE = DATA["storage"]


def worker_identity():
    require(not any(os.path.lexists(path) for path in (K3S_UNIT, DATA["server"], K3S_CONFIG.with_name("config.yaml.d"))),
            "Use the enrolled worker with its original k3s agent configuration.")
    secure_parent(STORAGE)
    require_cold_host((AGENT_UNIT.name,), (STORAGE, DATA["node"]))
    effective_unit = command("systemctl", "show", "-p", "FragmentPath", "-p", "DropInPaths",
                             AGENT_UNIT.name, capture_output=True, text=True).stdout.splitlines()
    require(set(effective_unit) == {f"FragmentPath={AGENT_UNIT}", "DropInPaths="}
            and AGENT_UNIT.read_bytes() == (FULL / AGENT_UNIT.name).read_bytes(),
            "Use the DEEPLOi-enrolled agent unit without systemd overrides.")
    receipt = read_private(AGENT_RECEIPT)
    config = read_private(K3S_CONFIG)
    plan = receipt.get("plan_id", "")
    require(re.fullmatch(r"[a-f0-9]{64}", plan), "Invalid enrollment receipt.")
    require(set(config) == {"server", "node-name", "node-ip", "token-file"},
            "Use the original DEEPLOi worker config and default local-path directory.")
    validate_location(config["node-name"], config["node-ip"], "http://127.0.0.1:8080")
    release = installed_identity(bundle_artifacts())
    return {"schema": 1, "type": "worker-local-path", "plan_id": plan, "server": config["server"],
            "node": config["node-name"], "address": config["node-ip"], "k3s_sha256": release["k3s_sha256"]}


def storage_entry(entry, seen):
    require(entry.name == "storage" or entry.name.startswith("storage/"),
            "Unexpected entry in worker storage archive.")
    return archive_member(entry, seen)


def pack(output, identity):
    require(STORAGE.is_dir() and not STORAGE.is_symlink(),
            "There is no regular default local-path directory to back up.")
    seen = {}

    def member(entry):
        entry = storage_entry(entry, seen)
        if entry.issym():
            require_scoped_link(STORAGE / entry.name.removeprefix("storage/"), STORAGE)
        return entry

    with tarfile.open(fileobj=output, mode="w|") as archive:
        manifest = json.dumps(identity, sort_keys=True).encode()
        info = tarfile.TarInfo("manifest.json")
        info.size = len(manifest)
        info.mode = 0o600
        archive.addfile(info, io.BytesIO(manifest))
        archive.add(STORAGE, arcname="storage", filter=member)


def unpack(tar_path, destination, identity):
    seen = {}
    with tarfile.open(tar_path, "r:") as archive:
        header = archive.next()
        require(header is not None and header.name == "manifest.json" and header.isfile() and header.size <= 8192,
                "Invalid worker storage manifest.")
        with archive.extractfile(header) as stream:
            require(json.load(stream) == identity,
                    "This archive belongs to a different worker enrollment or k3s pin.")
        entries = [storage_entry(entry, seen) for entry in iter(archive.next, None)]
        require(seen.get("storage") == "directory", "The worker storage archive has no volume directory.")
        archive.extractall(destination, members=entries, numeric_owner=True, filter="fully_trusted")
    for name in seen:
        if (destination / name).is_symlink():
            require_scoped_link(destination / name, destination / "storage")


def backup(args, identity, scratch):
    output = args.archive.absolute()
    require(not os.path.lexists(output) and not output.resolve().is_relative_to(STORAGE.resolve()),
            "Choose a new backup file outside the worker storage directory.")
    staged = scratch / "storage.tar"
    with staged.open("xb") as stream:
        pack(stream, identity)
    with tempfile.NamedTemporaryFile(dir=output.parent) as encrypted:
        command("age", "-R", args.recipients.absolute(), staged, stdout=encrypted)
        os.fsync(encrypted.fileno())
        os.link(encrypted.name, output)
        sync_directory(output.parent)
    print(json.dumps({"node": identity["node"], "archive_sha256": digest(output)}))


def restore(args, identity, scratch):
    require(not os.path.lexists(STORAGE), "Move the existing worker storage aside before restoring.")
    identity_info = args.identity.lstat()
    require(stat.S_ISREG(identity_info.st_mode) and identity_info.st_mode & 0o077 == 0,
            "Use a private regular age identity file with mode 0600.")
    encrypted = scratch / "worker.age"
    fd = os.open(args.archive, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
    with os.fdopen(fd, "rb") as source, encrypted.open("xb") as copy:
        require(stat.S_ISREG(os.fstat(source.fileno()).st_mode), "Use a regular encrypted archive.")
        shutil.copyfileobj(source, copy)
    tar_path = scratch / "worker.tar"
    command("age", "-d", "-i", args.identity.absolute(), "-o", tar_path, encrypted)
    unpack(tar_path, scratch, identity)
    confirmation = "restore-worker-storage:" + digest(encrypted)
    print(json.dumps({"node": identity["node"], "destination": str(STORAGE), "confirmation": confirmation}), flush=True)
    if args.confirm is None:
        return
    require(args.confirm == confirmation, "Confirm the exact reviewed worker storage archive.")
    require_cold_host((AGENT_UNIT.name,), (STORAGE, DATA["node"]))
    with tempfile.TemporaryDirectory(prefix=".deplj-worker-restore-", dir=STORAGE.parent) as stage:
        staged = Path(stage) / "storage"
        command("cp", "-aT", "--", scratch / "storage", staged)
        command("sync", "-f", staged)
        require(not os.path.lexists(STORAGE), "Worker storage appeared during restore.")
        staged.rename(STORAGE)
        sync_directory(STORAGE.parent)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    create = commands.add_parser("backup")
    create.add_argument("--archive", required=True, type=Path)
    create.add_argument("--recipients", required=True, type=Path)
    recover = commands.add_parser("restore")
    recover.add_argument("--archive", required=True, type=Path)
    recover.add_argument("--identity", required=True, type=Path)
    recover.add_argument("--confirm")
    args = parser.parse_args()
    with offline_environment() as scratch:
        identity = worker_identity()
        if args.action == "backup":
            backup(args, identity, scratch)
        else:
            restore(args, identity, scratch)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError, tarfile.TarError) as error:
        raise SystemExit(f"DEEPLOi worker storage: {error}") from None
