# DEPLj

DEPLj is a self-hosted deployment control plane for Docker and Kubernetes environments. It turns Git repositories, Compose applications, reviewed Kubernetes manifests, and immutable OCI images into observable releases while keeping development and production policies distinct and external infrastructure explicitly verified.

Version 1.0.0 is the first production release target. The disposable lab covers Docker, Compose, private GitHub source, immutable OCI images, k3s/Kubernetes, Nginx UI ingress, VoidAuth guidance, recovery, and observability. The release checklist records the gates for each candidate.

The shipped distribution remains **DEPLj Connect**. The separate **DEPLj Full** host lifecycle is under active development; its implemented foundation includes a non-mutating, fail-closed Linux preflight and a peer-authenticated, typed local helper protocol with no arbitrary command channel. It is not yet a managed-k3s installer. See [`docs/deplj-full.md`](docs/deplj-full.md).

## What is implemented

- Out-of-band first-run installation claim, owner setup, Argon2id password hashing, secure session cookies, CSRF checks, and an append-only mutation audit.
- XChaCha20-Poly1305 encryption for secret values with a key stored outside SQLite.
- Projects, immutable source configuration versions, OCI image/Dockerfile/Compose/Command strategies, environments, releases, deployments, routes, ports, external resources, health checks, and webhooks in SQLite.
- A leased, retrying durable job worker with attempts, cancellation requests, idempotency keys, events, and restart recovery.
- Exact-SHA Git checkout with private-repository credentials passed through process environment rather than repository URLs or logs.
- Digest-pinned OCI pulls, Dockerfile and generated Command builds using immutable release tags, plus normalized Compose validation and project-scoped builds.
- BuildKit-only build secrets and short-lived mode-0600 runtime env files; release records snapshot secret identities and usage without copying values.
- Candidate Docker/Compose workloads, managed port leases, release-specific runtime names, container and HTTP readiness checks, restart reconciliation, partial-resource cleanup, retained runtime stop/start, and health-gated rollback.
- Retention-window pruning of expired runtime resources and images after a successful promotion, while keeping the configured number of rollback candidates.
- A Compose host-isolation policy that rejects privileged mode, host namespaces/binds, Docker API sockets, devices, direct published ports, external resources, unsafe volume/network drivers, unselected builds, and mutable image tags. Runtime services receive CPU, memory, PID, capability, and no-new-privileges limits.
- Strict release state transitions, candidates, explicit promotion, retained-deployment rollback, and persistent-data warnings.
- GitHub webhook HMAC validation, delivery deduplication, repository/environment matching, and queued-release superseding.
- GitHub, Nginx UI, and VoidAuth connection/capability probes. VoidAuth falls back to explicit manual action when no safe service credential exists.
- Idempotent Nginx UI managed-ingress writes with stable ownership, dry-run previews, multi-path hosts, observed state, and traffic switching before active-release mutation.
- Managed route removal that updates shared multi-path ingresses or deletes the final owned ingress before releasing its external-resource record, allowing safe project cleanup without orphaned proxy configuration.
- React operations console with dark-first theming, responsive navigation, keyboard-visible focus, error/empty/loading/work states, inspectable release pipelines, and server-sent updates.
- Unified application inventory across direct Docker/Compose deployments and managed Kubernetes applications, with runtime filtering, real request-latency visualization, traffic ownership, application flow, and working deploy-path shortcuts.
- A destination command center that presents local Docker and connected clusters as explicit placement targets with capacity, ownership, security policy, service, port, and traffic-flow context.
- Connected standalone Docker servers with capability probing, explicit advertised/bind addresses, per-environment placement, immutable release destination snapshots, and context-pinned operational commands.
- Live multi-engine Docker capacity cards with normalized CPU, memory, network, block I/O, PID, container-pressure, storage, and short browser-local trend signals.
- A prioritized operational Issues queue that converts release, runtime, route, cluster, and job failures into ranked, contextual recovery actions.
- A global `Ctrl`/`Cmd`+`K` command center with searchable navigation and direct entry into real deployment workflows.
- Demo mode with automatic sign-in, representative operational data, and safe release-state simulation.
- Encrypted external Kubernetes connections with parsed embedded-credential kubeconfigs, revalidation before every `kubectl` call, explicit ownership/distribution metadata, safe disconnect semantics, health probes, and reviewed k3s bootstrap guidance.
- Kubernetes probes classify supported distributions from server-version and node metadata without turning k3s, RKE2, k0s, MicroK8s, Talos, EKS, AKS, or GKE into separate workload engines; the API preserves whether classification was observed, operator-selected, or unknown.
- Explicit per-environment runtime placement: Docker/Compose targets a local or connected Docker engine, while Kubernetes targets one connected cluster and dedicated non-system namespace. Kubernetes application applies are server-bound to that exact project/environment/cluster/namespace tuple.
- A dedicated topology workspace derived from Kubernetes ownership, service selectors, ingress backends, configuration references, and persistent-volume mounts, with flow/namespace grouping, zoom, filters, health focus, keyboard navigation, and a list alternative.
- Strict `deplj.yaml` parsing and Kubernetes plan generation for multi-component applications, with independently scalable stateless workloads, singleton stateful/database workloads, stable PVC identity, and one-shot migration jobs.
- Reviewable namespace safety plans with a tokenless application ServiceAccount, explicit no-access RBAC baseline, object-count quota, container request/limit defaults, same-application ingress policy, declared public-port ingress, and value-free Kubernetes Secret prerequisites.
- Replica placement visibility with pod-to-workload and pod-to-node correlation, per-node readiness and pod counts, an explicit single-host failure warning, and soft hostname spread plus preferred pod anti-affinity for replicated stateless components.
- Direct Kubernetes pod inspection from replica placement, with container metadata and a bounded terminal stream that supports pause, follow, filter, copy, and save while redacting every secret stored in DEPLj.
- A project-scoped Kubernetes cockpit that keeps each environment inside its assigned namespace, correlates managed desired state with live workload readiness, shows the nodes actually carrying its replicas, surfaces namespace findings, and opens pod terminals without leaving the project.
- An observability workspace with live request metadata, a streaming syntax-highlighted terminal for combined or per-deployment output, route topology, host/process CPU, memory and disk I/O, Docker container samples, and SQLite pressure signals.
- One multi-stage production image, a Portainer stack, health endpoints, CI, and backup/restore documentation.
- A disposable Docker Compose acceptance lab with isolated DEPLj, a private mTLS Linux Docker daemon, private OCI registry, k3s, Nginx UI, generated credentials, host and in-network kubeconfigs, and seeded healthy/degraded workloads.
- A pinned public-source acceptance path that performs an exact-SHA Dockerfile build on the separate Linux daemon, proves successful stdout and stderr remain bounded and secret-redacted, waits for HTTP readiness and promotion, then removes every owned fixture resource.
- A deterministic exact-SHA Compose acceptance path with 16 host-authority rejection cases, a healthy two-service deployment, service-named live terminal streams, positive runtime-secret redaction evidence, and owned-resource cleanup.
- A signed GitHub webhook acceptance path covering HMAC rejection, repository binding, push/manual branch policy, delivery retry deduplication, atomic release-identity idempotency before and after promotion, secret non-disclosure, and cleanup.
- A pinned Nginx UI `v3.0.3` contract path covering scoped token authentication, preview, create/update, live routing, validation/reload, ownership conflicts, drift repair, managed deletion, and cleanup.
- A VoidAuth `v1.19.2` fail-closed acceptance path covering structured manual actions, bounded group policy, persistent blocking state, disabled unsafe mutations, release-readiness refusal, responsive operator guidance, recovery deletion, and cleanup.
- A production trust-boundary gate that automatically checks the configured HTTPS origin and requires audited operator confirmation of proxy access, managed-port firewalling, Docker authority, and Docker credential storage.
- A real private-GitHub release gate that keeps PAT authentication transient, checks out an exact commit, deploys it to the separate mTLS Docker destination, scans every observable surface for credential disclosure, and removes the encrypted integration secret after cleanup.
- A separate `deplj-host-helper` for the emerging DEPLj Full distribution, with versioned preflight JSON, supported-host/resource/port/conflict checks, a compiled official k3s `v1.37.2+k3s1` amd64 SHA-256 pin, and a fixed Unix-socket protocol authenticated by kernel peer UID. Its non-mutating `plan_install` operation exposes a content-addressed review of every intended artifact, file, service, and acceptance check before future lifecycle work can execute anything.

