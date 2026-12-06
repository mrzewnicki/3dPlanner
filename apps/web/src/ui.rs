//! Application shell: staged Project → Layout → Decorate → Furnish → Journey → Export workflow.

use bevy::prelude::*;
use bevy_egui::egui;
use domain::{COORDINATE_SYSTEM, OpeningKind, SurfaceKind, WallSide};
use editor::ViewMode;
use egui::Ui;
use furniture::{FurnitureCategory, is_builtin_definition_id};
use geometry::sample_sun;
use glam::Vec3;
use std::f32::consts::FRAC_PI_2;
use std::path::PathBuf;

use crate::ai_client::{
    AiUiState, begin_floor_plan_upload, begin_furniture_photo_analyze, import_product_url,
    start_floor_analyze, submit_manual_furniture,
};
use crate::i18n::{self, AppLocale, t, t_args, t_fmt};
use crate::image3d_client::{
    Image3dUiState, UiModelKind, UiScaleMode, approve_preview_to_library, cancel_local_3d_job,
    delete_server_furniture_library_item, pick_furniture_photo, refresh_image3d_status,
    start_local_3d_generation, trigger_model_install,
};
use crate::library_thumbs::LibraryThumbCache;
use crate::preview3d_pass::Preview3dPass;
use crate::journey::JourneyState;
use crate::print_export::{
    PrintExportState, export_left_lower, export_left_upper, export_right_lower, export_right_upper,
};
use crate::project_io::{
    PersistState, autosave_if_needed, delete_local_project, load_local,
    pick_open_path, save_local,
};
use crate::surface_materials::TEXTURE_PRESETS;
use crate::workflow::{WorkflowStage, WorkflowState};
use crate::workspace::Workspace;

/// Viewport hole left after the shell panels, in egui points (previous frame).
/// Clicks inside the window but outside this rect are UI, not world picks.
#[derive(Resource, Default)]
pub struct EguiViewportHole {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub pixels_per_point: f32,
    pub ready: bool,
}

impl EguiViewportHole {
    pub fn contains_cursor(&self, window: &bevy::window::Window, cursor: Vec2) -> bool {
        if !self.ready || self.pixels_per_point <= f32::EPSILON {
            return false;
        }
        let scale = window.scale_factor() as f32;
        let p = cursor * (scale / self.pixels_per_point);
        p.x >= self.min_x && p.x <= self.max_x && p.y >= self.min_y && p.y <= self.max_y
    }
}

