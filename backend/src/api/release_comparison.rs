use std::collections::{BTreeMap, BTreeSet};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    routing::get,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;

use super::{ApiError, ApiResult, AppState, require_auth_with_demo_policy};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/releases/{id}/comparison", get(docker))
        .route(
            "/kubernetes-deployment-requests/{id}/comparison",
            get(kubernetes),
        )
}

#[derive(Serialize)]
struct Change {
    name: String,
    kind: &'static str,
}

fn diff<T: PartialEq>(
    baseline: &BTreeMap<String, T>,
    candidate: &BTreeMap<String, T>,
) -> Vec<Change> {
    baseline
        .keys()
        .chain(candidate.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|name| {
            let kind = match (baseline.get(name), candidate.get(name)) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                (Some(a), Some(b)) if a != b => "changed",
                _ => return None,
            };
            Some(Change {
                name: name.clone(),
                kind,
            })
        })
        .collect()
}

fn docker_variables(raw: &str) -> Option<BTreeMap<String, (String, i64)>> {
    #[derive(Deserialize)]
    struct Binding {
        runtime_name: String,
        secret_id: String,
        #[serde(default)]
        use_at_build: i64,
    }
    let bindings: Vec<Binding> = serde_json::from_str(raw).ok()?;
    Some(
        bindings
            .into_iter()
            .map(|b| (b.runtime_name, (b.secret_id, b.use_at_build)))
            .collect(),
    )
}

async fn docker_evidence(db: &sqlx::SqlitePool, id: Option<&str>) -> ApiResult<Value> {
    let Some(id) = id else { return Ok(Value::Null) };
    let images: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT service_name, COALESCE(platform_image_digest,image_digest) FROM release_images
         WHERE release_id=? ORDER BY service_name",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    let checks: Vec<(String, String, Option<i64>)> = sqlx::query_as(
        "SELECT h.target,h.status,h.status_code FROM health_checks h
         JOIN deployments d ON d.id=h.deployment_id WHERE d.release_id=? AND h.check_type='readiness'
           AND h.id=(SELECT MAX(latest.id) FROM health_checks latest
                     WHERE latest.deployment_id=h.deployment_id AND latest.check_type=h.check_type AND latest.target=h.target)
         ORDER BY h.id DESC LIMIT 20",
    ).bind(id).fetch_all(db).await?;
    Ok(json!({
        "images":images.into_iter().map(|(service,digest)| json!({"service":service,"digest":digest})).collect::<Vec<_>>(),
        "readiness":checks.into_iter().map(|(target,status,code)| {
            let origin = url::Url::parse(&target).ok().filter(|url| matches!(url.scheme(), "http" | "https"))
                .map(|url| url.origin().ascii_serialization());
            json!({"target":origin,"status":status,"status_code":code})
        }).collect::<Vec<_>>()
    }))
}

async fn docker_route_changes(
    db: &sqlx::SqlitePool,
    environment: &str,
    candidate: &str,
) -> ApiResult<Vec<Value>> {
    let rows = sqlx::query(
        "WITH candidate_services AS (
            SELECT s.* FROM deployment_services s JOIN deployments d ON d.id=s.deployment_id
            WHERE d.id=(SELECT id FROM deployments WHERE release_id=? AND environment_id=?
                        ORDER BY created_at DESC LIMIT 1)
         )
         SELECT r.domain,r.path,r.protection_mode,r.service_name,
                running.host_address running_host,running.host_port running_port,
                candidate.host_address candidate_host,candidate.host_port candidate_port
         FROM routes r
         LEFT JOIN deployment_services running ON running.id=r.deployment_service_id
         LEFT JOIN candidate_services candidate ON candidate.name=COALESCE(
             r.service_name, (SELECT CASE WHEN COUNT(*)=1 THEN MIN(name) END FROM candidate_services))
         WHERE r.environment_id=? ORDER BY r.domain,r.path",
    ).bind(candidate).bind(environment).bind(environment).fetch_all(db).await?;
    Ok(rows.into_iter().map(|row| {
        let address = |host, port| -> Option<String> {
            let host = row.get::<Option<String>,_>(host)?;
            let port = row.get::<Option<i64>,_>(port)?;
            (port > 0).then(|| format!("{host}:{port}"))
        };
        json!({
            "domain":row.get::<&str,_>("domain"),"path":row.get::<&str,_>("path"),
            "service":row.get::<Option<&str>,_>("service_name"),
            "protected":row.get::<&str,_>("protection_mode")!="public",
            "running":address("running_host","running_port"),"candidate":address("candidate_host","candidate_port"),
        })
    }).collect())
}

