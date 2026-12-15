//! Provider config: the one config surface for every LLM lane.
//!
//! Lab rules (2026-10-13): env binds only. No URL, port or private model id
//! lives in source. Every OpenAI-compatible server (local vLLM / sglang,
//! OpenAI, OpenRouter, Ollama) takes the same code path; Anthropic is the one
//! other wire shape. Public presets ship in `config/providers.catalog.json`;
//! private endpoints exist only in the user's gitignored `.env`.
//!
//! Per lane (`CHAT`, `UTILITY`), first match wins:
//!
//! | field    | lane var                    | shared var           | legacy (chat lane only)    |
//! |----------|-----------------------------|----------------------|----------------------------|
//! | provider | `KYMA_LLM_<LANE>_PROVIDER`  | `KYMA_LLM_PROVIDER`  | `LLM_PROVIDER=anthropic`   |
//! | base url | `KYMA_LLM_<LANE>_BASE_URL`  | `KYMA_LLM_BASE_URL`  | `GW_BASE_URL`              |
//! | model    | `KYMA_LLM_<LANE>_MODEL`     | `KYMA_LLM_MODEL`     | `GW_MODEL` / `ANTHROPIC_MODEL` |
//! | api key  | `KYMA_LLM_<LANE>_API_KEY`   | `KYMA_LLM_API_KEY`   | `GW_API_KEY` / `ANTHROPIC_API_KEY` |
//! | tokens   | `KYMA_LLM_<LANE>_MAX_TOKENS`| `KYMA_LLM_MAX_TOKENS`| `GW_MAX_TOKENS` / `ANTHROPIC_MAX_TOKENS` |
//! | window   | `KYMA_LLM_<LANE>_CONTEXT_WINDOW`| `KYMA_LLM_CONTEXT_WINDOW`| - (new; no legacy, G2) |
//! | auth     | `KYMA_LLM_<LANE>_AUTH`      | `KYMA_LLM_AUTH`      | - (new; `bearer` \| `raw`, case-insensitive) |
//! | headers  | `KYMA_LLM_<LANE>_HEADERS`   | `KYMA_LLM_HEADERS`   | - (new; newline-separated `KEY=VALUE` lines) |
//!
//! `provider` names a catalog preset id; it fills the wire kind and, when no
//! base url var is set, the preset's public base url. With nothing set, the
//! lane is unconfigured and callers say so; nothing falls back to an address.
//! An API key is only ever read for the wire kind it belongs to: the Anthropic
//! key is never sent to an OpenAI-compatible server.

use serde::{Deserialize, Serialize};

const CATALOG_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/config/providers.catalog.json"));

/// Reply budget when no MAX_TOKENS var is set. Reasoning models spend part of
/// it thinking before they answer, so 1024 cut replies off mid-sentence.
pub const DEFAULT_MAX_TOKENS: u32 = 16384;

/// The context window assumed when no CONTEXT_WINDOW var and no saved setup
/// says otherwise (G2, kyma-engine-borrowings-v0). It is an assumption, never
/// a measurement: there is no runtime probe in v0, so every surface that shows
/// it labels it as assumed and names the fix path ([`context_window_var`], or
/// the setup's own context window).
pub const DEFAULT_CONTEXT_WINDOW: u32 = 32_768;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WireKind {
    Openai,
    Anthropic,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderPreset {
    pub id: String,
    pub label: String,
    pub kind: WireKind,
    pub base_url: String,
    pub needs_key: bool,
    /// The preset fills the auth scheme the way it fills `base_url` (lane env
    /// var → shared var → preset → bearer). Defaulted, so old catalogs stay
    /// byte-compatible (provider-lanes d1 §5.1).
    #[serde(default)]
    pub auth: AuthScheme,
    /// UI hints only, never auto-sent from the catalog: the values are
    /// user-entered (§2.3).
    #[serde(default)]
    pub required_headers: Vec<RequiredHeader>,
}

/// How the OpenAI wire sends the lane's key (provider-lanes d1 §2.1).
/// `Bearer` is the default, so every existing lane, setup and preset stays
/// byte-identical; `Raw` sends the key verbatim (relays like OpenCode Go that
/// reject the `Bearer ` scheme prefix).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AuthScheme {
    #[default]
    Bearer,
    Raw,
}

