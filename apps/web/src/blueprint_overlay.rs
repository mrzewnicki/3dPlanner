//! Classic architectural blueprint overlay: grid, edges, dimensions, axes.
//! Visualization-only — does not alter domain geometry.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_egui::egui;
use domain::LengthUnit;
use furniture::FurnitureInstance;

use crate::MainCamera;
use crate::camera::OrbitCamera;
use crate::workflow::WorkflowState;
use crate::workspace::Workspace;

pub const LINE_WHITE: Color = Color::srgb(0.92, 0.97, 1.0);
pub const LINE_CYAN: Color = Color::srgb(0.55, 0.82, 0.98);
pub const LINE_DIM: Color = Color::srgba(0.45, 0.70, 0.92, 0.35);
pub const LINE_DASH: Color = Color::srgba(0.70, 0.88, 1.0, 0.55);

const GRID_EXTENT: f32 = 20.0;
const GRID_MINOR: f32 = 0.5;
const GRID_MAJOR: f32 = 2.0;
const DIM_OFFSET: f32 = 0.35;

/// Draw technical blueprint lines when Layout Blueprint is active.
pub fn draw_blueprint_overlay(
    mut gizmos: Gizmos,
    workflow: Res<WorkflowState>,
    workspace: Res<Workspace>,
    cameras: Query<&OrbitCamera, With<MainCamera>>,
) {
    if !workflow.blueprint_active() {
        return;
    }

    draw_blueprint_grid(&mut gizmos);
    draw_construction_axes(&mut gizmos, &workspace);

    let cam_dir = cameras
        .single()
        .map(|o| (o.eye() - o.focus).normalize_or_zero())
        .unwrap_or(Vec3::new(-0.5, 0.5, 0.7));

    for room in &workspace.rooms {
        draw_room_wireframe(&mut gizmos, room, cam_dir);
        draw_room_dimensions(&mut gizmos, room);
    }

    for f in &workspace.furniture {
        draw_furniture_wireframe(&mut gizmos, f);
    }
}

/// Screen-space dimension / room labels (engineering typography via egui).
pub fn draw_blueprint_labels(
    mut contexts: bevy_egui::EguiContexts,
    workflow: Res<WorkflowState>,
    workspace: Res<Workspace>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
) -> Result {
    if !workflow.blueprint_active() {
        return Ok(());
    }
    let Ok(window) = windows.single() else {
        return Ok(());
    };
    let Ok((camera, cam_tf)) = cameras.single() else {
        return Ok(());
    };
    let ctx = contexts.ctx_mut()?;
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("blueprint_labels"),
    ));

    let unit = LengthUnit::Centimeters;
    let label_color = egui::Color32::from_rgb(210, 235, 255);

    for room in &workspace.rooms {
        let rx0 = room.origin_x - room.width * 0.5;
        let rx1 = room.origin_x + room.width * 0.5;
        let rz0 = room.origin_z - room.depth * 0.5;
        let rz1 = room.origin_z + room.depth * 0.5;
        let h = room.height;

        // Room name at floor center
        let name_pos = Vec3::new(room.origin_x, 0.08, room.origin_z);
        if let Some(screen) = world_to_egui(camera, cam_tf, window, name_pos) {
            painter.text(
                screen,
                egui::Align2::CENTER_BOTTOM,
                room.name.as_str(),
                egui::FontId::monospace(11.0),
                label_color,
            );
        }

        // Width label (south side)
        let width_pos = Vec3::new(room.origin_x, 0.05, rz0 - DIM_OFFSET);
        if let Some(screen) = world_to_egui(camera, cam_tf, window, width_pos) {
            painter.text(
                screen,
                egui::Align2::CENTER_TOP,
                format_len(room.width, unit),
                egui::FontId::monospace(10.0),
                label_color,
            );
        }

        // Depth label (west side)
        let depth_pos = Vec3::new(rx0 - DIM_OFFSET, 0.05, room.origin_z);
        if let Some(screen) = world_to_egui(camera, cam_tf, window, depth_pos) {
            painter.text(
                screen,
                egui::Align2::RIGHT_CENTER,
                format_len(room.depth, unit),
                egui::FontId::monospace(10.0),
                label_color,
            );
        }

        // Height label (SE vertical edge mid)
        let height_pos = Vec3::new(rx1 + 0.12, h * 0.5, rz1 + 0.12);
        if let Some(screen) = world_to_egui(camera, cam_tf, window, height_pos) {
            painter.text(
                screen,
                egui::Align2::LEFT_CENTER,
                format!("H {}", format_len(h, unit)),
                egui::FontId::monospace(10.0),
                label_color,
            );
        }
    }

    Ok(())
}

