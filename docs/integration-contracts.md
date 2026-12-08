# Integration contracts

DEEPLOi treats every external system as an observed capability set, not as a version string that automatically grants permission.

| Integration | Authentication | Required capability | Failure behavior | Cleanup ownership |
|---|---|---|---|---|
| Docker Engine | Mounted local socket | create/inspect/stop/remove containers, images, networks | Release/job fails; the previous active deployment remains unchanged | Labels and recorded runtime IDs |
| Docker Compose | Local CLI plugin | `config`, project-scoped `up`, `down`, logs | Validation failure occurs before resources; partial starts retain the job timeline | Unique release project name |
| GitHub | App installation token preferred; fine-grained PAT fallback | contents read; webhook administration optional; status write optional | Token expiry blocks source work without invalidating retained deployments | Installation/repository IDs and webhook ID |
| Nginx UI | `api:write` service token | Ingress, DNS, certificate selection, validation, reload | Apply must validate and revert; public route remains on its old target | `deplj` owner marker, external ID, content hash |
| VoidAuth | Supported scoped service credential only | ProxyAuth list/create/delete and groups | Route cannot become protected; explicit manual action is blocking | ProxyAuth rule ID and normalized domain/path |
| CheckGate | Environment SDK key | Read an environment's flag snapshot | The integration shows the failed check. Deployments continue independently. | DEEPLOi connection and encrypted key |

## CheckGate feature flags

Use [CheckGate](https://github.com/checkgate-sh/checkgate) to control feature
rollout independently of application deployment. In **Integrations → CheckGate**,
connect an existing instance. Give the connection a name such as **Production
flags**, set the CheckGate URL reachable from DEEPLOi, and paste an SDK key for
that CheckGate environment. Use the final URL and HTTPS when traffic crosses
networks you do not control.

Select **Test** to read the environment's SDK snapshot. The card reports the
flag count and check time. DEEPLOi stores the key encrypted and keeps only the
count and result from the last check. Targeting rules and flag values stay out
of the DEEPLOi API and audit. Use **Open CheckGate** to manage flags in CheckGate.
Use **Add CheckGate environment** for a separate key and connection, such as a
staging environment. Changing the server URL requires entering a key for that
server. Removing a connection deletes its DEEPLOi credential.

### Link a deployment environment

As the DEEPLOi owner, test the connection in **Integrations → CheckGate**. A
linkable connection shows the environment ID returned by CheckGate. Test
connections saved before this feature again to verify their IDs. Use a URL
reachable from DEEPLOi and from reviewers’ browsers.

Open the source's **Environments** tab, choose **CheckGate** on the
environment, and select the tested connection. Repeat for each Docker or
Kubernetes environment. The link appears on the environment, Docker release
reviews, and Kubernetes approval cards. The dashboard opens with your last
selected CheckGate project and environment. Confirm it matches the connection
before changing flags. Project members can follow links for their own projects.

Expand **CheckGate flag status** in a Docker release review or Kubernetes
plan or approval to load the linked environment's current flag keys and enabled
states. **Refresh flags** requests a fresh snapshot. These are the environment's
global switches. Rollout and targeting still control what each user sees.
DEEPLOi verifies the environment ID on every read and sends only flag keys and
enabled states to project members. If CheckGate is unavailable, the panel
shows the error and the review can continue.

When a reviewer opens the flags in the approval dialog, DEEPLOi can include
that observation with their approval. In **Approval history**, expand
**CheckGate flags at approval** to see those states and compare them with
the current linked environment. Approving without opening the flags still
works. The recorded time is when the reviewer loaded the flags.

After rotating an SDK key, test the connection again. DEEPLOi verifies that the
new key belongs to the original CheckGate environment. To switch environments,
create a separate connection and select it. Choose **No connection** to
unlink before changing the server URL or deleting the connection.

The integration uses the [CheckGate SDK snapshot contract](https://checkgate-sh.github.io/checkgate/api-reference).
For an application to evaluate flags, configure a CheckGate SDK in the application
and [set its runtime variables or Kubernetes Secret reference](deploying-applications.md#use-checkgate-feature-flags).

## Nginx UI protected-route priority

1. Supported policy or plugin attaching the configured authentication snippet.
2. Version-pinned DEEPLOi plugin/template.
3. Strict DEEPLOi-owned managed-site template with content hash and prior revision.

Arbitrary Nginx directives are never accepted from project forms. Administrator snippet paths require an allow-list. A failed config test, reload, or public verification leaves the old managed route in service and records recovery-required state.

The disposable contract gate targets Nginx UI `v3.0.3`. It configures the documented `sites-enabled` include, uses a short-lived `api:write` service token, and verifies the full DEEPLOi-owned ingress lifecycle with `force=false`. Deleting the last route for a domain removes the owned ingress before DEEPLOi clears its external-resource record; deleting one path from a multi-path domain reconciles the remaining desired paths first.

## VoidAuth manual fallback

The reviewed target is VoidAuth `v1.19.2`; older releases are outside the supported security baseline. Until VoidAuth exposes a scoped machine credential for the required ProxyAuth lifecycle, DEEPLOi never treats an interactive administrator session as automation authority.

The fallback returns and persists a structured manual-action contract with the normalized domain/path, bounded group list, three operator steps, and an explicit blocking reason. Preview and reconciliation return conflict before active-deployment lookup, release readiness stays blocked, and merely saving or revisiting the route never clears `manual_action_required`. The operator can remove the desired route through the normal authenticated deletion path if the protected route should not proceed.
