use super::{
    ApiError, ApiResult, AppState, UserSession, audit, project_access, require_auth,
    require_auth_with_demo_policy,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Row, SqliteConnection};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/project-groups/{group}/approval-history", get(history))
        .route(
            "/project-groups/{group}/releases/{release}/reject-approval",
            post(reject),
        )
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
    checkgate_observation: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RejectInput {
    policy_revision: i64,
    reason: String,
}

pub(super) fn rejection_reason(reason: &str) -> ApiResult<&str> {
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > 500 {
        return Err(ApiError::bad_request(
            "Enter a rejection reason of up to 500 characters",
        ));
    }
    Ok(reason)
}

pub(super) async fn reviewer_role(
    connection: &mut SqliteConnection,
    group: &str,
    user: &UserSession,
) -> ApiResult<String> {
    if user.role == "member" {
        return project_access::membership(connection, group, &user.user_id).await;
    }
    super::require_owner(user.clone())?;
    super::ensure_project_group_exists(connection, Some(group)).await?;
    Ok(user.role.clone())
}

pub(super) async fn require_reviewer(
    connection: &mut SqliteConnection,
    group: &str,
    user: &UserSession,
) -> ApiResult<()> {
    if matches!(
        reviewer_role(connection, group, user).await?.as_str(),
        "owner" | "admin"
    ) {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "A project administrator must review this deployment",
    ))
}

async fn approve(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, release)): Path<(String, String)>,
    Json(input): Json<ApprovalInput>,
) -> ApiResult<Json<Value>> {
    let count = review_release(
        &state,
        &headers,
        &group,
        &release,
        input.policy_revision,
        None,
        input.checkgate_observation.as_deref(),
    )
    .await?;
    Ok(Json(json!({"approval_count":count})))
}

async fn reject(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, release)): Path<(String, String)>,
    Json(input): Json<RejectInput>,
) -> ApiResult<StatusCode> {
    let reason = rejection_reason(&input.reason)?;
    review_release(
        &state,
        &headers,
        &group,
        &release,
        input.policy_revision,
        Some(reason),
        None,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn review_release(
    state: &AppState,
    headers: &HeaderMap,
    group: &str,
    release: &str,
    policy_revision: i64,
    reason: Option<&str>,
    observation: Option<&str>,
) -> ApiResult<i64> {
    let user = require_auth_with_demo_policy(headers, state, true, false).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    require_reviewer(&mut tx, group, &user).await?;
    let rule = sqlx::query(
        "SELECT s.*,p.name subject,e.name environment_name,r.commit_sha FROM docker_review_decisions s
         JOIN releases r ON r.id=s.release_id JOIN projects p ON p.id=r.project_id JOIN environments e ON e.id=s.environment_id
         WHERE s.release_id=? AND s.group_id=? AND p.status!='pending_deletion'
           AND NOT EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=s.environment_id)",
    )
    .bind(release)
    .bind(group)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("Release not found in this project"))?;
    let revision: i64 = rule.get("approval_revision");
    if rule.get::<String, _>("status") != "ready"
        || rule.get::<i64, _>("required_reviewers") == 0
        || revision != policy_revision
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
            "The person who requested the release cannot review it",
        ));
    }
    let (action, inserted) = if reason.is_some() {
        let inserted = sqlx::query("INSERT INTO deployment_rejections(docker_release_id) VALUES (?) ON CONFLICT DO NOTHING")
            .bind(release).execute(&mut *tx).await?;
        ("deployment_approval.reject", inserted)
    } else {
        if rule.get::<bool, _>("approval_rejected") {
            return Err(ApiError::conflict(
                "Deployment was rejected. Request a fresh review.",
            ));
        }
        let inserted = sqlx::query(
            "INSERT INTO release_approvals(release_id,reviewer_id,policy_revision,created_at)
             VALUES (?,?,?,?) ON CONFLICT DO NOTHING",
        )
        .bind(release)
        .bind(&user.user_id)
        .bind(revision)
        .bind(Utc::now().to_rfc3339())
        .execute(&mut *tx)
        .await?;
        ("deployment_approval.approve", inserted)
    };
    if inserted.rows_affected() != 0 {
        let observation_id = if reason.is_none() {
            super::approval_flags::record(
                &mut tx,
                &state.vault,
                &user,
                super::approval_flags::ReviewTarget {
                    group,
                    environment: rule.get("environment_id"),
                    runtime: "docker",
                    id: release,
                    policy_revision: Some(revision),
                },
                observation,
            )
            .await?
        } else {
            None
        };
        audit(&mut *tx, "user", Some(&user.user_id), action, "release", Some(release), "success", json!({
            "group_id":group,"policy_revision":revision,"reason":reason,"flag_observation_id":observation_id,
            "subject":rule.get::<&str,_>("subject"),"environment":rule.get::<&str,_>("environment_name"),"revision":rule.get::<&str,_>("commit_sha")
        })).await?;
    }
    let count: i64 =
        sqlx::query_scalar("SELECT approval_count FROM release_approval_status WHERE release_id=?")
            .bind(release)
            .fetch_one(&mut *tx)
            .await?;
    tx.commit().await?;
    Ok(count)
}

