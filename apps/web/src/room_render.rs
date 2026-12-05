//! Sync domain rooms & architectural plan solids → Bevy floor/wall/ceiling meshes.
//! When `workspace.plan_solids` is present, extrudes exact CAD/AI wall segments and floor slabs
//! (supporting open-plan passages, partial partition walls, and recessed rooms).
//! Wall cutaway hides only EXTERIOR perimeter walls facing the camera in 3D so interior partitions remain visible.

use bevy::prelude::*;
use domain::{RoomId, SurfaceKind, WallSide};
use editor::ViewMode;
use floorplan::{build_plan_solid_meshes, build_room_meshes_with_neighbors};
use geometry::WallFace;
use std::collections::HashMap;

use crate::MainCamera;
use crate::camera::OrbitCamera;
use crate::mesh_convert::mesh_data_to_bevy;
use crate::surface_materials::{
    CLEAR_COLOR_BLUEPRINT, CLEAR_COLOR_NORMAL, SharedRoomMaterialKind, TEXTURE_PRESETS,
    decode_texture_image, finish_to_material, generate_preset_image, preset_texture_key,
    wall_face_to_side, wall_side_to_kind, write_shared_room_material,
};
use crate::print_export::PrintExportState;
use crate::workflow::{WorkflowStage, WorkflowState};
use crate::workspace::Workspace;

#[derive(Component)]
pub struct RoomVisual {
    #[allow(dead_code)]
    pub room_id: RoomId,
}

#[derive(Component)]
pub struct SurfacePickTarget {
    pub room_id: RoomId,
    pub kind: SurfaceKind,
}

#[derive(Component)]
struct RoomFloorPart;

#[derive(Component)]
pub(crate) struct RoomCeilingPart;

#[derive(Component)]
pub(crate) struct RoomWallPart {
    /// Outward horizontal normal if this is an exterior perimeter wall; `None` for interior partitions
    /// (interior partitions are never hidden by wall cutaway).
    exterior_outward: Option<Vec3>,
}

/// Hinged door leaf — swung ajar in editor modes, fully open in Journey.
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct DoorLeaf {
    pub hinge_x: f32,
    pub hinge_z: f32,
    pub leaf_w: f32,
    pub leaf_h: f32,
    pub wall_yaw: f32,
}

impl DoorLeaf {
    /// Slightly ajar pose used outside Journey.
    pub const SWING_AJAR: f32 = 0.28;
    /// Fully open (~90°) so walkers can pass in Journey.
    pub const SWING_OPEN: f32 = std::f32::consts::FRAC_PI_2;

    pub fn transform_for_swing(self, swing_offset: f32) -> Transform {
        let swing = self.wall_yaw + swing_offset;
        let leaf_cx = self.hinge_x + swing.cos() * (self.leaf_w * 0.5);
        let leaf_cz = self.hinge_z - swing.sin() * (self.leaf_w * 0.5);
        Transform::from_xyz(leaf_cx, self.leaf_h * 0.5, leaf_cz)
            .with_rotation(Quat::from_rotation_y(swing))
    }
}

#[derive(Component)]
pub(crate) struct PlanSolidVisual;

#[derive(Resource, Default)]
pub(crate) struct RenderedGeometryEpoch(u64);

#[derive(Resource, Default)]
pub(crate) struct RenderedMaterialsEpoch(u64);

#[derive(Resource, Default)]
pub(crate) struct AppliedBlueprintStyle(bool);

#[derive(Resource, Default)]
pub(crate) struct TextureHandleCache {
    pub handles: HashMap<String, Handle<Image>>,
}

#[derive(Resource, Clone)]
pub(crate) struct RoomMaterials {
    wall_cap: Handle<StandardMaterial>,
    door_frame: Handle<StandardMaterial>,
    door_leaf: Handle<StandardMaterial>,
    window_glass: Handle<StandardMaterial>,
    /// Fallback when a finish material is missing.
    default_wall: Handle<StandardMaterial>,
    default_floor: Handle<StandardMaterial>,
}

pub fn setup_room_materials(
    mut commands: Commands,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let default_wall = materials.add(StandardMaterial {
        base_color: Color::srgb(0.92, 0.92, 0.94),
        perceptual_roughness: 0.78,
        metallic: 0.0,
        cull_mode: None,
        double_sided: true,
        ..default()
    });
    let default_floor = materials.add(StandardMaterial {
        base_color: Color::srgb(0.92, 0.92, 0.94),
        perceptual_roughness: 0.78,
        metallic: 0.0,
        reflectance: 0.2,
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
        wall_cap,
        door_frame,
        door_leaf,
        window_glass,
        default_wall,
        default_floor,
    });
    commands.init_resource::<RenderedGeometryEpoch>();
    commands.init_resource::<RenderedMaterialsEpoch>();
    commands.init_resource::<AppliedBlueprintStyle>();
    commands.init_resource::<TextureHandleCache>();
}

