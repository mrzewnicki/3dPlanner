//! Application shell: staged Import → Layout → Furnish workflow.

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use domain::{COORDINATE_SYSTEM, OpeningKind, WallSide};
use editor::ViewMode;
use egui::{LayerId, Ui, UiBuilder};
use furniture::FurnitureCategory;
use glam::Vec3;
use std::f32::consts::FRAC_PI_2;

use crate::MainCamera;
use crate::ai_client::{
    AiUiState, import_product_url, pick_image_path, start_floor_analyze, submit_manual_furniture,
    upload_floor_plan, upload_furniture_image,
};
use crate::camera::OrbitCamera;
use crate::project_io::{
    self, PersistState, camera_focus_array, load_from_server, load_local, pick_open_path,
    pick_save_path, save_local, save_to_server,
};
use crate::workflow::{WorkflowStage, WorkflowState};
use crate::workspace::Workspace;

pub fn ui_shell_system(
    mut contexts: EguiContexts,
    mut workspace: ResMut<Workspace>,
    mut persist: ResMut<PersistState>,
    mut ai: ResMut<AiUiState>,
    mut workflow: ResMut<WorkflowState>,
    cameras: Query<&OrbitCamera, With<MainCamera>>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    let focus = camera_focus_array(&cameras);

    let mut root = Ui::new(
        ctx.clone(),
        "shell_root".into(),
        UiBuilder::new()
            .layer_id(LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );

    egui::Panel::top("menubar").show(&mut root, |ui| {
        ui.horizontal(|ui| {
            ui.heading("Interior Designer");
            ui.separator();
            ui.label(&workspace.project.name);
            if workspace.dirty {
                ui.colored_label(egui::Color32::from_rgb(220, 160, 40), "• unsaved");
            }
            ui.separator();

            if ui
                .button("Save")
                .on_hover_text("Save project JSON (local file / browser storage)")
                .clicked()
            {
                let path = pick_save_path(&workspace);
                save_local(&mut workspace, &mut persist, focus, path);
            }
            if ui
                .button("Load")
                .on_hover_text("Load project JSON")
                .clicked()
            {
                let path = pick_open_path();
                load_local(&mut workspace, &mut persist, path);
            }
            if ui
                .button("Save server")
                .on_hover_text(format!("PUT/POST {}", persist.server_url))
                .clicked()
            {
                save_to_server(&mut workspace, &mut persist, focus);
            }
            if ui
                .button("Load server")
                .on_hover_text("GET /api/projects/{current id}")
                .clicked()
            {
                let id = workspace.project.id.to_string();
                load_from_server(&mut workspace, &mut persist, &id);
            }

            ui.separator();

            let can_undo = workspace.history.can_undo();
            let can_redo = workspace.history.can_redo();
            if ui
                .add_enabled(can_undo, egui::Button::new("Undo"))
                .on_hover_text("Ctrl+Z")
                .clicked()
            {
                workspace.undo();
            }
            if ui
                .add_enabled(can_redo, egui::Button::new("Redo"))
                .on_hover_text("Ctrl+Y")
                .clicked()
            {
                workspace.redo();
            }

            ui.separator();
            let mode = workspace.editor.view_mode;
            if ui
                .selectable_label(mode == ViewMode::TopDown2D, "2D")
                .on_hover_text("Top-down plan (V / 2)")
                .clicked()
            {
                workspace.set_view_mode(ViewMode::TopDown2D);
            }
            if ui
                .selectable_label(mode == ViewMode::Perspective3D, "3D")
                .on_hover_text("Perspective (V / 3)")
                .clicked()
            {
                workspace.set_view_mode(ViewMode::Perspective3D);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(format!("Phase 8 · {COORDINATE_SYSTEM}"));
            });
        });
    });

    egui::Panel::top("workflow_tabs").show(&mut root, |ui| {
        ui.horizontal(|ui| {
            let full_width = ui.available_width();
            let buttons_id = ui.id().with("workflow_stage_buttons");
            let buttons_width = ui
                .ctx()
                .data(|data| data.get_temp::<f32>(buttons_id).unwrap_or(0.0));
            ui.add_space(((full_width - buttons_width) * 0.5).max(0.0));

            let stage_buttons = ui.horizontal(|ui| {
                let stage = workflow.stage;
                if ui
                    .selectable_label(stage == WorkflowStage::Import, "1 · Import")
                    .on_hover_text("Upload and analyze a floor plan")
                    .clicked()
                {
                    workflow.go_import();
                }
                if ui
                    .selectable_label(stage == WorkflowStage::Layout, "2 · Layout")
                    .on_hover_text("Review and edit room geometry, then accept")
                    .clicked()
                {
                    workflow.go_layout(&mut workspace);
                }

                if workflow.plan_accepted {
                    if ui
                        .selectable_label(stage == WorkflowStage::Furnish, "3 · Furnish")
                        .on_hover_text("Place and arrange furniture")
                        .clicked()
                    {
                        let _ = workflow.try_go_furnish();
                    }
                } else {
                    ui.add_enabled(false, egui::Button::new("3 · Furnish"))
                        .on_hover_text("Accept the layout first");
                }
            });
            let measured = stage_buttons.response.rect.width();
            ui.ctx().data_mut(|data| data.insert_temp(buttons_id, measured));
            if (buttons_width - measured).abs() > 0.5 {
                ui.ctx().request_repaint();
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if workflow.plan_accepted {
                    ui.colored_label(egui::Color32::from_rgb(100, 180, 120), "Layout accepted");
                } else {
                    ui.weak("Layout not accepted yet");
                }
            });
        });
    });

    egui::Panel::left("left_panel")
        .default_size(280.0)
        .resizable(true)
        .show(&mut root, |ui| {
            match workflow.stage {
                WorkflowStage::Import => {
                    import_stage_panel(
                        ui,
                        &mut workspace,
                        &mut persist,
                        &mut ai,
                        &mut workflow,
                        focus,
                    );
                }
                WorkflowStage::Layout => {
                    layout_stage_panel(ui, &mut workspace, &mut workflow, &ai);
                }
                WorkflowStage::Furnish => {
                    furnish_stage_panel(ui, &mut workspace, &mut persist, &mut ai);
                }
            }
        });

    egui::Panel::right("right_panel")
        .default_size(280.0)
        .resizable(true)
        .show(&mut root, |ui| {
            match workflow.stage {
                WorkflowStage::Import => {
                    ui.heading("Import");
                    ui.weak("Upload a floor-plan image, then Analyze.");
                    ui.weak("When analysis finishes, rooms preview in the viewport and you move to Layout.");
                    ui.separator();
                    ui.weak("Manual path: switch to Layout and Create room, then Accept.");
                }
                WorkflowStage::Layout => {
                    ui.heading("Inspector");
                    if workspace.editor.selected_room.is_some() {
                        room_inspector(ui, &mut workspace);
                    } else {
                        ui.weak("Select a room to edit dimensions and openings.");
                    }
                    ui.separator();
                    ui.checkbox(&mut workspace.editor.wall_cutaway, "Wall cutaway (3D)")
                        .on_hover_text(
                            "Hides the south wall in perspective so the interior is visible",
                        );
                }
                WorkflowStage::Furnish => {
                    ui.heading("Inspector");
                    if workspace.editor.selected_furniture.is_some() {
                        furniture_inspector(ui, &mut workspace);
                    } else if workspace.editor.selected_room.is_some() {
                        room_inspector(ui, &mut workspace);
                    } else {
                        ui.weak("Select a room or furniture piece.");
                        ui.weak(
                            "Tip: LMB pick in the viewport, or use the room / furniture lists.",
                        );
                    }

                    ui.separator();
                    ui.checkbox(&mut workspace.editor.wall_cutaway, "Wall cutaway (3D)")
                        .on_hover_text(
                            "Hides the south wall in perspective so the interior is visible",
                        );

                    if !workspace.collision_warnings.is_empty() {
                        ui.separator();
                        ui.heading("Warnings");
                        ui.weak("Soft checks — placement is not blocked.");
                        for w in &workspace.collision_warnings {
                            ui.colored_label(
                                egui::Color32::from_rgb(220, 150, 40),
                                format!("⚠ {}", w.message()),
                            );
                        }
                    } else if workspace.editor.selected_furniture.is_some() {
                        ui.separator();
                        ui.weak("No collision warnings.");
                    }
                }
            }
        });

    egui::Panel::bottom("statusbar").show(&mut root, |ui| {
        ui.horizontal(|ui| {
            match workflow.stage {
                WorkflowStage::Import => {
                    ui.label("Import: Upload → Analyze · preview opens Layout");
                }
                WorkflowStage::Layout => {
                    ui.label(
                        "Layout: edit rooms in the inspector · Accept layout to unlock Furnish",
                    );
                }
                WorkflowStage::Furnish => {
                    ui.label(
                        "LMB: select/drag · Shift+LMB: multi · Esc: deselect · Q/E: rotate · Ctrl+Z/Y: undo/redo · V: 2D/3D",
                    );
                }
            }
            ui.separator();
            ui.label(format!("View: {}", workspace.editor.view_mode.label()));
            ui.separator();
            ui.weak(format!(
                "{} room(s) · {} furniture · undo {}",
                workspace.rooms.len(),
                workspace.furniture.len(),
                workspace.history.undo_len()
            ));
            ui.separator();
            if persist.last_error.is_some() {
                ui.colored_label(egui::Color32::from_rgb(220, 80, 80), &persist.status);
            } else if persist.status.to_ascii_lowercase().contains("fail") {
                ui.colored_label(egui::Color32::from_rgb(220, 80, 80), &persist.status);
            } else {
                ui.weak(&persist.status);
            }
        });
    });

    Ok(())
}

