use anyhow::Result;
use chrono::Utc;
use serde_json::Value;
use sqlx::{Row, sqlite::SqliteRow};
use std::time::Duration;
use url::Url;

use crate::AppState;

pub(crate) const JOB_TYPE: &str = "deployment.http_check";

pub(crate) fn validate_url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.len() > 2048 {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none())
    .then(|| url.to_string())
}

pub(crate) fn summary(row: &SqliteRow) -> Option<Value> {
    serde_json::from_str(row.try_get::<Option<&str>, _>("smoke_check").ok()??).ok()
}

async fn probe(url: &str) -> Result<(bool, Option<u16>, &'static str)> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()?;
    Ok(match client.get(url).send().await {
        Ok(response) if response.status().is_success() => (
            true,
            Some(response.status().as_u16()),
            "Endpoint returned a successful HTTP status.",
        ),
        Ok(response) => (
            false,
            Some(response.status().as_u16()),
            "Endpoint did not return a 2xx HTTP status.",
        ),
        Err(error) if error.is_timeout() => (false, None, "The HTTP check timed out."),
        Err(_) => (
            false,
            None,
            "The endpoint could not be reached from DEEPLOi.",
        ),
    })
}

pub(crate) async fn run(state: &AppState, job_id: &str) -> Result<()> {
    if state.config.demo_mode {
        return Ok(());
    }
    let url: Option<String> = sqlx::query_scalar(
        "SELECT url FROM deployment_smoke_checks WHERE check_job_id=? AND status='pending'",
    )
    .bind(job_id)
    .fetch_optional(&state.db)
    .await?;
    let Some(url) = url else { return Ok(()) };
    let current = || {
        sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM deployment_smoke_checks c WHERE c.check_job_id=?
         AND ((c.release_id IS NOT NULL AND EXISTS(SELECT 1 FROM releases r WHERE r.id=c.release_id AND r.status='active'))
         OR (c.release_id IS NULL AND EXISTS(SELECT 1 FROM kubernetes_applications a
             WHERE a.job_id=c.rollout_job_id AND a.environment_id=c.environment_id AND a.status='ready'))))",
    ).bind(job_id).fetch_one(&state.db)
    };
    let superseded = (
        "skipped",
        None,
        "A newer deployment replaced this rollout before the check completed.",
    );
    let (result, status, detail) = if current().await? {
        let (passed, status, detail) = probe(&url).await?;
        if current().await? {
            (if passed { "passed" } else { "failed" }, status, detail)
        } else {
            superseded
        }
    } else {
        superseded
    };
    sqlx::query("UPDATE deployment_smoke_checks SET status=?,http_status=?,detail=?,checked_at=? WHERE check_job_id=? AND status='pending'")
        .bind(result)
        .bind(status.map(i64::from)).bind(detail).bind(Utc::now().to_rfc3339()).bind(job_id)
        .execute(&state.db).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, http::StatusCode, response::Redirect, routing::get};

    #[tokio::test]
    async fn probe_reports_status_and_does_not_follow_redirects() {
        let app = Router::new()
            .route("/health", get(|| async { StatusCode::NO_CONTENT }))
            .route(
                "/redirect",
                get(|| async { Redirect::temporary("/health") }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let (passed, status, _) = probe(&format!("{base}/health")).await.unwrap();
        assert!(passed && status == Some(204));
        let (passed, status, _) = probe(&format!("{base}/redirect")).await.unwrap();
        assert!(!passed && status == Some(307));
        server.abort();
    }

    #[tokio::test]
    async fn queues_once_only_after_the_assigned_workload_is_healthy() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!().run(&db).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO projects(id,name,slug,created_at,updated_at) VALUES ('source','Fixture','fixture','','');
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at)
               VALUES ('docker','source','Docker','docker','main','',''),('kube','source','Kubernetes','kube','main','','');
             INSERT INTO environment_smoke_checks VALUES ('docker','https://fixture.invalid/docker'),('kube','https://fixture.invalid/kube');
             INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at)
               VALUES ('release','source','docker','a','main','owner','manual','ready',1,'{}','','');
             INSERT INTO jobs(id,job_type,payload_json,idempotency_key,created_at,updated_at) VALUES
               ('blocked','release.promote','{\"release_id\":\"release\"}','blocked','',''),
               ('promotion','release.promote','{\"release_id\":\"release\"}','promotion','',''),
               ('apply','cluster.application.apply','{\"application_id\":\"app\"}','apply','','');
             UPDATE jobs SET status='succeeded' WHERE id='blocked';
             UPDATE releases SET status='active' WHERE id='release';
             UPDATE jobs SET status='succeeded' WHERE id='promotion';
             INSERT INTO clusters(id,name,provider,server_url,status,created_at,updated_at)
               VALUES ('cluster','Lab','kubernetes','https://fixture.invalid','connected','','');
             INSERT INTO kubernetes_applications(id,cluster_id,environment_id,application,namespace,manifest_hash,manifest_yaml,components_json,status,created_at,updated_at,job_id)
               VALUES ('app','cluster','kube','example','app','hash','','[]','ready','','','apply');
             UPDATE jobs SET status='succeeded' WHERE id='apply';
             UPDATE jobs SET status='running' WHERE id='promotion';
             UPDATE jobs SET status='succeeded' WHERE id='promotion';",
        ).execute(&db).await.unwrap();
        let jobs: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM jobs WHERE job_type='deployment.http_check' ORDER BY id",
        )
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(jobs, ["apply-http-check", "promotion-http-check"]);
    }
}
