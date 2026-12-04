use thiserror::Error;

#[derive(Debug, Error)]
pub enum AiError {
    #[error("AI provider disabled: {0}")]
    Disabled(String),
    #[error("provider unavailable: {0}")]
    Unavailable(String),
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    #[error("validation failed: {0}")]
    Validation(String),
    #[error("provider error: {0}")]
    Provider(String),
    #[error("timeout: {0}")]
    Timeout(String),
    #[error("unsupported media: {0}")]
    UnsupportedMedia(String),
    #[error("job not found: {0}")]
    JobNotFound(String),
}
