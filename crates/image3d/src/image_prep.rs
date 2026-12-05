//! Input image validation, normalization, thumbnailing, and SSRF-safe product image download.

use crate::error::Image3dError;
use crate::types::DimensionStatus;
use furniture::FurnitureCategory;
use image::{DynamicImage, GenericImageView, ImageFormat};
use product::{MAX_REDIRECTS, ProductInfo, parse_public_url, resolve_and_validate_host};
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::time::Duration;

pub const MAX_INPUT_IMAGE_BYTES: usize = 20 * 1024 * 1024; // 20 MiB
pub const MIN_IMAGE_DIMENSION: u32 = 64;
pub const MAX_IMAGE_DIMENSION: u32 = 8192;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreparedFurnitureInput {
    pub name: String,
    pub category: FurnitureCategory,
    /// Normalized lossless PNG bytes ready for the Python segmentation/reconstruction worker.
    pub normalized_png: Vec<u8>,
    /// Square `256x256` PNG thumbnail for library cards & preview headers.
    pub thumbnail_png: Vec<u8>,
    pub width_px: u32,
    pub height_px: u32,
    /// Optional target physical dimensions `[width_x, height_y, depth_z]` in meters.
    pub target_dimensions_m: Option<[f32; 3]>,
    pub dimension_status: DimensionStatus,
    pub product_url: Option<String>,
    pub brand: Option<String>,
    pub description: Option<String>,
    pub source_image_url: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ImagePreparationService;

impl ImagePreparationService {
    pub fn new() -> Self {
        Self
    }

    /// Validate and normalize raw uploaded image bytes (PNG, JPEG, or WebP).
    pub fn prepare_from_bytes(
        &self,
        raw_bytes: &[u8],
        name: impl Into<String>,
        category: FurnitureCategory,
        user_dimensions_m: Option<[f32; 3]>,
        dimension_status: DimensionStatus,
    ) -> Result<PreparedFurnitureInput, Image3dError> {
        if raw_bytes.is_empty() {
            return Err(Image3dError::InvalidImage("empty image payload".into()));
        }
        if raw_bytes.len() > MAX_INPUT_IMAGE_BYTES {
            return Err(Image3dError::InvalidImage(format!(
                "image exceeds maximum size of {} MB",
                MAX_INPUT_IMAGE_BYTES / (1024 * 1024)
            )));
        }

        let format = image::guess_format(raw_bytes).map_err(|e| {
            Image3dError::InvalidImage(format!(
                "unsupported or corrupted image format (expected PNG, JPEG, WebP, GIF, BMP, or TIFF): {e}"
            ))
        })?;
        if !matches!(
            format,
            ImageFormat::Png
                | ImageFormat::Jpeg
                | ImageFormat::WebP
                | ImageFormat::Gif
                | ImageFormat::Bmp
                | ImageFormat::Tiff
        ) {
            return Err(Image3dError::InvalidImage(format!(
                "unsupported image format `{format:?}`; please provide PNG, JPEG, WebP, GIF, BMP, or TIFF"
            )));
        }

        let decoded = image::load_from_memory_with_format(raw_bytes, format).map_err(|e| {
            Image3dError::InvalidImage(format!("failed decoding image pixels: {e}"))
        })?;

        let (w, h) = decoded.dimensions();
        if w < MIN_IMAGE_DIMENSION || h < MIN_IMAGE_DIMENSION {
            return Err(Image3dError::InvalidImage(format!(
                "image resolution {w}x{h} is too small (minimum {MIN_IMAGE_DIMENSION}x{MIN_IMAGE_DIMENSION}px)"
            )));
        }
        if w > MAX_IMAGE_DIMENSION || h > MAX_IMAGE_DIMENSION {
            return Err(Image3dError::InvalidImage(format!(
                "image resolution {w}x{h} exceeds maximum {MAX_IMAGE_DIMENSION}x{MAX_IMAGE_DIMENSION}px"
            )));
        }

        if let Some(dims) = user_dimensions_m {
            validate_target_dimensions(dims)?;
        }

        // Cap working image at 2048px on longest edge so disk & worker I/O remain bounded.
        let working = if w.max(h) > 2048 {
            decoded.resize(2048, 2048, image::imageops::FilterType::Lanczos3)
        } else {
            decoded
        };
        let (nw, nh) = working.dimensions();
        let normalized_png = encode_png(&working)?;
        let thumb_img = render_square_thumbnail(&working, 256);
        let thumbnail_png = encode_png(&thumb_img)?;

        let clean_name = {
            let s = name.into();
            if s.trim().is_empty() {
                "Generated Furniture".to_string()
            } else {
                s.trim().to_string()
            }
        };

        let resolved_dim_status = if user_dimensions_m.is_some() {
            match dimension_status {
                DimensionStatus::Unknown => DimensionStatus::UserProvided,
                other => other,
            }
        } else {
            DimensionStatus::Unknown
        };

        Ok(PreparedFurnitureInput {
            name: clean_name,
            category,
            normalized_png,
            thumbnail_png,
            width_px: nw,
            height_px: nh,
            target_dimensions_m: user_dimensions_m,
            dimension_status: resolved_dim_status,
            product_url: None,
            brand: None,
            description: None,
            source_image_url: None,
        })
    }

    /// Build `PreparedFurnitureInput` from extracted `ProductInfo` + chosen image URL (or uploaded override bytes).
    pub async fn prepare_from_product(
        &self,
        product: &ProductInfo,
        selected_image_url: Option<&str>,
        override_image_bytes: Option<&[u8]>,
        override_name: Option<String>,
        override_category: Option<FurnitureCategory>,
        override_dimensions_m: Option<[f32; 3]>,
    ) -> Result<PreparedFurnitureInput, Image3dError> {
        let (raw_bytes, chosen_url) = if let Some(bytes) = override_image_bytes {
            (bytes.to_vec(), None)
        } else {
            let url_str = selected_image_url
                .or_else(|| product.image_urls.first().map(|s| s.as_str()))
                .ok_or_else(|| {
                    Image3dError::InvalidImage(
                        "product page did not expose any usable image URLs; please upload a product photo directly"
                            .into(),
                    )
                })?;
            let fetched = fetch_public_image_bytes(url_str).await?;
            (fetched, Some(url_str.to_string()))
        };

        let name = override_name
            .or_else(|| product.name.clone())
            .unwrap_or_else(|| "Imported Furniture".to_string());
        let category = override_category
            .or(product.category)
            .unwrap_or(FurnitureCategory::Seating);

        let (dims, dim_status) = if let Some(user_dims) = override_dimensions_m {
            (Some(user_dims), DimensionStatus::UserProvided)
        } else if let (Some(w), Some(h), Some(d)) =
            (product.width_m, product.height_m, product.depth_m)
        {
            (Some([w, h, d]), DimensionStatus::VerifiedProduct)
        } else {
            (None, DimensionStatus::Unknown)
        };

        let mut prepared = self.prepare_from_bytes(&raw_bytes, name, category, dims, dim_status)?;
        prepared.product_url = (!product.url.trim().is_empty()).then(|| product.url.clone());
        prepared.brand = product.brand.clone();
        prepared.description = product.description.clone();
        prepared.source_image_url = chosen_url;
        Ok(prepared)
    }
}

pub fn validate_target_dimensions(dims: [f32; 3]) -> Result<(), Image3dError> {
    for (axis, val) in [("width", dims[0]), ("height", dims[1]), ("depth", dims[2])] {
        if !val.is_finite() || !(0.05..=12.0).contains(&val) {
            return Err(Image3dError::InvalidImage(format!(
                "invalid target {axis} `{val}` m (must be between 0.05 m and 12.0 m)"
            )));
        }
    }
    Ok(())
}

/// Download a remote product image with full SSRF validation on initial URL and every redirect hop.
pub async fn fetch_public_image_bytes(raw_url: &str) -> Result<Vec<u8>, Image3dError> {
    let mut current = parse_public_url(raw_url)
        .map_err(|e| Image3dError::InvalidImage(format!("blocked or invalid image URL: {e}")))?;

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .user_agent("3dPlanner-ImagePrep/0.1")
        .build()
        .map_err(|e| Image3dError::InvalidImage(format!("HTTP client init failed: {e}")))?;

    for _hop in 0..=MAX_REDIRECTS {
        resolve_and_validate_host(&current)
            .await
            .map_err(|e| Image3dError::InvalidImage(format!("SSRF guard rejected host: {e}")))?;

        let resp = client
            .get(current.clone())
            .send()
            .await
            .map_err(|e| Image3dError::InvalidImage(format!("image download failed: {e}")))?;

        if resp.status().is_redirection() {
            let loc = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|h| h.to_str().ok())
                .ok_or_else(|| {
                    Image3dError::InvalidImage("redirect missing Location header".into())
                })?;
            current = current
                .join(loc)
                .map_err(|e| Image3dError::InvalidImage(format!("bad redirect URL: {e}")))?;
            continue;
        }

        if !resp.status().is_success() {
            return Err(Image3dError::InvalidImage(format!(
                "image download returned HTTP {}",
                resp.status()
            )));
        }

        let bytes = resp
            .bytes()
            .await
            .map_err(|e| Image3dError::InvalidImage(format!("failed reading image body: {e}")))?;
        if bytes.len() > MAX_INPUT_IMAGE_BYTES {
            return Err(Image3dError::InvalidImage("remote image too large".into()));
        }
        return Ok(bytes.to_vec());
    }

    Err(Image3dError::InvalidImage(
        "too many redirects while downloading product image".into(),
    ))
}

