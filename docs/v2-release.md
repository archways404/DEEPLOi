# DEEPLOi 2.0.0 release preparation

DEEPLOi 2.0.0 covers Connect and the bundled Docker and single-node k3s stack. DEEPLOi Full remains a [separate preview](deplj-full.md). See the [changelog](../CHANGELOG.md) for user-facing changes and the [1.0.0 checklist](v1-release-checklist.md) for historical evidence.

## Upgrade an existing installation

1. Save a consistent SQLite snapshot, its matching master key, the current image digest, and the stack configuration. Preserve remote Docker contexts, registry authentication, and any separate runtime credentials. Back up workload data through the storage or database provider.
2. If you run dedicated k3s projects, take a recent encrypted backup off the host and verify both its archive and manifest. Retain the age key and each project’s pinned k3s image. Use the [fresh-host recovery runbook](off-host-recovery.md) to rehearse recovery.
3. Keep the existing Compose project, named volumes, public URL, and master key. Set `DEPLJ_IMAGE` to the exact candidate or stable digest and redeploy. In Portainer, enable image re-pulling if you use a floating tag.
4. Sign in, check **Settings → Readiness and recovery**, confirm Docker and Kubernetes connections, and verify a representative deployment and its variables. Check backup schedules and the age identity on bundled installations.
5. If you need to return to the previous DEEPLOi build, recover the pre-upgrade SQLite snapshot and its master key with the previous image. Project k3s upgrades have a separate reviewed rollback in the project panel.

See [installation and operations](self-hosting.md) for stack and update settings.

## Evidence before the release candidate

- Fresh-host recovery was rehearsed on December 2, 2026, using a backup made from `7c6902a` and restored with the node-address fix at `12572ae`. The recovery image was locally built for Linux ARM64 as `sha256:e2fbf0668d448b30c0de6978a3f5431009f1103c624ec8221fa2ac80cfdc0495`. The project used k3s `v1.37.2+k3s1`.
- Three scheduled backups were sent to an S3-compatible lab service with retention set to two. The oldest complete pair was pruned. An upload failure appeared under **Issues** and preserved the local encrypted copy. The chosen archive and manifest were fetched through authenticated S3 reads after the source stack and its data volumes were removed.
- The replacement Debian 13 ARM64 VM used Docker Engine 29.10.1 and Compose v5.8.1. It started with empty Docker volumes on a different bridge subnet. DEEPLOi replaced the stale node address and waited for a fresh kubelet heartbeat. Only the DEEPLOi SQLite snapshot, its key, the age identity, and the recovered S3 archive and manifest were used to restore data. The original owner signed in, the stored encrypted cluster credential reconnected, and a real pod read its pre-loss data from the recovered persistent volume.
- The published `1.0.0` image migrated to the current development build on Linux ARM64. The original owner could sign in and the database and worker were ready. The Rust suite, frontend suite, Connect and demo smoke tests, Compose renders, and release version tests also passed.
- The release review found a yanked `pin-project-lite` release and deprecated Docker security option syntax. Recheck both fixes in the candidate. The Rust audit still reports two unmaintained dependencies with no fixed upgrade. [chrono](https://rustsec.org/advisories/RUSTSEC-2026-0543) and [unsafe-libyaml](https://rustsec.org/advisories/RUSTSEC-2024-0449)

## Candidate gates

- [ ] Publish an exact `2.0.0-rc.1` image and record the commit, Linux AMD64 and ARM64 image digests, and combined GHCR manifest digest.
- [ ] On both candidate architectures, verify fresh owner setup, migration from the published `1.0.0` image, and live Docker, Compose, and Kubernetes deployments. Confirm project, branch, and environment variable precedence and preservation of existing releases.
- [ ] Repeat the clean-host recovery on a different subnet and verify the reviewed k3s upgrade and rollback on a published candidate. Record the provider, backup retention and alert evidence, the restore point, and the workload data check.
- [ ] Verify a Portainer Business Edition webhook redeploy with a reviewed exact image and a healthy returning installation. Check the manual Compose and Portainer update instructions as well.
- [ ] If the release advertises automatic Kubernetes scaling, test sustained load, scale-down to the configured minimum, and metrics loss against a live cluster.
- [ ] Review dependency audit results, demo write protection, and the installation, migration, and recovery guides against the release build.

## Publish

A `dev` → `main` release PR uses one `Release version: 2.0.0-rc.1` line in its body. The workflow publishes the exact candidate tag to GHCR. Prereleases leave the stable image channel in place. The workflow can also build from an explicit `v2.0.0-rc.1` Git tag.

After the candidate gates pass, record the results and finalize the changelog on `dev`. Use `Release version: 2.0.0` for the stable release PR, review the final diff and digests, and publish the release notes from the changelog. The main release workflow verifies the final build before advancing `:latest` and `:main`. [Release workflow](../.github/workflows/release.yml)
