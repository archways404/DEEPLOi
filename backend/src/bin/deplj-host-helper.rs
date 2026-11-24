#[cfg(unix)]
use deplj::host_protocol::{HOST_CONFIG, HOST_SOCKET, HostRequest};
use deplj::{
    host_acceptance::VerifyInstallInput,
    host_executor::ExecuteInstallInput,
    host_install::InstallPlanInput,
    host_preflight::{HostPreflightReport, K3S_VERSION},
    host_protocol::{HOST_PROTOCOL, HostOperation},
};
#[cfg(unix)]
use uuid::Uuid;

#[tokio::main]
async fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [command] if command == "preflight" => print_report(false),
        [command, format] if command == "preflight" && format == "--json" => print_report(true),
        [command] if command == "version" => println!(
            "deplj-host-helper {} (k3s {K3S_VERSION}, protocol {HOST_PROTOCOL})",
            env!("CARGO_PKG_VERSION")
        ),
        [command] if command == "serve" => serve().await,
        [command, operation] if command == "request" && operation == "status" => {
            request(HostOperation::Status).await
        }
        [command, operation] if command == "request" && operation == "preflight" => {
            request(HostOperation::Preflight).await
        }
        [command, operation, node_name, advertise_address]
            if command == "request" && operation == "plan-install" =>
        {
            let Ok(advertise_address) = advertise_address.parse() else {
                usage()
            };
            request(HostOperation::PlanInstall(InstallPlanInput {
                node_name: node_name.clone(),
                advertise_address,
            }))
            .await
        }
        [
            command,
            operation,
            node_name,
            advertise_address,
            plan_id,
            confirmation,
        ] if command == "request" && operation == "execute-install" => {
            let Ok(advertise_address) = advertise_address.parse() else {
                usage()
            };
            request(HostOperation::ExecuteInstall(ExecuteInstallInput {
                node_name: node_name.clone(),
                advertise_address,
                plan_id: plan_id.clone(),
                confirmation: confirmation.clone(),
            }))
            .await
        }
        [command, operation, operation_id, plan_id, confirmation]
            if command == "request" && operation == "verify-install" =>
        {
            request(HostOperation::VerifyInstall(VerifyInstallInput {
                operation_id: operation_id.clone(),
                plan_id: plan_id.clone(),
                confirmation: confirmation.clone(),
            }))
            .await
        }
        _ => usage(),
    }
}

fn usage() -> ! {
    eprintln!(
        "usage: deplj-host-helper preflight [--json]\n       deplj-host-helper version\n       deplj-host-helper serve\n       deplj-host-helper request <status|preflight>\n       deplj-host-helper request plan-install <node-name> <advertise-ipv4>\n       deplj-host-helper request execute-install <node-name> <advertise-ipv4> <plan-id> install:<plan-id>\n       deplj-host-helper request verify-install <operation-id> <plan-id> verify:<operation-id>:<plan-id>"
    );
    std::process::exit(64);
}

fn print_report(json: bool) {
    let report = HostPreflightReport::collect();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("preflight report serializes")
        );
    } else {
        println!("DEPLj Full host preflight\n");
        for check in &report.checks {
            println!(
                "[{:<7}] {:<34} {}",
                format!("{:?}", check.status).to_uppercase(),
                check.label,
                check.detail
            );
            if let Some(remediation) = check.remediation {
                println!("          fix: {remediation}");
            }
        }
        println!(
            "\nPinned k3s: {}\nReady: {}\nNo host changes were made.",
            report.target.version, report.ready
        );
    }
    if !report.ready {
        std::process::exit(2);
    }
}

