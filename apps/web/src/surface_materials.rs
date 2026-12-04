//! Surface finish presets and Bevy material helpers for Decorate.

use bevy::asset::RenderAssetUsages;
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::prelude::*;
use domain::{SurfaceFinish, SurfaceKind, WallSide};
use geometry::WallFace;

use crate::workspace::TextureBytes;

pub const TEXTURE_PRESETS: &[(&str, &str)] = &[
    ("paint", "Paint"),
    ("plaster", "Plaster"),
    ("wood", "Wood"),
    ("tile", "Tile"),
    ("concrete", "Concrete"),
];

pub const CLEAR_COLOR_NORMAL: Color = Color::srgb(0.10, 0.11, 0.13);
pub const CLEAR_COLOR_BLUEPRINT: Color = Color::srgb(0.05, 0.12, 0.28);

pub fn wall_face_to_side(face: WallFace) -> WallSide {
    match face {
        WallFace::South => WallSide::South,
        WallFace::North => WallSide::North,
        WallFace::West => WallSide::West,
        WallFace::East => WallSide::East,
    }
}

pub fn wall_side_to_kind(side: WallSide) -> SurfaceKind {
    SurfaceKind::Wall(side)
}

fn preset_params(preset: Option<&str>) -> (f32, f32, f32) {
    // roughness, metallic, reflectance
    match preset {
        Some("wood") => (0.72, 0.0, 0.22),
        Some("tile") => (0.35, 0.05, 0.45),
        Some("concrete") => (0.92, 0.0, 0.12),
        Some("plaster") => (0.85, 0.0, 0.18),
        Some("paint") | _ => (0.78, 0.0, 0.2),
    }
}

fn blueprint_surface_color(kind: SurfaceKind, highlighted: bool) -> Color {
    let mut color = match kind {
        SurfaceKind::Floor => Color::srgb(0.35, 0.50, 0.70),
        SurfaceKind::Ceiling => Color::srgb(0.45, 0.60, 0.80),
        SurfaceKind::Wall(_) => Color::srgb(0.55, 0.75, 0.95),
    };
    if highlighted {
        color = Color::srgb(0.70, 0.88, 1.0);
    }
    color
}

fn blueprint_unlit(color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        base_color_texture: None,
        unlit: true,
        perceptual_roughness: 1.0,
        metallic: 0.0,
        reflectance: 0.0,
        emissive: LinearRgba::BLACK,
        cull_mode: None,
        double_sided: true,
        ..default()
    }
}

pub fn finish_to_material(
    finish: &SurfaceFinish,
    textures: &Assets<Image>,
    texture_handles: &std::collections::HashMap<String, Handle<Image>>,
    highlighted: bool,
    blueprint: bool,
    kind: SurfaceKind,
) -> StandardMaterial {
    if blueprint {
        return blueprint_unlit(blueprint_surface_color(kind, highlighted));
    }

    let (roughness, metallic, reflectance) = preset_params(finish.texture_preset.as_deref());
    let mut color = Color::srgb(finish.color[0], finish.color[1], finish.color[2]);
    if highlighted {
        color = Color::srgb(
            (finish.color[0] * 0.85 + 0.25).min(1.0),
            (finish.color[1] * 0.85 + 0.35).min(1.0),
            (finish.color[2] * 0.85 + 0.45).min(1.0),
        );
    }

    let base_color_texture = finish
        .texture_asset_id
        .as_ref()
        .and_then(|id| texture_handles.get(id))
        .cloned()
        .filter(|h| textures.get(h).is_some());

    StandardMaterial {
        base_color: color,
        base_color_texture,
        perceptual_roughness: roughness,
        metallic,
        reflectance,
        emissive: if highlighted {
            LinearRgba::rgb(0.05, 0.08, 0.12)
        } else {
            LinearRgba::BLACK
        },
        cull_mode: None,
        double_sided: true,
        ..default()
    }
}

pub fn furniture_blueprint_material() -> StandardMaterial {
    blueprint_unlit(Color::srgb(0.65, 0.82, 0.98))
}

