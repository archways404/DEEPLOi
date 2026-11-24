use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::Row;
use uuid::Uuid;

use crate::AppState;

const OWNER: &str = "deplj";

#[derive(Debug, Clone)]
struct RouteTarget {
    id: String,
    domain: String,
    path: String,
    service_name: String,
    tls_mode: String,
    certificate_ref: Option<String>,
    dns_mode: String,
    dns_value: Option<String>,
    protection_mode: String,
    service_id: String,
    address: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReconcileResult {
    pub ingress_name: String,
    pub domain: String,
    pub phase: String,
    pub changed: bool,
    pub generation: Option<i64>,
    pub observed_generation: Option<i64>,
    pub config_hash: Option<String>,
    pub routes: Vec<String>,
}

#[derive(Debug, Clone)]
struct Integration {
    id: String,
    base_url: String,
    token: String,
}

pub async fn reconcile_environment_routes(
    state: &AppState,
    environment_id: &str,
    release_id: &str,
) -> Result<Vec<ReconcileResult>> {
    let targets = load_targets(state, environment_id, release_id).await?;
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    let integration = load_integration(state).await?;
    let mut by_domain = BTreeMap::<String, Vec<RouteTarget>>::new();
    for target in targets {
        by_domain
            .entry(target.domain.clone())
            .or_default()
            .push(target);
    }

    let mut results = Vec::with_capacity(by_domain.len());
    for (domain, mut routes) in by_domain {
        routes.sort_by(|left, right| left.path.cmp(&right.path));
        match reconcile_domain(state, &integration, &domain, &routes, false).await {
            Ok(result) => results.push(result),
            Err(error) => {
                mark_routes_error(state, &routes, &error.to_string()).await?;
                return Err(error);
            }
        }
    }
    Ok(results)
}

pub async fn preview_environment_routes(
    state: &AppState,
    environment_id: &str,
    release_id: &str,
) -> Result<Vec<Value>> {
    let targets = load_targets(state, environment_id, release_id).await?;
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    let integration = load_integration(state).await?;
    let mut by_domain = BTreeMap::<String, Vec<RouteTarget>>::new();
    for target in targets {
        by_domain
            .entry(target.domain.clone())
            .or_default()
            .push(target);
    }
    let mut previews = Vec::with_capacity(by_domain.len());
    for (domain, mut routes) in by_domain {
        routes.sort_by(|left, right| left.path.cmp(&right.path));
        let (_, payload, _) = build_ingress(&domain, &routes)?;
        let name = ingress_name(&domain);
        let response = send_upsert(state, &integration, &name, &payload, true).await?;
        previews.push(response);
    }
    Ok(previews)
}

pub async fn remove_route(state: &AppState, route_id: &str) -> Result<Option<ReconcileResult>> {
    let route = sqlx::query("SELECT environment_id,domain FROM routes WHERE id=?")
        .bind(route_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| anyhow::anyhow!("route {route_id} was not found"))?;
    let environment_id: String = route.get("environment_id");
    let domain: String = route.get("domain");
    let integration = load_integration(state).await?;
    let remaining: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM routes WHERE environment_id=? AND domain=? AND id<>?",
    )
    .bind(&environment_id)
    .bind(&domain)
    .bind(route_id)
    .fetch_one(&state.db)
    .await?;
    if remaining == 0 {
        delete_ingress(state, &integration, &domain).await?;
        return Ok(None);
    }

    let release_id: String = sqlx::query_scalar(
        "SELECT release_id FROM deployments WHERE environment_id=? AND active=1 ORDER BY updated_at DESC LIMIT 1",
    )
    .bind(&environment_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| anyhow::anyhow!("route {route_id} has no active deployment to reconcile"))?;
    let routes = load_targets(state, &environment_id, &release_id)
        .await?
        .into_iter()
        .filter(|route| route.id != route_id)
        .collect::<Vec<_>>();
    Ok(Some(
        reconcile_domain(state, &integration, &domain, &routes, false).await?,
    ))
}

