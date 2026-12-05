//! SSRF-aware HTTP fetch with timeouts and size limits.

use crate::error::ProductError;
use crate::ssrf::{self, MAX_REDIRECTS, parse_public_url, resolve_and_validate_host, validate_url};
use reqwest::redirect::Policy;
use std::time::Duration;
use tracing::info;
use url::Url;

pub const DEFAULT_TIMEOUT_SECS: u64 = 15;
pub const MAX_BODY_BYTES: u64 = 2 * 1024 * 1024; // 2 MiB

#[derive(Clone)]
pub struct FetchConfig {
    pub timeout: Duration,
    pub max_bytes: u64,
    pub user_agent: String,
}

impl Default for FetchConfig {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(
                std::env::var("PRODUCT_FETCH_TIMEOUT_SECS")
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(DEFAULT_TIMEOUT_SECS),
            ),
            max_bytes: std::env::var("PRODUCT_FETCH_MAX_BYTES")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(MAX_BODY_BYTES),
            user_agent: "InteriorDesignerBot/0.1 (+https://localhost; product-import; respectful)"
                .into(),
        }
    }
}

pub struct FetchedPage {
    pub final_url: String,
    pub content_type: String,
    pub body: String,
}

pub async fn fetch_product_html(
    raw_url: &str,
    config: &FetchConfig,
) -> Result<FetchedPage, ProductError> {
    let url = parse_public_url(raw_url)?;
    resolve_and_validate_host(&url).await?;

    let client = reqwest::Client::builder()
        .timeout(config.timeout)
        .connect_timeout(Duration::from_secs(10))
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() >= MAX_REDIRECTS {
                return attempt.error(ProductError::Blocked("too many redirects".into()));
            }
            match validate_url(attempt.url()) {
                Ok(()) => attempt.follow(),
                Err(err) => attempt.error(err),
            }
        }))
        .user_agent(&config.user_agent)
        .build()
        .map_err(|e| ProductError::Fetch(e.to_string()))?;

    info!(url = %url, "fetching product page");

    let response = client
        .get(url.clone())
        .header("Accept", "text/html,application/xhtml+xml;q=0.9,*/*;q=0.1")
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                ProductError::Timeout(e.to_string())
            } else {
                ProductError::Fetch(e.to_string())
            }
        })?;

    // Re-check final URL after redirects
    let final_url = response.url().clone();
    validate_url(&final_url)?;
    // Best-effort DNS re-check on final host
    let _ = resolve_and_validate_host(&final_url).await;

    let status = response.status();
    if !status.is_success() {
        let host = final_url.host_str().unwrap_or("shop");
        let datadome = response
            .headers()
            .get("x-datadome-cid")
            .is_some()
            || response
                .headers()
                .get_all(reqwest::header::SET_COOKIE)
                .iter()
                .any(|v| {
                    v.to_str()
                        .map(|s| s.to_ascii_lowercase().contains("datadome"))
                        .unwrap_or(false)
                });
        let msg = match status.as_u16() {
            401 | 403 if datadome => format!(
                "{host} blocked automated access (bot protection / DataDome). \
                 Paste name, brand and dimensions manually, or upload a product photo instead."
            ),
            401 | 403 => format!(
                "{host} refused the request (HTTP {status}). \
                 Many shops block server-side import — fill manual fields or upload a photo."
            ),
            429 => format!(
                "{host} rate-limited the request (HTTP 429). Wait a moment and try again, \
                 or fill manual fields."
            ),
            _ => format!("HTTP {status} from {host}"),
        };
        return Err(ProductError::Fetch(msg));
    }

    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("text/html")
        .to_string();

    if !(content_type.contains("text/html")
        || content_type.contains("application/xhtml")
        || content_type.contains("text/plain")
        || content_type.contains("application/json"))
    {
        return Err(ProductError::UnsupportedContent(content_type));
    }

    if let Some(len) = response.content_length() {
        if len > config.max_bytes {
            return Err(ProductError::TooLarge(config.max_bytes));
        }
    }

    let bytes = response
        .bytes()
        .await
        .map_err(|e| ProductError::Fetch(e.to_string()))?;
    if bytes.len() as u64 > config.max_bytes {
        return Err(ProductError::TooLarge(config.max_bytes));
    }

    let body = String::from_utf8_lossy(&bytes).into_owned();
    Ok(FetchedPage {
        final_url: final_url.to_string(),
        content_type,
        body,
    })
}

/// Validate redirect target used by custom policy (sync).
#[allow(dead_code)]
pub fn validate_redirect_url(url: &Url) -> Result<(), ProductError> {
    ssrf::validate_url(url)
}
