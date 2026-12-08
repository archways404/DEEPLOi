#!/usr/bin/env python3
"""Review and apply native DEEPLOi Full k3s repair or data-preserving uninstall."""

import argparse
from contextlib import closing
import datetime
import hashlib
import io
import json
import os
import re
from pathlib import Path
import shutil
import sqlite3
import stat
import subprocess
import tarfile
import tempfile

from maintain import (
    DATABASE, check_live_database, load_journal as load_transition, record_cluster,
    checkpoint_credential, save_journal, start_full_services,
    verify_current_checkpoint, verify_k3s,
)
from recovery import (
    CONFIG, DATA, FULL, K3S, K3S_CONFIG, K3S_UNIT, NATIVE_LIFECYCLE_JOURNAL as JOURNAL,
    UNITS, bundle_artifacts,
    bundle_identity, command, digest, host_identity, managed_cluster, native_location,
    offline_environment, offline_source, require, stage_backup, sync_directory,
    validate_location,
)


K3S_DATA = DATA["server"].parent
ENVIRONMENT = Path("/etc/deplj/deplj.env")
RETIRE = {
    K3S: "file",
    K3S_UNIT: "file",
    K3S_CONFIG.parent: "directory",
    DATA["node"]: "directory",
    K3S_DATA: "directory",
}


def require_plain_path(path):
    require(not any(part.is_symlink() for part in (path, *path.parents)),
            f"Native lifecycle paths must not use symbolic links: {path}.")


def file_digest(path):
    require_plain_path(path)
    if not os.path.lexists(path):
        return None
    require(path.is_file(), f"Expected a regular native file at {path}.")
    return digest(path)


def object_identity(path, kind):
    require_plain_path(path)
    if not path.exists():
        return None
    if kind == "file":
        return file_digest(path)
    require(path.is_dir(), f"Expected a native directory at {path}.")
    info = path.stat()
    return f"{info.st_dev}:{info.st_ino}"


def systemd_value(unit, key):
    return command("systemctl", "show", "-p", key, "--value", unit,
                   capture_output=True, text=True, timeout=15).stdout.strip()


def check_service_layout():
    fragment = systemd_value(K3S_UNIT.name, "FragmentPath")
    require(fragment in ("", str(K3S_UNIT)) and not systemd_value(K3S_UNIT.name, "DropInPaths"),
            "The k3s service must use the native Full unit path and have no custom drop-ins.")
    require(not os.path.lexists(K3S_CONFIG.with_suffix(".yaml.d")),
            "Native k3s lifecycle requires the bundled configuration layout.")
    for unit in ("kubelet.service", "k3s-agent.service", "rke2-server.service", "rke2-agent.service"):
        require(systemd_value(unit, "LoadState") == "not-found",
                f"Native lifecycle will leave this host alone because {unit} is present.")

    require(not any(os.path.lexists(path) for path in ("/etc/rancher/rke2", "/var/lib/rancher/rke2")),
            "RKE2 state shares Rancher paths. Native lifecycle requires its own host.")


def load_journal():
    if not os.path.lexists(JOURNAL):
        return None
    require_plain_path(JOURNAL)
    require(JOURNAL.is_file() and JOURNAL.stat().st_size <= 32768,
            "The native lifecycle journal is invalid.")
    journal = json.loads(JOURNAL.read_text())
    require(journal.get("schema") == 1 and journal.get("phase") in ("applying", "completed"),
            "The native lifecycle journal is invalid.")
    return journal


def validate_checkpoint(data, metadata, artifacts, journal):
    artifact, identity = bundle_identity(metadata["k3s_version"], artifacts)
    require(all(metadata.get(key) == value for key, value in identity.items()),
            "Use the Full bundle that matches the recovery archive.")
    require(file_digest(Path("/usr/local/bin/deplj")) == identity["deplj_sha256"] and
            file_digest(Path("/usr/local/libexec/deplj-host-helper")) == identity["helper_sha256"],
            "Use the Full bundle that matches the installed DEEPLOi binaries.")
    host = host_identity()
    require(metadata.get("machine_id") == host["machine_id"], "The backup belongs to a different host.")
    location = metadata["node_name"], metadata["advertise_address"], metadata["public_origin"]
    node, address, origin = location
    validate_location(*location)
    require(datetime.datetime.fromisoformat(metadata["created_at"]).tzinfo is not None,
            "Invalid backup creation time.")
    require(ENVIRONMENT.read_text() == f"DEPLJ_PUBLIC_URL={origin}\nDEPLJ_HOST_ADDRESS={address}\n",
            "The installation origin or address does not match the backup.")
    cluster_id = managed_cluster(data / "control-plane/deplj.db", identity, address)
    require(cluster_id == metadata["cluster_id"], "The backup contains a different managed destination.")
    check_live_database()
    with closing(sqlite3.connect(DATABASE.as_uri() + "?mode=ro", uri=True)) as db:
        db.execute("PRAGMA trusted_schema = OFF")
        rows = db.execute(
            "SELECT c.id, c.node_count, c.server_url, m.k3s_version, m.k3s_sha256, m.lifecycle_status "
            "FROM clusters c JOIN managed_cluster_installations m ON m.cluster_id=c.id "
            "WHERE c.ownership_class='managed'"
        ).fetchall()
    require(len(rows) == 1, "Native lifecycle requires one managed destination.")
    row = rows[0]
    require(row[:5] == (cluster_id, 1, f"https://{address}:6443",
                       identity["k3s_version"], identity["k3s_sha256"]),
            "The live registration does not match the reviewed native node and k3s pin.")
    allowed = {"healthy", "repairing", "uninstalling", "degraded"} if journal and journal["phase"] == "applying" else {"healthy"}
    require(row[5] in allowed, "The native destination has another lifecycle operation pending.")
    require(file_digest(DATA["master-key"]) == file_digest(data / "master-key"),
            "The backup was created with a different control-plane vault key.")
    return artifact, identity, host, location


