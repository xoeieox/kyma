//! Chat sessions — Play home's sessions and the Converse log.
//!
//! A session is a cast of library characters plus a message log, kept in
//! library.db beside the roster. Cards are never touched by play: a greeting
//! is copied into the log at session start with `{{char}}` / `{{user}}`
//! resolved, as SillyTavern does.
//!
//! Prompt assembly follows SILLYTAVERN-CARDS (sandbox MVP), built as separate
//! lanes so the engine can fill the empty ones later (ENGINE-STATE-AND-MEMORY,
//! CONTEXT-AND-LORE budget lanes): frame (Kyma's chat identity) → voice
//! (description, personality, scenario, example dialogue) → state (empty until
//! the engine exists) → lore (the world, the cards' pulled lorebooks, summaries and canon) → history.
//!
//! Each message has a nullable `event_seq`: the engine event-log position its
//! turn ended at, so a later rewind can roll state back with the log. Nothing
//! writes it yet.
//! `system_prompt`, `post_history_instructions`, `creator_notes` and tags never
//! enter the prompt here (the opt-in toggles aren't built yet). A card's
//! lorebook reaches the prompt only as `lore::lane_for` pulls it (L1).
//!
//! Pure functions here; Tauri commands live in `commands/chat.rs`.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::constants::chat_identity_for;
use crate::library::{view_of, CardView};
use crate::llm::anthropic::ApiMessage;
use crate::llm::prompts::ChatKnobs;

