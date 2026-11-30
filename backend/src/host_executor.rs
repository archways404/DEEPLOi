use std::net::Ipv4Addr;

#[cfg(unix)]
use std::io::Read;
#[cfg(any(unix, test))]
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

#[cfg(unix)]
use std::time::Duration;

#[cfg(any(unix, test))]
use anyhow::Context;
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use sha2::{Digest, Sha256};

use crate::host_journal::OperationJournal;
#[cfg(unix)]
use crate::{
    host_artifact::{ARTIFACT_DIRECTORY, ArtifactStore},
    host_install::{
        InstallPlanInput, K3S_BINARY, K3S_CONFIG, K3S_CONFIG_DIRECTORY, K3S_DATA_DIRECTORY,
        K3S_SERVICE, plan_install, render_k3s_config, render_k3s_service,
    },
    host_journal::{FailureCode, JournalStore, OPERATION_JOURNAL_DIRECTORY},
    host_preflight::{HostPreflightReport, K3S_AMD64_SHA256},
};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExecuteInstallInput {
    pub node_name: String,
    pub advertise_address: Ipv4Addr,
    pub plan_id: String,
    pub confirmation: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallBootstrapResult {
    pub operation_id: String,
    pub plan_id: String,
    pub phase: &'static str,
    pub complete: bool,
    pub journal: OperationJournal,
}

pub async fn execute_install_bootstrap(
    input: ExecuteInstallInput,
) -> Result<InstallBootstrapResult> {
    validate_confirmation(&input)?;
    #[cfg(not(unix))]
    {
        bail!("managed host installation is supported only on Linux")
    }
    #[cfg(unix)]
    {
        execute_linux(input).await
    }
}

#[cfg(unix)]
async fn execute_linux(input: ExecuteInstallInput) -> Result<InstallBootstrapResult> {
    let plan_input = InstallPlanInput {
        node_name: input.node_name,
        advertise_address: input.advertise_address,
    };
    let plan = plan_install(plan_input.clone(), HostPreflightReport::collect())
        .map_err(anyhow::Error::msg)?;
    if plan.plan_id != input.plan_id {
        bail!("the reviewed plan is stale; request and confirm a new install plan");
    }
    if !plan.ready {
        bail!("host preflight is no longer ready; no installation changes were made");
    }

    let journals = JournalStore::open(OPERATION_JOURNAL_DIRECTORY)?;
    let mut journal = journals.create_install(&plan.plan_id)?;

    run_stage(
        &journals,
        &mut journal,
        "preflight",
        FailureCode::PreflightChanged,
        || Ok(()),
    )?;

    start_expected(&journals, &mut journal, "download")?;
    let artifacts = ArtifactStore::open(ARTIFACT_DIRECTORY)?;
    if let Err(error) = artifacts.download_pinned_k3s().await {
        journals.fail_current(&mut journal, FailureCode::ArtifactDownload)?;
        return Err(error.context("download pinned k3s artifact"));
    }
    journals.complete_current(&mut journal)?;

    start_expected(&journals, &mut journal, "digest")?;
    let artifact = match artifacts.validate_pinned_k3s().await {
        Ok(artifact) => artifact,
        Err(error) => {
            journals.fail_current(&mut journal, FailureCode::ArtifactDigest)?;
            return Err(error.context("revalidate pinned k3s artifact"));
        }
    };
    journals.complete_current(&mut journal)?;

    run_stage(
        &journals,
        &mut journal,
        "binary",
        FailureCode::Filesystem,
        || publish_verified_binary(Path::new(&artifact.path), Path::new(K3S_BINARY)),
    )?;

    run_stage(
        &journals,
        &mut journal,
        "configuration",
        FailureCode::Filesystem,
        || {
            ensure_directory(Path::new(K3S_CONFIG_DIRECTORY), 0o700)?;
            ensure_directory(Path::new(K3S_DATA_DIRECTORY), 0o700)?;
            publish_bytes(
                Path::new(K3S_CONFIG),
                render_k3s_config(&plan_input).as_bytes(),
                0o600,
            )
        },
    )?;

    start_expected(&journals, &mut journal, "service")?;
    if let Err(error) = publish_bytes(
        Path::new(K3S_SERVICE),
        render_k3s_service().as_bytes(),
        0o644,
    ) {
        journals.fail_current(&mut journal, FailureCode::Filesystem)?;
        return Err(error.context("publish k3s systemd unit"));
    }
    if let Err(error) = start_k3s_service().await {
        journals.fail_current(&mut journal, FailureCode::ServiceStart)?;
        return Err(error);
    }
    journals.complete_current(&mut journal)?;

    Ok(InstallBootstrapResult {
        operation_id: journal.operation_id.clone(),
        plan_id: journal.plan_id.clone(),
        phase: "service_start_queued",
        complete: false,
        journal,
    })
}

fn validate_confirmation(input: &ExecuteInstallInput) -> Result<()> {
    if input.plan_id.len() != 64
        || !input
            .plan_id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        bail!("plan_id must be a lowercase SHA-256 digest");
    }
    let expected = format!("install:{}", input.plan_id);
    if !constant_time_eq::constant_time_eq(input.confirmation.as_bytes(), expected.as_bytes()) {
        bail!("confirmation must exactly match install:<reviewed-plan-id>");
    }
    Ok(())
}

