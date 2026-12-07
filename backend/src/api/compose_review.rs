use std::collections::BTreeSet;

use axum::{Json, Router, extract::State, http::HeaderMap, routing::post};
use serde::{Deserialize, Serialize};
use serde_yaml::Value;

use super::{ApiError, ApiResult, require_auth};
use crate::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/compose/review", post(review))
}

#[derive(Deserialize)]
struct ReviewInput {
    compose: String,
    #[serde(default)]
    supplied_variables: Vec<String>,
}

#[derive(Serialize)]
struct Review {
    services: Vec<Service>,
    variables_to_check: BTreeSet<String>,
    stack_notes: Vec<&'static str>,
}

#[derive(Serialize)]
struct Service {
    name: String,
    ports: Vec<String>,
    bind_mounts: Vec<String>,
    named_volumes: Vec<String>,
    notes: Vec<&'static str>,
}

async fn review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ReviewInput>,
) -> ApiResult<Json<Review>> {
    require_auth(&headers, &state, true).await?;
    inspect(input).map(Json)
}

fn inspect(input: ReviewInput) -> ApiResult<Review> {
    if input.compose.len() > 128 * 1024 || input.supplied_variables.len() > 256 {
        return Err(ApiError::bad_request(
            "The Compose review input is too large",
        ));
    }
    let mut compose: Value = serde_yaml::from_str(&input.compose)
        .map_err(|_| ApiError::bad_request("Enter a single valid Compose YAML document"))?;
    compose
        .apply_merge()
        .map_err(|_| ApiError::bad_request("Could not resolve Compose YAML anchors"))?;
    let services = compose["services"]
        .as_mapping()
        .filter(|services| !services.is_empty() && services.len() <= 100)
        .ok_or_else(|| {
            ApiError::bad_request("Compose YAML must describe between 1 and 100 services")
        })?;
    let mut variables = BTreeSet::new();
    collect_variables(&compose, &mut variables);
    let services = services
        .iter()
        .map(|(name, spec)| {
            let name = name
                .as_str()
                .filter(|name| !name.is_empty() && name.len() <= 128)
                .ok_or_else(|| ApiError::bad_request("Compose has an invalid service name"))?;
            if !spec.is_mapping() {
                return Err(ApiError::bad_request(
                    "Each Compose service needs a mapping",
                ));
            }
            Ok(inspect_service(name, spec, &mut variables))
        })
        .collect::<ApiResult<Vec<_>>>()?;
    let supplied: BTreeSet<_> = input
        .supplied_variables
        .iter()
        .filter_map(|name| variable_name(name.trim()).filter(|parsed| *parsed == name.trim()))
        .collect();
    variables.retain(|name| !supplied.contains(name.as_str()));
    let mut stack_notes = Vec::new();
    if !compose["include"].is_null() {
        stack_notes.push("Review included Compose files separately.");
    }
    if ["networks", "volumes"].iter().any(|key| {
        compose[*key].as_mapping().is_some_and(|resources| {
            resources.values().any(|resource| {
                !resource["external"].is_null() && resource["external"].as_bool() != Some(false)
            })
        })
    }) {
        stack_notes.push("Plan replacements for external networks and volumes before migration.");
    }
    Ok(Review {
        services,
        variables_to_check: variables,
        stack_notes,
    })
}

