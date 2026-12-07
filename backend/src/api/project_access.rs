use super::{
    ApiError, ApiResult, AppState, UserSession, audit, enqueue_promotion, jobs,
    require_auth_with_demo_policy, rows_json, validate_credentials,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use chrono::{Duration, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqliteConnection;
use uuid::Uuid;

use crate::security::{hash_password, random_token, token_hash};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/accept-invitation", post(accept_invitation))
        .route(
            "/project-groups/{group}/access",
            get(list_access).post(grant_access),
        )
        .route(
            "/project-groups/{group}/access/members/{user}",
            put(set_role).delete(revoke_member),
        )
        .route(
            "/project-groups/{group}/access/invitations/{invite}",
            axum::routing::delete(revoke_invitation),
        )
        .route(
            "/project-groups/{group}/releases/{release}/promote",
            post(promote),
        )
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Role {
    Viewer,
    Operator,
    Admin,
}

impl Role {
    fn as_str(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Operator => "operator",
            Self::Admin => "admin",
        }
    }
}

pub(super) async fn membership(
    connection: &mut SqliteConnection,
    group: &str,
    user: &str,
) -> ApiResult<String> {
    sqlx::query_scalar("SELECT role FROM project_memberships WHERE group_id=? AND user_id=?")
        .bind(group)
        .bind(user)
        .fetch_optional(connection)
        .await?
        .ok_or_else(|| ApiError::not_found("Project not found"))
}

async fn require_access_manager(
    connection: &mut SqliteConnection,
    group: &str,
    user: &UserSession,
) -> ApiResult<()> {
    if user.role == "owner" {
        return super::ensure_project_group_exists(connection, Some(group)).await;
    }
    if user.role == "member" && membership(connection, group, &user.user_id).await? == "admin" {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "Project administrator access is required",
    ))
}

fn restrict_admin_role(user: &UserSession, role: &str) -> ApiResult<()> {
    if role == "admin" && user.role != "owner" {
        return Err(ApiError::forbidden(
            "Only the installation owner manages project administrators",
        ));
    }
    Ok(())
}

