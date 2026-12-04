use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProductError {
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    #[error("blocked URL (SSRF protection): {0}")]
    Blocked(String),
    #[error("fetch failed: {0}")]
    Fetch(String),
    #[error("response too large (max {0} bytes)")]
    TooLarge(u64),
    #[error("timeout: {0}")]
    Timeout(String),
    #[error("unsupported content type: {0}")]
    UnsupportedContent(String),
    #[error("extraction incomplete: {0}")]
    Incomplete(String),
    #[error("parse error: {0}")]
    Parse(String),
}
