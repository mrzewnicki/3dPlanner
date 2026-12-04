//! SQLx-backed [`ProjectDocumentRepository`].

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use domain::ProjectId;
use scene::ProjectDocument;
use sqlx::PgPool;
use storage::{ProjectDocumentRepository, ProjectListItem, StorageError};
use uuid::Uuid;

pub struct PgProjectDocumentRepository {
    pool: PgPool,
}

impl PgProjectDocumentRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Debug, sqlx::FromRow)]
struct ProjectRow {
    id: Uuid,
    name: String,
    format_version: i32,
    document: serde_json::Value,
    #[allow(dead_code)]
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

fn map_db(err: sqlx::Error) -> StorageError {
    StorageError::Backend(err.to_string())
}

fn parse_doc(value: serde_json::Value) -> Result<ProjectDocument, StorageError> {
    ProjectDocument::from_json_value(value).map_err(|e| StorageError::Validation(e.to_string()))
}

#[async_trait]
impl ProjectDocumentRepository for PgProjectDocumentRepository {
    async fn list(&self) -> Result<Vec<ProjectListItem>, StorageError> {
        let rows: Vec<ProjectRow> = sqlx::query_as(
            r#"
            SELECT id, name, format_version, document, created_at, updated_at
            FROM projects
            ORDER BY updated_at DESC
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_db)?;

        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let doc = parse_doc(row.document)?;
            items.push(ProjectListItem {
                id: ProjectId::from_uuid(row.id),
                name: row.name,
                room_count: doc.rooms.len(),
                furniture_count: doc.furniture.len(),
                format_version: row.format_version as u32,
                updated_at: row.updated_at,
            });
        }
        Ok(items)
    }

    async fn get(&self, id: ProjectId) -> Result<ProjectDocument, StorageError> {
        let row: Option<ProjectRow> = sqlx::query_as(
            r#"
            SELECT id, name, format_version, document, created_at, updated_at
            FROM projects
            WHERE id = $1
            "#,
        )
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_db)?;

        let row = row.ok_or_else(|| StorageError::NotFound(id.to_string()))?;
        parse_doc(row.document)
    }

    async fn create(&self, doc: &ProjectDocument) -> Result<ProjectDocument, StorageError> {
        doc.validate()
            .map_err(|e| StorageError::Validation(e.to_string()))?;
        let value = doc
            .to_json_value()
            .map_err(|e| StorageError::Validation(e.to_string()))?;

        let result = sqlx::query(
            r#"
            INSERT INTO projects (id, name, format_version, document, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6)
            "#,
        )
        .bind(doc.project.id.as_uuid())
        .bind(&doc.project.name)
        .bind(doc.format_version as i32)
        .bind(&value)
        .bind(doc.project.created_at)
        .bind(doc.project.updated_at)
        .execute(&self.pool)
        .await;

        match result {
            Ok(_) => Ok(doc.clone()),
            Err(sqlx::Error::Database(db)) if db.constraint().is_some() => Err(
                StorageError::Conflict(format!("project {} already exists", doc.project.id)),
            ),
            Err(e) => Err(map_db(e)),
        }
    }

    async fn update(&self, doc: &ProjectDocument) -> Result<ProjectDocument, StorageError> {
        doc.validate()
            .map_err(|e| StorageError::Validation(e.to_string()))?;
        let value = doc
            .to_json_value()
            .map_err(|e| StorageError::Validation(e.to_string()))?;

        let result = sqlx::query(
            r#"
            UPDATE projects
            SET name = $2,
                format_version = $3,
                document = $4,
                updated_at = $5
            WHERE id = $1
            "#,
        )
        .bind(doc.project.id.as_uuid())
        .bind(&doc.project.name)
        .bind(doc.format_version as i32)
        .bind(&value)
        .bind(doc.project.updated_at)
        .execute(&self.pool)
        .await
        .map_err(map_db)?;

        if result.rows_affected() == 0 {
            return Err(StorageError::NotFound(doc.project.id.to_string()));
        }
        Ok(doc.clone())
    }

    async fn delete(&self, id: ProjectId) -> Result<(), StorageError> {
        let result = sqlx::query("DELETE FROM projects WHERE id = $1")
            .bind(id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(map_db)?;
        if result.rows_affected() == 0 {
            return Err(StorageError::NotFound(id.to_string()));
        }
        Ok(())
    }
}
