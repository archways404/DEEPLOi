# DEPLj

<img src="frontend/public/deplj-logo.png" width="80" height="80" alt="DEPLj logo">

A self-hosted deployment dashboard for your Kubernetes clusters and Docker hosts. Group repositories and container images into projects, give Development and Production their own settings, and follow releases, workload health, and logs from one place.

[Try the demo](#try-the-demo) · [Self-host Connect](#self-host-connect) · [Deploy an application](#deploy-an-application) · [Documentation](#documentation)

![DEPLj Overview with projects, recent releases, and deployment health in the demo workspace](docs/screenshots/overview.png)

## Try the demo

From a checkout with Docker and the Compose plugin installed:

```sh
docker compose -f compose.demo.yaml up --build
```

Open [localhost:8081](http://localhost:8081). You can create and rename projects, attach sample sources, change environment branches, and try the `.env` editor. The workspace uses simulated infrastructure and starts without owner setup or a Docker socket mount. Use sample values when trying the editor.

## Self-host Connect

**DEPLj Connect** runs as a Compose or Portainer stack and connects to Docker engines and existing Kubernetes clusters, including k3s. The [self-hosting guide](docs/self-hosting.md) walks through a local image build, stack configuration, owner setup, and backups.

**Release status.** Connect is the candidate for the initial release. The [release checklist](docs/release-checklist.md) tracks verification of the exact build before the stable tag. [DEPLj Full](docs/deplj-full.md), which includes guided installation of local k3s on Linux, is a separate preview.

## Deploy an application

1. Open **Projects → Create project** and add a GitHub repository or a digest-pinned container image. You can also attach an existing source.
2. Set up each environment with a branch and destination. For example, Production follows `main` while Development follows `dev`. Each environment can target a Docker engine or a namespace on a connected Kubernetes cluster.
3. Configure values for that environment and deploy. Docker and Compose releases have a candidate stage, readiness checks, promotion, and retained-release rollback. Kubernetes deployments use a reviewed plan generated from a branch’s `deplj.yaml` or a digest-pinned image.

Use **Overview** to see releases across projects. Open a project to inspect its sources, environments, and releases together.

![Project workspace grouping two repositories and listing the branches for their environments](docs/screenshots/project.png)

### Environment variables

For Docker and Compose, paste `KEY=value` lines into the **.env** editor. Start with project defaults, add branch values, then override individual keys for an environment. Saved values stay encrypted and hidden. Saving updates the keys you enter.

Kubernetes uses values from each branch’s `deplj.yaml` and references to Kubernetes Secrets in the assigned namespace. See the [deployment guide](docs/deploying-applications.md) for both workflows.

![Project .env editor with a branch selector and sample KEY=value lines](docs/screenshots/variables.png)

### Kubernetes

Connect a cluster with a scoped kubeconfig, choose a namespace, and inspect readiness, managed applications, and pod logs. **Plan application** lets you review generated workload, networking, and storage resources before applying them.

![Kubernetes page showing a connected k3s cluster, namespace selection, workload health, and a managed application](docs/screenshots/kubernetes.png)

## Documentation

| Guide | Covers |
| --- | --- |
| [Self-hosting Connect](docs/self-hosting.md) | Compose, Portainer, remote Docker, backups, and health checks |
| [Deploying applications](docs/deploying-applications.md) | Projects, branches, variables, Kubernetes plans, routes, and logs |
| [Development](docs/development.md) | Local setup, frontend and backend checks, and the acceptance lab |
| [Architecture](docs/architecture.md) | Control plane, release lifecycle, runtime boundaries, and persistence |
| [Release checklist](docs/release-checklist.md) | Candidate status, live acceptance, and release evidence |
| [DEPLj Full preview](docs/deplj-full.md) | Guided local k3s setup and the remaining host lifecycle work |
