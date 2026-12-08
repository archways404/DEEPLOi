use std::time::Duration;

use anyhow::Context;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::*;
use crate::host_rotation::{
    RevokeCredentialInput, RotationIdentity, credential_secret_name, token_fingerprint,
};

static ROTATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(sqlx::FromRow)]
struct StoredCredential {
    secret_id: String,
    helper_instance_id: String,
    server_url: String,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
}

#[derive(sqlx::FromRow)]
struct RotationRecord {
    generation: String,
    previous_generation: Option<String>,
    previous_fingerprint: String,
    plan_id: String,
    phase: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ConfirmRotation {
    confirmation: String,
}

async fn require_rotation_owner(
    headers: &HeaderMap,
    state: &AppState,
    mutation: bool,
) -> ApiResult<UserSession> {
    let owner = require_auth(headers, state, mutation).await?;
    if owner.role != "owner" || state.config.demo_mode || state.config.public_demo {
        return Err(ApiError::forbidden(
            "Native credential rotation requires the installation owner",
        ));
    }
    Ok(owner)
}

async fn stored_credential(state: &AppState, cluster_id: Uuid) -> ApiResult<StoredCredential> {
    sqlx::query_as(
        "SELECT s.id secret_id,m.helper_instance_id,c.server_url,s.nonce,s.ciphertext FROM clusters c \
         JOIN managed_cluster_installations m ON m.cluster_id=c.id \
         JOIN secrets s ON s.id=c.kubeconfig_secret_id AND s.scope_type='cluster' AND s.scope_id=c.id AND s.name='kubeconfig' \
         WHERE c.id=? AND c.ownership_class='managed' AND c.distribution='k3s' AND m.lifecycle_status='healthy'",
    )
    .bind(cluster_id.to_string())
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::conflict("Rotation requires a healthy native k3s registration and stored credential"))
}

async fn rotation_record(state: &AppState, cluster_id: Uuid) -> ApiResult<Option<RotationRecord>> {
    Ok(sqlx::query_as(
        "SELECT generation,previous_generation,previous_fingerprint,plan_id,phase \
                      FROM managed_cluster_credential_rotations WHERE cluster_id=?",
    )
    .bind(cluster_id.to_string())
    .fetch_optional(&state.db)
    .await?)
}

fn plan_id(cluster_id: Uuid, stored: &StoredCredential, previous: Option<Uuid>) -> String {
    let name = credential_secret_name(previous);
    hex::encode(Sha256::digest(format!(
        "native-k3s-rotation/v1:{cluster_id}:{}:{}:{}:{name}",
        stored.secret_id, stored.helper_instance_id, stored.server_url
    )))
}

fn generation(value: Option<&str>) -> anyhow::Result<Option<Uuid>> {
    value
        .map(Uuid::parse_str)
        .transpose()
        .context("Invalid stored native credential generation")
}

fn review(
    cluster_id: Uuid,
    stored: &StoredCredential,
    record: Option<&RotationRecord>,
) -> ApiResult<Value> {
    let pending = record.filter(|record| record.phase != "completed");
    let previous = generation(match pending {
        Some(record) => record.previous_generation.as_deref(),
        None => record.map(|record| record.generation.as_str()),
    })?;
    let plan = pending
        .map(|record| record.plan_id.clone())
        .unwrap_or_else(|| plan_id(cluster_id, stored, previous));
    Ok(json!({
        "cluster_id":cluster_id,
        "endpoint":stored.server_url,
        "service_account":"deplj-system/deplj-control-plane",
        "previous_secret":credential_secret_name(previous),
        "phase":pending.map(|record| record.phase.as_str()).unwrap_or("ready"),
        "confirmation":format!("rotate:{plan}"),
        "actions":[
            "Create and probe a replacement token with the existing service account permissions",
            "Persist the verified replacement in the DEEPLOi vault",
            "Probe the stored replacement and revoke the previous token secret"
        ]
    }))
}

pub(super) async fn review_rotation(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(cluster_id): Path<Uuid>,
) -> ApiResult<axum::Json<Value>> {
    require_rotation_owner(&headers, &state, false).await?;
    let stored = stored_credential(&state, cluster_id).await?;
    let record = rotation_record(&state, cluster_id).await?;
    Ok(axum::Json(review(cluster_id, &stored, record.as_ref())?))
}

fn token_of(kubeconfig: &[u8]) -> anyhow::Result<String> {
    let document: serde_yaml::Value = serde_yaml::from_slice(kubeconfig)
        .map_err(|_| anyhow::anyhow!("Invalid native kubeconfig"))?;
    let token = document["users"]
        .as_sequence()
        .and_then(|users| {
            users
                .iter()
                .find(|user| user["name"].as_str() == Some("deplj-control-plane"))
        })
        .and_then(|user| user["user"]["token"].as_str())
        .filter(|token| !token.is_empty())
        .context("The native kubeconfig has no service-account token")?;
    Ok(token_fingerprint(token.as_bytes()))
}

