use std::io::Write;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use crate::{AppState, jobs, kubernetes, kubernetes_source};

const LABEL: &str = "deplj.io/pr-preview";

#[derive(Debug)]
pub(crate) struct Event<'a> {
    pub project: &'a str,
    pub delivery: &'a str,
    pub number: i64,
    pub branch: &'a str,
    pub sha: &'a str,
    pub closed: bool,
    pub updated_at: i64,
}

impl<'a> Event<'a> {
    pub(crate) fn from_payload(
        project: &'a str,
        delivery: &'a str,
        payload: &'a Value,
    ) -> Option<Self> {
        let closed = match payload["action"].as_str()? {
            "closed" | "converted_to_draft" => true,
            "opened" | "reopened" | "synchronize" | "ready_for_review" => false,
            _ => return None,
        };
        let pull = &payload["pull_request"];
        let updated_at = chrono::DateTime::parse_from_rfc3339(pull["updated_at"].as_str()?)
            .ok()?
            .timestamp();
        let repo = payload["repository"]["id"].as_u64()?;
        let number = payload["number"].as_i64().filter(|n| *n > 0)?;
        if !closed
            && (pull["head"]["repo"]["id"].as_u64() != Some(repo)
                || pull["base"]["repo"]["id"].as_u64() != Some(repo)
                || pull["draft"].as_bool() != Some(false))
        {
            return None;
        }
        let branch = pull["head"]["ref"].as_str().unwrap_or_default();
        let sha = pull["head"]["sha"].as_str().unwrap_or_default();
        if !closed
            && (branch.len() > 256
                || branch.is_empty()
                || branch.chars().any(|c| c.is_control() || c.is_whitespace())
                || sha.len() != 40
                || !sha.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return None;
        }
        Some(Self {
            project,
            delivery,
            number,
            branch,
            sha,
            closed,
            updated_at,
        })
    }
}

