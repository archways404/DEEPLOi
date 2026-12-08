mod native_rotation;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    convert::Infallible,
    fs,
    time::Duration,
};

use axum::{
    Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response, Sse, sse::Event},
    routing::{delete, get, post, put},
};
use chrono::{Duration as ChronoDuration, Utc};
use futures_util::{Stream, future::join_all};
use hmac::{Hmac, Mac};
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::{Row, SqlitePool};
use tokio::sync::{Mutex, Semaphore};
use tokio_stream::{StreamExt, wrappers::BroadcastStream};
use uuid::Uuid;
use zeroize::Zeroize;

use crate::{
    AppState, adapters, application_manifest,
    db::audit,
    domain::{SourceStrategy, image_digest, normalize_domain, validate_slug},
    host_acceptance::VerifyInstallInput,
    host_client,
    host_credentials::{CompleteRegistrationInput, ProvisionCredentialsInput},
    host_executor::ExecuteInstallInput,
    host_install::InstallPlanInput,
    host_namespace::{self, ApplyNamespaceGrantInput, PlanNamespaceGrantInput},
    host_protocol::HostOperation,
    jobs, kubernetes, kubernetes_source, observability, project_backup_scheduler,
    project_k3s_backups,
    security::{
        SecretVault, hash_password, random_token, token_hash, verify_dummy_password,
        verify_password,
    },
};

mod approval_flags;
mod changelog;
mod checkgate;
mod compose_review;
mod deployment_approvals;
mod deployment_smoke;
mod environment_promotion;
pub(crate) mod github_app;
pub(crate) mod github_oauth;
pub(crate) mod kubernetes_approvals;
mod project_access;
mod release_comparison;

pub fn router(state: AppState) -> Router {
    if state.config.public_demo {
        return public_demo_router(state);
    }
    Router::new()
        .route("/bootstrap", get(bootstrap))
        .route("/setup", post(setup))
        .route("/demo/session", post(demo_session))
        .route("/demo/action", post(demo_action))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/auth/me", get(me))
        .merge(project_access::routes())
        .merge(checkgate::routes())
        .merge(compose_review::routes())
        .merge(release_comparison::routes())
        .merge(deployment_approvals::routes())
        .merge(deployment_smoke::routes())
        .merge(environment_promotion::routes())
        .merge(kubernetes_approvals::routes())
        .route("/dashboard", get(dashboard))
        .route("/issues", get(issues))
        .route("/diagnostics", get(diagnostics))
        .merge(approval_flags::routes())
        .route("/bundled-runtimes", get(list_bundled_runtimes))
        .route("/bundled-runtimes/capacity", get(bundled_host_capacity))
        .route("/bundled-runtimes/{runtime}", put(request_bundled_runtime))
        .route(
            "/bundled-runtimes/k3s/connect",
            post(connect_bundled_cluster),
        )
        .route(
            "/project-groups/{id}/bundled-k3s",
            get(get_project_k3s)
                .put(request_project_k3s)
                .delete(delete_project_k3s),
        )
        .route(
            "/project-groups/{id}/bundled-k3s/connect",
            post(connect_project_k3s),
        )
        .route(
            "/project-groups/{id}/bundled-k3s/backups",
            get(list_project_k3s_backups).post(create_project_k3s_backup),
        )
        .route(
            "/project-groups/{id}/bundled-k3s/backups/schedule",
            put(save_project_backup_schedule).post(run_scheduled_project_backup),
        )
        .route(
            "/project-groups/{id}/bundled-k3s/backups/{backup}/restore",
            post(restore_project_k3s_backup),
        )
        .route(
            "/project-groups/{id}/bundled-k3s/backups/{backup}/download",
            get(download_project_k3s_backup),
        )
        .route(
            "/project-groups/{id}/bundled-k3s/backups/{backup}/manifest",
            get(download_project_k3s_backup_manifest),
        )
        .route(
            "/project-groups/{id}/bundled-k3s/backups/{backup}/drill",
            post(drill_project_k3s_backup),
        )
        .route(
            "/project-groups/{id}/bundled-k3s/upgrade",
            post(request_project_k3s_upgrade),
        )
        .route(
            "/project-groups/{id}/bundled-k3s/rollback",
            post(request_project_k3s_rollback),
        )
        .route("/security-boundary", put(update_security_boundary))
        .route("/docker-capacity", get(docker_capacity))
        .route(
            "/project-groups/{id}/bundled-k3s/namespaces",
            post(prepare_project_k3s_namespace),
        )
        .route("/changelog", get(changelog::releases))
        .route("/changelog/{id}", get(changelog::entry))
        .route("/updates", get(deplj_update_status))
        .route("/updates/check", post(check_deplj_update))
        .route("/updates/apply", post(apply_deplj_update))
        .route("/backups/database", post(database_backup))
        .route(
            "/docker-destinations",
            get(list_docker_destinations).post(create_docker_destination),
        )
        .route(
            "/docker-destinations/{id}/test",
            post(test_docker_destination),
        )
        .route(
            "/docker-destinations/{id}",
            delete(delete_docker_destination),
        )
        .route("/clusters", get(list_clusters).post(upsert_cluster))
        .route(
            "/kubernetes-previews/{environment}",
            get(kubernetes_preview_environment),
        )
        .route(
            "/clusters/{id}/local-namespace",
            post(prepare_local_k3s_namespace),
        )
        .route("/managed-host/status", get(managed_host_status))
        .route("/managed-host/preflight", get(managed_host_preflight))
        .route("/managed-host/plan", post(managed_host_plan))
        .route("/local-k3s", get(local_k3s_status).post(request_local_k3s))
        .route("/managed-host/execute", post(managed_host_execute))
        .route("/managed-host/verify", post(managed_host_verify))
        .route("/managed-host/register", post(register_managed_cluster))
        .route("/clusters/{id}", delete(disconnect_cluster))
        .route(
            "/clusters/{id}/credential-rotation",
            get(native_rotation::review_rotation).post(native_rotation::execute_rotation),
        )
        .route(
            "/clusters/{id}/namespace-grants",
            get(list_namespace_grants).post(apply_namespace_grant),
        )
        .route(
            "/clusters/{id}/namespace-grants/plan",
            post(plan_namespace_grant),
        )
        .route("/clusters/{id}/test", post(test_cluster))
        .route("/clusters/{id}/overview", get(cluster_overview))
        .route(
            "/clusters/{id}/pods/{namespace}/{pod}/logs",
            get(cluster_pod_logs),
        )
        .route(
            "/clusters/{id}/pods/{namespace}/{pod}/logs/events",
            get(cluster_pod_log_events),
        )
        .route(
            "/clusters/{id}/metrics-server/plan",
            get(metrics_server_plan),
        )
        .route(
            "/clusters/{id}/applications",
            get(list_cluster_applications),
        )
        .route(
            "/clusters/{id}/applications/{app}/revisions",
            get(list_kubernetes_revisions),
        )
        .route(
            "/clusters/{id}/applications/{app}/revisions/{revision}/rollback",
            post(rollback_kubernetes_revision),
        )
        .route(
            "/clusters/{id}/applications/apply",
            post(apply_cluster_application),
        )
        .route("/applications/plan", post(plan_application))
        .route("/applications/scaling", post(update_application_scaling))
        .route(
            "/applications/variables",
            post(update_application_variables),
        )
        .route("/observability", get(observability_snapshot))
        .route("/traffic", get(traffic_snapshot))
        .route("/traffic/events", get(traffic_events))
        .route("/console", get(project_console))
        .route("/console/events", get(project_console_events))
        .route("/events", get(events))
        .route(
            "/project-groups",
            get(list_project_groups).post(create_project_group),
        )
        .route(
            "/project-groups/{id}",
            get(get_project_group).put(update_project_group),
        )
        .route("/projects", get(list_projects).post(create_project))
        .route("/projects/{id}/group", put(set_project_group))
        .route("/environments", get(list_all_environments))
        .route(
            "/projects/{id}",
            get(get_project).put(update_project).delete(delete_project),
        )
        .route("/projects/{id}/xray", get(project_xray))
        .route("/projects/{id}/kubernetes", get(project_kubernetes))
        .route(
            "/projects/{id}/environments",
            get(list_environments).post(create_environment),
        )
        .route(
            "/projects/{id}/releases",
            get(list_releases).post(create_release),
        )
        .route("/environments/{id}", put(update_environment))
        .route("/environments/{id}/branch", put(update_environment_branch))
        .route("/environments/{id}/freeze", put(update_deployment_freeze))
        .route("/environments/{id}/readiness", put(update_docker_readiness))
        .route(
            "/environments/{id}/branch-head",
            post(resolve_docker_branch_head),
        )
        .route(
            "/environments/{id}/branch-reviews",
            get(list_branch_reviews).post(prepare_branch_review),
        )
        .route(
            "/environments/{id}/branch-reviews/{review_id}",
            get(get_branch_review),
        )
        .route(
            "/environments/{id}/secrets",
            get(list_environment_secrets).post(link_environment_secret),
        )
        .route(
            "/environments/{id}/secrets/{runtime_name}",
            delete(unlink_environment_secret),
        )
        .route(
            "/environments/{id}/variables",
            put(import_environment_variables),
        )
        .route(
            "/environments/{id}/variables/{runtime_name}",
            put(store_environment_variable),
        )
        .route(
            "/variable-scopes/{scope}/{id}",
            get(list_scoped_variables).put(import_scoped_variables),
        )
        .route(
            "/kubernetes-variable-scopes/{scope}/{id}",
            get(list_kubernetes_scope).put(import_kubernetes_scope_variables),
        )
        .route(
            "/kubernetes-variable-scopes/{scope}/{id}/{runtime_name}",
            put(store_kubernetes_scope_variable).delete(remove_kubernetes_scope_variable),
        )
        .route(
            "/variable-scopes/{scope}/{id}/{runtime_name}",
            put(store_scoped_variable).delete(remove_scoped_variable),
        )
        .route(
            "/environments/{id}/effective-variables",
            get(list_effective_environment_variables),
        )
        .route("/releases/{id}", get(get_release))
        .route("/releases/{id}/promote", post(promote_release))
        .route("/releases/{id}/rollback", post(rollback_release))
        .route("/secrets", get(list_secrets).post(create_secret))
        .route("/secrets/{id}", delete(delete_secret))
        .route(
            "/integrations",
            get(list_integrations).post(upsert_integration),
        )
        .route("/integrations/github/app", post(github_app::connect))
        .route(
            "/integrations/github/oauth/start",
            post(github_oauth::start),
        )
        .route(
            "/integrations/github/oauth/callback",
            get(github_oauth::callback),
        )
        .route(
            "/integrations/github/device/start",
            post(github_oauth::device::start),
        )
        .route(
            "/integrations/github/device/{id}",
            post(github_oauth::device::poll).delete(github_oauth::device::cancel),
        )
        .route("/integrations/{id}", delete(delete_integration))
        .route("/integrations/{id}/test", post(test_integration))
        .route(
            "/integrations/{id}/repositories",
            get(list_github_repositories),
        )
        .route("/routes", get(list_routes).post(upsert_route))
        .route("/routes/preflight", post(preflight_route))
        .route("/routes/{id}", delete(delete_route))
        .route("/routes/{id}/preview", post(preview_route))
        .route("/routes/{id}/reconcile", post(reconcile_route))
        .route("/deployments", get(list_deployments))
        .route("/deployments/{id}", get(get_deployment))
        .route("/deployments/{id}/logs", get(deployment_logs))
        .route("/deployments/{id}/logs/events", get(deployment_log_events))
        .route("/jobs", get(list_jobs))
        .route("/jobs/{id}/cancel", post(cancel_job))
        .route("/audit", get(list_audit))
        .route("/notifications", get(list_notifications))
        .route("/notifications/test", post(queue_test_notification))
        .route(
            "/projects/{project_id}/webhook-deliveries",
            get(list_project_webhook_deliveries),
        )
        .route(
            "/projects/{id}/branch-previews",
            get(project_branch_previews).put(configure_branch_previews),
        )
        .route(
            "/projects/{id}/branch-previews/{environment}",
            delete(expire_branch_preview),
        )
        .route(
            "/projects/{id}/branch-previews/{environment}/reviews/{job_id}/retry",
            post(retry_kubernetes_preview_review),
        )
        .route(
            "/projects/{id}/branch-previews/{environment}/deployments/{job_id}/retry",
            post(retry_kubernetes_preview_deployment),
        )
        .route("/webhooks/github/{project_id}", post(github_webhook))
        .with_state(state)
}

fn public_demo_router(state: AppState) -> Router {
    // Expose sample reads and pure planning. Operational endpoints are never
    // registered, including setup, webhooks, credential writes and apply.
    Router::new()
        .route("/bootstrap", get(bootstrap))
        .route("/demo/session", post(demo_session))
        .route("/dashboard", get(dashboard))
        .route("/issues", get(issues))
        .route("/diagnostics", get(diagnostics))
        .route("/docker-destinations", get(list_docker_destinations))
        .route("/docker-capacity", get(docker_capacity))
        .route("/clusters", get(list_clusters))
        .route("/clusters/{id}/overview", get(cluster_overview))
        .route(
            "/clusters/{id}/applications",
            get(list_cluster_applications),
        )
        .route(
            "/clusters/{id}/metrics-server/plan",
            get(metrics_server_plan),
        )
        .route(
            "/clusters/{id}/pods/{namespace}/{pod}/logs",
            get(cluster_pod_logs),
        )
        .route(
            "/clusters/{id}/pods/{namespace}/{pod}/logs/events",
            get(cluster_pod_log_events),
        )
        .route("/applications/plan", post(plan_application))
        .route("/applications/scaling", post(update_application_scaling))
        .route(
            "/applications/variables",
            post(update_application_variables),
        )
        .route("/observability", get(observability_snapshot))
        .route("/traffic", get(traffic_snapshot))
        .route("/console", get(project_console))
        .route("/console/events", get(project_console_events))
        .route("/project-groups", get(list_project_groups))
        .route("/project-groups/{id}", get(get_project_group))
        .route("/projects", get(list_projects))
        .route("/projects/{id}", get(get_project))
        .route("/projects/{id}/xray", get(project_xray))
        .route("/projects/{id}/kubernetes", get(project_kubernetes))
        .route("/projects/{id}/environments", get(list_environments))
        .route("/projects/{id}/releases", get(list_releases))
        .route("/environments", get(list_all_environments))
        .route(
            "/environments/{id}/branch-reviews",
            get(list_branch_reviews),
        )
        .route("/releases/{id}", get(get_release))
        .route("/routes", get(list_routes))
        .route("/deployments", get(list_deployments))
        .route("/deployments/{id}", get(get_deployment))
        .route("/deployments/{id}/logs", get(deployment_logs))
        .route("/deployments/{id}/logs/events", get(deployment_log_events))
        .route("/jobs", get(list_jobs))
        .route("/audit", get(list_audit))
        .fallback(|| async {
            ApiError::not_found("This endpoint is unavailable in the public demo")
        })
        .method_not_allowed_fallback(|| async {
            ApiError::forbidden("This action is unavailable in the public demo")
        })
        .layer(axum::extract::DefaultBodyLimit::max(64 * 1024))
        .with_state(state)
}

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "bad_request",
            message: message.into(),
        }
    }
    fn unauthorized(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "unauthorized",
            message: message.into(),
        }
    }
    fn forbidden(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            code: "forbidden",
            message: message.into(),
        }
    }
    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "not_found",
            message: message.into(),
        }
    }
    fn conflict(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            code: "conflict",
            message: message.into(),
        }
    }
    fn too_many_requests(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            code: "rate_limited",
            message: message.into(),
        }
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        if error.is::<crate::host_acceptance::ServiceNotReady>()
            || error.is::<crate::host_protocol::HostOperationInProgress>()
            || error.is::<crate::kubernetes_variables::ScopeLimitExceeded>()
        {
            return Self::conflict(error.to_string());
        }
        tracing::error!(%error, "request failed");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal_error",
            message: "The operation failed. Check the event log for details.".into(),
        }
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        anyhow::Error::new(error).into()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            axum::Json(json!({"error":{"code":self.code,"message":self.message}})),
        )
            .into_response()
    }
}

type ApiResult<T> = Result<T, ApiError>;

pub(crate) static PROJECT_K3S_MUTATIONS: Mutex<()> = Mutex::const_new(());
static KUBERNETES_OBSERVATION_LIMIT: Semaphore = Semaphore::const_new(4);

#[derive(Clone)]
struct UserSession {
    user_id: String,
    username: String,
    role: String,
    csrf_token: String,
}

async fn require_auth(
    headers: &HeaderMap,
    state: &AppState,
    mutation: bool,
) -> ApiResult<UserSession> {
    require_owner(require_auth_with_demo_policy(headers, state, mutation, false).await?)
}

async fn require_demo_mutation(headers: &HeaderMap, state: &AppState) -> ApiResult<UserSession> {
    require_owner(require_auth_with_demo_policy(headers, state, true, true).await?)
}

fn require_owner(session: UserSession) -> ApiResult<UserSession> {
    if matches!(session.role.as_str(), "owner" | "visitor") {
        return Ok(session);
    }
    Err(ApiError::forbidden(
        "This action requires the installation owner",
    ))
}

async fn require_auth_with_demo_policy(
    headers: &HeaderMap,
    state: &AppState,
    mutation: bool,
    allow_demo_mutation: bool,
) -> ApiResult<UserSession> {
    if state.config.public_demo {
        if mutation {
            return Err(ApiError::forbidden(
                "This action is unavailable in the public demo",
            ));
        }
        return Ok(UserSession {
            user_id: "public-demo".into(),
            username: "Guest".into(),
            role: "visitor".into(),
            csrf_token: String::new(),
        });
    }
    let token = cookie_value(headers, "deplj_session")
        .ok_or_else(|| ApiError::unauthorized("Sign in is required"))?;
    let hash = token_hash(&token);
    let row = sqlx::query(
        "SELECT u.id, u.username, u.role, s.csrf_token FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.token_hash=? AND s.expires_at>?",
    )
    .bind(hash)
    .bind(Utc::now().to_rfc3339())
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::unauthorized("Session expired"))?;
    let session = UserSession {
        user_id: row.get("id"),
        username: row.get("username"),
        role: row.get("role"),
        csrf_token: row.get("csrf_token"),
    };
    if mutation {
        let supplied = headers.get("x-csrf-token").and_then(|v| v.to_str().ok());
        if supplied != Some(session.csrf_token.as_str()) {
            return Err(ApiError::forbidden("CSRF token missing or invalid"));
        }
        if state.config.demo_mode && !allow_demo_mutation {
            return Err(ApiError::forbidden(
                "This action is disabled in simulation mode",
            ));
        }
    }
    sqlx::query("UPDATE sessions SET last_seen_at=? WHERE token_hash=?")
        .bind(Utc::now().to_rfc3339())
        .bind(token_hash(&token))
        .execute(&state.db)
        .await?;
    Ok(session)
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .filter_map(|part| part.trim().split_once('='))
        .find_map(|(key, value)| (key == name).then(|| value.to_owned()))
}

fn session_cookie(token: &str, secure: bool, max_age: i64) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "deplj_session={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
    ))
    .expect("valid session cookie")
}

async fn bootstrap(State(state): State<AppState>) -> ApiResult<axum::Json<Value>> {
    let configured: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&state.db)
        .await?;
    let public_url = state.effective_public_url().await;
    let host_address = state.effective_host_address().await;
    Ok(axum::Json(json!({
        "configured": configured > 0,
        "product": "DEEPLOi",
        "version": crate::VERSION,
        "demo_mode": state.config.demo_mode,
        "public_demo": state.config.public_demo,
        "full_setup": state.config.full_setup,
        "bundled_runtimes": state.config.bundled_runtimes,
        "local_k3s": state.config.local_k3s && !state.config.demo_mode,
        "public_url": public_url,
        "defaults": {"host_address":host_address,"port_start":state.config.port_start,"port_end":state.config.port_end}
    })))
}

async fn demo_session(State(state): State<AppState>) -> ApiResult<Response> {
    if !state.config.demo_mode {
        return Err(ApiError::not_found("Demo mode is not enabled"));
    }
    if state.config.public_demo {
        let visitor = require_auth(&HeaderMap::new(), &state, false).await?;
        return Ok(axum::Json(json!({
            "user":{"id":visitor.user_id,"username":visitor.username,"role":visitor.role},
            "csrf_token":null,
            "demo_mode":true
        }))
        .into_response());
    }
    let user_id: String = sqlx::query_scalar("SELECT id FROM users WHERE username='demo'")
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("Demo workspace is unavailable"))?;
    let (token, csrf) = create_session(&state, &user_id).await?;
    let mut response = axum::Json(json!({
        "user":{"id":user_id,"username":"demo","role":"owner"},
        "csrf_token":csrf,
        "demo_mode":true
    }))
    .into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie(&token, secure_cookies(&state).await?, 604800),
    );
    Ok(response)
}

#[derive(Deserialize)]
struct DemoActionInput {
    action: String,
}

async fn demo_action(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<DemoActionInput>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_demo_mutation(&headers, &state).await?;
    if !state.config.demo_mode {
        return Err(ApiError::not_found("Demo mode is not enabled"));
    }
    let now = Utc::now().to_rfc3339();
    let (release_status, job_status, outcome) = match input.action.as_str() {
        "reset" => ("ready", "succeeded", "success"),
        "promote" => ("active", "succeeded", "success"),
        "fail" => ("failed", "failed", "failed"),
        "recover" => ("ready", "succeeded", "success"),
        _ => return Err(ApiError::bad_request("Unknown demo action")),
    };
    let mut tx = state.db.begin().await?;
    if input.action == "promote" {
        sqlx::query(
            "UPDATE releases SET status='retired',updated_at=? WHERE id='demo-release-active'",
        )
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE deployments SET active=0,status='retired',stopped_at=?,updated_at=? WHERE id='demo-deployment-web'")
            .bind(&now).bind(&now).execute(&mut *tx).await?;
    } else {
        sqlx::query(
            "UPDATE releases SET status='active',updated_at=? WHERE id='demo-release-active'",
        )
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE deployments SET active=1,status='active',stopped_at=NULL,updated_at=? WHERE id='demo-deployment-web'")
            .bind(&now).execute(&mut *tx).await?;
    }
    sqlx::query("UPDATE releases SET status=?,error_category=?,error_message=?,updated_at=? WHERE id='demo-release-candidate'")
        .bind(release_status)
        .bind((release_status == "failed").then_some("build"))
        .bind((release_status == "failed").then_some("The simulated image build failed during dependency installation."))
        .bind(&now).execute(&mut *tx).await?;
    sqlx::query("UPDATE jobs SET status=?,error_category=?,error_message=?,updated_at=?,finished_at=? WHERE id='demo-job-release'")
        .bind(job_status)
        .bind((job_status == "failed").then_some("build"))
        .bind((job_status == "failed").then_some("Simulated dependency resolution failure"))
        .bind(&now).bind(&now).execute(&mut *tx).await?;
    tx.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "demo.scenario",
        "release",
        Some("demo-release-candidate"),
        outcome,
        json!({"action":input.action}),
    )
    .await?;
    let _ = state
        .events
        .send(json!({"kind":"demo.changed"}).to_string());
    Ok(axum::Json(
        json!({"action":input.action,"release_status":release_status,"job_status":job_status}),
    ))
}

#[derive(Deserialize)]
struct SetupInput {
    setup_token: String,
    username: String,
    password: String,
    public_url: Option<String>,
    host_address: Option<String>,
}

async fn setup(
    State(state): State<AppState>,
    axum::Json(input): axum::Json<SetupInput>,
) -> ApiResult<Response> {
    let existing: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&state.db)
        .await?;
    if existing > 0 {
        return Err(ApiError::conflict("Owner setup has already been completed"));
    }
    if !verify_setup_token(state.config.setup_token.expose_secret(), &input.setup_token) {
        tokio::time::sleep(Duration::from_millis(500)).await;
        return Err(ApiError::forbidden("Invalid first-run setup token"));
    }
    validate_credentials(&input.username, &input.password)?;
    let public_url = validate_public_url(
        input
            .public_url
            .as_deref()
            .unwrap_or(&state.config.public_url),
    )?;
    let host_address = validate_host_address(
        input
            .host_address
            .as_deref()
            .unwrap_or(&state.config.host_address),
    )?;
    let user_id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let password_hash = hash_password(&input.password)?;
    let mut tx = state.db.begin().await?;
    let owner_insert = sqlx::query("INSERT INTO users(id, username, password_hash, role, created_at, updated_at) VALUES (?, ?, ?, 'owner', ?, ?)")
        .bind(&user_id).bind(input.username.trim()).bind(password_hash).bind(&now).bind(&now).execute(&mut *tx).await;
    if let Err(error) = owner_insert {
        tx.rollback().await.ok();
        if error
            .as_database_error()
            .is_some_and(|database_error| database_error.is_unique_violation())
        {
            return Err(ApiError::conflict("Owner setup has already been completed"));
        }
        return Err(error.into());
    }
    sqlx::query("INSERT INTO settings(key,value_json,updated_at) VALUES ('public_url',?,?) ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at")
        .bind(json!(&public_url).to_string()).bind(&now).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO settings(key,value_json,updated_at) VALUES ('host_address',?,?) ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at")
        .bind(json!(&host_address).to_string()).bind(&now).execute(&mut *tx).await?;
    tx.commit().await?;
    let (token, csrf) = create_session(&state, &user_id).await?;
    audit(
        &state.db,
        "user",
        Some(&user_id),
        "setup.complete",
        "installation",
        None,
        "success",
        json!({}),
    )
    .await?;
    let mut response = axum::Json(
        json!({"user":{"id":user_id,"username":input.username,"role":"owner"},"csrf_token":csrf}),
    )
    .into_response();
    let cookie_secure = public_url.starts_with("https://");
    response.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie(&token, cookie_secure, 604800),
    );
    Ok(response)
}

fn verify_setup_token(expected: &str, supplied: &str) -> bool {
    constant_time_eq::constant_time_eq(expected.as_bytes(), supplied.as_bytes())
}

fn validate_public_url(value: &str) -> ApiResult<String> {
    let parsed = url::Url::parse(value.trim())
        .map_err(|_| ApiError::bad_request("Public URL is invalid"))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| ApiError::bad_request("Public URL must include a host"))?;
    let local_http = parsed.scheme() == "http"
        && (host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback()));
    if (parsed.scheme() != "https" && !local_http)
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || parsed.path() != "/"
    {
        return Err(ApiError::bad_request(
            "Public URL must be an HTTPS origin without credentials, path, query, or fragment; HTTP is allowed only for localhost",
        ));
    }
    Ok(parsed.as_str().trim_end_matches('/').to_owned())
}

fn validate_host_address(value: &str) -> ApiResult<String> {
    value
        .trim()
        .parse::<std::net::Ipv4Addr>()
        .map(|address| address.to_string())
        .map_err(|_| ApiError::bad_request("Deployment host address must be an IPv4 address"))
}

fn validate_credentials(username: &str, password: &str) -> ApiResult<()> {
    if username.trim().len() < 3 || username.trim().len() > 64 {
        return Err(ApiError::bad_request("Username must be 3 to 64 characters"));
    }
    if password.len() < 12 || password.len() > 256 {
        return Err(ApiError::bad_request(
            "Password must be between 12 and 256 characters",
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
struct LoginInput {
    username: String,
    password: String,
}

async fn login(
    State(state): State<AppState>,
    axum::Json(input): axum::Json<LoginInput>,
) -> ApiResult<Response> {
    if input.password.len() > 256 || input.username.len() > 64 {
        return Err(ApiError::unauthorized("Invalid username or password"));
    }
    let username_normalized = input.username.trim().to_ascii_lowercase();
    let cutoff = (Utc::now() - ChronoDuration::minutes(15)).to_rfc3339();
    sqlx::query("DELETE FROM login_attempts WHERE attempted_at < ?")
        .bind(&cutoff)
        .execute(&state.db)
        .await?;
    let recent_failures: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM login_attempts WHERE username_normalized=? AND success=0 AND attempted_at>=?",
    )
    .bind(&username_normalized)
    .bind(&cutoff)
    .fetch_one(&state.db)
    .await?;
    if recent_failures >= 10 {
        return Err(ApiError::too_many_requests(
            "Too many failed sign-in attempts. Try again later.",
        ));
    }
    tokio::time::sleep(Duration::from_millis(250)).await;
    let row = sqlx::query(
        "SELECT id, username, password_hash, role FROM users WHERE username=? COLLATE NOCASE",
    )
    .bind(input.username.trim())
    .fetch_optional(&state.db)
    .await?;
    let Some(row) = row else {
        verify_dummy_password(&input.password);
        record_login_attempt(&state, &username_normalized, false).await?;
        return Err(ApiError::unauthorized("Invalid username or password"));
    };
    if !verify_password(row.get("password_hash"), &input.password) {
        record_login_attempt(&state, &username_normalized, false).await?;
        return Err(ApiError::unauthorized("Invalid username or password"));
    }
    record_login_attempt(&state, &username_normalized, true).await?;
    sqlx::query("DELETE FROM login_attempts WHERE username_normalized=?")
        .bind(&username_normalized)
        .execute(&state.db)
        .await?;
    let user_id: String = row.get("id");
    let (token, csrf) = create_session(&state, &user_id).await?;
    audit(
        &state.db,
        "user",
        Some(&user_id),
        "auth.login",
        "session",
        None,
        "success",
        json!({}),
    )
    .await?;
    let mut response = axum::Json(json!({"user":{"id":user_id,"username":row.get::<String,_>("username"),"role":row.get::<String,_>("role")},"csrf_token":csrf})).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie(&token, secure_cookies(&state).await?, 604800),
    );
    Ok(response)
}

async fn record_login_attempt(
    state: &AppState,
    username_normalized: &str,
    success: bool,
) -> ApiResult<()> {
    sqlx::query(
        "INSERT INTO login_attempts(username_normalized,success,attempted_at) VALUES (?,?,?)",
    )
    .bind(username_normalized)
    .bind(success)
    .bind(Utc::now().to_rfc3339())
    .execute(&state.db)
    .await?;
    Ok(())
}

async fn secure_cookies(state: &AppState) -> ApiResult<bool> {
    let value: Option<String> =
        sqlx::query_scalar("SELECT value_json FROM settings WHERE key='public_url'")
            .fetch_optional(&state.db)
            .await?;
    let public_url = value
        .as_deref()
        .and_then(|raw| serde_json::from_str::<String>(raw).ok())
        .unwrap_or_else(|| state.config.public_url.clone());
    Ok(public_url.starts_with("https://"))
}

async fn create_session(state: &AppState, user_id: &str) -> ApiResult<(String, String)> {
    let token = random_token(32);
    let csrf = random_token(24);
    let now = Utc::now();
    sqlx::query("INSERT INTO sessions(id,user_id,token_hash,csrf_token,expires_at,created_at,last_seen_at) VALUES (?,?,?,?,?,?,?)")
        .bind(Uuid::now_v7().to_string()).bind(user_id).bind(token_hash(&token)).bind(&csrf)
        .bind((now + ChronoDuration::days(7)).to_rfc3339()).bind(now.to_rfc3339()).bind(now.to_rfc3339()).execute(&state.db).await?;
    Ok((token, csrf))
}

async fn logout(headers: HeaderMap, State(state): State<AppState>) -> ApiResult<Response> {
    let user = require_auth_with_demo_policy(&headers, &state, true, true).await?;
    if let Some(token) = cookie_value(&headers, "deplj_session") {
        sqlx::query("DELETE FROM sessions WHERE token_hash=?")
            .bind(token_hash(&token))
            .execute(&state.db)
            .await?;
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "auth.logout",
        "session",
        None,
        "success",
        json!({}),
    )
    .await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie("", secure_cookies(&state).await?, 0),
    );
    Ok(response)
}

async fn me(headers: HeaderMap, State(state): State<AppState>) -> ApiResult<axum::Json<Value>> {
    let user = require_auth_with_demo_policy(&headers, &state, false, false).await?;
    Ok(axum::Json(
        json!({"user":{"id":user.user_id,"username":user.username,"role":user.role},"csrf_token":user.csrf_token}),
    ))
}

async fn dashboard(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let projects: i64 = sqlx::query_scalar("SELECT (SELECT COUNT(*) FROM project_groups) + (SELECT COUNT(*) FROM projects WHERE group_id IS NULL AND status!='pending_deletion')")
        .fetch_one(&state.db)
        .await?;
    let active: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM deployments WHERE active=1")
        .fetch_one(&state.db)
        .await?;
    let failed: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE status='failed'")
        .fetch_one(&state.db)
        .await?;
    let running: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM jobs WHERE status IN ('queued','running','retrying')",
    )
    .fetch_one(&state.db)
    .await?;
    let clusters: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM clusters WHERE status='connected'")
            .fetch_one(&state.db)
            .await?;
    let releases = recent_project_releases(&state.db, None, None).await?;
    let groups = project_group_summaries(&state.db, None, None).await?;
    Ok(axum::Json(
        json!({"demo_mode":state.config.demo_mode,"counts":{"projects":projects,"active_deployments":active,"failed_jobs":failed,"running_jobs":running,"connected_clusters":clusters},"recent_releases":releases,"project_groups":groups}),
    ))
}

async fn issues(headers: HeaderMap, State(state): State<AppState>) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let mut items = if state.config.bundled_runtimes && !state.config.demo_mode {
        project_backup_scheduler::issues(&state).await?
    } else {
        Vec::new()
    };

    for row in sqlx::query("SELECT r.id,r.status,r.error_category,r.error_message,r.updated_at,p.id project_id,p.name project_name,e.name environment_name FROM releases r JOIN projects p ON p.id=r.project_id JOIN environments e ON e.id=r.environment_id WHERE r.status='failed' ORDER BY r.updated_at DESC LIMIT 25")
        .fetch_all(&state.db).await?
    {
        let project_id: String = row.get("project_id");
        let project_name: String = row.get("project_name");
        let environment_name: String = row.get("environment_name");
        items.push(json!({
            "id":format!("release:{}", row.get::<String,_>("id")),
            "severity":"critical",
            "kind":"release",
            "title":format!("{project_name} release failed"),
            "summary":row.get::<Option<String>,_>("error_message").unwrap_or_else(||"The release pipeline stopped before promotion.".into()),
            "context":format!("{environment_name} environment"),
            "suggestion":"Open the release timeline, inspect the last process event, then retry with the same immutable revision after correcting the cause.",
            "status":row.get::<String,_>("status"),
            "category":row.get::<Option<String>,_>("error_category"),
            "occurred_at":row.get::<String,_>("updated_at"),
            "href":format!("/projects/{project_id}/releases/{}", row.get::<String,_>("id")),
        }));
    }

    for row in sqlx::query("SELECT DISTINCT d.id,d.status,d.active,d.updated_at,p.id project_id,p.name project_name,e.name environment_name,ds.name service_name,ds.health_status FROM deployment_services ds JOIN deployments d ON d.id=ds.deployment_id JOIN environments e ON e.id=d.environment_id JOIN projects p ON p.id=e.project_id WHERE ds.health_status='unhealthy' ORDER BY d.updated_at DESC LIMIT 25")
        .fetch_all(&state.db).await?
    {
        let active = row.get::<i64,_>("active") != 0;
        let project_name: String = row.get("project_name");
        let service_name: String = row.get("service_name");
        items.push(json!({
            "id":format!("service:{}:{service_name}", row.get::<String,_>("id")),
            "severity":if active {"critical"} else {"warning"},
            "kind":"runtime",
            "title":format!("{project_name}/{service_name} is unhealthy"),
            "summary":if active {"The active service is failing its configured readiness signal."} else {"A retained or candidate service is failing readiness."},
            "context":row.get::<String,_>("environment_name"),
            "suggestion":"Open runtime logs and the latest health checks. Confirm the process is listening on the declared internal port and that the health path returns a successful response.",
            "status":row.get::<String,_>("health_status"),
            "occurred_at":row.get::<String,_>("updated_at"),
            "href":format!("/deployments?focus={}", row.get::<String,_>("id")),
        }));
    }

    for row in sqlx::query("SELECT r.id,r.domain,r.path,r.status,r.updated_at,p.id project_id,p.name project_name FROM routes r JOIN environments e ON e.id=r.environment_id JOIN projects p ON p.id=e.project_id WHERE r.status IN ('error','drifted','manual_action_required','pending') ORDER BY r.updated_at DESC LIMIT 25")
        .fetch_all(&state.db).await?
    {
        let status: String = row.get("status");
        let domain: String = row.get("domain");
        let path: String = row.get("path");
        let manual = status == "manual_action_required";
        items.push(json!({
            "id":format!("route:{}", row.get::<String,_>("id")),
            "severity":if status == "error" {"critical"} else {"warning"},
            "kind":"route",
            "title":if manual {format!("{domain}{path} needs an operator action")} else {format!("{domain}{path} is not reconciled")},
            "summary":if manual {"The route depends on a protection step that DEEPLOi cannot safely automate with the available integration contract."} else {"Desired and observed ingress state do not yet agree."},
            "context":row.get::<String,_>("project_name"),
            "suggestion":if manual {"Open Routes, complete the guided protection step, then verify it before promotion."} else {"Preview the desired ingress change, resolve ownership or certificate errors, then reconcile again."},
            "status":status,
            "occurred_at":row.get::<String,_>("updated_at"),
            "href":format!("/routes?focus={}", row.get::<String,_>("id")),
        }));
    }

    for row in sqlx::query("SELECT id,name,provider,status,last_error,updated_at FROM clusters WHERE status NOT IN ('connected','not_tested') ORDER BY updated_at DESC LIMIT 25")
        .fetch_all(&state.db).await?
    {
        let name: String = row.get("name");
        items.push(json!({
            "id":format!("cluster:{}", row.get::<String,_>("id")),
            "severity":"warning",
            "kind":"cluster",
            "title":format!("{name} is not reachable"),
            "summary":row.get::<Option<String>,_>("last_error").unwrap_or_else(||"The latest Kubernetes capability probe did not succeed.".into()),
            "context":row.get::<String,_>("provider"),
            "suggestion":"Test the cluster connection again. Verify the API endpoint, kubeconfig credentials, network path, and certificate authority before applying another workload.",
            "status":row.get::<String,_>("status"),
            "occurred_at":row.get::<String,_>("updated_at"),
            "href":format!("/clusters?focus={}", row.get::<String,_>("id")),
        }));
    }

    let connected_clusters = sqlx::query(
        "SELECT id,name,provider,updated_at FROM clusters WHERE status='connected' ORDER BY name LIMIT 25",
    )
    .fetch_all(&state.db)
    .await?;
    let observations = join_all(connected_clusters.into_iter().map(|row| {
        let state = state.clone();
        async move {
            let id: String = row.get("id");
            let name: String = row.get("name");
            let provider: String = row.get("provider");
            let updated_at: String = row.get("updated_at");
            let overview = load_cluster_overview(&state, &id, "all").await;
            (id, name, provider, updated_at, overview)
        }
    }))
    .await;
    for (id, name, provider, updated_at, observation) in observations {
        match observation {
            Ok(overview) => items.extend(cluster_observation_issues(&id, &name, &overview)),
            Err(error) => items.push(json!({
                "id":format!("cluster-observation:{id}"),
                "severity":"warning",
                "kind":"cluster",
                "title":format!("{name} live state is unavailable"),
                "summary":error.message,
                "context":provider,
                "suggestion":"Open Kubernetes, test the connection, and verify that the stored credentials can list cluster resources.",
                "status":error.code,
                "occurred_at":updated_at,
                "href":format!("/clusters?focus={id}"),
            })),
        }
    }

    for row in sqlx::query("SELECT id,job_type,status,error_category,error_message,attempts,max_attempts,updated_at FROM jobs WHERE status='failed' AND job_type NOT LIKE 'release.%' AND job_type NOT LIKE 'route.%' ORDER BY updated_at DESC LIMIT 25")
        .fetch_all(&state.db).await?
    {
        let job_type: String = row.get("job_type");
        items.push(json!({
            "id":format!("job:{}", row.get::<String,_>("id")),
            "severity":"warning",
            "kind":"job",
            "title":format!("{} job exhausted its attempts", job_type.replace('.', " ")),
            "summary":row.get::<Option<String>,_>("error_message").unwrap_or_else(||"Background work reached a terminal failure.".into()),
            "context":format!("{} of {} attempts", row.get::<i64,_>("attempts"), row.get::<i64,_>("max_attempts")),
            "suggestion":"Open Activity, review the failed job, its attempt history, and dependency state, then queue the originating action again after the cause is resolved.",
            "status":row.get::<String,_>("status"),
            "category":row.get::<Option<String>,_>("error_category"),
            "occurred_at":row.get::<String,_>("updated_at"),
            "href":format!("/activity?focus={}", row.get::<String,_>("id")),
        }));
    }

    if crate::deplj_updates::enabled(&state)
        && let Some(release) = crate::deplj_updates::installed_update(&state).await?
        && crate::deplj_updates::is_newer(crate::VERSION, &release.version)
    {
        items.push(json!({
            "id":"deplj:stable-update","kind":"update","severity":"warning",
            "title":format!("DEEPLOi {} is available",release.version),
            "summary":format!("This installation runs DEEPLOi {}.", crate::VERSION),
            "context":"Installation","suggestion":"Review the release notes and backup before requesting the update.",
            "status":"warning","occurred_at":release.checked_at,"href":"/settings#deplj-updates"
        }));
    }

    items.sort_by(|left, right| {
        let rank = |value: &Value| match value.get("severity").and_then(Value::as_str) {
            Some("critical") => 0,
            Some("warning") => 1,
            _ => 2,
        };
        rank(left).cmp(&rank(right)).then_with(|| {
            right
                .get("occurred_at")
                .and_then(Value::as_str)
                .cmp(&left.get("occurred_at").and_then(Value::as_str))
        })
    });
    let critical = items
        .iter()
        .filter(|item| item["severity"] == "critical")
        .count();
    let warning = items
        .iter()
        .filter(|item| item["severity"] == "warning")
        .count();
    let score = 100usize.saturating_sub(critical * 20 + warning * 8);
    Ok(axum::Json(json!({
        "generated_at":Utc::now().to_rfc3339(),
        "score":score,
        "counts":{"critical":critical,"warning":warning,"total":items.len()},
        "items":items,
    })))
}

#[derive(Deserialize)]
struct DockerDestinationInput {
    name: String,
    context_name: String,
    advertised_address: String,
    bind_address: Option<String>,
}

fn validate_docker_context_name(value: &str) -> ApiResult<String> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        || value == "default"
    {
        return Err(ApiError::bad_request(
            "Docker context must be a non-default name containing only letters, numbers, dots, underscores, or hyphens",
        ));
    }
    Ok(value.to_owned())
}

async fn probe_docker_destination(
    state: &AppState,
    context_name: &str,
) -> (String, Option<String>, Option<String>) {
    match adapters::run_safe(
        "docker",
        &[
            "--context".into(),
            context_name.into(),
            "version".into(),
            "--format".into(),
            "{{.Server.Version}}".into(),
        ],
        &state.config.data_dir,
        &BTreeMap::new(),
        Duration::from_secs(15),
    )
    .await
    {
        Ok(output) if output.success && !output.stdout.trim().is_empty() => (
            "connected".into(),
            Some(output.stdout.trim().to_owned()),
            None,
        ),
        Ok(output) => (
            "error".into(),
            None,
            Some(output.stderr.trim().chars().take(2048).collect()),
        ),
        Err(error) => (
            "error".into(),
            None,
            Some(error.to_string().chars().take(2048).collect()),
        ),
    }
}

fn docker_destination_json(row: sqlx::sqlite::SqliteRow) -> Value {
    json!({
        "id":row.get::<String,_>("id"),
        "name":row.get::<String,_>("name"),
        "context_name":row.get::<String,_>("context_name"),
        "advertised_address":row.get::<String,_>("advertised_address"),
        "bind_address":row.get::<String,_>("bind_address"),
        "status":row.get::<String,_>("status"),
        "docker_version":row.get::<Option<String>,_>("docker_version"),
        "last_checked_at":row.get::<Option<String>,_>("last_checked_at"),
        "last_error":row.get::<Option<String>,_>("last_error"),
        "created_at":row.get::<String,_>("created_at"),
        "updated_at":row.get::<String,_>("updated_at"),
    })
}

async fn list_docker_destinations(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let rows = sqlx::query("SELECT id,name,context_name,advertised_address,bind_address,status,docker_version,last_checked_at,last_error,created_at,updated_at FROM docker_destinations ORDER BY name")
        .fetch_all(&state.db).await?;
    Ok(axum::Json(
        json!({"items":rows.into_iter().map(docker_destination_json).collect::<Vec<_>>()}),
    ))
}

async fn create_docker_destination(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<DockerDestinationInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    let name = input.name.trim();
    if name.is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
        return Err(ApiError::bad_request("Destination name is invalid"));
    }
    let context_name = validate_docker_context_name(&input.context_name)?;
    let advertised_address = validate_host_address(&input.advertised_address)?;
    let bind_address = validate_host_address(input.bind_address.as_deref().unwrap_or("0.0.0.0"))?;
    let (status, docker_version, last_error) =
        probe_docker_destination(&state, &context_name).await;
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let result = sqlx::query("INSERT INTO docker_destinations(id,name,context_name,advertised_address,bind_address,status,docker_version,last_checked_at,last_error,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?,?,?,?)")
        .bind(&id).bind(name).bind(&context_name).bind(&advertised_address).bind(&bind_address).bind(&status).bind(&docker_version).bind(&now).bind(&last_error).bind(&now).bind(&now).execute(&state.db).await;
    if let Err(error) = result {
        if error.to_string().contains("UNIQUE") {
            return Err(ApiError::conflict(
                "A destination with this name or Docker context already exists",
            ));
        }
        return Err(error.into());
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "docker_destination.create",
        "docker_destination",
        Some(&id),
        "success",
        json!({"context_name":context_name,"status":status}),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        axum::Json(json!({
            "id":id,
            "name":name,
            "context_name":context_name,
            "advertised_address":advertised_address,
            "bind_address":bind_address,
            "status":status,
            "docker_version":docker_version,
            "last_checked_at":now,
            "last_error":last_error
        })),
    ))
}

async fn test_docker_destination(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    let context_name: String =
        sqlx::query_scalar("SELECT context_name FROM docker_destinations WHERE id=?")
            .bind(&id)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| ApiError::not_found("Docker destination not found"))?;
    let (status, docker_version, last_error) =
        probe_docker_destination(&state, &context_name).await;
    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE docker_destinations SET status=?,docker_version=?,last_checked_at=?,last_error=?,updated_at=? WHERE id=?")
        .bind(&status).bind(&docker_version).bind(&now).bind(&last_error).bind(&now).bind(&id).execute(&state.db).await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "docker_destination.test",
        "docker_destination",
        Some(&id),
        if status == "connected" {
            "success"
        } else {
            "failed"
        },
        json!({"status":status}),
    )
    .await?;
    Ok(axum::Json(
        json!({"id":id,"status":status,"docker_version":docker_version,"last_error":last_error}),
    ))
}

async fn delete_docker_destination(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let referenced: i64 = sqlx::query_scalar("SELECT (SELECT COUNT(*) FROM environments WHERE docker_destination_id=?) + (SELECT COUNT(*) FROM releases WHERE docker_destination_id=?)")
        .bind(&id).bind(&id).fetch_one(&state.db).await?;
    if referenced > 0 {
        return Err(ApiError::conflict(
            "Destination is still referenced by an environment or release",
        ));
    }
    let changed = sqlx::query("DELETE FROM docker_destinations WHERE id=?")
        .bind(&id)
        .execute(&state.db)
        .await?
        .rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found("Docker destination not found"));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "docker_destination.delete",
        "docker_destination",
        Some(&id),
        "success",
        json!({}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn diagnostics(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    if state.config.public_demo {
        return Ok(axum::Json(json!({
            "ready":true,"release_ready":false,"demo_mode":true,
            "dependencies":[{"name":"docker","available":true,"detail":"Simulated Docker Engine"}],
            "port_range":{"start":state.config.port_start,"end":state.config.port_end}
        })));
    }
    let dependencies = adapters::local_dependencies().await;
    let db_ok = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();
    let worker = state.worker_is_healthy();
    let required_ready =
        db_ok && worker && dependencies.iter().all(|dependency| dependency.available);
    let host_address = state.effective_host_address().await;
    let public_url = state.effective_public_url().await;
    let security_boundary_record = load_security_boundary(&state).await?;
    let security_boundary = security_boundary_status(
        &public_url,
        state.config.demo_mode,
        security_boundary_record,
    );
    let security_boundary_ready = security_boundary["ready"].as_bool().unwrap_or(false);
    let failed_jobs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE status='failed'")
        .fetch_one(&state.db)
        .await?;
    let public_routes: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM routes WHERE protection_mode='public'")
            .fetch_one(&state.db)
            .await?;
    let active_public_routes: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM routes WHERE protection_mode='public' AND status='active'",
    )
    .fetch_one(&state.db)
    .await?;
    let manual_routes: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM routes WHERE status='manual_action_required'")
            .fetch_one(&state.db)
            .await?;
    let nginx_connected: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM integrations WHERE kind='nginx_ui' AND status='connected'",
    )
    .fetch_one(&state.db)
    .await?;
    let last_snapshot: Option<String> = sqlx::query_scalar::<_, String>(
        "SELECT value_json FROM settings WHERE key='last_database_snapshot'",
    )
    .fetch_optional(&state.db)
    .await?
    .and_then(|raw| serde_json::from_str::<String>(&raw).ok());
    let dependency_ready = dependencies.iter().all(|dependency| dependency.available);
    let route_ready =
        public_routes == 0 || (nginx_connected > 0 && public_routes == active_public_routes);
    let release_ready = required_ready
        && failed_jobs == 0
        && route_ready
        && manual_routes == 0
        && security_boundary_ready;
    let gates = vec![
        json!({"id":"control-plane","label":"Control plane","ready":db_ok && worker,"detail":"Database migrated and durable worker heartbeat observed","required":true}),
        json!({"id":"runtime","label":"Docker runtime","ready":dependency_ready,"detail":"Docker Engine, Compose, and Git are available","required":true}),
        json!({"id":"failed-jobs","label":"Failed work","ready":failed_jobs == 0,"detail":format!("{failed_jobs} failed job(s) require review"),"required":true}),
        json!({"id":"routes","label":"Managed routes","ready":route_ready,"detail":if public_routes == 0 {"No public routes require reconciliation".to_owned()} else {format!("{active_public_routes} of {public_routes} public routes are observed active")},"required":public_routes > 0}),
        json!({"id":"voidauth","label":"Protected routes","ready":manual_routes == 0,"detail":format!("{manual_routes} protected route(s) still require guided verification"),"required":manual_routes > 0}),
        json!({"id":"trust-boundary","label":"Host trust boundary","ready":security_boundary_ready,"detail":security_boundary["summary"],"required":!state.config.demo_mode}),
        json!({"id":"recovery","label":"Recovery snapshot","ready":last_snapshot.is_some(),"detail":last_snapshot.as_ref().map(|value|format!("Last database snapshot: {value}")).unwrap_or_else(||"No database snapshot has been downloaded from this installation".into()),"required":false}),
    ];
    Ok(axum::Json(
        json!({"ready":required_ready,"release_ready":release_ready,"demo_mode":state.config.demo_mode,"database":{"available":db_ok},"worker":{"available":worker},"dependencies":dependencies,"gates":gates,"security_boundary":security_boundary,"last_database_snapshot":last_snapshot,"public_url":public_url,"host_address":host_address,"docker_bind_address":state.config.docker_bind_address,"port_range":{"start":state.config.port_start,"end":state.config.port_end}}),
    ))
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct SecurityBoundaryAttestations {
    tls_proxy_restricted: bool,
    managed_ports_firewalled: bool,
    docker_authority_restricted: bool,
    docker_config_protected: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct SecurityBoundaryRecord {
    attestations: SecurityBoundaryAttestations,
    confirmed_by: Option<String>,
    confirmed_at: Option<String>,
}

async fn load_security_boundary(state: &AppState) -> ApiResult<SecurityBoundaryRecord> {
    let stored = sqlx::query_scalar::<_, String>(
        "SELECT value_json FROM settings WHERE key='security_boundary'",
    )
    .fetch_optional(&state.db)
    .await?;
    Ok(stored
        .and_then(|value| serde_json::from_str(&value).ok())
        .unwrap_or_default())
}

fn security_boundary_status(
    public_url: &str,
    demo_mode: bool,
    record: SecurityBoundaryRecord,
) -> Value {
    let https_ready = public_url.starts_with("https://");
    let confirmations = [
        record.attestations.tls_proxy_restricted,
        record.attestations.managed_ports_firewalled,
        record.attestations.docker_authority_restricted,
        record.attestations.docker_config_protected,
    ];
    let confirmed = confirmations.iter().filter(|value| **value).count();
    let ready = demo_mode || (https_ready && confirmed == confirmations.len());
    let summary = if demo_mode {
        "Simulation mode does not receive host authority".to_owned()
    } else {
        format!(
            "{} origin; {confirmed} of {} host controls confirmed",
            if https_ready {
                "HTTPS"
            } else {
                "HTTPS required"
            },
            confirmations.len()
        )
    };
    json!({
        "ready":ready,
        "summary":summary,
        "automatic":[{
            "id":"public-url-tls",
            "label":"Public origin uses HTTPS",
            "ready":https_ready,
            "detail":public_url
        }],
        "attestations":record.attestations,
        "confirmed_by":record.confirmed_by,
        "confirmed_at":record.confirmed_at
    })
}

async fn update_security_boundary(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(attestations): axum::Json<SecurityBoundaryAttestations>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    let now = Utc::now().to_rfc3339();
    let record = SecurityBoundaryRecord {
        attestations,
        confirmed_by: Some(user.username.clone()),
        confirmed_at: Some(now.clone()),
    };
    sqlx::query("INSERT INTO settings(key,value_json,updated_at) VALUES ('security_boundary',?,?) ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at")
        .bind(serde_json::to_string(&record).unwrap())
        .bind(&now)
        .execute(&state.db)
        .await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "security_boundary.update",
        "installation",
        None,
        "success",
        json!({"attestations":record.attestations}),
    )
    .await?;
    let public_url = state.effective_public_url().await;
    Ok(axum::Json(security_boundary_status(
        &public_url,
        state.config.demo_mode,
        record,
    )))
}

async fn deplj_update_status(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    deplj_update_payload(&state).await
}

async fn deplj_update_payload(state: &AppState) -> ApiResult<axum::Json<Value>> {
    let enabled = crate::deplj_updates::enabled(state);
    let release = if enabled {
        crate::deplj_updates::installed_update(state).await?
    } else {
        None
    };
    let available = release
        .as_ref()
        .is_some_and(|release| crate::deplj_updates::is_newer(crate::VERSION, &release.version));
    Ok(axum::Json(json!({
        "enabled":enabled,"current_version":crate::VERSION,"release":release,"available":available,
        "portainer_ready":enabled && crate::deplj_updates::UpdateTarget::Installation.webhook().is_some(),
        "demo_portainer_ready":enabled && crate::deplj_updates::UpdateTarget::PublicDemo.webhook().is_some()
    })))
}

async fn check_deplj_update(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, true).await?;
    if !crate::deplj_updates::enabled(&state) {
        return Err(ApiError::conflict("Update checks are disabled"));
    }
    crate::deplj_updates::check(&state).await.map_err(|_| {
        ApiError::conflict("GitHub release information is unavailable. Try again later.")
    })?;
    deplj_update_payload(&state).await
}

#[derive(Deserialize)]
struct ApplyDepljUpdate {
    version: String,
    confirm: String,
    #[serde(default)]
    target: crate::deplj_updates::UpdateTarget,
}

async fn apply_deplj_update(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<ApplyDepljUpdate>,
) -> ApiResult<StatusCode> {
    use crate::deplj_updates::UpdateTarget;

    let user = require_auth(&headers, &state, true).await?;
    if !crate::deplj_updates::enabled(&state)
        || input.confirm != input.target.confirmation(&input.version)
    {
        return Err(ApiError::bad_request(
            "Confirm the reviewed update before applying",
        ));
    }
    let webhook = input.target.webhook().ok_or_else(|| {
        ApiError::conflict("Configure a separate Portainer webhook for this stack")
    })?;
    let release = crate::deplj_updates::check(&state)
        .await
        .map_err(|_| ApiError::conflict("The latest release could not be verified"))?
        .ok_or_else(|| ApiError::conflict("There is no stable release available"))?;
    if release.version != input.version
        || (input.target == UpdateTarget::Installation
            && !crate::deplj_updates::is_newer(crate::VERSION, &release.version))
    {
        return Err(ApiError::conflict(
            "Refresh and review the current stable release",
        ));
    }
    if !crate::deplj_updates::reserve_request(&state, &release.version, input.target).await? {
        return Err(ApiError::conflict(
            "Wait for active jobs, backup operations, or a previous update request to finish",
        ));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        input.target.audit_action(),
        "installation",
        None,
        "success",
        json!({"version":release.version,"provider":"portainer"}),
    )
    .await?;
    crate::deplj_updates::request_portainer(webhook, &release.version, input.target)
        .await
        .map_err(|error| ApiError::conflict(error.to_string()))?;
    Ok(StatusCode::ACCEPTED)
}

async fn database_backup(headers: HeaderMap, State(state): State<AppState>) -> ApiResult<Response> {
    let user = require_auth(&headers, &state, true).await?;
    let backup_dir = state.config.data_dir.join("backups");
    fs::create_dir_all(&backup_dir).map_err(anyhow::Error::from)?;
    let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let filename = format!("deplj-control-plane-{stamp}.db");
    let path = backup_dir.join(format!("{}-{filename}", Uuid::now_v7()));
    let path_text = path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("backup path is not valid UTF-8"))?;
    let result = sqlx::query("VACUUM INTO ?")
        .bind(path_text)
        .execute(&state.db)
        .await;
    if let Err(error) = result {
        let _ = fs::remove_file(&path);
        return Err(anyhow::anyhow!("creating consistent SQLite snapshot: {error}").into());
    }
    let bytes = fs::read(&path).map_err(anyhow::Error::from)?;
    let _ = fs::remove_file(&path);
    let created_at = Utc::now().to_rfc3339();
    sqlx::query("INSERT INTO settings(key,value_json,updated_at) VALUES ('last_database_snapshot',?,?) ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at")
        .bind(json!(created_at).to_string()).bind(&created_at).execute(&state.db).await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "backup.database.download",
        "installation",
        None,
        "success",
        json!({"filename":filename,"bytes":bytes.len()}),
    )
    .await?;
    let disposition = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
        .map_err(anyhow::Error::from)?;
    let mut response = Bytes::from(bytes).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/vnd.sqlite3"),
    );
    response
        .headers_mut()
        .insert(header::CONTENT_DISPOSITION, disposition);
    Ok(response)
}

async fn managed_host_status(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    Ok(axum::Json(
        match host_client::request(HostOperation::Status).await {
            Ok(result) => json!({"available":true,"helper":result}),
            Err(_) => json!({
                "available":false,
                "detail":"The DEEPLOi Full host helper is not reachable. Connect mode remains available."
            }),
        },
    ))
}

async fn managed_host_preflight(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    Ok(axum::Json(
        host_client::request(HostOperation::Preflight).await?,
    ))
}

async fn managed_host_plan(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<InstallPlanInput>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, true).await?;
    Ok(axum::Json(
        host_client::request(HostOperation::PlanInstall(input)).await?,
    ))
}

async fn managed_host_execute(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<ExecuteInstallInput>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, true).await?;
    Ok(axum::Json(
        host_client::request(HostOperation::ExecuteInstall(input)).await?,
    ))
}

async fn managed_host_verify(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<VerifyInstallInput>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, true).await?;
    Ok(axum::Json(
        host_client::request(HostOperation::VerifyInstall(input)).await?,
    ))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManagedClusterRegistrationInput {
    cluster_id: String,
    name: String,
    operation_id: String,
    plan_id: String,
    advertise_address: std::net::Ipv4Addr,
    confirmation: String,
}

async fn register_managed_cluster(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<ManagedClusterRegistrationInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    validate_managed_registration_input(&input).map_err(ApiError::bad_request)?;
    let pending = pending_managed_registration(&state.db, &input).await?;
    if !pending {
        let mut result = host_client::request(HostOperation::ProvisionCredentials(
            ProvisionCredentialsInput {
                operation_id: input.operation_id.clone(),
                plan_id: input.plan_id.clone(),
                cluster_id: input.cluster_id.clone(),
                advertise_address: input.advertise_address,
                confirmation: format!(
                    "credentials:{}:{}:{}",
                    input.operation_id, input.plan_id, input.cluster_id
                ),
            },
        ))
        .await?;
        let object = result
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("credential envelope was not an object"))?;
        let mut kubeconfig = object
            .remove("kubeconfig")
            .and_then(|value| match value {
                Value::String(value) => Some(value),
                _ => None,
            })
            .ok_or_else(|| anyhow::anyhow!("credential envelope omitted kubeconfig"))?;
        if object.get("cluster_id").and_then(Value::as_str) != Some(&input.cluster_id)
            || object.get("operation_id").and_then(Value::as_str) != Some(&input.operation_id)
            || object.get("plan_id").and_then(Value::as_str) != Some(&input.plan_id)
        {
            kubeconfig.zeroize();
            return Err(anyhow::anyhow!("credential envelope identity mismatch").into());
        }
        let profile = match kubernetes::validate_kubeconfig(kubeconfig.as_bytes(), None) {
            Ok(profile) => profile,
            Err(error) => {
                kubeconfig.zeroize();
                return Err(error.into());
            }
        };
        let expected_server = format!("https://{}:6443", input.advertise_address);
        if profile.server_url != expected_server
            || profile.context_name != "deplj-managed"
            || profile.auth_mode != "token"
        {
            kubeconfig.zeroize();
            return Err(
                anyhow::anyhow!("credential profile did not match the managed target").into(),
            );
        }
        let encrypted = state.vault.encrypt(kubeconfig.as_bytes());
        kubeconfig.zeroize();
        let (nonce, ciphertext) = encrypted?;
        begin_managed_registration(&state.db, &input, &profile, nonce, ciphertext).await?;
    }

    host_client::request(HostOperation::CompleteRegistration(
        CompleteRegistrationInput {
            operation_id: input.operation_id.clone(),
            plan_id: input.plan_id.clone(),
            cluster_id: input.cluster_id.clone(),
            confirmation: input.confirmation.clone(),
        },
    ))
    .await?;
    finalize_managed_registration(&state.db, &input).await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "cluster.managed.register",
        "cluster",
        Some(&input.cluster_id),
        "success",
        json!({"operation_id":input.operation_id,"plan_id":input.plan_id,"distribution":"k3s"}),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        axum::Json(json!({
            "id":input.cluster_id,
            "ownership_class":"managed",
            "lifecycle_status":"healthy",
            "status":"connected"
        })),
    ))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct NamespaceGrantPlanInput {
    namespace: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct NamespaceGrantApplyInput {
    namespace: String,
    plan_id: String,
    confirmation: String,
}

async fn require_managed_namespace_target(
    pool: &sqlx::SqlitePool,
    cluster_id: &str,
    namespace: &str,
) -> ApiResult<()> {
    if !validate_slug(namespace) || is_system_namespace(namespace) {
        return Err(ApiError::bad_request(
            "Managed placement requires a dedicated non-system namespace",
        ));
    }
    let row = sqlx::query("SELECT c.ownership_class,c.status,m.lifecycle_status FROM clusters c LEFT JOIN managed_cluster_installations m ON m.cluster_id=c.id WHERE c.id=?")
        .bind(cluster_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| ApiError::not_found("Cluster not found"))?;
    if row.get::<String, _>("ownership_class") != "managed" {
        return Err(ApiError::conflict(
            "Namespace grants are available only for DEEPLOi-managed clusters",
        ));
    }
    if row.get::<String, _>("status") != "connected"
        || row.get::<Option<String>, _>("lifecycle_status").as_deref() != Some("healthy")
    {
        return Err(ApiError::conflict(
            "The managed cluster must be connected and healthy before granting a namespace",
        ));
    }
    Ok(())
}

async fn has_applied_namespace_grant<'connection>(
    executor: impl sqlx::Executor<'connection, Database = sqlx::Sqlite>,
    cluster_id: &str,
    namespace: &str,
) -> ApiResult<bool> {
    let plan = host_namespace::plan_namespace_grant(PlanNamespaceGrantInput {
        cluster_id: cluster_id.to_owned(),
        namespace: namespace.to_owned(),
    })?;
    let granted: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM managed_cluster_namespace_grants WHERE cluster_id=? AND namespace=? AND status='applied' AND plan_id=? AND manifest_sha256=?")
        .bind(cluster_id)
        .bind(namespace)
        .bind(plan.plan_id)
        .bind(plan.manifest_sha256)
        .fetch_one(executor)
        .await?;
    Ok(granted > 0)
}

async fn plan_namespace_grant(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(cluster_id): Path<String>,
    axum::Json(input): axum::Json<NamespaceGrantPlanInput>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, true).await?;
    let namespace = input.namespace.trim().to_owned();
    require_managed_namespace_target(&state.db, &cluster_id, &namespace).await?;
    let request = PlanNamespaceGrantInput {
        cluster_id: cluster_id.clone(),
        namespace: namespace.clone(),
    };
    let expected = host_namespace::plan_namespace_grant(request.clone())?;
    let mut result = host_client::request(HostOperation::PlanNamespaceGrant(request)).await?;
    let object = result
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("namespace grant plan was not an object"))?;
    if object.get("cluster_id").and_then(Value::as_str) != Some(&cluster_id)
        || object.get("namespace").and_then(Value::as_str) != Some(&namespace)
    {
        return Err(anyhow::anyhow!("namespace grant plan identity mismatch").into());
    }
    let plan_id = object
        .get("plan_id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("namespace grant plan omitted plan_id"))?;
    let manifest_sha256 = object
        .get("manifest_sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("namespace grant plan omitted manifest_sha256"))?;
    if plan_id != expected.plan_id || manifest_sha256 != expected.manifest_sha256 {
        return Err(ApiError::conflict(
            "Update the host helper to the same version as the DEEPLOi control plane",
        ));
    }
    let already_applied = has_applied_namespace_grant(&state.db, &cluster_id, &namespace).await?;
    object.insert("already_applied".into(), json!(already_applied));
    Ok(axum::Json(result))
}

async fn apply_namespace_grant(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(cluster_id): Path<String>,
    axum::Json(input): axum::Json<NamespaceGrantApplyInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    let namespace = input.namespace.trim().to_owned();
    require_managed_namespace_target(&state.db, &cluster_id, &namespace).await?;
    let expected = host_namespace::plan_namespace_grant(PlanNamespaceGrantInput {
        cluster_id: cluster_id.clone(),
        namespace: namespace.clone(),
    })?;
    if input.plan_id != expected.plan_id {
        return Err(ApiError::conflict(
            "Review the current namespace grant before applying",
        ));
    }
    let result = host_client::request(HostOperation::ApplyNamespaceGrant(
        ApplyNamespaceGrantInput {
            cluster_id: cluster_id.clone(),
            namespace: namespace.clone(),
            plan_id: input.plan_id.clone(),
            confirmation: input.confirmation,
        },
    ))
    .await?;
    if result.get("cluster_id").and_then(Value::as_str) != Some(&cluster_id)
        || result.get("namespace").and_then(Value::as_str) != Some(&namespace)
        || result.get("plan_id").and_then(Value::as_str) != Some(&input.plan_id)
        || result.get("complete").and_then(Value::as_bool) != Some(true)
    {
        return Err(anyhow::anyhow!("namespace grant evidence identity mismatch").into());
    }
    let manifest_sha256 = result
        .get("manifest_sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("namespace grant evidence omitted manifest_sha256"))?;
    if manifest_sha256 != expected.manifest_sha256 {
        return Err(anyhow::anyhow!("namespace grant manifest digest mismatch").into());
    }
    let checks = result.get("checks").cloned().unwrap_or_else(|| json!([]));
    let now = Utc::now().to_rfc3339();
    sqlx::query("INSERT INTO managed_cluster_namespace_grants(cluster_id,namespace,plan_id,manifest_sha256,status,checks_json,applied_at,created_at,updated_at) VALUES (?,?,?,?,'applied',?,?,?,?) ON CONFLICT(cluster_id,namespace) DO UPDATE SET plan_id=excluded.plan_id,manifest_sha256=excluded.manifest_sha256,status='applied',checks_json=excluded.checks_json,last_error=NULL,applied_at=excluded.applied_at,updated_at=excluded.updated_at")
        .bind(&cluster_id)
        .bind(&namespace)
        .bind(&input.plan_id)
        .bind(manifest_sha256)
        .bind(checks.to_string())
        .bind(&now)
        .bind(&now)
        .bind(&now)
        .execute(&state.db)
        .await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "cluster.namespace.grant",
        "cluster",
        Some(&cluster_id),
        "success",
        json!({"namespace":namespace,"plan_id":input.plan_id,"manifest_sha256":manifest_sha256}),
    )
    .await?;
    Ok((StatusCode::CREATED, axum::Json(result)))
}

async fn list_namespace_grants(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(cluster_id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let exists: Option<i64> = sqlx::query_scalar("SELECT 1 FROM clusters WHERE id=?")
        .bind(&cluster_id)
        .fetch_optional(&state.db)
        .await?;
    if exists.is_none() {
        return Err(ApiError::not_found("Cluster not found"));
    }
    let rows = sqlx::query("SELECT namespace,plan_id,manifest_sha256,status,checks_json,last_error,applied_at,updated_at FROM managed_cluster_namespace_grants WHERE cluster_id=? ORDER BY namespace")
        .bind(&cluster_id)
        .fetch_all(&state.db)
        .await?;
    let items = rows
        .into_iter()
        .map(|row| {
            json!({
                "namespace":row.get::<String,_>("namespace"),
                "plan_id":row.get::<String,_>("plan_id"),
                "manifest_sha256":row.get::<String,_>("manifest_sha256"),
                "status":row.get::<String,_>("status"),
                "checks":serde_json::from_str::<Value>(&row.get::<String,_>("checks_json")).unwrap_or_else(|_|json!([])),
                "last_error":row.get::<Option<String>,_>("last_error"),
                "applied_at":row.get::<Option<String>,_>("applied_at"),
                "updated_at":row.get::<String,_>("updated_at")
            })
        })
        .collect::<Vec<_>>();
    Ok(axum::Json(json!({"items":items})))
}

fn validate_managed_registration_input(
    input: &ManagedClusterRegistrationInput,
) -> Result<(), String> {
    if input.name.trim().is_empty() || input.name.trim().len() > 80 {
        return Err("Managed cluster name must be 1 to 80 characters".into());
    }
    for (label, value) in [
        ("cluster_id", input.cluster_id.as_str()),
        ("operation_id", input.operation_id.as_str()),
    ] {
        let parsed = Uuid::parse_str(value).map_err(|_| format!("{label} must be a UUID"))?;
        if parsed.to_string() != value {
            return Err(format!("{label} must use canonical UUID formatting"));
        }
    }
    if input.plan_id.len() != 64
        || !input
            .plan_id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err("plan_id must be a lowercase SHA-256 digest".into());
    }
    if input.advertise_address.is_unspecified()
        || input.advertise_address.is_loopback()
        || input.advertise_address.is_link_local()
        || input.advertise_address.is_multicast()
        || input.advertise_address.is_broadcast()
    {
        return Err("advertise_address must be a usable IPv4 host address".into());
    }
    let expected = format!(
        "register:{}:{}:{}",
        input.operation_id, input.plan_id, input.cluster_id
    );
    if !constant_time_eq::constant_time_eq(input.confirmation.as_bytes(), expected.as_bytes()) {
        return Err(
            "confirmation must match register:<operation-id>:<plan-id>:<cluster-id>".into(),
        );
    }
    Ok(())
}

async fn pending_managed_registration(
    pool: &sqlx::SqlitePool,
    input: &ManagedClusterRegistrationInput,
) -> ApiResult<bool> {
    let row = sqlx::query("SELECT c.ownership_class,m.lifecycle_status,m.current_operation_json FROM clusters c LEFT JOIN managed_cluster_installations m ON m.cluster_id=c.id WHERE c.id=?")
        .bind(&input.cluster_id)
        .fetch_optional(pool)
        .await?;
    let Some(row) = row else { return Ok(false) };
    let operation = row
        .get::<Option<String>, _>("current_operation_json")
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or(json!({}));
    let retryable = row.get::<String, _>("ownership_class") == "external"
        && row.get::<Option<String>, _>("lifecycle_status").as_deref() == Some("installing")
        && operation.get("operation_id").and_then(Value::as_str) == Some(&input.operation_id)
        && operation.get("plan_id").and_then(Value::as_str) == Some(&input.plan_id);
    if !retryable {
        return Err(ApiError::conflict(
            "Cluster identity is already in use by another lifecycle",
        ));
    }
    Ok(true)
}

async fn begin_managed_registration(
    pool: &sqlx::SqlitePool,
    input: &ManagedClusterRegistrationInput,
    profile: &kubernetes::KubeconfigProfile,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
) -> ApiResult<()> {
    let mut tx = pool.begin().await?;
    let now = Utc::now().to_rfc3339();
    let secret_id = Uuid::now_v7().to_string();
    sqlx::query("INSERT INTO secrets(id,scope_type,scope_id,name,nonce,ciphertext,created_at,updated_at) VALUES (?,'cluster',?,'kubeconfig',?,?,?,?)")
        .bind(&secret_id).bind(&input.cluster_id).bind(nonce).bind(ciphertext).bind(&now).bind(&now).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO clusters(id,name,provider,ownership_class,distribution,auth_mode,connection_capabilities_json,server_url,context_name,default_namespace,kubeconfig_secret_id,status,created_at,updated_at) VALUES (?,?,'kubernetes','external','k3s',?,?,?,?,?,?,'not_tested',?,?)")
        .bind(&input.cluster_id).bind(input.name.trim()).bind(&profile.auth_mode)
        .bind(json!({"safe_embedded_credentials":true,"exec_auth":false,"file_credentials":false,"namespace_binding_required":true}).to_string())
        .bind(&profile.server_url).bind(&profile.context_name).bind("deplj-system").bind(&secret_id).bind(&now).bind(&now).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO managed_cluster_installations(cluster_id,helper_instance_id,lifecycle_status,k3s_version,k3s_sha256,configuration_json,current_operation_json,created_at,updated_at) VALUES (?,?,'installing',?,?, ?,?,?,?)")
        .bind(&input.cluster_id).bind(format!("local:{}",input.operation_id))
        .bind(crate::host_preflight::K3S_VERSION).bind(crate::host_preflight::K3S_AMD64_SHA256)
        .bind(json!({"advertise_address":input.advertise_address,"default_namespace":"deplj-system","namespace_binding_required":true}).to_string())
        .bind(json!({"operation_id":input.operation_id,"plan_id":input.plan_id,"stage":"registration","status":"awaiting_helper"}).to_string())
        .bind(&now).bind(&now).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn finalize_managed_registration(
    pool: &sqlx::SqlitePool,
    input: &ManagedClusterRegistrationInput,
) -> ApiResult<()> {
    let mut tx = pool.begin().await?;
    let now = Utc::now().to_rfc3339();
    let updated = sqlx::query("UPDATE managed_cluster_installations SET lifecycle_status='healthy',current_operation_json=?,updated_at=? WHERE cluster_id=? AND lifecycle_status='installing'")
        .bind(json!({"operation_id":input.operation_id,"plan_id":input.plan_id,"stage":"registration","status":"succeeded"}).to_string())
        .bind(&now).bind(&input.cluster_id).execute(&mut *tx).await?;
    if updated.rows_affected() != 1 {
        return Err(ApiError::conflict(
            "Managed registration is not awaiting completion",
        ));
    }
    sqlx::query("UPDATE clusters SET ownership_class='managed',status='connected',kubernetes_version=?,node_count=1,last_checked_at=?,last_error=NULL,updated_at=? WHERE id=? AND ownership_class='external'")
        .bind(crate::host_preflight::K3S_VERSION).bind(&now).bind(&now).bind(&input.cluster_id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Deserialize)]
struct ClusterInput {
    id: Option<String>,
    name: String,
    provider: String,
    distribution: Option<String>,
    context_name: Option<String>,
    default_namespace: Option<String>,
    kubeconfig: Option<String>,
}

async fn list_clusters(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let rows = sqlx::query("SELECT c.id,c.name,c.provider,c.ownership_class,c.distribution,c.auth_mode,c.connection_capabilities_json,c.server_url,c.context_name,c.default_namespace,c.status,c.kubernetes_version,c.node_count,c.last_checked_at,c.last_error,c.created_at,c.updated_at,c.kubeconfig_secret_id IS NOT NULL configured,m.helper_instance_id,m.lifecycle_status,m.k3s_version managed_k3s_version,m.k3s_sha256 managed_k3s_sha256,m.configuration_json managed_configuration_json,m.current_operation_json managed_operation_json,m.last_backup_id,m.last_backup_at,m.upgrade_version FROM clusters c LEFT JOIN managed_cluster_installations m ON m.cluster_id=c.id ORDER BY c.name")
        .fetch_all(&state.db).await?;
    let items = rows
        .into_iter()
        .map(|row| {
            json!({
                "id":row.get::<String,_>("id"),
                "name":row.get::<String,_>("name"),
                "provider":row.get::<String,_>("provider"),
                "ownership_class":row.get::<String,_>("ownership_class"),
                "project_group_id": crate::bundled_runtimes::cluster_project(row.get::<&str,_>("id")),
                "distribution":row.get::<String,_>("distribution"),
                "auth_mode":row.get::<Option<String>,_>("auth_mode"),
                "connection_capabilities":serde_json::from_str::<Value>(&row.get::<String,_>("connection_capabilities_json")).unwrap_or(json!({})),
                "server_url":row.get::<Option<String>,_>("server_url"),
                "context_name":row.get::<Option<String>,_>("context_name"),
                "default_namespace":row.get::<String,_>("default_namespace"),
                "status":row.get::<String,_>("status"),
                "kubernetes_version":row.get::<Option<String>,_>("kubernetes_version"),
                "node_count":row.get::<Option<i64>,_>("node_count"),
                "last_checked_at":row.get::<Option<String>,_>("last_checked_at"),
                "last_error":row.get::<Option<String>,_>("last_error"),
                "configured":row.get::<i64,_>("configured") != 0,
                "created_at":row.get::<String,_>("created_at"),
                "updated_at":row.get::<String,_>("updated_at")
                ,"managed_lifecycle":row.get::<Option<String>,_>("helper_instance_id").map(|helper_instance_id|json!({
                    "helper_instance_id":helper_instance_id,
                    "status":row.get::<Option<String>,_>("lifecycle_status"),
                    "k3s_version":row.get::<Option<String>,_>("managed_k3s_version"),
                    "k3s_sha256":row.get::<Option<String>,_>("managed_k3s_sha256"),
                    "configuration":row.get::<Option<String>,_>("managed_configuration_json").and_then(|value|serde_json::from_str::<Value>(&value).ok()).unwrap_or_else(||json!({})),
                    "current_operation":row.get::<Option<String>,_>("managed_operation_json").and_then(|value|serde_json::from_str::<Value>(&value).ok()).unwrap_or_else(||json!({})),
                    "last_backup_id":row.get::<Option<String>,_>("last_backup_id"),
                    "last_backup_at":row.get::<Option<String>,_>("last_backup_at"),
                    "upgrade_version":row.get::<Option<String>,_>("upgrade_version")
                }))
            })
        })
        .collect::<Vec<_>>();
    Ok(axum::Json(
        json!({"items":items,"demo_mode":state.config.demo_mode}),
    ))
}

async fn metrics_server_plan(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let row = sqlx::query("SELECT name,provider,ownership_class,distribution,kubernetes_version FROM clusters WHERE id=?")
        .bind(&id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("Cluster not found"))?;
    Ok(axum::Json(build_metrics_server_plan(
        &id,
        &row.get::<String, _>("name"),
        &row.get::<String, _>("provider"),
        &row.get::<String, _>("ownership_class"),
        &row.get::<String, _>("distribution"),
        row.get::<Option<String>, _>("kubernetes_version")
            .as_deref(),
    )))
}

fn build_metrics_server_plan(
    cluster_id: &str,
    cluster_name: &str,
    provider: &str,
    ownership: &str,
    distribution: &str,
    kubernetes_version: Option<&str>,
) -> Value {
    let minor = kubernetes_version.and_then(kubernetes_minor_version);
    let release = match minor {
        Some(34..) => Some((
            "v0.9.1",
            "3c7f57cdbee0f57fb0259a150e8f6d6cb4f29d72d1aa5dce8803151dd6d4c2a1",
        )),
        Some(31..=33) => Some((
            "v0.8.1",
            "4a672c4891902573a3ff753cece5de1bf1f55dd053403dfec39df9d1636b7ff1",
        )),
        _ => None,
    };
    let Some((version, checksum)) = release else {
        return json!({
            "cluster_id":cluster_id,"cluster_name":cluster_name,"provider":provider,"ownership":ownership,"distribution":distribution,
            "kubernetes_version":kubernetes_version,"compatible":false,"requires_explicit_action":true,
            "detail":match minor { Some(value) => format!("Kubernetes 1.{value} is outside DEEPLOi's reviewed Metrics Server compatibility range"), None => "Test the cluster connection so DEEPLOi can select a compatible Metrics Server release".into() },
            "steps":[]
        });
    };
    let manifest_url = format!(
        "https://github.com/kubernetes-sigs/metrics-server/releases/download/{version}/components.yaml"
    );
    let file = format!("metrics-server-{version}-components.yaml");
    let commands = vec![
        format!("curl -fL '{manifest_url}' -o '{file}'"),
        format!("echo '{checksum}  {file}' | sha256sum -c -"),
        format!("kubectl diff -f '{file}'"),
        format!("kubectl apply --server-side --field-manager=deplj-metrics-plan -f '{file}'"),
        "kubectl -n kube-system rollout status deployment/metrics-server --timeout=180s".into(),
        "kubectl top nodes".into(),
    ];
    json!({
        "cluster_id":cluster_id,"cluster_name":cluster_name,"provider":provider,"ownership":ownership,"distribution":distribution,
        "kubernetes_version":kubernetes_version,"compatible":true,"requires_explicit_action":true,
        "release":{"version":version,"manifest_url":manifest_url,"sha256":checksum,"file":file},
        "detail":"Review the upstream manifest and kubectl diff before explicitly applying it. DEEPLOi will not run these commands on an external cluster.",
        "steps":commands
    })
}

fn kubernetes_minor_version(version: &str) -> Option<u16> {
    version
        .trim_start_matches('v')
        .split('.')
        .nth(1)?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()
}

#[derive(Deserialize)]
struct ApplicationPlanInput {
    manifest: String,
    environment_id: Option<String>,
}

#[derive(Deserialize)]
struct ApplicationScalingInput {
    manifest: String,
    environment_id: Option<String>,
    service: String,
    scaling: application_manifest::ScalingSpec,
    resources: Option<application_manifest::ResourceSpec>,
}

#[derive(Deserialize)]
struct ApplicationVariablesInput {
    manifest: String,
    environment_id: Option<String>,
    service: String,
    variables: application_manifest::ComponentVariables,
}

async fn plan_application(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<ApplicationPlanInput>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let defaults = scoped_kubernetes_variables(&state, input.environment_id.as_deref()).await?;
    let plan = application_manifest::plan_with_variables(&input.manifest, &defaults)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    Ok(axum::Json(
        serde_json::to_value(plan).map_err(anyhow::Error::from)?,
    ))
}

async fn update_application_scaling(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<ApplicationScalingInput>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let defaults = scoped_kubernetes_variables(&state, input.environment_id.as_deref()).await?;
    let (manifest, plan) = application_manifest::update_service_scaling(
        &input.manifest,
        &input.service,
        input.scaling,
        input.resources,
        &defaults,
    )
    .map_err(|error| ApiError::bad_request(error.to_string()))?;
    Ok(axum::Json(json!({"manifest":manifest,"plan":plan})))
}

async fn update_application_variables(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<ApplicationVariablesInput>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let defaults = scoped_kubernetes_variables(&state, input.environment_id.as_deref()).await?;
    let (manifest, plan) = application_manifest::update_service_variables(
        &input.manifest,
        &input.service,
        input.variables,
        &defaults,
    )
    .map_err(|error| ApiError::bad_request(error.to_string()))?;
    Ok(axum::Json(json!({"manifest":manifest,"plan":plan})))
}

async fn scoped_kubernetes_variables(
    state: &AppState,
    environment_id: Option<&str>,
) -> ApiResult<crate::kubernetes_variables::ScopedVariables> {
    let mut connection = state.db.acquire().await?;
    Ok(crate::kubernetes_variables::resolve(&mut connection, environment_id, None).await?)
}

async fn list_cluster_applications(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let exists: Option<i64> = sqlx::query_scalar("SELECT 1 FROM clusters WHERE id=?")
        .bind(&id)
        .fetch_optional(&state.db)
        .await?;
    if exists.is_none() {
        return Err(ApiError::not_found("Cluster not found"));
    }
    let rows = sqlx::query("SELECT a.id,a.environment_id,e.name environment_name,p.id project_id,p.name project_name,a.application,a.namespace,a.manifest_hash,a.components_json,a.migrations_json,a.desired_state_json,a.observed_state_json,a.drift_state_json,a.status,a.job_id,a.last_error,a.applied_at,a.created_at,a.updated_at,review.resolved_sha commit_sha,smoke.summary_json smoke_check FROM kubernetes_applications a LEFT JOIN environments e ON e.id=a.environment_id LEFT JOIN projects p ON p.id=e.project_id LEFT JOIN kubernetes_branch_reviews review ON review.id=a.branch_review_id LEFT JOIN deployment_smoke_check_results smoke ON smoke.rollout_job_id=a.job_id WHERE a.cluster_id=? ORDER BY a.updated_at DESC")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let items = rows
        .into_iter()
        .map(|row| {
            json!({
                "id":row.get::<String,_>("id"),
                "environment_id":row.get::<Option<String>,_>("environment_id"),
                "environment_name":row.get::<Option<String>,_>("environment_name"),
                "project_id":row.get::<Option<String>,_>("project_id"),
                "project_name":row.get::<Option<String>,_>("project_name"),
                "application":row.get::<String,_>("application"),
                "namespace":row.get::<String,_>("namespace"),
                "commit_sha":row.get::<Option<String>,_>("commit_sha"),
                "manifest_hash":row.get::<String,_>("manifest_hash"),
                "components":serde_json::from_str::<Value>(&row.get::<String,_>("components_json")).unwrap_or(json!([])),
                "migrations":serde_json::from_str::<Value>(&row.get::<String,_>("migrations_json")).unwrap_or(json!([])),
                "desired_state":serde_json::from_str::<Value>(&row.get::<String,_>("desired_state_json")).unwrap_or(json!({})),
                "observed_state":serde_json::from_str::<Value>(&row.get::<String,_>("observed_state_json")).unwrap_or(json!({})),
                "drift_state":serde_json::from_str::<Value>(&row.get::<String,_>("drift_state_json")).unwrap_or(json!({})),
                "status":row.get::<String,_>("status"),
                "smoke_check":crate::deployment_smoke::summary(&row),
                "job_id":row.get::<Option<String>,_>("job_id"),
                "last_error":row.get::<Option<String>,_>("last_error"),
                "applied_at":row.get::<Option<String>,_>("applied_at"),
                "created_at":row.get::<String,_>("created_at"),
                "updated_at":row.get::<String,_>("updated_at")
            })
        })
        .collect::<Vec<_>>();
    Ok(axum::Json(json!({"items":items})))
}

async fn list_kubernetes_revisions(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((cluster, app)): Path<(String, String)>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let current = sqlx::query("SELECT * FROM kubernetes_applications WHERE id=? AND cluster_id=?")
        .bind(&app)
        .bind(&cluster)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("Application not found"))?;
    let rows = sqlx::query("SELECT v.*, smoke.summary_json smoke_check FROM kubernetes_revisions v LEFT JOIN deployment_smoke_check_results smoke ON smoke.rollout_job_id=v.id WHERE v.application_id=? ORDER BY v.ready_at DESC,v.id DESC LIMIT 20")
        .bind(&app).fetch_all(&state.db).await?;
    let items = rows
        .iter()
        .map(|revision| {
            json!({
                "id":revision.get::<String,_>("id"),
                "ready_at":revision.get::<String,_>("ready_at"),
                "manifest_hash":revision.get::<String,_>("manifest_hash"),
                "commit_sha":revision.get::<Option<String>,_>("commit_sha"),
                "blocked":rollback_blocker(&current, revision),
                "smoke_check":crate::deployment_smoke::summary(revision),
            })
        })
        .collect::<Vec<_>>();
    Ok(axum::Json(json!({"items":items})))
}

fn rollback_blocker(
    current: &sqlx::sqlite::SqliteRow,
    revision: &sqlx::sqlite::SqliteRow,
) -> Option<&'static str> {
    if current.get::<Option<String>, _>("environment_id")
        != revision.get::<Option<String>, _>("environment_id")
    {
        return Some("This revision belongs to a different environment assignment");
    }
    if current.get::<String, _>("status") == "ready"
        && current.get::<String, _>("manifest_hash") == revision.get::<String, _>("manifest_hash")
    {
        return Some("This revision is already active");
    }
    fn stateless(row: &sqlx::sqlite::SqliteRow) -> bool {
        let migration_free =
            serde_json::from_str::<Vec<String>>(&row.get::<String, _>("migrations_json"))
                .is_ok_and(|items| items.is_empty());
        let ephemeral = serde_json::from_str::<Vec<Value>>(
            &row.get::<String, _>("components_json"),
        )
        .is_ok_and(|items| {
            !items.is_empty()
                && items
                    .iter()
                    .all(|item| item["workload"] == "Deployment" && item["persistent"] == false)
        });
        migration_free && ephemeral
    }
    if !stateless(current) || !stateless(revision) {
        return Some(
            "Review and recover persistent data or migrations separately before redeploying this revision",
        );
    }
    fn resource_set(row: &sqlx::sqlite::SqliteRow) -> Option<BTreeMap<String, usize>> {
        let plan: Value = serde_json::from_str(&row.get::<String, _>("desired_state_json")).ok()?;
        let resources = plan["resources"].as_array()?;
        let mut keys = BTreeMap::new();
        for resource in resources {
            let key = serde_json::to_string(&json!([
                resource["api_version"].as_str()?,
                resource["kind"].as_str()?,
                resource["namespace"],
                resource["name"].as_str()?
            ]))
            .ok()?;
            *keys.entry(key).or_insert(0) += 1;
        }
        (!keys.is_empty()).then_some(keys)
    }
    let previous = resource_set(revision);
    if previous.is_none() || previous != resource_set(current) {
        return Some("Review this topology change in a new application plan");
    }
    None
}

#[derive(Deserialize)]
struct RollbackRevisionInput {
    confirm: String,
}

async fn rollback_kubernetes_revision(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((cluster, app, revision)): Path<(String, String, String)>,
    axum::Json(input): axum::Json<RollbackRevisionInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    if input.confirm != format!("rollback:{revision}") {
        return Err(ApiError::bad_request(
            "Confirm the selected Kubernetes revision",
        ));
    }
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    if crate::bundled_runtimes::cluster_project(&cluster).is_some() {
        ensure_project_k3s_not_deleting(&cluster)?;
    }
    let current = sqlx::query("SELECT a.*,c.status AS cluster_status,j.status AS job_status FROM kubernetes_applications a JOIN clusters c ON c.id=a.cluster_id LEFT JOIN jobs j ON j.id=a.job_id WHERE a.id=? AND a.cluster_id=?")
        .bind(&app).bind(&cluster).fetch_optional(&mut *transaction).await?
        .ok_or_else(|| ApiError::not_found("Application not found"))?;
    let snapshot =
        sqlx::query("SELECT * FROM kubernetes_revisions WHERE id=? AND application_id=?")
            .bind(&revision)
            .bind(&app)
            .fetch_optional(&mut *transaction)
            .await?
            .ok_or_else(|| ApiError::not_found("Revision not found"))?;
    if let Some(reason) = rollback_blocker(&current, &snapshot) {
        return Err(ApiError::conflict(reason));
    }
    if current.get::<String, _>("cluster_status") != "connected"
        || matches!(
            current.get::<Option<String>, _>("job_status").as_deref(),
            Some("queued" | "running" | "retrying")
        )
    {
        return Err(ApiError::conflict(
            "Connect the cluster and let any queued deployment finish",
        ));
    }
    let environment = current.get::<Option<String>, _>("environment_id");
    validate_application_environment_placement(
        &mut transaction,
        environment,
        &cluster,
        current.get::<&str, _>("application"),
        current.get::<&str, _>("namespace"),
    )
    .await?;
    let now = Utc::now().to_rfc3339();
    let job = jobs::enqueue_on(
        &mut transaction,
        "cluster.application.apply",
        json!({"application_id":app,"rollback_from":revision}),
        &format!(
            "cluster.application.rollback:{app}:{revision}:{}",
            Uuid::now_v7()
        ),
    )
    .await?;
    sqlx::query("UPDATE kubernetes_applications SET manifest_yaml=?,manifest_hash=?,components_json=?,migrations_json=?,desired_state_json=?,drift_state_json='{}',status='queued',job_id=?,last_error=NULL,applied_by=?,updated_at=?,branch_review_id=NULL WHERE id=?")
        .bind(snapshot.get::<&str,_>("manifest_yaml"))
        .bind(snapshot.get::<&str,_>("manifest_hash"))
        .bind(snapshot.get::<&str,_>("components_json"))
        .bind(snapshot.get::<&str,_>("migrations_json"))
        .bind(snapshot.get::<&str,_>("desired_state_json"))
        .bind(&job).bind(&user.user_id).bind(&now).bind(&app)
        .execute(&mut *transaction).await?;
    transaction.commit().await?;
    jobs::announce_queued(&state, &job);
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "cluster.application.rollback",
        "kubernetes_application",
        Some(&app),
        "success",
        json!({"cluster_id":cluster,"revision_id":revision,"job_id":job}),
    )
    .await?;
    Ok((
        StatusCode::ACCEPTED,
        axum::Json(json!({"id":app,"job_id":job,"status":"queued"})),
    ))
}

#[derive(Deserialize)]
struct ApplyApplicationInput {
    manifest: Option<String>,
    environment_id: Option<String>,
    branch_review_id: Option<String>,
    plan_hash: Option<String>,
}

async fn list_branch_reviews(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let mut connection = state.db.acquire().await?;
    let source = kubernetes_source::current_source(&mut connection, &id)
        .await?
        .ok_or_else(|| ApiError::not_found("GitHub Kubernetes environment not found"))?;
    let rows = sqlx::query("SELECT r.id,r.branch,COALESCE(r.resolved_sha,r.requested_sha) commit_sha,r.created_at,r.job_id,j.status,j.error_message
                            FROM kubernetes_branch_reviews r JOIN jobs j ON j.id=r.job_id
                            WHERE r.environment_id=? AND r.branch=? AND r.cluster_id=? AND r.namespace=? AND r.application=? AND r.clone_url=?
                            ORDER BY r.created_at DESC,r.id DESC LIMIT 12")
        .bind(id).bind(source.branch).bind(source.cluster_id).bind(source.namespace)
        .bind(source.application).bind(source.clone_url).fetch_all(&mut *connection).await?;
    Ok(axum::Json(
        json!({"items":rows_json(rows, &["id","branch","commit_sha","created_at","job_id","status","error_message"])}),
    ))
}

async fn prepare_branch_review(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let source = kubernetes_source::current_source(&mut transaction, &id)
        .await?
        .ok_or_else(|| ApiError::not_found("GitHub Kubernetes environment not found"))?;
    let (review_id, job_id, _) = kubernetes_source::queue(&mut transaction, source, None).await?;
    transaction.commit().await?;
    jobs::announce_queued(&state, &job_id);
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "cluster.application.prepare",
        "environment",
        Some(&id),
        "success",
        json!({"review_id":review_id,"job_id":job_id}),
    )
    .await?;
    Ok((
        StatusCode::ACCEPTED,
        axum::Json(json!({"id":review_id,"job_id":job_id})),
    ))
}

async fn kubernetes_preview_environment(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(environment): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    if state.config.demo_mode {
        return Err(ApiError::not_found("Preview is unavailable"));
    }
    let row = sqlx::query("SELECT e.id,e.name,e.branch_pattern,e.cluster_id,e.kubernetes_namespace,p.slug,p.name project_name
        FROM branch_previews b JOIN environments e ON e.id=b.environment_id JOIN projects p ON p.id=b.project_id
        WHERE b.environment_id=? AND b.pull_request_number IS NOT NULL AND b.expires_at>unixepoch() AND b.cleanup_job_id IS NULL")
        .bind(environment).fetch_optional(&state.db).await?
        .ok_or_else(|| ApiError::not_found("Preview expired or is unavailable"))?;
    Ok(axum::Json(json!({
        "id":row.get::<String,_>("id"),"name":row.get::<String,_>("name"),"runtime_engine":"kubernetes",
        "branch_pattern":row.get::<String,_>("branch_pattern"),"cluster_id":row.get::<String,_>("cluster_id"),
        "kubernetes_namespace":row.get::<String,_>("kubernetes_namespace"), "project_slug":row.get::<String,_>("slug"),
        "project_name":row.get::<String,_>("project_name"),"repository_provider":"github","pull_request_preview":true,
    })))
}

async fn ready_branch_review(
    connection: &mut sqlx::SqliteConnection,
    environment_id: &str,
    review_id: &str,
) -> ApiResult<(String, String, String, String)> {
    let source = kubernetes_source::current_source(connection, environment_id)
        .await?
        .ok_or_else(|| ApiError::not_found("GitHub Kubernetes environment not found"))?;
    sqlx::query_as("SELECT r.cluster_id,r.resolved_sha,r.manifest_yaml,r.scoped_variables_json
                    FROM kubernetes_branch_reviews r JOIN jobs j ON j.id=r.job_id
                    WHERE r.id=? AND r.environment_id=? AND r.branch=? AND r.cluster_id=? AND r.namespace=? AND r.application=? AND r.clone_url=?
                    AND j.status='succeeded' AND r.manifest_yaml IS NOT NULL
                    AND NOT EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=r.environment_id
                      AND b.pull_request_number IS NOT NULL AND (b.preview_sha!=r.resolved_sha OR b.expires_at<=unixepoch() OR b.cleanup_job_id IS NOT NULL))")
        .bind(review_id).bind(environment_id).bind(source.branch).bind(source.cluster_id).bind(source.namespace)
        .bind(source.application).bind(source.clone_url).fetch_optional(connection).await?
        .ok_or_else(|| ApiError::conflict("This Git review is unavailable for the current environment. Prepare a new review."))
}

async fn get_branch_review(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((environment_id, review_id)): Path<(String, String)>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let mut connection = state.db.acquire().await?;
    let (_, sha, manifest, defaults) =
        ready_branch_review(&mut connection, &environment_id, &review_id).await?;
    let defaults = serde_json::from_str(&defaults).map_err(anyhow::Error::from)?;
    let mut plan = application_manifest::plan_with_variables(&manifest, &defaults)
        .map_err(|_| ApiError::conflict("The Git manifest needs a new review"))?;
    crate::kubernetes_preview_https::add_to_plan(
        &mut connection,
        &environment_id,
        &manifest,
        &mut plan,
    )
    .await
    .map_err(|error| ApiError::conflict(error.to_string()))?;

    Ok(axum::Json(
        json!({"id":review_id,"commit_sha":sha,"manifest":manifest,"plan":plan}),
    ))
}

async fn validate_application_environment_placement(
    connection: &mut sqlx::SqliteConnection,
    environment_id: Option<String>,
    cluster_id: &str,
    application: &str,
    namespace: &str,
) -> ApiResult<Option<String>> {
    let Some(environment_id) = environment_id else {
        validate_project_cluster_group(cluster_id, None)?;
        let ownership: Option<String> =
            sqlx::query_scalar("SELECT ownership_class FROM clusters WHERE id=?")
                .bind(cluster_id)
                .fetch_optional(&mut *connection)
                .await?;
        if ownership.as_deref() == Some("managed") {
            return Err(ApiError::conflict(
                "Apply managed Kubernetes applications from an assigned project environment",
            ));
        }
        return Ok(None);
    };
    let placement = sqlx::query("SELECT e.runtime_engine,e.cluster_id,e.kubernetes_namespace,p.slug project_slug,p.group_id,c.ownership_class cluster_ownership_class FROM environments e JOIN projects p ON p.id=e.project_id LEFT JOIN clusters c ON c.id=e.cluster_id WHERE e.id=?")
        .bind(&environment_id)
        .fetch_optional(&mut *connection)
        .await?
        .ok_or_else(|| ApiError::bad_request("Environment does not exist"))?;
    if placement.get::<String, _>("runtime_engine") != "kubernetes" {
        return Err(ApiError::conflict(
            "This environment is assigned to Docker / Compose",
        ));
    }
    if placement.get::<Option<String>, _>("cluster_id").as_deref() != Some(cluster_id) {
        return Err(ApiError::conflict(
            "Apply through the cluster assigned to this environment",
        ));
    }
    validate_project_cluster_group(cluster_id, placement.get::<Option<&str>, _>("group_id"))?;
    if placement
        .get::<Option<String>, _>("kubernetes_namespace")
        .as_deref()
        != Some(namespace)
    {
        return Err(ApiError::bad_request(
            "Manifest namespace must match the environment's dedicated namespace",
        ));
    }
    if placement.get::<String, _>("project_slug") != application {
        return Err(ApiError::bad_request(
            "Manifest application name must match the assigned project slug",
        ));
    }
    if placement
        .get::<Option<String>, _>("cluster_ownership_class")
        .as_deref()
        == Some("managed")
        && !has_applied_namespace_grant(&mut *connection, cluster_id, namespace).await?
    {
        return Err(ApiError::conflict(
            "Grant this managed cluster current access to the environment namespace before applying",
        ));
    }
    let claimed: Option<String> = sqlx::query_scalar(
        "SELECT id FROM kubernetes_applications WHERE environment_id=? AND NOT (cluster_id=? AND application=? AND namespace=?)",
    )
    .bind(&environment_id)
    .bind(cluster_id)
    .bind(application)
    .bind(namespace)
    .fetch_optional(&mut *connection)
    .await?;
    if claimed.is_some() {
        return Err(ApiError::conflict(
            "This environment is already bound to another Kubernetes application",
        ));
    }
    Ok(Some(environment_id))
}

async fn apply_cluster_application(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(cluster_id): Path<String>,
    axum::Json(input): axum::Json<ApplyApplicationInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_demo_mutation(&headers, &state).await?;
    apply_kubernetes_plan(state, user, cluster_id, input, None).await
}

async fn apply_kubernetes_plan(
    state: AppState,
    user: UserSession,
    cluster_id: String,
    input: ApplyApplicationInput,
    approved_request: Option<(String, String)>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    apply_kubernetes_plan_on(
        state,
        user,
        cluster_id,
        input,
        approved_request,
        transaction,
    )
    .await
}

async fn apply_kubernetes_plan_on(
    state: AppState,
    user: UserSession,
    cluster_id: String,
    input: ApplyApplicationInput,
    approved_request: Option<(String, String)>,
    mut transaction: sqlx::Transaction<'_, sqlx::Sqlite>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let environment_id = optional_nonempty(input.environment_id);
    let branch_review_id = optional_nonempty(input.branch_review_id);
    let (manifest, commit_sha, defaults) = match (&branch_review_id, input.manifest) {
        (Some(review_id), None) => {
            let id = environment_id.as_deref().ok_or_else(|| {
                ApiError::bad_request("Choose the environment for this Git review")
            })?;
            let (review_cluster_id, sha, manifest, defaults) =
                ready_branch_review(&mut transaction, id, review_id).await?;
            if review_cluster_id != cluster_id {
                return Err(ApiError::conflict(
                    "Apply through the cluster assigned to this Git review",
                ));
            }
            (
                manifest,
                Some(sha),
                serde_json::from_str(&defaults).map_err(anyhow::Error::from)?,
            )
        }
        (None, Some(manifest)) => {
            let defaults = crate::kubernetes_variables::resolve(
                &mut transaction,
                environment_id.as_deref(),
                None,
            )
            .await?;
            (manifest, None, defaults)
        }
        _ => {
            return Err(ApiError::bad_request(
                "Provide a manifest or a Git review ID",
            ));
        }
    };
    let mut plan = application_manifest::plan_with_variables(&manifest, &defaults)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    if is_system_namespace(&plan.namespace) {
        return Err(ApiError::bad_request(
            "Applications require a dedicated non-system namespace",
        ));
    }
    if !state.config.demo_mode && !plan.production_ready {
        return Err(ApiError::bad_request(
            "Pin every container image by sha256 digest before applying to a real cluster",
        ));
    }
    if plan.namespace.starts_with("deplj-pr-") {
        let active = sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM branch_previews b JOIN environments e ON e.id=b.environment_id
            WHERE e.id=? AND e.kubernetes_namespace=? AND e.cluster_id=? AND b.pull_request_number IS NOT NULL
            AND b.preview_sha=? AND b.expires_at>unixepoch() AND b.cleanup_job_id IS NULL)")
            .bind(&environment_id).bind(&plan.namespace).bind(&cluster_id).bind(&commit_sha)
            .fetch_one(&mut *transaction).await?;
        if !active {
            return Err(ApiError::conflict(
                "Apply this namespace from the current pull request review",
            ));
        }
        crate::kubernetes_preview_https::add_to_plan(
            &mut transaction,
            environment_id.as_deref().unwrap_or_default(),
            &manifest,
            &mut plan,
        )
        .await
        .map_err(|error| ApiError::conflict(error.to_string()))?;
    }
    let hash = &plan.manifest_hash;
    if input
        .plan_hash
        .as_ref()
        .is_some_and(|expected| expected != hash)
        || (branch_review_id.is_none() && !defaults.is_empty() && input.plan_hash.is_none())
    {
        return Err(ApiError::conflict(
            "Validate and render the application again before applying its current variables",
        ));
    }
    let cluster = sqlx::query("SELECT status FROM clusters WHERE id=?")
        .bind(&cluster_id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or_else(|| ApiError::not_found("Cluster not found"))?;
    if cluster.get::<String, _>("status") != "connected" {
        return Err(ApiError::conflict(
            "Test the cluster connection successfully before applying an application",
        ));
    }
    if crate::bundled_runtimes::cluster_project(&cluster_id).is_some()
        && project_k3s_backups::busy(&cluster_id)
    {
        return Err(ApiError::conflict(
            "Wait for the cluster backup or restore to finish",
        ));
    }
    let environment_id = validate_application_environment_placement(
        &mut transaction,
        environment_id,
        &cluster_id,
        &plan.application,
        &plan.namespace,
    )
    .await?;
    let protected = kubernetes_approvals::protected_target(
        &mut transaction,
        kubernetes_approvals::ApprovalTarget {
            environment: environment_id.as_deref(),
            cluster: &cluster_id,
            namespace: &plan.namespace,
        },
    )
    .await?;
    if protected.is_some() && protected != environment_id {
        return Err(ApiError::conflict(
            "Open the protected project environment to request deployment approval",
        ));
    }
    let existing = sqlx::query("SELECT a.id,a.status,a.manifest_hash,a.job_id,a.environment_id,j.status AS job_status FROM kubernetes_applications a LEFT JOIN jobs j ON j.id=a.job_id WHERE a.cluster_id=? AND a.application=? AND a.namespace=?")
        .bind(&cluster_id)
        .bind(&plan.application)
        .bind(&plan.namespace)
        .fetch_optional(&mut *transaction)
        .await?;
    if let Some(existing) = &existing {
        if environment_id.is_none()
            && existing
                .get::<Option<String>, _>("environment_id")
                .is_some()
        {
            return Err(ApiError::conflict(
                "Open the assigned project environment to apply this Kubernetes application",
            ));
        }
        let status: String = existing.get("status");
        let job_status: Option<String> = existing.get("job_status");
        if matches!(
            job_status.as_deref(),
            Some("queued" | "running" | "retrying")
        ) {
            return Err(ApiError::conflict(
                "This application already has an apply job in progress",
            ));
        }
        if approved_request.is_none()
            && status == "ready"
            && existing.get::<String, _>("manifest_hash") == *hash
            && (protected.is_none()
                || existing.get::<Option<String>, _>("environment_id") == environment_id)
        {
            if branch_review_id.is_some()
                || (environment_id.is_some()
                    && existing.get::<Option<String>, _>("environment_id") != environment_id)
            {
                sqlx::query(
                    "UPDATE kubernetes_applications SET environment_id=COALESCE(?,environment_id),branch_review_id=COALESCE(?,branch_review_id),updated_at=? WHERE id=?",
                )
                .bind(&environment_id)
                .bind(&branch_review_id)
                .bind(Utc::now().to_rfc3339())
                .bind(existing.get::<String, _>("id"))
                .execute(&mut *transaction)
                .await?;
            }
            transaction.commit().await?;
            if branch_review_id.is_some() {
                audit(
                    &state.db,
                    "user",
                    Some(&user.user_id),
                    "cluster.application.confirm_matching_plan",
                    "kubernetes_application",
                    Some(&existing.get::<String, _>("id")),
                    "success",
                    json!({"cluster_id":cluster_id,"environment_id":environment_id,"branch_review_id":branch_review_id,"commit_sha":commit_sha,"manifest_hash":hash}),
                )
                .await?;
            }
            return Ok((
                StatusCode::OK,
                axum::Json(json!({
                    "id":existing.get::<String,_>("id"),
                    "job_id":existing.get::<Option<String>,_>("job_id"),
                    "status":"ready",
                    "idempotent":true
                })),
            ));
        }
    }
    let base_job: Option<String> = existing.as_ref().and_then(|row| row.get("job_id"));
    if let Some((group, request)) = &approved_request {
        kubernetes_approvals::authorize_apply(&mut transaction, group, &user).await?;
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM kubernetes_review_decisions
             WHERE id=? AND group_id=? AND environment_id=? AND manifest_hash=? AND branch_review_id IS ?
               AND base_job_id IS ? AND job_id IS NULL AND superseded_at IS NULL
               AND required_reviewers>0 AND NOT approval_expired AND NOT approval_rejected AND policy_revision=approval_revision AND approval_count>=required_reviewers)",
        ).bind(request).bind(group).bind(&environment_id).bind(hash).bind(&branch_review_id).bind(&base_job)
            .fetch_one(&mut *transaction).await?;
        if !valid || protected.is_none() {
            return Err(ApiError::conflict(
                "The current plan needs more approvals or a new approval request",
            ));
        }
    } else if let Some(environment) = protected.as_deref() {
        let response = kubernetes_approvals::submit(
            &mut transaction,
            &user,
            kubernetes_approvals::Submission {
                environment,
                cluster: &cluster_id,
                review: branch_review_id.as_deref(),
                commit: commit_sha.as_deref(),
                manifest: &manifest,
                plan: &plan,
                base_job: base_job.as_deref(),
            },
        )
        .await?;
        transaction.commit().await?;
        return Ok((StatusCode::ACCEPTED, axum::Json(response)));
    }
    let application_id = existing
        .map(|row| row.get::<String, _>("id"))
        .unwrap_or_else(|| Uuid::now_v7().to_string());
    let now = Utc::now().to_rfc3339();
    let components = serde_json::to_string(&plan.components).map_err(anyhow::Error::from)?;
    let migrations = serde_json::to_string(&plan.migrations).map_err(anyhow::Error::from)?;
    let desired_state = json!({
        "field_manager":"deplj",
        "force_conflicts":false,
        "manifest_hash":hash,
        "resources":plan.resources
    });
    sqlx::query("INSERT INTO kubernetes_applications(id,cluster_id,environment_id,application,namespace,manifest_yaml,manifest_hash,components_json,migrations_json,desired_state_json,drift_state_json,status,applied_by,created_at,updated_at,branch_review_id) VALUES (?,?,?,?,?,?,?,?,?,?,'{}','queued',?,?,?,?) ON CONFLICT(cluster_id,application,namespace) DO UPDATE SET environment_id=COALESCE(excluded.environment_id,kubernetes_applications.environment_id),manifest_yaml=excluded.manifest_yaml,manifest_hash=excluded.manifest_hash,components_json=excluded.components_json,migrations_json=excluded.migrations_json,desired_state_json=excluded.desired_state_json,drift_state_json='{}',status='queued',job_id=NULL,last_error=NULL,applied_by=excluded.applied_by,updated_at=excluded.updated_at,branch_review_id=excluded.branch_review_id")
        .bind(&application_id)
        .bind(&cluster_id)
        .bind(&environment_id)
        .bind(&plan.application)
        .bind(&plan.namespace)
        .bind(&plan.manifest_yaml)
        .bind(hash)
        .bind(components)
        .bind(migrations)
        .bind(desired_state.to_string())
        .bind(&user.user_id)
        .bind(&now)
        .bind(&now)
        .bind(&branch_review_id)
        .execute(&mut *transaction)
        .await?;
    let job_id = jobs::enqueue_on(
        &mut transaction,
        "cluster.application.apply",
        json!({"application_id":application_id,"approval_id":approved_request.as_ref().map(|(_,id)| id)}),
        &format!(
            "cluster.application.apply:{application_id}:{hash}:{}",
            Uuid::now_v7()
        ),
    )
    .await?;
    sqlx::query("UPDATE kubernetes_applications SET job_id=?,updated_at=? WHERE id=?")
        .bind(&job_id)
        .bind(&now)
        .bind(&application_id)
        .execute(&mut *transaction)
        .await?;
    if let Some((group, request)) = &approved_request {
        sqlx::query("UPDATE kubernetes_deployment_requests SET job_id=? WHERE id=?")
            .bind(&job_id)
            .bind(request)
            .execute(&mut *transaction)
            .await?;
        audit(
            &mut *transaction,
            "user",
            Some(&user.user_id),
            "kubernetes_approval.apply",
            "kubernetes_deployment_request",
            Some(request),
            "success",
            json!({"group_id":group,"job_id":job_id}),
        )
        .await?;
    }
    transaction.commit().await?;
    jobs::announce_queued(&state, &job_id);
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "cluster.application.queue",
        "kubernetes_application",
        Some(&application_id),
        "success",
        json!({"cluster_id":cluster_id,"environment_id":environment_id,"application":plan.application,"namespace":plan.namespace,"manifest_hash":hash,"branch_review_id":branch_review_id,"commit_sha":commit_sha}),
    )
    .await?;
    Ok((
        StatusCode::ACCEPTED,
        axum::Json(json!({"id":application_id,"job_id":job_id,"status":"queued"})),
    ))
}

async fn upsert_cluster(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<ClusterInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    if input
        .id
        .as_deref()
        .and_then(crate::bundled_runtimes::cluster_project)
        .is_some()
    {
        return Err(ApiError::conflict(
            "Manage this dedicated cluster from its project page",
        ));
    }
    store_cluster(&state, Some(&user), input).await
}

async fn store_cluster(
    state: &AppState,
    user: Option<&UserSession>,
    input: ClusterInput,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    if input.name.trim().is_empty() {
        return Err(ApiError::bad_request("Cluster name is required"));
    }
    if !["k3s", "kubernetes"].contains(&input.provider.as_str()) {
        return Err(ApiError::bad_request("Provider must be k3s or kubernetes"));
    }
    let distribution = if input.provider == "k3s" {
        "k3s"
    } else {
        input.distribution.as_deref().unwrap_or("generic").trim()
    };
    const DISTRIBUTIONS: &[&str] = &[
        "k3s", "rke2", "k0s", "kubeadm", "microk8s", "talos", "eks", "aks", "gke", "generic",
    ];
    if !DISTRIBUTIONS.contains(&distribution) {
        return Err(ApiError::bad_request("Unsupported Kubernetes distribution"));
    }
    let namespace = input
        .default_namespace
        .as_deref()
        .unwrap_or("default")
        .trim();
    if !validate_slug(namespace) {
        return Err(ApiError::bad_request(
            "Namespace must use lowercase Kubernetes name characters",
        ));
    }
    let id = input.id.unwrap_or_else(|| Uuid::now_v7().to_string());
    let now = Utc::now().to_rfc3339();
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let lifecycle_owned: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM managed_cluster_installations WHERE cluster_id=?")
            .bind(&id)
            .fetch_one(&mut *transaction)
            .await?;
    if lifecycle_owned > 0 {
        return Err(ApiError::conflict(
            "Clusters claimed by the host lifecycle cannot use the external-cluster editor",
        ));
    }
    let existing_profile = sqlx::query(
        "SELECT server_url,context_name,auth_mode,ownership_class,kubeconfig_secret_id FROM clusters WHERE id=?",
    )
    .bind(&id)
    .fetch_optional(&mut *transaction)
    .await?;
    if existing_profile
        .as_ref()
        .is_some_and(|row| row.get::<String, _>("ownership_class") == "managed")
    {
        return Err(ApiError::conflict(
            "Managed clusters can only be changed through the authenticated host lifecycle",
        ));
    }
    let mut server_url = existing_profile
        .as_ref()
        .and_then(|row| row.get::<Option<String>, _>("server_url"));
    let mut context_name = existing_profile
        .as_ref()
        .and_then(|row| row.get::<Option<String>, _>("context_name"));
    let mut auth_mode = existing_profile
        .as_ref()
        .and_then(|row| row.get::<Option<String>, _>("auth_mode"));
    let mut secret_id = existing_profile
        .as_ref()
        .and_then(|row| row.get::<Option<String>, _>("kubeconfig_secret_id"));
    if let Some(kubeconfig) = input.kubeconfig.filter(|value| !value.trim().is_empty()) {
        let profile =
            kubernetes::validate_kubeconfig(kubeconfig.as_bytes(), input.context_name.as_deref())
                .map_err(|error| ApiError::bad_request(error.to_string()))?;
        server_url = Some(profile.server_url);
        context_name = Some(profile.context_name);
        auth_mode = Some(profile.auth_mode);
        let sid = secret_id
            .clone()
            .unwrap_or_else(|| Uuid::now_v7().to_string());
        let (nonce, ciphertext) = state.vault.encrypt(kubeconfig.as_bytes())?;
        secret_id = Some(sqlx::query_scalar("INSERT INTO secrets(id,scope_type,scope_id,name,nonce,ciphertext,created_at,updated_at) VALUES (?,'cluster',?,'kubeconfig',?,?,?,?) ON CONFLICT(scope_type,scope_id,name) DO UPDATE SET nonce=excluded.nonce,ciphertext=excluded.ciphertext,updated_at=excluded.updated_at RETURNING id")
            .bind(&sid).bind(&id).bind(nonce).bind(ciphertext).bind(&now).bind(&now).fetch_one(&mut *transaction).await?);
    }
    if secret_id.is_none() {
        return Err(ApiError::bad_request(
            "A safe embedded-credential kubeconfig is required",
        ));
    }
    sqlx::query("INSERT INTO clusters(id,name,provider,ownership_class,distribution,auth_mode,connection_capabilities_json,server_url,context_name,default_namespace,kubeconfig_secret_id,status,created_at,updated_at) VALUES (?,?,'kubernetes','external',?,?,?,?,?,?,?,'not_tested',?,?) ON CONFLICT(id) DO UPDATE SET name=excluded.name,provider='kubernetes',distribution=excluded.distribution,auth_mode=excluded.auth_mode,connection_capabilities_json=excluded.connection_capabilities_json,server_url=excluded.server_url,context_name=excluded.context_name,default_namespace=excluded.default_namespace,kubeconfig_secret_id=excluded.kubeconfig_secret_id,status='not_tested',last_error=NULL,updated_at=excluded.updated_at")
        .bind(&id).bind(input.name.trim()).bind(distribution).bind(&auth_mode)
        .bind(json!({"safe_embedded_credentials":true,"exec_auth":false,"file_credentials":false}).to_string())
        .bind(&server_url).bind(&context_name).bind(namespace).bind(secret_id).bind(&now).bind(&now).execute(&mut *transaction).await?;
    transaction.commit().await?;
    audit(
        &state.db,
        if user.is_some() { "user" } else { "system" },
        user.map(|session| session.user_id.as_str()),
        "cluster.configure",
        "cluster",
        Some(&id),
        "success",
        json!({"provider":"kubernetes","ownership_class":"external","distribution":distribution,"auth_mode":auth_mode,"namespace":namespace}),
    )
    .await?;
    Ok((StatusCode::CREATED, axum::Json(json!({"id":id}))))
}

pub(crate) async fn store_local_k3s(
    state: &AppState,
    id: &str,
    kubeconfig: String,
) -> ApiResult<()> {
    let existing = sqlx::query_as::<_, (String, String)>(
        "SELECT name,default_namespace FROM clusters WHERE id=?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let (name, namespace) = existing.unwrap_or_else(|| ("Local k3s".into(), "default".into()));
    let _ = store_cluster(
        state,
        None,
        ClusterInput {
            id: Some(id.into()),
            name,
            provider: "k3s".into(),
            distribution: None,
            context_name: None,
            default_namespace: Some(namespace),
            kubeconfig: Some(kubeconfig),
        },
    )
    .await?;
    Ok(())
}

fn require_local_k3s(state: &AppState) -> ApiResult<()> {
    if !state.config.local_k3s || state.config.demo_mode {
        return Err(ApiError::not_found(
            "Local k3s is unavailable on this installation",
        ));
    }
    Ok(())
}

async fn local_k3s_status(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    require_local_k3s(&state)?;
    Ok(axum::Json(crate::local_k3s::status(&state).await?))
}

#[derive(Deserialize)]
struct LocalK3sInput {
    desired: crate::local_k3s::Desired,
    confirmation: Option<String>,
}

async fn request_local_k3s(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<LocalK3sInput>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    require_local_k3s(&state)?;
    if input
        .desired
        .confirmation()
        .is_some_and(|expected| input.confirmation.as_deref() != Some(expected))
    {
        return Err(ApiError::bad_request(
            "Confirm the exact local k3s action first",
        ));
    }
    if !crate::local_k3s::request(&state, input.desired).await? {
        return Err(ApiError::conflict(
            "A local k3s operation is already running. Try again shortly.",
        ));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "runtime.local_k3s.request",
        "runtime",
        Some("local_k3s"),
        "success",
        json!({"desired":input.desired}),
    )
    .await?;
    Ok(StatusCode::ACCEPTED)
}

async fn list_bundled_runtimes(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    if !state.config.bundled_runtimes {
        return Err(ApiError::not_found(
            "Bundled runtimes are unavailable on this installation",
        ));
    }
    let items = crate::bundled_runtimes::Runtime::ALL.map(|runtime| runtime.status());
    Ok(axum::Json(json!({"items":items})))
}

async fn bundled_host_capacity(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    if !state.config.bundled_runtimes {
        return Err(ApiError::not_found(
            "Bundled runtimes are unavailable on this installation",
        ));
    }
    let snapshot = crate::bundled_runtimes::host_capacity().await;
    Ok(axum::Json(json!({"snapshot":snapshot})))
}

#[derive(Deserialize)]
struct BundledRuntimeInput {
    state: crate::bundled_runtimes::DesiredState,
}

async fn request_bundled_runtime(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(runtime): Path<crate::bundled_runtimes::Runtime>,
    axum::Json(input): axum::Json<BundledRuntimeInput>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    if !state.config.bundled_runtimes {
        return Err(ApiError::not_found(
            "Bundled runtimes are unavailable on this installation",
        ));
    }
    runtime.request(input.state)?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "runtime.bundled.request",
        "runtime",
        None,
        "success",
        json!({"runtime":runtime,"requested":input.state.as_str()}),
    )
    .await?;
    Ok(StatusCode::ACCEPTED)
}

async fn connect_bundled_cluster(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, true).await?;
    if !state.config.bundled_runtimes {
        return Err(ApiError::not_found(
            "Bundled runtimes are unavailable on this installation",
        ));
    }
    let kubeconfig = crate::bundled_runtimes::kubeconfig().await.map_err(|_| {
        ApiError::conflict("Bundled k3s credentials are not ready. Start k3s and try again.")
    })?;
    let id = "bundled-local-k3s";
    let _ = upsert_cluster(
        headers.clone(),
        State(state.clone()),
        axum::Json(ClusterInput {
            id: Some(id.into()),
            name: "Bundled k3s".into(),
            provider: "k3s".into(),
            distribution: None,
            context_name: None,
            default_namespace: None,
            kubeconfig: Some(kubeconfig),
        }),
    )
    .await?;
    test_cluster(headers, State(state), Path(id.into())).await
}

async fn project_k3s_identity(state: &AppState, id: &str) -> ApiResult<(String, String)> {
    if !state.config.bundled_runtimes {
        return Err(ApiError::not_found(
            "Bundled runtimes are unavailable on this installation",
        ));
    }
    if Uuid::parse_str(id)
        .ok()
        .is_none_or(|uuid| uuid.to_string() != id)
    {
        return Err(ApiError::not_found("Project not found"));
    }
    let name = sqlx::query_scalar::<_, String>("SELECT name FROM project_groups WHERE id=?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    Ok((
        format!("{}{id}", crate::bundled_runtimes::PROJECT_CLUSTER_PREFIX),
        name,
    ))
}

async fn get_project_k3s(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let (cluster_id, _) = project_k3s_identity(&state, &id).await?;
    let runtime = crate::bundled_runtimes::service_status(&cluster_id);
    let connection = sqlx::query_scalar::<_, String>("SELECT status FROM clusters WHERE id=?")
        .bind(&cluster_id)
        .fetch_optional(&state.db)
        .await?;
    let credentials_ready = crate::bundled_runtimes::project_kubeconfig_path(&cluster_id).is_file();
    Ok(axum::Json(
        json!({"cluster_id":cluster_id,"runtime":runtime,"connection_status":connection,"credentials_ready":credentials_ready}),
    ))
}

async fn request_project_k3s(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<BundledRuntimeInput>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let (cluster_id, _) = project_k3s_identity(&state, &id).await?;
    {
        let _lifecycle = PROJECT_K3S_MUTATIONS.lock().await;
        ensure_project_k3s_not_deleting(&cluster_id)?;
        crate::bundled_runtimes::request_state(&cluster_id, input.state)?;
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "runtime.project_k3s.request",
        "project_group",
        Some(&id),
        "success",
        json!({"cluster_id":cluster_id,"requested":input.state.as_str()}),
    )
    .await?;
    Ok(StatusCode::ACCEPTED)
}

async fn connect_project_k3s(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    let (cluster_id, name) = project_k3s_identity(&state, &id).await?;
    let lifecycle = PROJECT_K3S_MUTATIONS.lock().await;
    ensure_project_k3s_not_deleting(&cluster_id)?;
    let kubeconfig = crate::bundled_runtimes::project_kubeconfig(&cluster_id)
        .await
        .map_err(|_| {
            ApiError::conflict("Project k3s is still starting. Try connecting again in a moment.")
        })?;
    let _ = store_cluster(
        &state,
        Some(&user),
        ClusterInput {
            id: Some(cluster_id.clone()),
            name: format!("{name} k3s"),
            provider: "k3s".into(),
            distribution: None,
            context_name: None,
            default_namespace: Some("deplj-project".into()),
            kubeconfig: Some(kubeconfig),
        },
    )
    .await?;
    drop(lifecycle);
    test_cluster(headers, State(state), Path(cluster_id)).await
}

#[derive(Deserialize)]
struct ProjectNamespaceInput {
    name: String,
}

async fn prepare_project_k3s_namespace(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<ProjectNamespaceInput>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    let (cluster, _) = project_k3s_identity(&state, &id).await?;
    let name = input.name.trim();
    if name.len() > 63 || !validate_slug(name) || is_system_namespace(name) {
        return Err(ApiError::bad_request(
            "Use a non-system namespace of up to 63 lowercase letters, digits, or hyphens",
        ));
    }
    let lifecycle = PROJECT_K3S_MUTATIONS.lock().await;
    ensure_project_k3s_not_deleting(&cluster)?;
    let runtime = crate::bundled_runtimes::service_status(&cluster);
    if runtime.state != "running" || runtime.requested != Some("running") {
        return Err(ApiError::conflict("Start the project’s k3s cluster first"));
    }
    let connected: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM clusters WHERE id=? AND status='connected')",
    )
    .bind(&cluster)
    .fetch_one(&state.db)
    .await?;
    if !connected {
        return Err(ApiError::conflict(
            "Connect the project’s k3s cluster first",
        ));
    }
    let created = prepare_k3s_namespace(&state, &cluster, name).await?;
    drop(lifecycle);
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "runtime.project_k3s.namespace.prepare",
        "project_group",
        Some(&id),
        "success",
        json!({"namespace":name,"created":created}),
    )
    .await?;
    Ok(axum::Json(json!({"name":name,"created":created})))
}

async fn prepare_local_k3s_namespace(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<ProjectNamespaceInput>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    let local_id = id
        .strip_prefix("deplj-k3s-")
        .is_some_and(|suffix| suffix.len() == 32 && suffix.bytes().all(|c| c.is_ascii_hexdigit()));
    if !state.config.local_k3s || state.config.demo_mode || !local_id {
        return Err(ApiError::not_found("Local k3s cluster not found"));
    }
    let connected: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM clusters WHERE id=? AND server_url=? AND status='connected')",
    )
    .bind(&id)
    .bind(format!("https://{id}:6443"))
    .fetch_one(&state.db)
    .await?;
    if !connected {
        return Err(ApiError::conflict("Wait for Local k3s to be ready"));
    }
    let name = input.name.trim();
    if name.len() > 63 || !validate_slug(name) || is_system_namespace(name) {
        return Err(ApiError::bad_request(
            "Use a non-system namespace of up to 63 lowercase letters, digits, or hyphens",
        ));
    }
    let created = prepare_k3s_namespace(&state, &id, name).await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "runtime.local_k3s.namespace.prepare",
        "cluster",
        Some(&id),
        "success",
        json!({"namespace":name,"created":created}),
    )
    .await?;
    Ok(axum::Json(json!({"name":name,"created":created})))
}

async fn prepare_k3s_namespace(state: &AppState, cluster: &str, name: &str) -> ApiResult<bool> {
    let created = kubernetes::run_kubectl(
        state,
        cluster,
        &[
            "create".into(),
            "namespace".into(),
            name.into(),
            "--request-timeout=5s".into(),
        ],
        Duration::from_secs(8),
    )
    .await?
    .success;
    if !created {
        let output = kubernetes::run_kubectl(
            state,
            cluster,
            &[
                "get".into(),
                "namespace".into(),
                name.into(),
                "-o".into(),
                "jsonpath={.status.phase}".into(),
                "--request-timeout=5s".into(),
            ],
            Duration::from_secs(8),
        )
        .await?;
        if !output.success || output.stdout.trim() != "Active" {
            return Err(ApiError::conflict(
                "The namespace could not be prepared. Check cluster connectivity or choose a different name.",
            ));
        }
    }
    Ok(created)
}

fn ensure_project_k3s_not_deleting(cluster_id: &str) -> ApiResult<()> {
    if project_k3s_backups::busy(cluster_id) {
        return Err(ApiError::conflict(
            "Wait for the cluster backup or restore to finish",
        ));
    }
    if crate::bundled_runtimes::project_deletion_requested(cluster_id) {
        return Err(ApiError::conflict(
            "Wait for this cluster to finish deleting",
        ));
    }
    Ok(())
}

async fn delete_project_k3s(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let (cluster_id, _) = project_k3s_identity(&state, &id).await?;
    let removed = {
        let _lifecycle = PROJECT_K3S_MUTATIONS.lock().await;
        if project_k3s_backups::busy(&cluster_id) {
            return Err(ApiError::conflict(
                "Wait for the cluster backup or restore to finish",
            ));
        }
        let runtime = crate::bundled_runtimes::service_status(&cluster_id);
        if runtime.requested == Some("deleted") {
            return Ok(StatusCode::ACCEPTED);
        }
        let removed = remove_cluster_records(&state.db, &cluster_id).await?;
        if removed.is_none() && runtime.requested.is_none() {
            return Ok(StatusCode::ACCEPTED);
        }
        // Only hand the request to Docker once no environment can select this cluster.
        crate::bundled_runtimes::request_project_deletion(&cluster_id)?;
        removed
    };
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "runtime.project_k3s.delete.request",
        "project_group",
        Some(&id),
        "success",
        json!({"cluster_id":cluster_id,"registered":removed.is_some()}),
    )
    .await?;
    Ok(StatusCode::ACCEPTED)
}

async fn list_project_k3s_backups(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let (cluster, _) = project_k3s_identity(&state, &id).await?;
    let items = project_k3s_backups::list(&id)
        .await
        .map_err(anyhow::Error::from)?;
    let runtime_image = project_k3s_backups::current_image(&cluster).await;
    let upgrade_target = project_k3s_backups::configured_upgrade().await;
    let upgrade_available = runtime_image
        .as_deref()
        .zip(upgrade_target.as_deref())
        .is_some_and(|(current, target)| project_k3s_backups::supports_upgrade(current, target));
    let rollback_id = project_k3s_backups::rollback_backup_id(&cluster).await;
    let rollback_backup = rollback_id
        .as_deref()
        .zip(runtime_image.as_deref())
        .and_then(|(backup_id, current)| {
            items.iter().find(|item| {
                item.id == backup_id && project_k3s_backups::rollback_matches(item, current)
            })
        });
    Ok(axum::Json(json!({
        "items":items,
        "rollback_backup":rollback_backup,
        "schedule":project_backup_scheduler::schedule_view(&state, &id).await?,
        "image":project_k3s_backups::image_for(&cluster).await,
        "runtime_image":runtime_image,
        "upgrade_target":upgrade_target,
        "upgrade_available":upgrade_available,
        "operation":project_k3s_backups::operation(&cluster).await,
        "last_drill":project_k3s_backups::last_drill(&cluster).await,
        "busy":project_k3s_backups::busy(&cluster)
    })))
}

async fn save_project_backup_schedule(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<project_backup_scheduler::ScheduleInput>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    project_k3s_identity(&state, &id).await?;
    if input.hour_utc > 23
        || !(2..=30).contains(&input.retain)
        || input.drill_interval_days.is_some_and(|days| days > 90)
    {
        return Err(ApiError::bad_request(
            "Choose a UTC hour from 0 to 23, retention from 2 to 30 backups, and a drill interval from 0 to 90 days",
        ));
    }
    if input.enabled
        && (!project_backup_scheduler::remote_configured()
            || project_k3s_backups::image().await.is_none())
    {
        return Err(ApiError::conflict(
            "Configure an age identity and off-host bucket first",
        ));
    }
    let detail = json!({"enabled":input.enabled,"hour_utc":input.hour_utc,"retain":input.retain,"drill_interval_days":input.drill_interval_days});
    if !project_backup_scheduler::save_schedule(&state, &id, input).await? {
        return Err(ApiError::conflict(
            "Wait for the current restore drill to finish before disabling its schedule",
        ));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "runtime.project_k3s.backup.schedule",
        "project_group",
        Some(&id),
        "success",
        detail,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn run_scheduled_project_backup(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    project_k3s_identity(&state, &id).await?;
    if project_k3s_backups::image().await.is_none()
        || !project_backup_scheduler::queue_now(&state, &id).await?
    {
        return Err(ApiError::conflict(
            "Start or create the cluster, enable its schedule, and wait for any active backup to finish",
        ));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "runtime.project_k3s.backup.run_now",
        "project_group",
        Some(&id),
        "success",
        json!({}),
    )
    .await?;
    Ok(StatusCode::ACCEPTED)
}

async fn create_project_k3s_backup(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    request_project_k3s_backup(&headers, &state, &id, None).await
}

#[derive(Deserialize)]
struct RestoreProjectBackup {
    confirm: String,
}

async fn restore_project_k3s_backup(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((id, backup)): Path<(String, String)>,
    axum::Json(input): axum::Json<RestoreProjectBackup>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    if input.confirm != format!("restore:{backup}") {
        return Err(ApiError::bad_request(
            "Confirm the backup selected for restore",
        ));
    }
    request_project_k3s_backup(&headers, &state, &id, Some(&backup)).await
}

async fn request_project_k3s_backup(
    headers: &HeaderMap,
    state: &AppState,
    id: &str,
    backup: Option<&str>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(headers, state, true).await?;
    let (cluster, _) = project_k3s_identity(state, id).await?;
    let operation = Uuid::now_v7().to_string();
    {
        let _lifecycle = PROJECT_K3S_MUTATIONS.lock().await;
        ensure_project_k3s_not_deleting(&cluster)?;
        let image = project_k3s_backups::image_for(&cluster)
            .await
            .ok_or_else(|| {
                ApiError::conflict("Configure an age identity on the bundled runtime controller")
            })?;
        if let Some(backup) = backup {
            let item = project_k3s_backups::get(id, backup)
                .await
                .ok_or_else(|| ApiError::not_found("Backup not found"))?;
            if item.image != image {
                return Err(ApiError::conflict(
                    "Restore requires the same bundled k3s image",
                ));
            }
        } else if crate::bundled_runtimes::service_status(&cluster)
            .requested
            .is_none()
        {
            return Err(ApiError::conflict(
                "Create a project cluster before backing it up",
            ));
        }
        let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
        ensure_project_cluster_idle(&mut transaction, &cluster).await?;
        project_k3s_backups::queue(&cluster, &operation, backup)?;
        transaction.commit().await?;
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "runtime.project_k3s.backup.request",
        "project_group",
        Some(id),
        "success",
        json!({"operation_id":operation,"restore_from":backup}),
    )
    .await?;
    Ok((StatusCode::ACCEPTED, axum::Json(json!({"id":operation}))))
}

async fn drill_project_k3s_backup(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((id, backup)): Path<(String, String)>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    let (cluster, _) = project_k3s_identity(&state, &id).await?;
    let operation = Uuid::now_v7().to_string();
    {
        let _lifecycle = PROJECT_K3S_MUTATIONS.lock().await;
        ensure_project_k3s_not_deleting(&cluster)?;
        let image = project_k3s_backups::image_for(&cluster)
            .await
            .ok_or_else(|| {
                ApiError::conflict("Configure an age identity on the bundled runtime controller")
            })?;
        let item = project_k3s_backups::get(&id, &backup)
            .await
            .ok_or_else(|| ApiError::not_found("Backup not found"))?;
        if item.image != image {
            return Err(ApiError::conflict(
                "The drill requires the same bundled k3s image",
            ));
        }
        project_k3s_backups::queue_operation(&cluster, "drill", &operation, Some(&backup))?;
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "runtime.project_k3s.backup.drill",
        "project_group",
        Some(&id),
        "success",
        json!({"operation_id":operation,"backup_id":backup}),
    )
    .await?;
    Ok((StatusCode::ACCEPTED, axum::Json(json!({"id":operation}))))
}

#[derive(Deserialize)]
struct ProjectK3sUpgrade {
    current: String,
    target: String,
    confirmed: bool,
}

async fn request_project_k3s_upgrade(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<ProjectK3sUpgrade>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    let (cluster, _) = project_k3s_identity(&state, &id).await?;
    let operation = Uuid::now_v7().to_string();
    {
        let _lifecycle = PROJECT_K3S_MUTATIONS.lock().await;
        ensure_project_k3s_not_deleting(&cluster)?;
        let runtime = crate::bundled_runtimes::service_status(&cluster);
        if runtime.state != "running" || runtime.requested != Some("running") {
            return Err(ApiError::conflict(
                "Start the project’s k3s cluster before upgrading",
            ));
        }
        if !input.confirmed || !project_k3s_backups::supports_upgrade(&input.current, &input.target)
        {
            return Err(ApiError::bad_request(
                "Confirm a pinned forward patch or adjacent-minor upgrade",
            ));
        }
        if project_k3s_backups::image_for(&cluster).await.as_deref() != Some(&input.current)
            || project_k3s_backups::configured_upgrade().await.as_deref() != Some(&input.target)
        {
            return Err(ApiError::conflict(
                "Refresh the upgrade review and check the bundle’s age key and target image",
            ));
        }
        let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
        ensure_project_cluster_idle(&mut transaction, &cluster).await?;
        project_k3s_backups::queue_operation(
            &cluster,
            "upgrade",
            &operation,
            Some(&format!("{},{}", input.current, input.target)),
        )?;
        transaction.commit().await?;
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "runtime.project_k3s.upgrade",
        "project_group",
        Some(&id),
        "success",
        json!({
            "operation_id":operation,"from":input.current,"target":input.target
        }),
    )
    .await?;
    Ok((StatusCode::ACCEPTED, axum::Json(json!({"id":operation}))))
}

#[derive(Deserialize)]
struct ProjectK3sRollback {
    backup_id: String,
    sha256: String,
    current: String,
    target: String,
    confirmed: bool,
}

async fn request_project_k3s_rollback(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<ProjectK3sRollback>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    let (cluster, _) = project_k3s_identity(&state, &id).await?;
    if !input.confirmed || !project_k3s_backups::valid_id(&input.backup_id) {
        return Err(ApiError::bad_request(
            "Confirm the reviewed pre-upgrade copy",
        ));
    }
    let operation = Uuid::now_v7().to_string();
    {
        let _lifecycle = PROJECT_K3S_MUTATIONS.lock().await;
        ensure_project_k3s_not_deleting(&cluster)?;
        let runtime = crate::bundled_runtimes::service_status(&cluster);
        if !matches!(runtime.requested, Some("running" | "stopped")) {
            return Err(ApiError::conflict(
                "A dedicated project cluster is required",
            ));
        }
        if project_k3s_backups::busy(&cluster) {
            return Err(ApiError::conflict(
                "Wait for the current cluster operation to finish",
            ));
        }
        let stale_review = || {
            ApiError::conflict(
                "Refresh the rollback review and check the bundle’s age key and pre-upgrade copy",
            )
        };
        if project_k3s_backups::image_for(&cluster).await.as_deref() != Some(&input.current)
            || project_k3s_backups::rollback_backup_id(&cluster)
                .await
                .as_deref()
                != Some(&input.backup_id)
        {
            return Err(stale_review());
        }
        let backup = project_k3s_backups::get(&id, &input.backup_id)
            .await
            .ok_or_else(stale_review)?;
        if backup.image != input.target
            || backup.sha256 != input.sha256
            || !project_k3s_backups::rollback_matches(&backup, &input.current)
        {
            return Err(stale_review());
        }
        let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
        ensure_project_cluster_idle(&mut transaction, &cluster).await?;
        project_k3s_backups::queue_operation(
            &cluster,
            "rollback",
            &operation,
            Some(&format!(
                "{},{},{},{}",
                backup.id, backup.sha256, input.current, backup.image
            )),
        )?;
        transaction.commit().await?;
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "runtime.project_k3s.rollback",
        "project_group",
        Some(&id),
        "success",
        json!({
            "operation_id":operation,"from":input.current,"target":input.target,"backup_id":input.backup_id
        }),
    )
    .await?;
    Ok((StatusCode::ACCEPTED, axum::Json(json!({"id":operation}))))
}

async fn ensure_project_cluster_idle(
    transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    cluster: &str,
) -> ApiResult<()> {
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM kubernetes_applications a LEFT JOIN jobs j ON j.id=a.job_id WHERE a.cluster_id=? AND (a.status IN ('queued','applying') OR j.status IN ('queued','running','retrying')))",
    ).bind(cluster).fetch_one(&mut **transaction).await?;
    if active {
        return Err(ApiError::conflict(
            "Wait for active Kubernetes deployments to finish",
        ));
    }
    Ok(())
}

async fn download_project_k3s_backup(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((id, backup)): Path<(String, String)>,
) -> ApiResult<Response> {
    stream_project_k3s_backup(&headers, &state, &id, &backup, "tar.gz.age").await
}

async fn download_project_k3s_backup_manifest(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((id, backup)): Path<(String, String)>,
) -> ApiResult<Response> {
    stream_project_k3s_backup(&headers, &state, &id, &backup, "json").await
}

async fn stream_project_k3s_backup(
    headers: &HeaderMap,
    state: &AppState,
    id: &str,
    backup: &str,
    extension: &str,
) -> ApiResult<Response> {
    use tokio::io::AsyncReadExt;
    require_auth(headers, state, false).await?;
    project_k3s_identity(state, id).await?;
    project_k3s_backups::get(id, backup)
        .await
        .ok_or_else(|| ApiError::not_found("Backup not found"))?;
    let mut file = tokio::fs::File::open(project_k3s_backups::path(id, backup, extension))
        .await
        .map_err(anyhow::Error::from)?;
    let length = file.metadata().await.map_err(anyhow::Error::from)?.len();
    let stream = async_stream::stream! {
        let mut buffer = vec![0; 64 * 1024];
        loop {
            match file.read(&mut buffer).await {
                Ok(0) => break,
                Ok(size) => yield Ok(Bytes::copy_from_slice(&buffer[..size])),
                Err(error) => { yield Err(error); break; }
            }
        }
    };
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{backup}.{extension}\""),
        )
        .header(header::CONTENT_LENGTH, length)
        .header(header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from_stream(stream))
        .map_err(anyhow::Error::from)?)
}

#[derive(Debug, PartialEq, Eq)]
struct ClusterDisconnectSummary {
    ownership_class: String,
    applications_removed: i64,
    secrets_removed: u64,
}

async fn disconnect_cluster_records(
    pool: &sqlx::SqlitePool,
    id: &str,
) -> ApiResult<ClusterDisconnectSummary> {
    remove_cluster_records(pool, id)
        .await?
        .ok_or_else(|| ApiError::not_found("Cluster not found"))
}

async fn remove_cluster_records(
    pool: &sqlx::SqlitePool,
    id: &str,
) -> ApiResult<Option<ClusterDisconnectSummary>> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let Some(row) = sqlx::query("SELECT c.ownership_class,c.kubeconfig_secret_id,m.helper_instance_id FROM clusters c LEFT JOIN managed_cluster_installations m ON m.cluster_id=c.id WHERE c.id=?")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
    else {
        return Ok(None);
    };
    if row.get::<String, _>("ownership_class") == "managed"
        || row.get::<Option<String>, _>("helper_instance_id").is_some()
    {
        return Err(ApiError::conflict(
            "Managed clusters require a verified backup and the reviewed uninstall lifecycle",
        ));
    }
    let assigned_environments: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM environments WHERE cluster_id=?")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if assigned_environments > 0 {
        return Err(ApiError::conflict(
            "Reassign every environment using this cluster before removing it",
        ));
    }
    let busy: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM kubernetes_applications a LEFT JOIN jobs j ON j.id=a.job_id WHERE a.cluster_id=? AND (a.status IN ('queued','applying') OR j.status IN ('queued','running','retrying'))",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if busy > 0 {
        return Err(ApiError::conflict(
            "Wait for active application operations to finish before removing this cluster",
        ));
    }
    if crate::bundled_runtimes::cluster_project(id).is_some() {
        let active_reviews: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM kubernetes_branch_reviews r JOIN jobs j ON j.id=r.job_id WHERE r.cluster_id=? AND j.status IN ('queued','running','retrying'))",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if active_reviews {
            return Err(ApiError::conflict(
                "Wait for active branch reviews to finish before deleting this cluster",
            ));
        }
        sqlx::query("DELETE FROM kubernetes_branch_reviews WHERE cluster_id=?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    let applications_removed: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM kubernetes_applications WHERE cluster_id=?")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    let secret_id: Option<String> = row.get("kubeconfig_secret_id");
    sqlx::query("DELETE FROM clusters WHERE id=?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let secrets_removed = if let Some(secret_id) = secret_id {
        sqlx::query("DELETE FROM secrets WHERE id=? AND scope_type='cluster' AND scope_id=?")
            .bind(secret_id)
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected()
    } else {
        0
    };
    let summary = ClusterDisconnectSummary {
        ownership_class: row.get("ownership_class"),
        applications_removed,
        secrets_removed,
    };
    tx.commit().await?;
    Ok(Some(summary))
}

async fn disconnect_cluster(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    if crate::bundled_runtimes::cluster_project(&id).is_some() {
        return Err(ApiError::conflict(
            "Manage this dedicated k3s cluster on its project page",
        ));
    }
    if state.config.local_k3s && crate::local_k3s::is_local_id(&id) {
        return Err(ApiError::conflict(
            "Manage this cluster from Local k3s controls",
        ));
    }
    let summary = disconnect_cluster_records(&state.db, &id).await?;
    let detail = json!({
        "ownership_class":summary.ownership_class,
        "applications_removed":summary.applications_removed,
        "secrets_removed":summary.secrets_removed,
        "cluster_destroyed":false,
        "external_resources_changed":false
    });
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "cluster.disconnect",
        "cluster",
        Some(&id),
        "success",
        detail.clone(),
    )
    .await?;
    Ok(axum::Json(json!({
        "disconnected":true,
        "cluster_destroyed":false,
        "external_resources_changed":false,
        "removed_bookkeeping":{
            "applications":summary.applications_removed,
            "secrets":summary.secrets_removed
        }
    })))
}

async fn test_cluster(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_demo_mutation(&headers, &state).await?;
    if state.config.demo_mode && id == "demo-cluster-edge" {
        let now = Utc::now().to_rfc3339();
        sqlx::query("UPDATE clusters SET status='connected',last_checked_at=?,last_error=NULL,updated_at=? WHERE id=?")
            .bind(&now).bind(&now).bind(&id).execute(&state.db).await?;
        return Ok(axum::Json(
            json!({"reachable":true,"version":"v1.32.3+k3s1","nodes":3,"detail":"Simulated k3s control plane is healthy"}),
        ));
    }
    let cluster =
        sqlx::query("SELECT distribution,connection_capabilities_json,kubeconfig_secret_id FROM clusters WHERE id=?")
            .bind(&id)
            .fetch_optional(&state.db)
            .await?;
    let cluster = cluster.ok_or_else(|| ApiError::not_found("Cluster not found"))?;
    let configured_distribution = cluster.get::<String, _>("distribution");
    let output = kubernetes::run_kubectl(
        &state,
        &id,
        &[
            "version".into(),
            "--output=json".into(),
            "--request-timeout=10s".into(),
        ],
        Duration::from_secs(15),
    )
    .await;
    let now = Utc::now().to_rfc3339();
    let (reachable, version, detail) = match output {
        Ok(output) if output.success => {
            let value: Value = serde_json::from_str(&output.stdout).unwrap_or(json!({}));
            let version = value
                .pointer("/serverVersion/gitVersion")
                .and_then(Value::as_str)
                .map(str::to_owned);
            (
                true,
                version,
                "Kubernetes API responded to kubectl".to_owned(),
            )
        }
        Ok(output) => (false, None, output.stderr.trim().to_owned()),
        Err(error) => (false, None, format!("kubectl could not run: {error}")),
    };
    let node_output = if reachable {
        kubernetes::run_kubectl(
            &state,
            &id,
            &[
                "get".into(),
                "nodes".into(),
                "--output=json".into(),
                "--request-timeout=10s".into(),
            ],
            Duration::from_secs(15),
        )
        .await
        .ok()
        .filter(|output| output.success)
    } else {
        None
    };
    let node_document = node_output
        .as_ref()
        .and_then(|output| serde_json::from_str::<Value>(&output.stdout).ok());
    let node_count = node_document
        .as_ref()
        .and_then(|document| document.get("items"))
        .and_then(Value::as_array)
        .map(|items| items.len() as i64);
    let detection = detect_kubernetes_distribution(
        version.as_deref(),
        node_document.as_ref(),
        &configured_distribution,
    );
    let mut capabilities =
        serde_json::from_str::<Value>(&cluster.get::<String, _>("connection_capabilities_json"))
            .unwrap_or_else(|_| json!({}));
    if let Some(capabilities) = capabilities.as_object_mut() {
        capabilities.insert("version_api".into(), json!(reachable));
        capabilities.insert("node_inventory".into(), json!(node_document.is_some()));
        capabilities.insert("distribution_detection".into(), detection.clone());
    }
    let updated = sqlx::query("UPDATE clusters SET status=?,distribution=CASE WHEN ? THEN ? ELSE distribution END,connection_capabilities_json=?,kubernetes_version=COALESCE(?,kubernetes_version),node_count=COALESCE(?,node_count),last_checked_at=?,last_error=?,updated_at=? WHERE id=? AND kubeconfig_secret_id IS ?")
        .bind(if reachable{"connected"}else{"error"})
        .bind(reachable)
        .bind(detection["distribution"].as_str().unwrap_or(configured_distribution.as_str()))
        .bind(capabilities.to_string())
        .bind(&version)
        .bind(node_count)
        .bind(&now)
        .bind((!reachable).then_some(detail.as_str()))
        .bind(&now)
        .bind(&id)
        .bind(cluster.get::<Option<String>, _>("kubeconfig_secret_id"))
        .execute(&state.db).await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::conflict(
            "The cluster connection changed during the test",
        ));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "cluster.probe",
        "cluster",
        Some(&id),
        if reachable { "success" } else { "failed" },
        json!({"detail":detail,"distribution":detection,"nodes":node_count}),
    )
    .await?;
    Ok(axum::Json(
        json!({"reachable":reachable,"version":version,"nodes":node_count,"distribution":detection["distribution"],"distribution_source":detection["source"],"detail":detail}),
    ))
}

fn detect_kubernetes_distribution(
    version: Option<&str>,
    nodes: Option<&Value>,
    configured: &str,
) -> Value {
    let version = version.unwrap_or_default().to_ascii_lowercase();
    let node_items = nodes
        .and_then(|document| document.get("items"))
        .and_then(Value::as_array);
    let node_metadata = node_items
        .into_iter()
        .flatten()
        .flat_map(|node| {
            let labels = node
                .pointer("/metadata/labels")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .flat_map(|(key, value)| [key.as_str(), value.as_str().unwrap_or_default()]);
            let info = [
                node.pointer("/status/nodeInfo/osImage")
                    .and_then(Value::as_str),
                node.pointer("/status/nodeInfo/kubeletVersion")
                    .and_then(Value::as_str),
                node.pointer("/status/nodeInfo/containerRuntimeVersion")
                    .and_then(Value::as_str),
            ]
            .into_iter()
            .flatten();
            labels.chain(info)
        })
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    let combined = format!("{version} {node_metadata}");
    let detected = [
        ("k3s", ["k3s", "k3s.io"]),
        ("rke2", ["rke2", "rke2.io"]),
        ("k0s", ["k0s", "k0sproject.io"]),
        ("microk8s", ["microk8s", "microk8s.io"]),
        ("talos", ["talos", "talos.dev"]),
        ("eks", ["eks", "eks.amazonaws.com"]),
        ("aks", ["aks", "kubernetes.azure.com"]),
        ("gke", ["gke", "cloud.google.com/gke"]),
    ]
    .into_iter()
    .find(|(_, signals)| signals.iter().any(|signal| combined.contains(signal)));
    if let Some((distribution, signals)) = detected {
        let signal = signals
            .iter()
            .find(|signal| combined.contains(*signal))
            .copied()
            .unwrap_or(distribution);
        return json!({
            "distribution":distribution,
            "source":if version.contains(signal){"server_version"}else{"node_metadata"},
            "confidence":"strong",
            "signal":signal
        });
    }
    if configured != "generic" {
        return json!({
            "distribution":configured,
            "source":"operator_selected",
            "confidence":"unverified",
            "signal":null
        });
    }
    json!({
        "distribution":"generic",
        "source":"not_detected",
        "confidence":"unknown",
        "signal":null
    })
}

#[derive(Deserialize)]
struct ClusterOverviewQuery {
    namespace: Option<String>,
}

async fn cluster_overview(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ClusterOverviewQuery>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let namespace = query.namespace.as_deref().unwrap_or("all");
    if namespace != "all" && !validate_slug(namespace) {
        return Err(ApiError::bad_request("Namespace is not valid"));
    }
    let exists: Option<i64> = sqlx::query_scalar("SELECT 1 FROM clusters WHERE id=?")
        .bind(&id)
        .fetch_optional(&state.db)
        .await?;
    if exists.is_none() {
        return Err(ApiError::not_found("Cluster not found"));
    }
    Ok(axum::Json(
        load_cluster_overview(&state, &id, namespace).await?,
    ))
}

async fn load_cluster_overview(state: &AppState, id: &str, namespace: &str) -> ApiResult<Value> {
    if state.config.demo_mode && id == "demo-cluster-edge" {
        return Ok(demo_cluster_overview(namespace));
    }
    if state.config.public_demo {
        return Err(ApiError::conflict(
            "Sample data is unavailable for this cluster",
        ));
    }
    let _observation_permit = KUBERNETES_OBSERVATION_LIMIT
        .acquire()
        .await
        .expect("the Kubernetes observation semaphore is never closed");
    let ownership: String = sqlx::query_scalar("SELECT ownership_class FROM clusters WHERE id=?")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    let (document, unavailable) = if ownership == "managed" {
        load_managed_cluster_resources(state, id, namespace).await?
    } else {
        let resources = format!("nodes,{CLUSTER_WORKLOAD_RESOURCES}");
        let scope = if namespace == "all" {
            ClusterResourceScope::AllNamespaces
        } else {
            ClusterResourceScope::Namespace(namespace)
        };
        let items = read_cluster_resources(state, id, &resources, scope).await?;
        (json!({ "items": items }), Vec::new())
    };
    let metrics = run_cluster_kubectl(
        state,
        id,
        &[
            "top".to_owned(),
            "nodes".to_owned(),
            "--no-headers".to_owned(),
            "--request-timeout=8s".to_owned(),
        ],
    )
    .await
    .ok()
    .filter(|output| output.success);
    let mut overview = build_cluster_overview(
        &document,
        metrics.as_ref().map(|output| output.stdout.as_str()),
        namespace,
    );
    if ownership == "managed" {
        overview["observation_scope"] = json!({
            "mode": "granted_namespaces",
            "unavailable_namespaces": unavailable,
        });
    }
    Ok(overview)
}

const CLUSTER_WORKLOAD_RESOURCES: &str = "pods,deployments,statefulsets,daemonsets,replicasets,services,ingresses,jobs,configmaps,persistentvolumeclaims,horizontalpodautoscalers.autoscaling";

enum ClusterResourceScope<'a> {
    Cluster,
    AllNamespaces,
    Namespace(&'a str),
}

async fn read_cluster_resources(
    state: &AppState,
    id: &str,
    resources: &str,
    scope: ClusterResourceScope<'_>,
) -> ApiResult<Vec<Value>> {
    let mut args = vec!["get".to_owned(), resources.to_owned()];
    match scope {
        ClusterResourceScope::AllNamespaces => args.push("--all-namespaces".to_owned()),
        ClusterResourceScope::Namespace(namespace) => {
            args.extend(["--namespace".to_owned(), namespace.to_owned()])
        }
        ClusterResourceScope::Cluster => {}
    }
    args.extend([
        "--output=json".to_owned(),
        "--request-timeout=10s".to_owned(),
    ]);
    let output = run_cluster_kubectl(state, id, &args).await?;
    if !output.success {
        return Err(ApiError {
            status: StatusCode::BAD_GATEWAY,
            code: "cluster_unavailable",
            message: output.stderr.trim().to_owned(),
        });
    }
    #[derive(Deserialize)]
    struct ResourceList {
        items: Vec<Value>,
    }
    let document: ResourceList = serde_json::from_str(&output.stdout).map_err(|error| {
        ApiError::bad_request(format!("kubectl returned invalid JSON: {error}"))
    })?;
    Ok(document.items)
}

async fn load_managed_cluster_resources(
    state: &AppState,
    id: &str,
    namespace: &str,
) -> ApiResult<(Value, Vec<String>)> {
    let granted: Vec<String> = sqlx::query_scalar(
        "SELECT namespace FROM managed_cluster_namespace_grants WHERE cluster_id=? AND status='applied' ORDER BY namespace",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    let mut namespaces = vec!["deplj-system".to_owned()];
    namespaces.extend(granted);
    let all = namespace == "all";
    if !all {
        namespaces.retain(|granted| granted == namespace);
        if namespaces.is_empty() {
            return Err(ApiError::conflict(
                "Grant this namespace before observing it on a managed cluster",
            ));
        }
    }

    let node_read = read_cluster_resources(state, id, "nodes", ClusterResourceScope::Cluster);
    let namespace_reads =
        futures_util::stream::iter(namespaces.into_iter().map(|scope| async move {
            let result = read_cluster_resources(
                state,
                id,
                CLUSTER_WORKLOAD_RESOURCES,
                ClusterResourceScope::Namespace(&scope),
            )
            .await;
            (scope, result)
        }));
    let mut namespace_reads = futures_util::StreamExt::buffer_unordered(namespace_reads, 4);
    let mut unavailable = Vec::new();
    let mut scoped_items = Vec::new();
    let (nodes, scoped) = tokio::join!(node_read, async {
        while let Some((scope, result)) = namespace_reads.next().await {
            match result {
                Ok(mut items) => {
                    scoped_items
                        .push(json!({ "kind": "Namespace", "metadata": { "name": scope } }));
                    scoped_items.append(&mut items);
                }
                Err(_) if all => unavailable.push(scope),
                Err(error) => return Err(error),
            }
        }
        Ok::<(), ApiError>(())
    });
    scoped?;
    let mut items = nodes?;
    items.append(&mut scoped_items);
    unavailable.sort();
    Ok((json!({ "items": items }), unavailable))
}

async fn run_cluster_kubectl(
    state: &AppState,
    id: &str,
    command_args: &[String],
) -> ApiResult<adapters::CommandOutput> {
    crate::kubernetes::run_kubectl(state, id, command_args, Duration::from_secs(20))
        .await
        .map_err(Into::into)
}

fn build_cluster_overview(document: &Value, metrics: Option<&str>, namespace: &str) -> Value {
    let items = document
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut nodes = 0_u64;
    let mut ready_nodes = 0_u64;
    let mut pods = 0_u64;
    let mut ready_pods = 0_u64;
    let mut warning_pods = 0_u64;
    let mut deployments = 0_u64;
    let mut ready_deployments = 0_u64;
    let mut statefulsets = 0_u64;
    let mut daemonsets = 0_u64;
    let mut services = 0_u64;
    let mut jobs = 0_u64;
    let mut horizontal_pod_autoscalers = 0_u64;
    let mut workloads = Vec::new();
    let mut autoscalers = Vec::new();
    let mut pod_placements = Vec::new();
    let mut pods_per_node = HashMap::<String, u64>::new();
    let mut issues = Vec::new();
    let mut namespaces: BTreeMap<String, (u64, u64, u64)> = BTreeMap::new();
    let replica_set_owners = items
        .iter()
        .filter(|item| item.get("kind").and_then(Value::as_str) == Some("ReplicaSet"))
        .filter_map(|item| {
            let namespace = item.pointer("/metadata/namespace")?.as_str()?;
            let name = item.pointer("/metadata/name")?.as_str()?;
            let deployment = item
                .pointer("/metadata/ownerReferences")?
                .as_array()?
                .iter()
                .find(|owner| owner.get("kind").and_then(Value::as_str) == Some("Deployment"))?
                .get("name")?
                .as_str()?;
            Some((
                (namespace.to_owned(), name.to_owned()),
                deployment.to_owned(),
            ))
        })
        .collect::<HashMap<_, _>>();

    for item in &items {
        let kind = item
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("Unknown");
        let name = item
            .pointer("/metadata/name")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        if kind == "Namespace" {
            namespaces.entry(name.to_owned()).or_default();
            continue;
        }
        let item_namespace = item
            .pointer("/metadata/namespace")
            .and_then(Value::as_str)
            .unwrap_or("cluster");
        let aggregate = namespaces.entry(item_namespace.to_owned()).or_default();
        match kind {
            "Node" => {
                nodes += 1;
                let ready = condition_is_true(item, "Ready");
                ready_nodes += u64::from(ready);
                if !ready {
                    issues.push(cluster_issue(
                        "critical",
                        "Node is not ready",
                        name,
                        "Kubernetes cannot reliably schedule workloads on this node.",
                        "Inspect node conditions",
                    ));
                }
            }
            "Pod" => {
                pods += 1;
                aggregate.2 += 1;
                let ready = condition_is_true(item, "Ready");
                let node = item
                    .pointer("/spec/nodeName")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                if let Some(node) = &node {
                    *pods_per_node.entry(node.clone()).or_default() += 1;
                }
                let (owner_kind, owner_name) = item
                    .pointer("/metadata/ownerReferences")
                    .and_then(Value::as_array)
                    .and_then(|owners| owners.first())
                    .map(|owner| {
                        let kind = owner.get("kind").and_then(Value::as_str).unwrap_or("Pod");
                        let name = owner
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("unowned");
                        if kind == "ReplicaSet" {
                            (
                                "Deployment".to_owned(),
                                replica_set_owners
                                    .get(&(item_namespace.to_owned(), name.to_owned()))
                                    .cloned()
                                    .unwrap_or_else(|| name.to_owned()),
                            )
                        } else {
                            (kind.to_owned(), name.to_owned())
                        }
                    })
                    .unwrap_or_else(|| ("Pod".to_owned(), "unowned".to_owned()));
                let phase = item
                    .pointer("/status/phase")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown");
                pod_placements.push(json!({
                    "name":name,
                    "namespace":item_namespace,
                    "node":node,
                    "phase":phase,
                    "ready":ready,
                    "status":if ready{"healthy"}else{"warning"},
                    "workload_kind":owner_kind,
                    "workload":owner_name
                }));
                ready_pods += u64::from(ready);
                let reason = pod_problem_reason(item);
                if let Some(reason) = reason {
                    warning_pods += 1;
                    issues.push(cluster_issue(
                        "warning",
                        &format!("Pod needs attention: {reason}"),
                        name,
                        &format!("Namespace {item_namespace}. The running unit is not healthy."),
                        "Open its deployment logs",
                    ));
                }
            }
            "Deployment" | "StatefulSet" | "DaemonSet" => {
                aggregate.0 += 1;
                let desired = desired_replicas(item, kind);
                let ready = ready_replicas(item, kind);
                let healthy = desired > 0 && ready >= desired;
                if kind == "Deployment" {
                    deployments += 1;
                    ready_deployments += u64::from(healthy);
                } else if kind == "StatefulSet" {
                    statefulsets += 1;
                } else {
                    daemonsets += 1;
                }
                workloads.push(json!({"kind":kind,"name":name,"namespace":item_namespace,"ready":ready,"desired":desired,"status":if healthy{"healthy"}else{"warning"}}));
                if !healthy {
                    issues.push(cluster_issue(
                        "warning",
                        &format!("{kind} is below target"),
                        name,
                        &format!("{ready} of {desired} instances are ready in {item_namespace}."),
                        "Inspect workload and pod events",
                    ));
                }
            }
            "Service" => {
                services += 1;
                aggregate.1 += 1;
            }
            "Job" => jobs += 1,
            "HorizontalPodAutoscaler" => {
                horizontal_pod_autoscalers += 1;
                autoscalers.push(hpa_observation(item));
            }
            _ => {}
        }
    }
    workloads.sort_by(|left, right| {
        left.get("status")
            .and_then(Value::as_str)
            .cmp(&right.get("status").and_then(Value::as_str))
            .then_with(|| {
                left.get("name")
                    .and_then(Value::as_str)
                    .cmp(&right.get("name").and_then(Value::as_str))
            })
    });
    workloads.truncate(30);
    pod_placements.sort_by(|left, right| {
        left.get("status")
            .and_then(Value::as_str)
            .cmp(&right.get("status").and_then(Value::as_str))
            .then_with(|| {
                left.get("namespace")
                    .and_then(Value::as_str)
                    .cmp(&right.get("namespace").and_then(Value::as_str))
            })
            .then_with(|| {
                left.get("name")
                    .and_then(Value::as_str)
                    .cmp(&right.get("name").and_then(Value::as_str))
            })
    });
    pod_placements.truncate(100);
    issues.truncate(12);
    let mut node_inventory = items
        .iter()
        .filter(|item| item.get("kind").and_then(Value::as_str) == Some("Node"))
        .map(|item| {
            let name = item
                .pointer("/metadata/name")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let internal_ip = item
                .pointer("/status/addresses")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .find(|address| address.get("type").and_then(Value::as_str) == Some("InternalIP"))
                .and_then(|address| address.get("address"))
                .and_then(Value::as_str);
            json!({
                "name":name,
                "ready":condition_is_true(item,"Ready"),
                "status":if condition_is_true(item,"Ready"){"healthy"}else{"warning"},
                "pods":pods_per_node.get(name).copied().unwrap_or(0),
                "internal_ip":internal_ip,
                "kubelet_version":item.pointer("/status/nodeInfo/kubeletVersion").and_then(Value::as_str),
                "architecture":item.pointer("/status/nodeInfo/architecture").and_then(Value::as_str),
                "operating_system":item.pointer("/status/nodeInfo/operatingSystem").and_then(Value::as_str)
            })
        })
        .collect::<Vec<_>>();
    node_inventory.sort_by(|left, right| {
        left.get("name")
            .and_then(Value::as_str)
            .cmp(&right.get("name").and_then(Value::as_str))
    });
    let namespace_items = namespaces
        .into_iter()
        .filter(|(name, _)| name != "cluster")
        .map(|(name, (workload_count, service_count, pod_count))| {
            json!({"name":name,"workloads":workload_count,"services":service_count,"pods":pod_count})
        })
        .collect::<Vec<_>>();
    let (cpu_percent, memory_percent, metrics_available) = parse_node_metrics(metrics);
    for autoscaler in &mut autoscalers {
        autoscaler["metrics_available"] = json!(metrics_available);
    }
    let topology = build_cluster_topology(&items, namespace);
    json!({
        "namespace":namespace,
        "summary":{
            "nodes":{"total":nodes,"ready":ready_nodes},
            "pods":{"total":pods,"ready":ready_pods,"warning":warning_pods},
            "deployments":{"total":deployments,"ready":ready_deployments},
            "statefulsets":statefulsets,"daemonsets":daemonsets,"services":services,"jobs":jobs,"horizontalpodautoscalers":horizontal_pod_autoscalers
        },
        "capacity":{"metrics_available":metrics_available,"cpu_percent":cpu_percent,"memory_percent":memory_percent,"detail":if metrics_available{"Metrics Server is reporting node use"}else{"Install Metrics Server to see live CPU and memory"}},
        "capabilities":{"fixed_scaling":true,"resource_metrics":metrics_available,"automatic_scaling":metrics_available,"detail":if metrics_available{"Resource metrics API is available; automatic scaling can evaluate utilization targets"}else{"The Kubernetes API is healthy, but the resource metrics API is unavailable"}},
        "autoscalers":autoscalers,
        "nodes":node_inventory,
        "pods":pod_placements,
        "workloads":workloads,
        "issues":issues,
        "namespaces":namespace_items,
        "topology":topology,
        "observed_at":Utc::now().to_rfc3339()
    })
}

fn hpa_observation(item: &Value) -> Value {
    let target_metrics = item
        .pointer("/spec/metrics")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let current_metrics = item
        .pointer("/status/currentMetrics")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let metrics = target_metrics
        .iter()
        .filter_map(|target| {
            if target.get("type").and_then(Value::as_str) != Some("Resource") {
                return None;
            }
            let name = target.pointer("/resource/name")?.as_str()?;
            let target_utilization = target
                .pointer("/resource/target/averageUtilization")
                .and_then(Value::as_u64);
            let current_utilization = current_metrics.iter().find_map(|current| {
                (current.pointer("/resource/name").and_then(Value::as_str) == Some(name))
                    .then(|| {
                        current
                            .pointer("/resource/current/averageUtilization")
                            .and_then(Value::as_u64)
                    })
                    .flatten()
            });
            Some(json!({"name":name,"target_utilization":target_utilization,"current_utilization":current_utilization}))
        })
        .collect::<Vec<_>>();
    let scaling_active = condition_is_true(item, "ScalingActive");
    json!({
        "name":item.pointer("/metadata/name").and_then(Value::as_str).unwrap_or("unknown"),
        "namespace":item.pointer("/metadata/namespace").and_then(Value::as_str).unwrap_or("default"),
        "target":item.pointer("/spec/scaleTargetRef/name").and_then(Value::as_str).unwrap_or("unknown"),
        "min_replicas":item.pointer("/spec/minReplicas").and_then(Value::as_u64).unwrap_or(1),
        "max_replicas":item.pointer("/spec/maxReplicas").and_then(Value::as_u64).unwrap_or(1),
        "current_replicas":item.pointer("/status/currentReplicas").and_then(Value::as_u64).unwrap_or(0),
        "desired_replicas":item.pointer("/status/desiredReplicas").and_then(Value::as_u64).unwrap_or(0),
        "scaling_active":scaling_active,
        "status":if scaling_active{"healthy"}else{"warning"},
        "metrics":metrics,
    })
}

fn build_cluster_topology(items: &[Value], namespace: &str) -> Value {
    let visible = items
        .iter()
        .filter(|item| {
            let item_namespace = item.pointer("/metadata/namespace").and_then(Value::as_str);
            namespace == "all" || item_namespace.is_none() || item_namespace == Some(namespace)
        })
        .collect::<Vec<_>>();
    let replica_set_owners = visible
        .iter()
        .filter(|item| item.get("kind").and_then(Value::as_str) == Some("ReplicaSet"))
        .filter_map(|item| {
            let namespace = item.pointer("/metadata/namespace")?.as_str()?;
            let name = item.pointer("/metadata/name")?.as_str()?;
            let owner = item
                .pointer("/metadata/ownerReferences")?
                .as_array()?
                .iter()
                .find(|owner| owner.get("kind").and_then(Value::as_str) == Some("Deployment"))?;
            Some((
                (namespace.to_owned(), name.to_owned()),
                owner.get("name")?.as_str()?.to_owned(),
            ))
        })
        .collect::<HashMap<_, _>>();
    let workload_labels = visible
        .iter()
        .filter_map(|item| {
            let kind = item.get("kind").and_then(Value::as_str)?;
            if !matches!(kind, "Deployment" | "StatefulSet" | "DaemonSet" | "Job") {
                return None;
            }
            let namespace = item.pointer("/metadata/namespace")?.as_str()?;
            let name = item.pointer("/metadata/name")?.as_str()?;
            Some((
                (namespace.to_owned(), name.to_owned(), kind.to_owned()),
                labels_at(item, "/spec/template/metadata/labels"),
            ))
        })
        .collect::<Vec<_>>();

    let mut nodes = Vec::new();
    let mut node_ids = std::collections::HashSet::new();
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for item in &visible {
        let kind = item
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("Unknown");
        if kind == "ReplicaSet"
            || !matches!(
                kind,
                "Node"
                    | "Pod"
                    | "Deployment"
                    | "StatefulSet"
                    | "DaemonSet"
                    | "Service"
                    | "Ingress"
                    | "Job"
                    | "ConfigMap"
                    | "PersistentVolumeClaim"
            )
        {
            continue;
        }
        let name = item
            .pointer("/metadata/name")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let item_namespace = item
            .pointer("/metadata/namespace")
            .and_then(Value::as_str)
            .unwrap_or("cluster");
        let id = topology_id(item_namespace, kind, name);
        let (status, detail) = topology_node_state(item, kind);
        *counts.entry(kind.to_owned()).or_default() += 1;
        node_ids.insert(id.clone());
        nodes.push(json!({"id":id,"kind":kind,"name":name,"namespace":item_namespace,"status":status,"detail":detail,"lane":topology_lane(kind)}));
    }

    let mut edges = Vec::new();
    let mut edge_ids = std::collections::HashSet::new();
    let mut add_edge = |source: String, target: String, relationship: &str| {
        if source == target || !node_ids.contains(&source) || !node_ids.contains(&target) {
            return;
        }
        let key = format!("{source}>{target}>{relationship}");
        if edge_ids.insert(key.clone()) {
            edges.push(
                json!({"id":key,"source":source,"target":target,"relationship":relationship}),
            );
        }
    };
    for item in &visible {
        let kind = item
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("Unknown");
        let name = item
            .pointer("/metadata/name")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let item_namespace = item
            .pointer("/metadata/namespace")
            .and_then(Value::as_str)
            .unwrap_or("cluster");
        match kind {
            "Pod" => {
                if let Some(owners) = item
                    .pointer("/metadata/ownerReferences")
                    .and_then(Value::as_array)
                {
                    for owner in owners {
                        let owner_kind = owner.get("kind").and_then(Value::as_str).unwrap_or("");
                        let owner_name = owner.get("name").and_then(Value::as_str).unwrap_or("");
                        let (owner_kind, owner_name) = if owner_kind == "ReplicaSet" {
                            (
                                "Deployment",
                                replica_set_owners
                                    .get(&(item_namespace.to_owned(), owner_name.to_owned()))
                                    .map(String::as_str)
                                    .unwrap_or(owner_name),
                            )
                        } else {
                            (owner_kind, owner_name)
                        };
                        add_edge(
                            topology_id(item_namespace, owner_kind, owner_name),
                            topology_id(item_namespace, "Pod", name),
                            "owns",
                        );
                    }
                }
                for volume in item
                    .pointer("/spec/volumes")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if let Some(config_name) =
                        volume.pointer("/configMap/name").and_then(Value::as_str)
                    {
                        add_edge(
                            topology_id(item_namespace, "ConfigMap", config_name),
                            topology_id(item_namespace, "Pod", name),
                            "configures",
                        );
                    }
                    if let Some(claim_name) = volume
                        .pointer("/persistentVolumeClaim/claimName")
                        .and_then(Value::as_str)
                    {
                        add_edge(
                            topology_id(item_namespace, "PersistentVolumeClaim", claim_name),
                            topology_id(item_namespace, "Pod", name),
                            "mounts",
                        );
                    }
                }
            }
            "Service" => {
                let selector = labels_at(item, "/spec/selector");
                if !selector.is_empty() {
                    for ((workload_namespace, workload_name, workload_kind), labels) in
                        &workload_labels
                    {
                        if workload_namespace == item_namespace && labels_match(&selector, labels) {
                            add_edge(
                                topology_id(item_namespace, "Service", name),
                                topology_id(item_namespace, workload_kind, workload_name),
                                "routes",
                            );
                        }
                    }
                }
            }
            "Ingress" => {
                for rule in item
                    .pointer("/spec/rules")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    for path in rule
                        .pointer("/http/paths")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        if let Some(service) = path
                            .pointer("/backend/service/name")
                            .and_then(Value::as_str)
                        {
                            add_edge(
                                topology_id(item_namespace, "Ingress", name),
                                topology_id(item_namespace, "Service", service),
                                "routes",
                            );
                        }
                    }
                }
                if let Some(service) = item
                    .pointer("/spec/defaultBackend/service/name")
                    .and_then(Value::as_str)
                {
                    add_edge(
                        topology_id(item_namespace, "Ingress", name),
                        topology_id(item_namespace, "Service", service),
                        "routes",
                    );
                }
            }
            _ => {}
        }
    }
    nodes.truncate(180);
    let retained_ids = nodes
        .iter()
        .filter_map(|node| node["id"].as_str())
        .collect::<std::collections::HashSet<_>>();
    edges.retain(|edge| {
        retained_ids.contains(edge["source"].as_str().unwrap_or_default())
            && retained_ids.contains(edge["target"].as_str().unwrap_or_default())
    });
    edges.truncate(320);
    json!({"nodes":nodes,"edges":edges,"counts":counts,"truncated":visible.len() > 180})
}

fn labels_at(item: &Value, pointer: &str) -> HashMap<String, String> {
    item.pointer(pointer)
        .and_then(Value::as_object)
        .map(|labels| {
            labels
                .iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|value| (key.clone(), value.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn labels_match(selector: &HashMap<String, String>, labels: &HashMap<String, String>) -> bool {
    selector
        .iter()
        .all(|(key, value)| labels.get(key) == Some(value))
}

fn topology_id(namespace: &str, kind: &str, name: &str) -> String {
    format!("{namespace}/{kind}/{name}")
}

fn topology_lane(kind: &str) -> &str {
    match kind {
        "Ingress" => "entry",
        "Service" => "network",
        "Deployment" | "StatefulSet" | "DaemonSet" | "Job" => "workload",
        "Pod" => "runtime",
        "ConfigMap" | "PersistentVolumeClaim" => "data",
        _ => "infrastructure",
    }
}

fn topology_node_state(item: &Value, kind: &str) -> (&'static str, String) {
    match kind {
        "Node" => (
            if condition_is_true(item, "Ready") {
                "healthy"
            } else {
                "critical"
            },
            if condition_is_true(item, "Ready") {
                "Ready for workloads"
            } else {
                "Node is not ready"
            }
            .to_owned(),
        ),
        "Pod" => {
            let phase = item
                .pointer("/status/phase")
                .and_then(Value::as_str)
                .unwrap_or("Unknown");
            let healthy = condition_is_true(item, "Ready") || phase == "Succeeded";
            (
                if healthy { "healthy" } else { "warning" },
                pod_problem_reason(item).unwrap_or_else(|| phase.to_owned()),
            )
        }
        "Deployment" | "StatefulSet" | "DaemonSet" => {
            let desired = desired_replicas(item, kind);
            let ready = ready_replicas(item, kind);
            (
                if desired > 0 && ready >= desired {
                    "healthy"
                } else {
                    "warning"
                },
                format!("{ready}/{desired} ready"),
            )
        }
        "Job" => {
            let complete = item
                .pointer("/status/succeeded")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let failed = item
                .pointer("/status/failed")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            (
                if failed > 0 { "warning" } else { "healthy" },
                if complete > 0 {
                    "Completed".to_owned()
                } else {
                    "Running or queued".to_owned()
                },
            )
        }
        "PersistentVolumeClaim" => {
            let phase = item
                .pointer("/status/phase")
                .and_then(Value::as_str)
                .unwrap_or("Unknown");
            (
                if phase == "Bound" {
                    "healthy"
                } else {
                    "warning"
                },
                phase.to_owned(),
            )
        }
        "Ingress" => (
            "healthy",
            item.pointer("/spec/rules/0/host")
                .and_then(Value::as_str)
                .unwrap_or("Cluster ingress")
                .to_owned(),
        ),
        "Service" => (
            "healthy",
            item.pointer("/spec/type")
                .and_then(Value::as_str)
                .unwrap_or("ClusterIP")
                .to_owned(),
        ),
        "ConfigMap" => (
            "healthy",
            format!(
                "{} keys",
                item.get("data")
                    .and_then(Value::as_object)
                    .map_or(0, serde_json::Map::len)
            ),
        ),
        _ => ("healthy", "Observed".to_owned()),
    }
}

fn condition_is_true(item: &Value, condition_type: &str) -> bool {
    item.pointer("/status/conditions")
        .and_then(Value::as_array)
        .is_some_and(|conditions| {
            conditions.iter().any(|condition| {
                condition.get("type").and_then(Value::as_str) == Some(condition_type)
                    && condition.get("status").and_then(Value::as_str) == Some("True")
            })
        })
}

fn pod_problem_reason(item: &Value) -> Option<String> {
    let phase = item
        .pointer("/status/phase")
        .and_then(Value::as_str)
        .unwrap_or("Unknown");
    if matches!(phase, "Failed" | "Pending" | "Unknown") {
        return Some(phase.to_owned());
    }
    item.pointer("/status/containerStatuses")
        .and_then(Value::as_array)
        .and_then(|statuses| {
            statuses.iter().find_map(|status| {
                status
                    .pointer("/state/waiting/reason")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| {
                        status
                            .pointer("/state/terminated/reason")
                            .and_then(Value::as_str)
                            .filter(|reason| *reason != "Completed")
                            .map(str::to_owned)
                    })
            })
        })
}

fn desired_replicas(item: &Value, kind: &str) -> u64 {
    if kind == "DaemonSet" {
        item.pointer("/status/desiredNumberScheduled")
    } else {
        item.pointer("/spec/replicas")
    }
    .and_then(Value::as_u64)
    .unwrap_or(0)
}

fn ready_replicas(item: &Value, kind: &str) -> u64 {
    if kind == "DaemonSet" {
        item.pointer("/status/numberReady")
    } else {
        item.pointer("/status/readyReplicas")
    }
    .and_then(Value::as_u64)
    .unwrap_or(0)
}

fn cluster_issue(severity: &str, title: &str, resource: &str, detail: &str, action: &str) -> Value {
    json!({"severity":severity,"title":title,"resource":resource,"detail":detail,"action":action})
}

fn cluster_observation_issues(
    cluster_id: &str,
    cluster_name: &str,
    overview: &Value,
) -> Vec<Value> {
    let observed_at = overview
        .get("observed_at")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let nodes = overview
        .pointer("/topology/nodes")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let unhealthy_workloads = nodes
        .iter()
        .filter(|node| {
            matches!(
                node.get("kind").and_then(Value::as_str),
                Some("Deployment" | "StatefulSet" | "DaemonSet" | "Job")
            ) && node.get("status").and_then(Value::as_str) != Some("healthy")
        })
        .filter_map(|node| node.get("id").and_then(Value::as_str))
        .collect::<HashSet<_>>();
    let covered_pods = overview
        .pointer("/topology/edges")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|edge| {
            let source = edge.get("source").and_then(Value::as_str)?;
            let target = edge.get("target").and_then(Value::as_str)?;
            unhealthy_workloads.contains(source).then_some(target)
        })
        .collect::<HashSet<_>>();
    nodes
        .iter()
        .filter(|node| node.get("status").and_then(Value::as_str) != Some("healthy"))
        .filter(|node| {
            node.get("kind").and_then(Value::as_str) != Some("Pod")
                || !node
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| covered_pods.contains(id))
        })
        .take(25)
        .map(|node| {
            let id = node.get("id").and_then(Value::as_str).unwrap_or("resource");
            let kind = node
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("Resource");
            let name = node
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let namespace = node
                .get("namespace")
                .and_then(Value::as_str)
                .unwrap_or("cluster");
            let status = node
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("warning");
            let detail = node
                .get("detail")
                .and_then(Value::as_str)
                .unwrap_or("Kubernetes reported a resource that needs attention.");
            let query = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("cluster", cluster_id)
                .append_pair("namespace", namespace)
                .append_pair("focus", id)
                .finish();
            json!({
                "id":format!("cluster-resource:{cluster_id}:{id}"),
                "severity":if status == "critical" {"critical"} else {"warning"},
                "kind":"cluster",
                "title":format!("{kind} {name} needs attention"),
                "summary":detail,
                "context":format!("{cluster_name} · {namespace}"),
                "suggestion":cluster_resource_suggestion(kind),
                "status":status,
                "occurred_at":observed_at,
                "href":format!("/topology?{query}"),
            })
        })
        .collect()
}

fn cluster_resource_suggestion(kind: &str) -> &'static str {
    match kind {
        "Node" => "Inspect node conditions and capacity before scheduling another workload.",
        "Pod" => {
            "Open the owning workload, inspect its container output and events, then verify its readiness signal."
        }
        "Deployment" | "StatefulSet" | "DaemonSet" => {
            "Inspect the workload's unavailable pods, rollout state, events, and recent container output."
        }
        "Job" => "Inspect the job's pod output and events before retrying it.",
        _ => {
            "Open the resource path in Topology and inspect its observed state and direct relationships."
        }
    }
}

fn parse_node_metrics(metrics: Option<&str>) -> (Option<f64>, Option<f64>, bool) {
    let rows = metrics
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let columns = line.split_whitespace().collect::<Vec<_>>();
            if columns.len() < 5 {
                return None;
            }
            let cpu = columns[2].trim_end_matches('%').parse::<f64>().ok()?;
            let memory = columns[4].trim_end_matches('%').parse::<f64>().ok()?;
            Some((cpu, memory))
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        return (None, None, false);
    }
    let count = rows.len() as f64;
    (
        Some(rows.iter().map(|row| row.0).sum::<f64>() / count),
        Some(rows.iter().map(|row| row.1).sum::<f64>() / count),
        true,
    )
}

fn demo_cluster_overview(namespace: &str) -> Value {
    let namespaces = [
        json!({"name":"studio-prod","workloads":4,"services":3,"pods":9}),
        json!({"name":"orbit-prod","workloads":3,"services":2,"pods":7}),
        json!({"name":"deplj-system","workloads":2,"services":2,"pods":4}),
    ];
    let workloads = [
        json!({"kind":"Deployment","name":"studio-web","namespace":"studio-prod","ready":3,"desired":3,"status":"healthy"}),
        json!({"kind":"Deployment","name":"studio-api","namespace":"studio-prod","ready":4,"desired":4,"status":"healthy"}),
        json!({"kind":"StatefulSet","name":"studio-postgres","namespace":"studio-prod","ready":1,"desired":1,"status":"healthy"}),
        json!({"kind":"Deployment","name":"studio-worker","namespace":"studio-prod","ready":1,"desired":2,"status":"warning"}),
        json!({"kind":"Deployment","name":"orbit-api","namespace":"orbit-prod","ready":0,"desired":1,"status":"warning"}),
        json!({"kind":"StatefulSet","name":"orbit-redis","namespace":"orbit-prod","ready":1,"desired":1,"status":"healthy"}),
    ];
    let pod_placements = [
        json!({"name":"studio-api-68bc-1","namespace":"studio-prod","node":"edge-1","phase":"Running","ready":true,"status":"healthy","workload_kind":"Deployment","workload":"studio-api"}),
        json!({"name":"studio-postgres-0","namespace":"studio-prod","node":"edge-2","phase":"Running","ready":true,"status":"healthy","workload_kind":"StatefulSet","workload":"studio-postgres"}),
        json!({"name":"studio-web-74d9-1","namespace":"studio-prod","node":"edge-1","phase":"Running","ready":true,"status":"healthy","workload_kind":"Deployment","workload":"studio-web"}),
        json!({"name":"studio-web-74d9-2","namespace":"studio-prod","node":"edge-2","phase":"Running","ready":true,"status":"healthy","workload_kind":"Deployment","workload":"studio-web"}),
        json!({"name":"studio-web-74d9-3","namespace":"studio-prod","node":"edge-3","phase":"Running","ready":true,"status":"healthy","workload_kind":"Deployment","workload":"studio-web"}),
        json!({"name":"studio-worker-5cc8-1","namespace":"studio-prod","node":"edge-2","phase":"Running","ready":true,"status":"healthy","workload_kind":"Deployment","workload":"studio-worker"}),
        json!({"name":"studio-worker-5cc8-2","namespace":"studio-prod","node":"edge-3","phase":"Running","ready":false,"status":"warning","workload_kind":"Deployment","workload":"studio-worker"}),
        json!({"name":"orbit-api-779b-1","namespace":"orbit-prod","node":"edge-1","phase":"Running","ready":false,"status":"warning","workload_kind":"Deployment","workload":"orbit-api"}),
    ];
    let filter_namespace = |value: &&Value| {
        namespace == "all"
            || value.get("namespace").and_then(Value::as_str) == Some(namespace)
            || value.get("name").and_then(Value::as_str) == Some(namespace)
    };
    let topology = demo_cluster_topology(namespace);
    json!({
        "namespace":namespace,
        "summary":{
            "nodes":{"total":3,"ready":3},
            "pods":{"total":20,"ready":19,"warning":1},
            "deployments":{"total":7,"ready":6},
            "statefulsets":2,"daemonsets":2,"services":7,"jobs":4,"horizontalpodautoscalers":1
        },
        "capacity":{"metrics_available":true,"cpu_percent":42.0,"memory_percent":61.0,"detail":"Metrics Server is reporting node use"},
        "capabilities":{"fixed_scaling":true,"resource_metrics":true,"automatic_scaling":true,"detail":"Resource metrics API is available; automatic scaling can evaluate utilization targets"},
        "autoscalers":[{"name":"studio-web","namespace":"studio-prod","target":"studio-web","min_replicas":2,"max_replicas":8,"current_replicas":3,"desired_replicas":3,"scaling_active":true,"status":"healthy","metrics_available":true,"metrics":[{"name":"cpu","current_utilization":64,"target_utilization":70},{"name":"memory","current_utilization":68,"target_utilization":75}]}],
        "nodes":[
            {"name":"edge-1","ready":true,"status":"healthy","pods":7,"internal_ip":"192.168.1.30","kubelet_version":"v1.32.3+k3s1","architecture":"amd64","operating_system":"linux"},
            {"name":"edge-2","ready":true,"status":"healthy","pods":7,"internal_ip":"192.168.1.31","kubelet_version":"v1.32.3+k3s1","architecture":"amd64","operating_system":"linux"},
            {"name":"edge-3","ready":true,"status":"healthy","pods":6,"internal_ip":"192.168.1.32","kubelet_version":"v1.32.3+k3s1","architecture":"amd64","operating_system":"linux"}
        ],
        "pods":pod_placements.iter().filter(filter_namespace).cloned().collect::<Vec<_>>(),
        "workloads":workloads.iter().filter(filter_namespace).cloned().collect::<Vec<_>>(),
        "issues":[
            {"severity":"warning","title":"Worker is below target","resource":"studio-worker","detail":"1 of 2 instances are ready in studio-prod. The API remains available.","action":"Inspect workload and pod logs"},
            {"severity":"info","title":"Image update is available","resource":"orbit-api","detail":"A newer immutable image is staged but has not been promoted.","action":"Review the release candidate"}
        ],
        "namespaces":namespaces.iter().filter(filter_namespace).cloned().collect::<Vec<_>>(),
        "topology":topology,
        "observed_at":Utc::now().to_rfc3339()
    })
}

fn demo_cluster_topology(namespace: &str) -> Value {
    let mut nodes = vec![
        json!({"id":"studio-prod/Ingress/studio","kind":"Ingress","name":"studio.example.test","namespace":"studio-prod","status":"healthy","detail":"TLS · 2 paths","lane":"entry"}),
        json!({"id":"studio-prod/Service/studio-web","kind":"Service","name":"studio-web","namespace":"studio-prod","status":"healthy","detail":"ClusterIP :80","lane":"network"}),
        json!({"id":"studio-prod/Service/studio-api","kind":"Service","name":"studio-api","namespace":"studio-prod","status":"healthy","detail":"ClusterIP :8080","lane":"network"}),
        json!({"id":"studio-prod/Deployment/studio-web","kind":"Deployment","name":"studio-web","namespace":"studio-prod","status":"healthy","detail":"3/3 ready","lane":"workload"}),
        json!({"id":"studio-prod/Deployment/studio-api","kind":"Deployment","name":"studio-api","namespace":"studio-prod","status":"healthy","detail":"4/4 ready","lane":"workload"}),
        json!({"id":"studio-prod/Deployment/studio-worker","kind":"Deployment","name":"studio-worker","namespace":"studio-prod","status":"warning","detail":"1/2 ready","lane":"workload"}),
        json!({"id":"studio-prod/StatefulSet/studio-postgres","kind":"StatefulSet","name":"studio-postgres","namespace":"studio-prod","status":"healthy","detail":"1/1 ready","lane":"workload"}),
        json!({"id":"studio-prod/Pod/studio-web-74d9-1","kind":"Pod","name":"studio-web-74d9-1","namespace":"studio-prod","status":"healthy","detail":"Running · 2m","lane":"runtime"}),
        json!({"id":"studio-prod/Pod/studio-api-68bc-1","kind":"Pod","name":"studio-api-68bc-1","namespace":"studio-prod","status":"healthy","detail":"Running · 18m","lane":"runtime"}),
        json!({"id":"studio-prod/Pod/studio-worker-5cc8-2","kind":"Pod","name":"studio-worker-5cc8-2","namespace":"studio-prod","status":"warning","detail":"CrashLoopBackOff","lane":"runtime"}),
        json!({"id":"studio-prod/Pod/studio-postgres-0","kind":"Pod","name":"studio-postgres-0","namespace":"studio-prod","status":"healthy","detail":"Running · 3d","lane":"runtime"}),
        json!({"id":"studio-prod/ConfigMap/studio-runtime","kind":"ConfigMap","name":"studio-runtime","namespace":"studio-prod","status":"healthy","detail":"8 keys","lane":"data"}),
        json!({"id":"studio-prod/PersistentVolumeClaim/studio-postgres","kind":"PersistentVolumeClaim","name":"studio-postgres","namespace":"studio-prod","status":"healthy","detail":"20Gi · Bound","lane":"data"}),
        json!({"id":"orbit-prod/Ingress/orbit","kind":"Ingress","name":"orbit.example.test","namespace":"orbit-prod","status":"warning","detail":"HTTP 503 · no ready backend","lane":"entry"}),
        json!({"id":"orbit-prod/Service/orbit-api","kind":"Service","name":"orbit-api","namespace":"orbit-prod","status":"healthy","detail":"ClusterIP :8080","lane":"network"}),
        json!({"id":"orbit-prod/Deployment/orbit-api","kind":"Deployment","name":"orbit-api","namespace":"orbit-prod","status":"warning","detail":"0/1 ready","lane":"workload"}),
        json!({"id":"orbit-prod/Pod/orbit-api-779b-1","kind":"Pod","name":"orbit-api-779b-1","namespace":"orbit-prod","status":"critical","detail":"CrashLoopBackOff","lane":"runtime"}),
        json!({"id":"orbit-prod/StatefulSet/orbit-redis","kind":"StatefulSet","name":"orbit-redis","namespace":"orbit-prod","status":"healthy","detail":"1/1 ready","lane":"workload"}),
        json!({"id":"orbit-prod/PersistentVolumeClaim/orbit-redis","kind":"PersistentVolumeClaim","name":"orbit-redis","namespace":"orbit-prod","status":"healthy","detail":"5Gi · Bound","lane":"data"}),
    ];
    let mut edges = vec![
        json!({"id":"s1","source":"studio-prod/Ingress/studio","target":"studio-prod/Service/studio-web","relationship":"routes"}),
        json!({"id":"s2","source":"studio-prod/Ingress/studio","target":"studio-prod/Service/studio-api","relationship":"routes"}),
        json!({"id":"s3","source":"studio-prod/Service/studio-web","target":"studio-prod/Deployment/studio-web","relationship":"routes"}),
        json!({"id":"s4","source":"studio-prod/Service/studio-api","target":"studio-prod/Deployment/studio-api","relationship":"routes"}),
        json!({"id":"s5","source":"studio-prod/Deployment/studio-web","target":"studio-prod/Pod/studio-web-74d9-1","relationship":"owns"}),
        json!({"id":"s6","source":"studio-prod/Deployment/studio-api","target":"studio-prod/Pod/studio-api-68bc-1","relationship":"owns"}),
        json!({"id":"s7","source":"studio-prod/Deployment/studio-worker","target":"studio-prod/Pod/studio-worker-5cc8-2","relationship":"owns"}),
        json!({"id":"s8","source":"studio-prod/StatefulSet/studio-postgres","target":"studio-prod/Pod/studio-postgres-0","relationship":"owns"}),
        json!({"id":"s9","source":"studio-prod/ConfigMap/studio-runtime","target":"studio-prod/Pod/studio-api-68bc-1","relationship":"configures"}),
        json!({"id":"s10","source":"studio-prod/PersistentVolumeClaim/studio-postgres","target":"studio-prod/Pod/studio-postgres-0","relationship":"mounts"}),
        json!({"id":"o1","source":"orbit-prod/Ingress/orbit","target":"orbit-prod/Service/orbit-api","relationship":"routes"}),
        json!({"id":"o2","source":"orbit-prod/Service/orbit-api","target":"orbit-prod/Deployment/orbit-api","relationship":"routes"}),
        json!({"id":"o3","source":"orbit-prod/Deployment/orbit-api","target":"orbit-prod/Pod/orbit-api-779b-1","relationship":"owns"}),
        json!({"id":"o4","source":"orbit-prod/PersistentVolumeClaim/orbit-redis","target":"orbit-prod/StatefulSet/orbit-redis","relationship":"mounts"}),
    ];
    if namespace != "all" {
        nodes.retain(|node| node["namespace"] == namespace);
        let ids = nodes
            .iter()
            .filter_map(|node| node["id"].as_str())
            .collect::<std::collections::HashSet<_>>();
        edges.retain(|edge| {
            ids.contains(edge["source"].as_str().unwrap_or_default())
                && ids.contains(edge["target"].as_str().unwrap_or_default())
        });
    }
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for node in &nodes {
        if let Some(kind) = node["kind"].as_str() {
            *counts.entry(kind.to_owned()).or_default() += 1;
        }
    }
    json!({"nodes":nodes,"edges":edges,"counts":counts,"truncated":false})
}

async fn events(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    require_auth(&headers, &state, false).await?;
    let stream = BroadcastStream::new(state.events.subscribe()).filter_map(|result| match result {
        Ok(message) => Some(Ok(Event::default().data(message))),
        Err(_) => None,
    });
    Ok(Sse::new(stream)
        .keep_alive(axum::response::sse::KeepAlive::new().interval(Duration::from_secs(15))))
}

async fn observability_snapshot(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    if state.config.public_demo {
        return Ok(axum::Json(observability::demo_snapshot()));
    }
    Ok(axum::Json(observability::snapshot(&state).await?))
}

async fn docker_capacity(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    if state.config.demo_mode {
        return Ok(axum::Json(json!({
            "items":[{
                "id":"local",
                "name":"Simulated Docker Engine",
                "context_name":null,
                "advertised_address":state.effective_host_address().await,
                "status":"connected",
                "metrics":{
                    "available":true,
                    "detail":"Simulated demo capacity",
                    "observed_at":Utc::now().to_rfc3339(),
                    "summary":{"container_count":4,"cpu_percent":21.4,"memory_used_bytes":973078528,"network_rx_bytes":20874368,"network_tx_bytes":8340032,"block_read_bytes":48991616,"block_write_bytes":135634816,"pids":58},
                    "storage":[{"type":"Images","total":"8","active":"4","size":"5.1GB","size_bytes":5100000000_u64,"reclaimable":"1.2GB (24%)"}],
                    "items":[
                        {"name":"launchpad-web","cpu_percent":8.2,"memory":"286MiB / 1GiB","memory_used_bytes":299892736_u64,"memory_limit_bytes":1073741824_u64,"memory_percent":27.9,"network_io":"12MB / 4MB","network_rx_bytes":12000000_u64,"network_tx_bytes":4000000_u64,"block_io":"18MB / 52MB","block_read_bytes":18000000_u64,"block_write_bytes":52000000_u64,"pids":18},
                        {"name":"orbit-api","cpu_percent":6.9,"memory":"418MiB / 1GiB","memory_used_bytes":438304768_u64,"memory_limit_bytes":1073741824_u64,"memory_percent":40.8,"network_io":"5MB / 2MB","network_rx_bytes":5000000_u64,"network_tx_bytes":2000000_u64,"block_io":"21MB / 58MB","block_read_bytes":21000000_u64,"block_write_bytes":58000000_u64,"pids":21},
                        {"name":"orbit-worker","cpu_percent":3.5,"memory":"128MiB / 512MiB","memory_used_bytes":134217728_u64,"memory_limit_bytes":536870912_u64,"memory_percent":25.0,"network_io":"1MB / 1MB","network_rx_bytes":1000000_u64,"network_tx_bytes":1000000_u64,"block_io":"3MB / 12MB","block_read_bytes":3000000_u64,"block_write_bytes":12000000_u64,"pids":8},
                        {"name":"deplj-homelab-demo-app-production","cpu_percent":2.8,"memory":"96MiB / 512MiB","memory_used_bytes":100663296_u64,"memory_limit_bytes":536870912_u64,"memory_percent":18.8,"network_io":"2MB / 1MB","network_rx_bytes":2000000_u64,"network_tx_bytes":1000000_u64,"block_io":"6MB / 14MB","block_read_bytes":6000000_u64,"block_write_bytes":14000000_u64,"pids":11}
                    ]
                }
            }],
            "observed_at":Utc::now().to_rfc3339()
        })));
    }

    let rows = sqlx::query("SELECT id,name,context_name,advertised_address FROM docker_destinations WHERE status='connected' ORDER BY name")
        .fetch_all(&state.db).await?;
    let contexts = rows
        .iter()
        .map(|row| row.get::<String, _>("context_name"))
        .collect::<Vec<_>>();
    let mut snapshots = join_all(
        std::iter::once(observability::docker_snapshot(&state, None)).chain(
            contexts
                .iter()
                .map(|context| observability::docker_snapshot(&state, Some(context))),
        ),
    )
    .await
    .into_iter();
    let local = snapshots
        .next()
        .unwrap_or_else(|| json!({"available":false}));
    let remote = snapshots;
    let mut items = vec![json!({
        "id":"local",
        "name":"This DEEPLOi host",
        "context_name":null,
        "advertised_address":state.effective_host_address().await,
        "status":if local.get("available").and_then(Value::as_bool).unwrap_or(false){"connected"}else{"unavailable"},
        "metrics":local
    })];
    items.extend(rows.into_iter().zip(remote).map(|(row, metrics)| json!({
        "id":row.get::<String,_>("id"),
        "name":row.get::<String,_>("name"),
        "context_name":row.get::<String,_>("context_name"),
        "advertised_address":row.get::<String,_>("advertised_address"),
        "status":if metrics.get("available").and_then(Value::as_bool).unwrap_or(false){"connected"}else{"unavailable"},
        "metrics":metrics
    })));
    Ok(axum::Json(
        json!({"items":items,"observed_at":Utc::now().to_rfc3339()}),
    ))
}

async fn traffic_snapshot(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    if state.config.public_demo {
        return Ok(axum::Json(observability::demo_traffic_snapshot()));
    }
    let limit = query
        .get("limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 500);
    Ok(axum::Json(
        serde_json::to_value(state.telemetry.snapshot(limit).await).map_err(anyhow::Error::from)?,
    ))
}

async fn traffic_events(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    require_auth(&headers, &state, false).await?;
    let stream =
        BroadcastStream::new(state.telemetry.subscribe()).filter_map(|result| match result {
            Ok(message) => Some(Ok(Event::default().data(message))),
            Err(_) => None,
        });
    Ok(Sse::new(stream)
        .keep_alive(axum::response::sse::KeepAlive::new().interval(Duration::from_secs(15))))
}

async fn project_console(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let tail = query
        .get("tail")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(200)
        .clamp(1, 1000);
    let entries =
        collect_console_entries(&state, query.get("project_id").map(String::as_str), tail).await?;
    Ok(axum::Json(json!({"items":entries,"tail":tail})))
}

async fn project_console_events(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    require_auth(&headers, &state, false).await?;
    let project_filter = query.get("project_id").cloned();
    let tail = query
        .get("tail")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(250)
        .clamp(1, 1000);
    let stream = async_stream::stream! {
        loop {
            let payload = match collect_console_entries(&state, project_filter.as_deref(), tail).await {
                Ok(items) => json!({"items":items,"tail":tail,"observed_at":Utc::now().to_rfc3339()}),
                Err(error) => json!({"error":error.message}),
            };
            yield Ok(Event::default().data(payload.to_string()));
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    };
    Ok(Sse::new(stream)
        .keep_alive(axum::response::sse::KeepAlive::new().interval(Duration::from_secs(15))))
}

async fn collect_console_entries(
    state: &AppState,
    project_filter: Option<&str>,
    tail: usize,
) -> ApiResult<Vec<Value>> {
    let rows = sqlx::query("SELECT d.id,d.engine,d.runtime_name,d.status,e.project_id,e.name environment_name,p.name project_name FROM deployments d JOIN environments e ON e.id=d.environment_id JOIN projects p ON p.id=e.project_id ORDER BY d.updated_at DESC")
        .fetch_all(&state.db).await?;
    let mut entries = Vec::new();
    for row in rows {
        let project_id: String = row.get("project_id");
        if project_filter.is_some_and(|filter| filter != project_id) {
            continue;
        }
        let deployment_id: String = row.get("id");
        let engine: String = row.get("engine");
        let runtime_name: String = row.get("runtime_name");
        let (available, logs, detail) = if state.config.demo_mode {
            (
                true,
                demo_console_lines(&runtime_name, &engine).join("\n"),
                None,
            )
        } else if engine == "docker" {
            match adapters::run_safe(
                "docker",
                &[
                    "logs".into(),
                    "--tail".into(),
                    tail.to_string(),
                    runtime_name.clone(),
                ],
                &state.config.data_dir,
                &std::collections::BTreeMap::new(),
                Duration::from_secs(15),
            )
            .await
            {
                Ok(output) => (true, format!("{}{}", output.stdout, output.stderr), None),
                Err(error) => (false, String::new(), Some(error.to_string())),
            }
        } else {
            (
                false,
                String::new(),
                Some("Associate the deployment with a cluster before streaming pod logs.".into()),
            )
        };
        entries.push(json!({
            "deployment_id":deployment_id,
            "project_id":project_id,
            "project_name":row.get::<String,_>("project_name"),
            "environment_name":row.get::<String,_>("environment_name"),
            "engine":engine,
            "source":runtime_name,
            "status":row.get::<String,_>("status"),
            "available":available,
            "logs":logs.chars().take(131_072).collect::<String>(),
            "detail":detail
        }));
    }
    Ok(entries)
}

fn demo_console_lines(runtime_name: &str, engine: &str) -> Vec<String> {
    let now = Utc::now();
    let timestamp = |seconds: i64| {
        (now - ChronoDuration::seconds(seconds))
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string()
    };
    if runtime_name.contains("homelab-demo-app") {
        vec![
            format!(
                "{} INFO  release=5cb58b5edf96 source=archways404/homelab-demo-app credential_persisted=false",
                timestamp(18)
            ),
            format!(
                "{} INFO  server listening address=0.0.0.0:8080",
                timestamp(14)
            ),
            format!(
                "{} INFO  GET /health status=200 duration_ms=9",
                timestamp(10)
            ),
            format!("{} INFO  GET / status=200 duration_ms=16", timestamp(6)),
            format!(
                "{} INFO  GET /api/status status=200 duration_ms=11",
                timestamp(1)
            ),
        ]
    } else if engine == "kubernetes" {
        vec![
            format!(
                "{} INFO  pod/{runtime_name} container=api ready=true",
                timestamp(16)
            ),
            format!(
                "{} INFO  database pool ready connections=8 idle=7",
                timestamp(12)
            ),
            format!(
                "{} INFO  request completed method=GET path=/ready status=200 duration_ms=3.2",
                timestamp(8)
            ),
            format!(
                "{} WARN  retrying upstream request target=inventory attempt=2",
                timestamp(5)
            ),
            format!("{} INFO  worker heartbeat queue_depth=0", timestamp(1)),
        ]
    } else {
        vec![
            format!(
                "{} INFO  server listening address=0.0.0.0:3000",
                timestamp(14)
            ),
            format!("{} INFO  GET / status=200 duration_ms=18", timestamp(10)),
            format!(
                "{} INFO  GET /assets/app.js status=200 duration_ms=7",
                timestamp(7)
            ),
            format!("{} DEBUG cache hit key=session:demo", timestamp(4)),
            format!(
                "{} INFO  GET /api/session status=200 duration_ms=12",
                timestamp(1)
            ),
        ]
    }
}

#[derive(Deserialize)]
struct ProjectInput {
    name: String,
    slug: String,
    description: Option<String>,
    group_id: Option<String>,
    repository: RepositoryInput,
    source_strategy: Option<SourceStrategy>,
    initial_environment: Option<EnvironmentInput>,
}

#[derive(Deserialize)]
struct RepositoryInput {
    #[serde(default = "default_repository_provider")]
    provider: String,
    owner: String,
    name: String,
    clone_url: String,
    default_branch: Option<String>,
    private: Option<bool>,
    integration_id: Option<String>,
}

fn default_repository_provider() -> String {
    "github".into()
}

async fn list_projects(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let items = project_sources(&state.db, None).await?;
    Ok(axum::Json(json!({"items":items})))
}

async fn project_sources<'a>(
    db: impl sqlx::SqliteExecutor<'a>,
    group_id: Option<&str>,
) -> ApiResult<Vec<Value>> {
    let rows = sqlx::query(
        "SELECT p.id,p.slug,p.name,p.description,p.status,p.source_strategy_json,p.updated_at,p.group_id,g.name group_name,
                r.provider repository_provider,r.owner repository_owner,r.name repository_name,r.default_branch,r.private,
                (SELECT COUNT(*) FROM environments e WHERE e.project_id=p.id) environment_count,
                (SELECT status FROM releases x WHERE x.project_id=p.id ORDER BY x.created_at DESC LIMIT 1) last_release_status
         FROM projects p LEFT JOIN repositories r ON r.id=p.repository_id LEFT JOIN project_groups g ON g.id=p.group_id
         WHERE (?1 IS NULL OR p.group_id=?1) ORDER BY p.updated_at DESC,p.id",
    )
    .bind(group_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(project_json).collect())
}

async fn recent_project_releases<'a>(
    db: impl sqlx::SqliteExecutor<'a>,
    group_id: Option<&str>,
    reviewer: Option<&str>,
) -> ApiResult<Vec<Value>> {
    let rows = sqlx::query(
        "WITH candidates AS (
           SELECT r.id,r.commit_sha,r.status,r.created_at,p.id project_id,p.name project_name,
                  p.group_id,g.name group_name,e.name environment_name, e.required_reviewers,
                  r.requested_by,e.id environment_id,cg.summary_json checkgate,
                  NOT EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=e.id) regular,
                  ROW_NUMBER() OVER (ORDER BY r.created_at DESC,r.id DESC) position
           FROM releases r JOIN projects p ON p.id=r.project_id
           JOIN environments e ON e.id=r.environment_id AND e.project_id=p.id
           LEFT JOIN environment_checkgate_links cg ON cg.environment_id=e.id
           LEFT JOIN project_groups g ON g.id=p.group_id WHERE (?1 IS NULL OR p.group_id=?1)
         )
         SELECT c.*,s.approval_count,s.approval_revision,s.expires_at,s.approval_expired,s.approval_rejected,
                EXISTS(SELECT 1 FROM release_approvals a WHERE a.release_id=c.id AND a.policy_revision=s.approval_revision AND a.reviewer_id=?2) approved
         FROM candidates c JOIN docker_review_decisions s ON s.release_id=c.id
         WHERE c.position<=8 OR (?1 IS NOT NULL AND c.regular AND (c.required_reviewers>0 OR s.approval_rejected) AND c.status='ready')
         ORDER BY c.position",
    )
    .bind(group_id)
    .bind(reviewer)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let ready = row.get::<String, _>("status") == "ready" && row.get::<bool, _>("regular");
            let required = row.get::<i64, _>("required_reviewers");
            let count = row.get::<i64, _>("approval_count");
            let expired = ready && row.get::<bool, _>("approval_expired");
            let rejected = row.get::<bool, _>("approval_rejected");
            let can_review = ready
                && !expired
                && !rejected
                && required > 0
                && reviewer.is_some()
                && reviewer != row.get::<Option<&str>, _>("requested_by");
            json!({
                "id":row.get::<String,_>("id"),
                "commit_sha":row.get::<String,_>("commit_sha"),
                "status":row.get::<String,_>("status"),
                "created_at":row.get::<String,_>("created_at"),
                "project_id":row.get::<String,_>("project_id"),
                "project_name":row.get::<String,_>("project_name"),
                "group_id":row.get::<Option<String>,_>("group_id"),
                "group_name":row.get::<Option<String>,_>("group_name"),
                "environment_name":row.get::<String,_>("environment_name"),
                "environment_id":row.get::<String,_>("environment_id"),
                "checkgate":checkgate::summary(&row),
                "can_promote":ready && !expired && !rejected && count >= required,
                "required_reviewers":required,
                "approval_count":count,
                "policy_revision":row.get::<i64,_>("approval_revision"),
                "approved":row.get::<bool,_>("approved"),
                "approval_expired":expired,
                "approval_rejected":rejected,
                "approval_expires_at":row.get::<Option<i64>,_>("expires_at"),
                "can_approve":can_review,
                "can_reject":can_review,
            })
        })
        .collect())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectGroupInput {
    name: String,
    #[serde(default)]
    description: String,
}

async fn project_group_summaries<'a>(
    db: impl sqlx::SqliteExecutor<'a>,
    id: Option<&str>,
    member: Option<&str>,
) -> ApiResult<Vec<Value>> {
    let rows = sqlx::query(
        "SELECT g.id,g.name,g.description,
                (SELECT COUNT(*) FROM projects p WHERE p.group_id=g.id AND p.status!='pending_deletion') source_count,
                (SELECT COUNT(*) FROM environments e JOIN projects p ON p.id=e.project_id WHERE p.group_id=g.id AND p.status!='pending_deletion') environment_count
         FROM project_groups g WHERE (?1 IS NULL OR g.id=?1)
           AND (?2 IS NULL OR EXISTS (SELECT 1 FROM project_memberships m WHERE m.group_id=g.id AND m.user_id=?2))
         ORDER BY g.name,g.id",
    )
    .bind(id)
    .bind(member)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            json!({
                "id":row.get::<String,_>("id"),
                "name":row.get::<String,_>("name"),
                "description":row.get::<String,_>("description"),
                "source_count":row.get::<i64,_>("source_count"),
                "environment_count":row.get::<i64,_>("environment_count"),
            })
        })
        .collect())
}

async fn list_project_groups(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth_with_demo_policy(&headers, &state, false, false).await?;
    let member = (user.role == "member").then_some(user.user_id.as_str());
    if member.is_none() {
        require_owner(user.clone())?;
    }
    Ok(axum::Json(
        json!({ "items": project_group_summaries(&state.db, None, member).await? }),
    ))
}

async fn get_project_group(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth_with_demo_policy(&headers, &state, false, false).await?;
    let mut tx = state.db.begin().await?;
    let role = if user.role == "member" {
        Some(project_access::membership(&mut tx, &id, &user.user_id).await?)
    } else {
        require_owner(user.clone())?;
        None
    };
    let project = project_group_summaries(&mut *tx, Some(&id), None)
        .await?
        .pop()
        .ok_or_else(|| ApiError::not_found("Project not found"))?;
    let mut sources = project_sources(&mut *tx, Some(&id)).await?;
    if role.is_some() {
        for source in &mut sources {
            let image = source["source_strategy"].get("image").cloned();
            source["source_strategy"] = json!({"image":image});
        }
    }
    let reviewer =
        (user.role == "owner" || role.as_deref() == Some("admin")).then_some(user.user_id.as_str());
    let releases = recent_project_releases(&mut *tx, Some(&id), reviewer).await?;
    let environments = sqlx::query(
        "SELECT e.id,e.name,e.slug,e.branch_pattern,e.runtime_engine,e.trigger_mode, CASE WHEN EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=e.id)
                  THEN NULL ELSE CAST(e.required_reviewers AS TEXT) END required_reviewers,CAST(e.approval_expiry_hours AS TEXT) approval_expiry_hours,CAST(e.approval_escalation_hours AS TEXT) approval_escalation_hours,p.id project_id,p.name project_name,cg.summary_json checkgate
         FROM environments e JOIN projects p ON p.id=e.project_id
         LEFT JOIN environment_checkgate_links cg ON cg.environment_id=e.id
         WHERE p.group_id=? AND p.status!='pending_deletion' ORDER BY e.name,p.name,e.id",
    ).bind(&id).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let environments = environments
        .into_iter()
        .map(|row| {
            let link = checkgate::summary(&row);
            let mut item = row_json(
                &row,
                &[
                    "id",
                    "name",
                    "slug",
                    "branch_pattern",
                    "runtime_engine",
                    "trigger_mode",
                    "required_reviewers",
                    "approval_expiry_hours",
                    "approval_escalation_hours",
                    "project_id",
                    "project_name",
                ],
            );
            item["checkgate"] = json!(link);
            item
        })
        .collect::<Vec<_>>();
    Ok(axum::Json(json!({
        "project": project,
        "role": role,
        "sources": sources,
        "recent_releases": releases,
        "environments": environments,
    })))
}

fn validate_project_group(input: &ProjectGroupInput) -> ApiResult<()> {
    let name_length = input.name.trim().chars().count();
    if !(1..=80).contains(&name_length) || input.description.trim().chars().count() > 512 {
        return Err(ApiError::bad_request(
            "Enter a project name up to 80 characters and a description up to 512 characters",
        ));
    }
    Ok(())
}

fn project_group_write_error(error: sqlx::Error) -> ApiError {
    if matches!(&error, sqlx::Error::Database(database) if database.is_unique_violation()) {
        return ApiError::conflict("A project with that name already exists");
    }
    error.into()
}

async fn create_project_group(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<ProjectGroupInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    validate_project_group(&input)?;
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO project_groups(id,name,description,created_at,updated_at) VALUES (?,?,?,?,?)",
    )
    .bind(&id)
    .bind(input.name.trim())
    .bind(input.description.trim())
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .map_err(project_group_write_error)?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "project_group.create",
        "project_group",
        Some(&id),
        "success",
        json!({}),
    )
    .await?;
    Ok((StatusCode::CREATED, axum::Json(json!({ "id": id }))))
}

async fn update_project_group(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<ProjectGroupInput>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    validate_project_group(&input)?;
    let updated =
        sqlx::query("UPDATE project_groups SET name=?,description=?,updated_at=? WHERE id=?")
            .bind(input.name.trim())
            .bind(input.description.trim())
            .bind(Utc::now().to_rfc3339())
            .bind(&id)
            .execute(&state.db)
            .await
            .map_err(project_group_write_error)?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::not_found("Project not found"));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "project_group.update",
        "project_group",
        Some(&id),
        "success",
        json!({}),
    )
    .await?;
    Ok(axum::Json(json!({ "id": id })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectGroupAssignment {
    group_id: Option<String>,
}

async fn ensure_project_group_exists(
    connection: &mut sqlx::SqliteConnection,
    id: Option<&str>,
) -> ApiResult<()> {
    if let Some(id) = id {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM project_groups WHERE id=?)")
                .bind(id)
                .fetch_one(connection)
                .await?;
        if !exists {
            return Err(ApiError::not_found("Project group not found"));
        }
    }
    Ok(())
}

async fn set_project_group(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<ProjectGroupAssignment>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    ensure_project_group_exists(&mut transaction, input.group_id.as_deref()).await?;
    let dedicated: Vec<String> = sqlx::query_scalar("SELECT DISTINCT cluster_id FROM environments WHERE project_id=? AND cluster_id LIKE 'project-k3s-%'")
        .bind(&id).fetch_all(&mut *transaction).await?;
    for cluster in dedicated {
        validate_project_cluster_group(&cluster, input.group_id.as_deref()).map_err(|_| {
            ApiError::conflict("Reassign dedicated k3s environments before moving this source")
        })?;
    }
    let updated =
        sqlx::query("UPDATE projects SET group_id=? WHERE id=? AND status!='pending_deletion'")
            .bind(&input.group_id)
            .bind(&id)
            .execute(&mut *transaction)
            .await?;
    if updated.rows_affected() == 0 {
        return Err(ApiError::not_found("Source not found"));
    }
    transaction.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "project.group.assign",
        "project",
        Some(&id),
        "success",
        json!({ "group_id": input.group_id }),
    )
    .await?;
    Ok(axum::Json(json!({ "group_id": input.group_id })))
}

async fn get_project(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let row = sqlx::query("SELECT p.id,p.slug,p.name,p.description,p.status,p.source_strategy_json,p.source_strategy_version,p.created_at,p.updated_at,p.group_id,g.name group_name,r.provider repository_provider,r.owner repository_owner,r.name repository_name,r.clone_url,r.default_branch,r.private,r.integration_id FROM projects p LEFT JOIN repositories r ON r.id=p.repository_id LEFT JOIN project_groups g ON g.id=p.group_id WHERE p.id=?")
        .bind(&id).fetch_optional(&state.db).await?.ok_or_else(|| ApiError::not_found("Project not found"))?;
    Ok(axum::Json(project_json(row)))
}

async fn project_xray(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let project = sqlx::query("SELECT p.id,p.name,p.slug,p.status,p.source_strategy_json,p.updated_at,r.id repository_id,r.provider repository_provider,r.owner repository_owner,r.name repository_name,r.default_branch,r.private FROM projects p LEFT JOIN repositories r ON r.id=p.repository_id WHERE p.id=?")
        .bind(&id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))?;

    let environment_rows = sqlx::query("SELECT e.id,e.name,e.slug,e.branch_pattern,e.trigger_mode,e.auto_deploy,e.approval_required,e.health_path,e.runtime_engine,e.kubernetes_namespace,e.updated_at,dd.id destination_id,dd.name destination_name,dd.status destination_status,c.id cluster_id,c.name cluster_name,c.status cluster_status,c.distribution cluster_distribution FROM environments e LEFT JOIN docker_destinations dd ON dd.id=e.docker_destination_id LEFT JOIN clusters c ON c.id=e.cluster_id WHERE e.project_id=? ORDER BY e.name")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let application_rows = sqlx::query("SELECT a.id,a.environment_id,a.application,a.namespace,a.manifest_hash,a.components_json,a.desired_state_json,a.observed_state_json,a.drift_state_json,a.status,a.last_error,a.applied_at,a.updated_at,c.id cluster_id,c.name cluster_name FROM kubernetes_applications a JOIN environments e ON e.id=a.environment_id JOIN clusters c ON c.id=a.cluster_id WHERE e.project_id=? ORDER BY a.updated_at DESC")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let release_rows = sqlx::query("SELECT r.id,r.environment_id,r.commit_sha,r.ref_name,r.status,r.actor,r.trigger_kind,r.created_at,r.updated_at FROM releases r WHERE r.project_id=? ORDER BY r.created_at DESC LIMIT 12")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let image_rows = sqlx::query("SELECT i.id,i.release_id,i.service_name,i.image_tag,i.image_digest,i.created_at FROM release_images i JOIN releases r ON r.id=i.release_id WHERE r.project_id=? ORDER BY i.created_at DESC")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let deployment_rows = sqlx::query("SELECT d.id,d.release_id,d.environment_id,d.engine,d.runtime_name,d.status,d.active,d.candidate,d.observed_state_json,d.updated_at,dd.name destination_name FROM deployments d JOIN releases r ON r.id=d.release_id LEFT JOIN docker_destinations dd ON dd.id=r.docker_destination_id WHERE r.project_id=? AND (d.active=1 OR d.candidate=1) ORDER BY d.active DESC,d.updated_at DESC")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let service_rows = sqlx::query("SELECT s.id,s.deployment_id,s.name,s.container_id,s.internal_port,s.host_address,s.host_port,s.health_status FROM deployment_services s JOIN deployments d ON d.id=s.deployment_id JOIN releases r ON r.id=d.release_id WHERE r.project_id=? AND (d.active=1 OR d.candidate=1) ORDER BY s.name")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let route_rows = sqlx::query("SELECT ro.id,ro.environment_id,ro.deployment_service_id,ro.domain,ro.path,ro.tls_mode,ro.protection_mode,ro.status,ro.updated_at FROM routes ro JOIN environments e ON e.id=ro.environment_id WHERE e.project_id=? ORDER BY ro.domain,ro.path")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let secret_rows = sqlx::query("SELECT l.environment_id,l.runtime_name,l.use_at_build,s.id secret_id,CASE WHEN s.scope_type='environment_variable' THEN l.runtime_name ELSE s.name END AS name,s.updated_at FROM environment_secret_links l JOIN environments e ON e.id=l.environment_id JOIN secrets s ON s.id=l.secret_id WHERE e.project_id=? ORDER BY l.runtime_name")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let job_rows = sqlx::query("SELECT j.id,j.job_type,j.status,j.attempts,j.max_attempts,j.error_message,j.updated_at,json_extract(j.payload_json,'$.release_id') release_id FROM jobs j JOIN releases r ON r.id=json_extract(j.payload_json,'$.release_id') WHERE r.project_id=? ORDER BY j.updated_at DESC LIMIT 12")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let mut issues = Vec::new();
    let project_id = project.get::<String, _>("id");
    let project_node_id = format!("project:{project_id}");
    let repository_id = project.get::<Option<String>, _>("repository_id");
    if let Some(repository_id) = &repository_id {
        let repository_node_id = format!("repository:{repository_id}");
        let owner = project
            .get::<Option<String>, _>("repository_owner")
            .unwrap_or_default();
        let name = project
            .get::<Option<String>, _>("repository_name")
            .unwrap_or_else(|| "Repository".into());
        nodes.push(xray_node(
            &repository_node_id,
            "Repository",
            &format!("{owner}/{name}"),
            "healthy",
            "source",
            &format!(
                "{} · {}",
                project
                    .get::<Option<String>, _>("repository_provider")
                    .unwrap_or_else(|| "source".into()),
                project
                    .get::<Option<String>, _>("default_branch")
                    .unwrap_or_else(|| "default branch".into())
            ),
            "Project source",
            json!({"private":project.get::<Option<i64>,_>("private").unwrap_or(0)!=0}),
            None,
        ));
        edges.push(xray_edge(
            &format!("{repository_node_id}->{project_node_id}"),
            &repository_node_id,
            &project_node_id,
            "sources",
        ));
    }
    let project_status = project.get::<String, _>("status");
    nodes.push(xray_node(
        &project_node_id,
        "Project",
        &project.get::<String, _>("name"),
        &project_status,
        "source",
        &format!(
            "{} source strategy",
            serde_json::from_str::<Value>(
                project
                    .get::<Option<String>, _>("source_strategy_json")
                    .as_deref()
                    .unwrap_or("{}")
            )
            .ok()
            .and_then(|value| value["kind"].as_str().map(ToOwned::to_owned))
            .unwrap_or_else(|| "unconfigured".into())
        ),
        "DEEPLOi control plane",
        json!({"slug":project.get::<String,_>("slug"),"updated_at":project.get::<String,_>("updated_at")}),
        Some(&format!("/projects/{project_id}")),
    ));

    for row in &environment_rows {
        let environment_id = row.get::<String, _>("id");
        let node_id = format!("environment:{environment_id}");
        let runtime_engine = row.get::<String, _>("runtime_engine");
        let destination_name = if runtime_engine == "kubernetes" {
            format!(
                "{} / {}",
                row.get::<Option<String>, _>("cluster_name")
                    .unwrap_or_else(|| "Unassigned cluster".into()),
                row.get::<Option<String>, _>("kubernetes_namespace")
                    .unwrap_or_else(|| "namespace missing".into())
            )
        } else {
            row.get::<Option<String>, _>("destination_name")
                .unwrap_or_else(|| "This DEEPLOi host".into())
        };
        nodes.push(xray_node(
            &node_id,
            "Environment",
            &row.get::<String, _>("name"),
            "configured",
            "delivery",
            &format!(
                "{} → {destination_name}",
                row.get::<String, _>("branch_pattern")
            ),
            "Project release policy",
            json!({
                "trigger":row.get::<String,_>("trigger_mode"),
                "automatic":row.get::<i64,_>("auto_deploy")!=0,
                "approval_required":row.get::<i64,_>("approval_required")!=0,
                "health_path":row.get::<String,_>("health_path"),
                "runtime_engine":runtime_engine,
                "destination_status":if runtime_engine == "kubernetes" { row.get::<Option<String>,_>("cluster_status") } else { row.get::<Option<String>,_>("destination_status") },
                "cluster_id":row.get::<Option<String>,_>("cluster_id"),
                "cluster_distribution":row.get::<Option<String>,_>("cluster_distribution"),
                "namespace":row.get::<Option<String>,_>("kubernetes_namespace")
            }),
            Some(&format!("/projects/{project_id}/environments")),
        ));
        edges.push(xray_edge(
            &format!("{project_node_id}->{node_id}"),
            &project_node_id,
            &node_id,
            "owns",
        ));
    }

    for row in &application_rows {
        let application_id = row.get::<String, _>("id");
        let environment_id = row.get::<String, _>("environment_id");
        let node_id = format!("kubernetes-application:{application_id}");
        let status = row.get::<String, _>("status");
        let drift = serde_json::from_str::<Value>(&row.get::<String, _>("drift_state_json"))
            .unwrap_or_else(|_| json!({}));
        let drift_status = drift
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let effective_status = if matches!(drift_status, "drifted" | "blocked") {
            drift_status
        } else {
            status.as_str()
        };
        let desired = serde_json::from_str::<Value>(&row.get::<String, _>("desired_state_json"))
            .unwrap_or_else(|_| json!({}));
        let observed = serde_json::from_str::<Value>(&row.get::<String, _>("observed_state_json"))
            .unwrap_or_else(|_| json!({}));
        let components = serde_json::from_str::<Value>(&row.get::<String, _>("components_json"))
            .unwrap_or_else(|_| json!([]));
        nodes.push(xray_node(
            &node_id,
            "Kubernetes application",
            &row.get::<String, _>("application"),
            effective_status,
            "runtime",
            &format!(
                "{} / {}",
                row.get::<String, _>("cluster_name"),
                row.get::<String, _>("namespace")
            ),
            "DEEPLOi server-side apply",
            json!({
                "cluster_id":row.get::<String,_>("cluster_id"),
                "namespace":row.get::<String,_>("namespace"),
                "manifest_hash":row.get::<String,_>("manifest_hash"),
                "components":components.as_array().map_or(0,Vec::len),
                "desired_resources":desired.get("resources").and_then(Value::as_array).map_or(0,Vec::len),
                "observed_ready":observed.get("ready").and_then(Value::as_bool),
                "drift":drift_status,
                "last_error":row.get::<Option<String>,_>("last_error"),
                "applied_at":row.get::<Option<String>,_>("applied_at"),
                "updated_at":row.get::<String,_>("updated_at")
            }),
            Some(&format!("/projects/{project_id}#kubernetes-runtime")),
        ));
        edges.push(xray_edge(
            &format!("environment:{environment_id}->{node_id}"),
            &format!("environment:{environment_id}"),
            &node_id,
            "runs as",
        ));
        if xray_needs_attention(effective_status) {
            issues.push(xray_issue(
                &node_id,
                "Kubernetes application needs attention",
                &format!(
                    "{} reports {effective_status}",
                    row.get::<String, _>("application")
                ),
                "kubernetes_application",
                effective_status,
                &format!("/projects/{project_id}#kubernetes-runtime"),
            ));
        }
    }

    for row in &release_rows {
        let release_id = row.get::<String, _>("id");
        let node_id = format!("release:{release_id}");
        let environment_id = row.get::<String, _>("environment_id");
        let status = row.get::<String, _>("status");
        let commit = row.get::<String, _>("commit_sha");
        nodes.push(xray_node(
            &node_id,
            "Release",
            &format!(
                "{} · {}",
                row.get::<String, _>("ref_name"),
                short_identifier(&commit)
            ),
            &status,
            "delivery",
            &format!(
                "{} by {}",
                row.get::<String, _>("trigger_kind"),
                row.get::<String, _>("actor")
            ),
            "Immutable release record",
            json!({"commit":commit,"created_at":row.get::<String,_>("created_at")}),
            Some(&format!("/projects/{project_id}/releases/{release_id}")),
        ));
        edges.push(xray_edge(
            &format!("environment:{environment_id}->{node_id}"),
            &format!("environment:{environment_id}"),
            &node_id,
            "releases",
        ));
        if xray_needs_attention(&status) {
            issues.push(xray_issue(
                &format!("release:{release_id}"),
                "Release needs attention",
                &format!("{} is {}", short_identifier(&commit), status),
                "release",
                &status,
                &format!("/projects/{project_id}/releases/{release_id}"),
            ));
        }
    }

    for row in &image_rows {
        let image_id = row.get::<String, _>("id");
        let release_id = row.get::<String, _>("release_id");
        let node_id = format!("image:{image_id}");
        nodes.push(xray_node(
            &node_id,
            "Image",
            &row.get::<String, _>("service_name"),
            "built",
            "delivery",
            &row.get::<String, _>("image_tag"),
            "Release artifact",
            json!({"digest":row.get::<Option<String>,_>("image_digest"),"created_at":row.get::<String,_>("created_at")}),
            None,
        ));
        edges.push(xray_edge(
            &format!("release:{release_id}->{node_id}"),
            &format!("release:{release_id}"),
            &node_id,
            "builds",
        ));
    }

    for row in &deployment_rows {
        let deployment_id = row.get::<String, _>("id");
        let release_id = row.get::<String, _>("release_id");
        let node_id = format!("deployment:{deployment_id}");
        let status = row.get::<String, _>("status");
        let observed = serde_json::from_str::<Value>(&row.get::<String, _>("observed_state_json"))
            .unwrap_or_else(|_| json!({}));
        nodes.push(xray_node(
            &node_id,
            "Deployment",
            &row.get::<String, _>("runtime_name"),
            &status,
            "runtime",
            &format!(
                "{} · {}",
                row.get::<String, _>("engine"),
                row.get::<Option<String>, _>("destination_name")
                    .unwrap_or_else(|| "This DEEPLOi host".into())
            ),
            "DEEPLOi managed runtime",
            json!({"active":row.get::<i64,_>("active")!=0,"candidate":row.get::<i64,_>("candidate")!=0,"observed":observed,"updated_at":row.get::<String,_>("updated_at")}),
            Some(&format!("/deployments?focus={deployment_id}")),
        ));
        edges.push(xray_edge(
            &format!("release:{release_id}->{node_id}"),
            &format!("release:{release_id}"),
            &node_id,
            "deploys",
        ));
        if xray_needs_attention(&status) {
            issues.push(xray_issue(
                &format!("deployment:{deployment_id}"),
                "Runtime is not healthy",
                &format!("{} is {}", row.get::<String, _>("runtime_name"), status),
                "runtime",
                &status,
                &format!("/projects/{project_id}/logs"),
            ));
        }
    }

    for row in &service_rows {
        let service_id = row.get::<String, _>("id");
        let deployment_id = row.get::<String, _>("deployment_id");
        let node_id = format!("service:{service_id}");
        let status = row.get::<String, _>("health_status");
        nodes.push(xray_node(
            &node_id,
            "Service",
            &row.get::<String, _>("name"),
            &status,
            "runtime",
            &format!(
                "{}:{} → :{}",
                row.get::<String, _>("host_address"),
                row.get::<i64, _>("host_port"),
                row.get::<i64, _>("internal_port")
            ),
            "Deployment service",
            json!({"container_id":row.get::<Option<String>,_>("container_id"),"host_port":row.get::<i64,_>("host_port"),"internal_port":row.get::<i64,_>("internal_port")}),
            Some(&format!("/projects/{project_id}/logs")),
        ));
        edges.push(xray_edge(
            &format!("deployment:{deployment_id}->{node_id}"),
            &format!("deployment:{deployment_id}"),
            &node_id,
            "runs",
        ));
        if xray_needs_attention(&status) {
            issues.push(xray_issue(
                &format!("service:{service_id}"),
                "Service health check failed",
                &format!("{} reports {}", row.get::<String, _>("name"), status),
                "service",
                &status,
                &format!("/projects/{project_id}/logs"),
            ));
        }
    }

    for row in &route_rows {
        let route_id = row.get::<String, _>("id");
        let node_id = format!("route:{route_id}");
        let status = row.get::<String, _>("status");
        nodes.push(xray_node(
            &node_id,
            "Route",
            &format!("{}{}", row.get::<String, _>("domain"), row.get::<String, _>("path")),
            &status,
            "edge",
            &format!("{} TLS · {} access", row.get::<String, _>("tls_mode"), row.get::<String, _>("protection_mode")),
            "Traffic edge",
            json!({"domain":row.get::<String,_>("domain"),"path":row.get::<String,_>("path"),"updated_at":row.get::<String,_>("updated_at")}),
            Some(&format!("/projects/{project_id}/routes")),
        ));
        if let Some(service_id) = row.get::<Option<String>, _>("deployment_service_id") {
            edges.push(xray_edge(
                &format!("service:{service_id}->{node_id}"),
                &format!("service:{service_id}"),
                &node_id,
                "routes traffic",
            ));
        } else {
            edges.push(xray_edge(
                &format!(
                    "environment:{}->{node_id}",
                    row.get::<String, _>("environment_id")
                ),
                &format!("environment:{}", row.get::<String, _>("environment_id")),
                &node_id,
                "declares route",
            ));
        }
        if xray_needs_attention(&status) {
            issues.push(xray_issue(
                &format!("route:{route_id}"),
                "Route is not reconciled",
                &format!("{} is {}", row.get::<String, _>("domain"), status),
                "route",
                &status,
                &format!("/projects/{project_id}/routes"),
            ));
        }
    }

    for row in &secret_rows {
        let secret_id = row.get::<String, _>("secret_id");
        let environment_id = row.get::<String, _>("environment_id");
        let node_id = format!(
            "secret-binding:{environment_id}:{}",
            row.get::<String, _>("runtime_name")
        );
        nodes.push(xray_node(
            &node_id,
            "Secret binding",
            &row.get::<String, _>("runtime_name"),
            "healthy",
            "dependency",
            if row.get::<i64, _>("use_at_build") != 0 { "Build and runtime" } else { "Runtime only" },
            "Encrypted project configuration",
            json!({"secret_id":secret_id,"secret_name":row.get::<String,_>("name"),"value_exposed":false,"updated_at":row.get::<String,_>("updated_at")}),
            Some(&format!("/projects/{project_id}/secrets")),
        ));
        edges.push(xray_edge(
            &format!("{node_id}->environment:{environment_id}"),
            &node_id,
            &format!("environment:{environment_id}"),
            "injects",
        ));
    }

    for row in &job_rows {
        let job_id = row.get::<String, _>("id");
        let node_id = format!("job:{job_id}");
        let status = row.get::<String, _>("status");
        nodes.push(xray_node(
            &node_id,
            "Job",
            &row.get::<String, _>("job_type"),
            &status,
            "delivery",
            &format!("Attempt {} of {}", row.get::<i64, _>("attempts"), row.get::<i64, _>("max_attempts")),
            "DEEPLOi worker queue",
            json!({"error":row.get::<Option<String>,_>("error_message"),"updated_at":row.get::<String,_>("updated_at")}),
            Some("/activity"),
        ));
        if let Some(release_id) = row.get::<Option<String>, _>("release_id") {
            edges.push(xray_edge(
                &format!("{node_id}->release:{release_id}"),
                &node_id,
                &format!("release:{release_id}"),
                "executes",
            ));
        }
    }

    let release_events = sqlx::query("SELECT re.id,re.to_status,re.message,re.created_at,r.id release_id FROM release_events re JOIN releases r ON r.id=re.release_id WHERE r.project_id=? ORDER BY re.id DESC LIMIT 16")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let job_events = sqlx::query("SELECT je.id,je.level,je.event_type,je.message,je.created_at,j.id job_id FROM job_events je JOIN jobs j ON j.id=je.job_id JOIN releases r ON r.id=json_extract(j.payload_json,'$.release_id') WHERE r.project_id=? ORDER BY je.id DESC LIMIT 16")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let mut timeline = release_events
        .into_iter()
        .map(|row| json!({"id":format!("release-event:{}",row.get::<i64,_>("id")),"kind":"release","status":row.get::<String,_>("to_status"),"message":row.get::<String,_>("message"),"resource_id":format!("release:{}",row.get::<String,_>("release_id")),"created_at":row.get::<String,_>("created_at")}))
        .chain(job_events.into_iter().map(|row| json!({"id":format!("job-event:{}",row.get::<i64,_>("id")),"kind":"job","status":row.get::<String,_>("level"),"message":row.get::<String,_>("message"),"resource_id":format!("job:{}",row.get::<String,_>("job_id")),"event_type":row.get::<String,_>("event_type"),"created_at":row.get::<String,_>("created_at")})))
        .collect::<Vec<_>>();
    timeline.sort_by(|left, right| {
        right["created_at"]
            .as_str()
            .cmp(&left["created_at"].as_str())
    });
    timeline.truncate(20);

    let healthy = nodes
        .iter()
        .filter(|node| !xray_needs_attention(node["status"].as_str().unwrap_or("unknown")))
        .count();
    let attention = nodes.len().saturating_sub(healthy);
    let summary = json!({
        "health":if attention == 0{"healthy"}else{"warning"},
        "healthy_resources":healthy,
        "attention_resources":attention,
        "environments":environment_rows.len(),
        "releases":release_rows.len(),
        "active_deployments":deployment_rows.iter().filter(|row|row.get::<i64,_>("active")!=0).count(),
        "services":service_rows.len(),
        "routes":route_rows.len(),
        "secret_bindings":secret_rows.len(),
        "kubernetes_applications":application_rows.len(),
    });
    Ok(axum::Json(
        json!({"observed_at":Utc::now().to_rfc3339(),"summary":summary,"nodes":nodes,"edges":edges,"issues":issues,"timeline":timeline}),
    ))
}

async fn project_kubernetes(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let exists: Option<i64> = sqlx::query_scalar("SELECT 1 FROM projects WHERE id=?")
        .bind(&id)
        .fetch_optional(&state.db)
        .await?;
    if exists.is_none() {
        return Err(ApiError::not_found("Project not found"));
    }
    let rows = sqlx::query("SELECT e.id environment_id,e.name environment_name,e.kubernetes_namespace,c.id cluster_id,c.name cluster_name,c.status cluster_status,c.distribution,a.id application_id,a.application,a.status application_status,a.manifest_hash,a.components_json,a.desired_state_json,a.observed_state_json,a.drift_state_json,a.last_error,a.applied_at,a.updated_at application_updated_at FROM environments e JOIN clusters c ON c.id=e.cluster_id LEFT JOIN kubernetes_applications a ON a.environment_id=e.id WHERE e.project_id=? AND e.runtime_engine='kubernetes' AND e.kubernetes_namespace IS NOT NULL ORDER BY e.name LIMIT 20")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let observations = join_all(rows.into_iter().map(|row| {
        let state = state.clone();
        async move {
            let environment_id = row.get::<String, _>("environment_id");
            let environment_name = row.get::<String, _>("environment_name");
            let namespace = row.get::<String, _>("kubernetes_namespace");
            let cluster_id = row.get::<String, _>("cluster_id");
            let cluster_name = row.get::<String, _>("cluster_name");
            let cluster_status = row.get::<String, _>("cluster_status");
            let cluster_distribution = row.get::<String, _>("distribution");
            let application = row.get::<Option<String>, _>("application_id").map(|application_id| json!({
                "id":application_id,
                "name":row.get::<Option<String>,_>("application"),
                "status":row.get::<Option<String>,_>("application_status"),
                "manifest_hash":row.get::<Option<String>,_>("manifest_hash"),
                "components":row.get::<Option<String>,_>("components_json").and_then(|value|serde_json::from_str::<Value>(&value).ok()).unwrap_or_else(||json!([])),
                "desired_state":row.get::<Option<String>,_>("desired_state_json").and_then(|value|serde_json::from_str::<Value>(&value).ok()).unwrap_or_else(||json!({})),
                "observed_state":row.get::<Option<String>,_>("observed_state_json").and_then(|value|serde_json::from_str::<Value>(&value).ok()).unwrap_or_else(||json!({})),
                "drift_state":row.get::<Option<String>,_>("drift_state_json").and_then(|value|serde_json::from_str::<Value>(&value).ok()).unwrap_or_else(||json!({})),
                "last_error":row.get::<Option<String>,_>("last_error"),
                "applied_at":row.get::<Option<String>,_>("applied_at"),
                "updated_at":row.get::<Option<String>,_>("application_updated_at")
            }));
            let common = json!({
                "environment":{"id":environment_id,"name":environment_name},
                "cluster":{"id":cluster_id,"name":cluster_name,"status":cluster_status,"distribution":cluster_distribution},
                "namespace":namespace,
                "application":application
            });
            match load_cluster_overview(&state, &cluster_id, &namespace).await {
                Ok(overview) => {
                    let runtime = project_kubernetes_runtime_view(&overview);
                    json!({"available":true,"runtime":runtime,"environment":common["environment"],"cluster":common["cluster"],"namespace":common["namespace"],"application":common["application"]})
                }
                Err(error) => json!({"available":false,"error":{"code":error.code,"message":error.message},"environment":common["environment"],"cluster":common["cluster"],"namespace":common["namespace"],"application":common["application"]}),
            }
        }
    }))
    .await;
    Ok(axum::Json(json!({
        "observed_at":Utc::now().to_rfc3339(),
        "items":observations
    })))
}

fn project_kubernetes_runtime_view(overview: &Value) -> Value {
    let pods = overview
        .get("pods")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let used_node_names = pods
        .iter()
        .filter_map(|pod| pod.get("node").and_then(Value::as_str))
        .collect::<HashSet<_>>();
    let nodes = overview
        .get("nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|node| {
            node.get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| used_node_names.contains(name))
        })
        .cloned()
        .collect::<Vec<_>>();
    let workloads = overview
        .get("workloads")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let visible_resources = workloads
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|workload| workload.get("name").and_then(Value::as_str))
        .chain(
            pods.iter()
                .filter_map(|pod| pod.get("name").and_then(Value::as_str)),
        )
        .collect::<HashSet<_>>();
    let issues = overview
        .get("issues")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|issue| {
            issue
                .get("resource")
                .and_then(Value::as_str)
                .is_none_or(|resource| visible_resources.contains(resource))
        })
        .cloned()
        .collect::<Vec<_>>();
    json!({
        "observed_at":overview.get("observed_at"),
        "summary":overview.get("summary").cloned().unwrap_or_else(||json!({})),
        "capacity":overview.get("capacity").cloned().unwrap_or_else(||json!({})),
        "workloads":workloads,
        "pods":pods,
        "nodes":nodes,
        "node_pool":overview.pointer("/summary/nodes").cloned().unwrap_or_else(||json!({})),
        "issues":issues
    })
}

#[allow(clippy::too_many_arguments)]
fn xray_node(
    id: &str,
    kind: &str,
    name: &str,
    status: &str,
    lane: &str,
    detail: &str,
    owner: &str,
    metadata: Value,
    href: Option<&str>,
) -> Value {
    json!({"id":id,"kind":kind,"name":name,"status":status,"lane":lane,"detail":detail,"owner":owner,"metadata":metadata,"href":href})
}

fn xray_edge(id: &str, source: &str, target: &str, relationship: &str) -> Value {
    json!({"id":id,"source":source,"target":target,"relationship":relationship})
}

fn xray_issue(id: &str, title: &str, detail: &str, kind: &str, status: &str, href: &str) -> Value {
    json!({"id":id,"title":title,"detail":detail,"kind":kind,"status":status,"href":href})
}

fn xray_needs_attention(status: &str) -> bool {
    matches!(
        status,
        "failed"
            | "error"
            | "critical"
            | "unhealthy"
            | "warning"
            | "drifted"
            | "manual_action_required"
            | "canceled"
    )
}

fn short_identifier(value: &str) -> &str {
    value.get(..value.len().min(12)).unwrap_or(value)
}

fn project_json(row: sqlx::sqlite::SqliteRow) -> Value {
    json!({
        "id": row.try_get::<String,_>("id").ok(), "slug":row.try_get::<String,_>("slug").ok(), "name":row.try_get::<String,_>("name").ok(),
        "description":row.try_get::<String,_>("description").ok(), "status":row.try_get::<String,_>("status").ok(),
        "group_id":row.try_get::<Option<String>,_>("group_id").ok().flatten(), "group_name":row.try_get::<Option<String>,_>("group_name").ok().flatten(),
        "source_strategy":row.try_get::<Option<String>,_>("source_strategy_json").ok().flatten().and_then(|s|serde_json::from_str::<Value>(&s).ok()),
        "source_strategy_version":row.try_get::<i64,_>("source_strategy_version").ok(), "updated_at":row.try_get::<String,_>("updated_at").ok(),
        "repository":{"provider":row.try_get::<String,_>("repository_provider").ok(),"owner":row.try_get::<String,_>("repository_owner").ok(),"name":row.try_get::<String,_>("repository_name").ok(),"clone_url":row.try_get::<String,_>("clone_url").ok(),"default_branch":row.try_get::<String,_>("default_branch").ok(),"private":row.try_get::<i64,_>("private").ok().map(|v|v!=0),"integration_id":row.try_get::<Option<String>,_>("integration_id").ok().flatten()},
        "environment_count":row.try_get::<i64,_>("environment_count").ok(), "last_release_status":row.try_get::<Option<String>,_>("last_release_status").ok().flatten()
    })
}

fn repository_write_error(error: sqlx::Error) -> ApiError {
    if matches!(&error, sqlx::Error::Database(database) if database.is_unique_violation()) {
        return ApiError::conflict("This source is already attached to a project");
    }
    error.into()
}

async fn create_project(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<ProjectInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    validate_project_input(&input)?;
    validate_github_app_source(&state, &input).await?;
    let project_id = Uuid::now_v7().to_string();
    let repo_id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let strategy_json = input
        .source_strategy
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    ensure_project_group_exists(&mut tx, input.group_id.as_deref()).await?;
    sqlx::query("INSERT INTO repositories(id,provider,owner,name,clone_url,default_branch,private,integration_id,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?,?,?)")
        .bind(&repo_id).bind(input.repository.provider.trim()).bind(input.repository.owner.trim()).bind(input.repository.name.trim()).bind(input.repository.clone_url.trim()).bind(input.repository.default_branch.as_deref().unwrap_or("main")).bind(input.repository.private.unwrap_or(false)).bind(&input.repository.integration_id).bind(&now).bind(&now).execute(&mut *tx).await.map_err(repository_write_error)?;
    sqlx::query("INSERT INTO projects(id,slug,name,repository_id,description,source_strategy_json,source_strategy_version,status,created_at,updated_at,group_id) VALUES (?,?,?,?,?,?,?,'configured',?,?,?)")
        .bind(&project_id).bind(&input.slug).bind(input.name.trim()).bind(&repo_id).bind(input.description.as_deref().unwrap_or("")).bind(&strategy_json).bind(if strategy_json.is_some(){1}else{0}).bind(&now).bind(&now).bind(&input.group_id).execute(&mut *tx).await?;
    if let Some(strategy) = strategy_json {
        sqlx::query("INSERT INTO project_config_versions(id,project_id,version,config_json,created_by,created_at) VALUES (?,?,1,?,?,?)")
            .bind(Uuid::now_v7().to_string()).bind(&project_id).bind(strategy).bind(&user.user_id).bind(&now).execute(&mut *tx).await?;
    }
    let initial_environment_id = if let Some(environment) = input.initial_environment {
        Some(insert_environment(&mut tx, &project_id, environment).await?)
    } else {
        None
    };
    tx.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "project.create",
        "project",
        Some(&project_id),
        "success",
        json!({"slug":input.slug,"initial_environment_id":initial_environment_id}),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        axum::Json(json!({"id":project_id,"initial_environment_id":initial_environment_id})),
    ))
}

async fn validate_github_app_source(state: &AppState, input: &ProjectInput) -> ApiResult<()> {
    if let Some(id) = input.repository.integration_id.as_deref()
        && let Some(connection) = github_app::load(state, id).await?
        && !connection.matches_clone_url(input.repository.clone_url.trim())
    {
        return Err(ApiError::bad_request(
            "Select the repository assigned to this GitHub App connection",
        ));
    }
    Ok(())
}

fn validate_project_input(input: &ProjectInput) -> ApiResult<()> {
    if input.name.trim().is_empty() || !validate_slug(&input.slug) {
        return Err(ApiError::bad_request(
            "Project name and a lowercase URL-safe slug are required",
        ));
    }
    if input.repository.owner.trim().is_empty() || input.repository.name.trim().is_empty() {
        return Err(ApiError::bad_request(
            "GitHub owner and repository are required",
        ));
    }
    if let Some(SourceStrategy::Image { image, .. }) = &input.source_strategy {
        if input.repository.provider != "oci"
            || input.repository.owner.trim() != "registry"
            || input.repository.clone_url.trim() != format!("oci://{image}")
        {
            return Err(ApiError::bad_request(
                "Container image projects require a matching OCI source record",
            ));
        }
        return input
            .source_strategy
            .as_ref()
            .expect("image strategy")
            .validate()
            .map_err(|e| ApiError::bad_request(e.to_string()));
    }
    if input.repository.provider != "github" {
        return Err(ApiError::bad_request(
            "Git projects require the GitHub provider",
        ));
    }
    let clone_url = url::Url::parse(input.repository.clone_url.trim())
        .map_err(|_| ApiError::bad_request("Repository clone URL is invalid"))?;
    let expected_path = format!(
        "/{}/{}.git",
        input.repository.owner.trim(),
        input.repository.name.trim()
    );
    if clone_url.scheme() != "https"
        || clone_url.host_str() != Some("github.com")
        || !clone_url.username().is_empty()
        || clone_url.password().is_some()
        || clone_url.query().is_some()
        || clone_url.fragment().is_some()
        || !clone_url.path().eq_ignore_ascii_case(&expected_path)
    {
        return Err(ApiError::bad_request(
            "Repository URL must be https://github.com/<owner>/<repository>.git",
        ));
    }
    if let Some(strategy) = &input.source_strategy {
        strategy
            .validate()
            .map_err(|e| ApiError::bad_request(e.to_string()))?;
    }
    Ok(())
}

async fn update_project(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<ProjectInput>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    validate_project_input(&input)?;
    validate_github_app_source(&state, &input).await?;
    let current =
        sqlx::query("SELECT repository_id,source_strategy_version,source_strategy_json FROM projects WHERE id=?")
            .bind(&id)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| ApiError::not_found("Project not found"))?;
    let current_version: i64 = current.get("source_strategy_version");
    let repository_id: String = current.get("repository_id");
    let strategy = input
        .source_strategy
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let strategy_changed = strategy != current.get::<Option<String>, _>("source_strategy_json");
    let version = if strategy_changed {
        current_version + 1
    } else {
        current_version
    };
    let now = Utc::now().to_rfc3339();
    let mut tx = state.db.begin().await?;
    sqlx::query("UPDATE projects SET name=?,slug=?,description=?,source_strategy_json=?,source_strategy_version=?,updated_at=? WHERE id=?")
        .bind(input.name.trim()).bind(&input.slug).bind(input.description.as_deref().unwrap_or("")).bind(&strategy).bind(version).bind(&now).bind(&id).execute(&mut *tx).await?;
    sqlx::query("UPDATE repositories SET provider=?,owner=?,name=?,clone_url=?,default_branch=?,private=?,integration_id=?,updated_at=? WHERE id=?")
        .bind(input.repository.provider.trim()).bind(input.repository.owner.trim()).bind(input.repository.name.trim()).bind(input.repository.clone_url.trim()).bind(input.repository.default_branch.as_deref().unwrap_or("main")).bind(input.repository.private.unwrap_or(false)).bind(&input.repository.integration_id).bind(&now).bind(&repository_id).execute(&mut *tx).await.map_err(repository_write_error)?;
    if strategy_changed && let Some(strategy) = strategy {
        sqlx::query("INSERT INTO project_config_versions(id,project_id,version,config_json,created_by,created_at) VALUES (?,?,?,?,?,?)").bind(Uuid::now_v7().to_string()).bind(&id).bind(version).bind(strategy).bind(&user.user_id).bind(&now).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "project.update",
        "project",
        Some(&id),
        "success",
        json!({"version":version,"strategy_changed":strategy_changed,"repository_id":repository_id}),
    )
    .await?;
    Ok(axum::Json(
        json!({"id":id,"source_strategy_version":version}),
    ))
}

async fn delete_project(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    let exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM projects WHERE id=?")
        .bind(&id)
        .fetch_one(&state.db)
        .await?;
    if exists == 0 {
        return Err(ApiError::not_found("Project not found"));
    }
    sqlx::query("UPDATE projects SET status='pending_deletion',updated_at=? WHERE id=?")
        .bind(Utc::now().to_rfc3339())
        .bind(&id)
        .execute(&state.db)
        .await?;
    let job_id = jobs::enqueue(
        &state,
        "project.cleanup",
        json!({"project_id":id}),
        &format!("project.cleanup:{id}"),
    )
    .await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "project.cleanup.request",
        "project",
        Some(&id),
        "success",
        json!({"job_id":job_id}),
    )
    .await?;
    Ok((StatusCode::ACCEPTED, axum::Json(json!({"job_id":job_id}))))
}

#[derive(Deserialize)]
struct EnvironmentInput {
    name: String,
    slug: String,
    branch_pattern: String,
    trigger_mode: Option<String>,
    auto_deploy: Option<bool>,
    approval_required: Option<bool>,
    preview_policy: Option<String>,
    health_path: Option<String>,
    readiness_timeout_seconds: Option<i64>,
    retention_count: Option<i64>,
    resource_limits: Option<Value>,
    docker_destination_id: Option<String>,
    runtime_engine: Option<String>,
    cluster_id: Option<String>,
    kubernetes_namespace: Option<String>,
}

async fn list_environments(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let rows=sqlx::query("SELECT e.id,e.project_id,p.name project_name,p.slug project_slug,p.source_strategy_json,(SELECT repo.provider FROM repositories repo WHERE repo.id=p.repository_id) repository_provider,e.name,e.slug,e.branch_pattern,e.trigger_mode,e.auto_deploy,e.approval_required,e.required_reviewers,p.group_id,e.preview_policy,e.health_path,e.readiness_timeout_seconds,e.retention_count,e.resource_limits_json,e.runtime_engine,e.docker_destination_id,d.name docker_destination_name,d.status docker_destination_status,e.cluster_id,c.name cluster_name,c.status cluster_status,c.ownership_class cluster_ownership_class,c.distribution cluster_distribution,e.kubernetes_namespace,e.created_at,e.updated_at,e.freeze_reason,e.freeze_until,cg.summary_json checkgate FROM environments e JOIN projects p ON p.id=e.project_id LEFT JOIN docker_destinations d ON d.id=e.docker_destination_id LEFT JOIN clusters c ON c.id=e.cluster_id LEFT JOIN environment_checkgate_links cg ON cg.environment_id=e.id WHERE e.project_id=? AND NOT EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=e.id) ORDER BY e.name").bind(id).fetch_all(&state.db).await?;
    Ok(axum::Json(
        json!({"items":rows.into_iter().map(environment_json).collect::<Vec<_>>()}),
    ))
}

async fn list_all_environments(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let rows = sqlx::query("SELECT e.id,e.project_id,p.name project_name,p.slug project_slug,p.source_strategy_json,(SELECT repo.provider FROM repositories repo WHERE repo.id=p.repository_id) repository_provider,e.name,e.slug,e.branch_pattern,e.trigger_mode,e.auto_deploy,e.approval_required,e.required_reviewers,p.group_id,e.preview_policy,e.health_path,e.readiness_timeout_seconds,e.retention_count,e.resource_limits_json,e.runtime_engine,e.docker_destination_id,d.name docker_destination_name,d.status docker_destination_status,e.cluster_id,c.name cluster_name,c.status cluster_status,c.ownership_class cluster_ownership_class,c.distribution cluster_distribution,e.kubernetes_namespace,e.created_at,e.updated_at,e.freeze_reason,e.freeze_until,cg.summary_json checkgate FROM environments e JOIN projects p ON p.id=e.project_id LEFT JOIN docker_destinations d ON d.id=e.docker_destination_id LEFT JOIN clusters c ON c.id=e.cluster_id LEFT JOIN environment_checkgate_links cg ON cg.environment_id=e.id WHERE p.status!='pending_deletion' AND NOT EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=e.id) ORDER BY p.name,e.name")
        .fetch_all(&state.db).await?;
    Ok(axum::Json(
        json!({"items":rows.into_iter().map(environment_json).collect::<Vec<_>>()}),
    ))
}

fn environment_json(r: sqlx::sqlite::SqliteRow) -> Value {
    let route_targets = r
        .try_get::<Option<String>, _>("source_strategy_json")
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<SourceStrategy>(&raw).ok())
        .map(|strategy| match strategy {
            SourceStrategy::Compose {
                routed_services, ..
            } => routed_services
                .into_iter()
                .map(|service| json!({"name":service.service,"port":service.port}))
                .collect::<Vec<_>>(),
            SourceStrategy::Image { runtime_port, .. }
            | SourceStrategy::Dockerfile { runtime_port, .. }
            | SourceStrategy::Command { runtime_port, .. } => {
                vec![json!({"name":"app","port":runtime_port})]
            }
        })
        .unwrap_or_default();
    let freeze_until = r.try_get::<Option<i64>, _>("freeze_until").ok().flatten();
    let freeze = r
        .try_get::<Option<String>, _>("freeze_reason")
        .ok()
        .flatten()
        .filter(|_| freeze_until.is_none_or(|until| until > Utc::now().timestamp()))
        .map(|reason| json!({"reason":reason,"until":freeze_until}));
    json!({"id":r.get::<String,_>("id"),"project_id":r.try_get::<String,_>("project_id").ok(),"project_name":r.try_get::<String,_>("project_name").ok(),"project_slug":r.try_get::<String,_>("project_slug").ok(),"repository_provider":r.try_get::<Option<String>,_>("repository_provider").ok().flatten(),"name":r.get::<String,_>("name"),"slug":r.get::<String,_>("slug"),"branch_pattern":r.get::<String,_>("branch_pattern"),"trigger_mode":r.get::<String,_>("trigger_mode"),"auto_deploy":r.get::<i64,_>("auto_deploy")!=0,"approval_required":r.get::<i64,_>("approval_required")!=0,"required_reviewers":r.try_get::<i64,_>("required_reviewers").unwrap_or_default(),"group_id":r.try_get::<Option<String>,_>("group_id").ok().flatten(),"preview_policy":r.get::<String,_>("preview_policy"),"health_path":r.get::<String,_>("health_path"),"readiness_timeout_seconds":r.get::<i64,_>("readiness_timeout_seconds"),"retention_count":r.get::<i64,_>("retention_count"),"resource_limits":serde_json::from_str::<Value>(r.get::<String,_>("resource_limits_json").as_str()).unwrap_or(json!({})),"runtime_engine":r.try_get::<String,_>("runtime_engine").unwrap_or_else(|_|"docker".into()),"docker_destination_id":r.try_get::<Option<String>,_>("docker_destination_id").ok().flatten(),"docker_destination_name":r.try_get::<Option<String>,_>("docker_destination_name").ok().flatten(),"docker_destination_status":r.try_get::<Option<String>,_>("docker_destination_status").ok().flatten(),"cluster_id":r.try_get::<Option<String>,_>("cluster_id").ok().flatten(),"cluster_name":r.try_get::<Option<String>,_>("cluster_name").ok().flatten(),"cluster_status":r.try_get::<Option<String>,_>("cluster_status").ok().flatten(),"cluster_ownership_class":r.try_get::<Option<String>,_>("cluster_ownership_class").ok().flatten(),"cluster_distribution":r.try_get::<Option<String>,_>("cluster_distribution").ok().flatten(),"kubernetes_namespace":r.try_get::<Option<String>,_>("kubernetes_namespace").ok().flatten(),"checkgate":checkgate::summary(&r),"freeze":freeze,"route_targets":route_targets,"created_at":r.get::<String,_>("created_at"),"updated_at":r.get::<String,_>("updated_at")})
}

async fn validate_docker_destination_reference(
    connection: &mut sqlx::SqliteConnection,
    id: Option<&str>,
) -> ApiResult<()> {
    let Some(id) = id.filter(|value| !value.is_empty()) else {
        return Ok(());
    };
    let exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM docker_destinations WHERE id=?")
        .bind(id)
        .fetch_one(&mut *connection)
        .await?;
    if exists == 0 {
        return Err(ApiError::bad_request("Docker destination does not exist"));
    }
    Ok(())
}

fn environment_runtime_engine(input: &EnvironmentInput) -> &str {
    input.runtime_engine.as_deref().unwrap_or("docker")
}

fn optional_nonempty(value: Option<String>) -> Option<String> {
    value
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty())
}

fn is_system_namespace(namespace: &str) -> bool {
    matches!(
        namespace,
        "default"
            | "kube-system"
            | "kube-public"
            | "kube-node-lease"
            | "deplj-system"
            | "deplj-system-acceptance"
    ) || namespace.starts_with("kube-")
}

fn validate_project_cluster_group(cluster: &str, group: Option<&str>) -> ApiResult<()> {
    if let Some(owner) = crate::bundled_runtimes::cluster_project(cluster)
        && group != Some(owner)
    {
        return Err(ApiError::conflict(
            "This k3s cluster is dedicated to a different project",
        ));
    }
    Ok(())
}

async fn validate_environment_placement_reference(
    connection: &mut sqlx::SqliteConnection,
    project_id: &str,
    input: &EnvironmentInput,
) -> ApiResult<()> {
    match environment_runtime_engine(input) {
        "docker" => {
            validate_docker_destination_reference(
                connection,
                input.docker_destination_id.as_deref(),
            )
            .await
        }
        "kubernetes" => {
            let cluster_id = input
                .cluster_id
                .as_deref()
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| ApiError::bad_request("Select a Kubernetes cluster"))?;
            if crate::bundled_runtimes::cluster_project(cluster_id).is_some() {
                let group = sqlx::query_scalar::<_, Option<String>>(
                    "SELECT group_id FROM projects WHERE id=?",
                )
                .bind(project_id)
                .fetch_one(&mut *connection)
                .await?;
                validate_project_cluster_group(cluster_id, group.as_deref())?;
            }
            let cluster = sqlx::query("SELECT status,ownership_class FROM clusters WHERE id=?")
                .bind(cluster_id)
                .fetch_optional(&mut *connection)
                .await?;
            let Some(cluster) = cluster else {
                return Err(ApiError::bad_request("Kubernetes cluster does not exist"));
            };
            match cluster.get::<String, _>("status").as_str() {
                "connected" => {}
                _ => {
                    return Err(ApiError::conflict(
                        "Test the selected Kubernetes cluster successfully before assigning it",
                    ));
                }
            }
            if cluster.get::<String, _>("ownership_class") == "managed" {
                let namespace = input
                    .kubernetes_namespace
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or_default();
                if !has_applied_namespace_grant(&mut *connection, cluster_id, namespace).await? {
                    return Err(ApiError::conflict(
                        "Review and apply the managed namespace grant before saving this placement",
                    ));
                }
            }
            Ok(())
        }
        _ => Err(ApiError::bad_request(
            "Runtime engine must be docker or kubernetes",
        )),
    }
}

fn validate_environment(i: &EnvironmentInput) -> ApiResult<()> {
    let name = i.name.trim();
    let branch = i.branch_pattern.trim();
    if name.is_empty()
        || name.len() > 128
        || !validate_slug(&i.slug)
        || !valid_environment_branch(branch)
    {
        return Err(ApiError::bad_request(
            "Environment name, slug, and branch pattern are invalid",
        ));
    }
    validate_docker_readiness(
        i.health_path.as_deref().unwrap_or("/health"),
        i.readiness_timeout_seconds.unwrap_or(120),
    )?;
    if !(1..=50).contains(&i.retention_count.unwrap_or(5)) {
        return Err(ApiError::bad_request(
            "Retention count must be between 1 and 50 releases",
        ));
    }
    if !matches!(
        i.trigger_mode.as_deref().unwrap_or("push"),
        "manual" | "push"
    ) {
        return Err(ApiError::bad_request("Trigger mode must be manual or push"));
    }
    if !matches!(
        i.preview_policy.as_deref().unwrap_or("candidate"),
        "candidate" | "disabled"
    ) {
        return Err(ApiError::bad_request(
            "Preview policy must be candidate or disabled",
        ));
    }
    match environment_runtime_engine(i) {
        "docker" => {
            if i.cluster_id
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
                || i.kubernetes_namespace
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
            {
                return Err(ApiError::bad_request(
                    "Docker environments cannot also select a Kubernetes cluster or namespace",
                ));
            }
        }
        "kubernetes" => {
            if i.docker_destination_id
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
            {
                return Err(ApiError::bad_request(
                    "Kubernetes environments cannot also select a Docker destination",
                ));
            }
            let namespace = i
                .kubernetes_namespace
                .as_deref()
                .map(str::trim)
                .unwrap_or_default();
            if !validate_slug(namespace) || is_system_namespace(namespace) {
                return Err(ApiError::bad_request(
                    "Kubernetes placement requires a dedicated non-system namespace",
                ));
            }
            if i.cluster_id
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
            {
                return Err(ApiError::bad_request("Select a Kubernetes cluster"));
            }
        }
        _ => {
            return Err(ApiError::bad_request(
                "Runtime engine must be docker or kubernetes",
            ));
        }
    }
    Ok(())
}

fn valid_environment_branch(branch: &str) -> bool {
    !branch.is_empty() && branch.len() <= 256 && !branch.chars().any(char::is_control)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EnvironmentBranchInput {
    branch_pattern: String,
}

async fn update_environment_branch(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<EnvironmentBranchInput>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    require_regular_environment(&state, &id).await?;
    let branch = input.branch_pattern.trim();
    if !valid_environment_branch(branch) {
        return Err(ApiError::bad_request(
            "Enter a branch name up to 256 characters",
        ));
    }
    let changed = sqlx::query("UPDATE environments SET branch_pattern=?,updated_at=? WHERE id=? AND EXISTS(SELECT 1 FROM projects p WHERE p.id=environments.project_id AND p.status!='pending_deletion')")
        .bind(branch).bind(Utc::now().to_rfc3339()).bind(&id).execute(&state.db).await?;
    if changed.rows_affected() == 0 {
        return Err(ApiError::not_found("Environment not found"));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "environment.branch.update",
        "environment",
        Some(&id),
        "success",
        json!({ "branch_pattern":branch }),
    )
    .await?;
    Ok(axum::Json(json!({ "id": id, "branch_pattern": branch })))
}

fn validate_docker_readiness(health_path: &str, timeout: i64) -> ApiResult<()> {
    if health_path.len() > 2048
        || !health_path.starts_with('/')
        || health_path.starts_with("//")
        || health_path.contains('#')
        || health_path.chars().any(char::is_control)
    {
        return Err(ApiError::bad_request(
            "Health path must be a bounded absolute HTTP path",
        ));
    }
    if !(1..=900).contains(&timeout) {
        return Err(ApiError::bad_request(
            "Readiness timeout must be between 1 and 900 seconds",
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
struct DockerReadinessInput {
    health_path: String,
    readiness_timeout_seconds: i64,
}

async fn resolve_docker_branch_head(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, true).await?;
    if state.config.demo_mode {
        return Err(ApiError::forbidden(
            "Branch lookup requires a real workspace",
        ));
    }
    let (branch, clone_url, integration): (String, String, Option<String>) = sqlx::query_as(
        "SELECT e.branch_pattern,r.clone_url,r.integration_id FROM environments e
         JOIN projects p ON p.id=e.project_id JOIN repositories r ON r.id=p.repository_id
         WHERE e.id=? AND e.runtime_engine='docker' AND p.status!='pending_deletion'
         AND r.provider='github'",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("GitHub Docker environment not found"))?;
    let url =
        url::Url::parse(&clone_url).map_err(|_| ApiError::bad_request("Invalid repository URL"))?;
    if url.scheme() != "https"
        || url.host_str() != Some("github.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(ApiError::bad_request(
            "Branch lookup requires a GitHub HTTPS repository",
        ));
    }
    let branch = branch.strip_prefix("refs/heads/").unwrap_or(&branch);
    if branch.is_empty()
        || branch
            .chars()
            .any(|c| c.is_control() || matches!(c, '*' | '?' | '[' | ' '))
    {
        return Err(ApiError::bad_request(
            "Set an exact branch name on the environment",
        ));
    }
    let reference = format!("refs/heads/{branch}");
    let lookup_error = || {
        ApiError::conflict(
            "Could not find the configured branch. Check the branch name and GitHub connection.",
        )
    };
    let (mut env, _redactions) =
        crate::runtime::git_auth_for_integration(&state, integration.as_deref(), &clone_url)
            .await
            .map_err(|_| lookup_error())?;
    env.insert("GIT_TERMINAL_PROMPT".into(), "0".into());
    let args = [
        "-c",
        "http.followRedirects=false",
        "ls-remote",
        "--refs",
        "--exit-code",
        "--",
        &clone_url,
        &reference,
    ]
    .map(str::to_owned);
    let output = crate::adapters::run_safe(
        "git",
        &args,
        &state.config.data_dir,
        &env,
        std::time::Duration::from_secs(15),
    )
    .await
    .map_err(|_| lookup_error())?;
    let sha = output
        .success
        .then(|| output.stdout.trim_end().split_once('\t'))
        .flatten()
        .filter(|(sha, observed_ref)| {
            *observed_ref == reference
                && matches!(sha.len(), 40 | 64)
                && sha.bytes().all(|c| c.is_ascii_hexdigit())
        })
        .map(|(sha, _)| sha)
        .ok_or_else(lookup_error)?;
    Ok(axum::Json(json!({"commit_sha":sha})))
}

async fn update_docker_readiness(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<DockerReadinessInput>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    require_regular_environment(&state, &id).await?;
    let path = input.health_path.trim();
    let timeout = input.readiness_timeout_seconds;
    validate_docker_readiness(path, timeout)?;
    let changed = sqlx::query("UPDATE environments SET health_path=?,readiness_timeout_seconds=?,updated_at=? WHERE id=? AND runtime_engine='docker' AND EXISTS(SELECT 1 FROM projects p WHERE p.id=environments.project_id AND p.status!='pending_deletion')")
        .bind(path).bind(timeout).bind(Utc::now().to_rfc3339()).bind(&id).execute(&state.db).await?;
    if changed.rows_affected() == 0 {
        return Err(ApiError::not_found("Docker environment not found"));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "environment.readiness.update",
        "environment",
        Some(&id),
        "success",
        json!({"readiness_timeout_seconds":timeout}),
    )
    .await?;
    Ok(axum::Json(
        json!({"id":id,"health_path":path,"readiness_timeout_seconds":timeout}),
    ))
}

async fn create_environment(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    axum::Json(i): axum::Json<EnvironmentInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    let runtime_engine = environment_runtime_engine(&i).to_owned();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let id = insert_environment(&mut tx, &project_id, i).await?;
    tx.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "environment.create",
        "environment",
        Some(&id),
        "success",
        json!({"project_id":project_id,"runtime_engine":runtime_engine}),
    )
    .await?;
    Ok((StatusCode::CREATED, axum::Json(json!({"id":id}))))
}

async fn insert_environment(
    connection: &mut sqlx::SqliteConnection,
    project_id: &str,
    i: EnvironmentInput,
) -> ApiResult<String> {
    if let Some(limits) = &i.resource_limits {
        crate::runtime::validate_resource_limits(limits)
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
    }
    validate_environment(&i)?;
    validate_environment_placement_reference(connection, project_id, &i).await?;
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let runtime_engine = environment_runtime_engine(&i).to_owned();
    let docker_destination_id = optional_nonempty(i.docker_destination_id);
    let cluster_id = optional_nonempty(i.cluster_id);
    let kubernetes_namespace = optional_nonempty(i.kubernetes_namespace);
    sqlx::query("INSERT INTO environments(id,project_id,name,slug,branch_pattern,trigger_mode,auto_deploy,approval_required,preview_policy,health_path,readiness_timeout_seconds,retention_count,resource_limits_json,runtime_engine,docker_destination_id,cluster_id,kubernetes_namespace,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(&id).bind(project_id).bind(i.name.trim()).bind(&i.slug).bind(i.branch_pattern.trim()).bind(i.trigger_mode.as_deref().unwrap_or("push")).bind(i.auto_deploy.unwrap_or(false)).bind(i.approval_required.unwrap_or(true)).bind(i.preview_policy.as_deref().unwrap_or("candidate")).bind(i.health_path.as_deref().unwrap_or("/health")).bind(i.readiness_timeout_seconds.unwrap_or(120)).bind(i.retention_count.unwrap_or(5)).bind(i.resource_limits.unwrap_or(json!({})).to_string()).bind(&runtime_engine).bind(docker_destination_id).bind(cluster_id).bind(kubernetes_namespace).bind(&now).bind(&now).execute(connection).await?;
    Ok(id)
}

#[derive(Deserialize)]
struct DeploymentFreezeInput {
    reason: Option<String>,
    hours: Option<u16>,
}

async fn update_deployment_freeze(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<DeploymentFreezeInput>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    require_regular_environment(&state, &id).await?;
    let reason = input.reason.as_deref().map(str::trim);
    if reason.is_some_and(|text| {
        text.is_empty() || text.chars().count() > 200 || text.chars().any(char::is_control)
    }) || input
        .hours
        .is_some_and(|hours| reason.is_none() || !(1..=720).contains(&hours))
    {
        return Err(ApiError::bad_request(
            "Enter a reason up to 200 characters and an optional duration of 1–720 hours",
        ));
    }
    let now = Utc::now();
    let until = input
        .hours
        .map(|hours| now.timestamp() + i64::from(hours) * 3600);
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let changed = sqlx::query(
        "UPDATE environments SET freeze_reason=?,freeze_until=?,updated_at=? WHERE id=?",
    )
    .bind(reason)
    .bind(until)
    .bind(now.to_rfc3339())
    .bind(&id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found("Environment not found"));
    }
    audit(
        &mut *tx,
        "user",
        Some(&user.user_id),
        "environment.freeze.update",
        "environment",
        Some(&id),
        "success",
        json!({"reason":reason,"until":until}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn update_environment(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(i): axum::Json<EnvironmentInput>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    require_regular_environment(&state, &id).await?;
    if let Some(limits) = &i.resource_limits {
        crate::runtime::validate_resource_limits(limits)
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
    }
    validate_environment(&i)?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let project_id: String = sqlx::query_scalar("SELECT project_id FROM environments WHERE id=?")
        .bind(&id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::not_found("Environment not found"))?;
    validate_environment_placement_reference(&mut tx, &project_id, &i).await?;
    let now = Utc::now().to_rfc3339();
    let runtime_engine = environment_runtime_engine(&i).to_owned();
    let docker_destination_id = optional_nonempty(i.docker_destination_id);
    let cluster_id = optional_nonempty(i.cluster_id);
    let kubernetes_namespace = optional_nonempty(i.kubernetes_namespace);
    let changed=sqlx::query("UPDATE environments SET name=?,slug=?,branch_pattern=?,trigger_mode=?,auto_deploy=?,approval_required=?,preview_policy=?,health_path=?,readiness_timeout_seconds=?,retention_count=?,resource_limits_json=?,runtime_engine=?,docker_destination_id=?,cluster_id=?,kubernetes_namespace=?,updated_at=? WHERE id=?")
        .bind(i.name.trim()).bind(&i.slug).bind(i.branch_pattern.trim()).bind(i.trigger_mode.as_deref().unwrap_or("push")).bind(i.auto_deploy.unwrap_or(false)).bind(i.approval_required.unwrap_or(true)).bind(i.preview_policy.as_deref().unwrap_or("candidate")).bind(i.health_path.as_deref().unwrap_or("/health")).bind(i.readiness_timeout_seconds.unwrap_or(120)).bind(i.retention_count.unwrap_or(5)).bind(i.resource_limits.unwrap_or(json!({})).to_string()).bind(&runtime_engine).bind(docker_destination_id).bind(cluster_id).bind(kubernetes_namespace).bind(&now).bind(&id).execute(&mut *tx).await?.rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found("Environment not found"));
    }
    tx.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "environment.update",
        "environment",
        Some(&id),
        "success",
        json!({"runtime_engine":runtime_engine}),
    )
    .await?;
    Ok(axum::Json(json!({"id":id})))
}

#[derive(Deserialize)]
struct ReleaseInput {
    environment_id: String,
    commit_sha: String,
    ref_name: Option<String>,
    actor: Option<String>,
    trigger_kind: Option<String>,
}
async fn create_release(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    axum::Json(i): axum::Json<ReleaseInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    require_regular_environment(&state, &i.environment_id).await?;
    validate_sha(&i.commit_sha)?;
    let row = sqlx::query("SELECT p.source_strategy_version,p.source_strategy_json,e.runtime_engine,e.docker_destination_id,d.status docker_destination_status FROM projects p JOIN environments e ON e.project_id=p.id LEFT JOIN docker_destinations d ON d.id=e.docker_destination_id WHERE p.id=? AND e.id=?")
            .bind(&project_id).bind(&i.environment_id)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| ApiError::not_found("Project or environment not found"))?;
    if row.get::<String, _>("runtime_engine") == "kubernetes" {
        return Err(ApiError::conflict(
            "This environment deploys through a reviewed Kubernetes application plan, not the Docker release pipeline",
        ));
    }
    let version: i64 = row.get("source_strategy_version");
    let snapshot: Option<String> = row.get("source_strategy_json");
    if snapshot.is_none() {
        return Err(ApiError::conflict(
            "Select and validate a source strategy first",
        ));
    }
    let snapshot = snapshot.expect("validated source strategy");
    let docker_destination_id: Option<String> = row.get("docker_destination_id");
    if docker_destination_id.is_some()
        && row
            .get::<Option<String>, _>("docker_destination_status")
            .as_deref()
            != Some("connected")
    {
        return Err(ApiError::conflict(
            "Test the selected Docker destination successfully before creating a release",
        ));
    }
    let strategy: SourceStrategy = serde_json::from_str(&snapshot)
        .map_err(|_| ApiError::conflict("The saved source strategy is invalid"))?;
    if let SourceStrategy::Image { image, .. } = &strategy
        && image_digest(image) != Some(i.commit_sha.to_ascii_lowercase().as_str())
    {
        return Err(ApiError::bad_request(
            "The release revision must match the OCI image sha256 digest",
        ));
    }
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let branch = i
        .ref_name
        .as_deref()
        .filter(|name| !name.is_empty() && *name != "manual");
    let secret_snapshot = secret_snapshot(&state, &i.environment_id, branch).await?;
    let result=sqlx::query("INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,secret_names_json,docker_destination_id,created_at,updated_at,requested_by) VALUES (?,?,?,?,?,?,?,'queued',?,?,?,?,?,?,?)")
        .bind(&id).bind(&project_id).bind(&i.environment_id).bind(i.commit_sha.to_ascii_lowercase()).bind(i.ref_name.as_deref().unwrap_or("manual")).bind(i.actor.as_deref().unwrap_or(&user.username)).bind(i.trigger_kind.as_deref().unwrap_or("manual")).bind(version).bind(snapshot).bind(secret_snapshot).bind(docker_destination_id).bind(&now).bind(&now).bind(&user.user_id).execute(&state.db).await;
    if let Err(error) = result {
        if error.to_string().contains("UNIQUE") {
            return Err(ApiError::conflict(
                "This commit and configuration already have a release",
            ));
        }
        return Err(error.into());
    }
    sqlx::query("INSERT INTO release_events(release_id,to_status,message,created_at) VALUES (?,'queued','Release queued',?)").bind(&id).bind(&now).execute(&state.db).await?;
    let job_id = jobs::enqueue(
        &state,
        "release.pipeline",
        json!({"release_id":id}),
        &format!("release.pipeline:{id}"),
    )
    .await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "release.create",
        "release",
        Some(&id),
        "success",
        json!({"job_id":job_id}),
    )
    .await?;
    Ok((
        StatusCode::ACCEPTED,
        axum::Json(json!({"id":id,"job_id":job_id})),
    ))
}

async fn secret_snapshot(
    state: &AppState,
    environment_id: &str,
    branch: Option<&str>,
) -> ApiResult<String> {
    let rows = effective_variable_rows(&state.db, environment_id, branch).await?;
    let snapshot = rows
        .into_iter()
        .map(|row| {
            json!({
                "secret_id":row.get::<String,_>("secret_id"),
                "runtime_name":row.get::<String,_>("runtime_name"),
                "use_at_build":row.get::<i64,_>("use_at_build"),
            })
        })
        .collect::<Vec<_>>();
    serde_json::to_string(&snapshot).map_err(|error| anyhow::Error::from(error).into())
}

fn validate_sha(v: &str) -> ApiResult<()> {
    if (v.len() == 40 || v.len() == 64) && v.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(ApiError::bad_request(
            "A full hexadecimal commit SHA is required",
        ))
    }
}

async fn list_releases(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let rows=sqlx::query("SELECT r.id,r.commit_sha,r.ref_name,r.actor,r.trigger_kind,r.status,r.created_at,r.started_at,r.finished_at,e.name environment_name,e.slug environment_slug FROM releases r JOIN environments e ON e.id=r.environment_id WHERE r.project_id=? ORDER BY r.created_at DESC").bind(project_id).fetch_all(&state.db).await?;
    Ok(axum::Json(
        json!({"items":rows.into_iter().map(release_json).collect::<Vec<_>>()}),
    ))
}

fn release_json(r: sqlx::sqlite::SqliteRow) -> Value {
    json!({"id":r.get::<String,_>("id"),"commit_sha":r.get::<String,_>("commit_sha"),"ref_name":r.get::<String,_>("ref_name"),"actor":r.get::<String,_>("actor"),"trigger_kind":r.get::<String,_>("trigger_kind"),"status":r.get::<String,_>("status"),"error_category":r.try_get::<Option<String>,_>("error_category").ok().flatten(),"error_message":r.try_get::<Option<String>,_>("error_message").ok().flatten(),"created_at":r.get::<String,_>("created_at"),"started_at":r.try_get::<Option<String>,_>("started_at").ok().flatten(),"finished_at":r.try_get::<Option<String>,_>("finished_at").ok().flatten(),"environment_name":r.try_get::<String,_>("environment_name").ok(),"environment_slug":r.try_get::<String,_>("environment_slug").ok()})
}

async fn get_release(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let row=sqlx::query("SELECT r.config_snapshot_json,r.id,r.commit_sha,r.ref_name,r.actor,r.trigger_kind,r.status,r.error_category,r.error_message,r.created_at,r.started_at,r.finished_at,e.name environment_name,e.slug environment_slug,e.id environment_id,cg.summary_json checkgate,(SELECT summary_json FROM deployment_smoke_check_results smoke JOIN jobs j ON j.id=smoke.rollout_job_id WHERE smoke.release_id=r.id ORDER BY j.finished_at DESC,j.id DESC LIMIT 1) smoke_check,EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=r.environment_id) branch_preview FROM releases r JOIN environments e ON e.id=r.environment_id LEFT JOIN environment_checkgate_links cg ON cg.environment_id=e.id WHERE r.id=?").bind(&id).fetch_optional(&state.db).await?.ok_or_else(||ApiError::not_found("Release not found"))?;
    let branch_preview: bool = row.get("branch_preview");
    let link = checkgate::summary(&row);
    let environment_id: String = row.get("environment_id");
    let smoke_check = crate::deployment_smoke::summary(&row);
    let image_source = matches!(
        serde_json::from_str::<SourceStrategy>(row.get("config_snapshot_json")),
        Ok(SourceStrategy::Image { .. })
    );
    let mut release = release_json(row);
    release["image_source"] = json!(image_source);
    release["smoke_check"] = json!(smoke_check);
    release["environment_id"] = json!(environment_id);
    release["checkgate"] = json!(link);
    release["branch_preview"] = json!(branch_preview);
    let review: Option<(i64, i64, Option<String>, bool, bool)> = sqlx::query_as(
        "SELECT required_reviewers,approval_count,group_id,approval_expired,approval_rejected FROM docker_review_decisions WHERE release_id=?",
    ).bind(&id).fetch_optional(&state.db).await?;
    if let Some((required, count, group, expired, rejected)) = review {
        release["approval_rejected"] = json!(rejected);
        release["approval_expired"] = json!(expired);
        release["required_reviewers"] = json!(required);
        release["approval_count"] = json!(count);
        release["group_id"] = json!(group);
    }
    let events=sqlx::query("SELECT id,from_status,to_status,message,metadata_json,created_at FROM release_events WHERE release_id=? ORDER BY id").bind(&id).fetch_all(&state.db).await?.into_iter().map(|x|json!({"id":x.get::<i64,_>("id"),"from_status":x.get::<Option<String>,_>("from_status"),"to_status":x.get::<String,_>("to_status"),"message":x.get::<String,_>("message"),"metadata":serde_json::from_str::<Value>(&x.get::<String,_>("metadata_json")).unwrap_or(json!({})),"created_at":x.get::<String,_>("created_at")})).collect::<Vec<_>>();
    let jobs=sqlx::query("SELECT id,job_type,status,attempts,max_attempts,next_retry_at,error_category,error_message,created_at,updated_at,finished_at FROM jobs WHERE json_extract(payload_json,'$.release_id')=? ORDER BY created_at")
        .bind(&id).fetch_all(&state.db).await?.into_iter().map(|x|json!({"id":x.get::<String,_>("id"),"job_type":x.get::<String,_>("job_type"),"status":x.get::<String,_>("status"),"attempts":x.get::<i64,_>("attempts"),"max_attempts":x.get::<i64,_>("max_attempts"),"next_retry_at":x.get::<Option<String>,_>("next_retry_at"),"error_category":x.get::<Option<String>,_>("error_category"),"error_message":x.get::<Option<String>,_>("error_message"),"created_at":x.get::<String,_>("created_at"),"updated_at":x.get::<String,_>("updated_at"),"finished_at":x.get::<Option<String>,_>("finished_at")})).collect::<Vec<_>>();
    let job_events=sqlx::query("SELECT je.id,je.job_id,j.job_type,je.level,je.event_type,je.message,je.metadata_json,je.created_at FROM jobs j JOIN job_events je ON je.job_id=j.id WHERE json_extract(j.payload_json,'$.release_id')=? ORDER BY je.id")
        .bind(&id).fetch_all(&state.db).await?.into_iter().map(|x|{
            let job_type=x.get::<String,_>("job_type");
            let created_at=x.get::<String,_>("created_at");
            json!({"id":x.get::<i64,_>("id"),"job_id":x.get::<String,_>("job_id"),"job_type":job_type,"stage":release_stage_for_event(&job_type,&created_at,&events),"level":x.get::<String,_>("level"),"event_type":x.get::<String,_>("event_type"),"message":x.get::<String,_>("message"),"metadata":serde_json::from_str::<Value>(&x.get::<String,_>("metadata_json")).unwrap_or(json!({})),"created_at":created_at})
        }).collect::<Vec<_>>();
    let pipeline = build_release_pipeline(&release, &events, &jobs);
    Ok(axum::Json(
        json!({"release":release,"events":events,"jobs":jobs,"job_events":job_events,"pipeline":pipeline}),
    ))
}

fn release_stage_for_event(job_type: &str, created_at: &str, events: &[Value]) -> &'static str {
    if job_type == "release.promote" || job_type == "release.rollback" {
        return "promote";
    }
    let status = events
        .iter()
        .filter(|event| {
            event["created_at"]
                .as_str()
                .is_some_and(|time| time <= created_at)
        })
        .filter_map(|event| event["to_status"].as_str())
        .rfind(|status| {
            matches!(
                *status,
                "fetching"
                    | "validating"
                    | "building"
                    | "built"
                    | "staging"
                    | "verifying"
                    | "ready"
                    | "promoting"
                    | "active"
                    | "retired"
                    | "rolled_back"
            )
        });
    match status {
        Some("validating") => "validate",
        Some("building" | "built") => "build",
        Some("staging") => "stage",
        Some("verifying" | "ready") => "verify",
        Some("promoting" | "active" | "retired" | "rolled_back") => "promote",
        _ => "source",
    }
}

fn build_release_pipeline(release: &Value, events: &[Value], jobs: &[Value]) -> Value {
    let definitions = [
        ("source", "Source", "fetching", "validating"),
        ("validate", "Validate", "validating", "building"),
        ("build", "Build", "building", "built"),
        ("stage", "Stage", "staging", "verifying"),
        ("verify", "Verify", "verifying", "ready"),
        ("promote", "Promote", "promoting", "active"),
    ];
    let terminal = release["status"].as_str().unwrap_or("queued");
    let latest_started = definitions
        .iter()
        .enumerate()
        .filter(|(_, (_, _, start, _))| events.iter().any(|event| event["to_status"] == **start))
        .map(|(index, _)| index)
        .next_back();
    let pipeline_job = jobs
        .iter()
        .find(|job| job["job_type"] == "release.pipeline");
    let stages = definitions
        .iter()
        .enumerate()
        .map(|(index, (id, label, start_status, success_status))| {
            let stage_job = if *id == "promote" {
                jobs.iter().rev().find(|job| {
                    matches!(
                        job["job_type"].as_str(),
                        Some("release.promote" | "release.rollback")
                    )
                })
            } else {
                pipeline_job
            };
            let started_at = events.iter().find(|event| event["to_status"] == *start_status).and_then(|event| event["created_at"].as_str());
            let finished_at = events.iter().find(|event| event["to_status"] == *success_status).and_then(|event| event["created_at"].as_str());
            let job_status = stage_job.and_then(|job| job["status"].as_str());
            let state = if finished_at.is_some() {
                "succeeded"
            } else if started_at.is_some() {
                if latest_started == Some(index) && (terminal == "failed" || job_status == Some("failed")) { "failed" }
                else if latest_started == Some(index) && (terminal == "canceled" || job_status == Some("canceled")) { "canceled" }
                else { "running" }
            } else if matches!(terminal, "failed" | "canceled" | "superseded") && latest_started.is_some_and(|latest| index > latest) {
                "skipped"
            } else {
                "queued"
            };
            let running_finished = (state == "running").then(|| Utc::now().to_rfc3339());
            let inferred_finished = if matches!(state, "failed" | "canceled") {
                stage_job
                    .and_then(|job| job["finished_at"].as_str())
                    .or_else(|| release["finished_at"].as_str())
            } else {
                running_finished.as_deref()
            };
            let effective_finished = finished_at.or(inferred_finished);
            let duration_ms = stage_duration_ms(started_at, effective_finished);
            json!({
                "id":id,"label":label,"state":state,"started_at":started_at,"finished_at":effective_finished,"duration_ms":duration_ms,
                "job_status":job_status,
                "attempt":stage_job.and_then(|job|job["attempts"].as_i64()).unwrap_or(0),
                "max_attempts":stage_job.and_then(|job|job["max_attempts"].as_i64()).unwrap_or(0),
                "next_retry_at":stage_job.and_then(|job|job["next_retry_at"].as_str()),
                "failure":(state == "failed").then(||json!({
                    "category":stage_job.and_then(|job|job["error_category"].as_str()).or_else(||release["error_category"].as_str()),
                    "message":stage_job.and_then(|job|job["error_message"].as_str()).or_else(||release["error_message"].as_str())
                })),
                "next_action":if state == "failed" && *id == "promote" { "Keep the current route unchanged. Resolve the ingress or health failure before retrying promotion." } else if state == "failed" { "Correct this stage's failure, then create a release for the corrected immutable revision." } else { "" }
            })
        })
        .collect::<Vec<_>>();
    let active_stage = stages
        .iter()
        .find(|stage| {
            matches!(
                stage["state"].as_str(),
                Some("running" | "failed" | "canceled")
            )
        })
        .and_then(|stage| stage["id"].as_str());
    let pipeline_status = if stages.iter().any(|stage| stage["state"] == "failed") {
        "failed"
    } else if stages.iter().any(|stage| stage["state"] == "canceled") {
        "canceled"
    } else {
        terminal
    };
    json!({"stages":stages,"active_stage":active_stage,"status":pipeline_status})
}

fn stage_duration_ms(started_at: Option<&str>, finished_at: Option<&str>) -> Option<i64> {
    let started = chrono::DateTime::parse_from_rfc3339(started_at?).ok()?;
    let finished = chrono::DateTime::parse_from_rfc3339(finished_at?).ok()?;
    Some((finished - started).num_milliseconds().max(0))
}

async fn promote_release(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let job = enqueue_promotion(&mut tx, &user, &id).await?;
    tx.commit().await?;
    jobs::announce_queued(&state, &job);
    Ok((StatusCode::ACCEPTED, axum::Json(json!({"job_id":job}))))
}

async fn enqueue_promotion(
    connection: &mut sqlx::SqliteConnection,
    user: &UserSession,
    id: &str,
) -> ApiResult<String> {
    let row = sqlx::query(
        "SELECT r.status, EXISTS(SELECT 1 FROM branch_previews WHERE environment_id=r.environment_id) is_preview
         FROM releases r WHERE r.id=?",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or_else(|| ApiError::not_found("Release not found"))?;
    if row.get::<bool, _>("is_preview") {
        return Err(ApiError::conflict(
            "Branch previews are managed by GitHub pushes and expiration",
        ));
    }
    if row.get::<String, _>("status") != "ready" {
        return Err(ApiError::conflict(
            "Only a healthy ready release can be promoted",
        ));
    }
    let (approved, expired, rejected, revision, review_required): (bool,bool,bool,i64,bool) = sqlx::query_as(
        "SELECT approval_count>=required_reviewers,approval_expired,approval_rejected,approval_revision,(expires_at IS NOT NULL OR required_reviewers>0)
         FROM docker_review_decisions WHERE release_id=?",
    ).bind(id).fetch_one(&mut *connection).await?;
    if rejected {
        return Err(ApiError::conflict(
            "Deployment was rejected. Request a fresh review.",
        ));
    }
    if expired {
        return Err(ApiError::conflict(
            "Deployment approval expired. Request a fresh review.",
        ));
    }
    if !approved {
        return Err(ApiError::conflict(
            "This release needs more deployment approvals",
        ));
    }
    let pending: Option<String> = sqlx::query_scalar(
        "SELECT id FROM jobs WHERE job_type='release.promote' AND json_extract(payload_json,'$.release_id')=?
         AND json_extract(payload_json,'$.manual')=1 AND (NOT ? OR json_extract(payload_json,'$.approval_revision')=?) AND status IN ('queued','running','retrying') AND cancellation_requested=0 LIMIT 1",
    ).bind(id).bind(review_required).bind(revision).fetch_optional(&mut *connection).await?;
    if let Some(job) = pending {
        return Ok(job);
    }
    let job = jobs::enqueue_on(
        connection,
        "release.promote",
        json!({"release_id":id,"manual":true,"approval_revision":revision}),
        &format!("release.promote:{id}:{}", Uuid::now_v7()),
    )
    .await?;
    audit(
        connection,
        "user",
        Some(&user.user_id),
        "release.promote",
        "release",
        Some(id),
        "success",
        json!({"job_id":job}),
    )
    .await?;
    Ok(job)
}

async fn rollback_release(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    require_regular_release(&state, &id).await?;
    let exists: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM deployments d JOIN releases r ON r.id=d.release_id
        WHERE r.id=? AND r.status IN ('retired','rolled_back') AND d.active=0",
    )
    .bind(&id)
    .fetch_one(&state.db)
    .await?;
    if exists == 0 {
        return Err(ApiError::conflict(
            "The release has no retained deployment to reactivate",
        ));
    }
    let job = jobs::enqueue(
        &state,
        "release.rollback",
        json!({"release_id":id}),
        &format!("release.rollback:{id}:{}", Utc::now().timestamp() / 30),
    )
    .await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "release.rollback",
        "release",
        Some(&id),
        "success",
        json!({"job_id":job,"warning":"Persistent data is not rolled back"}),
    )
    .await?;
    Ok((
        StatusCode::ACCEPTED,
        axum::Json(
            json!({"job_id":job,"warning":"Infrastructure rollback does not reverse database migrations or persistent data."}),
        ),
    ))
}

#[derive(Deserialize)]
struct SecretInput {
    scope_type: String,
    scope_id: Option<String>,
    name: String,
    value: String,
}
async fn list_secrets(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let scope = q.get("scope_id").cloned();
    let rows = if let Some(scope) = scope {
        sqlx::query("SELECT id,scope_type,scope_id,name,key_version,created_at,updated_at,last_used_at FROM secrets WHERE scope_id=? AND scope_type NOT IN ('environment_variable','project_variable','group_variable') ORDER BY name").bind(scope).fetch_all(&state.db).await?
    } else {
        sqlx::query("SELECT id,scope_type,scope_id,name,key_version,created_at,updated_at,last_used_at FROM secrets WHERE scope_type NOT IN ('environment_variable','project_variable','group_variable') ORDER BY scope_type,name").fetch_all(&state.db).await?
    };
    let items=rows.into_iter().map(|r|json!({"id":r.get::<String,_>("id"),"scope_type":r.get::<String,_>("scope_type"),"scope_id":r.get::<Option<String>,_>("scope_id"),"name":r.get::<String,_>("name"),"key_version":r.get::<i64,_>("key_version"),"created_at":r.get::<String,_>("created_at"),"updated_at":r.get::<String,_>("updated_at"),"last_used_at":r.get::<Option<String>,_>("last_used_at"),"value":"[stored]"})).collect::<Vec<_>>();
    Ok(axum::Json(json!({"items":items})))
}

async fn create_secret(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(i): axum::Json<SecretInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    if matches!(
        i.scope_type.as_str(),
        "environment_variable" | "project_variable" | "group_variable"
    ) {
        return Err(ApiError::bad_request(
            "Save deployment variables through their scope",
        ));
    }
    if i.name.trim().is_empty() || i.value.is_empty() {
        return Err(ApiError::bad_request("Secret name and value are required"));
    }
    let id = Uuid::now_v7().to_string();
    let (nonce, cipher) = state.vault.encrypt(i.value.as_bytes())?;
    let now = Utc::now().to_rfc3339();
    let changed = sqlx::query("INSERT INTO secrets(id,scope_type,scope_id,name,nonce,ciphertext,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?) ON CONFLICT(scope_type,scope_id,name) DO UPDATE SET nonce=excluded.nonce,ciphertext=excluded.ciphertext,updated_at=excluded.updated_at WHERE NOT EXISTS (SELECT 1 FROM clusters WHERE ownership_class='managed' AND kubeconfig_secret_id=secrets.id)")
        .bind(&id).bind(&i.scope_type).bind(&i.scope_id).bind(i.name.trim()).bind(nonce).bind(cipher).bind(&now).bind(&now).execute(&state.db).await?;
    if changed.rows_affected() != 1 {
        return Err(ApiError::conflict(
            "Rotate native credentials through the managed cluster",
        ));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "secret.store",
        "secret",
        Some(&id),
        "success",
        json!({"name":i.name,"scope_type":i.scope_type}),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        axum::Json(json!({"id":id,"name":i.name,"value":"[stored]"})),
    ))
}

async fn delete_secret(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let changed =
        sqlx::query("DELETE FROM secrets WHERE id=? AND scope_type NOT IN ('environment_variable','project_variable','group_variable') AND NOT EXISTS (SELECT 1 FROM clusters WHERE ownership_class='managed' AND kubeconfig_secret_id=secrets.id)")
            .bind(&id)
            .execute(&state.db)
            .await?
            .rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found("Secret not found"));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "secret.delete",
        "secret",
        Some(&id),
        "success",
        json!({}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct EnvironmentSecretInput {
    secret_id: String,
    runtime_name: String,
    #[serde(default)]
    use_at_build: bool,
}

fn valid_environment_name(value: &str) -> bool {
    let mut chars = value.chars();
    matches!(chars.next(), Some(first) if first == '_' || first.is_ascii_alphabetic())
        && chars.all(|character| character == '_' || character.is_ascii_alphanumeric())
        && value.len() <= 128
}

async fn effective_variable_rows<'e>(
    pool: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    environment_id: &str,
    release_branch: Option<&str>,
) -> Result<Vec<sqlx::sqlite::SqliteRow>, sqlx::Error> {
    sqlx::query(
        "WITH target AS (
            SELECT e.id, e.project_id, p.group_id,
                   CASE WHEN substr(COALESCE(?1, e.branch_pattern), 1, 11) = 'refs/heads/'
                        THEN substr(COALESCE(?1, e.branch_pattern), 12) ELSE COALESCE(?1, e.branch_pattern) END branch
            FROM environments e JOIN projects p ON p.id=e.project_id WHERE e.id=?2 AND e.runtime_engine='docker'
        ), candidates AS (
            SELECT l.secret_id, l.runtime_name, l.use_at_build, 'environment' origin, 5 priority
            FROM target t JOIN environment_secret_links l ON l.environment_id=t.id
            UNION ALL
            SELECT l.secret_id, l.runtime_name, l.use_at_build,
                   CASE WHEN l.project_id IS NULL THEN 'group' ELSE 'project' END ||
                   CASE WHEN l.branch='' THEN '_default' ELSE '_branch' END,
                   CASE WHEN l.branch='' THEN 0 ELSE 2 END +
                   CASE WHEN l.project_id IS NULL THEN 1 ELSE 2 END
            FROM target t JOIN deployment_variable_links l
              ON (l.project_id=t.project_id OR l.group_id=t.group_id) AND (l.branch='' OR l.branch=t.branch)
        ), ranked AS (
            SELECT *, ROW_NUMBER() OVER (PARTITION BY runtime_name ORDER BY priority DESC) rank
            FROM candidates
        )
        SELECT r.secret_id,r.runtime_name,r.use_at_build,r.origin,s.updated_at
        FROM ranked r JOIN secrets s ON s.id=r.secret_id WHERE r.rank=1 ORDER BY r.runtime_name",
    )
    .bind(release_branch)
    .bind(environment_id)
    .fetch_all(pool)
    .await
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum VariableScope {
    Project,
    ProjectGroup,
}

impl VariableScope {
    fn owner_ids(self, id: &str) -> (Option<&str>, Option<&str>) {
        match self {
            Self::Project => (Some(id), None),
            Self::ProjectGroup => (None, Some(id)),
        }
    }

    fn secret_scope(self) -> &'static str {
        match self {
            Self::Project => "project_variable",
            Self::ProjectGroup => "group_variable",
        }
    }

    async fn require_owner(self, db: &mut sqlx::SqliteConnection, id: &str) -> ApiResult<()> {
        let query = match self {
            Self::Project => "SELECT 1 FROM projects WHERE id=? AND status!='pending_deletion'",
            Self::ProjectGroup => "SELECT 1 FROM project_groups WHERE id=?",
        };
        let found = sqlx::query_scalar::<_, i64>(query)
            .bind(id)
            .fetch_optional(db)
            .await?;
        if found.is_none() {
            return Err(ApiError::not_found("Variable scope not found"));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct VariableBranch {
    #[serde(default)]
    branch: String,
}

impl VariableBranch {
    fn normalized(&self) -> ApiResult<&str> {
        let input = self.branch.trim();
        let branch = input.strip_prefix("refs/heads/").unwrap_or(input);
        if (branch.is_empty() && !input.is_empty())
            || branch.len() > 256
            || branch
                .chars()
                .any(|ch| ch.is_control() || ch.is_whitespace())
        {
            return Err(ApiError::bad_request("Enter a valid branch name"));
        }
        Ok(branch)
    }
}

async fn list_kubernetes_scope(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((scope, id)): Path<(VariableScope, String)>,
    Query(query): Query<VariableBranch>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let branch = query.normalized()?;
    let mut connection = state.db.acquire().await?;
    scope.require_owner(&mut connection, &id).await?;
    let (project_id, group_id) = scope.owner_ids(&id);
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT runtime_name,binding_json FROM kubernetes_variable_links
         WHERE (project_id=? OR group_id=?) AND branch=? ORDER BY runtime_name",
    )
    .bind(project_id)
    .bind(group_id)
    .bind(branch)
    .fetch_all(&mut *connection)
    .await?;
    let items = rows
        .into_iter()
        .map(|(name, binding)| {
            let binding = serde_json::from_str::<crate::kubernetes_variables::Binding>(&binding)?;
            Ok(json!({"runtime_name":name,"binding":binding}))
        })
        .collect::<Result<Vec<_>, serde_json::Error>>()
        .map_err(anyhow::Error::from)?;
    Ok(axum::Json(json!({"items":items})))
}

fn validate_kubernetes_scope_binding(
    runtime_name: &str,
    binding: &crate::kubernetes_variables::Binding,
) -> ApiResult<()> {
    if !valid_environment_name(runtime_name)
        || runtime_name.bytes().any(|byte| byte.is_ascii_lowercase())
    {
        return Err(ApiError::bad_request(
            "Use uppercase letters, digits and underscores for Kubernetes variable names",
        ));
    }
    match binding {
        crate::kubernetes_variables::Binding::Plain { value } => {
            if value.len() > 4096 || value.contains('\0') {
                return Err(ApiError::bad_request(
                    "Plain variables must be at most 4 KiB and contain no NUL bytes",
                ));
            }
        }
        crate::kubernetes_variables::Binding::Secret { secret, key } => {
            if secret.len() > 253 {
                return Err(ApiError::bad_request(
                    "Secret name must be a valid Kubernetes DNS name",
                ));
            }
            for label in secret.split('.') {
                validate_kubernetes_path_name(label, "Secret name", false)?;
            }
            if key.is_empty()
                || key.len() > 253
                || !key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
            {
                return Err(ApiError::bad_request("Enter a valid Kubernetes Secret key"));
            }
        }
    }
    Ok(())
}

async fn write_kubernetes_scope_binding(
    connection: &mut sqlx::SqliteConnection,
    owners: (Option<&str>, Option<&str>),
    branch: &str,
    runtime_name: &str,
    binding: &crate::kubernetes_variables::Binding,
    protect_secret_reference: bool,
) -> ApiResult<()> {
    let result = sqlx::query(
        "INSERT INTO kubernetes_variable_links(project_id,group_id,branch,runtime_name,binding_json)
         VALUES (?,?,?,?,?) ON CONFLICT DO UPDATE SET binding_json=excluded.binding_json
         WHERE NOT ? OR json_extract(kubernetes_variable_links.binding_json,'$.kind')='plain'",
    )
    .bind(owners.0).bind(owners.1).bind(branch).bind(runtime_name)
    .bind(serde_json::to_string(binding).map_err(anyhow::Error::from)?)
    .bind(protect_secret_reference)
    .execute(connection).await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::conflict(format!(
            "{runtime_name} is already a Kubernetes Secret reference"
        )));
    }
    Ok(())
}

async fn store_kubernetes_scope_variable(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((scope, id, runtime_name)): Path<(VariableScope, String, String)>,
    Query(query): Query<VariableBranch>,
    axum::Json(binding): axum::Json<crate::kubernetes_variables::Binding>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let branch = query.normalized()?;
    validate_kubernetes_scope_binding(&runtime_name, &binding)?;
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    scope.require_owner(&mut transaction, &id).await?;
    write_kubernetes_scope_binding(
        &mut transaction,
        scope.owner_ids(&id),
        branch,
        &runtime_name,
        &binding,
        false,
    )
    .await?;
    transaction.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "cluster.variable.store",
        scope.secret_scope(),
        Some(&id),
        "success",
        json!({"runtime_name":runtime_name,"branch":branch}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KubernetesScopeImport {
    items: Vec<KubernetesImportValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KubernetesImportValue {
    name: String,
    value: String,
}

async fn import_kubernetes_scope_variables(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((scope, id)): Path<(VariableScope, String)>,
    Query(query): Query<VariableBranch>,
    axum::Json(input): axum::Json<KubernetesScopeImport>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    let branch = query.normalized()?;
    let count = input.items.len();
    if !(1..=64).contains(&count) {
        return Err(ApiError::bad_request(
            "Import between 1 and 64 variables at a time",
        ));
    }
    let mut names = std::collections::HashSet::with_capacity(count);
    let mut bindings = Vec::with_capacity(count);
    for KubernetesImportValue { name, value } in input.items {
        let binding = crate::kubernetes_variables::Binding::Plain { value };
        validate_kubernetes_scope_binding(&name, &binding)?;
        if !names.insert(name.clone()) {
            return Err(ApiError::bad_request(format!("Import repeats {name}")));
        }
        bindings.push((name, binding));
    }
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    scope.require_owner(&mut transaction, &id).await?;
    let owners = scope.owner_ids(&id);
    for (name, binding) in &bindings {
        write_kubernetes_scope_binding(&mut transaction, owners, branch, name, binding, true)
            .await?;
    }
    transaction.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "cluster.variable.import",
        scope.secret_scope(),
        Some(&id),
        "success",
        json!({"count":count,"branch":branch}),
    )
    .await?;
    Ok(axum::Json(json!({"count":count})))
}

async fn remove_kubernetes_scope_variable(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((scope, id, runtime_name)): Path<(VariableScope, String, String)>,
    Query(query): Query<VariableBranch>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let branch = query.normalized()?;
    let (project_id, group_id) = scope.owner_ids(&id);
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    scope.require_owner(&mut transaction, &id).await?;
    let result = sqlx::query(
        "DELETE FROM kubernetes_variable_links WHERE (project_id=? OR group_id=?) AND branch=? AND runtime_name=?",
    )
    .bind(project_id).bind(group_id).bind(branch).bind(&runtime_name)
    .execute(&mut *transaction).await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("Variable not found"));
    }
    transaction.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "cluster.variable.remove",
        scope.secret_scope(),
        Some(&id),
        "success",
        json!({"runtime_name":runtime_name,"branch":branch}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_scoped_variables(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((scope, id)): Path<(VariableScope, String)>,
    Query(query): Query<VariableBranch>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let branch = query.normalized()?;
    let mut connection = state.db.acquire().await?;
    scope.require_owner(&mut connection, &id).await?;
    let (project_id, group_id) = scope.owner_ids(&id);
    let rows = sqlx::query(
        "SELECT l.runtime_name,l.use_at_build,s.updated_at
         FROM deployment_variable_links l JOIN secrets s ON s.id=l.secret_id
         WHERE (l.project_id=? OR l.group_id=?) AND l.branch=? ORDER BY l.runtime_name",
    )
    .bind(project_id)
    .bind(group_id)
    .bind(branch)
    .fetch_all(&mut *connection)
    .await?;
    let items = rows
        .into_iter()
        .map(|row| variable_summary(&row))
        .collect::<Vec<_>>();
    Ok(axum::Json(json!({"items": items})))
}

fn variable_summary(row: &sqlx::sqlite::SqliteRow) -> Value {
    json!({
        "runtime_name": row.get::<String, _>("runtime_name"),
        "use_at_build": row.get::<i64, _>("use_at_build") != 0,
        "updated_at": row.get::<String, _>("updated_at"),
    })
}

async fn store_scoped_variable(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((scope, id, runtime_name)): Path<(VariableScope, String, String)>,
    Query(query): Query<VariableBranch>,
    axum::Json(input): axum::Json<EnvironmentVariableInput>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let branch = query.normalized()?;
    let use_at_build = input.use_at_build;
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    scope.require_owner(&mut transaction, &id).await?;
    write_scoped_variable(
        &state.vault,
        &mut transaction,
        scope,
        &id,
        branch,
        &runtime_name,
        input,
    )
    .await?;
    transaction.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "deployment.variable.store",
        scope.secret_scope(),
        Some(&id),
        "success",
        json!({"runtime_name":runtime_name,"branch":branch,"use_at_build":use_at_build}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn import_scoped_variables(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((scope, id)): Path<(VariableScope, String)>,
    Query(query): Query<VariableBranch>,
    axum::Json(input): axum::Json<EnvironmentVariableImport>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    let branch = query.normalized()?;
    let count = input.items.len();
    save_scoped_variable_import(&state.db, &state.vault, scope, &id, branch, input.items).await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "deployment.variables.import",
        scope.secret_scope(),
        Some(&id),
        "success",
        json!({"branch":branch,"count":count}),
    )
    .await?;
    Ok(axum::Json(json!({"count":count})))
}

async fn save_scoped_variable_import(
    db: &SqlitePool,
    vault: &SecretVault,
    scope: VariableScope,
    id: &str,
    branch: &str,
    items: Vec<NamedEnvironmentVariable>,
) -> ApiResult<()> {
    if !(1..=64).contains(&items.len()) {
        return Err(ApiError::bad_request(
            "Import between 1 and 64 variables at a time",
        ));
    }
    let mut names = HashSet::new();
    if items.iter().any(|item| !names.insert(&item.name)) {
        return Err(ApiError::bad_request(
            "Variable names must be unique within an import",
        ));
    }
    let mut transaction = db.begin_with("BEGIN IMMEDIATE").await?;
    scope.require_owner(&mut transaction, id).await?;
    let (project_id, group_id) = scope.owner_ids(id);
    for NamedEnvironmentVariable {
        name,
        value,
        use_at_build,
    } in items
    {
        let use_at_build = match use_at_build {
            Some(mode) => mode,
            None => sqlx::query_scalar::<_, bool>(
                "SELECT use_at_build FROM deployment_variable_links
                 WHERE (project_id=? OR group_id=?) AND branch=? AND runtime_name=?",
            )
            .bind(project_id)
            .bind(group_id)
            .bind(branch)
            .bind(&name)
            .fetch_optional(&mut *transaction)
            .await?
            .unwrap_or(false),
        };
        write_scoped_variable(
            vault,
            &mut transaction,
            scope,
            id,
            branch,
            &name,
            EnvironmentVariableInput {
                value,
                use_at_build,
            },
        )
        .await?;
    }
    transaction.commit().await?;
    Ok(())
}

async fn write_scoped_variable(
    vault: &SecretVault,
    transaction: &mut sqlx::SqliteConnection,
    scope: VariableScope,
    id: &str,
    branch: &str,
    runtime_name: &str,
    input: EnvironmentVariableInput,
) -> ApiResult<()> {
    let use_at_build = input.use_at_build;
    let (nonce, ciphertext) =
        encrypt_deployment_variable(vault, runtime_name, input.value, use_at_build)?;
    let (project_id, group_id) = scope.owner_ids(id);
    let secret_id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    sqlx::query("INSERT INTO secrets(id,scope_type,scope_id,name,nonce,ciphertext,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?)")
        .bind(&secret_id).bind(scope.secret_scope()).bind(id).bind(&secret_id)
        .bind(nonce).bind(ciphertext).bind(&now).bind(&now).execute(&mut *transaction).await?;
    sqlx::query(
        "INSERT INTO deployment_variable_links(project_id,group_id,branch,runtime_name,secret_id,use_at_build)
         VALUES (?,?,?,?,?,?) ON CONFLICT DO UPDATE SET secret_id=excluded.secret_id,use_at_build=excluded.use_at_build",
    )
    .bind(project_id).bind(group_id).bind(branch).bind(runtime_name).bind(&secret_id).bind(use_at_build)
    .execute(&mut *transaction).await?;
    Ok(())
}

async fn remove_scoped_variable(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((scope, id, runtime_name)): Path<(VariableScope, String, String)>,
    Query(query): Query<VariableBranch>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let branch = query.normalized()?;
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    scope.require_owner(&mut transaction, &id).await?;
    let (project_id, group_id) = scope.owner_ids(&id);
    let changed = sqlx::query(
        "DELETE FROM deployment_variable_links WHERE (project_id=? OR group_id=?) AND branch=? AND runtime_name=?",
    )
    .bind(project_id).bind(group_id).bind(branch).bind(&runtime_name)
    .execute(&mut *transaction).await?.rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found("Variable not found"));
    }
    transaction.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "deployment.variable.remove",
        scope.secret_scope(),
        Some(&id),
        "success",
        json!({"runtime_name":runtime_name,"branch":branch}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_effective_environment_variables(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let rows = effective_variable_rows(&state.db, &id, None).await?;
    let items = rows
        .iter()
        .map(|row| {
            let mut summary = variable_summary(row);
            summary["origin"] = json!(row.get::<String, _>("origin"));
            summary
        })
        .collect::<Vec<_>>();
    Ok(axum::Json(json!({"items":items})))
}

async fn list_environment_secrets(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM environments WHERE id=?")
        .bind(&id)
        .fetch_one(&state.db)
        .await?;
    if exists == 0 {
        return Err(ApiError::not_found("Environment not found"));
    }
    let rows = sqlx::query("SELECT l.secret_id,l.runtime_name,l.use_at_build,s.name,s.updated_at,s.scope_type FROM environment_secret_links l JOIN secrets s ON s.id=l.secret_id WHERE l.environment_id=? ORDER BY l.runtime_name")
        .bind(&id).fetch_all(&state.db).await?;
    let items = rows
        .into_iter()
        .map(|row| {
            let direct = row.get::<String, _>("scope_type") == "environment_variable";
            let runtime_name = row.get::<String, _>("runtime_name");
            json!({
                "secret_id": row.get::<String, _>("secret_id"),
                "secret_name": if direct { runtime_name.clone() } else { row.get::<String, _>("name") },
                "runtime_name": runtime_name,
                "direct": direct,
                "use_at_build": row.get::<i64, _>("use_at_build") != 0,
                "updated_at": row.get::<String, _>("updated_at"),
            })
        })
        .collect::<Vec<_>>();
    Ok(axum::Json(json!({"items": items})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EnvironmentVariableInput {
    value: String,
    #[serde(default)]
    use_at_build: bool,
}

async fn store_environment_variable(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((id, runtime_name)): Path<(String, String)>,
    axum::Json(input): axum::Json<EnvironmentVariableInput>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    let use_at_build = input.use_at_build;
    let variables = [NamedEnvironmentVariable {
        name: runtime_name.clone(),
        value: input.value,
        use_at_build: Some(use_at_build),
    }];
    save_environment_variables(&state, &id, variables).await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "environment.variable.store",
        "environment",
        Some(&id),
        "success",
        json!({"runtime_name":runtime_name,"use_at_build":use_at_build}),
    )
    .await?;
    Ok(axum::Json(
        json!({"runtime_name":runtime_name,"use_at_build":use_at_build}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NamedEnvironmentVariable {
    name: String,
    value: String,
    #[serde(default)]
    use_at_build: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EnvironmentVariableImport {
    items: Vec<NamedEnvironmentVariable>,
}

async fn import_environment_variables(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<EnvironmentVariableImport>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    let count = input.items.len();
    if !(1..=64).contains(&count) {
        return Err(ApiError::bad_request(
            "Import between 1 and 64 variables at a time",
        ));
    }
    save_environment_variables(&state, &id, input.items).await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "environment.variables.import",
        "environment",
        Some(&id),
        "success",
        json!({"count":count}),
    )
    .await?;
    Ok(axum::Json(json!({"count":count})))
}

fn encrypt_deployment_variable(
    vault: &SecretVault,
    name: &str,
    value: String,
    use_at_build: bool,
) -> ApiResult<(Vec<u8>, Vec<u8>)> {
    let value = zeroize::Zeroizing::new(value);
    if !valid_environment_name(name) {
        return Err(ApiError::bad_request(
            "Enter a valid environment variable name",
        ));
    }
    if value.len() > 64 * 1024
        || value.contains('\0')
        || (!use_at_build && value.contains(['\n', '\r']))
    {
        return Err(ApiError::bad_request(
            "Use a single-line runtime value up to 64 KiB or an encrypted BuildKit value",
        ));
    }
    Ok(vault.encrypt(value.as_bytes())?)
}

async fn save_environment_variables(
    state: &AppState,
    id: &str,
    variables: impl IntoIterator<Item = NamedEnvironmentVariable>,
) -> ApiResult<()> {
    let mut names = HashSet::new();
    let mut encrypted = Vec::new();
    for NamedEnvironmentVariable {
        name,
        value,
        use_at_build,
    } in variables
    {
        let (nonce, ciphertext) =
            encrypt_deployment_variable(&state.vault, &name, value, use_at_build == Some(true))?;
        if !names.insert(name.clone()) {
            return Err(ApiError::bad_request(
                "Variable names must be unique within an import",
            ));
        }
        encrypted.push((name, use_at_build, nonce, ciphertext));
    }
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let runtime: Option<String> = sqlx::query_scalar(
        "SELECT e.runtime_engine FROM environments e JOIN projects p ON p.id=e.project_id WHERE e.id=? AND p.status!='pending_deletion'",
    ).bind(id).fetch_optional(&mut *transaction).await?;
    match runtime.as_deref() {
        Some("docker") => {}
        Some(_) => {
            return Err(ApiError::conflict(
                "Set Kubernetes variables in the application manifest using Kubernetes Secret references for sensitive values",
            ));
        }
        None => return Err(ApiError::not_found("Environment not found")),
    }
    let now = Utc::now().to_rfc3339();
    for (name, use_at_build, nonce, ciphertext) in encrypted {
        let use_at_build = match use_at_build {
            Some(mode) => mode,
            None => sqlx::query_scalar::<_, bool>("SELECT use_at_build FROM environment_secret_links WHERE environment_id=? AND runtime_name=?")
                .bind(id).bind(&name).fetch_optional(&mut *transaction).await?.unwrap_or(false),
        };
        let secret_id = Uuid::now_v7().to_string();
        // Keep the earlier release snapshots bound to their original encrypted values.
        sqlx::query("INSERT INTO secrets(id,scope_type,scope_id,name,nonce,ciphertext,created_at,updated_at) VALUES (?,'environment_variable',?,?,?,?,?,?)")
            .bind(&secret_id).bind(id).bind(format!("{name}:{secret_id}"))
            .bind(nonce).bind(ciphertext).bind(&now).bind(&now).execute(&mut *transaction).await?;
        sqlx::query("INSERT INTO environment_secret_links(environment_id,secret_id,runtime_name,use_at_build) VALUES (?,?,?,?) ON CONFLICT(environment_id,runtime_name) DO UPDATE SET secret_id=excluded.secret_id,use_at_build=excluded.use_at_build")
            .bind(id).bind(&secret_id).bind(name).bind(use_at_build).execute(&mut *transaction).await?;
    }
    transaction.commit().await?;
    Ok(())
}

async fn link_environment_secret(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<EnvironmentSecretInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    if !valid_environment_name(&input.runtime_name) {
        return Err(ApiError::bad_request(
            "Runtime name must be a valid environment variable name",
        ));
    }
    let allowed: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM environments e JOIN secrets s ON s.id=? AND s.scope_type='project' AND s.scope_id=e.project_id WHERE e.id=?")
        .bind(&input.secret_id).bind(&id).fetch_one(&state.db).await?;
    if allowed == 0 {
        return Err(ApiError::bad_request(
            "Secret must belong to the environment's project",
        ));
    }
    sqlx::query("INSERT INTO environment_secret_links(environment_id,secret_id,runtime_name,use_at_build) VALUES (?,?,?,?) ON CONFLICT(environment_id,runtime_name) DO UPDATE SET secret_id=excluded.secret_id,use_at_build=excluded.use_at_build")
        .bind(&id).bind(&input.secret_id).bind(&input.runtime_name).bind(i64::from(input.use_at_build)).execute(&state.db).await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "environment.secret.link",
        "environment",
        Some(&id),
        "success",
        json!({"runtime_name":input.runtime_name,"use_at_build":input.use_at_build}),
    )
    .await?;
    Ok((StatusCode::CREATED, axum::Json(json!({"status":"linked"}))))
}

async fn unlink_environment_secret(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((id, runtime_name)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let changed = sqlx::query(
        "DELETE FROM environment_secret_links WHERE environment_id=? AND runtime_name=?",
    )
    .bind(&id)
    .bind(&runtime_name)
    .execute(&state.db)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found("Environment secret link not found"));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "environment.secret.unlink",
        "environment",
        Some(&id),
        "success",
        json!({"runtime_name":runtime_name}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct IntegrationInput {
    id: Option<String>,
    kind: String,
    name: String,
    base_url: Option<String>,
    config: Option<Value>,
    credential: Option<String>,
}
async fn list_integrations(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let rows = sqlx::query(
        "SELECT i.id,i.kind,i.name,i.base_url,i.config_json,i.status,i.last_checked_at,
                i.last_error,i.created_at,i.updated_at,i.github_oauth_user_id,i.checkgate_environment_id,c.detail AS checkgate_snapshot,
                EXISTS(SELECT 1 FROM integration_secrets k WHERE k.integration_id=i.id AND k.purpose='github_app_private_key') github_app
         FROM integrations i
         LEFT JOIN integration_capabilities c ON c.integration_id=i.id
            AND c.capability='flags:snapshot:read' AND i.kind='checkgate' AND i.status='connected'
         ORDER BY i.kind,i.name",
    )
    .fetch_all(&state.db)
    .await?;
    let items = rows
        .into_iter()
        .map(|r| {
            let config: String = r.get("config_json");
            json!({
                "id": r.get::<String,_>("id"),
                "kind": r.get::<String,_>("kind"),
                "name": r.get::<String,_>("name"),
                "base_url": r.get::<Option<String>,_>("base_url"),
                "github_oauth": r.get::<Option<i64>,_>("github_oauth_user_id").is_some(),
                "github_app": r.get::<bool,_>("github_app"),
                "config": serde_json::from_str::<Value>(&config).unwrap_or(json!({})),
                "status": r.get::<String,_>("status"),
                "last_checked_at": r.get::<Option<String>,_>("last_checked_at"),
                "last_error": r.get::<Option<String>,_>("last_error"),
                "checkgate_environment_id": r.get::<Option<String>,_>("checkgate_environment_id"),
                "checkgate_snapshot": r.get::<Option<String>,_>("checkgate_snapshot"),
                "created_at": r.get::<String,_>("created_at"),
                "updated_at": r.get::<String,_>("updated_at")
            })
        })
        .collect::<Vec<_>>();
    Ok(axum::Json(
        json!({"items":items,"github_oauth_enabled":state.config.github_oauth.is_some() && !state.config.demo_mode, "github_device_enabled":!state.config.demo_mode && github_oauth::device::client_id().is_some()}),
    ))
}

async fn upsert_integration(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(i): axum::Json<IntegrationInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    if !["github", "nginx_ui", "voidauth", "checkgate"].contains(&i.kind.as_str()) {
        return Err(ApiError::bad_request("Unsupported integration kind"));
    }
    if i.name.trim().is_empty() {
        return Err(ApiError::bad_request("Connection name is required"));
    }
    let base_url = validate_integration_url(&i.kind, i.base_url.as_deref())?;
    let credential = i.credential.filter(|value| !value.trim().is_empty());
    let id = i.id.unwrap_or_else(|| Uuid::now_v7().to_string());
    let now = Utc::now().to_rfc3339();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM integrations WHERE id=? AND github_oauth_user_id IS NOT NULL)",
    )
    .bind(&id)
    .fetch_one(&mut *tx)
    .await?
    {
        return Err(ApiError::conflict(
            "Reconnect this account through GitHub OAuth.",
        ));
    }
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM integration_secrets WHERE integration_id=? AND purpose='github_app_private_key')",
    ).bind(&id).fetch_one(&mut *tx).await? {
        return Err(ApiError::conflict("Create a new GitHub App connection to replace this installation."));
    }
    let existing = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT kind,base_url FROM integrations WHERE id=?",
    )
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((kind, _)) = &existing
        && kind != &i.kind
        && (kind == "checkgate" || i.kind == "checkgate")
    {
        return Err(ApiError::bad_request(
            "Create a separate CheckGate connection",
        ));
    }
    if i.kind == "checkgate" {
        if let Some((_, Some(previous))) = &existing
            && previous != &base_url
            && sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM environments WHERE checkgate_integration_id=?)",
            )
            .bind(&id)
            .fetch_one(&mut *tx)
            .await?
        {
            return Err(ApiError::conflict(
                "Unlink this CheckGate connection from deployment environments before changing its URL",
            ));
        }
        if let Some(value) = &credential {
            if value.len() > 4096 || reqwest::header::HeaderValue::from_str(value).is_err() {
                return Err(ApiError::bad_request("CheckGate SDK key is invalid"));
            }
        } else if existing.as_ref().and_then(|(_, url)| url.as_ref()) != Some(&base_url) {
            return Err(ApiError::bad_request(
                "Enter a CheckGate environment SDK key for this server URL",
            ));
        }
    }
    sqlx::query(
        "INSERT INTO integrations(id,kind,name,base_url,config_json,status,created_at,updated_at)
         VALUES (?,?,?,?,?,'not_tested',?,?)
         ON CONFLICT(id) DO UPDATE SET kind=excluded.kind,name=excluded.name,
            base_url=excluded.base_url,config_json=excluded.config_json,status='not_tested',
            last_checked_at=NULL,last_error=NULL,updated_at=excluded.updated_at,
            checkgate_environment_id=CASE WHEN integrations.base_url=excluded.base_url
                THEN integrations.checkgate_environment_id ELSE NULL END",
    )
    .bind(&id)
    .bind(&i.kind)
    .bind(i.name.trim())
    .bind(&base_url)
    .bind(i.config.unwrap_or(json!({})).to_string())
    .bind(&now)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    if let Some(value) = credential {
        let sid = Uuid::now_v7().to_string();
        let (nonce, cipher) = state.vault.encrypt(value.as_bytes())?;
        sqlx::query("INSERT INTO secrets(id,scope_type,scope_id,name,nonce,ciphertext,created_at,updated_at) VALUES (?,'integration',?,'credential',?,?,?,?) ON CONFLICT(scope_type,scope_id,name) DO UPDATE SET nonce=excluded.nonce,ciphertext=excluded.ciphertext,updated_at=excluded.updated_at").bind(&sid).bind(&id).bind(nonce).bind(cipher).bind(&now).bind(&now).execute(&mut *tx).await?;
        let actual:String=sqlx::query_scalar("SELECT id FROM secrets WHERE scope_type='integration' AND scope_id=? AND name='credential'").bind(&id).fetch_one(&mut *tx).await?;
        sqlx::query("INSERT INTO integration_secrets(integration_id,purpose,secret_id) VALUES (?,'credential',?) ON CONFLICT(integration_id,purpose) DO UPDATE SET secret_id=excluded.secret_id").bind(&id).bind(actual).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "integration.configure",
        "integration",
        Some(&id),
        "success",
        json!({"kind":i.kind}),
    )
    .await?;
    Ok((StatusCode::CREATED, axum::Json(json!({"id":id}))))
}

async fn delete_integration(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let references: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM repositories WHERE integration_id=?) + (SELECT COUNT(*) FROM external_resources WHERE integration_id=?) + (SELECT COUNT(*) FROM environments WHERE checkgate_integration_id=?)",
    )
    .bind(&id)
    .bind(&id)
    .bind(&id)
    .fetch_one(&mut *tx)
    .await?;
    if references > 0 {
        return Err(ApiError::conflict(
            "Integration is still referenced by a project, environment, or managed resource",
        ));
    }
    let secret_ids = sqlx::query_scalar::<_, String>(
        "SELECT secret_id FROM integration_secrets WHERE integration_id=?",
    )
    .bind(&id)
    .fetch_all(&mut *tx)
    .await?;
    let changed = sqlx::query("DELETE FROM integrations WHERE id=?")
        .bind(&id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found("Integration not found"));
    }
    for secret_id in secret_ids {
        sqlx::query("DELETE FROM secrets WHERE id=?")
            .bind(secret_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "integration.delete",
        "integration",
        Some(&id),
        "success",
        json!({}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn validate_integration_url(kind: &str, value: Option<&str>) -> ApiResult<String> {
    let value = value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::bad_request("Integration base URL is required"))?;
    let parsed = url::Url::parse(value)
        .map_err(|_| ApiError::bad_request("Integration base URL is invalid"))?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(ApiError::bad_request(
            "Integration base URL must be HTTP(S) without credentials, query, or fragment",
        ));
    }
    if kind == "github"
        && (parsed.scheme() != "https"
            || parsed.host_str() != Some("api.github.com")
            || parsed.path() != "/")
    {
        return Err(ApiError::bad_request(
            "GitHub API URL must be https://api.github.com",
        ));
    }
    Ok(parsed.as_str().trim_end_matches('/').to_owned())
}

#[derive(Deserialize)]
struct GitHubRepositoryPage {
    page: Option<u32>,
}

#[derive(Deserialize, Serialize)]
struct GitHubRepository {
    id: u64,
    owner: GitHubRepositoryOwner,
    name: String,
    default_branch: String,
    private: bool,
}

#[derive(Deserialize, Serialize)]
struct GitHubRepositoryOwner {
    login: String,
}

async fn list_github_repositories(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<GitHubRepositoryPage>,
) -> ApiResult<impl IntoResponse> {
    require_auth(&headers, &state, false).await?;
    let page = query.page.unwrap_or(1);
    if page == 0 {
        return Err(ApiError::bad_request("Repository page must be positive"));
    }
    if let Some(app) = github_app::load(&state, &id).await? {
        let items = if page == 1 {
            vec![
                app.repository(&state)
                    .await
                    .map_err(|_| github_app::unavailable())?,
            ]
        } else {
            Vec::new()
        };
        return Ok((
            [(header::CACHE_CONTROL, "no-store")],
            axum::Json(json!({"items":items,"has_next":false})),
        ));
    }
    let Some(token) = github_oauth::access_token(&state, &id).await.map_err(|_| {
        ApiError::conflict("GitHub authorization is unavailable. Reconnect the account.")
    })?
    else {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM integrations WHERE id=? AND kind='github')",
        )
        .bind(&id)
        .fetch_one(&state.db)
        .await?;
        return Err(if exists {
            ApiError::conflict("Add an access token to this GitHub connection")
        } else {
            ApiError::not_found("GitHub connection not found")
        });
    };
    let token = std::str::from_utf8(&token)
        .map_err(|_| ApiError::conflict("Replace the invalid GitHub access token"))?;
    let response = state
        .http
        .get("https://api.github.com/user/repos")
        .header("Accept", "application/vnd.github+json")
        .query(&[("page", page), ("per_page", 30)])
        .query(&[("sort", "full_name"), ("direction", "asc")])
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| ApiError::conflict("GitHub could not be reached. Try again."))?;
    match response.status().as_u16() {
        200 => {}
        401 => {
            return Err(ApiError::conflict(
                "GitHub rejected the access token. Update the connection.",
            ));
        }
        403 | 429 => {
            return Err(ApiError::conflict(
                "GitHub denied repository access or rate-limited the connection. Check the token or try again later.",
            ));
        }
        _ => {
            return Err(ApiError::conflict(
                "GitHub could not list repositories. Try again.",
            ));
        }
    }
    let has_next = response
        .headers()
        .get(header::LINK)
        .and_then(|link| link.to_str().ok())
        .is_some_and(|links| {
            links
                .split(',')
                .any(|link| link.trim_end().ends_with("; rel=\"next\""))
        });
    let items = response
        .json::<Vec<GitHubRepository>>()
        .await
        .map_err(|_| ApiError::conflict("GitHub returned an unreadable repository list"))?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        axum::Json(json!({"items":items,"has_next":has_next})),
    ))
}

async fn test_integration(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    let r = sqlx::query(
        "SELECT i.kind,i.base_url,i.updated_at,i.checkgate_environment_id,s.nonce,s.ciphertext FROM integrations i
         LEFT JOIN integration_secrets x ON x.integration_id=i.id AND x.purpose='credential'
         LEFT JOIN secrets s ON s.id=x.secret_id WHERE i.id=?",
    )
    .bind(&id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("Integration not found"))?;
    let kind: String = r.get("kind");
    let base: Option<String> = r.get("base_url");
    let checked_revision: String = r.get("updated_at");
    let nonce: Option<Vec<u8>> = r.get("nonce");
    let ciphertext: Option<Vec<u8>> = r.get("ciphertext");
    let app = if kind == "github" {
        github_app::load(&state, &id).await?
    } else {
        None
    };
    let mut probe = if let Some(app) = app {
        let reachable = app.repository(&state).await.is_ok();
        adapters::CapabilityProbe {
            reachable,
            capabilities: if reachable {
                vec!["repository:contents:read".into()]
            } else {
                Vec::new()
            },
            detail: if reachable {
                "GitHub App repository verified".into()
            } else {
                "Check the installation, selected repository, and Contents permission.".into()
            },
            checkgate_environment_id: None,
        }
    } else {
        let credential = if kind == "github" {
            github_oauth::access_token(&state, &id).await.map_err(|_| {
                ApiError::conflict("GitHub authorization is unavailable. Reconnect the account.")
            })?
        } else {
            match (nonce, ciphertext) {
                (Some(nonce), Some(ciphertext)) => Some(state.vault.decrypt(&nonce, &ciphertext)?),
                _ => None,
            }
        };
        let credential = credential
            .as_deref()
            .and_then(|key| std::str::from_utf8(key).ok());
        adapters::probe_http_integration(
            &state.http,
            &kind,
            base.as_deref().unwrap_or(""),
            credential,
        )
        .await
    };
    if kind == "checkgate"
        && probe.reachable
        && let Some(pinned) = r.get::<Option<String>, _>("checkgate_environment_id")
        && probe
            .checkgate_environment_id
            .map(|id| id.to_string())
            .as_deref()
            != Some(&pinned)
    {
        probe.reachable = false;
        probe.detail = "The key did not verify the original CheckGate environment. Restore its key or create a separate connection.".into();
        probe.capabilities.clear();
        probe.checkgate_environment_id = None;
    }
    let status = if probe.reachable {
        "connected"
    } else {
        "error"
    };
    let now = Utc::now().to_rfc3339();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let changed = sqlx::query(
        "UPDATE integrations SET status=?,last_checked_at=?,last_error=?,updated_at=?,checkgate_environment_id=COALESCE(?,checkgate_environment_id) WHERE id=? AND updated_at=?",
    )
    .bind(status)
    .bind(&now)
    .bind(if probe.reachable {
        None
    } else {
        Some(probe.detail.clone())
    })
    .bind(&now)
    .bind(probe.checkgate_environment_id.map(|id| id.to_string()))
    .bind(&id)
    .bind(&checked_revision)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(ApiError::conflict(
            "Connection changed during the test. Try again.",
        ));
    }
    sqlx::query("DELETE FROM integration_capabilities WHERE integration_id=?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    for capability in &probe.capabilities {
        sqlx::query(
            "INSERT INTO integration_capabilities(integration_id,capability,supported,detail,observed_at)
             VALUES (?,?,1,?,?)",
        )
        .bind(&id)
        .bind(capability)
        .bind(&probe.detail)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "integration.test",
        "integration",
        Some(&id),
        if probe.reachable {
            "success"
        } else {
            "failure"
        },
        json!({"detail":probe.detail}),
    )
    .await?;
    Ok(axum::Json(json!({"status":status,"probe":probe})))
}

#[derive(Deserialize)]
struct RouteInput {
    id: Option<String>,
    environment_id: String,
    service_name: String,
    domain: String,
    path: Option<String>,
    tls_mode: Option<String>,
    certificate_ref: Option<String>,
    dns_mode: Option<String>,
    dns_value: Option<String>,
    protection_mode: Option<String>,
    allowed_groups: Option<Vec<String>>,
}
async fn list_routes(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let rows=sqlx::query("SELECT r.id,r.environment_id,r.service_name,r.domain,r.path,r.tls_mode,r.certificate_ref,r.dns_mode,r.dns_value,r.protection_mode,r.allowed_groups_json,r.desired_state_json,r.observed_state_json,r.external_resource_id,r.status,r.content_hash,r.updated_at,p.name project_name,e.name environment_name FROM routes r JOIN environments e ON e.id=r.environment_id JOIN projects p ON p.id=e.project_id ORDER BY r.domain,r.path").fetch_all(&state.db).await?;
    let items = rows
        .into_iter()
        .map(|row| {
            let domain: String = row.get("domain");
            let path: String = row.get("path");
            let protection_mode: String = row.get("protection_mode");
            let allowed_groups = serde_json::from_str::<Vec<String>>(
                row.get::<String, _>("allowed_groups_json").as_str(),
            )
            .unwrap_or_default();
            let manual_action = (protection_mode == "voidauth")
                .then(|| voidauth_manual_action(&domain, &path, &allowed_groups));
            json!({
                "id":row.get::<String,_>("id"),"environment_id":row.get::<String,_>("environment_id"),"service_name":row.get::<Option<String>,_>("service_name"),
                "domain":domain,"path":path,"tls_mode":row.get::<String,_>("tls_mode"),"certificate_ref":row.get::<Option<String>,_>("certificate_ref"),
                "dns_mode":row.get::<String,_>("dns_mode"),"dns_value":row.get::<Option<String>,_>("dns_value"),"protection_mode":protection_mode,
                "allowed_groups":allowed_groups,"manual_action":manual_action,
                "desired_state":serde_json::from_str::<Value>(row.get::<String,_>("desired_state_json").as_str()).unwrap_or(json!({})),
                "observed_state":serde_json::from_str::<Value>(row.get::<String,_>("observed_state_json").as_str()).unwrap_or(json!({})),
                "external_resource_id":row.get::<Option<String>,_>("external_resource_id"),"content_hash":row.get::<Option<String>,_>("content_hash"),
                "status":row.get::<String,_>("status"),"updated_at":row.get::<String,_>("updated_at"),"project_name":row.get::<String,_>("project_name"),
                "environment_name":row.get::<String,_>("environment_name")
            })
        })
        .collect::<Vec<_>>();
    Ok(axum::Json(json!({"items":items})))
}

fn normalize_allowed_groups(groups: Option<Vec<String>>) -> ApiResult<Vec<String>> {
    let groups = groups.unwrap_or_default();
    if groups.len() > 32 {
        return Err(ApiError::bad_request(
            "A route can reference at most 32 access groups",
        ));
    }
    let mut seen = HashSet::new();
    let mut normalized = Vec::with_capacity(groups.len());
    for group in groups {
        let group = group.trim();
        if group.is_empty() || group.len() > 128 || group.chars().any(char::is_control) {
            return Err(ApiError::bad_request(
                "Access group names must be 1 to 128 printable characters",
            ));
        }
        if seen.insert(group.to_owned()) {
            normalized.push(group.to_owned());
        }
    }
    Ok(normalized)
}

fn voidauth_manual_action(domain: &str, path: &str, groups: &[String]) -> Value {
    json!({
        "workflow":"guided_manual",
        "blocking":true,
        "target":format!("{domain}{path}"),
        "groups":groups,
        "steps":[
            "Create or update the matching ProxyAuth rule in VoidAuth.",
            "Apply the requested group policy and connect the rule to the Nginx route.",
            "Verify an anonymous request is challenged and an allowed user reaches the upstream."
        ],
        "verification":"DEEPLOi keeps this route blocked until a supported machine-authentication contract can verify the result."
    })
}

#[derive(Deserialize)]
struct RoutePreflight {
    environment_id: String,
    domain: String,
}

async fn preflight_route(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(input): axum::Json<RoutePreflight>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, true).await?;
    let domain = normalize_domain(&input.domain)
        .filter(|domain| domain.len() <= 253)
        .ok_or_else(|| ApiError::bad_request("Enter a valid domain such as app.example.com"))?;
    let engine =
        sqlx::query_scalar::<_, String>("SELECT runtime_engine FROM environments WHERE id=?")
            .bind(&input.environment_id)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| ApiError::not_found("Environment not found"))?;
    if engine != "docker" {
        return Err(ApiError::bad_request(
            "This route needs a Docker environment",
        ));
    }
    let proxy_connected: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM integrations WHERE kind='nginx_ui' AND status='connected')",
    )
    .fetch_one(&state.db)
    .await?;
    let active_release: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM deployments WHERE environment_id=? AND active=1)",
    )
    .bind(&input.environment_id)
    .fetch_one(&state.db)
    .await?;

    let fqdn = format!("{domain}.");
    let resolution = tokio::time::timeout(
        Duration::from_secs(3),
        tokio::net::lookup_host((fqdn.as_str(), 443)),
    )
    .await;
    let (dns_status, addresses) = match resolution {
        Ok(Ok(answer)) => {
            let addresses: HashSet<_> = answer.map(|entry| entry.ip()).take(64).collect();
            let status = if addresses.is_empty() {
                "unresolved"
            } else {
                "resolved"
            };
            let mut addresses: Vec<_> = addresses.into_iter().collect();
            addresses.sort();
            (status, addresses)
        }
        Ok(Err(_)) => ("unresolved", Vec::new()),
        Err(_) => ("timeout", Vec::new()),
    };
    Ok(axum::Json(json!({
        "domain":domain,
        "addresses":addresses,
        "dns_status":dns_status,
        "proxy_connected":proxy_connected,
        "active_release":active_release
    })))
}

async fn upsert_route(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::Json(i): axum::Json<RouteInput>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    require_regular_environment(&state, &i.environment_id).await?;
    let domain = normalize_domain(&i.domain)
        .ok_or_else(|| ApiError::bad_request("A valid public domain is required"))?;
    let path = i.path.unwrap_or_else(|| "/".into());
    if !path.starts_with('/')
        || path.contains("..")
        || path
            .chars()
            .any(|character| matches!(character, ' ' | ';' | '{' | '}' | '\"' | '#' | '\n' | '\r'))
    {
        return Err(ApiError::bad_request(
            "Route path must be an absolute URL path",
        ));
    }
    let service_name = i.service_name.trim();
    if service_name.is_empty()
        || service_name.len() > 128
        || !service_name.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
    {
        return Err(ApiError::bad_request("Select a valid routed service"));
    }
    let strategy_json: Option<String> = sqlx::query_scalar("SELECT p.source_strategy_json FROM environments e JOIN projects p ON p.id=e.project_id WHERE e.id=?")
        .bind(&i.environment_id).fetch_optional(&state.db).await?.flatten();
    let target_exists = strategy_json
        .and_then(|raw| serde_json::from_str::<SourceStrategy>(&raw).ok())
        .is_some_and(|strategy| match strategy {
            SourceStrategy::Compose {
                routed_services, ..
            } => routed_services
                .iter()
                .any(|service| service.service == service_name),
            SourceStrategy::Image { .. }
            | SourceStrategy::Dockerfile { .. }
            | SourceStrategy::Command { .. } => service_name == "app",
        });
    if !target_exists {
        return Err(ApiError::bad_request(
            "The selected service is not routed by this project's deployment strategy",
        ));
    }
    let conflicting_environment: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM routes WHERE domain=? AND environment_id<>?")
            .bind(&domain)
            .bind(&i.environment_id)
            .fetch_one(&state.db)
            .await?;
    if conflicting_environment > 0 {
        return Err(ApiError::conflict(
            "All paths for one domain must belong to the same environment",
        ));
    }
    let id = i.id.unwrap_or_else(|| Uuid::now_v7().to_string());
    let protection = i.protection_mode.unwrap_or_else(|| "public".into());
    if !["public", "voidauth"].contains(&protection.as_str()) {
        return Err(ApiError::bad_request("Unsupported access policy"));
    }
    let allowed_groups = normalize_allowed_groups(i.allowed_groups)?;
    let tls_mode = i.tls_mode.as_deref().unwrap_or("acme");
    if !["none", "acme", "existing", "cert"].contains(&tls_mode) {
        return Err(ApiError::bad_request("Unsupported TLS mode"));
    }
    if matches!(tls_mode, "existing" | "cert")
        && i.certificate_ref
            .as_deref()
            .and_then(|value| value.parse::<i64>().ok())
            .is_none()
    {
        return Err(ApiError::bad_request(
            "Existing TLS requires a numeric Nginx UI certificate ID",
        ));
    }
    let dns_mode = i.dns_mode.as_deref().unwrap_or("none");
    if !["none", "manual", "dns01"].contains(&dns_mode) {
        return Err(ApiError::bad_request("Unsupported DNS mode"));
    }
    let status = if protection == "voidauth" {
        "manual_action_required"
    } else {
        "pending"
    };
    let desired = json!({"domain":domain,"path":path,"service_name":service_name,"tls_mode":tls_mode,"certificate_ref":i.certificate_ref,"dns_mode":dns_mode,"dns_value":i.dns_value,"protection_mode":protection,"allowed_groups":allowed_groups});
    let now = Utc::now().to_rfc3339();
    sqlx::query("INSERT INTO routes(id,environment_id,service_name,domain,path,tls_mode,certificate_ref,dns_mode,dns_value,protection_mode,allowed_groups_json,desired_state_json,status,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET environment_id=excluded.environment_id,service_name=excluded.service_name,domain=excluded.domain,path=excluded.path,tls_mode=excluded.tls_mode,certificate_ref=excluded.certificate_ref,dns_mode=excluded.dns_mode,dns_value=excluded.dns_value,protection_mode=excluded.protection_mode,allowed_groups_json=excluded.allowed_groups_json,desired_state_json=excluded.desired_state_json,status=excluded.status,updated_at=excluded.updated_at").bind(&id).bind(&i.environment_id).bind(service_name).bind(&domain).bind(&path).bind(tls_mode).bind(&i.certificate_ref).bind(dns_mode).bind(&i.dns_value).bind(&protection).bind(serde_json::to_string(&allowed_groups).unwrap()).bind(desired.to_string()).bind(status).bind(&now).bind(&now).execute(&state.db).await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "route.configure",
        "route",
        Some(&id),
        "success",
        json!({"domain":domain,"status":status}),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        axum::Json(
            json!({"id":id,"status":status,"manual_action":if status=="manual_action_required"{Some(voidauth_manual_action(&domain,&path,&allowed_groups))}else{None}}),
        ),
    ))
}

async fn require_automatable_route(state: &AppState, route_id: &str) -> ApiResult<()> {
    let protection: String = sqlx::query_scalar("SELECT protection_mode FROM routes WHERE id=?")
        .bind(route_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("Route not found"))?;
    if protection != "public" {
        return Err(ApiError::conflict(
            "VoidAuth routes remain blocked in guided manual mode; preview and reconciliation are unavailable",
        ));
    }
    Ok(())
}

async fn active_route_release(state: &AppState, route_id: &str) -> ApiResult<(String, String)> {
    let row = sqlx::query("SELECT r.environment_id,d.release_id FROM routes r JOIN deployments d ON d.environment_id=r.environment_id AND d.active=1 WHERE r.id=? ORDER BY d.updated_at DESC LIMIT 1")
        .bind(route_id).fetch_optional(&state.db).await?
        .ok_or_else(|| ApiError::conflict("This route has no active deployment to inspect"))?;
    Ok((row.get("environment_id"), row.get("release_id")))
}

async fn preview_route(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, true).await?;
    require_automatable_route(&state, &id).await?;
    let (environment_id, release_id) = active_route_release(&state, &id).await?;
    let previews = crate::ingress::preview_environment_routes(&state, &environment_id, &release_id)
        .await
        .map_err(|error| ApiError::conflict(error.to_string()))?;
    Ok(axum::Json(
        json!({"items":previews,"release_id":release_id}),
    ))
}

async fn reconcile_route(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    require_automatable_route(&state, &id).await?;
    let (environment_id, release_id) = active_route_release(&state, &id).await?;
    let results =
        crate::ingress::reconcile_environment_routes(&state, &environment_id, &release_id)
            .await
            .map_err(|error| ApiError::conflict(error.to_string()))?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "route.reconcile",
        "environment",
        Some(&environment_id),
        "success",
        json!({"release_id":release_id,"ingresses":results}),
    )
    .await?;
    Ok(axum::Json(json!({"items":results,"release_id":release_id})))
}

async fn delete_route(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    let user = require_auth(&headers, &state, true).await?;
    let route = sqlx::query("SELECT domain,external_resource_id FROM routes WHERE id=?")
        .bind(&id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("Route not found"))?;
    let external_resource_id: Option<String> = route.get("external_resource_id");
    let reconciled = if external_resource_id.is_some() {
        crate::ingress::remove_route(&state, &id)
            .await
            .map_err(|error| ApiError::conflict(error.to_string()))?
    } else {
        None
    };

    let mut tx = state.db.begin().await?;
    sqlx::query("DELETE FROM routes WHERE id=?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    if let Some(external_resource_id) = &external_resource_id {
        let remaining: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM routes WHERE external_resource_id=?")
                .bind(external_resource_id)
                .fetch_one(&mut *tx)
                .await?;
        if remaining == 0 {
            sqlx::query(
                "DELETE FROM external_resources WHERE external_id=? AND owner_marker='deplj'",
            )
            .bind(external_resource_id)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "route.delete",
        "route",
        Some(&id),
        "success",
        json!({"domain":route.get::<String,_>("domain"),"reconciled":reconciled}),
    )
    .await?;
    Ok(axum::Json(
        json!({"status":"deleted","reconciled":reconciled}),
    ))
}

async fn list_deployments(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let rows = sqlx::query("SELECT d.id,d.release_id,d.engine,d.runtime_name,d.status,d.active,d.candidate,d.started_at,d.stopped_at,d.created_at,d.updated_at,r.commit_sha,p.id project_id,p.name project_name,e.id environment_id,e.name environment_name,dd.id docker_destination_id,dd.name docker_destination_name,(SELECT COUNT(*) FROM deployment_services ds WHERE ds.deployment_id=d.id) service_count FROM deployments d JOIN releases r ON r.id=d.release_id JOIN projects p ON p.id=r.project_id JOIN environments e ON e.id=d.environment_id LEFT JOIN docker_destinations dd ON dd.id=r.docker_destination_id ORDER BY d.created_at DESC LIMIT 100")
        .fetch_all(&state.db).await?;
    let items = rows.into_iter().map(|row| json!({
        "id":row.get::<String,_>("id"),"release_id":row.get::<String,_>("release_id"),
        "engine":row.get::<String,_>("engine"),"runtime_name":row.get::<String,_>("runtime_name"),
        "status":row.get::<String,_>("status"),"active":row.get::<i64,_>("active")!=0,
        "candidate":row.get::<i64,_>("candidate")!=0,"started_at":row.get::<Option<String>,_>("started_at"),
        "stopped_at":row.get::<Option<String>,_>("stopped_at"),"created_at":row.get::<String,_>("created_at"),
        "updated_at":row.get::<String,_>("updated_at"),"commit_sha":row.get::<String,_>("commit_sha"),
        "project_id":row.get::<String,_>("project_id"),"project_name":row.get::<String,_>("project_name"),
        "environment_id":row.get::<String,_>("environment_id"),"environment_name":row.get::<String,_>("environment_name"),
        "docker_destination_id":row.get::<Option<String>,_>("docker_destination_id"),"docker_destination_name":row.get::<Option<String>,_>("docker_destination_name").unwrap_or_else(||"This DEEPLOi host".into()),
        "service_count":row.get::<i64,_>("service_count"),
    })).collect::<Vec<_>>();
    Ok(axum::Json(json!({"items":items})))
}

async fn get_deployment(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let row = sqlx::query("SELECT d.id,d.release_id,d.environment_id,d.engine,d.runtime_name,d.status,d.active,d.candidate,d.observed_state_json,d.started_at,d.stopped_at,d.created_at,d.updated_at,r.commit_sha,p.name project_name,e.name environment_name,dd.id docker_destination_id,dd.name docker_destination_name FROM deployments d JOIN releases r ON r.id=d.release_id JOIN projects p ON p.id=r.project_id JOIN environments e ON e.id=d.environment_id LEFT JOIN docker_destinations dd ON dd.id=r.docker_destination_id WHERE d.id=?")
        .bind(&id).fetch_optional(&state.db).await?.ok_or_else(||ApiError::not_found("Deployment not found"))?;
    let services = sqlx::query("SELECT id,name,container_id,internal_port,host_address,host_port,health_status FROM deployment_services WHERE deployment_id=? ORDER BY name")
        .bind(&id).fetch_all(&state.db).await?.into_iter().map(|service| json!({
            "id":service.get::<String,_>("id"),"name":service.get::<String,_>("name"),
            "container_id":service.get::<Option<String>,_>("container_id"),"internal_port":service.get::<i64,_>("internal_port"),
            "host_address":service.get::<String,_>("host_address"),"host_port":service.get::<i64,_>("host_port"),
            "health_status":service.get::<String,_>("health_status"),
        })).collect::<Vec<_>>();
    let checks = sqlx::query("SELECT id,check_type,target,status,status_code,latency_ms,detail,checked_at FROM health_checks WHERE deployment_id=? ORDER BY id DESC LIMIT 100")
        .bind(&id).fetch_all(&state.db).await?.into_iter().map(|check| json!({
            "id":check.get::<i64,_>("id"),"check_type":check.get::<String,_>("check_type"),
            "target":check.get::<String,_>("target"),"status":check.get::<String,_>("status"),
            "status_code":check.get::<Option<i64>,_>("status_code"),"latency_ms":check.get::<Option<i64>,_>("latency_ms"),
            "detail":check.get::<Option<String>,_>("detail"),"checked_at":check.get::<String,_>("checked_at"),
        })).collect::<Vec<_>>();
    Ok(axum::Json(json!({"deployment":{
        "id":row.get::<String,_>("id"),"release_id":row.get::<String,_>("release_id"),"environment_id":row.get::<String,_>("environment_id"),
        "engine":row.get::<String,_>("engine"),"runtime_name":row.get::<String,_>("runtime_name"),"status":row.get::<String,_>("status"),
        "active":row.get::<i64,_>("active")!=0,"candidate":row.get::<i64,_>("candidate")!=0,
        "observed_state":serde_json::from_str::<Value>(row.get::<String,_>("observed_state_json").as_str()).unwrap_or(json!({})),
        "started_at":row.get::<Option<String>,_>("started_at"),"stopped_at":row.get::<Option<String>,_>("stopped_at"),
        "created_at":row.get::<String,_>("created_at"),"updated_at":row.get::<String,_>("updated_at"),
        "commit_sha":row.get::<String,_>("commit_sha"),"project_name":row.get::<String,_>("project_name"),"environment_name":row.get::<String,_>("environment_name"),
        "docker_destination_id":row.get::<Option<String>,_>("docker_destination_id"),
        "docker_destination_name":row.get::<Option<String>,_>("docker_destination_name").unwrap_or_else(||"This DEEPLOi host".into())
    },"services":services,"health_checks":checks})))
}

#[derive(Deserialize)]
struct LogQuery {
    tail: Option<u16>,
}

async fn cluster_pod_logs(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((id, namespace, pod)): Path<(String, String, String)>,
    Query(query): Query<LogQuery>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let tail = query.tail.unwrap_or(300).clamp(1, 2000) as usize;
    Ok(axum::Json(
        collect_cluster_pod_logs(&state, &id, &namespace, &pod, tail).await?,
    ))
}

async fn cluster_pod_log_events(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((id, namespace, pod)): Path<(String, String, String)>,
    Query(query): Query<LogQuery>,
) -> ApiResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    require_auth(&headers, &state, false).await?;
    let tail = query.tail.unwrap_or(500).clamp(1, 2000) as usize;
    collect_cluster_pod_logs(&state, &id, &namespace, &pod, 1).await?;
    let stream = async_stream::stream! {
        loop {
            let payload = match collect_cluster_pod_logs(&state, &id, &namespace, &pod, tail).await {
                Ok(value) => value,
                Err(error) => json!({"error":error.message}),
            };
            yield Ok(Event::default().data(payload.to_string()));
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    };
    Ok(Sse::new(stream)
        .keep_alive(axum::response::sse::KeepAlive::new().interval(Duration::from_secs(15))))
}

fn validate_kubernetes_path_name(value: &str, label: &str, allow_dots: bool) -> ApiResult<()> {
    let valid_character = |character: char| {
        character.is_ascii_lowercase()
            || character.is_ascii_digit()
            || character == '-'
            || (allow_dots && character == '.')
    };
    if value.is_empty()
        || value.len() > if allow_dots { 253 } else { 63 }
        || !value.chars().all(valid_character)
        || !value
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_lowercase() || character.is_ascii_digit())
        || !value
            .chars()
            .last()
            .is_some_and(|character| character.is_ascii_lowercase() || character.is_ascii_digit())
        || value.contains("..")
    {
        return Err(ApiError::bad_request(format!(
            "{label} must be a valid Kubernetes DNS name"
        )));
    }
    Ok(())
}

async fn collect_cluster_pod_logs(
    state: &AppState,
    cluster_id: &str,
    namespace: &str,
    pod: &str,
    tail: usize,
) -> ApiResult<Value> {
    validate_kubernetes_path_name(namespace, "Namespace", false)?;
    validate_kubernetes_path_name(pod, "Pod name", true)?;
    let cluster = sqlx::query("SELECT name,status FROM clusters WHERE id=?")
        .bind(cluster_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("Cluster not found"))?;
    if cluster.get::<String, _>("status") != "connected" {
        return Err(ApiError::conflict(
            "Test the cluster connection before reading pod logs",
        ));
    }

    if state.config.demo_mode && cluster_id == "demo-cluster-edge" {
        let overview = demo_cluster_overview("all");
        let exists = overview
            .get("pods")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|item| {
                item.get("name").and_then(Value::as_str) == Some(pod)
                    && item.get("namespace").and_then(Value::as_str) == Some(namespace)
            });
        if !exists {
            return Err(ApiError::not_found("Pod not found"));
        }
        let level = if pod.contains("worker") {
            "WARN"
        } else {
            "INFO"
        };
        let logs = if pod == "orbit-api-779b-1" && namespace == "orbit-prod" {
            "2026-11-24T18:40:00.000Z INFO starting orbit-api
2026-11-24T18:40:02.000Z ERROR required variable DATABASE_URL is missing
2026-11-24T18:40:03.000Z WARN readiness probe failed: connection refused"
                .to_owned()
        } else {
            format!(
                "2026-11-24T18:40:00.000Z {level} pod={pod} container=app startup complete\n2026-11-24T18:40:02.000Z INFO GET /health/ready status=200 duration_ms=3\n2026-11-24T18:40:04.000Z INFO request completed status=200"
            )
        };
        return Ok(json!({
            "cluster_id":cluster_id,
            "cluster_name":cluster.get::<String,_>("name"),
            "namespace":namespace,
            "pod":pod,
            "node":overview.get("pods").and_then(Value::as_array).into_iter().flatten().find(|item| item.get("name").and_then(Value::as_str)==Some(pod)).and_then(|item|item.get("node")).cloned(),
            "phase":"Running",
            "containers":["app"],
            "items":[{"source":pod,"engine":"kubernetes","available":true,"logs":logs.chars().take(131_072).collect::<String>()}],
            "truncated":false,
            "observed_at":Utc::now().to_rfc3339()
        }));
    }

    if state.config.public_demo {
        return Err(ApiError::not_found("Sample pod logs are unavailable"));
    }
    let inspected = kubernetes::run_kubectl(
        state,
        cluster_id,
        &[
            "get".into(),
            "pod".into(),
            pod.into(),
            "--namespace".into(),
            namespace.into(),
            "--output=json".into(),
            "--request-timeout=10s".into(),
        ],
        Duration::from_secs(20),
    )
    .await?;
    if !inspected.success {
        return Err(ApiError::not_found(format!(
            "Pod could not be inspected: {}",
            inspected.stderr.trim()
        )));
    }
    let pod_document: Value = serde_json::from_str(&inspected.stdout)
        .map_err(|_| ApiError::conflict("Kubernetes returned invalid pod metadata"))?;
    let output = kubernetes::run_kubectl(
        state,
        cluster_id,
        &[
            "logs".into(),
            format!("pod/{pod}"),
            "--namespace".into(),
            namespace.into(),
            "--all-containers=true".into(),
            "--prefix=true".into(),
            "--timestamps=true".into(),
            format!("--tail={}", tail.clamp(1, 2000)),
            "--request-timeout=15s".into(),
        ],
        Duration::from_secs(25),
    )
    .await?;
    let secret_rows = sqlx::query("SELECT nonce,ciphertext FROM secrets")
        .fetch_all(&state.db)
        .await?;
    let mut secrets = Vec::with_capacity(secret_rows.len());
    for secret in secret_rows {
        let plaintext = state
            .vault
            .decrypt(secret.get("nonce"), secret.get("ciphertext"))?;
        secrets.push(String::from_utf8_lossy(&plaintext).into_owned());
    }
    let raw = if output.success {
        format!("{}{}", output.stdout, output.stderr)
    } else {
        String::new()
    };
    let redacted = crate::security::redact(&raw, &secrets);
    let truncated = redacted.chars().count() > 131_072;
    let logs = redacted.chars().take(131_072).collect::<String>();
    let containers = pod_document
        .pointer("/spec/containers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|container| container.get("name").and_then(Value::as_str))
        .collect::<Vec<_>>();
    Ok(json!({
        "cluster_id":cluster_id,
        "cluster_name":cluster.get::<String,_>("name"),
        "namespace":namespace,
        "pod":pod,
        "node":pod_document.pointer("/spec/nodeName").and_then(Value::as_str),
        "phase":pod_document.pointer("/status/phase").and_then(Value::as_str).unwrap_or("Unknown"),
        "containers":containers,
        "items":[{"source":pod,"engine":"kubernetes","available":output.success,"logs":logs,"detail":if output.success{None}else{Some(output.stderr.trim())}}],
        "truncated":truncated,
        "observed_at":Utc::now().to_rfc3339()
    }))
}

async fn deployment_logs(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<LogQuery>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let tail = query.tail.unwrap_or(300).clamp(1, 2000) as usize;
    Ok(axum::Json(
        collect_deployment_logs(&state, &id, tail).await?,
    ))
}

async fn deployment_log_events(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<LogQuery>,
) -> ApiResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    require_auth(&headers, &state, false).await?;
    let tail = query.tail.unwrap_or(500).clamp(1, 2000) as usize;
    collect_deployment_logs(&state, &id, 1).await?;
    let stream = async_stream::stream! {
        loop {
            let payload = match collect_deployment_logs(&state, &id, tail).await {
                Ok(value) => value,
                Err(error) => json!({"error":error.message}),
            };
            yield Ok(Event::default().data(payload.to_string()));
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    };
    Ok(Sse::new(stream)
        .keep_alive(axum::response::sse::KeepAlive::new().interval(Duration::from_secs(15))))
}

async fn collect_deployment_logs(state: &AppState, id: &str, tail: usize) -> ApiResult<Value> {
    let deployment = sqlx::query("SELECT d.runtime_name,d.engine,e.id environment_id,e.project_id,e.name environment_name,p.name project_name,dd.context_name FROM deployments d JOIN releases r ON r.id=d.release_id JOIN environments e ON e.id=d.environment_id JOIN projects p ON p.id=e.project_id LEFT JOIN docker_destinations dd ON dd.id=r.docker_destination_id WHERE d.id=?")
        .bind(id).fetch_optional(&state.db).await?.ok_or_else(||ApiError::not_found("Deployment not found"))?;
    let containers = sqlx::query_scalar::<_, Option<String>>(
        "SELECT container_id FROM deployment_services WHERE deployment_id=? ORDER BY name",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    let runtime_name = deployment.get::<String, _>("runtime_name");
    let secret_rows = sqlx::query(
        "SELECT nonce,ciphertext FROM secrets WHERE (scope_type='project' AND scope_id=?) OR (scope_type='environment_variable' AND scope_id=?)",
    )
    .bind(deployment.get::<String, _>("project_id"))
    .bind(deployment.get::<String, _>("environment_id"))
    .fetch_all(&state.db)
    .await?;
    let mut secrets = Vec::with_capacity(secret_rows.len());
    for secret in secret_rows {
        let plaintext = state
            .vault
            .decrypt(secret.get("nonce"), secret.get("ciphertext"))?;
        secrets.push(String::from_utf8_lossy(&plaintext).into_owned());
    }
    let engine: String = deployment.get("engine");
    let docker_env = deployment
        .get::<Option<String>, _>("context_name")
        .map(|context| BTreeMap::from([("DOCKER_CONTEXT".into(), context)]))
        .unwrap_or_default();
    let tail_arg = tail.clamp(1, 2000).to_string();
    let targets = if engine == "compose" && !state.config.demo_mode {
        let anchor = containers.iter().flatten().next().ok_or_else(|| {
            anyhow::anyhow!("Compose deployment has no recorded routed container")
        })?;
        let project = adapters::run_safe(
            "docker",
            &[
                "inspect".into(),
                "--format".into(),
                "{{index .Config.Labels \"com.docker.compose.project\"}}".into(),
                anchor.clone(),
            ],
            &state.config.data_dir,
            &docker_env,
            Duration::from_secs(20),
        )
        .await?;
        if !project.success || project.stdout.trim().is_empty() {
            return Ok(unavailable_deployment_logs(
                id,
                &deployment,
                &runtime_name,
                &engine,
                project.stderr.trim(),
            ));
        }
        let output = adapters::run_safe(
            "docker",
            &[
                "ps".into(),
                "-a".into(),
                "--filter".into(),
                format!("label=com.docker.compose.project={}", project.stdout.trim()),
                "--format".into(),
                "{{.ID}}\t{{.Label \"com.docker.compose.service\"}}".into(),
            ],
            &state.config.data_dir,
            &docker_env,
            Duration::from_secs(20),
        )
        .await?;
        if !output.success {
            return Ok(unavailable_deployment_logs(
                id,
                &deployment,
                &runtime_name,
                &engine,
                output.stderr.trim(),
            ));
        }
        parse_compose_log_targets(&output.stdout)
    } else {
        let ids = if containers.iter().any(Option::is_some) {
            containers.into_iter().flatten().collect::<Vec<_>>()
        } else {
            vec![runtime_name.clone()]
        };
        ids.into_iter()
            .map(|target| (target.clone(), target))
            .collect::<Vec<_>>()
    };
    let mut combined = String::new();
    let mut entries = Vec::new();
    for (target, source) in targets {
        let (available, raw, detail) = if state.config.demo_mode {
            (true, demo_console_lines(&source, &engine).join("\n"), None)
        } else if matches!(engine.as_str(), "docker" | "compose") {
            match adapters::run_safe(
                "docker",
                &[
                    "logs".into(),
                    "--tail".into(),
                    tail_arg.clone(),
                    target.clone(),
                ],
                &state.config.data_dir,
                &docker_env,
                Duration::from_secs(20),
            )
            .await
            {
                Ok(output) if output.success => {
                    (true, format!("{}{}", output.stdout, output.stderr), None)
                }
                Ok(output) => (false, String::new(), Some(output.stderr.trim().to_owned())),
                Err(error) => (false, String::new(), Some(error.to_string())),
            }
        } else {
            (
                false,
                String::new(),
                Some("Connect this deployment to a cluster to stream pod logs.".to_owned()),
            )
        };
        let redacted = crate::security::redact(&raw, &secrets);
        combined.push_str(&format!("== {source} ==\n{redacted}\n"));
        entries.push(json!({
            "source":source,
            "container_id":target,
            "engine":engine,
            "available":available,
            "logs":redacted.chars().take(131_072).collect::<String>(),
            "detail":detail
        }));
        if combined.len() >= 262_144 {
            break;
        }
    }
    let truncated = combined.len() >= 262_144;
    let logs = combined.chars().take(262_144).collect::<String>();
    Ok(json!({
        "deployment_id":id,
        "project_name":deployment.get::<String,_>("project_name"),
        "environment_name":deployment.get::<String,_>("environment_name"),
        "items":entries,
        "logs":logs,
        "truncated":truncated,
        "observed_at":Utc::now().to_rfc3339()
    }))
}

fn unavailable_deployment_logs(
    deployment_id: &str,
    deployment: &sqlx::sqlite::SqliteRow,
    source: &str,
    engine: &str,
    detail: &str,
) -> Value {
    json!({
        "deployment_id":deployment_id,
        "project_name":deployment.get::<String,_>("project_name"),
        "environment_name":deployment.get::<String,_>("environment_name"),
        "items":[{"source":source,"engine":engine,"available":false,"logs":"","detail":detail}],
        "logs":"",
        "truncated":false,
        "observed_at":Utc::now().to_rfc3339()
    })
}

fn parse_compose_log_targets(output: &str) -> Vec<(String, String)> {
    let mut targets = output
        .lines()
        .filter_map(|line| {
            let (container, service) = line.trim().split_once('\t')?;
            (!container.is_empty() && !service.is_empty())
                .then(|| (container.to_owned(), service.to_owned()))
        })
        .take(64)
        .collect::<Vec<_>>();
    targets.sort_by(|left, right| left.1.cmp(&right.1).then(left.0.cmp(&right.0)));
    targets
}

async fn list_jobs(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let rows=sqlx::query("SELECT id,job_type,status,attempts,max_attempts,cancellation_requested,error_category,error_message,created_at,updated_at,finished_at FROM jobs ORDER BY created_at DESC LIMIT 100").fetch_all(&state.db).await?;
    let items=rows.into_iter().map(|r|json!({"id":r.get::<String,_>("id"),"job_type":r.get::<String,_>("job_type"),"status":r.get::<String,_>("status"),"attempts":r.get::<i64,_>("attempts"),"max_attempts":r.get::<i64,_>("max_attempts"),"cancellation_requested":r.get::<i64,_>("cancellation_requested")!=0,"error_category":r.get::<Option<String>,_>("error_category"),"error_message":r.get::<Option<String>,_>("error_message"),"created_at":r.get::<String,_>("created_at"),"updated_at":r.get::<String,_>("updated_at"),"finished_at":r.get::<Option<String>,_>("finished_at")})).collect::<Vec<_>>();
    Ok(axum::Json(json!({"items":items})))
}
async fn cancel_job(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let changed=sqlx::query("UPDATE jobs SET cancellation_requested=1,updated_at=? WHERE id=? AND status IN ('queued','running','retrying')").bind(Utc::now().to_rfc3339()).bind(&id).execute(&state.db).await?.rows_affected();
    if changed == 0 {
        return Err(ApiError::conflict("Job is not cancelable"));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "job.cancel",
        "job",
        Some(&id),
        "success",
        json!({}),
    )
    .await?;
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
struct AuditPageQuery {
    before: Option<i64>,
}

async fn list_audit(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(page): Query<AuditPageQuery>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    Ok(axum::Json(audit_page(&state.db, page.before).await?))
}

async fn audit_page(db: &SqlitePool, before: Option<i64>) -> ApiResult<Value> {
    const PAGE_SIZE: usize = 200;
    let max_id = match before {
        Some(id) if id > 0 => id - 1,
        Some(_) => return Err(ApiError::bad_request("Audit cursor must be positive")),
        None => i64::MAX,
    };
    let mut rows = sqlx::query("SELECT id,actor_type,actor_id,action,target_type,target_id,outcome,detail_json,created_at FROM audit_events WHERE id <= ? ORDER BY id DESC LIMIT ?")
        .bind(max_id)
        .bind((PAGE_SIZE + 1) as i64)
        .fetch_all(db)
        .await?;
    let next_before = if rows.len() > PAGE_SIZE {
        rows.pop();
        rows.last().map(|row| row.get::<i64, _>("id").to_string())
    } else {
        None
    };
    let items=rows.into_iter().map(|r|json!({"id":r.get::<i64,_>("id"),"actor_type":r.get::<String,_>("actor_type"),"actor_id":r.get::<Option<String>,_>("actor_id"),"action":r.get::<String,_>("action"),"target_type":r.get::<String,_>("target_type"),"target_id":r.get::<Option<String>,_>("target_id"),"outcome":r.get::<String,_>("outcome"),"detail":serde_json::from_str::<Value>(r.get::<String,_>("detail_json").as_str()).unwrap_or(json!({})),"created_at":r.get::<String,_>("created_at")})).collect::<Vec<_>>();
    Ok(json!({"items":items,"next_before":next_before}))
}

async fn list_notifications(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    Ok(axum::Json(crate::notifications::history(&state).await?))
}

async fn queue_test_notification(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<StatusCode> {
    require_auth(&headers, &state, true).await?;
    if state.config.notification_target.is_none() {
        return Err(ApiError::conflict(
            "Configure an HTTPS notification receiver first",
        ));
    }
    if !crate::notifications::test_delivery(&state.db).await? {
        return Err(ApiError::too_many_requests(
            "Wait 10 seconds before sending another test",
        ));
    }
    Ok(StatusCode::ACCEPTED)
}

async fn project_branch_previews(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    Ok(axum::Json(
        crate::branch_previews::overview(&state.db, &id).await?,
    ))
}

async fn configure_branch_previews(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::Json(input): axum::Json<crate::branch_previews::SettingsInput>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    if input.enabled {
        let template = input
            .template_id
            .as_deref()
            .ok_or_else(|| ApiError::bad_request("Select a preview template environment"))?;
        let prefix = input.branch_prefix.as_deref().unwrap_or("").trim();
        if !crate::branch_previews::valid_prefix(prefix) {
            return Err(ApiError::bad_request(
                "Use a branch prefix such as preview/",
            ));
        }
        let hours = input
            .ttl_hours
            .filter(|value| (1..=168).contains(value))
            .ok_or_else(|| ApiError::bad_request("Enter a lifetime from 1 to 168 hours"))?;
        if !crate::branch_previews::save(&state.db, &id, template, prefix, hours).await? {
            return Err(ApiError::conflict(
                "Select a Dockerfile or command environment, or a Local k3s Kubernetes environment",
            ));
        }
    } else {
        sqlx::query("DELETE FROM branch_preview_settings WHERE project_id=?")
            .bind(&id)
            .execute(&state.db)
            .await?;
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "preview.configure",
        "project",
        Some(&id),
        "success",
        json!({"enabled":input.enabled}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn retry_kubernetes_preview_review(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((project, environment, failed_job)): Path<(String, String, String)>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let job = crate::kubernetes_previews::retry_review(
        &mut transaction, &project, &environment, &failed_job,
    )
    .await?
    .ok_or_else(|| ApiError::conflict("This preview review is no longer eligible for retry. Refresh the preview and check its status."))?;
    audit(
        &mut *transaction,
        "user",
        Some(&user.user_id),
        "preview.review.retry",
        "environment",
        Some(&environment),
        "success",
        json!({"failed_job_id":failed_job,"job_id":job}),
    )
    .await?;
    transaction.commit().await?;
    jobs::announce_queued(&state, &job);
    Ok(StatusCode::ACCEPTED)
}

async fn retry_kubernetes_preview_deployment(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((project, environment, failed_job)): Path<(String, String, String)>,
) -> ApiResult<(StatusCode, axum::Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let deployment = crate::kubernetes_previews::failed_deployment(
        &mut transaction, &project, &environment, &failed_job,
    )
    .await?
    .ok_or_else(|| ApiError::conflict("This preview deployment is no longer eligible for retry. Refresh the preview and check its status."))?;
    apply_kubernetes_plan_on(
        state,
        user,
        deployment.cluster_id,
        ApplyApplicationInput {
            manifest: None,
            environment_id: Some(environment),
            branch_review_id: Some(deployment.branch_review_id),
            plan_hash: Some(deployment.manifest_hash),
        },
        None,
        transaction,
    )
    .await
}

async fn expire_branch_preview(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((id, environment)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let user = require_auth(&headers, &state, true).await?;
    if !crate::branch_previews::expire(&state.db, &id, &environment).await? {
        return Err(ApiError::not_found("Branch preview not found"));
    }
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "preview.expire",
        "environment",
        Some(&environment),
        "success",
        json!({}),
    )
    .await?;
    Ok(StatusCode::ACCEPTED)
}

async fn require_regular_environment(state: &AppState, environment: &str) -> ApiResult<()> {
    let is_preview: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM branch_previews WHERE environment_id=?)")
            .bind(environment)
            .fetch_one(&state.db)
            .await?;
    if is_preview {
        return Err(ApiError::conflict(
            "Branch previews are managed by GitHub pushes and expiration",
        ));
    }
    Ok(())
}

async fn require_regular_release(state: &AppState, release: &str) -> ApiResult<()> {
    let environment: Option<String> =
        sqlx::query_scalar("SELECT environment_id FROM releases WHERE id=?")
            .bind(release)
            .fetch_optional(&state.db)
            .await?;
    if let Some(environment) = environment {
        require_regular_environment(state, &environment).await?;
    }
    Ok(())
}

async fn list_project_webhook_deliveries(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> ApiResult<axum::Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let deliveries = sqlx::query(
        "SELECT delivery_id,ref_name,commit_sha,sender,result,release_id,received_at
         FROM webhook_deliveries
         WHERE provider='github' AND project_id=?
         ORDER BY received_at DESC,id DESC LIMIT 25",
    )
    .bind(project_id)
    .fetch_all(&state.db)
    .await?;
    Ok(axum::Json(json!({"items": rows_json(deliveries, &[
        "delivery_id", "ref_name", "commit_sha", "sender", "result", "release_id", "received_at"
    ])})))
}

async fn github_webhook(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    body: Bytes,
) -> ApiResult<StatusCode> {
    let delivery = headers
        .get("x-github-delivery")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ApiError::bad_request("Missing GitHub delivery ID"))?;
    let event = headers
        .get("x-github-event")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ApiError::bad_request("Missing GitHub event type"))?;
    if !matches!(event, "push" | "pull_request") {
        return Ok(StatusCode::ACCEPTED);
    }
    let repository = sqlx::query(
        "SELECT r.provider_repository_id,r.owner,r.name FROM projects p JOIN repositories r ON r.id=p.repository_id WHERE p.id=?",
    )
    .bind(&project_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("Project not found"))?;
    let secret_row=sqlx::query("SELECT nonce,ciphertext FROM secrets WHERE scope_type='project' AND scope_id=? AND name='github_webhook_secret'").bind(&project_id).fetch_optional(&state.db).await?.ok_or_else(||ApiError::forbidden("Webhook secret is not configured"))?;
    let secret = state
        .vault
        .decrypt(secret_row.get("nonce"), secret_row.get("ciphertext"))?;
    let signature = headers
        .get("x-hub-signature-256")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("sha256="))
        .and_then(|v| hex::decode(v).ok())
        .ok_or_else(|| ApiError::forbidden("Invalid webhook signature"))?;
    let mut mac = Hmac::<Sha256>::new_from_slice(&secret)
        .map_err(|_| ApiError::forbidden("Invalid webhook secret"))?;
    mac.update(&body);
    mac.verify_slice(&signature)
        .map_err(|_| ApiError::forbidden("Webhook signature mismatch"))?;
    let duplicate: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM webhook_deliveries WHERE provider='github' AND delivery_id=?",
    )
    .bind(delivery)
    .fetch_one(&state.db)
    .await?;
    if duplicate > 0 {
        return Ok(StatusCode::OK);
    }
    let payload: Value =
        serde_json::from_slice(&body).map_err(|_| ApiError::bad_request("Invalid JSON payload"))?;
    let repository_id = payload.pointer("/repository/id").map(|v| v.to_string());
    let expected_id: Option<String> = repository.get("provider_repository_id");
    if !webhook_repository_matches(
        expected_id.as_deref(),
        repository.get("owner"),
        repository.get("name"),
        &payload,
    ) {
        return Err(ApiError::forbidden(
            "Webhook repository does not match this project",
        ));
    }
    if event == "pull_request" {
        if let Some(event) =
            crate::kubernetes_previews::Event::from_payload(&project_id, delivery, &payload)
        {
            crate::kubernetes_previews::handle(&state, event).await?;
        }
        return Ok(StatusCode::ACCEPTED);
    }
    let ref_name = payload.get("ref").and_then(Value::as_str).unwrap_or("");
    let Some(branch) = ref_name.strip_prefix("refs/heads/") else {
        return Ok(StatusCode::ACCEPTED);
    };
    let sender = payload
        .pointer("/sender/login")
        .and_then(Value::as_str)
        .unwrap_or("github");
    let deleted = payload["deleted"] == true;
    let sha = payload.get("after").and_then(Value::as_str).unwrap_or("");
    if !deleted {
        validate_sha(sha)?;
    }
    let normalized_sha = sha.to_ascii_lowercase();
    let preview = crate::branch_previews::Push {
        project: &project_id,
        branch,
        reference: ref_name,
        commit: (!deleted).then_some(normalized_sha.as_str()),
        delivery,
        repository: repository_id.as_deref(),
        sender,
    };
    if let Some(duplicate) = crate::branch_previews::handle_push(&state, preview).await? {
        return Ok(if duplicate {
            StatusCode::OK
        } else {
            StatusCode::ACCEPTED
        });
    }
    if deleted {
        return Ok(StatusCode::ACCEPTED);
    }
    let queued_review =
        queue_pushed_branch_reviews(&state, &project_id, ref_name, &sha.to_ascii_lowercase())
            .await?;
    let env=sqlx::query("SELECT e.id,e.docker_destination_id,d.status docker_destination_status FROM environments e JOIN projects p ON p.id=e.project_id LEFT JOIN docker_destinations d ON d.id=e.docker_destination_id WHERE p.id=? AND e.runtime_engine='docker' AND e.trigger_mode='push' AND p.status!='pending_deletion' AND (?=e.branch_pattern OR ?=('refs/heads/'||e.branch_pattern)) LIMIT 1").bind(&project_id).bind(ref_name).bind(ref_name).fetch_optional(&state.db).await?;
    let (result, release_id) = if let Some(env) = env {
        let environment_id: String = env.get("id");
        let docker_destination_id: Option<String> = env.get("docker_destination_id");
        if docker_destination_id.is_some()
            && env
                .get::<Option<String>, _>("docker_destination_status")
                .as_deref()
                != Some("connected")
        {
            return Err(ApiError::conflict(
                "Test the selected Docker destination successfully before accepting a release",
            ));
        }
        let project = sqlx::query(
            "SELECT source_strategy_version,source_strategy_json FROM projects WHERE id=?",
        )
        .bind(&project_id)
        .fetch_one(&state.db)
        .await?;
        let source_config: Option<String> = project.get("source_strategy_json");
        let source_config = source_config.ok_or_else(|| {
            ApiError::conflict("Select and validate a source strategy before accepting webhooks")
        })?;
        let source_config_version = project.get::<i64, _>("source_strategy_version");
        let secret_snapshot = secret_snapshot(&state, &environment_id, Some(ref_name)).await?;
        let rid = Uuid::now_v7().to_string();
        let now = Utc::now().to_rfc3339();
        let inserted=sqlx::query("INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,secret_names_json,docker_destination_id,created_at,updated_at) VALUES (?,?,?,?,?,?,'webhook','queued',?,?,?,?,?,?) ON CONFLICT(environment_id,commit_sha,source_config_version) DO NOTHING").bind(&rid).bind(&project_id).bind(&environment_id).bind(sha).bind(ref_name).bind(sender).bind(source_config_version).bind(source_config).bind(secret_snapshot).bind(docker_destination_id).bind(&now).bind(&now).execute(&state.db).await?;
        if inserted.rows_affected() == 0 {
            ("ignored_duplicate_release", None)
        } else {
            let existing:Option<String>=sqlx::query_scalar("SELECT id FROM releases WHERE environment_id=? AND status='queued' AND id<>? ORDER BY created_at DESC LIMIT 1").bind(&environment_id).bind(&rid).fetch_optional(&state.db).await?;
            if let Some(old) = existing {
                sqlx::query("UPDATE releases SET status='superseded',updated_at=? WHERE id=?")
                    .bind(Utc::now().to_rfc3339())
                    .bind(&old)
                    .execute(&state.db)
                    .await?;
                sqlx::query("UPDATE jobs SET cancellation_requested=1,updated_at=? WHERE job_type='release.pipeline' AND json_extract(payload_json,'$.release_id')=? AND status IN ('queued','retrying')")
                    .bind(Utc::now().to_rfc3339()).bind(old).execute(&state.db).await?;
            }
            sqlx::query("INSERT INTO release_events(release_id,to_status,message,created_at) VALUES (?,'queued','Release queued by GitHub webhook',?)")
                .bind(&rid).bind(&now).execute(&state.db).await?;
            jobs::enqueue(
                &state,
                "release.pipeline",
                json!({"release_id":rid}),
                &format!("release.pipeline:{rid}"),
            )
            .await?;
            ("queued", Some(rid))
        }
    } else if queued_review {
        ("queued_kubernetes_review", None)
    } else {
        ("ignored_no_environment", None)
    };
    sqlx::query(
        "INSERT INTO webhook_deliveries
         (id,provider,delivery_id,event_type,repository_id,ref_name,sender,result,received_at,project_id,commit_sha,release_id)
         VALUES (?,'github',?,?,?,?,?,?,?,?,?,?) ON CONFLICT(provider,delivery_id) DO NOTHING",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(delivery)
    .bind(event)
    .bind(repository_id)
    .bind(ref_name)
    .bind(sender)
    .bind(result)
    .bind(Utc::now().to_rfc3339())
    .bind(&project_id)
    .bind(sha.to_ascii_lowercase())
    .bind(release_id)
    .execute(&state.db)
    .await?;
    Ok(StatusCode::ACCEPTED)
}

async fn queue_pushed_branch_reviews(
    state: &AppState,
    project_id: &str,
    ref_name: &str,
    sha: &str,
) -> ApiResult<bool> {
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let environments: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM environments
        WHERE project_id=? AND runtime_engine='kubernetes' AND trigger_mode='push'
        AND (branch_pattern=? OR 'refs/heads/'||branch_pattern=?)",
    )
    .bind(project_id)
    .bind(ref_name)
    .bind(ref_name)
    .fetch_all(&mut *transaction)
    .await?;
    let mut job_ids = Vec::new();
    let mut matched = false;
    for environment_id in environments {
        if let Some(source) =
            kubernetes_source::current_source(&mut transaction, &environment_id).await?
        {
            let (_, job_id, queued) =
                kubernetes_source::queue(&mut transaction, source, Some(sha)).await?;
            matched = true;
            if queued {
                job_ids.push(job_id);
            }
        }
    }
    transaction.commit().await?;
    for job_id in job_ids {
        jobs::announce_queued(state, &job_id);
    }
    Ok(matched)
}

fn webhook_repository_matches(
    expected_id: Option<&str>,
    expected_owner: &str,
    expected_repository: &str,
    payload: &Value,
) -> bool {
    if let Some(expected_id) = expected_id {
        return payload
            .pointer("/repository/id")
            .map(Value::to_string)
            .as_deref()
            == Some(expected_id);
    }
    let expected_name = format!("{expected_owner}/{expected_repository}");
    payload
        .pointer("/repository/full_name")
        .and_then(Value::as_str)
        .is_some_and(|name| name.eq_ignore_ascii_case(&expected_name))
}

fn rows_json(rows: Vec<sqlx::sqlite::SqliteRow>, columns: &[&str]) -> Vec<Value> {
    rows.iter().map(|row| row_json(row, columns)).collect()
}

fn row_json(row: &sqlx::sqlite::SqliteRow, columns: &[&str]) -> Value {
    Value::Object(
        columns
            .iter()
            .map(|column| {
                let value = row
                    .try_get::<Option<String>, _>(*column)
                    .ok()
                    .flatten()
                    .map(Value::String)
                    .unwrap_or(Value::Null);
                ((*column).into(), value)
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn kubernetes_bulk_write_preserves_secret_reference_and_rolls_back() {
        use super::{StatusCode, write_kubernetes_scope_binding};
        use crate::kubernetes_variables::Binding;
        use sqlx::Connection;
        let mut connection = sqlx::SqliteConnection::connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&mut connection).await.unwrap();
        sqlx::query("INSERT INTO project_groups(id,name,created_at,updated_at) VALUES ('project','Project','now','now')")
            .execute(&mut connection).await.unwrap();
        let owners = (None, Some("project"));
        let reference = Binding::Secret {
            secret: "runtime".into(),
            key: "token".into(),
        };
        write_kubernetes_scope_binding(&mut connection, owners, "dev", "TOKEN", &reference, false)
            .await
            .unwrap();

        let plain = Binding::Plain {
            value: "fixture".into(),
        };
        let mut transaction = connection.begin().await.unwrap();
        write_kubernetes_scope_binding(&mut transaction, owners, "dev", "ADDED", &plain, true)
            .await
            .unwrap();
        let error =
            write_kubernetes_scope_binding(&mut transaction, owners, "dev", "TOKEN", &plain, true)
                .await
                .unwrap_err();
        assert_eq!(error.status, StatusCode::CONFLICT);
        transaction.rollback().await.unwrap();
        let rows = sqlx::query_as::<_, (String, String)>(
            "SELECT runtime_name,binding_json FROM kubernetes_variable_links",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        assert_eq!(
            rows,
            vec![("TOKEN".into(), serde_json::to_string(&reference).unwrap())]
        );
    }

    #[tokio::test]
    async fn audit_cursor_pages_without_overlap_after_new_events_arrive() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        sqlx::query("WITH RECURSIVE events(n) AS (VALUES(1) UNION ALL SELECT n + 1 FROM events WHERE n < 205) INSERT INTO audit_events(actor_type,action,target_type,outcome,created_at) SELECT 'system','test.event','project','success','now' FROM events")
            .execute(&pool)
            .await
            .unwrap();

        let first = super::audit_page(&pool, None).await.unwrap();
        assert_eq!(first["items"].as_array().unwrap().len(), 200);
        let before = first["next_before"].as_str().unwrap().parse().unwrap();
        assert_eq!(before, 6);
        sqlx::query("INSERT INTO audit_events(actor_type,action,target_type,outcome,created_at) VALUES ('system','test.new','project','success','now')")
            .execute(&pool)
            .await
            .unwrap();

        let second = super::audit_page(&pool, Some(before)).await.unwrap();
        let ids = second["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| event["id"].as_i64().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(ids, [5, 4, 3, 2, 1]);
        assert!(second["next_before"].is_null());
        assert!(super::audit_page(&pool, Some(0)).await.is_err());
    }

    use super::*;

    #[tokio::test]
    async fn docker_scope_import_preserves_build_mode_and_applies_atomically() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        sqlx::query("INSERT INTO project_groups(id,name,created_at,updated_at) VALUES ('group','Group','now','now')")
            .execute(&pool).await.unwrap();
        let vault = SecretVault::ephemeral();
        let import = |branch, items| {
            save_scoped_variable_import(
                &pool,
                &vault,
                VariableScope::ProjectGroup,
                "group",
                branch,
                items,
            )
        };
        let item = |name: &str, value: &str, use_at_build| NamedEnvironmentVariable {
            name: name.into(),
            value: value.into(),
            use_at_build,
        };
        import("", vec![item("TOKEN", "default", None)])
            .await
            .unwrap();
        import("feature/api", vec![item("TOKEN", "old", Some(true))])
            .await
            .unwrap();
        import(
            "feature/api",
            vec![
                item("TOKEN", "replacement", None),
                item("MODE", "strict", None),
            ],
        )
        .await
        .unwrap();

        let error = import(
            "feature/api",
            vec![
                item("PARTIAL", "valid", None),
                item("BAD-NAME", "invalid", None),
            ],
        )
        .await
        .unwrap_err();
        assert_eq!(error.status, StatusCode::BAD_REQUEST);
        let rows = sqlx::query(
            "SELECT l.branch,l.runtime_name,l.use_at_build,s.nonce,s.ciphertext
             FROM deployment_variable_links l JOIN secrets s ON s.id=l.secret_id
             ORDER BY l.branch,l.runtime_name",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let values = rows
            .iter()
            .map(|row| {
                let nonce: Vec<u8> = row.get("nonce");
                let ciphertext: Vec<u8> = row.get("ciphertext");
                (
                    row.get::<&str, _>("branch"),
                    row.get::<&str, _>("runtime_name"),
                    row.get::<bool, _>("use_at_build"),
                    vault.decrypt(&nonce, &ciphertext).unwrap().to_vec(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            values,
            [
                ("", "TOKEN", false, b"default".to_vec()),
                ("feature/api", "MODE", false, b"strict".to_vec()),
                ("feature/api", "TOKEN", true, b"replacement".to_vec()),
            ]
        );
    }

    #[tokio::test]
    async fn deployment_variables_resolve_from_environment_branch_source_and_group() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO project_groups(id,name,created_at,updated_at) VALUES
               ('group','Group','now','now'),('private','Other group','now','now');
             INSERT INTO projects(id,slug,name,group_id,created_at,updated_at) VALUES
               ('web','web','Web','group','now','now'),
               ('worker','worker','Worker','group','now','now'),
               ('other','other','Other','private','now','now');
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at) VALUES
               ('web-dev','web','Development','dev','refs/heads/dev','now','now'),
               ('web-prod','web','Production','prod','main','now','now'),
               ('worker-dev','worker','Development','dev','dev','now','now'),
               ('other-dev','other','Development','dev','dev','now','now');
             INSERT INTO secrets(id,scope_type,name,nonce,ciphertext,created_at,updated_at) VALUES
               ('shared','group_variable','shared',X'00',X'01','now','now'),
               ('branch','group_variable','branch',X'00',X'02','now','now'),
               ('source','project_variable','source',X'00',X'03','now','now'),
               ('override','project_variable','override',X'00',X'04','now','now'),
               ('local','environment_variable','local',X'00',X'05','now','now');
             INSERT INTO deployment_variable_links(project_id,group_id,branch,runtime_name,secret_id,use_at_build) VALUES
               (NULL,'group','','API_URL','shared',0),
               (NULL,'group','dev','API_URL','branch',1),
               ('web',NULL,'','API_URL','source',0),
               ('web',NULL,'dev','API_URL','override',0);
             INSERT INTO environment_secret_links(environment_id,runtime_name,secret_id,use_at_build)
               VALUES ('web-dev','API_URL','local',0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        for (environment, expected, origin, build) in [
            ("web-dev", "local", "environment", 0),
            ("web-prod", "source", "project_default", 0),
            ("worker-dev", "branch", "group_branch", 1),
        ] {
            let rows = effective_variable_rows(&pool, environment, None)
                .await
                .unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].get::<String, _>("secret_id"), expected);
            assert_eq!(rows[0].get::<String, _>("origin"), origin);
            assert_eq!(rows[0].get::<i64, _>("use_at_build"), build);
        }
        assert!(
            effective_variable_rows(&pool, "other-dev", None)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            effective_variable_rows(&pool, "web-prod", Some("refs/heads/dev"))
                .await
                .unwrap()[0]
                .get::<String, _>("secret_id"),
            "override"
        );
        sqlx::query("DELETE FROM environment_secret_links WHERE environment_id='web-dev'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            effective_variable_rows(&pool, "web-dev", None)
                .await
                .unwrap()[0]
                .get::<String, _>("secret_id"),
            "override"
        );
        sqlx::query("DELETE FROM deployment_variable_links WHERE secret_id='override'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            effective_variable_rows(&pool, "web-dev", None)
                .await
                .unwrap()[0]
                .get::<String, _>("secret_id"),
            "branch"
        );
    }

    #[test]
    fn release_pipeline_reports_named_stage_outcomes_and_durations() {
        let release = json!({"status":"ready","error_category":null,"error_message":null});
        let events = vec![
            json!({"to_status":"fetching","created_at":"2026-11-24T10:00:00Z"}),
            json!({"to_status":"validating","created_at":"2026-11-24T10:00:02Z"}),
            json!({"to_status":"building","created_at":"2026-11-24T10:00:03Z"}),
            json!({"to_status":"built","created_at":"2026-11-24T10:00:13Z"}),
            json!({"to_status":"staging","created_at":"2026-11-24T10:00:14Z"}),
            json!({"to_status":"verifying","created_at":"2026-11-24T10:00:18Z"}),
            json!({"to_status":"ready","created_at":"2026-11-24T10:00:20Z"}),
        ];
        let jobs = vec![json!({"job_type":"release.pipeline","attempts":1,"max_attempts":3})];

        let pipeline = build_release_pipeline(&release, &events, &jobs);
        let stages = pipeline["stages"].as_array().unwrap();

        assert_eq!(stages.len(), 6);
        assert_eq!(stages[0]["id"], "source");
        assert_eq!(stages[0]["state"], "succeeded");
        assert_eq!(stages[0]["duration_ms"], 2_000);
        assert_eq!(stages[2]["id"], "build");
        assert_eq!(stages[2]["duration_ms"], 10_000);
        assert_eq!(stages[4]["state"], "succeeded");
        assert_eq!(stages[5]["state"], "queued");
        assert_eq!(stages[5]["attempt"], 0);
        assert_eq!(pipeline["active_stage"], Value::Null);
    }

    #[test]
    fn release_pipeline_surfaces_a_terminal_promotion_job_failure() {
        let release = json!({"status":"promoting","error_category":null,"error_message":null});
        let events = vec![
            json!({"to_status":"fetching","created_at":"2026-11-24T10:00:00Z"}),
            json!({"to_status":"validating","created_at":"2026-11-24T10:00:02Z"}),
            json!({"to_status":"building","created_at":"2026-11-24T10:00:03Z"}),
            json!({"to_status":"built","created_at":"2026-11-24T10:00:13Z"}),
            json!({"to_status":"staging","created_at":"2026-11-24T10:00:14Z"}),
            json!({"to_status":"verifying","created_at":"2026-11-24T10:00:18Z"}),
            json!({"to_status":"ready","created_at":"2026-11-24T10:00:20Z"}),
            json!({"to_status":"promoting","created_at":"2026-11-24T10:00:21Z"}),
        ];
        let jobs = vec![
            json!({"job_type":"release.pipeline","status":"succeeded","attempts":1,"max_attempts":1}),
            json!({
                "job_type":"release.promote",
                "status":"failed",
                "attempts":3,
                "max_attempts":3,
                "error_category":"execution",
                "error_message":"nginx reload rejected the candidate",
                "finished_at":"2026-11-24T10:00:30Z"
            }),
        ];

        let pipeline = build_release_pipeline(&release, &events, &jobs);
        let promote = &pipeline["stages"][5];

        assert_eq!(promote["state"], "failed");
        assert_eq!(promote["attempt"], 3);
        assert_eq!(promote["duration_ms"], 9_000);
        assert_eq!(promote["failure"]["category"], "execution");
        assert_eq!(
            promote["failure"]["message"],
            "nginx reload rejected the candidate"
        );
        assert_eq!(pipeline["active_stage"], "promote");
        assert_eq!(pipeline["status"], "failed");
    }

    #[test]
    fn release_pipeline_preserves_retry_context_for_the_active_stage() {
        let release = json!({"status":"promoting","error_category":null,"error_message":null});
        let events = vec![json!({"to_status":"promoting","created_at":"2026-11-24T10:00:21Z"})];
        let jobs = vec![json!({
            "job_type":"release.promote",
            "status":"retrying",
            "attempts":2,
            "max_attempts":3,
            "next_retry_at":"2026-11-24T10:00:40Z"
        })];

        let pipeline = build_release_pipeline(&release, &events, &jobs);
        let promote = &pipeline["stages"][5];

        assert_eq!(promote["state"], "running");
        assert_eq!(promote["job_status"], "retrying");
        assert_eq!(promote["attempt"], 2);
        assert_eq!(promote["max_attempts"], 3);
        assert_eq!(promote["next_retry_at"], "2026-11-24T10:00:40Z");
    }

    #[test]
    fn release_pipeline_marks_the_interrupted_stage_canceled() {
        let release = json!({
            "status":"canceled",
            "error_category":null,
            "error_message":null,
            "finished_at":"2026-11-24T10:00:08Z"
        });
        let events = vec![
            json!({"to_status":"fetching","created_at":"2026-11-24T10:00:00Z"}),
            json!({"to_status":"canceled","created_at":"2026-11-24T10:00:08Z"}),
        ];
        let jobs = vec![json!({
            "job_type":"release.pipeline",
            "status":"canceled",
            "attempts":1,
            "max_attempts":1,
            "finished_at":"2026-11-24T10:00:08Z"
        })];

        let pipeline = build_release_pipeline(&release, &events, &jobs);
        let stages = pipeline["stages"].as_array().unwrap();

        assert_eq!(stages[0]["state"], "canceled");
        assert_eq!(stages[0]["duration_ms"], 8_000);
        assert_eq!(stages[1]["state"], "skipped");
        assert_eq!(stages[5]["state"], "skipped");
        assert_eq!(pipeline["active_stage"], "source");
        assert_eq!(pipeline["status"], "canceled");
    }

    #[test]
    fn release_pipeline_pins_failure_to_the_last_started_stage() {
        let release = json!({
            "status":"failed",
            "error_category":"build_failed",
            "error_message":"npm exited with status 1",
            "finished_at":"2026-11-24T10:00:13Z"
        });
        let events = vec![
            json!({"to_status":"fetching","created_at":"2026-11-24T10:00:00Z"}),
            json!({"to_status":"validating","created_at":"2026-11-24T10:00:02Z"}),
            json!({"to_status":"building","created_at":"2026-11-24T10:00:03Z"}),
        ];
        let jobs = vec![json!({"job_type":"release.pipeline","attempts":3,"max_attempts":3})];

        let pipeline = build_release_pipeline(&release, &events, &jobs);
        let stages = pipeline["stages"].as_array().unwrap();

        assert_eq!(stages[0]["state"], "succeeded");
        assert_eq!(stages[1]["state"], "succeeded");
        assert_eq!(stages[2]["state"], "failed");
        assert_eq!(stages[2]["failure"]["category"], "build_failed");
        assert_eq!(stages[2]["failure"]["message"], "npm exited with status 1");
        assert_eq!(stages[2]["duration_ms"], 10_000);
        assert_eq!(stages[2]["attempt"], 3);
        assert_eq!(stages[3]["state"], "skipped");
        assert_eq!(stages[5]["state"], "skipped");
        assert_eq!(pipeline["active_stage"], "build");
    }

    #[test]
    fn release_job_events_are_assigned_to_the_active_stage() {
        let events = vec![
            json!({"to_status":"fetching","created_at":"2026-11-24T10:00:00Z"}),
            json!({"to_status":"validating","created_at":"2026-11-24T10:00:02Z"}),
            json!({"to_status":"building","created_at":"2026-11-24T10:00:03Z"}),
            json!({"to_status":"verifying","created_at":"2026-11-24T10:00:05Z"}),
            json!({"to_status":"failed","created_at":"2026-11-24T10:00:08Z"}),
        ];

        assert_eq!(
            release_stage_for_event("release.pipeline", "2026-11-24T10:00:04Z", &events),
            "build"
        );
        assert_eq!(
            release_stage_for_event("release.promote", "2026-11-24T10:00:04Z", &events),
            "promote"
        );
        assert_eq!(
            release_stage_for_event("release.pipeline", "2026-11-24T10:00:08Z", &events),
            "verify"
        );
    }

    #[test]
    fn compose_log_targets_are_named_sorted_and_bounded() {
        let parsed =
            parse_compose_log_targets("b12\tworker\na34\tweb\ninvalid\nc56\tworker\n\tmissing\n");
        assert_eq!(
            parsed,
            vec![
                ("a34".into(), "web".into()),
                ("b12".into(), "worker".into()),
                ("c56".into(), "worker".into())
            ]
        );

        let oversized = (0..80)
            .map(|index| format!("id{index}\tservice{index}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(parse_compose_log_targets(&oversized).len(), 64);
    }

    #[test]
    fn secure_cookie_flags_follow_the_public_scheme() {
        let secure = session_cookie("token", true, 60)
            .to_str()
            .unwrap()
            .to_owned();
        let local = session_cookie("token", false, 60)
            .to_str()
            .unwrap()
            .to_owned();
        assert!(secure.contains("; Secure"));
        assert!(secure.contains("; HttpOnly"));
        assert!(secure.contains("; SameSite=Strict"));
        assert!(!local.contains("; Secure"));
    }

    #[test]
    fn webhook_payload_is_bound_to_the_configured_repository() {
        let payload = json!({"repository":{"id":42,"full_name":"Acme/API"}});
        assert!(webhook_repository_matches(None, "acme", "api", &payload));
        assert!(webhook_repository_matches(
            Some("42"),
            "other",
            "repo",
            &payload
        ));
        assert!(!webhook_repository_matches(
            Some("43"),
            "acme",
            "api",
            &payload
        ));
        assert!(!webhook_repository_matches(None, "acme", "web", &payload));
    }

    #[test]
    fn credential_input_is_bounded_before_password_hashing() {
        assert!(validate_credentials("owner", "short").is_err());
        assert!(validate_credentials("owner", &"x".repeat(257)).is_err());
        assert!(validate_credentials("owner", "a safe passphrase").is_ok());
    }

    #[test]
    fn voidauth_groups_are_bounded_and_manual_actions_are_explicit() {
        let groups = normalize_allowed_groups(Some(vec![
            " platform ".into(),
            "security".into(),
            "platform".into(),
        ]))
        .unwrap();
        assert_eq!(groups, vec!["platform", "security"]);
        assert!(normalize_allowed_groups(Some(vec!["".into()])).is_err());
        assert!(normalize_allowed_groups(Some(vec!["x".repeat(129)])).is_err());
        assert!(normalize_allowed_groups(Some(vec!["team".into(); 33])).is_err());

        let action = voidauth_manual_action("app.example.test", "/admin", &groups);
        assert_eq!(action["blocking"], true);
        assert_eq!(action["target"], "app.example.test/admin");
        assert_eq!(action["groups"], json!(["platform", "security"]));
        assert_eq!(action["steps"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn host_trust_boundary_requires_https_and_every_confirmation() {
        let complete = SecurityBoundaryRecord {
            attestations: SecurityBoundaryAttestations {
                tls_proxy_restricted: true,
                managed_ports_firewalled: true,
                docker_authority_restricted: true,
                docker_config_protected: true,
            },
            confirmed_by: Some("owner".into()),
            confirmed_at: Some("2026-11-24T00:00:00Z".into()),
        };
        assert_eq!(
            security_boundary_status("https://deploy.example.test", false, complete.clone())["ready"],
            true
        );
        assert_eq!(
            security_boundary_status("http://localhost:8080", false, complete)["ready"],
            false
        );
        assert_eq!(
            security_boundary_status(
                "https://deploy.example.test",
                false,
                SecurityBoundaryRecord::default()
            )["ready"],
            false
        );
    }

    #[test]
    fn setup_origins_and_host_addresses_are_strictly_validated() {
        assert_eq!(
            validate_public_url("https://deploy.example.com/").unwrap(),
            "https://deploy.example.com"
        );
        assert!(validate_public_url("http://localhost:8080").is_ok());
        assert!(validate_public_url("http://deploy.example.com").is_err());
        assert!(validate_public_url("https://user@example.com").is_err());
        assert!(validate_public_url("https://example.com/admin").is_err());
        assert_eq!(
            validate_host_address("192.168.1.20").unwrap(),
            "192.168.1.20"
        );
        assert!(validate_host_address("host.example.com").is_err());
    }

    #[test]
    fn remote_docker_context_names_are_explicit_and_cli_safe() {
        assert_eq!(
            validate_docker_context_name("edge-prod_1.example").unwrap(),
            "edge-prod_1.example"
        );
        assert!(validate_docker_context_name("default").is_err());
        assert!(validate_docker_context_name("").is_err());
        assert!(validate_docker_context_name("edge/server").is_err());
        assert!(validate_docker_context_name("--host=tcp://evil").is_err());
    }

    #[test]
    fn first_run_claim_requires_the_exact_out_of_band_token() {
        assert!(verify_setup_token(
            "correct-test-setup-token-value",
            "correct-test-setup-token-value"
        ));
        assert!(!verify_setup_token(
            "correct-test-setup-token-value",
            "incorrect-test-setup-token"
        ));
        assert!(!verify_setup_token("correct-test-setup-token-value", ""));
    }

    #[test]
    fn integration_urls_reject_credential_injection_and_github_impersonation() {
        assert_eq!(
            validate_integration_url("github", Some("https://api.github.com/")).unwrap(),
            "https://api.github.com"
        );
        assert!(
            validate_integration_url("github", Some("https://api.github.com.evil.test")).is_err()
        );
        assert!(
            validate_integration_url("nginx_ui", Some("http://admin:secret@proxy.internal"))
                .is_err()
        );
        assert!(
            validate_integration_url("nginx_ui", Some("http://proxy.internal:8080/api")).is_ok()
        );
    }

    #[test]
    fn repository_clone_url_is_bound_to_github_identity() {
        let mut input = ProjectInput {
            name: "API".into(),
            slug: "api".into(),
            description: None,
            group_id: None,
            repository: RepositoryInput {
                provider: "github".into(),
                owner: "acme".into(),
                name: "api".into(),
                clone_url: "https://github.com/acme/api.git".into(),
                default_branch: None,
                private: None,
                integration_id: None,
            },
            source_strategy: None,
            initial_environment: None,
        };
        assert!(validate_project_input(&input).is_ok());
        input.repository.clone_url = "https://github.com@attacker.example/acme/api.git".into();
        assert!(validate_project_input(&input).is_err());
        input.repository.clone_url = "https://github.com/acme/other.git".into();
        assert!(validate_project_input(&input).is_err());
    }

    #[test]
    fn environment_readiness_targets_and_bounds_are_strictly_validated() {
        let mut input = EnvironmentInput {
            name: "Production".into(),
            slug: "production".into(),
            branch_pattern: "main".into(),
            trigger_mode: Some("push".into()),
            auto_deploy: Some(false),
            approval_required: Some(true),
            preview_policy: Some("candidate".into()),
            health_path: Some("/health/ready?deep=true".into()),
            readiness_timeout_seconds: Some(120),
            retention_count: Some(5),
            resource_limits: Some(json!({})),
            docker_destination_id: None,
            runtime_engine: Some("docker".into()),
            cluster_id: None,
            kubernetes_namespace: None,
        };
        assert!(validate_environment(&input).is_ok());

        input.health_path = Some("https://attacker.example/health".into());
        assert!(validate_environment(&input).is_err());
        input.health_path = Some("//attacker.example/health".into());
        assert!(validate_environment(&input).is_err());
        input.health_path = Some("/health".into());
        input.readiness_timeout_seconds = Some(901);
        assert!(validate_environment(&input).is_err());
        input.readiness_timeout_seconds = Some(120);
        input.retention_count = Some(0);
        assert!(validate_environment(&input).is_err());
        input.retention_count = Some(5);
        input.trigger_mode = Some("schedule".into());
        assert!(validate_environment(&input).is_err());
        input.trigger_mode = Some("manual".into());
        assert!(validate_environment(&input).is_ok());
        input.preview_policy = Some("privileged".into());
        assert!(validate_environment(&input).is_err());
    }

    #[test]
    fn environment_runtime_placement_is_exclusive_and_namespace_scoped() {
        let mut input = EnvironmentInput {
            name: "Production".into(),
            slug: "production".into(),
            branch_pattern: "main".into(),
            trigger_mode: Some("push".into()),
            auto_deploy: Some(false),
            approval_required: Some(true),
            preview_policy: Some("candidate".into()),
            health_path: Some("/health".into()),
            readiness_timeout_seconds: Some(120),
            retention_count: Some(5),
            resource_limits: Some(json!({})),
            docker_destination_id: None,
            runtime_engine: Some("kubernetes".into()),
            cluster_id: Some("cluster-1".into()),
            kubernetes_namespace: Some("studio-production".into()),
        };
        assert!(validate_environment(&input).is_ok());

        input.docker_destination_id = Some("docker-1".into());
        assert!(validate_environment(&input).is_err());
        input.docker_destination_id = None;
        for namespace in ["kube-system", "kube-vendor", "deplj-system-acceptance"] {
            input.kubernetes_namespace = Some(namespace.into());
            assert!(validate_environment(&input).is_err());
        }
        input.kubernetes_namespace = Some("studio-production".into());
        input.cluster_id = None;
        assert!(validate_environment(&input).is_err());

        input.runtime_engine = Some("docker".into());
        input.docker_destination_id = Some("docker-1".into());
        input.cluster_id = None;
        input.kubernetes_namespace = None;
        assert!(validate_environment(&input).is_ok());
    }

    #[test]
    fn kubernetes_log_paths_accept_only_dns_resource_names() {
        assert!(validate_kubernetes_path_name("studio-prod", "Namespace", false).is_ok());
        assert!(validate_kubernetes_path_name("studio-web-74d9.1", "Pod name", true).is_ok());
        for invalid in [
            "-pod",
            "Pod",
            "pod/name",
            "pod name",
            "pod..name",
            "--namespace",
        ] {
            assert!(validate_kubernetes_path_name(invalid, "Pod name", true).is_err());
        }
        assert!(validate_kubernetes_path_name("namespace.with-dot", "Namespace", false).is_err());
    }

    #[test]
    fn cluster_overview_explains_unhealthy_workloads() {
        let resources = json!({"items":[
            {"kind":"Node","metadata":{"name":"edge-1"},"status":{"conditions":[{"type":"Ready","status":"True"}]}},
            {"kind":"ReplicaSet","metadata":{"name":"api-abc","namespace":"prod","ownerReferences":[{"kind":"Deployment","name":"api"}]}},
            {"kind":"Pod","metadata":{"name":"api-1","namespace":"prod","ownerReferences":[{"kind":"ReplicaSet","name":"api-abc"}]},"spec":{"nodeName":"edge-1"},"status":{"phase":"Running","conditions":[{"type":"Ready","status":"False"}],"containerStatuses":[{"state":{"waiting":{"reason":"CrashLoopBackOff"}}}]}},
            {"kind":"Deployment","metadata":{"name":"api","namespace":"prod"},"spec":{"replicas":2},"status":{"readyReplicas":1}},
            {"kind":"Service","metadata":{"name":"api","namespace":"prod"}},
            {"kind":"HorizontalPodAutoscaler","metadata":{"name":"api","namespace":"prod"},"spec":{"scaleTargetRef":{"apiVersion":"apps/v1","kind":"Deployment","name":"api"},"minReplicas":2,"maxReplicas":8,"metrics":[{"type":"Resource","resource":{"name":"cpu","target":{"type":"Utilization","averageUtilization":70}}}]},"status":{"currentReplicas":3,"desiredReplicas":4,"currentMetrics":[{"type":"Resource","resource":{"name":"cpu","current":{"averageUtilization":82}}}],"conditions":[{"type":"ScalingActive","status":"True"}]}}
        ]});
        let overview = build_cluster_overview(&resources, Some("edge-1 250m 25% 1Gi 50%\n"), "all");
        assert_eq!(overview.pointer("/summary/nodes/ready"), Some(&json!(1)));
        assert_eq!(overview.pointer("/summary/pods/warning"), Some(&json!(1)));
        assert_eq!(
            overview.pointer("/capacity/cpu_percent"),
            Some(&json!(25.0))
        );
        assert_eq!(overview["issues"].as_array().map(Vec::len), Some(2));
        assert_eq!(overview.pointer("/topology/counts/Pod"), Some(&json!(1)));
        assert_eq!(overview.pointer("/nodes/0/name"), Some(&json!("edge-1")));
        assert_eq!(overview.pointer("/nodes/0/pods"), Some(&json!(1)));
        assert_eq!(overview.pointer("/pods/0/node"), Some(&json!("edge-1")));
        assert_eq!(overview.pointer("/pods/0/workload"), Some(&json!("api")));
        assert_eq!(
            overview.pointer("/capabilities/automatic_scaling"),
            Some(&json!(true))
        );
        assert_eq!(
            overview.pointer("/autoscalers/0/metrics/0/current_utilization"),
            Some(&json!(82))
        );
        assert_eq!(
            overview.pointer("/autoscalers/0/metrics/0/target_utilization"),
            Some(&json!(70))
        );
        assert_eq!(
            overview.pointer("/autoscalers/0/desired_replicas"),
            Some(&json!(4))
        );

        let without_metrics = build_cluster_overview(&resources, None, "all");
        assert_eq!(
            without_metrics.pointer("/capabilities/automatic_scaling"),
            Some(&json!(false))
        );
        assert_eq!(
            without_metrics.pointer("/autoscalers/0/metrics_available"),
            Some(&json!(false))
        );
    }

    #[test]
    fn metrics_server_plan_is_version_compatible_and_never_implicit() {
        let k132 = build_metrics_server_plan(
            "cluster-1",
            "Edge",
            "kubernetes",
            "external",
            "k3s",
            Some("v1.32.3+k3s1"),
        );
        assert_eq!(k132.pointer("/release/version"), Some(&json!("v0.8.1")));
        assert_eq!(k132.pointer("/compatible"), Some(&json!(true)));
        assert_eq!(
            k132.pointer("/requires_explicit_action"),
            Some(&json!(true))
        );
        assert_eq!(
            k132.pointer("/release/sha256"),
            Some(&json!(
                "4a672c4891902573a3ff753cece5de1bf1f55dd053403dfec39df9d1636b7ff1"
            ))
        );
        let k134 = build_metrics_server_plan(
            "cluster-2",
            "Core",
            "kubernetes",
            "external",
            "generic",
            Some("v1.34.0"),
        );
        assert_eq!(k134.pointer("/release/version"), Some(&json!("v0.9.1")));
        let unknown = build_metrics_server_plan(
            "cluster-3",
            "Unknown",
            "kubernetes",
            "external",
            "generic",
            None,
        );
        assert_eq!(unknown.pointer("/compatible"), Some(&json!(false)));
        assert_eq!(unknown["steps"].as_array().map(Vec::len), Some(0));
    }

    #[test]
    fn cluster_distribution_detection_prefers_observed_signals_without_guessing() {
        let k3s = detect_kubernetes_distribution(Some("v1.32.3+k3s1"), None, "generic");
        assert_eq!(k3s["distribution"], "k3s");
        assert_eq!(k3s["source"], "server_version");
        assert_eq!(k3s["confidence"], "strong");

        let eks_nodes = json!({"items":[{"metadata":{"labels":{"eks.amazonaws.com/nodegroup":"workers"}},"status":{"nodeInfo":{"osImage":"Bottlerocket"}}}]});
        let eks = detect_kubernetes_distribution(Some("v1.31.4"), Some(&eks_nodes), "generic");
        assert_eq!(eks["distribution"], "eks");
        assert_eq!(eks["source"], "node_metadata");

        let operator_selected = detect_kubernetes_distribution(Some("v1.31.4"), None, "kubeadm");
        assert_eq!(operator_selected["distribution"], "kubeadm");
        assert_eq!(operator_selected["confidence"], "unverified");

        let unknown = detect_kubernetes_distribution(Some("v1.31.4"), None, "generic");
        assert_eq!(unknown["distribution"], "generic");
        assert_eq!(unknown["source"], "not_detected");
        assert_eq!(unknown["confidence"], "unknown");
    }

    #[tokio::test]
    async fn disconnect_removes_only_deplj_connection_records() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("disconnect.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect(&url)
            .await
            .unwrap();
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        sqlx::query("INSERT INTO secrets(id,scope_type,scope_id,name,nonce,ciphertext,created_at,updated_at) VALUES ('secret-1','cluster','cluster-1','kubeconfig',X'00',X'01','now','now')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO clusters(id,name,provider,ownership_class,distribution,kubeconfig_secret_id,status,created_at,updated_at) VALUES ('cluster-1','External cluster','kubernetes','external','k3s','secret-1','connected','now','now')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO kubernetes_applications(id,cluster_id,application,namespace,manifest_yaml,manifest_hash,status,created_at,updated_at) VALUES ('app-1','cluster-1','web','prod','---','hash','ready','now','now')")
            .execute(&pool).await.unwrap();

        let summary = disconnect_cluster_records(&pool, "cluster-1")
            .await
            .unwrap();
        assert_eq!(summary.ownership_class, "external");
        assert_eq!(summary.applications_removed, 1);
        assert_eq!(summary.secrets_removed, 1);
        let cluster_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM clusters")
            .fetch_one(&pool)
            .await
            .unwrap();
        let application_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM kubernetes_applications")
                .fetch_one(&pool)
                .await
                .unwrap();
        let secret_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM secrets")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!((cluster_count, application_count, secret_count), (0, 0, 0));
    }

    #[tokio::test]
    async fn disconnect_is_blocked_while_an_application_is_applying() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("busy-disconnect.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect(&url)
            .await
            .unwrap();
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        sqlx::query("INSERT INTO clusters(id,name,provider,ownership_class,distribution,status,created_at,updated_at) VALUES ('cluster-1','External cluster','kubernetes','external','generic','connected','now','now')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO kubernetes_applications(id,cluster_id,application,namespace,manifest_yaml,manifest_hash,status,created_at,updated_at) VALUES ('app-1','cluster-1','web','prod','---','hash','applying','now','now')")
            .execute(&pool).await.unwrap();

        let error = disconnect_cluster_records(&pool, "cluster-1")
            .await
            .unwrap_err();
        assert_eq!(error.status, StatusCode::CONFLICT);
        let cluster_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM clusters")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(cluster_count, 1);
    }

    #[tokio::test]
    async fn application_apply_is_locked_to_the_environment_runtime_boundary() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("application-placement.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect(&url)
            .await
            .unwrap();
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        sqlx::query("INSERT INTO projects(id,slug,name,status,created_at,updated_at) VALUES ('project-1','studio','Studio','active','now','now')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO clusters(id,name,provider,ownership_class,distribution,status,created_at,updated_at) VALUES ('cluster-1','Edge one','kubernetes','external','k3s','connected','now','now'),('cluster-2','Edge two','kubernetes','external','generic','connected','now','now')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO environments(id,project_id,name,slug,branch_pattern,runtime_engine,cluster_id,kubernetes_namespace,created_at,updated_at) VALUES ('env-k8s','project-1','Production','production','main','kubernetes','cluster-1','studio-production','now','now'),('env-docker','project-1','Staging','staging','main','docker',NULL,NULL,'now','now')")
            .execute(&pool).await.unwrap();

        let accepted = validate_application_environment_placement(
            &mut pool.acquire().await.unwrap(),
            Some("env-k8s".into()),
            "cluster-1",
            "studio",
            "studio-production",
        )
        .await
        .unwrap();
        assert_eq!(accepted.as_deref(), Some("env-k8s"));

        for result in [
            validate_application_environment_placement(
                &mut pool.acquire().await.unwrap(),
                Some("env-k8s".into()),
                "cluster-2",
                "studio",
                "studio-production",
            )
            .await,
            validate_application_environment_placement(
                &mut pool.acquire().await.unwrap(),
                Some("env-k8s".into()),
                "cluster-1",
                "studio",
                "other-namespace",
            )
            .await,
            validate_application_environment_placement(
                &mut pool.acquire().await.unwrap(),
                Some("env-k8s".into()),
                "cluster-1",
                "other-project",
                "studio-production",
            )
            .await,
            validate_application_environment_placement(
                &mut pool.acquire().await.unwrap(),
                Some("env-docker".into()),
                "cluster-1",
                "studio",
                "studio-production",
            )
            .await,
        ] {
            assert!(result.is_err());
        }
    }

    #[tokio::test]
    async fn disconnect_is_blocked_while_an_environment_uses_the_cluster() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("assigned-disconnect.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect(&url)
            .await
            .unwrap();
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        sqlx::query("INSERT INTO projects(id,slug,name,status,created_at,updated_at) VALUES ('project-1','studio','Studio','active','now','now')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO clusters(id,name,provider,ownership_class,distribution,status,created_at,updated_at) VALUES ('cluster-1','Edge','kubernetes','external','k3s','connected','now','now')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO environments(id,project_id,name,slug,branch_pattern,runtime_engine,cluster_id,kubernetes_namespace,created_at,updated_at) VALUES ('env-1','project-1','Production','production','main','kubernetes','cluster-1','studio-production','now','now')")
            .execute(&pool).await.unwrap();

        let error = disconnect_cluster_records(&pool, "cluster-1")
            .await
            .unwrap_err();
        assert_eq!(error.status, StatusCode::CONFLICT);
        let cluster_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM clusters")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(cluster_count, 1);
    }

    #[tokio::test]
    async fn managed_cluster_cannot_use_external_disconnect() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("managed-disconnect.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect(&url)
            .await
            .unwrap();
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        sqlx::query("INSERT INTO clusters(id,name,provider,ownership_class,distribution,status,created_at,updated_at) VALUES ('cluster-1','Managed','kubernetes','external','k3s','connected','now','now')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO managed_cluster_installations(cluster_id,helper_instance_id,lifecycle_status,k3s_version,k3s_sha256,created_at,updated_at) VALUES ('cluster-1','helper-1','healthy','v1.37.2+k3s1','265b3ee6a3198ef14033c63ef46cbb32370d83795199fb6d1b01f21575eddbda','now','now')")
            .execute(&pool).await.unwrap();
        sqlx::query("UPDATE clusters SET ownership_class='managed' WHERE id='cluster-1'")
            .execute(&pool)
            .await
            .unwrap();

        let error = disconnect_cluster_records(&pool, "cluster-1")
            .await
            .unwrap_err();
        assert_eq!(error.status, StatusCode::CONFLICT);
        assert!(error.message.contains("reviewed uninstall"));
    }

    #[tokio::test]
    async fn managed_registration_is_staged_before_ownership_promotion() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("managed-registration.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect(&url)
            .await
            .unwrap();
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        let input = ManagedClusterRegistrationInput {
            cluster_id: "018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0010".into(),
            name: "Managed home".into(),
            operation_id: "018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0011".into(),
            plan_id: "a".repeat(64),
            advertise_address: "192.168.1.30".parse().unwrap(),
            confirmation: format!(
                "register:{}:{}:{}",
                "018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0011",
                "a".repeat(64),
                "018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0010"
            ),
        };
        validate_managed_registration_input(&input).unwrap();
        let profile = kubernetes::KubeconfigProfile {
            context_name: "deplj-managed".into(),
            server_url: "https://192.168.1.30:6443".into(),
            auth_mode: "token".into(),
        };
        begin_managed_registration(&pool, &input, &profile, vec![1; 24], vec![2; 48])
            .await
            .unwrap();
        assert!(pending_managed_registration(&pool, &input).await.unwrap());
        let staged = sqlx::query("SELECT c.ownership_class,c.status,m.lifecycle_status,s.ciphertext FROM clusters c JOIN managed_cluster_installations m ON m.cluster_id=c.id JOIN secrets s ON s.id=c.kubeconfig_secret_id WHERE c.id=?")
            .bind(&input.cluster_id).fetch_one(&pool).await.unwrap();
        assert_eq!(staged.get::<String, _>("ownership_class"), "external");
        assert_eq!(staged.get::<String, _>("status"), "not_tested");
        assert_eq!(staged.get::<String, _>("lifecycle_status"), "installing");
        assert_eq!(staged.get::<Vec<u8>, _>("ciphertext"), vec![2; 48]);

        finalize_managed_registration(&pool, &input).await.unwrap();
        let finished = sqlx::query("SELECT c.ownership_class,c.status,m.lifecycle_status,m.current_operation_json FROM clusters c JOIN managed_cluster_installations m ON m.cluster_id=c.id WHERE c.id=?")
            .bind(&input.cluster_id).fetch_one(&pool).await.unwrap();
        assert_eq!(finished.get::<String, _>("ownership_class"), "managed");
        assert_eq!(finished.get::<String, _>("status"), "connected");
        assert_eq!(finished.get::<String, _>("lifecycle_status"), "healthy");
        assert!(
            finished
                .get::<String, _>("current_operation_json")
                .contains("succeeded")
        );
    }

    #[tokio::test]
    async fn managed_application_placement_requires_an_applied_namespace_grant() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("managed-namespace-grant.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect(&url)
            .await
            .unwrap();
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        let cluster_id = "018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0010";
        sqlx::query("INSERT INTO projects(id,slug,name,status,created_at,updated_at) VALUES ('project-1','studio','Studio','active','now','now')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO clusters(id,name,provider,ownership_class,distribution,status,created_at,updated_at) VALUES (?,'Managed','kubernetes','external','k3s','connected','now','now')")
            .bind(cluster_id).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO managed_cluster_installations(cluster_id,helper_instance_id,lifecycle_status,k3s_version,k3s_sha256,created_at,updated_at) VALUES (?,'helper-namespace','healthy','v1.37.2+k3s1',?,'now','now')")
            .bind(cluster_id).bind("a".repeat(64)).execute(&pool).await.unwrap();
        sqlx::query("UPDATE clusters SET ownership_class='managed' WHERE id=?")
            .bind(cluster_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO environments(id,project_id,name,slug,branch_pattern,runtime_engine,cluster_id,kubernetes_namespace,created_at,updated_at) VALUES ('env-1','project-1','Production','production','main','kubernetes',?,'studio-production','now','now')")
            .bind(cluster_id).execute(&pool).await.unwrap();

        let error = validate_application_environment_placement(
            &mut pool.acquire().await.unwrap(),
            Some("env-1".into()),
            cluster_id,
            "studio",
            "studio-production",
        )
        .await
        .unwrap_err();
        assert_eq!(error.status, StatusCode::CONFLICT);
        assert!(error.message.contains("Grant this managed cluster"));
        assert!(
            !has_applied_namespace_grant(&pool, cluster_id, "studio-production")
                .await
                .unwrap()
        );

        sqlx::query("INSERT INTO managed_cluster_namespace_grants(cluster_id,namespace,plan_id,manifest_sha256,status,checks_json,applied_at,created_at,updated_at) VALUES (?,'studio-production',?,?,'applied','[]','now','now','now')")
            .bind(cluster_id).bind("b".repeat(64)).bind("c".repeat(64)).execute(&pool).await.unwrap();
        assert!(
            !has_applied_namespace_grant(&pool, cluster_id, "studio-production")
                .await
                .unwrap()
        );
        let current = host_namespace::plan_namespace_grant(PlanNamespaceGrantInput {
            cluster_id: cluster_id.into(),
            namespace: "studio-production".into(),
        })
        .unwrap();
        sqlx::query("UPDATE managed_cluster_namespace_grants SET plan_id=?,manifest_sha256=? WHERE cluster_id=? AND namespace='studio-production'")
            .bind(current.plan_id)
            .bind(current.manifest_sha256)
            .bind(cluster_id)
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            has_applied_namespace_grant(&pool, cluster_id, "studio-production")
                .await
                .unwrap()
        );
        assert_eq!(
            validate_application_environment_placement(
                &mut pool.acquire().await.unwrap(),
                Some("env-1".into()),
                cluster_id,
                "studio",
                "studio-production",
            )
            .await
            .unwrap(),
            Some("env-1".into())
        );
        assert!(
            validate_application_environment_placement(
                &mut pool.acquire().await.unwrap(),
                None,
                cluster_id,
                "studio",
                "studio-production",
            )
            .await
            .unwrap_err()
            .message
            .contains("assigned project environment")
        );

        let duplicate = sqlx::query("INSERT INTO environments(id,project_id,name,slug,branch_pattern,runtime_engine,cluster_id,kubernetes_namespace,created_at,updated_at) VALUES ('env-2','project-1','Duplicate','duplicate','other','kubernetes',?,'studio-production','now','now')")
            .bind(cluster_id).execute(&pool).await;
        assert!(duplicate.is_err());
    }

    #[test]
    fn cluster_topology_connects_ingress_service_workload_and_pod() {
        let resources = json!({"items":[
            {"kind":"Ingress","metadata":{"name":"web","namespace":"prod"},"spec":{"rules":[{"http":{"paths":[{"backend":{"service":{"name":"web"}}}]}}]}},
            {"kind":"Service","metadata":{"name":"web","namespace":"prod"},"spec":{"selector":{"app":"web"}}},
            {"kind":"Deployment","metadata":{"name":"web","namespace":"prod"},"spec":{"replicas":1,"template":{"metadata":{"labels":{"app":"web"}}}},"status":{"readyReplicas":1}},
            {"kind":"ReplicaSet","metadata":{"name":"web-abc","namespace":"prod","ownerReferences":[{"kind":"Deployment","name":"web"}]}},
            {"kind":"Pod","metadata":{"name":"web-abc-1","namespace":"prod","ownerReferences":[{"kind":"ReplicaSet","name":"web-abc"}]},"status":{"phase":"Running","conditions":[{"type":"Ready","status":"True"}]}}
        ]});
        let overview = build_cluster_overview(&resources, None, "all");
        let edges = overview
            .pointer("/topology/edges")
            .and_then(Value::as_array)
            .unwrap();
        assert!(edges.iter().any(
            |edge| edge["source"] == "prod/Ingress/web" && edge["target"] == "prod/Service/web"
        ));
        assert!(
            edges.iter().any(|edge| edge["source"] == "prod/Service/web"
                && edge["target"] == "prod/Deployment/web")
        );
        assert!(
            edges
                .iter()
                .any(|edge| edge["source"] == "prod/Deployment/web"
                    && edge["target"] == "prod/Pod/web-abc-1")
        );
    }

    #[test]
    fn live_cluster_warnings_become_actionable_central_issues() {
        let resources = json!({"items":[
            {"kind":"Deployment","metadata":{"name":"worker","namespace":"studio"},"spec":{"replicas":1},"status":{"readyReplicas":0}},
            {"kind":"ReplicaSet","metadata":{"name":"worker-abc","namespace":"studio","ownerReferences":[{"kind":"Deployment","name":"worker"}]}},
            {"kind":"Pod","metadata":{"name":"worker-1","namespace":"studio","ownerReferences":[{"kind":"ReplicaSet","name":"worker-abc"}]},"status":{"phase":"Running","conditions":[{"type":"Ready","status":"False"}],"containerStatuses":[{"state":{"waiting":{"reason":"CrashLoopBackOff"}}}]}}
        ]});
        let overview = build_cluster_overview(&resources, None, "all");
        let issues = cluster_observation_issues("edge/one", "Edge one", &overview);
        assert_eq!(issues.len(), 1);
        assert!(issues.iter().all(|issue| issue["kind"] == "cluster"));
        assert!(issues.iter().all(|issue| {
            issue["href"]
                .as_str()
                .is_some_and(|href| href.starts_with("/topology?cluster=edge%2Fone"))
        }));
        assert!(
            issues
                .iter()
                .any(|issue| issue["title"] == "Deployment worker needs attention")
        );
    }

    #[test]
    fn demo_cluster_overview_can_focus_a_namespace() {
        let overview = demo_cluster_overview("orbit-prod");
        assert!(
            overview["workloads"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["namespace"] == "orbit-prod")
        );
        assert_eq!(overview["namespaces"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn project_kubernetes_runtime_keeps_only_used_nodes_and_visible_issues() {
        let overview = json!({
            "observed_at":"now",
            "summary":{"nodes":{"total":3,"ready":2}},
            "workloads":[{"name":"studio-web","kind":"Deployment"}],
            "pods":[{"name":"studio-web-a","node":"edge-2","ready":true}],
            "nodes":[
                {"name":"edge-1","ready":true},
                {"name":"edge-2","ready":true},
                {"name":"edge-3","ready":false}
            ],
            "issues":[
                {"title":"Visible","resource":"studio-web"},
                {"title":"Other namespace","resource":"billing-api"},
                {"title":"Namespace level"}
            ]
        });
        let runtime = project_kubernetes_runtime_view(&overview);
        assert_eq!(runtime["nodes"].as_array().map(Vec::len), Some(1));
        assert_eq!(runtime.pointer("/nodes/0/name"), Some(&json!("edge-2")));
        assert_eq!(runtime["issues"].as_array().map(Vec::len), Some(2));
        assert_eq!(runtime.pointer("/node_pool/total"), Some(&json!(3)));
    }

    #[test]
    fn project_xray_health_classifies_only_actionable_states() {
        for status in [
            "failed",
            "error",
            "critical",
            "unhealthy",
            "warning",
            "drifted",
            "manual_action_required",
            "canceled",
        ] {
            assert!(
                xray_needs_attention(status),
                "{status} should need attention"
            );
        }
        for status in ["active", "healthy", "built", "configured", "succeeded"] {
            assert!(!xray_needs_attention(status), "{status} should be healthy");
        }
    }

    #[test]
    fn project_xray_secret_nodes_never_contain_plaintext_values() {
        let node = xray_node(
            "secret-binding:production:DATABASE_URL",
            "Secret binding",
            "DATABASE_URL",
            "healthy",
            "dependency",
            "Runtime only",
            "Encrypted project configuration",
            json!({"secret_id":"secret-1","secret_name":"Database URL","value_exposed":false}),
            Some("/projects/project-1/secrets"),
        );
        assert_eq!(node["metadata"]["value_exposed"], false);
        assert!(node.to_string().find("postgres://").is_none());
    }
}