pub const CHAT_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS chat_session (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    user_name TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS chat_member (
    session_id TEXT NOT NULL REFERENCES chat_session(id) ON DELETE CASCADE,
    character_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    PRIMARY KEY (session_id, character_id)
);
CREATE TABLE IF NOT EXISTS chat_message (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES chat_session(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    kind TEXT NOT NULL,
    character_id TEXT,
    content TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS chat_message_session ON chat_message(session_id, seq);
"#;

/// library.db v3: the event-log pointer on each message.
pub const CHAT_SCHEMA_V3: &str = "ALTER TABLE chat_message ADD COLUMN event_seq INTEGER;";

/// library.db v4: Rewind and Edit keep history. Rewind sets `hidden_at` on
/// later lines instead of deleting them; Edit sets `edited_at` and stores the
/// text it replaced in `chat_message_revision`. Nothing is removed.
pub const CHAT_SCHEMA_V4: &str = "
ALTER TABLE chat_message ADD COLUMN hidden_at TEXT;
ALTER TABLE chat_message ADD COLUMN edited_at TEXT;
CREATE TABLE IF NOT EXISTS chat_message_revision (
    id TEXT PRIMARY KEY,
    message_id TEXT NOT NULL,
    content TEXT NOT NULL,
    replaced_at TEXT NOT NULL
);
";

/// Keeping sessions (SESSION-MANAGEMENT r2, D-249, D-251, D-255): a session
/// moved to Trash has `deleted_at` and leaves every listing until it is
/// restored or deleted for good; `starred_at` marks one you like and keep
/// (bulk delete and the auto-empty skip it); `position` is its place in My
/// order, empty until you drag it (the empty ones come first, newest first).
/// Each column is added only if missing, so a library carried across the
/// split runs it safely.
pub fn schema_session_keep(conn: &Connection) -> Result<(), String> {
    for (col, ty) in [("deleted_at", "TEXT"), ("starred_at", "TEXT"), ("position", "INTEGER")] {
        let has: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_table_info('chat_session') WHERE name = ?1", params![col], |r| r.get(0))
            .map_err(err)?;
        if has == 0 {
            conn.execute_batch(&format!("ALTER TABLE chat_session ADD COLUMN {col} {ty};")).map_err(err)?;
        }
    }
    Ok(())
}

/// Days a session stays in Trash before it is deleted for good (D-249).
pub const TRASH_DAYS: i64 = 30;

/// Fallback for `{{user}}` when the player leaves their name blank.
pub const DEFAULT_USER_NAME: &str = "You";

// ───────────────────────── shapes ─────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct CastMember {
    pub id: String,
    pub name: String,
    pub has_portrait: bool,
}

/// One log entry. `kind`: `npc` (a cast member), `pc` (the player),
/// `scene` (a scene's narration: its opener) or `check` (a roll Kyma made;
/// its content is a `checks::Check` as JSON). At a test table, `guide` is
/// Kyma's line and `aside` the player's line to Kyma: outside the story
/// (`GUIDE_KINDS`).
#[derive(Debug, Clone, Serialize)]
pub struct ChatMessage {
    pub id: String,
    pub seq: i64,
    pub kind: String,
    pub character_id: Option<String>,
    pub content: String,
    pub created_at: String,
    /// Engine event-log position after this turn (`None` until the engine
    /// writes one).
    pub event_seq: Option<i64>,
    /// Text was changed by Edit (the old text is kept as a revision).
    pub edited: bool,
    /// For a scene's narration: the beat it tells, if it is one (S5).
    pub beat: Option<String>,
    /// A beat a designer told from the Beats tab, to test it (◇ TEST).
    pub test: bool,
    /// For a player line: its reading into beats, when more than its markup
    /// (`turn::Reading` as JSON).
    pub turn: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionView {
    pub id: String,
    pub title: String,
    pub user_name: String,
    pub cast: Vec<CastMember>,
    pub messages: Vec<ChatMessage>,
    pub created_at: String,
    pub updated_at: String,
    /// The scene this session plays, if it was started from one (S5).
    pub scene_id: Option<String>,
    /// The roster character the player is playing as, if they picked one.
    pub pc: Option<CastMember>,
    /// Which model voiced each reply, by message id (D-126).
    pub voices: std::collections::HashMap<String, crate::replies::Voice>,
    /// Bug notes drafted or filed in this session (guide_tests.rs).
    pub notes: Vec<crate::guide_tests::Note>,
    /// You starred it (D-251).
    pub starred: bool,
    /// Where it branched from, if it is a branch (D-250).
    pub branched_from: Option<crate::branch::BranchedFrom>,
}

/// A character in a session, placed in its lineage (D-185).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SessionCharacter {
    /// The version that played.
    pub id: String,
    pub name: String,
    /// The character across its versions: its first version's id.
    pub root: String,
    /// Its version in the roster now, if it has one.
    pub current: Option<String>,
    /// Which version played: 1 for the first.
    pub version: u32,
    /// The player played it; otherwise it was in the cast.
    pub played: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub cast: Vec<CastMember>,
    /// Everyone in it, cast and the player's character, by lineage.
    pub characters: Vec<SessionCharacter>,
    pub last_line: String,
    pub last_kind: Option<String>,
    pub message_count: i64,
    pub updated_at: String,
    /// You starred it: you like it and keep it (D-251).
    pub starred: bool,
    /// Its place in My order, once you've dragged it (D-255).
    pub position: Option<i64>,
    /// When it went to Trash, for a session in Trash.
    pub deleted_at: Option<String>,
    /// The session it branched from, and its title when it branched (D-250).
    pub parent_id: Option<String>,
    pub parent_title: Option<String>,
    /// How many branches were made from it (not in Trash).
    pub branches: usize,
    /// The bundle it runs and its branch, if it runs one (slice 2).
    pub bundle: Option<crate::bundles::Label>,
}

/// Which greeting opens the scene: index 0 is `first_mes`, 1.. the alternates.
#[derive(Debug, Clone, Deserialize)]
pub struct Opener {
    pub character_id: String,
    pub index: usize,
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Lines outside the story at a test table (guide_tests.rs): Kyma's own, and
/// the player's lines to Kyma. Only the guide hears them; the cast, the
/// Recorder, summaries and cues never do.
pub const GUIDE_KINDS: [&str; 2] = ["guide", "aside"];

pub fn is_story(m: &ChatMessage) -> bool {
    !GUIDE_KINDS.contains(&m.kind.as_str())
}

/// The visible log without the test table's guide lines.
pub fn story(conn: &Connection, session_id: &str) -> Result<Vec<ChatMessage>, String> {
    Ok(messages(conn, session_id)?.into_iter().filter(is_story).collect())
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ───────────────────────── macros ─────────────────────────

/// Resolve the ST macros a card uses: `{{char}}`, `{{user}}` (any case) and
/// the legacy `<BOT>` / `<USER>`.
pub fn resolve_macros(text: &str, char_name: &str, user_name: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(['{', '<']) {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let lower = tail.get(..8).unwrap_or(tail).to_ascii_lowercase();
        if lower.starts_with("{{char}}") {
            out.push_str(char_name);
            rest = &tail[8..];
        } else if lower.starts_with("{{user}}") {
            out.push_str(user_name);
            rest = &tail[8..];
        } else if tail.starts_with("<BOT>") {
            out.push_str(char_name);
            rest = &tail[5..];
        } else if tail.starts_with("<USER>") {
            out.push_str(user_name);
            rest = &tail[6..];
        } else {
            let c = tail.chars().next().unwrap();
            out.push(c);
            rest = &tail[c.len_utf8()..];
        }
    }
    out.push_str(rest);
    out
}

// ───────────────────────── storage ─────────────────────────

/// One active card's view by id.
pub fn card(conn: &Connection, id: &str) -> Result<Option<CardView>, String> {
    let row: Option<(String, String, bool)> = conn
        .query_row(
            "SELECT spec, card_json, portrait_mime IS NOT NULL
                    OR EXISTS (SELECT 1 FROM character_portrait p WHERE p.character_id = character.id)
             FROM character WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(err)?;
    row.map(|(spec, json, has_portrait)| {
        let mut v = view_of(id.to_string(), spec, &json)?;
        v.has_portrait = has_portrait;
        v.details = crate::engine::fields::details_of(conn, id);
        v.species = crate::kinds::species_line(conn, id);
        Ok(v)
    })
    .transpose()
}

pub fn cast_cards(conn: &Connection, session_id: &str) -> Result<Vec<CardView>, String> {
    let ids: Vec<String> = conn
        .prepare("SELECT character_id FROM chat_member WHERE session_id = ?1 ORDER BY position")
        .map_err(err)?
        .query_map(params![session_id], |r| r.get(0))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    let mut out = Vec::new();
    for id in ids {
        if let Some(c) = card(conn, &id)? {
            out.push(c);
        }
    }
    Ok(out)
}

fn cast_of(cards: &[CardView]) -> Vec<CastMember> {
    cards
        .iter()
        .map(|c| CastMember { id: c.id.clone(), name: c.name.clone(), has_portrait: c.has_portrait })
        .collect()
}

/// The visible log: hidden (rewound-past) lines are left out.
pub fn messages(conn: &Connection, session_id: &str) -> Result<Vec<ChatMessage>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, seq, kind, character_id, content, created_at, event_seq, edited_at IS NOT NULL, beat, test <> 0, turn
             FROM chat_message WHERE session_id = ?1 AND hidden_at IS NULL ORDER BY seq",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map(params![session_id], |r| {
            Ok(ChatMessage {
                id: r.get(0)?,
                seq: r.get(1)?,
                kind: r.get(2)?,
                character_id: r.get(3)?,
                content: r.get(4)?,
                created_at: r.get(5)?,
                event_seq: r.get(6)?,
                edited: r.get(7)?,
                beat: r.get(8)?,
                test: r.get(9)?,
                turn: r.get(10)?,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn get_session(conn: &Connection, id: &str) -> Result<SessionView, String> {
    type Head = (String, String, String, String, Option<String>, Option<String>, bool);
    let (title, user_name, created_at, updated_at, scene_id, pc_id, starred): Head = conn
        .query_row(
            "SELECT title, user_name, created_at, updated_at, scene_id, pc_id, starred_at IS NOT NULL FROM chat_session WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()
        .map_err(err)?
        .ok_or("That session no longer exists.")?;
    let pc = match pc_id {
        Some(pid) => card(conn, &pid)?.map(|c| cast_of(std::slice::from_ref(&c)).remove(0)),
        None => None,
    };
    let messages = messages(conn, id)?;
    let npc: Vec<String> = messages.iter().filter(|m| m.kind == "npc" || m.kind == "guide").map(|m| m.id.clone()).collect();
    Ok(SessionView {
        id: id.to_string(),
        title,
        user_name,
        cast: cast_of(&cast_cards(conn, id)?),
        voices: crate::replies::voices(conn, "chat_message", &npc)?,
        messages,
        created_at,
        updated_at,
        scene_id,
        pc,
        notes: crate::guide_tests::notes(conn, id)?,
        starred,
        branched_from: crate::branch::branched_from(conn, id)?,
    })
}

/// Play as one of your own characters (or back to just a name with `None`).
/// Their name becomes `{{user}}`. They can't also be in the cast.
pub fn set_player(conn: &Connection, session_id: &str, character_id: Option<&str>) -> Result<SessionView, String> {
    match character_id {
        Some(cid) => {
            let c = card(conn, cid)?.ok_or("That character isn't in the roster any more.")?;
            if cast_cards(conn, session_id)?.iter().any(|m| m.id == c.id) {
                return Err(format!("{} is already in the cast. Pick someone else to play as.", c.name));
            }
            conn.execute("UPDATE chat_session SET pc_id = ?2, user_name = ?3 WHERE id = ?1", params![session_id, c.id, c.name]).map_err(err)?;
        }
        None => {
            conn.execute("UPDATE chat_session SET pc_id = NULL WHERE id = ?1", params![session_id]).map_err(err)?;
        }
    }
    get_session(conn, session_id)
}

/// Move a cast member onto another version of the same character (F3): the
/// in-session version switch. History carries because it was never
/// version-bound - the log, canon facts, summaries and bodies are
/// session-scoped. Pure session wiring: no status changes, no line rewrites.
/// Subsequent lines voice the new version; earlier lines keep their per-line
/// attribution. Refuses a cross-root target, a pending/archived/dismissed
/// target, and a target already in the cast (the `(session_id, character_id)`
/// primary key would collide - refused with a clear message, never a silent
/// delete-then-update).
pub fn chat_switch_member_version(conn: &Connection, session_id: &str, from: &str, to: &str) -> Result<SessionView, String> {
    let lin = crate::lineage::Lineage::load(conn)?;
    let member: Option<i64> = conn
        .query_row("SELECT 1 FROM chat_member WHERE session_id = ?1 AND character_id = ?2", params![session_id, from], |r| r.get(0))
        .optional()
        .map_err(err)?;
    if member.is_none() {
        return Err("That character isn't in this session's cast.".to_string());
    }
    if lin.root(from) != lin.root(to) {
        return Err("That version belongs to a different character.".to_string());
    }
    let target_status: String = conn
        .query_row("SELECT status FROM character WHERE id = ?1", params![to], |r| r.get(0))
        .optional()
        .map_err(err)?
        .ok_or_else(|| "That version isn't in the library.".to_string())?;
    if matches!(target_status.as_str(), "pending" | "archived" | "dismissed") {
        return Err(format!("That version is {target_status}; it can't join the cast."));
    }
    // PK guard: the target version is already a member of this session.
    let already: Option<i64> = conn
        .query_row("SELECT 1 FROM chat_member WHERE session_id = ?1 AND character_id = ?2", params![session_id, to], |r| r.get(0))
        .optional()
        .map_err(err)?;
    if already.is_some() {
        return Err("That version is already in the cast.".to_string());
    }
    conn.execute("UPDATE chat_member SET character_id = ?3 WHERE session_id = ?1 AND character_id = ?2", params![session_id, from, to]).map_err(err)?;
    get_session(conn, session_id)
}

/// Move the player's character onto another version (F3): the same validation
/// as the member switch, plus the session must have a player character. It is
/// deliberately narrower than `set_player`, which updates `pc_id` AND
/// `user_name` together - the version switch does not rename the player. The
/// target also can't already be in the cast (the player and the cast can't be
/// the same character, `set_player`'s invariant).
pub fn chat_switch_player_version(conn: &Connection, session_id: &str, to: &str) -> Result<SessionView, String> {
    let lin = crate::lineage::Lineage::load(conn)?;
    let from: String = conn
        .query_row("SELECT pc_id FROM chat_session WHERE id = ?1", params![session_id], |r| r.get::<_, Option<String>>(0))
        .optional()
        .map_err(err)?
        .flatten()
        .ok_or_else(|| "This session has no player character to switch.".to_string())?;
    if lin.root(&from) != lin.root(to) {
        return Err("That version belongs to a different character.".to_string());
    }
    let target_status: String = conn
        .query_row("SELECT status FROM character WHERE id = ?1", params![to], |r| r.get(0))
        .optional()
        .map_err(err)?
        .ok_or_else(|| "That version isn't in the library.".to_string())?;
    if matches!(target_status.as_str(), "pending" | "archived" | "dismissed") {
        return Err(format!("That version is {target_status}; it can't be the player."));
    }
    if cast_cards(conn, session_id)?.iter().any(|m| m.id == to) {
        return Err("That version is already in the cast. Pick someone else to play as.".to_string());
    }
    conn.execute("UPDATE chat_session SET pc_id = ?2 WHERE id = ?1", params![session_id, to]).map_err(err)?;
    get_session(conn, session_id)
}

/// What the characters are told about the player's character: who they are,
/// so the cast knows who they're talking to. Empty when you're just a name.
pub fn player_lane(conn: &Connection, session_id: &str) -> String {
    let Some(pc) = get_session(conn, session_id).ok().and_then(|v| v.pc) else { return String::new() };
    let Ok(Some(c)) = card(conn, &pc.id) else { return String::new() };
    let cut = |t: &str, n: usize| -> String { resolve_macros(t, &c.name, &c.name).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect() };
    let mut s = format!(
        "\n\nThe player is playing {name}, a character of their own, and {{{{user}}}} means {name}. What the characters can know of them: {desc}",
        name = c.name,
        desc = cut(&c.description, 700)
    );
    if !c.personality.trim().is_empty() {
        s.push_str(&format!(" Personality: {}", cut(&c.personality, 300)));
    }
    s.push_str(&format!(" Never speak or act for {}: that is the player's.", c.name));
    s
}

/// Every session not in Trash, newest first.
pub fn list_sessions(conn: &Connection) -> Result<Vec<SessionSummary>, String> {
    summaries(conn, "deleted_at IS NULL ORDER BY updated_at DESC")
}

/// The sessions in Trash, most recently trashed first.
pub fn list_trash(conn: &Connection) -> Result<Vec<SessionSummary>, String> {
    summaries(conn, "deleted_at IS NOT NULL ORDER BY deleted_at DESC")
}

fn summaries(conn: &Connection, filter: &str) -> Result<Vec<SessionSummary>, String> {
    type Head = (String, String, String, Option<String>, Option<String>, Option<i64>, Option<String>, Option<String>, Option<String>);
    let ids: Vec<Head> = conn
        .prepare(&format!("SELECT id, title, updated_at, pc_id, starred_at, position, deleted_at, parent_id, parent_title FROM chat_session WHERE {filter}"))
        .map_err(err)?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?)))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    let lineage = crate::lineage::Lineage::load(conn)?;
    let heads = lineage.heads();
    let placed = |id: &str, name: &str, played: bool| {
        let root = lineage.root(id);
        SessionCharacter { id: id.to_string(), name: name.to_string(), current: heads.get(&root).cloned(), version: lineage.version(id), root, played }
    };
    let mut out = Vec::new();
    let branches = crate::branch::branch_counts(conn)?;
    for (id, title, updated_at, pc_id, starred_at, position, deleted_at, parent_id, parent_title) in ids {
        let cast = cast_cards(conn, &id)?;
        let mut characters: Vec<SessionCharacter> = cast.iter().map(|c| placed(&c.id, &c.name, false)).collect();
        if let Some(pc) = pc_id.as_deref().map(|p| card(conn, p)).transpose()?.flatten() {
            characters.push(placed(&pc.id, &pc.name, true));
        }
        let last: Option<(String, String)> = conn
            .query_row(
                "SELECT kind, content FROM chat_message WHERE session_id = ?1 AND hidden_at IS NULL AND kind NOT IN ('check', 'combat') ORDER BY seq DESC LIMIT 1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM chat_message WHERE session_id = ?1 AND hidden_at IS NULL", params![id], |r| r.get(0))
            .map_err(err)?;
        let branched = branches.get(&id).copied().unwrap_or(0);
        let bundle = crate::bundles::session_label(conn, &id);
        out.push(SessionSummary {
            cast: cast_of(&cast),
            characters,
            last_line: last.as_ref().map(|(_, c)| c.chars().take(160).collect()).unwrap_or_default(),
            last_kind: last.map(|(k, _)| k),
            message_count: count,
            id,
            title,
            updated_at,
            starred: starred_at.is_some(),
            position,
            deleted_at,
            branches: branched,
            bundle,
            parent_id,
            parent_title,
        });
    }
    Ok(out)
}

/// The sessions with these characters in them (D-185), each as a character
/// across its versions, in the cast or played: every one of them, and with
/// `exact`, nobody else in the cast (who the player played doesn't count
/// against it). Newest first; none for a group never played.
pub fn sessions_with(conn: &Connection, ids: &[String], exact: bool) -> Result<Vec<SessionSummary>, String> {
    let lineage = crate::lineage::Lineage::load(conn)?;
    let want: std::collections::BTreeSet<String> = ids.iter().map(|id| lineage.root(id)).collect();
    Ok(list_sessions(conn)?
        .into_iter()
        .filter(|s| {
            let all = want.iter().all(|w| s.characters.iter().any(|c| &c.root == w));
            all && (!exact || s.characters.iter().all(|c| c.played || want.contains(&c.root)))
        })
        .collect())
}

pub fn append(
    conn: &Connection,
    session_id: &str,
    kind: &str,
    character_id: Option<&str>,
    content: &str,
) -> Result<ChatMessage, String> {
    // MAX over every row, hidden ones included, so a new line never reuses
    // a seq that a rewound-past line still holds.
    let seq: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM chat_message WHERE session_id = ?1",
            params![session_id],
            |r| r.get(0),
        )
        .map_err(err)?;
    let msg = ChatMessage {
        id: uuid::Uuid::new_v4().to_string(),
        seq,
        kind: kind.to_string(),
        character_id: character_id.map(str::to_string),
        content: content.to_string(),
        created_at: now(),
        event_seq: None,
        edited: false,
        beat: None,
        test: false,
        turn: None,
    };
    conn.execute(
        "INSERT INTO chat_message (id, session_id, seq, kind, character_id, content, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![msg.id, session_id, msg.seq, msg.kind, msg.character_id, msg.content, msg.created_at],
    )
    .map_err(err)?;
    conn.execute("UPDATE chat_session SET updated_at = ?2 WHERE id = ?1", params![session_id, msg.created_at])
        .map_err(err)?;
    Ok(msg)
}

/// Replace a message's text (used when Continue extends a cut-off reply).
pub fn set_content(conn: &Connection, id: &str, content: &str) -> Result<(), String> {
    conn.execute("UPDATE chat_message SET content = ?2 WHERE id = ?1", params![id, content]).map_err(err)?;
    Ok(())
}

/// Join a continuation onto a reply that stopped mid-way: a new paragraph
/// stays a paragraph; otherwise one space, or none before punctuation.
pub fn join_continuation(prev: &str, more: &str) -> String {
    let more_trim = more.trim_start();
    if more.starts_with('\n') || prev.ends_with('\n') {
        return format!("{}\n\n{}", prev.trim_end(), more_trim);
    }
    let tight = more_trim.starts_with(|c: char| matches!(c, ',' | '.' | ';' | ':' | '!' | '?' | '…' | ')' | '\''));
    if tight {
        format!("{}{}", prev.trim_end(), more_trim)
    } else {
        format!("{} {}", prev.trim_end(), more_trim)
    }
}

/// The user turn that asks for the rest of a cut-off reply.
pub const CONTINUE_NUDGE: &str =
    "(Your last reply was cut off. Continue it from exactly where it stopped, without repeating anything.)";

/// "Ask the model for" in the reading menu, sent as a hint each turn.
pub fn length_hint(length: Option<&str>) -> Option<&'static str> {
    match length? {
        "brief" => Some(" Keep this reply brief: a few sentences, one short paragraph at most."),
        "measured" => Some(" Keep this reply to about two or three paragraphs."),
        "long" => Some(" This reply can run long, four to six paragraphs, if the moment has room."),
        _ => None,
    }
}

/// Hide one line (Retry sets the replaced reply aside; nothing is deleted).
pub fn hide_message(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("UPDATE chat_message SET hidden_at = ?2 WHERE id = ?1", params![id, now()]).map_err(err)?;
    Ok(())
}

/// Bring a hidden line back (a failed Retry restores the old reply).
pub fn unhide_message(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("UPDATE chat_message SET hidden_at = NULL WHERE id = ?1", params![id]).map_err(err)?;
    Ok(())
}

/// Error unless `message_id` is a visible line of `session_id`.
pub fn check_visible_in(conn: &Connection, session_id: &str, message_id: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT seq FROM chat_message WHERE id = ?1 AND session_id = ?2 AND hidden_at IS NULL",
        params![message_id, session_id],
        |r| r.get(0),
    )
    .optional()
    .map_err(err)?
    .ok_or_else(|| "That line isn't in this session any more.".to_string())
}

/// Rewind to a line: every visible line after it is hidden (kept in the
/// table, out of the log and the prompt). The chosen line stays. Returns how
/// many lines were hidden.
pub fn rewind_to(conn: &Connection, session_id: &str, message_id: &str) -> Result<usize, String> {
    let seq = check_visible_in(conn, session_id, message_id)?;
    let at = now();
    let hidden = conn
        .execute(
            "UPDATE chat_message SET hidden_at = ?3
             WHERE session_id = ?1 AND hidden_at IS NULL AND seq > ?2",
            params![session_id, seq, at],
        )
        .map_err(err)?;
    conn.execute("UPDATE chat_session SET updated_at = ?2 WHERE id = ?1", params![session_id, at])
        .map_err(err)?;
    Ok(hidden)
}

/// Replace a visible line's text. The old text goes into
/// `chat_message_revision` first. Empty text is refused; unchanged text is a
/// no-op.
pub fn edit_message(conn: &Connection, message_id: &str, content: &str) -> Result<(), String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("A line can't be empty. Rewind to this point to drop it instead.".into());
    }
    let old: String = conn
        .query_row(
            "SELECT content FROM chat_message WHERE id = ?1 AND hidden_at IS NULL",
            params![message_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?
        .ok_or("That line no longer exists.")?;
    if old == content {
        return Ok(());
    }
    let at = now();
    conn.execute(
        "INSERT INTO chat_message_revision (id, message_id, content, replaced_at) VALUES (?1, ?2, ?3, ?4)",
        params![uuid::Uuid::new_v4().to_string(), message_id, old, at],
    )
    .map_err(err)?;
    conn.execute(
        "UPDATE chat_message SET content = ?2, edited_at = ?3, turn = NULL WHERE id = ?1",
        params![message_id, content, at],
    )
    .map_err(err)?;
    Ok(())
}

/// The greeting text an opener names, macros resolved.
pub fn greeting_text(card: &CardView, index: usize, user_name: &str) -> Option<String> {
    let raw = if index == 0 {
        Some(card.first_mes.as_str())
    } else {
        card.alternate_greetings.get(index - 1).map(String::as_str)
    }?;
    let text = resolve_macros(raw, &card.name, user_name);
    (!text.trim().is_empty()).then_some(text)
}

pub fn create_session(
    conn: &Connection,
    character_ids: &[String],
    opener: Option<&Opener>,
    user_name: &str,
) -> Result<SessionView, String> {
    create_session_as(conn, &uuid::Uuid::new_v4().to_string(), character_ids, opener, user_name)
}

/// As `create_session`, under a given id. Every die keys off the session id
/// (`chance`), so a replay fixture pins it to roll the same as its recording.
pub fn create_session_as(
    conn: &Connection,
    id: &str,
    character_ids: &[String],
    opener: Option<&Opener>,
    user_name: &str,
) -> Result<SessionView, String> {
    let mut cast = Vec::new();
    for id in character_ids {
        if cast.iter().any(|c: &CardView| &c.id == id) {
            continue;
        }
        cast.push(card(conn, id)?.ok_or_else(|| format!("Character {id} isn't in the roster any more."))?);
    }
    if cast.is_empty() {
        return Err("Pick at least one character for the session.".into());
    }
    let user_name = match user_name.trim() {
        "" => DEFAULT_USER_NAME,
        n => n,
    };
    let at = now();
    let title = cast.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(" & ");
    conn.execute(
        "INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
        params![id, title, user_name, at],
    )
    .map_err(err)?;
    for (i, c) in cast.iter().enumerate() {
        conn.execute(
            "INSERT INTO chat_member (session_id, character_id, position) VALUES (?1, ?2, ?3)",
            params![id, c.id, i as i64],
        )
        .map_err(err)?;
        conn.execute(
            "UPDATE character_library SET sessions_played = sessions_played + 1 WHERE character_id = ?1",
            params![c.id],
        )
        .map_err(err)?;
    }
    // Anyone left holding a state wakes in it (R6.2): told first, verbatim,
    // as state and not memory. The showing consumes (REVIEW-D 4.1): verbatim
    // on the first open, folded narration for a few more, then memory rather
    // than a billboard; a hold the person set keeps its verbatim treatment.
    // No line is added for a character holding nothing.
    for c in &cast {
        if let Some(line) = crate::agent::opening_line(conn, &c.id, &c.name)? {
            append(conn, id, "scene", None, &line)?;
        }
    }
    if let Some(o) = opener {
        let speaker = cast
            .iter()
            .find(|c| c.id == o.character_id)
            .ok_or("The opening scene belongs to someone outside the cast.")?;
        // Two openings, one scene (REVIEW-D 4.4): a held cast member wakes in
        // the hold, which arrived after the card's greeting was written — the
        // greeting yields to it, and the hold alone opens the scene. Opening
        // without a greeting is the path the greeting-less imports already
        // walk, so nobody is spoken for and nothing is contradicted.
        if crate::agent::held(conn, &speaker.id)?.is_none() {
            if let Some(text) = greeting_text(speaker, o.index, user_name) {
                append(conn, id, "npc", Some(&speaker.id), &text)?;
            }
        }
    }
    get_session(conn, id)
}

/// Bring a character into a session's cast, at the end (a staged entrance).
/// Already in the cast: no change. Returns whether they were added.
pub fn add_member(conn: &Connection, session_id: &str, character_id: &str) -> Result<bool, String> {
    let position: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM chat_member WHERE session_id = ?1",
            params![session_id],
            |r| r.get(0),
        )
        .map_err(err)?;
    let n = conn
        .execute(
            "INSERT OR IGNORE INTO chat_member (session_id, character_id, position) VALUES (?1, ?2, ?3)",
            params![session_id, character_id, position],
        )
        .map_err(err)?;
    Ok(n > 0)
}

/// Take a character out of a session's cast. Their lines stay in the log.
pub fn remove_member(conn: &Connection, session_id: &str, character_id: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM chat_member WHERE session_id = ?1 AND character_id = ?2",
        params![session_id, character_id],
    )
    .map_err(err)?;
    Ok(())
}

