//! Model access: the two lanes (Chat and Utility), their config, and the
//! clients for OpenAI-compatible servers and Anthropic.

pub mod anthropic;
pub mod ask;
pub mod config;
pub mod openai;
pub mod prompts;
pub mod parse;
pub mod registry;
pub mod script;
pub mod trace;

use std::sync::Mutex;

use anthropic::ApiMessage;
use config::{Lane, LaneSettings, WireKind};

/// Which wire shape a lane speaks. Every OpenAI-compatible server (local
/// vLLM / sglang, OpenAI, OpenRouter, Ollama) is `OpenaiCompatible`; which one
/// is pure config (`llm::config`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    OpenaiCompatible,
}

/// Which backend module the dispatcher routes a config to (see `call`).
/// Separate type so the routing decision is unit-testable offline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Anthropic,
    Openai,
}

/// F2 defaults: a hung lane must error, not hang a command. The request budget
/// is generous on purpose — reasoning engines spend tokens before answering.
pub const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 5;
pub const DEFAULT_REQUEST_TIMEOUT_SECS: u64 = 300;

/// One lane's config as the backends consume it. Built only from env, via
/// `llm::config` (see the table there).
#[derive(Clone)]
pub struct LlmConfig {
    /// Key for this lane's wire kind only; empty → no Authorization header.
    pub api_key: String,
    /// Empty on an OpenAI-compatible lane → resolved from `{base_url}/models`.
    pub model: String,
    pub max_tokens: u32,
    /// The served model's context window (G2, kyma-engine-borrowings-v0):
    /// `KYMA_LLM_<LANE>_CONTEXT_WINDOW` / the shared var, or the saved setup's
    /// column. `None` when nothing said - the prompt budget then assumes
    /// [`config::DEFAULT_CONTEXT_WINDOW`] and labels it as assumed. Nothing
    /// else about a call changes: this is an allocation input, not a wire field.
    pub context_window: Option<u32>,
    pub provider: Provider,
    /// Base URL ending in `/v1` (no trailing slash).
    pub base_url: String,
    /// Per-request timeouts (seconds). Env: `KYMA_LLM_CONNECT_TIMEOUT_SECS`,
    /// `KYMA_LLM_REQUEST_TIMEOUT_SECS` (legacy `GW_*_TIMEOUT_SECS`).
    pub connect_timeout_secs: u64,
    pub request_timeout_secs: u64,
    /// Set when the lane runs on a saved model setup (`crate::setups`); `None`
    /// for a lane resolved from .env.
    pub setup_id: Option<String>,
    pub setup_name: Option<String>,
    /// Keep the model's reasoning with the reply (`model_reply.reasoning`).
    /// Off unless a saved setup turns it on (D-124).
    pub keep_reasoning: bool,
    /// Ask an OpenAI-compatible server not to reason on this call
    /// (`chat_template_kwargs.enable_thinking = false`). Only set by the
    /// background fallback in `llm::ask::ask_model_full`, never by default.
    pub thinking_off: bool,
    /// How the OpenAI wire sends `api_key` (provider-lanes d1 §2.1): `Bearer`
    /// sends `Authorization: Bearer <key>`, `Raw` sends the key verbatim.
    /// Never consulted on the Anthropic wire (§6.1).
    pub auth: config::AuthScheme,
    /// Extra headers the OpenAI wire sends, in order (provider-lanes d1 §2.2).
    /// Secret-flagged values are materialized from the credential store at
    /// config-build time only. Never consulted on the Anthropic wire (§6.1).
    pub extra_headers: Vec<config::Header>,
}

/// Managed state for LLM access. `config` is the chat lane (every existing
/// command uses it); `utility` is the background lane. `None` = unconfigured.
pub struct LlmState {
    pub config: Mutex<Option<LlmConfig>>,
    pub utility: Mutex<Option<LlmConfig>>,
    pub client: reqwest::Client,
}

/// Error for a command that needs the chat lane when none is configured.
pub const NOT_CONFIGURED: &str =
    "No model connected. Set KYMA_LLM_CHAT_BASE_URL (and KYMA_LLM_CHAT_MODEL) in .env, then restart Kyma \
     (in the repo folder, or in Kyma's app-data folder shown in Settings).";

