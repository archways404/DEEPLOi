#!/usr/bin/env python3
"""Create, drill, and unpack an encrypted DEEPLOi control-plane recovery bundle."""

import argparse
from contextlib import closing
import datetime
import fcntl
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tarfile
import tempfile

FILES = {"deplj.db", "deplj_master_key", "compose.yaml", "stack.env", "manifest.json"}
LIMITS = {"deplj_master_key": 4096, "compose.yaml": 2**20, "stack.env": 2**20, "manifest.json": 4096}


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def snapshot(source, destination):
    with (
        closing(sqlite3.connect(f"{source.resolve().as_uri()}?mode=ro", uri=True)) as live,
        closing(sqlite3.connect(destination)) as copy,
    ):
        live.backup(copy)


def verify(args, folder):
    manifest = json.loads((folder / "manifest.json").read_text())
    if not isinstance(manifest, dict) or manifest.get("format") != 1:
        raise ValueError("Unsupported DEEPLOi recovery bundle")
    if args.verifier:
        run(str(args.verifier.resolve()), "verify-recovery",
            str(folder / "deplj.db"), str(folder / "deplj_master_key"))
    else:
        run("docker", "run", "--rm", "--network", "none", "--read-only",
            "--security-opt", "no-new-privileges", "--cap-drop", "ALL",
            "--mount", f"type=bind,source={folder.resolve()},target=/recovery,readonly",
            "--entrypoint", "/usr/local/bin/deplj", args.verifier_image,
            "verify-recovery", "/recovery/deplj.db", "/recovery/deplj_master_key")


def encrypt(args, folder):
    with tempfile.NamedTemporaryFile(dir=args.archive.parent) as output:
        with subprocess.Popen(["age", "-R", str(args.recipients)], stdin=subprocess.PIPE, stdout=output) as age:
            with tarfile.open(fileobj=age.stdin, mode="w|") as archive:
                for name in sorted(FILES):
                    archive.add(folder / name, arcname=name, recursive=False)
            age.stdin.close()
            if age.wait():
                raise ValueError("Could not encrypt the recovery bundle")
        output.flush()
        os.fsync(output.fileno())
        os.link(output.name, args.archive)


def backup(args, folder):
    if args.archive.exists():
        raise ValueError("Choose a new archive filename")
    snapshot(args.database, folder / "deplj.db")
    for source, name in ((args.master_key, "deplj_master_key"), (args.compose, "compose.yaml"), (args.env, "stack.env")):
        if source.stat().st_size > LIMITS[name]:
            raise ValueError(f"{name} exceeds the recovery format limit")
        shutil.copyfile(source, folder / name)
    (folder / "manifest.json").write_text(json.dumps({
        "format": 1,
        "created_at": datetime.datetime.now(datetime.timezone.utc).isoformat(),
    }))
    verify(args, folder)
    encrypt(args, folder)
    if args.off_host:
        remote = args.off_host.rstrip("/") + "/" + args.archive.name
        run("rclone", "copyto", "--immutable", "--", str(args.archive), remote)
    print(f"Encrypted bundle saved to {args.archive}")


def unpack(args, source, folder):
    with subprocess.Popen(["age", "-d", "-i", str(args.identity), str(source)], stdout=subprocess.PIPE) as age:
        try:
            seen = set()
            with tarfile.open(fileobj=age.stdout, mode="r|") as archive:
                for member in archive:
                    name = member.name
                    if name not in FILES or name in seen or not member.isfile():
                        raise ValueError("The recovery bundle contains an unexpected entry")
                    if name in LIMITS and member.size > LIMITS[name]:
                        raise ValueError(f"{name} exceeds the recovery format limit")
                    with archive.extractfile(member) as original, (folder / name).open("xb") as restored:
                        shutil.copyfileobj(original, restored)
                    seen.add(name)
            # Consume all ciphertext so age verifies the final authentication tag.
            while age.stdout.read(65536):
                pass
            if age.wait() or seen != FILES:
                raise ValueError("The recovery bundle is incomplete or could not be decrypted")
        except BaseException:
            age.kill()
            raise


def recover(args, folder):
    source = args.archive
    if args.from_off_host:
        source = folder / "remote.tar.age"
        run("rclone", "copyto", "--", args.from_off_host, str(source))
    unpack(args, source, folder)
    verify(args, folder)
    if args.operation == "drill":
        return

    # A restore never opens the running DEEPLOi data directory or replaces existing files.
    args.output.mkdir(mode=0o700)
    try:
        for name in sorted(FILES):
            with (args.output / name).open("xb") as restored, (folder / name).open("rb") as original:
                shutil.copyfileobj(original, restored)
    except BaseException:
        for name in FILES:
            (args.output / name).unlink(missing_ok=True)
        args.output.rmdir()
        raise
    print(f"Verified files staged in {args.output}. Follow the offline restore guide.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--scratch", type=Path, required=True, help="Private scratch directory on an encrypted disk")
    verifier = common.add_mutually_exclusive_group(required=True)
    verifier.add_argument("--verifier-image", help="Trusted DEEPLOi image supporting verify-recovery")
    verifier.add_argument("--verifier", type=Path, help="Local DEEPLOi binary supporting verify-recovery")
    commands = parser.add_subparsers(dest="operation", required=True)
    create = commands.add_parser("backup", parents=[common])
    create.add_argument("archive", type=Path)
    for option in ("database", "master-key", "compose", "env", "recipients"):
        create.add_argument(f"--{option}", type=Path, required=True)
    create.add_argument("--off-host", help="rclone remote directory, for example backups:bucket/deplj")
    for operation in ("drill", "restore"):
        read = commands.add_parser(operation, parents=[common])
        source = read.add_mutually_exclusive_group(required=True)
        source.add_argument("--archive", type=Path)
        source.add_argument("--from-off-host", help="Full rclone remote object path")
        read.add_argument("--identity", type=Path, required=True)
        if operation == "restore":
            read.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    os.umask(0o077)
    try:
        if args.operation == "backup":
            with (args.archive.parent / ".deplj-recovery.lock").open("a") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                with tempfile.TemporaryDirectory(dir=args.scratch) as staged:
                    backup(args, Path(staged))
        else:
            with tempfile.TemporaryDirectory(dir=args.scratch) as staged:
                recover(args, Path(staged))
    except (OSError, ValueError, sqlite3.Error, tarfile.TarError, subprocess.CalledProcessError) as error:
        print(f"Recovery operation failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