/// What a call to Trash did: how many went, and how many starred ones stayed.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Trashed {
    pub moved: usize,
    pub kept_starred: usize,
}

/// Move sessions to Trash (D-249). Nothing is deleted: Undo or Restore brings
/// them back as they were. A starred session is kept unless `include_starred`
/// (D-251: a bulk delete skips what you starred; deleting one on purpose doesn't).
pub fn trash_sessions(conn: &Connection, ids: &[String], include_starred: bool) -> Result<Trashed, String> {
    let at = now();
    let mut out = Trashed { moved: 0, kept_starred: 0 };
    for id in ids {
        let starred: Option<bool> = conn
            .query_row("SELECT starred_at IS NOT NULL FROM chat_session WHERE id = ?1 AND deleted_at IS NULL", params![id], |r| r.get(0))
            .optional()
            .map_err(err)?;
        match starred {
            None => {}
            Some(true) if !include_starred => out.kept_starred += 1,
            Some(_) => {
                conn.execute("UPDATE chat_session SET deleted_at = ?2 WHERE id = ?1", params![id, at]).map_err(err)?;
                out.moved += 1;
            }
        }
    }
    Ok(out)
}

/// Bring sessions back from Trash (Undo, Restore).
pub fn restore_sessions(conn: &Connection, ids: &[String]) -> Result<usize, String> {
    let mut n = 0;
    for id in ids {
        n += conn.execute("UPDATE chat_session SET deleted_at = NULL WHERE id = ?1", params![id]).map_err(err)?;
    }
    Ok(n)
}

/// What deleting sessions for good takes and what it leaves, for the confirm
/// (r1 §3.3): their visible lines and session canon go; facts already sent
/// to a world stay there, as the world's entries.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DeleteCost {
    pub sessions: usize,
    pub lines: i64,
    pub canon: i64,
    pub sent_to_world: i64,
}

