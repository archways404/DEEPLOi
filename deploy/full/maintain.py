#!/usr/bin/env python3
"""Review and run an offline k3s upgrade or rollback for native DEEPLOi Full."""

import argparse
from contextlib import closing
import datetime
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tarfile
import tempfile
import time

from recovery import (
    DATA, FULL, NATIVE_LIFECYCLE_JOURNAL, K3S, UNITS, bundle_artifacts, bundle_identity, command, digest,
    host_identity, installed_identity, managed_cluster, native_location,
    offline_environment, offline_source, require, stage_backup, sync_directory,
)


UPGRADES = {"v1.37.2+k3s1": "v1.37.3+k3s1"}
DATABASE = DATA["control-plane"] / "deplj.db"
JOURNAL = Path("/var/lib/deplj-host/native-k3s-transition.json")
KUBECONFIG = "/etc/rancher/k3s/k3s.yaml"
RUNTIME = {
    "agent": Path("/var/lib/rancher/k3s/agent"),
    "kubelet": Path("/var/lib/kubelet"),
}
RESTORE_PATHS = {name: DATA[name] for name in ("server", "node", "storage")} | RUNTIME


def load_journal():
    if not os.path.lexists(JOURNAL):
        return None
    require(JOURNAL.is_file() and not JOURNAL.is_symlink() and JOURNAL.stat().st_size <= 32768,
            "The native maintenance journal is invalid.")
    journal = json.loads(JOURNAL.read_text())
    require(journal.get("schema") == 1 and journal.get("phase") in (
        "upgrading", "upgraded", "rolling_back", "rolled_back",
    ), "The native maintenance journal is invalid.")
    return journal


def save_journal(journal, destination=None):
    destination = JOURNAL if destination is None else destination
    with tempfile.NamedTemporaryFile(mode="w", dir=destination.parent, delete=False) as pending:
        path = Path(pending.name)
        try:
            json.dump(journal, pending, indent=2)
            pending.flush()
            os.fsync(pending.fileno())
            path.replace(destination)
            sync_directory(destination.parent)
        finally:
            path.unlink(missing_ok=True)


def check_live_database():
    require(DATABASE.is_file() and not DATABASE.is_symlink() and not DATABASE.parent.is_symlink(),
            "Native maintenance requires the installed DEEPLOi database.")
    for suffix in ("-wal", "-shm"):
        sidecar = DATABASE.with_name(DATABASE.name + suffix)
        require(not os.path.lexists(sidecar) or (sidecar.is_file() and not sidecar.is_symlink()),
                "Native maintenance requires regular SQLite sidecar files.")


def validate_checkpoint(data, metadata, location, artifacts):
    previous_version = metadata["k3s_version"]
    require(previous_version in UPGRADES, "This checkpoint has no supported native upgrade path.")
    previous_artifact, previous = bundle_identity(previous_version, artifacts)
    upgrade_artifact, upgrade = bundle_identity(UPGRADES[previous_version], artifacts)
    require(all(metadata.get(key) == value for key, value in previous.items()),
            "Use the Full maintenance bundle that matches the checkpoint.")
    _, address, _ = location
    require((metadata["node_name"], metadata["advertise_address"], metadata["public_origin"]) == location,
            "The checkpoint belongs to a different native host configuration.")
    host = host_identity()
    require(metadata.get("machine_id") == host["machine_id"],
            "The checkpoint must have been created on this host.")
    require(datetime.datetime.fromisoformat(metadata["created_at"]).tzinfo is not None,
            "Invalid checkpoint creation time.")
    cluster_id = managed_cluster(data / "control-plane/deplj.db", previous, address)
    require(cluster_id == metadata["cluster_id"], "The checkpoint contains a different managed cluster.")
    current = installed_identity(artifacts)
    require(current["k3s_version"] in (previous_version, upgrade["k3s_version"]),
            "The installed k3s version is outside the reviewed transition.")
    # Verify the currently installed host still owns exactly this managed registration.
    check_live_database()
    with closing(sqlite3.connect(DATABASE.as_uri() + "?mode=ro", uri=True)) as db:
        db.execute("PRAGMA trusted_schema = OFF")
        rows = db.execute(
            "SELECT c.id, m.configuration_json, c.node_count FROM clusters c "
            "JOIN managed_cluster_installations m ON m.cluster_id = c.id "
            "WHERE c.ownership_class = 'managed'"
        ).fetchall()
    require(len(rows) == 1 and rows[0][0] == cluster_id and rows[0][2] == 1
            and json.loads(rows[0][1]).get("advertise_address") == address,
            "The host must contain the same single-node managed destination.")
    require(digest(DATA["master-key"]) == digest(data / "master-key"),
            "The checkpoint was created with a different control-plane vault key.")
    return (previous_artifact, previous), (upgrade_artifact, upgrade), current, host


