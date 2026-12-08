use std::time::Duration;

use anyhow::{Context, Result, bail};
use chrono::{Duration as ChronoDuration, Utc};
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

use crate::{
    AppState,
    domain::{ReleaseStatus, release_runtime_key},
    ingress, kubernetes, kubernetes_source, runtime,
};

pub async fn enqueue(
    state: &AppState,
    job_type: &str,
    payload: Value,
    idempotency_key: &str,
) -> Result<String> {
    let mut connection = state.db.acquire().await?;
    let id = enqueue_on(&mut connection, job_type, payload, idempotency_key).await?;
    announce_queued(state, &id);
    Ok(id)
}

pub(crate) async fn enqueue_on(
    connection: &mut sqlx::SqliteConnection,
    job_type: &str,
    payload: Value,
    idempotency_key: &str,
) -> Result<String> {
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO jobs(id, job_type, payload_json, idempotency_key, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT(idempotency_key) DO NOTHING",
    )
    .bind(&id)
    .bind(job_type)
    .bind(payload.to_string())
    .bind(idempotency_key)
    .bind(&now)
    .bind(&now)
    .execute(&mut *connection)
    .await?;
    let existing: String = sqlx::query_scalar("SELECT id FROM jobs WHERE idempotency_key = ?")
        .bind(idempotency_key)
        .fetch_one(&mut *connection)
        .await?;
    Ok(existing)
}

pub(crate) fn announce_queued(state: &AppState, id: &str) {
    let _ = state
        .events
        .send(json!({"kind":"job.queued","job_id":id}).to_string());
}

