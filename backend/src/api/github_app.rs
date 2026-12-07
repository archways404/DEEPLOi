use anyhow::{Context, Result, ensure};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use chrono::Utc;
use ring::{
    rand::SystemRandom,
    signature::{RSA_PKCS1_SHA256, RsaKeyPair},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{ApiError, ApiResult, GitHubRepository, audit, require_auth};
use crate::AppState;

const KEY_PURPOSE: &str = "github_app_private_key";

#[derive(Deserialize, Serialize)]
pub(crate) struct Installation {
    app_id: u64,
    installation_id: u64,
    owner: String,
    repository: String,
}

#[derive(Deserialize)]
pub(crate) struct Input {
    name: String,
    private_key: String,
    #[serde(flatten)]
    installation: Installation,
}

pub(crate) struct Connection {
    installation: Installation,
    private_key: Zeroizing<Vec<u8>>,
}

impl Installation {
    fn validate(&self) -> bool {
        self.app_id > 0
            && self.installation_id > 0
            && [&self.owner, &self.repository].iter().all(|part| {
                !part.is_empty()
                    && part.len() <= 100
                    && !matches!(part.as_str(), "." | "..")
                    && part.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
                    })
            })
    }
}

fn app_jwt(app_id: u64, pem: &[u8]) -> Result<Zeroizing<String>> {
    ensure!(pem.len() <= 8192, "GitHub App key is too large");
    let pem = std::str::from_utf8(pem)?.trim();
    let mut lines = pem.lines();
    let kind = lines.next().context("Missing PEM header")?;
    let footer = match kind {
        "-----BEGIN RSA PRIVATE KEY-----" => "-----END RSA PRIVATE KEY-----",
        "-----BEGIN PRIVATE KEY-----" => "-----END PRIVATE KEY-----",
        _ => anyhow::bail!("Expected a GitHub App RSA private key"),
    };
    let body = Zeroizing::new(
        lines
            .by_ref()
            .take_while(|line| *line != footer)
            .collect::<String>(),
    );
    let der = Zeroizing::new(STANDARD.decode(&*body)?);
    let key = if kind == "-----BEGIN RSA PRIVATE KEY-----" {
        RsaKeyPair::from_der(&der)
    } else {
        RsaKeyPair::from_pkcs8(&der)
    }
    .map_err(|_| anyhow::anyhow!("Invalid GitHub App RSA private key"))?;
    let time = Utc::now().timestamp();
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&json!({
        "iat":time - 60, "exp":time + 480, "iss":app_id.to_string(),
    }))?);
    let message = format!("{header}.{claims}");
    let mut signature = vec![0; key.public().modulus_len()];
    key.sign(
        &RSA_PKCS1_SHA256,
        &SystemRandom::new(),
        message.as_bytes(),
        &mut signature,
    )
    .map_err(|_| anyhow::anyhow!("Could not sign the GitHub App request"))?;
    Ok(Zeroizing::new(format!(
        "{message}.{}",
        URL_SAFE_NO_PAD.encode(signature)
    )))
}

impl Connection {
    pub(crate) fn matches_clone_url(&self, clone_url: &str) -> bool {
        clone_url.eq_ignore_ascii_case(&format!(
            "https://github.com/{}/{}.git",
            self.installation.owner, self.installation.repository,
        ))
    }

    pub(crate) async fn token(&self, state: &AppState) -> Result<Zeroizing<String>> {
        self.repository_token(state, json!({"contents":"read"}))
            .await
    }

    async fn repository_token(
        &self,
        state: &AppState,
        permissions: Value,
    ) -> Result<Zeroizing<String>> {
        #[derive(Deserialize)]
        struct AccessToken {
            token: String,
        }
        let jwt = app_jwt(self.installation.app_id, &self.private_key)?;
        let response = state
            .http
            .post(format!(
                "https://api.github.com/app/installations/{}/access_tokens",
                self.installation.installation_id
            ))
            .bearer_auth(jwt.as_str())
            .header("Accept", "application/vnd.github+json")
            .json(&json!({"repositories":[self.installation.repository],"permissions":permissions}))
            .send()
            .await
            .context("GitHub App token exchange is unavailable")?;
        ensure!(
            response.status() == StatusCode::CREATED,
            "GitHub App installation rejected the repository token request"
        );
        let body = response
            .json::<AccessToken>()
            .await
            .context("Invalid GitHub App token response")?;
        Ok(Zeroizing::new(body.token))
    }

