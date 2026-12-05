//! `ImageTo3DProvider` trait and concrete provider implementations:
//! - `StableFast3DProvider` (primary architecture)
//! - `TripoSRProvider` (secondary MIT fallback)
//! - `MockImageTo3DProvider` (in-memory deterministic test double)

use crate::error::Image3dError;
use crate::hardware::HardwareCapabilityService;
use crate::types::{
    GpuBackendKind, Image3dJobId, ModelKind, ProviderGenerationOutput, ProviderGenerationRequest,
    SubsystemStatus,
};
use crate::worker::{ProgressCallback, PythonWorkerSupervisor};
use async_trait::async_trait;
use std::collections::BTreeMap;
use std::sync::Arc;

#[async_trait]
pub trait ImageTo3DProvider: Send + Sync {
    fn kind(&self) -> ModelKind;

    async fn initialize(&self) -> Result<(), Image3dError>;

    async fn generate(
        &self,
        req: &ProviderGenerationRequest,
        progress_cb: Option<ProgressCallback>,
    ) -> Result<ProviderGenerationOutput, Image3dError>;

    async fn get_status(&self) -> SubsystemStatus;

    async fn cancel(&self, job_id: Image3dJobId) -> Result<bool, Image3dError>;

    async fn shutdown(&self) -> Result<(), Image3dError>;
}

/// Primary local reconstruction provider backed by Stability AI `Stable Fast 3D`.
#[derive(Clone)]
pub struct StableFast3DProvider {
    supervisor: PythonWorkerSupervisor,
    hardware: HardwareCapabilityService,
}

impl StableFast3DProvider {
    pub fn new(supervisor: PythonWorkerSupervisor, hardware: HardwareCapabilityService) -> Self {
        Self {
            supervisor,
            hardware,
        }
    }
}

#[async_trait]
impl ImageTo3DProvider for StableFast3DProvider {
    fn kind(&self) -> ModelKind {
        ModelKind::Sf3d
    }

    async fn initialize(&self) -> Result<(), Image3dError> {
        self.supervisor.ensure_initialized().await.map(|_| ())
    }

    async fn generate(
        &self,
        req: &ProviderGenerationRequest,
        progress_cb: Option<ProgressCallback>,
    ) -> Result<ProviderGenerationOutput, Image3dError> {
        let mm = &self.supervisor.config().model_manager;
        let manifest = mm.ensure_model_ready(ModelKind::Sf3d, false)?;
        let hw = self.hardware.probe_host();
        self.hardware.check_vram_budget(&hw, manifest.min_vram_mb)?;

        let mut sf3d_req = req.clone();
        sf3d_req.provider = ModelKind::Sf3d;
        self.supervisor.run_generate(&sf3d_req, progress_cb).await
    }

    async fn get_status(&self) -> SubsystemStatus {
        build_subsystem_status(&self.supervisor, &self.hardware).await
    }

    async fn cancel(&self, job_id: Image3dJobId) -> Result<bool, Image3dError> {
        Ok(self.supervisor.cancel_job(job_id).await)
    }

    async fn shutdown(&self) -> Result<(), Image3dError> {
        self.supervisor.shutdown().await
    }
}

/// Secondary MIT-licensed local provider backed by `TripoSR` (explicit fallback).
#[derive(Clone)]
pub struct TripoSRProvider {
    supervisor: PythonWorkerSupervisor,
    hardware: HardwareCapabilityService,
}

impl TripoSRProvider {
    pub fn new(supervisor: PythonWorkerSupervisor, hardware: HardwareCapabilityService) -> Self {
        Self {
            supervisor,
            hardware,
        }
    }
}

#[async_trait]
impl ImageTo3DProvider for TripoSRProvider {
    fn kind(&self) -> ModelKind {
        ModelKind::Triposr
    }

    async fn initialize(&self) -> Result<(), Image3dError> {
        self.supervisor.ensure_initialized().await.map(|_| ())
    }

    async fn generate(
        &self,
        req: &ProviderGenerationRequest,
        progress_cb: Option<ProgressCallback>,
    ) -> Result<ProviderGenerationOutput, Image3dError> {
        let mm = &self.supervisor.config().model_manager;
        let manifest = mm.ensure_model_ready(ModelKind::Triposr, false)?;
        let hw = self.hardware.probe_host();
        self.hardware.check_vram_budget(&hw, manifest.min_vram_mb)?;

        let mut tsr_req = req.clone();
        tsr_req.provider = ModelKind::Triposr;
        self.supervisor.run_generate(&tsr_req, progress_cb).await
    }

    async fn get_status(&self) -> SubsystemStatus {
        build_subsystem_status(&self.supervisor, &self.hardware).await
    }

