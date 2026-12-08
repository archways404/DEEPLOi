pub(super) mod device;

use super::*;
use crate::security::{random_token, token_hash};
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::Digest;
use zeroize::Zeroizing;

const TOKEN_ENDPOINT: &str = "https://github.com/login/oauth/access_token";
const CALLBACK: &str = "/api/integrations/github/oauth/callback";
const BROWSER_COOKIE: &str = "deplj_github_flow";
static REFRESH: Mutex<()> = Mutex::const_new(());

#[derive(Clone)]
pub(crate) struct Settings {
    client_id: String,
    client_secret: secrecy::SecretString,
}

impl Settings {
    pub(crate) fn from_env() -> Result<Option<Self>> {
        let read = |key| {
            std::env::var(key)
                .ok()
                .filter(|value| !value.trim().is_empty())
        };
        match (
            read("DEPLJ_GITHUB_OAUTH_CLIENT_ID"),
            read("DEPLJ_GITHUB_OAUTH_CLIENT_SECRET"),
        ) {
            (None, None) => Ok(None),
            (Some(client_id), Some(client_secret)) => Ok(Some(Self {
                client_id,
                client_secret: client_secret.into(),
            })),
            _ => anyhow::bail!("Configure both DEEPLOi GitHub OAuth variables."),
        }
    }
}

fn settings(state: &AppState) -> ApiResult<&Settings> {
    state
        .config
        .github_oauth
        .as_ref()
        .filter(|_| !state.config.demo_mode)
        .ok_or_else(|| ApiError::not_found("GitHub OAuth is not configured"))
}

pub(super) async fn start(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<Response> {
    require_auth(&headers, &state, true).await?;
    let app = settings(&state)?;
    let session = cookie_value(&headers, "deplj_session")
        .ok_or_else(|| ApiError::forbidden("Sign in before connecting GitHub"))?;
    let origin = validate_public_url(&state.effective_public_url().await)?;
    let redirect = format!("{origin}{CALLBACK}");
    let flow = random_token(32);
    let browser = random_token(32);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(browser.as_bytes()));
    let now = Utc::now();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("DELETE FROM github_oauth_flows WHERE expires_at<=? OR session_hash=?")
        .bind(now.to_rfc3339())
        .bind(token_hash(&session))
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO github_oauth_flows VALUES (?,?,?,?,?)")
        .bind(token_hash(&flow))
        .bind(token_hash(&browser))
        .bind(token_hash(&session))
        .bind(&redirect)
        .bind((now + ChronoDuration::minutes(10)).to_rfc3339())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let mut url =
        url::Url::parse("https://github.com/login/oauth/authorize").expect("fixed GitHub URL");
    url.query_pairs_mut().extend_pairs([
        ("client_id", app.client_id.as_str()),
        ("redirect_uri", &redirect),
        ("scope", "repo"),
        ("state", &flow),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("prompt", "select_account"),
    ]);
    let secure = if origin.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    Ok((
        [(header::CACHE_CONTROL, "no-store".to_owned()), (header::SET_COOKIE,
          format!("{BROWSER_COOKIE}={browser}; Path={CALLBACK}; HttpOnly; SameSite=Lax; Max-Age=600{secure}"))],
        axum::Json(json!({"url":url.as_str()})),
    ).into_response())
}

#[derive(Deserialize)]
pub(super) struct Callback {
    state: Option<String>,
    code: Option<String>,
    error: Option<String>,
}

