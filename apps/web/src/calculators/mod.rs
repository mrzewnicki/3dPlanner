//! Modular 2D Surface Area ($m^2$) and Tile Layout / Aesthetics calculators UI.

pub mod canvas_2d;
pub mod editor_state;

pub use canvas_2d::*;
pub use editor_state::*;

use bevy_egui::egui::{self, Color32, CornerRadius, RichText, Stroke, Ui};
use calculators::{CutoutKind, SurfacePreset, TilePattern, TileShape};
use domain::SurfaceKind;
use glam::Vec2;

use crate::workspace::Workspace;

/// Left upper panel: Surface shape & cutout creator (with explicit source mode: Manual vs Project Room).
pub fn draw_calculators_left_upper(
    ui: &mut Ui,
    calc: &mut CalculatorUiState,
    workspace: &Workspace,
) {
    calc.ensure_up_to_date();

    ui.heading(crate::i18n::t("calc.surface_heading"));
    ui.add_space(4.0);

    // --- Source mode selector: Standalone Manual vs Project Room Surface ---
    let is_project_mode = matches!(
        calc.surface_editor.source_mode,
        SurfaceSourceMode::ProjectSurface { .. }
    );
    let has_rooms = !workspace.rooms.is_empty();

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if ui
            .selectable_label(!is_project_mode, crate::i18n::t("calc.manual_mode"))
            .on_hover_text(
                crate::i18n::t("calc.manual_hint"),
            )
            .clicked()
            && is_project_mode
        {
            calc.surface_editor.switch_to_manual_standalone();
        }

        ui.add_enabled_ui(has_rooms, |ui| {
            if ui
                .selectable_label(is_project_mode, crate::i18n::t("calc.from_room"))
                .on_hover_text(if has_rooms {
                    crate::i18n::t("calc.from_room_hint")
                } else {
                    crate::i18n::t("calc.no_rooms_hint")
                })
                .clicked()
                && !is_project_mode
            {
                let target_room = calc
                    .surface_editor
                    .import_room_id
                    .and_then(|id| workspace.rooms.iter().find(|r| r.id == id))
                    .or_else(|| workspace.selected_room())
                    .or_else(|| workspace.rooms.first());
                if let Some(room) = target_room {
                    let kind = calc.surface_editor.import_surface_kind;
                    calc.surface_editor.load_from_room_surface(room, kind);
                    calc.canvas_view.needs_auto_fit = true;
                    calc.tile_editor.mark_dirty();
                }
            }
        });
    });

    ui.add_space(4.0);

    // --- Active Source Context Banner ---
    match calc.surface_editor.source_mode.clone() {
        SurfaceSourceMode::ManualStandalone => {
            egui::Frame::new()
                .fill(Color32::from_rgb(28, 33, 43))
                .stroke(Stroke::new(1.0, Color32::from_rgb(68, 82, 110)))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.colored_label(
                        Color32::from_rgb(145, 195, 255),
                        RichText::new(crate::i18n::t("calc.mode_manual")).strong(),
                    );
                });
        }
        SurfaceSourceMode::ProjectSurface {
            room_id,
            room_name,
            surface,
            modified_locally,
        } => {
            let frame_stroke = if modified_locally {
                Color32::from_rgb(215, 165, 55)
            } else {
                Color32::from_rgb(65, 165, 115)
            };
            egui::Frame::new()
                .fill(Color32::from_rgb(24, 36, 33))
                .stroke(Stroke::new(1.0, frame_stroke))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let status_color = if modified_locally {
                            Color32::from_rgb(245, 200, 75)
                        } else {
                            Color32::from_rgb(105, 230, 155)
                        };
                        let status_text = if modified_locally {
                            crate::i18n::t("calc.modified_local")
                        } else {
                            crate::i18n::t("calc.matches_project")
                        };
                        ui.colored_label(status_color, RichText::new(status_text).strong());
                    });

                    ui.add_space(4.0);

                    let mut chosen_room_id = room_id;
                    let mut chosen_surface = surface;
                    let mut selection_changed = false;

                    egui::Grid::new("calc_project_source_selector_grid")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(crate::i18n::t("calc.room_label"));
                            let current_room_label = workspace
                                .rooms
                                .iter()
                                .find(|r| r.id == chosen_room_id)
                                .map(|r| format!("{} ({:.1}×{:.1} m)", r.name, r.width, r.depth))
                                .unwrap_or_else(|| room_name.clone());
                            egui::ComboBox::from_id_salt("calc_import_room_combo")
                                .selected_text(current_room_label)
                                .width(165.0)
                                .show_ui(ui, |ui| {
                                    for r in &workspace.rooms {
                                        let lbl =
                                            format!("{} ({:.1}×{:.1} m)", r.name, r.width, r.depth);
                                        if ui
                                            .selectable_value(&mut chosen_room_id, r.id, lbl)
                                            .clicked()
                                        {
                                            selection_changed = true;
                                        }
                                    }
                                });
                            ui.end_row();

                            ui.label(crate::i18n::t("calc.element_label"));
                            egui::ComboBox::from_id_salt("calc_import_surface_kind")
                                .selected_text(crate::i18n::surface_kind_label(
                                    chosen_surface,
                                    workspace.north_face,
                                ))
                                .width(165.0)
                                .show_ui(ui, |ui| {
                                    for kind in SurfaceKind::ALL {
                                        if ui
                                            .selectable_value(
                                                &mut chosen_surface,
                                                kind,
                                                crate::i18n::surface_kind_label(
                                                    kind,
                                                    workspace.north_face,
                                                ),
                                            )
                                            .clicked()
                                        {
                                            selection_changed = true;
                                        }
                                    }
                                });
                            ui.end_row();
                        });

                    if selection_changed {
                        if let Some(room) = workspace.rooms.iter().find(|r| r.id == chosen_room_id)
                        {
                            calc.surface_editor
                                .load_from_room_surface(room, chosen_surface);
                            calc.canvas_view.needs_auto_fit = true;
                            calc.tile_editor.mark_dirty();
                        }
                    }

                    if modified_locally {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if let Some(room) =
                                workspace.rooms.iter().find(|r| r.id == chosen_room_id)
                                && ui
                                    .small_button(crate::i18n::t("calc.restore"))
                                    .on_hover_text(
                                        crate::i18n::t("calc.restore_hint"),
                                    )
                                    .clicked()
                            {
                                calc.surface_editor
                                    .load_from_room_surface(room, chosen_surface);
                                calc.canvas_view.needs_auto_fit = true;
                                calc.tile_editor.mark_dirty();
                            }
                            if ui
                                .small_button(crate::i18n::t("calc.detach"))
                                .on_hover_text(
                                    crate::i18n::t("calc.detach_hint"),
                                )
                                .clicked()
                            {
                                calc.surface_editor.switch_to_manual_standalone();
                            }
                        });
                    }
                });
        }
    }

    ui.add_space(6.0);

    // Preset selector
    let current_preset_idx = preset_kind_index(&calc.surface_editor.preset);
    let preset_names = [
        crate::i18n::t("calc.preset.rect"),
        crate::i18n::t("calc.preset.square"),
        crate::i18n::t("calc.preset.l"),
        crate::i18n::t("calc.preset.u"),
        crate::i18n::t("calc.preset.t"),
        crate::i18n::t("calc.preset.trap"),
        crate::i18n::t("calc.preset.circle"),
        crate::i18n::t("calc.preset.custom"),
    ];

    let mut selected_idx = current_preset_idx;
    ui.horizontal(|ui| {
        ui.label(crate::i18n::t("calc.shape"));
        egui::ComboBox::from_id_salt("calc_surface_preset_combo")
            .selected_text(preset_names[selected_idx].as_str())
            .width(165.0)
            .show_ui(ui, |ui| {
                for (i, name) in preset_names.iter().enumerate() {
                    if ui
                        .selectable_value(&mut selected_idx, i, name.as_str())
                        .clicked()
                        && selected_idx != current_preset_idx
                    {
                        calc.surface_editor.preset =
                            default_preset_for_index(selected_idx, &calc.surface_editor.preset);
                        calc.surface_editor.mark_modified_if_from_project();
                        calc.surface_editor.recalculate();
                        calc.canvas_view.needs_auto_fit = true;
                        calc.tile_editor.mark_dirty();
                    }
                }
            });
    });

    ui.add_space(4.0);

    // Parametric controls for the active preset
    let mut preset_changed = false;
    match &mut calc.surface_editor.preset {
        SurfacePreset::Rectangle { width, height } => {
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.width_x"), width, 0.2, 25.0);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.height_y"), height, 0.2, 25.0);
        }
        SurfacePreset::Square { side } => {
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.side"), side, 0.2, 25.0);
        }
        SurfacePreset::LShape {
            width,
            height,
            leg_width,
            leg_height,
        } => {
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.total_width"), width, 0.5, 25.0);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.total_height"), height, 0.5, 25.0);
            let max_lw = (*width - 0.1).max(0.1);
            let max_lh = (*height - 0.1).max(0.1);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.arm_width"), leg_width, 0.1, max_lw);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.base_height"), leg_height, 0.1, max_lh);
        }
        SurfacePreset::UShape {
            width,
            height,
            left_leg,
            right_leg,
            base_height,
        } => {
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.total_width"), width, 0.6, 25.0);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.total_height"), height, 0.5, 25.0);
            let max_leg = (*width * 0.45).max(0.1);
            let max_bh = (*height - 0.1).max(0.1);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.left_arm"), left_leg, 0.1, max_leg);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.right_arm"), right_leg, 0.1, max_leg);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.base_height"), base_height, 0.1, max_bh);
        }
        SurfacePreset::TShape {
            width,
            height,
            stem_width,
            top_height,
        } => {
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.top_width"), width, 0.5, 25.0);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.total_height"), height, 0.5, 25.0);
            let max_sw = (*width - 0.1).max(0.1);
            let max_th = (*height - 0.1).max(0.1);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.leg_width"), stem_width, 0.1, max_sw);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.beam_height"), top_height, 0.1, max_th);
        }
        SurfacePreset::Trapezoid {
            bottom_width,
            top_width,
            height,
            top_offset,
        } => {
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.bottom_base"), bottom_width, 0.2, 25.0);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.top_edge"), top_width, 0.1, 25.0);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.height"), height, 0.2, 25.0);
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.offset"), top_offset, -10.0, 10.0);
        }
        SurfacePreset::Circle { radius, segments } => {
            preset_changed |= dim_slider_row(ui, crate::i18n::t("calc.radius"), radius, 0.2, 15.0);
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("calc.segments"));
                preset_changed |= ui
                    .add(egui::Slider::new(segments, 12..=96).suffix(" seg"))
                    .changed();
            });
        }
        SurfacePreset::CustomPolygon { vertices } => {
            ui.weak(crate::i18n::t("calc.drag_corners"));
            let mut remove_idx: Option<usize> = None;
            let v_len = vertices.len();
            egui::ScrollArea::vertical()
                .id_salt("custom_poly_vertices_scroll")
                .max_height(135.0)
                .show(ui, |ui| {
                    for (i, v) in vertices.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            let is_sel = calc.surface_editor.selected_vertex == Some(i);
                            if ui.selectable_label(is_sel, format!("#{}", i + 1)).clicked() {
                                calc.surface_editor.selected_vertex = Some(i);
                            }
                            ui.label("X:");
                            preset_changed |= ui
                                .add(
                                    egui::DragValue::new(&mut v.x)
                                        .speed(0.01)
                                        .suffix(" m")
                                        .fixed_decimals(2),
                                )
                                .changed();
                            ui.label("Y:");
                            preset_changed |= ui
                                .add(
                                    egui::DragValue::new(&mut v.y)
                                        .speed(0.01)
                                        .suffix(" m")
                                        .fixed_decimals(2),
                                )
                                .changed();
                            if v_len > 3
                                && ui
                                    .small_button("✕")
                                    .on_hover_text(crate::i18n::t("calc.remove_vertex"))
                                    .clicked()
                            {
                                remove_idx = Some(i);
                            }
                        });
                    }
                });

            if let Some(idx) = remove_idx {
                vertices.remove(idx);
                preset_changed = true;
            }

            if ui.small_button(crate::i18n::t("calc.add_vertex")).clicked() {
                let next_pt = if vertices.len() >= 2 {
                    let last = vertices[vertices.len() - 1];
                    let first = vertices[0];
                    (last + first) * 0.5 + Vec2::new(0.2, 0.2)
                } else {
                    Vec2::new(1.0, 1.0)
                };
                vertices.push(next_pt);
                preset_changed = true;
            }
        }
    }

    if preset_changed {
        calc.surface_editor.mark_modified_if_from_project();
        calc.surface_editor.recalculate();
        calc.tile_editor.mark_dirty();
        calc.ensure_up_to_date();
    }

    ui.separator();

    // Cutouts / Openings directly inside Surface section
    ui.horizontal(|ui| {
        ui.label(crate::i18n::t_fmt(
            "calc.openings_n",
            "n",
            calc.surface_editor.openings.len(),
        ));
        if ui.small_button(crate::i18n::t("calc.add_door")).clicked() {
            calc.surface_editor.add_default_opening(CutoutKind::Door);
            calc.tile_editor.mark_dirty();
        }
        if ui.small_button(crate::i18n::t("calc.add_window")).clicked() {
            calc.surface_editor.add_default_opening(CutoutKind::Window);
            calc.tile_editor.mark_dirty();
        }
        if ui.small_button(crate::i18n::t("calc.add_niche")).clicked() {
            calc.surface_editor.add_default_opening(CutoutKind::Niche);
            calc.tile_editor.mark_dirty();
        }
    });

    if !calc.surface_editor.openings.is_empty() {
        let mut remove_idx = None;
        let mut openings_changed = false;

        for (idx, op) in calc.surface_editor.openings.iter_mut().enumerate() {
            let is_sel = calc.surface_editor.selected_opening == Some(idx);
            ui.horizontal(|ui| {
                if ui.selectable_label(is_sel, &op.name).clicked() {
                    calc.surface_editor.selected_opening = Some(idx);
                }
                openings_changed |= ui
                    .add(
                        egui::DragValue::new(&mut op.width)
                            .speed(0.01)
                            .range(0.05..=20.0)
                            .prefix("S: ")
                            .suffix("m")
                            .fixed_decimals(2),
                    )
                    .on_hover_text(crate::i18n::t("calc.opening_w_hint"))
                    .changed();
                openings_changed |= ui
                    .add(
                        egui::DragValue::new(&mut op.height)
                            .speed(0.01)
                            .range(0.05..=20.0)
                            .prefix("W: ")
                            .suffix("m")
                            .fixed_decimals(2),
                    )
                    .on_hover_text(crate::i18n::t("calc.opening_h_hint"))
                    .changed();
                if ui.small_button("✕").on_hover_text(crate::i18n::t("calc.remove_opening")).clicked() {
                    remove_idx = Some(idx);
                }
            });
        }

        if let Some(i) = remove_idx {
            calc.surface_editor.remove_opening(i);
            calc.tile_editor.mark_dirty();
        } else if openings_changed {
            calc.surface_editor.mark_modified_if_from_project();
            calc.surface_editor.recalculate();
            calc.tile_editor.mark_dirty();
        }
    }
}

