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

mod reminders;

const MAX_ATTEMPTS: i64 = 4;
const CLAIM_SECONDS: i64 = 30;
const EXPIRE_SECONDS: i64 = 7 * 24 * 60 * 60;

#[derive(Clone)]
pub(crate) struct Target {
    url: Url,
    token: Option<SecretString>,
    fingerprint: String,
    approval_reminder_hours: u32,
}

impl Target {
    pub(crate) fn from_env() -> Option<Self> {
        let endpoint = std::env::var("DEPLJ_NOTIFICATIONS_WEBHOOK_URL").ok()?;
        if endpoint.trim().is_empty() {
            return None;
        }
        let token = std::env::var("DEPLJ_NOTIFICATIONS_WEBHOOK_TOKEN").ok();
        Self::new(&endpoint, token)
            .map(|mut target| {
                target.approval_reminder_hours = reminders::interval_hours();
                target
            })
            .or_else(|| {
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
            approval_reminder_hours: reminders::DEFAULT_HOURS,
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
    if let Some(target) = &target
        && target.approval_reminder_hours == 0
    {
        sqlx::query("DELETE FROM notification_deliveries WHERE target=? AND status='pending'
            AND event IN ('deployment.docker.approval_reminder','deployment.kubernetes.approval_reminder')")
            .bind(&target.fingerprint).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    if let Some(target) = target {
        let client = reqwest::Client::builder()
            .user_agent(format!("DEEPLOi/{}", crate::VERSION))
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()?;
        tokio::spawn(async move {
            let mut next_scan = tokio::time::Instant::now();
            loop {
                if tokio::time::Instant::now() >= next_scan {
                    next_scan = tokio::time::Instant::now() + Duration::from_secs(60);
                    if let Err(error) = reminders::enqueue_due(
                        &state.db,
                        &target.fingerprint,
                        target.approval_reminder_hours,
                        Utc::now().timestamp(),
                    )
                    .await
                    {
                        tracing::warn!(%error, "approval reminder scan failed");
                    }
                }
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
    let reminder_hours = state
        .config
        .notification_target
        .as_ref()
        .map(|target| target.approval_reminder_hours);
    Ok(
        json!({"configured":state.config.notification_target.is_some(),"items":items,"approval_reminder_hours":reminder_hours}),
    )
}

pub(crate) async fn test_delivery(db: &SqlitePool) -> Result<bool> {
    let inserted = sqlx::query(
        "INSERT INTO notification_deliveries(target,event,subject,path)
         SELECT fingerprint,'notification.test','DEEPLOi','/settings' FROM notification_target
         WHERE NOT EXISTS (SELECT 1 FROM notification_deliveries WHERE event='notification.test' AND created_at>=unixepoch()-10)",
    )
    .execute(db)
    .await?;
    Ok(inserted.rows_affected() != 0)
}

async fn claim(db: &SqlitePool, target: &str, now: i64) -> Result<Option<Delivery>> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query(
        "DELETE FROM notification_deliveries AS d
         WHERE d.target=? AND d.status='pending' AND d.approval_ref IS NOT NULL AND d.next_at<=?
           AND NOT EXISTS (
               SELECT 1 FROM pending_approval_notifications n
               WHERE n.event=replace(replace(d.event,'.approval_reminder','.approval_pending'),'.approval_escalated','.approval_pending') AND n.approval_ref=d.approval_ref AND n.approval_revision=d.approval_revision
           )",
    )
    .bind(target)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE notification_deliveries SET status='failed',finished_at=?,last_error='Notification delivery window expired'
         WHERE status='pending' AND target=? AND next_at<=? AND (attempts>=? OR created_at<?)",
    )
    .bind(now).bind(target).bind(now).bind(MAX_ATTEMPTS).bind(now - EXPIRE_SECONDS).execute(&mut *tx).await?;
    sqlx::query(
        "DELETE FROM notification_deliveries WHERE id IN (
            SELECT id FROM notification_deliveries WHERE status!='pending' ORDER BY sequence DESC LIMIT -1 OFFSET 200
         )",
    )
    .execute(&mut *tx).await?;
    let delivery = sqlx::query_as::<_, Delivery>(
        "UPDATE notification_deliveries SET attempts=attempts+1,next_at=?
         WHERE id=(SELECT id FROM notification_deliveries WHERE target=? AND status='pending' AND next_at<=? AND attempts<? ORDER BY sequence LIMIT 1)
         RETURNING id,event,subject,scope,path,created_at,status,attempts,last_error",
    )
    .bind(now + CLAIM_SECONDS).bind(target).bind(now).bind(MAX_ATTEMPTS).fetch_optional(&mut *tx).await?;
    tx.commit().await?;
    Ok(delivery)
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

    #[tokio::test]
    async fn pending_approval_alerts_use_current_rules_and_skip_resolved_work() {
        let db = database().await;
        sqlx::raw_sql(
            "INSERT INTO users(id,username,password_hash,role,created_at,updated_at)
               VALUES ('owner','owner','','owner','',''),('admin','admin','','member','','');
             INSERT INTO project_groups(id,name,created_at,updated_at) VALUES ('group','Studio','now','now');
             INSERT INTO project_memberships VALUES ('group','admin','admin');
             INSERT INTO projects(id,slug,name,group_id,created_at,updated_at) VALUES ('source','studio','Studio','group','now','now');
             INSERT INTO clusters(id,name,provider,created_at,updated_at) VALUES ('cluster','Cluster','kubernetes','now','now');
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at,runtime_engine,cluster_id,kubernetes_namespace,required_reviewers)
               VALUES ('docker','source','Production','prod','main','now','now','docker',NULL,NULL,1),
                      ('kube','source','Kubernetes','kube','main','now','now','kubernetes','cluster','prod',1);
             INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at)
               VALUES ('offline','source','docker','a','main','owner','manual','queued',1,'{}','now','now'),
                      ('candidate','source','docker','b','main','owner','manual','queued',1,'{}','now','now');
             UPDATE releases SET status='ready' WHERE id='offline';
             INSERT INTO kubernetes_deployment_requests(id,environment_id,cluster_id,application,namespace,manifest_hash,source_manifest,review_summary_json,requested_by,policy_revision,created_at)
               VALUES ('old-request','kube','cluster','studio','prod','old-hash','private manifest','{}','owner',0,'now');
             UPDATE kubernetes_deployment_requests SET superseded_at='now' WHERE id='old-request';",
        )
        .execute(&db)
        .await
        .unwrap();
        let now = Utc::now().timestamp();
        assert!(claim(&db, "receiver", now).await.unwrap().is_none());

        sqlx::raw_sql(
            "UPDATE releases SET status='active' WHERE id='offline';
             INSERT INTO notification_target VALUES (1,'receiver');
             UPDATE releases SET status='ready' WHERE id='candidate';
             UPDATE releases SET status='ready' WHERE id='candidate';
             UPDATE environments SET required_reviewers=2,approval_revision=1 WHERE id='docker';
             INSERT INTO kubernetes_deployment_requests(id,environment_id,cluster_id,application,namespace,manifest_hash,source_manifest,review_summary_json,requested_by,policy_revision,created_at)
               VALUES ('superseded','kube','cluster','studio','prod','stale-hash','private manifest','{}','owner',0,'now');
             UPDATE kubernetes_deployment_requests SET superseded_at='now' WHERE id='superseded';
             INSERT INTO kubernetes_deployment_requests(id,environment_id,cluster_id,application,namespace,manifest_hash,source_manifest,review_summary_json,requested_by,policy_revision,created_at)
               VALUES ('current','kube','cluster','studio','prod','hash','private manifest','{}','owner',0,'now');",
        )
        .execute(&db)
        .await
        .unwrap();
        let recorded: Vec<(String, String, i64)> = sqlx::query_as(
            "SELECT event,approval_ref,approval_revision FROM notification_deliveries ORDER BY sequence",
        )
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(
            recorded,
            [
                (
                    "deployment.docker.approval_pending".into(),
                    "candidate".into(),
                    0
                ),
                (
                    "deployment.docker.approval_pending".into(),
                    "candidate".into(),
                    1
                ),
                (
                    "deployment.kubernetes.approval_pending".into(),
                    "superseded".into(),
                    0
                ),
                (
                    "deployment.kubernetes.approval_pending".into(),
                    "current".into(),
                    0
                ),
            ]
        );

        let docker = claim(&db, "receiver", now).await.unwrap().unwrap();
        assert_eq!(docker.event, "deployment.docker.approval_pending");
        assert_eq!(docker.path, "/projects/groups/group#project-releases");
        assert_eq!(docker.scope.as_deref(), Some("Production"));
        record_result(&db, &docker, true, Some("Retry".into()), now)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO release_approvals VALUES ('candidate','admin',1,'now'),('candidate','owner',1,'now');",
        ).execute(&db).await.unwrap();
        let kube = claim(&db, "receiver", now + 30).await.unwrap().unwrap();
        assert_eq!(kube.event, "deployment.kubernetes.approval_pending");
        assert_eq!(kube.path, "/projects/groups/group#kubernetes-approvals");
        assert_eq!(kube.scope.as_deref(), Some("Kubernetes"));
        record_result(&db, &kube, true, Some("Retry".into()), now + 30)
            .await
            .unwrap();
        sqlx::query("INSERT INTO kubernetes_deployment_votes VALUES ('current','admin','now')")
            .execute(&db)
            .await
            .unwrap();
        assert!(claim(&db, "receiver", now + 60).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn an_approval_blocked_kubernetes_job_does_not_send_a_success_alert() {
        let db = database().await;
        sqlx::raw_sql(
            "INSERT INTO notification_target VALUES (1,'receiver');
             INSERT INTO clusters(id,name,provider,created_at,updated_at) VALUES ('cluster','Cluster','kubernetes','now','now');
             INSERT INTO jobs(id,job_type,payload_json,idempotency_key,created_at,updated_at)
               VALUES ('apply','cluster.application.apply','{}','apply-key','now','now');
             INSERT INTO kubernetes_applications(id,cluster_id,application,namespace,manifest_yaml,manifest_hash,job_id,status,created_at,updated_at)
               VALUES ('application','cluster','Studio','prod','','hash','apply','approval_blocked','now','now');
             UPDATE jobs SET status='succeeded' WHERE id='apply';",
        ).execute(&db).await.unwrap();
        let delivery = claim(&db, "receiver", Utc::now().timestamp())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(delivery.event, "deployment.kubernetes.approval_blocked");
    }

    #[tokio::test]
    async fn approval_reminders_age_repeat_and_stop_when_work_is_resolved() {
        let db = database().await;
        sqlx::raw_sql(
            "INSERT INTO users(id,username,password_hash,role,created_at,updated_at)
               VALUES ('owner','owner','','owner','',''),('admin','admin','','member','','');
             INSERT INTO project_groups(id,name,created_at,updated_at) VALUES ('group','Studio','now','now');
             INSERT INTO project_memberships VALUES ('group','admin','admin');
             INSERT INTO projects(id,slug,name,group_id,created_at,updated_at) VALUES ('source','studio','Studio','group','now','now');
             INSERT INTO clusters(id,name,provider,created_at,updated_at) VALUES ('cluster','Cluster','kubernetes','now','now');
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at,runtime_engine,cluster_id,kubernetes_namespace,required_reviewers)
               VALUES ('docker','source','Production','prod','main','now','now','docker',NULL,NULL,1),
                      ('kube','source','Kubernetes','kube','main','now','now','kubernetes','cluster','prod',1);
             INSERT INTO kubernetes_deployment_requests(id,environment_id,cluster_id,application,namespace,manifest_hash,review_summary_json,requested_by,policy_revision,created_at)
               VALUES ('review','kube','cluster','studio','prod','hash','{}','owner',0,'now');
             INSERT INTO notification_target VALUES (1,'receiver');
             INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at)
               VALUES ('release','source','docker','a','main','owner','manual','queued',1,'{}','now','now');
             UPDATE releases SET status='ready' WHERE id='release';",
        )
        .execute(&db)
        .await
        .unwrap();

        let now = Utc::now().timestamp();
        sqlx::query(
            "UPDATE notification_deliveries SET created_at=?,finished_at=?,status='delivered'",
        )
        .bind(now - 3600)
        .bind(now - 1800)
        .execute(&db)
        .await
        .unwrap();
        reminders::enqueue_due(&db, "old-receiver", 1, now)
            .await
            .unwrap();
        let state_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM approval_reminder_state")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(state_rows, 0);
        reminders::enqueue_due(&db, "receiver", 1, now)
            .await
            .unwrap();
        reminders::enqueue_due(&db, "receiver", 1, now + 1799)
            .await
            .unwrap();
        assert!(claim(&db, "receiver", now + 1799).await.unwrap().is_none());

        // Re-running the scheduler for the same deadline must not create another delivery.
        for _ in 0..2 {
            reminders::enqueue_due(&db, "receiver", 1, now + 1800)
                .await
                .unwrap();
        }
        let docker = claim(&db, "receiver", now + 1800).await.unwrap().unwrap();
        assert_eq!(docker.event, "deployment.docker.approval_reminder");
        assert_eq!(docker.path, "/projects/groups/group#project-releases");
        assert!(claim(&db, "receiver", now + 1800).await.unwrap().is_none());
        record_result(&db, &docker, false, None, now + 1810)
            .await
            .unwrap();

        // The preexisting Kubernetes request had no initial webhook alert. Its
        // reminder starts one hour after the first scan observed it.
        reminders::enqueue_due(&db, "receiver", 1, now + 3600)
            .await
            .unwrap();
        let kube = claim(&db, "receiver", now + 3600).await.unwrap().unwrap();
        assert_eq!(kube.event, "deployment.kubernetes.approval_reminder");
        assert_eq!(kube.path, "/projects/groups/group#kubernetes-approvals");
        record_result(&db, &kube, true, Some("Retry".into()), now + 3600)
            .await
            .unwrap();
        sqlx::query("INSERT INTO kubernetes_deployment_votes VALUES ('review','admin','now')")
            .execute(&db)
            .await
            .unwrap();
        assert!(claim(&db, "receiver", now + 3630).await.unwrap().is_none());

        // Repeat timing is persisted and uses the actual delivery time.
        reminders::enqueue_due(&db, "receiver", 1, now + 5409)
            .await
            .unwrap();
        assert!(claim(&db, "receiver", now + 5409).await.unwrap().is_none());
        reminders::enqueue_due(&db, "receiver", 1, now + 5410)
            .await
            .unwrap();
        let repeat = claim(&db, "receiver", now + 5410).await.unwrap().unwrap();
        assert_eq!(repeat.event, docker.event);
        assert_ne!(repeat.id, docker.id);

        // A reminder already retrying never piles up another, even after downtime.
        for _ in 0..2 {
            reminders::enqueue_due(&db, "receiver", 1, now + 20000)
                .await
                .unwrap();
        }
        let retry = claim(&db, "receiver", now + 20000).await.unwrap().unwrap();
        assert_eq!(retry.id, repeat.id);
        assert_eq!(retry.attempts, 2);
        assert!(claim(&db, "receiver", now + 20000).await.unwrap().is_none());
        sqlx::query("INSERT INTO release_approvals VALUES ('release','admin',0,'now')")
            .execute(&db)
            .await
            .unwrap();
        reminders::enqueue_due(&db, "receiver", 1, now + 24000)
            .await
            .unwrap();
        assert!(claim(&db, "receiver", now + 24000).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn overdue_approvals_escalate_once_even_with_reminders_disabled() {
        let db = database().await;
        sqlx::raw_sql(
            "INSERT INTO users(id,username,password_hash,role,created_at,updated_at)
               VALUES ('owner','owner','','owner','',''),('admin','admin','','member','','');
             INSERT INTO project_groups(id,name,created_at,updated_at) VALUES ('group','Studio','now','now');
             INSERT INTO project_memberships VALUES ('group','admin','admin');
             INSERT INTO projects(id,slug,name,group_id,created_at,updated_at) VALUES ('source','studio','Studio','group','now','now');
             INSERT INTO clusters(id,name,provider,created_at,updated_at) VALUES ('cluster','Cluster','kubernetes','now','now');
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at,runtime_engine,cluster_id,kubernetes_namespace,required_reviewers,approval_escalation_hours,approval_expiry_hours)
               VALUES ('docker','source','Production','prod','main','now','now','docker',NULL,NULL,1,1,2),
                      ('kube','source','Kubernetes','kube','main','now','now','kubernetes','cluster','prod',1,1,2);
             INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at)
               VALUES ('release','source','docker','a','main','owner','manual','ready',1,'{}',datetime('now'),datetime('now'));
             INSERT INTO kubernetes_deployment_requests(id,environment_id,cluster_id,application,namespace,manifest_hash,review_summary_json,requested_by,policy_revision,created_at)
               VALUES ('review','kube','cluster','studio','prod','hash','{}','owner',0,datetime('now'));
             INSERT INTO notification_target VALUES (1,'receiver');",
        )
        .execute(&db)
        .await
        .unwrap();
        let now = Utc::now().timestamp();
        reminders::enqueue_due(&db, "receiver", 0, now)
            .await
            .unwrap();
        assert!(claim(&db, "receiver", now).await.unwrap().is_none());
        for _ in 0..2 {
            reminders::enqueue_due(&db, "receiver", 0, now + 3601)
                .await
                .unwrap();
        }
        let events: Vec<String> =
            sqlx::query_scalar("SELECT event FROM notification_deliveries ORDER BY sequence")
                .fetch_all(&db)
                .await
                .unwrap();
        assert_eq!(
            events,
            [
                "deployment.docker.approval_escalated",
                "deployment.kubernetes.approval_escalated"
            ]
        );
        let docker = claim(&db, "receiver", now + 3601).await.unwrap().unwrap();
        assert_eq!(docker.event, "deployment.docker.approval_escalated");
        record_result(&db, &docker, false, None, now + 3601)
            .await
            .unwrap();
        sqlx::query("UPDATE kubernetes_deployment_requests SET created_at=datetime('now','-3 hours') WHERE id='review'")
            .execute(&db).await.unwrap();
        assert!(claim(&db, "receiver", now + 3601).await.unwrap().is_none());
        reminders::enqueue_due(&db, "receiver", 0, now + 7199)
            .await
            .unwrap();
        assert!(claim(&db, "receiver", now + 7199).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn rejection_alerts_are_durable_and_not_duplicated_when_jobs_are_held() {
        let db = database().await;
        sqlx::raw_sql(
            "INSERT INTO users(id,username,password_hash,role,created_at,updated_at)
               VALUES ('owner','owner','','owner','','');
             INSERT INTO project_groups(id,name,created_at,updated_at) VALUES ('group','Studio','now','now');
             INSERT INTO projects(id,slug,name,group_id,created_at,updated_at) VALUES ('source','studio','Studio','group','now','now');
             INSERT INTO clusters(id,name,provider,created_at,updated_at) VALUES ('cluster','Cluster','kubernetes','now','now');
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at,runtime_engine,cluster_id,kubernetes_namespace,required_reviewers)
               VALUES ('docker','source','Production','prod','main','now','now','docker',NULL,NULL,1),
                      ('kube','source','Kubernetes','kube','main','now','now','kubernetes','cluster','prod',1);
             INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at)
               VALUES ('offline','source','docker','a','main','owner','manual','ready',1,'{}','now','now'),
                      ('candidate','source','docker','b','main','owner','manual','queued',1,'{}','now','now');
             INSERT INTO deployment_rejections(docker_release_id) VALUES ('offline');
             INSERT INTO notification_target VALUES (1,'receiver');
             UPDATE releases SET status='ready' WHERE id='candidate';
             INSERT INTO deployment_rejections(docker_release_id) VALUES ('candidate');
             INSERT INTO deployment_rejections(docker_release_id) VALUES ('candidate') ON CONFLICT DO NOTHING;
             DELETE FROM deployment_rejections WHERE docker_release_id='candidate';
             INSERT INTO deployment_rejections(docker_release_id) VALUES ('candidate');
             INSERT INTO jobs(id,job_type,payload_json,idempotency_key,created_at,updated_at)
               VALUES ('apply','cluster.application.apply','{}','apply-key','now','now');
             INSERT INTO kubernetes_deployment_requests(id,environment_id,cluster_id,application,namespace,manifest_hash,review_summary_json,requested_by,policy_revision,job_id,created_at)
               VALUES ('review','kube','cluster','studio','prod','hash','{}','owner',0,'apply','now');
             INSERT INTO deployment_rejections(kubernetes_request_id) VALUES ('review');
             INSERT INTO kubernetes_applications(id,cluster_id,application,namespace,manifest_yaml,manifest_hash,job_id,status,created_at,updated_at)
               VALUES ('app','cluster','studio','prod','','hash','apply','approval_blocked','now','now');
             UPDATE jobs SET status='succeeded' WHERE id='apply';
             UPDATE kubernetes_deployment_requests SET superseded_at='now' WHERE id='review';",
        )
        .execute(&db)
        .await
        .unwrap();

        // The rejected release's earlier pending alert has become stale. Rejection
        // alerts still deliver even if a later decision or resubmission occurs.
        let now = Utc::now().timestamp();
        for (event, environment) in [
            ("deployment.docker.rejected", "Production"),
            ("deployment.docker.rejected", "Production"),
            ("deployment.kubernetes.rejected", "Kubernetes"),
        ] {
            let item = claim(&db, "receiver", now).await.unwrap().unwrap();
            assert_eq!(item.event, event);
            assert_eq!(item.scope.as_deref(), Some(environment));
            assert_eq!(item.path, "/projects/groups/group#approval-history-panel");
            record_result(&db, &item, false, None, now).await.unwrap();
        }
        assert!(claim(&db, "receiver", now).await.unwrap().is_none());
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
            approval_reminder_hours: reminders::DEFAULT_HOURS,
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
