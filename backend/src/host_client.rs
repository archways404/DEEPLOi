#[cfg(unix)]
use anyhow::Context;
use anyhow::{Result, bail};
#[cfg(any(unix, test))]
use serde::Deserialize;
use serde_json::Value;
use std::time::Duration;

use crate::host_protocol::HostOperation;

#[cfg(unix)]
use crate::host_protocol::{HOST_PROTOCOL, HOST_SOCKET, HostRequest};

#[cfg(unix)]
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
pub const HOST_MUTATION_TIMEOUT: Duration = Duration::from_secs(900);

#[cfg(any(unix, test))]
#[derive(Deserialize)]
struct ClientResponse {
    protocol: String,
    request_id: Option<String>,
    ok: bool,
    result: Option<Value>,
    error: Option<ClientError>,
}

#[cfg(any(unix, test))]
#[derive(Deserialize)]
struct ClientError {
    code: String,
    message: String,
}

pub async fn request(operation: HostOperation) -> Result<Value> {
    #[cfg(not(unix))]
    {
        let _ = operation;
        bail!("the DEEPLOi Full host helper is available only on Linux")
    }
    #[cfg(unix)]
    {
        request_unix(operation).await
    }
}

#[cfg(unix)]
async fn request_unix(operation: HostOperation) -> Result<Value> {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::UnixStream,
    };

    let request_id = uuid::Uuid::now_v7().to_string();
    let timeout = if operation.changes_host() {
        HOST_MUTATION_TIMEOUT
    } else {
        Duration::from_secs(15)
    };
    let request = HostRequest {
        protocol: HOST_PROTOCOL.into(),
        request_id: request_id.clone(),
        operation,
    };
    let mut encoded = serde_json::to_vec(&request).context("serialize host-helper request")?;
    encoded.push(b'\n');
    let response = tokio::time::timeout(timeout, async {
        let mut stream = UnixStream::connect(HOST_SOCKET)
            .await
            .context("connect to the DEEPLOi Full host helper")?;
        stream
            .write_all(&encoded)
            .await
            .context("write host-helper request")?;
        let mut bytes = Vec::with_capacity(4096);
        loop {
            let byte = stream
                .read_u8()
                .await
                .context("read host-helper response")?;
            if byte == b'\n' {
                break;
            }
            if bytes.len() == MAX_RESPONSE_BYTES {
                bail!("host-helper response exceeded 64 KiB");
            }
            bytes.push(byte);
        }
        Ok::<_, anyhow::Error>(bytes)
    })
    .await
    .context("host-helper request timed out")??;
    let response: ClientResponse =
        serde_json::from_slice(&response).context("parse host-helper response")?;
    if response.protocol != HOST_PROTOCOL || response.request_id.as_deref() != Some(&request_id) {
        bail!("host-helper response identity did not match the request");
    }
    if !response.ok {
        let error = response
            .error
            .context("host-helper returned no error detail")?;
        if error.code == crate::host_acceptance::ServiceNotReady::CODE {
            return Err(crate::host_acceptance::ServiceNotReady.into());
        }
        if error.code == crate::host_protocol::HostOperationInProgress::CODE {
            return Err(crate::host_protocol::HostOperationInProgress.into());
        }
        bail!("host-helper {}: {}", error.code, error.message);
    }
    response.result.context("host-helper returned no result")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_response_schema_does_not_accept_an_unmatched_shape() {
        let missing = br#"{"protocol":"deplj.host.v1","ok":true}"#;
        let response: ClientResponse = serde_json::from_slice(missing).unwrap();
        assert_eq!(response.protocol, "deplj.host.v1");
        assert!(response.ok);
        assert!(response.result.is_none());
        assert!(response.request_id.is_none());
        assert!(response.error.is_none());

        let failed = br#"{"protocol":"deplj.host.v1","request_id":"id","ok":false,"error":{"code":"denied","message":"no"}}"#;
        let failed: ClientResponse = serde_json::from_slice(failed).unwrap();
        let error = failed.error.unwrap();
        assert_eq!(error.code, "denied");
        assert_eq!(error.message, "no");
    }
}
