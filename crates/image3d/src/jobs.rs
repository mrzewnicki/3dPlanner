//! Serialized GPU job orchestrator and persistent imported-furniture library index.

use crate::error::Image3dError;
use crate::hardware::HardwareCapabilityService;
use crate::image_prep::PreparedFurnitureInput;
use crate::model_manager::ModelManager;
use crate::processor::ImportedModelProcessor;
use crate::provider::{
    ImageTo3DProvider, MockImageTo3DProvider, StableFast3DProvider, TripoSRProvider,
    build_subsystem_status,
};
use crate::types::{
    FurnitureApproveOverrides, GenerationSettings, Image3dJobId, Image3dJobStage, Image3dJobStatus,
    ModelKind, ProgressUpdate, ProviderGenerationRequest, SubsystemStatus,
};
use crate::worker::{ProgressCallback, PythonWorkerSupervisor, WorkerConfig};
use chrono::Utc;
use furniture::{FurnitureDefinition, GeometrySpec};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use storage::AssetStore;
use tokio::sync::{Mutex, Semaphore};
use tracing::{info, warn};
use uuid::Uuid;

const LIBRARY_INDEX_KEY: &str = "furniture-assets/index.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ApprovedLibraryIndex {
    definitions: Vec<FurnitureDefinition>,
}

/// High-level service managing providers, GPU job queue, asset normalization, and library approval.
#[derive(Clone)]
pub struct Image3dOrchestrator {
    inner: Arc<OrchestratorInner>,
}

struct OrchestratorInner {
    sf3d_provider: Arc<dyn ImageTo3DProvider>,
    triposr_provider: Arc<dyn ImageTo3DProvider>,
    supervisor: Option<PythonWorkerSupervisor>,
    hardware: HardwareCapabilityService,
    processor: ImportedModelProcessor,
    assets: Arc<dyn AssetStore>,
    work_dir: PathBuf,
    /// Strict concurrency = 1 semaphore so two GPU reconstructions never contend for VRAM.
    gpu_semaphore: Arc<Semaphore>,
    jobs: Mutex<HashMap<Image3dJobId, Image3dJobStatus>>,
    library_lock: Mutex<()>,
}

impl Image3dOrchestrator {
    /// Construct production orchestrator rooted at `workspace_root`.
    /// If `IMAGE3D_PROVIDER=mock` is set, uses `MockImageTo3DProvider` for deterministic testing.
    pub fn from_workspace(
        workspace_root: impl Into<PathBuf>,
        assets: Arc<dyn AssetStore>,
        work_dir: impl Into<PathBuf>,
    ) -> Self {
        let ws_root = workspace_root.into();
        let work_dir = work_dir.into();
        let _ = std::fs::create_dir_all(&work_dir);

        let hardware = HardwareCapabilityService::default();
        let use_mock = std::env::var("IMAGE3D_PROVIDER")
            .map(|v| v.eq_ignore_ascii_case("mock"))
            .unwrap_or(false);

        if use_mock {
            let mock: Arc<dyn ImageTo3DProvider> = Arc::new(MockImageTo3DProvider::new());
            return Self::with_providers(mock.clone(), mock, None, hardware, assets, work_dir);
        }

        let mm = ModelManager::from_workspace_root(&ws_root);
        let worker_cfg = WorkerConfig::new(mm, work_dir.clone());
        let supervisor = PythonWorkerSupervisor::new(worker_cfg);

        let sf3d: Arc<dyn ImageTo3DProvider> = Arc::new(StableFast3DProvider::new(
            supervisor.clone(),
            hardware.clone(),
        ));
        let triposr: Arc<dyn ImageTo3DProvider> =
            Arc::new(TripoSRProvider::new(supervisor.clone(), hardware.clone()));

        Self::with_providers(sf3d, triposr, Some(supervisor), hardware, assets, work_dir)
    }

