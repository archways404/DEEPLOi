use std::{fs, time::Duration};

use anyhow::{Context, Result};
use chrono::Utc;
use serde_json::json;
use sqlx::{SqlitePool, sqlite::SqlitePoolOptions};

use crate::{config::Config, security::hash_password};

pub async fn connect(config: &Config) -> Result<SqlitePool> {
    fs::create_dir_all(&config.data_dir).context("creating data directory")?;
    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .acquire_timeout(Duration::from_secs(10))
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("PRAGMA foreign_keys = ON")
                    .execute(&mut *connection)
                    .await?;
                sqlx::query("PRAGMA journal_mode = WAL")
                    .execute(&mut *connection)
                    .await?;
                sqlx::query("PRAGMA busy_timeout = 5000")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&config.database_url)
        .await
        .context("connecting to SQLite")?;
    sqlx::migrate!()
        .run(&pool)
        .await
        .context("applying database migrations")?;
    seed_settings(&pool, config).await?;
    if config.demo_mode {
        seed_demo_data(&pool).await?;
    }
    Ok(pool)
}

async fn seed_settings(pool: &SqlitePool, config: &Config) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    let values = [
        ("public_url", json!(config.public_url)),
        ("host_address", json!(config.host_address)),
        (
            "port_range",
            json!({"start": config.port_start, "end": config.port_end}),
        ),
        ("retention_default", json!(5)),
    ];
    for (key, value) in values {
        sqlx::query(
            "INSERT INTO settings(key, value_json, updated_at) VALUES (?, ?, ?) ON CONFLICT(key) DO NOTHING",
        )
        .bind(key)
        .bind(value.to_string())
        .bind(&now)
        .execute(pool)
        .await?;
    }
    Ok(())
}

