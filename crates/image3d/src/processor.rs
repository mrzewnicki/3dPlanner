//! `ImportedModelProcessor`: GLB binary validation, coordinate/pivot/scale normalization,
//! simplified XZ convex footprint generation, and `AssetStore` persistence.

use crate::error::Image3dError;
use crate::image_prep::PreparedFurnitureInput;
use crate::model_manager::compute_bytes_sha256;
use crate::types::{
    DimensionStatus, GeneratedAssetMetadata, GenerationSettings, GpuBackendKind,
    ProviderGenerationOutput, ScaleMode,
};
use chrono::Utc;
use collision::compute_convex_hull_xz;
use furniture::{
    ComplexityLevel, FurnitureCategory, FurnitureDefinition, GeometrySpec, ImportedCollisionShape,
    MaterialSpec,
};
use glam::{Mat4, Vec3};
use std::path::Path;
use storage::AssetStore;

pub const MAX_GLB_BYTES: usize = 64 * 1024 * 1024; // 64 MiB
pub const MAX_GLB_TRIANGLES: u32 = 500_000;

#[derive(Debug, Clone)]
pub struct ValidatedGlbReport {
    pub vertex_count: u32,
    pub triangle_count: u32,
    pub has_normals: bool,
    pub has_texcoords: bool,
    pub material_count: usize,
    pub texture_count: usize,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub natural_extents: [f32; 3],
    pub base_color_factor: [f32; 3],
    pub roughness_factor: f32,
    pub metallic_factor: f32,
}

#[derive(Debug, Clone)]
pub struct NormalizedGlbResult {
    pub optimized_glb_bytes: Vec<u8>,
    pub report: ValidatedGlbReport,
    pub final_dimensions_m: [f32; 3],
    pub dimension_status: DimensionStatus,
    pub proportion_deviation: Option<f32>,
    pub convex_hull_xz: Vec<[f32; 2]>,
}

#[derive(Debug, Clone, Default)]
pub struct ImportedModelProcessor;

impl ImportedModelProcessor {
    pub fn new() -> Self {
        Self
    }

