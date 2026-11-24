use std::collections::{BTreeMap, HashSet};

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplicationManifest {
    pub api_version: String,
    pub kind: String,
    pub metadata: ApplicationMetadata,
    pub spec: ApplicationSpec,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplicationMetadata {
    pub name: String,
    #[serde(default = "default_namespace")]
    pub namespace: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplicationSpec {
    pub services: Vec<ServiceSpec>,
    #[serde(default)]
    pub migrations: Vec<MigrationSpec>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceSpec {
    pub name: String,
    pub image: String,
    #[serde(default)]
    pub role: ServiceRole,
    #[serde(default = "default_replicas")]
    pub replicas: u16,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub ports: Vec<ServicePort>,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    #[serde(default)]
    pub secrets: Vec<SecretReference>,
    pub storage: Option<StorageSpec>,
    pub health: Option<HealthSpec>,
}

#[derive(Debug, Default, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServiceRole {
    #[default]
    Stateless,
    Stateful,
    Database,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServicePort {
    pub name: String,
    pub container_port: u16,
    #[serde(default)]
    pub public: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SecretReference {
    pub env: String,
    pub secret: String,
    pub key: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageSpec {
    pub size: String,
    pub mount_path: String,
    pub storage_class: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HealthSpec {
    pub path: String,
    pub port: String,
    #[serde(default = "default_health_delay")]
    pub initial_delay_seconds: u16,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MigrationSpec {
    pub name: String,
    pub image: String,
    pub command: Vec<String>,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    #[serde(default)]
    pub secrets: Vec<SecretReference>,
}

#[derive(Debug, Serialize)]
pub struct ApplicationPlan {
    pub application: String,
    pub namespace: String,
    pub production_ready: bool,
    pub components: Vec<ComponentPlan>,
    pub migrations: Vec<String>,
    pub warnings: Vec<String>,
    pub manifest_yaml: String,
}

#[derive(Debug, Serialize)]
pub struct ComponentPlan {
    pub name: String,
    pub role: ServiceRole,
    pub workload: &'static str,
    pub replicas: u16,
    pub persistent: bool,
    pub public_ports: Vec<String>,
    pub update_behavior: &'static str,
}

pub fn parse_and_plan(raw: &str) -> Result<ApplicationPlan> {
    if raw.len() > 512 * 1024 {
        bail!("application manifest must be at most 512 KiB");
    }
    let manifest: ApplicationManifest =
        serde_yaml::from_str(raw).context("application manifest is not valid YAML")?;
    validate(&manifest)?;
    render_plan(manifest)
}

fn validate(manifest: &ApplicationManifest) -> Result<()> {
    if manifest.api_version != "deplj.io/v1alpha1" || manifest.kind != "Application" {
        bail!("manifest must use apiVersion deplj.io/v1alpha1 and kind Application");
    }
    validate_name(&manifest.metadata.name, "application name")?;
    validate_name(&manifest.metadata.namespace, "namespace")?;
    if manifest.spec.services.is_empty() {
        bail!("at least one service is required");
    }
    if manifest.spec.services.len() > 40 {
        bail!("an application may contain at most 40 services");
    }

    let mut names = HashSet::new();
    let storage_size = Regex::new(r"^[1-9][0-9]*(?:Mi|Gi|Ti)$")?;
    for service in &manifest.spec.services {
        validate_name(&service.name, "service name")?;
        if !names.insert(service.name.as_str()) {
            bail!("service names must be unique");
        }
        validate_image(&service.image)?;
        if service.replicas == 0 || service.replicas > 50 {
            bail!("service {} replicas must be between 1 and 50", service.name);
        }
        if service.role != ServiceRole::Stateless && service.replicas != 1 {
            bail!(
                "stateful service {} must use exactly one replica",
                service.name
            );
        }
        if service.role != ServiceRole::Stateless && service.storage.is_none() {
            bail!(
                "stateful service {} requires persistent storage",
                service.name
            );
        }
        if service.role == ServiceRole::Stateless && service.storage.is_some() {
            bail!(
                "service {} declares storage and must use role stateful or database",
                service.name
            );
        }
        for port in &service.ports {
            validate_name(&port.name, "port name")?;
            if port.container_port == 0 {
                bail!("service {} contains an invalid port", service.name);
            }
        }
        validate_env(&service.environment, &service.secrets)?;
        if let Some(storage) = &service.storage {
            if !storage_size.is_match(&storage.size) {
                bail!(
                    "service {} storage size must use Mi, Gi, or Ti",
                    service.name
                );
            }
            if !storage.mount_path.starts_with('/') || storage.mount_path.contains("..") {
                bail!(
                    "service {} storage mountPath must be absolute and safe",
                    service.name
                );
            }
        }
        if let Some(health) = &service.health {
            if !health.path.starts_with('/') || health.path.contains(char::is_whitespace) {
                bail!("service {} health path is invalid", service.name);
            }
            if !service.ports.iter().any(|port| port.name == health.port) {
                bail!("service {} health port does not exist", service.name);
            }
        }
    }
    for service in &manifest.spec.services {
        for dependency in &service.dependencies {
            if dependency == &service.name || !names.contains(dependency.as_str()) {
                bail!("service {} has an invalid dependency", service.name);
            }
        }
    }
    for migration in &manifest.spec.migrations {
        validate_name(&migration.name, "migration name")?;
        validate_image(&migration.image)?;
        if migration.command.is_empty() || migration.command.iter().any(|part| part.is_empty()) {
            bail!("migration {} requires a command array", migration.name);
        }
        validate_env(&migration.environment, &migration.secrets)?;
    }
    Ok(())
}

fn validate_name(value: &str, label: &str) -> Result<()> {
    let valid = Regex::new(r"^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$")?;
    if !valid.is_match(value) {
        bail!("{label} must be a Kubernetes DNS label");
    }
    Ok(())
}

fn validate_image(value: &str) -> Result<()> {
    let valid = Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._/:@+-]{0,254}$")?;
    if !valid.is_match(value) {
        bail!("container image reference is invalid");
    }
    Ok(())
}

fn validate_env(environment: &BTreeMap<String, String>, secrets: &[SecretReference]) -> Result<()> {
    let env_name = Regex::new(r"^[A-Z_][A-Z0-9_]*$")?;
    if environment.keys().any(|name| !env_name.is_match(name))
        || secrets.iter().any(|secret| {
            !env_name.is_match(&secret.env) || secret.secret.is_empty() || secret.key.is_empty()
        })
    {
        bail!("environment and secret names must use container variable syntax");
    }
    Ok(())
}

fn render_plan(manifest: ApplicationManifest) -> Result<ApplicationPlan> {
    let app = manifest.metadata.name;
    let namespace = manifest.metadata.namespace;
    let mut resources = vec![json!({
        "apiVersion":"v1","kind":"Namespace","metadata":{"name":namespace,"labels":{"app.kubernetes.io/managed-by":"deplj"}}
    })];
    let mut components = Vec::new();
    let mut warnings = Vec::new();

    for service in manifest.spec.services {
        if !service.image.contains("@sha256:") {
            warnings.push(format!(
                "{} uses a mutable image reference; pin a digest before production apply",
                service.name
            ));
        }
        let resource_name = format!("{app}-{}", service.name);
        let labels = json!({"app.kubernetes.io/name":app,"app.kubernetes.io/component":service.name,"app.kubernetes.io/managed-by":"deplj"});
        let env = render_env(&service.environment, &service.secrets);
        let ports = service.ports.iter().map(|port|json!({"name":port.name,"containerPort":port.container_port,"protocol":"TCP"})).collect::<Vec<_>>();
        let probes = service.health.as_ref().map(|health|json!({"httpGet":{"path":health.path,"port":health.port},"initialDelaySeconds":health.initial_delay_seconds,"periodSeconds":10,"timeoutSeconds":3,"failureThreshold":6}));
        let mut container = json!({"name":service.name,"image":service.image,"imagePullPolicy":"IfNotPresent","ports":ports,"env":env,"securityContext":{"allowPrivilegeEscalation":false,"readOnlyRootFilesystem":false,"runAsNonRoot":true,"capabilities":{"drop":["ALL"]}}});
        if let Some(probe) = probes {
            container["readinessProbe"] = probe.clone();
            container["livenessProbe"] = probe;
        }
        let (workload, update_behavior) = match service.role {
            ServiceRole::Stateless => {
                resources.push(json!({"apiVersion":"apps/v1","kind":"Deployment","metadata":{"name":resource_name,"namespace":namespace,"labels":labels},"spec":{"replicas":service.replicas,"strategy":{"type":"RollingUpdate","rollingUpdate":{"maxUnavailable":0,"maxSurge":1}},"selector":{"matchLabels":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":service.name}},"template":{"metadata":{"labels":labels},"spec":{"containers":[container]}}}}));
                (
                    "Deployment",
                    "rolling update; unchanged components remain running",
                )
            }
            ServiceRole::Stateful | ServiceRole::Database => {
                let storage = service.storage.as_ref().expect("validated storage");
                container["volumeMounts"] = json!([{"name":"data","mountPath":storage.mount_path}]);
                let mut claim = json!({"metadata":{"name":"data"},"spec":{"accessModes":["ReadWriteOnce"],"resources":{"requests":{"storage":storage.size}}}});
                if let Some(class) = &storage.storage_class {
                    claim["spec"]["storageClassName"] = json!(class);
                }
                resources.push(json!({"apiVersion":"apps/v1","kind":"StatefulSet","metadata":{"name":resource_name,"namespace":namespace,"labels":labels},"spec":{"replicas":1,"serviceName":resource_name,"updateStrategy":{"type":"OnDelete"},"selector":{"matchLabels":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":service.name}},"template":{"metadata":{"labels":labels},"spec":{"terminationGracePeriodSeconds":30,"containers":[container]}},"volumeClaimTemplates":[claim]}}));
                (
                    "StatefulSet",
                    "stable identity and PVC; replacement requires explicit pod deletion",
                )
            }
        };
        if !service.ports.is_empty() {
            resources.push(json!({"apiVersion":"v1","kind":"Service","metadata":{"name":resource_name,"namespace":namespace,"labels":labels},"spec":{"type":"ClusterIP","selector":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":service.name},"ports":service.ports.iter().map(|port|json!({"name":port.name,"port":port.container_port,"targetPort":port.name})).collect::<Vec<_>>()}}));
        }
        components.push(ComponentPlan {
            name: service.name,
            role: service.role,
            workload,
            replicas: service.replicas,
            persistent: service.storage.is_some(),
            public_ports: service
                .ports
                .iter()
                .filter(|port| port.public)
                .map(|port| port.name.clone())
                .collect(),
            update_behavior,
        });
    }

    let mut migration_names = Vec::new();
    for migration in manifest.spec.migrations {
        let fingerprint = hex::encode(Sha256::digest(
            format!("{}{:?}", migration.image, migration.command).as_bytes(),
        ));
        let name = format!("{app}-{}-{}", migration.name, &fingerprint[..8]);
        resources.push(json!({"apiVersion":"batch/v1","kind":"Job","metadata":{"name":name,"namespace":namespace,"labels":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":"migration","app.kubernetes.io/managed-by":"deplj"}},"spec":{"backoffLimit":1,"ttlSecondsAfterFinished":86400,"template":{"metadata":{"labels":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":"migration"}},"spec":{"restartPolicy":"Never","containers":[{"name":migration.name,"image":migration.image,"command":migration.command,"env":render_env(&migration.environment,&migration.secrets),"securityContext":{"allowPrivilegeEscalation":false,"runAsNonRoot":true,"capabilities":{"drop":["ALL"]}}}]}}}}));
        migration_names.push(name);
    }
    let manifest_yaml = resources
        .into_iter()
        .map(|resource| serde_yaml::to_string(&resource))
        .collect::<std::result::Result<Vec<_>, _>>()?
        .join("---\n");
    Ok(ApplicationPlan {
        application: app,
        namespace,
        production_ready: warnings.is_empty(),
        components,
        migrations: migration_names,
        warnings,
        manifest_yaml,
    })
}

fn render_env(environment: &BTreeMap<String, String>, secrets: &[SecretReference]) -> Vec<Value> {
    let mut values = environment
        .iter()
        .map(|(name, value)| json!({"name":name,"value":value}))
        .collect::<Vec<_>>();
    values.extend(secrets.iter().map(|secret|json!({"name":secret.env,"valueFrom":{"secretKeyRef":{"name":secret.secret,"key":secret.key}}})));
    values
}

fn default_namespace() -> String {
    "default".into()
}
fn default_replicas() -> u16 {
    1
}
fn default_health_delay() -> u16 {
    10
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"
apiVersion: deplj.io/v1alpha1
kind: Application
metadata:
  name: studio
  namespace: studio-prod
spec:
  services:
    - name: web
      image: ghcr.io/example/web@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
      replicas: 2
      dependencies: [api]
      ports:
        - name: http
          containerPort: 3000
          public: true
    - name: api
      image: ghcr.io/example/api@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
      replicas: 3
      ports:
        - name: http
          containerPort: 8080
    - name: database
      image: postgres@sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc
      role: database
      replicas: 1
      storage:
        size: 20Gi
        mountPath: /var/lib/postgresql/data
  migrations:
    - name: schema
      image: ghcr.io/example/api@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
      command: ["/app/migrate", "up"]
"#;

    #[test]
    fn separates_stateless_and_database_lifecycles() {
        let plan = parse_and_plan(EXAMPLE).unwrap();
        assert!(plan.production_ready);
        assert_eq!(plan.components.len(), 3);
        assert_eq!(plan.components[1].replicas, 3);
        assert_eq!(plan.components[2].workload, "StatefulSet");
        assert!(plan.components[2].persistent);
        assert!(plan.manifest_yaml.contains("kind: StatefulSet"));
        assert!(plan.manifest_yaml.contains("kind: Deployment"));
        assert!(plan.manifest_yaml.contains("kind: Job"));
    }

    #[test]
    fn database_replication_is_rejected_by_default() {
        let invalid = EXAMPLE.replace(
            "role: database\n      replicas: 1",
            "role: database\n      replicas: 2",
        );
        assert!(
            parse_and_plan(&invalid)
                .unwrap_err()
                .to_string()
                .contains("exactly one replica")
        );
    }

    #[test]
    fn unknown_privileged_fields_are_rejected() {
        let invalid = EXAMPLE.replace("replicas: 2", "replicas: 2\n      privileged: true");
        assert!(parse_and_plan(&invalid).is_err());
    }

    #[test]
    fn mutable_images_remain_previewable_but_not_production_ready() {
        let mutable = EXAMPLE.replace(
            "ghcr.io/example/web@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "ghcr.io/example/web:latest",
        );
        let plan = parse_and_plan(&mutable).unwrap();
        assert!(!plan.production_ready);
        assert!(
            plan.warnings
                .iter()
                .any(|warning| warning.contains("mutable"))
        );
    }
}
