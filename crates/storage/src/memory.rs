//! In-memory project document store (server degrade path / tests).

use crate::{ProjectDocumentRepository, ProjectListItem, StorageError};
use async_trait::async_trait;
use domain::ProjectId;
use scene::ProjectDocument;
use std::sync::Mutex;

#[derive(Debug, Default)]
pub struct InMemoryProjectDocumentRepository {
    docs: Mutex<Vec<ProjectDocument>>,
}

#[async_trait]
impl ProjectDocumentRepository for InMemoryProjectDocumentRepository {
    async fn list(&self) -> Result<Vec<ProjectListItem>, StorageError> {
        let guard = self
            .docs
            .lock()
            .map_err(|e| StorageError::Backend(e.to_string()))?;
        let mut items: Vec<_> = guard.iter().map(ProjectListItem::from).collect();
        items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(items)
    }

    async fn get(&self, id: ProjectId) -> Result<ProjectDocument, StorageError> {
        let guard = self
            .docs
            .lock()
            .map_err(|e| StorageError::Backend(e.to_string()))?;
        guard
            .iter()
            .find(|d| d.project.id == id)
            .cloned()
            .ok_or_else(|| StorageError::NotFound(id.to_string()))
    }

    async fn create(&self, doc: &ProjectDocument) -> Result<ProjectDocument, StorageError> {
        doc.validate()
            .map_err(|e| StorageError::Validation(e.to_string()))?;
        let mut guard = self
            .docs
            .lock()
            .map_err(|e| StorageError::Backend(e.to_string()))?;
        if guard.iter().any(|d| d.project.id == doc.project.id) {
            return Err(StorageError::Conflict(format!(
                "project {} already exists",
                doc.project.id
            )));
        }
        guard.push(doc.clone());
        Ok(doc.clone())
    }

    async fn update(&self, doc: &ProjectDocument) -> Result<ProjectDocument, StorageError> {
        doc.validate()
            .map_err(|e| StorageError::Validation(e.to_string()))?;
        let mut guard = self
            .docs
            .lock()
            .map_err(|e| StorageError::Backend(e.to_string()))?;
        let Some(existing) = guard.iter_mut().find(|d| d.project.id == doc.project.id) else {
            return Err(StorageError::NotFound(doc.project.id.to_string()));
        };
        *existing = doc.clone();
        Ok(doc.clone())
    }

    async fn delete(&self, id: ProjectId) -> Result<(), StorageError> {
        let mut guard = self
            .docs
            .lock()
            .map_err(|e| StorageError::Backend(e.to_string()))?;
        let before = guard.len();
        guard.retain(|d| d.project.id != id);
        if guard.len() == before {
            return Err(StorageError::NotFound(id.to_string()));
        }
        Ok(())
    }
}
