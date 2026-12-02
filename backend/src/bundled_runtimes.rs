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
        let directory = Path::new(CONTROL_DIR);
        let marker = directory.join(format!("{}.state", self.service()));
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
            _ => "unavailable",
        };
        let requested = match read_marker(directory, self.service(), "request").as_deref() {
            Some("running") => Some("running"),
            Some("stopped") => Some("stopped"),
            _ => None,
        };
        Status {
            runtime: self,
            state,
            requested,
        }
    }

    pub(crate) fn request(self, requested: DesiredState) -> Result<()> {
        let directory = Path::new(CONTROL_DIR);
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        writeln!(file, "{}", requested.as_str())?;
        file.persist(directory.join(format!("{}.request", self.service())))?;
        Ok(())
    }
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
    pub(crate) state: &'static str,
    pub(crate) requested: Option<&'static str>,
}

pub(crate) async fn kubeconfig() -> Result<String> {
    use tokio::io::AsyncReadExt;
    let file = tokio::fs::File::open("/run/deplj-k3s/kubeconfig").await?;
    let mut input = String::new();
    file.take(512 * 1024 + 1).read_to_string(&mut input).await?;
    const LOCAL_ENDPOINT: &str = "https://127.0.0.1:6443";
    anyhow::ensure!(
        input.len() <= 512 * 1024 && input.contains(LOCAL_ENDPOINT),
        "Bundled k3s kubeconfig is not ready"
    );
    Ok(input.replace(LOCAL_ENDPOINT, "https://runtime-k3s:6443"))
}
