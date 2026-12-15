//! Staged entrances (Kyma Canon, backstage): a library character set to come
//! on later, on a cue in plain words ("someone asks about Thursday").
//!
//! After each line the player sends, one utility call asks whether a cue has
//! come. The first that has fires: the character joins the session's cast and
//! speaks next, and only once, since the arrival is read back from the log
//! (`arrival`) until they have answered. Rewind past the line it fired on puts
//! the entrance back on deck (`rewind`). Backstage writes the rows; this
//! module only moves them between waiting and entered.

use std::collections::HashSet;

use rusqlite::{params, Connection, OptionalExtension};

use crate::chat::{self, ChatMessage};
use crate::library::LibraryState;
use crate::llm::anthropic::ApiMessage;
use crate::llm::LlmState;

/// Lines the cue check reads: the player's line and the few before it.
const CUE_LINES: usize = 6;

/// An entrance on deck, waiting for its cue.
#[derive(Debug, Clone, PartialEq)]
pub struct Entrance {
    pub id: String,
    pub character_id: String,
    /// "with the logbook"; may be empty.
    pub what: String,
    /// "someone asks about Thursday".
    pub cue: String,
}

/// A character who came in on the latest line and has not answered yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Arrival {
    pub character_id: String,
    pub what: String,
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// The entrances still on deck, oldest first.
pub fn waiting(conn: &Connection, session_id: &str) -> Result<Vec<Entrance>, String> {
    let mut st = conn
        .prepare(
            "SELECT id, character_id, what, cue FROM staged_entrance
             WHERE session_id = ?1 AND state = 'waiting' ORDER BY created_at, rowid",
        )
        .map_err(err)?;
    let rows = st
        .query_map(params![session_id], |r| {
            Ok(Entrance { id: r.get(0)?, character_id: r.get(1)?, what: r.get(2)?, cue: r.get(3)? })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// The cue check's prompt: the last few lines, then the cues by local id
/// (`e1`, `e2` ...), which the answer names.
pub fn prompt(log: &[ChatMessage], names: &dyn Fn(&ChatMessage) -> String, waiting: &[Entrance]) -> String {
    let mut p = String::from(
        "You watch a role-play story for the moment a character is due to walk in. Each cue says, in plain words, when that character arrives.\n\n",
    );
    p.push_str(&format!("Turn {}. The last lines (number. speaker: text):\n", log.len()));
    let start = log.len().saturating_sub(CUE_LINES);
    for (i, m) in log.iter().enumerate().skip(start) {
        let text = crate::turn::heard(m);
        p.push_str(&format!("{}. {}: {}\n", i + 1, names(m), text.replace('\n', " ")));
    }
    p.push_str("\nCues not yet come (id: cue):\n");
    for (i, e) in waiting.iter().enumerate() {
        p.push_str(&format!("e{}: {}\n", i + 1, e.cue.replace('\n', " ")));
    }
    p.push_str(
        "\nWhich cues has the story now reached? A cue has come only when these lines make that moment happen. \
Most cues have not come yet; list only the ones that clearly have. Answer with only a fenced block of the ids that have come, \
most likely first, or an empty list:\n```cues\n[\"e1\"]\n```",
    );
    p
}

/// Read the cue check's answer as indexes into `waiting`. Accepts ids like
/// "e2" or bare numbers, in a ```cues or ```json block or a bare list; ids
/// that match no cue are dropped.
pub fn parse_cues(text: &str, count: usize) -> Result<Vec<usize>, String> {
    let body = ["```cues", "```json", "```"]
        .iter()
        .find_map(|tag| {
            let start = text.find(tag)? + tag.len();
            let end = text[start..].find("```")? + start;
            Some(text[start..end].trim())
        })
        .unwrap_or_else(|| text.trim());
    let body = match (body.find('['), body.rfind(']')) {
        (Some(a), Some(b)) if b > a => &body[a..=b],
        _ => return Err("No list of cues in the answer.".into()),
    };
    let ids: Vec<serde_json::Value> = serde_json::from_str(body).map_err(|e| format!("Cues not readable: {e}"))?;
    Ok(ids
        .iter()
        .filter_map(|v| {
            let n = match v {
                serde_json::Value::String(s) => s.trim().trim_start_matches('e').parse::<usize>().ok()?,
                serde_json::Value::Number(n) => n.as_u64()? as usize,
                _ => return None,
            };
            n.checked_sub(1)
        })
        .filter(|i| *i < count)
        .collect())
}

/// Bring the entrance in: the character joins the cast, and the entrance is
/// entered on `line_id`, the player's line. Only from waiting.
pub fn fire(conn: &Connection, session_id: &str, e: &Entrance, line_id: &str) -> Result<(), String> {
    chat::add_member(conn, session_id, &e.character_id)?;
    conn.execute(
        "UPDATE staged_entrance SET state = 'entered', fired_message_id = ?2 WHERE id = ?1 AND state = 'waiting'",
        params![e.id, line_id],
    )
    .map_err(err)?;
    Ok(())
}

/// The arrival that still owes a reply: the latest entered entrance whose
/// line is visible, if its character has not spoken since.
pub fn arrival(conn: &Connection, session_id: &str) -> Result<Option<Arrival>, String> {
    let latest: Option<(String, String, i64)> = conn
        .query_row(
            "SELECT e.character_id, e.what, m.seq FROM staged_entrance e
             JOIN chat_message m ON m.id = e.fired_message_id AND m.hidden_at IS NULL
             WHERE e.session_id = ?1 AND e.state = 'entered' ORDER BY m.seq DESC LIMIT 1",
            params![session_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(err)?;
    let Some((character_id, what, seq)) = latest else { return Ok(None) };
    let answered: bool = conn
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM chat_message WHERE session_id = ?1 AND hidden_at IS NULL AND kind = 'npc' AND seq > ?2)",
            params![session_id, seq],
            |r| r.get(0),
        )
        .map_err(err)?;
    Ok((!answered).then_some(Arrival { character_id, what }))
}

/// The frame line for the arriving character's reply.
pub fn arrival_lane(a: &Arrival) -> String {
    let what = a.what.trim();
    let now = match what {
        "" => "You arrive now.".to_string(),
        w if w.to_lowercase().starts_with("with ") => format!("You arrive now, {w}."),
        w => format!("You arrive now. You bring {w}."),
    };
    format!(
        "\n\n{now} Come in naturally, in your own voice, for your own reasons. Nothing outside the story arranged this, so don't remark on how or why you were sent for."
    )
}

/// Rewind, with entrances: hide the lines after `message_id`, then put back
/// on deck any entrance that fired on a line now hidden.
pub fn rewind(conn: &Connection, session_id: &str, message_id: &str) -> Result<usize, String> {
    let hidden = chat::rewind_to(conn, session_id, message_id)?;
    fold_back(conn, session_id)?;
    Ok(hidden)
}

/// An entrance whose line is hidden goes back to waiting. A character it
/// brought in who has no visible line leaves the cast again.
pub fn fold_back(conn: &Connection, session_id: &str) -> Result<(), String> {
    let log = chat::messages(conn, session_id)?;
    let visible: HashSet<&str> = log.iter().map(|m| m.id.as_str()).collect();
    let entered: Vec<(String, String, Option<String>)> = {
        let mut st = conn
            .prepare("SELECT id, character_id, fired_message_id FROM staged_entrance WHERE session_id = ?1 AND state = 'entered'")
            .map_err(err)?;
        let rows = st
            .query_map(params![session_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (id, character_id, fired) in entered {
        if fired.as_deref().is_some_and(|f| visible.contains(f)) {
            continue;
        }
        conn.execute("UPDATE staged_entrance SET state = 'waiting', fired_message_id = NULL WHERE id = ?1", params![id])
            .map_err(err)?;
        let spoke = log.iter().any(|m| m.kind == "npc" && m.character_id.as_deref() == Some(character_id.as_str()));
        if !spoke {
            chat::remove_member(conn, session_id, &character_id)?;
        }
    }
    Ok(())
}

/// The cue check after a player's line (`line_id`). One utility call when any
/// entrance is on deck; the first cue that has come fires. Returns the
/// character who came in, if one did. Nothing fires on a model error.
pub async fn cue_check(lib: &LibraryState, llm: &LlmState, session_id: &str, line_id: &str) -> Result<Option<String>, String> {
    let (prompt, waiting) = {
        let conn = lib.db.lock().map_err(err)?;
        let waiting = waiting(&conn, session_id)?;
        if waiting.is_empty() {
            return Ok(None);
        }
        let log = chat::story(&conn, session_id)?;
        let cast = chat::cast_cards(&conn, session_id)?;
        let user = chat::get_session(&conn, session_id)?.user_name;
        let names = |m: &ChatMessage| match (m.kind.as_str(), m.character_id.as_deref()) {
            ("npc", Some(id)) => cast.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_else(|| "Someone".into()),
            ("scene", _) => "Narration".into(),
            ("check", _) | ("combat", _) => "Kyma".into(),
            _ => if user.trim().is_empty() { "Player".into() } else { format!("{} (player)", user.trim()) },
        };
        (prompt(&log, &names, &waiting), waiting)
    };
    let (cfg, _) = crate::llm::ask::background_lane(llm).ok_or_else(|| crate::llm::NOT_CONFIGURED.to_string())?;
    let (text, _) = crate::llm::ask::ask_decision(
        &llm.client,
        &cfg,
        "You judge story moments precisely and briefly. You answer only in the format asked.",
        vec![ApiMessage { role: "user".into(), content: prompt }],
    )
    .await?;
    let picks = parse_cues(&text, waiting.len())?;
    let Some(&i) = picks.first() else { return Ok(None) };
    let e = &waiting[i];
    let conn = lib.db.lock().map_err(err)?;
    fire(&conn, session_id, e, line_id)?;
    log::info!("[staging] {session_id}: {} comes in ({})", e.character_id, e.cue);
    Ok(Some(e.character_id.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The backstage table (library.db v23), so these tests stand on their own.
    const TABLE: &str = "CREATE TABLE IF NOT EXISTS staged_entrance (
        id TEXT PRIMARY KEY,
        session_id TEXT NOT NULL REFERENCES chat_session(id) ON DELETE CASCADE,
        character_id TEXT NOT NULL,
        what TEXT NOT NULL DEFAULT '',
        cue TEXT NOT NULL,
        state TEXT NOT NULL DEFAULT 'waiting' CHECK (state IN ('waiting','due','entered','withdrawn')),
        fired_message_id TEXT,
        created_at TEXT NOT NULL
    );";

    /// A session with Maud in the cast, and Bram on deck with a cue.
    fn session() -> (Connection, String, String, String) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn.execute_batch(TABLE).unwrap();
        let mut ids = Vec::new();
        for name in ["Maud", "Bram"] {
            let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0",
                "data": {"name": name, "description": "", "personality": "", "scenario": "", "first_mes": "", "mes_example": ""}}).to_string();
            let p = crate::library::parse_card(json.clone(), "json", format!("{name}.json"), json.into_bytes(), None).unwrap();
            ids.push(crate::library::import_parsed(&conn, vec![p], None).unwrap().added.remove(0).id);
        }
        let sid = chat::create_session(&conn, &[ids[0].clone()], None, "Kit").unwrap().id;
        conn.execute(
            "INSERT INTO staged_entrance (id, session_id, character_id, what, cue, created_at) VALUES ('en1', ?1, ?2, 'with the logbook', 'someone asks about Thursday', '2026-10-16')",
            params![sid, ids[1]],
        )
        .unwrap();
        (conn, sid, ids[0].clone(), ids[1].clone())
    }

    fn state(conn: &Connection) -> (String, Option<String>) {
        conn.query_row("SELECT state, fired_message_id FROM staged_entrance WHERE id = 'en1'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
    }

    #[test]
    fn cue_answers_parse_leniently_and_drop_unknown_ids() {
        assert_eq!(parse_cues("```cues\n[\"e2\"]\n```", 3).unwrap(), vec![1]);
        assert_eq!(parse_cues("Sure.\n```json\n[1, \"e9\", \"e1\"]\n```", 3).unwrap(), vec![0, 0]);
        assert_eq!(parse_cues("```cues\n[]\n```", 3).unwrap(), Vec::<usize>::new());
        assert_eq!(parse_cues("[\"e3\"]", 3).unwrap(), vec![2]);
        assert!(parse_cues("Nothing has come.", 3).is_err());
    }

    #[test]
    fn the_cue_check_prompt_numbers_lines_and_names_the_cues() {
        let (conn, sid, _, _) = session();
        chat::append(&conn, &sid, "pc", None, "Does anyone know about Thursday?").unwrap();
        let log = chat::messages(&conn, &sid).unwrap();
        let w = waiting(&conn, &sid).unwrap();
        let p = prompt(&log, &|m| if m.kind == "pc" { "Kit (player)".into() } else { "Maud".into() }, &w);
        assert!(p.contains("e1: someone asks about Thursday"));
        assert!(p.contains("1. Kit (player): Does anyone know about Thursday?"));
    }

    #[test]
    fn an_entrance_fires_once_joins_the_cast_and_is_arrived_until_it_answers() {
        let (conn, sid, maud, bram) = session();
        chat::append(&conn, &sid, "pc", None, "Anyone know about Thursday?").unwrap();
        let line = chat::messages(&conn, &sid).unwrap().last().unwrap().id.clone();
        let w = waiting(&conn, &sid).unwrap();
        fire(&conn, &sid, &w[0], &line).unwrap();
        assert_eq!(state(&conn), ("entered".into(), Some(line.clone())));
        let cast: Vec<String> = chat::cast_cards(&conn, &sid).unwrap().into_iter().map(|c| c.id).collect();
        assert_eq!(cast, vec![maud.clone(), bram.clone()]);
        // Bram owes a reply, and the lane says he has just come in.
        let a = arrival(&conn, &sid).unwrap().unwrap();
        assert_eq!((a.character_id.as_str(), a.what.as_str()), (bram.as_str(), "with the logbook"));
        assert!(arrival_lane(&a).contains("You arrive now, with the logbook."));
        // Once Bram has answered, it no longer counts; nothing waits any more.
        chat::append(&conn, &sid, "npc", Some(&bram), "Thursday? Hm.").unwrap();
        assert!(arrival(&conn, &sid).unwrap().is_none());
        assert!(waiting(&conn, &sid).unwrap().is_empty());
    }

    #[test]
    fn rewind_resets_an_entrance_and_takes_its_guest_out_of_the_cast() {
        let (conn, sid, maud, bram) = session();
        chat::append(&conn, &sid, "pc", None, "Hello, Maud.").unwrap();
        let before = chat::messages(&conn, &sid).unwrap().last().unwrap().id.clone();
        chat::append(&conn, &sid, "pc", None, "Anyone know about Thursday?").unwrap();
        let line = chat::messages(&conn, &sid).unwrap().last().unwrap().id.clone();
        let w = waiting(&conn, &sid).unwrap();
        fire(&conn, &sid, &w[0], &line).unwrap();
        chat::append(&conn, &sid, "npc", Some(&maud), "Sure.").unwrap();
        // Rewind to the line before the arrival: the entrance is on deck again,
        // and Bram, who has no visible line, leaves the cast.
        rewind(&conn, &sid, &before).unwrap();
        assert_eq!(state(&conn), ("waiting".into(), None));
        let cast: Vec<String> = chat::cast_cards(&conn, &sid).unwrap().into_iter().map(|c| c.id).collect();
        assert_eq!(cast, vec![maud.clone()]);
        assert!(!cast.contains(&bram));
        assert!(arrival(&conn, &sid).unwrap().is_none());
        // It can come in again, on a fresh line.
        chat::append(&conn, &sid, "pc", None, "Thursday, then?").unwrap();
        let line2 = chat::messages(&conn, &sid).unwrap().last().unwrap().id.clone();
        let w = waiting(&conn, &sid).unwrap();
        fire(&conn, &sid, &w[0], &line2).unwrap();
        assert_eq!(state(&conn), ("entered".into(), Some(line2)));
    }

    #[test]
    fn a_rewind_to_the_arrival_line_keeps_the_arrival() {
        let (conn, sid, _, bram) = session();
        chat::append(&conn, &sid, "pc", None, "Anyone know about Thursday?").unwrap();
        let line = chat::messages(&conn, &sid).unwrap().last().unwrap().id.clone();
        let w = waiting(&conn, &sid).unwrap();
        fire(&conn, &sid, &w[0], &line).unwrap();
        chat::append(&conn, &sid, "npc", Some(&bram), "Thursday? Hm.").unwrap();
        // Bram's own line goes with the rewind, but the arrival line stands,
        // so the entrance stays entered and Bram stays in the cast.
        rewind(&conn, &sid, &line).unwrap();
        assert_eq!(state(&conn), ("entered".into(), Some(line)));
        assert!(chat::cast_cards(&conn, &sid).unwrap().iter().any(|c| c.id == bram));
    }
}