/// Parse a u64 env knob with fallback for unset / unparseable / zero.
fn env_or(value: Option<String>, fallback: u64) -> u64 {
    value.and_then(|v| v.trim().parse::<u64>().ok()).filter(|v| *v > 0).unwrap_or(fallback)
}

/// The single routing decision of `call`, extracted for offline unit tests.
fn backend_of(provider: Provider) -> Backend {
    match provider {
        Provider::Anthropic => Backend::Anthropic,
        Provider::OpenaiCompatible => Backend::Openai,
    }
}

/// Lane settings → backend config. `None` when the lane is unconfigured.
fn config_from(s: LaneSettings, connect_secs: u64, request_secs: u64) -> Option<LlmConfig> {
    if !s.is_configured() {
        return None;
    }
    let base_url = match (s.kind, s.base_url.is_empty()) {
        // Legacy `LLM_PROVIDER=anthropic` names no preset; use the public one.
        (WireKind::Anthropic, true) => config::catalog()
            .into_iter()
            .find(|p| p.kind == WireKind::Anthropic)
            .map(|p| p.base_url)
            .unwrap_or_default(),
        _ => s.base_url,
    };
    Some(LlmConfig {
        api_key: s.api_key,
        model: s.model,
        max_tokens: s.max_tokens,
        context_window: s.context_window,
        provider: match s.kind {
            WireKind::Anthropic => Provider::Anthropic,
            WireKind::Openai => Provider::OpenaiCompatible,
        },
        base_url,
        connect_timeout_secs: connect_secs,
        request_timeout_secs: request_secs,
        setup_id: None,
        setup_name: None,
        keep_reasoning: false,
        thinking_off: false,
        // §6.1: the Anthropic wire never consults auth/extra_headers, so an
        // Anthropic lane stays bearer-identical whatever the env carried.
        auth: match s.kind {
            WireKind::Anthropic => config::AuthScheme::default(),
            WireKind::Openai => s.auth,
        },
        extra_headers: match s.kind {
            WireKind::Anthropic => Vec::new(),
            WireKind::Openai => s.extra_headers,
        },
    })
}

/// Per-request (connect, request) timeouts from env, with defaults.
pub fn timeouts_from_env(var: &dyn Fn(&str) -> Option<String>) -> (u64, u64) {
    let timeout = |k: &str, legacy: &str, d: u64| env_or(var(k).or_else(|| var(legacy)), d);
    let connect = timeout("KYMA_LLM_CONNECT_TIMEOUT_SECS", "GW_CONNECT_TIMEOUT_SECS", DEFAULT_CONNECT_TIMEOUT_SECS);
    let request = timeout("KYMA_LLM_REQUEST_TIMEOUT_SECS", "GW_REQUEST_TIMEOUT_SECS", DEFAULT_REQUEST_TIMEOUT_SECS);
    (connect, request)
}

/// Build a lane config from an injected env getter (offline-testable).
pub fn lane_config(var: &dyn Fn(&str) -> Option<String>, lane: Lane) -> Option<LlmConfig> {
    let (connect, request) = timeouts_from_env(var);
    config_from(config::lane_settings(var, lane), connect, request)
}

impl LlmState {
    /// Read both lanes from the process env (`.env` is loaded by dotenvy
    /// before startup).
    pub fn from_env() -> Self {
        let var = |k: &str| std::env::var(k).ok();
        LlmState {
            config: Mutex::new(lane_config(&var, Lane::Chat)),
            utility: Mutex::new(lane_config(&var, Lane::Utility)),
            client: reqwest::Client::new(),
        }
    }
}

/// What the UI shows about a lane. Read from the user's own env at runtime;
/// never persisted.
#[derive(serde::Serialize, Clone, Debug)]
pub struct LaneStatus {
    pub lane: &'static str,
    pub configured: bool,
    pub kind: Option<&'static str>,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub has_key: bool,
    /// Reply budget from .env (or the built-in default).
    pub max_tokens: Option<u32>,
    /// The env var to set when unconfigured.
    pub setup_hint: String,
    /// Where the lane's config came from: a saved setup, or .env.
    pub source: &'static str,
    pub setup_id: Option<String>,
    pub setup_name: Option<String>,
}

