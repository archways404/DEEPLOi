use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

const CONTROL: &str = "/run/deplj-runtimes";
const LIBRARY: &str = "/var/lib/deplj-project-backups";

#[derive(Deserialize, Serialize)]
pub(crate) struct Backup {
    pub(crate) format: u8,
    pub(crate) id: String,
    pub(crate) project_id: String,
    pub(crate) image: String,
    pub(crate) created_at: String,
    pub(crate) kind: String,
    pub(crate) sha256: String,
    pub(crate) size: u64,
    pub(crate) external_volumes: Option<u64>,
}

pub(crate) fn valid_id(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|parsed| parsed.to_string() == id)
}

pub(crate) async fn image() -> Option<String> {
    let image = tokio::fs::read_to_string(Path::new(CONTROL).join("project-backup-image"))
        .await
        .ok()?;
    Some(image.trim().to_owned())
}

pub(crate) async fn image_for(service: &str) -> Option<String> {
    image().await?;
    current_image(service).await
}

pub(crate) async fn current_image(service: &str) -> Option<String> {
    let path = Path::new(CONTROL).join(format!("{service}.active"));
    match tokio::fs::read(path).await {
        Ok(content) => {
            let state: Value = serde_json::from_slice(&content).ok()?;
            Some(state["image"].as_str()?.to_owned())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            tokio::fs::read_to_string(Path::new(CONTROL).join("project-default-image"))
                .await
                .ok()
                .map(|value| value.trim().to_owned())
        }
        Err(_) => None,
    }
}

pub(crate) async fn rollback_backup_id(service: &str) -> Option<String> {
    let path = Path::new(CONTROL).join(format!("{service}.active"));
    let state: Value = serde_json::from_slice(&tokio::fs::read(path).await.ok()?).ok()?;
    // The original upgrade format named the active generation after its backup.
    let id = state["rollback_backup"]
        .as_str()
        .or_else(|| state["generation"].as_str())?;
    valid_id(id).then(|| id.to_owned())
}

pub(crate) fn rollback_matches(backup: &Backup, current: &str) -> bool {
    backup.kind == "pre-upgrade"
        && valid_digest(&backup.sha256)
        && supports_upgrade(&backup.image, current)
}

pub(crate) async fn configured_upgrade() -> Option<String> {
    tokio::fs::read_to_string(Path::new(CONTROL).join("project-upgrade-target"))
        .await
        .ok()
        .map(|value| value.trim().to_owned())
}

fn valid_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn pinned_version(image: &str) -> Option<(u64, u64, u64, u64)> {
    let (tag, digest) = image
        .strip_prefix("rancher/k3s:v")?
        .split_once("@sha256:")?;
    if !valid_digest(digest) {
        return None;
    }
    let (version, k3s) = tag.split_once("-k3s")?;
    let version = semver::Version::parse(version).ok()?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return None;
    }
    Some((
        version.major,
        version.minor,
        version.patch,
        k3s.parse().ok()?,
    ))
}

pub(crate) fn supports_upgrade(current: &str, target: &str) -> bool {
    pinned_version(current)
        .zip(pinned_version(target))
        .is_some_and(|(current, target)| {
            current.0 == target.0 && target.1.saturating_sub(current.1) <= 1 && target > current
        })
}

fn request_path(service: &str) -> PathBuf {
    Path::new(CONTROL).join(format!("{service}.backup.request"))
}

pub(crate) fn any_pending() -> anyhow::Result<bool> {
    let entries = match std::fs::read_dir(CONTROL) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let name = entry?.file_name();
        if name.to_str().is_some_and(|name| {
            name.starts_with("project-k3s-") && name.ends_with(".backup.request")
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn busy(service: &str) -> bool {
    request_path(service).is_file()
}

pub(crate) fn queue(service: &str, operation: &str, backup: Option<&str>) -> anyhow::Result<()> {
    let action = if backup.is_some() {
        "restore"
    } else {
        "backup"
    };
    queue_operation(service, action, operation, backup)
}

pub(crate) fn queue_operation(
    service: &str,
    action: &str,
    operation: &str,
    backup: Option<&str>,
) -> anyhow::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(CONTROL)?;
    if let Some(backup) = backup {
        writeln!(file, "{action} {operation} {backup}")?;
    } else {
        writeln!(file, "{action} {operation}")?;
    }
    file.as_file().sync_all()?;
    file.persist_noclobber(request_path(service))?;
    Ok(())
}

pub(crate) async fn last_drill(service: &str) -> Option<Value> {
    let bytes = tokio::fs::read(Path::new(CONTROL).join(format!("{service}.drill.verified")))
        .await
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(crate) async fn operation(service: &str) -> Option<Value> {
    let state = tokio::fs::read(Path::new(CONTROL).join(format!("{service}.backup.state")))
        .await
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    if let Ok(request) = tokio::fs::read_to_string(request_path(service)).await {
        let mut words = request.split_whitespace();
        let kind = words.next()?;
        let id = words.next()?;
        if state.as_ref().and_then(|item| item["id"].as_str()) != Some(id) {
            return Some(serde_json::json!({"id":id,"kind":kind,"status":"queued"}));
        }
    }
    state
}

pub(crate) fn path(project: &str, backup: &str, kind: &str) -> PathBuf {
    Path::new(LIBRARY)
        .join(project)
        .join(format!("{backup}.{kind}"))
}

pub(crate) async fn get(project: &str, id: &str) -> Option<Backup> {
    if !valid_id(id) {
        return None;
    }
    let bytes = tokio::fs::read(path(project, id, "json")).await.ok()?;
    let item: Backup = serde_json::from_slice(&bytes).ok()?;
    let archive_size = tokio::fs::metadata(path(project, id, "tar.gz.age"))
        .await
        .ok()?
        .len();
    (item.format == 1 && item.project_id == project && item.id == id && item.size == archive_size)
        .then_some(item)
}

pub(crate) async fn list(project: &str) -> std::io::Result<Vec<Backup>> {
    let mut entries = match tokio::fs::read_dir(Path::new(LIBRARY).join(project)).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut items = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name();
        if let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".json"))
            && let Some(item) = get(project, id).await
        {
            items.push(item);
        }
    }
    items.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    Ok(items)
}

pub(crate) fn prune(project: &str, id: &str) -> anyhow::Result<()> {
    let mut marker = tempfile::NamedTempFile::new_in(CONTROL)?;
    writeln!(marker, "{id}")?;
    marker.persist(Path::new(CONTROL).join(format!("project-k3s-{project}.{id}.backup.prune")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::supports_upgrade;

    #[test]
    fn only_forward_patch_or_adjacent_minor_pinned_upgrades_are_allowed() {
        let image = |tag: &str| format!("rancher/k3s:v{tag}@sha256:{}", "a".repeat(64));
        let current = image("1.37.1-k3s1");
        assert!(supports_upgrade(&current, &image("1.37.2-k3s1")));
        assert!(supports_upgrade(&current, &image("1.38.0-k3s1")));
        assert!(!supports_upgrade(&current, &image("1.39.0-k3s1")));
        assert!(!supports_upgrade(&current, &image("2.0.0-k3s1")));
        assert!(!supports_upgrade(&current, &image("1.36.9-k3s1")));
        assert!(!supports_upgrade(&current, &image("1.37.2-rc.1-k3s1")));
        assert!(!supports_upgrade(&current, "rancher/k3s:v1.37.2-k3s1"));
        assert!(!supports_upgrade(&current, &current));
    }
}
