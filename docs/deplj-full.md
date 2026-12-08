# DEEPLOi Full lifecycle boundary

DEEPLOi currently ships the **Connect** distribution: the containerized control plane can manage Docker and attach external Kubernetes clusters without owning their host lifecycle. **DEEPLOi Full** is being built as a separate clean-Linux installation mode. Full must keep the control plane outside the k3s cluster so diagnostics, backup, and recovery remain available while Kubernetes is unhealthy.

The [Full preview bundle](../deploy/full/README.md#install-from-the-bundle) packages the unprivileged control-plane service, typed helper, and pinned k3s and kubectl binaries. Its installer starts the two DEEPLOi services. First-run owner setup then opens the reviewed k3s installation in the console.

## Install and recover

Download the Linux AMD64 Full bundle and follow the [native installer
guide](../deploy/full/README.md#install-from-the-bundle). The setup screen opens
after the control-plane service starts. Create the owner account and then
review the pinned k3s installation.

[![DEEPLOi Full owner setup with first-run token, username, and password fields](screenshots/full-owner-setup.png)](screenshots/full-owner-setup.png)

The [native recovery guide](../deploy/full/README.md#native-backup-and-restore)
covers exporting an encrypted cold backup and reviewing its restoration on a
clean replacement. The backup carries the owner, managed destination, scoped
cluster credential, and default local-path data forward together. Restore is
run directly from the trusted bundle by the system administrator while the
control plane and k3s are offline.

For storage loss on an existing enrolled worker, use the [worker-local recovery
guide](../deploy/full/README.md#recover-worker-local-volumes). It preserves the
worker’s default local-path volume data and checks the original enrollment and
k3s pin before restoring.

### Plan recovery across hosts

The [recovery topology report](../deploy/full/README.md#review-the-recovery-topology)
matches live nodes to enrollment records and lists where local volume data may
reside. Run it before scheduling maintenance or off-host copies. The native
server and worker recovery procedures continue to have separate prerequisites.

### Native k3s maintenance

The [native maintenance guide](../deploy/full/README.md#reviewed-native-k3s-upgrade-and-rollback)
covers the reviewed upgrade from `v1.37.2+k3s1` to `v1.37.3+k3s1` and
rollback on the same host. Both operations use the cold maintenance window
and the encrypted pre-upgrade checkpoint. Rollback restores the k3s
datastore and default local-path volume data while retaining the current
DEEPLOi account and deployment records.


### Native repair and retirement

The [repair and uninstall guide](../deploy/full/README.md#reviewed-repair-and-uninstall)
covers reviewed offline repair of the current k3s pin and removal of the
native runtime. Repair leaves the datastore and volumes in place. Uninstall
moves the native files and data into reviewed retention paths while keeping
the DEEPLOi console and external destinations available after maintenance.
Both commands use the same cold backup format and host lock as native
maintenance.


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

The first target is k3s `v1.37.2+k3s1` for Linux amd64. DEEPLOi records the official release URL and SHA-256 in compiled source. The bundle preloads the verified binary into the helper's artifact store. The helper rehashes the bytes before installing k3s and records the version and digest.

This version includes Metrics Server upstream, but DEEPLOi must still verify `metrics.k8s.io`, scheduling, DNS, storage, and workload readiness before marking a managed destination healthy. The presence of a bundled component is not acceptance evidence.

## Authenticated host service

The browser and current DEEPLOi worker are not a host root boundary. `deplj-host-helper serve` now establishes the service seam at the fixed `/run/deplj/host-helper.sock` path. It reads a root-owned, non-writable `/etc/deplj/host-helper.json` containing one allowed unprivileged UID and authenticates each connection with kernel Unix peer credentials. The `root:deplj` socket mode controls reachability; the numeric UID is the authorization decision. There is no network listener or bearer credential.

Protocol `deplj.host.v1` accepts one newline-delimited JSON request no larger than 16 KiB with exactly `protocol`, UUID `request_id`, and an enum `operation`. `status`, `preflight`, and `plan_install` return bounded structured JSON without mutation. The install planner accepts only a validated DNS node name and usable IPv4 address, reruns preflight, and returns a content-addressed plan containing the pinned artifact, exact directories/files/modes/hashes, a reviewed k3s systemd unit, service transition, and required API/node/scheduling/DNS/storage/metrics/credential probes. It deliberately disables bundled Traefik and ServiceLB while retaining CoreDNS, local storage, Metrics Server, and network policy. Unknown fields, command strings, argument arrays, paths, environment variables, shell fragments, unsupported versions, and unauthorized peer UIDs fail closed.

The helper runs one mutating request at a time. Another mutation receives a retryable conflict while status, preflight, and plan requests remain available.

`execute_install` is the first mutating operation. It accepts only the same node identity/address, the reviewed 64-character plan ID, and the exact confirmation `install:<plan-id>`. It re-plans from a fresh preflight and refuses stale IDs or any blocker before creating an operation journal. The helper then advances only through `preflight`, `download`, `digest`, `binary`, `configuration`, and `service`: the verified artifact is rehashed immediately before a non-overwriting fixed-path publication, config and unit files use same-directory staging and cannot replace an existing object, and service control uses fixed direct `systemctl` invocations to reload units, enable k3s, and queue its start.

`verify_install` requires `verify:<operation-id>:<plan-id>` and resumes only that exact active journal at its `api` stage. If systemd is still activating the service, the request reports a conflict without advancing the journal. Once the service is active, it checks the pinned server version and waits for the node to become Ready before creating `deplj-system-acceptance`. Two pods use a digest-pinned Linux AMD64 Kubernetes BusyBox test image. Each retries DNS and reports Ready only after its storage check passes. The first writes evidence to a local-path PVC. Its replacement must read that evidence and appear in `metrics.k8s.io`. The namespace is deleted on both success and the ordinary failure path, and command streams are drained with a 64 KiB bound. The response reports `complete: false` because credential provisioning and registration still need to run.

`provision_credentials` resumes the `credentials` stage only after acceptance. Its confirmation binds the operation, plan, and control-plane-selected cluster UUID. A fixed manifest creates `deplj-system`, a dedicated service account and token Secret, cluster-wide read-only discovery/metrics rules, and application-operator rights scoped only to `deplj-system`. Fixed `kubectl auth can-i` probes require node discovery and system-namespace pod access while requiring node deletion and all-namespace secret reads to remain denied. An authorization probe recognizes a denial only when it returns `no` with exit status 1. Unexpected output or command failures stop provisioning. The helper constructs an embedded-CA/token kubeconfig in memory and returns it only over the peer-authenticated socket. The receiver encrypts it through the DEEPLOi vault and zeroizes the transient envelope.

The control plane now provides that receiver at `POST /api/managed-host/register`. It validates a registration confirmation bound to the same three identities, requests the credential over the fixed Unix socket, removes and validates the kubeconfig server/context/token profile, encrypts it through `SecretVault`, and zeroizes its plaintext buffer. The database first persists the encrypted secret, an external/not-tested cluster, and an installing lifecycle record. Only then does the control plane invoke idempotent `complete_registration`; after the host journal reaches `succeeded`, a database transaction promotes ownership and lifecycle state to managed/connected/healthy. An interrupted API call can retry from the matching encrypted installing record, while mismatched identities and ordinary external edit/disconnect operations fail closed.

The Kubernetes UI now drives this contract as a five-stage setup rail: host evidence, reviewed content-addressed plan, explicitly confirmed service installation, disposable acceptance, and encrypted registration. Its authenticated API surface is a typed proxy over the helper socket rather than host command execution. The UI displays the exact pinned version, digest, and file/service actions, refuses installation until `install:<plan-id>` is typed, and does not claim success before the acceptance and registration responses complete. An unavailable helper is presented as a recoverable packaging/configuration state while Connect mode remains usable.

The helper also defines content-addressed `plan_namespace_grant` and `apply_namespace_grant` operations for post-install application isolation. A grant accepts only a canonical cluster UUID and dedicated non-system DNS namespace, refuses pre-existing namespaces without matching DEEPLOi ownership labels, and applies a fixed Namespace, Role, and RoleBinding. Permission probes require the control-plane service account to manage workloads, Secrets, and PVCs only inside that namespace while namespace deletion remains denied. The exact confirmation binds cluster, namespace, and plan identities, and the general helper CLI cannot invoke the mutation.

The authenticated control-plane endpoints persist only completed grant evidence and audit the operator. Managed environment placement and application apply both require an applied record for the exact cluster and namespace, and a database uniqueness boundary prevents two environments from claiming the same namespace on one cluster. The environment UI exposes the reviewed resources, full plan identity, exact typed confirmation, already-applied recovery state, and verified completion in both creation and placement workflows. External clusters remain on their separate operator-supplied credential path.

[Reviewed credential rotation](../deploy/full/README.md#rotate-the-native-k3s-credential)
keeps the existing native k3s service account and its namespace grants. The
owner reviews the target and confirms the current plan. DEEPLOi verifies the
replacement credential, atomically commits it with rotation progress, and
then verifies the stored replacement before the helper removes the old
Secret using Kubernetes object preconditions. An interrupted rotation
resumes from its saved phase.


The current grant includes the namespaced Role, RoleBinding, ResourceQuota, and LimitRange permissions used by application guardrails. Reopen and confirm any grant created with older preview builds before redeploying. Use a version-matched control plane and host helper. The cluster overview reads nodes and granted namespaces through their separate API scopes and reports any namespace it could not observe.

Privileged lifecycle operations exposed through the console must:

1. run as a dedicated root-owned systemd service outside the DEEPLOi container;
2. listen on a root-controlled local Unix socket with an authenticated, versioned protocol;
3. accept only typed allowlisted lifecycle operations and reject arbitrary executable names, arguments, paths, environment variables, or shell fragments;
4. keep enrollment and recovery material out of arguments, logs, audit payloads, browser storage, and support bundles;
5. persist an operation journal before mutation and expose bounded structured progress;
6. require a verified backup and explicit destructive confirmation for restore, rollback, or uninstall; and
7. leave application volumes and external clusters untouched unless a separately reviewed data-retention action says otherwise.

No UI endpoint may claim to install, upgrade, repair, restore, or uninstall a managed cluster before the corresponding typed operation, journal, filesystem policy, recovery behavior, and failure tests exist. See [`../deploy/full/README.md`](../deploy/full/README.md) for the exact binary, config, socket, service, and client commands.

## Native worker enrollment

[Reviewed worker enrollment](../deploy/full/README.md#enroll-a-native-k3s-worker)
runs on the native hosts as root. The server review binds the target cluster,
CA hash, worker name and IPv4, pinned artifact, and a short ticket lifetime.
It issues an agent-only bootstrap credential into a private file for direct
transfer. The worker installs the matching pinned binary and k3s agent unit.
Server verification records the Ready worker's Node UID and revokes bootstrap
authentication. The console reads the new node through its existing managed
Kubernetes connection. Cold maintenance remains restricted to a single-node
cluster because worker-local volumes are outside that recovery layout.

[Reviewed worker removal](../deploy/full/README.md#remove-a-native-k3s-worker)
binds the cluster, enrolled Node UID, and active Pod identities to a
separate removal review. It cordons the worker, respects Pod disruption
budgets through the Eviction API, and blocks on node-local storage. The
operator shuts the worker down before the server verifies its stale heartbeat
and detached storage, deletes the exact Node, and retires its enrollment.

## Operation journal contract

The host library now has a bounded, versioned install journal rooted at `/var/lib/deplj-host/operations`. A new operation records its UUID, content-addressed plan, exact k3s version/digest, and the complete preflight-to-registration stage list before any stage may start. Every transition is validated as a sequential state machine and persisted through a same-directory temporary file, file sync, atomic rename on Linux, and directory sync. A restart converts a running operation or between-stage run into `interrupted`; it never infers success. Failure evidence is a fixed enum rather than arbitrary process output, so credentials cannot accidentally enter the journal through an error string. The loader bounds file size, rejects links, non-canonical IDs, path traversal, artifact drift, missing/reordered stages, and cross-field status contradictions.

The journal is now used by the typed install bootstrap. The checked-in helper unit provisions the fixed state/configuration directories and grants write access only to the runtime, artifact/journal, K3s binary/config/data, and systemd-unit destinations required by that operation. Each completed bootstrap step is persisted before the next begins. A failed download, digest, filesystem publication, or service start is classified in the current stage rather than erased or inferred as successful.

## Pinned artifact store

The artifact layer streams the exact compiled K3s release URL through a five-redirect allowlist limited to GitHub release hosts, enforces both declared and observed 256 MiB limits, and hashes every chunk while writing a private same-directory staging file. Empty, truncated, oversized, failed, or digest-mismatched streams remove staging data and publish nothing. Only the compiled lowercase SHA-256 can make the artifact visible: publication uses a same-filesystem hard link that cannot overwrite an existing name, followed by directory sync. An existing regular artifact is reused only after its size and complete hash are reverified; links and unverified files fail closed.

The downloader is invoked only by the confirmed install bootstrap. Its returned artifact is opened and hashed again in the separate journal `digest` stage, then hashed a third time immediately before installing `/usr/local/bin/k3s`; this closes the gap between cached evidence and host publication.

## Durable ownership record

The database has a separate `managed_cluster_installations` record for helper-owned lifecycle evidence: helper instance, lifecycle state, exact k3s version and digest, non-secret configuration, current operation summary, last backup identity/time, and available upgrade version. A cluster cannot be relabeled `managed` until that record exists. The public external-cluster endpoint refuses to update a managed record, and the ordinary disconnect path refuses managed ownership even when no workloads are assigned. The UI shows lifecycle and backup state and disables external disconnect. Online lifecycle changes use the authenticated helper. Offline recovery carries the existing record forward with the matching encrypted credential and helper journal.

## Clean-host acceptance evidence

The native bootstrap gate passed on a fresh Debian 13 AMD64 cloud image in
QEMU with four vCPUs, 5 GiB RAM, and a 40 GiB disk. The lab verified the cloud
image checksum and built the patched Linux AMD64 Full bundle from `dev` at
`8377c8b`.

The read-only installer check passed, the package started both DEEPLOi services,
and first-run owner claim succeeded. The reviewed installer pinned k3s
`v1.37.2+k3s1`. The gate verified the Ready node, workload scheduling,
cluster DNS, data persistence across Pod replacement, resource metrics, and
disposable namespace cleanup. The registered managed destination connected
using its stored scoped credential.

The restart gate verified that the owner session and stored Kubernetes
credential survived restarting `deplj.service`. While `k3s.service` was
stopped, DEEPLOi remained signed in and reported the cluster unreachable.
Starting k3s reconnected the original managed destination.

An earlier run on a two-vCPU emulated VM timed out during cold readiness
with a separate build running at the same time. The clean rerun used the same
patched bundle with four vCPUs and no concurrent build.

### Cold recovery drill

The lab wrote a marker into a workload's local-path PVC and used the native
recovery command to export an age-encrypted cold backup. It verified the
archive hash after transfer and removed the source VM disk. The replacement
was a new Debian 13 AMD64 VM with a distinct machine identity and the
original k3s node name and advertise IPv4 address.

The replacement rejected a tampered archive and a wrong confirmation. A
valid review left the host uninstalled. Confirming the archive restored the
control plane and k3s. The original owner signed in, the same managed
destination reconnected with its stored scoped credential, and DEEPLOi showed
the backup record. A restarted deployment read the original marker from its
restored PVC. Its SHA-256 matched the source marker
`58202ad65801ee7dde1074e64510d83cdfc7c3dd29f1ac2af2ca2d7325d8f931`.

[![Restored native k3s destination showing a connected healthy cluster and recorded backup](screenshots/full-managed-cluster.png)](screenshots/full-managed-cluster.png)

### Native maintenance drill

On a disposable Debian 13 AMD64 VM, the lab upgraded the registered native
cluster from `v1.37.2+k3s1` to `v1.37.3+k3s1`, then rolled back using the
same verified cold checkpoint. Both transitions preserved owner sign-in and
the existing scoped managed connection. After rollback, a newly started Pod
read the pre-upgrade PVC marker, and the retained volume directory still
held the post-upgrade marker. Both reviews rejected incorrect confirmations.

The emulated guest kernel panicked during the first workload restart after
the upgrade. After reboot, the same upgraded cluster came back online and
the workload verification and rollback completed.

### Native credential rotation drill

On a disposable Debian 13 AMD64 VM, the lab rotated the native credential
twice. It stopped the helper while the first rotation was preparing and
restarted both DEEPLOi services after switching the vault credential. The
reviewed confirmation resumed both phases. Each previous token still had
its granted namespace access before revocation, and Kubernetes rejected
it afterward. The final credential reconnected through the stored
kubeconfig and retained the namespace grant.

### Native repair and uninstall drill

On a disposable Debian 13 AMD64 VM, the lab damaged the k3s binary and
configuration and removed its service unit. It interrupted repair after
the first file replacement and resumed with the same confirmation. The
original owner signed in, the stored managed connection worked, and a
restarted Pod read its original local-path PVC marker.

The lab took a fresh encrypted checkpoint and verified its SHA-256 off-host.
Uninstall rejected the earlier checkpoint and an incorrect confirmation. An
interruption after the first move resumed with the same review. The k3s
service and original runtime paths were absent afterward. The retained
SQLite datastore and PVC marker were present, and DEEPLOi returned with the
original owner and external destination fixture available.

### Native worker enrollment drill

On separate Debian 13 AMD64 VMs, the enrollment CLI rejected an incorrect
confirmation, retired an unused ticket, and installed the pinned
`v1.37.2+k3s1` systemd agent. Server verification recorded the Ready worker's
Node UID and revoked the ticket. After a systemd restart, the worker renewed
its Kubernetes lease using its node credential. The cold-maintenance guard
refused to run while enrollment was active.

The emulated server panicked during guided bootstrap. After recovery,
the enrollment drill used a disposable managed-cluster record for the
running native server. A single fresh-host run from guided bootstrap
through worker enrollment remains to be verified.

### Native worker removal drill

A two-node k3s lab blocked the reviewed eviction while a Pod disruption
budget protected the workload. After the budget was removed, the workload
rescheduled onto the remaining node. Removal refused the worker while it
was still running. Once its agent stopped and its heartbeat was stale, the
CLI deleted the reviewed Node and retired the enrollment record. The
replacement workload remained running.

## Native autoscaling acceptance

On a fresh Debian 13 AMD64 QEMU guest, the Full bundle from `80c61f5` passed
bootstrap, verified resource metrics, and registered the managed destination.
k3s `v1.37.2+k3s1` ran Metrics Server `v0.9.0` pinned to manifest digest
`sha256:d9862115e7c7881280d3d75ca26bda8ffc0fc213315979575bf23ce9826205c0`.

The [native gate](../deploy/lab/README.md#native-full-autoscaling) drove the
target Deployment from one Ready replica to three and back to one. The control
Deployment stayed at one. DEEPLOi reported metrics as unavailable while Metrics
Server was scaled to zero and available again after its replicas were restored.

## Remaining acceptance

The installer, guided bootstrap, service restart gate, offline recovery,
native maintenance, credential rotation, repair, uninstall, and autoscaling
have been verified on Debian 13 AMD64. Worker-aware maintenance and recovery
and control-plane HA are tracked in [TODO.md](../TODO.md).