/// Left lower panel: Tile parameters, pattern, and offcut reuse checkbox.
pub fn draw_calculators_left_lower(ui: &mut Ui, calc: &mut CalculatorUiState) {
    calc.ensure_up_to_date();

    ui.heading(crate::i18n::t("calc.tiles_heading"));
    ui.add_space(6.0);

    let mut tile_changed = false;

    // --- Group 1: Format i kształt płytki ---
    ui.label(RichText::new(crate::i18n::t("calc.tile_format")).strong());
    ui.add_space(4.0);

    egui::Grid::new("calc_tile_format_grid")
        .num_columns(2)
        .spacing([10.0, 8.0])
        .show(ui, |ui| {
            let shape_idx = match calc.tile_editor.config.shape {
                TileShape::Rectangle { .. } => 0,
                TileShape::Square { .. } => 1,
                TileShape::Hexagon { .. } => 2,
            };
            let mut new_shape_idx = shape_idx;

            ui.label(crate::i18n::t("calc.shape"));
            egui::ComboBox::from_id_salt("calc_tile_shape_kind")
                .selected_text(match shape_idx {
                    0 => crate::i18n::t("calc.tile.rect"),
                    1 => crate::i18n::t("calc.tile.square"),
                    _ => crate::i18n::t("calc.tile.hex"),
                })
                .width(145.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut new_shape_idx, 0, crate::i18n::t("calc.tile.rect"));
                    ui.selectable_value(&mut new_shape_idx, 1, crate::i18n::t("calc.tile.square"));
                    ui.selectable_value(&mut new_shape_idx, 2, crate::i18n::t("calc.tile.hex"));
                });
            ui.end_row();

            if new_shape_idx != shape_idx {
                calc.tile_editor.config.shape = match new_shape_idx {
                    0 => TileShape::Rectangle {
                        width_m: 0.60,
                        height_m: 0.30,
                    },
                    1 => TileShape::Square { side_m: 0.60 },
                    _ => {
                        calc.tile_editor.config.pattern = TilePattern::Hexagonal;
                        TileShape::Hexagon {
                            flat_to_flat_m: 0.25,
                        }
                    }
                };
                tile_changed = true;
            }

            match &mut calc.tile_editor.config.shape {
                TileShape::Rectangle { width_m, height_m } => {
                    let mut w_cm = *width_m * 100.0;
                    let mut h_cm = *height_m * 100.0;

                    ui.label(crate::i18n::t("calc.tile_width"));
                    if ui
                        .add(
                            egui::DragValue::new(&mut w_cm)
                                .speed(0.5)
                                .range(2.0..=300.0)
                                .suffix(" cm")
                                .fixed_decimals(1),
                        )
                        .on_hover_text(crate::i18n::t("calc.tile_width_hint"))
                        .changed()
                    {
                        *width_m = (w_cm * 0.01).clamp(0.02, 3.0);
                        tile_changed = true;
                    }
                    ui.end_row();

                    ui.label(crate::i18n::t("calc.height"));
                    if ui
                        .add(
                            egui::DragValue::new(&mut h_cm)
                                .speed(0.5)
                                .range(2.0..=300.0)
                                .suffix(" cm")
                                .fixed_decimals(1),
                        )
                        .on_hover_text(crate::i18n::t("calc.tile_height_hint"))
                        .changed()
                    {
                        *height_m = (h_cm * 0.01).clamp(0.02, 3.0);
                        tile_changed = true;
                    }
                    ui.end_row();
                }
                TileShape::Square { side_m } => {
                    let mut s_cm = *side_m * 100.0;
                    ui.label(crate::i18n::t("calc.tile_side"));
                    if ui
                        .add(
                            egui::DragValue::new(&mut s_cm)
                                .speed(0.5)
                                .range(2.0..=300.0)
                                .suffix(" cm")
                                .fixed_decimals(1),
                        )
                        .on_hover_text(crate::i18n::t("calc.tile_side_hint"))
                        .changed()
                    {
                        *side_m = (s_cm * 0.01).clamp(0.02, 3.0);
                        tile_changed = true;
                    }
                    ui.end_row();
                }
                TileShape::Hexagon { flat_to_flat_m } => {
                    let mut d_cm = *flat_to_flat_m * 100.0;
                    ui.label(crate::i18n::t("calc.tile_flat"));
                    if ui
                        .add(
                            egui::DragValue::new(&mut d_cm)
                                .speed(0.5)
                                .range(3.0..=150.0)
                                .suffix(" cm")
                                .fixed_decimals(1),
                        )
                        .on_hover_text(crate::i18n::t("calc.tile_flat_hint"))
                        .changed()
                    {
                        *flat_to_flat_m = (d_cm * 0.01).clamp(0.03, 1.5);
                        tile_changed = true;
                    }
                    ui.end_row();
                }
            }
        });

    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.weak(crate::i18n::t("calc.quick_pick"));
        let presets: &[(&str, TileShape, &str)] = &[
            (
                "60×60",
                TileShape::Square { side_m: 0.60 },
                "Standardowy gres kwadratowy 60×60 cm (0.36 m²/szt.)",
            ),
            (
                "60×30",
                TileShape::Rectangle {
                    width_m: 0.60,
                    height_m: 0.30,
                },
                "Popularna płytka ścienna/podłogowa 60×30 cm (0.18 m²/szt.)",
            ),
            (
                "120×60",
                TileShape::Rectangle {
                    width_m: 1.20,
                    height_m: 0.60,
                },
                "Wielki format 120×60 cm (0.72 m²/szt.)",
            ),
            (
                "30×30",
                TileShape::Square { side_m: 0.30 },
                "Format techniczny / łazienkowy 30×30 cm (0.09 m²/szt.)",
            ),
            (
                "Hex 25",
                TileShape::Hexagon {
                    flat_to_flat_m: 0.25,
                },
                "Płytka heksagonalna o szerokości 25 cm",
            ),
        ];
        for (label, shape, tip) in presets {
            let active = calc.tile_editor.config.shape == *shape;
            if ui
                .selectable_label(active, *label)
                .on_hover_text(*tip)
                .clicked()
            {
                calc.tile_editor.config.shape = *shape;
                if matches!(shape, TileShape::Hexagon { .. }) {
                    calc.tile_editor.config.pattern = TilePattern::Hexagonal;
                }
                tile_changed = true;
            }
        }
    });

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);

    // --- Group 2: Wzór, fuga i pozycja siatki ---
    ui.label(RichText::new(crate::i18n::t("calc.pattern_grout")).strong());
    ui.add_space(4.0);

    egui::Grid::new("calc_tile_pattern_grid")
        .num_columns(2)
        .spacing([10.0, 8.0])
        .show(ui, |ui| {
            let pat_idx = match calc.tile_editor.config.pattern {
                TilePattern::Grid => 0,
                TilePattern::RunningBond { .. } => 1,
                TilePattern::Diamond45 => 2,
                TilePattern::Herringbone => 3,
                TilePattern::Hexagonal => 4,
            };
            let mut new_pat_idx = pat_idx;

            ui.label(crate::i18n::t("calc.pattern_label"));
            egui::ComboBox::from_id_salt("calc_tile_pattern_combo")
                .selected_text(match pat_idx {
                    0 => crate::i18n::t("calc.pattern.grid"),
                    1 => crate::i18n::t("calc.pattern.bond"),
                    2 => crate::i18n::t("calc.pattern.diamond"),
                    3 => crate::i18n::t("calc.pattern.herringbone"),
                    _ => crate::i18n::t("calc.pattern.hex"),
                })
                .width(145.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut new_pat_idx, 0, crate::i18n::t("calc.pattern.grid"));
                    ui.selectable_value(&mut new_pat_idx, 1, crate::i18n::t("calc.pattern.bond"));
                    ui.selectable_value(
                        &mut new_pat_idx,
                        2,
                        crate::i18n::t("calc.pattern.diamond"),
                    );
                    ui.selectable_value(
                        &mut new_pat_idx,
                        3,
                        crate::i18n::t("calc.pattern.herringbone"),
                    );
                    ui.selectable_value(&mut new_pat_idx, 4, crate::i18n::t("calc.pattern.hex"));
                });
            ui.end_row();

            if new_pat_idx != pat_idx {
                calc.tile_editor.config.pattern = match new_pat_idx {
                    0 => TilePattern::Grid,
                    1 => TilePattern::RunningBond { offset_ratio: 0.5 },
                    2 => TilePattern::Diamond45,
                    3 => TilePattern::Herringbone,
                    _ => TilePattern::Hexagonal,
                };
                tile_changed = true;
            }

            if let TilePattern::RunningBond { ref mut offset_ratio } = calc.tile_editor.config.pattern
            {
                ui.label(crate::i18n::t("calc.row_offset"));
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label((*offset_ratio - 0.5).abs() < 0.02, "1/2 (50%)")
                        .on_hover_text(crate::i18n::t("calc.offset_half_hint"))
                        .clicked()
                    {
                        *offset_ratio = 0.5;
                        tile_changed = true;
                    }
                    if ui
                        .selectable_label((*offset_ratio - 0.333).abs() < 0.02, "1/3 (33%)")
                        .on_hover_text(crate::i18n::t("calc.offset_third_hint"))
                        .clicked()
                    {
                        *offset_ratio = 0.333;
                        tile_changed = true;
                    }
                });
                ui.end_row();
            }

            ui.label(crate::i18n::t("calc.grout"));
            tile_changed |= ui
                .add(
                    egui::DragValue::new(&mut calc.tile_editor.config.grout_mm)
                        .speed(0.2)
                        .range(0.0..=20.0)
                        .suffix(" mm")
                        .fixed_decimals(1),
                )
                .on_hover_text(crate::i18n::t("calc.grout_hint"))
                .changed();
            ui.end_row();

            ui.label(crate::i18n::t("calc.rotation"));
            tile_changed |= ui
                .add(
                    egui::DragValue::new(&mut calc.tile_editor.config.rotation_deg)
                        .speed(1.0)
                        .range(-90.0..=90.0)
                        .suffix("°")
                        .fixed_decimals(0),
                )
                .on_hover_text(crate::i18n::t("calc.rotation_hint"))
                .changed();
            ui.end_row();

            let mut off_x_cm = calc.tile_editor.config.origin_offset.x * 100.0;
            let mut off_y_cm = calc.tile_editor.config.origin_offset.y * 100.0;

            ui.label(crate::i18n::t("calc.offset_xy"));
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::DragValue::new(&mut off_x_cm)
                            .speed(0.5)
                            .range(-200.0..=200.0)
                            .prefix("X: ")
                            .suffix(" cm")
                            .fixed_decimals(1),
                    )
                    .on_hover_text(crate::i18n::t("calc.offset_x_hint"))
                    .changed()
                {
                    calc.tile_editor.config.origin_offset.x = off_x_cm * 0.01;
                    tile_changed = true;
                }
                if ui
                    .add(
                        egui::DragValue::new(&mut off_y_cm)
                            .speed(0.5)
                            .range(-200.0..=200.0)
                            .prefix("Y: ")
                            .suffix(" cm")
                            .fixed_decimals(1),
                    )
                    .on_hover_text(crate::i18n::t("calc.offset_y_hint"))
                    .changed()
                {
                    calc.tile_editor.config.origin_offset.y = off_y_cm * 0.01;
                    tile_changed = true;
                }
            });
            ui.end_row();
        });

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui
            .button("Wyśrodkuj siatkę")
            .on_hover_text(
                "Automatycznie wylicza Offset X/Y tak, aby docinki przy lewej/prawej oraz dolnej/górnej krawędzi miały symetryczną szerokość.",
            )
            .clicked()
        {
            calc.tile_editor
                .center_tiles_on_surface(&calc.surface_editor.polygon);
        }
        if ui
            .button("Optymalizuj docinki")
            .on_hover_text(
                "Przeszukuje przesunięcia siatki i wybiera ułożenie, które eliminuje wąskie paski (< 4 cm) oraz minimalizuje liczbę docinek.",
            )
            .clicked()
        {
            calc.tile_editor
                .apply_aesthetic_offset_suggestion(&calc.surface_editor.polygon);
        }
    });

    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);

    // --- Group 3: Zapas, opakowania i odzysk odpadów ---
    ui.label(RichText::new(crate::i18n::t("calc.offcut_heading")).strong());
    ui.add_space(4.0);

    egui::Grid::new("calc_tile_purchase_grid")
        .num_columns(2)
        .spacing([10.0, 8.0])
        .show(ui, |ui| {
            ui.label(crate::i18n::t("calc.waste_margin"));
            tile_changed |= ui
                .add(
                    egui::DragValue::new(&mut calc.tile_editor.config.waste_margin_pct)
                        .speed(0.5)
                        .range(0.0..=35.0)
                        .suffix(" %")
                        .fixed_decimals(0),
                )
                .on_hover_text(crate::i18n::t("calc.waste_hint"))
                .changed();
            ui.end_row();

            ui.label(crate::i18n::t("calc.pack_size"));
            tile_changed |= ui
                .add(
                    egui::DragValue::new(&mut calc.tile_editor.config.tiles_per_box)
                        .speed(1)
                        .range(1..=100)
                        .suffix(" szt."),
                )
                .on_hover_text(crate::i18n::t("calc.pack_hint"))
                .changed();
            ui.end_row();
        });

    ui.add_space(6.0);

    // Offcut Reuse card with clear explanation
    egui::Frame::new()
        .fill(Color32::from_rgb(26, 36, 40))
        .stroke(Stroke::new(1.0, Color32::from_rgb(58, 125, 135)))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            tile_changed |= ui
                .checkbox(
                    &mut calc.tile_editor.config.reuse_offcuts,
                    RichText::new(crate::i18n::t("calc.reuse_offcuts")).strong(),
                )
                .on_hover_text(
                    "Steruje tym, czy odcięty kawałek płytki wystającej poza obrys powierzchni może zostać użyty ponownie w innym miejscu.\n\n• Włączone: Algorytm paruje docinki z dostępnymi odpadami (z uwzględnieniem 3% straty na rzaz tarczy), zmniejszając liczbę potrzebnych płytek (docinki oznaczone jako 'Z odzysku').\n• Wyłączone: Każda docinka przy krawędzi wymaga nowej, pełnej płytki (bezpieczniejsze przy płytkach z kierunkowym wzorem).",
                )
                .changed();
        });

    if tile_changed {
        calc.tile_editor.mark_dirty();
        calc.ensure_up_to_date();
    }
}