#[cfg(unix)]
fn start_expected(
    store: &JournalStore,
    journal: &mut OperationJournal,
    expected: &str,
) -> Result<()> {
    let actual = store.start_next(journal)?;
    if actual != expected {
        bail!("operation journal expected stage {expected}, found {actual}");
    }
    Ok(())
}

#[cfg(unix)]
fn run_stage(
    store: &JournalStore,
    journal: &mut OperationJournal,
    expected: &str,
    failure: FailureCode,
    action: impl FnOnce() -> Result<()>,
) -> Result<()> {
    start_expected(store, journal, expected)?;
    if let Err(error) = action() {
        store.fail_current(journal, failure)?;
        return Err(error);
    }
    store.complete_current(journal)
}

#[cfg(unix)]
fn ensure_directory(path: &Path, mode: u32) -> Result<()> {
    if path.exists() {
        let metadata = fs::symlink_metadata(path).context("inspect install directory")?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            bail!("{} must be a real directory", path.display());
        }
    } else {
        fs::create_dir_all(path).with_context(|| format!("create {}", path.display()))?;
    }
    set_mode(path, mode)
}

#[cfg(unix)]
fn publish_verified_binary(source: &Path, destination: &Path) -> Result<()> {
    let mut source_file = fs::File::open(source).context("open verified k3s artifact")?;
    let mut bytes = Vec::new();
    source_file
        .read_to_end(&mut bytes)
        .context("read verified k3s artifact")?;
    let observed = hex::encode(Sha256::digest(&bytes));
    if !constant_time_eq::constant_time_eq(observed.as_bytes(), K3S_AMD64_SHA256.as_bytes()) {
        bail!("verified artifact changed before binary installation");
    }
    publish_bytes(destination, &bytes, 0o755)
}

#[cfg(any(unix, test))]
fn publish_bytes(destination: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    if destination.exists() {
        bail!("refusing to replace existing {}", destination.display());
    }
    let parent = destination
        .parent()
        .context("install destination has no parent")?;
    let metadata = fs::symlink_metadata(parent).context("inspect install destination parent")?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        bail!("install destination parent must be a real directory");
    }
    let temporary = parent.join(format!(
        ".deplj-install-{}.tmp",
        uuid::Uuid::now_v7().as_simple()
    ));
    let result = (|| -> Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(mode);
        }
        let mut file = options
            .open(&temporary)
            .context("create install staging file")?;
        file.write_all(bytes)
            .context("write install staging file")?;
        file.sync_all().context("sync install staging file")?;
        drop(file);
        set_mode(&temporary, mode)?;
        publish_staged_file(&temporary, destination)?;
        sync_directory(parent)?;
        Ok(())
    })();
    let _ = fs::remove_file(&temporary);
    result
}

#[cfg(unix)]
fn publish_staged_file(temporary: &Path, destination: &Path) -> Result<()> {
    fs::hard_link(temporary, destination).context("publish install file without overwrite")
}

#[cfg(all(not(unix), test))]
fn publish_staged_file(temporary: &Path, destination: &Path) -> Result<()> {
    fs::rename(temporary, destination).context("publish install file in test environment")
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> Result<()> {
    fs::File::open(path)?
        .sync_all()
        .context("sync install directory")
}

#[cfg(all(not(unix), test))]
fn sync_directory(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .with_context(|| format!("set permissions on {}", path.display()))
}

#[cfg(all(not(unix), test))]
fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
async fn start_k3s_service() -> Result<()> {
    for arguments in [
        &["daemon-reload"][..],
        &["enable", "k3s.service"][..],
        &["--no-block", "start", "k3s.service"][..],
    ] {
        let status = tokio::time::timeout(
            Duration::from_secs(180),
            tokio::process::Command::new("/usr/bin/systemctl")
                .args(arguments)
                .kill_on_drop(true)
                .status(),
        )
        .await
        .context("systemctl operation timed out")?
        .context("start fixed systemctl operation")?;
        if !status.success() {
            bail!("systemctl {} failed", arguments.join(" "));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(plan_id: &str) -> ExecuteInstallInput {
        ExecuteInstallInput {
            node_name: "deplj-home".into(),
            advertise_address: "192.168.1.30".parse().unwrap(),
            plan_id: plan_id.into(),
            confirmation: format!("install:{plan_id}"),
        }
    }

    #[test]
    fn confirmation_is_exactly_bound_to_the_reviewed_plan() {
        let digest = "a".repeat(64);
        assert!(validate_confirmation(&input(&digest)).is_ok());
        let mut wrong = input(&digest);
        wrong.confirmation = format!("install:{}", "b".repeat(64));
        assert!(validate_confirmation(&wrong).is_err());
        assert!(validate_confirmation(&input("not-a-plan")).is_err());
    }

    #[test]
    fn atomic_publish_never_replaces_an_existing_file() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("config");
        publish_bytes(&destination, b"first", 0o600).unwrap();
        assert!(publish_bytes(&destination, b"second", 0o600).is_err());
        assert_eq!(fs::read(destination).unwrap(), b"first");
    }

    #[test]
    fn publish_rejects_a_symlink_parent() {
        let directory = tempfile::tempdir().unwrap();
        let real = directory.path().join("real");
        fs::create_dir(&real).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&real, directory.path().join("linked")).unwrap();
            assert!(publish_bytes(&directory.path().join("linked/file"), b"x", 0o600).is_err());
        }
    }
}
