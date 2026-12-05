//! Interactive 2D viewport for rendering and editing surfaces, cutouts, tile layouts,
//! green uncut highlights, protruding cut outlines, and yellow cut-density warning zones.

use bevy_egui::egui::{
    self, Align2, Color32, CornerRadius, FontId, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2 as EguiVec2,
};
use calculators::{PlacedTileKind, SurfacePreset};
use glam::Vec2;

use crate::calculators::editor_state::{SurfaceEditTool, SurfaceEditorState, TileEditorState};

/// 2D pan and zoom state for the metric surface/tile canvas.
#[derive(Debug, Clone)]
pub struct CanvasViewport2D {
    pub pan_offset: EguiVec2,
    pub zoom_px_per_m: f32,
    pub needs_auto_fit: bool,
}

impl Default for CanvasViewport2D {
    fn default() -> Self {
        Self {
            pan_offset: EguiVec2::ZERO,
            zoom_px_per_m: 120.0,
            needs_auto_fit: true,
        }
    }
}

impl CanvasViewport2D {
    /// Convert a 2D world point in meters (X right, Y up) to screen coordinates.
    pub fn world_to_screen(&self, pt: Vec2, rect: Rect) -> Pos2 {
        let center = rect.center() + self.pan_offset;
        Pos2::new(
            center.x + pt.x * self.zoom_px_per_m,
            center.y - pt.y * self.zoom_px_per_m,
        )
    }

    /// Convert a screen position to 2D world coordinates in meters (X right, Y up).
    pub fn screen_to_world(&self, pos: Pos2, rect: Rect) -> Vec2 {
        let center = rect.center() + self.pan_offset;
        let z = self.zoom_px_per_m.max(1.0);
        Vec2::new((pos.x - center.x) / z, (center.y - pos.y) / z)
    }

    /// Fit the given world-space bounding box into `rect` with comfortable margins for toolbars.
    pub fn fit_to_bounds(&mut self, bounds: geometry::Aabb2, rect: Rect) {
        let w = bounds.width().max(0.25);
        let h = bounds.depth().max(0.25);
        let avail_w = (rect.width() - 140.0).max(80.0);
        let avail_h = (rect.height() - 170.0).max(80.0);
        self.zoom_px_per_m = (avail_w / w).min(avail_h / h).clamp(20.0, 600.0);

        let mid = (bounds.min + bounds.max) * 0.5;
        self.pan_offset = EguiVec2::new(
            -mid.x * self.zoom_px_per_m,
            mid.y * self.zoom_px_per_m + 18.0,
        );
        self.needs_auto_fit = false;
    }
}

/// Render the interactive 2D surface and tile canvas.
/// Returns `true` if the surface geometry or cutouts were modified interactively by the user.
pub fn draw_surface_and_tile_canvas(
    ui: &mut Ui,
    surface_editor: &mut SurfaceEditorState,
    tile_editor: &mut TileEditorState,
    viewport: &mut CanvasViewport2D,
    show_tile_layer: bool,
) -> bool {
    let mut geometry_modified = false;

    let avail = ui.available_size_before_wrap();
    let canvas_size = EguiVec2::new(avail.x.max(200.0), avail.y.max(220.0));
    let (rect, response) = ui.allocate_exact_size(canvas_size, Sense::click_and_drag());

    if viewport.needs_auto_fit && rect.width() > 40.0 && rect.height() > 40.0 {
        viewport.fit_to_bounds(surface_editor.metrics.bounds, rect);
    }

    let painter = ui.painter_at(rect);

    // 1. Background fill
    painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(19, 22, 28));

    // 2. Handle zoom & pan input
    handle_canvas_navigation(ui, &response, rect, surface_editor.active_tool, viewport);

    // 3. Architectural metric grid
    if tile_editor.show_grid {
        draw_metric_grid(&painter, rect, viewport);
    }

    // 4. Outer surface base fill
    let outer_pts = &surface_editor.polygon.outer;
    if outer_pts.len() >= 3 {
        draw_filled_polygon_world(
            &painter,
            rect,
            viewport,
            outer_pts,
            Color32::from_rgba_unmultiplied(46, 52, 66, 210),
        );
    }

    // 5. Tile layout overlay
    let mut hovered_tile_info: Option<String> = None;
    let pointer_pos = response.hover_pos();
    let pointer_world = pointer_pos.map(|p| viewport.screen_to_world(p, rect));

    if show_tile_layer && tile_editor.show_tiles_overlay {
        hovered_tile_info = draw_tiles_layer(
            &painter,
            rect,
            viewport,
            tile_editor,
            pointer_world,
        );
    }

    // 6. Cutouts / Openings (with diagonal hatching & dimension labels)
    draw_openings_layer(&painter, rect, viewport, surface_editor);

    // 7. Aesthetic high cut-density warning zones (yellow overlay + badges)
    let mut hovered_warning_info: Option<(String, String)> = None;
    if show_tile_layer && tile_editor.highlight_density_yellow && !tile_editor.result.warnings.is_empty() {
        hovered_warning_info = draw_aesthetic_warnings_layer(
            &painter,
            rect,
            viewport,
            tile_editor,
            pointer_pos,
        );
    }

    // 8. Outer polygon crisp border & edge length labels
    if outer_pts.len() >= 2 {
        draw_surface_boundary_and_dimensions(
            &painter,
            rect,
            viewport,
            surface_editor,
            tile_editor.show_dimensions,
        );
    }

    // 9. Interactive vertex / edge / cutout editing on canvas
    let toolbar_exclusion_height = 68.0;
    let pointer_in_toolbar = pointer_pos
        .is_some_and(|p| p.y <= rect.min.y + toolbar_exclusion_height);
    if !pointer_in_toolbar {
        if handle_interactive_surface_editing(
            &painter,
            &response,
            rect,
            viewport,
            surface_editor,
        ) {
            geometry_modified = true;
            tile_editor.mark_dirty();
        }
    } else {
        // Still draw vertex handles even when hovering the top toolbar
        draw_vertex_handles(&painter, rect, viewport, surface_editor, None);
    }

    // 10. Scale ruler at bottom-left
    draw_scale_bar(&painter, rect, viewport);

    // 11. Hover tooltips for tiles or aesthetic warning badges
    if let Some((msg, suggestion)) = hovered_warning_info {
        response.clone().on_hover_ui_at_pointer(|ui| {
            ui.set_max_width(320.0);
            ui.colored_label(
                Color32::from_rgb(255, 215, 45),
                egui::RichText::new("⚠ Strefa dużego zagęszczenia docinek").strong(),
            );
            ui.label(&msg);
            if !suggestion.is_empty() {
                ui.separator();
                ui.colored_label(
                    Color32::from_rgb(130, 220, 160),
                    format!("Wskazówka: {suggestion}"),
                );
            }
        });
    } else if let Some(tile_tip) = hovered_tile_info {
        response.clone().on_hover_ui_at_pointer(|ui| {
            ui.label(tile_tip);
        });
    }

    // 12. Top overlay toolbar + color legend inside canvas
    draw_canvas_top_overlay(
        ui,
        rect,
        surface_editor,
        tile_editor,
        viewport,
        show_tile_layer,
        &mut geometry_modified,
    );

    // Outer frame border
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, Color32::from_rgb(55, 62, 76)),
        StrokeKind::Inside,
    );

    geometry_modified
}

