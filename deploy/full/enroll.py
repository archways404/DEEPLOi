#!/usr/bin/env python3
"""Review and enroll a worker on a native DEEPLOi Full k3s cluster."""

import argparse
from base64 import b64encode
from datetime import datetime, timedelta, timezone
import hashlib
import hmac
import json
import os
from pathlib import Path
import platform
import re
import secrets
import shutil
import stat
import subprocess
import tempfile

from recovery import (
    DATA, FULL, K3S, K3S_CONFIG, K3S_UNIT, NATIVE_ENROLLMENTS, bundle_artifacts, command,
    digest, installed_identity, managed_cluster, native_host_lock, native_location,
    require, sync_directory, validate_location,
)

AGENT_UNIT = Path("/etc/systemd/system/k3s-agent.service")
TOKEN_PATH = K3S_CONFIG.with_name("deplj-worker-token")
AGENT_RECEIPT = K3S_CONFIG.with_name("deplj-worker.json")
TOKEN_ALPHABET = "abcdefghijklmnopqrstuvwxyz0123456789"
TOKEN_TTL_MINUTES = 20
PLAN_TTL_MINUTES = 60
MAX_DOCUMENT_BYTES = 8192
ROLES = {"node-role.kubernetes.io/" + role for role in ("control-plane", "master", "etcd")}
PLAN_FIELDS = {
    "schema", "cluster_id", "server", "server_node", "ca_hash", "node", "address",
    "k3s_version", "k3s_sha256", "nonce", "reviewed_at", "ticket_ttl_minutes",
}


def encoded(document):
    return json.dumps(document, sort_keys=True).encode()


def now():
    return datetime.now(timezone.utc).replace(microsecond=0)


def secure_parent(path):
    path = path.absolute()
    require(".." not in path.parts, "Use a canonical enrollment file path.")
    for directory in path.parents:
        entry = directory.lstat()
        require(stat.S_ISDIR(entry.st_mode) and entry.st_uid == 0 and not entry.st_mode & 0o022,
                "Use an enrollment file in a root-owned directory without group or public write access.")


def read_private(path):
    secure_parent(path)
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as stream:
        entry = os.fstat(stream.fileno())
        require(stat.S_ISREG(entry.st_mode) and entry.st_uid == 0 and entry.st_mode & 0o777 == 0o600,
                "Enrollment files must be regular root-owned files with mode 0600.")
        payload = stream.read(MAX_DOCUMENT_BYTES + 1)
    require(len(payload) <= MAX_DOCUMENT_BYTES, "Enrollment file is too large.")
    try:
        return json.loads(payload)
    except (ValueError, UnicodeError):
        raise ValueError("Invalid enrollment document.") from None


def publish(path, document, *, replace=False):
    secure_parent(path)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as stream:
        staged = Path(stream.name)
        try:
            stream.write(encoded(document) + b"\n")
            stream.flush()
            os.fsync(stream.fileno())
            if replace:
                staged.replace(path)
            else:
                os.link(staged, path)
            sync_directory(path.parent)
        finally:
            staged.unlink(missing_ok=True)


def plan_id(plan):
    return hashlib.sha256(encoded(plan)).hexdigest()


def utc_timestamp(value):
    try:
        date = datetime.fromisoformat(value)
    except (ValueError, TypeError):
        raise ValueError("Invalid enrollment timestamp.") from None
    require(date.utcoffset() == timedelta(0), "Enrollment timestamps must be in UTC.")
    return date


