# Recover the DEEPLOi control plane

Use the recovery tool on the Linux Docker host for the SQLite control plane in a
Docker Compose or Portainer installation. It takes an online SQLite snapshot
and packages it with your matching master key, Compose YAML, and stack
environment. The bundle is encrypted before it reaches the backup directory or
off-host storage. The operator's recovery identity stays separate from the
installation and backup destination.

The bundle covers the control plane. Back up workload data, Local k3s, native
k3s, remote Docker contexts, and any external secret files using their own
recovery procedures. Record the original stack name and actual volume names.

## Set up the backup host

- Install Python 3.11 or later, [age](https://github.com/FiloSottile/age), and
  [rclone](https://rclone.org/) for off-host uploads. Give the backup account
  read access to the database directory, including SQLite WAL files, and to
  your saved stack configuration. The verifier runs the DEEPLOi binary from a
  trusted image using Docker.
- On a separate recovery machine, run `age-keygen -o recovery.agekey`, then
  `age-keygen -y recovery.agekey > recovery.recipients`. Copy only
  `recovery.recipients` to the backup host. Use a compatible age version on
  both machines. Save the private identity in your recovery vault.
- Save your stack YAML and environment to files readable only by the backup
  account. Save the **original** master key to a separate private file. For
  Portainer, the master-key file contains the exact base64 value that the stack
  uses. Keep all three source files in sync with configuration changes.
- On the Docker host, use `docker volume inspect <stack>_deplj_data` to find
  the Mountpoint. Set `DEPLJ_DB` to the `deplj.db` file in that directory.
  Use an encrypted disk for private scratch space. Only the encrypted bundle
  is written to the output directory.

## Schedule an encrypted off-host copy

Set `DEPLJ_RECOVERY_IMAGE` to your installed DEEPLOi image tag or digest from a
release that includes `verify-recovery`. Configure an rclone remote named
`backups` or substitute your own. Create private scratch and archive
directories beforehand. Save the following in a script and run it from your
host's systemd timer or cron, for example once daily at 03:12. Configure the
scheduler to report a nonzero exit. Set retention on the backup destination.

```sh
python3 /opt/deplj-tools/control-plane-recovery.py backup \
  "/srv/deplj-recovery/deplj-$(date -u +%Y%m%dT%H%M%SZ).tar.age" \
  --scratch /srv/deplj-scratch --verifier-image "$DEPLJ_RECOVERY_IMAGE" \
  --database "$DEPLJ_DB" --master-key /etc/deplj-recovery/deplj_master_key \
  --compose /etc/deplj-recovery/compose.yaml --env /etc/deplj-recovery/stack.env \
  --recipients /etc/deplj-recovery/recovery.recipients \
  --off-host backups:bucket/deplj
```

If upload fails, the encrypted local file remains. Retry that upload with
`rclone copyto --immutable` or let the next scheduled snapshot use a new name.

## Drill and restore

Run a drill on a separate machine with the recovery identity, access to the
backup remote, and a compatible verifier image. The drill downloads the selected
object, authenticates the encrypted stream, checks SQLite and the owner record,
and attempts to decrypt one stored credential if the database contains one. It
runs without booting the server or contacting its integrations.

```sh
python3 /opt/deplj-tools/control-plane-recovery.py drill \
  --scratch /srv/deplj-scratch --verifier-image "$DEPLJ_RECOVERY_IMAGE" \
  --from-off-host backups:bucket/deplj/deplj-YYYYMMDDTHHMMSSZ.tar.age \
  --identity /secure/recovery.agekey
```

To recover, run the same command with `restore` in place of `drill` and add
`--output /secure/deplj-restored`. Choose a new directory on encrypted storage.
Review the recovered stack files, stop the old installation, and seed a clean
data volume with `deplj.db` following the [offline restore guide](self-hosting.md#backup-upgrade-and-restore).
Use the recovered key, stack variables, and original stack identity where
required. Start a matching DEEPLOi image and confirm owner sign-in and destination
connectivity. Reconcile workloads against the snapshot before resuming changes.
