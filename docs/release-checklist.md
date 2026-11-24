# 1.0.0 release checklist

This checklist is the release gate. A tag is a production release only when every required item is complete on the exact commit being tagged.

## Automated gates

- [x] `cargo fmt --all -- --check`
- [x] `cargo clippy --workspace --all-targets -- -D warnings`
- [x] `cargo test --workspace`
- [x] `npm ci`, `npm run lint`, `npm test`, `npm run test:e2e`, and `npm run build`
- [x] Production image builds from the exact release-candidate commit with locked dependencies and immutable base-image references; local release verification is repeated after the version commit and before tagging.
- [x] Dependency audit and repository security scan have no unresolved release-blocking finding. The release evidence records the two unmaintained/no-fix RustSec warnings separately.
- [x] All four shipped Compose definitions pass `docker compose config` with release values supplied.

## Disposable Linux Docker acceptance

- [x] `deplj-host-helper preflight` is non-mutating, fail-closed, and versioned; unit tests cover a supported clean host, resource/conflict/port rejection, warnings, and exact port matching. The compiled target pins the official k3s `v1.37.2+k3s1` Linux-amd64 URL and SHA-256. This is foundation evidence only and does not make DEPLj Full a released installer.
- [x] Managed-cluster ownership requires a helper lifecycle record containing the installed artifact identity, lifecycle/configuration/operation state, backup evidence, and upgrade target. Database/API tests reject forged ownership and ordinary disconnect, while the UI exposes lifecycle/backup status and disables the external disconnect path. No public endpoint creates managed ownership yet.

