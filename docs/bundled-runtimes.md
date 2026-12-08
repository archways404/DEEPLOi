# Bundled Docker and k3s preview

The [bundled Compose stack](../compose.bundled.yaml) starts DEEPLOi with its own Docker daemon and single-node k3s cluster. It needs a Docker host with Compose and support for privileged Linux containers. The stack downloads the engine and cluster images on first use. It uses separate data volumes from the standard Connect stack.

## Start the stack

From the repository root, build the local DEEPLOi image and generate installation credentials.

```sh
docker build -t deplj:bundled-local .
(umask 077; openssl rand -base64 32 > deplj_master_key)
(umask 077; openssl rand -hex 32 > deplj_setup_token)
DEPLJ_IMAGE=deplj:bundled-local docker compose -f compose.bundled.yaml up -d
```

Open `http://localhost:8080` and claim the owner account using the value in `deplj_setup_token`. For a different console port, set both `DEPLJ_PUBLISH_PORT` and `DEPLJ_PUBLIC_URL`. The console and Docker workload ports 22000–22049 bind to loopback by default.

## Operate the runtimes

**Destinations → Bundled host capacity** shows how much memory and filesystem space remain on the Docker host or VM. Check this before creating another cluster. The storage reading measures the filesystem backing the bundled runtime control volume, which shares Docker’s default volume storage on the supplied stack.

Open **Destinations → Bundled runtimes** to start or stop either engine. Local Docker uses the bundled daemon automatically. For Kubernetes, use **Connect bundled k3s** once the container is running. DEEPLOi reads the internal kubeconfig, encrypts the credential, and tests the connection. Create a dedicated namespace for each application before applying a plan.

Stopping a runtime interrupts its workloads. The Docker and k3s data volumes survive stops, restarts, and a regular `docker compose down`. Docker runs a separate workload inventory from the outer engine. k3s is a single-node cluster with an internal API endpoint.

## Give a project its own cluster

1. Open a project from **Projects** and select **Create k3s cluster** in **Dedicated k3s cluster**.
2. Select **Connect cluster** once its API and credentials are ready.
3. Edit or create an environment for a repository or image in the project. Choose **Kubernetes**, select the project's cluster, and use the pre-created `deplj-project` namespace or another namespace you have prepared. Each additional environment on that cluster needs its own namespace. Use **Prepare namespace** on the project page to create one before assigning the environment.

Each project can provision its own single-node k3s server. Projects can run their clusters at the same time. Each server has its own Kubernetes API, credentials, and data volumes. Shared clusters remain available as an environment choice. Placement stays explicit, and DEEPLOi rejects attempts to assign a dedicated cluster to another project or to a standalone application.

Use **Stop cluster** and **Start cluster** from the project page. Stopping a project cluster leaves the other runtimes running. A regular `docker compose down` removes the dedicated runtime containers and keeps their volumes. Bringing the same stack back up recreates the clusters that were set to run. The dedicated volumes are allocated outside the Compose service definitions. Their names end in `-project-k3s-<project-id>-data` and `-project-k3s-<project-id>-node` and survive `docker compose down -v`.

### Delete a dedicated cluster

Reassign every environment using the cluster, then select **Delete cluster** on the project page and confirm. This permanently deletes its workloads, connection credentials, and data volumes. You can delete a running or stopped cluster. The project, its repositories, and other clusters stay in DEEPLOi. After deletion finishes, **Create k3s cluster** starts a fresh cluster for that project.

### Back up and restore a dedicated cluster

Generate a native age identity with `age-keygen`. Set `DEPLJ_PROJECT_BACKUP_AGE_KEY` to the `AGE-SECRET-KEY-1…` line in a private environment file for the bundled Compose stack, then redeploy the stack. Keep a separate copy of the key and restrict access to the environment file. The runtime controller uses the key directly and the web application serves encrypted downloads.

Under **Dedicated k3s cluster → Backups**, choose **Create backup**. A running cluster stops while its SQLite datastore, token, node identity, and default local-path volume data are copied, then starts again. A stopped cluster stays stopped. Volumes outside the default local storage path and external databases need separate backups. For a stopped cluster, DEEPLOi shows that it could not inventory external volumes.

Keep both **Download** and **Manifest** off the host alongside your separate DEEPLOi control-plane backup and stack configuration. The project backup library uses the `project_backups` Compose volume and survives **Delete cluster**. A volume-removing Compose teardown deletes the local library. To recover the library from off-host copies, restore the DEEPLOi database with the original project IDs, then place each archive and its manifest in the matching project UUID directory at the root of the backup volume. Preserve their original filenames and use copies from a backup library you trust.

**Restore** validates the archive checksum and requires the original bundled k3s image and project. DEEPLOi saves an encrypted copy of the current data, stages the restored volumes, and switches to them after the restored Kubernetes API and node are ready. A stopped cluster is left stopped after verification. Restoring to a project after its cluster was deleted starts the restored cluster. Use **Connect cluster** or **Reconnect cluster** to check DEEPLOi’s credentials after the restore. A cluster backup does not restore DEEPLOi environment assignments or external storage.

Follow the [off-host recovery runbook](off-host-recovery.md) to bring a project back on a new Docker host.

### Schedule off-host backups

