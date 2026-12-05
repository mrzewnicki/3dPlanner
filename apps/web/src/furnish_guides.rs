//! Furnish-stage measurement guides while dragging or arrow-nudging furniture.

use bevy::prelude::*;
use bevy_egui::egui;
use collision::{GuideKind, GuideSegment, measurement_guides_with_context};
use domain::{EntityId, LengthUnit};

use crate::measurement_draw::{
    GUIDE_ALIGNMENT, GUIDE_FURNITURE, GUIDE_ROOM_BOUNDARY, GUIDE_SNAPPED, GUIDE_WALL,
    alignment_guide_line, dashed_dimension_line, dimension_line, format_len, world_to_egui,
};
use crate::picking::{DragSession, NudgeGuideSession};
use crate::workflow::{WorkflowStage, WorkflowState};
use crate::workspace::Workspace;

const GUIDE_Y: f32 = 0.03;
const SNAP_HIGHLIGHT_EPS: f32 = 0.02;

fn guide_furniture_id(
    drag: &DragSession,
    nudge: &NudgeGuideSession,
    workspace: &Workspace,
    now_secs: f64,
) -> Option<EntityId> {
    if drag.active {
        return drag.starts.first().map(|(id, _)| *id);
    }
    if nudge.active(now_secs) {
        if let Some(id) = workspace.editor.selected_furniture {
            return Some(id);
        }
        return workspace.editor.selection.first().copied();
    }
    None
}

fn active_guides(
    drag: &DragSession,
    nudge: &NudgeGuideSession,
    workspace: &Workspace,
    now_secs: f64,
) -> Vec<GuideSegment> {
    if !workspace.editor.snap.show_guides {
        return Vec::new();
    }
    let Some(id) = guide_furniture_id(drag, nudge, workspace, now_secs) else {
        return Vec::new();
    };
    let Some(instance) = workspace.furniture.iter().find(|f| f.id == id) else {
        return Vec::new();
    };
    let walk_walls = workspace.walk_walls();
    let align_eps = if workspace.editor.snap.furniture_align {
        SNAP_HIGHLIGHT_EPS
    } else {
        0.015
    };
    measurement_guides_with_context(
        instance,
        &workspace.rooms,
        walk_walls.as_deref(),
        &workspace.furniture,
        align_eps,
    )
    .into_iter()
    .filter(|seg| match seg.kind {
        GuideKind::RoomBoundary => workspace.editor.snap.show_room_boundary_guides,
        GuideKind::FurnitureAlignment => workspace.editor.snap.show_alignment_guides,
        GuideKind::Wall | GuideKind::Furniture => true,
    })
    .collect()
}

fn guide_color(seg: &GuideSegment) -> Color {
    if seg.kind == GuideKind::FurnitureAlignment {
        return GUIDE_ALIGNMENT;
    }
    if seg.distance_m <= SNAP_HIGHLIGHT_EPS {
        return GUIDE_SNAPPED;
    }
    match seg.kind {
        GuideKind::Wall => GUIDE_WALL,
        GuideKind::RoomBoundary => GUIDE_ROOM_BOUNDARY,
        GuideKind::Furniture => GUIDE_FURNITURE,
        GuideKind::FurnitureAlignment => GUIDE_ALIGNMENT,
    }
}

fn segment_to_world(seg: &GuideSegment) -> (Vec3, Vec3) {
    (
        Vec3::new(seg.a.x, GUIDE_Y, seg.a.y),
        Vec3::new(seg.b.x, GUIDE_Y, seg.b.y),
    )
}

/// World-space dimension lines for the actively dragged / nudged furniture piece.
pub fn draw_furnish_measurement_guides(
    mut gizmos: Gizmos,
    workflow: Res<WorkflowState>,
    drag: Res<DragSession>,
    nudge: Res<NudgeGuideSession>,
    time: Res<Time>,
    workspace: Res<Workspace>,
) {
    if workflow.stage != WorkflowStage::Furnish {
        return;
    }
    for seg in active_guides(&drag, &nudge, &workspace, time.elapsed_secs_f64()) {
        let (a, b) = segment_to_world(&seg);
        let color = guide_color(&seg);
        match seg.kind {
            GuideKind::Wall | GuideKind::Furniture => dimension_line(&mut gizmos, a, b, color),
            GuideKind::RoomBoundary => dashed_dimension_line(&mut gizmos, a, b, color),
            GuideKind::FurnitureAlignment => alignment_guide_line(&mut gizmos, a, b, color),
        }
    }
}

/// Screen-space cm labels at guide midpoints.
pub fn draw_furnish_guide_labels(
    ctx: &egui::Context,
    workflow: &WorkflowState,
    drag: &DragSession,
    nudge: &NudgeGuideSession,
    now_secs: f64,
    workspace: &Workspace,
    window: &Window,
    camera: &Camera,
    cam_tf: &GlobalTransform,
) {
    if workflow.stage != WorkflowStage::Furnish {
        return;
    }
    let guides = active_guides(drag, nudge, workspace, now_secs);
    if guides.is_empty() {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("furnish_guide_labels"),
    ));

    let unit = LengthUnit::Centimeters;
    let wall_color = egui::Color32::from_rgb(180, 230, 255);
    let boundary_color = egui::Color32::from_rgb(205, 180, 255);
    let furniture_color = egui::Color32::from_rgb(255, 210, 140);
    let snapped_color = egui::Color32::from_rgb(140, 255, 180);

    for seg in guides {
        if seg.kind == GuideKind::FurnitureAlignment {
            continue;
        }
        let (a, b) = segment_to_world(&seg);
        let mid = (a + b) * 0.5;
        let Some(screen) = world_to_egui(camera, cam_tf, window, mid) else {
            continue;
        };
        let color = if seg.distance_m <= SNAP_HIGHLIGHT_EPS {
            snapped_color
        } else {
            match seg.kind {
                GuideKind::Wall => wall_color,
                GuideKind::RoomBoundary => boundary_color,
                GuideKind::Furniture => furniture_color,
                GuideKind::FurnitureAlignment => boundary_color,
            }
        };
        let label = match seg.kind {
            GuideKind::RoomBoundary => format!("{} (strefa)", format_len(seg.distance_m, unit)),
            _ => format_len(seg.distance_m, unit),
        };
        painter.text(
            screen,
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(11.0),
            color,
        );
    }
}
