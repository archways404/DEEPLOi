use super::{
    ApiError, ApiResult, AppState, ApplyApplicationInput, UserSession, apply_kubernetes_plan,
    audit, deployment_approvals, project_access, require_auth_with_demo_policy,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use crate::application_manifest::{ApplicationManifest, ApplicationPlan};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/project-groups/{group}/kubernetes-approvals/{id}/reject",
            post(reject),
        )
        .route("/project-groups/{group}/kubernetes-approvals", get(list))
        .route(
            "/project-groups/{group}/kubernetes-approvals/{id}/approve",
            post(approve),
        )
        .route(
            "/project-groups/{group}/kubernetes-approvals/{id}/apply",
            post(apply),
        )
}

pub(crate) struct ApprovalTarget<'a> {
    pub environment: Option<&'a str>,
    pub cluster: &'a str,
    pub namespace: &'a str,
}

pub(crate) async fn protected_target(
    connection: &mut SqliteConnection,
    target: ApprovalTarget<'_>,
) -> Result<Option<String>, sqlx::Error> {
    // A protected environment owns its deployment namespace. An unassigned plan
    // must not reach it by choosing a different application name.
    sqlx::query_scalar(
        "SELECT e.id FROM environments e
         WHERE e.runtime_engine='kubernetes' AND e.required_reviewers>0
           AND (e.id=? OR (e.cluster_id=? AND e.kubernetes_namespace=?))
         ORDER BY e.id IS ? ASC, e.id LIMIT 1",
    )
    .bind(target.environment)
    .bind(target.cluster)
    .bind(target.namespace)
    .bind(target.environment)
    .fetch_optional(connection)
    .await
}

pub(super) struct Submission<'a> {
    pub environment: &'a str,
    pub cluster: &'a str,
    pub review: Option<&'a str>,
    pub commit: Option<&'a str>,
    pub manifest: &'a str,
    pub plan: &'a ApplicationPlan,
    pub base_job: Option<&'a str>,
}

