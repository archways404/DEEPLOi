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

    #[tokio::test]
    async fn checkgate_probe_reads_only_the_sdk_snapshot() {
        use axum::{Json, Router, http::HeaderMap, routing::get};

        let app = Router::new().route("/flags/snapshot", get(|headers: HeaderMap| async move {
            assert_eq!(headers["authorization"], "Bearer fixture-sdk-key");
            Json(serde_json::json!([{"key":"sample-feature","is_enabled":true,"rules":[{"private":"discard"}]}]))
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let probe = probe_checkgate(&base, Some("fixture-sdk-key")).await;
        assert!(probe.reachable);
        assert_eq!(probe.capabilities, ["flags:snapshot:read"]);
        assert_eq!(probe.detail, "1 flag in the environment snapshot");
        server.abort();
    }

    #[tokio::test]
    async fn checkgate_probe_rejects_redirects_and_invalid_snapshots() {
        use axum::{Json, Router, response::Redirect, routing::get};

        let app = Router::new()
            .route(
                "/redirect/flags/snapshot",
                get(|| async { Redirect::temporary("/invalid/flags/snapshot") }),
            )
            .route(
                "/invalid/flags/snapshot",
                get(|| async { Json(serde_json::json!([{}])) }),
            )
            .route(
                "/oversized/flags/snapshot",
                get(|| async { "x".repeat(4 * 1024 * 1024 + 1) }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        for (path, expected) in [
            ("redirect", "redirected the request"),
            ("invalid", "valid CheckGate flag snapshot"),
            ("oversized", "exceeded 4 MiB"),
        ] {
            let probe = probe_checkgate(&format!("{base}/{path}"), Some("fixture-sdk-key")).await;
            assert!(!probe.reachable);
            assert!(probe.capabilities.is_empty());
            assert!(probe.detail.contains(expected), "{}", probe.detail);
        }
        server.abort();
    }
}

#[derive(Debug, Serialize)]
pub struct CapabilityProbe {
    pub reachable: bool,
    pub capabilities: Vec<String>,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkgate_environment_id: Option<uuid::Uuid>,
}

pub async fn probe_http_integration(
    client: &reqwest::Client,
    kind: &str,
    base_url: &str,
    token: Option<&str>,
) -> CapabilityProbe {
    if kind == "checkgate" {
        return probe_checkgate(base_url, token).await;
    }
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
                checkgate_environment_id: None,
            }
        }
        Err(error) => CapabilityProbe {
            reachable: false,
            capabilities: vec![],
            detail: error.to_string(),
            checkgate_environment_id: None,
        },
    }
}

async fn probe_checkgate(base_url: &str, token: Option<&str>) -> CapabilityProbe {
    const MAX_SNAPSHOT_BYTES: usize = 4 * 1024 * 1024;

    let failed = |detail: &str| CapabilityProbe {
        reachable: false,
        capabilities: vec![],
        detail: detail.into(),
        checkgate_environment_id: None,
    };
    let Some(token) = token.filter(|value| !value.is_empty()) else {
        return failed("Add a CheckGate environment SDK key");
    };
    // A redirect must never forward an environment key to another endpoint.
    let Ok(client) = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(10))
        .build()
    else {
        return failed("Could not initialize the CheckGate connection test");
    };
    let endpoint = format!("{}/flags/snapshot", base_url.trim_end_matches('/'));
    let Ok(mut response) = client
        .get(endpoint)
        .header("Accept", "application/json")
        .bearer_auth(token)
        .send()
        .await
    else {
        return failed("CheckGate could not be reached. Check the URL and TLS configuration.");
    };
    match response.status().as_u16() {
        200 => {}
        300..=399 => return failed("CheckGate redirected the request. Use the final server URL."),
        400 | 401 | 403 => {
            return failed("CheckGate rejected the key. Use an environment SDK key.");
        }
        404 => return failed("The CheckGate flag snapshot was not found. Check the server URL."),
        429 => return failed("CheckGate rate-limited the connection test. Try again later."),
        _ => return failed("CheckGate did not return a flag snapshot. Try again later."),
    }

    let environment_id = response
        .headers()
        .get("x-checkgate-environment-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| uuid::Uuid::parse_str(value).ok());
    let mut body = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) if body.len() + chunk.len() <= MAX_SNAPSHOT_BYTES => {
                body.extend_from_slice(&chunk);
            }
            Ok(Some(_)) => return failed("The CheckGate flag snapshot exceeded 4 MiB"),
            Ok(None) => break,
            Err(_) => return failed("The CheckGate flag snapshot could not be read"),
        }
    }

    #[derive(Deserialize)]
    struct SnapshotFlag {
        key: String,
        #[serde(rename = "is_enabled")]
        _is_enabled: bool,
    }

    let Ok(flags) = serde_json::from_slice::<Vec<SnapshotFlag>>(&body) else {
        return failed("The server did not return a valid CheckGate flag snapshot");
    };
    if flags.iter().any(|flag| flag.key.is_empty()) {
        return failed("The server did not return a valid CheckGate flag snapshot");
    }
    let count = flags.len();
    let noun = if count == 1 { "flag" } else { "flags" };
    CapabilityProbe {
        reachable: true,
        capabilities: vec!["flags:snapshot:read".into()],
        detail: format!("{count} {noun} in the environment snapshot"),
        checkgate_environment_id: environment_id,
    }
}