/// One ordered extra header (name/value pair). A `Vec`, not a map: order is
/// user intent and survives parse → store → send unchanged.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub name: String,
    pub value: String,
    /// True ⇒ the value lives in the credential store (setups) or is env-only
    /// (lanes). Never persisted to SQLite, never returned to the UI, never
    /// logged. Debug prints the value redacted when secret.
    #[serde(default)]
    pub secret: bool,
}

impl std::fmt::Debug for Header {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = if self.secret { "<redacted>".to_string() } else { self.value.clone() };
        f.debug_struct("Header")
            .field("name", &self.name)
            .field("value", &value)
            .field("secret", &self.secret)
            .finish()
    }
}

/// A header a preset expects the user to fill in. Hint material for the
/// settings page; never sent anywhere by itself (§5.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequiredHeader {
    pub name: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub secret: bool,
}

/// Header names the user may never set as extra headers: auth is expressed
/// only through `AuthScheme` + `api_key`, and the others would smuggle a
/// second credential or break the JSON body / the connection. Enforced at the
/// wire (`openai::decorate`) and on save (`setups::check`).
pub const RESERVED_HEADER_NAMES: [&str; 4] = ["authorization", "content-type", "content-length", "host"];

#[derive(Deserialize)]
struct Catalog {
    providers: Vec<ProviderPreset>,
}

/// The shipped public presets.
pub fn catalog() -> Vec<ProviderPreset> {
    serde_json::from_str::<Catalog>(CATALOG_JSON)
        .map(|c| c.providers)
        .unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    /// Character personas and the conversation itself.
    Chat,
    /// Background and batch work: summaries, tags, extraction.
    Utility,
}

impl Lane {
    pub fn key(self) -> &'static str {
        match self {
            Lane::Chat => "CHAT",
            Lane::Utility => "UTILITY",
        }
    }
}

/// One lane's resolved settings. `base_url` empty on an OpenAI-kind lane
/// means "not configured".
#[derive(Clone, Debug, PartialEq)]
pub struct LaneSettings {
    pub kind: WireKind,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub max_tokens: u32,
    /// The served model's context window, from `KYMA_LLM_<LANE>_CONTEXT_WINDOW`
    /// or the shared var (G2). `None` when nothing set it: the prompt budget
    /// then assumes [`DEFAULT_CONTEXT_WINDOW`] and labels it as assumed. No
    /// legacy names.
    pub context_window: Option<u32>,
    /// Catalog preset id when one was named.
    pub preset: Option<String>,
    /// How the OpenAI wire sends the key; the Anthropic wire never consults
    /// it (provider-lanes d1 §6.1).
    pub auth: AuthScheme,
    /// Extra headers from `KYMA_LLM_<LANE>_HEADERS`, in order. Preset
    /// `required_headers` are UI hints only and never join this list (§2.3).
    pub extra_headers: Vec<Header>,
}

impl LaneSettings {
    pub fn is_configured(&self) -> bool {
        match self.kind {
            WireKind::Openai => !self.base_url.trim().is_empty(),
            WireKind::Anthropic => !self.api_key.trim().is_empty(),
        }
    }
}