## Security boundary

Mounting `/var/run/docker.sock` grants DEPLj root-equivalent control of the Docker host. Treat it as an administrative control plane:

- expose it only through authenticated TLS;
- keep the owner password and master key backed up securely;
- restrict the managed host-port range at the firewall;
- configure Nginx UI's backend allow-list to the deployment host address and managed range;
- never share the master key in logs, tickets, or repository files.

## Local development

Requirements: Rust stable, Node.js 24, Docker Engine, the Docker Compose plugin, and Git.

```powershell
Copy-Item .env.example .env
# Replace DEPLJ_SETUP_TOKEN in .env with at least 24 random characters.
Set-Location frontend
npm install
npm run build
Set-Location ..
cargo run --package deplj
```

Open `http://localhost:8080`. The server creates `data/deplj.db` and, for local development only, `data/master.key` when no mounted key or environment key is supplied.

Run the development servers separately when working on the UI:

```powershell
cargo run --package deplj
```

```powershell
Set-Location frontend
npm run dev
```

Vite proxies `/api` and health requests to the Rust server.

## Demo mode

The demo runs without owner setup and does not require the Docker socket:

```powershell
docker compose -f compose.demo.yaml up --build
```

Open `http://localhost:8081`. The workspace contains three projects, including the private `archways404/homelab-demo-app` test repository modeled without stored credentials, four environments, active Docker and Kubernetes deployments, managed routes, integrations, release history, audit events, and a simulated three-node k3s cluster. Release history includes one complete successful pipeline and one readiness failure with stage-linked, syntax-highlighted terminal output. The overview controls change sample state only. Ordinary deploy, route, secret, integration, and configuration mutations are blocked. Do not enable `DEPLJ_DEMO_MODE` on a production installation.

