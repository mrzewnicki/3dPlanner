//! Mouse picking, multi-select, floor-plane drag, Escape / shortcuts.
//! Decorate stage picks architectural surfaces instead of furniture.

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use collision::{furniture_floor_aabb, ray_floor_hit};
use domain::{EntityId, SurfaceKind, WallSide};
use editor::ViewMode;
use glam::Vec2;
use std::f32::consts::{FRAC_PI_2, PI};

use crate::MainCamera;
use crate::ui::EguiViewportHole;
use crate::workflow::{WorkflowStage, WorkflowState};
use crate::workspace::Workspace;

#[derive(Resource, Default)]
pub struct DragSession {
    pub active: bool,
    /// World-floor hit where the drag began.
    pub origin_hit: Vec3,
    /// `(id, position_at_press)` for every piece being dragged.
    pub starts: Vec<(EntityId, glam::Vec3)>,
}

/// Keeps measurement guides visible briefly after arrow-key nudges.
#[derive(Resource, Default)]
pub struct NudgeGuideSession {
    /// Elapsed seconds until which guides stay on (`0` = inactive).
    pub until_secs: f64,
}

impl NudgeGuideSession {
    pub fn pulse(&mut self, now_secs: f64) {
        self.until_secs = now_secs + 1.0;
    }

    pub fn active(&self, now_secs: f64) -> bool {
        self.until_secs > 0.0 && now_secs < self.until_secs
    }
}

pub fn handle_editor_shortcuts(
    keys: Res<ButtonInput<KeyCode>>,
    mut key_events: MessageReader<KeyboardInput>,
    mut workspace: ResMut<Workspace>,
    mut nudge_guides: ResMut<NudgeGuideSession>,
    time: Res<Time>,
    workflow: Res<WorkflowState>,
) {
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);

    let journey = workflow.stage == WorkflowStage::Journey;

    if keys.just_pressed(KeyCode::Escape) && !journey {
        workspace.clear_all_selection();
    }
    if ctrl && keys.just_pressed(KeyCode::KeyZ) {
        if shift {
            workspace.redo();
        } else {
            workspace.undo();
        }
    }
    if ctrl && keys.just_pressed(KeyCode::KeyY) {
        workspace.redo();
    }
    if workflow.stage == WorkflowStage::Furnish && ctrl && keys.just_pressed(KeyCode::KeyD) {
        let _ = workspace.duplicate_selected_furniture();
    }
    if workflow.stage == WorkflowStage::Furnish
        && (keys.just_pressed(KeyCode::Delete) || keys.just_pressed(KeyCode::Backspace))
    {
        workspace.delete_selected_furniture();
    }
    if workflow.stage == WorkflowStage::Furnish && keys.just_pressed(KeyCode::KeyQ) {
        workspace.rotate_selected_by(FRAC_PI_2);
    }
    if workflow.stage == WorkflowStage::Furnish && keys.just_pressed(KeyCode::KeyE) {
        workspace.rotate_selected_by(-FRAC_PI_2);
    }
    if !journey && keys.just_pressed(KeyCode::Digit2) {
        workspace.set_view_mode(ViewMode::TopDown2D);
    }
    if keys.just_pressed(KeyCode::Digit3) {
        workspace.set_view_mode(ViewMode::Perspective3D);
    }
    if !journey && keys.just_pressed(KeyCode::KeyV) {
        workspace.toggle_view_mode();
    }

    // Arrow nudge (includes OS key-repeat). Shift = finer step.
    let mut steps_x = 0_i32;
    let mut steps_z = 0_i32;
    for ev in key_events.read() {
        if workflow.stage != WorkflowStage::Furnish || ctrl {
            continue;
        }
        if ev.state != ButtonState::Pressed {
            continue;
        }
        match ev.key_code {
            KeyCode::ArrowLeft => steps_x -= 1,
            KeyCode::ArrowRight => steps_x += 1,
            KeyCode::ArrowUp => steps_z -= 1,
            KeyCode::ArrowDown => steps_z += 1,
            _ => {}
        }
    }
    if steps_x != 0 || steps_z != 0 {
        let grid = workspace.editor.snap.grid_size.max(0.01);
        let step = if shift { (grid * 0.25).max(0.01) } else { grid };
        let had_selection =
            workspace.editor.selected_furniture.is_some() || !workspace.editor.selection.is_empty();
        workspace.nudge_selected_furniture(steps_x as f32 * step, steps_z as f32 * step);
        if had_selection {
            nudge_guides.pulse(time.elapsed_secs_f64());
        }
    }
}

