use std::time::Duration;

use anyhow::{Result, bail};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Row, SqliteConnection, SqlitePool};
use uuid::Uuid;

use crate::{AppState, jobs, runtime};

const MAX_ACTIVE: i64 = 5;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SettingsInput {
    pub enabled: bool,
    pub template_id: Option<String>,
    pub branch_prefix: Option<String>,
    pub ttl_hours: Option<i64>,
}

pub(crate) fn valid_prefix(prefix: &str) -> bool {
    prefix.len() <= 80
        && prefix.strip_suffix('/').is_some_and(|path| {
            path.split('/').all(|segment| {
                !segment.is_empty()
                    && segment
                        .bytes()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
            })
        })
}

pub(crate) async fn save(
    db: &SqlitePool,
    project: &str,
    template: &str,
    prefix: &str,
    hours: i64,
) -> Result<bool> {
    let affected = sqlx::query(
        "INSERT INTO branch_preview_settings(project_id,template_id,branch_prefix,ttl_hours)
         SELECT p.id,e.id,?,? FROM projects p JOIN repositories r ON r.id=p.repository_id
         JOIN environments e ON e.project_id=p.id
         WHERE p.id=? AND e.id=? AND p.status!='pending_deletion'
           AND r.provider='github' AND (
                (e.runtime_engine='docker' AND json_extract(p.source_strategy_json,'$.kind') IN ('dockerfile','command'))
                OR (e.runtime_engine='kubernetes' AND e.cluster_id GLOB 'deplj-k3s-*'
                    AND EXISTS(SELECT 1 FROM clusters c WHERE c.id=e.cluster_id AND c.server_url=('https://'||c.id||':6443')))
           )
           AND NOT EXISTS(SELECT 1 FROM branch_previews WHERE environment_id=e.id)
         ON CONFLICT(project_id) DO UPDATE SET template_id=excluded.template_id,
           branch_prefix=excluded.branch_prefix,ttl_hours=excluded.ttl_hours",
    )
    .bind(prefix)
    .bind(hours)
    .bind(project)
    .bind(template)
    .execute(db)
    .await?;
    Ok(affected.rows_affected() != 0)
}

pub(crate) async fn overview(db: &SqlitePool, project: &str) -> Result<Value> {
    let settings = sqlx::query(
        "SELECT template_id,branch_prefix,ttl_hours FROM branch_preview_settings WHERE project_id=?",
    )
    .bind(project)
    .fetch_optional(db)
    .await?
    .map(|r| json!({"template_id":r.get::<String,_>(0),"branch_prefix":r.get::<String,_>(1),"ttl_hours":r.get::<i64,_>(2)}));
    let previews = sqlx::query(
        "SELECT b.environment_id,b.branch,b.expires_at,b.expires_at<=unixepoch() expiring,j.status cleanup_status,
                r.id release_id,r.status release_status,s.host_address,s.host_port,
                b.pull_request_number,b.preview_sha,a.status application_status,applied.resolved_sha application_sha,
                a.last_error application_error,
                CASE WHEN a.status='ready' AND apply_job.status='succeeded' AND applied.resolved_sha=b.preview_sha
                     AND b.expires_at>unixepoch() AND b.cleanup_job_id IS NULL
                     THEN json_extract(a.observed_state_json,'$.preview_url') END preview_url,
                CASE WHEN a.status='failed' AND apply_job.status='failed' AND apply_job.job_type='cluster.application.apply'
                     AND applied.requested_sha=b.preview_sha AND applied.resolved_sha=b.preview_sha
                     THEN a.job_id END failed_application_job_id,
                review_job.id review_job_id,review_job.status review_status,review_job.error_message review_error
         FROM branch_previews b LEFT JOIN jobs j ON j.id=b.cleanup_job_id
         LEFT JOIN releases r ON r.id=(SELECT l.id FROM releases l WHERE l.environment_id=b.environment_id ORDER BY l.created_at DESC,l.id DESC LIMIT 1)
         LEFT JOIN deployments d ON d.environment_id=b.environment_id AND d.active=1
         LEFT JOIN kubernetes_applications a ON a.environment_id=b.environment_id
         LEFT JOIN jobs apply_job ON apply_job.id=a.job_id
         LEFT JOIN kubernetes_branch_reviews applied ON applied.id=a.branch_review_id
         LEFT JOIN kubernetes_branch_reviews review ON review.id=(
             SELECT candidate.id FROM kubernetes_branch_reviews candidate
             WHERE candidate.environment_id=b.environment_id AND candidate.requested_sha=b.preview_sha
             ORDER BY candidate.created_at DESC,candidate.id DESC LIMIT 1
         )
         LEFT JOIN jobs review_job ON review_job.id=review.job_id
         LEFT JOIN deployment_services s ON s.deployment_id=d.id AND s.name='app'
         WHERE b.project_id=? ORDER BY b.branch",
    )
    .bind(project)
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|r| json!({
        "id":r.get::<String,_>("environment_id"),"branch":r.get::<String,_>("branch"),
        "expires_at":r.get::<i64,_>("expires_at"),"expiring":r.get::<bool,_>("expiring"),"cleanup_status":r.get::<Option<String>,_>("cleanup_status"),
        "release_id":r.get::<Option<String>,_>("release_id"),"release_status":r.get::<Option<String>,_>("release_status"),
        "pull_request_number":r.get::<Option<i64>,_>("pull_request_number"),"application_status":r.get::<Option<String>,_>("application_status"),
        "preview_sha":r.get::<Option<String>,_>("preview_sha"),
        "application_error":r.get::<Option<String>,_>("application_error"),
        "preview_url":r.get::<Option<String>,_>("preview_url"),
        "failed_application_job_id":r.get::<Option<String>,_>("failed_application_job_id"),
        "application_sha":r.get::<Option<String>,_>("application_sha"),
        "review_job_id":r.get::<Option<String>,_>("review_job_id"),
        "review_status":r.get::<Option<String>,_>("review_status"),
        "review_error":r.get::<Option<String>,_>("review_error"),
        "host_address":r.get::<Option<String>,_>("host_address"),"host_port":r.get::<Option<i64>,_>("host_port")
    }))
    .collect::<Vec<_>>();
    Ok(json!({"settings":settings,"items":previews,"limit":MAX_ACTIVE}))
}