def validate_plan(plan, artifacts):
    require(isinstance(plan, dict) and plan.keys() == PLAN_FIELDS and
            plan["schema"] == 1 and plan["ticket_ttl_minutes"] == TOKEN_TTL_MINUTES,
            "Unsupported enrollment plan.")
    require(all(isinstance(value, str) for key, value in plan.items()
                if key not in {"schema", "ticket_ttl_minutes"}), "Invalid enrollment fields.")
    require(re.fullmatch(r"https://([0-9.]+):6443", plan["server"]), "Invalid native API endpoint.")
    server_ip = plan["server"].removeprefix("https://").removesuffix(":6443")
    validate_location(plan["node"], plan["address"], "http://127.0.0.1:8080")
    validate_location(plan["server_node"], server_ip, "http://127.0.0.1:8080")
    require(plan["node"] != plan["server_node"] and plan["address"] != server_ip,
            "Worker identity and address must differ from the server.")
    require(re.fullmatch(r"[a-z0-9]{6}", plan["nonce"]) and
            re.fullmatch(r"[a-f0-9]{64}", plan["ca_hash"]), "Invalid enrollment identity.")
    require(plan["k3s_version"] in artifacts and
            artifacts[plan["k3s_version"]][1] == plan["k3s_sha256"],
            "Use the Full bundle with the reviewed k3s artifact.")
    return utc_timestamp(plan["reviewed_at"])


def kubectl(*args, payload=None):
    completed = subprocess.run(
        [str(K3S), "kubectl", "--kubeconfig=/etc/rancher/k3s/k3s.yaml",
         "--request-timeout=15s", *args],
        input=encoded(payload) if payload is not None else None, capture_output=True, timeout=20,
    )
    require(completed.returncode == 0, "The native Kubernetes API operation failed.")
    return completed.stdout


def nodes():
    return json.loads(kubectl("get", "nodes", "-o", "json"))["items"]


def node_addresses(node):
    return {entry["address"] for entry in node["status"].get("addresses", [])
            if entry["type"] == "InternalIP"}


def ready_node(node, address, version):
    return (address in node_addresses(node) and
            node["status"].get("nodeInfo", {}).get("kubeletVersion") == version and
            any(condition["type"] == "Ready" and condition["status"] == "True"
                for condition in node["status"].get("conditions", [])))


def server_context(artifacts, members):
    identity = installed_identity(artifacts)
    node, address, _ = native_location()
    cluster = managed_cluster(DATA["control-plane"] / "deplj.db", identity, address)
    server = next((item for item in members if item["metadata"]["name"] == node), None)
    require(server and ROLES.intersection(server["metadata"].get("labels", [])) and
            ready_node(server, address, identity["k3s_version"]), "The native server must be Ready.")
    # The secure token prefix pins the CA as formatted by the installed server.
    prefix = (DATA["server"] / "token").read_text().partition("::")[0]
    require(re.fullmatch(r"K10[a-f0-9]{64}", prefix), "Missing native server CA pin.")
    return {
        "cluster_id": cluster, "server": f"https://{address}:6443", "server_node": node,
        "ca_hash": prefix[3:], "k3s_version": identity["k3s_version"], "k3s_sha256": identity["k3s_sha256"],
    }


def worker_member(members, plan):
    return next((node for node in members if node["metadata"]["name"] == plan["node"]), None)


def unused_identity(members, plan):
    require(worker_member(members, plan) is None and
            all(plan["address"] not in node_addresses(node) for node in members),
            "The reviewed worker name or IPv4 address already belongs to a Kubernetes node.")


def review(args, artifacts, members, context):
    plan = {
        **context, "schema": 1, "node": args.node, "address": args.address,
        "nonce": "".join(secrets.choice(TOKEN_ALPHABET) for _ in range(6)),
        "reviewed_at": now().isoformat(), "ticket_ttl_minutes": TOKEN_TTL_MINUTES,
    }
    validate_plan(plan, artifacts)
    unused_identity(members, plan)
    publish(args.plan, plan)
    identifier = plan_id(plan)
    print(json.dumps({
        **plan, "plan_id": identifier, "confirmation": "enroll:" + identifier,
        "effects": [
            "Issue a temporary k3s agent bootstrap credential for direct transfer.",
            "Install the pinned k3s agent, its systemd unit and node configuration on the worker.",
            "Pause single-node cold maintenance until the enrollment is retired.",
        ],
    }, indent=2))


def secret_name(plan):
    return "bootstrap-token-" + plan["nonce"]


def live_secret(plan):
    response = kubectl("get", "secret", secret_name(plan), "-n", "kube-system",
                       "--ignore-not-found", "-o", "json")
    if not response:
        return None
    secret = json.loads(response)
    require(secret["metadata"].get("annotations", {}).get("deplj.io/enrollment") == plan_id(plan),
            "Bootstrap token ID collision. Review a new plan.")
    return secret


