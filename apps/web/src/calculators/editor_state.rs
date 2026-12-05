//! Reusable editing state for the 2D Surface Area and Tile Layout calculators.

use bevy::prelude::*;
use calculators::{
    CutoutKind, SurfaceMetrics, SurfaceOpening, SurfacePolygon2D, SurfacePreset,
    TileCalculationResult, TileConfig, calculate_tile_layout,
};
use domain::{OpeningKind, Room, RoomId, SurfaceKind};
use glam::Vec2;

use crate::calculators::canvas_2d::CanvasViewport2D;

/// Whether the surface being calculated is standalone/manual or linked to a room surface in the project.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SurfaceSourceMode {
    /// Freehand/parametric surface entered manually outside any project room.
    #[default]
    ManualStandalone,
    /// Loaded from a specific room and wall/floor/ceiling in the active project.
    ProjectSurface {
        room_id: RoomId,
        room_name: String,
        surface: SurfaceKind,
        /// True if the user modified dimensions, shape, or openings after loading from the room.
        modified_locally: bool,
    },
}

/// Interactive tool for editing the 2D surface on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfaceEditTool {
    #[default]
    SelectMoveVertex,
    AddVertexOnEdge,
    DrawRectCutout,
    PanView,
}

impl SurfaceEditTool {
    pub const ALL: [SurfaceEditTool; 4] = [
        SurfaceEditTool::SelectMoveVertex,
        SurfaceEditTool::AddVertexOnEdge,
        SurfaceEditTool::DrawRectCutout,
        SurfaceEditTool::PanView,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SelectMoveVertex => "Przesuń narożnik / otwór",
            Self::AddVertexOnEdge => "Dodaj punkt na krawędzi",
            Self::DrawRectCutout => "Rysuj otwór (wycięcie)",
            Self::PanView => "Przesuwaj widok (Pan)",
        }
    }

    pub fn tooltip(self) -> &'static str {
        match self {
            Self::SelectMoveVertex => {
                "Przeciągnij wierzchołek wielokąta lub prostokąt otworu (drzwi/okna/wnęki) na płótnie 2D."
            }
            Self::AddVertexOnEdge => {
                "Kliknij na dowolną krawędź powierzchni, aby podzielić ją i dodać nowy narożnik."
            }
            Self::DrawRectCutout => {
                "Przeciągnij prostokąt wewnątrz powierzchni, aby wyciąć otwór (np. okno, drzwi, wnękę)."
            }
            Self::PanView => {
                "Przeciągnij lewym przyciskiem myszy (lub kółkiem/prawym przyciskiem), aby przesuwać widok."
            }
        }
    }
}

/// State for editing a 2D surface shape, vertices, and cutout openings.
#[derive(Debug, Clone)]
pub struct SurfaceEditorState {
    pub source_mode: SurfaceSourceMode,
    pub preset: SurfacePreset,
    pub openings: Vec<SurfaceOpening>,
    pub selected_vertex: Option<usize>,
    pub selected_opening: Option<usize>,
    pub active_tool: SurfaceEditTool,
    pub snap_grid_m: f32,
    pub snap_enabled: bool,
    pub surface_name: String,
    pub polygon: SurfacePolygon2D,
    pub metrics: SurfaceMetrics,
    /// Selected room when importing dimensions from the project.
    pub import_room_id: Option<RoomId>,
    /// Selected surface kind when importing dimensions from the current room in Workspace.
    pub import_surface_kind: SurfaceKind,
    /// Temporary drag start world coordinate when drawing a rectangular cutout on canvas.
    pub cutout_drag_start: Option<Vec2>,
    /// Grab offset when dragging an existing opening on canvas.
    pub opening_drag_grab_offset: Option<Vec2>,
    opening_counter: usize,
}

impl Default for SurfaceEditorState {
    fn default() -> Self {
        let preset = SurfacePreset::Rectangle {
            width: 4.0,
            height: 2.7,
        };
        let openings = Vec::new();
        let polygon = SurfacePolygon2D::from_preset_and_openings(&preset, &openings);
        let metrics = polygon.compute_metrics();
        Self {
            source_mode: SurfaceSourceMode::ManualStandalone,
            preset,
            openings,
            selected_vertex: None,
            selected_opening: None,
            active_tool: SurfaceEditTool::SelectMoveVertex,
            snap_grid_m: 0.05,
            snap_enabled: true,
            surface_name: "Własna powierzchnia (poza projektem)".to_string(),
            polygon,
            metrics,
            import_room_id: None,
            import_surface_kind: SurfaceKind::Wall(domain::WallSide::North),
            cutout_drag_start: None,
            opening_drag_grab_offset: None,
            opening_counter: 1,
        }
    }
}

