# Contributing

Thanks for contributing to DEEPLOi. Bug reports, feature proposals, documentation,
and code changes are welcome.

## Report a bug or propose a change

Search [open issues](https://github.com/archways404/DEEPLOi/issues) first. Add
reproduction details or context to an existing issue when it matches.

- For a bug, select **Report a bug** in the console or use the [bug report form](https://github.com/archways404/DEEPLOi/issues/new?template=bug-report.yml). Include the version, installation method, and the smallest reliable reproduction.
- For a feature, describe the workflow you want to improve and the outcome you need. [Feature request form](https://github.com/archways404/DEEPLOi/issues/new?template=feature-request.yml)
- For documentation, point to the affected page and explain what was unclear or missing. [Documentation feedback form](https://github.com/archways404/DEEPLOi/issues/new?template=documentation.yml)

Issues and pull requests are public. Remove credentials, tokens, private URLs,
and deployment details you cannot share. Use the private channel described in
the [security policy](SECURITY.md) for suspected vulnerabilities.

## Set up your development environment

Fork the repository, clone your fork, and create a topic branch from `dev`.
Install Rust stable, Node.js 24, and Git. The local development guide covers
starting the backend and Vite. Docker Engine and Compose are needed for live
deployment checks. [Local setup and test guide](docs/development.md#run-locally)

Run the checks that cover your change before opening a PR. If a change affects
runtime behavior, verify it on a disposable workload and include the result.
[Development checks](docs/development.md#run-checks) and [Acceptance lab](deploy/lab/README.md)

## Open a pull request

1. Target `archways404/DEEPLOi:dev` and keep the PR focused on one change.
2. Use a [Conventional Commit subject](docs/development.md#write-commit-messages-for-changerawr) for your commits and PR title.
3. Link the related issue and describe what changes for operators. Include test results, relevant screenshots, and upgrade or recovery implications.
4. Update affected documentation and describe any verification that still needs a particular runtime or environment.

Changes to release orchestration must preserve idempotency, immutable release
snapshots, bounded redacted output, and explicit release-state transitions.
Changes to Compose support must stay fail-closed. Add a policy test before
accepting a new authority-bearing field.

Keep credentials, `.env` files, databases, runtime workspaces, and generated
frontend output out of commits.

## Release process

Open feature pull requests into `dev` and promote tested work with a pull request from `dev` to `main`. Use a merge commit for promotion so both branches share the released history. Pull requests run CI. Changes outside documentation also build and smoke-test the container image.

On a `dev` → `main` release PR, fill in the template’s `Release version:` line, for example `Release version: 1.1.0`. Use a new version for each release revision. A lightweight check validates the field whenever the PR description changes. Complete the [release checklist](docs/release-checklist.md) before merging.

After the merge, GitHub Actions reads the version from the PR associated with that merge commit. It stamps the console version and publishes the exact version and `sha-<full commit SHA>` tags. For stable releases it also advances `latest` and `main`, and publishes GitHub release notes for the README version badge. The digest is in the workflow run summary. Other pushes to `main` leave the published image channels alone.

Run **Release image** manually on `dev` to publish a preview tagged with the version in `backend/Cargo.toml` and the workflow run number, such as `1.0.0-dev.42`. A successful build updates the `dev` image tag when its revision still matches the branch tip.

Use `1.1.0-rc.1` for a release candidate. An annotated `vMAJOR.MINOR.PATCH` or `vMAJOR.MINOR.PATCH-rc.N` Git tag is also an entry point for publishing a versioned image. Stable builds update the major/minor image alias. BuildKit includes provenance and an SBOM for each platform.