pub fn spawn(state: AppState) {
    crate::project_backup_scheduler::spawn(state.clone());
    crate::branch_previews::spawn(state.clone());
    crate::github_preview_checks::spawn(state.clone());
    tokio::spawn(async move {
        let worker_id = format!("worker-{}", Uuid::new_v4());
        crate::deplj_updates::spawn(state.clone());
        loop {
            state.touch_worker();
            if let Err(error) = run_one(&state, &worker_id).await {
                tracing::error!(%error, "job runner iteration failed");
                tokio::time::sleep(Duration::from_secs(2)).await;
            } else {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
    });
}

pub(crate) async fn run_one(state: &AppState, worker_id: &str) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    let lease_until = (Utc::now() + ChronoDuration::seconds(30)).to_rfc3339();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let candidate = sqlx::query(
        "SELECT id FROM jobs WHERE ((status IN ('queued','retrying') AND (next_retry_at IS NULL OR next_retry_at <= ?)) OR (status='running' AND lease_expires_at < ?)) AND (lease_expires_at IS NULL OR lease_expires_at < ?)
          AND (status='running' OR cancellation_requested=1 OR NOT EXISTS(SELECT 1 FROM frozen_deployment_jobs f WHERE f.id=jobs.id))
          ORDER BY priority, created_at LIMIT 1",
    )
    .bind(&now)
    .bind(&now)
    .bind(&now)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = candidate else {
        tx.rollback().await?;
        return Ok(());
    };
    let id: String = row.get("id");
    let changed = sqlx::query(
        "UPDATE jobs SET status='running', lease_owner=?, lease_expires_at=?, heartbeat_at=?, attempts=attempts+1, updated_at=? WHERE id=? AND (status IN ('queued','retrying') OR (status='running' AND lease_expires_at < ?))",
    )
    .bind(worker_id)
    .bind(&lease_until)
    .bind(&now)
    .bind(&now)
    .bind(&id)
    .bind(&now)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if changed == 0 {
        tx.rollback().await?;
        return Ok(());
    }
    tx.commit().await?;
    execute(state, &id, worker_id).await
}

async fn execute(state: &AppState, job_id: &str, worker_id: &str) -> Result<()> {
    let (heartbeat_stop, mut heartbeat_rx) = tokio::sync::watch::channel(false);
    let heartbeat_db = state.db.clone();
    let heartbeat_state = state.clone();
    let heartbeat_job = job_id.to_owned();
    let heartbeat_worker = worker_id.to_owned();
    let heartbeat_task = tokio::spawn(async move {
        let mut health_interval = tokio::time::interval(Duration::from_secs(2));
        let mut lease_interval = tokio::time::interval(Duration::from_secs(10));
        loop {
            tokio::select! {
                changed = heartbeat_rx.changed() => {
                    if changed.is_err() || *heartbeat_rx.borrow() { break; }
                }
                _ = health_interval.tick() => {
                    heartbeat_state.touch_worker();
                }
                _ = lease_interval.tick() => {
                    let now = Utc::now().to_rfc3339();
                    let lease = (Utc::now() + ChronoDuration::seconds(30)).to_rfc3339();
                    if let Err(error) = sqlx::query("UPDATE jobs SET heartbeat_at=?,lease_expires_at=?,updated_at=? WHERE id=? AND lease_owner=? AND status='running'")
                        .bind(&now).bind(lease).bind(&now).bind(&heartbeat_job).bind(&heartbeat_worker).execute(&heartbeat_db).await
                    {
                        tracing::warn!(%error, job_id=%heartbeat_job, "job heartbeat failed");
                    }
                }
            }
        }
    });
    let row = sqlx::query("SELECT job_type, payload_json, attempts, max_attempts, cancellation_requested FROM jobs WHERE id=?")
        .bind(job_id)
        .fetch_one(&state.db)
        .await?;
    let job_type: String = row.get("job_type");
    let payload: Value = serde_json::from_str(row.get::<String, _>("payload_json").as_str())?;
    let attempt: i64 = row.get("attempts");
    let attempt_id = sqlx::query(
        "INSERT INTO job_attempts(job_id, attempt, worker_id, started_at) VALUES (?, ?, ?, ?)",
    )
    .bind(job_id)
    .bind(attempt)
    .bind(worker_id)
    .bind(Utc::now().to_rfc3339())
    .execute(&state.db)
    .await?
    .last_insert_rowid();
    event(
        state,
        job_id,
        "info",
        "started",
        &format!("Started {job_type}"),
        json!({}),
    )
    .await?;

    let result = match job_type.as_str() {
        "release.promote" | "release.rollback" | "cluster.application.apply"
            if row.get::<i64, _>("cancellation_requested") != 0 =>
        {
            Err(anyhow::anyhow!("Job canceled before deployment began"))
        }
        "release.pipeline" => run_release_pipeline(state, job_id, &payload).await,
        "release.promote" => run_promotion(state, job_id, &payload).await,
        "release.rollback" => run_rollback(state, job_id, &payload).await,
        crate::deployment_smoke::JOB_TYPE => crate::deployment_smoke::run(state, job_id).await,
        "project.cleanup" => run_project_cleanup(state, job_id, &payload).await,
        "preview.cleanup" => match payload["environment_id"].as_str() {
            Some(environment) => {
                crate::branch_previews::run_cleanup(state, job_id, environment).await
            }
            None => Err(anyhow::anyhow!("preview environment missing")),
        },
        "cluster.application.apply" => run_cluster_application_apply(state, job_id, &payload).await,
        kubernetes_source::JOB_TYPE => kubernetes_source::prepare(state, job_id, &payload).await,
        other => bail!("unsupported job type {other}"),
    };

    let _ = heartbeat_stop.send(true);
    let _ = heartbeat_task.await;
    let now = Utc::now().to_rfc3339();
    match result {
        Ok(()) => {
            sqlx::query("UPDATE jobs SET status='succeeded', finished_at=?, updated_at=?, lease_owner=NULL, lease_expires_at=NULL WHERE id=?")
                .bind(&now).bind(&now).bind(job_id).execute(&state.db).await?;
            sqlx::query("UPDATE job_attempts SET finished_at=?, outcome='succeeded' WHERE id=?")
                .bind(&now)
                .bind(attempt_id)
                .execute(&state.db)
                .await?;
            event(
                state,
                job_id,
                "info",
                "succeeded",
                "Job completed",
                json!({}),
            )
            .await?;
        }
        Err(error) => {
            let attempts: i64 = row.get("attempts");
            let max_attempts: i64 = row.get("max_attempts");
            let cancellation: i64 =
                sqlx::query_scalar("SELECT cancellation_requested FROM jobs WHERE id=?")
                    .bind(job_id)
                    .fetch_one(&state.db)
                    .await?;
            let release_pipeline = job_type == "release.pipeline";
            if release_pipeline
                && let Some(release_id) = payload.get("release_id").and_then(Value::as_str)
            {
                if let Err(cleanup_error) = runtime::cleanup_failed(state, job_id, release_id).await
                {
                    tracing::warn!(%cleanup_error, %release_id, "failed candidate cleanup also failed");
                }
                let current: Option<String> =
                    sqlx::query_scalar("SELECT status FROM releases WHERE id=?")
                        .bind(release_id)
                        .fetch_optional(&state.db)
                        .await?;
                let terminal = if cancellation != 0 {
                    ReleaseStatus::Canceled
                } else {
                    ReleaseStatus::Failed
                };
                if let Some(current) = current
                    && let Ok(current) = parse_status(&current)
                    && current.can_transition_to(terminal)
                {
                    transition_release(state, release_id, terminal, &error.to_string()).await?;
                }
            }
            let (status, next_retry) = if cancellation != 0 {
                ("canceled", None)
            } else if !release_pipeline
                && !error.is::<MissingApplicationNamespace>()
                && attempts < max_attempts
            {
                let delay = 2_i64.pow(attempts.min(8) as u32);
                (
                    "retrying",
                    Some((Utc::now() + ChronoDuration::seconds(delay)).to_rfc3339()),
                )
            } else {
                ("failed", None)
            };
            sqlx::query("UPDATE jobs SET status=?, next_retry_at=?, error_category='execution', error_message=?, updated_at=?, finished_at=CASE WHEN ? IN ('failed','canceled') THEN ? ELSE NULL END, lease_owner=NULL, lease_expires_at=NULL WHERE id=?")
                .bind(status).bind(next_retry).bind(error.to_string()).bind(&now).bind(status).bind(&now).bind(job_id).execute(&state.db).await?;
            sqlx::query("UPDATE job_attempts SET finished_at=?, outcome=?, error=? WHERE id=?")
                .bind(&now)
                .bind(status)
                .bind(error.to_string())
                .bind(attempt_id)
                .execute(&state.db)
                .await?;
            event(
                state,
                job_id,
                "error",
                status,
                &error.to_string(),
                json!({}),
            )
            .await?;
        }
    }
    Ok(())
}

async fn run_cluster_application_apply(
    state: &AppState,
    job_id: &str,
    payload: &Value,
) -> Result<()> {
    let application_id = payload["application_id"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("application_id missing"))?;
    if !authorize_cluster_application_start(
        state,
        job_id,
        application_id,
        payload["rollback_from"].as_str(),
        payload["approval_id"].as_str(),
    )
    .await?
    {
        return Ok(());
    }
    let result = apply_cluster_application(state, job_id, application_id).await;
    if let Err(error) = &result {
        let now = Utc::now().to_rfc3339();
        let status = if error.to_string().contains("canceled by operator") {
            "canceled"
        } else {
            "failed"
        };
        let drift_state = application_failure_state(error);
        sqlx::query(
            "UPDATE kubernetes_applications SET status=?,last_error=?,drift_state_json=CASE WHEN drift_state_json='{}' THEN ? ELSE drift_state_json END,updated_at=? WHERE id=? AND job_id=?",
        )
        .bind(status)
        .bind(error.to_string())
        .bind(drift_state.to_string())
        .bind(now)
        .bind(application_id)
        .bind(job_id)
        .execute(&state.db)
        .await?;
    }
    result
}

async fn authorize_cluster_application_start(
    state: &AppState,
    job_id: &str,
    application_id: &str,
    rollback: Option<&str>,
    request: Option<&str>,
) -> Result<bool> {
    use crate::api::kubernetes_approvals::{ApprovalTarget, protected_target};

    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let Some(app) = sqlx::query("SELECT environment_id,cluster_id,namespace,application,manifest_hash FROM kubernetes_applications WHERE id=? AND job_id=?")
        .bind(application_id).bind(job_id).fetch_optional(&mut *tx).await? else {
        return Ok(false);
    };
    let environment = app.get::<Option<&str>, _>("environment_id");
    let protected = protected_target(
        &mut tx,
        ApprovalTarget {
            environment,
            cluster: app.get("cluster_id"),
            namespace: app.get("namespace"),
        },
    )
    .await?;
    let hash: &str = app.get("manifest_hash");
    let mut allowed = protected.is_none() && request.is_none();
    if let Some(revision) = rollback {
        allowed = protected.as_deref().is_none_or(|id| Some(id) == environment) && sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM kubernetes_revisions WHERE id=? AND application_id=? AND manifest_hash=?)")
            .bind(revision).bind(application_id).bind(hash).fetch_one(&mut *tx).await?;
    } else if let Some(request) = request
        && protected
            .as_deref()
            .is_none_or(|id| Some(id) == environment)
    {
        allowed = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM kubernetes_review_decisions
            WHERE id=? AND job_id=? AND environment_id=? AND cluster_id=? AND namespace=? AND application=? AND manifest_hash=?
              AND (started_at IS NOT NULL OR (required_reviewers>0 AND NOT approval_expired AND NOT approval_rejected AND policy_revision=approval_revision AND approval_count>=required_reviewers)))")
            .bind(request).bind(job_id).bind(environment).bind(app.get::<&str,_>("cluster_id")).bind(app.get::<&str,_>("namespace"))
            .bind(app.get::<&str,_>("application")).bind(hash).fetch_one(&mut *tx).await?;
    }
    let now = Utc::now().to_rfc3339();
    if allowed {
        sqlx::query("UPDATE kubernetes_deployment_requests SET started_at=COALESCE(started_at,?) WHERE job_id=?")
            .bind(&now).bind(job_id).execute(&mut *tx).await?;
    } else {
        let rejected: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM deployment_rejections WHERE kubernetes_request_id=?)",
        )
        .bind(request)
        .fetch_one(&mut *tx)
        .await?;
        let reason = if rejected {
            "Deployment was rejected. Submit the plan again for review."
        } else {
            "Deployment approval is no longer valid. Submit the plan again for review."
        };
        sqlx::query("UPDATE kubernetes_applications SET status='approval_blocked',last_error=?,updated_at=? WHERE id=? AND job_id=?")
            .bind(reason)
            .bind(&now).bind(application_id).bind(job_id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    if !allowed {
        event(
            state,
            job_id,
            "warning",
            "approval_required",
            "Kubernetes apply was held before contacting the cluster",
            json!({}),
        )
        .await?;
    }
    Ok(allowed)
}

