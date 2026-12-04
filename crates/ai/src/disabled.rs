//! Provider used when AI is explicitly off (still allows manual workflows).

use crate::error::AiError;
use crate::provider::AiProvider;
use crate::types::{AiServiceInfo, FloorPlanProposal, FurnitureAnalysisResult, ImageInput};
use crate::validate::MAX_UPLOAD_BYTES;
use async_trait::async_trait;

pub struct DisabledAiProvider {
    pub reason: String,
}

impl DisabledAiProvider {
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

#[async_trait]
impl AiProvider for DisabledAiProvider {
    fn name(&self) -> &'static str {
        "disabled"
    }

    fn is_enabled(&self) -> bool {
        false
    }

    fn info(&self) -> AiServiceInfo {
        AiServiceInfo {
            enabled: false,
            provider: "disabled".into(),
            openai_configured: false,
            mock_fallback: false,
            max_upload_bytes: MAX_UPLOAD_BYTES,
            notes: self.reason.clone(),
        }
    }

    async fn analyze_floor_plan(&self, _image: &ImageInput) -> Result<FloorPlanProposal, AiError> {
        Err(AiError::Disabled(self.reason.clone()))
    }

    async fn analyze_furniture(
        &self,
        _image: &ImageInput,
    ) -> Result<FurnitureAnalysisResult, AiError> {
        Err(AiError::Disabled(self.reason.clone()))
    }
}
