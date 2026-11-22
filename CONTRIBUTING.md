# Contributing

## Development checks

Use Rust stable, Node.js 24, Git, Docker Engine, and the Docker Compose plugin.

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
Set-Location frontend
npm ci
npm run lint
npm test
npm run build
```

Changes to release orchestration must preserve idempotency, immutable release snapshots, bounded redacted output, and explicit release-state transitions. Changes to Compose support must stay fail-closed: add a policy test before accepting a new authority-bearing field.

Do not commit credentials, master keys, `.env` files, databases, runtime workspaces, or generated frontend output. Use conventional, focused commits and describe operator-visible behavior and recovery implications in the pull request.

## Release process

Complete [docs/release-checklist.md](docs/release-checklist.md), update `CHANGELOG.md`, and create an annotated `vMAJOR.MINOR.PATCH` tag. CI publishes only tagged images and emits registry provenance plus an SBOM through BuildKit attestations.