pub fn delete_cost(conn: &Connection, ids: &[String]) -> Result<DeleteCost, String> {
    let mut c = DeleteCost { sessions: 0, lines: 0, canon: 0, sent_to_world: 0 };
    for id in ids {
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM chat_session WHERE id = ?1", params![id], |r| r.get(0)).map_err(err)?;
        if n == 0 {
            continue;
        }
        c.sessions += 1;
        c.lines += conn
            .query_row("SELECT COUNT(*) FROM chat_message WHERE session_id = ?1 AND hidden_at IS NULL", params![id], |r| r.get::<_, i64>(0))
            .map_err(err)?;
        let (all, world): (i64, i64) = conn
            .query_row("SELECT COUNT(*), COALESCE(SUM(scope = 'world'), 0) FROM canon_fact WHERE session_id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?;
        c.canon += all - world;
        c.sent_to_world += world;
    }
    Ok(c)
}

/// The sessions whose 30 days in Trash are up, starred ones aside (D-249, D-251).
pub fn trash_due(conn: &Connection, days: i64) -> Result<Vec<String>, String> {
    let cutoff = (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339();
    conn.prepare("SELECT id FROM chat_session WHERE deleted_at IS NOT NULL AND deleted_at < ?1 AND starred_at IS NULL")
        .map_err(err)?
        .query_map(params![cutoff], |r| r.get(0))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
}

/// Star or unstar sessions (D-251). Starring doesn't move a session.
pub fn set_starred(conn: &Connection, ids: &[String], on: bool) -> Result<(), String> {
    let at = on.then(now);
    for id in ids {
        conn.execute("UPDATE chat_session SET starred_at = ?2 WHERE id = ?1", params![id, at]).map_err(err)?;
    }
    Ok(())
}

/// My order (D-255): the sessions in the order given, first at the top. A
/// session left out keeps its place; a new one has none and sits above.
pub fn set_order(conn: &Connection, ids: &[String]) -> Result<(), String> {
    for (i, id) in ids.iter().enumerate() {
        conn.execute("UPDATE chat_session SET position = ?2 WHERE id = ?1", params![id, i as i64]).map_err(err)?;
    }
    Ok(())
}

/// Rename a session. A blank title is refused.
pub fn rename_session(conn: &Connection, id: &str, title: &str) -> Result<(), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("A session needs a name.".into());
    }
    let n = conn.execute("UPDATE chat_session SET title = ?2 WHERE id = ?1", params![id, title]).map_err(err)?;
    if n == 0 {
        return Err("That session isn't there any more.".into());
    }
    Ok(())
}

/// Delete a session for good: its lines and their edits, what each mod kept,
/// and the rows that point at it without a foreign key (the model-call log
/// with its kept reasoning, the world binding). Canon facts, sittings and the
/// rest go by cascade; journal notes stay with the link cleared; whatever it
/// sent to a world stays in the world.
pub fn delete_session(conn: &Connection, mods: &[&dyn crate::gate::Mod], id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM chat_message_revision WHERE message_id IN (SELECT id FROM chat_message WHERE session_id = ?1)", params![id])
        .map_err(err)?;
    conn.execute("DELETE FROM model_reply WHERE surface IN ('session', 'backstage') AND owner_id = ?1", params![id]).map_err(err)?;
    conn.execute("DELETE FROM world_binding WHERE session_id = ?1", params![id]).map_err(err)?;
    conn.execute("DELETE FROM chat_message WHERE session_id = ?1", params![id]).map_err(err)?;
    crate::gate::delete_session(mods, conn, id)?;
    conn.execute("DELETE FROM chat_member WHERE session_id = ?1", params![id]).map_err(err)?;
    conn.execute("DELETE FROM chat_session WHERE id = ?1", params![id]).map_err(err)?;
    Ok(())
}

// ───────────────────────── who replies ─────────────────────────

fn mentions(text: &str, name: &str) -> bool {
    let first = name
        .split(|c: char| !c.is_alphanumeric())
        .find(|w| !w.is_empty())
        .unwrap_or("")
        .to_lowercase();
    if first.len() < 2 {
        return false;
    }
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w == first)
}

/// Of the cast named in a line, the one it speaks to. A name that opens the
/// line or is followed by a comma, colon or dash ("Lira, read it out") is
/// addressed; a name that is only owned ("Gorran's debt") or merely sits in
/// the line is not, so it loses to an addressed one; ties go to the earlier
/// name, then to cast order.
fn addressed<'a>(cast: &'a [CardView], text: &str) -> Option<&'a CardView> {
    let lower = text.to_lowercase();
    let mut best: Option<(u8, usize, &'a CardView)> = None;
    for c in cast.iter().filter(|c| mentions(text, &c.name)) {
        let first = c.name.split(|ch: char| !ch.is_alphanumeric()).find(|w| !w.is_empty()).unwrap_or("").to_lowercase();
        let mut class = 2u8;
        let mut at = usize::MAX;
        let mut from = 0;
        while let Some(k) = lower[from..].find(&first) {
            let i = from + k;
            from = i + first.len();
            let whole = lower[..i].chars().next_back().map_or(true, |ch| !ch.is_alphanumeric()) && lower[from..].chars().next().map_or(true, |ch| !ch.is_alphanumeric());
            if !whole {
                continue;
            }
            let rest = lower[from..].trim_start_matches([' ']);
            let owned = lower[from..].starts_with("'s") || lower[from..].starts_with("\u{2019}s");
            let here = if owned {
                2
            } else if lower[..i].trim().is_empty() || rest.starts_with([',', ':', '\u{2014}']) || rest.starts_with("- ") {
                0
            } else {
                1
            };
            if here < class || (here == class && i < at) {
                class = here;
                at = i;
            }
        }
        if best.map_or(true, |(bc, bp, _)| (class, at) < (bc, bp)) {
            best = Some((class, at, c));
        }
    }
    best.map(|(_, _, c)| c)
}

/// How the next speaker is chosen when the player targets and names nobody
/// (Settings → Who speaks next).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WhoNext {
    /// Whoever is most stirred by the line answers, if clearly more than
    /// whoever spoke last (P1). Characters with no reading are never stirred.
    #[default]
    Room,
    /// Whoever spoke last answers (the rule before P1).
    Last,
}

/// Below this, nobody is stirred enough to take the turn.
pub const STIR_MIN: f64 = 0.1;
/// How much more stirred than whoever spoke last someone must be to cut in.
pub const STIR_MARGIN: f64 = 0.05;

/// How much a line stirs one character, and what in them it touched.
#[derive(Debug, Clone, PartialEq)]
pub struct Stir {
    pub score: f64,
    pub stirred_by: Vec<String>,
}

/// Speaker weights (split S7): a mod that knows the cast's minds (the
/// psychology mod's readings, sharpened by a scene's pressure) says how much
/// a line stirs each character. `None` for someone it has no mind for.
pub trait Weigher {
    fn stir(&self, character_id: &str, line: &str) -> Option<Stir>;
}

/// Who answers, and why.
#[derive(Debug, Clone)]
pub struct Pick<'a> {
    pub card: &'a CardView,
    /// target | only | named | stirred | last | first
    pub how: &'static str,
    /// For `stirred`: the score and the primitives the line touched.
    pub score: f64,
    pub stirred_by: Vec<String>,
}

/// Who answers: the one the player picked; else the only cast member; else
/// the first one named in the player's line; else (with `WhoNext::Room` and
/// speaker weights) whoever the line stirs most, if clearly more than the
/// last speaker; else whoever spoke last; else the first in the cast.
///
/// With no text ("Go on"), the line is the newest message. When that is a
/// character's reply, the room reacts to it: its speaker isn't scored, and
/// keeps talking only if nobody else is stirred.
pub fn pick_next<'a>(
    cast: &'a [CardView],
    explicit: Option<&str>,
    text: &str,
    history: &[ChatMessage],
    weights: Option<&dyn Weigher>,
    rule: WhoNext,
) -> Option<Pick<'a>> {
    let plain = |card: &'a CardView, how: &'static str| Pick { card, how, score: 0.0, stirred_by: Vec::new() };
    if let Some(id) = explicit {
        if let Some(c) = cast.iter().find(|c| c.id == id) {
            return Some(plain(c, "target"));
        }
    }
    if cast.len() == 1 {
        return cast.first().map(|c| plain(c, "only"));
    }
    if let Some(c) = addressed(cast, text) {
        return Some(plain(c, "named"));
    }
    let last = history
        .iter()
        .rev()
        .find(|m| m.kind == "npc")
        .and_then(|m| m.character_id.as_deref())
        .and_then(|id| cast.iter().find(|c| c.id == id));
    let fallback = match last {
        Some(c) => plain(c, "last"),
        None => plain(cast.first()?, "first"),
    };
    let Some(weights) = weights.filter(|_| rule != WhoNext::Last) else {
        return Some(fallback);
    };

    let (line, speaker) = if !text.trim().is_empty() {
        (model_text(text), None)
    } else {
        match history.last() {
            Some(m) if m.kind == "npc" => (m.content.clone(), m.character_id.as_deref()),
            Some(m) => (model_text(&m.content), None),
            None => return Some(fallback),
        }
    };
    // Out of character is the player talking to the model, not the room.
    if line.starts_with("((") && line.ends_with("))") {
        return Some(fallback);
    }
    let stir = |c: &CardView| weights.stir(&c.id, &line);
    let incumbent = if speaker == Some(fallback.card.id.as_str()) {
        0.0
    } else {
        stir(fallback.card).map(|a| a.score).unwrap_or(0.0)
    };
    let mut best: Option<(&'a CardView, Stir)> = None;
    for c in cast.iter().filter(|c| Some(c.id.as_str()) != speaker) {
        if let Some(a) = stir(c) {
            if best.as_ref().map_or(true, |(_, b)| a.score > b.score) {
                best = Some((c, a));
            }
        }
    }
    match best {
        Some((c, a))
            if a.score >= STIR_MIN && (c.id == fallback.card.id || a.score >= incumbent + STIR_MARGIN) =>
        {
            Some(Pick { card: c, how: "stirred", score: a.score, stirred_by: a.stirred_by })
        }
        _ => Some(fallback),
    }
}

/// The responder rule without readings: target, only, named, last, first.
pub fn pick_responder<'a>(
    cast: &'a [CardView],
    explicit: Option<&str>,
    text: &str,
    history: &[ChatMessage],
) -> Option<&'a CardView> {
    pick_next(cast, explicit, text, history, None, WhoNext::Last).map(|p| p.card)
}

// ───────────────────────── prompt ─────────────────────────

fn section(out: &mut String, heading: &str, body: &str) {
    let body = body.trim();
    if !body.is_empty() {
        out.push_str("\n\n## ");
        out.push_str(heading);
        out.push('\n');
        out.push_str(body);
    }
}

#[cfg(test)]
pub fn character_block_for_test(c: &CardView) -> String {
    character_block(c, "You")
}

fn character_block(c: &CardView, user_name: &str) -> String {
    let mut s = resolve_macros(c.description.trim(), &c.name, user_name);
    let personality = resolve_macros(c.personality.trim(), &c.name, user_name);
    if !personality.is_empty() {
        if !s.is_empty() {
            s.push_str("\n\n");
        }
        s.push_str(&format!("{}'s personality: {personality}", c.name));
    }
    // What kind of creature it is, and how old that is for it (D-296): plain words.
    if !c.species.trim().is_empty() {
        if !s.is_empty() {
            s.push_str("\n\n");
        }
        s.push_str(&format!("{} is {}.", c.name, c.species.trim()));
    }
    // The card's details, verbatim (D-189); gated ones come only through the body mod.
    let details = crate::engine::fields::prompt_line(&c.details);
    if !details.is_empty() {
        if !s.is_empty() {
            s.push_str("\n\n");
        }
        s.push_str(&format!("{}'s details: {details}", c.name));
    }
    s
}

/// One reply's prompt, lane by lane. The system prompt is frame → voice →
/// state → lore; history rides as chat messages. Empty lanes add nothing.
#[derive(Clone, Default)]
pub struct PromptLanes {
    /// Kyma's chat identity and who else is present.
    pub frame: String,
    /// What the card's author wrote: description, personality, scenario,
    /// example dialogue. Verbatim apart from macros.
    pub voice: String,
    /// Engine-rendered current state (empty until the engine exists).
    pub state: String,
    /// The world, the lorebook entries pulled for this speaker, summaries and canon.
    pub lore: String,
    pub history: Vec<ApiMessage>,
    /// Index in the log of the first line that fits in `history`; earlier
    /// lines are out of the model's view (compaction summarizes them).
    pub history_from: usize,
    /// Speed › lean prompts: the lanes that change least go first (the world, the lore, the
    /// summaries), then the engine's state, which changes every turn and so sits last, next to
    /// the history, where its rules are freshest. The same lanes, in a different order.
    pub lean: bool,
}

