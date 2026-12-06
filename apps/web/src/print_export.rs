//! Export tab: PDF generation (vector plan or blueprint viewport capture).

use bevy::camera::{OrthographicProjection, Projection, ScalingMode};
use bevy::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy_egui::egui;
use collision::furniture_floor_aabb;
use domain::{EntityId, RoomId, SurfaceKind, WallSide};
use editor::ViewMode;
use print::{
    PaperSize, PrintFootprint, PrintMode, PrintOpening, PrintOptions, PrintPlanWall, PrintRoom,
    PrintSnapshot, PrintWallSide, build_capture_pdf, build_vector_pdf, layout_aabb,
};
use std::f32::consts::FRAC_PI_2;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use crate::camera::OrbitCamera;
use crate::furniture_render::FurnitureVisual;
use crate::ui::EguiViewportHole;
use crate::workflow::WorkflowState;
use crate::workspace::Workspace;
use crate::MainCamera;

/// Near-vertical pitch for plan capture (tiny tilt keeps `looking_at` stable).
const CAPTURE_TOP_DOWN_PITCH: f32 = FRAC_PI_2 - 0.002;
/// Extra margin so layout edges aren't clipped by the ortho frustum.
const CAPTURE_ORTHO_MARGIN: f32 = 1.55;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CapturePhase {
    /// Force 2D + blueprint + fit; optionally hide furniture.
    Prepare,
    /// Wait for camera / materials to settle.
    Wait { frames_left: u8 },
    /// Request framebuffer capture.
    RequestCapture,
    /// Waiting for screenshot / canvas bytes.
    AwaitingPixels,
}

struct SelectionSnapshot {
    selection: Vec<EntityId>,
    selected_room: Option<RoomId>,
    selected_furniture: Option<EntityId>,
    selected_surface: Option<SurfaceKind>,
}

struct CaptureRestore {
    view_mode: ViewMode,
    orbit: OrbitCamera,
    projection: Projection,
    blueprint: bool,
    hide_furniture: bool,
    selection: SelectionSnapshot,
}

#[derive(Resource)]
pub struct PrintExportState {
    pub paper: PaperSize,
    pub mode: PrintMode,
    pub include_furniture: bool,
    pub status: String,
    pub last_filename: Option<String>,
    pub last_scale: Option<u32>,
    pub busy: bool,
    /// UI sets this; tick system starts work.
    pub request_generate: bool,
    capture: Option<CapturePhase>,
    restore: Option<CaptureRestore>,
    /// PNG bytes delivered by native screenshot observer or WASM canvas read.
    pixel_inbox: Arc<Mutex<Option<Vec<u8>>>>,
    /// Crop rect in physical pixels (filled when capture is requested).
    crop: Option<(u32, u32, u32, u32)>,
}

impl Default for PrintExportState {
    fn default() -> Self {
        Self {
            paper: PaperSize::A4,
            mode: PrintMode::Vector,
            include_furniture: true,
            status: "Ready to export".into(),
            last_filename: None,
            last_scale: None,
            busy: false,
            request_generate: false,
            capture: None,
            restore: None,
            pixel_inbox: Arc::new(Mutex::new(None)),
            crop: None,
        }
    }
}

impl PrintExportState {
    pub fn options(&self) -> PrintOptions {
        PrintOptions {
            paper: self.paper,
            mode: self.mode,
            include_furniture: self.include_furniture,
        }
    }

    /// True while a blueprint viewport capture is in progress (prep → pixels).
    pub fn is_blueprint_capturing(&self) -> bool {
        self.capture.is_some()
    }
}

fn take_selection_snapshot(workspace: &mut Workspace) -> SelectionSnapshot {
    let snap = SelectionSnapshot {
        selection: workspace.editor.selection.clone(),
        selected_room: workspace.editor.selected_room,
        selected_furniture: workspace.editor.selected_furniture,
        selected_surface: workspace.editor.selected_surface,
    };
    workspace.clear_all_selection();
    snap
}

