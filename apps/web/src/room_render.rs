//! Sync domain rooms & architectural plan solids → Bevy floor/wall meshes.
//! When `workspace.plan_solids` is present, extrudes exact CAD/AI wall segments and floor slabs
//! (supporting open-plan passages, partial partition walls, and recessed rooms).
//! Wall cutaway hides only EXTERIOR perimeter walls facing the camera in 3D so interior partitions remain visible.

use bevy::prelude::*;
use domain::RoomId;
use editor::ViewMode;
use floorplan::{build_plan_solid_meshes, build_room_meshes_with_neighbors};
use geometry::WallFace;

use crate::MainCamera;
use crate::camera::OrbitCamera;
use crate::mesh_convert::mesh_data_to_bevy;
use crate::workspace::Workspace;

#[derive(Component)]
pub struct RoomVisual {
    #[allow(dead_code)]
    pub room_id: RoomId,
}

#[derive(Component)]
struct RoomFloorPart;

#[derive(Component)]
pub(crate) struct RoomWallPart {
    /// Outward horizontal normal if this is an exterior perimeter wall; `None` for interior partitions
    /// (interior partitions are never hidden by wall cutaway).
    exterior_outward: Option<Vec3>,
}

#[derive(Component)]
pub(crate) struct PlanSolidVisual;

#[derive(Resource, Default)]
pub(crate) struct RenderedGeometryEpoch(u64);

#[derive(Resource, Clone)]
pub(crate) struct RoomMaterials {
    floors: Vec<Handle<StandardMaterial>>,
    wall: Handle<StandardMaterial>,
    wall_cap: Handle<StandardMaterial>,
    door_frame: Handle<StandardMaterial>,
    door_leaf: Handle<StandardMaterial>,
    window_glass: Handle<StandardMaterial>,
}

const FLOOR_PALETTE: [[f32; 3]; 6] = [
    [0.72, 0.64, 0.52],
    [0.62, 0.68, 0.70],
    [0.68, 0.62, 0.58],
    [0.58, 0.66, 0.58],
    [0.70, 0.66, 0.72],
    [0.66, 0.60, 0.52],
];

pub fn setup_room_materials(
    mut commands: Commands,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let floors = FLOOR_PALETTE
        .iter()
        .map(|rgb| {
            materials.add(StandardMaterial {
                base_color: Color::srgb(rgb[0], rgb[1], rgb[2]),
                perceptual_roughness: 0.88,
                metallic: 0.0,
                reflectance: 0.2,
                cull_mode: None,
                double_sided: true,
                ..default()
            })
        })
        .collect();
    let wall = materials.add(StandardMaterial {
        base_color: Color::srgb(0.92, 0.92, 0.94),
        perceptual_roughness: 0.78,
        metallic: 0.0,
        cull_mode: None,
        double_sided: true,
        ..default()
    });
    let wall_cap = materials.add(StandardMaterial {
        base_color: Color::srgb(0.18, 0.20, 0.24),
        perceptual_roughness: 0.65,
        metallic: 0.05,
        cull_mode: None,
        double_sided: true,
        ..default()
    });
    let door_frame = materials.add(StandardMaterial {
        base_color: Color::srgb(0.28, 0.22, 0.16),
        perceptual_roughness: 0.6,
        metallic: 0.05,
        ..default()
    });
    let door_leaf = materials.add(StandardMaterial {
        base_color: Color::srgb(0.68, 0.46, 0.26),
        perceptual_roughness: 0.55,
        metallic: 0.02,
        ..default()
    });
    let window_glass = materials.add(StandardMaterial {
        base_color: Color::srgba(0.45, 0.75, 0.95, 0.42),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 0.15,
        metallic: 0.1,
        cull_mode: None,
        double_sided: true,
        ..default()
    });
    commands.insert_resource(RoomMaterials {
        floors,
        wall,
        wall_cap,
        door_frame,
        door_leaf,
        window_glass,
    });
    commands.init_resource::<RenderedGeometryEpoch>();
}

fn layout_bounds(workspace: &Workspace) -> (f32, f32, f32, f32) {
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
    if let Some(solids) = &workspace.plan_solids {
        for w in &solids.walls {
            min_x = min_x.min(w.start.x).min(w.end.x);
            max_x = max_x.max(w.start.x).max(w.end.x);
            min_z = min_z.min(w.start.y).min(w.end.y);
            max_z = max_z.max(w.start.y).max(w.end.y);
        }
    }
    if min_x > max_x {
        (0.0, 5.0, 0.0, 4.0)
    } else {
        (min_x, max_x, min_z, max_z)
    }
}

