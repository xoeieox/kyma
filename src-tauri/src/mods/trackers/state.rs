//! The trackers' record (slice 3): an event log folded into values. Every
//! change keeps who made it, why, and the line it belongs to, so rewinding a
//! line takes its changes with it, exactly as the body mod's log does. The
//! values are never stored beside the log: they are what the visible rows
//! add up to.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use super::types::{Registry, TrackerType};

pub const SCHEMA_V1: &str = "
CREATE TABLE IF NOT EXISTS tracker_event (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL,
    message_id TEXT,
    source TEXT NOT NULL,
    claim TEXT NOT NULL DEFAULT '',
    event TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS tracker_event_by_session ON tracker_event(session_id, n);
";

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "e", rename_all = "snake_case")]
pub enum Event {
    /// A value changed. `by` is who: model, player, rules, table, link, drift.
    Move {
        t: String,
        owner: String,
        name: String,
        from: i64,
        to: i64,
        by: String,
        /// The name that made the claim, if a character did.
        #[serde(default)]
        actor: String,
        #[serde(default)]
        why: String,
        /// For a caused change: the row (`n`) of the move that pushed it, and the link's note.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<i64>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        link: String,
        /// What a push wanted, when the tracker's limit held it back.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wanted: Option<i64>,
        /// Table authority set a refusal aside.
        #[serde(default, skip_serializing_if = "is_false")]
        forced: bool,
    },
    /// A threshold was crossed by the move at row `cause`.
    Cross {
        t: String,
        owner: String,
        name: String,
        value: i64,
        label: String,
        line: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<i64>,
    },
    /// A claim the gate turned back, with the reason in words. Never silent.
    Refused { t: String, owner: String, name: String, claim: String, reason: String, say: String, by: String },
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, PartialEq)]
pub struct Logged {
    pub n: i64,
    pub source: String,
    pub message_id: Option<String>,
    pub claim: String,
    pub created_at: String,
    pub event: Event,
}

/// The rows in play: those with no line, and those whose line is still visible.
pub fn rows(conn: &Connection, session_id: &str) -> Result<Vec<Logged>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT e.n, e.source, e.message_id, e.claim, e.event, e.created_at FROM tracker_event e
             LEFT JOIN chat_message m ON m.id = e.message_id
             WHERE e.session_id = ?1 AND (e.message_id IS NULL OR (m.id IS NOT NULL AND m.hidden_at IS NULL))
             ORDER BY e.n",
        )
        .map_err(err)?;
    let out = stmt
        .query_map(params![session_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?))
        })
        .map_err(err)?
        .filter_map(|x| x.ok())
        .filter_map(|(n, source, message_id, claim, event, created_at)| serde_json::from_str::<Event>(&event).ok().map(|event| Logged { n, source, message_id, claim, created_at, event }))
        .collect();
    Ok(out)
}

/// Write one settled event. Only the gate's callers write.
pub fn write(conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, claim: &str, e: &Event) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO tracker_event (session_id, message_id, source, claim, event, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![session_id, message_id, source, claim, serde_json::to_string(e).map_err(err)?, chrono::Utc::now().to_rfc3339()],
    )
    .map_err(err)?;
    Ok(conn.last_insert_rowid())
}

/// A tracker that has been touched: its owner and where it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Inst {
    pub t: String,
    /// The owner's key (`""` for a world or party tracker).
    pub owner: String,
    /// The owner as written when it was first named ("Mara & Bram").
    pub name: String,
    pub value: i64,
}

#[derive(Debug, Clone, Default)]
pub struct State {
    pub inst: Vec<Inst>,
    pub log: Vec<Logged>,
}

pub fn fold(rows: Vec<Logged>) -> State {
    let mut s = State::default();
    for r in &rows {
        match &r.event {
            Event::Move { t, owner, name, to, .. } => match s.inst.iter_mut().find(|i| &i.t == t && &i.owner == owner) {
                Some(i) => i.value = *to,
                None => s.inst.push(Inst { t: t.clone(), owner: owner.clone(), name: name.clone(), value: *to }),
            },
            Event::Cross { t, owner, name, value, .. } => {
                // A crossing proves the instance exists even if the move row was a seed.
                if !s.inst.iter().any(|i| &i.t == t && &i.owner == owner) {
                    s.inst.push(Inst { t: t.clone(), owner: owner.clone(), name: name.clone(), value: *value });
                }
            }
            Event::Refused { .. } => {}
        }
    }
    s.log = rows;
    s
}

pub fn state_of(conn: &Connection, session_id: &str) -> Result<State, String> {
    Ok(fold(rows(conn, session_id)?))
}

impl State {
    pub fn touched(&self, t: &str, owner: &str) -> Option<&Inst> {
        self.inst.iter().find(|i| i.t == t && i.owner == owner)
    }
    /// Where it stands: what the log says, else the pack's or the type's start.
    pub fn value(&self, reg: &Registry, t: &TrackerType, owner: &str) -> i64 {
        self.touched(&t.id, owner).map(|i| i.value).unwrap_or_else(|| reg.start_of(t, owner))
    }
    /// The moves, crossings and refusals of one tracker, newest first.
    pub fn history(&self, t: &str, owner: &str) -> Vec<&Logged> {
        self.log
            .iter()
            .filter(|l| match &l.event {
                Event::Move { t: x, owner: o, .. } | Event::Cross { t: x, owner: o, .. } | Event::Refused { t: x, owner: o, .. } => x == t && o == owner,
            })
            .rev()
            .collect()
    }
}
