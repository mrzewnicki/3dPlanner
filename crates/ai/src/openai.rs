//! OpenAI vision provider (reqwest). Enabled with feature `openai`.

use crate::error::AiError;
use crate::prompts;
use crate::provider::AiProvider;
use crate::types::{
    AiServiceInfo, AnalysisSource, FloorPlanProposal, FurnitureAnalysisResult, ImageInput,
    TokenUsage,
};
use crate::validate::{
    MAX_UPLOAD_BYTES, parse_floor_plan_json, parse_furniture_json, validate_image_meta,
};
use async_trait::async_trait;
use base64::Engine;
use furniture::CompositeRecipe;
use serde::Deserialize;
use std::time::Duration;
use tracing::{info, warn};

const DEFAULT_MODEL: &str = "gpt-4o";
const DEFAULT_TIMEOUT_SECS: u64 = 90;
const MAX_RETRIES: u32 = 2;

#[derive(Clone)]
pub struct OpenAiConfig {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub timeout: Duration,
}

impl OpenAiConfig {
    pub fn from_env() -> Option<Self> {
        let api_key = std::env::var("OPENAI_API_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())?;
        let base_url =
            std::env::var("OPENAI_BASE_URL").unwrap_or_else(|_| "https://api.openai.com/v1".into());
        let model = std::env::var("OPENAI_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.into());
        let timeout_secs = std::env::var("OPENAI_TIMEOUT_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(DEFAULT_TIMEOUT_SECS);
        Some(Self {
            api_key,
            base_url: base_url.trim_end_matches('/').to_string(),
            model,
            timeout: Duration::from_secs(timeout_secs),
        })
    }
}

pub struct OpenAiProvider {
    client: reqwest::Client,
    config: OpenAiConfig,
}

impl OpenAiProvider {
    pub fn new(config: OpenAiConfig) -> Result<Self, AiError> {
        let client = reqwest::Client::builder()
            .timeout(config.timeout)
            .build()
            .map_err(|e| AiError::Provider(e.to_string()))?;
        Ok(Self { client, config })
    }

    async fn chat_vision(
        &self,
        system: &str,
        user: &str,
        image: &ImageInput,
    ) -> Result<(String, Option<TokenUsage>), AiError> {
        validate_image_meta(&image.mime, image.bytes.len() as u64, &image.filename)?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&image.bytes);
        let mime = if image.mime.is_empty() {
            guess_mime(&image.filename)
        } else {
            image.mime.clone()
        };
        let data_url = format!("data:{mime};base64,{b64}");

        let body = serde_json::json!({
            "model": self.config.model,
            "temperature": 0.2,
            "response_format": { "type": "json_object" },
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": [
                    { "type": "text", "text": user },
                    { "type": "image_url", "image_url": { "url": data_url } }
                ]}
            ]
        });

        let url = format!("{}/chat/completions", self.config.base_url);
        let mut last_err = None;
        for attempt in 0..=MAX_RETRIES {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(400 * u64::from(attempt))).await;
            }
            let resp = self
                .client
                .post(&url)
                .bearer_auth(&self.config.api_key)
                .json(&body)
                .send()
                .await;
            match resp {
                Ok(r) => {
                    let status = r.status();
                    let text = r
                        .text()
                        .await
                        .map_err(|e| AiError::Provider(e.to_string()))?;
                    if status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
                    {
                        warn!(%status, attempt, "openai retryable error");
                        last_err = Some(AiError::Provider(format!("HTTP {status}: {text}")));
                        continue;
                    }
                    if !status.is_success() {
                        return Err(AiError::Provider(format!("HTTP {status}: {text}")));
                    }
                    let parsed: ChatCompletion = serde_json::from_str(&text)
                        .map_err(|e| AiError::Provider(format!("decode: {e}; body={text}")))?;
                    let content = parsed
                        .choices
                        .first()
                        .and_then(|c| c.message.content.clone())
                        .ok_or_else(|| AiError::Provider("empty completion".into()))?;
                    let usage = parsed.usage.map(|u| TokenUsage {
                        prompt_tokens: u.prompt_tokens,
                        completion_tokens: u.completion_tokens,
                        total_tokens: u.total_tokens,
                    });
                    if let Some(ref u) = usage {
                        info!(
                            model = %self.config.model,
                            prompt_tokens = u.prompt_tokens,
                            completion_tokens = u.completion_tokens,
                            total_tokens = u.total_tokens,
                            "openai completion"
                        );
                    }
                    dump_openai_content(&content);
                    return Ok((content, usage));
                }
                Err(e) if e.is_timeout() => {
                    last_err = Some(AiError::Timeout(e.to_string()));
                }
                Err(e) => {
                    last_err = Some(AiError::Provider(e.to_string()));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| AiError::Provider("unknown openai failure".into())))
    }
}

