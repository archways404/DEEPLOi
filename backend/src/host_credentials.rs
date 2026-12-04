use std::net::Ipv4Addr;

use anyhow::{Context, Result, bail};
#[cfg(unix)]
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use serde_json::Value;
#[cfg(unix)]
use zeroize::Zeroize;

#[cfg(unix)]
use crate::{
    host_acceptance::{kubectl_authorization_decision, run_kubectl},
    host_journal::{
        FailureCode, JournalStore, OPERATION_JOURNAL_DIRECTORY, OperationStatus, StageStatus,
    },
};

pub(crate) const CONTROL_NAMESPACE: &str = "deplj-system";
pub(crate) const SERVICE_ACCOUNT: &str = "deplj-control-plane";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProvisionCredentialsInput {
    pub operation_id: String,
    pub plan_id: String,
    pub cluster_id: String,
    pub advertise_address: Ipv4Addr,
    pub confirmation: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompleteRegistrationInput {
    pub operation_id: String,
    pub plan_id: String,
    pub cluster_id: String,
    pub confirmation: String,
}

#[derive(Serialize)]
pub struct CredentialEnvelope {
    pub operation_id: String,
    pub plan_id: String,
    pub cluster_id: String,
    pub phase: &'static str,
    pub complete: bool,
    pub auth_mode: &'static str,
    pub kubeconfig: String,
    pub permissions: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RegistrationEvidence {
    pub operation_id: String,
    pub plan_id: String,
    pub cluster_id: String,
    pub phase: &'static str,
    pub complete: bool,
}

#[cfg(unix)]
impl Drop for CredentialEnvelope {
    fn drop(&mut self) {
        self.kubeconfig.zeroize();
    }
}

pub async fn provision_credentials(input: ProvisionCredentialsInput) -> Result<CredentialEnvelope> {
    validate_confirmation(&input)?;
    #[cfg(not(unix))]
    {
        bail!("managed cluster credential provisioning is supported only on Linux")
    }
    #[cfg(unix)]
    {
        provision_linux(input).await
    }
}

pub fn complete_registration(input: CompleteRegistrationInput) -> Result<RegistrationEvidence> {
    validate_registration_confirmation(&input)?;
    #[cfg(not(unix))]
    {
        bail!("managed cluster registration is supported only on Linux")
    }
    #[cfg(unix)]
    {
        let store = JournalStore::open(OPERATION_JOURNAL_DIRECTORY)?;
        let mut journal = store.load(&input.operation_id)?;
        if journal.plan_id != input.plan_id {
            bail!("the operation journal does not match this reviewed plan");
        }
        if journal.status == OperationStatus::Succeeded {
            return Ok(registration_evidence(journal, input.cluster_id));
        }
        if journal.status != OperationStatus::Running {
            bail!("the operation journal is not active");
        }
        let next = journal
            .stages
            .iter()
            .find(|stage| stage.status != StageStatus::Succeeded)
            .map(|stage| stage.id.as_str());
        if next != Some("registration") {
            bail!("the install operation is not ready for registration");
        }
        let stage = store.start_next(&mut journal)?;
        if stage != "registration" {
            bail!("operation journal expected registration, found {stage}");
        }
        store.complete_current(&mut journal)?;
        Ok(registration_evidence(journal, input.cluster_id))
    }
}

#[cfg(unix)]
fn registration_evidence(
    journal: crate::host_journal::OperationJournal,
    cluster_id: String,
) -> RegistrationEvidence {
    RegistrationEvidence {
        operation_id: journal.operation_id,
        plan_id: journal.plan_id,
        cluster_id,
        phase: "registered",
        complete: true,
    }
}

fn validate_confirmation(input: &ProvisionCredentialsInput) -> Result<()> {
    for (label, value) in [
        ("operation_id", input.operation_id.as_str()),
        ("cluster_id", input.cluster_id.as_str()),
    ] {
        let parsed =
            uuid::Uuid::parse_str(value).with_context(|| format!("{label} must be a UUID"))?;
        if parsed.to_string() != value {
            bail!("{label} must use canonical UUID formatting");
        }
    }
    if input.plan_id.len() != 64
        || !input
            .plan_id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        bail!("plan_id must be a lowercase SHA-256 digest");
    }
    let expected = format!(
        "credentials:{}:{}:{}",
        input.operation_id, input.plan_id, input.cluster_id
    );
    if !constant_time_eq::constant_time_eq(input.confirmation.as_bytes(), expected.as_bytes()) {
        bail!("confirmation must exactly match credentials:<operation-id>:<plan-id>:<cluster-id>");
    }
    Ok(())
}

fn validate_registration_confirmation(input: &CompleteRegistrationInput) -> Result<()> {
    let identity = ProvisionCredentialsInput {
        operation_id: input.operation_id.clone(),
        plan_id: input.plan_id.clone(),
        cluster_id: input.cluster_id.clone(),
        advertise_address: Ipv4Addr::UNSPECIFIED,
        confirmation: format!(
            "credentials:{}:{}:{}",
            input.operation_id, input.plan_id, input.cluster_id
        ),
    };
    validate_confirmation(&identity)?;
    let expected = format!(
        "register:{}:{}:{}",
        input.operation_id, input.plan_id, input.cluster_id
    );
    if !constant_time_eq::constant_time_eq(input.confirmation.as_bytes(), expected.as_bytes()) {
        bail!("confirmation must exactly match register:<operation-id>:<plan-id>:<cluster-id>");
    }
    Ok(())
}

#[cfg(unix)]
async fn provision_linux(input: ProvisionCredentialsInput) -> Result<CredentialEnvelope> {
    let store = JournalStore::open(OPERATION_JOURNAL_DIRECTORY)?;
    let mut journal = store.load(&input.operation_id)?;
    if journal.plan_id != input.plan_id || journal.status != OperationStatus::Running {
        bail!("the operation journal is not an active match for this reviewed plan");
    }
    let next = journal
        .stages
        .iter()
        .find(|stage| stage.status != StageStatus::Succeeded)
        .map(|stage| stage.id.as_str());
    if !matches!(next, Some("credentials" | "registration")) {
        bail!("the install operation is not ready for credential provisioning");
    }
    let first_delivery = next == Some("credentials");
    if first_delivery {
        let stage = store.start_next(&mut journal)?;
        if stage != "credentials" {
            bail!("operation journal expected credentials, found {stage}");
        }
    }

    let result = async {
        if first_delivery {
            run_kubectl(&["apply", "-f", "-"], Some(rbac_manifest().as_bytes()), 90).await?;
            verify_permission(None, &["get", "nodes"], true).await?;
            verify_permission(None, &["delete", "nodes"], false).await?;
            verify_permission(None, &["get", "secrets", "--all-namespaces"], false).await?;
            verify_permission(Some(CONTROL_NAMESPACE), &["get", "pods"], true).await?;
        }
        let (ca_data, mut token) = read_service_account_secret().await?;
        let kubeconfig = render_kubeconfig(input.advertise_address, &ca_data, &token);
        token.zeroize();
        Ok::<_, anyhow::Error>(kubeconfig)
    }
    .await;
    let kubeconfig = match result {
        Ok(kubeconfig) => kubeconfig,
        Err(error) => {
            if first_delivery {
                store.fail_current(&mut journal, FailureCode::AcceptanceProbe)?;
            }
            return Err(error);
        }
    };
    if first_delivery {
        store.complete_current(&mut journal)?;
    }

    Ok(CredentialEnvelope {
        operation_id: journal.operation_id,
        plan_id: journal.plan_id,
        cluster_id: input.cluster_id,
        phase: "credentials_provisioned",
        complete: false,
        auth_mode: "service_account_token",
        kubeconfig,
        permissions: vec![
            "read_cluster_discovery",
            "read_resource_metrics",
            "operate_deplj_system_namespace",
        ],
    })
}

#[cfg(unix)]
pub(crate) async fn verify_permission(
    namespace: Option<&str>,
    action: &[&str],
    expected: bool,
) -> Result<()> {
    let principal = format!("--as=system:serviceaccount:{CONTROL_NAMESPACE}:{SERVICE_ACCOUNT}");
    let mut arguments = action.to_vec();
    arguments.push(&principal);
    if let Some(namespace) = namespace {
        arguments.extend(["--namespace", namespace]);
    }
    let allowed = kubectl_authorization_decision(&arguments).await?;
    if allowed != expected {
        bail!(
            "service-account permission probe for '{}' returned {allowed}, expected {expected}",
            action.join(" ")
        );
    }
    Ok(())
}

#[cfg(unix)]
async fn read_service_account_secret() -> Result<(String, String)> {
    for _ in 0..30 {
        let body = run_kubectl(
            &[
                "get",
                "secret",
                "-n",
                CONTROL_NAMESPACE,
                "deplj-control-plane-token",
                "-o",
                "json",
            ],
            None,
            15,
        )
        .await?;
        let value: Value = serde_json::from_slice(&body).context("parse service-account secret")?;
        let ca_data = value
            .pointer("/data/ca.crt")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let token_data = value
            .pointer("/data/token")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !ca_data.is_empty() && !token_data.is_empty() {
            let token_bytes = STANDARD
                .decode(token_data)
                .context("decode service-account token")?;
            if token_bytes.is_empty() || token_bytes.len() > 16 * 1024 {
                bail!("service-account token length is invalid");
            }
            let token =
                String::from_utf8(token_bytes).context("service-account token is not UTF-8")?;
            return Ok((ca_data.into(), token));
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    bail!("service-account token secret was not populated")
}

#[cfg(any(unix, test))]
pub(crate) fn render_kubeconfig(address: Ipv4Addr, ca_data: &str, token: &str) -> String {
    format!(
        "apiVersion: v1\nkind: Config\nclusters:\n  - name: deplj-managed\n    cluster:\n      server: https://{address}:6443\n      certificate-authority-data: {ca_data}\nusers:\n  - name: deplj-control-plane\n    user:\n      token: {token}\ncontexts:\n  - name: deplj-managed\n    context:\n      cluster: deplj-managed\n      user: deplj-control-plane\n      namespace: {CONTROL_NAMESPACE}\ncurrent-context: deplj-managed\n"
    )
}

#[cfg(any(unix, test))]
fn rbac_manifest() -> String {
    format!(
        "apiVersion: v1\nkind: Namespace\nmetadata:\n  name: {CONTROL_NAMESPACE}\n  labels:\n    deplj.io/managed: 'true'\n---\napiVersion: v1\nkind: ServiceAccount\nmetadata:\n  name: {SERVICE_ACCOUNT}\n  namespace: {CONTROL_NAMESPACE}\n---\napiVersion: v1\nkind: Secret\nmetadata:\n  name: deplj-control-plane-token\n  namespace: {CONTROL_NAMESPACE}\n  annotations:\n    kubernetes.io/service-account.name: {SERVICE_ACCOUNT}\ntype: kubernetes.io/service-account-token\n---\napiVersion: rbac.authorization.k8s.io/v1\nkind: ClusterRole\nmetadata:\n  name: deplj-discovery\nrules:\n  - nonResourceURLs: ['/api', '/apis', '/version']\n    verbs: [get]\n  - apiGroups: ['']\n    resources: [nodes, namespaces]\n    verbs: [get, list, watch]\n  - apiGroups: [metrics.k8s.io]\n    resources: [nodes, pods]\n    verbs: [get, list, watch]\n  - apiGroups: [storage.k8s.io, networking.k8s.io]\n    resources: [storageclasses, ingressclasses]\n    verbs: [get, list, watch]\n---\napiVersion: rbac.authorization.k8s.io/v1\nkind: ClusterRoleBinding\nmetadata:\n  name: deplj-discovery\nroleRef:\n  apiGroup: rbac.authorization.k8s.io\n  kind: ClusterRole\n  name: deplj-discovery\nsubjects:\n  - kind: ServiceAccount\n    name: {SERVICE_ACCOUNT}\n    namespace: {CONTROL_NAMESPACE}\n---\napiVersion: rbac.authorization.k8s.io/v1\nkind: Role\nmetadata:\n  name: deplj-application-operator\n  namespace: {CONTROL_NAMESPACE}\nrules:\n  - apiGroups: ['', apps, batch, networking.k8s.io, autoscaling]\n    resources: [pods, pods/log, services, endpoints, configmaps, secrets, persistentvolumeclaims, events, serviceaccounts, deployments, statefulsets, daemonsets, replicasets, jobs, cronjobs, ingresses, networkpolicies, horizontalpodautoscalers]\n    verbs: [get, list, watch, create, update, patch, delete]\n---\napiVersion: rbac.authorization.k8s.io/v1\nkind: RoleBinding\nmetadata:\n  name: deplj-application-operator\n  namespace: {CONTROL_NAMESPACE}\nroleRef:\n  apiGroup: rbac.authorization.k8s.io\n  kind: Role\n  name: deplj-application-operator\nsubjects:\n  - kind: ServiceAccount\n    name: {SERVICE_ACCOUNT}\n    namespace: {CONTROL_NAMESPACE}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_binds_operation_plan_and_cluster() {
        let operation_id = "018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0001";
        let cluster_id = "018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0002";
        let plan_id = "a".repeat(64);
        let input = ProvisionCredentialsInput {
            operation_id: operation_id.into(),
            plan_id: plan_id.clone(),
            cluster_id: cluster_id.into(),
            advertise_address: "192.168.1.30".parse().unwrap(),
            confirmation: format!("credentials:{operation_id}:{plan_id}:{cluster_id}"),
        };
        assert!(validate_confirmation(&input).is_ok());
        let mut wrong = input;
        wrong.cluster_id = "018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0003".into();
        assert!(validate_confirmation(&wrong).is_err());

        let registration = CompleteRegistrationInput {
            operation_id: operation_id.into(),
            plan_id: plan_id.clone(),
            cluster_id: cluster_id.into(),
            confirmation: format!("register:{operation_id}:{plan_id}:{cluster_id}"),
        };
        assert!(validate_registration_confirmation(&registration).is_ok());
    }

    #[test]
    fn rbac_is_not_cluster_admin_and_token_kubeconfig_is_embedded() {
        let manifest = rbac_manifest();
        assert!(!manifest.contains("cluster-admin"));
        assert!(!manifest.contains("verbs: ['*']"));
        assert!(manifest.contains("kind: Role\n"));
        assert!(manifest.contains("resources: [nodes, namespaces]"));
        for document in manifest.split("\n---\n") {
            serde_yaml::from_str::<serde_yaml::Value>(document).unwrap();
        }
        let kubeconfig =
            render_kubeconfig("192.168.1.30".parse().unwrap(), "Y2E=", "sensitive-token");
        assert!(kubeconfig.contains("certificate-authority-data: Y2E="));
        assert!(kubeconfig.contains("token: sensitive-token"));
        assert!(!kubeconfig.contains("exec:"));
    }
}
