#!/usr/bin/env python3
"""Review, drain, and remove an enrolled native DEEPLOi Full k3s worker."""

import argparse
from datetime import timedelta
import json
import re
from pathlib import Path
import subprocess
import uuid

from enroll import (
    MAX_DOCUMENT_BYTES, PLAN_TTL_MINUTES, ROLES, encoded, kubectl, nodes,
    now, plan_id, publish, read_private, server_context, utc_timestamp,
    validate_plan, worker_member,
)
from recovery import NATIVE_ENROLLMENTS, bundle_artifacts, native_host_lock, require, sync_directory, validate_location

LEASE_GRACE = timedelta(seconds=60)


def list_resources(resource, *args):
    return json.loads(kubectl("get", resource, *args, "-o", "json"))["items"]


def ready(node):
    return any(condition["type"] == "Ready" and condition["status"] == "True"
               for condition in node["status"].get("conditions", []))


def verify_member(node, enrollment):
    require(node and node["metadata"]["uid"] == enrollment["node_uid"] and
            not ROLES.intersection(node["metadata"].get("labels", {})),
            "The original enrolled worker is absent, has been replaced, or has a control-plane role.")


def local_volume_elsewhere(volume, node):
    """Prove that every PV selector term excludes this node by name."""
    spec = volume["spec"]
    terms = (spec.get("nodeAffinity") or {}).get("required", {}).get("nodeSelectorTerms", [])
    metadata = node["metadata"]
    identity = metadata.get("labels", {}).get("kubernetes.io/hostname")

    def excludes(requirements, key, value):
        return value is not None and any(
            term["key"] == key and term["operator"] == "In" and value not in term.get("values", [])
            for term in requirements
        )

    return terms and all(
        excludes(term.get("matchExpressions", []), "kubernetes.io/hostname", identity) or
        excludes(term.get("matchFields", []), "metadata.name", metadata["name"])
        for term in terms
    )


def inspect(node):
    name = node["metadata"]["name"]
    workloads, blockers = [], []
    for pod in list_resources("pods", "-A", "--field-selector", f"spec.nodeName={name}"):
        metadata, spec = pod["metadata"], pod["spec"]
        identity = {key: metadata[key] for key in ("namespace", "name", "uid")}
        path = f'{identity["namespace"]}/{identity["name"]}'
        owners = [owner for owner in metadata.get("ownerReferences", []) if owner.get("controller")]
        if "kubernetes.io/config.mirror" in metadata.get("annotations", {}):
            blockers.append(f"Static Pod {path}")
            continue
        if any(owner["kind"] == "DaemonSet" for owner in owners) or pod.get("status", {}).get("phase") in {"Succeeded", "Failed"}:
            continue
        if not owners:
            blockers.append(f"Unmanaged Pod {path}")
        if any(set(volume).intersection({"emptyDir", "hostPath", "ephemeral"})
               for volume in spec.get("volumes", [])):
            blockers.append(f"Pod with node-local data {path}")
        workloads.append(identity)
    for volume in list_resources("persistentvolumes"):
        if (set(volume["spec"]).intersection({"local", "hostPath"}) and
                not local_volume_elsewhere(volume, node)):
            blockers.append("Local persistent volume " + volume["metadata"]["name"])
    return sorted(workloads, key=lambda pod: (pod["namespace"], pod["name"])), sorted(blockers)


def removal_review(args, node, saved, members):
    verify_member(node, saved)
    require(any(candidate["metadata"]["uid"] != saved["node_uid"] and ready(candidate) and
                not candidate["spec"].get("unschedulable") for candidate in members),
            "Keep another Ready and schedulable node available before removing this worker.")
    workloads, blockers = inspect(node)
    enrollment = saved["plan"]
    plan = {
        "schema": 1, "review_id": str(uuid.uuid4()), "reviewed_at": now().isoformat(),
        "cluster_id": enrollment["cluster_id"], "server": enrollment["server"], "node": enrollment["node"],
        "node_uid": saved["node_uid"], "enrollment_id": plan_id(enrollment),
        "workloads": workloads, "blockers": blockers,
    }
    require(len(encoded(plan)) + 1 <= MAX_DOCUMENT_BYTES, "The worker has too many reviewed resources. Reduce the workload first.")
    publish(args.plan, plan)
    identifier = plan_id(plan)
    return {**plan, "drain_confirmation": "drain:" + identifier, "remove_confirmation": "remove:" + identifier}