pub(crate) async fn handle(state: &AppState, event: Event<'_>) -> Result<()> {
    if !state.config.local_k3s || state.config.demo_mode {
        return Ok(());
    }
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let inserted = sqlx::query("INSERT INTO webhook_deliveries(id,provider,delivery_id,event_type,ref_name,result,received_at,project_id,commit_sha)
      VALUES (?,'github',?,'pull_request',?,'preview_ignored',datetime('now'),?,?) ON CONFLICT(provider,delivery_id) DO NOTHING")
        .bind(Uuid::now_v7().to_string()).bind(event.delivery).bind(event.branch)
        .bind(event.project).bind(event.sha).execute(&mut *tx).await?.rows_affected();
    if inserted == 0 {
        return Ok(());
    }
    let changed = sqlx::query("INSERT INTO kubernetes_pr_preview_events(project_id,pull_request_number,updated_at,closed)
         VALUES (?,?,?,?) ON CONFLICT(project_id,pull_request_number) DO UPDATE SET updated_at=excluded.updated_at,closed=excluded.closed
         WHERE excluded.updated_at>kubernetes_pr_preview_events.updated_at
            OR (excluded.updated_at=kubernetes_pr_preview_events.updated_at AND excluded.closed>=kubernetes_pr_preview_events.closed)")
        .bind(event.project).bind(event.number).bind(event.updated_at).bind(event.closed)
        .execute(&mut *tx).await?.rows_affected();
    if changed == 0 {
        tx.commit().await?;
        return Ok(());
    }
    let job = if event.closed {
        let expired = sqlx::query("UPDATE branch_previews SET expires_at=MIN(expires_at,unixepoch()) WHERE project_id=? AND pull_request_number=?")
            .bind(event.project).bind(event.number).execute(&mut *tx).await?.rows_affected();
        if expired > 0 {
            sqlx::query("UPDATE webhook_deliveries SET result='preview_expired' WHERE provider='github' AND delivery_id=?")
                .bind(event.delivery).execute(&mut *tx).await?;
        }
        None
    } else {
        prepare(&mut tx, &event).await?
    };
    tx.commit().await?;
    if let Some(job) = job {
        jobs::announce_queued(state, &job);
    }
    Ok(())
}

async fn prepare(db: &mut SqliteConnection, event: &Event<'_>) -> Result<Option<String>> {
    let placement = sqlx::query_as::<_, (String, String, i64)>(
        "SELECT c.id,s.branch_prefix,s.ttl_hours FROM branch_preview_settings s
         JOIN environments e ON e.id=s.template_id JOIN clusters c ON c.id=e.cluster_id
         JOIN projects p ON p.id=s.project_id JOIN repositories r ON r.id=p.repository_id
         WHERE s.project_id=? AND p.status!='pending_deletion' AND r.provider='github'
         AND e.project_id=p.id AND e.runtime_engine='kubernetes' AND c.status='connected'
         AND c.server_url=('https://'||c.id||':6443') AND r.default_branch NOT IN (?,?)",
    )
    .bind(event.project)
    .bind(event.branch)
    .bind(format!("refs/heads/{}", event.branch))
    .fetch_optional(&mut *db)
    .await?;
    let Some((cluster, prefix, hours)) = placement else {
        return Ok(None);
    };
    if !crate::local_k3s::is_local_id(&cluster)
        || !event
            .branch
            .strip_prefix(&prefix)
            .is_some_and(|suffix| !suffix.is_empty())
    {
        return Ok(None);
    }
    let existing = sqlx::query(
        "SELECT b.environment_id,b.preview_sha,(b.expires_at<=unixepoch() OR b.cleanup_job_id IS NOT NULL) expired,
         e.cluster_id FROM branch_previews b JOIN environments e ON e.id=b.environment_id
         WHERE b.project_id=? AND b.pull_request_number=?",
    ).bind(event.project).bind(event.number).fetch_optional(&mut *db).await?;
    let sha = event.sha.to_ascii_lowercase();
    let environment = if let Some(row) = existing {
        if row.get::<bool, _>("expired")
            || row.get::<String, _>("cluster_id") != cluster
            || row.get::<String, _>("preview_sha") == sha
        {
            return Ok(None);
        }
        row.get::<String, _>("environment_id")
    } else {
        let total: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM branch_previews WHERE project_id=?")
                .bind(event.project)
                .fetch_one(&mut *db)
                .await?;
        let conflict: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM environments WHERE project_id=? AND branch_pattern IN (?,?))",
        ).bind(event.project).bind(event.branch).bind(format!("refs/heads/{}",event.branch))
            .fetch_one(&mut *db).await?;
        if total >= 5 || conflict {
            return Ok(None);
        }
        let id = Uuid::now_v7();
        let namespace = format!("deplj-pr-{}", id.simple());
        let id = id.to_string();
        sqlx::query("INSERT INTO environments(id,project_id,name,slug,branch_pattern,trigger_mode,auto_deploy,approval_required,runtime_engine,cluster_id,kubernetes_namespace,created_at,updated_at)
            VALUES (?,?,?,?,?,'manual',0,1,'kubernetes',?,?,datetime('now'),datetime('now'))")
            .bind(&id).bind(event.project).bind(format!("PR #{}",event.number)).bind(&namespace).bind(event.branch)
            .bind(&cluster).bind(&namespace).execute(&mut *db).await?;
        sqlx::query("INSERT INTO branch_previews(environment_id,project_id,branch,expires_at,pull_request_number,preview_sha)
            VALUES (?,?,?,unixepoch()+?*3600,?,?)")
            .bind(&id).bind(event.project).bind(event.branch).bind(hours).bind(event.number).bind(&sha)
            .execute(&mut *db).await?;
        id
    };
    sqlx::query("UPDATE branch_previews SET preview_sha=?,expires_at=unixepoch()+?*3600 WHERE environment_id=?")
        .bind(&sha).bind(hours).bind(&environment).execute(&mut *db).await?;
    let source = kubernetes_source::current_source(db, &environment)
        .await?
        .context("Preview source disappeared")?;
    crate::github_preview_checks::track(db, event.project, &sha, &source).await?;
    let (_, job, queued) = kubernetes_source::queue(db, source, Some(&sha)).await?;
    sqlx::query("UPDATE webhook_deliveries SET result='queued_preview_review' WHERE provider='github' AND delivery_id=?")
        .bind(event.delivery).execute(&mut *db).await?;
    Ok(queued.then_some(job))
}

#[derive(sqlx::FromRow)]
pub(crate) struct FailedDeployment {
    pub cluster_id: String,
    pub branch_review_id: String,
    pub manifest_hash: String,
}

pub(crate) async fn failed_deployment(
    connection: &mut SqliteConnection,
    project: &str,
    environment: &str,
    failed_job: &str,
) -> Result<Option<FailedDeployment>> {
    Ok(sqlx::query_as(
        "SELECT a.cluster_id,a.branch_review_id,a.manifest_hash
         FROM branch_previews b
         JOIN environments e ON e.id=b.environment_id
         JOIN kubernetes_applications a ON a.environment_id=e.id AND a.cluster_id=e.cluster_id
           AND a.namespace=e.kubernetes_namespace
         JOIN kubernetes_branch_reviews r ON r.id=a.branch_review_id AND r.environment_id=e.id
           AND r.requested_sha=b.preview_sha AND r.resolved_sha=b.preview_sha
         JOIN jobs j ON j.id=a.job_id
         WHERE b.project_id=? AND b.environment_id=? AND b.pull_request_number IS NOT NULL
           AND b.expires_at>unixepoch() AND b.cleanup_job_id IS NULL
           AND a.status='failed' AND j.id=? AND j.job_type='cluster.application.apply' AND j.status='failed'",
    )
    .bind(project)
    .bind(environment)
    .bind(failed_job)
    .fetch_optional(connection)
    .await?)
}

pub(crate) async fn retry_review(
    connection: &mut SqliteConnection,
    project: &str,
    environment: &str,
    failed_job: &str,
) -> Result<Option<String>> {
    let Some(source) = kubernetes_source::current_source(connection, environment).await? else {
        return Ok(None);
    };
    let review_id: Option<String> = sqlx::query_scalar(
        "SELECT r.id FROM branch_previews b
         JOIN kubernetes_branch_reviews r ON r.environment_id=b.environment_id AND r.requested_sha=b.preview_sha
         JOIN jobs j ON j.id=r.job_id
         WHERE b.project_id=? AND b.environment_id=? AND b.pull_request_number IS NOT NULL
           AND b.expires_at>unixepoch() AND b.cleanup_job_id IS NULL
           AND j.id=? AND j.job_type=? AND j.status='failed'
           AND r.branch=? AND r.cluster_id=? AND r.namespace=? AND r.application=? AND r.clone_url=?",
    )
    .bind(project)
    .bind(environment)
    .bind(failed_job)
    .bind(kubernetes_source::JOB_TYPE)
    .bind(source.branch)
    .bind(source.cluster_id)
    .bind(source.namespace)
    .bind(source.application)
    .bind(source.clone_url)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(review_id) = review_id else {
        return Ok(None);
    };
    let job = jobs::enqueue_on(
        connection,
        kubernetes_source::JOB_TYPE,
        json!({"review_id":review_id}),
        &format!(
            "{}:{review_id}:retry:{failed_job}",
            kubernetes_source::JOB_TYPE
        ),
    )
    .await?;
    sqlx::query("UPDATE kubernetes_branch_reviews SET job_id=?,integration_id=?,resolved_sha=NULL,manifest_yaml=NULL,
                scoped_variables_json='{}' WHERE id=? AND job_id=?")
        .bind(&job).bind(source.integration_id).bind(review_id).bind(failed_job)
        .execute(connection).await?;
    Ok(Some(job))
}

pub(crate) async fn namespace_record(
    state: &AppState,
    cluster: &str,
    namespace: &str,
) -> Result<Option<Value>> {
    let output = kubernetes::run_kubectl(
        state,
        cluster,
        &[
            "get".into(),
            "namespace".into(),
            namespace.into(),
            "--ignore-not-found".into(),
            "-o".into(),
            "json".into(),
        ],
        Duration::from_secs(10),
    )
    .await?;
    ensure!(output.success, "Could not read the preview namespace");
    if output.stdout.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_str(&output.stdout)?))
}

fn validate_identity(cluster: &str, namespace: &str, environment: &str) -> Result<()> {
    let id = Uuid::parse_str(environment)?;
    ensure!(
        crate::local_k3s::is_local_id(cluster) && namespace == format!("deplj-pr-{}", id.simple()),
        "Invalid preview namespace identity"
    );
    Ok(())
}

fn kube_file(state: &AppState, data: &Value) -> Result<tempfile::NamedTempFile> {
    let mut file = tempfile::NamedTempFile::new_in(&state.config.data_dir)?;
    serde_json::to_writer(&mut file, data)?;
    file.flush()?;
    Ok(file)
}

pub(crate) async fn ensure_namespace(
    state: &AppState,
    cluster: &str,
    namespace: &str,
    environment: &str,
) -> Result<()> {
    validate_identity(cluster, namespace, environment)?;
    ensure!(sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM branch_previews WHERE environment_id=? AND expires_at>unixepoch() AND cleanup_job_id IS NULL)")
        .bind(environment).fetch_one(&state.db).await?, "The preview expired");
    if namespace_record(state, cluster, namespace).await?.is_none() {
        let manifest = json!({"apiVersion":"v1","kind":"Namespace","metadata":{"name":namespace,"labels":{
            (LABEL):environment, "pod-security.kubernetes.io/enforce":"baseline",
        }}});
        let file = kube_file(state, &manifest)?;
        let result = kubernetes::run_kubectl(
            state,
            cluster,
            &[
                "create".into(),
                "-f".into(),
                file.path().display().to_string(),
            ],
            Duration::from_secs(10),
        )
        .await?;
        ensure!(result.success, "Could not create the preview namespace");
    }
    let record = namespace_record(state, cluster, namespace)
        .await?
        .context("Preview namespace disappeared")?;
    ensure!(
        record["metadata"]["labels"][LABEL].as_str() == Some(environment)
            && record["metadata"]["labels"]["pod-security.kubernetes.io/enforce"] == "baseline"
            && record["metadata"]["deletionTimestamp"].is_null(),
        "Preview namespace ownership or admission policy changed"
    );
    Ok(())
}