pub fn sync_room_geometry(
    mut commands: Commands,
    workspace: Res<Workspace>,
    mut epoch: ResMut<RenderedGeometryEpoch>,
    materials: Res<RoomMaterials>,
    mut meshes: ResMut<Assets<Mesh>>,
    existing_rooms: Query<Entity, With<RoomVisual>>,
    existing_solids: Query<Entity, With<PlanSolidVisual>>,
) {
    if workspace.geometry_epoch == epoch.0 {
        return;
    }
    epoch.0 = workspace.geometry_epoch;

    for entity in &existing_rooms {
        commands.entity(entity).despawn();
    }
    for entity in &existing_solids {
        commands.entity(entity).despawn();
    }

    let (min_x, max_x, min_z, max_z) = layout_bounds(&workspace);
    let eps = 0.25_f32;
    let use_plan_walls = workspace
        .plan_solids
        .as_ref()
        .map(|g| !g.walls.is_empty())
        .unwrap_or(false);

    for (index, room) in workspace.rooms.iter().enumerate() {
        let Ok(built) = build_room_meshes_with_neighbors(room, &workspace.rooms) else {
            bevy::log::warn!("failed to build meshes for room {}", room.id);
            continue;
        };

        let floor_mat = materials
            .floors
            .get(index % materials.floors.len())
            .cloned()
            .unwrap_or_else(|| materials.floors[0].clone());

        let root = commands
            .spawn((
                Name::new(format!("Room:{}", room.name)),
                RoomVisual { room_id: room.id },
                Transform::from_xyz(room.origin_x, 0.0, room.origin_z),
                Visibility::default(),
            ))
            .id();

        let rx0 = room.origin_x - room.width * 0.5;
        let rx1 = room.origin_x + room.width * 0.5;
        let rz0 = room.origin_z - room.depth * 0.5;
        let rz1 = room.origin_z + room.depth * 0.5;

        commands.entity(root).with_children(|parent| {
            let floor_mesh = meshes.add(mesh_data_to_bevy(&built.floor));
            parent.spawn((
                Name::new("Floor"),
                RoomFloorPart,
                Mesh3d(floor_mesh),
                MeshMaterial3d(floor_mat),
                Transform::from_xyz(0.0, 0.002 * (index as f32), 0.0),
            ));

            if !use_plan_walls {
                for (face, wall_mesh) in &built.walls {
                    let exterior_outward = match face {
                        WallFace::South if (rz0 - min_z).abs() <= eps => Some(-Vec3::Z),
                        WallFace::North if (rz1 - max_z).abs() <= eps => Some(Vec3::Z),
                        WallFace::West if (rx0 - min_x).abs() <= eps => Some(-Vec3::X),
                        WallFace::East if (rx1 - max_x).abs() <= eps => Some(Vec3::X),
                        _ => None,
                    };
                    let handle = meshes.add(mesh_data_to_bevy(wall_mesh));
                    parent.spawn((
                        Name::new(format!("Wall:{face:?}")),
                        RoomWallPart { exterior_outward },
                        Mesh3d(handle),
                        MeshMaterial3d(materials.wall.clone()),
                        Transform::default(),
                        Visibility::Inherited,
                    ));
                }
            }
        });
    }

    if let Some(solids) = workspace.plan_solids.as_ref() {
        if let Ok(built) = build_plan_solid_meshes(&solids.walls, &solids.slabs) {
            let root = commands
                .spawn((
                    Name::new("PlanSolids"),
                    PlanSolidVisual,
                    Transform::default(),
                    Visibility::default(),
                ))
                .id();
            commands.entity(root).with_children(|parent| {
                for (i, (wall_spec, wall_mesh)) in
                    solids.walls.iter().zip(built.walls.iter()).enumerate()
                {
                    let mid = (wall_spec.start + wall_spec.end) * 0.5;
                    let dx = (wall_spec.end.x - wall_spec.start.x).abs();
                    let dz = (wall_spec.end.y - wall_spec.start.y).abs();
                    let exterior_outward = if dx >= dz {
                        if (mid.y - min_z).abs() <= eps {
                            Some(-Vec3::Z)
                        } else if (mid.y - max_z).abs() <= eps {
                            Some(Vec3::Z)
                        } else {
                            None
                        }
                    } else if (mid.x - min_x).abs() <= eps {
                        Some(-Vec3::X)
                    } else if (mid.x - max_x).abs() <= eps {
                        Some(Vec3::X)
                    } else {
                        None
                    };

                    let handle = meshes.add(mesh_data_to_bevy(wall_mesh));

                    // Prepare architectural dark top-of-wall cap + 3D door frames/leaves and window panes
                    let wall_vec = wall_spec.end - wall_spec.start;
                    let wall_len = wall_vec.length();
                    let mut opening_parts: Vec<(Handle<Mesh>, Handle<StandardMaterial>, Transform)> = Vec::new();
                    let mut cap_entry: Option<(Handle<Mesh>, Handle<StandardMaterial>, Transform)> = None;

                    if wall_len > 0.05 {
                        let dir2 = wall_vec / wall_len;
                        let yaw = -dir2.y.atan2(dir2.x);
                        let cap_mesh = meshes.add(Cuboid::new(
                            wall_len + wall_spec.thickness,
                            0.025,
                            wall_spec.thickness * 0.96,
                        ));
                        cap_entry = Some((
                            cap_mesh,
                            materials.wall_cap.clone(),
                            Transform::from_xyz(mid.x, wall_spec.height + 0.012, mid.y)
                                .with_rotation(Quat::from_rotation_y(yaw)),
                        ));

                        let wall_frame = materials.door_frame.clone();
                        let door_leaf_mat = materials.door_leaf.clone();
                        let glass_mat = materials.window_glass.clone();
                        let start = wall_spec.start;
                        let thickness = wall_spec.thickness;

                        for o in &wall_spec.openings {
                            let along_center = o.along + o.width * 0.5;
                            let center2 = start + dir2 * along_center;
                            let post_t = 0.045_f32;
                            let frame_depth = thickness + 0.02;

                            // Left jamb, right jamb, and top header frame
                            let jamb_h = o.height;
                            let jamb_y = o.sill + jamb_h * 0.5;
                            let left2 = start + dir2 * (o.along + post_t * 0.5);
                            let right2 = start + dir2 * (o.along + o.width - post_t * 0.5);
                            let jamb_mesh = meshes.add(Cuboid::new(post_t, jamb_h, frame_depth));
                            opening_parts.push((
                                jamb_mesh.clone(),
                                wall_frame.clone(),
                                Transform::from_xyz(left2.x, jamb_y, left2.y)
                                    .with_rotation(Quat::from_rotation_y(yaw)),
                            ));
                            opening_parts.push((
                                jamb_mesh,
                                wall_frame.clone(),
                                Transform::from_xyz(right2.x, jamb_y, right2.y)
                                    .with_rotation(Quat::from_rotation_y(yaw)),
                            ));
                            let header_mesh = meshes.add(Cuboid::new(o.width, post_t, frame_depth));
                            opening_parts.push((
                                header_mesh,
                                wall_frame.clone(),
                                Transform::from_xyz(center2.x, o.sill + o.height - post_t * 0.5, center2.y)
                                    .with_rotation(Quat::from_rotation_y(yaw)),
                            ));

                            if o.sill < 0.05 && o.width < 1.25 {
                                // Single interior/entrance door: wooden threshold + slightly ajar door leaf (18 deg)
                                let thresh_mesh = meshes.add(Cuboid::new(o.width, 0.018, frame_depth));
                                opening_parts.push((
                                    thresh_mesh,
                                    door_leaf_mat.clone(),
                                    Transform::from_xyz(center2.x, 0.01, center2.y)
                                        .with_rotation(Quat::from_rotation_y(yaw)),
                                ));
                                let leaf_w = (o.width - post_t * 2.0).max(0.35);
                                let leaf_h = (o.height - post_t).max(1.8);
                                let leaf_t = 0.04_f32;
                                let hinge2 = start + dir2 * (o.along + post_t);
                                let swing_angle = yaw + 0.28_f32;
                                let leaf_cx = hinge2.x + swing_angle.cos() * (leaf_w * 0.5);
                                let leaf_cz = hinge2.y - swing_angle.sin() * (leaf_w * 0.5);
                                let leaf_mesh = meshes.add(Cuboid::new(leaf_w, leaf_h, leaf_t));
                                opening_parts.push((
                                    leaf_mesh,
                                    door_leaf_mat.clone(),
                                    Transform::from_xyz(leaf_cx, leaf_h * 0.5, leaf_cz)
                                        .with_rotation(Quat::from_rotation_y(swing_angle)),
                                ));
                            } else {
                                // Window or wide glazed balcony door: sill/bottom rail + central mullion + glass pane
                                let sill_mesh = meshes.add(Cuboid::new(o.width, post_t, frame_depth));
                                opening_parts.push((
                                    sill_mesh,
                                    wall_frame.clone(),
                                    Transform::from_xyz(center2.x, o.sill + post_t * 0.5, center2.y)
                                        .with_rotation(Quat::from_rotation_y(yaw)),
                                ));
                                if o.width >= 1.2 {
                                    let mullion_mesh = meshes.add(Cuboid::new(post_t * 0.8, o.height, frame_depth * 0.8));
                                    opening_parts.push((
                                        mullion_mesh,
                                        wall_frame.clone(),
                                        Transform::from_xyz(center2.x, o.sill + o.height * 0.5, center2.y)
                                            .with_rotation(Quat::from_rotation_y(yaw)),
                                    ));
                                }
                                let pane_mesh = meshes.add(Cuboid::new(
                                    (o.width - post_t * 2.0).max(0.2),
                                    (o.height - post_t * 2.0).max(0.2),
                                    0.015,
                                ));
                                opening_parts.push((
                                    pane_mesh,
                                    glass_mat.clone(),
                                    Transform::from_xyz(center2.x, o.sill + o.height * 0.5, center2.y)
                                        .with_rotation(Quat::from_rotation_y(yaw)),
                                ));
                            }
                        }
                    }

                    parent
                        .spawn((
                            Name::new(format!("SolidWall:{i}")),
                            RoomWallPart { exterior_outward },
                            Mesh3d(handle),
                            MeshMaterial3d(materials.wall.clone()),
                            Transform::default(),
                            Visibility::Inherited,
                        ))
                        .with_children(|wparent| {
                            if let Some((cap_m, cap_mat, cap_tf)) = cap_entry {
                                wparent.spawn((
                                    Name::new("WallCap"),
                                    Mesh3d(cap_m),
                                    MeshMaterial3d(cap_mat),
                                    cap_tf,
                                ));
                            }
                            for (m, mat, tf) in opening_parts {
                                wparent.spawn((Mesh3d(m), MeshMaterial3d(mat), tf));
                            }
                        });
                }

                // Continuous rectangular base floor under the entire apartment footprint
                let base_w = (max_x - min_x).max(1.0);
                let base_d = (max_z - min_z).max(1.0);
                let base_mesh = meshes.add(Cuboid::new(base_w, 0.02, base_d));
                parent.spawn((
                    Name::new("BaseApartmentSlab"),
                    RoomFloorPart,
                    Mesh3d(base_mesh),
                    MeshMaterial3d(materials.floors[0].clone()),
                    Transform::from_xyz(
                        (min_x + max_x) * 0.5,
                        -0.012,
                        (min_z + max_z) * 0.5,
                    ),
                ));
            });
        }
    }
}

/// Lower only exterior perimeter walls facing the camera in 3D when cutaway is enabled
/// (to a 35 cm low plinth wall so the full perimeter & entrance door remain clearly visible).
/// Interior partition walls stay at full height so room divisions are always clear.
pub fn sync_wall_cutaway(
    workspace: Res<Workspace>,
    cameras: Query<&OrbitCamera, With<MainCamera>>,
    mut walls: Query<(&RoomWallPart, &mut Visibility, &mut Transform)>,
) {
    let cutaway =
        workspace.editor.wall_cutaway && workspace.editor.view_mode == ViewMode::Perspective3D;
    let cam_dir = cameras
        .single()
        .map(|orbit| (orbit.eye() - orbit.focus).normalize_or_zero())
        .unwrap_or(Vec3::new(-0.5, 0.5, 0.7));

    for (part, mut visibility, mut transform) in &mut walls {
        let lower = cutaway
            && part
                .exterior_outward
                .map(|n| n.dot(cam_dir) > 0.25)
                .unwrap_or(false);
        *visibility = Visibility::Inherited;
        transform.scale.y = if lower { 0.14 } else { 1.0 };
    }
}
