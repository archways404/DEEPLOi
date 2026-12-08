# DEEPLOi implementation backlog

This file is the canonical implementation queue for repository automation and
agent workflows. Keep unfinished work unchecked. Mark an item complete only
after its implementation, focused tests, documentation, and relevant release
evidence are present in the same revision.

## Managed Kubernetes and independent component scaling

### 1. Preserve the default single-instance experience

- [x] Keep an omitted scaling configuration backward compatible with the
  current behavior: one running instance (`replicas: 1`). Present this as
  **Single instance** in the UI instead of requiring users to understand
  Kubernetes replica terminology.
- [x] Offer three per-component scaling modes for stateless services:
  **Single instance**, **Fixed replicas**, and **Automatic scaling**.
- [x] Continue to require one replica for generic stateful/database services.
  Do not imply that increasing a StatefulSet replica count safely configures
  application-level database or queue replication.

### 2. Add fixed and automatic per-component scaling

- [x] Extend `deplj.io/v1alpha1` application validation with a backwards-
  compatible per-service scaling model. Fixed scaling must retain the current
  validated replica bounds; automatic scaling must define minimum and maximum
  replicas and at least one supported target metric.
- [x] Add CPU and memory requests/limits to stateless component plans. Validate
  that autoscaling inputs have the resource requests needed for meaningful
  utilization targets.
- [x] Render `autoscaling/v2` `HorizontalPodAutoscaler` resources for automatic
  components. Each component must scale independently of every other component
  in the same application or namespace.
- [x] Use the existing non-forcing server-side dry-run/apply path for generated
  autoscaling resources, record their desired hashes, and surface ownership or
  drift conflicts instead of forcing takeover.
- [x] Add UI controls and status for scaling mode, desired/ready replicas,
  minimum/maximum replicas, current metric values, target values, and a clear
  unavailable state when the metrics API is missing.
- [x] Preserve independent behavior such as `app1/web=2`, `app1/worker=1`,
  `app2/api=1`, `app2/web=3`, and `app2/worker=3` in one cluster without
  coupling replica changes between components or applications.
- [x] Add manifest, validation, generated-YAML, API, UI, and browser tests for
  default single-instance, fixed scaling, autoscaling, invalid bounds, absent
  metrics, rollout observation, and drift handling.

### 3. Make Metrics Server a managed capability

- [x] Detect the Kubernetes resource metrics API separately from basic cluster
  health and report whether fixed scaling, utilization display, and automatic
  scaling are available.
- [ ] In a DEEPLOi-managed cluster, install and lifecycle-manage a pinned,
  checksum/digest-verified Metrics Server version by default.
- [x] In an external cluster, never silently install Metrics Server. Offer a
  reviewed plan and explicit operator action when it is absent.