fn inspect_service(name: &str, spec: &Value, variables: &mut BTreeSet<String>) -> Service {
    let mut service = Service {
        name: name.into(),
        ports: Vec::new(),
        bind_mounts: Vec::new(),
        named_volumes: Vec::new(),
        notes: Vec::new(),
    };
    if let Some(ports) = spec["ports"].as_sequence() {
        for port in ports {
            if let Some(target) = scalar(&port["target"]) {
                let published = scalar(&port["published"]).unwrap_or_else(|| "dynamic".into());
                let host = port["host_ip"].as_str().unwrap_or("all interfaces");
                let protocol = port["protocol"].as_str().unwrap_or("tcp");
                service
                    .ports
                    .push(format!("{host} / {published} → {target}/{protocol}"));
            } else if let Some(port) = scalar(port) {
                service.ports.push(port);
            }
        }
        if !ports.is_empty() {
            service
                .notes
                .push("Replace published ports with reviewed routes or managed port mappings.");
        }
    }
    if let Some(mounts) = spec["volumes"].as_sequence() {
        for mount in mounts {
            if let Some(raw) = mount.as_str() {
                if let Some((source, _)) = raw.split_once(':') {
                    if source.starts_with(['/', '.', '~', '$']) {
                        service.bind_mounts.push(raw.into());
                    } else {
                        service.named_volumes.push(raw.into());
                    }
                }
            } else if let Some(source) = mount["source"].as_str() {
                let target = mount["target"].as_str().unwrap_or_default();
                match mount["type"].as_str() {
                    Some("bind") => service.bind_mounts.push(format!("{source} → {target}")),
                    Some("volume") => service.named_volumes.push(format!("{source} → {target}")),
                    _ => {}
                }
            }
        }
    }
    if !service.bind_mounts.is_empty() {
        service.notes.push("Move host-bound data to supported storage and test a restore before switching traffic.");
    }
    if !service.named_volumes.is_empty() {
        service
            .notes
            .push("Plan a data copy for existing volumes before mounting fresh storage.");
    }
    if spec["build"].is_null()
        && spec["image"]
            .as_str()
            .is_none_or(|image| crate::domain::image_digest(image).is_none())
    {
        service
            .notes
            .push("Pin the service image to an immutable digest before deploying.");
    }
    if spec["privileged"].as_bool() == Some(true)
        || ["devices", "cap_add", "network_mode", "pid", "ipc"]
            .iter()
            .any(|key| !spec[*key].is_null())
    {
        service.notes.push(
            "Review host permissions and namespace settings against the managed Compose policy.",
        );
    }
    if ["env_file", "extends", "secrets", "configs"]
        .iter()
        .any(|key| !spec[*key].is_null())
    {
        service.notes.push(
            "Review external files and dependencies, and re-enter credentials as managed secrets.",
        );
    }
    if let Some(environment) = spec["environment"].as_mapping() {
        for (key, value) in environment {
            if let Some(key) = key.as_str().filter(|_| value.is_null()) {
                variables.insert(key.into());
            }
        }
    }
    if let Some(environment) = spec["environment"].as_sequence() {
        variables.extend(
            environment
                .iter()
                .filter_map(Value::as_str)
                .filter(|item| !item.contains('='))
                .map(str::to_owned),
        );
    }
    service
}

fn scalar(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::to_owned)
        .or_else(|| value.as_u64().map(|number| number.to_string()))
}

fn variable_name(text: &str) -> Option<&str> {
    let first = text.as_bytes().first()?;
    if *first != b'_' && !first.is_ascii_alphabetic() {
        return None;
    }
    let end = text
        .bytes()
        .take_while(|byte| *byte == b'_' || byte.is_ascii_alphanumeric())
        .count();
    Some(&text[..end])
}

fn collect_variables(value: &Value, variables: &mut BTreeSet<String>) {
    match value {
        Value::Mapping(map) => map
            .values()
            .for_each(|entry| collect_variables(entry, variables)),
        Value::Sequence(items) => items
            .iter()
            .for_each(|entry| collect_variables(entry, variables)),
        Value::String(mut_text) => {
            let mut text = mut_text.as_str();
            while let Some((_, rest)) = text.split_once('$') {
                if let Some(escaped) = rest.strip_prefix('$') {
                    text = escaped;
                } else {
                    text = rest.strip_prefix('{').unwrap_or(rest);
                    if let Some(name) = variable_name(text) {
                        variables.insert(name.to_owned());
                        text = &text[name.len()..];
                    }
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviews_ports_storage_and_missing_variable_names_without_environment_values() {
        let review = inspect(ReviewInput {
            compose: r#"
x-common: &common
  environment: [INHERITED, "TOKEN=do-not-return", "URL=${HOST}:${PORT:-8080}", "COST=$$CASH"]
services:
  app:
    <<: *common
    ports:
      - "8080:80"
      - {target: 443, published: 8443, host_ip: "127.0.0.1"}
    volumes:
      - "/srv/data:/data"
      - {type: volume, source: app-data, target: "/state"}
"#
            .into(),
            supplied_variables: vec!["HOST".into()],
        })
        .unwrap();
        assert_eq!(
            review.variables_to_check,
            ["INHERITED".into(), "PORT".into()].into()
        );
        let serialized = serde_json::to_string(&review).unwrap();
        assert!(!serialized.contains("do-not-return"));
        assert_eq!(review.services[0].ports.len(), 2);
        assert_eq!(review.services[0].bind_mounts, ["/srv/data:/data"]);
        assert_eq!(review.services[0].named_volumes, ["app-data → /state"]);
    }
}
