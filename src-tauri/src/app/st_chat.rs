//! SillyTavern chat import: a `.jsonl` chat file becomes a Kyma session.
//!
//! Verbatim first, as with cards (SILLYTAVERN-CARDS): the file's bytes are
//! kept whole on the import row, and every line of it is accounted for in
//! `st_chat_line`, either as the message it became or as a parked line with
//! its JSON. Nothing in the file is dropped.
//!
//! What lands in the session's log, in the file's order:
//! - a user line (`is_user`) as the player's line (`pc`);
//! - a character line as that character's line (`npc`), mapped by name to a
//!   roster character the person picks (a name match is offered first);
//! - a narrator line (`/sys`, `extra.type = narrator`) as narration (`scene`).
//!
//! What is parked (kept on `st_chat_line`, not in the log): lines hidden from
//! the prompt in ST (`is_system` on a user or character line), `/comment`
//! lines, ST's own help and welcome lines, and empty lines. Each line's other
//! swipes are parked with it; the swipe ST was showing is the one that lands.
//! A character line's model and reasoning go where Kyma keeps a reply's voice
//! (`replies::record`, source `imported`), so they show and never reach a
//! prompt.
//!
//! The header line's `chat_metadata` (Author's Note, the chat's lorebook name,
//! the branch it came from) is kept and reported; Kyma has no home for it yet.
//!
//! Format grounded in SillyTavern's release branch, read 10-28:
//! `src/endpoints/chats.js` (header `{user_name, character_name,
//! create_date, chat_metadata}`), `public/scripts/system-messages.js`
//! (`narrator`, `comment`) and `utils.js parseTimestamp` (the date shapes).

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::chat;

/// Chats run long; a year of play is a few MB.
pub const MAX_CHAT_BYTES: u64 = 64 * 1024 * 1024;

/// library.db: the imported file and where each of its lines went.
pub const SCHEMA_ST_CHAT: &str = r#"
CREATE TABLE IF NOT EXISTS st_chat_import (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES chat_session(id) ON DELETE CASCADE,
    source_name TEXT NOT NULL,
    source_sha256 TEXT NOT NULL,
    source_bytes BLOB NOT NULL,
    header_json TEXT NOT NULL,
    speakers_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    -- How far the canon read has come (a chat_message seq; 0 = not started).
    canon_seq INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS st_chat_import_sha ON st_chat_import(source_sha256);
CREATE TABLE IF NOT EXISTS st_chat_line (
    import_id TEXT NOT NULL REFERENCES st_chat_import(id) ON DELETE CASCADE,
    line INTEGER NOT NULL,
    landed TEXT NOT NULL,
    message_id TEXT,
    other_swipes INTEGER NOT NULL DEFAULT 0,
    line_json TEXT NOT NULL,
    PRIMARY KEY (import_id, line)
);
"#;

/// What a line of the file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    User,
    Character,
    Narrator,
    /// Hidden from the prompt in ST (`/hide`).
    Hidden,
    Comment,
    /// ST's own help, welcome and other interface lines.
    System,
    Empty,
}

impl LineKind {
    pub fn lands(self) -> bool {
        matches!(self, LineKind::User | LineKind::Character | LineKind::Narrator)
    }
    fn label(self) -> &'static str {
        match self {
            LineKind::User => "user",
            LineKind::Character => "character",
            LineKind::Narrator => "narrator",
            LineKind::Hidden => "parked_hidden",
            LineKind::Comment => "parked_comment",
            LineKind::System => "parked_system",
            LineKind::Empty => "parked_empty",
        }
    }
}

/// One message line of the file.
#[derive(Debug, Clone)]
pub struct StLine {
    /// Line number in the file, from 1 (the header is line 1 when present).
    pub line: usize,
    pub kind: LineKind,
    pub name: String,
    pub text: String,
    /// The time ST stamped, as RFC 3339, when it could be read.
    pub at: Option<String>,
    /// The swipes ST was not showing.
    pub other_swipes: usize,
    pub model: Option<String>,
    pub reasoning: Option<String>,
    pub raw: Value,
}

#[derive(Debug, Clone)]
pub struct StChat {
    pub header: Value,
    pub lines: Vec<StLine>,
    pub sha256: String,
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn truthy(v: &Value, k: &str) -> bool {
    match v.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().is_some_and(|n| n != 0),
        Some(Value::String(s)) => s == "true",
        _ => false,
    }
}