    /// Strictly validate binary `.glb` header, chunks, self-contained buffers, finite geometry, and embedded textures.
    pub fn validate_glb_bytes(&self, bytes: &[u8]) -> Result<ValidatedGlbReport, Image3dError> {
        if bytes.len() < 20 {
            return Err(Image3dError::InvalidGlb(
                "file is shorter than the 20-byte GLB header".into(),
            ));
        }
        if bytes.len() > MAX_GLB_BYTES {
            return Err(Image3dError::InvalidGlb(format!(
                "GLB exceeds maximum size of {} MB",
                MAX_GLB_BYTES / (1024 * 1024)
            )));
        }
        if &bytes[0..4] != b"glTF" {
            return Err(Image3dError::InvalidGlb(
                "invalid GLB magic header (expected `glTF`)".into(),
            ));
        }
        let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        if version != 2 {
            return Err(Image3dError::InvalidGlb(format!(
                "unsupported glTF binary version {version} (expected 2)"
            )));
        }
        let declared_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        if declared_len != bytes.len() {
            return Err(Image3dError::InvalidGlb(format!(
                "GLB header length ({declared_len}) does not match actual file length ({})",
                bytes.len()
            )));
        }

        let glb = gltf::binary::Glb::from_slice(bytes)
            .map_err(|e| Image3dError::InvalidGlb(format!("corrupt GLB chunk layout: {e}")))?;
        if glb.bin.is_none() {
            return Err(Image3dError::InvalidGlb(
                "GLB is missing required BIN geometry/texture chunk".into(),
            ));
        }

        let parsed = gltf::Gltf::from_slice(bytes)
            .map_err(|e| Image3dError::InvalidGlb(format!("invalid glTF JSON chunk: {e}")))?;

        // Reject external file/network URIs so every imported asset is 100% self-contained.
        for buf in parsed.buffers() {
            if let gltf::buffer::Source::Uri(uri) = buf.source() {
                return Err(Image3dError::InvalidGlb(format!(
                    "external buffer URI `{uri}` is not permitted in self-contained GLB"
                )));
            }
        }
        for img in parsed.images() {
            if let gltf::image::Source::Uri { uri, .. } = img.source() {
                return Err(Image3dError::InvalidGlb(format!(
                    "external image URI `{uri}` is not permitted in self-contained GLB"
                )));
            }
        }

        let (document, buffers, images) = gltf::import_slice(bytes).map_err(|e| {
            Image3dError::InvalidGlb(format!(
                "failed decoding GLB buffers or embedded textures: {e}"
            ))
        })?;

        // Ensure every embedded image decoded to non-empty pixels.
        for (idx, img_data) in images.iter().enumerate() {
            if img_data.width == 0 || img_data.height == 0 || img_data.pixels.is_empty() {
                return Err(Image3dError::InvalidGlb(format!(
                    "embedded texture #{idx} has zero dimensions"
                )));
            }
        }

        let mut total_vertices = 0_u32;
        let mut total_triangles = 0_u32;
        let mut has_normals = false;
        let mut has_texcoords = false;
        let mut bmin = Vec3::splat(f32::INFINITY);
        let mut bmax = Vec3::splat(f32::NEG_INFINITY);

        let node_transforms = collect_mesh_world_transforms(&document);

        for mesh in document.meshes() {
            let transforms = node_transforms
                .get(&mesh.index())
                .cloned()
                .unwrap_or_else(|| vec![Mat4::IDENTITY]);

            for prim in mesh.primitives() {
                if prim.mode() != gltf::mesh::Mode::Triangles {
                    return Err(Image3dError::InvalidGlb(format!(
                        "unsupported primitive topology `{:?}` (only Triangles allowed)",
                        prim.mode()
                    )));
                }
                let reader = prim.reader(|buffer| Some(&buffers[buffer.index()]));
                let positions: Vec<[f32; 3]> = reader
                    .read_positions()
                    .ok_or_else(|| {
                        Image3dError::InvalidGlb(
                            "mesh primitive missing required POSITION attribute".into(),
                        )
                    })?
                    .collect();

                if positions.is_empty() {
                    continue;
                }
                for p in &positions {
                    if !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
                        return Err(Image3dError::InvalidGlb(
                            "mesh contains NaN or infinite vertex coordinates".into(),
                        ));
                    }
                }

                if reader.read_normals().is_some() {
                    has_normals = true;
                }
                if reader.read_tex_coords(0).is_some() {
                    has_texcoords = true;
                }

                let tri_count = if let Some(indices) = reader.read_indices() {
                    (indices.into_u32().count() / 3) as u32
                } else {
                    (positions.len() / 3) as u32
                };

                for xf in &transforms {
                    total_vertices = total_vertices.saturating_add(positions.len() as u32);
                    total_triangles = total_triangles.saturating_add(tri_count);
                    for &p in &positions {
                        let wp = xf.transform_point3(Vec3::from_array(p));
                        bmin = bmin.min(wp);
                        bmax = bmax.max(wp);
                    }
                }
            }
        }

        if total_vertices < 3 || total_triangles == 0 {
            return Err(Image3dError::InvalidGlb(
                "GLB contains zero renderable triangles".into(),
            ));
        }
        if total_triangles > MAX_GLB_TRIANGLES {
            return Err(Image3dError::InvalidGlb(format!(
                "GLB triangle count ({total_triangles}) exceeds safety limit ({MAX_GLB_TRIANGLES})"
            )));
        }

        let extents = bmax - bmin;
        if extents.x < 1e-5 || extents.y < 1e-5 || extents.z < 1e-5 {
            return Err(Image3dError::InvalidGlb(format!(
                "degenerate zero-volume mesh bounding box: {:?}",
                extents.to_array()
            )));
        }

