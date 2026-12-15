//! Backstage (Canon handoff part 2): the room behind the stage, where the
//! player sets up what comes next with Kyma. Going there pauses the scene.
//!
//! Rules this module keeps (SPEC-BACKSTAGE, D-056, D-079, D-081, D-085, D-087):
//! - Nothing said backstage enters the log or is voiced in the fiction.
//! - Kyma proposes, the player accepts. A reply's facts and entrance are
//!   stored as a pending proposal and touch nothing until accepted.
//! - Accepted facts are set, not in play yet (`canon_fact.unsaid = 1`). The
//!   model hears them only through the people who know them (`knows`).
//! - An accepted entrance is a staged entrance, waiting for its cue. The
//!   engine (`staging.rs`) brings the character in, not this module.
//! - V0 is Kyma only: the cast are not talked to as actors here.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::assist;
use crate::canon;
use crate::chat::{self, ChatMessage};
use crate::llm::anthropic::ApiMessage;
use crate::scenes;
use crate::things;

/// library.db v23: Backstage's conversation, and entrances set for later.
pub const SCHEMA_V23: &str = r#"
CREATE TABLE IF NOT EXISTS backstage_turn (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES chat_session(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('kyma','you','card')),
    content TEXT NOT NULL,
    proposal TEXT,
    state TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS backstage_turn_session ON backstage_turn(session_id, created_at);
CREATE TABLE IF NOT EXISTS staged_entrance (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES chat_session(id) ON DELETE CASCADE,
    character_id TEXT NOT NULL,
    what TEXT NOT NULL DEFAULT '',
    cue TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'waiting' CHECK (state IN ('waiting','due','entered','withdrawn')),
    fired_message_id TEXT,
    created_at TEXT NOT NULL
);
PRAGMA user_version = 23;
"#;

/// Most facts one proposal carries.
pub const MAX_FACTS: usize = 6;
/// Lines of the scene shown to Kyma as context (read only).
const LOG_CONTEXT: usize = 8;
/// Accepted canon shown to Kyma.
const CANON_CONTEXT: usize = 40;
/// Library characters listed as "library" in the cast.
const LIBRARY_SHOWN: usize = 30;

// ───────────────────────── shapes ─────────────────────────

/// A fact Kyma proposes (or the player edits): who it is about, and who knows it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ProposedFact {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub text: String,
    /// Character ids, or `pc` for the player.
    #[serde(default)]
    pub knows: Vec<String>,
}

/// A library character to bring in, once the cue comes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ProposedEntrance {
    #[serde(default)]
    pub character_id: String,
    #[serde(default)]
    pub what: String,
    #[serde(default)]
    pub cue: String,
}

/// What Kyma suggests in one reply. Stored as JSON on its turn.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Proposal {
    #[serde(default)]
    pub facts: Vec<ProposedFact>,
    #[serde(default)]
    pub entrance: Option<ProposedEntrance>,
}

impl Proposal {
    fn is_empty(&self) -> bool {
        self.facts.is_empty() && self.entrance.is_none()
    }
}