impl PromptLanes {
    pub fn system(&self) -> String {
        let mut s = self.frame.clone();
        let order = if self.lean { [&self.voice, &self.lore, &self.state] } else { [&self.voice, &self.state, &self.lore] };
        for lane in order {
            if !lane.trim().is_empty() {
                s.push_str(lane);
            }
        }
        s
    }
}

/// Standing rule for out-of-character text. The player's `((…))` asides are
/// addressed to the model, so it must not answer them as the character.
pub const OOC_RULE: &str = "\n\nText in ((double parentheses)) is the player speaking out of character, to you rather than to the characters. Don't treat it as something said or done in the story. If it asks for something to happen in the story (move on, skip ahead, change the pace), make it happen in your next in-character reply, without answering out of character. If a message is only an out-of-character question or remark, answer it briefly, out of character, inside ((double parentheses)), and don't continue the scene unless asked.";

/// Frame lane: the ratified chat identity, plus the rest of the cast.
pub fn frame_lane(cast: &[CardView], speaker: &CardView, user_name: &str) -> String {
    let mut s = chat_identity_for(&speaker.name, user_name);
    let others: Vec<&str> = cast.iter().filter(|c| c.id != speaker.id).map(|c| c.name.as_str()).collect();
    if !others.is_empty() {
        s.push_str(&format!(
            " Also in this scene: {}. Write only {}'s next reply; never speak or act for the others either.",
            others.join(", "),
            speaker.name
        ));
    }
    s.push_str(OOC_RULE);
    s.push_str(crate::turn::PERCEIVE_RULE);
    s
}

/// What the model sees for a player line. A `/ooc text` line is sent as
/// `((text))`, so the model meets one convention. Stored text is unchanged.
pub fn model_text(text: &str) -> String {
    let t = text.trim();
    if t.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("/ooc")) {
        let rest = &t[4..];
        if rest.starts_with(char::is_whitespace) && !rest.trim().is_empty() {
            return format!("(({}))", rest.trim());
        }
    }
    text.to_string()
}

/// Voice lane: each cast member's description and personality, then the
/// speaker's scenario and (when `with_examples`) example dialogue.
pub fn voice_lane(cast: &[CardView], speaker: &CardView, user_name: &str, with_examples: bool) -> String {
    let mut s = String::new();
    section(&mut s, &speaker.name, &character_block(speaker, user_name));
    for o in cast.iter().filter(|c| c.id != speaker.id) {
        section(&mut s, &o.name, &character_block(o, user_name));
    }
    section(&mut s, "Scenario", &resolve_macros(&speaker.scenario, &speaker.name, user_name));
    if with_examples {
        let ex = resolve_macros(&speaker.mes_example, &speaker.name, user_name);
        let ex = ex.replace("<START>", "---");
        section(&mut s, &format!("How {} talks (examples)", speaker.name), &ex);
    }
    s
}

/// Frame + voice as one system prompt (no state or lore yet).
pub fn system_prompt(cast: &[CardView], speaker: &CardView, user_name: &str, with_examples: bool) -> String {
    frame_lane(cast, speaker, user_name) + &voice_lane(cast, speaker, user_name, with_examples)
}

fn name_of<'a>(cast: &'a [CardView], id: Option<&str>) -> &'a str {
    id.and_then(|id| cast.iter().find(|c| c.id == id))
        .map(|c| c.name.as_str())
        .unwrap_or("Someone")
}

/// How one log line reaches a speaker (`history_window`, and the witnessed
/// digest, which is the same view: what this character could perceive).
pub enum Hears {
    /// The speaker's own line.
    Own(String),
    /// Told to the speaker in these words.
    Told(String),
    /// Out of the story and not the speaker's (a guide's line or an aside).
    Elsewhere,
    /// Nothing to tell (an unreadable roll, a mod line that isn't told).
    Nothing,
}

#[allow(clippy::too_many_arguments)]
pub fn heard_line(
    m: &ChatMessage,
    speaker: &CardView,
    cast: &[CardView],
    user_name: &str,
    guide_speaking: bool,
    multi: bool,
    thoughts: crate::turn::Thoughts,
    mods: &[&dyn crate::gate::Mod],
) -> Hears {
    match (m.kind.as_str(), m.character_id.as_deref()) {
        ("npc", Some(id)) if id == speaker.id => Hears::Own(m.content.clone()),
        ("npc", id) => Hears::Told(format!("{}: {}", name_of(cast, id), m.content)),
        ("guide", _) if guide_speaking => Hears::Own(m.content.clone()),
        ("aside", _) if guide_speaking => Hears::Told(format!("(to you) {}", m.content)),
        ("guide", _) | ("aside", _) => Hears::Elsewhere,
        // A scene's narration (its opener) is told to everyone, unnamed.
        ("scene", _) => Hears::Told(m.content.clone()),
        // A roll Kyma made: the model hears the settled result.
        ("check", _) => match crate::checks::of(m) {
            Some(c) => Hears::Told(crate::checks::model_line(&c)),
            None => Hears::Nothing,
        },
        // A mod's log line (a fight's settled event): told in its words, or not at all.
        (k, _) if crate::gate::writes(mods, k) => match crate::gate::heard(mods, m) {
            crate::gate::Heard::Told(t) => Hears::Told(t),
            _ => Hears::Nothing,
        },
        _ => {
            let text = crate::turn::for_cast(m, user_name, thoughts);
            // A line laid out beat by beat already names whose turn it is.
            let laid_out = text != model_text(&m.content);
            let ooc = text.starts_with("((") && text.ends_with("))");
            if multi && !ooc && !laid_out && !user_name.trim().is_empty() {
                Hears::Told(format!("{}: {}", user_name.trim(), text))
            } else {
                Hears::Told(text)
            }
        }
    }
}

/// History → chat messages for `speaker`. The speaker's own lines are the
/// assistant; the player and other cast members are the user side (others
/// prefixed with their name, and in a group the player too, so the model
/// can tell the player from the cast). Consecutive same-role turns are merged and the
/// list always starts and ends on a user turn, since some chat templates
/// (Gemma's, for one) refuse anything else.
pub fn history_messages(
    cast: &[CardView],
    speaker: &CardView,
    user_name: &str,
    history: &[ChatMessage],
    knobs: &ChatKnobs,
    system_chars: usize,
    mods: &[&dyn crate::gate::Mod],
) -> Vec<ApiMessage> {
    history_window(cast, speaker, user_name, history, knobs, system_chars, mods).1
}

/// `history_messages`, plus the index of the first log line that fit.
pub fn history_window(
    cast: &[CardView],
    speaker: &CardView,
    user_name: &str,
    history: &[ChatMessage],
    knobs: &ChatKnobs,
    system_chars: usize,
    mods: &[&dyn crate::gate::Mod],
) -> (usize, Vec<ApiMessage>) {
    let budget = knobs.char_budget.saturating_sub(system_chars).max(2_000);
    let multi = cast.len() > 1;
    // Lines outside the story reach only the guide that wrote them. A test
    // table opens on a guide line, so the guide is known by having spoken.
    let guide_speaking = history.iter().any(|m| m.kind == "guide" && m.character_id.as_deref() == Some(speaker.id.as_str()));
    let mut picked: Vec<ApiMessage> = Vec::new();
    let mut used = 0usize;
    let mut from = history.len();
    for (i, m) in history.iter().enumerate().rev().take(knobs.history_entries.max(1)) {
        let (role, content) = match heard_line(m, speaker, cast, user_name, guide_speaking, multi, knobs.thoughts, mods) {
            Hears::Own(t) => ("assistant", t),
            Hears::Told(t) => ("user", t),
            // Not this speaker's to hear, and not out of view either.
            Hears::Elsewhere => {
                from = i;
                continue;
            }
            Hears::Nothing => continue,
        };
        let cost = content.chars().count() + 2;
        if !picked.is_empty() && used + cost > budget {
            break;
        }
        used += cost;
        from = i;
        picked.push(ApiMessage { role: role.into(), content });
    }
    picked.reverse();

    let mut out: Vec<ApiMessage> = Vec::new();
    for m in picked {
        match out.last_mut() {
            Some(prev) if prev.role == m.role => {
                prev.content.push_str("\n\n");
                prev.content.push_str(&m.content);
            }
            _ => out.push(m),
        }
    }
    if out.first().map(|m| m.role.as_str()) != Some("user") {
        out.insert(0, ApiMessage { role: "user".into(), content: "(The scene begins.)".into() });
    }
    if out.last().map(|m| m.role.as_str()) != Some("user") {
        let nudge = if multi {
            format!("({} goes on.)", speaker.name)
        } else {
            "(Continue.)".to_string()
        };
        out.push(ApiMessage { role: "user".into(), content: nudge });
    }
    // In a fight, the reply voices what the engine settled and stops at the next turn.
    if let Some(last) = out.last_mut() {
        for note in crate::gate::turn_notes(mods, history) {
            last.content.push_str("\n\n");
            last.content.push_str(&note);
        }
    }
    (from, out)
}

/// All lanes for one reply. `state` is the engine's lane (a scene in play,
/// S5); `lore` is what the story has established (session canon). The example dialogue is the first thing dropped when the system
/// lanes would eat more than half the budget.
pub fn build_prompt(
    cast: &[CardView],
    speaker: &CardView,
    user_name: &str,
    history: &[ChatMessage],
    knobs: &ChatKnobs,
    state: String,
    lore: String,
    mods: &[&dyn crate::gate::Mod],
) -> PromptLanes {
    let mut lanes = PromptLanes {
        frame: frame_lane(cast, speaker, user_name),
        voice: voice_lane(cast, speaker, user_name, true),
        state,
        lore,
        ..PromptLanes::default()
    };
    if lanes.system().chars().count() > knobs.char_budget / 2 {
        lanes.voice = voice_lane(cast, speaker, user_name, false);
    }
    (lanes.history_from, lanes.history) = history_window(cast, speaker, user_name, history, knobs, lanes.system().chars().count(), mods);
    lanes
}

#[cfg(test)]
mod continuation_tests {
    use super::*;

    #[test]
    fn joins_mid_sentence_mid_word_and_new_paragraph() {
        assert_eq!(join_continuation("She looks at", " the door."), "She looks at the door.");
        assert_eq!(join_continuation("She looks at the door", ", then away."), "She looks at the door, then away.");
        assert_eq!(join_continuation("End of one.", "\n\nNext."), "End of one.\n\nNext.");
        assert_eq!(join_continuation("She said,", "\"Hi.\""), "She said, \"Hi.\"");
    }

    #[test]
    fn length_hints_cover_the_three_settings() {
        assert!(length_hint(Some("brief")).unwrap().contains("brief"));
        assert!(length_hint(Some("long")).is_some());
        assert!(length_hint(Some("measured")).is_some());
        assert_eq!(length_hint(Some("other")), None);
        assert_eq!(length_hint(None), None);
    }
}