async fn apply_cluster_application(
    state: &AppState,
    job_id: &str,
    application_id: &str,
) -> Result<()> {
    let row = sqlx::query("SELECT cluster_id,application,namespace,environment_id,manifest_yaml,manifest_hash,components_json,migrations_json,desired_state_json FROM kubernetes_applications WHERE id=? AND job_id=?")
        .bind(application_id)
        .bind(job_id)
        .fetch_optional(&state.db)
        .await?;
    let Some(row) = row else {
        event(
            state,
            job_id,
            "info",
            "cluster_apply_skipped",
            "This job no longer owns the application apply",
            json!({}),
        )
        .await?;
        return Ok(());
    };
    let cluster_id: String = row.get("cluster_id");
    let application: String = row.get("application");
    let namespace: String = row.get("namespace");
    ensure_not_canceled(state, job_id).await?;
    if namespace.starts_with("deplj-pr-") {
        let environment: Option<String> = row.get("environment_id");
        let current: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM kubernetes_applications a
            JOIN kubernetes_branch_reviews r ON a.branch_review_id=r.id
            JOIN branch_previews b ON b.environment_id=a.environment_id AND b.preview_sha=r.resolved_sha
            WHERE a.id=? AND a.job_id=? AND b.expires_at>unixepoch() AND b.cleanup_job_id IS NULL)")
            .bind(application_id).bind(job_id).fetch_one(&state.db).await?;
        anyhow::ensure!(
            current,
            "The preview expired or a newer pull request revision is available"
        );
        crate::kubernetes_previews::ensure_namespace(
            state,
            &cluster_id,
            &namespace,
            environment
                .as_deref()
                .context("Preview environment is missing")?,
        )
        .await?;
    }
    let manifest_yaml: String = row.get("manifest_yaml");
    let manifest_hash: String = row.get("manifest_hash");
    let components: Value = serde_json::from_str(&row.get::<String, _>("components_json"))?;
    let migrations: Value = serde_json::from_str(&row.get::<String, _>("migrations_json"))?;
    let desired_state: Value = serde_json::from_str(&row.get::<String, _>("desired_state_json"))?;
    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE kubernetes_applications SET status='applying',last_error=NULL,updated_at=? WHERE id=?")
        .bind(&now)
        .bind(application_id)
        .execute(&state.db)
        .await?;
    event(
        state,
        job_id,
        "info",
        "cluster_apply_started",
        "Validating the application against the Kubernetes API",
        json!({"cluster_id":cluster_id,"application":application,"namespace":namespace}),
    )
    .await?;

    if state.config.demo_mode && cluster_id == "demo-cluster-edge" {
        let observed = json!({
            "ready":true,
            "simulated":true,
            "components":components.as_array().map_or(0, Vec::len),
            "migrations":migrations.as_array().map_or(0, Vec::len),
            "resource_count":desired_state.pointer("/resources").and_then(Value::as_array).map_or(0, Vec::len),
            "manifest_hash":manifest_hash
        });
        let drift_state =
            json!({"status":"clear","simulated":true,"missing":[],"ownership_conflicts":[]});
        sqlx::query("UPDATE kubernetes_applications SET status='ready',observed_state_json=?,drift_state_json=?,applied_at=?,updated_at=? WHERE id=?")
            .bind(observed.to_string())
            .bind(drift_state.to_string())
            .bind(&now)
            .bind(&now)
            .bind(application_id)
            .execute(&state.db)
            .await?;
        event(
            state,
            job_id,
            "info",
            "cluster_apply_simulated",
            "Simulation completed without changing a cluster",
            observed,
        )
        .await?;
        return Ok(());
    }

    let workload_yaml = application_workload_yaml(&manifest_yaml, &namespace)?;
    ensure_not_canceled(state, job_id).await?;
    let preview = kubernetes::apply_manifest(state, &cluster_id, workload_yaml, true).await?;
    if !preview.success {
        if preview
            .stderr
            .contains(&format!("namespaces \"{namespace}\" not found"))
        {
            return Err(MissingApplicationNamespace(namespace).into());
        }
        return Err(classify_kubernetes_apply_failure(
            "server-side validation",
            &preview.stderr,
        ));
    }
    event(
        state,
        job_id,
        "info",
        "cluster_apply_validated",
        "The Kubernetes API accepted the server-side dry run",
        json!({"resources":preview.stdout.lines().collect::<Vec<_>>()}),
    )
    .await?;

    ensure_not_canceled(state, job_id).await?;
    let applied = kubernetes::apply_manifest(state, &cluster_id, workload_yaml, false).await?;
    if !applied.success {
        return Err(classify_kubernetes_apply_failure(
            "server-side apply",
            &applied.stderr,
        ));
    }
    event(
        state,
        job_id,
        "info",
        "cluster_apply_submitted",
        "Owned resources were submitted with server-side apply",
        json!({"resources":applied.stdout.lines().collect::<Vec<_>>()}),
    )
    .await?;

    for migration in migrations.as_array().into_iter().flatten() {
        let Some(name) = migration.as_str() else {
            continue;
        };
        ensure_not_canceled(state, job_id).await?;
        let output = kubernetes::run_kubectl(
            state,
            &cluster_id,
            &[
                "wait".to_owned(),
                "--for=condition=complete".to_owned(),
                "--timeout=180s".to_owned(),
                format!("job/{name}"),
                "--namespace".to_owned(),
                namespace.clone(),
            ],
            Duration::from_secs(190),
        )
        .await?;
        if !output.success {
            bail!(
                "migration {name} did not complete: {}",
                output.stderr.trim()
            );
        }
    }

    for component in components.as_array().into_iter().flatten() {
        let Some(name) = component.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(workload) = component.get("workload").and_then(Value::as_str) else {
            continue;
        };
        let resource = match workload {
            "Deployment" => "deployment",
            "StatefulSet" => "statefulset",
            _ => continue,
        };
        ensure_not_canceled(state, job_id).await?;
        let output = kubernetes::run_kubectl(
            state,
            &cluster_id,
            &[
                "rollout".to_owned(),
                "status".to_owned(),
                format!("{resource}/{application}-{name}"),
                "--namespace".to_owned(),
                namespace.clone(),
                "--timeout=180s".to_owned(),
            ],
            Duration::from_secs(190),
        )
        .await?;
        if !output.success {
            bail!(
                "{workload} {name} did not become ready: {}",
                output.stderr.trim()
            );
        }
    }

    let preview_https = namespace.starts_with("deplj-pr-")
        && desired_state["resources"]
            .as_array()
            .is_some_and(|resources| {
                resources.iter().any(|resource| {
                    resource["kind"] == "Ingress"
                        && resource["name"] == crate::kubernetes_preview_https::INGRESS
                })
            });
    if preview_https {
        let certificate = kubernetes::run_kubectl(
            state,
            &cluster_id,
            &[
                "wait".into(),
                "--for=create".into(),
                "--for=condition=Ready".into(),
                "--timeout=120s".into(),
                format!(
                    "certificate.cert-manager.io/{}",
                    crate::kubernetes_preview_https::INGRESS
                ),
                "--namespace".into(),
                namespace.clone(),
            ],
            Duration::from_secs(130),
        )
        .await?;
        anyhow::ensure!(
            certificate.success,
            "The preview certificate did not become ready: {}",
            certificate.stderr.trim()
        );
    }
    let mut resource_types = "deployments,statefulsets,services,jobs,horizontalpodautoscalers.autoscaling,serviceaccounts,roles.rbac.authorization.k8s.io,rolebindings.rbac.authorization.k8s.io,resourcequotas,limitranges,networkpolicies.networking.k8s.io".to_owned();
    if preview_https {
        resource_types.push_str(",ingresses.networking.k8s.io");
    }
    let observed = kubernetes::run_kubectl(
        state,
        &cluster_id,
        &[
            "get".to_owned(),
            resource_types,
            "--namespace".to_owned(),
            namespace.clone(),
            "--selector".to_owned(),
            format!("app.kubernetes.io/name={application},app.kubernetes.io/managed-by=deplj"),
            "--output=json".to_owned(),
            "--show-managed-fields=true".to_owned(),
            "--request-timeout=15s".to_owned(),
        ],
        Duration::from_secs(25),
    )
    .await?;
    if !observed.success {
        bail!(
            "applied resources could not be observed: {}",
            observed.stderr.trim()
        );
    }
    let document: Value = serde_json::from_str(&observed.stdout)?;
    let drift_state = build_application_drift_state(&desired_state, &document);
    if drift_state.get("status").and_then(Value::as_str) != Some("clear") {
        sqlx::query(
            "UPDATE kubernetes_applications SET drift_state_json=?,updated_at=? WHERE id=?",
        )
        .bind(drift_state.to_string())
        .bind(Utc::now().to_rfc3339())
        .bind(application_id)
        .execute(&state.db)
        .await?;
        bail!(
            "Kubernetes observed-state drift detected: {} resources are missing and {} resources do not report deplj field ownership",
            drift_state
                .pointer("/missing")
                .and_then(Value::as_array)
                .map_or(0, Vec::len),
            drift_state
                .pointer("/ownership_conflicts")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        );
    }
    let autoscalers = drift_state
        .get("resources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|resource| {
            resource.get("kind").and_then(Value::as_str) == Some("HorizontalPodAutoscaler")
        })
        .cloned()
        .collect::<Vec<_>>();
    let workloads = drift_state
        .get("resources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|resource| {
            matches!(
                resource.get("kind").and_then(Value::as_str),
                Some("Deployment" | "StatefulSet")
            )
        })
        .cloned()
        .collect::<Vec<_>>();
    let preview_url = if preview_https {
        let expected = crate::kubernetes_preview_https::reviewed_url(workload_yaml, &namespace)?
            .context("The reviewed manifest does not specify the preview HTTPS host")?;
        anyhow::ensure!(
            crate::kubernetes_preview_https::observed_url(&document, &namespace).as_deref()
                == Some(expected.as_str()),
            "The live preview ingress differs from the reviewed HTTPS host"
        );
        Some(expected)
    } else {
        None
    };
    let observed_state = json!({
        "ready":true,
        "resource_count":document.get("items").and_then(Value::as_array).map_or(0, Vec::len),
        "workloads":workloads,
        "autoscalers":autoscalers,
        "manifest_hash":manifest_hash,
        "preview_url":preview_url
    });
    let finished = Utc::now().to_rfc3339();
    sqlx::query("UPDATE kubernetes_applications SET status='ready',observed_state_json=?,drift_state_json=?,last_error=NULL,applied_at=?,updated_at=? WHERE id=?")
        .bind(observed_state.to_string())
        .bind(drift_state.to_string())
        .bind(&finished)
        .bind(&finished)
        .bind(application_id)
        .execute(&state.db)
        .await?;
    event(
        state,
        job_id,
        "info",
        "cluster_apply_ready",
        "Every managed workload reached its rollout condition",
        observed_state,
    )
    .await?;
    Ok(())
}

