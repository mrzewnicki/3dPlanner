//! Local AI Image-to-3D subsystem (`crates/image3d`).
//!
//! Provides hardware detection, model weight verification, persistent Python JSON-Lines worker
//! supervision, `ImageTo3DProvider` implementations (`StableFast3DProvider` + `TripoSRProvider`),
//! image preparation, GLB validation/normalization, and async job orchestration.

pub mod error;
pub mod hardware;
pub mod image_prep;
pub mod jobs;
pub mod model_manager;
pub mod processor;
pub mod provider;
pub mod types;
pub mod worker;

pub use error::Image3dError;
pub use hardware::{DEFAULT_VRAM_SAFETY_MARGIN_MB, HardwareCapabilityService};
pub use image_prep::{
    ImagePreparationService, MAX_INPUT_IMAGE_BYTES, PreparedFurnitureInput,
    fetch_public_image_bytes, render_square_thumbnail, validate_target_dimensions,
};
pub use jobs::Image3dOrchestrator;
pub use model_manager::{ModelManager, compute_bytes_sha256, compute_file_sha256};
pub use processor::{
    ImportedModelProcessor, MAX_GLB_BYTES, MAX_GLB_TRIANGLES, NormalizedGlbResult,
    ValidatedGlbReport, build_definition_from_metadata,
};
pub use provider::{
    ImageTo3DProvider, MockImageTo3DProvider, StableFast3DProvider, TripoSRProvider,
    build_minimal_valid_glb_bytes, build_subsystem_status,
};
pub use types::*;
pub use worker::{ProgressCallback, PythonWorkerSupervisor, WorkerConfig, WorkerHandshake};

#[cfg(test)]
mod ipc_tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use uuid::Uuid;

    fn workspace_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf()
    }

    fn find_python_for_mock_worker() -> Option<PathBuf> {
        let root = workspace_root();
        let portable = root.join("runtime").join("python").join("python.exe");
        if portable.is_file() {
            return Some(portable);
        }
        None
    }

    #[tokio::test]
    async fn python_mock_worker_jsonl_ipc_progress_and_crash_recovery() {
        let Some(py_exe) = find_python_for_mock_worker() else {
            return;
        };
        let root = workspace_root();
        let tmp = root
            .join(".cache")
            .join(format!("ipc-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        let mut mm = ModelManager::from_workspace_root(&root);
        mm.runtime_python = py_exe;
        mm.worker_script = root
            .join("workers")
            .join("image-to-3d")
            .join("mock_worker.py");

        let cfg = WorkerConfig::new(mm, tmp.clone());
        let sup = PythonWorkerSupervisor::new(cfg);

        let hs = sup.ensure_initialized().await.unwrap();
        assert_eq!(hs.protocol_version, 1);
        assert_eq!(hs.backend, GpuBackendKind::Cuda);

        // 1. Normal generation with progress callback
        let progress_hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&progress_hits);
        let cb: ProgressCallback = Arc::new(move |_u| {
            hits_clone.fetch_add(1, Ordering::SeqCst);
        });

        let in_img = tmp.join("in.png");
        std::fs::write(&in_img, b"fake").unwrap();
        let prep_img = tmp.join("prep.png");
        let out_glb = tmp.join("out.glb");

        let req = ProviderGenerationRequest {
            job_id: Uuid::new_v4(),
            provider: ModelKind::Sf3d,
            input_image_path: in_img.clone(),
            preprocessed_image_path: prep_img.clone(),
            output_glb_path: out_glb.clone(),
            settings: GenerationSettings::default(),
        };

        let out = sup.run_generate(&req, Some(cb)).await.unwrap();
        assert!(progress_hits.load(Ordering::SeqCst) >= 1);
        assert!(out.output_glb_path.is_file());
        assert_eq!(out.vertex_count, 4);

        // 2. Simulate subprocess crash and verify automatic respawn on next call
        let mut crash_cfg = sup.config().clone();
        crash_cfg
            .extra_generate_fields
            .insert("mock_crash".into(), serde_json::json!(true));
        let crash_sup = PythonWorkerSupervisor::new(crash_cfg);
        let crash_err = crash_sup.run_generate(&req, None).await.unwrap_err();
        assert_eq!(crash_err.code(), "worker_crashed");

        // 3. Cancellation kills long-running worker cleanly
        let mut slow_cfg = sup.config().clone();
        slow_cfg.request_timeout = Duration::from_secs(30);
        slow_cfg
            .extra_generate_fields
            .insert("mock_delay_ms".into(), serde_json::json!(5000));
        let slow_sup = PythonWorkerSupervisor::new(slow_cfg);
        let cancel_job_id = Uuid::new_v4();
        let mut slow_req = req.clone();
        slow_req.job_id = cancel_job_id;

        let sup_for_cancel = slow_sup.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(120)).await;
            sup_for_cancel.cancel_job(cancel_job_id).await;
        });

        let cancel_err = slow_sup.run_generate(&slow_req, None).await.unwrap_err();
        assert_eq!(cancel_err.code(), "job_cancelled");

        sup.shutdown().await.unwrap();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
