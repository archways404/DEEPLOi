use std::collections::BTreeMap;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::get,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use super::{ApiError, ApiResult, AppState, effective_variable_rows, require_auth};
use crate::{
    domain::{SourceStrategy, image_digest},
    jobs, runtime,
};

const TRIGGER: &str = "environment_promotion";

pub(super) fn routes() -> Router<AppState> {
    Router::new().route(
        "/releases/{id}/environment-promotion",
        get(review).post(queue),
    )
}

#[derive(Deserialize)]
struct Target {
    environment_id: String,
}

#[derive(Deserialize)]
struct Request {
    environment_id: String,
    confirmation: String,
}

struct Plan {
    summary: Value,
    confirmation: String,
    config: String,
    config_version: i64,
    project_id: String,
    revision: String,
    image_id: String,
    variables: Vec<Value>,
    destination_id: Option<String>,
}

async fn inspect(
    connection: &mut SqliteConnection,
    id: &str,
    target: &str,
    live_image: Option<String>,
) -> ApiResult<Plan> {
    let source = sqlx::query(
        "SELECT r.project_id,r.environment_id,e.name,r.commit_sha,r.source_config_version,r.config_snapshot_json,r.secret_names_json,i.platform_image_digest,
                (SELECT smoke.summary_json FROM deployment_smoke_check_results smoke JOIN jobs j ON j.id=smoke.rollout_job_id
                 WHERE smoke.release_id=r.id ORDER BY j.finished_at DESC,j.id DESC LIMIT 1) summary_json
         FROM releases r JOIN projects p ON p.id=r.project_id JOIN environments e ON e.id=r.environment_id
         JOIN deployments d ON d.release_id=r.id AND d.active=1
         LEFT JOIN release_images i ON i.release_id=r.id AND i.service_name='app'
         WHERE r.id=? AND r.status='active' AND p.status!='pending_deletion'
           AND NOT EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=e.id)",
    ).bind(id).fetch_optional(&mut *connection).await?
        .ok_or_else(|| ApiError::conflict("Choose an active release in a regular Docker environment"))?;
    let origin: String = source.get("environment_id");
    if target == origin {
        return Err(ApiError::bad_request("Choose a different environment"));
    }
    let project_id: String = source.get("project_id");
    let config: String = source.get("config_snapshot_json");
    let revision: String = source.get("commit_sha");
    let SourceStrategy::Image {
        image,
        runtime_port,
    } = serde_json::from_str::<SourceStrategy>(&config)
        .map_err(|_| ApiError::conflict("The release source is invalid"))?
    else {
        return Err(ApiError::conflict(
            "Environment promotion requires a digest-pinned OCI image release",
        ));
    };
    if image_digest(&image) != Some(revision.as_str()) {
        return Err(ApiError::conflict(
            "The active release does not match the recorded image digest",
        ));
    }
    let image_id: String = source
        .get::<Option<String>, _>("platform_image_digest")
        .or(live_image)
        .filter(|value| {
            value.strip_prefix("sha256:").is_some_and(|digest| {
                digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        })
        .ok_or_else(|| {
            ApiError::conflict("Could not verify the platform image of the active source container")
        })?;
    let destination = sqlx::query(
        "SELECT e.id,e.name,e.updated_at,e.docker_destination_id,d.name destination_name,d.status destination_status
         FROM environments e LEFT JOIN docker_destinations d ON d.id=e.docker_destination_id
         WHERE e.id=? AND e.project_id=? AND e.runtime_engine='docker'
           AND NOT EXISTS(SELECT 1 FROM branch_previews b WHERE b.environment_id=e.id)",
    ).bind(target).bind(&project_id).fetch_optional(&mut *connection).await?
        .ok_or_else(|| ApiError::conflict("Choose a regular Docker environment for the same source"))?;
    let destination_id: Option<String> = destination.get("docker_destination_id");
    if destination_id.is_some()
        && destination.get::<Option<&str>, _>("destination_status") != Some("connected")
    {
        return Err(ApiError::conflict(
            "Test the destination Docker connection before proceeding",
        ));
    }
    let rows = effective_variable_rows(&mut *connection, target, None).await?;
    let before: Vec<Value> = serde_json::from_str(source.get("secret_names_json"))
        .map_err(|_| ApiError::conflict("The source variable snapshot is invalid"))?;
    let before: BTreeMap<_, _> = before
        .iter()
        .filter_map(|row| row["runtime_name"].as_str().map(|name| (name, row)))
        .collect();
    let variables: Vec<_> = rows
        .iter()
        .map(|row| {
            json!({
                "runtime_name": row.get::<&str,_>("runtime_name"),
                "secret_id": row.get::<&str,_>("secret_id"),
                "use_at_build": row.get::<i64,_>("use_at_build"),
            })
        })
        .collect();
    let mut changes = BTreeMap::new();
    for (row, binding) in rows.iter().zip(&variables) {
        let name = row.get::<&str, _>("runtime_name");
        let delta = match before.get(name) {
            None => "added",
            Some(old) if *old != binding => "changed",
            Some(_) => "same binding",
        };
        changes.insert(
            name,
            json!({"change": delta, "origin": row.get::<&str,_>("origin")}),
        );
    }
    for name in before.keys() {
        changes
            .entry(name)
            .or_insert_with(|| json!({"change":"removed"}));
    }
    let routes: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT domain,path,tls_mode FROM routes WHERE environment_id=? ORDER BY domain,path",
    )
    .bind(target)
    .fetch_all(&mut *connection)
    .await?;
    let smoke: Option<Value> = source
        .get::<Option<&str>, _>("summary_json")
        .and_then(|value| serde_json::from_str(value).ok());
    if smoke
        .as_ref()
        .and_then(|value| value["status"].as_str())
        .is_some_and(|status| status != "passed")
    {
        return Err(ApiError::conflict(
            "Wait for a passing source smoke check before promoting this release",
        ));
    }
    let summary = json!({
        "source_environment":source.get::<&str,_>("name"),
        "target_environment":destination.get::<&str,_>("name"),
        "target_destination":destination.get::<Option<&str>,_>("destination_name").unwrap_or("This DEEPLOi host"),
        "image":image,"image_id":image_id,"runtime_port":runtime_port,"source_smoke_check":smoke,
        "variables":changes,"routes":routes,
    });
    let confirmation = hex::encode(Sha256::digest(
        serde_json::to_vec(&json!([
            id,
            target,
            destination.get::<&str, _>("updated_at"),
            destination_id,
            rows.iter()
                .map(|row| row.get::<&str, _>("updated_at"))
                .collect::<Vec<_>>(),
            variables,
            summary,
        ]))
        .map_err(anyhow::Error::from)?,
    ));
    Ok(Plan {
        summary,
        confirmation,
        config,
        config_version: source.get("source_config_version"),
        project_id,
        revision,
        image_id,
        variables,
        destination_id,
    })
}