def checkpoint_credential(database, cluster_id):
    with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)) as db:
        db.execute("PRAGMA trusted_schema = OFF")
        credential = db.execute(
            "SELECT s.id, s.nonce, s.ciphertext FROM clusters c "
            "JOIN secrets s ON s.id = c.kubeconfig_secret_id WHERE c.id = ?",
            (cluster_id,),
        ).fetchone()
        require(credential is not None, "Rollback requires a stored native cluster credential.")
        has_rotations = db.execute(
            "SELECT 1 FROM sqlite_schema WHERE type = 'table' "
            "AND name = 'managed_cluster_credential_rotations'"
        ).fetchone()
        rotation = None
        if has_rotations:
            rotation = db.execute(
                "SELECT generation, previous_generation, previous_fingerprint, plan_id, phase "
                "FROM managed_cluster_credential_rotations WHERE cluster_id = ?",
                (cluster_id,),
            ).fetchone()
    return credential, rotation


def require_rollback_credential(checkpoint_db, cluster_id):
    require(checkpoint_credential(DATABASE, cluster_id) == checkpoint_credential(checkpoint_db, cluster_id),
            "Native credential rotation changed after the checkpoint. Rollback would restore old token secrets.")

def verify_current_checkpoint(data):
    for name in ("state.db", "state.db-wal"):
        archived = data / "server/db" / name
        current = DATA["server"] / "db" / name
        require(current.is_file() == archived.is_file() and
                (not current.is_file() or digest(current) == digest(archived)),
                "The SQLite checkpoint differs from current k3s state. Create a fresh offline backup.")


def transition_plan(action, metadata, checksum, previous, upgrade, current, host, journal):
    checkpoint = {
        "cluster_id": metadata["cluster_id"],
        "node_name": metadata["node_name"],
        "advertise_address": metadata["advertise_address"],
        "backup_created_at": metadata["created_at"],
        "backup_sha256": checksum,
        "previous": {"version": previous["k3s_version"], "sha256": previous["k3s_sha256"]},
        "upgrade": {"version": upgrade["k3s_version"], "sha256": upgrade["k3s_sha256"]},
    }
    if action == "upgrade":
        require(not journal or journal["phase"] == "rolled_back",
                "A previous native upgrade is recorded. Complete its rollback before another upgrade.")
        require(current["k3s_version"] == previous["k3s_version"],
                "The installed k3s version does not match the pre-upgrade checkpoint.")
        require(metadata.get("boot_id") == host["boot_id"],
                "Create the pre-upgrade backup during this cold maintenance window.")
        effects = ["Replace the pinned k3s binary and verify the upgraded node and core deployments."]
    else:
        require(journal and journal["phase"] in ("upgrading", "upgraded", "rolling_back")
                and journal.get("checkpoint") == checkpoint,
                "Rollback requires the exact checkpoint from this host's recorded upgrade.")
        effects = [
            "Replace the k3s binary with the previous pin.",
            "Rewind Kubernetes state and default local-path volumes to the checkpoint.",
            "Retain the displaced k3s state and runtime directories beside their original paths.",
            "Keep the current DEEPLOi database, vault, and owner.",
        ]
    plan = {"operation": action, **checkpoint, "effects": effects, "maintenance_downtime": True}
    plan_id = hashlib.sha256(json.dumps(plan, sort_keys=True).encode()).hexdigest()
    return checkpoint, {**plan, "confirmation": f"{action}:{plan_id}"}


def install_pin(artifact, identity):
    # Stage on the destination filesystem so the binary never appears partially written.
    with tempfile.TemporaryDirectory(prefix=".deplj-k3s-", dir=K3S.parent) as directory:
        staged = Path(directory) / "k3s"
        command("install", "-o", "root", "-g", "root", "-m", "0755", artifact, staged)
        require(digest(staged) == identity["k3s_sha256"], "The staged k3s digest changed.")
        with staged.open("rb") as stream:
            os.fsync(stream.fileno())
        staged.replace(K3S)
        sync_directory(K3S.parent)


