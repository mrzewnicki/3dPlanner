//! Classic architectural blueprint overlay: grid, edges, dimensions, axes.
//! Visualization-only — does not alter domain geometry.

use bevy::prelude::*;
use bevy_egui::egui;
use domain::LengthUnit;

use crate::MainCamera;
use crate::camera::OrbitCamera;
use crate::measurement_draw::{
    LINE_CYAN, LINE_DASH, LINE_DIM, LINE_MATH_BOUNDARY, LINE_WHITE, ROOM_DIM_COLOR, dashed_line,
    dimension_line, format_len, world_to_egui,
};
use crate::workflow::WorkflowState;
use crate::workspace::{PlanSolidGeometry, Workspace};

const GRID_EXTENT: f32 = 20.0;
const GRID_MINOR: f32 = 0.5;
const GRID_MAJOR: f32 = 2.0;
const DIM_OFFSET: f32 = 0.35;
const DIM_INSET: f32 = 0.22;
const NEIGHBOR_PROXIMITY_M: f32 = 0.6;

/// Smart non-overlapping placement for a room's horizontal (width) and vertical (depth) dimensions.
#[derive(Debug, Clone, Copy)]
struct RoomDimensionAnchors {
    width_z: f32,
    width_align: egui::Align2,
    depth_x: f32,
    depth_align: egui::Align2,
}

fn compute_room_dimension_anchors(
    room: &domain::Room,
    all_rooms: &[domain::Room],
) -> RoomDimensionAnchors {
    let rx0 = room.origin_x - room.width * 0.5;
    let rx1 = room.origin_x + room.width * 0.5;
    let rz0 = room.origin_z - room.depth * 0.5;
    let rz1 = room.origin_z + room.depth * 0.5;

    let mut south_blocked = false;
    let mut north_blocked = false;
    let mut west_blocked = false;
    let mut east_blocked = false;

    for other in all_rooms {
        if other.id == room.id {
            continue;
        }
        let ox0 = other.origin_x - other.width * 0.5;
        let ox1 = other.origin_x + other.width * 0.5;
        let oz0 = other.origin_z - other.depth * 0.5;
        let oz1 = other.origin_z + other.depth * 0.5;

        let overlaps_x = ox1.min(rx1) - ox0.max(rx0) > 0.05;
        if overlaps_x {
            if other.origin_z < room.origin_z
                && ((oz1 - rz0).abs() <= NEIGHBOR_PROXIMITY_M
                    || (oz0 < rz0 + 0.05 && oz1 >= rz0 - NEIGHBOR_PROXIMITY_M))
            {
                south_blocked = true;
            }
            if other.origin_z > room.origin_z
                && ((oz0 - rz1).abs() <= NEIGHBOR_PROXIMITY_M
                    || (oz1 > rz1 - 0.05 && oz0 <= rz1 + NEIGHBOR_PROXIMITY_M))
            {
                north_blocked = true;
            }
        }

        let overlaps_z = oz1.min(rz1) - oz0.max(rz0) > 0.05;
        if overlaps_z {
            if other.origin_x < room.origin_x
                && ((ox1 - rx0).abs() <= NEIGHBOR_PROXIMITY_M
                    || (ox0 < rx0 + 0.05 && ox1 >= rx0 - NEIGHBOR_PROXIMITY_M))
            {
                west_blocked = true;
            }
            if other.origin_x > room.origin_x
                && ((ox0 - rx1).abs() <= NEIGHBOR_PROXIMITY_M
                    || (ox1 > rx1 - 0.05 && ox0 <= rx1 + NEIGHBOR_PROXIMITY_M))
            {
                east_blocked = true;
            }
        }
    }

    let (width_z, width_align) = if !south_blocked {
        (rz0 - DIM_OFFSET, egui::Align2::CENTER_TOP)
    } else if !north_blocked {
        (rz1 + DIM_OFFSET, egui::Align2::CENTER_BOTTOM)
    } else {
        (rz0 + DIM_INSET, egui::Align2::CENTER_BOTTOM)
    };

    let (depth_x, depth_align) = if !west_blocked {
        (rx0 - DIM_OFFSET, egui::Align2::RIGHT_CENTER)
    } else if !east_blocked {
        (rx1 + DIM_OFFSET, egui::Align2::LEFT_CENTER)
    } else {
        (rx0 + DIM_INSET, egui::Align2::LEFT_CENTER)
    };

    RoomDimensionAnchors {
        width_z,
        width_align,
        depth_x,
        depth_align,
    }
}

