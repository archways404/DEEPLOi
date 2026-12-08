# Changelog

All notable changes are documented here. DEEPLOi uses semantic versioning once a tag is published.

## Unreleased

- Publish stable images to both `ghcr.io/archways404/deeploi` and `ghcr.io/archways404/deplj` at the same digest, so existing stacks can keep pulling the original image name.

## 4.4.0

- Renamed DEPLj to DEEPLOi in the console, setup flow, documentation, and GitHub repository. The old repository URL redirects, and existing installations keep using the same container image, environment variables, and volumes.
- Brought projects, recent releases, and runtime health forward on Overview. Simplified the console header and added motion to deployment and preview progress with reduced-motion support.
- Opened the public workspace on the regular deployment overview. Visitors can explore release history, logs, project relationships, and Kubernetes topology with read-only access. Guided simulations are available under **Guided walkthroughs**.
- Refreshed the README video with a local Docker deployment from project setup through promotion and logs, followed by inspection of a populated workspace.
- Kept long image digests, branch references, cluster endpoints, and Kubernetes component names readable on narrow screens. Kept horizontal scrolling in the Kubernetes pod table local to the table.

## 4.3.0

- Walk through a Kubernetes PR preview in the public demo. Review the pinned commit, simulate HTTPS readiness, and close the PR to see its resources disappear.
- Trace a Kubernetes ingress through Services and workloads to its pods, then open the relevant logs in the terminal panel. The demo includes a failing route to investigate.
- Compare running and candidate Docker releases side by side, including image digests, readiness results, route targets, approval status, and changed variable names.
- Check for stable updates automatically. Owners can redeploy a separate public demo stack to the current stable release from the private console with a dedicated Portainer Business Edition webhook.

## 4.2.0

### First deployment and migration

- Try a preconfigured Nginx app from Overview. Review the pinned image and readiness settings, promote it after the check passes, and open the running endpoint from the release. The public demo offers the same review with simulated results.
- Review an existing Portainer stack for ports, storage, and variables before adapting it for DEPLj.

### Deployments and previews

- Opt selected, trusted Kubernetes PR sources into HTTPS previews. The preview link appears after the rollout and certificate are ready, and cleanup removes the ingress and certificate.
- Promote a tested OCI image into another Docker environment with its own variables and review rules. DEPLj rejects stale reviews and a target that resolves a different platform image before starting the candidate.
- Open Docker and Kubernetes runtime logs in the terminal panel. Dialogs fit narrow screens and long content more reliably.

### Recovery

- Back up and verify the Compose or Portainer control plane off-host, including an online SQLite snapshot, the matching master key, and stack configuration.
- Back up and restore default local-path volumes on an existing enrolled native k3s worker. This workflow retains the original enrollment and matching k3s pin.

## 4.1.0

### Deployment operations

- Freeze an environment to hold queued Docker promotions, rollbacks, and Kubernetes applies. Set an expiry or lift the freeze manually. Builds and reviews can continue during a freeze.
- Retry failed Kubernetes preview reviews and deployments from the source. The preview shows the latest commit review alongside the deployment currently running.
- Opt in to GitHub Checks for Kubernetes pull request previews. A repository-scoped GitHub App with Checks write access updates the same check as the preview progresses or expires.

### Backups and native k3s

- Schedule isolated restore drills against the local encrypted copy of the latest successful off-host upload. The backup panel reports verification status, Issues shows failed or overdue drills, and failures can trigger a webhook.
- Managed k3s pins the Metrics Server image by digest. The native Full acceptance gate verified independent scaling from one to three replicas and back, plus metrics outage and recovery.

### Console and community

- Read Changerawr release notes in the console, filter unread entries, and share direct links to individual releases. Read state is stored per account in the browser.
- Open a prefilled GitHub bug report from the console. GitHub also has forms for feature requests and documentation feedback, and the contributor guide covers local setup and PRs.

## 4.0.0