fn world_to_egui(
    camera: &Camera,
    cam_tf: &GlobalTransform,
    window: &Window,
    world: Vec3,
) -> Option<egui::Pos2> {
    let viewport = camera.world_to_viewport(cam_tf, world).ok()?;
    // Bevy viewport Y is top-down; egui uses same for screen coords in physical/logical space.
    let scale = window.scale_factor();
    Some(egui::pos2(viewport.x / scale, viewport.y / scale))
}

fn format_len(meters: f32, unit: LengthUnit) -> String {
    let v = unit.from_meters(meters);
    match unit {
        LengthUnit::Millimeters => format!("{:.0} mm", v),
        LengthUnit::Centimeters => format!("{:.0} cm", v),
        _ => format!("{:.2} {}", v, unit.label()),
    }
}

fn draw_blueprint_grid(gizmos: &mut Gizmos) {
    let y = -0.02;
    let n = (GRID_EXTENT / GRID_MINOR) as i32;
    for i in -n..=n {
        let t = i as f32 * GRID_MINOR;
        let major = (t % GRID_MAJOR).abs() < 1e-3;
        let color = if major {
            Color::srgba(0.55, 0.82, 0.98, 0.28)
        } else {
            LINE_DIM
        };
        gizmos.line(
            Vec3::new(-GRID_EXTENT, y, t),
            Vec3::new(GRID_EXTENT, y, t),
            color,
        );
        gizmos.line(
            Vec3::new(t, y, -GRID_EXTENT),
            Vec3::new(t, y, GRID_EXTENT),
            color,
        );
    }
}

fn draw_construction_axes(gizmos: &mut Gizmos, workspace: &Workspace) {
    if workspace.rooms.is_empty() {
        return;
    }
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_z = f32::MAX;
    let mut max_z = f32::MIN;
    for r in &workspace.rooms {
        min_x = min_x.min(r.origin_x - r.width * 0.5);
        max_x = max_x.max(r.origin_x + r.width * 0.5);
        min_z = min_z.min(r.origin_z - r.depth * 0.5);
        max_z = max_z.max(r.origin_z + r.depth * 0.5);
    }
    let cx = (min_x + max_x) * 0.5;
    let cz = (min_z + max_z) * 0.5;
    let pad = 1.5;
    // Dashed reference axes through layout center
    dashed_line(
        gizmos,
        Vec3::new(min_x - pad, 0.01, cz),
        Vec3::new(max_x + pad, 0.01, cz),
        LINE_DASH,
        0.18,
        0.12,
    );
    dashed_line(
        gizmos,
        Vec3::new(cx, 0.01, min_z - pad),
        Vec3::new(cx, 0.01, max_z + pad),
        LINE_DASH,
        0.18,
        0.12,
    );
}

fn draw_room_wireframe(gizmos: &mut Gizmos, room: &domain::Room, cam_dir: Vec3) {
    let hw = room.width * 0.5;
    let hd = room.depth * 0.5;
    let h = room.height;
    let ox = room.origin_x;
    let oz = room.origin_z;

    let corners_bot = [
        Vec3::new(ox - hw, 0.0, oz - hd),
        Vec3::new(ox + hw, 0.0, oz - hd),
        Vec3::new(ox + hw, 0.0, oz + hd),
        Vec3::new(ox - hw, 0.0, oz + hd),
    ];
    let corners_top = [
        Vec3::new(ox - hw, h, oz - hd),
        Vec3::new(ox + hw, h, oz - hd),
        Vec3::new(ox + hw, h, oz + hd),
        Vec3::new(ox - hw, h, oz + hd),
    ];

    // Visible edges: solid white; back-facing walls: dashed cyan
    for i in 0..4 {
        let a = corners_bot[i];
        let b = corners_bot[(i + 1) % 4];
        let mid = (a + b) * 0.5;
        let outward = Vec3::new(mid.x - ox, 0.0, mid.z - oz).normalize_or_zero();
        let hidden = outward.dot(Vec3::new(cam_dir.x, 0.0, cam_dir.z)) < -0.15;
        if hidden {
            dashed_line(gizmos, a, b, LINE_DASH, 0.12, 0.08);
            dashed_line(gizmos, corners_top[i], corners_top[(i + 1) % 4], LINE_DASH, 0.12, 0.08);
            dashed_line(gizmos, a, corners_top[i], LINE_DASH, 0.12, 0.08);
        } else {
            gizmos.line(a, b, LINE_WHITE);
            gizmos.line(corners_top[i], corners_top[(i + 1) % 4], LINE_WHITE);
            gizmos.line(a, corners_top[i], LINE_WHITE);
        }
    }
}

