use log::{debug, warn};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use super::anthropic::ApiMessage;
use super::config::{AuthScheme, RESERVED_HEADER_NAMES};
use super::LlmConfig;

/// OpenAI-compatible chat/completions client for any OpenAI-compatible lane (vLLM, sglang, OpenAI, OpenRouter, Ollama).
/// Mirrors `llm/anthropic.rs`; the OpenAI-shape response parser lives here beside
/// `llm/parse.rs` — `parse.rs` stays provider-agnostic (it consumes the extracted
/// text from either backend). All network stays in Rust (audit doctrine: no new
/// Tauri http capabilities).
#[derive(Serialize)]
struct ChatRequest {
    model: String,
    messages: Vec<ApiMessage>,
    max_tokens: u32,
    /// Sent only when the call asks the model not to reason (`thinking_off`):
    /// vLLM, SGLang and llama.cpp pass it to the chat template, which Qwen's
    /// and similar templates read as "answer without a think block".
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_template_kwargs: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct ChatCompletionResponse {
    choices: Vec<ChatChoice>,
    /// Token counts (vLLM, SGLang, OpenAI and most others send them).
    #[serde(default)]
    usage: Option<UsageBody>,
    /// The model that served the reply, as the server names it (D-126).
    #[serde(default)]
    model: Option<String>,
}

#[derive(Deserialize, Default)]
struct UsageBody {
    #[serde(default)]
    prompt_tokens: Option<u64>,
    #[serde(default)]
    completion_tokens: Option<u64>,
    #[serde(default)]
    completion_tokens_details: Option<Details>,
    #[serde(default)]
    prompt_tokens_details: Option<Details>,
    /// Some servers put the reasoning count at the top.
    #[serde(default)]
    reasoning_tokens: Option<u64>,
}

#[derive(Deserialize, Default)]
struct Details {
    #[serde(default)]
    reasoning_tokens: Option<u64>,
    #[serde(default)]
    cached_tokens: Option<u64>,
}

impl UsageBody {
    fn counts(self) -> super::trace::Usage {
        super::trace::Usage {
            prompt_tokens: self.prompt_tokens,
            completion_tokens: self.completion_tokens,
            reasoning_tokens: self.completion_tokens_details.and_then(|d| d.reasoning_tokens).or(self.reasoning_tokens),
            cached_tokens: self.prompt_tokens_details.and_then(|d| d.cached_tokens),
        }
    }
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatMessageBody,
    /// "length" means the server stopped at max_tokens mid-reply.
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct ChatMessageBody {
    /// The answer. Only `content` feeds the provider-agnostic parsers in
    /// `llm/parse.rs`; reasoning never joins it.
    content: Option<String>,
    /// Reasoning engines' chain of thought, in its own field: vLLM's
    /// reasoning parsers send `reasoning_content`, some servers `reasoning`.
    /// Kept apart from the answer, and stored only when the setup keeps it.
    #[serde(default)]
    reasoning_content: Option<String>,
    #[serde(default)]
    reasoning: Option<String>,
}

#[derive(Deserialize)]
struct ModelsResponse {
    data: Vec<ModelEntry>,
}

#[derive(Deserialize)]
struct ModelEntry {
    id: String,
}

/// Cache for the model ids resolved from each lane's /v1/models. We never
/// hardcode a model list: the lane answers for what it serves (registry
/// or env config decides which lane is used). Re-resolves
/// on app restart, so a flipped seat picks up its new served-model name
/// without a code change.
///
/// prism N2 fix: keyed by (base_url, model). A seat switch rebinds base_url
/// via registry::apply_seat, so a cache hit can only ever return the id
/// resolved against that exact lane — seat A's resolved model can never be
/// POSTed to seat B for a stale 4xx.
static RESOLVED_MODELS: OnceLock<Mutex<HashMap<(String, String), String>>> = OnceLock::new();

/// Cache key: the lane endpoint (trailing-slash-normalized) plus the config
/// model pin — pinned calls never consult the cache, unpinned ones key by lane.
fn resolved_model_key(config: &LlmConfig) -> (String, String) {
    (
        config.base_url.trim_end_matches('/').to_string(),
        config.model.trim().to_string(),
    )
}

fn cached_resolved_model(key: &(String, String)) -> Option<String> {
    RESOLVED_MODELS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()?
        .get(key)
        .cloned()
}

fn remember_resolved_model(key: (String, String), model: String) {
    if let Ok(mut map) = RESOLVED_MODELS.get_or_init(|| Mutex::new(HashMap::new())).lock() {
        map.insert(key, model);
    }
}

/// F1 key isolation: the bearer token is taken ONLY from `GW_API_KEY` (via
/// `LlmConfig.api_key`, set from the lane's own key var). Empty key → `None` → the request is
/// sent with no Authorization header at all — the Anthropic key can never be
/// forwarded to the plaintext-HTTP lane.
pub(super) fn auth_header_token(api_key: &str) -> Option<String> {
    if api_key.is_empty() {
        None
    } else {
        Some(api_key.to_string())
    }
}

/// Header decoration shared by every OpenAI-wire request site (provider-lanes
/// d1 §2.2). Pure: takes a `reqwest::RequestBuilder` already carrying
/// method+url+body and returns it with auth + extra headers applied.
/// Unit-testable offline via `RequestBuilder::build()` (reqwest's public
/// fallback: it yields the real `reqwest::Request` to pin wire shape
/// against, no send, no fabricated API).
///
/// One `http::HeaderMap` is attached with `RequestBuilder::headers`; entries
/// go in via `insert`, whose per-name replace semantics mean a duplicated
/// name can never ride as two values - an extra header can also override a
/// base header, except the blocklist (`RESERVED_HEADER_NAMES`): an extra
/// header may never smuggle a second credential or break the JSON body;
/// auth is expressed only through `AuthScheme` + `api_key`. Blocklisted names
/// are silently skipped, warned once per name.
///
/// F1 stays intact: an empty key means no Authorization header at all for
/// either scheme. The Anthropic backend never calls this (§6.1).
fn decorate(req: reqwest::RequestBuilder, config: &LlmConfig) -> reqwest::RequestBuilder {
    let mut map = HeaderMap::new();
    if let Some(token) = auth_header_token(&config.api_key) {
        let value = match config.auth {
            AuthScheme::Bearer => format!("Bearer {token}"),
            AuthScheme::Raw => token,
        };
        match HeaderValue::from_str(&value) {
            Ok(v) => {
                map.insert(reqwest::header::AUTHORIZATION, v);
            }
            // Same lenient posture as the blocklist: never send a broken
            // header, never fail the lane.
            Err(_) => warn!("[openai] the lane key carries characters HTTP headers cannot take; sending without Authorization"),
        }
    }
    for h in &config.extra_headers {
        let lower = h.name.to_ascii_lowercase();
        if RESERVED_HEADER_NAMES.contains(&lower.as_str()) {
            warn_reserved_once(&lower);
            continue;
        }
        match HeaderName::from_bytes(h.name.as_bytes()) {
            Ok(name) => match HeaderValue::from_str(&h.value) {
                Ok(v) => {
                    map.insert(name, v);
                }
                Err(_) => warn!("[openai] extra header {:?} carries a value HTTP headers cannot take; skipped", h.name),
            },
            Err(_) => warn!("[openai] extra header {:?} is not a valid header name; skipped", h.name),
        }
    }
    req.headers(map)
}

/// The blocklist skips are silent per request; the name still deserves one
/// warning per run (§2.2: "silently skipped, warn! once per name").
fn warn_reserved_once(name: &str) {
    static WARNED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    if let Ok(mut seen) = WARNED.get_or_init(|| Mutex::new(HashSet::new())).lock() {
        if seen.insert(name.to_string()) {
            warn!("[openai] extra header {name:?} is reserved and was skipped: auth rides on the auth scheme + key, not on an extra header");
        }
    }
}

/// F2: a hung lane must error, never hang a command — both the model-list GET
/// and the chat POST carry connect + request timeouts (env-dialed at config
/// build, defaults 5s / 300s), applied via ClientBuilder: reqwest exposes
/// `connect_timeout` on the builder only, never on `RequestBuilder`.
/// R4 (review round 2): one client per (connect, request) dial, reused
/// across calls — reqwest clients pool connections and are cheap to clone.
static LANE_CLIENTS: OnceLock<Mutex<HashMap<(u64, u64), reqwest::Client>>> =
    OnceLock::new();

fn lane_client(config: &LlmConfig) -> Result<reqwest::Client, String> {
    let key = (config.connect_timeout_secs, config.request_timeout_secs);
    let map = LANE_CLIENTS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map
        .lock()
        .map_err(|e| format!("lane clients lock: {e}"))?;
    if let Some(client) = guard.get(&key) {
        return Ok(client.clone());
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(key.0))
        .timeout(Duration::from_secs(key.1))
        .build()
        .map_err(|e| format!("Failed to build lane HTTP client: {e}"))?;
    guard.insert(key, client.clone());
    Ok(client)
}

/// Error text for a non-2xx answer. 401/403 get a plain "this endpoint wants a
/// key" message (Lab rule 4: v1 assumes no auth on the LAN lanes, so a 401 is
/// worth flagging, not burying). A 403 whose body names Cloudflare gets one
/// extra sentence: for relay providers the User-Agent is the Cloudflare gate
/// (P3), so a rejected generic UA looks exactly like a refused key.
fn status_error(status: u16, body: &str) -> String {
    let body: String = body.chars().take(400).collect();
    match status {
        401 | 403 => {
            let mut msg = format!(
                "The model endpoint refused the request ({status}): it wants an API key. \
                 Set KYMA_LLM_CHAT_API_KEY in .env and restart."
            );
            if status == 403 && body.to_ascii_lowercase().contains("cloudflare") {
                msg.push_str(" If this endpoint is a relay, the relay may be rejecting Kyma's User-Agent; set one under headers.");
            }
            format!("{msg} Server said: {body}")
        }
        404 => format!("The model endpoint answered 404: check the base URL ends in /v1 and the model id is served. Server said: {body}"),
        _ => format!("API error ({status}): {body}"),
    }
}

/// Error text for a request that never got an answer.
fn send_error(url: &str, e: &reqwest::Error) -> String {
    if e.is_timeout() {
        format!("The model server at {url} took too long to answer. Raise KYMA_LLM_REQUEST_TIMEOUT_SECS if it's just slow.")
    } else if e.is_connect() {
        format!("Couldn't reach the model server at {url}. Check it's running and the address in .env is right.")
    } else {
        format!("API request failed: {e}")
    }
}

/// Split a leading `<think>…</think>` block some reasoning models put in
/// `content` instead of `reasoning_content`: (answer, reasoning).
pub(crate) fn split_think(text: &str) -> (String, Option<String>) {
    let t = text.trim_start();
    if let Some(rest) = t.strip_prefix("<think>") {
        if let Some(end) = rest.find("</think>") {
            let thought = rest[..end].trim();
            let answer = rest[end + "</think>".len()..].trim().to_string();
            return (answer, (!thought.is_empty()).then(|| thought.to_string()));
        }
    }
    (text.trim().to_string(), None)
}

/// The answer without a leading `<think>` block.
#[cfg(test)]
pub(crate) fn strip_think(text: &str) -> String {
    split_think(text).0
}

/// Served model ids from `{base_url}/models` (the Check connection probe).
pub async fn list_models(config: &LlmConfig) -> Result<Vec<String>, String> {
    let client = lane_client(config)?;
    let url = format!("{}/models", config.base_url.trim_end_matches('/'));
    // provider-lanes d1 §2.2: every OpenAI-wire request carries auth + extra
    // headers through the one `decorate` choke point.
    let req = decorate(client.get(&url), config);
    let response = req.send().await.map_err(|e| format!("Could not reach {url}: {e}"))?;
    let status = response.status();
    let body = response.text().await.map_err(|e| format!("Failed to read model list: {e}"))?;
    if !status.is_success() {
        return Err(status_error(status.as_u16(), &body));
    }
    let parsed: ModelsResponse =
        serde_json::from_str(&body).map_err(|e| format!("Failed to parse model list: {e}"))?;
    Ok(parsed.data.into_iter().map(|m| m.id).collect())
}

/// OpenAI-shape parser: extract the assistant text out of a chat/completions body.
#[cfg(test)]
fn extract_completion_text(body: &str) -> Result<String, String> {
    extract_completion(body).map(|r| r.content)
}

/// One parsed chat/completions body.
#[derive(Debug, PartialEq)]
struct Extracted {
    content: String,
    /// The server stopped at max_tokens.
    cut: bool,
    reasoning: Option<String>,
    model: Option<String>,
    finish_reason: Option<String>,
    usage: Option<super::trace::Usage>,
}

fn extract_completion(body: &str) -> Result<Extracted, String> {
    let parsed: ChatCompletionResponse =
        serde_json::from_str(body).map_err(|e| format!("Failed to parse response: {}", e))?;
    let model = parsed.model.filter(|m| !m.trim().is_empty());
    let usage = parsed.usage.map(UsageBody::counts);
    let choice = parsed
        .choices
        .into_iter()
        .next()
        .ok_or("OpenAI response contained no choices")?;
    let cut = choice.finish_reason.as_deref() == Some("length");
    let m = choice.message;
    let reasoning = m.reasoning_content.or(m.reasoning).filter(|r| !r.trim().is_empty());
    Ok(Extracted { content: m.content.unwrap_or_default(), cut, reasoning, model, finish_reason: choice.finish_reason, usage })
}

/// Resolve the served model id from `{base_url}/models` (no hardcoded model list).
async fn resolve_model(client: &reqwest::Client, config: &LlmConfig) -> Result<String, String> {
    let key = resolved_model_key(config);
    if let Some(model) = cached_resolved_model(&key) {
        return Ok(model);
    }
    let url = format!("{}/models", config.base_url.trim_end_matches('/'));
    debug!("[openai] resolving served model from {}", url);
    // provider-lanes d1 §2.2: decorated at the one choke point, like every site.
    let req = decorate(client.get(&url), config);
    let response = req.send()
        .await
        .map_err(|e| format!("Model list request failed: {}", e))?;
    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|e| format!("Failed to read model list: {}", e))?;
    if !status.is_success() {
        warn!("[openai] model list error status={} body={}", status, body);
        return Err(status_error(status.as_u16(), &body));
    }
    let parsed: ModelsResponse =
        serde_json::from_str(&body).map_err(|e| format!("Failed to parse model list: {}", e))?;
    let model = parsed
        .data
        .into_iter()
        .next()
        .map(|entry| entry.id)
        .ok_or_else(|| format!("Lane {} serves no models", url))?;
    remember_resolved_model(key, model.clone());
    debug!("[openai] resolved model {}", model);
    Ok(model)
}

/// POST system+messages to `{base_url}/chat/completions` and return the assistant text.
/// Also reports whether the reply hit max_tokens.
pub async fn call_full(
    config: &LlmConfig,
    system: &str,
    messages: Vec<ApiMessage>,
) -> Result<super::Completion, String> {
    // F2: dedicated lane client (cached per timeout dial, R4) so both the
    // model-list GET and the chat POST are timed out. R5: the dead
    // dispatcher-client parameter dropped — Anthropic keeps its own path.
    let client = lane_client(config)?;
    let model = if config.model.trim().is_empty() {
        resolve_model(&client, config).await?
    } else {
        config.model.clone()
    };

    let mut all_messages: Vec<ApiMessage> = Vec::with_capacity(messages.len() + 1);
    if !system.trim().is_empty() {
        all_messages.push(ApiMessage {
            role: "system".to_string(),
            content: system.to_string(),
        });
    }
    all_messages.extend(messages);

    let request = ChatRequest {
        model: model.clone(),
        messages: all_messages,
        max_tokens: config.max_tokens,
        chat_template_kwargs: config.thinking_off.then(|| serde_json::json!({ "enable_thinking": false })),
    };

    let url = format!("{}/chat/completions", config.base_url.trim_end_matches('/'));
    debug!(
        "[openai] POST {} model={} system_prompt_len={} messages={} max_tokens={}{}",
        url,
        model,
        system.len(),
        request.messages.len(),
        request.max_tokens,
        if config.thinking_off { " thinking=off" } else { "" }
    );

    // provider-lanes d1 §2.2: the content-type stays set exactly as before;
    // auth + extra headers ride in via the one `decorate` choke point.
    let req = decorate(
        client
            .post(&url)
            .header("content-type", "application/json")
            .json(&request),
        config,
    );

    let response = req.send().await.map_err(|e| send_error(&url, &e))?;

    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|e| format!("Failed to read response: {}", e))?;