fn import_stage_panel(
    ui: &mut Ui,
    workspace: &mut Workspace,
    persist: &mut PersistState,
    ai: &mut AiUiState,
    workflow: &mut WorkflowState,
    camera_focus: [f32; 3],
) {
    ui.heading("Project");
    ui.label(format!("Units: {}", workspace.project.units.length.label()));
    ui.label(format!("ID: {}", workspace.project.id));
    ui.horizontal(|ui| {
        ui.label("API");
        ui.text_edit_singleline(&mut persist.server_url);
    });
    if ui
        .small_button("Load autosave")
        .on_hover_text("projects/autosave.json")
        .clicked()
    {
        load_local(
            workspace,
            persist,
            Some(
                std::path::PathBuf::from(project_io::LOCAL_PROJECTS_DIR)
                    .join(project_io::AUTOSAVE_FILENAME),
            ),
        );
    }

    ui.separator();
    floor_plan_import_panel(ui, workspace, persist, ai, workflow, camera_focus);
}

fn floor_plan_import_panel(
    ui: &mut Ui,
    workspace: &mut Workspace,
    persist: &mut PersistState,
    ai: &mut AiUiState,
    workflow: &mut WorkflowState,
    camera_focus: [f32; 3],
) {
    ui.heading("Floor plan");

    let busy = ai.busy || ai.floor_job_id.is_some();
    let analyzing = ai.floor_job_id.is_some();
    let uploading = ai.busy && ai.status_line.to_ascii_lowercase().contains("upload");
    let has_plan = ai.floor_plan_id.is_some();

    // In-flight loader for upload / analyze
    if uploading || analyzing {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(if analyzing {
                "Analyzing plan…"
            } else {
                "Uploading…"
            });
        });
        ui.add_space(4.0);
    } else if ai.status_is_error || status_looks_error(&ai.status_line) {
        ui.colored_label(egui::Color32::from_rgb(220, 100, 90), &ai.status_line);
        ui.add_space(4.0);
    }

    // Uploaded file card / empty state
    if let Some(name) = ai.floor_plan_filename.clone() {
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("🖼").size(22.0));
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(&name).strong());
                        let meta = if analyzing {
                            "Analyzing…".to_string()
                        } else if !ai.last_proposal_summary.is_empty() {
                            "Preview ready — open Layout".to_string()
                        } else {
                            "Ready to analyze".to_string()
                        };
                        ui.weak(meta);
                    });
                });
            });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new("Replace…"))
                .on_hover_text("Upload a different floor-plan image")
                .clicked()
            {
                try_upload_floor_plan(workspace, persist, ai, camera_focus);
            }
            if ui
                .add_enabled(!busy && has_plan, egui::Button::new("Analyze"))
                .on_hover_text("Analyze and preview rooms on the Layout tab")
                .clicked()
            {
                start_floor_analyze(persist, ai, workflow);
            }
        });
    } else {
        ui.weak("No plan uploaded yet.");
        ui.add_space(4.0);
        if ui
            .add_enabled(!busy, egui::Button::new("Upload PNG/JPG…"))
            .clicked()
        {
            try_upload_floor_plan(workspace, persist, ai, camera_focus);
        }
    }
}

