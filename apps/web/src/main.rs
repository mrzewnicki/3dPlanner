#![cfg_attr(
    all(
        target_os = "windows",
        not(target_arch = "wasm32"),
        not(debug_assertions)
    ),
    windows_subsystem = "windows"
)]

mod ai_client;
mod blueprint_overlay;
mod calculators;
mod camera;
mod cardinal_markers;
mod furnish_guides;
mod furniture_render;
mod glb_assets;
mod i18n;
mod image3d_client;
mod journey;

// Compile-time locale tables for rust-i18n (must live at the crate root).
rust_i18n::i18n!("locales", fallback = "en");
mod lighting_sync;
mod measurement_draw;
mod mesh_convert;
mod library_thumbs;
mod picking;
mod preview3d_pass;
mod print_export;
mod project_io;
mod room_render;
mod scene_setup;
mod surface_materials;
mod ui;
mod update_client;
mod workflow;
mod workspace;

use ai_client::{AiUiState, poll_jobs};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_egui::input::egui_wants_any_pointer_input;
use bevy_egui::{
    EguiContext, EguiContextSettings, EguiFullOutput, EguiGlobalSettings, EguiInput, EguiPlugin,
    EguiPostUpdateSet, EguiPreUpdateSet, PrimaryEguiContext,
};
use blueprint_overlay::{draw_blueprint_labels, draw_blueprint_overlay, draw_room_floor_labels};
use calculators::CalculatorUiState;
use camera::{
    OrbitCamera, apply_pending_camera_focus, fit_camera_to_layout, orbit_camera, sync_view_mode,
};
use cardinal_markers::{setup_cardinal_markers, sync_cardinal_markers};
use furnish_guides::{draw_furnish_guide_labels, draw_furnish_measurement_guides};
use furniture_render::{
    setup_furniture_materials, sync_furniture_materials, sync_furniture_meshes,
    sync_furniture_transforms, sync_preview3d_visual,
};
use library_thumbs::LibraryThumbCache;
use preview3d_pass::{Preview3dPass, setup_preview3d_pass, sync_preview3d_camera};
use glb_assets::{poll_glb_asset_loads_system, register_generated_glb_source};
use i18n::AppLocale;
use image3d_client::{Image3dUiState, poll_image3d_system};
use journey::{
    JourneyState, journey_camera, journey_stage_active, journey_stage_inactive, sync_journey_mode,
};
use lighting_sync::{AppliedLightingKey, sync_scene_lighting};
use picking::{
    DragSession, FurnitureSelectionGizmos, NudgeGuideSession, SelectionOutlineGizmos,
    configure_selection_gizmos, draw_selection_gizmos, handle_editor_shortcuts,
    handle_pick_and_drag, handle_scroll_rotate,
};
use print_export::{PrintExportState, tick_print_export};
use project_io::{PersistState, autosave_system, load_autosave_on_startup};
use room_render::{
    setup_room_materials, sync_blueprint_presentation, sync_ceiling_visibility,
    sync_door_leaf_open, sync_room_geometry, sync_surface_materials, sync_wall_cutaway,
};
use scene_setup::setup_scene;
use surface_materials::CLEAR_COLOR_NORMAL;
use ui::{EguiViewportHole, draw_shell};
use workflow::WorkflowState;
use workspace::Workspace;

