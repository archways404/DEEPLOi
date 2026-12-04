use super::{
    ApiError, ApiResult, AppState, audit, project_access, require_auth,
    require_auth_with_demo_policy,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{post, put},
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/project-groups/{group}/environments/{environment}/approval-rule",
            put(save_rule),
        )
        .route(
            "/project-groups/{group}/releases/{release}/approval",
            post(approve),
        )
        .route(
            "/project-groups/{group}/releases/{release}/renew-approval",
            post(renew),
        )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleInput {
    required_reviewers: i64,
    approval_expiry_hours: Option<i64>,
    approval_escalation_hours: Option<i64>,
}

async fn save_rule(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, environment)): Path<(String, String)>,
    Json(input): Json<RuleInput>,
) -> ApiResult<StatusCode> {
    let owner = require_auth(&headers, &state, true).await?;
    if !(0..=3).contains(&input.required_reviewers) {
        return Err(ApiError::bad_request(
            "Choose between zero and three required approvals",
        ));
    }
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let previous: (i64,i64,i64) = sqlx::query_as(
        "SELECT e.required_reviewers,e.approval_expiry_hours,e.approval_escalation_hours FROM environments e JOIN projects p ON p.id=e.project_id
         WHERE e.id=? AND p.group_id=? AND p.status!='pending_deletion'
           AND NOT EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=e.id)",
    )
    .bind(&environment)
    .bind(&group)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("Environment not found in this project"))?;
    let expiry = input.approval_expiry_hours.unwrap_or(previous.1);
    let escalation = input.approval_escalation_hours.unwrap_or(previous.2);
    if !(0..=i64::from(u16::MAX)).contains(&expiry)
        || !(0..=i64::from(u16::MAX)).contains(&escalation)
    {
        return Err(ApiError::bad_request(
            "Use a whole number between 0 and 65,535 hours",
        ));
    }
    if expiry > 0 && escalation >= expiry {
        return Err(ApiError::bad_request(
            "Escalation must take place before expiry",
        ));
    }
    let desired = if input.required_reviewers == 0 {
        (0, 0, 0)
    } else {
        (input.required_reviewers, expiry, escalation)
    };
    if input.required_reviewers > 0 {
        let overlaps: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM environments e JOIN environments other
             ON other.cluster_id=e.cluster_id AND other.kubernetes_namespace=e.kubernetes_namespace
             WHERE e.id=? AND e.runtime_engine='kubernetes' AND other.runtime_engine='kubernetes'
             AND other.id!=e.id AND other.required_reviewers>0)",
        )
        .bind(&environment)
        .fetch_one(&mut *tx)
        .await?;
        if overlaps {
            return Err(ApiError::conflict(
                "Another protected environment already uses this Kubernetes namespace",
            ));
        }
    }
    if previous != desired {
        sqlx::query("UPDATE environments SET required_reviewers=?,approval_expiry_hours=?,approval_escalation_hours=?,approval_revision=approval_revision+1,updated_at=? WHERE id=?")
            .bind(desired.0).bind(desired.1).bind(desired.2)
            .bind(Utc::now().to_rfc3339())
            .bind(&environment)
            .execute(&mut *tx)
            .await?;
        audit(&mut *tx, "user", Some(&owner.user_id), "deployment_approval.rule", "environment",
            Some(&environment), "success", json!({"group_id":group,"previous_reviewers":previous.0,"required_reviewers":desired.0,"approval_expiry_hours":desired.1,"approval_escalation_hours":desired.2})).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovalInput {
    policy_revision: i64,
}

async fn approve(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, release)): Path<(String, String)>,
    Json(input): Json<ApprovalInput>,
) -> ApiResult<Json<Value>> {
    let user = require_auth_with_demo_policy(&headers, &state, true, false).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    if user.role != "owner"
        && (user.role != "member"
            || project_access::membership(&mut tx, &group, &user.user_id).await? != "admin")
    {
        return Err(ApiError::forbidden(
            "A project administrator must approve this release",
        ));
    }
    let rule = sqlx::query(
        "SELECT s.* FROM release_approval_status s
         JOIN releases r ON r.id=s.release_id JOIN projects p ON p.id=r.project_id
         WHERE s.release_id=? AND s.group_id=? AND p.status!='pending_deletion'
           AND NOT EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=s.environment_id)",
    )
    .bind(&release)
    .bind(&group)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("Release not found in this project"))?;
    let revision: i64 = rule.get("approval_revision");
    if rule.get::<String, _>("status") != "ready"
        || rule.get::<i64, _>("required_reviewers") == 0
        || revision != input.policy_revision
    {
        return Err(ApiError::conflict(
            "The release or approval rule changed. Refresh and review it again.",
        ));
    }
    if rule.get::<bool, _>("approval_expired") {
        return Err(ApiError::conflict(
            "Deployment approval expired. Request a fresh review.",
        ));
    }
    if rule.get::<Option<&str>, _>("requested_by") == Some(user.user_id.as_str()) {
        return Err(ApiError::forbidden(
            "The person who requested the release cannot approve it",
        ));
    }
    let inserted = sqlx::query(
        "INSERT INTO release_approvals(release_id,reviewer_id,policy_revision,created_at)
         VALUES (?,?,?,?) ON CONFLICT DO NOTHING",
    )
    .bind(&release)
    .bind(&user.user_id)
    .bind(revision)
    .bind(Utc::now().to_rfc3339())
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() != 0 {
        audit(
            &mut *tx,
            "user",
            Some(&user.user_id),
            "deployment_approval.approve",
            "release",
            Some(&release),
            "success",
            json!({"group_id":group,"policy_revision":revision}),
        )
        .await?;
    }
    let count: i64 =
        sqlx::query_scalar("SELECT approval_count FROM release_approval_status WHERE release_id=?")
            .bind(&release)
            .fetch_one(&mut *tx)
            .await?;
    tx.commit().await?;
    Ok(Json(json!({"approval_count":count})))
}

async fn renew(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, release)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let owner = require_auth(&headers, &state, true).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let policy: i64 = sqlx::query_scalar(
        "SELECT e.approval_revision FROM release_approval_status s
         JOIN environments e ON e.id=s.environment_id JOIN projects p ON p.id=e.project_id
         WHERE s.release_id=? AND s.group_id=? AND s.status='ready' AND s.required_reviewers>0
           AND s.approval_expired AND e.runtime_engine='docker' AND p.status!='pending_deletion'
           AND NOT EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=e.id)",
    )
    .bind(&release)
    .bind(&group)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| {
        ApiError::conflict("Only a ready release with expired approval can be renewed")
    })?;
    sqlx::query("DELETE FROM docker_approval_renewals WHERE release_id=?")
        .bind(&release)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO docker_approval_renewals(release_id,policy_revision) VALUES (?,?)")
        .bind(&release)
        .bind(policy)
        .execute(&mut *tx)
        .await?;
    audit(
        &mut *tx,
        "user",
        Some(&owner.user_id),
        "deployment_approval.renew",
        "release",
        Some(&release),
        "success",
        json!({"group_id":group}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
