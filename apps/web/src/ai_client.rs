//! Native client helpers for Phase 6 AI endpoints (no API keys in the client).

use bevy::prelude::Resource;
use domain::{Opening, OpeningKind, ProjectId, Room, WallSide};
use furniture::{ComplexityLevel, CompositeRecipe, FurnitureCategory, FurnitureDefinition};
use serde::Deserialize;
use std::path::Path;

use crate::project_io::PersistState;
#[cfg(target_arch = "wasm32")]
use crate::project_io::document_from_workspace;
use crate::workflow::WorkflowState;
use crate::workspace::{PlanSolidGeometry, Workspace};
use floorplan::PlanSolidWall;
use geometry::OpeningSpan;
use glam::Vec2;

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;
#[cfg(target_arch = "wasm32")]
use std::rc::Rc;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_futures::{JsFuture, spawn_local};
#[cfg(target_arch = "wasm32")]
use web_sys::{FormData, HtmlInputElement, Request, RequestInit, RequestMode, Response};

#[derive(Debug, Clone, Resource)]
pub struct AiUiState {
    pub status_line: String,
    /// True when the last status is an error / failure (for UI coloring).
    pub status_is_error: bool,
    /// In-flight network / job activity (disables duplicate clicks).
    pub busy: bool,
    pub provider: String,
    pub floor_plan_id: Option<String>,
    /// Original filename of the last uploaded floor-plan image (UI list).
    pub floor_plan_filename: Option<String>,
    pub floor_job_id: Option<String>,
    pub furniture_job_id: Option<String>,
    pub last_proposal_summary: String,
    /// Last completed floor-plan proposal waiting to be mapped into the 3D scene.
    pub pending_floor_proposal: Option<FloorProposalDto>,
    pub last_furniture_name: String,
    /// Manual fallback fields
    pub manual_name: String,
    pub manual_category: FurnitureCategory,
    pub manual_w: f32,
    pub manual_h: f32,
    pub manual_d: f32,
    pub manual_brand: String,
    pub manual_description: String,
    /// Product URL import (Phase 7).
    pub product_url: String,
    pub imported_image_urls: Vec<String>,
    pub last_import_warnings: String,
    pub pending_definition: Option<FurnitureDefinition>,
    pub poll_timer: f32,
    #[allow(dead_code)]
    pub floor_poll_in_flight: bool,
    #[allow(dead_code)]
    pub furniture_poll_in_flight: bool,
    /// Furnish AI / import dialog visibility.
    pub ai_dialog_open: bool,
    /// AI / import wizard step: 0 = Source & GPT, 1 = Local mesh, 2 = Preview.
    pub ai_import_step: u8,
    /// When true, UI should copy manual/GPT fields into image3d once.
    pub needs_image3d_handoff: bool,
    /// Photo last sent to GPT furniture analyze — reused as Local 3D input.
    pub gpt_reference_photo_name: Option<String>,
    pub gpt_reference_photo_bytes: Option<Vec<u8>>,
}

impl AiUiState {
    pub fn new() -> Self {
        Self {
            status_line: "Upload a floor-plan image to begin".into(),
            status_is_error: false,
            busy: false,
            provider: String::new(),
            floor_plan_id: None,
            floor_plan_filename: None,
            floor_job_id: None,
            furniture_job_id: None,
            last_proposal_summary: String::new(),
            pending_floor_proposal: None,
            last_furniture_name: String::new(),
            manual_name: "Custom piece".into(),
            manual_category: FurnitureCategory::Seating,
            manual_w: 0.8,
            manual_h: 0.8,
            manual_d: 0.8,
            manual_brand: String::new(),
            manual_description: String::new(),
            product_url: String::new(),
            imported_image_urls: Vec::new(),
            last_import_warnings: String::new(),
            pending_definition: None,
            poll_timer: 0.0,
            floor_poll_in_flight: false,
            furniture_poll_in_flight: false,
            ai_dialog_open: false,
            ai_import_step: 0,
            needs_image3d_handoff: false,
            gpt_reference_photo_name: None,
            gpt_reference_photo_bytes: None,
        }
    }

    pub fn set_ok(&mut self, msg: impl Into<String>) {
        self.status_line = msg.into();
        self.status_is_error = false;
        self.busy = false;
    }

    pub fn set_err(&mut self, msg: impl Into<String>) {
        self.status_line = msg.into();
        self.status_is_error = true;
        self.busy = false;
    }

    pub fn set_busy(&mut self, msg: impl Into<String>) {
        self.status_line = msg.into();
        self.status_is_error = false;
        self.busy = true;
    }
}

fn empty_product_meta() -> (Option<String>, Option<String>, Option<String>, Vec<String>) {
    (None, None, None, Vec::new())
}

#[derive(Debug, Deserialize)]
struct UploadDto {
    id: String,
}

#[derive(Debug, Deserialize)]
struct AnalyzeStartedDto {
    job_id: String,
    #[serde(default)]
    #[allow(dead_code)]
    floor_plan_id: Option<String>,
    provider: String,
}