/// Read a timestamp the way ST's `parseTimestamp` does: Unix milliseconds,
/// ISO 8601, `June 19, 2023 2:20pm`, or ST's humanized `2024-07-12@01h31m37s`
/// (with or without milliseconds and spaces). Returns RFC 3339 in UTC.
pub fn parse_time(v: &Value) -> Option<String> {
    let ms = match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok(),
        _ => None,
    };
    if let Some(ms) = ms {
        return DateTime::<Utc>::from_timestamp_millis(ms).map(|t| t.to_rfc3339());
    }
    let s = v.as_str()?.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.with_timezone(&Utc).to_rfc3339());
    }
    for f in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M:%S"] {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, f) {
            return Some(t.and_utc().to_rfc3339());
        }
    }
    if let Ok(t) = NaiveDateTime::parse_from_str(&s.to_lowercase(), "%B %d, %Y %I:%M%P") {
        return Some(t.and_utc().to_rfc3339());
    }
    humanized(s)
}

/// `2024-07-12@01h31m37s123ms`, `2024-7-12@01h31m37s`, `2024-6-5 @14h 56m 50s 682ms`.
fn humanized(s: &str) -> Option<String> {
    let (date, time) = s.split_once('@')?;
    let mut d = date.trim().split('-').map(|p| p.parse::<i32>().ok());
    let (y, mo, da) = (d.next()??, d.next()??, d.next()??);
    let nums: Vec<u32> = time
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .filter_map(|p| p.parse().ok())
        .collect();
    if nums.len() < 3 {
        return None;
    }
    let ms = nums.get(3).copied().unwrap_or(0);
    let t = NaiveDate::from_ymd_opt(y, mo as u32, da as u32)?.and_hms_milli_opt(nums[0], nums[1], nums[2], ms)?;
    Some(t.and_utc().to_rfc3339())
}

/// Is this first line the chat's header (no `mes`, and the header's keys)?
fn is_header(v: &Value) -> bool {
    v.get("mes").is_none() && (v.get("chat_metadata").is_some() || v.get("user_name").is_some() || v.get("character_name").is_some())
}

fn kind_of(v: &Value, text: &str) -> LineKind {
    let extra_type = v.pointer("/extra/type").and_then(Value::as_str).unwrap_or("");
    match extra_type {
        "narrator" => return LineKind::Narrator,
        "comment" => return LineKind::Comment,
        "" => {}
        // assistant_note, help, welcome and the rest are ST talking to the user.
        _ if truthy(v, "is_system") => return LineKind::System,
        _ => {}
    }
    if text.trim().is_empty() {
        LineKind::Empty
    } else if truthy(v, "is_system") {
        LineKind::Hidden
    } else if truthy(v, "is_user") {
        LineKind::User
    } else {
        LineKind::Character
    }
}

fn opt(s: String) -> Option<String> {
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Parse a chat file. Blank lines are skipped; a line that isn't JSON fails
/// the parse with its number, since a half-read chat would land out of order.
pub fn parse(bytes: &[u8]) -> Result<StChat, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "The chat file isn't UTF-8 text.".to_string())?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut header = Value::Null;
    let mut lines = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        if raw.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(raw).map_err(|e| format!("Line {n} isn't JSON ({e}). Is this a SillyTavern .jsonl chat?"))?;
        if !v.is_object() {
            return Err(format!("Line {n} isn't a JSON object."));
        }
        if header.is_null() && lines.is_empty() && is_header(&v) {
            header = v;
            continue;
        }
        if v.get("mes").is_none() {
            return Err(format!("Line {n} has no message text (`mes`). Is this a SillyTavern .jsonl chat?"));
        }
        let mes = str_of(&v, "mes");
        let swipes = v.get("swipes").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
        let kind = kind_of(&v, &mes);
        lines.push(StLine {
            line: n,
            kind,
            name: str_of(&v, "name").trim().to_string(),
            text: mes,
            at: v.get("send_date").and_then(parse_time),
            other_swipes: swipes.saturating_sub(1),
            model: opt(v.pointer("/extra/model").and_then(Value::as_str).unwrap_or("").to_string()),
            reasoning: opt(v.pointer("/extra/reasoning").and_then(Value::as_str).unwrap_or("").to_string()),
            raw: v,
        });
    }
    if lines.is_empty() {
        return Err("The chat file has no messages in it.".into());
    }
    let mut h = Sha256::new();
    h.update(bytes);
    Ok(StChat { header, lines, sha256: h.finalize().iter().map(|b| format!("{b:02x}")).collect() })
}

