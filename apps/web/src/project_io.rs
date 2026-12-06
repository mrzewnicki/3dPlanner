//! Local JSON + optional HTTP project persistence (no Bevy handles in files).

use bevy::prelude::*;
use chrono::{DateTime, Utc};
use scene::ProjectDocument;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::MainCamera;
use crate::camera::OrbitCamera;
use crate::workspace::Workspace;

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::{JsCast, JsValue};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_futures::{JsFuture, spawn_local};
#[cfg(target_arch = "wasm32")]
use web_sys::{Request, RequestInit, RequestMode, Response};

pub const LOCAL_PROJECTS_DIR: &str = "projects";
pub const AUTOSAVE_FILENAME: &str = "autosave.json";
pub const AUTOSAVE_INTERVAL_MILLIS: u64 = 500;
#[cfg(not(target_arch = "wasm32"))]
const LAST_OPEN_PATH_FILE: &str = ".last_open_path";

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
enum BrowserServerEvent {
    SaveOk { status: String, local_path: PathBuf },
    SaveErr(String),
    LoadOk { id: String, text: String },
    LoadErr(String),
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static BROWSER_SERVER_EVENTS: RefCell<Vec<BrowserServerEvent>> = RefCell::new(Vec::new());
}

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
fn push_browser_server_event(event: BrowserServerEvent) {
    BROWSER_SERVER_EVENTS.with(|events| events.borrow_mut().push(event));
}

#[cfg(target_arch = "wasm32")]
fn take_browser_server_events() -> Vec<BrowserServerEvent> {
    BROWSER_SERVER_EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
}

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
fn js_err(value: JsValue) -> String {
    value
        .as_string()
        .unwrap_or_else(|| "browser API error".to_string())
}

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
async fn fetch_text(
    method: &str,
    url: &str,
    content_type: Option<&str>,
    body: Option<JsValue>,
) -> Result<(u16, String), String> {
    let init = RequestInit::new();
    init.set_method(method);
    init.set_mode(RequestMode::Cors);
    if let Some(body) = body {
        init.set_body(&body);
    }

    let request = Request::new_with_str_and_init(url, &init).map_err(js_err)?;
    if let Some(content_type) = content_type {
        request
            .headers()
            .set("Content-Type", content_type)
            .map_err(js_err)?;
    }

    let window = web_sys::window().ok_or_else(|| "window unavailable".to_string())?;
    let response_value = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(js_err)?;
    let response: Response = response_value
        .dyn_into()
        .map_err(|_| "fetch response cast failed".to_string())?;
    let status = response.status();
    let text = JsFuture::from(response.text().map_err(js_err)?)
        .await
        .map_err(js_err)?
        .as_string()
        .unwrap_or_default();
    Ok((status, text))
}

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
async fn save_project_to_server(
    server_url: String,
    project_id: String,
    body: String,
) -> Result<String, String> {
    let put_url = format!("{server_url}/api/projects/{project_id}");
    let (status, text) = fetch_text(
        "PUT",
        &put_url,
        Some("application/json"),
        Some(JsValue::from_str(&body)),
    )
    .await?;
    if (200..300).contains(&status) {
        return Ok(format!("Saved to server ({project_id})"));
    }
    if status == 404 {
        let create_url = format!("{server_url}/api/projects");
        let (status, text) = fetch_text(
            "POST",
            &create_url,
            Some("application/json"),
            Some(JsValue::from_str(&body)),
        )
        .await?;
        if (200..300).contains(&status) {
            return Ok(format!("Created on server ({project_id})"));
        }
        return Err(format!("create failed: HTTP {status}: {text}"));
    }
    Err(format!("server HTTP {status}: {text}"))
}

#[derive(Resource)]
pub struct PersistState {
    pub status: String,
    pub last_local_path: Option<PathBuf>,
    pub server_url: String,
    pub autosave_timer: Timer,
    pub last_error: Option<String>,
    /// Local project awaiting delete confirmation in the UI.
    pub pending_delete_project: Option<PathBuf>,
    /// In-app GitHub Releases updater state.
    pub updater: crate::update_client::UpdateUiState,
    /// Cached enriched local project list (avoid re-parsing JSON every frame).
    pub local_projects_cache: Vec<LocalProjectEntry>,
    /// When true, next UI read refreshes [`Self::local_projects_cache`].
    pub local_projects_dirty: bool,
}