fn main() {
    #[cfg(target_arch = "wasm32")]
    console_error_panic_hook::set_once();

    let mut app = App::new();
    let glb_cache = register_generated_glb_source(&mut app);

    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window {
            title: "Space Designer".into(),
            resolution: (1280, 720).into(),
            canvas: Some("#bevy-canvas".into()),
            fit_canvas_to_parent: true,
            prevent_default_event_handling: true,
            ..default()
        }),
        ..default()
    }));
    #[cfg(not(target_arch = "wasm32"))]
    app.add_plugins(bevy_wicon::WindowIconPlugin::new(include_bytes!(
        "../../../assets/branding/app-icon.png"
    )));
    app.add_plugins(EguiPlugin::default())
    .init_gizmo_group::<SelectionOutlineGizmos>()
    .init_gizmo_group::<FurnitureSelectionGizmos>()
    .init_resource::<Workspace>()
    .init_resource::<DragSession>()
    .init_resource::<NudgeGuideSession>()
    .init_resource::<PersistState>()
    .init_resource::<WorkflowState>()
    .init_resource::<JourneyState>()
    .init_resource::<PrintExportState>()
    .init_resource::<EguiViewportHole>()
    .init_resource::<AppliedLightingKey>()
    .init_resource::<Image3dUiState>()
    .init_resource::<LibraryThumbCache>()
    .init_resource::<CalculatorUiState>()
    .insert_resource(AppLocale::load())
    .insert_resource(glb_cache)
    .insert_resource(AiUiState::new())
    .insert_resource(ClearColor(CLEAR_COLOR_NORMAL))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.92, 0.94, 1.0),
        brightness: 220.0,
        ..default()
    })
    // Multi-camera (main window + Image-to-3D RTT): pin PrimaryEguiContext on MainCamera.
    .add_systems(PreStartup, disable_egui_auto_primary_context)
    .add_systems(
        PreUpdate,
        configure_egui_manual.after(EguiPreUpdateSet::InitContexts),
    )
    .add_systems(
        Startup,
        (
            configure_selection_gizmos,
            setup_scene,
            setup_preview3d_pass,
            setup_room_materials,
            setup_furniture_materials,
            setup_cardinal_markers,
            load_autosave_on_startup,
        ),
    )
    .add_systems(
        Update,
        (
            (
                handle_editor_shortcuts
                    .run_if(calculators_stage_inactive)
                    .run_if(not(bevy_egui::input::egui_wants_any_keyboard_input)),
                handle_scroll_rotate
                    .run_if(calculators_stage_inactive)
                    .run_if(not(egui_wants_any_pointer_input)),
                handle_pick_and_drag
                    .run_if(calculators_stage_inactive)
                    .run_if(not(egui_wants_any_pointer_input)),
                sync_room_geometry,
                sync_surface_materials,
                sync_blueprint_presentation,
                sync_scene_lighting,
                sync_cardinal_markers,
                sync_ceiling_visibility,
                sync_door_leaf_open,
                sync_wall_cutaway,
                poll_glb_asset_loads_system,
                sync_furniture_meshes,
                sync_furniture_materials,
                sync_preview3d_visual,
                sync_preview3d_camera,
            )
                .chain(),
            (
                sync_furniture_transforms,
                // Journey enter/leave first so view_mode restore happens before orbit sync.
                sync_journey_mode,
                sync_view_mode.run_if(journey_stage_inactive),
                fit_camera_to_layout.run_if(journey_stage_inactive),
                apply_pending_camera_focus.run_if(journey_stage_inactive),
                journey_camera.run_if(journey_stage_active),
                orbit_camera
                    .run_if(journey_stage_inactive)
                    .run_if(calculators_stage_inactive)
                    .run_if(not(egui_wants_any_pointer_input)),
                draw_blueprint_overlay,
                draw_selection_gizmos,
                draw_furnish_measurement_guides,
                tick_print_export,
                ai_poll_system,
                poll_image3d_system,
                autosave_system,
            )
                .chain(),
        )
            .chain(),
    )
    .add_systems(
        PostUpdate,
        egui_frame_system.in_set(EguiPostUpdateSet::EndPass),
    )
    .run();
}

fn disable_egui_auto_primary_context(mut settings: ResMut<EguiGlobalSettings>) {
    // Required with Preview3dCamera (RenderTarget::Image). Otherwise auto-create may
    // attach PrimaryEguiContext to the RTT camera and window UI clicks stop working.
    settings.auto_create_primary_context = false;
}

fn configure_egui_manual(mut settings: Query<&mut EguiContextSettings, With<PrimaryEguiContext>>) {
    if let Ok(mut settings) = settings.single_mut() {
        settings.run_manually = true;
    }
}

fn calculators_stage_inactive(workflow: Res<WorkflowState>) -> bool {
    workflow.uses_3d_viewport()
}