async fn legacy_image_identity(state: &AppState, id: &str) -> ApiResult<Option<String>> {
    // Releases staged before the platform proof was recorded can use their
    // own active container. Never treat a legacy image index ID as proof.
    let name: Option<String> = sqlx::query_scalar(
        "SELECT d.runtime_name FROM releases r JOIN deployments d ON d.release_id=r.id AND d.active=1
         LEFT JOIN release_images i ON i.release_id=r.id AND i.service_name='app'
         WHERE r.id=? AND r.status='active' AND json_extract(r.config_snapshot_json,'$.kind')='image'
           AND i.platform_image_digest IS NULL",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let Some(name) = name else { return Ok(None) };
    let ctx = runtime::ReleaseContext::load(state, id).await?;
    runtime::container_image_identity(state, &ctx, &name)
        .await
        .map_err(|_| {
            ApiError::conflict("Could not verify the platform image of the active source container")
        })
}

async fn review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(target): Query<Target>,
) -> ApiResult<Json<Value>> {
    require_auth(&headers, &state, false).await?;
    let live_image = legacy_image_identity(&state, &id).await?;
    let mut connection = state.db.acquire().await?;
    let plan = inspect(&mut connection, &id, &target.environment_id, live_image).await?;
    Ok(Json(
        json!({"review":plan.summary,"confirmation":plan.confirmation}),
    ))
}