/// Ctrl + mouse wheel rotates the selected furniture (Furnish). ~15° per notch.
pub fn handle_scroll_rotate(
    keys: Res<ButtonInput<KeyCode>>,
    scroll: Res<AccumulatedMouseScroll>,
    mut workspace: ResMut<Workspace>,
    workflow: Res<WorkflowState>,
    viewport_hole: Res<EguiViewportHole>,
    windows: Query<&Window, With<PrimaryWindow>>,
) {
    if workflow.stage != WorkflowStage::Furnish {
        return;
    }
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    if !ctrl || workspace.editor.selected_furniture.is_none() {
        return;
    }
    let scroll_y = scroll.delta.y;
    if scroll_y.abs() <= f32::EPSILON {
        return;
    }
    let over_viewport = windows.single().ok().is_some_and(|window| {
        window
            .cursor_position()
            .is_some_and(|cursor| viewport_hole.contains_cursor(window, cursor))
    });
    if viewport_hole.ready && !over_viewport {
        return;
    }
    // Scroll up → positive yaw (same sense as Q/E 90° steps).
    let step = if keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight) {
        PI / 36.0 // 5°
    } else {
        PI / 12.0 // 15°
    };
    workspace.rotate_selected_by(scroll_y * step);
}

pub fn handle_pick_and_drag(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
    mut workspace: ResMut<Workspace>,
    mut drag: ResMut<DragSession>,
    workflow: Res<WorkflowState>,
    viewport_hole: Res<EguiViewportHole>,
) {
    if workflow.stage == WorkflowStage::Journey {
        drag.active = false;
        drag.starts.clear();
        return;
    }

    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    // Side panels sit on the background layer, so egui does not report them as
    // "pointer over UI". Without this, a slider click is also a world pick and
    // clears the furniture selection before the inspector can edit it.
    if viewport_hole.ready && !viewport_hole.contains_cursor(window, cursor) && !drag.active {
        return;
    }
    let Ok((camera, cam_xf)) = cameras.single() else {
        return;
    };
    let Ok(ray) = camera.viewport_to_world(cam_xf, cursor) else {
        return;
    };
    let origin = glam::Vec3::new(ray.origin.x, ray.origin.y, ray.origin.z);
    let direction = glam::Vec3::new(ray.direction.x, ray.direction.y, ray.direction.z);

    if workflow.stage == WorkflowStage::Decorate {
        if buttons.just_pressed(MouseButton::Left) {
            if let Some((room_id, kind)) = pick_surface(&workspace, origin, direction) {
                workspace.select_surface(room_id, kind);
            }
        }
        drag.active = false;
        drag.starts.clear();
        return;
    }

    if workflow.stage != WorkflowStage::Furnish {
        drag.active = false;
        drag.starts.clear();
        return;
    }

    let Some(floor_hit) = ray_floor_hit(origin, direction) else {
        return;
    };
    let floor_bevy = Vec3::new(floor_hit.x, 0.0, floor_hit.z);

    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);

    if buttons.just_pressed(MouseButton::Left) {
        if let Some(id) = pick_furniture_id(&workspace, origin, direction, floor_hit) {
            if shift {
                workspace.toggle_furniture_selection(id);
            } else if !workspace.editor.is_furniture_selected(id) {
                workspace.select_furniture(id);
            }
            begin_drag(&workspace, &mut drag, floor_bevy);
        } else {
            if !shift {
                workspace.clear_furniture_selection();
            }
            drag.active = false;
            drag.starts.clear();
        }
    }

    if drag.active && buttons.pressed(MouseButton::Left) {
        let delta = glam::Vec3::new(
            floor_hit.x - drag.origin_hit.x,
            0.0,
            floor_hit.z - drag.origin_hit.z,
        );
        for (id, start) in drag.starts.clone() {
            let target = start + delta;
            let half = workspace
                .furniture
                .iter()
                .find(|f| f.id == id)
                .map(|f| (f.dimensions.x * 0.5, f.dimensions.z * 0.5))
                .unwrap_or((0.25, 0.25));
            let (sx, sz) = workspace.apply_snap_xz(target.x, target.z, half.0, half.1, Some(id));
            workspace.preview_move_furniture(id, sx, sz);
        }
    }

    if drag.active && buttons.just_released(MouseButton::Left) {
        finish_drag(&mut workspace, &mut drag);
    }
}

