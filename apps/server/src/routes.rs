use crate::ai_routes::ai_router;
use crate::error::AppError;
use crate::image3d_routes::image3d_router;
use crate::state::{AppState, DbBackend};
use crate::update_routes::update_router;
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use domain::Project;
use serde::Serialize;
use shared::{CreateProjectRequest, HealthResponse, ProjectDocument, ProjectSummary};
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use uuid::Uuid;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/health", get(health))
        .route("/api/projects", get(list_projects).post(create_project))
        .route(
            "/api/projects/{id}",
            get(get_project).put(update_project).delete(delete_project),
        )
        .merge(ai_router())
        .merge(image3d_router())
        .merge(update_router())
        .layer(TraceLayer::new_for_http())
        .layer(CorsLayer::permissive())
        .with_state(state)
}

#[derive(Debug, Serialize)]
struct HealthBody {
    #[serde(flatten)]
    base: HealthResponse,
    database: &'static str,
    project_store: &'static str,
    asset_root: String,
    ai_provider: String,
    ai_enabled: bool,
}

async fn health(State(state): State<AppState>) -> Json<HealthBody> {
    let project_store = match state.inner.db_backend {
        DbBackend::Postgres => "postgres",
        DbBackend::LocalDisk => "local_disk",
        DbBackend::Memory => "memory",
    };
    let ai = state.ai();
    Json(HealthBody {
        base: HealthResponse::ok(env!("CARGO_PKG_VERSION")),
        database: if state.db_connected() {
            "connected"
        } else {
            "unavailable"
        },
        project_store,
        asset_root: state.inner.config.asset_root.display().to_string(),
        ai_provider: ai.name().into(),
        ai_enabled: ai.is_enabled(),
    })
}

async fn list_projects(
    State(state): State<AppState>,
) -> Result<Json<Vec<ProjectSummary>>, AppError> {
    let items = state.projects().list().await?;
    Ok(Json(items.into_iter().map(ProjectSummary::from).collect()))
}

/// Create from a full document, or from `{ "name": "..." }` for an empty starter project.
async fn create_project(
    State(state): State<AppState>,
    body: Json<serde_json::Value>,
) -> Result<(axum::http::StatusCode, Json<ProjectDocument>), AppError> {
    let doc = if body.get("format_version").is_some() || body.get("project").is_some() {
        ProjectDocument::from_json_value(body.0)
            .map_err(|e| AppError::bad_request(e.to_string()))?
    } else {
        let req: CreateProjectRequest = serde_json::from_value(body.0).map_err(|e| {
            AppError::bad_request(format!(
                "expected ProjectDocument or CreateProjectRequest: {e}"
            ))
        })?;
        let name = if req.name.trim().is_empty() {
            "Untitled Project".into()
        } else {
            req.name
        };
        let project = Project::new(name);
        let mut doc = ProjectDocument::new(project);
        let room = domain::Room::new(doc.project.id, "Living room").with_default_openings();
        doc.project.add_room(&room);
        doc.rooms.push(room);
        doc.furniture_definitions = furniture::default_library();
        doc.scene_config.selected_room = doc.rooms.first().map(|r| r.id);
        doc.validate()
            .map_err(|e| AppError::bad_request(e.to_string()))?;
        doc
    };

    let created = state.projects().create(&doc).await?;
    Ok((axum::http::StatusCode::CREATED, Json(created)))
}

async fn get_project(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ProjectDocument>, AppError> {
    let doc = state
        .projects()
        .get(domain::ProjectId::from_uuid(id))
        .await?;
    Ok(Json(doc))
}

async fn update_project(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(mut doc): Json<ProjectDocument>,
) -> Result<Json<ProjectDocument>, AppError> {
    if doc.project.id.as_uuid() != id {
        return Err(AppError::bad_request(
            "path id does not match document project.id",
        ));
    }
    doc.touch();
    let updated = state.projects().update(&doc).await?;
    Ok(Json(updated))
}

async fn delete_project(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<axum::http::StatusCode, AppError> {
    state
        .projects()
        .delete(domain::ProjectId::from_uuid(id))
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