pub(super) async fn callback(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(input): Query<Callback>,
) -> Response {
    let outcome = finish(&state, &headers, input).await.unwrap_or("failed");
    let secure = if state.effective_public_url().await.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    (
        [
            (
                header::LOCATION,
                format!("/integrations?github_oauth={outcome}"),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
            (header::REFERRER_POLICY, "no-referrer".to_owned()),
            (
                header::SET_COOKIE,
                format!(
                    "{BROWSER_COOKIE}=; Path={CALLBACK}; HttpOnly; SameSite=Lax; Max-Age=0{secure}"
                ),
            ),
        ],
        StatusCode::SEE_OTHER,
    )
        .into_response()
}

async fn finish(state: &AppState, headers: &HeaderMap, input: Callback) -> ApiResult<&'static str> {
    let app = settings(state)?;
    let invalid = || ApiError::bad_request("Start a new GitHub authorization");
    let flow = input
        .state
        .filter(|value| value.len() == 43)
        .ok_or_else(invalid)?;
    let browser = cookie_value(headers, BROWSER_COOKIE)
        .filter(|value| value.len() == 43)
        .ok_or_else(invalid)?;
    let (redirect, session) = take_flow(&state.db, &flow, &browser)
        .await?
        .ok_or_else(invalid)?;
    if input.error.is_some() {
        return Ok("cancelled");
    }
    let code = input
        .code
        .filter(|value| !value.is_empty() && value.len() <= 1024)
        .ok_or_else(invalid)?;
    let token = exchange(
        app,
        &[
            ("code", &code),
            ("code_verifier", &browser),
            ("redirect_uri", &redirect),
        ],
    )
    .await
    .map_err(|_| ApiError::conflict("GitHub authorization failed"))?;
    let user = verify_account(state, &token).await?;
    save(state, &session, &user, &token).await?;
    Ok("connected")
}

async fn verify_account(state: &AppState, token: &Token) -> ApiResult<GitHubUser> {
    state
        .http
        .get("https://api.github.com/user")
        .header("Accept", "application/vnd.github+json")
        .bearer_auth(&token.access_token)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| ApiError::conflict("GitHub account could not be verified"))?
        .json::<GitHubUser>()
        .await
        .map_err(|_| ApiError::conflict("GitHub account could not be verified"))
}

async fn take_flow(
    db: &SqlitePool,
    flow: &str,
    browser: &str,
) -> sqlx::Result<Option<(String, String)>> {
    sqlx::query_as(
        "DELETE FROM github_oauth_flows WHERE state_hash=? AND browser_hash=? AND expires_at>?
         AND session_hash IN (SELECT token_hash FROM sessions JOIN users ON users.id=sessions.user_id
         WHERE sessions.expires_at>? AND users.role='owner') RETURNING redirect_uri,session_hash",
    )
    .bind(token_hash(flow)).bind(token_hash(browser))
    .bind(Utc::now().to_rfc3339()).bind(Utc::now().to_rfc3339())
    .fetch_optional(db).await
}

