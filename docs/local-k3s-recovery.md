# Recover one-service Local k3s off-host

Use this cold backup and restore procedure with the regular [one-service Portainer stack](../deploy/portainer/compose.yaml) and `DEPLJ_LOCAL_K3S=true`. The archive contains the k3s SQLite datastore, server token, node identity, and default local-path volume data. Workloads are offline while the archive is made. Back up external storage and external databases with their provider tools.

Use the [bundled runtime recovery guide](off-host-recovery.md) for per-project k3s clusters and the [DEEPLOi Full guide](deplj-full.md) for native k3s.

## Before the maintenance window

- Keep a SQLite snapshot from **Settings → Readiness and recovery**, its matching master key, and the original stack YAML and environment. The k3s archive and the control plane snapshot are separate restore points.
- Record the original Compose stack name, the **actual Docker volume name** mounted at `/var/lib/deplj`, and the DEEPLOi image digest. Keep the scripts from that release, including `deploy/local-k3s-image` next to `deploy/local-k3s-recovery.py`. The stack and volume name determine the Kubernetes node identity.
- Use Python 3.11 or newer and Docker CLI access on the Linux Docker host. The recovery script runs age and tar using a trusted DEEPLOi image. Generate an age identity once, record the public recipient, and store the private identity separately from the archive.

```bash
export DEPLJ_IMAGE='ghcr.io/archways404/deplj@sha256:<your-release-digest>'
umask 077
docker run --rm --network none --entrypoint age-keygen "$DEPLJ_IMAGE" > recovery.agekey
```

## Export and move the backup

1. Open **Kubernetes → Local k3s**, choose **Stop**, and wait for **Stopped**. Leave the k3s container in Docker so the backup can verify its pinned version.
2. Stop the DEEPLOi service in Portainer. Both containers must be stopped before copying the datastore.
3. Run the backup on the Docker host. Use your actual Compose project and control volume values.

```bash
python3 deploy/local-k3s-recovery.py \
  --project deplj --control-volume deplj_deplj_data --tool-image "$DEPLJ_IMAGE" \
  backup deplj-k3s-2026-12-07.tar.gz.age --recipient 'age1<your-public-recipient>'
```

Save the reported SHA-256 separately and copy the encrypted archive to another machine or an object-storage bucket. Compare the digest after the transfer. Resume service by starting DEEPLOi, then select **Start local k3s**.

## Restore to a replacement host

1. Keep the old stack offline. Use the same stack name, actual control volume name, and matching DEEPLOi release on the replacement. Leave the stack stopped and both k3s volumes absent. Use the [control plane restore procedure](self-hosting.md#backup-upgrade-and-restore) to seed the DEEPLOi database if you also need projects, variables, and deployment history.
2. Fetch the encrypted archive and compare its SHA-256 against the saved digest. Copy the private age identity to a protected file on the target. Restore uses temporary decrypted scratch space on the host. Pick a private location on an encrypted disk with room for the archive.

```bash
python3 deploy/local-k3s-recovery.py \
  --project deplj --control-volume deplj_deplj_data --tool-image "$DEPLJ_IMAGE" \
  restore deplj-k3s-2026-12-07.tar.gz.age --identity ./recovery.agekey \
  --scratch /path/to/private/scratch
```

3. Start the Portainer stack. If the restored DEEPLOi snapshot had Local k3s stopped, open **Kubernetes → Local k3s** and select **Start local k3s**.
4. Confirm the node reports **Ready**. Open an existing workload and verify a known record or file stored on a recovered volume. Reconcile any Git revisions, environment settings, and external data changed after the two restore points.

The tool verifies archive paths and the original identity and k3s image before creating the target volumes. It refuses to overwrite an existing k3s data or node volume. If Docker is interrupted during extraction, inspect the replacement host for partial volumes before retrying.