- [x] Pass the [live CPU autoscaling gate](deploy/lab/README.md#live-kubernetes-autoscaling)
  on disposable k3s. The target scaled from one to three ready replicas and
  returned to one. The control stayed at one. Verified degraded capability
  reporting after Metrics Server stopped and restored metrics afterward.
- [x] Run the [native Full autoscaling gate](docs/deplj-full.md#native-autoscaling-acceptance) and record the k3s version and Metrics Server lifecycle evidence.

### 4. Ship a complete managed-k3s installation mode

- [x] Package a **DEEPLOi Full preview** installer and pinned k3s artifacts.
  The preview prompts the owner to review the local install and registers
  the resulting cluster without manually importing a kubeconfig.
  [Full preview installer](deploy/full/README.md#install-from-the-bundle)
- [x] Pin and verify the supported k3s binary/version. Run k3s as a separate
  host service with durable state; do not run it inside the DEEPLOi application
  container and do not make the DEEPLOi web process privileged.
- [x] Keep the DEEPLOi control plane outside the k3s cluster it manages so the UI,
  diagnostics, backup, and recovery workflow remain available when the local
  cluster is unhealthy or being upgraded.
- [x] Add a narrowly scoped, authenticated host installer/helper boundary for
  privileged lifecycle operations. Document its exact commands, files,
  sockets, credentials, and authorization model; the general web worker must
  not receive unrestricted root command execution.
- [x] Implement the read-only Full host preflight for OS, architecture, kernel,
  cgroups, ports, DNS, storage, memory, CPU, and conflicting installations.
  [Preflight contract](docs/deplj-full.md#implemented-foundation)
- [x] Install the local cluster, generate least-privilege DEEPLOi credentials,
  encrypt them through the existing vault path, register the cluster as a
  managed destination, and verify API, scheduling, DNS, storage, and metrics
  before declaring setup complete.
- [x] Record managed-cluster ownership, installed versions, configuration,
  health, upgrade availability, and last successful backup. Distinguish
  DEEPLOi-managed infrastructure from connected external infrastructure in both
  the API and UI.
- [x] Support reviewed native k3s service-account credential rotation. Verify
  the stored replacement before revocation, including restart and retry.
  [Native credential rotation](deploy/full/README.md#rotate-the-native-k3s-credential)
- [x] Support reviewed offline backup and restore for native Full with SQLite
  and local-path volumes. Prove recovery using the encrypted off-host archive
  and matching bundle on a clean replacement.
  [Native recovery guide](deploy/full/README.md#native-backup-and-restore)
- [x] Support reviewed native Full k3s upgrades and rollback during a cold
  maintenance window. Verify the same managed connection and local-path
  workload after both transitions.
  [Native maintenance guide](deploy/full/README.md#reviewed-native-k3s-upgrade-and-rollback)
- [x] Support reviewed native k3s repair and data-preserving uninstall.
  Verify both operations resume after interruption and retain local-path
  data and external destination records.
  [Native repair and uninstall](deploy/full/README.md#reviewed-repair-and-uninstall)
- [x] Keep the existing Docker/Portainer distribution as a **DEEPLOi Connect**
  mode. It may manage Docker and connect existing clusters, but it must not
  silently elevate itself or pretend that a Portainer stack installed a safe
  host-level k3s service.
- [ ] Consider a version-matched VM appliance artifact for Proxmox/other
  hypervisors after the clean-Linux installer is accepted. The appliance must
  use the same lifecycle contracts rather than becoming a separate product
  implementation.

### 5. Support multiple local and external cluster destinations

- [x] Allow any application/environment to select a destination cluster and a
  dedicated non-system namespace. Multiple applications may share a cluster,
  while applications requiring a harder failure/security boundary may select
  separate clusters.
- [x] Keep **managed k3s** and **external Kubernetes** as lifecycle/ownership
  classes, with discovered distribution metadata (for example k3s, RKE2, k0s,
  kubeadm, MicroK8s, Talos, EKS, AKS, GKE, or generic) rather than separate
  workload engines.
- [x] Initially support external certificate-, token-, and service-account-
  based kubeconfigs. Reject or explicitly gate kubeconfig `exec` authentication
  instead of executing arbitrary uploaded commands; add cloud-specific auth
  integrations only with a reviewed credential and plugin model.
- [x] Ensure cluster deletion in DEEPLOi removes only the stored connection and
  DEEPLOi-owned bookkeeping unless the operator separately invokes an explicit,
  reviewed managed-cluster destruction workflow.
- [x] Add namespace-scoped service accounts/RBAC, secrets, resource quotas,
  limit ranges, and network-policy planning so applications sharing a cluster
  have explicit resource and communication boundaries.

### 6. Add nodes and real availability without confusing it with replicas

- [x] Add [reviewed native k3s worker enrollment](deploy/full/README.md#enroll-a-native-k3s-worker)
  with short-lived agent tickets delivered through private root-owned files.
- [x] Add [cold worker-local volume recovery](deploy/full/README.md#recover-worker-local-volumes) on the original enrolled worker.
- [ ] Coordinate server recovery and version transitions across enrolled workers and verify a multi-host drill.
- [x] Explain in the UI that multiple replicas on one physical node improve
  rollout/process resilience and throughput but do not survive host failure.
- [x] When multiple schedulable nodes exist, support topology-spread or
  anti-affinity defaults for replicated stateless workloads and show where each
  replica is running.
- [ ] Treat highly available k3s servers/control-plane datastore changes as a
  separate, explicitly planned lifecycle from merely adding worker capacity.

### 7. Release and acceptance gates

- [x] Prove read-only preflight, package installation, and initial owner
  claim on a [clean Debian 13 AMD64 VM](docs/deplj-full.md#clean-host-acceptance-evidence).

- [x] Run the [Full preview bootstrap and restart gate](deploy/lab/README.md#full-preview-bootstrap-on-disposable-linux)
  on a clean supported Linux AMD64 VM. Record owner claim, pinned install,
  scoped registration, control-plane access during k3s loss, and recovery of
  the same cluster after restarting both services.
- [x] Recover a registered native k3s destination and local-path volume on
  a replacement AMD64 VM using the supported restore. Verify the original
  owner, scoped cluster connection, and marker read by a newly started Pod.
  [Cold recovery drill](docs/deplj-full.md#cold-recovery-drill)
- [x] Exercise the [live per-component scaling gate on a native Full host](docs/deplj-full.md#native-autoscaling-acceptance).
- [ ] Add failure gates for unsupported hosts, occupied ports, interrupted
  installation, k3s API loss, missing metrics, exhausted capacity, failed HPA
  reconciliation, credential rotation, and partially completed upgrades.
- [ ] Prove that attaching, deploying to, observing, disconnecting, upgrading
  DEEPLOi beside, and uninstalling DEEPLOi do not mutate or destroy unrelated
  resources in an external cluster.
- [ ] Update the architecture, security boundary, installation, backup/restore,
  upgrade, Portainer, and release-checklist documentation before presenting
  managed k3s or autoscaling as production-ready.

## Deployment review acceptance

- [x] Run the [live approval gate](deploy/lab/README.md#deployment-approvals-on-disposable-workloads)
  against real Docker and k3s runtimes. Verified Docker rejection and review
  renewal, Kubernetes rejection and queued expiry, service restart, and
  successful deployment with fresh approval. Both rejection events appeared
  in notification history.
- [ ] Repeat the gate against the published release image with a disposable
  HTTPS receiver. Record the image digest and acknowledgment of both
  rejection webhooks.

## Build and deployment execution experience

- [x] Model each build and deployment run as durable named stages with queued,
  running, succeeded, failed, canceled, and skipped states plus timestamps and
  durations.
- [x] Add a compact visual stepper that identifies the active stage, completed
  work, blocked downstream stages, and the exact stage that failed.
- [x] Provide bounded, secret-redacted, syntax-highlighted live terminal output
  for one stage or the entire run, with pause, follow, search, copy, and download.
- [x] Preserve structured failure details, exit status, attempt number, retry
  context, and the last safe operator action instead of reducing failures to a
  generic message.
- [x] Cover successful builds, compilation failures, runtime failures,
  cancellation, retry, reconnect, redaction, log truncation, keyboard use, and
  narrow-screen reflow in unit, API, browser, and disposable-lab tests.

