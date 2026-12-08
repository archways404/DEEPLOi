# Self-host DEEPLOi Connect

Connect runs on a Docker host and can use the local engine, a configured remote Docker context, or an existing Kubernetes cluster. This guide assumes Docker Engine, the Compose plugin, OpenSSL for generating setup credentials, and a TLS reverse proxy for the control plane.

## Runtime requirements

| Runtime | What Connect uses |
| --- | --- |
| Local Docker | The image ships the Docker CLI and Compose plugin. The supplied stacks mount `/var/run/docker.sock` so DEEPLOi can reach the host’s running Docker daemon. An isolated container started without that mount can run the console, but its local Docker destination will show as unavailable. |
| Kubernetes | The image ships `kubectl`. Bring a running cluster and connect it with a kubeconfig whose HTTPS endpoint is reachable from the DEEPLOi container. For a guided k3s installation on a dedicated Linux host, see the [DEEPLOi Full preview](deplj-full.md). |

## Choose an image

To try DEEPLOi with its own Docker engine and k3s cluster, use the [bundled runtime preview](bundled-runtimes.md).

The [release workflow](../.github/workflows/release.yml) publishes Linux AMD64 and ARM64 images to `ghcr.io/archways404/deplj` and mirrors stable releases to `ghcr.io/archways404/deeploi`. Set `DEPLJ_IMAGE` to the channel, version, or digest you want to run.

| Reference | Use |
| --- | --- |
| `ghcr.io/archways404/deeploi:latest` | Follow stable releases. Use `ghcr.io/archways404/deplj:latest` if the renamed package is still being set up. Both publish the same stable image digest. |
| `ghcr.io/archways404/deeploi:<version>` | Pin a mirrored stable release. Older releases, preview builds, and release candidates are available through the original package. |
| `ghcr.io/archways404/deplj:dev` | Follow manually published preview builds from `dev`. Use a separate stack and data volumes to try them. [Publish a preview](release-checklist.md). |
| `ghcr.io/archways404/deplj:<version>` | Install a specific published build, such as `1.0.0`, `1.1.0-rc.1`, or `1.0.0-dev.42`. |
| `ghcr.io/archways404/deplj@sha256:<digest>` | Pin a specific build. Copy the reference from the GitHub Actions run summary. |