// ───────────────────────── preview ─────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Speaker {
    pub name: String,
    pub is_user: bool,
    /// Lines of theirs that will land in the log.
    pub lines: usize,
    /// The roster character with this name, if there is one.
    pub suggested: Option<String>,
    /// The character file ST had for them (`original_avatar`), a hint in group chats.
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Counts {
    pub user: usize,
    pub character: usize,
    pub narrator: usize,
    pub hidden: usize,
    pub comment: usize,
    pub system: usize,
    pub empty: usize,
    /// Swipes ST wasn't showing, over all lines.
    pub other_swipes: usize,
    /// Lines with the model's reasoning kept.
    pub reasoning: usize,
    /// Lines whose time couldn't be read.
    pub undated: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Preview {
    pub source_name: String,
    pub sha256: String,
    pub user_name: Option<String>,
    pub character_name: Option<String>,
    pub first_at: Option<String>,
    pub last_at: Option<String>,
    pub counts: Counts,
    pub speakers: Vec<Speaker>,
    /// More than one character speaks: likely a group chat.
    pub group: bool,
    pub author_note: Option<String>,
    /// The lorebook ST had bound to this chat (a name; its entries aren't in the file).
    pub chat_lorebook: Option<String>,
    /// The chat this one branched from in ST.
    pub branch_of: Option<String>,
    /// The session this same file already became, if it was imported before.
    pub already: Option<String>,
    /// Plain notes on what won't come across as it was.
    pub notes: Vec<String>,
}

fn meta_str(header: &Value, k: &str) -> Option<String> {
    opt(header.pointer(&format!("/chat_metadata/{k}")).and_then(Value::as_str).unwrap_or("").to_string())
}

/// Speakers in order of first appearance, with a roster match by name.
fn speakers(chat: &StChat, roster: &[(String, String)]) -> Vec<Speaker> {
    let mut out: Vec<Speaker> = Vec::new();
    for l in chat.lines.iter().filter(|l| l.kind == LineKind::User || l.kind == LineKind::Character) {
        let is_user = l.kind == LineKind::User;
        let name = if l.name.is_empty() { if is_user { "You".to_string() } else { "(unnamed)".to_string() } } else { l.name.clone() };
        if let Some(s) = out.iter_mut().find(|s| s.name == name && s.is_user == is_user) {
            s.lines += 1;
            continue;
        }
        let suggested = if is_user {
            None
        } else {
            roster.iter().find(|(_, n)| n.trim().eq_ignore_ascii_case(&name)).map(|(id, _)| id.clone())
        };
        out.push(Speaker {
            name,
            is_user,
            lines: 1,
            suggested,
            avatar: opt(str_of(&l.raw, "original_avatar")),
        });
    }
    out
}

pub fn preview(conn: &Connection, source_name: &str, chat: &StChat) -> Result<Preview, String> {
    let roster: Vec<(String, String)> = crate::library::list_cards(conn)?.into_iter().map(|c| (c.id, c.name)).collect();
    let mut c = Counts::default();
    for l in &chat.lines {
        match l.kind {
            LineKind::User => c.user += 1,
            LineKind::Character => c.character += 1,
            LineKind::Narrator => c.narrator += 1,
            LineKind::Hidden => c.hidden += 1,
            LineKind::Comment => c.comment += 1,
            LineKind::System => c.system += 1,
            LineKind::Empty => c.empty += 1,
        }
        c.other_swipes += l.other_swipes;
        c.reasoning += l.reasoning.is_some() as usize;
        c.undated += l.at.is_none() as usize;
    }
    let speakers = speakers(chat, &roster);
    let group = speakers.iter().filter(|s| !s.is_user).count() > 1;
    let author_note = meta_str(&chat.header, "note_prompt");
    let chat_lorebook = meta_str(&chat.header, "world_info");
    let branch_of = meta_str(&chat.header, "main_chat");
    let dated: Vec<&String> = chat.lines.iter().filter_map(|l| l.at.as_ref()).collect();
    let mut notes = Vec::new();
    if c.other_swipes > 0 {
        notes.push(format!("{} other swipes are kept with their lines; the one ST was showing goes in the log.", c.other_swipes));
    }
    if c.hidden + c.comment + c.system > 0 {
        notes.push(format!(
            "{} hidden, {} comment and {} ST system lines are kept with the import, not in the log.",
            c.hidden, c.comment, c.system
        ));
    }
    if author_note.is_some() {
        notes.push("The chat has an Author's Note. Kyma keeps it with the import but has no Author's Note yet.".into());
    }
    if let Some(w) = &chat_lorebook {
        notes.push(format!("ST bound the lorebook \"{w}\" to this chat. Its entries aren't in the file; link it to the character in ST and re-export the card to bring them."));
    }
    if speakers.iter().any(|s| !s.is_user && s.suggested.is_none()) {
        notes.push("Some speakers have no character with their name in the roster. Import their card first, or pick who they are.".into());
    }
    let already = conn
        .query_row("SELECT session_id FROM st_chat_import WHERE source_sha256 = ?1 LIMIT 1", params![chat.sha256], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(Preview {
        source_name: source_name.to_string(),
        sha256: chat.sha256.clone(),
        user_name: opt(str_of(&chat.header, "user_name")).filter(|n| n != "unused"),
        character_name: opt(str_of(&chat.header, "character_name")).filter(|n| n != "unused"),
        first_at: dated.iter().min().map(|s| s.to_string()),
        last_at: dated.iter().max().map(|s| s.to_string()),
        counts: c,
        speakers,
        group,
        author_note,
        chat_lorebook,
        branch_of,
        already,
        notes,
    })
}

// ───────────────────────── import ─────────────────────────

/// Who a speaker of the file becomes: a roster character's id, `you` (the
/// player's line) or `narrator`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeakerMap {
    pub name: String,
    #[serde(default)]
    pub is_user: bool,
    pub to: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Imported {
    pub session_id: String,
    pub landed: usize,
    pub parked: usize,
}

fn target<'a>(maps: &'a [SpeakerMap], l: &StLine) -> Option<&'a str> {
    let is_user = l.kind == LineKind::User;
    let name = if l.name.is_empty() { if is_user { "You" } else { "(unnamed)" } } else { l.name.as_str() };
    maps.iter().find(|m| m.name == name && m.is_user == is_user).map(|m| m.to.as_str())
}