pub fn draw_shell(
    ui: &mut Ui,
    mut workspace: &mut Workspace,
    mut persist: &mut PersistState,
    mut ai: &mut AiUiState,
    mut image3d: &mut Image3dUiState,
    mut workflow: &mut WorkflowState,
    mut journey: &mut JourneyState,
    mut print_export: &mut PrintExportState,
    calculators: &mut crate::calculators::CalculatorUiState,
    locale: &mut AppLocale,
    focus: [f32; 3],
    viewport_hole: &mut EguiViewportHole,
    preview3d: &Preview3dPass,
    library_thumbs: &mut LibraryThumbCache,
) {
    // Clone so panel layout can mutably borrow `ui` while windows use the context.
    // This `ui` is the pass root from `Context::run_ui`. Panels shrink its free
    // rect; egui then treats that hole as the 3D viewport and the panels as UI,
    // so inspector clicks are not also world picks that clear the selection.
    let ctx = ui.ctx().clone();
    let prev_snap = workspace.editor.snap.clone();
    let prev_cutaway = workspace.editor.wall_cutaway;
    let prev_selected_room = workspace.editor.selected_room;

    egui::Panel::top("menubar").show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.heading("Space Designer");
            ui.separator();
            ui.label(&workspace.project.name);
            ui.separator();

            if ui
                .button(t("menu.save"))
                .on_hover_text(t("menu.save_hint"))
                .clicked()
            {
                save_local(&mut workspace, &mut persist, focus, None);
            }
            if ui
                .button(t("menu.load"))
                .on_hover_text(t("menu.load_hint"))
                .clicked()
            {
                if let Some(path) = pick_open_path() {
                    load_local(&mut workspace, &mut persist, Some(path));
                }
            }

            ui.separator();
            ui.add_enabled_ui(true, |ui| {
                let is_pl = locale.is_pl();
                if ui
                    .selectable_label(is_pl, t("menu.lang_pl"))
                    .on_hover_text(t("menu.lang_hint"))
                    .clicked()
                {
                    locale.set_and_persist(i18n::LOCALE_PL);
                }
                if ui
                    .selectable_label(!is_pl, t("menu.lang_en"))
                    .on_hover_text(t("menu.lang_hint"))
                    .clicked()
                {
                    locale.set_and_persist(i18n::LOCALE_EN);
                }
            });

            ui.separator();

            let can_undo = workspace.history.can_undo();
            let can_redo = workspace.history.can_redo();
            if ui
                .add_enabled(can_undo, egui::Button::new(crate::i18n::t("menu.undo")))
                .on_hover_text("Ctrl+Z")
                .clicked()
            {
                workspace.undo();
            }
            if ui
                .add_enabled(can_redo, egui::Button::new(crate::i18n::t("menu.redo")))
                .on_hover_text("Ctrl+Y")
                .clicked()
            {
                workspace.redo();
            }

            ui.separator();
            let mode = workspace.editor.view_mode;
            let journey_active = workflow.stage == WorkflowStage::Journey;
            let calculators_active = workflow.stage == WorkflowStage::Calculators;
            ui.add_enabled_ui(!journey_active && !calculators_active, |ui| {
                if ui
                    .selectable_label(mode == ViewMode::TopDown2D, "2D")
                    .on_hover_text(if journey_active {
                        crate::i18n::t("menu.view_2d_journey_disabled")
                    } else if calculators_active {
                        crate::i18n::t("menu.view_disabled_calculators")
                    } else {
                        crate::i18n::t("menu.view_2d_hint")
                    })
                    .clicked()
                {
                    workspace.set_view_mode(ViewMode::TopDown2D);
                }
            });
            ui.add_enabled_ui(!calculators_active, |ui| {
                if ui
                    .selectable_label(mode == ViewMode::Perspective3D, "3D")
                    .on_hover_text(if calculators_active {
                        crate::i18n::t("menu.view_disabled_calculators")
                    } else {
                        crate::i18n::t("menu.view_3d_hint")
                    })
                    .clicked()
                {
                    workspace.set_view_mode(ViewMode::Perspective3D);
                }
            });

            if !journey_active && workflow.stage == WorkflowStage::Furnish {
                ui.separator();
                ui.checkbox(&mut workspace.editor.snap.show_guides, crate::i18n::t("menu.guides"))
                    .on_hover_text(crate::i18n::t("menu.guides_hint"));
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let upd_label = if let Some(st) = &persist.updater.last_status
                    && st.update_available
                {
                    t_fmt("menu.update_available", "version", &st.latest_version)
                } else {
                    t_fmt("menu.updates", "version", env!("CARGO_PKG_VERSION"))
                };
                if ui
                    .button(upd_label)
                    .on_hover_text(
                        crate::i18n::t("menu.updates_hint"),
                    )
                    .clicked()
                {
                    persist.updater.dialog_open = true;
                    if persist.updater.last_status.is_none() {
                        let srv = persist.server_url.clone();
                        crate::update_client::check_for_updates(&srv, &mut persist.updater);
                    }
                }
                ui.separator();
                ui.label(t_fmt("menu.phase", "coord", COORDINATE_SYSTEM));
            });
        });
    });

    egui::Panel::top("workflow_tabs").show(ui, |ui| {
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
                    .selectable_label(stage == WorkflowStage::Project, crate::i18n::t("workflow.project"))
                    .on_hover_text(crate::i18n::t("workflow.project_hint"))
                    .clicked()
                {
                    workflow.go_project(&mut workspace);
                    persist.invalidate_local_projects_cache();
                }
                if ui
                    .selectable_label(stage == WorkflowStage::Layout, crate::i18n::t("workflow.layout"))
                    .on_hover_text(crate::i18n::t("workflow.layout_hint"))
                    .clicked()
                {
                    workflow.go_layout(&mut workspace);
                }
                if ui
                    .selectable_label(stage == WorkflowStage::Decorate, crate::i18n::t("workflow.decorate"))
                    .on_hover_text(crate::i18n::t("workflow.decorate_hint"))
                    .clicked()
                {
                    workflow.go_decorate(&mut workspace);
                }
                if ui
                    .selectable_label(stage == WorkflowStage::Furnish, crate::i18n::t("workflow.furnish"))
                    .on_hover_text(crate::i18n::t("workflow.furnish_hint"))
                    .clicked()
                {
                    workflow.go_furnish(&mut workspace);
                }
                if ui
                    .selectable_label(stage == WorkflowStage::Calculators, crate::i18n::t("workflow.calculators"))
                    .on_hover_text(crate::i18n::t("workflow.calculators_hint"))
                    .clicked()
                {
                    workflow.go_calculators(&mut workspace);
                }
                if ui
                    .selectable_label(stage == WorkflowStage::Journey, crate::i18n::t("workflow.journey"))
                    .on_hover_text(crate::i18n::t("workflow.journey_hint"))
                    .clicked()
                {
                    workflow.go_journey(&mut workspace);
                }
                if ui
                    .selectable_label(stage == WorkflowStage::Export, crate::i18n::t("workflow.export"))
                    .on_hover_text(crate::i18n::t("workflow.export_hint"))
                    .clicked()
                {
                    workflow.go_export(&mut workspace);
                }
            });
            let measured = stage_buttons.response.rect.width();
            ui.ctx()
                .data_mut(|data| data.insert_temp(buttons_id, measured));
            if (buttons_width - measured).abs() > 0.5 {
                ui.ctx().request_repaint();
            }
        });
    });

    egui::Panel::left("left_panel")
        .default_size(280.0)
        .resizable(true)
        .show(ui, |ui| {
            let split_id = if workflow.stage == WorkflowStage::Calculators {
                "left_split_calculators"
            } else {
                "left_split"
            };
            let default_frac = if workflow.stage == WorkflowStage::Calculators {
                0.38
            } else {
                0.55
            };
            split_column_panel(ui, split_id, default_frac, |ui, slot| {
                match (workflow.stage, slot) {
                    (WorkflowStage::Project, ColumnSlot::Upper) => {
                        project_left_upper(ui, &mut workspace, &mut persist, &mut ai, focus);
                    }
                    (WorkflowStage::Project, ColumnSlot::Lower) => {
                        project_left_lower(ui);
                    }
                    (WorkflowStage::Layout, ColumnSlot::Upper) => {
                        layout_left_upper(ui, &mut workspace, &mut workflow, &ai);
                    }
                    (WorkflowStage::Layout, ColumnSlot::Lower) => {
                        layout_left_lower(ui, &mut workspace);
                    }
                    (WorkflowStage::Decorate, ColumnSlot::Upper) => {
                        decorate_left_upper(ui, &mut workspace);
                    }
                    (WorkflowStage::Decorate, ColumnSlot::Lower) => {
                        decorate_left_lower(ui, &mut workspace);
                    }
                    (WorkflowStage::Furnish, ColumnSlot::Upper) => {
                        furnish_left_upper(ui, &mut workspace, &mut workflow, &mut ai);
                    }
                    (WorkflowStage::Furnish, ColumnSlot::Lower) => {
                        furnish_left_lower(ui, &mut workspace);
                    }
                    (WorkflowStage::Calculators, ColumnSlot::Upper) => {
                        crate::calculators::draw_calculators_left_upper(
                            ui,
                            calculators,
                            &workspace,
                        );
                    }
                    (WorkflowStage::Calculators, ColumnSlot::Lower) => {
                        crate::calculators::draw_calculators_left_lower(ui, calculators);
                    }
                    (WorkflowStage::Journey, ColumnSlot::Upper) => {
                        journey_left_upper(ui, &mut journey, &workspace);
                    }
                    (WorkflowStage::Journey, ColumnSlot::Lower) => {
                        journey_left_lower(ui);
                    }
                    (WorkflowStage::Export, ColumnSlot::Upper) => {
                        export_left_upper(ui, &mut print_export, &workspace);
                    }
                    (WorkflowStage::Export, ColumnSlot::Lower) => {
                        export_left_lower(ui);
                    }
                }
            });
        });

    egui::Panel::right("right_panel")
        .default_size(280.0)
        .resizable(true)
        .show(ui, |ui| {
            split_column_panel(ui, "right_split", 0.55, |ui, slot| {
                match (workflow.stage, slot) {
                    (WorkflowStage::Project, ColumnSlot::Upper) => {}
                    (WorkflowStage::Project, ColumnSlot::Lower) => {
                        project_right_lower(ui, &mut workspace, &mut workflow);
                    }
                    (WorkflowStage::Layout, ColumnSlot::Upper) => {
                        layout_right_upper(ui, &mut workspace);
                    }
                    (WorkflowStage::Layout, ColumnSlot::Lower) => {
                        layout_right_lower(ui, &mut workspace, &mut workflow);
                    }
                    (WorkflowStage::Decorate, ColumnSlot::Upper) => {
                        decorate_right_upper(ui, &workspace);
                    }
                    (WorkflowStage::Decorate, ColumnSlot::Lower) => {
                        decorate_right_lower(ui, &mut workspace, &mut workflow);
                    }
                    (WorkflowStage::Furnish, ColumnSlot::Upper) => {
                        furnish_right_upper(ui, &mut workspace);
                    }
                    (WorkflowStage::Furnish, ColumnSlot::Lower) => {
                        furnish_right_lower(ui, &mut workspace, &mut workflow);
                    }
                    (WorkflowStage::Calculators, ColumnSlot::Upper) => {
                        crate::calculators::draw_calculators_right_upper(ui, calculators);
                    }
                    (WorkflowStage::Calculators, ColumnSlot::Lower) => {
                        crate::calculators::draw_calculators_right_lower(ui, calculators);
                    }
                    (WorkflowStage::Journey, ColumnSlot::Upper) => {
                        journey_right_upper(ui, &journey, &workspace);
                    }
                    (WorkflowStage::Journey, ColumnSlot::Lower) => {
                        journey_right_lower(ui);
                    }
                    (WorkflowStage::Export, ColumnSlot::Upper) => {
                        export_right_upper(ui, &print_export);
                    }
                    (WorkflowStage::Export, ColumnSlot::Lower) => {
                        export_right_lower(ui, &workspace);
                    }
                }
            });
        });

    {
        let mut open = ai.ai_dialog_open;
        let mut request_close = false;
        let vp = ctx.viewport_rect();
        let ai_w = 540.0_f32;
        let ai_h = 640.0_f32;
        let ai_pos = egui::pos2(
            (vp.center().x - ai_w * 0.5).max(vp.left() + 16.0),
            (vp.center().y - ai_h * 0.5).max(vp.top() + 16.0),
        );
        egui::Window::new(crate::i18n::t("dialog.ai_import_title"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([ai_w, ai_h])
            .default_pos(ai_pos)
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    furnish_ai_panel(ui, &mut workspace, &mut persist, &mut ai, &mut image3d);
                });
                ui.separator();
                if ui.button(crate::i18n::t("dialog.close")).clicked() {
                    request_close = true;
                }
            });
        if request_close {
            open = false;
        }
        ai.ai_dialog_open = open;
    }

    draw_image3d_preview_dialog(&ctx, persist, ai, image3d, preview3d);

    {
        let mut open = workflow.library_dialog_open;
        let mut request_close = false;
        let vp = ctx.viewport_rect();
        let screen_h = vp.height();
        let lib_w = 420.0_f32;
        let lib_h = (screen_h * 0.62).clamp(320.0, 520.0);
        let lib_pos = egui::pos2(
            (vp.center().x - lib_w * 0.5 + 40.0).max(vp.left() + 16.0),
            (vp.center().y - lib_h * 0.5 + 20.0).max(vp.top() + 16.0),
        );
        library_thumbs.drain_inbox(&ctx);
        egui::Window::new(crate::i18n::t("dialog.furniture_library_title"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([lib_w, lib_h])
            .default_pos(lib_pos)
            .max_height(screen_h * 0.8)
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                furnish_library_dialog(
                    ui,
                    &mut workspace,
                    &mut workflow,
                    persist,
                    library_thumbs,
                );
                ui.separator();
                if ui.button(crate::i18n::t("dialog.close")).clicked() {
                    request_close = true;
                }
            });
        if request_close {
            open = false;
        }
        workflow.library_dialog_open = open;
    }

    if let Some(path) = persist.pending_delete_project.clone() {
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| t("dialog.this_project"));
        let mut open = true;
        let mut confirm = false;
        let mut cancel = false;
        let vp = ctx.viewport_rect();
        let del_w = 320.0_f32;
        let del_h = 140.0_f32;
        let del_pos = egui::pos2(
            (vp.center().x - del_w * 0.5).max(vp.left() + 16.0),
            (vp.center().y - del_h * 0.5).max(vp.top() + 16.0),
        );
        egui::Window::new(crate::i18n::t("dialog.delete_project_title"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_size([del_w, del_h])
            .default_pos(del_pos)
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                ui.label(crate::i18n::t("dialog.cannot_undo"));
                ui.label(egui::RichText::new(file_name).strong());
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::t("dialog.cancel")).clicked() {
                        cancel = true;
                    }
                    if ui
                        .button(
                            egui::RichText::new(crate::i18n::t("dialog.delete"))
                                .color(egui::Color32::from_rgb(220, 90, 90)),
                        )
                        .clicked()
                    {
                        confirm = true;
                    }
                });
            });
        if confirm {
            delete_local_project(&mut persist, &path);
            persist.pending_delete_project = None;
        } else if cancel || !open {
            persist.pending_delete_project = None;
        }
    }

    if persist.updater.dialog_open {
        let mut open = persist.updater.dialog_open;
        let mut trigger_check = false;
        let mut trigger_download = false;
        let mut trigger_apply = false;
        let busy = persist.updater.checking
            || persist.updater.downloading
            || persist.updater.applying;
        egui::Window::new(crate::i18n::t("dialog.updates_title"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(480.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(&ctx, |ui| {
                ui.label(t_fmt(
                    "dialog.installed_version",
                    "version",
                    env!("CARGO_PKG_VERSION"),
                ));
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("dialog.github_repo"));
                    ui.text_edit_singleline(&mut persist.updater.repo_override);
                    if ui
                        .add_enabled(!busy, egui::Button::new(crate::i18n::t("dialog.check_updates")))
                        .clicked()
                    {
                        trigger_check = true;
                    }
                });
                ui.separator();
                ui.weak(
                    crate::i18n::t("dialog.updates_guarantee"),
                );
                ui.separator();

                if persist.updater.status_is_error {
                    ui.colored_label(
                        egui::Color32::from_rgb(220, 80, 80),
                        &persist.updater.status_message,
                    );
                } else {
                    ui.label(&persist.updater.status_message);
                }

                if let Some(st) = persist.updater.last_status.clone() {
                    ui.add_space(6.0);
                    ui.label(t_fmt("dialog.latest_release", "version", &st.latest_version));
                    if let Some(asset) = &st.asset_name {
                        ui.weak(t_fmt("dialog.update_package", "asset", asset));
                    }
                    if let Some(ref zip_path) = persist.updater.downloaded_zip_path {
                        ui.weak(t_fmt("dialog.update_saved_at", "path", zip_path));
                    }
                    if let Some(notes) = &st.notes
                        && !notes.trim().is_empty()
                    {
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .max_height(140.0)
                            .show(ui, |ui| {
                                ui.label(notes);
                            });
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if persist.updater.downloaded_zip_path.is_some() {
                            if ui
                                .add_enabled(
                                    !busy,
                                    egui::Button::new(crate::i18n::t("dialog.install_update")),
                                )
                                .on_hover_text(crate::i18n::t("dialog.install_update_hint"))
                                .clicked()
                            {
                                trigger_apply = true;
                            }
                        } else {
                            let can_download = st.update_available
                                && (st.can_download || st.asset_name.is_some())
                                && !busy;
                            if ui
                                .add_enabled(
                                    can_download,
                                    egui::Button::new(t_fmt(
                                        "dialog.download_update",
                                        "version",
                                        &st.latest_version,
                                    )),
                                )
                                .on_hover_text(crate::i18n::t("dialog.download_update_hint"))
                                .clicked()
                            {
                                trigger_download = true;
                            }
                        }
                        if let Some(url) = &st.release_url {
                            ui.hyperlink_to(crate::i18n::t("dialog.view_on_github"), url);
                        }
                    });
                }
            });
        persist.updater.dialog_open = open;
        if trigger_check {
            let srv = persist.server_url.clone();
            crate::update_client::check_for_updates(&srv, &mut persist.updater);
        }
        if trigger_download {
            let srv = persist.server_url.clone();
            crate::update_client::download_update(&srv, &mut persist.updater);
        }
        if trigger_apply {
            save_local(&mut workspace, &mut persist, focus, None);
            let srv = persist.server_url.clone();
            crate::update_client::apply_update(&srv, &mut persist.updater);
        }
    }

    egui::Panel::bottom("statusbar").show(ui, |ui| {
        ui.horizontal(|ui| {
            match workflow.stage {
                WorkflowStage::Project => {
                    ui.label(crate::i18n::t("status.hint.project"));
                }
                WorkflowStage::Layout => {
                    ui.label(crate::i18n::t("status.hint.layout"));
                }
                WorkflowStage::Decorate => {
                    ui.label(
                        crate::i18n::t("status.hint.decorate"),
                    );
                }
                WorkflowStage::Furnish => {
                    ui.label(
                        crate::i18n::t("status.hint.furnish"),
                    );
                }
                WorkflowStage::Calculators => {
                    ui.label(
                        crate::i18n::t("status.hint.calculators"),
                    );
                }
                WorkflowStage::Journey => {
                    ui.label(
                        crate::i18n::t("status.hint.journey"),
                    );
                }
                WorkflowStage::Export => {
                    ui.label(
                        crate::i18n::t("status.hint.export"),
                    );
                }
            }
            ui.separator();
            ui.label(t_fmt(
                "status.view",
                "mode",
                workspace.editor.view_mode.label(),
            ));
            ui.separator();
            {
                let north_label = i18n::north_status_label(workspace.north_face);
                if workspace.lighting_enabled {
                    let h = workspace.time_of_day.floor() as u32;
                    let m = ((workspace.time_of_day.fract() * 60.0).round() as u32).min(59);
                    let period = i18n::sun_period_label(
                        sample_sun(
                            workspace.time_of_day,
                            WallSide::north_yaw_radians(workspace.north_face),
                        )
                        .period,
                    );
                    let time = format!("{h:02}:{m:02}");
                    ui.weak(t_args(
                        "status.north_lighting_on",
                        &[
                            ("north", &north_label),
                            ("time", &time),
                            ("period", &period),
                        ],
                    ));
                } else {
                    ui.weak(t_fmt("status.north_lighting_off", "north", &north_label));
                }
            }
            ui.separator();
            ui.weak(t_args(
                "status.counts",
                &[
                    ("rooms", &workspace.rooms.len().to_string()),
                    ("furniture", &workspace.furniture.len().to_string()),
                    ("undo", &workspace.history.undo_len().to_string()),
                ],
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

    if workspace.editor.snap != prev_snap
        || workspace.editor.wall_cutaway != prev_cutaway
        || workspace.editor.selected_room != prev_selected_room
    {
        workspace.dirty = true;
    }
    if workspace.dirty && !ctx.egui_is_using_pointer() {
        autosave_if_needed(&mut workspace, &mut persist, focus);
    }

    if workflow.stage == WorkflowStage::Calculators {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(ui.style())
                    .fill(egui::Color32::from_rgb(18, 21, 27))
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ui, |ui| {
                crate::calculators::draw_calculators_center_panel(ui, calculators);
            });
        viewport_hole.ready = false;
    } else {
        let hole = ui.available_rect_before_wrap();
        viewport_hole.min_x = hole.min.x;
        viewport_hole.min_y = hole.min.y;
        viewport_hole.max_x = hole.max.x;
        viewport_hole.max_y = hole.max.y;
        viewport_hole.pixels_per_point = ctx.pixels_per_point();
        viewport_hole.ready = hole.width() > 1.0 && hole.height() > 1.0;
    }
}

#[derive(Clone, Copy)]
enum ColumnSlot {
    Upper,
    Lower,
}

/// Resizable upper/lower split inside a side panel. Fraction is persisted per `id`.
fn split_column_panel(
    ui: &mut Ui,
    id: impl Into<egui::Id>,
    default_frac: f32,
    mut add_contents: impl FnMut(&mut Ui, ColumnSlot),
) {
    let id = id.into();
    let sep_h = 8.0;
    let min_pane = 72.0;
    let available = ui.available_rect_before_wrap();
    let total_h = available.height().max(sep_h + min_pane * 2.0);
    let width = available.width();

    let mut frac = ui
        .ctx()
        .data_mut(|d| d.get_persisted::<f32>(id).unwrap_or(default_frac))
        .clamp(0.15, 0.85);

    let usable = (total_h - sep_h).max(min_pane * 2.0);
    let upper_h = (usable * frac).clamp(min_pane, usable - min_pane);
    let lower_h = usable - upper_h;

    ui.allocate_ui_with_layout(
        egui::vec2(width, upper_h),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            egui::ScrollArea::vertical()
                .id_salt(id.with("upper_scroll"))
                .max_height(upper_h)
                .show(ui, |ui| add_contents(ui, ColumnSlot::Upper));
        },
    );

    let (sep_rect, sep_response) =
        ui.allocate_exact_size(egui::vec2(width, sep_h), egui::Sense::click_and_drag());
    if sep_response.hovered() || sep_response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if sep_response.dragged()
        && let Some(pointer) = ui.ctx().pointer_latest_pos()
    {
        let rel = (pointer.y - available.top()).clamp(min_pane, usable - min_pane);
        frac = (rel / usable).clamp(0.15, 0.85);
    }
    ui.ctx().data_mut(|d| d.insert_persisted(id, frac));

    ui.painter().hline(
        sep_rect.x_range(),
        sep_rect.center().y,
        egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
    );

    ui.allocate_ui_with_layout(
        egui::vec2(width, lower_h),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            egui::ScrollArea::vertical()
                .id_salt(id.with("lower_scroll"))
                .max_height(lower_h)
                .show(ui, |ui| add_contents(ui, ColumnSlot::Lower));
        },
    );
}

fn format_project_modified_at(updated_at: chrono::DateTime<chrono::Utc>) -> String {
    let local = updated_at.with_timezone(&chrono::Local);
    let when = if &*rust_i18n::locale() == crate::i18n::LOCALE_PL {
        local.format("%d.%m.%Y %H:%M").to_string()
    } else {
        local.format("%Y-%m-%d %H:%M").to_string()
    };
    t_args("project.modified", &[("when", &when)])
}

fn project_left_upper(
    ui: &mut Ui,
    workspace: &mut Workspace,
    persist: &mut PersistState,
    ai: &mut AiUiState,
    camera_focus: [f32; 3],
) {
    ui.heading(crate::i18n::t("workflow.project"));
    ui.horizontal(|ui| {
        ui.label(crate::i18n::t("project.name"));
        let mut name = workspace.project.name.clone();
        if ui.text_edit_singleline(&mut name).changed() {
            workspace.project.name = name;
            workspace.dirty = true;
        }
    });
    ui.weak(format!(
        "{} · {}",
        workspace.project.units.length.label(),
        workspace.project.id
    ));

    ui.separator();
    ui.horizontal(|ui| {
        ui.heading(crate::i18n::t("project.saved_heading"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .small_button(crate::i18n::t("project.open_file"))
                .on_hover_text(crate::i18n::t("project.open_file_hint"))
                .clicked()
            {
                if let Some(path) = pick_open_path() {
                    load_local(workspace, persist, Some(path));
                }
            }
        });
    });
    ui.weak(crate::i18n::t("project.open_hint"));

    let locals = persist.cached_local_projects().to_vec();
    let current = persist.last_local_path.clone();
    if locals.is_empty() {
        ui.weak(crate::i18n::t("project.none_yet"));
    } else {
        let mut load_path: Option<PathBuf> = None;
        let mut ask_delete: Option<PathBuf> = None;
        egui::ScrollArea::vertical()
            .max_height(220.0)
            .show(ui, |ui| {
                for entry in &locals {
                    let is_current = current.as_ref().is_some_and(|p| p == &entry.path);
                    let mut row = egui::Frame::group(ui.style())
                        .inner_margin(egui::Margin::symmetric(8, 6));
                    if is_current {
                        row = row.stroke(egui::Stroke::new(
                            2.0,
                            egui::Color32::from_rgb(64, 140, 255),
                        ));
                    }
                    row.show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(&entry.title).strong());
                                        if is_current {
                                            ui.weak(crate::i18n::t("project.current"));
                                        }
                                    });
                                    if let Some(updated_at) = entry.updated_at {
                                        ui.weak(format_project_modified_at(updated_at));
                                    }
                                    if entry.updated_at.is_some()
                                        || entry.room_count > 0
                                        || entry.furniture_count > 0
                                    {
                                        ui.weak(t_args(
                                            "project.stats",
                                            &[
                                                ("rooms", &entry.room_count.to_string()),
                                                ("furniture", &entry.furniture_count.to_string()),
                                            ],
                                        ));
                                    }
                                    if entry.is_autosave {
                                        ui.weak(crate::i18n::t("project.crash_recovery"));
                                    } else {
                                        ui.weak(
                                            egui::RichText::new(&entry.file_name).small().weak(),
                                        );
                                    }
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .small_button(crate::i18n::t("dialog.delete"))
                                            .on_hover_text(crate::i18n::t("project.delete_hint"))
                                            .clicked()
                                        {
                                            ask_delete = Some(entry.path.clone());
                                        }
                                        if !is_current
                                            && ui
                                                .button(crate::i18n::t("project.open"))
                                                .on_hover_text(crate::i18n::t("project.load_hint"))
                                                .clicked()
                                        {
                                            load_path = Some(entry.path.clone());
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(4.0);
                }
            });
        if let Some(path) = load_path {
            load_local(workspace, persist, Some(path));
        }
        if let Some(path) = ask_delete {
            persist.pending_delete_project = Some(path);
        }
    }

    if !persist.status.is_empty() && persist.status != crate::i18n::t("status.ready") {
        ui.add_space(4.0);
        let err = persist.last_error.is_some() || status_looks_error(&persist.status);
        if err {
            ui.colored_label(egui::Color32::from_rgb(220, 100, 90), &persist.status);
        } else {
            ui.weak(&persist.status);
        }
    }

    ui.separator();
    orientation_lighting_panel(ui, workspace);
    ui.separator();
    floor_plan_import_panel(ui, workspace, persist, ai, camera_focus);
}