def rollback_paths(data, journal):
    suffix = journal["rollback_id"][:12]
    for name, destination in RESTORE_PATHS.items():
        progress = journal["paths"]
        saved = destination.with_name(f"{destination.name}.before-deplj-rollback-{suffix}")
        if name not in progress:
            require(not os.path.lexists(saved), f"A previous copy already exists at {saved}.")
            progress[name] = {"existed": os.path.lexists(destination), "complete": False}
            save_journal(journal)
        step = progress[name]
        if step["complete"]:
            continue
        source = data / name
        if step["existed"] and not os.path.lexists(saved):
            require(destination.is_dir() and not destination.is_symlink(),
                    f"Expected a native directory at {destination}.")
            destination.rename(saved)
            sync_directory(destination.parent)
        if name not in RUNTIME and source.exists() and not os.path.lexists(destination):
            destination.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            with tempfile.TemporaryDirectory(prefix=".deplj-rollback-", dir=destination.parent) as directory:
                staged = Path(directory) / name
                command("cp", "-aT", "--", source, staged)
                command("sync", "-f", staged)
                staged.rename(destination)
                sync_directory(destination.parent)
        step["complete"] = True
        save_journal(journal)


def verify_k3s(node, version):
    command("systemctl", "start", "k3s.service", timeout=360)

    def kubectl(*args):
        return command(K3S, "kubectl", f"--kubeconfig={KUBECONFIG}", *args, timeout=205,
                       stdout=subprocess.PIPE, text=True).stdout

    ready_deadline = time.monotonic() + 90
    while True:
        ready = subprocess.run(
            [K3S, "kubectl", f"--kubeconfig={KUBECONFIG}", "get", "--raw=/readyz", "--request-timeout=8s"],
            capture_output=True, text=True, timeout=15,
        )
        if ready.returncode == 0 and ready.stdout.strip() == "ok":
            break
        require(time.monotonic() < ready_deadline, "The k3s API did not report readiness.")
        time.sleep(3)
    server = json.loads(kubectl("version", "-o", "json", "--request-timeout=15s"))
    require(server["serverVersion"]["gitVersion"] == version, "The running k3s version is incorrect.")
    deadline = time.monotonic() + 180
    while True:
        nodes = json.loads(kubectl("get", "nodes", "-o", "json", "--request-timeout=15s"))["items"]
        require(len(nodes) <= 1, "Native maintenance requires one k3s node.")
        if nodes:
            observed = nodes[0]
            require(observed["metadata"]["name"] == node, "The running k3s node does not match the checkpoint.")
            if observed["status"]["nodeInfo"]["kubeletVersion"] == version and any(
                item["type"] == "Ready" and item["status"] == "True"
                for item in observed["status"]["conditions"]
            ):
                break
        require(time.monotonic() < deadline, "The node did not report Ready on the expected k3s version.")
        time.sleep(3)
    command("/bin/sh", FULL / "pin-k3s-metrics-server.sh", K3S, KUBECONFIG, "/opt/deplj/bin/kubectl", timeout=150)
    for deployment in ("coredns", "local-path-provisioner", "metrics-server"):
        kubectl("-n", "kube-system", "rollout", "status", f"deployment/{deployment}", "--timeout=180s")


