use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::host_preflight::{HostPreflightReport, K3S_AMD64_SHA256, K3S_AMD64_URL, K3S_VERSION};

const ARTIFACT_DIRECTORY: &str = "/var/lib/deplj-host/artifacts";
const OPERATION_DIRECTORY: &str = "/var/lib/deplj-host/operations";
pub(crate) const K3S_BINARY: &str = "/usr/local/bin/k3s";
pub(crate) const K3S_CONFIG_DIRECTORY: &str = "/etc/rancher/k3s";
pub(crate) const K3S_CONFIG: &str = "/etc/rancher/k3s/config.yaml";
pub(crate) const K3S_DATA_DIRECTORY: &str = "/var/lib/rancher/k3s";
pub(crate) const K3S_SERVICE: &str = "/etc/systemd/system/k3s.service";
const K3S_SERVICE_ACTION: &str = "daemon_reload_enable_queue_start";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallPlanInput {
    pub node_name: String,
    pub advertise_address: Ipv4Addr,
}

#[derive(Debug, Clone, Serialize)]
pub struct ManagedK3sInstallPlan {
    pub schema_version: u8,
    pub mode: &'static str,
    pub mutating: bool,
    pub ready: bool,
    pub plan_id: String,
    pub target: InstallTarget,
    pub configuration: InstallConfiguration,
    pub actions: Vec<InstallAction>,
    pub verification: Vec<InstallVerification>,
    pub blockers: Vec<InstallBlocker>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallTarget {
    pub distribution: &'static str,
    pub version: &'static str,
    pub architecture: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallConfiguration {
    pub node_name: String,
    pub advertise_address: Ipv4Addr,
    pub disabled_components: Vec<&'static str>,
    pub secrets_encryption: bool,
    pub kubeconfig_mode: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InstallAction {
    EnsureDirectory {
        path: &'static str,
        owner: &'static str,
        mode: &'static str,
    },
    DownloadArtifact {
        source: &'static str,
        destination: String,
        sha256: &'static str,
        maximum_bytes: u64,
    },
    InstallFile {
        source: String,
        destination: &'static str,
        owner: &'static str,
        mode: &'static str,
    },
    WriteFile {
        destination: &'static str,
        owner: &'static str,
        mode: &'static str,
        content_sha256: String,
        content: String,
    },
    ManageService {
        unit: &'static str,
        action: &'static str,
        timeout_seconds: u16,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallVerification {
    pub id: &'static str,
    pub required: bool,
    pub detail: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallBlocker {
    pub check_id: String,
    pub detail: String,
    pub remediation: Option<&'static str>,
}

pub fn plan_install(
    input: InstallPlanInput,
    preflight: HostPreflightReport,
) -> Result<ManagedK3sInstallPlan, String> {
    validate_node_name(&input.node_name)?;
    validate_address(input.advertise_address)?;

    let artifact = format!("{ARTIFACT_DIRECTORY}/k3s-{K3S_VERSION}-linux-amd64");
    let config = render_k3s_config(&input);
    let service = render_k3s_service();
    let plan_id = content_hash(&format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}",
        K3S_VERSION,
        K3S_AMD64_SHA256,
        input.node_name,
        input.advertise_address,
        config,
        service,
        K3S_SERVICE_ACTION
    ));
    let blockers = preflight
        .checks
        .into_iter()
        .filter(|check| check.required && check.status != crate::host_preflight::CheckStatus::Pass)
        .map(|check| InstallBlocker {
            check_id: check.id.into(),
            detail: check.detail,
            remediation: check.remediation,
        })
        .collect::<Vec<_>>();

    Ok(ManagedK3sInstallPlan {
        schema_version: 1,
        mode: "install_plan",
        mutating: false,
        ready: blockers.is_empty(),
        plan_id,
        target: InstallTarget {
            distribution: "k3s",
            version: K3S_VERSION,
            architecture: "linux-amd64",
            url: K3S_AMD64_URL,
            sha256: K3S_AMD64_SHA256,
        },
        configuration: InstallConfiguration {
            node_name: input.node_name,
            advertise_address: input.advertise_address,
            disabled_components: vec!["traefik", "servicelb"],
            secrets_encryption: true,
            kubeconfig_mode: "0600",
        },
        actions: vec![
            directory(ARTIFACT_DIRECTORY, "0700"),
            directory(OPERATION_DIRECTORY, "0700"),
            InstallAction::DownloadArtifact {
                source: K3S_AMD64_URL,
                destination: artifact.clone(),
                sha256: K3S_AMD64_SHA256,
                maximum_bytes: 256 * 1024 * 1024,
            },
            InstallAction::InstallFile {
                source: artifact,
                destination: K3S_BINARY,
                owner: "root:root",
                mode: "0755",
            },
            directory(K3S_CONFIG_DIRECTORY, "0700"),
            directory(K3S_DATA_DIRECTORY, "0700"),
            InstallAction::WriteFile {
                destination: K3S_CONFIG,
                owner: "root:root",
                mode: "0600",
                content_sha256: content_hash(&config),
                content: config,
            },
            InstallAction::WriteFile {
                destination: K3S_SERVICE,
                owner: "root:root",
                mode: "0644",
                content_sha256: content_hash(&service),
                content: service,
            },
            InstallAction::ManageService {
                unit: "k3s.service",
                action: K3S_SERVICE_ACTION,
                timeout_seconds: 180,
            },
        ],
        verification: vec![
            verification("service", "k3s.service is active and stable"),
            verification(
                "api",
                "the local Kubernetes API reports the pinned server version",
            ),
            verification("node", "the configured node reaches Ready"),
            verification(
                "scheduling",
                "a disposable workload schedules and reaches Ready",
            ),
            verification(
                "dns",
                "the disposable workload resolves kubernetes.default.svc",
            ),
            verification(
                "storage",
                "a disposable PVC binds and survives pod replacement",
            ),
            verification(
                "metrics",
                "metrics.k8s.io returns node and pod resource metrics",
            ),
            verification(
                "credentials",
                "a least-privilege DEPLj service account passes its permission probe",
            ),
        ],
        blockers,
    })
}

fn directory(path: &'static str, mode: &'static str) -> InstallAction {
    InstallAction::EnsureDirectory {
        path,
        owner: "root:root",
        mode,
    }
}

fn verification(id: &'static str, detail: &'static str) -> InstallVerification {
    InstallVerification {
        id,
        required: true,
        detail,
    }
}

fn validate_node_name(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 63
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        || value.starts_with('-')
        || value.ends_with('-')
    {
        return Err("node_name must be a lowercase DNS label between 1 and 63 characters".into());
    }
    Ok(())
}

fn validate_address(address: Ipv4Addr) -> Result<(), String> {
    if address.is_unspecified()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_multicast()
        || address.is_broadcast()
    {
        return Err("advertise_address must be a usable non-loopback IPv4 host address".into());
    }
    Ok(())
}

pub(crate) fn render_k3s_config(input: &InstallPlanInput) -> String {
    format!(
        "node-name: \"{}\"\nnode-ip: \"{}\"\nadvertise-address: \"{}\"\ntls-san:\n  - \"{}\"\nwrite-kubeconfig-mode: \"0600\"\nsecrets-encryption: true\ndisable:\n  - traefik\n  - servicelb\n",
        input.node_name, input.advertise_address, input.advertise_address, input.advertise_address
    )
}

pub(crate) fn render_k3s_service() -> String {
    // Keep the process controls aligned with the upstream k3s.service template while
    // intentionally omitting environment files and the install-script shell precheck.
    "[Unit]\nDescription=DEPLj-managed k3s server\nDocumentation=https://docs.k3s.io\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nType=notify\nExecStartPre=-/sbin/modprobe br_netfilter\nExecStartPre=-/sbin/modprobe overlay\nExecStart=/usr/local/bin/k3s server --config /etc/rancher/k3s/config.yaml\nKillMode=process\nDelegate=yes\nLimitNOFILE=1048576\nLimitNPROC=infinity\nLimitCORE=infinity\nTasksMax=infinity\nTimeoutStartSec=0\nRestart=always\nRestartSec=5s\n\n[Install]\nWantedBy=multi-user.target\n".into()
}

fn content_hash(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_preflight::{HostFacts, evaluate};

    fn ready_preflight() -> HostPreflightReport {
        evaluate(HostFacts {
            platform: "linux".into(),
            os_id: "ubuntu".into(),
            os_version: "24.04".into(),
            architecture: "x86_64".into(),
            kernel_release: "6.1.0-amd64".into(),
            container_environment: None,
            systemd: true,
            cgroups: true,
            cpu_cores: 4,
            memory_bytes: 8 * 1024 * 1024 * 1024,
            disk_available_bytes: 40 * 1024 * 1024 * 1024,
            missing_commands: vec![],
            conflicts: vec![],
            occupied_ports: vec![],
            listener_probe_ok: true,
            dns_configured: true,
        })
    }

    #[test]
    fn install_plan_is_complete_reviewable_and_non_mutating() {
        let plan = plan_install(
            InstallPlanInput {
                node_name: "deplj-home".into(),
                advertise_address: "192.168.1.30".parse().unwrap(),
            },
            ready_preflight(),
        )
        .unwrap();
        assert!(plan.ready);
        assert!(!plan.mutating);
        assert_eq!(plan.target.sha256, K3S_AMD64_SHA256);
        assert_eq!(plan.verification.len(), 8);
        let json = serde_json::to_value(plan).unwrap();
        assert_eq!(json["actions"][2]["type"], "download_artifact");
        assert_eq!(json["actions"][6]["destination"], K3S_CONFIG);
        assert_eq!(json["actions"][7]["destination"], K3S_SERVICE);
        let serialized = json.to_string();
        assert!(!serialized.contains("\"command\""));
        assert!(!serialized.contains("\"args\""));
        assert!(!serialized.contains("\"environment\""));
    }

    #[test]
    fn install_plan_preserves_preflight_blockers() {
        let mut preflight = ready_preflight();
        preflight.facts.occupied_ports.push(6443);
        preflight = evaluate(preflight.facts);
        let plan = plan_install(
            InstallPlanInput {
                node_name: "deplj-home".into(),
                advertise_address: "10.0.0.8".parse().unwrap(),
            },
            preflight,
        )
        .unwrap();
        assert!(!plan.ready);
        assert!(
            plan.blockers
                .iter()
                .any(|blocker| blocker.check_id == "ports")
        );
    }

    #[test]
    fn install_plan_rejects_injectable_identity_and_unsafe_addresses() {
        for node_name in ["", "Deplj", "deplj_home", "-deplj", "deplj-"] {
            assert!(
                plan_install(
                    InstallPlanInput {
                        node_name: node_name.into(),
                        advertise_address: "192.168.1.30".parse().unwrap(),
                    },
                    ready_preflight(),
                )
                .is_err()
            );
        }
        for address in ["0.0.0.0", "127.0.0.1", "169.254.2.1", "224.0.0.1"] {
            assert!(
                plan_install(
                    InstallPlanInput {
                        node_name: "deplj-home".into(),
                        advertise_address: address.parse().unwrap(),
                    },
                    ready_preflight(),
                )
                .is_err()
            );
        }
    }
}
