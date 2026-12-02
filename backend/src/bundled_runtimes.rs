use std::{io::Write, path::Path, time::Duration};

use anyhow::Result;
use serde::{Deserialize, Serialize};

const CONTROL_DIR: &str = "/run/deplj-runtimes";

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Runtime {
    Docker,
    K3s,
}

impl Runtime {
    pub(crate) const ALL: [Self; 2] = [Self::Docker, Self::K3s];

    fn service(self) -> &'static str {
        match self {
            Self::Docker => "runtime-docker",
            Self::K3s => "runtime-k3s",
        }
    }

    pub(crate) fn status(self) -> Status {
        Status {
            runtime: self,
            service: service_status(self.service()),
        }
    }

    pub(crate) fn request(self, requested: DesiredState) -> Result<()> {
        request_state(self.service(), requested)
    }
}

pub(crate) fn service_status(service: &str) -> ServiceStatus {
    let directory = Path::new(CONTROL_DIR);
    let marker = directory.join(format!("{service}.state"));
    let fresh = marker
        .metadata()
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age < Duration::from_secs(90));
    let observed = fresh
        .then(|| std::fs::read_to_string(marker).ok())
        .flatten();
    let state = match observed.as_deref().map(str::trim) {
        Some("running") => "running",
        Some("stopped") => "stopped",
        Some("failed") => "failed",
        Some("provisioning") => "provisioning",
        Some("delete_failed") => "delete_failed",
        _ => "unavailable",
    };
    let requested = match read_marker(directory, service, "request").as_deref() {
        Some("running") => Some("running"),
        Some("stopped") => Some("stopped"),
        Some("deleted") => Some("deleted"),
        _ => None,
    };
    ServiceStatus { state, requested }
}

pub(crate) fn request_state(service: &str, requested: DesiredState) -> Result<()> {
    write_request(service, requested.as_str())
}

pub(crate) fn project_deletion_requested(service: &str) -> bool {
    read_marker(Path::new(CONTROL_DIR), service, "request").as_deref() == Some("deleted")
}

pub(crate) fn request_project_deletion(service: &str) -> Result<()> {
    write_request(service, "deleted")
}

fn write_request(service: &str, requested: &str) -> Result<()> {
    let directory = Path::new(CONTROL_DIR);
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    writeln!(file, "{requested}")?;
    file.persist(directory.join(format!("{service}.request")))?;
    Ok(())
}

fn read_marker(directory: &Path, service: &str, suffix: &str) -> Option<String> {
    std::fs::read_to_string(directory.join(format!("{service}.{suffix}")))
        .ok()
        .map(|state| state.trim().to_owned())
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DesiredState {
    Running,
    Stopped,
}

impl DesiredState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Stopped => "stopped",
        }
    }
}

#[derive(Serialize)]
pub(crate) struct Status {
    pub(crate) runtime: Runtime,
    #[serde(flatten)]
    pub(crate) service: ServiceStatus,
}

#[derive(Serialize)]
pub(crate) struct ServiceStatus {
    pub(crate) state: &'static str,
    pub(crate) requested: Option<&'static str>,
}

pub(crate) async fn kubeconfig() -> Result<String> {
    read_kubeconfig(Path::new("/run/deplj-k3s/kubeconfig"), "runtime-k3s").await
}

pub(crate) const PROJECT_CLUSTER_PREFIX: &str = "project-k3s-";

pub(crate) fn cluster_project(cluster_id: &str) -> Option<&str> {
    cluster_id.strip_prefix(PROJECT_CLUSTER_PREFIX)
}

pub(crate) async fn project_kubeconfig(service: &str) -> Result<String> {
    let path = project_kubeconfig_path(service);
    read_kubeconfig(&path, service).await
}

pub(crate) fn project_kubeconfig_path(service: &str) -> std::path::PathBuf {
    Path::new(CONTROL_DIR).join(format!("{service}.kubeconfig"))
}

async fn read_kubeconfig(path: &Path, service: &str) -> Result<String> {
    use tokio::io::AsyncReadExt;
    let file = tokio::fs::File::open(path).await?;
    let mut input = String::new();
    file.take(512 * 1024 + 1).read_to_string(&mut input).await?;
    const LOCAL_ENDPOINT: &str = "https://127.0.0.1:6443";
    anyhow::ensure!(
        input.len() <= 512 * 1024 && input.contains(LOCAL_ENDPOINT),
        "Bundled k3s kubeconfig is not ready"
    );
    Ok(input.replace(LOCAL_ENDPOINT, &format!("https://{service}:6443")))
}
