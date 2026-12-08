# Disposable acceptance lab

This lab creates a separate DEEPLOi instance, a mutually authenticated Docker-in-Docker daemon, a private OCI registry, a single-node k3s cluster, Nginx UI, and a seeded application with ingress, services, deployments, a StatefulSet, a ConfigMap, persistent storage, healthy pods, and one deliberately crashing worker. It does not connect to or modify an existing cluster or Nginx UI installation. Every published lab port binds to host loopback only.

## Start

From the repository root in PowerShell:

```powershell
.\deploy\lab\Start-DepljLab.ps1
```

The script generates disposable DEEPLOi secrets in `.lab.env`, builds the current source, waits for the separate Docker daemon and k3s, creates a persistent mTLS Docker context inside the lab control plane, applies the Kubernetes fixture, and writes two kubeconfigs under `deploy/lab/artifacts/`.

1. Open `http://localhost:8084` and claim DEEPLOi with the printed setup token.
2. Open Kubernetes, choose **Connect cluster**, and paste `artifacts/kubeconfig-for-deplj.yaml`.
3. Test the connection, then open **Topology**. The `lab-studio` namespace should show the complete request path and the degraded worker.
4. Open `http://localhost:8085` to complete Nginx UI's first-run setup. This is the direct setup/API port; the bundled managed Nginx listener is also published at `http://localhost:8086` after setup. Read its one-time secret with:

   ```powershell
   docker compose -f deploy/lab/compose.yaml exec nginx-ui cat /etc/nginx-ui/.install_secret
   ```

The host kubeconfig uses `https://127.0.0.1:6445` and is available as `artifacts/kubeconfig-for-host.yaml` for direct `kubectl` checks.

## Separate Docker daemon acceptance

After the lab is ready, run:

```powershell
.\deploy\lab\Invoke-RemoteDockerAcceptance.ps1
```

After connecting `artifacts/kubeconfig-for-deplj.yaml` as described above, verify the live application inventory, topology relationships, issue recovery link, keyboard interactions, and 320 px reflow:

```powershell
Set-Location frontend
npm run test:acceptance:kubernetes-ui
```

Run the guided deployment gate from the same directory with `npm run test:acceptance:guided-kubernetes`. It adds a temporary Connect connection to the lab, proves the missing-namespace error, deploys a digest-pinned non-root HTTP container, and checks Kubernetes field ownership. It disconnects the temporary connection and verifies that the workload still runs before removing its own namespace. For a native loopback control plane, set `DEPLJ_GUIDED_K3S_ADDRESS` to the lab's published k3s address.

The guided gate also changes the running component from one to two fixed replicas through the planner. With Metrics Server healthy, set `DEPLJ_GUIDED_HPA=1` to exercise a memory-only autoscaler and verify it raises the workload to three ready replicas.

Also set `DEPLJ_GUIDED_HPA_SCALE_DOWN=1` to raise the memory utilization target while keeping the replica bounds fixed and verify that the controller returns to two ready replicas. Allow at least five minutes for Kubernetes' stabilization window.

To prove the public Git/Dockerfile path against the separate Linux daemon, run from the repository root:

```powershell
.\deploy\lab\Invoke-PublicDockerfileAcceptance.ps1
```

The source gate clones an anonymously accessible MIT-licensed health endpoint at the pinned commit recorded in the script, checks out that exact SHA, builds its Dockerfile, injects a deterministic build-only marker, and requires that successful BuildKit output contain `[REDACTED]` rather than the marker value. It then verifies health-gated promotion and the recorded HTTP readiness result before deleting the project and all owned runtime resources. Failed runs also attempt cleanup; the next run removes any earlier fixture project before starting.

To exercise the full Compose policy and runtime path, run:

```powershell
.\deploy\lab\Invoke-ComposeAcceptance.ps1
```

The wrapper turns the mounted fixture into a deterministic temporary Git repository, rewrites only its synthetic GitHub identity inside the disposable control plane, and supplies the exact commit SHA to the normal release API. It first proves 16 unsafe Compose variants fail before any routed service is leased. It then builds and promotes the two-service application, verifies HTTP readiness, discovers both Compose containers for separate terminal streams, proves runtime secrets are visibly redacted, deletes the project, and removes the temporary Git rewrite and repository.

To prove signed GitHub push handling and release idempotency, run:

```powershell
.\deploy\lab\Invoke-GitHubWebhookAcceptance.ps1
```

The webhook gate creates push and manual environments around the pinned public Dockerfile fixture. It sends fresh signed deliveries directly to the unauthenticated webhook boundary, rejects incorrect HMACs, repository substitution, and malformed revisions, then proves manual and unmatched branches are ignored. The same valid push is delivered concurrently under two delivery IDs, retried with the original delivery ID, and delivered again after promotion; the database-backed environment/commit/source-configuration identity remains one release. The gate waits for health-gated promotion, verifies that the webhook secret is absent from release events, runtime logs, and audit evidence, and deletes the project.

