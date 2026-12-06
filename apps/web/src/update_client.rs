//! Client state and async HTTP calls for GitHub Releases in-app updates (`/api/system/update-*`).
//!
//! Compiles and runs on both native desktop (`ureq` on background threads) and
//! `wasm32-unknown-unknown` (`web_sys::fetch` via `spawn_local`).

use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateStatusDto {
    pub repository: String,
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    #[serde(default)]
    pub release_url: Option<String>,
    #[serde(default)]
    pub asset_name: Option<String>,
    #[serde(default)]
    pub asset_url: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub can_self_update: bool,
    #[serde(default)]
    pub can_download: bool,
    #[serde(default)]
    pub cached_zip_path: Option<String>,
    #[serde(default)]
    pub data_preserved_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateDownloadDto {
    pub status: String,
    pub target_version: String,
    pub asset_name: String,
    pub zip_path: String,
    pub sha256_verified: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateApplyDto {
    pub status: String,
    pub target_version: String,
    pub asset_name: String,
    pub zip_path: String,
    pub sha256_verified: bool,
    pub message: String,
}

enum UpdateClientEvent {
    StatusChecked(Result<UpdateStatusDto, String>),
    UpdateDownloaded(Result<UpdateDownloadDto, String>),
    UpdateApplied(Result<UpdateApplyDto, String>),
}

#[derive(Clone)]
pub struct UpdateUiState {
    pub dialog_open: bool,
    pub checking: bool,
    pub downloading: bool,
    pub applying: bool,
    pub downloaded_zip_path: Option<String>,
    pub repo_override: String,
    pub last_status: Option<UpdateStatusDto>,
    pub status_message: String,
    pub status_is_error: bool,
    events: Arc<Mutex<Vec<UpdateClientEvent>>>,
}

impl Default for UpdateUiState {
    fn default() -> Self {
        let repo = std::env::var("PLANNER_UPDATE_REPO")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "mrzewnicki/3dPlanner".to_string());
        Self {
            dialog_open: false,
            checking: false,
            downloading: false,
            applying: false,
            downloaded_zip_path: None,
            repo_override: repo,
            last_status: None,
            status_message: crate::i18n::t("update.click_check"),
            status_is_error: false,
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

pub fn check_for_updates(server_url: &str, state: &mut UpdateUiState) {
    if state.checking || state.downloading || state.applying {
        return;
    }
    state.checking = true;
    state.status_is_error = false;
    state.status_message = crate::i18n::t("update.checking");

    let repo = state.repo_override.trim().to_string();
    let url = if repo.is_empty() {
        format!(
            "{}/api/system/update-status",
            server_url.trim_end_matches('/')
        )
    } else {
        format!(
            "{}/api/system/update-status?repo={repo}",
            server_url.trim_end_matches('/')
        )
    };

    let events = Arc::clone(&state.events);
    spawn_update_request("GET", url, None, move |res| {
        let parsed = res.and_then(|txt| {
            serde_json::from_str::<UpdateStatusDto>(&txt)
                .map_err(|e| format!("update-status parse error: {e}"))
        });
        if let Ok(mut g) = events.lock() {
            g.push(UpdateClientEvent::StatusChecked(parsed));
        }
    });
}

pub fn download_update(server_url: &str, state: &mut UpdateUiState) {
    if state.downloading || state.applying || state.checking {
        return;
    }
    state.downloading = true;
    state.status_is_error = false;
    state.status_message = crate::i18n::t("update.downloading");

    let url = format!(
        "{}/api/system/update-download",
        server_url.trim_end_matches('/')
    );
    let repo = state.repo_override.trim();
    let body = serde_json::json!({
        "repo": if repo.is_empty() { serde_json::Value::Null } else { serde_json::Value::String(repo.to_string()) }
    })
    .to_string();

    let events = Arc::clone(&state.events);
    spawn_update_request("POST", url, Some(body), move |res| {
        let parsed = res.and_then(|txt| {
            serde_json::from_str::<UpdateDownloadDto>(&txt)
                .map_err(|e| format!("update-download parse error: {e}"))
        });
        if let Ok(mut g) = events.lock() {
            g.push(UpdateClientEvent::UpdateDownloaded(parsed));
        }
    });
}

pub fn apply_update(server_url: &str, state: &mut UpdateUiState) {
    if state.applying || state.checking || state.downloading {
        return;
    }
    state.applying = true;
    state.status_is_error = false;
    state.status_message = crate::i18n::t("update.installing");

    let url = format!(
        "{}/api/system/update-apply",
        server_url.trim_end_matches('/')
    );
    let repo = state.repo_override.trim();
    let body = serde_json::json!({
        "repo": if repo.is_empty() { serde_json::Value::Null } else { serde_json::Value::String(repo.to_string()) }
    })
    .to_string();

    let events = Arc::clone(&state.events);
    spawn_update_request("POST", url, Some(body), move |res| {
        let parsed = res.and_then(|txt| {
            serde_json::from_str::<UpdateApplyDto>(&txt)
                .map_err(|e| format!("update-apply parse error: {e}"))
        });
        if let Ok(mut g) = events.lock() {
            g.push(UpdateClientEvent::UpdateApplied(parsed));
        }
    });
}

pub fn poll_update_events(state: &mut UpdateUiState) {
    let drained: Vec<UpdateClientEvent> = state
        .events
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default();

    for ev in drained {
        match ev {
            UpdateClientEvent::StatusChecked(res) => {
                state.checking = false;
                match res {
                    Ok(st) => {
                        state.status_is_error = false;
                        state.downloaded_zip_path = st.cached_zip_path.clone();
                        if st.update_available {
                            state.status_message = crate::i18n::t_args(
                                "update.available",
                                &[
                                    ("latest", &st.latest_version),
                                    ("current", &st.current_version),
                                ],
                            );
                        } else {
                            state.status_message = crate::i18n::t_fmt(
                                "update.up_to_date",
                                "version",
                                &st.current_version,
                            );
                        }
                        state.last_status = Some(st);
                    }
                    Err(err) => {
                        state.status_is_error = true;
                        state.status_message = err;
                    }
                }
            }
            UpdateClientEvent::UpdateDownloaded(res) => {
                state.downloading = false;
                match res {
                    Ok(dto) => {
                        state.status_is_error = false;
                        state.downloaded_zip_path = Some(dto.zip_path.clone());
                        state.status_message =
                            crate::i18n::t_fmt("update.downloaded", "path", &dto.zip_path);
                    }
                    Err(err) => {
                        state.status_is_error = true;
                        state.status_message = err;
                    }
                }
            }
            UpdateClientEvent::UpdateApplied(res) => {
                state.applying = false;
                match res {
                    Ok(applied) => {
                        state.status_is_error = false;
                        state.status_message = applied.message;
                    }
                    Err(err) => {
                        state.status_is_error = true;
                        state.status_message = err;
                    }
                }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_update_request<F>(method: &'static str, url: String, body: Option<String>, done: F)
where
    F: FnOnce(Result<String, String>) + Send + 'static,
{
    std::thread::spawn(move || {
        let req = match method {
            "POST" => ureq::post(&url).set("Content-Type", "application/json"),
            _ => ureq::get(&url),
        };
        let resp = if let Some(b) = body {
            req.send_string(&b)
        } else {
            req.call()
        };
        let result = match resp {
            Ok(r) => r.into_string().map_err(|e| e.to_string()),
            Err(ureq::Error::Status(code, r)) => {
                let raw = r.into_string().unwrap_or_default();
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
                    && let Some(msg) = val.get("message").and_then(|m| m.as_str())
                {
                    Err(msg.to_string())
                } else {
                    Err(format!("HTTP {code}: {raw}"))
                }
            }
            Err(e) => Err(format!("Server unreachable: {e}")),
        };
        done(result);
    });
}

#[cfg(target_arch = "wasm32")]
fn spawn_update_request<F>(method: &'static str, url: String, body: Option<String>, done: F)
where
    F: FnOnce(Result<String, String>) + Send + 'static,
{
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::{JsFuture, spawn_local};
    use web_sys::{Request, RequestInit, RequestMode, Response};

    spawn_local(async move {
        let result: Result<String, String> = async {
            let init = RequestInit::new();
            init.set_method(method);
            init.set_mode(RequestMode::Cors);
            if let Some(b) = &body {
                init.set_body(&JsValue::from_str(b));
            }
            let req = Request::new_with_str_and_init(&url, &init).map_err(|e| format!("{e:?}"))?;
            if body.is_some() {
                req.headers()
                    .set("Content-Type", "application/json")
                    .map_err(|e| format!("{e:?}"))?;
            }
            let win = web_sys::window().ok_or_else(|| "no window".to_string())?;
            let resp_val = JsFuture::from(win.fetch_with_request(&req))
                .await
                .map_err(|e| format!("{e:?}"))?;
            let resp: Response = resp_val
                .dyn_into()
                .map_err(|_| "Response cast failed".to_string())?;
            let status = resp.status();
            let text = JsFuture::from(resp.text().map_err(|e| format!("{e:?}"))?)
                .await
                .map_err(|e| format!("{e:?}"))?
                .as_string()
                .unwrap_or_default();
            if (200..300).contains(&status) {
                Ok(text)
            } else if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text)
                && let Some(msg) = val.get("message").and_then(|m| m.as_str())
            {
                Err(msg.to_string())
            } else {
                Err(format!("HTTP {status}: {text}"))
            }
        }
        .await;
        done(result);
    });
}