/// Make the session. `play_as` is the roster character the player plays, if
/// any; lines mapped to them land as the player's. A user speaker with no
/// mapping is the player; a character speaker with none fails the import,
/// naming them.
pub fn import(
    conn: &Connection,
    source_name: &str,
    bytes: &[u8],
    chat: &StChat,
    maps: &[SpeakerMap],
    play_as: Option<&str>,
    user_name: &str,
) -> Result<Imported, String> {
    let mut unmapped: Vec<String> = Vec::new();
    let mut cast: Vec<String> = Vec::new();
    for l in chat.lines.iter().filter(|l| l.kind == LineKind::Character) {
        match target(maps, l) {
            None => {
                if !unmapped.contains(&l.name) {
                    unmapped.push(l.name.clone());
                }
            }
            Some("you") | Some("narrator") => {}
            Some(id) if Some(id) == play_as => {}
            Some(id) => {
                if !cast.iter().any(|c| c == id) {
                    cast.push(id.to_string());
                }
            }
        }
    }
    if !unmapped.is_empty() {
        return Err(format!("Pick who {} is before importing.", unmapped.join(", ")));
    }
    if cast.is_empty() {
        return Err("Pick a roster character for at least one speaker: a session needs someone in its cast.".into());
    }
    let user_name = match user_name.trim() {
        "" => opt(str_of(&chat.header, "user_name")).filter(|n| n != "unused").unwrap_or_default(),
        n => n.to_string(),
    };
    conn.execute_batch("SAVEPOINT st_chat_import").map_err(|e| e.to_string())?;
    let out = (|| {
        let session = chat::create_session(conn, &cast, None, &user_name)?;
        if play_as.is_some() {
            chat::set_player(conn, &session.id, play_as)?;
        }
        let import_id = uuid::Uuid::new_v4().to_string();
        let at = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO st_chat_import (id, session_id, source_name, source_sha256, source_bytes, header_json, speakers_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                import_id,
                session.id,
                source_name,
                chat.sha256,
                bytes,
                chat.header.to_string(),
                serde_json::to_string(maps).map_err(|e| e.to_string())?,
                at
            ],
        )
        .map_err(|e| e.to_string())?;
        let (mut landed, mut parked) = (0, 0);
        for l in &chat.lines {
            let lands = l.kind.lands();
            let message_id = if lands {
                let (kind, who) = match (l.kind, target(maps, l)) {
                    (LineKind::Narrator, _) | (_, Some("narrator")) => ("scene", None),
                    (LineKind::User, _) | (_, Some("you")) => ("pc", None),
                    (_, Some(id)) if Some(id) == play_as => ("pc", None),
                    (_, Some(id)) => ("npc", Some(id)),
                    (_, None) => ("pc", None),
                };
                let m = chat::append(conn, &session.id, kind, who, &l.text)?;
                if let Some(t) = &l.at {
                    conn.execute("UPDATE chat_message SET created_at = ?2 WHERE id = ?1", params![m.id, t]).map_err(|e| e.to_string())?;
                }
                if kind == "npc" && (l.model.is_some() || l.reasoning.is_some()) {
                    record_voice(conn, &session.id, &m.id, l)?;
                }
                landed += 1;
                Some(m.id)
            } else {
                parked += 1;
                None
            };
            conn.execute(
                "INSERT INTO st_chat_line (import_id, line, landed, message_id, other_swipes, line_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![import_id, l.line as i64, l.kind.label(), message_id, l.other_swipes as i64, l.raw.to_string()],
            )
            .map_err(|e| e.to_string())?;
        }
        // Play's own canon pass starts after the imported lines; reading them
        // for canon is its own step (`scan_status`, the scan command).
        let newest: i64 = conn
            .query_row("SELECT COALESCE(MAX(seq), 0) FROM chat_message WHERE session_id = ?1", params![session.id], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        crate::canon::set_last_seq(conn, &session.id, newest)?;
        // The session started when the ST chat did; it sorts as just touched.
        let started = parse_time(chat.header.get("create_date").unwrap_or(&Value::Null))
            .or_else(|| chat.lines.iter().filter_map(|l| l.at.clone()).min());
        if let Some(t) = started {
            conn.execute("UPDATE chat_session SET created_at = ?2 WHERE id = ?1", params![session.id, t]).map_err(|e| e.to_string())?;
        }
        conn.execute("UPDATE chat_session SET updated_at = ?2 WHERE id = ?1", params![session.id, at]).map_err(|e| e.to_string())?;
        Ok(Imported { session_id: session.id, landed, parked })
    })();
    let end = if out.is_ok() { "RELEASE st_chat_import" } else { "ROLLBACK TO st_chat_import; RELEASE st_chat_import" };
    conn.execute_batch(end).map_err(|e| e.to_string())?;
    out
}