To exercise the pinned Nginx UI managed-ingress contract, run:

```powershell
.\deploy\lab\Invoke-NginxUiContractAcceptance.ps1
```

The wrapper starts a separate profile-scoped Nginx UI `v3.0.3` container with fresh anonymous volumes, establishes its documented `sites-enabled` prerequisite, signs in through the encrypted login flow, and creates a short-lived `api:write` token. The gate then builds a disposable application and proves connection probing, dry-run rendering, create/update, Nginx validation and reload, live HTTP routing, owner-conflict refusal, forced-file drift repair, managed route deletion, credential non-disclosure, and project cleanup. The contract container and its anonymous volumes are removed in the wrapper's `finally` path.

To prove the fail-closed VoidAuth `v1.19.2` fallback, run:

```powershell
.\deploy\lab\Invoke-VoidAuthFallbackAcceptance.ps1
```

The gate creates a disposable protected route with duplicate and padded groups, verifies the normalized policy and durable `manual_action_required` contract, rejects preview and reconciliation before any ingress write, confirms release readiness is blocked, reloads the real route UI, checks the 320 px layout for page overflow, removes the route through the destructive confirmation flow, and deletes the project. Review screenshots are written to the ignored `frontend/test-results/live-voidauth-fallback/` directory.

To exercise the host trust-boundary gate, run:

```powershell
.\deploy\lab\Invoke-SecurityBoundaryAcceptance.ps1
```

The lab intentionally advertises an HTTP loopback origin. The gate confirms all four operational controls through the real Settings UI, proves the declaration persists and is attributed to the owner, then verifies that automatic TLS evidence still keeps release readiness blocked. It also checks the 320 px layout, captures ignored screenshots under `frontend/test-results/live-security-boundary/`, and restores the previous declaration.

To run the real private-GitHub lifecycle without placing its PAT in an argument or file:

```powershell
$env:DEPLJ_ACCEPTANCE_GITHUB_TOKEN = Read-Host -MaskInput 'Private GitHub token'
.\deploy\lab\Invoke-PrivateGitHubAcceptance.ps1
```

The gate targets `archways404/homelab-demo-app` at a full immutable SHA, stores the PAT through DEEPLOi's encrypted integration path, deploys the private source to the separate mTLS Docker daemon, and checks checkout Git config, process arguments, control-plane logs, API/audit evidence, deployment logs, and browser storage for disclosure. Its `finally` path deletes both the project and integration; the wrapper also clears the token environment variable.

### Verify device sign-in against a published image

Deploy a disposable [one-service Portainer stack](../portainer/compose.yaml) on a
clean Linux Docker host with a published GHCR **digest** that contains device
sign-in. Claim the first owner and leave the workspace empty. On the Docker
host, install the frontend test dependencies and Chromium, then run in an
interactive terminal.

```bash
export DEPLJ_ACCEPTANCE_GITHUB_AUTH=device
export DEPLJ_ACCEPTANCE_PUBLISHED_IMAGE='ghcr.io/archways404/deplj@sha256:<index-digest>'
export DEPLJ_ACCEPTANCE_BASE_URL='http://127.0.0.1:8080'
export DEPLJ_ACCEPTANCE_CONTROL_PLANE='deplj-lab-deplj-1'
export DEPLJ_ACCEPTANCE_USERNAME='acceptance-owner'
read -r -s DEPLJ_ACCEPTANCE_PASSWORD
export DEPLJ_ACCEPTANCE_PASSWORD
npm --prefix frontend run test:acceptance:private-github
unset DEPLJ_ACCEPTANCE_PASSWORD
```

Authorize the one-time code with a GitHub account that can read the private
fixture `archways404/homelab-demo-app`. The gate checks the running image
against the digest, deploys to the local Docker engine by default, restarts
DEEPLOi, checks that the original deployment and GitHub connection survive, and
deploys the same immutable commit to a new environment. The disposable source
and connection are removed on exit. This mode does not take a PAT.

The browser gate writes ignored review screenshots to `frontend/test-results/live-kubernetes-ui/`. It verifies the seeded Ingress → Service → Deployment → Pod request path, pod-level ConfigMap and PVC dependencies, discovered application inventory, the deliberately degraded worker, and direct navigation from the central issue queue to the affected resource.

