use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::Utc;
use regex::Regex;
use serde_json::json;
use sqlx::Row;
use tokio::fs;
use uuid::Uuid;

use crate::{
    AppState,
    adapters::run_safe,
    domain::{SourceStrategy, release_runtime_key},
    jobs::{ensure_not_canceled, event},
    security::redact,
};

#[derive(Clone)]
pub struct ReleaseContext {
    pub release_id: String,
    pub commit_sha: String,
    pub project_slug: String,
    pub clone_url: String,
    pub integration_id: Option<String>,
    pub strategy: SourceStrategy,
    pub health_path: String,
    pub readiness_timeout: u64,
    pub resource_limits: serde_json::Value,
    pub workspace: PathBuf,
    pub source_dir: PathBuf,
    pub image_tag: String,
    pub docker_context: Option<String>,
    pub host_address: String,
    pub bind_address: String,
}

impl ReleaseContext {
    pub async fn load(state: &AppState, release_id: &str) -> Result<Self> {
        let row = sqlx::query(
            "SELECT r.commit_sha,p.slug,r.config_snapshot_json,repo.clone_url,repo.integration_id,e.health_path,e.readiness_timeout_seconds,e.resource_limits_json,d.context_name,d.advertised_address,d.bind_address FROM releases r JOIN projects p ON p.id=r.project_id JOIN repositories repo ON repo.id=p.repository_id JOIN environments e ON e.id=r.environment_id LEFT JOIN docker_destinations d ON d.id=r.docker_destination_id WHERE r.id=?",
        )
        .bind(release_id)
        .fetch_one(&state.db)
        .await?;
        let commit_sha: String = row.get("commit_sha");
        let project_slug: String = row.get("slug");
        let strategy: SourceStrategy = serde_json::from_str(row.get("config_snapshot_json"))?;
        let workspace = state.config.data_dir.join("workspaces").join(release_id);
        let source_dir = workspace.join("source");
        let image_tag = format!(
            "deplj/{project_slug}:{}-{}",
            &commit_sha[..12],
            release_runtime_key(release_id)
        );
        let docker_context: Option<String> = row.get("context_name");
        let host_address = match row.get::<Option<String>, _>("advertised_address") {
            Some(address) => address,
            None => state.effective_host_address().await,
        };
        let bind_address = row
            .get::<Option<String>, _>("bind_address")
            .unwrap_or_else(|| state.config.docker_bind_address.clone());
        Ok(Self {
            release_id: release_id.to_owned(),
            commit_sha,
            project_slug,
            clone_url: row.get("clone_url"),
            integration_id: row.get("integration_id"),
            strategy,
            health_path: row.get("health_path"),
            readiness_timeout: row.get::<i64, _>("readiness_timeout_seconds").max(1) as u64,
            resource_limits: serde_json::from_str(row.get("resource_limits_json"))?,
            workspace,
            source_dir,
            image_tag,
            docker_context,
            host_address,
            bind_address,
        })
    }

    fn docker_env(&self) -> BTreeMap<String, String> {
        self.docker_context
            .as_ref()
            .map(|context| BTreeMap::from([("DOCKER_CONTEXT".into(), context.clone())]))
            .unwrap_or_default()
    }

    fn docker_env_with(&self, base: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        let mut env = base.clone();
        if let Some(context) = &self.docker_context {
            env.insert("DOCKER_CONTEXT".into(), context.clone());
        }
        env
    }
}

pub async fn fetch_source(state: &AppState, job_id: &str, ctx: &ReleaseContext) -> Result<()> {
    fs::create_dir_all(&ctx.workspace).await?;
    if matches!(ctx.strategy, SourceStrategy::Image { .. }) {
        fs::create_dir_all(&ctx.source_dir).await?;
        event(
            state,
            job_id,
            "info",
            "image_source_resolved",
            "Immutable OCI image reference accepted",
            json!({}),
        )
        .await?;
        return Ok(());
    }
    let (env, redactions) =
        git_auth_for_integration(state, ctx.integration_id.as_deref(), &ctx.clone_url).await?;
    if ctx.source_dir.join(".git").exists() {
        run_checked(
            state,
            job_id,
            "git",
            &["fetch".into(), "--all".into(), "--prune".into()],
            &ctx.source_dir,
            &env,
            &redactions,
            Duration::from_secs(300),
        )
        .await?;
    } else {
        run_checked(
            state,
            job_id,
            "git",
            &[
                "clone".into(),
                "--no-checkout".into(),
                "--filter=blob:none".into(),
                ctx.clone_url.clone(),
                ctx.source_dir.to_string_lossy().into_owned(),
            ],
            &ctx.workspace,
            &env,
            &redactions,
            Duration::from_secs(600),
        )
        .await?;
    }
    run_checked(
        state,
        job_id,
        "git",
        &[
            "checkout".into(),
            "--detach".into(),
            "--force".into(),
            ctx.commit_sha.clone(),
        ],
        &ctx.source_dir,
        &env,
        &redactions,
        Duration::from_secs(120),
    )
    .await?;
    let output = run_checked(
        state,
        job_id,
        "git",
        &["rev-parse".into(), "HEAD".into()],
        &ctx.source_dir,
        &env,
        &redactions,
        Duration::from_secs(30),
    )
    .await?;
    if output.trim() != ctx.commit_sha {
        bail!("checked-out commit does not match the immutable release SHA");
    }
    Ok(())
}

pub(crate) async fn git_auth_for_integration(
    state: &AppState,
    integration_id: Option<&str>,
    clone_url: &str,
) -> Result<(BTreeMap<String, String>, Vec<String>)> {
    let Some(integration_id) = integration_id else {
        return Ok((BTreeMap::new(), Vec::new()));
    };
    if let Some(app) = crate::api::github_app::load(state, integration_id).await? {
        ensure!(
            app.matches_clone_url(clone_url),
            "GitHub App is scoped to a different repository"
        );
        return Ok(github_git_auth(app.token(state).await?.as_str()));
    }
    if let Some(token) = crate::api::github_oauth::access_token(state, integration_id).await? {
        return Ok(github_git_auth(
            std::str::from_utf8(&token).context("GitHub credential is not UTF-8")?,
        ));
    }
    Ok((BTreeMap::new(), Vec::new()))
}

fn github_git_auth(token: &str) -> (BTreeMap<String, String>, Vec<String>) {
    let encoded = STANDARD.encode(format!("x-access-token:{token}"));
    let header = format!("Authorization: Basic {encoded}");
    (
        BTreeMap::from([
            ("GIT_CONFIG_COUNT".into(), "1".into()),
            (
                "GIT_CONFIG_KEY_0".into(),
                "http.https://github.com/.extraHeader".into(),
            ),
            ("GIT_CONFIG_VALUE_0".into(), header.clone()),
            ("GIT_TERMINAL_PROMPT".into(), "0".into()),
        ]),
        vec![token.to_owned(), encoded, header],
    )
}

