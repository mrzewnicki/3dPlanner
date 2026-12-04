//! Extracted product information (pre-domain validation).

use furniture::FurnitureCategory;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractionSource {
    JsonLd,
    OpenGraph,
    HtmlHints,
    AiAssisted,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductInfo {
    pub url: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub brand: Option<String>,
    #[serde(default)]
    pub image_urls: Vec<String>,
    /// Raw material text from the page (not yet MaterialSpec).
    #[serde(default)]
    pub materials_text: Option<String>,
    #[serde(default)]
    pub category_hint: Option<String>,
    #[serde(default)]
    pub category: Option<FurnitureCategory>,
    /// Parsed dimensions in meters when available (W, H, D).
    #[serde(default)]
    pub width_m: Option<f32>,
    #[serde(default)]
    pub height_m: Option<f32>,
    #[serde(default)]
    pub depth_m: Option<f32>,
    /// Unparsed dimension strings found on the page.
    #[serde(default)]
    pub dimension_raw: Vec<String>,
    pub sources: Vec<ExtractionSource>,
    #[serde(default)]
    pub warnings: Vec<String>,
    /// True when name or dimensions still need manual completion.
    pub needs_manual: bool,
}

impl ProductInfo {
    pub fn empty(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            name: None,
            description: None,
            brand: None,
            image_urls: Vec::new(),
            materials_text: None,
            category_hint: None,
            category: None,
            width_m: None,
            height_m: None,
            depth_m: None,
            dimension_raw: Vec::new(),
            sources: Vec::new(),
            warnings: Vec::new(),
            needs_manual: true,
        }
    }

    pub fn refresh_needs_manual(&mut self) {
        self.needs_manual = self
            .name
            .as_ref()
            .map(|s| s.trim().is_empty())
            .unwrap_or(true)
            || self.width_m.is_none()
            || self.height_m.is_none()
            || self.depth_m.is_none();
    }
}
