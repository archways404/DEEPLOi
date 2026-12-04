use std::net::Ipv4Addr;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[cfg(unix)]
use {
    crate::{
        host_acceptance::run_kubectl,
        host_credentials::{
            CONTROL_NAMESPACE, SERVICE_ACCOUNT, render_kubeconfig, verify_permission,
        },
        host_journal::{JournalStore, OPERATION_JOURNAL_DIRECTORY, OperationStatus},
    },
    anyhow::Context,
    base64::{Engine, engine::general_purpose::STANDARD},
    serde_json::{Value, json},
    zeroize::Zeroizing,
};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RotationIdentity {
    pub installation_id: Uuid,
    pub cluster_id: Uuid,
    pub generation: Uuid,
    pub advertise_address: Ipv4Addr,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RevokeCredentialInput {
    pub rotation: RotationIdentity,
    pub previous_generation: Option<Uuid>,
    pub previous_fingerprint: String,
    pub replacement_fingerprint: String,
}

pub(crate) fn token_fingerprint(token: &[u8]) -> String {
    hex::encode(Sha256::digest(token))
}

pub(crate) fn credential_secret_name(generation: Option<Uuid>) -> String {
    match generation {
        Some(id) => format!("deplj-control-plane-token-{}", id.simple()),
        None => "deplj-control-plane-token".into(),
    }
}

pub async fn prepare_rotation(rotation: RotationIdentity) -> Result<serde_json::Value> {
    #[cfg(not(unix))]
    {
        let _ = rotation;
        bail!("Native credential rotation requires Linux");
    }
    #[cfg(unix)]
    {
        verify_installation(&rotation)?;
        let name = credential_secret_name(Some(rotation.generation));
        if read_secret(&rotation, Some(rotation.generation))
            .await?
            .is_none()
        {
            let resource = json!({
                "apiVersion":"v1","kind":"Secret","type":"kubernetes.io/service-account-token",
                "metadata":{"name":name,"namespace":CONTROL_NAMESPACE,"annotations":{
                    "kubernetes.io/service-account.name":SERVICE_ACCOUNT,
                    "deplj.io/managed-cluster":rotation.cluster_id.to_string()
                }}
            });
            secret_command(
                &["create", "-f", "-", "-o", "name"],
                Some(resource.to_string().as_bytes()),
            )
            .await?;
        }
        let secret = wait_for_token(&rotation).await?;
        let (ca, token) = credential(&secret)?;
        ensure_authenticated(&token).await?;
        verify_permission(None, &["get", "nodes"], true).await?;
        verify_permission(Some(CONTROL_NAMESPACE), &["get", "pods"], true).await?;
        verify_permission(None, &["delete", "nodes"], false).await?;
        verify_permission(None, &["get", "secrets", "--all-namespaces"], false).await?;
        Ok(json!({
            "cluster_id":rotation.cluster_id,
            "generation":rotation.generation,
            "kubeconfig":render_kubeconfig(rotation.advertise_address, &ca, &token)
        }))
    }
}

pub async fn revoke_previous(input: RevokeCredentialInput) -> Result<serde_json::Value> {
    validate_revoke(&input)?;
    #[cfg(not(unix))]
    bail!("Native credential rotation requires Linux");
    #[cfg(unix)]
    {
        let rotation = &input.rotation;
        verify_installation(rotation)?;
        let next = read_secret(rotation, Some(rotation.generation))
            .await?
            .context("The staged replacement credential is missing")?;
        let (_, next_token) = credential(&next)?;
        require_fingerprint(&next_token, &input.replacement_fingerprint)?;
        ensure_authenticated(&next_token).await?;

        if let Some(previous) = read_secret(rotation, input.previous_generation).await? {
            let (_, token) = credential(&previous)?;
            require_fingerprint(&token, &input.previous_fingerprint)?;
            let uid = previous
                .pointer("/metadata/uid")
                .and_then(Value::as_str)
                .context("The previous credential secret has no UID")?;
            let resource_version = previous
                .pointer("/metadata/resourceVersion")
                .and_then(Value::as_str)
                .context("The previous credential secret has no resource version")?;
            let name = credential_secret_name(input.previous_generation);
            let path = format!("/api/v1/namespaces/{CONTROL_NAMESPACE}/secrets/{name}");
            let options = json!({"apiVersion":"v1","kind":"DeleteOptions",
                "preconditions":{"uid":uid,"resourceVersion":resource_version}});
            secret_command(
                &["delete", "--raw", &path, "-f", "-"],
                Some(options.to_string().as_bytes()),
            )
            .await?;
        }
        if read_secret(rotation, input.previous_generation)
            .await?
            .is_some()
        {
            bail!("The previous credential secret is still present");
        }
        Ok(
            json!({"cluster_id":rotation.cluster_id,"generation":rotation.generation,"revoked":true}),
        )
    }
}

fn validate_revoke(input: &RevokeCredentialInput) -> Result<()> {
    let digest = |value: &str| {
        value.len() == 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    };
    if input.previous_generation == Some(input.rotation.generation)
        || input.previous_fingerprint == input.replacement_fingerprint
        || !digest(&input.previous_fingerprint)
        || !digest(&input.replacement_fingerprint)
    {
        bail!("Credential revocation requires two distinct native credential generations");
    }
    Ok(())
}

#[cfg(unix)]
fn verify_installation(rotation: &RotationIdentity) -> Result<()> {
    let journal = JournalStore::open(OPERATION_JOURNAL_DIRECTORY)?
        .load(&rotation.installation_id.to_string())?;
    if journal.status != OperationStatus::Succeeded {
        bail!("Credential rotation requires a registered native installation");
    }
    let config: serde_yaml::Value =
        serde_yaml::from_slice(&std::fs::read(crate::host_install::K3S_CONFIG)?)?;
    let address = rotation.advertise_address.to_string();
    if config["advertise-address"].as_str() != Some(address.as_str()) {
        bail!("Credential rotation does not match the native advertise address");
    }
    Ok(())
}

#[cfg(unix)]
async fn secret_command(args: &[&str], stdin: Option<&[u8]>) -> Result<Zeroizing<Vec<u8>>> {
    run_kubectl(args, stdin, 15)
        .await
        .map(Zeroizing::new)
        .map_err(|_| anyhow::anyhow!("The native credential API request failed"))
}

#[cfg(unix)]
async fn read_secret(
    rotation: &RotationIdentity,
    generation: Option<Uuid>,
) -> Result<Option<Value>> {
    let name = credential_secret_name(generation);
    let bytes = secret_command(
        &[
            "get",
            "secret",
            &name,
            "-n",
            CONTROL_NAMESPACE,
            "-o",
            "json",
            "--ignore-not-found",
        ],
        None,
    )
    .await?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| anyhow::anyhow!("Invalid credential secret response"))?;
    if value["type"].as_str() != Some("kubernetes.io/service-account-token")
        || value["metadata"]["annotations"]["kubernetes.io/service-account.name"].as_str()
            != Some(SERVICE_ACCOUNT)
        || (generation.is_some()
            && value["metadata"]["annotations"]["deplj.io/managed-cluster"].as_str()
                != Some(rotation.cluster_id.to_string().as_str()))
    {
        bail!("The credential secret is outside the managed rotation");
    }
    Ok(Some(value))
}