    pub fn with_providers(
        sf3d_provider: Arc<dyn ImageTo3DProvider>,
        triposr_provider: Arc<dyn ImageTo3DProvider>,
        supervisor: Option<PythonWorkerSupervisor>,
        hardware: HardwareCapabilityService,
        assets: Arc<dyn AssetStore>,
        work_dir: PathBuf,
    ) -> Self {
        Self {
            inner: Arc::new(OrchestratorInner {
                sf3d_provider,
                triposr_provider,
                supervisor,
                hardware,
                processor: ImportedModelProcessor::new(),
                assets,
                work_dir,
                gpu_semaphore: Arc::new(Semaphore::new(1)),
                jobs: Mutex::new(HashMap::new()),
                library_lock: Mutex::new(()),
            }),
        }
    }

    pub async fn status(&self) -> SubsystemStatus {
        if let Some(sup) = &self.inner.supervisor {
            build_subsystem_status(sup, &self.inner.hardware).await
        } else {
            self.inner.sf3d_provider.get_status().await
        }
    }

    /// Install or import weights for `model` (`hf_token` is ephemeral in-memory only).
    pub async fn install_model(
        &self,
        model: ModelKind,
        hf_token: Option<String>,
        offline_bundle_path: Option<PathBuf>,
    ) -> Result<SubsystemStatus, Image3dError> {
        let Some(sup) = &self.inner.supervisor else {
            return Ok(self.status().await);
        };
        let _permit = self
            .inner
            .gpu_semaphore
            .acquire()
            .await
            .map_err(|_| Image3dError::WorkerCrashed("semaphore closed".into()))?;
        sup.install_model(model, hf_token, offline_bundle_path)
            .await?;
        Ok(self.status().await)
    }

    /// Enqueue an asynchronous local 3D generation job.
    pub async fn submit_job(
        &self,
        prepared: PreparedFurnitureInput,
        settings: GenerationSettings,
    ) -> Image3dJobStatus {
        let job_id = Uuid::new_v4();
        let now = Utc::now();
        let initial = Image3dJobStatus {
            job_id,
            stage: Image3dJobStage::Pending,
            progress: 0.02,
            message: "Queued for local 3D GPU reconstruction".into(),
            provider: settings.provider,
            created_at: now,
            updated_at: now,
            error_code: None,
            error_message: None,
            asset_metadata: None,
            preview_definition: None,
        };

        self.inner.jobs.lock().await.insert(job_id, initial.clone());

        let orch = self.clone();
        tokio::spawn(async move {
            orch.execute_job(job_id, prepared, settings).await;
        });

        initial
    }

