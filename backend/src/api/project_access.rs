use super::{
    ApiError, ApiResult, AppState, UserSession, audit, enqueue_promotion, jobs, require_auth,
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
}

impl Role {
    fn as_str(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Operator => "operator",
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

async fn list_access(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(group): Path<String>,
) -> ApiResult<Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let members = sqlx::query(
        "SELECT u.id,u.username,m.role FROM project_memberships m JOIN users u ON u.id=m.user_id
         WHERE m.group_id=? ORDER BY u.username",
    )
    .bind(&group)
    .fetch_all(&state.db)
    .await?;
    let invitations = sqlx::query(
        "SELECT id,username,role,expires_at FROM project_invitations
         WHERE group_id=? AND expires_at>? ORDER BY username",
    )
    .bind(&group)
    .bind(Utc::now().to_rfc3339())
    .fetch_all(&state.db)
    .await?;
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
    let owner = require_auth(&headers, &state, true).await?;
    let username = input.username.trim();
    if !(3..=64).contains(&username.len()) || username.chars().any(char::is_control) {
        return Err(ApiError::bad_request("Username must be 3 to 64 characters"));
    }
    let role = input.role.as_str();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    super::ensure_project_group_exists(&mut tx, Some(&group)).await?;
    let account =
        sqlx::query_as::<_, (String, String)>("SELECT id,role FROM users WHERE username=?")
            .bind(username)
            .fetch_optional(&mut *tx)
            .await?;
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
        &owner,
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
    let owner = require_auth(&headers, &state, true).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let role = input.role.as_str();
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
        &owner,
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
    let owner = require_auth(&headers, &state, true).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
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
        &owner,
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
    let owner = require_auth(&headers, &state, true).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let username: String = sqlx::query_scalar(
        "DELETE FROM project_invitations WHERE group_id=? AND id=? RETURNING username",
    )
    .bind(&group)
    .bind(&invite)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("Invitation not found"))?;
    record_access(
        &mut tx,
        &owner,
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
        if membership(&mut tx, &group, &user.user_id).await? != "operator" {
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