    async fn cancel(&self, job_id: Image3dJobId) -> Result<bool, Image3dError> {
        Ok(self.supervisor.cancel_job(job_id).await)
    }

    async fn shutdown(&self) -> Result<(), Image3dError> {
        self.supervisor.shutdown().await
    }
}

pub async fn build_subsystem_status(
    supervisor: &PythonWorkerSupervisor,
    hardware: &HardwareCapabilityService,
) -> SubsystemStatus {
    let mm = &supervisor.config().model_manager;
    let runtime_available = mm.runtime_available();
    let hw = hardware.probe_host();
    let u2net_ready = mm.u2net_ready();
    let sf3d_readiness = mm.check_readiness(ModelKind::Sf3d, false);
    let triposr_readiness = mm.check_readiness(ModelKind::Triposr, false);
    let recommended = mm.recommended_provider();
    let worker_alive = supervisor.is_alive().await;

    let any_model_installed = sf3d_readiness.installed || triposr_readiness.installed;
    let ready = runtime_available && hw.compatible && u2net_ready && any_model_installed;

    let setup_instructions = if !runtime_available {
        Some(format!(
            "Local Python 3.11 runtime missing at `{}`. Run `scripts/prepare-ai-runtime.ps1` to bootstrap the self-contained AI environment.",
            mm.runtime_python.display()
        ))
    } else if !hw.compatible {
        hw.reason.clone()
    } else if !u2net_ready {
        Some(format!(
            "Foreground segmentation model missing at `{}`.",
            mm.u2net_path().display()
        ))
    } else if !any_model_installed {
        Some(
            "No 3D reconstruction weights installed yet. Install Stable Fast 3D (requires Hugging Face token after accepting the Stability AI Community License) or install TripoSR (MIT)."
                .into(),
        )
    } else if !sf3d_readiness.installed && triposr_readiness.installed {
        Some(
            "TripoSR (MIT) is ready for offline generation. To enable primary Stable Fast 3D PBR generation, supply an authorized Hugging Face token or import an offline SF3D bundle in Model Setup."
                .into(),
        )
    } else {
        None
    };

    SubsystemStatus {
        runtime_available,
        python_executable: runtime_available.then(|| mm.runtime_python.display().to_string()),
        python_version: runtime_available.then(|| "3.11.9".to_string()),
        worker_alive,
        hardware: hw,
        u2net_ready,
        models: vec![sf3d_readiness, triposr_readiness],
        recommended_provider: recommended,
        ready,
        setup_instructions,
    }
}

/// Pure-Rust deterministic mock provider for unit and HTTP tests (no Python or GPU needed).
#[derive(Clone, Default)]
pub struct MockImageTo3DProvider {
    pub glb_generator: Option<Arc<dyn Fn() -> Vec<u8> + Send + Sync>>,
}

impl MockImageTo3DProvider {
    pub fn new() -> Self {
        Self {
            glb_generator: None,
        }
    }
}

#[async_trait]
impl ImageTo3DProvider for MockImageTo3DProvider {
    fn kind(&self) -> ModelKind {
        ModelKind::Sf3d
    }

    async fn initialize(&self) -> Result<(), Image3dError> {
        Ok(())
    }

    async fn generate(
        &self,
        req: &ProviderGenerationRequest,
        progress_cb: Option<ProgressCallback>,
    ) -> Result<ProviderGenerationOutput, Image3dError> {
        if let Some(cb) = &progress_cb {
            cb(crate::types::ProgressUpdate {
                stage: crate::types::Image3dJobStage::Generating,
                progress: 0.5,
                message: "Mock generating 3D furniture mesh".into(),
            });
        }
        let glb_bytes = match &self.glb_generator {
            Some(gen_fn) => gen_fn(),
            None => build_minimal_valid_glb_bytes(),
        };
        if let Some(parent) = req.output_glb_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Image3dError::Storage(e.to_string()))?;
        }
        std::fs::write(&req.output_glb_path, &glb_bytes)
            .map_err(|e| Image3dError::Storage(e.to_string()))?;

        if let Some(parent) = req.preprocessed_image_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::copy(&req.input_image_path, &req.preprocessed_image_path);

        Ok(ProviderGenerationOutput {
            provider: req.provider,
            model_id: "mock/stable-fast-3d".into(),
            model_revision: "mock-rev".into(),
            code_commit: Some("mock-commit".into()),
            output_glb_path: req.output_glb_path.clone(),
            preprocessed_image_path: Some(req.preprocessed_image_path.clone()),
            vertex_count: 4,
            triangle_count: 4,
            texture_resolution: req.settings.texture_resolution,
            timings_ms: BTreeMap::from([("mock_ms".to_string(), 5.0)]),
        })
    }

    async fn get_status(&self) -> SubsystemStatus {
        SubsystemStatus {
            runtime_available: true,
            python_executable: Some("mock".into()),
            python_version: Some("3.11.9".into()),
            worker_alive: true,
            hardware: crate::types::HardwareReport {
                os: std::env::consts::OS.into(),
                arch: std::env::consts::ARCH.into(),
                system_ram_mb: 32768,
                adapters: vec![],
                selected_adapter: Some(crate::types::GpuAdapterInfo {
                    name: "Mock RTX 4090".into(),
                    vendor: "NVIDIA".into(),
                    vram_total_mb: 24576,
                    vram_free_mb: 22000,
                    driver_version: Some("560.00".into()),
                    backend: GpuBackendKind::Cuda,
                    is_discrete: true,
                }),
                preferred_backend: GpuBackendKind::Cuda,
                compatible: true,
                reason: None,
            },
            u2net_ready: true,
            models: vec![],
            recommended_provider: Some(ModelKind::Sf3d),
            ready: true,
            setup_instructions: None,
        }
    }

    async fn cancel(&self, _job_id: Image3dJobId) -> Result<bool, Image3dError> {
        Ok(false)
    }

    async fn shutdown(&self) -> Result<(), Image3dError> {
        Ok(())
    }
}