fn apply_room_materials_style(
    room_mats: &RoomMaterials,
    materials: &mut Assets<StandardMaterial>,
    blueprint: bool,
) {
    write_shared_room_material(
        materials,
        &room_mats.default_wall,
        blueprint,
        SharedRoomMaterialKind::DefaultWall,
    );
    write_shared_room_material(
        materials,
        &room_mats.default_floor,
        blueprint,
        SharedRoomMaterialKind::DefaultFloor,
    );
    write_shared_room_material(
        materials,
        &room_mats.wall_cap,
        blueprint,
        SharedRoomMaterialKind::WallCap,
    );
    write_shared_room_material(
        materials,
        &room_mats.door_frame,
        blueprint,
        SharedRoomMaterialKind::DoorFrame,
    );
    write_shared_room_material(
        materials,
        &room_mats.door_leaf,
        blueprint,
        SharedRoomMaterialKind::DoorLeaf,
    );
    write_shared_room_material(
        materials,
        &room_mats.window_glass,
        blueprint,
        SharedRoomMaterialKind::WindowGlass,
    );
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

fn ensure_texture_handles(
    workspace: &Workspace,
    cache: &mut TextureHandleCache,
    images: &mut Assets<Image>,
) {
    // Keep uploaded textures + generated presets; drop orphan uploads only.
    cache.handles.retain(|id, _| {
        id.starts_with(crate::surface_materials::PRESET_TEXTURE_PREFIX)
            || workspace.textures.contains_key(id)
    });
    for (id, tex) in &workspace.textures {
        if cache.handles.contains_key(id) {
            continue;
        }
        if let Some(image) = decode_texture_image(tex) {
            cache.handles.insert(id.clone(), images.add(image));
        }
    }
    for (preset, _) in TEXTURE_PRESETS {
        let key = preset_texture_key(preset);
        if cache.handles.contains_key(&key) {
            continue;
        }
        cache
            .handles
            .insert(key, images.add(generate_preset_image(preset)));
    }
}

fn material_for_finish(
    workspace: &Workspace,
    room_id: RoomId,
    kind: SurfaceKind,
    materials: &mut Assets<StandardMaterial>,
    images: &Assets<Image>,
    texture_cache: &TextureHandleCache,
    fallback: &Handle<StandardMaterial>,
    blueprint: bool,
) -> Handle<StandardMaterial> {
    let Some(room) = workspace.rooms.iter().find(|r| r.id == room_id) else {
        return fallback.clone();
    };
    let finish = room.surface_finish(kind);
    // Walls use a bright outline gizmo instead of a fill tint (see `draw_selection_gizmos`).
    let highlighted = !matches!(kind, SurfaceKind::Wall(_))
        && workspace.editor.selected_room == Some(room_id)
        && workspace.editor.selected_surface == Some(kind);
    materials.add(finish_to_material(
        finish,
        images,
        &texture_cache.handles,
        highlighted,
        blueprint,
        kind,
    ))
}

/// Map a plan-solid wall segment to one room surface.
/// Requires the segment to overlap that room's edge (not just sit on the same infinite line),
/// so a wall of room A is not attributed to room B next door.
fn map_plan_wall_to_surface(
    workspace: &Workspace,
    start: glam::Vec2,
    end: glam::Vec2,
) -> Option<(RoomId, SurfaceKind)> {
    const EDGE_EPS: f32 = 0.75;
    const MIN_OVERLAP: f32 = 0.2;

    let mid = (start + end) * 0.5;
    let dx = (end.x - start.x).abs();
    let dz = (end.y - start.y).abs();
    let horizontal = dx >= dz;

    let mut best: Option<(RoomId, f32, WallSide)> = None;
    for room in &workspace.rooms {
        let rx0 = room.origin_x - room.width * 0.5;
        let rx1 = room.origin_x + room.width * 0.5;
        let rz0 = room.origin_z - room.depth * 0.5;
        let rz1 = room.origin_z + room.depth * 0.5;

        let (side, dist, overlap) = if horizontal {
            let wall_lo = start.x.min(end.x);
            let wall_hi = start.x.max(end.x);
            let overlap = wall_hi.min(rx1) - wall_lo.max(rx0);
            let d_south = (mid.y - rz0).abs();
            let d_north = (mid.y - rz1).abs();
            let (side, dist) = if d_south <= d_north {
                (WallSide::South, d_south)
            } else {
                (WallSide::North, d_north)
            };
            (side, dist, overlap)
        } else {
            let wall_lo = start.y.min(end.y);
            let wall_hi = start.y.max(end.y);
            let overlap = wall_hi.min(rz1) - wall_lo.max(rz0);
            let d_west = (mid.x - rx0).abs();
            let d_east = (mid.x - rx1).abs();
            let (side, dist) = if d_west <= d_east {
                (WallSide::West, d_west)
            } else {
                (WallSide::East, d_east)
            };
            (side, dist, overlap)
        };

        if dist >= EDGE_EPS || overlap < MIN_OVERLAP {
            continue;
        }
        // Prefer closer edge; break ties toward longer shared length.
        let score = dist - overlap * 0.01;
        if best.map(|(_, s, _)| score < s).unwrap_or(true) {
            best = Some((room.id, score, side));
        }
    }
    best.map(|(id, _, side)| (id, wall_side_to_kind(side)))
}

pub fn sync_room_geometry(
    mut commands: Commands,
    workspace: Res<Workspace>,
    workflow: Res<WorkflowState>,
    mut epoch: ResMut<RenderedGeometryEpoch>,
    mut mat_epoch: ResMut<RenderedMaterialsEpoch>,
    materials_res: Res<RoomMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut texture_cache: ResMut<TextureHandleCache>,
    existing_rooms: Query<Entity, With<RoomVisual>>,
    existing_solids: Query<Entity, With<PlanSolidVisual>>,
) {
    if workspace.geometry_epoch == epoch.0 {
        return;
    }
    epoch.0 = workspace.geometry_epoch;
    mat_epoch.0 = workspace.materials_epoch;
    let blueprint = workflow.blueprint_active();

    ensure_texture_handles(&workspace, &mut texture_cache, &mut images);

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

        let floor_mat = material_for_finish(
            &workspace,
            room.id,
            SurfaceKind::Floor,
            &mut materials,
            &images,
            &texture_cache,
            &materials_res.default_floor,
            blueprint,
        );
        let ceiling_mat = material_for_finish(
            &workspace,
            room.id,
            SurfaceKind::Ceiling,
            &mut materials,
            &images,
            &texture_cache,
            &materials_res.default_wall,
            blueprint,
        );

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
                SurfacePickTarget {
                    room_id: room.id,
                    kind: SurfaceKind::Floor,
                },
                Mesh3d(floor_mesh),
                MeshMaterial3d(floor_mat),
                Transform::from_xyz(0.0, 0.002 * (index as f32), 0.0),
            ));

            let ceiling_mesh = meshes.add(mesh_data_to_bevy(&built.ceiling));
            // Hidden by default — `sync_ceiling_visibility` shows them only in Decorate.
            parent.spawn((
                Name::new("Ceiling"),
                RoomCeilingPart,
                SurfacePickTarget {
                    room_id: room.id,
                    kind: SurfaceKind::Ceiling,
                },
                Mesh3d(ceiling_mesh),
                MeshMaterial3d(ceiling_mat),
                Transform::default(),
                Visibility::Hidden,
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
                    let kind = wall_side_to_kind(wall_face_to_side(*face));
                    let wall_mat = material_for_finish(
                        &workspace,
                        room.id,
                        kind,
                        &mut materials,
                        &images,
                        &texture_cache,
                        &materials_res.default_wall,
                        blueprint,
                    );
                    let handle = meshes.add(mesh_data_to_bevy(wall_mesh));
                    parent.spawn((
                        Name::new(format!("Wall:{face:?}")),
                        RoomWallPart { exterior_outward },
                        SurfacePickTarget {
                            room_id: room.id,
                            kind,
                        },
                        Mesh3d(handle),
                        MeshMaterial3d(wall_mat),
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
                    let surface =
                        map_plan_wall_to_surface(&workspace, wall_spec.start, wall_spec.end);
                    let wall_mat = if let Some((room_id, kind)) = surface {
                        material_for_finish(
                            &workspace,
                            room_id,
                            kind,
                            &mut materials,
                            &images,
                            &texture_cache,
                            &materials_res.default_wall,
                            blueprint,
                        )
                    } else {
                        materials_res.default_wall.clone()
                    };

                    // Prepare architectural dark top-of-wall cap + 3D door frames/leaves and window panes
                    let wall_vec = wall_spec.end - wall_spec.start;
                    let wall_len = wall_vec.length();
                    let mut opening_parts: Vec<(
                        Handle<Mesh>,
                        Handle<StandardMaterial>,
                        Transform,
                    )> = Vec::new();
                    let mut door_leaves: Vec<(Handle<Mesh>, Handle<StandardMaterial>, DoorLeaf)> =
                        Vec::new();
                    let mut cap_entry: Option<(Handle<Mesh>, Handle<StandardMaterial>, Transform)> =
                        None;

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
                            materials_res.wall_cap.clone(),
                            Transform::from_xyz(mid.x, wall_spec.height + 0.012, mid.y)
                                .with_rotation(Quat::from_rotation_y(yaw)),
                        ));

                        let wall_frame = materials_res.door_frame.clone();
                        let door_leaf_mat = materials_res.door_leaf.clone();
                        let glass_mat = materials_res.window_glass.clone();
                        let start = wall_spec.start;
                        let thickness = wall_spec.thickness;

                        for o in &wall_spec.openings {
                            let along_center = o.along + o.width * 0.5;
                            let center2 = start + dir2 * along_center;
                            let post_t = 0.045_f32;
                            let frame_depth = thickness + 0.02;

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
                                Transform::from_xyz(
                                    center2.x,
                                    o.sill + o.height - post_t * 0.5,
                                    center2.y,
                                )
                                .with_rotation(Quat::from_rotation_y(yaw)),
                            ));

                            if o.sill < 0.05 && o.width < 1.25 {
                                let thresh_mesh =
                                    meshes.add(Cuboid::new(o.width, 0.018, frame_depth));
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
                                let leaf = DoorLeaf {
                                    hinge_x: hinge2.x,
                                    hinge_z: hinge2.y,
                                    leaf_w,
                                    leaf_h,
                                    wall_yaw: yaw,
                                };
                                let leaf_mesh = meshes.add(Cuboid::new(leaf_w, leaf_h, leaf_t));
                                door_leaves.push((leaf_mesh, door_leaf_mat.clone(), leaf));
                            } else {
                                let sill_mesh =
                                    meshes.add(Cuboid::new(o.width, post_t, frame_depth));
                                opening_parts.push((
                                    sill_mesh,
                                    wall_frame.clone(),
                                    Transform::from_xyz(
                                        center2.x,
                                        o.sill + post_t * 0.5,
                                        center2.y,
                                    )
                                    .with_rotation(Quat::from_rotation_y(yaw)),
                                ));
                                if o.width >= 1.2 {
                                    let mullion_mesh = meshes.add(Cuboid::new(
                                        post_t * 0.8,
                                        o.height,
                                        frame_depth * 0.8,
                                    ));
                                    opening_parts.push((
                                        mullion_mesh,
                                        wall_frame.clone(),
                                        Transform::from_xyz(
                                            center2.x,
                                            o.sill + o.height * 0.5,
                                            center2.y,
                                        )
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
                                    Transform::from_xyz(
                                        center2.x,
                                        o.sill + o.height * 0.5,
                                        center2.y,
                                    )
                                    .with_rotation(Quat::from_rotation_y(yaw)),
                                ));
                            }
                        }
                    }

                    let mut wall_entity = parent.spawn((
                        Name::new(format!("SolidWall:{i}")),
                        RoomWallPart { exterior_outward },
                        Mesh3d(handle),
                        MeshMaterial3d(wall_mat),
                        Transform::default(),
                        Visibility::Inherited,
                    ));
                    if let Some((room_id, kind)) = surface {
                        wall_entity.insert(SurfacePickTarget { room_id, kind });
                    }
                    wall_entity.with_children(|wparent| {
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
                        for (m, mat, leaf) in door_leaves {
                            let tf = leaf.transform_for_swing(DoorLeaf::SWING_AJAR);
                            wparent.spawn((
                                Name::new("DoorLeaf"),
                                Mesh3d(m),
                                MeshMaterial3d(mat),
                                tf,
                                leaf,
                            ));
                        }
                    });
                }

                let base_w = (max_x - min_x).max(1.0);
                let base_d = (max_z - min_z).max(1.0);
                let base_mesh = meshes.add(Cuboid::new(base_w, 0.02, base_d));
                parent.spawn((
                    Name::new("BaseApartmentSlab"),
                    RoomFloorPart,
                    Mesh3d(base_mesh),
                    MeshMaterial3d(materials_res.default_floor.clone()),
                    Transform::from_xyz((min_x + max_x) * 0.5, -0.012, (min_z + max_z) * 0.5),
                ));
            });
        }
    }
}