fn try_upload_floor_plan(
    workspace: &mut Workspace,
    persist: &mut PersistState,
    ai: &mut AiUiState,
    camera_focus: [f32; 3],
) {
    let Some(path) = pick_image_path() else {
        ai.set_err("No image selected (or WASM unsupported)");
        return;
    };
    save_to_server(workspace, persist, camera_focus);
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

fn layout_stage_panel(
    ui: &mut Ui,
    workspace: &mut Workspace,
    workflow: &mut WorkflowState,
    ai: &AiUiState,
) {
    ui.heading("Layout");
    if !ai.status_line.is_empty() {
        let err = ai.status_is_error || status_looks_error(&ai.status_line);
        if err {
            ui.colored_label(egui::Color32::from_rgb(220, 100, 90), &ai.status_line);
        } else {
            ui.weak(&ai.status_line);
        }
    }
    if !ai.last_proposal_summary.is_empty() {
        ui.weak(&ai.last_proposal_summary);
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.heading("Rooms");
        if ui.button("＋ Create room").clicked() {
            workspace.create_room();
            workflow.has_layout_draft = true;
        }
    });

    if workspace.rooms.is_empty() {
        ui.colored_label(
            egui::Color32::from_rgb(180, 180, 120),
            "No rooms yet — Create room or Import → Analyze.",
        );
    } else {
        let selected = workspace.editor.selected_room;
        let mut pick: Option<domain::RoomId> = None;
        for room in &workspace.rooms {
            let is_sel = selected == Some(room.id);
            if ui
                .selectable_label(
                    is_sel,
                    format!(
                        "{}  ({:.1}×{:.1}×{:.1} m)",
                        room.name, room.width, room.depth, room.height
                    ),
                )
                .clicked()
            {
                pick = Some(room.id);
            }
        }
        if let Some(id) = pick {
            workspace.select_room(id);
        }
    }

    ui.separator();
    if workflow.plan_accepted {
        ui.colored_label(
            egui::Color32::from_rgb(100, 180, 120),
            "Layout accepted — Furnish is unlocked.",
        );
        if ui.button("Open Furnish").clicked() {
            let _ = workflow.try_go_furnish();
        }
    } else {
        ui.weak("Adjust rooms in the inspector, then accept to unlock Furnish.");
        let can_accept = !workspace.rooms.is_empty();
        if ui
            .add_enabled(can_accept, egui::Button::new("Accept layout"))
            .on_hover_text("Locks in the current rooms and unlocks Furnish")
            .clicked()
        {
            let _ = workflow.accept_layout(workspace);
        }
        if !can_accept {
            ui.weak("Need at least one room to accept.");
        }
    }
}

