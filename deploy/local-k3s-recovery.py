#!/usr/bin/env python3
"""Move a stopped one-service k3s cluster to an empty Docker host."""

import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import sys
import tarfile
import tempfile
from uuid import uuid4

IMAGE = Path(__file__).with_name("local-k3s-image").read_text().strip()
LABEL = "io.deplj.local-k3s"
SERVER = "data/server"
STORAGE = "data/storage"
ROOTS = (SERVER, STORAGE, "node")
DATABASE = f"{SERVER}/db/state.db"
TOKEN = f"{SERVER}/token"


def docker(*args):
    return subprocess.check_output(["docker", *args], text=True).strip()


def volume_mount(name, target, readonly=False):
    mode = ",readonly" if readonly else ""
    return f"type=volume,source={name},target={target}{mode},volume-nocopy"


def cluster_spec(project, volume):
    identity = hashlib.sha256(f"{project}\n{volume}\n".encode()).hexdigest()[:32]
    return {"format": 1, "cluster": f"deplj-k3s-{identity}", "image": IMAGE}


def ensure_idle(volume):
    if docker("ps", "-q", "--filter", f"volume={volume}"):
        raise ValueError(f"Stop all containers using volume {volume} first")


def runtime_volumes(spec):
    return [(f"{spec['cluster']}-{suffix}", target) for suffix, target in
            (("data", "/recovery/data"), ("node", "/recovery/node"))]


def helper():
    return ["docker", "run", "--rm", "-i", "--network", "none", "--read-only",
            "--security-opt", "no-new-privileges", "--entrypoint"]


def transfer(command, *, source=None, destination=None):
    subprocess.run(command, stdin=source, stdout=destination, check=True)


def backup(args, spec):
    volumes = runtime_volumes(spec)
    installed_image = docker("container", "inspect", "-f", "{{.Config.Image}}", spec["cluster"])
    if installed_image != IMAGE:
        raise ValueError("Use the recovery script from the release that created this k3s container")
    identity = spec["cluster"].removeprefix("deplj-k3s-")
    for volume, _ in volumes:
        owner = docker("volume", "inspect", "-f", '{{index .Labels "io.deplj.local-k3s"}}', volume)
        if owner != identity:
            raise ValueError(f"Volume {volume} belongs to another installation")
        ensure_idle(volume)
    if args.archive.exists():
        raise ValueError("Choose a new backup filename")
    mounts = [part for volume, target in volumes for part in
              ("--mount", volume_mount(volume, target, readonly=True))]
    command = [*helper(), "/bin/sh", *mounts, "--tmpfs", "/recovery:mode=0700",
               args.tool_image, "-eu", "-c", """
        test -s /recovery/data/server/db/state.db
        test -s /recovery/data/server/token
        printf '%s\\n' "$1" > /recovery/manifest.json
        set -- manifest.json data/server node
        if [ -d /recovery/data/storage ]; then set -- "$@" data/storage; fi
        tar -czf - -C /recovery "$@"
        """, "sh", json.dumps(spec)]
    with tempfile.NamedTemporaryFile(dir=args.archive.parent) as output:
        with subprocess.Popen(command, stdout=subprocess.PIPE) as archive:
            try:
                transfer([*helper(), "age", args.tool_image, "-r", args.recipient],
                         source=archive.stdout, destination=output)
            finally:
                archive.stdout.close()
            if archive.wait() != 0:
                raise ValueError("The k3s volumes could not be archived")
        output.flush()
        os.fsync(output.fileno())
        os.link(output.name, args.archive)


