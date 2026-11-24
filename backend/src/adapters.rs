use std::{collections::BTreeMap, path::Path, process::Stdio, time::Duration};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
    time::timeout,
};

const MAX_COMMAND_STREAM_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct DependencyStatus {
    pub name: &'static str,
    pub available: bool,
    pub version: Option<String>,
    pub detail: String,
}

pub async fn local_dependencies() -> Vec<DependencyStatus> {
    let (docker, compose, git) = tokio::join!(
        command_version("docker", &["version", "--format", "{{.Server.Version}}"]),
        command_version("docker", &["compose", "version", "--short"]),
        command_version("git", &["--version"]),
    );
    vec![
        status("docker", docker),
        status("compose", compose),
        status("git", git),
    ]
}

fn status(name: &'static str, result: Result<String>) -> DependencyStatus {
    match result {
        Ok(version) => DependencyStatus {
            name,
            available: true,
            version: Some(version),
            detail: "available".into(),
        },
        Err(error) => DependencyStatus {
            name,
            available: false,
            version: None,
            detail: error.to_string(),
        },
    }
}

async fn command_version(program: &str, args: &[&str]) -> Result<String> {
    let output = timeout(
        Duration::from_secs(5),
        Command::new(program).args(args).output(),
    )
    .await
    .context("dependency check timed out")??;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandOutput {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub async fn run_safe(
    program: &str,
    args: &[String],
    working_dir: &Path,
    env: &BTreeMap<String, String>,
    duration: Duration,
) -> Result<CommandOutput> {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(working_dir)
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = child
        .stdout
        .take()
        .context("command stdout was unavailable")?;
    let stderr = child
        .stderr
        .take()
        .context("command stderr was unavailable")?;
    let ((stdout, stdout_truncated), (stderr, stderr_truncated), status) =
        timeout(duration, async {
            tokio::try_join!(read_bounded(stdout), read_bounded(stderr), child.wait())
        })
        .await
        .context("command timed out")??;
    if stdout_truncated || stderr_truncated {
        bail!(
            "command output exceeded the {} MiB per-stream safety limit",
            MAX_COMMAND_STREAM_BYTES / (1024 * 1024)
        );
    }
    Ok(CommandOutput {
        success: status.success(),
        exit_code: status.code(),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

async fn read_bounded(mut reader: impl AsyncRead + Unpin) -> std::io::Result<(Vec<u8>, bool)> {
    let mut captured = Vec::new();
    let mut buffer = [0_u8; 16 * 1024];
    let mut truncated = false;
    loop {
        let read = reader.read(&mut buffer).await?;
        if read == 0 {
            return Ok((captured, truncated));
        }
        let remaining = MAX_COMMAND_STREAM_BYTES.saturating_sub(captured.len());
        if read <= remaining {
            captured.extend_from_slice(&buffer[..read]);
        } else {
            captured.extend_from_slice(&buffer[..remaining]);
            truncated = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn command_stream_capture_is_bounded_while_the_reader_is_drained() {
        let input = vec![b'x'; MAX_COMMAND_STREAM_BYTES + 1024];
        let (captured, truncated) = read_bounded(input.as_slice()).await.unwrap();
        assert_eq!(captured.len(), MAX_COMMAND_STREAM_BYTES);
        assert!(truncated);
    }
}

#[derive(Debug, Serialize)]
pub struct CapabilityProbe {
    pub reachable: bool,
    pub capabilities: Vec<String>,
    pub detail: String,
}

pub async fn probe_http_integration(
    client: &reqwest::Client,
    kind: &str,
    base_url: &str,
    token: Option<&str>,
) -> CapabilityProbe {
    let endpoint = match kind {
        "nginx_ui" => format!(
            "{}/api/ingresses?owner=deplj",
            base_url.trim_end_matches('/')
        ),
        "voidauth" => format!("{}/api/admin/proxyauths", base_url.trim_end_matches('/')),
        "github" => "https://api.github.com/user".to_owned(),
        _ => base_url.to_owned(),
    };
    let mut request = client.get(endpoint).header("Accept", "application/json");
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    match request.send().await {
        Ok(response) => {
            let code = response.status();
            let reachable = code.is_success();
            let capabilities = match (kind, code.is_success()) {
                ("github", true) => vec!["repositories:read".into(), "webhooks:conditional".into()],
                ("nginx_ui", true) => vec!["api:read".into(), "ingress:reconcile".into()],
                ("voidauth", true) => vec!["proxyauth:interactive_admin".into()],
                _ => vec![],
            };
            CapabilityProbe {
                reachable,
                capabilities,
                detail: format!("HTTP {code}"),
            }
        }
        Err(error) => CapabilityProbe {
            reachable: false,
            capabilities: vec![],
            detail: error.to_string(),
        },
    }
}