fn project_left_lower(ui: &mut Ui) {
    ui.heading(crate::i18n::t("project.selection"));
    ui.weak(crate::i18n::t("project.tools_below"));
}

fn project_right_lower(ui: &mut Ui, workspace: &mut Workspace, workflow: &mut WorkflowState) {
    ui.heading(crate::i18n::t("project.show_hide"));
    show_hide_common(ui, workspace, workflow);
}

fn orientation_lighting_panel(ui: &mut Ui, workspace: &mut Workspace) {
    ui.heading(crate::i18n::t("project.orientation"));

    ui.label(crate::i18n::t("project.true_north"));
    let mut north = workspace.north_face;
    egui::ComboBox::from_id_salt("north_face")
        .selected_text(i18n::wall_edge_label(north))
        .show_ui(ui, |ui| {
            for face in WallSide::ALL {
                ui.selectable_value(&mut north, face, i18n::wall_edge_label(face));
            }
        });
    if north != workspace.north_face {
        workspace.north_face = north;
        workspace.dirty = true;
    }

    ui.horizontal(|ui| {
        for true_dir in [
            WallSide::North,
            WallSide::East,
            WallSide::South,
            WallSide::West,
        ] {
            let geo = WallSide::from_true_cardinal(true_dir, workspace.north_face);
            ui.weak(format!(
                "{}:{}",
                true_dir.label().chars().next().unwrap_or('?'),
                match geo {
                    WallSide::South => "top",
                    WallSide::North => "bot",
                    WallSide::West => "left",
                    WallSide::East => "right",
                }
            ));
        }
    });

    draw_compass_widget(ui, workspace.north_face);

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let mut lighting = workspace.lighting_enabled;
        if ui
            .checkbox(&mut lighting, crate::i18n::t("project.lighting"))
            .on_hover_text(crate::i18n::t("project.lighting_hint"))
            .changed()
        {
            workspace.lighting_enabled = lighting;
            workspace.dirty = true;
        }
    });

    let mut hour = workspace.time_of_day;
    let tod_enabled = workspace.lighting_enabled;
    let changed = ui
        .add_enabled(
            tod_enabled,
            egui::Slider::new(&mut hour, 0.0..=23.99)
                .text(crate::i18n::t("project.time_of_day"))
                .suffix(" h"),
        )
        .changed();
    if changed {
        workspace.time_of_day = hour;
        workspace.dirty = true;
    }
    if tod_enabled {
        let h = hour.floor() as u32;
        let m = ((hour.fract() * 60.0).round() as u32).min(59);
        let sample = sample_sun(hour, WallSide::north_yaw_radians(workspace.north_face));
        ui.weak(t_args("project.sun_status", &[("time", &format!("{h:02}:{m:02}")), ("period", &i18n::sun_period_label(sample.period))]));
    } else {
        ui.weak(crate::i18n::t("project.lights_off"));
    }
}

fn draw_compass_widget(ui: &mut Ui, north_face: WallSide) {
    let size = egui::vec2(72.0, 72.0);
    let (rect, _response) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let radius = size.x * 0.42;
    painter.circle_stroke(
        center,
        radius,
        egui::Stroke::new(1.0, egui::Color32::from_gray(120)),
    );

    // Plan view: +X right, −Z up (top of plan). egui +Y is down ⇒ offset (x, z).
    let tip_for = |true_dir: WallSide, scale: f32| {
        let geo = WallSide::from_true_cardinal(true_dir, north_face);
        let yaw = WallSide::north_yaw_radians(geo);
        let (x, z) = yaw.sin_cos();
        center + egui::vec2(x * radius * scale, z * radius * scale)
    };

    let tip = tip_for(WallSide::North, 0.78);
    painter.line_segment(
        [center, tip],
        egui::Stroke::new(2.0, egui::Color32::from_rgb(200, 70, 70)),
    );
    painter.text(
        tip,
        egui::Align2::CENTER_CENTER,
        "N",
        egui::FontId::proportional(14.0),
        egui::Color32::from_rgb(220, 90, 90),
    );
    for (label, face) in [
        ("E", WallSide::East),
        ("S", WallSide::South),
        ("W", WallSide::West),
    ] {
        painter.text(
            tip_for(face, 0.62),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(11.0),
            egui::Color32::from_gray(160),
        );
    }
}

fn floor_plan_import_panel(
    ui: &mut Ui,
    workspace: &mut Workspace,
    persist: &mut PersistState,
    ai: &mut AiUiState,
    camera_focus: [f32; 3],
) {
    ui.heading(crate::i18n::t("project.floor_plan"));

    let busy = ai.busy || ai.floor_job_id.is_some();
    let analyzing = ai.floor_job_id.is_some();
    let uploading = ai.busy && ai.status_line.to_ascii_lowercase().contains("upload");
    let has_plan = ai.floor_plan_id.is_some();

    // In-flight loader for upload / analyze
    if uploading || analyzing {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(if analyzing {
                crate::i18n::t("project.analyzing")
            } else {
                crate::i18n::t("project.uploading")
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
                    ui.label(egui::RichText::new("IMG").size(16.0).strong());
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(&name).strong());
                        let meta = if analyzing {
                            crate::i18n::t("project.analyzing_short").to_string()
                        } else if !ai.last_proposal_summary.is_empty() {
                            crate::i18n::t("project.preview_ready").to_string()
                        } else {
                            crate::i18n::t("project.ready_analyze").to_string()
                        };
                        ui.weak(meta);
                    });
                });
            });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new(crate::i18n::t("project.replace")))
                .on_hover_text(crate::i18n::t("project.replace_hint"))
                .clicked()
            {
                try_upload_floor_plan(workspace, persist, ai, camera_focus);
            }
            if ui
                .add_enabled(!busy && has_plan, egui::Button::new(crate::i18n::t("project.analyze")))
                .on_hover_text(crate::i18n::t("project.analyze_hint"))
                .clicked()
            {
                start_floor_analyze(persist, ai);
            }
        });
    } else {
        ui.weak(crate::i18n::t("project.no_plan"));
        ui.add_space(4.0);
        if ui
            .add_enabled(!busy, egui::Button::new(crate::i18n::t("project.upload")))
            .on_hover_text(crate::i18n::t("project.upload_hint"))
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
    begin_floor_plan_upload(workspace, persist, ai, camera_focus);
}

