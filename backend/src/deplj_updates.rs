use std::time::Duration;

use anyhow::{Context, Result, ensure};
use chrono::Utc;
use semver::Version;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::AppState;

const LATEST_URL: &str = "https://api.github.com/repos/archways404/DEEPLOi/releases/latest";
const IMAGE: &str = "ghcr.io/archways404/deplj";

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Release {
    pub(crate) version: String,
    pub(crate) notes_url: String,
    pub(crate) checked_at: String,
}

fn stable_tag(tag: &str) -> Option<Version> {
    let candidate = Version::parse(tag.strip_prefix('v')?).ok()?;
    (candidate.pre.is_empty() && candidate.build.is_empty()).then_some(candidate)
}

pub(crate) fn is_newer(current: &str, candidate: &str) -> bool {
    Version::parse(current)
        .ok()
        .zip(Version::parse(candidate).ok())
        .is_some_and(|(current, candidate)| candidate.cmp_precedence(&current).is_gt())
}

pub(crate) fn enabled(state: &AppState) -> bool {
    !state.config.demo_mode
        && !state.config.public_demo
        && !std::env::var("DEPLJ_CHECK_UPDATES")
            .is_ok_and(|value| matches!(value.as_str(), "0" | "false"))
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum UpdateTarget {
    #[default]
    Installation,
    PublicDemo,
}

impl UpdateTarget {
    pub(crate) fn webhook(self) -> Option<Url> {
        let installation = std::env::var("DEPLJ_PORTAINER_UPDATE_WEBHOOK").ok();
        match self {
            Self::Installation => installation.as_deref().and_then(parse_webhook),
            Self::PublicDemo => {
                let demo =
                    parse_webhook(&std::env::var("DEPLJ_PORTAINER_DEMO_UPDATE_WEBHOOK").ok()?)?;
                separate_demo_webhook(installation.as_deref(), demo)
            }
        }
    }

    pub(crate) fn confirmation(self, version: &str) -> String {
        match self {
            Self::Installation => format!("update:{version}"),
            Self::PublicDemo => format!("update:public-demo:{version}"),
        }
    }

    pub(crate) fn audit_action(self) -> &'static str {
        match self {
            Self::Installation => "installation.update.request",
            Self::PublicDemo => "public_demo.update.request",
        }
    }

    fn request_key(self) -> &'static str {
        match self {
            Self::Installation => "deplj_update_requested",
            Self::PublicDemo => "deplj_demo_update_requested",
        }
    }

    fn image_variable(self) -> &'static str {
        match self {
            Self::Installation => "DEPLJ_IMAGE",
            Self::PublicDemo => "DEPLJ_DEMO_IMAGE",
        }
    }
}

fn separate_demo_webhook(installation: Option<&str>, demo: Url) -> Option<Url> {
    let same_stack = installation
        .and_then(parse_webhook)
        .is_some_and(|url| url.path().rsplit('/').next() == demo.path().rsplit('/').next());
    (!same_stack).then_some(demo)
}

fn parse_webhook(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    let (_, id) = url.path().rsplit_once("/api/stacks/webhooks/")?;
    let uuid = uuid::Uuid::parse_str(id).ok()?;
    (url.scheme() == "https"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && uuid.to_string() == id)
        .then_some(url)
}

pub(crate) fn image_for(version: &str) -> String {
    format!("{IMAGE}:{version}")
}

pub(crate) async fn installed_update(state: &AppState) -> Result<Option<Release>> {
    let stored: Option<String> =
        sqlx::query_scalar("SELECT value_json FROM settings WHERE key='deplj_release_check'")
            .fetch_optional(&state.db)
            .await?;
    stored
        .map(|raw| serde_json::from_str(&raw).map_err(Into::into))
        .transpose()
}

pub(crate) async fn check(state: &AppState) -> Result<Option<Release>> {
    static CHECK_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = CHECK_LOCK.lock().await;
    if let Some(cached) = installed_update(state).await?
        && chrono::DateTime::parse_from_rfc3339(&cached.checked_at)
            .is_ok_and(|at| (Utc::now().timestamp() - at.timestamp()) < 300)
    {
        return Ok(Some(cached));
    }
    let response = state
        .http
        .get(LATEST_URL)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(8))
        .send()
        .await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        sqlx::query("DELETE FROM settings WHERE key='deplj_release_check'")
            .execute(&state.db)
            .await?;
        return Ok(None);
    }
    let data: GitHubRelease = response.error_for_status()?.json().await?;
    ensure!(
        !data.draft && !data.prerelease,
        "no stable release was reported"
    );
    let version = stable_tag(&data.tag_name)
        .context("invalid stable release tag")?
        .to_string();
    let release = Release {
        notes_url: format!("https://github.com/archways404/DEEPLOi/releases/tag/v{version}"),
        version,
        checked_at: Utc::now().to_rfc3339(),
    };
    sqlx::query("INSERT INTO settings(key,value_json,updated_at) VALUES('deplj_release_check',?,?)
        ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at")
        .bind(serde_json::to_string(&release)?).bind(&release.checked_at).execute(&state.db).await?;
    Ok(Some(release))
}

