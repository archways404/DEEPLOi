# Architecture

DEPLj is one Rust/Axum process serving a Vite/React application and a same-origin JSON/SSE API. SQLite in WAL mode stores desired state, observed state, audit history, and durable jobs. The production image includes Docker CLI, Compose, Git, and certificate authorities.

The central invariant is that external mutation and database acknowledgement are separate recorded steps. A restart causes reconciliation or a retry; it does not cause DEPLj to guess that an unacknowledged Docker, Nginx, or DNS operation failed.

## Core modules

- `domain`: source strategy validation, normalization, deterministic rendering, and legal release transitions.
- `security`: password hashing, session material, authenticated secret encryption, and log redaction.
- `jobs`: leasing, heartbeats, expired-lease recovery, cancellation, state transitions, failure cleanup, promotion, rollback, and event streaming.
- `runtime`: exact-commit workspaces, Dockerfile/Command/Compose validation and builds, immutable image identity, release-specific candidates, port leases, runtime reconciliation, readiness checks, and retained workload stop/start.
- `adapters`: supervised CLI and HTTP boundaries with argument arrays, timeouts, and kill-on-drop; no user-provided host-shell interpolation.
- `api`: authenticated control-plane contract, CSRF enforcement, webhook HMAC verification, and audit creation.
- `application_manifest`: constrained multi-component application validation, independent single/fixed/automatic stateless scaling, resource-request validation, and deterministic Deployment, StatefulSet, HPA, Service, and migration Job rendering.

## Release lifecycle

`queued -> fetching -> validating -> building -> built -> staging -> verifying -> ready -> promoting -> active -> retired`

Any non-terminal state may fail or be canceled. Only `ready` can promote. An active release may retire or be marked rolled back. A queued or ready release may be superseded by a newer webhook delivery.

The release API derives six stable operator stages from that ledger: `source`, `validate`, `build`, `stage`, `verify`, and `promote`. It does not create a second source of truth. Each stage reports its outcome, start/end timestamps, duration, job attempt context, and a structured failure only when the durable release and job records support it. Process events are assigned to the stage that was active when they were emitted. Command adapters retain the process exit code, and runtime events attach that code to already bounded and redacted stdout/stderr metadata.

## Ownership model

Every Docker runtime, Compose project, route, DNS record, and VoidAuth rule has a recorded owner marker and external identifier. Reconciliation stops on drift rather than overwriting an adopted or externally edited resource. Project deletion is a cleanup job, not a cascading database delete.

Runtime placement belongs to an environment, not a global project switch. A Docker/Compose environment may reference one Docker destination and cannot carry Kubernetes placement fields. A Kubernetes environment must reference one connected cluster and a dedicated non-system namespace and cannot carry a Docker destination. An application apply may bind to an environment only when the manifest application name matches the project slug and the request cluster and manifest namespace match that environment exactly. Cluster disconnect is blocked while an environment still references it. Placement changes update desired control-plane intent and never imply that DEPLj migrated or removed an existing workload. The complete contract is documented in [`runtime-placement.md`](runtime-placement.md).

Kubernetes component scaling is part of the desired manifest, not a cluster-wide application setting. An omitted scaling block resolves to one instance, legacy `replicas` resolves to fixed scaling, and automatic scaling resolves to one `autoscaling/v2` HPA targeting only that component's Deployment. Generic stateful and database components are intentionally singleton workloads; application-level replication remains outside this generic control plane. Non-forcing server-side apply keeps ownership conflicts visible instead of taking over fields managed by another controller.

Each rendered Kubernetes resource has a content-derived desired hash stored with the application, field manager `deplj`, and `force_conflicts=false`. Dry-run and real apply share that ownership contract. Reconciliation observes Deployments, StatefulSets, Services, Jobs, and HPAs by label, verifies resource presence and `managedFields`, and records current/desired HPA replicas. A missing resource or foreign field owner produces structured drift state and blocks readiness; DEPLj never resolves it by silently forcing ownership.

The rendered desired set also owns the namespace-scoped safety resources described in [`kubernetes-isolation.md`](kubernetes-isolation.md): ServiceAccount, empty Role and RoleBinding, ResourceQuota, LimitRange, and NetworkPolicy. Workload tokens are not mounted. Same-application ingress is allowed and public ports receive a separate explicit ingress rule; egress stays unrestricted to avoid silently breaking external service dependencies. Secret references contribute only required names and keys to the plan and Pod `secretKeyRef` entries. DEPLj never renders Secret values into an application plan. Reconciliation includes these safety resources in the same desired-hash and field-ownership checks as workload objects.

The application planner has one manifest model for both expert and guided workflows. Scaling controls submit a typed service patch to the backend, which parses the current YAML, replaces only that service's scaling and resource blocks, serializes canonical YAML, and runs the complete validation and render path again. The browser never attempts to modify YAML with text matching, and an invalid guided change cannot become an applyable plan.

Stateless components that may run more than one replica receive a soft `topologySpreadConstraint` on `kubernetes.io/hostname` plus preferred pod anti-affinity for their application/component labels. `ScheduleAnyway` preserves the one-node k3s experience while allowing the scheduler to distribute replicas when more nodes are ready. The cluster overview correlates Pod owner references through ReplicaSets back to Deployments and reports each pod's scheduler node. This is placement evidence, not a high-availability claim: multiple replicas on one node still share that node's failure domain, and stateful/control-plane availability remains a separate lifecycle.

Pod inspection uses the encrypted cluster connection and a fixed `kubectl get pod` plus `kubectl logs` argument array; names are validated as Kubernetes DNS path segments and never interpolated into a host shell. Each two-second snapshot includes all pod containers, prefixes and timestamps, clamps the requested tail, and truncates delivered output. Before response delivery, DEPLj decrypts its stored secret catalog only in process memory and redacts known plaintext and base64 forms. The UI states the remaining boundary: values managed only outside DEPLj cannot be recognized and may still appear in application output.

Basic Kubernetes API health and resource-metrics capability are separate observations. The cluster overview can remain healthy when `metrics.k8s.io` is unavailable, but it reports automatic utilization scaling as unavailable in that state. When metrics are present, DEPLj correlates HPA desired/current replicas and CPU or memory utilization with their targets. This observation does not install Metrics Server or claim that an HPA has reconciled successfully; installation lifecycle and sustained-load acceptance remain independent release gates.

Connected clusters are currently external ownership boundaries. Kubernetes is the workload engine; distribution and ownership are independent metadata so k3s, RKE2, cloud services, and generic conformant clusters share the same application model. Kubeconfigs are parsed before encryption and before every command, with only embedded token or client-certificate authentication accepted; executable plugins, file credentials, proxy URLs, basic authentication, and insecure TLS fail closed. Disconnect removes only the encrypted connection and DEPLj bookkeeping and never contacts or destroys the cluster. See [`kubernetes-connections.md`](kubernetes-connections.md) for the complete threat boundary. If metrics are absent, DEPLj derives a version-compatible, immutable Metrics Server release plan, including the official manifest digest and commands to download, verify, diff, apply without forced field ownership, wait, and probe. The control plane does not execute that sequence; copying it is an explicit operator action. A future DEPLj-managed cluster path may own installation lifecycle only after backup, upgrade, rollback, and compatibility gates are implemented.
