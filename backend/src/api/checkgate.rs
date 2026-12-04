use super::{ApiError, ApiResult, AppState, audit, require_auth};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::put,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Row, sqlite::SqliteRow};

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/environments/{id}/checkgate", put(update_link))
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