The verifier first rejects missing and incorrect setup claims, accepts the out-of-band token once, and proves it is absent from bootstrap, audit data, browser storage, and control-plane logs. It then builds four labeled revisions of the non-root fixture on the separate Linux daemon, pushes them to the private lab registry, and imports only immutable digests into DEEPLOi. It places the environment on the `deplj-lab-remote` context, injects a real runtime secret, waits for readiness and automatic promotion, and proves that live logs replace the secret with `[REDACTED]`. It prepares a deliberately unready release, restarts the control plane while its worker lease is active, then verifies that the replacement worker reclaims the durable job without creating a second runtime or deployment. The same restart gate also checks liveness, readiness, Settings diagnostics, active deployment ownership, live logs, capacity, and remote metrics. It then performs a health-gated rollback, retention pruning, queued and in-flight cancellation, failed-readiness cleanup, leased-port reuse, and full project cleanup. Finally, it downloads an online SQLite snapshot, copies it into a fresh named volume, boots a second control plane with the exact master key, restores the owner and integration records, and forces the restored encrypted credential through a real decryption path. The temporary database and restore volume are removed after verification. The gate finishes only when no DEEPLOi-managed container remains on the remote daemon and the Docker CLI default context is still `default`. Neither the daemon nor registry publishes a host port. Docker copies the disposable mTLS client key into the lab's `deplj_docker_config` volume; treat that volume as secret-bearing while the lab exists. The stop script removes it with the other named lab volumes.

Successful external commands persist both stdout and stderr as separate bounded, redacted events. This matters for BuildKit and similar tools that send normal progress to stderr; their successful output is available in DEEPLOi's terminal without weakening secret handling.

The separate daemon and k3s use privileged containers because they run nested kernel-facing infrastructure. Use this lab only as disposable local acceptance infrastructure; never copy those privileges to the DEEPLOi application container.

### Kubernetes branch reviews

Run `npm run test:acceptance:kubernetes-branch-reviews` from `frontend/` against a fresh loopback control plane and a dedicated k3s container labeled `dev.deplj.purpose=release-acceptance`. The check creates a local Git repository with distinct Production and Development manifests. It configures a webhook through the browser, sends signed pushes, reviews both commits, and verifies live variable values and Secret references in the assigned namespaces. It deletes the test namespaces when finished.

Set `DEPLJ_ACCEPTANCE_BASE_URL`, `DEPLJ_BRANCH_SETUP_TOKEN_FILE`, `DEPLJ_BRANCH_K3S_CONTAINER`, and `DEPLJ_BRANCH_K3S_ADDRESS` for the disposable lab. Set `DEPLJ_BRANCH_FIXTURE` to a dedicated empty directory visible locally. Give only the disposable DEEPLOi process a separate `GIT_CONFIG_GLOBAL` with `protocol.file.allow=always` and a URL rewrite from `https://github.com/deplj-acceptance/kubernetes-branch-fixture.git` to that directory's `file://` URL. If DEEPLOi runs in a container, mount the fixture directory and use its container path in the Git configuration.

### Full preview bootstrap on disposable Linux

After installing the version-matched Full preview services and claiming the test owner on a disposable supported Linux host, run `verify_full_bootstrap.py` there. It takes the owner password from a private file and connects to the loopback control plane.

```sh
python3 deploy/lab/verify_full_bootstrap.py --owner lab-owner --password-file /run/user/1000/deplj-lab-password --node-name deplj-lab --advertise-address 192.168.1.30
```

The first run prints the current install plan. Review its actions and pass `--confirm-plan PLAN_ID` on a second run of the same command to execute it. The runner checks host preflight, verifies k3s scheduling, networking, storage, and metrics through the typed helper, and tests the encrypted credential after registration. An unsupported host exits before preparing or executing an install.

### Full preview service restart gate

After the native Full bootstrap has registered a healthy cluster on a
disposable supported Linux host, record its cluster ID and run on that host:

```sh
sudo python3 deploy/lab/verify_full_bootstrap.py \
  --owner acceptance-owner --password-file /path/to/private-password-file \
  --check-restarts CLUSTER_ID
```

The check restarts DEEPLOi, verifies that the owner session and stored cluster
credential survive, then stops k3s and checks that DEEPLOi remains available.
It starts k3s again even if a check fails and verifies the existing managed
registration reconnects. Record this result separately from fresh-host
backup recovery and credential rotation.

### Native backup recovery on a replacement host

