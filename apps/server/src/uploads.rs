//! In-memory floor-plan upload registry (bytes on server only).

use ai::{FloorPlanUploadId, ImageInput, JobId, validate_image_meta};
use domain::ProjectId;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;
use uuid::Uuid;

#[derive(Clone)]
pub struct FloorPlanRecord {
    pub id: FloorPlanUploadId,
    pub project_id: ProjectId,
    pub filename: String,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub last_job_id: Option<JobId>,
}

#[derive(Clone, Default)]
pub struct FloorPlanUploadStore {
    inner: Arc<Mutex<HashMap<FloorPlanUploadId, FloorPlanRecord>>>,
}

impl FloorPlanUploadStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn insert(
        &self,
        project_id: ProjectId,
        filename: String,
        mime: String,
        bytes: Vec<u8>,
    ) -> Result<FloorPlanRecord, ai::AiError> {
        validate_image_meta(&mime, bytes.len() as u64, &filename)?;
        let id = Uuid::new_v4();
        let record = FloorPlanRecord {
            id,
            project_id,
            filename,
            mime,
            bytes,
            last_job_id: None,
        };
        self.inner.lock().await.insert(id, record.clone());
        Ok(record)
    }

    pub async fn get(&self, id: FloorPlanUploadId) -> Option<FloorPlanRecord> {
        self.inner.lock().await.get(&id).cloned()
    }

    pub async fn set_job(&self, id: FloorPlanUploadId, job_id: JobId) {
        if let Some(rec) = self.inner.lock().await.get_mut(&id) {
            rec.last_job_id = Some(job_id);
        }
    }

    pub async fn image_input(&self, id: FloorPlanUploadId) -> Option<ImageInput> {
        self.get(id).await.map(|r| ImageInput {
            bytes: r.bytes,
            mime: r.mime,
            filename: r.filename,
        })
    }
}
