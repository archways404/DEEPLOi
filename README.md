<div align="center">
  <img src="frontend/public/deplj-logo.png" width="72" alt="DEPLj logo">
  <h1>DEPLj</h1>
  <p>A self-hosted dashboard for deploying and operating applications on Docker and Kubernetes.</p>
  <p><a href="#quick-start">Quick start</a> · <a href="#host-a-public-demo">Host a public demo</a> · <a href="#screenshots">Screenshots</a> · <a href="#documentation">Documentation</a></p>
</div>

![DEPLj overview showing project groups, recent releases, and deployment health](docs/screenshots/overview.png)

Group Git repositories and container images into projects, give each environment its own branch and destination, and follow releases from build logs through rollout and health checks.

- **Docker and Compose** — Build from Git or deploy a pinned image. Stage candidates, check readiness, and promote or roll back a release.
- **Kubernetes** — Connect an existing cluster, review the resources in an application plan, and inspect workloads, scaling, and pod logs by namespace.
- **Operations** — Follow failures in Issues, inspect runtime logs, and see how a route connects to its deployment.

## Quick start

### Explore the demo locally

With Docker and the Compose plugin, run from the repository root. Once the GHCR image is available, start it with:

```sh
docker compose -f compose.demo.yaml up -d
```

To try the current checkout, build the image first:

```sh
docker build -t deplj:demo .
DEPLJ_DEMO_IMAGE=deplj:demo docker compose -f compose.demo.yaml up -d --pull never
```

Open [localhost:8081](http://localhost:8081). On **Overview**, simulate a successful promotion or a failed build. In **Kubernetes → Plan application**, render a plan for the sample cluster and simulate a rollout. The demo opens as a guest with preloaded projects, logs, metrics, and routes.

### Run DEPLj Connect

Copy the [Portainer stack](deploy/portainer/compose.yaml) into a Docker Standalone stack and fill in the [environment template](deploy/portainer/.env.example). Set the image, public URL, Docker host IPv4, master key, and setup token. Open the configured URL to claim the owner account. The same application supports file-backed credentials through the root [Compose stack](compose.yaml).

GitHub Actions publishes Linux AMD64 and ARM64 images to GHCR after a successful release run on `main`. Use a published tag or digest, or build from source. Connect handles real deployments to your Docker hosts and existing Kubernetes clusters. [Installation, registry access, and backups](docs/self-hosting.md)

## Host a public demo

Use [compose.demo.yaml](compose.demo.yaml) with a published or locally built DEPLj image. Set `DEPLJ_DEMO_PUBLIC_URL` to your HTTPS URL and point your reverse proxy at `127.0.0.1:8081`. The workspace uses seeded data and runs without a deployment worker, Docker socket, cluster credentials, or persistent database. Simulated actions change the current tab only. [Public demo configuration](docs/public-demo.md)

## Screenshots

| Project workspace | Kubernetes |
| --- | --- |
| [![A project grouping repositories, branches, and environments](docs/screenshots/project.png)](docs/screenshots/project.png) | [![Kubernetes cluster view with workload health, namespace selection, and a managed application](docs/screenshots/kubernetes.png)](docs/screenshots/kubernetes.png) |
| Track sources and releases across environments. | Inspect workloads and scaling on a connected cluster. |

## Documentation

| Guide | Covers |
| --- | --- |
| [Self-host DEPLj Connect](docs/self-hosting.md) | Docker Compose, Portainer, credential setup, backups, and upgrades |
| [Host a public demo](docs/public-demo.md) | Docker deployment, reverse proxy, and simulator behavior |
| [Deploy an application](docs/deploying-applications.md) | Sources, environments, rollout, and variables |
| [Connect Kubernetes](docs/kubernetes-connections.md) | Kubeconfig, cluster capabilities, and access |
| [Architecture](docs/architecture.md) | Control plane, release lifecycle, and runtime boundaries |
| [Development](docs/development.md) | Local development, CI checks, and acceptance testing |
| [DEPLj Full preview](docs/deplj-full.md) | Guided installation of k3s on a Linux host |
| [Install the Full bundle](deploy/full/README.md#install-from-the-bundle) | Host installer, owner setup, and bundled k3s |
| [Release checklist](docs/release-checklist.md) | Release status and acceptance evidence |