### Getting started

- Added guided first deployment from Overview, with runtime placement, readiness checks, environment variables, and release review. Docker reviews can pin the configured GitHub branch to its exact commit. The Kubernetes guide can prepare a namespace on Local k3s.
- Added GitHub device-code sign-in with a built-in client ID, plus optional browser OAuth using your own client credentials. Multiple accounts and manual access tokens remain available.

### One-service Portainer

- Added optional Local k3s to the standard stack with `DEPLJ_LOCAL_K3S=true`. DEPLj launches a pinned single-node k3s sibling container on a private Docker network and reconnects on redeploy.
- Added Local k3s status, startup retry, and reviewed stop and removal. Start reuses retained k3s data and node identity, and requested state survives a control plane restart.
- Added encrypted cold backup and off-host restore for the Local k3s datastore, node identity, and local-path volumes. Restore into empty volumes using the original stack identity and k3s image.

## 3.0.0

### Deployment governance

- Added project-level viewer, operator, and admin roles, with configurable deployment approvals for Docker and Kubernetes.
- Added approval history and reasons for rejection, plus notifications for pending and rejected deployments, reminders, expiry, and overdue escalation.
- Deployment reviews now compare a pending release with the active revision. Linked CheckGate environments show verified feature flags in the review and record the observed flag state in approval history.
- Added environment-level post-deploy HTTP smoke checks with results attached to the release.

### Day-to-day operations

- Added Docker branch preview environments with automatic expiry and cleanup.
- Added HTTPS webhook notifications for deployment and backup events, plus a recent GitHub push-delivery history in source settings.
- Verified Kubernetes approval recovery and horizontal scaling under load, including scale-down and recovery after Metrics Server returns.

### Native DEPLj Full preview

- Added encrypted cold backup and reviewed fresh-host restore for single-node native k3s with SQLite and default local-path volumes.
- Added reviewed pinned k3s upgrades, rollback, scoped credential rotation, repair, and uninstall with local data retention.
- Added reviewed worker enrollment and removal. Enrollment uses short-lived agent tickets. Removal respects Pod disruption budgets and blocks on local storage or a live worker heartbeat.

### Upgrade notes

- Back up the DEPLj database and keep the matching master key before upgrading.
- Native cold recovery and maintenance cover single-node installations. Use the Full host runbook to retire enrolled workers before returning to that workflow.

## 2.0.0 - 2026-12-04

- Added a bundled Docker engine and single-node k3s clusters that can be provisioned, stopped, and deleted per project.
- Added encrypted project cluster backups, scheduled S3-compatible uploads, retention, failure alerts, and isolated restore drills. A restored cluster can move to a new Docker subnet.
- Added reviewed k3s upgrades and rollback to the pre-upgrade restore point, with encrypted recovery copies in both directions.
- Added a stable-version update notice and a reviewed redeploy option for Portainer Business Edition stacks with a configured webhook.
- Added Kubernetes environment variable inheritance and bulk import, application release history, and reviewed application rollback.

- Added a bulk `.env` editor for encrypted Docker and Compose variables. Project and source defaults can be overridden per branch and environment. Each release records the versions it uses.
- Enabled project creation, editing, and source organization in the demo. Simplified route details and runtime log overlays, and fixed Activity when no job is selected.
- Added Kubernetes repository import with branch and namespace placement. Source creation and the first environment commit together.
- Kubernetes project environments can prepare and apply reviewed `deplj.yaml` manifests from their configured GitHub branch. Signed pushes prepare an exact-commit review, and applying it records the source commit with the application.
- Added projects that group repositories and images, with scoped environment settings and release history alongside the global Overview.
- Added per-environment branch editing and encrypted Docker and Compose variables. New Production and Development environments default to `main` and `dev`.
- Added a guided Kubernetes image deployment from the Applications menu, with a shared manifest editor and a review before apply. The same menu keeps standalone Docker and Compose available.
- Fixed external cluster registration and committed the connection and encrypted kubeconfig together. Kubernetes apply now queues the job and desired application state in one transaction.
- Application applies use an existing dedicated namespace, preserve field ownership evidence, and require complete image digests for workloads and migrations. Automatic scaling leaves the replica field to the HPA.
- Improved the Full preview's kernel, cgroup, and listener preflight checks. Managed grants cover workload guardrails, and the cluster overview reads granted namespaces without requesting cluster-wide workload permissions.
- Enlarged project breadcrumb and production trust controls and added a live guided k3s acceptance check.