async fn seed_demo_data(pool: &SqlitePool) -> Result<()> {
    let existing: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await?;
    if existing > 0 {
        let demo_owner: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE id='demo-owner'")
                .fetch_one(pool)
                .await?;
        if demo_owner > 0 {
            seed_homelab_demo_data(pool).await?;
            seed_demo_release_execution_data(pool).await?;
            seed_demo_kubernetes_scaling_data(pool).await?;
        }
        return Ok(());
    }

    let now = Utc::now();
    let recent = now.to_rfc3339();
    let earlier = (now - chrono::Duration::minutes(38)).to_rfc3339();
    let yesterday = (now - chrono::Duration::hours(21)).to_rfc3339();
    let password_hash = hash_password("demo-mode-password-is-not-used")?;
    let mut tx = pool.begin().await?;

    sqlx::query("INSERT INTO users(id,username,password_hash,role,created_at,updated_at) VALUES ('demo-owner','demo',?,'owner',?,?)")
        .bind(password_hash).bind(&yesterday).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO repositories(id,provider,owner,name,clone_url,default_branch,private,created_at,updated_at) VALUES ('demo-repo-web','github','northstar-labs','launchpad','https://github.com/northstar-labs/launchpad.git','main',0,?,?),('demo-repo-api','github','northstar-labs','orbit-api','https://github.com/northstar-labs/orbit-api.git','main',0,?,?)")
        .bind(&yesterday).bind(&recent).bind(&yesterday).bind(&recent).execute(&mut *tx).await?;
    let docker_strategy = json!({"kind":"dockerfile","context":".","dockerfile":"Dockerfile","target":null,"build_args":[],"runtime_port":3000}).to_string();
    let compose_strategy = json!({"kind":"compose","file":"compose.yaml","profiles":[],"build_services":["api"],"routed_services":[{"service":"api","port":8080}]}).to_string();
    sqlx::query("INSERT INTO projects(id,slug,name,repository_id,description,source_strategy_json,source_strategy_version,status,created_at,updated_at) VALUES ('demo-project-web','launchpad','Launchpad','demo-repo-web','Customer-facing web application',?,3,'active',?,?),('demo-project-api','orbit-api','Orbit API','demo-repo-api','Public API and background workers',?,2,'active',?,?)")
        .bind(docker_strategy).bind(&yesterday).bind(&recent).bind(compose_strategy).bind(&yesterday).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO project_groups(id,name,description,created_at,updated_at) VALUES ('demo-group-studio','Studio','Web application and API',?,?)")
        .bind(&yesterday).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("UPDATE projects SET group_id='demo-group-studio' WHERE id IN ('demo-project-web','demo-project-api')")
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO environments(id,project_id,name,slug,branch_pattern,trigger_mode,auto_deploy,approval_required,preview_policy,health_path,readiness_timeout_seconds,retention_count,resource_limits_json,created_at,updated_at) VALUES ('demo-env-web-prod','demo-project-web','Production','production','main','push',0,1,'candidate','/health',120,5,'{}',?,?),('demo-env-web-stage','demo-project-web','Staging','staging','develop','push',1,0,'candidate','/health',90,4,'{}',?,?),('demo-env-api-prod','demo-project-api','Production','production','main','push',0,1,'candidate','/ready',120,5,'{}',?,?)")
        .bind(&yesterday).bind(&recent).bind(&yesterday).bind(&recent).bind(&yesterday).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,secret_names_json,started_at,finished_at,created_at,updated_at) VALUES ('demo-release-active','demo-project-web','demo-env-web-prod','2d9a7f1a47a6c258fd13889c817d4c8d40f8dd41','main','mia','push','active',3,'{}','[]',?,?,?,?),('demo-release-candidate','demo-project-web','demo-env-web-prod','8f4c2e93be9bf4a15e662e7d2e115b40b3fc13a8','main','alex','push','ready',3,'{}','[]',?,?,?,?),('demo-release-api','demo-project-api','demo-env-api-prod','ba34c7f9823855de67123bd97918f3ec1e554d91','main','ren','push','active',2,'{}','[]',?,?,?,?)")
        .bind(&yesterday).bind(&yesterday).bind(&yesterday).bind(&yesterday)
        .bind(&earlier).bind(&earlier).bind(&earlier).bind(&earlier)
        .bind(&yesterday).bind(&yesterday).bind(&yesterday).bind(&yesterday).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,secret_names_json,error_category,error_message,started_at,finished_at,created_at,updated_at) VALUES ('demo-release-failed','demo-project-web','demo-env-web-stage','f8a33d94c72dc58da60f3db8e9abf87e8c79059e','develop','demo','manual','failed',3,'{}','[]','readiness','Candidate returned HTTP 503 during the readiness window.',?,?,?,?)")
        .bind(&earlier).bind(&recent).bind(&earlier).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO deployments(id,release_id,environment_id,engine,runtime_name,status,active,candidate,observed_state_json,started_at,created_at,updated_at) VALUES ('demo-deployment-web','demo-release-active','demo-env-web-prod','docker','deplj-launchpad-production','active',1,0,'{\"replicas\":2}',?,?,?),('demo-deployment-api','demo-release-api','demo-env-api-prod','kubernetes','orbit-api','active',1,0,'{\"replicas\":3,\"namespace\":\"orbit-prod\"}',?,?,?)")
        .bind(&yesterday).bind(&yesterday).bind(&recent).bind(&yesterday).bind(&yesterday).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO deployments(id,release_id,environment_id,engine,runtime_name,status,active,candidate,observed_state_json,started_at,stopped_at,created_at,updated_at) VALUES ('demo-deployment-failed','demo-release-failed','demo-env-web-stage','docker','deplj-launchpad-staging-failed','failed',0,0,'{\"reason\":\"readiness\"}',?,?,?,?)")
        .bind(&earlier).bind(&recent).bind(&earlier).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO deployment_services(id,deployment_id,name,container_id,internal_port,host_address,host_port,health_status) VALUES ('demo-service-web','demo-deployment-web','web','demo-web-7f84',3000,'192.168.1.10',22010,'healthy'),('demo-service-api','demo-deployment-api','api','orbit-api-76b8d9c9f7',8080,'10.43.12.18',443,'healthy'),('demo-service-failed','demo-deployment-failed','web','demo-web-failed',3000,'192.168.1.10',22011,'unhealthy')")
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO routes(id,environment_id,deployment_service_id,domain,path,tls_mode,dns_mode,protection_mode,allowed_groups_json,desired_state_json,observed_state_json,status,content_hash,created_at,updated_at) VALUES ('demo-route-web','demo-env-web-prod','demo-service-web','launchpad.demo.internal','/','existing','manual','public','[]','{}','{}','active','demo-web',?,?),('demo-route-api','demo-env-api-prod','demo-service-api','api.demo.internal','/','existing','manual','voidauth','[\"engineering\"]','{}','{}','active','demo-api',?,?)")
        .bind(&yesterday).bind(&recent).bind(&yesterday).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO routes(id,environment_id,deployment_service_id,domain,path,tls_mode,dns_mode,protection_mode,allowed_groups_json,desired_state_json,observed_state_json,status,content_hash,created_at,updated_at) VALUES ('demo-route-drifted','demo-env-web-stage','demo-service-failed','preview.demo.internal','/','existing','manual','public','[]','{\"upstream\":\"demo-service-failed\"}','{\"upstream\":\"missing\"}','drifted','demo-drift',?,?)")
        .bind(&earlier).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO integrations(id,kind,name,base_url,config_json,status,last_checked_at,created_at,updated_at) VALUES ('demo-integration-github','github','GitHub Cloud','https://api.github.com','{}','connected',?,?,?),('demo-integration-nginx','nginx_ui','Edge Nginx','https://nginx.demo.internal','{}','connected',?,?,?),('demo-integration-auth','voidauth','VoidAuth','https://auth.demo.internal','{}','connected',?,?,?)")
        .bind(&recent).bind(&yesterday).bind(&recent).bind(&recent).bind(&yesterday).bind(&recent).bind(&recent).bind(&yesterday).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO clusters(id,name,provider,server_url,context_name,default_namespace,status,kubernetes_version,node_count,last_checked_at,created_at,updated_at) VALUES ('demo-cluster-edge','Edge k3s','k3s','https://192.168.1.30:6443','default','deplj-system','connected','v1.32.3+k3s1',3,?,?,?)")
        .bind(&recent).bind(&yesterday).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO clusters(id,name,provider,server_url,context_name,default_namespace,status,last_checked_at,last_error,created_at,updated_at) VALUES ('demo-cluster-recovery','Recovery k3s','k3s','https://192.168.1.41:6443','recovery','deplj-system','error',?,'The API endpoint refused the latest capability probe.',?,?)")
        .bind(&recent).bind(&yesterday).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO jobs(id,job_type,payload_json,status,idempotency_key,attempts,max_attempts,created_at,updated_at,finished_at) VALUES ('demo-job-release','release.run','{}','succeeded','demo-release-job',1,5,?,?,?),('demo-job-route','route.reconcile','{}','succeeded','demo-route-job',1,5,?,?,?)")
        .bind(&earlier).bind(&earlier).bind(&earlier).bind(&yesterday).bind(&yesterday).bind(&yesterday).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO jobs(id,job_type,payload_json,status,idempotency_key,attempts,max_attempts,error_category,error_message,created_at,updated_at,finished_at) VALUES ('demo-job-backup','backup.snapshot','{}','failed','demo-backup-job',5,5,'storage','Snapshot destination is unavailable.',?,?,?)")
        .bind(&earlier).bind(&recent).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO release_events(release_id,from_status,to_status,message,metadata_json,created_at) VALUES ('demo-release-failed','verifying','failed','Readiness verification failed','{\"status_code\":503}',?)")
        .bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO job_events(job_id,level,event_type,message,metadata_json,created_at) VALUES ('demo-job-backup','error','snapshot_failed','Snapshot destination is unavailable','{}',?)")
        .bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO audit_events(actor_type,actor_id,action,target_type,target_id,outcome,detail_json,created_at) VALUES ('user','demo-owner','release.verify','release','demo-release-candidate','success','{}',?),('system',NULL,'cluster.probe','cluster','demo-cluster-edge','success','{\"nodes\":3}',?),('user','demo-owner','route.reconcile','route','demo-route-api','success','{}',?)")
        .bind(&earlier).bind(&recent).bind(&yesterday).execute(&mut *tx).await?;
    tx.commit().await?;
    seed_homelab_demo_data(pool).await?;
    seed_demo_release_execution_data(pool).await?;
    seed_demo_kubernetes_scaling_data(pool).await?;
    Ok(())
}