    async fn execute_job(
        &self,
        job_id: Image3dJobId,
        prepared: PreparedFurnitureInput,
        settings: GenerationSettings,
    ) {
        // Wait for exclusive GPU slot
        let Ok(_gpu_permit) = self.inner.gpu_semaphore.acquire().await else {
            return;
        };

        // Check if cancelled while waiting in queue
        {
            let jobs = self.inner.jobs.lock().await;
            if let Some(j) = jobs.get(&job_id)
                && j.stage == Image3dJobStage::Cancelled
            {
                return;
            }
        }

        self.update_stage(
            job_id,
            Image3dJobStage::CheckingHardware,
            0.08,
            "Verifying GPU hardware and model readiness",
        )
        .await;

        let job_dir = self.inner.work_dir.join(format!("job-{job_id}"));
        if let Err(err) = std::fs::create_dir_all(&job_dir) {
            self.fail_job(job_id, Image3dError::Storage(err.to_string()))
                .await;
            return;
        }

        let input_path = job_dir.join("input.png");
        let prep_path = job_dir.join("preprocessed.png");
        let out_glb_path = job_dir.join("raw-output.glb");

        if let Err(err) = std::fs::write(&input_path, &prepared.normalized_png) {
            self.fail_job(job_id, Image3dError::Storage(err.to_string()))
                .await;
            let _ = std::fs::remove_dir_all(&job_dir);
            return;
        }

        let provider: Arc<dyn ImageTo3DProvider> = match settings.provider {
            ModelKind::Sf3d => Arc::clone(&self.inner.sf3d_provider),
            ModelKind::Triposr => Arc::clone(&self.inner.triposr_provider),
        };

        let orch_progress = self.clone();
        let cb: ProgressCallback = Arc::new(move |upd: ProgressUpdate| {
            let orch_p = orch_progress.clone();
            tokio::spawn(async move {
                orch_p
                    .update_stage(job_id, upd.stage, upd.progress, upd.message)
                    .await;
            });
        });

        let prov_req = ProviderGenerationRequest {
            job_id,
            provider: settings.provider,
            input_image_path: input_path,
            preprocessed_image_path: prep_path,
            output_glb_path: out_glb_path,
            settings: settings.clone(),
        };

        let gen_res = provider.generate(&prov_req, Some(cb)).await;
        let gen_out = match gen_res {
            Ok(out) => out,
            Err(Image3dError::Cancelled(_)) => {
                self.mark_cancelled(job_id).await;
                let _ = std::fs::remove_dir_all(&job_dir);
                return;
            }
            Err(err) => {
                self.fail_job(job_id, err).await;
                let _ = std::fs::remove_dir_all(&job_dir);
                return;
            }
        };

        self.update_stage(
            job_id,
            Image3dJobStage::Validating,
            0.92,
            "Validating GLB mesh, UVs, and PBR textures",
        )
        .await;

        let hw = self.inner.hardware.probe_host();
        let (gpu_backend, gpu_name) = hw
            .selected_adapter
            .map(|a| (a.backend, a.name))
            .unwrap_or((crate::types::GpuBackendKind::None, "GPU".into()));

        self.update_stage(
            job_id,
            Image3dJobStage::Optimizing,
            0.96,
            "Normalizing Y=0 floor pivot, scale, and XZ footprint",
        )
        .await;

        let asset_id = job_id.to_string();
        let stored = self
            .inner
            .processor
            .process_and_store(
                self.inner.assets.as_ref(),
                &asset_id,
                &prepared,
                &gen_out,
                &settings,
                gpu_backend,
                &gpu_name,
                false,
            )
            .await;

        let _ = std::fs::remove_dir_all(&job_dir);

        match stored {
            Ok((meta, preview_def)) => {
                let mut jobs = self.inner.jobs.lock().await;
                if let Some(j) = jobs.get_mut(&job_id)
                    && j.stage != Image3dJobStage::Cancelled
                {
                    j.stage = Image3dJobStage::Completed;
                    j.progress = 1.0;
                    j.message = "3D model ready for preview & library approval".into();
                    j.updated_at = Utc::now();
                    j.asset_metadata = Some(meta);
                    j.preview_definition = Some(preview_def);
                }
                info!(%job_id, "local AI Image-to-3D generation completed");
            }
            Err(err) => {
                self.fail_job(job_id, err).await;
            }
        }
    }

    async fn update_stage(
        &self,
        job_id: Image3dJobId,
        stage: Image3dJobStage,
        progress: f32,
        message: impl Into<String>,
    ) {
        let mut jobs = self.inner.jobs.lock().await;
        if let Some(j) = jobs.get_mut(&job_id)
            && !j.stage.is_terminal()
        {
            j.stage = stage;
            j.progress = progress.clamp(0.0, 1.0);
            j.message = message.into();
            j.updated_at = Utc::now();
        }
    }

    async fn fail_job(&self, job_id: Image3dJobId, err: Image3dError) {
        warn!(%job_id, code = err.code(), %err, "local AI Image-to-3D job failed");
        let mut jobs = self.inner.jobs.lock().await;
        if let Some(j) = jobs.get_mut(&job_id) {
            j.stage = Image3dJobStage::Failed;
            j.error_code = Some(err.code().to_string());
            j.error_message = Some(err.to_string());
            j.message = err.to_string();
            j.updated_at = Utc::now();
        }
    }