/// Center panel: Clean, full-area 2D interactive Surface & Tile Canvas.
pub fn draw_calculators_center_panel(ui: &mut Ui, calc: &mut CalculatorUiState) {
    calc.ensure_up_to_date();

    if let Some(ref val_warn) = calc.surface_editor.metrics.validation_warning {
        egui::Frame::new()
            .fill(Color32::from_rgb(65, 28, 28))
            .stroke(Stroke::new(1.0, Color32::from_rgb(220, 85, 85)))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(egui::Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.colored_label(Color32::from_rgb(255, 180, 180), format!("⚠ {val_warn}"));
            });
        ui.add_space(4.0);
    }

    let modified = draw_surface_and_tile_canvas(
        ui,
        &mut calc.surface_editor,
        &mut calc.tile_editor,
        &mut calc.canvas_view,
        true,
    );
    if modified {
        calc.ensure_up_to_date();
    }
}

/// Right upper panel: Single source of truth for Surface $m^2$ and Tile calculation results.
pub fn draw_calculators_right_upper(ui: &mut Ui, calc: &mut CalculatorUiState) {
    calc.ensure_up_to_date();

    let m = &calc.surface_editor.metrics;
    let s = &calc.tile_editor.result.summary;

    ui.heading(crate::i18n::t("calc.results"));
    match &calc.surface_editor.source_mode {
        SurfaceSourceMode::ManualStandalone => {
            ui.colored_label(
                Color32::from_rgb(145, 195, 255),
                "✎ Wpisana ręcznie (poza projektem)",
            );
        }
        SurfaceSourceMode::ProjectSurface {
            room_name,
            surface,
            modified_locally,
            ..
        } => {
            let suffix = if *modified_locally {
                " (zmodyfikowano)"
            } else {
                ""
            };
            ui.colored_label(
                if *modified_locally {
                    Color32::from_rgb(245, 200, 75)
                } else {
                    Color32::from_rgb(105, 230, 155)
                },
                format!(
                    "🏠 {} · {}{}",
                    room_name,
                    crate::i18n::surface_kind_label(*surface, domain::WallSide::North),
                    suffix
                ),
            );
        }
    }
    ui.add_space(4.0);

    // Card 1: Surface Area (m²) Summary
    egui::Frame::new()
        .fill(Color32::from_rgb(27, 32, 42))
        .stroke(Stroke::new(1.0, Color32::from_rgb(58, 70, 92)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.label(
                RichText::new(crate::i18n::t("calc.area_m2"))
                    .color(Color32::from_rgb(135, 195, 255))
                    .strong(),
            );
            ui.separator();
            summary_kv_row(
                ui,
                "Powierzchnia netto:",
                &format!("{:.2} m²", m.net_area_m2),
                Color32::from_rgb(110, 235, 155),
            );
            if m.cutouts_area_m2 > 0.0 {
                summary_kv_row(
                    ui,
                    "Powierzchnia brutto:",
                    &format!("{:.2} m²", m.gross_area_m2),
                    Color32::from_rgb(200, 208, 220),
                );
                summary_kv_row(
                    ui,
                    &format!("Otwory ({}):", calc.surface_editor.openings.len()),
                    &format!("−{:.2} m²", m.cutouts_area_m2),
                    Color32::from_rgb(235, 145, 130),
                );
            }
            summary_kv_row(
                ui,
                "Obwód zewnętrzny:",
                &format!("{:.2} m", m.outer_perimeter_m),
                Color32::from_rgb(200, 208, 220),
            );
            summary_kv_row(
                ui,
                "Gabaryt (X × Y):",
                &format!("{:.2} × {:.2} m", m.bounds.width(), m.bounds.depth()),
                Color32::from_rgb(175, 185, 200),
            );
        });

    ui.add_space(8.0);

    // Card 2: Tile Count & Offcut Savings Summary
    egui::Frame::new()
        .fill(Color32::from_rgb(26, 35, 38))
        .stroke(Stroke::new(1.0, Color32::from_rgb(60, 110, 115)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.label(
                RichText::new(crate::i18n::t("calc.tile_demand"))
                    .color(Color32::from_rgb(95, 225, 175))
                    .strong(),
            );
            ui.separator();

            summary_kv_row(
                ui,
                "Pełne płytki (zielone):",
                &format!("{} szt.", s.full_uncut_count),
                Color32::from_rgb(85, 230, 130),
            );
            summary_kv_row(
                ui,
                "Elementy cięte:",
                &format!("{} szt.", s.cut_pieces_count),
                Color32::from_rgb(140, 190, 235),
            );
            if calc.tile_editor.config.reuse_offcuts {
                summary_kv_row(
                    ui,
                    "Zaoszczędzone z odpadów:",
                    &format!("{} szt.", s.saved_tiles_by_reuse),
                    if s.saved_tiles_by_reuse > 0 {
                        Color32::from_rgb(85, 215, 225)
                    } else {
                        Color32::from_rgb(160, 170, 180)
                    },
                );
            }

            ui.separator();

            summary_kv_row(
                ui,
                "Płytki fizyczne netto:",
                &format!("{} szt.", s.net_tiles_needed),
                Color32::from_rgb(235, 240, 250),
            );
            summary_kv_row(
                ui,
                &format!(
                    "Do zakupu (+{:.0}% zapasu):",
                    calc.tile_editor.config.waste_margin_pct
                ),
                &format!("{} szt. ({} op.)", s.total_tiles_with_waste, s.boxes_needed),
                Color32::from_rgb(255, 215, 90),
            );
            summary_kv_row(
                ui,
                "Odpad rzeczywisty:",
                &format!("{:.1}%", s.waste_percentage_actual),
                Color32::from_rgb(185, 195, 205),
            );
        });
}

