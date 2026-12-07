use serde::{Deserialize, Serialize};

use anyhow::{Context, Result, bail};
#[cfg(any(unix, test))]
use serde_json::Value;
#[cfg(unix)]
use std::{
    process::{Output, Stdio},
    time::Duration,
};
#[cfg(unix)]
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

#[cfg(unix)]
use crate::{
    host_journal::{
        FailureCode, JournalStore, OPERATION_JOURNAL_DIRECTORY, OperationStatus, StageStatus,
    },
    host_preflight::K3S_VERSION,
};

#[cfg(any(unix, test))]
const ACCEPTANCE_NAMESPACE: &str = "deplj-system-acceptance";
#[cfg(any(unix, test))]
const ACCEPTANCE_ACCOUNT: &str = "deplj-probe";
#[cfg(any(unix, test))]
const ACCEPTANCE_IMAGE: &str = "registry.k8s.io/e2e-test-images/busybox:1.36.1-1@sha256:caec39cad3b12c26600baf6e67ba811ac15d28a9288d0ccdfffb4b318992c3bb";
#[cfg(unix)]
const MAX_PROBE_OUTPUT_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VerifyInstallInput {
    pub operation_id: String,
    pub plan_id: String,
    pub confirmation: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallAcceptanceResult {
    pub operation_id: String,
    pub plan_id: String,
    pub phase: &'static str,
    pub complete: bool,
    pub checks: Vec<&'static str>,
}

#[derive(Debug)]
pub(crate) struct ServiceNotReady;

impl ServiceNotReady {
    pub(crate) const CODE: &'static str = "service_not_ready";
}

impl std::fmt::Display for ServiceNotReady {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .write_str("K3s is not active yet. Check k3s.service on the host and retry acceptance.")
    }
}

impl std::error::Error for ServiceNotReady {}

pub async fn verify_install(input: VerifyInstallInput) -> Result<InstallAcceptanceResult> {
    validate_confirmation(&input)?;
    #[cfg(not(unix))]
    {
        bail!("managed cluster acceptance is supported only on Linux")
    }
    #[cfg(unix)]
    {
        verify_linux(input).await
    }
}

fn validate_confirmation(input: &VerifyInstallInput) -> Result<()> {
    let operation_id = uuid::Uuid::parse_str(&input.operation_id)
        .context("operation_id must be a canonical UUID")?;
    if operation_id.to_string() != input.operation_id {
        bail!("operation_id must use canonical UUID formatting");
    }
    if input.plan_id.len() != 64
        || !input
            .plan_id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        bail!("plan_id must be a lowercase SHA-256 digest");
    }
    let expected = format!("verify:{}:{}", input.operation_id, input.plan_id);
    if !constant_time_eq::constant_time_eq(input.confirmation.as_bytes(), expected.as_bytes()) {
        bail!("confirmation must exactly match verify:<operation-id>:<plan-id>");
    }
    Ok(())
}

#[cfg(unix)]
async fn verify_linux(input: VerifyInstallInput) -> Result<InstallAcceptanceResult> {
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
    if next != Some("api") {
        bail!("the install operation is not ready for API acceptance");
    }

    require_active_service().await?;
    start_expected(&store, &mut journal, "api")?;
    if let Err(error) = verify_api_and_node().await {
        store.fail_current(&mut journal, FailureCode::AcceptanceProbe)?;
        return Err(error);
    }
    store.complete_current(&mut journal)?;

    start_expected(&store, &mut journal, "workload")?;
    let result = verify_disposable_workload().await;
    let cleanup = cleanup_namespace().await;
    if let Err(error) = result.and(cleanup) {
        store.fail_current(&mut journal, FailureCode::AcceptanceProbe)?;
        return Err(error);
    }
    store.complete_current(&mut journal)?;

    Ok(InstallAcceptanceResult {
        operation_id: journal.operation_id,
        plan_id: journal.plan_id,
        phase: "acceptance_verified",
        complete: false,
        checks: vec![
            "service_active",
            "server_version",
            "node_ready",
            "pod_scheduled",
            "cluster_dns",
            "persistent_volume_replacement",
            "resource_metrics",
            "acceptance_cleanup",
        ],
    })
}

#[cfg(unix)]
fn start_expected(
    store: &JournalStore,
    journal: &mut crate::host_journal::OperationJournal,
    expected: &str,
) -> Result<()> {
    let actual = store.start_next(journal)?;
    if actual != expected {
        bail!("operation journal expected stage {expected}, found {actual}");
    }
    Ok(())
}

