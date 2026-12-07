use std::{collections::BTreeMap, time::Duration};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify};
use zeroize::Zeroizing;

use crate::{AppState, adapters, api, kubernetes};

const INTERVAL: Duration = Duration::from_secs(30);

static RECONCILE: Mutex<()> = Mutex::const_new(());
static OBSERVED: Mutex<Observed> = Mutex::const_new(Observed::Pending);
static WAKE: Notify = Notify::const_new();

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Desired {
    Running,
    Stopped,
    Removed,
}

impl Desired {
    fn command(self) -> &'static str {
        match self {
            Self::Running => "start",
            Self::Stopped => "stop",
            Self::Removed => "remove",
        }
    }

    pub(crate) fn confirmation(self) -> Option<&'static str> {
        match self {
            Self::Running => None,
            Self::Stopped => Some("stop local k3s"),
            Self::Removed => Some("remove local k3s"),
        }
    }
}

#[derive(Clone, Copy)]
enum Observed {
    Pending,
    Starting,
    Ready,
    Stopped,
    Removed,
    Error,
}

impl Observed {
    fn state(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Starting => "starting",
            Self::Ready => "ready",
            Self::Stopped => "stopped",
            Self::Removed => "removed",
            Self::Error => "error",
        }
    }
}

async fn desired(state: &AppState) -> Result<Desired> {
    let value = sqlx::query_scalar::<_, String>(
        "SELECT value_json FROM settings WHERE key='local_k3s_desired_state'",
    )
    .fetch_optional(&state.db)
    .await?;
    Ok(value
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or(Desired::Running))
}

pub(crate) async fn status(state: &AppState) -> Result<serde_json::Value> {
    let requested = desired(state).await?;
    let observed = *OBSERVED.lock().await;
    Ok(serde_json::json!({"desired": requested, "status": observed.state()}))
}

