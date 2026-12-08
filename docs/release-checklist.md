# Release checklist

Start with the candidate commit on `dev`. In the `dev` → `main` pull request,
fill in `Release version:` and summarize the changes operators will see.
The release workflow publishes the version from that field after merge.
Read the [development guide](development.md) for branch and changelog conventions.

## Before merging

- [ ] Record the candidate commit, scope, and passing backend, frontend,
  browser, and image checks. Resolve regressions from the previous release.
- [ ] On a clean Docker Standalone host, deploy with the documented Portainer
  or Compose settings. Claim the owner and run **Try a sample app** through
  readiness and promotion. Fetch the endpoint shown on the release.
- [ ] Upgrade a copy of the previous stable installation with its original
  data volume and master key. Check that the owner, deployment history,
  variables, and one saved credential still work. Confirm active workloads
  survive the control-plane restart.
- [ ] Recover the control plane from an encrypted off-host copy into a new
  volume. Sign in, verify the expected data, and inspect a retained workload.
  If the release changes k3s storage, also restore a PVC and read a known
  marker from a new pod. [Control-plane recovery](control-plane-recovery.md)
  and [Local k3s recovery](local-k3s-recovery.md).
- [ ] For deployment changes, run the affected live gates. For OCI promotion,
  verify matching platform manifests on source and target and a rejected
  mismatch before the target starts. For public Kubernetes previews, run
  the HTTPS gate below.
- [ ] Update `CHANGELOG.md` and the guides that changed. Record the setup,
  version, and outcome of each live gate in the release PR. Mark follow-up
  checks explicitly.

Use disposable data and destinations. To publish a development image, open
**Actions → Release image → Run workflow**, select `dev`, and record the
exact development tag and digest. A local build can provide pre-merge evidence
when the development image has not been published.

### Public HTTPS preview gate

Use a disposable Local k3s installation, a test repository with a trusted
same-repository PR, and a delegated DNS zone pointing at your test ingress.
Configure the ingress class, cert-manager ClusterIssuer, and exact preview
source using the [HTTPS setup guide](deploying-applications.md#share-https-preview-links).

1. Send the signed GitHub PR event. Verify the review is pinned to the PR
   head commit, apply it, and wait for the public URL on the preview.
2. From a separate client on the public network, resolve the returned hostname
   and fetch it using ordinary system trust. Check that the response contains
   the fixture content. Save the hostname, certificate issuer and expiry, and
   the HTTP result. For example, with `PREVIEW_URL` set to the URL from DEEPLOi:

   ```sh
   curl --fail --show-error --max-time 20 "$PREVIEW_URL"
   ```

3. Close the PR or wait for expiry. Verify the preview row, namespace,
   ingress, and certificate are gone and the HTTPS URL stops serving the
   fixture. Record GitHub Checks delivery if the test uses that integration.

A private-CA run can prove ingress, certificate readiness, and cleanup locally.
Record public DNS and public certificate validation separately.

## After publishing

- [ ] Verify the GitHub release version and published OCI index digest.
  Confirm the manifest includes Linux AMD64 and ARM64, and `:latest` points
  to the intended stable build in both `ghcr.io/archways404/deeploi` and
  `ghcr.io/archways404/deplj`.
- [ ] Pull the exact stable tag on a clean host. Repeat owner claim, the sample
  deploy, and the affected live checks. Record the exact digest tested.
- [ ] Update the public demo from the stable image and check the simulated
  sample walkthrough. Publish the release summary in Changerawr when ready.

### Set up or retry the renamed GHCR package

The **Release image** workflow mirrors the current stable release after publishing it to the original package. To copy an existing stable release, select **Run workflow** on a branch containing the mirror job (`dev` or `main`) and enable **Copy the published stable image to deeploi without rebuilding**.

On the first run, open the new `deeploi` container package’s settings and set its visibility to **Public**. GHCR creates packages as private by default. From a host with no GHCR credentials, inspect or pull `ghcr.io/archways404/deeploi:latest` and check its digest against `ghcr.io/archways404/deplj:latest` before using the new name in public stacks.

Historical evidence lives in the [v1.0.0 checklist](v1-release-checklist.md)
and [v2.0.0 release guide](v2-release.md).