/// Bundle shell resources so `egui_frame_system` stays within Bevy's SystemParam limit.
#[derive(SystemParam)]
struct EguiShellParams<'w> {
    workspace: ResMut<'w, Workspace>,
    persist: ResMut<'w, PersistState>,
    ai: ResMut<'w, AiUiState>,
    image3d: ResMut<'w, Image3dUiState>,
    workflow: ResMut<'w, WorkflowState>,
    journey: ResMut<'w, JourneyState>,
    print_export: ResMut<'w, PrintExportState>,
    calculators: ResMut<'w, CalculatorUiState>,
    viewport_hole: ResMut<'w, EguiViewportHole>,
    preview3d: Res<'w, Preview3dPass>,
    library_thumbs: ResMut<'w, LibraryThumbCache>,
    locale: ResMut<'w, AppLocale>,
    drag: Res<'w, DragSession>,
    nudge: Res<'w, NudgeGuideSession>,
    time: Res<'w, Time>,
}

/// Draw the shell on egui's pass root so side panels shrink the free viewport rect.
/// A second background `Ui` left that rect full-screen, so egui reported the pointer
/// as outside the UI. Furnish inspector clicks then also ran as world picks and
/// cleared the furniture selection before the slider could edit it.
fn egui_frame_system(
    mut egui: Query<
        (&mut EguiContext, &mut EguiInput, &mut EguiFullOutput),
        With<PrimaryEguiContext>,
    >,
    mut shell: EguiShellParams,
    orbit_cameras: Query<&OrbitCamera, With<MainCamera>>,
    view_cameras: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
    windows: Query<&Window, With<PrimaryWindow>>,
) -> Result {
    let (mut egui_ctx, mut egui_input, mut egui_output) = egui.single_mut()?;
    let focus = project_io::camera_focus_array(&orbit_cameras);
    let raw_input = std::mem::take(&mut egui_input.0);
    let ctx = egui_ctx.get_mut();
    let elapsed = shell.time.elapsed_secs_f64();
    let full_output = ctx.run_ui(raw_input, |ui| {
        draw_shell(
            ui,
            &mut shell.workspace,
            &mut shell.persist,
            &mut shell.ai,
            &mut shell.image3d,
            &mut shell.workflow,
            &mut shell.journey,
            &mut shell.print_export,
            &mut shell.calculators,
            &mut shell.locale,
            focus,
            &mut shell.viewport_hole,
            &shell.preview3d,
            &mut shell.library_thumbs,
        );
        let Ok(window) = windows.single() else {
            return;
        };
        let Ok((camera, cam_tf)) = view_cameras.single() else {
            return;
        };
        draw_blueprint_labels(
            ui.ctx(),
            &shell.workflow,
            &shell.workspace,
            window,
            camera,
            cam_tf,
        );
        draw_room_floor_labels(
            ui.ctx(),
            &shell.workflow,
            &shell.workspace,
            window,
            camera,
            cam_tf,
        );
        draw_furnish_guide_labels(
            ui.ctx(),
            &shell.workflow,
            &shell.drag,
            &shell.nudge,
            elapsed,
            &shell.workspace,
            window,
            camera,
            cam_tf,
        );
    });
    **egui_output = Some(full_output);
    Ok(())
}

fn ai_poll_system(
    time: Res<Time>,
    mut persist: ResMut<PersistState>,
    mut ai: ResMut<AiUiState>,
    mut workspace: ResMut<Workspace>,
    mut workflow: ResMut<WorkflowState>,
    cameras: Query<&OrbitCamera, With<MainCamera>>,
) {
    ai.poll_timer += time.delta_secs();
    if ai.poll_timer < 0.5 {
        return;
    }
    ai.poll_timer = 0.0;
    let focus = project_io::camera_focus_array(&cameras);
    poll_jobs(&mut persist, &mut ai, &mut workspace, &mut workflow, focus);
}

/// Marker for the main 3D camera (orbit-controlled).
#[derive(Component)]
pub(crate) struct MainCamera;
