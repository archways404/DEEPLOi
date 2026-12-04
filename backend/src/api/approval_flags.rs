use std::collections::{BTreeMap, BTreeSet};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use super::{
    ApiError, ApiResult, AppState, UserSession, checkgate, deployment_approvals,
    require_auth_with_demo_policy,
};
use crate::{adapters::CheckGateFlag, security::SecretVault};

const MAX_OBSERVATION_BYTES: usize = 262_144;
const NONCE_BYTES: usize = 24;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route(
        "/project-groups/{group}/flag-observations/{id}",
        get(history),
    )
}

#[derive(Serialize, Deserialize)]
pub(super) struct Observation {
    pub(super) reviewer: String,
    pub(super) environment: String,
    pub(super) integration: String,
    pub(super) remote_environment: String,
    pub(super) runtime: String,
    pub(super) review_id: String,
    pub(super) policy_revision: Option<i64>,
    pub(super) observed_at: DateTime<Utc>,
    pub(super) flags: Vec<CheckGateFlag>,
}

impl Observation {
    pub(super) fn seal(&self, vault: &SecretVault) -> Option<String> {
        let bytes = serde_json::to_vec(self).ok()?;
        if bytes.len() > MAX_OBSERVATION_BYTES {
            return None;
        }
        let (mut nonce, ciphertext) = vault.encrypt(&bytes).ok()?;
        nonce.extend(ciphertext);
        Some(URL_SAFE_NO_PAD.encode(nonce))
    }

    fn open(vault: &SecretVault, token: &str) -> Option<Self> {
        if token.len() > (MAX_OBSERVATION_BYTES + NONCE_BYTES + 16).div_ceil(3) * 4 {
            return None;
        }
        let bytes = URL_SAFE_NO_PAD.decode(token).ok()?;
        let (nonce, ciphertext) = bytes.split_at_checked(NONCE_BYTES)?;
        let plain = vault.decrypt(nonce, ciphertext).ok()?;
        serde_json::from_slice(&plain).ok()
    }
}

pub(super) struct ReviewTarget<'a> {
    pub group: &'a str,
    pub environment: &'a str,
    pub runtime: &'a str,
    pub id: &'a str,
    pub policy_revision: Option<i64>,
}

pub(super) async fn record(
    tx: &mut SqliteConnection,
    vault: &SecretVault,
    user: &UserSession,
    target: ReviewTarget<'_>,
    token: Option<&str>,
) -> ApiResult<Option<String>> {
    let Some(observation) = token.and_then(|token| Observation::open(vault, token)) else {
        return Ok(None);
    };
    if observation.reviewer != user.user_id
        || observation.environment != target.environment
        || observation.runtime != target.runtime
        || observation.review_id != target.id
        || observation.policy_revision != target.policy_revision
    {
        return Ok(None);
    }
    let id = Uuid::now_v7().to_string();
    let changed = sqlx::query(
        "INSERT INTO approval_flag_observations
         (id,group_id,environment_id,integration_id,checkgate_environment_id,observed_at,flags_json)
         SELECT ?,?,e.id,i.id,i.checkgate_environment_id,?,?
         FROM environments e JOIN integrations i ON i.id=e.checkgate_integration_id
         WHERE e.id=? AND i.id=? AND i.checkgate_environment_id=?",
    )
    .bind(&id)
    .bind(target.group)
    .bind(observation.observed_at.to_rfc3339())
    .bind(serde_json::to_string(&observation.flags).map_err(anyhow::Error::from)?)
    .bind(target.environment)
    .bind(observation.integration)
    .bind(observation.remote_environment)
    .execute(tx)
    .await?
    .rows_affected();
    Ok((changed > 0).then_some(id))
}

fn changes(before: &[CheckGateFlag], current: &[CheckGateFlag]) -> Vec<Value> {
    let mapped = |flags: &[CheckGateFlag]| {
        flags
            .iter()
            .map(|flag| (flag.key.clone(), flag.is_enabled))
            .collect::<BTreeMap<_, _>>()
    };
    let before = mapped(before);
    let current = mapped(current);
    before
        .keys()
        .chain(current.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|name| {
            let from = before.get(name);
            let to = current.get(name);
            (from != to).then(|| json!({"key":name,"before":from,"now":to}))
        })
        .collect()
}

async fn history(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, id)): Path<(String, String)>,
) -> ApiResult<impl IntoResponse> {
    let user = require_auth_with_demo_policy(&headers, &state, false, false).await?;
    if state.config.demo_mode {
        return Err(ApiError::forbidden(
            "Flag history is unavailable in demo mode",
        ));
    }
    let mut db = state.db.acquire().await?;
    deployment_approvals::reviewer_role(&mut db, &group, &user).await?;
    let row = sqlx::query(
        "SELECT environment_id,integration_id,checkgate_environment_id,observed_at,flags_json
         FROM approval_flag_observations WHERE id=? AND group_id=?",
    )
    .bind(&id)
    .bind(&group)
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(|| ApiError::not_found("Flag observation not found"))?;
    drop(db);
    let original: Vec<CheckGateFlag> =
        serde_json::from_str(row.get("flags_json")).map_err(anyhow::Error::from)?;
    let comparison = if let Some(environment) = row.get::<Option<&str>, _>("environment_id") {
        checkgate::read_live_flags(
            &state,
            environment,
            &user,
            Some(row.get("integration_id")),
            Some(row.get("checkgate_environment_id")),
        )
        .await
    } else {
        Err(ApiError::not_found(
            "The original deployment environment was removed",
        ))
    };
    if comparison
        .as_ref()
        .is_err_and(|error| error.status == StatusCode::NOT_FOUND)
    {
        let mut db = state.db.acquire().await?;
        deployment_approvals::reviewer_role(&mut db, &group, &user).await?;
    }
    let (changes, detail) = match comparison {
        Ok((_, current)) => (Some(changes(&original, &current)), None),
        Err(error) => (None, Some(error.message)),
    };
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({
            "items":original,"observed_at":row.get::<&str,_>("observed_at"),"changes":changes,"detail":detail,
        })),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_enabled_state_and_presence() {
        let before: Vec<CheckGateFlag> = serde_json::from_value(json!([
            {"key":"flipped","is_enabled":true},{"key":"removed","is_enabled":true}
        ]))
        .unwrap();
        let after: Vec<CheckGateFlag> = serde_json::from_value(json!([
            {"key":"flipped","is_enabled":false},{"key":"added","is_enabled":true}
        ]))
        .unwrap();
        assert_eq!(
            changes(&before, &after),
            vec![
                json!({"key":"added","before":null,"now":true}),
                json!({"key":"flipped","before":true,"now":false}),
                json!({"key":"removed","before":true,"now":null}),
            ]
        );
    }
}
