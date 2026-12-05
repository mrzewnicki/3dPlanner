//! Keep scene sun / fill / ambient aligned with project north + time of day.

use bevy::prelude::*;
use domain::WallSide;
use geometry::sample_sun;

use crate::scene_setup::{SceneFillLight, SceneSun};
use crate::workflow::WorkflowState;
use crate::workspace::Workspace;

const SUN_DISTANCE: f32 = 40.0;

/// Flat ambient used when the user disables lighting (no sun/fill, ignore TOD).
const FLAT_AMBIENT_BRIGHTNESS: f32 = 420.0;

#[derive(Resource, Default)]
pub struct AppliedLightingKey {
    north_face: Option<WallSide>,
    time_of_day: f32,
    lighting_enabled: bool,
    blueprint: bool,
    initialized: bool,
}

fn bevy_vec3(v: glam::Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn light_transform(direction: Vec3) -> Transform {
    let dir = if direction.length_squared() < 1e-8 {
        Vec3::Y
    } else {
        direction.normalize()
    };
    Transform::from_translation(dir * SUN_DISTANCE).looking_at(Vec3::ZERO, Vec3::Y)
}

fn disable_directional_lights(
    sun_q: &mut Query<
        (&mut Transform, &mut DirectionalLight),
        (With<SceneSun>, Without<SceneFillLight>),
    >,
    fill_q: &mut Query<
        (&mut Transform, &mut DirectionalLight),
        (With<SceneFillLight>, Without<SceneSun>),
    >,
) {
    for (_, mut light) in sun_q.iter_mut() {
        light.illuminance = 0.0;
        light.shadow_maps_enabled = false;
    }
    for (_, mut light) in fill_q.iter_mut() {
        light.illuminance = 0.0;
        light.shadow_maps_enabled = false;
    }
}

pub fn sync_scene_lighting(
    workspace: Res<Workspace>,
    workflow: Res<WorkflowState>,
    mut applied: ResMut<AppliedLightingKey>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut sun_q: Query<
        (&mut Transform, &mut DirectionalLight),
        (With<SceneSun>, Without<SceneFillLight>),
    >,
    mut fill_q: Query<
        (&mut Transform, &mut DirectionalLight),
        (With<SceneFillLight>, Without<SceneSun>),
    >,
) {
    let blueprint = workflow.blueprint_active();
    let lighting_enabled = workspace.lighting_enabled;
    let north = workspace.north_face;
    let time = workspace.time_of_day;
    if applied.initialized
        && applied.blueprint == blueprint
        && applied.lighting_enabled == lighting_enabled
        && applied.north_face == Some(north)
        && (applied.time_of_day - time).abs() < 1e-4
    {
        return;
    }
    applied.initialized = true;
    applied.blueprint = blueprint;
    applied.lighting_enabled = lighting_enabled;
    applied.north_face = Some(north);
    applied.time_of_day = time;

    // Blueprint forces lights fully off (materials are unlit).
    if blueprint {
        ambient.brightness = 0.0;
        disable_directional_lights(&mut sun_q, &mut fill_q);
        return;
    }

    // User lighting off: ignore TOD — no sun/fill, flat ambient only.
    if !lighting_enabled {
        ambient.color = Color::srgb(1.0, 1.0, 1.0);
        ambient.brightness = FLAT_AMBIENT_BRIGHTNESS;
        disable_directional_lights(&mut sun_q, &mut fill_q);
        return;
    }

    let sample = sample_sun(time, WallSide::north_yaw_radians(north));
    let sun_dir = bevy_vec3(sample.direction);

    ambient.color = Color::srgb(
        sample.ambient_color[0],
        sample.ambient_color[1],
        sample.ambient_color[2],
    );
    ambient.brightness = sample.ambient_brightness;

    for (mut transform, mut light) in &mut sun_q {
        *transform = light_transform(sun_dir);
        light.illuminance = sample.sun_illuminance;
        light.color = Color::srgb(
            sample.sun_color[0],
            sample.sun_color[1],
            sample.sun_color[2],
        );
        light.shadow_maps_enabled = sample.above_horizon;
    }

    // Soft fill from roughly opposite the sun, slightly elevated.
    let mut fill_dir = (-sun_dir + Vec3::Y * 0.35).normalize_or_zero();
    if fill_dir.length_squared() < 1e-6 {
        fill_dir = Vec3::new(-0.4, 0.8, -0.3).normalize();
    }
    for (mut transform, mut light) in &mut fill_q {
        *transform = light_transform(fill_dir);
        light.illuminance = sample.fill_illuminance;
        light.color = Color::srgb(
            sample.fill_color[0],
            sample.fill_color[1],
            sample.fill_color[2],
        );
        light.shadow_maps_enabled = false;
    }
}
