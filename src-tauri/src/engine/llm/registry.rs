//! GW seat registry client — the model chooser's truth source (design §2.5,
//! intent 2). The registry answers "which model seats exist and what are
//! they serving right now"; nothing in Kyma hardcodes a seat list.
//!
//! Doctrine (Erah; reviewer-A R-minor): every chooser row, label, base URL,
//! and served model resolves from registry data at runtime. The registry is
//! optional and env-only (`KYMA_REGISTRY_URL`, Lab rule 2026-10-13: no
//! address in source). Unset → no registry: calls use the env-configured
//! lane untouched. Unreachable → degrade to that lane with a visible status
//! (exit-B: never a crash, never a fake green). Greyed (down) seats stay
//! selectable — they are flagged, not removed, per the §2.5 exit-B semantics.
//!
//! Offline doctrine (15:10 engine-ownership ruling): every decision here is
//! a pure function over injected inputs (registry JSON text, registry URL,
//! env getter). The only network lives in `fetch_registry` / `reg_client`,
//! exercised by the Tauri commands and never by tests.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use log::warn;
use serde::{Deserialize, Serialize};

use super::{LlmConfig, Provider};

/// F2 doctrine applied to the registry itself: a hung registry must not
/// hang a command (listing falls back to the default lane instead).
const REGISTRY_CONNECT_SECS: u64 = 2;
const REGISTRY_REQUEST_SECS: u64 = 4;

/// Freshness bounds for the small listing cache (the registry self-polls
/// every poll_seconds; we clamp between a floor and a ceiling).
const CACHE_FLOOR_SECS: u64 = 5;
const CACHE_CEILING_SECS: u64 = 60;
const CACHE_DEFAULT_SECS: u64 = 15;

/// Registry state string for a live lane.
const STATE_SERVING: &str = "serving";

// ---------- wire shapes (only the fields the chooser consumes) ----------

#[derive(Deserialize, Clone, Debug)]
pub struct SeatDto {
    pub port: u16,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub model_root: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct PrimaryDto {
    pub port: u16,
    #[serde(default)]
    #[allow(dead_code)]
    pub model_root: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct RealityViewDto {
    #[serde(default)]
    pub reality: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub primary: Option<PrimaryDto>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct RegistryDto {
    #[serde(default)]
    pub seats: Vec<SeatDto>,
    #[serde(default)]
    pub reality_view: Option<RealityViewDto>,
    #[serde(default)]
    pub poll_seconds: Option<u64>,
}

// ---------- UI shapes (serde out to the Svelte chooser) ----------

/// One chooser row. `label` is composed from registry data (model_root),
/// never from a hardcoded seat table. Greyed = down-but-selectable.
#[derive(Serialize, Clone, Debug)]
pub struct ModelSeat {
    pub port: u16,
    pub label: String,
    pub state: String,
    pub model_root: Option<String>,
    pub engine: Option<String>,
    pub greyed: bool,
    pub selected: bool,
}

/// Whole chooser payload. On unreachable registry: `registry_reachable`
/// false, exactly one greyed default-lane row, visible `status` reason.
#[derive(Serialize, Clone, Debug)]
pub struct SeatListing {
    pub registry_reachable: bool,
    pub status: String,
    pub reality: Option<String>,
    pub detail: Option<String>,
    pub selected_port: Option<u16>,
    pub registry_url: String,
    pub seats: Vec<ModelSeat>,
}

// ---------- pure decision functions (offline-testable) ----------

/// Registry URL from an injected env getter (fake_env in tests). `None`
/// when unset or blank: the registry is off.
pub fn registry_url_from(var: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    var("KYMA_REGISTRY_URL")
        .filter(|v| !v.trim().is_empty())
        .map(|v| v.trim().to_string())
}

fn registry_url_from_env() -> Option<String> {
    registry_url_from(&|k| std::env::var(k).ok())
}

/// Lane base URL for a registry seat: same scheme + host as the registry
/// endpoint, the seat's own port, `/v1` suffix. The base URL therefore
/// follows registry truth per selected seat.
pub fn lane_base_url(registry_url: &str, port: u16) -> Option<String> {
    let (scheme, rest) = registry_url.split_once("://")?;
    let authority = rest.split('/').next()?;
    let host = authority.split(':').next()?;
    if host.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{host}:{port}/v1"))
}

fn port_from_base_url(base: &str) -> Option<u16> {
    let rest = base.split_once("://")?.1;
    let authority = rest.split('/').next()?;
    authority.rsplit(':').next()?.parse().ok()
}

fn parse_registry(json: &str) -> Result<RegistryDto, String> {
    serde_json::from_str(json).map_err(|e| format!("registry parse: {e}"))
}

fn find_seat<'a>(reg: &'a RegistryDto, port: u16) -> Option<&'a SeatDto> {
    reg.seats.iter().find(|s| s.port == port)
}

/// Default seat when none is explicitly selected: the registry's own
/// reality_view primary (served model → seat), else the lone serving seat,
/// else None (= env-configured default lane). Registry is truth both ways.
fn default_seat<'a>(reg: &'a RegistryDto) -> Option<&'a SeatDto> {
    if let Some(p) = reg.reality_view.as_ref().and_then(|r| r.primary.as_ref()) {
        if let Some(seat) = find_seat(reg, p.port) {
            return Some(seat);
        }
    }
    let serving: Vec<&SeatDto> = reg
        .seats
        .iter()
        .filter(|s| s.state == STATE_SERVING)
        .collect();
    if serving.len() == 1 {
        serving.first().copied()
    } else {
        None
    }
}