def validate_archive(path, spec):
    members = {}
    links = set()
    with tarfile.open(path, "r|gz") as archive:
        for member in archive:
            name = member.name.rstrip("/")
            parts = PurePosixPath(name).parts
            if (not parts or name.startswith("/") or ".." in parts or
                    name != "/".join(parts) or name in members):
                raise ValueError("The backup contains an invalid archive path")
            if name == "manifest.json":
                if not member.isfile() or member.size > 4096:
                    raise ValueError("Invalid recovery manifest")
                if json.load(archive.extractfile(member)) != spec:
                    raise ValueError("Use the original stack, control volume and k3s image")
            else:
                root = next((root for root in ROOTS if name == root or name.startswith(root + "/")), None)
                if root is None or (name == root and not member.isdir()):
                    raise ValueError("Unexpected content in the k3s archive")
                if member.issym():
                    target = os.path.normpath(os.path.join(os.path.dirname(name), member.linkname))
                    k3s_token_link = (name in (f"{SERVER}/node-token", f"{SERVER}/agent-token")
                                      and member.linkname == "/var/lib/rancher/k3s/server/token")
                    if not (k3s_token_link or target.startswith(root + "/")):
                        raise ValueError(f"Archive member {name} has a link outside its data directory")
                    links.add(name)
                elif not (member.isdir() or member.isfile()):
                    raise ValueError("The backup contains an unsupported file type")
            members[name] = member
    for name in members:
        if any(str(parent) in links for parent in PurePosixPath(name).parents):
            raise ValueError("An archive entry is nested under a symbolic link")
    if ("manifest.json" not in members or DATABASE not in members or
            not members[DATABASE].isfile() or not members[DATABASE].size or
            TOKEN not in members or not members[TOKEN].isfile() or not members[TOKEN].size or
            "node" not in members):
        raise ValueError("The backup lacks a manifest, datastore, token or node identity")
    return [root for root in ROOTS if root in members]


def create_volume(volume, identity, nonce):
    docker("volume", "create", "--label", f"{LABEL}={identity}",
           "--label", f"io.deplj.recovery={nonce}", volume)
    owner = docker("volume", "inspect", "-f", '{{index .Labels "io.deplj.recovery"}}', volume)
    if owner != nonce:
        raise ValueError(f"Destination volume {volume} was created by another process")


def restore(args, spec):
    volumes = runtime_volumes(spec)
    existing = set(docker("volume", "ls", "-q").splitlines())
    if any(volume in existing for volume, _ in volumes):
        raise ValueError("Both k3s volumes must be absent on the recovery target")
    # Decrypt and validate the full archive before creating either destination volume.
    with tempfile.NamedTemporaryFile(dir=args.scratch) as staged:
        age = [*helper(), "age",
               "--mount", f"type=bind,source={args.identity.resolve()},target=/identity,readonly",
               args.tool_image, "-d", "-i", "/identity"]
        with args.archive.open("rb") as encrypted:
            transfer(age, source=encrypted, destination=staged)
        staged.flush()
        roots = validate_archive(staged.name, spec)
        created = []
        nonce = uuid4().hex
        identity = spec["cluster"].removeprefix("deplj-k3s-")
        try:
            for volume, _ in volumes:
                create_volume(volume, identity, nonce)
                created.append(volume)
            mounts = [part for volume, target in volumes for part in ("--mount", volume_mount(volume, target))]
            staged.seek(0)
            transfer([*helper(), "/bin/sh", *mounts, args.tool_image,
                      "-eu", "-c", """cd /recovery
                      tar -xzf - "$@"
                      test -s data/server/db/state.db
                      test -s data/server/token
                      """, "sh", *roots], source=staged)
        except BaseException:
            for volume in reversed(created):
                subprocess.run(["docker", "volume", "rm", volume], check=False)
            raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--project", required=True, help="Original Compose stack name")
    parser.add_argument("--control-volume", required=True, help="Original named volume mounted at /var/lib/deplj")
    parser.add_argument("--tool-image", required=True, help="Trusted DEEPLOi image containing age and tar")
    actions = parser.add_subparsers(dest="action", required=True)
    save = actions.add_parser("backup")
    save.add_argument("archive", type=Path)
    save.add_argument("--recipient", required=True, help="Public age recipient")
    load = actions.add_parser("restore")
    load.add_argument("archive", type=Path)
    load.add_argument("--identity", required=True, type=Path, help="Private age identity file on the Docker host")
    load.add_argument("--scratch", type=Path, help="Private scratch directory on an encrypted disk")
    args = parser.parse_args()
    for name in (args.project, args.control_volume):
        if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]*", name):
            parser.error("Use an explicit Compose project name and Docker volume name")
    spec = cluster_spec(args.project, args.control_volume)
    try:
        ensure_idle(args.control_volume)
        if args.action == "backup":
            backup(args, spec)
        else:
            restore(args, spec)
    except (OSError, ValueError, tarfile.TarError, subprocess.CalledProcessError) as error:
        print(f"Recovery command failed: {error}", file=sys.stderr)
        return 1
    print(f"{args.action.capitalize()} complete for {spec['cluster']}")
    if args.action == "backup":
        with args.archive.open("rb") as encrypted:
            print(f"SHA-256 {hashlib.file_digest(encrypted, 'sha256').hexdigest()}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