def store_progress(journal, saved, identifier, phase):
    publish(journal, {**saved, "removal": {"plan_id": identifier, "phase": phase}}, replace=True)


def cordon(node):
    metadata = node["metadata"]
    kubectl("patch", "node", metadata["name"], "--type=json", "--patch-file=/dev/stdin", "-o", "name", payload=[
        {"op": "test", "path": "/metadata/resourceVersion", "value": metadata["resourceVersion"]},
        {"op": "test", "path": "/metadata/uid", "value": metadata["uid"]},
        {"op": "add", "path": "/spec/unschedulable", "value": True},
    ])


def check_review(workloads, blockers, plan):
    require(not blockers, "Resolve drain blockers and review again. " + ", ".join(blockers))
    reviewed = {pod["uid"] for pod in plan["workloads"]}
    require(all(pod["uid"] in reviewed for pod in workloads), "The worker has new Pods. Review its workload again.")


def attached_volumes(node_name):
    return sorted(entry["metadata"]["name"] for entry in list_resources("volumeattachments")
                  if entry["spec"]["nodeName"] == node_name)


def drain(node, saved, journal, plan, members):
    verify_member(node, saved)
    require(any(candidate["metadata"]["uid"] != saved["node_uid"] and ready(candidate) and
                not candidate["spec"].get("unschedulable") for candidate in members),
            "Keep another Ready and schedulable node available before draining this worker.")
    identifier = plan_id(plan)
    require(not plan["blockers"], "Resolve the reviewed storage or workload blockers and review again.")
    previous = saved.get("removal", {})
    require(previous.get("phase") != "deleting", "The worker deletion is already in progress.")
    if previous.get("plan_id") != identifier:
        age = now() - utc_timestamp(plan["reviewed_at"])
        require(timedelta(0) <= age <= timedelta(minutes=PLAN_TTL_MINUTES),
                "The removal review has expired. Review it again.")
    check_review(*inspect(node), plan)
    store_progress(journal, saved, identifier, "draining")
    if not node["spec"].get("unschedulable"):
        cordon(node)
    current = worker_member(nodes(), plan)
    verify_member(current, saved)
    require(current["spec"].get("unschedulable"), "The reviewed worker is no longer cordoned.")
    workloads, blockers = inspect(current)
    check_review(workloads, blockers, plan)
    for pod in workloads:
        path = f'/api/v1/namespaces/{pod["namespace"]}/pods/{pod["name"]}/eviction'
        try:
            kubectl("create", "--raw", path, "-f", "-", payload={
                "apiVersion": "policy/v1", "kind": "Eviction",
                "metadata": {"name": pod["name"], "namespace": pod["namespace"]},
                "deleteOptions": {"preconditions": {"uid": pod["uid"]}},
            })
        except (ValueError, subprocess.SubprocessError):
            if pod in inspect(current)[0]:
                raise ValueError(f'Could not evict {pod["namespace"]}/{pod["name"]}. '
                                 'Check disruption budgets and retry the same drain.') from None
    remaining, blockers = inspect(current)
    check_review(remaining, blockers, plan)
    attachments = attached_volumes(plan["node"])
    phase = "draining" if remaining or attachments else "drained"
    store_progress(journal, saved, identifier, phase)
    return {"node": plan["node"], "phase": phase, "remaining_pods": remaining, "attached_volumes": attachments}


