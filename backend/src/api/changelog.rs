use std::{sync::LazyLock, time::Duration};

use anyhow::{Context, Result, ensure};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{ApiError, ApiResult, AppState, require_auth_with_demo_policy};

const ORIGIN: &str = "https://changelog.k14net.org";
const PROJECT_ID: &str = "cmx8y47lk000anv9te5z7h1bv";
const MAX_RESPONSE: usize = 256 * 1024;
static CLIENT: LazyLock<Result<reqwest::Client, reqwest::Error>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("DEEPLOi")
        .build()
});

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ReleaseSummary {
    id: String,
    title: String,
    version: Option<String>,
    excerpt: Option<String>,
    published_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Deserialize)]
struct Releases {
    items: Vec<ReleaseSummary>,
}

#[derive(Deserialize)]
struct Project {
    id: String,
}

#[derive(Deserialize)]
struct EntryResponse {
    project: Project,
    entry: ReleaseNotes,
}

#[derive(Deserialize, Serialize)]
pub(super) struct ReleaseNotes {
    title: Option<String>,
    content: String,
}

async fn fetch<T: DeserializeOwned>(path: &str) -> Result<T> {
    let client = CLIENT
        .as_ref()
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let mut response = client.get(format!("{ORIGIN}{path}")).send().await?;
    ensure!(
        response.status() == StatusCode::OK,
        "Changelog request failed"
    );
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            data.len() + chunk.len() <= MAX_RESPONSE,
            "Changelog response is too large"
        );
        data.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&data).context("Invalid changelog response")
}

fn unavailable() -> ApiError {
    ApiError {
        status: StatusCode::BAD_GATEWAY,
        code: "changelog_unavailable",
        message: "Changelog is unavailable. Try again or open Changerawr.".into(),
    }
}

fn valid_entry_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

pub(super) async fn releases(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<ReleaseSummary>>> {
    require_auth_with_demo_policy(&headers, &state, false, false).await?;
    let releases: Releases = fetch(&format!("/api/changelog/{PROJECT_ID}/entries"))
        .await
        .map_err(|_| unavailable())?;
    Ok(Json(
        releases
            .items
            .into_iter()
            .filter(|entry| valid_entry_id(&entry.id))
            .collect(),
    ))
}

pub(super) async fn entry(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<ReleaseNotes>> {
    require_auth_with_demo_policy(&headers, &state, false, false).await?;
    if !valid_entry_id(&id) {
        return Err(ApiError::not_found("Release notes not found"));
    }
    let response: EntryResponse = fetch(&format!("/api/changelog/entries/{id}"))
        .await
        .map_err(|_| unavailable())?;
    if response.project.id != PROJECT_ID {
        return Err(ApiError::not_found("Release notes not found"));
    }
    Ok(Json(response.entry))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_id_is_a_single_path_segment() {
        assert!(valid_entry_id("cmxd09ew1003mnvjmt4y3dsnj"));
        for id in [
            "",
            "../other",
            "a%2fb",
            "a?draft=true",
            "https://example.test",
            "abc#hash",
        ] {
            assert!(!valid_entry_id(id));
        }
    }
}