pub fn render_square_thumbnail(img: &DynamicImage, side: u32) -> DynamicImage {
    let thumb = img.resize(side, side, image::imageops::FilterType::Lanczos3);
    let (tw, th) = thumb.dimensions();
    let mut canvas = image::RgbaImage::from_pixel(side, side, image::Rgba([244, 245, 247, 255]));
    let ox = ((side - tw) / 2) as i64;
    let oy = ((side - th) / 2) as i64;
    image::imageops::overlay(&mut canvas, &thumb.to_rgba8(), ox, oy);
    DynamicImage::ImageRgba8(canvas)
}

fn encode_png(img: &DynamicImage) -> Result<Vec<u8>, Image3dError> {
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .map_err(|e| Image3dError::InvalidImage(format!("PNG encode failed: {e}")))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_solid_png(w: u32, h: u32) -> Vec<u8> {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            w,
            h,
            image::Rgba([180, 120, 90, 255]),
        ));
        encode_png(&img).unwrap()
    }

    #[test]
    fn rejects_tiny_or_corrupt_images_and_accepts_valid_png() {
        let svc = ImagePreparationService::new();
        assert!(
            svc.prepare_from_bytes(
                b"not-an-image",
                "Chair",
                FurnitureCategory::Seating,
                None,
                DimensionStatus::Unknown
            )
            .is_err()
        );
        let tiny = make_solid_png(32, 32);
        assert!(
            svc.prepare_from_bytes(
                &tiny,
                "Chair",
                FurnitureCategory::Seating,
                None,
                DimensionStatus::Unknown
            )
            .is_err()
        );

        let valid = make_solid_png(256, 192);
        let prep = svc
            .prepare_from_bytes(
                &valid,
                "Accent Armchair",
                FurnitureCategory::Seating,
                Some([0.82, 0.78, 0.85]),
                DimensionStatus::UserProvided,
            )
            .unwrap();
        assert_eq!(prep.width_px, 256);
        assert_eq!(prep.height_px, 192);
        assert_eq!(prep.dimension_status, DimensionStatus::UserProvided);
        assert!(!prep.thumbnail_png.is_empty());
    }
}