/// Right lower panel: Show / Hide toggles (consistent with other tabs) + collapsible edge table.
pub fn draw_calculators_right_lower(ui: &mut Ui, calc: &mut CalculatorUiState) {
    calc.ensure_up_to_date();

    ui.heading(crate::i18n::t("calc.view_2d"));
    ui.checkbox(&mut calc.tile_editor.show_tiles_overlay, crate::i18n::t("calc.show_tiles"));
    ui.indent("tile_overlay_sub_options", |ui| {
        ui.add_enabled_ui(calc.tile_editor.show_tiles_overlay, |ui| {
            ui.checkbox(
                &mut calc.tile_editor.highlight_uncut_green,
                "Pełne płytki na zielono",
            );
            ui.checkbox(
                &mut calc.tile_editor.highlight_density_yellow,
                "Strefy gęstych docinek na żółto",
            );
            ui.checkbox(
                &mut calc.tile_editor.show_protruding_cuts,
                "Obrys wystających docinek",
            );
        });
    });
    ui.checkbox(&mut calc.tile_editor.show_dimensions, crate::i18n::t("calc.show_dims"));
    ui.checkbox(&mut calc.tile_editor.show_grid, crate::i18n::t("calc.show_grid"));

    ui.separator();

    egui::CollapsingHeader::new(
        RichText::new(format!(
            "Krawędzie powierzchni ({})",
            calc.surface_editor.metrics.edges.len()
        ))
        .strong(),
    )
    .default_open(false)
    .show(ui, |ui| {
        egui::Grid::new("calc_edges_breakdown_grid")
            .striped(true)
            .num_columns(3)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                ui.strong("Odcinek");
                ui.strong("m");
                ui.strong("cm");
                ui.end_row();

                for (i, edge) in calc.surface_editor.metrics.edges.iter().enumerate() {
                    ui.label(format!("#{}", i + 1));
                    ui.label(format!("{:.2} m", edge.length_m));
                    ui.label(format!("{:.0} cm", edge.length_m * 100.0));
                    ui.end_row();
                }
            });
    });
}

