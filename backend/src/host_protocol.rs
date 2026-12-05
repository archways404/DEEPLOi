use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::host_acceptance::{ServiceNotReady, VerifyInstallInput, verify_install};
use crate::host_credentials::{
    CompleteRegistrationInput, ProvisionCredentialsInput, complete_registration,
    provision_credentials,
};
use crate::host_executor::{ExecuteInstallInput, execute_install_bootstrap};
use crate::host_install::{InstallPlanInput, plan_install};
use crate::host_namespace::{
    ApplyNamespaceGrantInput, PlanNamespaceGrantInput, apply_namespace_grant, plan_namespace_grant,
};
use crate::host_preflight::{HostPreflightReport, K3S_AMD64_SHA256, K3S_VERSION};

use crate::host_rotation::{
    RevokeCredentialInput, RotationIdentity, prepare_rotation, revoke_previous,
};

pub const HOST_PROTOCOL: &str = "deplj.host.v1";
pub const HOST_SOCKET: &str = "/run/deplj/host-helper.sock";
pub const HOST_CONFIG: &str = "/etc/deplj/host-helper.json";
pub const MAX_REQUEST_BYTES: usize = 16 * 1024;
static HOST_MUTATION: Mutex<()> = Mutex::const_new(());

#[derive(Debug)]
pub(crate) struct HostOperationInProgress;

impl HostOperationInProgress {
    pub(crate) const CODE: &'static str = "host_operation_in_progress";
}

impl std::fmt::Display for HostOperationInProgress {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("A managed host operation is in progress. Retry after it finishes.")
    }
}