pub(crate) async fn remove_namespace(
    state: &AppState,
    cluster: &str,
    namespace: &str,
    environment: &str,
) -> Result<()> {
    validate_identity(cluster, namespace, environment)?;
    let Some(record) = namespace_record(state, cluster, namespace).await? else {
        return Ok(());
    };
    ensure!(
        record["metadata"]["labels"][LABEL].as_str() == Some(environment),
        "Preview namespace ownership changed"
    );
    let uid = record["metadata"]["uid"]
        .as_str()
        .context("Preview namespace has no UID")?;
    let options = kube_file(
        state,
        &json!({"apiVersion":"v1","kind":"DeleteOptions","preconditions":{"uid":uid}}),
    )?;
    let result = kubernetes::run_kubectl(
        state,
        cluster,
        &[
            "delete".into(),
            "--raw".into(),
            format!("/api/v1/namespaces/{namespace}"),
            "-f".into(),
            options.path().display().to_string(),
        ],
        Duration::from_secs(10),
    )
    .await?;
    ensure!(
        result.success,
        "Could not request deletion of the preview namespace"
    );
    for _ in 0..15 {
        if namespace_record(state, cluster, namespace).await?.is_none() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    anyhow::bail!("The preview namespace is still terminating");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(head_repository: u64) -> Value {
        json!({
            "action":"opened","number":42,"repository":{"id":7},
            "pull_request":{"draft":false,"updated_at":"2026-12-07T08:00:00Z",
                "head":{"repo":{"id":head_repository},"ref":"preview/change","sha":"a".repeat(40)},
                "base":{"repo":{"id":7}},
            }
        })
    }

    #[tokio::test]
    async fn only_same_repository_prs_get_a_separate_namespace_and_exact_commit_review() {
        assert!(Event::from_payload("source", "fork", &payload(8)).is_none());
        let data = payload(7);
        let event = Event::from_payload("source", "opened", &data).unwrap();
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&db).await.unwrap();
        sqlx::raw_sql(r#"
            INSERT INTO repositories(id,provider,owner,name,clone_url,default_branch,created_at,updated_at)
            VALUES ('repo','github','owner','app','https://github.com/owner/app.git','main','now','now');
            INSERT INTO projects(id,slug,name,repository_id,status,created_at,updated_at)
            VALUES ('source','studio','Studio','repo','active','now','now');
            INSERT INTO clusters(id,name,provider,server_url,status,created_at,updated_at)
            VALUES ('deplj-k3s-0123456789abcdef0123456789abcdef','Local k3s','kubernetes',
                'https://deplj-k3s-0123456789abcdef0123456789abcdef:6443','connected','now','now');
            INSERT INTO environments(id,project_id,name,slug,branch_pattern,runtime_engine,cluster_id,kubernetes_namespace,created_at,updated_at)
            VALUES ('template','source','Production','production','main','kubernetes','deplj-k3s-0123456789abcdef0123456789abcdef','studio-production','now','now');
            INSERT INTO branch_preview_settings(project_id,template_id,branch_prefix,ttl_hours) VALUES ('source','template','preview/',24);
            INSERT INTO webhook_deliveries(id,provider,delivery_id,event_type,result,received_at) VALUES ('delivery','github','opened','pull_request','preview_ignored','now');
        "#).execute(&db).await.unwrap();
        let mut connection = db.acquire().await.unwrap();
        assert!(prepare(&mut connection, &event).await.unwrap().is_some());
        assert!(prepare(&mut connection, &event).await.unwrap().is_none());
        let (environment, namespace, sha): (String,String,String) = sqlx::query_as(
            "SELECT e.id,e.kubernetes_namespace,r.requested_sha FROM environments e
             JOIN kubernetes_branch_reviews r ON r.environment_id=e.id JOIN branch_previews b ON b.environment_id=e.id
             WHERE b.pull_request_number=42 AND e.auto_deploy=0")
            .fetch_one(&mut *connection).await.unwrap();
        assert_eq!(
            namespace,
            format!(
                "deplj-pr-{}",
                Uuid::parse_str(&environment).unwrap().simple()
            )
        );
        assert_eq!(sha, "a".repeat(40));

        let source = kubernetes_source::current_source(&mut connection, &environment)
            .await
            .unwrap()
            .unwrap();
        let deployed_sha = "b".repeat(40);
        let (deployed_review, _, _) =
            kubernetes_source::queue(&mut connection, source, Some(&deployed_sha))
                .await
                .unwrap();
        sqlx::query(
            "UPDATE kubernetes_branch_reviews SET resolved_sha=?,manifest_yaml=? WHERE id=?",
        )
        .bind(&deployed_sha)
        .bind("{}")
        .bind(&deployed_review)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO kubernetes_applications(id,cluster_id,environment_id,application,namespace,
             manifest_yaml,manifest_hash,status,created_at,updated_at,branch_review_id)
             SELECT 'app',cluster_id,environment_id,application,namespace,'{}','hash','ready','now','now',id
             FROM kubernetes_branch_reviews WHERE id=?",
        )
        .bind(deployed_review)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE jobs SET status='failed',error_message='Invalid preview manifest'
             WHERE id=(SELECT job_id FROM kubernetes_branch_reviews WHERE environment_id=? AND requested_sha=?)",
        )
        .bind(&environment)
        .bind(&sha)
        .execute(&mut *connection)
        .await
        .unwrap();
        drop(connection);
        let overview = crate::branch_previews::overview(&db, "source")
            .await
            .unwrap();
        let preview = &overview["items"][0];
        assert_eq!(preview["preview_sha"], sha);
        assert_eq!(preview["review_status"], "failed");
        assert_eq!(preview["review_error"], "Invalid preview manifest");
        assert_eq!(preview["application_sha"], deployed_sha);
        assert_eq!(preview["application_status"], "ready");
        let failed_job = preview["review_job_id"].as_str().unwrap();
        let mut connection = db.begin_with("BEGIN IMMEDIATE").await.unwrap();
        assert!(
            retry_review(&mut connection, "other-project", &environment, failed_job)
                .await
                .unwrap()
                .is_none()
        );
        sqlx::query("UPDATE branch_previews SET expires_at=unixepoch()-1 WHERE environment_id=?")
            .bind(&environment)
            .execute(&mut *connection)
            .await
            .unwrap();
        assert!(
            retry_review(&mut connection, "source", &environment, failed_job)
                .await
                .unwrap()
                .is_none()
        );
        sqlx::query("UPDATE branch_previews SET expires_at=unixepoch()+3600,preview_sha=? WHERE environment_id=?")
            .bind(&deployed_sha).bind(&environment).execute(&mut *connection).await.unwrap();
        assert!(
            retry_review(&mut connection, "source", &environment, failed_job)
                .await
                .unwrap()
                .is_none()
        );
        sqlx::query("UPDATE branch_previews SET preview_sha=? WHERE environment_id=?")
            .bind(&sha)
            .bind(&environment)
            .execute(&mut *connection)
            .await
            .unwrap();
        let job = retry_review(&mut connection, "source", &environment, failed_job)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(job, failed_job);
        assert!(
            retry_review(&mut connection, "source", &environment, failed_job)
                .await
                .unwrap()
                .is_none()
        );
        let previous_status: String = sqlx::query_scalar("SELECT status FROM jobs WHERE id=?")
            .bind(failed_job)
            .fetch_one(&mut *connection)
            .await
            .unwrap();
        assert_eq!(previous_status, "failed");
        connection.commit().await.unwrap();

        let overview = crate::branch_previews::overview(&db, "source")
            .await
            .unwrap();
        let preview = &overview["items"][0];
        assert_eq!(preview["preview_sha"], sha);
        assert_eq!(preview["review_status"], "queued");
        assert_eq!(preview["review_job_id"], job);
        assert_eq!(preview["application_sha"], deployed_sha);
        assert_eq!(preview["application_status"], "ready");

        let mut connection = db.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let failed_apply = jobs::enqueue_on(
            &mut connection,
            "cluster.application.apply",
            json!({"application_id":"app"}),
            "preview-apply",
        )
        .await
        .unwrap();
        sqlx::query("UPDATE jobs SET status='failed' WHERE id=?")
            .bind(&failed_apply)
            .execute(&mut *connection)
            .await
            .unwrap();
        sqlx::query("UPDATE kubernetes_applications SET status='failed',job_id=? WHERE id='app'")
            .bind(&failed_apply)
            .execute(&mut *connection)
            .await
            .unwrap();
        assert!(
            failed_deployment(&mut connection, "source", &environment, &failed_apply)
                .await
                .unwrap()
                .is_none(),
            "The failed deployment targets an earlier commit"
        );

        sqlx::query("UPDATE branch_previews SET preview_sha=? WHERE environment_id=?")
            .bind(&deployed_sha)
            .bind(&environment)
            .execute(&mut *connection)
            .await
            .unwrap();
        assert!(
            failed_deployment(
                &mut connection,
                "other-project",
                &environment,
                &failed_apply
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            failed_deployment(&mut connection, "source", &environment, "previous-job")
                .await
                .unwrap()
                .is_none()
        );
        let target = failed_deployment(&mut connection, "source", &environment, &failed_apply)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(target.manifest_hash, "hash");

        sqlx::query("UPDATE jobs SET status='retrying' WHERE id=?")
            .bind(&failed_apply)
            .execute(&mut *connection)
            .await
            .unwrap();
        assert!(
            failed_deployment(&mut connection, "source", &environment, &failed_apply)
                .await
                .unwrap()
                .is_none(),
            "An automatic retry is already scheduled"
        );
        sqlx::query("UPDATE jobs SET status='failed' WHERE id=?")
            .bind(&failed_apply)
            .execute(&mut *connection)
            .await
            .unwrap();
        sqlx::query("UPDATE branch_previews SET expires_at=unixepoch() WHERE environment_id=?")
            .bind(&environment)
            .execute(&mut *connection)
            .await
            .unwrap();
        assert!(
            failed_deployment(&mut connection, "source", &environment, &failed_apply)
                .await
                .unwrap()
                .is_none()
        );
    }
}
