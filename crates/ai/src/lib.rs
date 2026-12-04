//! AI integration boundary — traits, mock, optional OpenAI (server only).
//!
//! Secrets must never reach WASM; providers run on the backend.

mod disabled;
mod error;
mod jobs;
mod mock;
mod prompts;
mod provider;
mod types;
mod validate;

#[cfg(feature = "openai")]
mod openai;

pub use disabled::DisabledAiProvider;
pub use error::AiError;
pub use jobs::JobStore;
pub use mock::MockAiProvider;
pub use provider::AiProvider;
pub use types::*;
pub use validate::{
    MAX_UPLOAD_BYTES, draft_to_definition, parse_floor_plan_json, parse_furniture_json,
    proposal_to_rooms, result_to_definition, sw_corner_to_center, synthesize_geometry_from_rooms,
    validate_image_meta,
};

#[cfg(feature = "openai")]
pub use openai::{OpenAiConfig, OpenAiProvider};

use std::sync::Arc;

/// Build the active provider:
/// - `AI_PROVIDER=mock` → mock
/// - `AI_PROVIDER=disabled` → disabled
/// - else if `OPENAI_API_KEY` set (and openai feature) → OpenAI
/// - else → mock (dev-friendly; never claims to be OpenAI)
pub fn build_provider_from_env() -> Arc<dyn AiProvider> {
    let mode = std::env::var("AI_PROVIDER")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();

    match mode.as_str() {
        "disabled" | "off" | "none" => {
            return Arc::new(DisabledAiProvider::new(
                "AI_PROVIDER=disabled — AI routes return clear errors; manual editing still works",
            ));
        }
        "mock" => return Arc::new(MockAiProvider),
        _ => {}
    }

    #[cfg(feature = "openai")]
    {
        if let Some(cfg) = OpenAiConfig::from_env() {
            match OpenAiProvider::new(cfg) {
                Ok(p) => return Arc::new(p),
                Err(err) => {
                    eprintln!("openai provider init failed, falling back to mock: {err}");
                    return Arc::new(MockAiProvider);
                }
            }
        }
    }

    Arc::new(MockAiProvider)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mock_floor_plan_job() {
        let provider: Arc<dyn AiProvider> = Arc::new(MockAiProvider);
        let jobs = JobStore::new();
        let image = ImageInput {
            bytes: vec![1, 2, 3, 4],
            mime: "image/png".into(),
            filename: "plan.png".into(),
        };
        let job_id = jobs
            .start_floor_plan_analyze(provider, uuid::Uuid::new_v4(), image)
            .await;
        let proposal = jobs
            .wait_floor_plan(job_id, std::time::Duration::from_secs(2))
            .await
            .unwrap();
        assert_eq!(proposal.source, AnalysisSource::Mock);
        assert!(!proposal.rooms.is_empty());
        let rooms = proposal_to_rooms(domain::ProjectId::new(), &proposal).unwrap();
        assert_eq!(rooms.len(), proposal.rooms.len());
    }

    #[tokio::test]
    async fn mock_furniture_to_definition() {
        let provider = MockAiProvider;
        let image = ImageInput {
            bytes: vec![9, 9, 9],
            mime: "image/jpeg".into(),
            filename: "chair.jpg".into(),
        };
        let result = provider.analyze_furniture(&image).await.unwrap();
        assert_eq!(result.source, AnalysisSource::Mock);
        let def = result_to_definition(&result).unwrap();
        assert!(!def.id.is_empty());
        assert!(def.dimensions.x > 0.0);
    }
}