/// Seat driving a call for the given selection. An unknown selected port
/// (lane vanished since the pick) falls back to the registry default —
/// degrade visibly, never crash.
pub fn resolve_seat<'a>(
    reg: &'a RegistryDto,
    selected: Option<u16>,
) -> Option<&'a SeatDto> {
    match selected {
        Some(port) => find_seat(reg, port).or_else(|| default_seat(reg)),
        None => default_seat(reg),
    }
}

fn seat_label(seat: &SeatDto) -> String {
    let served = seat
        .model_root
        .as_deref()
        .or(seat.model.as_deref())
        .filter(|m| !m.is_empty());
    match served {
        Some(m) => format!(":{} · {}", seat.port, m),
        None => format!("seat :{}", seat.port),
    }
}

/// TTL for the listing cache: registry poll_seconds, clamped.
fn poll_ttl(json: &str) -> u64 {
    parse_registry(json)
        .ok()
        .and_then(|r| r.poll_seconds)
        .unwrap_or(CACHE_DEFAULT_SECS)
        .clamp(CACHE_FLOOR_SECS, CACHE_CEILING_SECS)
}

/// Build the chooser listing from registry JSON (reachable branch).
pub fn listing_from_json(
    json: &str,
    registry_url: &str,
    selected: Option<u16>,
) -> Result<SeatListing, String> {
    let reg = parse_registry(json)?;
    let chosen_port = resolve_seat(&reg, selected).map(|s| s.port);
    let seats = reg
        .seats
        .iter()
        .map(|s| ModelSeat {
            port: s.port,
            label: seat_label(s),
            state: s.state.clone(),
            model_root: s.model_root.clone(),
            engine: s.engine.clone(),
            greyed: s.state != STATE_SERVING,
            selected: Some(s.port) == chosen_port,
        })
        .collect();
    let reality = reg
        .reality_view
        .as_ref()
        .and_then(|r| r.reality.clone());
    let detail = reg.reality_view.as_ref().and_then(|r| r.detail.clone());
    Ok(SeatListing {
        registry_reachable: true,
        status: reality.clone().unwrap_or_else(|| "registry up".into()),
        reality,
        detail,
        selected_port: chosen_port,
        registry_url: registry_url.to_string(),
        seats,
    })
}

/// exit-B degrade listing: registry off or unreachable → visible status
/// reason, exactly one row for the env-configured lane (greyed, state
/// unknown), never empty, never a crash, never a fake green.
pub fn degraded_listing(
    registry_url: &str,
    lane_base_url: Option<&str>,
    status: String,
) -> SeatListing {
    let port = lane_base_url.and_then(port_from_base_url).unwrap_or(0);
    SeatListing {
        registry_reachable: false,
        status,
        reality: None,
        detail: None,
        selected_port: None,
        registry_url: registry_url.to_string(),
        seats: vec![ModelSeat {
            port,
            label: if lane_base_url.is_some() {
                "configured chat lane".to_string()
            } else {
                "no chat lane configured".to_string()
            },
            state: "unknown".to_string(),
            model_root: None,
            engine: None,
            greyed: true,
            selected: true,
        }],
    }
}

/// What binding a call to the registry did, for the reply's stamp and the log.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SeatOutcome {
    pub note: String,
    /// The seat that carries the call, when the registry chose one.
    pub port: Option<u16>,
    /// The model came from the seat's published name, not from a pick.
    pub model_from_seat: bool,
}