def remove(node, saved, journal, retired, plan):
    identifier = plan_id(plan)
    progress = saved.get("removal", {})
    require(progress.get("plan_id") == identifier and progress.get("phase") in {"drained", "deleting"},
            "Complete the matching reviewed drain before removing the worker.")
    if node is None:
        require(progress["phase"] == "deleting", "The worker was removed outside this review. Use enrollment forget.")
    else:
        verify_member(node, saved)
        require(node["spec"].get("unschedulable") and not ready(node),
                "Keep the worker cordoned, stop and disable k3s-agent on the worker, then wait for it to leave Ready.")
        lease = json.loads(kubectl("get", "lease", plan["node"], "-n", "kube-node-lease", "-o", "json"))
        renewal = utc_timestamp(lease["spec"]["renewTime"].replace("Z", "+00:00"))
        require(now() - renewal >= LEASE_GRACE, "The worker heartbeat is recent. Wait and retry after stopping the agent.")
        workloads, blockers = inspect(node)
        check_review(workloads, blockers, plan)
        require(not workloads, "Wait for all drained applications to leave the worker.")
        attachments = attached_volumes(plan["node"])
        require(not attachments, "Wait for storage to detach. " + ", ".join(attachments))
        store_progress(journal, saved, identifier, "deleting")
        kubectl("delete", "--raw", "/api/v1/nodes/" + plan["node"], "-f", "-", payload={
            "apiVersion": "v1", "kind": "DeleteOptions",
            "preconditions": {"uid": plan["node_uid"], "resourceVersion": node["metadata"]["resourceVersion"]},
        })
    require(worker_member(nodes(), plan) is None, "A Node with this name remains registered. Inspect it before retrying.")
    journal.rename(retired)
    sync_directory(journal.parent)
    return {"node": plan["node"], "node_uid": plan["node_uid"], "phase": "removed"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    for action in ("review", "drain", "remove"):
        sub = commands.add_parser(action)
        sub.add_argument("--plan", type=Path, required=True)
        if action == "review":
            sub.add_argument("--node", required=True)
        else:
            sub.add_argument("--confirm", required=True)
    args = parser.parse_args()
    with native_host_lock():
        artifacts = bundle_artifacts()
        members = nodes()
        context = server_context(artifacts, members)
        plan = {"node": args.node} if args.action == "review" else read_private(args.plan)
        node_name = plan["node"]
        require(isinstance(node_name, str) and node_name != context["server_node"], "Select a native worker.")
        address = context["server"].removeprefix("https://").removesuffix(":6443")
        validate_location(node_name, address, "http://127.0.0.1:8080")
        journal = NATIVE_ENROLLMENTS / (node_name + ".json")
        retired = None
        if args.action != "review":
            require(plan["schema"] == 1 and args.confirm == args.action + ":" + plan_id(plan),
                    "Use the exact confirmation from the removal review.")
            require(re.fullmatch(r"[a-f0-9]{64}", plan["enrollment_id"]), "Invalid enrollment ID.")
            retired = NATIVE_ENROLLMENTS / (plan["enrollment_id"] + ".retired")
        archive = args.action == "remove" and retired.exists()
        saved = read_private(retired if archive else journal)
        enrollment = saved["plan"]
        validate_plan(enrollment, artifacts)
        require(saved["phase"] == "verified" and enrollment["node"] == node_name and
                all(enrollment[key] == value for key, value in context.items()),
                "Select a verified worker from this native cluster.")
        node = worker_member(members, plan)
        if args.action == "review":
            result = removal_review(args, node, saved, members)
        else:
            require(plan["enrollment_id"] == plan_id(enrollment) and plan["node_uid"] == saved["node_uid"] and
                    (plan["cluster_id"], plan["server"]) == (context["cluster_id"], context["server"]),
                    "The review does not match the current enrollment.")
            if args.action == "drain":
                result = drain(node, saved, journal, plan, members)
            elif archive:
                require(saved.get("removal") == {"plan_id": plan_id(plan), "phase": "deleting"},
                        "The enrollment was retired with a different operation.")
                require(node is None, "A Node with this name is now registered.")
                result = {"node": node_name, "node_uid": plan["node_uid"], "phase": "removed"}
            else:
                result = remove(node, saved, journal, retired, plan)
        print(json.dumps(result, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, IndexError, OSError, RuntimeError, subprocess.SubprocessError) as error:
        raise SystemExit(f"DEEPLOi Full worker removal: {error}") from None
