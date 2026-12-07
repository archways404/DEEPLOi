use super::*;

const DEVICE_URL: &str = "https://github.com/login/device";
const POLLING_LEASE: i64 = 65;

const DEFAULT_CLIENT_ID: &str = "Ov23lidB8xt1DKgavTD6";

pub(crate) fn client_id() -> Option<String> {
    let configured = std::env::var("DEPLJ_GITHUB_DEVICE_CLIENT_ID").unwrap_or_default();
    match configured.trim() {
        "disabled" => None,
        "" => Some(DEFAULT_CLIENT_ID.into()),
        id => Some(id.into()),
    }
}

async fn session(state: &AppState, headers: &HeaderMap) -> ApiResult<String> {
    require_auth(headers, state, true).await?;
    if state.config.demo_mode {
        return Err(ApiError::forbidden(
            "GitHub authorization is unavailable in demo mode",
        ));
    }
    cookie_value(headers, "deplj_session")
        .map(|session| token_hash(&session))
        .ok_or_else(|| ApiError::forbidden("Sign in before connecting GitHub"))
}

#[derive(Deserialize)]
struct DeviceCode {
    device_code: String,
    user_code: String,
    expires_in: i64,
    interval: i64,
}

fn unavailable() -> ApiError {
    ApiError::conflict("GitHub device authorization is unavailable. Try again.")
}

fn reply(body: Value) -> impl IntoResponse {
    ([(header::CACHE_CONTROL, "no-store")], axum::Json(body))
}