fn handle_canvas_navigation(
    ui: &Ui,
    response: &egui::Response,
    rect: Rect,
    active_tool: SurfaceEditTool,
    viewport: &mut CanvasViewport2D,
) {
    // Zoom around cursor with scroll wheel
    if response.hovered() {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.01 {
            let cursor_pos = response.hover_pos().unwrap_or_else(|| rect.center());
            let world_before = viewport.screen_to_world(cursor_pos, rect);
            let factor = (scroll_y * 0.0025).exp();
            viewport.zoom_px_per_m = (viewport.zoom_px_per_m * factor).clamp(15.0, 800.0);
            let screen_after = viewport.world_to_screen(world_before, rect);
            viewport.pan_offset += cursor_pos - screen_after;
        }
    }

    // Pan with MMB, RMB, Space+LMB, or PanView tool
    let space_down = ui.input(|i| i.key_down(egui::Key::Space));
    let pan_drag = response.dragged_by(egui::PointerButton::Middle)
        || response.dragged_by(egui::PointerButton::Secondary)
        || (response.dragged_by(egui::PointerButton::Primary)
            && (active_tool == SurfaceEditTool::PanView || space_down));

    if pan_drag {
        viewport.pan_offset += response.drag_delta();
    }
}

fn draw_metric_grid(painter: &Painter, rect: Rect, viewport: &CanvasViewport2D) {
    let min_world = viewport.screen_to_world(Pos2::new(rect.min.x, rect.max.y), rect);
    let max_world = viewport.screen_to_world(Pos2::new(rect.max.x, rect.min.y), rect);

    let min_x = min_world.x.min(max_world.x);
    let max_x = min_world.x.max(max_world.x);
    let min_y = min_world.y.min(max_world.y);
    let max_y = min_world.y.max(max_world.y);

    // 0.1m minor grid when zoomed in enough
    if viewport.zoom_px_per_m >= 55.0 {
        let step = 0.1_f32;
        let stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 9));
        let start_ix = (min_x / step).floor() as i32;
        let end_ix = (max_x / step).ceil() as i32;
        if (end_ix - start_ix) <= 400 {
            for ix in start_ix..=end_ix {
                let x = ix as f32 * step;
                let sx = viewport.world_to_screen(Vec2::new(x, 0.0), rect).x;
                painter.line_segment([Pos2::new(sx, rect.min.y), Pos2::new(sx, rect.max.y)], stroke);
            }
        }
        let start_iy = (min_y / step).floor() as i32;
        let end_iy = (max_y / step).ceil() as i32;
        if (end_iy - start_iy) <= 400 {
            for iy in start_iy..=end_iy {
                let y = iy as f32 * step;
                let sy = viewport.world_to_screen(Vec2::new(0.0, y), rect).y;
                painter.line_segment([Pos2::new(rect.min.x, sy), Pos2::new(rect.max.x, sy)], stroke);
            }
        }
    }

    // 0.5m medium grid
    if viewport.zoom_px_per_m >= 18.0 {
        let step = 0.5_f32;
        let stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18));
        let start_ix = (min_x / step).floor() as i32;
        let end_ix = (max_x / step).ceil() as i32;
        if (end_ix - start_ix) <= 300 {
            for ix in start_ix..=end_ix {
                let x = ix as f32 * step;
                let sx = viewport.world_to_screen(Vec2::new(x, 0.0), rect).x;
                painter.line_segment([Pos2::new(sx, rect.min.y), Pos2::new(sx, rect.max.y)], stroke);
            }
        }
        let start_iy = (min_y / step).floor() as i32;
        let end_iy = (max_y / step).ceil() as i32;
        if (end_iy - start_iy) <= 300 {
            for iy in start_iy..=end_iy {
                let y = iy as f32 * step;
                let sy = viewport.world_to_screen(Vec2::new(0.0, y), rect).y;
                painter.line_segment([Pos2::new(rect.min.x, sy), Pos2::new(rect.max.x, sy)], stroke);
            }
        }
    }

    // 1.0m major grid
    {
        let step = 1.0_f32;
        let stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 32));
        let start_ix = (min_x / step).floor() as i32;
        let end_ix = (max_x / step).ceil() as i32;
        if (end_ix - start_ix) <= 250 {
            for ix in start_ix..=end_ix {
                let x = ix as f32 * step;
                let sx = viewport.world_to_screen(Vec2::new(x, 0.0), rect).x;
                painter.line_segment([Pos2::new(sx, rect.min.y), Pos2::new(sx, rect.max.y)], stroke);
            }
        }
        let start_iy = (min_y / step).floor() as i32;
        let end_iy = (max_y / step).ceil() as i32;
        if (end_iy - start_iy) <= 250 {
            for iy in start_iy..=end_iy {
                let y = iy as f32 * step;
                let sy = viewport.world_to_screen(Vec2::new(0.0, y), rect).y;
                painter.line_segment([Pos2::new(rect.min.x, sy), Pos2::new(rect.max.x, sy)], stroke);
            }
        }
    }

    // World origin (0,0) reference axes
    let origin_screen = viewport.world_to_screen(Vec2::ZERO, rect);
    let axis_stroke = Stroke::new(1.2, Color32::from_rgba_unmultiplied(110, 145, 200, 75));
    if origin_screen.x >= rect.min.x && origin_screen.x <= rect.max.x {
        painter.line_segment(
            [
                Pos2::new(origin_screen.x, rect.min.y),
                Pos2::new(origin_screen.x, rect.max.y),
            ],
            axis_stroke,
        );
    }
    if origin_screen.y >= rect.min.y && origin_screen.y <= rect.max.y {
        painter.line_segment(
            [
                Pos2::new(rect.min.x, origin_screen.y),
                Pos2::new(rect.max.x, origin_screen.y),
            ],
            axis_stroke,
        );
    }
}