pub async fn validate_source(state: &AppState, job_id: &str, ctx: &ReleaseContext) -> Result<()> {
    ctx.strategy.validate()?;
    match &ctx.strategy {
        SourceStrategy::Image { .. } => {}
        SourceStrategy::Dockerfile {
            context,
            dockerfile,
            ..
        } => {
            require_inside(&ctx.source_dir, context)?;
            let file = require_inside(&ctx.source_dir, dockerfile)?;
            if !file.is_file() {
                bail!("Dockerfile does not exist at {}", file.display());
            }
        }
        SourceStrategy::Compose {
            file,
            build_services,
            ..
        } => {
            let file = require_inside(&ctx.source_dir, file)?;
            if !file.is_file() {
                bail!("Compose file does not exist at {}", file.display());
            }
            let output = run_safe(
                "docker",
                &[
                    "compose".into(),
                    "-f".into(),
                    file.to_string_lossy().into_owned(),
                    "config".into(),
                    "--no-env-resolution".into(),
                    "--no-path-resolution".into(),
                    "--format".into(),
                    "json".into(),
                ],
                &ctx.source_dir,
                &ctx.docker_env(),
                Duration::from_secs(120),
            )
            .await?;
            if !output.success {
                bail!("Compose validation failed: {}", bounded(&output.stderr));
            }
            let model: serde_json::Value =
                serde_json::from_str(&output.stdout).context("Compose returned invalid JSON")?;
            validate_compose_model(&model)?;
            validate_compose_images(&model, build_services)?;
            let service_names = model
                .get("services")
                .and_then(serde_json::Value::as_object)
                .expect("validated Compose services")
                .keys()
                .cloned()
                .collect::<Vec<_>>();
            fs::write(
                ctx.workspace.join("compose.services.json"),
                serde_json::to_vec(&service_names)?,
            )
            .await?;
            event(
                state,
                job_id,
                "info",
                "compose_validated",
                "Compose model passed host-isolation policy",
                json!({}),
            )
            .await?;
        }
        SourceStrategy::Command { .. } => {
            let definition = ctx
                .strategy
                .render_command_dockerfile()
                .context("command strategy expected")?;
            let generated = ctx.workspace.join("generated");
            fs::create_dir_all(&generated).await?;
            fs::write(generated.join("Dockerfile"), definition).await?;
        }
    }
    Ok(())
}

fn validate_compose_model(model: &serde_json::Value) -> Result<()> {
    let services = model
        .get("services")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| anyhow::anyhow!("Compose model has no services"))?;
    let service_name_pattern =
        Regex::new(r"^[a-zA-Z0-9][a-zA-Z0-9_.-]*$").expect("service-name regex");
    for (name, service) in services {
        if !service_name_pattern.is_match(name) {
            bail!("Compose service name {name} cannot be rendered safely");
        }
        if service
            .get("privileged")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        {
            bail!("Compose service {name} requests privileged mode");
        }
        for key in [
            "cap_add",
            "devices",
            "device_cgroup_rules",
            "container_name",
            "env_file",
            "security_opt",
            "gpus",
            "runtime",
            "provider",
            "use_api_socket",
            "configs",
            "secrets",
            "deploy",
            "scale",
            "volumes_from",
            "cgroup_parent",
            "storage_opt",
            "shm_size",
            "tmpfs",
            "oom_kill_disable",
        ] {
            if service.get(key).is_some_and(value_is_present) {
                bail!("Compose service {name} uses forbidden field {key}");
            }
        }
        for key in ["pid", "ipc", "network_mode", "userns_mode", "cgroup"] {
            if service
                .get(key)
                .and_then(serde_json::Value::as_str)
                .is_some_and(|value| value.eq_ignore_ascii_case("host"))
            {
                bail!("Compose service {name} joins the host {key} namespace");
            }
        }
        if service.get("ports").is_some_and(value_is_present) {
            bail!(
                "Compose service {name} publishes ports directly; configure routed services in DEEPLOi instead"
            );
        }
        if let Some(volumes) = service.get("volumes").and_then(serde_json::Value::as_array) {
            for volume in volumes {
                let mount_type = volume
                    .get("type")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("volume");
                if mount_type == "bind" {
                    bail!("Compose service {name} uses a host bind mount");
                }
            }
        }
        if let Some(build) = service.get("build").and_then(serde_json::Value::as_object)
            && (build.get("entitlements").is_some_and(value_is_present)
                || build.get("ssh").is_some_and(value_is_present)
                || build.get("privileged").and_then(serde_json::Value::as_bool) == Some(true)
                || build
                    .get("network")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|value| value.eq_ignore_ascii_case("host")))
        {
            bail!("Compose service {name} requests unsafe build privileges");
        }
    }
    for section in ["volumes", "networks"] {
        if let Some(resources) = model.get(section).and_then(serde_json::Value::as_object) {
            for (name, resource) in resources {
                if resource
                    .get("external")
                    .and_then(serde_json::Value::as_bool)
                    == Some(true)
                {
                    bail!("Compose {section} resource {name} is external");
                }
                if resource.get("driver_opts").is_some_and(value_is_present) {
                    bail!("Compose {section} resource {name} uses forbidden driver options");
                }
                if let Some(driver) = resource.get("driver").and_then(serde_json::Value::as_str)
                    && !driver.is_empty()
                    && !matches!(
                        (section, driver),
                        ("volumes", "local") | ("networks", "bridge")
                    )
                {
                    bail!("Compose {section} resource {name} uses unsupported driver {driver}");
                }
            }
        }
    }
    for section in ["configs", "secrets"] {
        if model.get(section).is_some_and(value_is_present) {
            bail!("Compose {section} are forbidden; use DEEPLOi-managed encrypted secret bindings");
        }
    }
    Ok(())
}

fn validate_compose_images(model: &serde_json::Value, build_services: &[String]) -> Result<()> {
    let services = model
        .get("services")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| anyhow::anyhow!("Compose model has no services"))?;
    for selected in build_services {
        let service = services.get(selected).ok_or_else(|| {
            anyhow::anyhow!("selected Compose build service {selected} is absent")
        })?;
        if service.get("build").is_none() {
            bail!("selected Compose service {selected} has no build definition");
        }
    }
    for (name, service) in services {
        if build_services.contains(name) {
            continue;
        }
        if service.get("build").is_some_and(value_is_present) {
            bail!("Compose service {name} has an unselected build definition");
        }
        let image = service
            .get("image")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("Compose service {name} needs a digest-pinned image"))?;
        let digest = image.split_once("@sha256:").map(|(_, digest)| digest);
        if !digest.is_some_and(|digest| {
            digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
        }) {
            bail!("Compose service {name} image must be pinned by sha256 digest");
        }
    }
    Ok(())
}

fn value_is_present(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(value) => *value,
        serde_json::Value::Array(values) => !values.is_empty(),
        serde_json::Value::Object(values) => !values.is_empty(),
        serde_json::Value::String(value) => !value.is_empty(),
        serde_json::Value::Number(_) => true,
    }
}

