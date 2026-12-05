//! Sync furniture instances → Bevy meshes / transforms (procedural recipes + imported `.glb` models).
//!
//! Mesh regeneration only when `furniture_mesh_epoch` changes (dims / add / delete / GLB load completion).
//! Transform-only updates use `furniture_transform_epoch`.
//! Materials are shared per catalog `def_id` (or preserved per GLB primitive) to avoid duplicate GPU uploads.

use bevy::prelude::*;
use domain::EntityId;
use furniture::{FurnitureDefinition, FurnitureGenerator, GeometrySpec, find_definition};
use geometry::MeshData;
use std::collections::HashMap;

use crate::glb_assets::{GeneratedGlbCache, GlbLoadState};
use crate::image3d_client::{Image3dUiState, UiScaleMode};
use crate::mesh_convert::mesh_data_to_bevy;
use crate::preview3d_pass::preview3d_render_layers;
use crate::project_io::PersistState;
use crate::surface_materials::furniture_blueprint_material;
use crate::workflow::WorkflowState;
use crate::workspace::Workspace;

#[derive(Component)]
pub struct FurnitureVisual {
    pub instance_id: EntityId,
    #[allow(dead_code)]
    pub mesh_revision: u64,
    pub def_id: String,
}

/// Remembers the baked PBR `StandardMaterial` on imported GLB child parts so Blueprint toggles restore it.
#[derive(Component, Clone)]
pub struct ImportedMeshPart {
    pub pbr_material: Handle<StandardMaterial>,
}

/// Marker for the pre-approval live 3D preview entity shown in the dialog RTT pass.
#[derive(Component)]
pub struct Preview3dVisual {
    pub asset_path: String,
    pub ready_rendered: bool,
}

#[derive(Resource)]
pub(crate) struct RenderedFurnitureMeshEpoch {
    epoch: u64,
    /// Last blueprint flag used to build meshes (bounds frame is omitted in blueprint).
    blueprint: bool,
}

impl Default for RenderedFurnitureMeshEpoch {
    fn default() -> Self {
        Self {
            epoch: 0,
            blueprint: false,
        }
    }
}

#[derive(Resource, Default)]
pub(crate) struct RenderedFurnitureTransformEpoch(u64);

#[derive(Resource, Default)]
pub(crate) struct RenderedFurnitureMaterialsEpoch(u64);

/// Shared StandardMaterials keyed by furniture definition id.
#[derive(Resource, Default)]
pub(crate) struct FurnitureMaterialCache {
    by_def: HashMap<String, Handle<StandardMaterial>>,
}

pub fn setup_furniture_materials(mut commands: Commands) {
    commands.init_resource::<RenderedFurnitureMeshEpoch>();
    commands.init_resource::<RenderedFurnitureTransformEpoch>();
    commands.init_resource::<RenderedFurnitureMaterialsEpoch>();
    commands.init_resource::<FurnitureMaterialCache>();
}

fn material_for_def(
    def_id: &str,
    workspace: &Workspace,
    cache: &mut FurnitureMaterialCache,
    mat_assets: &mut Assets<StandardMaterial>,
    blueprint: bool,
) -> Handle<StandardMaterial> {
    if let Some(handle) = cache.by_def.get(def_id) {
        return handle.clone();
    }
    let handle = if blueprint {
        mat_assets.add(furniture_blueprint_material())
    } else if let Some(def) = find_definition(&workspace.catalog, def_id) {
        let mat = def.materials.first();
        let color = mat
            .map(|m| Color::srgb(m.color[0], m.color[1], m.color[2]))
            .unwrap_or(Color::srgb(0.55, 0.42, 0.30));
        let roughness = mat.map(|m| m.roughness).unwrap_or(0.75);
        let metallic = mat.map(|m| m.metallic).unwrap_or(0.05).clamp(0.0, 1.0);
        mat_assets.add(StandardMaterial {
            base_color: color,
            perceptual_roughness: roughness.clamp(0.05, 1.0),
            metallic,
            reflectance: 0.35,
            double_sided: true,
            cull_mode: None,
            ..default()
        })
    } else {
        mat_assets.add(StandardMaterial {
            base_color: Color::srgb(0.55, 0.42, 0.30),
            perceptual_roughness: 0.75,
            metallic: 0.05,
            reflectance: 0.35,
            double_sided: true,
            cull_mode: None,
            ..default()
        })
    };
    cache.by_def.insert(def_id.to_string(), handle.clone());
    handle
}

