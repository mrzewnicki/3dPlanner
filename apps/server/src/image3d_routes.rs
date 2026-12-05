//! HTTP endpoints for local AI Image-to-3D generation (`/api/image3d/*`) and asset serving (`/api/assets/{*key}`).

use crate::error::AppError;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use furniture::{FurnitureCategory, FurnitureDefinition};
use image3d::{
    DimensionStatus, FurnitureApproveOverrides, GeneratedAssetMetadata, GenerationSettings,
    Image3dJobStatus, ImagePreparationService, ModelKind, ScaleMode, SubsystemStatus,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

pub fn image3d_router() -> Router<AppState> {
    Router::new()
        .route("/api/image3d/status", get(get_image3d_status))
        .route("/api/image3d/models/install", post(install_model))
        .route(
            "/api/image3d/generate",
            post(generate_from_json).layer(DefaultBodyLimit::max(30 * 1024 * 1024)),
        )
        .route(
            "/api/image3d/generate/upload",
            post(generate_from_multipart).layer(DefaultBodyLimit::max(30 * 1024 * 1024)),
        )
        .route("/api/image3d/jobs/{id}", get(get_job_status))
        .route("/api/image3d/jobs/{id}/cancel", post(cancel_job))
        .route("/api/image3d/jobs/{id}/approve", post(approve_job))
        .route("/api/assets/{*key}", get(serve_asset))
}

async fn get_image3d_status(State(state): State<AppState>) -> Json<SubsystemStatus> {
    Json(state.image3d().status().await)
}

#[derive(Debug, Deserialize)]
pub struct InstallModelRequest {
    #[serde(default)]
    pub model: ModelKind,
    /// Ephemeral Hugging Face access token (kept strictly in RAM for this call; never persisted or logged).
    #[serde(default)]
    pub hf_token: Option<String>,
    #[serde(default)]
    pub offline_bundle_path: Option<String>,
}

async fn install_model(
    State(state): State<AppState>,
    Json(req): Json<InstallModelRequest>,
) -> Result<Json<SubsystemStatus>, AppError> {
    let token = req.hf_token.filter(|t| !t.trim().is_empty());
    let bundle = req
        .offline_bundle_path
        .filter(|p| !p.trim().is_empty())
        .map(PathBuf::from);
    let status = state
        .image3d()
        .install_model(req.model, token, bundle)
        .await?;
    Ok(Json(status))
}

#[derive(Debug, Deserialize)]
pub struct GenerateImage3dJsonRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default = "default_category")]
    pub category: FurnitureCategory,
    /// Optional base64-encoded PNG/JPEG/WebP image bytes (data URI prefix stripped automatically).
    #[serde(default)]
    pub image_base64: Option<String>,
    /// Optional product page URL to extract metadata + images via `crates/product`.
    #[serde(default)]
    pub product_url: Option<String>,
    /// Optional explicit image URL selected from an already-imported product page.
    #[serde(default)]
    pub selected_image_url: Option<String>,
    /// Optional target physical dimensions `[width_m, height_m, depth_m]`.
    #[serde(default)]
    pub dimensions_m: Option<[f32; 3]>,
    #[serde(default)]
    pub brand: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub settings: GenerationSettings,
}

fn default_category() -> FurnitureCategory {
    FurnitureCategory::Seating
}