pub async fn build(state: &AppState, job_id: &str, ctx: &ReleaseContext) -> Result<()> {
    let build_secrets = build_secrets(state, ctx).await?;
    match &ctx.strategy {
        SourceStrategy::Image { image, .. } => {
            run_checked(
                state,
                job_id,
                "docker",
                &["pull".into(), image.clone()],
                &ctx.source_dir,
                &ctx.docker_env(),
                &[],
                Duration::from_secs(1800),
            )
            .await?;
            run_checked(
                state,
                job_id,
                "docker",
                &["tag".into(), image.clone(), ctx.image_tag.clone()],
                &ctx.source_dir,
                &ctx.docker_env(),
                &[],
                Duration::from_secs(60),
            )
            .await?;
            record_image(state, ctx, "app", &ctx.image_tag).await?;
        }
        SourceStrategy::Dockerfile {
            context,
            dockerfile,
            target,
            build_args,
            ..
        } => {
            let mut args = vec![
                "build".into(),
                "--pull".into(),
                "--label".into(),
                format!("deplj.release={}", ctx.release_id),
                "-t".into(),
                ctx.image_tag.clone(),
                "-f".into(),
                require_inside(&ctx.source_dir, dockerfile)?
                    .to_string_lossy()
                    .into_owned(),
            ];
            if let Some(target) = target {
                args.extend(["--target".into(), target.clone()]);
            }
            for argument in build_args {
                args.extend(["--build-arg".into(), argument.clone()]);
            }
            for name in &build_secrets.names {
                args.extend(["--secret".into(), format!("id={name},env={name}")]);
            }
            args.push(
                require_inside(&ctx.source_dir, context)?
                    .to_string_lossy()
                    .into_owned(),
            );
            run_checked(
                state,
                job_id,
                "docker",
                &args,
                &ctx.source_dir,
                &ctx.docker_env_with(&build_secrets.env),
                &build_secrets.values,
                Duration::from_secs(3600),
            )
            .await?;
            record_image(state, ctx, "app", &ctx.image_tag).await?;
        }
        SourceStrategy::Command { .. } => {
            let dockerfile = ctx.workspace.join("generated/Dockerfile");
            if !build_secrets.names.is_empty() {
                let definition = fs::read_to_string(&dockerfile).await?;
                let mounts = build_secrets
                    .names
                    .iter()
                    .map(|name| format!("--mount=type=secret,id={name},required=true"))
                    .collect::<Vec<_>>()
                    .join(" ");
                fs::write(
                    &dockerfile,
                    definition.replacen("RUN [", &format!("RUN {mounts} ["), 1),
                )
                .await?;
            }
            let args = vec![
                "build".into(),
                "--pull".into(),
                "--label".into(),
                format!("deplj.release={}", ctx.release_id),
                "-t".into(),
                ctx.image_tag.clone(),
                "-f".into(),
                dockerfile.to_string_lossy().into_owned(),
                ctx.source_dir.to_string_lossy().into_owned(),
            ];
            run_checked(
                state,
                job_id,
                "docker",
                &args,
                &ctx.source_dir,
                &ctx.docker_env_with(&build_secrets.env),
                &build_secrets.values,
                Duration::from_secs(3600),
            )
            .await?;
            record_image(state, ctx, "app", &ctx.image_tag).await?;
        }
        SourceStrategy::Compose {
            file,
            profiles,
            build_services,
            ..
        } => {
            let mut args = compose_base(ctx, file, profiles);
            let override_path = ctx.workspace.join("compose.build.deplj.yaml");
            let mut override_yaml = String::from("services:\n");
            for service in build_services {
                let tag = format!("{}-{}", ctx.image_tag, service);
                override_yaml.push_str(&format!(
                    "  {service}:\n    image: {tag}\n    pull_policy: never\n"
                ));
                if !build_secrets.names.is_empty() {
                    override_yaml.push_str("    build:\n      secrets:\n");
                    for name in &build_secrets.names {
                        override_yaml.push_str(&format!("        - {name}\n"));
                    }
                }
            }
            if !build_secrets.names.is_empty() {
                override_yaml.push_str("secrets:\n");
                for name in &build_secrets.names {
                    override_yaml.push_str(&format!("  {name}:\n    environment: {name}\n"));
                }
            }
            fs::write(&override_path, override_yaml).await?;
            args.extend(["-f".into(), override_path.to_string_lossy().into_owned()]);
            args.push("build".into());
            args.extend(build_services.iter().cloned());
            run_checked(
                state,
                job_id,
                "docker",
                &args,
                &ctx.source_dir,
                &ctx.docker_env_with(&build_secrets.env),
                &build_secrets.values,
                Duration::from_secs(3600),
            )
            .await?;
            for service in build_services {
                record_image(
                    state,
                    ctx,
                    service,
                    &format!("{}-{}", ctx.image_tag, service),
                )
                .await?;
            }
        }
    }
    Ok(())
}

struct BuildSecrets {
    env: BTreeMap<String, String>,
    names: Vec<String>,
    values: Vec<String>,
}

struct RuntimeLimits {
    memory: String,
    cpus: f64,
    pids: i64,
}

impl RuntimeLimits {
    fn from_value(value: &serde_json::Value) -> Result<Self> {
        let memory = value
            .get("memory")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("512m")
            .to_ascii_lowercase();
        let memory_pattern = Regex::new(r"^[1-9][0-9]*(?:[kmgt]b?)$").expect("memory-limit regex");
        if !memory_pattern.is_match(&memory) {
            bail!("runtime memory limit must use a positive Docker unit such as 512m or 2g");
        }
        let cpus = value
            .get("cpus")
            .and_then(|value| {
                value
                    .as_f64()
                    .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
            })
            .unwrap_or(1.0);
        if !(0.1..=64.0).contains(&cpus) {
            bail!("runtime CPU limit must be between 0.1 and 64");
        }
        let pids = value
            .get("pids_limit")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(256);
        if !(16..=32_768).contains(&pids) {
            bail!("runtime PID limit must be between 16 and 32768");
        }
        Ok(Self { memory, cpus, pids })
    }
}

pub fn validate_resource_limits(value: &serde_json::Value) -> Result<()> {
    RuntimeLimits::from_value(value).map(|_| ())
}

async fn build_secrets(state: &AppState, ctx: &ReleaseContext) -> Result<BuildSecrets> {
    let rows = sqlx::query("SELECT json_extract(j.value,'$.runtime_name') runtime_name,s.nonce,s.ciphertext FROM releases r JOIN json_each(r.secret_names_json) j JOIN secrets s ON s.id=json_extract(j.value,'$.secret_id') WHERE r.id=? AND CAST(json_extract(j.value,'$.use_at_build') AS INTEGER)=1 ORDER BY runtime_name")
        .bind(&ctx.release_id).fetch_all(&state.db).await?;
    let name_pattern = Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").expect("environment-name regex");
    let mut env = BTreeMap::new();
    let mut names = Vec::with_capacity(rows.len());
    let mut values = Vec::with_capacity(rows.len());
    for row in rows {
        let name: String = row.get("runtime_name");
        if !name_pattern.is_match(&name) {
            bail!("invalid build secret name {name}");
        }
        let plaintext = state
            .vault
            .decrypt(row.get("nonce"), row.get("ciphertext"))?;
        let value = String::from_utf8(plaintext.to_vec()).context("build secret is not UTF-8")?;
        if value.contains('\0') {
            bail!("build secrets cannot contain NUL bytes");
        }
        env.insert(name.clone(), value.clone());
        names.push(name);
        values.push(value);
    }
    Ok(BuildSecrets { env, names, values })
}