pub fn lane_status(lane: Lane, cfg: Option<&LlmConfig>) -> LaneStatus {
    LaneStatus {
        lane: match lane {
            Lane::Chat => "chat",
            Lane::Utility => "utility",
        },
        configured: cfg.is_some(),
        kind: cfg.map(|c| match c.provider {
            Provider::Anthropic => "anthropic",
            Provider::OpenaiCompatible => "openai",
        }),
        base_url: cfg.map(|c| c.base_url.clone()),
        model: cfg.map(|c| c.model.clone()).filter(|m| !m.is_empty()),
        has_key: cfg.is_some_and(|c| !c.api_key.is_empty()),
        max_tokens: cfg.map(|c| c.max_tokens),
        setup_hint: config::base_url_var(lane),
        source: if cfg.is_some_and(|c| c.setup_id.is_some()) { "setup" } else { "env" },
        setup_id: cfg.and_then(|c| c.setup_id.clone()),
        setup_name: cfg.and_then(|c| c.setup_name.clone()),
    }
}

/// True when a backend error says the server refused the request as
/// unauthorised (HTTP 401 or 403). Matches the messages `openai::status_error`
/// and `anthropic::call_full` build.
pub fn is_key_refusal(err: &str) -> bool {
    ["401", "403"].iter().any(|code| {
        err.starts_with(&format!("The model endpoint refused the request ({code})"))
            || err.starts_with(&format!("API error ({code})"))
    })
}

/// The message for a failed call on a lane. A key refusal on a saved setup
/// gets its own sentence; everything else passes through unchanged.
pub fn lane_error(cfg: &LlmConfig, err: String) -> String {
    match &cfg.setup_name {
        Some(name) if is_key_refusal(&err) => format!("The server refused the key for {name}."),
        _ => err,
    }
}

/// One model reply. `truncated` is true when the server stopped at
/// max_tokens, so the text ends mid-thought.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Completion {
    pub text: String,
    pub truncated: bool,
    /// The model's reasoning, when the lane sent it and the config keeps it.
    pub reasoning: Option<String>,
    /// channel (its own field) | anthropic (thinking blocks) | tags (`<think>`)
    pub reasoning_source: Option<&'static str>,
    pub finish_reason: Option<String>,
    /// Which model served it, and how Kyma knows (D-126).
    pub voice: ServedBy,
    /// Token counts, when the server reports them (the model-call log).
    pub usage: Option<trace::Usage>,
}

/// What carried a reply. Backends fill `served_model` (from the response) and
/// `requested_model`; `call_full` fills the rest.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ServedBy {
    /// The model the server's response names.
    pub served_model: Option<String>,
    /// The model Kyma sent in the request.
    pub requested_model: String,
    /// response | seat | resolved | setup | env
    pub model_source: &'static str,
    /// openai | anthropic
    pub wire: &'static str,
    pub setup_id: Option<String>,
    pub setup_name: Option<String>,
    pub seat_port: Option<u16>,
    /// The request model was looked up from `/models` (no model was named).
    pub resolved: bool,
    pub sent_at: String,
    pub ended_at: String,
}

fn stamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Where the reply's model name comes from, best evidence first (r1 E1).
fn model_source(voice: &ServedBy, seat: &registry::SeatOutcome) -> &'static str {
    if voice.served_model.as_deref().is_some_and(|m| !m.is_empty()) {
        "response"
    } else if seat.model_from_seat {
        "seat"
    } else if voice.resolved {
        "resolved"
    } else if voice.setup_id.is_some() {
        "setup"
    } else {
        "env"
    }
}

/// Provider-dispatching entry point for all app LLM calls — the single choke point.
/// Command modules call this rather than the backend modules directly, so the
/// lane config rebinds every LLM path at once.
pub async fn call(
    client: &reqwest::Client,
    config: &LlmConfig,
    system: &str,
    messages: Vec<ApiMessage>,
) -> Result<String, String> {
    call_full(client, config, system, messages).await.map(|c| c.text)
}

