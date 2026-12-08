#!/usr/bin/env python3
"""Offline recovery for the native single-node DEEPLOi Full preview."""

import argparse
from contextlib import closing, contextmanager
import datetime
import fcntl
import hashlib
import io
import ipaddress
import json
import os
from pathlib import Path, PurePosixPath
import pwd
import re
import shutil
import sqlite3
import stat
import subprocess
import tarfile
import tempfile

FULL = Path(__file__).resolve().parent
BUNDLE = FULL.parent.parent
UNITS = ("k3s.service", "deplj-host-helper.service", "deplj.service")
DATA = {
    "control-plane": Path("/var/lib/deplj"),
    "master-key": Path("/etc/deplj/master-key"),
    "setup-token": Path("/etc/deplj/setup-token"),
    "operations": Path("/var/lib/deplj-host/operations"),
    "server": Path("/var/lib/rancher/k3s/server"),
    "storage": Path("/var/lib/rancher/k3s/storage"),
    "node": Path("/etc/rancher/node"),
}
DIRECTORIES = {"control-plane", "operations", "server", "storage", "node"}
OPTIONAL = {"storage"}
K3S = Path("/usr/local/bin/k3s")
K3S_CONFIG = Path("/etc/rancher/k3s/config.yaml")
K3S_UNIT = Path("/etc/systemd/system/k3s.service")
MARKER = Path("/etc/deplj/restore-in-progress")
NATIVE_LIFECYCLE_JOURNAL = Path("/var/lib/deplj-host/native-k3s-lifecycle.json")
NATIVE_ENROLLMENTS = Path("/var/lib/deplj-host/native-k3s-enrollments")
CONFIG = """node-name: "{node}"
node-ip: "{address}"
advertise-address: "{address}"
tls-san:
  - "{address}"
write-kubeconfig-mode: "0600"
secrets-encryption: true
disable:
  - traefik
  - servicelb
"""


def require(condition, message):
    if not condition:
        raise ValueError(message)