#[derive(Debug)]
struct MissingApplicationNamespace(String);

impl std::fmt::Display for MissingApplicationNamespace {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            output,
            "Namespace {} is missing on the target cluster. Create the dedicated namespace or apply its managed namespace grant before retrying.",
            self.0
        )
    }
}

impl std::error::Error for MissingApplicationNamespace {}

fn application_workload_yaml<'a>(manifest: &'a str, namespace: &str) -> Result<&'a str> {
    // Older queued jobs stored a generated Namespace as the first document.
    if let Some((first, workloads)) = manifest.split_once("\n---\n") {
        let resource: Value = serde_yaml::from_str(first)?;
        if resource.get("kind").and_then(Value::as_str) == Some("Namespace") {
            if resource.pointer("/metadata/name").and_then(Value::as_str) != Some(namespace) {
                bail!("Stored application namespace does not match its recorded namespace");
            }
            return Ok(workloads);
        }
    }
    Ok(manifest)
}

fn classify_kubernetes_apply_failure(stage: &str, stderr: &str) -> anyhow::Error {
    let detail = stderr.trim();
    let normalized = detail.to_ascii_lowercase();
    if normalized.contains("conflict")
        && (normalized.contains("field manager")
            || normalized.contains("managedfields")
            || normalized.contains("server-side apply"))
    {
        return anyhow::anyhow!(
            "Kubernetes field ownership conflict during {stage}; DEEPLOi did not force takeover: {detail}"
        );
    }
    anyhow::anyhow!("Kubernetes {stage} failed: {detail}")
}

fn application_failure_state(error: &anyhow::Error) -> Value {
    let detail = error.to_string();
    let normalized = detail.to_ascii_lowercase();
    let code = if error.is::<MissingApplicationNamespace>() {
        "namespace_missing"
    } else if normalized.contains("field ownership conflict") {
        "ownership_conflict"
    } else if normalized.contains("observed-state drift") {
        "observed_drift"
    } else if normalized.contains("validation") {
        "validation_failed"
    } else if normalized.contains("canceled by operator") {
        "canceled"
    } else {
        "apply_failed"
    };
    json!({"status":"blocked","code":code,"detail":detail,"force_conflicts":false})
}