    async fn mark_cancelled(&self, job_id: Image3dJobId) {
        let mut jobs = self.inner.jobs.lock().await;
        if let Some(j) = jobs.get_mut(&job_id) {
            j.stage = Image3dJobStage::Cancelled;
            j.message = "Generation cancelled by user".into();
            j.updated_at = Utc::now();
        }
    }

    pub async fn get_job(&self, job_id: Image3dJobId) -> Result<Image3dJobStatus, Image3dError> {
        self.inner
            .jobs
            .lock()
            .await
            .get(&job_id)
            .cloned()
            .ok_or_else(|| Image3dError::JobNotFound(job_id.to_string()))
    }

    pub async fn cancel_job(&self, job_id: Image3dJobId) -> Result<Image3dJobStatus, Image3dError> {
        let provider = {
            let mut jobs = self.inner.jobs.lock().await;
            let job = jobs
                .get_mut(&job_id)
                .ok_or_else(|| Image3dError::JobNotFound(job_id.to_string()))?;
            if job.stage.is_terminal() {
                return Ok(job.clone());
            }
            job.stage = Image3dJobStage::Cancelled;
            job.message = "Generation cancelled by user".into();
            job.updated_at = Utc::now();
            job.provider
        };

        match provider {
            ModelKind::Sf3d => {
                let _ = self.inner.sf3d_provider.cancel(job_id).await;
            }
            ModelKind::Triposr => {
                let _ = self.inner.triposr_provider.cancel(job_id).await;
            }
        }

        self.get_job(job_id).await
    }

    /// Approve a completed generation job into the persistent `AssetStore` furniture library,
    /// optionally applying user overrides (name, category, target dimensions, scale mode).
    pub async fn approve_job(
        &self,
        job_id: Image3dJobId,
        overrides: FurnitureApproveOverrides,
    ) -> Result<FurnitureDefinition, Image3dError> {
        let (meta, current_def) = {
            let jobs = self.inner.jobs.lock().await;
            let job = jobs
                .get(&job_id)
                .ok_or_else(|| Image3dError::JobNotFound(job_id.to_string()))?;
            if job.stage != Image3dJobStage::Completed {
                return Err(Image3dError::InvalidGlb(format!(
                    "job {job_id} is in stage `{:?}` and cannot be approved yet",
                    job.stage
                )));
            }
            let meta = job
                .asset_metadata
                .clone()
                .ok_or_else(|| Image3dError::InvalidGlb("job missing asset metadata".into()))?;
            let def = job
                .preview_definition
                .clone()
                .ok_or_else(|| Image3dError::InvalidGlb("job missing preview definition".into()))?;
            (meta, def)
        };

        let needs_rescale = overrides.name.is_some()
            || overrides.category.is_some()
            || overrides.dimensions_m.is_some()
            || overrides.scale_mode.is_some();

        let (mut final_meta, final_def) = if needs_rescale {
            self.inner
                .processor
                .rescale_stored_asset(
                    self.inner.assets.as_ref(),
                    meta,
                    overrides.name,
                    overrides.category,
                    overrides.dimensions_m,
                    overrides.scale_mode,
                )
                .await?
        } else {
            (meta, current_def)
        };

        final_meta.approved_to_library = true;
        let meta_key = format!("furniture-assets/{}/metadata.json", final_meta.asset_id);
        let meta_bytes = serde_json::to_vec_pretty(&final_meta)
            .map_err(|e| Image3dError::Storage(e.to_string()))?;
        self.inner.assets.put(&meta_key, &meta_bytes).await?;

        // Update job record in memory
        {
            let mut jobs = self.inner.jobs.lock().await;
            if let Some(j) = jobs.get_mut(&job_id) {
                j.asset_metadata = Some(final_meta);
                j.preview_definition = Some(final_def.clone());
            }
        }

        // Persist in approved library index
        let _guard = self.inner.library_lock.lock().await;
        let mut index = self.read_library_index().await;
        if let Some(existing) = index.definitions.iter_mut().find(|d| d.id == final_def.id) {
            *existing = final_def.clone();
        } else {
            index.definitions.push(final_def.clone());
        }
        let idx_bytes =
            serde_json::to_vec_pretty(&index).map_err(|e| Image3dError::Storage(e.to_string()))?;
        self.inner.assets.put(LIBRARY_INDEX_KEY, &idx_bytes).await?;

        Ok(final_def)
    }