def create_token(plan, ticket):
    expiration = ticket["expires_at"].replace("+00:00", "Z")
    kubectl("create", "-f", "-", "-o", "name", payload={
        "apiVersion": "v1", "kind": "Secret", "type": "bootstrap.kubernetes.io/token",
        "metadata": {
            "name": secret_name(plan), "namespace": "kube-system",
            "annotations": {"deplj.io/enrollment": plan_id(plan)},
        },
        "stringData": {
            "token-id": plan["nonce"], "token-secret": ticket["token"].rsplit(".", 1)[1],
            "expiration": expiration, "usage-bootstrap-authentication": "true",
        },
    })


def revoke_token(plan):
    secret = live_secret(plan)
    if secret:
        kubectl("patch", "secret", secret_name(plan), "-n", "kube-system", "--type=json",
                "--patch-file=/dev/stdin", "-o", "name", payload=[
                    {"op": "test", "path": "/metadata/resourceVersion",
                     "value": secret["metadata"]["resourceVersion"]},
                    {"op": "replace", "path": "/data/expiration", "value": b64encode(b"1970-01-01T00:00:00Z").decode()},
                ])


def validate_ticket(ticket, plan):
    require(isinstance(ticket, dict) and ticket.keys() == {"plan", "expires_at", "token"} and
            ticket["plan"] == plan, "The ticket does not match the reviewed plan.")
    prefix = f'K10{plan["ca_hash"]}::{plan["nonce"]}.'
    require(isinstance(ticket["token"], str) and
            re.fullmatch(re.escape(prefix) + r"[a-z0-9]{16}", ticket["token"]),
            "Invalid worker bootstrap credential.")
    require(utc_timestamp(plan["reviewed_at"]) < utc_timestamp(ticket["expires_at"]) <=
            utc_timestamp(plan["reviewed_at"]) + timedelta(minutes=PLAN_TTL_MINUTES + TOKEN_TTL_MINUTES),
            "Worker ticket expiration is outside the reviewed window.")
    require(now() < utc_timestamp(ticket["expires_at"]), "Worker enrollment ticket has expired.")


def issue(args, plan, reviewed_at, members, journal):
    identifier = plan_id(plan)
    require(args.confirm == "enroll:" + identifier, "Enter the exact reviewed enrollment confirmation.")
    unused_identity(members, plan)
    secure_parent(journal.parent)
    journal.parent.mkdir(mode=0o700, exist_ok=True)
    secure_parent(journal)
    require(not os.path.lexists(journal.parent / (identifier + ".retired")),
            "This enrollment has been retired. Review a new plan.")
    for other in journal.parent.glob("*.json"):
        if other != journal:
            require(read_private(other)["plan"]["address"] != plan["address"],
                    "This IPv4 address has another active enrollment.")
    if os.path.lexists(journal):
        saved = read_private(journal)
        require(saved["phase"] == "issued" and saved["plan"] == plan,
                "An enrollment already exists for this worker name. Verify or cancel it first.")
        require(utc_timestamp(saved["expires_at"]) > now(), "Cancel the expired enrollment first.")
        ticket = read_private(args.ticket)
    else:
        require(timedelta(0) <= now() - reviewed_at <= timedelta(minutes=PLAN_TTL_MINUTES),
                "The enrollment review has expired. Review it again.")
        require(live_secret(plan) is None, "Bootstrap token ID collision. Review a new plan.")
        if os.path.lexists(args.ticket):
            # Resume a crash between publishing the ticket and creating its journal.
            ticket = read_private(args.ticket)
        else:
            password = "".join(secrets.choice(TOKEN_ALPHABET) for _ in range(16))
            ticket = {
                "plan": plan,
                "expires_at": (now() + timedelta(minutes=TOKEN_TTL_MINUTES)).isoformat(),
                "token": f'K10{plan["ca_hash"]}::{plan["nonce"]}.{password}',
            }
            publish(args.ticket, ticket)
        validate_ticket(ticket, plan)
        saved = {"phase": "issued", "plan": plan, "expires_at": ticket["expires_at"],
                 "ticket_sha256": hashlib.sha256(encoded(ticket)).hexdigest()}
        # The credential stays in the operator file. Journal the intent before issuing the token.
        publish(journal, saved)
    validate_ticket(ticket, plan)
    require(hmac.compare_digest(saved["ticket_sha256"], hashlib.sha256(encoded(ticket)).hexdigest()),
            "Use the originally issued worker file.")
    if live_secret(plan) is None:
        create_token(plan, ticket)
    print(json.dumps({"node": plan["node"], "ticket": str(args.ticket), "expires_at": saved["expires_at"]}))


