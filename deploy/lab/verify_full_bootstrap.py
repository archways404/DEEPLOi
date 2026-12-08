#!/usr/bin/env python3
"""Review and verify the managed k3s bootstrap on a disposable Linux host."""

import argparse
import http.cookiejar
import ipaddress
import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from pathlib import Path

REQUIRED_CHECKS = {
    "service_active",
    "server_version",
    "node_ready",
    "pod_scheduled",
    "cluster_dns",
    "persistent_volume_replacement",
    "resource_metrics",
    "acceptance_cleanup",
}


class RejectRedirects(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, request, file_pointer, code, message, headers, url):
        return None


class RequestFailed(RuntimeError):
    def __init__(self, path, status):
        super().__init__(f"{path} returned HTTP {status}")
        self.status = status


class FullControlPlane:
    def __init__(self, origin):
        self.origin = origin
        self.csrf = None
        self.connection = urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()),
            RejectRedirects(),
        )

    def request(self, path, body=None, timeout=900):
        headers = {"Accept": "application/json"}
        if self.csrf:
            headers["X-CSRF-Token"] = self.csrf
        data = None
        if body is not None:
            headers["Content-Type"] = "application/json"
            data = json.dumps(body).encode()
        request = urllib.request.Request(self.origin + "/api" + path, headers=headers, data=data)
        try:
            with self.connection.open(request, timeout=timeout) as response:
                return json.load(response)
        except urllib.error.HTTPError as error:
            raise RequestFailed(path, error.code) from error


def wait_until(check, description, timeout=120):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            if check():
                return
        except (urllib.error.URLError, TimeoutError, RequestFailed):
            pass
        time.sleep(2)
    raise RuntimeError(f"Timed out waiting for {description}")


def verify_service_restarts(plane, cluster_id, owner):
    if os.geteuid() != 0:
        raise RuntimeError("Run the service restart check as root on the disposable Full host")
    container = subprocess.run(
        ["systemd-detect-virt", "--container"], capture_output=True, timeout=10,
    )
    if container.returncode != 1:
        raise RuntimeError("Use a supported disposable Linux VM or physical host")

    endpoint = urllib.parse.urlsplit(plane.origin)
    port = endpoint.port or (443 if endpoint.scheme == "https" else 80)
    pid = subprocess.run(
        ["systemctl", "show", "deplj.service", "--property=MainPID", "--value"],
        check=True, capture_output=True, text=True, timeout=10,
    ).stdout.strip()
    listeners = subprocess.run(
        ["ss", "-H", "-ltnp", f"sport = :{port}"],
        check=True, capture_output=True, text=True, timeout=10,
    ).stdout
    if not pid.isdecimal() or pid == "0" or not re.search(rf"pid={pid},", listeners):
        raise RuntimeError("The origin must be served by this host's deplj.service, not a tunnel")

    def cluster():
        return next((row for row in plane.request("/clusters", timeout=10)["items"]
                     if row["id"] == cluster_id), None)

    registered = cluster()
    if not registered or registered["ownership_class"] != "managed":
        raise RuntimeError("The requested cluster is not registered as a managed Full cluster")

    def signed_in():
        who = plane.request("/auth/me", timeout=10)
        return who["user"]["username"] == owner

    def reachable():
        return plane.request(f"/clusters/{cluster_id}/test", {}, timeout=30)["reachable"]

    if not reachable():
        raise RuntimeError("The registered cluster must be healthy before restarting services")

    subprocess.run(["systemctl", "restart", "deplj.service"], check=True, timeout=90)
    wait_until(signed_in, "the owner session after restarting DEEPLOi")
    wait_until(reachable, "stored Kubernetes credentials after restarting DEEPLOi")

    try:
        subprocess.run(["systemctl", "stop", "k3s.service"], check=True, timeout=90)
        if not signed_in():
            raise RuntimeError("The control plane lost its owner session while k3s was stopped")
        if reachable():
            raise RuntimeError("The stopped k3s service still responds")
    finally:
        subprocess.run(["systemctl", "start", "--no-block", "k3s.service"], check=True, timeout=15)

    wait_until(reachable, "the managed cluster after restarting k3s", timeout=240)
    recovered = cluster()
    if not recovered or recovered["ownership_class"] != "managed":
        raise RuntimeError("The existing managed registration did not survive service restart")
    print(json.dumps({"cluster_id": cluster_id, "checks": [
        "owner_session_after_deplj_restart",
        "stored_cluster_credential_after_deplj_restart",
        "control_plane_available_during_k3s_loss",
        "same_cluster_registration_after_k3s_restart",
    ], "status": "connected"}))
    return 0