def record_cluster(plan, identity, status, *, connection_status="not_tested", operation_status=None):
    timestamp = datetime.datetime.now(datetime.timezone.utc).isoformat()
    version = identity["k3s_version"] if identity else None
    checksum = identity["k3s_sha256"] if identity else None
    owner = DATABASE.stat()
    with closing(sqlite3.connect(DATABASE)) as db, db:
        db.execute("PRAGMA trusted_schema = OFF")
        updated = db.execute(
            "UPDATE managed_cluster_installations SET lifecycle_status = ?, "
            "k3s_version = COALESCE(?, k3s_version), k3s_sha256 = COALESCE(?, k3s_sha256), "
            "current_operation_json = ?, last_backup_id = ?, last_backup_at = ?, "
            "upgrade_version = ?, updated_at = ? WHERE cluster_id = ?",
            (status, version, checksum,
             json.dumps({"operation": plan["operation"], "status": operation_status or status, "confirmation": plan["confirmation"]}),
             plan["backup_sha256"], plan["backup_created_at"], UPGRADES.get(version),
             timestamp, plan["cluster_id"]),
        )
        require(updated.rowcount == 1, "The managed registration disappeared during maintenance.")
        db.execute(
            "UPDATE clusters SET kubernetes_version = COALESCE(?, kubernetes_version), "
            "status = ?, last_checked_at = NULL, last_error = NULL, updated_at = ? "
            "WHERE id = ? AND ownership_class = 'managed'",
            (version, connection_status, timestamp, plan["cluster_id"]),
        )
    for suffix in ("-wal", "-shm"):
        sidecar = DATABASE.with_name(DATABASE.name + suffix)
        if os.path.lexists(sidecar):
            os.chown(sidecar, owner.st_uid, owner.st_gid, follow_symlinks=False)


def start_full_services(units):
    command("systemctl", "enable", "--now", "--no-block", *units)
    command("curl", "--silent", "--show-error", "--fail", "--retry", "30",
            "--retry-connrefused", "--retry-delay", "2", "--max-time", "2",
            "http://127.0.0.1:8080/health/ready", stdout=subprocess.DEVNULL, timeout=125)


def apply_transition(plan, checkpoint, identity, artifact, data, journal):
    action = plan["operation"]
    if action == "upgrade":
        journal = {"schema": 1, "phase": "upgrading", "checkpoint": checkpoint}
    else:
        rollback_id = plan["confirmation"].split(":")[1]
        if journal["phase"] == "rolling_back":
            require(journal.get("rollback_id") == rollback_id, "The interrupted rollback plan changed.")
        else:
            journal.update(phase="rolling_back", rollback_id=rollback_id, paths={})
    save_journal(journal)

    record_cluster(plan, None, "upgrading" if action == "upgrade" else "restoring")
    if action == "rollback":
        rollback_paths(data, journal)
    install_pin(artifact, identity)
    verify_k3s(plan["node_name"], identity["k3s_version"])
    record_cluster(plan, identity, "healthy")
    start_full_services(UNITS)
    journal["phase"] = "upgraded" if action == "upgrade" else "rolled_back"
    save_journal(journal)
    print(f"Native k3s is ready on {identity['k3s_version']}. Verify the managed connection and workloads.")


def require_no_pending_lifecycle():
    path = NATIVE_LIFECYCLE_JOURNAL
    if not os.path.lexists(path):
        return
    require(path.is_file() and not path.is_symlink() and path.stat().st_size <= 32768,
            "The native lifecycle journal is invalid.")
    entry = json.loads(path.read_text())
    require(entry.get("schema") == 1 and entry.get("phase") == "completed",
            "Complete the pending native repair or uninstall before changing the k3s version.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("upgrade", "rollback"))
    parser.add_argument("--identity", required=True, type=Path)
    parser.add_argument("--archive", required=True, type=Path)
    parser.add_argument("--confirm", help="Exact confirmation returned by a successful review.")
    args = parser.parse_args()
    with offline_environment() as scratch:
        require_no_pending_lifecycle()
        offline_source(tuple(RUNTIME.values()))
        artifacts = bundle_artifacts()
        data, metadata, checksum = stage_backup(args, scratch)
        location = native_location()
        previous, upgrade, current, host = validate_checkpoint(data, metadata, location, artifacts)
        journal = load_journal()
        checkpoint, plan = transition_plan(args.action, metadata, checksum, previous[1], upgrade[1],
                                           current, host, journal)
        if args.action == "upgrade":
            managed_cluster(DATABASE, current, location[1])
            verify_current_checkpoint(data)
        else:
            require_rollback_credential(data / "control-plane/deplj.db", metadata["cluster_id"])
        print(json.dumps(plan, indent=2), flush=True)
        if args.confirm is None:
            return
        require(args.confirm == plan["confirmation"], "Confirmation must match this exact native maintenance plan.")
        artifact, identity = upgrade if args.action == "upgrade" else previous
        apply_transition(plan, checkpoint, identity, artifact, data, journal)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, IndexError, OSError, RuntimeError, subprocess.SubprocessError,
            tarfile.TarError, sqlite3.Error) as error:
        raise SystemExit(f"DEEPLOi Full maintenance: {error}") from None