        let (base_color_factor, roughness_factor, metallic_factor) = document
            .materials()
            .next()
            .map(|mat| {
                let pbr = mat.pbr_metallic_roughness();
                let c = pbr.base_color_factor();
                (
                    [c[0], c[1], c[2]],
                    pbr.roughness_factor(),
                    pbr.metallic_factor(),
                )
            })
            .unwrap_or(([0.78, 0.76, 0.73], 0.78, 0.05));

        Ok(ValidatedGlbReport {
            vertex_count: total_vertices,
            triangle_count: total_triangles,
            has_normals,
            has_texcoords,
            material_count: document.materials().count(),
            texture_count: document.textures().count(),
            bounds_min: bmin.to_array(),
            bounds_max: bmax.to_array(),
            natural_extents: extents.to_array(),
            base_color_factor,
            roughness_factor,
            metallic_factor,
        })
    }

    /// Normalize a validated GLB into planner scene conventions:
    /// - Right-handed `Y-up`
    /// - Floor contact plane at `Y = 0.0` (`min.y == 0.0`)
    /// - Horizontally centered at `X = 0.0`, `Z = 0.0`
    /// - Scaled to meters according to `scale_mode` & `target_dimensions_m`
    /// - Node transforms reset to identity so mesh vertex coordinates directly match world meters.
    pub fn normalize_and_scale_glb(
        &self,
        raw_glb_bytes: &[u8],
        category: FurnitureCategory,
        target_dimensions_m: Option<[f32; 3]>,
        input_dimension_status: DimensionStatus,
        scale_mode: ScaleMode,
    ) -> Result<NormalizedGlbResult, Image3dError> {
        let report = self.validate_glb_bytes(raw_glb_bytes)?;
        let nat = Vec3::from_array(report.natural_extents);

        let (scale_vec, resolved_dim_status, proportion_deviation) = compute_scale_vector(
            nat,
            category,
            target_dimensions_m,
            input_dimension_status,
            scale_mode,
        );

        let glb = gltf::binary::Glb::from_slice(raw_glb_bytes)
            .map_err(|e| Image3dError::InvalidGlb(e.to_string()))?;
        let mut json_root: serde_json::Value = serde_json::from_slice(&glb.json)
            .map_err(|e| Image3dError::InvalidGlb(format!("JSON parse failed: {e}")))?;
        let mut bin_data: Vec<u8> = glb
            .bin
            .ok_or_else(|| Image3dError::InvalidGlb("missing BIN chunk".into()))?
            .into_owned();

        // Collect world transforms per mesh before clearing node local transforms to identity.
        let (document, _buffers, _images) = gltf::import_slice(raw_glb_bytes)
            .map_err(|e| Image3dError::InvalidGlb(e.to_string()))?;
        let mesh_transforms = collect_mesh_world_transforms(&document);

        let raw_min = Vec3::from_array(report.bounds_min);
        let raw_max = Vec3::from_array(report.bounds_max);
        let center_x = (raw_min.x + raw_max.x) * 0.5;
        let center_z = (raw_min.z + raw_max.z) * 0.5;
        let bottom_y = raw_min.y;

        let mut xz_samples: Vec<[f32; 2]> = Vec::new();
        let mut new_global_min = Vec3::splat(f32::INFINITY);
        let mut new_global_max = Vec3::splat(f32::NEG_INFINITY);

        // Track which POSITION / NORMAL accessors have already been transformed so shared accessors aren't double-scaled.
        let mut visited_pos_accessors = std::collections::HashSet::new();
        let mut visited_norm_accessors = std::collections::HashSet::new();

        for mesh in document.meshes() {
            let xf = mesh_transforms
                .get(&mesh.index())
                .and_then(|v| v.first().copied())
                .unwrap_or(Mat4::IDENTITY);
            let normal_mat = xf.inverse().transpose();

            for prim in mesh.primitives() {
                for (semantic, accessor) in prim.attributes() {
                    if semantic == gltf::Semantic::Positions
                        && visited_pos_accessors.insert(accessor.index())
                    {
                        if accessor.data_type() != gltf::accessor::DataType::F32
                            || accessor.dimensions() != gltf::accessor::Dimensions::Vec3
                        {
                            return Err(Image3dError::InvalidGlb(
                                "POSITION accessor must be FLOAT VEC3".into(),
                            ));
                        }
                        let view = accessor.view().ok_or_else(|| {
                            Image3dError::InvalidGlb("sparse POSITION accessor unsupported".into())
                        })?;
                        let stride = view.stride().unwrap_or(12);
                        let base_offset = view.offset() + accessor.offset();
                        let count = accessor.count();

                        let mut acc_min = Vec3::splat(f32::INFINITY);
                        let mut acc_max = Vec3::splat(f32::NEG_INFINITY);

                        for i in 0..count {
                            let off = base_offset + i * stride;
                            if off + 12 > bin_data.len() {
                                return Err(Image3dError::InvalidGlb(
                                    "POSITION accessor out of BIN bounds".into(),
                                ));
                            }
                            let px = f32::from_le_bytes(bin_data[off..off + 4].try_into().unwrap());
                            let py =
                                f32::from_le_bytes(bin_data[off + 4..off + 8].try_into().unwrap());
                            let pz =
                                f32::from_le_bytes(bin_data[off + 8..off + 12].try_into().unwrap());

                            let wp = xf.transform_point3(Vec3::new(px, py, pz));
                            let nx = (wp.x - center_x) * scale_vec.x;
                            let ny = (wp.y - bottom_y) * scale_vec.y;
                            let nz = (wp.z - center_z) * scale_vec.z;
                            let np = Vec3::new(nx, ny, nz);

                            bin_data[off..off + 4].copy_from_slice(&np.x.to_le_bytes());
                            bin_data[off + 4..off + 8].copy_from_slice(&np.y.to_le_bytes());
                            bin_data[off + 8..off + 12].copy_from_slice(&np.z.to_le_bytes());

                            acc_min = acc_min.min(np);
                            acc_max = acc_max.max(np);
                            new_global_min = new_global_min.min(np);
                            new_global_max = new_global_max.max(np);

                            // Subsample XZ points for fast 2D convex hull
                            if count <= 4096 || i % (count / 2048).max(1) == 0 {
                                xz_samples.push([np.x, np.z]);
                            }
                        }

                        // Update accessor min/max in JSON chunk
                        if let Some(acc_json) = json_root
                            .get_mut("accessors")
                            .and_then(|a| a.as_array_mut())
                            .and_then(|arr| arr.get_mut(accessor.index()))
                            .and_then(|v| v.as_object_mut())
                        {
                            acc_json.insert(
                                "min".into(),
                                serde_json::json!([acc_min.x, acc_min.y, acc_min.z]),
                            );
                            acc_json.insert(
                                "max".into(),
                                serde_json::json!([acc_max.x, acc_max.y, acc_max.z]),
                            );
                        }
                    } else if semantic == gltf::Semantic::Normals
                        && visited_norm_accessors.insert(accessor.index())
                        && accessor.data_type() == gltf::accessor::DataType::F32
                        && accessor.dimensions() == gltf::accessor::Dimensions::Vec3
                        && let Some(view) = accessor.view()
                    {
                        let stride = view.stride().unwrap_or(12);
                        let base_offset = view.offset() + accessor.offset();
                        let inv_scale = Vec3::new(
                            1.0 / scale_vec.x.max(1e-5),
                            1.0 / scale_vec.y.max(1e-5),
                            1.0 / scale_vec.z.max(1e-5),
                        );
                        for i in 0..accessor.count() {
                            let off = base_offset + i * stride;
                            if off + 12 > bin_data.len() {
                                break;
                            }
                            let nx = f32::from_le_bytes(bin_data[off..off + 4].try_into().unwrap());
                            let ny =
                                f32::from_le_bytes(bin_data[off + 4..off + 8].try_into().unwrap());
                            let nz =
                                f32::from_le_bytes(bin_data[off + 8..off + 12].try_into().unwrap());
                            let wn = normal_mat.transform_vector3(Vec3::new(nx, ny, nz));
                            let sn = (wn * inv_scale).normalize_or_zero();
                            let sn = if sn.length_squared() < 1e-6 {
                                Vec3::Y
                            } else {
                                sn
                            };
                            bin_data[off..off + 4].copy_from_slice(&sn.x.to_le_bytes());
                            bin_data[off + 4..off + 8].copy_from_slice(&sn.y.to_le_bytes());
                            bin_data[off + 8..off + 12].copy_from_slice(&sn.z.to_le_bytes());
                        }
                    }
                }
            }
        }

        // Clear node local transforms to identity because world transforms are now baked into vertices.
        if let Some(nodes) = json_root.get_mut("nodes").and_then(|n| n.as_array_mut()) {
            for node in nodes {
                if let Some(obj) = node.as_object_mut() {
                    obj.remove("matrix");
                    obj.remove("translation");
                    obj.remove("rotation");
                    obj.remove("scale");
                }
            }
        }

        let optimized_glb_bytes = pack_glb(&json_root, &bin_data)?;
        // Re-validate our emitted GLB to guarantee 100% spec conformance!
        let final_report = self.validate_glb_bytes(&optimized_glb_bytes)?;

        let final_extents = (new_global_max - new_global_min).to_array();
        let convex_hull_xz = compute_convex_hull_xz(&xz_samples, 20);

        Ok(NormalizedGlbResult {
            optimized_glb_bytes,
            report: final_report,
            final_dimensions_m: final_extents,
            dimension_status: resolved_dim_status,
            proportion_deviation,
            convex_hull_xz,
        })
    }

    /// Persist all artifacts (`source-image.png`, `preprocessed-image.png`, `original-model.glb`,
    /// `optimized-model.glb`, `thumbnail.png`, `metadata.json`) into `AssetStore` and return
    /// `(GeneratedAssetMetadata, FurnitureDefinition)`.
    #[allow(clippy::too_many_arguments)]
    pub async fn process_and_store(
        &self,
        store: &dyn AssetStore,
        asset_id: &str,
        prepared: &PreparedFurnitureInput,
        gen_out: &ProviderGenerationOutput,
        settings: &GenerationSettings,
        gpu_backend: GpuBackendKind,
        gpu_name: &str,
        approved_to_library: bool,
    ) -> Result<(GeneratedAssetMetadata, FurnitureDefinition), Image3dError> {
        let raw_glb_bytes = std::fs::read(&gen_out.output_glb_path).map_err(|e| {
            Image3dError::Storage(format!(
                "failed reading generated GLB `{}`: {e}",
                gen_out.output_glb_path.display()
            ))
        })?;
        let preprocessed_bytes = match &gen_out.preprocessed_image_path {
            Some(p) if p.is_file() => {
                std::fs::read(p).unwrap_or_else(|_| prepared.normalized_png.clone())
            }
            _ => prepared.normalized_png.clone(),
        };

        let raw_report = self.validate_glb_bytes(&raw_glb_bytes)?;
        let normalized = self.normalize_and_scale_glb(
            &raw_glb_bytes,
            prepared.category,
            prepared.target_dimensions_m,
            prepared.dimension_status,
            settings.scale_mode,
        )?;

        // Prefer segmented RGBA image for cleaner thumbnail if available.
        let thumb_bytes = if let Ok(seg_img) = image::load_from_memory(&preprocessed_bytes) {
            let sq = crate::image_prep::render_square_thumbnail(&seg_img, 256);
            let mut buf = Vec::new();
            if sq
                .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
                .is_ok()
            {
                buf
            } else {
                prepared.thumbnail_png.clone()
            }
        } else {
            prepared.thumbnail_png.clone()
        };

        let prefix = format!("furniture-assets/{asset_id}");
        let source_image_key = store
            .put(
                &format!("{prefix}/source-image.png"),
                &prepared.normalized_png,
            )
            .await?;
        let preprocessed_image_key = store
            .put(
                &format!("{prefix}/preprocessed-image.png"),
                &preprocessed_bytes,
            )
            .await?;
        let original_glb_key = store
            .put(&format!("{prefix}/original-model.glb"), &raw_glb_bytes)
            .await?;
        let optimized_glb_key = store
            .put(
                &format!("{prefix}/optimized-model.glb"),
                &normalized.optimized_glb_bytes,
            )
            .await?;
        let thumbnail_key = store
            .put(&format!("{prefix}/thumbnail.png"), &thumb_bytes)
            .await?;

        let original_sha = compute_bytes_sha256(&raw_glb_bytes);
        let optimized_sha = compute_bytes_sha256(&normalized.optimized_glb_bytes);

        let metadata = GeneratedAssetMetadata {
            asset_id: asset_id.to_string(),
            created_at: Utc::now(),
            name: prepared.name.clone(),
            category: prepared.category,
            provider: gen_out.provider,
            model_id: gen_out.model_id.clone(),
            model_revision: gen_out.model_revision.clone(),
            code_commit: gen_out.code_commit.clone(),
            gpu_backend,
            gpu_name: gpu_name.to_string(),
            settings: settings.clone(),
            dimension_status: normalized.dimension_status,
            natural_bounds_m: raw_report.natural_extents,
            final_dimensions_m: normalized.final_dimensions_m,
            target_dimensions_m: prepared.target_dimensions_m,
            proportion_deviation: normalized.proportion_deviation,
            vertex_count: normalized.report.vertex_count,
            triangle_count: normalized.report.triangle_count,
            original_glb_key,
            original_glb_sha256: original_sha,
            optimized_glb_key: optimized_glb_key.clone(),
            optimized_glb_sha256: optimized_sha.clone(),
            source_image_key,
            preprocessed_image_key,
            thumbnail_key: thumbnail_key.clone(),
            product_url: prepared.product_url.clone(),
            brand: prepared.brand.clone(),
            description: prepared.description.clone(),
            approved_to_library,
            timings_ms: gen_out.timings_ms.clone(),
        };

        let meta_json = serde_json::to_vec_pretty(&metadata)
            .map_err(|e| Image3dError::Storage(e.to_string()))?;
        store
            .put(&format!("{prefix}/metadata.json"), &meta_json)
            .await?;

        let definition = build_definition_from_metadata(&metadata, &normalized.convex_hull_xz);
        Ok((metadata, definition))
    }

    /// Re-scale an existing asset's `original-model.glb` when the user adjusts dimensions/scale mode before or during approval.
    pub async fn rescale_stored_asset(
        &self,
        store: &dyn AssetStore,
        mut meta: GeneratedAssetMetadata,
        new_name: Option<String>,
        new_category: Option<FurnitureCategory>,
        new_dimensions_m: Option<[f32; 3]>,
        new_scale_mode: Option<ScaleMode>,
    ) -> Result<(GeneratedAssetMetadata, FurnitureDefinition), Image3dError> {
        if let Some(n) = new_name
            && !n.trim().is_empty()
        {
            meta.name = n.trim().to_string();
        }
        if let Some(cat) = new_category {
            meta.category = cat;
        }
        if let Some(dims) = new_dimensions_m {
            crate::image_prep::validate_target_dimensions(dims)?;
            meta.target_dimensions_m = Some(dims);
            meta.dimension_status = DimensionStatus::UserProvided;
        }
        if let Some(sm) = new_scale_mode {
            meta.settings.scale_mode = sm;
        }

        let orig_bytes = store.get(&meta.original_glb_key).await?;
        let normalized = self.normalize_and_scale_glb(
            &orig_bytes,
            meta.category,
            meta.target_dimensions_m,
            meta.dimension_status,
            meta.settings.scale_mode,
        )?;

        store
            .put(&meta.optimized_glb_key, &normalized.optimized_glb_bytes)
            .await?;
        meta.optimized_glb_sha256 = compute_bytes_sha256(&normalized.optimized_glb_bytes);
        meta.final_dimensions_m = normalized.final_dimensions_m;
        meta.dimension_status = normalized.dimension_status;
        meta.proportion_deviation = normalized.proportion_deviation;

        let def = build_definition_from_metadata(&meta, &normalized.convex_hull_xz);
        Ok((meta, def))
    }
}