fn build_application_drift_state(desired_state: &Value, observed_document: &Value) -> Value {
    let observed_items = observed_document
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut resources = Vec::new();
    let mut missing = Vec::new();
    let mut ownership_conflicts = Vec::new();
    for desired in desired_state
        .get("resources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|resource| resource.get("kind").and_then(Value::as_str) != Some("Namespace"))
    {
        let kind = desired
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("Unknown");
        let name = desired
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let namespace = desired
            .get("namespace")
            .and_then(Value::as_str)
            .unwrap_or("default");
        let identity = format!("{namespace}/{kind}/{name}");
        let observed = observed_items.iter().find(|item| {
            item.get("kind").and_then(Value::as_str) == Some(kind)
                && item.pointer("/metadata/name").and_then(Value::as_str) == Some(name)
                && item.pointer("/metadata/namespace").and_then(Value::as_str) == Some(namespace)
        });
        let Some(observed) = observed else {
            missing.push(identity.clone());
            resources.push(json!({
                "identity":identity,"kind":kind,"name":name,"namespace":namespace,
                "desired_hash":desired.get("desired_hash"),"present":false,"managed_by_deplj":false
            }));
            continue;
        };
        let managed_by_deplj = observed
            .pointer("/metadata/managedFields")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|field| field.get("manager").and_then(Value::as_str) == Some("deplj"));
        if !managed_by_deplj {
            ownership_conflicts.push(identity.clone());
        }
        resources.push(json!({
            "identity":identity,"kind":kind,"name":name,"namespace":namespace,
            "desired_hash":desired.get("desired_hash"),"present":true,
            "managed_by_deplj":managed_by_deplj,
            "generation":observed.pointer("/metadata/generation").and_then(Value::as_u64),
            "ready_replicas":observed.pointer("/status/readyReplicas").and_then(Value::as_u64),
            "target_replicas":observed.pointer("/spec/replicas").and_then(Value::as_u64),
            "current_replicas":observed.pointer("/status/currentReplicas").and_then(Value::as_u64),
            "desired_replicas":observed.pointer("/status/desiredReplicas").and_then(Value::as_u64)
        }));
    }
    let status = if missing.is_empty() && ownership_conflicts.is_empty() {
        "clear"
    } else {
        "drifted"
    };
    json!({
        "status":status,"field_manager":"deplj","force_conflicts":false,
        "resources":resources,"missing":missing,"ownership_conflicts":ownership_conflicts,
        "observed_at":Utc::now().to_rfc3339()
    })
}

pub(crate) async fn ensure_not_canceled(state: &AppState, job_id: &str) -> Result<()> {
    let canceled: i64 = sqlx::query_scalar("SELECT cancellation_requested FROM jobs WHERE id=?")
        .bind(job_id)
        .fetch_one(&state.db)
        .await?;
    if canceled != 0 {
        bail!("canceled by operator");
    }
    Ok(())
}

async fn run_release_pipeline(state: &AppState, job_id: &str, payload: &Value) -> Result<()> {
    let release_id = payload["release_id"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("release_id missing"))?;
    let ctx = runtime::ReleaseContext::load(state, release_id).await?;
    loop {
        let canceled: i64 =
            sqlx::query_scalar("SELECT cancellation_requested FROM jobs WHERE id=?")
                .bind(job_id)
                .fetch_one(&state.db)
                .await?;
        if canceled != 0 {
            transition_release(
                state,
                release_id,
                ReleaseStatus::Canceled,
                "Canceled by operator",
            )
            .await?;
            bail!("canceled by operator");
        }
        let current: String = sqlx::query_scalar("SELECT status FROM releases WHERE id=?")
            .bind(release_id)
            .fetch_one(&state.db)
            .await?;
        match parse_status(&current)? {
            ReleaseStatus::Queued => {
                transition_release(
                    state,
                    release_id,
                    ReleaseStatus::Fetching,
                    "Fetching the immutable source commit",
                )
                .await?
            }
            ReleaseStatus::Fetching => {
                runtime::fetch_source(state, job_id, &ctx).await?;
                transition_release(
                    state,
                    release_id,
                    ReleaseStatus::Validating,
                    "Source commit fetched and verified",
                )
                .await?;
            }
            ReleaseStatus::Validating => {
                runtime::validate_source(state, job_id, &ctx).await?;
                transition_release(
                    state,
                    release_id,
                    ReleaseStatus::Building,
                    "Source strategy normalized and validated",
                )
                .await?;
            }
            ReleaseStatus::Building => {
                runtime::build(state, job_id, &ctx).await?;
                transition_release(
                    state,
                    release_id,
                    ReleaseStatus::Built,
                    "Immutable image artifacts built",
                )
                .await?;
            }
            ReleaseStatus::Built => {
                transition_release(
                    state,
                    release_id,
                    ReleaseStatus::Staging,
                    "Creating an isolated candidate deployment",
                )
                .await?
            }
            ReleaseStatus::Staging => {
                runtime::stage(state, job_id, &ctx).await?;
                transition_release(
                    state,
                    release_id,
                    ReleaseStatus::Verifying,
                    "Candidate runtime started on leased ports",
                )
                .await?;
            }
            ReleaseStatus::Verifying => {
                runtime::verify(state, job_id, &ctx).await?;
                transition_release(
                    state,
                    release_id,
                    ReleaseStatus::Ready,
                    "Container and HTTP readiness checks passed",
                )
                .await?;
            }
            ReleaseStatus::Ready => {
                let policy = sqlx::query("SELECT e.auto_deploy,e.approval_required,e.required_reviewers,r.trigger_kind FROM environments e JOIN releases r ON r.environment_id=e.id WHERE r.id=?")
                    .bind(release_id).fetch_one(&state.db).await?;
                if policy.get::<&str, _>("trigger_kind") != "environment_promotion"
                    && policy.get::<i64, _>("auto_deploy") != 0
                    && policy.get::<i64, _>("approval_required") == 0
                    && policy.get::<i64, _>("required_reviewers") == 0
                {
                    event(
                        state,
                        job_id,
                        "info",
                        "auto_promote",
                        "Environment policy allows automatic health-gated promotion",
                        json!({}),
                    )
                    .await?;
                    enqueue(
                        state,
                        "release.promote",
                        json!({"release_id":release_id}),
                        &format!("release.promote:{release_id}"),
                    )
                    .await?;
                }
                return Ok(());
            }
            other => bail!("release pipeline cannot resume from {}", other.as_str()),
        }
    }
}