## Projects and environments

Open **Projects → Create project** and add the repositories or pinned container images that make up your application. The project page lists its sources, environments, and recent releases. **Overview** shows health and recent releases across projects. Existing sources can be added to a project without changing their deployment IDs or history.

Each repository can have a **Production** environment following `main` and a **Development** environment following `dev`. Change either branch under **Branch settings**. For a repository with GitHub webhooks configured, a matching push queues a Docker or Compose release. Production defaults to manual promotion.

Open **Variables** for the environment you want to configure. For Docker and Compose, DEPLj encrypts the values and uses them for new releases in that environment. The same variable name can have a different value in Production and Development.

For Kubernetes, choose **Kubernetes** when adding a repository. Select a connected cluster and a dedicated namespace in the import wizard. Put `deplj.yaml` at the root of the environment's GitHub branch. The import review shows the exact application name and namespace the file needs. Each branch can define different `environment` values and `secrets` references. Use Kubernetes Secrets in the assigned namespace for sensitive values and commit only their names and keys.

From the project environment, open **Review deployment** and select **Prepare branch**. To prepare reviews on push, open the source's **Settings → GitHub push webhook** and use its payload URL and shared secret in GitHub. For private repositories, select a GitHub connection in the source settings. Open a ready review to inspect the manifest and generated resources, then choose **Apply to cluster**. DEPLj checks the current placement again before queuing the apply.

## Kubernetes technical preview

Open **Kubernetes** in the console to connect an existing cluster or follow the k3s setup guide. Every current connection is classified as external infrastructure; `kubernetes` remains the workload engine while distribution metadata records k3s, RKE2, MicroK8s, a cloud service, or a generic conformant cluster. DEPLj parses the submitted kubeconfig and accepts only an embedded token or embedded client certificate/key for an HTTPS API server. Executable and legacy auth plugins, file-backed credentials, proxy URLs, basic authentication, and insecure TLS are rejected. The accepted document is encrypted, revalidated before every `kubectl` invocation, materialized as a short-lived local file, and never returned by the API. The wizard shows commands but never installs software on another host automatically.