#[derive(Deserialize)]
struct HistoryQuery {
    before: Option<i64>,
}

#[derive(Serialize, sqlx::FromRow)]
struct HistoryEntry {
    id: i64,
    action: String,
    actor: Option<String>,
    target_id: String,
    subject: Option<String>,
    environment: Option<String>,
    revision: Option<String>,
    reason: Option<String>,
    flag_observation_id: Option<String>,
    created_at: String,
}

async fn history(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(group): Path<String>,
    Query(query): Query<HistoryQuery>,
) -> ApiResult<Json<Value>> {
    const PAGE_SIZE: usize = 30;
    let user = require_auth_with_demo_policy(&headers, &state, false, false).await?;
    let mut tx = state.db.begin().await?;
    reviewer_role(&mut tx, &group, &user).await?;
    let mut entries = sqlx::query_as::<_, HistoryEntry>(
        "SELECT a.id,a.action,u.username actor,a.target_id,a.created_at,
                COALESCE(json_extract(a.detail_json,'$.subject'),p.name,k.application) subject,
                COALESCE(json_extract(a.detail_json,'$.environment'),e.name,ke.name) environment,
                COALESCE(json_extract(a.detail_json,'$.revision'),r.commit_sha,k.manifest_hash) revision,
                CASE WHEN a.action IN ('deployment_approval.reject','kubernetes_approval.reject')
                    THEN json_extract(a.detail_json,'$.reason') END reason,
                json_extract(a.detail_json,'$.flag_observation_id') flag_observation_id
         FROM audit_events a LEFT JOIN users u ON a.actor_type='user' AND u.id=a.actor_id
         LEFT JOIN releases r ON a.target_type='release' AND r.id=a.target_id
              AND EXISTS(SELECT 1 FROM projects p WHERE p.id=r.project_id AND p.group_id=?1)
         LEFT JOIN projects p ON p.id=r.project_id
         LEFT JOIN environments e ON e.id=r.environment_id
         LEFT JOIN kubernetes_deployment_requests k ON a.target_type='kubernetes_deployment_request' AND k.id=a.target_id
              AND EXISTS(SELECT 1 FROM environments e JOIN projects p ON p.id=e.project_id
                         WHERE e.id=k.environment_id AND p.group_id=?1)
         LEFT JOIN environments ke ON ke.id=k.environment_id
         WHERE json_extract(a.detail_json,'$.group_id')=?1 AND a.id<?2 AND a.target_id IS NOT NULL
           AND a.action IN ('deployment_approval.approve','deployment_approval.reject','deployment_approval.renew',
                             'kubernetes_approval.request','kubernetes_approval.approve','kubernetes_approval.reject','kubernetes_approval.apply')
         ORDER BY a.id DESC LIMIT ?3",
    ).bind(&group).bind(query.before.unwrap_or(i64::MAX)).bind((PAGE_SIZE+1) as i64).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let next = if entries.len() > PAGE_SIZE {
        entries.truncate(PAGE_SIZE);
        entries.last().map(|entry| entry.id)
    } else {
        None
    };
    Ok(Json(json!({"items":entries,"next_before":next})))
}

async fn renew(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, release)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let owner = require_auth(&headers, &state, true).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let renewal = sqlx::query(
        "SELECT e.approval_revision,p.name subject,e.name environment_name,r.commit_sha FROM docker_review_decisions s
         JOIN releases r ON r.id=s.release_id
         JOIN environments e ON e.id=s.environment_id JOIN projects p ON p.id=e.project_id
         WHERE s.release_id=? AND s.group_id=? AND s.status='ready' AND s.required_reviewers>0
           AND (s.approval_expired OR s.approval_rejected) AND e.runtime_engine='docker' AND p.status!='pending_deletion'
           AND NOT EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=e.id)",
    )
    .bind(&release)
    .bind(&group)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| {
        ApiError::conflict("Only a ready release with expired or rejected approval can be renewed")
    })?;
    sqlx::query("DELETE FROM deployment_rejections WHERE docker_release_id=?")
        .bind(&release)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM docker_approval_renewals WHERE release_id=?")
        .bind(&release)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO docker_approval_renewals(release_id,policy_revision) VALUES (?,?)")
        .bind(&release)
        .bind(renewal.get::<i64, _>("approval_revision"))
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
        json!({"group_id":group,"subject":renewal.get::<&str,_>("subject"),"environment":renewal.get::<&str,_>("environment_name"),"revision":renewal.get::<&str,_>("commit_sha")}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
