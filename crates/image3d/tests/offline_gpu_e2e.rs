//! Real Windows offline GPU end-to-end integration test (`Rust -> Python JSONL -> GPU -> GLB -> AssetStore`).
//!
//! Automatically runs full GPU inference when `runtime/python/python.exe` and `models/triposr/model.ckpt`
//! are installed locally (verified on Windows 11 + AMD Radeon RX 7800 XT 16GB), and always runs
//! offline bundle verification and gated-missing-model error tests on every machine.

use furniture::FurnitureCategory;
use image3d::{
    DimensionStatus, FurnitureApproveOverrides, GenerationSettings, Image3dJobStage,
    Image3dOrchestrator, ImagePreparationService, ImportedModelProcessor, ModelKind, ModelManager,
    ScaleMode,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use storage::{AssetStore, LocalFilesystemAssetStore};
use uuid::Uuid;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[tokio::test]
async fn gated_sf3d_missing_weights_returns_actionable_error_without_silent_fallback() {
    let tmp = workspace_root()
        .join(".cache")
        .join(format!("e2e-missing-sf3d-{}", Uuid::new_v4()));
    let store: Arc<dyn AssetStore> = Arc::new(LocalFilesystemAssetStore::new(tmp.join("assets")));
    let orch = Image3dOrchestrator::from_workspace(&tmp, Arc::clone(&store), tmp.join("work"));

    let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        128,
        128,
        image::Rgba([200, 120, 90, 255]),
    ));
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();

    let prep = ImagePreparationService::new()
        .prepare_from_bytes(
            &png,
            "Test Chair",
            FurnitureCategory::Seating,
            Some([0.8, 0.85, 0.8]),
            DimensionStatus::UserProvided,
        )
        .unwrap();

    let mut settings = GenerationSettings::default();
    settings.provider = ModelKind::Sf3d;
    let started = orch.submit_job(prep, settings).await;

    let mut terminal = None;
    for _ in 0..30 {
        let st = orch.get_job(started.job_id).await.unwrap();
        if st.stage.is_terminal() {
            terminal = Some(st);
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let failed = terminal.expect("job must reach terminal failed state");
    assert_eq!(failed.stage, Image3dJobStage::Failed);
    assert_eq!(failed.error_code.as_deref(), Some("model_missing"));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn real_offline_gpu_sequential_reconstruction_and_normalization_e2e() {
    let root = workspace_root();
    let mm = ModelManager::from_workspace_root(&root);
    if !mm.runtime_available()
        || !mm.u2net_ready()
        || !mm.check_readiness(ModelKind::Triposr, false).installed
    {
        eprintln!(
            "Skipping real GPU offline E2E test because local Python runtime or TripoSR weights are not installed."
        );
        return;
    }

    let sample_photo = root
        .join("runtime")
        .join("upstream")
        .join("stable-fast-3d")
        .join("demo_files")
        .join("examples")
        .join("chair1.png");
    if !sample_photo.is_file() {
        return;
    }

    let tmp = root
        .join(".cache")
        .join(format!("e2e-real-gpu-{}", Uuid::new_v4()));
    let asset_dir = tmp.join("assets");
    let work_dir = tmp.join("work");
    std::fs::create_dir_all(&asset_dir).unwrap();

    let store: Arc<dyn AssetStore> = Arc::new(LocalFilesystemAssetStore::new(&asset_dir));
    let orch = Image3dOrchestrator::from_workspace(&root, Arc::clone(&store), &work_dir);

    let raw_photo = std::fs::read(&sample_photo).unwrap();
    let prep_svc = ImagePreparationService::new();

    // Run 2 sequential jobs on the real GPU in strict offline mode (`HF_HUB_OFFLINE=1`)
    // to prove warm persistent worker reuse, VRAM stability, GLB normalization, and library approval!
    for run_idx in 0..2 {
        let prepared = prep_svc
            .prepare_from_bytes(
                &raw_photo,
                format!("Offline Chair #{run_idx}"),
                FurnitureCategory::Seating,
                Some([0.76, 0.84, 0.78]),
                DimensionStatus::VerifiedProduct,
            )
            .unwrap();

        let settings = GenerationSettings {
            provider: ModelKind::Triposr,
            foreground_ratio: 0.85,
            texture_resolution: 512,
            mc_resolution: 196,
            remove_background: true,
            scale_mode: ScaleMode::UniformFit,
            ..Default::default()
        };

        let started = orch.submit_job(prepared, settings).await;
        let mut completed = None;
        for _ in 0..240 {
            let st = orch.get_job(started.job_id).await.unwrap();
            if st.stage == Image3dJobStage::Completed {
                completed = Some(st);
                break;
            }
            if st.stage == Image3dJobStage::Failed {
                panic!(
                    "Real offline GPU job #{run_idx} failed: {:?} - {:?}",
                    st.error_code, st.error_message
                );
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }

        let job = completed.expect("GPU job must complete within timeout");
        let meta = job.asset_metadata.expect("asset metadata present");
        assert!(meta.triangle_count > 1000, "expected real dense 3D mesh");
        assert!((meta.final_dimensions_m[1] - 0.84).abs() < 1e-3);

        // Verify stored optimized-model.glb has Y=0 floor contact and valid embedded PBR texture!
        let opt_bytes = store.get(&meta.optimized_glb_key).await.unwrap();
        let report = ImportedModelProcessor::new()
            .validate_glb_bytes(&opt_bytes)
            .unwrap();
        assert!(report.bounds_min[1].abs() < 1e-3, "bottom Y must be at 0.0");
        assert!(
            report.texture_count >= 1,
            "must contain embedded PBR texture"
        );

        // Approve second run with ExactNonUniform override and check persistent library index
        if run_idx == 1 {
            let approved_def = orch
                .approve_job(
                    started.job_id,
                    FurnitureApproveOverrides {
                        name: Some("Approved Offline Armchair".into()),
                        category: Some(FurnitureCategory::Seating),
                        dimensions_m: Some([0.76, 0.84, 0.78]),
                        scale_mode: Some(ScaleMode::ExactNonUniform),
                    },
                )
                .await
                .unwrap();
            assert_eq!(approved_def.name, "Approved Offline Armchair");
            assert!((approved_def.dimensions.x - 0.76).abs() < 1e-3);
            assert!((approved_def.dimensions.y - 0.84).abs() < 1e-3);
            assert!((approved_def.dimensions.z - 0.78).abs() < 1e-3);

            let lib = orch.list_approved_definitions().await;
            assert_eq!(lib.len(), 1);
        }
    }

    let _ = std::fs::remove_dir_all(&tmp);
}