/// Write shared room accent materials to normal or blueprint look (in-place on handles).
pub fn write_shared_room_material(
    materials: &mut Assets<StandardMaterial>,
    handle: &Handle<StandardMaterial>,
    blueprint: bool,
    kind: SharedRoomMaterialKind,
) {
    let Some(mut mat) = materials.get_mut(handle) else {
        return;
    };
    *mat = match (blueprint, kind) {
        (true, SharedRoomMaterialKind::DefaultWall) => {
            blueprint_unlit(Color::srgb(0.55, 0.75, 0.95))
        }
        (true, SharedRoomMaterialKind::DefaultFloor) => {
            blueprint_unlit(Color::srgb(0.35, 0.50, 0.70))
        }
        (true, SharedRoomMaterialKind::WallCap) => blueprint_unlit(Color::srgb(0.40, 0.62, 0.85)),
        (true, SharedRoomMaterialKind::DoorFrame) => blueprint_unlit(Color::srgb(0.50, 0.70, 0.90)),
        (true, SharedRoomMaterialKind::DoorLeaf) => blueprint_unlit(Color::srgb(0.60, 0.78, 0.95)),
        (true, SharedRoomMaterialKind::WindowGlass) => StandardMaterial {
            base_color: Color::srgba(0.55, 0.80, 0.98, 0.35),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            perceptual_roughness: 1.0,
            metallic: 0.0,
            cull_mode: None,
            double_sided: true,
            ..default()
        },
        (false, SharedRoomMaterialKind::DefaultWall) => StandardMaterial {
            base_color: Color::srgb(0.92, 0.92, 0.94),
            perceptual_roughness: 0.78,
            metallic: 0.0,
            cull_mode: None,
            double_sided: true,
            ..default()
        },
        (false, SharedRoomMaterialKind::DefaultFloor) => StandardMaterial {
            base_color: Color::srgb(0.72, 0.64, 0.52),
            perceptual_roughness: 0.88,
            metallic: 0.0,
            reflectance: 0.2,
            cull_mode: None,
            double_sided: true,
            ..default()
        },
        (false, SharedRoomMaterialKind::WallCap) => StandardMaterial {
            base_color: Color::srgb(0.18, 0.20, 0.24),
            perceptual_roughness: 0.65,
            metallic: 0.05,
            cull_mode: None,
            double_sided: true,
            ..default()
        },
        (false, SharedRoomMaterialKind::DoorFrame) => StandardMaterial {
            base_color: Color::srgb(0.28, 0.22, 0.16),
            perceptual_roughness: 0.6,
            metallic: 0.05,
            ..default()
        },
        (false, SharedRoomMaterialKind::DoorLeaf) => StandardMaterial {
            base_color: Color::srgb(0.68, 0.46, 0.26),
            perceptual_roughness: 0.55,
            metallic: 0.02,
            ..default()
        },
        (false, SharedRoomMaterialKind::WindowGlass) => StandardMaterial {
            base_color: Color::srgba(0.45, 0.75, 0.95, 0.42),
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 0.15,
            metallic: 0.1,
            cull_mode: None,
            double_sided: true,
            ..default()
        },
    };
}

#[derive(Clone, Copy)]
pub enum SharedRoomMaterialKind {
    DefaultWall,
    DefaultFloor,
    WallCap,
    DoorFrame,
    DoorLeaf,
    WindowGlass,
}

pub fn decode_texture_image(tex: &TextureBytes) -> Option<Image> {
    let image_type = if tex.mime.contains("png") || tex.mime.ends_with("png") {
        ImageType::Extension("png")
    } else if tex.mime.contains("jpeg") || tex.mime.contains("jpg") {
        ImageType::Extension("jpg")
    } else {
        ImageType::Extension("png")
    };
    Image::from_buffer(
        &tex.data,
        image_type,
        CompressedImageFormats::NONE,
        true,
        ImageSampler::linear(),
        RenderAssetUsages::default(),
    )
    .ok()
}
