//! Base viewport: ground reference, lights, orbit camera.

use bevy::prelude::*;
use bevy_egui::PrimaryEguiContext;
use std::f32::consts::{FRAC_PI_4, PI};

use crate::MainCamera;
use crate::camera::OrbitCamera;

/// Ground plane + origin markers — hidden during Layout Blueprint.
#[derive(Component)]
pub struct SceneChrome;

#[derive(Component)]
pub struct SceneSun;

#[derive(Component)]
pub struct SceneFillLight;

pub fn setup_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Large faint ground for orientation (rooms spawn their own floor meshes).
    let ground_size = 40.0;
    commands.spawn((
        Name::new("Ground"),
        SceneChrome,
        Mesh3d(meshes.add(Plane3d::default().mesh().size(ground_size, ground_size))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgba(0.28, 0.30, 0.27, 1.0),
            perceptual_roughness: 1.0,
            metallic: 0.0,
            ..default()
        })),
        Transform::from_xyz(0.0, -0.05, 0.0),
    ));

    // Subtle grid-like origin cue (small cross via two thin boxes).
    let cross = materials.add(StandardMaterial {
        base_color: Color::srgb(0.55, 0.58, 0.52),
        perceptual_roughness: 1.0,
        unlit: true,
        ..default()
    });
    commands.spawn((
        Name::new("OriginX"),
        SceneChrome,
        Mesh3d(meshes.add(Cuboid::new(1.2, 0.01, 0.04))),
        MeshMaterial3d(cross.clone()),
        Transform::from_xyz(0.0, 0.005, 0.0),
    ));
    commands.spawn((
        Name::new("OriginZ"),
        SceneChrome,
        Mesh3d(meshes.add(Cuboid::new(0.04, 0.01, 1.2))),
        MeshMaterial3d(cross),
        Transform::from_xyz(0.0, 0.005, 0.0),
    ));

    commands.spawn((
        Name::new("Sun"),
        SceneSun,
        DirectionalLight {
            illuminance: 9_500.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform {
            translation: Vec3::new(8.0, 14.0, 6.0),
            rotation: Quat::from_euler(EulerRot::XYZ, -FRAC_PI_4 * 1.1, FRAC_PI_4 * 0.4, 0.0),
            ..default()
        },
    ));

    // Soft fill from the opposite side so cutaway interiors stay readable.
    commands.spawn((
        Name::new("FillLight"),
        SceneFillLight,
        DirectionalLight {
            illuminance: 2_800.0,
            shadow_maps_enabled: false,
            color: Color::srgb(0.85, 0.90, 1.0),
            ..default()
        },
        Transform {
            translation: Vec3::new(-4.0, 6.0, -5.0),
            rotation: Quat::from_euler(EulerRot::XYZ, -0.6, -PI * 0.7, 0.0),
            ..default()
        },
    ));

    let orbit = OrbitCamera::default();
    let eye = orbit.eye();
    commands.spawn((
        Name::new("MainCamera"),
        Camera3d::default(),
        Transform::from_translation(eye).looking_at(orbit.focus, Vec3::Y),
        orbit,
        MainCamera,
        // Explicit: do not let Preview3dCamera (Image RTT) steal primary egui input.
        PrimaryEguiContext,
    ));
}
