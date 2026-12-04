# DEPLj Full lifecycle boundary

DEPLj currently ships the **Connect** distribution: the containerized control plane can manage Docker and attach external Kubernetes clusters without owning their host lifecycle. **DEPLj Full** is being built as a separate clean-Linux installation mode. Full must keep the control plane outside the k3s cluster so diagnostics, backup, and recovery remain available while Kubernetes is unhealthy.

The [Full preview bundle](../deploy/full/README.md#install-from-the-bundle) packages the unprivileged control-plane service, typed helper, and pinned k3s and kubectl binaries. Its installer starts the two DEPLj services. First-run owner setup then opens the reviewed k3s installation in the console.

## Implemented foundation

`deplj-host-helper preflight` is a separate binary and the first host-side contract. It performs no mutation and emits human-readable or stable JSON output. Required checks cover:

- Linux, Ubuntu 24.04 LTS or Debian 12/13, and x86_64;
- systemd as PID 1, a Linux kernel at least 6.1, CPU and memory cgroup controllers, and a physical host or full VM outside a container environment;
- at least 2 logical CPU cores, 4 GiB RAM, and 20 GiB free below `/var/lib`;
- host DNS configuration and installer commands;
- existing k3s, RKE2, kubelet, MicroK8s, or Rancher data paths; and
- readable TCP/UDP listener evidence and collisions on the API, local API, kubelet, and embedded-etcd ports.

The helper reports remediation per failing check and fails closed. A 4–8 GiB host receives a non-blocking headroom warning. The preflight does not weaken a firewall, download an artifact, write sysctls, load modules, install a service, or adopt an existing cluster.

## Pinned artifact policy

The first target is k3s `v1.37.2+k3s1` for Linux amd64. DEPLj records the official release URL and SHA-256 in compiled source. The bundle preloads the verified binary into the helper's artifact store. The helper rehashes the bytes before installing k3s and records the version and digest.

This version includes Metrics Server upstream, but DEPLj must still verify `metrics.k8s.io`, scheduling, DNS, storage, and workload readiness before marking a managed destination healthy. The presence of a bundled component is not acceptance evidence.

## Authenticated host service

The browser and current DEPLj worker are not a host root boundary. `deplj-host-helper serve` now establishes the service seam at the fixed `/run/deplj/host-helper.sock` path. It reads a root-owned, non-writable `/etc/deplj/host-helper.json` containing one allowed unprivileged UID and authenticates each connection with kernel Unix peer credentials. The `root:deplj` socket mode controls reachability; the numeric UID is the authorization decision. There is no network listener or bearer credential.

Protocol `deplj.host.v1` accepts one newline-delimited JSON request no larger than 16 KiB with exactly `protocol`, UUID `request_id`, and an enum `operation`. `status`, `preflight`, and `plan_install` return bounded structured JSON without mutation. The install planner accepts only a validated DNS node name and usable IPv4 address, reruns preflight, and returns a content-addressed plan containing the pinned artifact, exact directories/files/modes/hashes, a reviewed k3s systemd unit, service transition, and required API/node/scheduling/DNS/storage/metrics/credential probes. It deliberately disables bundled Traefik and ServiceLB while retaining CoreDNS, local storage, Metrics Server, and network policy. Unknown fields, command strings, argument arrays, paths, environment variables, shell fragments, unsupported versions, and unauthorized peer UIDs fail closed.

The helper runs one mutating request at a time. Another mutation receives a retryable conflict while status, preflight, and plan requests remain available.

`execute_install` is the first mutating operation. It accepts only the same node identity/address, the reviewed 64-character plan ID, and the exact confirmation `install:<plan-id>`. It re-plans from a fresh preflight and refuses stale IDs or any blocker before creating an operation journal. The helper then advances only through `preflight`, `download`, `digest`, `binary`, `configuration`, and `service`: the verified artifact is rehashed immediately before a non-overwriting fixed-path publication, config and unit files use same-directory staging and cannot replace an existing object, and service control uses fixed direct `systemctl` invocations to reload units, enable k3s, and queue its start.

`verify_install` requires `verify:<operation-id>:<plan-id>` and resumes only that exact active journal at its `api` stage. If systemd is still activating the service, the request reports a conflict without advancing the journal. Once the service is active, it checks the pinned server version and waits for the node to become Ready before creating `deplj-system-acceptance`. Two pods use a digest-pinned Linux AMD64 Kubernetes BusyBox test image. Each retries DNS and reports Ready only after its storage check passes. The first writes evidence to a local-path PVC. Its replacement must read that evidence and appear in `metrics.k8s.io`. The namespace is deleted on both success and the ordinary failure path, and command streams are drained with a 64 KiB bound. The response reports `complete: false` because credential provisioning and registration still need to run.

`provision_credentials` resumes the `credentials` stage only after acceptance. Its confirmation binds the operation, plan, and control-plane-selected cluster UUID. A fixed manifest creates `deplj-system`, a dedicated service account and token Secret, cluster-wide read-only discovery/metrics rules, and application-operator rights scoped only to `deplj-system`. Fixed `kubectl auth can-i` probes require node discovery and system-namespace pod access while requiring node deletion and all-namespace secret reads to remain denied. An authorization probe recognizes a denial only when it returns `no` with exit status 1. Unexpected output or command failures stop provisioning. The helper constructs an embedded-CA/token kubeconfig in memory and returns it only over the peer-authenticated socket. The receiver encrypts it through the DEPLj vault and zeroizes the transient envelope.

The control plane now provides that receiver at `POST /api/managed-host/register`. It validates a registration confirmation bound to the same three identities, requests the credential over the fixed Unix socket, removes and validates the kubeconfig server/context/token profile, encrypts it through `SecretVault`, and zeroizes its plaintext buffer. The database first persists the encrypted secret, an external/not-tested cluster, and an installing lifecycle record. Only then does the control plane invoke idempotent `complete_registration`; after the host journal reaches `succeeded`, a database transaction promotes ownership and lifecycle state to managed/connected/healthy. An interrupted API call can retry from the matching encrypted installing record, while mismatched identities and ordinary external edit/disconnect operations fail closed.

The Kubernetes UI now drives this contract as a five-stage setup rail: host evidence, reviewed content-addressed plan, explicitly confirmed service installation, disposable acceptance, and encrypted registration. Its authenticated API surface is a typed proxy over the helper socket rather than host command execution. The UI displays the exact pinned version, digest, and file/service actions, refuses installation until `install:<plan-id>` is typed, and does not claim success before the acceptance and registration responses complete. An unavailable helper is presented as a recoverable packaging/configuration state while Connect mode remains usable.

The helper also defines content-addressed `plan_namespace_grant` and `apply_namespace_grant` operations for post-install application isolation. A grant accepts only a canonical cluster UUID and dedicated non-system DNS namespace, refuses pre-existing namespaces without matching DEPLj ownership labels, and applies a fixed Namespace, Role, and RoleBinding. Permission probes require the control-plane service account to manage workloads, Secrets, and PVCs only inside that namespace while namespace deletion remains denied. The exact confirmation binds cluster, namespace, and plan identities, and the general helper CLI cannot invoke the mutation.

The authenticated control-plane endpoints persist only completed grant evidence and audit the operator. Managed environment placement and application apply both require an applied record for the exact cluster and namespace, and a database uniqueness boundary prevents two environments from claiming the same namespace on one cluster. The environment UI exposes the reviewed resources, full plan identity, exact typed confirmation, already-applied recovery state, and verified completion in both creation and placement workflows. External clusters remain on their separate operator-supplied credential path.

The current grant includes the namespaced Role, RoleBinding, ResourceQuota, and LimitRange permissions used by application guardrails. Reopen and confirm any grant created with older preview builds before redeploying. Use a version-matched control plane and host helper. The cluster overview reads nodes and granted namespaces through their separate API scopes and reports any namespace it could not observe.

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

The journal is now used by the typed install bootstrap. The checked-in helper unit provisions the fixed state/configuration directories and grants write access only to the runtime, artifact/journal, K3s binary/config/data, and systemd-unit destinations required by that operation. Each completed bootstrap step is persisted before the next begins. A failed download, digest, filesystem publication, or service start is classified in the current stage rather than erased or inferred as successful.

## Pinned artifact store

The artifact layer streams the exact compiled K3s release URL through a five-redirect allowlist limited to GitHub release hosts, enforces both declared and observed 256 MiB limits, and hashes every chunk while writing a private same-directory staging file. Empty, truncated, oversized, failed, or digest-mismatched streams remove staging data and publish nothing. Only the compiled lowercase SHA-256 can make the artifact visible: publication uses a same-filesystem hard link that cannot overwrite an existing name, followed by directory sync. An existing regular artifact is reused only after its size and complete hash are reverified; links and unverified files fail closed.

The downloader is invoked only by the confirmed install bootstrap. Its returned artifact is opened and hashed again in the separate journal `digest` stage, then hashed a third time immediately before installing `/usr/local/bin/k3s`; this closes the gap between cached evidence and host publication.

## Durable ownership record

The database has a separate `managed_cluster_installations` record for helper-owned lifecycle evidence: helper instance, lifecycle state, exact k3s version and digest, non-secret configuration, current operation summary, last backup identity/time, and available upgrade version. A cluster cannot be relabeled `managed` until that record exists. The public external-cluster endpoint refuses to update a managed record, and the ordinary disconnect path refuses managed ownership even when no workloads are assigned. The UI shows lifecycle and backup state and disables external disconnect. A future authenticated helper must be the only writer that creates and advances this record.

## Clean-host acceptance evidence

A fresh Debian 13 AMD64 cloud image was booted in an isolated QEMU VM with
systemd, two vCPUs, 4,923 MiB of memory, and a 40 GiB virtual disk.
The lab verified the cloud image checksum and built the Linux AMD64 Full
bundle from the `dev` tree at `4824699`.

The read-only installer check passed, the package started both DEPLj
services, and the first-run owner claim succeeded. The reviewed installer
queued k3s `v1.37.2+k3s1`; its only control-plane node subsequently reported
Ready. This lab used a disposable loopback control plane and generated
credentials for that installation.

The automated gate stopped before credential registration because the
acceptance Pod raced the creation of the namespace's default service account.
The acceptance manifests now create an explicit service account, and the
writer and reader both reached Ready against the live VM using that account.
The full bootstrap and managed-registration restart gate still require a
fresh run with the patched bundle.

### Cold recovery drill

The lab wrote a marker into a workload's local-path PersistentVolumeClaim.
It stopped the source services and moved an encrypted archive of the
control-plane state, k3s server state, and volume data off the VM. The
source disk was removed. A second Debian 13 AMD64 VM with a distinct
machine identity received the version-matched package and restored
archive. The drill preserved the original k3s node name and advertise
address. [K3s SQLite recovery](https://docs.k3s.io/datastore/backup-restore#backup-and-restore-with-sqlite)

The restored DEPLj owner signed in while k3s was still starting. Once k3s
reported Ready, the lab restarted the recovered deployment and read the
marker from the new Pod. Its SHA-256 matched the source marker
`5b36b648bdca26429e06ac4eda088d56b8be63c85403a9302a1f8abe9a268d17`.

The drill used a manual cold restore. Native Full still needs a reviewed
restore operation and a clean acceptance run that verifies recovery of a
registered managed destination and its stored cluster credential.

## Remaining acceptance

The preview installer, helper preflight, and guided bootstrap are implemented. The [native service restart gate](../deploy/lab/README.md#full-preview-service-restart-gate) verifies the control plane stays available during k3s loss and reconnects with its stored credential. Credential rotation, upgrades, rollback, backup/restore, repair, uninstall, node enrollment, and fresh-host failure recovery remain open in `TODO.md`.
