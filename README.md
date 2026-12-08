<div align="center">
  <img src="frontend/public/deeploi-logo.png" width="160" alt="DEEPLOi logo">
  <h1>DEEPLOi</h1>
  <p><strong>A deployment engine for simpler self-hosting.</strong></p>
  <p>Deploy from Git or container images to your own Docker hosts and Kubernetes clusters. Manage environments, check release health, and roll back from one place.</p>
  <p><a href="https://github.com/archways404/DEEPLOi/releases/latest"><img src="https://img.shields.io/github/v/release/archways404/DEEPLOi?label=latest%20stable&amp;color=2563EB" alt="Latest stable release"></a></p>
  <p>
    <a href="#quick-start"><img src="https://img.shields.io/badge/Quick%20start-2563EB?style=for-the-badge" alt="Quick start"></a>
    <a href="https://deplj-demo.k14net.org"><img src="https://img.shields.io/badge/Live%20demo-334155?style=for-the-badge" alt="Live demo"></a>
    <a href="https://changelog.k14net.org/changelog/cmx8y47lk000anv9te5z7h1bv"><img src="https://img.shields.io/badge/Changelog-334155?style=for-the-badge" alt="Changelog"></a>
    <a href="#screenshots"><img src="https://img.shields.io/badge/Screenshots-334155?style=for-the-badge" alt="Screenshots"></a>
    <a href="#documentation"><img src="https://img.shields.io/badge/Documentation-334155?style=for-the-badge" alt="Documentation"></a>
  </p>
</div>

## Platform walkthrough

[![Play the DEEPLOi walkthrough covering Docker deployments, Kubernetes, access, and recovery](docs/media/deeploi-walkthrough.webp)](docs/media/deeploi-walkthrough.mp4?raw=true)