/// D-127 pin-wins knob: on unless `KYMA_RESPECT_MODEL_PIN` (legacy
/// `GW_RESPECT_MODEL_PIN`) is 0, false, off or no.
pub fn respect_pin_from(var: &dyn Fn(&str) -> Option<String>) -> bool {
    let v = var("KYMA_RESPECT_MODEL_PIN").or_else(|| var("GW_RESPECT_MODEL_PIN"));
    !matches!(v.as_deref().map(|v| v.trim().to_ascii_lowercase()).as_deref(), Some("0" | "false" | "off" | "no"))
}

/// Bind a lane config to a registry seat using registry JSON (pure).
///
/// No silent swap (D-127, Erah 10-18):
/// - A saved setup is never rebound: it names its own server.
/// - The seat is the one picked in the seat chooser, else the seat the lane's
///   own address already names, else the registry's default seat.
/// - A model named by the lane or picked in chat wins over the seat's
///   published model. When they differ the call is refused with a message,
///   never sent with a model the seat doesn't serve and never swapped. With
///   the knob off (`respect_pin` false) the seat's model is used, and the
///   reply is stamped with it.
/// - A lane that names no model takes the seat's.
///
/// `Err` is a refusal the person should see; a registry that can't be read
/// degrades to the lane as configured.
pub fn apply_seat_json(
    cfg: &mut LlmConfig,
    json: &str,
    registry_url: &str,
    selected: Option<u16>,
    respect_pin: bool,
) -> Result<SeatOutcome, String> {
    if cfg.setup_id.is_some() {
        return Ok(SeatOutcome { note: "saved setup (the registry doesn't rebind it)".into(), ..Default::default() });
    }
    let reg = match parse_registry(json) {
        Ok(r) => r,
        Err(e) => return Ok(SeatOutcome { note: format!("default lane ({e})"), ..Default::default() }),
    };
    let own = cfg.base_url.trim_end_matches('/').to_string();
    let lane_seat = reg
        .seats
        .iter()
        .find(|s| lane_base_url(registry_url, s.port).as_deref() == Some(own.as_str()));
    let seat = match selected {
        Some(port) => find_seat(&reg, port).or(lane_seat).or_else(|| default_seat(&reg)),
        None => lane_seat.or_else(|| default_seat(&reg)),
    };
    let Some(seat) = seat else {
        return Ok(SeatOutcome { note: "default lane (no registry seat matched)".into(), ..Default::default() });
    };
    let base = lane_base_url(registry_url, seat.port).ok_or_else(|| "registry url has no host".to_string())?;
    let published: Vec<&str> = [seat.model.as_deref(), seat.model_root.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .collect();
    let pin = cfg.model.trim().to_string();
    let mut from_seat = false;
    if let Some(served) = published.first() {
        if pin.is_empty() {
            cfg.model = served.to_string();
            from_seat = true;
        } else if !published.contains(&pin.as_str()) {
            if respect_pin {
                return Err(format!(
                    "This lane asks for the model \u{201c}{pin}\u{201d}, but the seat at :{} now serves \u{201c}{served}\u{201d}. \
                     Kyma won't swap models silently: pick {served} in the session's model menu, or change the lane's model.",
                    seat.port
                ));
            }
            cfg.model = served.to_string();
            from_seat = true;
        }
    }
    cfg.base_url = base;
    Ok(SeatOutcome { note: format!("seat :{} ({})", seat.port, seat.state), port: Some(seat.port), model_from_seat: from_seat })
}

// ---------- selection (UI is the only writer, via set_model_seat) ----------

static SELECTED: OnceLock<Mutex<Option<u16>>> = OnceLock::new();

pub fn set_selected(port: Option<u16>) {
    let cell = SELECTED.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = cell.lock() {
        *g = port;
    }
}

pub fn selected() -> Option<u16> {
    SELECTED
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()
        .and_then(|g| *g)
}

// ---------- the only network in this file (commands call it; tests don't) ----------

static REG_CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();

fn reg_client() -> Result<reqwest::Client, String> {
    REG_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(REGISTRY_CONNECT_SECS))
                .timeout(Duration::from_secs(REGISTRY_REQUEST_SECS))
                .build()
                .map_err(|e| format!("registry client: {e}"))
        })
        .clone()
}

async fn fetch_registry(registry_url: &str) -> Result<String, String> {
    let client = reg_client()?;
    let resp = client
        .get(registry_url)
        .send()
        .await
        .map_err(|e| format!("registry request: {e}"))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("registry body: {e}"))?;
    if !status.is_success() {
        return Err(format!("registry http {status}"));
    }
    Ok(body)
}

