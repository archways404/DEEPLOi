use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, Utc};
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use url::Url;

use crate::AppState;

const MAX_ATTEMPTS: i64 = 4;
const CLAIM_SECONDS: i64 = 30;
const EXPIRE_SECONDS: i64 = 7 * 24 * 60 * 60;

#[derive(Clone)]
pub(crate) struct Target {
    url: Url,
    token: Option<SecretString>,
    fingerprint: String,
}

impl Target {
    pub(crate) fn from_env() -> Option<Self> {
        let endpoint = std::env::var("DEPLJ_NOTIFICATIONS_WEBHOOK_URL").ok()?;
        if endpoint.trim().is_empty() {
            return None;
        }
        let token = std::env::var("DEPLJ_NOTIFICATIONS_WEBHOOK_TOKEN").ok();
        Self::new(&endpoint, token).or_else(|| {
            tracing::warn!(
                "Operational notifications disabled because the webhook settings are invalid"
            );
            None
        })
    }

    fn new(endpoint: &str, token: Option<String>) -> Option<Self> {
        let url = Url::parse(endpoint.trim()).ok()?;
        if url.scheme() != "https"
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return None;
        }
        let token = token.filter(|value| !value.is_empty());
        if token.as_deref().is_some_and(|value| {
            value.len() > 4096 || reqwest::header::HeaderValue::from_str(value).is_err()
        }) {
            return None;
        }
        let fingerprint = hex::encode(Sha256::digest(url.as_str()));
        Some(Self {
            url,
            token: token.map(SecretString::from),
            fingerprint,
        })
    }
}

