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

On a `dev` → `main` release PR, fill in the template’s `Release version:` line, for example `Release version: 1.1.0`. Use a new version for each release revision. A lightweight check validates the field whenever the PR description changes. Complete the [release checklist](docs/release-checklist.md) before merging.

After the merge, GitHub Actions reads the version from the PR associated with that merge commit. It stamps the console version and publishes the exact version and `sha-<full commit SHA>` tags. For stable releases it also advances `latest` and `main`, and publishes GitHub release notes for the README version badge. The digest is in the workflow run summary. Other pushes to `main` leave the published image channels alone.

A push to `dev` builds a preview tagged with the version in `backend/Cargo.toml` and the workflow run number, such as `1.0.0-dev.42`. The `dev` tag follows successful builds at the tip of `dev`. Bump the Cargo version when the development target changes.

Use `1.1.0-rc.1` for a release candidate. An annotated `vMAJOR.MINOR.PATCH` or `vMAJOR.MINOR.PATCH-rc.N` Git tag is also an entry point for publishing a versioned image. Stable builds update the major/minor image alias. BuildKit includes provenance and an SBOM for each platform.