pub async fn stage(state: &AppState, job_id: &str, ctx: &ReleaseContext) -> Result<()> {
    let bind_address = &ctx.bind_address;
    let row = sqlx::query("SELECT id,runtime_name FROM deployments WHERE release_id=?")
        .bind(&ctx.release_id)
        .fetch_one(&state.db)
        .await?;
    let deployment_id: String = row.get("id");
    let runtime_name: String = row.get("runtime_name");
    let runtime_secrets = runtime_secret_file(state, ctx).await?;
    let limits = RuntimeLimits::from_value(&ctx.resource_limits)?;
    match &ctx.strategy {
        SourceStrategy::Image { runtime_port, .. }
        | SourceStrategy::Dockerfile { runtime_port, .. }
        | SourceStrategy::Command { runtime_port, .. } => {
            let port = lease_for_service(state, ctx, &deployment_id, "app").await?;
            record_service(state, ctx, &deployment_id, "app", *runtime_port, port, None).await?;
            let oci_image = matches!(ctx.strategy, SourceStrategy::Image { .. });
            if !container_exists(state, job_id, ctx, &runtime_name, &ctx.source_dir).await? {
                let mut args = if oci_image {
                    vec!["create".into()]
                } else {
                    vec!["run".into(), "-d".into()]
                };
                args.extend([
                    "--name".into(),
                    runtime_name.clone(),
                    "--label".into(),
                    "deplj.managed=true".into(),
                    "--label".into(),
                    format!("deplj.release={}", ctx.release_id),
                    "--restart".into(),
                    "unless-stopped".into(),
                    "--security-opt".into(),
                    "no-new-privileges=true".into(),
                    "--cap-drop".into(),
                    "ALL".into(),
                    "--memory".into(),
                    limits.memory.clone(),
                    "--cpus".into(),
                    limits.cpus.to_string(),
                    "--pids-limit".into(),
                    limits.pids.to_string(),
                    "-p".into(),
                    format!("{bind_address}:{port}:{runtime_port}"),
                ]);
                if let Some((path, _)) = &runtime_secrets {
                    args.extend(["--env-file".into(), path.to_string_lossy().into_owned()]);
                }
                args.push(ctx.image_tag.clone());
                let result = run_checked(
                    state,
                    job_id,
                    "docker",
                    &args,
                    &ctx.source_dir,
                    &ctx.docker_env(),
                    runtime_secrets
                        .as_ref()
                        .map(|(_, values)| values.as_slice())
                        .unwrap_or(&[]),
                    Duration::from_secs(120),
                )
                .await;
                remove_runtime_secret_file(&runtime_secrets).await;
                result?;
            } else {
                remove_runtime_secret_file(&runtime_secrets).await;
            }
            if oci_image {
                let actual = container_image_identity(state, ctx, &runtime_name).await?;
                let expected: Option<String> =
                    sqlx::query_scalar("SELECT promoted_image_id FROM releases WHERE id=?")
                        .bind(&ctx.release_id)
                        .fetch_one(&state.db)
                        .await?;
                verify_promoted_image(expected.as_deref(), actual.as_deref())?;
                sqlx::query("UPDATE release_images SET platform_image_digest=? WHERE release_id=? AND service_name='app'")
                    .bind(actual).bind(&ctx.release_id).execute(&state.db).await?;
                ensure_not_canceled(state, job_id).await?;
                run_checked(
                    state,
                    job_id,
                    "docker",
                    &["start".into(), runtime_name.clone()],
                    &ctx.source_dir,
                    &ctx.docker_env(),
                    &[],
                    Duration::from_secs(120),
                )
                .await?;
            }
        }
        SourceStrategy::Compose {
            file,
            profiles,
            routed_services,
            ..
        } => {
            let override_path = ctx.workspace.join("compose.deplj.yaml");
            let mut override_yaml = String::from("services:\n");
            let mut leases = Vec::new();
            let service_names: Vec<String> = serde_json::from_slice(
                &fs::read(ctx.workspace.join("compose.services.json")).await?,
            )?;
            let secret_names = if runtime_secrets.is_some() {
                runtime_secret_names(state, ctx).await?
            } else {
                Vec::new()
            };
            for service_name in &service_names {
                override_yaml.push_str(&format!(
                    "  {service_name}:\n    mem_limit: {}\n    cpus: {}\n    pids_limit: {}\n    security_opt:\n      - no-new-privileges=true\n    cap_drop:\n      - ALL\n",
                    limits.memory, limits.cpus, limits.pids
                ));
                if let Some(routed) = routed_services
                    .iter()
                    .find(|routed| routed.service == *service_name)
                {
                    let port = lease_for_service(state, ctx, &deployment_id, service_name).await?;
                    leases.push((routed.clone(), port));
                    record_service(
                        state,
                        ctx,
                        &deployment_id,
                        service_name,
                        routed.port,
                        port,
                        None,
                    )
                    .await?;
                    override_yaml.push_str(&format!(
                        "    ports: !override\n      - \"{}:{}:{}\"\n",
                        bind_address, port, routed.port
                    ));
                }
                if !secret_names.is_empty() {
                    override_yaml.push_str("    environment:\n");
                    for name in &secret_names {
                        override_yaml.push_str(&format!("      {name}: \"${{{name}}}\"\n"));
                    }
                }
            }
            fs::write(&override_path, override_yaml).await?;
            let mut args = compose_base(ctx, file, profiles);
            append_compose_override(&mut args, &ctx.workspace.join("compose.build.deplj.yaml"));
            if let Some((path, _)) = &runtime_secrets {
                args.splice(
                    1..1,
                    ["--env-file".into(), path.to_string_lossy().into_owned()],
                );
            }
            args.extend([
                "-f".into(),
                override_path.to_string_lossy().into_owned(),
                "up".into(),
                "-d".into(),
                "--remove-orphans".into(),
            ]);
            let result = run_checked(
                state,
                job_id,
                "docker",
                &args,
                &ctx.source_dir,
                &ctx.docker_env(),
                runtime_secrets
                    .as_ref()
                    .map(|(_, values)| values.as_slice())
                    .unwrap_or(&[]),
                Duration::from_secs(300),
            )
            .await;
            remove_runtime_secret_file(&runtime_secrets).await;
            result?;
            for (service, port) in leases {
                let mut ps_args = compose_base(ctx, file, profiles);
                append_compose_override(
                    &mut ps_args,
                    &ctx.workspace.join("compose.build.deplj.yaml"),
                );
                ps_args.extend([
                    "-f".into(),
                    override_path.to_string_lossy().into_owned(),
                    "ps".into(),
                    "-q".into(),
                    service.service.clone(),
                ]);
                let container_id = run_checked(
                    state,
                    job_id,
                    "docker",
                    &ps_args,
                    &ctx.source_dir,
                    &ctx.docker_env(),
                    &[],
                    Duration::from_secs(30),
                )
                .await?;
                record_service(
                    state,
                    ctx,
                    &deployment_id,
                    &service.service,
                    service.port,
                    port,
                    Some(container_id.trim()),
                )
                .await?;
            }
        }
    }
    let engine = match &ctx.strategy {
        SourceStrategy::Compose { .. } => "compose",
        _ => "docker",
    };
    sqlx::query(
        "UPDATE deployments SET engine=?,status='verifying',observed_state_json=?,updated_at=? WHERE id=?",
    )
    .bind(engine)
    .bind(json!({"runtime_name":runtime_name,"managed":true}).to_string())
    .bind(Utc::now().to_rfc3339())
    .bind(&deployment_id)
    .execute(&state.db)
    .await?;
    Ok(())
}

async fn runtime_secret_rows(
    state: &AppState,
    ctx: &ReleaseContext,
) -> Result<Vec<sqlx::sqlite::SqliteRow>> {
    sqlx::query("SELECT json_extract(j.value,'$.runtime_name') runtime_name,s.nonce,s.ciphertext FROM releases r JOIN json_each(r.secret_names_json) j JOIN secrets s ON s.id=json_extract(j.value,'$.secret_id') WHERE r.id=? AND CAST(json_extract(j.value,'$.use_at_build') AS INTEGER)=0 ORDER BY runtime_name")
        .bind(&ctx.release_id).fetch_all(&state.db).await.map_err(Into::into)
}