fn begin_drag(workspace: &Workspace, drag: &mut DragSession, floor_hit: Vec3) {
    let ids: Vec<EntityId> = if workspace.editor.selection.is_empty() {
        workspace.editor.selected_furniture.into_iter().collect()
    } else {
        workspace.editor.selection.clone()
    };
    drag.starts = ids
        .into_iter()
        .filter_map(|id| {
            workspace
                .furniture
                .iter()
                .find(|f| f.id == id)
                .map(|f| (id, f.position))
        })
        .collect();
    drag.origin_hit = floor_hit;
    drag.active = !drag.starts.is_empty();
}

fn finish_drag(workspace: &mut Workspace, drag: &mut DragSession) {
    if !drag.active {
        return;
    }
    let moves: Vec<(EntityId, glam::Vec3, glam::Vec3)> = drag
        .starts
        .iter()
        .filter_map(|(id, from)| {
            workspace
                .furniture
                .iter()
                .find(|f| f.id == *id)
                .map(|f| (*id, *from, f.position))
        })
        .collect();
    workspace.commit_move_batch(moves);
    drag.active = false;
    drag.starts.clear();
}

/// Prefer 3D AABB ray hits; fall back to floor footprint under the hit point.
fn pick_furniture_id(
    workspace: &Workspace,
    origin: glam::Vec3,
    direction: glam::Vec3,
    floor_hit: glam::Vec3,
) -> Option<EntityId> {
    let mut best: Option<(EntityId, f32)> = None;
    for f in &workspace.furniture {
        let hw = f.dimensions.x * 0.5;
        let hh = f.dimensions.y;
        let hd = f.dimensions.z * 0.5;
        let min = glam::Vec3::new(f.position.x - hw, 0.0, f.position.z - hd);
        let max = glam::Vec3::new(f.position.x + hw, hh, f.position.z + hd);
        if let Some(t) = ray_aabb_t(origin, direction, min, max) {
            if best.map(|(_, bt)| t < bt).unwrap_or(true) {
                best = Some((f.id, t));
            }
        }
    }
    if let Some((id, _)) = best {
        return Some(id);
    }

    let hit2 = Vec2::new(floor_hit.x, floor_hit.z);
    for f in &workspace.furniture {
        if furniture_floor_aabb(f).contains_point(hit2) {
            return Some(f.id);
        }
    }
    None
}

fn pick_surface(
    workspace: &Workspace,
    origin: glam::Vec3,
    direction: glam::Vec3,
) -> Option<(domain::RoomId, SurfaceKind)> {
    let mut best: Option<(domain::RoomId, SurfaceKind, f32)> = None;

    for room in &workspace.rooms {
        let rx0 = room.origin_x - room.width * 0.5;
        let rx1 = room.origin_x + room.width * 0.5;
        let rz0 = room.origin_z - room.depth * 0.5;
        let rz1 = room.origin_z + room.depth * 0.5;

        // Floor Y = 0
        if let Some(t) = ray_plane_y(origin, direction, 0.0) {
            let p = origin + direction * t;
            if p.x >= rx0 && p.x <= rx1 && p.z >= rz0 && p.z <= rz1 && t > 0.0 {
                consider(&mut best, room.id, SurfaceKind::Floor, t);
            }
        }
        // Ceiling
        if let Some(t) = ray_plane_y(origin, direction, room.height) {
            let p = origin + direction * t;
            if p.x >= rx0 && p.x <= rx1 && p.z >= rz0 && p.z <= rz1 && t > 0.0 {
                consider(&mut best, room.id, SurfaceKind::Ceiling, t);
            }
        }
        // Walls as thin planes at room bounds
        for (side, plane_axis, plane_val, along_a0, along_a1, height) in [
            (WallSide::South, 'z', rz0, rx0, rx1, room.height),
            (WallSide::North, 'z', rz1, rx0, rx1, room.height),
            (WallSide::West, 'x', rx0, rz0, rz1, room.height),
            (WallSide::East, 'x', rx1, rz0, rz1, room.height),
        ] {
            if let Some(t) = match plane_axis {
                'z' => ray_plane_z(origin, direction, plane_val),
                _ => ray_plane_x(origin, direction, plane_val),
            } {
                let p = origin + direction * t;
                let along = if plane_axis == 'z' { p.x } else { p.z };
                if t > 0.0 && along >= along_a0 && along <= along_a1 && p.y >= 0.0 && p.y <= height
                {
                    consider(&mut best, room.id, SurfaceKind::Wall(side), t);
                }
            }
        }
    }

    best.map(|(id, kind, _)| (id, kind))
}