fn draw_tiles_layer(
    painter: &Painter,
    rect: Rect,
    viewport: &CanvasViewport2D,
    tile_editor: &TileEditorState,
    pointer_world: Option<Vec2>,
) -> Option<String> {
    let mut hovered_info = None;

    // First pass: draw protruding raw tile outlines for cut tiles when enabled
    if tile_editor.show_protruding_cuts {
        for tile in &tile_editor.result.tiles {
            if tile.raw_polygon.len() < 3 {
                continue;
            }
            match tile.kind {
                PlacedTileKind::FullUncut => {}
                PlacedTileKind::CutPrimary => {
                    draw_dashed_polygon_world(
                        painter,
                        rect,
                        viewport,
                        &tile.raw_polygon,
                        Stroke::new(1.1, Color32::from_rgba_unmultiplied(240, 115, 65, 165)),
                        6.0,
                        4.0,
                    );
                }
                PlacedTileKind::CutReusedFromOffcut { .. } => {
                    draw_dashed_polygon_world(
                        painter,
                        rect,
                        viewport,
                        &tile.raw_polygon,
                        Stroke::new(1.1, Color32::from_rgba_unmultiplied(85, 205, 215, 145)),
                        5.0,
                        4.0,
                    );
                }
            }
        }
    }

    // Second pass: draw clipped tile fragments inside the surface
    for tile in &tile_editor.result.tiles {
        let (fill_color, mut border_stroke) = match tile.kind {
            PlacedTileKind::FullUncut => {
                if tile_editor.highlight_uncut_green {
                    (
                        Color32::from_rgba_unmultiplied(40, 175, 90, 155),
                        Stroke::new(1.3, Color32::from_rgb(80, 230, 130)),
                    )
                } else {
                    (
                        Color32::from_rgba_unmultiplied(110, 125, 145, 135),
                        Stroke::new(1.0, Color32::from_rgb(165, 180, 200)),
                    )
                }
            }
            PlacedTileKind::CutPrimary => (
                Color32::from_rgba_unmultiplied(95, 135, 175, 155),
                Stroke::new(1.2, Color32::from_rgb(140, 185, 230)),
            ),
            PlacedTileKind::CutReusedFromOffcut { .. } => (
                Color32::from_rgba_unmultiplied(55, 165, 175, 165),
                Stroke::new(1.3, Color32::from_rgb(95, 220, 230)),
            ),
        };

        if tile.is_sliver {
            border_stroke = Stroke::new(1.8, Color32::from_rgb(255, 120, 70));
        }

        let fragments: &[Vec<Vec2>] = if !tile.clipped_fragments.is_empty() {
            &tile.clipped_fragments
        } else {
            std::slice::from_ref(&tile.raw_polygon)
        };

        for frag in fragments {
            if frag.len() < 3 {
                continue;
            }
            draw_filled_polygon_world(painter, rect, viewport, frag, fill_color);
            draw_closed_stroke_world(painter, rect, viewport, frag, border_stroke);

            // Check hover
            if hovered_info.is_none()
                && let Some(pw) = pointer_world
                && point_in_poly(pw, frag)
            {
                let status_str = match tile.kind {
                    PlacedTileKind::FullUncut => "Pełna płytka (bez cięcia)".to_string(),
                    PlacedTileKind::CutPrimary => "Docinka z nowej płytki".to_string(),
                    PlacedTileKind::CutReusedFromOffcut { source_tile_index } => {
                        format!("Docinka z odzysku (z odpadu płytki #{source_tile_index})")
                    }
                };
                let sliver_note = if tile.is_sliver {
                    "\n⚠ Wąski pasek (sliver) — trudny w docince!"
                } else {
                    ""
                };
                hovered_info = Some(format!(
                    "Płytka #{}\nStatus: {}\nPokrycie: {:.0}% ({:.3} m²)\nMin. wymiar docinki: {:.1} cm{}",
                    tile.index + 1,
                    status_str,
                    tile.coverage_ratio * 100.0,
                    tile.covered_area_m2,
                    tile.min_cut_dimension_m * 100.0,
                    sliver_note
                ));
            }
        }

        // Draw offcut reuse indicator label on `CutReusedFromOffcut` tiles when zoomed in enough
        if let PlacedTileKind::CutReusedFromOffcut { source_tile_index } = tile.kind
            && viewport.zoom_px_per_m >= 50.0
            && let Some(first_frag) = fragments.first()
            && first_frag.len() >= 3
        {
            let centroid = polygon_centroid(first_frag);
            let screen_pt = viewport.world_to_screen(centroid, rect);
            if rect.contains(screen_pt) {
                let label = format!("↺#{}", source_tile_index + 1);
                painter.text(
                    screen_pt,
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(10.5),
                    Color32::from_rgb(225, 255, 255),
                );
            }
        }
    }

    hovered_info
}

