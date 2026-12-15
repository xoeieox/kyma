//! Connect and validate (r2 §4.5): a render slot is checked before anything
//! is submitted to it, and says plainly what it found. Nothing in Kyma starts
//! a process: "raise" is a request the operator sees, and a backend that is
//! down but raisable parks the job instead of failing it.
//!
//! Slot settings are env-style, as the model lanes are: `KYMA_RENDER_<SLOT>_KIND`,
//! `_URL`, `_AUTH` (a secret; read from the environment only, never stored or
//! hashed), `_RAISABLE`. A slot saved from the panel keeps kind, URL and
//! raisable in `render.db`; the environment wins when it sets one.

use std::path::Path;
use std::time::Duration;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::contract::{Refusal, R};
use super::store;

pub const DEFAULT_SLOT: &str = "default";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub id: String,
    /// `stub` (no model: draws colour blocks, for trying the flow) or `comfyui`.
    pub kind: String,
    pub url: String,
    pub raisable: bool,
    pub checkpoint: String,
    /// The stub's pretend render time.
    pub stub_delay_ms: u64,
    #[serde(skip)]
    pub auth: Option<String>,
}

impl Slot {
    /// Kind, URL, the *name* of the auth variable, raisable. The secret is not hashed.
    pub fn config_hash(&self) -> String {
        let key = if self.auth.is_some() { format!("KYMA_RENDER_{}_AUTH", self.id.to_uppercase()) } else { String::new() };
        format!("{:x}", Sha256::digest(format!("{}|{}|{}|{}", self.kind, self.url, key, self.raisable).as_bytes()))
    }
    pub fn is_loopback(&self) -> bool {
        let u = self.url.to_lowercase();
        let host = u.split("://").nth(1).unwrap_or(&u).split(['/', ':']).next().unwrap_or("");
        matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1" | "")
    }
}

