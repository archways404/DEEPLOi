use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sqlx::{FromRow, SqliteConnection};

use crate::{AppState, api::github_app, kubernetes_source::BranchSource};

fn enabled() -> bool {
    std::env::var("DEPLJ_GITHUB_PREVIEW_CHECKS")
        .is_ok_and(|value| value.eq_ignore_ascii_case("true"))
}

pub(crate) async fn track(
    db: &mut SqliteConnection,
    project: &str,
    sha: &str,
    source: &BranchSource,
) -> Result<()> {
    let Some(integration) = source.integration_id.as_deref().filter(|_| enabled()) else {
        return Ok(());
    };
    sqlx::query("INSERT INTO github_preview_checks(project_id,sha,environment_id,integration_id,clone_url)
        SELECT ?,?,?,?,? WHERE EXISTS(SELECT 1 FROM integration_secrets WHERE integration_id=? AND purpose='github_app_private_key')
        ON CONFLICT(project_id,sha) DO UPDATE SET environment_id=excluded.environment_id,
        check_id=CASE WHEN github_preview_checks.integration_id=excluded.integration_id THEN github_preview_checks.check_id END,
        integration_id=excluded.integration_id,clone_url=excluded.clone_url,published_state=NULL,retry_at=0")
        .bind(project).bind(sha).bind(&source.environment_id).bind(integration)
        .bind(&source.clone_url).bind(integration).execute(db).await?;
    Ok(())
}

pub(crate) fn spawn(state: AppState) {
    if !enabled() || state.config.demo_mode || state.config.public_demo {
        return;
    }
    tokio::spawn(async move {
        loop {
            if let Err(error) = sync(&state).await {
                tracing::warn!(%error, "GitHub preview checks could not sync");
            }
            tokio::time::sleep(Duration::from_secs(15)).await;
        }
    });
}

#[derive(FromRow)]
struct Check {
    project_id: String,
    sha: String,
    environment_id: String,
    integration_id: String,
    clone_url: String,
    check_id: Option<i64>,
    desired_state: String,
    preview_url: Option<String>,
}

async fn sync(state: &AppState) -> Result<()> {
    // Match the exact reviewed SHA. A previously ready deployment cannot complete a newer check.
    let checks = sqlx::query_as::<_, Check>("WITH desired AS (
        SELECT c.*, json_extract(a.observed_state_json,'$.preview_url') preview_url, CASE
            WHEN b.environment_id IS NULL OR b.preview_sha<>c.sha OR b.expires_at<=unixepoch()
                OR b.cleanup_job_id IS NOT NULL THEN 'expired'
            WHEN a.status='ready' AND apply.status='succeeded' THEN 'ready'
            WHEN a.status='approval_blocked' THEN 'review'
            WHEN apply.status IN ('failed','canceled') THEN 'deploy_failed'
            WHEN apply.status IN ('queued','running','retrying') THEN 'deploying'
            WHEN review_job.status='succeeded' THEN 'review'
            WHEN review_job.status IN ('failed','canceled') THEN 'review_failed'
            ELSE 'preparing' END AS desired_state
        FROM github_preview_checks c
        LEFT JOIN branch_previews b ON b.environment_id=c.environment_id
        LEFT JOIN kubernetes_branch_reviews r ON r.id=(
            SELECT id FROM kubernetes_branch_reviews WHERE environment_id=c.environment_id AND requested_sha=c.sha
            ORDER BY created_at DESC,id DESC LIMIT 1)
        LEFT JOIN jobs review_job ON review_job.id=r.job_id
        LEFT JOIN kubernetes_applications a ON a.environment_id=b.environment_id AND a.branch_review_id=r.id AND r.resolved_sha=c.sha
        LEFT JOIN jobs apply ON apply.id=a.job_id
    ) SELECT * FROM desired WHERE desired_state IS NOT published_state AND retry_at<=unixepoch()
        ORDER BY retry_at,project_id,sha LIMIT 10")
        .fetch_all(&state.db).await?;
    for check in checks {
        let reservation = sqlx::query(
            "UPDATE github_preview_checks SET retry_at=unixepoch()+300
            WHERE project_id=? AND sha=? AND retry_at<=unixepoch()",
        )
        .bind(&check.project_id)
        .bind(&check.sha)
        .execute(&state.db)
        .await?;
        if reservation.rows_affected() == 0 {
            continue;
        }
        match publish(state, &check).await {
            Ok(id) => {
                sqlx::query("UPDATE github_preview_checks SET check_id=?,published_state=?,retry_at=0 WHERE project_id=? AND sha=?")
                    .bind(id).bind(&check.desired_state).bind(&check.project_id).bind(&check.sha)
                    .execute(&state.db).await?;
            }
            Err(error) => {
                tracing::warn!(%error, project=%check.project_id, "GitHub preview check delivery failed")
            }
        }
    }
    Ok(())
}

async fn publish(state: &AppState, check: &Check) -> Result<i64> {
    let connection = github_app::load(state, &check.integration_id)
        .await?
        .context("GitHub App connection is unavailable")?;
    ensure!(
        connection.matches_clone_url(&check.clone_url),
        "GitHub App repository changed"
    );
    let mut payload = check_payload(&check.desired_state);
    if check.desired_state == "ready"
        && let Some(url) = check
            .preview_url
            .as_deref()
            .filter(|url| url.starts_with("https://"))
    {
        payload["output"]["summary"] = json!(format!(
            "[Open the HTTPS preview]({url}). Open DEEPLOi to inspect or retry it."
        ));
    }

    let public = state.effective_public_url().await;
    if let Ok(mut url) = reqwest::Url::parse(&public) {
        url.set_path("/clusters");
        url.set_query(None);
        url.query_pairs_mut()
            .append_pair("plan", "true")
            .append_pair("preview", &check.environment_id);
        payload["details_url"] = json!(url.as_str());
    }
    let external = format!("deplj:{}:{}", check.project_id, check.sha);
    connection
        .publish_preview_check(state, &check.sha, &external, check.check_id, payload)
        .await
}

fn check_payload(state: &str) -> Value {
    let (title, conclusion) = match state {
        "ready" => ("Preview is ready", Some("success")),
        "expired" => ("Preview expired or was superseded", Some("neutral")),
        "review_failed" => ("Preview review preparation failed", Some("failure")),
        "deploy_failed" => ("Preview deployment failed", Some("failure")),
        "review" => ("Preview is waiting for review or deployment approval", None),
        "deploying" => ("Preview is deploying", None),
        _ => ("Preparing the preview review", None),
    };
    let mut payload = json!({
        "status": if conclusion.is_some() { "completed" } else { "in_progress" },
        "output": { "title": title, "summary": "Open DEEPLOi to inspect or retry this preview." },
    });
    if let Some(conclusion) = conclusion {
        payload["conclusion"] = json!(conclusion);
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_ready_preview_passes_its_github_check() {
        assert_eq!(check_payload("ready")["conclusion"], "success");
        assert_eq!(check_payload("deploy_failed")["conclusion"], "failure");
        assert_eq!(check_payload("expired")["conclusion"], "neutral");
        for phase in ["review", "preparing", "deploying"] {
            let payload = check_payload(phase);
            assert_eq!(payload["status"], "in_progress");
            assert!(payload.get("conclusion").is_none());
        }
    }
}
