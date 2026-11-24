# DEPLj Full host boundary

DEPLj Full is the future host-managed distribution. The current milestone ships only the non-mutating `deplj-host-helper preflight` contract. It does not install, upgrade, repair, or remove k3s yet and must not be presented as a completed installer.

Build and run the preflight on the intended Linux host:

```sh
cargo build --locked --release --package deplj --bin deplj-host-helper
sudo install -o root -g root -m 0755 target/release/deplj-host-helper /usr/local/libexec/deplj-host-helper
/usr/local/libexec/deplj-host-helper preflight
/usr/local/libexec/deplj-host-helper preflight --json
```

Preflight is safe to run without root. It reads operating-system, cgroup, resource, resolver, command, listener, and known Kubernetes installation state. The report declares `mutating: false`, uses a versioned JSON schema, exits `0` only when every required check passes, exits `2` when the host is not ready, and exits `64` for unsupported arguments.

The first supported installer target is Ubuntu 24.04 LTS or Debian 12/13 on x86_64 with systemd, cgroups, at least 2 logical CPU cores, 4 GiB RAM, and 20 GiB available below `/var/lib`. DEPLj intentionally sets a higher RAM/storage floor than the upstream k3s bare minimum because the host must also carry application workloads and recovery data.

The target artifact is pinned in source:

- k3s `v1.37.2+k3s1`
- official Linux amd64 binary URL, not a moving channel or install pipe
- SHA-256 `265b3ee6a3198ef14033c63ef46cbb32370d83795199fb6d1b01f21575eddbda`

Future privileged operations must be added as a separate, root-owned host service with an allowlisted request model. The web container and general job worker must never receive a host root socket, arbitrary command field, shell text, bearer token in process arguments, or direct write access to `/etc/systemd/system`, `/etc/rancher`, or `/var/lib/rancher`. Until that service, enrollment, backup, rollback, and recovery contracts are implemented and accepted, use **DEPLj Connect** for Docker and external Kubernetes.