    if !status.is_success() {
        warn!("[openai] API error status={} body={}", status, body);
        return Err(status_error(status.as_u16(), &body));
    }

    let got = extract_completion(&body)?;
    let (text, tagged) = split_think(&got.content);
    let (reasoning, reasoning_source) = match (got.reasoning, tagged) {
        (Some(r), _) => (Some(r), Some("channel")),
        (None, Some(t)) => (Some(t), Some("tags")),
        (None, None) => (None, None),
    };
    debug!(
        "[openai] extracted text: {} chars truncated={} reasoning={} chars served={:?}",
        text.len(),
        got.cut,
        reasoning.as_deref().map(str::len).unwrap_or(0),
        got.model
    );
    Ok(super::Completion {
        text,
        truncated: got.cut,
        reasoning,
        reasoning_source,
        finish_reason: got.finish_reason,
        usage: got.usage,
        voice: super::ServedBy {
            served_model: got.model,
            requested_model: model,
            resolved: config.model.trim().is_empty(),
            ..Default::default()
        },
    })
}

#[cfg(test)]
mod tests {
    use super::{
        auth_header_token, cached_resolved_model, decorate, extract_completion_text,
        remember_resolved_model, extract_completion, split_think, status_error, strip_think,
    };
    use crate::llm::config::{AuthScheme, Header};
    use crate::llm::{LlmConfig, Provider};