async fn generate_from_json(
    State(state): State<AppState>,
    Json(req): Json<GenerateImage3dJsonRequest>,
) -> Result<(StatusCode, Json<Image3dJobStatus>), AppError> {
    let prep_svc = ImagePreparationService::new();

    let override_bytes = if let Some(b64_raw) = &req.image_base64 {
        let payload = b64_raw
            .split_once(',')
            .map(|(_, data)| data)
            .unwrap_or(b64_raw.as_str())
            .trim();
        Some(
            base64::engine::general_purpose::STANDARD
                .decode(payload)
                .map_err(|e| AppError::bad_request(format!("invalid image_base64: {e}")))?,
        )
    } else {
        None
    };

    let prepared = if let Some(prod_url) =
        req.product_url.as_deref().filter(|s| !s.trim().is_empty())
    {
        let fetch_cfg = product::FetchConfig::default();
        let (prod_info, _fallback_def) = product::furniture_from_url(prod_url, &fetch_cfg).await?;
        prep_svc
            .prepare_from_product(
                &prod_info,
                req.selected_image_url.as_deref(),
                override_bytes.as_deref(),
                req.name,
                Some(req.category),
                req.dimensions_m,
            )
            .await?
    } else if let Some(img_url) = req
        .selected_image_url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let fetched = image3d::fetch_public_image_bytes(img_url).await?;
        let mut prep = prep_svc.prepare_from_bytes(
            &fetched,
            req.name.unwrap_or_else(|| "Imported Furniture".into()),
            req.category,
            req.dimensions_m,
            if req.dimensions_m.is_some() {
                DimensionStatus::UserProvided
            } else {
                DimensionStatus::Unknown
            },
        )?;
        prep.brand = req.brand;
        prep.description = req.description;
        prep.source_image_url = Some(img_url.to_string());
        prep
    } else if let Some(raw_bytes) = override_bytes {
        let mut prep = prep_svc.prepare_from_bytes(
            &raw_bytes,
            req.name.unwrap_or_else(|| "Generated Furniture".into()),
            req.category,
            req.dimensions_m,
            if req.dimensions_m.is_some() {
                DimensionStatus::UserProvided
            } else {
                DimensionStatus::Unknown
            },
        )?;
        prep.brand = req.brand;
        prep.description = req.description;
        prep
    } else {
        return Err(AppError::bad_request(
            "provide `image_base64`, `selected_image_url`, or `product_url`",
        ));
    };

    let job = state.image3d().submit_job(prepared, req.settings).await;
    Ok((StatusCode::ACCEPTED, Json(job)))
}

async fn generate_from_multipart(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<Image3dJobStatus>), AppError> {
    let mut image_bytes: Option<Vec<u8>> = None;
    let mut name = String::from("Generated Furniture");
    let mut category = FurnitureCategory::Seating;
    let mut width_m: Option<f32> = None;
    let mut height_m: Option<f32> = None;
    let mut depth_m: Option<f32> = None;
    let mut settings = GenerationSettings::default();
    let mut product_url: Option<String> = None;
    let mut brand: Option<String> = None;
    let mut description: Option<String> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(format!("multipart error: {e}")))?
    {
        let fname = field.name().unwrap_or("").to_string();
        match fname.as_str() {
            "file" | "image" => {
                if let Some(orig_name) = field.file_name()
                    && name == "Generated Furniture"
                {
                    let stem = std::path::Path::new(orig_name)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Generated Furniture");
                    if !stem.trim().is_empty() {
                        name = stem.replace(['_', '-'], " ");
                    }
                }
                image_bytes = Some(
                    field
                        .bytes()
                        .await
                        .map_err(|e| AppError::bad_request(e.to_string()))?
                        .to_vec(),
                );
            }
            "name" => {
                if let Ok(txt) = field.text().await
                    && !txt.trim().is_empty()
                {
                    name = txt.trim().to_string();
                }
            }
            "category" => {
                if let Ok(txt) = field.text().await
                    && let Ok(parsed) =
                        serde_json::from_value::<FurnitureCategory>(serde_json::Value::String(txt))
                {
                    category = parsed;
                }
            }
            "provider" => {
                if let Ok(txt) = field.text().await {
                    settings.provider = match txt.trim().to_ascii_lowercase().as_str() {
                        "triposr" => ModelKind::Triposr,
                        _ => ModelKind::Sf3d,
                    };
                }
            }
            "scale_mode" => {
                if let Ok(txt) = field.text().await
                    && let Ok(sm) =
                        serde_json::from_value::<ScaleMode>(serde_json::Value::String(txt))
                {
                    settings.scale_mode = sm;
                }
            }
            "texture_resolution" => {
                if let Ok(txt) = field.text().await
                    && let Ok(res) = txt.trim().parse::<u32>()
                {
                    settings.texture_resolution = res.clamp(256, 2048);
                }
            }
            "width_m" => {
                if let Ok(txt) = field.text().await {
                    width_m = txt.trim().parse::<f32>().ok();
                }
            }
            "height_m" => {
                if let Ok(txt) = field.text().await {
                    height_m = txt.trim().parse::<f32>().ok();
                }
            }
            "depth_m" => {
                if let Ok(txt) = field.text().await {
                    depth_m = txt.trim().parse::<f32>().ok();
                }
            }
            "product_url" => {
                if let Ok(txt) = field.text().await
                    && !txt.trim().is_empty()
                {
                    product_url = Some(txt.trim().to_string());
                }
            }
            "brand" => {
                if let Ok(txt) = field.text().await
                    && !txt.trim().is_empty()
                {
                    brand = Some(txt.trim().to_string());
                }
            }
            "description" => {
                if let Ok(txt) = field.text().await
                    && !txt.trim().is_empty()
                {
                    description = Some(txt.trim().to_string());
                }
            }
            "settings" => {
                if let Ok(txt) = field.text().await
                    && let Ok(parsed) = serde_json::from_str::<GenerationSettings>(&txt)
                {
                    settings = parsed;
                }
            }
            _ => {}
        }
    }

    let bytes =
        image_bytes.ok_or_else(|| AppError::bad_request("multipart field `file` is required"))?;
    let dims = match (width_m, height_m, depth_m) {
        (Some(w), Some(h), Some(d)) if w > 0.0 && h > 0.0 && d > 0.0 => Some([w, h, d]),
        _ => None,
    };

    let prep_svc = ImagePreparationService::new();
    let mut prepared = prep_svc.prepare_from_bytes(
        &bytes,
        name,
        category,
        dims,
        if dims.is_some() {
            DimensionStatus::UserProvided
        } else {
            DimensionStatus::Unknown
        },
    )?;
    prepared.product_url = product_url;
    prepared.brand = brand;
    prepared.description = description;

    let job = state.image3d().submit_job(prepared, settings).await;
    Ok((StatusCode::ACCEPTED, Json(job)))
}

