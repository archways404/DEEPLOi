use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::host_preflight::{K3S_AMD64_SHA256, K3S_VERSION};

pub const OPERATION_JOURNAL_DIRECTORY: &str = "/var/lib/deplj-host/operations";
const MAX_JOURNAL_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationJournal {
    pub schema_version: u8,
    pub operation_id: String,
    pub operation: OperationKind,
    pub plan_id: String,
    pub status: OperationStatus,
    pub artifact: JournalArtifact,
    pub stages: Vec<OperationStage>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    Install,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationStatus {
    Planned,
    Running,
    Interrupted,
    Failed,
    Succeeded,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalArtifact {
    pub distribution: String,
    pub version: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationStage {
    pub id: String,
    pub label: String,
    pub status: StageStatus,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub failure_code: Option<FailureCode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageStatus {
    Pending,
    Running,
    Interrupted,
    Failed,
    Succeeded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCode {
    PreflightChanged,
    ArtifactDownload,
    ArtifactDigest,
    Filesystem,
    ServiceStart,
    AcceptanceProbe,
    ProcessInterrupted,
}

pub struct JournalStore {
    root: PathBuf,
}

impl JournalStore {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root).context("create operation journal directory")?;
        let metadata =
            fs::symlink_metadata(&root).context("inspect operation journal directory")?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            bail!("operation journal root must be a real directory");
        }
        Ok(Self { root })
    }

    pub fn create_install(&self, plan_id: &str) -> Result<OperationJournal> {
        validate_digest(plan_id, "plan_id")?;
        let now = Utc::now().to_rfc3339();
        let journal = OperationJournal {
            schema_version: 1,
            operation_id: Uuid::now_v7().to_string(),
            operation: OperationKind::Install,
            plan_id: plan_id.into(),
            status: OperationStatus::Planned,
            artifact: JournalArtifact {
                distribution: "k3s".into(),
                version: K3S_VERSION.into(),
                sha256: K3S_AMD64_SHA256.into(),
            },
            stages: install_stages(),
            created_at: now.clone(),
            updated_at: now,
        };
        self.save_new(&journal)?;
        Ok(journal)
    }

    pub fn load(&self, operation_id: &str) -> Result<OperationJournal> {
        let path = self.journal_path(operation_id)?;
        let metadata = fs::symlink_metadata(&path).context("inspect operation journal")?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            bail!("operation journal must be a regular file");
        }
        if metadata.len() > MAX_JOURNAL_BYTES {
            bail!("operation journal exceeds the size limit");
        }
        let journal: OperationJournal =
            serde_json::from_slice(&fs::read(path).context("read operation journal")?)
                .context("parse operation journal")?;
        validate_journal(&journal, operation_id)?;
        Ok(journal)
    }

    pub fn start_next(&self, journal: &mut OperationJournal) -> Result<String> {
        validate_journal(journal, &journal.operation_id)?;
        if !matches!(
            journal.status,
            OperationStatus::Planned | OperationStatus::Running
        ) {
            bail!("operation cannot advance from {:?}", journal.status);
        }
        if journal
            .stages
            .iter()
            .any(|stage| stage.status == StageStatus::Running)
        {
            bail!("the current stage must finish before another starts");
        }
        let stage = journal
            .stages
            .iter_mut()
            .find(|stage| stage.status == StageStatus::Pending)
            .context("no pending operation stage remains")?;
        let now = Utc::now().to_rfc3339();
        stage.status = StageStatus::Running;
        stage.started_at = Some(now.clone());
        journal.status = OperationStatus::Running;
        journal.updated_at = now;
        let id = stage.id.clone();
        self.save(journal)?;
        Ok(id)
    }

    pub fn complete_current(&self, journal: &mut OperationJournal) -> Result<()> {
        let stage = current_stage_mut(journal)?;
        let now = Utc::now().to_rfc3339();
        stage.status = StageStatus::Succeeded;
        stage.finished_at = Some(now.clone());
        if journal
            .stages
            .iter()
            .all(|stage| stage.status == StageStatus::Succeeded)
        {
            journal.status = OperationStatus::Succeeded;
        }
        journal.updated_at = now;
        self.save(journal)
    }

    pub fn fail_current(&self, journal: &mut OperationJournal, code: FailureCode) -> Result<()> {
        let stage = current_stage_mut(journal)?;
        let now = Utc::now().to_rfc3339();
        stage.status = StageStatus::Failed;
        stage.failure_code = Some(code);
        stage.finished_at = Some(now.clone());
        journal.status = OperationStatus::Failed;
        journal.updated_at = now;
        self.save(journal)
    }

    pub fn mark_succeeded(&self, journal: &mut OperationJournal) -> Result<()> {
        if journal
            .stages
            .iter()
            .any(|stage| stage.status != StageStatus::Succeeded)
        {
            bail!("every operation stage must succeed before completion");
        }
        journal.status = OperationStatus::Succeeded;
        journal.updated_at = Utc::now().to_rfc3339();
        self.save(journal)
    }

    pub fn recover_interrupted(&self, operation_id: &str) -> Result<OperationJournal> {
        let mut journal = self.load(operation_id)?;
        if journal.status == OperationStatus::Running {
            if let Some(stage) = journal
                .stages
                .iter_mut()
                .find(|stage| stage.status == StageStatus::Running)
            {
                stage.status = StageStatus::Interrupted;
                stage.failure_code = Some(FailureCode::ProcessInterrupted);
                stage.finished_at = Some(Utc::now().to_rfc3339());
            }
            journal.status = OperationStatus::Interrupted;
            journal.updated_at = Utc::now().to_rfc3339();
            self.save(&journal)?;
        }
        Ok(journal)
    }

    fn save_new(&self, journal: &OperationJournal) -> Result<()> {
        let path = self.journal_path(&journal.operation_id)?;
        if path.exists() {
            bail!("operation journal already exists");
        }
        self.write_atomic(journal, &path)
    }

    fn save(&self, journal: &OperationJournal) -> Result<()> {
        validate_journal(journal, &journal.operation_id)?;
        let path = self.journal_path(&journal.operation_id)?;
        if !path.is_file() {
            bail!("operation journal must exist before it can advance");
        }
        self.write_atomic(journal, &path)
    }

    fn write_atomic(&self, journal: &OperationJournal, path: &Path) -> Result<()> {
        let encoded = serde_json::to_vec_pretty(journal).context("serialize operation journal")?;
        if encoded.len() as u64 > MAX_JOURNAL_BYTES {
            bail!("operation journal exceeds the size limit");
        }
        let temporary = self
            .root
            .join(format!(".{}.tmp", Uuid::now_v7().as_simple()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temporary)
            .context("create temporary operation journal")?;
        file.write_all(&encoded)
            .context("write temporary operation journal")?;
        file.sync_all()
            .context("sync temporary operation journal")?;
        drop(file);

        #[cfg(not(unix))]
        if path.exists() {
            fs::remove_file(path).context("replace operation journal on this platform")?;
        }
        fs::rename(&temporary, path).context("atomically publish operation journal")?;
        sync_directory(&self.root)?;
        Ok(())
    }

    fn journal_path(&self, operation_id: &str) -> Result<PathBuf> {
        let parsed = Uuid::parse_str(operation_id).context("operation_id must be a UUID")?;
        if parsed.to_string() != operation_id {
            bail!("operation_id must use canonical UUID formatting");
        }
        Ok(self.root.join(format!("{operation_id}.json")))
    }
}

fn current_stage_mut(journal: &mut OperationJournal) -> Result<&mut OperationStage> {
    journal
        .stages
        .iter_mut()
        .find(|stage| stage.status == StageStatus::Running)
        .context("operation has no running stage")
}

fn validate_journal(journal: &OperationJournal, expected_id: &str) -> Result<()> {
    if journal.schema_version != 1 || journal.operation_id != expected_id {
        bail!("operation journal identity or schema is invalid");
    }
    validate_digest(&journal.plan_id, "plan_id")?;
    validate_digest(&journal.artifact.sha256, "artifact sha256")?;
    if journal.artifact.version != K3S_VERSION
        || journal.artifact.sha256 != K3S_AMD64_SHA256
        || journal.artifact.distribution != "k3s"
    {
        bail!("operation journal artifact does not match the compiled target");
    }
    if journal.stages.len() != install_stages().len() {
        bail!("operation journal stage set is incomplete");
    }
    for (actual, expected) in journal.stages.iter().zip(install_stages()) {
        if actual.id != expected.id || actual.label != expected.label {
            bail!("operation journal stage identity is invalid");
        }
    }
    validate_state(journal)?;
    Ok(())
}

fn validate_state(journal: &OperationJournal) -> Result<()> {
    let first_incomplete = journal
        .stages
        .iter()
        .position(|stage| stage.status != StageStatus::Succeeded);
    if let Some(index) = first_incomplete
        && journal.stages[index + 1..]
            .iter()
            .any(|stage| stage.status != StageStatus::Pending)
    {
        bail!("operation journal stages are not sequential");
    }
    for stage in &journal.stages {
        let metadata_valid = match stage.status {
            StageStatus::Pending => {
                stage.started_at.is_none()
                    && stage.finished_at.is_none()
                    && stage.failure_code.is_none()
            }
            StageStatus::Running => {
                stage.started_at.is_some()
                    && stage.finished_at.is_none()
                    && stage.failure_code.is_none()
            }
            StageStatus::Succeeded => {
                stage.started_at.is_some()
                    && stage.finished_at.is_some()
                    && stage.failure_code.is_none()
            }
            StageStatus::Interrupted => {
                stage.started_at.is_some()
                    && stage.finished_at.is_some()
                    && stage.failure_code == Some(FailureCode::ProcessInterrupted)
            }
            StageStatus::Failed => {
                stage.started_at.is_some()
                    && stage.finished_at.is_some()
                    && stage.failure_code.is_some()
                    && stage.failure_code != Some(FailureCode::ProcessInterrupted)
            }
        };
        if !metadata_valid {
            bail!("operation journal stage metadata is inconsistent");
        }
    }
    let marker = first_incomplete.map(|index| journal.stages[index].status);
    let valid = match journal.status {
        OperationStatus::Planned => marker == Some(StageStatus::Pending),
        OperationStatus::Running => {
            matches!(marker, Some(StageStatus::Pending | StageStatus::Running))
        }
        OperationStatus::Interrupted => {
            matches!(
                marker,
                Some(StageStatus::Pending | StageStatus::Interrupted)
            )
        }
        OperationStatus::Failed => marker == Some(StageStatus::Failed),
        OperationStatus::Succeeded => first_incomplete.is_none(),
    };
    if !valid {
        bail!("operation journal status does not match its stages");
    }
    Ok(())
}

fn validate_digest(value: &str, label: &str) -> Result<()> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        bail!("{label} must be a 64-character hexadecimal digest");
    }
    Ok(())
}