def repair_files(artifact, node, address):
    return {
        K3S: (artifact, 0o755),
        K3S_UNIT: ((FULL / K3S_UNIT.name).read_bytes(), 0o644),
        K3S_CONFIG: (CONFIG.format(node=node, address=address).encode(), 0o600),
    }


def content_digest(content):
    return digest(content) if isinstance(content, Path) else hashlib.sha256(content).hexdigest()


def retained_path(path, action, suffix):
    return path.with_name(f"{path.name}.deplj-{action}-{suffix}")


def build_plan(action, metadata, checksum, identity, host, files):
    if action == "repair":
        changes = [
            {"path": str(path), "before": file_digest(path), "after": content_digest(content),
             "mode": mode}
            for path, (content, mode) in files.items()
        ]
    else:
        changes = [{"path": str(path), "before": object_identity(path, kind), "kind": kind}
                   for path, kind in RETIRE.items()]
    suffix = hashlib.sha256(json.dumps(
        [action, checksum, host["boot_id"], changes], sort_keys=True,
    ).encode()).hexdigest()[:12]
    for change in changes:
        path = Path(change["path"])
        saved = retained_path(path, action, suffix)
        if change["before"] is not None and (action == "uninstall" or change["before"] != change["after"]):
            require(not os.path.lexists(saved), f"A previous copy already exists at {saved}.")
            change["retain_at"] = str(saved)
    plan = {
        "operation": action,
        "cluster_id": metadata["cluster_id"],
        "node_name": metadata["node_name"],
        "advertise_address": metadata["advertise_address"],
        "k3s_version": identity["k3s_version"],
        "k3s_sha256": identity["k3s_sha256"],
        "backup_created_at": metadata["created_at"],
        "backup_sha256": checksum,
        "maintenance_downtime": True,
        "retention_suffix": suffix,
        "changes": changes,
        "preserves": ["DEEPLOi state", "external clusters", "native datastore", "default local-path PVC data"],
        "leaves_k3s_enabled": action == "repair",
    }
    return {**plan, "confirmation": plan_confirmation(plan)}


def plan_confirmation(plan):
    fields = {key: value for key, value in plan.items() if key != "confirmation"}
    digest_id = hashlib.sha256(json.dumps(fields, sort_keys=True).encode()).hexdigest()
    return f"{plan['operation']}:{digest_id}"


def validate_plan(plan, files):
    action = plan["operation"]
    paths = files if action == "repair" else RETIRE
    suffix = plan["retention_suffix"]
    require(re.fullmatch(r"[a-f0-9]{12}", suffix) and plan["confirmation"] == plan_confirmation(plan),
            "The native lifecycle journal plan is invalid.")
    require([change["path"] for change in plan["changes"]] == [str(path) for path in paths],
            "The native lifecycle plan targets an unexpected path.")
    for change in plan["changes"]:
        path = Path(change["path"])
        if action == "repair":
            content, mode = files[path]
            require(change["after"] == content_digest(content) and change["mode"] == mode,
                    "The reviewed repair no longer matches the Full bundle.")
            retain = change["before"] is not None and change["before"] != change["after"]
        else:
            require(change["kind"] == RETIRE[path], "The uninstall path type changed.")
            retain = change["before"] is not None
        expected = str(retained_path(path, action, suffix)) if retain else None
        require(change.get("retain_at") == expected, "The retained path is outside the native plan.")