def finish(args, plan, members, journal):
    retired = journal.parent / (plan_id(plan) + ".retired")
    if args.action in {"cancel", "forget"}:
        require(args.confirm == args.action + ":" + plan_id(plan), "Enter the exact reviewed confirmation.")
        if os.path.lexists(retired):
            print(json.dumps({"node": plan["node"], "phase": "retired"}))
            return
    saved = read_private(journal)
    require(saved["plan"] == plan, "Use the plan that issued this enrollment.")
    member = worker_member(members, plan)
    if args.action in {"cancel", "forget"}:
        expected = "issued" if args.action == "cancel" else "verified"
        require(saved["phase"] == expected and member is None,
                "Retirement requires the expected enrollment phase and no registered worker with that name.")
        revoke_token(plan)
        require(worker_member(nodes(), plan) is None, "A worker appeared during retirement.")
        journal.rename(retired)
        sync_directory(journal.parent)
        print(json.dumps({"node": plan["node"], "phase": "retired"}))
        return
    require(member and not ROLES.intersection(member["metadata"].get("labels", [])) and
            ready_node(member, plan["address"], plan["k3s_version"]) and
            utc_timestamp(member["metadata"]["creationTimestamp"].replace("Z", "+00:00")) >=
            utc_timestamp(saved["expires_at"]) - timedelta(minutes=TOKEN_TTL_MINUTES),
            "The reviewed worker has not joined as Ready with the expected address and version.")
    uid = member["metadata"]["uid"]
    require(saved.get("node_uid", uid) == uid, "The verified Kubernetes node identity changed.")
    revoke_token(plan)
    publish(journal, {**saved, "phase": "verified", "node_uid": uid}, replace=True)
    print(json.dumps({"node": plan["node"], "node_uid": uid, "phase": "verified"}))


def install_once(path, mode, *, contents=None, artifact=None):
    secure_parent(path)
    source, pinned_sha = artifact or (None, None)
    if os.path.lexists(path):
        entry = path.lstat()
        require(stat.S_ISREG(entry.st_mode) and entry.st_uid == 0 and entry.st_mode & 0o777 == mode and
                (digest(path) == pinned_sha if source else path.read_bytes() == contents),
                f"Worker path differs from the reviewed installation: {path}")
        return
    with tempfile.NamedTemporaryFile(dir=path.parent) as staged:
        if source:
            with source.open("rb") as binary:
                shutil.copyfileobj(binary, staged)
        else:
            staged.write(contents)
        staged.flush()
        if source:
            require(digest(Path(staged.name)) == pinned_sha, "The staged k3s binary does not match the reviewed pin.")
        os.fchmod(staged.fileno(), mode)
        os.fsync(staged.fileno())
        os.link(staged.name, path)
        sync_directory(path.parent)


