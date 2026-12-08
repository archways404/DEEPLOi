#!/usr/bin/env python3
"""Inventory native k3s nodes and storage before planning recovery."""

import argparse
import json
import subprocess

from enroll import ROLES, nodes, read_private, ready_node, server_context
from recovery import NATIVE_ENROLLMENTS, bundle_artifacts, native_host_lock, require
from remove_worker import list_resources, local_volume_elsewhere, ready


def review(context, members, records, volumes):
    by_name = {node["metadata"]["name"]: node for node in members}
    server = context["server_node"]
    other_nodes = []

    for name in sorted((by_name.keys() | records.keys()) - {server}):
        node = by_name.get(name)
        record = records.get(name)
        if record:
            plan = record["plan"]
            require(plan["node"] == name, "An enrollment file does not match its node name.")
            same_cluster = all(plan.get(key) == context[key] for key in ("cluster_id", "server", "server_node", "ca_hash"))
            if not same_cluster:
                enrollment = "different_cluster"
            elif record.get("removal"):
                enrollment = "removal_in_progress"
            elif record["phase"] != "verified":
                enrollment = "pending"
            elif node is None:
                enrollment = "missing"
            elif node["metadata"]["uid"] != record.get("node_uid") or ROLES.intersection(node["metadata"].get("labels", {})):
                enrollment = "identity_changed"
            elif plan["k3s_sha256"] != context["k3s_sha256"] or not ready_node(node, plan["address"], plan["k3s_version"]):
                enrollment = "check_address_readiness_and_pin"
            else:
                enrollment = "verified"
        else:
            enrollment = "untracked"

        other_nodes.append({
            "node": name,
            "uid": node["metadata"]["uid"] if node else None,
            "ready": ready(node) if node else False,
            "control_plane_role": bool(node and ROLES.intersection(node["metadata"].get("labels", {}))),
            "kubelet_version": node["status"].get("nodeInfo", {}).get("kubeletVersion") if node else None,
            "enrollment": enrollment,
        })

    storage = []
    for volume in sorted(volumes, key=lambda item: item["metadata"]["name"]):
        spec = volume["spec"]
        claim = spec.get("claimRef", {})
        local = "local" in spec or "hostPath" in spec
        possible_nodes = []
        if local:
            possible_nodes = sorted(
                name for name, node in by_name.items() if not local_volume_elsewhere(volume, node)
            )
        storage.append({
            "volume": volume["metadata"]["name"],
            "claim": f"{claim['namespace']}/{claim['name']}" if "namespace" in claim and "name" in claim else None,
            "storage_class": spec.get("storageClassName"),
            "recovery": "node_local" if local else "storage_provider",
            "possible_nodes": possible_nodes,
        })

    return {
        "cluster_id": context["cluster_id"],
        "server": server,
        "server_version": context["k3s_version"],
        "single_node_cold_maintenance_blocked_by_topology": bool(other_nodes or records),
        "other_nodes": other_nodes,
        "persistent_volumes": storage,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.parse_args()
    with native_host_lock():
        members = nodes()
        context = server_context(bundle_artifacts(), members)
        records = {path.stem: read_private(path) for path in sorted(NATIVE_ENROLLMENTS.glob("*.json"))}
        result = review(context, members, records, list_resources("persistentvolumes"))
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, IndexError, OSError, RuntimeError, subprocess.SubprocessError) as error:
        raise SystemExit(f"DEEPLOi Full recovery topology: {error}") from None
