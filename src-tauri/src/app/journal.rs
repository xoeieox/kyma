//! The Journal: what the player keeps from a story, for themselves. Lines
//! they marked as clues or liked, and notes they wrote. Nothing here is
//! written into the log, and nothing here is sent to the model.
//!
//! A story is a chat. Its sittings are the numbered sessions inside it: a
//! sitting runs from its `after_seq` to the next sitting's, and a story with
//! no sitting rows is one open sitting, number 1. Entries keep the ids of the
//! lines they touched, so their turn numbers follow the log; a line that is
//! rewound away keeps its entry but loses its turn.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::chat::{self, ChatMessage};

/// library.db v22: sittings, the journal, and the designer's test beats.
pub const SCHEMA_V22: &str = "
CREATE TABLE IF NOT EXISTS chat_sitting (
    session_id TEXT NOT NULL REFERENCES chat_session(id) ON DELETE CASCADE,
    n INTEGER NOT NULL,
    after_seq INTEGER NOT NULL DEFAULT 0,
    ended_at TEXT,
    PRIMARY KEY (session_id, n)
);
CREATE TABLE IF NOT EXISTS journal_entry (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES chat_session(id) ON DELETE CASCADE,
    sitting INTEGER NOT NULL,
    message_ids TEXT NOT NULL,
    speaker TEXT NOT NULL,
    quote TEXT NOT NULL,
    ranges TEXT NOT NULL DEFAULT '[]',
    mark TEXT NOT NULL CHECK (mark IN ('clue','liked')),
    clue_status TEXT,
    answered_by TEXT,
    used_in TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS journal_entry_session ON journal_entry(session_id, created_at);
CREATE TABLE IF NOT EXISTS journal_note (
    id TEXT PRIMARY KEY,
    session_id TEXT REFERENCES chat_session(id) ON DELETE SET NULL,
    story_title TEXT NOT NULL DEFAULT '',
    text TEXT NOT NULL,
    quote TEXT,
    link TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS journal_note_session ON journal_note(session_id, created_at);
ALTER TABLE canon_fact ADD COLUMN unsaid INTEGER NOT NULL DEFAULT 0;
ALTER TABLE canon_fact ADD COLUMN knows TEXT NOT NULL DEFAULT '[]';
ALTER TABLE chat_message ADD COLUMN test INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 22;
";

/// What a keeper can be used for in Create.
pub const USES: [&str; 3] = ["voice-example", "seed", "scene-note"];
/// The marks a kept line can carry.
pub const MARKS: [&str; 2] = ["clue", "liked"];

/// A session number within the story, and whether it has been ended.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct Sitting {
    pub n: i64,
    pub ended: bool,
}

/// A part of a line that was kept: offsets into the line's rendered text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Range {
    pub message_id: String,
    pub start: i64,
    pub end: i64,
}

