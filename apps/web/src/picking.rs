//! Mouse picking, multi-select, floor-plane drag, Escape / shortcuts.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use collision::{furniture_floor_aabb, ray_floor_hit};
use domain::EntityId;
use editor::ViewMode;
use glam::Vec2;
use std::f32::consts::FRAC_PI_2;

use crate::MainCamera;
use crate::workspace::Workspace;

#[derive(Resource, Default)]
pub struct DragSession {
    pub active: bool,
    /// World-floor hit where the drag began.
    pub origin_hit: Vec3,
    /// `(id, position_at_press)` for every piece being dragged.
    pub starts: Vec<(EntityId, glam::Vec3)>,
}

pub fn handle_editor_shortcuts(keys: Res<ButtonInput<KeyCode>>, mut workspace: ResMut<Workspace>) {
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);

    if keys.just_pressed(KeyCode::Escape) {
        workspace.clear_furniture_selection();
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
    if keys.just_pressed(KeyCode::Delete) || keys.just_pressed(KeyCode::Backspace) {
        workspace.delete_selected_furniture();
    }
    if keys.just_pressed(KeyCode::KeyQ) {
        workspace.rotate_selected_by(FRAC_PI_2);
    }
    if keys.just_pressed(KeyCode::KeyE) {
        workspace.rotate_selected_by(-FRAC_PI_2);
    }
    if keys.just_pressed(KeyCode::Digit2) {
        workspace.set_view_mode(ViewMode::TopDown2D);
    }
    if keys.just_pressed(KeyCode::Digit3) {
        workspace.set_view_mode(ViewMode::Perspective3D);
    }
    if keys.just_pressed(KeyCode::KeyV) {
        workspace.toggle_view_mode();
    }
}

pub fn handle_pick_and_drag(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
    mut workspace: ResMut<Workspace>,
    mut drag: ResMut<DragSession>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let Ok((camera, cam_xf)) = cameras.single() else {
        return;
    };
    let Ok(ray) = camera.viewport_to_world(cam_xf, cursor) else {
        return;
    };
    let origin = glam::Vec3::new(ray.origin.x, ray.origin.y, ray.origin.z);
    let direction = glam::Vec3::new(ray.direction.x, ray.direction.y, ray.direction.z);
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
            // Already selected + no shift: keep multi-selection for group drag.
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
        let min = glam::Vec3::new(f.position.x - hw - 0.15, 0.0, f.position.z - hd - 0.15);
        let max = glam::Vec3::new(
            f.position.x + hw + 0.15,
            hh.max(0.05),
            f.position.z + hd + 0.15,
        );
        if let Some(t) = ray_aabb_t(origin, direction, min, max) {
            if best.map(|(_, bt)| t < bt).unwrap_or(true) {
                best = Some((f.id, t));
            }
        }
    }
    if let Some((id, _)) = best {
        return Some(id);
    }

    let p = Vec2::new(floor_hit.x, floor_hit.z);
    let mut hit: Option<EntityId> = None;
    for f in &workspace.furniture {
        if furniture_floor_aabb(f).contains_point(p) {
            hit = Some(f.id);
        }
    }
    hit
}

fn ray_aabb_t(
    origin: glam::Vec3,
    dir: glam::Vec3,
    min: glam::Vec3,
    max: glam::Vec3,
) -> Option<f32> {
    let inv = glam::Vec3::new(
        if dir.x.abs() < 1e-8 {
            f32::INFINITY
        } else {
            1.0 / dir.x
        },
        if dir.y.abs() < 1e-8 {
            f32::INFINITY
        } else {
            1.0 / dir.y
        },
        if dir.z.abs() < 1e-8 {
            f32::INFINITY
        } else {
            1.0 / dir.z
        },
    );
    let t1 = (min.x - origin.x) * inv.x;
    let t2 = (max.x - origin.x) * inv.x;
    let t3 = (min.y - origin.y) * inv.y;
    let t4 = (max.y - origin.y) * inv.y;
    let t5 = (min.z - origin.z) * inv.z;
    let t6 = (max.z - origin.z) * inv.z;
    let tmin = t1.min(t2).max(t3.min(t4)).max(t5.min(t6));
    let tmax = t1.max(t2).min(t3.max(t4)).min(t5.max(t6));
    if tmax >= tmin.max(0.0) {
        Some(tmin.max(0.0))
    } else {
        None
    }
}

/// Draw selection outlines / yaw guides in the viewport.
pub fn draw_selection_gizmos(workspace: Res<Workspace>, mut gizmos: Gizmos) {
    for f in &workspace.furniture {
        if !workspace.editor.is_furniture_selected(f.id) {
            continue;
        }
        let aabb = furniture_floor_aabb(f);
        let y = 0.02;
        let color = Color::srgb(0.15, 0.90, 1.0);
        let a = Vec3::new(aabb.min.x, y, aabb.min.y);
        let b = Vec3::new(aabb.max.x, y, aabb.min.y);
        let c = Vec3::new(aabb.max.x, y, aabb.max.y);
        let d = Vec3::new(aabb.min.x, y, aabb.max.y);
        // Floor footprint
        gizmos.line(a, b, color);
        gizmos.line(b, c, color);
        gizmos.line(c, d, color);
        gizmos.line(d, a, color);
        let h = f.dimensions.y.max(0.1);
        // Vertical corners + top ring for clearer 3D selection
        let a2 = a + Vec3::Y * h;
        let b2 = b + Vec3::Y * h;
        let c2 = c + Vec3::Y * h;
        let d2 = d + Vec3::Y * h;
        for (p, p2) in [(a, a2), (b, b2), (c, c2), (d, d2)] {
            gizmos.line(p, p2, color);
        }
        gizmos.line(a2, b2, color);
        gizmos.line(b2, c2, color);
        gizmos.line(c2, d2, color);
        gizmos.line(d2, a2, color);
        let forward = Vec3::new(-f.yaw.sin(), 0.0, -f.yaw.cos());
        let center = Vec3::new(f.position.x, y + 0.01, f.position.z);
        gizmos.line(
            center,
            center + forward * (f.dimensions.z * 0.5 + 0.25),
            Color::srgb(1.0, 0.75, 0.2),
        );
    }
}
