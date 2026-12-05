//! AI + floor-plan / furniture analysis HTTP API.

use crate::error::AppError;
use crate::state::AppState;
use ai::{
    AnalysisSource, FurnitureAnalysisDraft, JobId, JobStatus, draft_to_definition,
    proposal_to_rooms, result_to_definition, validate_image_meta,
};
use axum::extract::{Multipart, Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use domain::ProjectId;
use furniture::{
    ComplexityLevel, FurnitureCategory, FurnitureDefinition, default_library,
    is_builtin_definition_id,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub fn ai_router() -> Router<AppState> {
    Router::new()
        .route("/api/ai/status", get(ai_status))
        .route("/api/projects/{id}/floor-plans", post(upload_floor_plan))
        .route("/api/floor-plans/{id}/analyze", post(analyze_floor_plan))
        .route("/api/floor-plans/{id}/status", get(floor_plan_status))
        .route("/api/jobs/{id}", get(job_status))
        .route("/api/furniture/analyze", post(analyze_furniture))
        .route("/api/furniture/analyze/manual", post(manual_furniture))
        .route("/api/furniture/from-url", post(furniture_from_url))
        .route("/api/furniture/library", get(furniture_library))
        .route(
            "/api/furniture/library/{id}",
            delete(delete_furniture_library_item),
        )
        .route(
            "/api/floor-plans/{id}/apply",
            post(apply_floor_plan_to_project),
        )
}

#[derive(Debug, Serialize)]
struct UploadResponse {
    id: Uuid,
    project_id: Uuid,
    filename: String,
    mime: String,
    bytes: usize,
}

async fn ai_status(State(state): State<AppState>) -> Json<ai::AiServiceInfo> {
    Json(state.ai().info())
}

async fn upload_floor_plan(
    State(state): State<AppState>,
    Path(project_id): Path<Uuid>,
    mut multipart: Multipart,
) -> Result<(axum::http::StatusCode, Json<UploadResponse>), AppError> {
    // Ensure project exists (client should auto-save first; keep a clear 404 if not).
    if let Err(err) = state.projects().get(ProjectId::from_uuid(project_id)).await {
        return Err(match err {
            storage::StorageError::NotFound(_) => AppError::not_found(format!(
                "project {project_id} is not on the server yet — click Save server, or upload again (the editor will sync the project automatically)"
            )),
            other => AppError::from(other),
        });
    }

    let mut filename = String::from("floorplan.png");
    let mut mime = String::from("image/png");
    let mut bytes: Option<Vec<u8>> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(e.to_string()))?
    {
        let name = field.name().unwrap_or("").to_string();
        if name == "file" || name == "image" || name.is_empty() {
            if let Some(fname) = field.file_name().map(|s| s.to_string()) {
                filename = fname;
            }
            if let Some(ct) = field.content_type().map(|s| s.to_string()) {
                mime = ct;
            }
            bytes = Some(
                field
                    .bytes()
                    .await
                    .map_err(|e| AppError::bad_request(e.to_string()))?
                    .to_vec(),
            );
        }
    }

    let bytes = bytes.ok_or_else(|| AppError::bad_request("multipart field 'file' required"))?;
    validate_image_meta(&mime, bytes.len() as u64, &filename).map_err(AppError::from)?;

    let record = state
        .floor_plans()
        .insert(ProjectId::from_uuid(project_id), filename, mime, bytes)
        .await
        .map_err(AppError::from)?;

    Ok((
        axum::http::StatusCode::CREATED,
        Json(UploadResponse {
            id: record.id,
            project_id,
            filename: record.filename,
            mime: record.mime,
            bytes: record.bytes.len(),
        }),
    ))
}

#[derive(Debug, Serialize)]
struct AnalyzeStarted {
    floor_plan_id: Uuid,
    job_id: JobId,
    provider: String,
}

async fn analyze_floor_plan(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<AnalyzeStarted>, AppError> {
    if !state.ai().is_enabled() {
        return Err(AppError::from(ai::AiError::Disabled(
            state.ai().info().notes,
        )));
    }
    let image = state
        .floor_plans()
        .image_input(id)
        .await
        .ok_or_else(|| AppError::not_found(format!("floor plan {id}")))?;

    let job_id = state
        .jobs()
        .start_floor_plan_analyze(state.ai(), id, image)
        .await;
    state.floor_plans().set_job(id, job_id).await;

    Ok(Json(AnalyzeStarted {
        floor_plan_id: id,
        job_id,
        provider: state.ai().name().into(),
    }))
}

#[derive(Debug, Serialize)]
struct FloorPlanStatusBody {
    floor_plan_id: Uuid,
    #[serde(flatten)]
    job: Option<JobStatus>,
}

async fn floor_plan_status(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<FloorPlanStatusBody>, AppError> {
    let record = state
        .floor_plans()
        .get(id)
        .await
        .ok_or_else(|| AppError::not_found(format!("floor plan {id}")))?;

    let job = if let Some(job_id) = record.last_job_id {
        Some(state.jobs().get(job_id).await?)
    } else {
        state.jobs().get_by_floor_plan(id).await
    };

    Ok(Json(FloorPlanStatusBody {
        floor_plan_id: id,
        job,
    }))
}

async fn job_status(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<JobStatus>, AppError> {
    Ok(Json(state.jobs().get(id).await?))
}

#[derive(Debug, Serialize)]
struct FurnitureAnalyzeStarted {
    job_id: JobId,
    provider: String,
}

async fn analyze_furniture(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Json<FurnitureAnalyzeStarted>, AppError> {
    if !state.ai().is_enabled() {
        return Err(AppError::from(ai::AiError::Disabled(
            state.ai().info().notes,
        )));
    }

    let mut filename = String::from("furniture.jpg");
    let mut mime = String::from("image/jpeg");
    let mut bytes: Option<Vec<u8>> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(e.to_string()))?
    {
        let name = field.name().unwrap_or("").to_string();
        if name == "file" || name == "image" || name.is_empty() {
            if let Some(fname) = field.file_name().map(|s| s.to_string()) {
                filename = fname;
            }
            if let Some(ct) = field.content_type().map(|s| s.to_string()) {
                mime = ct;
            }
            bytes = Some(
                field
                    .bytes()
                    .await
                    .map_err(|e| AppError::bad_request(e.to_string()))?
                    .to_vec(),
            );
        }
    }

    let bytes = bytes.ok_or_else(|| AppError::bad_request("multipart field 'file' required"))?;
    validate_image_meta(&mime, bytes.len() as u64, &filename).map_err(AppError::from)?;

    let image = ai::ImageInput {
        bytes,
        mime,
        filename,
    };
    let job_id = state
        .jobs()
        .start_furniture_analyze(state.ai(), image)
        .await;

    Ok(Json(FurnitureAnalyzeStarted {
        job_id,
        provider: state.ai().name().into(),
    }))
}

#[derive(Debug, Deserialize)]
struct ManualFurnitureRequest {
    name: String,
    category: FurnitureCategory,
    width: f32,
    height: f32,
    depth: f32,
    #[serde(default)]
    recipe: Option<furniture::CompositeRecipe>,
    #[serde(default)]
    color: Option<[f32; 3]>,
    #[serde(default)]
    product_url: Option<String>,
    #[serde(default)]
    brand: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Serialize)]
struct ManualFurnitureResponse {
    source: AnalysisSource,
    definition: FurnitureDefinition,
}

async fn manual_furniture(
    Json(req): Json<ManualFurnitureRequest>,
) -> Result<Json<ManualFurnitureResponse>, AppError> {
    let id = req
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>();
    let draft = FurnitureAnalysisDraft {
        id,
        name: req.name,
        category: req.category,
        width: req.width,
        height: req.height,
        depth: req.depth,
        recipe: req.recipe,
        color: req.color,
        roughness: Some(0.75),
        complexity: Some(ComplexityLevel::Medium),
        notes: vec!["manual fallback".into()],
    };
    let mut definition = draft_to_definition(&draft).map_err(AppError::from)?;
    definition.product_url = req.product_url;
    definition.brand = req.brand;
    definition.description = req.description;
    Ok(Json(ManualFurnitureResponse {
        source: AnalysisSource::Manual,
        definition,
    }))
}

#[derive(Debug, Deserialize)]
struct FromUrlRequest {
    url: String,
}

#[derive(Debug, Serialize)]
struct FromUrlResponse {
    product: product::ProductInfo,
    definition: FurnitureDefinition,
}

async fn furniture_from_url(
    Json(req): Json<FromUrlRequest>,
) -> Result<Json<FromUrlResponse>, AppError> {
    let config = product::FetchConfig::default();
    let (product, definition) = product::furniture_from_url(&req.url, &config).await?;
    Ok(Json(FromUrlResponse {
        product,
        definition,
    }))
}

async fn furniture_library(State(state): State<AppState>) -> Json<Vec<FurnitureDefinition>> {
    let mut lib = default_library();
    let approved = state.image3d().list_approved_definitions().await;
    for item in approved {
        if !lib.iter().any(|existing| existing.id == item.id) {
            lib.push(item);
        }
    }
    Json(lib)
}

async fn delete_furniture_library_item(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    if is_builtin_definition_id(&id) {
        return Err(AppError::bad_request(
            "built-in catalog items cannot be deleted",
        ));
    }
    // Idempotent: local-only / already-removed items still return success.
    let _removed = state.image3d().remove_approved_definition(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
struct ApplyFloorPlanResponse {
    rooms_added: usize,
    room_ids: Vec<Uuid>,
    source: Option<AnalysisSource>,
}

/// Merge completed analysis rooms into the project document.
async fn apply_floor_plan_to_project(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ApplyFloorPlanResponse>, AppError> {
    let record = state
        .floor_plans()
        .get(id)
        .await
        .ok_or_else(|| AppError::not_found(format!("floor plan {id}")))?;
    let job_id = record
        .last_job_id
        .ok_or_else(|| AppError::bad_request("floor plan has not been analyzed yet"))?;
    let job = state.jobs().get(job_id).await?;
    let proposal = job
        .floor_plan_result
        .ok_or_else(|| AppError::bad_request("analysis not completed"))?;

    let mut doc = state.projects().get(record.project_id).await?;
    let rooms = proposal_to_rooms(doc.project.id, &proposal).map_err(AppError::from)?;
    // Floor-plan import replaces geometry (does not append duplicates onto the starter room).
    doc.rooms.clear();
    doc.project.room_ids.clear();
    let mut ids = Vec::new();
    for room in rooms {
        ids.push(room.id.as_uuid());
        doc.project.add_room(&room);
        doc.rooms.push(room);
    }
    doc.scene_config.selected_room = doc.rooms.first().map(|r| r.id);
    if let Some(geom) = &proposal.geometry {
        doc.scene_config.plan_walls = geom
            .walls
            .iter()
            .map(|w| {
                let openings = geom
                    .openings
                    .iter()
                    .filter(|o| o.wall_id == w.id)
                    .map(|o| scene::OpeningSpan {
                        along: o.offset,
                        width: o.width,
                        sill: o.sill_height.unwrap_or(0.0),
                        height: o.height,
                    })
                    .collect();
                scene::PlanSolidWall {
                    start: [w.start[0], w.start[1]].into(),
                    end: [w.end[0], w.end[1]].into(),
                    thickness: w.thickness,
                    height: w.height,
                    openings,
                }
            })
            .collect();
        doc.scene_config.plan_slabs = geom.slabs.iter().map(|s| s.polygon.clone()).collect();
    }
    doc.touch();
    state.projects().update(&doc).await?;

    Ok(Json(ApplyFloorPlanResponse {
        rooms_added: ids.len(),
        room_ids: ids,
        source: Some(proposal.source),
    }))
}

/// Helper so furniture analyze job result can be converted by clients.
#[allow(dead_code)]
fn furniture_def_from_job(job: &JobStatus) -> Result<FurnitureDefinition, AppError> {
    let result = job
        .furniture_result
        .as_ref()
        .ok_or_else(|| AppError::bad_request("no furniture result"))?;
    result_to_definition(result).map_err(AppError::from)
}