## 1.0.0 - 2026-11-24

### Added

- A disposable, separately networked Linux Docker daemon protected by mutual TLS and a private OCI registry with neither service published to the host.
- An end-to-end acceptance runner that builds the non-root fixture on the separate daemon, pushes it to the private registry, imports its immutable digest, places and promotes the workload through DEPLj, and verifies remote logs and capacity.
- An independent post-restart recovery verifier for destination metadata, active-release ownership, runtime identity, live logs, remote CPU/memory/network/block/PID metrics, database readiness, and worker readiness.
- A remote lifecycle verifier covering first-run claim isolation, health-gated rollback, retention pruning, queued and running cancellation, failed-readiness cleanup, leased-port reuse, project cleanup, and preservation of the Docker CLI default context.
- A clean-volume backup/restore drill that validates the downloaded SQLite header and digest, restores the owner and encrypted integration record, and proves credential decryption with the exact master key before deleting the temporary snapshot.
- A leased-job restart drill that interrupts an in-flight readiness check, waits for the abandoned lease to expire, and proves the replacement worker resumes the durable job without duplicating its runtime or deployment.
- A pinned Nginx UI `v3.0.3` contract gate covering short-lived service-token authentication, managed-ingress preview, create/update, live routing, validation/reload, ownership conflicts, drift repair, deletion, and cleanup.
- A VoidAuth `v1.19.2` fail-closed contract gate covering normalized group policy, durable manual-action state, blocked preview/reconciliation and release readiness, responsive operator guidance, recovery deletion, and cleanup.
- An audited host trust-boundary gate that combines automatic HTTPS-origin evidence with explicit proxy, firewall, Docker-authority, and credential-storage confirmations.
- A real private-GitHub lifecycle gate covering exact-SHA checkout, remote build, readiness, promotion, credential non-disclosure across seven evidence surfaces, and complete credential cleanup.

### Changed

- Shipped control-plane Compose definitions now persist the Docker CLI configuration in a dedicated volume so restart and restore behavior is explicit. The volume is classified as secret-bearing because Docker copies mutual-TLS client keys into its context store and may retain registry authentication.
- Disposable acceptance dependencies are pinned by digest. The lab creates and probes its mTLS context from inside the DEPLj container before Kubernetes fixture setup proceeds.
- Running release cancellation is now observed inside the readiness loop. Canceled releases and deployments retain a distinct canceled state after partial candidate resources are removed.
- Docker container, image, and Compose project identities now use the complete compact release UUID instead of the shared timestamp prefix of UUIDv7 values, preventing rapid consecutive releases from colliding.
- The remote fixture now emits a linked runtime secret so the acceptance gate proves live deployment logs preserve useful output while replacing secret material with `[REDACTED]`.
- Active workers now refresh their readiness heartbeat while executing long-running jobs instead of appearing unavailable until the job returns to the polling loop.
- Project cleanup now removes environment-to-secret links before deleting project-scoped secrets, allowing linked runtime credentials and their project to be removed in one consistent transaction.
- The disposable lab now binds every published control-plane, k3s, and Nginx UI port to host loopback, and the restore drill registers snapshot cleanup before download or validation begins.
- Operators can delete managed routes through DEPLj. Shared domains reconcile their remaining paths first; the final route deletes the owned Nginx UI ingress before its external-resource record is released, so project cleanup no longer requires out-of-band proxy edits.
- Protected routes now expose a structured manual-action contract in the API and UI, including the normalized target, requested groups, ordered verification steps, and a clear recovery path. Unsafe automation controls remain disabled while the route is unverified.
- Production readiness now stays blocked until the public URL is HTTPS and an owner has confirmed all four host controls. The Settings UI persists, timestamps, attributes, and can revoke that declaration.
- GitHub source checkout now uses GitHub's PAT-compatible transient Basic authorization header instead of an API-style Bearer header. The raw token, encoded credential, and full header are all registered for output redaction, and integrations can be safely removed once no project or managed resource references them.