fn layout_left_upper(
    ui: &mut Ui,
    workspace: &mut Workspace,
    workflow: &mut WorkflowState,
    ai: &AiUiState,
) {
    ui.heading(crate::i18n::t("workflow.layout"));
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
        ui.heading(crate::i18n::t("layout.rooms"));
        if ui.button(crate::i18n::t("layout.create_room")).clicked() {
            workspace.create_room();
            workflow.has_layout_draft = true;
        }
    });

    if workspace.rooms.is_empty() {
        ui.colored_label(
            egui::Color32::from_rgb(180, 180, 120),
            crate::i18n::t("layout.no_rooms"),
        );
    } else {
        let selected = workspace.editor.selected_room;
        let mut pick: Option<domain::RoomId> = None;
        let mut focus: Option<domain::RoomId> = None;
        for room in &workspace.rooms {
            let is_sel = selected == Some(room.id);
            let response = ui.selectable_label(
                is_sel,
                format!(
                    "{}  ({:.1}×{:.1}×{:.1} m)",
                    room.name, room.width, room.depth, room.height
                ),
            );
            if response.double_clicked() {
                focus = Some(room.id);
            } else if response.clicked() {
                pick = Some(room.id);
            }
        }
        if let Some(id) = focus {
            workspace.select_room_for_focus(id);
        } else if let Some(id) = pick {
            workspace.select_room(id);
        }
    }
}

fn layout_left_lower(ui: &mut Ui, workspace: &mut Workspace) {
    ui.heading(crate::i18n::t("layout.selected_room"));
    let mut selected_name = workspace
        .editor
        .selected_room
        .and_then(|id| workspace.rooms.iter().find(|r| r.id == id))
        .map(|r| r.name.clone());
    if let Some(ref mut name) = selected_name {
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("project.name"));
            if ui
                .add(
                    egui::TextEdit::singleline(name)
                        .desired_width(160.0)
                        .hint_text(crate::i18n::t("layout.room_name")),
                )
                .changed()
            {
                workspace.set_selected_name(name.clone());
            }
        });
    } else {
        ui.weak(crate::i18n::t("layout.select_room_name"));
    }
}

fn layout_right_upper(ui: &mut Ui, workspace: &mut Workspace) {
    ui.heading(crate::i18n::t("layout.inspector"));
    if workspace.editor.selected_room.is_some() {
        room_inspector(ui, workspace);
    } else {
        ui.weak(crate::i18n::t("layout.select_room_edit"));
    }
}

fn show_hide_common(ui: &mut Ui, workspace: &mut Workspace, workflow: &mut WorkflowState) {
    if ui
        .checkbox(&mut workflow.blueprint, crate::i18n::t("layout.blueprint"))
        .on_hover_text(crate::i18n::t("layout.blueprint_hint"))
        .changed()
    {
        workspace.mark_visual_style_dirty();
    }
    ui.checkbox(&mut workflow.show_room_dimensions, crate::i18n::t("layout.room_dimensions"))
        .on_hover_text(crate::i18n::t("layout.room_dimensions_hint"));
    ui.checkbox(&mut workflow.show_room_labels, crate::i18n::t("layout.room_names_floor"))
        .on_hover_text(crate::i18n::t("layout.room_names_floor_hint"));
    ui.checkbox(&mut workspace.editor.wall_cutaway, crate::i18n::t("layout.wall_cutaway"))
        .on_hover_text(crate::i18n::t("layout.wall_cutaway_hint"));
}

fn layout_right_lower(ui: &mut Ui, workspace: &mut Workspace, workflow: &mut WorkflowState) {
    ui.heading(crate::i18n::t("project.show_hide"));
    show_hide_common(ui, workspace, workflow);
}

fn decorate_left_upper(ui: &mut Ui, workspace: &mut Workspace) {
    ui.heading(crate::i18n::t("workflow.decorate"));
    ui.weak(crate::i18n::t("decorate.hint"));

    ui.separator();
    ui.heading(crate::i18n::t("layout.rooms"));
    if workspace.rooms.is_empty() {
        ui.weak(crate::i18n::t("decorate.no_rooms"));
        return;
    }

    let selected_room = workspace.editor.selected_room;
    let mut pick_room: Option<domain::RoomId> = None;
    let mut focus_room: Option<domain::RoomId> = None;
    for room in &workspace.rooms {
        let is_sel = selected_room == Some(room.id);
        let response = ui.selectable_label(is_sel, &room.name);
        if response.double_clicked() {
            focus_room = Some(room.id);
        } else if response.clicked() {
            pick_room = Some(room.id);
        }
    }
    if let Some(id) = focus_room {
        workspace.select_room_for_focus(id);
    } else if let Some(id) = pick_room {
        workspace.select_room(id);
        if workspace.editor.selected_surface.is_none() {
            workspace.select_surface(id, SurfaceKind::Floor);
        }
    }

    let Some(room_id) = workspace.editor.selected_room else {
        ui.weak(crate::i18n::t("decorate.select_room"));
        return;
    };

    ui.separator();
    ui.heading(crate::i18n::t("decorate.surfaces"));
    let selected_surface = workspace.editor.selected_surface;
    let north_face = workspace.north_face;
    let mut pick_surface: Option<SurfaceKind> = None;
    let mut focus_surface: Option<SurfaceKind> = None;
    for kind in SurfaceKind::ALL {
        let is_sel = selected_surface == Some(kind);
        let response = ui.selectable_label(is_sel, i18n::surface_kind_label(kind, north_face));
        if response.double_clicked() {
            focus_surface = Some(kind);
        } else if response.clicked() {
            pick_surface = Some(kind);
        }
    }
    if let Some(kind) = focus_surface {
        workspace.select_surface(room_id, kind);
        workspace.focus_selected_surface();
    } else if let Some(kind) = pick_surface {
        workspace.select_surface(room_id, kind);
    }

    if matches!(
        workspace.editor.selected_surface,
        Some(SurfaceKind::Wall(_))
    ) {
        ui.add_space(4.0);
        if ui
            .button(crate::i18n::t("decorate.apply_all_walls"))
            .on_hover_text(crate::i18n::t("decorate.apply_all_walls_hint"))
            .clicked()
        {
            workspace.apply_selected_wall_finish_to_all_walls();
        }
    }
}

fn decorate_left_lower(ui: &mut Ui, workspace: &mut Workspace) {
    ui.heading(crate::i18n::t("decorate.surface_finish"));
    if workspace.editor.selected_surface.is_none() {
        ui.weak(crate::i18n::t("decorate.pick_surface"));
        return;
    }
    if let (Some(room_id), Some(kind)) = (
        workspace.editor.selected_room,
        workspace.editor.selected_surface,
    ) {
        if let Some(room) = workspace.rooms.iter().find(|r| r.id == room_id) {
            ui.label(format!(
                "{} · {}",
                room.name,
                i18n::surface_kind_label(kind, workspace.north_face)
            ));
        }
    }
    ui.separator();
    surface_finish_editor(ui, workspace);
}

fn decorate_right_upper(ui: &mut Ui, workspace: &Workspace) {
    ui.heading(crate::i18n::t("decorate.surface"));
    if let (Some(room_id), Some(kind)) = (
        workspace.editor.selected_room,
        workspace.editor.selected_surface,
    ) {
        if let Some(room) = workspace.rooms.iter().find(|r| r.id == room_id) {
            ui.label(format!(
                "{} · {}",
                room.name,
                i18n::surface_kind_label(kind, workspace.north_face)
            ));
            ui.weak(crate::i18n::t("decorate.edit_below"));
            return;
        }
    }
    ui.weak(crate::i18n::t("decorate.select_surface_ctx"));
}

fn decorate_right_lower(ui: &mut Ui, workspace: &mut Workspace, workflow: &mut WorkflowState) {
    ui.heading(crate::i18n::t("project.show_hide"));
    show_hide_common(ui, workspace, workflow);
    ui.checkbox(&mut workflow.show_ceilings, crate::i18n::t("decorate.show_ceilings"))
        .on_hover_text(crate::i18n::t("decorate.show_ceilings_hint"));
}