pub fn save_slot(dir: &Path, s: &Slot) -> Result<(), String> {
    if !matches!(s.kind.as_str(), "stub" | "comfyui") {
        return Err(format!("A render slot is stub or comfyui, not {}.", s.kind));
    }
    let conn = store::open(dir)?;
    conn.execute(
        "INSERT INTO slot_config (slot_id, kind, url, raisable, checkpoint, stub_delay_ms) VALUES (?1,?2,?3,?4,?5,?6)
         ON CONFLICT(slot_id) DO UPDATE SET kind=excluded.kind, url=excluded.url, raisable=excluded.raisable, checkpoint=excluded.checkpoint, stub_delay_ms=excluded.stub_delay_ms",
        params![s.id, s.kind, s.url.trim(), s.raisable as i64, s.checkpoint.trim(), s.stub_delay_ms as i64],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// The slot as configured: the panel's saved values, then the environment over them.
pub fn load_slot(dir: &Path, id: &str) -> Option<Slot> {
    let conn = store::open(dir).ok()?;
    let saved: Option<Slot> = conn
        .query_row("SELECT kind, url, raisable, checkpoint, stub_delay_ms FROM slot_config WHERE slot_id = ?1", params![id], |r| {
            Ok(Slot { id: id.to_string(), kind: r.get(0)?, url: r.get(1)?, raisable: r.get::<_, i64>(2)? != 0, checkpoint: r.get(3)?, stub_delay_ms: r.get::<_, i64>(4)? as u64, auth: None })
        })
        .optional()
        .ok()
        .flatten();
    let env = |k: &str| std::env::var(format!("KYMA_RENDER_{}_{k}", id.to_uppercase())).ok().filter(|v| !v.trim().is_empty());
    if saved.is_none() && env("KIND").is_none() {
        return None;
    }
    let mut s = saved.unwrap_or(Slot { id: id.to_string(), kind: "comfyui".into(), url: String::new(), raisable: false, checkpoint: String::new(), stub_delay_ms: 0, auth: None });
    if let Some(k) = env("KIND") {
        s.kind = k;
    }
    if let Some(u) = env("URL") {
        s.url = u;
    }
    if let Some(r) = env("RAISABLE") {
        s.raisable = r == "1" || r.eq_ignore_ascii_case("true");
    }
    s.auth = env("AUTH");
    Some(s)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Validation {
    pub slot_id: String,
    pub config_hash: String,
    /// `ok`, `down-but-raisable`, `dead`.
    pub state: String,
    pub reason: String,
    pub at: String,
}

fn client_for(slot: &Slot) -> Result<reqwest::Client, String> {
    let mut b = reqwest::Client::builder().timeout(Duration::from_secs(5));
    if slot.is_loopback() {
        b = b.no_proxy();
    }
    b.build().map_err(|e| e.to_string())
}

fn record(dir: &Path, v: &Validation) -> Result<(), String> {
    let conn = store::open(dir)?;
    conn.execute("INSERT INTO slot_validation (slot_id, config_hash, state, reason, at) VALUES (?1,?2,?3,?4,?5)", params![v.slot_id, v.config_hash, v.state, v.reason, v.at]).map_err(|e| e.to_string())?;
    Ok(())
}

/// Probe the slot once (5 s, no retries here) and keep what it found.
pub async fn validate(dir: &Path, slot: &Slot) -> Result<Validation, String> {
    let (state, reason): (&str, String) = if slot.kind == "stub" {
        ("ok", "the test backend: no model, no network".into())
    } else {
        let url = format!("{}/system_stats", slot.url.trim_end_matches('/'));
        let client = client_for(slot)?;
        let mut rq = client.get(&url);
        if let Some(a) = &slot.auth {
            rq = match a.split_once(':') {
                Some((h, v)) if !a.starts_with("Bearer ") => rq.header(h.trim(), v.trim()),
                _ => rq.header("Authorization", a.as_str()),
            };
        }
        match rq.send().await {
            Ok(r) if r.status().as_u16() == 401 || r.status().as_u16() == 403 => ("dead", "auth-rejected".into()),
            Ok(r) if r.status().is_success() => match r.json::<serde_json::Value>().await {
                Ok(j) if j.get("system").is_some() || j.get("devices").is_some() => ("ok", "a ComfyUI server answered".into()),
                _ => ("dead", "not-a-comfyui-server".into()),
            },
            Ok(r) => ("dead", format!("http-{}", r.status().as_u16())),
            Err(_) if slot.raisable => ("down-but-raisable", "unreachable".into()),
            Err(_) => ("dead", "unreachable".into()),
        }
    };
    let v = Validation { slot_id: slot.id.clone(), config_hash: slot.config_hash(), state: state.into(), reason, at: chrono::Utc::now().to_rfc3339() };
    record(dir, &v)?;
    Ok(v)
}

pub fn latest(dir: &Path, slot_id: &str) -> Option<Validation> {
    let conn = store::open(dir).ok()?;
    conn.query_row("SELECT slot_id, config_hash, state, reason, at FROM slot_validation WHERE slot_id = ?1 ORDER BY rowid DESC LIMIT 1", params![slot_id], |r| {
        Ok(Validation { slot_id: r.get(0)?, config_hash: r.get(1)?, state: r.get(2)?, reason: r.get(3)?, at: r.get(4)? })
    })
    .optional()
    .ok()
    .flatten()
}

/// The person says it is fine to send descriptions to this (non-loopback) backend.
pub fn ack_egress(dir: &Path, slot: &Slot) -> Result<(), String> {
    let conn = store::open(dir)?;
    conn.execute("INSERT INTO egress_ack (slot_id, config_hash, at) VALUES (?1,?2,?3)", params![slot.id, slot.config_hash(), chrono::Utc::now().to_rfc3339()]).map_err(|e| e.to_string())?;
    Ok(())
}

fn acked(dir: &Path, slot: &Slot) -> bool {
    store::open(dir)
        .ok()
        .and_then(|c| c.query_row("SELECT 1 FROM egress_ack WHERE slot_id = ?1 AND config_hash = ?2", params![slot.id, slot.config_hash()], |_| Ok(())).optional().ok().flatten())
        .is_some()
}

/// Record that someone asked for the backend to be raised. Nothing starts.
pub fn raise_request(dir: &Path, slot_id: &str) -> Result<(), String> {
    let conn = store::open(dir)?;
    conn.execute("INSERT INTO raise_request (slot_id, at) VALUES (?1,?2)", params![slot_id, chrono::Utc::now().to_rfc3339()]).map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub enum Gate {
    Pass,
    /// Down, but the operator can raise it: the job waits.
    Park,
}

/// Called before any submit.
pub fn gate(dir: &Path, slot: &Slot) -> R<Gate> {
    if slot.kind == "stub" {
        return Ok(Gate::Pass);
    }
    let Some(v) = latest(dir, &slot.id) else {
        return Err(Refusal::new("never-validated", "This render slot has never been checked. Connect and validate it first."));
    };
    if v.config_hash != slot.config_hash() {
        return Err(Refusal::new("validation-stale", "The slot's settings changed since it was last checked. Validate again."));
    }
    if !slot.is_loopback() && !acked(dir, slot) {
        return Err(Refusal::new("egress-unconfirmed", "This backend is on another computer. Confirm before sending a character's description to it."));
    }
    match v.state.as_str() {
        "ok" => Ok(Gate::Pass),
        "down-but-raisable" => Ok(Gate::Park),
        _ => Err(Refusal::later("backend-dead", format!("{}: the render backend can't be reached.", v.reason))),
    }
}
