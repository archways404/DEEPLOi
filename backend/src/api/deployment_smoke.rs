use super::{ApiError, ApiResult, AppState, audit, require_auth};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqliteConnection;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/environments/{id}/smoke-check", get(config).put(save))
}

async fn ensure_environment(db: &mut SqliteConnection, id: &str) -> ApiResult<()> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM environments e JOIN projects p ON p.id=e.project_id
         WHERE e.id=? AND p.status!='pending_deletion'
           AND NOT EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=e.id))",
    )
    .bind(id)
    .fetch_one(db)
    .await?;
    if exists {
        Ok(())
    } else {
        Err(ApiError::not_found("Deployment environment not found"))
    }
}

async fn config(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let mut db = state.db.acquire().await?;
    ensure_environment(&mut db, &id).await?;
    let url: Option<String> =
        sqlx::query_scalar("SELECT url FROM environment_smoke_checks WHERE environment_id=?")
            .bind(&id)
            .fetch_optional(&mut *db)
            .await?;
    Ok(Json(json!({"url":url})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SmokeCheckInput {
    url: Value,
}

async fn save(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<SmokeCheckInput>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let url = match input.url {
        Value::Null => None,
        Value::String(raw) => {
            Some(crate::deployment_smoke::validate_url(&raw).ok_or_else(|| {
                ApiError::bad_request(
                    "Enter an HTTP(S) URL without credentials, query, or fragment",
                )
            })?)
        }
        _ => return Err(ApiError::bad_request("Enter a URL or null")),
    };
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    ensure_environment(&mut tx, &id).await?;
    if let Some(url) = &url {
        sqlx::query("INSERT INTO environment_smoke_checks(environment_id,url) VALUES (?,?) ON CONFLICT(environment_id) DO UPDATE SET url=excluded.url")
            .bind(&id).bind(url).execute(&mut *tx).await?;
    } else {
        sqlx::query("DELETE FROM environment_smoke_checks WHERE environment_id=?")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
    }
    audit(
        &mut *tx,
        "user",
        Some(&user.user_id),
        "environment.smoke_check",
        "environment",
        Some(&id),
        "success",
        json!({"enabled":url.is_some()}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