fn surface_finish_editor(ui: &mut Ui, workspace: &mut Workspace) {
    let Some(room_id) = workspace.editor.selected_room else {
        return;
    };
    let Some(kind) = workspace.editor.selected_surface else {
        return;
    };

    #[cfg(target_arch = "wasm32")]
    if let Some((mime, data)) = take_pending_texture() {
        let asset_id = workspace.add_texture(mime, data);
        if let Some(finish) = workspace
            .rooms
            .iter()
            .find(|r| r.id == room_id)
            .map(|r| r.surface_finish(kind).clone())
        {
            let mut next = finish;
            next.texture_asset_id = Some(asset_id);
            workspace.set_surface_finish(room_id, kind, next);
        }
    }

    let Some(finish) = workspace
        .rooms
        .iter()
        .find(|r| r.id == room_id)
        .map(|r| r.surface_finish(kind).clone())
    else {
        return;
    };

    let mut color = egui::Color32::from_rgb(
        (finish.color[0] * 255.0) as u8,
        (finish.color[1] * 255.0) as u8,
        (finish.color[2] * 255.0) as u8,
    );
    ui.label(crate::i18n::t("decorate.color"));
    if ui.color_edit_button_srgba(&mut color).changed() {
        let mut next = finish.clone();
        next.color = [
            color.r() as f32 / 255.0,
            color.g() as f32 / 255.0,
            color.b() as f32 / 255.0,
        ];
        workspace.set_surface_finish(room_id, kind, next);
    }

    ui.add_space(4.0);
    ui.label(crate::i18n::t("decorate.texture_preset"));
    ui.horizontal_wrapped(|ui| {
        for (id, label) in TEXTURE_PRESETS {
            let selected = finish.texture_preset.as_deref() == Some(*id);
            if ui.selectable_label(selected, *label).clicked() {
                let mut next = finish.clone();
                next.texture_preset = Some((*id).to_string());
                workspace.set_surface_finish(room_id, kind, next);
            }
        }
        if ui
            .selectable_label(finish.texture_preset.is_none(), crate::i18n::t("decorate.none"))
            .clicked()
        {
            let mut next = finish.clone();
            next.texture_preset = None;
            workspace.set_surface_finish(room_id, kind, next);
        }
    });

    ui.add_space(4.0);
    ui.label(crate::i18n::t("decorate.custom_texture"));
    ui.horizontal(|ui| {
        if ui
            .button(crate::i18n::t("decorate.upload"))
            .on_hover_text(crate::i18n::t("decorate.upload_hint"))
            .clicked()
        {
            if let Some((mime, data)) = pick_texture_bytes() {
                let asset_id = workspace.add_texture(mime, data);
                let mut next = finish.clone();
                next.texture_asset_id = Some(asset_id);
                workspace.set_surface_finish(room_id, kind, next);
            }
        }
        if finish.texture_asset_id.is_some() && ui.small_button(crate::i18n::t("decorate.clear_texture")).clicked() {
            let mut next = finish.clone();
            next.texture_asset_id = None;
            workspace.set_surface_finish(room_id, kind, next);
        }
    });
    if let Some(id) = &finish.texture_asset_id {
        ui.weak(t_fmt("decorate.texture_id", "id", &id));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn pick_texture_bytes() -> Option<(String, Vec<u8>)> {
    let path = rfd::FileDialog::new()
        .add_filter(
            "Images",
            &["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff"],
        )
        .pick_file()?;
    let data = std::fs::read(&path).ok()?;
    let mime = match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg".into(),
        "webp" => "image/webp".into(),
        "gif" => "image/gif".into(),
        "bmp" => "image/bmp".into(),
        "tif" | "tiff" => "image/tiff".into(),
        _ => "image/png".into(),
    };
    Some((mime, data))
}

#[cfg(target_arch = "wasm32")]
fn pick_texture_bytes() -> Option<(String, Vec<u8>)> {
    // Async browser picker fills PENDING_TEXTURES; apply on the next UI frame.
    begin_browser_texture_pick();
    take_pending_texture()
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static PENDING_TEXTURES: std::cell::RefCell<Vec<(String, Vec<u8>)>> =
        std::cell::RefCell::new(Vec::new());
}

#[cfg(target_arch = "wasm32")]
fn take_pending_texture() -> Option<(String, Vec<u8>)> {
    PENDING_TEXTURES.with(|q| q.borrow_mut().pop())
}

#[cfg(target_arch = "wasm32")]
fn begin_browser_texture_pick() {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use web_sys::HtmlInputElement;

    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    let Ok(input) = document.create_element("input") else {
        return;
    };
    let Ok(input) = input.dyn_into::<HtmlInputElement>() else {
        return;
    };
    input.set_type("file");
    input.set_accept(
        "image/*,.png,.jpg,.jpeg,.webp,.gif,.bmp,.tif,.tiff,image/png,image/jpeg,image/webp,image/gif,image/bmp,image/tiff",
    );

    let input_clone = input.clone();
    let onchange = Closure::<dyn FnMut(web_sys::Event)>::wrap(Box::new(move |_evt| {
        let Some(file) = input_clone.files().and_then(|files| files.get(0)) else {
            return;
        };
        let mime = file.type_();
        let mime = if mime.is_empty() {
            "image/png".to_string()
        } else {
            mime
        };
        let reader = web_sys::FileReader::new().ok();
        let Some(reader) = reader else {
            return;
        };
        let reader_clone = reader.clone();
        let mime_clone = mime.clone();
        let onload = Closure::<dyn FnMut(web_sys::Event)>::wrap(Box::new(move |_e| {
            if let Ok(result) = reader_clone.result() {
                if let Some(buffer) = result.dyn_ref::<js_sys::ArrayBuffer>() {
                    let bytes = js_sys::Uint8Array::new(buffer).to_vec();
                    PENDING_TEXTURES.with(|q| q.borrow_mut().push((mime_clone.clone(), bytes)));
                }
            }
        }));
        reader.set_onload(Some(onload.as_ref().unchecked_ref()));
        onload.forget();
        let _ = reader.read_as_array_buffer(&file);
    }));
    input.set_onchange(Some(onchange.as_ref().unchecked_ref()));
    onchange.forget();
    input.click();
}

fn journey_left_upper(ui: &mut Ui, journey: &mut JourneyState, workspace: &Workspace) {
    ui.heading(crate::i18n::t("workflow.journey"));
    ui.weak(
        crate::i18n::t("journey.intro"),
    );
    ui.separator();

    ui.label(crate::i18n::t("journey.person_height"));
    let mut height_cm = journey.height_cm();
    if ui
        .add(egui::Slider::new(&mut height_cm, 120.0..=200.0).suffix(" cm"))
        .changed()
    {
        journey.set_height_cm(height_cm);
    }
    ui.weak(crate::i18n::t("journey.eye_hint"));

    ui.separator();
    ui.label(crate::i18n::t("journey.controls"));
    ui.weak(crate::i18n::t("journey.wasd"));
    ui.weak(crate::i18n::t("journey.shift"));
    ui.weak(crate::i18n::t("journey.click_look"));
    ui.weak(crate::i18n::t("journey.esc_look"));

    ui.separator();
    if ui
        .button(crate::i18n::t("journey.respawn"))
        .on_hover_text(crate::i18n::t("journey.respawn_hint"))
        .clicked()
    {
        journey.pending_respawn = true;
    }
    if let Some(room) = workspace
        .selected_room()
        .or_else(|| workspace.rooms.first())
    {
        ui.weak(t_fmt("journey.spawn_room", "name", &room.name));
    } else {
        ui.weak(crate::i18n::t("journey.no_rooms"));
    }
}

fn journey_left_lower(ui: &mut Ui) {
    ui.heading(crate::i18n::t("project.selection"));
    ui.weak(crate::i18n::t("journey.no_editor"));
}

fn journey_right_upper(ui: &mut Ui, journey: &JourneyState, workspace: &Workspace) {
    ui.heading(crate::i18n::t("workflow.journey"));
    ui.weak(crate::i18n::t("journey.look_hint"));
    ui.separator();
    ui.label(t_fmt("journey.eye_height", "cm", format!("{:.0}", journey.height_cm())));
    ui.label(t_args(
        "journey.position",
        &[
            ("x", &format!("{:.2}", journey.position.x)),
            ("z", &format!("{:.2}", journey.position.z)),
        ],
    ));
    if let Some(room) = workspace.rooms.iter().find(|r| {
        let hw = r.width * 0.5;
        let hd = r.depth * 0.5;
        journey.position.x >= r.origin_x - hw
            && journey.position.x <= r.origin_x + hw
            && journey.position.z >= r.origin_z - hd
            && journey.position.z <= r.origin_z + hd
    }) {
        ui.label(t_fmt("journey.room", "name", &room.name));
    } else {
        ui.weak(crate::i18n::t("journey.room_none"));
    }
    if journey.looking {
        ui.colored_label(
            egui::Color32::from_rgb(100, 180, 120),
            crate::i18n::t("journey.looking"),
        );
    } else {
        ui.weak(crate::i18n::t("journey.click_to_look"));
    }
}

fn journey_right_lower(ui: &mut Ui) {
    ui.heading(crate::i18n::t("project.show_hide"));
    ui.weak(crate::i18n::t("journey.no_toggles"));
}

fn furnish_left_upper(
    ui: &mut Ui,
    workspace: &mut Workspace,
    workflow: &mut WorkflowState,
    ai: &mut AiUiState,
) {
    ui.heading(crate::i18n::t("workflow.furnish"));

    ui.horizontal(|ui| {
        if ui
            .button(crate::i18n::t("furnish.library_btn"))
            .on_hover_text(crate::i18n::t("furnish.library_hint"))
            .clicked()
        {
            workflow.library_dialog_open = true;
        }
        if ui
            .button(crate::i18n::t("furnish.ai_btn"))
            .on_hover_text(crate::i18n::t("furnish.ai_hint"))
            .clicked()
        {
            ai.ai_dialog_open = true;
        }
    });

    ui.separator();
    ui.heading(crate::i18n::t("furnish.in_room"));
    let mut groups: Vec<(usize, String, Vec<(domain::EntityId, String)>)> = Vec::new();
    for f in &workspace.furniture {
        let name = workspace
            .catalog_def(&f.def_id)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| f.def_id.clone());
        let (order, room_name) =
            furniture_room_group(workspace, f.room_id, f.position.x, f.position.z);
        if let Some(group) = groups.iter_mut().find(|(o, _, _)| *o == order) {
            group.2.push((f.id, name));
        } else {
            groups.push((order, room_name, vec![(f.id, name)]));
        }
    }
    groups.sort_by_key(|(order, _, _)| *order);

    if groups.is_empty() {
        ui.weak(crate::i18n::t("furnish.none_placed"));
    } else {
        let selected_f = workspace.editor.selected_furniture;
        let mut pick_f: Option<domain::EntityId> = None;
        let mut focus_f: Option<domain::EntityId> = None;
        for (_, room_name, items) in &groups {
            ui.strong(room_name);
            for (id, name) in items {
                let multi =
                    workspace.editor.selection.contains(id) && workspace.editor.selection.len() > 1;
                let label = if multi {
                    format!("• {name}")
                } else {
                    name.clone()
                };
                let response = ui.selectable_label(selected_f == Some(*id) || multi, label);
                if response.double_clicked() {
                    focus_f = Some(*id);
                } else if response.clicked() {
                    pick_f = Some(*id);
                }
            }
        }
        if let Some(id) = focus_f {
            workspace.select_furniture(id);
            workspace.focus_furniture(id);
        } else if let Some(id) = pick_f {
            workspace.select_furniture(id);
        }
    }
}

/// Room list order for a placed object: footprint that contains it, then its assigned room.
fn furniture_room_group(
    workspace: &Workspace,
    room_id: domain::RoomId,
    x: f32,
    z: f32,
) -> (usize, String) {
    let contains = |room: &domain::Room| {
        let hw = room.width * 0.5;
        let hd = room.depth * 0.5;
        x >= room.origin_x - hw
            && x <= room.origin_x + hw
            && z >= room.origin_z - hd
            && z <= room.origin_z + hd
    };
    if let Some((idx, room)) = workspace
        .rooms
        .iter()
        .enumerate()
        .find(|(_, room)| room.id == room_id && contains(room))
    {
        return (idx, room.name.clone());
    }
    if let Some((idx, room)) = workspace
        .rooms
        .iter()
        .enumerate()
        .find(|(_, room)| contains(room))
    {
        return (idx, room.name.clone());
    }
    if let Some((idx, room)) = workspace
        .rooms
        .iter()
        .enumerate()
        .find(|(_, room)| room.id == room_id)
    {
        return (idx, room.name.clone());
    }
    (usize::MAX, crate::i18n::t("furnish.outside").into())
}

fn furnish_library_dialog(
    ui: &mut Ui,
    workspace: &mut Workspace,
    workflow: &mut WorkflowState,
    persist: &PersistState,
    thumbs: &mut LibraryThumbCache,
) {
    if workspace.rooms.is_empty() {
        ui.colored_label(
            egui::Color32::from_rgb(220, 150, 40),
            crate::i18n::t("furnish.create_room_first"),
        );
        ui.separator();
    } else {
        ui.weak(crate::i18n::t("furnish.place_hint"));
    }

    let filter_label = workflow
        .library_filter_category
        .map(i18n::furniture_category_label)
        .unwrap_or_else(|| t("furnish.all"));
    ui.horizontal(|ui| {
        ui.label(crate::i18n::t("furnish.search"));
        ui.add(
            egui::TextEdit::singleline(&mut workflow.library_search)
                .desired_width(120.0)
                .hint_text(crate::i18n::t("furnish.search_hint")),
        );
        if !workflow.library_search.is_empty()
            && ui.small_button("✕").on_hover_text(crate::i18n::t("furnish.clear_search")).clicked()
        {
            workflow.library_search.clear();
        }
        ui.label(crate::i18n::t("furnish.category"));
        egui::ComboBox::from_id_salt("library_filter_category")
            .selected_text(filter_label)
            .width(100.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut workflow.library_filter_category, None, crate::i18n::t("furnish.all"));
                for cat in FurnitureCategory::ALL {
                    ui.selectable_value(
                        &mut workflow.library_filter_category,
                        Some(cat),
                        i18n::furniture_category_label(cat),
                    );
                }
            });
    });

    let query = workflow.library_search.trim().to_ascii_lowercase();
    let category = workflow.library_filter_category;
    let match_ids: Vec<String> = workspace
        .catalog
        .iter()
        .filter(|def| category.is_none_or(|cat| def.category == cat))
        .filter(|def| {
            if query.is_empty() {
                return true;
            }
            let name = def.name.to_ascii_lowercase();
            let id = def.id.to_ascii_lowercase();
            let brand = def.brand.as_deref().unwrap_or("").to_ascii_lowercase();
            let desc = def
                .description
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase();
            name.contains(&query)
                || id.contains(&query)
                || brand.contains(&query)
                || desc.contains(&query)
                || i18n::furniture_category_label(def.category).to_ascii_lowercase().contains(&query)
        })
        .map(|def| def.id.clone())
        .collect();

    // Warm thumbnails for visible entries (procedural = sync, imported = async PNG).
    {
        let ctx = ui.ctx().clone();
        for id in &match_ids {
            if let Some(def) = workspace.catalog.iter().find(|d| d.id == *id) {
                thumbs.ensure(&ctx, def, &persist.server_url);
            }
        }
    }

    ui.separator();
    ui.weak(t_fmt("furnish.items_count", "n", match_ids.len()));

    let can_place = !workspace.rooms.is_empty();
    let mut place: Option<String> = None;
    let mut remove: Option<String> = None;
    const THUMB_UI: f32 = 56.0;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if match_ids.is_empty() {
                ui.weak(crate::i18n::t("furnish.no_match"));
            } else {
                for id in &match_ids {
                    let Some(def) = workspace.catalog.iter().find(|d| d.id == *id) else {
                        continue;
                    };
                    let user_added = !is_builtin_definition_id(&def.id);
                    let is_glb =
                        matches!(def.geometry, furniture::GeometrySpec::ImportedModel { .. });
                    let suffix = if is_glb {
                        t("furnish.suffix_glb")
                    } else if user_added {
                        t("furnish.suffix_custom")
                    } else {
                        String::new()
                    };
                    let label = format!(
                        "{}  · {}\n{:.2}×{:.2}×{:.2} m{}",
                        def.name,
                        i18n::furniture_category_label(def.category),
                        def.dimensions.x,
                        def.dimensions.y,
                        def.dimensions.z,
                        suffix
                    );

                    ui.horizontal(|ui| {
                        let thumb_size = egui::vec2(THUMB_UI, THUMB_UI);
                        if let Some(tex) = thumbs.texture(id) {
                            ui.add(
                                egui::Image::new(tex)
                                    .fit_to_exact_size(thumb_size)
                                    .corner_radius(4.0),
                            );
                        } else if thumbs.is_loading(id) {
                            let (rect, _) =
                                ui.allocate_exact_size(thumb_size, egui::Sense::hover());
                            ui.painter().rect_filled(
                                rect,
                                4.0,
                                egui::Color32::from_rgb(48, 50, 54),
                            );
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "…",
                                egui::FontId::proportional(16.0),
                                egui::Color32::from_rgb(160, 165, 170),
                            );
                        } else {
                            let (rect, _) =
                                ui.allocate_exact_size(thumb_size, egui::Sense::hover());
                            ui.painter().rect_filled(
                                rect,
                                4.0,
                                egui::Color32::from_rgb(55, 58, 62),
                            );
                        }

                        let place_w = if user_added {
                            (ui.available_width() - 72.0).max(80.0)
                        } else {
                            ui.available_width()
                        };
                        let row = ui.add_enabled(
                            can_place,
                            egui::Button::new(label).min_size([place_w, THUMB_UI].into()),
                        );
                        if row.clicked() {
                            place = Some(id.clone());
                        }
                        if user_added
                            && ui
                                .small_button(crate::i18n::t("furnish.remove"))
                                .on_hover_text(
                                    crate::i18n::t("furnish.remove_hint"),
                                )
                                .clicked()
                        {
                            remove = Some(id.clone());
                        }
                    });
                    ui.add_space(4.0);
                }
            }
        });

    if let Some(id) = place {
        let _ = workspace.place_furniture(&id);
    }
    if let Some(id) = remove {
        thumbs.invalidate(&id);
        let _ = workspace.remove_user_catalog_definition(&id);
        delete_server_furniture_library_item(persist, &id);
    }
}