fn draw_openings_layer(
    painter: &Painter,
    rect: Rect,
    viewport: &CanvasViewport2D,
    surface_editor: &SurfaceEditorState,
) {
    for (idx, opening) in surface_editor.openings.iter().enumerate() {
        let poly = opening.polygon();
        if poly.len() < 3 {
            continue;
        }
        let is_selected = surface_editor.selected_opening == Some(idx);

        // Dark cutout interior
        draw_filled_polygon_world(
            painter,
            rect,
            viewport,
            &poly,
            Color32::from_rgba_unmultiplied(18, 20, 26, 235),
        );

        // Diagonal hatching inside opening bounding box in screen space
        let mut min_s = Pos2::new(f32::INFINITY, f32::INFINITY);
        let mut max_s = Pos2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for &pt in &poly {
            let sp = viewport.world_to_screen(pt, rect);
            min_s.x = min_s.x.min(sp.x);
            min_s.y = min_s.y.min(sp.y);
            max_s.x = max_s.x.max(sp.x);
            max_s.y = max_s.y.max(sp.y);
        }
        let clip_rect = Rect::from_min_max(min_s, max_s).intersect(rect);
        if clip_rect.width() > 4.0 && clip_rect.height() > 4.0 {
            let hatch_painter = painter.with_clip_rect(clip_rect);
            let hatch_stroke = Stroke::new(
                1.0,
                if is_selected {
                    Color32::from_rgba_unmultiplied(245, 175, 70, 120)
                } else {
                    Color32::from_rgba_unmultiplied(190, 110, 95, 95)
                },
            );
            let step = 12.0_f32;
            let span = clip_rect.width() + clip_rect.height();
            let mut offset = -clip_rect.height();
            while offset <= span {
                let p0 = Pos2::new(clip_rect.min.x + offset, clip_rect.max.y);
                let p1 = Pos2::new(
                    clip_rect.min.x + offset + clip_rect.height(),
                    clip_rect.min.y,
                );
                hatch_painter.line_segment([p0, p1], hatch_stroke);
                offset += step;
            }
        }

        // Opening border
        let border_stroke = if is_selected {
            Stroke::new(2.2, Color32::from_rgb(255, 185, 60))
        } else {
            Stroke::new(1.5, Color32::from_rgb(215, 105, 90))
        };
        draw_closed_stroke_world(painter, rect, viewport, &poly, border_stroke);

        // Opening label + dimensions
        let center_world = polygon_centroid(&poly);
        let center_screen = viewport.world_to_screen(center_world, rect);
        if rect.contains(center_screen) {
            let label = format!(
                "{}\n{:.2} × {:.2} m",
                opening.name, opening.width, opening.height
            );
            let galley = painter.layout_no_wrap(
                label,
                FontId::proportional(11.0),
                Color32::from_rgb(245, 225, 220),
            );
            let pill = Rect::from_center_size(
                center_screen,
                galley.size() + EguiVec2::new(10.0, 6.0),
            );
            painter.rect_filled(
                pill,
                CornerRadius::same(4),
                Color32::from_rgba_unmultiplied(28, 22, 26, 215),
            );
            painter.galley(
                pill.min + EguiVec2::new(5.0, 3.0),
                galley,
                Color32::WHITE,
            );
        }
    }
}

fn draw_aesthetic_warnings_layer(
    painter: &Painter,
    rect: Rect,
    viewport: &CanvasViewport2D,
    tile_editor: &TileEditorState,
    pointer_pos: Option<Pos2>,
) -> Option<(String, String)> {
    let mut hovered_warning = None;
    let pointer_world = pointer_pos.map(|p| viewport.screen_to_world(p, rect));
    let fill_color = Color32::from_rgba_unmultiplied(245, 195, 35, 38);
    let fill_color_hovered = Color32::from_rgba_unmultiplied(245, 195, 35, 72);
    let border_stroke = Stroke::new(1.5, Color32::from_rgba_unmultiplied(245, 205, 45, 185));

    for warning in &tile_editor.result.warnings {
        let is_zone_hovered = pointer_world.is_some_and(|pw| {
            if warning.highlight_polygon.len() >= 3 {
                point_in_poly(pw, &warning.highlight_polygon)
            } else {
                pw.distance(warning.center) <= warning.radius_m.max(0.15)
            }
        });

        let active_fill = if is_zone_hovered {
            fill_color_hovered
        } else {
            fill_color
        };

        if warning.highlight_polygon.len() >= 3 {
            draw_filled_polygon_world(
                painter,
                rect,
                viewport,
                &warning.highlight_polygon,
                active_fill,
            );
            draw_dashed_polygon_world(
                painter,
                rect,
                viewport,
                &warning.highlight_polygon,
                border_stroke,
                7.0,
                4.0,
            );
        } else {
            let center_s = viewport.world_to_screen(warning.center, rect);
            let radius_px = (warning.radius_m * viewport.zoom_px_per_m).max(16.0);
            painter.circle(center_s, radius_px, active_fill, border_stroke);
        }

        // Small compact marker icon (!) instead of an intrusive text banner covering the canvas
        let badge_world = if warning.highlight_polygon.len() >= 3 {
            polygon_centroid(&warning.highlight_polygon)
        } else {
            warning.center
        };
        let badge_pos = viewport.world_to_screen(badge_world, rect);
        if rect.contains(badge_pos) {
            let marker_radius = 9.5;
            painter.circle(
                badge_pos,
                marker_radius,
                Color32::from_rgba_unmultiplied(245, 200, 35, 215),
                Stroke::new(1.2, Color32::from_rgb(55, 40, 0)),
            );
            painter.text(
                badge_pos,
                Align2::CENTER_CENTER,
                "!",
                FontId::proportional(11.5),
                Color32::from_rgb(25, 20, 5),
            );

            let badge_hovered = pointer_pos
                .is_some_and(|pp| pp.distance(badge_pos) <= marker_radius + 5.0);
            if is_zone_hovered || badge_hovered {
                hovered_warning = Some((warning.message.clone(), warning.suggestion.clone()));
            }
        }
    }

    hovered_warning
}

