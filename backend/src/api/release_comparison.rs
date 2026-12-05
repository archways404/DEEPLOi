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

async fn docker(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = require_auth_with_demo_policy(&headers, &state, false, false).await?;
    let row = sqlx::query(
        "SELECT r.commit_sha, r.secret_names_json, r.config_snapshot_json,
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