fn nonempty(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Resolve one lane from an injected env getter (offline-testable).
pub fn lane_settings(var: &dyn Fn(&str) -> Option<String>, lane: Lane) -> LaneSettings {
    let l = lane.key();
    let chat = lane == Lane::Chat;
    let pick = |field: &str, legacy: &[&str]| -> Option<String> {
        nonempty(var(&format!("KYMA_LLM_{l}_{field}")))
            .or_else(|| nonempty(var(&format!("KYMA_LLM_{field}"))))
            .or_else(|| {
                if chat {
                    legacy.iter().find_map(|k| nonempty(var(k)))
                } else {
                    None
                }
            })
    };

    let preset_id = pick("PROVIDER", &[]);
    let preset = preset_id
        .as_deref()
        .and_then(|id| catalog().into_iter().find(|p| p.id.eq_ignore_ascii_case(id)));
    let legacy_anthropic = chat
        && preset_id.is_none()
        && nonempty(var("LLM_PROVIDER")).is_some_and(|v| v.eq_ignore_ascii_case("anthropic"));
    let kind = match (&preset, legacy_anthropic) {
        (Some(p), _) => p.kind,
        (None, true) => WireKind::Anthropic,
        (None, false) => WireKind::Openai,
    };

    let (legacy_url, legacy_model, legacy_key, legacy_tokens): (&[&str], &[&str], &[&str], &[&str]) =
        match kind {
            WireKind::Openai => (&["GW_BASE_URL"], &["GW_MODEL"], &["GW_API_KEY"], &["GW_MAX_TOKENS"]),
            WireKind::Anthropic => (
                &[],
                &["ANTHROPIC_MODEL"],
                &["ANTHROPIC_API_KEY"],
                &["ANTHROPIC_MAX_TOKENS"],
            ),
        };

    let base_url = pick("BASE_URL", legacy_url)
        .or_else(|| preset.as_ref().map(|p| p.base_url.clone()).filter(|u| !u.is_empty()))
        .unwrap_or_default();
    let max_tokens = pick("MAX_TOKENS", legacy_tokens)
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_MAX_TOKENS);
    // The context window (G2): lane var → shared var → nothing. No legacy
    // names, and a typo is the same as nothing set (the lenient posture of
    // MAX_TOKENS) - the budget then labels its value as assumed.
    let context_window = pick("CONTEXT_WINDOW", &[])
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|n| *n > 0);

    // Auth: lane var → shared var → preset's `auth` field → bearer (§2.3).
    // A typo never fails the lane (same lenient posture as MAX_TOKENS).
    let auth = pick("AUTH", &[])
        .map(|v| match v.to_lowercase().as_str() {
            "bearer" => AuthScheme::Bearer,
            "raw" => AuthScheme::Raw,
            other => {
                log::warn!("[llm] {l}_AUTH value {other:?} is not bearer or raw; using bearer");
                AuthScheme::Bearer
            }
        })
        .or_else(|| preset.as_ref().map(|p| p.auth))
        .unwrap_or_default();
    // Headers: lane var → shared var → none. Preset `required_headers` are UI
    // hints only; their values are user-entered and never auto-sent (§2.3).
    let extra_headers = pick("HEADERS", &[]).map(|v| parse_headers(&v)).unwrap_or_default();

    LaneSettings {
        kind,
        base_url: base_url.trim_end_matches('/').to_string(),
        model: pick("MODEL", legacy_model).unwrap_or_default(),
        api_key: pick("API_KEY", legacy_key).unwrap_or_default(),
        max_tokens,
        context_window,
        preset: preset.map(|p| p.id),
        auth,
        extra_headers,
    }
}

/// Parse a `KYMA_LLM_<LANE>_HEADERS` value: newline-separated `KEY=VALUE`
/// lines (provider-lanes d1 §3.2). Split on the **first** `=` so values may
/// carry `=`; `NAME=` is a valid empty header. Lines with no `=` and
/// blank/whitespace-only lines are skipped with a warning (the lenient
/// posture of AUTH); the first occurrence of a duplicated name wins. Names
/// are trimmed; values pass through verbatim except surrounding spaces.
/// Every env-parsed header is flagged secret: `.env` is already treated as
/// secret by the lab rules, and the flag only decides persistence for DB
/// setups - env header values never round-trip to SQLite.
pub fn parse_headers(raw: &str) -> Vec<Header> {
    let mut out: Vec<Header> = Vec::new();
    for (n, line) in raw.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            log::warn!("[llm] headers: line {} skipped (blank)", n + 1);
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            log::warn!("[llm] headers: line {} skipped (no '=')", n + 1);
            continue;
        };
        let name = name.trim();
        if name.is_empty() {
            log::warn!("[llm] headers: line {} skipped (empty name)", n + 1);
            continue;
        }
        if out.iter().any(|h| h.name.eq_ignore_ascii_case(name)) {
            log::warn!("[llm] headers: line {} skipped (duplicate name)", n + 1);
            continue;
        }
        out.push(Header { name: name.to_string(), value: value.trim().to_string(), secret: true });
    }
    out
}