fn draw_surface_boundary_and_dimensions(
    painter: &Painter,
    rect: Rect,
    viewport: &CanvasViewport2D,
    surface_editor: &SurfaceEditorState,
    show_dimensions: bool,
) {
    let outer = &surface_editor.polygon.outer;
    let boundary_stroke = Stroke::new(2.2, Color32::from_rgb(225, 234, 248));
    draw_closed_stroke_world(painter, rect, viewport, outer, boundary_stroke);

    if !show_dimensions {
        return;
    }

    let ccw = calculators::polygon_area_signed(outer) >= 0.0;
    for edge in &surface_editor.metrics.edges {
        if edge.length_m < 0.01 {
            continue;
        }
        let p0 = viewport.world_to_screen(edge.start, rect);
        let p1 = viewport.world_to_screen(edge.end, rect);
        let seg = p1 - p0;
        let seg_len_px = seg.length();
        if seg_len_px < 28.0 {
            continue;
        }

        // Compute outward normal in screen space
        let dir_world = (edge.end - edge.start).normalize_or_zero();
        let outward_world = if ccw {
            Vec2::new(dir_world.y, -dir_world.x)
        } else {
            Vec2::new(-dir_world.y, dir_world.x)
        };
        let outward_screen = EguiVec2::new(outward_world.x, -outward_world.y);

        let mid_screen = Pos2::new((p0.x + p1.x) * 0.5, (p0.y + p1.y) * 0.5)
            + outward_screen * 18.0;

        if !rect.contains(mid_screen) {
            continue;
        }

        let label = format!("{:.2} m ({:.0} cm)", edge.length_m, edge.length_m * 100.0);
        let galley = painter.layout_no_wrap(
            label,
            FontId::proportional(11.0),
            Color32::from_rgb(220, 232, 250),
        );
        let bg_rect = Rect::from_center_size(mid_screen, galley.size() + EguiVec2::new(8.0, 4.0));
        painter.rect_filled(
            bg_rect,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(18, 23, 33, 215),
        );
        painter.rect_stroke(
            bg_rect,
            CornerRadius::same(4),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(90, 115, 155, 140)),
            StrokeKind::Inside,
        );
        painter.galley(bg_rect.min + EguiVec2::new(4.0, 2.0), galley, Color32::WHITE);
    }
}