#[cfg(unix)]
async fn wait_for_token(rotation: &RotationIdentity) -> Result<Value> {
    for _ in 0..30 {
        if let Some(value) = read_secret(rotation, Some(rotation.generation)).await?
            && value
                .pointer("/data/token")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty())
            && value
                .pointer("/data/ca.crt")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty())
        {
            return Ok(value);
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    bail!("The replacement service-account token was not populated")
}

#[cfg(unix)]
fn credential(secret: &Value) -> Result<(String, Zeroizing<String>)> {
    let field = |key| {
        secret["data"][key]
            .as_str()
            .filter(|v| !v.is_empty())
            .context("The credential secret is incomplete")
    };
    let ca = field("ca.crt")?;
    let token = Zeroizing::new(
        String::from_utf8(
            STANDARD
                .decode(field("token")?)
                .map_err(|_| anyhow::anyhow!("The credential token is invalid"))?,
        )
        .map_err(|_| anyhow::anyhow!("The credential token is invalid"))?,
    );
    if token.is_empty()
        || token.len() > 16 * 1024
        || token
            .bytes()
            .any(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')))
    {
        bail!("The credential token has an invalid format");
    }
    Ok((ca.into(), token))
}

#[cfg(unix)]
fn require_fingerprint(token: &str, fingerprint: &str) -> Result<()> {
    if !constant_time_eq::constant_time_eq(
        token_fingerprint(token.as_bytes()).as_bytes(),
        fingerprint.as_bytes(),
    ) {
        bail!("The credential secret does not match the stored fingerprint");
    }
    Ok(())
}

#[cfg(unix)]
async fn ensure_authenticated(token: &str) -> Result<()> {
    let request = Zeroizing::new(format!(
        r#"{{"apiVersion":"authentication.k8s.io/v1","kind":"TokenReview","spec":{{"token":"{token}"}}}}"#
    ));
    let bytes = secret_command(
        &["create", "-f", "-", "-o", "json"],
        Some(request.as_bytes()),
    )
    .await?;
    let review: Value = serde_json::from_slice(&bytes)
        .map_err(|_| anyhow::anyhow!("Invalid credential authentication review"))?;
    let expected = format!("system:serviceaccount:{CONTROL_NAMESPACE}:{SERVICE_ACCOUNT}");
    if review
        .pointer("/status/authenticated")
        .and_then(Value::as_bool)
        != Some(true)
        || review
            .pointer("/status/user/username")
            .and_then(Value::as_str)
            != Some(&expected)
    {
        bail!("The replacement does not authenticate as the scoped service account");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revocation_refuses_same_generation_or_same_token() {
        let rotation = RotationIdentity {
            cluster_id: Uuid::new_v4(),
            installation_id: Uuid::new_v4(),
            generation: Uuid::new_v4(),
            advertise_address: "192.0.2.10".parse().unwrap(),
        };
        let mut input = RevokeCredentialInput {
            previous_generation: None,
            previous_fingerprint: token_fingerprint(b"old"),
            replacement_fingerprint: token_fingerprint(b"new"),
            rotation,
        };
        assert!(validate_revoke(&input).is_ok());
        input.previous_generation = Some(input.rotation.generation);
        assert!(validate_revoke(&input).is_err());
        input.previous_generation = None;
        input.previous_fingerprint = input.replacement_fingerprint.clone();
        assert!(validate_revoke(&input).is_err());
    }
}
