use std::{collections::BTreeSet, env, fs, path::Path, process::Command};

use serde::Serialize;

pub const K3S_VERSION: &str = "v1.37.2+k3s1";
pub const K3S_AMD64_SHA256: &str =
    "265b3ee6a3198ef14033c63ef46cbb32370d83795199fb6d1b01f21575eddbda";
pub const K3S_AMD64_URL: &str = "https://github.com/k3s-io/k3s/releases/download/v1.37.2+k3s1/k3s";

#[derive(Debug, Clone, Serialize)]
pub struct HostFacts {
    pub platform: String,
    pub os_id: String,
    pub os_version: String,
    pub architecture: String,
    pub kernel_release: String,
    pub container_environment: Option<String>,
    pub systemd: bool,
    pub cgroups: bool,
    pub cpu_cores: usize,
    pub memory_bytes: u64,
    pub disk_available_bytes: u64,
    pub missing_commands: Vec<String>,
    pub conflicts: Vec<String>,
    pub occupied_ports: Vec<u16>,
    pub listener_probe_ok: bool,
    pub dns_configured: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Warning,
    Fail,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreflightCheck {
    pub id: &'static str,
    pub label: &'static str,
    pub status: CheckStatus,
    pub required: bool,
    pub detail: String,
    pub remediation: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HostPreflightReport {
    pub schema_version: u8,
    pub ready: bool,
    pub mode: &'static str,
    pub mutating: bool,
    pub target: PinnedK3sArtifact,
    pub facts: HostFacts,
    pub checks: Vec<PreflightCheck>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PinnedK3sArtifact {
    pub version: &'static str,
    pub architecture: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
}

impl HostPreflightReport {
    pub fn collect() -> Self {
        evaluate(collect_facts())
    }
}

pub fn evaluate(facts: HostFacts) -> HostPreflightReport {
    let supported_os = matches!(
        (facts.os_id.as_str(), facts.os_version.as_str()),
        ("ubuntu", "24.04") | ("debian", "12" | "13")
    );
    let mut checks = vec![
        check(
            "platform",
            "Linux host",
            facts.platform == "linux",
            format!("Detected {}", facts.platform),
            "Run DEEPLOi Full on a dedicated Linux host.",
        ),
        check(
            "operating_system",
            "Supported operating system",
            supported_os,
            format!("{} {}", facts.os_id, facts.os_version),
            "Use Ubuntu 24.04 LTS or Debian 12/13 for the first supported DEEPLOi Full release.",
        ),
        check(
            "architecture",
            "Supported architecture",
            facts.architecture == "x86_64",
            facts.architecture.clone(),
            "Use an x86_64 host. Arm64 remains outside the first pinned installer artifact.",
        ),
        check(
            "systemd",
            "systemd service manager",
            facts.systemd,
            if facts.systemd {
                "systemd is active"
            } else {
                "systemd is unavailable"
            }
            .into(),
            "Boot the host with systemd as PID 1 before installation.",
        ),
        check(
            "kernel",
            "Supported Linux kernel",
            kernel_supported(&facts.kernel_release),
            if facts.kernel_release.is_empty() {
                "Kernel release could not be read".into()
            } else {
                facts.kernel_release.clone()
            },
            "Boot a supported distribution kernel, version 6.1 or later.",
        ),
        check(
            "host_environment",
            "Host or full virtual machine",
            facts.container_environment.is_none(),
            match facts.container_environment.as_deref() {
                Some("unknown") => "Could not verify the host environment".into(),
                Some(environment) => format!("Detected {environment} container environment"),
                None => "No container environment detected".into(),
            },
            "Run DEEPLOi Full on a physical host or a full virtual machine. Use Connect inside containers.",
        ),
        check(
            "cgroups",
            "Linux cgroups",
            facts.cgroups,
            if facts.cgroups {
                "cgroup controllers are available"
            } else {
                "cgroups are unavailable"
            }
            .into(),
            "Enable memory and CPU cgroups in the host kernel and boot configuration.",
        ),
        check(
            "cpu",
            "CPU capacity",
            facts.cpu_cores >= 2,
            format!("{} logical cores", facts.cpu_cores),
            "Provide at least 2 CPU cores for the k3s server.",
        ),
        check(
            "memory",
            "Memory capacity",
            facts.memory_bytes >= 4 * 1024 * 1024 * 1024,
            format!("{} MiB", facts.memory_bytes / 1024 / 1024),
            "Provide at least 4 GiB RAM for the control plane and initial workloads.",
        ),
        check(
            "storage",
            "Durable storage capacity",
            facts.disk_available_bytes >= 20 * 1024 * 1024 * 1024,
            format!(
                "{} GiB available",
                facts.disk_available_bytes / 1024 / 1024 / 1024
            ),
            "Provide at least 20 GiB free under /var/lib, preferably on SSD storage.",
        ),
        check(
            "commands",
            "Installer dependencies",
            facts.missing_commands.is_empty(),
            if facts.missing_commands.is_empty() {
                "curl, sha256sum, install, ss, and systemctl are available".into()
            } else {
                format!("Missing: {}", facts.missing_commands.join(", "))
            },
            "Install each missing command from the operating-system package manager.",
        ),
        check(
            "conflicts",
            "No existing Kubernetes ownership",
            facts.conflicts.is_empty(),
            if facts.conflicts.is_empty() {
                "No k3s, RKE2, kubelet, or managed data directory detected".into()
            } else {
                format!("Found: {}", facts.conflicts.join(", "))
            },
            "Use DEEPLOi Connect for an existing cluster or remove it through its own reviewed lifecycle before DEEPLOi Full installation.",
        ),
        check(
            "ports",
            "Required local ports are free",
            facts.listener_probe_ok && facts.occupied_ports.is_empty(),
            if !facts.listener_probe_ok {
                "The TCP and UDP listeners could not be inspected".into()
            } else if facts.occupied_ports.is_empty() {
                "6443, 6444, 10250, 2379, and 2380 are free".into()
            } else {
                format!(
                    "Occupied: {}",
                    facts
                        .occupied_ports
                        .iter()
                        .map(u16::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            },
            "Restore listener inspection, then free any occupied ports before installing. Use DEEPLOi Connect to attach an existing cluster.",
        ),
        check(
            "dns",
            "DNS resolver configuration",
            facts.dns_configured,
            if facts.dns_configured {
                "At least one resolver is configured"
            } else {
                "No resolver was found"
            }
            .into(),
            "Configure a working host resolver before installation.",
        ),
    ];
    if facts.memory_bytes < 8 * 1024 * 1024 * 1024 && facts.memory_bytes >= 4 * 1024 * 1024 * 1024 {
        checks.push(PreflightCheck {
            id: "recommended_memory",
            label: "Recommended workload headroom",
            status: CheckStatus::Warning,
            required: false,
            detail: "4 GiB passes the small-host baseline; 8 GiB provides safer workload headroom".into(),
            remediation: Some("Increase RAM before adding databases, build workloads, or several application replicas."),
        });
    }
    let ready = checks
        .iter()
        .all(|item| !item.required || item.status == CheckStatus::Pass);
    HostPreflightReport {
        schema_version: 1,
        ready,
        mode: "preflight",
        mutating: false,
        target: PinnedK3sArtifact {
            version: K3S_VERSION,
            architecture: "linux-amd64",
            url: K3S_AMD64_URL,
            sha256: K3S_AMD64_SHA256,
        },
        facts,
        checks,
    }
}

fn check(
    id: &'static str,
    label: &'static str,
    passed: bool,
    detail: String,
    remediation: &'static str,
) -> PreflightCheck {
    PreflightCheck {
        id,
        label,
        status: if passed {
            CheckStatus::Pass
        } else {
            CheckStatus::Fail
        },
        required: true,
        detail,
        remediation: (!passed).then_some(remediation),
    }
}

fn collect_facts() -> HostFacts {
    let os_release = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let os_value = |key: &str| {
        os_release
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{key}=")))
            .unwrap_or_default()
            .trim_matches('"')
            .to_owned()
    };
    let required_commands = ["curl", "sha256sum", "install", "ss", "systemctl"];
    let missing_commands = required_commands
        .into_iter()
        .filter(|command| !command_exists(command))
        .map(str::to_owned)
        .collect();
    let mut conflicts = BTreeSet::new();
    for command in ["k3s", "rke2", "kubelet", "microk8s"] {
        if command_exists(command) {
            conflicts.insert(format!("command:{command}"));
        }
    }
    for path in [
        "/etc/kubernetes",
        "/var/lib/kubelet",
        "/etc/rancher/k3s",
        "/var/lib/rancher/k3s",
        "/etc/rancher/rke2",
        "/var/lib/rancher/rke2",
        "/var/snap/microk8s/current",
    ] {
        match fs::symlink_metadata(path) {
            Ok(_) => {
                conflicts.insert(format!("path:{path}"));
            }
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                conflicts.insert(format!("unreadable:{path}"));
            }
            Err(_) => {}
        }
    }
    let listeners = command_output("ss", &["-H", "-ltnu"]);
    let occupied_ports = [6443_u16, 6444, 10250, 2379, 2380]
        .into_iter()
        .filter(|port| {
            listeners
                .as_deref()
                .is_some_and(|output| listener_uses_port(output, *port))
        })
        .collect();
    HostFacts {
        platform: env::consts::OS.to_owned(),
        os_id: os_value("ID"),
        os_version: os_value("VERSION_ID"),
        architecture: env::consts::ARCH.to_owned(),
        kernel_release: fs::read_to_string("/proc/sys/kernel/osrelease")
            .map(|release| release.trim().to_owned())
            .unwrap_or_default(),
        container_environment: detect_container_environment(),
        systemd: Path::new("/run/systemd/system").is_dir()
            && fs::read_to_string("/proc/1/comm").is_ok_and(|name| name.trim() == "systemd")
            && command_exists("systemctl"),
        cgroups: cgroup_controllers_available(),
        cpu_cores: std::thread::available_parallelism().map_or(0, usize::from),
        memory_bytes: memory_bytes(),
        disk_available_bytes: disk_available_bytes(),
        missing_commands,
        conflicts: conflicts.into_iter().collect(),
        occupied_ports,
        listener_probe_ok: listeners.is_some(),
        dns_configured: fs::read_to_string("/etc/resolv.conf")
            .unwrap_or_default()
            .lines()
            .any(|line| {
                let mut fields = line.split_whitespace();
                fields.next() == Some("nameserver")
                    && fields
                        .next()
                        .is_some_and(|address| address.parse::<std::net::IpAddr>().is_ok())
            }),
    }
}

fn command_exists(command: &str) -> bool {
    env::var_os("PATH").is_some_and(|path| {
        env::split_paths(&path).any(|directory| directory.join(command).is_file())
    })
}

fn command_output(program: &str, args: &[&str]) -> Option<String> {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
}

fn detect_container_environment() -> Option<String> {
    let observation = Command::new("systemd-detect-virt")
        .arg("--container")
        .output();
    let Ok(observation) = observation else {
        return Some("unknown".into());
    };
    let environment = std::str::from_utf8(&observation.stdout)
        .unwrap_or_default()
        .trim();
    match (observation.status.code(), environment) {
        (Some(1), "none") => None,
        (Some(0), environment) if !environment.is_empty() => Some(environment.to_owned()),
        _ => Some("unknown".into()),
    }
}

fn kernel_supported(release: &str) -> bool {
    let mut parts = release.split('.');
    let major = parts.next().and_then(|part| part.parse::<u16>().ok());
    let minor = parts.next().and_then(|part| part.parse::<u16>().ok());
    major.zip(minor).is_some_and(|version| version >= (6, 1))
}

fn cgroup_controllers_available() -> bool {
    match fs::read_to_string("/sys/fs/cgroup/cgroup.controllers") {
        Ok(controllers) => ["cpu", "memory"]
            .iter()
            .all(|required| controllers.split_whitespace().any(|item| item == *required)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Path::new("/sys/fs/cgroup/memory").is_dir()
                && (Path::new("/sys/fs/cgroup/cpu").is_dir()
                    || Path::new("/sys/fs/cgroup/cpu,cpuacct").is_dir())
        }
        Err(_) => false,
    }
}

fn memory_bytes() -> u64 {
    fs::read_to_string("/proc/meminfo")
        .unwrap_or_default()
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|value| value.split_whitespace().next())
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or_default()
        * 1024
}

fn disk_available_bytes() -> u64 {
    let output = command_output("stat", &["-f", "--format=%a:%S", "/var/lib"]).unwrap_or_default();
    let (blocks, size) = output.trim().split_once(':').unwrap_or_default();
    blocks.parse::<u64>().unwrap_or_default() * size.parse::<u64>().unwrap_or_default()
}

fn listener_uses_port(listeners: &str, port: u16) -> bool {
    listeners.lines().any(|line| {
        line.split_whitespace()
            .nth(4)
            .and_then(|field| field.rsplit_once(':'))
            .and_then(|(_, value)| value.parse::<u16>().ok())
            == Some(port)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready_facts() -> HostFacts {
        HostFacts {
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
        }
    }

    #[test]
    fn supported_clean_host_is_ready_without_mutation() {
        let report = evaluate(ready_facts());
        assert!(report.ready);
        assert!(!report.mutating);
        assert_eq!(report.target.version, K3S_VERSION);
        assert_eq!(report.target.sha256, K3S_AMD64_SHA256);
        assert!(
            report
                .checks
                .iter()
                .all(|check| check.status == CheckStatus::Pass)
        );
    }

    #[test]
    fn conflicts_and_resource_shortages_fail_closed() {
        let mut facts = ready_facts();
        facts.memory_bytes = 2 * 1024 * 1024 * 1024;
        facts.conflicts = vec!["command:k3s".into()];
        facts.occupied_ports = vec![6443];
        let report = evaluate(facts);
        assert!(!report.ready);
        for id in ["memory", "conflicts", "ports"] {
            assert_eq!(
                report
                    .checks
                    .iter()
                    .find(|check| check.id == id)
                    .unwrap()
                    .status,
                CheckStatus::Fail
            );
        }
    }

    #[test]
    fn near_minimum_memory_is_a_non_blocking_warning() {
        let mut facts = ready_facts();
        facts.memory_bytes = 4 * 1024 * 1024 * 1024;
        let report = evaluate(facts);
        assert!(report.ready);
        assert_eq!(
            report
                .checks
                .iter()
                .find(|check| check.id == "recommended_memory")
                .unwrap()
                .status,
            CheckStatus::Warning
        );
    }

    #[test]
    fn unknown_listeners_unsupported_kernel_and_ubuntu_variant_block_preflight() {
        let mut facts = ready_facts();
        facts.listener_probe_ok = false;
        facts.kernel_release = "5.15.0".into();
        facts.os_version = "24.10".into();
        facts.container_environment = Some("lxc".into());
        let report = evaluate(facts);
        assert!(!report.ready);
        for id in ["ports", "kernel", "operating_system", "host_environment"] {
            assert!(
                report
                    .checks
                    .iter()
                    .any(|check| check.id == id && check.status == CheckStatus::Fail)
            );
        }
        assert!(!kernel_supported(""));
        assert!(kernel_supported("6.1.0-32-amd64"));
    }

    #[test]
    fn listener_matching_does_not_confuse_port_suffixes() {
        let listeners =
            "tcp LISTEN 0 128 0.0.0.0:16443 0.0.0.0:*\ntcp LISTEN 0 128 [::]:6443 [::]:*";
        assert!(listener_uses_port(listeners, 6443));
        assert!(!listener_uses_port(listeners, 6444));
        assert!(!listener_uses_port(
            "tcp ESTAB 0 8 127.0.0.1:12345 192.0.2.1:6443",
            6443
        ));
    }
}
