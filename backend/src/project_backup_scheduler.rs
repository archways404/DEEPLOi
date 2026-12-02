use std::{path::Path, process::Stdio, time::Duration};

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, Row};
use tokio::process::Command;

use crate::{AppState, api::PROJECT_K3S_MUTATIONS, bundled_runtimes, project_k3s_backups as files};

const DAY: i64 = 86_400;
const WINDOW: i64 = 3_600;

#[derive(Deserialize)]
pub(crate) struct ScheduleInput {
    pub(crate) enabled: bool,
    pub(crate) hour_utc: u8,
    pub(crate) retain: u8,
}

#[derive(FromRow, Serialize)]
struct Schedule {
    enabled: bool,
    hour_utc: i64,
    retain: i64,
    next_at: i64,
    missed_at: Option<i64>,
}

#[derive(FromRow, Serialize)]
struct Run {
    id: String,
    project_id: String,
    destination: String,
    phase: String,
    created_at: i64,
    finished_at: Option<i64>,
    error: Option<String>,
}

struct Remote {
    bucket: String,
    fingerprint: String,
}

impl Remote {
    fn configured() -> Option<Self> {
        let bucket = std::env::var("DEPLJ_PROJECT_BACKUP_BUCKET").ok()?;
        if !(3..=63).contains(&bucket.len())
            || !bucket
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'.')
            || !bucket.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !bucket.ends_with(|c: char| c.is_ascii_alphanumeric())
        {
            return None;
        }
        let profile = ["ENDPOINT", "REGION", "PROVIDER"]
            .map(|name| std::env::var(format!("RCLONE_CONFIG_OFFSITE_{name}")).unwrap_or_default());
        let fingerprint = hex::encode(Sha256::digest(format!("{bucket}\n{}", profile.join("\n"))));
        Some(Self {
            bucket,
            fingerprint,
        })
    }

    fn key(&self, project: &str, id: &str, extension: &str) -> String {
        format!(
            "offsite:{}/deplj/{project}/scheduled/{id}.{extension}",
            self.bucket
        )
    }
}

pub(crate) fn remote_configured() -> bool {
    Remote::configured().is_some()
}

fn next_window(now: i64, hour_utc: i64) -> i64 {
    let candidate = now.div_euclid(DAY) * DAY + hour_utc * WINDOW;
    if candidate <= now {
        candidate + DAY
    } else {
        candidate
    }
}