async fn docker(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = require_auth_with_demo_policy(&headers, &state, false, false).await?;
    let row = sqlx::query(
        "SELECT r.commit_sha, r.secret_names_json, r.config_snapshot_json, r.environment_id,
                a.id baseline_id, a.commit_sha baseline_sha, a.secret_names_json baseline_vars,
                a.config_snapshot_json baseline_config
         FROM releases r JOIN projects p ON p.id=r.project_id
         LEFT JOIN releases a ON a.id=(
            SELECT id FROM releases WHERE project_id=r.project_id AND environment_id=r.environment_id
              AND status='active' AND id!=r.id ORDER BY updated_at DESC,id DESC LIMIT 1
         )
         WHERE r.id=? AND p.status!='pending_deletion'
           AND (? OR EXISTS(SELECT 1 FROM project_memberships m WHERE m.group_id=p.group_id AND m.user_id=?))",
    )
    .bind(&id).bind(matches!(user.role.as_str(), "owner" | "visitor")).bind(&user.user_id)
    .fetch_optional(&state.db).await?
    .ok_or_else(|| ApiError::not_found("Release not found"))?;
    let candidate = docker_variables(row.get("secret_names_json"));
    let baseline_id: Option<&str> = row.get("baseline_id");
    let baseline = if baseline_id.is_some() {
        row.get::<Option<&str>, _>("baseline_vars")
            .and_then(docker_variables)
    } else {
        Some(BTreeMap::new())
    };
    let changes = baseline
        .zip(candidate)
        .map(|(before, after)| diff(&before, &after));
    Ok(Json(json!({
        "candidate_revision":row.get::<&str,_>("commit_sha"),
        "baseline_id":baseline_id,
        "baseline_revision":row.get::<Option<&str>,_>("baseline_sha"),
        "source_changed":row.get::<Option<&str>,_>("baseline_config").map(|before| before != row.get::<&str,_>("config_snapshot_json")),
        "variable_changes":changes,
        "running":docker_evidence(&state.db, baseline_id).await?,
        "candidate":docker_evidence(&state.db, Some(&id)).await?,
        "routes":docker_route_changes(&state.db, row.get("environment_id"), &id).await?,
    })))
}

fn component_details(
    components: &str,
    images: BTreeMap<String, String>,
) -> Option<BTreeMap<String, Value>> {
    let components: Vec<Value> = serde_json::from_str(components).ok()?;
    components
        .into_iter()
        .map(|part| {
            let name = part["name"].as_str()?.to_owned();
            let image = images.get(&name);
            Some((
                name,
                json!({
                    "image":image,
                    "workload":part["workload"],
                    "replicas":part["replicas"],
                    "scaling":part["scaling"],
                    "resources":part["resources"],
                }),
            ))
        })
        .collect()
}

fn image_map(manifest: &str) -> Option<BTreeMap<String, String>> {
    let mut images = BTreeMap::new();
    for doc in serde_yaml::Deserializer::from_str(manifest) {
        let resource = Value::deserialize(doc).ok()?;
        if matches!(
            resource["kind"].as_str(),
            Some("Deployment" | "StatefulSet")
        ) && let Some(component) =
            resource["metadata"]["labels"]["app.kubernetes.io/component"].as_str()
            && let Some(image) =
                resource["spec"]["template"]["spec"]["containers"][0]["image"].as_str()
        {
            images.insert(component.to_owned(), image.to_owned());
        }
    }
    Some(images)
}