    /// A lane config for the decorate tests: the fields under test vary, the
    /// rest is a plain OpenAI lane.
    fn cfg(auth: AuthScheme, api_key: &str, headers: &[(&str, &str)]) -> LlmConfig {
        LlmConfig {
            api_key: api_key.to_string(),
            model: String::new(),
            max_tokens: 64,
            context_window: None,
            provider: Provider::OpenaiCompatible,
            base_url: "http://lane.test/v1".to_string(),
            connect_timeout_secs: 5,
            request_timeout_secs: 30,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth,
            extra_headers: headers
                .iter()
                .map(|(n, v)| Header { name: n.to_string(), value: v.to_string(), secret: false })
                .collect(),
        }
    }

    fn values(req: &reqwest::Request, name: &str) -> Vec<String> {
        req.headers()
            .get_all(name)
            .iter()
            .map(|v| v.to_str().unwrap_or("<bytes>").to_string())
            .collect()
    }

    // §8.3: the serialization decision is pinned at the decorate level. All
    // three request sites (`list_models`, `resolve_model`, `call_full`) route
    // their authed requests through this one function, so these assertions
    // are the call sites' wire shape (no test bypasses the choke point).
    #[test]
    fn decorate_bearer_sends_exactly_one_bearer_authorization() {
        let client = reqwest::Client::new();
        let req = decorate(client.get("http://lane.test/v1/models"), &cfg(AuthScheme::Bearer, "sk-lane", &[]))
            .build()
            .unwrap();
        assert_eq!(values(&req, "authorization"), vec!["Bearer sk-lane"]);
    }

