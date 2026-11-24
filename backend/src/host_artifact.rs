use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use futures_util::{Stream, StreamExt};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::host_preflight::{K3S_AMD64_SHA256, K3S_AMD64_URL, K3S_VERSION};

pub const ARTIFACT_DIRECTORY: &str = "/var/lib/deplj-host/artifacts";
pub const MAX_ARTIFACT_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct ArtifactEvidence {
    pub path: String,
    pub version: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub reused: bool,
}

pub struct ArtifactStore {
    root: PathBuf,
}

impl ArtifactStore {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        std::fs::create_dir_all(&root).context("create artifact directory")?;
        let metadata = std::fs::symlink_metadata(&root).context("inspect artifact directory")?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            bail!("artifact root must be a real directory");
        }
        Ok(Self { root })
    }

    pub async fn download_pinned_k3s(&self) -> Result<ArtifactEvidence> {
        let destination = self.pinned_path();
        if destination.exists() {
            return self.validate_existing(&destination).await;
        }
        let client = reqwest::Client::builder()
            .user_agent(format!("DEPLj-host-helper/{}", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(300))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                let host = attempt.url().host_str().unwrap_or_default();
                if attempt.previous().len() >= 5 || !allowed_download_host(host) {
                    attempt.stop()
                } else {
                    attempt.follow()
                }
            }))
            .build()
            .context("build the pinned artifact client")?;
        let response = client
            .get(K3S_AMD64_URL)
            .send()
            .await
            .context("download the pinned k3s artifact")?
            .error_for_status()
            .context("pinned k3s download returned an error")?;
        let host = response.url().host_str().unwrap_or_default();
        if !allowed_download_host(host) {
            bail!("pinned k3s download left the allowlisted GitHub hosts");
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_ARTIFACT_BYTES)
        {
            bail!("pinned k3s artifact exceeds the byte limit");
        }
        self.stage_stream(response.bytes_stream(), &destination, K3S_AMD64_SHA256)
            .await
    }

    pub async fn validate_pinned_k3s(&self) -> Result<ArtifactEvidence> {
        self.validate_existing(&self.pinned_path()).await
    }

    async fn stage_stream<S, B, E>(
        &self,
        chunks: S,
        destination: &Path,
        expected_sha256: &str,
    ) -> Result<ArtifactEvidence>
    where
        S: Stream<Item = std::result::Result<B, E>> + Unpin,
        B: AsRef<[u8]>,
        E: std::fmt::Display,
    {
        self.stage_stream_limited(chunks, destination, expected_sha256, MAX_ARTIFACT_BYTES)
            .await
    }

    async fn stage_stream_limited<S, B, E>(
        &self,
        mut chunks: S,
        destination: &Path,
        expected_sha256: &str,
        maximum_bytes: u64,
    ) -> Result<ArtifactEvidence>
    where
        S: Stream<Item = std::result::Result<B, E>> + Unpin,
        B: AsRef<[u8]>,
        E: std::fmt::Display,
    {
        validate_digest(expected_sha256)?;
        if destination.parent() != Some(self.root.as_path()) {
            bail!("artifact destination escaped the fixed store");
        }
        if destination.exists() {
            return self
                .validate_existing_with_digest(destination, expected_sha256)
                .await;
        }
        let temporary = self.root.join(format!(
            ".download-{}.tmp",
            uuid::Uuid::now_v7().as_simple()
        ));
        let file =
            create_private_file(&temporary).context("create private artifact staging file")?;
        let mut file = tokio::fs::File::from_std(file);
        let mut digest = Sha256::new();
        let mut size_bytes = 0_u64;
        while let Some(chunk) = chunks.next().await {
            let chunk = match chunk {
                Ok(chunk) => chunk,
                Err(error) => {
                    cleanup(&temporary).await;
                    return Err(anyhow!("artifact stream failed: {error}"));
                }
            };
            let bytes = chunk.as_ref();
            size_bytes = match size_bytes.checked_add(bytes.len() as u64) {
                Some(size) if size <= maximum_bytes => size,
                _ => {
                    cleanup(&temporary).await;
                    bail!("artifact stream exceeds the byte limit");
                }
            };
            if let Err(error) = file.write_all(bytes).await {
                cleanup(&temporary).await;
                return Err(error).context("write staged artifact");
            }
            digest.update(bytes);
        }
        if size_bytes == 0 {
            cleanup(&temporary).await;
            bail!("artifact stream was empty");
        }
        let observed = hex::encode(digest.finalize());
        if !constant_time_eq::constant_time_eq(observed.as_bytes(), expected_sha256.as_bytes()) {
            cleanup(&temporary).await;
            bail!("artifact SHA-256 does not match the compiled pin");
        }
        if let Err(error) = file.sync_all().await {
            cleanup(&temporary).await;
            return Err(error).context("sync staged artifact");
        }
        drop(file);
        if let Err(error) = set_artifact_permissions(&temporary).await {
            cleanup(&temporary).await;
            return Err(error);
        }
        match tokio::fs::hard_link(&temporary, destination).await {
            Ok(()) => {
                cleanup(&temporary).await;
                sync_directory(&self.root).await?;
                Ok(evidence(destination, expected_sha256, size_bytes, false))
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                cleanup(&temporary).await;
                self.validate_existing_with_digest(destination, expected_sha256)
                    .await
            }
            Err(error) => {
                cleanup(&temporary).await;
                Err(error).context("atomically publish the verified artifact")
            }
        }
    }

    async fn validate_existing(&self, path: &Path) -> Result<ArtifactEvidence> {
        self.validate_existing_with_digest(path, K3S_AMD64_SHA256)
            .await
    }

    async fn validate_existing_with_digest(
        &self,
        path: &Path,
        expected_sha256: &str,
    ) -> Result<ArtifactEvidence> {
        let metadata = tokio::fs::symlink_metadata(path)
            .await
            .context("inspect existing artifact")?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            bail!("existing artifact is not a regular file");
        }
        if metadata.len() == 0 || metadata.len() > MAX_ARTIFACT_BYTES {
            bail!("existing artifact has an invalid size");
        }
        let observed = hash_file(path).await?;
        if !constant_time_eq::constant_time_eq(observed.as_bytes(), expected_sha256.as_bytes()) {
            bail!("existing artifact does not match the compiled SHA-256");
        }
        Ok(evidence(path, expected_sha256, metadata.len(), true))
    }

    fn pinned_path(&self) -> PathBuf {
        self.root.join(format!("k3s-{K3S_VERSION}-linux-amd64"))
    }
}