impl Default for PersistState {
    fn default() -> Self {
        let server_url = std::env::var("INTERIOR_API_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:8080".to_string());
        Self {
            status: crate::i18n::t("status.ready"),
            last_local_path: None,
            server_url,
            autosave_timer: Timer::new(
                Duration::from_millis(AUTOSAVE_INTERVAL_MILLIS),
                TimerMode::Repeating,
            ),
            last_error: None,
            pending_delete_project: None,
            updater: crate::update_client::UpdateUiState::default(),
            local_projects_cache: Vec::new(),
            local_projects_dirty: true,
        }
    }
}

impl PersistState {
    pub fn invalidate_local_projects_cache(&mut self) {
        self.local_projects_dirty = true;
    }

    /// Return the cached local project list, refreshing when dirty.
    pub fn cached_local_projects(&mut self) -> &[LocalProjectEntry] {
        if self.local_projects_dirty {
            self.local_projects_cache = list_local_projects();
            self.local_projects_dirty = false;
        }
        &self.local_projects_cache
    }
}

fn projects_dir() -> PathBuf {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Ok(dir) = std::env::var("PLANNER_PROJECTS_DIR") {
            let trimmed = dir.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
    }
    PathBuf::from(LOCAL_PROJECTS_DIR)
}

fn autosave_path() -> PathBuf {
    projects_dir().join(AUTOSAVE_FILENAME)
}

#[cfg(not(target_arch = "wasm32"))]
fn last_open_marker_path() -> PathBuf {
    projects_dir().join(LAST_OPEN_PATH_FILE)
}

fn remember_last_open_path(path: &Path) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = ensure_projects_dir();
        let _ = std::fs::write(last_open_marker_path(), path.to_string_lossy().as_bytes());
    }
    #[cfg(target_arch = "wasm32")]
    {
        if let Ok(storage) = wasm_storage() {
            let _ = storage.set_item(
                "interior-designer-meta:last_open_path",
                &path.to_string_lossy(),
            );
        }
    }
}

fn read_last_open_path() -> Option<PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let raw = std::fs::read_to_string(last_open_marker_path()).ok()?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(PathBuf::from(trimmed))
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let storage = wasm_storage().ok()?;
        let raw = storage
            .get_item("interior-designer-meta:last_open_path")
            .ok()??;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(PathBuf::from(trimmed))
        }
    }
}

fn find_project_file_by_id(project_id: domain::ProjectId) -> Option<PathBuf> {
    for entry in list_local_projects() {
        if entry.is_autosave {
            continue;
        }
        if let Ok(doc) = read_json_file(&entry.path)
            && doc.project.id == project_id
        {
            return Some(entry.path);
        }
    }
    None
}