pub(in crate::api) async fn start(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<impl IntoResponse> {
    let session = session(&state, &headers).await?;
    let client_id =
        client_id().ok_or_else(|| ApiError::not_found("GitHub device flow is not configured"))?;
    let code: DeviceCode = provider_post(
        "https://github.com/login/device/code",
        &[("client_id", &client_id), ("scope", "repo offline_access")],
    )
    .await
    .map_err(|_| unavailable())?;
    if !(1..=1800).contains(&code.expires_in)
        || !(1..=300).contains(&code.interval)
        || code.device_code.is_empty()
        || code.device_code.len() > 4096
        || code.user_code.is_empty()
        || code.user_code.len() > 32
    {
        return Err(unavailable());
    }
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().timestamp();
    let (nonce, ciphertext) = state.vault.encrypt(code.device_code.as_bytes())?;
    sqlx::query("INSERT INTO github_device_flows VALUES (?,?,?,?,?,?,?,?)
                 ON CONFLICT(session_hash) DO UPDATE SET id=excluded.id,client_id=excluded.client_id,
                 nonce=excluded.nonce,ciphertext=excluded.ciphertext,expires_at=excluded.expires_at,
                 interval=excluded.interval,next_poll=excluded.next_poll")
        .bind(session).bind(&id).bind(client_id).bind(nonce).bind(ciphertext)
        .bind(now + code.expires_in).bind(code.interval).bind(now + code.interval)
        .execute(&state.db).await?;
    Ok(reply(
        json!({"id":id,"user_code":code.user_code,"verification_uri":DEVICE_URL,
                    "expires_in":code.expires_in,"retry_after":code.interval}),
    ))
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PollResponse {
    Authorized(TokenResponse),
    Waiting { error: String },
}

async fn claim(
    db: &SqlitePool,
    session: &str,
    id: &str,
    now: i64,
) -> sqlx::Result<Option<sqlx::sqlite::SqliteRow>> {
    sqlx::query(
        "UPDATE github_device_flows SET next_poll=?+MAX(interval,?) WHERE session_hash=? AND id=?
                 AND expires_at>? AND next_poll<=? RETURNING client_id,nonce,ciphertext,interval",
    )
    .bind(now)
    .bind(POLLING_LEASE)
    .bind(session)
    .bind(id)
    .bind(now)
    .bind(now)
    .fetch_optional(db)
    .await
}

pub(in crate::api) async fn poll(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<impl IntoResponse> {
    let session = session(&state, &headers).await?;
    let now = Utc::now().timestamp();
    let Some(row) = claim(&state.db, &session, &id, now).await? else {
        let next: Option<i64> = sqlx::query_scalar(
            "SELECT next_poll FROM github_device_flows WHERE session_hash=? AND id=? AND expires_at>?",
        ).bind(&session).bind(&id).bind(now).fetch_optional(&state.db).await?;
        return Ok(reply(match next {
            Some(next) => json!({"status":"pending","retry_after":(next - now).max(1)}),
            None => json!({"status":"expired"}),
        }));
    };
    let code = state
        .vault
        .decrypt(row.get("nonce"), row.get("ciphertext"))?;
    let code = std::str::from_utf8(&code).map_err(|_| unavailable())?;
    let client: String = row.get("client_id");
    let response: PollResponse = provider_post(
        TOKEN_ENDPOINT,
        &[
            ("client_id", &client),
            ("device_code", code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ],
    )
    .await
    .map_err(|_| unavailable())?;
    let body = match response {
        PollResponse::Waiting { error }
            if matches!(error.as_str(), "authorization_pending" | "slow_down") =>
        {
            let interval = row.get::<i64, _>("interval") + if error == "slow_down" { 5 } else { 0 };
            sqlx::query("UPDATE github_device_flows SET interval=?,next_poll=? WHERE session_hash=? AND id=?")
                .bind(interval).bind(Utc::now().timestamp() + interval).bind(&session).bind(&id)
                .execute(&state.db).await?;
            json!({"status":"pending","retry_after":interval})
        }
        PollResponse::Waiting { error } => {
            delete_flow(&state.db, &session, &id).await?;
            json!({"status":match error.as_str() {
                "access_denied" => "denied", "expired_token" => "expired", _ => "failed",
            }})
        }
        PollResponse::Authorized(response) => {
            let mut token = response.into_token().map_err(|_| unavailable())?;
            token.device_client_id = Some(client);
            let user = verify_account(&state, &token).await?;
            if !delete_flow(&state.db, &session, &id).await? {
                return Ok(reply(json!({"status":"expired"})));
            }
            save(&state, &session, &user, &token).await?;
            json!({"status":"connected"})
        }
    };
    Ok(reply(body))
}

async fn delete_flow(db: &SqlitePool, session: &str, id: &str) -> sqlx::Result<bool> {
    Ok(
        sqlx::query("DELETE FROM github_device_flows WHERE session_hash=? AND id=?")
            .bind(session)
            .bind(id)
            .execute(db)
            .await?
            .rows_affected()
            != 0,
    )
}

pub(in crate::api) async fn cancel(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let session = session(&state, &headers).await?;
    delete_flow(&state.db, &session, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn polls_are_session_bound_and_serialized() {
        let state = super::super::tests::fixture().await;
        let db = &state.db;
        let session = token_hash("session");
        sqlx::query(
            "INSERT INTO github_device_flows VALUES (?,'flow','fixture',X'00',X'00',700,90,100)",
        )
        .bind(&session)
        .execute(db)
        .await
        .unwrap();
        assert!(
            claim(db, "another-session", "flow", 100)
                .await
                .unwrap()
                .is_none()
        );
        assert!(claim(db, &session, "flow", 99).await.unwrap().is_none());
        assert!(claim(db, &session, "flow", 100).await.unwrap().is_some());
        assert!(claim(db, &session, "flow", 189).await.unwrap().is_none());
        assert!(claim(db, &session, "flow", 190).await.unwrap().is_some());
        assert!(!delete_flow(db, "another-session", "flow").await.unwrap());
        assert!(delete_flow(db, &session, "flow").await.unwrap());
        assert!(claim(db, &session, "flow", 300).await.unwrap().is_none());
    }

    #[test]
    fn interprets_provider_pending_slow_down_and_token_responses() {
        for code in [
            "authorization_pending",
            "slow_down",
            "access_denied",
            "expired_token",
        ] {
            let response = serde_json::from_value::<PollResponse>(json!({"error": code})).unwrap();
            assert!(matches!(response, PollResponse::Waiting { error } if error == code));
        }
        let response = serde_json::from_value::<PollResponse>(json!({
            "access_token":"fixture", "expires_in":3600,"refresh_token":"fixture-refresh",
        }))
        .unwrap();
        let PollResponse::Authorized(token) = response else {
            panic!("expected access token")
        };
        assert!(token.into_token().is_ok());
    }
}
