//! Readings in the background (SCENE-ENGINE r4 §3.5; build step S2).
//!
//! Import stays instant: the card lands in the roster at once, and a reading
//! job is queued in the same moment. One worker reads jobs one by one on the
//! Utility lane (falling back to Chat). Jobs live in `reading_job`, so they
//! survive a restart, and they wait while no model is connected; binding a
//! lane wakes the worker. A job that fails twice stops and shows "Couldn't
//! read" with the reason until someone asks again.
//!
//! The library lock is never held across a model call.

use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Map, Value};
use tauri::{Emitter, Manager};
use tokio::sync::Notify;

use crate::decompose::{self, Proposal};
use crate::library::{self, LibraryState};
use crate::llm::anthropic::ApiMessage;
use crate::llm::{self, LlmConfig, LlmState};
use crate::readings::{self, Assisted};

/// Tries before a job stops and waits for someone to ask again.
pub const MAX_ATTEMPTS: i64 = 2;
/// Floor on the reply budget: a reading is a few hundred tokens of JSON, and
/// a thinking model spends some before it starts.
pub const EVENT: &str = "readings-changed";

static WAKE: Notify = Notify::const_new();
static CURRENT: Mutex<Option<String>> = Mutex::new(None);

/// Wake the worker: new jobs, or a lane was bound.
pub fn wake() {
    WAKE.notify_one();
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

// ───────────────────────── jobs ─────────────────────────

/// Queue reads for these characters. `replace_pending` asks for a fresh read
/// of a reading Kyma proposed that nobody reviewed yet. Asking again clears
/// a failed job's count.
pub fn enqueue(conn: &Connection, ids: &[String], replace_pending: bool) -> Result<(), String> {
    for id in ids {
        conn.execute(
            "INSERT INTO reading_job (character_id, replace_pending, attempts, last_error, queued_at)
             VALUES (?1, ?2, 0, NULL, ?3)
             ON CONFLICT(character_id) DO UPDATE SET attempts = 0, last_error = NULL,
               replace_pending = MAX(replace_pending, ?2)",
            params![id, replace_pending, now()],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Queue only the active characters here that have no reading, own or inherited.
pub fn enqueue_unread(conn: &Connection, ids: &[String]) -> Result<usize, String> {
    let mut wanted = Vec::new();
    for id in ids {
        let active: bool = conn
            .query_row("SELECT status = 'active' FROM character WHERE id = ?1", params![id], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?
            .unwrap_or(false);
        if active && readings::get_reading(conn, id)?.is_none() {
            wanted.push(id.clone());
        }
    }
    enqueue(conn, &wanted, false)?;
    Ok(wanted.len())
}

/// Every active character with no reading.
pub fn unread_ids(conn: &Connection) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare("SELECT id FROM character WHERE status = 'active' ORDER BY name COLLATE NOCASE")
        .map_err(|e| e.to_string())?;
    let ids = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for id in ids {
        if readings::get_reading(conn, &id)?.is_none() {
            out.push(id);
        }
    }
    Ok(out)
}

fn next_job(conn: &Connection) -> Result<Option<(String, bool)>, String> {
    conn.query_row(
        "SELECT character_id, replace_pending FROM reading_job WHERE attempts < ?1 ORDER BY queued_at, rowid LIMIT 1",
        params![MAX_ATTEMPTS],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(|e| e.to_string())
}

fn finish(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM reading_job WHERE character_id = ?1", params![id]).map_err(|e| e.to_string())?;
    Ok(())
}

fn fail(conn: &Connection, id: &str, error: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE reading_job SET attempts = attempts + 1, last_error = ?2 WHERE character_id = ?1",
        params![id, error],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Failed {
    pub character_id: String,
    pub error: String,
}

/// What the roster and cast show about background reading.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct QueueView {
    /// Being read now.
    pub reading: Option<String>,
    /// Waiting their turn, or waiting for a model.
    pub queued: Vec<String>,
    pub failed: Vec<Failed>,
    /// The lane reads run on: utility | chat, or none when no model is connected.
    pub lane: Option<String>,
}

pub fn view(conn: &Connection, llm: &LlmState) -> Result<QueueView, String> {
    let reading = CURRENT.lock().map_err(|e| e.to_string())?.clone();
    let mut stmt = conn
        .prepare("SELECT character_id, attempts, COALESCE(last_error, '') FROM reading_job ORDER BY queued_at, rowid")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))
        .map_err(|e| e.to_string())?;
    let (mut queued, mut failed) = (Vec::new(), Vec::new());
    for row in rows {
        let (id, attempts, error) = row.map_err(|e| e.to_string())?;
        if attempts >= MAX_ATTEMPTS {
            failed.push(Failed { character_id: id, error });
        } else if reading.as_deref() != Some(id.as_str()) {
            queued.push(id);
        }
    }
    Ok(QueueView { reading, queued, failed, lane: reading_lane(llm).map(|(_, l)| l.to_string()) })
}

// ───────────────────────── reading one ─────────────────────────

pub use crate::llm::ask::background_lane as reading_lane;

/// One step: ask, and if the reply can't be used, say why and ask once more.
async fn ask<T>(llm: &LlmState, cfg: &LlmConfig, prompt: String, parse: impl Fn(&str) -> Result<T, String>) -> Result<T, String> {
    let mut msgs = vec![ApiMessage { role: "user".into(), content: prompt }];
    let first = llm::trace::stage("psychology.reading", "utility", llm::call(&llm.client, cfg, decompose::SYSTEM, msgs.clone())).await.map_err(|e| llm::lane_error(cfg, e))?;
    match parse(&first) {
        Ok(v) => Ok(v),
        Err(problem) => {
            log::info!("[reading] retrying a step: {problem}");
            msgs.push(ApiMessage { role: "assistant".into(), content: first });
            msgs.push(ApiMessage { role: "user".into(), content: decompose::retry_note(&problem) });
            let second = llm::trace::stage("psychology.reading", "utility", llm::trace::retry("parse", llm::call(&llm.client, cfg, decompose::SYSTEM, msgs))).await.map_err(|e| llm::lane_error(cfg, e))?;
            parse(&second)
        }
    }
}

fn merge_notes(into: &mut Map<String, Value>, p: &Proposal) {
    for (k, v) in &p.notes {
        into.insert(k.clone(), v.clone());
    }
}

/// Read one character and store the proposal as pending. Ok(false) when there
/// was nothing to do (gone, or it already has a reading).
pub async fn read_one(lib: &LibraryState, llm: &LlmState, id: &str, replace_pending: bool) -> Result<bool, String> {
    let (card, phrases) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let row: Option<(String, String, String)> = conn
            .query_row("SELECT spec, card_json, status FROM character WHERE id = ?1", params![id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((spec, json, status)) = row else { return Ok(false) };
        if status != "active" {
            return Ok(false);
        }
        if let Some(r) = readings::get_reading(&conn, id)? {
            // A new read replaces only an inherited reading or Kyma's own
            // unreviewed one, and only when someone asked for it.
            let replaceable = r.inherited_from.is_some() || (r.how == "assisted" && r.status == "pending");
            if !(replace_pending && replaceable) {
                return Ok(false);
            }
        }
        (library::view_of(id.to_string(), spec, &json)?, crate::create::wont_do_phrases(&conn, id)?)
    };
    if !decompose::readable(&card) {
        return Err("The card has no description to read".into());
    }
    let (cfg, lane) = reading_lane(llm).ok_or("No model is connected")?;
    log::info!("[reading] {} on the {lane} lane ({})", card.name, cfg.model);

    let primaries = ask(llm, &cfg, decompose::primaries_prompt(&card), decompose::parse_primaries).await?;
    if !primaries.dropped.is_empty() {
        log::info!("[reading] {}: dropped {}", card.name, primaries.dropped.join("; "));
    }
    let prim = primaries.picks.clone();
    // Shadows and "holds to" are worth having but not worth losing the
    // primaries over: a failed step leaves them empty (or `written`).
    let shadows = match ask(llm, &cfg, decompose::shadows_prompt(&card, &prim), |r| decompose::parse_shadows(r, &prim)).await {
        Ok(p) => p,
        Err(e) => {
            log::warn!("[reading] {}: no shadows ({e})", card.name);
            Proposal::default()
        }
    };
    let holds_to = if phrases.is_empty() {
        Vec::new()
    } else {
        match ask(llm, &cfg, decompose::holds_to_prompt(&card, &prim, &phrases), |r| decompose::parse_holds_to(r, &phrases)).await {
            Ok(h) => h,
            Err(e) => {
                log::warn!("[reading] {}: Won't do not read ({e})", card.name);
                phrases.iter().map(|p| decompose::written(p)).collect()
            }
        }
    };
    let mut notes = Map::new();
    merge_notes(&mut notes, &primaries);
    merge_notes(&mut notes, &shadows);
    let proposal = Assisted {
        primary: prim,
        shadow: shadows.picks,
        holds_to,
        notes: Value::Object(notes),
        method: json!({"lane": lane, "model": cfg.model, "prompt_version": decompose::PROMPT_VERSION}),
    };
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    readings::save_assisted(&conn, id, &proposal, replace_pending)
}

/// Read every queued job now, in queue order, as the worker would but without
/// the app's worker (replay fixtures, headless runs). Returns how many were
/// tried; a failed job counts an attempt, as in the app.
#[cfg_attr(not(test), allow(dead_code))] // the app reads through its worker
pub async fn drain(lib: &LibraryState, llm: &LlmState) -> Result<usize, String> {
    if reading_lane(llm).is_none() {
        return Ok(0);
    }
    let mut tried = 0;
    loop {
        let job = next_job(&*lib.db.lock().map_err(|e| e.to_string())?)?;
        let Some((id, replace)) = job else { return Ok(tried) };
        let result = read_one(lib, llm, &id, replace).await;
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        match &result {
            Ok(_) => finish(&conn, &id)?,
            Err(e) => {
                log::warn!("[reading] {id}: {e}");
                fail(&conn, &id, e)?
            }
        }
        tried += 1;
    }
}

// ───────────────────────── the worker ─────────────────────────

fn emit(app: &tauri::AppHandle) {
    let lib = app.state::<LibraryState>();
    let llm = app.state::<LlmState>();
    let v = lib.db.lock().map_err(|e| e.to_string()).and_then(|conn| view(&conn, &llm));
    match v {
        Ok(v) => {
            let _ = app.emit(EVENT, v);
        }
        Err(e) => log::warn!("[reading] status not sent: {e}"),
    }
}

/// Start the one background worker. Called once from setup.
pub fn start(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let job = {
                let lib = app.state::<LibraryState>();
                let llm = app.state::<LlmState>();
                if reading_lane(&llm).is_none() {
                    None
                } else {
                    match lib.db.lock().map_err(|e| e.to_string()).and_then(|c| next_job(&c)) {
                        Ok(j) => j,
                        Err(e) => {
                            log::warn!("[reading] queue unreadable: {e}");
                            None
                        }
                    }
                }
            };
            let Some((id, replace)) = job else {
                WAKE.notified().await;
                continue;
            };
            if let Ok(mut c) = CURRENT.lock() {
                *c = Some(id.clone());
            }
            emit(&app);
            let result = {
                let lib = app.state::<LibraryState>();
                let llm = app.state::<LlmState>();
                read_one(&lib, &llm, &id, replace).await
            };
            {
                let lib = app.state::<LibraryState>();
                let done = lib.db.lock().map_err(|e| e.to_string()).and_then(|conn| match &result {
                    Ok(_) => finish(&conn, &id),
                    Err(e) => {
                        log::warn!("[reading] {id}: {e}");
                        fail(&conn, &id, e)
                    }
                });
                if let Err(e) = done {
                    log::warn!("[reading] job not updated: {e}");
                }
            }
            if let Ok(mut c) = CURRENT.lock() {
                *c = None;
            }
            emit(&app);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    fn add(conn: &Connection, id: &str, status: &str) {
        conn.execute(
            "INSERT INTO character (id, name, spec, card_json, source_format, source_name, source_bytes, source_sha256, status, created_at)
             VALUES (?1, ?1, 'chara_card_v2', '{}', 'json', 'x.json', x'', '', ?2, '2026-10-14')",
            params![id, status],
        )
        .unwrap();
    }

    #[test]
    fn jobs_queue_once_and_stop_after_two_failures() {
        let conn = db();
        add(&conn, "a", "active");
        add(&conn, "b", "active");
        add(&conn, "gone", "superseded");
        readings::save_reviewed(&conn, "b", &[crate::archetypes::Weighted { primitive_id: "wrath".into(), weight: 1.0 }], &[], None).unwrap();
        assert_eq!(unread_ids(&conn).unwrap(), vec!["a".to_string()]);
        assert_eq!(enqueue_unread(&conn, &["a".into(), "b".into(), "gone".into()]).unwrap(), 1);
        enqueue_unread(&conn, &["a".into()]).unwrap();
        assert_eq!(next_job(&conn).unwrap(), Some(("a".into(), false)));
        fail(&conn, "a", "timeout").unwrap();
        assert!(next_job(&conn).unwrap().is_some());
        fail(&conn, "a", "timeout").unwrap();
        assert_eq!(next_job(&conn).unwrap(), None);
        let llm = LlmState { config: Mutex::new(None), utility: Mutex::new(None), client: reqwest::Client::new() };
        let v = view(&conn, &llm).unwrap();
        assert_eq!(v.failed, vec![Failed { character_id: "a".into(), error: "timeout".into() }]);
        assert_eq!(v.lane, None);
        // Asking again clears the count.
        enqueue(&conn, &["a".into()], true).unwrap();
        assert_eq!(next_job(&conn).unwrap(), Some(("a".into(), true)));
        finish(&conn, "a").unwrap();
        assert_eq!(next_job(&conn).unwrap(), None);
    }
}
