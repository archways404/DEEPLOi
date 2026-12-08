# Kubernetes connection security and ownership

DEEPLOi Connect treats clusters you add through **Connect cluster** as externally owned. The workload engine is Kubernetes across distributions. The connection record stores the observed or operator-selected distribution, such as `k3s`, `rke2`, `microk8s`, `eks`, or `generic`. The separate [DEEPLOi Full preview](deplj-full.md) uses a managed-host registration flow.

The initial connection form records an operator-selected hint. **Test connection** then reads the Kubernetes server version and, when authorized, bounded node metadata. Strong k3s, RKE2, k0s, MicroK8s, Talos, EKS, AKS, and GKE signals replace the hint. If no strong signal exists, DEEPLOi preserves a non-generic operator selection as unverified or reports `generic` with unknown confidence. The connection capability record exposes the classification source and whether node inventory was authorized; it does not persist arbitrary node labels or operating-system metadata.

## Accepted kubeconfigs

A connection must select a named context and an HTTPS API server. When the form leaves the context blank, DEEPLOi uses `current-context`. The selected user must contain exactly one embedded authentication method:

- `token`, including a deliberately issued service-account token; or
- both `client-certificate-data` and `client-key-data`.

The configuration is limited to 512 KiB, parsed as YAML, validated before encryption, and validated again after decryption immediately before every `kubectl` execution. The API server, context, and authentication mode are derived from the validated document rather than accepted as parallel operator claims.

DEEPLOi rejects kubeconfigs containing:

- `exec` or legacy `auth-provider` credential plugins;
- `tokenFile`, `client-certificate`, or `client-key` file references;
- username/password basic authentication;
- `proxy-url`;
- `insecure-skip-tls-verify: true`;
- a non-HTTPS or missing API server; or
- partial or multiple authentication methods.

This is an intentional control-plane boundary. A kubeconfig is not merely data to `kubectl`: executable credential plugins can run local programs under the DEEPLOi service account, while file references can read service-host paths. Cloud-specific authentication belongs in a future reviewed integration with explicit credentials and capabilities, not in uploaded YAML.

## Secret handling

Accepted kubeconfigs use the existing XChaCha20-Poly1305 vault path. The plaintext is never returned by the API. For a command, DEEPLOi decrypts into a uniquely named runtime file, sets mode `0600` on Unix, invokes `kubectl` with the selected context, and removes the file after the process returns. Logs and audit details record only the authentication mode and connection metadata.

## Disconnect is not destroy

**Disconnect cluster** has one narrow meaning:

1. refuse the operation while a DEEPLOi application apply is queued or running;
2. remove the cluster row and DEEPLOi's application inventory for that connection;
3. remove the encrypted kubeconfig secret; and
4. write an audit event with `cluster_destroyed=false` and `external_resources_changed=false`.

The operation does not invoke `kubectl` and does not delete namespaces, workloads, services, volumes, nodes, or the external cluster. A future managed-cluster destruction workflow must be a separate, explicitly reviewed operation with its own backup, data-retention, authorization, and confirmation contract.

## Evidence

- Backend tests accept embedded token and certificate credentials and reject executable, file-backed, insecure, ambiguous, and unknown-context configurations.
- Every `kubectl` path revalidates stored plaintext before materializing it.
- Database tests prove disconnect cascades only DEEPLOi bookkeeping and encrypted connection material, and prove active applies block disconnect.
- Browser tests prove the connection payload is classified as external Kubernetes, the endpoint is derived rather than separately posted, and the destructive confirmation states that workloads remain running.