async fn seed_demo_kubernetes_scaling_data(pool: &SqlitePool) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE clusters SET provider='kubernetes',ownership_class='external',distribution='k3s',connection_capabilities_json='{}',updated_at=? WHERE id IN ('demo-cluster-edge','demo-cluster-recovery')")
        .bind(&now)
        .execute(pool)
        .await?;
    sqlx::query("UPDATE environments SET runtime_engine='kubernetes',cluster_id='demo-cluster-edge',kubernetes_namespace='orbit-prod',docker_destination_id=NULL,updated_at=? WHERE id='demo-env-api-prod' AND EXISTS(SELECT 1 FROM clusters WHERE id='demo-cluster-edge')")
        .bind(&now)
        .execute(pool)
        .await?;
    let components = json!([
        {
            "name":"web","role":"stateless","workload":"Deployment","replicas":2,
            "scaling":{"mode":"automatic","desired_replicas":2,"min_replicas":2,"max_replicas":8,"cpu_utilization":70,"memory_utilization":75},
            "resources":{"requests":{"cpu":"200m","memory":"256Mi"},"limits":{"cpu":"1","memory":"512Mi"}},
            "persistent":false,"public_ports":["http"],"update_behavior":"rolling update; unchanged components remain running"
        },
        {
            "name":"api","role":"stateless","workload":"Deployment","replicas":3,
            "scaling":{"mode":"fixed","desired_replicas":3,"min_replicas":3,"max_replicas":3,"cpu_utilization":null,"memory_utilization":null},
            "resources":null,"persistent":false,"public_ports":[],"update_behavior":"rolling update; unchanged components remain running"
        },
        {
            "name":"database","role":"database","workload":"StatefulSet","replicas":1,
            "scaling":{"mode":"single","desired_replicas":1,"min_replicas":1,"max_replicas":1,"cpu_utilization":null,"memory_utilization":null},
            "resources":null,"persistent":true,"public_ports":[],"update_behavior":"stable identity and PVC; replacement requires explicit pod deletion"
        }
    ]);
    let observed_state = json!({
        "deployments":2,"statefulsets":1,"services":3,"jobs":1,"ready":true,
        "workloads":[
            {"identity":"orbit-prod/Deployment/orbit-web","kind":"Deployment","name":"orbit-web","namespace":"orbit-prod","present":true,"managed_by_deplj":true,"ready_replicas":2,"target_replicas":2},
            {"identity":"orbit-prod/Deployment/orbit-api","kind":"Deployment","name":"orbit-api","namespace":"orbit-prod","present":true,"managed_by_deplj":true,"ready_replicas":3,"target_replicas":3},
            {"identity":"orbit-prod/StatefulSet/orbit-database","kind":"StatefulSet","name":"orbit-database","namespace":"orbit-prod","present":true,"managed_by_deplj":true,"ready_replicas":1,"target_replicas":1}
        ],
        "autoscalers":[{
            "identity":"orbit-prod/HorizontalPodAutoscaler/orbit-web","kind":"HorizontalPodAutoscaler","name":"orbit-web","namespace":"orbit-prod","desired_hash":"0d1875b9ce5d325ec67d1fc76eacdc9235cf2424f1a7af7c8f5096983a2be6d1","present":true,"managed_by_deplj":true,"generation":2,"current_replicas":2,"desired_replicas":2
        }]
    });
    let desired_state = json!({
        "field_manager":"deplj","force_conflicts":false,"manifest_hash":"demo-orbit-7f84",
        "resources":[
            {"api_version":"apps/v1","kind":"Deployment","namespace":"orbit-prod","name":"orbit-web","desired_hash":"6b25b8057f8433d5c075fc7d598293f5d257fb808ef3f6045f3a7da037093269"},
            {"api_version":"apps/v1","kind":"Deployment","namespace":"orbit-prod","name":"orbit-api","desired_hash":"8045a91985d176694e20dd35d3c8f60cd7dcb78f2e47dba385898bda4d5924f6"},
            {"api_version":"autoscaling/v2","kind":"HorizontalPodAutoscaler","namespace":"orbit-prod","name":"orbit-web","desired_hash":"0d1875b9ce5d325ec67d1fc76eacdc9235cf2424f1a7af7c8f5096983a2be6d1"},
            {"api_version":"apps/v1","kind":"StatefulSet","namespace":"orbit-prod","name":"orbit-database","desired_hash":"adca42f6c7553c3750cb8e7c250aa0f1d4e1dcd394b2fd2b4a42a870f99718c7"}
        ]
    });
    let drift_state = json!({
        "status":"clear","field_manager":"deplj","force_conflicts":false,
        "missing":[],"ownership_conflicts":[]
    });
    sqlx::query("INSERT INTO kubernetes_applications(id,cluster_id,environment_id,application,namespace,manifest_yaml,manifest_hash,components_json,migrations_json,observed_state_json,status,applied_at,created_at,updated_at,desired_state_json,drift_state_json) VALUES ('demo-k8s-orbit','demo-cluster-edge','demo-env-api-prod','orbit','orbit-prod','# Simulated application state. Use Plan application to inspect and apply a full manifest.','demo-orbit-7f84',?,'[\"orbit-schema-4d21ab90\"]',?,'ready',?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET environment_id=excluded.environment_id,components_json=excluded.components_json,observed_state_json=excluded.observed_state_json,desired_state_json=excluded.desired_state_json,drift_state_json=excluded.drift_state_json,status='ready',updated_at=excluded.updated_at")
        .bind(components.to_string())
        .bind(observed_state.to_string())
        .bind(&now)
        .bind(&now)
        .bind(&now)
        .bind(desired_state.to_string())
        .bind(drift_state.to_string())
        .execute(pool)
        .await?;
    Ok(())
}

