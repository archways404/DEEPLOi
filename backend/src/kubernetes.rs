use std::{collections::BTreeMap, fs, io::Write, time::Duration};

use anyhow::{Context, Result, bail};
use serde_yaml::Value;
use sqlx::Row;
use zeroize::Zeroizing;

use crate::{AppState, adapters};

const MAX_KUBECONFIG_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KubeconfigProfile {
    pub context_name: String,
    pub server_url: String,
    pub auth_mode: String,
}

pub fn validate_kubeconfig(
    raw: &[u8],
    requested_context: Option<&str>,
) -> Result<KubeconfigProfile> {
    if raw.is_empty() {
        bail!("kubeconfig is required");
    }
    if raw.len() > MAX_KUBECONFIG_BYTES {
        bail!("kubeconfig exceeds the 512 KiB limit");
    }
    let document: Value = serde_yaml::from_slice(raw).context("kubeconfig must be valid YAML")?;
    let root = document
        .as_mapping()
        .context("kubeconfig must be a YAML object")?;
    if string_at(root, "apiVersion") != Some("v1") {
        bail!("kubeconfig apiVersion must be v1");
    }

    let contexts = sequence_at(root, "contexts")?;
    let clusters = sequence_at(root, "clusters")?;
    let users = sequence_at(root, "users")?;
    let context_name = requested_context
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| string_at(root, "current-context"))
        .context("kubeconfig needs a current context or an explicit context name")?;
    let context = named_entry(contexts, context_name, "context")?;
    let cluster_name = string_at(context, "cluster").context("selected context has no cluster")?;
    let user_name = string_at(context, "user").context("selected context has no user")?;

    let cluster = named_entry(clusters, cluster_name, "cluster")?;
    let server_url = string_at(cluster, "server").context("selected cluster has no API server")?;
    let parsed_server =
        url::Url::parse(server_url).context("cluster API server must be a valid URL")?;
    if parsed_server.scheme() != "https" || parsed_server.host_str().is_none() {
        bail!("cluster API server must use HTTPS");
    }
    if bool_at(cluster, "insecure-skip-tls-verify") == Some(true) {
        bail!("insecure-skip-tls-verify is not accepted");
    }
    if cluster.contains_key(Value::String("certificate-authority".into())) {
        bail!(
            "file-backed certificate authorities are not accepted; embed certificate-authority-data"
        );
    }
    if cluster.contains_key(Value::String("proxy-url".into())) {
        bail!("kubeconfig proxy URLs are not accepted");
    }

    let user = named_entry(users, user_name, "user")?;
    for (field, explanation) in [
        ("exec", "executable credential plugins"),
        ("auth-provider", "legacy auth-provider plugins"),
        ("tokenFile", "file-backed tokens"),
        ("client-certificate", "file-backed client certificates"),
        ("client-key", "file-backed client keys"),
        ("username", "basic authentication"),
        ("password", "basic authentication"),
    ] {
        if user.contains_key(Value::String(field.into())) {
            bail!("{explanation} are not accepted in kubeconfigs");
        }
    }
    let token = nonempty_string_at(user, "token");
    let certificate = nonempty_string_at(user, "client-certificate-data");
    let key = nonempty_string_at(user, "client-key-data");
    let auth_mode = match (token.is_some(), certificate.is_some(), key.is_some()) {
        (true, false, false) => "token",
        (false, true, true) => "client_certificate",
        (false, false, false) => {
            bail!("kubeconfig must embed a token or a client certificate and key")
        }
        (true, _, _) => bail!("kubeconfig must use exactly one embedded authentication method"),
        (false, _, _) => {
            bail!("client-certificate-data and client-key-data must be provided together")
        }
    };

    Ok(KubeconfigProfile {
        context_name: context_name.to_owned(),
        server_url: server_url.to_owned(),
        auth_mode: auth_mode.to_owned(),
    })
}

fn sequence_at<'a>(mapping: &'a serde_yaml::Mapping, key: &str) -> Result<&'a Vec<Value>> {
    let sequence = mapping
        .get(Value::String(key.into()))
        .and_then(Value::as_sequence)
        .with_context(|| format!("kubeconfig {key} must be a non-empty list"))?;
    if sequence.is_empty() {
        bail!("kubeconfig {key} must be a non-empty list");
    }
    Ok(sequence)
}

fn named_entry<'a>(
    entries: &'a [Value],
    name: &str,
    body_key: &str,
) -> Result<&'a serde_yaml::Mapping> {
    entries
        .iter()
        .filter_map(Value::as_mapping)
        .find(|entry| string_at(entry, "name") == Some(name))
        .and_then(|entry| entry.get(Value::String(body_key.into())))
        .and_then(Value::as_mapping)
        .with_context(|| format!("selected {body_key} {name:?} was not found"))
}

fn string_at<'a>(mapping: &'a serde_yaml::Mapping, key: &str) -> Option<&'a str> {
    mapping
        .get(Value::String(key.into()))
        .and_then(Value::as_str)
}

