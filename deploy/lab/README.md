# Disposable acceptance lab

This lab creates a separate DEPLj instance, a mutually authenticated Docker-in-Docker daemon, a private OCI registry, a single-node k3s cluster, Nginx UI, and a seeded application with ingress, services, deployments, a StatefulSet, a ConfigMap, persistent storage, healthy pods, and one deliberately crashing worker. It does not connect to or modify an existing cluster or Nginx UI installation. Every published lab port binds to host loopback only.

## Start

From the repository root in PowerShell:

```powershell
.\deploy\lab\Start-DepljLab.ps1
```

The script generates disposable DEPLj secrets in `.lab.env`, builds the current source, waits for the separate Docker daemon and k3s, creates a persistent mTLS Docker context inside the lab control plane, applies the Kubernetes fixture, and writes two kubeconfigs under `deploy/lab/artifacts/`.

1. Open `http://localhost:8084` and claim DEPLj with the printed setup token.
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

The browser gate writes ignored review screenshots to `frontend/test-results/live-kubernetes-ui/`. It verifies the seeded Ingress → Service → Deployment → Pod request path, pod-level ConfigMap and PVC dependencies, discovered application inventory, the deliberately degraded worker, and direct navigation from the central issue queue to the affected resource.

The verifier first rejects missing and incorrect setup claims, accepts the out-of-band token once, and proves it is absent from bootstrap, audit data, browser storage, and control-plane logs. It then builds four labeled revisions of the non-root fixture on the separate Linux daemon, pushes them to the private lab registry, and imports only immutable digests into DEPLj. It places the environment on the `deplj-lab-remote` context, injects a real runtime secret, waits for readiness and automatic promotion, and proves that live logs replace the secret with `[REDACTED]`. It prepares a deliberately unready release, restarts the control plane while its worker lease is active, then verifies that the replacement worker reclaims the durable job without creating a second runtime or deployment. The same restart gate also checks liveness, readiness, Settings diagnostics, active deployment ownership, live logs, capacity, and remote metrics. It then performs a health-gated rollback, retention pruning, queued and in-flight cancellation, failed-readiness cleanup, leased-port reuse, and full project cleanup. Finally, it downloads an online SQLite snapshot, copies it into a fresh named volume, boots a second control plane with the exact master key, restores the owner and integration records, and forces the restored encrypted credential through a real decryption path. The temporary database and restore volume are removed after verification. The gate finishes only when no DEPLj-managed container remains on the remote daemon and the Docker CLI default context is still `default`. Neither the daemon nor registry publishes a host port. Docker copies the disposable mTLS client key into the lab's `deplj_docker_config` volume; treat that volume as secret-bearing while the lab exists. The stop script removes it with the other named lab volumes.

The separate daemon and k3s use privileged containers because they run nested kernel-facing infrastructure. Use this lab only as disposable local acceptance infrastructure; never copy those privileges to the DEPLj application container.

## Remove

```powershell
.\deploy\lab\Stop-DepljLab.ps1
```

The stop script targets only the `deplj-acceptance` Compose project and removes its control plane, nested daemon, registry, cluster, proxy, network, and named volumes. Generated `.lab.env` and kubeconfig artifacts remain local so you can audit or reuse them; delete those two ignored paths when you no longer need them.