- [x] `deploy/lab/Start-DepljLab.ps1` creates only the `deplj-acceptance` Compose project, reports generated setup material, seeds `lab-studio`, and writes working in-network and host kubeconfigs.
- [x] `deploy/lab/Stop-DepljLab.ps1` removes only lab containers, network, and named volumes; existing DEPLj, k3s, and Nginx UI environments remain unchanged.
- [x] Topology shows Ingress → Service → Deployment → Pod relationships plus pod-level ConfigMap and PVC dependencies for the seeded fixture. `npm run test:acceptance:kubernetes-ui` verifies the live k3s resource graph.
- [x] Search, kind filtering, namespace filtering, relationship focus, grouping, zoom, and list view remain keyboard operable at 320 px through wide desktop layouts. The live gate also rejects page-level horizontal overflow.
- [x] Applications combines Docker/Compose and Kubernetes inventory, retains route ownership, opens every deployment path, and remains keyboard operable at 320 px through wide desktop layouts. The model/unit and operator suites cover mixed runtimes; the live gate discovers existing k3s workloads without requiring a DEPLj manifest.
- [x] Issues ranks release, runtime, route, cluster, and job failures consistently and every recovery link opens the exact operator workspace. `npm run test:acceptance:issue-recovery` proves critical-first ordering, all five filters and selected targets, runtime terminal opening, and 320 px containment against a fresh seeded demo database.
- [x] Release execution presents durable Source, Validate, Build, Stage, Verify, and Promote stages with per-stage/all-output terminal inspection. Unit and browser gates cover success, compilation failure, cancellation, retry, reconnect, redaction, truncation, keyboard control, and narrow reflow; live demo acceptance proves a complete successful run and a readiness failure.
- [x] The command center opens from the pointer and `Ctrl`/`Cmd`+`K`, filters commands, supports arrow and Enter keys, and starts the deployment chooser without a dead-end action.
- [x] A disposable non-default loopback Docker context passes connection probing, environment placement, digest-pinned pull, hardened staging, readiness, automatic promotion, immutable destination reporting, and live log retrieval.
- [x] External Kubernetes connections accept only parsed embedded token or client-certificate kubeconfigs, reject executable and file-backed authentication, revalidate retained secrets before every command, classify supported distributions from bounded server/node evidence, expose ownership and classification source, and disconnect without contacting or destroying external resources. Unit, database, and browser tests cover the boundary.
- [x] Every environment selects exactly one runtime boundary. Docker/Compose environments target the local engine or one connected Docker destination; Kubernetes environments target one connected cluster and dedicated non-system namespace. API and browser gates prove that application applies cannot cross the assigned project, cluster, namespace, or runtime and that assigned clusters cannot be disconnected.
- [x] Every Kubernetes application plan renders and explains its namespace ServiceAccount, no-access RBAC baseline, ResourceQuota, LimitRange, ingress NetworkPolicies, and Secret prerequisites. Workload tokens remain unmounted, system namespaces fail validation, secret values never enter generated YAML, and the observed-state query includes every owned safety resource.
- [x] Replicated stateless workloads prefer different hostnames without becoming unschedulable on a one-node cluster. Cluster health exposes every observed pod's owning workload and assigned node, node readiness and pod counts, and explicitly warns that replicas sharing one node do not provide host-failure survival.
- [x] Every observed Kubernetes pod can open a bounded terminal stream for all containers without leaving the replica-placement view. Resource names are path-validated, cluster credentials are revalidated, known DEPLj secrets are redacted, and browser coverage proves inspect, syntax highlighting, terminal controls, and the external-secret disclosure.
- [x] A project with Kubernetes environments exposes only their assigned namespaces in its project cockpit, combines desired-state and drift metadata with live workload/pod readiness, reduces node detail to actual replica placement, and opens the same bounded pod terminal in place. Backend and browser coverage prove resource filtering, placement visibility, and log inspection; an unavailable observation degrades only its environment item.
- [ ] Managed Kubernetes autoscaling is not a 1.0.0 release claim. Before enabling it by default, acceptance must prove Metrics Server availability, independent per-component HPA behavior under sustained load, scale-down toward the configured minimum, and safe behavior when metrics disappear. Unit and browser coverage now proves manifest compatibility, exact cross-application replica isolation, validation, generated `autoscaling/v2` YAML, per-workload rollout observation, ownership drift handling, absent-metrics presentation, and guided API/UI updates.
- [x] Local and non-default Docker contexts return bounded capacity snapshots; unavailable engines degrade independently; demo samples, CPU sparklines, pressure meters, and mobile reflow remain accessible.
- [x] A private, mutually authenticated Linux Docker daemon accepts a digest-pinned registry image through the complete release lifecycle without publishing its API or registry to the host.
- [x] Restarting only the DEPLj control plane preserves its remote-context metadata and transport path, then recovers the active release, logs, remote capacity, worker readiness, and database readiness without duplicating the workload.
- [x] A disposable non-default Docker context passes connection probing, environment placement, build, stage, readiness, promotion, log streaming, rollback, retention, cancellation, and cleanup without changing the CLI default context.

- [x] First-run setup rejects missing and incorrect claim tokens, accepts the configured out-of-band token exactly once, persists the public origin and deployment host address, and never exposes the token through bootstrap, logs, audit, or browser storage.
- [x] Public Dockerfile project checks out an exact SHA, builds, stages, becomes ready, promotes, emits redacted stdout/stderr events, and cleans up. `deploy/lab/Invoke-PublicDockerfileAcceptance.ps1` passed against anonymous commit `59de32fd44f50ba06926a43d90b567e33aa39236` on the private lab daemon.
- [x] Private GitHub project `archways404/homelab-demo-app` at exact commit `5cb58b5edf961e0f53f8ef5f4e5256eeb836682e` cloned, built, passed HTTP readiness, promoted on the separate mTLS Docker destination, and cleaned up. `deploy/lab/Invoke-PrivateGitHubAcceptance.ps1` verified the credential was absent from checkout Git config, process arguments, control-plane logs, API and audit evidence, deployment logs, and browser storage before deleting the project, integration, and encrypted secret.
- [x] Compose project rejects forbidden host-authority expansions and accepts a policy-compliant exact-SHA multi-service application. `deploy/lab/Invoke-ComposeAcceptance.ps1` rejected 16 privileged, namespace, port, mount, device, capability, runtime, build, resource, secret, mutable-image, and unselected-build cases; fixture commit `50838224a84a6cb3e77d313ccc67e0f6f22597e7` then built, became healthy, streamed separate redacted `web` and `worker` terminals, and cleaned up.
- [x] Digest-pinned OCI image pulls from a disposable registry, enters the normal release lifecycle, stages under the hardened runtime policy, passes HTTP readiness, promotes, and serves traffic on the managed port range.
- [x] Registry host ports and optional image tags are accepted only when paired with a full SHA-256 digest.
- [x] Failed readiness removes partial candidate resources and releases its port for the next healthy release.
- [x] Restart during a leased job resumes safely without creating a second runtime or active deployment.
- [x] Canceling queued work creates no runtime, while canceling running readiness work removes the candidate; both reach the canceled state without disturbing the active release.
- [x] Rollback starts a retained release, verifies health, switches active state, and retires the replaced release.
- [x] Promotion beyond `retention_count` prunes only expired inactive releases; the active release and configured rollback window remain available.
- [x] Project cleanup removes owned remote runtime resources and the project when no managed route blocks deletion. The unmanaged-route refusal path remains a separate integration gate.