[Watch the 2:41 walkthrough](docs/media/deeploi-walkthrough.mp4?raw=true) or [explore the read-only workspace](https://deplj-demo.k14net.org/). The recording starts with a real Docker deploy on a local instance and uses a populated workspace to show day-to-day operations. The pull request preview is simulated.

<details>
<summary>Video chapters</summary>

- **0:00 — Deploy an application.** Import a pinned OCI image, set a readiness check, queue the Docker release, and promote it.
- **0:41 — Review releases and environments.** Find deployments on Overview, inspect environments, and locate the rollback control and project X-ray.
- **1:03 — Operate Kubernetes.** Review cluster health, plan an application with scaling, trace traffic, and inspect pod logs.
- **1:26 — Review pull request previews.** Follow a pinned commit through deployment, HTTPS readiness, and cleanup.
- **1:43 — Troubleshoot a deployment.** Inspect the observability workspace and investigate active issues.
- **1:56 — Configure access and approvals.** Review scoped variables and `.env` import, project roles, deployment approval rules, and environment freezes.
- **2:18 — Connect and maintain.** Explore integrations, GitHub App setup, notification settings, and cluster recovery.

</details>

## Quick start

Upgrading an existing DEPLj installation? Keep your current stack name, image channel, environment variables, and volumes when you update. [Upgrade instructions](docs/self-hosting.md#upgrading-from-deplj).

In Portainer, open a **Docker Standalone** endpoint and go to **Stacks → Add stack → Web editor**. Name the stack `deplj` and paste this YAML. [Download the stack file](deploy/portainer/compose.yaml).

```yaml
services:
  deplj:
    image: "${DEPLJ_IMAGE:?Set the DEEPLOi image tag or digest}"
    restart: unless-stopped
    ports:
      - target: 8080
        published: "${DEPLJ_PUBLISH_PORT:-8080}"
        host_ip: "${DEPLJ_PUBLISH_ADDRESS:-0.0.0.0}"
    environment:
      DEPLJ_PUBLIC_URL: "${DEPLJ_PUBLIC_URL:?Set the public DEEPLOi URL}"
      DEPLJ_HOST_ADDRESS: "${DEPLJ_HOST_ADDRESS:?Set the Docker host IPv4 address}"
      DEPLJ_DOCKER_BIND_ADDRESS: "${DEPLJ_DOCKER_BIND_ADDRESS:-${DEPLJ_HOST_ADDRESS}}"
      DEPLJ_PORT_RANGE: "${DEPLJ_PORT_RANGE:-22000-22999}"
      DEPLJ_MASTER_KEY: "${DEPLJ_MASTER_KEY:?Set a base64-encoded 32-byte master key}"
      DEPLJ_SETUP_TOKEN: "${DEPLJ_SETUP_TOKEN:?Set a random first-run token of 24 to 256 characters}"
      RUST_LOG: "${RUST_LOG:-deplj=info,tower_http=info}"
    volumes:
      - deplj_data:/var/lib/deplj
      # Secret-bearing: Docker copies context TLS keys here and may store registry auth.
      - deplj_docker_config:/root/.docker
      - /var/run/docker.sock:/var/run/docker.sock
    security_opt:
      - no-new-privileges=true

volumes:
  deplj_data:
  deplj_docker_config:
```

Under **Environment variables**, enter these values or save them to a private `.env` file and choose **Load variables from .env file**. Replace the example URL and IPv4 with the console URL and Docker host address you actually use. [Download the environment template](deploy/portainer/.env.example).

```dotenv
DEPLJ_IMAGE=ghcr.io/archways404/deeploi:latest
DEPLJ_PUBLIC_URL=https://deploy.example.com
DEPLJ_HOST_ADDRESS=192.168.1.10
DEPLJ_MASTER_KEY=
DEPLJ_SETUP_TOKEN=
# Optional. Defaults to the Docker host address above.
# DEPLJ_DOCKER_BIND_ADDRESS=0.0.0.0
# DEPLJ_PORT_RANGE=22000-22999
# DEPLJ_PUBLISH_ADDRESS=127.0.0.1
# DEPLJ_PUBLISH_PORT=8080
# RUST_LOG=deplj=info,tower_http=info
```

Fill in `DEPLJ_MASTER_KEY` with the output of `openssl rand -base64 32` and `DEPLJ_SETUP_TOKEN` with the output of `openssl rand -hex 32`. Back up the master key and reuse it across upgrades.

Deploy the stack and route your HTTPS reverse proxy to the published host port, which defaults to `8080`. Set `DEPLJ_PUBLISH_PORT` to change it. Open your configured URL and enter the setup token to create the owner account.

The image supports Linux AMD64 and ARM64. If the renamed package is still being set up, use `ghcr.io/archways404/deplj:latest` for stable releases. Development builds are available at `ghcr.io/archways404/deplj:dev`. To update a floating tag in Portainer, enable image re-pulling when redeploying. [Image tags and installation options](docs/self-hosting.md#choose-an-image).

Once you can sign in, choose **Overview → Try a sample app** to deploy a pinned Nginx image and open its welcome page. The [first deployment guide](docs/first-deployment.md) also covers using your own repository or image.

## Documentation

- [Installation and operations](docs/self-hosting.md) covers Portainer, Docker Compose, registry access, backups, and upgrades.
- [Bundled Docker and k3s](docs/bundled-runtimes.md) covers dedicated project clusters, scheduled backups, restore drills, and reviewed upgrades and rollback.
- [Recover Local k3s off-host](docs/local-k3s-recovery.md) covers encrypted backup and recovery for the single-service Portainer stack. [Recover a dedicated project](docs/off-host-recovery.md) covers the bundled stack.
- [Deploy an application](docs/deploying-applications.md) covers Git and image sources, environment configuration, promotions, and rollbacks.
- [Connect Kubernetes](docs/kubernetes-connections.md) covers cluster access and namespace permissions. [DEEPLOi Full preview](docs/deplj-full.md) covers native k3s setup, upgrades, credential rotation, and recovery on Linux.
- [Architecture](docs/architecture.md) explains the control plane and release lifecycle. [Development](docs/development.md) covers local setup and testing.

## Screenshots

### Overview

See active deployments, project health, and recent releases.

[![DEEPLOi overview showing deployment health, project groups, and recent releases](docs/screenshots/overview.png)](docs/screenshots/overview.png)

### Guided deployment

Choose a source, runtime, and environment, then review the first deployment.

[![First-deployment guide showing the repository form and four import steps](docs/screenshots/first-deployment.png)](docs/screenshots/first-deployment.png)

### Project workspace

Trace a project from its source and environments to its running services and public routes.

[![Project X-ray showing a repository, its environments, and running services](docs/screenshots/project.png)](docs/screenshots/project.png)

### Kubernetes

Inspect workload readiness, scaling, and node placement on a connected cluster.

[![Kubernetes cluster view showing namespace selection, workload readiness, and scaling](docs/screenshots/kubernetes.png)](docs/screenshots/kubernetes.png)

## Contributing

Report bugs from the console or use the [GitHub issue forms](https://github.com/archways404/DEEPLOi/issues/new/choose).
For local setup, tests, and PRs, see the [contributor guide](CONTRIBUTING.md).
Report suspected vulnerabilities privately through the [security policy](SECURITY.md).
