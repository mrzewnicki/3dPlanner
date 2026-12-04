//! Async AI provider trait (server-side).

use crate::error::AiError;
use crate::types::{
    AiServiceInfo, FloorPlanProposal, FurnitureAnalysisResult, ImageInput, TokenUsage,
};
use async_trait::async_trait;

#[async_trait]
pub trait AiProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn is_enabled(&self) -> bool;
    fn info(&self) -> AiServiceInfo;

    /// Vision → structured floor-plan proposal (validated JSON → Rust types).
    async fn analyze_floor_plan(&self, image: &ImageInput) -> Result<FloorPlanProposal, AiError>;

    /// Vision → furniture draft → caller validates into FurnitureDefinition.
    async fn analyze_furniture(
        &self,
        image: &ImageInput,
    ) -> Result<FurnitureAnalysisResult, AiError>;

    /// Optional text-only geometry recipe assist.
    async fn suggest_geometry_recipe(
        &self,
        description: &str,
    ) -> Result<(furniture::CompositeRecipe, Option<TokenUsage>), AiError> {
        let _ = description;
        Err(AiError::Unavailable(
            "geometry suggestion not implemented for this provider".into(),
        ))
    }
}
