#!/usr/bin/env python3
"""Prove the bundled Metrics Server and independent HPAs on a disposable Full host."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import time
import uuid

from verify_full_bootstrap import FullControlPlane, wait_until

KUBECTL = "/opt/deplj/bin/kubectl"
IMAGE = "docker.io/nginxinc/nginx-unprivileged@sha256:b5047b9b76845eac124358373c6852377c52e4b05834a47647e955dd91cb8f1e"


def kubectl(*args, manifest=None):
    return subprocess.run(
        [KUBECTL, "--kubeconfig=/etc/rancher/k3s/k3s.yaml", "--request-timeout=20s", *args],
        input=json.dumps(manifest) if manifest else None,
        capture_output=True, check=True, text=True, timeout=30,
    ).stdout


def workload(name, namespace):
    labels = {"app": name}
    return [
        {"apiVersion": "apps/v1", "kind": "Deployment",
         "metadata": {"name": name, "namespace": namespace},
         "spec": {"selector": {"matchLabels": labels}, "template": {
             "metadata": {"labels": labels}, "spec": {"containers": [{
                 "name": name, "image": IMAGE,
                 "resources": {"requests": {"cpu": "100m"}, "limits": {"cpu": "600m"}},
             }]},
         }}},
        {"apiVersion": "autoscaling/v2", "kind": "HorizontalPodAutoscaler",
         "metadata": {"name": name, "namespace": namespace},
         "spec": {"minReplicas": 1, "maxReplicas": 3,
                  "scaleTargetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": name},
                  "metrics": [{"type": "Resource", "resource": {"name": "cpu",
                               "target": {"type": "Utilization", "averageUtilization": 50}}}],
                  "behavior": {"scaleDown": {"stabilizationWindowSeconds": 30}}}},
    ]


def verify(plane, cluster_id):
    registered = next((item for item in plane.request("/clusters")["items"] if item["id"] == cluster_id), None)
    if not registered or registered["ownership_class"] != "managed":
        raise RuntimeError("The chosen cluster must be registered by the native Full helper.")
    if not plane.request(f"/clusters/{cluster_id}/test", {})["reachable"]:
        raise RuntimeError("DEEPLOi cannot reach the managed cluster.")

    server = json.loads(kubectl("version", "-o", "json"))["serverVersion"]["gitVersion"]
    metrics_path = ("-n", "kube-system", "deployment/metrics-server")
    deployment = json.loads(kubectl("get", *metrics_path, "-o", "json"))
    image = deployment["spec"]["template"]["spec"]["containers"][0]["image"]
    expected = {
        "v1.37.2+k3s1": "v0.9.0@sha256:d9862115e7c7881280d3d75ca26bda8ffc0fc213315979575bf23ce9826205c0",
        "v1.37.3+k3s1": "v0.9.1@sha256:9b0ba1926e1d3089673f45461c3c1416109dea33b3ba3434048defd380df329b",
    }
    if server not in expected or image != f"docker.io/rancher/mirrored-metrics-server:{expected[server]}":
        raise RuntimeError(f"Unexpected Metrics Server image {image} for {server}.")
    replicas = deployment["spec"]["replicas"]
    if replicas < 1:
        raise RuntimeError("Metrics Server must be running before the gate.")

    def available():
        return plane.request(f"/clusters/{cluster_id}/overview", timeout=20)["capabilities"]["resource_metrics"]

    wait_until(available, "DEEPLOi resource metrics", timeout=180)
    namespace = "deplj-hpa-" + uuid.uuid4().hex[:12]
    kubectl("create", "namespace", namespace)

    def ready(name):
        deployment = json.loads(kubectl("-n", namespace, "get", f"deployment/{name}", "-o", "json"))
        return deployment["status"].get("readyReplicas", 0)

    def only_target(count):
        control = json.loads(kubectl("-n", namespace, "get", "deployment/control", "-o", "json"))
        if control["spec"]["replicas"] != 1:
            raise RuntimeError("The control component changed replica count.")
        return ready("target") == count and control["status"].get("readyReplicas", 0) == 1

    try:
        kubectl("apply", "-f", "-", manifest={"apiVersion": "v1", "kind": "List",
                                               "items": workload("target", namespace) + workload("control", namespace)})
        wait_until(lambda: only_target(1), "the two isolated workloads", timeout=180)
        pod = kubectl("-n", namespace, "get", "pod", "-l", "app=target",
                      "-o", "jsonpath={.items[0].metadata.name}")
        deadline = int(time.time()) + 240
        kubectl("-n", namespace, "exec", pod, "--", "sh", "-c",
                f"touch /tmp/deplj-load; (while test -e /tmp/deplj-load && [ \"$(date +%s)\" -lt {deadline} ]; do :; done) </dev/null >/dev/null 2>&1 &")
        try:
            wait_until(lambda: only_target(3), "only the target scaling up to three", timeout=220)
        finally:
            kubectl("-n", namespace, "exec", pod, "--", "rm", "-f", "/tmp/deplj-load")
        wait_until(lambda: only_target(1), "the target scaling back to one", timeout=240)

        kubectl("scale", *metrics_path, "--replicas=0")
        try:
            wait_until(lambda: not available(), "DEEPLOi detecting degraded Metrics Server", timeout=180)
        finally:
            kubectl("scale", *metrics_path, f"--replicas={replicas}")
        wait_until(available, "DEEPLOi detecting recovered Metrics Server", timeout=180)
    finally:
        kubectl("delete", "namespace", namespace, "--ignore-not-found", "--wait=false")
    print(json.dumps({"k3s": server, "metrics_server": image, "target_replicas": [1, 3, 1],
                      "control_replicas": 1, "metrics_degraded_and_recovered": True}))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cluster-id", type=uuid.UUID, required=True)
    parser.add_argument("--owner", required=True)
    parser.add_argument("--password-file", type=Path, required=True)
    parser.add_argument("--confirm-disposable", action="store_true", required=True,
                        help="Confirm this host may temporarily lose its metrics API.")
    args = parser.parse_args()
    if os.geteuid() != 0 or subprocess.run(["systemd-detect-virt", "--container"], capture_output=True).returncode != 1:
        raise SystemExit("Run as root on a disposable native Full machine.")
    plane = FullControlPlane("http://127.0.0.1:8080")
    password = args.password_file.read_text().rstrip("\r\n")
    plane.csrf = plane.request("/auth/login", {"username": args.owner, "password": password})["csrf_token"]
    verify(plane, str(args.cluster_id))


if __name__ == "__main__":
    main()