fn furnish_stage_panel(
    ui: &mut Ui,
    workspace: &mut Workspace,
    persist: &mut PersistState,
    ai: &mut AiUiState,
) {
    ui.heading("Furniture library");
    if workspace.editor.selected_room.is_none() {
        ui.weak("Select a room to place furniture.");
        let selected = workspace.editor.selected_room;
        let mut pick: Option<domain::RoomId> = None;
        for room in &workspace.rooms {
            let is_sel = selected == Some(room.id);
            if ui.selectable_label(is_sel, &room.name).clicked() {
                pick = Some(room.id);
            }
        }
        if let Some(id) = pick {
            workspace.select_room(id);
        }
    } else {
        ui.weak("Click an item to place it at room center.");
        let mut place: Option<String> = None;
        for def in &workspace.catalog {
            let label = format!(
                "{}  ({:.2}×{:.2}×{:.2} m)",
                def.name, def.dimensions.x, def.dimensions.y, def.dimensions.z
            );
            if ui.button(label).clicked() {
                place = Some(def.id.clone());
            }
        }
        if let Some(id) = place {
            let _ = workspace.place_furniture(&id);
        }
    }

    if let Some(room_id) = workspace.editor.selected_room {
        ui.separator();
        ui.heading("In this room");
        let items: Vec<(domain::EntityId, String)> = workspace
            .furniture_in_room(room_id)
            .map(|f| {
                let name = workspace
                    .catalog_def(&f.def_id)
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| f.def_id.clone());
                (f.id, name)
            })
            .collect();
        if items.is_empty() {
            ui.weak("No furniture placed.");
        } else {
            let selected_f = workspace.editor.selected_furniture;
            let mut pick_f: Option<domain::EntityId> = None;
            for (id, name) in &items {
                let multi = workspace.editor.selection.contains(id)
                    && workspace.editor.selection.len() > 1;
                let label = if multi {
                    format!("• {name}")
                } else {
                    name.clone()
                };
                if ui
                    .selectable_label(selected_f == Some(*id) || multi, label)
                    .clicked()
                {
                    pick_f = Some(*id);
                }
            }
            if let Some(id) = pick_f {
                workspace.select_furniture(id);
            }
        }
    }

    ui.separator();
    furnish_ai_panel(ui, workspace, persist, ai);

    ui.separator();
    snap_panel(ui, workspace);
}