fn allowed_download_host(host: &str) -> bool {
    matches!(
        host,
        "github.com" | "objects.githubusercontent.com" | "release-assets.githubusercontent.com"
    )
}

fn evidence(path: &Path, sha256: &str, size_bytes: u64, reused: bool) -> ArtifactEvidence {
    ArtifactEvidence {
        path: path.to_string_lossy().into_owned(),
        version: K3S_VERSION.into(),
        sha256: sha256.into(),
        size_bytes,
        reused,
    }
}

fn validate_digest(value: &str) -> Result<()> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        bail!("artifact digest must be lowercase hexadecimal");
    }
    Ok(())
}

fn create_private_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

async fn hash_file(path: &Path) -> Result<String> {
    let mut file = tokio::fs::File::open(path)
        .await
        .context("open artifact for verification")?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let count = file
            .read(&mut buffer)
            .await
            .context("read artifact for verification")?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(hex::encode(digest.finalize()))
}

async fn cleanup(path: &Path) {
    let _ = tokio::fs::remove_file(path).await;
}

#[cfg(unix)]
async fn set_artifact_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o500))
        .await
        .context("set verified artifact permissions")
}

#[cfg(not(unix))]
async fn set_artifact_permissions(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
async fn sync_directory(path: &Path) -> Result<()> {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || std::fs::File::open(path)?.sync_all())
        .await
        .context("join artifact directory sync")?
        .context("sync artifact directory")
}

