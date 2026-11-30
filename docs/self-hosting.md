# Self-host DEPLj Connect

Connect runs on a Docker host and can use the local engine, a configured remote Docker context, or an existing Kubernetes cluster. This guide assumes Docker Engine, the Compose plugin, OpenSSL for generating setup credentials, and a TLS reverse proxy for the control plane.

## Install with Docker Compose

1. Use the repository’s [Compose stack](../compose.yaml). Set `DEPLJ_PUBLIC_URL` to your HTTPS URL and `DEPLJ_HOST_ADDRESS` to the address reachable by DEPLj and your ingress proxy. Configure the managed workload port range with `DEPLJ_PORT_RANGE`.
2. Generate the master key and first-run token from the directory containing `compose.yaml`. This command leaves existing files intact.

   ```sh
   (
     umask 077
     set -eC
     [ -e deplj_master_key ] || openssl rand -base64 32 > deplj_master_key
     [ -e deplj_setup_token ] || openssl rand -hex 32 > deplj_setup_token
   )
   ```

3. To install the current checkout, build and start a local image.

   ```sh
   docker build -t deplj:connect-local .
   DEPLJ_IMAGE=deplj:connect-local docker compose up -d --pull never
   ```

   For a published build, set `DEPLJ_IMAGE` to the exact release image tag or digest and run `docker compose up -d`. The version in the stack is the release target. Check [release status](release-checklist.md) before depending on registry availability.

4. Route your HTTPS URL to port 8080 and restrict direct access to that port. If your proxy runs on the same host, the stack can bind it to `127.0.0.1:8080:8080`.
5. Open the configured URL, enter the setup token, and create the owner account. In **Settings**, review **Readiness and recovery** before promoting a release.

The Docker socket grants root-equivalent authority over its host. Run the control plane inside your administrative trust boundary and restrict the managed workload ports to the ingress hosts that need them. When an advertised address differs from the Docker bind address, set `DEPLJ_DOCKER_BIND_ADDRESS` explicitly and firewall the managed range.

## Install with Portainer

Use the [Portainer stack](../deploy/portainer/compose.yaml). Set the same public URL and host address and select an exact image tag or digest. If the registry requires sign-in, configure it in Portainer. For a locally built image, load it onto the target engine first.

Set `DEPLJ_MASTER_KEY` to a base64-encoded 32-byte key and `DEPLJ_SETUP_TOKEN` to a separate random value of at least 24 characters. The root Compose stack supports mounting both as files. The setup token can only claim an unconfigured installation. Keep a valid configured token available for subsequent starts.

## Connect a remote Docker engine

Provision an SSH or mutual-TLS Docker context for the operating-system account running DEPLj. For an SSH destination:

```sh
docker context create deplj-edge --docker host=ssh://deplj@edge.example
docker --context deplj-edge version
```

Make the context and its authentication material available inside the control plane container. In **Destinations**, connect and test the context using its name, IPv4 advertised address, and Docker workload bind address. Environment placement is recorded with each release so a placement edit affects future releases. See [runtime placement](runtime-placement.md).

The supplied stacks persist Docker CLI configuration under `/root/.docker`. Protect that volume and any separately mounted SSH or TLS material as credentials. Keep Docker remote API access behind SSH or mutual TLS.

## Connect Kubernetes

Open **Kubernetes → Connect cluster** and supply an HTTPS kubeconfig with an embedded token or client certificate and key. Give the credential only the permissions needed to inspect or deploy to its assigned namespaces. See [connection requirements](kubernetes-connections.md) and [namespace isolation](kubernetes-isolation.md).

## Backup, upgrade, and restore

Keep a consistent SQLite backup, the matching master key, and the stack configuration. In **Settings → Readiness and recovery**, download a consistent SQLite snapshot. Store it as sensitive data and keep the key separately. You can also copy the complete data volume while DEPLj is stopped.

If you use remote Docker, separately back up the secret-bearing Docker configuration and any transport credentials. Back up application data and workload volumes through their own storage and database procedures.

Before upgrading, save the current image reference and take a backup. Restore into a clean volume by stopping DEPLj, restoring the database and matching key, providing the stack and transport configuration, and starting the same or a migration-compatible newer build. Check that the owner can sign in, destinations reconnect, and encrypted settings can be used before promoting a release.

| Endpoint | Checks |
| --- | --- |
| `GET /health/live` | The process responds |
| `GET /health/ready` | The migrated database and worker are available |
| Authenticated `GET /api/diagnostics` | Runtime dependencies, port range, and production trust controls |

The production readiness report requires HTTPS and owner confirmations for proxy access, firewalling, Docker authority, and credential storage. See the [security policy](../SECURITY.md).
