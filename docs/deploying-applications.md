# Deploy applications with DEPLj

## Organize projects

Open **Projects → Create project** and attach a GitHub repository, a digest-pinned container image, or an existing source. Each source can have its own environments. For example, **Production** can follow `main` on one destination while **Development** follows `dev` on another. Use **Branch settings** to change the branch, or **Configure placement** to change the runtime target for future deployments. See [runtime placement](runtime-placement.md).

The project page shows its sources, environments, and recent releases. **Overview** spans projects, and **Issues** links to individual failures and affected resources.

## Docker and Compose

Choose a local Docker engine or a connected Docker context. DEPLj can build a Dockerfile or supported Compose application from an exact Git commit, or pull a digest-pinned image. For private repositories, select a GitHub connection in source settings.

A release stages a candidate and checks its readiness before promotion. A manual approval can keep Production on its active release until you promote the candidate. Rollback switches traffic and runtime state to a retained deployment after health verification. Database migrations and other persistent data changes need their own recovery procedure.

Compose uses managed ports and secret bindings. Images for services DEPLj does not build must be digest-pinned. Host binds, external volumes and networks, privileged containers, Docker socket mounts, and other host authority are rejected. The release stages and their failure modes are described in [release execution](release-execution.md).

### Configure Docker and Compose variables

Open **Project variables** for values shared across a project’s repositories. Open a source’s **Variables** tab for source defaults, branch values, or environment overrides. The `.env` text area accepts batches of `KEY=value` lines.

```dotenv
APP_ENV=development
LOG_LEVEL=debug
API_BASE_URL=https://api.dev.example.test
```

From highest to lowest priority, DEPLj resolves each key in this order:

1. Environment override
2. Source branch value
3. Project branch value
4. Source default
5. Project default

Saving updates the supplied keys together. Remove a key explicitly to fall back to its inherited value. Saved plaintext stays hidden. DEPLj stores it encrypted and records the resolved version for each new release. Runtime values must fit on one line. Select **Save as BuildKit secrets** to save values for build steps, including multiline values.

### Connect GitHub push events

In source **Settings → GitHub push webhook**, copy the payload URL and set a shared secret in DEPLj and GitHub. Configure GitHub to send push events as `application/json`. A matching Docker or Compose branch can queue a release when the environment uses the push trigger. For Kubernetes, a matching push prepares a review for the exact commit. You apply that review explicitly.

### Configure Docker readiness

Open the project’s **Environments** page and select **Readiness settings** on the Docker environment. Enter an HTTP path served by your application, such as `/ready`, and a timeout from 1 to 900 seconds. DEPLj uses the saved settings when it starts a candidate and checks that the application is ready.

## Kubernetes

Connect an existing cluster in **Kubernetes** or open the local k3s preview from the connection flow. The [self-hosting guide](self-hosting.md#connect-kubernetes) describes the kubeconfig requirements. Choose a dedicated non-system namespace for each environment.

- **Start from an image.** In **Applications → Deploy application → Image on Kubernetes**, select the cluster and a dedicated namespace that already exists. Enter a digest-pinned image and, optionally, a port for an internal Service. Select **Validate and render** to review the resources, then **Apply to cluster**. Use **Edit manifest** when you need more components or settings.
- **Start from a branch.** Add a Kubernetes repository source and place `deplj.yaml` at the root of its deployment branch. The import review gives the application name and namespace to use. Open **Review deployment → Prepare branch**, inspect the generated plan, and select **Apply to cluster**.
- **Start from a manifest.** Open **Kubernetes → Managed applications → Plan application**. Paste a `deplj.io/v1alpha1` Application and review the generated YAML. The schema supports stateless Deployment components, singleton StatefulSets with persistent storage, and one-shot migration Jobs.

Define Kubernetes environment values in the manifest and reference existing Kubernetes Secret names and keys for sensitive data. Keep Secret values in the destination namespace. Each environment follows its own branch, so Development and Production can use different manifests and Secret references.

DEPLj asks the cluster for a server-side dry run before applying with a dedicated field manager. Ownership conflicts prevent application. Review the app’s ServiceAccount, quotas, resource defaults, network policy, and Secret prerequisites in the plan. See [namespace isolation](kubernetes-isolation.md) and [component scaling](kubernetes-scaling.md).

The **Kubernetes** screen shows cluster health, namespace inventory, and rollout status. **Topology** follows relationships among Ingress, Services, workloads, pods, and storage. Open **Inspect logs** from replica placement for a pod’s bounded terminal stream. Workload health is available without Metrics Server. CPU and memory utilization and HPA targets depend on the metrics API.

## Routes and observability

Managed routes use Nginx UI to point a host and path at a Docker-backed service. The integration needs a scoped service token and an allowed backend address. Route reconciliation waits for the managed ingress generation before switching traffic. VoidAuth-protected routes show **Blocked** and expose the guided manual steps in **Route details**. Kubernetes Service routing is configured separately from this promotion flow. See [integration contracts](integration-contracts.md).

Open **Deployments → Logs** for an individual runtime, or **Observability** for request metadata, the combined runtime stream, and process, Docker, and SQLite metrics. Kubernetes pod logs are available directly from the assigned cluster and namespace. Use **Activity** for the audit trail and background jobs.

In **Activity → Audit log**, use **Older** and **Newer** to browse the audit history. Search and outcome filters apply to the current page and stay selected as you move between pages.