    #[test]
    fn decorate_raw_sends_the_key_verbatim_no_scheme() {
        let client = reqwest::Client::new();
        let req = decorate(client.get("http://lane.test/v1/models"), &cfg(AuthScheme::Raw, "sesn-raw-key", &[]))
            .build()
            .unwrap();
        assert_eq!(values(&req, "authorization"), vec!["sesn-raw-key"]);
    }

    // F1 mirror: empty key ⇒ no `authorization` at all, both schemes.
    #[test]
    fn decorate_empty_key_emits_no_authorization_for_both_schemes() {
        let client = reqwest::Client::new();
        for auth in [AuthScheme::Bearer, AuthScheme::Raw] {
            let req = decorate(
                client.get("http://lane.test/v1/models"),
                &cfg(auth, "", &[("user-agent", "Kyma/1.0 (Chat)")]),
            )
                .build()
                .unwrap();
            assert!(req.headers().get("authorization").is_none(), "{auth:?} with an empty key must send no Authorization");
            assert_eq!(values(&req, "user-agent"), vec!["Kyma/1.0 (Chat)"], "extras ride on regardless");
        }
    }

    #[test]
    fn decorate_appends_extra_headers_in_list_order_and_sends_user_agent_verbatim() {
        let client = reqwest::Client::new();
        let headers = [
            ("user-agent", "Kyma/1.0 (Chat)"),
            ("x-opencode-session", "s1"),
            ("x-a", "1"),
        ];
        let req = decorate(client.get("http://lane.test/v1/models"), &cfg(AuthScheme::Raw, "k", &headers))
            .build()
            .unwrap();
        for (name, value) in headers {
            assert_eq!(values(&req, name), vec![value.to_string()]);
        }
        // Order: authorization first, then the extras in list order.
        let names: Vec<String> = req
            .headers()
            .keys()
            .map(|n| n.as_str().to_lowercase())
            .collect();
        let pos = |n: &str| names.iter().position(|x| x == n).unwrap();
        assert!(pos("authorization") < pos("user-agent"));
        assert!(pos("user-agent") < pos("x-opencode-session"));
        assert!(pos("x-opencode-session") < pos("x-a"));
    }