fn guess_mime(filename: &str) -> String {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "image/png".into()
    } else {
        "image/jpeg".into()
    }
}

/// Persist last model JSON for debugging visualization / prompt iteration.
fn dump_openai_content(content: &str) {
    let dir = std::path::Path::new("debug");
    if let Err(err) = std::fs::create_dir_all(dir) {
        warn!(error = %err, "failed to create debug/ for openai dump");
        return;
    }
    let path = dir.join("openai_last_floor_plan.json");
    if let Err(err) = std::fs::write(&path, content) {
        warn!(error = %err, path = %path.display(), "failed to dump openai content");
    } else {
        info!(path = %path.display(), bytes = content.len(), "dumped openai content");
    }
}

#[derive(Debug, Deserialize)]
struct ChatCompletion {
    choices: Vec<Choice>,
    usage: Option<Usage>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    message: Message,
}

#[derive(Debug, Deserialize)]
struct Message {
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Usage {
    prompt_tokens: u32,
    completion_tokens: u32,
    total_tokens: u32,
}

#[async_trait]
impl AiProvider for OpenAiProvider {
    fn name(&self) -> &'static str {
        "openai"
    }

    fn is_enabled(&self) -> bool {
        true
    }

    fn info(&self) -> AiServiceInfo {
        AiServiceInfo {
            enabled: true,
            provider: "openai".into(),
            openai_configured: true,
            mock_fallback: false,
            max_upload_bytes: MAX_UPLOAD_BYTES,
            notes: format!("OpenAI model {}", self.config.model),
        }
    }

    async fn analyze_floor_plan(&self, image: &ImageInput) -> Result<FloorPlanProposal, AiError> {
        let (content, usage) = self
            .chat_vision(prompts::FLOOR_PLAN_SYSTEM, prompts::FLOOR_PLAN_USER, image)
            .await?;
        let mut proposal = parse_floor_plan_json(&content)?;
        proposal.source = AnalysisSource::OpenAi;
        proposal.usage = usage;
        Ok(proposal)
    }

    async fn analyze_furniture(
        &self,
        image: &ImageInput,
    ) -> Result<FurnitureAnalysisResult, AiError> {
        let (content, usage) = self
            .chat_vision(prompts::FURNITURE_SYSTEM, prompts::FURNITURE_USER, image)
            .await?;
        let draft = parse_furniture_json(&content)?;
        Ok(FurnitureAnalysisResult {
            source: AnalysisSource::OpenAi,
            draft,
            usage,
        })
    }

    async fn suggest_geometry_recipe(
        &self,
        description: &str,
    ) -> Result<(CompositeRecipe, Option<TokenUsage>), AiError> {
        let body = serde_json::json!({
            "model": self.config.model,
            "temperature": 0.1,
            "response_format": { "type": "json_object" },
            "messages": [
                { "role": "system", "content": prompts::GEOMETRY_SYSTEM },
                { "role": "user", "content": format!("{}{}", prompts::GEOMETRY_USER_PREFIX, description) }
            ]
        });
        let url = format!("{}/chat/completions", self.config.base_url);
        let resp = self
            .client
            .post(&url)
            .bearer_auth(&self.config.api_key)
            .json(&body)
            .send()
            .await
            .map_err(|e| AiError::Provider(e.to_string()))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| AiError::Provider(e.to_string()))?;
        if !status.is_success() {
            return Err(AiError::Provider(format!("HTTP {status}: {text}")));
        }
        let parsed: ChatCompletion =
            serde_json::from_str(&text).map_err(|e| AiError::Provider(e.to_string()))?;
        let content = parsed
            .choices
            .first()
            .and_then(|c| c.message.content.clone())
            .ok_or_else(|| AiError::Provider("empty completion".into()))?;
        #[derive(Deserialize)]
        struct Geom {
            recipe: CompositeRecipe,
        }
        let cleaned = crate::validate::strip_code_fence(&content);
        let geom: Geom =
            serde_json::from_str(&cleaned).map_err(|e| AiError::Validation(e.to_string()))?;
        let usage = parsed.usage.map(|u| TokenUsage {
            prompt_tokens: u.prompt_tokens,
            completion_tokens: u.completion_tokens,
            total_tokens: u.total_tokens,
        });
        Ok((geom.recipe, usage))
    }
}