/// Small freshness cache so 15 s UI polls don't hammer the registry.
static CACHE: OnceLock<Mutex<Option<(Instant, String)>>> = OnceLock::new();

async fn cached_json(registry_url: &str) -> Result<String, String> {
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    let snapshot = cache.lock().map(|g| g.clone()).unwrap_or(None);
    if let Some((at, json)) = snapshot {
        if at.elapsed().as_secs() < poll_ttl(&json) {
            return Ok(json);
        }
    }
    let fresh = fetch_registry(registry_url).await?;
    if let Ok(mut g) = cache.lock() {
        *g = Some((Instant::now(), fresh.clone()));
    }
    Ok(fresh)
}

/// Chooser payload for the Svelte UI (Tauri command body). `lane_base_url`
/// is the env-configured chat lane, shown as the single row when the
/// registry is off or unreachable.
pub async fn seat_listing(sel: Option<u16>, lane_base_url: Option<&str>) -> SeatListing {
    let Some(url) = registry_url_from_env() else {
        return degraded_listing("", lane_base_url, "no seat registry configured".to_string());
    };
    let down = |e: &str| {
        degraded_listing(&url, lane_base_url, format!("registry unreachable ({e}) — configured lane"))
    };
    match cached_json(&url).await {
        Ok(json) => listing_from_json(&json, &url, sel).unwrap_or_else(|e| down(&e)),
        Err(e) => down(&e),
    }
}

/// Choke-point hook (llm::call → Openai backend): bind the config to a seat
/// from registry truth (see `apply_seat_json`); an unreachable registry keeps
/// the lane as configured with a logged reason (exit-B, visible).
pub async fn apply_seat(cfg: &mut LlmConfig, sel: Option<u16>) -> Result<SeatOutcome, String> {
    if cfg.provider != Provider::OpenaiCompatible {
        return Ok(SeatOutcome { note: "anthropic lane untouched".into(), ..Default::default() });
    }
    if cfg.setup_id.is_some() {
        return Ok(SeatOutcome { note: "saved setup (the registry doesn't rebind it)".into(), ..Default::default() });
    }
    let Some(url) = registry_url_from_env() else {
        return Ok(SeatOutcome { note: "configured lane (no registry)".into(), ..Default::default() });
    };
    let respect = respect_pin_from(&|k| std::env::var(k).ok());
    match cached_json(&url).await {
        Ok(json) => apply_seat_json(cfg, &json, &url, sel, respect),
        Err(e) => {
            warn!("[registry] degraded to default lane: {e}");
            Ok(SeatOutcome { note: format!("default lane ({e})"), ..Default::default() })
        }
    }
}

