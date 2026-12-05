mod ai_client;
mod blueprint_overlay;
mod camera;
mod cardinal_markers;
mod furnish_guides;
mod furniture_render;
mod journey;
mod lighting_sync;
mod measurement_draw;
mod mesh_convert;
mod picking;
mod project_io;
mod room_render;
mod scene_setup;
mod surface_materials;
mod ui;
mod workflow;
mod workspace;

use ai_client::{AiUiState, poll_jobs};
use bevy::prelude::*;
use bevy_egui::EguiPlugin;
use bevy_egui::input::egui_wants_any_pointer_input;
use blueprint_overlay::{
    draw_blueprint_labels, draw_blueprint_overlay, draw_room_floor_labels,
};
use cardinal_markers::{setup_cardinal_markers, sync_cardinal_markers};
use camera::{OrbitCamera, fit_camera_to_layout, orbit_camera, sync_view_mode};
use furnish_guides::{draw_furnish_guide_labels, draw_furnish_measurement_guides};
use furniture_render::{
    setup_furniture_materials, sync_furniture_materials, sync_furniture_meshes,
    sync_furniture_transforms,
};
use journey::{
    JourneyState, journey_camera, journey_stage_active, journey_stage_inactive, sync_journey_mode,
};
use lighting_sync::{AppliedLightingKey, sync_scene_lighting};
use picking::{
    DragSession, NudgeGuideSession, draw_selection_gizmos, handle_editor_shortcuts,
    handle_pick_and_drag,
};
use project_io::{PersistState, autosave_system, load_autosave_on_startup};
use room_render::{
    setup_room_materials, sync_blueprint_presentation, sync_ceiling_visibility, sync_door_leaf_open,
    sync_room_geometry, sync_surface_materials, sync_wall_cutaway,
};
use scene_setup::setup_scene;
use surface_materials::CLEAR_COLOR_NORMAL;
use ui::ui_shell_system;
use workflow::WorkflowState;
use workspace::Workspace;

fn main() {
    #[cfg(target_arch = "wasm32")]
    console_error_panic_hook::set_once();

    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Interior Designer".into(),
                resolution: (1280, 720).into(),
                canvas: Some("#bevy-canvas".into()),
                fit_canvas_to_parent: true,
                prevent_default_event_handling: true,
                ..default()
            }),
            ..default()
        }))
        .add_plugins(EguiPlugin::default())
        .init_resource::<Workspace>()
        .init_resource::<DragSession>()
        .init_resource::<NudgeGuideSession>()
        .init_resource::<PersistState>()
        .init_resource::<WorkflowState>()
        .init_resource::<JourneyState>()
        .init_resource::<AppliedLightingKey>()
        .insert_resource(AiUiState::new())
        .insert_resource(ClearColor(CLEAR_COLOR_NORMAL))
        .insert_resource(GlobalAmbientLight {
            color: Color::srgb(0.92, 0.94, 1.0),
            brightness: 220.0,
            ..default()
        })
        .add_systems(
            Startup,
            (
                setup_scene,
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
                        .run_if(not(bevy_egui::input::egui_wants_any_keyboard_input)),
                    handle_pick_and_drag.run_if(not(egui_wants_any_pointer_input)),
                    sync_room_geometry,
                    sync_surface_materials,
                    sync_blueprint_presentation,
                    sync_scene_lighting,
                    sync_cardinal_markers,
                    sync_ceiling_visibility,
                    sync_door_leaf_open,
                    sync_wall_cutaway,
                    sync_furniture_meshes,
                    sync_furniture_materials,
                )
                    .chain(),
                (
                    sync_furniture_transforms,
                    // Journey enter/leave first so view_mode restore happens before orbit sync.
                    sync_journey_mode,
                    sync_view_mode.run_if(journey_stage_inactive),
                    fit_camera_to_layout.run_if(journey_stage_inactive),
                    journey_camera.run_if(journey_stage_active),
                    orbit_camera
                        .run_if(journey_stage_inactive)
                        .run_if(not(egui_wants_any_pointer_input)),
                    draw_blueprint_overlay,
                    draw_selection_gizmos,
                    draw_furnish_measurement_guides,
                    autosave_system,
                    ai_poll_system,
                )
                    .chain(),
            )
                .chain(),
        )
        .add_systems(
            bevy_egui::EguiPrimaryContextPass,
            (
                ui_shell_system,
                draw_blueprint_labels,
                draw_room_floor_labels,
                draw_furnish_guide_labels,
            )
                .chain(),
        )
        .run();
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
    poll_jobs(
        &mut persist,
        &mut ai,
        &mut workspace,
        &mut workflow,
        focus,
    );
}

/// Marker for the main 3D camera (orbit-controlled).
#[derive(Component)]
pub(crate) struct MainCamera;