fn restore_selection_snapshot(workspace: &mut Workspace, snap: SelectionSnapshot) {
    let had_surface = snap.selected_surface.is_some();
    workspace.editor.selection = snap.selection;
    workspace.editor.selected_room = snap.selected_room;
    workspace.editor.selected_furniture = snap.selected_furniture;
    workspace.editor.selected_surface = snap.selected_surface;
    if had_surface {
        workspace.mark_materials_dirty();
    }
}

fn layout_capture_span(workspace: &Workspace) -> f32 {
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_z = f32::MAX;
    let mut max_z = f32::MIN;
    let mut any = false;
    for room in &workspace.rooms {
        any = true;
        let hw = room.width * 0.5;
        let hd = room.depth * 0.5;
        min_x = min_x.min(room.origin_x - hw);
        max_x = max_x.max(room.origin_x + hw);
        min_z = min_z.min(room.origin_z - hd);
        max_z = max_z.max(room.origin_z + hd);
    }
    if let Some(solids) = &workspace.plan_solids {
        for w in &solids.walls {
            any = true;
            min_x = min_x.min(w.start.x).min(w.end.x);
            max_x = max_x.max(w.start.x).max(w.end.x);
            min_z = min_z.min(w.start.y).min(w.end.y);
            max_z = max_z.max(w.start.y).max(w.end.y);
        }
    }
    if !any {
        return 8.0;
    }
    (max_x - min_x)
        .max(max_z - min_z)
        .max(4.0)
}

fn capture_orthographic_projection(span: f32, eye_distance: f32) -> Projection {
    Projection::Orthographic(OrthographicProjection {
        scaling_mode: ScalingMode::FixedVertical {
            viewport_height: span * CAPTURE_ORTHO_MARGIN,
        },
        scale: 1.0,
        near: 0.05,
        far: (eye_distance + 200.0).max(250.0),
        ..OrthographicProjection::default_3d()
    })
}

fn apply_capture_camera(
    orbit: &mut OrbitCamera,
    transform: &mut Transform,
    projection: &mut Projection,
    span: f32,
) {
    orbit.pitch = CAPTURE_TOP_DOWN_PITCH;
    orbit.yaw = 0.0;
    orbit.focus.y = 0.0;
    orbit.apply_to_transform(transform);
    *projection = capture_orthographic_projection(span, orbit.distance);
}