#[derive(Debug, Deserialize)]
struct JobStatusDto {
    state: String,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    floor_plan_result: Option<FloorProposalDto>,
    #[serde(default)]
    furniture_result: Option<FurnitureResultDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FloorProposalDto {
    pub source: String,
    pub summary: String,
    pub rooms: Vec<ProposedRoomDto>,
    #[serde(default)]
    pub geometry: Option<PlanGeometryDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlanGeometryDto {
    #[serde(default)]
    pub walls: Vec<ProposedWallSolidDto>,
    #[serde(default)]
    pub openings: Vec<ProposedGeomOpeningDto>,
    #[serde(default)]
    #[allow(dead_code)]
    pub volumes: Vec<ProposedVolumeDto>,
    #[serde(default)]
    pub slabs: Vec<ProposedSlabDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProposedWallSolidDto {
    pub id: String,
    pub start: [f32; 2],
    pub end: [f32; 2],
    #[serde(default = "default_thickness")]
    pub thickness: f32,
    #[serde(default = "default_height")]
    pub height: f32,
}

fn default_thickness() -> f32 {
    0.15
}
fn default_height() -> f32 {
    2.5
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProposedGeomOpeningDto {
    pub wall_id: String,
    #[allow(dead_code)]
    pub kind: OpeningKind,
    pub offset: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub sill_height: Option<f32>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct ProposedVolumeDto {
    #[serde(default)]
    pub room: Option<String>,
    pub aabb: ProposedAabbDto,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct ProposedAabbDto {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProposedSlabDto {
    #[serde(default)]
    #[allow(dead_code)]
    pub room: Option<String>,
    pub polygon: Vec<[f32; 2]>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProposedRoomDto {
    pub name: String,
    pub width: f32,
    pub depth: f32,
    pub height: f32,
    #[serde(default)]
    pub origin_x: f32,
    #[serde(default)]
    pub origin_z: f32,
    #[serde(default)]
    pub openings: Vec<ProposedOpeningDto>,
    #[serde(default)]
    pub footprint: Vec<[f32; 2]>,
    #[serde(default)]
    #[allow(dead_code)]
    pub solid: Option<ProposedAabbDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProposedOpeningDto {
    pub kind: OpeningKind,
    pub wall: WallSide,
    pub offset: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub sill_height: Option<f32>,
}

/// AI proposals use south-west corners; domain rooms store footprint centers.
fn sw_corner_to_center(origin_x: f32, origin_z: f32, width: f32, depth: f32) -> (f32, f32) {
    (origin_x + width * 0.5, origin_z + depth * 0.5)
}

fn proposal_rooms_to_domain(project_id: ProjectId, proposal: &FloorProposalDto) -> Vec<Room> {
    proposal
        .rooms
        .iter()
        .map(|p| {
            let (cx, cz) = sw_corner_to_center(p.origin_x, p.origin_z, p.width, p.depth);
            let mut room = Room::new(project_id, p.name.clone()).with_origin(cx, cz);
            let _ = room.set_dimensions(p.width, p.depth, p.height);
            for o in &p.openings {
                let opening = match o.kind {
                    OpeningKind::Door => Opening::door(o.wall, o.offset, o.width, o.height),
                    OpeningKind::Window => Opening::window(
                        o.wall,
                        o.offset,
                        o.width,
                        o.height,
                        o.sill_height.unwrap_or(0.9),
                    ),
                };
                let _ = room.add_opening(opening);
            }
            room
        })
        .collect()
}

fn proposal_geometry_to_solids(proposal: &FloorProposalDto) -> Option<PlanSolidGeometry> {
    let geom = proposal.geometry.as_ref()?;
    if geom.walls.is_empty() && geom.slabs.is_empty() {
        return None;
    }
    let walls = geom
        .walls
        .iter()
        .map(|w| {
            let openings = geom
                .openings
                .iter()
                .filter(|o| o.wall_id == w.id)
                .map(|o| OpeningSpan {
                    along: o.offset,
                    width: o.width,
                    sill: o.sill_height.unwrap_or(0.0),
                    height: o.height,
                })
                .collect();
            PlanSolidWall {
                start: Vec2::new(w.start[0], w.start[1]),
                end: Vec2::new(w.end[0], w.end[1]),
                thickness: w.thickness,
                height: w.height,
                openings,
            }
        })
        .collect();
    let slabs = if geom.slabs.is_empty() {
        proposal
            .rooms
            .iter()
            .map(|r| {
                if r.footprint.len() >= 3 {
                    r.footprint.iter().map(|p| Vec2::new(p[0], p[1])).collect()
                } else {
                    vec![
                        Vec2::new(r.origin_x, r.origin_z),
                        Vec2::new(r.origin_x + r.width, r.origin_z),
                        Vec2::new(r.origin_x + r.width, r.origin_z + r.depth),
                        Vec2::new(r.origin_x, r.origin_z + r.depth),
                    ]
                }
            })
            .collect()
    } else {
        geom.slabs
            .iter()
            .map(|s| s.polygon.iter().map(|p| Vec2::new(p[0], p[1])).collect())
            .collect()
    };
    Some(PlanSolidGeometry { walls, slabs })
}

#[derive(Debug, Deserialize)]
struct FurnitureResultDto {
    source: String,
    draft: FurnitureDraftDto,
}

#[derive(Debug, Deserialize)]
struct FurnitureDraftDto {
    id: String,
    name: String,
    category: FurnitureCategory,
    width: f32,
    height: f32,
    depth: f32,
    #[serde(default)]
    recipe: Option<CompositeRecipe>,
    #[serde(default)]
    color: Option<[f32; 3]>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Deserialize)]
struct ManualRespDto {
    definition: FurnitureDefinition,
}

fn api_base(persist: &PersistState) -> String {
    persist.server_url.trim_end_matches('/').to_string()
}

pub fn begin_floor_plan_upload(
    workspace: &mut Workspace,
    persist: &mut PersistState,
    ai: &mut AiUiState,
    camera_focus: [f32; 3],
) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(path) = pick_image_path() else {
            ai.set_err("No image selected");
            return;
        };
        crate::project_io::save_to_server(workspace, persist, camera_focus);
        if persist.last_error.is_some() {
            ai.set_err(format!(
                "Could not sync project to server before upload: {}",
                persist.status
            ));
            return;
        }
        let pid = workspace.project.id.to_string();
        upload_floor_plan(persist, ai, &pid, &path);
    }

    #[cfg(target_arch = "wasm32")]
    {
        let doc = match document_from_workspace(workspace, camera_focus) {
            Ok(doc) => doc,
            Err(err) => {
                ai.set_err(format!("Could not prepare project for upload: {err}"));
                return;
            }
        };
        let project_id = doc.project.id.to_string();
        let body = match doc.to_json_string() {
            Ok(body) => body,
            Err(err) => {
                ai.set_err(format!("Could not serialize project for upload: {err}"));
                return;
            }
        };
        let server_url = api_base(persist);
        ai.set_busy("Choose a floor-plan image…");
        if let Err(err) = pick_browser_image_file(move |file| {
            let server_url = server_url.clone();
            let project_id = project_id.clone();
            let body = body.clone();
            spawn_local(async move {
                if let Err(err) = ensure_project_on_server(&server_url, &project_id, body).await {
                    push_browser_ai_event(BrowserAiEvent::Error(format!(
                        "Could not sync project to server before upload: {err}"
                    )));
                    return;
                }

                let filename = file.name();
                let form = match FormData::new() {
                    Ok(form) => form,
                    Err(err) => {
                        push_browser_ai_event(BrowserAiEvent::Error(format!(
                            "Could not create upload form: {}",
                            js_err(err)
                        )));
                        return;
                    }
                };
                if let Err(err) = form.append_with_blob_and_filename("file", &file, &filename) {
                    push_browser_ai_event(BrowserAiEvent::Error(format!(
                        "Could not attach image file: {}",
                        js_err(err)
                    )));
                    return;
                }
                let url = format!("{server_url}/api/projects/{project_id}/floor-plans");
                match post_form_text(&url, &form).await {
                    Ok((status, text)) if (200..300).contains(&status) => {
                        match serde_json::from_str::<UploadDto>(&text) {
                            Ok(uploaded) => {
                                push_browser_ai_event(BrowserAiEvent::FloorPlanUploaded {
                                    id: uploaded.id,
                                    filename,
                                });
                            }
                            Err(err) => push_browser_ai_event(BrowserAiEvent::Error(format!(
                                "Upload response error: {err}"
                            ))),
                        }
                    }
                    Ok((status, text)) => push_browser_ai_event(BrowserAiEvent::Error(format!(
                        "Upload HTTP {status}: {text}"
                    ))),
                    Err(err) => push_browser_ai_event(BrowserAiEvent::Error(format!(
                        "Upload failed: {err}"
                    ))),
                }
            });
        }) {
            ai.set_err(format!("Could not open image picker: {err}"));
        }
    }
}

pub fn begin_furniture_photo_analyze(persist: &PersistState, ai: &mut AiUiState) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Some(path) = pick_image_path() {
            upload_furniture_image(persist, ai, &path);
        } else {
            ai.set_err("No image selected");
        }
    }

    #[cfg(target_arch = "wasm32")]
    {
        let server_url = api_base(persist);
        ai.set_busy("Choose a furniture photo…");
        if let Err(err) = pick_browser_image_file(move |file| {
            let server_url = server_url.clone();
            spawn_local(async move {
                let filename = file.name();
                // Keep a copy for Local 3D before uploading to GPT analyze.
                match JsFuture::from(file.array_buffer()).await {
                    Ok(buf) => {
                        let bytes = js_sys::Uint8Array::new(&buf).to_vec();
                        push_browser_ai_event(BrowserAiEvent::FurnitureReferencePhoto {
                            filename: filename.clone(),
                            bytes,
                        });
                    }
                    Err(err) => {
                        push_browser_ai_event(BrowserAiEvent::Error(format!(
                            "Could not read image bytes: {}",
                            js_err(err)
                        )));
                    }
                }
                let form = match FormData::new() {
                    Ok(form) => form,
                    Err(err) => {
                        push_browser_ai_event(BrowserAiEvent::Error(format!(
                            "Could not create upload form: {}",
                            js_err(err)
                        )));
                        return;
                    }
                };
                if let Err(err) = form.append_with_blob_and_filename("file", &file, &filename) {
                    push_browser_ai_event(BrowserAiEvent::Error(format!(
                        "Could not attach image file: {}",
                        js_err(err)
                    )));
                    return;
                }
                let url = format!("{server_url}/api/furniture/analyze");
                match post_form_text(&url, &form).await {
                    Ok((status, text)) if (200..300).contains(&status) => {
                        match serde_json::from_str::<AnalyzeStartedDto>(&text) {
                            Ok(started) => {
                                push_browser_ai_event(BrowserAiEvent::FurnitureAnalyzeStarted {
                                    job_id: started.job_id,
                                    provider: started.provider,
                                });
                            }
                            Err(err) => push_browser_ai_event(BrowserAiEvent::Error(format!(
                                "Furniture analyze parse: {err}"
                            ))),
                        }
                    }
                    Ok((status, text)) => push_browser_ai_event(BrowserAiEvent::Error(format!(
                        "Furniture analyze HTTP {status}: {text}"
                    ))),
                    Err(err) => push_browser_ai_event(BrowserAiEvent::Error(format!(
                        "Furniture analyze failed: {err}"
                    ))),
                }
            });
        }) {
            ai.set_err(format!("Could not open image picker: {err}"));
        }
    }
}

#[cfg(target_arch = "wasm32")]
enum BrowserAiEvent {
    Error(String),
    FloorPlanUploaded { id: String, filename: String },
    FloorAnalyzeStarted { job_id: String, provider: String },
    FloorJobPolled(Result<JobStatusDto, String>),
    FurnitureAnalyzeStarted { job_id: String, provider: String },
    FurnitureJobPolled(Result<JobStatusDto, String>),
    FurnitureReferencePhoto { filename: String, bytes: Vec<u8> },
    ProductImported(Result<FromUrlRespDto, String>),
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static BROWSER_AI_EVENTS: RefCell<Vec<BrowserAiEvent>> = RefCell::new(Vec::new());
}

#[cfg(target_arch = "wasm32")]
fn push_browser_ai_event(event: BrowserAiEvent) {
    BROWSER_AI_EVENTS.with(|events| events.borrow_mut().push(event));
}

#[cfg(target_arch = "wasm32")]
fn take_browser_ai_events() -> Vec<BrowserAiEvent> {
    BROWSER_AI_EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
}

#[cfg(target_arch = "wasm32")]
fn js_err(value: JsValue) -> String {
    value
        .as_string()
        .unwrap_or_else(|| "browser API error".to_string())
}

#[cfg(target_arch = "wasm32")]
fn pick_browser_image_file<F>(on_pick: F) -> Result<(), String>
where
    F: FnOnce(web_sys::File) + 'static,
{
    let window = web_sys::window().ok_or_else(|| "window unavailable".to_string())?;
    let document = window
        .document()
        .ok_or_else(|| "document unavailable".to_string())?;
    let input: HtmlInputElement = document
        .create_element("input")
        .map_err(js_err)?
        .dyn_into()
        .map_err(|_| "file input cast failed".to_string())?;
    input.set_type("file");
    input.set_accept(
        "image/*,.png,.jpg,.jpeg,.webp,.gif,.bmp,.tif,.tiff,image/png,image/jpeg,image/webp,image/gif,image/bmp,image/tiff",
    );

    let on_pick = Rc::new(RefCell::new(Some(on_pick)));
    let input_clone = input.clone();
    let on_pick_clone = on_pick.clone();
    let onchange = Closure::<dyn FnMut(web_sys::Event)>::wrap(Box::new(move |_evt| {
        let file = input_clone.files().and_then(|files| files.get(0));
        if let Some(file) = file {
            if let Some(callback) = on_pick_clone.borrow_mut().take() {
                callback(file);
            }
        } else {
            push_browser_ai_event(BrowserAiEvent::Error("No image selected".into()));
        }
    }));
    input.set_onchange(Some(onchange.as_ref().unchecked_ref()));
    onchange.forget();
    input.click();
    Ok(())
}

#[cfg(target_arch = "wasm32")]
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
async fn post_form_text(url: &str, form: &FormData) -> Result<(u16, String), String> {
    let init = RequestInit::new();
    init.set_method("POST");
    init.set_mode(RequestMode::Cors);
    init.set_body(form);

    let request = Request::new_with_str_and_init(url, &init).map_err(js_err)?;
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
async fn ensure_project_on_server(
    server_url: &str,
    project_id: &str,
    body: String,
) -> Result<(), String> {
    let put_url = format!("{server_url}/api/projects/{project_id}");
    let (status, text) = fetch_text(
        "PUT",
        &put_url,
        Some("application/json"),
        Some(JsValue::from_str(&body)),
    )
    .await?;
    if (200..300).contains(&status) {
        return Ok(());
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
            return Ok(());
        }
        return Err(format!("create failed: HTTP {status}: {text}"));
    }
    Err(format!("server HTTP {status}: {text}"))
}

fn furniture_definition_from_result(fr: &FurnitureResultDto) -> FurnitureDefinition {
    let (product_url, brand, description, image_urls) = empty_product_meta();
    FurnitureDefinition {
        id: fr.draft.id.clone(),
        name: fr.draft.name.clone(),
        category: fr.draft.category,
        dimensions: glam::Vec3::new(fr.draft.width, fr.draft.height, fr.draft.depth),
        geometry: furniture::GeometrySpec::Composite {
            recipe: fr.draft.recipe.unwrap_or(CompositeRecipe::Armchair),
        },
        materials: vec![furniture::MaterialSpec::solid(
            "primary",
            fr.draft.color.unwrap_or([0.5, 0.4, 0.3]),
            0.75,
        )],
        complexity: ComplexityLevel::Medium,
        product_url,
        brand,
        description,
        image_urls,
    }
}

/// Copy GPT / analyze draft into manual review fields for image3d handoff.
fn apply_furniture_draft_fields(ai: &mut AiUiState, draft: &FurnitureDraftDto) {
    ai.manual_name = draft.name.clone();
    ai.manual_category = draft.category;
    ai.manual_w = draft.width;
    ai.manual_h = draft.height;
    ai.manual_d = draft.depth;
}

fn advance_to_local_mesh_step(ai: &mut AiUiState) {
    ai.ai_import_step = 1;
    ai.needs_image3d_handoff = true;
}

fn apply_product_import(ai: &mut AiUiState, r: FromUrlRespDto) {
    if let Some(n) = r.product.name {
        ai.manual_name = n;
    }
    if let Some(b) = r.product.brand {
        ai.manual_brand = b;
    }
    if let Some(d) = r.product.description {
        ai.manual_description = d;
    }
    if let Some(w) = r.product.width_m {
        ai.manual_w = w;
    }
    if let Some(h) = r.product.height_m {
        ai.manual_h = h;
    }
    if let Some(d) = r.product.depth_m {
        ai.manual_d = d;
    }
    ai.manual_category = r.definition.category;
    ai.imported_image_urls = r.product.image_urls;
    ai.pending_definition = Some(r.definition.clone());
    ai.last_furniture_name = r.definition.name.clone();
    ai.last_import_warnings = r.product.warnings.join("; ");
    advance_to_local_mesh_step(ai);
    ai.set_ok(if r.product.needs_manual {
        "Imported with gaps — review fields, then continue to Local 3D"
    } else {
        "Product imported — continue to Local 3D or Place procedural"
    });
}

#[cfg(not(target_arch = "wasm32"))]
pub fn upload_floor_plan(
    persist: &PersistState,
    ai: &mut AiUiState,
    project_id: &str,
    path: &Path,
) {
    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("plan.png")
        .to_string();
    ai.set_busy(format!("Uploading {filename}…"));

    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            ai.set_err(format!("Read failed: {e}"));
            return;
        }
    };
    let mime = if filename.to_ascii_lowercase().ends_with(".png") {
        "image/png"
    } else {
        "image/jpeg"
    };
    let url = format!(
        "{}/api/projects/{}/floor-plans",
        api_base(persist),
        project_id
    );
    // ureq multipart
    let boundary = "----interiorplannerboundary";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: {mime}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    match ureq::post(&url)
        .set(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .send_bytes(&body)
    {
        Ok(resp) => match resp.into_json::<UploadDto>() {
            Ok(up) => {
                ai.floor_plan_id = Some(up.id);
                ai.floor_plan_filename = Some(filename.clone());
                ai.last_proposal_summary.clear();
                ai.set_ok(format!("Uploaded {filename}"));
            }
            Err(e) => ai.set_err(format!("Upload response error: {e}")),
        },
        Err(ureq::Error::Status(404, resp)) => {
            let msg = resp.into_string().unwrap_or_default();
            ai.set_err(format!(
                "Upload 404 (project missing on server?). Save server, then retry. {msg}"
            ));
        }
        Err(ureq::Error::Status(code, resp)) => {
            let msg = resp.into_string().unwrap_or_default();
            ai.set_err(format!("Upload HTTP {code}: {msg}"));
        }
        Err(e) => ai.set_err(format!("Upload failed: {e}")),
    }
}

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
pub fn upload_floor_plan(
    _persist: &PersistState,
    ai: &mut AiUiState,
    _project_id: &str,
    _path: &Path,
) {
    ai.status_line = "Floor plan upload requires native build + running server".into();
}

#[cfg(not(target_arch = "wasm32"))]
pub fn start_floor_analyze(persist: &PersistState, ai: &mut AiUiState) {
    let Some(id) = ai.floor_plan_id.clone() else {
        ai.status_line = "Upload a floor plan first".into();
        return;
    };
    let url = format!("{}/api/floor-plans/{id}/analyze", api_base(persist));
    match ureq::post(&url).call() {
        Ok(resp) => match resp.into_json::<AnalyzeStartedDto>() {
            Ok(started) => {
                ai.provider = started.provider.clone();
                ai.floor_job_id = Some(started.job_id);
                ai.set_busy(format!(
                    "Analyze started (provider={}) — polling…",
                    started.provider
                ));
            }
            Err(e) => ai.set_err(format!("Analyze parse error: {e}")),
        },
        Err(ureq::Error::Status(code, resp)) => {
            let msg = resp.into_string().unwrap_or_default();
            ai.set_err(format!("Analyze HTTP {code}: {msg}"));
        }
        Err(e) => ai.set_err(format!("Analyze failed: {e}")),
    }
}

#[cfg(target_arch = "wasm32")]
pub fn start_floor_analyze(persist: &PersistState, ai: &mut AiUiState) {
    let Some(id) = ai.floor_plan_id.clone() else {
        ai.status_line = "Upload a floor plan first".into();
        return;
    };
    let url = format!("{}/api/floor-plans/{id}/analyze", api_base(persist));
    ai.set_busy("Analyze started — contacting server…");
    spawn_local(async move {
        match fetch_text("POST", &url, None, None).await {
            Ok((status, text)) if (200..300).contains(&status) => {
                match serde_json::from_str::<AnalyzeStartedDto>(&text) {
                    Ok(started) => {
                        push_browser_ai_event(BrowserAiEvent::FloorAnalyzeStarted {
                            job_id: started.job_id,
                            provider: started.provider,
                        });
                    }
                    Err(err) => push_browser_ai_event(BrowserAiEvent::Error(format!(
                        "Analyze parse error: {err}"
                    ))),
                }
            }
            Ok((status, text)) => push_browser_ai_event(BrowserAiEvent::Error(format!(
                "Analyze HTTP {status}: {text}"
            ))),
            Err(err) => {
                push_browser_ai_event(BrowserAiEvent::Error(format!("Analyze failed: {err}")))
            }
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
pub fn poll_jobs(
    persist: &mut PersistState,
    ai: &mut AiUiState,
    workspace: &mut Workspace,
    workflow: &mut WorkflowState,
    camera_focus: [f32; 3],
) {
    if let Some(job_id) = ai.floor_job_id.clone() {
        let url = format!("{}/api/jobs/{job_id}", api_base(persist));
        if let Ok(resp) = ureq::get(&url).call() {
            if let Ok(job) = resp.into_json::<JobStatusDto>() {
                match job.state.as_str() {
                    "completed" => {
                        if let Some(fp) = job.floor_plan_result {
                            let wall_n = fp.geometry.as_ref().map(|g| g.walls.len()).unwrap_or(0);
                            ai.last_proposal_summary = format!(
                                "[{}] {} — {} room(s), {} wall solid(s)",
                                fp.source,
                                fp.summary,
                                fp.rooms.len(),
                                wall_n
                            );
                            ai.pending_floor_proposal = Some(fp);
                            ai.floor_job_id = None;
                            ai.busy = false;
                            // Auto-preview into the scene, then hand off to Layout.
                            preview_floor_plan(workspace, persist, ai, workflow, camera_focus);
                        } else {
                            ai.floor_job_id = None;
                            ai.busy = false;
                        }
                    }
                    "failed" => {
                        ai.set_err(format!(
                            "Floor analyze failed: {}",
                            job.message.unwrap_or_default()
                        ));
                        ai.floor_job_id = None;
                    }
                    other => {
                        ai.status_line = format!("Floor job: {other}");
                    }
                }
            }
        }
    }

    if let Some(job_id) = ai.furniture_job_id.clone() {
        let url = format!("{}/api/jobs/{job_id}", api_base(persist));
        if let Ok(resp) = ureq::get(&url).call() {
            if let Ok(job) = resp.into_json::<JobStatusDto>() {
                match job.state.as_str() {
                    "completed" => {
                        if let Some(fr) = job.furniture_result {
                            ai.last_furniture_name = format!("[{}] {}", fr.source, fr.draft.name);
                            apply_furniture_draft_fields(ai, &fr.draft);
                            ai.pending_definition = Some(furniture_definition_from_result(&fr));
                            advance_to_local_mesh_step(ai);
                            ai.set_ok(format!(
                                "Furniture ready ({}) — continue to Local 3D or Place procedural",
                                fr.source
                            ));
                        }
                        ai.furniture_job_id = None;
                    }
                    "failed" => {
                        ai.set_err(format!(
                            "Furniture analyze failed: {}",
                            job.message.unwrap_or_default()
                        ));
                        ai.furniture_job_id = None;
                    }
                    other => ai.status_line = format!("Furniture job: {other}"),
                }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub fn poll_jobs(
    persist: &mut PersistState,
    ai: &mut AiUiState,
    workspace: &mut Workspace,
    workflow: &mut WorkflowState,
    camera_focus: [f32; 3],
) {
    for event in take_browser_ai_events() {
        match event {
            BrowserAiEvent::Error(message) => ai.set_err(message),
            BrowserAiEvent::FloorPlanUploaded { id, filename } => {
                ai.floor_plan_id = Some(id);
                ai.floor_plan_filename = Some(filename.clone());
                ai.last_proposal_summary.clear();
                ai.set_ok(format!("Uploaded {filename}"));
            }
            BrowserAiEvent::FloorAnalyzeStarted { job_id, provider } => {
                ai.provider = provider.clone();
                ai.floor_job_id = Some(job_id);
                ai.floor_poll_in_flight = false;
                ai.set_busy(format!("Analyze started (provider={provider}) — polling…"));
            }
            BrowserAiEvent::FloorJobPolled(result) => {
                ai.floor_poll_in_flight = false;
                match result {
                    Ok(job) => match job.state.as_str() {
                        "completed" => {
                            if let Some(fp) = job.floor_plan_result {
                                let wall_n =
                                    fp.geometry.as_ref().map(|g| g.walls.len()).unwrap_or(0);
                                ai.last_proposal_summary = format!(
                                    "[{}] {} — {} room(s), {} wall solid(s)",
                                    fp.source,
                                    fp.summary,
                                    fp.rooms.len(),
                                    wall_n
                                );
                                ai.pending_floor_proposal = Some(fp);
                                ai.floor_job_id = None;
                                ai.busy = false;
                                preview_floor_plan(workspace, persist, ai, workflow, camera_focus);
                            } else {
                                ai.floor_job_id = None;
                                ai.busy = false;
                            }
                        }
                        "failed" => {
                            ai.set_err(format!(
                                "Floor analyze failed: {}",
                                job.message.unwrap_or_default()
                            ));
                            ai.floor_job_id = None;
                        }
                        other => ai.status_line = format!("Floor job: {other}"),
                    },
                    Err(err) => ai.set_err(err),
                }
            }
            BrowserAiEvent::FurnitureReferencePhoto { filename, bytes } => {
                ai.gpt_reference_photo_name = Some(filename);
                ai.gpt_reference_photo_bytes = Some(bytes);
            }
            BrowserAiEvent::FurnitureAnalyzeStarted { job_id, provider } => {
                ai.furniture_job_id = Some(job_id);
                ai.furniture_poll_in_flight = false;
                ai.status_line =
                    format!("Furniture analyze started ({provider}) — photo kept for Local 3D");
                ai.status_is_error = false;
                ai.busy = true;
            }
            BrowserAiEvent::FurnitureJobPolled(result) => {
                ai.furniture_poll_in_flight = false;
                match result {
                    Ok(job) => match job.state.as_str() {
                        "completed" => {
                            if let Some(fr) = job.furniture_result {
                                ai.last_furniture_name =
                                    format!("[{}] {}", fr.source, fr.draft.name);
                                apply_furniture_draft_fields(ai, &fr.draft);
                                ai.pending_definition = Some(furniture_definition_from_result(&fr));
                                advance_to_local_mesh_step(ai);
                                ai.set_ok(format!(
                                    "Furniture ready ({}) — continue to Local 3D or Place procedural",
                                    fr.source
                                ));
                            }
                            ai.furniture_job_id = None;
                        }
                        "failed" => {
                            ai.set_err(format!(
                                "Furniture analyze failed: {}",
                                job.message.unwrap_or_default()
                            ));
                            ai.furniture_job_id = None;
                        }
                        other => ai.status_line = format!("Furniture job: {other}"),
                    },
                    Err(err) => ai.set_err(err),
                }
            }
            BrowserAiEvent::ProductImported(result) => match result {
                Ok(response) => apply_product_import(ai, response),
                Err(err) => ai.set_err(err),
            },
        }
    }

    if let Some(job_id) = ai.floor_job_id.clone() {
        if !ai.floor_poll_in_flight {
            ai.floor_poll_in_flight = true;
            let url = format!("{}/api/jobs/{job_id}", api_base(persist));
            spawn_local(async move {
                let result = match fetch_text("GET", &url, None, None).await {
                    Ok((status, text)) if (200..300).contains(&status) => {
                        serde_json::from_str::<JobStatusDto>(&text)
                            .map_err(|err| format!("Floor job parse error: {err}"))
                    }
                    Ok((status, text)) => Err(format!("Floor job HTTP {status}: {text}")),
                    Err(err) => Err(format!("Floor job failed: {err}")),
                };
                push_browser_ai_event(BrowserAiEvent::FloorJobPolled(result));
            });
        }
    }

    if let Some(job_id) = ai.furniture_job_id.clone() {
        if !ai.furniture_poll_in_flight {
            ai.furniture_poll_in_flight = true;
            let url = format!("{}/api/jobs/{job_id}", api_base(persist));
            spawn_local(async move {
                let result = match fetch_text("GET", &url, None, None).await {
                    Ok((status, text)) if (200..300).contains(&status) => {
                        serde_json::from_str::<JobStatusDto>(&text)
                            .map_err(|err| format!("Furniture job parse error: {err}"))
                    }
                    Ok((status, text)) => Err(format!("Furniture job HTTP {status}: {text}")),
                    Err(err) => Err(format!("Furniture job failed: {err}")),
                };
                push_browser_ai_event(BrowserAiEvent::FurnitureJobPolled(result));
            });
        }
    }
}

/// Map the pending AI proposal into the live workspace as a Layout preview.
#[cfg(not(target_arch = "wasm32"))]
pub fn preview_floor_plan(
    workspace: &mut Workspace,
    persist: &mut PersistState,
    ai: &mut AiUiState,
    workflow: &mut WorkflowState,
    camera_focus: [f32; 3],
) {
    let had_furniture = !workspace.furniture.is_empty();
    let Some(proposal) = ai.pending_floor_proposal.clone() else {
        // Fallback: try server apply + reload if we somehow lost the local copy.
        let Some(id) = ai.floor_plan_id.clone() else {
            ai.set_err("No floor plan analysis to preview — Upload → Analyze first");
            return;
        };
        let url = format!("{}/api/floor-plans/{id}/apply", api_base(persist));
        match ureq::post(&url).call() {
            Ok(_) => {
                let pid = workspace.project.id.to_string();
                crate::project_io::load_from_server(workspace, persist, &pid);
                workflow.enter_layout_after_preview(workspace);
                ai.set_ok("Previewed from server and reloaded into the scene — review Layout");
            }
            Err(e) => ai.set_err(format!("Preview failed: {e}")),
        }
        return;
    };

    if proposal.rooms.is_empty() {
        ai.set_err("Proposal has no rooms to map");
        return;
    }

    let rooms = proposal_rooms_to_domain(workspace.project.id, &proposal);
    let solids = proposal_geometry_to_solids(&proposal);
    let wall_n = solids.as_ref().map(|s| s.walls.len()).unwrap_or(0);
    let count = rooms.len();
    workspace.replace_rooms_from_analysis(rooms, solids);

    // Persist replaced geometry on the server (also marks the floor-plan job as applied).
    if let Some(id) = ai.floor_plan_id.clone() {
        let url = format!("{}/api/floor-plans/{id}/apply", api_base(persist));
        let _ = ureq::post(&url).call();
    }
    crate::project_io::save_to_server(workspace, persist, camera_focus);

    let source = proposal.source.clone();
    ai.pending_floor_proposal = None;
    workflow.enter_layout_after_preview(workspace);

    let mock_note = if source.eq_ignore_ascii_case("mock") {
        " (mock template — not derived from your image pixels)"
    } else {
        ""
    };
    let furniture_note = if had_furniture {
        " Existing furniture kept — may need repositioning."
    } else {
        ""
    };
    ai.set_ok(format!(
        "Preview: {count} room(s), {wall_n} wall solid(s) from [{source}] — review in Layout.{mock_note}{furniture_note}"
    ));
}

#[cfg(target_arch = "wasm32")]
pub fn preview_floor_plan(
    workspace: &mut Workspace,
    _persist: &mut PersistState,
    ai: &mut AiUiState,
    workflow: &mut WorkflowState,
    _camera_focus: [f32; 3],
) {
    let had_furniture = !workspace.furniture.is_empty();
    let Some(proposal) = ai.pending_floor_proposal.clone() else {
        ai.set_err("No floor plan analysis to preview — Upload → Analyze first");
        return;
    };

    if proposal.rooms.is_empty() {
        ai.set_err("Proposal has no rooms to map");
        return;
    }

    let rooms = proposal_rooms_to_domain(workspace.project.id, &proposal);
    let solids = proposal_geometry_to_solids(&proposal);
    let wall_n = solids.as_ref().map(|s| s.walls.len()).unwrap_or(0);
    let count = rooms.len();
    workspace.replace_rooms_from_analysis(rooms, solids);

    let source = proposal.source.clone();
    ai.pending_floor_proposal = None;
    workflow.enter_layout_after_preview(workspace);

    let mock_note = if source.eq_ignore_ascii_case("mock") {
        " (mock template — not derived from your image pixels)"
    } else {
        ""
    };
    let furniture_note = if had_furniture {
        " Existing furniture kept — may need repositioning."
    } else {
        ""
    };
    ai.set_ok(format!(
        "Preview: {count} room(s), {wall_n} wall solid(s) from [{source}] — review in Layout.{mock_note}{furniture_note}"
    ));
}

#[cfg(not(target_arch = "wasm32"))]
pub fn upload_furniture_image(persist: &PersistState, ai: &mut AiUiState, path: &Path) {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            ai.status_line = format!("Read failed: {e}");
            return;
        }
    };
    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("furniture.jpg")
        .to_string();
    // Keep the GPT reference image so Local 3D can reuse it.
    ai.gpt_reference_photo_name = Some(filename.clone());
    ai.gpt_reference_photo_bytes = Some(bytes.clone());
    let mime = if filename.to_ascii_lowercase().ends_with(".png") {
        "image/png"
    } else {
        "image/jpeg"
    };
    let url = format!("{}/api/furniture/analyze", api_base(persist));
    let boundary = "----interiorfurnitureboundary";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: {mime}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    match ureq::post(&url)
        .set(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .send_bytes(&body)
    {
        Ok(resp) => match resp.into_json::<AnalyzeStartedDto>() {
            Ok(started) => {
                ai.furniture_job_id = Some(started.job_id);
                ai.status_line = format!(
                    "Furniture analyze started ({}) — photo kept for Local 3D",
                    started.provider
                );
            }
            Err(e) => ai.status_line = format!("Furniture analyze parse: {e}"),
        },
        Err(ureq::Error::Status(code, resp)) => {
            let msg = resp.into_string().unwrap_or_default();
            ai.status_line = format!("Furniture analyze HTTP {code}: {msg}");
        }
        Err(e) => ai.status_line = format!("Furniture analyze failed: {e}"),
    }
}

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
pub fn upload_furniture_image(_persist: &PersistState, ai: &mut AiUiState, _path: &Path) {
    ai.status_line = "Furniture photo analyze requires native + server".into();
}

#[cfg(not(target_arch = "wasm32"))]
pub fn submit_manual_furniture(persist: &PersistState, ai: &mut AiUiState) {
    let url = format!("{}/api/furniture/analyze/manual", api_base(persist));
    let body = serde_json::json!({
        "name": ai.manual_name,
        "category": ai.manual_category,
        "width": ai.manual_w,
        "height": ai.manual_h,
        "depth": ai.manual_d,
        "product_url": if ai.product_url.trim().is_empty() { serde_json::Value::Null } else { serde_json::json!(ai.product_url.trim()) },
        "brand": if ai.manual_brand.trim().is_empty() { serde_json::Value::Null } else { serde_json::json!(ai.manual_brand.trim()) },
        "description": if ai.manual_description.trim().is_empty() { serde_json::Value::Null } else { serde_json::json!(ai.manual_description.trim()) },
    });
    match ureq::post(&url)
        .set("Content-Type", "application/json")
        .send_json(body)
    {
        Ok(resp) => match resp.into_json::<ManualRespDto>() {
            Ok(m) => {
                ai.pending_definition = Some(m.definition.clone());
                ai.last_furniture_name = m.definition.name;
                advance_to_local_mesh_step(ai);
                ai.status_line =
                    "Manual definition ready — continue to Local 3D or Place procedural".into();
            }
            Err(e) => ai.status_line = format!("Manual parse error: {e}"),
        },
        Err(e) => {
            // Offline fallback: build definition client-side
            let def = local_manual_definition(ai);
            ai.pending_definition = Some(def);
            advance_to_local_mesh_step(ai);
            ai.status_line = format!("Offline manual definition (server: {e})");
        }
    }
}

fn local_manual_definition(ai: &AiUiState) -> FurnitureDefinition {
    FurnitureDefinition {
        id: ai
            .manual_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect(),
        name: ai.manual_name.clone(),
        category: ai.manual_category,
        dimensions: glam::Vec3::new(ai.manual_w, ai.manual_h, ai.manual_d),
        geometry: furniture::GeometrySpec::Composite {
            recipe: CompositeRecipe::Armchair,
        },
        materials: vec![furniture::MaterialSpec::solid(
            "primary",
            [0.55, 0.42, 0.3],
            0.75,
        )],
        complexity: ComplexityLevel::Medium,
        product_url: if ai.product_url.trim().is_empty() {
            None
        } else {
            Some(ai.product_url.trim().to_string())
        },
        brand: if ai.manual_brand.trim().is_empty() {
            None
        } else {
            Some(ai.manual_brand.trim().to_string())
        },
        description: if ai.manual_description.trim().is_empty() {
            None
        } else {
            Some(ai.manual_description.trim().to_string())
        },
        image_urls: Vec::new(),
    }
}

#[cfg(target_arch = "wasm32")]
pub fn submit_manual_furniture(_persist: &PersistState, ai: &mut AiUiState) {
    ai.pending_definition = Some(local_manual_definition(ai));
    advance_to_local_mesh_step(ai);
    ai.status_line =
        "Manual definition ready (local) — continue to Local 3D or Place procedural".into();
}

#[derive(Debug, Deserialize)]
struct FromUrlRespDto {
    product: ProductInfoDto,
    definition: FurnitureDefinition,
}

#[derive(Debug, Deserialize)]
struct ProductInfoDto {
    #[serde(default)]
    needs_manual: bool,
    #[serde(default)]
    warnings: Vec<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    brand: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    image_urls: Vec<String>,
    #[serde(default)]
    width_m: Option<f32>,
    #[serde(default)]
    height_m: Option<f32>,
    #[serde(default)]
    depth_m: Option<f32>,
}

#[cfg(not(target_arch = "wasm32"))]
pub fn import_product_url(persist: &PersistState, ai: &mut AiUiState) {
    let url = ai.product_url.trim().to_string();
    if url.is_empty() {
        ai.set_err("Paste a product URL first");
        return;
    }
    ai.set_busy("Fetching product page…");
    let endpoint = format!("{}/api/furniture/from-url", api_base(persist));
    let body = serde_json::json!({ "url": url });
    match ureq::post(&endpoint)
        .set("Content-Type", "application/json")
        .send_json(body)
    {
        Ok(resp) => match resp.into_json::<FromUrlRespDto>() {
            Ok(r) => apply_product_import(ai, r),
            Err(e) => ai.set_err(format!("Import parse error: {e}")),
        },
        Err(ureq::Error::Status(code, resp)) => {
            let msg = resp.into_string().unwrap_or_default();
            ai.set_err(format_import_http_error(code, &msg));
        }
        Err(e) => {
            ai.set_err(format!(
                "Import failed ({e}). Fill manual fields and Create manual definition."
            ));
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub fn import_product_url(persist: &PersistState, ai: &mut AiUiState) {
    let url = ai.product_url.trim().to_string();
    if url.is_empty() {
        ai.set_err("Paste a product URL first");
        return;
    }
    ai.set_busy("Fetching product page…");
    let endpoint = format!("{}/api/furniture/from-url", api_base(persist));
    let body = serde_json::json!({ "url": url }).to_string();
    spawn_local(async move {
        match fetch_text(
            "POST",
            &endpoint,
            Some("application/json"),
            Some(JsValue::from_str(&body)),
        )
        .await
        {
            Ok((status, text)) if (200..300).contains(&status) => {
                let result = serde_json::from_str::<FromUrlRespDto>(&text)
                    .map_err(|err| format!("Import parse error: {err}"));
                push_browser_ai_event(BrowserAiEvent::ProductImported(result));
            }
            Ok((status, text)) => {
                push_browser_ai_event(BrowserAiEvent::Error(format_import_http_error(
                    status, &text,
                )));
            }
            Err(err) => {
                push_browser_ai_event(BrowserAiEvent::Error(format!(
                    "Import failed ({err}). Fill manual fields and Create manual definition."
                )));
            }
        }
    });
}

fn format_import_http_error(status: u16, body: &str) -> String {
    let trimmed = body.trim();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
        let message = v
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or(trimmed);
        let code = v
            .get("code")
            .and_then(|c| c.as_str())
            .unwrap_or("error");
        return format!("Import failed ({code}): {message}");
    }
    if trimmed.is_empty() {
        format!("Import HTTP {status}")
    } else {
        format!("Import HTTP {status}: {trimmed}")
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn pick_image_path() -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .add_filter(
            "Images",
            &["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff"],
        )
        .pick_file()
}

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
pub fn pick_image_path() -> Option<std::path::PathBuf> {
    None
}