Every environment explicitly selects one runtime. Docker/Compose environments use the immutable release pipeline and may run on this DEPLj host or a connected Docker destination. Kubernetes environments select one connected cluster and a dedicated non-system namespace, then enter the application planner with those values prefilled and locked by server-side validation. Changing placement records desired operator intent only: it does not copy, delete, or migrate existing workloads or persistent data. See [runtime placement](docs/runtime-placement.md) for the full boundary.

**Disconnect cluster** removes only DEPLj's encrypted credential and local application bookkeeping, and is blocked while an apply is queued or running. It never invokes `kubectl` or deletes namespaces, workloads, services, volumes, nodes, or the external cluster. The ownership and credential threat boundary is recorded in [`docs/kubernetes-connections.md`](docs/kubernetes-connections.md).

Connected clusters have a guided operations overview for nodes, pods, Deployments, StatefulSets, DaemonSets, Services, Jobs, HorizontalPodAutoscalers, namespaces, capacity and actionable health issues. DEPLj reads resource state through the encrypted kubeconfig. Metrics Server is optional; health remains available when live CPU and memory usage are not. The overview probes the resource metrics API independently from basic cluster health, states whether utilization-based automatic scaling is available, and shows each HPA's current and desired replica count, bounds, observed utilization, and configured target without pretending that an accepted HPA is receiving metrics.

Existing cluster workloads are discovered automatically and appear alongside Docker and Compose projects in Applications. System namespaces stay out of the default portfolio, unhealthy owning workloads are prioritized without duplicating every child-pod symptom, and recovery links open the exact resource in Topology. The disposable lab includes a live browser gate for the seeded application graph and 320 px through desktop layouts.

Demo mode also seeds one intentional release, runtime, route, cluster, and background-job failure. The Issues queue ranks those signals together and each recovery action selects the exact release timeline, runtime terminal, route, cluster, or durable job. Run `npm run test:acceptance:issue-recovery` from `frontend/` against a fresh demo instance to exercise the complete triage path.

### Deploy a container image

In **Applications → Deploy application → Image on Kubernetes**, select a cluster that has passed **Test connection**. Enter an application name, a digest-pinned OCI image, and an optional container port. Use a dedicated namespace that already exists on the target cluster. When the namespace field is blank, the planner uses the application name. A port creates an internal Kubernetes Service. The guided flow starts one stateless instance.

Select **Validate and render** to review the namespace controls and generated resources, then **Apply to cluster**. Follow the rollout under **Kubernetes → Managed applications**. Use **Edit manifest** to continue from the same draft with custom components, storage, health checks, or scaling. A DEPLj-managed preview cluster uses the project environment and reviewed namespace grant flow.

To run the image on a standalone Docker engine, choose **Container image** from the same deployment menu.

### Multi-component application plans

Choose **Plan application** to validate a `deplj.io/v1alpha1` `Application` document and inspect the Kubernetes resources DEPLj would create. The constrained schema deliberately rejects unknown or privileged fields. After validation, guided per-component controls can switch a stateless service between **Single instance**, **Fixed replicas**, and **Automatic scaling**, including replica bounds, utilization targets, and CPU or memory requests and limits. Those controls round-trip through the backend YAML parser and the same strict validation path; the advanced manifest editor remains the source of truth. Each service declares its own image, dependencies, ports, environment, secrets, storage, health check, and lifecycle role:

- `stateless` renders as a rolling `Deployment`; omitted scaling is presented as **Single instance**, `fixed` keeps an explicit replica count from 1 to 50, and `automatic` renders an independent `autoscaling/v2` `HorizontalPodAutoscaler`;
- `stateful` and `database` render as singleton `StatefulSet` workloads with stable names and persistent volume claims;
- migrations render as content-addressed `Job` resources so schema work is separate from API replica count;
- changing a web or API image does not recreate an unchanged database workload or its volume.

The generated YAML is reviewable before apply. Real clusters require digest-pinned images and a dedicated non-system namespace. DEPLj first asks the Kubernetes API to perform a server-side dry run, then uses non-forcing server-side apply with the `deplj` field manager, waits for migration Jobs and workload rollouts, and stores desired and observed state. Every generated object—including each HPA—has a recorded desired hash. Post-apply observation verifies presence and `deplj` field ownership; missing resources or server-side field conflicts block the application without `--force-conflicts` and remain visible in the managed-application row. Demo mode simulates the same durable job flow without touching a cluster.

