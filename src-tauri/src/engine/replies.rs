//! Which model voiced each reply (REASONING-LIFECYCLE r1 C1 and E; D-126).
//!
//! Every reply a person waits on (a character's line, a continuation, Kyma's
//! turns in Create, scenes, things and Backstage) gets one `model_reply` row
//! beside the row that holds its text. The row says which model actually
//! served it, where that name came from, which setup or seat carried it, and
//! how long it took. A model's reasoning is kept here only when the setup's
//! keep-reasoning option is on (off by default, D-124).
//!
//! Nothing in this table reaches a prompt: prompt assembly reads reply text
//! from the reply tables only, and only this module reads `model_reply`.

use std::collections::HashMap;

use rusqlite::{params, Connection};
use serde::Serialize;

use crate::llm::Completion;

/// library.db v25: the voice of each reply, setup options, seat bindings and
/// a session's own model pick (the last two are used from R3 on).
pub const SCHEMA_V25: &str = r#"
CREATE TABLE IF NOT EXISTS model_reply (
    id TEXT PRIMARY KEY,
    surface TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    row_table TEXT,
    row_id TEXT,
    step TEXT NOT NULL,
    lane TEXT NOT NULL,
    setup_id TEXT,
    setup_name TEXT,
    wire TEXT NOT NULL,
    seat_port INTEGER,
    requested_model TEXT,
    served_model TEXT,
    model_source TEXT NOT NULL,
    streamed INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL,
    finish_reason TEXT,
    error TEXT,
    sent_at TEXT NOT NULL,
    first_byte_at TEXT,
    first_reasoning_at TEXT,
    first_content_at TEXT,
    ended_at TEXT,
    content_chars INTEGER,
    reasoning_chars INTEGER,
    reasoning TEXT,
    reasoning_source TEXT,
    reasoning_cut INTEGER NOT NULL DEFAULT 0,
    raw_content TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS model_reply_row ON model_reply(row_table, row_id);
CREATE INDEX IF NOT EXISTS model_reply_owner ON model_reply(surface, owner_id, created_at);
ALTER TABLE model_setup ADD COLUMN options TEXT NOT NULL DEFAULT '{}';
ALTER TABLE model_setup ADD COLUMN capabilities TEXT NOT NULL DEFAULT '{}';
ALTER TABLE lane_binding ADD COLUMN seat_port INTEGER;
CREATE TABLE IF NOT EXISTS session_model (
    session_id TEXT PRIMARY KEY REFERENCES chat_session(id) ON DELETE CASCADE,
    setup_id TEXT,
    seat_port INTEGER,
    model TEXT,
    updated_at TEXT NOT NULL
);
PRAGMA user_version = 25;
"#;

/// Kept reasoning is cut past this many characters (r1 C3): the first
/// quarter and the last three quarters stay, with a marker between.
pub const REASONING_CAP: usize = 64 * 1024;

const CUT_MARK: &str = "\n\n[… reasoning cut here …]\n\n";

/// Where a stored reply lives.
#[derive(Debug, Clone, Copy)]
pub struct Row<'a> {
    pub surface: &'a str,
    pub owner_id: &'a str,
    pub table: &'a str,
    pub id: &'a str,
    /// replying | continue | voicing_roll
    pub step: &'a str,
    pub lane: &'a str,
}

/// What the screen shows about the model that voiced a reply.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Voice {
    /// The model the server said served the reply, or the one asked for.
    pub model: Option<String>,
    /// response (the server named it) | seat | setup | env | resolved
    pub source: String,
    /// The model Kyma asked for, when the server named a different one.
    pub asked_for: Option<String>,
    pub setup_name: Option<String>,
    pub seat_port: Option<u16>,
    pub ms: Option<i64>,
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Cut reasoning to the cap on character boundaries. Returns the text and
/// whether it was cut.
pub fn cap(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_string(), false);
    }
    let head_len = max / 4;
    let tail_len = max - head_len;
    let mut head_end = head_len;
    while !text.is_char_boundary(head_end) {
        head_end -= 1;
    }
    let mut tail_start = text.len() - tail_len;
    while !text.is_char_boundary(tail_start) {
        tail_start += 1;
    }
    (format!("{}{CUT_MARK}{}", &text[..head_end], &text[tail_start..]), true)
}

/// Store the voice of one reply.
pub fn record(conn: &Connection, row: Row, c: &Completion) -> Result<String, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let (reasoning, cut) = match c.reasoning.as_deref() {
        Some(r) if !r.is_empty() => {
            let (t, cut) = cap(r, REASONING_CAP);
            (Some(t), cut)
        }
        _ => (None, false),
    };
    conn.execute(
        "INSERT INTO model_reply (id, surface, owner_id, row_table, row_id, step, lane, setup_id, setup_name, wire,
            seat_port, requested_model, served_model, model_source, streamed, state, finish_reason, sent_at, ended_at,
            content_chars, reasoning_chars, reasoning, reasoning_source, reasoning_cut, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, 0, 'done', ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?17)",
        params![
            id,
            row.surface,
            row.owner_id,
            row.table,
            row.id,
            row.step,
            row.lane,
            c.voice.setup_id,
            c.voice.setup_name,
            c.voice.wire,
            c.voice.seat_port,
            c.voice.requested_model,
            c.voice.served_model,
            c.voice.model_source,
            c.finish_reason,
            c.voice.sent_at,
            c.voice.ended_at,
            c.text.chars().count() as i64,
            c.reasoning.as_deref().map(|r| r.chars().count() as i64),
            reasoning,
            c.reasoning_source,
            cut,
        ],
    )
    .map_err(err)?;
    Ok(id)
}