#[cfg(not(unix))]
async fn sync_directory(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use futures_util::stream;

    use super::*;

    #[tokio::test]
    async fn verified_chunks_publish_once_and_are_reused() {
        let directory = tempfile::tempdir().unwrap();
        let store = ArtifactStore::open(directory.path()).unwrap();
        let body = b"verified-k3s-fixture".to_vec();
        let expected = hex::encode(Sha256::digest(&body));
        let destination = directory.path().join("fixture");
        let chunks = stream::iter(vec![
            Ok::<_, std::io::Error>(body[..8].to_vec()),
            Ok(body[8..].to_vec()),
        ]);
        let first = store
            .stage_stream(chunks, &destination, &expected)
            .await
            .unwrap();
        assert!(!first.reused);
        assert_eq!(first.size_bytes, body.len() as u64);

        let reused = store
            .stage_stream(
                stream::empty::<Result<Vec<u8>, std::io::Error>>(),
                &destination,
                &expected,
            )
            .await
            .unwrap();
        assert!(reused.reused);
        assert_eq!(tokio::fs::read(destination).await.unwrap(), body);
    }

    #[tokio::test]
    async fn digest_mismatch_and_stream_failure_leave_no_artifact() {
        let directory = tempfile::tempdir().unwrap();
        let store = ArtifactStore::open(directory.path()).unwrap();
        let destination = directory.path().join("fixture");
        let mismatch = store
            .stage_stream(
                stream::iter(vec![Ok::<_, std::io::Error>(b"wrong".to_vec())]),
                &destination,
                &"a".repeat(64),
            )
            .await;
        assert!(mismatch.is_err());
        assert!(!destination.exists());

        let failed = store
            .stage_stream(
                stream::iter(vec![Err::<Vec<u8>, _>(std::io::Error::other("network"))]),
                &destination,
                &"a".repeat(64),
            )
            .await;
        assert!(failed.is_err());
        assert!(!destination.exists());
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn existing_unverified_artifact_is_never_overwritten() {
        let directory = tempfile::tempdir().unwrap();
        let store = ArtifactStore::open(directory.path()).unwrap();
        let destination = directory.path().join("fixture");
        tokio::fs::write(&destination, b"existing-untrusted")
            .await
            .unwrap();
        let expected = hex::encode(Sha256::digest(b"replacement"));
        let result = store
            .stage_stream(
                stream::iter(vec![Ok::<_, std::io::Error>(b"replacement".to_vec())]),
                &destination,
                &expected,
            )
            .await;
        assert!(result.is_err());
        assert_eq!(
            tokio::fs::read(destination).await.unwrap(),
            b"existing-untrusted"
        );
    }

    #[tokio::test]
    async fn destination_cannot_escape_the_artifact_store() {
        let directory = tempfile::tempdir().unwrap();
        let store = ArtifactStore::open(directory.path()).unwrap();
        let outside = directory.path().join("..").join("outside");
        let result = store
            .stage_stream(
                stream::empty::<Result<Vec<u8>, std::io::Error>>(),
                &outside,
                &"a".repeat(64),
            )
            .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn byte_limit_removes_partial_staging_file() {
        let directory = tempfile::tempdir().unwrap();
        let store = ArtifactStore::open(directory.path()).unwrap();
        let destination = directory.path().join("fixture");
        let result = store
            .stage_stream_limited(
                stream::iter(vec![
                    Ok::<_, std::io::Error>(vec![1_u8; 3]),
                    Ok(vec![2_u8; 2]),
                ]),
                &destination,
                &"a".repeat(64),
                4,
            )
            .await;
        assert!(result.is_err());
        assert!(!destination.exists());
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
    }

    #[test]
    fn redirects_are_limited_to_github_artifact_hosts() {
        for host in [
            "github.com",
            "objects.githubusercontent.com",
            "release-assets.githubusercontent.com",
        ] {
            assert!(allowed_download_host(host));
        }
        for host in ["github.example", "evilgithub.com", "169.254.169.254", ""] {
            assert!(!allowed_download_host(host));
        }
    }
}