impl std::error::Error for HostOperationInProgress {}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HostRequest {
    pub protocol: String,
    pub request_id: String,
    pub operation: HostOperation,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HostOperation {
    Status,
    Preflight,
    PlanInstall(InstallPlanInput),
    ExecuteInstall(ExecuteInstallInput),
    VerifyInstall(VerifyInstallInput),
    ProvisionCredentials(ProvisionCredentialsInput),
    CompleteRegistration(CompleteRegistrationInput),
    PlanNamespaceGrant(PlanNamespaceGrantInput),
    ApplyNamespaceGrant(ApplyNamespaceGrantInput),
    PrepareCredentialRotation(RotationIdentity),
    RevokePreviousCredential(RevokeCredentialInput),
}

impl HostOperation {
    pub(crate) fn changes_host(&self) -> bool {
        match self {
            Self::Status | Self::Preflight | Self::PlanInstall(_) | Self::PlanNamespaceGrant(_) => {
                false
            }
            Self::ExecuteInstall(_)
            | Self::VerifyInstall(_)
            | Self::ProvisionCredentials(_)
            | Self::CompleteRegistration(_)
            | Self::ApplyNamespaceGrant(_)
            | Self::PrepareCredentialRotation(_)
            | Self::RevokePreviousCredential(_) => true,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Preflight => "preflight",
            Self::PlanInstall(_) => "plan_install",
            Self::ExecuteInstall(_) => "execute_install",
            Self::VerifyInstall(_) => "verify_install",
            Self::ProvisionCredentials(_) => "provision_credentials",
            Self::CompleteRegistration(_) => "complete_registration",
            Self::PlanNamespaceGrant(_) => "plan_namespace_grant",
            Self::ApplyNamespaceGrant(_) => "apply_namespace_grant",
            Self::PrepareCredentialRotation(_) => "prepare_credential_rotation",
            Self::RevokePreviousCredential(_) => "revoke_previous_credential",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct HostResponse {
    pub protocol: &'static str,
    pub request_id: Option<String>,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<HostProtocolError>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HostProtocolError {
    pub code: &'static str,
    pub message: String,
}

impl HostResponse {
    pub fn denied() -> Self {
        Self::error(None, "permission_denied", "Peer UID is not authorized")
    }

    pub fn too_large() -> Self {
        Self::error(
            None,
            "request_too_large",
            format!("Request exceeds {MAX_REQUEST_BYTES} bytes"),
        )
    }

    fn success(request_id: String, result: Value) -> Self {
        Self {
            protocol: HOST_PROTOCOL,
            request_id: Some(request_id),
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    fn error(request_id: Option<String>, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            protocol: HOST_PROTOCOL,
            request_id,
            ok: false,
            result: None,
            error: Some(HostProtocolError {
                code,
                message: message.into(),
            }),
        }
    }
}

pub fn handle_request(bytes: &[u8]) -> HostResponse {
    handle_request_with(bytes, HostPreflightReport::collect)
}

pub async fn handle_request_async(bytes: &[u8]) -> HostResponse {
    handle_request_with_mutation_lock(bytes, &HOST_MUTATION).await
}

async fn handle_request_with_mutation_lock(bytes: &[u8], mutation: &Mutex<()>) -> HostResponse {
    if bytes.len() > MAX_REQUEST_BYTES {
        return HostResponse::too_large();
    }
    let request = match serde_json::from_slice::<HostRequest>(bytes) {
        Ok(request) => request,
        Err(error) => {
            return HostResponse::error(
                None,
                "invalid_request",
                format!("Request does not match the allowlisted schema: {error}"),
            );
        }
    };
    if request.protocol != HOST_PROTOCOL {
        return HostResponse::error(
            Some(request.request_id),
            "unsupported_protocol",
            format!("Expected protocol {HOST_PROTOCOL}"),
        );
    }
    if Uuid::parse_str(&request.request_id).is_err() {
        return HostResponse::error(None, "invalid_request_id", "request_id must be a UUID");
    }
    let _mutation_guard = if request.operation.changes_host() {
        match mutation.try_lock() {
            Ok(guard) => Some(guard),
            Err(_) => {
                return HostResponse::error(
                    Some(request.request_id),
                    HostOperationInProgress::CODE,
                    HostOperationInProgress.to_string(),
                );
            }
        }
    } else {
        None
    };
    match request.operation {
        HostOperation::ExecuteInstall(input) => match execute_install_bootstrap(input).await {
            Ok(result) => match serde_json::to_value(result) {
                Ok(result) => HostResponse::success(request.request_id, result),
                Err(_) => HostResponse::error(
                    Some(request.request_id),
                    "internal_error",
                    "Install result could not be serialized",
                ),
            },
            Err(error) => HostResponse::error(
                Some(request.request_id),
                "install_bootstrap_failed",
                error.to_string(),
            ),
        },
        HostOperation::VerifyInstall(input) => match verify_install(input).await {
            Ok(result) => match serde_json::to_value(result) {
                Ok(result) => HostResponse::success(request.request_id, result),
                Err(_) => HostResponse::error(
                    Some(request.request_id),
                    "internal_error",
                    "Install acceptance result could not be serialized",
                ),
            },
            Err(error) if error.is::<ServiceNotReady>() => HostResponse::error(
                Some(request.request_id),
                ServiceNotReady::CODE,
                error.to_string(),
            ),
            Err(error) => HostResponse::error(
                Some(request.request_id),
                "install_acceptance_failed",
                error.to_string(),
            ),
        },
        HostOperation::ProvisionCredentials(input) => match provision_credentials(input).await {
            Ok(result) => match serde_json::to_value(result) {
                Ok(result) => HostResponse::success(request.request_id, result),
                Err(_) => HostResponse::error(
                    Some(request.request_id),
                    "internal_error",
                    "Credential envelope could not be serialized",
                ),
            },
            Err(error) => HostResponse::error(
                Some(request.request_id),
                "credential_provisioning_failed",
                error.to_string(),
            ),
        },
        HostOperation::CompleteRegistration(input) => match complete_registration(input) {
            Ok(result) => match serde_json::to_value(result) {
                Ok(result) => HostResponse::success(request.request_id, result),
                Err(_) => HostResponse::error(
                    Some(request.request_id),
                    "internal_error",
                    "Registration evidence could not be serialized",
                ),
            },
            Err(error) => HostResponse::error(
                Some(request.request_id),
                "registration_completion_failed",
                error.to_string(),
            ),
        },
        HostOperation::ApplyNamespaceGrant(input) => match apply_namespace_grant(input).await {
            Ok(result) => match serde_json::to_value(result) {
                Ok(result) => HostResponse::success(request.request_id, result),
                Err(_) => HostResponse::error(
                    Some(request.request_id),
                    "internal_error",
                    "Namespace grant evidence could not be serialized",
                ),
            },
            Err(error) => HostResponse::error(
                Some(request.request_id),
                "namespace_grant_failed",
                error.to_string(),
            ),
        },
        HostOperation::PrepareCredentialRotation(input) => match prepare_rotation(input).await {
            Ok(result) => HostResponse::success(request.request_id, result),
            Err(error) => HostResponse::error(
                Some(request.request_id),
                "credential_preparation_failed",
                error.to_string(),
            ),
        },
        HostOperation::RevokePreviousCredential(input) => match revoke_previous(input).await {
            Ok(result) => HostResponse::success(request.request_id, result),
            Err(error) => HostResponse::error(
                Some(request.request_id),
                "credential_revocation_failed",
                error.to_string(),
            ),
        },
        _ => handle_request(bytes),
    }
}

fn handle_request_with(
    bytes: &[u8],
    collect_preflight: impl FnOnce() -> HostPreflightReport,
) -> HostResponse {
    if bytes.len() > MAX_REQUEST_BYTES {
        return HostResponse::too_large();
    }
    let request = match serde_json::from_slice::<HostRequest>(bytes) {
        Ok(request) => request,
        Err(error) => {
            return HostResponse::error(
                None,
                "invalid_request",
                format!("Request does not match the allowlisted schema: {error}"),
            );
        }
    };
    if request.protocol != HOST_PROTOCOL {
        return HostResponse::error(
            Some(request.request_id),
            "unsupported_protocol",
            format!("Expected protocol {HOST_PROTOCOL}"),
        );
    }
    if Uuid::parse_str(&request.request_id).is_err() {
        return HostResponse::error(None, "invalid_request_id", "request_id must be a UUID");
    }
    match request.operation {
        HostOperation::Status => HostResponse::success(
            request.request_id,
            json!({
                "helper_version":crate::VERSION,
                "protocol":HOST_PROTOCOL,
                "socket":HOST_SOCKET,
                "mutating":true,
                "operations":["status","preflight","plan_install","execute_install","verify_install","provision_credentials","complete_registration","plan_namespace_grant","apply_namespace_grant","prepare_credential_rotation","revoke_previous_credential"],
                "target":{"distribution":"k3s","version":K3S_VERSION,"sha256":K3S_AMD64_SHA256}
            }),
        ),
        HostOperation::Preflight => match serde_json::to_value(collect_preflight()) {
            Ok(report) => HostResponse::success(request.request_id, report),
            Err(_) => HostResponse::error(
                Some(request.request_id),
                "internal_error",
                "Preflight report could not be serialized",
            ),
        },
        HostOperation::PlanInstall(input) => match plan_install(input, collect_preflight()) {
            Ok(plan) => match serde_json::to_value(plan) {
                Ok(plan) => HostResponse::success(request.request_id, plan),
                Err(_) => HostResponse::error(
                    Some(request.request_id),
                    "internal_error",
                    "Install plan could not be serialized",
                ),
            },
            Err(error) => HostResponse::error(
                Some(request.request_id),
                "invalid_install_configuration",
                error,
            ),
        },
        HostOperation::PlanNamespaceGrant(input) => match plan_namespace_grant(input) {
            Ok(plan) => match serde_json::to_value(plan) {
                Ok(plan) => HostResponse::success(request.request_id, plan),
                Err(_) => HostResponse::error(
                    Some(request.request_id),
                    "internal_error",
                    "Namespace grant plan could not be serialized",
                ),
            },
            Err(error) => HostResponse::error(
                Some(request.request_id),
                "invalid_namespace_grant",
                error.to_string(),
            ),
        },
        HostOperation::ExecuteInstall(_)
        | HostOperation::VerifyInstall(_)
        | HostOperation::ProvisionCredentials(_)
        | HostOperation::CompleteRegistration(_)
        | HostOperation::ApplyNamespaceGrant(_)
        | HostOperation::PrepareCredentialRotation(_)
        | HostOperation::RevokePreviousCredential(_) => HostResponse::error(
            Some(request.request_id),
            "async_operation_required",
            "mutating operations must be handled by the asynchronous host service",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_preflight::HostFacts;

    fn request(operation: &str) -> Vec<u8> {
        format!(
            r#"{{"protocol":"{HOST_PROTOCOL}","request_id":"018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0001","operation":"{operation}"}}"#
        )
        .into_bytes()
    }

    fn test_report() -> HostPreflightReport {
        crate::host_preflight::evaluate(HostFacts {
            platform: "linux".into(),
            os_id: "debian".into(),
            os_version: "13".into(),
            architecture: "x86_64".into(),
            kernel_release: "6.1.0-amd64".into(),
            container_environment: None,
            systemd: true,
            cgroups: true,
            cpu_cores: 4,
            memory_bytes: 8 * 1024 * 1024 * 1024,
            disk_available_bytes: 64 * 1024 * 1024 * 1024,
            missing_commands: vec![],
            conflicts: vec![],
            occupied_ports: vec![],
            listener_probe_ok: true,
            dns_configured: true,
        })
    }

    #[test]
    fn protocol_exposes_only_typed_operations() {
        let response = handle_request_with(&request("status"), test_report);
        assert!(response.ok);
        assert_eq!(
            response.result.unwrap()["operations"],
            json!([
                "status",
                "preflight",
                "plan_install",
                "execute_install",
                "verify_install",
                "provision_credentials",
                "complete_registration",
                "plan_namespace_grant",
                "apply_namespace_grant",
                "prepare_credential_rotation",
                "revoke_previous_credential"
            ])
        );

        let response = handle_request_with(&request("preflight"), test_report);
        assert!(response.ok);
        assert_eq!(response.result.unwrap()["ready"], true);

        let plan = br#"{"protocol":"deplj.host.v1","request_id":"018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0001","operation":{"plan_install":{"node_name":"deplj-home","advertise_address":"192.168.1.30"}}}"#;
        let response = handle_request_with(plan, test_report);
        assert!(response.ok);
        assert_eq!(response.result.unwrap()["mode"], "install_plan");

        let namespace_plan = br#"{"protocol":"deplj.host.v1","request_id":"018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0001","operation":{"plan_namespace_grant":{"cluster_id":"018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0010","namespace":"studio-production"}}}"#;
        let response = handle_request_with(namespace_plan, test_report);
        assert!(response.ok);
        assert_eq!(response.result.unwrap()["mode"], "namespace_grant_plan");
    }

    #[tokio::test]
    async fn execute_install_requires_a_valid_typed_request_before_dispatch() {
        let request = br#"{"protocol":"deplj.host.v1","request_id":"018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0001","operation":{"execute_install":{"node_name":"deplj-home","advertise_address":"192.168.1.30","plan_id":"invalid","confirmation":"install:invalid"}}}"#;
        let response = handle_request_async(request).await;
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, "install_bootstrap_failed");
    }

    #[tokio::test]
    async fn simultaneous_host_mutations_conflict_while_status_remains_available() {
        let mutation = Mutex::new(());
        let guard = mutation.lock().await;
        let verify = br#"{"protocol":"deplj.host.v1","request_id":"018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0001","operation":{"verify_install":{"operation_id":"invalid","plan_id":"invalid","confirmation":"invalid"}}}"#;
        let response = handle_request_with_mutation_lock(verify, &mutation).await;
        assert_eq!(response.error.unwrap().code, HostOperationInProgress::CODE);
        assert!(
            handle_request_with_mutation_lock(&request("status"), &mutation)
                .await
                .ok
        );
        drop(guard);
        let response = handle_request_with_mutation_lock(verify, &mutation).await;
        assert_eq!(response.error.unwrap().code, "install_acceptance_failed");
    }

    #[test]
    fn arbitrary_commands_arguments_and_fields_are_rejected() {
        for body in [
            request("exec"),
            br#"{"protocol":"deplj.host.v1","request_id":"018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0001","operation":"status","command":"sh"}"#.to_vec(),
            br#"{"protocol":"deplj.host.v1","request_id":"018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0001","operation":{"name":"status","args":["--root"]}}"#.to_vec(),
            br#"{"protocol":"deplj.host.v1","request_id":"018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0001","operation":{"plan_install":{"node_name":"deplj-home","advertise_address":"192.168.1.30","command":"sh"}}}"#.to_vec(),
        ] {
            let response = handle_request_with(&body, test_report);
            assert!(!response.ok);
            assert_eq!(response.error.unwrap().code, "invalid_request");
        }
    }

    #[test]
    fn protocol_version_identity_and_size_fail_closed() {
        let invalid_version = String::from_utf8(request("status"))
            .unwrap()
            .replace(HOST_PROTOCOL, "deplj.host.v2");
        assert_eq!(
            handle_request_with(invalid_version.as_bytes(), test_report)
                .error
                .unwrap()
                .code,
            "unsupported_protocol"
        );
        assert_eq!(
            handle_request_with(&vec![b'x'; MAX_REQUEST_BYTES + 1], test_report)
                .error
                .unwrap()
                .code,
            "request_too_large"
        );
        let invalid_id = String::from_utf8(request("status"))
            .unwrap()
            .replace("018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0001", "not-a-uuid");
        assert_eq!(
            handle_request_with(invalid_id.as_bytes(), test_report)
                .error
                .unwrap()
                .code,
            "invalid_request_id"
        );
    }
}