async fn get_job_status(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Image3dJobStatus>, AppError> {
    let status = state.image3d().get_job(id).await?;
    Ok(Json(status))
}

async fn cancel_job(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Image3dJobStatus>, AppError> {
    let status = state.image3d().cancel_job(id).await?;
    Ok(Json(status))
}

#[derive(Debug, Serialize)]
pub struct ApproveJobResponse {
    pub definition: FurnitureDefinition,
    pub metadata: Option<GeneratedAssetMetadata>,
}

async fn approve_job(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(overrides): Json<FurnitureApproveOverrides>,
) -> Result<Json<ApproveJobResponse>, AppError> {
    let definition = state.image3d().approve_job(id, overrides).await?;
    let job = state.image3d().get_job(id).await?;
    Ok(Json(ApproveJobResponse {
        definition,
        metadata: job.asset_metadata,
    }))
}

async fn serve_asset(
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Response, AppError> {
    let bytes = state.assets().get(&key).await?;
    let lower = key.to_ascii_lowercase();
    let content_type = if lower.ends_with(".glb") {
        "model/gltf-binary"
    } else if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".json") {
        "application/json"
    } else {
        "application/octet-stream"
    };

    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, content_type.parse().unwrap());
    headers.insert(
        header::CACHE_CONTROL,
        "public, max-age=3600".parse().unwrap(),
    );

    let mut resp = Response::new(Body::from(bytes));
    *resp.headers_mut() = headers;
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::routes::router;
    use axum::body::to_bytes;
    use axum::http::Request;
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::Arc;
    use storage::LocalFilesystemAssetStore;
    use tower::ServiceExt;

    fn make_test_png_base64() -> String {
        let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            128,
            128,
            image::Rgba([200, 140, 80, 255]),
        ));
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        base64::engine::general_purpose::STANDARD.encode(out)
    }

    #[tokio::test]
    async fn end_to_end_generate_poll_approve_library_and_serve_glb() {
        let tmp = std::env::temp_dir().join(format!("planner-srv-3d-{}", Uuid::new_v4()));
        let asset_root = tmp.join("assets");
        let work_dir = tmp.join("work");
        std::fs::create_dir_all(&asset_root).unwrap();

        let cfg = Config {
            host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 0,
            database_url: None,
            asset_root: asset_root.clone(),
            server_projects_dir: tmp.join("server-projects"),
            workspace_root: tmp.clone(),
            image3d_work_dir: work_dir.clone(),
            openai_key_present: false,
            ai_provider_env: Some("mock".into()),
        };

        let mut state = AppState::new(cfg).await.unwrap();
        let store: Arc<dyn storage::AssetStore> =
            Arc::new(LocalFilesystemAssetStore::new(asset_root));
        let mock_prov: Arc<dyn image3d::ImageTo3DProvider> =
            Arc::new(image3d::MockImageTo3DProvider::new());
        let orch = image3d::Image3dOrchestrator::with_providers(
            mock_prov.clone(),
            mock_prov,
            None,
            image3d::HardwareCapabilityService::default(),
            Arc::clone(&store),
            work_dir,
        );
        // Replace state's image3d with deterministic mock orchestrator
        let inner = Arc::new(crate::state::AppStateInner {
            config: state.inner.config.clone(),
            projects: state.projects(),
            assets: store,
            db_backend: state.inner.db_backend,
            ai: state.ai(),
            jobs: state.jobs(),
            floor_plans: state.floor_plans(),
            image3d: orch,
        });
        state = AppState { inner };
        let app = router(state);

        // 1. Submit generation job
        let body = serde_json::json!({
            "name": "Nordic Lounge Chair",
            "category": "seating",
            "image_base64": make_test_png_base64(),
            "dimensions_m": [0.80, 0.85, 0.82],
            "settings": { "provider": "sf3d", "scale_mode": "uniform_fit" }
        });
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/image3d/generate")
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::ACCEPTED);
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let started: Image3dJobStatus = serde_json::from_slice(&bytes).unwrap();

        // 2. Poll until Completed
        let mut final_job = None;
        for _ in 0..40 {
            let poll_resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("GET")
                        .uri(format!("/api/image3d/jobs/{}", started.job_id))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            let pb = to_bytes(poll_resp.into_body(), usize::MAX).await.unwrap();
            let st: Image3dJobStatus = serde_json::from_slice(&pb).unwrap();
            if st.stage == image3d::Image3dJobStage::Completed {
                final_job = Some(st);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let completed = final_job.expect("job should complete");
        let preview_def = completed.preview_definition.expect("preview definition");
        assert!((preview_def.dimensions.y - 0.85).abs() < 1e-3);

        // 3. Approve job into persistent library
        let app_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/image3d/jobs/{}/approve", started.job_id))
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(app_resp.status(), StatusCode::OK);

        // 4. Verify GET /api/furniture/library includes our newly approved 3D furniture
        let lib_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/furniture/library")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let lb = to_bytes(lib_resp.into_body(), usize::MAX).await.unwrap();
        let library: Vec<FurnitureDefinition> = serde_json::from_slice(&lb).unwrap();
        assert!(library.iter().any(|d| d.id == preview_def.id));

        // 5. Fetch the normalized binary GLB via GET /api/assets/{*key} & verify path traversal is rejected
        let glb_key = match &preview_def.geometry {
            furniture::GeometrySpec::ImportedModel { path, .. } => path.clone(),
            _ => panic!("expected ImportedModel"),
        };
        let asset_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(format!("/api/assets/{glb_key}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(asset_resp.status(), StatusCode::OK);
        assert_eq!(
            asset_resp.headers().get("content-type").unwrap(),
            "model/gltf-binary"
        );
        let glb_bytes = to_bytes(asset_resp.into_body(), usize::MAX).await.unwrap();
        assert_eq!(&glb_bytes[0..4], b"glTF");

        let traversal_resp = app
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/assets/../Cargo.toml")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(traversal_resp.status().is_client_error());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