fn consider(
    best: &mut Option<(domain::RoomId, SurfaceKind, f32)>,
    room_id: domain::RoomId,
    kind: SurfaceKind,
    t: f32,
) {
    if best.map(|(_, _, bt)| t < bt).unwrap_or(true) {
        *best = Some((room_id, kind, t));
    }
}

fn ray_plane_y(origin: glam::Vec3, dir: glam::Vec3, y: f32) -> Option<f32> {
    if dir.y.abs() < 1e-6 {
        return None;
    }
    Some((y - origin.y) / dir.y)
}

fn ray_plane_x(origin: glam::Vec3, dir: glam::Vec3, x: f32) -> Option<f32> {
    if dir.x.abs() < 1e-6 {
        return None;
    }
    Some((x - origin.x) / dir.x)
}

fn ray_plane_z(origin: glam::Vec3, dir: glam::Vec3, z: f32) -> Option<f32> {
    if dir.z.abs() < 1e-6 {
        return None;
    }
    Some((z - origin.z) / dir.z)
}

fn ray_aabb_t(
    origin: glam::Vec3,
    direction: glam::Vec3,
    min: glam::Vec3,
    max: glam::Vec3,
) -> Option<f32> {
    let inv = glam::Vec3::new(
        if direction.x.abs() < 1e-8 {
            f32::INFINITY
        } else {
            1.0 / direction.x
        },
        if direction.y.abs() < 1e-8 {
            f32::INFINITY
        } else {
            1.0 / direction.y
        },
        if direction.z.abs() < 1e-8 {
            f32::INFINITY
        } else {
            1.0 / direction.z
        },
    );
    let t0 = (min - origin) * inv;
    let t1 = (max - origin) * inv;
    let tmin = t0.min(t1);
    let tmax = t0.max(t1);
    let t_enter = tmin.x.max(tmin.y).max(tmin.z);
    let t_exit = tmax.x.min(tmax.y).min(tmax.z);
    if t_exit >= t_enter && t_exit >= 0.0 {
        Some(t_enter.max(0.0))
    } else {
        None
    }
}

/// Room / surface selection outlines: always draw in front of meshes (no z-fighting).
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct SelectionOutlineGizmos;

/// Softer furniture selection wires (thinner, less glow).
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct FurnitureSelectionGizmos;

/// Pull selection lines toward the camera and thicken them so they stay readable.
pub fn configure_selection_gizmos(mut config_store: ResMut<GizmoConfigStore>) {
    {
        let (config, _) = config_store.config_mut::<SelectionOutlineGizmos>();
        config.depth_bias = -0.9;
        config.line.width = 3.5;
    }
    {
        let (config, _) = config_store.config_mut::<FurnitureSelectionGizmos>();
        config.depth_bias = -0.75;
        config.line.width = 1.75;
    }
}

