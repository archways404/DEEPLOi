use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sqlx::SqliteConnection;

use crate::application_manifest::{ApplicationManifest, ApplicationPlan, ServiceRole};

pub(crate) const INGRESS: &str = "deplj-preview-https";

struct RouteConfig {
    domain: String,
    class: String,
    controller_namespace: String,
    issuer: String,
    component: String,
    port: String,
}

fn label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 63
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value.as_bytes()[value.len() - 1].is_ascii_alphanumeric()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn domain(value: &str) -> bool {
    value.len() <= 253 && value.contains('.') && value.split('.').all(label)
}

pub(crate) async fn add_to_plan(
    db: &mut SqliteConnection,
    environment: &str,
    manifest: &str,
    plan: &mut ApplicationPlan,
) -> Result<()> {
    let projects = std::env::var("DEPLJ_PREVIEW_HTTPS_PROJECTS").unwrap_or_default();
    if projects.trim().is_empty() || !plan.namespace.starts_with("deplj-pr-") {
        return Ok(());
    }
    let project: Option<String> = sqlx::query_scalar(
        "SELECT b.project_id FROM branch_previews b JOIN environments e ON e.id=b.environment_id
         WHERE b.environment_id=? AND b.pull_request_number IS NOT NULL AND b.expires_at>unixepoch()
           AND b.cleanup_job_id IS NULL AND e.kubernetes_namespace=?",
    )
    .bind(environment)
    .bind(&plan.namespace)
    .fetch_optional(db)
    .await?;
    if !project
        .as_deref()
        .is_some_and(|id| projects.split(',').any(|allowed| allowed.trim() == id))
    {
        return Ok(());
    }
    let setting = |name| {
        std::env::var(name).with_context(|| format!("{name} is required for HTTPS previews"))
    };
    let endpoint =
        std::env::var("DEPLJ_PREVIEW_HTTPS_ENDPOINT").unwrap_or_else(|_| "web:http".into());
    let (component, port) = endpoint
        .split_once(':')
        .context("Use component:port for DEPLJ_PREVIEW_HTTPS_ENDPOINT")?;
    let config = RouteConfig {
        domain: setting("DEPLJ_PREVIEW_HTTPS_DOMAIN")?,
        class: setting("DEPLJ_PREVIEW_HTTPS_CLASS")?,
        controller_namespace: setting("DEPLJ_PREVIEW_HTTPS_CONTROLLER_NAMESPACE")?,
        issuer: setting("DEPLJ_PREVIEW_HTTPS_ISSUER")?,
        component: component.into(),
        port: port.into(),
    };
    let route = resources(&config, manifest, plan)?;
    plan.isolation.network_policy.ingress =
        "Same application and the configured HTTPS ingress controller on the selected preview port";
    plan.isolation
        .network_policy
        .public_components
        .push(config.component);

    for resource in route {
        plan.append_managed_resource(resource)?;
    }
    Ok(())
}

