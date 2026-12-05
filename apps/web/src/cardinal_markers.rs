//! Flat cardinal letters (N/E/S/W) on the floor around the layout.

use bevy::prelude::*;
use domain::WallSide;
use geometry::MeshData;
use glam::Vec3 as GVec3;

use crate::mesh_convert::mesh_data_to_bevy;
use crate::workflow::{WorkflowStage, WorkflowState};
use crate::workspace::Workspace;

const LETTER_HEIGHT_M: f32 = 2.4;
const FLOOR_Y: f32 = 0.03;
/// Extra clearance beyond layout half-extent (meters).
const EDGE_PAD_M: f32 = 4.5;
const EDGE_PAD_FRAC: f32 = 0.45;

#[derive(Component)]
pub(crate) struct CardinalMarker {
    true_dir: WallSide,
}

pub fn setup_cardinal_markers(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let north_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.86, 0.22, 0.22),
        unlit: true,
        cull_mode: None,
        ..default()
    });
    let other_mat = materials.add(StandardMaterial {
        base_color: Color::srgba(0.92, 0.94, 0.98, 0.95),
        unlit: true,
        cull_mode: None,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });

    for (true_dir, mesh_data, mat) in [
        (WallSide::North, letter_n(), north_mat),
        (WallSide::East, letter_e(), other_mat.clone()),
        (WallSide::South, letter_s(), other_mat.clone()),
        (WallSide::West, letter_w(), other_mat),
    ] {
        commands.spawn((
            Name::new(format!("Cardinal{}", true_dir.label())),
            CardinalMarker { true_dir },
            Mesh3d(meshes.add(mesh_data_to_bevy(&mesh_data))),
            MeshMaterial3d(mat),
            Transform::from_xyz(0.0, FLOOR_Y, 0.0),
            Visibility::Hidden,
        ));
    }
}