fn summary_kv_row(ui: &mut Ui, label: &str, value: &str, value_color: Color32) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.colored_label(value_color, RichText::new(value).strong());
        });
    });
}

fn dim_slider_row(
    ui: &mut Ui,
    label: impl Into<egui::WidgetText>,
    val: &mut f32,
    min: f32,
    max: f32,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        changed |= ui
            .add(
                egui::DragValue::new(val)
                    .speed(0.02)
                    .range(min..=max)
                    .suffix(" m")
                    .fixed_decimals(2),
            )
            .changed();
        ui.weak(format!("({:.0} cm)", *val * 100.0));
    });
    changed
}

fn preset_kind_index(preset: &SurfacePreset) -> usize {
    match preset {
        SurfacePreset::Rectangle { .. } => 0,
        SurfacePreset::Square { .. } => 1,
        SurfacePreset::LShape { .. } => 2,
        SurfacePreset::UShape { .. } => 3,
        SurfacePreset::TShape { .. } => 4,
        SurfacePreset::Trapezoid { .. } => 5,
        SurfacePreset::Circle { .. } => 6,
        SurfacePreset::CustomPolygon { .. } => 7,
    }
}

fn default_preset_for_index(idx: usize, current: &SurfacePreset) -> SurfacePreset {
    match idx {
        0 => SurfacePreset::Rectangle {
            width: 4.0,
            height: 2.7,
        },
        1 => SurfacePreset::Square { side: 3.0 },
        2 => SurfacePreset::LShape {
            width: 4.5,
            height: 3.5,
            leg_width: 2.0,
            leg_height: 1.8,
        },
        3 => SurfacePreset::UShape {
            width: 5.0,
            height: 3.5,
            left_leg: 1.4,
            right_leg: 1.4,
            base_height: 1.5,
        },
        4 => SurfacePreset::TShape {
            width: 4.5,
            height: 3.5,
            stem_width: 1.8,
            top_height: 1.4,
        },
        5 => SurfacePreset::Trapezoid {
            bottom_width: 4.0,
            top_width: 2.2,
            height: 2.7,
            top_offset: 0.9,
        },
        6 => SurfacePreset::Circle {
            radius: 2.0,
            segments: 36,
        },
        _ => SurfacePreset::CustomPolygon {
            vertices: current.to_vertices(),
        },
    }
}