def replace_component(path, content, mode, change):
    actual = file_digest(path)
    expected = change["after"]
    require(content_digest(content) == expected, f"The bundled repair source changed for {path}.")
    if actual == expected and stat.S_IMODE(path.stat().st_mode) == mode:
        return
    require(actual in (change["before"], expected), f"{path} changed after review.")
    if actual == change["before"] and actual != expected and actual is not None:
        retained = Path(change["retain_at"])
        previous = file_digest(retained)
        require(previous in (None, actual), f"A different copy already exists at {retained}.")
        if previous is None:
            os.link(path, retained)
            sync_directory(path.parent)
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    source = content.open("rb") if isinstance(content, Path) else io.BytesIO(content)
    with source, tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as pending:
        staged = Path(pending.name)
        try:
            shutil.copyfileobj(source, pending)
            pending.flush()
            os.fchmod(pending.fileno(), mode)
            os.fsync(pending.fileno())
            require(digest(staged) == expected, f"The staged repair digest changed for {path}.")
            staged.replace(path)
            sync_directory(path.parent)
        finally:
            staged.unlink(missing_ok=True)


def retire_component(path, kind, change):
    actual = object_identity(path, kind)
    before = change["before"]
    if before is None:
        require(actual is None, f"{path} appeared after review.")
        return
    saved = Path(change["retain_at"])
    retained = object_identity(saved, kind)
    if actual is None:
        require(retained == before, f"The retained copy of {path} is missing or changed.")
        return
    require(actual == before and retained is None, f"{path} or its retention path changed after review.")
    path.rename(saved)
    sync_directory(path.parent)


def apply(plan, identity, files):
    action = plan["operation"]
    journal = {"schema": 1, "phase": "applying", "plan": plan}
    save_journal(journal, JOURNAL)
    record_cluster(plan, None, "repairing" if action == "repair" else "uninstalling")
    if action == "repair":
        for change in plan["changes"]:
            path = Path(change["path"])
            replace_component(path, *files[path], change)
        command("systemctl", "daemon-reload", timeout=30)
        verify_k3s(plan["node_name"], identity["k3s_version"])
        record_cluster(plan, identity, "healthy", operation_status="repaired")
        start_full_services(UNITS)
    else:
        for change in plan["changes"]:
            retire_component(Path(change["path"]), change["kind"], change)
        command("systemctl", "daemon-reload", timeout=30)
        require(systemd_value(K3S_UNIT.name, "LoadState") == "not-found",
                "The k3s unit still exists after uninstall.")
        record_cluster(plan, identity, "degraded", connection_status="disconnected",
                       operation_status="uninstalled")
        start_full_services(UNITS[1:])
    journal["phase"] = "completed"
    save_journal(journal, JOURNAL)
    print(json.dumps({"operation": action, "status": "completed", "cluster_id": plan["cluster_id"]}))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("repair", "uninstall"))
    parser.add_argument("--identity", required=True, type=Path)
    parser.add_argument("--archive", required=True, type=Path)
    parser.add_argument("--confirm", help="Exact confirmation returned by review.")
    args = parser.parse_args()
    with offline_environment() as scratch:
        offline_source((*RETIRE, Path("/var/lib/kubelet"), Path("/run/k3s")), allow_missing_k3s=True)
        check_service_layout()
        transition = load_transition()
        require(not transition or transition["phase"] not in ("upgrading", "rolling_back"),
                "Resume or roll back the interrupted native version transition first.")
        journal = load_journal()
        data, metadata, checksum = stage_backup(args, scratch)
        artifacts = bundle_artifacts()
        artifact, identity, host, location = validate_checkpoint(data, metadata, artifacts, journal)
        files = repair_files(artifact, *location[:2])
        if journal and journal["phase"] == "applying":
            plan = journal["plan"]
            require(plan["operation"] == args.action and plan["backup_sha256"] == checksum
                    and plan["cluster_id"] == metadata["cluster_id"],
                    "Resume the pending native operation with its original backup.")
        else:
            require((DATA["server"] / "db/state.db").is_file(),
                    "Native lifecycle requires the existing SQLite datastore.")
            if args.action == "repair":
                observed = file_digest(K3S)
                other_pins = {pin for _, pin in artifacts.values()} - {identity["k3s_sha256"]}
                require(observed not in other_pins, "Use reviewed rollback to change the installed k3s pin.")
            else:
                require(native_location() == location and file_digest(K3S) == identity["k3s_sha256"],
                        "Repair the native k3s files before uninstalling.")
                require(metadata.get("boot_id") == host["boot_id"],
                        "Create and verify an encrypted backup in this cold maintenance window.")
                verify_current_checkpoint(data)
                require(checkpoint_credential(DATABASE, metadata["cluster_id"]) ==
                        checkpoint_credential(data / "control-plane/deplj.db", metadata["cluster_id"]),
                        "Create a cold backup with the current credential state before uninstalling.")
            plan = build_plan(args.action, metadata, checksum, identity, host, files)
        validate_plan(plan, files)
        print(json.dumps(plan, indent=2), flush=True)
        if args.confirm is None:
            return
        require(args.confirm == plan["confirmation"], "Confirmation must match this exact native lifecycle plan.")
        apply(plan, identity, files)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, IndexError, OSError, RuntimeError,
            subprocess.SubprocessError, tarfile.TarError, sqlite3.Error) as error:
        raise SystemExit(f"DEEPLOi Full lifecycle: {error}") from None