fn build_placeholder_box_mesh(dims: Vec3) -> MeshData {
    let mut m = MeshData::new();
    m.push_box_on_floor(dims.x.max(0.1), dims.y.max(0.1), dims.z.max(0.1));
    m
}

#[allow(clippy::too_many_arguments)]
pub fn sync_furniture_meshes(
    mut commands: Commands,
    workspace: Res<Workspace>,
    workflow: Res<WorkflowState>,
    persist: Res<PersistState>,
    mut glb_cache: ResMut<GeneratedGlbCache>,
    mut mesh_epoch: ResMut<RenderedFurnitureMeshEpoch>,
    mut transform_epoch: ResMut<RenderedFurnitureTransformEpoch>,
    mut mat_epoch: ResMut<RenderedFurnitureMaterialsEpoch>,
    mut cache: ResMut<FurnitureMaterialCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mat_assets: ResMut<Assets<StandardMaterial>>,
    existing: Query<Entity, With<FurnitureVisual>>,
) {
    let blueprint = workflow.blueprint_active();
    if workspace.furniture_mesh_epoch == mesh_epoch.epoch && blueprint == mesh_epoch.blueprint {
        return;
    }
    mesh_epoch.epoch = workspace.furniture_mesh_epoch;
    mesh_epoch.blueprint = blueprint;
    mat_epoch.0 = workspace.furniture_materials_epoch;

    for entity in &existing {
        commands.entity(entity).despawn();
    }

    let live_defs: std::collections::HashSet<&str> = workspace
        .furniture
        .iter()
        .map(|f| f.def_id.as_str())
        .collect();
    cache.by_def.retain(|k, _| live_defs.contains(k.as_str()));
    cache.by_def.clear();

    let blueprint_mat = blueprint.then(|| mat_assets.add(furniture_blueprint_material()));

    for instance in &workspace.furniture {
        let Some(def) = find_definition(&workspace.catalog, &instance.def_id) else {
            bevy::log::warn!("missing furniture def {}", instance.def_id);
            continue;
        };

        let transform = Transform::from_translation(to_bevy_vec3(instance.position))
            .with_rotation(Quat::from_rotation_y(instance.yaw));

        if let GeometrySpec::ImportedModel { path, .. } = &def.geometry {
            glb_cache.ensure_requested(path, &persist.server_url);
            let resize_scale = compute_instance_resize_scale(def, instance.dimensions);

            let parent = commands
                .spawn((
                    Name::new(format!("Furniture:{}", def.name)),
                    FurnitureVisual {
                        instance_id: instance.id,
                        mesh_revision: instance.mesh_revision,
                        def_id: instance.def_id.clone(),
                    },
                    transform,
                    Visibility::Inherited,
                ))
                .id();

            match glb_cache.get_state(path) {
                Some(GlbLoadState::Ready { parts, .. }) if !parts.is_empty() => {
                    for part in parts {
                        let mat_to_use = blueprint_mat
                            .clone()
                            .unwrap_or_else(|| part.material.clone());
                        let mut part_tf = part.local_transform;
                        part_tf.translation *= resize_scale;
                        part_tf.scale *= resize_scale;
                        let child = commands
                            .spawn((
                                ImportedMeshPart {
                                    pbr_material: part.material.clone(),
                                },
                                Mesh3d(part.mesh.clone()),
                                MeshMaterial3d(mat_to_use),
                                part_tf,
                            ))
                            .id();
                        commands.entity(parent).add_child(child);
                    }
                }
                Some(GlbLoadState::Failed(_)) => {
                    let fallback_mesh = meshes.add(mesh_data_to_bevy(&build_placeholder_box_mesh(
                        to_bevy_vec3(instance.dimensions),
                    )));
                    let err_mat = mat_assets.add(StandardMaterial {
                        base_color: Color::srgba(0.82, 0.35, 0.32, 0.55),
                        alpha_mode: AlphaMode::Blend,
                        perceptual_roughness: 0.85,
                        ..default()
                    });
                    let child = commands
                        .spawn((Mesh3d(fallback_mesh), MeshMaterial3d(err_mat)))
                        .id();
                    commands.entity(parent).add_child(child);
                }
                _ => {
                    // Downloading / parsing placeholder
                    let placeholder_mesh = meshes.add(mesh_data_to_bevy(
                        &build_placeholder_box_mesh(to_bevy_vec3(instance.dimensions)),
                    ));
                    let loading_mat = mat_assets.add(StandardMaterial {
                        base_color: Color::srgba(0.45, 0.65, 0.88, 0.38),
                        alpha_mode: AlphaMode::Blend,
                        perceptual_roughness: 0.6,
                        ..default()
                    });
                    let child = commands
                        .spawn((Mesh3d(placeholder_mesh), MeshMaterial3d(loading_mat)))
                        .id();
                    commands.entity(parent).add_child(child);
                }
            }
            continue;
        }

        let Ok(mesh_data) =
            FurnitureGenerator::generate_sized_with_frame(def, instance.dimensions, false)
        else {
            bevy::log::warn!("failed to generate {}", instance.def_id);
            continue;
        };

        let material = material_for_def(
            &instance.def_id,
            &workspace,
            &mut cache,
            &mut mat_assets,
            blueprint,
        );

        let handle = meshes.add(mesh_data_to_bevy(&mesh_data));
        commands.spawn((
            Name::new(format!("Furniture:{}", def.name)),
            FurnitureVisual {
                instance_id: instance.id,
                mesh_revision: instance.mesh_revision,
                def_id: instance.def_id.clone(),
            },
            Mesh3d(handle),
            MeshMaterial3d(material),
            transform,
        ));
    }

    transform_epoch.0 = workspace.furniture_transform_epoch;
}