    #[test]
    fn decorate_skips_reserved_extra_names_and_keeps_the_base_headers() {
        let client = reqwest::Client::new();
        let extras = [
            ("authorization", "Bearer smuggled-second-credential"),
            ("content-type", "text/plain"),
            ("content-length", "99"),
            ("host", "evil.test"),
            ("user-agent", "Kyma/1.0 (Chat)"),
        ];
        let req = decorate(
            client
                .post("http://lane.test/v1/chat/completions")
                .header("content-type", "application/json")
                .json(&serde_json::json!({"model": "m"})),
            &cfg(AuthScheme::Bearer, "sk-lane", &extras),
        )
            .build()
            .unwrap();
        // Auth is expressed only through AuthScheme + api_key: one header, the real one.
        assert_eq!(values(&req, "authorization"), vec!["Bearer sk-lane"]);
        // The JSON body's content-type survives; the smuggled overrides did not.
        assert_eq!(values(&req, "content-type"), vec!["application/json"]);
        assert!(values(&req, "content-length").iter().all(|v| v != "99"));
        assert!(req.headers().get("host").is_none(), "reqwest owns host; the extra never lands");
        // Ordinary extras are unaffected by the blocklist pass.
        assert_eq!(values(&req, "user-agent"), vec!["Kyma/1.0 (Chat)"]);
    }