fn handle_interactive_surface_editing(
    painter: &Painter,
    response: &egui::Response,
    rect: Rect,
    viewport: &CanvasViewport2D,
    surface_editor: &mut SurfaceEditorState,
) -> bool {
    let mut modified = false;
    let pointer_pos = response.hover_pos().or_else(|| response.interact_pointer_pos());
    let hit_radius_px = 11.0_f32;

    // Find hovered vertex
    let hovered_vertex = pointer_pos.and_then(|pp| {
        surface_editor
            .polygon
            .outer
            .iter()
            .enumerate()
            .filter_map(|(i, &v)| {
                let sp = viewport.world_to_screen(v, rect);
                let dist = sp.distance(pp);
                if dist <= hit_radius_px {
                    Some((i, dist))
                } else {
                    None
                }
            })
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i)
    });

    match surface_editor.active_tool {
        SurfaceEditTool::SelectMoveVertex => {
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(pp) = response.interact_pointer_pos()
            {
                if let Some(v_idx) = hovered_vertex {
                    surface_editor.selected_vertex = Some(v_idx);
                    surface_editor.selected_opening = None;
                    surface_editor.opening_drag_grab_offset = None;
                } else {
                    let pw = viewport.screen_to_world(pp, rect);
                    let mut hit_opening = None;
                    for (i, op) in surface_editor.openings.iter().enumerate().rev() {
                        if point_in_poly(pw, &op.polygon()) {
                            hit_opening = Some((i, pw - op.offset));
                            break;
                        }
                    }
                    if let Some((o_idx, grab)) = hit_opening {
                        surface_editor.selected_opening = Some(o_idx);
                        surface_editor.selected_vertex = None;
                        surface_editor.opening_drag_grab_offset = Some(grab);
                    } else {
                        surface_editor.selected_vertex = None;
                        surface_editor.opening_drag_grab_offset = None;
                    }
                }
            } else if response.clicked_by(egui::PointerButton::Primary)
                && let Some(pp) = response.interact_pointer_pos()
            {
                if let Some(v_idx) = hovered_vertex {
                    surface_editor.selected_vertex = Some(v_idx);
                    surface_editor.selected_opening = None;
                } else {
                    let pw = viewport.screen_to_world(pp, rect);
                    surface_editor.selected_opening = surface_editor
                        .openings
                        .iter()
                        .enumerate()
                        .rev()
                        .find(|(_, op)| point_in_poly(pw, &op.polygon()))
                        .map(|(i, _)| i);
                }
            }

            if response.dragged_by(egui::PointerButton::Primary)
                && let Some(pp) = response.interact_pointer_pos()
            {
                let pw = viewport.screen_to_world(pp, rect);
                if let Some(v_idx) = surface_editor.selected_vertex {
                    surface_editor.convert_to_custom_polygon();
                    let snapped = surface_editor.snap_point(pw);
                    if let SurfacePreset::CustomPolygon { ref mut vertices } = surface_editor.preset
                        && let Some(slot) = vertices.get_mut(v_idx)
                        && (*slot - snapped).length_squared() > 1e-7
                    {
                        *slot = snapped;
                        surface_editor.recalculate();
                        modified = true;
                    }
                } else if let (Some(o_idx), Some(grab)) = (
                    surface_editor.selected_opening,
                    surface_editor.opening_drag_grab_offset,
                ) {
                    let new_offset = surface_editor.snap_point(pw - grab);
                    if let Some(op) = surface_editor.openings.get_mut(o_idx)
                        && (op.offset - new_offset).length_squared() > 1e-7
                    {
                        op.offset = new_offset;
                        surface_editor.recalculate();
                        modified = true;
                    }
                }
            }

            if response.drag_stopped() {
                surface_editor.opening_drag_grab_offset = None;
            }
        }
        SurfaceEditTool::AddVertexOnEdge => {
            if let Some(pp) = pointer_pos
                && let Some((edge_idx, proj_world, dist_px)) =
                    closest_edge_projection(&surface_editor.polygon.outer, pp, rect, viewport)
                && dist_px <= 16.0
            {
                let snapped_world = surface_editor.snap_point(proj_world);
                let sp = viewport.world_to_screen(snapped_world, rect);
                painter.circle(
                    sp,
                    7.0,
                    Color32::from_rgb(70, 225, 135),
                    Stroke::new(2.0, Color32::WHITE),
                );

                if response.clicked_by(egui::PointerButton::Primary) {
                    surface_editor.convert_to_custom_polygon();
                    if let SurfacePreset::CustomPolygon { ref mut vertices } = surface_editor.preset
                    {
                        let insert_at = (edge_idx + 1).min(vertices.len());
                        vertices.insert(insert_at, snapped_world);
                        surface_editor.selected_vertex = Some(insert_at);
                        surface_editor.active_tool = SurfaceEditTool::SelectMoveVertex;
                        surface_editor.recalculate();
                        modified = true;
                    }
                }
            }
        }
        SurfaceEditTool::DrawRectCutout => {
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(pp) = response.interact_pointer_pos()
            {
                let pw = surface_editor.snap_point(viewport.screen_to_world(pp, rect));
                surface_editor.cutout_drag_start = Some(pw);
            }

            if let (Some(start_w), Some(pp)) =
                (surface_editor.cutout_drag_start, response.interact_pointer_pos())
            {
                let cur_w = surface_editor.snap_point(viewport.screen_to_world(pp, rect));
                let min_w = start_w.min(cur_w);
                let max_w = start_w.max(cur_w);
                let p0 = viewport.world_to_screen(Vec2::new(min_w.x, max_w.y), rect);
                let p1 = viewport.world_to_screen(Vec2::new(max_w.x, min_w.y), rect);
                let preview_rect = Rect::from_two_pos(p0, p1);
                painter.rect_filled(
                    preview_rect,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(245, 130, 85, 65),
                );
                painter.rect_stroke(
                    preview_rect,
                    CornerRadius::ZERO,
                    Stroke::new(1.8, Color32::from_rgb(255, 165, 90)),
                    StrokeKind::Inside,
                );

                if response.drag_stopped() {
                    surface_editor.cutout_drag_start = None;
                    if (max_w.x - min_w.x) >= 0.05 && (max_w.y - min_w.y) >= 0.05 {
                        surface_editor.add_rect_opening(min_w, max_w);
                        surface_editor.active_tool = SurfaceEditTool::SelectMoveVertex;
                        modified = true;
                    }
                }
            }
        }
        SurfaceEditTool::PanView => {}
    }

    draw_vertex_handles(painter, rect, viewport, surface_editor, hovered_vertex);

    modified
}

fn draw_vertex_handles(
    painter: &Painter,
    rect: Rect,
    viewport: &CanvasViewport2D,
    surface_editor: &SurfaceEditorState,
    hovered_vertex: Option<usize>,
) {
    for (i, &v) in surface_editor.polygon.outer.iter().enumerate() {
        let sp = viewport.world_to_screen(v, rect);
        if !rect.contains(sp) {
            continue;
        }
        let is_selected = surface_editor.selected_vertex == Some(i);
        let is_hovered = hovered_vertex == Some(i);
        let radius = if is_selected || is_hovered { 6.5 } else { 4.8 };
        let fill = if is_selected {
            Color32::from_rgb(255, 195, 55)
        } else if is_hovered {
            Color32::from_rgb(110, 210, 255)
        } else {
            Color32::from_rgb(65, 145, 230)
        };
        painter.circle(sp, radius, fill, Stroke::new(1.5, Color32::WHITE));
    }
}

