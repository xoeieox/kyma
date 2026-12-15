//! Agent to character (D-312 to D-317). A card compiled from an outside agent
//! carries a source stamp in `data.extensions.kyma.source`; Kyma knows nothing
//! else about the agent or its framework. The stamp's `agent_id` is the
//! character's identity across recompiles, never its name.
//!
//! A recompile is a new version only when the material differs (D-317): the
//! incoming card is compared with the character's source version after
//! canonical normalization, leaving out the stamp, the dates, the card's own
//! version label and the spec envelope. Nothing differs: Kyma notes the check
//! and makes no version. Anything differs, a name alone included: a new
//! version on the same lineage, with the changed fields named.

use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The stamp a compiler writes. `agent_id` and `rev` are required; the rest is
/// carried as given. `rev` is opaque (a git sha, a date, anything).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentSource {
    pub agent_id: String,
    pub rev: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compiled_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compiler: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compiler_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_sha256: Option<String>,
}

/// library.db: one row per recompile check, so "checked against rev X,
/// unchanged" is on record (D-317).
pub const SCHEMA_AGENT: &str = "
CREATE TABLE IF NOT EXISTS agent_check (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    agent_id TEXT NOT NULL,
    rev TEXT NOT NULL,
    character_id TEXT NOT NULL,
    outcome TEXT NOT NULL,
    changed TEXT NOT NULL DEFAULT '[]',
    checked_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS agent_check_agent ON agent_check(agent_id);
";

fn body(card: &Value) -> Option<&Value> {
    if card.get("spec").is_some() {
        card.get("data").filter(|d| d.is_object())
    } else {
        Some(card).filter(|c| c.is_object())
    }
}

/// The stamp a card carries, if it has a usable one.
pub fn source_of(card: &Value) -> Option<AgentSource> {
    let raw = body(card)?.get("extensions")?.get("kyma")?.get("source")?.clone();
    let s: AgentSource = serde_json::from_value(raw).ok()?;
    (!s.agent_id.trim().is_empty() && !s.rev.trim().is_empty()).then_some(s)
}

/// Keys of a card body that are labels or bookkeeping, not material (CCv3
/// `source` is the list of where a card came from).
const NOT_MATERIAL: &[&str] = &["creation_date", "modification_date", "character_version", "source"];

/// The part of a card that counts as material, for comparison.
pub fn material(card: &Value) -> Value {
    let Some(b) = body(card).and_then(Value::as_object) else { return Value::Null };
    let mut m: Map<String, Value> = b.clone();
    for k in NOT_MATERIAL {
        m.remove(*k);
    }
    if let Some(ext) = m.get_mut("extensions").and_then(Value::as_object_mut) {
        if let Some(k) = ext.get_mut("kyma").and_then(Value::as_object_mut) {
            k.remove("source");
            if k.is_empty() {
                ext.remove("kyma");
            }
        }
    }
    if m.get("extensions").and_then(Value::as_object).is_some_and(Map::is_empty) {
        m.remove("extensions");
    }
    // Empty strings and empty lists say nothing; a compiler may write or omit them.
    m.retain(|_, v| !matches!(v, Value::String(s) if s.is_empty()) && !matches!(v, Value::Array(a) if a.is_empty()));
    Value::Object(m)
}

/// Canonical JSON: object keys sorted, no whitespace (RFC 8785 in spirit;
/// numbers as serde_json writes them).
pub fn canonical(v: &Value) -> String {
    fn sorted(v: &Value) -> Value {
        match v {
            Value::Object(m) => {
                let b: BTreeMap<&String, Value> = m.iter().map(|(k, v)| (k, sorted(v))).collect();
                let mut out = Map::new();
                for (k, v) in b {
                    out.insert(k.clone(), v);
                }
                Value::Object(out)
            }
            Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
            other => other.clone(),
        }
    }
    let mut out = String::new();
    write_canonical(&sorted(v), &mut out);
    out
}

fn write_canonical(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String((*k).clone()).to_string());
                out.push(':');
                write_canonical(&m[*k], out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(x, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

fn entry_name(e: &Value, i: usize) -> String {
    let s = |k: &str| e.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    s("comment")
        .or_else(|| s("name"))
        .or_else(|| e.get("keys").and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| format!("entry {}", i + 1))
}

fn book_entries(m: &Value) -> Vec<(String, String)> {
    let Some(entries) = m.get("character_book").and_then(|b| b.get("entries")) else { return Vec::new() };
    let list: Vec<&Value> = match entries {
        Value::Array(a) => a.iter().collect(),
        Value::Object(o) => o.values().collect(),
        _ => Vec::new(),
    };
    list.iter().enumerate().map(|(i, e)| (entry_name(e, i), canonical(e))).collect()
}

/// Whether `incoming` is the card `head` already is, as Kyma exports it:
/// the same material once Kyma's own `extensions.kyma` block (written on
/// export: version, parent, details) is set aside on both sides.
pub fn same_as_version(head: &Value, incoming: &Value) -> bool {
    let strip = |v: &Value| {
        let mut m = material(v);
        if let Some(ext) = m.get_mut("extensions").and_then(Value::as_object_mut) {
            ext.remove("kyma");
            if ext.is_empty() {
                m.as_object_mut().map(|o| o.remove("extensions"));
            }
        }
        canonical(&m)
    };
    strip(head) == strip(incoming)
}

/// What differs between two cards' material, in plain words: field names,
/// `lore added: X`, `lore changed: X`, `lore removed: X`. Empty: same material.
pub fn diff(old: &Value, new: &Value) -> Vec<String> {
    let (a, b) = (material(old), material(new));
    if canonical(&a) == canonical(&b) {
        return Vec::new();
    }
    let empty = Map::new();
    let (ao, bo) = (a.as_object().unwrap_or(&empty), b.as_object().unwrap_or(&empty));
    let mut keys: Vec<&String> = ao.keys().chain(bo.keys()).collect();
    keys.sort();
    keys.dedup();
    let mut out = Vec::new();
    for k in keys {
        let (x, y) = (ao.get(k), bo.get(k));
        if x.map(canonical) == y.map(canonical) {
            continue;
        }
        if k == "character_book" {
            let (ea, eb) = (book_entries(&a), book_entries(&b));
            let mut any = false;
            for (n, t) in &eb {
                match ea.iter().find(|(m, _)| m == n) {
                    None => out.push(format!("lore added: {n}")),
                    Some((_, s)) if s != t => out.push(format!("lore changed: {n}")),
                    _ => continue,
                }
                any = true;
            }
            for (n, _) in &ea {
                if !eb.iter().any(|(m, _)| m == n) {
                    out.push(format!("lore removed: {n}"));
                    any = true;
                }
            }
            if !any {
                out.push("lorebook settings".to_string());
            }
        } else if k == "extensions" {
            let (xa, xb) = (x.and_then(Value::as_object).unwrap_or(&empty), y.and_then(Value::as_object).unwrap_or(&empty));
            let mut ek: Vec<&String> = xa.keys().chain(xb.keys()).collect();
            ek.sort();
            ek.dedup();
            for e in ek {
                if xa.get(e).map(canonical) != xb.get(e).map(canonical) {
                    out.push(format!("extensions.{e}"));
                }
            }
        } else {
            out.push(k.clone());
        }
    }
    out.sort();
    out
}

/// The active character this agent already is, if any: its newest active row
/// whose card carries the same `agent_id`.
pub fn current_of(conn: &Connection, agent_id: &str) -> Result<Option<(String, String)>, String> {
    let mut st = conn
        .prepare(
            "SELECT id, card_json FROM character WHERE status = 'active'
             AND (json_extract(card_json, '$.data.extensions.kyma.source.agent_id') = ?1
               OR json_extract(card_json, '$.extensions.kyma.source.agent_id') = ?1)
             ORDER BY created_at DESC LIMIT 1",
        )
        .map_err(|e| e.to_string())?;
    st.query_row(params![agent_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .optional()
        .map_err(|e| e.to_string())
}

/// The character's source version: walking back from `id`, the first row that
/// came in from outside (not a version saved in Kyma). `None` if none.
pub fn source_row(conn: &Connection, id: &str) -> Result<Option<(String, String)>, String> {
    let mut at = Some(id.to_string());
    let mut hops = 0;
    while let Some(cur) = at {
        let row: Option<(String, String, Option<String>)> = conn
            .query_row("SELECT source_format, card_json, parent_id FROM character WHERE id = ?1", params![cur], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((fmt, json, parent)) = row else { return Ok(None) };
        if fmt != "kyma" {
            return Ok(Some((cur, json)));
        }
        hops += 1;
        if hops > 10_000 {
            return Ok(None);
        }
        at = parent;
    }
    Ok(None)
}

pub fn record_check(conn: &Connection, s: &AgentSource, character_id: &str, outcome: &str, changed: &[String]) -> Result<(), String> {
    conn.execute(
        "INSERT INTO agent_check (agent_id, rev, character_id, outcome, changed, checked_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![s.agent_id, s.rev, character_id, outcome, serde_json::to_string(changed).unwrap_or_default(), chrono::Utc::now().to_rfc3339()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// One recorded check, newest first in [`checks_of`].
#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub rev: String,
    pub character_id: String,
    pub outcome: String,
    pub changed: Vec<String>,
    pub checked_at: String,
}

pub fn checks_of(conn: &Connection, agent_id: &str) -> Result<Vec<Check>, String> {
    let mut st = conn
        .prepare("SELECT rev, character_id, outcome, changed, checked_at FROM agent_check WHERE agent_id = ?1 ORDER BY id DESC")
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map(params![agent_id], |r| {
            let changed: String = r.get(3)?;
            Ok(Check {
                rev: r.get(0)?,
                character_id: r.get(1)?,
                outcome: r.get(2)?,
                changed: serde_json::from_str(&changed).unwrap_or_default(),
                checked_at: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

// ───────────────────────── carry-over (D-313) ─────────────────────────

/// library.db: per agent, whether its character's Kyma edits carry over a
/// recompile (`on` / `off`; no row: the Settings default).
pub const SCHEMA_AGENT_LINK: &str = "
CREATE TABLE IF NOT EXISTS agent_link (
    agent_id TEXT PRIMARY KEY,
    carry_over TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS held_state (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    character_root TEXT NOT NULL,
    text TEXT NOT NULL,
    session_id TEXT,
    source TEXT NOT NULL,
    set_at TEXT NOT NULL,
    released_at TEXT,
    release_of INTEGER
);
CREATE INDEX IF NOT EXISTS held_state_root ON held_state(character_root);
";

/// The Settings default for carrying Kyma edits over a recompile.
pub const CARRY_DEFAULT_KEY: &str = "agent.carry_over";

/// Does this agent's character carry its Kyma edits over a recompile?
pub fn carries(conn: &Connection, agent_id: &str) -> bool {
    let own: Option<String> = conn
        .query_row("SELECT carry_over FROM agent_link WHERE agent_id = ?1", params![agent_id], |r| r.get(0))
        .optional()
        .ok()
        .flatten();
    match own.as_deref() {
        Some(v) => v == "on",
        None => crate::engine::settings::get(conn, CARRY_DEFAULT_KEY).as_deref() == Some("on"),
    }
}

/// Set one agent's choice; `None` goes back to the Settings default.
pub fn set_carries(conn: &Connection, agent_id: &str, on: Option<bool>) -> Result<(), String> {
    match on {
        Some(v) => conn.execute(
            "INSERT INTO agent_link (agent_id, carry_over) VALUES (?1, ?2) ON CONFLICT(agent_id) DO UPDATE SET carry_over = excluded.carry_over",
            params![agent_id, if v { "on" } else { "off" }],
        ),
        None => conn.execute("DELETE FROM agent_link WHERE agent_id = ?1", params![agent_id]),
    }
    .map(|_| ())
    .map_err(|e| e.to_string())
}

fn entries_by_name(m: &Value) -> Vec<(String, Value)> {
    let Some(entries) = m.get("character_book").and_then(|b| b.get("entries")) else { return Vec::new() };
    let list: Vec<&Value> = match entries {
        Value::Array(a) => a.iter().collect(),
        Value::Object(o) => o.values().collect(),
        _ => Vec::new(),
    };
    list.iter().enumerate().map(|(i, e)| (entry_name(e, i), (*e).clone())).collect()
}

/// What a carried-over version looks like (D-313): the incoming card, with
/// each field and lore entry the person changed in Kyma (head against its
/// source) put back on top. Where the recompile changed the same thing, the
/// Kyma edit is kept and the field is named in `conflicts`; nothing is
/// merged silently. Returns (card, carried, conflicts).
pub fn carry_edits(source: &Value, head: &Value, incoming: &Value) -> (Value, Vec<String>, Vec<String>) {
    let (src, hd, inc) = (material(source), material(head), material(incoming));
    let empty = Map::new();
    let (so, ho, io) = (src.as_object().unwrap_or(&empty), hd.as_object().unwrap_or(&empty), inc.as_object().unwrap_or(&empty));
    let mut out = incoming.clone();
    let (mut carried, mut conflicts) = (Vec::new(), Vec::new());
    let mut keys: Vec<&String> = so.keys().chain(ho.keys()).collect();
    keys.sort();
    keys.dedup();
    let Some(body) = (if out.get("spec").is_some() { out.get_mut("data") } else { Some(&mut out) }).and_then(Value::as_object_mut) else {
        return (incoming.clone(), carried, conflicts);
    };
    for k in keys {
        if k == "extensions" {
            continue;
        }
        let (s, h, i) = (so.get(k), ho.get(k), io.get(k));
        if s.map(canonical) == h.map(canonical) {
            continue;
        }
        if k == "character_book" {
            // Entry by entry, so a lore edit and a recompile's new entries both stand.
            let (se, he) = (entries_by_name(&src), entries_by_name(&hd));
            let mut ie = entries_by_name(&inc);
            let ie_src: Vec<(String, String)> = ie.iter().map(|(n, e)| (n.clone(), canonical(e))).collect();
            let mut names: Vec<&String> = se.iter().map(|(n, _)| n).chain(he.iter().map(|(n, _)| n)).collect();
            names.sort();
            names.dedup();
            for n in names {
                let (a, b) = (se.iter().find(|(m, _)| m == n).map(|(_, e)| canonical(e)), he.iter().find(|(m, _)| m == n).map(|(_, e)| e.clone()));
                if a == b.as_ref().map(canonical) {
                    continue;
                }
                let theirs = ie_src.iter().find(|(m, _)| m == n).map(|(_, e)| e.clone());
                if theirs != a {
                    conflicts.push(format!("lore: {n}"));
                }
                ie.retain(|(m, _)| m != n);
                if let Some(e) = b {
                    ie.push((n.clone(), e));
                }
                carried.push(format!("lore: {n}"));
            }
            let book = body.entry("character_book").or_insert_with(|| serde_json::json!({}));
            if let Some(bo) = book.as_object_mut() {
                bo.insert("entries".into(), Value::Array(ie.into_iter().map(|(_, e)| e).collect()));
            }
            continue;
        }
        if i.map(canonical) != s.map(canonical) {
            conflicts.push(k.clone());
        }
        match h {
            Some(v) => body.insert(k.clone(), v.clone()),
            None => body.remove(k),
        };
        carried.push(k.clone());
    }
    (out, carried, conflicts)
}

/// The fields and lore entries where this version differs from its source
/// (a marked divergence, D-313). Empty for an unedited or an unstamped card.
pub fn diverged(conn: &Connection, id: &str, card: &Value) -> Vec<String> {
    if source_of(card).is_none() {
        return Vec::new();
    }
    match source_row(conn, id) {
        Ok(Some((sid, json))) if sid != id => serde_json::from_str::<Value>(&json).map(|s| diff(&s, card)).unwrap_or_default(),
        _ => Vec::new(),
    }
}

// ───────────────────────── the carry fork (REVIEW-D 4.3) ─────────────────────────

/// library.db: the carry-over decision waiting at the FORK, asked at the import.
/// Where a recompile changed fields the person edited, Kyma asks them there and
/// then — "carry over, or stay in history?" — instead of deciding by a forgotten
/// setting (the ruling 2026-11-02; r2 D-313's machinery, wired to the right
/// moment). The answer is stamped on the row; the row itself stays.
pub const SCHEMA_CARRY_ASK: &str = "
CREATE TABLE IF NOT EXISTS carry_ask (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    agent_id TEXT NOT NULL,
    source_version_id TEXT NOT NULL,
    source_id TEXT NOT NULL,
    edited_head_id TEXT NOT NULL,
    fields TEXT NOT NULL DEFAULT '[]',
    asked_at TEXT NOT NULL,
    resolved_at TEXT
);
CREATE INDEX IF NOT EXISTS carry_ask_source ON carry_ask(source_version_id);
";

/// Put the fork's question on record: the person's edits in `fields` meet a
/// recompile that changed the same fields. The import stands as it is (edits
/// in history); [`crate::library::resolve_carry`] is the answer.
pub fn ask_carry(conn: &Connection, agent_id: &str, source_version_id: &str, source_id: &str, edited_head_id: &str, fields: &[String]) -> Result<(), String> {
    conn.execute(
        "INSERT INTO carry_ask (agent_id, source_version_id, source_id, edited_head_id, fields, asked_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![agent_id, source_version_id, source_id, edited_head_id, serde_json::to_string(fields).unwrap_or_default(), chrono::Utc::now().to_rfc3339()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// The standing question for an import: (ask id, source version's own source,
/// the edited head, agent id, fields), `Some` until it is answered.
pub fn pending_carry(conn: &Connection, source_version_id: &str) -> Result<Option<(i64, String, String, String, Vec<String>)>, String> {
    conn.query_row(
        "SELECT id, source_id, edited_head_id, agent_id, fields FROM carry_ask WHERE source_version_id = ?1 AND resolved_at IS NULL ORDER BY id DESC LIMIT 1",
        params![source_version_id],
        |r| {
            let fields: String = r.get(4)?;
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, serde_json::from_str(&fields).unwrap_or_default()))
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

// ───────────────────────── held state (R6) ─────────────────────────

/// One `HELD` record: the last physical state a character was left holding,
/// verbatim. Append-only: a release is a new row citing the one it ends.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Held {
    pub id: i64,
    pub text: String,
    pub session_id: Option<String>,
    pub source: String,
    pub set_at: String,
}

/// The character's current hold (by any of its versions), if one stands.
pub fn held(conn: &Connection, character_id: &str) -> Result<Option<Held>, String> {
    let root = crate::lineage::Lineage::load(conn)?.root(character_id);
    conn.query_row(
        "SELECT h.id, h.text, h.session_id, h.source, h.set_at FROM held_state h
         WHERE h.character_root = ?1 AND h.release_of IS NULL
           AND NOT EXISTS (SELECT 1 FROM held_state r WHERE r.release_of = h.id)
         ORDER BY h.id DESC LIMIT 1",
        params![root],
        |r| Ok(Held { id: r.get(0)?, text: r.get(1)?, session_id: r.get(2)?, source: r.get(3)?, set_at: r.get(4)? }),
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// Leave the character holding `text` (verbatim). A hold already standing is
/// released first, by a row of its own. `source`: "player", "card", or a
/// plugin's name and version.
pub fn hold(conn: &Connection, character_id: &str, text: &str, session_id: Option<&str>, source: &str) -> Result<Held, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Say what they are holding.".into());
    }
    release(conn, character_id, source)?;
    let root = crate::lineage::Lineage::load(conn)?.root(character_id);
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO held_state (character_root, text, session_id, source, set_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![root, text, session_id, source, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(Held { id: conn.last_insert_rowid(), text: text.to_string(), session_id: session_id.map(str::to_string), source: source.to_string(), set_at: now })
}

/// End the standing hold, if any, by appending its release.
pub fn release(conn: &Connection, character_id: &str, source: &str) -> Result<bool, String> {
    let Some(h) = held(conn, character_id)? else { return Ok(false) };
    let root = crate::lineage::Lineage::load(conn)?.root(character_id);
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO held_state (character_root, text, session_id, source, set_at, released_at, release_of) VALUES (?1, '', NULL, ?2, ?3, ?3, ?4)",
        params![root, source, now, h.id],
    )
    .map_err(|e| e.to_string())?;
    Ok(true)
}

/// A compiled card's `extensions.kyma.retained_state`, if it carries one (R6.1).
pub fn retained_of(card: &Value) -> Option<String> {
    let b = body(card)?;
    let v = b.get("extensions")?.get("kyma")?.get("retained_state")?;
    v.as_str().or_else(|| v.get("text").and_then(Value::as_str)).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// What the last thing was when the scene ended (REVIEW-D 4.9, Erah's ruling
/// 2026-11-02): a hold is the last activity — what the character was doing
/// when the scene ended, was checkpointed or chaptered — not a posed tableau.
/// A hold that never fades is a broken record, not continuity (REVIEW-D 4.1,
/// Yuki's condition of blessing). The ledger stays append-only and a release
/// is still a release row; only the *showing* consumes:
///
/// - the first opening tells it verbatim, as the engine's own word;
/// - the next openings fold it into ordinary scene narration;
/// - after `HOLD_MEMORY_AFTER` showings it is memory rather than a billboard:
///   it stands, the Reader shows it, Release still releases it, and the guide
///   keeps it in mind ([`turn_lane`]) — but no opening announces it again.
///
/// A hold the person set themselves keeps its verbatim treatment every time
/// (the copy-only rule, Erah 2026-10-30); only agent-side holds fade.
pub const HOLD_MEMORY_AFTER: i64 = 3;

/// library.db: how many session openings have told the table about each hold.
/// The showing consumes; the ledger does not — no `held_state` row is ever
/// touched here, and releasing and holding again start a fresh telling (R6,
/// REVIEW-D 4.1).
pub const SCHEMA_HOLD_SHOWING: &str = "
CREATE TABLE IF NOT EXISTS hold_showing (
    hold_id INTEGER PRIMARY KEY,
    shown INTEGER NOT NULL DEFAULT 0
);
";

/// The line a session opening tells for a character left holding something,
/// if its showing still tells one (see [`HOLD_MEMORY_AFTER`]). Counts the
/// showing for agent-side holds; a person's own hold always opens verbatim.
pub fn opening_line(conn: &Connection, character_id: &str, name: &str) -> Result<Option<String>, String> {
    let Some(h) = held(conn, character_id)? else { return Ok(None) };
    // Set by the person: theirs to keep hearing, word for word, until released.
    if h.source == "player" {
        return Ok(Some(format!("{name} is still holding as they were left: {}", h.text)));
    }
    let shown: i64 = conn
        .query_row("SELECT shown FROM hold_showing WHERE hold_id = ?1", params![h.id], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or(0);
    if shown >= HOLD_MEMORY_AFTER {
        return Ok(None);
    }
    conn.execute(
        "INSERT INTO hold_showing (hold_id, shown) VALUES (?1, 1) ON CONFLICT(hold_id) DO UPDATE SET shown = shown + 1",
        params![h.id],
    )
    .map_err(|e| e.to_string())?;
    if shown == 0 {
        return Ok(Some(format!("{name} is still holding as they were left: {}", h.text)));
    }
    // Folded into ordinary scene narration: the words travel verbatim (the
    // hold's text is never rewritten), but the billboard's promise is not
    // repeated a second time.
    Ok(Some(format!("The scene opens where it left {name}: {}", h.text)))
}

/// The held lines for the guide's turn context (REVIEW-D 4.2): verbatim
/// protects the first line, not the state, so the narrator is told at every
/// turn what each cast member is still holding, with the instruction to stand
/// them up by narrating the release rather than just having them standing.
/// Every speaker hears the opening's scene line once; this keeps the holds
/// present after the log moves on. Continuity of reference is the promise;
/// this is not enforcement machinery.
pub fn turn_lane(conn: &Connection, cast: &[crate::library::CardView]) -> String {
    let mut out = String::new();
    for c in cast {
        if let Some(h) = held(conn, &c.id).ok().flatten() {
            out.push_str(&format!(
                "\n\nHELD STATE: {} is still holding as they were left: {}. Do not undo this without narrating the release: if {} stands up, tell the standing; do not just have {} standing.",
                c.name, h.text, c.name, c.name
            ));
        }
    }
    out
}

// ───────────────────────── loop-back (r1 §4.3) ─────────────────────────

/// Where a lore entry came from, when an agent compiled it from a Kyma
/// digest: `extensions.kyma.from = {session, line?, canon?, digest_sha256?}`.
pub fn entry_from_session(entry: &Value) -> Option<String> {
    entry.get("extensions")?.get("kyma")?.get("from")?.get("session")?.as_str().map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn card(name: &str, desc: &str, rev: &str) -> Value {
        json!({"spec": "chara_card_v3", "spec_version": "3.0", "data": {
            "name": name, "description": desc, "character_version": rev, "modification_date": 1,
            "extensions": {"kyma": {"source": {"agent_id": "agent-1", "rev": rev}}}
        }})
    }

    #[test]
    fn the_stamp_reads_and_needs_an_id_and_a_rev() {
        assert_eq!(source_of(&card("A", "d", "r1")).unwrap().agent_id, "agent-1");
        let mut c = card("A", "d", "r1");
        c["data"]["extensions"]["kyma"]["source"]["rev"] = json!("");
        assert!(source_of(&c).is_none());
        assert!(source_of(&json!({"spec": "chara_card_v2", "data": {"name": "B"}})).is_none());
    }

    #[test]
    fn carry_edits_goes_entry_by_entry_in_the_lore() {
        let book = |es: Value| { let mut c = card("A", "d", "r1"); c["data"]["character_book"] = json!({"entries": es}); c };
        let src = book(json!([{"comment": "Home", "content": "x"}, {"comment": "Sister", "content": "y"}]));
        // In Kyma: Home rewritten, Sister removed, Diary added.
        let head = book(json!([{"comment": "Home", "content": "x, by the sea"}, {"comment": "Diary", "content": "kept"}]));
        // The recompile: Sister changed, Cat added; Home untouched.
        let inc = book(json!([{"comment": "Home", "content": "x"}, {"comment": "Sister", "content": "y2"}, {"comment": "Cat", "content": "z"}]));
        let (out, carried, conflicts) = carry_edits(&src, &head, &inc);
        assert_eq!(carried, vec!["lore: Diary", "lore: Home", "lore: Sister"]);
        assert_eq!(conflicts, vec!["lore: Sister"], "removed in Kyma, changed by the recompile: the removal stands, named");
        let mut names: Vec<String> = entries_by_name(&material(&out)).into_iter().map(|(n, e)| format!("{n}={}", e["content"].as_str().unwrap())).collect();
        names.sort();
        assert_eq!(names, vec!["Cat=z", "Diary=kept", "Home=x, by the sea"]);
    }

    #[test]
    fn a_new_rev_with_the_same_material_is_no_change() {
        assert!(diff(&card("A", "d", "r1"), &card("A", "d", "r2")).is_empty());
    }

    #[test]
    fn a_name_alone_is_new_material() {
        assert_eq!(diff(&card("A", "d", "r1"), &card("Ann", "d", "r2")), vec!["name".to_string()]);
    }

    #[test]
    fn lore_changes_are_named_by_entry() {
        let mut a = card("A", "d", "r1");
        a["data"]["character_book"] = json!({"entries": [{"comment": "Home", "content": "x"}, {"comment": "Sister", "content": "y"}]});
        let mut b = a.clone();
        b["data"]["character_book"] = json!({"entries": [{"comment": "Home", "content": "x2"}, {"comment": "Cat", "content": "z"}]});
        assert_eq!(diff(&a, &b), vec!["lore added: Cat", "lore changed: Home", "lore removed: Sister"]);
    }

    #[test]
    fn canonical_json_ignores_key_order_and_whitespace() {
        let a: Value = serde_json::from_str(r#"{"b": [1, {"y": 2, "x": 1}], "a": "s"}"#).unwrap();
        let b: Value = serde_json::from_str(r#"{"a":"s","b":[1,{"x":1,"y":2}]}"#).unwrap();
        assert_eq!(canonical(&a), canonical(&b));
        assert_eq!(canonical(&a), r#"{"a":"s","b":[1,{"x":1,"y":2}]}"#);
    }
}