pub async fn start(state: AppState) -> Result<()> {
    let target = state.config.notification_target.clone();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    if let Some(target) = &target {
        sqlx::query("INSERT INTO notification_target(singleton,fingerprint) VALUES(1,?) ON CONFLICT(singleton) DO UPDATE SET fingerprint=excluded.fingerprint")
            .bind(&target.fingerprint).execute(&mut *tx).await?;
    } else {
        sqlx::query("DELETE FROM notification_target")
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE notification_deliveries SET status='failed',finished_at=unixepoch(),last_error='Webhook receiver changed or was disabled' WHERE status='pending' AND target NOT IN (SELECT fingerprint FROM notification_target)")
        .execute(&mut *tx).await?;
    tx.commit().await?;
    if let Some(target) = target {
        let client = reqwest::Client::builder()
            .user_agent(format!("DEPLj/{}", crate::VERSION))
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()?;
        tokio::spawn(async move {
            loop {
                match deliver_one(&state, &client, &target).await {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(error) => tracing::warn!(%error, "notification queue iteration failed"),
                }
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        });
    }
    Ok(())
}

#[derive(sqlx::FromRow, Serialize)]
struct Delivery {
    id: String,
    event: String,
    subject: String,
    scope: Option<String>,
    path: String,
    created_at: i64,
    status: String,
    attempts: i64,
    last_error: Option<String>,
}

pub(crate) async fn history(state: &AppState) -> Result<Value> {
    let items = sqlx::query_as::<_, Delivery>(
        "SELECT id,event,subject,scope,path,created_at,status,attempts,last_error
         FROM notification_deliveries ORDER BY sequence DESC LIMIT 25",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(json!({"configured":state.config.notification_target.is_some(),"items":items}))
}

pub(crate) async fn test_delivery(db: &SqlitePool) -> Result<bool> {
    let inserted = sqlx::query(
        "INSERT INTO notification_deliveries(target,event,subject,path)
         SELECT fingerprint,'notification.test','DEPLj','/settings' FROM notification_target
         WHERE NOT EXISTS (SELECT 1 FROM notification_deliveries WHERE event='notification.test' AND created_at>=unixepoch()-10)",
    )
    .execute(db)
    .await?;
    Ok(inserted.rows_affected() != 0)
}

async fn claim(db: &SqlitePool, target: &str, now: i64) -> Result<Option<Delivery>> {
    sqlx::query(
        "UPDATE notification_deliveries SET status='failed',finished_at=?,last_error='Notification delivery window expired'
         WHERE status='pending' AND target=? AND next_at<=? AND (attempts>=? OR created_at<?)",
    )
    .bind(now).bind(target).bind(now).bind(MAX_ATTEMPTS).bind(now - EXPIRE_SECONDS).execute(db).await?;
    sqlx::query(
        "DELETE FROM notification_deliveries WHERE id IN (
            SELECT id FROM notification_deliveries WHERE status!='pending' ORDER BY sequence DESC LIMIT -1 OFFSET 200
         )",
    )
    .execute(db).await?;
    Ok(sqlx::query_as::<_, Delivery>(
        "UPDATE notification_deliveries SET attempts=attempts+1,next_at=?
         WHERE id=(SELECT id FROM notification_deliveries WHERE target=? AND status='pending' AND next_at<=? AND attempts<? ORDER BY sequence LIMIT 1)
         RETURNING id,event,subject,scope,path,created_at,status,attempts,last_error",
    )
    .bind(now + CLAIM_SECONDS).bind(target).bind(now).bind(MAX_ATTEMPTS).fetch_optional(db).await?)
}

async fn deliver_one(state: &AppState, client: &reqwest::Client, target: &Target) -> Result<bool> {
    let Some(delivery) = claim(&state.db, &target.fingerprint, Utc::now().timestamp()).await?
    else {
        return Ok(false);
    };
    let origin = state.effective_public_url().await;
    let (retryable, error) = send(client, target, &delivery, &origin).await;
    record_result(
        &state.db,
        &delivery,
        retryable,
        error,
        Utc::now().timestamp(),
    )
    .await?;
    Ok(true)
}

async fn record_result(
    db: &SqlitePool,
    delivery: &Delivery,
    retryable: bool,
    error: Option<String>,
    now: i64,
) -> Result<()> {
    let outcome = match error {
        None => "delivered",
        Some(_) if retryable && delivery.attempts < MAX_ATTEMPTS => "pending",
        Some(_) => "failed",
    };
    sqlx::query("UPDATE notification_deliveries SET status=?,last_error=?,next_at=?,finished_at=? WHERE id=? AND status='pending' AND attempts=?")
        .bind(outcome).bind(error).bind(now + 15 * (1 << delivery.attempts))
        .bind((outcome!="pending").then_some(now)).bind(&delivery.id).bind(delivery.attempts)
        .execute(db).await?;
    Ok(())
}

async fn send(
    client: &reqwest::Client,
    target: &Target,
    delivery: &Delivery,
    origin: &str,
) -> (bool, Option<String>) {
    let timestamp = DateTime::from_timestamp(delivery.created_at, 0).map(|time| time.to_rfc3339());
    let mut request = client.post(target.url.clone())
        .header("X-DEPLj-Delivery", &delivery.id)
        .json(&json!({
            "id": delivery.id, "event": delivery.event, "subject": delivery.subject, "scope": delivery.scope,
            "occurred_at": timestamp, "url": format!("{}{}", origin.trim_end_matches('/'), delivery.path)
        }));
    if let Some(token) = &target.token {
        request = request.bearer_auth(token.expose_secret());
    }
    match request.send().await {
        Ok(response) if response.status().is_success() => (false, None),
        Ok(response) => {
            let code = response.status();
            (
                code.is_server_error() || code.as_u16() == 429,
                Some(format!("Receiver returned HTTP {}", code.as_u16())),
            )
        }
        Err(_) => (true, Some("Could not reach the webhook receiver".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        extract::State,
        http::{HeaderMap, StatusCode},
        routing::post,
    };
    use std::sync::{Arc, Mutex};

    async fn database() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&db).await.unwrap();
        db
    }

    #[tokio::test]
    async fn queues_deployment_and_backup_transitions_only_when_enabled() {
        let db = database().await;
        sqlx::raw_sql(
            "INSERT INTO project_groups(id,name,created_at,updated_at) VALUES ('group','Studio','now','now');
             INSERT INTO projects(id,slug,name,group_id,created_at,updated_at) VALUES ('source','studio','Studio','group','now','now');
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at) VALUES ('env','source','Production','prod','main','now','now');
             INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at)
             VALUES ('first','source','env','a','main','owner','manual','queued',1,'{}','now','now'),
                    ('second','source','env','b','main','owner','manual','queued',1,'{}','now','now');
             UPDATE releases SET status='failed' WHERE id='first';
             INSERT INTO notification_target VALUES (1,'receiver');
             UPDATE releases SET status='ready' WHERE id='second';
             UPDATE releases SET status='ready' WHERE id='second';
             UPDATE releases SET status='active' WHERE id='second';
             INSERT INTO jobs(id,job_type,payload_json,idempotency_key,created_at,updated_at)
             VALUES ('promote','release.promote','{\"release_id\":\"second\"}','promote-key','now','now'),
                    ('apply','cluster.application.apply','{}','apply-key','now','now');
             UPDATE jobs SET status='failed' WHERE id='promote';
             INSERT INTO clusters(id,name,provider,created_at,updated_at) VALUES ('cluster','Cluster','kubernetes','now','now');
             INSERT INTO kubernetes_applications(id,cluster_id,application,namespace,manifest_yaml,manifest_hash,job_id,created_at,updated_at)
             VALUES ('application','cluster','Studio','prod','','hash','apply','now','now');
             UPDATE jobs SET status='retrying' WHERE id='apply';
             UPDATE jobs SET status='succeeded' WHERE id='apply';
             INSERT INTO project_backup_schedules VALUES ('group',1,12,2,100,NULL);
             UPDATE project_backup_schedules SET missed_at=42 WHERE project_id='group';
             UPDATE project_backup_schedules SET missed_at=42 WHERE project_id='group';
             INSERT INTO project_backup_runs(id,project_id,destination,phase,created_at)
             VALUES ('backup','group','storage','upload',44);
             UPDATE project_backup_runs SET error='first upload failed' WHERE id='backup';
             UPDATE project_backup_runs SET error='another retry failed' WHERE id='backup';
             UPDATE project_backup_runs SET phase='ready',error=NULL WHERE id='backup';
             INSERT INTO settings(key,value_json,updated_at) VALUES ('last_database_snapshot','1','now');
             UPDATE settings SET value_json='2' WHERE key='last_database_snapshot';",
        )
        .execute(&db)
        .await
        .unwrap();
        let events: Vec<String> =
            sqlx::query_scalar("SELECT event FROM notification_deliveries ORDER BY sequence")
                .fetch_all(&db)
                .await
                .unwrap();
        assert_eq!(
            events,
            [
                "deployment.docker.ready",
                "deployment.docker.active",
                "deployment.docker.promotion_failed",
                "deployment.kubernetes.succeeded",
                "backup.offhost.missed",
                "backup.offhost.retrying",
                "backup.offhost.ready",
                "backup.database.ready",
                "backup.database.ready",
            ]
        );
    }

    type Requests = Arc<Mutex<Vec<(HeaderMap, Value)>>>;

    async fn receive(
        State(requests): State<Requests>,
        headers: HeaderMap,
        Json(body): Json<Value>,
    ) -> StatusCode {
        let mut requests = requests.lock().unwrap();
        requests.push((headers, body));
        if requests.len() == 1 {
            StatusCode::SERVICE_UNAVAILABLE
        } else {
            StatusCode::NO_CONTENT
        }
    }

    #[tokio::test]
    async fn retries_receiver_errors_with_the_same_delivery_id() {
        let db = database().await;
        sqlx::query("INSERT INTO notification_target VALUES (1,'receiver')")
            .execute(&db)
            .await
            .unwrap();
        assert!(test_delivery(&db).await.unwrap());
        assert!(!test_delivery(&db).await.unwrap());
        let requests = Requests::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let server_requests = requests.clone();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new()
                    .route("/", post(receive))
                    .with_state(server_requests),
            )
            .await
            .unwrap()
        });
        let target = Target {
            url: Url::parse(&endpoint).unwrap(),
            token: Some(SecretString::from("fixture")),
            fingerprint: "receiver".into(),
        };
        let client = reqwest::Client::new();
        let now = Utc::now().timestamp();
        let first = claim(&db, "receiver", now).await.unwrap().unwrap();
        assert!(claim(&db, "receiver", now).await.unwrap().is_none());
        let (retry, error) = send(&client, &target, &first, "https://deplj.example").await;
        assert!(retry);
        assert_eq!(error.as_deref(), Some("Receiver returned HTTP 503"));
        record_result(&db, &first, retry, error, now).await.unwrap();
        assert!(claim(&db, "receiver", now + 29).await.unwrap().is_none());
        let second = claim(&db, "receiver", now + 30).await.unwrap().unwrap();
        assert_eq!(second.attempts, 2);
        let (retry, error) = send(&client, &target, &second, "https://deplj.example").await;
        assert!(error.is_none());
        record_result(&db, &second, retry, error, now + 30)
            .await
            .unwrap();
        let status: String = sqlx::query_scalar("SELECT status FROM notification_deliveries")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(status, "delivered");
        server.abort();
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].0["x-deplj-delivery"],
            requests[1].0["x-deplj-delivery"]
        );
        assert_eq!(requests[0].0["authorization"], "Bearer fixture");
        assert_eq!(requests[0].1, requests[1].1);
        assert_eq!(requests[0].1["url"], "https://deplj.example/settings");
        assert!(!requests[0].1.to_string().contains("fixture"));
    }

    #[test]
    fn only_credential_free_https_urls_are_valid() {
        assert!(Target::new("https://receiver.example/hook", None).is_some());
        assert!(Target::new("http://receiver.example/hook", None).is_none());
        assert!(Target::new("https://user:pass@receiver.example/hook", None).is_none());
        assert!(Target::new("https://receiver.example/hook", Some("line\nbreak".into())).is_none());
    }
}