fn install_stages() -> Vec<OperationStage> {
    [
        ("preflight", "Revalidate the clean host"),
        ("download", "Download the pinned k3s artifact"),
        ("digest", "Verify the artifact SHA-256"),
        ("binary", "Install the root-owned k3s binary"),
        ("configuration", "Write the reviewed k3s configuration"),
        ("service", "Install and start the k3s service"),
        ("api", "Verify the Kubernetes API and node"),
        ("workload", "Verify scheduling, DNS, storage, and metrics"),
        (
            "credentials",
            "Create and verify least-privilege DEEPLOi credentials",
        ),
        (
            "registration",
            "Register managed ownership with the control plane",
        ),
    ]
    .into_iter()
    .map(|(id, label)| OperationStage {
        id: id.into(),
        label: label.into(),
        status: StageStatus::Pending,
        started_at: None,
        finished_at: None,
        failure_code: None,
    })
    .collect()
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> Result<()> {
    fs::File::open(path)
        .context("open operation journal directory")?
        .sync_all()
        .context("sync operation journal directory")
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan_id() -> String {
        "a".repeat(64)
    }

    #[test]
    fn journal_is_persisted_before_any_stage_starts() {
        let directory = tempfile::tempdir().unwrap();
        let store = JournalStore::open(directory.path()).unwrap();
        let journal = store.create_install(&plan_id()).unwrap();
        assert_eq!(journal.status, OperationStatus::Planned);
        assert!(
            journal
                .stages
                .iter()
                .all(|stage| stage.status == StageStatus::Pending)
        );
        let loaded = store.load(&journal.operation_id).unwrap();
        assert_eq!(loaded.plan_id, plan_id());
        assert_eq!(loaded.artifact.sha256, K3S_AMD64_SHA256);
    }

    #[test]
    fn interrupted_running_stage_is_durable_and_cannot_claim_success() {
        let directory = tempfile::tempdir().unwrap();
        let store = JournalStore::open(directory.path()).unwrap();
        let mut journal = store.create_install(&plan_id()).unwrap();
        assert_eq!(store.start_next(&mut journal).unwrap(), "preflight");
        assert!(store.mark_succeeded(&mut journal).is_err());

        let recovered = store.recover_interrupted(&journal.operation_id).unwrap();
        assert_eq!(recovered.status, OperationStatus::Interrupted);
        assert_eq!(recovered.stages[0].status, StageStatus::Interrupted);
        assert_eq!(
            recovered.stages[0].failure_code,
            Some(FailureCode::ProcessInterrupted)
        );
        assert!(store.start_next(&mut recovered.clone()).is_err());
    }

    #[test]
    fn stages_advance_sequentially_and_failure_is_classified() {
        let directory = tempfile::tempdir().unwrap();
        let store = JournalStore::open(directory.path()).unwrap();
        let mut journal = store.create_install(&plan_id()).unwrap();
        store.start_next(&mut journal).unwrap();
        assert!(store.start_next(&mut journal).is_err());
        store.complete_current(&mut journal).unwrap();
        assert_eq!(store.start_next(&mut journal).unwrap(), "download");
        store
            .fail_current(&mut journal, FailureCode::ArtifactDownload)
            .unwrap();
        assert_eq!(journal.status, OperationStatus::Failed);
        assert_eq!(
            journal.stages[1].failure_code,
            Some(FailureCode::ArtifactDownload)
        );
        assert!(store.start_next(&mut journal).is_err());
    }

    #[test]
    fn journal_identity_and_paths_fail_closed() {
        let directory = tempfile::tempdir().unwrap();
        let store = JournalStore::open(directory.path()).unwrap();
        assert!(store.create_install("not-a-digest").is_err());
        assert!(store.load("../outside").is_err());
    }

    #[test]
    fn internally_inconsistent_journal_is_rejected() {
        let directory = tempfile::tempdir().unwrap();
        let store = JournalStore::open(directory.path()).unwrap();
        let mut journal = store.create_install(&plan_id()).unwrap();
        journal.status = OperationStatus::Succeeded;
        assert!(store.save(&journal).is_err());

        journal.status = OperationStatus::Running;
        journal.stages[2].status = StageStatus::Running;
        journal.stages[2].started_at = Some(Utc::now().to_rfc3339());
        assert!(store.save(&journal).is_err());
    }
}