pub(crate) struct Push<'a> {
    pub project: &'a str,
    pub branch: &'a str,
    pub reference: &'a str,
    pub commit: Option<&'a str>,
    pub delivery: &'a str,
    pub repository: Option<&'a str>,
    pub sender: &'a str,
}

pub(crate) async fn handle_push(state: &AppState, push: Push<'_>) -> Result<Option<bool>> {
    let decision = accept_push(&state.db, &push, Utc::now().timestamp()).await?;
    if let Some((_, Some(job))) = &decision {
        jobs::announce_queued(state, job);
    }
    Ok(decision.map(|(duplicate, _)| duplicate))
}

async fn accept_push(
    db: &SqlitePool,
    push: &Push<'_>,
    now: i64,
) -> Result<Option<(bool, Option<String>)>> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM webhook_deliveries WHERE provider='github' AND delivery_id=?)",
    )
    .bind(push.delivery)
    .fetch_one(&mut *tx)
    .await?
    {
        return Ok(Some((true, None)));
    }
    let Some((result, release, job)) = prepare_push(&mut tx, push, now).await? else {
        return Ok(None);
    };
    sqlx::query(
        "INSERT INTO webhook_deliveries(id,provider,delivery_id,event_type,repository_id,ref_name,sender,result,received_at,project_id,commit_sha,release_id)
         VALUES (?,'github',?,'push',?,?,?,?,?,?,?,?)",
    )
    .bind(Uuid::now_v7().to_string()).bind(push.delivery).bind(push.repository).bind(push.reference)
    .bind(push.sender).bind(result).bind(Utc::now().to_rfc3339()).bind(push.project)
    .bind(push.commit).bind(release).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Some((false, job)))
}

