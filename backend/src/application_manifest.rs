use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    domain::validate_pinned_image,
    kubernetes_variables::{Binding, ScopedVariables},
};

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
    pub scaling: Option<ScalingSpec>,
    pub resources: Option<ResourceSpec>,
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

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScalingSpec {
    pub mode: ScalingMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replicas: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_replicas: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_replicas: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_utilization: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_utilization: Option<u16>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScalingMode {
    Single,
    Fixed,
    Automatic,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceSpec {
    #[serde(default)]
    pub requests: ResourceValues,
    #[serde(default)]
    pub limits: ResourceValues,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceValues {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<String>,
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

#[derive(Clone, Debug, Deserialize, Serialize)]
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
    pub isolation: IsolationPlan,
    pub components: Vec<ComponentPlan>,
    pub component_variables: BTreeMap<String, ComponentVariables>,
    pub inherited_variables: BTreeMap<String, BTreeMap<String, String>>,
    pub manifest_hash: String,
    pub migrations: Vec<String>,
    pub warnings: Vec<String>,
    pub resources: Vec<ManagedResourcePlan>,
    pub manifest_yaml: String,
}

impl ApplicationPlan {
    pub(crate) fn append_managed_resource(&mut self, resource: Value) -> Result<()> {
        self.resources.push(
            managed_resource_plan(&resource).context("Invalid supplemental managed resource")?,
        );
        self.manifest_yaml.push_str("---\n");
        self.manifest_yaml
            .push_str(&serde_yaml::to_string(&resource)?);
        self.manifest_hash = hex::encode(Sha256::digest(self.manifest_yaml.as_bytes()));
        Ok(())
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentVariables {
    pub environment: BTreeMap<String, String>,
    pub secrets: Vec<SecretReference>,
}

#[derive(Debug, Serialize)]
pub struct IsolationPlan {
    pub service_account: String,
    pub automount_service_account_token: bool,
    pub rbac: &'static str,
    pub resource_quota: BTreeMap<String, u32>,
    pub container_defaults: ContainerDefaultsPlan,
    pub network_policy: NetworkPolicyPlan,
    pub secret_dependencies: Vec<SecretDependencyPlan>,
}

#[derive(Debug, Serialize)]
pub struct ContainerDefaultsPlan {
    pub cpu_request: &'static str,
    pub memory_request: &'static str,
    pub cpu_limit: &'static str,
    pub memory_limit: &'static str,
}

#[derive(Debug, Serialize)]
pub struct NetworkPolicyPlan {
    pub ingress: &'static str,
    pub egress: &'static str,
    pub public_components: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct SecretDependencyPlan {
    pub name: String,
    pub keys: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ManagedResourcePlan {
    pub api_version: String,
    pub kind: String,
    pub namespace: Option<String>,
    pub name: String,
    pub desired_hash: String,
}

#[derive(Debug, Serialize)]
pub struct ComponentPlan {
    pub name: String,
    pub role: ServiceRole,
    pub workload: &'static str,
    pub replicas: u16,
    pub scaling: ScalingPlan,
    pub resources: Option<ResourceSpec>,
    pub persistent: bool,
    pub public_ports: Vec<String>,
    pub scheduling: &'static str,
    pub update_behavior: &'static str,
}

pub fn update_service_scaling(
    manifest: &str,
    service_name: &str,
    scaling: ScalingSpec,
    resources: Option<ResourceSpec>,
    defaults: &ScopedVariables,
) -> Result<(String, ApplicationPlan)> {
    let mut document = read_application_yaml(manifest)?;
    let service = editable_service(&mut document, service_name)?;
    service.remove("replicas");
    service.insert("scaling".into(), serde_json::to_value(scaling)?);
    match resources {
        Some(resources) => {
            service.insert("resources".into(), serde_json::to_value(resources)?);
        }
        None => {
            service.remove("resources");
        }
    }
    plan_updated_document(&document, defaults)
}

pub fn update_service_variables(
    manifest: &str,
    service_name: &str,
    variables: ComponentVariables,
    defaults: &ScopedVariables,
) -> Result<(String, ApplicationPlan)> {
    let mut document = read_application_yaml(manifest)?;
    let service = editable_service(&mut document, service_name)?;
    for (field, values) in [
        ("environment", serde_json::to_value(variables.environment)?),
        ("secrets", serde_json::to_value(variables.secrets)?),
    ] {
        if values.as_object().is_some_and(|values| values.is_empty())
            || values.as_array().is_some_and(|values| values.is_empty())
        {
            service.remove(field);
        } else {
            service.insert(field.into(), values);
        }
    }
    plan_updated_document(&document, defaults)
}

fn editable_service<'a>(
    document: &'a mut Value,
    name: &str,
) -> Result<&'a mut serde_json::Map<String, Value>> {
    document
        .pointer_mut("/spec/services")
        .and_then(Value::as_array_mut)
        .context("application manifest requires spec.services")?
        .iter_mut()
        .find(|service| service.get("name").and_then(Value::as_str) == Some(name))
        .and_then(Value::as_object_mut)
        .with_context(|| format!("service {name} was not found"))
}

fn plan_updated_document(
    document: &Value,
    defaults: &ScopedVariables,
) -> Result<(String, ApplicationPlan)> {
    let manifest = serde_yaml::to_string(document)?;
    let plan = plan_with_variables(&manifest, defaults)?;
    Ok((manifest, plan))
}

#[derive(Debug, Serialize)]
pub struct ScalingPlan {
    pub mode: ScalingMode,
    pub desired_replicas: u16,
    pub min_replicas: u16,
    pub max_replicas: u16,
    pub cpu_utilization: Option<u16>,
    pub memory_utilization: Option<u16>,
}

#[derive(Debug, Clone, Copy)]
struct ResolvedScaling {
    mode: ScalingMode,
    desired_replicas: u16,
    min_replicas: u16,
    max_replicas: u16,
    cpu_utilization: Option<u16>,
    memory_utilization: Option<u16>,
}

fn read_application_yaml<T: serde::de::DeserializeOwned>(raw: &str) -> Result<T> {
    if raw.len() > 512 * 1024 {
        bail!("application manifest must be at most 512 KiB");
    }
    serde_yaml::from_str(raw).context("application manifest is not valid YAML")
}

pub fn parse_and_plan(raw: &str) -> Result<ApplicationPlan> {
    plan_with_variables(raw, &BTreeMap::new())
}

pub fn plan_with_variables(raw: &str, defaults: &ScopedVariables) -> Result<ApplicationPlan> {
    let mut manifest: ApplicationManifest = read_application_yaml(raw)?;
    validate(&manifest)?;
    let mut authored = BTreeMap::new();
    let mut inherited = BTreeMap::new();
    for service in &mut manifest.spec.services {
        authored.insert(
            service.name.clone(),
            ComponentVariables {
                environment: service.environment.clone(),
                secrets: service.secrets.clone(),
            },
        );
        let mut origins = BTreeMap::new();
        let authored_names: HashSet<_> = service
            .secrets
            .iter()
            .map(|secret| secret.env.clone())
            .collect();
        for (name, variable) in defaults {
            if service.environment.contains_key(name) || authored_names.contains(name) {
                continue;
            }
            match &variable.binding {
                Binding::Plain { value } => {
                    service.environment.insert(name.clone(), value.clone());
                }
                Binding::Secret { secret, key } => {
                    service.secrets.push(SecretReference {
                        env: name.clone(),
                        secret: secret.clone(),
                        key: key.clone(),
                    });
                }
            }
            origins.insert(name.clone(), variable.origin.clone());
        }
        if !origins.is_empty() {
            inherited.insert(service.name.clone(), origins);
        }
    }
    render_plan(manifest, authored, inherited)
}

fn validate(manifest: &ApplicationManifest) -> Result<()> {
    if manifest.api_version != "deplj.io/v1alpha1" || manifest.kind != "Application" {
        bail!("manifest must use apiVersion deplj.io/v1alpha1 and kind Application");
    }
    validate_name(&manifest.metadata.name, "application name")?;
    validate_name(&manifest.metadata.namespace, "namespace")?;
    if is_protected_namespace(&manifest.metadata.namespace) {
        bail!("applications require an explicit dedicated non-system namespace");
    }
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
        let scaling = resolve_scaling(service)?;
        validate_resources(service, scaling)?;
        if service.role != ServiceRole::Stateless
            && (scaling.mode != ScalingMode::Single || scaling.desired_replicas != 1)
        {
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

fn is_protected_namespace(namespace: &str) -> bool {
    matches!(
        namespace,
        "default" | "deplj-system" | "deplj-system-acceptance"
    ) || namespace.starts_with("kube-")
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
    let mut names: HashSet<_> = environment.keys().map(String::as_str).collect();
    for secret in secrets {
        if !names.insert(&secret.env) {
            bail!(
                "environment variable {} is declared more than once",
                secret.env
            );
        }
    }
    Ok(())
}

fn resolve_scaling(service: &ServiceSpec) -> Result<ResolvedScaling> {
    let legacy = service.replicas;
    if legacy == 0 || legacy > 50 {
        bail!("service {} replicas must be between 1 and 50", service.name);
    }
    let Some(scaling) = &service.scaling else {
        let mode = if legacy == 1 {
            ScalingMode::Single
        } else {
            ScalingMode::Fixed
        };
        return Ok(ResolvedScaling {
            mode,
            desired_replicas: legacy,
            min_replicas: legacy,
            max_replicas: legacy,
            cpu_utilization: None,
            memory_utilization: None,
        });
    };
    if legacy != 1 {
        bail!(
            "service {} cannot combine legacy replicas with scaling",
            service.name
        );
    }
    let resolved = match scaling.mode {
        ScalingMode::Single => {
            if scaling.replicas.is_some()
                || scaling.min_replicas.is_some()
                || scaling.max_replicas.is_some()
                || scaling.cpu_utilization.is_some()
                || scaling.memory_utilization.is_some()
            {
                bail!(
                    "service {} single scaling does not accept replica or metric fields",
                    service.name
                );
            }
            ResolvedScaling {
                mode: ScalingMode::Single,
                desired_replicas: 1,
                min_replicas: 1,
                max_replicas: 1,
                cpu_utilization: None,
                memory_utilization: None,
            }
        }
        ScalingMode::Fixed => {
            let replicas = scaling.replicas.ok_or_else(|| {
                anyhow::anyhow!("service {} fixed scaling requires replicas", service.name)
            })?;
            if !(1..=50).contains(&replicas) {
                bail!("service {} replicas must be between 1 and 50", service.name);
            }
            if scaling.min_replicas.is_some()
                || scaling.max_replicas.is_some()
                || scaling.cpu_utilization.is_some()
                || scaling.memory_utilization.is_some()
            {
                bail!(
                    "service {} fixed scaling accepts only replicas",
                    service.name
                );
            }
            ResolvedScaling {
                mode: ScalingMode::Fixed,
                desired_replicas: replicas,
                min_replicas: replicas,
                max_replicas: replicas,
                cpu_utilization: None,
                memory_utilization: None,
            }
        }
        ScalingMode::Automatic => {
            let min = scaling.min_replicas.ok_or_else(|| {
                anyhow::anyhow!(
                    "service {} automatic scaling requires minReplicas",
                    service.name
                )
            })?;
            let max = scaling.max_replicas.ok_or_else(|| {
                anyhow::anyhow!(
                    "service {} automatic scaling requires maxReplicas",
                    service.name
                )
            })?;
            if min == 0 || max > 50 || min > max {
                bail!(
                    "service {} automatic scaling requires 1 <= minReplicas <= maxReplicas <= 50",
                    service.name
                );
            }
            if scaling.replicas.is_some() {
                bail!(
                    "service {} automatic scaling does not accept replicas",
                    service.name
                );
            }
            if scaling.cpu_utilization.is_none() && scaling.memory_utilization.is_none() {
                bail!(
                    "service {} automatic scaling requires a CPU or memory target",
                    service.name
                );
            }
            for target in [scaling.cpu_utilization, scaling.memory_utilization]
                .into_iter()
                .flatten()
            {
                if !(1..=100).contains(&target) {
                    bail!(
                        "service {} utilization targets must be between 1 and 100",
                        service.name
                    );
                }
            }
            ResolvedScaling {
                mode: ScalingMode::Automatic,
                desired_replicas: min,
                min_replicas: min,
                max_replicas: max,
                cpu_utilization: scaling.cpu_utilization,
                memory_utilization: scaling.memory_utilization,
            }
        }
    };
    Ok(resolved)
}

fn validate_resources(service: &ServiceSpec, scaling: ResolvedScaling) -> Result<()> {
    let Some(resources) = &service.resources else {
        if scaling.mode == ScalingMode::Automatic {
            bail!(
                "service {} automatic scaling requires resource requests",
                service.name
            );
        }
        return Ok(());
    };
    let cpu = Regex::new(r"^(?:[1-9][0-9]*m|[1-9][0-9]*(?:\.[0-9]+)?)$")?;
    let memory = Regex::new(r"^[1-9][0-9]*(?:Ki|Mi|Gi|Ti)$")?;
    for value in [
        resources.requests.cpu.as_deref(),
        resources.limits.cpu.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if !cpu.is_match(value) {
            bail!(
                "service {} CPU resources must use cores or millicores",
                service.name
            );
        }
    }
    for value in [
        resources.requests.memory.as_deref(),
        resources.limits.memory.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if !memory.is_match(value) {
            bail!(
                "service {} memory resources must use Ki, Mi, Gi, or Ti",
                service.name
            );
        }
    }
    if scaling.cpu_utilization.is_some() && resources.requests.cpu.is_none() {
        bail!(
            "service {} CPU autoscaling requires a CPU request",
            service.name
        );
    }
    if scaling.memory_utilization.is_some() && resources.requests.memory.is_none() {
        bail!(
            "service {} memory autoscaling requires a memory request",
            service.name
        );
    }
    Ok(())
}

fn render_plan(
    manifest: ApplicationManifest,
    component_variables: BTreeMap<String, ComponentVariables>,
    inherited_variables: BTreeMap<String, BTreeMap<String, String>>,
) -> Result<ApplicationPlan> {
    let app = manifest.metadata.name;
    let namespace = manifest.metadata.namespace;
    let service_account = format!("{app}-runtime");
    let deployment_count = manifest
        .spec
        .services
        .iter()
        .filter(|service| service.role == ServiceRole::Stateless)
        .count() as u32;
    let stateful_count = manifest.spec.services.len() as u32 - deployment_count;
    let service_count = manifest
        .spec
        .services
        .iter()
        .filter(|service| !service.ports.is_empty())
        .count() as u32;
    let migration_count = manifest.spec.migrations.len() as u32;
    let mut pod_budget = migration_count + stateful_count;
    for service in &manifest.spec.services {
        if service.role == ServiceRole::Stateless {
            pod_budget += u32::from(resolve_scaling(service)?.max_replicas) + 1;
        }
    }
    pod_budget = pod_budget.max(4);
    let mut resource_quota = BTreeMap::new();
    resource_quota.insert("pods".into(), pod_budget);
    resource_quota.insert("count/deployments.apps".into(), deployment_count.max(1));
    resource_quota.insert("count/statefulsets.apps".into(), stateful_count.max(1));
    resource_quota.insert("count/services".into(), service_count.max(1));
    resource_quota.insert("count/jobs.batch".into(), migration_count.max(1));
    resource_quota.insert("persistentvolumeclaims".into(), stateful_count.max(1));
    let public_components = manifest
        .spec
        .services
        .iter()
        .filter(|service| service.ports.iter().any(|port| port.public))
        .map(|service| service.name.clone())
        .collect::<Vec<_>>();
    let mut secret_dependencies = BTreeMap::<String, BTreeSet<String>>::new();
    for secret in manifest
        .spec
        .services
        .iter()
        .flat_map(|service| service.secrets.iter())
        .chain(
            manifest
                .spec
                .migrations
                .iter()
                .flat_map(|migration| migration.secrets.iter()),
        )
    {
        secret_dependencies
            .entry(secret.secret.clone())
            .or_default()
            .insert(secret.key.clone());
    }
    let secret_dependencies = secret_dependencies
        .into_iter()
        .map(|(name, keys)| SecretDependencyPlan {
            name,
            keys: keys.into_iter().collect(),
        })
        .collect::<Vec<_>>();
    let isolation = IsolationPlan {
        service_account: service_account.clone(),
        automount_service_account_token: false,
        rbac: "No Kubernetes API permissions",
        resource_quota: resource_quota.clone(),
        container_defaults: ContainerDefaultsPlan {
            cpu_request: "100m",
            memory_request: "128Mi",
            cpu_limit: "2",
            memory_limit: "1Gi",
        },
        network_policy: NetworkPolicyPlan {
            ingress: "Same application; declared public ports accept routed traffic",
            egress: "Unrestricted for external databases, caches, object storage, and APIs",
            public_components: public_components.clone(),
        },
        secret_dependencies,
    };
    let mut resources = vec![
        json!({
            "apiVersion":"v1","kind":"ServiceAccount","metadata":{"name":service_account,"namespace":namespace,"labels":{"app.kubernetes.io/name":app,"app.kubernetes.io/managed-by":"deplj"}},"automountServiceAccountToken":false
        }),
        json!({
            "apiVersion":"rbac.authorization.k8s.io/v1","kind":"Role","metadata":{"name":format!("{app}-no-api-access"),"namespace":namespace,"labels":{"app.kubernetes.io/name":app,"app.kubernetes.io/managed-by":"deplj"}},"rules":[]
        }),
        json!({
            "apiVersion":"rbac.authorization.k8s.io/v1","kind":"RoleBinding","metadata":{"name":format!("{app}-no-api-access"),"namespace":namespace,"labels":{"app.kubernetes.io/name":app,"app.kubernetes.io/managed-by":"deplj"}},"subjects":[{"kind":"ServiceAccount","name":service_account,"namespace":namespace}],"roleRef":{"apiGroup":"rbac.authorization.k8s.io","kind":"Role","name":format!("{app}-no-api-access")}
        }),
        json!({
            "apiVersion":"v1","kind":"ResourceQuota","metadata":{"name":format!("{app}-quota"),"namespace":namespace,"labels":{"app.kubernetes.io/name":app,"app.kubernetes.io/managed-by":"deplj"}},"spec":{"hard":resource_quota.iter().map(|(key,value)|(key.clone(),Value::String(value.to_string()))).collect::<serde_json::Map<_,_>>()}
        }),
        json!({
            "apiVersion":"v1","kind":"LimitRange","metadata":{"name":format!("{app}-container-defaults"),"namespace":namespace,"labels":{"app.kubernetes.io/name":app,"app.kubernetes.io/managed-by":"deplj"}},"spec":{"limits":[{"type":"Container","defaultRequest":{"cpu":"100m","memory":"128Mi"},"default":{"cpu":"2","memory":"1Gi"}}]}
        }),
        json!({
            "apiVersion":"networking.k8s.io/v1","kind":"NetworkPolicy","metadata":{"name":format!("{app}-same-application-ingress"),"namespace":namespace,"labels":{"app.kubernetes.io/name":app,"app.kubernetes.io/managed-by":"deplj"}},"spec":{"podSelector":{"matchLabels":{"app.kubernetes.io/name":app}},"policyTypes":["Ingress"],"ingress":[{"from":[{"podSelector":{"matchLabels":{"app.kubernetes.io/name":app}}}]}]}
        }),
    ];
    let mut components = Vec::new();
    let mut warnings = Vec::new();

    for service in manifest.spec.services {
        let scaling = resolve_scaling(&service)?;
        if validate_pinned_image(&service.image).is_err() {
            warnings.push(format!(
                "{} requires a valid SHA-256 image digest before production apply",
                service.name
            ));
        }
        let resource_name = format!("{app}-{}", service.name);
        let labels = json!({"app.kubernetes.io/name":app,"app.kubernetes.io/component":service.name,"app.kubernetes.io/managed-by":"deplj"});
        let env = render_env(&service.environment, &service.secrets);
        let ports = service.ports.iter().map(|port|json!({"name":port.name,"containerPort":port.container_port,"protocol":"TCP"})).collect::<Vec<_>>();
        let probes = service.health.as_ref().map(|health|json!({"httpGet":{"path":health.path,"port":health.port},"initialDelaySeconds":health.initial_delay_seconds,"periodSeconds":10,"timeoutSeconds":3,"failureThreshold":6}));
        let mut container = json!({"name":service.name,"image":service.image,"imagePullPolicy":"IfNotPresent","ports":ports,"env":env,"securityContext":{"allowPrivilegeEscalation":false,"readOnlyRootFilesystem":false,"runAsNonRoot":true,"capabilities":{"drop":["ALL"]}}});
        if let Some(resource_spec) = &service.resources {
            let mut requests = serde_json::Map::new();
            let mut limits = serde_json::Map::new();
            if let Some(cpu) = &resource_spec.requests.cpu {
                requests.insert("cpu".into(), json!(cpu));
            }
            if let Some(memory) = &resource_spec.requests.memory {
                requests.insert("memory".into(), json!(memory));
            }
            if let Some(cpu) = &resource_spec.limits.cpu {
                limits.insert("cpu".into(), json!(cpu));
            }
            if let Some(memory) = &resource_spec.limits.memory {
                limits.insert("memory".into(), json!(memory));
            }
            container["resources"] = json!({"requests":requests,"limits":limits});
        }
        if let Some(probe) = probes {
            container["readinessProbe"] = probe.clone();
            container["livenessProbe"] = probe;
        }
        let replicated = service.role == ServiceRole::Stateless && scaling.max_replicas > 1;
        let topology_spread_constraints = if replicated {
            vec![json!({
                "maxSkew":1,
                "topologyKey":"kubernetes.io/hostname",
                "whenUnsatisfiable":"ScheduleAnyway",
                "labelSelector":{"matchLabels":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":service.name}}
            })]
        } else {
            Vec::new()
        };
        let affinity = if replicated {
            json!({"podAntiAffinity":{"preferredDuringSchedulingIgnoredDuringExecution":[{
                "weight":100,
                "podAffinityTerm":{
                    "topologyKey":"kubernetes.io/hostname",
                    "labelSelector":{"matchLabels":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":service.name}}
                }
            }]}})
        } else {
            json!({})
        };
        let (workload, update_behavior) = match service.role {
            ServiceRole::Stateless => {
                let mut deployment_spec = json!({
                    "strategy":{"type":"RollingUpdate","rollingUpdate":{"maxUnavailable":0,"maxSurge":1}},
                    "selector":{"matchLabels":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":service.name}},
                    "template":{"metadata":{"labels":labels},"spec":{"serviceAccountName":service_account,"automountServiceAccountToken":false,"topologySpreadConstraints":topology_spread_constraints,"affinity":affinity,"containers":[container]}}
                });
                if scaling.mode != ScalingMode::Automatic {
                    deployment_spec["replicas"] = json!(scaling.desired_replicas);
                }
                resources.push(json!({"apiVersion":"apps/v1","kind":"Deployment","metadata":{"name":resource_name,"namespace":namespace,"labels":labels},"spec":deployment_spec}));
                if scaling.mode == ScalingMode::Automatic {
                    let mut metrics = Vec::new();
                    if let Some(target) = scaling.cpu_utilization {
                        metrics.push(json!({"type":"Resource","resource":{"name":"cpu","target":{"type":"Utilization","averageUtilization":target}}}));
                    }
                    if let Some(target) = scaling.memory_utilization {
                        metrics.push(json!({"type":"Resource","resource":{"name":"memory","target":{"type":"Utilization","averageUtilization":target}}}));
                    }
                    resources.push(json!({"apiVersion":"autoscaling/v2","kind":"HorizontalPodAutoscaler","metadata":{"name":resource_name,"namespace":namespace,"labels":labels},"spec":{"scaleTargetRef":{"apiVersion":"apps/v1","kind":"Deployment","name":resource_name},"minReplicas":scaling.min_replicas,"maxReplicas":scaling.max_replicas,"metrics":metrics,"behavior":{"scaleUp":{"stabilizationWindowSeconds":0,"policies":[{"type":"Percent","value":100,"periodSeconds":60},{"type":"Pods","value":4,"periodSeconds":60}],"selectPolicy":"Max"},"scaleDown":{"stabilizationWindowSeconds":300,"policies":[{"type":"Percent","value":25,"periodSeconds":60}]}}}}));
                }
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
                resources.push(json!({"apiVersion":"apps/v1","kind":"StatefulSet","metadata":{"name":resource_name,"namespace":namespace,"labels":labels},"spec":{"replicas":1,"serviceName":resource_name,"updateStrategy":{"type":"OnDelete"},"selector":{"matchLabels":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":service.name}},"template":{"metadata":{"labels":labels},"spec":{"serviceAccountName":service_account,"automountServiceAccountToken":false,"terminationGracePeriodSeconds":30,"containers":[container]}},"volumeClaimTemplates":[claim]}}));
                (
                    "StatefulSet",
                    "stable identity and PVC; replacement requires explicit pod deletion",
                )
            }
        };
        if !service.ports.is_empty() {
            resources.push(json!({"apiVersion":"v1","kind":"Service","metadata":{"name":resource_name,"namespace":namespace,"labels":labels},"spec":{"type":"ClusterIP","selector":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":service.name},"ports":service.ports.iter().map(|port|json!({"name":port.name,"port":port.container_port,"targetPort":port.name})).collect::<Vec<_>>()}}));
        }
        let public_ports = service
            .ports
            .iter()
            .filter(|port| port.public)
            .map(|port| json!({"protocol":"TCP","port":port.container_port}))
            .collect::<Vec<_>>();
        if !public_ports.is_empty() {
            resources.push(json!({"apiVersion":"networking.k8s.io/v1","kind":"NetworkPolicy","metadata":{"name":format!("{resource_name}-public-ingress"),"namespace":namespace,"labels":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":service.name,"app.kubernetes.io/managed-by":"deplj"}},"spec":{"podSelector":{"matchLabels":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":service.name}},"policyTypes":["Ingress"],"ingress":[{"ports":public_ports}]}}));
        }
        components.push(ComponentPlan {
            name: service.name,
            role: service.role,
            workload,
            replicas: scaling.desired_replicas,
            scaling: ScalingPlan {
                mode: scaling.mode,
                desired_replicas: scaling.desired_replicas,
                min_replicas: scaling.min_replicas,
                max_replicas: scaling.max_replicas,
                cpu_utilization: scaling.cpu_utilization,
                memory_utilization: scaling.memory_utilization,
            },
            resources: service.resources.clone(),
            persistent: service.storage.is_some(),
            public_ports: service
                .ports
                .iter()
                .filter(|port| port.public)
                .map(|port| port.name.clone())
                .collect(),
            scheduling: if replicated {
                "Preferred across physical nodes; remains schedulable on one node"
            } else {
                "One pod; no host-failure redundancy"
            },
            update_behavior,
        });
    }

    let mut migration_names = Vec::new();
    for migration in manifest.spec.migrations {
        if validate_pinned_image(&migration.image).is_err() {
            warnings.push(format!(
                "Migration {} requires a valid SHA-256 image digest before production apply",
                migration.name
            ));
        }
        let fingerprint = hex::encode(Sha256::digest(
            format!("{}{:?}", migration.image, migration.command).as_bytes(),
        ));
        let name = format!("{app}-{}-{}", migration.name, &fingerprint[..8]);
        resources.push(json!({"apiVersion":"batch/v1","kind":"Job","metadata":{"name":name,"namespace":namespace,"labels":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":"migration","app.kubernetes.io/managed-by":"deplj"}},"spec":{"backoffLimit":1,"ttlSecondsAfterFinished":86400,"template":{"metadata":{"labels":{"app.kubernetes.io/name":app,"app.kubernetes.io/component":"migration","app.kubernetes.io/managed-by":"deplj"}},"spec":{"serviceAccountName":service_account,"automountServiceAccountToken":false,"restartPolicy":"Never","containers":[{"name":migration.name,"image":migration.image,"command":migration.command,"env":render_env(&migration.environment,&migration.secrets),"securityContext":{"allowPrivilegeEscalation":false,"runAsNonRoot":true,"capabilities":{"drop":["ALL"]}}}]}}}}));
        migration_names.push(name);
    }
    let managed_resources = resources
        .iter()
        .filter_map(managed_resource_plan)
        .collect::<Vec<_>>();
    let manifest_yaml = resources
        .into_iter()
        .map(|resource| serde_yaml::to_string(&resource))
        .collect::<std::result::Result<Vec<_>, _>>()?
        .join("---\n");
    Ok(ApplicationPlan {
        application: app,
        namespace,
        production_ready: warnings.is_empty(),
        isolation,
        components,
        component_variables,
        inherited_variables,
        manifest_hash: hex::encode(Sha256::digest(manifest_yaml.as_bytes())),
        migrations: migration_names,
        warnings,
        resources: managed_resources,
        manifest_yaml,
    })
}

fn managed_resource_plan(resource: &Value) -> Option<ManagedResourcePlan> {
    let bytes = serde_json::to_vec(resource).ok()?;
    Some(ManagedResourcePlan {
        api_version: resource.get("apiVersion")?.as_str()?.to_owned(),
        kind: resource.get("kind")?.as_str()?.to_owned(),
        namespace: resource
            .pointer("/metadata/namespace")
            .and_then(Value::as_str)
            .map(str::to_owned),
        name: resource.pointer("/metadata/name")?.as_str()?.to_owned(),
        desired_hash: hex::encode(Sha256::digest(bytes)),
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
        assert_eq!(plan.components[0].scaling.mode, ScalingMode::Fixed);
        assert_eq!(plan.components[2].scaling.mode, ScalingMode::Single);
        assert_eq!(plan.components[2].workload, "StatefulSet");
        assert!(plan.components[2].persistent);
        assert!(plan.manifest_yaml.contains("kind: StatefulSet"));
        assert!(plan.manifest_yaml.contains("kind: Deployment"));
        assert!(plan.manifest_yaml.contains("kind: Job"));
    }

    #[test]
    fn every_plan_renders_a_reviewable_namespace_isolation_boundary() {
        let plan = parse_and_plan(EXAMPLE).unwrap();
        let kinds = plan
            .resources
            .iter()
            .map(|resource| resource.kind.as_str())
            .collect::<Vec<_>>();
        assert!(
            plan.resources
                .iter()
                .all(|resource| { resource.namespace.as_deref() == Some(plan.namespace.as_str()) })
        );

        for kind in [
            "ServiceAccount",
            "Role",
            "RoleBinding",
            "ResourceQuota",
            "LimitRange",
            "NetworkPolicy",
        ] {
            assert!(kinds.contains(&kind), "missing {kind}");
        }
        assert_eq!(plan.isolation.service_account, "studio-runtime");
        assert!(!plan.isolation.automount_service_account_token);
        assert_eq!(plan.isolation.rbac, "No Kubernetes API permissions");
        assert_eq!(plan.isolation.resource_quota["pods"], 9);
        assert_eq!(plan.isolation.network_policy.public_components, vec!["web"]);
        assert!(
            plan.manifest_yaml
                .contains("serviceAccountName: studio-runtime")
        );
        assert!(
            plan.manifest_yaml
                .contains("automountServiceAccountToken: false")
        );
        assert!(plan.manifest_yaml.contains("kind: ResourceQuota"));
        assert!(plan.manifest_yaml.contains("kind: LimitRange"));
        assert!(plan.manifest_yaml.contains("studio-web-public-ingress"));
        assert!(
            plan.manifest_yaml
                .contains("topologyKey: kubernetes.io/hostname")
        );
        assert!(
            plan.manifest_yaml
                .contains("whenUnsatisfiable: ScheduleAnyway")
        );
        assert!(
            plan.components[0]
                .scheduling
                .contains("Preferred across physical nodes")
        );
    }

    #[test]
    fn secret_dependencies_are_deduplicated_without_materializing_values() {
        let with_secrets = EXAMPLE
            .replace(
                "      replicas: 2\n      dependencies: [api]",
                "      replicas: 2\n      secrets:\n        - env: DATABASE_URL\n          secret: studio-runtime\n          key: database-url\n        - env: API_TOKEN\n          secret: studio-runtime\n          key: api-token\n      dependencies: [api]",
            )
            .replace(
                "      command: [\"/app/migrate\", \"up\"]",
                "      command: [\"/app/migrate\", \"up\"]\n      secrets:\n        - env: DATABASE_URL\n          secret: studio-runtime\n          key: database-url",
            );
        let plan = parse_and_plan(&with_secrets).unwrap();

        assert_eq!(plan.isolation.secret_dependencies.len(), 1);
        assert_eq!(plan.isolation.secret_dependencies[0].name, "studio-runtime");
        assert_eq!(
            plan.isolation.secret_dependencies[0].keys,
            vec!["api-token", "database-url"]
        );
        assert!(plan.manifest_yaml.contains("secretKeyRef:"));
        assert!(!plan.manifest_yaml.contains("stringData:"));
        assert!(!plan.manifest_yaml.contains("kind: Secret"));
    }

    #[test]
    fn editing_component_variables_preserves_other_components_and_migrations() {
        let source = EXAMPLE.replace(
            "      replicas: 3",
            "      replicas: 3\n      environment: { LOG_LEVEL: info }",
        );
        let (updated, plan) = update_service_variables(
            &source,
            "web",
            ComponentVariables {
                environment: BTreeMap::from([("FEATURE_ENABLED".into(), "false".into())]),
                secrets: vec![SecretReference {
                    env: "API_TOKEN".into(),
                    secret: "studio-runtime".into(),
                    key: "api-token".into(),
                }],
            },
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(
            plan.component_variables["web"].environment["FEATURE_ENABLED"],
            "false"
        );
        assert_eq!(
            plan.component_variables["api"].environment["LOG_LEVEL"],
            "info"
        );
        assert_eq!(plan.components[0].replicas, 2);
        assert_eq!(plan.migrations, parse_and_plan(&source).unwrap().migrations);
        assert!(plan.manifest_yaml.contains("secretKeyRef:"));

        let (_, cleared) = update_service_variables(
            &updated,
            "web",
            ComponentVariables {
                environment: BTreeMap::new(),
                secrets: Vec::new(),
            },
            &BTreeMap::new(),
        )
        .unwrap();
        assert!(cleared.component_variables["web"].environment.is_empty());
        assert!(cleared.isolation.secret_dependencies.is_empty());
        assert_eq!(
            cleared.component_variables["api"].environment["LOG_LEVEL"],
            "info"
        );
    }

    #[test]
    fn rejects_a_secret_ref_that_uses_the_same_name_as_a_plain_variable() {
        let manifest = EXAMPLE.replace(
            "      replicas: 2",
            "      replicas: 2\n      environment: { API_TOKEN: example }\n      secrets: [{ env: API_TOKEN, secret: runtime, key: token }]",
        );
        assert!(
            parse_and_plan(&manifest)
                .unwrap_err()
                .to_string()
                .contains("API_TOKEN is declared more than once")
        );
    }

    #[test]
    fn system_namespaces_are_rejected_before_a_plan_is_rendered() {
        for namespace in ["default", "kube-system", "kube-public", "deplj-system"] {
            let manifest =
                EXAMPLE.replace("namespace: studio-prod", &format!("namespace: {namespace}"));
            assert!(
                parse_and_plan(&manifest)
                    .unwrap_err()
                    .to_string()
                    .contains("dedicated non-system namespace")
            );
        }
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
                .any(|warning| warning.contains("SHA-256 image digest"))
        );
    }

    #[test]
    fn malformed_workload_digests_and_unpinned_migrations_block_production_apply() {
        let unpinned = EXAMPLE
            .replace(&format!("web@sha256:{}", "a".repeat(64)), "web@sha256:abcd")
            .replace(
                &format!(
                    "      image: ghcr.io/example/api@sha256:{}\n      command:",
                    "b".repeat(64)
                ),
                "      image: ghcr.io/example/api:latest\n      command:",
            );
        let plan = parse_and_plan(&unpinned).unwrap();
        assert!(!plan.production_ready);
        assert!(
            plan.warnings
                .iter()
                .any(|warning| warning.starts_with("web requires"))
        );
        assert!(
            plan.warnings
                .iter()
                .any(|warning| warning.starts_with("Migration schema requires"))
        );
    }

    #[test]
    fn omitted_scaling_remains_one_single_instance() {
        let single = EXAMPLE
            .replace("      replicas: 2\n", "")
            .replace("      replicas: 3\n", "");
        let plan = parse_and_plan(&single).unwrap();
        assert_eq!(plan.components[0].replicas, 1);
        assert_eq!(plan.components[0].scaling.mode, ScalingMode::Single);
        assert_eq!(plan.components[0].scaling.min_replicas, 1);
        assert_eq!(plan.components[0].scaling.max_replicas, 1);
        assert_eq!(
            plan.components[0].scheduling,
            "One pod; no host-failure redundancy"
        );
        assert!(
            !plan
                .manifest_yaml
                .contains("topologyKey: kubernetes.io/hostname")
        );
    }

    #[test]
    fn automatic_scaling_renders_an_independent_v2_hpa() {
        let automatic = EXAMPLE.replace(
            "      replicas: 2\n      dependencies: [api]",
            "      scaling:\n        mode: automatic\n        minReplicas: 2\n        maxReplicas: 8\n        cpuUtilization: 70\n        memoryUtilization: 75\n      resources:\n        requests:\n          cpu: 200m\n          memory: 256Mi\n        limits:\n          cpu: 1\n          memory: 512Mi\n      dependencies: [api]",
        );
        let plan = parse_and_plan(&automatic).unwrap();
        let web = &plan.components[0];
        assert_eq!(web.scaling.mode, ScalingMode::Automatic);
        assert_eq!(web.scaling.min_replicas, 2);
        assert_eq!(web.scaling.max_replicas, 8);
        assert!(plan.manifest_yaml.contains("apiVersion: autoscaling/v2"));
        assert!(plan.manifest_yaml.contains("kind: HorizontalPodAutoscaler"));
        assert!(plan.manifest_yaml.contains("averageUtilization: 70"));
        assert!(plan.manifest_yaml.contains("averageUtilization: 75"));
        assert!(plan.manifest_yaml.contains("cpu: 200m"));
        let web_deployment = plan
            .manifest_yaml
            .split("\n---\n")
            .filter_map(|document| serde_yaml::from_str::<Value>(document).ok())
            .find(|resource| {
                resource["kind"] == "Deployment" && resource["metadata"]["name"] == "studio-web"
            })
            .expect("automatic scaling renders its Deployment");
        assert!(web_deployment.pointer("/spec/replicas").is_none());
        let hpa = plan
            .resources
            .iter()
            .find(|resource| resource.kind == "HorizontalPodAutoscaler")
            .expect("automatic scaling records an HPA desired resource");
        assert_eq!(hpa.name, "studio-web");
        assert_eq!(hpa.namespace.as_deref(), Some("studio-prod"));
        assert_eq!(hpa.desired_hash.len(), 64);
    }

    #[test]
    fn automatic_scaling_requires_matching_resource_requests() {
        let automatic = EXAMPLE.replace(
            "      replicas: 2\n      dependencies: [api]",
            "      scaling:\n        mode: automatic\n        minReplicas: 1\n        maxReplicas: 5\n        cpuUtilization: 70\n      dependencies: [api]",
        );
        assert!(
            parse_and_plan(&automatic)
                .unwrap_err()
                .to_string()
                .contains("resource requests")
        );
    }

    #[test]
    fn guided_scaling_update_rewrites_and_revalidates_the_manifest() {
        let (manifest, plan) = update_service_scaling(
            EXAMPLE,
            "web",
            ScalingSpec {
                mode: ScalingMode::Automatic,
                replicas: None,
                min_replicas: Some(2),
                max_replicas: Some(8),
                cpu_utilization: Some(70),
                memory_utilization: None,
            },
            Some(ResourceSpec {
                requests: ResourceValues {
                    cpu: Some("200m".into()),
                    memory: None,
                },
                limits: ResourceValues::default(),
            }),
            &BTreeMap::new(),
        )
        .unwrap();
        assert!(!manifest.contains("replicas: 2"));
        assert!(manifest.contains("mode: automatic"));
        assert!(manifest.contains("minReplicas: 2"));
        assert_eq!(plan.components[0].scaling.mode, ScalingMode::Automatic);
        assert_eq!(plan.components[0].scaling.max_replicas, 8);
        assert_eq!(
            plan.components[0]
                .resources
                .as_ref()
                .and_then(|resources| resources.requests.cpu.as_deref()),
            Some("200m")
        );
        assert!(plan.manifest_yaml.contains("kind: HorizontalPodAutoscaler"));
    }

    #[test]
    fn two_applications_keep_every_component_scaling_policy_independent() {
        let app1 = r#"
apiVersion: deplj.io/v1alpha1
kind: Application
metadata:
  name: app1
  namespace: shared
spec:
  services:
    - name: web
      image: example/web@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
      scaling:
        mode: fixed
        replicas: 2
    - name: worker
      image: example/worker@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
"#;
        let app2 = r#"
apiVersion: deplj.io/v1alpha1
kind: Application
metadata:
  name: app2
  namespace: shared
spec:
  services:
    - name: api
      image: example/api@sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc
    - name: web
      image: example/web@sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd
      scaling:
        mode: fixed
        replicas: 3
    - name: worker
      image: example/worker@sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee
      scaling:
        mode: automatic
        minReplicas: 3
        maxReplicas: 9
        cpuUtilization: 70
      resources:
        requests:
          cpu: 200m
"#;

        let app1_plan = parse_and_plan(app1).unwrap();
        let app2_plan = parse_and_plan(app2).unwrap();
        let app1_counts = app1_plan
            .components
            .iter()
            .map(|component| (component.name.as_str(), component.replicas))
            .collect::<Vec<_>>();
        let app2_counts = app2_plan
            .components
            .iter()
            .map(|component| (component.name.as_str(), component.replicas))
            .collect::<Vec<_>>();

        assert_eq!(app1_counts, vec![("web", 2), ("worker", 1)]);
        assert_eq!(app2_counts, vec![("api", 1), ("web", 3), ("worker", 3)]);
        assert_eq!(app2_plan.components[2].scaling.mode, ScalingMode::Automatic);
        assert_eq!(app2_plan.components[2].scaling.max_replicas, 9);
        assert!(
            !app1_plan
                .manifest_yaml
                .contains("kind: HorizontalPodAutoscaler")
        );
        assert_eq!(
            app2_plan
                .resources
                .iter()
                .filter(|resource| resource.kind == "HorizontalPodAutoscaler")
                .map(|resource| resource.name.as_str())
                .collect::<Vec<_>>(),
            vec!["app2-worker"]
        );
        assert!(app1_plan.manifest_yaml.contains("name: app1-web"));
        assert!(app2_plan.manifest_yaml.contains("name: app2-web"));
    }

    #[test]
    fn automatic_scaling_rejects_each_invalid_bound_and_metric_shape() {
        let base = EXAMPLE.replace(
            "      replicas: 2\n      dependencies: [api]",
            "      scaling:\n        mode: automatic\n        minReplicas: 2\n        maxReplicas: 8\n        cpuUtilization: 70\n      resources:\n        requests:\n          cpu: 200m\n      dependencies: [api]",
        );
        for (invalid, expected) in [
            (
                base.replace("minReplicas: 2", "minReplicas: 0"),
                "1 <= minReplicas",
            ),
            (
                base.replace("maxReplicas: 8", "maxReplicas: 1"),
                "1 <= minReplicas",
            ),
            (
                base.replace("maxReplicas: 8", "maxReplicas: 51"),
                "1 <= minReplicas",
            ),
            (
                base.replace("cpuUtilization: 70", "cpuUtilization: 0"),
                "between 1 and 100",
            ),
            (
                base.replace("cpuUtilization: 70", "cpuUtilization: 101"),
                "between 1 and 100",
            ),
            (
                base.replace("        cpuUtilization: 70\n", ""),
                "requires a CPU or memory target",
            ),
        ] {
            assert!(
                parse_and_plan(&invalid)
                    .unwrap_err()
                    .to_string()
                    .contains(expected),
                "expected invalid autoscaling manifest to report {expected}"
            );
        }
    }

    #[test]
    fn stateful_services_cannot_enable_automatic_scaling() {
        let automatic = EXAMPLE.replace(
            "      replicas: 1\n      storage:",
            "      scaling:\n        mode: automatic\n        minReplicas: 1\n        maxReplicas: 2\n        cpuUtilization: 70\n      resources:\n        requests:\n          cpu: 200m\n      storage:",
        );
        assert!(
            parse_and_plan(&automatic)
                .unwrap_err()
                .to_string()
                .contains("exactly one replica")
        );
    }
}