pub(super) async fn submit(
    connection: &mut SqliteConnection,
    user: &UserSession,
    input: Submission<'_>,
) -> ApiResult<Value> {
    let (group, revision, environment_name): (Option<String>, i64, String) = sqlx::query_as(
        "SELECT p.group_id,e.approval_revision,e.name FROM environments e JOIN projects p ON p.id=e.project_id
         WHERE e.id=? AND p.status!='pending_deletion'",
    ).bind(input.environment).fetch_one(&mut *connection).await?;
    let group = group.ok_or_else(|| {
        ApiError::conflict("Assign this source to a project before requesting approval")
    })?;
    let previous: Option<String> = sqlx::query_scalar(
        "SELECT id FROM kubernetes_review_decisions WHERE environment_id=? AND job_id IS NULL AND superseded_at IS NULL AND NOT approval_expired AND NOT approval_rejected
           AND policy_revision=? AND manifest_hash=? AND branch_review_id IS ? AND base_job_id IS ?",
    ).bind(input.environment).bind(revision).bind(&input.plan.manifest_hash).bind(input.review)
        .bind(input.base_job).fetch_optional(&mut *connection).await?;
    if let Some(id) = previous {
        return Ok(json!({"status":"awaiting_approval","approval_id":id,"group_id":group}));
    }
    let spec: ApplicationManifest =
        serde_yaml::from_str(input.manifest).map_err(anyhow::Error::from)?;
    let summary = json!({
        "images":spec.spec.services.iter().map(|service| json!({"name":service.name,"image":service.image})).collect::<Vec<_>>(),
        "migrations":spec.spec.migrations.iter().map(|migration| json!({"name":migration.name,"image":migration.image})).collect::<Vec<_>>(),
        "components":input.plan.components,
    });
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE kubernetes_deployment_requests SET superseded_at=? WHERE environment_id=? AND job_id IS NULL AND superseded_at IS NULL")
        .bind(&now).bind(input.environment).execute(&mut *connection).await?;
    sqlx::query("INSERT INTO kubernetes_deployment_requests(id,environment_id,cluster_id,application,namespace,manifest_hash,source_manifest,branch_review_id,commit_sha,review_summary_json,requested_by,policy_revision,base_job_id,created_at)
        VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(&id).bind(input.environment).bind(input.cluster).bind(&input.plan.application).bind(&input.plan.namespace)
        .bind(&input.plan.manifest_hash).bind(input.review.is_none().then_some(input.manifest))
        .bind(input.review).bind(input.commit).bind(summary.to_string()).bind(&user.user_id)
        .bind(revision).bind(input.base_job).bind(&now).execute(&mut *connection).await?;
    audit(connection, "user", Some(&user.user_id), "kubernetes_approval.request", "kubernetes_deployment_request",
        Some(&id), "success", json!({"group_id":group,"environment_id":input.environment,"subject":input.plan.application,"environment":environment_name,"revision":input.plan.manifest_hash})).await?;
    Ok(json!({"status":"awaiting_approval","approval_id":id,"group_id":group}))
}

async fn list(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(group): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = require_auth_with_demo_policy(&headers, &state, false, false).await?;
    let mut tx = state.db.begin().await?;
    let role = deployment_approvals::reviewer_role(&mut tx, &group, &user).await?;
    let rows = sqlx::query(
        "SELECT s.id,s.environment_id,s.application,s.namespace,s.environment_name,s.cluster_name,s.manifest_hash,s.commit_sha,s.expires_at,s.approval_expired,
                s.created_at,s.requested_by,s.required_reviewers,s.approval_count,s.review_summary_json,s.approval_rejected,s.job_id,cg.summary_json checkgate,
                EXISTS(SELECT 1 FROM kubernetes_deployment_votes v WHERE v.request_id=s.id AND v.reviewer_id=?2) AS approved
         FROM kubernetes_review_decisions s
         LEFT JOIN environment_checkgate_links cg ON cg.environment_id=s.environment_id
         LEFT JOIN jobs j ON s.job_id=j.id
         WHERE s.group_id=?1 AND s.started_at IS NULL AND s.superseded_at IS NULL
           AND (s.job_id IS NULL OR j.status IN ('queued','running','retrying'))
           AND s.required_reviewers>0 AND s.policy_revision=s.approval_revision ORDER BY s.created_at DESC",
    ).bind(&group).bind(&user.user_id).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let items = rows.into_iter().map(|row| {
        let required = row.get::<i64,_>("required_reviewers");
        let approvals = row.get::<i64,_>("approval_count");
        let approved = row.get::<bool,_>("approved");
        let expired = row.get::<bool,_>("approval_expired");
        let rejected = row.get::<bool,_>("approval_rejected");
        let queued = row.get::<Option<&str>,_>("job_id").is_some();
        let can_review = !expired && !rejected && matches!(role.as_str(),"admin" | "owner")
            && user.user_id!=row.get::<&str,_>("requested_by");
        let summary: Value = serde_json::from_str(row.get("review_summary_json"))?;
        Ok::<_, serde_json::Error>(json!({
            "id":row.get::<&str,_>("id"),
            "environment_id":row.get::<&str,_>("environment_id"),
            "checkgate":super::checkgate::summary(&row),
            "approval_expired":expired,
            "approval_rejected":rejected,
            "queued":queued,
            "approval_expires_at":row.get::<Option<i64>,_>("expires_at"),
            "application":row.get::<&str,_>("application"),
            "namespace":row.get::<&str,_>("namespace"),
            "environment_name":row.get::<&str,_>("environment_name"),
            "cluster_name":row.get::<&str,_>("cluster_name"),
            "manifest_hash":row.get::<&str,_>("manifest_hash"),
            "commit_sha":row.get::<Option<&str>,_>("commit_sha"),
            "created_at":row.get::<&str,_>("created_at"),
            "summary":summary,
            "required_reviewers":required,
            "approval_count":approvals,
            "approved":approved,
            "can_approve":can_review && !approved && !queued,
            "can_reject":can_review,
            "can_apply":!expired && !rejected && !queued && approvals >= required && matches!(role.as_str(),"admin" | "operator" | "owner"),
        }))
    }).collect::<Result<Vec<_>,_>>().map_err(anyhow::Error::from)?;
    Ok(Json(json!({"items":items})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RejectInput {
    reason: String,
}

#[derive(Deserialize)]
struct ApproveInput {
    checkgate_observation: Option<String>,
}

async fn approve(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, id)): Path<(String, String)>,
    input: Option<Json<Option<ApproveInput>>>,
) -> ApiResult<StatusCode> {
    let observation = input
        .and_then(|Json(input)| input)
        .and_then(|input| input.checkgate_observation);
    review_plan(&state, &headers, &group, &id, None, observation.as_deref()).await
}

async fn reject(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, id)): Path<(String, String)>,
    Json(input): Json<RejectInput>,
) -> ApiResult<StatusCode> {
    let reason = deployment_approvals::rejection_reason(&input.reason)?;
    review_plan(&state, &headers, &group, &id, Some(reason), None).await
}