    #[test]
    fn decorate_skips_a_value_headers_cannot_carry_and_still_builds() {
        let client = reqwest::Client::new();
        let req = decorate(
            client.get("http://lane.test/v1/models"),
            &cfg(AuthScheme::Bearer, "k", &[("x-bad", "v\u{1}l"), ("x-ok", "fine")]),
        )
            .build()
            .unwrap();
        assert!(req.headers().get("x-bad").is_none());
        assert_eq!(values(&req, "x-ok"), vec!["fine"]);
    }

    #[test]
    fn cloudflare_403_names_the_user_agent_gate() {
        let msg = status_error(403, "Cloudflare Ray ID: 0deadbeef - error 1010");
        assert!(msg.contains("wants an API key"), "the 403 copy keeps the key wording");
        assert!(msg.to_lowercase().contains("user-agent"), "one extra sentence for the Cloudflare gate");
        assert!(msg.contains("set one under headers"));
        assert!(status_error(403, "nope").find("User-Agent").is_none(), "a plain 403 keeps today's copy");
        assert!(status_error(401, "nope").contains("wants an API key"));
    }

    #[test]
    fn usage_counts_are_kept_for_the_call_log() {
        let body = r#"{"model":"q","choices":[{"message":{"content":"ok"},"finish_reason":"stop"}],"usage":{"prompt_tokens":1200,"completion_tokens":340,"completion_tokens_details":{"reasoning_tokens":300},"prompt_tokens_details":{"cached_tokens":1024}}}"#;
        let u = extract_completion(body).unwrap().usage.unwrap();
        assert_eq!((u.prompt_tokens, u.completion_tokens, u.reasoning_tokens, u.cached_tokens), (Some(1200), Some(340), Some(300), Some(1024)));
        let bare = r#"{"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}]}"#;
        assert!(extract_completion(bare).unwrap().usage.is_none());
    }

    #[test]
    fn finish_reason_length_marks_a_cut_off_reply() {
        let cut = r#"{"choices":[{"message":{"content":"She turns to"},"finish_reason":"length"}]}"#;
        let got = extract_completion(cut).unwrap();
        assert_eq!((got.content.as_str(), got.cut), ("She turns to", true));
        let whole = r#"{"choices":[{"message":{"content":"Done."},"finish_reason":"stop"}]}"#;
        assert!(!extract_completion(whole).unwrap().cut);
        let none = r#"{"choices":[{"message":{"content":"x"}}]}"#;
        assert!(!extract_completion(none).unwrap().cut);
    }