async fn load_targets(
    state: &AppState,
    environment_id: &str,
    release_id: &str,
) -> Result<Vec<RouteTarget>> {
    let deployment_id: String = sqlx::query_scalar(
        "SELECT id FROM deployments WHERE release_id=? AND environment_id=? ORDER BY created_at DESC LIMIT 1",
    )
    .bind(release_id)
    .bind(environment_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| anyhow::anyhow!("release has no deployable runtime"))?;

    let rows = sqlx::query(
        "SELECT id,domain,path,service_name,tls_mode,certificate_ref,dns_mode,dns_value,protection_mode FROM routes WHERE environment_id=? ORDER BY domain,path",
    )
    .bind(environment_id)
    .fetch_all(&state.db)
    .await?;
    let services = sqlx::query(
        "SELECT id,name,host_address,host_port FROM deployment_services WHERE deployment_id=? ORDER BY name",
    )
    .bind(&deployment_id)
    .fetch_all(&state.db)
    .await?;

    let mut service_map = BTreeMap::new();
    for service in services {
        let name: String = service.get("name");
        let host: String = service.get("host_address");
        let port: i64 = service.get("host_port");
        service_map.insert(
            name,
            (
                service.get::<String, _>("id"),
                format_backend_address(&host, port)?,
            ),
        );
    }

    let only_service = (service_map.len() == 1)
        .then(|| service_map.keys().next().cloned())
        .flatten();
    let mut targets = Vec::with_capacity(rows.len());
    for row in rows {
        let route_id: String = row.get("id");
        let protection: String = row.get("protection_mode");
        if protection != "public" {
            bail!("route {route_id} requires a verified VoidAuth workflow before traffic can move");
        }
        let configured = row.get::<Option<String>, _>("service_name");
        let service_name = configured.or_else(|| only_service.clone()).ok_or_else(|| {
            anyhow::anyhow!("route {route_id} must select one of the environment's routed services")
        })?;
        let (service_id, address) = service_map.get(&service_name).cloned().ok_or_else(|| {
            anyhow::anyhow!(
                "route {route_id} targets service '{service_name}', which is not present in release {release_id}"
            )
        })?;
        targets.push(RouteTarget {
            id: route_id,
            domain: row.get("domain"),
            path: row.get("path"),
            service_name,
            tls_mode: row.get("tls_mode"),
            certificate_ref: row.get("certificate_ref"),
            dns_mode: row.get("dns_mode"),
            dns_value: row.get("dns_value"),
            protection_mode: protection,
            service_id,
            address,
        });
    }
    Ok(targets)
}

async fn load_integration(state: &AppState) -> Result<Integration> {
    let row = sqlx::query(
        "SELECT id,base_url FROM integrations WHERE kind='nginx_ui' AND status='connected' ORDER BY updated_at DESC LIMIT 1",
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| {
        anyhow::anyhow!(
            "connect and test an Nginx UI service token with api:write before promoting routed releases"
        )
    })?;
    let id: String = row.get("id");
    let base_url = row
        .get::<Option<String>, _>("base_url")
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("Nginx UI base URL is missing"))?;
    let secret = sqlx::query(
        "SELECT s.nonce,s.ciphertext FROM secrets s JOIN integration_secrets x ON x.secret_id=s.id WHERE x.integration_id=? AND x.purpose='credential'",
    )
    .bind(&id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| anyhow::anyhow!("Nginx UI service token is missing"))?;
    let plain = state
        .vault
        .decrypt(secret.get("nonce"), secret.get("ciphertext"))?;
    let token = String::from_utf8(plain.to_vec()).context("Nginx UI service token is not UTF-8")?;
    Ok(Integration {
        id,
        base_url: base_url.trim_end_matches('/').to_owned(),
        token,
    })
}