### Security

- The remote daemon and registry exist only on the disposable lab network. The daemon requires generated client certificates, while the registry's intentionally plain HTTP transport is trusted only by that isolated daemon.
- Privileged containers are limited to the nested Docker and k3s test infrastructure. DEPLj retains `no-new-privileges`, does not receive the remote daemon's server key, and connects with a read-only client-certificate mount.
- Docker configuration backups require master-key-equivalent encryption and access controls and must be excluded from ordinary diagnostics and support bundles.
- Cookie handling is patched to 0.18.3, SQLx is upgraded to 0.9.1 with only the required SQLite feature set, SQLite bindings are pinned in the patched 0.40 line, and the unused RSA dependency path is removed from the lockfile.

### Verified

- A real digest-pinned OCI fixture reached `active` on the separate Linux daemon. After restarting only DEPLj, the independent verifier recovered the same destination and runtime, read live logs, returned capacity for the single remote container, and reported both database and worker ready.
- The daemon and registry expose no host ports, and the accepted remote runtime remained singular after recovery.
- A readiness job interrupted while leased was reclaimed on its second attempt and retained exactly one runtime and one deployment before cancellation cleaned the candidate.
- Nginx UI `v3.0.3` accepted the DEPLj contract end to end: dry-run output rendered, routed traffic returned HTTP 200, updates advanced the observed generation, forced file drift was repaired, a conflicting owner was rejected, deletion removed the ingress, and no service token appeared in release, route, or audit evidence.
- VoidAuth fallback acceptance preserved `manual_action_required` across reload, refused both ingress mutation paths, blocked release readiness, rendered without page overflow at 320 px, and removed every disposable record through the authenticated UI workflow.
- Host-boundary acceptance proved that operator confirmations cannot override a non-HTTPS public origin, remain visible after reload, are attributed in the audit path, render at 320 px, and can be restored after the disposable check.
- Private-source acceptance proved the token never entered Git arguments, checkout config, control-plane logs, release/audit API evidence, runtime logs, or browser storage. The disposable project and encrypted integration secret were deleted afterward.

### Known limitations

- Docker context creation and transport credential provisioning remain administrative setup outside the GUI. The acceptance daemon is a separate Linux engine but still runs as disposable nested infrastructure on the same physical workstation; a multi-host Linux distribution matrix remains a 1.0 gate.
- VoidAuth machine-authentication remains unavailable by design; the verified `v1.19.2` fallback is safe and release-gated. Private GitHub credential isolation remains an external integration gate before 1.0.
- RustSec currently flags `chrono` and `unsafe-libyaml` as unmaintained with no fixed upgrade. They are not known-vulnerable in this audit, but replacing them remains a 1.0 dependency-hygiene task.

## 0.8.0 - 2026-11-24

### Added

- Authenticated multi-engine Docker capacity snapshots for the local runtime and every connected Docker context, with bounded parallel collection of container CPU, memory, PIDs, network I/O, block I/O, and Docker storage usage.
- A live capacity workspace inside Destinations with per-engine summaries, container-pressure meters, short CPU-history sparklines, explicit unavailable states, and responsive layouts from mobile through wide desktop screens.
- Clearly simulated capacity samples in demo mode so the fleet visualization can be evaluated without mounting a Docker socket or connecting infrastructure.