async fn run_promotion(state: &AppState, job_id: &str, payload: &Value) -> Result<()> {
    let release_id = payload["release_id"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("release_id missing"))?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let row = sqlx::query("SELECT environment_id,status,required_reviewers,approval_count,expires_at,approval_expired,approval_rejected,approval_revision FROM docker_review_decisions WHERE release_id=?")
        .bind(release_id).fetch_one(&mut *tx).await?;
    let environment_id: String = row.get("environment_id");
    let current: String = row.get("status");
    if current == "active" {
        tx.commit().await?;
        stop_pending_retired(state, job_id, &environment_id).await?;
        prune_excess_retired(state, job_id, &environment_id).await?;
        return Ok(());
    }
    if current != "ready" && current != "promoting" {
        bail!("release cannot be promoted from {current}");
    }
    if current == "ready" {
        let required: i64 = row.get("required_reviewers");
        let approvals: i64 = row.get("approval_count");
        let expired = row.get::<bool, _>("approval_expired");
        let rejected = row.get::<bool, _>("approval_rejected");
        let revision: i64 = row.get("approval_revision");
        let matches_window = payload["approval_revision"].as_i64().map_or_else(
            || row.get::<Option<i64>, _>("expires_at").is_none() && revision >= 0,
            |queued_revision| queued_revision == revision,
        );
        if rejected
            || (required > 0
                && (payload["manual"] != true
                    || approvals < required
                    || expired
                    || !matches_window))
        {
            tx.commit().await?;
            let reason = if rejected {
                "Promotion was held because the deployment review was rejected"
            } else {
                "Promotion is on hold until the current deployment approval rule is satisfied and promotion is requested"
            };
            event(state, job_id, "info", "approval_required", reason,
                  json!({"required_reviewers":required,"approval_count":approvals,"approval_expired":expired,"approval_rejected":rejected})).await?;
            return Ok(());
        }
        let message = "Promotion checks passed; switching the active deployment";
        transition_release_on(
            &mut tx,
            release_id,
            &current,
            ReleaseStatus::Promoting,
            message,
        )
        .await?;
        tx.commit().await?;
        announce_transition(state, release_id, ReleaseStatus::Promoting, message);
    } else {
        tx.commit().await?;
    }
    let reconciled =
        ingress::reconcile_environment_routes(state, &environment_id, release_id).await?;
    if !reconciled.is_empty() {
        event(
            state,
            job_id,
            "info",
            "routes_reconciled",
            "Nginx UI applied the candidate backends before activation",
            json!({"ingresses": reconciled}),
        )
        .await?;
    }
    let previous_releases = sqlx::query_scalar::<_, String>(
        "SELECT release_id FROM deployments WHERE environment_id=? AND active=1 AND release_id<>?",
    )
    .bind(&environment_id)
    .bind(release_id)
    .fetch_all(&state.db)
    .await?;
    let mut tx = state.db.begin().await?;
    sqlx::query("UPDATE deployments SET active=0, candidate=0, status='retired', updated_at=? WHERE environment_id=? AND active=1")
        .bind(Utc::now().to_rfc3339()).bind(&environment_id).execute(&mut *tx).await?;
    sqlx::query("UPDATE releases SET status='retired', updated_at=? WHERE environment_id=? AND status='active' AND id<>?")
        .bind(Utc::now().to_rfc3339()).bind(&environment_id).bind(release_id).execute(&mut *tx).await?;
    sqlx::query("UPDATE deployments SET active=1, candidate=0, status='active', updated_at=? WHERE release_id=?")
        .bind(Utc::now().to_rfc3339()).bind(release_id).execute(&mut *tx).await?;
    tx.commit().await?;
    transition_release(
        state,
        release_id,
        ReleaseStatus::Active,
        "Candidate is now the active deployment",
    )
    .await?;
    for previous in previous_releases {
        if let Err(error) = runtime::stop_retained(state, job_id, &previous).await {
            event(state, job_id, "warning", "retire_failed", &format!("New deployment is active, but the previous runtime could not be stopped: {error}"), json!({"release_id":previous})).await?;
        }
    }
    stop_pending_retired(state, job_id, &environment_id).await?;
    prune_excess_retired(state, job_id, &environment_id).await?;
    Ok(())
}

async fn stop_pending_retired(state: &AppState, job_id: &str, environment_id: &str) -> Result<()> {
    let pending = sqlx::query_scalar::<_, String>("SELECT release_id FROM deployments WHERE environment_id=? AND active=0 AND status='retired' AND stopped_at IS NULL")
        .bind(environment_id).fetch_all(&state.db).await?;
    for release_id in pending {
        if let Err(error) = runtime::stop_retained(state, job_id, &release_id).await {
            event(state, job_id, "warning", "retire_failed", &format!("Active deployment is unchanged, but a retired runtime could not be stopped: {error}"), json!({"release_id":release_id})).await?;
        }
    }
    Ok(())
}

async fn prune_excess_retired(state: &AppState, job_id: &str, environment_id: &str) -> Result<()> {
    let retention_count: i64 =
        sqlx::query_scalar("SELECT retention_count FROM environments WHERE id=?")
            .bind(environment_id)
            .fetch_one(&state.db)
            .await?;
    let retained_rollbacks = retention_count.saturating_sub(1).max(0);
    let expired = sqlx::query_scalar::<_, String>(
        "SELECT d.release_id FROM deployments d JOIN releases r ON r.id=d.release_id WHERE d.environment_id=? AND d.active=0 AND d.status='retired' ORDER BY r.created_at DESC LIMIT -1 OFFSET ?",
    )
    .bind(environment_id)
    .bind(retained_rollbacks)
    .fetch_all(&state.db)
    .await?;
    for release_id in expired {
        if let Err(error) = runtime::prune_retired(state, job_id, &release_id).await {
            event(
                state,
                job_id,
                "warning",
                "retention_prune_failed",
                &format!("The active deployment is unchanged, but an expired retained release could not be pruned: {error}"),
                json!({"release_id":release_id}),
            )
            .await?;
        }
    }
    Ok(())
}