fn ensure_projects_dir() -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::create_dir_all(projects_dir()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn document_from_workspace(
    workspace: &Workspace,
    camera_focus: [f32; 3],
) -> Result<ProjectDocument, String> {
    let mut doc = workspace.to_document(camera_focus);
    doc.touch();
    doc.validate().map_err(|e| e.to_string())?;
    Ok(doc)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn write_json_file(path: &Path, doc: &ProjectDocument) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = doc.to_json_string().map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn read_json_file(path: &Path) -> Result<ProjectDocument, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    ProjectDocument::from_json_str(&text).map_err(|e| e.to_string())
}

#[cfg(target_arch = "wasm32")]
fn wasm_storage() -> Result<web_sys::Storage, String> {
    let window = web_sys::window().ok_or_else(|| "no window".to_string())?;
    window
        .local_storage()
        .map_err(|_| "localStorage blocked".to_string())?
        .ok_or_else(|| "localStorage unavailable".to_string())
}

#[cfg(target_arch = "wasm32")]
pub fn write_json_file(path: &Path, doc: &ProjectDocument) -> Result<(), String> {
    let key = format!("interior-designer:{}", path.to_string_lossy());
    let json = doc.to_json_string().map_err(|e| e.to_string())?;
    wasm_storage()?
        .set_item(&key, &json)
        .map_err(|_| "set_item failed".into())
}

#[cfg(target_arch = "wasm32")]
pub fn read_json_file(path: &Path) -> Result<ProjectDocument, String> {
    let key = format!("interior-designer:{}", path.to_string_lossy());
    let text = wasm_storage()?
        .get_item(&key)
        .map_err(|_| "get_item failed".to_string())?
        .ok_or_else(|| format!("no saved project at {key}"))?;
    ProjectDocument::from_json_str(&text).map_err(|e| e.to_string())
}

fn default_save_path(workspace: &Workspace) -> PathBuf {
    let safe_name: String = workspace
        .project
        .name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    projects_dir().join(format!("{safe_name}_{}.json", workspace.project.id))
}

/// One local saved project entry for the Project stage list.
#[derive(Clone, Debug)]
pub struct LocalProjectEntry {
    pub path: PathBuf,
    /// File name including `.json`.
    pub file_name: String,
    /// Display title (`project.name` when readable; autosave uses i18n).
    pub title: String,
    pub is_autosave: bool,
    /// From document metadata when the JSON parses; `None` on parse failure.
    pub updated_at: Option<DateTime<Utc>>,
    pub room_count: usize,
    pub furniture_count: usize,
}

fn fallback_title_from_file_name(file_name: &str) -> String {
    Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name)
        .replace('_', " ")
}

fn entry_from_path(path: PathBuf) -> LocalProjectEntry {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project.json")
        .to_string();
    let is_autosave = file_name.eq_ignore_ascii_case(AUTOSAVE_FILENAME);
    let fallback_title = if is_autosave {
        crate::i18n::t("project.autosave_title")
    } else {
        fallback_title_from_file_name(&file_name)
    };

    let mut title = fallback_title;
    let mut updated_at = None;
    let mut room_count = 0;
    let mut furniture_count = 0;

    if let Ok(doc) = read_json_file(&path) {
        if is_autosave {
            title = crate::i18n::t("project.autosave_title");
        } else {
            let name = doc.project.name.trim();
            title = if name.is_empty() {
                fallback_title_from_file_name(&file_name)
            } else {
                name.to_string()
            };
        }
        updated_at = Some(doc.project.updated_at);
        room_count = doc.rooms.len();
        furniture_count = doc.furniture.len();
    }

    LocalProjectEntry {
        path,
        file_name,
        title,
        is_autosave,
        updated_at,
        room_count,
        furniture_count,
    }
}

fn sort_local_projects(out: &mut [LocalProjectEntry]) {
    out.sort_by(|a, b| match (a.is_autosave, b.is_autosave) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        _ => match (a.updated_at, b.updated_at) {
            (Some(a_ts), Some(b_ts)) => b_ts.cmp(&a_ts).then_with(|| {
                a.title
                    .to_ascii_lowercase()
                    .cmp(&b.title.to_ascii_lowercase())
            }),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => a
                .title
                .to_ascii_lowercase()
                .cmp(&b.title.to_ascii_lowercase()),
        },
    });
}

/// Local project JSON files available to open from the Project stage.
pub fn list_local_projects() -> Vec<LocalProjectEntry> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let dir = projects_dir();
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut out: Vec<LocalProjectEntry> = entries
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.path()
                    .extension()
                    .and_then(|x| x.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            })
            .map(|e| entry_from_path(e.path()))
            .collect();
        sort_local_projects(&mut out);
        out
    }
    #[cfg(target_arch = "wasm32")]
    {
        let mut out = Vec::new();
        if let Ok(storage) = wasm_storage() {
            let len = storage.length().unwrap_or(0);
            for i in 0..len {
                if let Ok(Some(key)) = storage.key(i) {
                    if let Some(rest) = key.strip_prefix("interior-designer:") {
                        out.push(entry_from_path(PathBuf::from(rest)));
                    }
                }
            }
        }
        sort_local_projects(&mut out);
        out
    }
}