type PushOutcome = (&'static str, Option<String>, Option<String>);

async fn prepare_push(
    db: &mut SqliteConnection,
    push: &Push<'_>,
    now: i64,
) -> Result<Option<PushOutcome>> {
    if push.commit.is_none() {
        let changed = sqlx::query("UPDATE branch_previews SET expires_at=MIN(expires_at,?) WHERE project_id=? AND branch=?")
            .bind(now).bind(push.project).bind(push.branch).execute(db).await?.rows_affected();
        return Ok((changed != 0).then_some(("preview_expired", None, None)));
    }
    let settings = sqlx::query(
        "SELECT s.branch_prefix,s.ttl_hours,e.id template_id,e.docker_destination_id,d.status destination_status,
                p.source_strategy_version,p.source_strategy_json
         FROM branch_preview_settings s JOIN projects p ON p.id=s.project_id
         JOIN repositories r ON r.id=p.repository_id JOIN environments e ON e.id=s.template_id
         LEFT JOIN docker_destinations d ON d.id=e.docker_destination_id
         WHERE p.id=? AND p.status!='pending_deletion' AND r.provider='github' AND e.runtime_engine='docker'
           AND json_extract(p.source_strategy_json,'$.kind') IN ('dockerfile','command')
           AND r.default_branch NOT IN (?,?)
           AND NOT EXISTS(SELECT 1 FROM environments current WHERE current.project_id=p.id
               AND current.branch_pattern IN (?,?) AND NOT EXISTS (SELECT 1 FROM branch_previews b WHERE b.environment_id=current.id))",
    )
    .bind(push.project)
    .bind(push.branch).bind(push.reference)
    .bind(push.branch).bind(push.reference)
    .fetch_optional(&mut *db)
    .await?;
    let Some(settings) = settings else {
        return Ok(None);
    };
    let prefix: String = settings.get("branch_prefix");
    if push.branch.len() > 256
        || push
            .branch
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
        || !push
            .branch
            .strip_prefix(&prefix)
            .is_some_and(|suffix| !suffix.is_empty())
    {
        return Ok(None);
    }
    let destination: Option<String> = settings.get("docker_destination_id");
    if destination.is_some()
        && settings
            .get::<Option<String>, _>("destination_status")
            .as_deref()
            != Some("connected")
    {
        return Ok(Some(("preview_destination_unavailable", None, None)));
    }
    let current = sqlx::query(
        "SELECT environment_id,expires_at,cleanup_job_id FROM branch_previews WHERE project_id=? AND branch=?",
    )
    .bind(push.project).bind(push.branch).fetch_optional(&mut *db).await?;
    let expiry = now + settings.get::<i64, _>("ttl_hours") * 3600;
    let stamp = Utc::now().to_rfc3339();
    let environment = if let Some(row) = current {
        if row.get::<i64, _>("expires_at") <= now
            || row.get::<Option<String>, _>("cleanup_job_id").is_some()
        {
            return Ok(Some(("preview_cleanup_pending", None, None)));
        }
        let id: String = row.get("environment_id");
        let matches: bool =
            sqlx::query_scalar("SELECT docker_destination_id IS ? FROM environments WHERE id=?")
                .bind(&destination)
                .bind(&id)
                .fetch_one(&mut *db)
                .await?;
        if !matches {
            return Ok(Some(("preview_placement_changed", None, None)));
        }
        id
    } else {
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM branch_previews WHERE project_id=?")
                .bind(push.project)
                .fetch_one(&mut *db)
                .await?;
        if count >= MAX_ACTIVE {
            return Ok(Some(("preview_limit_reached", None, None)));
        }
        let id = Uuid::now_v7().to_string();
        sqlx::query(
            "INSERT INTO environments(id,project_id,name,slug,branch_pattern,trigger_mode,auto_deploy,approval_required,
                 health_path,readiness_timeout_seconds,retention_count,resource_limits_json,docker_destination_id,created_at,updated_at)
             SELECT ?,project_id,?, ?,?,'manual',1,0,health_path,readiness_timeout_seconds,1,resource_limits_json,docker_destination_id,?,?
             FROM environments WHERE id=?",
        )
        .bind(&id).bind(format!("Preview: {}",push.branch)).bind(format!("preview-{id}")).bind(push.branch)
        .bind(&stamp).bind(&stamp).bind(settings.get::<String,_>("template_id")).execute(&mut *db).await?;
        sqlx::query("INSERT INTO branch_previews(environment_id,project_id,branch,expires_at) VALUES (?,?,?,?)")
            .bind(&id).bind(push.project).bind(push.branch).bind(expiry).execute(&mut *db).await?;
        id
    };
    let release = Uuid::now_v7().to_string();
    let inserted = sqlx::query(
        "INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,
         source_config_version,config_snapshot_json,secret_names_json,docker_destination_id,created_at,updated_at)
         VALUES (?,?,?,?,?,?,'webhook','queued',?,?,'[]',?,?,?)
         ON CONFLICT(environment_id,commit_sha,source_config_version) DO NOTHING",
    )
    .bind(&release).bind(push.project).bind(&environment).bind(push.commit).bind(push.reference).bind(push.sender)
    .bind(settings.get::<i64,_>("source_strategy_version")).bind(settings.get::<String,_>("source_strategy_json"))
    .bind(destination).bind(&stamp).bind(&stamp).execute(&mut *db).await?.rows_affected();
    if inserted == 0 {
        return Ok(Some(("ignored_duplicate_release", None, None)));
    }
    sqlx::query("UPDATE branch_previews SET expires_at=? WHERE environment_id=?")
        .bind(expiry)
        .bind(&environment)
        .execute(&mut *db)
        .await?;
    sqlx::query("UPDATE releases SET status='superseded',updated_at=? WHERE environment_id=? AND status='queued' AND id!=?")
        .bind(&stamp).bind(&environment).bind(&release).execute(&mut *db).await?;
    sqlx::query(
        "UPDATE jobs SET cancellation_requested=1 WHERE job_type='release.pipeline' AND status IN ('queued','retrying')
         AND json_extract(payload_json,'$.release_id') IN (SELECT id FROM releases WHERE environment_id=? AND status='superseded')",
    )
    .bind(&environment).execute(&mut *db).await?;
    sqlx::query("INSERT INTO release_events(release_id,to_status,message,created_at) VALUES (?,'queued','Branch preview queued by GitHub push',?)")
        .bind(&release).bind(&stamp).execute(&mut *db).await?;
    let job = jobs::enqueue_on(
        db,
        "release.pipeline",
        json!({"release_id":release}),
        &format!("release.pipeline:{release}"),
    )
    .await?;
    Ok(Some(("queued_preview", Some(release), Some(job))))
}