/// Draw technical blueprint lines when Blueprint is active, and room dimensions when enabled.
pub fn draw_blueprint_overlay(
    mut gizmos: Gizmos,
    workflow: Res<WorkflowState>,
    workspace: Res<Workspace>,
    cameras: Query<&OrbitCamera, With<MainCamera>>,
) {
    let blueprint = workflow.blueprint_active();
    let dims = workflow.room_dimensions_active();
    if !blueprint && !dims {
        return;
    }

    if blueprint {
        draw_blueprint_grid(&mut gizmos);
        draw_construction_axes(&mut gizmos, &workspace);

        let cam_dir = cameras
            .single()
            .map(|o| (o.eye() - o.focus).normalize_or_zero())
            .unwrap_or(Vec3::new(-0.5, 0.5, 0.7));

        for room in &workspace.rooms {
            draw_room_wireframe(&mut gizmos, room, cam_dir, workspace.plan_solids.as_ref());
        }
    }

    if dims {
        for room in &workspace.rooms {
            draw_room_dimensions(&mut gizmos, room, &workspace.rooms, blueprint);
        }
    }
}

/// Screen-space dimension / room labels (engineering typography via egui).
pub fn draw_blueprint_labels(
    ctx: &egui::Context,
    workflow: &WorkflowState,
    workspace: &Workspace,
    window: &Window,
    camera: &Camera,
    cam_tf: &GlobalTransform,
) {
    let blueprint = workflow.blueprint_active();
    let dims = workflow.room_dimensions_active();
    if !blueprint && !dims {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("blueprint_labels"),
    ));

    let unit = LengthUnit::Centimeters;
    let label_color = if blueprint {
        egui::Color32::from_rgb(210, 235, 255)
    } else {
        egui::Color32::from_rgb(225, 245, 255)
    };

    for room in &workspace.rooms {
        let rx1 = room.origin_x + room.width * 0.5;
        let rz1 = room.origin_z + room.depth * 0.5;
        let h = room.height;

        // Room name at floor center (only in Blueprint when dedicated floor-label toggle is off)
        if blueprint && !workflow.room_labels_active() {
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
        }

        if !dims {
            continue;
        }

        let anchors = compute_room_dimension_anchors(room, &workspace.rooms);

        // Width label
        let width_pos = Vec3::new(room.origin_x, 0.05, anchors.width_z);
        if let Some(screen) = world_to_egui(camera, cam_tf, window, width_pos) {
            draw_dim_label(
                &painter,
                screen,
                anchors.width_align,
                &format_len(room.width, unit),
                label_color,
                !blueprint,
            );
        }

        // Depth label
        let depth_pos = Vec3::new(anchors.depth_x, 0.05, room.origin_z);
        if let Some(screen) = world_to_egui(camera, cam_tf, window, depth_pos) {
            draw_dim_label(
                &painter,
                screen,
                anchors.depth_align,
                &format_len(room.depth, unit),
                label_color,
                !blueprint,
            );
        }

        // Height label (SE vertical edge mid)
        let height_pos = Vec3::new(rx1 + 0.12, h * 0.5, rz1 + 0.12);
        if let Some(screen) = world_to_egui(camera, cam_tf, window, height_pos) {
            draw_dim_label(
                &painter,
                screen,
                egui::Align2::LEFT_CENTER,
                &format!("H {}", format_len(h, unit)),
                label_color,
                !blueprint,
            );
        }
    }
}

