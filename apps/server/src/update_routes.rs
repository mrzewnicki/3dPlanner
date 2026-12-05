//! GitHub Releases self-updater endpoints (`/api/system/update-status`, `/api/system/update-apply`).
//!
//! Guarantees that in-app updates only replace `{install_root}/app/` via `updater-runner.exe`,
//! leaving `{install_root}/data/` (user projects + generated 3D GLB furniture models) and
//! `{install_root}/models/` (SF3D + TripoSR weights) completely untouched.

use crate::error::AppError;
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tracing::{info, warn};

pub const DEFAULT_UPDATE_REPO: &str = "mrzewnicki/3dPlanner";

pub fn update_router() -> Router<AppState> {
    Router::new()
        .route("/api/system/update-status", get(get_update_status))
        .route("/api/system/update-apply", post(post_update_apply))
}

#[derive(Debug, Default, Deserialize)]
pub struct UpdateQuery {
    #[serde(default)]
    pub repo: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ApplyUpdateRequest {
    #[serde(default)]
    pub repo: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateStatusResponse {
    pub repository: String,
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: Option<String>,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub sha256_asset_url: Option<String>,
    pub published_at: Option<String>,
    pub notes: Option<String>,
    pub can_self_update: bool,
    pub data_preserved_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateApplyResponse {
    pub status: String,
    pub target_version: String,
    pub asset_name: String,
    pub zip_path: String,
    pub sha256_verified: bool,
    pub message: String,
}

#[derive(Debug, Deserialize)]
struct GithubReleaseDto {
    tag_name: String,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAssetDto>,
}

#[derive(Debug, Deserialize)]
struct GithubAssetDto {
    name: String,
    browser_download_url: String,
}

fn resolve_update_repo(override_repo: Option<&str>) -> Result<String, AppError> {
    let raw = override_repo
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| {
            std::env::var("PLANNER_UPDATE_REPO")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| DEFAULT_UPDATE_REPO.to_string());

    let parts: Vec<&str> = raw.split('/').collect();
    if parts.len() != 2
        || parts[0].is_empty()
        || parts[1].is_empty()
        || !parts
            .iter()
            .all(|p| p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
    {
        return Err(AppError::bad_request(format!(
            "invalid GitHub repository `{raw}` (expected `owner/repo`)"
        )));
    }
    Ok(raw)
}

fn resolve_install_root(state: &AppState) -> PathBuf {
    std::env::var("PLANNER_INSTALL_ROOT")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| state.inner.config.workspace_root.clone())
}

fn locate_launcher_binary(install_root: &Path) -> Option<PathBuf> {
    let bin_name = if cfg!(windows) {
        "InteriorDesigner.exe"
    } else {
        "InteriorDesigner"
    };
    let candidates = [
        install_root.join("app").join(bin_name),
        install_root.join(bin_name),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

fn compute_sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn parse_semver_tuple(ver: &str) -> Option<(u64, u64, u64)> {
    let clean = ver.trim().trim_start_matches(['v', 'V']);
    let core = clean.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver_tuple(current), parse_semver_tuple(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => {
            let c = current.trim().trim_start_matches(['v', 'V']);
            let l = latest.trim().trim_start_matches(['v', 'V']);
            !l.is_empty() && l != c
        }
    }
}

fn select_app_update_asset(assets: &[GithubAssetDto]) -> Option<&GithubAssetDto> {
    assets
        .iter()
        .find(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.starts_with("interiordesigner-appupdate") && lower.ends_with(".zip")
        })
        .or_else(|| {
            assets.iter().find(|a| {
                let lower = a.name.to_ascii_lowercase();
                (lower.contains("appupdate") || lower.contains("app-update"))
                    && lower.ends_with(".zip")
            })
        })
}

fn select_sha256_asset(assets: &[GithubAssetDto]) -> Option<&GithubAssetDto> {
    assets.iter().find(|a| {
        let lower = a.name.to_ascii_lowercase();
        lower == "sha256sums.txt" || lower == "sha256sums" || lower.ends_with(".sha256")
    })
}

pub fn parse_expected_sha256(sums_text: &str, asset_name: &str) -> Option<String> {
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        if let Some(file_part) = parts.next() {
            let clean_file = file_part.trim_start_matches('*').trim_start_matches("./");
            if clean_file.eq_ignore_ascii_case(asset_name)
                || Path::new(clean_file)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(asset_name))
            {
                return Some(hash.to_ascii_lowercase());
            }
        } else if sums_text.lines().count() == 1 {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

async fn fetch_update_status_internal(
    state: &AppState,
    override_repo: Option<&str>,
) -> Result<UpdateStatusResponse, AppError> {
    let repository = resolve_update_repo(override_repo)?;
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let install_root = resolve_install_root(state);
    let can_self_update = locate_launcher_binary(&install_root).is_some();
    let data_preserved_note = "User projects (data/projects, data/server-projects), generated 3D GLB models (data/assets/uploads/furniture-assets), and AI weights (models/) are preserved outside app/.".to_string();

    let api_base = std::env::var("PLANNER_UPDATE_API_BASE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "https://api.github.com".to_string());
    let url = format!(
        "{}/repos/{repository}/releases/latest",
        api_base.trim_end_matches('/')
    );

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(format!("InteriorDesigner/{current_version}"))
        .build()
        .map_err(|e| AppError::internal(format!("HTTP client init failed: {e}")))?;

    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| AppError::internal(format!("GitHub Releases check failed: {e}")))?;

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(UpdateStatusResponse {
            repository,
            current_version: current_version.clone(),
            latest_version: current_version,
            update_available: false,
            release_url: None,
            asset_name: None,
            asset_url: None,
            sha256_asset_url: None,
            published_at: None,
            notes: Some("No published releases found on GitHub yet.".into()),
            can_self_update,
            data_preserved_note,
        });
    }

    if !resp.status().is_success() {
        let code = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(AppError::internal(format!(
            "GitHub Releases API returned HTTP {code}: {text}"
        )));
    }

    let release: GithubReleaseDto = resp
        .json()
        .await
        .map_err(|e| AppError::internal(format!("invalid GitHub release JSON: {e}")))?;

    let latest_version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    let app_asset = select_app_update_asset(&release.assets);
    let sha_asset = select_sha256_asset(&release.assets);
    let update_available = is_newer_version(&current_version, &latest_version);

    Ok(UpdateStatusResponse {
        repository,
        current_version,
        latest_version,
        update_available,
        release_url: release.html_url,
        asset_name: app_asset.map(|a| a.name.clone()),
        asset_url: app_asset.map(|a| a.browser_download_url.clone()),
        sha256_asset_url: sha_asset.map(|a| a.browser_download_url.clone()),
        published_at: release.published_at,
        notes: release.body,
        can_self_update: can_self_update && app_asset.is_some(),
        data_preserved_note,
    })
}

async fn get_update_status(
    State(state): State<AppState>,
    Query(query): Query<UpdateQuery>,
) -> Result<Json<UpdateStatusResponse>, AppError> {
    let status = fetch_update_status_internal(&state, query.repo.as_deref()).await?;
    Ok(Json(status))
}

async fn post_update_apply(
    State(state): State<AppState>,
    body: Option<Json<ApplyUpdateRequest>>,
) -> Result<Json<UpdateApplyResponse>, AppError> {
    let override_repo = body.as_ref().and_then(|b| b.repo.as_deref());
    let status = fetch_update_status_internal(&state, override_repo).await?;

    if !status.update_available {
        return Err(AppError::bad_request(format!(
            "application is already up to date (v{})",
            status.current_version
        )));
    }

    let asset_name = status.asset_name.ok_or_else(|| {
        AppError::bad_request(
            "latest GitHub release does not contain an InteriorDesigner-AppUpdate-*.zip asset",
        )
    })?;
    let asset_url = status
        .asset_url
        .ok_or_else(|| AppError::bad_request("missing AppUpdate asset download URL"))?;

    let install_root = resolve_install_root(&state);
    let updates_dir = install_root.join(".cache").join("updates");
    tokio::fs::create_dir_all(&updates_dir)
        .await
        .map_err(|e| AppError::internal(format!("failed creating updates cache dir: {e}")))?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(300))
        .user_agent(format!("InteriorDesigner/{}", status.current_version))
        .build()
        .map_err(|e| AppError::internal(format!("HTTP client init failed: {e}")))?;

    info!(%asset_url, "downloading AppUpdate archive");
    let zip_resp = client
        .get(&asset_url)
        .send()
        .await
        .map_err(|e| AppError::internal(format!("failed downloading {asset_name}: {e}")))?;
    if !zip_resp.status().is_success() {
        return Err(AppError::internal(format!(
            "AppUpdate download failed with HTTP {}",
            zip_resp.status()
        )));
    }
    let zip_bytes = zip_resp
        .bytes()
        .await
        .map_err(|e| AppError::internal(format!("failed reading {asset_name} stream: {e}")))?;

    let actual_sha256 = compute_sha256_hex(&zip_bytes);

    let mut sha256_verified = false;
    if let Some(sha_url) = &status.sha256_asset_url {
        let sha_resp = client
            .get(sha_url)
            .send()
            .await
            .map_err(|e| AppError::internal(format!("failed downloading sha256sums.txt: {e}")))?;
        if sha_resp.status().is_success() {
            let sums_text = sha_resp.text().await.unwrap_or_default();
            if let Some(expected_sha256) = parse_expected_sha256(&sums_text, &asset_name) {
                if actual_sha256 != expected_sha256 {
                    return Err(AppError::bad_request(format!(
                        "SHA-256 mismatch for {asset_name}: expected {expected_sha256}, got {actual_sha256}"
                    )));
                }
                sha256_verified = true;
            }
        }
    }

    let safe_asset_name: String = asset_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let zip_path = updates_dir.join(&safe_asset_name);
    tokio::fs::write(&zip_path, &zip_bytes)
        .await
        .map_err(|e| AppError::internal(format!("failed writing {}: {e}", zip_path.display())))?;

    let dry_run = std::env::var("PLANNER_UPDATER_DRY_RUN")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    if !dry_run {
        let launcher_bin = locate_launcher_binary(&install_root).ok_or_else(|| {
            AppError::bad_request(format!(
                "self-updater binary `InteriorDesigner.exe` not found in `{}/app` — download the update manually from GitHub Releases",
                install_root.display()
            ))
        })?;

        let runner_name = if cfg!(windows) {
            "updater-runner.exe"
        } else {
            "updater-runner"
        };
        let runner_path = updates_dir.join(runner_name);
        tokio::fs::copy(&launcher_bin, &runner_path)
            .await
            .map_err(|e| {
                AppError::internal(format!(
                    "failed staging updater binary to {}: {e}",
                    runner_path.display()
                ))
            })?;

        let server_pid = std::process::id().to_string();
        let mut cmd = Command::new(&runner_path);
        cmd.args([
            "--apply-update",
            "--zip",
            &zip_path.display().to_string(),
            "--root",
            &install_root.display().to_string(),
            "--wait-pid",
            &server_pid,
        ]);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.spawn().map_err(|e| {
            AppError::internal(format!(
                "failed spawning {}: {e}",
                runner_path.display()
            ))
        })?;

        info!(
            target_version = %status.latest_version,
            zip = %zip_path.display(),
            "updater-runner spawned; scheduling server shutdown"
        );
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            warn!("exiting server so updater-runner can replace app/ binaries");
            std::process::exit(0);
        });
    }

    Ok(Json(UpdateApplyResponse {
        status: "applying".into(),
        target_version: status.latest_version.clone(),
        asset_name,
        zip_path: zip_path.display().to_string(),
        sha256_verified,
        message: format!(
            "Update v{} downloaded. Restarting application to update app/ (user projects and 3D models in data/ are preserved).",
            status.latest_version
        ),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::routes::router;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use tokio::net::TcpListener;
    use tower::ServiceExt;
    use uuid::Uuid;

    #[test]
    fn semver_comparison_and_sha256_parsing() {
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.1.0", "0.1.1"));
        assert!(!is_newer_version("0.2.0", "v0.2.0"));
        assert!(!is_newer_version("0.3.0", "v0.2.9"));

        let sums = "\
e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855 *InteriorDesigner-AppUpdate-v0.2.0-windows-x64.zip
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  InteriorDesigner-Setup-v0.2.0.exe
";
        assert_eq!(
            parse_expected_sha256(sums, "InteriorDesigner-AppUpdate-v0.2.0-windows-x64.zip")
                .as_deref(),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
    }

    #[tokio::test]
    async fn update_status_and_apply_download_with_sha256_verification() {
        let zip_payload = b"PK\x05\x06\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";
        let zip_sha = compute_sha256_hex(zip_payload);

        // Start a local mock GitHub Releases server
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .await
            .unwrap();
        let mock_addr = listener.local_addr().unwrap();
        let base_url = format!("http://{mock_addr}");
        let base_url_for_mock = base_url.clone();
        let zip_sha_for_mock = zip_sha.clone();

        let mock_gh = Router::new()
            .route(
                "/repos/mrzewnicki/3dPlanner/releases/latest",
                get(move || {
                    let b = base_url_for_mock.clone();
                    async move {
                        Json(serde_json::json!({
                            "tag_name": "v99.0.0",
                            "html_url": "https://github.com/mrzewnicki/3dPlanner/releases/tag/v99.0.0",
                            "published_at": "2026-12-05T12:00:00Z",
                            "body": "Preserves all user projects and generated 3D GLB assets.",
                            "assets": [
                                {
                                    "name": "InteriorDesigner-AppUpdate-v99.0.0-windows-x64.zip",
                                    "browser_download_url": format!("{b}/download/InteriorDesigner-AppUpdate-v99.0.0-windows-x64.zip")
                                },
                                {
                                    "name": "sha256sums.txt",
                                    "browser_download_url": format!("{b}/download/sha256sums.txt")
                                }
                            ]
                        }))
                    }
                }),
            )
            .route(
                "/download/InteriorDesigner-AppUpdate-v99.0.0-windows-x64.zip",
                get(move || async move { zip_payload.to_vec() }),
            )
            .route(
                "/download/sha256sums.txt",
                get(move || {
                    let s = zip_sha_for_mock.clone();
                    async move {
                        format!("{s} *InteriorDesigner-AppUpdate-v99.0.0-windows-x64.zip\n")
                    }
                }),
            );

        tokio::spawn(async move {
            let _ = axum::serve(listener, mock_gh).await;
        });

        let tmp = std::env::temp_dir().join(format!("planner-srv-upd-{}", Uuid::new_v4()));
        std::fs::create_dir_all(tmp.join("app")).unwrap();
        let launcher_name = if cfg!(windows) {
            "InteriorDesigner.exe"
        } else {
            "InteriorDesigner"
        };
        std::fs::write(tmp.join("app").join(launcher_name), b"stub-launcher").unwrap();

        // Point updater to mock server & dry-run mode
        unsafe {
            std::env::set_var("PLANNER_UPDATE_API_BASE", &base_url);
            std::env::set_var("PLANNER_INSTALL_ROOT", &tmp);
            std::env::set_var("PLANNER_UPDATER_DRY_RUN", "1");
        }

        let cfg = Config {
            host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 0,
            database_url: None,
            asset_root: tmp.join("data/assets/uploads"),
            server_projects_dir: tmp.join("data/server-projects"),
            workspace_root: tmp.clone(),
            image3d_work_dir: tmp.join(".cache/image3d-jobs"),
            openai_key_present: false,
            ai_provider_env: Some("mock".into()),
        };
        let state = AppState::new(cfg).await.unwrap();
        let app = router(state);

        // 1. Check update-status
        let status_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/system/update-status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(status_resp.status(), StatusCode::OK);
        let status_bytes = to_bytes(status_resp.into_body(), usize::MAX).await.unwrap();
        let parsed_status: UpdateStatusResponse = serde_json::from_slice(&status_bytes).unwrap();
        assert!(parsed_status.update_available);
        assert_eq!(parsed_status.latest_version, "99.0.0");
        assert!(parsed_status.can_self_update);

        // 2. Apply update (downloads zip + verifies sha256sums.txt)
        let apply_resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/system/update-apply")
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(apply_resp.status(), StatusCode::OK);
        let apply_bytes = to_bytes(apply_resp.into_body(), usize::MAX).await.unwrap();
        let parsed_apply: UpdateApplyResponse = serde_json::from_slice(&apply_bytes).unwrap();
        assert_eq!(parsed_apply.status, "applying");
        assert_eq!(parsed_apply.target_version, "99.0.0");
        assert!(parsed_apply.sha256_verified);
        assert!(Path::new(&parsed_apply.zip_path).is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