fn furnish_left_lower(ui: &mut Ui, workspace: &mut Workspace) {
    ui.heading(crate::i18n::t("layout.inspector"));
    if workspace.editor.selected_furniture.is_some() {
        furniture_inspector(ui, workspace);
    } else {
        ui.weak(crate::i18n::t("furnish.select_furniture"));
        ui.weak(crate::i18n::t("furnish.hint_lmb"));
        ui.weak(crate::i18n::t("furnish.hint_arrows"));
        ui.weak(crate::i18n::t("furnish.hint_ctrl"));
    }
}

fn furnish_right_upper(ui: &mut Ui, workspace: &mut Workspace) {
    snap_panel(ui, workspace);
}

fn furnish_right_lower(ui: &mut Ui, workspace: &mut Workspace, workflow: &mut WorkflowState) {
    ui.heading(crate::i18n::t("project.show_hide"));
    show_hide_common(ui, workspace, workflow);
    ui.checkbox(&mut workspace.editor.snap.show_guides, crate::i18n::t("furnish.measurement_guides"))
        .on_hover_text(crate::i18n::t("furnish.measurement_guides_hint"));
    ui.indent("furnish_guide_suboptions", |ui| {
        ui.add_enabled_ui(workspace.editor.snap.show_guides, |ui| {
            ui.checkbox(
                &mut workspace.editor.snap.show_room_boundary_guides,
                crate::i18n::t("furnish.room_boundary_guides"),
            )
            .on_hover_text(crate::i18n::t("furnish.room_boundary_guides_hint"));
            ui.checkbox(
                &mut workspace.editor.snap.show_alignment_guides,
                crate::i18n::t("furnish.alignment_lines"),
            )
            .on_hover_text(crate::i18n::t("furnish.alignment_lines_hint"));
        });
    });
}

fn sync_import_into_image3d(ai: &mut AiUiState, image3d: &mut Image3dUiState) {
    let urls_changed = ai.imported_image_urls != image3d.product_image_candidates;
    if urls_changed {
        image3d.product_image_candidates = ai.imported_image_urls.clone();
        image3d.selected_product_image_idx = 0;
        if !image3d.product_image_candidates.is_empty() {
            image3d.use_product_image = true;
        }
    }
    // Prefer the photo previously sent to GPT as Local 3D input.
    let suggest_gpt_photo = ai.needs_image3d_handoff
        || (ai.ai_import_step == 1
            && image3d.selected_photo_bytes.is_none()
            && !image3d.use_product_image
            && ai.gpt_reference_photo_bytes.is_some());
    if suggest_gpt_photo {
        if let (Some(name), Some(bytes)) = (
            ai.gpt_reference_photo_name.clone(),
            ai.gpt_reference_photo_bytes.clone(),
        ) {
            image3d.selected_photo_name = Some(name);
            image3d.selected_photo_bytes = Some(bytes);
            image3d.use_product_image = false;
        }
    }
    // Copy GPT/URL/manual metadata while preparing (step 0) or after an explicit handoff.
    let handoff = ai.needs_image3d_handoff || urls_changed || ai.ai_import_step == 0;
    if handoff {
        if !ai.manual_name.is_empty() {
            image3d.item_name = ai.manual_name.clone();
        }
        image3d.category = ai.manual_category;
        image3d.target_w = ai.manual_w;
        image3d.target_h = ai.manual_h;
        image3d.target_d = ai.manual_d;
        image3d.use_target_dimensions = true;
        ai.needs_image3d_handoff = false;
    }
}

fn furnish_ai_panel(
    ui: &mut Ui,
    workspace: &mut Workspace,
    persist: &mut PersistState,
    ai: &mut AiUiState,
    image3d: &mut Image3dUiState,
) {
    if !image3d.status_checked_once {
        image3d.status_checked_once = true;
        refresh_image3d_status(persist, image3d);
    }
    sync_import_into_image3d(ai, image3d);

    // Auto-advance to preview when a local mesh is ready.
    if image3d.completed_job_id.is_some() && ai.ai_import_step < 2 {
        ai.ai_import_step = 2;
    }

    draw_ai_import_step_bar(ui, ai);

    ui.add_space(6.0);
    match ai.ai_import_step {
        0 => draw_ai_source_gpt_step(ui, workspace, persist, ai),
        1 => draw_local_image3d_section(ui, persist, ai, image3d),
        _ => draw_image3d_preview_step(ui, persist, ai, image3d),
    }

    ui.add_space(8.0);
    ui.separator();
    ui.horizontal(|ui| {
        let step = ai.ai_import_step;
        if ui
            .add_enabled(step > 0, egui::Button::new(crate::i18n::t("ai.back")))
            .clicked()
        {
            ai.ai_import_step = step.saturating_sub(1);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let next_label = match step {
                0 => crate::i18n::t("ai.next_local3d"),
                1 => crate::i18n::t("ai.next_preview"),
                _ => crate::i18n::t("ai.next"),
            };
            let can_next = step < 2;
            if ui
                .add_enabled(can_next, egui::Button::new(next_label))
                .clicked()
            {
                if step == 0 {
                    ai.needs_image3d_handoff = true;
                }
                ai.ai_import_step = (step + 1).min(2);
            }
        });
    });
}

fn draw_ai_import_step_bar(ui: &mut Ui, ai: &mut AiUiState) {
    let labels = [crate::i18n::t("ai.step1"), crate::i18n::t("ai.step2"), crate::i18n::t("ai.step3")];
    ui.horizontal(|ui| {
        for (idx, label) in labels.iter().enumerate() {
            let selected = ai.ai_import_step as usize == idx;
            if ui.selectable_label(selected, label.as_str()).clicked() {
                if idx == 1 && ai.ai_import_step == 0 {
                    ai.needs_image3d_handoff = true;
                }
                ai.ai_import_step = idx as u8;
            }
            if idx + 1 < labels.len() {
                ui.weak(">");
            }
        }
    });
    ui.separator();
    match ai.ai_import_step {
        0 => ui.weak(
            crate::i18n::t("ai.step1_hint"),
        ),
        1 => ui.weak(
            crate::i18n::t("ai.step2_hint"),
        ),
        _ => ui.weak(crate::i18n::t("ai.step3_hint")),
    };
}

fn draw_ai_source_gpt_step(
    ui: &mut Ui,
    workspace: &mut Workspace,
    persist: &mut PersistState,
    ai: &mut AiUiState,
) {
    let busy = ai.busy || ai.furniture_job_id.is_some();
    show_ai_status(ui, ai, busy);
    ui.add_space(4.0);

    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.strong(crate::i18n::t("ai.gpt_photo"));
        ui.small(crate::i18n::t("ai.gpt_photo_hint"));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new(crate::i18n::t("ai.analyze_photo")))
                .on_hover_text(crate::i18n::t("ai.analyze_photo_hint"))
                .clicked()
            {
                begin_furniture_photo_analyze(persist, ai);
            }
            if ui
                .button(crate::i18n::t("ai.place_procedural"))
                .on_hover_text(crate::i18n::t("ai.place_procedural_hint"))
                .clicked()
            {
                if let Some(def) = ai.pending_definition.take() {
                    let _ = workspace.place_catalog_definition(def);
                    ai.set_ok(crate::i18n::t("ai.placed"));
                } else {
                    ai.set_err(
                        crate::i18n::t("ai.no_pending"),
                    );
                }
            }
        });
        if !ai.last_furniture_name.is_empty() {
            ui.weak(&ai.last_furniture_name);
        }
        if let Some(name) = &ai.gpt_reference_photo_name {
            ui.weak(t_fmt("ai.ref_photo_kept", "name", &name));
        }
    });

    ui.add_space(8.0);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.strong(crate::i18n::t("ai.product_url"));
        ui.small(crate::i18n::t("ai.product_url_hint"));
        ui.add_space(4.0);
        ui.add_enabled(
            !busy,
            egui::TextEdit::singleline(&mut ai.product_url).hint_text("https://..."),
        );
        if ui
            .add_enabled(!busy, egui::Button::new(crate::i18n::t("ai.import_url")))
            .on_hover_text(
                crate::i18n::t("ai.import_url_hint"),
            )
            .clicked()
        {
            import_product_url(persist, ai);
        }
        if !ai.last_import_warnings.is_empty() {
            ui.weak(&ai.last_import_warnings);
        }
    });

    ui.add_space(8.0);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.strong(crate::i18n::t("ai.manual_review"));
        ui.small(crate::i18n::t("ai.manual_hint"));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("project.name"));
            ui.add(egui::TextEdit::singleline(&mut ai.manual_name).desired_width(220.0));
        });
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("ai.brand"));
            ui.add(egui::TextEdit::singleline(&mut ai.manual_brand).desired_width(220.0));
        });
        ui.label(crate::i18n::t("ai.description"));
        ui.add(
            egui::TextEdit::multiline(&mut ai.manual_description)
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        egui::ComboBox::from_id_salt("ai_manual_category")
            .selected_text(t_fmt("ai.category_fmt", "cat", i18n::furniture_category_label(ai.manual_category)))
            .show_ui(ui, |ui| {
                for cat in FurnitureCategory::ALL {
                    ui.selectable_value(&mut ai.manual_category, cat, i18n::furniture_category_label(cat));
                }
            });
        ui.add(egui::Slider::new(&mut ai.manual_w, 0.2..=4.0).text(crate::i18n::t("ai.width_m")));
        ui.add(egui::Slider::new(&mut ai.manual_h, 0.2..=3.0).text(crate::i18n::t("ai.height_m")));
        ui.add(egui::Slider::new(&mut ai.manual_d, 0.2..=4.0).text(crate::i18n::t("ai.depth_m")));
        if ui.button(crate::i18n::t("ai.create_manual")).clicked() {
            submit_manual_furniture(persist, ai);
        }
    });
}

