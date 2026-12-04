//! In-memory async job tracker for long-running AI ops.

use crate::error::AiError;
use crate::provider::AiProvider;
use crate::types::{
    FloorPlanProposal, FloorPlanUploadId, FurnitureAnalysisResult, ImageInput, JobId, JobKind,
    JobState, JobStatus,
};
use chrono::Utc;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;
use uuid::Uuid;

#[derive(Clone, Default)]
pub struct JobStore {
    inner: Arc<Mutex<HashMap<JobId, JobStatus>>>,
}

impl JobStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn get(&self, id: JobId) -> Result<JobStatus, AiError> {
        self.inner
            .lock()
            .await
            .get(&id)
            .cloned()
            .ok_or_else(|| AiError::JobNotFound(id.to_string()))
    }

    pub async fn get_by_floor_plan(&self, floor_plan_id: FloorPlanUploadId) -> Option<JobStatus> {
        self.inner
            .lock()
            .await
            .values()
            .filter(|j| j.floor_plan_id == Some(floor_plan_id))
            .max_by_key(|j| j.updated_at)
            .cloned()
    }

    async fn insert(&self, status: JobStatus) {
        self.inner.lock().await.insert(status.id, status);
    }

    async fn patch<F>(&self, id: JobId, f: F) -> Result<(), AiError>
    where
        F: FnOnce(&mut JobStatus),
    {
        let mut guard = self.inner.lock().await;
        let job = guard
            .get_mut(&id)
            .ok_or_else(|| AiError::JobNotFound(id.to_string()))?;
        f(job);
        job.updated_at = Utc::now();
        Ok(())
    }

    /// Spawn floor-plan analysis; returns job id immediately.
    pub async fn start_floor_plan_analyze(
        &self,
        provider: Arc<dyn AiProvider>,
        floor_plan_id: FloorPlanUploadId,
        image: ImageInput,
    ) -> JobId {
        let id = Uuid::new_v4();
        let now = Utc::now();
        self.insert(JobStatus {
            id,
            kind: JobKind::FloorPlanAnalyze,
            state: JobState::Queued,
            created_at: now,
            updated_at: now,
            message: Some("queued".into()),
            floor_plan_id: Some(floor_plan_id),
            floor_plan_result: None,
            furniture_result: None,
        })
        .await;

        let store = self.clone();
        tokio::spawn(async move {
            let _ = store
                .patch(id, |j| {
                    j.state = JobState::Running;
                    j.message = Some("analyzing floor plan".into());
                })
                .await;
            match provider.analyze_floor_plan(&image).await {
                Ok(proposal) => {
                    let _ = store
                        .patch(id, |j| {
                            j.state = JobState::Completed;
                            j.message = Some("completed".into());
                            j.floor_plan_result = Some(proposal);
                        })
                        .await;
                }
                Err(err) => {
                    let _ = store
                        .patch(id, |j| {
                            j.state = JobState::Failed;
                            j.message = Some(err.to_string());
                        })
                        .await;
                }
            }
        });
        id
    }

    pub async fn start_furniture_analyze(
        &self,
        provider: Arc<dyn AiProvider>,
        image: ImageInput,
    ) -> JobId {
        let id = Uuid::new_v4();
        let now = Utc::now();
        self.insert(JobStatus {
            id,
            kind: JobKind::FurnitureAnalyze,
            state: JobState::Queued,
            created_at: now,
            updated_at: now,
            message: Some("queued".into()),
            floor_plan_id: None,
            floor_plan_result: None,
            furniture_result: None,
        })
        .await;

        let store = self.clone();
        tokio::spawn(async move {
            let _ = store
                .patch(id, |j| {
                    j.state = JobState::Running;
                    j.message = Some("analyzing furniture".into());
                })
                .await;
            match provider.analyze_furniture(&image).await {
                Ok(result) => {
                    let _ = store
                        .patch(id, |j| {
                            j.state = JobState::Completed;
                            j.message = Some("completed".into());
                            j.furniture_result = Some(result);
                        })
                        .await;
                }
                Err(err) => {
                    let _ = store
                        .patch(id, |j| {
                            j.state = JobState::Failed;
                            j.message = Some(err.to_string());
                        })
                        .await;
                }
            }
        });
        id
    }

    /// Synchronous helpers for completed results (tests / short polls).
    pub async fn wait_floor_plan(
        &self,
        id: JobId,
        timeout: std::time::Duration,
    ) -> Result<FloorPlanProposal, AiError> {
        let start = std::time::Instant::now();
        loop {
            let job = self.get(id).await?;
            match job.state {
                JobState::Completed => {
                    return job
                        .floor_plan_result
                        .ok_or_else(|| AiError::Provider("missing floor plan result".into()));
                }
                JobState::Failed => {
                    return Err(AiError::Provider(
                        job.message.unwrap_or_else(|| "failed".into()),
                    ));
                }
                _ if start.elapsed() > timeout => {
                    return Err(AiError::Timeout("job wait timed out".into()));
                }
                _ => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
            }
        }
    }

    pub async fn wait_furniture(
        &self,
        id: JobId,
        timeout: std::time::Duration,
    ) -> Result<FurnitureAnalysisResult, AiError> {
        let start = std::time::Instant::now();
        loop {
            let job = self.get(id).await?;
            match job.state {
                JobState::Completed => {
                    return job
                        .furniture_result
                        .ok_or_else(|| AiError::Provider("missing furniture result".into()));
                }
                JobState::Failed => {
                    return Err(AiError::Provider(
                        job.message.unwrap_or_else(|| "failed".into()),
                    ));
                }
                _ if start.elapsed() > timeout => {
                    return Err(AiError::Timeout("job wait timed out".into()));
                }
                _ => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
            }
        }
    }
}