Find the current stable version in [GitHub Releases](https://github.com/archways404/DEEPLOi/releases/latest). Find numbered development tags under [GHCR package versions](https://github.com/archways404/DEEPLOi/pkgs/container/deplj/versions) or in the image workflow summary.

For private packages, authenticate to `ghcr.io` with a GitHub account that has package access and a classic personal access token with `read:packages`. Configure it as a registry credential in Portainer or use `docker login ghcr.io` on the CLI. Public GHCR packages support anonymous pulls. [GitHub Container registry](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry)

## Install with Docker Compose

1. Use the repository’s [Compose stack](../compose.yaml). Set the image and installation settings in the shell or your Compose `.env` file.

   ```sh
   export DEPLJ_IMAGE=ghcr.io/archways404/deeploi:latest
   export DEPLJ_PUBLIC_URL=https://deploy.example.com
   export DEPLJ_HOST_ADDRESS=192.168.1.10
   ```

   Replace the example URL and address with your own values. For upgrades from an older stack file, move any hardcoded settings into these variables and keep the same Compose project name, volumes, and credentials.
2. Generate the master key and first-run token from the directory containing `compose.yaml`. This command leaves existing files intact.

   ```sh
   (
     umask 077
     set -eC
     [ -e deplj_master_key ] || openssl rand -base64 32 > deplj_master_key
     [ -e deplj_setup_token ] || openssl rand -hex 32 > deplj_setup_token
   )
   ```

3. Pull and start the published image.

   ```sh
   docker compose up -d --pull always
   ```

   To install the current checkout, build and start a local image.

   ```sh
   docker build -t deplj:connect-local .
   DEPLJ_IMAGE=deplj:connect-local docker compose up -d --pull never
   ```

4. Route your HTTPS URL to the published port and restrict direct access. If your proxy runs directly on the same host, set `DEPLJ_PUBLISH_ADDRESS=127.0.0.1`.
5. Open the configured URL, enter the setup token, and create the owner account. Confirm the console URL and deployment host address on the next step. In **Settings**, review **Readiness and recovery** before promoting a release.

The Docker socket grants root-equivalent authority over its host. Run the control plane inside your administrative trust boundary and restrict the managed workload ports to the ingress hosts that need them. When an advertised address differs from the Docker bind address, set `DEPLJ_DOCKER_BIND_ADDRESS` explicitly and firewall the managed range.

## Install with Portainer

1. On a Docker Standalone endpoint, open **Stacks → Add stack → Web editor** and paste the [Portainer stack](../deploy/portainer/compose.yaml). To add DEEPLOi to an existing stack, copy the `deplj` service under its existing `services` key and add the two named volumes under its existing `volumes` key. A reverse proxy on the same Docker network can use `http://deplj:8080`, which lets you omit the service’s `ports` section.
2. Under **Environment variables**, enter the values from the [Portainer template](../deploy/portainer/.env.example). Generate a key with `openssl rand -base64 32` and a separate setup token with `openssl rand -hex 32`.
3. Select your GHCR registry credential if the package is private. Deploy the stack and open your configured URL to create the owner. When updating a stack that uses `:latest`, `:main`, or `:dev`, enable the option to pull the image again before redeploying. [Portainer stack documentation](https://docs.portainer.io/user/docker/stacks/add)

| Variable | Value |
| --- | --- |
| `DEPLJ_IMAGE` | Required. Choose a published tag, digest, or image loaded onto the target engine. |
| `DEPLJ_PUBLIC_URL` | Required. URL used by browsers and webhooks, such as `https://deploy.example.com`. |
| `DEPLJ_HOST_ADDRESS` | Required. Docker host IPv4 reachable by DEEPLOi and by the workload ingress proxy. |
| `DEPLJ_DOCKER_BIND_ADDRESS` | Defaults to `DEPLJ_HOST_ADDRESS`. Set it when Docker must bind workload ports to a different address. |
| `DEPLJ_PORT_RANGE` | Defaults to `22000-22999`. Range allocated to workloads managed by DEEPLOi. |
| `DEPLJ_PUBLISH_ADDRESS` | Defaults to `0.0.0.0`. Host interface that exposes the DEEPLOi console. |
| `DEPLJ_PUBLISH_PORT` | Defaults to `8080`. Host port for the DEEPLOi console. |
| `DEPLJ_MASTER_KEY` | Required by the Portainer stack. Base64 for exactly 32 bytes. Keep the same key across upgrades and back it up separately. |
| `DEPLJ_SETUP_TOKEN` | Required by the Portainer stack. A random value of 24–256 characters. It can only claim an unconfigured installation. Keep a valid token configured for subsequent starts. |
| `RUST_LOG` | Defaults to `deplj=info,tower_http=info`. |

The file-backed Compose stack reads credentials from `deplj_master_key` and `deplj_setup_token`. Portainer passes the corresponding variables to the container, where Docker administrators can inspect them.

## Add local k3s to a one-service Portainer stack

Set `DEPLJ_LOCAL_K3S=true` under **Environment variables** in the supplied
Portainer stack. If you use your own Compose file, add the setting under
`services.deplj.environment`. Keep the Docker socket mount and named
`/var/lib/deplj` volume. This mode requires Docker Standalone on Linux with
Docker Engine 28 or newer and support for privileged containers.

DEEPLOi pulls the pinned k3s image, launches a managed sibling container, and
adds **Local k3s** to **Kubernetes** when its node is Ready. The k3s API uses a
dedicated Docker network with no published port. Docker deployments keep
using the host engine. The native Full installer and the separate bundled
runtime stack have their own setup flows.

Keep the Portainer stack name and its DEEPLOi data volume name when
redeploying. They identify the local cluster's Docker network and data
volumes. Open **Kubernetes → Local k3s** for readiness and the last observed
version. Use **Retry startup** after fixing a Docker or image problem. **Stop**
takes the cluster and its workloads offline. **Remove container** also removes
the sibling container and keeps the datastore and node identity volumes.
Both actions require a typed confirmation and persist across DEEPLOi restarts.
**Start local k3s** resumes or recreates the cluster using the retained volumes.

If you plan to remove the Portainer stack, stop or remove the container from
DEEPLOi first. Removing the stack by itself leaves the sibling container and
volumes in Docker. Follow the [encrypted off-host Local k3s recovery guide](local-k3s-recovery.md) to back up both volumes separately from the DEEPLOi database.

[![Reviewed Local k3s removal dialog confirming that the data volumes are retained](screenshots/local-k3s-review.png)](screenshots/local-k3s-review.png)

## Connect a remote Docker engine

Provision an SSH or mutual-TLS Docker context for the operating-system account running DEEPLOi. For an SSH destination:

```sh
docker context create deplj-edge --docker host=ssh://deplj@edge.example
docker --context deplj-edge version
```

Make the context and its authentication material available inside the control plane container. In **Destinations**, connect and test the context using its name, IPv4 advertised address, and Docker workload bind address. Environment placement is recorded with each release so a placement edit affects future releases. See [runtime placement](runtime-placement.md).

The supplied stacks persist Docker CLI configuration under `/root/.docker`. Protect that volume and any separately mounted SSH or TLS material as credentials. Keep Docker remote API access behind SSH or mutual TLS.

## Connect Kubernetes

Open **Kubernetes → Connect cluster** and supply an HTTPS kubeconfig with an embedded token or client certificate and key. Give the credential only the permissions needed to inspect or deploy to its assigned namespaces. See [connection requirements](kubernetes-connections.md) and [namespace isolation](kubernetes-isolation.md).

## Upgrading from DEPLj

DEEPLOi is the new name for DEPLj. Existing installations can update in place.
Keep the same Compose or Portainer stack name, persistent volumes, and master key.
You can keep pulling `ghcr.io/archways404/deplj:latest` or switch `DEPLJ_IMAGE` to `ghcr.io/archways404/deeploi:latest`. Keep your existing `DEPLJ_*` environment variables.
The native service names, Kubernetes manifest file (`deplj.yaml`), resource ownership labels,
and GitHub preview check name (`DEPLj Kubernetes preview`) retain their original identifiers.

## Check for DEEPLOi updates

**Settings → DEEPLOi updates** shows the installed version, the latest stable GitHub release, and its release notes. The console checks periodically and lists newer releases under **Issues → Updates**. Set `DEPLJ_CHECK_UPDATES=false` to turn checks off.

To use **Review update → Update DEEPLOi**, enable a stack webhook for the DEEPLOi stack in Portainer Business Edition. Set `DEPLJ_PORTAINER_UPDATE_WEBHOOK` to its HTTPS URL and keep it private. The stack must use the `DEPLJ_IMAGE` variable shown in the supplied Compose files. The button requests a redeploy with the reviewed version’s exact image tag. Save your control-plane backup and master key before requesting the update, then confirm the installed version when the console comes back.

For a stack without a webhook, use the displayed image tag to redeploy through your existing Compose or Portainer workflow. A separate webhook can [update the public demo from the private console](public-demo.md#redeploy-from-the-private-deplj-console).

## Notifications

Configure an optional HTTPS receiver for deployment and scheduled off-host backup events. Open **Settings → Deployment and backup notifications** to send a test and check delivery history. [Notification setup and events](notifications.md)

## Read release notes

Open **Changelog** in the console header to browse published DEEPLOi releases.
Select **Release notes** to read an entry in the app, or open the [public
changelog](https://changelog.k14net.org/changelog/cmx8y47lk000anv9te5z7h1bv).
Self-hosted instances check for new entries while the console is open. The header
button shows an unread dot until you open the changelog. Your browser remembers
the last entry you saw for your account. Full notes load when you expand an entry.

## Backup, upgrade, and restore

For a scheduled, encrypted export of the database, matching key, and stack configuration, follow the [control-plane recovery guide](control-plane-recovery.md).

Keep a consistent SQLite backup, the matching master key, and the stack configuration. In **Settings → Readiness and recovery**, download a consistent SQLite snapshot. Store it as sensitive data and keep the key separately. You can also copy the complete data volume while DEEPLOi is stopped.

If you use remote Docker, separately back up the secret-bearing Docker configuration and any transport credentials. Back up application data and workload volumes through their own storage and database procedures.

Before upgrading, save the current image reference and take a backup. Restore into a clean volume by stopping DEEPLOi, restoring the database and matching key, providing the stack and transport configuration, and starting the same or a migration-compatible newer build. Check that the owner can sign in, destinations reconnect, and encrypted settings can be used before promoting a release.

For bundled installs, see the [fresh-host project recovery runbook](off-host-recovery.md). For version 2.0.0, see the [migration and release guide](v2-release.md).

| Endpoint | Checks |
| --- | --- |
| `GET /health/live` | The process responds |
| `GET /health/ready` | The migrated database and worker are available |
| Authenticated `GET /api/diagnostics` | Runtime dependencies, port range, and production trust controls |

The production readiness report requires HTTPS and owner confirmations for proxy access, firewalling, Docker authority, and credential storage. See the [security policy](../SECURITY.md).
