//! Shared world-space dimension drawing and screen-space length labels.
//! Used by Layout Blueprint and Furnish measurement guides.

use bevy::prelude::*;
use bevy_egui::egui;
use domain::LengthUnit;

pub const LINE_WHITE: Color = Color::srgb(0.92, 0.97, 1.0);
pub const LINE_CYAN: Color = Color::srgb(0.55, 0.82, 0.98);
pub const LINE_DIM: Color = Color::srgba(0.45, 0.70, 0.92, 0.35);
pub const LINE_DASH: Color = Color::srgba(0.70, 0.88, 1.0, 0.55);

/// Semi-transparent wall clearance guides while dragging furniture.
pub const GUIDE_WALL: Color = Color::srgba(0.55, 0.85, 1.0, 0.45);
/// Semi-transparent mathematical room boundary clearance guides (dashed).
pub const GUIDE_ROOM_BOUNDARY: Color = Color::srgba(0.72, 0.58, 1.0, 0.60);
/// Semi-transparent furniture-to-furniture clearance guides.
pub const GUIDE_FURNITURE: Color = Color::srgba(1.0, 0.78, 0.35, 0.45);
/// Collinear furniture edge alignment guide line color.
pub const GUIDE_ALIGNMENT: Color = Color::srgba(0.30, 0.95, 0.78, 0.65);
/// Stronger guide when gap is near zero / snapped.
pub const GUIDE_SNAPPED: Color = Color::srgba(0.35, 1.0, 0.55, 0.70);
/// Room dimension line color readable in both standard 2D/3D and Blueprint views.
pub const ROOM_DIM_COLOR: Color = Color::srgba(0.20, 0.58, 0.88, 0.90);
/// Dashed mathematical room boundary line in Blueprint when physical plan solids exist.
pub const LINE_MATH_BOUNDARY: Color = Color::srgba(0.68, 0.58, 0.95, 0.50);

pub fn world_to_egui(
    camera: &Camera,
    cam_tf: &GlobalTransform,
    window: &Window,
    world: Vec3,
) -> Option<egui::Pos2> {
    let viewport = camera.world_to_viewport(cam_tf, world).ok()?;
    let scale = window.scale_factor();
    Some(egui::pos2(viewport.x / scale, viewport.y / scale))
}

pub fn format_len(meters: f32, unit: LengthUnit) -> String {
    let v = unit.from_meters(meters);
    match unit {
        LengthUnit::Millimeters => format!("{:.0} mm", v),
        LengthUnit::Centimeters => format!("{:.0} cm", v),
        _ => format!("{:.2} {}", v, unit.label()),
    }
}

pub fn dimension_line(gizmos: &mut Gizmos, a: Vec3, b: Vec3, color: Color) {
    let dir = b - a;
    let len = dir.length();
    if len < 1e-4 {
        return;
    }
    let n = dir / len;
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
    gizmos.line(a - ortho * tick, a + ortho * tick, color);
    gizmos.line(b - ortho * tick, b + ortho * tick, color);
}

pub fn dashed_dimension_line(gizmos: &mut Gizmos, a: Vec3, b: Vec3, color: Color) {
    let dir = b - a;
    let len = dir.length();
    if len < 1e-4 {
        return;
    }
    let n = dir / len;
    let tick = 0.08;
    let ortho = if n.y.abs() > 0.9 {
        Vec3::X
    } else {
        Vec3::Y.cross(n).normalize_or_zero()
    };
    let arrow = n * tick;
    dashed_line(gizmos, a, b, color, 0.10, 0.07);
    gizmos.line(a, a + arrow + ortho * tick * 0.5, color);
    gizmos.line(a, a + arrow - ortho * tick * 0.5, color);
    gizmos.line(b, b - arrow + ortho * tick * 0.5, color);
    gizmos.line(b, b - arrow - ortho * tick * 0.5, color);
    gizmos.line(a - ortho * tick, a + ortho * tick, color);
    gizmos.line(b - ortho * tick, b + ortho * tick, color);
}

pub fn alignment_guide_line(gizmos: &mut Gizmos, a: Vec3, b: Vec3, color: Color) {
    let dir = b - a;
    let len = dir.length();
    if len < 1e-4 {
        return;
    }
    let n = dir / len;
    let tick = 0.05;
    let ortho = if n.y.abs() > 0.9 {
        Vec3::X
    } else {
        Vec3::Y.cross(n).normalize_or_zero()
    };
    dashed_line(gizmos, a, b, color, 0.08, 0.06);
    gizmos.line(a - ortho * tick, a + ortho * tick, color);
    gizmos.line(b - ortho * tick, b + ortho * tick, color);
}

pub fn dashed_line(gizmos: &mut Gizmos, a: Vec3, b: Vec3, color: Color, dash: f32, gap: f32) {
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