fn draw_room_dimensions(gizmos: &mut Gizmos, room: &domain::Room) {
    let hw = room.width * 0.5;
    let hd = room.depth * 0.5;
    let ox = room.origin_x;
    let oz = room.origin_z;
    let y = 0.04;

    // Width (south)
    let a = Vec3::new(ox - hw, y, oz - hd - DIM_OFFSET);
    let b = Vec3::new(ox + hw, y, oz - hd - DIM_OFFSET);
    dimension_line(gizmos, a, b, LINE_CYAN);

    // Depth (west)
    let c = Vec3::new(ox - hw - DIM_OFFSET, y, oz - hd);
    let d = Vec3::new(ox - hw - DIM_OFFSET, y, oz + hd);
    dimension_line(gizmos, c, d, LINE_CYAN);

    // Height (SE corner)
    let e = Vec3::new(ox + hw + 0.15, 0.0, oz + hd + 0.15);
    let f = Vec3::new(ox + hw + 0.15, room.height, oz + hd + 0.15);
    dimension_line(gizmos, e, f, LINE_CYAN);
}

fn draw_furniture_wireframe(gizmos: &mut Gizmos, f: &FurnitureInstance) {
    let hw = f.dimensions.x * 0.5;
    let hh = f.dimensions.y;
    let hd = f.dimensions.z * 0.5;
    let yaw = f.yaw;
    let (sy, cy) = yaw.sin_cos();
    let rotate = |lx: f32, ly: f32, lz: f32| {
        let x = lx * cy + lz * sy;
        let z = -lx * sy + lz * cy;
        Vec3::new(f.position.x + x, f.position.y + ly, f.position.z + z)
    };
    let bot = [
        rotate(-hw, 0.0, -hd),
        rotate(hw, 0.0, -hd),
        rotate(hw, 0.0, hd),
        rotate(-hw, 0.0, hd),
    ];
    let top = [
        rotate(-hw, hh, -hd),
        rotate(hw, hh, -hd),
        rotate(hw, hh, hd),
        rotate(-hw, hh, hd),
    ];
    for i in 0..4 {
        gizmos.line(bot[i], bot[(i + 1) % 4], LINE_CYAN);
        gizmos.line(top[i], top[(i + 1) % 4], LINE_CYAN);
        gizmos.line(bot[i], top[i], LINE_CYAN);
    }
}

fn dimension_line(gizmos: &mut Gizmos, a: Vec3, b: Vec3, color: Color) {
    let dir = b - a;
    let len = dir.length();
    if len < 1e-4 {
        return;
    }
    let n = dir / len;
    // Tick / arrowheads
    let tick = 0.08;
    let ortho = if n.y.abs() > 0.9 {
        Vec3::X
    } else {
        Vec3::Y.cross(n).normalize_or_zero()
    };
    let arrow = n * tick;
    gizmos.line(a, b, color);
    gizmos.line(a, a + arrow + ortho * tick * 0.5, color);
    gizmos.line(a, a + arrow - ortho * tick * 0.5, color);
    gizmos.line(b, b - arrow + ortho * tick * 0.5, color);
    gizmos.line(b, b - arrow - ortho * tick * 0.5, color);
    // Extension ticks at ends
    gizmos.line(a - ortho * tick, a + ortho * tick, color);
    gizmos.line(b - ortho * tick, b + ortho * tick, color);
}

fn dashed_line(
    gizmos: &mut Gizmos,
    a: Vec3,
    b: Vec3,
    color: Color,
    dash: f32,
    gap: f32,
) {
    let dir = b - a;
    let len = dir.length();
    if len < 1e-4 {
        return;
    }
    let n = dir / len;
    let mut t = 0.0;
    while t < len {
        let t1 = (t + dash).min(len);
        gizmos.line(a + n * t, a + n * t1, color);
        t += dash + gap;
    }
}