async fn reconcile_domain(
    state: &AppState,
    integration: &Integration,
    domain: &str,
    routes: &[RouteTarget],
    dry_run: bool,
) -> Result<ReconcileResult> {
    let (name, payload, content_hash) = build_ingress(domain, routes)?;
    let response = send_upsert(state, integration, &name, &payload, dry_run).await?;
    let phase = response
        .pointer("/status/phase")
        .and_then(Value::as_str)
        .unwrap_or("Unknown")
        .to_owned();
    let generation = response.get("generation").and_then(Value::as_i64);
    let observed_generation = response
        .pointer("/status/observed_generation")
        .and_then(Value::as_i64);
    if phase != "Ready" || generation != observed_generation {
        let condition = response
            .pointer("/status/conditions")
            .and_then(Value::as_array)
            .and_then(|items| {
                items
                    .iter()
                    .find(|item| item.get("status") == Some(&Value::Bool(false)))
            })
            .and_then(|item| item.get("message").or_else(|| item.get("reason")))
            .and_then(Value::as_str)
            .unwrap_or("Nginx UI did not report an applied, ready ingress");
        bail!("ingress {name} is {phase}: {condition}");
    }

    let config_hash = response
        .pointer("/status/config_hash")
        .and_then(Value::as_str)
        .map(str::to_owned);
    persist_observed(
        state,
        integration,
        &name,
        routes,
        &content_hash,
        &response,
        config_hash.as_deref(),
    )
    .await?;
    Ok(ReconcileResult {
        ingress_name: name,
        domain: domain.to_owned(),
        phase,
        changed: true,
        generation,
        observed_generation,
        config_hash,
        routes: routes.iter().map(|route| route.id.clone()).collect(),
    })
}

async fn send_upsert(
    state: &AppState,
    integration: &Integration,
    name: &str,
    payload: &Value,
    dry_run: bool,
) -> Result<Value> {
    let mut url = format!("{}/api/ingresses/{}?wait=30s", integration.base_url, name);
    if dry_run {
        url.push_str("&dry_run=1");
    }
    let response = state
        .http
        .put(url)
        .bearer_auth(&integration.token)
        .header("Accept", "application/json")
        .json(payload)
        .send()
        .await
        .context("contacting Nginx UI")?;
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .context("reading Nginx UI response")?;
    let value = serde_json::from_slice::<Value>(&bytes).unwrap_or_else(|_| {
        json!({"message": String::from_utf8_lossy(&bytes).chars().take(512).collect::<String>()})
    });
    if !status.is_success() {
        let message = value
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Nginx UI rejected the ingress");
        bail!("Nginx UI returned HTTP {status}: {message}");
    }
    Ok(value)
}

async fn delete_ingress(state: &AppState, integration: &Integration, domain: &str) -> Result<()> {
    let name = ingress_name(domain);
    let url = format!(
        "{}/api/ingresses/{name}?owner={OWNER}&purge_cert=0",
        integration.base_url
    );
    let response = state
        .http
        .delete(url)
        .bearer_auth(&integration.token)
        .header("Accept", "application/json")
        .send()
        .await
        .context("contacting Nginx UI to delete an ingress")?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(());
    }
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .context("reading the Nginx UI delete response")?;
    if !status.is_success() {
        let value = serde_json::from_slice::<Value>(&bytes).unwrap_or_else(|_| {
            json!({"message": String::from_utf8_lossy(&bytes).chars().take(512).collect::<String>()})
        });
        let message = value
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Nginx UI rejected the ingress deletion");
        bail!("Nginx UI returned HTTP {status}: {message}");
    }
    Ok(())
}

