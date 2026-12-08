# DEEPLOi Full host boundary

DEEPLOi Full preview installs the control plane and its host helper on a clean Linux AMD64 host. The bundle includes pinned k3s and kubectl binaries. After you create the owner account, DEEPLOi guides you through installing k3s as a system service and registering the cluster.

## Install from the bundle

Use Ubuntu 24.04 LTS or Debian 12/13 on an AMD64 machine or full VM with systemd. Install the host prerequisites.

```sh
sudo apt-get update
sudo apt-get install -y ca-certificates curl git iproute2 openssl
```

Download and extract `deplj-full-linux-amd64.tar.gz` from the Full artifact of a successful release workflow, or [export the bundle from source](#run-the-preview-control-plane-on-the-host). Run from the extracted directory with the host's LAN IPv4 address.

```sh
bash deploy/full/install.sh --check 192.168.1.30
sudo bash deploy/full/install.sh 192.168.1.30
```

The host installer checks prerequisites and existing installations, generates the setup credentials, and starts the control plane and helper. The console listens on host loopback. On a headless host, forward port 8080 with `ssh -L 8080:127.0.0.1:8080 user@host`. If you already have an HTTPS reverse proxy forwarding to loopback, pass its public origin as the second argument to the installer.

Open `http://127.0.0.1:8080` or your configured HTTPS origin. Read the token with `sudo cat /etc/deplj/setup-token` on the host. Create the owner, confirm the console and node addresses, then follow the k3s review, install, verification, and registration steps. The helper verifies the bundled k3s binary before installing it. Kubernetes still needs registry access for its system images and acceptance workloads.

## Native backup and restore

Native cold recovery covers a single-node Full installation with a registered
managed k3s cluster, SQLite, and the default local-path storage. Retain the exact
Full bundle used to install the source. The encrypted archive includes the DEEPLOi
database, owner and deployment state, master key, host operation journal, k3s
datastore and server token, node password, and local-path volume contents. Plan
separate recovery for external storage, custom host paths, proxy configuration,
and external services. [K3s datastore recovery](https://docs.k3s.io/datastore/backup-restore#backup-and-restore-with-sqlite)

Install `age` and an up-to-date Python 3 on both hosts. Allow space under
`/var/lib` for the decrypted archive and copies of the restored data. For review
or restore, allow at least three times the plaintext size in addition to the
normal Full preflight disk headroom.

### Create an off-host backup

1. On a trusted machine, run `age-keygen -o native-recovery.agekey` and keep
   the private identity there. Copy the public recipient from
   `age-keygen -y native-recovery.agekey`.
2. From the source console, confirm the managed cluster is healthy. Schedule a
   maintenance window and shut down stateful applications cleanly. Disable the
   services and reboot so containers and volume writes are stopped.

   ```sh
   sudo systemctl disable --now deplj.service deplj-host-helper.service k3s.service
   sudo reboot
   ```

3. Reconnect and run from the exact Full bundle. Replace the recipient with
   your public key. Copy the encrypted archive off the source, record its
   printed SHA-256, and keep the original bundle accessible off-host.

   ```sh
   sudo apt-get install -y age python3
   sudo python3 deploy/full/recovery.py backup \
     --recipient AGE_PUBLIC_RECIPIENT --archive /root/deplj-native.tar.age
   ```

4. If the source will keep serving workloads, start its services again.

   ```sh
   sudo systemctl enable --now --no-block k3s.service deplj-host-helper.service deplj.service
   ```

### Review and restore on a replacement host

Power off or isolate the source. Use a fresh supported host with the original
advertise IPv4 address assigned to an interface. Restore preserves the k3s node
name and configured console origin. Install the normal Full prerequisites and
`age` plus Python 3, then extract the original Full bundle. Restore prepares
the services itself.

Copy the trusted archive and recovery identity to the replacement with private
permissions and compare the archive SHA-256 to your off-host record. Review the
cluster ID, origin, node address, pinned version, paths, and confirmation ID.

```sh
sudo python3 deploy/full/recovery.py restore \
  --identity /root/native-recovery.agekey --archive /root/deplj-native.tar.age
```

Run it again with the full `restore:<sha256>` shown by review when ready to proceed.

```sh
sudo python3 deploy/full/recovery.py restore \
  --identity /root/native-recovery.agekey --archive /root/deplj-native.tar.age \
  --confirm 'restore:REPLACE_WITH_REVIEWED_SHA256'
```

The command stages and validates the archive privately before installation,
creates the fresh service account and helper configuration, restores state,
starts the services, and checks control-plane readiness and the restored node.
The managed destination shows the restored archive's backup time. Restore
requires a host with no existing Full or Rancher installation. If interrupted after installation begins, reprovision the
replacement and rerun review before retrying. If service startup fails after
publication, inspect `journalctl -u deplj -u deplj-host-helper -u k3s` and
the status of the three units.

Verify `/health/ready`, sign in with the original owner, and use **Test
connection** on the existing managed destination. Check that the node is Ready
and that a newly started Pod can read expected data from its restored PVC
before routing traffic to the replacement. Return the recovery identity to
offline storage and remove the temporary copy from the host.

## Reviewed native k3s upgrade and rollback

Native Full supports the pinned single-node SQLite upgrade from
`v1.37.2+k3s1` to `v1.37.3+k3s1`. The bundle carries both binaries with their
published SHA-256 digests. Maintenance runs as root on the native host and
requires a cold maintenance window. The review identifies both versions, the
backup hash, the managed destination, and the expected effects. [K3s manual upgrades](https://docs.k3s.io/upgrades/manual) [K3s SQLite rollback](https://docs.k3s.io/upgrades/roll-back)

Use the bundle matching your installed DEEPLOi and host-helper binaries. If
those came from an earlier bundle that included native cold recovery, keep
its `bin` and `frontend` directories and overlay the maintenance files from
the newer, trusted bundle. Run these commands from the original bundle
directory with `/path/to/new-full-bundle` set to the newer one.

```sh
cp -a /path/to/new-full-bundle/deploy/full/. deploy/full/
mkdir -p artifacts/upgrades
cp -a /path/to/new-full-bundle/artifacts/upgrades/. artifacts/upgrades/
```

1. Use **Test connection** in **Kubernetes** and confirm the managed
   destination shows one node. Shut down stateful workloads cleanly. Disable
   all three native services and reboot as in [Create an off-host backup](#create-an-off-host-backup).
   Create a new cold backup in that boot and verify its SHA-256 off-host.
2. Copy your private age identity to a protected location on the host for
   maintenance. Run the upgrade review.

   ```sh
   sudo python3 -B deploy/full/maintain.py upgrade \
     --identity /root/native-recovery.agekey --archive /root/deplj-native.tar.age
   ```

3. Run the same command with `--confirm 'upgrade:REVIEWED_SHA256'`, using the
   full confirmation from the review. The command replaces the binary,
   verifies the API, matching Ready node, and core deployments, then starts
   DEEPLOi and records the new version. In **Kubernetes**, use **Test
   connection** on the existing managed destination and check your workloads.
   Keep the pre-upgrade backup and matching bundle for rollback.

### Roll back a native upgrade

Rollback uses the exact pre-upgrade archive recorded on this host. It rewinds
Kubernetes state and default local-path volume data to that backup. Save any
changes you need from after the backup, including data on external storage,
before proceeding. The current DEEPLOi database, vault, and owner are
preserved. Reconcile application or environment changes made in DEEPLOi after
the checkpoint with the restored Kubernetes state. Complete this rollback before
rotating the cluster credential if you still need the upgrade checkpoint.
Rollback refuses a checkpoint with older credential state because it would
restore revoked token Secrets.

Disable the services and reboot into a cold maintenance window again. Review
and then confirm with the separate `rollback:<sha256>` shown by review.

```sh
sudo python3 -B deploy/full/maintain.py rollback \
  --identity /root/native-recovery.agekey --archive /root/deplj-native.tar.age
sudo python3 -B deploy/full/maintain.py rollback \
  --identity /root/native-recovery.agekey --archive /root/deplj-native.tar.age \
  --confirm 'rollback:REVIEWED_SHA256'
```

Allow space under `/var/lib` for the staged archive, extracted checkpoint, and
restored data. Rollback retains the displaced state and runtime directories
beside their original paths with a `.before-deplj-rollback-*` suffix. After verifying the
managed connection and workload data, review those copies before reclaiming
their disk space. Return the recovery identity to offline storage and remove
the temporary host copy.

The root-owned journal is `/var/lib/deplj-host/native-k3s-transition.json`.
If the upgrade fails after changes begin, inspect `journalctl -u k3s -u deplj`
and use reviewed rollback after a cold shutdown. An interrupted rollback can
be reviewed and confirmed again with the same archive after a cold shutdown.
After upgrading, fresh-host recovery uses the same maintenance-capable bundle
and a backup taken on the installed version.


## Rotate the native k3s credential

Run the rotation from the Full bundle as the installation owner. Keep the
native control plane, host helper, and k3s running. The CLI uses the
control plane on `127.0.0.1:8080`, prompts for the owner password, and selects
the single managed k3s cluster. Use `--cluster CLUSTER_UUID` to select one
explicitly. An authenticated owner can find the ID in `GET /api/clusters`.

```sh
python3 deploy/full/rotate-credential.py --owner OWNER
```

Review the endpoint, service account, and the token Secret to be replaced.
Run the command again with the full `rotate:<sha256>` shown by review.

```sh
python3 deploy/full/rotate-credential.py --owner OWNER \
  --confirm 'rotate:REVIEWED_SHA256'
```

DEEPLOi creates a new token Secret for the existing
`deplj-system/deplj-control-plane` service account, verifies its
authentication and permissions, and proves it can read the native node
before storing it in the encrypted vault. DEEPLOi probes the stored replacement
again before deleting the previous token Secret. Namespace grants continue to
use the same service account. [Kubernetes service account token lifecycle](https://kubernetes.io/docs/reference/access-authn-authz/service-accounts-admin/#manual-secret-management-for-serviceaccounts)

When recovering an older Full backup, rotate the recovered credential before
reopening access to the restored cluster.

After an interruption, rerun review and use the same confirmation for the
pending rotation. A `switched` result means the replacement is stored and
revocation is still pending. Repeating the final confirmation returns the
completed result. The API returns phase and identity information and keeps
token material within the helper and vault. An owner client can use
`GET /api/clusters/CLUSTER_UUID/credential-rotation` to review and send
`POST` to the same endpoint with a CSRF token and
`{"confirmation":"rotate:REVIEWED_SHA256"}` to advance one phase.


## Reviewed repair and uninstall

Use `lifecycle.py` from the Full bundle that matches the installed DEEPLOi and
host helper. For a previous installation, use the bundle overlay described
in [native maintenance](#reviewed-native-k3s-upgrade-and-rollback). These
commands target a registered native single-node SQLite cluster. They run
as root in a cold maintenance window.

Shut down stateful workloads cleanly. Disable and stop the native services
and reboot, following [Create an off-host backup](#create-an-off-host-backup).
If the k3s unit is already missing, disable the two DEEPLOi units and reboot.

### Repair the installed k3s pin

Use a verified native backup from this host at the recorded k3s version.
Review the binary, systemd unit, and configuration against the bundle and
the backup's node identity.

```sh
sudo python3 -B deploy/full/lifecycle.py repair \
  --identity /root/native-recovery.agekey --archive /root/deplj-native.tar.age
```

Run it again with the full `--confirm 'repair:REVIEWED_SHA256'` from review.
The command keeps copies of the changed originals and reinstalls the reviewed
files. It starts k3s, verifies the API, node, and core deployments, then brings
DEEPLOi back. Use **Test connection** on the existing managed destination and
check your workloads. Use [native recovery](#native-backup-and-restore) for
lost or damaged SQLite data or volumes.

### Uninstall native k3s and retain its data

In the same cold maintenance window, create a fresh backup and verify its
SHA-256 off-host. Review the installed paths and their local retention
destinations.

```sh
sudo python3 -B deploy/full/lifecycle.py uninstall \
  --identity /root/native-recovery.agekey --archive /root/deplj-native.tar.age
```

Run it again with the full `--confirm 'uninstall:REVIEWED_SHA256'` from review.
The command retires the native binary, service unit, config, node identity,
and k3s data tree. Keep the reviewed `.deplj-uninstall-*` paths, which include
the datastore and local-path volumes, and the encrypted off-host backup.
DEEPLOi returns with its native destination disconnected and its configuration,
owner, and external destinations intact. External storage and shared host
networking state are kept in place. Recovery uses the reviewed backup on a
clean Full host. [K3s storage and uninstall behavior](https://docs.k3s.io/installation/uninstall)

If either command is interrupted after confirmation, return to a cold
maintenance window, rerun review with the same archive, and use the saved
confirmation. The root-owned
`/var/lib/deplj-host/native-k3s-lifecycle.json` records the reviewed paths
and progress. Return the recovery identity to offline storage when done.


## Enroll a native k3s worker

Run enrollment from the Full bundle that matches the installed DEEPLOi and
host-helper binaries. Enrollment adds scheduling capacity to the existing
managed cluster in **Kubernetes**. Its API and datastore stay on the original
server. Use a separate, clean Linux AMD64 worker with systemd, Python 3 and
`iproute2`. Assign a fixed IPv4 address, use synchronized clocks, and verify
the [K3s networking and firewall requirements](https://docs.k3s.io/installation/requirements#networking).
The nodes need private connectivity to each other's Flannel VXLAN addresses
as well as to the server API. Take an off-host backup before adding workers. Native cold backup, upgrade, rollback, repair, and uninstall cover
single-node installations. They refuse to proceed while enrollment is
pending or a managed worker is registered.

1. On the Full server, review a specific unused worker name and address.
   Check the returned cluster ID, API endpoint, k3s pin, and worker identity.

   ```sh
   sudo python3 -B deploy/full/enroll.py review \
     --node worker-one --address 192.168.1.31 --plan /root/worker-one.plan.json
   ```

2. On the server, confirm with the full `enroll:<sha256>` shown by review.
   Issuing the ticket does not restart k3s. The agent ticket expires after
   20 minutes and authorizes agent bootstrap on the managed cluster.

   ```sh
   sudo python3 -B deploy/full/enroll.py issue \
     --plan /root/worker-one.plan.json --ticket /root/worker-one.join.json \
     --confirm 'enroll:REVIEWED_SHA256'
   ```

3. Transfer the ticket directly to root on the trusted worker over an
   encrypted connection, keeping mode `0600`. Treat it as a bearer credential
   until verification or expiry. Anyone who obtains an active ticket can try
   agent bootstrap, so keep it out of chat, logs, the browser, and backup
   bundles. On the worker, extract the trusted Full bundle and independently
   compare the full review ID with the server operator.

   ```sh
   sudo python3 -B deploy/full/enroll.py join \
     --ticket /root/worker-one.join.json --plan-id 'REVIEWED_SHA256'
   ```

4. When the worker finishes starting, verify from the server.

   ```sh
   sudo python3 -B deploy/full/enroll.py verify --plan /root/worker-one.plan.json
   ```

   Verification checks that the reviewed worker is Ready with its reviewed
   IPv4, pinned kubelet version, and worker role. It records the Kubernetes
   Node UID and revokes bootstrap authentication. The worker's node
   certificates handle later service restarts. Remove both copies of the
   transferred ticket. Keep the non-secret plan for retirement. Use **Refresh**
   on the existing Kubernetes destination and check the new node. Repeat
   review for each additional worker.

If the worker is still starting, check `journalctl -u k3s-agent` on that host
and retry server verification. An interrupted issue or worker install can be
retried with the same plan and still-valid ticket. If no worker registered,
stop any partial worker before cancelling on the server:

```sh
sudo python3 -B deploy/full/enroll.py cancel --plan /root/worker-one.plan.json \
  --confirm 'cancel:REVIEWED_SHA256'
```

If you need to re-enroll after cancellation, start with a clean worker and a
new review. [Bootstrap token lifecycle](https://docs.k3s.io/cli/token#agent-tokens)

## Remove a native k3s worker

Run the removal commands on the Full server using the matching Full bundle.
Use the operator's worker host access for the shutdown step. Keep another
Ready, schedulable node available to receive workloads.

1. Review the worker and confirm its Kubernetes Node UID and workload list.
   Take care of local persistent volumes, static or unmanaged Pods, and Pods
   with node-local data before making a new review. Move any data that must
   remain available to workloads on other nodes.

   ```sh
   sudo python3 -B deploy/full/remove_worker.py review \
     --node worker-one --plan /root/worker-one.remove.json
   ```

2. Use the exact `drain:<sha256>` shown by review. The command cordons the
   worker and asks Kubernetes to evict the reviewed Pods. It honors Pod
   disruption budgets and leaves DaemonSet Pods for shutdown. If Pods are
   still terminating or storage remains attached, run the same command
   until it reports `drained`. Address any deployment or disruption-budget blockers, and review again
   with a new plan file if new Pods appeared. Confirm your applications are
   running on their remaining nodes before shutting the worker down.

   ```sh
   sudo python3 -B deploy/full/remove_worker.py drain \
     --plan /root/worker-one.remove.json --confirm 'drain:REVIEWED_SHA256'
   ```

3. On the worker, disable and stop `k3s-agent.service`, then shut down the
   host to stop any remaining node-local containers. Leave the old agent
   disabled if you boot that host again to recover its files. Reprovision
   it before enrolling it as a new worker.

   ```sh
   sudo systemctl disable --now k3s-agent.service
   sudo systemctl poweroff
   ```

4. Back on the server, use the separate `remove:<sha256>` confirmation.
   Removal checks for a stale heartbeat, a cordoned worker outside Ready,
   and detached storage. It deletes the reviewed Node UID and retires the
   enrollment record. It leaves the worker's files and node-local data on
   the worker. Use **Test connection** in **Kubernetes** to refresh the
   recorded node count before single-node cold maintenance.

   ```sh
   sudo python3 -B deploy/full/remove_worker.py remove \
     --plan /root/worker-one.remove.json --confirm 'remove:REVIEWED_SHA256'
   ```

Retry with the same plan after an interrupted removal. If the operation is
abandoned before shutdown, use your Kubernetes admin kubeconfig to uncordon
the worker after checking it and the workloads are healthy. If you already
removed a worker manually, `enroll.py forget` remains available to retire its
enrollment using the original enrollment plan.

[Kubernetes node drain](https://kubernetes.io/docs/tasks/administer-cluster/safely-drain-node/)

## Run host preflight manually

Build and run the preflight on the intended Linux host:

```sh
cargo build --locked --release --package deplj --bin deplj-host-helper
sudo install -o root -g root -m 0755 target/release/deplj-host-helper /usr/local/libexec/deplj-host-helper
/usr/local/libexec/deplj-host-helper preflight
/usr/local/libexec/deplj-host-helper preflight --json
```

Preflight is safe to run without root. It reads operating-system, cgroup, resource, resolver, command, listener, and known Kubernetes installation state. The report declares `mutating: false`, uses a versioned JSON schema, exits `0` only when every required check passes, exits `2` when the host is not ready, and exits `64` for unsupported arguments.

## Run the preview control plane on the host

`full-preview` is an explicit build target containing both DEEPLOi binaries, the built UI, the host installer and service files, and pinned k3s and kubectl binaries. Export it from the repository checkout:

```sh
docker buildx build --platform linux/amd64 --target full-preview --output type=local,dest=./deploy/lab/artifacts/full-preview-dist .
```

The exported bundle contains `bin`, `artifacts`, `frontend/dist`, and `deploy/full`. Run the bundle installer above or use the manual commands below. The default Docker build target produces DEEPLOi Connect.

`deplj.service` runs the native control plane as the unprivileged `deplj` account. It binds to loopback, owns its SQLite state under `/var/lib/deplj`, and reads the first-run token and vault key as systemd credentials. It can start when either k3s or the helper is unavailable. Install the `deplj` binary and built UI from the same revision as the helper. Manual installations use host Git and kubectl on the service path.

```sh
cargo build --locked --release --package deplj --bin deplj --bin deplj-host-helper
(cd frontend && npm ci && npm run build)
getent group deplj >/dev/null || sudo groupadd --system deplj
id deplj >/dev/null 2>&1 || sudo useradd --system -g deplj -d /var/lib/deplj -s /usr/sbin/nologin deplj
sudo install -o root -g root -m 0755 target/release/deplj /usr/local/bin/deplj
sudo install -d -o root -g root -m 0755 /opt/deplj/frontend/dist /etc/deplj
sudo cp -R frontend/dist/. /opt/deplj/frontend/dist/
sudo install -o root -g root -m 0644 deploy/full/deplj.service /etc/systemd/system/deplj.service
sudo sh -c 'umask 077; test -e /etc/deplj/setup-token || openssl rand -hex 32 > /etc/deplj/setup-token'
sudo sh -c 'umask 077; test -e /etc/deplj/master-key || openssl rand -base64 32 > /etc/deplj/master-key'
sudo systemctl daemon-reload
sudo systemctl enable --now deplj.service
sudo systemctl status deplj.service
```

Set non-secret overrides such as `DEPLJ_PUBLIC_URL` in root-owned `/etc/deplj/deplj.env` when configuring a TLS proxy. Retain the exact master key with encrypted backups. Set the helper's `allowed_uid` to the value returned by `id -u deplj` before enabling the helper.

## Authenticated service boundary

The service listens at the fixed `/run/deplj/host-helper.sock` path and reads
`/etc/deplj/host-helper.json`. Its typed operations cover status, preflight,
native bootstrap and registration, managed namespace grants, and credential
preparation and revocation. The installation owner confirms the reviewed
plan through the control plane. Rotation revocation also requires distinct
credential generations and verified token fingerprints. The protocol
rejects unknown fields and operations, command or argument objects, payloads
over 16 KiB, and versions other than `deplj.host.v1`.

Authentication uses the kernel's Unix peer credentials, not a bearer secret. The root-owned config contains the one numeric UID allowed to call the service. Root is also accepted for recovery. The socket is `0660` and owned by `root:deplj`; group membership grants reachability, while the configured UID remains the authorization decision. If the control plane runs in a container, `allowed_uid` must be the numeric host-kernel UID observed for that container process. User-namespace remapping must be accounted for explicitly.

Install this foundation only after replacing the example UID with the actual unprivileged DEEPLOi worker UID:

```sh
getent group deplj >/dev/null || sudo groupadd --system deplj
sudo install -o root -g root -m 0755 target/release/deplj-host-helper /usr/local/libexec/deplj-host-helper
sudo install -d -o root -g root -m 0755 /etc/deplj
sudo install -o root -g root -m 0640 deploy/full/host-helper.json.example /etc/deplj/host-helper.json
sudoedit /etc/deplj/host-helper.json
sudo install -o root -g root -m 0644 deploy/full/deplj-host-helper.service /etc/systemd/system/deplj-host-helper.service
sudo systemctl daemon-reload
sudo systemctl enable --now deplj-host-helper.service
sudo -u '#991' /usr/local/libexec/deplj-host-helper request status
sudo -u '#991' /usr/local/libexec/deplj-host-helper request preflight
sudo -u '#991' /usr/local/libexec/deplj-host-helper request plan-install deplj-home 192.168.1.30
# Review the returned plan_id and actions before running this separately:
sudo -u '#991' /usr/local/libexec/deplj-host-helper request execute-install deplj-home 192.168.1.30 PLAN_ID install:PLAN_ID
# Use the operation_id returned above only after service bootstrap succeeds:
sudo -u '#991' /usr/local/libexec/deplj-host-helper request verify-install OPERATION_ID PLAN_ID verify:OPERATION_ID:PLAN_ID
```

The two client examples assume the example `allowed_uid` of `991`; replace both with the value you configured.

The install plan validates a lowercase DNS node name and usable IPv4 address, reruns preflight, and returns every intended directory, pinned download, digest, file body/mode/hash, service transition, and acceptance probe. Traefik and ServiceLB are disabled because DEEPLOi keeps public ingress outside the cluster; CoreDNS, local storage, Metrics Server, and network policy remain enabled. `execute-install` repeats that plan and preflight, refuses stale confirmation, journals before action, never replaces existing K3s files, and stops after systemd accepts the start request. Acceptance can be retried while the service activates. `verify-install` resumes only that matching active journal, checks the active service, exact server version and Ready node, then uses an immutable official Kubernetes test-image digest in a disposable namespace to prove scheduling, cluster DNS, local-path persistence across pod replacement, resource metrics, and cleanup. Both responses have `complete: false`; credential and registration stages remain pending. Online upgrade, repair, or uninstall requires its own reviewed typed request, filesystem policy, recovery behavior, and acceptance test; none may be smuggled in as a shell string or generic command runner.

`provision_credentials` is intentionally absent from the diagnostic CLI because its successful response contains the one credential envelope that the control plane must immediately encrypt. An authenticated socket client supplies `credentials:<operation-id>:<plan-id>:<cluster-id>`. The helper creates a dedicated service account, read-only cluster discovery and resource-metrics access, plus application-operator permissions only in `deplj-system`; it proves that node deletion and cross-namespace secret reads are denied. Project namespaces receive only the separately reviewed grant described below rather than implicit cluster-wide administration. The embedded-CA/token kubeconfig is never written by the helper or placed in its journal or logs.

The authenticated control-plane endpoint `POST /api/managed-host/register` is the only supported credential consumer. It requires `register:<operation-id>:<plan-id>:<cluster-id>`, calls the socket directly, validates the returned endpoint/context/auth mode, encrypts the kubeconfig with the existing vault, and zeroizes the plaintext buffer. Registration is crash-safe: the database first holds an `external/not_tested/installing` cluster with encrypted credentials; only after idempotent `complete_registration` closes the host journal does one transaction promote it to `managed/connected/healthy`. A matching retry reuses the encrypted record, while ordinary external edit/disconnect paths reject both partial and completed lifecycle ownership.

The Kubernetes screen exposes the same boundary through **DEEPLOi Full preview**. The control plane proxies only the typed helper operations at `/api/managed-host/status`, `/preflight`, `/plan`, `/execute`, `/verify`, and `/register`. The setup rail keeps the immutable host evidence and pinned plan visible, requires the exact `install:<plan-id>` phrase before mutation, runs the disposable acceptance contract, and registers the encrypted scoped credential only after every probe passes. If the helper socket is unavailable, the dialog explains the boundary and leaves external-cluster connection available.

Managed application namespaces use a second content-addressed contract. `plan_namespace_grant` accepts only a canonical managed-cluster UUID and a dedicated non-system DNS label. `apply_namespace_grant` requires `grant:<cluster-id>:<namespace>:<plan-id>`, refuses to adopt an existing namespace without matching DEEPLOi ownership labels, then applies only a Namespace, namespaced Role, and RoleBinding. Fixed permission probes require deployment, Secret, and PVC writes inside that namespace while requiring namespace deletion to remain denied. The diagnostic CLI cannot invoke the mutating operation.

The control plane records only verified grants in `managed_cluster_namespace_grants`, binds the record to the exact cluster, namespace, plan, manifest digest, and permission evidence, and audits the operator. Both environment placement and application apply fail closed for a managed cluster until the matching grant is applied. A unique database boundary prevents two environments from claiming the same namespace on one cluster. The project UI reuses the same reviewed grant flow when creating an environment or changing its placement; external Kubernetes clusters retain their explicit kubeconfig workflow.

The operation journal writes fixed install stages and pinned artifact identity beneath `/var/lib/deplj-host/operations` using atomic Linux replacement and fsync. The bootstrap persists every transition through service start. A restart recovery can mark active work interrupted; automatic resume/repair is not yet exposed.

The pinned-artifact store streams only the compiled K3s URL through allowlisted GitHub release hosts, caps bytes, verifies SHA-256 before a non-overwriting atomic publication, and rehashes any cached file before reuse. Only the plan-ID-confirmed install operation can trigger that download.

The first targeted installer environment is Ubuntu 24.04 LTS or Debian 12/13 on an x86_64 physical host or full VM with systemd, Linux 6.1 or later, CPU and memory cgroups, at least 2 logical CPU cores, 4 GiB RAM, and 20 GiB available below `/var/lib`. Preflight rejects container environments such as LXC. The host needs enough space and memory for application workloads and recovery data.

The target artifact is pinned in source:

- k3s `v1.37.2+k3s1`
- official Linux amd64 binary URL, not a moving channel or install pipe
- SHA-256 `265b3ee6a3198ef14033c63ef46cbb32370d83795199fb6d1b01f21575eddbda`

Future privileged operations must extend this root-owned service through the allowlisted request model. The web container and general job worker never receive arbitrary command fields, shell text, bearer tokens in process arguments, or direct write access to `/etc/systemd/system`, `/etc/rancher`, or `/var/lib/rancher`. Use **DEEPLOi Connect** for Docker and external Kubernetes.

## Review the recovery topology

Run this from the Full bundle that matches the installed native server, while
its Kubernetes API is healthy.

```sh
sudo python3 -B deploy/full/recovery-topology.py
```

The report matches live node identities and kubelet versions to enrollment
records. It lists persistent volume claims, possible nodes for local storage,
and volumes that need their own storage-provider recovery procedures. For
ambiguous local volume placement, check the volume's affinity and identify
the physical data before deciding which host to back up. The report can
highlight missing, replaced, and untracked nodes, plus pending enrollments
and removals.

Keep a copy of the report with your recovery notes before an outage. It is
an inventory of the current topology. The report does not verify backup
archives or authorize a restore, and managed server-wide recovery and
upgrades with enrolled workers remain outside the single-node workflow.

## Recover worker-local volumes

Use this cold procedure to back up and restore default local-path storage on
an enrolled worker that still has its DEEPLOi enrollment and original k3s pin.
The server must retain the PersistentVolume records and node identity. Back up
any external storage separately. Server-wide recovery and version transitions
still require the single-node maintenance procedure.

Schedule downtime for workloads on that worker. Stop and disable
`k3s-agent.service`, then reboot the worker with the unit disabled. The tool
checks that the agent is cold and refuses custom k3s configuration, nested
mounts, and storage outside the default layout. Use the Full bundle matching
the worker pin. Use a protected `/var/lib` filesystem for temporary recovery
files.

Create a recipients file with the public key for your recovery identity. Back up
each enrolled worker separately and keep the archive, reported checksum, and
private age identity off the host.

```sh
sudo python3 -B deploy/full/worker-storage.py backup \
  --archive /secure/worker-one.tar.age --recipients /secure/recovery.recipients
```

For recovery, compare the archive checksum, and keep the agent disabled.
Move the existing `/var/lib/rancher/k3s/storage` directory aside and preserve
it. Review the archive against the worker's enrollment, node, server, and k3s
binary before applying it.

```sh
sudo python3 -B deploy/full/worker-storage.py restore \
  --archive /secure/worker-one.tar.age --identity /secure/recovery.agekey
sudo python3 -B deploy/full/worker-storage.py restore \
  --archive /secure/worker-one.tar.age --identity /secure/recovery.agekey \
  --confirm 'restore-worker-storage:<reviewed-sha256>'
```

Enable and start the agent after the restore. Verify the node reaches Ready
and that an existing workload can read a known record or file from a restored
volume before discarding the displaced copy.