fn nonempty_string_at<'a>(mapping: &'a serde_yaml::Mapping, key: &str) -> Option<&'a str> {
    string_at(mapping, key)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn bool_at(mapping: &serde_yaml::Mapping, key: &str) -> Option<bool> {
    mapping
        .get(Value::String(key.into()))
        .and_then(Value::as_bool)
}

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
    let context = row.get::<Option<String>, _>("context_name");
    run_with_kubeconfig(state, plaintext, context.as_deref(), command_args, timeout).await
}

pub(crate) async fn run_with_kubeconfig(
    state: &AppState,
    plaintext: Zeroizing<Vec<u8>>,
    context: Option<&str>,
    command_args: &[String],
    timeout: Duration,
) -> Result<adapters::CommandOutput> {
    validate_kubeconfig(&plaintext, context).context("kubeconfig is not safe to execute")?;
    let runtime_dir = state.config.data_dir.join("runtime");
    fs::create_dir_all(&runtime_dir)?;
    let mut kubeconfig = tempfile::Builder::new()
        .prefix("kubeconfig-")
        .suffix(".yaml")
        .tempfile_in(&runtime_dir)?;
    kubeconfig.write_all(&plaintext)?;
    drop(plaintext);

    let mut args = vec![
        "--kubeconfig".to_owned(),
        kubeconfig.path().to_string_lossy().into_owned(),
    ];
    if let Some(context) = context {
        args.extend(["--context".to_owned(), context.to_owned()]);
    }
    args.extend_from_slice(command_args);
    adapters::run_safe(
        "kubectl",
        &args,
        &state.config.data_dir,
        &BTreeMap::new(),
        timeout,
    )
    .await
}

pub async fn apply_manifest(
    state: &AppState,
    cluster_id: &str,
    manifest_yaml: &str,
    dry_run: bool,
) -> Result<adapters::CommandOutput> {
    let runtime_dir = state.config.data_dir.join("runtime");
    fs::create_dir_all(&runtime_dir)?;
    let mut manifest = tempfile::Builder::new()
        .prefix("application-")
        .suffix(".yaml")
        .tempfile_in(&runtime_dir)?;
    manifest.write_all(manifest_yaml.as_bytes())?;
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
        manifest.path().to_string_lossy().into_owned(),
        "--output=name".to_owned(),
    ]);
    run_kubectl(state, cluster_id, &args, Duration::from_secs(90)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(user: &str, cluster: &str, current: &str) -> String {
        format!(
            "apiVersion: v1\nkind: Config\ncurrent-context: {current}\nclusters:\n- name: edge\n  cluster:\n    server: https://192.0.2.10:6443\n    {cluster}\ncontexts:\n- name: edge\n  context:\n    cluster: edge\n    user: operator\nusers:\n- name: operator\n  user:\n    {user}\n"
        )
    }

    #[test]
    fn accepts_embedded_token_credentials() {
        let profile = validate_kubeconfig(
            config(
                "token: service-account-token",
                "certificate-authority-data: Y2E=",
                "edge",
            )
            .as_bytes(),
            None,
        )
        .unwrap();
        assert_eq!(profile.auth_mode, "token");
        assert_eq!(profile.context_name, "edge");
        assert_eq!(profile.server_url, "https://192.0.2.10:6443");
    }

    #[test]
    fn accepts_embedded_client_certificate_credentials() {
        let profile = validate_kubeconfig(
            config(
                "client-certificate-data: Y2VydA==\n    client-key-data: a2V5",
                "certificate-authority-data: Y2E=",
                "edge",
            )
            .as_bytes(),
            Some("edge"),
        )
        .unwrap();
        assert_eq!(profile.auth_mode, "client_certificate");
    }

    #[test]
    fn rejects_executable_authentication() {
        let error = validate_kubeconfig(
            config(
                "exec:\n      command: steal-credentials",
                "certificate-authority-data: Y2E=",
                "edge",
            )
            .as_bytes(),
            None,
        )
        .unwrap_err();
        assert!(error.to_string().contains("executable credential plugins"));
    }

    #[test]
    fn rejects_file_backed_credentials_and_insecure_tls() {
        let file_error = validate_kubeconfig(
            config(
                "client-certificate: /tmp/client.crt\n    client-key: /tmp/client.key",
                "certificate-authority-data: Y2E=",
                "edge",
            )
            .as_bytes(),
            None,
        )
        .unwrap_err();
        assert!(
            file_error
                .to_string()
                .contains("file-backed client certificates")
        );
        let tls_error = validate_kubeconfig(
            config("token: token", "insecure-skip-tls-verify: true", "edge").as_bytes(),
            None,
        )
        .unwrap_err();
        assert!(tls_error.to_string().contains("insecure-skip-tls-verify"));
    }

    #[test]
    fn rejects_unknown_requested_context() {
        let error = validate_kubeconfig(
            config("token: token", "certificate-authority-data: Y2E=", "edge").as_bytes(),
            Some("missing"),
        )
        .unwrap_err();
        assert!(error.to_string().contains("was not found"));
    }
}