async fn run_project_cleanup(state: &AppState, job_id: &str, payload: &Value) -> Result<()> {
    let project_id = payload["project_id"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("project_id missing"))?;
    let project = sqlx::query("SELECT repository_id FROM projects WHERE id=?")
        .bind(project_id)
        .fetch_optional(&state.db)
        .await?;
    let Some(project) = project else {
        return Ok(());
    };
    let route_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM routes r JOIN environments e ON e.id=r.environment_id WHERE e.project_id=?")
        .bind(project_id).fetch_one(&state.db).await?;
    if route_count != 0 {
        bail!(
            "project still owns managed routes; remove them through a verified Nginx UI reconciliation before cleanup"
        );
    }
    let releases = sqlx::query_as::<_, (String, bool)>(
        "SELECT r.id,EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=r.environment_id)
         FROM releases r WHERE r.project_id=? ORDER BY r.created_at DESC",
    )
    .bind(project_id)
    .fetch_all(&state.db)
    .await?;
    for (release_id, preview) in &releases {
        if *preview {
            runtime::remove_preview_release(state, job_id, release_id).await?;
        } else {
            runtime::cleanup_failed(state, job_id, release_id).await?;
        }
    }
    let repository_id: Option<String> = project.get("repository_id");
    let mut tx = state.db.begin().await?;
    sqlx::query("DELETE FROM port_leases WHERE deployment_id IN (SELECT d.id FROM deployments d JOIN branch_previews b ON b.environment_id=d.environment_id WHERE b.project_id=?)")
        .bind(project_id).execute(&mut *tx).await?;
    sqlx::query(
        "DELETE FROM deployments WHERE release_id IN (SELECT id FROM releases WHERE project_id=?)",
    )
    .bind(project_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM releases WHERE project_id=?")
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM environment_secret_links WHERE environment_id IN (SELECT id FROM environments WHERE project_id=?)",
    )
    .bind(project_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM deployment_variable_links WHERE project_id=?")
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM secrets WHERE (scope_type IN ('project','project_variable') AND scope_id=?) OR (scope_type='environment_variable' AND scope_id IN (SELECT id FROM environments WHERE project_id=?))")
        .bind(project_id)
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM projects WHERE id=?")
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    if let Some(repository_id) = repository_id {
        sqlx::query("DELETE FROM repositories WHERE id=? AND NOT EXISTS (SELECT 1 FROM projects WHERE repository_id=?)")
            .bind(&repository_id).bind(&repository_id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    event(
        state,
        job_id,
        "info",
        "project_removed",
        "Removed owned project runtime resources and control-plane records",
        json!({"project_id":project_id}),
    )
    .await?;
    Ok(())
}

async fn run_rollback(state: &AppState, job_id: &str, payload: &Value) -> Result<()> {
    let release_id = payload["release_id"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("release_id missing"))?;
    let environment_id: String =
        sqlx::query_scalar("SELECT r.environment_id FROM releases r JOIN deployments d ON d.release_id=r.id
            WHERE r.id=? AND (r.status IN ('retired','rolled_back') OR (r.status='active' AND d.active=1))")
            .bind(release_id)
            .fetch_one(&state.db)
            .await?;
    let ctx = runtime::start_retained(state, job_id, release_id).await?;
    runtime::verify(state, job_id, &ctx).await?;
    let reconciled =
        ingress::reconcile_environment_routes(state, &environment_id, release_id).await?;
    if !reconciled.is_empty() {
        event(
            state,
            job_id,
            "info",
            "rollback_routes_reconciled",
            "Nginx UI restored the retained backends before rollback activation",
            json!({"ingresses": reconciled}),
        )
        .await?;
    }
    let previous_releases = sqlx::query_scalar::<_, String>(
        "SELECT release_id FROM deployments WHERE environment_id=? AND active=1 AND release_id<>?",
    )
    .bind(&environment_id)
    .bind(release_id)
    .fetch_all(&state.db)
    .await?;
    let mut tx = state.db.begin().await?;
    sqlx::query("UPDATE deployments SET active=0, status='retired', updated_at=? WHERE environment_id=? AND active=1")
        .bind(Utc::now().to_rfc3339()).bind(&environment_id).execute(&mut *tx).await?;
    sqlx::query("UPDATE deployments SET active=1, candidate=0, status='active', updated_at=? WHERE release_id=?")
        .bind(Utc::now().to_rfc3339()).bind(release_id).execute(&mut *tx).await?;
    sqlx::query("UPDATE releases SET status='retired', updated_at=? WHERE environment_id=? AND status='active' AND id<>?")
        .bind(Utc::now().to_rfc3339()).bind(&environment_id).bind(release_id).execute(&mut *tx).await?;
    sqlx::query("UPDATE releases SET status='active', updated_at=? WHERE id=?")
        .bind(Utc::now().to_rfc3339())
        .bind(release_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    event(
        state,
        job_id,
        "warning",
        "rolled_back",
        "Traffic returned to retained release",
        json!({"release_id": release_id}),
    )
    .await?;
    for previous in previous_releases {
        if let Err(error) = runtime::stop_retained(state, job_id, &previous).await {
            event(
                state,
                job_id,
                "warning",
                "rollback_retire_failed",
                &format!(
                    "Rollback is active, but the replaced runtime could not be stopped: {error}"
                ),
                json!({"release_id":previous}),
            )
            .await?;
        }
    }
    Ok(())
}

async fn transition_release(
    state: &AppState,
    release_id: &str,
    next: ReleaseStatus,
    message: &str,
) -> Result<()> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let current: String = sqlx::query_scalar("SELECT status FROM releases WHERE id=?")
        .bind(release_id)
        .fetch_one(&mut *tx)
        .await?;
    transition_release_on(&mut tx, release_id, &current, next, message).await?;
    tx.commit().await?;
    announce_transition(state, release_id, next, message);
    Ok(())
}

async fn transition_release_on(
    connection: &mut sqlx::SqliteConnection,
    release_id: &str,
    current: &str,
    next: ReleaseStatus,
    message: &str,
) -> Result<()> {
    let current_status = parse_status(current)?;
    if !current_status.can_transition_to(next) {
        bail!("illegal release transition {current} -> {}", next.as_str());
    }
    let now = Utc::now().to_rfc3339();
    sqlx::query("INSERT INTO release_events(release_id, from_status, to_status, message, created_at) VALUES (?, ?, ?, ?, ?)")
        .bind(release_id).bind(current).bind(next.as_str()).bind(message).bind(&now).execute(&mut *connection).await?;
    sqlx::query("UPDATE releases SET status=?, updated_at=?, started_at=COALESCE(started_at, ?), finished_at=CASE WHEN ? IN ('active','failed','canceled','retired') THEN ? ELSE finished_at END WHERE id=?")
        .bind(next.as_str()).bind(&now).bind(&now).bind(next.as_str()).bind(&now).bind(release_id).execute(&mut *connection).await?;
    if next == ReleaseStatus::Staging {
        let environment_id: String =
            sqlx::query_scalar("SELECT environment_id FROM releases WHERE id=?")
                .bind(release_id)
                .fetch_one(&mut *connection)
                .await?;
        sqlx::query("INSERT INTO deployments(id, release_id, environment_id, engine, runtime_name, status, created_at, updated_at) VALUES (?, ?, ?, 'docker', ?, 'staging', ?, ?) ON CONFLICT(runtime_name) DO NOTHING")
            .bind(Uuid::now_v7().to_string()).bind(release_id).bind(environment_id).bind(format!("deplj-{}", release_runtime_key(release_id))).bind(&now).bind(&now).execute(&mut *connection).await?;
    }
    Ok(())
}

fn announce_transition(state: &AppState, release_id: &str, next: ReleaseStatus, message: &str) {
    let _ = state.events.send(json!({"kind":"release.transition","release_id":release_id,"status":next.as_str(),"message":message}).to_string());
}

fn parse_status(value: &str) -> Result<ReleaseStatus> {
    serde_json::from_str(&format!("\"{value}\"")).map_err(Into::into)
}

pub async fn event(
    state: &AppState,
    job_id: &str,
    level: &str,
    kind: &str,
    message: &str,
    metadata: Value,
) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    sqlx::query("INSERT INTO job_events(job_id, level, event_type, message, metadata_json, created_at) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(job_id).bind(level).bind(kind).bind(message).bind(metadata.to_string()).bind(&now).execute(&state.db).await?;
    let _ = state.events.send(json!({"kind":"job.event","job_id":job_id,"level":level,"event_type":kind,"message":message,"created_at":now}).to_string());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn deployment_freeze_matches_promotions_and_namespace_applies_only_until_expiry() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!().run(&db).await.unwrap();
        sqlx::raw_sql(r#"
            INSERT INTO projects(id,slug,name,created_at,updated_at) VALUES ('source','studio','Studio','now','now');
            INSERT INTO clusters(id,name,provider,created_at,updated_at) VALUES ('cluster','Cluster','kubernetes','now','now');
            INSERT INTO environments(id,project_id,name,slug,branch_pattern,runtime_engine,cluster_id,kubernetes_namespace,freeze_reason,created_at,updated_at)
                VALUES ('env','source','Production','prod','main','kubernetes','cluster','prod','Maintenance','now','now');
            INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at)
                VALUES ('release','source','env','a','main','owner','manual','ready',1,'{}','now','now');
            INSERT INTO jobs(id,job_type,payload_json,idempotency_key,created_at,updated_at)
                VALUES ('promote','release.promote','{"release_id":"release"}','promote','now','now'),
                       ('build','release.pipeline','{"release_id":"release"}','build','now','now'),
                       ('apply','cluster.application.apply','{"application_id":"app"}','apply','now','now');
            INSERT INTO kubernetes_applications(id,cluster_id,application,namespace,manifest_yaml,manifest_hash,job_id,created_at,updated_at)
                VALUES ('app','cluster','studio','prod','','hash','apply','now','now');
        "#).execute(&db).await.unwrap();
        let held: Vec<String> =
            sqlx::query_scalar("SELECT id FROM frozen_deployment_jobs ORDER BY id")
                .fetch_all(&db)
                .await
                .unwrap();
        assert_eq!(held, ["apply", "promote"]);
        sqlx::query("UPDATE environments SET freeze_until=unixepoch() WHERE id='env'")
            .execute(&db)
            .await
            .unwrap();
        let held: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM frozen_deployment_jobs")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(held, 0);
    }

    #[test]
    fn queued_legacy_plans_keep_namespaced_resources_without_reapplying_the_namespace() {
        let workload = "apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: app\n  namespace: studio-prod\n";
        let legacy = format!(
            "apiVersion: v1\nkind: Namespace\nmetadata:\n  name: studio-prod\n---\n{workload}"
        );
        assert_eq!(
            application_workload_yaml(&legacy, "studio-prod").unwrap(),
            workload
        );
        assert!(application_workload_yaml(&legacy, "other-prod").is_err());
        assert_eq!(
            application_workload_yaml(workload, "studio-prod").unwrap(),
            workload
        );
    }

    #[test]
    fn application_drift_tracks_hpa_hash_and_field_ownership() {
        let desired = json!({"resources":[
            {"kind":"Deployment","name":"studio-web","namespace":"studio-prod","desired_hash":"deploy-hash"},
            {"kind":"HorizontalPodAutoscaler","name":"studio-web","namespace":"studio-prod","desired_hash":"hpa-hash"}
        ]});
        let observed = json!({"items":[
            {"kind":"Deployment","metadata":{"name":"studio-web","namespace":"studio-prod","generation":4,"managedFields":[{"manager":"deplj"}]}},
            {"kind":"HorizontalPodAutoscaler","metadata":{"name":"studio-web","namespace":"studio-prod","generation":2,"managedFields":[{"manager":"deplj"}]},"status":{"currentReplicas":3,"desiredReplicas":5}}
        ]});
        let state = build_application_drift_state(&desired, &observed);
        assert_eq!(state["status"], json!("clear"));
        assert_eq!(state["resources"][1]["desired_hash"], json!("hpa-hash"));
        assert_eq!(state["resources"][1]["current_replicas"], json!(3));
        assert_eq!(state["resources"][1]["desired_replicas"], json!(5));
    }

    #[test]
    fn application_drift_preserves_independent_workload_rollout_counts() {
        let desired = json!({"resources":[
            {"kind":"Deployment","name":"app1-web","namespace":"shared","desired_hash":"app1-web-hash"},
            {"kind":"Deployment","name":"app1-worker","namespace":"shared","desired_hash":"app1-worker-hash"},
            {"kind":"Deployment","name":"app2-web","namespace":"shared","desired_hash":"app2-web-hash"}
        ]});
        let observed = json!({"items":[
            {"kind":"Deployment","metadata":{"name":"app1-web","namespace":"shared","managedFields":[{"manager":"deplj"}]},"spec":{"replicas":2},"status":{"readyReplicas":2}},
            {"kind":"Deployment","metadata":{"name":"app1-worker","namespace":"shared","managedFields":[{"manager":"deplj"}]},"spec":{"replicas":1},"status":{"readyReplicas":1}},
            {"kind":"Deployment","metadata":{"name":"app2-web","namespace":"shared","managedFields":[{"manager":"deplj"}]},"spec":{"replicas":3},"status":{"readyReplicas":2}}
        ]});
        let state = build_application_drift_state(&desired, &observed);
        assert_eq!(state["status"], json!("clear"));
        let resources = state["resources"].as_array().unwrap();
        let counts = resources
            .iter()
            .map(|resource| {
                (
                    resource["name"].as_str().unwrap(),
                    resource["ready_replicas"].as_u64().unwrap(),
                    resource["target_replicas"].as_u64().unwrap(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            counts,
            vec![
                ("app1-web", 2, 2),
                ("app1-worker", 1, 1),
                ("app2-web", 2, 3)
            ]
        );
    }

    #[test]
    fn application_drift_reports_missing_and_foreign_resources() {
        let desired = json!({"resources":[
            {"kind":"Deployment","name":"studio-web","namespace":"studio-prod","desired_hash":"deploy-hash"},
            {"kind":"HorizontalPodAutoscaler","name":"studio-web","namespace":"studio-prod","desired_hash":"hpa-hash"}
        ]});
        let observed = json!({"items":[
            {"kind":"Deployment","metadata":{"name":"studio-web","namespace":"studio-prod","managedFields":[{"manager":"another-controller"}]}}
        ]});
        let state = build_application_drift_state(&desired, &observed);
        assert_eq!(state["status"], json!("drifted"));
        assert_eq!(state["missing"].as_array().map(Vec::len), Some(1));
        assert_eq!(
            state["ownership_conflicts"].as_array().map(Vec::len),
            Some(1)
        );
    }

    #[test]
    fn server_side_conflicts_are_classified_without_force_takeover() {
        let error = classify_kubernetes_apply_failure(
            "server-side apply",
            "Apply failed with 1 conflict: conflict with field manager another-controller",
        );
        assert!(error.to_string().contains("field ownership conflict"));
        let state = application_failure_state(&error);
        assert_eq!(state["code"], json!("ownership_conflict"));
        assert_eq!(state["force_conflicts"], json!(false));
    }
}
