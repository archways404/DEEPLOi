# Kubernetes connection security and ownership

DEPLj treats every cluster connected through the current UI and API as an **external** ownership boundary. `kubernetes` is the workload engine; `distribution` records the observed or operator-selected distribution such as `k3s`, `rke2`, `microk8s`, `eks`, or `generic`. This avoids turning each distribution into a different deployment model and leaves a distinct lifecycle contract for a future DEPLj-managed cluster installer.

The initial connection form records an operator-selected hint. **Test connection** then reads the Kubernetes server version and, when authorized, bounded node metadata. Strong k3s, RKE2, k0s, MicroK8s, Talos, EKS, AKS, and GKE signals replace the hint. If no strong signal exists, DEPLj preserves a non-generic operator selection as unverified or reports `generic` with unknown confidence. The connection capability record exposes the classification source and whether node inventory was authorized; it does not persist arbitrary node labels or operating-system metadata.

## Accepted kubeconfigs

A connection must select a named context and an HTTPS API server. When the form leaves the context blank, DEPLj uses `current-context`. The selected user must contain exactly one embedded authentication method:

- `token`, including a deliberately issued service-account token; or
- both `client-certificate-data` and `client-key-data`.

The configuration is limited to 512 KiB, parsed as YAML, validated before encryption, and validated again after decryption immediately before every `kubectl` execution. The API server, context, and authentication mode are derived from the validated document rather than accepted as parallel operator claims.

DEPLj rejects kubeconfigs containing:

- `exec` or legacy `auth-provider` credential plugins;
- `tokenFile`, `client-certificate`, or `client-key` file references;
- username/password basic authentication;
- `proxy-url`;
- `insecure-skip-tls-verify: true`;
- a non-HTTPS or missing API server; or
- partial or multiple authentication methods.

This is an intentional control-plane boundary. A kubeconfig is not merely data to `kubectl`: executable credential plugins can run local programs under the DEPLj service account, while file references can read service-host paths. Cloud-specific authentication belongs in a future reviewed integration with explicit credentials and capabilities, not in uploaded YAML.

## Secret handling

Accepted kubeconfigs use the existing XChaCha20-Poly1305 vault path. The plaintext is never returned by the API. For a command, DEPLj decrypts into a uniquely named runtime file, sets mode `0600` on Unix, invokes `kubectl` with the selected context, and removes the file after the process returns. Logs and audit details record only the authentication mode and connection metadata.

## Disconnect is not destroy

**Disconnect cluster** has one narrow meaning:

1. refuse the operation while a DEPLj application apply is queued or running;
2. remove the cluster row and DEPLj's application inventory for that connection;
3. remove the encrypted kubeconfig secret; and
4. write an audit event with `cluster_destroyed=false` and `external_resources_changed=false`.

The operation does not invoke `kubectl` and does not delete namespaces, workloads, services, volumes, nodes, or the external cluster. A future managed-cluster destruction workflow must be a separate, explicitly reviewed operation with its own backup, data-retention, authorization, and confirmation contract.

## Evidence

- Backend tests accept embedded token and certificate credentials and reject executable, file-backed, insecure, ambiguous, and unknown-context configurations.
- Every `kubectl` path revalidates stored plaintext before materializing it.
- Database tests prove disconnect cascades only DEPLj bookkeeping and encrypted connection material, and prove active applies block disconnect.
- Browser tests prove the connection payload is classified as external Kubernetes, the endpoint is derived rather than separately posted, and the destructive confirmation states that workloads remain running.
