use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[cfg(unix)]
use serde_json::Value;

#[cfg(unix)]
use crate::host_acceptance::run_kubectl;

const CONTROL_NAMESPACE: &str = "deplj-system";
const SERVICE_ACCOUNT: &str = "deplj-control-plane";
const OPERATOR_ROLE: &str = "deplj-application-operator";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanNamespaceGrantInput {
    pub cluster_id: String,
    pub namespace: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyNamespaceGrantInput {
    pub cluster_id: String,
    pub namespace: String,
    pub plan_id: String,
    pub confirmation: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NamespaceGrantPlan {
    pub schema_version: u8,
    pub mode: &'static str,
    pub mutating: bool,
    pub cluster_id: String,
    pub namespace: String,
    pub plan_id: String,
    pub manifest_sha256: String,
    pub resources: Vec<&'static str>,
    pub permissions: Vec<&'static str>,
    pub preserves_existing_namespace: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct NamespaceGrantEvidence {
    pub schema_version: u8,
    pub cluster_id: String,
    pub namespace: String,
    pub plan_id: String,
    pub manifest_sha256: String,
    pub phase: &'static str,
    pub complete: bool,
    pub checks: Vec<&'static str>,
}

pub fn plan_namespace_grant(input: PlanNamespaceGrantInput) -> Result<NamespaceGrantPlan> {
    validate_identity(&input.cluster_id, &input.namespace)?;
    let manifest = render_manifest(&input.cluster_id, &input.namespace);
    let manifest_sha256 = content_hash(&manifest);
    let plan_id = content_hash(&format!(
        "deplj.namespace-grant.v1\n{}\n{}\n{}",
        input.cluster_id, input.namespace, manifest_sha256
    ));
    Ok(NamespaceGrantPlan {
        schema_version: 1,
        mode: "namespace_grant_plan",
        mutating: false,
        cluster_id: input.cluster_id,
        namespace: input.namespace,
        plan_id,
        manifest_sha256,
        resources: vec!["Namespace", "Role", "RoleBinding"],
        permissions: vec![
            "manage_namespaced_workloads",
            "manage_namespaced_configuration",
            "manage_namespaced_secrets",
            "manage_namespaced_storage_claims",
            "apply_namespaced_workload_guardrails",
        ],
        preserves_existing_namespace: true,
    })
}

pub async fn apply_namespace_grant(
    input: ApplyNamespaceGrantInput,
) -> Result<NamespaceGrantEvidence> {
    let plan = plan_namespace_grant(PlanNamespaceGrantInput {
        cluster_id: input.cluster_id.clone(),
        namespace: input.namespace.clone(),
    })?;
    if input.plan_id != plan.plan_id {
        bail!("the reviewed namespace grant plan is stale");
    }
    let expected = format!(
        "grant:{}:{}:{}",
        input.cluster_id, input.namespace, input.plan_id
    );
    if !constant_time_eq::constant_time_eq(input.confirmation.as_bytes(), expected.as_bytes()) {
        bail!("confirmation must exactly match grant:<cluster-id>:<namespace>:<plan-id>");
    }

    #[cfg(not(unix))]
    {
        bail!("managed namespace grants are supported only on Linux")
    }
    #[cfg(unix)]
    {
        apply_linux(plan).await
    }
}

#[cfg(unix)]
async fn apply_linux(plan: NamespaceGrantPlan) -> Result<NamespaceGrantEvidence> {
    refuse_unowned_namespace(&plan.cluster_id, &plan.namespace).await?;
    let manifest = render_manifest(&plan.cluster_id, &plan.namespace);
    run_kubectl(
        &[
            "apply",
            "--server-side",
            "--field-manager=deplj-host-helper",
            "-f",
            "-",
        ],
        Some(manifest.as_bytes()),
        90,
    )
    .await
    .context("apply fixed namespace grant")?;

    verify_namespace_identity(&plan.cluster_id, &plan.namespace).await?;
    verify_permission(&plan.namespace, &["create", "deployments.apps"], true).await?;
    verify_permission(&plan.namespace, &["create", "secrets"], true).await?;
    verify_permission(&plan.namespace, &["create", "persistentvolumeclaims"], true).await?;
    for resource in [
        "roles.rbac.authorization.k8s.io",
        "rolebindings.rbac.authorization.k8s.io",
        "resourcequotas",
        "limitranges",
    ] {
        verify_permission(&plan.namespace, &["patch", resource], true).await?;
    }
    verify_permission(&plan.namespace, &["delete", "namespaces"], false).await?;

    Ok(NamespaceGrantEvidence {
        schema_version: 1,
        cluster_id: plan.cluster_id,
        namespace: plan.namespace,
        plan_id: plan.plan_id,
        manifest_sha256: plan.manifest_sha256,
        phase: "namespace_granted",
        complete: true,
        checks: vec![
            "namespace_identity",
            "deployment_write",
            "secret_write",
            "storage_claim_write",
            "workload_guardrails_write",
            "namespace_delete_denied",
        ],
    })
}

#[cfg(unix)]
async fn refuse_unowned_namespace(cluster_id: &str, namespace: &str) -> Result<()> {
    let output = run_kubectl(
        &[
            "get",
            "namespace",
            namespace,
            "--ignore-not-found",
            "-o",
            "json",
        ],
        None,
        30,
    )
    .await?;
    if output.is_empty() {
        return Ok(());
    }
    let value: Value = serde_json::from_slice(&output).context("parse existing namespace")?;
    let managed_by = value
        .pointer("/metadata/labels/deplj.io~1managed-by")
        .and_then(Value::as_str);
    let owner = value
        .pointer("/metadata/labels/deplj.io~1cluster-id")
        .and_then(Value::as_str);
    if managed_by != Some("deplj") || owner != Some(cluster_id) {
        bail!("the namespace already exists without matching DEPLj ownership labels");
    }
    Ok(())
}

#[cfg(unix)]
async fn verify_namespace_identity(cluster_id: &str, namespace: &str) -> Result<()> {
    let output = run_kubectl(&["get", "namespace", namespace, "-o", "json"], None, 30).await?;
    let value: Value = serde_json::from_slice(&output).context("parse granted namespace")?;
    if value
        .pointer("/metadata/labels/deplj.io~1managed-by")
        .and_then(Value::as_str)
        != Some("deplj")
        || value
            .pointer("/metadata/labels/deplj.io~1cluster-id")
            .and_then(Value::as_str)
            != Some(cluster_id)
    {
        bail!("namespace ownership verification failed");
    }
    Ok(())
}

#[cfg(unix)]
async fn verify_permission(namespace: &str, action: &[&str], expected: bool) -> Result<()> {
    let mut arguments = vec!["auth", "can-i"];
    arguments.extend_from_slice(action);
    arguments.extend([
        "--namespace",
        namespace,
        "--as=system:serviceaccount:deplj-system:deplj-control-plane",
    ]);
    let output = run_kubectl(&arguments, None, 30).await?;
    let allowed = String::from_utf8_lossy(&output).trim() == "yes";
    if allowed != expected {
        bail!(
            "namespace permission probe for '{}' returned {allowed}, expected {expected}",
            action.join(" ")
        );
    }
    Ok(())
}

fn validate_identity(cluster_id: &str, namespace: &str) -> Result<()> {
    let parsed = uuid::Uuid::parse_str(cluster_id).context("cluster_id must be a UUID")?;
    if parsed.to_string() != cluster_id {
        bail!("cluster_id must use canonical UUID formatting");
    }
    let valid = !namespace.is_empty()
        && namespace.len() <= 63
        && namespace
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !namespace.starts_with('-')
        && !namespace.ends_with('-');
    if !valid {
        bail!("namespace must be a lowercase DNS label between 1 and 63 characters");
    }
    if namespace == "default"
        || namespace == CONTROL_NAMESPACE
        || namespace == "deplj-system-acceptance"
        || namespace.starts_with("kube-")
    {
        bail!("system namespaces cannot receive application grants");
    }
    Ok(())
}

fn render_manifest(cluster_id: &str, namespace: &str) -> String {
    format!(
        "apiVersion: v1\nkind: Namespace\nmetadata:\n  name: {namespace}\n  labels:\n    deplj.io/managed-by: deplj\n    deplj.io/cluster-id: {cluster_id}\n---\napiVersion: rbac.authorization.k8s.io/v1\nkind: Role\nmetadata:\n  name: {OPERATOR_ROLE}\n  namespace: {namespace}\n  labels:\n    deplj.io/managed-by: deplj\nrules:\n  - apiGroups: ['', apps, batch, networking.k8s.io, autoscaling]\n    resources: [pods, pods/log, services, endpoints, configmaps, secrets, persistentvolumeclaims, events, serviceaccounts, deployments, statefulsets, daemonsets, replicasets, jobs, cronjobs, ingresses, networkpolicies, horizontalpodautoscalers]\n    verbs: [get, list, watch, create, update, patch, delete]\n  - apiGroups: ['']\n    resources: [resourcequotas, limitranges]\n    verbs: [get, list, create, patch]\n  - apiGroups: [rbac.authorization.k8s.io]\n    resources: [roles, rolebindings]\n    verbs: [get, list, create, patch]\n---\napiVersion: rbac.authorization.k8s.io/v1\nkind: RoleBinding\nmetadata:\n  name: {OPERATOR_ROLE}\n  namespace: {namespace}\n  labels:\n    deplj.io/managed-by: deplj\nroleRef:\n  apiGroup: rbac.authorization.k8s.io\n  kind: Role\n  name: {OPERATOR_ROLE}\nsubjects:\n  - kind: ServiceAccount\n    name: {SERVICE_ACCOUNT}\n    namespace: {CONTROL_NAMESPACE}\n"
    )
}

fn content_hash(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLUSTER_ID: &str = "018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0010";

    #[test]
    fn plan_is_content_addressed_and_contains_only_fixed_resources() {
        let plan = plan_namespace_grant(PlanNamespaceGrantInput {
            cluster_id: CLUSTER_ID.into(),
            namespace: "studio-production".into(),
        })
        .unwrap();
        assert_eq!(plan.plan_id.len(), 64);
        assert_eq!(plan.manifest_sha256.len(), 64);
        assert_eq!(plan.resources, ["Namespace", "Role", "RoleBinding"]);
        assert!(plan.preserves_existing_namespace);
        let manifest = render_manifest(CLUSTER_ID, "studio-production");
        assert!(manifest.contains("namespace: studio-production"));
        assert!(manifest.contains("name: deplj-control-plane"));
        assert!(manifest.contains("resources: [resourcequotas, limitranges]"));
        assert!(manifest.contains("resources: [roles, rolebindings]"));
        assert!(!manifest.contains("ClusterRoleBinding"));
        assert!(!manifest.contains("escalate"));
        assert!(!manifest.contains("verbs: [bind"));
    }

    #[test]
    fn system_and_ambiguous_namespaces_are_rejected() {
        for namespace in [
            "default",
            "kube-system",
            "deplj-system",
            "deplj-system-acceptance",
            "Uppercase",
            "-broken",
        ] {
            assert!(
                plan_namespace_grant(PlanNamespaceGrantInput {
                    cluster_id: CLUSTER_ID.into(),
                    namespace: namespace.into(),
                })
                .is_err(),
                "{namespace} should be rejected"
            );
        }
    }

    #[tokio::test]
    async fn apply_requires_the_exact_content_addressed_confirmation() {
        let plan = plan_namespace_grant(PlanNamespaceGrantInput {
            cluster_id: CLUSTER_ID.into(),
            namespace: "studio-production".into(),
        })
        .unwrap();
        let error = apply_namespace_grant(ApplyNamespaceGrantInput {
            cluster_id: CLUSTER_ID.into(),
            namespace: "studio-production".into(),
            plan_id: plan.plan_id,
            confirmation: "grant:wrong".into(),
        })
        .await
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("confirmation must exactly match")
        );
    }
}