def command(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def bundle_artifacts():
    command("sha256sum", "--check", "--status", "deploy/full/bundle.sha256", cwd=BUNDLE)
    entries = {}
    for line in (FULL / "bundle.sha256").read_text().splitlines():
        checksum, name = line.split()
        artifact = BUNDLE / name
        if artifact.name.startswith("k3s-") and artifact.name.endswith("-linux-amd64"):
            version = artifact.name.removeprefix("k3s-").removesuffix("-linux-amd64")
            entries[version] = (artifact, checksum)
    return entries


def bundle_identity(version, artifacts):
    require(version in artifacts, "This Full bundle does not provide the requested k3s version.")
    artifact, checksum = artifacts[version]
    return artifact, {
        "k3s_version": version,
        "k3s_sha256": checksum,
        "deplj_sha256": digest(BUNDLE / "bin/deplj"),
        "helper_sha256": digest(BUNDLE / "bin/deplj-host-helper"),
    }


def installed_identity(artifacts):
    checksum = digest(K3S)
    version = next((version for version, (_, pin) in artifacts.items() if pin == checksum), None)
    _, identity = bundle_identity(version, artifacts)
    require(digest(Path("/usr/local/bin/deplj")) == identity["deplj_sha256"] and
            digest(Path("/usr/local/libexec/deplj-host-helper")) == identity["helper_sha256"],
            "Use the Full bundle that matches the installed DEEPLOi and helper binaries.")
    return identity


def validate_location(node, address, origin):
    require(re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", node), "Invalid node name.")
    ip = ipaddress.IPv4Address(address)
    require(not (ip.is_loopback or ip.is_unspecified or ip.is_link_local
                 or ip.is_multicast or int(ip) == 0xffffffff), "Invalid advertise IPv4 address.")
    require(origin == "http://127.0.0.1:8080" or
            re.fullmatch(r"https://[a-zA-Z0-9][a-zA-Z0-9.-]*(?::[0-9]+)?", origin),
            "Unsupported public origin.")


def offline_source(extra_paths=(), *, allow_missing_k3s=False):
    require(not any(NATIVE_ENROLLMENTS.glob("*.json")),
            "Native cold maintenance requires a single node. Resolve pending worker enrollments "
            "or follow the documented worker removal procedure first.")
    missing_unit = K3S_UNIT.name if allow_missing_k3s and not os.path.lexists(K3S_UNIT) else None
    require_cold_host(UNITS, (*DATA.values(), *extra_paths), missing_unit=missing_unit)


def require_cold_host(units, watched_paths, *, missing_unit=None):
    for unit in units:
        state = command("systemctl", "show", "-p", "ActiveState", "--value", unit,
                        capture_output=True, text=True).stdout.strip()
        require(state == "inactive", f"Stop and disable {unit}, then reboot before backup.")
    for process in Path("/proc").glob("[0-9]*/exe"):
        try:
            executable = os.readlink(process).removesuffix(" (deleted)")
        except (FileNotFoundError, ProcessLookupError, PermissionError):
            continue
        require(not executable.startswith("/var/lib/rancher/k3s/data/") and
                executable != str(K3S), "k3s workloads still exist. Reboot with all Full services disabled.")
    for unit in units:
        enabled = command("systemctl", "show", "-p", "UnitFileState", "--value", unit,
                          capture_output=True, text=True).stdout.strip()
        missing = unit == missing_unit
        require(enabled == "disabled" or (missing and enabled in ("", "not-found")),
                f"Disable {unit} before native maintenance.")
    # A nested mount may hold data outside the native layout or still be used by a workload.
    for mount in Path("/proc/self/mountinfo").read_text().splitlines():
        # mountinfo encodes whitespace and backslash as octal sequences.
        mountpoint = Path(re.sub(r"\\([0-7]{3})", lambda match: chr(int(match[1], 8)), mount.split()[4]))
        require(not any(path == mountpoint or path in mountpoint.parents for path in watched_paths),
                "Unmount filesystems within the native backup paths before retrying.")


def managed_cluster(database, identity, address):
    require(database.is_file() and not database.is_symlink(), "Missing DEEPLOi database.")
    with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)) as db:
        db.execute("PRAGMA trusted_schema = OFF")
        rows = db.execute(
            "SELECT m.cluster_id, m.k3s_version, m.k3s_sha256, m.configuration_json "
            "FROM managed_cluster_installations m JOIN clusters c ON c.id = m.cluster_id "
            "WHERE c.ownership_class = 'managed' AND m.lifecycle_status = 'healthy'"
        ).fetchall()
    require(len(rows) == 1, "Recovery requires one registered, healthy native cluster.")
    cluster_id, version, checksum, configuration = rows[0]
    require((version, checksum) == (identity["k3s_version"], identity["k3s_sha256"]),
            "The registered k3s artifact does not match this bundle.")
    config = json.loads(configuration)
    require(config.get("advertise_address") == address,
            "The registered address does not match the recovery bundle.")
    return cluster_id


def record_restored_backup(database, cluster_id, checksum, created_at):
    with closing(sqlite3.connect(database)) as db, db:
        db.execute("PRAGMA trusted_schema = OFF")
        db.execute(
            "UPDATE managed_cluster_installations SET last_backup_id = ?, last_backup_at = ? WHERE cluster_id = ?",
            (checksum, created_at, cluster_id),
        )


def relative_parts(path):
    parts = path.split("/")
    require(all(part not in ("", ".", "..") for part in parts), "Invalid archive path.")
    require(parts[0] in DATA, "Unexpected archive path.")
    require(parts[0] in DIRECTORIES or len(parts) == 1, "Unexpected archive path.")
    return parts