/// Delete a local project file (disk or browser storage).
pub fn delete_local_project(persist: &mut PersistState, path: &Path) {
    match (|| -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            std::fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let key = format!("interior-designer:{}", path.to_string_lossy());
            wasm_storage()?
                .remove_item(&key)
                .map_err(|_| "remove_item failed".to_string())?;
        }
        Ok(())
    })() {
        Ok(()) => {
            if persist.last_local_path.as_ref().is_some_and(|p| p == path) {
                persist.last_local_path = None;
            }
            if read_last_open_path().as_deref() == Some(path) {
                remember_last_open_path(&autosave_path());
            }
            persist.last_error = None;
            persist.status = crate::i18n::t_fmt("io.deleted", "path", path.display());
            persist.invalidate_local_projects_cache();
        }
        Err(err) => {
            persist.last_error = Some(err.clone());
            persist.status = crate::i18n::t_fmt("io.delete_failed", "err", &err);
        }
    }
}

pub fn save_local(
    workspace: &mut Workspace,
    persist: &mut PersistState,
    camera_focus: [f32; 3],
    path: Option<PathBuf>,
) {
    match (|| -> Result<PathBuf, String> {
        ensure_projects_dir()?;
        let doc = document_from_workspace(workspace, camera_focus)?;
        let path = path.unwrap_or_else(|| {
            persist
                .last_local_path
                .clone()
                .filter(|p| p != &autosave_path())
                .or_else(|| find_project_file_by_id(doc.project.id))
                .unwrap_or_else(|| default_save_path(workspace))
        });
        write_json_file(&path, &doc)?;
        if path != autosave_path() {
            let _ = write_json_file(&autosave_path(), &doc);
        }
        remember_last_open_path(&path);
        Ok(path)
    })() {
        Ok(path) => {
            workspace.mark_clean();
            persist.last_local_path = Some(path.clone());
            persist.last_error = None;
            persist.status = crate::i18n::t_fmt("io.saved_local", "path", path.display());
            persist.invalidate_local_projects_cache();
        }
        Err(err) => {
            persist.last_error = Some(err.clone());
            persist.status = crate::i18n::t_fmt("io.save_failed", "err", &err);
        }
    }
}

pub fn load_local(workspace: &mut Workspace, persist: &mut PersistState, path: Option<PathBuf>) {
    if workspace.dirty {
        autosave_if_needed(workspace, persist, [0.0, 0.0, 0.0]);
    }
    match (|| -> Result<(PathBuf, ProjectDocument), String> {
        let path = path
            .or_else(|| persist.last_local_path.clone())
            .unwrap_or_else(autosave_path);
        let doc = read_json_file(&path)?;
        Ok((path, doc))
    })() {
        Ok((path, doc)) => {
            if path != autosave_path() {
                let _ = ensure_projects_dir();
                let _ = write_json_file(&autosave_path(), &doc);
            }
            match workspace.apply_document(doc) {
                Ok(()) => {
                    persist.last_local_path = Some(path.clone());
                    remember_last_open_path(&path);
                    persist.last_error = None;
                    persist.status = crate::i18n::t_fmt("io.loaded", "path", path.display());
                    workspace.pending_camera_fit = true;
                    persist.invalidate_local_projects_cache();
                }
                Err(err) => {
                    persist.last_error = Some(err.to_string());
                    persist.status = crate::i18n::t_fmt("io.load_validation", "err", &err);
                }
            }
        }
        Err(err) => {
            persist.last_error = Some(err.clone());
            persist.status = crate::i18n::t_fmt("io.load_failed", "err", &err);
        }
    }
}