async fn runtime_secret_names(state: &AppState, ctx: &ReleaseContext) -> Result<Vec<String>> {
    let name_pattern = Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").expect("environment-name regex");
    let rows = runtime_secret_rows(state, ctx).await?;
    let mut names = Vec::with_capacity(rows.len());
    for row in rows {
        let name: String = row.get("runtime_name");
        if !name_pattern.is_match(&name) {
            bail!("invalid runtime secret name {name}");
        }
        names.push(name);
    }
    Ok(names)
}

async fn runtime_secret_file(
    state: &AppState,
    ctx: &ReleaseContext,
) -> Result<Option<(PathBuf, Vec<String>)>> {
    let name_pattern = Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").expect("environment-name regex");
    let rows = runtime_secret_rows(state, ctx).await?;
    if rows.is_empty() {
        return Ok(None);
    }
    let mut contents = String::new();
    let mut values = Vec::with_capacity(rows.len());
    for row in rows {
        let name: String = row.get("runtime_name");
        if !name_pattern.is_match(&name) {
            bail!("invalid runtime secret name {name}");
        }
        let value = state
            .vault
            .decrypt(row.get("nonce"), row.get("ciphertext"))?;
        let value = String::from_utf8(value.to_vec()).context("runtime secret is not UTF-8")?;
        if value.contains('\n') || value.contains('\r') {
            bail!("runtime secrets containing newlines are not supported by env-file injection");
        }
        contents.push_str(&format!("{name}={value}\n"));
        values.push(value);
    }
    let path = ctx.workspace.join("runtime.env");
    #[cfg(unix)]
    {
        use tokio::io::AsyncWriteExt;

        let mut file = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .await?;
        file.write_all(contents.as_bytes()).await?;
        file.flush().await?;
    }
    #[cfg(not(unix))]
    fs::write(&path, contents).await?;
    Ok(Some((path, values)))
}

async fn remove_runtime_secret_file(runtime_secrets: &Option<(PathBuf, Vec<String>)>) {
    if let Some((path, _)) = runtime_secrets
        && let Err(error) = fs::remove_file(path).await
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(%error, path=%path.display(), "failed to remove temporary runtime secret file");
    }
}