fn resources(config: &RouteConfig, manifest: &str, plan: &ApplicationPlan) -> Result<[Value; 2]> {
    let host = format!("{}.{}", plan.namespace, config.domain);
    ensure!(
        domain(&host)
            && domain(&config.domain)
            && [
                &config.class,
                &config.controller_namespace,
                &config.issuer,
                &config.component,
                &config.port,
            ]
            .into_iter()
            .all(|entry| label(entry)),
        "HTTPS preview configuration has an invalid DNS name or resource name"
    );
    ensure!(
        plan.namespace.starts_with("deplj-pr-") && plan.namespace != config.controller_namespace,
        "HTTPS routes require an isolated pull request preview namespace"
    );
    let application: ApplicationManifest = serde_yaml::from_str(manifest)?;
    let port = application.spec.services.iter()
        .find(|service| service.name == config.component && service.role == ServiceRole::Stateless)
        .and_then(|service| service.ports.iter().find(|port| port.name == config.port && !port.public))
        .context("The reviewed preview must define the configured stateless component and its internal HTTP port")?;
    let service = format!("{}-{}", plan.application, config.component);
    let labels =
        json!({"app.kubernetes.io/name":plan.application,"app.kubernetes.io/managed-by":"deplj"});
    let ingress = json!({
        "apiVersion":"networking.k8s.io/v1","kind":"Ingress",
        "metadata":{"name":INGRESS,"namespace":plan.namespace,"labels":labels,
            "annotations":{"cert-manager.io/cluster-issuer":config.issuer}},
        "spec":{"ingressClassName":config.class,
            "tls":[{"hosts":[host],"secretName":INGRESS}],
            "rules":[{"host":host,"http":{"paths":[{"path":"/","pathType":"Prefix",
                "backend":{"service":{"name":service,"port":{"name":port.name}}}}]}}]},
    });
    let policy = json!({
        "apiVersion":"networking.k8s.io/v1","kind":"NetworkPolicy",
        "metadata":{"name":INGRESS,"namespace":plan.namespace,"labels":labels},
        "spec":{"podSelector":{"matchLabels":{"app.kubernetes.io/name":plan.application,"app.kubernetes.io/component":config.component}},
            "policyTypes":["Ingress"],
            "ingress":[{"from":[{"namespaceSelector":{"matchLabels":{"kubernetes.io/metadata.name":config.controller_namespace}}}],
                "ports":[{"protocol":"TCP","port":port.container_port}]}]},
    });
    Ok([ingress, policy])
}

pub(crate) fn reviewed_url(manifest: &str, namespace: &str) -> Result<Option<String>> {
    use serde::Deserialize;

    let items = serde_yaml::Deserializer::from_str(manifest)
        .map(Value::deserialize)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(observed_url(&json!({"items":items}), namespace))
}

pub(crate) fn observed_url(document: &Value, namespace: &str) -> Option<String> {
    let item = document["items"].as_array()?.iter().find(|resource| {
        resource["kind"] == "Ingress"
            && resource["metadata"]["name"] == INGRESS
            && resource["metadata"]["namespace"] == namespace
    })?;
    let host = item.pointer("/spec/rules/0/host")?.as_str()?;
    (domain(host)
        && host
            .split_once('.')
            .is_some_and(|(label, _)| label == namespace)
        && item.pointer("/spec/tls/0/hosts/0")?.as_str()? == host
        && item.pointer("/spec/tls/0/secretName")?.as_str()? == INGRESS)
        .then(|| format!("https://{host}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_targets_only_the_selected_service_and_ingress_namespace() {
        let manifest = format!(
            r#"
apiVersion: deplj.io/v1alpha1
kind: Application
metadata:
  name: app
  namespace: deplj-pr-test
spec:
  services:
    - name: web
      image: "example/app@sha256:{}"
      ports: [{{name: http, containerPort: 8080}}]
"#,
            "a".repeat(64)
        );
        let plan = crate::application_manifest::parse_and_plan(&manifest).unwrap();
        let config = RouteConfig {
            domain: "preview.example.test".into(),
            class: "nginx".into(),
            controller_namespace: "ingress-nginx".into(),
            issuer: "preview-issuer".into(),
            component: "web".into(),
            port: "http".into(),
        };
        let [ingress, policy] = resources(&config, &manifest, &plan).unwrap();
        assert_eq!(
            ingress
                .pointer("/spec/rules/0/http/paths/0/backend/service/name")
                .unwrap(),
            "app-web"
        );
        assert_eq!(policy.pointer("/spec/ingress/0/from/0/namespaceSelector/matchLabels/kubernetes.io~1metadata.name").unwrap(), "ingress-nginx");
        assert_eq!(
            observed_url(&json!({"items":[ingress]}), "deplj-pr-test").as_deref(),
            Some("https://deplj-pr-test.preview.example.test")
        );
        assert!(!domain("test.example/escape"));
    }
}
