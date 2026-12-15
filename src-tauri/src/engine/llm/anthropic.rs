use std::time::Duration;

use log::{debug, warn};
use serde::{Deserialize, Serialize};

use super::LlmConfig;

/// The model-list URL for an Anthropic base URL. The base may end in `/v1` or
/// not; both give the same URL.
pub fn models_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/v1") {
        format!("{base}/models")
    } else {
        format!("{base}/v1/models")
    }
}

/// Check that the key is accepted. Lists the models with the key, which the
/// API answers only for a valid key. 2xx is ok. Any other status is an error
/// that carries the status, so a 401 or 403 maps to the refused-key message
/// in `llm::lane_error`. The key is never logged.
pub async fn probe_key(client: &reqwest::Client, config: &LlmConfig) -> Result<(), String> {
    let url = models_url(&config.base_url);
    let response = client
        .get(&url)
        .header("x-api-key", &config.api_key)
        .header("anthropic-version", "2023-06-01")
        .timeout(Duration::from_secs(config.request_timeout_secs))
        .send()
        .await
        .map_err(|e| format!("Could not reach {url}: {e}"))?;
    let status = response.status();
    if status.is_success() {
        return Ok(());
    }
    let body = response.text().await.unwrap_or_default();
    Err(format!("API error ({}): {}", status, body))
}

#[cfg(test)]
mod tests {
    use super::{models_url, split_blocks, ApiResponse};

    #[test]
    fn thinking_blocks_never_join_the_answer() {
        let body = r#"{"model":"served-y","stop_reason":"end_turn","content":[
            {"type":"thinking","thinking":"weigh it","signature":"x"},
            {"type":"redacted_thinking","data":"zzz"},
            {"type":"text","text":"She nods."}]}"#;
        let r: ApiResponse = serde_json::from_str(body).unwrap();
        assert_eq!(r.model.as_deref(), Some("served-y"));
        assert_eq!(split_blocks(r.content), ("She nods.".to_string(), Some("weigh it".to_string())));
        let plain: ApiResponse = serde_json::from_str(r#"{"content":[{"type":"text","text":"Hi"}]}"#).unwrap();
        assert_eq!(split_blocks(plain.content), ("Hi".to_string(), None));
    }

    #[test]
    fn models_url_is_the_same_with_or_without_v1() {
        assert_eq!(models_url("https://anthropic.test/v1"), "https://anthropic.test/v1/models");
        assert_eq!(models_url("https://anthropic.test/v1/"), "https://anthropic.test/v1/models");
        assert_eq!(models_url("https://anthropic.test"), "https://anthropic.test/v1/models");
        assert_eq!(models_url(" https://anthropic.test/ "), "https://anthropic.test/v1/models");
        assert_eq!(models_url("https://proxy.test/gateway/v1"), "https://proxy.test/gateway/v1/models");
    }
}


#[derive(Serialize)]
struct ApiRequest {
    model: String,
    max_tokens: u32,
    system: String,
    messages: Vec<ApiMessage>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct ApiMessage {
    pub role: String,
    pub content: String,
}

#[derive(Deserialize)]
struct ApiResponse {
    content: Vec<ContentBlock>,
    #[serde(default)]
    usage: Option<UsageBody>,
    #[serde(default)]
    stop_reason: Option<String>,
    /// The model that served the reply (D-126).
    #[serde(default)]
    model: Option<String>,
}

#[derive(Deserialize)]
struct UsageBody {
    #[serde(default)]
    input_tokens: Option<u64>,
    #[serde(default)]
    output_tokens: Option<u64>,
    #[serde(default)]
    cache_read_input_tokens: Option<u64>,
    #[serde(default)]
    cache_creation_input_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct ContentBlock {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    text: Option<String>,
    /// A thinking block's text, as the provider returned it.
    #[serde(default)]
    thinking: Option<String>,
}

/// (answer, reasoning) from a Messages API body's content blocks. Thinking
/// blocks never join the answer.
fn split_blocks(blocks: Vec<ContentBlock>) -> (String, Option<String>) {
    let mut text = String::new();
    let mut thinking = String::new();
    for b in blocks {
        match b.kind.as_deref() {
            Some("thinking") => {
                if let Some(t) = b.thinking {
                    if !thinking.is_empty() {
                        thinking.push_str("\n\n");
                    }
                    thinking.push_str(&t);
                }
            }
            Some("redacted_thinking") => {}
            _ => {
                if let Some(t) = b.text {
                    text.push_str(&t);
                }
            }
        }
    }
    (text, (!thinking.trim().is_empty()).then_some(thinking))
}

/// Call the Anthropic Messages API with a system prompt and message history.
/// Also reports whether the reply hit max_tokens.
pub async fn call_full(
    client: &reqwest::Client,
    config: &LlmConfig,
    system: &str,
    messages: Vec<ApiMessage>,
) -> Result<super::Completion, String> {
    if config.model.trim().is_empty() {
        return Err("No model set for the Anthropic lane. Set KYMA_LLM_CHAT_MODEL in .env and restart.".into());
    }
    let url = format!("{}/messages", config.base_url.trim_end_matches('/'));
    let request = ApiRequest {
        model: config.model.clone(),
        max_tokens: config.max_tokens,
        system: system.to_string(),
        messages,
    };

    debug!("[anthropic] POST {} model={} system_prompt_len={} messages={}", url, config.model, system.len(), request.messages.len());

    let response = client
        .post(&url)
        .header("x-api-key", &config.api_key)
        .header("anthropic-version", "2023-06-01")
        .header("content-type", "application/json")
        .json(&request)
        .send()
        .await
        .map_err(|e| format!("API request failed: {}", e))?;

    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|e| format!("Failed to read response: {}", e))?;

    if !status.is_success() {
        warn!("[anthropic] API error status={} body={}", status, body);
        return Err(format!("API error ({}): {}", status, body));
    }

    debug!("[anthropic] response status={} body_len={}", status, body.len());

    let api_response: ApiResponse =
        serde_json::from_str(&body).map_err(|e| format!("Failed to parse response: {}", e))?;

    let truncated = api_response.stop_reason.as_deref() == Some("max_tokens");
    let (text, reasoning) = split_blocks(api_response.content);

    debug!("[anthropic] extracted text: {} chars truncated={}", text.len(), truncated);

    Ok(super::Completion {
        text,
        truncated,
        reasoning_source: reasoning.as_ref().map(|_| "anthropic"),
        reasoning,
        finish_reason: api_response.stop_reason,
        // The prompt counts what was read from the cache too, as OpenAI's does.
        usage: api_response.usage.map(|u| super::trace::Usage {
            prompt_tokens: u.input_tokens.map(|n| n + u.cache_read_input_tokens.unwrap_or(0) + u.cache_creation_input_tokens.unwrap_or(0)),
            completion_tokens: u.output_tokens,
            reasoning_tokens: None,
            cached_tokens: u.cache_read_input_tokens,
        }),
        voice: super::ServedBy {
            served_model: api_response.model.filter(|m| !m.trim().is_empty()),
            requested_model: config.model.clone(),
            ..Default::default()
        },
    })
}