fn furnish_ai_panel(
    ui: &mut Ui,
    workspace: &mut Workspace,
    persist: &mut PersistState,
    ai: &mut AiUiState,
) {
    ui.heading("AI / import");
    let busy = ai.busy || ai.furniture_job_id.is_some();
    show_ai_status(ui, ai, busy);

    ui.label("Furniture photo → definition");
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!busy, egui::Button::new("Analyze photo…"))
            .clicked()
        {
            if let Some(path) = pick_image_path() {
                upload_furniture_image(persist, ai, &path);
            } else {
                ai.set_err("No image selected");
            }
        }
        if ui
            .button("Place AI result")
            .on_hover_text("Adds pending definition to catalog and room")
            .clicked()
        {
            if let Some(def) = ai.pending_definition.take() {
                let _ = workspace.place_catalog_definition(def);
                ai.set_ok("Placed AI/manual furniture");
            } else {
                ai.set_err(
                    "No pending furniture definition — import, analyze, or create manual first",
                );
            }
        }
    });
    if !ai.last_furniture_name.is_empty() {
        ui.weak(&ai.last_furniture_name);
    }

    ui.separator();
    ui.label("Product URL import");
    ui.add_enabled(!busy, egui::TextEdit::singleline(&mut ai.product_url));
    if ui
        .add_enabled(!busy, egui::Button::new("Import from URL"))
        .on_hover_text("POST /api/furniture/from-url (Schema.org → OG → HTML)")
        .clicked()
    {
        import_product_url(persist, ai);
    }
    if !ai.last_import_warnings.is_empty() {
        ui.weak(&ai.last_import_warnings);
    }

    ui.label("Manual fallback / review");
    ui.text_edit_singleline(&mut ai.manual_name);
    ui.horizontal(|ui| {
        ui.label("Brand");
        ui.text_edit_singleline(&mut ai.manual_brand);
    });
    ui.text_edit_singleline(&mut ai.manual_description);
    egui::ComboBox::from_label("Category")
        .selected_text(ai.manual_category.label())
        .show_ui(ui, |ui| {
            for cat in [
                FurnitureCategory::Seating,
                FurnitureCategory::Table,
                FurnitureCategory::Sleeping,
                FurnitureCategory::Storage,
                FurnitureCategory::Desk,
                FurnitureCategory::Media,
            ] {
                ui.selectable_value(&mut ai.manual_category, cat, cat.label());
            }
        });
    ui.add(egui::Slider::new(&mut ai.manual_w, 0.2..=4.0).text("W"));
    ui.add(egui::Slider::new(&mut ai.manual_h, 0.2..=3.0).text("H"));
    ui.add(egui::Slider::new(&mut ai.manual_d, 0.2..=4.0).text("D"));
    if ui.button("Create manual definition").clicked() {
        submit_manual_furniture(persist, ai);
    }
}

