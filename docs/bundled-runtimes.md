# Bundled Docker and k3s preview

The [bundled Compose stack](../compose.bundled.yaml) starts DEPLj with its own Docker daemon and single-node k3s cluster. It needs a Docker host with Compose and support for privileged Linux containers. The stack downloads the engine and cluster images on first use. It uses separate data volumes from the standard Connect stack.

## Start the stack

From the repository root, build the local DEPLj image and generate installation credentials.

```sh
docker build -t deplj:bundled-local .
(umask 077; openssl rand -base64 32 > deplj_master_key)
(umask 077; openssl rand -hex 32 > deplj_setup_token)
DEPLJ_IMAGE=deplj:bundled-local docker compose -f compose.bundled.yaml up -d
```

Open `http://localhost:8080` and claim the owner account using the value in `deplj_setup_token`. For a different console port, set both `DEPLJ_PUBLISH_PORT` and `DEPLJ_PUBLIC_URL`. The console and Docker workload ports 22000–22049 bind to loopback by default.

## Operate the runtimes

**Destinations → Bundled host capacity** shows how much memory and filesystem space remain on the Docker host or VM. Check this before creating another cluster. The storage reading measures the filesystem backing the bundled runtime control volume, which shares Docker’s default volume storage on the supplied stack.

Open **Destinations → Bundled runtimes** to start or stop either engine. Local Docker uses the bundled daemon automatically. For Kubernetes, use **Connect bundled k3s** once the container is running. DEPLj reads the internal kubeconfig, encrypts the credential, and tests the connection. Create a dedicated namespace for each application before applying a plan.

Stopping a runtime interrupts its workloads. The Docker and k3s data volumes survive stops, restarts, and a regular `docker compose down`. Docker runs a separate workload inventory from the outer engine. k3s is a single-node cluster with an internal API endpoint.

## Give a project its own cluster

1. Open a project from **Projects** and select **Create k3s cluster** in **Dedicated k3s cluster**.
2. Select **Connect cluster** once its API and credentials are ready.
3. Edit or create an environment for a repository or image in the project. Choose **Kubernetes**, select the project's cluster, and use the pre-created `deplj-project` namespace or another namespace you have prepared. Each additional environment on that cluster needs its own namespace. Use **Prepare namespace** on the project page to create one before assigning the environment.

Each project can provision its own single-node k3s server. Projects can run their clusters at the same time. Each server has its own Kubernetes API, credentials, and data volumes. Shared clusters remain available as an environment choice. Placement stays explicit, and DEPLj rejects attempts to assign a dedicated cluster to another project or to a standalone application.

Use **Stop cluster** and **Start cluster** from the project page. Stopping a project cluster leaves the other runtimes running. A regular `docker compose down` removes the dedicated runtime containers and keeps their volumes. Bringing the same stack back up recreates the clusters that were set to run. The dedicated volumes are allocated outside the Compose service definitions. Their names end in `-project-k3s-<project-id>-data` and `-project-k3s-<project-id>-node` and survive `docker compose down -v`.

### Delete a dedicated cluster

Reassign every environment using the cluster, then select **Delete cluster** on the project page and confirm. This permanently deletes its workloads, connection credentials, and data volumes. You can delete a running or stopped cluster. The project, its repositories, and other clusters stay in DEPLj. After deletion finishes, **Create k3s cluster** starts a fresh cluster for that project.

### Back up and restore a dedicated cluster

Generate a native age identity with `age-keygen`. Set `DEPLJ_PROJECT_BACKUP_AGE_KEY` to the `AGE-SECRET-KEY-1…` line in a private environment file for the bundled Compose stack, then redeploy the stack. Keep a separate copy of the key and restrict access to the environment file. The runtime controller uses the key directly and the web application serves encrypted downloads.

Under **Dedicated k3s cluster → Backups**, choose **Create backup**. A running cluster stops while its SQLite datastore, token, node identity, and default local-path volume data are copied, then starts again. A stopped cluster stays stopped. Volumes outside the default local storage path and external databases need separate backups. For a stopped cluster, DEPLj shows that it could not inventory external volumes.

Keep both **Download** and **Manifest** off the host alongside your separate DEPLj control-plane backup and stack configuration. The project backup library uses the `project_backups` Compose volume and survives **Delete cluster**. A volume-removing Compose teardown deletes the local library. To recover the library from off-host copies, restore the DEPLj database with the original project IDs, then place each archive and its manifest in the matching project UUID directory at the root of the backup volume. Preserve their original filenames and use copies from a backup library you trust.

**Restore** validates the archive checksum and requires the original bundled k3s image and project. DEPLj saves an encrypted copy of the current data, stages the restored volumes, and switches to them after the restored Kubernetes API reports readiness. A stopped cluster is left stopped after verification. Restoring to a project after its cluster was deleted starts the restored cluster. Use **Connect cluster** or **Reconnect cluster** to check DEPLj’s credentials after the restore. A cluster backup does not restore DEPLj environment assignments or external storage.

## Host access

Use the stack on a Docker host you administer. The engines run in privileged service containers. The runtime controller mounts the outer Docker socket and uses it to control the two bundled Compose services and provision labeled k3s containers for projects. Dedicated Kubernetes APIs stay on the stack network. The clusters share the Docker host and its resources. DEPLj itself connects to the bundled Docker socket and the private k3s endpoint. The standard [Connect stack](self-hosting.md) remains available for an existing engine or cluster.

## Run a restore drill

Choose **Run restore drill** on a local backup. DEPLj checks the archive and boots a disposable Kubernetes API on temporary volumes, with networking disabled and no agent to run the saved workloads. It checks that each default local-path volume recorded in the restored API exists and that its directory and a sample file are readable. The drill removes its temporary volumes after verification and records the last successful drill in the Backups panel. Application-level checks and external volumes need their own recovery tests.