impl SurfaceEditorState {
    /// Rebuild cached `SurfacePolygon2D` and `SurfaceMetrics` after any geometry change.
    pub fn recalculate(&mut self) {
        self.polygon = SurfacePolygon2D::from_preset_and_openings(&self.preset, &self.openings);
        self.metrics = self.polygon.compute_metrics();

        if let Some(idx) = self.selected_vertex
            && idx >= self.polygon.outer.len()
        {
            self.selected_vertex = None;
        }
        if let Some(idx) = self.selected_opening
            && idx >= self.openings.len()
        {
            self.selected_opening = None;
        }
    }

    /// Snap a 2D point in meters to the active grid if snapping is enabled.
    pub fn snap_point(&self, pt: Vec2) -> Vec2 {
        if self.snap_enabled && self.snap_grid_m > 1e-4 {
            let g = self.snap_grid_m;
            Vec2::new((pt.x / g).round() * g, (pt.y / g).round() * g)
        } else {
            pt
        }
    }

    /// Convert the current parametric preset into `SurfacePreset::CustomPolygon` so vertices can be freely edited.
    pub fn convert_to_custom_polygon(&mut self) {
        if !matches!(self.preset, SurfacePreset::CustomPolygon { .. }) {
            let vertices = self.preset.to_vertices();
            self.preset = SurfacePreset::CustomPolygon { vertices };
            self.mark_modified_if_from_project();
            self.recalculate();
        }
    }

    /// Mark that the user has locally modified a surface that was originally imported from a project room.
    pub fn mark_modified_if_from_project(&mut self) {
        if let SurfaceSourceMode::ProjectSurface {
            ref mut modified_locally,
            ..
        } = self.source_mode
        {
            *modified_locally = true;
        }
    }

    /// Switch back to standalone manual surface mode (detached from any project room).
    pub fn switch_to_manual_standalone(&mut self) {
        self.source_mode = SurfaceSourceMode::ManualStandalone;
        self.surface_name = "Własna powierzchnia (poza projektem)".to_string();
    }

    /// Add a new opening / cutout with sensible default dimensions.
    pub fn add_default_opening(&mut self, kind: CutoutKind) {
        let id = format!("cut_{}", self.opening_counter);
        self.opening_counter += 1;

        let bounds = self.metrics.bounds;
        let surf_w = bounds.width().max(0.5);
        let surf_h = bounds.depth().max(0.5);

        let (name, width, height, offset) = match kind {
            CutoutKind::Door => {
                let w = 0.9_f32.min(surf_w * 0.6).max(0.4);
                let h = 2.0_f32.min(surf_h * 0.85).max(0.5);
                let ox = bounds.min.x + (surf_w - w) * 0.25;
                let oy = bounds.min.y;
                (
                    format!("Drzwi {}", self.openings.len() + 1),
                    w,
                    h,
                    Vec2::new(ox, oy),
                )
            }
            CutoutKind::Window => {
                let w = 1.2_f32.min(surf_w * 0.6).max(0.4);
                let h = 1.2_f32.min(surf_h * 0.5).max(0.4);
                let ox = bounds.min.x + (surf_w - w) * 0.5;
                let oy = bounds.min.y + (surf_h - h) * 0.5;
                (
                    format!("Okno {}", self.openings.len() + 1),
                    w,
                    h,
                    Vec2::new(ox, oy),
                )
            }
            CutoutKind::Niche => {
                let w = 0.6_f32.min(surf_w * 0.5).max(0.2);
                let h = 0.4_f32.min(surf_h * 0.4).max(0.2);
                let ox = bounds.min.x + (surf_w - w) * 0.5;
                let oy = bounds.min.y + (surf_h - h) * 0.5;
                (
                    format!("Wnęka {}", self.openings.len() + 1),
                    w,
                    h,
                    Vec2::new(ox, oy),
                )
            }
            CutoutKind::Custom => {
                let w = 0.5_f32.min(surf_w * 0.5).max(0.2);
                let h = 0.5_f32.min(surf_h * 0.5).max(0.2);
                let ox = bounds.min.x + (surf_w - w) * 0.5;
                let oy = bounds.min.y + (surf_h - h) * 0.5;
                (
                    format!("Wycięcie {}", self.openings.len() + 1),
                    w,
                    h,
                    Vec2::new(ox, oy),
                )
            }
        };

        self.openings.push(SurfaceOpening {
            id,
            name,
            kind,
            offset: self.snap_point(offset),
            width,
            height,
            custom_polygon: None,
        });
        self.selected_opening = Some(self.openings.len() - 1);
        self.mark_modified_if_from_project();
        self.recalculate();
    }