fn draw_scale_bar(painter: &Painter, rect: Rect, viewport: &CanvasViewport2D) {
    let candidates = [0.1_f32, 0.2, 0.5, 1.0, 2.0, 5.0];
    let mut chosen_m = 1.0_f32;
    for &c in &candidates {
        let px = c * viewport.zoom_px_per_m;
        if (50.0..=180.0).contains(&px) {
            chosen_m = c;
            break;
        }
    }
    let bar_px = (chosen_m * viewport.zoom_px_per_m).clamp(30.0, 220.0);
    let base = Pos2::new(rect.min.x + 16.0, rect.max.y - 18.0);
    let end = Pos2::new(base.x + bar_px, base.y);

    let bg = Rect::from_min_max(
        Pos2::new(base.x - 8.0, base.y - 22.0),
        Pos2::new(end.x + 8.0, base.y + 8.0),
    );
    painter.rect_filled(
        bg,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(15, 18, 24, 210),
    );

    let stroke = Stroke::new(2.0, Color32::from_rgb(200, 210, 225));
    painter.line_segment([base, end], stroke);
    painter.line_segment([Pos2::new(base.x, base.y - 5.0), Pos2::new(base.x, base.y + 4.0)], stroke);
    painter.line_segment([Pos2::new(end.x, end.y - 5.0), Pos2::new(end.x, end.y + 4.0)], stroke);

    let label = if chosen_m >= 1.0 {
        format!("{chosen_m:.0} m")
    } else {
        format!("{:.0} cm", chosen_m * 100.0)
    };
    painter.text(
        Pos2::new((base.x + end.x) * 0.5, base.y - 12.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(11.0),
        Color32::from_rgb(210, 220, 235),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_canvas_top_overlay(
    ui: &mut Ui,
    rect: Rect,
    surface_editor: &mut SurfaceEditorState,
    tile_editor: &mut TileEditorState,
    viewport: &mut CanvasViewport2D,
    show_tile_layer: bool,
    geometry_modified: &mut bool,
) {
    let overlay_rect = Rect::from_min_size(
        rect.min + EguiVec2::new(10.0, 8.0),
        EguiVec2::new((rect.width() - 20.0).max(160.0), 62.0),
    );

    let mut child_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(overlay_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );

    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(24, 28, 36, 230))
        .stroke(Stroke::new(1.0, Color32::from_rgb(58, 66, 82)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(&mut child_ui, |ui| {
            // Row 1: Viewport & Tool controls
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Dopasuj widok")
                    .on_hover_text("Wyśrodkuj i dopasuj powiększenie do powierzchni")
                    .clicked()
                {
                    viewport.fit_to_bounds(surface_editor.metrics.bounds, rect);
                }
                if ui.button("−").on_hover_text("Oddal").clicked() {
                    viewport.zoom_px_per_m = (viewport.zoom_px_per_m / 1.25).clamp(15.0, 800.0);
                }
                ui.label(format!("{:.0} px/m", viewport.zoom_px_per_m));
                if ui.button("+").on_hover_text("Przybliż").clicked() {
                    viewport.zoom_px_per_m = (viewport.zoom_px_per_m * 1.25).clamp(15.0, 800.0);
                }

                ui.separator();

                ui.checkbox(&mut surface_editor.snap_enabled, "Snap");
                egui::ComboBox::from_id_salt("canvas_snap_step")
                    .width(68.0)
                    .selected_text(format!("{:.0} cm", surface_editor.snap_grid_m * 100.0))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut surface_editor.snap_grid_m, 0.01, "1 cm");
                        ui.selectable_value(&mut surface_editor.snap_grid_m, 0.05, "5 cm");
                        ui.selectable_value(&mut surface_editor.snap_grid_m, 0.10, "10 cm");
                    });

                ui.separator();

                for tool in SurfaceEditTool::ALL {
                    let resp = ui.selectable_label(
                        surface_editor.active_tool == tool,
                        tool.label(),
                    );
                    if resp.on_hover_text(tool.tooltip()).clicked() {
                        surface_editor.active_tool = tool;
                    }
                }

                if !matches!(surface_editor.preset, SurfacePreset::CustomPolygon { .. })
                    && ui
                        .button("Edytuj jako wielokąt")
                        .on_hover_text("Przekształć kształt w swobodny wielokąt z przesuwanymi narożnikami")
                        .clicked()
                {
                    surface_editor.convert_to_custom_polygon();
                    *geometry_modified = true;
                    tile_editor.mark_dirty();
                }
            });

            // Row 2: Color Legend & Display toggles
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut tile_editor.show_dimensions, "Wymiary");
                ui.checkbox(&mut tile_editor.show_grid, "Siatka");

                if show_tile_layer {
                    ui.separator();
                    legend_swatch(
                        ui,
                        Color32::from_rgb(55, 195, 105),
                        "Pełna płytka bez cięcia",
                    );
                    legend_swatch(
                        ui,
                        Color32::from_rgb(95, 145, 195),
                        "Docinka z nowej płytki",
                    );
                    legend_swatch(
                        ui,
                        Color32::from_rgb(55, 180, 190),
                        "Docinka z odzysku",
                    );
                    legend_swatch(
                        ui,
                        Color32::from_rgb(245, 200, 40),
                        "Strefa dużego zagęszczenia docinek",
                    );
                }
            });
        });
}

fn legend_swatch(ui: &mut Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (swatch_rect, _) = ui.allocate_exact_size(EguiVec2::new(11.0, 11.0), Sense::hover());
        ui.painter()
            .rect_filled(swatch_rect, CornerRadius::same(2), color);
        ui.weak(text);
    });
}

// --- 2D Geometry & Triangulation Helpers for accurate concave/convex rendering ---

fn draw_filled_polygon_world(
    painter: &Painter,
    rect: Rect,
    viewport: &CanvasViewport2D,
    pts_world: &[Vec2],
    fill: Color32,
) {
    if pts_world.len() < 3 {
        return;
    }
    let screen_pts: Vec<Pos2> = pts_world
        .iter()
        .map(|&p| viewport.world_to_screen(p, rect))
        .collect();

    if screen_pts.len() == 3 {
        let mut mesh = Mesh::default();
        for &p in &screen_pts {
            mesh.colored_vertex(p, fill);
        }
        mesh.add_triangle(0, 1, 2);
        painter.add(Shape::mesh(mesh));
        return;
    }

    let tris = triangulate_polygon_2d(pts_world);
    if tris.is_empty() {
        return;
    }
    let mut mesh = Mesh::default();
    for &p in &screen_pts {
        mesh.colored_vertex(p, fill);
    }
    for [a, b, c] in tris {
        mesh.add_triangle(a as u32, b as u32, c as u32);
    }
    painter.add(Shape::mesh(mesh));
}

