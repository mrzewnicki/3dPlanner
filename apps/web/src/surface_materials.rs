//! Surface finish presets and Bevy material helpers for Decorate.

use bevy::asset::RenderAssetUsages;
use bevy::image::{
    CompressedImageFormats, ImageAddressMode, ImageSampler, ImageSamplerDescriptor, ImageType,
};
use bevy::math::Affine2;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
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

/// Cache key prefix for generated preset albedo maps.
pub const PRESET_TEXTURE_PREFIX: &str = "__preset:";

pub const CLEAR_COLOR_NORMAL: Color = Color::srgb(0.10, 0.11, 0.13);
/// Classic Prussian / navy blueprint paper (#102B50).
pub const CLEAR_COLOR_BLUEPRINT: Color = Color::srgb(0.0627, 0.1686, 0.3137);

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

pub fn preset_texture_key(preset: &str) -> String {
    format!("{PRESET_TEXTURE_PREFIX}{preset}")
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

/// Repeats per world-meter (mesh UVs are in meters).
fn preset_uv_tiles_per_meter(preset: Option<&str>) -> f32 {
    match preset {
        Some("wood") => 0.55,
        Some("tile") => 2.2,
        Some("concrete") => 0.7,
        Some("plaster") => 1.2,
        Some("paint") => 1.5,
        _ => 1.0,
    }
}

fn repeating_linear_sampler() -> ImageSampler {
    ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        address_mode_w: ImageAddressMode::Repeat,
        ..ImageSamplerDescriptor::linear()
    })
}

fn hash2(x: u32, y: u32) -> f32 {
    let mut n = x
        .wrapping_mul(374761393)
        .wrapping_add(y.wrapping_mul(668265263));
    n = (n ^ (n >> 13)).wrapping_mul(1274126177);
    (n & 0xffff) as f32 / 65535.0
}

/// Procedural albedo for built-in presets (white-ish so finish color tints via `base_color`).
pub fn generate_preset_image(preset: &str) -> Image {
    const N: u32 = 128;
    let mut data = vec![0u8; (N * N * 4) as usize];
    for y in 0..N {
        for x in 0..N {
            let fx = x as f32 / N as f32;
            let fy = y as f32 / N as f32;
            let n = hash2(x, y);
            let (r, g, b) = match preset {
                "wood" => {
                    let grain = ((fy * 18.0 + (fx * 3.0).sin() * 0.35).fract() - 0.5).abs();
                    let ring = ((fy * 6.0).sin() * 0.5 + 0.5) * 0.12;
                    let v = 0.78 + grain * 0.28 + ring + (n - 0.5) * 0.06;
                    let v = v.clamp(0.45, 1.0);
                    (v, v * 0.82, v * 0.55)
                }
                "tile" => {
                    let gx = (fx * 4.0).fract();
                    let gy = (fy * 4.0).fract();
                    let grout = (gx < 0.08 || gy < 0.08) as u8 as f32;
                    let v = 0.92 - grout * 0.45 + (n - 0.5) * 0.04;
                    (v, v, v * 0.98)
                }
                "concrete" => {
                    let v = 0.72 + (n - 0.5) * 0.22 + ((fx * 11.0).sin() * (fy * 9.0).cos()) * 0.04;
                    let v = v.clamp(0.4, 0.95);
                    (v, v, v * 0.98)
                }
                "plaster" => {
                    let v = 0.9 + (n - 0.5) * 0.08;
                    (v, v, v * 0.99)
                }
                // paint / default: soft noise so preset changes are visible
                _ => {
                    let v = 0.94 + (n - 0.5) * 0.05;
                    (v, v, v)
                }
            };
            let i = ((y * N + x) * 4) as usize;
            data[i] = (r.clamp(0.0, 1.0) * 255.0) as u8;
            data[i + 1] = (g.clamp(0.0, 1.0) * 255.0) as u8;
            data[i + 2] = (b.clamp(0.0, 1.0) * 255.0) as u8;
            data[i + 3] = 255;
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: N,
            height: N,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = repeating_linear_sampler();
    image
}

/// Translucent cyan fills on Prussian blue — no textures / PBR.
fn blueprint_surface_material(kind: SurfaceKind, highlighted: bool) -> StandardMaterial {
    let (rgb, alpha) = match kind {
        SurfaceKind::Floor => ([0.40, 0.62, 0.88], 0.22),
        SurfaceKind::Ceiling => ([0.48, 0.70, 0.92], 0.10),
        SurfaceKind::Wall(_) => ([0.55, 0.78, 0.96], 0.16),
    };
    let alpha = if highlighted {
        (alpha + 0.12_f32).min(0.45_f32)
    } else {
        alpha
    };
    blueprint_fill(Color::srgba(rgb[0], rgb[1], rgb[2], alpha))
}

fn blueprint_fill(color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        base_color_texture: None,
        unlit: true,
        alpha_mode: AlphaMode::Blend,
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
        return blueprint_surface_material(kind, highlighted);
    }

    let preset = finish.texture_preset.as_deref();
    let (roughness, metallic, reflectance) = preset_params(preset);
    let mut color = Color::srgb(finish.color[0], finish.color[1], finish.color[2]);
    if highlighted {
        color = Color::srgb(
            (finish.color[0] * 0.85 + 0.25).min(1.0),
            (finish.color[1] * 0.85 + 0.35).min(1.0),
            (finish.color[2] * 0.85 + 0.45).min(1.0),
        );
    }

    // Custom upload wins; otherwise use generated preset albedo when a preset is set.
    let (base_color_texture, uv_tiles) = if let Some(id) = finish.texture_asset_id.as_ref() {
        let handle = texture_handles
            .get(id)
            .cloned()
            .filter(|h| textures.get(h).is_some());
        (handle, 1.0)
    } else if let Some(p) = preset {
        let key = preset_texture_key(p);
        let handle = texture_handles
            .get(&key)
            .cloned()
            .filter(|h| textures.get(h).is_some());
        (handle, preset_uv_tiles_per_meter(preset))
    } else {
        (None, 1.0)
    };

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
        uv_transform: Affine2::from_scale(Vec2::splat(uv_tiles)),
        ..default()
    }
}

pub fn furniture_blueprint_material() -> StandardMaterial {
    blueprint_fill(Color::srgba(0.62, 0.84, 0.98, 0.20))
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
            blueprint_fill(Color::srgba(0.55, 0.78, 0.96, 0.16))
        }
        (true, SharedRoomMaterialKind::DefaultFloor) => {
            blueprint_fill(Color::srgba(0.40, 0.62, 0.88, 0.22))
        }
        (true, SharedRoomMaterialKind::WallCap) => {
            blueprint_fill(Color::srgba(0.70, 0.88, 1.0, 0.35))
        }
        (true, SharedRoomMaterialKind::DoorFrame) => {
            blueprint_fill(Color::srgba(0.75, 0.90, 1.0, 0.40))
        }
        (true, SharedRoomMaterialKind::DoorLeaf) => {
            blueprint_fill(Color::srgba(0.60, 0.82, 0.98, 0.25))
        }
        (true, SharedRoomMaterialKind::WindowGlass) => {
            blueprint_fill(Color::srgba(0.55, 0.85, 1.0, 0.12))
        }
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
    // Mesh UVs are in meters — repeat so textures tile across walls/floors.
    let mut image = Image::from_buffer(
        &tex.data,
        image_type,
        CompressedImageFormats::NONE,
        true,
        repeating_linear_sampler(),
        RenderAssetUsages::default(),
    )
    .ok()?;
    image.sampler = repeating_linear_sampler();
    Some(image)
}