    #[test]
    fn unauthorized_is_flagged_as_needing_a_key() {
        assert!(status_error(401, "nope").contains("wants an API key"));
        assert!(status_error(500, "boom").starts_with("API error (500)"));
    }

    #[test]
    fn think_block_is_stripped() {
        assert_eq!(strip_think("<think>hmm</think>\n\nHello."), "Hello.");
        assert_eq!(strip_think("  Hello. "), "Hello.");
    }

    #[test]
    fn reasoning_stays_out_of_the_answer() {
        let body = r#"{"id":"1","object":"chat.completion","model":"served-x","choices":[{"index":0,"message":{"role":"assistant","content":"Hello GM","reasoning_content":"pondering"},"finish_reason":"stop"}]}"#;
        assert_eq!(extract_completion_text(body).unwrap(), "Hello GM");
        let got = extract_completion(body).unwrap();
        assert_eq!(got.reasoning.as_deref(), Some("pondering"));
        assert_eq!(got.model.as_deref(), Some("served-x"));
        let other = r#"{"choices":[{"message":{"content":"Hi","reasoning":"weighing"}}]}"#;
        assert_eq!(extract_completion(other).unwrap().reasoning.as_deref(), Some("weighing"));
        assert_eq!(extract_completion(other).unwrap().model, None);
    }

    #[test]
    fn a_leading_think_block_becomes_reasoning() {
        assert_eq!(split_think("<think> plan it </think>\n\nHello."), ("Hello.".to_string(), Some("plan it".to_string())));
        assert_eq!(split_think("<think></think>Hello."), ("Hello.".to_string(), None));
        assert_eq!(split_think("She said <think> once."), ("She said <think> once.".to_string(), None), "only at the start");
    }

    #[test]
    fn missing_content_field_yields_empty_text() {
        let body = r#"{"choices":[{"message":{"role":"assistant","reasoning_content":"thinking"}}]}"#;
        assert_eq!(extract_completion_text(body).unwrap(), "");
    }

    #[test]
    fn empty_choices_is_an_error() {
        let body = r#"{"choices":[]}"#;
        assert!(extract_completion_text(body).is_err());
    }

    #[test]
    fn malformed_body_is_an_error() {
        assert!(extract_completion_text("not json").is_err());
    }

    // F1: empty key (no lane key set) produces no
    // Authorization header; a set GW_API_KEY becomes the bearer token.
    #[test]
    fn empty_key_emits_no_auth_header() {
        assert_eq!(auth_header_token(""), None);
    }

    #[test]
    fn set_key_becomes_bearer_token() {
        assert_eq!(
            auth_header_token("lane-token").as_deref(),
            Some("lane-token")
        );
    }

    // prism N2: the resolved-model cache must be lane-scoped, never global —
    // a seat switch rebinds base_url, and an id resolved on another lane
    // would be POSTed to the new lane as a 4xx.
    #[test]
    fn resolved_model_cache_is_lane_scoped_not_global() {
        let seat_a = ("http://lane-a.test:9001/v1".to_string(), String::new());
        let seat_b = ("http://lane-b.test:9002/v1".to_string(), String::new());
        remember_resolved_model(seat_a.clone(), "model-of-a".to_string());
        assert_eq!(cached_resolved_model(&seat_a).as_deref(), Some("model-of-a"));
        assert_eq!(cached_resolved_model(&seat_b), None, "seat A cache must not leak to seat B");
    }

    #[test]
    fn resolved_model_cache_distinguishes_pins_from_lane_resolution() {
        let base = "http://lane-c.test:9003/v1".to_string();
        let unpinned = (base.clone(), String::new());
        let pinned = (base.clone(), "some-pin".to_string());
        remember_resolved_model(unpinned.clone(), "from-list".to_string());
        assert_eq!(cached_resolved_model(&unpinned).as_deref(), Some("from-list"));
        assert_eq!(cached_resolved_model(&pinned), None, "a pinned model is never served from the lane cache");
    }
}