async fn list_access(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(group): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = require_auth_with_demo_policy(&headers, &state, false, false).await?;
    let mut tx = state.db.begin().await?;
    require_access_manager(&mut tx, &group, &user).await?;
    let members = sqlx::query(
        "SELECT u.id,u.username,m.role FROM project_memberships m JOIN users u ON u.id=m.user_id
         WHERE m.group_id=? ORDER BY u.username",
    )
    .bind(&group)
    .fetch_all(&mut *tx)
    .await?;
    let invitations = sqlx::query(
        "SELECT id,username,role,expires_at FROM project_invitations
         WHERE group_id=? AND expires_at>? ORDER BY username",
    )
    .bind(&group)
    .bind(Utc::now().to_rfc3339())
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({
        "members": rows_json(members, &["id","username","role"]),
        "invitations": rows_json(invitations, &["id","username","role","expires_at"]),
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GrantInput {
    username: String,
    role: Role,
}

async fn grant_access(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(group): Path<String>,
    Json(input): Json<GrantInput>,
) -> ApiResult<Response> {
    let actor = require_auth_with_demo_policy(&headers, &state, true, false).await?;
    let username = input.username.trim();
    if !(3..=64).contains(&username.len()) || username.chars().any(char::is_control) {
        return Err(ApiError::bad_request("Username must be 3 to 64 characters"));
    }
    let role = input.role.as_str();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    require_access_manager(&mut tx, &group, &actor).await?;
    restrict_admin_role(&actor, role)?;
    let account =
        sqlx::query_as::<_, (String, String)>("SELECT id,role FROM users WHERE username=?")
            .bind(username)
            .fetch_optional(&mut *tx)
            .await?;
    let reserved_role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM project_invitations WHERE group_id=? AND username=? AND expires_at>?",
    )
    .bind(&group)
    .bind(username)
    .bind(Utc::now().to_rfc3339())
    .fetch_optional(&mut *tx)
    .await?;
    restrict_admin_role(&actor, reserved_role.as_deref().unwrap_or_default())?;
    let now = Utc::now();
    sqlx::query(
        "DELETE FROM project_invitations WHERE expires_at<=? OR (group_id=? AND username=?)",
    )
    .bind(now.to_rfc3339())
    .bind(&group)
    .bind(username)
    .execute(&mut *tx)
    .await?;

    let (action, result) = if let Some((id, account_role)) = account {
        if account_role != "member" {
            return Err(ApiError::conflict(
                "This account already has installation access",
            ));
        }
        let inserted = sqlx::query(
            "INSERT INTO project_memberships(group_id,user_id,role) VALUES (?,?,?)
             ON CONFLICT(group_id,user_id) DO NOTHING",
        )
        .bind(&group)
        .bind(id)
        .bind(role)
        .execute(&mut *tx)
        .await?;
        if inserted.rows_affected() == 0 {
            return Err(ApiError::conflict("This user already has a project role"));
        }
        (
            "project_access.grant",
            json!({"username":username,"role":role}),
        )
    } else {
        let token = random_token(32);
        let expires_at = (now + Duration::hours(24)).to_rfc3339();
        sqlx::query("INSERT INTO project_invitations(id,group_id,username,role,token_hash,expires_at) VALUES (?,?,?,?,?,?)")
            .bind(Uuid::now_v7().to_string())
            .bind(&group)
            .bind(username)
            .bind(role)
            .bind(token_hash(&token))
            .bind(&expires_at)
            .execute(&mut *tx)
            .await?;
        (
            "project_access.invite",
            json!({"username":username,"role":role,"token":token,"expires_at":expires_at}),
        )
    };
    record_access(
        &mut tx,
        &actor,
        action,
        &group,
        json!({"username":username,"role":role}),
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(result),
    )
        .into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AcceptInput {
    token: String,
    password: String,
}

async fn accept_invitation(
    State(state): State<AppState>,
    Json(input): Json<AcceptInput>,
) -> ApiResult<Json<Value>> {
    if state.config.demo_mode {
        return Err(ApiError::forbidden(
            "Invitations are unavailable in simulation mode",
        ));
    }
    if input.token.len() != 43 {
        return Err(invalid_invitation());
    }
    let hash = token_hash(&input.token);
    let username: String = sqlx::query_scalar(
        "SELECT username FROM project_invitations WHERE token_hash=? AND expires_at>?",
    )
    .bind(&hash)
    .bind(Utc::now().to_rfc3339())
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(invalid_invitation)?;
    validate_credentials(&username, &input.password)?;
    let password_hash = tokio::task::spawn_blocking(move || hash_password(&input.password))
        .await
        .map_err(anyhow::Error::from)??;

    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let now = Utc::now().to_rfc3339();
    let (group, username, role): (String, String, String) = sqlx::query_as(
        "DELETE FROM project_invitations WHERE token_hash=? AND expires_at>?
         RETURNING group_id,username,role",
    )
    .bind(hash)
    .bind(&now)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(invalid_invitation)?;
    let id = Uuid::now_v7().to_string();
    let inserted = sqlx::query(
        "INSERT INTO users(id,username,password_hash,role,created_at,updated_at)
         VALUES (?,?,?,'member',?,?) ON CONFLICT(username) DO NOTHING",
    )
    .bind(&id)
    .bind(&username)
    .bind(password_hash)
    .bind(&now)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() == 0 {
        return Err(ApiError::conflict(
            "This username is already registered. Ask the owner to grant your account access.",
        ));
    }
    sqlx::query("INSERT INTO project_memberships(group_id,user_id,role) VALUES (?,?,?)")
        .bind(&group)
        .bind(&id)
        .bind(&role)
        .execute(&mut *tx)
        .await?;
    audit(
        &mut *tx,
        "user",
        Some(&id),
        "project_access.accept",
        "project_group",
        Some(&group),
        "success",
        json!({"role":role}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"username":username})))
}

fn invalid_invitation() -> ApiError {
    ApiError::not_found("This invitation is invalid, expired, or already used")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleInput {
    role: Role,
}

async fn set_role(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, user)): Path<(String, String)>,
    Json(input): Json<RoleInput>,
) -> ApiResult<StatusCode> {
    let actor = require_auth_with_demo_policy(&headers, &state, true, false).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    require_access_manager(&mut tx, &group, &actor).await?;
    let role = input.role.as_str();
    restrict_admin_role(&actor, role)?;
    let previous = membership(&mut tx, &group, &user).await?;
    restrict_admin_role(&actor, &previous)?;
    let changed =
        sqlx::query("UPDATE project_memberships SET role=? WHERE group_id=? AND user_id=?")
            .bind(role)
            .bind(&group)
            .bind(&user)
            .execute(&mut *tx)
            .await?;
    if changed.rows_affected() == 0 {
        return Err(ApiError::not_found("Project member not found"));
    }
    record_access(
        &mut tx,
        &actor,
        "project_access.role",
        &group,
        json!({"user_id":user,"role":role}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn revoke_member(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, user)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let actor = require_auth_with_demo_policy(&headers, &state, true, false).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    require_access_manager(&mut tx, &group, &actor).await?;
    let previous = membership(&mut tx, &group, &user).await?;
    restrict_admin_role(&actor, &previous)?;
    let removed = sqlx::query("DELETE FROM project_memberships WHERE group_id=? AND user_id=?")
        .bind(&group)
        .bind(&user)
        .execute(&mut *tx)
        .await?;
    if removed.rows_affected() == 0 {
        return Err(ApiError::not_found("Project member not found"));
    }
    record_access(
        &mut tx,
        &actor,
        "project_access.revoke",
        &group,
        json!({"user_id":user}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn revoke_invitation(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, invite)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let actor = require_auth_with_demo_policy(&headers, &state, true, false).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    require_access_manager(&mut tx, &group, &actor).await?;
    let (username, role): (String, String) = sqlx::query_as(
        "DELETE FROM project_invitations WHERE group_id=? AND id=? RETURNING username,role",
    )
    .bind(&group)
    .bind(&invite)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("Invitation not found"))?;
    restrict_admin_role(&actor, &role)?;
    record_access(
        &mut tx,
        &actor,
        "project_access.invitation_revoke",
        &group,
        json!({"username":username}),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn record_access(
    connection: &mut SqliteConnection,
    actor: &UserSession,
    action: &str,
    group: &str,
    detail: Value,
) -> ApiResult<()> {
    audit(
        connection,
        "user",
        Some(&actor.user_id),
        action,
        "project_group",
        Some(group),
        "success",
        detail,
    )
    .await?;
    Ok(())
}

async fn promote(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path((group, release)): Path<(String, String)>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = require_auth_with_demo_policy(&headers, &state, true, false).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    if user.role == "member" {
        if !matches!(
            membership(&mut tx, &group, &user.user_id).await?.as_str(),
            "operator" | "admin"
        ) {
            return Err(ApiError::forbidden(
                "Only a project operator can promote a release",
            ));
        }
    } else {
        super::require_owner(user.clone())?;
    }
    let belongs: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM releases r JOIN projects p ON p.id=r.project_id
          JOIN environments e ON e.id=r.environment_id AND e.project_id=p.id
          WHERE r.id=? AND p.group_id=? AND p.status!='pending_deletion')",
    )
    .bind(&release)
    .bind(&group)
    .fetch_one(&mut *tx)
    .await?;
    if !belongs {
        return Err(ApiError::not_found("Release not found"));
    }
    let job = enqueue_promotion(&mut tx, &user, &release).await?;
    tx.commit().await?;
    jobs::announce_queued(&state, &job);
    Ok((StatusCode::ACCEPTED, Json(json!({"job_id":job}))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::{Request, header},
    };
    use std::{
        path::PathBuf,
        sync::{Arc, atomic::AtomicI64},
    };
    use tower::ServiceExt;

    struct Session {
        cookie: String,
        csrf: String,
    }

    async fn request(
        app: &Router,
        method: &str,
        path: &str,
        session: Option<&Session>,
        body: Value,
    ) -> (StatusCode, Value, Option<Session>) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(session) = session {
            req = req
                .header(header::COOKIE, &session.cookie)
                .header("x-csrf-token", &session.csrf);
        }
        let response = app
            .clone()
            .oneshot(req.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let cookie = response.headers().get(header::SET_COOKIE).map(|value| {
            value
                .to_str()
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .to_owned()
        });
        let bytes = to_bytes(response.into_body(), 1_048_576).await.unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        let session = cookie.map(|cookie| Session {
            cookie,
            csrf: value["csrf_token"].as_str().unwrap_or_default().into(),
        });
        (status, value, session)
    }

    async fn fixture(public_demo: bool) -> (tempfile::TempDir, AppState) {
        let directory = tempfile::tempdir().unwrap();
        let config = crate::config::Config {
            bind: "127.0.0.1:8080".parse().unwrap(),
            database_url: format!(
                "sqlite://{}?mode=rwc",
                directory.path().join("test.db").display()
            ),
            data_dir: directory.path().into(),
            public_url: "http://localhost:8080".into(),
            host_address: "127.0.0.1".into(),
            docker_bind_address: "127.0.0.1".into(),
            port_start: 22000,
            port_end: 23000,
            master_key_file: PathBuf::new(),
            frontend_dist: PathBuf::new(),
            setup_token: "integration-test-only-setup-token".into(),
            demo_mode: public_demo,
            public_demo,
            full_setup: false,
            bundled_runtimes: false,
            local_k3s: false,
            github_oauth: None,
            notification_target: None,
        };
        let db = crate::db::connect(&config).await.unwrap();
        let state = AppState {
            config: Arc::new(config),
            db,
            vault: Arc::new(crate::security::SecretVault::ephemeral()),
            events: tokio::sync::broadcast::channel(16).0,
            http: reqwest::Client::new(),
            worker_heartbeat: Arc::new(AtomicI64::new(0)),
            telemetry: crate::telemetry::Telemetry::new(),
        };
        (directory, state)
    }

    #[tokio::test]
    async fn checkgate_environment_links_are_verified_and_stay_scoped_to_the_project() {
        let (_directory, state) = fixture(false).await;
        let app = crate::api::router(state.clone());
        let production_id = "cc89a0e8-151a-4cf3-8541-07d3b12b8fc1";
        let staging_id = "63d13f47-bc31-47da-97bf-1b0e491d7e86";
        let drifted = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let fixture_drift = drifted.clone();
        let checkgate = Router::new().route(
            "/flags/snapshot",
            get(move |headers: HeaderMap| {
                let drifted = fixture_drift.load(std::sync::atomic::Ordering::Relaxed);
                async move {
                let (id, flags) = match headers
                    .get(header::AUTHORIZATION)
                    .and_then(|value| value.to_str().ok())
                {
                    Some("Bearer production-fixture-key") if !drifted => (production_id, json!([
                        {"key":"z-disabled","is_enabled":false,"default_value":"internal"},
                        {"key":"a-enabled","is_enabled":true,"rules":[{"attribute":"private"}]},
                    ])),
                    Some("Bearer production-fixture-key" | "Bearer staging-fixture-key") =>
                        (staging_id, json!([{"key":"stage-only","is_enabled":true}])),
                    _ => panic!("unexpected test key"),
                };
                ([("x-checkgate-environment-id", id)], Json(flags))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, checkgate).await.unwrap() });

        sqlx::raw_sql(
            "INSERT INTO users(id,username,password_hash,role,created_at,updated_at)
               VALUES ('owner','owner','','owner','',''),('reviewer','reviewer','','member','',''),
                      ('other','other','','member','','');
             INSERT INTO project_groups(id,name,created_at,updated_at) VALUES ('alpha','Alpha','',''),('beta','Beta','','');
             INSERT INTO project_memberships VALUES ('alpha','reviewer','admin'),('beta','other','viewer');
             INSERT INTO projects(id,group_id,slug,name,created_at,updated_at)
               VALUES ('source','alpha','app','Source','','');
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at,runtime_engine)
               VALUES ('prod','source','Production','prod','main','','','docker'),
                      ('stage','source','Staging','stage','dev','','','kubernetes');
             INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at)
               VALUES ('ready','source','prod','a','main','owner','manual','ready',1,'{}','','');",
        )
        .execute(&state.db).await.unwrap();
        async fn actor(state: &AppState, id: &str) -> Session {
            let (token, csrf) = crate::api::create_session(state, id).await.unwrap();
            Session {
                cookie: format!("deplj_session={token}"),
                csrf,
            }
        }

        let owner = actor(&state, "owner").await;
        let reviewer = actor(&state, "reviewer").await;
        let other = actor(&state, "other").await;
        let inputs = [
            (
                "prod",
                "Production flags",
                "production-fixture-key",
                production_id,
            ),
            ("stage", "Staging flags", "staging-fixture-key", staging_id),
        ];
        let mut ids = Vec::new();
        for (env, name, key, expected_id) in inputs {
            let (status, connection, _) = request(
                &app,
                "POST",
                "/integrations",
                Some(&owner),
                json!({"kind":"checkgate","name":name,"base_url":base,"credential":key}),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED);
            let id = connection["id"].as_str().unwrap();
            let path = format!("/environments/{env}/checkgate");
            let body = json!({"integration_id": id});
            assert_eq!(
                request(&app, "PUT", &path, Some(&owner), body.clone())
                    .await
                    .0,
                StatusCode::BAD_REQUEST
            );
            let probe = request(
                &app,
                "POST",
                &format!("/integrations/{id}/test"),
                Some(&owner),
                Value::Null,
            )
            .await
            .1;
            assert_eq!(probe["probe"]["checkgate_environment_id"], expected_id);
            assert_eq!(
                request(&app, "PUT", &path, Some(&reviewer), body.clone())
                    .await
                    .0,
                StatusCode::FORBIDDEN
            );
            assert_eq!(
                request(&app, "PUT", &path, Some(&owner), body).await.0,
                StatusCode::NO_CONTENT
            );
            ids.push(id.to_owned());
        }

        let (status, project, _) = request(
            &app,
            "GET",
            "/project-groups/alpha",
            Some(&reviewer),
            Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let prod = &project["environments"][0]["checkgate"];
        assert_eq!(prod["environment_id"], production_id);
        assert_eq!(prod["dashboard_url"], format!("{base}/flags"));
        assert_eq!(
            project["environments"][1]["checkgate"]["environment_id"],
            staging_id
        );
        assert_eq!(project["recent_releases"][0]["checkgate"], *prod);
        assert!(!project.to_string().contains("fixture-key"));
        assert_eq!(
            request(
                &app,
                "GET",
                "/project-groups/alpha",
                Some(&other),
                Value::Null
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(&app, "GET", "/integrations", Some(&reviewer), Value::Null)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(
                &app,
                "GET",
                "/projects/source/environments",
                Some(&owner),
                Value::Null
            )
            .await
            .1["items"][0]["checkgate"],
            *prod
        );
        assert_eq!(
            request(&app, "GET", "/releases/ready", Some(&owner), Value::Null)
                .await
                .1["release"]["checkgate"],
            *prod
        );
        let flags_path = "/environments/prod/checkgate/flags";
        let (status, flags, _) =
            request(&app, "GET", flags_path, Some(&reviewer), Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        assert!(flags["checked_at"].is_string());
        assert_eq!(
            flags["items"],
            json!([
                {"key":"a-enabled","is_enabled":true},
                {"key":"z-disabled","is_enabled":false}
            ])
        );
        assert_eq!(
            request(&app, "GET", flags_path, None, Value::Null).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            request(&app, "GET", flags_path, Some(&other), Value::Null)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(
                &app,
                "GET",
                &format!("{flags_path}?connection_id={}", ids[1]),
                Some(&reviewer),
                Value::Null
            )
            .await
            .0,
            StatusCode::CONFLICT
        );
        let (_, _, _) = request(
            &app,
            "PUT",
            "/project-groups/alpha/environments/prod/approval-rule",
            Some(&owner),
            json!({"required_reviewers":1}),
        )
        .await;
        let (_, group, _) = request(
            &app,
            "GET",
            "/project-groups/alpha",
            Some(&reviewer),
            Value::Null,
        )
        .await;
        let revision = group["recent_releases"][0]["policy_revision"]
            .as_i64()
            .unwrap();
        let scoped_flags =
            format!("{flags_path}?review_id=ready&runtime=docker&policy_revision={revision}");
        let (_, viewed, _) =
            request(&app, "GET", &scoped_flags, Some(&reviewer), Value::Null).await;
        assert!(viewed["observation"].is_string());
        assert_eq!(
            request(
                &app,
                "POST",
                "/project-groups/alpha/releases/ready/approval",
                Some(&reviewer),
                json!({"policy_revision":revision,"checkgate_observation":viewed["observation"]})
            )
            .await
            .0,
            StatusCode::OK
        );
        let history = request(
            &app,
            "GET",
            "/project-groups/alpha/approval-history",
            Some(&reviewer),
            Value::Null,
        )
        .await
        .1;
        let observation_id = history["items"][0]["flag_observation_id"].as_str().unwrap();
        let history_path = format!("/project-groups/alpha/flag-observations/{observation_id}");
        let (status, stored, _) =
            request(&app, "GET", &history_path, Some(&reviewer), Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(stored["items"], viewed["items"]);
        assert_eq!(stored["changes"], json!([]));
        assert_eq!(
            request(&app, "GET", &history_path, Some(&other), Value::Null)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        drifted.store(true, std::sync::atomic::Ordering::Relaxed);
        let (status, drifted_response, _) =
            request(&app, "GET", flags_path, Some(&reviewer), Value::Null).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(!drifted_response.to_string().contains("stage-only"));
        let id = &ids[0];
        let path = format!("/integrations/{id}");
        let update = |url: &str| json!({"id":id,"kind":"checkgate","name":"Production flags","base_url":url,"credential":"staging-fixture-key"});
        assert_eq!(
            request(&app, "DELETE", &path, Some(&owner), Value::Null)
                .await
                .0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            request(
                &app,
                "POST",
                "/integrations",
                Some(&owner),
                update("https://other.invalid")
            )
            .await
            .0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            request(&app, "POST", "/integrations", Some(&owner), update(&base))
                .await
                .0,
            StatusCode::CREATED
        );
        let probe = request(
            &app,
            "POST",
            &format!("{path}/test"),
            Some(&owner),
            Value::Null,
        )
        .await
        .1;
        assert_eq!(probe["status"], "error");
        let project = request(
            &app,
            "GET",
            "/project-groups/alpha",
            Some(&reviewer),
            Value::Null,
        )
        .await
        .1;
        assert_eq!(
            project["environments"][0]["checkgate"]["environment_id"],
            production_id
        );
        assert_eq!(project["environments"][0]["checkgate"]["status"], "error");

        assert_eq!(
            request(
                &app,
                "PUT",
                "/environments/prod/checkgate",
                Some(&owner),
                json!({"integration_id":null})
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            request(&app, "DELETE", &path, Some(&owner), Value::Null)
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        server.abort();
    }

    #[tokio::test]
    async fn membership_controls_reads_promotion_and_invitation_reuse() {
        let (_directory, state) = fixture(false).await;
        let app = crate::api::router(state.clone());
        let (status, _, owner) = request(&app, "POST", "/setup", None, json!({
            "username":"owner", "password":"owner-password", "setup_token":"integration-test-only-setup-token",
        })).await;
        assert_eq!(status, StatusCode::OK);
        let owner = owner.unwrap();
        let db = &state.db;
        sqlx::raw_sql(
            "INSERT INTO project_groups(id,name,created_at,updated_at) VALUES ('alpha','Alpha','',''),('beta','Beta','','');
             INSERT INTO projects(id,group_id,slug,name,created_at,updated_at,source_strategy_json)
               VALUES ('a','alpha','a','Alpha source','','','{\"build_args\":[\"PRIVATE=value\"]}'),
                      ('b','beta','b','Beta source','','',NULL);
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at)
               VALUES ('a-prod','a','Production','prod','main','',''),('b-prod','b','Production','prod','main','','');
             INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at)
               VALUES ('a-ready','a','a-prod','a','main','owner','manual','ready',1,'{}','',''),
                      ('b-ready','b','b-prod','b','main','owner','manual','ready',1,'{}','','');",
        )
        .execute(db).await.unwrap();

        let access = "/project-groups/alpha/access";
        let grant = |role| json!({"username":"teammate","role":role});
        let (status, revoked, _) =
            request(&app, "POST", access, Some(&owner), grant("viewer")).await;
        assert_eq!(status, StatusCode::CREATED);
        let (_, pending, _) = request(&app, "GET", access, Some(&owner), Value::Null).await;
        assert!(pending["invitations"][0].get("token").is_none());
        let revoke = format!(
            "{access}/invitations/{}",
            pending["invitations"][0]["id"].as_str().unwrap()
        );
        assert_eq!(
            request(&app, "DELETE", &revoke, Some(&owner), Value::Null)
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        let accept =
            |invite: &Value| json!({"token":invite["token"],"password":"teammate-password"});
        let accept_path = "/auth/accept-invitation";
        assert_eq!(
            request(&app, "POST", accept_path, None, accept(&revoked))
                .await
                .0,
            StatusCode::NOT_FOUND
        );

        let (_, expired, _) = request(&app, "POST", access, Some(&owner), grant("viewer")).await;
        sqlx::query("UPDATE project_invitations SET expires_at='2000-01-01T00:00:00+00:00'")
            .execute(db)
            .await
            .unwrap();
        assert_eq!(
            request(&app, "POST", accept_path, None, accept(&expired))
                .await
                .0,
            StatusCode::NOT_FOUND
        );

        let (_, invite, _) = request(&app, "POST", access, Some(&owner), grant("viewer")).await;
        assert_eq!(
            request(&app, "POST", accept_path, None, accept(&invite))
                .await
                .0,
            StatusCode::OK
        );
        assert_eq!(
            request(&app, "POST", accept_path, None, accept(&invite))
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        let (_, session, member) = request(
            &app,
            "POST",
            "/auth/login",
            None,
            json!({
                "username":"teammate","password":"teammate-password"
            }),
        )
        .await;
        let member = member.unwrap();
        assert_eq!(session["user"]["role"], "member");
        assert_eq!(
            request(&app, "GET", "/auth/me", Some(&member), Value::Null)
                .await
                .0,
            StatusCode::OK
        );

        let (_, groups, _) =
            request(&app, "GET", "/project-groups", Some(&member), Value::Null).await;
        assert_eq!(groups["items"].as_array().unwrap().len(), 1);
        assert_eq!(groups["items"][0]["id"], "alpha");
        let (_, group, _) = request(
            &app,
            "GET",
            "/project-groups/alpha",
            Some(&member),
            Value::Null,
        )
        .await;
        assert_eq!(group["role"], "viewer");
        assert_eq!(group["sources"][0]["id"], "a");
        assert_eq!(group["environments"][0]["id"], "a-prod");
        assert_eq!(group["recent_releases"][0]["id"], "a-ready");
        assert!(!group.to_string().contains("PRIVATE"));
        assert_eq!(
            request(
                &app,
                "GET",
                "/project-groups/beta",
                Some(&member),
                Value::Null
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );

        for path in [
            "/dashboard",
            "/projects/a",
            "/environments/a-prod/effective-variables",
            "/events",
            access,
        ] {
            assert_eq!(
                request(&app, "GET", path, Some(&member), Value::Null)
                    .await
                    .0,
                StatusCode::FORBIDDEN,
                "{path}"
            );
        }
        let promote = "/project-groups/alpha/releases/a-ready/promote";
        assert_eq!(
            request(&app, "POST", promote, Some(&member), Value::Null)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(&app, "POST", access, Some(&member), grant("operator"))
                .await
                .0,
            StatusCode::FORBIDDEN
        );

        let (_, access_list, _) = request(&app, "GET", access, Some(&owner), Value::Null).await;
        let user_id = access_list["members"][0]["id"].as_str().unwrap();
        let member_path = format!("{access}/members/{user_id}");
        assert_eq!(
            request(
                &app,
                "PUT",
                &member_path,
                Some(&owner),
                json!({"role":"operator"})
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        let bad_csrf = Session {
            cookie: member.cookie.clone(),
            csrf: "invalid".into(),
        };
        assert_eq!(
            request(&app, "POST", promote, Some(&bad_csrf), Value::Null)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(
                &app,
                "POST",
                "/releases/a-ready/promote",
                Some(&member),
                Value::Null
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        for path in [
            "/project-groups/alpha/releases/b-ready/promote",
            "/project-groups/beta/releases/b-ready/promote",
        ] {
            assert_eq!(
                request(&app, "POST", path, Some(&member), Value::Null)
                    .await
                    .0,
                StatusCode::NOT_FOUND
            );
        }
        assert_eq!(
            request(&app, "POST", promote, Some(&member), Value::Null)
                .await
                .0,
            StatusCode::ACCEPTED
        );

        let (status, result, _) = request(
            &app,
            "POST",
            "/project-groups/beta/access",
            Some(&owner),
            grant("viewer"),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert!(result.get("token").is_none());
        assert_eq!(
            request(&app, "DELETE", &member_path, Some(&owner), Value::Null)
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            request(
                &app,
                "GET",
                "/project-groups/alpha",
                Some(&member),
                Value::Null
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(&app, "POST", promote, Some(&member), Value::Null)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(
                &app,
                "GET",
                "/project-groups/beta",
                Some(&member),
                Value::Null
            )
            .await
            .1["role"],
            "viewer"
        );
        assert_eq!(
            request(&app, "POST", "/auth/logout", Some(&member), Value::Null)
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            request(&app, "GET", "/auth/me", Some(&member), Value::Null)
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );

        let jobs: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE job_type='release.promote'")
                .fetch_one(db)
                .await
                .unwrap();
        assert_eq!(jobs, 1);
    }

    #[tokio::test]
    async fn project_admins_and_approval_rules_guard_activation() {
        let (_directory, state) = fixture(false).await;
        let app = crate::api::router(state.clone());
        let db = &state.db;
        sqlx::raw_sql(
            "INSERT INTO users(id,username,password_hash,role,created_at,updated_at)
               VALUES ('owner','owner','','owner','',''),('admin','admin','','member','',''),
                      ('operator','operator','','member','',''),('peer','peer','','member','','');
             INSERT INTO project_groups(id,name,created_at,updated_at) VALUES ('alpha','Alpha','',''),('beta','Beta','','');
             INSERT INTO project_memberships VALUES ('alpha','admin','admin'),('alpha','operator','operator'),('alpha','peer','admin');
             INSERT INTO projects(id,group_id,slug,name,created_at,updated_at)
               VALUES ('a','alpha','a','Alpha source','','');
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at,auto_deploy,approval_required)
               VALUES ('prod','a','Production','prod','main','','',1,0);
             INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at,requested_by)
               VALUES ('ready','a','prod','a','main','peer','manual','ready',1,'{}','','','peer');
             INSERT INTO deployments(id,release_id,environment_id,engine,runtime_name,status,candidate,created_at,updated_at)
               VALUES ('candidate','ready','prod','docker','candidate','ready',1,'','');",
        )
        .execute(db).await.unwrap();

        async fn session(state: &AppState, id: &str) -> Session {
            let (token, csrf) = crate::api::create_session(state, id).await.unwrap();
            Session {
                cookie: format!("deplj_session={token}"),
                csrf,
            }
        }

        let owner = session(&state, "owner").await;
        let admin = session(&state, "admin").await;
        let operator = session(&state, "operator").await;
        let peer = session(&state, "peer").await;
        let access = "/project-groups/alpha/access";
        let binding = |role| json!({"username":"newcomer","role":role});
        assert_eq!(
            request(&app, "POST", access, Some(&admin), binding("viewer"))
                .await
                .0,
            StatusCode::CREATED
        );
        assert_eq!(
            request(&app, "POST", access, Some(&admin), binding("admin"))
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(&app, "POST", access, Some(&owner), binding("admin"))
                .await
                .0,
            StatusCode::CREATED
        );
        assert_eq!(
            request(&app, "POST", access, Some(&admin), binding("viewer"))
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(
                &app,
                "DELETE",
                "/project-groups/alpha/access/members/peer",
                Some(&admin),
                Value::Null
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(
                &app,
                "GET",
                "/project-groups/beta/access",
                Some(&admin),
                Value::Null
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );

        let rule = "/project-groups/alpha/environments/prod/approval-rule";
        let data = json!({"required_reviewers":2});
        assert_eq!(
            request(&app, "PUT", rule, Some(&admin), data.clone())
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(&app, "PUT", rule, Some(&owner), data).await.0,
            StatusCode::NO_CONTENT
        );
        let release = "/project-groups/alpha/releases/ready";
        let promote = format!("{release}/promote");
        let review = format!("{release}/approval");
        let vote = json!({"policy_revision":1});
        assert_eq!(
            request(
                &app,
                "POST",
                "/releases/ready/promote",
                Some(&owner),
                Value::Null
            )
            .await
            .0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            request(
                &app,
                "POST",
                "/releases/ready/rollback",
                Some(&owner),
                Value::Null
            )
            .await
            .0,
            StatusCode::CONFLICT
        );

        jobs::enqueue(
            &state,
            "release.promote",
            json!({"release_id":"ready"}),
            "old-auto",
        )
        .await
        .unwrap();
        jobs::run_one(&state, "test-worker").await.unwrap();
        let status = || {
            sqlx::query_scalar::<_, String>("SELECT status FROM releases WHERE id='ready'")
                .fetch_one(db)
        };
        assert_eq!(status().await.unwrap(), "ready");
        assert_eq!(
            request(
                &app,
                "POST",
                &review,
                Some(&admin),
                json!({"policy_revision":0})
            )
            .await
            .0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            request(&app, "POST", &review, Some(&operator), vote.clone())
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(&app, "POST", &review, Some(&peer), vote.clone())
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        for _ in 0..2 {
            let (_, result, _) = request(&app, "POST", &review, Some(&admin), vote.clone()).await;
            assert_eq!(result["approval_count"], 1);
        }
        assert_eq!(
            request(&app, "POST", &promote, Some(&operator), Value::Null)
                .await
                .0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            request(&app, "POST", &review, Some(&owner), vote.clone())
                .await
                .1["approval_count"],
            2
        );
        // Temporary changes in the rule invalidate earlier votes, even if the previous threshold returns.
        for required in [1, 2] {
            assert_eq!(
                request(
                    &app,
                    "PUT",
                    rule,
                    Some(&owner),
                    json!({"required_reviewers":required})
                )
                .await
                .0,
                StatusCode::NO_CONTENT
            );
        }
        assert_eq!(
            request(&app, "POST", &promote, Some(&operator), Value::Null)
                .await
                .0,
            StatusCode::CONFLICT
        );
        let vote = json!({"policy_revision":3});
        for reviewer in [&admin, &owner] {
            assert_eq!(
                request(&app, "POST", &review, Some(reviewer), vote.clone())
                    .await
                    .0,
                StatusCode::OK
            );
        }
        assert_eq!(
            request(&app, "POST", &promote, Some(&operator), Value::Null)
                .await
                .0,
            StatusCode::ACCEPTED
        );

        let member = "/project-groups/alpha/access/members/admin";
        for role in ["operator", "admin"] {
            assert_eq!(
                request(&app, "PUT", member, Some(&owner), json!({"role":role}))
                    .await
                    .0,
                StatusCode::NO_CONTENT
            );
        }
        jobs::run_one(&state, "test-worker").await.unwrap();
        assert_eq!(status().await.unwrap(), "ready");
        assert_eq!(
            request(&app, "POST", &review, Some(&admin), vote).await.1["approval_count"],
            2
        );
        assert_eq!(
            request(&app, "POST", &promote, Some(&operator), Value::Null)
                .await
                .0,
            StatusCode::ACCEPTED
        );
        jobs::run_one(&state, "test-worker").await.unwrap();
        assert_eq!(status().await.unwrap(), "active");

        let (invalid, _, _) = request(
            &app,
            "PUT",
            rule,
            Some(&owner),
            json!({"required_reviewers":1,"approval_expiry_hours":1,"approval_escalation_hours":1}),
        )
        .await;
        assert_eq!(invalid, StatusCode::BAD_REQUEST);
        assert_eq!(
            request(
                &app,
                "PUT",
                rule,
                Some(&owner),
                json!({"required_reviewers":1,"approval_expiry_hours":1})
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        sqlx::query("INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at,requested_by)
               VALUES ('timed','a','prod','second','main','peer','manual','ready',1,'{}',datetime('now'),datetime('now'),'peer')")
            .execute(db).await.unwrap();
        let base = "/project-groups/alpha/releases/timed";
        let approve = format!("{base}/approval");
        let deploy = format!("{base}/promote");
        let renew = format!("{base}/renew-approval");
        let original = json!({"policy_revision":4});
        assert_eq!(
            request(&app, "POST", &approve, Some(&admin), original.clone())
                .await
                .0,
            StatusCode::OK
        );
        let (status, queued, _) =
            request(&app, "POST", &deploy, Some(&operator), Value::Null).await;
        assert_eq!(status, StatusCode::ACCEPTED);

        sqlx::raw_sql(
            "UPDATE environments SET approval_changed_at=unixepoch()-7200 WHERE id='prod';
             UPDATE releases SET updated_at=datetime('now','-2 hours') WHERE id='timed';",
        )
        .execute(db)
        .await
        .unwrap();
        assert_eq!(
            request(&app, "POST", &approve, Some(&owner), original.clone())
                .await
                .0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            request(&app, "POST", &deploy, Some(&operator), Value::Null)
                .await
                .0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            request(&app, "POST", &renew, Some(&admin), Value::Null)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(&app, "POST", &renew, Some(&owner), Value::Null)
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            request(&app, "POST", &approve, Some(&admin), original)
                .await
                .0,
            StatusCode::CONFLICT
        );
        let (revision, count): (i64,i64) = sqlx::query_as("SELECT approval_revision,approval_count FROM release_approval_status WHERE release_id='timed'")
            .fetch_one(db).await.unwrap();
        assert_eq!(count, 0);
        assert_eq!(
            request(
                &app,
                "POST",
                &approve,
                Some(&admin),
                json!({"policy_revision":revision})
            )
            .await
            .0,
            StatusCode::OK
        );
        jobs::run_one(&state, "test-worker").await.unwrap();
        let release_status: String =
            sqlx::query_scalar("SELECT status FROM releases WHERE id='timed'")
                .fetch_one(db)
                .await
                .unwrap();
        assert_eq!(release_status, "ready");
        let (status, fresh, _) = request(&app, "POST", &deploy, Some(&operator), Value::Null).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_ne!(queued["job_id"], fresh["job_id"]);
    }

    #[tokio::test]
    async fn kubernetes_approval_binds_plan_target_and_current_reviewers() {
        let (_directory, state) = fixture(false).await;
        let app = crate::api::router(state.clone());
        let db = &state.db;
        sqlx::raw_sql(
            "INSERT INTO users(id,username,password_hash,role,created_at,updated_at)
               VALUES ('owner','owner','','owner','',''),('admin','admin','','member','',''),
                      ('operator','operator','','member','',''),('other','other','','member','','');
             INSERT INTO project_groups(id,name,created_at,updated_at) VALUES ('alpha','Alpha','',''),('beta','Beta','','');
             INSERT INTO project_memberships VALUES ('alpha','admin','admin'),('alpha','operator','operator'),('beta','other','admin');
             INSERT INTO clusters(id,name,provider,server_url,status,created_at,updated_at)
               VALUES ('demo-cluster-edge','Lab','kubernetes','https://cluster.invalid','connected','','');
             INSERT INTO projects(id,group_id,slug,name,created_at,updated_at) VALUES ('source','alpha','app','Source','','');
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at,runtime_engine,cluster_id,kubernetes_namespace)
               VALUES ('prod','source','Production','prod','main','','','kubernetes','demo-cluster-edge','production');",
        ).execute(db).await.unwrap();
        async fn actor(state: &AppState, id: &str) -> Session {
            let (token, csrf) = crate::api::create_session(state, id).await.unwrap();
            Session {
                cookie: format!("deplj_session={token}"),
                csrf,
            }
        }

        let owner = actor(&state, "owner").await;
        let admin = actor(&state, "admin").await;
        let operator = actor(&state, "operator").await;
        let other = actor(&state, "other").await;
        let manifest = format!(
            "apiVersion: deplj.io/v1alpha1
kind: Application
metadata: {{name: app, namespace: production}}
spec:
  services:
    - name: web
      role: stateless
      image: nginx@sha256:{}
      environment: {{EXAMPLE: private-value}}
",
            "a".repeat(64),
        );
        let submit_path = "/clusters/demo-cluster-edge/applications/apply";
        let base = "/project-groups/alpha/kubernetes-approvals";
        let rule = "/project-groups/alpha/environments/prod/approval-rule";
        let submit = |manifest: &str| json!({"manifest":manifest,"environment_id":"prod"});
        assert_eq!(
            request(
                &app,
                "PUT",
                rule,
                Some(&owner),
                json!({"required_reviewers":1})
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        let unassigned = json!({"manifest":manifest.replace("name: app", "name: alternate")});
        assert_eq!(
            request(&app, "POST", submit_path, Some(&owner), unassigned)
                .await
                .0,
            StatusCode::CONFLICT
        );
        let (status, pending, _) =
            request(&app, "POST", submit_path, Some(&owner), submit(&manifest)).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{pending}");
        assert_eq!(pending["status"], "awaiting_approval");
        let jobs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs")
            .fetch_one(db)
            .await
            .unwrap();
        assert_eq!(jobs, 0);
        let id = pending["approval_id"].as_str().unwrap();
        assert_eq!(
            request(&app, "POST", submit_path, Some(&owner), submit(&manifest))
                .await
                .1["approval_id"],
            id
        );
        let approve = format!("{base}/{id}/approve");
        let apply = format!("{base}/{id}/apply");
        let (_, plans, _) = request(&app, "GET", base, Some(&admin), Value::Null).await;
        assert_eq!(plans["items"][0]["summary"]["images"][0]["name"], "web");
        assert!(!plans.to_string().contains("private-value"));
        assert_eq!(
            request(&app, "GET", base, Some(&other), Value::Null)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(&app, "POST", &approve, Some(&owner), Value::Null)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(&app, "POST", &approve, Some(&operator), Value::Null)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(&app, "POST", &apply, Some(&operator), Value::Null)
                .await
                .0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            request(&app, "POST", &approve, Some(&admin), Value::Null)
                .await
                .0,
            StatusCode::NO_CONTENT
        );

        let updated = manifest.replace("private-value", "changed-value");
        let (_, changed, _) =
            request(&app, "POST", submit_path, Some(&owner), submit(&updated)).await;
        let next = changed["approval_id"].as_str().unwrap();
        assert_ne!(id, next);
        assert_eq!(
            request(&app, "POST", &approve, Some(&admin), Value::Null)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        let approve = format!("{base}/{next}/approve");
        let apply = format!("{base}/{next}/apply");
        assert_eq!(
            request(&app, "POST", &apply, Some(&operator), Value::Null)
                .await
                .0,
            StatusCode::CONFLICT
        );
        for _ in 0..2 {
            assert_eq!(
                request(&app, "POST", &approve, Some(&admin), Value::Null)
                    .await
                    .0,
                StatusCode::NO_CONTENT
            );
        }
        let count: i64 = sqlx::query_scalar(
            "SELECT approval_count FROM kubernetes_deployment_review_status WHERE id=?",
        )
        .bind(next)
        .fetch_one(db)
        .await
        .unwrap();
        assert_eq!(count, 1);
        let (status, queued, _) = request(&app, "POST", &apply, Some(&operator), Value::Null).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{queued}");
        assert_eq!(queued["status"], "queued");
        assert_eq!(
            request(&app, "POST", &apply, Some(&operator), Value::Null)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        sqlx::query("UPDATE project_memberships SET role='viewer' WHERE group_id='alpha' AND user_id='admin'")
            .execute(db).await.unwrap();
        jobs::run_one(&state, "approval-test").await.unwrap();
        let state_of_app = || {
            sqlx::query_scalar::<_, String>(
                "SELECT status FROM kubernetes_applications WHERE environment_id='prod'",
            )
            .fetch_one(db)
        };
        assert_eq!(state_of_app().await.unwrap(), "approval_blocked");

        // Fresh approvals let the same immutable plan run, and the worker uses a simulated cluster.
        sqlx::query("UPDATE project_memberships SET role='admin' WHERE group_id='alpha' AND user_id='admin'")
            .execute(db).await.unwrap();
        let (_, pending, _) =
            request(&app, "POST", submit_path, Some(&owner), submit(&updated)).await;
        let id = pending["approval_id"].as_str().unwrap();
        assert_eq!(
            request(
                &app,
                "POST",
                &format!("{base}/{id}/approve"),
                Some(&admin),
                Value::Null
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            request(
                &app,
                "POST",
                &format!("{base}/{id}/apply"),
                Some(&operator),
                Value::Null
            )
            .await
            .0,
            StatusCode::ACCEPTED
        );
        let mut simulated = state.clone();
        let mut config = (*state.config).clone();
        config.demo_mode = true;
        simulated.config = Arc::new(config);
        jobs::run_one(&simulated, "approval-test").await.unwrap();
        assert_eq!(state_of_app().await.unwrap(), "ready");

        sqlx::raw_sql(
            "INSERT INTO repositories(id,provider,owner,name,clone_url,default_branch,created_at,updated_at)
               VALUES ('repo','github','example','app','https://github.com/example/app.git','main','','');
             UPDATE projects SET repository_id='repo' WHERE id='source';
             INSERT INTO jobs(id,job_type,payload_json,idempotency_key,status,created_at,updated_at)
               VALUES ('git-review','kubernetes.branch.review','{}','git-review','succeeded','','');",
        ).execute(db).await.unwrap();
        sqlx::query("INSERT INTO kubernetes_branch_reviews(id,environment_id,branch,cluster_id,namespace,application,clone_url,resolved_sha,manifest_yaml,job_id,created_at)
             VALUES ('review','prod','main','demo-cluster-edge','production','app','https://github.com/example/app.git',?,?,'git-review','')")
            .bind("b".repeat(40)).bind(&manifest).execute(db).await.unwrap();
        let (_, git, _) = request(
            &app,
            "POST",
            submit_path,
            Some(&owner),
            json!({"environment_id":"prod","branch_review_id":"review"}),
        )
        .await;
        assert_eq!(git["status"], "awaiting_approval");
        let id = git["approval_id"].as_str().unwrap();
        let (_, list, _) = request(&app, "GET", base, Some(&admin), Value::Null).await;
        assert_eq!(list["items"][0]["commit_sha"], "b".repeat(40));
        assert_eq!(
            request(
                &app,
                "POST",
                &format!("{base}/{id}/approve"),
                Some(&admin),
                Value::Null
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        sqlx::query("UPDATE environments SET branch_pattern='develop' WHERE id='prod'")
            .execute(db)
            .await
            .unwrap();
        assert_eq!(
            request(
                &app,
                "POST",
                &format!("{base}/{id}/apply"),
                Some(&operator),
                Value::Null
            )
            .await
            .0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            request(
                &app,
                "PUT",
                rule,
                Some(&owner),
                json!({"required_reviewers":1,"approval_expiry_hours":1})
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        let review_manifest = manifest.replace("private-value", "expiry-test");
        let (_, expiring, _) = request(
            &app,
            "POST",
            submit_path,
            Some(&owner),
            submit(&review_manifest),
        )
        .await;
        let old = expiring["approval_id"].as_str().unwrap();
        sqlx::query("UPDATE kubernetes_deployment_requests SET created_at=datetime('now','-2 hours') WHERE id=?")
            .bind(old).execute(db).await.unwrap();
        assert_eq!(
            request(
                &app,
                "POST",
                &format!("{base}/{old}/approve"),
                Some(&admin),
                Value::Null
            )
            .await
            .0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            request(
                &app,
                "POST",
                &format!("{base}/{old}/apply"),
                Some(&operator),
                Value::Null
            )
            .await
            .0,
            StatusCode::CONFLICT
        );
        let (_, renewed, _) = request(
            &app,
            "POST",
            submit_path,
            Some(&owner),
            submit(&review_manifest),
        )
        .await;
        let current = renewed["approval_id"].as_str().unwrap();
        assert_ne!(old, current);
        assert_eq!(
            request(
                &app,
                "POST",
                &format!("{base}/{current}/approve"),
                Some(&admin),
                Value::Null
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            request(
                &app,
                "POST",
                &format!("{base}/{current}/apply"),
                Some(&operator),
                Value::Null
            )
            .await
            .0,
            StatusCode::ACCEPTED
        );
        sqlx::query("UPDATE kubernetes_deployment_requests SET created_at=datetime('now','-2 hours') WHERE id=?")
            .bind(current).execute(db).await.unwrap();
        jobs::run_one(&simulated, "approval-test").await.unwrap();
        assert_eq!(state_of_app().await.unwrap(), "approval_blocked");
    }

    #[tokio::test]
    async fn review_veto_stops_queued_work_and_keeps_project_history() {
        let (_directory, state) = fixture(false).await;
        let app = crate::api::router(state.clone());
        let db = &state.db;
        sqlx::raw_sql(
            "INSERT INTO users(id,username,password_hash,role,created_at,updated_at)
               VALUES ('owner','owner','','owner','',''),('admin','admin','','member','',''),
                      ('operator','operator','','member','',''),('viewer','viewer','','member','',''),('other','other','','member','','');
             INSERT INTO project_groups(id,name,created_at,updated_at) VALUES ('alpha','Alpha','',''),('beta','Beta','','');
             INSERT INTO project_memberships VALUES ('alpha','admin','admin'),('alpha','operator','operator'),
                ('alpha','viewer','viewer'),('beta','other','admin');
             INSERT INTO clusters(id,name,provider,server_url,status,created_at,updated_at)
                VALUES ('cluster','Lab','kubernetes','https://cluster.invalid','connected','','');
             INSERT INTO projects(id,group_id,slug,name,created_at,updated_at)
                VALUES ('a','alpha','app','Source','','');
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at,required_reviewers,
                                      runtime_engine,cluster_id,kubernetes_namespace)
                VALUES ('docker','a','Docker prod','docker','main','','',1,'docker',NULL,NULL),
                       ('kube','a','Kubernetes prod','kube','main','','',1,'kubernetes','cluster','production');
             INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at,requested_by)
                VALUES ('release','a','docker','abcdef','main','operator','manual','ready',1,'{}','','','operator');",
        ).execute(db).await.unwrap();
        async fn actor(state: &AppState, id: &str) -> Session {
            let (token, csrf) = crate::api::create_session(state, id).await.unwrap();
            Session {
                cookie: format!("deplj_session={token}"),
                csrf,
            }
        }

        let owner = actor(&state, "owner").await;
        let admin = actor(&state, "admin").await;
        let operator = actor(&state, "operator").await;
        let viewer = actor(&state, "viewer").await;
        let other = actor(&state, "other").await;
        let release = "/project-groups/alpha/releases/release";
        let approve = format!("{release}/approval");
        let deploy = format!("{release}/promote");
        let reject = format!("{release}/reject-approval");
        let vote = json!({"policy_revision":0});
        let veto = json!({"policy_revision":0,"reason":"  Missing smoke test  "});
        assert_eq!(
            request(&app, "POST", &approve, Some(&admin), vote.clone())
                .await
                .0,
            StatusCode::OK
        );
        let (status, queued, _) =
            request(&app, "POST", &deploy, Some(&operator), Value::Null).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(
            request(&app, "POST", &reject, Some(&viewer), veto.clone())
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(&app, "POST", &reject, Some(&other), veto.clone())
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(
                &app,
                "POST",
                &reject,
                Some(&owner),
                json!({"policy_revision":0,"reason":" "})
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        for _ in 0..2 {
            assert_eq!(
                request(&app, "POST", &reject, Some(&owner), veto.clone())
                    .await
                    .0,
                StatusCode::NO_CONTENT
            );
        }
        assert_eq!(
            request(&app, "POST", &approve, Some(&admin), vote).await.0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            request(&app, "POST", &deploy, Some(&operator), Value::Null)
                .await
                .0,
            StatusCode::CONFLICT
        );
        jobs::run_one(&state, "veto-test").await.unwrap();
        let rejected: bool = sqlx::query_scalar(
            "SELECT json_extract(metadata_json,'$.approval_rejected') FROM job_events WHERE job_id=? AND event_type='approval_required'",
        )
        .bind(queued["job_id"].as_str().unwrap())
        .fetch_one(db)
        .await
        .unwrap();
        assert!(rejected);
        let renew = format!("{release}/renew-approval");
        assert_eq!(
            request(&app, "POST", &renew, Some(&owner), Value::Null)
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            request(&app, "POST", &deploy, Some(&operator), Value::Null)
                .await
                .0,
            StatusCode::CONFLICT
        );
        let revision: i64 = sqlx::query_scalar(
            "SELECT approval_revision FROM release_approval_status WHERE release_id='release'",
        )
        .fetch_one(db)
        .await
        .unwrap();
        assert_eq!(
            request(
                &app,
                "POST",
                &approve,
                Some(&admin),
                json!({"policy_revision":revision})
            )
            .await
            .0,
            StatusCode::OK
        );

        let manifest = format!(
            "apiVersion: deplj.io/v1alpha1
kind: Application
metadata: {{name: app, namespace: production}}
spec:
  services:
    - name: web
      role: stateless
      image: nginx@sha256:{}
",
            "a".repeat(64),
        );
        let submit_path = "/clusters/cluster/applications/apply";
        let submit = json!({"manifest":manifest,"environment_id":"kube"});
        let (_, plan, _) = request(&app, "POST", submit_path, Some(&owner), submit.clone()).await;
        let id = plan["approval_id"].as_str().unwrap();
        let base = format!("/project-groups/alpha/kubernetes-approvals/{id}");
        let approve = format!("{base}/approve");
        let deploy = format!("{base}/apply");
        let reject = format!("{base}/reject");
        let reason = json!({"reason":"Wrong maintenance window"});
        assert_eq!(
            request(&app, "POST", &reject, Some(&owner), reason.clone())
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request(&app, "POST", &approve, Some(&admin), Value::Null)
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            request(&app, "POST", &deploy, Some(&operator), Value::Null)
                .await
                .0,
            StatusCode::ACCEPTED
        );
        assert_eq!(
            request(&app, "POST", &reject, Some(&admin), reason).await.0,
            StatusCode::NO_CONTENT
        );
        jobs::run_one(&state, "veto-test").await.unwrap();
        let status: String = sqlx::query_scalar(
            "SELECT status FROM kubernetes_applications WHERE environment_id='kube'",
        )
        .fetch_one(db)
        .await
        .unwrap();
        assert_eq!(status, "approval_blocked");
        let (_, new_plan, _) = request(&app, "POST", submit_path, Some(&owner), submit).await;
        assert_ne!(plan["approval_id"], new_plan["approval_id"]);

        // Decisions are readable by a project Viewer, even after the original release is gone.
        sqlx::query("DELETE FROM releases WHERE id='release'")
            .execute(db)
            .await
            .unwrap();
        let history = "/project-groups/alpha/approval-history";
        let (status, result, _) = request(&app, "GET", history, Some(&viewer), Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        let entries = result["items"].as_array().unwrap();
        let rejected: Vec<_> = entries
            .iter()
            .filter(|row| row["action"].as_str().unwrap().ends_with(".reject"))
            .collect();
        assert_eq!(rejected.len(), 2);
        assert_eq!(rejected[0]["reason"], "Wrong maintenance window");
        assert_eq!(rejected[0]["actor"], "admin");
        assert_eq!(rejected[1]["reason"], "Missing smoke test");
        assert_eq!(rejected[1]["subject"], "Source");
        assert_eq!(rejected[1]["environment"], "Docker prod");
        assert!(
            entries
                .iter()
                .any(|row| row["action"] == "deployment_approval.approve")
        );
        assert_eq!(
            request(&app, "GET", history, Some(&other), Value::Null)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn invitations_are_unavailable_in_public_demo() {
        let (_directory, state) = fixture(true).await;
        let app = crate::api::router(state);
        assert_eq!(
            request(&app, "GET", "/project-groups", None, Value::Null)
                .await
                .0,
            StatusCode::OK
        );
        assert_eq!(
            request(
                &app,
                "GET",
                "/project-groups/demo-group-studio/access",
                None,
                Value::Null
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(
                &app,
                "POST",
                "/auth/accept-invitation",
                None,
                json!({"token":"test","password":"not-a-real-password"})
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
    }
}