/// Render and update the pre-approval live 3D preview mesh in the dialog RTT pass.
#[allow(clippy::too_many_arguments)]
pub fn sync_preview3d_visual(
    mut commands: Commands,
    persist: Res<PersistState>,
    image3d: Res<Image3dUiState>,
    mut glb_cache: ResMut<GeneratedGlbCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mat_assets: ResMut<Assets<StandardMaterial>>,
    mut existing: Query<(Entity, &Preview3dVisual, &mut Transform)>,
) {
    let want_preview = image3d.preview_dialog_open
        && image3d
            .completed_preview_def
            .as_ref()
            .is_some_and(|d| matches!(d.geometry, GeometrySpec::ImportedModel { .. }));

    if !want_preview {
        for (e, _, _) in &existing {
            commands.entity(e).despawn();
        }
        return;
    }

    let def = image3d.completed_preview_def.as_ref().unwrap();
    let GeometrySpec::ImportedModel {
        path,
        natural_bounds,
        ..
    } = &def.geometry
    else {
        return;
    };

    glb_cache.ensure_requested(path, &persist.server_url);
    let is_ready = matches!(glb_cache.get_state(path), Some(GlbLoadState::Ready { .. }));

    let nat = natural_bounds
        .map(glam::Vec3::from_array)
        .unwrap_or(def.dimensions);
    let target_dims = if image3d.use_target_dimensions {
        match image3d.scale_mode {
            UiScaleMode::NativeRaw => nat,
            UiScaleMode::ExactNonUniform => {
                glam::Vec3::new(image3d.target_w, image3d.target_h, image3d.target_d)
            }
            UiScaleMode::UniformFit => {
                let s = image3d.target_h / nat.y.max(1e-4);
                nat * s
            }
        }
    } else {
        def.dimensions
    };
    let preview_scale = compute_instance_resize_scale(def, target_dims);
    // Pivot at floor contact (Y=0); rotate for turntable presentation in the dialog.
    let desired_tf = Transform::from_translation(Vec3::ZERO)
        .with_rotation(Quat::from_rotation_y(image3d.preview_yaw))
        .with_scale(preview_scale);

    let layer = preview3d_render_layers();

    // Reuse existing entity if same asset_path and ready state hasn't transitioned
    if let Ok((_ent, marker, mut tf)) = existing.single_mut()
        && marker.asset_path == *path
        && marker.ready_rendered == is_ready
    {
        *tf = desired_tf;
        return;
    }

    for (e, _, _) in &existing {
        commands.entity(e).despawn();
    }

    let root = commands
        .spawn((
            Name::new("Preview3dVisual"),
            Preview3dVisual {
                asset_path: path.clone(),
                ready_rendered: is_ready,
            },
            desired_tf,
            Visibility::Inherited,
            layer.clone(),
        ))
        .id();

    if let Some(GlbLoadState::Ready { parts, .. }) = glb_cache.get_state(path) {
        for part in parts {
            let child = commands
                .spawn((
                    Mesh3d(part.mesh.clone()),
                    MeshMaterial3d(part.material.clone()),
                    part.local_transform,
                    layer.clone(),
                ))
                .id();
            commands.entity(root).add_child(child);
        }
    } else {
        let placeholder_mesh = meshes.add(mesh_data_to_bevy(&build_placeholder_box_mesh(
            to_bevy_vec3(def.dimensions),
        )));
        let loading_mat = mat_assets.add(StandardMaterial {
            base_color: Color::srgba(0.35, 0.78, 0.62, 0.35),
            alpha_mode: AlphaMode::Blend,
            ..default()
        });
        let child = commands
            .spawn((
                Mesh3d(placeholder_mesh),
                MeshMaterial3d(loading_mat),
                layer,
            ))
            .id();
        commands.entity(root).add_child(child);
    }
}

