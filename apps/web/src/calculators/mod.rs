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

/// Left upper panel: Calculator Sub-Mode selector, Room surface importer, and Surface Preset / Polygon creator.
pub fn draw_calculators_left_upper(
    ui: &mut Ui,
    calc: &mut CalculatorUiState,
    workspace: &Workspace,
) {
    calc.ensure_up_to_date();

    ui.heading("Kalkulatory 2D");
    ui.weak("Obliczanie powierzchni (m²) oraz symulacja ułożenia i docinek płytek.");
    ui.add_space(4.0);

    // Sub-mode selector
    ui.label(RichText::new("Tryb kalkulatora").strong());
    ui.vertical(|ui| {
        for mode in CalculatorSubMode::ALL {
            let selected = calc.mode == mode;
            if ui.selectable_label(selected, mode.label()).clicked() {
                calc.mode = mode;
                if mode == CalculatorSubMode::TileCalculator {
                    calc.tile_editor.show_tiles_overlay = true;
                }
            }
        }
    });

    ui.separator();

    // Quick import from existing Room in Workspace
    ui.collapsing("Wczytaj wymiar z pokoju projektu", |ui| {
        if workspace.rooms.is_empty() {
            ui.weak("Brak pokoi w projekcie.");
        } else {
            let active_room = workspace
                .selected_room()
                .or_else(|| workspace.rooms.first());
            if let Some(room) = active_room {
                ui.label(format!(
                    "Pokój: {} ({:.2} × {:.2} × {:.2} m)",
                    room.name, room.width, room.depth, room.height
                ));
                egui::ComboBox::from_id_salt("calc_import_surface_kind")
                    .selected_text(calc.surface_editor.import_surface_kind.label())
                    .show_ui(ui, |ui| {
                        for kind in SurfaceKind::ALL {
                            ui.selectable_value(
                                &mut calc.surface_editor.import_surface_kind,
                                kind,
                                kind.label(),
                            );
                        }
                    });

                if ui
                    .button("Wczytaj powierzchnię i otwory")
                    .on_hover_text(
                        "Importuje wymiary podłogi/sufitu lub ściany wraz z drzwiami i oknami z wybranego pokoju",
                    )
                    .clicked()
                {
                    let kind = calc.surface_editor.import_surface_kind;
                    calc.surface_editor.load_from_room_surface(room, kind);
                    calc.canvas_view.needs_auto_fit = true;
                    calc.tile_editor.mark_dirty();
                }
            }
        }
    });

    ui.separator();

    // Surface Name & Preset Creator
    ui.label(RichText::new("Kreator Kształtu Powierzchni").strong());
    ui.horizontal(|ui| {
        ui.label("Nazwa:");
        ui.text_edit_singleline(&mut calc.surface_editor.surface_name);
    });

    let current_preset_idx = preset_kind_index(&calc.surface_editor.preset);
    let preset_names = [
        "Prostokąt (Domyślny)",
        "Kwadrat",
        "Kształt L (L-Shape)",
        "Kształt U (U-Shape)",
        "Kształt T (T-Shape)",
        "Trapez / Skos poddasza",
        "Koło / Łuk",
        "Wielokąt własny (Custom)",
    ];

    let mut selected_idx = current_preset_idx;
    egui::ComboBox::from_id_salt("calc_surface_preset_combo")
        .selected_text(preset_names[selected_idx])
        .width(210.0)
        .show_ui(ui, |ui| {
            for (i, name) in preset_names.iter().enumerate() {
                if ui.selectable_value(&mut selected_idx, i, *name).clicked()
                    && selected_idx != current_preset_idx
                {
                    calc.surface_editor.preset =
                        default_preset_for_index(selected_idx, &calc.surface_editor.preset);
                    calc.surface_editor.recalculate();
                    calc.canvas_view.needs_auto_fit = true;
                    calc.tile_editor.mark_dirty();
                }
            }
        });

    ui.add_space(4.0);

    // Parametric controls for the active preset
    let mut preset_changed = false;
    match &mut calc.surface_editor.preset {
        SurfacePreset::Rectangle { width, height } => {
            preset_changed |= dim_slider_row(ui, "Szerokość (X):", width, 0.2, 25.0);
            preset_changed |= dim_slider_row(ui, "Wysokość / Dł. (Y):", height, 0.2, 25.0);
        }
        SurfacePreset::Square { side } => {
            preset_changed |= dim_slider_row(ui, "Bok kwadratu:", side, 0.2, 25.0);
        }
        SurfacePreset::LShape {
            width,
            height,
            leg_width,
            leg_height,
        } => {
            preset_changed |= dim_slider_row(ui, "Szerokość całk.:", width, 0.5, 25.0);
            preset_changed |= dim_slider_row(ui, "Wysokość całk.:", height, 0.5, 25.0);
            let max_lw = (*width - 0.1).max(0.1);
            let max_lh = (*height - 0.1).max(0.1);
            preset_changed |= dim_slider_row(ui, "Szerokość ramienia:", leg_width, 0.1, max_lw);
            preset_changed |= dim_slider_row(ui, "Wysokość podstawy:", leg_height, 0.1, max_lh);
        }
        SurfacePreset::UShape {
            width,
            height,
            left_leg,
            right_leg,
            base_height,
        } => {
            preset_changed |= dim_slider_row(ui, "Szerokość całk.:", width, 0.6, 25.0);
            preset_changed |= dim_slider_row(ui, "Wysokość całk.:", height, 0.5, 25.0);
            let max_leg = (*width * 0.45).max(0.1);
            let max_bh = (*height - 0.1).max(0.1);
            preset_changed |= dim_slider_row(ui, "Lewe ramię:", left_leg, 0.1, max_leg);
            preset_changed |= dim_slider_row(ui, "Prawe ramię:", right_leg, 0.1, max_leg);
            preset_changed |= dim_slider_row(ui, "Wysokość bazy:", base_height, 0.1, max_bh);
        }
        SurfacePreset::TShape {
            width,
            height,
            stem_width,
            top_height,
        } => {
            preset_changed |= dim_slider_row(ui, "Szerokość góry:", width, 0.5, 25.0);
            preset_changed |= dim_slider_row(ui, "Wysokość całk.:", height, 0.5, 25.0);
            let max_sw = (*width - 0.1).max(0.1);
            let max_th = (*height - 0.1).max(0.1);
            preset_changed |= dim_slider_row(ui, "Szerokość nogi:", stem_width, 0.1, max_sw);
            preset_changed |= dim_slider_row(ui, "Wysokość belki:", top_height, 0.1, max_th);
        }
        SurfacePreset::Trapezoid {
            bottom_width,
            top_width,
            height,
            top_offset,
        } => {
            preset_changed |= dim_slider_row(ui, "Podstawa dolna:", bottom_width, 0.2, 25.0);
            preset_changed |= dim_slider_row(ui, "Krawędź górna:", top_width, 0.1, 25.0);
            preset_changed |= dim_slider_row(ui, "Wysokość:", height, 0.2, 25.0);
            preset_changed |= dim_slider_row(ui, "Przesunięcie góry:", top_offset, -10.0, 10.0);
        }
        SurfacePreset::Circle { radius, segments } => {
            preset_changed |= dim_slider_row(ui, "Promień (m):", radius, 0.2, 15.0);
            ui.horizontal(|ui| {
                ui.label("Segmenty:");
                preset_changed |= ui
                    .add(egui::Slider::new(segments, 12..=96).suffix(" seg"))
                    .changed();
            });
        }
        SurfacePreset::CustomPolygon { vertices } => {
            ui.weak("Przeciągaj narożniki na płótnie 2D lub edytuj współrzędne (X, Y) poniżej:");
            let mut remove_idx: Option<usize> = None;
            let v_len = vertices.len();
            egui::ScrollArea::vertical()
                .id_salt("custom_poly_vertices_scroll")
                .max_height(150.0)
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
                                    .on_hover_text("Usuń ten narożnik")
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

            ui.horizontal(|ui| {
                if ui.button("+ Dodaj narożnik").clicked() {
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
                if ui.button("Dopasuj widok").clicked() {
                    calc.canvas_view.needs_auto_fit = true;
                }
            });
        }
    }

    if preset_changed {
        calc.surface_editor.recalculate();
        calc.tile_editor.mark_dirty();
        calc.ensure_up_to_date();
    }
}

/// Left lower panel: Cutouts/Openings editor & Tile configuration (including Reuse Offcuts checkbox).
pub fn draw_calculators_left_lower(ui: &mut Ui, calc: &mut CalculatorUiState) {
    calc.ensure_up_to_date();

    // Section A: Cutouts / Openings (always accessible; primary in Surface mode)
    let openings_header = format!(
        "Otwory i Wycięcia ({})",
        calc.surface_editor.openings.len()
    );
    egui::CollapsingHeader::new(RichText::new(openings_header).strong())
        .default_open(calc.mode == CalculatorSubMode::SurfaceArea)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("+ Drzwi").clicked() {
                    calc.surface_editor.add_default_opening(CutoutKind::Door);
                    calc.tile_editor.mark_dirty();
                }
                if ui.button("+ Okno").clicked() {
                    calc.surface_editor.add_default_opening(CutoutKind::Window);
                    calc.tile_editor.mark_dirty();
                }
                if ui.button("+ Wnęka").clicked() {
                    calc.surface_editor.add_default_opening(CutoutKind::Niche);
                    calc.tile_editor.mark_dirty();
                }
                let drawing_cutout =
                    calc.surface_editor.active_tool == SurfaceEditTool::DrawRectCutout;
                if ui
                    .selectable_label(drawing_cutout, "✎ Rysuj na płótnie")
                    .on_hover_text("Przeciągnij prostokąt bezpośrednio na płótnie 2D")
                    .clicked()
                {
                    calc.surface_editor.active_tool = if drawing_cutout {
                        SurfaceEditTool::SelectMoveVertex
                    } else {
                        SurfaceEditTool::DrawRectCutout
                    };
                }
            });

            if calc.surface_editor.openings.is_empty() {
                ui.weak("Brak wycięć (pełna powierzchnia).");
            } else {
                let mut remove_idx = None;
                let mut openings_changed = false;

                for (idx, op) in calc.surface_editor.openings.iter_mut().enumerate() {
                    let is_sel = calc.surface_editor.selected_opening == Some(idx);
                    egui::Frame::new()
                        .fill(if is_sel {
                            Color32::from_rgb(44, 38, 32)
                        } else {
                            Color32::from_rgb(30, 33, 40)
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if is_sel {
                                Color32::from_rgb(230, 165, 65)
                            } else {
                                Color32::from_rgb(55, 60, 72)
                            },
                        ))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(is_sel, format!("#{}", idx + 1))
                                    .clicked()
                                {
                                    calc.surface_editor.selected_opening = Some(idx);
                                }
                                openings_changed |= ui.text_edit_singleline(&mut op.name).changed();
                                if ui
                                    .small_button("✕")
                                    .on_hover_text("Usuń otwór")
                                    .clicked()
                                {
                                    remove_idx = Some(idx);
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Szer.:");
                                openings_changed |= ui
                                    .add(
                                        egui::DragValue::new(&mut op.width)
                                            .speed(0.01)
                                            .range(0.05..=20.0)
                                            .suffix(" m")
                                            .fixed_decimals(2),
                                    )
                                    .changed();
                                ui.label("Wys.:");
                                openings_changed |= ui
                                    .add(
                                        egui::DragValue::new(&mut op.height)
                                            .speed(0.01)
                                            .range(0.05..=20.0)
                                            .suffix(" m")
                                            .fixed_decimals(2),
                                    )
                                    .changed();
                            });
                            ui.horizontal(|ui| {
                                ui.label("Poz. X:");
                                openings_changed |= ui
                                    .add(
                                        egui::DragValue::new(&mut op.offset.x)
                                            .speed(0.01)
                                            .range(-20.0..=25.0)
                                            .suffix(" m")
                                            .fixed_decimals(2),
                                    )
                                    .changed();
                                ui.label("Poz. Y:");
                                openings_changed |= ui
                                    .add(
                                        egui::DragValue::new(&mut op.offset.y)
                                            .speed(0.01)
                                            .range(-20.0..=25.0)
                                            .suffix(" m")
                                            .fixed_decimals(2),
                                    )
                                    .changed();
                            });
                        });
                    ui.add_space(3.0);
                }

                if let Some(i) = remove_idx {
                    calc.surface_editor.remove_opening(i);
                    calc.tile_editor.mark_dirty();
                } else if openings_changed {
                    calc.surface_editor.recalculate();
                    calc.tile_editor.mark_dirty();
                }
            }
        });

    ui.separator();

    // Section B: Tile Calculator Parameters & Offcut Reuse
    egui::CollapsingHeader::new(RichText::new("Parametry Płytek i Układania").strong())
        .default_open(true)
        .show(ui, |ui| {
            let mut tile_changed = false;

            // Prominent Offcut Reuse checkbox
            egui::Frame::new()
                .fill(Color32::from_rgb(28, 44, 48))
                .stroke(Stroke::new(1.0, Color32::from_rgb(65, 165, 175)))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(egui::Margin::same(7))
                .show(ui, |ui| {
                    tile_changed |= ui
                        .checkbox(
                            &mut calc.tile_editor.config.reuse_offcuts,
                            RichText::new(
                                "Uwzględnij ponowne użycie uciętych fragmentów (odpadów)",
                            )
                            .strong(),
                        )
                        .on_hover_text(
                            "Gdy włączone: odcięta część płytki może zostać użyta do kolejnej docinki na krawędzi. Gdy wyłączone: każda docinka liczy się jako osobna pełna płytka.",
                        )
                        .changed();
                });

            ui.add_space(6.0);

            // Quick standard tile size presets
            ui.label("Szybkie formaty (cm):");
            ui.horizontal_wrapped(|ui| {
                let presets: &[(&str, TileShape)] = &[
                    (
                        "60×60",
                        TileShape::Square { side_m: 0.60 },
                    ),
                    (
                        "60×30",
                        TileShape::Rectangle {
                            width_m: 0.60,
                            height_m: 0.30,
                        },
                    ),
                    (
                        "120×60",
                        TileShape::Rectangle {
                            width_m: 1.20,
                            height_m: 0.60,
                        },
                    ),
                    (
                        "30×30",
                        TileShape::Square { side_m: 0.30 },
                    ),
                    (
                        "20×10",
                        TileShape::Rectangle {
                            width_m: 0.20,
                            height_m: 0.10,
                        },
                    ),
                    (
                        "Hex 25",
                        TileShape::Hexagon {
                            flat_to_flat_m: 0.25,
                        },
                    ),
                ];
                for (label, shape) in presets {
                    let active = calc.tile_editor.config.shape == *shape;
                    if ui.selectable_label(active, *label).clicked() {
                        calc.tile_editor.config.shape = *shape;
                        if matches!(shape, TileShape::Hexagon { .. }) {
                            calc.tile_editor.config.pattern = TilePattern::Hexagonal;
                        }
                        tile_changed = true;
                    }
                }
            });

            ui.add_space(4.0);

            // Tile shape kind selector
            let shape_idx = match calc.tile_editor.config.shape {
                TileShape::Rectangle { .. } => 0,
                TileShape::Square { .. } => 1,
                TileShape::Hexagon { .. } => 2,
            };
            let mut new_shape_idx = shape_idx;
            ui.horizontal(|ui| {
                ui.label("Kształt płytki:");
                egui::ComboBox::from_id_salt("calc_tile_shape_kind")
                    .selected_text(match shape_idx {
                        0 => "Prostokąt",
                        1 => "Kwadrat",
                        _ => "Sześciokąt (Hexagon)",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut new_shape_idx, 0, "Prostokąt");
                        ui.selectable_value(&mut new_shape_idx, 1, "Kwadrat");
                        ui.selectable_value(&mut new_shape_idx, 2, "Sześciokąt (Hexagon)");
                    });
            });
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

            // Tile dimensions in cm
            match &mut calc.tile_editor.config.shape {
                TileShape::Rectangle { width_m, height_m } => {
                    let mut w_cm = *width_m * 100.0;
                    let mut h_cm = *height_m * 100.0;
                    ui.horizontal(|ui| {
                        ui.label("Szerokość:");
                        if ui
                            .add(
                                egui::DragValue::new(&mut w_cm)
                                    .speed(0.5)
                                    .range(2.0..=300.0)
                                    .suffix(" cm")
                                    .fixed_decimals(1),
                            )
                            .changed()
                        {
                            *width_m = (w_cm * 0.01).clamp(0.02, 3.0);
                            tile_changed = true;
                        }
                        ui.label("Wysokość:");
                        if ui
                            .add(
                                egui::DragValue::new(&mut h_cm)
                                    .speed(0.5)
                                    .range(2.0..=300.0)
                                    .suffix(" cm")
                                    .fixed_decimals(1),
                            )
                            .changed()
                        {
                            *height_m = (h_cm * 0.01).clamp(0.02, 3.0);
                            tile_changed = true;
                        }
                    });
                }
                TileShape::Square { side_m } => {
                    let mut s_cm = *side_m * 100.0;
                    ui.horizontal(|ui| {
                        ui.label("Bok płytki:");
                        if ui
                            .add(
                                egui::DragValue::new(&mut s_cm)
                                    .speed(0.5)
                                    .range(2.0..=300.0)
                                    .suffix(" cm")
                                    .fixed_decimals(1),
                            )
                            .changed()
                        {
                            *side_m = (s_cm * 0.01).clamp(0.02, 3.0);
                            tile_changed = true;
                        }
                    });
                }
                TileShape::Hexagon { flat_to_flat_m } => {
                    let mut d_cm = *flat_to_flat_m * 100.0;
                    ui.horizontal(|ui| {
                        ui.label("Rozmiar (bok-bok):");
                        if ui
                            .add(
                                egui::DragValue::new(&mut d_cm)
                                    .speed(0.5)
                                    .range(3.0..=150.0)
                                    .suffix(" cm")
                                    .fixed_decimals(1),
                            )
                            .changed()
                        {
                            *flat_to_flat_m = (d_cm * 0.01).clamp(0.03, 1.5);
                            tile_changed = true;
                        }
                    });
                }
            }

            // Laying pattern selector
            let pat_idx = match calc.tile_editor.config.pattern {
                TilePattern::Grid => 0,
                TilePattern::RunningBond { .. } => 1,
                TilePattern::Diamond45 => 2,
                TilePattern::Herringbone => 3,
                TilePattern::Hexagonal => 4,
            };
            let mut new_pat_idx = pat_idx;
            ui.horizontal(|ui| {
                ui.label("Wzór ułożenia:");
                egui::ComboBox::from_id_salt("calc_tile_pattern_combo")
                    .selected_text(match pat_idx {
                        0 => "Prosty (Grid)",
                        1 => "Mijanka / Cegiełka",
                        2 => "Karo 45° (Diamond)",
                        3 => "Jodełka (Herringbone)",
                        _ => "Plaster miodu (Hex)",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut new_pat_idx, 0, "Prosty (Grid)");
                        ui.selectable_value(&mut new_pat_idx, 1, "Mijanka / Cegiełka");
                        ui.selectable_value(&mut new_pat_idx, 2, "Karo 45° (Diamond)");
                        ui.selectable_value(&mut new_pat_idx, 3, "Jodełka (Herringbone)");
                        ui.selectable_value(&mut new_pat_idx, 4, "Plaster miodu (Hex)");
                    });
            });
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

            if let TilePattern::RunningBond { ref mut offset_ratio } =
                calc.tile_editor.config.pattern
            {
                ui.horizontal(|ui| {
                    ui.label("Przesunięcie rzędów:");
                    if ui.selectable_label((*offset_ratio - 0.5).abs() < 0.02, "1/2 (50%)").clicked()
                    {
                        *offset_ratio = 0.5;
                        tile_changed = true;
                    }
                    if ui
                        .selectable_label((*offset_ratio - 0.333).abs() < 0.02, "1/3 (33%)")
                        .clicked()
                    {
                        *offset_ratio = 0.333;
                        tile_changed = true;
                    }
                });
            }

            // Grout & Origin offset
            ui.horizontal(|ui| {
                ui.label("Fuga:");
                tile_changed |= ui
                    .add(
                        egui::DragValue::new(&mut calc.tile_editor.config.grout_mm)
                            .speed(0.2)
                            .range(0.0..=20.0)
                            .suffix(" mm")
                            .fixed_decimals(1),
                    )
                    .changed();

                ui.label("Obrót:");
                tile_changed |= ui
                    .add(
                        egui::DragValue::new(&mut calc.tile_editor.config.rotation_deg)
                            .speed(1.0)
                            .range(-90.0..=90.0)
                            .suffix("°")
                            .fixed_decimals(0),
                    )
                    .changed();
            });

            let mut off_x_cm = calc.tile_editor.config.origin_offset.x * 100.0;
            let mut off_y_cm = calc.tile_editor.config.origin_offset.y * 100.0;
            ui.horizontal(|ui| {
                ui.label("Offset X:");
                if ui
                    .add(
                        egui::DragValue::new(&mut off_x_cm)
                            .speed(0.5)
                            .range(-200.0..=200.0)
                            .suffix(" cm")
                            .fixed_decimals(1),
                    )
                    .changed()
                {
                    calc.tile_editor.config.origin_offset.x = off_x_cm * 0.01;
                    tile_changed = true;
                }
                ui.label("Y:");
                if ui
                    .add(
                        egui::DragValue::new(&mut off_y_cm)
                            .speed(0.5)
                            .range(-200.0..=200.0)
                            .suffix(" cm")
                            .fixed_decimals(1),
                    )
                    .changed()
                {
                    calc.tile_editor.config.origin_offset.y = off_y_cm * 0.01;
                    tile_changed = true;
                }
            });

            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Wyśrodkuj układ")
                    .on_hover_text("Symetrycznie rozkłada docinki przy przeciwległych krawędziach")
                    .clicked()
                {
                    calc.tile_editor
                        .center_tiles_on_surface(&calc.surface_editor.polygon);
                }
                if ui
                    .button("Optymalizuj przesunięcie (Offset)")
                    .on_hover_text(
                        "Automatycznie dobiera przesunięcie siatki startowej, aby zminimalizować wąskie docinki i żółte strefy ostrzeżeń",
                    )
                    .clicked()
                {
                    calc.tile_editor
                        .apply_aesthetic_offset_suggestion(&calc.surface_editor.polygon);
                }
            });

            ui.horizontal(|ui| {
                ui.label("Zapas:");
                tile_changed |= ui
                    .add(
                        egui::DragValue::new(&mut calc.tile_editor.config.waste_margin_pct)
                            .speed(0.5)
                            .range(0.0..=35.0)
                            .suffix(" %")
                            .fixed_decimals(0),
                    )
                    .changed();
                ui.label("Szt./paczka:");
                tile_changed |= ui
                    .add(
                        egui::DragValue::new(&mut calc.tile_editor.config.tiles_per_box)
                            .speed(1)
                            .range(1..=100),
                    )
                    .changed();
            });

            ui.separator();
            ui.label(RichText::new("Warstwy wizualizacji na płótnie").strong());
            ui.checkbox(
                &mut calc.tile_editor.show_tiles_overlay,
                "Pokaż siatkę ułożenia płytek na płótnie",
            );
            ui.checkbox(
                &mut calc.tile_editor.highlight_uncut_green,
                "Podświetl pełne płytki bez cięcia (Zielony)",
            );
            ui.checkbox(
                &mut calc.tile_editor.highlight_density_yellow,
                "Podświetl strefy dużego zagęszczenia docinek (Żółty)",
            );
            ui.checkbox(
                &mut calc.tile_editor.show_protruding_cuts,
                "Pokaż wystający obrys docinanych płytek",
            );

            if tile_changed {
                calc.tile_editor.mark_dirty();
                calc.ensure_up_to_date();
            }
        });
}

