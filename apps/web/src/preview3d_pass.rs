//! Off-screen Image-to-3D preview: dedicated render layer → texture → egui dialog.

use bevy::camera::{ClearColorConfig, RenderTarget, visibility::RenderLayers};
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
};
use bevy_egui::{EguiTextureHandle, EguiUserTextures, egui};

use crate::image3d_client::Image3dUiState;

/// Render layer used only by the Image-to-3D preview pass (main scene stays on layer 0).
pub const PREVIEW3D_LAYER: usize = 1;

const PREVIEW_TEX_SIZE: u32 = 768;

#[derive(Resource)]
pub struct Preview3dPass {
    /// Kept so the RTT asset stays owned even if egui drops the strong handle.
    #[allow(dead_code)]
    pub image: Handle<Image>,
    pub egui_texture_id: egui::TextureId,
}

#[derive(Component)]
pub struct Preview3dCamera;

pub fn preview3d_render_layers() -> RenderLayers {
    RenderLayers::layer(PREVIEW3D_LAYER)
}

pub fn setup_preview3d_pass(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut egui_user_textures: ResMut<EguiUserTextures>,
) {
    let size = Extent3d {
        width: PREVIEW_TEX_SIZE,
        height: PREVIEW_TEX_SIZE,
        ..default()
    };

    let mut image = Image {
        texture_descriptor: TextureDescriptor {
            label: Some("image3d_preview_rtt"),
            size,
            dimension: TextureDimension::D2,
            format: TextureFormat::Bgra8UnormSrgb,
            mip_level_count: 1,
            sample_count: 1,
            usage: TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_DST
                | TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        },
        ..default()
    };
    image.resize(size);

    let image_handle = images.add(image);
    let egui_texture_id =
        egui_user_textures.add_image(EguiTextureHandle::Strong(image_handle.clone()));

    commands.insert_resource(Preview3dPass {
        image: image_handle.clone(),
        egui_texture_id,
    });

    let layer = preview3d_render_layers();

    // Dedicated lights so the dialog preview stays readable regardless of room lighting.
    commands.spawn((
        Name::new("Preview3dKeyLight"),
        PointLight {
            intensity: 2_400_000.0,
            range: 20.0,
            shadow_maps_enabled: false,
            color: Color::srgb(1.0, 0.98, 0.94),
            ..default()
        },
        Transform::from_xyz(2.8, 4.2, 3.4),
        layer.clone(),
    ));
    commands.spawn((
        Name::new("Preview3dFillLight"),
        PointLight {
            intensity: 900_000.0,
            range: 18.0,
            shadow_maps_enabled: false,
            color: Color::srgb(0.75, 0.85, 1.0),
            ..default()
        },
        Transform::from_xyz(-3.0, 2.4, -2.2),
        layer.clone(),
    ));
    commands.spawn((
        Name::new("Preview3dRimLight"),
        PointLight {
            intensity: 600_000.0,
            range: 16.0,
            shadow_maps_enabled: false,
            color: Color::srgb(1.0, 0.95, 0.9),
            ..default()
        },
        Transform::from_xyz(0.4, 1.2, -3.6),
        layer.clone(),
    ));

    // Never add PrimaryEguiContext here — window pointer routing must stay on MainCamera.
    commands.spawn((
        Name::new("Preview3dCamera"),
        Preview3dCamera,
        Camera3d::default(),
        Camera {
            order: -1,
            is_active: false,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.14, 0.15, 0.17)),
            ..default()
        },
        RenderTarget::Image(image_handle.into()),
        Transform::from_xyz(2.2, 1.6, 2.6).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y),
        layer,
    ));
}

/// Enable the RTT camera only while the preview dialog is open, and frame the model.
pub fn sync_preview3d_camera(
    image3d: Res<Image3dUiState>,
    mut cameras: Query<(&mut Camera, &mut Transform), With<Preview3dCamera>>,
) {
    let Ok((mut camera, mut transform)) = cameras.single_mut() else {
        return;
    };

    let want = image3d.preview_dialog_open && image3d.completed_preview_def.is_some();
    camera.is_active = want;
    if !want {
        return;
    }

    let Some(def) = image3d.completed_preview_def.as_ref() else {
        return;
    };

    use crate::image3d_client::UiScaleMode;
    use furniture::GeometrySpec;

    // Domain crates pin glam 0.30; Bevy 0.20 uses glam 0.33 — convert by components.
    let nat = match &def.geometry {
        GeometrySpec::ImportedModel {
            natural_bounds: Some(b),
            ..
        } => *b,
        _ => [def.dimensions.x, def.dimensions.y, def.dimensions.z],
    };
    let dims = if image3d.use_target_dimensions {
        match image3d.scale_mode {
            UiScaleMode::NativeRaw => nat,
            UiScaleMode::ExactNonUniform => {
                [image3d.target_w, image3d.target_h, image3d.target_d]
            }
            UiScaleMode::UniformFit => {
                let s = image3d.target_h / nat[1].max(1e-4);
                [nat[0] * s, nat[1] * s, nat[2] * s]
            }
        }
    } else {
        [def.dimensions.x, def.dimensions.y, def.dimensions.z]
    };

    let focus = Vec3::new(0.0, dims[1] * 0.5, 0.0);
    let extent = dims[0].max(dims[1]).max(dims[2]).max(0.25);
    let distance = extent * 2.35;
    let eye = focus + Vec3::new(distance * 0.72, distance * 0.42, distance * 0.78);
    *transform = Transform::from_translation(eye).looking_at(focus, Vec3::Y);
}