/// Refresh furniture materials when Layout Blueprint toggles (no remesh).
pub fn sync_furniture_materials(
    workspace: Res<Workspace>,
    workflow: Res<WorkflowState>,
    mut epoch: ResMut<RenderedFurnitureMaterialsEpoch>,
    mut cache: ResMut<FurnitureMaterialCache>,
    mut mat_assets: ResMut<Assets<StandardMaterial>>,
    mut procedural_q: Query<
        (&FurnitureVisual, &mut MeshMaterial3d<StandardMaterial>),
        Without<ImportedMeshPart>,
    >,
    mut imported_q: Query<(&ImportedMeshPart, &mut MeshMaterial3d<StandardMaterial>)>,
) {
    if workspace.furniture_materials_epoch == epoch.0 {
        return;
    }
    epoch.0 = workspace.furniture_materials_epoch;
    let blueprint = workflow.blueprint_active();
    cache.by_def.clear();

    for (visual, mut mat) in &mut procedural_q {
        mat.0 = material_for_def(
            &visual.def_id,
            &workspace,
            &mut cache,
            &mut mat_assets,
            blueprint,
        );
    }

    let bp_mat = blueprint.then(|| mat_assets.add(furniture_blueprint_material()));
    for (part, mut mat) in &mut imported_q {
        mat.0 = bp_mat.clone().unwrap_or_else(|| part.pbr_material.clone());
    }
}

pub fn sync_furniture_transforms(
    workspace: Res<Workspace>,
    mut transform_epoch: ResMut<RenderedFurnitureTransformEpoch>,
    mut query: Query<(&FurnitureVisual, &mut Transform)>,
) {
    if workspace.furniture_transform_epoch == transform_epoch.0 {
        return;
    }
    transform_epoch.0 = workspace.furniture_transform_epoch;

    for (visual, mut transform) in &mut query {
        if let Some(instance) = workspace
            .furniture
            .iter()
            .find(|f| f.id == visual.instance_id)
        {
            *transform = Transform::from_translation(to_bevy_vec3(instance.position))
                .with_rotation(Quat::from_rotation_y(instance.yaw));
        }
    }
}

fn compute_instance_resize_scale(def: &FurnitureDefinition, inst_dims: glam::Vec3) -> Vec3 {
    let sx = if def.dimensions.x > 1e-4 {
        inst_dims.x / def.dimensions.x
    } else {
        1.0
    };
    let sy = if def.dimensions.y > 1e-4 {
        inst_dims.y / def.dimensions.y
    } else {
        1.0
    };
    let sz = if def.dimensions.z > 1e-4 {
        inst_dims.z / def.dimensions.z
    } else {
        1.0
    };
    Vec3::new(sx, sy, sz)
}

fn to_bevy_vec3(v: glam::Vec3) -> Vec3 {
    // Domain crates pin glam 0.30; Bevy 0.20 uses glam 0.33 — convert by components.
    Vec3::new(v.x, v.y, v.z)
}