def join(args, artifacts):
    ticket = read_private(args.ticket)
    plan = ticket["plan"]
    validate_plan(plan, artifacts)
    validate_ticket(ticket, plan)
    require(plan_id(plan) == args.plan_id, "Compare the plan ID with the server operator before joining.")
    require(not os.path.lexists(AGENT_UNIT.with_name("k3s-agent.service.d")) and
            not os.path.lexists(K3S_CONFIG.with_name("config.yaml.d")),
            "Remove custom worker service and config overrides.")
    require(platform.system() == "Linux" and platform.machine() == "x86_64" and
            Path("/run/systemd/system").is_dir(), "Enrollment requires a Linux AMD64 host with systemd.")
    interfaces = json.loads(command("ip", "-j", "-4", "address", "show", "up", capture_output=True, timeout=10).stdout)
    require(any(entry["local"] == plan["address"] for link in interfaces for entry in link.get("addr_info", [])),
            "Assign the reviewed IPv4 address to an active interface on this worker.")
    require(not any(os.path.lexists(path) for path in (K3S_UNIT, DATA["server"], Path("/etc/deplj"))),
            "Use a separate worker host without a DEEPLOi Full or k3s server installation.")
    receipt = {"plan_id": args.plan_id}
    if not os.path.lexists(AGENT_RECEIPT):
        require(not any(os.path.lexists(path) for path in (
            K3S, AGENT_UNIT, DATA["server"].parent, DATA["node"],
        )), "Use a clean host without another k3s installation.")
        secure_parent(K3S_CONFIG.parent.parent)
        if os.path.lexists(K3S_CONFIG.parent.parent):
            secure_parent(K3S_CONFIG.parent)
        K3S_CONFIG.parent.mkdir(parents=True, mode=0o700, exist_ok=True)
        secure_parent(AGENT_RECEIPT)
        require(not any(K3S_CONFIG.parent.iterdir()), "The k3s config directory must be empty.")
        publish(AGENT_RECEIPT, receipt)
    else:
        require(read_private(AGENT_RECEIPT) == receipt, "This worker already uses a different enrollment plan.")
    install_once(K3S, 0o755, artifact=artifacts[plan["k3s_version"]])
    install_once(TOKEN_PATH, 0o600, contents=(ticket["token"] + "\n").encode())
    config = {"server": plan["server"], "node-name": plan["node"],
              "node-ip": plan["address"], "token-file": str(TOKEN_PATH)}
    install_once(K3S_CONFIG, 0o600, contents=encoded(config) + b"\n")
    install_once(AGENT_UNIT, 0o644, contents=(FULL / AGENT_UNIT.name).read_bytes())
    command("systemctl", "daemon-reload", timeout=30)
    command("systemctl", "enable", "--now", "--no-block", AGENT_UNIT.name, timeout=30)
    print(json.dumps({"node": plan["node"], "phase": "starting"}))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    review_args = commands.add_parser("review", help="Review a worker on the native server.")
    review_args.add_argument("--node", required=True)
    review_args.add_argument("--address", required=True)
    for action, help_text in (
        ("issue", "Confirm enrollment and write a private bootstrap ticket."),
        ("verify", "Verify a joined worker and revoke its bootstrap ticket."),
        ("cancel", "Revoke and retire an enrollment before a worker joins."),
        ("forget", "Retire the enrollment of a removed worker."),
    ):
        sub = commands.add_parser(action, help=help_text)
        sub.add_argument("--plan", type=Path, required=True)
        if action in ("issue", "cancel", "forget"):
            sub.add_argument("--confirm", required=True)
        if action == "issue":
            sub.add_argument("--ticket", type=Path, required=True)
    review_args.add_argument("--plan", type=Path, required=True)
    worker = commands.add_parser("join", help="Install the reviewed agent on the worker.")
    worker.add_argument("--ticket", type=Path, required=True)
    worker.add_argument("--plan-id", required=True)
    args = parser.parse_args()
    with native_host_lock():
        artifacts = bundle_artifacts()
        if args.action == "join":
            join(args, artifacts)
            return
        members = nodes()
        context = server_context(artifacts, members)
        if args.action == "review":
            review(args, artifacts, members, context)
            return
        plan = read_private(args.plan)
        reviewed_at = validate_plan(plan, artifacts)
        require(all(plan[key] == value for key, value in context.items()),
                "The native server changed. Use the reviewed cluster and bundle.")
        journal = NATIVE_ENROLLMENTS / (plan["node"] + ".json")
        if args.action == "issue":
            issue(args, plan, reviewed_at, members, journal)
        else:
            finish(args, plan, members, journal)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, IndexError, OSError, RuntimeError, subprocess.SubprocessError) as error:
        raise SystemExit(f"DEEPLOi Full node enrollment: {error}") from None