/// The newest voice of each of these rows (a continued line has two; the
/// newest wins).
pub fn voices(conn: &Connection, table: &str, ids: &[String]) -> Result<HashMap<String, Voice>, String> {
    let mut out = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    let mut stmt = conn
        .prepare(
            "SELECT row_id, served_model, requested_model, model_source, setup_name, seat_port,
                    CAST((julianday(ended_at) - julianday(sent_at)) * 86400000 AS INTEGER)
             FROM model_reply WHERE row_table = ?1 AND row_id = ?2 ORDER BY created_at DESC, rowid DESC LIMIT 1",
        )
        .map_err(err)?;
    for id in ids {
        let v = stmt
            .query_row(params![table, id], |r| {
                let served: Option<String> = r.get(1)?;
                let requested: Option<String> = r.get(2)?;
                let source: String = r.get(3)?;
                let asked_for = match (&served, &requested) {
                    (Some(s), Some(q)) if !q.is_empty() && s != q => Some(q.clone()),
                    _ => None,
                };
                Ok(Voice {
                    model: served.or(requested).filter(|m| !m.is_empty()),
                    source,
                    asked_for,
                    setup_name: r.get(4)?,
                    seat_port: r.get::<_, Option<i64>>(5)?.and_then(|p| u16::try_from(p).ok()),
                    ms: r.get(6)?,
                })
            })
            .ok();
        if let Some(v) = v {
            out.insert(id.clone(), v);
        }
    }
    Ok(out)
}

/// Kept reasoning for one row, newest first; for the display that comes in R5.
#[allow(dead_code)]
pub fn reasoning_of(conn: &Connection, table: &str, id: &str) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT reasoning FROM model_reply WHERE row_table = ?1 AND row_id = ?2 AND reasoning IS NOT NULL
         ORDER BY created_at DESC, rowid DESC LIMIT 1",
        params![table, id],
        |r| r.get(0),
    )
    .map(Some)
    .or_else(|e| if matches!(e, rusqlite::Error::QueryReturnedNoRows) { Ok(None) } else { Err(err(e)) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{Completion, ServedBy};

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    fn done(served: Option<&str>, requested: &str, reasoning: Option<&str>) -> Completion {
        Completion {
            text: "She nods.".into(),
            reasoning: reasoning.map(str::to_string),
            reasoning_source: reasoning.map(|_| "channel"),
            finish_reason: Some("stop".into()),
            voice: ServedBy {
                served_model: served.map(str::to_string),
                requested_model: requested.into(),
                model_source: if served.is_some() { "response" } else { "env" },
                wire: "openai",
                sent_at: "2026-10-18T10:00:00.000Z".into(),
                ended_at: "2026-10-18T10:00:02.500Z".into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    const ROW: Row = Row { surface: "session", owner_id: "s1", table: "chat_message", id: "m1", step: "replying", lane: "chat" };

    #[test]
    fn the_served_model_is_what_the_line_shows() {
        let conn = db();
        record(&conn, ROW, &done(Some("served-b"), "asked-a", None)).unwrap();
        let v = voices(&conn, "chat_message", &["m1".into(), "m2".into()]).unwrap();
        assert_eq!(v.len(), 1);
        let v = &v["m1"];
        assert_eq!(v.model.as_deref(), Some("served-b"));
        assert_eq!(v.asked_for.as_deref(), Some("asked-a"));
        assert_eq!(v.source, "response");
        assert_eq!(v.ms, Some(2500));
    }

    #[test]
    fn with_no_name_from_the_server_the_request_shows_as_the_request() {
        let conn = db();
        record(&conn, ROW, &done(None, "asked-a", None)).unwrap();
        let v = &voices(&conn, "chat_message", &["m1".into()]).unwrap()["m1"];
        assert_eq!(v.model.as_deref(), Some("asked-a"));
        assert_eq!(v.source, "env");
        assert_eq!(v.asked_for, None);
    }

    #[test]
    fn the_newest_voice_of_a_continued_line_wins() {
        let conn = db();
        record(&conn, ROW, &done(Some("first"), "", None)).unwrap();
        record(&conn, Row { step: "continue", ..ROW }, &done(Some("second"), "", None)).unwrap();
        assert_eq!(voices(&conn, "chat_message", &["m1".into()]).unwrap()["m1"].model.as_deref(), Some("second"));
    }

    #[test]
    fn reasoning_is_kept_only_when_the_completion_carries_it_and_is_capped() {
        let conn = db();
        record(&conn, ROW, &done(Some("x"), "", None)).unwrap();
        assert_eq!(reasoning_of(&conn, "chat_message", "m1").unwrap(), None);
        let long = "é".repeat(REASONING_CAP);
        record(&conn, ROW, &done(Some("x"), "", Some(&long))).unwrap();
        let kept = reasoning_of(&conn, "chat_message", "m1").unwrap().unwrap();
        assert!(kept.len() <= REASONING_CAP + CUT_MARK.len());
        assert!(kept.contains("reasoning cut here"));
        let cut: bool = conn.query_row("SELECT reasoning_cut FROM model_reply WHERE reasoning IS NOT NULL", [], |r| r.get(0)).unwrap();
        assert!(cut);
    }

    #[test]
    fn cap_leaves_short_text_alone() {
        assert_eq!(cap("plan", 10), ("plan".to_string(), false));
    }
}