async fn review_plan(
    state: &AppState,
    headers: &HeaderMap,
    group: &str,
    id: &str,
    reason: Option<&str>,
    observation: Option<&str>,
) -> ApiResult<StatusCode> {
    let user = require_auth_with_demo_policy(headers, state, true, false).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    deployment_approvals::require_reviewer(&mut tx, group, &user).await?;
    let request = sqlx::query(
        "SELECT s.requested_by,s.approval_expired,s.approval_rejected,s.application,s.environment_name,s.manifest_hash,s.environment_id
         FROM kubernetes_review_decisions s LEFT JOIN jobs j ON j.id=s.job_id
         WHERE s.id=? AND s.group_id=? AND s.started_at IS NULL AND s.superseded_at IS NULL
           AND s.required_reviewers>0 AND s.policy_revision=s.approval_revision
           AND (s.job_id IS NULL OR (? AND j.status IN ('queued','running','retrying')))",
    ).bind(id).bind(group).bind(reason.is_some()).fetch_optional(&mut *tx).await?
        .ok_or_else(|| ApiError::not_found("Pending approval request not found"))?;
    if request.get::<bool, _>("approval_expired") {
        return Err(ApiError::conflict(
            "Deployment approval expired. Submit the plan again for review.",
        ));
    }
    if request.get::<&str, _>("requested_by") == user.user_id {
        return Err(ApiError::forbidden(
            "The person who requested the deployment cannot review it",
        ));
    }
    let (action, inserted) = if reason.is_some() {
        let inserted = sqlx::query("INSERT INTO deployment_rejections(kubernetes_request_id) VALUES (?) ON CONFLICT DO NOTHING")
            .bind(id).execute(&mut *tx).await?;
        ("kubernetes_approval.reject", inserted)
    } else {
        if request.get::<bool, _>("approval_rejected") {
            return Err(ApiError::conflict(
                "Deployment was rejected. Submit the plan again for review.",
            ));
        }
        let inserted = sqlx::query("INSERT INTO kubernetes_deployment_votes(request_id,reviewer_id,created_at) VALUES (?,?,?) ON CONFLICT DO NOTHING")
            .bind(id).bind(&user.user_id).bind(Utc::now().to_rfc3339()).execute(&mut *tx).await?;
        ("kubernetes_approval.approve", inserted)
    };
    if inserted.rows_affected() != 0 {
        let observation_id = if reason.is_none() {
            super::approval_flags::record(
                &mut tx,
                &state.vault,
                &user,
                super::approval_flags::ReviewTarget {
                    group,
                    environment: request.get("environment_id"),
                    runtime: "kubernetes",
                    id,
                    policy_revision: None,
                },
                observation,
            )
            .await?
        } else {
            None
        };
        audit(&mut *tx, "user", Some(&user.user_id), action, "kubernetes_deployment_request", Some(id), "success", json!({
            "group_id":group,"reason":reason,"flag_observation_id":observation_id,
            "subject":request.get::<&str,_>("application"),"environment":request.get::<&str,_>("environment_name"),"revision":request.get::<&str,_>("manifest_hash")
        })).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn apply(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, id)): Path<(String, String)>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = require_auth_with_demo_policy(&headers, &state, true, false).await?;
    let mut tx = state.db.begin().await?;
    authorize_apply(&mut tx, &group, &user).await?;
    let row = sqlx::query("SELECT environment_id,cluster_id,source_manifest,branch_review_id,manifest_hash,approval_expired,approval_rejected
        FROM kubernetes_review_decisions WHERE id=? AND group_id=? AND job_id IS NULL AND superseded_at IS NULL")
        .bind(&id).bind(&group).fetch_optional(&mut *tx).await?
        .ok_or_else(|| ApiError::not_found("Pending approval request not found"))?;
    if row.get::<bool, _>("approval_expired") {
        return Err(ApiError::conflict(
            "Deployment approval expired. Submit the plan again for review.",
        ));
    }
    if row.get::<bool, _>("approval_rejected") {
        return Err(ApiError::conflict(
            "Deployment was rejected. Submit the plan again for review.",
        ));
    }
    tx.commit().await?;
    apply_kubernetes_plan(
        state,
        user,
        row.get("cluster_id"),
        ApplyApplicationInput {
            environment_id: Some(row.get("environment_id")),
            manifest: row.get("source_manifest"),
            branch_review_id: row.get("branch_review_id"),
            plan_hash: Some(row.get("manifest_hash")),
        },
        Some((group, id)),
    )
    .await
}

pub(super) async fn authorize_apply(
    connection: &mut SqliteConnection,
    group: &str,
    user: &UserSession,
) -> ApiResult<()> {
    if user.role == "owner"
        || (user.role == "member"
            && matches!(
                project_access::membership(connection, group, &user.user_id)
                    .await?
                    .as_str(),
                "admin" | "operator"
            ))
    {
        return Ok(());
    }
    Err(ApiError::forbidden("Project operator access is required"))
}