fn validate_profile(kubeconfig: &[u8], server: &str) -> anyhow::Result<()> {
    let profile = kubernetes::validate_kubeconfig(kubeconfig, None)
        .map_err(|_| anyhow::anyhow!("Invalid native credential profile"))?;
    if profile.context_name != "deplj-managed"
        || profile.auth_mode != "token"
        || profile.server_url != server
    {
        anyhow::bail!("The credential profile does not match the managed cluster");
    }
    Ok(())
}

async fn verify_replacement(
    state: &AppState,
    kubeconfig: &[u8],
    server: &str,
) -> anyhow::Result<()> {
    validate_profile(kubeconfig, server)?;
    let args = ["get", "nodes", "-o", "name", "--request-timeout=10s"].map(str::to_owned);
    let response = kubernetes::run_with_kubeconfig(
        state,
        Zeroizing::new(kubeconfig.to_vec()),
        None,
        &args,
        Duration::from_secs(15),
    )
    .await
    .map_err(|_| anyhow::anyhow!("Could not verify the replacement kubeconfig"))?;
    if !response.success
        || !response
            .stdout
            .lines()
            .any(|line| line.starts_with("node/"))
    {
        anyhow::bail!("The replacement credential could not read the native node");
    }
    Ok(())
}

pub(super) async fn execute_rotation(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(cluster_id): Path<Uuid>,
    axum::Json(input): axum::Json<ConfirmRotation>,
) -> ApiResult<axum::Json<Value>> {
    let owner = require_rotation_owner(&headers, &state, true).await?;
    let _guard = ROTATION
        .try_lock()
        .map_err(|_| ApiError::conflict("Another native credential rotation is running"))?;
    let stored = stored_credential(&state, cluster_id).await?;
    let mut record = rotation_record(&state, cluster_id).await?;
    if let Some(record) = record.as_ref()
        && record.phase == "completed"
        && input.confirmation == format!("rotate:{}", record.plan_id)
    {
        return Ok(axum::Json(json!({
            "cluster_id":cluster_id,"generation":record.generation,"phase":"completed"
        })));
    }
    let reviewed = review(cluster_id, &stored, record.as_ref())?;
    if reviewed["confirmation"].as_str() != Some(&input.confirmation) {
        return Err(ApiError::conflict(
            "Review the current native rotation and enter its exact confirmation",
        ));
    }

    let install = stored
        .helper_instance_id
        .strip_prefix("local:")
        .context("Native install identity missing")?;
    let installation_id = Uuid::parse_str(install).context("Invalid native install identity")?;
    let address = stored
        .server_url
        .strip_prefix("https://")
        .and_then(|value| value.strip_suffix(":6443"))
        .context("Invalid native Kubernetes endpoint")?
        .parse::<std::net::Ipv4Addr>()
        .context("Invalid native Kubernetes address")?;
    let old_config = state.vault.decrypt(&stored.nonce, &stored.ciphertext)?;
    validate_profile(&old_config, &stored.server_url)?;
    let stored_fingerprint = token_of(&old_config)?;
    if record
        .as_ref()
        .is_none_or(|record| record.phase == "completed")
    {
        let previous = record.take().map(|record| record.generation);
        let id = Uuid::now_v7().to_string();
        let plan_id = input
            .confirmation
            .strip_prefix("rotate:")
            .context("Invalid rotation confirmation")?;
        sqlx::query("INSERT INTO managed_cluster_credential_rotations VALUES (?,?,?,?,?,'preparing') \
                     ON CONFLICT(cluster_id) DO UPDATE SET generation=excluded.generation, \
                     previous_generation=excluded.previous_generation,previous_fingerprint=excluded.previous_fingerprint, \
                     plan_id=excluded.plan_id,phase=excluded.phase")
            .bind(cluster_id.to_string()).bind(&id).bind(&previous).bind(&stored_fingerprint).bind(plan_id)
            .execute(&state.db).await?;
        record = Some(RotationRecord {
            generation: id,
            previous_generation: previous,
            previous_fingerprint: stored_fingerprint.clone(),
            plan_id: plan_id.into(),
            phase: "preparing".into(),
        });
    }
    let record = record.context("Rotation state is missing")?;
    let identity = RotationIdentity {
        installation_id,
        cluster_id,
        generation: Uuid::parse_str(&record.generation).context("Invalid rotation generation")?,
        advertise_address: address,
    };

    let phase = if record.phase == "preparing" {
        if record.previous_fingerprint != stored_fingerprint {
            return Err(ApiError::conflict(
                "The original vault credential changed during rotation",
            ));
        }
        let mut prepared =
            host_client::request(HostOperation::PrepareCredentialRotation(identity.clone()))
                .await?;
        let kubeconfig = prepared
            .get_mut("kubeconfig")
            .and_then(|value| match value.take() {
                Value::String(value) => Some(Zeroizing::new(value)),
                _ => None,
            })
            .context("The host helper did not return a replacement credential")?;
        check_evidence(&prepared, &identity)?;
        if token_of(kubeconfig.as_bytes())? == stored_fingerprint {
            return Err(anyhow::anyhow!("The helper returned the original credential").into());
        }
        verify_replacement(&state, kubeconfig.as_bytes(), &stored.server_url).await?;
        let (nonce, ciphertext) = state.vault.encrypt(kubeconfig.as_bytes())?;
        let mut tx = state.db.begin().await?;
        let credential = sqlx::query("UPDATE secrets SET nonce=?,ciphertext=?,updated_at=? WHERE id=? AND nonce=? AND ciphertext=? \
                                     AND id=(SELECT kubeconfig_secret_id FROM clusters WHERE id=?)")
            .bind(nonce).bind(ciphertext).bind(Utc::now().to_rfc3339()).bind(&stored.secret_id)
            .bind(&stored.nonce).bind(&stored.ciphertext).bind(cluster_id.to_string())
            .execute(&mut *tx).await?;
        if credential.rows_affected() != 1 {
            return Err(ApiError::conflict(
                "The vault credential changed during rotation",
            ));
        }
        let journal = sqlx::query("UPDATE managed_cluster_credential_rotations SET phase='switched' WHERE cluster_id=? AND generation=? AND phase='preparing'")
            .bind(cluster_id.to_string()).bind(&record.generation).execute(&mut *tx).await?;
        if journal.rows_affected() != 1 {
            return Err(ApiError::conflict(
                "Rotation journal changed before switching credentials",
            ));
        }
        tx.commit().await?;
        "switched"
    } else {
        verify_replacement(&state, &old_config, &stored.server_url).await?;
        let evidence = host_client::request(HostOperation::RevokePreviousCredential(
            RevokeCredentialInput {
                rotation: identity.clone(),
                previous_generation: generation(record.previous_generation.as_deref())?,
                previous_fingerprint: record.previous_fingerprint,
                replacement_fingerprint: stored_fingerprint,
            },
        ))
        .await?;
        check_evidence(&evidence, &identity)?;
        if evidence["revoked"].as_bool() != Some(true) {
            return Err(anyhow::anyhow!("The host helper did not confirm revocation").into());
        }
        sqlx::query("UPDATE managed_cluster_credential_rotations SET phase='completed' WHERE cluster_id=? AND generation=? AND phase='switched'")
            .bind(cluster_id.to_string()).bind(&record.generation).execute(&state.db).await?;
        "completed"
    };
    audit(
        &state.db,
        "user",
        Some(&owner.user_id),
        "cluster.managed.rotate_credential",
        "cluster",
        Some(&cluster_id.to_string()),
        "success",
        json!({"generation":record.generation,"phase":phase}),
    )
    .await?;
    Ok(axum::Json(
        json!({"cluster_id":cluster_id,"generation":record.generation,"phase":phase}),
    ))
}

