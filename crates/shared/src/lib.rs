//! Shared transport / DTO types (no Bevy, no Axum).

use chrono::{DateTime, Utc};
use domain::Project;
use serde::{Deserialize, Serialize};
use storage::ProjectListItem;

/// Convenience re-exports so apps can depend on `shared` for common IDs / documents.
pub use domain::{ProjectId, RoomId};
pub use scene::{AssetRef, DocumentError, PROJECT_FORMAT_VERSION, ProjectDocument, SceneConfig};

/// Standard health payload returned by the backend.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HealthResponse {
    pub status: String,
    pub service: String,
    pub version: String,
}

impl HealthResponse {
    pub fn ok(version: impl Into<String>) -> Self {
        Self {
            status: "ok".to_string(),
            service: "interior-designer-server".to_string(),
            version: version.into(),
        }
    }
}

/// Lightweight project summary for list endpoints.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectSummary {
    pub id: ProjectId,
    pub name: String,
    pub room_count: usize,
    pub furniture_count: usize,
    pub format_version: u32,
    pub updated_at: DateTime<Utc>,
}

impl From<ProjectListItem> for ProjectSummary {
    fn from(item: ProjectListItem) -> Self {
        Self {
            id: item.id,
            name: item.name,
            room_count: item.room_count,
            furniture_count: item.furniture_count,
            format_version: item.format_version,
            updated_at: item.updated_at,
        }
    }
}

impl From<&Project> for ProjectSummary {
    fn from(project: &Project) -> Self {
        Self {
            id: project.id,
            name: project.name.clone(),
            room_count: project.room_ids.len(),
            furniture_count: 0,
            format_version: PROJECT_FORMAT_VERSION,
            updated_at: project.updated_at,
        }
    }
}

impl From<&ProjectDocument> for ProjectSummary {
    fn from(doc: &ProjectDocument) -> Self {
        Self {
            id: doc.project.id,
            name: doc.project.name.clone(),
            room_count: doc.rooms.len(),
            furniture_count: doc.furniture.len(),
            format_version: doc.format_version,
            updated_at: doc.project.updated_at,
        }
    }
}

/// Room DTO alias — domain `Room` is already serde-friendly.
pub type RoomDto = domain::Room;

/// Create an empty named project (server assigns body defaults if omitted).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CreateProjectRequest {
    pub name: String,
}

/// Error envelope for JSON APIs.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiError {
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}