### Changed

- Docker statistics are normalized into numeric byte and percentage fields while retaining the raw Docker values for operator inspection.
- Capacity sampling is isolated from placement readiness: an unavailable metrics snapshot is disclosed in its own card and does not hide otherwise usable destinations.

### Security

- Capacity collection uses the explicitly selected Docker context, no additional child environment values, a 15-second command timeout, bounded error output, and read-only Docker CLI inspection commands.

### Verified

- A disposable non-demo control plane sampled the real Docker Desktop 29.8 daemon through both its local engine path and a non-default loopback context. Both returned normalized metrics for seven live containers plus image, container, volume, and build-cache storage rows.
- The v0.8 sources pass 37 Rust tests, 9 frontend model/component tests, 30 Chromium operator/accessibility checks, strict linting, the production image build, and all four shipped Compose schema validations.

### Known limitations

- The 24-point sparkline history is intentionally browser-local and resets on refresh; durable metrics storage and alerting are not included in this milestone.
- Workload CPU is the sum of container percentages and can exceed 100% on multi-core engines. Memory is container usage, not total physical host memory; node-level host metrics still require a host exporter or Kubernetes Metrics Server.

## 0.7.0 - 2026-11-24

### Added

- Standalone Docker server destinations backed by isolated Docker contexts, including connection probes, Docker version reporting, advertised health/ingress addresses, bind policy, and audited lifecycle changes.
- Per-environment Docker placement in the GUI. Local Docker remains the default, while only successfully connected remote engines can be selected.
- Immutable destination snapshots on manual and webhook releases so later environment changes cannot redirect an in-flight release or rollback to another host.

### Changed

- Docker and Compose pulls, builds, staging, health inspection, port discovery, promotion support, logs, rollback, retention, image pruning, and failed-candidate cleanup now execute against the release's selected context.
- Port leases are scoped by advertised destination address, allowing the same managed port range on independent servers without collisions in the control plane.
- Deployments report their owning standalone destination, and the Destinations workspace presents local Docker, remote engines, and Kubernetes together.

### Security

- Remote Docker onboarding requires a preconfigured SSH or mutual-TLS Docker context; DEPLj does not enable an unauthenticated TCP daemon or persist raw SSH keys in this release.
- Context names and IPv4 addresses are bounded and validated, probes time out, connection errors are bounded, and a destination cannot be deleted while an environment or release still references it.

### Verified

- A disposable DEPLj control plane used a non-default loopback Docker context to connect a destination, place an environment, pull a digest-pinned OCI image, stage it with the hardened runtime policy, pass HTTP readiness, automatically promote it, report the immutable destination ID and name, and return live container logs.
- The accepted service reached `active` on its destination-advertised address and managed port. This proves command isolation and placement against a second context on Docker Desktop 29.8; it is not presented as the still-pending physical Linux host matrix.
- All 36 Rust tests, 9 frontend model/component tests, 30 Chromium operator/accessibility checks, the production image build, and all four shipped Compose schema validations pass on the release sources.

### Known limitations

- Docker contexts must currently be created or mounted where the DEPLj process runs before they can be selected in the GUI.
- Host/process resource charts describe the DEPLj control-plane host; remote engine CPU, memory, disk, and network aggregation is planned for the capacity workspace.
- Remote destination acceptance still needs a second physical or virtual Linux host before a 1.0 production claim.

## 0.6.0 - 2026-11-24

### Added

- A unified Issues workspace that ranks failed releases, unhealthy runtime services, route drift and manual actions, disconnected clusters, and failed background work by operational severity.
- Context and a recommended next step for every issue, with direct links into the existing recovery workspace instead of a generic alert feed.
- A global keyboard-first command center for navigation and workflow actions, including direct entry into the application deployment chooser from `Ctrl`/`Cmd`+`K`.

### Changed