/// As `call`, with the cut-off flag, the reasoning (when kept) and which
/// model served it.
pub async fn call_full(
    client: &reqwest::Client,
    config: &LlmConfig,
    system: &str,
    messages: Vec<ApiMessage>,
) -> Result<Completion, String> {
    let sent_at = stamp();
    let t0 = std::time::Instant::now();
    let system_chars = system.len();
    let prompt_chars: usize = messages.iter().map(|m| m.content.len()).sum();
    let n_messages = messages.len();
    let mut cfg = config.clone();
    // Replay fixtures: a scripted lane answers from its script, in process.
    let scripted = script::name_of(&config.base_url).map(|name| script::answer(name, &config.model, system, &messages));
    let recording = (scripted.is_none() && std::env::var_os("KYMA_RECORD").is_some()).then(|| (system.to_string(), messages.clone()));
    let (result, seat) = match (scripted, backend_of(config.provider)) {
        (Some(result), _) => (result, registry::SeatOutcome::default()),
        (None, Backend::Anthropic) => (anthropic::call_full(client, &cfg, system, messages).await, registry::SeatOutcome::default()),
        (None, Backend::Openai) => {
            // Intent-2 (§2.5): when a seat registry is configured
            // (`KYMA_REGISTRY_URL`), bind the seat here at the single choke
            // point; otherwise the lane is used as configured. A refusal
            // (D-127: no silent model swap) ends the call before it is sent.
            let seat = registry::apply_seat(&mut cfg, registry::selected()).await?;
            log::debug!("[llm] lane bound: {}", seat.note);
            (openai::call_full(&cfg, system, messages).await, seat)
        }
    };
    if let (Some((system, messages)), Ok(done)) = (&recording, &result) {
        script::record(system, messages, done);
    }
    let wire = match config.provider {
        Provider::Anthropic => "anthropic",
        Provider::OpenaiCompatible => "openai",
    };
    let call = |model: &str, served: Option<&str>, reply_chars: usize, reasoning_chars: usize, finish: Option<&str>, usage: Option<&trace::Usage>, error: Option<&str>| {
        trace::record(trace::Call {
            wire,
            model,
            served,
            base_url: &cfg.base_url,
            max_tokens: cfg.max_tokens,
            thinking_off: cfg.thinking_off,
            system_chars,
            prompt_chars,
            messages: n_messages,
            started: sent_at.clone(),
            wall_ms: t0.elapsed().as_millis() as u64,
            reply_chars,
            reasoning_chars,
            finish,
            usage,
            error,
        })
    };
    let mut done = match result {
        Ok(d) => {
            call(&d.voice.requested_model, d.voice.served_model.as_deref(), d.text.len(), d.reasoning.as_deref().map_or(0, str::len), d.finish_reason.as_deref(), d.usage.as_ref(), None);
            d
        }
        Err(e) => {
            call(&cfg.model, None, 0, 0, None, None, Some(&e));
            return Err(e);
        }
    };
    done.voice.wire = match config.provider {
        Provider::Anthropic => "anthropic",
        Provider::OpenaiCompatible => "openai",
    };
    done.voice.setup_id = cfg.setup_id.clone();
    done.voice.setup_name = cfg.setup_name.clone();
    done.voice.seat_port = seat.port;
    done.voice.model_source = model_source(&done.voice, &seat);
    done.voice.sent_at = sent_at;
    done.voice.ended_at = stamp();
    if !cfg.keep_reasoning {
        done.reasoning = None;
        done.reasoning_source = None;
    }
    Ok(done)
}