pub fn draw_selection_gizmos(
    mut gizmos: Gizmos<SelectionOutlineGizmos>,
    mut furniture_gizmos: Gizmos<FurnitureSelectionGizmos>,
    workspace: Res<Workspace>,
    workflow: Res<WorkflowState>,
) {
    // Outward pad keeps the wire clear of mesh surfaces even with depth bias.
    const PAD: f32 = 0.06;
    const FURN_PAD: f32 = 0.03;

    for f in &workspace.furniture {
        if !workspace.editor.is_furniture_selected(f.id) {
            continue;
        }
        let hw = f.dimensions.x * 0.5 + FURN_PAD;
        let hh = f.dimensions.y.max(0.05);
        let hd = f.dimensions.z * 0.5 + FURN_PAD;
        // Match furniture_render: Quat::from_rotation_y(yaw).
        let rot = Quat::from_rotation_y(f.yaw);
        let origin = Vec3::new(f.position.x, 0.0, f.position.z);
        let bottom = [
            origin + rot * Vec3::new(-hw, FURN_PAD, -hd),
            origin + rot * Vec3::new(hw, FURN_PAD, -hd),
            origin + rot * Vec3::new(hw, FURN_PAD, hd),
            origin + rot * Vec3::new(-hw, FURN_PAD, hd),
        ];
        let top = [
            origin + rot * Vec3::new(-hw, hh + FURN_PAD, -hd),
            origin + rot * Vec3::new(hw, hh + FURN_PAD, -hd),
            origin + rot * Vec3::new(hw, hh + FURN_PAD, hd),
            origin + rot * Vec3::new(-hw, hh + FURN_PAD, hd),
        ];
        draw_soft_furniture_box(&mut furniture_gizmos, bottom, top);
    }

    // Furniture selection owns the highlight — don't also draw room/surface outlines.
    let furniture_selected =
        workspace.editor.selected_furniture.is_some() || !workspace.editor.selection.is_empty();
    if furniture_selected || workflow.stage == WorkflowStage::Furnish {
        return;
    }

    let Some(room_id) = workspace.editor.selected_room else {
        return;
    };
    let Some(room) = workspace.rooms.iter().find(|r| r.id == room_id) else {
        return;
    };
    let rx0 = room.origin_x - room.width * 0.5;
    let rx1 = room.origin_x + room.width * 0.5;
    let rz0 = room.origin_z - room.depth * 0.5;
    let rz1 = room.origin_z + room.depth * 0.5;

    // Room wireframe when only the room is selected (Layout / Rooms list focus).
    if workspace.editor.selected_surface.is_none() {
        let bottom = [
            Vec3::new(rx0 - PAD, PAD, rz0 - PAD),
            Vec3::new(rx1 + PAD, PAD, rz0 - PAD),
            Vec3::new(rx1 + PAD, PAD, rz1 + PAD),
            Vec3::new(rx0 - PAD, PAD, rz1 + PAD),
        ];
        let top = [
            Vec3::new(rx0 - PAD, room.height + PAD, rz0 - PAD),
            Vec3::new(rx1 + PAD, room.height + PAD, rz0 - PAD),
            Vec3::new(rx1 + PAD, room.height + PAD, rz1 + PAD),
            Vec3::new(rx0 - PAD, room.height + PAD, rz1 + PAD),
        ];
        draw_glow_box(&mut gizmos, bottom, top);
        return;
    }

    let Some(kind) = workspace.editor.selected_surface else {
        return;
    };
    match kind {
        SurfaceKind::Floor => {
            let y = PAD;
            let corners = [
                Vec3::new(rx0 - PAD, y, rz0 - PAD),
                Vec3::new(rx1 + PAD, y, rz0 - PAD),
                Vec3::new(rx1 + PAD, y, rz1 + PAD),
                Vec3::new(rx0 - PAD, y, rz1 + PAD),
            ];
            draw_glow_quad(&mut gizmos, corners, Vec3::Y);
        }
        SurfaceKind::Ceiling => {
            let y = room.height + PAD;
            let corners = [
                Vec3::new(rx0 - PAD, y, rz0 - PAD),
                Vec3::new(rx1 + PAD, y, rz0 - PAD),
                Vec3::new(rx1 + PAD, y, rz1 + PAD),
                Vec3::new(rx0 - PAD, y, rz1 + PAD),
            ];
            draw_glow_quad(&mut gizmos, corners, Vec3::Y);
        }
        SurfaceKind::Wall(side) => {
            let (corners, normal) = match side {
                WallSide::South => (
                    [
                        Vec3::new(rx0 - PAD, -PAD, rz0),
                        Vec3::new(rx1 + PAD, -PAD, rz0),
                        Vec3::new(rx1 + PAD, room.height + PAD, rz0),
                        Vec3::new(rx0 - PAD, room.height + PAD, rz0),
                    ],
                    Vec3::NEG_Z,
                ),
                WallSide::North => (
                    [
                        Vec3::new(rx0 - PAD, -PAD, rz1),
                        Vec3::new(rx1 + PAD, -PAD, rz1),
                        Vec3::new(rx1 + PAD, room.height + PAD, rz1),
                        Vec3::new(rx0 - PAD, room.height + PAD, rz1),
                    ],
                    Vec3::Z,
                ),
                WallSide::West => (
                    [
                        Vec3::new(rx0, -PAD, rz0 - PAD),
                        Vec3::new(rx0, -PAD, rz1 + PAD),
                        Vec3::new(rx0, room.height + PAD, rz1 + PAD),
                        Vec3::new(rx0, room.height + PAD, rz0 - PAD),
                    ],
                    Vec3::NEG_X,
                ),
                WallSide::East => (
                    [
                        Vec3::new(rx1, -PAD, rz0 - PAD),
                        Vec3::new(rx1, -PAD, rz1 + PAD),
                        Vec3::new(rx1, room.height + PAD, rz1 + PAD),
                        Vec3::new(rx1, room.height + PAD, rz0 - PAD),
                    ],
                    Vec3::X,
                ),
            };
            // Push the whole quad into the room so it clears the wall mesh.
            let inset = normal * -PAD;
            let corners = corners.map(|p| p + inset);
            draw_glow_quad(&mut gizmos, corners, -normal);
        }
    }
}

