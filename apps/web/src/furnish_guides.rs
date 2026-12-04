//! Furnish-stage measurement guides while dragging or arrow-nudging furniture.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_egui::egui;
use collision::{GuideKind, GuideSegment, measurement_guides};
use domain::{EntityId, LengthUnit};

use crate::MainCamera;
use crate::measurement_draw::{
    GUIDE_FURNITURE, GUIDE_SNAPPED, GUIDE_WALL, dimension_line, format_len, world_to_egui,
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
    let Some(room) = workspace.rooms.iter().find(|r| r.id == instance.room_id) else {
        return Vec::new();
    };
    measurement_guides(instance, room, &workspace.furniture)
}

fn guide_color(seg: &GuideSegment) -> Color {
    if seg.distance_m <= SNAP_HIGHLIGHT_EPS {
        return GUIDE_SNAPPED;
    }
    match seg.kind {
        GuideKind::Wall => GUIDE_WALL,
        GuideKind::Furniture => GUIDE_FURNITURE,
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
        dimension_line(&mut gizmos, a, b, guide_color(&seg));
    }
}

/// Screen-space cm labels at guide midpoints.
pub fn draw_furnish_guide_labels(
    mut contexts: bevy_egui::EguiContexts,
    workflow: Res<WorkflowState>,
    drag: Res<DragSession>,
    nudge: Res<NudgeGuideSession>,
    time: Res<Time>,
    workspace: Res<Workspace>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
) -> Result {
    if workflow.stage != WorkflowStage::Furnish {
        return Ok(());
    }
    let guides = active_guides(&drag, &nudge, &workspace, time.elapsed_secs_f64());
    if guides.is_empty() {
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
        egui::Id::new("furnish_guide_labels"),
    ));

    let unit = LengthUnit::Centimeters;
    let wall_color = egui::Color32::from_rgb(180, 230, 255);
    let furniture_color = egui::Color32::from_rgb(255, 210, 140);
    let snapped_color = egui::Color32::from_rgb(140, 255, 180);

    for seg in guides {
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
                GuideKind::Furniture => furniture_color,
            }
        };
        painter.text(
            screen,
            egui::Align2::CENTER_CENTER,
            format_len(seg.distance_m, unit),
            egui::FontId::monospace(11.0),
            color,
        );
    }

    Ok(())
}