pub(crate) async fn expire(db: &SqlitePool, project: &str, environment: &str) -> Result<bool> {
    let changed = sqlx::query(
        "UPDATE branch_previews SET expires_at=MIN(expires_at,unixepoch()),
         cleanup_job_id=CASE WHEN (SELECT status FROM jobs WHERE id=cleanup_job_id) IN ('failed','canceled') THEN NULL ELSE cleanup_job_id END
         WHERE project_id=? AND environment_id=?",
    )
    .bind(project).bind(environment).execute(db).await?;
    Ok(changed.rows_affected() != 0)
}

pub(crate) fn spawn(state: AppState) {
    if state.config.demo_mode {
        return;
    }
    tokio::spawn(async move {
        loop {
            if let Err(error) = schedule_cleanup(&state).await {
                tracing::warn!(%error, "preview cleanup scheduling failed");
            }
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    });
}

async fn schedule_cleanup(state: &AppState) -> Result<()> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let due: Vec<String> = sqlx::query_scalar(
        "SELECT environment_id FROM branch_previews WHERE expires_at<=unixepoch() AND cleanup_job_id IS NULL ORDER BY expires_at LIMIT 20",
    ).fetch_all(&mut *tx).await?;
    let mut jobs = Vec::new();
    for environment in due {
        cancel_releases(&mut tx, &environment).await?;
        let key = format!("preview.cleanup:{environment}:{}", Uuid::now_v7());
        let job = jobs::enqueue_on(
            &mut tx,
            "preview.cleanup",
            json!({"environment_id":environment}),
            &key,
        )
        .await?;
        sqlx::query("UPDATE branch_previews SET cleanup_job_id=? WHERE environment_id=?")
            .bind(&job)
            .bind(&environment)
            .execute(&mut *tx)
            .await?;
        jobs.push(job);
    }
    tx.commit().await?;
    for job in jobs {
        jobs::announce_queued(state, &job);
    }
    Ok(())
}