pub fn build_definition_from_metadata(
    meta: &GeneratedAssetMetadata,
    convex_hull_xz: &[[f32; 2]],
) -> FurnitureDefinition {
    let collision = if convex_hull_xz.len() >= 3 {
        Some(ImportedCollisionShape::ConvexFootprint {
            hull_xz: convex_hull_xz.to_vec(),
        })
    } else {
        Some(ImportedCollisionShape::BoundingBox)
    };
    let scale_mode_str = serde_json::to_value(meta.settings.scale_mode)
        .ok()
        .and_then(|v| v.as_str().map(String::from));

    FurnitureDefinition {
        id: format!("gen3d_{}", meta.asset_id),
        name: meta.name.clone(),
        category: meta.category,
        dimensions: Vec3::from_array(meta.final_dimensions_m),
        geometry: GeometrySpec::ImportedModel {
            path: meta.optimized_glb_key.clone(),
            asset_id: Some(meta.asset_id.clone()),
            natural_bounds: Some(meta.natural_bounds_m),
            scale_mode: scale_mode_str,
            collision,
            thumbnail_path: Some(meta.thumbnail_key.clone()),
            sha256: Some(meta.optimized_glb_sha256.clone()),
        },
        materials: vec![MaterialSpec::solid(
            "Generated PBR",
            [0.80, 0.78, 0.75],
            0.78,
        )],
        complexity: ComplexityLevel::High,
        product_url: meta.product_url.clone(),
        brand: meta.brand.clone(),
        description: meta.description.clone(),
        image_urls: vec![format!("/api/assets/{}", meta.thumbnail_key)],
    }
}