- Issues now sit alongside observability in primary navigation, making detection, explanation, and action a single operator path.
- Disabled controls retain readable text contrast while continuing to communicate their unavailable state through interaction and surface treatment.
- Desktop and mobile application chrome expose the same command center without displacing control-plane or demo-state context.
- Production image builds retain BuildKit package and Rust target caches between source changes while copying only the final binary into the runtime image.

### Verified

- All 35 Rust tests, 9 frontend model/component tests, and 29 Chromium operator/accessibility checks pass on the release sources.
- The production image builds cleanly, all four Compose definitions validate on Docker 29.8 and Compose 5.5.1, and the live demo reports a healthy v0.6.0 control plane.
- The running demo authenticates automatically, renders the real aggregated Issues payload, and opens all 13 command-center destinations and actions.

### Known limitations

- Issue links open the owning workspace but do not yet scroll to and highlight every individual resource.
- Remote standalone Docker engines are not yet modeled as separate SSH-connected destinations.
- Registry credentials still rely on the Docker daemon credential store rather than a DEPLj-managed credential workflow.

## 0.5.0 - 2026-11-24

### Added

- Digest-pinned OCI image imports that skip source checkout and rebuilds while retaining the normal release queue, policy validation, hardened staging, readiness, promotion, rollback, retention, and event trail.
- A Destinations command center for local Docker and connected Kubernetes targets, including placement capacity, workload ownership, service and port counts, source-to-traffic flow, connection state, and security boundaries.
- A non-root, high-port OCI fixture and disposable registry acceptance path for verifying direct-image releases against the real Docker daemon.

### Changed

- Docker's workload bind address is now independent from DEPLj's advertised health-probe address through `DEPLJ_DOCKER_BIND_ADDRESS`, supporting containerized control planes without weakening port ownership.
- Container image parsing accepts registry ports and optional tags only when the release still pins a full SHA-256 digest.
- Application deployment now offers container images alongside Git, Compose, Kubernetes manifests, and cluster onboarding.

### Verified

- A digest-pinned image was pulled from a disposable local registry, tagged into DEPLj's release namespace, staged with the hardened runtime policy, health checked, automatically promoted, and reached directly through its managed host port on Docker Desktop 29.8.
- Responsive reflow, target size, contrast, import workflow, and destination workspace browser gates cover mobile through wide desktop layouts.

### Known limitations

- Remote standalone Docker engines are not yet modeled as separate destinations; the Docker destination is the engine exposed to the DEPLj control plane.
- Private-registry authentication currently uses the Docker daemon's configured credential store; DEPLj does not yet provide a registry-credential UI.
- OCI images must run under DEPLj's hardened defaults, including dropped capabilities and no-new-privileges. Images that require root-like startup behavior fail readiness instead of receiving implicit privilege expansion.

## 0.4.0 - 2026-11-24

### Added

- Unified Applications workspace that normalizes Git projects, Docker/Compose deployments, Kubernetes-backed releases, managed cluster applications, routes, services, and observed status into one operator inventory.
- Working deployment chooser for Git/Dockerfile, Docker Compose, reviewed DEPLj Kubernetes manifests, and cluster onboarding. Direct Docker deployment remains available without a cluster.
- Real request-latency graph, Docker/Kubernetes portfolio ring, selected-application request flow, runtime facts, route ownership, search, and runtime filtering.
- Application model unit coverage and browser acceptance coverage across mixed Docker and Kubernetes inventory.

### Changed

- Application control replaces source Projects as the primary Operate navigation destination. The source catalog and existing project configuration remain directly accessible.
- Compose and Kubernetes shortcuts now preselect their existing import or planning workflow through URL state.
- Motion is limited to finite data-entry and flow confirmation transitions with a reduced-motion fallback.

### Known limitations