/// The env var a user sets to configure a lane's endpoint (for messages).
pub fn base_url_var(lane: Lane) -> String {
    format!("KYMA_LLM_{}_BASE_URL", lane.key())
}

/// The env var a user sets to tell a lane its model's real context window
/// (G2). Named in the drop report and the session meter whenever the value
/// shown is the assumed one.
pub fn context_window_var(lane: Lane) -> String {
    format!("KYMA_LLM_{}_CONTEXT_WINDOW", lane.key())
}

/// Where a context-window value came from: a lane/setup that said so, or the
/// assumed default. The provenance the meter and the drop report show. It
/// rides the report's JSON, hence the derives (snake_case: `config`, `assumed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowSource {
    /// `KYMA_LLM_<LANE>_CONTEXT_WINDOW` / the shared var / the setup's column.
    Config,
    /// Nothing said: [`DEFAULT_CONTEXT_WINDOW`] stands, labeled as assumed.
    Assumed,
}

/// The window a lane's prompt budget is measured against, and who said so
/// (G2). `setup` is the saved setup's column when the lane runs on one.
///
/// Precedence, stated explicitly (review cycle 1): the lane's env value wins
/// over the saved setup's column - `lane.context_window.or(setup)` - so the
/// drop report's provenance label is unambiguous when both sources exist: a
/// lane running on a setup whose env var names a window measures against the
/// env value, labeled `config` either way. The setups.rs v34 comment describes
/// the setup's column as what the budget measures against when the lane runs
/// on that setup *and no env var says otherwise*; this function is the single
/// place that ordering is applied.
pub fn context_window_of(lane: &LaneSettings, setup: Option<u32>) -> (u32, WindowSource) {
    match lane.context_window.or(setup) {
        Some(n) => (n, WindowSource::Config),
        None => (DEFAULT_CONTEXT_WINDOW, WindowSource::Assumed),
    }
}