fn category_default_height_m(cat: FurnitureCategory) -> f32 {
    match cat {
        FurnitureCategory::Seating => 0.82,
        FurnitureCategory::Table => 0.75,
        FurnitureCategory::Desk => 0.75,
        FurnitureCategory::Sleeping => 0.90,
        FurnitureCategory::Storage => 1.65,
        FurnitureCategory::Media => 0.55,
        FurnitureCategory::Kitchen => 0.90,
        FurnitureCategory::Bathroom => 0.85,
    }
}

fn compute_scale_vector(
    natural: Vec3,
    category: FurnitureCategory,
    target_dims: Option<[f32; 3]>,
    input_status: DimensionStatus,
    scale_mode: ScaleMode,
) -> (Vec3, DimensionStatus, Option<f32>) {
    match scale_mode {
        ScaleMode::NativeRaw => (Vec3::ONE, input_status, None),
        ScaleMode::ExactNonUniform => {
            if let Some([tw, th, td]) = target_dims {
                (
                    Vec3::new(
                        tw / natural.x.max(1e-5),
                        th / natural.y.max(1e-5),
                        td / natural.z.max(1e-5),
                    ),
                    input_status,
                    Some(0.0),
                )
            } else {
                let s = category_default_height_m(category) / natural.y.max(1e-5);
                (Vec3::splat(s), DimensionStatus::Estimated, None)
            }
        }
        ScaleMode::UniformFit => {
            if let Some([tw, th, td]) = target_dims {
                let s = th / natural.y.max(1e-5);
                let scaled_w = natural.x * s;
                let scaled_d = natural.z * s;
                let dev_w = ((scaled_w - tw) / tw.max(1e-4)).abs();
                let dev_d = ((scaled_d - td) / td.max(1e-4)).abs();
                (Vec3::splat(s), input_status, Some(dev_w.max(dev_d)))
            } else {
                let s = category_default_height_m(category) / natural.y.max(1e-5);
                let status = if input_status == DimensionStatus::Unknown {
                    DimensionStatus::Estimated
                } else {
                    input_status
                };
                (Vec3::splat(s), status, None)
            }
        }
    }
}

