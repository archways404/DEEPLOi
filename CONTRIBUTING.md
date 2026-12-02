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

Open feature pull requests into `dev` and promote tested work with a pull request from `dev` to `main`. Use a merge commit for promotion so both branches share the released history. Pull requests and pushes to `dev` run CI, including a container smoke test.

After a push to `main`, GitHub Actions verifies the code and publishes an image tagged `sha-<full commit SHA>`. It advances the `main` image tag after verifying both architectures for the current branch head. The image digest is in the workflow run summary.

Complete the [release checklist](docs/release-checklist.md) before creating an annotated `vMAJOR.MINOR.PATCH` tag from the selected commit on `main`. For a release candidate, use `vMAJOR.MINOR.PATCH-rc.N`. The workflow publishes the exact version and also updates the major/minor alias for stable versions. BuildKit includes provenance and an SBOM for each platform.