pub fn sync_cardinal_markers(
    workspace: Res<Workspace>,
    workflow: Res<WorkflowState>,
    mut markers: Query<(&CardinalMarker, &mut Transform, &mut Visibility)>,
) {
    let show = workflow.stage != WorkflowStage::Journey;
    let bounds = layout_bounds(&workspace);

    for (marker, mut transform, mut visibility) in &mut markers {
        let Some((min_x, max_x, min_z, max_z)) = bounds else {
            *visibility = Visibility::Hidden;
            continue;
        };
        if !show {
            *visibility = Visibility::Hidden;
            continue;
        }

        let cx = (min_x + max_x) * 0.5;
        let cz = (min_z + max_z) * 0.5;
        let half_w = ((max_x - min_x) * 0.5).max(1.0);
        let half_d = ((max_z - min_z) * 0.5).max(1.0);
        let pad_x = half_w * EDGE_PAD_FRAC + EDGE_PAD_M;
        let pad_z = half_d * EDGE_PAD_FRAC + EDGE_PAD_M;

        let geo = WallSide::from_true_cardinal(marker.true_dir, workspace.north_face);
        let (pos, outward) = match geo {
            WallSide::North => (Vec3::new(cx, FLOOR_Y, max_z + pad_z), Vec3::Z),
            WallSide::South => (Vec3::new(cx, FLOOR_Y, min_z - pad_z), -Vec3::Z),
            WallSide::East => (Vec3::new(max_x + pad_x, FLOOR_Y, cz), Vec3::X),
            WallSide::West => (Vec3::new(min_x - pad_x, FLOOR_Y, cz), -Vec3::X),
        };

        // Letter local +Z is the glyph "up"; align it with outward so the letter
        // sits flat on XZ and reads correctly from above.
        let yaw = outward.x.atan2(outward.z);
        *transform = Transform {
            translation: pos,
            rotation: Quat::from_rotation_y(yaw),
            scale: Vec3::splat(LETTER_HEIGHT_M),
        };
        *visibility = Visibility::Inherited;
    }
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

/// Flat quad on XZ (Y = 0), CCW from above (+Y normal).
fn flat_quad(mesh: &mut MeshData, x0: f32, z0: f32, x1: f32, z1: f32) {
    mesh.push_quad(
        GVec3::new(x0, 0.0, z0),
        GVec3::new(x1, 0.0, z0),
        GVec3::new(x1, 0.0, z1),
        GVec3::new(x0, 0.0, z1),
        GVec3::Y,
    );
}

fn letter_n() -> MeshData {
    let mut m = MeshData::new();
    let t = 0.16;
    flat_quad(&mut m, -0.38, -0.5, -0.38 + t, 0.5);
    flat_quad(&mut m, 0.38 - t, -0.5, 0.38, 0.5);
    let steps = 8;
    for i in 0..steps {
        let u0 = i as f32 / steps as f32;
        let u1 = (i + 1) as f32 / steps as f32;
        let x0 = -0.38 + t + u0 * (0.76 - 2.0 * t);
        let x1 = -0.38 + t + u1 * (0.76 - 2.0 * t);
        let z0 = 0.5 - u0;
        let z1 = 0.5 - u1;
        let dx = x1 - x0;
        let dz = z1 - z0;
        let len = (dx * dx + dz * dz).sqrt().max(1e-4);
        let nx = -dz / len * (t * 0.5);
        let nz = dx / len * (t * 0.5);
        m.push_quad(
            GVec3::new(x0 - nx, 0.0, z0 - nz),
            GVec3::new(x0 + nx, 0.0, z0 + nz),
            GVec3::new(x1 + nx, 0.0, z1 + nz),
            GVec3::new(x1 - nx, 0.0, z1 - nz),
            GVec3::Y,
        );
    }
    m
}

fn letter_e() -> MeshData {
    let mut m = MeshData::new();
    let t = 0.16;
    flat_quad(&mut m, -0.36, -0.5, -0.36 + t, 0.5);
    flat_quad(&mut m, -0.36, 0.5 - t, 0.36, 0.5);
    flat_quad(&mut m, -0.36, -t * 0.5, 0.22, t * 0.5);
    flat_quad(&mut m, -0.36, -0.5, 0.36, -0.5 + t);
    m
}

fn letter_s() -> MeshData {
    let mut m = MeshData::new();
    let t = 0.15;
    flat_quad(&mut m, -0.34, 0.5 - t, 0.34, 0.5);
    flat_quad(&mut m, -0.34, 0.05, -0.34 + t, 0.5);
    flat_quad(&mut m, -0.34, -t * 0.5, 0.34, t * 0.5);
    flat_quad(&mut m, 0.34 - t, -0.5, 0.34, -0.05);
    flat_quad(&mut m, -0.34, -0.5, 0.34, -0.5 + t);
    m
}

fn letter_w() -> MeshData {
    let mut m = MeshData::new();
    let t = 0.13_f32;
    let strokes: [((f32, f32), (f32, f32)); 4] = [
        ((-0.42, 0.5), (-0.18, -0.5)),
        ((-0.18, -0.5), (0.0, 0.18)),
        ((0.0, 0.18), (0.18, -0.5)),
        ((0.18, -0.5), (0.42, 0.5)),
    ];
    for ((x0, z0), (x1, z1)) in strokes {
        let dx = x1 - x0;
        let dz = z1 - z0;
        let len = (dx * dx + dz * dz).sqrt().max(1e-4);
        let nx = -dz / len * (t * 0.5);
        let nz = dx / len * (t * 0.5);
        m.push_quad(
            GVec3::new(x0 - nx, 0.0, z0 - nz),
            GVec3::new(x0 + nx, 0.0, z0 + nz),
            GVec3::new(x1 + nx, 0.0, z1 + nz),
            GVec3::new(x1 - nx, 0.0, z1 - nz),
            GVec3::Y,
        );
    }
    m
}