fn show_ai_status(ui: &mut Ui, ai: &AiUiState, busy: bool) {
    let err = ai.status_is_error || status_looks_error(&ai.status_line);
    if busy {
        ui.colored_label(
            egui::Color32::from_rgb(120, 170, 220),
            format!("⏳ {}", ai.status_line),
        );
    } else if err {
        ui.colored_label(egui::Color32::from_rgb(220, 100, 90), &ai.status_line);
    } else {
        ui.weak(&ai.status_line);
    }
}

fn status_looks_error(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    l.contains("fail")
        || l.contains("error")
        || l.contains("unreachable")
        || l.contains("http ")
        || l.contains("requires native")
        || l.contains("paste a product")
        || l.contains("no pending")
        || l.contains("no image")
}

fn snap_panel(ui: &mut Ui, workspace: &mut Workspace) {
    ui.heading("Snapping");
    ui.checkbox(&mut workspace.editor.snap.enabled, "Grid snap");
    ui.add_enabled(
        workspace.editor.snap.enabled,
        egui::Slider::new(&mut workspace.editor.snap.grid_size, 0.05..=1.0).text("Grid (m)"),
    );
    ui.checkbox(&mut workspace.editor.snap.wall_snap, "Wall snap");
    ui.add_enabled(
        workspace.editor.snap.wall_snap,
        egui::Slider::new(&mut workspace.editor.snap.wall_snap_distance, 0.05..=0.5)
            .text("Wall pull (m)"),
    );
    ui.checkbox(
        &mut workspace.editor.snap.furniture_align,
        "Align to furniture",
    );
    ui.add_enabled(
        workspace.editor.snap.furniture_align,
        egui::Slider::new(
            &mut workspace.editor.snap.furniture_align_distance,
            0.05..=0.4,
        )
        .text("Align pull (m)"),
    );
}

fn room_inspector(ui: &mut Ui, workspace: &mut Workspace) {
    let Some(room_id) = workspace.editor.selected_room else {
        return;
    };

    let (mut name, mut width, mut depth, mut height, openings) = {
        let Some(room) = workspace.rooms.iter().find(|r| r.id == room_id) else {
            ui.label("Selected room missing.");
            return;
        };
        (
            room.name.clone(),
            room.width,
            room.depth,
            room.height,
            room.openings.clone(),
        )
    };

    ui.label("Room");
    ui.label(format!("ID: {room_id}"));
    if ui.text_edit_singleline(&mut name).changed() {
        workspace.set_selected_name(name);
    }

    ui.separator();
    ui.label("Dimensions (meters)");
    let mut changed = false;
    changed |= ui
        .add(egui::Slider::new(&mut width, 1.0..=30.0).text("Width (X)"))
        .changed();
    changed |= ui
        .add(egui::Slider::new(&mut depth, 1.0..=30.0).text("Depth (Z)"))
        .changed();
    changed |= ui
        .add(egui::Slider::new(&mut height, 1.0..=6.0).text("Height (Y)"))
        .changed();
    if changed {
        if let Err(err) = workspace.set_selected_dimensions(width, depth, height) {
            ui.colored_label(egui::Color32::from_rgb(220, 80, 80), err.to_string());
        }
    }

    if let Some(room) = workspace.selected_room() {
        ui.weak(format!("Floor area: {:.2} m²", room.floor_area()));
    }

    ui.separator();
    ui.heading("Openings");
    ui.horizontal(|ui| {
        if ui.button("Add door").clicked() {
            let _ = workspace.add_opening_to_selected(OpeningKind::Door, WallSide::South);
        }
        if ui.button("Add window").clicked() {
            let _ = workspace.add_opening_to_selected(OpeningKind::Window, WallSide::North);
        }
    });

    let mut remove: Option<domain::EntityId> = None;
    for opening in &openings {
        ui.horizontal(|ui| {
            ui.label(format!(
                "{} · {} · {:.2}×{:.2} m",
                opening.kind.label(),
                opening.wall.label(),
                opening.width,
                opening.height
            ));
            if ui.small_button("✕").clicked() {
                remove = Some(opening.id);
            }
        });
    }
    if let Some(id) = remove {
        workspace.remove_opening_from_selected(id);
    }
}

