pub mod adapters;
pub mod api;
pub mod application_manifest;
mod branch_previews;
mod bundled_runtimes;
pub mod config;
pub mod db;
mod deplj_updates;
mod deployment_smoke;
pub mod domain;
mod github_preview_checks;
pub mod host_acceptance;
pub mod host_artifact;
pub mod host_client;
pub mod host_credentials;
pub mod host_executor;
pub mod host_install;
pub mod host_journal;
pub mod host_namespace;
pub mod host_preflight;
pub mod host_protocol;
mod host_rotation;
pub mod ingress;
pub mod jobs;
pub mod kubernetes;
mod kubernetes_preview_https;
mod kubernetes_previews;
pub mod kubernetes_source;
mod kubernetes_variables;
pub mod local_k3s;
pub mod notifications;
pub mod observability;
mod project_backup_scheduler;
mod project_k3s_backups;
pub mod runtime;
pub mod security;
pub mod telemetry;

pub const VERSION: &str = match option_env!("DEPLJ_VERSION") {
    Some(version) if !version.is_empty() => version,
    _ => env!("CARGO_PKG_VERSION"),
};

use std::{
    net::Ipv4Addr,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use sqlx::SqlitePool;
use tokio::sync::broadcast;

use crate::telemetry::Telemetry;
use crate::{config::Config, security::SecretVault};

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: SqlitePool,
    pub vault: Arc<SecretVault>,
    pub events: broadcast::Sender<String>,
    pub http: reqwest::Client,
    pub worker_heartbeat: Arc<AtomicI64>,
    pub telemetry: Telemetry,
}

impl AppState {
    pub async fn effective_public_url(&self) -> String {
        sqlx::query_scalar::<_, String>("SELECT value_json FROM settings WHERE key='public_url'")
            .fetch_optional(&self.db)
            .await
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<String>(&raw).ok())
            .unwrap_or_else(|| self.config.public_url.clone())
    }

    pub async fn effective_host_address(&self) -> String {
        let configured = sqlx::query_scalar::<_, String>(
            "SELECT value_json FROM settings WHERE key='host_address'",
        )
        .fetch_optional(&self.db)
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<String>(&raw).ok())
        .filter(|value| value.parse::<Ipv4Addr>().is_ok());
        configured.unwrap_or_else(|| self.config.host_address.clone())
    }

    pub fn touch_worker(&self) {
        self.worker_heartbeat
            .store(unix_timestamp(), Ordering::Release);
    }

    pub fn worker_is_healthy(&self) -> bool {
        let heartbeat = self.worker_heartbeat.load(Ordering::Acquire);
        heartbeat > 0 && unix_timestamp().saturating_sub(heartbeat) <= 5
    }
}

fn unix_timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}