pub async fn verify(state: &AppState, job_id: &str, ctx: &ReleaseContext) -> Result<()> {
    let services = sqlx::query("SELECT ds.id,ds.name,ds.host_port,ds.container_id,d.runtime_name FROM deployment_services ds JOIN deployments d ON d.id=ds.deployment_id WHERE d.release_id=?")
        .bind(&ctx.release_id).fetch_all(&state.db).await?;
    if services.is_empty() {
        bail!("candidate has no routed services to verify");
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(ctx.readiness_timeout);
    loop {
        ensure_not_canceled(state, job_id).await?;
        let mut all_healthy = true;
        for service in &services {
            let container = service
                .get::<Option<String>, _>("container_id")
                .unwrap_or_else(|| service.get("runtime_name"));
            let inspect = run_safe(
                "docker",
                &[
                    "inspect".into(),
                    "--format".into(),
                    "{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}"
                        .into(),
                    container,
                ],
                &ctx.source_dir,
                &ctx.docker_env(),
                Duration::from_secs(10),
            )
            .await?;
            let host_port: i64 = service.get("host_port");
            let url = format!(
                "http://{}:{}{}",
                ctx.host_address, host_port, ctx.health_path
            );
            let started = std::time::Instant::now();
            let response = state
                .http
                .get(&url)
                .timeout(Duration::from_secs(5))
                .send()
                .await;
            let http_ok = response
                .as_ref()
                .is_ok_and(|response| response.status().is_success());
            let runtime_ok =
                inspect.success && matches!(inspect.stdout.trim(), "healthy" | "running");
            let status = if http_ok && runtime_ok {
                "healthy"
            } else {
                "unhealthy"
            };
            sqlx::query("INSERT INTO health_checks(deployment_id,check_type,target,status,status_code,latency_ms,detail,checked_at) SELECT deployment_id,'readiness',?,?,?,?,?,? FROM deployment_services WHERE id=?")
                .bind(&url).bind(status).bind(response.as_ref().ok().map(|r| i64::from(r.status().as_u16()))).bind(started.elapsed().as_millis() as i64).bind(inspect.stdout.trim()).bind(Utc::now().to_rfc3339()).bind(service.get::<String,_>("id")).execute(&state.db).await?;
            sqlx::query("UPDATE deployment_services SET health_status=? WHERE id=?")
                .bind(status)
                .bind(service.get::<String, _>("id"))
                .execute(&state.db)
                .await?;
            if !http_ok || !runtime_ok {
                all_healthy = false;
            }
        }
        if all_healthy {
            sqlx::query("UPDATE deployments SET status='ready',started_at=COALESCE(started_at,?),updated_at=? WHERE release_id=?")
                .bind(Utc::now().to_rfc3339())
                .bind(Utc::now().to_rfc3339())
                .bind(&ctx.release_id)
                .execute(&state.db)
                .await?;
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            bail!("candidate did not become healthy before the readiness timeout");
        }
        event(
            state,
            job_id,
            "info",
            "readiness_wait",
            "Candidate is running but not ready",
            json!({}),
        )
        .await?;
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

pub(crate) async fn remove_preview_release(
    state: &AppState,
    job_id: &str,
    release_id: &str,
) -> Result<()> {
    let ctx = ReleaseContext::load(state, release_id).await?;
    if !matches!(
        ctx.strategy,
        SourceStrategy::Dockerfile { .. } | SourceStrategy::Command { .. }
    ) {
        bail!("automatic cleanup requires a single-container preview");
    }
    let engine = ctx.docker_env();
    let data_dir = &state.config.data_dir;
    let label = format!("label=deplj.release={release_id}");
    let key = release_runtime_key(release_id);
    let name = format!("deplj-{key}");
    let containers = run_checked(
        state,
        job_id,
        "docker",
        &[
            "container".into(),
            "ls".into(),
            "--all".into(),
            "--filter".into(),
            "label=deplj.managed=true".into(),
            "--filter".into(),
            label.clone(),
            "--format".into(),
            "{{.ID}} {{.Names}}".into(),
        ],
        data_dir,
        &engine,
        &[],
        Duration::from_secs(30),
    )
    .await?;
    for (id, actual) in containers.lines().filter_map(|line| line.split_once(' ')) {
        if actual == name && id.bytes().all(|byte| byte.is_ascii_hexdigit()) && !id.is_empty() {
            run_checked(
                state,
                job_id,
                "docker",
                &[
                    "container".into(),
                    "rm".into(),
                    "-f".into(),
                    "-v".into(),
                    id.into(),
                ],
                data_dir,
                &engine,
                &[],
                Duration::from_secs(120),
            )
            .await?;
        }
    }
    let images = run_checked(
        state,
        job_id,
        "docker",
        &[
            "image".into(),
            "ls".into(),
            "--filter".into(),
            label,
            "--format".into(),
            "{{.Repository}}:{{.Tag}}".into(),
        ],
        data_dir,
        &engine,
        &[],
        Duration::from_secs(30),
    )
    .await?;
    let suffix = format!("-{key}");
    for tag in images
        .lines()
        .filter(|tag| tag.starts_with("deplj/") && tag.ends_with(&suffix))
    {
        run_checked(
            state,
            job_id,
            "docker",
            &["image".into(), "rm".into(), tag.into()],
            data_dir,
            &engine,
            &[],
            Duration::from_secs(60),
        )
        .await?;
    }
    if let Err(error) = fs::remove_dir_all(&ctx.workspace).await
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(error.into());
    }
    Ok(())
}

pub async fn cleanup_failed(state: &AppState, job_id: &str, release_id: &str) -> Result<()> {
    let Some(row) =
        sqlx::query("SELECT id,runtime_name,engine FROM deployments WHERE release_id=?")
            .bind(release_id)
            .fetch_optional(&state.db)
            .await?
    else {
        return Ok(());
    };
    let runtime_name: String = row.get("runtime_name");
    let ctx = ReleaseContext::load(state, release_id).await?;
    if let Err(error) = fs::remove_file(ctx.workspace.join("runtime.env")).await
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(%error, release_id, "failed to remove staged runtime secret file during cleanup");
    }
    let args = match &ctx.strategy {
        SourceStrategy::Compose { file, profiles, .. } => {
            let mut args = compose_base(&ctx, file, profiles);
            append_compose_override(&mut args, &ctx.workspace.join("compose.build.deplj.yaml"));
            let override_path = ctx.workspace.join("compose.deplj.yaml");
            append_compose_override(&mut args, &override_path);
            args.extend(["down".into(), "--remove-orphans".into()]);
            args
        }
        _ => vec!["rm".into(), "-f".into(), runtime_name],
    };
    let output = run_safe(
        "docker",
        &args,
        &ctx.source_dir,
        &ctx.docker_env(),
        Duration::from_secs(120),
    )
    .await;
    event(
        state,
        job_id,
        "warning",
        "candidate_cleanup",
        "Removed partial candidate resources",
        json!({"result":output.is_ok()}),
    )
    .await?;
    let canceled: i64 = sqlx::query_scalar("SELECT cancellation_requested FROM jobs WHERE id=?")
        .bind(job_id)
        .fetch_one(&state.db)
        .await?;
    let deployment_status = if canceled != 0 { "canceled" } else { "failed" };
    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE deployments SET status=?,stopped_at=?,updated_at=? WHERE id=?")
        .bind(deployment_status)
        .bind(&now)
        .bind(&now)
        .bind(row.get::<String, _>("id"))
        .execute(&state.db)
        .await?;
    sqlx::query("UPDATE port_leases SET status='released',released_at=? WHERE deployment_id=?")
        .bind(&now)
        .bind(row.get::<String, _>("id"))
        .execute(&state.db)
        .await?;
    Ok(())
}

pub async fn stop_retained(state: &AppState, job_id: &str, release_id: &str) -> Result<()> {
    let Some(row) = sqlx::query("SELECT id,runtime_name FROM deployments WHERE release_id=?")
        .bind(release_id)
        .fetch_optional(&state.db)
        .await?
    else {
        return Ok(());
    };
    let ctx = ReleaseContext::load(state, release_id).await?;
    let args = match &ctx.strategy {
        SourceStrategy::Compose { file, profiles, .. } => {
            let mut args = compose_base(&ctx, file, profiles);
            append_compose_override(&mut args, &ctx.workspace.join("compose.build.deplj.yaml"));
            let override_path = ctx.workspace.join("compose.deplj.yaml");
            append_compose_override(&mut args, &override_path);
            args.push("stop".into());
            args
        }
        _ => vec!["stop".into(), row.get("runtime_name")],
    };
    run_checked(
        state,
        job_id,
        "docker",
        &args,
        &ctx.source_dir,
        &ctx.docker_env(),
        &[],
        Duration::from_secs(120),
    )
    .await?;
    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE deployments SET status='retired',stopped_at=?,updated_at=? WHERE id=?")
        .bind(&now)
        .bind(&now)
        .bind(row.get::<String, _>("id"))
        .execute(&state.db)
        .await?;
    Ok(())
}

pub async fn prune_retired(state: &AppState, job_id: &str, release_id: &str) -> Result<()> {
    let row =
        sqlx::query("SELECT id,runtime_name,active,status FROM deployments WHERE release_id=?")
            .bind(release_id)
            .fetch_one(&state.db)
            .await?;
    if row.get::<i64, _>("active") != 0 || row.get::<String, _>("status") != "retired" {
        bail!("only an inactive retired deployment can be pruned");
    }
    let deployment_id: String = row.get("id");
    let ctx = ReleaseContext::load(state, release_id).await?;
    let args = match &ctx.strategy {
        SourceStrategy::Compose { file, profiles, .. } => {
            let mut args = compose_base(&ctx, file, profiles);
            append_compose_override(&mut args, &ctx.workspace.join("compose.build.deplj.yaml"));
            append_compose_override(&mut args, &ctx.workspace.join("compose.deplj.yaml"));
            args.extend(["down".into(), "--remove-orphans".into()]);
            args
        }
        _ => vec!["rm".into(), "-f".into(), row.get("runtime_name")],
    };
    run_checked(
        state,
        job_id,
        "docker",
        &args,
        &ctx.source_dir,
        &ctx.docker_env(),
        &[],
        Duration::from_secs(120),
    )
    .await?;
    let image_tags =
        sqlx::query_scalar::<_, String>("SELECT image_tag FROM release_images WHERE release_id=?")
            .bind(release_id)
            .fetch_all(&state.db)
            .await?;
    for image_tag in image_tags {
        let output = run_safe(
            "docker",
            &["image".into(), "rm".into(), image_tag.clone()],
            &state.config.data_dir,
            &ctx.docker_env(),
            Duration::from_secs(60),
        )
        .await?;
        if !output.success {
            event(
                state,
                job_id,
                "warning",
                "image_prune_skipped",
                "A retained image is still referenced and was not removed",
                json!({"image":image_tag}),
            )
            .await?;
        }
    }
    if let Err(error) = fs::remove_dir_all(&ctx.workspace).await
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(error.into());
    }
    let now = Utc::now().to_rfc3339();
    let mut tx = state.db.begin().await?;
    sqlx::query("UPDATE deployments SET status='pruned',stopped_at=COALESCE(stopped_at,?),updated_at=? WHERE id=?")
        .bind(&now).bind(&now).bind(&deployment_id).execute(&mut *tx).await?;
    sqlx::query("UPDATE port_leases SET status='released',released_at=? WHERE deployment_id=?")
        .bind(&now)
        .bind(&deployment_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    event(
        state,
        job_id,
        "info",
        "retention_pruned",
        "Removed runtime resources outside the environment retention window",
        json!({"release_id":release_id}),
    )
    .await?;
    Ok(())
}

pub async fn start_retained(
    state: &AppState,
    job_id: &str,
    release_id: &str,
) -> Result<ReleaseContext> {
    let row = sqlx::query("SELECT id,runtime_name FROM deployments WHERE release_id=?")
        .bind(release_id)
        .fetch_one(&state.db)
        .await?;
    let ctx = ReleaseContext::load(state, release_id).await?;
    let args = match &ctx.strategy {
        SourceStrategy::Compose { file, profiles, .. } => {
            let mut args = compose_base(&ctx, file, profiles);
            append_compose_override(&mut args, &ctx.workspace.join("compose.build.deplj.yaml"));
            let override_path = ctx.workspace.join("compose.deplj.yaml");
            append_compose_override(&mut args, &override_path);
            args.push("start".into());
            args
        }
        _ => vec!["start".into(), row.get("runtime_name")],
    };
    run_checked(
        state,
        job_id,
        "docker",
        &args,
        &ctx.source_dir,
        &ctx.docker_env(),
        &[],
        Duration::from_secs(120),
    )
    .await?;
    sqlx::query(
        "UPDATE deployments SET status='verifying',stopped_at=NULL,updated_at=? WHERE id=?",
    )
    .bind(Utc::now().to_rfc3339())
    .bind(row.get::<String, _>("id"))
    .execute(&state.db)
    .await?;
    Ok(ctx)
}

#[allow(clippy::too_many_arguments)]
async fn run_checked(
    state: &AppState,
    job_id: &str,
    program: &str,
    args: &[String],
    cwd: &Path,
    env: &BTreeMap<String, String>,
    secrets: &[String],
    timeout: Duration,
) -> Result<String> {
    let output = run_safe(program, args, cwd, env, timeout).await?;
    let stdout = redact(&output.stdout, secrets);
    let stderr = redact(&output.stderr, secrets);
    if !stdout.trim().is_empty() {
        event(
            state,
            job_id,
            "info",
            "process_output",
            &bounded(&stdout),
            json!({"program":program,"stream":"stdout","exit_code":output.exit_code}),
        )
        .await?;
    }
    if !stderr.trim().is_empty() {
        event(
            state,
            job_id,
            if output.success { "info" } else { "error" },
            "process_output",
            &bounded(&stderr),
            json!({"program":program,"stream":"stderr","exit_code":output.exit_code}),
        )
        .await?;
    }
    if !output.success {
        let exit_status = output
            .exit_code
            .map_or_else(|| "signal".to_owned(), |code| code.to_string());
        event(
            state,
            job_id,
            "error",
            "process_failed",
            &format!("{program} exited with status {exit_status}"),
            json!({"program":program,"exit_code":output.exit_code}),
        )
        .await?;
        bail!(
            "{program} exited with status {exit_status}: {}",
            bounded(&stderr)
        );
    }
    Ok(stdout)
}

fn bounded(value: &str) -> String {
    value.chars().take(16_384).collect()
}

fn require_inside(root: &Path, relative: &str) -> Result<PathBuf> {
    let root = root.canonicalize()?;
    let candidate = root
        .join(relative)
        .canonicalize()
        .with_context(|| format!("could not resolve checkout path {relative}"))?;
    if !candidate.starts_with(&root) {
        bail!("path escapes the release workspace");
    }
    Ok(candidate)
}

fn compose_base(ctx: &ReleaseContext, file: &str, profiles: &[String]) -> Vec<String> {
    let project_prefix = ctx.project_slug.chars().take(20).collect::<String>();
    let mut args = vec![
        "compose".into(),
        "--project-name".into(),
        format!(
            "deplj-{project_prefix}-{}",
            release_runtime_key(&ctx.release_id)
        ),
        "-f".into(),
        ctx.source_dir.join(file).to_string_lossy().into_owned(),
    ];
    for profile in profiles {
        args.extend(["--profile".into(), profile.clone()]);
    }
    args
}

fn append_compose_override(args: &mut Vec<String>, path: &Path) {
    if path.exists() {
        args.extend(["-f".into(), path.to_string_lossy().into_owned()]);
    }
}

async fn lease_port(state: &AppState, ctx: &ReleaseContext, deployment_id: &str) -> Result<u16> {
    let host_address = &ctx.host_address;
    let published = run_safe(
        "docker",
        &["ps".into(), "--format".into(), "{{.Ports}}".into()],
        &state.config.data_dir,
        &ctx.docker_env(),
        Duration::from_secs(15),
    )
    .await?;
    if !published.success {
        bail!(
            "cannot inspect Docker published ports: {}",
            bounded(&published.stderr)
        );
    }
    for port in state.config.port_start..=state.config.port_end {
        if published.stdout.contains(&format!(":{port}->")) {
            continue;
        }
        let id = Uuid::now_v7().to_string();
        let result = sqlx::query("INSERT INTO port_leases(id,deployment_id,host,protocol,port,status,leased_at) VALUES (?,?,?,'tcp',?,'leased',?) ON CONFLICT(host,protocol,port) DO UPDATE SET id=excluded.id,deployment_id=excluded.deployment_id,status='leased',leased_at=excluded.leased_at,released_at=NULL WHERE port_leases.status='released'")
            .bind(id).bind(deployment_id).bind(host_address).bind(i64::from(port)).bind(Utc::now().to_rfc3339()).execute(&state.db).await;
        if result.is_ok_and(|done| done.rows_affected() == 1) {
            return Ok(port);
        }
    }
    bail!("no free port remains in the managed range")
}

async fn lease_for_service(
    state: &AppState,
    ctx: &ReleaseContext,
    deployment_id: &str,
    service: &str,
) -> Result<u16> {
    if let Some(port) = sqlx::query_scalar::<_, i64>(
        "SELECT host_port FROM deployment_services WHERE deployment_id=? AND name=?",
    )
    .bind(deployment_id)
    .bind(service)
    .fetch_optional(&state.db)
    .await?
    {
        return u16::try_from(port).context("stored host port is outside the valid range");
    }
    lease_port(state, ctx, deployment_id).await
}

async fn container_exists(
    state: &AppState,
    job_id: &str,
    ctx: &ReleaseContext,
    name: &str,
    cwd: &Path,
) -> Result<bool> {
    let output = run_safe(
        "docker",
        &["inspect".into(), name.into()],
        cwd,
        &ctx.docker_env(),
        Duration::from_secs(15),
    )
    .await?;
    if output.success {
        event(
            state,
            job_id,
            "info",
            "runtime_reconciled",
            "Reused an existing release-specific container",
            json!({"name":name}),
        )
        .await?;
    }
    Ok(output.success)
}

pub(crate) async fn container_image_identity(
    state: &AppState,
    ctx: &ReleaseContext,
    name: &str,
) -> Result<Option<String>> {
    let output = run_safe(
        "docker",
        &[
            "inspect".into(), "--type".into(), "container".into(), "--format".into(),
            r#"{{json (index . "ImageManifestDescriptor")}}{{println}}{{.Image}}{{println}}{{index .Config.Labels "deplj.release"}}"#.into(),
            name.into(),
        ],
        &state.config.data_dir,
        &ctx.docker_env(),
        Duration::from_secs(15),
    ).await?;
    anyhow::ensure!(
        output.success,
        "Could not inspect the release container image"
    );
    let mut lines = output.stdout.lines();
    let descriptor: serde_json::Value = serde_json::from_str(lines.next().unwrap_or_default())?;
    let image_id = lines.next().unwrap_or_default();
    anyhow::ensure!(
        lines.next() == Some(ctx.release_id.as_str()),
        "Docker returned a container outside the release being verified"
    );
    Ok(platform_image_identity(
        &descriptor,
        image_id,
        &ctx.commit_sha,
    ))
}

fn platform_image_identity(
    descriptor: &serde_json::Value,
    image_id: &str,
    registry_digest: &str,
) -> Option<String> {
    let digest = match descriptor["mediaType"].as_str() {
        Some(
            "application/vnd.oci.image.manifest.v1+json"
            | "application/vnd.docker.distribution.manifest.v2+json",
        ) => descriptor["digest"].as_str()?,
        // The classic Docker image store reports the config digest as the image ID.
        // If that ID is the original registry digest, it could be an unresolved index.
        None if descriptor.is_null()
            && image_id.strip_prefix("sha256:") != Some(registry_digest) =>
        {
            image_id
        }
        _ => return None,
    };
    digest
        .strip_prefix("sha256:")
        .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(|_| digest.to_owned())
}

fn verify_promoted_image(expected: Option<&str>, actual: Option<&str>) -> Result<()> {
    anyhow::ensure!(
        expected.is_none() || expected == actual,
        "The target resolved a different platform image from the one tested in the source environment"
    );
    Ok(())
}

async fn record_image(
    state: &AppState,
    ctx: &ReleaseContext,
    service: &str,
    tag: &str,
) -> Result<()> {
    let inspect = run_safe(
        "docker",
        &[
            "image".into(),
            "inspect".into(),
            "--format".into(),
            "{{.Id}}".into(),
            tag.into(),
        ],
        &ctx.source_dir,
        &ctx.docker_env(),
        Duration::from_secs(30),
    )
    .await?;
    let digest = inspect
        .success
        .then(|| inspect.stdout.trim().to_owned())
        .filter(|v| !v.is_empty());
    sqlx::query("INSERT INTO release_images(id,release_id,service_name,image_tag,image_digest,created_at) VALUES (?,?,?,?,?,?) ON CONFLICT(release_id,service_name) DO UPDATE SET image_tag=excluded.image_tag,image_digest=excluded.image_digest")
        .bind(Uuid::now_v7().to_string()).bind(&ctx.release_id).bind(service).bind(tag).bind(digest).bind(Utc::now().to_rfc3339()).execute(&state.db).await?;
    Ok(())
}

async fn record_service(
    state: &AppState,
    ctx: &ReleaseContext,
    deployment_id: &str,
    name: &str,
    internal_port: u16,
    host_port: u16,
    container_id: Option<&str>,
) -> Result<()> {
    let host_address = &ctx.host_address;
    sqlx::query("INSERT INTO deployment_services(id,deployment_id,name,container_id,internal_port,host_address,host_port,health_status) VALUES (?,?,?,?,?,?,?,'unknown') ON CONFLICT(deployment_id,name) DO UPDATE SET container_id=excluded.container_id,host_address=excluded.host_address,host_port=excluded.host_port")
        .bind(Uuid::now_v7().to_string()).bind(deployment_id).bind(name).bind(container_id).bind(i64::from(internal_port)).bind(host_address).bind(i64::from(host_port)).execute(&state.db).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn promotion_compares_platform_manifests_instead_of_the_shared_index() {
        let index = "a".repeat(64);
        let index_id = format!("sha256:{index}");
        let arm = format!("sha256:{}", "b".repeat(64));
        let amd = format!("sha256:{}", "c".repeat(64));
        let manifest = |digest: &str| {
            json!({
                "mediaType": "application/vnd.oci.image.manifest.v1+json",
                "digest": digest,
            })
        };

        let source = platform_image_identity(&manifest(&arm), &index_id, &index);
        let other_platform = platform_image_identity(&manifest(&amd), &index_id, &index);
        assert_eq!(source.as_deref(), Some(arm.as_str()));
        assert_eq!(other_platform.as_deref(), Some(amd.as_str()));
        assert!(verify_promoted_image(source.as_deref(), source.as_deref()).is_ok());
        assert!(verify_promoted_image(source.as_deref(), other_platform.as_deref()).is_err());
        assert!(verify_promoted_image(source.as_deref(), None).is_err());
        assert_eq!(
            platform_image_identity(&json!(null), &index_id, &index),
            None
        );
        assert_eq!(
            platform_image_identity(&json!(null), &arm, &index),
            Some(arm)
        );
    }

    #[test]
    fn workspace_paths_cannot_escape_the_release_checkout() {
        let fixture = tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap().join("checkout");
        std::fs::create_dir(&root).unwrap();
        let dockerfile = root.join("Dockerfile");
        std::fs::write(&dockerfile, "FROM scratch").unwrap();
        assert_eq!(require_inside(&root, "Dockerfile").unwrap(), dockerfile);
        assert_eq!(require_inside(&root, ".").unwrap(), root);
        assert!(require_inside(&root, "missing").is_err());
        assert!(require_inside(&root, "../outside").is_err());
    }

    #[test]
    fn process_output_is_bounded_before_persistence() {
        assert_eq!(bounded(&"x".repeat(20_000)).len(), 16_384);
    }

    #[test]
    fn compose_policy_rejects_host_authority_and_direct_ports() {
        let privileged = json!({"services":{"app":{"privileged":true}}});
        let bind =
            json!({"services":{"app":{"volumes":[{"type":"bind","source":"/","target":"/host"}]}}});
        let port = json!({"services":{"app":{"ports":[{"target":80,"published":"8080"}]}}});
        let socket = json!({"services":{"app":{"use_api_socket":true}}});
        let disguised_bind = json!({"services":{"app":{"volumes":[{"type":"volume","source":"data","target":"/host"}]}},"volumes":{"data":{"driver":"local","driver_opts":{"type":"none","o":"bind","device":"/"}}}});
        assert!(validate_compose_model(&privileged).is_err());
        assert!(validate_compose_model(&bind).is_err());
        assert!(validate_compose_model(&port).is_err());
        assert!(validate_compose_model(&socket).is_err());
        assert!(validate_compose_model(&disguised_bind).is_err());
    }

    #[test]
    fn compose_policy_allows_isolated_named_resources() {
        let model = json!({
            "services": {"app": {"image":"example/app:immutable","volumes":[{"type":"volume","source":"data","target":"/data"}]}},
            "volumes": {"data": {}}
        });
        assert!(validate_compose_model(&model).is_ok());
    }

    #[test]
    fn runtime_limits_have_safe_defaults_and_bounds() {
        let defaults = RuntimeLimits::from_value(&json!({})).unwrap();
        assert_eq!(defaults.memory, "512m");
        assert_eq!(defaults.cpus, 1.0);
        assert_eq!(defaults.pids, 256);
        assert!(RuntimeLimits::from_value(&json!({"memory":"unlimited"})).is_err());
        assert!(RuntimeLimits::from_value(&json!({"cpus":0})).is_err());
        assert!(RuntimeLimits::from_value(&json!({"pids_limit":1})).is_err());
    }

    #[test]
    fn compose_images_are_built_explicitly_or_digest_pinned() {
        let built = json!({"services":{"app":{"build":{"context":"."}}}});
        assert!(validate_compose_images(&built, &["app".into()]).is_ok());
        assert!(validate_compose_images(&built, &[]).is_err());
        let pinned =
            json!({"services":{"db":{"image":format!("postgres@sha256:{}", "a".repeat(64))}}});
        assert!(validate_compose_images(&pinned, &[]).is_ok());
        let mutable = json!({"services":{"db":{"image":"postgres:18"}}});
        assert!(validate_compose_images(&mutable, &[]).is_err());
    }
}
#[test]
fn github_credentials_are_transient_and_fully_redacted() {
    let token = "github_pat_acceptance_secret";
    let (env, redactions) = github_git_auth(token);
    assert_eq!(env["GIT_CONFIG_COUNT"], "1");
    assert_eq!(
        env["GIT_CONFIG_KEY_0"],
        "http.https://github.com/.extraHeader"
    );
    assert!(env["GIT_CONFIG_VALUE_0"].starts_with("Authorization: Basic "));
    assert!(!env["GIT_CONFIG_VALUE_0"].contains(token));
    assert!(redactions.iter().any(|value| value == token));
    assert!(
        redactions
            .iter()
            .any(|value| value == &env["GIT_CONFIG_VALUE_0"])
    );
}