/// How far reading an imported chat for canon has come.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ScanStatus {
    pub session_id: String,
    /// The seq the canon read has reached (0: not started).
    pub canon_seq: i64,
    /// Imported lines read so far, and in all.
    pub read: usize,
    pub total: usize,
}

/// `None` when the session wasn't imported from SillyTavern.
pub fn scan_status(conn: &Connection, session_id: &str) -> Result<Option<ScanStatus>, String> {
    let row: Option<i64> = conn
        .query_row("SELECT canon_seq FROM st_chat_import WHERE session_id = ?1", params![session_id], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    let Some(canon_seq) = row else { return Ok(None) };
    let ids: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT l.message_id FROM st_chat_line l JOIN st_chat_import i ON i.id = l.import_id WHERE i.session_id = ?1 AND l.message_id IS NOT NULL")
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![session_id], |r| r.get(0)).map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?
    };
    let log = chat::story(conn, session_id)?;
    let imported: Vec<&chat::ChatMessage> = log.iter().filter(|m| ids.contains(&m.id)).collect();
    Ok(Some(ScanStatus {
        session_id: session_id.to_string(),
        canon_seq,
        read: imported.iter().filter(|m| m.seq <= canon_seq).count(),
        total: imported.len(),
    }))
}

/// The last imported line's seq: the canon read stops there.
pub fn last_imported_seq(conn: &Connection, session_id: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT COALESCE(MAX(m.seq), 0) FROM st_chat_line l JOIN st_chat_import i ON i.id = l.import_id
         JOIN chat_message m ON m.id = l.message_id WHERE i.session_id = ?1",
        params![session_id],
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}