/// Center panel: Full-area 2D interactive Surface & Tile Canvas + aesthetic warning banner.
pub fn draw_calculators_center_panel(ui: &mut Ui, calc: &mut CalculatorUiState) {
    calc.ensure_up_to_date();

    // Top summary bar inside the central workspace
    egui::Frame::new()
        .fill(Color32::from_rgb(25, 29, 37))
        .stroke(Stroke::new(1.0, Color32::from_rgb(48, 55, 68)))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for mode in CalculatorSubMode::ALL {
                    if ui
                        .selectable_label(
                            calc.mode == mode,
                            RichText::new(mode.short_label()).strong(),
                        )
                        .clicked()
                    {
                        calc.mode = mode;
                        if mode == CalculatorSubMode::TileCalculator {
                            calc.tile_editor.show_tiles_overlay = true;
                        }
                    }
                }

                ui.separator();
                ui.label(
                    RichText::new(format!(
                        "Powierzchnia netto: {:.2} m²",
                        calc.surface_editor.metrics.net_area_m2
                    ))
                    .color(Color32::from_rgb(130, 215, 255))
                    .strong(),
                );
                ui.separator();
                ui.label(format!(
                    "Obwód: {:.2} m",
                    calc.surface_editor.metrics.outer_perimeter_m
                ));
                ui.separator();
                ui.colored_label(
                    Color32::from_rgb(95, 230, 140),
                    format!(
                        "Pełne (zielone): {} szt.",
                        calc.tile_editor.result.summary.full_uncut_count
                    ),
                );
                ui.separator();
                ui.label(
                    RichText::new(format!(
                        "Do zakupu (z zapasem): {} szt. ({} op.)",
                        calc.tile_editor.result.summary.total_tiles_with_waste,
                        calc.tile_editor.result.summary.boxes_needed
                    ))
                    .strong(),
                );
            });
        });

    ui.add_space(4.0);

    // Aesthetic warning banner at the bottom if warnings exist (or validation warning)
    let show_tile_layer =
        calc.mode == CalculatorSubMode::TileCalculator || calc.tile_editor.show_tiles_overlay;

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
    } else if show_tile_layer
        && calc.tile_editor.highlight_density_yellow
        && !calc.tile_editor.result.warnings.is_empty()
    {
        let warn_count = calc.tile_editor.result.warnings.len();
        egui::Frame::new()
            .fill(Color32::from_rgba_unmultiplied(44, 38, 20, 210))
            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(210, 175, 55, 160)))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        Color32::from_rgb(235, 195, 65),
                        format!("Uwaga estetyczna ({warn_count}): wąskie docinki przy krawędzi."),
                    );
                    if ui.small_button("Optymalizuj offset").clicked() {
                        calc.tile_editor
                            .apply_aesthetic_offset_suggestion(&calc.surface_editor.polygon);
                    }
                    ui.weak("(najedź na znacznik ! na płótnie po szczegóły)");
                });
            });
        ui.add_space(4.0);
    }

    // Interactive 2D Surface & Tile Canvas filling the rest of the central area
    let modified = draw_surface_and_tile_canvas(
        ui,
        &mut calc.surface_editor,
        &mut calc.tile_editor,
        &mut calc.canvas_view,
        show_tile_layer,
    );
    if modified {
        calc.ensure_up_to_date();
    }
}

