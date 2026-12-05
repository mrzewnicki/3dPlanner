//! First-person Journey stage: walk the project at a configurable eye height.

use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use bevy_egui::EguiContexts;
use collision::{WALK_RADIUS_DEFAULT, WalkWall, resolve_walk_move};
use editor::ViewMode;
use glam::Vec2;
use std::f32::consts::PI;

use crate::MainCamera;
use crate::camera::OrbitCamera;
use crate::workflow::{WorkflowStage, WorkflowState};
use crate::workspace::Workspace;

const WALK_SPEED: f32 = 1.4;
const SPRINT_MULTIPLIER: f32 = 2.0;
const LOOK_SENSITIVITY: f32 = 0.0025;
const DEFAULT_HEIGHT_M: f32 = 1.6;
const MIN_HEIGHT_M: f32 = 1.2;
const MAX_HEIGHT_M: f32 = 2.0;

#[derive(Debug, Clone, Copy)]
struct OrbitSnapshot {
    focus: Vec3,
    distance: f32,
    yaw: f32,
    pitch: f32,
    cached_3d_yaw: f32,
    cached_3d_pitch: f32,
    cached_3d_distance: f32,
}

impl From<&OrbitCamera> for OrbitSnapshot {
    fn from(orbit: &OrbitCamera) -> Self {
        Self {
            focus: orbit.focus,
            distance: orbit.distance,
            yaw: orbit.yaw,
            pitch: orbit.pitch,
            cached_3d_yaw: orbit.cached_3d_yaw,
            cached_3d_pitch: orbit.cached_3d_pitch,
            cached_3d_distance: orbit.cached_3d_distance,
        }
    }
}

impl OrbitSnapshot {
    fn apply_to(self, orbit: &mut OrbitCamera) {
        orbit.focus = self.focus;
        orbit.distance = self.distance;
        orbit.yaw = self.yaw;
        orbit.pitch = self.pitch;
        orbit.cached_3d_yaw = self.cached_3d_yaw;
        orbit.cached_3d_pitch = self.cached_3d_pitch;
        orbit.cached_3d_distance = self.cached_3d_distance;
    }
}

#[derive(Resource)]
pub struct JourneyState {
    pub person_height_m: f32,
    pub position: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub looking: bool,
    pub pending_respawn: bool,
    orbit_cache: Option<OrbitSnapshot>,
    cutaway_cache: Option<bool>,
    view_mode_cache: Option<ViewMode>,
    was_active: bool,
}

impl Default for JourneyState {
    fn default() -> Self {
        Self {
            person_height_m: DEFAULT_HEIGHT_M,
            position: Vec3::new(0.0, DEFAULT_HEIGHT_M, 0.0),
            yaw: 0.0,
            pitch: 0.0,
            looking: false,
            pending_respawn: false,
            orbit_cache: None,
            cutaway_cache: None,
            view_mode_cache: None,
            was_active: false,
        }
    }
}

impl JourneyState {
    pub fn clamp_height(&mut self) {
        self.person_height_m = self.person_height_m.clamp(MIN_HEIGHT_M, MAX_HEIGHT_M);
        self.position.y = self.person_height_m;
    }

    pub fn height_cm(&self) -> f32 {
        self.person_height_m * 100.0
    }

    pub fn set_height_cm(&mut self, cm: f32) {
        self.person_height_m = (cm / 100.0).clamp(MIN_HEIGHT_M, MAX_HEIGHT_M);
        self.position.y = self.person_height_m;
    }

    fn spawn_at_room(&mut self, workspace: &Workspace) {
        let room = workspace
            .selected_room()
            .or_else(|| workspace.rooms.first());
        let (x, z) = match room {
            Some(r) => (r.origin_x, r.origin_z),
            None => (0.0, 0.0),
        };
        self.position = Vec3::new(x, self.person_height_m, z);
        self.yaw = 0.0;
        self.pitch = 0.0;
    }

    fn apply_eye_transform(&self, transform: &mut Transform) {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        let forward = Vec3::new(sin_yaw * cos_pitch, sin_pitch, cos_yaw * cos_pitch);
        *transform = Transform::from_translation(self.position).looking_to(forward, Vec3::Y);
    }
}

fn release_look(journey: &mut JourneyState, cursor: &mut CursorOptions) {
    journey.looking = false;
    cursor.grab_mode = CursorGrabMode::None;
    cursor.visible = true;
}

fn grab_look(journey: &mut JourneyState, cursor: &mut CursorOptions) {
    journey.looking = true;
    cursor.grab_mode = CursorGrabMode::Locked;
    cursor.visible = false;
}