pub fn set_canon_seq(conn: &Connection, session_id: &str, seq: i64) -> Result<(), String> {
    conn.execute("UPDATE st_chat_import SET canon_seq = MAX(canon_seq, ?2) WHERE session_id = ?1", params![session_id, seq])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// A character line's model and reasoning, kept as its reply's voice.
fn record_voice(conn: &Connection, session_id: &str, message_id: &str, l: &StLine) -> Result<(), String> {
    let when = |k: &str| l.raw.get(k).and_then(parse_time).or_else(|| l.at.clone()).unwrap_or_default();
    let done = crate::llm::Completion {
        text: l.text.clone(),
        reasoning: l.reasoning.clone(),
        reasoning_source: l.reasoning.as_ref().map(|_| "imported"),
        voice: crate::llm::ServedBy {
            served_model: l.model.clone(),
            requested_model: l.model.clone().unwrap_or_default(),
            model_source: "imported",
            wire: "imported",
            sent_at: when("gen_started"),
            ended_at: when("gen_finished"),
            ..Default::default()
        },
        ..Default::default()
    };
    let row = crate::replies::Row { surface: "session", owner_id: session_id, table: "chat_message", id: message_id, step: "imported", lane: "chat" };
    crate::replies::record(conn, row, &done).map(|_| ())
}

/// Read a chat file under the cap.
pub fn read_file(path: &std::path::Path) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let file = std::fs::File::open(path).map_err(|e| format!("Can't open the chat file ({e})."))?;
    let mut bytes = Vec::new();
    file.take(MAX_CHAT_BYTES + 1).read_to_end(&mut bytes).map_err(|e| format!("Can't read the chat file ({e})."))?;
    if bytes.len() as u64 > MAX_CHAT_BYTES {
        return Err(format!("The chat file is larger than {} MB.", MAX_CHAT_BYTES / (1024 * 1024)));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn card(name: &str) -> String {
        json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": name, "description": "d", "first_mes": "Hello."}}).to_string()
    }

    fn db_with(names: &[&str]) -> (Connection, Vec<String>) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let parsed = names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let j = card(n);
                crate::library::parse_card(j.clone(), "json", format!("c{i}.json"), j.into_bytes(), None).unwrap()
            })
            .collect();
        let res = crate::library::import_parsed(&conn, parsed, None).unwrap();
        (conn, res.added.into_iter().map(|r| r.id).collect())
    }

    /// A chat in ST's shape: header, greeting with swipes, user, hidden,
    /// narrator, comment, a reply with reasoning, an empty line.
    fn sample() -> String {
        [
            json!({"user_name": "Kit", "character_name": "Mara", "create_date": "2024-07-12@01h31m37s",
                   "chat_metadata": {"note_prompt": "Keep it rainy.", "world_info": "Harbor", "main_chat": "Mara - 2024-07-01@10h00m00s"}}),
            json!({"name": "Mara", "is_user": false, "is_system": false, "send_date": "June 19, 2023 2:20pm",
                   "mes": "The lamp gutters.", "swipe_id": 1, "swipes": ["A first try.", "The lamp gutters."], "original_avatar": "Mara.png", "extra": {}}),
            json!({"name": "Kit", "is_user": true, "is_system": false, "send_date": "2024-07-12T01:32:00.000Z", "mes": "I step inside.", "extra": {}}),
            json!({"name": "Kit", "is_user": true, "is_system": true, "send_date": 1720747980000_i64, "mes": "OOC: brb", "extra": {}}),
            json!({"name": "System", "is_user": false, "is_system": true, "send_date": "2024-6-5 @14h 56m 50s 682ms", "mes": "Thunder rolls.", "extra": {"type": "narrator"}}),
            json!({"name": "System", "is_user": false, "is_system": true, "mes": "note to self", "extra": {"type": "comment"}}),
            json!({"name": "Mara", "is_user": false, "is_system": false, "send_date": "2024-07-12@01h33m00s",
                   "mes": "Shut the door.", "gen_started": "2024-07-12T01:32:50.000Z", "gen_finished": "2024-07-12T01:33:00.000Z",
                   "extra": {"model": "qwen3-8b", "reasoning": "SENTINEL-REASONING"}}),
            json!({"name": "Mara", "is_user": false, "is_system": false, "mes": "", "extra": {}}),
        ]
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
    }

    #[test]
    fn reads_every_date_shape_st_writes() {
        assert_eq!(parse_time(&json!("June 19, 2023 2:20pm")).as_deref(), Some("2023-06-19T14:20:00+00:00"));
        assert_eq!(parse_time(&json!("2024-07-12@01h31m37s")).as_deref(), Some("2024-07-12T01:31:37+00:00"));
        assert_eq!(parse_time(&json!("2024-07-12@01h31m37s123ms")).as_deref(), Some("2024-07-12T01:31:37.123+00:00"));
        assert_eq!(parse_time(&json!("2024-6-5 @14h 56m 50s 682ms")).as_deref(), Some("2024-06-05T14:56:50.682+00:00"));
        assert_eq!(parse_time(&json!("2024-07-12T01:32:00.000Z")).as_deref(), Some("2024-07-12T01:32:00+00:00"));
        assert_eq!(parse_time(&json!(1720747980000_i64)).as_deref(), Some("2024-07-12T01:33:00+00:00"));
        assert_eq!(parse_time(&json!("yesterday")), None);
    }

    #[test]
    fn sorts_each_line_into_what_lands_and_what_is_parked() {
        let chat = parse(sample().as_bytes()).unwrap();
        let kinds: Vec<LineKind> = chat.lines.iter().map(|l| l.kind).collect();
        use LineKind::*;
        assert_eq!(kinds, vec![Character, User, Hidden, Narrator, Comment, Character, Empty]);
        assert_eq!(chat.lines[0].line, 2, "the header is line 1");
        assert_eq!(chat.lines[0].other_swipes, 1);
        assert_eq!(chat.header["chat_metadata"]["note_prompt"], "Keep it rainy.");
    }

    #[test]
    fn a_line_that_isnt_json_fails_with_its_number() {
        let bad = format!("{}\nnot json", sample());
        assert!(parse(bad.as_bytes()).unwrap_err().starts_with("Line 9 "));
        assert!(parse(b"").is_err());
    }

    #[test]
    fn preview_counts_suggests_by_name_and_reports_what_has_no_home() {
        let (conn, ids) = db_with(&["mara"]);
        let chat = parse(sample().as_bytes()).unwrap();
        let p = preview(&conn, "Mara.jsonl", &chat).unwrap();
        assert_eq!((p.counts.user, p.counts.character, p.counts.narrator), (1, 2, 1));
        assert_eq!((p.counts.hidden, p.counts.comment, p.counts.empty, p.counts.other_swipes, p.counts.reasoning), (1, 1, 1, 1, 1));
        assert_eq!(p.speakers.len(), 2);
        assert_eq!(p.speakers[0].name, "Mara");
        assert_eq!(p.speakers[0].suggested.as_deref(), Some(ids[0].as_str()), "names match without case");
        assert_eq!(p.speakers[0].avatar.as_deref(), Some("Mara.png"));
        assert!(p.speakers[1].is_user);
        assert!(!p.group);
        assert_eq!(p.author_note.as_deref(), Some("Keep it rainy."));
        assert_eq!(p.chat_lorebook.as_deref(), Some("Harbor"));
        assert!(p.branch_of.is_some());
        assert_eq!(p.first_at.as_deref(), Some("2023-06-19T14:20:00+00:00"));
        assert_eq!(p.already, None);
    }

    #[test]
    fn import_lands_the_story_in_order_and_keeps_every_line() {
        let (conn, ids) = db_with(&["Mara"]);
        let bytes = sample().into_bytes();
        let chat = parse(&bytes).unwrap();
        let maps = vec![SpeakerMap { name: "Mara".into(), is_user: false, to: ids[0].clone() }];
        let done = import(&conn, "Mara.jsonl", &bytes, &chat, &maps, None, "").unwrap();
        assert_eq!((done.landed, done.parked), (4, 3));
        let s = chat::get_session(&conn, &done.session_id).unwrap();
        assert_eq!(s.user_name, "Kit", "the header's user name when none is given");
        let log: Vec<(&str, &str)> = s.messages.iter().map(|m| (m.kind.as_str(), m.content.as_str())).collect();
        assert_eq!(
            log,
            vec![("npc", "The lamp gutters."), ("pc", "I step inside."), ("scene", "Thunder rolls."), ("npc", "Shut the door.")]
        );
        assert_eq!(s.messages[0].created_at, "2023-06-19T14:20:00+00:00");
        assert_eq!(s.created_at, "2024-07-12T01:31:37+00:00");
        let voice = &s.voices[&s.messages[3].id];
        assert_eq!((voice.model.as_deref(), voice.source.as_str()), (Some("qwen3-8b"), "imported"));
        let lines: i64 = conn.query_row("SELECT COUNT(*) FROM st_chat_line", [], |r| r.get(0)).unwrap();
        assert_eq!(lines, 7, "every message line is accounted for");
        let kept: Vec<u8> = conn.query_row("SELECT source_bytes FROM st_chat_import", [], |r| r.get(0)).unwrap();
        assert_eq!(kept, bytes, "the file is kept byte for byte");
        let swipe: String = conn
            .query_row("SELECT line_json FROM st_chat_line WHERE line = 2", [], |r| r.get(0))
            .unwrap();
        assert!(swipe.contains("A first try."), "the other swipe is kept with its line");
        // The same file again is recognized.
        assert_eq!(preview(&conn, "Mara.jsonl", &chat).unwrap().already, Some(done.session_id));
    }

    #[test]
    fn play_canon_starts_after_the_import_and_the_scan_has_its_own_cursor() {
        let (conn, ids) = db_with(&["Mara"]);
        let bytes = sample().into_bytes();
        let chat = parse(&bytes).unwrap();
        let maps = vec![SpeakerMap { name: "Mara".into(), is_user: false, to: ids[0].clone() }];
        let done = import(&conn, "Mara.jsonl", &bytes, &chat, &maps, None, "Kit").unwrap();
        let last = last_imported_seq(&conn, &done.session_id).unwrap();
        assert_eq!(crate::canon::last_seq(&conn, &done.session_id), last, "play's pass doesn't swallow the whole import");
        let s = scan_status(&conn, &done.session_id).unwrap().unwrap();
        assert_eq!((s.read, s.total, s.canon_seq), (0, 4, 0));
        let log = chat::story(&conn, &done.session_id).unwrap();
        let (first, slice) = crate::canon::due_window(&log, 0, 1, 2).unwrap();
        assert_eq!((first, slice.len()), (0, 2), "a stretch at a time");
        set_canon_seq(&conn, &done.session_id, slice[1].seq).unwrap();
        let (first, slice) = crate::canon::due_window(&log, slice[1].seq, 1, 2).unwrap();
        assert_eq!((first, slice.len()), (2, 4), "context lines come before the new ones");
        assert_eq!(scan_status(&conn, &done.session_id).unwrap().unwrap().read, 2);
        // A session that wasn't imported has no scan.
        let other = chat::create_session(&conn, &ids, None, "Kit").unwrap();
        assert_eq!(scan_status(&conn, &other.id).unwrap(), None);
    }

    #[test]
    fn imported_reasoning_never_reaches_the_prompt() {
        let (conn, ids) = db_with(&["Mara"]);
        let bytes = sample().into_bytes();
        let chat = parse(&bytes).unwrap();
        let maps = vec![SpeakerMap { name: "Mara".into(), is_user: false, to: ids[0].clone() }];
        let done = import(&conn, "Mara.jsonl", &bytes, &chat, &maps, None, "Kit").unwrap();
        let cast = chat::cast_cards(&conn, &done.session_id).unwrap();
        let history = chat::messages(&conn, &done.session_id).unwrap();
        let lanes = crate::play::lanes_for(&crate::play::Bare(&[]), &conn, &done.session_id, "Kit", &cast, &history, &cast[0], String::new(), &Default::default());
        let all = format!("{}{}", lanes.system(), lanes.history.iter().map(|h| h.content.as_str()).collect::<Vec<_>>().join("\n"));
        assert!(!all.contains("SENTINEL-REASONING"));
        assert!(!all.contains("OOC: brb"), "a line hidden in ST stays out of the prompt");
        assert!(all.contains("Shut the door."));
    }

    #[test]
    fn playing_as_a_roster_character_makes_their_lines_the_players() {
        let (conn, ids) = db_with(&["Mara", "Kit"]);
        let bytes = sample().into_bytes();
        let chat = parse(&bytes).unwrap();
        let maps = vec![
            SpeakerMap { name: "Mara".into(), is_user: false, to: ids[0].clone() },
            SpeakerMap { name: "Kit".into(), is_user: true, to: "you".into() },
        ];
        let done = import(&conn, "Mara.jsonl", &bytes, &chat, &maps, Some(&ids[1]), "").unwrap();
        let s = chat::get_session(&conn, &done.session_id).unwrap();
        assert_eq!(s.pc.as_ref().map(|p| p.name.as_str()), Some("Kit"));
        assert_eq!(s.cast.len(), 1);
    }

    #[test]
    fn an_unmapped_character_or_an_empty_cast_fails_and_leaves_nothing() {
        let (conn, _) = db_with(&["Someone else"]);
        let bytes = sample().into_bytes();
        let chat = parse(&bytes).unwrap();
        assert_eq!(import(&conn, "x", &bytes, &chat, &[], None, "").unwrap_err(), "Pick who Mara is before importing.");
        let maps = vec![SpeakerMap { name: "Mara".into(), is_user: false, to: "narrator".into() }];
        assert!(import(&conn, "x", &bytes, &chat, &maps, None, "").unwrap_err().contains("at least one speaker"));
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM chat_session", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn a_group_chat_maps_each_speaker() {
        let (conn, ids) = db_with(&["Mara", "Oren"]);
        let text = [
            json!({"user_name": "unused", "character_name": "unused", "chat_metadata": {}}),
            json!({"name": "Mara", "is_user": false, "mes": "Hm.", "original_avatar": "Mara.png"}),
            json!({"name": "Oren", "is_user": false, "mes": "Ha.", "original_avatar": "Oren.png"}),
            json!({"name": "Kit", "is_user": true, "mes": "Both of you."}),
        ]
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
        let chat = parse(text.as_bytes()).unwrap();
        let p = preview(&conn, "g.jsonl", &chat).unwrap();
        assert!(p.group);
        assert_eq!(p.user_name, None, "ST writes `unused` in a group chat's header");
        let maps: Vec<SpeakerMap> = p
            .speakers
            .iter()
            .filter(|s| !s.is_user)
            .map(|s| SpeakerMap { name: s.name.clone(), is_user: false, to: s.suggested.clone().unwrap() })
            .collect();
        let done = import(&conn, "g.jsonl", text.as_bytes(), &chat, &maps, None, "Kit").unwrap();
        let s = chat::get_session(&conn, &done.session_id).unwrap();
        assert_eq!(s.cast.iter().map(|c| c.id.clone()).collect::<Vec<_>>(), ids);
        assert_eq!(s.messages[1].character_id.as_deref(), Some(ids[1].as_str()));
    }
}