fn furniture_inspector(ui: &mut Ui, workspace: &mut Workspace) {
    let Some(id) = workspace.editor.selected_furniture else {
        return;
    };

    let sel_count = workspace.editor.selection.len().max(1);
    if sel_count > 1 {
        ui.label(format!("{sel_count} items selected"));
        ui.weak("Drag in viewport to move together. Inspector edits the primary item.");
        ui.separator();
    }

    let (def_name, mut x, mut z, yaw, mut w, mut h, mut d) = {
        let Some(f) = workspace.furniture.iter().find(|f| f.id == id) else {
            ui.label("Selected furniture missing.");
            return;
        };
        let name = workspace
            .catalog_def(&f.def_id)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| f.def_id.clone());
        (
            name,
            f.position.x,
            f.position.z,
            f.yaw,
            f.dimensions.x,
            f.dimensions.y,
            f.dimensions.z,
        )
    };

    ui.label("Furniture");
    ui.label(&def_name);
    ui.label(format!("ID: {id}"));

    ui.separator();
    ui.label("Transform");
    let mut moved = false;
    moved |= ui
        .add(egui::Slider::new(&mut x, -20.0..=40.0).text("X"))
        .changed();
    moved |= ui
        .add(egui::Slider::new(&mut z, -20.0..=20.0).text("Z"))
        .changed();
    if moved {
        workspace.move_selected_furniture(x, z);
    }

    let mut yaw_deg = yaw.to_degrees();
    if ui
        .add(egui::Slider::new(&mut yaw_deg, -180.0..=180.0).text("Yaw °"))
        .changed()
    {
        workspace.rotate_selected_furniture(yaw_deg.to_radians());
    }
    ui.horizontal(|ui| {
        if ui.button("⟲ −90°").clicked() {
            workspace.rotate_selected_by(-FRAC_PI_2);
        }
        if ui.button("⟳ +90°").clicked() {
            workspace.rotate_selected_by(FRAC_PI_2);
        }
    });

    ui.separator();
    ui.label("Dimensions (meters) — regenerates mesh");
    let mut dim_changed = false;
    dim_changed |= ui
        .add(egui::Slider::new(&mut w, 0.2..=4.0).text("Width (X)"))
        .changed();
    dim_changed |= ui
        .add(egui::Slider::new(&mut h, 0.2..=3.0).text("Height (Y)"))
        .changed();
    dim_changed |= ui
        .add(egui::Slider::new(&mut d, 0.2..=4.0).text("Depth (Z)"))
        .changed();
    if dim_changed {
        workspace.set_selected_furniture_dimensions(Vec3::new(w, h, d));
    }

    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("Duplicate").clicked() {
            let _ = workspace.duplicate_selected_furniture();
        }
        if ui.button("Delete").clicked() {
            workspace.delete_selected_furniture();
        }
    });
}