/// Pick the enrichment model based on chunk size. Distributed Grounding finding
/// (2026-04-29 harvest): Haiku quality degrades for n > ~3 cards per batch. The
/// dial is internal — not user-facing — so we can A/B {Haiku, Sonnet} × {with primitives, without}.
///
/// Anthropic-only dial: on an OpenAI-compatible lane the enrichment path keeps
/// the lane's served model (`commands::enrichment` skips this dial then).
///
/// Env knobs (all optional):
/// - `ANTHROPIC_ENRICHMENT_MODEL_SMALL` — model used for batches at or below threshold
/// - `ANTHROPIC_ENRICHMENT_MODEL_LARGE` — model used above threshold
/// - `ANTHROPIC_ENRICHMENT_THRESHOLD` — card-count cutoff (default 3)
/// - `ANTHROPIC_ENRICHMENT_MODEL` — legacy override; if set, ignores the dial
pub fn pick_enrichment_model(card_count: usize) -> String {
    if let Ok(legacy) = std::env::var("ANTHROPIC_ENRICHMENT_MODEL") {
        return legacy;
    }
    let threshold: usize = std::env::var("ANTHROPIC_ENRICHMENT_THRESHOLD")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    if card_count <= threshold {
        std::env::var("ANTHROPIC_ENRICHMENT_MODEL_SMALL")
            .unwrap_or_else(|_| "claude-haiku-4-5-20251001".to_string())
    } else {
        std::env::var("ANTHROPIC_ENRICHMENT_MODEL_LARGE")
            .unwrap_or_else(|_| "claude-sonnet-4-6".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn fake_env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k: &str| map.get(k).cloned()
    }

    const ANTHROPIC_KEY: &str = "sk-ant-live-secret-must-never-reach-gw";

    #[test]
    fn unconfigured_chat_lane_is_none_not_a_lan_default() {
        assert!(lane_config(&fake_env(&[]), Lane::Chat).is_none());
        assert!(lane_config(&fake_env(&[("ANTHROPIC_API_KEY", ANTHROPIC_KEY)]), Lane::Chat).is_none());
    }

    // F1: an OpenAI-compatible lane can never carry the Anthropic key, and
    // with no lane key set it sends no Authorization header at all.
    #[test]
    fn openai_lane_never_sees_the_anthropic_key_and_sends_no_auth_header() {
        let var = fake_env(&[
            ("ANTHROPIC_API_KEY", ANTHROPIC_KEY),
            ("KYMA_LLM_CHAT_BASE_URL", "http://lane.test/v1"),
        ]);
        let cfg = lane_config(&var, Lane::Chat).unwrap();
        assert_eq!(cfg.api_key, "");
        assert_eq!(openai::auth_header_token(&cfg.api_key), None);
    }

    #[test]
    fn lane_api_key_becomes_the_bearer_token() {
        let var = fake_env(&[
            ("KYMA_LLM_CHAT_BASE_URL", "http://lane.test/v1"),
            ("KYMA_LLM_CHAT_API_KEY", "lane-token"),
        ]);
        let cfg = lane_config(&var, Lane::Chat).unwrap();
        assert_eq!(openai::auth_header_token(&cfg.api_key).as_deref(), Some("lane-token"));
    }

    #[test]
    fn model_pin_and_empty_model() {
        let pinned = fake_env(&[("KYMA_LLM_CHAT_BASE_URL", "http://l/v1"), ("KYMA_LLM_CHAT_MODEL", "served-model-x")]);
        assert_eq!(lane_config(&pinned, Lane::Chat).unwrap().model, "served-model-x");
        let unpinned = fake_env(&[("KYMA_LLM_CHAT_BASE_URL", "http://l/v1")]);
        assert_eq!(lane_config(&unpinned, Lane::Chat).unwrap().model, "");
    }

    #[test]
    fn timeouts_plumbed_from_env_with_defaults() {
        let base = [("KYMA_LLM_CHAT_BASE_URL", "http://l/v1")];
        let cfg = lane_config(&fake_env(&base), Lane::Chat).unwrap();
        assert_eq!(cfg.connect_timeout_secs, DEFAULT_CONNECT_TIMEOUT_SECS);
        assert_eq!(cfg.request_timeout_secs, DEFAULT_REQUEST_TIMEOUT_SECS);
        let over = fake_env(&[
            base[0],
            ("KYMA_LLM_CONNECT_TIMEOUT_SECS", "7"),
            ("GW_REQUEST_TIMEOUT_SECS", "120"),
        ]);
        let cfg = lane_config(&over, Lane::Chat).unwrap();
        assert_eq!(cfg.connect_timeout_secs, 7);
        assert_eq!(cfg.request_timeout_secs, 120);
        assert_eq!(env_or(Some("junk".to_string()), 5), 5);
        assert_eq!(env_or(Some("0".to_string()), 300), 300);
    }

    #[test]
    fn legacy_anthropic_toggle_gets_the_public_base_url() {
        let var = fake_env(&[("LLM_PROVIDER", "anthropic"), ("ANTHROPIC_API_KEY", "k")]);
        let cfg = lane_config(&var, Lane::Chat).unwrap();
        assert_eq!(cfg.provider, Provider::Anthropic);
        assert!(cfg.base_url.starts_with("https://"));
    }

    // §6.1 / §8.2 lane side: an Anthropic lane leaves auth/extra_headers empty
    // no matter what the env carried; the Anthropic wire never consults them.
    #[test]
    fn anthropic_lane_config_leaves_auth_bearer_and_headers_empty() {
        let var = fake_env(&[
            ("KYMA_LLM_PROVIDER", "anthropic"),
            ("ANTHROPIC_API_KEY", "k"),
            ("KYMA_LLM_CHAT_AUTH", "raw"),
            ("KYMA_LLM_CHAT_HEADERS", "x-a=1"),
        ]);
        let cfg = lane_config(&var, Lane::Chat).unwrap();
        assert_eq!(cfg.provider, Provider::Anthropic);
        assert_eq!(cfg.auth, config::AuthScheme::Bearer, "Anthropic is never consulted and never altered (§6.1)");
        assert!(cfg.extra_headers.is_empty(), "env headers never reach the Anthropic wire");
    }

    // The OpenAI lane carries raw auth and ordered headers to the config the
    // backends consume at the single choke point.
    #[test]
    fn openai_lane_config_carries_raw_auth_and_ordered_headers() {
        let var = fake_env(&[
            ("KYMA_LLM_CHAT_BASE_URL", "http://lane.test/v1"),
            ("KYMA_LLM_CHAT_API_KEY", "raw-key"),
            ("KYMA_LLM_CHAT_AUTH", "raw"),
            ("KYMA_LLM_CHAT_HEADERS", "user-agent=Kyma/1.0 (Chat)\nx-opencode-session=s1"),
        ]);
        let cfg = lane_config(&var, Lane::Chat).unwrap();
        assert_eq!(cfg.auth, config::AuthScheme::Raw);
        assert_eq!(
            cfg.extra_headers.iter().map(|h| (h.name.as_str(), h.value.as_str())).collect::<Vec<_>>(),
            vec![("user-agent", "Kyma/1.0 (Chat)"), ("x-opencode-session", "s1")]
        );
    }

    #[test]
    fn bearer_lane_config_stays_default_when_auth_and_headers_are_unset() {
        let cfg = lane_config(&fake_env(&[("KYMA_LLM_CHAT_BASE_URL", "http://lane.test/v1")]), Lane::Chat).unwrap();
        assert_eq!(cfg.auth, config::AuthScheme::Bearer);
        assert!(cfg.extra_headers.is_empty());
    }

    #[test]
    fn the_stamp_prefers_what_the_server_says() {
        let seat = registry::SeatOutcome { model_from_seat: true, ..Default::default() };
        let mut v = ServedBy { served_model: Some("m".into()), ..Default::default() };
        assert_eq!(model_source(&v, &seat), "response");
        v.served_model = Some(String::new());
        assert_eq!(model_source(&v, &seat), "seat");
        assert_eq!(model_source(&v, &registry::SeatOutcome::default()), "env");
        v.setup_id = Some("s".into());
        assert_eq!(model_source(&v, &registry::SeatOutcome::default()), "setup");
        v.resolved = true;
        assert_eq!(model_source(&v, &registry::SeatOutcome::default()), "resolved");
    }

    #[test]
    fn dispatcher_routes_openai_compatible_to_openai_and_anthropic_back() {
        assert_eq!(backend_of(Provider::OpenaiCompatible), Backend::Openai);
        assert_eq!(backend_of(Provider::Anthropic), Backend::Anthropic);
    }

    #[test]
    fn key_refusals_are_recognised_for_both_wire_kinds_only() {
        assert!(is_key_refusal("The model endpoint refused the request (401): it wants an API key."));
        assert!(is_key_refusal("The model endpoint refused the request (403): it wants an API key."));
        assert!(is_key_refusal("API error (401): {\"error\":\"nope\"}"));
        assert!(is_key_refusal("API error (403): forbidden"));
        assert!(!is_key_refusal("API error (500): boom"));
        assert!(!is_key_refusal("Could not reach http://lane.test/v1/models: timed out"));
    }

    #[test]
    fn a_refused_key_on_a_setup_lane_names_the_setup() {
        let mut cfg = lane_config(
            &|k: &str| (k == "KYMA_LLM_CHAT_BASE_URL").then(|| "http://lane.test/v1".to_string()),
            Lane::Chat,
        )
        .unwrap();
        let plain = "API error (401): nope".to_string();
        assert_eq!(lane_error(&cfg, plain.clone()), plain, "env lanes keep their own message");
        cfg.setup_name = Some("Studio box".to_string());
        assert_eq!(lane_error(&cfg, plain), "The server refused the key for Studio box.");
        assert_eq!(lane_error(&cfg, "API error (500): boom".into()), "API error (500): boom");
    }
}