/// Enter / leave Journey: cache orbit, force full walls, spawn / restore.
pub fn sync_journey_mode(
    workflow: Res<WorkflowState>,
    mut workspace: ResMut<Workspace>,
    mut journey: ResMut<JourneyState>,
    mut cameras: Query<(&mut OrbitCamera, &mut Transform), With<MainCamera>>,
    mut cursors: Query<&mut CursorOptions, With<PrimaryWindow>>,
) {
    let active = workflow.stage == WorkflowStage::Journey;

    if active && !journey.was_active {
        if let Ok((orbit, mut transform)) = cameras.single_mut() {
            journey.orbit_cache = Some(OrbitSnapshot::from(&*orbit));
            journey.cutaway_cache = Some(workspace.editor.wall_cutaway);
            journey.view_mode_cache = Some(workspace.editor.view_mode);
            workspace.editor.wall_cutaway = false;
            workspace.set_view_mode(ViewMode::Perspective3D);
            journey.spawn_at_room(&workspace);
            journey.looking = false;
            journey.apply_eye_transform(&mut transform);
        }
        if let Ok(mut cursor) = cursors.single_mut() {
            release_look(&mut journey, &mut cursor);
        }
    } else if !active && journey.was_active {
        if let Ok(mut cursor) = cursors.single_mut() {
            release_look(&mut journey, &mut cursor);
        }
        if let Some(prev) = journey.cutaway_cache.take() {
            workspace.editor.wall_cutaway = prev;
        }
        if let Some(prev) = journey.view_mode_cache.take() {
            workspace.set_view_mode(prev);
        }
        if let (Some(snap), Ok((mut orbit, mut transform))) =
            (journey.orbit_cache.take(), cameras.single_mut())
        {
            snap.apply_to(&mut orbit);
            orbit.apply_to_transform(&mut transform);
        }
    }

    journey.was_active = active;
}

/// FPS movement + look while Journey is active.
pub fn journey_camera(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    workflow: Res<WorkflowState>,
    workspace: Res<Workspace>,
    mut journey: ResMut<JourneyState>,
    mut cameras: Query<&mut Transform, With<MainCamera>>,
    mut cursors: Query<&mut CursorOptions, With<PrimaryWindow>>,
    mut egui_contexts: EguiContexts,
) {
    if workflow.stage != WorkflowStage::Journey {
        return;
    }

    let Ok(mut transform) = cameras.single_mut() else {
        return;
    };
    let Ok(mut cursor) = cursors.single_mut() else {
        return;
    };

    let (egui_pointer, egui_keyboard) = match egui_contexts.ctx_mut() {
        Ok(ctx) => (
            ctx.egui_wants_pointer_input(),
            ctx.egui_wants_keyboard_input(),
        ),
        Err(_) => (false, false),
    };

    if journey.pending_respawn {
        journey.pending_respawn = false;
        journey.spawn_at_room(&workspace);
        release_look(&mut journey, &mut cursor);
    }

    journey.clamp_height();

    if keys.just_pressed(KeyCode::Escape) && journey.looking {
        release_look(&mut journey, &mut cursor);
    }

    if buttons.just_pressed(MouseButton::Left) && !journey.looking && !egui_pointer {
        grab_look(&mut journey, &mut cursor);
    }

    if journey.looking {
        let delta = motion.delta;
        if delta.length_squared() > 0.0 {
            journey.yaw -= delta.x * LOOK_SENSITIVITY;
            journey.pitch -= delta.y * LOOK_SENSITIVITY;
            journey.pitch = journey.pitch.clamp(-1.45, 1.45);
            if journey.yaw > PI {
                journey.yaw -= 2.0 * PI;
            } else if journey.yaw < -PI {
                journey.yaw += 2.0 * PI;
            }
        }
        if cursor.grab_mode != CursorGrabMode::Locked {
            cursor.grab_mode = CursorGrabMode::Locked;
            cursor.visible = false;
        }
    }

    if !egui_keyboard || journey.looking {
        let mut move_dir = Vec2::ZERO;
        if keys.pressed(KeyCode::KeyW) {
            move_dir.y += 1.0;
        }
        if keys.pressed(KeyCode::KeyS) {
            move_dir.y -= 1.0;
        }
        if keys.pressed(KeyCode::KeyA) {
            move_dir.x -= 1.0;
        }
        if keys.pressed(KeyCode::KeyD) {
            move_dir.x += 1.0;
        }

        if move_dir.length_squared() > 0.0 {
            move_dir = move_dir.normalize();
            let sprint = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
            let speed = WALK_SPEED * if sprint { SPRINT_MULTIPLIER } else { 1.0 };
            let (sin_yaw, cos_yaw) = journey.yaw.sin_cos();
            // Horizontal forward matches looking_to: (sin_yaw, cos_yaw) on XZ.
            let forward = Vec2::new(sin_yaw, cos_yaw);
            let right = Vec2::new(-cos_yaw, sin_yaw);
            let delta = (forward * move_dir.y + right * move_dir.x) * speed * time.delta_secs();
            let from = Vec2::new(journey.position.x, journey.position.z);
            // When plan solids are shown, collide against those centerlines — not every
            // room rectangle (open-plan sides would otherwise become invisible walls).
            let plan_walls: Option<Vec<WalkWall>> = workspace.plan_solids.as_ref().and_then(|g| {
                if g.walls.is_empty() {
                    None
                } else {
                    Some(
                        g.walls
                            .iter()
                            .map(|w| WalkWall {
                                start: w.start,
                                end: w.end,
                                thickness: w.thickness,
                                openings: w.openings.clone(),
                            })
                            .collect(),
                    )
                }
            });
            let next = resolve_walk_move(
                from,
                delta,
                WALK_RADIUS_DEFAULT,
                &workspace.rooms,
                &workspace.furniture,
                plan_walls.as_deref(),
            );
            journey.position.x = next.x;
            journey.position.z = next.y;
        }
    }

    journey.position.y = journey.person_height_m;
    journey.apply_eye_transform(&mut transform);
}

pub fn journey_stage_active(workflow: Res<WorkflowState>) -> bool {
    workflow.stage == WorkflowStage::Journey
}

pub fn journey_stage_inactive(workflow: Res<WorkflowState>) -> bool {
    workflow.stage != WorkflowStage::Journey
}
