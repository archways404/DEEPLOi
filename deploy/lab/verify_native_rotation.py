#!/usr/bin/env python3
"""Verify interrupted native credential rotation on a disposable Full host."""

import argparse
import base64
import json
import os
from pathlib import Path
import subprocess
import tempfile
from uuid import UUID

from verify_full_bootstrap import FullControlPlane, RequestFailed, wait_until


def kubectl(*args, check=True):
    return subprocess.run(
        ["/usr/local/bin/k3s", "kubectl", *args],
        capture_output=True, text=True, timeout=25, check=check,
    )


def secret_token(name):
    result = kubectl("-n", "deplj-system", "get", "secret", name, "-o", "json")
    return json.loads(result.stdout)["data"]


def require_status(status, action):
    try:
        action()
    except RequestFailed as error:
        if error.status == status:
            return
        raise
    raise RuntimeError(f"Expected HTTP {status}")


def helper_ready():
    command = subprocess.run(
        ["/usr/local/libexec/deplj-host-helper", "request", "status"],
        capture_output=True, text=True, timeout=10,
    )
    return command.returncode == 0 and json.loads(command.stdout)["ok"]


def verify(args):
    if os.geteuid() != 0:
        raise RuntimeError("Run as root on the disposable native Full host")
    os.umask(0o077)
    plane = FullControlPlane("http://127.0.0.1:8080")
    password = args.password_file.read_text().rstrip("\r\n")
    plane.csrf = plane.request("/auth/login", {"username": args.owner, "password": password})["csrf_token"]
    del password
    path = f"/clusters/{args.cluster}/credential-rotation"
    probe = f"/clusters/{args.cluster}/test"
    review = plane.request(path)
    require_status(409, lambda: plane.request(path, {"confirmation": "rotate:invalid"}))

    namespace = "rotation-proof"
    grants = f"/clusters/{args.cluster}/namespace-grants"
    grant = plane.request(f"{grants}/plan", {"namespace": namespace})
    plane.request(grants, {
        "namespace": namespace, "plan_id": grant["plan_id"],
        "confirmation": f"grant:{args.cluster}:{namespace}:{grant['plan_id']}",
    })

    def restart(*units):
        subprocess.run(["systemctl", "restart", *units], check=True, timeout=90)
        wait_until(lambda: plane.request("/auth/me", timeout=10)["user"]["username"] == args.owner,
                   "the existing owner session")
        wait_until(helper_ready, "the native host helper socket")

    def rotate(plan, previous, interrupt=False):
        confirmation = {"confirmation": plan["confirmation"]}
        if interrupt:
            subprocess.run(["systemctl", "stop", "deplj-host-helper.service"], check=True, timeout=90)
            try:
                require_status(500, lambda: plane.request(path, confirmation))
                assert plane.request(path)["phase"] == "preparing"
                assert previous(True)
            finally:
                subprocess.run(["systemctl", "start", "deplj-host-helper.service"], check=True, timeout=90)
                wait_until(helper_ready, "the restarted native host helper socket")
        switched = plane.request(path, confirmation)
        assert switched["phase"] == "switched" and previous(True)
        restart("deplj.service", "deplj-host-helper.service")
        resumed = plane.request(path)
        assert resumed["phase"] == "switched" and resumed["confirmation"] == plan["confirmation"]
        complete = plane.request(path, confirmation)
        assert complete["phase"] == "completed" and complete["generation"] == switched["generation"]
        assert plane.request(path, confirmation) == complete
        wait_until(lambda: previous(False), "the previous token to be rejected")
        assert plane.request(probe, {})["reachable"]
        return plane.request(path)

    with tempfile.TemporaryDirectory(prefix="deplj-rotation-proof-") as directory:
        config = Path(directory) / "token.json"

        def probe_token(plan):
            data = secret_token(plan["previous_secret"])
            config.write_text(json.dumps({
                "apiVersion": "v1", "kind": "Config", "current-context": "proof",
                "clusters": [{"name": "native", "cluster": {"server": plan["endpoint"],
                            "certificate-authority-data": data["ca.crt"]}}],
                "users": [{"name": "rotation-proof", "user": {
                    "token": base64.b64decode(data["token"], validate=True).decode(),
                }}],
                "contexts": [{"name": "proof", "context": {"cluster": "native", "user": "rotation-proof"}}],
            }))
            return lambda allowed: check_access(config, namespace, allowed)

        next_review = rotate(review, probe_token(review), interrupt=True)
        assert next_review["previous_secret"] != review["previous_secret"]
        final = rotate(next_review, probe_token(next_review))
        assert final["previous_secret"] != next_review["previous_secret"]
        assert probe_token(final)(True)

    print(json.dumps({"cluster_id": str(args.cluster), "rotations": 2, "resume": ["preparing", "switched"],
                      "previous_tokens_rejected": True, "namespace_grant_preserved": True}))


def check_access(config, namespace, allowed):
    output = kubectl(f"--kubeconfig={config}", "-n", namespace, "get", "pods", check=False)
    if allowed:
        return output.returncode == 0
    return output.returncode != 0 and "Unauthorized" in output.stderr


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--owner", required=True)
    parser.add_argument("--password-file", required=True, type=Path)
    parser.add_argument("--cluster", required=True, type=UUID)
    verify(parser.parse_args())
