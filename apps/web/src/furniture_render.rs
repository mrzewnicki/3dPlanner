//! Sync furniture instances → Bevy meshes / transforms.
//!
//! Mesh regeneration only when `furniture_mesh_epoch` changes (dims / add / delete).
//! Transform-only updates use `furniture_transform_epoch`.
//! Materials are shared per catalog `def_id` to avoid duplicate GPU uploads.

use bevy::prelude::*;
use domain::EntityId;
use furniture::{FurnitureGenerator, find_definition};
use std::collections::HashMap;

use crate::mesh_convert::mesh_data_to_bevy;
use crate::workspace::Workspace;

#[derive(Component)]
pub struct FurnitureVisual {
    pub instance_id: EntityId,
    #[allow(dead_code)]
    pub mesh_revision: u64,
    #[allow(dead_code)]
    pub def_id: String,
}

#[derive(Resource, Default)]
pub(crate) struct RenderedFurnitureMeshEpoch(u64);

#[derive(Resource, Default)]
pub(crate) struct RenderedFurnitureTransformEpoch(u64);

/// Shared StandardMaterials keyed by furniture definition id.
#[derive(Resource, Default)]
pub(crate) struct FurnitureMaterialCache {
    by_def: HashMap<String, Handle<StandardMaterial>>,
}

pub fn setup_furniture_materials(mut commands: Commands) {
    commands.init_resource::<RenderedFurnitureMeshEpoch>();
    commands.init_resource::<RenderedFurnitureTransformEpoch>();
    commands.init_resource::<FurnitureMaterialCache>();
}

pub fn sync_furniture_meshes(
    mut commands: Commands,
    workspace: Res<Workspace>,
    mut mesh_epoch: ResMut<RenderedFurnitureMeshEpoch>,
    mut transform_epoch: ResMut<RenderedFurnitureTransformEpoch>,
    mut cache: ResMut<FurnitureMaterialCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mat_assets: ResMut<Assets<StandardMaterial>>,
    existing: Query<Entity, With<FurnitureVisual>>,
) {
    if workspace.furniture_mesh_epoch == mesh_epoch.0 {
        return;
    }
    mesh_epoch.0 = workspace.furniture_mesh_epoch;

    for entity in &existing {
        commands.entity(entity).despawn();
    }

    // Drop unused material handles from cache when defs disappear (keeps map small).
    let live_defs: std::collections::HashSet<&str> = workspace
        .furniture
        .iter()
        .map(|f| f.def_id.as_str())
        .collect();
    cache.by_def.retain(|k, _| live_defs.contains(k.as_str()));

    for instance in &workspace.furniture {
        let Some(def) = find_definition(&workspace.catalog, &instance.def_id) else {
            bevy::log::warn!("missing furniture def {}", instance.def_id);
            continue;
        };
        let Ok(mesh_data) = FurnitureGenerator::generate_sized(def, instance.dimensions) else {
            bevy::log::warn!("failed to generate {}", instance.def_id);
            continue;
        };

        let material = cache
            .by_def
            .entry(instance.def_id.clone())
            .or_insert_with(|| {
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
                    ..default()
                })
            })
            .clone();

        let handle = meshes.add(mesh_data_to_bevy(&mesh_data));
        let transform = Transform::from_translation(to_bevy_vec3(instance.position))
            .with_rotation(Quat::from_rotation_y(instance.yaw));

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

    // Meshes spawned with current transforms — mark transform epoch in sync.
    transform_epoch.0 = workspace.furniture_transform_epoch;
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

fn to_bevy_vec3(v: glam::Vec3) -> Vec3 {
    // Domain crates pin glam 0.30; Bevy 0.20 uses glam 0.33 — convert by components.
    Vec3::new(v.x, v.y, v.z)
}