pub(crate) fn spawn(state: AppState) {
    if !enabled(&state) {
        return;
    }
    tokio::spawn(async move {
        loop {
            let recent = installed_update(&state)
                .await
                .ok()
                .flatten()
                .is_some_and(|release| {
                    chrono::DateTime::parse_from_rfc3339(&release.checked_at)
                        .is_ok_and(|checked| Utc::now().timestamp() - checked.timestamp() < 21_600)
                });
            let delay = if recent || matches!(check(&state).await, Ok(Some(_))) {
                Duration::from_secs(21_600)
            } else {
                tracing::debug!("stable DEEPLOi release check could not complete");
                Duration::from_secs(300)
            };
            tokio::time::sleep(delay).await;
        }
    });
}

fn portainer_request_url(mut url: Url, version: &str, target: UpdateTarget) -> Url {
    url.query_pairs_mut()
        .append_pair(target.image_variable(), &image_for(version));
    url
}

pub(crate) async fn request_portainer(
    webhook: Url,
    version: &str,
    target: UpdateTarget,
) -> Result<()> {
    let url = portainer_request_url(webhook, version, target);
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()?;
    // The URL contains a bearer capability. Filter HTTP errors before reporting them.
    let response = client
        .post(url)
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("Portainer did not confirm the redeploy request"))?;
    ensure!(
        response.status().is_success(),
        "Portainer rejected the redeploy request"
    );
    Ok(())
}

pub(crate) async fn reserve_request(
    state: &AppState,
    version: &str,
    target: UpdateTarget,
) -> Result<bool> {
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    if target == UpdateTarget::Installation {
        let active: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE status IN ('queued','running','retrying'))",
        )
        .fetch_one(&mut *tx)
        .await?;
        if active || crate::project_k3s_backups::any_pending()? {
            return Ok(false);
        }
    }
    let now = Utc::now();
    let previous: Option<String> =
        sqlx::query_scalar("SELECT updated_at FROM settings WHERE key=?")
            .bind(target.request_key())
            .fetch_optional(&mut *tx)
            .await?;
    if previous
        .as_deref()
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
        .is_some_and(|value| now.timestamp() - value.timestamp() < 120)
    {
        return Ok(false);
    }
    sqlx::query("INSERT INTO settings(key,value_json,updated_at) VALUES(?,?,?)
        ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at")
        .bind(target.request_key()).bind(serde_json::json!({"version":version}).to_string()).bind(now.to_rfc3339())
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::{
        UpdateTarget, image_for, is_newer, parse_webhook, portainer_request_url,
        separate_demo_webhook, stable_tag,
    };

    #[test]
    fn only_a_newer_stable_release_can_be_selected() {
        assert_eq!(stable_tag("v1.2.3").unwrap().to_string(), "1.2.3");
        assert!(stable_tag("v1.2.3-rc.1").is_none());
        assert!(stable_tag("v1.2.3?token=").is_none());
        assert!(is_newer("1.2.3-dev.15", "1.2.3"));
        assert!(!is_newer("1.2.4-dev.1", "1.2.3"));
        assert_eq!(image_for("1.2.3"), "ghcr.io/archways404/deplj:1.2.3");
    }

    #[test]
    fn webhook_must_be_https_and_point_to_a_specific_portainer_stack() {
        let path = "/api/stacks/webhooks/00000000-0000-0000-0000-000000000001";
        let url = parse_webhook(&format!("https://portainer.local{path}")).unwrap();
        let request = portainer_request_url(url.clone(), "1.2.3", UpdateTarget::Installation);
        assert_eq!(
            request.query_pairs().collect::<Vec<_>>(),
            vec![(
                "DEPLJ_IMAGE".into(),
                "ghcr.io/archways404/deplj:1.2.3".into()
            )]
        );
        assert_eq!(
            portainer_request_url(url.clone(), "1.2.3", UpdateTarget::PublicDemo)
                .query_pairs()
                .collect::<Vec<_>>(),
            vec![(
                "DEPLJ_DEMO_IMAGE".into(),
                "ghcr.io/archways404/deplj:1.2.3".into()
            )],
        );
        assert!(
            separate_demo_webhook(Some(&format!("https://other.example{path}")), url.clone())
                .is_none()
        );
        assert_eq!(separate_demo_webhook(None, url.clone()), Some(url));
        assert!(parse_webhook(&format!("http://portainer.local{path}")).is_none());
        assert!(parse_webhook(&format!("https://user:pass@portainer.local{path}")).is_none());
        assert!(parse_webhook(&format!("https://portainer.local{path}?tag=dev")).is_none());
        assert!(parse_webhook("https://portainer.local/anything").is_none());
    }
}
