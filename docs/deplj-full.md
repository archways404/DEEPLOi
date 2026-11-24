# DEPLj Full lifecycle boundary

DEPLj currently ships the **Connect** distribution: the containerized control plane can manage Docker and attach external Kubernetes clusters without owning their host lifecycle. **DEPLj Full** is being built as a separate clean-Linux installation mode. Full must keep the control plane outside the k3s cluster so diagnostics, backup, and recovery remain available while Kubernetes is unhealthy.

## Implemented foundation

`deplj-host-helper preflight` is a separate binary and the first host-side contract. It performs no mutation and emits human-readable or stable JSON output. Required checks cover:

- Linux, Ubuntu 24.04 LTS or Debian 12/13, and x86_64;
- systemd and cgroup availability;
- at least 2 logical CPU cores, 4 GiB RAM, and 20 GiB free below `/var/lib`;
- host DNS configuration and installer commands;
- existing k3s, RKE2, kubelet, MicroK8s, or Rancher data paths; and
- collisions on the API, local API, kubelet, and embedded-etcd ports.

The helper reports remediation per failing check and fails closed. A 4–8 GiB host receives a non-blocking headroom warning. The preflight does not weaken a firewall, download an artifact, write sysctls, load modules, install a service, or adopt an existing cluster.

## Pinned artifact policy

The first target is k3s `v1.37.2+k3s1` for Linux amd64. DEPLj records the official release URL and SHA-256 in compiled source. A future installer must download to a unique staging path, verify the exact byte digest before installation, use an atomic root-owned move, and record both version and digest. Moving `stable`, `latest`, or installation-script channels are forbidden.

This version includes Metrics Server upstream, but DEPLj must still verify `metrics.k8s.io`, scheduling, DNS, storage, and workload readiness before marking a managed destination healthy. The presence of a bundled component is not acceptance evidence.

## Authenticated host service

The browser and current DEPLj worker are not a host root boundary. `deplj-host-helper serve` now establishes the service seam at the fixed `/run/deplj/host-helper.sock` path. It reads a root-owned, non-writable `/etc/deplj/host-helper.json` containing one allowed unprivileged UID and authenticates each connection with kernel Unix peer credentials. The `root:deplj` socket mode controls reachability; the numeric UID is the authorization decision. There is no network listener or bearer credential.

Protocol `deplj.host.v1` accepts one newline-delimited JSON request no larger than 16 KiB with exactly `protocol`, UUID `request_id`, and an enum `operation`. `status`, `preflight`, and `plan_install` all return bounded structured JSON without mutation. The install planner accepts only a validated DNS node name and usable IPv4 address, reruns preflight, and returns a content-addressed plan containing the pinned artifact, exact directories/files/modes/hashes, a reviewed k3s systemd unit, service transition, and required API/node/scheduling/DNS/storage/metrics/credential probes. It deliberately disables bundled Traefik and ServiceLB while retaining CoreDNS, local storage, Metrics Server, and network policy. Unknown fields, command strings, argument arrays, paths, environment variables, shell fragments, unsupported versions, and unauthorized peer UIDs fail closed. The checked-in helper unit restricts this foundation to `/run/deplj` writes and hardens the remaining host surface.

Every future privileged operation must:

1. run as a dedicated root-owned systemd service outside the DEPLj container;
2. listen on a root-controlled local Unix socket with an authenticated, versioned protocol;
3. accept only typed allowlisted lifecycle operations and reject arbitrary executable names, arguments, paths, environment variables, or shell fragments;
4. keep enrollment and recovery material out of arguments, logs, audit payloads, browser storage, and support bundles;
5. persist an operation journal before mutation and expose bounded structured progress;
6. require a verified backup and explicit destructive confirmation for restore, rollback, or uninstall; and
7. leave application volumes and external clusters untouched unless a separately reviewed data-retention action says otherwise.

No UI endpoint may claim to install, upgrade, repair, restore, or uninstall a managed cluster before the corresponding typed operation, journal, filesystem policy, recovery behavior, and failure tests exist. See [`../deploy/full/README.md`](../deploy/full/README.md) for the exact binary, config, socket, service, and client commands.

## Operation journal contract

The host library now has a bounded, versioned install journal rooted at `/var/lib/deplj-host/operations`. A new operation records its UUID, content-addressed plan, exact k3s version/digest, and the complete preflight-to-registration stage list before any stage may start. Every transition is validated as a sequential state machine and persisted through a same-directory temporary file, file sync, atomic rename on Linux, and directory sync. A restart converts a running operation or between-stage run into `interrupted`; it never infers success. Failure evidence is a fixed enum rather than arbitrary process output, so credentials cannot accidentally enter the journal through an error string. The loader bounds file size, rejects links, non-canonical IDs, path traversal, artifact drift, missing/reordered stages, and cross-field status contradictions.

This journal is implemented and tested but is not yet exposed as a mutating protocol operation. The helper unit therefore still has no write access to `/var/lib/deplj-host`, and installation remains blocked. The eventual executor must create this journal first, then persist every stage transition around its typed filesystem and service actions.

## Pinned artifact store

The artifact layer streams the exact compiled K3s release URL through a five-redirect allowlist limited to GitHub release hosts, enforces both declared and observed 256 MiB limits, and hashes every chunk while writing a private same-directory staging file. Empty, truncated, oversized, failed, or digest-mismatched streams remove staging data and publish nothing. Only the compiled lowercase SHA-256 can make the artifact visible: publication uses a same-filesystem hard link that cannot overwrite an existing name, followed by directory sync. An existing regular artifact is reused only after its size and complete hash are reverified; links and unverified files fail closed.

The downloader is also not yet connected to a protocol operation, so current helper requests still cannot access the network or alter `/var/lib`. It is the tested implementation for the journal's future `download` and `digest` stages.

## Durable ownership record

The database has a separate `managed_cluster_installations` record for helper-owned lifecycle evidence: helper instance, lifecycle state, exact k3s version and digest, non-secret configuration, current operation summary, last backup identity/time, and available upgrade version. A cluster cannot be relabeled `managed` until that record exists. The public external-cluster endpoint refuses to update a managed record, and the ordinary disconnect path refuses managed ownership even when no workloads are assigned. The UI shows lifecycle and backup state and disables external disconnect. A future authenticated helper must be the only writer that creates and advances this record.

## Remaining acceptance

The helper foundation does not complete DEPLj Full. Installation, least-privilege cluster credentials, control-plane registration, health verification, upgrades, rollback, backup/restore, repair, uninstall, node enrollment, and fresh-host failure recovery remain open in `TODO.md`.