Use two disposable supported AMD64 VMs. On the source, complete the Full
bootstrap, record the managed cluster ID, and write a marker to a
`local-path` PVC. Follow the [native recovery guide](../full/README.md#native-backup-and-restore)
to export an encrypted backup and retain the original bundle off-host.

Shut down the source and restore on the other VM with the same advertise
address. Record the replacement's distinct machine identity. Verify the
original owner can sign in, the same managed cluster ID reconnects through
**Test connection**, and a newly started Pod can read the original marker.
Compare the marker SHA-256 on both hosts. Check that the restore review
leaves services and configuration absent, and that corrupted archives and
incorrect confirmations fail before installation starts.

Run the archive-boundary tests with `python3 -B deploy/lab/test_full_recovery.py`.


### Native k3s upgrade and rollback

Use a disposable AMD64 Full host with a registered managed cluster. Write a
marker to a `local-path` PVC, take the cold pre-upgrade backup, and follow the
[reviewed native maintenance guide](../full/README.md#reviewed-native-k3s-upgrade-and-rollback).

After upgrading, verify the original owner, managed cluster ID and scoped
connection. Restart the workload and read the original marker. Write a
second marker before cold rollback. Verify the previous k3s version and
original marker after rollback, and check the retained directory for the
post-upgrade marker.

Run the plan and interruption tests with
`python3 -B deploy/lab/test_full_maintenance.py`.


### Native k3s credential rotation

On a disposable native Full host, copy `verify_native_rotation.py` and
`verify_full_bootstrap.py` into the same directory. Run it against the
previously registered native cluster.

```sh
sudo python3 -B verify_native_rotation.py --owner acceptance-owner \
  --password-file /path/to/private-password-file --cluster CLUSTER_UUID
```

The check grants a disposable namespace, interrupts rotation before
preparation and after the vault switch, and verifies that the old token
continues to work until revocation. It performs two rotations to cover
the original token and a rotated token. Both prior tokens must eventually
be rejected, and the final token must still have namespace access.


### Native k3s repair and uninstall

Use a disposable AMD64 Full host with a registered native cluster. Write a
marker to a `local-path` PVC, create and verify a cold backup, then remove
the native k3s unit and damage the binary and config. Follow the
[reviewed repair guide](../full/README.md#repair-the-installed-k3s-pin).
Interrupt the test after the first file repair and verify the same review
resumes. Check the original owner, managed connection, and marker from a
restarted Pod.

Create a new cold backup and follow the
[reviewed uninstall guide](../full/README.md#uninstall-native-k3s-and-retain-its-data).
Verify the k3s unit and original paths are absent, the retained PVC still
contains its marker, and DEEPLOi still serves the owner and external
destination records. Run the filesystem tests with
`python3 -B deploy/lab/test_full_lifecycle.py`.


## Remove

```powershell
.\deploy\lab\Stop-DepljLab.ps1
```

The stop script targets only the `deplj-acceptance` Compose project and removes its control plane, nested daemon, registry, cluster, proxy, network, and named volumes. Generated `.lab.env` and kubeconfig artifacts remain local so you can audit or reuse them; delete those two ignored paths when you no longer need them.

### Deployment approvals on disposable workloads

Run against the image built from the revision you want to verify.

```sh
docker build --tag deplj:approval-acceptance .
npm --prefix frontend ci
npm --prefix frontend run test:acceptance:deployment-approvals
```

The runner creates a uniquely named Compose project with a loopback control
plane, a dedicated Docker daemon, and a disposable single-node k3s cluster.
It checks that a rejected Docker promotion stays held after a control-plane
restart, then verifies a reachable workload after fresh approval. It also
checks Kubernetes rejection and expiry while queued before applying a fresh
approved plan and observing its ready replica. Fixture timestamps and job
delays are written only to the disposable control-plane database.

With the default receiver, the test verifies the two rejection alerts in
delivery history. To require a successful HTTP acknowledgment too, set
`DEPLJ_ACCEPTANCE_WEBHOOK_URL` to an HTTPS fixture receiver you control and
that accepts the generic webhook payload. The test tears down its own stack
and volumes. Set `DEPLJ_ACCEPTANCE_KEEP_FAILED=1` to preserve a failed stack
for inspection. Set `DEPLJ_ACCEPTANCE_IMAGE` to test a different local image
or a release image you have already pulled.

### Live Kubernetes autoscaling

Build the image as above, then run `npm --prefix frontend run test:acceptance:kubernetes-autoscaling`.
The gate creates a separate k3s stack, deploys two independently autoscaled
components, and drives CPU load in only one component. It waits for the
configured scale-down stabilization window after removing the load. It then
stops Metrics Server inside the disposable cluster, checks DEEPLOi's degraded
capabilities, and restores Metrics Server.

### Native Full autoscaling

Run this gate as root on a disposable native Full Linux host with a registered
managed cluster. It creates a unique namespace, drives CPU load on a single
workload, temporarily scales Metrics Server to zero, restores the configured
replica count and deletes the test namespace. Keep the owner password in a
private file on the lab host.

```sh
python3 deploy/lab/verify_full_autoscaling.py --confirm-disposable \
  --owner acceptance-owner --password-file /root/deplj-acceptance-password \
  --cluster-id <managed-cluster-id>
```
