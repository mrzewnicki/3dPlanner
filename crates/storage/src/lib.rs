//! Persistence ports (traits). Adapters live in `persistence` (Postgres) or here (memory / local FS).

mod asset;
mod file_projects;
mod memory;

pub use asset::{AssetStore, LocalFilesystemAssetStore, S3AssetStoreStub};
pub use file_projects::FileProjectDocumentRepository;
pub use memory::InMemoryProjectDocumentRepository;

use async_trait::async_trait;
use domain::ProjectId;
use scene::ProjectDocument;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("validation: {0}")]
    Validation(String),
    #[error("backend error: {0}")]
    Backend(String),
}

/// Lightweight list row for GET /api/projects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectListItem {
    pub id: ProjectId,
    pub name: String,
    pub room_count: usize,
    pub furniture_count: usize,
    pub format_version: u32,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

impl From<&ProjectDocument> for ProjectListItem {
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

/// Full project document repository (Bevy-free JSON documents).
#[async_trait]
pub trait ProjectDocumentRepository: Send + Sync {
    async fn list(&self) -> Result<Vec<ProjectListItem>, StorageError>;
    async fn get(&self, id: ProjectId) -> Result<ProjectDocument, StorageError>;
    async fn create(&self, doc: &ProjectDocument) -> Result<ProjectDocument, StorageError>;
    async fn update(&self, doc: &ProjectDocument) -> Result<ProjectDocument, StorageError>;
    async fn delete(&self, id: ProjectId) -> Result<(), StorageError>;
}
