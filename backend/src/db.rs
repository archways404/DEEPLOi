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
pub async fn audit(
    pool: &SqlitePool,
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
    .execute(pool)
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
        assert_eq!((release, runtime, route, cluster, job), (1, 1, 1, 1, 1));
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
    }
}
