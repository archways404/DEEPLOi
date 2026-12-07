use std::{collections::BTreeMap, path::Path, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use serde_json::{Value, json};
use sqlx::{FromRow, Row, SqliteConnection};
use uuid::Uuid;

use crate::{
    AppState, adapters::run_safe, application_manifest, jobs, kubernetes_variables, runtime,
};

pub(crate) const JOB_TYPE: &str = "cluster.application.prepare";
const MANIFEST_PATH: &str = "deplj.yaml";
const MAX_MANIFEST_BYTES: usize = 128 * 1024;

#[derive(FromRow)]
pub(crate) struct BranchSource {
    pub environment_id: String,
    pub branch: String,
    pub cluster_id: String,
    pub namespace: String,
    pub application: String,
    pub clone_url: String,
    pub integration_id: Option<String>,
}

pub(crate) async fn current_source(
    connection: &mut SqliteConnection,
    environment_id: &str,
) -> Result<Option<BranchSource>> {
    Ok(sqlx::query_as(
        "SELECT e.id environment_id,e.branch_pattern branch,e.cluster_id,e.kubernetes_namespace namespace,
                p.slug application,r.clone_url,r.integration_id
         FROM environments e JOIN projects p ON p.id=e.project_id JOIN repositories r ON r.id=p.repository_id
         WHERE e.id=? AND e.runtime_engine='kubernetes' AND p.status!='pending_deletion' AND r.provider='github'",
    )
    .bind(environment_id)
    .fetch_optional(connection)
    .await?)
}

pub(crate) async fn queue(
    connection: &mut SqliteConnection,
    source: BranchSource,
    requested_sha: Option<&str>,
) -> Result<(String, String, bool)> {
    if let Some(sha) = requested_sha
        && let Some(existing) = sqlx::query(
            "SELECT id,job_id FROM kubernetes_branch_reviews
             WHERE environment_id=? AND branch=? AND cluster_id=? AND namespace=? AND application=? AND clone_url=? AND requested_sha=?",
        )
        .bind(&source.environment_id)
        .bind(&source.branch)
        .bind(&source.cluster_id)
        .bind(&source.namespace)
        .bind(&source.application)
        .bind(&source.clone_url)
        .bind(sha)
        .fetch_optional(&mut *connection)
        .await?
    {
        return Ok((existing.get("id"), existing.get("job_id"), false));
    }
    let id = Uuid::now_v7().to_string();
    let job_id = jobs::enqueue_on(
        connection,
        JOB_TYPE,
        json!({"review_id":id}),
        &format!("{JOB_TYPE}:{id}"),
    )
    .await?;
    sqlx::query(
        "INSERT INTO kubernetes_branch_reviews
         (id,environment_id,branch,cluster_id,namespace,application,clone_url,integration_id,requested_sha,job_id,created_at)
         VALUES (?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(source.environment_id)
    .bind(source.branch)
    .bind(source.cluster_id)
    .bind(source.namespace)
    .bind(source.application)
    .bind(source.clone_url)
    .bind(source.integration_id)
    .bind(requested_sha)
    .bind(&job_id)
    .bind(Utc::now().to_rfc3339())
    .execute(connection)
    .await?;
    Ok((id, job_id, true))
}

pub(crate) async fn prepare(state: &AppState, job_id: &str, payload: &Value) -> Result<()> {
    jobs::ensure_not_canceled(state, job_id).await?;
    let review_id = payload["review_id"]
        .as_str()
        .context("Missing branch review ID")?;
    let row = sqlx::query(
        "SELECT environment_id,branch,cluster_id,namespace,application,clone_url,integration_id,requested_sha
         FROM kubernetes_branch_reviews WHERE id=? AND job_id=? AND resolved_sha IS NULL",
    )
    .bind(review_id)
    .bind(job_id)
    .fetch_optional(&state.db)
    .await?;
    let Some(row) = row else {
        return Ok(());
    };
    let source = BranchSource::from_row(&row)?;
    let requested_sha = row.get::<Option<String>, _>("requested_sha");
    let (mut environment, _redactions) = runtime::git_auth_for_integration(
        state,
        source.integration_id.as_deref(),
        &source.clone_url,
    )
    .await?;
    environment.insert("GIT_TERMINAL_PROMPT".into(), "0".into());
    let workspace = tempfile::tempdir_in(&state.config.data_dir)?;
    let (sha, mut manifest) = read_manifest(
        workspace.path(),
        &environment,
        &source,
        requested_sha.as_deref(),
    )
    .await?;
    jobs::ensure_not_canceled(state, job_id).await?;
    let preview_sha = sqlx::query_scalar::<_, String>(
        "SELECT preview_sha FROM branch_previews WHERE environment_id=? AND pull_request_number IS NOT NULL",
    ).bind(&source.environment_id).fetch_optional(&state.db).await?;
    if let Some(expected) = &preview_sha {
        ensure!(
            expected == &sha,
            "A newer pull request revision is available"
        );
        let mut document: serde_yaml::Value =
            serde_yaml::from_str(&manifest).context("Invalid deplj.yaml in pull request")?;
        let metadata = document
            .get_mut("metadata")
            .and_then(serde_yaml::Value::as_mapping_mut)
            .context("The PR manifest must define application metadata")?;
        metadata.insert("namespace".into(), source.namespace.clone().into());
        manifest = serde_yaml::to_string(&document)?;
    }
    let plan = application_manifest::parse_and_plan(&manifest).map_err(|_| {
        anyhow::anyhow!("deplj.yaml is invalid. Open the manifest planner to validate your file.")
    })?;
    ensure!(
        plan.application == source.application && plan.namespace == source.namespace,
        "deplj.yaml must name application {} in namespace {}",
        source.application,
        source.namespace
    );
    if preview_sha.is_some() {
        let input: application_manifest::ApplicationManifest = serde_yaml::from_str(&manifest)?;
        ensure!(
            input.spec.services.iter().all(|service| {
                service.ports.iter().all(|port| !port.public)
                    && service
                        .storage
                        .as_ref()
                        .and_then(|storage| storage.storage_class.as_deref())
                        .is_none_or(|class| class == "local-path")
            }),
            "Pull request previews require internal ports and local-path storage"
        );
    }
    ensure!(
        plan.production_ready,
        "Pin every image in deplj.yaml by SHA-256 digest"
    );
    let mut transaction = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let defaults = kubernetes_variables::resolve(
        &mut transaction,
        Some(&source.environment_id),
        Some(&source.branch),
    )
    .await?;
    sqlx::query("UPDATE kubernetes_branch_reviews SET resolved_sha=?,manifest_yaml=?,scoped_variables_json=? WHERE id=? AND job_id=? AND resolved_sha IS NULL")
        .bind(sha).bind(manifest).bind(serde_json::to_string(&defaults)?)
        .bind(review_id).bind(job_id).execute(&mut *transaction).await?;
    transaction.commit().await?;
    Ok(())
}

async fn read_manifest(
    workspace: &Path,
    environment: &BTreeMap<String, String>,
    source: &BranchSource,
    requested_sha: Option<&str>,
) -> Result<(String, String)> {
    let branch = source
        .branch
        .strip_prefix("refs/heads/")
        .unwrap_or(&source.branch);
    let branch_ref = format!("refs/heads/{branch}");
    git(
        workspace,
        environment,
        &["check-ref-format", &branch_ref],
        "Invalid environment branch name",
    )
    .await?;
    git(
        workspace,
        environment,
        &["init", "--bare", "--quiet"],
        "Could not initialize the Git review",
    )
    .await?;
    let requested_ref = requested_sha.unwrap_or(&branch_ref);
    git(workspace, environment, &[
        "-c", "http.followRedirects=false", "fetch", "--quiet", "--depth=1",
        "--no-tags", "--no-recurse-submodules", "--", &source.clone_url, requested_ref,
    ], "Could not fetch the configured branch or commit. Check the repository and GitHub credentials.").await?;
    let sha = git(
        workspace,
        environment,
        &["rev-parse", "--verify", "FETCH_HEAD^{commit}"],
        "Could not resolve a commit",
    )
    .await?;
    let sha = sha.trim().to_owned();
    if let Some(expected) = requested_sha {
        ensure!(
            sha == expected,
            "Fetched commit does not match the webhook SHA"
        );
    }
    let entry = git(
        workspace,
        environment,
        &["ls-tree", &sha, "--", MANIFEST_PATH],
        "Could not inspect the commit tree",
    )
    .await?;
    ensure!(
        entry.starts_with("100644 blob ") || entry.starts_with("100755 blob "),
        "Add a regular deplj.yaml file at the repository root"
    );
    let object = format!("{sha}:{MANIFEST_PATH}");
    let size = git(
        workspace,
        environment,
        &["cat-file", "-s", &object],
        "Could not read the manifest size",
    )
    .await?;
    ensure!(
        size.trim().parse::<usize>()? <= MAX_MANIFEST_BYTES,
        "deplj.yaml exceeds 128 KiB"
    );
    let manifest = git(
        workspace,
        environment,
        &["cat-file", "blob", &object],
        "Could not read deplj.yaml from the commit",
    )
    .await?;
    ensure!(
        !manifest.contains('\u{fffd}'),
        "deplj.yaml must be valid UTF-8"
    );
    Ok((sha, manifest))
}

async fn git(
    workspace: &Path,
    environment: &BTreeMap<String, String>,
    args: &[&str],
    failure: &str,
) -> Result<String> {
    let args: Vec<String> = args.iter().map(|argument| (*argument).into()).collect();
    let result = run_safe(
        "git",
        &args,
        workspace,
        environment,
        Duration::from_secs(60),
    )
    .await;
    match result {
        Ok(output) if output.success => Ok(output.stdout),
        _ => bail!("{failure}"),
    }
}