async fn kubernetes(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = require_auth_with_demo_policy(&headers, &state, false, false).await?;
    let row = sqlx::query(
        "SELECT q.manifest_hash,q.commit_sha,q.review_summary_json,
                v.id baseline_id,v.manifest_hash baseline_hash,v.commit_sha baseline_sha,
                v.components_json baseline_components,v.manifest_yaml baseline_manifest
         FROM kubernetes_deployment_requests q JOIN environments e ON e.id=q.environment_id
         JOIN projects p ON p.id=e.project_id
         LEFT JOIN kubernetes_revisions v ON v.id=(
            SELECT r.id FROM kubernetes_revisions r JOIN kubernetes_applications a ON a.id=r.application_id
            WHERE r.environment_id=q.environment_id AND a.cluster_id=q.cluster_id
              AND a.application=q.application AND a.namespace=q.namespace
            ORDER BY r.ready_at DESC,r.id DESC LIMIT 1
         )
         WHERE q.id=? AND p.status!='pending_deletion'
           AND (? OR EXISTS(SELECT 1 FROM project_memberships m WHERE m.group_id=p.group_id AND m.user_id=?))",
    )
    .bind(&id).bind(matches!(user.role.as_str(), "owner" | "visitor")).bind(&user.user_id)
    .fetch_optional(&state.db).await?
    .ok_or_else(|| ApiError::not_found("Deployment review not found"))?;
    let summary: Value =
        serde_json::from_str(row.get("review_summary_json")).map_err(anyhow::Error::from)?;
    let images = summary["images"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| {
            Some((
                part["name"].as_str()?.to_owned(),
                part["image"].as_str()?.to_owned(),
            ))
        })
        .collect();
    let candidate = component_details(&summary["components"].to_string(), images);
    let baseline_id: Option<&str> = row.get("baseline_id");
    let baseline = if let Some(raw) = row.get::<Option<&str>, _>("baseline_manifest") {
        image_map(raw).and_then(|images| component_details(row.get("baseline_components"), images))
    } else {
        Some(BTreeMap::new())
    };
    let changes = baseline.zip(candidate).map(|(before, after)| diff(&before, &after).into_iter().map(|change|
        json!({"name":change.name,"kind":change.kind,"before":before.get(&change.name),"after":after.get(&change.name)})
    ).collect::<Vec<_>>());
    Ok(Json(json!({
        "candidate_revision":row.get::<Option<&str>,_>("commit_sha").unwrap_or(row.get("manifest_hash")),
        "baseline_id":baseline_id,
        "baseline_revision":row.get::<Option<&str>,_>("baseline_sha").or(row.get("baseline_hash")),
        "manifest_changed":row.get::<Option<&str>,_>("baseline_hash").map(|before| before != row.get::<&str,_>("manifest_hash")),
        "component_changes":changes,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn review_shows_current_and_candidate_routes_and_keeps_readiness_credentials_private() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!().run(&db).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO projects(id,name,slug,created_at,updated_at) VALUES ('p','Project','project','now','now');
             INSERT INTO environments(id,project_id,name,slug,branch_pattern,created_at,updated_at)
                 VALUES ('prod','p','Production','prod','main','now','now');
             INSERT INTO releases(id,project_id,environment_id,commit_sha,ref_name,actor,trigger_kind,status,source_config_version,config_snapshot_json,created_at,updated_at)
                 VALUES ('old','p','prod','old','main','owner','manual','active',1,'{}','now','now'),
                        ('new','p','prod','new','main','owner','manual','ready',1,'{}','now','now');
             INSERT INTO deployments(id,release_id,environment_id,engine,runtime_name,status,active,created_at,updated_at)
                 VALUES ('running','old','prod','docker','running','active',1,'now','now'),
                        ('candidate','new','prod','docker','candidate','ready',0,'now','now');
             INSERT INTO deployment_services(id,deployment_id,name,internal_port,host_address,host_port)
                 VALUES ('old-web','running','web',8080,'192.0.2.10',22000),('new-web','candidate','web',8080,'192.0.2.10',22001);
             INSERT INTO routes(id,environment_id,deployment_service_id,domain,path,created_at,updated_at)
                 VALUES ('r','prod','old-web','app.example.test','/','now','now');
             INSERT INTO release_images(id,release_id,service_name,image_tag,image_digest,platform_image_digest,created_at)
                 VALUES ('i','new','web','tag','index','platform','now');
             INSERT INTO health_checks(deployment_id,check_type,target,status,status_code,checked_at)
                 VALUES ('candidate','readiness','http://name:secret@192.0.2.10:22001/health?token=hidden','failed',503,'now'),
                        ('candidate','readiness','http://name:secret@192.0.2.10:22001/health?token=hidden','passed',200,'now');",
        ).execute(&db).await.unwrap();

        let evidence = docker_evidence(&db, Some("new")).await.unwrap();
        assert_eq!(evidence["images"][0]["digest"], "platform");
        assert_eq!(
            evidence["readiness"],
            json!([{
                "target":"http://192.0.2.10:22001","status":"passed","status_code":200,
            }])
        );
        let routes = docker_route_changes(&db, "prod", "new").await.unwrap();
        assert_eq!(routes[0]["running"], "192.0.2.10:22000");
        assert_eq!(routes[0]["candidate"], "192.0.2.10:22001");
    }

    #[test]
    fn compares_snapshot_bindings_without_exposing_values_or_secret_ids() {
        let baseline = docker_variables(r#"[{"runtime_name":"A","secret_id":"one"},{"runtime_name":"C","secret_id":"two","use_at_build":1}]"#).unwrap();
        let candidate = docker_variables(
            r#"[{"runtime_name":"A","secret_id":"three"},{"runtime_name":"B","secret_id":"two"}]"#,
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(diff(&baseline, &candidate)).unwrap(),
            json!([
                {"name":"A","kind":"changed"},{"name":"B","kind":"added"},{"name":"C","kind":"removed"},
            ])
        );
        assert!(docker_variables("unavailable").is_none());
    }

    #[test]
    fn extracts_only_images_from_rendered_workloads() {
        let rendered = r#"
---
kind: Deployment
metadata:
  labels: {app.kubernetes.io/component: web}
spec:
  template:
    spec:
      containers:
        - image: repo@sha256:example
          env: [{name: TEST, value: private}]
---
kind: Secret
metadata: {name: ignored}
data: {private: test}
"#;
        assert_eq!(
            image_map(rendered).unwrap(),
            BTreeMap::from([("web".into(), "repo@sha256:example".into())])
        );
    }
}