fn collect_mesh_world_transforms(
    document: &gltf::Document,
) -> std::collections::HashMap<usize, Vec<Mat4>> {
    let mut map: std::collections::HashMap<usize, Vec<Mat4>> = std::collections::HashMap::new();
    fn visit(
        node: &gltf::Node<'_>,
        parent: Mat4,
        out: &mut std::collections::HashMap<usize, Vec<Mat4>>,
    ) {
        let local = Mat4::from_cols_array_2d(&node.transform().matrix());
        let world = parent * local;
        if let Some(mesh) = node.mesh() {
            out.entry(mesh.index()).or_default().push(world);
        }
        for child in node.children() {
            visit(&child, world, out);
        }
    }

    if let Some(scene) = document
        .default_scene()
        .or_else(|| document.scenes().next())
    {
        for root_node in scene.nodes() {
            visit(&root_node, Mat4::IDENTITY, &mut map);
        }
    } else {
        for node in document.nodes() {
            let xf = Mat4::from_cols_array_2d(&node.transform().matrix());
            if let Some(mesh) = node.mesh() {
                map.entry(mesh.index()).or_default().push(xf);
            }
        }
    }
    map
}

fn pack_glb(json_root: &serde_json::Value, bin_chunk: &[u8]) -> Result<Vec<u8>, Image3dError> {
    let mut json_bytes = serde_json::to_vec(json_root)
        .map_err(|e| Image3dError::InvalidGlb(format!("GLB JSON serialize failed: {e}")))?;
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let mut bin_padded = bin_chunk.to_vec();
    while !bin_padded.len().is_multiple_of(4) {
        bin_padded.push(0);
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin_padded.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2_u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534A_u32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin_padded.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E4942_u32.to_le_bytes());
    out.extend_from_slice(&bin_padded);
    Ok(out)
}