Every application plan also shows the namespace safety boundary before apply. Workloads and migration Jobs use a dedicated ServiceAccount with token automount disabled and an empty namespace Role, a ResourceQuota budgets workload objects and rollout surge pods, a LimitRange supplies conservative defaults when a component omits resources, and NetworkPolicies admit same-application traffic plus ports explicitly marked public. Egress is deliberately left open so external databases, caches, object storage, and APIs keep working. Referenced Kubernetes Secret names and keys are listed as prerequisites; values are never accepted by this manifest or rendered into YAML. See [Kubernetes namespace isolation](docs/kubernetes-isolation.md).

Scaling belongs to each stateless component, so changing `web` never changes `api` or another application's workers. Legacy `replicas: 3` remains valid and is interpreted as fixed scaling. The explicit form is:

```yaml
services:
  - name: web
    image: ghcr.io/acme/web@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
    scaling:
      mode: automatic
      minReplicas: 2
      maxReplicas: 8
      cpuUtilization: 70
      memoryUtilization: 75
    resources:
      requests:
        cpu: 200m
        memory: 256Mi
      limits:
        cpu: 1
        memory: 512Mi
```

Automatic scaling requires at least one CPU or memory utilization target and a matching resource request. Targets are limited to 1–100%, replica bounds remain 1–50, and `minReplicas` cannot exceed `maxReplicas`. Stateful and database roles remain **Single instance**; a StatefulSet replica count alone does not configure safe database or queue replication. A cluster may accept the HPA resource while still reporting metrics as unavailable, so production acceptance must verify Metrics Server separately before relying on automatic scaling.

The exact isolation, validation, rollout-observation, drift, UI, and browser evidence for component scaling is recorded in [`docs/kubernetes-scaling.md`](docs/kubernetes-scaling.md). Real sustained-load HPA behavior and managed Metrics Server lifecycle remain separate release gates.

When an external cluster has no resource metrics API, **Review Metrics Server plan** selects a release from the upstream compatibility matrix rather than using a moving `latest` URL. Kubernetes 1.31–1.33 receives the pinned v0.8.1 manifest; Kubernetes 1.34+ receives v0.9.1. The dialog exposes the release URL, official SHA-256, verification, `kubectl diff`, non-forcing server-side apply, rollout wait, and `kubectl top` checks. DEPLj only copies this reviewed command sequence—the operator must run it explicitly, and unknown or unsupported Kubernetes versions are blocked.

## Standalone Docker servers

DEPLj can place an environment on the local engine or a named Docker context. Create and verify the context under the same operating-system account as the DEPLj process before connecting it in **Destinations**:

```sh
docker context create deplj-edge --docker host=ssh://deplj@edge.example
docker --context deplj-edge version
```

For a containerized control plane, mount only the deliberately provisioned Docker context and the SSH or mutual-TLS material it needs; do not expose an unauthenticated TCP daemon. The shipped Compose definitions persist the entire Docker CLI configuration in `deplj_docker_config`. Treat this volume as secret-bearing: Docker copies mutual-TLS client keys and certificates into `contexts/tls`, and `config.json` can contain registry authentication. Encrypt its backups, restrict them to the same administrative trust boundary as the live control plane, rotate credentials after suspected disclosure, and never attach the volume to an ordinary diagnostics or support bundle. The destination form records the context name, an IPv4 address reachable by DEPLj and the ingress layer, and the workload bind address. Environment placement is snapshotted into every release, so later edits cannot silently move an in-flight deployment, rollback, or cleanup operation to another engine.

The disposable context-placement gate is implemented in `frontend/e2e/live-remote-destination.mjs` and exposed as `npm run test:acceptance:remote`. It requires a fresh acceptance control plane, a pre-created non-default context, and a digest-pinned fixture image through the `DEPLJ_ACCEPTANCE_*` environment variables declared by the script.

## Observability

Open **Observability** to inspect the installation as it runs. The live stream records method, path, response status, duration, and timestamp for the most recent 512 requests in memory; it never captures headers, cookies, bodies, query values, or credentials. Refreshing or restarting DEPLj clears the in-memory request history.

