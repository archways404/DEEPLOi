# Security policy

## Supported versions

Security fixes are provided for the latest tagged release. Version 1.0.0 is the first production-ready line governed by the release checklist.

## Reporting a vulnerability

Do not open a public issue for a suspected vulnerability. Use GitHub's private vulnerability reporting for this repository. Include the affected version, deployment model, reproduction steps, impact, and any suggested mitigation. Avoid including live credentials or decrypted secret values.

## Trust boundary

DEEPLOi is an administrative control plane. Access to the Docker socket is root-equivalent access to the Docker host. Operators must:

- terminate TLS in front of DEEPLOi and restrict access to trusted users and networks;
- use a unique master key stored separately from the SQLite backup;
- use a separate high-entropy first-run setup token, rotate it after the owner claim, and retain the rotated value securely because startup validates that configuration;
- firewall the managed host-port range;
- verify Nginx UI and VoidAuth capabilities before enabling managed routes;
- require VoidAuth `v1.19.2` or newer for ProxyAuth deployments; earlier releases are outside the supported baseline;
- review project repositories as trusted build input, even though runtime and Compose authority is constrained;
- keep the host, Docker Engine, and DEEPLOi image patched.

The Settings trust-boundary declaration is an audited release gate, not a firewall scanner. DEEPLOi verifies that its configured public origin is HTTPS, while the owner remains responsible for truthfully confirming proxy/network restriction, managed-port firewalling, Docker authority isolation, and protection of context keys and registry credentials. Clear a confirmation immediately when the surrounding host configuration changes.

GitHub PATs are decrypted only for the source command, injected through transient Git configuration environment variables, and never written to the checkout's local configuration. DEEPLOi redacts the raw token, its HTTP Basic payload, and the complete authorization header from command output. Remove unused integrations from the GUI to delete their encrypted credential after all project and managed-resource references are detached.

Remote standalone destinations must use pre-provisioned SSH or mutual-TLS Docker contexts. The persisted Docker configuration volume is secret-bearing: Docker copies mutual-TLS client keys into its context store and may retain registry authentication in `config.json`. Encrypt and access-control its backups like the master key, exclude it from normal diagnostics and support bundles, restrict credentials to the control-plane identity, and never expose an unauthenticated Docker TCP endpoint. Back up separately mounted SSH or TLS material under the same controls. The disposable acceptance lab's privileged nested Docker daemon and k3s node are test infrastructure only; the DEEPLOi service itself remains unprivileged, the Docker daemon and registry publish no host port, and every other lab port binds to loopback only.

The observability boundary is intentionally metadata-only. Request telemetry stores method, normalized path, response status, duration, and timestamp in a bounded in-memory ring; it does not capture headers, cookies, bodies, or query values. Runtime console output is bounded and redacted before it reaches the API. Operators should still treat the console as sensitive administrative data and restrict it behind the same TLS and network controls as the rest of DEEPLOi.

The project rejects known authority-expanding Compose features and fails closed when an external integration contract is unsupported. See [docs/architecture.md](docs/architecture.md) and [docs/integration-contracts.md](docs/integration-contracts.md) for the detailed boundary.