fn draw_local_image3d_section(
    ui: &mut Ui,
    persist: &PersistState,
    ai: &AiUiState,
    image3d: &mut Image3dUiState,
) {
    ui.horizontal(|ui| {
        ui.heading(crate::i18n::t("ai.local3d"));
        if ui.small_button(crate::i18n::t("ai.refresh")).clicked() {
            refresh_image3d_status(persist, image3d);
        }
    });

    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.strong(crate::i18n::t("ai.prepared"));
        ui.small(format!(
            "{} · {} · {:.2} × {:.2} × {:.2} m",
            image3d.item_name,
            i18n::furniture_category_label(image3d.category),
            image3d.target_w,
            image3d.target_h,
            image3d.target_d
        ));
        if image3d.use_product_image && !image3d.product_image_candidates.is_empty() {
            ui.weak(format!(
                "Image: product URL #{}",
                image3d.selected_product_image_idx + 1
            ));
        } else if let Some(name) = &image3d.selected_photo_name {
            let from_gpt = ai
                .gpt_reference_photo_name
                .as_ref()
                .is_some_and(|n| n == name);
            if from_gpt {
                ui.weak(t_fmt("ai.image_gpt", "name", &name));
            } else {
                ui.weak(t_fmt("ai.image_name", "name", &name));
            }
        } else if ai.gpt_reference_photo_name.is_some() {
            ui.weak(crate::i18n::t("ai.image_gpt_available"));
        } else {
            ui.weak(crate::i18n::t("ai.image_none"));
        }
        if !ai.manual_brand.is_empty() || !ai.product_url.is_empty() {
            let brand = if ai.manual_brand.is_empty() {
                t("ai.emdash")
            } else {
                ai.manual_brand.clone()
            };
            let url = if ai.product_url.is_empty() {
                t("ai.emdash")
            } else {
                ai.product_url.clone()
            };
            ui.weak(t_args(
                "ai.brand_url",
                &[("brand", &brand), ("url", &url)],
            ));
        }
    });

    ui.add_space(6.0);

    if let Some(sub) = &image3d.subsystem {
        if let Some(gpu) = &sub.hardware.selected_adapter {
            let ready_color = if sub.ready {
                egui::Color32::from_rgb(95, 195, 130)
            } else {
                egui::Color32::from_rgb(225, 170, 75)
            };
            ui.colored_label(
                ready_color,
                format!(
                    "GPU: {} ({} MB, {}) · {}",
                    gpu.name,
                    gpu.vram_total_mb,
                    gpu.backend.to_uppercase(),
                    if sub.ready {
                        crate::i18n::t("ai.ready_offline")
                    } else {
                        crate::i18n::t("ai.setup_needed")
                    }
                ),
            );
        } else if let Some(reason) = &sub.hardware.reason {
            ui.colored_label(egui::Color32::from_rgb(220, 100, 90), reason);
        }
        if let Some(instr) = &sub.setup_instructions {
            ui.weak(instr);
        }
    } else {
        ui.weak(crate::i18n::t("ai.checking"));
    }

    let setup_open = image3d.subsystem.as_ref().is_some_and(|s| !s.ready);
    egui::CollapsingHeader::new(crate::i18n::t("ai.model_setup"))
        .default_open(setup_open)
        .show(ui, |ui| {
            if let Some(sub) = &image3d.subsystem {
                for m in &sub.models {
                    let badge = if m.installed {
                        crate::i18n::t("ai.installed")
                    } else {
                        crate::i18n::t("ai.not_installed")
                    };
                    ui.small(format!("{} — {}", m.display_name, badge));
                }
            }
            egui::ComboBox::from_id_salt("image3d_install_model")
                .selected_text(i18n::image3d_model_label(image3d.install_model_choice))
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut image3d.install_model_choice,
                        UiModelKind::Sf3d,
                        i18n::image3d_model_label(UiModelKind::Sf3d),
                    );
                    ui.selectable_value(
                        &mut image3d.install_model_choice,
                        UiModelKind::Triposr,
                        i18n::image3d_model_label(UiModelKind::Triposr),
                    );
                });
            if ui
                .add_enabled(!image3d.is_busy(), egui::Button::new(crate::i18n::t("ai.install_verify")))
                .clicked()
            {
                trigger_model_install(persist, image3d);
            }
        });

    let busy = image3d.is_busy();

    if image3d.active_job_id.is_some() {
        ui.add(
            egui::ProgressBar::new(image3d.job_progress.clamp(0.0, 1.0))
                .show_percentage()
                .text(format!("{}: {}", image3d.job_stage, image3d.status_message)),
        );
        if ui.button(crate::i18n::t("ai.cancel_gen")).clicked() {
            cancel_local_3d_job(persist, image3d);
        }
    } else if image3d.status_is_error {
        ui.colored_label(
            egui::Color32::from_rgb(220, 100, 90),
            &image3d.status_message,
        );
    } else {
        ui.weak(&image3d.status_message);
    }

    ui.add_space(4.0);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.strong(crate::i18n::t("ai.input_image"));
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new(crate::i18n::t("ai.choose_photo")))
                .on_hover_text(
                    crate::i18n::t("ai.choose_photo_hint"),
                )
                .clicked()
            {
                pick_furniture_photo(image3d);
            }
            if let Some(fname) = &image3d.selected_photo_name {
                let active = !image3d.use_product_image;
                if ui.selectable_label(active, fname).clicked() {
                    image3d.use_product_image = false;
                }
            }
        });

        if !image3d.product_image_candidates.is_empty() {
            ui.checkbox(
                &mut image3d.use_product_image,
                format!(
                    "Use image from imported URL ({} found)",
                    image3d.product_image_candidates.len()
                ),
            );
            if image3d.use_product_image {
                let cur_idx = image3d
                    .selected_product_image_idx
                    .min(image3d.product_image_candidates.len() - 1);
                egui::ComboBox::from_id_salt("image3d_prod_img")
                    .selected_text(t_fmt("ai.product_image_n", "n", cur_idx + 1))
                    .show_ui(ui, |ui| {
                        for (idx, u) in image3d.product_image_candidates.iter().enumerate() {
                            let short = if u.len() > 44 { &u[..44] } else { u.as_str() };
                            ui.selectable_value(
                                &mut image3d.selected_product_image_idx,
                                idx,
                                format!("#{} · {}...", idx + 1, short),
                            );
                        }
                    });
            }
        }
    });

    ui.add_space(4.0);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.strong(crate::i18n::t("ai.generation"));
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("project.name"));
            ui.add_enabled(
                !busy,
                egui::TextEdit::singleline(&mut image3d.item_name).desired_width(200.0),
            );
        });

        egui::ComboBox::from_id_salt("image3d_category")
            .selected_text(t_fmt("ai.category_fmt", "cat", i18n::furniture_category_label(image3d.category)))
            .show_ui(ui, |ui| {
                for cat in FurnitureCategory::ALL {
                    ui.selectable_value(&mut image3d.category, cat, i18n::furniture_category_label(cat));
                }
            });

        egui::ComboBox::from_id_salt("image3d_provider")
            .selected_text(i18n::image3d_model_label(image3d.provider))
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut image3d.provider,
                    UiModelKind::Sf3d,
                    i18n::image3d_model_label(UiModelKind::Sf3d),
                );
                ui.selectable_value(
                    &mut image3d.provider,
                    UiModelKind::Triposr,
                    i18n::image3d_model_label(UiModelKind::Triposr),
                );
            });

        ui.checkbox(&mut image3d.remove_background, crate::i18n::t("ai.auto_bg"));
        ui.checkbox(
            &mut image3d.use_target_dimensions,
            crate::i18n::t("ai.target_dims"),
        );
        if image3d.use_target_dimensions {
            match image3d.scale_mode {
                UiScaleMode::UniformFit => {
                    ui.add(
                        egui::Slider::new(&mut image3d.target_h, 0.2..=3.0)
                            .text(crate::i18n::t("ai.target_height")),
                    );
                    ui.small(crate::i18n::t("ai.width_depth_scale"));
                }
                UiScaleMode::ExactNonUniform => {
                    ui.add(egui::Slider::new(&mut image3d.target_w, 0.2..=4.0).text(crate::i18n::t("ai.width_x")));
                    ui.add(egui::Slider::new(&mut image3d.target_h, 0.2..=3.0).text(crate::i18n::t("ai.height_y")));
                    ui.add(egui::Slider::new(&mut image3d.target_d, 0.2..=4.0).text(crate::i18n::t("ai.depth_z")));
                }
                UiScaleMode::NativeRaw => {
                    ui.small(crate::i18n::t("ai.unscaled_bounds"));
                }
            }
        }

        egui::CollapsingHeader::new(crate::i18n::t("ai.advanced"))
            .default_open(false)
            .show(ui, |ui| {
                egui::ComboBox::from_id_salt("image3d_tex_res")
                    .selected_text(t_fmt("ai.tex_px", "n", image3d.texture_resolution))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut image3d.texture_resolution, 512, crate::i18n::t("ai.tex_512"));
                        ui.selectable_value(
                            &mut image3d.texture_resolution,
                            1024,
                            crate::i18n::t("ai.tex_1024"),
                        );
                        ui.selectable_value(
                            &mut image3d.texture_resolution,
                            2048,
                            crate::i18n::t("ai.tex_2048"),
                        );
                    });
                ui.add(
                    egui::Slider::new(&mut image3d.foreground_ratio, 0.65..=0.98)
                        .text(crate::i18n::t("ai.fg_ratio")),
                );
                if image3d.provider == UiModelKind::Sf3d {
                    egui::ComboBox::from_id_salt("image3d_remesh")
                        .selected_text(t_fmt("ai.remesh", "mode", &image3d.remesh_option))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut image3d.remesh_option,
                                "none".into(),
                                crate::i18n::t("ai.remesh_none"),
                            );
                            ui.selectable_value(
                                &mut image3d.remesh_option,
                                "triangle".into(),
                                crate::i18n::t("ai.remesh_tri"),
                            );
                            ui.selectable_value(
                                &mut image3d.remesh_option,
                                "quad".into(),
                                crate::i18n::t("ai.remesh_quad"),
                            );
                        });
                } else {
                    egui::ComboBox::from_id_salt("image3d_mc_res")
                        .selected_text(t_fmt("ai.mesh_grid", "n", image3d.mc_resolution))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut image3d.mc_resolution, 128, crate::i18n::t("ai.grid_128"));
                            ui.selectable_value(
                                &mut image3d.mc_resolution,
                                196,
                                crate::i18n::t("ai.grid_196"),
                            );
                            ui.selectable_value(
                                &mut image3d.mc_resolution,
                                256,
                                crate::i18n::t("ai.grid_256"),
                            );
                        });
                }
                if image3d.use_target_dimensions {
                    egui::ComboBox::from_id_salt("image3d_scale_mode")
                        .selected_text(i18n::image3d_scale_label(image3d.scale_mode))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut image3d.scale_mode,
                                UiScaleMode::UniformFit,
                                i18n::image3d_scale_label(UiScaleMode::UniformFit),
                            );
                            ui.selectable_value(
                                &mut image3d.scale_mode,
                                UiScaleMode::ExactNonUniform,
                                i18n::image3d_scale_label(UiScaleMode::ExactNonUniform),
                            );
                            ui.selectable_value(
                                &mut image3d.scale_mode,
                                UiScaleMode::NativeRaw,
                                i18n::image3d_scale_label(UiScaleMode::NativeRaw),
                            );
                        });
                }
            });

        ui.add_space(4.0);
        if ui
            .add_enabled(!busy, egui::Button::new(crate::i18n::t("ai.generate")))
            .clicked()
        {
            start_local_3d_generation(
                persist,
                &ai.product_url,
                &ai.manual_brand,
                &ai.manual_description,
                image3d,
            );
        }
    });
}