async fn seed_demo_release_execution_data(pool: &SqlitePool) -> Result<()> {
    let now = Utc::now();
    let failed_started = now - chrono::Duration::minutes(18);
    let successful_started = now - chrono::Duration::minutes(36);
    let mut tx = pool.begin().await?;

    sqlx::query(r#"UPDATE jobs SET job_type='release.pipeline',payload_json='{"release_id":"demo-release-failed"}',status='failed',attempts=1,max_attempts=1,error_category='readiness',error_message='Candidate returned HTTP 503 during the readiness window.',next_retry_at=NULL,created_at=?,updated_at=?,finished_at=? WHERE id='demo-job-release'"#)
        .bind(failed_started.to_rfc3339())
        .bind((failed_started + chrono::Duration::seconds(21)).to_rfc3339())
        .bind((failed_started + chrono::Duration::seconds(21)).to_rfc3339())
        .execute(&mut *tx).await?;
    sqlx::query(r#"UPDATE jobs SET job_type='release.pipeline',payload_json='{"release_id":"demo-release-homelab"}',status='succeeded',attempts=1,max_attempts=1,error_category=NULL,error_message=NULL,next_retry_at=NULL,created_at=?,updated_at=?,finished_at=? WHERE id='demo-job-homelab-release'"#)
        .bind(successful_started.to_rfc3339())
        .bind((successful_started + chrono::Duration::seconds(34)).to_rfc3339())
        .bind((successful_started + chrono::Duration::seconds(34)).to_rfc3339())
        .execute(&mut *tx).await?;

    let failed_events: [(&str, &str, &str, i64); 8] = [
        ("", "queued", "Release queued from the develop branch", 0),
        (
            "queued",
            "fetching",
            "Fetching immutable source revision",
            1,
        ),
        (
            "fetching",
            "validating",
            "Source and deployment policy validated",
            4,
        ),
        ("validating", "building", "Building the candidate image", 6),
        (
            "building",
            "built",
            "Candidate image built successfully",
            12,
        ),
        (
            "built",
            "staging",
            "Starting the isolated candidate runtime",
            14,
        ),
        (
            "staging",
            "verifying",
            "Checking container and HTTP readiness",
            17,
        ),
        ("verifying", "failed", "Readiness verification failed", 21),
    ];
    let failed_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM release_events WHERE release_id='demo-release-failed'",
    )
    .fetch_one(&mut *tx)
    .await?;
    if failed_count < failed_events.len() as i64 {
        sqlx::query("DELETE FROM release_events WHERE release_id='demo-release-failed'")
            .execute(&mut *tx)
            .await?;
        for (from, to, message, seconds) in failed_events {
            sqlx::query("INSERT INTO release_events(release_id,from_status,to_status,message,metadata_json,created_at) VALUES ('demo-release-failed',?,?,?,?,?)")
                .bind((!from.is_empty()).then_some(from))
                .bind(to)
                .bind(message)
                .bind(json!({"simulated":true}).to_string())
                .bind((failed_started + chrono::Duration::seconds(seconds)).to_rfc3339())
                .execute(&mut *tx).await?;
        }
        sqlx::query("UPDATE releases SET started_at=?,finished_at=?,updated_at=? WHERE id='demo-release-failed'")
            .bind((failed_started + chrono::Duration::seconds(1)).to_rfc3339())
            .bind((failed_started + chrono::Duration::seconds(21)).to_rfc3339())
            .bind((failed_started + chrono::Duration::seconds(21)).to_rfc3339())
            .execute(&mut *tx).await?;
    }

    let successful_events: [(&str, &str, &str, i64); 10] = [
        (
            "",
            "queued",
            "Private source accepted without persisting its credential",
            0,
        ),
        (
            "queued",
            "fetching",
            "Checking out the exact requested commit",
            1,
        ),
        (
            "fetching",
            "validating",
            "Dockerfile and runtime policy validated",
            5,
        ),
        (
            "validating",
            "building",
            "Building the immutable homelab image",
            7,
        ),
        (
            "building",
            "built",
            "Immutable image and digest recorded",
            18,
        ),
        (
            "built",
            "staging",
            "Starting the hardened candidate container",
            20,
        ),
        (
            "staging",
            "verifying",
            "Checking container and HTTP readiness",
            24,
        ),
        (
            "verifying",
            "ready",
            "Candidate passed every readiness check",
            29,
        ),
        (
            "ready",
            "promoting",
            "Switching traffic to the verified candidate",
            31,
        ),
        (
            "promoting",
            "active",
            "Health checks passed and traffic switched",
            34,
        ),
    ];
    let successful_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM release_events WHERE release_id='demo-release-homelab'",
    )
    .fetch_one(&mut *tx)
    .await?;
    if successful_count < successful_events.len() as i64 {
        sqlx::query("DELETE FROM release_events WHERE release_id='demo-release-homelab'")
            .execute(&mut *tx)
            .await?;
        for (from, to, message, seconds) in successful_events {
            sqlx::query("INSERT INTO release_events(release_id,from_status,to_status,message,metadata_json,created_at) VALUES ('demo-release-homelab',?,?,?,?,?)")
                .bind((!from.is_empty()).then_some(from))
                .bind(to)
                .bind(message)
                .bind(json!({"simulated":true}).to_string())
                .bind((successful_started + chrono::Duration::seconds(seconds)).to_rfc3339())
                .execute(&mut *tx).await?;
        }
        sqlx::query("UPDATE releases SET started_at=?,finished_at=?,updated_at=? WHERE id='demo-release-homelab'")
            .bind((successful_started + chrono::Duration::seconds(1)).to_rfc3339())
            .bind((successful_started + chrono::Duration::seconds(34)).to_rfc3339())
            .bind((successful_started + chrono::Duration::seconds(34)).to_rfc3339())
            .execute(&mut *tx).await?;
    }

    let failed_job_event_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM job_events WHERE job_id='demo-job-release'")
            .fetch_one(&mut *tx)
            .await?;
    if failed_job_event_count != 5 {
        sqlx::query("DELETE FROM job_events WHERE job_id='demo-job-release'")
            .execute(&mut *tx)
            .await?;
        let failed_job_events = [
            ("info", "started", "Started release.pipeline", json!({}), 1),
            (
                "info",
                "process_output",
                "Checked out f8a33d94c72d",
                json!({"program":"git","stream":"stdout","exit_code":0,"simulated":true}),
                3,
            ),
            (
                "info",
                "process_output",
                "npm run build\nBuild secret [REDACTED] supplied through BuildKit",
                json!({"program":"docker","stream":"stderr","exit_code":0,"simulated":true}),
                10,
            ),
            (
                "info",
                "candidate_staged",
                "Candidate container started on an isolated port",
                json!({"program":"docker","simulated":true}),
                15,
            ),
            (
                "error",
                "readiness_failed",
                "GET /health status=503 after the readiness window",
                json!({"program":"curl","stream":"stderr","exit_code":22,"status_code":503,"simulated":true}),
                21,
            ),
        ];
        for (level, kind, message, metadata, seconds) in failed_job_events {
            sqlx::query("INSERT INTO job_events(job_id,level,event_type,message,metadata_json,created_at) VALUES ('demo-job-release',?,?,?,?,?)")
                .bind(level).bind(kind).bind(message).bind(metadata.to_string())
                .bind((failed_started + chrono::Duration::seconds(seconds)).to_rfc3339())
                .execute(&mut *tx).await?;
        }
    }

    let successful_job_event_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM job_events WHERE job_id='demo-job-homelab-release'",
    )
    .fetch_one(&mut *tx)
    .await?;
    if successful_job_event_count != 6 {
        sqlx::query("DELETE FROM job_events WHERE job_id='demo-job-homelab-release'")
            .execute(&mut *tx)
            .await?;
        let successful_job_events = [
            ("info", "started", "Started release.pipeline", json!({}), 1),
            (
                "info",
                "process_output",
                "Checked out 5cb58b5edf96",
                json!({"program":"git","stream":"stdout","exit_code":0,"simulated":true}),
                4,
            ),
            (
                "info",
                "process_output",
                "npm ci\nnpm run build\nBuild completed",
                json!({"program":"docker","stream":"stderr","exit_code":0,"simulated":true}),
                17,
            ),
            (
                "info",
                "candidate_staged",
                "Hardened candidate container started",
                json!({"program":"docker","simulated":true}),
                22,
            ),
            (
                "info",
                "readiness_passed",
                "GET /health status=200",
                json!({"program":"curl","stream":"stdout","exit_code":0,"status_code":200,"simulated":true}),
                28,
            ),
            (
                "info",
                "succeeded",
                "Job completed",
                json!({"simulated":true}),
                34,
            ),
        ];
        for (level, kind, message, metadata, seconds) in successful_job_events {
            sqlx::query("INSERT INTO job_events(job_id,level,event_type,message,metadata_json,created_at) VALUES ('demo-job-homelab-release',?,?,?,?,?)")
                .bind(level).bind(kind).bind(message).bind(metadata.to_string())
                .bind((successful_started + chrono::Duration::seconds(seconds)).to_rfc3339())
                .execute(&mut *tx).await?;
        }
    }

    tx.commit().await?;
    Ok(())
}