#[cfg(unix)]
async fn require_active_service() -> Result<()> {
    run_command(
        "/usr/bin/systemctl",
        &["is-active", "--quiet", "k3s.service"],
        None,
        Duration::from_secs(15),
    )
    .await
    .and_then(successful_stdout)
    .map_err(|_| ServiceNotReady)?;
    Ok(())
}

#[cfg(unix)]
async fn verify_api_and_node() -> Result<()> {
    let version = run_kubectl(&["version", "-o", "json"], None, 30).await?;
    let version: Value = serde_json::from_slice(&version).context("parse Kubernetes version")?;
    let observed = version
        .pointer("/serverVersion/gitVersion")
        .and_then(Value::as_str)
        .context("Kubernetes server version was absent")?;
    if observed != K3S_VERSION {
        bail!(
            "Kubernetes server version {observed} does not match the installed pin {K3S_VERSION}"
        );
    }
    run_kubectl(
        &[
            "wait",
            "--for=condition=Ready",
            "node",
            "--all",
            "--timeout=180s",
        ],
        None,
        195,
    )
    .await?;
    Ok(())
}

#[cfg(unix)]
async fn verify_disposable_workload() -> Result<()> {
    run_kubectl(
        &["apply", "-f", "-"],
        Some(writer_manifest().as_bytes()),
        90,
    )
    .await?;
    wait_for_pod("deplj-acceptance-writer").await?;
    run_kubectl(
        &[
            "delete",
            "pod",
            "-n",
            ACCEPTANCE_NAMESPACE,
            "deplj-acceptance-writer",
            "--wait=true",
            "--timeout=90s",
        ],
        None,
        105,
    )
    .await?;
    run_kubectl(
        &["apply", "-f", "-"],
        Some(reader_manifest().as_bytes()),
        90,
    )
    .await?;
    wait_for_pod("deplj-acceptance-reader").await?;
    wait_for_metrics().await
}

#[cfg(unix)]
async fn wait_for_pod(name: &str) -> Result<()> {
    run_kubectl(
        &[
            "wait",
            "--for=condition=Ready",
            "pod",
            "-n",
            ACCEPTANCE_NAMESPACE,
            name,
            "--timeout=180s",
        ],
        None,
        195,
    )
    .await?;
    Ok(())
}

