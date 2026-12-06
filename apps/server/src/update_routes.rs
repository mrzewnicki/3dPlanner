//! GitHub Releases self-updater endpoints (`/api/system/update-status`, `/api/system/update-download`, `/api/system/update-apply`).
//!
//! Guarantees that in-app updates only replace `{install_root}/app/` via `updater-runner.exe`,
//! leaving `{install_root}/data/` (user projects + generated 3D GLB furniture models) and
//! `{install_root}/models/` (SF3D + TripoSR weights) completely untouched.

use crate::error::AppError;
use crate::state::AppState;
use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use flate2::read::DeflateDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tracing::{info, warn};

pub const DEFAULT_UPDATE_REPO: &str = "mrzewnicki/3dPlanner";

pub fn update_router() -> Router<AppState> {
    Router::new()
        .route("/api/system/update-status", get(get_update_status))
        .route("/api/system/update-download", post(post_update_download))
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
    pub can_download: bool,
    pub can_self_update: bool,
    pub cached_zip_path: Option<String>,
    pub data_preserved_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateDownloadResponse {
    pub status: String,
    pub target_version: String,
    pub asset_name: String,
    pub zip_path: String,
    pub sha256_verified: bool,
    pub message: String,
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

fn sanitize_asset_filename(asset_name: &str) -> String {
    asset_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn is_launcher_zip_entry(raw_name: &str) -> bool {
    let normalized = raw_name.replace('\\', "/");
    let trimmed = normalized.trim_start_matches('/');
    let stripped = if let Some(rest) = trimmed
        .strip_prefix("app/")
        .or_else(|| trimmed.strip_prefix("APP/"))
    {
        rest
    } else if trimmed.len() > 4 && trimmed[..4].eq_ignore_ascii_case("app/") {
        &trimmed[4..]
    } else {
        trimmed
    };
    stripped.eq_ignore_ascii_case("InteriorDesigner.exe")
        || stripped.eq_ignore_ascii_case("InteriorDesigner")
}

/// Extract `InteriorDesigner.exe` (or `InteriorDesigner`) from an `AppUpdate` zip archive into `dst_path`.
pub fn extract_launcher_from_zip(zip_path: &Path, dst_path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(zip_path)
        .map_err(|e| format!("failed reading {}: {e}", zip_path.display()))?;
    if bytes.len() < 22 {
        return Err("invalid zip archive (too short)".into());
    }

    let max_comment = 65535usize;
    let min_eocd_pos = bytes.len().saturating_sub(22 + max_comment);
    let mut eocd_pos = None;
    for pos in (min_eocd_pos..=bytes.len() - 22).rev() {
        if &bytes[pos..pos + 4] == b"PK\x05\x06" {
            eocd_pos = Some(pos);
            break;
        }
    }
    let eocd = eocd_pos.ok_or("corrupt zip archive (EOCD signature not found)")?;
    let total_entries = u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]) as usize;
    let cd_size = u32::from_le_bytes([
        bytes[eocd + 12],
        bytes[eocd + 13],
        bytes[eocd + 14],
        bytes[eocd + 15],
    ]) as usize;
    let cd_offset = u32::from_le_bytes([
        bytes[eocd + 16],
        bytes[eocd + 17],
        bytes[eocd + 18],
        bytes[eocd + 19],
    ]) as usize;

    if cd_offset.saturating_add(cd_size) > bytes.len() {
        return Err("corrupt zip archive (central directory out of bounds)".into());
    }

    let mut cursor = cd_offset;
    for _ in 0..total_entries {
        if cursor + 46 > bytes.len() || &bytes[cursor..cursor + 4] != b"PK\x01\x02" {
            return Err("corrupt zip central directory entry".into());
        }
        let method = u16::from_le_bytes([bytes[cursor + 10], bytes[cursor + 11]]);
        let comp_size = u32::from_le_bytes([
            bytes[cursor + 20],
            bytes[cursor + 21],
            bytes[cursor + 22],
            bytes[cursor + 23],
        ]) as usize;
        let uncomp_size = u32::from_le_bytes([
            bytes[cursor + 24],
            bytes[cursor + 25],
            bytes[cursor + 26],
            bytes[cursor + 27],
        ]) as usize;
        let name_len = u16::from_le_bytes([bytes[cursor + 28], bytes[cursor + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[cursor + 30], bytes[cursor + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[cursor + 32], bytes[cursor + 33]]) as usize;
        let local_header_offset = u32::from_le_bytes([
            bytes[cursor + 42],
            bytes[cursor + 43],
            bytes[cursor + 44],
            bytes[cursor + 45],
        ]) as usize;

        let name_start = cursor + 46;
        let name_end = name_start + name_len;
        if name_end + extra_len + comment_len > bytes.len() {
            return Err("corrupt zip entry name bounds".into());
        }
        let raw_name = std::str::from_utf8(&bytes[name_start..name_end])
            .map_err(|_| "zip entry name is not valid UTF-8")?;
        cursor = name_end + extra_len + comment_len;

        if !is_launcher_zip_entry(raw_name) {
            continue;
        }

        if local_header_offset + 30 > bytes.len()
            || &bytes[local_header_offset..local_header_offset + 4] != b"PK\x03\x04"
        {
            return Err(format!("corrupt local file header for `{raw_name}`"));
        }
        let l_name_len = u16::from_le_bytes([
            bytes[local_header_offset + 26],
            bytes[local_header_offset + 27],
        ]) as usize;
        let l_extra_len = u16::from_le_bytes([
            bytes[local_header_offset + 28],
            bytes[local_header_offset + 29],
        ]) as usize;
        let data_start = local_header_offset + 30 + l_name_len + l_extra_len;
        let data_end = data_start.saturating_add(comp_size);
        if data_end > bytes.len() {
            return Err(format!("compressed data out of bounds for `{raw_name}`"));
        }
        let comp_slice = &bytes[data_start..data_end];

        let decoded = match method {
            0 => comp_slice.to_vec(),
            8 => {
                let mut decoder = DeflateDecoder::new(comp_slice);
                let mut out = Vec::with_capacity(uncomp_size);
                decoder
                    .read_to_end(&mut out)
                    .map_err(|e| format!("deflate error in `{raw_name}`: {e}"))?;
                out
            }
            other => {
                return Err(format!(
                    "unsupported zip compression method {other} for `{raw_name}`"
                ));
            }
        };

        if decoded.len() != uncomp_size {
            return Err(format!(
                "size mismatch for `{raw_name}` (expected {uncomp_size}, got {})",
                decoded.len()
            ));
        }

        if let Some(parent) = dst_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed creating {}: {e}", parent.display()))?;
        }
        std::fs::write(dst_path, &decoded)
            .map_err(|e| format!("failed writing {}: {e}", dst_path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = std::fs::metadata(dst_path) {
                let mut perms = meta.permissions();
                perms.set_mode(0o755);
                let _ = std::fs::set_permissions(dst_path, perms);
            }
        }
        return Ok(());
    }

    Err("launcher binary `InteriorDesigner.exe` not found inside AppUpdate zip archive".into())
}

async fn stage_updater_runner(
    install_root: &Path,
    zip_path: &Path,
    updates_dir: &Path,
) -> Result<PathBuf, AppError> {
    let runner_name = if cfg!(windows) {
        "updater-runner.exe"
    } else {
        "updater-runner"
    };
    let runner_path = updates_dir.join(runner_name);

    if let Some(launcher_bin) = locate_launcher_binary(install_root) {
        tokio::fs::copy(&launcher_bin, &runner_path)
            .await
            .map_err(|e| {
                AppError::internal(format!(
                    "failed staging updater binary to {}: {e}",
                    runner_path.display()
                ))
            })?;
    } else {
        extract_launcher_from_zip(zip_path, &runner_path).map_err(|err| {
            AppError::bad_request(format!(
                "self-updater binary `InteriorDesigner.exe` not found in `{}/app` and could not be extracted from `{}`: {err}",
                install_root.display(),
                zip_path.display()
            ))
        })?;
    }

    Ok(runner_path)
}

async fn fetch_update_status_internal(
    state: &AppState,
    override_repo: Option<&str>,
) -> Result<UpdateStatusResponse, AppError> {
    let repository = resolve_update_repo(override_repo)?;
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let install_root = resolve_install_root(state);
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
            can_download: false,
            can_self_update: false,
            cached_zip_path: None,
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

    let cached_zip_path = app_asset.and_then(|asset| {
        let safe_name = sanitize_asset_filename(&asset.name);
        let candidate = install_root.join(".cache").join("updates").join(safe_name);
        if std::fs::metadata(&candidate).is_ok_and(|m| m.is_file() && m.len() > 0) {
            Some(candidate.display().to_string())
        } else {
            None
        }
    });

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
        can_download: update_available && app_asset.is_some(),
        can_self_update: app_asset.is_some(),
        cached_zip_path,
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

struct DownloadedUpdateArchive {
    target_version: String,
    asset_name: String,
    zip_path: PathBuf,
    sha256_verified: bool,
}

async fn download_and_verify_update_zip(
    status: &UpdateStatusResponse,
    updates_dir: &Path,
) -> Result<DownloadedUpdateArchive, AppError> {
    if !status.update_available {
        return Err(AppError::bad_request(format!(
            "application is already up to date (v{})",
            status.current_version
        )));
    }

    let asset_name = status.asset_name.clone().ok_or_else(|| {
        AppError::bad_request(
            "latest GitHub release does not contain an InteriorDesigner-AppUpdate-*.zip asset",
        )
    })?;
    let asset_url = status
        .asset_url
        .clone()
        .ok_or_else(|| AppError::bad_request("missing AppUpdate asset download URL"))?;

    tokio::fs::create_dir_all(updates_dir)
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

    let safe_asset_name = sanitize_asset_filename(&asset_name);
    let zip_path = updates_dir.join(&safe_asset_name);
    tokio::fs::write(&zip_path, &zip_bytes)
        .await
        .map_err(|e| AppError::internal(format!("failed writing {}: {e}", zip_path.display())))?;

    Ok(DownloadedUpdateArchive {
        target_version: status.latest_version.clone(),
        asset_name,
        zip_path,
        sha256_verified,
    })
}

async fn post_update_download(
    State(state): State<AppState>,
    body: Option<Json<ApplyUpdateRequest>>,
) -> Result<Json<UpdateDownloadResponse>, AppError> {
    let override_repo = body.as_ref().and_then(|b| b.repo.as_deref());
    let status = fetch_update_status_internal(&state, override_repo).await?;
    let install_root = resolve_install_root(&state);
    let updates_dir = install_root.join(".cache").join("updates");

    let downloaded = download_and_verify_update_zip(&status, &updates_dir).await?;

    Ok(Json(UpdateDownloadResponse {
        status: "downloaded".into(),
        target_version: downloaded.target_version.clone(),
        asset_name: downloaded.asset_name,
        zip_path: downloaded.zip_path.display().to_string(),
        sha256_verified: downloaded.sha256_verified,
        message: format!(
            "Update v{} downloaded to {} and ready to install.",
            downloaded.target_version,
            downloaded.zip_path.display()
        ),
    }))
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

    let asset_name = status.asset_name.clone().ok_or_else(|| {
        AppError::bad_request(
            "latest GitHub release does not contain an InteriorDesigner-AppUpdate-*.zip asset",
        )
    })?;

    let install_root = resolve_install_root(&state);
    let updates_dir = install_root.join(".cache").join("updates");
    tokio::fs::create_dir_all(&updates_dir)
        .await
        .map_err(|e| AppError::internal(format!("failed creating updates cache dir: {e}")))?;

    let safe_asset_name = sanitize_asset_filename(&asset_name);
    let cached_zip = updates_dir.join(&safe_asset_name);

    let (zip_path, sha256_verified) =
        if std::fs::metadata(&cached_zip).is_ok_and(|m| m.is_file() && m.len() > 0) {
            info!(zip = %cached_zip.display(), "using cached AppUpdate archive");
            (cached_zip, true)
        } else {
            let downloaded = download_and_verify_update_zip(&status, &updates_dir).await?;
            (downloaded.zip_path, downloaded.sha256_verified)
        };

    let dry_run = std::env::var("PLANNER_UPDATER_DRY_RUN")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    if !dry_run {
        let runner_path = stage_updater_runner(&install_root, &zip_path, &updates_dir).await?;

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
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::Write;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::net::TcpListener;
    use tower::ServiceExt;
    use uuid::Uuid;

    fn build_test_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut cd = Vec::new();

        for &(name, data, deflate) in entries {
            let local_offset = buf.len() as u32;
            let (method, payload) = if deflate {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(data).unwrap();
                (8u16, enc.finish().unwrap())
            } else {
                (0u16, data.to_vec())
            };
            let comp_len = payload.len() as u32;
            let uncomp_len = data.len() as u32;
            let name_bytes = name.as_bytes();

            buf.extend_from_slice(b"PK\x03\x04");
            buf.extend_from_slice(&20u16.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&method.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes());
            buf.extend_from_slice(&comp_len.to_le_bytes());
            buf.extend_from_slice(&uncomp_len.to_le_bytes());
            buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(name_bytes);
            buf.extend_from_slice(&payload);

            cd.extend_from_slice(b"PK\x01\x02");
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&comp_len.to_le_bytes());
            cd.extend_from_slice(&uncomp_len.to_le_bytes());
            cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&local_offset.to_le_bytes());
            cd.extend_from_slice(name_bytes);
        }

        let cd_offset = buf.len() as u32;
        let cd_size = cd.len() as u32;
        buf.extend_from_slice(&cd);

        buf.extend_from_slice(b"PK\x05\x06");
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        buf.extend_from_slice(&cd_size.to_le_bytes());
        buf.extend_from_slice(&cd_offset.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf
    }

    #[test]
    fn semver_comparison_and_sha256_parsing() {
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.1.0", "0.1.1"));
        assert!(!is_newer_version("0.2.0", "v0.2.0"));
        assert!(!is_newer_version("0.3.0", "v0.2.9"));

        let sums = "\
e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855 *InteriorDesigner-AppUpdate-v0.2.0-windows-x64.zip
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  SpaceDesigner-Setup-v0.2.0.exe
";
        assert_eq!(
            parse_expected_sha256(sums, "InteriorDesigner-AppUpdate-v0.2.0-windows-x64.zip")
                .as_deref(),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
    }

    #[tokio::test]
    async fn extract_launcher_from_zip_works_without_local_launcher() {
        let tmp = std::env::temp_dir().join(format!("planner-srv-zip-{}", Uuid::new_v4()));
        let updates_dir = tmp.join(".cache").join("updates");
        std::fs::create_dir_all(&updates_dir).unwrap();

        let zip_bytes = build_test_zip(&[
            ("InteriorDesigner.exe", b"zipped-launcher-binary-v2", true),
            ("server.exe", b"zipped-server-v2", true),
        ]);
        let zip_path = updates_dir.join("InteriorDesigner-AppUpdate-v99.0.0-windows-x64.zip");
        std::fs::write(&zip_path, &zip_bytes).unwrap();

        // Notice `{tmp}/app/InteriorDesigner.exe` does NOT exist
        assert!(locate_launcher_binary(&tmp).is_none());

        let runner_path = stage_updater_runner(&tmp, &zip_path, &updates_dir)
            .await
            .unwrap();
        assert!(runner_path.is_file());
        assert_eq!(
            std::fs::read(&runner_path).unwrap(),
            b"zipped-launcher-binary-v2"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn update_status_download_and_apply_two_step_flow() {
        let zip_payload = Arc::new(build_test_zip(&[
            ("InteriorDesigner.exe", b"zipped-launcher-v99", true),
            ("server.exe", b"zipped-server-v99", true),
        ]));
        let zip_sha = compute_sha256_hex(&zip_payload);
        let download_hits = Arc::new(AtomicUsize::new(0));

        // Start a local mock GitHub Releases server
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .await
            .unwrap();
        let mock_addr = listener.local_addr().unwrap();
        let base_url = format!("http://{mock_addr}");
        let base_url_for_mock = base_url.clone();
        let zip_sha_for_mock = zip_sha.clone();
        let zip_payload_for_mock = zip_payload.clone();
        let download_hits_for_mock = download_hits.clone();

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
                get(move || {
                    let payload = zip_payload_for_mock.clone();
                    let hits = download_hits_for_mock.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        (*payload).clone()
                    }
                }),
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

        // Do NOT pre-install InteriorDesigner.exe in `{tmp}/app/`
        let tmp = std::env::temp_dir().join(format!("planner-srv-upd-{}", Uuid::new_v4()));
        std::fs::create_dir_all(tmp.join("app")).unwrap();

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

        // 1. Check update-status before downloading (no local InteriorDesigner.exe!)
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
        assert!(parsed_status.can_download);
        assert!(parsed_status.can_self_update);
        assert!(parsed_status.cached_zip_path.is_none());

        // 2. Step 1: Download update (POST /api/system/update-download)
        let dl_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/system/update-download")
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(dl_resp.status(), StatusCode::OK);
        let dl_bytes = to_bytes(dl_resp.into_body(), usize::MAX).await.unwrap();
        let parsed_dl: UpdateDownloadResponse = serde_json::from_slice(&dl_bytes).unwrap();
        assert_eq!(parsed_dl.status, "downloaded");
        assert_eq!(parsed_dl.target_version, "99.0.0");
        assert!(parsed_dl.sha256_verified);
        assert!(Path::new(&parsed_dl.zip_path).is_file());
        assert_eq!(download_hits.load(Ordering::SeqCst), 1);

        // 3. Subsequent GET /api/system/update-status reports cached_zip_path: Some(...)
        let status_resp_2 = app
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
        assert_eq!(status_resp_2.status(), StatusCode::OK);
        let status_bytes_2 = to_bytes(status_resp_2.into_body(), usize::MAX)
            .await
            .unwrap();
        let parsed_status_2: UpdateStatusResponse =
            serde_json::from_slice(&status_bytes_2).unwrap();
        assert_eq!(
            parsed_status_2.cached_zip_path.as_deref(),
            Some(parsed_dl.zip_path.as_str())
        );

        // 4. Step 2: Apply update (POST /api/system/update-apply) reuses cached zip without re-downloading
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
        assert_eq!(parsed_apply.zip_path, parsed_dl.zip_path);
        assert_eq!(download_hits.load(Ordering::SeqCst), 1);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