/// Update materials when finishes / selection highlight change (no remesh).
pub fn sync_surface_materials(
    workspace: Res<Workspace>,
    workflow: Res<WorkflowState>,
    mut epoch: ResMut<RenderedMaterialsEpoch>,
    materials_res: Res<RoomMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut texture_cache: ResMut<TextureHandleCache>,
    mut surfaces: Query<(&SurfacePickTarget, &mut MeshMaterial3d<StandardMaterial>)>,
) {
    if workspace.materials_epoch == epoch.0 {
        return;
    }
    epoch.0 = workspace.materials_epoch;
    let blueprint = workflow.blueprint_active();

    ensure_texture_handles(&workspace, &mut texture_cache, &mut images);

    for (target, mut mat) in &mut surfaces {
        let handle = material_for_finish(
            &workspace,
            target.room_id,
            target.kind,
            &mut materials,
            &images,
            &texture_cache,
            if matches!(target.kind, SurfaceKind::Floor) {
                &materials_res.default_floor
            } else {
                &materials_res.default_wall
            },
            blueprint,
        );
        mat.0 = handle;
    }
}

/// Shared room accents + clear color / chrome for Layout Blueprint filter.
/// Lighting / ambient are owned by [`crate::lighting_sync::sync_scene_lighting`].
pub fn sync_blueprint_presentation(
    workflow: Res<WorkflowState>,
    mut applied: ResMut<AppliedBlueprintStyle>,
    room_mats: Res<RoomMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut clear_color: ResMut<ClearColor>,
    mut chrome: Query<&mut Visibility, With<crate::scene_setup::SceneChrome>>,
) {
    let active = workflow.blueprint_active();
    if applied.0 == active {
        return;
    }
    applied.0 = active;
    apply_room_materials_style(&room_mats, &mut materials, active);
    clear_color.0 = if active {
        CLEAR_COLOR_BLUEPRINT
    } else {
        CLEAR_COLOR_NORMAL
    };

    if active {
        for mut vis in &mut chrome {
            *vis = Visibility::Hidden;
        }
    } else {
        for mut vis in &mut chrome {
            *vis = Visibility::Inherited;
        }
    }
}

