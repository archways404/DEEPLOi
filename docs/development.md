# Develop and test DEEPLOi

The control plane is Rust and SQLite. The console uses React and Vite. See the [architecture](architecture.md) and [contributor guide](../CONTRIBUTING.md).

## Run locally

Install Rust stable, Node.js 24, and Git. Docker Engine and the Compose plugin are required for real Docker deployments and the acceptance lab.

```sh
cp .env.example .env
```

Set a unique `DEPLJ_SETUP_TOKEN` of at least 24 characters in `.env`, then start the backend.

```sh
npm --prefix frontend ci
npm --prefix frontend run build
cargo run --package deplj --bin deplj
```

Open [localhost:8080](http://localhost:8080) to claim the local installation. With default local settings, the database lives at `data/deplj.db` and a local key is created at `data/master.key` if no key is configured.

For frontend work, keep the backend running and run `npm --prefix frontend run dev` in another terminal. Vite proxies API and health requests to the backend.

## Public demo

Run the demo stack locally to test the guest experience with sample data, or deploy it behind a reverse proxy for public visitors. The demo guide covers both setups and the simulated actions you can exercise. [Public demo guide](public-demo.md)

## Run checks

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix frontend run lint
npm --prefix frontend test
npm --prefix frontend run build
(cd frontend && npx playwright install chromium && npm run test:e2e)
```

Run `bash deploy/smoke-connect-image.sh IMAGE` to check a local or published image through the Portainer stack. It creates a disposable installation, claims the owner, recreates the container, and verifies that the owner still exists. Maintainers can run `pwsh -File deploy/Verify-ImmutableImages.ps1` to check the Compose image inputs and release settings.

Run `bash deploy/smoke-public-demo.sh IMAGE` to verify guest access, sample data, and rejection of deployment and credential requests in the public demo.

The [acceptance lab](../deploy/lab/README.md) runs isolated workload and integration checks. The [2.0.0 release checklist](v2-release.md) records the evidence required for the next candidate.

## Write commit messages for Changerawr

DEEPLOi uses Changerawr's GitHub integration to draft release changelogs.
Changerawr reads GitHub commit messages and uses the commit type to categorize
changes. Its **Content Preferences** control which types appear in the draft.
[Changerawr commit parsing and filters](https://github.com/Supernova3339/changerawr/blob/6ad2085e10fef07881ca594d69c7b33dd222f384/lib/services/github/client.ts#L489-L650)

Use a Conventional Commit subject for each focused change. Name the behavior
an operator sees and use the scope to identify the affected area.

```text
feat(k3s): add encrypted off-host recovery
fix(previews): show when a new commit needs review
docs(portainer): clarify first-run environment variables
```

For a squash merge, check that the final squash commit subject keeps the
prefix and describes the change. Use the same convention in feature PR titles
so they can serve as squash subjects. For a merge commit, the individual commit
subjects still describe the changes. Use `!` or a `BREAKING CHANGE:` footer
when operators must change an existing setup or workflow.

When preparing a release, review the generated draft against the changes since
the previous release tag. Keep the release PR's `Release version:` field for the
DEEPLOi publishing workflow.

## Skip CI for a documentation-only commit

For a pull request that changes only `docs/` or the root README, changelog, contributor guide, security policy, or TODO, CI skips the Docker image build and both image smoke tests. Backend and frontend checks still run. A pull request that also changes code, configuration, or workflow files still builds the image.

For a one-off edit limited to documentation, add `[skip ci]` to the commit message.

```sh
git commit -m "docs: update the setup guide [skip ci]"
```

On a direct push to `main`, this also skips the Docker image publication for that push. On a pull request, use a normal commit message when CI checks are required for merging. Skipping the workflow can leave those checks pending. [GitHub Actions skip rules](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/skip-workflow-runs)

## Dependabot updates

Scheduled version-update pull requests are paused for Cargo, npm, GitHub Actions, and Docker by setting `open-pull-requests-limit: 0` in the [Dependabot configuration](../.github/dependabot.yml). The setting takes effect on the default branch. To resume scheduled updates for an ecosystem, set its limit to a positive number. GitHub manages Dependabot security updates separately in the repository's Advanced Security settings. [Dependabot version update settings](https://docs.github.com/en/code-security/how-tos/secure-your-supply-chain/secure-your-dependencies/configure-version-updates)

### Share a changelog entry

Expand an entry in the console and use its **Permalink**. The link opens that
release's notes directly after sign-in, even after it ages out of the recent list.