fn build_ingress(domain: &str, routes: &[RouteTarget]) -> Result<(String, Value, String)> {
    if routes.is_empty() {
        bail!("an ingress requires at least one route");
    }
    let first = &routes[0];
    for route in routes {
        if route.domain != domain
            || route.tls_mode != first.tls_mode
            || route.certificate_ref != first.certificate_ref
            || route.dns_mode != first.dns_mode
            || route.dns_value != first.dns_value
            || route.protection_mode != first.protection_mode
        {
            bail!("all routes for {domain} must share TLS, DNS, and access-policy settings");
        }
    }

    let mut services = BTreeMap::<String, (String, String)>::new();
    for route in routes {
        services
            .entry(route.service_name.clone())
            .or_insert_with(|| (backend_name(&route.service_name), route.address.clone()));
    }
    let mut names = BTreeSet::new();
    if services
        .values()
        .any(|(name, _)| !names.insert(name.clone()))
    {
        bail!("routed service names collide after Nginx normalization");
    }
    let backends = services
        .iter()
        .map(|(_, (name, address))| {
            json!({
                "name": name,
                "lb": "round_robin",
                "keepalive": 16,
                "servers": [{
                    "address": address,
                    "weight": 1,
                    "max_fails": 2,
                    "fail_timeout": "10s",
                    "down": false,
                    "backup": false
                }]
            })
        })
        .collect::<Vec<_>>();
    let route_specs = routes
        .iter()
        .map(|route| {
            let backend = &services[&route.service_name].0;
            json!({
                "path_prefix": route.path,
                "backend": backend,
                "websocket": true,
                "read_timeout": "300s",
                "send_timeout": "300s",
                "client_max_body_size": "64m",
                "allow_cidrs": []
            })
        })
        .collect::<Vec<_>>();
    let tls = tls_spec(first)?;
    let spec = json!({
        "hosts": [domain],
        "backends": backends,
        "routes": route_specs,
        "tls": tls,
        "policy": {"allow_cidrs": [], "client_max_body_size": "64m", "extra_headers": []}
    });
    let name = ingress_name(domain);
    let payload = json!({
        "owner": OWNER,
        "external_id": format!("deplj-domain:{domain}"),
        "labels": {"managed-by": "deplj"},
        "namespace_id": 0,
        "force": false,
        "spec": spec
    });
    let canonical = serde_json::to_vec(&payload)?;
    let content_hash = hex::encode(Sha256::digest(canonical));
    Ok((name, payload, content_hash))
}

fn tls_spec(route: &RouteTarget) -> Result<Value> {
    match route.tls_mode.as_str() {
        "none" => Ok(json!({"mode":"none","redirect_https":false,"hsts":false})),
        "acme" => {
            let challenge = if route.dns_mode == "dns01" {
                "dns01"
            } else {
                "http01"
            };
            let credential = if challenge == "dns01" {
                route
                    .dns_value
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("DNS-01 requires a Nginx UI DNS credential ID"))?
                    .parse::<i64>()
                    .context("DNS credential ID must be numeric")?
            } else {
                0
            };
            Ok(json!({
                "mode":"acme","cert_id":0,"key_type":"2048","challenge":challenge,
                "dns_credential_id":credential,"acme_user_id":0,"redirect_https":true,"hsts":true
            }))
        }
        "existing" | "cert" => {
            let cert_id = route
                .certificate_ref
                .as_deref()
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| anyhow::anyhow!("existing TLS requires a Nginx UI certificate ID"))?
                .parse::<i64>()
                .context("certificate ID must be numeric")?;
            Ok(json!({"mode":"cert","cert_id":cert_id,"redirect_https":true,"hsts":true}))
        }
        mode => bail!("unsupported TLS mode '{mode}'"),
    }
}