pub(crate) async fn save_schedule(
    state: &AppState,
    project: &str,
    input: ScheduleInput,
) -> Result<()> {
    let hour = i64::from(input.hour_utc);
    let next = next_window(Utc::now().timestamp(), hour);
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("INSERT INTO project_backup_schedules(project_id,enabled,hour_utc,retain,next_at) VALUES(?,?,?,?,?)
        ON CONFLICT(project_id) DO UPDATE SET enabled=excluded.enabled,hour_utc=excluded.hour_utc,retain=excluded.retain,
        next_at=CASE WHEN project_backup_schedules.enabled=1 AND excluded.enabled=1 AND project_backup_schedules.hour_utc=excluded.hour_utc
                    THEN project_backup_schedules.next_at ELSE excluded.next_at END,
        missed_at=CASE WHEN excluded.enabled=1 THEN project_backup_schedules.missed_at ELSE NULL END")
        .bind(project).bind(input.enabled).bind(hour).bind(i64::from(input.retain)).bind(next)
        .execute(&mut *tx).await?;
    if !input.enabled {
        sqlx::query("UPDATE project_backup_runs SET phase='failed',finished_at=?,error=NULL WHERE project_id=? AND phase='queued'")
            .bind(Utc::now().timestamp()).bind(project).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub(crate) async fn schedule_view(state: &AppState, project: &str) -> Result<Value> {
    let settings = sqlx::query_as::<_, Schedule>("SELECT enabled,hour_utc,retain,next_at,missed_at FROM project_backup_schedules WHERE project_id=?")
        .bind(project).fetch_optional(&state.db).await?;
    let latest = sqlx::query_as::<_, Run>("SELECT * FROM project_backup_runs WHERE project_id=? AND phase!='pruned' ORDER BY created_at DESC,id DESC LIMIT 1")
        .bind(project).fetch_optional(&state.db).await?;
    let last_uploaded: Option<i64> = sqlx::query_scalar("SELECT MAX(finished_at) FROM project_backup_runs WHERE project_id=? AND phase='ready' AND destination=?")
        .bind(project).bind(Remote::configured().map(|remote| remote.fingerprint).unwrap_or_default())
        .fetch_one(&state.db).await?;
    Ok(
        json!({"settings":settings,"latest":latest,"last_uploaded":last_uploaded,"remote_configured":remote_configured()}),
    )
}

pub(crate) async fn queue_now(state: &AppState, project: &str) -> Result<bool> {
    let Some(remote) = Remote::configured() else {
        return Ok(false);
    };
    let cluster = format!("project-k3s-{project}");
    if !matches!(
        bundled_runtimes::service_status(&cluster).requested,
        Some("running" | "stopped")
    ) {
        return Ok(false);
    }
    Ok(sqlx::query("INSERT OR IGNORE INTO project_backup_runs(id,project_id,destination,phase,created_at)
        SELECT ?,project_id,?,'queued',? FROM project_backup_schedules WHERE project_id=? AND enabled=1")
        .bind(uuid::Uuid::now_v7().to_string()).bind(remote.fingerprint)
        .bind(Utc::now().timestamp()).bind(project).execute(&state.db).await?.rows_affected() != 0)
}

pub(crate) fn spawn(state: AppState) {
    if !state.config.bundled_runtimes || state.config.demo_mode || state.config.public_demo {
        return;
    }
    let dispatcher = state.clone();
    tokio::spawn(async move {
        loop {
            if let Err(error) = dispatch(&dispatcher).await {
                tracing::warn!(%error, "project backup dispatcher failed");
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
    tokio::spawn(async move {
        loop {
            if let Err(error) = transfer(&state).await {
                tracing::warn!(%error, "project backup upload worker failed");
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
}

async fn dispatch(state: &AppState) -> Result<()> {
    let now = Utc::now().timestamp();
    let remote = Remote::configured();
    let image_ready = files::image().await.is_some();
    let due = sqlx::query("SELECT project_id,next_at,hour_utc FROM project_backup_schedules WHERE enabled=1 AND next_at<=?")
        .bind(now).fetch_all(&state.db).await?;
    for row in due {
        let project: String = row.get("project_id");
        let slot: i64 = row.get("next_at");
        let hour: i64 = row.get("hour_utc");
        let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
        let mut queued = false;
        if slot + WINDOW > now
            && image_ready
            && let Some(remote) = &remote
        {
            queued = sqlx::query("INSERT OR IGNORE INTO project_backup_runs(id,project_id,destination,phase,created_at)
                SELECT ?,project_id,?,'queued',? FROM project_backup_schedules WHERE project_id=? AND enabled=1 AND next_at=?")
                .bind(uuid::Uuid::now_v7().to_string()).bind(&remote.fingerprint)
                .bind(slot).bind(&project).bind(slot).execute(&mut *tx).await?.rows_affected() != 0;
        }
        if queued || slot + WINDOW <= now {
            sqlx::query("UPDATE project_backup_schedules SET next_at=?,missed_at=CASE WHEN ? THEN missed_at ELSE ? END WHERE project_id=? AND enabled=1 AND next_at=?")
                .bind(next_window(now,hour)).bind(queued).bind(slot).bind(&project).bind(slot)
                .execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    let jobs = sqlx::query_as::<_, Run>("SELECT * FROM project_backup_runs WHERE phase IN ('queued','snapshot') ORDER BY created_at,id")
        .fetch_all(&state.db).await?;
    for job in jobs {
        let cluster = format!("project-k3s-{}", job.project_id);
        if files::get(&job.project_id, &job.id)
            .await
            .is_some_and(|item| item.kind == "scheduled")
            && !files::busy(&cluster)
        {
            sqlx::query(
                "UPDATE project_backup_runs SET phase='upload' WHERE id=? AND phase IN ('queued','snapshot')",
            )
            .bind(&job.id)
            .execute(&state.db)
            .await?;
            continue;
        }
        let _lifecycle = PROJECT_K3S_MUTATIONS.lock().await;
        if files::busy(&cluster) {
            continue;
        }
        let operation = files::operation(&cluster).await;
        if operation
            .as_ref()
            .is_some_and(|op| op["id"].as_str() == Some(&job.id) && op["status"] == "failed")
        {
            fail(
                state,
                &job.id,
                "The cluster snapshot failed. Check the runtime controller and disk space.",
            )
            .await?;
            continue;
        }
        if remote
            .as_ref()
            .is_some_and(|target| target.fingerprint != job.destination)
        {
            fail(
                state,
                &job.id,
                "The off-host destination changed before this backup completed.",
            )
            .await?;
            continue;
        }
        if job.created_at + WINDOW <= now {
            fail(
                state,
                &job.id,
                "The backup missed its maintenance window. Check cluster and controller readiness.",
            )
            .await?;
            continue;
        }
        if !image_ready
            || !matches!(
                bundled_runtimes::service_status(&cluster).requested,
                Some("running" | "stopped")
            )
        {
            continue;
        }
        let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
        let active: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM kubernetes_applications a LEFT JOIN jobs j ON j.id=a.job_id WHERE a.cluster_id=? AND (a.status IN ('queued','applying') OR j.status IN ('queued','running','retrying')))",
        ).bind(&cluster).fetch_one(&mut *tx).await?;
        if !active {
            let reserved = sqlx::query("UPDATE project_backup_runs SET phase='snapshot' WHERE id=? AND phase IN ('queued','snapshot')")
                .bind(&job.id).execute(&mut *tx).await?.rows_affected();
            if reserved != 0 {
                let deadline = (job.created_at + WINDOW).to_string();
                files::queue_operation(&cluster, "scheduled", &job.id, Some(&deadline))?;
            }
        }
        tx.commit().await?;
    }
    Ok(())
}

async fn fail(state: &AppState, id: &str, reason: &str) -> Result<()> {
    sqlx::query("UPDATE project_backup_runs SET phase='failed',finished_at=?,error=? WHERE id=?")
        .bind(Utc::now().timestamp())
        .bind(reason)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(())
}

async fn transfer(state: &AppState) -> Result<()> {
    let Some(remote) = Remote::configured() else {
        return Ok(());
    };
    let now = Utc::now().timestamp();
    sqlx::query("UPDATE project_backup_runs SET phase='failed',finished_at=?,error='The off-host destination changed. The encrypted backup remains available locally.' WHERE phase='upload' AND destination<>?")
        .bind(now).bind(&remote.fingerprint).execute(&state.db).await?;
    let candidate = sqlx::query_as::<_, Run>("SELECT * FROM project_backup_runs WHERE phase='upload' AND try_at<=? AND destination=? ORDER BY created_at,id LIMIT 1")
        .bind(now).bind(&remote.fingerprint).fetch_optional(&state.db).await?;
    if let Some(run) = candidate {
        sqlx::query("UPDATE project_backup_runs SET try_at=? WHERE id=?")
            .bind(now + 600)
            .bind(&run.id)
            .execute(&state.db)
            .await?;
        if upload(&remote, &run).await.is_ok() {
            let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
            sqlx::query(
                "UPDATE project_backup_runs SET phase='ready',finished_at=?,try_at=0,error=NULL WHERE id=?",
            )
            .bind(Utc::now().timestamp())
            .bind(&run.id)
            .execute(&mut *tx)
            .await?;
            sqlx::query("UPDATE project_backup_schedules SET missed_at=NULL WHERE project_id=? AND missed_at<=?")
                .bind(&run.project_id).bind(run.created_at).execute(&mut *tx).await?;
            tx.commit().await?;
        } else {
            sqlx::query("UPDATE project_backup_runs SET error='Off-host upload failed. DEPLj will retry the existing encrypted copy.' WHERE id=?")
                .bind(&run.id).execute(&state.db).await?;
        }
    }
    retain(state, &remote).await
}

async fn upload(remote: &Remote, run: &Run) -> Result<()> {
    ensure!(files::valid_id(&run.project_id) && files::valid_id(&run.id));
    let backup = files::get(&run.project_id, &run.id)
        .await
        .context("scheduled backup missing")?;
    ensure!(backup.kind == "scheduled");
    for extension in ["tar.gz.age", "json"] {
        let path = files::path(&run.project_id, &run.id, extension);
        let remote_key = remote.key(&run.project_id, &run.id, extension);
        rclone("copyto", &remote_key, Some(&path)).await?;
    }
    Ok(())
}

async fn retain(state: &AppState, remote: &Remote) -> Result<()> {
    let rows = sqlx::query("SELECT id,project_id FROM (
        SELECT r.id,r.project_id,s.retain,r.try_at,ROW_NUMBER() OVER(PARTITION BY r.project_id ORDER BY r.created_at DESC,r.id DESC) AS position
        FROM project_backup_runs r JOIN project_backup_schedules s ON s.project_id=r.project_id
        WHERE r.phase='ready' AND s.enabled=1 AND r.destination=?
    ) WHERE position>retain AND try_at<=? LIMIT 5")
        .bind(&remote.fingerprint).bind(Utc::now().timestamp()).fetch_all(&state.db).await?;
    for row in rows {
        let id: String = row.get("id");
        let project: String = row.get("project_id");
        ensure!(files::valid_id(&project) && files::valid_id(&id));
        for extension in ["json", "tar.gz.age"] {
            if rclone("deletefile", &remote.key(&project, &id, extension), None)
                .await
                .is_err()
            {
                sqlx::query("UPDATE project_backup_runs SET try_at=?,error='Off-host retention could not finish. Check object deletion permissions.' WHERE id=?")
                    .bind(Utc::now().timestamp() + 600).bind(&id).execute(&state.db).await?;
                return Ok(());
            }
        }
        files::prune(&project, &id)?;
        sqlx::query("UPDATE project_backup_runs SET phase='pruned',error=NULL WHERE id=?")
            .bind(&id)
            .execute(&state.db)
            .await?;
    }
    Ok(())
}

async fn rclone(operation: &str, remote: &str, local: Option<&Path>) -> Result<()> {
    let mut command = Command::new("rclone");
    command.args([
        "--config",
        "/dev/null",
        "--contimeout",
        "10s",
        "--timeout",
        "45s",
        "--retries",
        "2",
        "--low-level-retries",
        "3",
        "--s3-no-check-bucket",
        operation,
    ]);
    if let Some(local) = local {
        command.arg(local);
    }
    let result = tokio::time::timeout(
        Duration::from_secs(1_800),
        command
            .arg(remote)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await??;
    // Rclone exit code 4 means the exact file was already absent.
    ensure!(
        result.success() || (operation == "deletefile" && result.code() == Some(4)),
        "off-host storage command failed"
    );
    Ok(())
}

pub(crate) async fn issues(state: &AppState) -> Result<Vec<Value>> {
    let now = Utc::now().timestamp();
    let rows = sqlx::query("SELECT s.project_id,g.name,s.missed_at,s.next_at,
        (SELECT r.error FROM project_backup_runs r WHERE r.project_id=s.project_id AND r.phase!='pruned'
         ORDER BY r.created_at DESC,r.id DESC LIMIT 1) AS latest_error,
        (SELECT r.error FROM project_backup_runs r WHERE r.project_id=s.project_id AND r.phase='ready' AND r.error IS NOT NULL LIMIT 1) AS retention_error
        FROM project_backup_schedules s JOIN project_groups g ON g.id=s.project_id WHERE s.enabled=1")
        .fetch_all(&state.db).await?;
    Ok(rows.into_iter().filter_map(|row| {
        let project: String = row.get("project_id");
        let name: String = row.get("name");
        let missed: Option<i64> = row.get("missed_at");
        let next: i64 = row.get("next_at");
        let detail = row.get::<Option<String>,_>("latest_error")
            .or_else(||row.get::<Option<String>,_>("retention_error"))
            .or_else(|| (!remote_configured()).then(||"The off-host bucket is no longer configured.".to_owned()))
            .or_else(|| (missed.is_some() || next + WINDOW <= now).then(||"A scheduled off-host backup missed its maintenance window.".to_owned()))?;
        Some(json!({
            "id":format!("backup:{project}"),"kind":"backup","severity":"warning","title":format!("{name} backup needs attention"),
            "summary":detail,"context":"Project k3s","suggestion":"Open the project's Backups panel and check its latest run and off-host storage configuration.",
            "status":"warning","occurred_at":DateTime::<Utc>::from_timestamp(missed.unwrap_or(now),0).map(|time|time.to_rfc3339()),
            "href":format!("/projects/groups/{project}#project-k3s-backups-title")
        }))
    }).collect())
}

#[cfg(test)]
mod tests {
    use super::{DAY, WINDOW, next_window};

    #[test]
    fn backup_window_uses_utc_boundaries() {
        assert_eq!(next_window(0, 0), DAY);
        assert_eq!(next_window(3 * WINDOW, 4), 4 * WINDOW);
        assert_eq!(next_window(4 * WINDOW, 4), DAY + 4 * WINDOW);
    }
}