    /// Add a rectangular cutout created interactively on the canvas.
    pub fn add_rect_opening(&mut self, min: Vec2, max: Vec2) {
        let size = max - min;
        if size.x < 0.05 || size.y < 0.05 {
            return;
        }
        let id = format!("cut_{}", self.opening_counter);
        self.opening_counter += 1;
        let idx = self.openings.len() + 1;
        self.openings.push(SurfaceOpening {
            id,
            name: format!("Otwór {idx}"),
            kind: CutoutKind::Niche,
            offset: min,
            width: size.x,
            height: size.y,
            custom_polygon: None,
        });
        self.selected_opening = Some(self.openings.len() - 1);
        self.mark_modified_if_from_project();
        self.recalculate();
    }

    /// Remove an opening at `index` and update selection.
    pub fn remove_opening(&mut self, index: usize) {
        if index < self.openings.len() {
            self.openings.remove(index);
            if self.selected_opening == Some(index) {
                self.selected_opening = None;
            } else if let Some(sel) = self.selected_opening
                && sel > index
            {
                self.selected_opening = Some(sel - 1);
            }
            self.mark_modified_if_from_project();
            self.recalculate();
        }
    }

    /// Import dimensions and wall openings from a project `Room` and `SurfaceKind`.
    pub fn load_from_room_surface(&mut self, room: &Room, surface: SurfaceKind) {
        self.openings.clear();
        self.selected_vertex = None;
        self.selected_opening = None;
        self.import_room_id = Some(room.id);
        self.import_surface_kind = surface;
        self.source_mode = SurfaceSourceMode::ProjectSurface {
            room_id: room.id,
            room_name: room.name.clone(),
            surface,
            modified_locally: false,
        };

        match surface {
            SurfaceKind::Floor => {
                self.surface_name = format!("{} — Podłoga", room.name);
                self.preset = SurfacePreset::Rectangle {
                    width: room.width,
                    height: room.depth,
                };
            }
            SurfaceKind::Ceiling => {
                self.surface_name = format!("{} — Sufit", room.name);
                self.preset = SurfacePreset::Rectangle {
                    width: room.width,
                    height: room.depth,
                };
            }
            SurfaceKind::Wall(side) => {
                let wall_len = room.wall_length(side);
                let wall_h = room.height;
                self.surface_name = format!("{} — {}", room.name, surface.label());
                self.preset = SurfacePreset::Rectangle {
                    width: wall_len,
                    height: wall_h,
                };

                for (i, op) in room
                    .openings
                    .iter()
                    .filter(|o| o.wall == side)
                    .enumerate()
                {
                    let kind = match op.kind {
                        OpeningKind::Door => CutoutKind::Door,
                        OpeningKind::Window => CutoutKind::Window,
                    };
                    let kind_label = match op.kind {
                        OpeningKind::Door => "Drzwi",
                        OpeningKind::Window => "Okno",
                    };
                    self.openings.push(SurfaceOpening {
                        id: op.id.to_string(),
                        name: format!("{kind_label} {}", i + 1),
                        kind,
                        offset: Vec2::new(op.offset, op.sill_height),
                        width: op.width,
                        height: op.height,
                        custom_polygon: None,
                    });
                }
            }
        }

        self.recalculate();
    }
}

/// State for configuring tile layout, offcut reuse, and visual overlays.
#[derive(Debug, Clone)]
pub struct TileEditorState {
    pub config: TileConfig,
    pub result: TileCalculationResult,
    pub dirty: bool,
    pub show_tiles_overlay: bool,
    pub highlight_uncut_green: bool,
    pub highlight_density_yellow: bool,
    pub show_protruding_cuts: bool,
    pub show_dimensions: bool,
    pub show_grid: bool,
}

impl Default for TileEditorState {
    fn default() -> Self {
        Self {
            config: TileConfig::default(),
            result: TileCalculationResult::default(),
            dirty: true,
            show_tiles_overlay: true,
            highlight_uncut_green: true,
            highlight_density_yellow: true,
            show_protruding_cuts: true,
            show_dimensions: true,
            show_grid: true,
        }
    }
}

