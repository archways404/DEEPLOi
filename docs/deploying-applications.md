# Deploy applications with DEEPLOi

## Organize projects

Open **Projects → Create project** and attach a GitHub repository, a digest-pinned container image, or an existing source. Each source can have its own environments. For example, **Production** can follow `main` on one destination while **Development** follows `dev` on another. Use **Branch settings** to change the branch, or **Configure placement** to change the runtime target for future deployments. See [runtime placement](runtime-placement.md).

The project page shows its sources, environments, and recent releases. **Overview** spans projects, and **Issues** links to individual failures and affected resources.

### Attach repositories from GitHub accounts

If **Connect GitHub with a code** is available, choose it, open GitHub, and
approve the code shown in DEEPLOi. The instance receives its credentials directly
from GitHub. Device sign-in requires a public OAuth App client ID with device
flow enabled. It needs no callback or client secret on your instance.
[GitHub device flow](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps#device-flow)

DEEPLOi ships a default public client ID, so no GitHub credentials or callback
settings are needed for device sign-in. Set `DEPLJ_GITHUB_DEVICE_CLIENT_ID`
on the DEEPLOi service to use an OAuth App you own, or set it to `disabled` if
you want to hide device sign-in on your instance.

To enable **Connect with GitHub**, register a [GitHub OAuth App](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/creating-an-oauth-app)
for this DEEPLOi installation. Use the DEEPLOi public origin as the homepage and
append `/api/integrations/github/oauth/callback` for the authorization callback
URL. For example, use `https://deploy.example.com/api/integrations/github/oauth/callback`.
Set `DEPLJ_GITHUB_OAUTH_CLIENT_ID` and `DEPLJ_GITHUB_OAUTH_CLIENT_SECRET` on the
DEEPLOi service, then redeploy. The supplied Portainer stack reads them from its
environment variables.

As the DEEPLOi owner, open **Integrations → Connect with GitHub** and authorize
the account you want to use. With either sign-in method, repeat to connect
another account. If GitHub asks you to authorize again, reconnect using the
same account to keep your source assignments.

Both authorization flows request GitHub’s `repo` permission for private
repositories. This permission includes write access even though DEEPLOi uses
it to read repositories. For repository-specific read-only access, use a
GitHub App installation or a fine-grained token.

For token-based setup, open **Integrations → Add GitHub account** (or **Add
GitHub token** when OAuth or device sign-in is configured). Give the connection a name and a [fine-grained personal access token](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens) with read-only **Contents** permission on the repositories you want to deploy. Repeat for other accounts or repository sets. Test each connection in **Integrations**.

On a project page, choose **Add repository → Browse GitHub repositories**. Select a connection and repository. DEEPLOi fills the repository URL, visibility, and default branch. The selected credential stays with that source and is used to fetch code for Docker and Kubernetes workflows. You can rotate the token in **Integrations** and change the connection in source settings. To deploy when GitHub receives a push, configure the [push webhook](#connect-github-push-events) for that source.

### Connect a repository-scoped GitHub App

1. Register a GitHub App with **Contents: Read-only**, then install it on the account or organization that owns the source. Select only the repositories you intend to deploy.
2. Open **Integrations → Connect GitHub App**. Enter the numeric App ID and installation ID, the repository owner and name, and a private key generated for that GitHub App.
3. Choose that connection in **Browse GitHub repositories**. Each DEEPLOi connection is scoped to one repository from the installation. Add another connection to use another repository.

DEEPLOi encrypts the private key in its vault and requests short-lived installation
tokens restricted to read-only Contents on the selected repository. GitHub App
credentials work for Docker checkout, branch-head lookup, and Kubernetes
manifest review. To rotate the key, create a replacement connection, update the
source assignment, and remove the old connection. Set up push webhooks separately.
[GitHub App installation authentication](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/authenticating-as-a-github-app-installation)

## Docker and Compose

Choose a local Docker engine or a connected Docker context. DEEPLOi can build a Dockerfile or supported Compose application from an exact Git commit, or pull a digest-pinned image. For private repositories, select a GitHub connection in source settings.

A release stages a candidate and checks its readiness before promotion. A manual approval can keep Production on its active release until you promote the candidate. Rollback switches traffic and runtime state to a retained deployment after health verification. Database migrations and other persistent data changes need their own recovery procedure.

Compose uses managed ports and secret bindings. Images for services DEEPLOi does not build must be digest-pinned. Host binds, external volumes and networks, privileged containers, Docker socket mounts, and other host authority are rejected. The release stages and their failure modes are described in [release execution](release-execution.md).

### Configure Docker and Compose variables

From a project’s **Environments** page, open **Variables** on the Docker environment. Add a single variable, or select **Import .env** and paste up to 64 single-line `KEY=value` assignments. Review which keys will replace saved values before importing.

```dotenv
APP_ENV=development
LOG_LEVEL=debug
API_BASE_URL=https://api.dev.example.test
```

An import saves all supplied keys together. New keys are runtime variables, and replacements keep the saved runtime or BuildKit mode. Comments and quoted values are supported. Variable references such as `$APP_ENV` are stored literally. To store a multiline BuildKit secret, add it individually with **Use as a BuildKit secret** selected.

DEEPLOi encrypts saved values and versions the bindings used by new releases. Use **Shared vault values** to store a project secret and link it to specific environments.

Use **Project variables** on the project page to share defaults across its sources. To set a value for one source, open its **Variables → Source and branch variables**. In either editor, select **Docker / Compose** and leave **Variable branch** empty for a default or enter an exact branch name such as `feature/api`, then open that scope. Select **Import .env** to preview and save a batch in the selected scope. Matching keys are replaced in that scope and keep their Runtime or BuildKit setting. New keys are runtime variables, and omitted keys stay saved. A GitHub push uses the pushed branch, and a manual release from the UI uses the environment’s configured branch. The release review lists the effective variable names and where each comes from.

When a name appears in several scopes, DEEPLOi uses the environment value first, followed by the source’s branch value, the project’s branch value, the source default, and the project default. Removing a value lets the next matching scope supply it. Existing releases retain their original values. Saved values are write-only in the editors. These scopes apply to Docker and Compose releases.

### Connect GitHub push events

In source **Settings → GitHub push webhook**, copy the payload URL and set a shared secret in DEEPLOi and GitHub. Configure GitHub to send push events as `application/json`. A matching Docker or Compose branch can queue a release when the environment uses the push trigger. For Kubernetes, a matching push prepares a review for the exact commit. You apply that review explicitly.

Open **Recent push deliveries** under the webhook settings to see whether DEEPLOi queued a release, requested a Kubernetes review, skipped an existing release, or found no environment with a matching branch and push trigger. Use **Open release** to inspect a queued Docker or Compose release. **Refresh deliveries** reloads the newest 25 entries.

If a push is missing, check **Settings → Webhooks → Recent Deliveries** in GitHub for the payload URL, HTTP response, and delivery ID. Confirm that GitHub sent a branch push and uses the same secret saved in DEEPLOi. The DEEPLOi list covers branch pushes processed after this feature was installed. GitHub retains the request and response for failed deliveries.

### Review a Portainer stack

Open **Applications → Review Portainer stack** as the installation owner and
paste the stack's Compose YAML. Remove literal credentials first. You can list
the variable names already available on the target. DEEPLOi lists declared ports,
host bind mounts, named volumes, and variable references to check. The resulting
checklist helps you plan data migration, replace host-level settings, and route
services before deploying from a reviewed repository.

The review reads the supplied document. Portainer and running workloads stay
untouched. Review included files, host-dependent interpolation, and external
storage arrangements on the source host before moving traffic. See the [Portainer migration walkthrough](portainer-migration.md) for a parallel deployment, data cutover, and rollback.

### Preview a branch

On a GitHub source with a **Dockerfile** or **Command** strategy, open **Environments → Branch previews → Configure previews**. Turn on automatic previews, choose an existing Docker environment for placement, readiness, and resource limits, and enter a prefix such as `preview/` and a lifetime of 1–168 hours. Configure the [GitHub push webhook](#connect-github-push-events) on that source before pushing.

Push a branch such as `preview/new-layout`. DEEPLOi runs the exact commit in a separate environment and promotes it after the health check. Open **Branch previews** to find the running endpoint, release, and expiry time. It uses a direct port on the selected Docker destination. Reachability follows that destination’s bind address and firewall. Use an appropriate destination for disposable branch workloads and only enable previews for repositories whose branch authors you trust.

Each preview starts with an empty variable set. Its project defaults, source defaults, branch overrides, and environment credentials stay out of the build and runtime. The repository credential still authenticates the Git checkout. Branches already assigned to a normal environment and the repository’s default branch keep their existing behavior.

A newly queued revision renews the lifetime. Redelivery of an existing release keeps its expiry. DEEPLOi cleans up when the lifetime ends, after a signed GitHub branch deletion, or when you select **Expire preview**. It removes the preview’s labeled containers and their anonymous volumes, release images, workspaces, and port leases. If the destination is unavailable, the cleanup status stays visible for retry. The limit is five previews per source, including ones waiting for cleanup. Disabling creation leaves existing previews on their expiry schedule.

### Configure Docker readiness

Open the project’s **Environments** page and select **Readiness settings** on the Docker environment. Enter an HTTP path served by your application, such as `/ready`, and a timeout from 1 to 900 seconds. DEEPLOi uses the saved settings when it starts a candidate and checks that the application is ready.

### Promote a tested OCI image to another environment

Open an active OCI image release and choose **Promote to environment**. Pick a
Docker environment for the same source. Review the image digest, source smoke
check, target runtime, variables, and routes, then queue a candidate. If the
source recorded a smoke check, it must have passed.

DEEPLOi pulls the recorded digest and checks the target container’s resolved
platform image before starting it. Both environments must resolve the same
platform image, even when the registry digest lists multiple architectures.
The target uses its own variables and readiness checks. Once ready, follow the target's approval rules
and promote manually. Repository builds and Compose releases continue to use
their own release flow.

### Preview a Kubernetes pull request

On a GitHub source with a Kubernetes environment assigned to **Local k3s**,
open **Branch previews → Configure previews**. Choose that environment as the
placement template and set a branch prefix and lifetime. Add **Pull requests**
to the events delivered to the source's [signed GitHub webhook](#connect-github-push-events).

- Opening, reopening, or updating a matching same-repository PR queues a review
  of the exact head commit's root `deplj.yaml`. Forks and drafts are excluded.
- Choose **Review Kubernetes preview** and **Review commit**, then apply the
  rendered plan. DEEPLOi creates a disposable namespace after review. Preview
  manifests must pin their images and use internal ports and local-path
  storage. Project, source, and branch variables are excluded from previews.
- If a review fails, choose **Retry review** from the source’s **Branch previews**
  list. This queues another review of the same commit while the preview is active.
- If deployment of the current commit fails, choose **Retry deployment** to
  apply the same reviewed plan again. Project approval rules still apply. The
  retry uses the same preview namespace and expiry.
- Closing the PR, converting it to draft, or reaching the lifetime starts
  cleanup. Cleanup deletes the preview namespace and its local storage. You
  can also choose **Expire preview** or **Retry cleanup** from the source.

Use a separate Local k3s installation for previews when PR authors are
outside the group you trust to run workloads on that host.

### Publish Kubernetes preview checks to GitHub

Install a repository-scoped GitHub App with **Contents: read** and
**Checks: read and write**, connect it to the source, and set
`DEPLJ_GITHUB_PREVIEW_CHECKS=true` on the DEEPLOi service. Existing GitHub App
installations may need to approve the new permission in GitHub. Source checkout
continues to request a separate read-only token.

For each tracked preview commit, **DEEPLOi Kubernetes preview** reports review
preparation, approval or deployment wait, rollout, and the final result.
Check details link to DEEPLOi. Kubernetes preview services are internal by default. When an HTTPS preview is configured and ready, the check includes its URL. Retries update the same check.
Delivery is retried separately from the preview job. Review delivery errors in
the DEEPLOi worker logs. [GitHub Checks API](https://docs.github.com/en/rest/checks/runs)

### Share HTTPS preview links

For trusted same-repository preview authors, an installation owner can opt
selected sources into public HTTPS previews. The Local k3s cluster needs a
reachable Kubernetes ingress controller, a configured IngressClass, and
cert-manager with a working ClusterIssuer. Configure wildcard DNS for the chosen
preview subdomain to point to the ingress controller. Use a controller whose
pods run in a dedicated namespace and are subject to the cluster network policy.

Pass these settings to the DEEPLOi service in Compose or Portainer.

```dotenv
DEPLJ_PREVIEW_HTTPS_PROJECTS=<source-id-from-its-DEEPLOi-URL>
DEPLJ_PREVIEW_HTTPS_DOMAIN=preview.example.com
DEPLJ_PREVIEW_HTTPS_CLASS=traefik
DEPLJ_PREVIEW_HTTPS_CONTROLLER_NAMESPACE=ingress
DEPLJ_PREVIEW_HTTPS_ISSUER=preview-issuer
DEPLJ_PREVIEW_HTTPS_ENDPOINT=web:http
```

The project list accepts comma-separated source IDs and defaults to empty. The
endpoint selects a stateless component and its named internal HTTP port from
the source manifest. The generated plan shows the Ingress and policy allowing
that port from the controller namespace. The hostname uses the unique preview
namespace under the configured domain. DEEPLOi publishes the link in the source
and the GitHub check after the rollout and certificate are ready. Namespace
cleanup removes the route and certificate when the preview expires or closes.
Expire existing previews before changing HTTPS settings for that source.
See the [cert-manager ingress setup](https://cert-manager.io/docs/usage/ingress/).

## Kubernetes

Connect an existing cluster in **Kubernetes** or open the local k3s preview from the connection flow. The [self-hosting guide](self-hosting.md#connect-kubernetes) describes the kubeconfig requirements. Choose a dedicated non-system namespace for each environment.

- **Start from an image.** In **Applications → Deploy application → Image on Kubernetes**, select the cluster and a dedicated namespace that already exists. Enter a digest-pinned image and, optionally, a port for an internal Service. Select **Validate and render** to review the resources, then **Apply to cluster**. Use **Edit manifest** when you need more components or settings.
- **Start from a branch.** Add a Kubernetes repository source and place `deplj.yaml` at the root of its deployment branch. The import review gives the application name and namespace to use. Open **Review deployment → Prepare branch**, inspect the generated plan, and select **Apply to cluster**.
- **Start from a manifest.** Open **Kubernetes → Managed applications → Plan application**. Paste a `deplj.io/v1alpha1` Application and review the generated YAML. The schema supports stateless Deployment components, singleton StatefulSets with persistent storage, and one-shot migration Jobs.

After **Validate and render**, open **Environment variables → Edit variables** for a component. Add plain settings or reference an existing Kubernetes Secret by name and key in the application’s namespace. **Update plan** refreshes the generated YAML and secret prerequisites. **Apply to cluster** deploys the reviewed changes. Plain values appear in the generated YAML.

To share settings, open **Project variables** on the project page or **Variables → Source and branch variables** on a source, and select **Kubernetes**. Leave the branch blank for defaults or enter an exact branch name. These variables apply to service components in Kubernetes environments linked to that project or source. A Secret reference must exist in each destination namespace that uses it.

Use **Import .env** in either editor to preview up to 64 uppercase `NAME=value` assignments. Imports merge plain values and preserve existing Secret references in the edited scope. The component editor stages the changes for **Update plan**, while the scoped editor saves the batch together. Plain imports also let you override inherited values in a component.

The planner shows inherited names and their origin. Each component’s `environment` and `secrets` take precedence, followed by source branch, project branch, source defaults, and project defaults. Migration jobs take their settings from the manifest.

Manual plans use the environment’s configured branch. If a scope edit changes the generated resources, validate the plan again before applying. Git reviews snapshot the inherited values when they’re prepared. Prepare a new review to pick up later edits, or use **Edit as draft** to make a manual plan. Standalone applications use variables defined in their manifest.

DEEPLOi asks the cluster for a server-side dry run before applying with a dedicated field manager. Ownership conflicts prevent application. Review the app’s ServiceAccount, quotas, resource defaults, network policy, and Secret prerequisites in the plan. See [namespace isolation](kubernetes-isolation.md) and [component scaling](kubernetes-scaling.md).

The **Kubernetes** screen shows cluster health, namespace inventory, and rollout status. **Topology** follows relationships among Ingress, Services, workloads, pods, and storage. Open **Inspect logs** from replica placement for a pod’s bounded terminal stream. Workload health is available without Metrics Server. CPU and memory utilization and HPA targets depend on the metrics API.

## Use CheckGate feature flags

Configure a [CheckGate SDK](https://checkgate-sh.github.io/checkgate/sdks/nodejs)
in your application. For example, read `CHECKGATE_URL` and `CHECKGATE_SDK_KEY`
at runtime and pass them as the SDK's server URL and key.

- **Docker / Compose** — save both variables on the deployment environment.
  Keep the SDK key as a runtime value in DEEPLOi's encrypted variable storage.
- **Kubernetes** — set `CHECKGATE_URL` as a plain component variable and map
  `CHECKGATE_SDK_KEY` to an existing Secret in that environment's namespace.

Use each environment's own key and a URL reachable from the workload.
[DEEPLOi's CheckGate connection](integration-contracts.md#checkgate-feature-flags)
uses its separately saved key to test flag availability. Your app evaluates
flags through its SDK.

## Compare a pending release

In Docker approval or ready release details, open **Compare with active
release** to inspect the revision and changes to saved variable bindings.
The comparison lists variable names only. In Kubernetes approval cards,
open **Compare with last healthy revision** to inspect changed components,
including images, replicas, autoscaling bounds, and resource settings.
A rendered manifest change can include settings outside the component diff.

## Routes and observability

Managed routes use Nginx UI to point a host and path at a Docker-backed service. In **Routes → Add route**, choose a domain and TLS policy and select **Check route readiness** to see DNS addresses from the DEEPLOi host, Nginx UI connectivity, and active release status. Verify the issued certificate and HTTPS response after the route is applied. The integration needs a scoped service token and an allowed backend address. Route reconciliation waits for the managed ingress generation before switching traffic. VoidAuth-protected routes show **Blocked** and expose the guided manual steps in **Route details**. Kubernetes Service routing is configured separately from this promotion flow. See [integration contracts](integration-contracts.md).

### Reapply a healthy Kubernetes revision

From **Kubernetes → Managed applications**, open **Release history** on the application. DEEPLOi lists up to 20 revisions that passed readiness checks. Select **Review rollback** on an earlier revision and confirm to queue it through Kubernetes validation, apply, and readiness checks.

Reviewed rollback supports stateless deployments with the same environment and resource layout. Changes to the layout, persistent volumes, or migrations need a reviewed application plan and any separate data recovery before redeploying.

Open **Deployments → Logs** for an individual runtime, or **Observability** for request metadata, the combined runtime stream, and process, Docker, and SQLite metrics. Kubernetes pod logs are available directly from the assigned cluster and namespace. Use **Activity** for the audit trail and background jobs.

In **Activity → Audit log**, use **Older** and **Newer** to browse the audit history. Search and outcome filters apply to the current page and stay selected as you move between pages.

## Check the live endpoint after deployment

As the installation owner, open the source's **Environments** tab and choose
**Smoke check**. Set an HTTP or HTTPS URL reachable from DEEPLOi. Use the final
URL because redirects are recorded as failures. A 2xx response passes, and a
network failure, timeout, or other status is reported in the result. Leave the
URL blank to disable future checks.

DEEPLOi runs the check in the background after Docker promotion or rollback,
or after Kubernetes reports the rollout ready. A failed check is visible in
Docker release details or Kubernetes managed applications and leaves the
completed deployment in place.

## Give teammates access to a project

Open **Projects → your project → Project access** as the installation owner.
Enter a DEEPLOi username and choose the role for this project.

| Role | Access |
| --- | --- |
| Viewer | See the assigned project, repositories and images, environments, and recent release status. |
| Operator | Use Viewer access and promote a healthy ready release within the project. |

For a new username, copy the one-time link and share it privately. It expires
after 24 hours. The recipient chooses a password and then signs in with the
invited username. Granting access to an existing teammate adds the project to
their existing account. A teammate can hold a different role in each project.

The installation owner manages pending invitations, role changes, and removal
from the same panel. Changes take effect on the next request, including in an
existing session. Work already queued continues. The owner manages variables,
credentials, backups, runtime settings, and deployment configuration.

### Project administrators

The installation owner can assign the **Project admin** role. Project admins can
invite, change, and remove Viewers and Operators in their own project. The
installation owner manages administrator roles and administrator invitations.
Project admins can also review Docker/Compose releases and Kubernetes plans and deploy them once the
applicable rule is satisfied.

### Freeze an environment

In **Environments**, select **Deployment freeze**, enter a reason, and optionally
set a duration of 1–720 hours. Leave the duration empty to require the
installation owner to lift the freeze. Queued Docker and Compose promotions,
rollbacks, and Kubernetes applies wait until the freeze ends. Builds, Docker
candidate readiness, Kubernetes review preparation, and review votes can
continue. Work already running keeps its lease. The worker rechecks deployment
approvals when it claims released work, so an expired approval still needs review.

### Require deployment approvals

As the installation owner, go to **Projects → your project → Environments** and
select **Approval rule** on an environment. Choose zero to three
required reviewers. Zero keeps the existing environment promotion settings.
With a rule enabled, a verified release waits for approval even when the
environment would normally promote automatically.

Project admins and the installation owner can approve a ready release under
**Recent releases** on the project page. Each eligible reviewer counts once.
A DEEPLOi user who created the release cannot count toward its approval rule.
For webhook releases, the GitHub sender is kept as provenance and reviews are
recorded using DEEPLOi accounts. After the threshold is met, an Operator, Project
admin, or installation owner can promote the release.

Changing the rule, moving the source to another project, or changing the Docker
destination invalidates pending approvals. Removing or downgrading an admin
removes their approvals from the project. The worker checks the rule again
before beginning promotion. A promotion that has already started can finish.

Branch previews still expire and deploy automatically. The installation owner
can roll back to a previously active retained release as an emergency recovery
action.

For Kubernetes, open **Review deployment** from the environment, render the
manifest or Git plan, then select **Request deployment approval**. The project
page lists pending plans under **Kubernetes deployment approvals**. Reviewers
see the cluster, namespace, commit, image references, scaling, and rendered
plan fingerprint. Another eligible user must approve a plan submitted by the
installation owner. Once the rule is met, an Operator, Project admin, or
installation owner can choose **Apply approved plan**.

A protected Kubernetes environment uses a dedicated namespace for deployments
through DEEPLOi. A changed rendered plan, Git source, rule, or deployment target
can require a new request. The worker rechecks approvals before contacting
the cluster. If it blocks an apply, submit the current plan again. Reviewed
Kubernetes rollback remains an owner recovery action for retained revisions.

### Escalate or expire a review

Under **Environments → Approval rule**, set **Escalate after (hours)** to
send an overdue alert through the installation’s webhook while reviewers
are still needed. Set **Expire after (hours)** to close the review window.
Both settings default to zero, which disables that deadline. When both are
enabled, escalation comes before expiry.

The Docker/Compose window starts when the release is ready or when its rule
last changed, whichever is later. The Kubernetes window starts when the
review request is submitted. Expiry applies even when the approval count
has been met but the deployment has yet to start. An already started apply
or promotion can finish.

The installation owner can choose **Request fresh approval** on an expired,
ready Docker/Compose release, or open the Kubernetes planner to resubmit
an expired plan. A fresh request starts a new window with zero approvals.

### Reject a deployment and review decision history

Project admins and the installation owner can choose **Reject release** or
**Reject plan** and enter a reason. The person who submitted the deployment
needs another reviewer to make that decision. Rejection closes the current
review even if enough approvals were recorded or the deployment was already
queued. Once deployment has started, its review is closed.

For a rejected Docker/Compose release, the installation owner can choose
**Request fresh approval** on the project page. For Kubernetes, open the
planner and submit the plan again. The new review starts with zero approvals.

Open **Approval history** on the project page to see who approved or rejected
each request, when they acted, and their rejection reason. Project members can
read the history, including decisions from earlier reviews. Use **Load older
activity** to page back.