The combined terminal can show all projects, one project, or one runtime source. It streams bounded snapshots every two seconds and supports pause, follow, filter, copy and download controls. Timestamps, log levels, HTTP methods and response status are highlighted without interpreting arbitrary output as HTML. Docker-backed deployments read recent container output. Kubernetes replica placement opens the same terminal directly for an observed pod and all of its containers; the project-wide combined stream still requires a managed release association. The resource view samples the DEPLj process and host, Docker containers when the socket is present, and SQLite pool occupancy, probe latency, page allocation, and WAL size. SQLite does not expose server-style query load, so these are pressure indicators rather than a query profiler.

Every release detail screen reconstructs the durable execution path as **Source → Validate → Build → Stage → Verify → Promote**. The stage rail distinguishes queued, running, succeeded, failed, canceled, and skipped work; selecting a stage filters the terminal without losing the full-run view. Worker output is polled from redacted, bounded job events every two seconds and highlights timestamps, severity, stage, common build tools, HTTP status, and process exit status. Failure panels preserve the category, message, attempt/max-attempt context, and the last safe operator action instead of reducing the run to a generic failed badge.

The detailed execution contract and its unit, browser, and disposable-lab evidence are recorded in [`docs/release-execution.md`](docs/release-execution.md).

## Managed routes

Public routes use Nginx UI's managed-ingress API. A route selects an environment workload service, path, and TLS policy. DEPLj groups paths for the same host into one owned ingress, sends idempotent writes with `owner=deplj` and `force=false`, waits for the requested generation to become `Ready`, and only then changes the active release. A failed render, certificate, health check, `nginx -t`, reload, ownership conflict, or timeout leaves the previous traffic configuration and active deployment unchanged.

The Nginx UI service token needs `api:read` for connection checks and `api:write` for previews and reconciliation. Its `AllowedBackends` setting must include `DEPLJ_HOST_ADDRESS`. Existing-certificate routes use the numeric certificate ID; ACME routes can use HTTP-01 or a configured DNS credential. VoidAuth-protected routes remain a blocking guided-manual workflow until its machine-authentication contract is verified. The supported security baseline starts at VoidAuth `v1.19.2`; DEPLj displays the exact target and group policy, disables preview and reconciliation, and keeps release readiness blocked instead of borrowing an interactive administrator session.

## Portainer installation

1. Generate a 32-byte master key and base64-encode it. Store it in a Portainer environment variable named `DEPLJ_MASTER_KEY` or use the file-secret form in the root `compose.yaml`.
2. Generate a separate random first-run token of at least 24 characters. Set `DEPLJ_SETUP_TOKEN` in Portainer, then enter the same value once when claiming the installation. It is not persisted in the browser or database.
3. Edit `DEPLJ_PUBLIC_URL` and `DEPLJ_HOST_ADDRESS` in `deploy/portainer/compose.yaml`. The host address must be reachable from DEPLj and the Nginx UI machine; it normally must not be `127.0.0.1`. If Docker cannot bind that advertised address, set `DEPLJ_DOCKER_BIND_ADDRESS=0.0.0.0` and firewall the managed port range to trusted ingress only.
4. Use the published version of `ghcr.io/archways404/deplj`. Configure registry access in Portainer when the package is private. To test a local build, load its image onto the target Docker engine and set `DEPLJ_IMAGE` to that exact local tag.
5. Deploy the stack and put port 8080 behind the existing TLS proxy.
6. Complete owner setup, then open Settings and resolve every required readiness item.

Environment-variable secret fallbacks are convenient in Portainer but are less isolated than mounted Docker secrets. Prefer the root Compose file's `deplj_master_key` and `deplj_setup_token` secret mounts where possible. The setup token is ignored after the owner exists; rotate it after a successful claim, then retain the rotated value securely because DEPLj validates the configuration on every startup.

## Backup and restore

A usable control-plane backup contains all three items from the same installation:

1. `/var/lib/deplj/deplj.db` using SQLite's online backup mechanism or after stopping DEPLj;
2. `/run/secrets/deplj_master_key` or the exact `DEPLJ_MASTER_KEY` value;
3. the stack configuration and environment values.

