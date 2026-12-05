//! Disk-backed project document repository (`{root}/{project_id}.json`).
//!
//! Ensures projects saved via "Save server" without PostgreSQL survive server restarts
//! and application updates when pointed at `%LOCALAPPDATA%\InteriorDesigner\data\server-projects`.

use crate::{ProjectDocumentRepository, ProjectListItem, StorageError};
use async_trait::async_trait;
use domain::ProjectId;
use scene::ProjectDocument;
use std::path::{Path, PathBuf};
use tokio::sync::Mutex;

#[derive(Debug)]
pub struct FileProjectDocumentRepository {
    root: PathBuf,
    write_lock: Mutex<()>,
}

impl FileProjectDocumentRepository {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            write_lock: Mutex::new(()),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn doc_path(&self, id: ProjectId) -> PathBuf {
        self.root.join(format!("{id}.json"))
    }

    fn temp_doc_path(&self, id: ProjectId) -> PathBuf {
        self.root.join(format!(".{id}.json.tmp"))
    }

    async fn write_atomic(&self, doc: &ProjectDocument) -> Result<(), StorageError> {
        tokio::fs::create_dir_all(&self.root)
            .await
            .map_err(|e| StorageError::Backend(e.to_string()))?;
        let json = doc
            .to_json_string()
            .map_err(|e| StorageError::Validation(e.to_string()))?;
        let tmp_path = self.temp_doc_path(doc.project.id);
        let final_path = self.doc_path(doc.project.id);
        tokio::fs::write(&tmp_path, json.as_bytes())
            .await
            .map_err(|e| StorageError::Backend(e.to_string()))?;
        tokio::fs::rename(&tmp_path, &final_path)
            .await
            .map_err(|e| StorageError::Backend(e.to_string()))?;
        Ok(())
    }
}

#[async_trait]
impl ProjectDocumentRepository for FileProjectDocumentRepository {
    async fn list(&self) -> Result<Vec<ProjectListItem>, StorageError> {
        let mut dir = match tokio::fs::read_dir(&self.root).await {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(StorageError::Backend(e.to_string())),
        };

        let mut items = Vec::new();
        while let Some(entry) = dir
            .next_entry()
            .await
            .map_err(|e| StorageError::Backend(e.to_string()))?
        {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if name.starts_with('.') || !name.to_ascii_lowercase().ends_with(".json") {
                continue;
            }
            if let Ok(raw) = tokio::fs::read_to_string(&path).await
                && let Ok(doc) = ProjectDocument::from_json_str(&raw)
            {
                items.push(ProjectListItem::from(&doc));
            }
        }
        items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(items)
    }

    async fn get(&self, id: ProjectId) -> Result<ProjectDocument, StorageError> {
        let path = self.doc_path(id);
        let raw = tokio::fs::read_to_string(&path)
            .await
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => StorageError::NotFound(id.to_string()),
                _ => StorageError::Backend(e.to_string()),
            })?;
        ProjectDocument::from_json_str(&raw).map_err(|e| StorageError::Backend(e.to_string()))
    }

    async fn create(&self, doc: &ProjectDocument) -> Result<ProjectDocument, StorageError> {
        doc.validate()
            .map_err(|e| StorageError::Validation(e.to_string()))?;
        let _guard = self.write_lock.lock().await;
        let path = self.doc_path(doc.project.id);
        if tokio::fs::try_exists(&path)
            .await
            .map_err(|e| StorageError::Backend(e.to_string()))?
        {
            return Err(StorageError::Conflict(format!(
                "project {} already exists",
                doc.project.id
            )));
        }
        self.write_atomic(doc).await?;
        Ok(doc.clone())
    }

    async fn update(&self, doc: &ProjectDocument) -> Result<ProjectDocument, StorageError> {
        doc.validate()
            .map_err(|e| StorageError::Validation(e.to_string()))?;
        let _guard = self.write_lock.lock().await;
        let path = self.doc_path(doc.project.id);
        if !tokio::fs::try_exists(&path)
            .await
            .map_err(|e| StorageError::Backend(e.to_string()))?
        {
            return Err(StorageError::NotFound(doc.project.id.to_string()));
        }
        self.write_atomic(doc).await?;
        Ok(doc.clone())
    }

    async fn delete(&self, id: ProjectId) -> Result<(), StorageError> {
        let _guard = self.write_lock.lock().await;
        let path = self.doc_path(id);
        match tokio::fs::remove_file(&path).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(StorageError::NotFound(id.to_string()))
            }
            Err(e) => Err(StorageError::Backend(e.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::{Project, Room};

    fn sample_doc(name: &str) -> ProjectDocument {
        let project = Project::new(name);
        let mut doc = ProjectDocument::new(project);
        let room = Room::new(doc.project.id, "Living Room");
        doc.project.add_room(&room);
        doc.rooms.push(room);
        doc
    }

    #[tokio::test]
    async fn file_repository_crud_and_restart_survival() {
        let dir = std::env::temp_dir().join(format!("planner-file-projects-{}", uuid::Uuid::new_v4()));
        let repo = FileProjectDocumentRepository::new(&dir);

        // Initially empty even if directory doesn't exist yet
        assert!(repo.list().await.unwrap().is_empty());

        let mut doc = sample_doc("Loft Apartment");
        let id = doc.project.id;

        // Create
        repo.create(&doc).await.unwrap();

        // Duplicate create fails with Conflict
        let dup_err = repo.create(&doc).await.unwrap_err();
        assert!(matches!(dup_err, StorageError::Conflict(_)));

        // Survives re-instantiation (simulating server restart / app update)
        let repo_after_restart = FileProjectDocumentRepository::new(&dir);
        let loaded = repo_after_restart.get(id).await.unwrap();
        assert_eq!(loaded.project.name, "Loft Apartment");
        assert_eq!(loaded.rooms.len(), 1);

        let list = repo_after_restart.list().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, id);

        // Update
        doc.project.name = "Updated Loft".into();
        doc.touch();
        repo_after_restart.update(&doc).await.unwrap();
        let updated = repo_after_restart.get(id).await.unwrap();
        assert_eq!(updated.project.name, "Updated Loft");

        // Delete
        repo_after_restart.delete(id).await.unwrap();
        assert!(matches!(
            repo_after_restart.get(id).await.unwrap_err(),
            StorageError::NotFound(_)
        ));
        assert!(matches!(
            repo_after_restart.delete(id).await.unwrap_err(),
            StorageError::NotFound(_)
        ));

        let _ = tokio::fs::remove_dir_all(&dir).await;
    }
}
