# Kubernetes namespace isolation

DEEPLOi gives each Kubernetes environment a dedicated non-system namespace and renders a reviewable safety plan with every application. The same resources pass through server-side dry run, non-forcing apply, desired-hash recording, and field-ownership observation as the application workloads.

Provision the namespace before deploying. On an external cluster, a cluster administrator creates it and grants DEEPLOi credentials access to its workload and safety resources. A Full preview cluster uses the reviewed namespace grant. The workload apply leaves the Namespace object itself under the administrator or helper's ownership. If the namespace is missing, the dry run blocks the operation and identifies the prerequisite.

## Workload identity and RBAC

Every application receives a `<application>-runtime` ServiceAccount. Deployments, StatefulSets, and migration Jobs select it explicitly and set `automountServiceAccountToken: false`. DEEPLOi also renders an empty namespace Role and RoleBinding named `<application>-no-api-access`. This makes the default permission boundary inspectable without granting Kubernetes API access.

An application that eventually requires API access needs a separate, reviewed capability model. Arbitrary Role rules are not accepted in `deplj.yaml`.

## Capacity guardrails

The generated ResourceQuota limits object counts rather than guessing a total CPU or memory budget:

- the pod budget includes the configured maximum replica count, one rolling-surge pod per stateless workload, stateful workloads, and migration Jobs;
- Deployment, StatefulSet, Service, Job, and persistent-volume-claim counts are bounded from the declared plan; and
- a small non-zero floor avoids making a valid namespace impossible to update when a category is initially unused.

The LimitRange supplies a `100m` CPU and `128Mi` memory request plus a `2` CPU and `1Gi` memory limit when a container omits that value. Explicit per-component resources take precedence. These defaults are visible in the UI and generated YAML before apply.

## Network policy

The baseline ingress NetworkPolicy selects only this application's pods and permits traffic from pods carrying the same application label. Each component with a port marked `public: true` receives a second policy that permits routed traffic to only those declared TCP ports.

Egress remains unrestricted. This preserves connections to external database servers, Valkey/Redis, S3-compatible object storage, package services, and third-party APIs. A future egress editor must model DNS and named external dependencies before it can safely default-deny outbound traffic.

NetworkPolicy enforcement depends on the cluster's CNI. The plan describes and applies the Kubernetes policy objects but does not claim enforcement when the connected cluster lacks a policy-capable CNI.

## Replica placement

When a stateless component can run more than one replica, DEEPLOi adds a soft topology-spread constraint for `kubernetes.io/hostname` and preferred pod anti-affinity for that component's labels. The scheduler should distribute replicas across available nodes, while `ScheduleAnyway` prevents a small one-node cluster from deadlocking.

The cluster overview resolves Pod owners through ReplicaSets to their Deployment, shows the assigned node for every observed Pod, and summarizes pod counts on each node. The UI warns when several replicas still share one scheduler node. This distinction matters: more replicas on one machine improve process replacement, rolling updates, and throughput, but they cannot survive loss of that machine.

Each observed Pod can be inspected in a terminal without copying a `kubectl` command. DEEPLOi fetches all container logs with timestamps and source prefixes, clamps and truncates output, and refreshes the terminal every two seconds. Every encrypted value stored in DEEPLOi is used as a redaction candidate in plaintext and base64 form. Secrets created only outside DEEPLOi are not available to that redactor, so the terminal discloses that external values may still appear.

## Secret prerequisites

`deplj.yaml` may reference a Kubernetes Secret name and key through `secretKeyRef`. DEEPLOi deduplicates those references and shows them as prerequisites. It does not accept or render Secret values, does not create placeholder Secret objects, and does not overwrite an existing Secret.

The central encrypted secret catalog and a future explicit Kubernetes secret-sync flow are separate lifecycle concerns. Until that flow is implemented, the referenced Secret must already exist in the dedicated namespace.

## Protected namespaces

Planning rejects `default`, the DEEPLOi system and acceptance namespaces, and any namespace beginning with `kube-`. Environment-bound applies require an exact match between the environment's dedicated namespace and the manifest namespace.