fn draw_closed_stroke_world(
    painter: &Painter,
    rect: Rect,
    viewport: &CanvasViewport2D,
    pts_world: &[Vec2],
    stroke: Stroke,
) {
    if pts_world.len() < 2 {
        return;
    }
    let screen_pts: Vec<Pos2> = pts_world
        .iter()
        .map(|&p| viewport.world_to_screen(p, rect))
        .collect();
    painter.add(Shape::closed_line(screen_pts, stroke));
}

fn draw_dashed_polygon_world(
    painter: &Painter,
    rect: Rect,
    viewport: &CanvasViewport2D,
    pts_world: &[Vec2],
    stroke: Stroke,
    dash_len: f32,
    gap_len: f32,
) {
    if pts_world.len() < 2 {
        return;
    }
    for i in 0..pts_world.len() {
        let a = viewport.world_to_screen(pts_world[i], rect);
        let b = viewport.world_to_screen(pts_world[(i + 1) % pts_world.len()], rect);
        draw_dashed_segment(painter, a, b, stroke, dash_len, gap_len);
    }
}

fn draw_dashed_segment(
    painter: &Painter,
    a: Pos2,
    b: Pos2,
    stroke: Stroke,
    dash_len: f32,
    gap_len: f32,
) {
    let delta = b - a;
    let total_len = delta.length();
    if total_len < 1.0 {
        return;
    }
    let dir = delta / total_len;
    let step = (dash_len + gap_len).max(2.0);
    let mut t = 0.0;
    while t < total_len {
        let t_end = (t + dash_len).min(total_len);
        painter.line_segment([a + dir * t, a + dir * t_end], stroke);
        t += step;
    }
}

/// Ear-clipping triangulation supporting both convex and concave simple 2D polygons.
fn triangulate_polygon_2d(pts: &[Vec2]) -> Vec<[usize; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[0, 1, 2]];
    }

    let signed_area = calculators::polygon_area_signed(pts);
    let is_ccw = signed_area >= 0.0;

    let mut indices: Vec<usize> = (0..n).collect();
    let mut tris = Vec::with_capacity(n - 2);
    let mut guard = n * 3;

    while indices.len() > 3 && guard > 0 {
        guard -= 1;
        let len = indices.len();
        let mut ear_found = false;

        for i in 0..len {
            let prev = indices[(i + len - 1) % len];
            let curr = indices[i];
            let next = indices[(i + 1) % len];

            let a = pts[prev];
            let b = pts[curr];
            let c = pts[next];

            let cross = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            let convex = if is_ccw { cross > 1e-6 } else { cross < -1e-6 };
            if !convex {
                continue;
            }

            let mut any_inside = false;
            for &other in &indices {
                if other == prev || other == curr || other == next {
                    continue;
                }
                if point_in_triangle(pts[other], a, b, c) {
                    any_inside = true;
                    break;
                }
            }

            if !any_inside {
                tris.push([prev, curr, next]);
                indices.remove(i);
                ear_found = true;
                break;
            }
        }

        if !ear_found {
            // Fallback fan if polygon has collinear or self-touching vertices
            for i in 1..(indices.len() - 1) {
                tris.push([indices[0], indices[i], indices[i + 1]]);
            }
            return tris;
        }
    }

    if indices.len() == 3 {
        tris.push([indices[0], indices[1], indices[2]]);
    }

    tris
}

fn point_in_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let d1 = (p.x - b.x) * (a.y - b.y) - (a.x - b.x) * (p.y - b.y);
    let d2 = (p.x - c.x) * (b.y - c.y) - (b.x - c.x) * (p.y - c.y);
    let d3 = (p.x - a.x) * (c.y - a.y) - (c.x - a.x) * (p.y - a.y);
    let has_neg = (d1 < -1e-6) || (d2 < -1e-6) || (d3 < -1e-6);
    let has_pos = (d1 > 1e-6) || (d2 > 1e-6) || (d3 > 1e-6);
    !(has_neg && has_pos)
}

fn point_in_poly(pt: Vec2, poly: &[Vec2]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let pi = poly[i];
        let pj = poly[j];
        if ((pi.y > pt.y) != (pj.y > pt.y))
            && (pt.x < (pj.x - pi.x) * (pt.y - pi.y) / (pj.y - pi.y) + pi.x)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn polygon_centroid(poly: &[Vec2]) -> Vec2 {
    if poly.is_empty() {
        return Vec2::ZERO;
    }
    let sum: Vec2 = poly.iter().copied().sum();
    sum / (poly.len() as f32)
}

fn closest_edge_projection(
    outer: &[Vec2],
    pointer_screen: Pos2,
    rect: Rect,
    viewport: &CanvasViewport2D,
) -> Option<(usize, Vec2, f32)> {
    if outer.len() < 2 {
        return None;
    }
    let mut best: Option<(usize, Vec2, f32)> = None;
    for i in 0..outer.len() {
        let a_w = outer[i];
        let b_w = outer[(i + 1) % outer.len()];
        let a_s = viewport.world_to_screen(a_w, rect);
        let b_s = viewport.world_to_screen(b_w, rect);
        let ab = b_s - a_s;
        let len_sq = ab.length_sq();
        if len_sq < 1e-3 {
            continue;
        }
        let t = ((pointer_screen - a_s).dot(ab) / len_sq).clamp(0.08, 0.92);
        let proj_s = a_s + ab * t;
        let dist_px = pointer_screen.distance(proj_s);
        let proj_w = a_w.lerp(b_w, t);
        if best.is_none_or(|(_, _, d)| dist_px < d) {
            best = Some((i, proj_w, dist_px));
        }
    }
    best
}