impl TileEditorState {
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn recalculate(&mut self, surface: &SurfacePolygon2D) {
        self.result = calculate_tile_layout(surface, &self.config);
        self.dirty = false;
    }

    /// Center the tile grid origin on the surface bounding box so border cuts are symmetrical.
    pub fn center_tiles_on_surface(&mut self, surface: &SurfacePolygon2D) {
        let metrics = surface.compute_metrics();
        let surf_w = metrics.bounds.width();
        let surf_h = metrics.bounds.depth();
        let (tile_w, tile_h) = self.config.shape.bounding_dims_m();
        let grout_m = (self.config.grout_mm * 0.001).max(0.0);
        let pitch_x = (tile_w + grout_m).max(0.01);
        let pitch_y = (tile_h + grout_m).max(0.01);

        // Compute remainder so left/right and bottom/top margins match:
        let rem_x = surf_w.rem_euclid(pitch_x);
        let rem_y = surf_h.rem_euclid(pitch_y);

        // Center either on tile center or tile joint to avoid tiny slivers (< half tile):
        let mut offset_x = (rem_x - pitch_x) * 0.5;
        let mut offset_y = (rem_y - pitch_y) * 0.5;
        if offset_x.abs() < pitch_x * 0.25 {
            offset_x += pitch_x * 0.5;
        }
        if offset_y.abs() < pitch_y * 0.25 {
            offset_y += pitch_y * 0.5;
        }

        self.config.origin_offset = Vec2::new(
            (offset_x * 1000.0).round() / 1000.0,
            (offset_y * 1000.0).round() / 1000.0,
        );
        self.recalculate(surface);
    }

    /// Search nearby grid origin offsets to minimize aesthetic warnings, sliver cuts, and waste.
    pub fn apply_aesthetic_offset_suggestion(&mut self, surface: &SurfacePolygon2D) {
        let (tile_w, tile_h) = self.config.shape.bounding_dims_m();
        let grout_m = (self.config.grout_mm * 0.001).max(0.0);
        let pitch_x = (tile_w + grout_m).max(0.02);
        let pitch_y = (tile_h + grout_m).max(0.02);

        let steps = [0.0_f32, 0.2, 0.35, 0.5, 0.65, 0.8];
        let mut best_offset = self.config.origin_offset;
        let mut best_score = score_layout(&self.result);
        let mut improved = false;

        for &sx in &steps {
            for &sy in &steps {
                let candidate_offset = Vec2::new(
                    ((sx * pitch_x) * 1000.0).round() / 1000.0,
                    ((sy * pitch_y) * 1000.0).round() / 1000.0,
                );
                let mut probe_cfg = self.config.clone();
                probe_cfg.origin_offset = candidate_offset;
                let probe_res = calculate_tile_layout(surface, &probe_cfg);
                let score = score_layout(&probe_res);
                if score < best_score {
                    best_score = score;
                    best_offset = candidate_offset;
                    improved = true;
                }
            }
        }

        if improved {
            self.config.origin_offset = best_offset;
            self.recalculate(surface);
        } else {
            // Fallback to symmetric centering on the surface
            self.center_tiles_on_surface(surface);
        }
    }
}

/// Lower score is better: prioritizes fewer warning zones, fewer slivers, and fewer cut pieces.
fn score_layout(res: &TileCalculationResult) -> (usize, usize, usize, i32) {
    let sliver_count = res.tiles.iter().filter(|t| t.is_sliver).count();
    let warning_count = res.warnings.len();
    let cut_count = res.summary.cut_pieces_count;
    let net_needed = res.summary.net_tiles_needed as i32;
    (sliver_count, warning_count, cut_count, net_needed)
}

/// Top-level Bevy resource holding state for the Calculators tab.
#[derive(Resource, Default)]
pub struct CalculatorUiState {
    pub surface_editor: SurfaceEditorState,
    pub tile_editor: TileEditorState,
    pub canvas_view: CanvasViewport2D,
}

impl CalculatorUiState {
    /// Ensure both surface polygon metrics and tile layout calculations are up to date.
    pub fn ensure_up_to_date(&mut self) {
        if self.surface_editor.polygon.outer.is_empty() {
            self.surface_editor.recalculate();
            self.tile_editor.dirty = true;
        }
        if self.tile_editor.dirty {
            self.tile_editor.recalculate(&self.surface_editor.polygon);
        }
    }
}
