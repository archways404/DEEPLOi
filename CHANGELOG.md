# Changelog

All notable changes are documented here. DEPLj uses semantic versioning once a tag is published.

## 0.0.1 - Unreleased

### Added

- Single-host GitHub-to-Docker deployment control plane with immutable release snapshots.
- Dockerfile, strict Compose, and generated command build strategies.
- Health-gated candidate promotion, retained rollback, and retention pruning.
- Out-of-band first-run installation claim, owner authentication, CSRF protection, encrypted secrets, audit events, and bounded redacted job output.
- Projects, environments, routes, integrations, deployments, activity, and readiness workflows in the operator console.
- Portainer and Docker Compose installation definitions, CI, tagged GHCR publishing, and provenance/SBOM generation.

### Security

- Compose and runtime isolation policy blocks privileged containers, host namespaces and binds, Docker API sockets, unsafe drivers, direct published ports, mutable external images, and unbounded resources.
- GitHub repository identity, public origins, integration URLs, runtime names, and generated container inputs are validated before use.

### Known limitations

- Nginx UI and VoidAuth mutations remain fail-closed until their installed versions pass the documented integration contracts.
- The Linux Docker acceptance matrix must be completed before this release candidate is called production-ready.