## Integration contracts

- [x] Target Nginx UI version passes connection, create/update, validation, reload, ownership-marker, drift, and delete checks from `docs/integration-contracts.md`. `deploy/lab/Invoke-NginxUiContractAcceptance.ps1` bootstraps an isolated Nginx UI `v3.0.3`, creates a short-lived `api:write` token, proves dry-run rendering, real HTTP routing, generation updates, Nginx validation/reload, forced-file drift repair, owner-conflict rejection, managed deletion, token non-disclosure, and project cleanup.
- [x] VoidAuth `v1.19.2` remains fail-closed until a supported machine credential exists. `deploy/lab/Invoke-VoidAuthFallbackAcceptance.ps1` proves group normalization, durable `manual_action_required` state, explicit operator steps, disabled preview/reconciliation, blocked release readiness, desktop and 320 px UI presentation, recovery deletion, and project cleanup.
- [x] GitHub webhook HMAC, delivery deduplication, repository binding, branch/trigger mapping, and duplicate-release behavior pass against a disposable project. `deploy/lab/Invoke-GitHubWebhookAcceptance.ps1` rejected invalid signatures, repository substitution, and malformed SHAs; ignored manual and unmatched branches; atomically collapsed concurrent release-identity duplicates, delivery retries, and active duplicates; deployed anonymous fixture commit `59de32fd44f50ba06926a43d90b567e33aa39236`; kept the webhook secret out of release, log, and audit evidence; and cleaned up.

## Operations and recovery

- [x] The production gate verifies an HTTPS public origin and requires an audited owner declaration for restricted proxy access, managed-port firewalling, Docker authority isolation, and secret-bearing Docker configuration. `deploy/lab/Invoke-SecurityBoundaryAcceptance.ps1` proves persistence, attribution, fail-closed HTTP behavior, responsive presentation, and state restoration.
- [x] Containerized-control-plane acceptance separates the Docker bind address from the advertised probe address without widening the managed port range.
- [x] Backup includes a consistent SQLite snapshot, the exact master key, and stack configuration; a clean-volume restore recovers the owner and decrypts a test integration credential.
- [x] The persistent Docker configuration volume is classified as secret-bearing, including copied mTLS client keys and possible registry authentication; backup guidance requires encryption, restricted access, and exclusion from support bundles.
- [x] `/health/live`, `/health/ready`, Settings diagnostics, leased-job recovery, active remote release recovery, log access and redaction, and remote capacity recovery are verified after restart by the disposable lab.
- [x] Image is pulled by an exact version tag or digest; `latest` is not used. `deploy/Verify-ImmutableImages.ps1` resolves the production, demo, and Portainer stacks, rejects untagged and `latest` references, requires exact semantic versions for production, and verifies that the release workflow publishes the exact version and attests its digest. CI and the tag workflow run the same gate.
- [x] `CHANGELOG.md`, version fields, Compose image tags, and release notes agree.

Record the Linux distribution, Docker Engine and Compose versions, Nginx UI version, VoidAuth version, commit SHA, image digest, test date, and operator with the release evidence.
