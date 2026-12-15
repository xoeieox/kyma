//! Compaction: what happened in the lines that no longer fit the model's
//! view, kept as short summaries (D-070).
//!
//! Each summary is written from the transcript lines themselves, never from
//! an earlier summary, so drift can't compound (ENGINE 2.8; SillyTavern's
//! Summarize builds on its previous summary, which is the trap). Facts live
//! in the canon ledger, not here: a summary is texture and sequence, and can
//! always be written again. A summary stands only while the last line it
//! covers is visible, so Rewind past it drops it, as with canon facts.

use rusqlite::{params, Connection};
use serde::Serialize;

use crate::chat::{self, ChatMessage};

/// library.db v21.
pub const SCHEMA_V21: &str = "
CREATE TABLE IF NOT EXISTS chat_summary (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES chat_session(id) ON DELETE CASCADE,
    from_seq INTEGER NOT NULL,
    to_seq INTEGER NOT NULL,
    text TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS chat_summary_session ON chat_summary(session_id, to_seq);
PRAGMA user_version = 21;
";

/// Defaults, changed in Settings › Context.
/// Out-of-view lines before a summary is worth a call.
pub const MIN_LINES: usize = 6;
/// Most lines one summary covers.
pub const MAX_LINES: usize = 30;
/// Budget for the summaries in the prompt, in characters; the newest win.
pub const LANE_CHARS: usize = 3_000;
/// Most transcript characters one summary is written from (about 4k tokens),
/// so a backlog of long replies doesn't become one huge background call.
/// At least `min` lines (or one) always go in.
pub const MAX_CHARS: usize = 16_000;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Summary {
    pub id: String,
    pub from_seq: i64,
    pub to_seq: i64,
    pub text: String,
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// The summaries that still stand: the last line each covers is visible.
pub fn standing(conn: &Connection, session_id: &str, log: &[ChatMessage]) -> Result<Vec<Summary>, String> {
    let visible: std::collections::HashSet<i64> = log.iter().map(|m| m.seq).collect();
    let mut st = conn
        .prepare("SELECT id, from_seq, to_seq, text FROM chat_summary WHERE session_id = ?1 ORDER BY created_at, rowid")
        .map_err(err)?;
    let rows = st
        .query_map(params![session_id], |r| Ok(Summary { id: r.get(0)?, from_seq: r.get(1)?, to_seq: r.get(2)?, text: r.get(3)? }))
        .map_err(err)?;
    let mut out: Vec<Summary> = Vec::new();
    for r in rows {
        let s = r.map_err(err)?;
        if !visible.contains(&s.to_seq) {
            continue;
        }
        // A newer summary replaces any older one it overlaps.
        out.retain(|o| o.to_seq < s.from_seq || o.from_seq > s.to_seq);
        out.push(s);
    }
    out.sort_by_key(|s| s.to_seq);
    Ok(out)
}

pub fn store(conn: &Connection, session_id: &str, from_seq: i64, to_seq: i64, text: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO chat_summary (id, session_id, from_seq, to_seq, text, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![uuid::Uuid::new_v4().to_string(), session_id, from_seq, to_seq, text.trim(), chrono::Utc::now().to_rfc3339()],
    )
    .map_err(err)?;
    Ok(())
}

/// The out-of-view lines no summary covers yet, oldest first, at most
/// `max` of them; `None` when fewer than `min` are waiting.
pub fn due<'a>(log: &'a [ChatMessage], history_from: usize, done: &[Summary], min: usize, max: usize) -> Option<&'a [ChatMessage]> {
    let waiting = waiting(log, history_from, done);
    if waiting.len() < min.max(1) {
        return None;
    }
    let mut n = waiting.len().min(max.max(min).max(1));
    // Long replies: stop at MAX_CHARS, keeping at least `min` lines.
    let mut used = 0;
    for (i, m) in waiting[..n].iter().enumerate() {
        used += m.content.chars().count();
        if used > MAX_CHARS && i >= min.max(1) {
            n = i;
            break;
        }
    }
    Some(&waiting[..n])
}