/// Right upper panel: Detailed Surface $m^2$ summary card + Tile count & offcut savings summary card.
pub fn draw_calculators_right_upper(ui: &mut Ui, calc: &mut CalculatorUiState) {
    calc.ensure_up_to_date();

    let m = &calc.surface_editor.metrics;
    let s = &calc.tile_editor.result.summary;

    ui.heading("Wyniki Obliczeń");
    ui.label(RichText::new(&calc.surface_editor.surface_name).weak());
    ui.add_space(4.0);

    // Card 1: Surface Area (m²) Summary
    egui::Frame::new()
        .fill(Color32::from_rgb(27, 32, 42))
        .stroke(Stroke::new(1.0, Color32::from_rgb(58, 70, 92)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.label(
                RichText::new("1. Bilans Powierzchni (m²)")
                    .color(Color32::from_rgb(135, 195, 255))
                    .strong(),
            );
            ui.separator();
            summary_kv_row(
                ui,
                "Powierzchnia brutto:",
                &format!("{:.2} m²", m.gross_area_m2),
                Color32::from_rgb(215, 220, 230),
            );
            summary_kv_row(
                ui,
                &format!("Odliczone otwory ({}):", calc.surface_editor.openings.len()),
                &format!("−{:.2} m²", m.cutouts_area_m2),
                Color32::from_rgb(235, 145, 130),
            );
            summary_kv_row(
                ui,
                "Powierzchnia netto:",
                &format!("{:.2} m²", m.net_area_m2),
                Color32::from_rgb(110, 235, 155),
            );
            ui.separator();
            summary_kv_row(
                ui,
                "Obwód zewnętrzny:",
                &format!("{:.2} m", m.outer_perimeter_m),
                Color32::from_rgb(205, 210, 220),
            );
            if m.cutouts_perimeter_m > 0.0 {
                summary_kv_row(
                    ui,
                    "Obwód otworów:",
                    &format!("{:.2} m", m.cutouts_perimeter_m),
                    Color32::from_rgb(190, 195, 205),
                );
            }
            summary_kv_row(
                ui,
                "Wymiar gabarytowy:",
                &format!("{:.2} × {:.2} m", m.bounds.width(), m.bounds.depth()),
                Color32::from_rgb(185, 195, 210),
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
                RichText::new("2. Zapotrzebowanie na Płytki")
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
                "Wszystkie elementy cięte:",
                &format!("{} szt.", s.cut_pieces_count),
                Color32::from_rgb(140, 190, 235),
            );
            summary_kv_row(
                ui,
                "Docinki z odzysku odpadów:",
                &format!("{} szt.", s.reused_offcut_pieces_count),
                Color32::from_rgb(85, 215, 225),
            );
            summary_kv_row(
                ui,
                "Zaoszczędzone dzięki odzyskowi:",
                &format!("{} szt.", s.saved_tiles_by_reuse),
                if s.saved_tiles_by_reuse > 0 {
                    Color32::from_rgb(95, 235, 155)
                } else {
                    Color32::from_rgb(165, 175, 185)
                },
            );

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
                &format!("{} szt.", s.total_tiles_with_waste),
                Color32::from_rgb(255, 215, 90),
            );
            summary_kv_row(
                ui,
                &format!(
                    "Opakowania (po {} szt.):",
                    calc.tile_editor.config.tiles_per_box
                ),
                &format!("{} op.", s.boxes_needed),
                Color32::from_rgb(255, 225, 120),
            );
            summary_kv_row(
                ui,
                "Odpad rzeczywisty:",
                &format!("{:.1}%", s.waste_percentage_actual),
                Color32::from_rgb(195, 205, 215),
            );
        });
}

