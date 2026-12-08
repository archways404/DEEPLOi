# Runtime placement

An environment is DEEPLOi's placement boundary. Each environment selects exactly one workload runtime while a project may contain several environments using different runtimes.

## Docker and Compose

A Docker/Compose environment runs through the immutable release pipeline. It targets either the Docker engine on the DEEPLOi host or one connected Docker destination. A release snapshots that destination so later configuration changes cannot silently redirect an in-flight release. Kubernetes cluster and namespace fields are rejected for this runtime.

## Kubernetes

A Kubernetes environment references one connected cluster and one dedicated non-system namespace. The namespace must be a valid Kubernetes DNS label and cannot be `default`, `kube-system`, `kube-public`, `kube-node-lease`, or another protected system namespace.

The project environment page opens the application planner with the project slug, assigned cluster, namespace, and environment identity. The API repeats every important check; browser parameters are never trusted. An environment-bound apply is accepted only when:

- the environment still uses the Kubernetes runtime;
- the request targets the environment's assigned cluster;
- the manifest namespace equals the environment's dedicated namespace;
- the manifest application name equals the assigned project slug; and
- the environment is not already bound to a different managed Kubernetes application.

The resulting managed-application record keeps the environment and project association visible. A cluster cannot be disconnected while an environment references it, and disconnecting an unassigned external cluster removes only DEEPLOi connection records and bookkeeping.

The project overview uses those assignments as its observation boundary. It requests live state separately for each Kubernetes environment's stored cluster and namespace, never expands the query to other namespaces, and shows only nodes that currently carry the returned pods. One unavailable cluster produces an environment-level error without hiding healthy environments in the same project. Managed application status, desired resources, drift, workload readiness, replica placement, and pod logs stay available from the project page.

## Changing placement

Changing runtime placement records operator intent. It does not migrate containers, Kubernetes resources, volumes, databases, routes, or traffic. DEEPLOi deliberately does not infer that an old workload should be deleted just because the environment now points elsewhere. Operators must review data movement and retirement separately.

The Releases page accepts only Docker/Compose environments. Kubernetes environments are sent to the reviewed application plan instead of being queued into an incompatible pipeline. GitHub push webhooks likewise do not create Docker releases for Kubernetes environments.

## Current boundary

Connected clusters are externally owned infrastructure. DEEPLOi can plan, apply, observe, and reconcile explicitly managed application resources, but does not install, upgrade, or destroy an external cluster. Managed k3s lifecycle remains a separate backlog milestone; namespace-scoped RBAC, quota, limit-range, secret prerequisites, and network-policy planning are already part of every rendered application plan.