/// The out-of-view lines no standing summary covers, oldest first.
pub fn waiting<'a>(log: &'a [ChatMessage], history_from: usize, done: &[Summary]) -> &'a [ChatMessage] {
    let covered = done.iter().map(|s| s.to_seq).max().unwrap_or(0);
    let out_of_view = &log[..history_from.min(log.len())];
    match out_of_view.iter().position(|m| m.seq > covered) {
        Some(start) => &out_of_view[start..],
        None => &[],
    }
}

/// The prompt for one summary. Only transcript lines go in.
pub fn prompt(lines: &[ChatMessage], names: &dyn Fn(&ChatMessage) -> String, mods: &[&dyn crate::gate::Mod]) -> String {
    let mut p = String::from(
        "Here is a stretch of a role-play story. Summarize what happened in it, in order, as one short paragraph \
(at most 150 words): events, decisions, who did what to whom, changes of place, clothing, possessions or \
relationships, and how things stand at the end. Past tense, plain words, no commentary. Leave out anything said \
only out of character in ((double parentheses)).\n\n",
    );
    // A test table's guide lines are outside the story.
    // A fight's declarations and hand-overs aren't events; only what was settled is.
    let untold = |m: &chat::ChatMessage| crate::gate::heard(mods, m) == crate::gate::Heard::Untold;
    for m in lines.iter().filter(|m| chat::is_story(m) && !untold(m)) {
        let text = if m.kind == "check" {
            crate::checks::of(m).map(|c| crate::checks::model_line(&c)).unwrap_or_else(|| chat::model_text(&m.content))
        } else if crate::gate::writes(mods, &m.kind) {
            match crate::gate::heard(mods, m) {
                crate::gate::Heard::Told(t) => t,
                _ => chat::model_text(&m.content),
            }
        } else {
            crate::turn::heard(m)
        };
        p.push_str(&format!("{}: {}\n\n", names(m), text.trim()));
    }
    p.push_str("Answer with the paragraph only.");
    p
}