    pub(crate) async fn publish_preview_check(
        &self,
        state: &AppState,
        sha: &str,
        external_id: &str,
        check_id: Option<i64>,
        mut payload: Value,
    ) -> Result<i64> {
        const NAME: &str = "DEPLj Kubernetes preview";
        let token = self
            .repository_token(state, json!({"checks":"write"}))
            .await?;
        let repo = format!(
            "https://api.github.com/repos/{}/{}",
            self.installation.owner, self.installation.repository
        );
        let auth = |request: reqwest::RequestBuilder| {
            request
                .bearer_auth(token.as_str())
                .header("Accept", "application/vnd.github+json")
        };
        let check_id = match check_id {
            Some(id) => Some(id),
            None => {
                let response = auth(state.http.get(format!("{repo}/commits/{sha}/check-runs")))
                    .query(&[("check_name", NAME), ("filter", "all"), ("per_page", "100")])
                    .send()
                    .await?
                    .error_for_status()?
                    .json::<Value>()
                    .await?;
                response["check_runs"]
                    .as_array()
                    .context("Invalid GitHub Checks response")?
                    .iter()
                    .find(|check| {
                        check["external_id"] == external_id
                            && check["app"]["id"].as_u64() == Some(self.installation.app_id)
                    })
                    .and_then(|check| check["id"].as_i64())
            }
        };
        payload["name"] = json!(NAME);
        payload["external_id"] = json!(external_id);
        let request = match check_id {
            Some(id) => state.http.patch(format!("{repo}/check-runs/{id}")),
            None => {
                payload["head_sha"] = json!(sha);
                state.http.post(format!("{repo}/check-runs"))
            }
        };
        let response = auth(request)
            .json(&payload)
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await?;
        response["id"]
            .as_i64()
            .context("GitHub did not return a check ID")
    }

    pub(super) async fn repository(&self, state: &AppState) -> Result<GitHubRepository> {
        let token = self.token(state).await?;
        #[derive(Deserialize)]
        struct Repositories {
            repositories: Vec<GitHubRepository>,
        }
        let response = state
            .http
            .get("https://api.github.com/installation/repositories")
            .bearer_auth(token.as_str())
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .context("GitHub repository lookup is unavailable")?;
        ensure!(
            response.status().is_success(),
            "GitHub App cannot read its configured repository"
        );
        let body = response
            .json::<Repositories>()
            .await
            .context("Invalid GitHub repository response")?;
        let repo = body
            .repositories
            .into_iter()
            .find(|repo| {
                repo.owner
                    .login
                    .eq_ignore_ascii_case(&self.installation.owner)
                    && repo
                        .name
                        .eq_ignore_ascii_case(&self.installation.repository)
            })
            .context("The repository is outside the configured installation")?;
        Ok(repo)
    }
}

pub(crate) async fn load(state: &AppState, id: &str) -> Result<Option<Connection>> {
    let row = sqlx::query_as::<_, (String, Vec<u8>, Vec<u8>)>(
        "SELECT i.config_json,s.nonce,s.ciphertext FROM integrations i
         JOIN integration_secrets x ON x.integration_id=i.id AND x.purpose=?
         JOIN secrets s ON s.id=x.secret_id WHERE i.id=? AND i.kind='github'",
    )
    .bind(KEY_PURPOSE)
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let Some((config, nonce, ciphertext)) = row else {
        return Ok(None);
    };
    let config: Value = serde_json::from_str(&config)?;
    let installation: Installation = serde_json::from_value(config["github_app"].clone())?;
    ensure!(
        installation.validate(),
        "Invalid stored GitHub App installation"
    );
    Ok(Some(Connection {
        installation,
        private_key: state.vault.decrypt(&nonce, &ciphertext)?,
    }))
}

pub(super) fn unavailable() -> ApiError {
    ApiError::conflict(
        "GitHub App authorization is unavailable. Check the installation, selected repository, and Contents permission.",
    )
}

pub(crate) async fn connect(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<Input>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    let name = input.name.trim();
    if name.is_empty() || name.len() > 120 || !input.installation.validate() {
        return Err(ApiError::bad_request(
            "Enter a name, numeric IDs, and a valid repository owner and name",
        ));
    }
    let connection = Connection {
        installation: input.installation,
        private_key: Zeroizing::new(input.private_key.into_bytes()),
    };
    app_jwt(connection.installation.app_id, &connection.private_key)
        .map_err(|_| ApiError::bad_request("Enter a valid GitHub App RSA private key"))?;
    connection
        .repository(&state)
        .await
        .map_err(|_| unavailable())?;
    let id = Uuid::now_v7().to_string();
    let secret_id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let (nonce, ciphertext) = state.vault.encrypt(&connection.private_key)?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("INSERT INTO integrations(id,kind,name,base_url,config_json,status,last_checked_at,created_at,updated_at)
                 VALUES (?,'github',?,'https://api.github.com',?,'connected',?,?,?)")
        .bind(&id).bind(name).bind(json!({"github_app":connection.installation}).to_string())
        .bind(&now).bind(&now).bind(&now).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO secrets(id,scope_type,scope_id,name,nonce,ciphertext,created_at,updated_at)
                 VALUES (?,'integration',?,?,?,?,?,?)",
    )
    .bind(&secret_id)
    .bind(&id)
    .bind(KEY_PURPOSE)
    .bind(nonce)
    .bind(ciphertext)
    .bind(&now)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO integration_secrets(integration_id,purpose,secret_id) VALUES (?,?,?)")
        .bind(&id)
        .bind(KEY_PURPOSE)
        .bind(secret_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    audit(
        &state.db,
        "user",
        Some(&user.user_id),
        "integration.github_app.connect",
        "integration",
        Some(&id),
        "success",
        json!({}),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(json!({"id":id}))))
}