#[derive(Deserialize)]
struct GitHubUser {
    id: i64,
    login: String,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: Option<i64>,
    refresh_token: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Token {
    access_token: String,
    expires_at: Option<i64>,
    refresh_token: Option<String>,
    #[serde(default)]
    device_client_id: Option<String>,
}

impl Drop for Token {
    fn drop(&mut self) {
        self.access_token.zeroize();
        self.refresh_token.zeroize();
    }
}

async fn exchange(app: &Settings, fields: &[(&str, &str)]) -> Result<Token> {
    exchange_at(app, fields, TOKEN_ENDPOINT).await
}

async fn exchange_at(app: &Settings, fields: &[(&str, &str)], endpoint: &str) -> Result<Token> {
    let mut form = vec![
        ("client_id", app.client_id.as_str()),
        ("client_secret", app.client_secret.expose_secret()),
    ];
    form.extend_from_slice(fields);
    provider_post::<TokenResponse>(endpoint, &form)
        .await?
        .into_token()
}

async fn provider_post<T: serde::de::DeserializeOwned>(
    endpoint: &str,
    form: &[(&str, &str)],
) -> Result<T> {
    reqwest::Client::builder()
        .user_agent(concat!("DEEPLOi/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()?
        .post(endpoint)
        .header("Accept", "application/json")
        .form(form)
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("GitHub could not be reached"))?
        .error_for_status()
        .map_err(|_| anyhow::anyhow!("GitHub rejected authorization"))?
        .json()
        .await
        .map_err(|_| anyhow::anyhow!("GitHub authorization must be renewed"))
}

impl TokenResponse {
    fn into_token(self) -> Result<Token> {
        let response = self;
        ensure!(
            !response.access_token.is_empty() && response.access_token.len() <= 4096,
            "GitHub returned an invalid access token"
        );
        let expires_at = response
            .expires_in
            .map(|seconds| {
                ensure!(
                    (1..=31_536_000).contains(&seconds),
                    "GitHub returned an invalid expiry"
                );
                ensure!(
                    response
                        .refresh_token
                        .as_ref()
                        .is_some_and(|value| !value.is_empty()),
                    "GitHub did not return a refresh token"
                );
                Ok::<i64, anyhow::Error>(Utc::now().timestamp() + seconds)
            })
            .transpose()?;
        Ok(Token {
            access_token: response.access_token,
            expires_at,
            refresh_token: response.refresh_token,
            device_client_id: None,
        })
    }
}

async fn save(state: &AppState, session: &str, user: &GitHubUser, token: &Token) -> ApiResult<()> {
    let now = Utc::now().to_rfc3339();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let actor: Option<String> = sqlx::query_scalar(
        "SELECT user_id FROM sessions JOIN users ON users.id=sessions.user_id
         WHERE token_hash=? AND expires_at>? AND users.role='owner'",
    )
    .bind(session)
    .bind(&now)
    .fetch_optional(&mut *tx)
    .await?;
    let actor = actor.ok_or_else(|| ApiError::forbidden("Sign in and connect GitHub again"))?;
    let preferred_name = format!("GitHub @{}", user.login);
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM integrations WHERE kind='github' AND name=? AND github_oauth_user_id IS NOT ?)",
    ).bind(&preferred_name).bind(user.id).fetch_one(&mut *tx).await?;
    let name = if used {
        format!("{preferred_name} ({})", Uuid::now_v7())
    } else {
        preferred_name
    };
    let id: String = sqlx::query_scalar(
        "INSERT INTO integrations(id,kind,name,base_url,config_json,status,last_checked_at,created_at,updated_at,github_oauth_user_id)
         VALUES (?,'github',?,'https://api.github.com','{}','connected',?,?,?,?)
         ON CONFLICT(github_oauth_user_id) WHERE github_oauth_user_id IS NOT NULL DO UPDATE
         SET name=excluded.name,status='connected',last_error=NULL,last_checked_at=excluded.last_checked_at,
             updated_at=excluded.updated_at RETURNING id",
    ).bind(Uuid::now_v7().to_string()).bind(name)
    .bind(&now).bind(&now).bind(&now).bind(user.id).fetch_one(&mut *tx).await?;
    let (nonce, ciphertext) = state.vault.encrypt(&Zeroizing::new(
        serde_json::to_vec(token).map_err(anyhow::Error::from)?,
    ))?;
    let secret_id: String = sqlx::query_scalar(
        "INSERT INTO secrets(id,scope_type,scope_id,name,nonce,ciphertext,created_at,updated_at)
         VALUES (?,'integration',?,'credential',?,?,?,?) ON CONFLICT(scope_type,scope_id,name)
         DO UPDATE SET nonce=excluded.nonce,ciphertext=excluded.ciphertext,updated_at=excluded.updated_at RETURNING id",
    ).bind(Uuid::now_v7().to_string()).bind(&id).bind(nonce).bind(ciphertext)
    .bind(&now).bind(&now).fetch_one(&mut *tx).await?;
    sqlx::query("INSERT INTO integration_secrets(integration_id,purpose,secret_id) VALUES (?,'credential',?)
                 ON CONFLICT(integration_id,purpose) DO UPDATE SET secret_id=excluded.secret_id")
        .bind(&id).bind(secret_id).execute(&mut *tx).await?;
    tx.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&actor),
        "integration.github_oauth.connect",
        "integration",
        Some(&id),
        "success",
        json!({"github_user_id":user.id}),
    )
    .await?;
    Ok(())
}

