use std::{collections::BTreeMap, fs, time::Duration};

use anyhow::{Context, Result, bail};
use sqlx::Row;
use uuid::Uuid;

use crate::{AppState, adapters};

pub async fn run_kubectl(
    state: &AppState,
    cluster_id: &str,
    command_args: &[String],
    timeout: Duration,
) -> Result<adapters::CommandOutput> {
    let row = sqlx::query("SELECT c.context_name,s.nonce,s.ciphertext FROM clusters c LEFT JOIN secrets s ON s.id=c.kubeconfig_secret_id WHERE c.id=?")
        .bind(cluster_id)
        .fetch_optional(&state.db)
        .await?
        .context("cluster not found")?;
    let nonce: Option<Vec<u8>> = row.get("nonce");
    let ciphertext: Option<Vec<u8>> = row.get("ciphertext");
    let (Some(nonce), Some(ciphertext)) = (nonce, ciphertext) else {
        bail!("add a kubeconfig before using this cluster");
    };
    let plaintext = state.vault.decrypt(&nonce, &ciphertext)?;
    let runtime_dir = state.config.data_dir.join("runtime");
    fs::create_dir_all(&runtime_dir)?;
    let path = runtime_dir.join(format!("kubeconfig-{}.yaml", Uuid::now_v7()));
    fs::write(&path, plaintext.as_slice())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }

    let mut args = vec![
        "--kubeconfig".to_owned(),
        path.to_string_lossy().into_owned(),
    ];
    if let Some(context) = row.get::<Option<String>, _>("context_name") {
        args.extend(["--context".to_owned(), context]);
    }
    args.extend_from_slice(command_args);
    let result = adapters::run_safe(
        "kubectl",
        &args,
        &state.config.data_dir,
        &BTreeMap::new(),
        timeout,
    )
    .await;
    let _ = fs::remove_file(&path);
    result
}

pub async fn apply_manifest(
    state: &AppState,
    cluster_id: &str,
    manifest_yaml: &str,
    dry_run: bool,
) -> Result<adapters::CommandOutput> {
    let runtime_dir = state.config.data_dir.join("runtime");
    fs::create_dir_all(&runtime_dir)?;
    let path = runtime_dir.join(format!("application-{}.yaml", Uuid::now_v7()));
    fs::write(&path, manifest_yaml.as_bytes())?;
    let mut args = vec![
        "apply".to_owned(),
        "--server-side".to_owned(),
        "--field-manager=deplj".to_owned(),
    ];
    if dry_run {
        args.push("--dry-run=server".to_owned());
    }
    args.extend([
        "--filename".to_owned(),
        path.to_string_lossy().into_owned(),
        "--output=name".to_owned(),
    ]);
    let result = run_kubectl(state, cluster_id, &args, Duration::from_secs(90)).await;
    let _ = fs::remove_file(path);
    result
}