/// Ceilings are only visible in Decorate so they do not block Layout / Furnish views.
pub fn sync_ceiling_visibility(
    workflow: Res<WorkflowState>,
    mut ceilings: Query<&mut Visibility, With<RoomCeilingPart>>,
) {
    let show = workflow.stage == WorkflowStage::Decorate && workflow.show_ceilings;
    let visibility = if show {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut vis in &mut ceilings {
        *vis = visibility;
    }
}

/// Swing door leaves fully open in Journey so the doorway is clear to walk through.
pub fn sync_door_leaf_open(
    workflow: Res<WorkflowState>,
    mut leaves: Query<(&DoorLeaf, &mut Transform)>,
) {
    let swing = if workflow.stage == WorkflowStage::Journey {
        DoorLeaf::SWING_OPEN
    } else {
        DoorLeaf::SWING_AJAR
    };
    for (leaf, mut transform) in &mut leaves {
        *transform = leaf.transform_for_swing(swing);
    }
}

/// Lower only exterior perimeter walls facing the camera in 3D when cutaway is enabled
/// (to a 35 cm low plinth wall so the full perimeter & entrance door remain clearly visible).
/// Interior partition walls stay at full height so room divisions are always clear.
/// During blueprint PDF capture, walls are flattened so the orthographic plan reads as 2D.
pub fn sync_wall_cutaway(
    workspace: Res<Workspace>,
    export: Res<PrintExportState>,
    cameras: Query<&OrbitCamera, With<MainCamera>>,
    mut walls: Query<(&RoomWallPart, &mut Visibility, &mut Transform)>,
) {
    let plan_flatten = export.is_blueprint_capturing();
    let cutaway = !plan_flatten
        && workspace.editor.wall_cutaway
        && workspace.editor.view_mode == ViewMode::Perspective3D;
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
        transform.scale.y = if plan_flatten {
            // ~5 cm plinth: wall tops read as plan thickness, not tall 3D boxes.
            0.02
        } else if lower {
            0.14
        } else {
            1.0
        };
    }
}