def archive_member(member, seen):
    parts = relative_parts(member.name)
    require(member.name not in seen, "Duplicate archive path.")
    # Parents must have been declared as directories so later entries cannot follow a link.
    if len(parts) > 1:
        require(seen.get("/".join(parts[:-1])) == "directory", "Invalid archive parent.")
    else:
        require(member.isdir() if parts[0] in DIRECTORIES else member.isfile(),
                "Invalid archive root.")
    require(member.isdir() or member.isfile() or member.issym() or member.islnk(),
            "Unsupported file type in native recovery.")
    require(not (member.mode & (stat.S_ISUID | stat.S_ISGID) and member.isfile()),
            "Set-ID files are outside native recovery scope.")
    if member.issym():
        target = member.linkname
        # The k3s server token alias is absolute on some versions.
        if member.name in ("server/node-token", "server/agent-token") and target == str(DATA["server"] / "token"):
            target = "token"
            member.linkname = target
        require(not PurePosixPath(target).is_absolute(), "Absolute link in native recovery.")
        location = parts[:-1]
        for part in PurePosixPath(target).parts:
            if part == "..":
                require(len(location) > 1, "Link crosses a native recovery root.")
                location.pop()
            elif part != ".":
                location.append(part)
    if member.islnk():
        target = relative_parts(member.linkname)
        require(target[0] == parts[0] and seen.get(member.linkname) == "file",
                "Hard link crosses a native recovery root or targets a non-file.")
    seen[member.name] = "directory" if member.isdir() else "file" if member.isfile() else "link"
    return member


def require_scoped_link(path, root):
    require(path.resolve().is_relative_to(root.resolve()), "Link resolves outside its recovery root.")


def native_location():
    require(not any(
        Path(path).exists() for path in (
            "/etc/rancher/k3s/config.yaml.d",
            "/etc/systemd/system/k3s.service.d",
            "/etc/systemd/system/deplj.service.d",
            "/etc/systemd/system/deplj-host-helper.service.d",
        )
    ), "Remove custom native service and k3s configuration overrides before using this recovery layout.")
    current_unit = (FULL / "k3s.service").read_bytes()
    legacy_unit = b"".join(line for line in current_unit.splitlines(keepends=True)
                           if not line.startswith(b"ExecStartPost=-/usr/bin/timeout 150 "))
    require(K3S_UNIT.read_bytes() in (current_unit, legacy_unit),
            "The source k3s unit differs from the native Full unit.")
    config = K3S_CONFIG.read_text()
    node = config.splitlines()[0].removeprefix('node-name: "').removesuffix('"')
    address = config.splitlines()[1].removeprefix('node-ip: "').removesuffix('"')
    environment = Path("/etc/deplj/deplj.env").read_text()
    origin = environment.splitlines()[0].removeprefix("DEPLJ_PUBLIC_URL=")
    validate_location(node, address, origin)
    require(config == CONFIG.format(node=node, address=address) and
            environment == f"DEPLJ_PUBLIC_URL={origin}\nDEPLJ_HOST_ADDRESS={address}\n",
            "The source configuration is outside the native recovery layout.")
    return node, address, origin


def host_identity():
    return {
        "machine_id": Path("/etc/machine-id").read_text().strip(),
        "boot_id": Path("/proc/sys/kernel/random/boot_id").read_text().strip(),
    }


def backup(args, identity, scratch):
    offline_source()
    output = args.archive.absolute()
    require(not os.path.lexists(output), "The backup archive already exists.")
    require(not any(output.resolve().is_relative_to(path.resolve()) for path in DATA.values()),
            "Write the backup archive outside the native data paths.")
    node, address, origin = native_location()
    require((DATA["server"] / "db/state.db").is_file(), "Native recovery requires SQLite.")
    require(re.fullmatch(r"age1[0-9a-z]{58}", args.recipient), "Enter an age X25519 public recipient.")
    metadata = {
        **identity,
        "schema": 1,
        "created_at": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "cluster_id": managed_cluster(DATA["control-plane"] / "deplj.db", identity, address),
        "node_name": node,
        "advertise_address": address,
        "public_origin": origin,
    }
    tar_path = scratch / "backup.tar"
    seen = {}

    def source_member(entry):
        member = archive_member(entry, seen)
        if member.issym():
            name, *parts = relative_parts(member.name)
            root = DATA[name]
            require_scoped_link(root.joinpath(*parts), root)
        return member

    with tarfile.open(tar_path, "w") as archive:
        manifest = json.dumps(metadata | host_identity(), sort_keys=True).encode()
        info = tarfile.TarInfo("manifest.json")
        info.size = len(manifest)
        info.mode = 0o600
        archive.addfile(info, io.BytesIO(manifest))
        for name, path in DATA.items():
            if name in OPTIONAL and not path.exists():
                continue
            archive.add(path, arcname=name, filter=source_member)

    # Publish only a complete encrypted file and never replace an existing backup.
    with tempfile.NamedTemporaryFile(dir=output.parent) as encrypted:
        command("age", "-r", args.recipient, tar_path, stdout=encrypted)
        os.fsync(encrypted.fileno())
        os.link(encrypted.name, output)
        sync_directory(output.parent)
    print(json.dumps({**metadata, "archive_sha256": digest(output)}, indent=2))