Create a private S3-compatible bucket and give DEEPLOi a credential that can list, upload, read, and delete objects under the bucket’s `deplj/` prefix. Keep the bucket and age key on separate failure domains from the cluster host. Configure the bundled stack with the existing `DEPLJ_PROJECT_BACKUP_AGE_KEY` and these values.

```dotenv
DEPLJ_PROJECT_BACKUP_BUCKET=example-deplj-backups
DEPLJ_PROJECT_BACKUP_S3_PROVIDER=Other
DEPLJ_PROJECT_BACKUP_S3_ENDPOINT=https://object-storage.example.com
DEPLJ_PROJECT_BACKUP_S3_REGION=
DEPLJ_PROJECT_BACKUP_S3_ACCESS_KEY_ID=
DEPLJ_PROJECT_BACKUP_S3_SECRET_ACCESS_KEY=
```

For AWS S3 set the provider to `AWS` and set the bucket’s region. Keep these values in a private environment file or in Portainer stack variables.

Go to **Dedicated k3s cluster → Backups → Configure schedule**. Choose a daily start hour in UTC and how many successful scheduled copies to keep. DEEPLOi starts within the following hour. It waits for active application deployments to finish and skips the window if they or an unavailable cluster prevent a safe start. **Run scheduled backup now** lets you verify the configuration once before relying on the schedule.

DEEPLOi uploads the encrypted archive first and the manifest second to `deplj/<project-id>/scheduled/`. If an upload fails, DEEPLOi keeps the encrypted local copy and retries it without stopping the cluster again. It removes older scheduled copies from the configured destination and then from local storage after newer uploads succeed. Manual backups and pre-restore copies stay in the local library. A bucket policy or object lock can prevent deletion, and bucket versioning may retain older object versions.

Check the latest successful upload in **Backups**. Failed, missed, or blocked runs appear under **Issues → Backups** while DEEPLOi is available.

## Host access

Use the stack on a Docker host you administer. The engines run in privileged service containers. The runtime controller mounts the outer Docker socket and uses it to control the two bundled Compose services and provision labeled k3s containers for projects. Dedicated Kubernetes APIs stay on the stack network. The clusters share the Docker host and its resources. DEEPLOi itself connects to the bundled Docker socket and the private k3s endpoint. The standard [Connect stack](self-hosting.md) remains available for an existing engine or cluster.

## Review a project k3s upgrade

Set `DEPLJ_PROJECT_K3S_UPGRADE_IMAGE` on the bundled stack to the exact approved Rancher image, such as `rancher/k3s:v1.37.2-k3s1@sha256:<manifest-digest>`. Leave the bundled default image in place for other clusters. A project can move to a newer pinned k3s build or patch, or move forward one Kubernetes minor at a time. Review upstream release notes and back up storage outside the default local path separately.

With the project cluster running and its age key configured, select **Review k3s upgrade**. The review shows both complete image references. DEEPLOi pulls and checks the target before stopping the cluster. It also checks available disk space against the source volume size. It then writes an encrypted pre-upgrade copy, starts the target on copied volumes, and switches the project only after the API, exact server version, and node pass readiness checks. A failure during verification leaves the previous image and volumes active for the controller to restart.

A successful upgrade persists that project’s image across stops and Compose restarts. Keep the **pre-upgrade copy** and its manifest with your recovery materials. Check application health and external dependencies when the upgrade finishes.

### Roll back a completed upgrade

In the same project panel, choose **Review k3s rollback**. Review the current and previous image digests, the date of the pre-upgrade copy, and the data replacement before confirming. The review uses the copy from the upgrade that installed the current image. It also works when the project cluster is stopped.

Rollback restores the earlier Kubernetes state and default local-path volumes, removing changes made to that cluster since the restore point. DEEPLOi keeps those newer contents in an encrypted **pre-rollback copy**. External storage and DEEPLOi’s own database and release records keep their current state. Check workload health and reconcile any releases or configuration that changed after the restore point.

DEEPLOi verifies the original image and archive, then boots the restored copy on staged volumes. It switches only after the exact server version and node pass readiness checks. A failed rollback keeps the current image and volumes. A cluster that was stopped returns to stopped after verification. The **pre-rollback copy** can be restored when that exact image is active again.

## Run a restore drill

Choose **Run restore drill** on a local backup. DEEPLOi checks the archive and boots a disposable Kubernetes API on temporary volumes, with networking disabled and no agent to run the saved workloads. It checks that each default local-path volume recorded in the restored API exists and that its directory and a sample file are readable. The drill removes its temporary volumes after verification and records the last successful drill in the Backups panel. Application-level checks and external volumes need their own recovery tests.

### Schedule restore verification

In **Configure schedule**, set a **Restore drill interval in days** from 1 to 90.
Use 0 for manual verification only. The scheduler selects the local encrypted
copy of the latest successfully uploaded backup for the configured destination.
It uses the same isolated, agentless restore as a manual drill, without stopping
the live project cluster. To prove you can retrieve the off-host copy, follow the
[off-host recovery runbook](off-host-recovery.md) on a separate host.

The backup panel shows the next drill, the most recent success, and any failure.
Failed or overdue drills appear in **Issues**. A failed operation also sends
`backup.restore_drill.failed` when a notification webhook is configured.