#[cfg(unix)]
async fn serve() {
    if let Err(error) = unix::serve().await {
        eprintln!("host helper refused to start: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(unix))]
async fn serve() {
    eprintln!("the host helper service is supported only on Linux");
    std::process::exit(69);
}

#[cfg(unix)]
async fn request(operation: HostOperation) {
    if let Err(error) = unix::request(operation).await {
        eprintln!("host helper request failed: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(unix))]
async fn request(_operation: HostOperation) {
    eprintln!("host helper requests are supported only on Linux");
    std::process::exit(69);
}

#[cfg(unix)]
mod unix {
    use std::{
        fs,
        os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
        path::Path,
        time::Duration,
    };

    use anyhow::{Context, Result, bail};
    use deplj::host_protocol::{HostResponse, MAX_REQUEST_BYTES, handle_request_async};
    use serde::Deserialize;
    use tokio::{
        io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
        net::{UnixListener, UnixStream},
        time::timeout,
    };

    use super::*;

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct HelperConfig {
        allowed_uid: u32,
    }

    pub async fn serve() -> Result<()> {
        let config = load_config()?;
        prepare_socket_path()?;
        let listener = UnixListener::bind(HOST_SOCKET).context("bind the fixed helper socket")?;
        fs::set_permissions(HOST_SOCKET, fs::Permissions::from_mode(0o660))
            .context("set helper socket permissions")?;
        eprintln!(
            "DEPLj host helper listening on {HOST_SOCKET}; allowed peer UID {}",
            config.allowed_uid
        );
        loop {
            let (stream, _) = listener.accept().await.context("accept helper request")?;
            tokio::spawn(handle_connection(stream, config.allowed_uid));
        }
    }

    pub async fn request(operation: HostOperation) -> Result<()> {
        let mut stream = UnixStream::connect(HOST_SOCKET)
            .await
            .context("connect to the fixed helper socket")?;
        let request = HostRequest {
            protocol: HOST_PROTOCOL.into(),
            request_id: Uuid::now_v7().to_string(),
            operation,
        };
        let mut encoded = serde_json::to_vec(&request)?;
        encoded.push(b'\n');
        stream.write_all(&encoded).await?;
        let response = match read_frame(&mut stream).await? {
            Frame::Complete(response) => response,
            Frame::TooLarge => bail!("helper response exceeded the protocol limit"),
        };
        println!("{}", String::from_utf8_lossy(&response).trim_end());
        Ok(())
    }

    async fn handle_connection(mut stream: UnixStream, allowed_uid: u32) {
        let peer_uid = stream.peer_cred().ok().map(|credential| credential.uid());
        if peer_uid != Some(0) && peer_uid != Some(allowed_uid) {
            let _ = write_response(&mut stream, HostResponse::denied()).await;
            return;
        }
        let read = timeout(Duration::from_secs(5), read_frame(&mut stream)).await;
        let (response, operation) = match read {
            Ok(Ok(Frame::Complete(request))) => {
                let operation = serde_json::from_slice::<HostRequest>(&request)
                    .ok()
                    .map(|request| request.operation.label())
                    .unwrap_or("invalid");
                (handle_request_async(&request).await, operation)
            }
            Ok(Ok(Frame::TooLarge)) => (HostResponse::too_large(), "oversized"),
            Ok(Err(_)) => return,
            Err(_) => return,
        };
        eprintln!(
            "host helper request peer_uid={} operation={} ok={}",
            peer_uid.unwrap_or_default(),
            operation,
            response.ok
        );
        let _ = write_response(&mut stream, response).await;
    }

    enum Frame {
        Complete(Vec<u8>),
        TooLarge,
    }

    async fn read_frame(reader: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Frame> {
        let mut frame = Vec::with_capacity(1024);
        let mut byte = [0_u8; 1];
        loop {
            let count = reader.read(&mut byte).await?;
            if count == 0 || byte[0] == b'\n' {
                return Ok(Frame::Complete(frame));
            }
            if frame.len() == MAX_REQUEST_BYTES {
                return Ok(Frame::TooLarge);
            }
            frame.push(byte[0]);
        }
    }

    async fn write_response(stream: &mut UnixStream, response: HostResponse) -> Result<()> {
        let mut encoded = serde_json::to_vec(&response)?;
        encoded.push(b'\n');
        stream.write_all(&encoded).await?;
        Ok(())
    }

    fn load_config() -> Result<HelperConfig> {
        let metadata =
            fs::symlink_metadata(HOST_CONFIG).context("read the helper config metadata")?;
        if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
            bail!("{HOST_CONFIG} must be a regular file, not a link");
        }
        if metadata.uid() != 0 || metadata.mode() & 0o022 != 0 {
            bail!("{HOST_CONFIG} must be root-owned and not writable by group or other");
        }
        let config: HelperConfig = serde_json::from_slice(
            &fs::read(HOST_CONFIG).context("read the root-owned helper config")?,
        )
        .context("parse the helper config")?;
        if config.allowed_uid == 0 {
            bail!("allowed_uid must identify the unprivileged DEPLj worker, not root");
        }
        Ok(config)
    }

    fn prepare_socket_path() -> Result<()> {
        let parent = Path::new(HOST_SOCKET)
            .parent()
            .context("helper socket has no parent")?;
        let parent_metadata =
            fs::symlink_metadata(parent).context("inspect helper runtime directory")?;
        if !parent_metadata.is_dir()
            || parent_metadata.uid() != 0
            || parent_metadata.mode() & 0o002 != 0
        {
            bail!("helper runtime directory must be root-owned and not world-writable");
        }
        if let Ok(metadata) = fs::symlink_metadata(HOST_SOCKET) {
            if !metadata.file_type().is_socket() || metadata.uid() != 0 {
                bail!("refusing to replace a non-helper object at {HOST_SOCKET}");
            }
            fs::remove_file(HOST_SOCKET).context("remove the stale root-owned helper socket")?;
        }
        Ok(())
    }
}