- Remote standalone Docker hosts are not yet modeled separately; Docker deployments currently target the DEPLj host runtime.
- Git-triggered promotion of the same release between Docker and Kubernetes remains a future lifecycle gate.
- Historical telemetry is memory-bounded; the latency graph shows recent control-plane requests rather than a retained time-series database.

## 0.3.0 - 2026-11-24

### Added

- Dedicated live Kubernetes topology workspace with resource-type filters, text search, flow and namespace grouping, zoom controls, relationship focus, a plain-language resource inspector, and a keyboard-accessible list view.
- Topology derivation for Ingress-to-Service routing, Service selector matches, workload ownership through ReplicaSets, pod configuration mounts, and persistent-volume claims.
- Demo topology data with realistic ingress, services, deployments, StatefulSets, pods, configuration, durable storage, and an intentionally degraded worker path.
- Disposable acceptance lab that runs the current DEPLj source beside pinned k3s and Nginx UI versions, generates local credentials and kubeconfigs, and seeds a representative Kubernetes application.

### Changed

- The Kubernetes API snapshot now includes Ingresses, ReplicaSets, ConfigMaps, and PersistentVolumeClaims so the operator view can explain full request and data paths.
- Topology is a first-class infrastructure destination while the Kubernetes overview retains a compact resource-flow preview.

### Known limitations

- Large clusters are capped at 180 rendered resources and 320 relationships per snapshot; the UI discloses truncation and namespace filtering can reduce scope.
- The disposable lab still requires the operator to complete DEPLj and Nginx UI first-run setup and paste the generated kubeconfig before contract acceptance can run.
- Git-triggered Kubernetes releases, registry pull-secret automation, per-pod log association, and Nginx traffic promotion for Kubernetes workloads remain future release gates.

## 0.2.0 - 2026-11-24

### Added

- Durable, GUI-driven Kubernetes application apply with per-cluster application inventory, queued job state, desired manifest hashes, observed state, and demo simulation.
- Kubernetes server-side dry-run and non-forcing server-side apply using the `deplj` field manager.
- Rollout gates for migration Jobs, Deployments, and StatefulSets, with cancellation checks and actionable errors retained in the control plane.
- Production policy that requires digest-pinned images and dedicated non-system namespaces before a real cluster can be changed.

### Changed

- The application planner now reports whether a plan satisfies production apply policy.
- The Kubernetes page combines planning, apply, and managed-application status instead of ending at a YAML preview.

### Known limitations

- Kubernetes application apply is not yet wired into Git-triggered project releases or Nginx traffic promotion.
- Registry pull-secret automation and per-application pod log association remain future release gates.

## 0.1.0 - 2026-11-24

### Added

- Service-aware Nginx UI managed-ingress reconciliation for public routes, including multi-path host grouping, owned resources, dry-run previews, desired/observed state, and explicit reconcile actions.
- Atomic promotion and rollback ordering: Nginx UI must apply and report the candidate backend ready before DEPLj changes the active release or retires the previous runtime.
- Production-readiness gates covering the control plane, local runtime dependencies, failed work, managed routes, protected-route manual actions, and recovery evidence.
- Owner-authenticated, audited SQLite snapshot downloads using a consistent online `VACUUM INTO` copy. The master key remains deliberately separate.
- Workload-service selection, TLS policy selection, and actionable integration errors in the route workflow.

### Changed

- Page-level code splitting reduces initial console JavaScript and loads projects, Kubernetes, observability, and operations workspaces on demand.
- Nginx UI probing now checks the managed-ingress API with the configured service token instead of treating an unauthenticated response as connected.
- Existing-certificate routes now require the numeric Nginx UI certificate ID; ACME and HTTP-only routes are explicit choices.

### Security

- Nginx ingress writes always use the stable `deplj` owner and `force: false`; owner conflicts fail closed.
- Failed Nginx applies do not change DEPLj's active deployment, and observed errors remain visible on the route.
- Database snapshots contain encrypted values and are audited, but never include or reveal the master key.

### Known limitations