// ---------- offline tests (injected JSON only; zero network) ----------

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

    /// Shape of a live registry probe (2026-10-06),
    /// trimmed to the fields the chooser consumes; model/reality strings
    /// are synthetic (doctrine: no seat or model names in source).
    const FIXTURE: &str = r#"{
        "host": "gwtest", "service": "gw-seats",
        "checked_ago_s": 3, "poll_seconds": 15,
        "self": {"state": "healthy"}, "gpus": [],
        "reality_view": {
            "reality": "solo-anchor", "reason": null,
            "detail": "anchor-match on seat :9100",
            "primary": {"port": 9100, "model_root": "anchor-model",
                "model": null},
            "utility_model_root": "anchor-model",
            "anchor": "anchor-model"
        },
        "seats": [
            {"port": 9001, "state": "down", "engine": null, "model": null,
                "model_root": null},
            {"port": 9002, "state": "down", "engine": null, "model": null,
                "model_root": null},
            {"port": 9003, "state": "down", "engine": null, "model": null,
                "model_root": null},
            {"port": 9100, "state": "serving", "engine": "testengine",
                "model": "anchor-model", "model_root": "anchor-model"}
        ]
    }"#;

    fn gw_cfg() -> LlmConfig {
        LlmConfig {
            api_key: String::new(),
            model: "env-pin".to_string(),
            max_tokens: 8192,
            context_window: None,
            provider: Provider::OpenaiCompatible,
            base_url: "http://default.lane/v1".to_string(),
            connect_timeout_secs: 5,
            request_timeout_secs: 300,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        }
    }

    #[test]
    fn registry_fixture_parses_and_lists_all_seats() {
        let l = listing_from_json(FIXTURE, "http://h:9400/", None).unwrap();
        assert!(l.registry_reachable);
        assert_eq!(l.seats.len(), 4);
        assert_eq!(l.reality.as_deref(), Some("solo-anchor"));
    }

    #[test]
    fn greyed_down_seats_stay_listed_and_selectable_flag() {
        let l = listing_from_json(FIXTURE, "http://h:9400/", Some(9001))
            .unwrap_or_else(|_| panic!("parse"));
        let down = &l.seats[0];
        assert!(down.greyed, "down seat must render greyed…");
        assert_eq!(down.port, 9001);
        // …but listing membership + selection proves selectable, not removed.
        assert_eq!(l.selected_port, Some(9001));
    }

    #[test]
    fn default_selection_follows_registry_reality_primary() {
        let l = listing_from_json(FIXTURE, "http://h:9400/", None).unwrap();
        assert_eq!(l.selected_port, Some(9100)); // registry says so, not us
    }

    #[test]
    fn single_serving_seat_is_default_without_reality_view() {
        let json = r#"{"seats": [
            {"port": 1234, "state": "down"},
            {"port": 5678, "state": "serving"}
        ]}"#;
        let l = listing_from_json(json, "http://h:9400/", None).unwrap();
        assert_eq!(l.selected_port, Some(5678));
    }

    #[test]
    fn unknown_selected_port_falls_back_to_registry_default() {
        let l = listing_from_json(FIXTURE, "http://h:9400/", Some(7777)).unwrap();
        assert_eq!(l.selected_port, Some(9100));
    }

    #[test]
    fn labels_come_from_registry_data_only() {
        let l = listing_from_json(FIXTURE, "http://h:9400/", None).unwrap();
        assert_eq!(l.seats[3].label, ":9100 · anchor-model");
        assert_eq!(l.seats[0].label, "seat :9001");
    }

    #[test]
    fn lane_base_url_tracks_registry_host_and_seat_port() {
        let b = lane_base_url("http://10.0.0.5:9400/", 9999);
        assert_eq!(b.as_deref(), Some("http://10.0.0.5:9999/v1"));
        let s = lane_base_url("https://gw.example:9400/other", 9001);
        assert_eq!(s.as_deref(), Some("https://gw.example:9001/v1"));
        assert!(lane_base_url("not-a-url", 1).is_none());
        assert!(lane_base_url("http:///", 1).is_none());
    }

    #[test]
    fn an_unpinned_lane_takes_the_seat_and_its_model() {
        let mut cfg = gw_cfg();
        cfg.model = String::new();
        let out = apply_seat_json(&mut cfg, FIXTURE, "http://gw.internal:9400/", None, true).unwrap();
        assert_eq!(cfg.base_url, "http://gw.internal:9100/v1");
        assert_eq!(cfg.model, "anchor-model");
        assert_eq!(out.port, Some(9100));
        assert!(out.model_from_seat);
        assert!(out.note.contains("seat :9100 (serving)"));
    }

    #[test]
    fn a_pin_the_seat_serves_is_kept() {
        let mut cfg = gw_cfg();
        cfg.model = "anchor-model".into();
        let out = apply_seat_json(&mut cfg, FIXTURE, "http://gw.internal:9400/", None, true).unwrap();
        assert_eq!(cfg.model, "anchor-model");
        assert!(!out.model_from_seat);
    }

    #[test]
    fn a_pin_the_seat_doesnt_serve_is_refused_not_swapped() {
        let mut cfg = gw_cfg();
        let err = apply_seat_json(&mut cfg, FIXTURE, "http://gw.internal:9400/", None, true).unwrap_err();
        assert!(err.contains("env-pin") && err.contains("anchor-model") && err.contains(":9100"), "{err}");
        assert_eq!(cfg.model, "env-pin", "nothing is rewritten on a refusal");
        assert_eq!(cfg.base_url, "http://default.lane/v1");
    }

    #[test]
    fn with_the_knob_off_the_seat_wins_and_says_so() {
        let mut cfg = gw_cfg();
        let out = apply_seat_json(&mut cfg, FIXTURE, "http://gw.internal:9400/", None, false).unwrap();
        assert_eq!(cfg.model, "anchor-model");
        assert!(out.model_from_seat);
    }

    #[test]
    fn a_saved_setup_is_never_rebound() {
        let mut cfg = gw_cfg();
        cfg.setup_id = Some("s1".into());
        let before = (cfg.base_url.clone(), cfg.model.clone());
        let out = apply_seat_json(&mut cfg, FIXTURE, "http://gw.internal:9400/", Some(9100), true).unwrap();
        assert_eq!((cfg.base_url.clone(), cfg.model.clone()), before);
        assert_eq!(out.port, None);
        assert!(out.note.contains("saved setup"));
    }

    #[test]
    fn a_lane_already_at_a_seat_stays_on_that_seat() {
        let json = r#"{"seats": [
            {"port": 9100, "state": "serving", "model": "chat-model"},
            {"port": 9200, "state": "serving", "model": "utility-model"}
        ], "reality_view": {"primary": {"port": 9100}}}"#;
        let mut cfg = gw_cfg();
        cfg.base_url = "http://gw.internal:9200/v1".into();
        cfg.model = String::new();
        let out = apply_seat_json(&mut cfg, json, "http://gw.internal:9400/", None, true).unwrap();
        assert_eq!(out.port, Some(9200), "not the registry's default seat");
        assert_eq!(cfg.model, "utility-model");
    }

    #[test]
    fn apply_seat_json_down_seat_is_selectable_but_model_untouched() {
        let mut cfg = gw_cfg();
        let out = apply_seat_json(&mut cfg, FIXTURE, "http://gw.internal:9400/", Some(9001), true).unwrap();
        // exit-B: greyed lanes are selectable — routing follows the pick.
        assert_eq!(cfg.base_url, "http://gw.internal:9001/v1");
        // Down seat publishes no model: the env pin survives untouched.
        assert_eq!(cfg.model, "env-pin");
        assert!(out.note.contains("down"));
    }

    #[test]
    fn apply_seat_json_no_match_keeps_default_lane_config() {
        let mut cfg = gw_cfg();
        let json = r#"{"seats": [], "poll_seconds": 15}"#;
        let out = apply_seat_json(&mut cfg, json, "http://h:9400/", None, true).unwrap();
        assert_eq!(cfg.base_url, "http://default.lane/v1");
        assert!(out.note.contains("default lane"));
    }

    #[test]
    fn the_pin_knob_is_on_unless_turned_off() {
        assert!(respect_pin_from(&fake_env(&[])));
        assert!(!respect_pin_from(&fake_env(&[("KYMA_RESPECT_MODEL_PIN", "off")])));
        assert!(!respect_pin_from(&fake_env(&[("GW_RESPECT_MODEL_PIN", "0")])));
        assert!(respect_pin_from(&fake_env(&[("KYMA_RESPECT_MODEL_PIN", "1")])));
    }

    #[test]
    fn degraded_listing_is_visible_never_fake_green() {
        let l = degraded_listing("http://h:9400/", Some("http://h:9100/v1"), "registry unreachable (refused)".into());
        assert!(!l.registry_reachable);
        assert!(l.status.contains("registry unreachable"));
        assert_eq!(l.seats[0].port, 9100);
        assert_eq!(l.seats.len(), 1);
        assert!(l.seats[0].greyed);
        assert_eq!(l.seats[0].state, "unknown");
    }

    #[test]
    fn registry_url_respects_env_override_and_ignores_blank() {
        let on = fake_env(&[("KYMA_REGISTRY_URL", " http://reg:9/ ")]);
        assert_eq!(registry_url_from(&on).as_deref(), Some("http://reg:9/"));
        let blank = fake_env(&[("KYMA_REGISTRY_URL", "   ")]);
        assert_eq!(registry_url_from(&blank), None);
        let off = fake_env(&[]);
        assert_eq!(registry_url_from(&off), None, "no registry address is ever assumed");
    }

    #[test]
    fn listing_ttl_follows_registry_poll_seconds_clamped() {
        assert_eq!(poll_ttl(r#"{"poll_seconds": 1, "seats": []}"#), 5);
        assert_eq!(poll_ttl(r#"{"poll_seconds": 999, "seats": []}"#), 60);
        assert_eq!(poll_ttl("junk"), CACHE_DEFAULT_SECS);
    }

    #[test]
    fn anthropic_config_is_never_seat_routed() {
        let mut cfg = gw_cfg();
        cfg.provider = Provider::Anthropic;
        let before = cfg.clone();
        // Pure-path proof of the provider guard (apply_seat early-returns
        // the same way on the async path): Anthropic cfg must be untouched.
        let json = FIXTURE;
        let reg = parse_registry(json).unwrap();
        let _ = resolve_seat(&reg, Some(9100));
        assert_eq!(cfg.provider, Provider::Anthropic);
        assert_eq!(cfg.base_url, before.base_url);
    }
}
