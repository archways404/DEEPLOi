# DEPLj

DEPLj is a self-hosted deployment control plane for one Linux Docker host. It turns a GitHub repository into immutable releases, keeps development and production policies distinct, stages production candidates before promotion, and models Nginx UI and VoidAuth as external authorities whose state must be verified.

Version 0.0.1 is the first release candidate. It contains the control-plane model and operator workflow plus a real Docker/Compose release pipeline. External routing and authentication mutations remain capability-gated until the target Nginx UI and VoidAuth versions pass their contract checks. The UI never treats an unsupported or manual action as successful.

## What is implemented

- Out-of-band first-run installation claim, owner setup, Argon2id password hashing, secure session cookies, CSRF checks, and an append-only mutation audit.
- XChaCha20-Poly1305 encryption for secret values with a key stored outside SQLite.
- Projects, immutable source configuration versions, Dockerfile/Compose/Command strategies, environments, releases, deployments, routes, ports, external resources, health checks, and webhooks in SQLite.
- A leased, retrying durable job worker with attempts, cancellation requests, idempotency keys, events, and restart recovery.
- Exact-SHA Git checkout with private-repository credentials passed through process environment rather than repository URLs or logs.
- Dockerfile and generated Command builds using immutable release tags, plus normalized Compose validation and project-scoped builds.
- BuildKit-only build secrets and short-lived mode-0600 runtime env files; release records snapshot secret identities and usage without copying values.
- Candidate Docker/Compose workloads, managed port leases, release-specific runtime names, container and HTTP readiness checks, restart reconciliation, partial-resource cleanup, retained runtime stop/start, and health-gated rollback.
- Retention-window pruning of expired runtime resources and images after a successful promotion, while keeping the configured number of rollback candidates.
- A Compose host-isolation policy that rejects privileged mode, host namespaces/binds, Docker API sockets, devices, direct published ports, external resources, unsafe volume/network drivers, unselected builds, and mutable image tags. Runtime services receive CPU, memory, PID, capability, and no-new-privileges limits.
- Strict release state transitions, candidates, explicit promotion, retained-deployment rollback, and persistent-data warnings.
- GitHub webhook HMAC validation, delivery deduplication, repository/environment matching, and queued-release superseding.
- GitHub, Nginx UI, and VoidAuth connection/capability probes. VoidAuth falls back to explicit manual action when no safe service credential exists.
- React operations console with dark-first theming, responsive navigation, keyboard-visible focus, error/empty/loading/work states, release timelines, and server-sent updates.
- One multi-stage production image, a Portainer stack, health endpoints, CI, and backup/restore documentation.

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

## Portainer installation

1. Generate a 32-byte master key and base64-encode it. Store it in a Portainer environment variable named `DEPLJ_MASTER_KEY` or use the file-secret form in the root `compose.yaml`.
2. Generate a separate random first-run token of at least 24 characters. Set `DEPLJ_SETUP_TOKEN` in Portainer, then enter the same value once when claiming the installation. It is not persisted in the browser or database.
3. Edit `DEPLJ_PUBLIC_URL` and `DEPLJ_HOST_ADDRESS` in `deploy/portainer/compose.yaml`. The host address must be reachable from the Nginx UI machine; it normally must not be `127.0.0.1`.
4. Pin `image` to a released version. Do not use `latest` for production.
5. Deploy the stack and put port 8080 behind the existing TLS proxy.
6. Complete owner setup, then open Settings and resolve every required readiness item.

Environment-variable secret fallbacks are convenient in Portainer but are less isolated than mounted Docker secrets. Prefer the root Compose file's `deplj_master_key` and `deplj_setup_token` secret mounts where possible. The setup token is ignored after the owner exists; rotate it after a successful claim, then retain the rotated value securely because DEPLj validates the configuration on every startup.

## Backup and restore

A usable control-plane backup contains all three items from the same installation:

1. `/var/lib/deplj/deplj.db` using SQLite's online backup mechanism or after stopping DEPLj;
2. `/run/secrets/deplj_master_key` or the exact `DEPLJ_MASTER_KEY` value;
3. the stack configuration and environment values.

The database may be copied consistently while stopped:

```sh
docker compose stop deplj
docker run --rm -v deplj_data:/source -v "$PWD/backup:/backup" alpine cp /source/deplj.db /backup/deplj.db
docker compose start deplj
```

Store the master key separately from the database backup. A database without its matching key cannot decrypt integration credentials or project secrets. Application volumes are not part of a DEPLj backup.

To restore, stop DEPLj, restore the database into the data volume, restore the identical master key, then start the same or a migration-compatible newer image. Confirm `/health/ready` and the Settings readiness report before promoting any release.

## Health endpoints

- `GET /health/live` checks that the process and event loop respond.
- `GET /health/ready` checks that the migrated database is reachable and the worker is running.
- Authenticated `GET /api/diagnostics` reports Docker, Compose, Git, port-pool, and integration readiness without making optional integrations part of process liveness.

## Honest current limitations

- Docker must be available on a Linux deployment host. The development machine used for the initial implementation did not have a running Docker daemon, so the implemented checkout/build/stage/readiness/cleanup lifecycle has compile-time and unit coverage but its disposable-engine acceptance matrix is not claimed as passing.
- Compose applications must use DEPLj-managed secret bindings and routed ports. Non-built service images must be pinned by SHA-256 digest; host binds, external volumes/networks, custom driver options, replicas, and elevated runtime features are rejected instead of silently expanding Docker-socket authority.
- Environments with managed routes intentionally block promotion and rollback until the target Nginx UI mutation contract is implemented and verified. Environments without a managed route can exercise the local runtime lifecycle.
- Nginx UI APIs vary by version. DEPLj probes capabilities before enabling mutation paths and does not edit unowned sites.
- VoidAuth's current interactive-admin routes are not treated as a service-token contract. When safe machine authentication is unavailable, the route remains `manual_action_required` until the operator completes and verifies the guided action.
- Infrastructure rollback switches traffic and runtime state only. It cannot reverse database migrations or shared persistent data.
- k3s is an explicit post-v1 experiment and is not included in this image.

Before publishing a tag, complete [the release checklist](docs/release-checklist.md). The checklist deliberately blocks a production claim until the disposable Linux Docker acceptance matrix and the target integration contracts have been exercised.

## License

Community code is licensed under GNU AGPLv3. Commercial use remains permitted by the AGPL. Any future separate commercial license must be offered outside the community license and depends on maintaining the necessary copyrights.