#[allow(dead_code)]
pub fn validate_glb_file(path: &Path) -> Result<ValidatedGlbReport, Image3dError> {
    let bytes = std::fs::read(path)
        .map_err(|e| Image3dError::InvalidGlb(format!("failed reading {}: {e}", path.display())))?;
    ImportedModelProcessor::new().validate_glb_bytes(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::build_minimal_valid_glb_bytes;

    #[test]
    fn validates_and_normalizes_pivot_floor_y0_and_scales_to_meters() {
        let proc = ImportedModelProcessor::new();
        let raw = build_minimal_valid_glb_bytes();
        // Raw mock tetrahedron has Y in [-0.2, 0.6] (height = 0.8), X in [-0.4, 0.4], Z in [-0.3, 0.3].
        let rep = proc.validate_glb_bytes(&raw).unwrap();
        assert!((rep.bounds_min[1] - (-0.2)).abs() < 1e-4);
        assert!((rep.natural_extents[1] - 0.8).abs() < 1e-4);

        // Normalize with UniformFit to target height = 1.6 m (2.0x uniform scale)
        let norm = proc
            .normalize_and_scale_glb(
                &raw,
                FurnitureCategory::Seating,
                Some([1.6, 1.6, 1.2]),
                DimensionStatus::UserProvided,
                ScaleMode::UniformFit,
            )
            .unwrap();

        // Bottom MUST sit on floor Y = 0.0, centered on X = 0.0 and Z = 0.0!
        assert!(
            norm.report.bounds_min[1].abs() < 1e-4,
            "bottom Y must be 0.0"
        );
        assert!((norm.report.bounds_max[1] - 1.6).abs() < 1e-4);
        assert!((norm.report.bounds_min[0] + norm.report.bounds_max[0]).abs() < 1e-4);
        assert!((norm.report.bounds_min[2] + norm.report.bounds_max[2]).abs() < 1e-4);
        assert!(norm.convex_hull_xz.len() >= 3);
    }

    #[test]
    fn rejects_corrupted_glb_bytes() {
        let proc = ImportedModelProcessor::new();
        assert!(proc.validate_glb_bytes(b"not a glb").is_err());
        let mut bad = build_minimal_valid_glb_bytes();
        bad.truncate(bad.len() - 5);
        assert!(proc.validate_glb_bytes(&bad).is_err());
    }
}