- The disposable Linux Docker acceptance matrix and a real target Nginx UI contract run are still required before a 1.0.0 production claim.
- VoidAuth remains a visible, blocking guided-manual workflow until a safe machine credential contract is verified.
- Kubernetes workload apply/promotion remains experimental; Docker/Compose is the production runtime for this milestone.

## 0.0.2 - 2026-11-23

### Added

- Isolated demo mode with automatic sign-in, realistic projects, releases, routes, jobs, integrations, deployments, audit events, and a simulated k3s cluster.
- Safe demo controls for promotion, failure, recovery, and scenario reset without touching host infrastructure.
- Kubernetes technical preview with encrypted kubeconfig storage, cluster inventory, live `kubectl` capability probes, and a guided k3s bootstrap workflow.
- Strict `deplj.io/v1alpha1` application manifest validation and Kubernetes YAML planning for independently scalable Deployments, singleton StatefulSets with persistent volumes, Services, and migration Jobs.
- Live request metadata over server-sent events, combined project/runtime console output, visual route topology, host/process resource metrics, Docker container samples, and SQLite pressure indicators.
- Streaming deployment and combined-runtime terminals with source selection, pause/follow controls, filtering, copy/download, ANSI removal, line numbers, and semantic log highlighting.
- A guided Kubernetes operations workspace for nodes, pods, workloads, Services, Jobs, namespaces, capacity and plain-language issue recovery.
- A dedicated demo Compose definition that builds locally without mounting the Docker socket.

### Changed

- Rebuilt the console around a denser operations-first visual system, grouped infrastructure navigation, stronger release-state hierarchy, responsive layouts, and accessible custom selection controls.
- Added `kubectl` to the production image and exposed connected-cluster state on the operational overview.
- Replaced the oversized Kubernetes introduction with a denser Radar-inspired health, topology, workload and issue layout designed for operators who do not already know every Kubernetes resource.

### Security

- Demo mode bypasses owner setup only when `DEPLJ_DEMO_MODE=true`; it is visibly disclosed and uses a separate seeded workspace.
- Ordinary authenticated mutations fail closed in demo mode; only the explicit scenario controls and simulated cluster probe may change state.
- Kubeconfigs are encrypted with the existing XChaCha20 secret vault and written to a mode-0600 temporary file only for the duration of a probe.
- The k3s wizard never executes commands remotely. Operators can inspect and run each host command themselves.
- Request telemetry is memory-bounded and excludes headers, cookies, bodies, query values, and credentials. Console output remains bounded and passes through the existing redaction path.

### Known limitations

- Kubernetes workload promotion remains capability-gated while registry, namespace, and rollout policies are completed. v0.0.2 connects and probes clusters but keeps Docker as the default deployment engine.
- Kubernetes pod metrics and logs are shown as unavailable until cluster association and Metrics Server/log collection are implemented.

## 0.0.1 - 2026-11-23

### Added

- Single-host GitHub-to-Docker deployment control plane with immutable release snapshots.
- Dockerfile, strict Compose, and generated command build strategies.
- Health-gated candidate promotion, retained rollback, and retention pruning.
- Out-of-band first-run installation claim, owner authentication, CSRF protection, encrypted secrets, audit events, and bounded redacted job output.
- Projects, environments, routes, integrations, deployments, activity, and readiness workflows in the operator console.
- Portainer and Docker Compose installation definitions, CI, tagged GHCR publishing, and provenance/SBOM generation.

### Security

- Compose and runtime isolation policy blocks privileged containers, host namespaces and binds, Docker API sockets, unsafe drivers, direct published ports, mutable external images, and unbounded resources.
- GitHub repository identity, public origins, integration URLs, runtime names, and generated container inputs are validated before use.

### Known limitations

- Nginx UI and VoidAuth mutations remain fail-closed until their installed versions pass the documented integration contracts.
- The Linux Docker acceptance matrix must be completed before this release candidate is called production-ready.