When standalone Docker destinations are configured, back up the secret-bearing `deplj_docker_config` volume with encryption and access controls equivalent to the master key. Docker may have copied mutual-TLS private keys into this volume, and registry credentials may also be present. Back up any separately mounted SSH or TLS material under the same controls. A restored database can describe a destination, but cannot reconnect without the matching Docker configuration and transport material.

The database may be copied consistently while stopped:

```sh
docker compose stop deplj
docker run --rm -v deplj_data:/source -v "$PWD/backup:/backup" alpine cp /source/deplj.db /backup/deplj.db
docker compose start deplj
```

Store the master key separately from the database backup. A database without its matching key cannot decrypt integration credentials or project secrets. Application volumes are not part of a DEPLj backup.

An owner can also open **Readiness and recovery** and download a consistent online SQLite snapshot. This uses SQLite `VACUUM INTO`, records an audit event, and never packages the master key. The downloaded file still contains encrypted credentials and must be stored as sensitive data.

To restore, stop DEPLj, restore the database into the data volume, restore the identical master key, then start the same or a migration-compatible newer image. Confirm `/health/ready` and the Settings readiness report before promoting any release.

## Health endpoints

- `GET /health/live` checks that the process and event loop respond.
- `GET /health/ready` checks that the migrated database is reachable and the worker is running.
- Authenticated `GET /api/diagnostics` reports Docker, Compose, Git, port-pool, and integration readiness without making optional integrations part of process liveness. The same response exposes a fail-closed `security_boundary` object. `PUT /api/security-boundary` records the owner's four operational confirmations with actor and timestamp; release readiness remains false unless the public URL is HTTPS and every confirmation is current.

## Honest current limitations

- Docker must be available to the control plane. The digest-pinned OCI pull, hardened stage, HTTP readiness, automatic promotion, direct traffic, and cleanup path is accepted against Docker Desktop 29.8; the broader clean-Linux Git/Compose and restart-recovery matrix remains a release gate.
- Standalone Docker engines require an SSH- or mutual-TLS-backed context to be created or mounted where the DEPLj process runs. The GUI probes and uses that context but does not yet generate transport credentials, supports IPv4 advertised addresses in this release, and still needs the physical Linux-host acceptance matrix. Private-registry authentication uses the selected daemon's credential store.
- Compose applications must use DEPLj-managed secret bindings and routed ports. Non-built service images must be pinned by SHA-256 digest; host binds, external volumes/networks, custom driver options, replicas, and elevated runtime features are rejected instead of silently expanding Docker-socket authority.
- Managed public routes require a current Nginx UI release exposing the documented managed-ingress API and a service token with `api:write`. A real target-version contract run remains a release gate; DEPLj does not edit unowned sites or use force takeover.
- VoidAuth's current interactive-admin routes are not treated as a service-token contract. When safe machine authentication is unavailable, the route remains `manual_action_required` until the operator completes and verifies the guided action.
- Infrastructure rollback switches traffic and runtime state only. It cannot reverse database migrations or shared persistent data.
- Kubernetes application apply is available for reviewed `deplj.io/v1alpha1` manifests, but it is separate from the Git-driven Docker release/route promotion pipeline. Automatic registry credential creation and Nginx traffic promotion for Kubernetes Services remain release gates.
- Kubernetes pod metrics require Metrics Server. Direct per-pod terminal logs are available from replica placement, but cluster-wide application logs are not yet associated with DEPLj release records; the combined observability screen reports this boundary instead of fabricating values.

Before publishing a tag, complete [the release checklist](docs/release-checklist.md). The checklist deliberately blocks a production claim until the remaining disposable Linux Docker matrix and target integration contracts have been exercised.

Run `pwsh -File deploy/Verify-ImmutableImages.ps1` before publishing or updating a production stack. The same gate runs in CI and the release workflow; it resolves every shipped DEPLj Compose stack, rejects untagged and `latest` images, requires exact semantic versions for production, and verifies that the release workflow attests the pushed digest.

## License

Community code is licensed under GNU AGPLv3. Commercial use remains permitted by the AGPL. Any future separate commercial license must be offered outside the community license and depends on maintaining the necessary copyrights.