fn draw_soft_furniture_box(
    gizmos: &mut Gizmos<FurnitureSelectionGizmos>,
    bottom: [Vec3; 4],
    top: [Vec3; 4],
) {
    // Single-pass muted wire — readable without competing with the piece itself.
    let edge = Color::srgba(1.0, 0.35, 0.35, 0.72);
    let base = Color::srgba(0.90, 0.25, 0.25, 0.55);
    for i in 0..4 {
        gizmos.line(bottom[i], bottom[(i + 1) % 4], base);
        gizmos.line(top[i], top[(i + 1) % 4], edge);
        gizmos.line(bottom[i], top[i], edge);
    }
}

fn draw_glow_box(gizmos: &mut Gizmos<SelectionOutlineGizmos>, bottom: [Vec3; 4], top: [Vec3; 4]) {
    draw_glow_quad(gizmos, bottom, Vec3::Y);
    draw_glow_quad(gizmos, top, Vec3::Y);
    let core = Color::srgb(1.0, 0.95, 0.95);
    let halo = Color::srgba(1.0, 0.45, 0.45, 0.45);
    for i in 0..4 {
        gizmos.line(bottom[i], top[i], core);
        let mid = (bottom[i] + top[i]) * 0.5;
        let outward = Vec3::new(mid.x, 0.0, mid.z)
            - Vec3::new(
                (bottom[0].x + bottom[2].x) * 0.5,
                0.0,
                (bottom[0].z + bottom[2].z) * 0.5,
            );
        let outward = outward.normalize_or_zero() * 0.03;
        gizmos.line(bottom[i] + outward, top[i] + outward, halo);
    }
}

fn draw_glow_quad(gizmos: &mut Gizmos<SelectionOutlineGizmos>, corners: [Vec3; 4], normal: Vec3) {
    let glow_passes = [
        (0.03, Color::srgba(1.0, 0.35, 0.35, 0.28)),
        (0.0, Color::srgb(1.0, 0.95, 0.95)),
        (-0.03, Color::srgba(1.0, 0.70, 0.70, 0.55)),
    ];
    for (offset, color) in glow_passes {
        let o = normal * offset;
        for i in 0..4 {
            gizmos.line(corners[i] + o, corners[(i + 1) % 4] + o, color);
        }
    }
}