/// Right lower panel: Edge-by-edge & tile breakdown tables.
pub fn draw_calculators_right_lower(ui: &mut Ui, calc: &mut CalculatorUiState) {
    calc.ensure_up_to_date();

    ui.heading("Analiza Estetyki i Krawędzi");
    ui.add_space(4.0);

    // 1. Edge-by-edge measurement breakdown table
    egui::CollapsingHeader::new(
        RichText::new(format!(
            "Tabela Krawędzi ({})",
            calc.surface_editor.metrics.edges.len()
        ))
        .strong(),
    )
    .default_open(true)
    .show(ui, |ui| {
        egui::Grid::new("calc_edges_breakdown_grid")
            .striped(true)
            .num_columns(3)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                ui.strong("Krawędź");
                ui.strong("Długość (m)");
                ui.strong("Długość (cm)");
                ui.end_row();

                for (i, edge) in calc.surface_editor.metrics.edges.iter().enumerate() {
                    ui.label(format!("Odcinek #{}", i + 1));
                    ui.label(format!("{:.2} m", edge.length_m));
                    ui.label(format!("{:.0} cm", edge.length_m * 100.0));
                    ui.end_row();
                }
            });
    });

    ui.separator();

    // 2. Tile breakdown stats
    let sliver_count = calc
        .tile_editor
        .result
        .tiles
        .iter()
        .filter(|t| t.is_sliver)
        .count();
    egui::CollapsingHeader::new(
        RichText::new(format!(
            "Zestawienie Płytek ({} poz.)",
            calc.tile_editor.result.tiles.len()
        ))
        .strong(),
    )
    .default_open(true)
    .show(ui, |ui| {
        ui.label(format!(
            "Powierzchnia pojedynczej płytki: {:.4} m²",
            calc.tile_editor.config.shape.area_m2()
        ));
        ui.label(format!(
            "Pokryta powierzchnia łącznie: {:.2} m²",
            calc.tile_editor.result.summary.covered_area_m2
        ));
        ui.label(format!(
            "Zakupiona powierzchnia płytek: {:.2} m²",
            calc.tile_editor.result.summary.purchased_tile_area_m2
        ));
        if sliver_count > 0 {
            ui.colored_label(
                Color32::from_rgb(255, 145, 95),
                format!("Wąskie paski (< 4 cm): {sliver_count} szt."),
            );
        } else {
            ui.colored_label(
                Color32::from_rgb(100, 220, 145),
                "Wąskie paski (< 4 cm): 0 szt.",
            );
        }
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

fn dim_slider_row(ui: &mut Ui, label: &str, val: &mut f32, min: f32, max: f32) -> bool {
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