async fn queue(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<Request>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = require_auth(&headers, &state, true).await?;
    let live_image = legacy_image_identity(&state, &id).await?;
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let plan = inspect(&mut tx, &id, &input.environment_id, live_image).await?;
    if plan.confirmation != input.confirmation {
        return Err(ApiError::conflict(
            "The release or target changed. Review the current plan again.",
        ));
    }
    let release = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let inserted = sqlx::query(
        "INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,
             source_config_version,config_snapshot_json,secret_names_json,docker_destination_id,created_at,updated_at,requested_by,promoted_image_id)
         VALUES (?,?,?,?,'manual',?,?,'queued',?,?,?,?,?,?,?,?)
         ON CONFLICT(environment_id,commit_sha,source_config_version) DO NOTHING",
    ).bind(&release).bind(&plan.project_id).bind(&input.environment_id).bind(plan.revision)
        .bind(&user.username).bind(TRIGGER).bind(plan.config_version).bind(plan.config)
        .bind(Value::Array(plan.variables).to_string()).bind(plan.destination_id)
        .bind(&now).bind(&now).bind(&user.user_id).bind(plan.image_id).execute(&mut *tx).await?.rows_affected();
    if inserted == 0 {
        return Err(ApiError::conflict(
            "This image already has a release in the target environment",
        ));
    }
    sqlx::query("INSERT INTO release_events(release_id,to_status,message,metadata_json,created_at) VALUES (?,'queued',?,?,?)")
        .bind(&release).bind("Previously tested OCI image queued for target review")
        .bind(json!({"source_release_id":id,"review":plan.summary}).to_string()).bind(&now)
        .execute(&mut *tx).await?;
    let job = jobs::enqueue_on(
        &mut tx,
        "release.pipeline",
        json!({"release_id":release}),
        &format!("release.pipeline:{release}"),
    )
    .await?;
    tx.commit().await?;
    jobs::announce_queued(&state, &job);
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"id":release,"job_id":job})),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Connection;

    #[tokio::test]
    async fn review_binds_the_tested_platform_and_target_configuration() {
        let mut connection = SqliteConnection::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!().run(&mut connection).await.unwrap();
        let digest = "a".repeat(64);
        let image_id = format!("sha256:{}", "b".repeat(64));
        let config = json!({"kind":"image","image":format!("example/app@sha256:{digest}"),"runtime_port":8080}).to_string();
        sqlx::raw_sql(
            "INSERT INTO projects(id,slug,name,created_at,updated_at) VALUES ('p','source','Source','now','now');
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at)
             VALUES ('staging','p','Staging','staging','dev','now','now'),('prod','p','Production','prod','main','now','now');",
        ).execute(&mut connection).await.unwrap();
        sqlx::query("INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at)
                     VALUES ('r','p','staging',?,'manual','owner','manual','active',1,?,'now','now')")
            .bind(&digest).bind(&config).execute(&mut connection).await.unwrap();
        sqlx::query("INSERT INTO deployments(id,release_id,environment_id,engine,runtime_name,status,active,created_at,updated_at)
                     VALUES ('d','r','staging','docker','container','active',1,'now','now')")
            .execute(&mut connection).await.unwrap();
        assert!(inspect(&mut connection, "r", "prod", None).await.is_err());
        sqlx::query("INSERT INTO release_images(id,release_id,service_name,image_tag,platform_image_digest,created_at)
                     VALUES ('i','r','app','tested',?,'now')")
            .bind(&image_id).execute(&mut connection).await.unwrap();
        let first = inspect(&mut connection, "r", "prod", None).await.unwrap();
        assert_eq!(first.image_id, image_id);
        assert_eq!(first.revision, digest);
        assert!(
            inspect(&mut connection, "r", "staging", None)
                .await
                .is_err()
        );
        sqlx::query(
            "INSERT INTO routes(id,environment_id,domain,path,created_at,updated_at)
                     VALUES ('route','prod','prod.example.test','/','now','now')",
        )
        .execute(&mut connection)
        .await
        .unwrap();
        let second = inspect(&mut connection, "r", "prod", None).await.unwrap();
        assert_ne!(first.confirmation, second.confirmation);
    }
}