pub fn snapshot_from_workspace(workspace: &Workspace, include_furniture: bool) -> PrintSnapshot {
    let rooms = workspace
        .rooms
        .iter()
        .map(|room| PrintRoom {
            name: room.name.clone(),
            origin_x: room.origin_x,
            origin_z: room.origin_z,
            width: room.width,
            depth: room.depth,
            wall_thickness: room.wall_thickness,
            openings: room
                .openings
                .iter()
                .map(|o| PrintOpening {
                    wall: match o.wall {
                        WallSide::South => PrintWallSide::South,
                        WallSide::North => PrintWallSide::North,
                        WallSide::West => PrintWallSide::West,
                        WallSide::East => PrintWallSide::East,
                    },
                    offset: o.offset,
                    width: o.width,
                })
                .collect(),
        })
        .collect();

    let plan_walls = workspace
        .plan_solids
        .as_ref()
        .map(|g| {
            g.walls
                .iter()
                .map(|w| PrintPlanWall {
                    start: w.start,
                    end: w.end,
                    thickness: w.thickness,
                    openings: w.openings.iter().map(|o| (o.along, o.width)).collect(),
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let furniture = if include_furniture {
        workspace
            .furniture
            .iter()
            .map(|f| {
                let aabb = furniture_floor_aabb(f);
                PrintFootprint {
                    min: aabb.min,
                    max: aabb.max,
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    let date_label = chrono_date_label();
    PrintSnapshot {
        project_name: workspace.project.name.clone(),
        date_label,
        rooms,
        plan_walls,
        furniture,
    }
}

fn chrono_date_label() -> String {
    // Keep print crate free of chrono; format locally.
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        let Ok(dur) = SystemTime::now().duration_since(UNIX_EPOCH) else {
            return "unknown-date".into();
        };
        // Approximate YYYY-MM-DD via days since epoch (good enough for title block).
        let days = dur.as_secs() / 86_400;
        // Civil date from days (Howard Hinnant algorithm, abbreviated).
        let z = days as i64 + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = mp + if mp < 10 { 3 } else { -9 };
        let y = y + if m <= 2 { 1 } else { 0 };
        format!("{y:04}-{m:02}-{d:02}")
    }
    #[cfg(target_arch = "wasm32")]
    {
        // Prefer JS Date when available.
        js_sys::Date::new_0()
            .to_iso_string()
            .as_string()
            .unwrap_or_else(|| "unknown-date".into())
            .chars()
            .take(10)
            .collect()
    }
}

fn suggested_filename(workspace: &Workspace, paper: PaperSize) -> String {
    let base = workspace
        .project
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();
    let base = if base.is_empty() {
        "plan".to_string()
    } else {
        base
    };
    format!("{base}_{}_landscape.pdf", paper.label().to_lowercase())
}

fn finish_pdf(
    export: &mut PrintExportState,
    workspace: &Workspace,
    pdf: Vec<u8>,
    scale: u32,
) {
    let filename = suggested_filename(workspace, export.paper);
    match download_pdf(&filename, &pdf) {
        Ok(()) => {
            export.status = crate::i18n::t_args(
                "export.status.saved",
                &[
                    ("filename", filename.as_str()),
                    ("scale", &scale.to_string()),
                ],
            );
            export.last_filename = Some(filename);
            export.last_scale = Some(scale);
        }
        Err(err) => {
            export.status = crate::i18n::t_fmt("export.status.download_failed", "err", err);
        }
    }
    export.busy = false;
    export.capture = None;
}

fn run_vector_export(export: &mut PrintExportState, workspace: &Workspace) {
    let opts = export.options();
    let snap = snapshot_from_workspace(workspace, opts.include_furniture);
    if !snap.has_layout() {
        export.status = crate::i18n::t("export.status.need_room").into();
        export.busy = false;
        return;
    }
    match build_vector_pdf(&snap, &opts) {
        Ok(pdf) => {
            let scale = layout_aabb(&snap)
                .ok()
                .and_then(|b| print::PageLayout::fit(b, opts.paper).ok())
                .map(|l| l.scale_ratio_n)
                .unwrap_or(100);
            finish_pdf(export, workspace, pdf, scale);
        }
        Err(err) => {
            export.status = crate::i18n::t_fmt("export.status.pdf_failed", "err", err);
            export.busy = false;
        }
    }
}

fn set_furniture_hidden(query: &mut Query<&mut Visibility, With<FurnitureVisual>>, hidden: bool) {
    let vis = if hidden {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut v in query.iter_mut() {
        *v = vis;
    }
}

fn crop_rect_from_hole(hole: &EguiViewportHole, window: &Window) -> Option<(u32, u32, u32, u32)> {
    if !hole.ready || hole.pixels_per_point <= f32::EPSILON {
        return None;
    }
    let ppp = hole.pixels_per_point;
    let win_w = window.physical_width();
    let win_h = window.physical_height();
    let x0 = (hole.min_x * ppp).floor().max(0.0) as u32;
    let y0 = (hole.min_y * ppp).floor().max(0.0) as u32;
    let x1 = (hole.max_x * ppp).ceil().min(win_w as f32) as u32;
    let y1 = (hole.max_y * ppp).ceil().min(win_h as f32) as u32;
    if x1 <= x0 + 2 || y1 <= y0 + 2 {
        return None;
    }
    Some((x0, y0, x1 - x0, y1 - y0))
}

fn crop_png(png_bytes: &[u8], crop: Option<(u32, u32, u32, u32)>) -> Result<Vec<u8>, String> {
    let dyn_img = image::load_from_memory(png_bytes).map_err(|e| e.to_string())?;
    let cropped = if let Some((x, y, w, h)) = crop {
        let img_w = dyn_img.width();
        let img_h = dyn_img.height();
        let x = x.min(img_w.saturating_sub(1));
        let y = y.min(img_h.saturating_sub(1));
        let w = w.min(img_w - x).max(1);
        let h = h.min(img_h - y).max(1);
        dyn_img.crop_imm(x, y, w, h)
    } else {
        dyn_img
    };
    let mut out = Vec::new();
    cropped
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

fn restore_editor(
    export: &mut PrintExportState,
    workspace: &mut Workspace,
    workflow: &mut WorkflowState,
    camera_q: &mut Query<
        (&mut OrbitCamera, &mut Transform, &mut Projection),
        With<MainCamera>,
    >,
    furniture_vis: &mut Query<&mut Visibility, With<FurnitureVisual>>,
) {
    if let Some(restore) = export.restore.take() {
        workspace.set_view_mode(restore.view_mode);
        workflow.blueprint = restore.blueprint;
        if restore.hide_furniture {
            set_furniture_hidden(furniture_vis, false);
        }
        if let Ok((mut orbit, mut tf, mut projection)) = camera_q.single_mut() {
            *orbit = restore.orbit;
            *projection = restore.projection;
            orbit.apply_to_transform(&mut tf);
        }
        restore_selection_snapshot(workspace, restore.selection);
        workspace.mark_visual_style_dirty();
    }
}

/// Drive export requests and multi-frame blueprint capture.
pub fn tick_print_export(
    #[cfg_attr(target_arch = "wasm32", allow(unused_variables, unused_mut))]
    mut commands: Commands,
    mut export: ResMut<PrintExportState>,
    mut workspace: ResMut<Workspace>,
    mut workflow: ResMut<WorkflowState>,
    mut camera_q: Query<
        (&mut OrbitCamera, &mut Transform, &mut Projection),
        With<MainCamera>,
    >,
    mut furniture_vis: Query<&mut Visibility, With<FurnitureVisual>>,
    viewport_hole: Res<EguiViewportHole>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
) {
    // Deliver finished native / WASM pixel capture.
    if matches!(export.capture, Some(CapturePhase::AwaitingPixels)) {
        let png = export.pixel_inbox.lock().ok().and_then(|mut g| g.take());
        if let Some(png) = png {
            let cropped = match crop_png(&png, export.crop) {
                Ok(c) => c,
                Err(err) => {
                    export.status = crate::i18n::t_fmt("export.status.crop_failed", "err", err);
                    restore_editor(
                        &mut export,
                        &mut workspace,
                        &mut workflow,
                        &mut camera_q,
                        &mut furniture_vis,
                    );
                    export.busy = false;
                    export.capture = None;
                    return;
                }
            };
            let opts = export.options();
            let snap = snapshot_from_workspace(&workspace, opts.include_furniture);
            let scale = layout_aabb(&snap)
                .ok()
                .and_then(|b| print::PageLayout::fit(b, opts.paper).ok())
                .map(|l| l.scale_ratio_n);
            match build_capture_pdf(&cropped, &snap, &opts, scale) {
                Ok(pdf) => {
                    finish_pdf(&mut export, &workspace, pdf, scale.unwrap_or(100));
                }
                Err(err) => {
                    export.status = crate::i18n::t_fmt("export.status.pdf_failed", "err", err);
                    export.busy = false;
                }
            }
            restore_editor(
                &mut export,
                &mut workspace,
                &mut workflow,
                &mut camera_q,
                &mut furniture_vis,
            );
            export.capture = None;
            return;
        }
    }

    if export.request_generate {
        export.request_generate = false;
        if export.busy {
            return;
        }
        export.busy = true;
        export.status = crate::i18n::t("export.status.generating").into();
        match export.mode {
            PrintMode::Vector => {
                run_vector_export(&mut export, &workspace);
            }
            PrintMode::BlueprintCapture => {
                let snap = snapshot_from_workspace(&workspace, export.include_furniture);
                if !snap.has_layout() {
                    export.status = crate::i18n::t("export.status.need_room").into();
                    export.busy = false;
                    return;
                }
                let Ok((orbit, _, projection)) = camera_q.single() else {
                    export.status = crate::i18n::t("export.status.camera").into();
                    export.busy = false;
                    return;
                };
                let selection = take_selection_snapshot(&mut workspace);
                export.restore = Some(CaptureRestore {
                    view_mode: workspace.editor.view_mode,
                    orbit: *orbit,
                    projection: projection.clone(),
                    blueprint: workflow.blueprint,
                    hide_furniture: !export.include_furniture,
                    selection,
                });
                *export.pixel_inbox.lock().unwrap_or_else(|e| e.into_inner()) = None;
                export.capture = Some(CapturePhase::Prepare);
            }
        }
    }

    let Some(phase) = export.capture else {
        return;
    };

    match phase {
        CapturePhase::Prepare => {
            workspace.set_view_mode(ViewMode::TopDown2D);
            workflow.blueprint = true;
            workspace.pending_camera_fit = true;
            workspace.mark_visual_style_dirty();
            if !export.include_furniture {
                set_furniture_hidden(&mut furniture_vis, true);
            }
            let span = layout_capture_span(&workspace);
            if let Ok((mut orbit, mut tf, mut projection)) = camera_q.single_mut() {
                apply_capture_camera(&mut orbit, &mut tf, &mut projection, span);
            }
            export.capture = Some(CapturePhase::Wait { frames_left: 3 });
            export.status = crate::i18n::t("export.status.preparing").into();
        }
        CapturePhase::Wait { frames_left } => {
            // Re-assert ortho + near-vertical pitch after orbit/fit systems each frame.
            let span = layout_capture_span(&workspace);
            if let Ok((mut orbit, mut tf, mut projection)) = camera_q.single_mut() {
                apply_capture_camera(&mut orbit, &mut tf, &mut projection, span);
            }
            if frames_left == 0 {
                export.capture = Some(CapturePhase::RequestCapture);
            } else {
                export.capture = Some(CapturePhase::Wait {
                    frames_left: frames_left - 1,
                });
            }
        }
        CapturePhase::RequestCapture => {
            let span = layout_capture_span(&workspace);
            if let Ok((mut orbit, mut tf, mut projection)) = camera_q.single_mut() {
                apply_capture_camera(&mut orbit, &mut tf, &mut projection, span);
            }
            let Ok(window) = windows.single() else {
                export.status = crate::i18n::t("export.status.window").into();
                restore_editor(
                    &mut export,
                    &mut workspace,
                    &mut workflow,
                    &mut camera_q,
                    &mut furniture_vis,
                );
                export.busy = false;
                export.capture = None;
                return;
            };
            export.crop = crop_rect_from_hole(&viewport_hole, window);

            #[cfg(target_arch = "wasm32")]
            {
                match capture_canvas_png() {
                    Ok(png) => {
                        *export.pixel_inbox.lock().unwrap_or_else(|e| e.into_inner()) = Some(png);
                        export.capture = Some(CapturePhase::AwaitingPixels);
                        export.status = crate::i18n::t("export.status.encoding").into();
                    }
                    Err(err) => {
                        export.status =
                            crate::i18n::t_fmt("export.status.capture_failed", "err", err);
                        restore_editor(
                            &mut export,
                            &mut workspace,
                            &mut workflow,
                            &mut camera_q,
                            &mut furniture_vis,
                        );
                        export.busy = false;
                        export.capture = None;
                    }
                }
            }

            #[cfg(not(target_arch = "wasm32"))]
            {
                let inbox = Arc::clone(&export.pixel_inbox);
                commands
                    .spawn(Screenshot::primary_window())
                    .observe(move |captured: On<ScreenshotCaptured>| {
                        let img = captured.image.clone();
                        let png = match img.try_into_dynamic() {
                            Ok(dyn_img) => {
                                let mut buf = Vec::new();
                                if dyn_img
                                    .write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
                                    .is_ok()
                                {
                                    Some(buf)
                                } else {
                                    None
                                }
                            }
                            Err(_) => None,
                        };
                        if let Ok(mut guard) = inbox.lock() {
                            *guard = png;
                        }
                    });
                export.capture = Some(CapturePhase::AwaitingPixels);
                export.status = crate::i18n::t("export.status.capturing").into();
            }
        }
        CapturePhase::AwaitingPixels => {}
    }
}

#[cfg(target_arch = "wasm32")]
fn capture_canvas_png() -> Result<Vec<u8>, String> {
    use wasm_bindgen::JsCast;
    use web_sys::HtmlCanvasElement;

    let window = web_sys::window().ok_or_else(|| "no window".to_string())?;
    let document = window.document().ok_or_else(|| "no document".to_string())?;
    let canvas = document
        .get_element_by_id("bevy-canvas")
        .ok_or_else(|| "bevy-canvas not found".to_string())?
        .dyn_into::<HtmlCanvasElement>()
        .map_err(|_| "bevy-canvas is not a canvas".to_string())?;
    let data_url = canvas
        .to_data_url_with_type("image/png")
        .map_err(|_| "toDataURL failed".to_string())?;
    let prefix = "data:image/png;base64,";
    let b64 = data_url
        .strip_prefix(prefix)
        .ok_or_else(|| "unexpected data URL".to_string())?;
    base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64)
        .map_err(|e| e.to_string())
}

fn download_pdf(filename: &str, bytes: &[u8]) -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let path = rfd::FileDialog::new()
            .set_title("Save PDF")
            .add_filter("PDF", &["pdf"])
            .set_file_name(filename)
            .save_file()
            .ok_or_else(|| "Save cancelled".to_string())?;
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    {
        download_bytes_wasm(filename, "application/pdf", bytes)
    }
}

#[cfg(target_arch = "wasm32")]
fn download_bytes_wasm(filename: &str, mime: &str, bytes: &[u8]) -> Result<(), String> {
    use js_sys::{Array, Uint8Array};
    use wasm_bindgen::JsCast;
    use web_sys::{Blob, BlobPropertyBag, HtmlAnchorElement, Url};

    let arr = Uint8Array::new_with_length(bytes.len() as u32);
    arr.copy_from(bytes);
    let parts = Array::new();
    parts.push(&arr);
    let props = BlobPropertyBag::new();
    props.set_type(mime);
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &props)
        .map_err(|_| "Blob create failed".to_string())?;
    let url = Url::create_object_url_with_blob(&blob).map_err(|_| "object URL failed".to_string())?;

    let window = web_sys::window().ok_or_else(|| "no window".to_string())?;
    let document = window.document().ok_or_else(|| "no document".to_string())?;
    let anchor = document
        .create_element("a")
        .map_err(|_| "createElement failed".to_string())?
        .dyn_into::<HtmlAnchorElement>()
        .map_err(|_| "anchor cast failed".to_string())?;
    anchor.set_href(&url);
    anchor.set_download(filename);
    anchor.style().set_property("display", "none").ok();
    document
        .body()
        .ok_or_else(|| "no body".to_string())?
        .append_child(&anchor)
        .map_err(|_| "append failed".to_string())?;
    anchor.click();
    anchor.remove();
    Url::revoke_object_url(&url).ok();
    Ok(())
}

// --- Export panel helpers (called from ui.rs) ---

pub fn export_left_upper(ui: &mut egui::Ui, export: &mut PrintExportState, workspace: &Workspace) {
    ui.heading(crate::i18n::t("workflow.export"));
    ui.weak(crate::i18n::t("export.hint"));
    ui.separator();

    ui.label(crate::i18n::t("export.paper"));
    ui.horizontal(|ui| {
        ui.selectable_value(&mut export.paper, PaperSize::A4, "A4");
        ui.selectable_value(&mut export.paper, PaperSize::A3, "A3");
    });
    ui.weak(crate::i18n::t("export.landscape"));

    ui.separator();
    ui.label(crate::i18n::t("export.mode_label"));
    ui.horizontal(|ui| {
        ui.selectable_value(&mut export.mode, PrintMode::Vector, crate::i18n::t("export.print_mode.vector"));
        ui.selectable_value(
            &mut export.mode,
            PrintMode::BlueprintCapture,
            crate::i18n::t("export.print_mode.blueprint"),
        );
    });

    ui.separator();
    ui.checkbox(&mut export.include_furniture, crate::i18n::t("export.include_furniture"));

    ui.separator();
    let can = !workspace.rooms.is_empty()
        || workspace
            .plan_solids
            .as_ref()
            .is_some_and(|g| !g.walls.is_empty());
    let label = if export.busy {
        crate::i18n::t("export.generating")
    } else {
        crate::i18n::t("export.generate")
    };
    ui.add_enabled_ui(can && !export.busy, |ui| {
        if ui.button(label).clicked() {
            export.request_generate = true;
        }
    });
    if !can {
        ui.colored_label(
            egui::Color32::from_rgb(200, 120, 80),
            crate::i18n::t("export.status.need_room"),
        );
    }
}

pub fn export_left_lower(ui: &mut egui::Ui) {
    ui.heading(crate::i18n::t("export.help"));
    ui.weak(crate::i18n::t("export.help_vector"));
    ui.weak(crate::i18n::t("export.help_blueprint"));
    ui.weak(crate::i18n::t("export.help_paper"));
    ui.weak(crate::i18n::t("export.help_furniture"));
}

pub fn export_right_upper(ui: &mut egui::Ui, export: &PrintExportState) {
    ui.heading(crate::i18n::t("export.last"));
    ui.label(&export.status);
    ui.separator();
    ui.label(crate::i18n::t_fmt(
        "export.paper_fmt",
        "paper",
        export.paper.label(),
    ));
    ui.label(crate::i18n::t_fmt(
        "export.mode_fmt",
        "mode",
        crate::i18n::print_mode_label(export.mode),
    ));
    ui.label(if export.include_furniture {
        crate::i18n::t("export.furniture_on")
    } else {
        crate::i18n::t("export.furniture_off")
    });
    if let Some(name) = &export.last_filename {
        ui.label(crate::i18n::t_fmt("export.file", "name", name));
    }
    if let Some(scale) = export.last_scale {
        ui.label(crate::i18n::t_fmt("export.scale", "scale", scale));
    }
}

pub fn export_right_lower(ui: &mut egui::Ui, workspace: &Workspace) {
    ui.heading(crate::i18n::t("export.readiness"));
    let rooms_ok = !workspace.rooms.is_empty();
    let wall_count = workspace
        .plan_solids
        .as_ref()
        .map(|g| g.walls.len())
        .unwrap_or(0);
    let walls_ok = wall_count > 0;
    let furn_n = workspace.furniture.len();
    let rooms_label = crate::i18n::t_fmt("export.rooms", "n", workspace.rooms.len());
    let walls_label = crate::i18n::t_fmt("export.walls", "n", wall_count);
    let furn_label = crate::i18n::t_fmt("export.furniture_n", "n", furn_n);
    checklist_row(ui, rooms_ok, &rooms_label);
    checklist_row(ui, walls_ok || rooms_ok, &walls_label);
    ui.weak(furn_label);
    if !rooms_ok && !walls_ok {
        ui.colored_label(
            egui::Color32::from_rgb(200, 120, 80),
            "Layout empty — import or draw rooms first.",
        );
    }
}

fn checklist_row(ui: &mut egui::Ui, ok: bool, text: &str) {
    let mark = if ok { "✓" } else { "○" };
    let color = if ok {
        egui::Color32::from_rgb(80, 150, 100)
    } else {
        egui::Color32::from_rgb(160, 140, 100)
    };
    ui.colored_label(color, format!("{mark} {text}"));
}