def sync_directory(path):
    descriptor = os.open(path, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(descriptor)
    finally:
        os.close(descriptor)


def unpack(archive_path, destination):
    destination.mkdir(mode=0o700)
    with tarfile.open(archive_path, "r:") as archive:
        first = archive.next()
        require(first is not None and first.name == "manifest.json" and first.isfile() and
                0 < first.size <= 8192, "Missing or invalid native recovery manifest.")
        with archive.extractfile(first) as stream:
            metadata = json.load(stream)
        seen = {}
        entries = []
        while (entry := archive.next()) is not None:
            entries.append(archive_member(entry, seen))
        # Members and their directory ancestry were checked above. Keep numeric
        # ownership and ordinary permission bits for the local-path volumes.
        archive.extractall(destination, members=entries, numeric_owner=True,
                           filter="fully_trusted")
    require((DATA.keys() - OPTIONAL) <= seen.keys(), "Native recovery archive is incomplete.")
    for name, kind in seen.items():
        path = destination / name
        if kind == "link" and path.is_symlink():
            require_scoped_link(path, destination / relative_parts(name)[0])
    for path in ("server/db/state.db", "server/token", "node/password"):
        file = destination / path
        require(file.is_file() and not file.is_symlink() and file.stat().st_size > 0,
                f"Native recovery archive is missing {path}.")
    return metadata


def stage_backup(args, scratch):
    identity_info = args.identity.lstat()
    require(stat.S_ISREG(identity_info.st_mode) and identity_info.st_mode & 0o077 == 0,
            "Use a private regular age identity file with mode 0600.")
    encrypted = scratch / "backup.age"
    descriptor = os.open(args.archive, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
    with os.fdopen(descriptor, "rb") as incoming:
        require(stat.S_ISREG(os.fstat(incoming.fileno()).st_mode), "Use a regular encrypted archive file.")
        with encrypted.open("xb") as staged:
            shutil.copyfileobj(incoming, staged)
    checksum = digest(encrypted)
    tar_path = scratch / "backup.tar"
    command("age", "-d", "-i", args.identity.absolute(), "-o", tar_path, encrypted)
    data = scratch / "contents"
    metadata = unpack(tar_path, data)
    encrypted.unlink()
    tar_path.unlink()
    require(metadata.get("schema") == 1, "Unsupported native recovery archive schema.")
    return data, metadata, checksum


def restore(args, artifacts, scratch):
    require(all(not os.path.lexists(path) for path in (
        "/etc/deplj", "/var/lib/deplj", "/var/lib/deplj-host", "/etc/rancher",
        "/var/lib/rancher", K3S, K3S_UNIT,
    )), "Restore requires a clean replacement host with no DEEPLOi, Rancher, or k3s state.")
    data, metadata, checksum = stage_backup(args, scratch)
    artifact, identity = bundle_identity(metadata["k3s_version"], artifacts)
    require(all(metadata.get(key) == value for key, value in identity.items()),
            "Use the exact original Full bundle to restore this archive.")
    node = metadata["node_name"]
    address = metadata["advertise_address"]
    origin = metadata["public_origin"]
    created_at = metadata["created_at"]
    require(datetime.datetime.fromisoformat(created_at).tzinfo is not None, "Invalid backup creation time.")
    validate_location(node, address, origin)
    cluster_id = managed_cluster(data / "control-plane/deplj.db", identity, address)
    require(cluster_id == metadata.get("cluster_id"), "Managed cluster identity mismatch.")
    command("bash", FULL / "install.sh", "--check", address, origin, stdout=os.sys.stderr)

    confirmation = "restore:" + checksum
    print(json.dumps({
        **identity,
        "created_at": created_at,
        "cluster_id": cluster_id,
        "node_name": node,
        "advertise_address": address,
        "public_origin": origin,
        "data": [str(path) for name, path in DATA.items() if (data / name).exists()],
        "confirmation": confirmation,
    }, indent=2), flush=True)
    if args.confirm is None:
        return
    require(args.confirm == confirmation, "Confirmation must match this archive's full restore ID.")
    record_restored_backup(data / "control-plane/deplj.db", cluster_id, checksum, created_at)
    command("bash", FULL / "install.sh", "--prepare-restore", address, origin)
    # No native service is enabled while state is being published.
    for name, path in DATA.items():
        source = data / name
        if not source.exists():
            continue
        path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        command("cp", "-aT", "--", source, path)
    user = pwd.getpwnam("deplj")
    command("chown", "-hR", f"{user.pw_uid}:{user.pw_gid}", DATA["control-plane"])
    command("chown", "-hR", f"0:{user.pw_gid}", DATA["operations"])
    K3S_CONFIG.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    K3S_CONFIG.write_text(CONFIG.format(node=node, address=address))
    command("install", "-m", "0755", artifact, K3S)
    command("install", "-m", "0644", FULL / "k3s.service", K3S_UNIT)
    command("sync")
    MARKER.unlink()
    sync_directory(MARKER.parent)
    command("systemctl", "daemon-reload")
    command("systemctl", "enable", "--now", "--no-block", *UNITS)
    print("Native state published. Waiting for the control plane and k3s.", flush=True)
    command("curl", "--silent", "--show-error", "--fail", "--retry", "30",
            "--retry-connrefused", "--retry-delay", "2", "--max-time", "2",
            "http://127.0.0.1:8080/health/ready", stdout=subprocess.DEVNULL, timeout=125)
    command("systemctl", "start", "k3s.service", timeout=360)
    command(K3S, "kubectl", "--kubeconfig=/etc/rancher/k3s/k3s.yaml", "wait",
            "--for=condition=Ready", f"node/{node}", "--timeout=180s", timeout=195)
    print("The control plane and restored node are ready. Verify the managed connection and workload data.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    create = commands.add_parser("backup", help="Export offline native state to an encrypted archive.")
    create.add_argument("--recipient", required=True)
    create.add_argument("--archive", required=True, type=Path)
    recover = commands.add_parser("restore", help="Review or confirm a restore on a clean replacement host.")
    recover.add_argument("--identity", required=True, type=Path)
    recover.add_argument("--archive", required=True, type=Path)
    recover.add_argument("--confirm", help="Exact restore ID returned by a successful review.")
    args = parser.parse_args()
    with offline_environment() as scratch:
        artifacts = bundle_artifacts()
        if args.action == "backup":
            backup(args, installed_identity(artifacts), scratch)
        else:
            restore(args, artifacts, scratch)


@contextmanager
def native_host_lock():
    require(os.geteuid() == 0, "Run this command as root.")
    os.umask(0o077)
    os.environ["PATH"] = "/usr/sbin:/usr/bin:/sbin:/bin:/usr/local/sbin:/usr/local/bin"
    with open("/run/deplj-full-recovery.lock", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        yield


@contextmanager
def offline_environment():
    require(hasattr(tarfile, "data_filter"), "Install a security-updated Python 3 before recovery.")
    with native_host_lock(), tempfile.TemporaryDirectory(prefix="deplj-recovery-", dir="/var/lib") as temporary:
        yield Path(temporary)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, IndexError, OSError, RuntimeError, subprocess.SubprocessError,
            tarfile.TarError, sqlite3.Error) as error:
        raise SystemExit(f"DEEPLOi Full recovery: {error}") from None
