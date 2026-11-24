# Integration contracts

DEPLj treats every external system as an observed capability set, not as a version string that automatically grants permission.

| Integration | Authentication | Required capability | Failure behavior | Cleanup ownership |
|---|---|---|---|---|
| Docker Engine | Mounted local socket | create/inspect/stop/remove containers, images, networks | Release/job fails; the previous active deployment remains unchanged | Labels and recorded runtime IDs |
| Docker Compose | Local CLI plugin | `config`, project-scoped `up`, `down`, logs | Validation failure occurs before resources; partial starts retain the job timeline | Unique release project name |
| GitHub | App installation token preferred; fine-grained PAT fallback | contents read; webhook administration optional; status write optional | Token expiry blocks source work without invalidating retained deployments | Installation/repository IDs and webhook ID |
| Nginx UI | `api:write` service token | Ingress, DNS, certificate selection, validation, reload | Apply must validate and revert; public route remains on its old target | `deplj` owner marker, external ID, content hash |
| VoidAuth | Supported scoped service credential only | ProxyAuth list/create/delete and groups | Route cannot become protected; explicit manual action is blocking | ProxyAuth rule ID and normalized domain/path |

## Nginx UI protected-route priority

1. Supported policy or plugin attaching the configured authentication snippet.
2. Version-pinned DEPLj plugin/template.
3. Strict DEPLj-owned managed-site template with content hash and prior revision.

Arbitrary Nginx directives are never accepted from project forms. Administrator snippet paths require an allow-list. A failed config test, reload, or public verification leaves the old managed route in service and records recovery-required state.

The disposable contract gate targets Nginx UI `v3.0.3`. It configures the documented `sites-enabled` include, uses a short-lived `api:write` service token, and verifies the full DEPLj-owned ingress lifecycle with `force=false`. Deleting the last route for a domain removes the owned ingress before DEPLj clears its external-resource record; deleting one path from a multi-path domain reconciles the remaining desired paths first.

## VoidAuth manual fallback

The fallback presents the normalized domain/path, selected groups, optional MFA/session policy, and the configured Nginx include. Completion requires a challenge check. Merely saving the route does not clear `manual_action_required`.