/// Build a self-contained binary `.glb` tetrahedron (`[-0.4..0.4] x [-0.2..0.6] x [-0.3..0.3]`)
/// with `POSITION`, `NORMAL`, `TEXCOORD_0`, and an embedded 1x1 PNG PBR baseColorTexture.
pub fn build_minimal_valid_glb_bytes() -> Vec<u8> {
    const PNG_1X1: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, b'I', b'D', b'A', b'T', 0x78, 0x9C, 0x63, 0xF8,
        0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0xC9, 0xFE, 0x92, 0xEF, 0x00, 0x00, 0x00,
        0x00, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
    ];

    let positions: [[f32; 3]; 4] = [
        [-0.4, -0.2, -0.3],
        [0.4, -0.2, -0.3],
        [0.0, -0.2, 0.3],
        [0.0, 0.6, 0.0],
    ];
    let normals: [[f32; 3]; 4] = [
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let uvs: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [0.5, 1.0], [0.5, 0.5]];
    let indices: [u16; 12] = [0, 2, 1, 0, 1, 3, 1, 2, 3, 2, 0, 3];

    let mut bin = Vec::new();
    let off_pos = bin.len();
    for p in positions {
        for c in p {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let len_pos = bin.len() - off_pos;

    let off_norm = bin.len();
    for n in normals {
        for c in n {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let len_norm = bin.len() - off_norm;

    let off_uv = bin.len();
    for u in uvs {
        for c in u {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let len_uv = bin.len() - off_uv;

    let off_idx = bin.len();
    for i in indices {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let len_idx = bin.len() - off_idx;
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }

    let off_png = bin.len();
    bin.extend_from_slice(PNG_1X1);
    let len_png = PNG_1X1.len();
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }

    let gltf_json = serde_json::json!({
        "asset": { "version": "2.0", "generator": "image3d-mock" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0, "name": "MockFurniture" }],
        "materials": [{
            "name": "MockPBR",
            "pbrMetallicRoughness": {
                "baseColorTexture": { "index": 0 },
                "metallicFactor": 0.05,
                "roughnessFactor": 0.78
            }
        }],
        "textures": [{ "source": 0 }],
        "images": [{ "bufferView": 4, "mimeType": "image/png" }],
        "meshes": [{
            "name": "Mesh",
            "primitives": [{
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
                "indices": 3,
                "material": 0
            }]
        }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": off_pos, "byteLength": len_pos, "target": 34962 },
            { "buffer": 0, "byteOffset": off_norm, "byteLength": len_norm, "target": 34962 },
            { "buffer": 0, "byteOffset": off_uv, "byteLength": len_uv, "target": 34962 },
            { "buffer": 0, "byteOffset": off_idx, "byteLength": len_idx, "target": 34963 },
            { "buffer": 0, "byteOffset": off_png, "byteLength": len_png }
        ],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": 4,
                "type": "VEC3",
                "min": [-0.4, -0.2, -0.3],
                "max": [0.4, 0.6, 0.3]
            },
            { "bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2" },
            { "bufferView": 3, "componentType": 5123, "count": 12, "type": "SCALAR" }
        ],
        "buffers": [{ "byteLength": bin.len() }]
    });

    let mut json_bytes = serde_json::to_vec(&gltf_json).expect("valid glTF JSON");
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2_u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F534A_u32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E4942_u32.to_le_bytes());
    glb.extend_from_slice(&bin);
    glb
}