async fn cancel_releases(db: &mut SqliteConnection, environment: &str) -> Result<()> {
    sqlx::query(
        "UPDATE jobs SET cancellation_requested=1,
            finished_at=CASE WHEN status='running' THEN finished_at ELSE datetime('now') END,
            status=CASE WHEN status='running' THEN status ELSE 'canceled' END
         WHERE status IN ('queued','retrying','running') AND job_type IN ('release.pipeline','release.promote','release.rollback')
           AND json_extract(payload_json,'$.release_id') IN (SELECT id FROM releases WHERE environment_id=?)",
    ).bind(environment).execute(&mut *db).await?;
    sqlx::query(
        "UPDATE jobs SET cancellation_requested=1,
            finished_at=CASE WHEN status='running' THEN finished_at ELSE datetime('now') END,
            status=CASE WHEN status='running' THEN status ELSE 'canceled' END
         WHERE status IN ('queued','retrying','running') AND
           (job_type='cluster.application.apply' AND json_extract(payload_json,'$.application_id') IN
             (SELECT id FROM kubernetes_applications WHERE environment_id=?))
         AND EXISTS(SELECT 1 FROM branch_previews WHERE environment_id=? AND pull_request_number IS NOT NULL)",
    ).bind(environment).bind(environment).execute(db).await?;
    Ok(())
}

