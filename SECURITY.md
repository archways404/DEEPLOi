# Security policy

## Supported versions

Security fixes are provided for the latest tagged release. The current 0.0.1 line is a release candidate until the release checklist is complete.

## Reporting a vulnerability

Do not open a public issue for a suspected vulnerability. Use GitHub's private vulnerability reporting for this repository. Include the affected version, deployment model, reproduction steps, impact, and any suggested mitigation. Avoid including live credentials or decrypted secret values.

## Trust boundary

DEPLj is an administrative control plane. Access to the Docker socket is root-equivalent access to the Docker host. Operators must:

- terminate TLS in front of DEPLj and restrict access to trusted users and networks;
- use a unique master key stored separately from the SQLite backup;
- use a separate high-entropy first-run setup token, rotate it after the owner claim, and retain the rotated value securely because startup validates that configuration;
- firewall the managed host-port range;
- verify Nginx UI and VoidAuth capabilities before enabling managed routes;
- review project repositories as trusted build input, even though runtime and Compose authority is constrained;
- keep the host, Docker Engine, and DEPLj image patched.

The project rejects known authority-expanding Compose features and fails closed when an external integration contract is unsupported. See [docs/architecture.md](docs/architecture.md) and [docs/integration-contracts.md](docs/integration-contracts.md) for the detailed boundary.