/// Crash-recovery: restore `projects/autosave.json` (and re-attach the open project file) when present.
pub fn load_autosave_on_startup(
    mut workspace: ResMut<Workspace>,
    mut persist: ResMut<PersistState>,
) {
    let autosave = autosave_path();
    if read_json_file(&autosave).is_ok() {
        load_local(&mut workspace, &mut persist, Some(autosave.clone()));
        let remembered = read_last_open_path().filter(|p| {
            p != &autosave
                && read_json_file(p)
                    .map(|d| d.project.id == workspace.project.id)
                    .unwrap_or(false)
        });
        if let Some(named_path) =
            remembered.or_else(|| find_project_file_by_id(workspace.project.id))
        {
            if let Ok(doc) = document_from_workspace(&workspace, [0.0, 0.0, 0.0]) {
                let _ = write_json_file(&named_path, &doc);
            }
            persist.last_local_path = Some(named_path.clone());
            remember_last_open_path(&named_path);
            persist.status = crate::i18n::t_fmt("io.loaded", "path", named_path.display());
        }
        return;
    }
    if let Some(remembered) = read_last_open_path()
        && read_json_file(&remembered).is_ok()
    {
        load_local(&mut workspace, &mut persist, Some(remembered));
    }
}

pub fn autosave_if_needed(
    workspace: &mut Workspace,
    persist: &mut PersistState,
    camera_focus: [f32; 3],
) {
    if !workspace.dirty {
        return;
    }
    match (|| -> Result<PathBuf, String> {
        ensure_projects_dir()?;
        let doc = document_from_workspace(workspace, camera_focus)?;
        let target_path = persist
            .last_local_path
            .clone()
            .filter(|p| p != &autosave_path())
            .or_else(|| find_project_file_by_id(doc.project.id))
            .or_else(|| persist.last_local_path.clone())
            .unwrap_or_else(autosave_path);
        write_json_file(&target_path, &doc)?;
        if target_path != autosave_path() {
            let _ = write_json_file(&autosave_path(), &doc);
        }
        remember_last_open_path(&target_path);
        Ok(target_path)
    })() {
        Ok(target_path) => {
            let wrote_new_path = persist.last_local_path.as_ref() != Some(&target_path);
            workspace.mark_clean();
            persist.last_local_path = Some(target_path.clone());
            persist.status = crate::i18n::t_fmt("io.autosaved", "path", target_path.display());
            persist.last_error = None;
            // Only refresh the list when a new file appears; metadata dates refresh on
            // explicit save/load/delete or when re-entering the Project stage.
            if wrote_new_path {
                persist.invalidate_local_projects_cache();
            }
        }
        Err(err) => {
            persist.last_error = Some(err.clone());
            persist.status = crate::i18n::t_fmt("io.autosave_failed", "err", &err);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
pub fn pick_save_path(workspace: &Workspace) -> Option<PathBuf> {
    let _ = ensure_projects_dir();
    rfd::FileDialog::new()
        .set_title("Save project")
        .add_filter("Space Designer project", &["json"])
        .set_file_name(format!("{}.json", workspace.project.name.replace(' ', "_")))
        .set_directory(projects_dir())
        .save_file()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn pick_open_path() -> Option<PathBuf> {
    let _ = ensure_projects_dir();
    rfd::FileDialog::new()
        .set_title("Open project")
        .add_filter("Space Designer project", &["json"])
        .set_directory(projects_dir())
        .pick_file()
}

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
pub fn pick_save_path(_workspace: &Workspace) -> Option<PathBuf> {
    Some(projects_dir().join("browser_project.json"))
}

#[cfg(target_arch = "wasm32")]
pub fn pick_open_path() -> Option<PathBuf> {
    Some(projects_dir().join("browser_project.json"))
}

/// POST/PUT document to the Axum API when reachable.
#[cfg(not(target_arch = "wasm32"))]
pub fn save_to_server(
    workspace: &mut Workspace,
    persist: &mut PersistState,
    camera_focus: [f32; 3],
) {
    match (|| -> Result<String, String> {
        let doc = document_from_workspace(workspace, camera_focus)?;
        let url = format!(
            "{}/api/projects/{}",
            persist.server_url.trim_end_matches('/'),
            doc.project.id
        );
        let body = doc.to_json_string().map_err(|e| e.to_string())?;

        // Try PUT update; on 404 create via POST.
        let put = ureq::put(&url)
            .set("Content-Type", "application/json")
            .send_string(&body);
        match put {
            Ok(resp) if (200..300).contains(&resp.status()) => {
                Ok(format!("Saved to server ({})", doc.project.id))
            }
            Ok(resp) if resp.status() == 404 => {
                let create_url =
                    format!("{}/api/projects", persist.server_url.trim_end_matches('/'));
                let created = ureq::post(&create_url)
                    .set("Content-Type", "application/json")
                    .send_string(&body)
                    .map_err(|e| e.to_string())?;
                if !(200..300).contains(&created.status()) {
                    return Err(format!("create failed: HTTP {}", created.status()));
                }
                Ok(format!("Created on server ({})", doc.project.id))
            }
            Ok(resp) => Err(format!("server HTTP {}", resp.status())),
            Err(ureq::Error::Status(code, resp)) => {
                let msg = resp.into_string().unwrap_or_default();
                if code == 404 {
                    let create_url =
                        format!("{}/api/projects", persist.server_url.trim_end_matches('/'));
                    let created = ureq::post(&create_url)
                        .set("Content-Type", "application/json")
                        .send_string(&body)
                        .map_err(|e| e.to_string())?;
                    if !(200..300).contains(&created.status()) {
                        return Err(format!("create failed: HTTP {}", created.status()));
                    }
                    return Ok(format!("Created on server ({})", doc.project.id));
                }
                Err(format!("server HTTP {code}: {msg}"))
            }
            Err(e) => Err(format!("server unreachable ({e}) — use local Save instead")),
        }
    })() {
        Ok(msg) => {
            workspace.mark_clean();
            // Also keep a local copy.
            let _ = ensure_projects_dir();
            if let Ok(doc) = document_from_workspace(workspace, camera_focus) {
                let path = persist
                    .last_local_path
                    .clone()
                    .filter(|p| p != &autosave_path())
                    .or_else(|| find_project_file_by_id(doc.project.id))
                    .unwrap_or_else(|| default_save_path(workspace));
                let _ = write_json_file(&path, &doc);
                if path != autosave_path() {
                    let _ = write_json_file(&autosave_path(), &doc);
                }
                remember_last_open_path(&path);
                persist.last_local_path = Some(path);
            }
            persist.last_error = None;
            persist.status = msg;
        }
        Err(err) => {
            persist.last_error = Some(err.clone());
            persist.status = crate::i18n::t_fmt("io.server_save_failed", "err", &err);
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
pub fn save_to_server(
    workspace: &mut Workspace,
    persist: &mut PersistState,
    camera_focus: [f32; 3],
) {
    let doc = match document_from_workspace(workspace, camera_focus) {
        Ok(doc) => doc,
        Err(err) => {
            persist.last_error = Some(err.clone());
            persist.status = crate::i18n::t_fmt("io.server_save_failed", "err", &err);
            return;
        }
    };
    let project_id = doc.project.id.to_string();
    let body = match doc.to_json_string() {
        Ok(body) => body,
        Err(err) => {
            let err = err.to_string();
            persist.last_error = Some(err.clone());
            persist.status = crate::i18n::t_fmt("io.server_save_failed", "err", &err);
            return;
        }
    };
    let local_path = persist
        .last_local_path
        .clone()
        .unwrap_or_else(|| default_save_path(workspace));
    persist.last_error = None;
    persist.status = crate::i18n::t_fmt("io.saving_server", "id", &project_id);
    let server_url = persist.server_url.trim_end_matches('/').to_string();
    spawn_local(async move {
        match save_project_to_server(server_url, project_id, body).await {
            Ok(status) => {
                push_browser_server_event(BrowserServerEvent::SaveOk { status, local_path })
            }
            Err(err) => push_browser_server_event(BrowserServerEvent::SaveErr(err)),
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_from_server(workspace: &mut Workspace, persist: &mut PersistState, id: &str) {
    match (|| -> Result<ProjectDocument, String> {
        let url = format!(
            "{}/api/projects/{}",
            persist.server_url.trim_end_matches('/'),
            id.trim()
        );
        let resp = ureq::get(&url).call().map_err(|e| e.to_string())?;
        let text = resp.into_string().map_err(|e| e.to_string())?;
        ProjectDocument::from_json_str(&text).map_err(|e| e.to_string())
    })() {
        Ok(doc) => match workspace.apply_document(doc) {
            Ok(()) => {
                persist.last_error = None;
                persist.status = crate::i18n::t_fmt("io.loaded_server", "id", id);
            }
            Err(err) => {
                persist.last_error = Some(err.to_string());
                persist.status = crate::i18n::t_fmt("io.server_load_validation", "err", &err);
            }
        },
        Err(err) => {
            persist.last_error = Some(err.clone());
            persist.status = crate::i18n::t_fmt("io.server_load_failed", "err", &err);
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
pub fn load_from_server(_workspace: &mut Workspace, persist: &mut PersistState, id: &str) {
    let id = id.trim().to_string();
    let url = format!(
        "{}/api/projects/{id}",
        persist.server_url.trim_end_matches('/')
    );
    persist.last_error = None;
    persist.status = crate::i18n::t_fmt("io.loading_server", "id", &id);
    spawn_local(async move {
        match fetch_text("GET", &url, None, None).await {
            Ok((status, text)) if (200..300).contains(&status) => {
                push_browser_server_event(BrowserServerEvent::LoadOk { id, text });
            }
            Ok((status, text)) => {
                push_browser_server_event(BrowserServerEvent::LoadErr(format!(
                    "Server load failed: HTTP {status}: {text}"
                )));
            }
            Err(err) => {
                push_browser_server_event(BrowserServerEvent::LoadErr(format!(
                    "Server load failed: {err}"
                )));
            }
        }
    });
}

pub fn camera_focus_array(query: &Query<&OrbitCamera, With<MainCamera>>) -> [f32; 3] {
    query
        .single()
        .map(|o| [o.focus.x, o.focus.y, o.focus.z])
        .unwrap_or([0.0, 0.0, 0.0])
}

/// Automatic save to the currently open project whenever changes occur.
pub fn autosave_system(
    time: Res<Time>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut workspace: ResMut<Workspace>,
    mut persist: ResMut<PersistState>,
    cameras: Query<&OrbitCamera, With<MainCamera>>,
) {
    #[cfg(target_arch = "wasm32")]
    for event in take_browser_server_events() {
        match event {
            BrowserServerEvent::SaveOk { status, local_path } => {
                if let Ok(doc) = document_from_workspace(&workspace, camera_focus_array(&cameras)) {
                    let _ = write_json_file(&local_path, &doc);
                    if local_path != autosave_path() {
                        let _ = write_json_file(&autosave_path(), &doc);
                    }
                    remember_last_open_path(&local_path);
                }
                workspace.mark_clean();
                persist.last_local_path = Some(local_path);
                persist.last_error = None;
                persist.status = status;
            }
            BrowserServerEvent::SaveErr(err) => {
                persist.last_error = Some(err.clone());
                persist.status = crate::i18n::t_fmt("io.server_save_failed", "err", &err);
            }
            BrowserServerEvent::LoadOk { id, text } => {
                match ProjectDocument::from_json_str(&text) {
                    Ok(doc) => match workspace.apply_document(doc) {
                        Ok(()) => {
                            persist.last_error = None;
                            persist.status = crate::i18n::t_fmt("io.loaded_server", "id", id);
                            workspace.pending_camera_fit = true;
                        }
                        Err(err) => {
                            persist.last_error = Some(err.to_string());
                            persist.status = crate::i18n::t_fmt("io.server_load_validation", "err", &err);
                        }
                    },
                    Err(err) => {
                        persist.last_error = Some(err.to_string());
                        persist.status = crate::i18n::t_fmt("io.server_load_failed", "err", &err);
                    }
                }
            }
            BrowserServerEvent::LoadErr(err) => {
                persist.last_error = Some(err.clone());
                persist.status = err;
            }
        }
    }

    crate::update_client::poll_update_events(&mut persist.updater);

    let timer_ready = persist.autosave_timer.tick(time.delta()).just_finished();
    if !workspace.dirty {
        return;
    }
    if buttons.pressed(MouseButton::Left) && !timer_ready {
        return;
    }
    let focus = camera_focus_array(&cameras);
    autosave_if_needed(&mut workspace, &mut persist, focus);
}