#[cfg(unix)]
async fn wait_for_metrics() -> Result<()> {
    let deployment = run_kubectl(
        &[
            "-n",
            "kube-system",
            "rollout",
            "status",
            "deployment/metrics-server",
            "--timeout=180s",
        ],
        None,
        195,
    )
    .await;
    deployment.context("the bundled Metrics Server did not become ready")?;
    let image = run_kubectl(
        &[
            "-n",
            "kube-system",
            "get",
            "deployment",
            "metrics-server",
            "-o",
            "jsonpath={.spec.template.spec.containers[?(@.name==\"metrics-server\")].image}",
        ],
        None,
        15,
    )
    .await?;
    anyhow::ensure!(image == b"docker.io/rancher/mirrored-metrics-server:v0.9.0@sha256:d9862115e7c7881280d3d75ca26bda8ffc0fc213315979575bf23ce9826205c0",
        "Metrics Server is not running the reviewed image digest");
    let node_path = "/apis/metrics.k8s.io/v1beta1/nodes";
    let pod_path = format!(
        "/apis/metrics.k8s.io/v1beta1/namespaces/{ACCEPTANCE_NAMESPACE}/pods/deplj-acceptance-reader"
    );
    for _ in 0..36 {
        let nodes = run_kubectl(&["get", "--raw", node_path], None, 15).await;
        let pod = run_kubectl(&["get", "--raw", &pod_path], None, 15).await;
        if nodes.as_ref().is_ok_and(|body| json_has_items(body))
            && pod.as_ref().is_ok_and(|body| json_has_containers(body))
        {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    bail!("resource metrics did not become available for the node and acceptance pod")
}

#[cfg(unix)]
fn json_has_items(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .and_then(|value| {
            value
                .get("items")
                .and_then(Value::as_array)
                .map(|items| !items.is_empty())
        })
        .unwrap_or(false)
}

#[cfg(unix)]
fn json_has_containers(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .and_then(|value| {
            value
                .get("containers")
                .and_then(Value::as_array)
                .map(|items| !items.is_empty())
        })
        .unwrap_or(false)
}

#[cfg(unix)]
async fn cleanup_namespace() -> Result<()> {
    run_kubectl(
        &[
            "delete",
            "namespace",
            ACCEPTANCE_NAMESPACE,
            "--ignore-not-found=true",
            "--wait=true",
            "--timeout=120s",
        ],
        None,
        135,
    )
    .await?;
    Ok(())
}

#[cfg(unix)]
pub(crate) async fn run_kubectl(
    args: &[&str],
    stdin: Option<&[u8]>,
    seconds: u64,
) -> Result<Vec<u8>> {
    kubectl_output(args, stdin, seconds)
        .await
        .and_then(successful_stdout)
}

#[cfg(unix)]
pub(crate) async fn kubectl_authorization_decision(args: &[&str]) -> Result<bool> {
    let mut command = vec!["auth", "can-i"];
    command.extend_from_slice(args);
    let output = kubectl_output(&command, None, 30).await?;
    if let Some(allowed) = authorization_decision(output.status.code(), &output.stdout) {
        return Ok(allowed);
    }
    successful_stdout(output)?;
    bail!("Kubernetes permission probe returned an unrecognized result")
}

#[cfg(any(unix, test))]
fn authorization_decision(code: Option<i32>, stdout: &[u8]) -> Option<bool> {
    match (code, stdout.trim_ascii()) {
        (Some(0), b"yes") => Some(true),
        (Some(1), b"no") => Some(false),
        _ => None,
    }
}

#[cfg(unix)]
async fn kubectl_output(args: &[&str], stdin: Option<&[u8]>, seconds: u64) -> Result<Output> {
    let mut complete = vec!["kubectl"];
    complete.extend_from_slice(args);
    run_command(
        "/usr/local/bin/k3s",
        &complete,
        stdin,
        Duration::from_secs(seconds),
    )
    .await
}

#[cfg(unix)]
async fn run_command(
    program: &str,
    args: &[&str],
    stdin: Option<&[u8]>,
    duration: Duration,
) -> Result<Output> {
    let mut child = tokio::process::Command::new(program)
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("start fixed host probe {program}"))?;
    if let Some(bytes) = stdin {
        let mut writer = child.stdin.take().context("probe stdin was unavailable")?;
        writer
            .write_all(bytes)
            .await
            .context("write fixed probe manifest")?;
        writer
            .shutdown()
            .await
            .context("close fixed probe manifest")?;
    }
    let stdout = child
        .stdout
        .take()
        .context("probe stdout was unavailable")?;
    let stderr = child
        .stderr
        .take()
        .context("probe stderr was unavailable")?;
    let ((stdout, stdout_overflow), (stderr, stderr_overflow), status) =
        tokio::time::timeout(duration, async {
            tokio::try_join!(read_bounded(stdout), read_bounded(stderr), child.wait())
        })
        .await
        .context("fixed host probe timed out")??;
    if stdout_overflow || stderr_overflow {
        bail!("fixed host probe output exceeded 64 KiB");
    }
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

#[cfg(unix)]
fn successful_stdout(output: Output) -> Result<Vec<u8>> {
    if !output.status.success() {
        bail!(
            "fixed host probe failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

#[cfg(unix)]
async fn read_bounded(mut reader: impl AsyncRead + Unpin) -> std::io::Result<(Vec<u8>, bool)> {
    let mut output = Vec::new();
    let mut buffer = [0_u8; 8192];
    let mut overflow = false;
    loop {
        let read = reader.read(&mut buffer).await?;
        if read == 0 {
            return Ok((output, overflow));
        }
        let remaining = MAX_PROBE_OUTPUT_BYTES.saturating_sub(output.len());
        output.extend_from_slice(&buffer[..read.min(remaining)]);
        overflow |= read > remaining;
    }
}

#[cfg(any(unix, test))]
fn writer_manifest() -> String {
    let pod = acceptance_pod_manifest(
        "deplj-acceptance-writer",
        "printf '%s' deplj-acceptance > /data/evidence",
    );
    format!(
        "\
apiVersion: v1
kind: Namespace
metadata:
  name: {ACCEPTANCE_NAMESPACE}
---
apiVersion: v1
kind: ServiceAccount
metadata:
  name: {ACCEPTANCE_ACCOUNT}
  namespace: {ACCEPTANCE_NAMESPACE}
automountServiceAccountToken: false
---
apiVersion: v1
kind: PersistentVolumeClaim
metadata:
  name: evidence
  namespace: {ACCEPTANCE_NAMESPACE}
spec:
  accessModes: [ReadWriteOnce]
  storageClassName: local-path
  resources:
    requests:
      storage: 32Mi
---
{pod}"
    )
}

#[cfg(any(unix, test))]
fn reader_manifest() -> String {
    acceptance_pod_manifest(
        "deplj-acceptance-reader",
        r#"test "$(cat /data/evidence)" = deplj-acceptance"#,
    )
}

#[cfg(any(unix, test))]
fn acceptance_pod_manifest(name: &str, check_storage: &str) -> String {
    format!(
        r#"apiVersion: v1
kind: Pod
metadata:
  name: {name}
  namespace: {ACCEPTANCE_NAMESPACE}
spec:
  restartPolicy: Never
  serviceAccountName: {ACCEPTANCE_ACCOUNT}
  automountServiceAccountToken: false
  containers:
    - name: probe
      image: {ACCEPTANCE_IMAGE}
      imagePullPolicy: IfNotPresent
      command: [sh, -ec]
      args:
        - |
          attempts=0
          until nslookup kubernetes.default.svc.cluster.local >/dev/null 2>&1; do
            attempts=$((attempts + 1))
            if [ "$attempts" -ge 30 ]; then
              echo 'Kubernetes DNS did not respond' >&2
              exit 1
            fi
            sleep 2
          done
          {check_storage}
          touch /tmp/deplj-ready
          exec sleep 3600
      readinessProbe:
        exec:
          command: [sh, -ec, "test -f /tmp/deplj-ready"]
        periodSeconds: 2
      resources:
        requests: {{cpu: 5m, memory: 8Mi}}
        limits: {{cpu: 100m, memory: 32Mi}}
      volumeMounts:
        - {{name: evidence, mountPath: /data}}
  volumes:
    - name: evidence
      persistentVolumeClaim:
        claimName: evidence
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_denials_are_distinct_from_command_failures() {
        assert_eq!(authorization_decision(Some(0), b"yes\n"), Some(true));
        assert_eq!(authorization_decision(Some(1), b"no\n"), Some(false));
        for (code, output) in [
            (Some(1), b"".as_slice()),
            (Some(0), b"no"),
            (Some(1), b"yes"),
            (Some(2), b"no"),
            (None, b"no"),
        ] {
            assert_eq!(authorization_decision(code, output), None);
        }
    }

    #[test]
    fn confirmation_is_bound_to_operation_and_plan() {
        let operation_id = "018fb3dc-5bb8-7e1e-aeb1-8f4d3aca0001";
        let plan_id = "a".repeat(64);
        let input = VerifyInstallInput {
            operation_id: operation_id.into(),
            plan_id: plan_id.clone(),
            confirmation: format!("verify:{operation_id}:{plan_id}"),
        };
        assert!(validate_confirmation(&input).is_ok());
        let mut wrong = input;
        wrong.confirmation.push('x');
        assert!(validate_confirmation(&wrong).is_err());
    }

    #[test]
    fn disposable_manifests_are_fixed_pinned_and_bounded() {
        let writer = writer_manifest();
        let docs: Vec<Value> = writer
            .split("\n---\n")
            .map(|doc| serde_yaml::from_str(doc).unwrap())
            .collect();
        assert_eq!(docs[0]["kind"], "Namespace");
        assert_eq!(docs[1]["kind"], "ServiceAccount");
        assert_eq!(docs[1]["metadata"]["name"], ACCEPTANCE_ACCOUNT);
        assert_eq!(docs[1]["automountServiceAccountToken"], false);
        for manifest in [writer, reader_manifest()] {
            assert!(manifest.contains(ACCEPTANCE_NAMESPACE));
            assert!(manifest.contains("@sha256:"));
            assert!(!manifest.contains(":latest"));
            assert!(manifest.len() < 4096);
            for document in manifest.split("\n---\n") {
                let resource: Value = serde_yaml::from_str(document).unwrap();
                if resource["kind"] == "Pod" {
                    assert_eq!(resource["spec"]["serviceAccountName"], ACCEPTANCE_ACCOUNT);
                    assert_eq!(resource["spec"]["automountServiceAccountToken"], false);
                    let probe = &resource["spec"]["containers"][0];
                    assert_eq!(
                        probe["readinessProbe"]["exec"]["command"],
                        serde_json::json!(["sh", "-ec", "test -f /tmp/deplj-ready"])
                    );
                    assert!(probe["args"][0].as_str().unwrap().contains("-ge 30"));
                }
            }
        }
        assert!(writer_manifest().contains("nslookup kubernetes.default.svc"));
        assert!(reader_manifest().contains("cat /data/evidence"));
    }
}
