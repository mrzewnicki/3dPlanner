//! Orbit / pan / zoom camera with 2D top-down and 3D perspective modes.

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseButton};
use bevy::prelude::*;
use editor::ViewMode;
use std::f32::consts::{FRAC_PI_2, PI};

use crate::MainCamera;
use crate::workspace::Workspace;

#[derive(Component, Debug, Clone, Copy)]
pub struct OrbitCamera {
    pub focus: Vec3,
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub min_distance: f32,
    pub max_distance: f32,
    /// Cached 3D pitch/yaw when switching to 2D so we can restore.
    pub cached_3d_yaw: f32,
    pub cached_3d_pitch: f32,
    pub cached_3d_distance: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            focus: Vec3::ZERO,
            distance: 10.0,
            yaw: -0.6,
            pitch: 0.55,
            min_distance: 2.0,
            max_distance: 60.0,
            cached_3d_yaw: -0.6,
            cached_3d_pitch: 0.55,
            cached_3d_distance: 10.0,
        }
    }
}

impl OrbitCamera {
    pub fn eye(self) -> Vec3 {
        let x = self.distance * self.pitch.cos() * self.yaw.sin();
        let y = self.distance * self.pitch.sin();
        let z = self.distance * self.pitch.cos() * self.yaw.cos();
        self.focus + Vec3::new(x, y, z)
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Frame an axis-aligned floor footprint so the whole layout is visible.
    pub fn fit_to_bounds(&mut self, min_x: f32, max_x: f32, min_z: f32, max_z: f32) {
        let cx = (min_x + max_x) * 0.5;
        let cz = (min_z + max_z) * 0.5;
        let span = (max_x - min_x).max(max_z - min_z).max(4.0);
        self.focus = Vec3::new(cx, 0.0, cz);
        self.distance = (span * 1.55).clamp(self.min_distance.max(6.0), self.max_distance);
        self.cached_3d_distance = self.distance;
    }

    pub fn set_top_down(&mut self) {
        self.cached_3d_yaw = self.yaw;
        self.cached_3d_pitch = self.pitch;
        self.cached_3d_distance = self.distance;
        self.pitch = FRAC_PI_2 - 0.05;
        self.yaw = 0.0;
        self.distance = self.distance.clamp(6.0, 30.0);
    }

    pub fn restore_perspective(&mut self) {
        self.yaw = self.cached_3d_yaw;
        self.pitch = self.cached_3d_pitch.clamp(0.08, FRAC_PI_2 - 0.05);
        self.distance = self
            .cached_3d_distance
            .clamp(self.min_distance, self.max_distance);
    }

    pub fn apply_to_transform(self, transform: &mut Transform) {
        let eye = self.eye();
        *transform = Transform::from_translation(eye).looking_at(self.focus, Vec3::Y);
    }
}

/// Frame all rooms after an AI floor-plan preview lands in the workspace.
pub fn fit_camera_to_layout(
    mut workspace: ResMut<Workspace>,
    mut query: Query<(&mut OrbitCamera, &mut Transform), With<MainCamera>>,
) {
    if !workspace.pending_camera_fit {
        return;
    }
    workspace.pending_camera_fit = false;
    if workspace.rooms.is_empty() {
        return;
    }
    let Ok((mut orbit, mut transform)) = query.single_mut() else {
        return;
    };
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_z = f32::MAX;
    let mut max_z = f32::MIN;
    for room in &workspace.rooms {
        let hw = room.width * 0.5;
        let hd = room.depth * 0.5;
        min_x = min_x.min(room.origin_x - hw);
        max_x = max_x.max(room.origin_x + hw);
        min_z = min_z.min(room.origin_z - hd);
        max_z = max_z.max(room.origin_z + hd);
    }
    orbit.fit_to_bounds(min_x, max_x, min_z, max_z);
    if workspace.editor.view_mode == ViewMode::TopDown2D {
        // Keep top-down lock without clobbering the 3D cache.
        orbit.pitch = FRAC_PI_2 - 0.05;
        orbit.yaw = 0.0;
    }
    orbit.apply_to_transform(&mut transform);
}

/// Apply Workspace view mode to the orbit camera when it changes.
pub fn sync_view_mode(
    workspace: Res<Workspace>,
    mut last: Local<Option<ViewMode>>,
    mut query: Query<(&mut OrbitCamera, &mut Transform), With<MainCamera>>,
) {
    let mode = workspace.editor.view_mode;
    if *last == Some(mode) {
        return;
    }
    let Ok((mut orbit, mut transform)) = query.single_mut() else {
        return;
    };
    match mode {
        ViewMode::TopDown2D => {
            if *last != Some(ViewMode::TopDown2D) {
                orbit.set_top_down();
            }
        }
        ViewMode::Perspective3D => {
            if *last == Some(ViewMode::TopDown2D) {
                orbit.restore_perspective();
            }
        }
    }
    orbit.apply_to_transform(&mut transform);
    *last = Some(mode);
}

pub fn orbit_camera(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    workspace: Res<Workspace>,
    mut query: Query<(&mut OrbitCamera, &mut Transform), With<MainCamera>>,
) {
    let Ok((mut orbit, mut transform)) = query.single_mut() else {
        return;
    };

    let view_2d = workspace.editor.view_mode == ViewMode::TopDown2D;

    if keys.just_pressed(KeyCode::KeyR) || keys.just_pressed(KeyCode::Home) {
        if view_2d {
            orbit.focus = Vec3::ZERO;
            orbit.distance = 12.0;
            orbit.set_top_down();
        } else {
            orbit.reset();
        }
        orbit.apply_to_transform(&mut transform);
        return;
    }
    if keys.just_pressed(KeyCode::KeyT) {
        // Quick top-down without permanently switching mode label unless already 2D.
        orbit.set_top_down();
        orbit.apply_to_transform(&mut transform);
        return;
    }

    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let do_pan =
        buttons.pressed(MouseButton::Middle) || (buttons.pressed(MouseButton::Right) && shift);
    // In 2D, RMB pans; in 3D, RMB orbits (unless shift).
    let do_orbit = !view_2d && buttons.pressed(MouseButton::Right) && !shift;
    let do_pan_2d_rmb = view_2d && buttons.pressed(MouseButton::Right) && !shift;

    let delta = motion.delta;

    if (do_pan || do_pan_2d_rmb) && delta.length_squared() > 0.0 {
        let right = transform.rotation * Vec3::X;
        let mut forward = transform.rotation * Vec3::NEG_Z;
        forward.y = 0.0;
        forward = if forward.length_squared() > 1e-6 {
            forward.normalize()
        } else {
            Vec3::NEG_Z
        };
        let pan_speed = 0.0035 * orbit.distance;
        orbit.focus += (-right * delta.x + forward * delta.y) * pan_speed;
        orbit.focus.y = 0.0;
    } else if do_orbit && delta.length_squared() > 0.0 {
        orbit.yaw -= delta.x * 0.005;
        orbit.pitch += delta.y * 0.005;
        orbit.pitch = orbit.pitch.clamp(0.08, FRAC_PI_2 - 0.05);
        if orbit.yaw > PI {
            orbit.yaw -= 2.0 * PI;
        } else if orbit.yaw < -PI {
            orbit.yaw += 2.0 * PI;
        }
    }

    let scroll_y = scroll.delta.y;
    if scroll_y.abs() > f32::EPSILON {
        orbit.distance = (orbit.distance * (1.0 - scroll_y * 0.08))
            .clamp(orbit.min_distance, orbit.max_distance);
    }

    if view_2d {
        // Keep locked top-down while in 2D mode.
        orbit.pitch = FRAC_PI_2 - 0.05;
        orbit.yaw = 0.0;
    }

    orbit.apply_to_transform(&mut transform);
}