fn draw_image3d_preview_step(
    ui: &mut Ui,
    persist: &PersistState,
    ai: &mut AiUiState,
    image3d: &mut Image3dUiState,
) {
    let busy = image3d.is_busy();
    let Some(meta) = image3d.completed_meta.clone() else {
        ui.label(crate::i18n::t("ai.no_preview"));
        ui.weak(crate::i18n::t("ai.generate_step2"));
        if ui.button(crate::i18n::t("ai.back_local3d")).clicked() {
            ai.ai_import_step = 1;
        }
        return;
    };
    if image3d.completed_job_id.is_none() {
        ui.label(crate::i18n::t("ai.no_preview"));
        if ui.button(crate::i18n::t("ai.back_local3d")).clicked() {
            ai.ai_import_step = 1;
        }
        return;
    }

    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.strong(crate::i18n::t("ai.preview_ready"));
        ui.add_space(4.0);
        ui.small(format!(
            "Model: {} ({}) · {} tris, {} verts",
            meta.model_id,
            &meta.model_revision[..meta.model_revision.len().min(8)],
            meta.triangle_count,
            meta.vertex_count
        ));
        ui.small(format!(
            "Normalized bounds: {:.2} × {:.2} × {:.2} m  (provenance: {})",
            meta.final_dimensions_m[0],
            meta.final_dimensions_m[1],
            meta.final_dimensions_m[2],
            meta.dimension_status
        ));
        if let Some(dev) = meta.proportion_deviation
            && dev > 0.12
        {
            ui.colored_label(
                egui::Color32::from_rgb(225, 175, 70),
                format!(
                    "Note: AI mesh proportions differ by {:.0}% from target W×D. Use Exact W × H × D box in Advanced options on step 2 if exact fit is desired.",
                    dev * 100.0
                ),
            );
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button(crate::i18n::t("ai.open_preview")).clicked() {
                image3d.preview_dialog_open = true;
            }
            if ui
                .add_enabled(!busy, egui::Button::new(crate::i18n::t("ai.approve_place")))
                .clicked()
            {
                approve_preview_to_library(persist, image3d, true);
            }
            if ui
                .add_enabled(!busy, egui::Button::new(crate::i18n::t("ai.approve_library")))
                .clicked()
            {
                approve_preview_to_library(persist, image3d, false);
            }
            if ui
                .add_enabled(!busy, egui::Button::new(crate::i18n::t("ai.discard")))
                .clicked()
            {
                image3d.discard_preview();
                ai.ai_import_step = 1;
            }
        });
    });
}

fn draw_image3d_preview_dialog(
    ctx: &egui::Context,
    persist: &PersistState,
    ai: &mut AiUiState,
    image3d: &mut Image3dUiState,
    preview3d: &Preview3dPass,
) {
    let has_preview = image3d.completed_preview_def.is_some() && image3d.completed_job_id.is_some();
    if !has_preview {
        image3d.preview_dialog_open = false;
        return;
    }

    let mut open = image3d.preview_dialog_open;
    if !open {
        return;
    }

    let busy = image3d.is_busy();
    let meta = image3d.completed_meta.clone();
    let vp = ctx.viewport_rect();
    let dlg_w = 560.0_f32;
    let dlg_h = 720.0_f32;
    let dlg_pos = egui::pos2(
        (vp.center().x - dlg_w * 0.5).max(vp.left() + 12.0),
        (vp.center().y - dlg_h * 0.5).max(vp.top() + 12.0),
    );

    let mut discard = false;

    egui::Window::new(crate::i18n::t("ai.generated_title"))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size([dlg_w, dlg_h])
        .default_pos(dlg_pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            if let Some(meta) = &meta {
                ui.small(format!(
                    "{} · {} tris · {:.2}×{:.2}×{:.2} m",
                    meta.model_id,
                    meta.triangle_count,
                    meta.final_dimensions_m[0],
                    meta.final_dimensions_m[1],
                    meta.final_dimensions_m[2]
                ));
            }

            let avail = ui.available_width().min(520.0).max(280.0);
            let img_size = egui::vec2(avail, avail);
            ui.add(
                egui::Image::new(egui::load::SizedTexture::new(
                    preview3d.egui_texture_id,
                    img_size,
                ))
                .fit_to_exact_size(img_size),
            );

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.checkbox(&mut image3d.preview_turntable, crate::i18n::t("ai.turntable"));
                if !image3d.preview_turntable {
                    ui.add(
                        egui::Slider::new(&mut image3d.preview_yaw, 0.0..=std::f32::consts::TAU)
                            .text(crate::i18n::t("ai.yaw")),
                    );
                }
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!busy, egui::Button::new(crate::i18n::t("ai.approve_place")))
                    .clicked()
                {
                    approve_preview_to_library(persist, image3d, true);
                }
                if ui
                    .add_enabled(!busy, egui::Button::new(crate::i18n::t("ai.approve_library")))
                    .clicked()
                {
                    approve_preview_to_library(persist, image3d, false);
                }
                if ui
                    .add_enabled(!busy, egui::Button::new(crate::i18n::t("ai.discard")))
                    .clicked()
                {
                    discard = true;
                }
            });
        });

    if discard {
        image3d.discard_preview();
        ai.ai_import_step = 1;
        open = false;
    }
    image3d.preview_dialog_open = open && image3d.completed_preview_def.is_some();
}

fn show_ai_status(ui: &mut Ui, ai: &AiUiState, busy: bool) {
    let err = ai.status_is_error || status_looks_error(&ai.status_line);
    if busy {
        ui.colored_label(
            egui::Color32::from_rgb(120, 170, 220),
            format!("... {}", ai.status_line),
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
    ui.heading(crate::i18n::t("snap.heading"));
    ui.checkbox(&mut workspace.editor.snap.enabled, crate::i18n::t("snap.grid"));
    ui.add_enabled(
        workspace.editor.snap.enabled,
        egui::Slider::new(&mut workspace.editor.snap.grid_size, 0.05..=1.0).text(crate::i18n::t("snap.grid_m")),
    );
    ui.checkbox(&mut workspace.editor.snap.wall_snap, crate::i18n::t("snap.wall"));
    ui.checkbox(
        &mut workspace.editor.snap.room_boundary_snap,
        crate::i18n::t("snap.room_boundary"),
    )
    .on_hover_text(crate::i18n::t("snap.room_boundary_hint"));
    ui.add_enabled(
        workspace.editor.snap.wall_snap || workspace.editor.snap.room_boundary_snap,
        egui::Slider::new(&mut workspace.editor.snap.wall_snap_distance, 0.05..=0.5)
            .text(crate::i18n::t("snap.wall_pull")),
    );
    ui.checkbox(
        &mut workspace.editor.snap.furniture_align,
        crate::i18n::t("snap.align_furniture"),
    );
    ui.add_enabled(
        workspace.editor.snap.furniture_align,
        egui::Slider::new(
            &mut workspace.editor.snap.furniture_align_distance,
            0.05..=0.4,
        )
        .text(crate::i18n::t("snap.align_pull")),
    );

    ui.separator();
    ui.heading(crate::i18n::t("snap.rulers"));
    ui.checkbox(&mut workspace.editor.snap.show_guides, crate::i18n::t("furnish.measurement_guides"))
        .on_hover_text(crate::i18n::t("snap.show_rulers"));
    ui.add_enabled_ui(workspace.editor.snap.show_guides, |ui| {
        ui.checkbox(
            &mut workspace.editor.snap.show_room_boundary_guides,
            crate::i18n::t("furnish.room_boundary_guides"),
        )
        .on_hover_text(crate::i18n::t("snap.show_dashed"));
        ui.checkbox(
            &mut workspace.editor.snap.show_alignment_guides,
            crate::i18n::t("furnish.alignment_lines"),
        )
        .on_hover_text(crate::i18n::t("snap.show_align"));
    });
}

fn room_inspector(ui: &mut Ui, workspace: &mut Workspace) {
    let Some(room_id) = workspace.editor.selected_room else {
        return;
    };

    let (mut name, mut width, mut depth, mut height, openings) = {
        let Some(room) = workspace.rooms.iter().find(|r| r.id == room_id) else {
            ui.label(crate::i18n::t("layout.selected_missing"));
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

    ui.label(crate::i18n::t("layout.room"));
    ui.label(t_fmt("layout.room_id", "id", room_id));
    ui.horizontal(|ui| {
        ui.label(crate::i18n::t("project.name"));
        if ui
            .add(
                egui::TextEdit::singleline(&mut name)
                    .desired_width(160.0)
                    .hint_text(crate::i18n::t("layout.room_name")),
            )
            .changed()
        {
            workspace.set_selected_name(name);
        }
    });

    ui.separator();
    ui.label(crate::i18n::t("layout.dimensions_m"));
    let mut changed = false;
    changed |= ui
        .add(egui::Slider::new(&mut width, 1.0..=30.0).text(crate::i18n::t("layout.width_x")))
        .changed();
    changed |= ui
        .add(egui::Slider::new(&mut depth, 1.0..=30.0).text(crate::i18n::t("layout.depth_z")))
        .changed();
    changed |= ui
        .add(egui::Slider::new(&mut height, 1.0..=6.0).text(crate::i18n::t("layout.height_y")))
        .changed();
    if changed {
        if let Err(err) = workspace.set_selected_dimensions(width, depth, height) {
            ui.colored_label(egui::Color32::from_rgb(220, 80, 80), err.to_string());
        }
    }

    if let Some(room) = workspace.selected_room() {
        ui.weak(t_fmt("layout.floor_area", "area", format!("{:.2}", room.floor_area())));
    }

    ui.separator();
    ui.heading(crate::i18n::t("layout.openings"));
    ui.horizontal(|ui| {
        if ui.button(crate::i18n::t("layout.add_door")).clicked() {
            let _ = workspace.add_opening_to_selected(OpeningKind::Door, WallSide::South);
        }
        if ui.button(crate::i18n::t("layout.add_window")).clicked() {
            let _ = workspace.add_opening_to_selected(OpeningKind::Window, WallSide::North);
        }
    });

    let north_face = workspace.north_face;
    let mut remove: Option<domain::EntityId> = None;
    for opening in &openings {
        ui.horizontal(|ui| {
            ui.label(format!("{} · {} · {:.2}×{:.2} m", i18n::opening_kind_label(opening.kind), i18n::cardinal_label(opening.wall.true_cardinal(north_face)), opening.width, opening.height));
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
        ui.label(t_fmt("furnish.multi_selected", "n", sel_count));
        ui.weak(crate::i18n::t("furnish.multi_hint"));
        ui.separator();
    }

    let (def_name, room_name, mut x, mut z, yaw, mut w, mut h, mut d) = {
        let Some(f) = workspace.furniture.iter().find(|f| f.id == id) else {
            ui.label(crate::i18n::t("furnish.missing"));
            return;
        };
        let name = workspace
            .catalog_def(&f.def_id)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| f.def_id.clone());
        let (_, room_name) =
            furniture_room_group(workspace, f.room_id, f.position.x, f.position.z);
        (
            name,
            room_name,
            f.position.x,
            f.position.z,
            f.yaw,
            f.dimensions.x,
            f.dimensions.y,
            f.dimensions.z,
        )
    };

    ui.label(crate::i18n::t("furnish.furniture"));
    ui.label(&def_name);
    ui.label(t_fmt("furnish.room_name", "name", &room_name));
    ui.label(format!("ID: {id}"));

    ui.separator();
    ui.label(crate::i18n::t("furnish.transform"));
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
        .add(egui::Slider::new(&mut yaw_deg, -180.0..=180.0).text(crate::i18n::t("furnish.yaw")))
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
    ui.weak(crate::i18n::t("furnish.rot_hint"));

    ui.separator();
    ui.label(crate::i18n::t("furnish.dims_regen"));
    let mut dim_changed = false;
    dim_changed |= ui
        .add(egui::Slider::new(&mut w, 0.2..=4.0).text(crate::i18n::t("layout.width_x")))
        .changed();
    dim_changed |= ui
        .add(egui::Slider::new(&mut h, 0.2..=3.0).text(crate::i18n::t("layout.height_y")))
        .changed();
    dim_changed |= ui
        .add(egui::Slider::new(&mut d, 0.2..=4.0).text(crate::i18n::t("layout.depth_z")))
        .changed();
    if dim_changed {
        workspace.set_selected_furniture_dimensions(Vec3::new(w, h, d));
    }

    ui.separator();
    ui.horizontal(|ui| {
        if ui.button(crate::i18n::t("furnish.duplicate")).on_hover_text("Ctrl+D").clicked() {
            let _ = workspace.duplicate_selected_furniture();
        }
        if ui
            .button(crate::i18n::t("dialog.delete"))
            .on_hover_text(crate::i18n::t("furnish.delete_key"))
            .clicked()
        {
            workspace.delete_selected_furniture();
        }
    });
    ui.weak(crate::i18n::t("furnish.actions_hint"));
}