/// A keeper sent somewhere in Create. `as` is a Rust keyword, so the field is `as_`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UsedIn {
    #[serde(rename = "as")]
    pub as_: String,
    pub target_id: String,
    pub at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Entry {
    pub id: String,
    pub sitting: i64,
    pub message_ids: Vec<String>,
    /// 1-based positions in the visible log. Lines that are hidden are left out.
    pub turns: Vec<usize>,
    pub speaker: String,
    pub quote: String,
    pub ranges: Vec<Range>,
    /// clue | liked
    pub mark: String,
    /// open | answered; `None` for a liked line.
    pub clue_status: Option<String>,
    pub answered_by: Option<String>,
    pub used_in: Vec<UsedIn>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Note {
    pub id: String,
    /// The story it was written in; `None` once that chat is deleted.
    pub session_id: Option<String>,
    pub story_title: String,
    pub text: String,
    pub quote: Option<String>,
    /// `{sitting, message_ids?}` when linked to a place in a story.
    pub link: Option<serde_json::Value>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SittingRow {
    pub n: i64,
    pub entries: usize,
    pub notes_linked: usize,
}

/// Everything the Journal shows for one story.
#[derive(Debug, Clone, Serialize)]
pub struct JournalView {
    pub story_title: String,
    /// The current sitting.
    pub sitting: i64,
    pub sittings: Vec<SittingRow>,
    pub entries: Vec<Entry>,
    /// This story's notes, newest first.
    pub notes: Vec<Note>,
    /// Notes in every story.
    pub all_notes: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct JournalSource {
    pub session_id: String,
    pub sitting: i64,
    pub turns: Vec<usize>,
}

/// A keeper as Create's "My journals" lists it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct JournalRef {
    pub id: String,
    /// liked | clue | note
    pub kind: String,
    pub text: String,
    pub story_name: String,
    /// Who said the line; empty for a note.
    pub speaker: String,
    pub source: Option<JournalSource>,
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn json_or<T: DeserializeOwned + Default>(s: &str) -> T {
    serde_json::from_str(s).unwrap_or_default()
}

/// Sitting rows exist from the first sitting-changing action on. Before that
/// the story is one open sitting.
fn ensure_first(conn: &Connection, session_id: &str) -> Result<(), String> {
    conn.execute(
        "INSERT OR IGNORE INTO chat_sitting (session_id, n, after_seq, ended_at) VALUES (?1, 1, 0, NULL)",
        params![session_id],
    )
    .map_err(err)?;
    Ok(())
}

/// The current sitting: the largest n, ended or not. No rows means 1, open.
pub fn current(conn: &Connection, session_id: &str) -> Result<Sitting, String> {
    let row: Option<(i64, Option<String>)> = conn
        .query_row(
            "SELECT n, ended_at FROM chat_sitting WHERE session_id = ?1 ORDER BY n DESC LIMIT 1",
            params![session_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(err)?;
    Ok(match row {
        Some((n, ended)) => Sitting { n, ended: ended.is_some() },
        None => Sitting { n: 1, ended: false },
    })
}

/// The sitting a line belongs to: the largest n whose `after_seq` is before
/// the line's seq. No rows means 1.
pub fn sitting_of_seq(conn: &Connection, session_id: &str, seq: i64) -> Result<i64, String> {
    let n: Option<i64> = conn
        .query_row(
            "SELECT n FROM chat_sitting WHERE session_id = ?1 AND after_seq < ?2 ORDER BY n DESC LIMIT 1",
            params![session_id, seq],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    Ok(n.unwrap_or(1))
}

/// End the current sitting (the first time, this makes row 1).
pub fn sitting_end(conn: &Connection, session_id: &str) -> Result<Sitting, String> {
    ensure_first(conn, session_id)?;
    let cur = current(conn, session_id)?;
    conn.execute(
        "UPDATE chat_sitting SET ended_at = COALESCE(ended_at, ?3) WHERE session_id = ?1 AND n = ?2",
        params![session_id, cur.n, now()],
    )
    .map_err(err)?;
    current(conn, session_id)
}

/// Open the current sitting again.
pub fn sitting_reopen(conn: &Connection, session_id: &str) -> Result<Sitting, String> {
    conn.execute(
        "UPDATE chat_sitting SET ended_at = NULL
         WHERE session_id = ?1 AND n = (SELECT MAX(n) FROM chat_sitting WHERE session_id = ?1)",
        params![session_id],
    )
    .map_err(err)?;
    current(conn, session_id)
}

/// Start the next sitting. Its lines are the ones after the newest line
/// the story has, hidden ones included.
pub fn sitting_next(conn: &Connection, session_id: &str) -> Result<Sitting, String> {
    ensure_first(conn, session_id)?;
    let cur = current(conn, session_id)?;
    let after: i64 = conn
        .query_row("SELECT COALESCE(MAX(seq), 0) FROM chat_message WHERE session_id = ?1", params![session_id], |r| r.get(0))
        .map_err(err)?;
    conn.execute(
        "INSERT INTO chat_sitting (session_id, n, after_seq, ended_at) VALUES (?1, ?2, ?3, NULL)",
        params![session_id, cur.n + 1, after],
    )
    .map_err(err)?;
    current(conn, session_id)
}

/// Turn numbers (1-based, visible log) for these line ids, in the order given.
/// Hidden or unknown ids are left out.
fn turns_of(log: &[ChatMessage], ids: &[String]) -> Vec<usize> {
    ids.iter().filter_map(|id| log.iter().position(|m| &m.id == id).map(|i| i + 1)).collect()
}

/// Entries with their turns left empty, and the session each belongs to.
fn read_entries(conn: &Connection, session_id: Option<&str>) -> Result<Vec<(String, Entry)>, String> {
    let mut st = conn
        .prepare(
            "SELECT session_id, id, sitting, message_ids, speaker, quote, ranges, mark, clue_status, answered_by, used_in, created_at
             FROM journal_entry WHERE (?1 IS NULL OR session_id = ?1) ORDER BY created_at, rowid",
        )
        .map_err(err)?;
    let rows = st
        .query_map(params![session_id], |r| {
            let ids: String = r.get(3)?;
            let ranges: String = r.get(6)?;
            let used: String = r.get(10)?;
            Ok((
                r.get(0)?,
                Entry {
                    id: r.get(1)?,
                    sitting: r.get(2)?,
                    message_ids: json_or(&ids),
                    turns: Vec::new(),
                    speaker: r.get(4)?,
                    quote: r.get(5)?,
                    ranges: json_or(&ranges),
                    mark: r.get(7)?,
                    clue_status: r.get(8)?,
                    answered_by: r.get(9)?,
                    used_in: json_or(&used),
                    created_at: r.get(11)?,
                },
            ))
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// Notes, newest first. `None` reads every story's notes.
fn read_notes(conn: &Connection, session_id: Option<&str>) -> Result<Vec<Note>, String> {
    let mut st = conn
        .prepare(
            "SELECT id, session_id, story_title, text, quote, link, created_at FROM journal_note
             WHERE (?1 IS NULL OR session_id = ?1) ORDER BY created_at DESC, rowid DESC",
        )
        .map_err(err)?;
    let rows = st
        .query_map(params![session_id], |r| {
            let link: Option<String> = r.get(5)?;
            Ok(Note {
                id: r.get(0)?,
                session_id: r.get(1)?,
                story_title: r.get(2)?,
                text: r.get(3)?,
                quote: r.get(4)?,
                link: link.and_then(|s| serde_json::from_str(&s).ok()),
                created_at: r.get(6)?,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// The sitting a note is linked to, if it is linked.
fn link_sitting(n: &Note) -> Option<i64> {
    n.link.as_ref().and_then(|l| l.get("sitting")).and_then(|v| v.as_i64())
}

/// The turns a note's link points at, in the given story's log.
fn link_turns(n: &Note, log: &[ChatMessage]) -> Vec<usize> {
    let ids: Vec<String> = n
        .link
        .as_ref()
        .and_then(|l| l.get("message_ids"))
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    turns_of(log, &ids)
}

/// Everything the Journal shows for one story.
pub fn view(conn: &Connection, session_id: &str) -> Result<JournalView, String> {
    let story_title: String = conn
        .query_row("SELECT title FROM chat_session WHERE id = ?1", params![session_id], |r| r.get(0))
        .optional()
        .map_err(err)?
        .ok_or("That session no longer exists.")?;
    let log = chat::messages(conn, session_id)?;
    let sit = current(conn, session_id)?;
    let entries: Vec<Entry> = read_entries(conn, Some(session_id))?
        .into_iter()
        .map(|(_, mut e)| {
            e.turns = turns_of(&log, &e.message_ids);
            e
        })
        .collect();
    let notes = read_notes(conn, Some(session_id))?;
    let all_notes = read_notes(conn, None)?.len();
    let mut ns: Vec<i64> = {
        let mut st = conn.prepare("SELECT n FROM chat_sitting WHERE session_id = ?1 ORDER BY n").map_err(err)?;
        let rows = st.query_map(params![session_id], |r| r.get(0)).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    if ns.is_empty() {
        ns.push(1);
    }
    let sittings = ns
        .into_iter()
        .map(|n| SittingRow {
            n,
            entries: entries.iter().filter(|e| e.sitting == n).count(),
            notes_linked: notes.iter().filter(|x| link_sitting(x) == Some(n)).count(),
        })
        .collect();
    Ok(JournalView { story_title, sitting: sit.n, sittings, entries, notes, all_notes })
}

/// Keep lines as a clue or a liked line. The sitting is the one the first
/// line belongs to. Returns the new entry's id.
pub fn keep(
    conn: &Connection,
    session_id: &str,
    message_ids: &[String],
    speaker: &str,
    quote: &str,
    ranges: &[Range],
    mark: &str,
) -> Result<String, String> {
    if !MARKS.contains(&mark) {
        return Err(format!("Unknown mark: {mark}"));
    }
    let quote = quote.trim();
    if message_ids.is_empty() || quote.is_empty() {
        return Err("Nothing is selected to keep.".into());
    }
    let log = chat::messages(conn, session_id)?;
    let mut first_seq: Option<i64> = None;
    for id in message_ids {
        let m = log.iter().find(|m| &m.id == id).ok_or("That line isn't in this session any more.")?;
        first_seq = Some(first_seq.map_or(m.seq, |s: i64| s.min(m.seq)));
    }
    let sitting = sitting_of_seq(conn, session_id, first_seq.unwrap_or(0))?;
    let id = uuid::Uuid::new_v4().to_string();
    let clue_status = (mark == "clue").then_some("open");
    conn.execute(
        "INSERT INTO journal_entry (id, session_id, sitting, message_ids, speaker, quote, ranges, mark, clue_status, answered_by, used_in, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL, '[]', ?10)",
        params![
            id,
            session_id,
            sitting,
            serde_json::to_string(message_ids).map_err(err)?,
            speaker,
            quote,
            serde_json::to_string(ranges).map_err(err)?,
            mark,
            clue_status,
            now()
        ],
    )
    .map_err(err)?;
    Ok(id)
}

/// Mark a clue open or answered.
pub fn set_clue(conn: &Connection, session_id: &str, id: &str, status: &str) -> Result<(), String> {
    if status != "open" && status != "answered" {
        return Err(format!("Unknown status: {status}"));
    }
    let n = conn
        .execute(
            "UPDATE journal_entry SET clue_status = ?3 WHERE id = ?1 AND session_id = ?2 AND mark = 'clue'",
            params![id, session_id, status],
        )
        .map_err(err)?;
    if n == 0 {
        return Err("That isn't a clue in this journal.".into());
    }
    Ok(())
}

/// Take an entry out of the journal. Removing one that is gone is fine.
pub fn remove(conn: &Connection, session_id: &str, id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM journal_entry WHERE id = ?1 AND session_id = ?2", params![id, session_id]).map_err(err)?;
    Ok(())
}

/// Record that an entry was sent to Create (a voice example, a seed, or a note on a scene).
pub fn use_in(conn: &Connection, session_id: &str, id: &str, as_: &str, target_id: &str) -> Result<(), String> {
    if !USES.contains(&as_) {
        return Err(format!("Unknown use: {as_}"));
    }
    let used: String = conn
        .query_row(
            "SELECT used_in FROM journal_entry WHERE id = ?1 AND session_id = ?2",
            params![id, session_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?
        .ok_or("That entry is no longer in the journal.")?;
    let mut used: Vec<UsedIn> = json_or(&used);
    used.push(UsedIn { as_: as_.to_string(), target_id: target_id.to_string(), at: now() });
    conn.execute(
        "UPDATE journal_entry SET used_in = ?3 WHERE id = ?1 AND session_id = ?2",
        params![id, session_id, serde_json::to_string(&used).map_err(err)?],
    )
    .map_err(err)?;
    Ok(())
}

/// Write a note. `link` is `{sitting, message_ids?}`, or nothing when unlinked.
pub fn add_note(
    conn: &Connection,
    session_id: &str,
    text: &str,
    quote: Option<&str>,
    link: Option<&serde_json::Value>,
) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("A note needs some words.".into());
    }
    let story_title: String = conn
        .query_row("SELECT title FROM chat_session WHERE id = ?1", params![session_id], |r| r.get(0))
        .optional()
        .map_err(err)?
        .ok_or("That session no longer exists.")?;
    let quote = quote.map(str::trim).filter(|q| !q.is_empty());
    let link = link.filter(|l| !l.is_null()).map(|l| l.to_string());
    let id = uuid::Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO journal_note (id, session_id, story_title, text, quote, link, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![id, session_id, story_title, text, quote, link, now()],
    )
    .map_err(err)?;
    Ok(id)
}

/// Remove a note from any story.
pub fn remove_note(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM journal_note WHERE id = ?1", params![id]).map_err(err)?;
    Ok(())
}

/// Every note in every story, newest first.
pub fn all_notes(conn: &Connection) -> Result<Vec<Note>, String> {
    read_notes(conn, None)
}

/// Keepers and notes across every story, newest first, for Create's list.
pub fn refs(conn: &Connection) -> Result<Vec<JournalRef>, String> {
    let mut logs: HashMap<String, Vec<ChatMessage>> = HashMap::new();
    let mut titles: HashMap<String, String> = HashMap::new();
    {
        let mut st = conn.prepare("SELECT id, title FROM chat_session").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(err)?;
        for r in rows {
            let (id, title) = r.map_err(err)?;
            titles.insert(id, title);
        }
    }
    let mut out: Vec<(String, JournalRef)> = Vec::new();
    for (sid, e) in read_entries(conn, None)? {
        if !logs.contains_key(&sid) {
            logs.insert(sid.clone(), chat::messages(conn, &sid)?);
        }
        let log = &logs[&sid];
        out.push((
            e.created_at.clone(),
            JournalRef {
                id: e.id.clone(),
                kind: e.mark.clone(),
                text: e.quote.clone(),
                story_name: titles.get(&sid).cloned().unwrap_or_default(),
                speaker: e.speaker.clone(),
                source: Some(JournalSource { turns: turns_of(log, &e.message_ids), session_id: sid.clone(), sitting: e.sitting }),
            },
        ));
    }
    for n in read_notes(conn, None)? {
        let source = match &n.session_id {
            Some(sid) if n.link.is_some() => {
                if !logs.contains_key(sid) {
                    logs.insert(sid.clone(), chat::messages(conn, sid)?);
                }
                Some(JournalSource {
                    session_id: sid.clone(),
                    sitting: link_sitting(&n).unwrap_or(1),
                    turns: link_turns(&n, &logs[sid]),
                })
            }
            _ => None,
        };
        out.push((
            n.created_at.clone(),
            JournalRef { id: n.id.clone(), kind: "note".into(), text: n.text.clone(), story_name: n.story_title.clone(), speaker: String::new(), source },
        ));
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(out.into_iter().map(|(_, r)| r).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    /// A story with one character in the cast (a session needs one).
    fn story(conn: &Connection) -> String {
        let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Maud", "description": ""}}).to_string();
        let parsed = crate::library::parse_card(json.clone(), "json", "maud.json".into(), json.into_bytes(), None).unwrap();
        let maud = crate::library::import_parsed(conn, vec![parsed], None).unwrap().added[0].id.clone();
        chat::create_session(conn, &[maud], None, "Kit").unwrap().id
    }

    #[test]
    fn a_line_belongs_to_the_sitting_its_seq_falls_in() {
        let conn = db();
        let sid = story(&conn);
        assert_eq!(current(&conn, &sid).unwrap(), Sitting { n: 1, ended: false }, "no rows: session 1, open");
        assert_eq!(sitting_of_seq(&conn, &sid, 5).unwrap(), 1);
        for _ in 0..4 {
            chat::append(&conn, &sid, "npc", None, "…").unwrap();
        }
        assert_eq!(sitting_next(&conn, &sid).unwrap(), Sitting { n: 2, ended: false });
        chat::append(&conn, &sid, "pc", None, "later").unwrap();
        assert_eq!(sitting_of_seq(&conn, &sid, 4).unwrap(), 1, "the last line of session 1");
        assert_eq!(sitting_of_seq(&conn, &sid, 5).unwrap(), 2, "the first line of session 2");
        assert_eq!(sitting_end(&conn, &sid).unwrap(), Sitting { n: 2, ended: true });
        assert_eq!(sitting_reopen(&conn, &sid).unwrap(), Sitting { n: 2, ended: false });
        let v = view(&conn, &sid).unwrap();
        assert_eq!((v.sitting, v.sittings.iter().map(|s| s.n).collect::<Vec<_>>()), (2, vec![1, 2]));
    }

    #[test]
    fn keeps_round_trip_with_turns_and_fold_away_with_a_rewind() {
        let conn = db();
        let sid = story(&conn);
        let a = chat::append(&conn, &sid, "npc", None, "The bell rang twice.").unwrap();
        let b = chat::append(&conn, &sid, "pc", None, "I count the strokes.").unwrap();
        let c = chat::append(&conn, &sid, "npc", None, "Nobody answers.").unwrap();

        let clue = keep(&conn, &sid, &[b.id.clone()], "Kit", "count the strokes", &[Range { message_id: b.id.clone(), start: 2, end: 19 }], "clue").unwrap();
        keep(&conn, &sid, &[a.id.clone(), c.id.clone()], "Lenore", "Nobody answers.", &[], "liked").unwrap();
        let v = view(&conn, &sid).unwrap();
        assert_eq!(v.entries.len(), 2);
        assert_eq!(v.entries[0].id, clue);
        assert_eq!(v.entries[0].turns, vec![2]);
        assert_eq!(v.entries[0].clue_status.as_deref(), Some("open"));
        assert_eq!(v.entries[0].ranges, vec![Range { message_id: b.id.clone(), start: 2, end: 19 }]);
        assert_eq!(v.entries[1].turns, vec![1, 3]);
        assert_eq!(v.entries[1].clue_status, None);

        set_clue(&conn, &sid, &clue, "answered").unwrap();
        use_in(&conn, &sid, &clue, "seed", "create-1").unwrap();
        let v = view(&conn, &sid).unwrap();
        assert_eq!(v.entries[0].clue_status.as_deref(), Some("answered"));
        assert_eq!((v.entries[0].used_in[0].as_.as_str(), v.entries[0].used_in[0].target_id.as_str()), ("seed", "create-1"));
        assert!(set_clue(&conn, &sid, &v.entries[1].id, "open").is_err(), "a liked line is not a clue");

        // Rewind to the first line: the later lines are hidden, and their
        // entries stay with no turns.
        chat::rewind_to(&conn, &sid, &a.id).unwrap();
        let v = view(&conn, &sid).unwrap();
        assert_eq!(v.entries.len(), 2);
        assert_eq!(v.entries[0].turns, Vec::<usize>::new());
        assert_eq!(v.entries[1].turns, vec![1]);

        // Notes: linked to session 1, counted there; in the refs list too.
        let link = serde_json::json!({"sitting": 1, "message_ids": [a.id]});
        let note = add_note(&conn, &sid, "  Check the bell tower.  ", Some("twice"), Some(&link)).unwrap();
        add_note(&conn, &sid, "Unlinked.", None, None).unwrap();
        let v = view(&conn, &sid).unwrap();
        assert_eq!(v.notes.len(), 2);
        assert_eq!(v.notes[1].text, "Check the bell tower.");
        assert_eq!(v.all_notes, 2);
        assert_eq!(v.sittings[0].notes_linked, 1);
        let listed = refs(&conn).unwrap();
        assert_eq!(listed.len(), 4);
        let linked = listed.iter().find(|r| r.id == note).unwrap();
        assert_eq!((linked.kind.as_str(), linked.source.as_ref().map(|s| s.turns.clone())), ("note", Some(vec![1])));

        remove(&conn, &sid, &clue).unwrap();
        remove_note(&conn, &note).unwrap();
        let v = view(&conn, &sid).unwrap();
        assert_eq!((v.entries.len(), v.notes.len(), v.all_notes), (1, 1, 1));
        assert!(add_note(&conn, &sid, "  ", None, None).is_err());
    }
}