pub(crate) async fn request(state: &AppState, requested: Desired) -> Result<bool> {
    let Ok(_lock) = RECONCILE.try_lock() else {
        return Ok(false);
    };
    sqlx::query("INSERT INTO settings (key,value_json,updated_at) VALUES ('local_k3s_desired_state',?,?)
        ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at")
        .bind(serde_json::to_string(&requested)?)
        .bind(chrono::Utc::now().to_rfc3339()).execute(&state.db).await?;
    *OBSERVED.lock().await = Observed::Pending;
    WAKE.notify_one();
    Ok(true)
}

pub(crate) fn is_local_id(id: &str) -> bool {
    id.strip_prefix("deplj-k3s-")
        .is_some_and(|suffix| suffix.len() == 32 && suffix.bytes().all(|c| c.is_ascii_hexdigit()))
}

pub fn spawn(state: AppState) {
    if !state.config.local_k3s || state.config.demo_mode {
        return;
    }
    tokio::spawn(async move {
        loop {
            {
                let _lock = RECONCILE.lock().await;
                let observation = match reconcile_desired(&state).await {
                    Ok(observation) => observation,
                    Err(error) => {
                        tracing::warn!(stage = %error, "Local k3s reconciliation will retry");
                        Observed::Error
                    }
                };
                *OBSERVED.lock().await = observation;
            }
            tokio::select! {
                () = tokio::time::sleep(INTERVAL) => {}
                () = WAKE.notified() => {}
            }
        }
    });
}

async fn reconcile_desired(state: &AppState) -> Result<Observed> {
    let desired = desired(state).await.context("read local k3s settings")?;
    let output = local_command(state, desired).await?;
    let stdout = Zeroizing::new(output.stdout);
    if matches!(desired, Desired::Running) {
        return reconcile_connection(state, &stdout).await;
    }
    let id = stdout.trim();
    ensure!(is_local_id(id), "invalid local cluster identity");
    let (observed, message) = match desired {
        Desired::Stopped => (Observed::Stopped, "Local k3s is stopped."),
        Desired::Removed => (
            Observed::Removed,
            "Local k3s container was removed. Its data was retained.",
        ),
        Desired::Running => unreachable!(),
    };
    sqlx::query(
        "UPDATE clusters SET status='error',node_count=0,last_error=?,last_checked_at=? WHERE id=?",
    )
    .bind(message)
    .bind(chrono::Utc::now().to_rfc3339())
    .bind(id)
    .execute(&state.db)
    .await
    .context("record local k3s availability")?;
    Ok(observed)
}

async fn local_command(state: &AppState, desired: Desired) -> Result<adapters::CommandOutput> {
    let output = adapters::run_safe(
        "/bin/sh",
        &[
            "/opt/deplj/bin/local-k3s.sh".into(),
            desired.command().into(),
        ],
        &state.config.data_dir,
        &BTreeMap::new(),
        Duration::from_secs(180),
    )
    .await
    .context("Docker operation")?;
    ensure!(
        output.success,
        "Docker operation or waiting for the k3s kubeconfig"
    );
    Ok(output)
}

#[derive(Deserialize)]
struct NodeList {
    items: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    status: NodeStatus,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeStatus {
    conditions: Vec<NodeCondition>,
    node_info: NodeInfo,
}

#[derive(Deserialize)]
struct NodeCondition {
    #[serde(rename = "type")]
    kind: String,
    status: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeInfo {
    kubelet_version: String,
}

async fn reconcile_connection(state: &AppState, stdout: &str) -> Result<Observed> {
    let (id, credentials) = stdout.split_once('\n').context("k3s bootstrap response")?;
    ensure!(is_local_id(id), "invalid local cluster identity");
    let profile = kubernetes::validate_kubeconfig(credentials.as_bytes(), None)
        .context("k3s kubeconfig validation")?;
    ensure!(
        profile.server_url == format!("https://{id}:6443"),
        "unexpected local cluster endpoint"
    );
    let nodes = kubernetes::run_with_kubeconfig(
        state,
        Zeroizing::new(credentials.as_bytes().to_vec()),
        Some(&profile.context_name),
        &[
            "get".into(),
            "nodes".into(),
            "--output=json".into(),
            "--request-timeout=8s".into(),
        ],
        Duration::from_secs(12),
    )
    .await
    .context("k3s readiness probe")?;
    let observed = nodes
        .success
        .then(|| serde_json::from_str::<NodeList>(&nodes.stdout).ok())
        .flatten();
    let ready = observed.and_then(|nodes| match nodes.items.as_slice() {
        [node]
            if node
                .status
                .conditions
                .iter()
                .any(|entry| entry.kind == "Ready" && entry.status == "True") =>
        {
            Some(node.status.node_info.kubelet_version.clone())
        }
        _ => None,
    });
    let existing = sqlx::query_as::<_, (String, Option<Vec<u8>>, Option<Vec<u8>>)>(
        "SELECT c.server_url,s.nonce,s.ciphertext FROM clusters c LEFT JOIN secrets s ON s.id=c.kubeconfig_secret_id WHERE c.id=?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .context("lookup local cluster")?;
    ensure!(
        existing
            .as_ref()
            .is_none_or(|(endpoint, _, _)| endpoint == &profile.server_url),
        "local cluster identity is already in use"
    );
    let now = chrono::Utc::now().to_rfc3339();
    let Some(version) = ready else {
        sqlx::query("UPDATE clusters SET status='error',last_checked_at=?,last_error='Local k3s is not Ready.' WHERE id=?")
            .bind(&now).bind(id).execute(&state.db).await.context("record local k3s readiness")?;
        return Ok(Observed::Starting);
    };
    let unchanged = match existing {
        Some((_, Some(nonce), Some(ciphertext))) => {
            state
                .vault
                .decrypt(&nonce, &ciphertext)
                .context("read saved local credentials")?
                .as_slice()
                == credentials.as_bytes()
        }
        _ => false,
    };
    if !unchanged {
        api::store_local_k3s(state, id, credentials.to_owned())
            .await
            .map_err(|_| anyhow::anyhow!("save local cluster connection"))?;
    }
    sqlx::query("UPDATE clusters SET status='connected',kubernetes_version=?,node_count=1,last_checked_at=?,last_error=NULL WHERE id=?")
        .bind(version).bind(now).bind(id).execute(&state.db).await.context("record local k3s connection")?;
    Ok(Observed::Ready)
}
