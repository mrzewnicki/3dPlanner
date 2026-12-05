//! Product URL import: SSRF-safe fetch + Schema.org / Open Graph extraction.
//!
//! Server-side only. Does not bypass CAPTCHA, auth, or paywalls.

mod convert;
mod error;
mod fetch;
mod parse;
mod ssrf;
mod types;

pub use convert::{product_to_definition, product_to_definition_lenient};
pub use error::ProductError;
pub use fetch::{FetchConfig, FetchedPage, MAX_BODY_BYTES, fetch_product_html};
pub use parse::{extract_from_html, parse_triple_measure};
pub use ssrf::{MAX_REDIRECTS, parse_public_url, resolve_and_validate_host, validate_url};
pub use types::{ExtractionSource, ProductInfo};

use furniture::FurnitureDefinition;
use tracing::info;

/// Fetch a product page and extract structured info (JSON-LD → OG → HTML hints).
pub async fn extract_product_from_url(
    raw_url: &str,
    config: &FetchConfig,
) -> Result<ProductInfo, ProductError> {
    let page = fetch_product_html(raw_url, config).await?;
    let mut info = extract_from_html(&page.body, &page.final_url);
    // Prefer the canonical requested URL for storage if https
    if raw_url.trim().starts_with("https://") {
        info.url = raw_url.trim().to_string();
    }
    info!(
        url = %info.url,
        sources = ?info.sources,
        needs_manual = info.needs_manual,
        "product extraction finished"
    );
    Ok(info)
}

/// Extract + convert to a placeable furniture definition (lenient for UI review).
pub async fn furniture_from_url(
    raw_url: &str,
    config: &FetchConfig,
) -> Result<(ProductInfo, FurnitureDefinition), ProductError> {
    let info = extract_product_from_url(raw_url, config).await?;
    let def = product_to_definition_lenient(&info);
    Ok((info, def))
}

/// Offline helper for tests / fixtures (no network).
pub fn furniture_from_html_fixture(
    html: &str,
    page_url: &str,
) -> (ProductInfo, FurnitureDefinition) {
    let info = extract_from_html(html, page_url);
    let def = product_to_definition_lenient(&info);
    (info, def)
}