fn check_evidence(evidence: &Value, identity: &RotationIdentity) -> anyhow::Result<()> {
    if evidence["cluster_id"].as_str() != Some(identity.cluster_id.to_string().as_str())
        || evidence["generation"].as_str() != Some(identity.generation.to_string().as_str())
    {
        anyhow::bail!("Host credential evidence does not match the reviewed rotation");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_progress_review_resumes_and_completed_review_advances() {
        let cluster = Uuid::new_v4();
        let stored = StoredCredential {
            secret_id: Uuid::new_v4().to_string(),
            helper_instance_id: format!("local:{}", Uuid::new_v4()),
            server_url: "https://192.0.2.10:6443".into(),
            nonce: vec![],
            ciphertext: vec![],
        };
        let initial = review(cluster, &stored, None).unwrap();
        let mut record = RotationRecord {
            generation: Uuid::new_v4().to_string(),
            previous_generation: None,
            previous_fingerprint: "a".repeat(64),
            plan_id: plan_id(cluster, &stored, None),
            phase: "switched".into(),
        };
        let resumed = review(cluster, &stored, Some(&record)).unwrap();
        assert_eq!(resumed["confirmation"], initial["confirmation"]);
        assert_eq!(resumed["previous_secret"], "deplj-control-plane-token");
        assert_eq!(resumed["phase"], "switched");

        record.phase = "completed".into();
        let next = review(cluster, &stored, Some(&record)).unwrap();
        assert_eq!(next["phase"], "ready");
        assert_ne!(next["confirmation"], initial["confirmation"]);
        assert_ne!(next["previous_secret"], initial["previous_secret"]);
    }
}