/// What the model is told of the lines it can no longer see: the summaries
/// that end before `history_from`, newest kept when over budget.
pub fn lane(done: &[Summary], log: &[ChatMessage], history_from: usize, chars: usize) -> String {
    let first_seen = log.get(history_from).map(|m| m.seq).unwrap_or(i64::MAX);
    let mut picked: Vec<&Summary> = Vec::new();
    let mut used = 0;
    for s in done.iter().rev().filter(|s| s.to_seq < first_seen) {
        if !picked.is_empty() && used + s.text.len() > chars {
            break;
        }
        used += s.text.len();
        picked.push(s);
    }
    if picked.is_empty() {
        return String::new();
    }
    picked.reverse();
    let mut out = String::from("\n\n## Earlier in this story\nWhat happened before the lines you can see, in order:\n");
    for s in picked {
        out.push('\n');
        out.push_str(s.text.trim());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(seq: i64, content: &str) -> ChatMessage {
        ChatMessage {
            id: format!("m{seq}"),
            seq,
            kind: "npc".into(),
            character_id: None,
            content: content.into(),
            created_at: String::new(),
            event_seq: None,
            edited: false,
            beat: None,
            test: false,
            turn: None,
        }
    }

    fn sum(from: i64, to: i64, text: &str) -> Summary {
        Summary { id: format!("s{from}-{to}"), from_seq: from, to_seq: to, text: text.into() }
    }

    #[test]
    fn due_waits_for_enough_uncovered_lines_out_of_view() {
        let log: Vec<_> = (1..=40).map(|i| msg(i, "x")).collect();
        assert!(due(&log, 5, &[], MIN_LINES, MAX_LINES).is_none());
        assert_eq!(due(&log, 8, &[], MIN_LINES, MAX_LINES).unwrap().len(), 8);
        assert!(due(&log, 8, &[], 10, MAX_LINES).is_none());
        assert_eq!(due(&log, 20, &[], 3, 5).unwrap().len(), 5);
        assert_eq!(due(&log, 39, &[], MIN_LINES, MAX_LINES).unwrap().len(), MAX_LINES);
        // Lines 1..8 already summarized: 9..12 isn't enough yet, 9..20 is.
        assert!(due(&log, 12, &[sum(1, 8, "a")], MIN_LINES, MAX_LINES).is_none());
        let d = due(&log, 20, &[sum(1, 8, "a")], MIN_LINES, MAX_LINES).unwrap();
        assert_eq!((d[0].seq, d.len()), (9, 12));
    }

    #[test]
    fn due_stops_a_stretch_of_long_lines_at_the_character_cap() {
        let long = "x".repeat(3_000);
        let log: Vec<_> = (1..=40).map(|i| msg(i, &long)).collect();
        // 30 lines of 3k would be 90k characters; 16k holds five, plus the one that crosses.
        let d = due(&log, 35, &[], MIN_LINES, MAX_LINES).unwrap();
        assert_eq!(d.len(), MIN_LINES);
        assert_eq!(due(&log, 35, &[], 2, MAX_LINES).unwrap().len(), 5);
        assert_eq!(waiting(&log, 35, &[sum(1, 30, "a")]).len(), 5);
        assert!(waiting(&log, 0, &[]).is_empty());
    }

    #[test]
    fn lane_keeps_out_of_view_summaries_newest_first_within_budget() {
        let log: Vec<_> = (1..=40).map(|i| msg(i, "x")).collect();
        let done = vec![sum(1, 10, "First."), sum(11, 20, "Second."), sum(21, 30, "Third.")];
        let l = lane(&done, &log, 25, LANE_CHARS); // line 26 is the first in view
        assert!(l.contains("First.") && l.contains("Second.") && !l.contains("Third."));
        assert!(l.find("First.").unwrap() < l.find("Second.").unwrap());
        let big = vec![sum(1, 10, &"a".repeat(2500)), sum(11, 20, &"b".repeat(2500))];
        let l = lane(&big, &log, 30, LANE_CHARS);
        assert!(l.contains("bbb") && !l.contains("aaa"));
        assert_eq!(lane(&done, &log, 0, LANE_CHARS), "");
    }

    #[test]
    fn rewind_drops_a_summary_and_a_newer_one_replaces_it() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0",
            "data": {"name": "Maud", "description": "", "personality": "", "scenario": "", "first_mes": "", "mes_example": ""}}).to_string();
        let p = crate::library::parse_card(json.clone(), "json", "m.json".into(), json.into_bytes(), None).unwrap();
        let card = crate::library::import_parsed(&conn, vec![p], None).unwrap().added.remove(0).id;
        let sid = chat::create_session(&conn, &[card], None, "Kit").unwrap().id;
        for i in 0..10 {
            chat::append(&conn, &sid, "pc", None, &format!("line {i}")).unwrap();
        }
        let log = chat::messages(&conn, &sid).unwrap();
        store(&conn, &sid, log[0].seq, log[7].seq, "Old.").unwrap();
        assert_eq!(standing(&conn, &sid, &log).unwrap().len(), 1);
        chat::rewind_to(&conn, &sid, &log[4].id).unwrap();
        let log2 = chat::messages(&conn, &sid).unwrap();
        assert!(standing(&conn, &sid, &log2).unwrap().is_empty());
        for i in 0..6 {
            chat::append(&conn, &sid, "pc", None, &format!("again {i}")).unwrap();
        }
        let log3 = chat::messages(&conn, &sid).unwrap();
        store(&conn, &sid, log3[0].seq, log3[8].seq, "New.").unwrap();
        let s = standing(&conn, &sid, &log3).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].text, "New.");
    }

    #[test]
    fn prompt_is_built_from_lines_only() {
        let p = prompt(&[msg(1, "She lit the lamp."), msg(2, "((brb))")], &|_| "Maud".into(), &[]);
        assert!(p.contains("Maud: She lit the lamp."));
        assert!(!p.to_lowercase().contains("previous summary"));
    }
}
