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

pub fn finish_to_material(
    finish: &SurfaceFinish,
    textures: &Assets<Image>,
    texture_handles: &std::collections::HashMap<String, Handle<Image>>,
    highlighted: bool,
) -> StandardMaterial {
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
