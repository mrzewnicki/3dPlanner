//! Actionable error types for the local AI Image-to-3D subsystem.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum Image3dError {
    #[error("local AI Python runtime not found or invalid: {0}")]
    RuntimeUnavailable(String),

    #[error("unsupported GPU hardware for local 3D generation: {0}")]
    HardwareUnsupported(String),

    #[error(
        "insufficient GPU memory: required {required_mb} MB (including safety margin), detected {available_mb} MB on {gpu_name}"
    )]
    InsufficientVram {
        gpu_name: String,
        required_mb: u64,
        available_mb: u64,
    },

    #[error("model weights not installed for `{model}`: {details}")]
    ModelMissing { model: String, details: String },

    #[error(
        "gated model `{model}` requires Hugging Face authorization or an offline bundle: {details}"
    )]
    GatedModelUnauthorized { model: String, details: String },

    #[error("model file checksum mismatch for `{file}`: expected {expected}, actual {actual}")]
    ChecksumMismatch {
        file: String,
        expected: String,
        actual: String,
    },

    #[error("invalid input image: {0}")]
    InvalidImage(String),

    #[error("generated or imported GLB failed validation: {0}")]
    InvalidGlb(String),

    #[error("worker protocol error: {0}")]
    WorkerProtocol(String),

    #[error("worker subprocess crashed or exited unexpectedly: {0}")]
    WorkerCrashed(String),

    #[error("local 3D generation timed out after {0}s")]
    Timeout(u64),

    #[error("generation job {0} was cancelled")]
    Cancelled(String),

    #[error("generation job not found: {0}")]
    JobNotFound(String),

    #[error("storage error: {0}")]
    Storage(String),
}

impl Image3dError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::RuntimeUnavailable(_) => "runtime_unavailable",
            Self::HardwareUnsupported(_) => "hardware_unsupported",
            Self::InsufficientVram { .. } => "insufficient_vram",
            Self::ModelMissing { .. } => "model_missing",
            Self::GatedModelUnauthorized { .. } => "gated_model_unauthorized",
            Self::ChecksumMismatch { .. } => "checksum_mismatch",
            Self::InvalidImage(_) => "invalid_image",
            Self::InvalidGlb(_) => "invalid_glb",
            Self::WorkerProtocol(_) => "worker_protocol",
            Self::WorkerCrashed(_) => "worker_crashed",
            Self::Timeout(_) => "worker_timeout",
            Self::Cancelled(_) => "job_cancelled",
            Self::JobNotFound(_) => "job_not_found",
            Self::Storage(_) => "storage_error",
        }
    }
}

impl From<storage::StorageError> for Image3dError {
    fn from(value: storage::StorageError) -> Self {
        Self::Storage(value.to_string())
    }
}
