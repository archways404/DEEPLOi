# Disposable acceptance lab

This lab creates a separate DEPLj instance, a single-node k3s cluster, Nginx UI, and a seeded application with ingress, services, deployments, a StatefulSet, a ConfigMap, persistent storage, healthy pods, and one deliberately crashing worker. It does not connect to or modify an existing cluster or Nginx UI installation.

## Start

From the repository root in PowerShell:

```powershell
.\deploy\lab\Start-DepljLab.ps1
```

The script generates disposable DEPLj secrets in `.lab.env`, builds the current source, waits for k3s, applies the fixture, and writes two kubeconfigs under `deploy/lab/artifacts/`.

1. Open `http://localhost:8084` and claim DEPLj with the printed setup token.
2. Open Kubernetes, choose **Connect cluster**, and paste `artifacts/kubeconfig-for-deplj.yaml`.
3. Test the connection, then open **Topology**. The `lab-studio` namespace should show the complete request path and the degraded worker.
4. Open `http://localhost:8085` to complete Nginx UI's first-run setup. This is the direct setup/API port; the bundled managed Nginx listener is also published at `http://localhost:8086` after setup. Read its one-time secret with:

   ```powershell
   docker compose -f deploy/lab/compose.yaml exec nginx-ui cat /etc/nginx-ui/.install_secret
   ```

The host kubeconfig uses `https://127.0.0.1:6445` and is available as `artifacts/kubeconfig-for-host.yaml` for direct `kubectl` checks.

## Remove

```powershell
.\deploy\lab\Stop-DepljLab.ps1
```

The stop script targets only the `deplj-acceptance` Compose project and removes its containers, network, and named volumes. Generated `.lab.env` and kubeconfig artifacts remain local so you can audit or reuse them; delete those two ignored paths when you no longer need them.
