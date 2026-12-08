# Recover a project from off-host backups

For the standard one-service Portainer stack, follow [one-service Local k3s recovery](local-k3s-recovery.md).

This runbook restores a dedicated single-node k3s project onto a clean Linux Docker host using [the bundled Compose stack](../compose.bundled.yaml). It restores the DEEPLOi control plane first so the project keeps its original ID, then restores Kubernetes state and default local-path volume data through the project’s **Backups** panel.

Use a Linux host or VM with the kernel facilities k3s needs, including access to the kernel log device `/dev/kmsg`. The bundled engine services require a Docker host that supports privileged containers.

## Gather the recovery material

- A consistent DEEPLOi SQLite snapshot from **Settings → Readiness and recovery**, its matching master key, and the original stack configuration. Use a snapshot from after the project was created.
- The project’s encrypted `<backup-id>.tar.gz.age` and matching `<backup-id>.json` manifest. For scheduled backups, both objects appear under `deplj/<project-id>/scheduled/` in the configured bucket. Download the pair with your S3 client and keep the original filenames.
- The age identity used to decrypt the archive, the recorded DEEPLOi image tag or digest, and the exact k3s image from the backup manifest’s `image` field.
- Separate backups of external storage, external databases, and any transports or credentials you manage outside the DEEPLOi database.

Compare the archive’s SHA-256 with the manifest and check that the manifest’s `project_id` and `id` identify the expected restore point. DEEPLOi verifies the checksum and decrypts the archive during restore.

Keep the old installation offline during cutover. Initially leave the off-host bucket unset on the replacement stack so its scheduler cannot modify the backup set during recovery. Use the original console URL or route that hostname privately to the replacement while testing.

## Seed the new stack before starting it

In the stack directory, place the original master key in `deplj_master_key` and generate a random `deplj_setup_token` for the bundle’s Compose secret. You will sign in as the recovered owner. Set `DEPLJ_IMAGE` to the recorded compatible image and `DEPLJ_PROJECT_BACKUP_AGE_KEY` to the saved age identity using your private stack environment. If you source a local shell file for those variables, restrict its permissions and keep it outside version control.

Put only the snapshot and backup pair in a private `recovery/` directory next to the stack file. Name the snapshot `deplj.db`. These commands use the stock volume definitions in `compose.bundled.yaml`. Replace the two UUID values with the values from the backup manifest.

```bash
stack=deplj-recovery
project_id='<project UUID>'
backup_id='<backup UUID>'

docker compose -p "$stack" -f compose.bundled.yaml create
docker run --rm --network none --entrypoint sh \
  --mount "type=volume,source=${stack}_control_plane_data,target=/control" \
  --mount "type=volume,source=${stack}_project_backups,target=/backups" \
  --mount "type=bind,source=$PWD/recovery,target=/recovery,readonly" \
  "$DEPLJ_IMAGE" -eu -c '
    test ! -e /control/deplj.db
    test ! -e "/backups/$1"
    install -m 0600 /recovery/deplj.db /control/deplj.db
    install -d -m 0700 "/backups/$1"
    install -m 0600 "/recovery/$2.json" "/backups/$1/$2.json"
    install -m 0600 "/recovery/$2.tar.gz.age" "/backups/$1/$2.tar.gz.age"
  ' sh "$project_id" "$backup_id"
docker compose -p "$stack" -f compose.bundled.yaml up -d
```

The example assumes the backup’s k3s image matches the bundled default. To recover a backup made on a different pinned version, add a Compose override that sets the runtime controller’s project image to the exact reference from the manifest.

```yaml
services:
  runtime-controller:
    environment:
      BUNDLED_K3S_IMAGE: "${RECOVERY_K3S_IMAGE:?Set the exact image from the backup manifest}"
```

Set `RECOVERY_K3S_IMAGE` in the private stack environment and include the override as a second `-f` argument when creating and starting the Compose services. When the restore succeeds, DEEPLOi pins the restored project to that image. For projects saved on different versions, repeat with the corresponding image for each restore.

## Restore and check the workload

1. Sign in as the existing owner and open the original project. Go to **Dedicated k3s cluster → Backups**, select the recovered archive, and choose **Restore**. On a clean host, DEEPLOi starts the project cluster from the archive and updates its dedicated node to use the replacement Docker network.
2. Wait for the restore to succeed. Use **Reconnect cluster** or **Connect cluster** to verify access. Confirm that Kubernetes workloads reach readiness, and read known data through the application or from a pod that mounts the recovered claim.
3. Check environment placement and reconcile any releases recorded after the cluster restore point. Restore external data separately according to its provider’s procedure.
4. Configure the off-host destination once the replacement is the only active writer. Run a scheduled backup and verify that the new archive and manifest appear before relying on the schedule.

For what the built-in restore drill checks, see [bundled runtime operations](bundled-runtimes.md#run-a-restore-drill). [K3s datastore backup and restore](https://docs.k3s.io/datastore/backup-restore)
