//! Client state and async HTTP calls for local AI Image-to-3D generation (`/api/image3d/*`).
//!
//! Designed to compile and run identically on native desktop (`ureq` on background threads)
//! and `wasm32-unknown-unknown` (`web_sys::fetch` via `spawn_local`).

use base64::Engine;
use bevy::prelude::*;
use furniture::{FurnitureCategory, FurnitureDefinition, GeometrySpec};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

use crate::glb_assets::GeneratedGlbCache;
use crate::project_io::PersistState;
use crate::workspace::Workspace;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiModelKind {
    #[default]
    Sf3d,
    Triposr,
}

impl UiModelKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sf3d => "Stable Fast 3D (Primary PBR)",
            Self::Triposr => "TripoSR (MIT Fallback)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiScaleMode {
    #[default]
    UniformFit,
    ExactNonUniform,
    NativeRaw,
}

impl UiScaleMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::UniformFit => "Uniform fit (preserve proportions)",
            Self::ExactNonUniform => "Exact W × H × D box",
            Self::NativeRaw => "Raw normalized mesh",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct HardwareAdapterDto {
    pub name: String,
    pub vram_total_mb: u64,
    pub backend: String,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct HardwareReportDto {
    pub selected_adapter: Option<HardwareAdapterDto>,
    pub compatible: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct ModelReadinessDto {
    pub model_key: String,
    pub display_name: String,
    pub gated: bool,
    pub installed: bool,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct SubsystemStatusDto {
    pub runtime_available: bool,
    pub hardware: HardwareReportDto,
    pub u2net_ready: bool,
    pub models: Vec<ModelReadinessDto>,
    pub recommended_provider: Option<UiModelKind>,
    pub ready: bool,
    pub setup_instructions: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct GeneratedAssetMetaDto {
    pub asset_id: String,
    pub provider: UiModelKind,
    pub model_id: String,
    pub model_revision: String,
    pub dimension_status: String,
    pub natural_bounds_m: [f32; 3],
    pub final_dimensions_m: [f32; 3],
    pub proportion_deviation: Option<f32>,
    pub vertex_count: u32,
    pub triangle_count: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Image3dJobDto {
    pub job_id: String,
    pub stage: String,
    pub progress: f32,
    pub message: String,
    #[serde(default)]
    pub error_message: Option<String>,
    #[serde(default)]
    pub asset_metadata: Option<GeneratedAssetMetaDto>,
    #[serde(default)]
    pub preview_definition: Option<FurnitureDefinition>,
}

#[derive(Debug, Clone, Deserialize)]
struct ApproveRespDto {
    definition: FurnitureDefinition,
    metadata: Option<GeneratedAssetMetaDto>,
}

#[allow(dead_code)]
enum ClientEvent {
    StatusLoaded(Result<SubsystemStatusDto, String>),
    PhotoPicked {
        filename: String,
        bytes: Vec<u8>,
    },
    JobUpdated(Result<Image3dJobDto, String>),
    Approved {
        result: Result<ApproveRespDto, String>,
        place_in_room: bool,
    },
    LibraryLoaded(Vec<FurnitureDefinition>),
}

#[derive(Resource)]
pub struct Image3dUiState {
    pub subsystem: Option<SubsystemStatusDto>,
    pub status_checked_once: bool,
    pub library_synced_once: bool,
    pub install_model_choice: UiModelKind,
    /// Ephemeral token input; cleared from RAM immediately when `Install` is clicked.
    pub ephemeral_hf_token: String,
    pub offline_bundle_path: String,
    pub install_in_flight: bool,

    // Input selection
    pub selected_photo_name: Option<String>,
    pub selected_photo_bytes: Option<Vec<u8>>,
    pub product_image_candidates: Vec<String>,
    pub selected_product_image_idx: usize,
    pub use_product_image: bool,

    // Generation settings
    pub item_name: String,
    pub category: FurnitureCategory,
    pub use_target_dimensions: bool,
    pub target_w: f32,
    pub target_h: f32,
    pub target_d: f32,
    pub provider: UiModelKind,
    pub scale_mode: UiScaleMode,
    pub texture_resolution: u32,
    pub remove_background: bool,
    pub foreground_ratio: f32,
    pub remesh_option: String,
    pub mc_resolution: u32,

    // Active job & 3D preview before library approval
    pub active_job_id: Option<String>,
    pub job_stage: String,
    pub job_progress: f32,
    pub status_message: String,
    pub status_is_error: bool,
    pub poll_accum: f32,
    pub poll_in_flight: bool,
    pub approve_in_flight: bool,

    pub completed_job_id: Option<String>,
    pub completed_meta: Option<GeneratedAssetMetaDto>,
    pub completed_preview_def: Option<FurnitureDefinition>,
    /// Dedicated turntable preview dialog (RTT), opened when a mesh is ready.
    pub preview_dialog_open: bool,
    pub preview_turntable: bool,
    pub preview_yaw: f32,

    events: Arc<Mutex<Vec<ClientEvent>>>,
}

impl Default for Image3dUiState {
    fn default() -> Self {
        Self {
            subsystem: None,
            status_checked_once: false,
            library_synced_once: false,
            install_model_choice: UiModelKind::Sf3d,
            ephemeral_hf_token: String::new(),
            offline_bundle_path: String::new(),
            install_in_flight: false,
            selected_photo_name: None,
            selected_photo_bytes: None,
            product_image_candidates: Vec::new(),
            selected_product_image_idx: 0,
            use_product_image: false,
            item_name: "Generated Chair".into(),
            category: FurnitureCategory::Seating,
            use_target_dimensions: true,
            target_w: 0.80,
            target_h: 0.82,
            target_d: 0.80,
            provider: UiModelKind::Sf3d,
            scale_mode: UiScaleMode::UniformFit,
            texture_resolution: 1024,
            remove_background: true,
            foreground_ratio: 0.85,
            remesh_option: "none".into(),
            mc_resolution: 256,
            active_job_id: None,
            job_stage: String::new(),
            job_progress: 0.0,
            status_message: "Select a furniture photo or product image to generate a 3D model."
                .into(),
            status_is_error: false,
            poll_accum: 0.0,
            poll_in_flight: false,
            approve_in_flight: false,
            completed_job_id: None,
            completed_meta: None,
            completed_preview_def: None,
            preview_dialog_open: false,
            preview_turntable: true,
            preview_yaw: 0.0,
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl Image3dUiState {
    pub fn is_busy(&self) -> bool {
        self.active_job_id.is_some() || self.install_in_flight || self.approve_in_flight
    }

    pub fn discard_preview(&mut self) {
        self.completed_job_id = None;
        self.completed_meta = None;
        self.completed_preview_def = None;
        self.preview_dialog_open = false;
        self.status_message = "Discarded unapproved 3D preview.".into();
        self.status_is_error = false;
    }
}

pub fn refresh_image3d_status(persist: &PersistState, state: &mut Image3dUiState) {
    let url = format!(
        "{}/api/image3d/status",
        persist.server_url.trim_end_matches('/')
    );
    let events = Arc::clone(&state.events);
    spawn_json_request("GET", url, None, move |res| {
        let parsed = res.and_then(|txt| {
            serde_json::from_str::<SubsystemStatusDto>(&txt)
                .map_err(|e| format!("status parse error: {e}"))
        });
        if let Ok(mut g) = events.lock() {
            g.push(ClientEvent::StatusLoaded(parsed));
        }
    });
}

pub fn sync_server_furniture_library(persist: &PersistState, state: &mut Image3dUiState) {
    let url = format!(
        "{}/api/furniture/library",
        persist.server_url.trim_end_matches('/')
    );
    let events = Arc::clone(&state.events);
    spawn_json_request("GET", url, None, move |res| {
        if let Ok(txt) = res
            && let Ok(defs) = serde_json::from_str::<Vec<FurnitureDefinition>>(&txt)
            && let Ok(mut g) = events.lock()
        {
            g.push(ClientEvent::LibraryLoaded(defs));
        }
    });
}

/// Persistently remove a user-approved catalog item from the server furniture library.
pub fn delete_server_furniture_library_item(persist: &PersistState, def_id: &str) {
    let url = format!(
        "{}/api/furniture/library/{}",
        persist.server_url.trim_end_matches('/'),
        urlencoding_path_segment(def_id)
    );
    spawn_json_request("DELETE", url, None, move |_res| {
        // Local catalog is already updated; server delete is best-effort/idempotent.
    });
}

fn urlencoding_path_segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push(char::from(b"0123456789ABCDEF"[(b >> 4) as usize]));
                out.push(char::from(b"0123456789ABCDEF"[(b & 0xf) as usize]));
            }
        }
    }
    out
}

pub fn trigger_model_install(persist: &PersistState, state: &mut Image3dUiState) {
    let url = format!(
        "{}/api/image3d/models/install",
        persist.server_url.trim_end_matches('/')
    );
    // Move token out of UI state immediately so it never lingers in memory.
    let token = std::mem::take(&mut state.ephemeral_hf_token);
    let bundle = state.offline_bundle_path.trim().to_string();
    let body = serde_json::json!({
        "model": state.install_model_choice,
        "hf_token": if token.trim().is_empty() { serde_json::Value::Null } else { serde_json::Value::String(token) },
        "offline_bundle_path": if bundle.is_empty() { serde_json::Value::Null } else { serde_json::Value::String(bundle) },
    })
    .to_string();

    state.install_in_flight = true;
    state.status_is_error = false;
    state.status_message = format!(
        "Installing/verifying {} weights…",
        state.install_model_choice.label()
    );

    let events = Arc::clone(&state.events);
    spawn_json_request("POST", url, Some(body), move |res| {
        let parsed = res.and_then(|txt| {
            serde_json::from_str::<SubsystemStatusDto>(&txt)
                .map_err(|e| format!("install parse error: {e}"))
        });
        if let Ok(mut g) = events.lock() {
            g.push(ClientEvent::StatusLoaded(parsed));
        }
    });
}

pub fn pick_furniture_photo(state: &mut Image3dUiState) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Furniture Images", &["png", "jpg", "jpeg", "webp"])
            .pick_file()
        {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let fname = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("photo.png")
                        .to_string();
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                        && (state.item_name == "Generated Chair"
                            || state.item_name.trim().is_empty())
                    {
                        state.item_name = stem.replace(['_', '-'], " ");
                    }
                    state.selected_photo_name = Some(fname);
                    state.selected_photo_bytes = Some(bytes);
                    state.use_product_image = false;
                    state.status_is_error = false;
                    state.status_message =
                        "Photo selected — configure dimensions & click Generate 3D Model.".into();
                }
                Err(e) => {
                    state.status_is_error = true;
                    state.status_message = format!("Failed reading photo: {e}");
                }
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::{JsCast, closure::Closure};
        let events = Arc::clone(&state.events);
        let Some(win) = web_sys::window() else { return };
        let Some(doc) = win.document() else { return };
        let Ok(el) = doc.create_element("input") else {
            return;
        };
        let Ok(input) = el.dyn_into::<web_sys::HtmlInputElement>() else {
            return;
        };
        input.set_type("file");
        input.set_accept("image/png,image/jpeg,image/webp");
        let input_clone = input.clone();
        let onchange = Closure::once(move |_ev: web_sys::Event| {
            let Some(files) = input_clone.files() else {
                return;
            };
            let Some(file) = files.get(0) else { return };
            let filename = file.name();
            let Ok(reader) = web_sys::FileReader::new() else {
                return;
            };
            let reader_c = reader.clone();
            let onload = Closure::once(move |_e: web_sys::Event| {
                if let Ok(res) = reader_c.result() {
                    let bytes = js_sys::Uint8Array::new(&res).to_vec();
                    if let Ok(mut g) = events.lock() {
                        g.push(ClientEvent::PhotoPicked { filename, bytes });
                    }
                }
            });
            reader.set_onload(Some(onload.as_ref().unchecked_ref()));
            onload.forget();
            let _ = reader.read_as_array_buffer(&file);
        });
        input.set_onchange(Some(onchange.as_ref().unchecked_ref()));
        onchange.forget();
        input.click();
    }
}

pub fn start_local_3d_generation(
    persist: &PersistState,
    product_url: &str,
    brand: &str,
    description: &str,
    state: &mut Image3dUiState,
) {
    let image_b64 = if !state.use_product_image {
        state
            .selected_photo_bytes
            .as_ref()
            .map(|b| base64::engine::general_purpose::STANDARD.encode(b))
    } else {
        None
    };

    let selected_url = if state.use_product_image {
        state
            .product_image_candidates
            .get(state.selected_product_image_idx)
            .cloned()
    } else {
        None
    };

    if image_b64.is_none() && selected_url.is_none() {
        state.status_is_error = true;
        state.status_message =
            "Choose a local furniture photo or select an extracted product image first.".into();
        return;
    }

    let dims = if state.use_target_dimensions {
        Some([state.target_w, state.target_h, state.target_d])
    } else {
        None
    };

    let payload = serde_json::json!({
        "name": state.item_name,
        "category": state.category,
        "image_base64": image_b64,
        "selected_image_url": selected_url,
        "product_url": if product_url.trim().is_empty() || !state.use_product_image {
            serde_json::Value::Null
        } else {
            serde_json::Value::String(product_url.trim().to_string())
        },
        "dimensions_m": dims,
        "brand": if brand.trim().is_empty() { serde_json::Value::Null } else { serde_json::Value::String(brand.trim().to_string()) },
        "description": if description.trim().is_empty() { serde_json::Value::Null } else { serde_json::Value::String(description.trim().to_string()) },
        "settings": {
            "provider": state.provider,
            "scale_mode": state.scale_mode,
            "texture_resolution": state.texture_resolution,
            "remove_background": state.remove_background,
            "foreground_ratio": state.foreground_ratio,
            "remesh_option": state.remesh_option,
            "mc_resolution": state.mc_resolution
        }
    })
    .to_string();

    state.completed_job_id = None;
    state.completed_meta = None;
    state.completed_preview_def = None;
    state.status_is_error = false;
    state.job_progress = 0.02;
    state.job_stage = "submitting".into();
    state.status_message = "Submitting local 3D generation job…".into();

    let url = format!(
        "{}/api/image3d/generate",
        persist.server_url.trim_end_matches('/')
    );
    let events = Arc::clone(&state.events);
    spawn_json_request("POST", url, Some(payload), move |res| {
        let parsed = res.and_then(|txt| {
            serde_json::from_str::<Image3dJobDto>(&txt).map_err(|e| format!("job parse error: {e}"))
        });
        if let Ok(mut g) = events.lock() {
            g.push(ClientEvent::JobUpdated(parsed));
        }
    });
}

pub fn cancel_local_3d_job(persist: &PersistState, state: &mut Image3dUiState) {
    let Some(job_id) = state.active_job_id.clone() else {
        return;
    };
    let url = format!(
        "{}/api/image3d/jobs/{job_id}/cancel",
        persist.server_url.trim_end_matches('/')
    );
    let events = Arc::clone(&state.events);
    spawn_json_request("POST", url, Some("{}".into()), move |res| {
        let parsed = res.and_then(|txt| {
            serde_json::from_str::<Image3dJobDto>(&txt)
                .map_err(|e| format!("cancel parse error: {e}"))
        });
        if let Ok(mut g) = events.lock() {
            g.push(ClientEvent::JobUpdated(parsed));
        }
    });
}

pub fn approve_preview_to_library(
    persist: &PersistState,
    state: &mut Image3dUiState,
    place_in_room: bool,
) {
    let Some(job_id) = state.completed_job_id.clone() else {
        return;
    };
    let dims = if state.use_target_dimensions {
        Some([state.target_w, state.target_h, state.target_d])
    } else {
        None
    };
    let body = serde_json::json!({
        "name": state.item_name,
        "category": state.category,
        "dimensions_m": dims,
        "scale_mode": state.scale_mode,
    })
    .to_string();

    state.approve_in_flight = true;
    state.status_is_error = false;
    state.status_message = "Approving & normalizing 3D asset into Furniture Library…".into();

    let url = format!(
        "{}/api/image3d/jobs/{job_id}/approve",
        persist.server_url.trim_end_matches('/')
    );
    let events = Arc::clone(&state.events);
    spawn_json_request("POST", url, Some(body), move |res| {
        let parsed = res.and_then(|txt| {
            serde_json::from_str::<ApproveRespDto>(&txt)
                .map_err(|e| format!("approve parse error: {e}"))
        });
        if let Ok(mut g) = events.lock() {
            g.push(ClientEvent::Approved {
                result: parsed,
                place_in_room,
            });
        }
    });
}

/// Bevy `Update` system polling `/api/image3d/jobs/{id}`, advancing turntable preview, and applying events.
pub fn poll_image3d_system(
    time: Res<Time>,
    persist: Res<PersistState>,
    mut state: ResMut<Image3dUiState>,
    mut workspace: ResMut<Workspace>,
    mut glb_cache: ResMut<GeneratedGlbCache>,
) {
    if !state.library_synced_once {
        state.library_synced_once = true;
        sync_server_furniture_library(&persist, &mut state);
    }

    if state.preview_dialog_open
        && state.preview_turntable
        && state.completed_preview_def.is_some()
    {
        state.preview_yaw = (state.preview_yaw + time.delta_secs() * 0.65) % std::f32::consts::TAU;
    }

    let drained: Vec<ClientEvent> = state
        .events
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default();

    for ev in drained {
        match ev {
            ClientEvent::StatusLoaded(res) => {
                state.install_in_flight = false;
                match res {
                    Ok(st) => {
                        if let Some(rec) = st.recommended_provider {
                            state.provider = rec;
                        }
                        if let Some(note) = &st.setup_instructions
                            && !st.ready
                        {
                            state.status_message = note.clone();
                        }
                        state.subsystem = Some(st);
                    }
                    Err(err) => {
                        state.status_is_error = true;
                        state.status_message = err;
                    }
                }
            }
            ClientEvent::PhotoPicked { filename, bytes } => {
                state.selected_photo_name = Some(filename);
                state.selected_photo_bytes = Some(bytes);
                state.use_product_image = false;
                state.status_is_error = false;
                state.status_message =
                    "Photo loaded — configure dimensions & click Generate 3D Model.".into();
            }
            ClientEvent::JobUpdated(res) => {
                state.poll_in_flight = false;
                match res {
                    Ok(job) => {
                        state.job_stage = job.stage.clone();
                        state.job_progress = job.progress;
                        state.status_message = job.message.clone();
                        match job.stage.as_str() {
                            "completed" => {
                                state.active_job_id = None;
                                state.status_is_error = false;
                                state.completed_job_id = Some(job.job_id);
                                if let Some(def) = &job.preview_definition {
                                    state.item_name = def.name.clone();
                                    state.category = def.category;
                                    if let GeometrySpec::ImportedModel { path, .. } = &def.geometry
                                    {
                                        glb_cache.invalidate(path);
                                        glb_cache.ensure_requested(path, &persist.server_url);
                                    }
                                }
                                state.completed_meta = job.asset_metadata;
                                state.completed_preview_def = job.preview_definition;
                                state.preview_dialog_open =
                                    state.completed_preview_def.is_some();
                                state.preview_yaw = 0.0;
                                workspace.mark_furniture_mesh_dirty();
                            }
                            "failed" => {
                                state.active_job_id = None;
                                state.status_is_error = true;
                                if let Some(em) = job.error_message {
                                    state.status_message = em;
                                }
                            }
                            "cancelled" => {
                                state.active_job_id = None;
                                state.status_is_error = false;
                            }
                            _ => {
                                state.active_job_id = Some(job.job_id);
                            }
                        }
                    }
                    Err(err) => {
                        state.active_job_id = None;
                        state.status_is_error = true;
                        state.status_message = err;
                    }
                }
            }
            ClientEvent::Approved {
                result,
                place_in_room,
            } => {
                state.approve_in_flight = false;
                match result {
                    Ok(approved) => {
                        if let GeometrySpec::ImportedModel { path, .. } =
                            &approved.definition.geometry
                        {
                            glb_cache.invalidate(path);
                            glb_cache.ensure_requested(path, &persist.server_url);
                        }
                        let def_name = approved.definition.name.clone();
                        if place_in_room {
                            let _ = workspace.place_catalog_definition(approved.definition);
                            state.status_message =
                                format!("Approved `{def_name}` to library and placed in room.");
                        } else {
                            workspace.upsert_catalog_definition(approved.definition);
                            workspace.mark_furniture_mesh_dirty();
                            state.status_message =
                                format!("Approved `{def_name}` to Furniture Library.");
                        }
                        state.status_is_error = false;
                        state.completed_job_id = None;
                        state.completed_meta = approved.metadata;
                        state.completed_preview_def = None;
                        state.preview_dialog_open = false;
                    }
                    Err(err) => {
                        state.status_is_error = true;
                        state.status_message = err;
                    }
                }
            }
            ClientEvent::LibraryLoaded(defs) => {
                let mut added = false;
                for def in defs {
                    if !workspace.catalog.iter().any(|d| d.id == def.id) {
                        workspace.catalog.push(def);
                        added = true;
                    }
                }
                if added {
                    workspace.mark_furniture_mesh_dirty();
                }
            }
        }
    }

    // Poll active generation job every 0.5s
    if let Some(job_id) = state.active_job_id.clone()
        && !state.poll_in_flight
    {
        state.poll_accum += time.delta_secs();
        if state.poll_accum >= 0.5 {
            state.poll_accum = 0.0;
            state.poll_in_flight = true;
            let url = format!(
                "{}/api/image3d/jobs/{job_id}",
                persist.server_url.trim_end_matches('/')
            );
            let events = Arc::clone(&state.events);
            spawn_json_request("GET", url, None, move |res| {
                let parsed = res.and_then(|txt| {
                    serde_json::from_str::<Image3dJobDto>(&txt)
                        .map_err(|e| format!("poll parse error: {e}"))
                });
                if let Ok(mut g) = events.lock() {
                    g.push(ClientEvent::JobUpdated(parsed));
                }
            });
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_json_request<F>(method: &'static str, url: String, body: Option<String>, done: F)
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
fn spawn_json_request<F>(method: &'static str, url: String, body: Option<String>, done: F)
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