    pub async fn list_approved_definitions(&self) -> Vec<FurnitureDefinition> {
        self.read_library_index().await.definitions
    }

    /// Remove an approved library definition and best-effort delete its stored assets.
    /// Returns `Ok(true)` when an entry was removed, `Ok(false)` when it was already absent.
    pub async fn remove_approved_definition(&self, def_id: &str) -> Result<bool, Image3dError> {
        let _guard = self.inner.library_lock.lock().await;
        let mut index = self.read_library_index().await;
        let Some(pos) = index.definitions.iter().position(|d| d.id == def_id) else {
            return Ok(false);
        };
        let removed = index.definitions.remove(pos);
        let idx_bytes =
            serde_json::to_vec_pretty(&index).map_err(|e| Image3dError::Storage(e.to_string()))?;
        self.inner.assets.put(LIBRARY_INDEX_KEY, &idx_bytes).await?;

        let asset_id = match &removed.geometry {
            GeometrySpec::ImportedModel { asset_id, path, .. } => asset_id
                .clone()
                .or_else(|| asset_id_from_furniture_path(path)),
            _ => None,
        };

        if let Some(asset_id) = asset_id {
            let meta_key = format!("furniture-assets/{asset_id}/metadata.json");
            let mut keys = Vec::new();
            if let Ok(bytes) = self.inner.assets.get(&meta_key).await
                && let Ok(meta) = serde_json::from_slice::<crate::types::GeneratedAssetMetadata>(&bytes)
            {
                keys.extend(asset_keys_from_meta(&meta));
            } else {
                keys.extend(fallback_asset_keys(&asset_id, &removed));
            }
            keys.push(meta_key);
            keys.sort();
            keys.dedup();
            for key in keys {
                if let Err(err) = self.inner.assets.delete(&key).await {
                    warn!("failed deleting furniture asset `{key}`: {err}");
                }
            }
        }

        Ok(true)
    }

    async fn read_library_index(&self) -> ApprovedLibraryIndex {
        match self.inner.assets.get(LIBRARY_INDEX_KEY).await {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(_) => ApprovedLibraryIndex::default(),
        }
    }
}

fn asset_id_from_furniture_path(path: &str) -> Option<String> {
    let clean = path.trim().trim_start_matches('/').replace('\\', "/");
    let mut parts = clean.split('/');
    if parts.next()? != "furniture-assets" {
        return None;
    }
    parts.next().map(str::to_string)
}

fn asset_keys_from_meta(meta: &crate::types::GeneratedAssetMetadata) -> Vec<String> {
    vec![
        meta.original_glb_key.clone(),
        meta.optimized_glb_key.clone(),
        meta.source_image_key.clone(),
        meta.preprocessed_image_key.clone(),
        meta.thumbnail_key.clone(),
    ]
}

fn fallback_asset_keys(asset_id: &str, def: &FurnitureDefinition) -> Vec<String> {
    let prefix = format!("furniture-assets/{asset_id}");
    let mut keys = vec![
        format!("{prefix}/original-model.glb"),
        format!("{prefix}/optimized-model.glb"),
        format!("{prefix}/source-image.png"),
        format!("{prefix}/preprocessed-image.png"),
        format!("{prefix}/thumbnail.png"),
    ];
    if let GeometrySpec::ImportedModel {
        path,
        thumbnail_path,
        ..
    } = &def.geometry
    {
        keys.push(path.clone());
        if let Some(thumb) = thumbnail_path {
            keys.push(thumb.clone());
        }
    }
    keys
}