pub(crate) async fn run_cleanup(state: &AppState, job: &str, environment: &str) -> Result<()> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let owned: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM branch_previews WHERE environment_id=? AND cleanup_job_id=?)",
    )
    .bind(environment)
    .bind(job)
    .fetch_one(&mut *tx)
    .await?;
    if !owned {
        return Ok(());
    }
    cancel_releases(&mut tx, environment).await?;
    let running: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM jobs WHERE status='running' AND job_type IN ('release.pipeline','release.promote','release.rollback')
         AND json_extract(payload_json,'$.release_id') IN (SELECT id FROM releases WHERE environment_id=?))",
    ).bind(environment).fetch_one(&mut *tx).await?;
    let placement = sqlx::query_as::<_, (String, String)>(
        "SELECT e.cluster_id,e.kubernetes_namespace FROM environments e JOIN branch_previews b ON b.environment_id=e.id
         WHERE e.id=? AND b.pull_request_number IS NOT NULL",
    ).bind(environment).fetch_optional(&mut *tx).await?;
    let applying = if placement.is_some() {
        sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM jobs WHERE status='running' AND job_type='cluster.application.apply'
            AND json_extract(payload_json,'$.application_id') IN (SELECT id FROM kubernetes_applications WHERE environment_id=?))")
            .bind(environment).fetch_one(&mut *tx).await?
    } else {
        false
    };
    tx.commit().await?;
    if running || applying {
        bail!("waiting for the preview deployment to stop");
    }
    if let Some((cluster, namespace)) = placement {
        crate::kubernetes_previews::remove_namespace(state, &cluster, &namespace, environment)
            .await?;
        sqlx::query("DELETE FROM kubernetes_applications WHERE environment_id=?")
            .bind(environment)
            .execute(&state.db)
            .await?;
    }
    let releases: Vec<String> =
        sqlx::query_scalar("SELECT id FROM releases WHERE environment_id=?")
            .bind(environment)
            .fetch_all(&state.db)
            .await?;
    for release in releases {
        runtime::remove_preview_release(state, job, &release).await?;
    }
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("DELETE FROM port_leases WHERE deployment_id IN (SELECT id FROM deployments WHERE environment_id=?)")
        .bind(environment).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM deployments WHERE environment_id=?")
        .bind(environment)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM environments WHERE id=?")
        .bind(environment)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM secrets WHERE scope_type='environment_variable' AND scope_id=?")
        .bind(environment)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn database() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&db).await.unwrap();
        sqlx::raw_sql(
            r#"INSERT INTO repositories(id,provider,owner,name,clone_url,default_branch,created_at,updated_at)
               VALUES ('repo','github','owner','app','https://github.com/owner/app.git','main','now','now');
               INSERT INTO projects(id,slug,name,repository_id,source_strategy_json,source_strategy_version,status,created_at,updated_at)
               VALUES ('source','studio','Studio','repo','{"kind":"dockerfile","context":".","dockerfile":"Dockerfile","runtime_port":8080}',1,'active','now','now');
               INSERT INTO environments(id,project_id,name,slug,branch_pattern,health_path,created_at,updated_at)
               VALUES ('primary','source','Production','prod','main','/ready','now','now'),
                      ('fixed','source','Fixed','fixed','preview/fixed','/ready','now','now');"#,
        )
        .execute(&db).await.unwrap();
        db
    }

    async fn push(
        db: &SqlitePool,
        delivery: &str,
        branch: &str,
        sha: Option<&str>,
        now: i64,
    ) -> Option<(bool, Option<String>)> {
        accept_push(
            db,
            &Push {
                project: "source",
                branch,
                reference: &format!("refs/heads/{branch}"),
                commit: sha,
                delivery,
                repository: None,
                sender: "fixture",
            },
            now,
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn matching_pushes_are_isolated_and_expire_on_branch_deletion() {
        let db = database().await;
        assert!(
            push(&db, "disabled", "preview/app", Some("a"), 100)
                .await
                .is_none()
        );
        assert!(
            save(&db, "source", "primary", "preview/", 24)
                .await
                .unwrap()
        );
        assert!(
            push(&db, "fixed", "preview/fixed", Some("a"), 100)
                .await
                .is_none()
        );
        assert!(push(&db, "main", "main", Some("a"), 100).await.is_none());
        assert!(
            push(&db, "unrelated", "feature/app", Some("a"), 100)
                .await
                .is_none()
        );
        assert!(
            push(&db, "fresh", "preview/app", Some("a"), 100)
                .await
                .unwrap()
                .1
                .is_some()
        );

        let (environment, expiry): (String, i64) = sqlx::query_as(
            "SELECT environment_id,expires_at FROM branch_previews WHERE branch='preview/app'",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(expiry, 100 + 24 * 3600);
        let placement: (String, bool, bool) = sqlx::query_as(
            "SELECT health_path,auto_deploy,approval_required FROM environments WHERE id=?",
        )
        .bind(&environment)
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(placement, ("/ready".into(), true, false));
        let snapshot: String =
            sqlx::query_scalar("SELECT secret_names_json FROM releases WHERE environment_id=?")
                .bind(&environment)
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(snapshot, "[]");
        assert_eq!(
            push(&db, "fresh", "preview/app", Some("a"), 120).await,
            Some((true, None))
        );
        assert_eq!(
            push(&db, "same", "preview/app", Some("a"), 130).await,
            Some((false, None))
        );
        let duplicate_expiry: i64 = sqlx::query_scalar("SELECT expires_at FROM branch_previews")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(duplicate_expiry, expiry);
        assert!(
            push(&db, "new", "preview/app", Some("b"), 160)
                .await
                .unwrap()
                .1
                .is_some()
        );
        let next_expiry: i64 = sqlx::query_scalar("SELECT expires_at FROM branch_previews")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(next_expiry, 160 + 24 * 3600);

        let route = sqlx::query(
            "INSERT INTO routes(id,environment_id,domain,created_at,updated_at) VALUES ('route',?,'example.test','now','now')",
        ).bind(&environment).execute(&db).await;
        assert!(route.is_err());
        assert_eq!(
            push(&db, "delete", "preview/app", None, 200).await,
            Some((false, None))
        );
        assert_eq!(
            push(&db, "reopen", "preview/app", Some("c"), 201).await,
            Some((false, None))
        );
        let expires_at: i64 = sqlx::query_scalar("SELECT expires_at FROM branch_previews")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(expires_at, 200);
        let existing: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM environments WHERE id IN ('primary','fixed')")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(existing, 2);
    }

    #[tokio::test]
    async fn capacity_limit_applies_to_new_branches_only() {
        let db = database().await;
        assert!(save(&db, "source", "primary", "preview/", 2).await.unwrap());
        for i in 0..MAX_ACTIVE {
            assert!(
                push(&db, &i.to_string(), &format!("preview/{i}"), Some("a"), 100)
                    .await
                    .unwrap()
                    .1
                    .is_some()
            );
        }
        assert_eq!(
            push(&db, "overflow", "preview/extra", Some("a"), 101).await,
            Some((false, None))
        );
        let outcome: String = sqlx::query_scalar(
            "SELECT result FROM webhook_deliveries WHERE delivery_id='overflow'",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(outcome, "preview_limit_reached");
        assert!(
            push(&db, "update", "preview/0", Some("b"), 102)
                .await
                .unwrap()
                .1
                .is_some()
        );
    }
}