/// Tidy a model reply: drop a leading "Name:" the model echoed and anything
/// after it starts writing the player's turn.
pub fn clean_reply(text: &str, speaker: &str, user_name: &str) -> String {
    let mut t = text.trim();
    for prefix in [format!("{speaker}:"), format!("**{speaker}:**")] {
        if let Some(rest) = t.strip_prefix(prefix.as_str()) {
            t = rest.trim_start();
        }
    }
    let cut = format!("\n{user_name}:");
    if let Some(i) = t.find(&cut) {
        t = &t[..i];
    }
    t.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library;

    fn knobs() -> ChatKnobs {
        ChatKnobs { history_entries: 20, char_budget: 24_000, thoughts: Default::default() }
    }

    fn db_with(cards: &[&str]) -> (Connection, Vec<String>) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let mut parsed = Vec::new();
        for (i, json) in cards.iter().enumerate() {
            parsed.push(
                library::parse_card(json.to_string(), "json", format!("c{i}.json"), json.as_bytes().to_vec(), None)
                    .unwrap(),
            );
        }
        let res = library::import_parsed(&conn, parsed, None).unwrap();
        (conn, res.added.into_iter().map(|r| r.id).collect())
    }

    fn card_json(name: &str) -> String {
        serde_json::json!({
            "spec": "chara_card_v2", "spec_version": "2.0",
            "data": {
                "name": name, "description": "{{char}} keeps the lighthouse.",
                "personality": "dry", "scenario": "A storm, {{user}} at the door.",
                "first_mes": "Hello, {{user}}. I'm {{char}}.",
                "alternate_greetings": ["<USER>, you're late."],
                "mes_example": "<START>\n{{user}}: hi\n{{char}}: hm.",
                "system_prompt": "SENTINEL-SP", "post_history_instructions": "SENTINEL-PHI",
                "creator_notes": "SENTINEL-NOTES", "tags": ["SENTINEL-TAG"]
            }
        })
        .to_string()
    }

    #[test]
    fn macros_resolve_any_case_and_legacy_forms() {
        assert_eq!(resolve_macros("{{Char}} meets {{USER}} <BOT>/<USER>", "Ada", "Kit"), "Ada meets Kit Ada/Kit");
        assert_eq!(resolve_macros("no {macros} <here>", "A", "B"), "no {macros} <here>");
        assert_eq!(resolve_macros("ünï {{char}}", "Æ", "B"), "ünï Æ");
    }

    #[test]
    fn create_copies_the_chosen_greeting_resolved() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let s = create_session(&conn, &ids, Some(&Opener { character_id: ids[0].clone(), index: 1 }), "Kit").unwrap();
        assert_eq!(s.title, "Mara");
        assert_eq!(s.messages.len(), 1);
        assert_eq!(s.messages[0].content, "Kit, you're late.");
        let played: i64 = conn
            .query_row("SELECT sessions_played FROM character_library WHERE character_id = ?1", params![ids[0]], |r| r.get(0))
            .unwrap();
        assert_eq!(played, 1);
        assert_eq!(list_sessions(&conn).unwrap()[0].message_count, 1);
    }

    #[test]
    fn playing_as_your_own_character_names_you_and_tells_the_cast_who_you_are() {
        let (conn, ids) = db_with(&[&card_json("Mara"), &card_json("Bram")]);
        let s = create_session(&conn, &[ids[0].clone()], None, "Kit").unwrap();
        assert!(player_lane(&conn, &s.id).is_empty());
        assert!(set_player(&conn, &s.id, Some(&ids[0])).is_err(), "the cast can't also be the player");
        let v = set_player(&conn, &s.id, Some(&ids[1])).unwrap();
        assert_eq!(v.pc.as_ref().map(|p| p.id.as_str()), Some(ids[1].as_str()));
        assert_eq!(v.user_name, "Bram");
        let lane = player_lane(&conn, &s.id);
        assert!(lane.contains("The player is playing Bram") && lane.contains("Never speak or act for Bram"));
        let v = set_player(&conn, &s.id, None).unwrap();
        assert!(v.pc.is_none() && player_lane(&conn, &s.id).is_empty());
    }

    #[test]
    fn sessions_are_found_by_character_across_versions_including_or_exactly() {
        let (conn, ids) = db_with(&[&card_json("Mara"), &card_json("Bram"), &card_json("Odile")]);
        let (mara, bram, odile) = (ids[0].clone(), ids[1].clone(), ids[2].clone());
        let solo = create_session(&conn, &[mara.clone()], None, "Kit").unwrap().id;
        let pair = create_session(&conn, &[mara.clone(), bram.clone()], None, "Kit").unwrap().id;
        let played = create_session(&conn, &[odile.clone()], None, "Kit").unwrap().id;
        set_player(&conn, &played, Some(&bram)).unwrap();
        // Mara is edited: a new version takes her place in the roster.
        conn.execute(
            "INSERT INTO character (id, name, creator, character_version, spec, card_json, source_format, source_name, source_bytes, source_sha256, portrait_mime, parent_id, status, created_at)
             SELECT 'mara2', name, creator, character_version, spec, card_json, source_format, source_name, source_bytes, source_sha256, portrait_mime, id, 'active', '9999' FROM character WHERE id = ?1",
            params![mara],
        )
        .unwrap();
        conn.execute("UPDATE character SET status = 'superseded' WHERE id = ?1", params![mara]).unwrap();
        let found = |ids: &[&String], exact| {
            let mut v: Vec<String> = sessions_with(&conn, &ids.iter().map(|s| s.to_string()).collect::<Vec<_>>(), exact).unwrap().into_iter().map(|s| s.id).collect();
            v.sort();
            v
        };
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        let mara2 = "mara2".to_string();
        assert_eq!(found(&[&mara2], false), sorted(vec![solo.clone(), pair.clone()]), "the new version finds what the old one played");
        assert_eq!(found(&[&mara2], true), vec![solo.clone()]);
        assert_eq!(found(&[&mara2, &bram], false), vec![pair.clone()]);
        assert_eq!(found(&[&bram], false), sorted(vec![pair.clone(), played.clone()]), "the player's character counts");
        assert_eq!(found(&[&odile], true), vec![played.clone()], "who you played doesn't stop a group being exact");
        assert_eq!(found(&[&odile, &bram], true), vec![played.clone()]);
        assert!(found(&[&mara2, &odile], false).is_empty(), "a group never played has no session");
        let s = list_sessions(&conn).unwrap().into_iter().find(|s| s.id == solo).unwrap();
        assert_eq!((s.characters[0].root.as_str(), s.characters[0].version, s.characters[0].current.as_deref()), (mara.as_str(), 1, Some("mara2")));
    }

    #[test]
    fn blank_user_name_falls_back_and_empty_cast_is_refused() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        assert!(create_session(&conn, &[], None, "").is_err());
        let s = create_session(&conn, &ids, Some(&Opener { character_id: ids[0].clone(), index: 0 }), "  ").unwrap();
        assert_eq!(s.user_name, DEFAULT_USER_NAME);
        assert_eq!(s.messages[0].content, "Hello, You. I'm Mara.");
    }

    #[test]
    fn prompt_carries_card_blocks_but_never_quarantined_fields() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let cast = vec![card(&conn, &ids[0]).unwrap().unwrap()];
        let sys = system_prompt(&cast, &cast[0], "Kit", true);
        assert!(sys.contains("You are Mara"));
        assert!(sys.contains("Mara keeps the lighthouse."));
        assert!(sys.contains("A storm, Kit at the door."));
        assert!(sys.contains("Kit: hi"));
        for s in ["SENTINEL-SP", "SENTINEL-PHI", "SENTINEL-NOTES", "SENTINEL-TAG"] {
            assert!(!sys.contains(s), "{s} leaked into the prompt");
        }
    }

    #[test]
    fn a_player_turn_reaches_the_cast_beat_by_beat_and_a_reading_survives_until_edit() {
        let (conn, ids) = db_with(&[&card_json("Mara"), &card_json("Bram")]);
        let s = create_session(&conn, &ids, Some(&Opener { character_id: ids[0].clone(), index: 0 }), "Kit").unwrap();
        let m = append(&conn, &s.id, "pc", None, "*sits by the fire* {Bram is lying.} \"Long day.\"").unwrap();
        let cast = cast_cards(&conn, &s.id).unwrap();
        let msgs = history_messages(&cast, &cast[0], "Kit", &messages(&conn, &s.id).unwrap(), &knobs(), 1000, &[]);
        let last = &msgs.last().unwrap().content;
        assert!(last.contains("(Kit's turn, in order.") && last.contains("- thinks: Bram is lying."), "{last}");
        assert!(!last.contains("Kit: *sits"), "a laid-out turn is not name-prefixed again");
        assert!(system_prompt(&cast, &cast[0], "Kit", true).contains("{curly braces} is always a thought"));

        crate::turn::store(&conn, &m.id, &[crate::turn::Beat { kind: crate::turn::Kind::Do, text: "sits".into() }], "model").unwrap();
        assert!(messages(&conn, &s.id).unwrap().last().unwrap().turn.is_some());
        edit_message(&conn, &m.id, "\"Long day.\"").unwrap();
        assert!(messages(&conn, &s.id).unwrap().last().unwrap().turn.is_none(), "an edit is read afresh");
    }

    #[test]
    fn history_starts_and_ends_on_user_and_maps_roles() {
        let (conn, ids) = db_with(&[&card_json("Mara"), &card_json("Bram")]);
        let s = create_session(&conn, &ids, Some(&Opener { character_id: ids[0].clone(), index: 0 }), "Kit").unwrap();
        append(&conn, &s.id, "npc", Some(&ids[1]), "Evening.").unwrap();
        append(&conn, &s.id, "pc", None, "Hi both").unwrap();
        let cast = cast_cards(&conn, &s.id).unwrap();
        let hist = messages(&conn, &s.id).unwrap();
        let msgs = history_messages(&cast, &cast[0], "Kit", &hist, &knobs(), 1000, &[]);
        let roles: Vec<&str> = msgs.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
        assert!(msgs[2].content.starts_with("Bram: Evening.\n\nKit: Hi both"));
        // Out-of-character lines are to the model, so they carry no name.
        append(&conn, &s.id, "pc", None, "/ooc slower please").unwrap();
        let hist = messages(&conn, &s.id).unwrap();
        let msgs = history_messages(&cast, &cast[0], "Kit", &hist, &knobs(), 1000, &[]);
        assert!(msgs.last().unwrap().content.ends_with("Kit: Hi both\n\n((slower please))"));

        // Ending on the speaker's own line gets a nudge so the model answers.
        let only_greeting = &hist[..1];
        let msgs = history_messages(&cast, &cast[0], "Kit", only_greeting, &knobs(), 1000, &[]);
        assert_eq!(msgs.last().unwrap().role, "user");
    }

    #[test]
    fn the_system_prompt_explains_ooc() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let cast = vec![card(&conn, &ids[0]).unwrap().unwrap()];
        let lanes = build_prompt(&cast, &cast[0], "Kit", &[], &knobs(), String::new(), String::new(), &[]);
        assert!(lanes.system().contains("((double parentheses))"));
        assert!(lanes.system().contains("out of character"));
        assert!(system_prompt(&cast, &cast[0], "Kit", true).contains("((double parentheses))"));
    }

    #[test]
    fn slash_ooc_reaches_the_model_as_double_parentheses() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let s = create_session(&conn, &ids, Some(&Opener { character_id: ids[0].clone(), index: 0 }), "Kit").unwrap();
        append(&conn, &s.id, "pc", None, "/ooc hi").unwrap();
        let cast = cast_cards(&conn, &s.id).unwrap();
        let hist = messages(&conn, &s.id).unwrap();
        let msgs = history_messages(&cast, &cast[0], "Kit", &hist, &knobs(), 1000, &[]);
        assert_eq!(msgs.last().unwrap().content, "((hi))");
        // The stored line is untouched.
        assert_eq!(messages(&conn, &s.id).unwrap().last().unwrap().content, "/ooc hi");
        assert_eq!(model_text("/OOC  spaced  "), "((spaced))");
        assert_eq!(model_text("/oochi"), "/oochi");
        assert_eq!(model_text("/ooc   "), "/ooc   ");
        assert_eq!(model_text("((already))"), "((already))");
    }

    #[test]
    fn responder_rule() {
        let (conn, ids) = db_with(&[&card_json("Mara Vell"), &card_json("Bram: the Ferryman")]);
        let cast: Vec<CardView> = ids.iter().map(|i| card(&conn, i).unwrap().unwrap()).collect();
        assert_eq!(pick_responder(&cast, Some(&ids[1]), "", &[]).unwrap().name, "Bram: the Ferryman");
        assert_eq!(pick_responder(&cast, None, "Bram, row us over.", &[]).unwrap().name, "Bram: the Ferryman");
        assert_eq!(pick_responder(&cast, None, "what do you think, mara?", &[]).unwrap().name, "Mara Vell");
        assert_eq!(pick_responder(&cast, None, "Bram, read Mara's debt out.", &[]).unwrap().name, "Bram: the Ferryman", "the one spoken to, not the one owned");
        assert_eq!(pick_responder(&cast, None, "Mara's debt: Bram, read it out.", &[]).unwrap().name, "Bram: the Ferryman", "a possessive is no address");
        assert_eq!(pick_responder(&cast, None, "ask Mara about Bram", &[]).unwrap().name, "Mara Vell", "otherwise the earlier name");
        let hist = vec![ChatMessage {
            id: "m".into(), seq: 1, kind: "npc".into(), character_id: Some(ids[1].clone()),
            content: "x".into(), created_at: "t".into(), event_seq: None, edited: false, beat: None, test: false, turn: None,
        }];
        assert_eq!(pick_responder(&cast, None, "and then?", &hist).unwrap().name, "Bram: the Ferryman");
        assert_eq!(pick_responder(&cast, None, "and then?", &[]).unwrap().name, "Mara Vell");
    }

    #[test]
    fn long_examples_are_trimmed_first() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let mut c = card(&conn, &ids[0]).unwrap().unwrap();
        c.mes_example = "x".repeat(20_000);
        let lanes = build_prompt(&[c.clone()], &c, "Kit", &[], &knobs(), String::new(), String::new(), &[]);
        assert!(!lanes.system().contains("examples"));
        assert!(lanes.state.is_empty() && lanes.lore.is_empty());
    }

    #[test]
    fn lanes_assemble_in_order_and_skip_empty_ones() {
        let lanes = PromptLanes {
            frame: "F".into(),
            voice: "\n\nV".into(),
            state: "\n\nS".into(),
            lore: String::new(),
            history: vec![],
            history_from: 0,
            lean: false,
        };
        assert_eq!(lanes.system(), "F\n\nV\n\nS");
    }

    #[test]
    fn lean_lanes_put_the_steady_ones_first_and_the_state_last() {
        let lanes = PromptLanes {
            frame: "F".into(),
            voice: "\n\nV".into(),
            state: "\n\nS".into(),
            lore: "\n\nL".into(),
            history: vec![],
            history_from: 0,
            lean: true,
        };
        assert_eq!(lanes.system(), "F\n\nV\n\nL\n\nS");
        assert_eq!(PromptLanes { lean: false, ..lanes }.system(), "F\n\nV\n\nS\n\nL", "the plain order is unchanged");
    }

    #[test]
    fn messages_carry_an_empty_event_pointer_until_the_engine_writes_one() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let s = create_session(&conn, &ids, Some(&Opener { character_id: ids[0].clone(), index: 0 }), "Kit").unwrap();
        assert_eq!(s.messages[0].event_seq, None);
        conn.execute("UPDATE chat_message SET event_seq = 7", []).unwrap();
        assert_eq!(messages(&conn, &s.id).unwrap()[0].event_seq, Some(7));
    }

    #[test]
    fn kept_reasoning_never_reaches_the_prompt() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let s = create_session(&conn, &ids, Some(&Opener { character_id: ids[0].clone(), index: 0 }), "Kit").unwrap();
        let m = append(&conn, &s.id, "npc", Some(&ids[0]), "The lamp gutters.").unwrap();
        let done = crate::llm::Completion {
            text: m.content.clone(),
            reasoning: Some("SENTINEL-REASONING".into()),
            reasoning_source: Some("channel"),
            voice: crate::llm::ServedBy { served_model: Some("served-z".into()), model_source: "response", wire: "openai", ..Default::default() },
            ..Default::default()
        };
        let row = crate::replies::Row { surface: "session", owner_id: &s.id, table: "chat_message", id: &m.id, step: "replying", lane: "chat" };
        crate::replies::record(&conn, row, &done).unwrap();
        append(&conn, &s.id, "pc", None, "And then?").unwrap();
        let view = get_session(&conn, &s.id).unwrap();
        assert_eq!(view.voices[&m.id].model.as_deref(), Some("served-z"));
        let cast = cast_cards(&conn, &s.id).unwrap();
        let history = messages(&conn, &s.id).unwrap();
        let lanes = crate::play::lanes_for(&crate::play::Bare(&[]), &conn, &s.id, "Kit", &cast, &history, &cast[0], String::new(), &Default::default());
        let all = format!("{}{}", lanes.system(), lanes.history.iter().map(|h| h.content.as_str()).collect::<Vec<_>>().join("\n"));
        assert!(all.contains("The lamp gutters."));
        assert!(!all.contains("SENTINEL-REASONING"));
    }

    #[test]
    fn reply_cleanup() {
        assert_eq!(clean_reply("Mara: Hello.", "Mara", "Kit"), "Hello.");
        assert_eq!(clean_reply("Hello.\nKit: I answer for you", "Mara", "Kit"), "Hello.");
    }

    #[test]
    fn delete_session_removes_everything() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let s = create_session(&conn, &ids, Some(&Opener { character_id: ids[0].clone(), index: 0 }), "Kit").unwrap();
        delete_session(&conn, &[], &s.id).unwrap();
        assert!(get_session(&conn, &s.id).is_err());
        assert!(list_sessions(&conn).unwrap().is_empty());
    }

    #[test]
    fn trash_hides_a_session_until_it_is_restored_and_a_bulk_delete_keeps_starred_ones() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let a = create_session(&conn, &ids, None, "Kit").unwrap().id;
        let b = create_session(&conn, &ids, None, "Kit").unwrap().id;
        set_starred(&conn, std::slice::from_ref(&b), true).unwrap();
        let both = vec![a.clone(), b.clone()];
        assert_eq!(trash_sessions(&conn, &both, false).unwrap(), Trashed { moved: 1, kept_starred: 1 });
        let listed: Vec<String> = list_sessions(&conn).unwrap().into_iter().map(|s| s.id).collect();
        assert_eq!(listed, vec![b.clone()], "the trashed one leaves the list, the starred one stays");
        assert!(list_sessions(&conn).unwrap()[0].starred);
        let trash = list_trash(&conn).unwrap();
        assert_eq!((trash.len(), trash[0].id.as_str(), trash[0].deleted_at.is_some()), (1, a.as_str(), true));
        assert!(get_session(&conn, &a).is_ok(), "nothing is deleted");
        assert_eq!(restore_sessions(&conn, std::slice::from_ref(&a)).unwrap(), 1);
        assert_eq!(list_sessions(&conn).unwrap().len(), 2);
        // Deleting one starred session on purpose moves it.
        assert_eq!(trash_sessions(&conn, std::slice::from_ref(&b), true).unwrap(), Trashed { moved: 1, kept_starred: 0 });
    }

    #[test]
    fn the_auto_empty_takes_only_unstarred_sessions_past_their_days() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let old = create_session(&conn, &ids, None, "Kit").unwrap().id;
        let kept = create_session(&conn, &ids, None, "Kit").unwrap().id;
        let fresh = create_session(&conn, &ids, None, "Kit").unwrap().id;
        set_starred(&conn, std::slice::from_ref(&kept), true).unwrap();
        trash_sessions(&conn, &[old.clone(), kept.clone(), fresh.clone()], true).unwrap();
        let long_ago = (chrono::Utc::now() - chrono::Duration::days(TRASH_DAYS + 1)).to_rfc3339();
        conn.execute("UPDATE chat_session SET deleted_at = ?1 WHERE id IN (?2, ?3)", params![long_ago, old, kept]).unwrap();
        assert_eq!(trash_due(&conn, TRASH_DAYS).unwrap(), vec![old]);
    }

    #[test]
    fn a_branch_plays_by_the_settings_its_parent_ended_with() {
        use crate::registry::{self, Ctx, Scope};
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let (sid, _) = scene(&conn, &ids);
        let ds = registry::all_defs(&[]);
        let rolls = registry::find(&ds, "play.rolls").unwrap();
        registry::set(&conn, rolls, Scope::Session, &sid, Some("off"), "session").unwrap();
        registry::set_bundle(&conn, &sid, Some("grounded")).unwrap();
        let b = crate::branch::branch_session(&conn, &[], &sid, None).unwrap();
        let ctx = Ctx::of_session(&conn, &b.to);
        assert_eq!(ctx.bundle.as_deref(), Some("grounded"));
        let r = registry::resolve(&conn, rolls, &ctx);
        assert_eq!((r.value.as_str(), r.source.as_str()), ("off", "session"));
        registry::set(&conn, rolls, Scope::Session, &b.to, Some("on"), "session").unwrap();
        assert_eq!(registry::resolve(&conn, rolls, &Ctx::of_session(&conn, &sid)).value, "off", "the parent is untouched");
    }

    #[test]
    fn deleting_for_good_takes_the_rows_without_a_foreign_key_too() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let (sid, mids) = scene(&conn, &ids);
        edit_message(&conn, &mids[2], "Changed.").unwrap();
        let row = crate::replies::Row { surface: "session", owner_id: &sid, table: "chat_message", id: &mids[2], step: "replying", lane: "chat" };
        let done = crate::llm::Completion { text: "She nods.".into(), reasoning: Some("kept reasoning".into()), ..Default::default() };
        crate::replies::record(&conn, row, &done).unwrap();
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM model_reply"), 1);
        conn.execute("INSERT INTO world_binding (session_id, world_id, version_seq, bound_at) VALUES (?1, 'w', 1, 'now')", params![sid]).unwrap();
        let cost = delete_cost(&conn, std::slice::from_ref(&sid)).unwrap();
        assert_eq!((cost.sessions, cost.lines), (1, 5));
        delete_session(&conn, &[], &sid).unwrap();
        for t in ["chat_message_revision", "world_binding", "model_reply"] {
            assert_eq!(count(&conn, &format!("SELECT COUNT(*) FROM {t}")), 0, "{t} left behind");
        }
    }

    #[test]
    fn my_order_keeps_new_sessions_unplaced_and_rename_refuses_blank() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let a = create_session(&conn, &ids, None, "Kit").unwrap().id;
        let b = create_session(&conn, &ids, None, "Kit").unwrap().id;
        set_order(&conn, &[b.clone(), a.clone()]).unwrap();
        let c = create_session(&conn, &ids, None, "Kit").unwrap().id;
        let pos = |id: &str| list_sessions(&conn).unwrap().into_iter().find(|s| s.id == id).unwrap().position;
        assert_eq!((pos(&b), pos(&a), pos(&c)), (Some(0), Some(1), None));
        assert!(rename_session(&conn, &a, "  ").is_err());
        rename_session(&conn, &a, "The long night").unwrap();
        assert_eq!(get_session(&conn, &a).unwrap().title, "The long night");
    }

    /// A session with five lines (seqs 1..=5): greeting, pc, npc, pc, npc.
    /// Returns the session id and the five message ids in order.
    fn scene(conn: &Connection, ids: &[String]) -> (String, Vec<String>) {
        let s = create_session(conn, ids, Some(&Opener { character_id: ids[0].clone(), index: 0 }), "Kit").unwrap();
        let mut mids = vec![s.messages[0].id.clone()];
        mids.push(append(conn, &s.id, "pc", None, "Hello there.").unwrap().id);
        mids.push(append(conn, &s.id, "npc", Some(&ids[0]), "Come in, then.").unwrap().id);
        mids.push(append(conn, &s.id, "pc", None, "I'd rather not.").unwrap().id);
        mids.push(append(conn, &s.id, "npc", Some(&ids[0]), "The door shuts.").unwrap().id);
        (s.id, mids)
    }

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn rewind_hides_later_lines_but_keeps_the_rows() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let (sid, mids) = scene(&conn, &ids);
        assert_eq!(rewind_to(&conn, &sid, &mids[2]).unwrap(), 2);
        let shown: Vec<String> = messages(&conn, &sid).unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(shown, mids[..3].to_vec());
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM chat_message"), 5);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM chat_message WHERE hidden_at IS NOT NULL"), 2);
        // Rewinding to the same line again hides nothing more.
        assert_eq!(rewind_to(&conn, &sid, &mids[2]).unwrap(), 0);
        // A line outside the session, or one already hidden, is refused.
        assert!(rewind_to(&conn, &sid, "no-such-line").is_err());
        assert!(rewind_to(&conn, &sid, &mids[4]).is_err());
    }

    #[test]
    fn hidden_lines_stay_out_of_the_prompt_and_the_listings() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let (sid, mids) = scene(&conn, &ids);
        rewind_to(&conn, &sid, &mids[1]).unwrap();
        let cast = cast_cards(&conn, &sid).unwrap();
        let hist = messages(&conn, &sid).unwrap();
        let lanes = build_prompt(&cast, &cast[0], "Kit", &hist, &knobs(), String::new(), String::new(), &[]);
        let prompt: String = lanes.history.iter().map(|m| m.content.as_str()).collect();
        assert!(prompt.contains("Hello there."));
        for gone in ["Come in, then.", "I'd rather not.", "The door shuts."] {
            assert!(!prompt.contains(gone), "{gone} is in the prompt");
        }
        assert_eq!(get_session(&conn, &sid).unwrap().messages.len(), 2);
        let summary = list_sessions(&conn).unwrap().remove(0);
        assert_eq!(summary.message_count, 2);
        assert_eq!(summary.last_line, "Hello there.");
        assert_eq!(summary.last_kind.as_deref(), Some("pc"));
    }

    #[test]
    fn a_new_line_after_rewind_gets_a_seq_above_every_hidden_row() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let (sid, mids) = scene(&conn, &ids);
        rewind_to(&conn, &sid, &mids[1]).unwrap();
        let fresh = append(&conn, &sid, "pc", None, "Actually, yes.").unwrap();
        assert_eq!(fresh.seq, 6);
        let seqs: Vec<i64> = messages(&conn, &sid).unwrap().iter().map(|m| m.seq).collect();
        assert_eq!(seqs, vec![1, 2, 6]);
        assert_eq!(count(&conn, "SELECT COUNT(DISTINCT seq) FROM chat_message"), 6);
    }

    #[test]
    fn edit_keeps_the_old_text_and_marks_only_that_line() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let (sid, mids) = scene(&conn, &ids);
        edit_message(&conn, &mids[1], "  Hello, Mara.  ").unwrap();
        let view = get_session(&conn, &sid).unwrap();
        let line = view.messages.iter().find(|m| m.id == mids[1]).unwrap();
        assert_eq!(line.content, "Hello, Mara.");
        assert!(line.edited);
        assert!(view.messages.iter().filter(|m| m.id != mids[1]).all(|m| !m.edited));
        let old: String = conn
            .query_row("SELECT content FROM chat_message_revision WHERE message_id = ?1", params![mids[1]], |r| r.get(0))
            .unwrap();
        assert_eq!(old, "Hello there.");
        // The same text again stores nothing.
        edit_message(&conn, &mids[1], "Hello, Mara.").unwrap();
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM chat_message_revision"), 1);
    }

    #[test]
    fn retry_hides_the_old_reply_and_a_failed_retry_brings_it_back() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let (sid, mids) = scene(&conn, &ids);
        hide_message(&conn, &mids[4]).unwrap();
        assert_eq!(messages(&conn, &sid).unwrap().len(), 4);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM chat_message"), 5);
        unhide_message(&conn, &mids[4]).unwrap();
        let back = messages(&conn, &sid).unwrap();
        assert_eq!(back.last().unwrap().id, mids[4]);
        assert_eq!(back.len(), 5);
    }

    #[test]
    fn empty_edit_is_refused_and_leaves_the_line_alone() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let (sid, mids) = scene(&conn, &ids);
        assert!(edit_message(&conn, &mids[1], "   \n").is_err());
        let line = get_session(&conn, &sid).unwrap().messages.into_iter().find(|m| m.id == mids[1]).unwrap();
        assert_eq!(line.content, "Hello there.");
        assert!(!line.edited);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM chat_message_revision"), 0);
    }

    // ── in-session version switch (F3) ──

    /// Make a second version of `id`: a child row, active, with `id` superseded.
    fn second_version(conn: &Connection, id: &str, new_id: &str, name: &str) {
        conn.execute(
            "INSERT INTO character (id, name, creator, character_version, spec, card_json, source_format, source_name, source_bytes, source_sha256, portrait_mime, parent_id, status, created_at)
             SELECT ?2, ?3, creator, character_version, spec, card_json, source_format, source_name, source_bytes, source_sha256, portrait_mime, id, 'active', '9999' FROM character WHERE id = ?1",
            params![id, new_id, name],
        ).unwrap();
        conn.execute("UPDATE character SET status = 'superseded' WHERE id = ?1", params![id]).unwrap();
    }

    #[test]
    fn switching_a_cast_member_to_another_version_moves_only_the_member_row() {
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let mara = ids[0].clone();
        let s = create_session(&conn, std::slice::from_ref(&mara), None, "Kit").unwrap();
        let l1 = append(&conn, &s.id, "npc", Some(&mara), "Mara speaks.").unwrap();
        second_version(&conn, &mara, "mara2", "Mara");
        // Switch the cast member from mara to mara2.
        let v = chat_switch_member_version(&conn, &s.id, &mara, "mara2").unwrap();
        // The member row moved.
        let member: String = conn.query_row("SELECT character_id FROM chat_member WHERE session_id = ?1", params![s.id], |r| r.get(0)).unwrap();
        assert_eq!(member, "mara2");
        // The earlier line keeps its attribution to mara.
        let line = get_session(&conn, &s.id).unwrap().messages.into_iter().find(|m| m.id == l1.id).unwrap();
        assert_eq!(line.character_id.as_deref(), Some(mara.as_str()), "the earlier line keeps per-line attribution");
        // Subsequent lines voice the new version: the cast resolves mara2.
        let cast = cast_cards(&conn, &s.id).unwrap();
        assert_eq!(cast[0].id, "mara2");
        // The member switch does not rename the player.
        assert_eq!(v.user_name, "Kit");
        // A later line voices mara2.
        let l2 = append(&conn, &s.id, "npc", Some("mara2"), "Mara speaks again.").unwrap();
        let line2 = get_session(&conn, &s.id).unwrap().messages.into_iter().find(|m| m.id == l2.id).unwrap();
        assert_eq!(line2.character_id.as_deref(), Some("mara2"));
    }

    #[test]
    fn the_version_switch_refuses_cross_root_bad_status_and_collisions() {
        let (conn, ids) = db_with(&[&card_json("Mara"), &card_json("Bram")]);
        let (mara, bram) = (ids[0].clone(), ids[1].clone());
        let s = create_session(&conn, std::slice::from_ref(&mara), None, "Kit").unwrap();
        second_version(&conn, &mara, "mara2", "Mara");
        // Cross-root: Bram is a different character.
        assert!(chat_switch_member_version(&conn, &s.id, &mara, &bram).is_err(), "cross-root refused");
        // Pending target.
        conn.execute("UPDATE character SET status = 'pending' WHERE id = 'mara2'", []).unwrap();
        assert!(chat_switch_member_version(&conn, &s.id, &mara, "mara2").is_err(), "pending refused");
        conn.execute("UPDATE character SET status = 'active' WHERE id = 'mara2'", []).unwrap();
        // PK guard: mara2 already in the cast.
        conn.execute("INSERT INTO chat_member (session_id, character_id, position) VALUES (?1, ?2, 5)", params![s.id, "mara2"]).unwrap();
        assert!(chat_switch_member_version(&conn, &s.id, &mara, "mara2").is_err(), "already in the cast refused");
        conn.execute("DELETE FROM chat_member WHERE session_id = ?1 AND character_id = ?2", params![s.id, "mara2"]).unwrap();
        // A `from` that isn't in the cast.
        assert!(chat_switch_member_version(&conn, &s.id, &bram, "mara2").is_err(), "from not in cast refused");
        // The valid switch.
        chat_switch_member_version(&conn, &s.id, &mara, "mara2").unwrap();
        let member: String = conn.query_row("SELECT character_id FROM chat_member WHERE session_id = ?1", params![s.id], |r| r.get(0)).unwrap();
        assert_eq!(member, "mara2");
    }

    #[test]
    fn the_player_version_switch_updates_pc_id_only() {
        let (conn, ids) = db_with(&[&card_json("Mara"), &card_json("Bram")]);
        let (mara, bram) = (ids[0].clone(), ids[1].clone());
        let s = create_session(&conn, std::slice::from_ref(&mara), None, "Kit").unwrap();
        // Play as Bram: pc_id = bram, user_name = "Bram".
        set_player(&conn, &s.id, Some(&bram)).unwrap();
        // A second version of Bram with a DIFFERENT name, so a rename would show.
        second_version(&conn, &bram, "bram2", "Bram Jr");
        let v = chat_switch_player_version(&conn, &s.id, "bram2").unwrap();
        assert_eq!(v.pc.as_ref().map(|p| p.id.as_str()), Some("bram2"), "pc_id moved to the new version");
        assert_eq!(v.user_name, "Bram", "the version switch does not rename the player");
        // Refusals: cross-root, and no player character.
        assert!(chat_switch_player_version(&conn, &s.id, &mara).is_err(), "cross-root refused");
        let s2 = create_session(&conn, std::slice::from_ref(&mara), None, "Kit").unwrap();
        assert!(chat_switch_player_version(&conn, &s2.id, &bram).is_err(), "no player character refused");
    }
}