pub(crate) async fn access_token(state: &AppState, id: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
    let _refresh = REFRESH.lock().await;
    let row = sqlx::query(
        "SELECT s.id,s.nonce,s.ciphertext,i.github_oauth_user_id FROM integrations i
         JOIN integration_secrets x ON x.integration_id=i.id AND x.purpose='credential'
         JOIN secrets s ON s.id=x.secret_id WHERE i.id=? AND i.kind='github'",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let ciphertext: Vec<u8> = row.get("ciphertext");
    let bytes = state.vault.decrypt(row.get("nonce"), &ciphertext)?;
    if row.get::<Option<i64>, _>("github_oauth_user_id").is_none() {
        return Ok(Some(bytes));
    }
    let mut token: Token =
        serde_json::from_slice(&bytes).context("GitHub authorization must be renewed")?;
    if token
        .expires_at
        .is_some_and(|expiry| expiry <= Utc::now().timestamp() + 120)
    {
        let refresh = token
            .refresh_token
            .as_deref()
            .context("Reconnect your GitHub account")?;
        token = if let Some(client) = token.device_client_id.as_deref() {
            let mut next = provider_post::<TokenResponse>(
                TOKEN_ENDPOINT,
                &[
                    ("client_id", client),
                    ("grant_type", "refresh_token"),
                    ("refresh_token", refresh),
                ],
            )
            .await?
            .into_token()?;
            next.device_client_id = Some(client.into());
            next
        } else {
            let app = state
                .config
                .github_oauth
                .as_ref()
                .context("Restore the GitHub OAuth configuration")?;
            exchange(
                app,
                &[("grant_type", "refresh_token"), ("refresh_token", refresh)],
            )
            .await?
        };
        let (nonce, updated) = state
            .vault
            .encrypt(&Zeroizing::new(serde_json::to_vec(&token)?))?;
        let result = sqlx::query(
            "UPDATE secrets SET nonce=?,ciphertext=?,updated_at=? WHERE id=? AND ciphertext=?",
        )
        .bind(nonce)
        .bind(updated)
        .bind(Utc::now().to_rfc3339())
        .bind(row.get::<String, _>("id"))
        .bind(ciphertext)
        .execute(&state.db)
        .await?;
        ensure!(
            result.rows_affected() == 1,
            "GitHub authorization changed. Retry the operation."
        );
    }
    Ok(Some(Zeroizing::new(token.access_token.as_bytes().to_vec())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;
    use std::{
        path::PathBuf,
        sync::{Arc, atomic::AtomicI64},
    };

    pub(super) async fn fixture() -> AppState {
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&db).await.unwrap();
        sqlx::query("INSERT INTO users VALUES ('u','owner','fixture','owner','now','now')")
            .execute(&db)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO sessions VALUES ('s','u',?,'csrf','2099-01-01T00:00:00Z','now','now')",
        )
        .bind(token_hash("session"))
        .execute(&db)
        .await
        .unwrap();
        AppState {
            db,
            config: Arc::new(crate::config::Config {
                bind: "127.0.0.1:8080".parse().unwrap(),
                database_url: "sqlite::memory:".into(),
                data_dir: PathBuf::new(),
                public_url: "https://deploy.example.test".into(),
                host_address: "127.0.0.1".into(),
                docker_bind_address: "127.0.0.1".into(),
                port_start: 22000,
                port_end: 23000,
                master_key_file: PathBuf::new(),
                frontend_dist: PathBuf::new(),
                setup_token: "fixture".into(),
                demo_mode: false,
                public_demo: false,
                full_setup: false,
                bundled_runtimes: false,
                local_k3s: false,
                notification_target: None,
                github_oauth: Some(Settings {
                    client_id: "fixture-client".into(),
                    client_secret: "fixture-client-secret".into(),
                }),
            }),
            vault: Arc::new(crate::security::SecretVault::ephemeral()),
            events: tokio::sync::broadcast::channel(16).0,
            http: reqwest::Client::new(),
            worker_heartbeat: Arc::new(AtomicI64::new(0)),
            telemetry: crate::telemetry::Telemetry::new(),
        }
    }

    #[tokio::test]
    async fn start_binds_pkce_to_callback_cookie_and_rejects_replay() {
        let state = fixture().await;
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_static("deplj_session=session"),
        );
        headers.insert("x-csrf-token", HeaderValue::from_static("csrf"));
        let response = start(headers, State(state.clone())).await.unwrap();
        let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(cookie.contains("HttpOnly; SameSite=Lax") && cookie.ends_with("; Secure"));
        let browser = cookie
            .split(';')
            .next()
            .unwrap()
            .split_once('=')
            .unwrap()
            .1
            .to_owned();
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        let url = url::Url::parse(payload["url"].as_str().unwrap()).unwrap();
        let values = url.query_pairs().collect::<HashMap<_, _>>();
        assert_eq!(url.host_str(), Some("github.com"));
        assert_eq!(
            values["code_challenge"],
            URL_SAFE_NO_PAD.encode(Sha256::digest(&browser))
        );
        assert_eq!(values["code_challenge_method"], "S256");
        let flow = &values["state"];
        assert!(
            take_flow(&state.db, flow, "another-browser")
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            take_flow(&state.db, flow, &browser)
                .await
                .unwrap()
                .unwrap()
                .1,
            token_hash("session")
        );
        assert!(
            take_flow(&state.db, flow, &browser)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn provider_refresh_posts_all_parameters_and_accepts_rotated_token() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/token", listener.local_addr().unwrap());
        let provider = Router::new().route("/token", post(|body: String| async move {
            let form = url::form_urlencoded::parse(body.as_bytes()).collect::<HashMap<_, _>>();
            assert_eq!(form["client_id"], "fixture-client");
            assert_eq!(form["client_secret"], "fixture-secret");
            assert_eq!(form["grant_type"], "refresh_token");
            assert_eq!(form["refresh_token"], "prior-refresh");
            axum::Json(json!({"access_token":"new-access","refresh_token":"rotated-refresh","expires_in":3600}))
        }));
        let server = tokio::spawn(async move { axum::serve(listener, provider).await.unwrap() });
        let app = Settings {
            client_id: "fixture-client".into(),
            client_secret: "fixture-secret".into(),
        };
        let token = exchange_at(
            &app,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", "prior-refresh"),
            ],
            &endpoint,
        )
        .await
        .unwrap();
        assert_eq!(token.access_token, "new-access");
        assert_eq!(token.refresh_token.as_deref(), Some("rotated-refresh"));
        assert!(token.expires_at.unwrap() > Utc::now().timestamp());
        server.abort();
    }

    #[tokio::test]
    async fn reconnect_rotates_encrypted_token_without_changing_integration_id() {
        let state = fixture().await;
        let session = token_hash("session");
        let mut user = GitHubUser {
            id: 983,
            login: "octocat".into(),
        };
        let mut token = Token {
            access_token: "fixture-first".into(),
            expires_at: None,
            refresh_token: None,
            device_client_id: None,
        };
        save(&state, &session, &user, &token).await.unwrap();
        let id: String = sqlx::query_scalar("SELECT id FROM integrations")
            .fetch_one(&state.db)
            .await
            .unwrap();
        user.login = "new-handle".into();
        token.access_token = "fixture-second".into();
        save(&state, &session, &user, &token).await.unwrap();
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM integrations")
            .fetch_all(&state.db)
            .await
            .unwrap();
        assert_eq!(ids, vec![id.clone()]);
        let (env, redactions) = crate::runtime::git_auth_for_integration(
            &state,
            Some(&id),
            "https://github.com/example/repo.git",
        )
        .await
        .unwrap();
        assert!(!env.is_empty() && redactions.iter().any(|value| value == "fixture-second"));
        assert!(redactions.iter().all(|value| value != "fixture-first"));
    }
}