fn draw_dim_label(
    painter: &egui::Painter,
    screen: egui::Pos2,
    align: egui::Align2,
    text: &str,
    fill: egui::Color32,
    with_halo: bool,
) {
    let font = egui::FontId::monospace(10.0);
    if with_halo {
        let halo = egui::Color32::from_rgba_unmultiplied(12, 18, 28, 220);
        for (dx, dy) in [
            (-1.2, 0.0),
            (1.2, 0.0),
            (0.0, -1.2),
            (0.0, 1.2),
            (-1.0, -1.0),
            (1.0, -1.0),
            (-1.0, 1.0),
            (1.0, 1.0),
        ] {
            painter.text(
                screen + egui::vec2(dx, dy),
                align,
                text,
                font.clone(),
                halo,
            );
        }
    }
    painter.text(screen, align, text, font, fill);
}

fn layout_bounds(workspace: &Workspace) -> Option<(f32, f32, f32, f32)> {
    if workspace.rooms.is_empty() {
        return None;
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
    Some((min_x, max_x, min_z, max_z))
}

/// Soft room names centered on each floor when the toggle is on.
pub fn draw_room_floor_labels(
    ctx: &egui::Context,
    workflow: &WorkflowState,
    workspace: &Workspace,
    window: &Window,
    camera: &Camera,
    cam_tf: &GlobalTransform,
) {
    if !workflow.room_labels_active() {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("room_floor_labels"),
    ));

    // High-contrast halo + fill so names stay legible on light and dark floors
    // without looking like solid UI chips.
    let fill = egui::Color32::from_rgba_unmultiplied(252, 252, 255, 230);
    let outline_outer = egui::Color32::from_rgba_unmultiplied(12, 16, 24, 160);
    let outline_inner = egui::Color32::from_rgba_unmultiplied(12, 16, 24, 210);

    for room in &workspace.rooms {
        let name = room.name.trim();
        if name.is_empty() {
            continue;
        }
        let pos = Vec3::new(room.origin_x, 0.06, room.origin_z);
        let Some(screen) = world_to_egui(camera, cam_tf, window, pos) else {
            continue;
        };
        let font = egui::FontId::proportional(16.0);
        // Dual-radius halo (cardinal + diagonal) for readable edges at any zoom.
        for (dx, dy) in [
            (-2.0, 0.0),
            (2.0, 0.0),
            (0.0, -2.0),
            (0.0, 2.0),
            (-1.5, -1.5),
            (1.5, -1.5),
            (-1.5, 1.5),
            (1.5, 1.5),
        ] {
            painter.text(
                screen + egui::vec2(dx, dy),
                egui::Align2::CENTER_CENTER,
                name,
                font.clone(),
                outline_outer,
            );
        }
        for (dx, dy) in [
            (-1.0, 0.0),
            (1.0, 0.0),
            (0.0, -1.0),
            (0.0, 1.0),
            (-1.0, -1.0),
            (1.0, -1.0),
            (-1.0, 1.0),
            (1.0, 1.0),
        ] {
            painter.text(
                screen + egui::vec2(dx, dy),
                egui::Align2::CENTER_CENTER,
                name,
                font.clone(),
                outline_inner,
            );
        }
        painter.text(screen, egui::Align2::CENTER_CENTER, name, font, fill);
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
    let Some((min_x, max_x, min_z, max_z)) = layout_bounds(workspace) else {
        return;
    };
    let cx = (min_x + max_x) * 0.5;
    let cz = (min_z + max_z) * 0.5;
    let pad = 1.5;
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

fn edge_has_physical_wall(
    a: Vec3,
    b: Vec3,
    plan_solids: Option<&PlanSolidGeometry>,
) -> bool {
    let Some(solids) = plan_solids else {
        return true;
    };
    if solids.walls.is_empty() {
        return true;
    }

    const EDGE_EPS: f32 = 0.65;
    const MIN_OVERLAP: f32 = 0.25;

    let horizontal = (a.x - b.x).abs() >= (a.z - b.z).abs();
    if horizontal {
        let edge_z = (a.z + b.z) * 0.5;
        let x0 = a.x.min(b.x);
        let x1 = a.x.max(b.x);
        solids.walls.iter().any(|w| {
            let wx = (w.end.x - w.start.x).abs();
            let wz = (w.end.y - w.start.y).abs();
            if wx < wz {
                return false;
            }
            let mid_z = (w.start.y + w.end.y) * 0.5;
            let overlap = w.start.x.max(w.end.x).min(x1) - w.start.x.min(w.end.x).max(x0);
            (mid_z - edge_z).abs() <= EDGE_EPS && overlap >= MIN_OVERLAP
        })
    } else {
        let edge_x = (a.x + b.x) * 0.5;
        let z0 = a.z.min(b.z);
        let z1 = a.z.max(b.z);
        solids.walls.iter().any(|w| {
            let wx = (w.end.x - w.start.x).abs();
            let wz = (w.end.y - w.start.y).abs();
            if wz < wx {
                return false;
            }
            let mid_x = (w.start.x + w.end.x) * 0.5;
            let overlap = w.start.y.max(w.end.y).min(z1) - w.start.y.min(w.end.y).max(z0);
            (mid_x - edge_x).abs() <= EDGE_EPS && overlap >= MIN_OVERLAP
        })
    }
}

fn draw_room_wireframe(
    gizmos: &mut Gizmos,
    room: &domain::Room,
    cam_dir: Vec3,
    plan_solids: Option<&PlanSolidGeometry>,
) {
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

    for i in 0..4 {
        let a = corners_bot[i];
        let b = corners_bot[(i + 1) % 4];
        if !edge_has_physical_wall(a, b, plan_solids) {
            dashed_line(
                gizmos,
                Vec3::new(a.x, 0.01, a.z),
                Vec3::new(b.x, 0.01, b.z),
                LINE_MATH_BOUNDARY,
                0.14,
                0.10,
            );
            continue;
        }
        let mid = (a + b) * 0.5;
        let outward = Vec3::new(mid.x - ox, 0.0, mid.z - oz).normalize_or_zero();
        let hidden = outward.dot(Vec3::new(cam_dir.x, 0.0, cam_dir.z)) < -0.15;
        if hidden {
            dashed_line(gizmos, a, b, LINE_DASH, 0.12, 0.08);
            dashed_line(
                gizmos,
                corners_top[i],
                corners_top[(i + 1) % 4],
                LINE_DASH,
                0.12,
                0.08,
            );
            dashed_line(gizmos, a, corners_top[i], LINE_DASH, 0.12, 0.08);
        } else {
            gizmos.line(a, b, LINE_WHITE);
            gizmos.line(corners_top[i], corners_top[(i + 1) % 4], LINE_WHITE);
            gizmos.line(a, corners_top[i], LINE_WHITE);
        }
    }
}

fn draw_room_dimensions(
    gizmos: &mut Gizmos,
    room: &domain::Room,
    all_rooms: &[domain::Room],
    blueprint: bool,
) {
    let hw = room.width * 0.5;
    let hd = room.depth * 0.5;
    let ox = room.origin_x;
    let oz = room.origin_z;
    let y = 0.04;
    let color = if blueprint { LINE_CYAN } else { ROOM_DIM_COLOR };
    let anchors = compute_room_dimension_anchors(room, all_rooms);

    let a = Vec3::new(ox - hw, y, anchors.width_z);
    let b = Vec3::new(ox + hw, y, anchors.width_z);
    dimension_line(gizmos, a, b, color);

    let c = Vec3::new(anchors.depth_x, y, oz - hd);
    let d = Vec3::new(anchors.depth_x, y, oz + hd);
    dimension_line(gizmos, c, d, color);

    let e = Vec3::new(ox + hw + 0.15, 0.0, oz + hd + 0.15);
    let f = Vec3::new(ox + hw + 0.15, room.height, oz + hd + 0.15);
    dimension_line(gizmos, e, f, color);
}
