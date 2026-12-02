# Develop and test DEPLj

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

The [acceptance lab](../deploy/lab/README.md) runs isolated workload and integration checks. The [release checklist](release-checklist.md) records the evidence required for a release candidate.
