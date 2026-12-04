use super::{
    ApiError, ApiResult, AppState, UserSession, audit, require_auth, require_auth_with_demo_policy,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::{get, put},
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Row, sqlite::SqliteRow};
use uuid::Uuid;

use super::approval_flags::Observation;
use crate::adapters::{CheckGateFlag, fetch_checkgate_snapshot};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/environments/{id}/checkgate", put(update_link))
        .route("/environments/{id}/checkgate/flags", get(list_flags))
}

pub(super) fn summary(row: &SqliteRow) -> Option<Value> {
    let raw = row.try_get::<Option<&str>, _>("checkgate").ok()??;
    serde_json::from_str(raw).ok()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkInput {
    integration_id: Value,
}

async fn update_link(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<LinkInput>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let integration = match &input.integration_id {
        Value::Null => None,
        Value::String(value) if !value.is_empty() => Some(value.as_str()),
        _ => {
            return Err(ApiError::bad_request(
                "Select a CheckGate connection or null",
            ));
        }
    };
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let environment = sqlx::query(
        "SELECT e.checkgate_integration_id,
                EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=e.id) AS preview
         FROM environments e JOIN projects p ON p.id=e.project_id
         WHERE e.id=? AND p.status!='pending_deletion'",
    )
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("Environment not found"))?;
    if environment.get::<bool, _>("preview") {
        return Err(ApiError::conflict(
            "Branch previews cannot be linked to CheckGate",
        ));
    }
    if environment.get::<Option<&str>, _>("checkgate_integration_id") == integration {
        return Ok(StatusCode::NO_CONTENT);
    }
    if let Some(integration) = integration {
        let eligible: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM integrations WHERE id=? AND kind='checkgate'
                AND status='connected' AND checkgate_environment_id IS NOT NULL)",
        )
        .bind(integration)
        .fetch_one(&mut *tx)
        .await?;
        if !eligible {
            return Err(ApiError::bad_request(
                "Select a tested CheckGate environment connection",
            ));
        }
    }

    sqlx::query("UPDATE environments SET checkgate_integration_id=?,updated_at=? WHERE id=?")
        .bind(integration)
        .bind(Utc::now().to_rfc3339())
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "environment.checkgate_link",
        "environment",
        Some(&id),
        "success",
        json!({"integration_id":integration}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(sqlx::FromRow)]
pub(super) struct LinkedConnection {
    id: String,
    updated_at: String,
    status: String,
    base_url: String,
    checkgate_environment_id: String,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
}

async fn linked_connection(
    state: &AppState,
    id: &str,
    user: &UserSession,
) -> ApiResult<LinkedConnection> {
    sqlx::query_as(
        "SELECT i.id,i.updated_at,i.status,i.base_url,i.checkgate_environment_id,s.nonce,s.ciphertext
         FROM environments e JOIN projects p ON p.id=e.project_id
         JOIN integrations i ON i.id=e.checkgate_integration_id
         JOIN integration_secrets k ON k.integration_id=i.id AND k.purpose='credential'
         JOIN secrets s ON s.id=k.secret_id
         WHERE e.id=? AND p.status!='pending_deletion'
           AND i.kind='checkgate' AND i.base_url IS NOT NULL AND i.checkgate_environment_id IS NOT NULL
           AND (? OR (? AND EXISTS(SELECT 1 FROM project_memberships m WHERE m.group_id=p.group_id AND m.user_id=?)))",
    )
    .bind(id)
    .bind(user.role == "owner")
    .bind(user.role == "member")
    .bind(&user.user_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("Linked CheckGate environment not found"))
}

#[derive(Deserialize)]
struct FlagQuery {
    connection_id: Option<String>,
    review_id: Option<String>,
    runtime: Option<String>,
    policy_revision: Option<i64>,
}

async fn list_flags(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<FlagQuery>,
) -> ApiResult<impl IntoResponse> {
    let user = require_auth_with_demo_policy(&headers, &state, false, false).await?;
    if state.config.demo_mode {
        return Err(ApiError::forbidden(
            "Live CheckGate flags are unavailable in demo mode",
        ));
    }
    let (connection, flags) =
        read_live_flags(&state, &id, &user, query.connection_id.as_deref(), None).await?;
    let checked_at = Utc::now();
    let observation = query
        .review_id
        .zip(query.runtime)
        .and_then(|(review_id, runtime)| {
            Observation {
                reviewer: user.user_id,
                environment: id,
                integration: connection.id,
                remote_environment: connection.checkgate_environment_id,
                runtime,
                review_id,
                policy_revision: query.policy_revision,
                observed_at: checked_at,
                flags: flags.clone(),
            }
            .seal(&state.vault)
        });
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "items": flags, "checked_at": checked_at, "observation": observation })),
    ))
}

pub(super) async fn read_live_flags(
    state: &AppState,
    id: &str,
    user: &UserSession,
    connection_id: Option<&str>,
    remote_environment: Option<&str>,
) -> ApiResult<(LinkedConnection, Vec<CheckGateFlag>)> {
    let connection = linked_connection(state, id, user).await?;
    let link_changed =
        || ApiError::conflict("The original CheckGate environment is no longer linked");
    if connection_id.is_some_and(|id| id != connection.id)
        || remote_environment.is_some_and(|id| id != connection.checkgate_environment_id)
    {
        return Err(link_changed());
    }
    let needs_test = || ApiError::conflict("Test the linked CheckGate connection in Integrations");
    if connection.status != "connected" {
        return Err(needs_test());
    }
    let expected =
        Uuid::parse_str(&connection.checkgate_environment_id).map_err(|_| needs_test())?;
    let secret = state
        .vault
        .decrypt(&connection.nonce, &connection.ciphertext)?;
    let key = std::str::from_utf8(&secret).map_err(|_| needs_test())?;
    let snapshot = fetch_checkgate_snapshot(&connection.base_url, key, Some(expected))
        .await
        .map_err(|detail| ApiError {
            status: StatusCode::BAD_GATEWAY,
            code: "checkgate_unavailable",
            message: detail.into(),
        })?;
    let current = linked_connection(state, id, user).await?;
    if current.id != connection.id || current.updated_at != connection.updated_at {
        return Err(link_changed());
    }
    Ok((connection, snapshot.flags))
}