/// One line of the backstage conversation. `content` for a `card` turn is JSON
/// `{kind, id, name, sub}`.
#[derive(Debug, Clone, Serialize)]
pub struct Turn {
    pub id: String,
    /// kyma | you | card
    pub role: String,
    pub content: String,
    pub proposal: Option<Proposal>,
    /// For a proposal: pending | accepted | set-aside.
    pub state: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SetFact {
    pub id: String,
    pub kind: String,
    pub subject: String,
    pub text: String,
    pub knows: Vec<Named>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Staged {
    pub id: String,
    pub character_id: String,
    pub name: String,
    pub what: String,
    pub cue: String,
    /// waiting | due
    pub state: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Pause {
    pub name: String,
    pub line: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CastRow {
    pub id: String,
    pub name: String,
    /// on stage | on deck | library
    #[serde(rename = "where")]
    pub where_: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PropRow {
    pub id: String,
    pub name: String,
    /// Whose it is or where it is, from the item's whereabouts.
    pub holder: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SettingRow {
    pub id: String,
    pub name: String,
    #[serde(rename = "where")]
    pub where_: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SceneRow {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct JournalRow {
    pub story_id: String,
    pub name: String,
    pub kept: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackstageView {
    pub turns: Vec<Turn>,
    pub set: Vec<SetFact>,
    pub staged: Vec<Staged>,
    pub paused_at: Option<Pause>,
    pub cast: Vec<CastRow>,
    pub props: Vec<PropRow>,
    pub settings: Vec<SettingRow>,
    pub scenes: Vec<SceneRow>,
    pub journals: Vec<JournalRow>,
    pub following: Vec<String>,
}

/// A card on the table this talk: person, item, setting, scene or journal.
#[derive(Debug, Clone)]
struct Card {
    kind: String,
    id: String,
    name: String,
}

// ───────────────────────── small helpers ─────────────────────────

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn ensure_session(conn: &Connection, sid: &str) -> Result<(), String> {
    let found: Option<String> = conn
        .query_row("SELECT id FROM chat_session WHERE id = ?1", params![sid], |r| r.get(0))
        .optional()
        .map_err(err)?;
    found.map(|_| ()).ok_or_else(|| "That session no longer exists.".to_string())
}

/// The player's name in this story ("You" when it is blank).
fn player_name(conn: &Connection, sid: &str) -> String {
    let n: String = conn
        .query_row("SELECT user_name FROM chat_session WHERE id = ?1", params![sid], |r| r.get(0))
        .unwrap_or_default();
    if n.trim().is_empty() {
        "You".into()
    } else {
        n.trim().to_string()
    }
}

fn person_name(conn: &Connection, id: &str) -> Option<String> {
    chat::card(conn, id).ok().flatten().map(|c| c.name)
}

/// Name for an id in a `knows` list: the player for `pc`.
fn name_for(conn: &Connection, id: &str, user: &str) -> String {
    if id == "pc" {
        user.to_string()
    } else {
        person_name(conn, id).unwrap_or_else(|| "Someone".into())
    }
}

fn speaker(conn: &Connection, m: &ChatMessage, user: &str) -> String {
    match m.kind.as_str() {
        "npc" => m.character_id.as_deref().and_then(|id| person_name(conn, id)).unwrap_or_else(|| "Someone".into()),
        "scene" => "Narration".into(),
        "check" => "Roll".into(),
        "combat" => "Fight".into(),
        _ => user.to_string(),
    }
}

fn clean_kind(kind: &str) -> String {
    let k = kind.trim().to_lowercase();
    if canon::KINDS.contains(&k.as_str()) {
        k
    } else {
        "thing".into()
    }
}

fn join_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        _ => format!("{} and {}", names[..names.len() - 1].join(", "), names[names.len() - 1]),
    }
}

/// The last sentence of a line, at most 90 characters.
fn last_sentence(text: &str) -> String {
    // A piece with no words ('"' after a closing full stop, '*') belongs to
    // the sentence before it.
    let mut parts: Vec<String> = Vec::new();
    for piece in text.split_inclusive(|c| matches!(c, '.' | '!' | '?' | '\n')).map(str::trim) {
        if piece.chars().any(char::is_alphanumeric) || parts.is_empty() {
            parts.push(piece.to_string());
        } else if let Some(prev) = parts.last_mut() {
            prev.push_str(piece);
        }
    }
    parts.retain(|s| s.chars().any(char::is_alphanumeric));
    let last = parts.last().map(String::as_str).unwrap_or("").trim_matches(|c| matches!(c, '*' | '_' | '"' | '“' | '”' | ' '));
    if last.chars().count() > 90 {
        format!("{}…", last.chars().take(89).collect::<String>())
    } else {
        last.to_string()
    }
}

// ───────────────────────── turns ─────────────────────────

fn turns(conn: &Connection, sid: &str) -> Result<Vec<Turn>, String> {
    let mut st = conn
        .prepare("SELECT id, role, content, proposal, state, created_at FROM backstage_turn WHERE session_id = ?1 ORDER BY created_at, rowid")
        .map_err(err)?;
    let rows = st
        .query_map(params![sid], |r| {
            let p: Option<String> = r.get(3)?;
            Ok(Turn {
                id: r.get(0)?,
                role: r.get(1)?,
                content: r.get(2)?,
                proposal: p.and_then(|s| serde_json::from_str(&s).ok()),
                state: r.get(4)?,
                created_at: r.get(5)?,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn insert_turn(conn: &Connection, sid: &str, role: &str, content: &str, proposal: Option<&Proposal>, state: Option<&str>) -> Result<String, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let p = match proposal {
        Some(p) => Some(serde_json::to_string(p).map_err(err)?),
        None => None,
    };
    conn.execute(
        "INSERT INTO backstage_turn (id, session_id, role, content, proposal, state, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![id, sid, role, content, p, state, now()],
    )
    .map_err(err)?;
    Ok(id)
}

fn card_of(t: &Turn) -> Option<Card> {
    let v: Value = serde_json::from_str(&t.content).ok()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    Some(Card { kind: s("kind"), id: s("id"), name: s("name") })
}

/// Kyma's first line: names the last NPC speaker, or says the scene is paused.
pub fn opening(conn: &Connection, sid: &str) -> Result<String, String> {
    let log = chat::messages(conn, sid)?;
    let name = log.iter().rev().find(|m| m.kind == "npc").and_then(|m| m.character_id.as_deref()).and_then(|id| person_name(conn, id));
    Ok(match name {
        Some(n) => format!("The scene's paused on {n}'s line. What are we setting up?"),
        None => "The scene's paused. What are we setting up?".into(),
    })
}

// ───────────────────────── the view ─────────────────────────

fn set_facts(conn: &Connection, sid: &str, user: &str) -> Result<Vec<SetFact>, String> {
    let mut st = conn
        .prepare("SELECT id, kind, subject, text, knows FROM canon_fact WHERE session_id = ?1 AND unsaid = 1 ORDER BY created_at, rowid")
        .map_err(err)?;
    let rows: Vec<(String, String, String, String, String)> = st
        .query_map(params![sid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    Ok(rows
        .into_iter()
        .map(|(id, kind, subject, text, knows)| {
            let ids: Vec<String> = serde_json::from_str(&knows).unwrap_or_default();
            let knows = ids.into_iter().map(|i| Named { name: name_for(conn, &i, user), id: i }).collect();
            SetFact { id, kind, subject, text, knows }
        })
        .collect())
}

fn staged_rows(conn: &Connection, sid: &str) -> Result<Vec<Staged>, String> {
    let mut st = conn
        .prepare(
            "SELECT id, character_id, what, cue, state FROM staged_entrance
             WHERE session_id = ?1 AND state IN ('waiting','due') ORDER BY created_at, rowid",
        )
        .map_err(err)?;
    let rows: Vec<(String, String, String, String, String)> = st
        .query_map(params![sid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    Ok(rows
        .into_iter()
        .map(|(id, character_id, what, cue, state)| Staged {
            name: person_name(conn, &character_id).unwrap_or_else(|| "Someone".into()),
            id,
            character_id,
            what,
            cue,
            state,
        })
        .collect())
}

fn paused_at(conn: &Connection, log: &[ChatMessage], user: &str) -> Option<Pause> {
    let last = log.last()?;
    Some(Pause { name: speaker(conn, last, user), line: last_sentence(&last.content) })
}

fn cast_rows(conn: &Connection, sid: &str, staged: &[Staged]) -> Result<Vec<CastRow>, String> {
    let on = chat::cast_cards(conn, sid)?;
    let mut rows: Vec<CastRow> = on.iter().map(|c| CastRow { id: c.id.clone(), name: c.name.clone(), where_: "on stage".into() }).collect();
    for s in staged {
        if !rows.iter().any(|r| r.id == s.character_id) {
            rows.push(CastRow { id: s.character_id.clone(), name: s.name.clone(), where_: "on deck".into() });
        }
    }
    // Library characters, most recently played first.
    let ids: Vec<String> = {
        let mut st = conn
            .prepare(
                "SELECT c.id FROM character c WHERE c.status = 'active'
                 ORDER BY (SELECT MAX(s.updated_at) FROM chat_member m JOIN chat_session s ON s.id = m.session_id WHERE m.character_id = c.id) IS NULL,
                          (SELECT MAX(s.updated_at) FROM chat_member m JOIN chat_session s ON s.id = m.session_id WHERE m.character_id = c.id) DESC,
                          c.name COLLATE NOCASE",
            )
            .map_err(err)?;
        let rows = st.query_map([], |r| r.get(0)).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let mut library = 0;
    for id in ids {
        if library >= LIBRARY_SHOWN {
            break;
        }
        if rows.iter().any(|r| r.id == id) {
            continue;
        }
        if let Some(name) = person_name(conn, &id) {
            rows.push(CastRow { id, name, where_: "library".into() });
            library += 1;
        }
    }
    Ok(rows)
}

fn following(conn: &Connection, sid: &str, log: &[ChatMessage]) -> Result<Vec<String>, String> {
    let mut st = conn
        .prepare("SELECT DISTINCT subject FROM canon_fact WHERE session_id = ?1 AND state <> 'shelved' ORDER BY created_at, rowid")
        .map_err(err)?;
    let subjects: Vec<String> = st.query_map(params![sid], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    let recent: String = log.iter().rev().take(6).map(|m| m.content.to_lowercase()).collect::<Vec<_>>().join(" ");
    let mut out: Vec<String> = Vec::new();
    for s in subjects {
        let t = s.trim();
        if t.is_empty() || !recent.contains(&t.to_lowercase()) || out.iter().any(|o| o.eq_ignore_ascii_case(t)) {
            continue;
        }
        out.push(t.to_string());
        if out.len() == 4 {
            break;
        }
    }
    Ok(out)
}

/// Everything the Backstage screen shows for a session.
pub fn view(conn: &Connection, sid: &str) -> Result<BackstageView, String> {
    ensure_session(conn, sid)?;
    let user = player_name(conn, sid);
    let log = chat::messages(conn, sid)?;
    let staged = staged_rows(conn, sid)?;

    let props = {
        let mut out = Vec::new();
        for s in things::list(conn, Some("item"))? {
            let t = things::get(conn, &s.id)?;
            let holder = t.text("whereabouts").trim().to_string();
            out.push(PropRow { id: s.id, name: s.name, holder: if holder.is_empty() { None } else { Some(holder) } });
        }
        out
    };
    let settings = things::list(conn, Some("setting"))?
        .into_iter()
        .map(|s| SettingRow { id: s.id, name: s.name, where_: s.blurb })
        .collect();
    let scenes = scenes::list(conn)?
        .into_iter()
        .map(|s| {
            let name = [s.title.trim(), s.logline.trim()].into_iter().find(|x| !x.is_empty()).unwrap_or("Untitled scene").to_string();
            SceneRow { id: s.id, name }
        })
        .collect();
    let journals = {
        let mut st = conn
            .prepare(
                "SELECT s.id, s.title, COUNT(e.id) FROM journal_entry e JOIN chat_session s ON s.id = e.session_id
                 GROUP BY s.id ORDER BY s.updated_at DESC",
            )
            .map_err(err)?;
        let rows = st
            .query_map([], |r| Ok(JournalRow { story_id: r.get(0)?, name: r.get(1)?, kept: r.get(2)? }))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };

    Ok(BackstageView {
        turns: turns(conn, sid)?,
        set: set_facts(conn, sid, &user)?,
        paused_at: paused_at(conn, &log, &user),
        cast: cast_rows(conn, sid, &staged)?,
        staged,
        props,
        settings,
        scenes,
        journals,
        following: following(conn, sid, &log)?,
    })
}

/// Backstage as the player opens it: stores Kyma's opener once, then the view.
pub fn get(conn: &Connection, sid: &str) -> Result<BackstageView, String> {
    ensure_session(conn, sid)?;
    if turns(conn, sid)?.is_empty() {
        let line = opening(conn, sid)?;
        insert_turn(conn, sid, "kyma", &line, None, None)?;
    }
    view(conn, sid)
}

// ───────────────────────── talking with Kyma ─────────────────────────

/// Store the player's line. Kept even if the model then fails.
pub fn player_says(conn: &Connection, sid: &str, text: &str) -> Result<(), String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("Say something first.".into());
    }
    ensure_session(conn, sid)?;
    insert_turn(conn, sid, "you", t, None, None)?;
    Ok(())
}

/// The people who can know a set fact or enter: on stage, on deck, and brought in this talk.
fn known_people(conn: &Connection, sid: &str, turns: &[Turn]) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut add = |id: String, name: String| {
        if !out.iter().any(|(i, _)| *i == id) {
            out.push((id, name));
        }
    };
    for c in chat::cast_cards(conn, sid)? {
        add(c.id, c.name);
    }
    for s in staged_rows(conn, sid)? {
        add(s.character_id, s.name);
    }
    for c in turns.iter().filter(|t| t.role == "card").filter_map(card_of) {
        if c.kind == "person" {
            add(c.id, c.name);
        }
    }
    Ok(out)
}

/// Check a proposal against this session: known people, real entrances, and facts with words.
/// Facts with no valid `knows` go to whoever the subject names, else to the player.
fn clean(conn: &Connection, sid: &str, turns: &[Turn], p: Proposal) -> Result<Proposal, String> {
    let people = known_people(conn, sid, turns)?;
    let mut ids: Vec<String> = people.iter().map(|(i, _)| i.clone()).collect();
    ids.push("pc".into());
    let brought_in: Vec<String> = people.iter().map(|(i, _)| i.clone()).collect();
    let on_or_deck: Vec<String> = {
        let mut v: Vec<String> = chat::cast_cards(conn, sid)?.into_iter().map(|c| c.id).collect();
        v.extend(staged_rows(conn, sid)?.into_iter().map(|s| s.character_id));
        v
    };

    let facts: Vec<ProposedFact> = p
        .facts
        .into_iter()
        .filter_map(|f| {
            let subject = f.subject.trim().to_string();
            let text = f.text.trim().to_string();
            if subject.is_empty() || text.is_empty() {
                return None;
            }
            let mut knows: Vec<String> = Vec::new();
            for k in f.knows.iter().map(|k| k.trim()) {
                // An id, or a person's name (models often write "bram" for b1).
                let id = if ids.iter().any(|i| i == k) {
                    Some(k.to_string())
                } else {
                    people.iter().find(|(_, n)| !n.is_empty() && n.eq_ignore_ascii_case(k)).map(|(i, _)| i.clone())
                };
                if let Some(id) = id {
                    if !knows.contains(&id) {
                        knows.push(id);
                    }
                }
            }
            if knows.is_empty() {
                let words = format!("{} {}", subject, text).to_lowercase();
                knows = people.iter().filter(|(_, n)| !n.is_empty() && words.contains(&n.to_lowercase())).map(|(i, _)| i.clone()).collect();
            }
            if knows.is_empty() {
                knows.push("pc".into());
            }
            Some(ProposedFact { kind: clean_kind(&f.kind), subject, text, knows })
        })
        .take(MAX_FACTS)
        .collect();

    let entrance = p.entrance.and_then(|e| {
        let character_id = e.character_id.trim().to_string();
        let cue = e.cue.trim().to_string();
        // Only people brought in (or already on deck, which is a no-op) can be given an entrance.
        if character_id.is_empty() || cue.is_empty() || on_or_deck.contains(&character_id) || !brought_in.contains(&character_id) {
            return None;
        }
        chat::card(conn, &character_id).ok().flatten()?;
        Some(ProposedEntrance { character_id, what: e.what.trim().to_string(), cue })
    });

    Ok(Proposal { facts, entrance })
}

/// Find a fenced block by its opening tag: (start, end, body).
fn fenced<'a>(text: &'a str, tag: &str) -> Option<(usize, usize, &'a str)> {
    let start = text.rfind(tag)?;
    let body_start = start + tag.len();
    let rest = &text[body_start..];
    let close = rest.find("```")?;
    Some((start, body_start + close + 3, &rest[..close]))
}

/// Split a reply into Kyma's words (`say`) and its proposal. Lenient: a bad
/// fact is named in `dropped` and skipped; a reply with no block is just words.
pub fn parse_reply(text: &str) -> (String, Proposal, Vec<String>) {
    let mut dropped: Vec<String> = Vec::new();
    let (prose, body) = match fenced(text, "```backstage").or_else(|| fenced(text, "```json")) {
        Some((start, end, body)) => (format!("{}\n\n{}", &text[..start], &text[end..]), Some(body)),
        None => (text.to_string(), None),
    };
    let mut prose = assist::tidy(assist::drop_unfinished(&prose));
    let value: Option<Value> = match body {
        Some(b) => match serde_json::from_str::<Value>(b.trim()) {
            Ok(v) => Some(v),
            Err(_) => {
                dropped.push("a reply block that wasn't valid JSON".into());
                None
            }
        },
        None => {
            // No fence: take the outermost object if there is one.
            match (text.find('{'), text.rfind('}')) {
                (Some(a), Some(b)) if b > a => match serde_json::from_str::<Value>(&text[a..=b]) {
                    Ok(v) => {
                        prose = String::new();
                        Some(v)
                    }
                    Err(_) => None,
                },
                _ => None,
            }
        }
    };

    let mut p = Proposal::default();
    let mut say = String::new();
    if let Some(v) = &value {
        say = v.get("say").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if let Some(arr) = v.get("facts").and_then(Value::as_array) {
            for f in arr {
                match serde_json::from_value::<ProposedFact>(f.clone()) {
                    Ok(f) => p.facts.push(f),
                    Err(_) => dropped.push("a fact that wasn't readable".into()),
                }
            }
        }
        if let Some(e) = v.get("entrance").filter(|e| e.is_object()) {
            match serde_json::from_value::<ProposedEntrance>(e.clone()) {
                Ok(e) => p.entrance = Some(e),
                Err(_) => dropped.push("an entrance that wasn't readable".into()),
            }
        }
    }
    if say.is_empty() {
        say = prose;
    }
    (say, p, dropped)
}

/// Store Kyma's reply: its words, and a pending proposal when it has one.
/// Store Kyma's reply; returns the new turn's id.
pub fn store_reply(conn: &Connection, sid: &str, text: &str, truncated: bool) -> Result<String, String> {
    let turns = turns(conn, sid)?;
    let (say, raw, dropped) = parse_reply(text);
    if !dropped.is_empty() {
        log::info!("[backstage_send] dropped: {dropped:?}");
    }
    let p = clean(conn, sid, &turns, raw)?;
    let has = !p.is_empty();
    let say = if say.is_empty() {
        if has {
            "Here's what I'd set.".to_string()
        } else {
            assist::nothing_read(truncated, &dropped)
        }
    } else {
        say
    };
    if has {
        insert_turn(conn, sid, "kyma", &say, Some(&p), Some("pending"))
    } else {
        insert_turn(conn, sid, "kyma", &say, None, None)
    }
}

/// The system prompt and the conversation for one Kyma reply.
pub fn prompt(conn: &Connection, sid: &str) -> Result<(String, Vec<ApiMessage>), String> {
    ensure_session(conn, sid)?;
    let user = player_name(conn, sid);
    let turns = turns(conn, sid)?;
    let log = chat::messages(conn, sid)?;
    let cast = chat::cast_cards(conn, sid)?;
    let deck = staged_rows(conn, sid)?;
    let set = set_facts(conn, sid, &user)?;

    let mut p = String::from(
        "You are Kyma, the assistant built into the Kyma app. The player has paused the scene and come backstage to set up what happens next.\n\n\
Backstage is outside the play. Nothing said here goes into the log, and nothing is voiced in the fiction. Changes only happen when the player accepts them.\n\n\
How to work:\n\
- Be calm and brief: at most two short sentences, plain words, no markdown, no asterisk actions. Never write scene prose or speak as a character.\n\
- Propose facts only when the player states or clearly implies them. Each is one plain sentence about a person, place, thing, event or rule.\n\
- Each fact says who knows it. Facts set here are not in play yet, and characters only hear them through the people who know them. Use the ids before the colon in the lists below (not names), or \"pc\" for the player. Give only the people the fact concerns, and the player when they know it.\n\
- When the player brings someone in, or asks for someone to arrive, propose one entrance: the character's id, what they bring (a few words, or empty), and a cue in plain words for when they come in (like \"someone asks about Thursday\"). Only people in the brought-in list can enter.\n\
- If the player is only talking, propose nothing.\n\n\
Answer with one fenced block and nothing after it:\n\
```backstage\n\
{\"say\": \"...\", \"facts\": [{\"kind\": \"person, place, thing, event or rule\", \"subject\": \"...\", \"text\": \"...\", \"knows\": [\"...\"]}], \"entrance\": {\"character_id\": \"...\", \"what\": \"...\", \"cue\": \"...\"} or null}\n\
```\n\n",
    );

    p.push_str("On stage (in the scene now):\n");
    if cast.is_empty() {
        p.push_str("(nobody)\n");
    }
    for c in &cast {
        p.push_str(&format!("- {}: {}\n", c.id, c.name));
    }
    p.push_str("\nOn deck (waiting to come in):\n");
    if deck.is_empty() {
        p.push_str("(nobody)\n");
    }
    for s in &deck {
        p.push_str(&format!("- {}: {}, {}, cue: {}\n", s.character_id, s.name, s.what, s.cue));
    }

    let brought: Vec<Card> = turns.iter().filter(|t| t.role == "card").filter_map(card_of).collect();
    p.push_str("\nBrought in for this talk (not in the scene yet; a person enters only through an entrance):\n");
    if brought.is_empty() {
        p.push_str("(none)\n");
    }
    for c in &brought {
        let desc = match c.kind.as_str() {
            "person" => chat::card(conn, &c.id).ok().flatten().map(|v| v.description).unwrap_or_default(),
            "item" | "setting" => things::get(conn, &c.id).map(|t| things::entry_text(&t)).unwrap_or_default(),
            _ => String::new(),
        };
        let desc: String = desc.trim().chars().take(300).collect();
        if c.kind == "person" {
            p.push_str(&format!("- {}: {} (person): {}\n", c.id, c.name, desc));
        } else {
            p.push_str(&format!("- {} ({}): {}\n", c.name, c.kind, desc));
        }
    }

    let canon_lines: Vec<(String, String)> = {
        let mut st = conn
            .prepare(
                "SELECT subject, text FROM canon_fact
                 WHERE session_id = ?1 AND unsaid = 0 AND state = 'accepted'
                   AND (source_message_id IS NULL OR source_message_id IN (SELECT id FROM chat_message WHERE session_id = ?1 AND hidden_at IS NULL))
                 ORDER BY created_at, rowid LIMIT ?2",
            )
            .map_err(err)?;
        let rows = st.query_map(params![sid, CANON_CONTEXT as i64], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    p.push_str("\nCanon in play (accepted; the cast knows it):\n");
    if canon_lines.is_empty() {
        p.push_str("(nothing yet)\n");
    }
    for (s, t) in &canon_lines {
        p.push_str(&format!("- {s}: {t}\n"));
    }

    p.push_str("\nSet backstage already (not in play yet; only the people listed know it):\n");
    if set.is_empty() {
        p.push_str("(nothing yet)\n");
    }
    for f in &set {
        let knows: Vec<String> = f.knows.iter().map(|k| k.name.clone()).collect();
        p.push_str(&format!("- {}: {} (knows: {})\n", f.subject, f.text, join_names(&knows)));
    }

    let recent: Vec<&ChatMessage> = log.iter().rev().take(LOG_CONTEXT).collect::<Vec<_>>().into_iter().rev().collect();
    p.push_str("\nThe scene's last lines (read only, for context; never repeat them):\n");
    if recent.is_empty() {
        p.push_str("(none yet)\n");
    }
    for m in recent {
        p.push_str(&format!("{}: {}\n", speaker(conn, m, &user), chat::model_text(&m.content).replace('\n', " ")));
    }
    p.push_str(&format!("\nThe player is {user}.\n"));

    Ok((p, messages(&turns)))
}

/// The backstage conversation as model messages: the player's and Kyma's words, and cards as a line.
fn messages(turns: &[Turn]) -> Vec<ApiMessage> {
    let mut out: Vec<ApiMessage> = Vec::new();
    for t in turns {
        let (role, content) = match t.role.as_str() {
            "kyma" => {
                let mut c = t.content.clone();
                if let Some(p) = t.proposal.as_ref().filter(|_| t.state.is_some()) {
                    let facts: Vec<&str> = p.facts.iter().map(|f| f.subject.as_str()).collect();
                    let mut bits = Vec::new();
                    if !facts.is_empty() {
                        bits.push(format!("facts: {}", facts.join(", ")));
                    }
                    if p.entrance.is_some() {
                        bits.push("an entrance".to_string());
                    }
                    c.push_str(&format!("\n\n[Proposed: {} ({})]", bits.join("; "), t.state.as_deref().unwrap_or("pending")));
                }
                ("assistant", c)
            }
            "card" => match card_of(t) {
                Some(c) => ("user", format!("(Brought in: {} ({}).)", c.name, c.kind)),
                None => continue,
            },
            _ => ("user", t.content.clone()),
        };
        if content.trim().is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.role == role => {
                last.content.push_str("\n\n");
                last.content.push_str(&content);
            }
            _ => out.push(ApiMessage { role: role.into(), content }),
        }
    }
    if out.first().map(|m| m.role != "user").unwrap_or(false) {
        out.insert(0, ApiMessage { role: "user".into(), content: "(The player came backstage.)".into() });
    }
    out
}

// ───────────────────────── bring, accept, set aside, undo ─────────────────────────

/// Put a card from the library (or a story's journal) on the table.
pub fn bring(conn: &Connection, sid: &str, kind: &str, id: &str) -> Result<BackstageView, String> {
    ensure_session(conn, sid)?;
    let (name, sub) = match kind {
        "person" => {
            let c = chat::card(conn, id)?.ok_or("That character isn't in the library any more.")?;
            (c.name, "from your library".to_string())
        }
        "item" | "setting" => {
            let t = things::get(conn, id)?;
            if t.kind != kind {
                return Err("That isn't one of those any more.".into());
            }
            (t.name(), "from your library".to_string())
        }
        "scene" => {
            let s = scenes::get(conn, id)?;
            let name = [s.title.trim(), s.logline.trim()].into_iter().find(|x| !x.is_empty()).unwrap_or("Untitled scene").to_string();
            (name, "from your library".to_string())
        }
        "journal" => {
            let title: String = conn
                .query_row("SELECT title FROM chat_session WHERE id = ?1", params![id], |r| r.get(0))
                .optional()
                .map_err(err)?
                .ok_or("That story isn't here any more.")?;
            (title, String::new())
        }
        _ => return Err("Only people, items, settings, scenes and journals can come backstage.".into()),
    };
    let name = if name.trim().is_empty() { "Untitled".to_string() } else { name.trim().to_string() };
    let content = json!({"kind": kind, "id": id, "name": name, "sub": sub}).to_string();
    insert_turn(conn, sid, "card", &content, None, None)?;

    let line = if kind == "person" {
        let log = chat::messages(conn, sid)?;
        let who = log
            .iter()
            .rev()
            .find(|m| m.kind == "npc")
            .and_then(|m| m.character_id.as_deref())
            .and_then(|cid| person_name(conn, cid))
            .unwrap_or_else(|| "the scene".into());
        format!("{name}. How do they fit with {who}?")
    } else {
        format!("{name} is on the table. What should it do?")
    };
    insert_turn(conn, sid, "kyma", &line, None, None)?;
    view(conn, sid)
}

/// Accept a pending proposal (with the player's edits and who-knows picks, if any),
/// or set it aside. Accepted facts are set, not in play; an entrance waits for its cue.
pub fn resolve(
    conn: &Connection,
    sid: &str,
    turn_id: &str,
    accept: bool,
    knows_override: Option<Vec<Vec<String>>>,
    edits: Option<Proposal>,
) -> Result<(), String> {
    ensure_session(conn, sid)?;
    let turns = turns(conn, sid)?;
    let turn = turns.iter().find(|t| t.id == turn_id).ok_or("That suggestion isn't in this backstage any more.")?;
    let Some(stored) = turn.proposal.clone() else { return Err("That suggestion isn't in this backstage any more.".into()) };
    if turn.state.as_deref() != Some("pending") {
        return Ok(());
    }
    if !accept {
        conn.execute("UPDATE backstage_turn SET state = 'set-aside' WHERE id = ?1", params![turn_id]).map_err(err)?;
        return Ok(());
    }

    let mut p = edits.unwrap_or(stored);
    if let Some(ks) = knows_override {
        for (f, k) in p.facts.iter_mut().zip(ks) {
            f.knows = k;
        }
    }
    let p = clean(conn, sid, &turns, p)?;
    if p.is_empty() {
        return Err("Nothing in that suggestion fits backstage.".into());
    }

    let user = player_name(conn, sid);
    let tx = conn.unchecked_transaction().map_err(err)?;
    let at = now();
    let mut who: Vec<String> = Vec::new();
    for f in &p.facts {
        tx.execute(
            "INSERT INTO canon_fact (id, session_id, subject, kind, text, state, scope, established_by, source_message_id, conflicts_with, created_at, updated_at, unsaid, knows)
             VALUES (?1, ?2, ?3, ?4, ?5, 'accepted', 'session', 'gm', NULL, NULL, ?6, ?6, 1, ?7)",
            params![
                uuid::Uuid::new_v4().to_string(),
                sid,
                f.subject,
                f.kind,
                f.text,
                at,
                serde_json::to_string(&f.knows).map_err(err)?
            ],
        )
        .map_err(err)?;
        for k in &f.knows {
            let n = name_for(conn, k, &user);
            if !who.contains(&n) {
                who.push(n);
            }
        }
    }
    let mut said = String::from("Set.");
    if !who.is_empty() {
        let verb = if who.len() == 1 { "knows" } else { "know" };
        said.push_str(&format!(" {} {verb}; nobody else does.", join_names(&who)));
    }
    if let Some(e) = &p.entrance {
        tx.execute(
            "INSERT INTO staged_entrance (id, session_id, character_id, what, cue, state, fired_message_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'waiting', NULL, ?6)",
            params![uuid::Uuid::new_v4().to_string(), sid, e.character_id, e.what, e.cue, at],
        )
        .map_err(err)?;
        let name = person_name(conn, &e.character_id).unwrap_or_else(|| "Someone".into());
        said.push_str(&format!(" {name} is on deck."));
    }
    said.push_str(" Go back whenever you're ready.");

    tx.execute(
        "UPDATE backstage_turn SET proposal = ?2, state = 'accepted' WHERE id = ?1",
        params![turn_id, serde_json::to_string(&p).map_err(err)?],
    )
    .map_err(err)?;
    insert_turn(&tx, sid, "kyma", &said, None, None)?;
    tx.commit().map_err(err)?;
    Ok(())
}

/// Remove a fact that was set backstage and has not been said in play.
pub fn unset(conn: &Connection, sid: &str, fact_id: &str) -> Result<(), String> {
    let n = conn
        .execute("DELETE FROM canon_fact WHERE id = ?1 AND session_id = ?2 AND unsaid = 1", params![fact_id, sid])
        .map_err(err)?;
    if n == 0 {
        return Err("That fact isn't set backstage any more. It may be in play now.".into());
    }
    Ok(())
}

/// Take a waiting entrance back.
pub fn withdraw(conn: &Connection, sid: &str, entrance_id: &str) -> Result<(), String> {
    let n = conn
        .execute(
            "UPDATE staged_entrance SET state = 'withdrawn' WHERE id = ?1 AND session_id = ?2 AND state IN ('waiting','due')",
            params![entrance_id, sid],
        )
        .map_err(err)?;
    if n == 0 {
        return Err("That entrance isn't waiting any more.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    fn character(conn: &Connection, name: &str) -> String {
        let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": name, "description": "A keeper."}}).to_string();
        let parsed = crate::library::parse_card(json.clone(), "json", format!("{name}.json"), json.into_bytes(), None).unwrap();
        crate::library::import_parsed(conn, vec![parsed], None).unwrap().added[0].id.clone()
    }

    /// A story with Maud in the cast, and Bram in the library.
    fn story(conn: &Connection) -> (String, String, String) {
        let maud = character(conn, "Maud");
        let bram = character(conn, "Bram");
        let sid = chat::create_session(conn, std::slice::from_ref(&maud), None, "Kit").unwrap().id;
        (sid, maud, bram)
    }

    #[test]
    fn the_opener_is_stored_once_and_names_the_last_speaker() {
        let conn = db();
        let (sid, maud, _) = story(&conn);
        chat::append(&conn, &sid, "npc", Some(&maud), "The bell rang twice.").unwrap();
        let v = get(&conn, &sid).unwrap();
        assert_eq!(v.turns.len(), 1);
        assert_eq!(v.turns[0].role, "kyma");
        assert_eq!(v.turns[0].content, "The scene's paused on Maud's line. What are we setting up?");
        assert_eq!(get(&conn, &sid).unwrap().turns.len(), 1, "a second open adds nothing");
        assert_eq!(v.paused_at.map(|p| (p.name, p.line)), Some(("Maud".into(), "The bell rang twice.".into())));
    }

    #[test]
    fn the_pause_quotes_the_last_sentence_with_words() {
        assert_eq!(last_sentence("He waits. \"If I stop, I'll not start again.\""), "If I stop, I'll not start again.");
        assert_eq!(last_sentence("*She nods.*"), "She nods.");
    }

    #[test]
    fn a_reply_is_read_leniently_and_bad_parts_are_named() {
        let text = "Noted.\n```backstage\n{\"say\": \"Bram knows the logbook.\", \"facts\": [{\"kind\": \"thing\", \"subject\": \"Logbook\", \"text\": \"A page is torn out.\", \"knows\": [\"b1\"]}, \"nonsense\"], \"entrance\": {\"character_id\": \"b1\", \"what\": \"with the logbook\", \"cue\": \"someone asks about Thursday\"}}\n```";
        let (say, p, dropped) = parse_reply(text);
        assert_eq!(say, "Bram knows the logbook.");
        assert_eq!(p.facts.len(), 1);
        assert_eq!(p.facts[0].knows, ["b1"]);
        assert_eq!(p.entrance.as_ref().map(|e| e.cue.as_str()), Some("someone asks about Thursday"));
        assert_eq!(dropped.len(), 1);

        let (say, p, _) = parse_reply("Just talk, nothing to set.");
        assert_eq!(say, "Just talk, nothing to set.");
        assert!(p.is_empty());
    }

    #[test]
    fn accepting_sets_facts_unsaid_and_stages_the_entrance() {
        let conn = db();
        let (sid, _, bram) = story(&conn);
        get(&conn, &sid).unwrap();
        bring(&conn, &sid, "person", &bram).unwrap();
        player_says(&conn, &sid, "Bram comes in with the logbook. Only Bram knows the page is torn out.").unwrap();
        let reply = format!(
            "```backstage\n{{\"say\": \"Bram knows.\", \"facts\": [{{\"kind\": \"thing\", \"subject\": \"Logbook\", \"text\": \"A page is torn out.\", \"knows\": [\"{bram}\"]}}], \"entrance\": {{\"character_id\": \"{bram}\", \"what\": \"with the logbook\", \"cue\": \"someone asks about Thursday\"}}}}\n```"
        );
        store_reply(&conn, &sid, &reply, false).unwrap();
        let v = view(&conn, &sid).unwrap();
        let turn = v.turns.iter().rev().find(|t| t.proposal.is_some()).unwrap().clone();
        assert_eq!(turn.state.as_deref(), Some("pending"));
        assert!(v.set.is_empty() && v.staged.is_empty(), "nothing is set until accepted");

        resolve(&conn, &sid, &turn.id, true, None, None).unwrap();
        let v = view(&conn, &sid).unwrap();
        assert_eq!(v.set.len(), 1);
        assert_eq!(v.set[0].knows[0].name, "Bram");
        assert_eq!(v.staged.len(), 1);
        assert_eq!(v.staged[0].state, "waiting");
        assert!(v.cast.iter().any(|c| c.id == bram && c.where_ == "on deck"));
        let said = v.turns.last().unwrap().content.clone();
        assert_eq!(said, "Set. Bram knows; nobody else does. Bram is on deck. Go back whenever you're ready.");

        let (state, source): (String, Option<String>) = conn
            .query_row("SELECT state, source_message_id FROM canon_fact WHERE session_id = ?1", params![sid], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((state.as_str(), source), ("accepted", None));

        let fact = v.set[0].id.clone();
        unset(&conn, &sid, &fact).unwrap();
        assert!(view(&conn, &sid).unwrap().set.is_empty());
        let entrance = v.staged[0].id.clone();
        withdraw(&conn, &sid, &entrance).unwrap();
        assert!(view(&conn, &sid).unwrap().staged.is_empty());
    }

    #[test]
    fn who_knows_can_be_named_instead_of_an_id() {
        let conn = db();
        let (sid, _, bram) = story(&conn);
        get(&conn, &sid).unwrap();
        bring(&conn, &sid, "person", &bram).unwrap();
        player_says(&conn, &sid, "Only Bram knows the page is torn out.").unwrap();
        store_reply(&conn, &sid, "```backstage\n{\"say\": \"Set.\", \"facts\": [{\"kind\": \"thing\", \"subject\": \"Logbook\", \"text\": \"A page is torn out.\", \"knows\": [\"bram\", \"pc\"]}], \"entrance\": null}\n```", false).unwrap();
        let v = view(&conn, &sid).unwrap();
        let p = v.turns.iter().rev().find_map(|t| t.proposal.clone()).unwrap();
        assert_eq!(p.facts[0].knows, vec![bram, "pc".to_string()]);
    }

    #[test]
    fn bringing_a_person_writes_a_card_and_kyma_asks_how_they_fit() {
        let conn = db();
        let (sid, _, bram) = story(&conn);
        let v = bring(&conn, &sid, "person", &bram).unwrap();
        let card = v.turns.iter().find(|t| t.role == "card").unwrap();
        assert!(card.content.contains("Bram"));
        assert_eq!(v.turns.last().unwrap().content, "Bram. How do they fit with the scene?");
        assert!(bring(&conn, &sid, "person", "nobody").is_err());
    }
}