async fn seed_homelab_demo_data(pool: &SqlitePool) -> Result<()> {
    let now = Utc::now();
    let recent = now.to_rfc3339();
    let deployed = (now - chrono::Duration::minutes(12)).to_rfc3339();
    let discovered = (now - chrono::Duration::minutes(18)).to_rfc3339();
    let strategy = json!({
        "kind":"dockerfile",
        "context":".",
        "dockerfile":"Dockerfile",
        "target":null,
        "build_args":[],
        "runtime_port":8080
    })
    .to_string();
    let config_snapshot = json!({
        "demo":true,
        "repository":"archways404/homelab-demo-app",
        "source_visibility":"private",
        "credential_mode":"ephemeral_checkout_only"
    })
    .to_string();
    let mut tx = pool.begin().await?;

    sqlx::query("INSERT INTO repositories(id,provider,owner,name,clone_url,default_branch,private,created_at,updated_at) VALUES ('demo-repo-homelab','github','archways404','homelab-demo-app','https://github.com/archways404/homelab-demo-app.git','main',1,?,?) ON CONFLICT(id) DO NOTHING")
        .bind(&discovered).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO projects(id,slug,name,repository_id,description,source_strategy_json,source_strategy_version,status,created_at,updated_at) VALUES ('demo-project-homelab','homelab-demo-app','Homelab Demo App','demo-repo-homelab','Private GitHub test application deployed through the credential-isolated Docker release path.',?,1,'active',?,?) ON CONFLICT(id) DO NOTHING")
        .bind(&strategy).bind(&discovered).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO project_config_versions(id,project_id,version,config_json,created_by,created_at) VALUES ('demo-config-homelab-v1','demo-project-homelab',1,?,'demo-owner',?) ON CONFLICT(id) DO NOTHING")
        .bind(&strategy).bind(&discovered).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO environments(id,project_id,name,slug,branch_pattern,trigger_mode,auto_deploy,approval_required,preview_policy,health_path,readiness_timeout_seconds,retention_count,resource_limits_json,created_at,updated_at) VALUES ('demo-env-homelab-prod','demo-project-homelab','Production','production','main','push',0,1,'candidate','/health',90,5,'{\"cpus\":\"1.0\",\"memory\":\"512m\"}',?,?) ON CONFLICT(id) DO NOTHING")
        .bind(&discovered).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,secret_names_json,started_at,finished_at,created_at,updated_at) VALUES ('demo-release-homelab','demo-project-homelab','demo-env-homelab-prod','5cb58b5edf961e0f53f8ef5f4e5256eeb836682e','main','archways404','manual','active',1,?,'[]',?,?,?,?) ON CONFLICT(id) DO NOTHING")
        .bind(&config_snapshot).bind(&discovered).bind(&deployed).bind(&discovered).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO release_images(id,release_id,service_name,image_tag,image_digest,created_at) VALUES ('demo-image-homelab','demo-release-homelab','web','deplj-homelab-demo-app:5cb58b5edf96','sha256:6b7b60fbf26d4e8589608a49dc8323cd8bb632d91cd302f9475616916749d2a3',?) ON CONFLICT(id) DO NOTHING")
        .bind(&deployed).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO release_events(release_id,from_status,to_status,message,metadata_json,created_at) SELECT 'demo-release-homelab',NULL,'queued','Private source accepted; checkout credential reserved for the clone process only','{\"simulated\":true}',? WHERE NOT EXISTS(SELECT 1 FROM release_events WHERE release_id='demo-release-homelab' AND to_status='queued')")
        .bind(&discovered).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO release_events(release_id,from_status,to_status,message,metadata_json,created_at) SELECT 'demo-release-homelab','verifying','active','Health checks passed and traffic switched to the immutable release','{\"health_path\":\"/health\",\"status_code\":200}',? WHERE NOT EXISTS(SELECT 1 FROM release_events WHERE release_id='demo-release-homelab' AND to_status='active')")
        .bind(&deployed).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO deployments(id,release_id,environment_id,engine,runtime_name,status,active,candidate,observed_state_json,started_at,created_at,updated_at) VALUES ('demo-deployment-homelab','demo-release-homelab','demo-env-homelab-prod','docker','deplj-homelab-demo-app-production','active',1,0,'{\"replicas\":1,\"simulated\":true,\"image_pinned\":true}',?,?,?) ON CONFLICT(id) DO NOTHING")
        .bind(&deployed).bind(&deployed).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO deployment_services(id,deployment_id,name,container_id,internal_port,host_address,host_port,health_status) VALUES ('demo-service-homelab','demo-deployment-homelab','web','homelab-demo-app-5cb58b5edf96',8080,'192.168.1.10',22012,'healthy') ON CONFLICT(id) DO NOTHING")
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO health_checks(deployment_id,check_type,target,status,status_code,latency_ms,detail,checked_at) SELECT 'demo-deployment-homelab','http','http://192.168.1.10:22012/health','healthy',200,9,'Application readiness confirmed',? WHERE NOT EXISTS(SELECT 1 FROM health_checks WHERE deployment_id='demo-deployment-homelab' AND check_type='http')")
        .bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO routes(id,environment_id,deployment_service_id,domain,path,tls_mode,dns_mode,protection_mode,allowed_groups_json,desired_state_json,observed_state_json,status,content_hash,created_at,updated_at) VALUES ('demo-route-homelab','demo-env-homelab-prod','demo-service-homelab','homelab.demo.internal','/','existing','manual','public','[]','{\"upstream\":\"192.168.1.10:22012\"}','{\"upstream\":\"192.168.1.10:22012\",\"reachable\":true}','active','demo-homelab-v1',?,?) ON CONFLICT(id) DO NOTHING")
        .bind(&deployed).bind(&recent).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO port_leases(id,deployment_id,host,protocol,port,status,leased_at) VALUES ('demo-port-homelab','demo-deployment-homelab','192.168.1.10','tcp',22012,'leased',?) ON CONFLICT(id) DO NOTHING")
        .bind(&deployed).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO jobs(id,job_type,payload_json,status,idempotency_key,attempts,max_attempts,created_at,updated_at,finished_at) VALUES ('demo-job-homelab-release','release.run','{\"release_id\":\"demo-release-homelab\"}','succeeded','demo-homelab-release-job',1,5,?,?,?) ON CONFLICT(id) DO NOTHING")
        .bind(&discovered).bind(&deployed).bind(&deployed).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO job_events(job_id,level,event_type,message,metadata_json,created_at) SELECT 'demo-job-homelab-release','info','source_checkout','Private repository cloned with an ephemeral authorization header','{\"credential_persisted\":false,\"simulated\":true}',? WHERE NOT EXISTS(SELECT 1 FROM job_events WHERE job_id='demo-job-homelab-release' AND event_type='source_checkout')")
        .bind(&discovered).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO job_events(job_id,level,event_type,message,metadata_json,created_at) SELECT 'demo-job-homelab-release','info','traffic_promoted','Nginx route switched after readiness verification','{\"domain\":\"homelab.demo.internal\"}',? WHERE NOT EXISTS(SELECT 1 FROM job_events WHERE job_id='demo-job-homelab-release' AND event_type='traffic_promoted')")
        .bind(&deployed).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO webhook_deliveries(id,provider,delivery_id,event_type,repository_id,ref_name,sender,result,received_at) VALUES ('demo-webhook-homelab','github','demo-homelab-push','push','demo-repo-homelab','refs/heads/main','archways404','accepted',?) ON CONFLICT(id) DO NOTHING")
        .bind(&discovered).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO audit_events(actor_type,actor_id,action,target_type,target_id,outcome,detail_json,created_at) SELECT 'system',NULL,'release.credentials.discarded','release','demo-release-homelab','success','{\"simulated\":true,\"persisted\":false}',? WHERE NOT EXISTS(SELECT 1 FROM audit_events WHERE action='release.credentials.discarded' AND target_id='demo-release-homelab')")
        .bind(&deployed).execute(&mut *tx).await?;

    tx.commit().await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn audit<'a>(
    executor: impl sqlx::SqliteExecutor<'a>,
    actor_type: &str,
    actor_id: Option<&str>,
    action: &str,
    target_type: &str,
    target_id: Option<&str>,
    outcome: &str,
    detail: serde_json::Value,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO audit_events(actor_type, actor_id, action, target_type, target_id, outcome, detail_json, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(actor_type)
    .bind(actor_id)
    .bind(action)
    .bind(target_type)
    .bind(target_id)
    .bind(outcome)
    .bind(detail.to_string())
    .bind(Utc::now().to_rfc3339())
    .execute(executor)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn migration_enforces_exactly_one_owner() {
        let directory = tempdir().unwrap();
        let database = directory.path().join("owners.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let pool = SqlitePoolOptions::new().connect(&url).await.unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        for (id, username) in [("one", "owner-one"), ("two", "owner-two")] {
            let result = sqlx::query("INSERT INTO users(id,username,password_hash,role,created_at,updated_at) VALUES (?,?,?,'owner',?,?)")
                .bind(id).bind(username).bind("hash").bind("now").bind("now").execute(&pool).await;
            if id == "one" {
                assert!(result.is_ok());
            } else {
                assert!(result.is_err());
            }
        }
    }

    #[tokio::test]
    async fn managed_cluster_ownership_requires_lifecycle_evidence() {
        let directory = tempdir().unwrap();
        let database = directory.path().join("managed-cluster.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let pool = SqlitePoolOptions::new().connect(&url).await.unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        sqlx::query("INSERT INTO clusters(id,name,provider,ownership_class,distribution,status,created_at,updated_at) VALUES ('cluster-1','Managed home','kubernetes','external','k3s','connected','now','now')")
            .execute(&pool).await.unwrap();

        let forged_insert = sqlx::query("INSERT INTO clusters(id,name,provider,ownership_class,distribution,status,created_at,updated_at) VALUES ('forged','Forged','kubernetes','managed','k3s','connected','now','now')")
            .execute(&pool)
            .await;
        assert!(forged_insert.is_err());

        let forged =
            sqlx::query("UPDATE clusters SET ownership_class='managed' WHERE id='cluster-1'")
                .execute(&pool)
                .await;
        assert!(forged.is_err());

        sqlx::query("INSERT INTO managed_cluster_installations(cluster_id,helper_instance_id,lifecycle_status,k3s_version,k3s_sha256,configuration_json,created_at,updated_at) VALUES ('cluster-1','helper-1','healthy','v1.37.2+k3s1','265b3ee6a3198ef14033c63ef46cbb32370d83795199fb6d1b01f21575eddbda','{}','now','now')")
            .execute(&pool).await.unwrap();
        sqlx::query("UPDATE clusters SET ownership_class='managed' WHERE id='cluster-1'")
            .execute(&pool)
            .await
            .unwrap();
        let ownership: String =
            sqlx::query_scalar("SELECT ownership_class FROM clusters WHERE id='cluster-1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(ownership, "managed");

        let orphaned =
            sqlx::query("DELETE FROM managed_cluster_installations WHERE cluster_id='cluster-1'")
                .execute(&pool)
                .await;
        assert!(orphaned.is_err());

        let disconnected = sqlx::query("DELETE FROM clusters WHERE id='cluster-1'")
            .execute(&pool)
            .await;
        assert!(disconnected.is_err());
    }

    #[tokio::test]
    async fn demo_seed_exercises_every_operational_issue_class() {
        let directory = tempdir().unwrap();
        let database = directory.path().join("demo.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let pool = SqlitePoolOptions::new().connect(&url).await.unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        seed_demo_data(&pool).await.unwrap();

        let release: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM releases WHERE status='failed'")
                .fetch_one(&pool)
                .await
                .unwrap();
        let runtime: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM deployment_services WHERE health_status='unhealthy'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let route: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM routes WHERE status IN ('error','drifted','manual_action_required','pending')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let cluster: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM clusters WHERE status NOT IN ('connected','not_tested')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let job: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM jobs WHERE status='failed' AND job_type NOT LIKE 'release.%' AND job_type NOT LIKE 'route.%'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let failed_stage_events: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM release_events WHERE release_id='demo-release-failed'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let failed_terminal_events: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM job_events WHERE job_id='demo-job-release'")
                .fetch_one(&pool)
                .await
                .unwrap();
        let failed_job: (String, String, String) = sqlx::query_as(
            "SELECT job_type,status,payload_json FROM jobs WHERE id='demo-job-release'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let kubernetes_application: (String, String) = sqlx::query_as(
            "SELECT components_json,observed_state_json FROM kubernetes_applications WHERE id='demo-k8s-orbit'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!((release, runtime, route, cluster, job), (1, 1, 1, 1, 1));
        assert_eq!((failed_stage_events, failed_terminal_events), (8, 5));
        assert_eq!(failed_job.0, "release.pipeline");
        assert_eq!(failed_job.1, "failed");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&failed_job.2).unwrap()["release_id"],
            "demo-release-failed"
        );
        let components =
            serde_json::from_str::<serde_json::Value>(&kubernetes_application.0).unwrap();
        let observed =
            serde_json::from_str::<serde_json::Value>(&kubernetes_application.1).unwrap();
        assert_eq!(components[0]["scaling"]["mode"], "automatic");
        assert_eq!(components[1]["scaling"]["desired_replicas"], 3);
        assert_eq!(components[2]["scaling"]["mode"], "single");
        assert_eq!(observed["workloads"].as_array().map(Vec::len), Some(3));
        assert_eq!(observed["workloads"][1]["ready_replicas"], 3);
    }

    #[tokio::test]
    async fn demo_seed_models_the_private_homelab_release_without_credentials() {
        let directory = tempdir().unwrap();
        let database = directory.path().join("homelab-demo.db");
        let url = format!("sqlite://{}?mode=rwc", database.display());
        let pool = SqlitePoolOptions::new().connect(&url).await.unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();

        seed_demo_data(&pool).await.unwrap();
        seed_demo_data(&pool).await.unwrap();

        let project_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM projects WHERE id='demo-project-homelab'")
                .fetch_one(&pool)
                .await
                .unwrap();
        let source: (String, String, i64, Option<String>) = sqlx::query_as(
            "SELECT owner,name,private,integration_id FROM repositories WHERE id='demo-repo-homelab'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let release: (String, String) = sqlx::query_as(
            "SELECT commit_sha,status FROM releases WHERE id='demo-release-homelab'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let runtime: (String, i64, i64, String) = sqlx::query_as(
            "SELECT d.engine,d.active,s.internal_port,s.health_status FROM deployments d JOIN deployment_services s ON s.deployment_id=d.id WHERE d.id='demo-deployment-homelab'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let stored_credentials: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM secrets WHERE scope_id IN ('demo-project-homelab','demo-repo-homelab')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let execution_events: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM release_events WHERE release_id='demo-release-homelab'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let terminal_events: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM job_events WHERE job_id='demo-job-homelab-release'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let release_job: (String, String, String) = sqlx::query_as(
            "SELECT job_type,status,payload_json FROM jobs WHERE id='demo-job-homelab-release'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let observable_job_events: String = sqlx::query_scalar(
            "SELECT GROUP_CONCAT(message || metadata_json, '\n') FROM job_events WHERE job_id='demo-job-homelab-release'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();

        assert_eq!(project_count, 1);
        assert_eq!(
            source,
            ("archways404".into(), "homelab-demo-app".into(), 1, None)
        );
        assert_eq!(
            release,
            (
                "5cb58b5edf961e0f53f8ef5f4e5256eeb836682e".into(),
                "active".into()
            )
        );
        assert_eq!(runtime, ("docker".into(), 1, 8080, "healthy".into()));
        assert_eq!(stored_credentials, 0);
        assert_eq!((execution_events, terminal_events), (10, 6));
        assert_eq!(release_job.0, "release.pipeline");
        assert_eq!(release_job.1, "succeeded");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&release_job.2).unwrap()["release_id"],
            "demo-release-homelab"
        );
        assert!(!observable_job_events.contains("github_pat_"));
    }
}