def verify(args):
    origin = urllib.parse.urlsplit(args.origin)
    if (
        origin.scheme not in {"http", "https"}
        or origin.hostname not in {"127.0.0.1", "::1", "localhost"}
        or origin.username is not None
        or origin.path not in {"", "/"}
        or origin.query
        or origin.fragment
    ):
        raise ValueError("Use the loopback origin of the disposable Full preview")

    plane = FullControlPlane(args.origin.rstrip("/"))
    password = args.password_file.read_text().removesuffix("\n").removesuffix("\r")
    plane.csrf = plane.request("/auth/login", {"username": args.owner, "password": password})["csrf_token"]
    del password
    if args.check_restarts is not None:
        return verify_service_restarts(plane, str(args.check_restarts), args.owner)
    if args.node_name is None or args.advertise_address is None:
        raise ValueError("Provide --node-name and --advertise-address for bootstrap")
    if not plane.request("/managed-host/status")["available"]:
        raise RuntimeError("The authenticated host helper is unavailable")
    preflight = plane.request("/managed-host/preflight")
    if preflight.get("schema_version") != 1 or preflight.get("mutating") is not False:
        raise RuntimeError("The helper preflight does not match the read-only schema")
    if not preflight["ready"]:
        blockers = [check["id"] for check in preflight["checks"] if check["required"] and check["status"] != "pass"]
        print(json.dumps({"ready": False, "required_blockers": blockers}))
        return 2

    node = {"node_name": args.node_name, "advertise_address": str(args.advertise_address)}
    plan = plane.request("/managed-host/plan", node)
    if plan.get("mutating") is not False or not plan["ready"] or not re.fullmatch(r"[0-9a-f]{64}", plan["plan_id"]):
        raise RuntimeError("The helper has no valid install plan")
    if args.confirm_plan is None:
        print(json.dumps(plan, indent=2))
        return 0
    if args.confirm_plan != plan["plan_id"]:
        raise RuntimeError("The install plan changed. Print and review the current plan.")

    plan_id = plan["plan_id"]
    boot = plane.request("/managed-host/execute", {**node, "plan_id": plan_id, "confirmation": f"install:{plan_id}"})
    operation_id = str(uuid.UUID(boot["operation_id"]))
    if boot["plan_id"] != plan_id or boot["phase"] not in {"service_start_queued", "service_started"}:
        raise RuntimeError("Bootstrap did not schedule the reviewed service")
    print(json.dumps({"plan_id": plan_id, "operation_id": operation_id, "phase": boot["phase"]}), flush=True)

    identities = {"plan_id": plan_id, "operation_id": operation_id}
    deadline = time.monotonic() + 600
    while True:
        try:
            accepted = plane.request("/managed-host/verify", {**identities, "confirmation": f"verify:{operation_id}:{plan_id}"})
            break
        except RequestFailed as error:
            if error.status != 409 or time.monotonic() >= deadline:
                raise
            time.sleep(5)
    if (
        any(accepted.get(key) != value for key, value in identities.items())
        or accepted["phase"] != "acceptance_verified"
        or not REQUIRED_CHECKS.issubset(accepted["checks"])
    ):
        raise RuntimeError("The requested operation is missing bootstrap acceptance evidence")
    cluster_id = str(uuid.uuid4())
    registration = plane.request("/managed-host/register", {
        **identities,
        "cluster_id": cluster_id,
        "name": args.node_name,
        "advertise_address": node["advertise_address"],
        "confirmation": f"register:{operation_id}:{plan_id}:{cluster_id}",
    })
    if (registration["id"], registration["ownership_class"], registration["lifecycle_status"]) != (
        cluster_id, "managed", "healthy"
    ):
        raise RuntimeError("The accepted cluster was not registered as healthy and managed")
    if not plane.request(f"/clusters/{cluster_id}/test", {})["reachable"]:
        raise RuntimeError("The control plane could not reach k3s with the registered credential")
    print(json.dumps({**identities, "cluster_id": cluster_id, "checks": accepted["checks"], "status": "connected"}))
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--origin", default="http://127.0.0.1:8080")
    parser.add_argument("--owner", required=True)
    parser.add_argument("--password-file", type=Path, required=True)
    parser.add_argument("--node-name")
    parser.add_argument("--advertise-address", type=ipaddress.IPv4Address)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--confirm-plan", help="Execute the reviewed plan on this disposable host")
    action.add_argument("--check-restarts", type=uuid.UUID, metavar="CLUSTER_ID",
                        help="Restart services on this disposable host and verify a previously registered cluster")
    try:
        return verify(parser.parse_args())
    except (OSError, RuntimeError, KeyError, ValueError) as error:
        print(str(error), file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
