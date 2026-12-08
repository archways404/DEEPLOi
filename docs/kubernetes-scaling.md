# Kubernetes component scaling evidence

DEEPLOi treats scaling as a component property. An application does not have one shared replica count, and applications connected to the same cluster do not share scaling state. The generated resource name, namespace, desired hash, field ownership, rollout observation, and optional HPA remain attached to one component.

## Supported model

| Mode | Desired workload | Additional resource | Metrics dependency |
| --- | --- | --- | --- |
| Single instance | One Deployment replica | None | None |
| Fixed replicas | The requested Deployment replica count | None | None |
| Automatic scaling | The HPA maintains replicas within the configured bounds | One `autoscaling/v2` HPA targeting that Deployment | Every selected utilization metric requires its matching resource request and the cluster metrics API |

Stateful and database components remain one-replica StatefulSets with stable PVC identity. This generic model does not pretend to configure database, queue, or cache replication.

## Isolation and ownership contract

- Resource identity includes the application and component name. Updating `app1/web` cannot rewrite `app1/worker` or any `app2` resource.
- Every generated resource has a content-derived desired hash. Apply and dry-run use field manager `deplj` with forced ownership disabled.
- Automatic plans leave `Deployment.spec.replicas` to the HPA so reapplying a deployment won't reset its desired replica count. On an existing Deployment, changing from fixed to automatic scaling can temporarily return to Kubernetes' default of one replica before the HPA reconciles. [Kubernetes horizontal autoscaling](https://kubernetes.io/docs/concepts/workloads/autoscaling/horizontal-pod-autoscale/)
- Observation records ready and target replicas for each Deployment or StatefulSet, plus current and desired replicas for each HPA.
- Missing resources and foreign field managers become drift. DEEPLOi reports the conflict instead of taking ownership.
- Missing resource metrics disables utilization reporting and automatic-scaling readiness without making fixed replicas or basic cluster health unavailable.

## Managed Metrics Server

DEEPLOi uses the k3s-packaged Metrics Server RBAC and APIService. Managed startup
pins the Deployment image to the release-tested multi-platform digest for its
k3s version. The Full bundle also verifies the pin and resource metrics during
install acceptance and reapplies it during reviewed maintenance. Existing
container instances keep their original startup command until recreated.
External clusters retain the reviewed installation plan and are never modified
automatically. [K3s packaged components](https://docs.k3s.io/installation/packaged-components)

The [native Full autoscaling gate](../deploy/lab/README.md#native-full-autoscaling)
checks the pinned image, independent scaling, and DEEPLOi’s response to the
resource metrics API going offline and recovering.

## Acceptance matrix

| Behavior | Evidence |
| --- | --- |
| Omitted configuration remains one instance | `omitted_scaling_remains_one_single_instance` |
| Fixed, single, and automatic policies remain independent across two applications in one namespace | `two_applications_keep_every_component_scaling_policy_independent` and the Kubernetes operator browser scenario |
| Generated HPA targets only its component Deployment | `automatic_scaling_renders_an_independent_v2_hpa` |
| Invalid bounds, targets, and missing requests are rejected | `automatic_scaling_rejects_each_invalid_bound_and_metric_shape` and `automatic_scaling_requires_matching_resource_requests` |
| Guided API updates rewrite one service and revalidate the result | `guided_scaling_update_rewrites_and_revalidates_the_manifest` and the browser scaling editor scenario |
| Rollout counts stay attached to the observed workload | `application_drift_preserves_independent_workload_rollout_counts` |
| Missing resources and foreign ownership block readiness without force | `application_drift_reports_missing_and_foreign_resources` and the browser ownership-conflict scenario |
| Metrics absence has an explicit degraded state | `cluster_overview_explains_unhealthy_workloads` and the Metrics Server planning browser scenario |

The [live autoscaling gate](../deploy/lab/README.md#live-kubernetes-autoscaling)
uses a disposable k3s cluster with real Metrics Server. Two components
start at one replica. The test drives sustained CPU load in only one,
waits for that component to reach three ready replicas, removes the load,
and waits for the configured scale-down window and return to one replica.
The control component stays at one replica. Stopping Metrics Server must
disable the reported automatic scaling capability while leaving fixed scaling
and workload observation available. The gate then restarts Metrics Server
and checks that DEEPLOi detects it again.

Native Full still requires a separate lifecycle acceptance run on a
supported host, including Metrics Server provisioning and recovery.
