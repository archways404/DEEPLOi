#!/usr/bin/env python3
"""Review and verify the managed k3s bootstrap on a disposable Linux host."""

import argparse
import http.cookiejar
import ipaddress
import json
import re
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

    def request(self, path, body=None):
        headers = {"Accept": "application/json"}
        if self.csrf:
            headers["X-CSRF-Token"] = self.csrf
        data = None
        if body is not None:
            headers["Content-Type"] = "application/json"
            data = json.dumps(body).encode()
        request = urllib.request.Request(self.origin + "/api" + path, headers=headers, data=data)
        try:
            with self.connection.open(request, timeout=900) as response:
                return json.load(response)
        except urllib.error.HTTPError as error:
            raise RequestFailed(path, error.code) from error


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
    parser.add_argument("--node-name", required=True)
    parser.add_argument("--advertise-address", type=ipaddress.IPv4Address, required=True)
    parser.add_argument("--confirm-plan", help="Execute the reviewed plan on this disposable host")
    try:
        return verify(parser.parse_args())
    except (OSError, RuntimeError, KeyError, ValueError) as error:
        print(str(error), file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