/// The fix path named beside an assumed window (owner ruling 3: labels and a
/// fix-path hint, no alarms, no refusing to run).
pub fn window_fix_hint(lane: Lane) -> String {
    format!(
        "set {}, or the setup's context window, to your model's real window",
        context_window_var(lane)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> =
            pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k: &str| map.get(k).cloned()
    }

    #[test]
    fn nothing_set_means_unconfigured_not_a_default_address() {
        let s = lane_settings(&env(&[]), Lane::Chat);
        assert_eq!(s.kind, WireKind::Openai);
        assert_eq!(s.base_url, "");
        assert!(!s.is_configured());
    }

    #[test]
    fn lane_vars_win_over_shared_and_legacy() {
        let e = env(&[
            ("KYMA_LLM_CHAT_BASE_URL", "http://lane.test/v1/"),
            ("KYMA_LLM_BASE_URL", "http://shared.test/v1"),
            ("GW_BASE_URL", "http://legacy.test/v1"),
            ("KYMA_LLM_CHAT_MODEL", "persona-model"),
            ("KYMA_LLM_MODEL", "shared-model"),
        ]);
        let s = lane_settings(&e, Lane::Chat);
        assert_eq!(s.base_url, "http://lane.test/v1");
        assert_eq!(s.model, "persona-model");
        let u = lane_settings(&e, Lane::Utility);
        assert_eq!(u.base_url, "http://shared.test/v1");
        assert_eq!(u.model, "shared-model");
    }

    #[test]
    fn legacy_gw_names_still_configure_the_chat_lane_only() {
        let e = env(&[("GW_BASE_URL", "http://legacy.test/v1"), ("GW_MODEL", "m")]);
        let s = lane_settings(&e, Lane::Chat);
        assert_eq!(s.base_url, "http://legacy.test/v1");
        assert_eq!(s.model, "m");
        assert!(!lane_settings(&e, Lane::Utility).is_configured());
    }

    #[test]
    fn preset_fills_kind_and_public_base_url() {
        let s = lane_settings(&env(&[("KYMA_LLM_CHAT_PROVIDER", "openrouter")]), Lane::Chat);
        assert_eq!(s.kind, WireKind::Openai);
        assert!(s.base_url.starts_with("https://openrouter.ai"));
        let a = lane_settings(
            &env(&[("KYMA_LLM_PROVIDER", "anthropic"), ("ANTHROPIC_API_KEY", "k")]),
            Lane::Chat,
        );
        assert_eq!(a.kind, WireKind::Anthropic);
        assert_eq!(a.api_key, "k");
    }

    #[test]
    fn anthropic_key_never_reaches_an_openai_lane() {
        let e = env(&[("KYMA_LLM_CHAT_BASE_URL", "http://x/v1"), ("ANTHROPIC_API_KEY", "sk-ant-secret")]);
        assert_eq!(lane_settings(&e, Lane::Chat).api_key, "");
    }

    #[test]
    fn legacy_llm_provider_toggle_still_selects_anthropic() {
        let s = lane_settings(&env(&[("LLM_PROVIDER", "Anthropic"), ("ANTHROPIC_API_KEY", "k")]), Lane::Chat);
        assert_eq!(s.kind, WireKind::Anthropic);
    }

    #[test]
    fn catalog_is_public_only() {
        let cat = catalog();
        assert!(cat.len() >= 14, "5 shipped + 9 new provider-lanes d1 entries, got {}", cat.len());
        for p in &cat {
            let u = &p.base_url;
            assert!(
                u.is_empty() || u.starts_with("https://") || u.starts_with("http://localhost"),
                "catalog entry {} must be a public or localhost preset, got {u}",
                p.id
            );
        }
    }

    /// The §8.1 floor, spelled as presence: every preset §5.3's table names
    /// must ship. (The spec's `>= 15` arithmetic counted openrouter as both
    /// shipped and new; only 9 entries are new on top of the 5, so the floor
    /// is 14 and this presence list is the load-bearing guard.)
    #[test]
    fn catalog_ships_every_d1_preset() {
        let ids: Vec<String> = catalog().into_iter().map(|p| p.id).collect();
        for want in [
            "opencode-go", "openrouter", "deepseek", "moonshot", "zhipu-bigmodel",
            "groq", "mistral", "together", "xai", "google-gemini-openai",
        ] {
            assert!(ids.iter().any(|id| id == want), "preset {want} must ship");
        }
    }

    /// §8.1: a raw key over http is a credential leak.
    #[test]
    fn raw_auth_presets_are_https_only() {
        for p in catalog() {
            if p.auth == AuthScheme::Raw {
                assert!(
                    p.base_url.starts_with("https://"),
                    "raw-auth preset {} would send a key over a plain connection: {}",
                    p.id,
                    p.base_url
                );
            }
        }
    }

    /// §5.1: the moment anyone slips a `model`, an `api_key` or any unknown
    /// field into the catalog, deserialization fails, `catalog()` returns
    /// `[]`, and every guard test above fails loudly.
    #[test]
    fn catalog_rejects_unknown_fields() {
        for field in ["model", "api_key", "base_urlx", "headers"] {
            let json = format!(
                r#"{{"providers":[{{"id":"x","label":"x","kind":"openai","base_url":"https://x.test/v1","needs_key":false,"{field}":"smuggled"}}]}}"#
            );
            assert!(
                serde_json::from_str::<Catalog>(&json).is_err(),
                "unknown field {field:?} must fail the whole catalog"
            );
        }
    }

    #[test]
    fn auth_lane_var_wins_over_shared_and_preset() {
        // Lane raw beats a shared bearer, which beats the preset's raw.
        let lane = env(&[
            ("KYMA_LLM_CHAT_PROVIDER", "opencode-go"),
            ("KYMA_LLM_CHAT_AUTH", "raw"),
            ("KYMA_LLM_AUTH", "bearer"),
        ]);
        assert_eq!(lane_settings(&lane, Lane::Chat).auth, AuthScheme::Raw);
        let shared = env(&[("KYMA_LLM_CHAT_PROVIDER", "opencode-go"), ("KYMA_LLM_AUTH", "bearer")]);
        assert_eq!(lane_settings(&shared, Lane::Chat).auth, AuthScheme::Bearer);
        // The utility lane takes the shared var (same pick() rule, no legacy).
        let utility = lane_settings(&env(&[("KYMA_LLM_AUTH", "raw")]), Lane::Utility);
        assert_eq!(utility.auth, AuthScheme::Raw);
    }

    #[test]
    fn invalid_auth_falls_back_to_bearer_without_panicking() {
        let s = lane_settings(&env(&[("KYMA_LLM_CHAT_AUTH", "carries-my-key")]), Lane::Chat);
        assert_eq!(s.auth, AuthScheme::Bearer);
    }

    #[test]
    fn preset_fills_raw_auth_when_env_is_silent() {
        // §0.1 P1/P4: opencode-go carries raw auth and the inference/go base.
        let s = lane_settings(&env(&[("KYMA_LLM_CHAT_PROVIDER", "opencode-go")]), Lane::Chat);
        assert_eq!(s.auth, AuthScheme::Raw);
        assert_eq!(s.base_url, "https://opencode.ai/inference/go/openai/v1");
        assert!(s.preset.as_deref() == Some("opencode-go"));
        // required_headers are UI hints: the preset alone sends no headers.
        assert!(s.extra_headers.is_empty(), "preset required_headers are never auto-sent (§2.3)");
        let preset = catalog().into_iter().find(|p| p.id == "opencode-go").unwrap();
        let hint_names: Vec<&str> = preset.required_headers.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(hint_names, vec!["x-opencode-session", "user-agent"]);
        assert!(preset.required_headers.iter().all(|h| !h.note.is_empty()));
        // The bearer presets stay bearer, byte-for-byte as before.
        let o = lane_settings(&env(&[("KYMA_LLM_CHAT_PROVIDER", "openrouter")]), Lane::Chat);
        assert_eq!(o.auth, AuthScheme::Bearer);
        assert!(o.extra_headers.is_empty());
    }

    #[test]
    fn headers_keep_order_first_duplicate_wins_and_values_may_carry_equals() {
        let s = lane_settings(
            &env(&[
                ("KYMA_LLM_CHAT_BASE_URL", "http://x/v1"),
                (
                    "KYMA_LLM_CHAT_HEADERS",
                    "user-agent=Kyma/1.0 (Chat)\nx-opencode-session=sess=42\nuser-agent=dupe\nBROKEN\n\nKEY=",
                ),
            ]),
            Lane::Chat,
        );
        assert_eq!(
            s.extra_headers,
            vec![
                Header { name: "user-agent".into(), value: "Kyma/1.0 (Chat)".into(), secret: true },
                Header { name: "x-opencode-session".into(), value: "sess=42".into(), secret: true },
                Header { name: "KEY".into(), value: String::new(), secret: true },
            ]
        );
    }

    #[test]
    fn headers_lane_var_wins_over_shared() {
        let e = env(&[
            ("KYMA_LLM_CHAT_BASE_URL", "http://x/v1"),
            ("KYMA_LLM_CHAT_HEADERS", "x-a=lane"),
            ("KYMA_LLM_HEADERS", "x-b=shared"),
        ]);
        let chat = lane_settings(&e, Lane::Chat);
        assert_eq!(chat.extra_headers.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), vec!["x-a"]);
        let utility = lane_settings(&e, Lane::Utility);
        assert_eq!(utility.extra_headers.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), vec!["x-b"]);
    }

    /// The lane side of §6.1/§8.2: the Anthropic lane parses headers like any
    /// other; leaving them out of the wire is `config_from`'s job (mod.rs test).
    #[test]
    fn anthropic_lane_parses_headers_at_the_lane_level() {
        let s = lane_settings(
            &env(&[
                ("KYMA_LLM_PROVIDER", "anthropic"),
                ("ANTHROPIC_API_KEY", "k"),
                ("KYMA_LLM_CHAT_AUTH", "raw"),
                ("KYMA_LLM_CHAT_HEADERS", "x-a=1"),
            ]),
            Lane::Chat,
        );
        assert_eq!(s.kind, WireKind::Anthropic);
        assert_eq!(s.extra_headers.len(), 1, "parsed but never wire-visible");
    }

    #[test]
    fn header_debug_redacts_secret_values() {
        let h = Header { name: "x-opencode-session".into(), value: "sesn-secret-42".into(), secret: true };
        let printed = format!("{h:?}");
        assert!(!printed.contains("sesn-secret-42"), "secret value must never print: {printed}");
        assert!(printed.contains("<redacted>"));
        let open = Header { name: "user-agent".into(), value: "Kyma/1.0".into(), secret: false };
        assert!(format!("{open:?}").contains("Kyma/1.0"));
    }

    // ─── G2 (kyma-engine-borrowings-v0): the context window ───────────

    #[test]
    fn context_window_lane_var_wins_over_shared_and_typo_is_nothing() {
        let e = env(&[
            ("KYMA_LLM_CHAT_CONTEXT_WINDOW", "65536"),
            ("KYMA_LLM_CONTEXT_WINDOW", "131072"),
        ]);
        let s = lane_settings(&e, Lane::Chat);
        assert_eq!(s.context_window, Some(65_536), "the lane var wins");
        // The shared var reaches a lane with no var of its own.
        let u = lane_settings(&env(&[("KYMA_LLM_CONTEXT_WINDOW", "131072")]), Lane::Utility);
        assert_eq!(u.context_window, Some(131_072), "the shared var reaches every lane");
        // The shared var alone reaches every lane.
        let shared = env(&[("KYMA_LLM_CONTEXT_WINDOW", "131072")]);
        assert_eq!(lane_settings(&shared, Lane::Chat).context_window, Some(131_072));
        assert_eq!(lane_settings(&shared, Lane::Utility).context_window, Some(131_072));
        // A typo is the same as nothing set (the lenient posture of MAX_TOKENS).
        let typo = env(&[("KYMA_LLM_CHAT_CONTEXT_WINDOW", "huge")]);
        assert_eq!(lane_settings(&typo, Lane::Chat).context_window, None);
        // Nothing set means None: the budget assumes and labels, never panics.
        assert_eq!(lane_settings(&env(&[]), Lane::Chat).context_window, None);
    }

    #[test]
    fn context_window_of_labels_config_vs_assumed_with_the_fix_path() {
        let said = LaneSettings {
            kind: WireKind::Openai,
            base_url: "http://lane.test/v1".into(),
            model: "m".into(),
            api_key: String::new(),
            max_tokens: DEFAULT_MAX_TOKENS,
            context_window: Some(8_192),
            preset: None,
            auth: AuthScheme::Bearer,
            extra_headers: Vec::new(),
        };
        let (n, src) = context_window_of(&said, None);
        assert_eq!((n, src), (8_192, WindowSource::Config));
        // The saved setup's column counts as config too.
        let quiet = LaneSettings { context_window: None, ..said };
        let (n, src) = context_window_of(&quiet, Some(16_384));
        assert_eq!((n, src), (16_384, WindowSource::Config));
        // Nothing said: the assumed default stands, labeled as assumed, with
        // the fix path naming the lane var and the setup's column.
        let (n, src) = context_window_of(&quiet, None);
        assert_eq!((n, src), (DEFAULT_CONTEXT_WINDOW, WindowSource::Assumed));
        let hint = window_fix_hint(Lane::Chat);
        assert!(hint.contains("KYMA_LLM_CHAT_CONTEXT_WINDOW"), "the hint names the lane var: {hint}");
        assert!(hint.contains("setup's context window"), "the hint names the setup column: {hint}");
    }
}
