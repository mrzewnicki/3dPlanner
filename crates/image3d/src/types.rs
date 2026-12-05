//! Core data types for local AI Image-to-3D generation, hardware diagnostics, and model readiness.

use chrono::{DateTime, Utc};
use furniture::{FurnitureCategory, FurnitureDefinition};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use uuid::Uuid;

pub type Image3dJobId = Uuid;

/// Supported local Image-to-3D reconstruction models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    /// Primary target: Stability AI Stable Fast 3D (`stabilityai/stable-fast-3d`).
    #[default]
    Sf3d,
    /// Secondary fallback: VAST-AI / Stability AI TripoSR (`stabilityai/TripoSR`, MIT).
    Triposr,
}

impl ModelKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Sf3d => "sf3d",
            Self::Triposr => "triposr",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Sf3d => "Stable Fast 3D (Primary)",
            Self::Triposr => "TripoSR (MIT Fallback)",
        }
    }

    pub fn folder_name(self) -> &'static str {
        match self {
            Self::Sf3d => "stable-fast-3d",
            Self::Triposr => "triposr",
        }
    }
}

/// GPU compute backend detected on the host machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GpuBackendKind {
    Cuda,
    Directml,
    #[default]
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuAdapterInfo {
    pub name: String,
    pub vendor: String,
    pub vram_total_mb: u64,
    pub vram_free_mb: u64,
    pub driver_version: Option<String>,
    pub backend: GpuBackendKind,
    pub is_discrete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardwareReport {
    pub os: String,
    pub arch: String,
    pub system_ram_mb: u64,
    pub adapters: Vec<GpuAdapterInfo>,
    pub selected_adapter: Option<GpuAdapterInfo>,
    pub preferred_backend: GpuBackendKind,
    pub compatible: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelFileSpec {
    pub filename: String,
    pub required: bool,
    #[serde(default)]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelManifest {
    pub model_key: String,
    pub display_name: String,
    pub repo_id: String,
    pub revision: String,
    #[serde(default)]
    pub code_commit: Option<String>,
    pub license: String,
    pub gated: bool,
    pub min_vram_mb: u64,
    pub files: Vec<ModelFileSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelReadiness {
    pub model_key: String,
    pub display_name: String,
    pub repo_id: String,
    pub revision: String,
    pub license: String,
    pub gated: bool,
    pub min_vram_mb: u64,
    pub installed: bool,
    pub checksum_verified: bool,
    pub missing_files: Vec<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubsystemStatus {
    pub runtime_available: bool,
    pub python_executable: Option<String>,
    pub python_version: Option<String>,
    pub worker_alive: bool,
    pub hardware: HardwareReport,
    pub u2net_ready: bool,
    pub models: Vec<ModelReadiness>,
    pub recommended_provider: Option<ModelKind>,
    pub ready: bool,
    pub setup_instructions: Option<String>,
}

/// Provenance and reliability of target furniture dimensions (meters).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DimensionStatus {
    /// Extracted from structured product specification (JSON-LD / product table).
    VerifiedProduct,
    /// Explicitly entered or confirmed by the user.
    UserProvided,
    /// Estimated heuristically from category defaults.
    Estimated,
    #[default]
    Unknown,
}

/// How raw generated mesh bounds are scaled to target meters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScaleMode {
    /// Uniform scale preserving AI proportions (default: matches target height if given, else largest axis).
    #[default]
    UniformFit,
    /// Non-uniform independent X/Y/Z scale to match exact W x H x D box.
    ExactNonUniform,
    /// Keep raw normalized mesh dimensions without rescaling.
    NativeRaw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RemeshOption {
    #[default]
    None,
    Triangle,
    Quad,
}

impl RemeshOption {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Triangle => "triangle",
            Self::Quad => "quad",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GenerationSettings {
    #[serde(default)]
    pub provider: ModelKind,
    #[serde(default = "default_fg_ratio")]
    pub foreground_ratio: f32,
    #[serde(default = "default_texture_res")]
    pub texture_resolution: u32,
    #[serde(default = "default_mc_res")]
    pub mc_resolution: u32,
    #[serde(default)]
    pub remesh_option: RemeshOption,
    #[serde(default)]
    pub target_face_count: Option<u32>,
    #[serde(default = "default_true")]
    pub remove_background: bool,
    #[serde(default)]
    pub scale_mode: ScaleMode,
}

fn default_fg_ratio() -> f32 {
    0.85
}

fn default_texture_res() -> u32 {
    1024
}

fn default_mc_res() -> u32 {
    256
}

fn default_true() -> bool {
    true
}

impl Default for GenerationSettings {
    fn default() -> Self {
        Self {
            provider: ModelKind::Sf3d,
            foreground_ratio: 0.85,
            texture_resolution: 1024,
            mc_resolution: 256,
            remesh_option: RemeshOption::None,
            target_face_count: None,
            remove_background: true,
            scale_mode: ScaleMode::UniformFit,
        }
    }
}

/// Explicit job lifecycle stages per architectural specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Image3dJobStage {
    Pending,
    PreparingInput,
    CheckingHardware,
    LoadingModel,
    Generating,
    Exporting,
    Validating,
    Optimizing,
    Completed,
    Failed,
    Cancelled,
}

impl Image3dJobStage {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgressUpdate {
    pub stage: Image3dJobStage,
    pub progress: f32,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct ProviderGenerationRequest {
    pub job_id: Image3dJobId,
    pub provider: ModelKind,
    pub input_image_path: PathBuf,
    pub preprocessed_image_path: PathBuf,
    pub output_glb_path: PathBuf,
    pub settings: GenerationSettings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderGenerationOutput {
    pub provider: ModelKind,
    pub model_id: String,
    pub model_revision: String,
    pub code_commit: Option<String>,
    pub output_glb_path: PathBuf,
    pub preprocessed_image_path: Option<PathBuf>,
    pub vertex_count: u32,
    pub triangle_count: u32,
    pub texture_resolution: u32,
    pub timings_ms: BTreeMap<String, f64>,
}

/// Complete audit & provenance metadata persisted in `furniture-assets/{asset_id}/metadata.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneratedAssetMetadata {
    pub asset_id: String,
    pub created_at: DateTime<Utc>,
    pub name: String,
    pub category: FurnitureCategory,
    pub provider: ModelKind,
    pub model_id: String,
    pub model_revision: String,
    pub code_commit: Option<String>,
    pub gpu_backend: GpuBackendKind,
    pub gpu_name: String,
    pub settings: GenerationSettings,
    pub dimension_status: DimensionStatus,
    /// Raw reconstructed bounding dimensions before scaling (`[w, h, d]`).
    pub natural_bounds_m: [f32; 3],
    /// Final normalized bounding dimensions in meters (`[w, h, d]`).
    pub final_dimensions_m: [f32; 3],
    /// Optional target dimensions requested (`[w, h, d]`).
    pub target_dimensions_m: Option<[f32; 3]>,
    /// Max relative axis deviation (`0.0..1.0+`) when uniform scaling was applied against target WxHxD.
    pub proportion_deviation: Option<f32>,
    pub vertex_count: u32,
    pub triangle_count: u32,
    pub original_glb_key: String,
    pub original_glb_sha256: String,
    pub optimized_glb_key: String,
    pub optimized_glb_sha256: String,
    pub source_image_key: String,
    pub preprocessed_image_key: String,
    pub thumbnail_key: String,
    pub product_url: Option<String>,
    pub brand: Option<String>,
    pub description: Option<String>,
    pub approved_to_library: bool,
    pub timings_ms: BTreeMap<String, f64>,
}

/// Optional user overrides applied when approving a generated 3D preview into the persistent library.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FurnitureApproveOverrides {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub category: Option<FurnitureCategory>,
    #[serde(default)]
    pub dimensions_m: Option<[f32; 3]>,
    #[serde(default)]
    pub scale_mode: Option<ScaleMode>,
}

/// Status payload returned when polling `/api/image3d/jobs/{id}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Image3dJobStatus {
    pub job_id: Image3dJobId,
    pub stage: Image3dJobStage,
    pub progress: f32,
    pub message: String,
    pub provider: ModelKind,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_metadata: Option<GeneratedAssetMetadata>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_definition: Option<FurnitureDefinition>,
}