async fn persist_observed(
    state: &AppState,
    integration: &Integration,
    ingress_name: &str,
    routes: &[RouteTarget],
    content_hash: &str,
    observed: &Value,
    config_hash: Option<&str>,
) -> Result<()> {
    let external_id = format!("nginx-ui:ingress:{ingress_name}");
    let now = Utc::now().to_rfc3339();
    let mut tx = state.db.begin().await?;
    sqlx::query("INSERT INTO external_resources(id,integration_id,resource_type,external_id,owner_marker,content_hash,observed_json,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?,?) ON CONFLICT(integration_id,resource_type,external_id) DO UPDATE SET owner_marker=excluded.owner_marker,content_hash=excluded.content_hash,observed_json=excluded.observed_json,updated_at=excluded.updated_at")
        .bind(Uuid::now_v7().to_string()).bind(&integration.id).bind("nginx_ui_ingress").bind(&external_id).bind(OWNER).bind(content_hash).bind(observed.to_string()).bind(&now).bind(&now).execute(&mut *tx).await?;
    for route in routes {
        sqlx::query("UPDATE routes SET deployment_service_id=?,external_resource_id=?,observed_state_json=?,status='active',content_hash=?,updated_at=? WHERE id=?")
            .bind(&route.service_id).bind(&external_id).bind(observed.to_string()).bind(config_hash.unwrap_or(content_hash)).bind(&now).bind(&route.id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn mark_routes_error(state: &AppState, routes: &[RouteTarget], message: &str) -> Result<()> {
    let observed =
        json!({"phase":"Error","message":message.chars().take(1024).collect::<String>()});
    let now = Utc::now().to_rfc3339();
    for route in routes {
        sqlx::query(
            "UPDATE routes SET status='error',observed_state_json=?,updated_at=? WHERE id=?",
        )
        .bind(observed.to_string())
        .bind(&now)
        .bind(&route.id)
        .execute(&state.db)
        .await?;
    }
    Ok(())
}

fn ingress_name(domain: &str) -> String {
    let hash = hex::encode(Sha256::digest(domain.as_bytes()));
    format!("deplj-{}", &hash[..16])
}

fn backend_name(service: &str) -> String {
    let normalized = service
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>();
    let trimmed = normalized.trim_matches('-');
    if trimmed.is_empty() {
        "app".into()
    } else {
        trimmed.chars().take(16).collect()
    }
}

fn format_backend_address(host: &str, port: i64) -> Result<String> {
    if !(1..=65535).contains(&port) {
        bail!("deployment service has an invalid host port");
    }
    let host = host.trim();
    if host.is_empty() || host.contains(['/', '\\', ' ', '#', '?']) {
        bail!("deployment service has an invalid host address");
    }
    if host.contains(':') && !host.starts_with('[') {
        Ok(format!("[{host}]:{port}"))
    } else {
        Ok(format!("{host}:{port}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(path: &str, service: &str) -> RouteTarget {
        RouteTarget {
            id: format!("route-{service}"),
            domain: "app.example.com".into(),
            path: path.into(),
            service_name: service.into(),
            tls_mode: "acme".into(),
            certificate_ref: None,
            dns_mode: "none".into(),
            dns_value: None,
            protection_mode: "public".into(),
            service_id: format!("service-{service}"),
            address: "127.0.0.1:24001".into(),
        }
    }

    #[test]
    fn ingress_spec_groups_paths_and_services_for_one_host() {
        let (_, payload, hash) = build_ingress(
            "app.example.com",
            &[route("/", "web"), route("/api", "api")],
        )
        .unwrap();
        assert_eq!(payload["owner"], "deplj");
        assert_eq!(payload["force"], false);
        assert_eq!(payload["spec"]["hosts"][0], "app.example.com");
        assert_eq!(payload["spec"]["backends"].as_array().unwrap().len(), 2);
        assert_eq!(payload["spec"]["routes"].as_array().unwrap().len(), 2);
        assert_eq!(hash.len(), 64);
    }

    #[test]
    fn existing_tls_requires_a_numeric_certificate_id() {
        let mut target = route("/", "web");
        target.tls_mode = "existing".into();
        assert!(build_ingress("app.example.com", &[target.clone()]).is_err());
        target.certificate_ref = Some("31".into());
        assert_eq!(
            build_ingress("app.example.com", &[target]).unwrap().1["spec"]["tls"]["cert_id"],
            31
        );
    }

    #[test]
    fn backend_addresses_are_bounded_and_ipv6_is_bracketed() {
        assert_eq!(
            format_backend_address("127.0.0.1", 8080).unwrap(),
            "127.0.0.1:8080"
        );
        assert_eq!(format_backend_address("::1", 8080).unwrap(), "[::1]:8080");
        assert!(format_backend_address("host/path", 8080).is_err());
    }
}
