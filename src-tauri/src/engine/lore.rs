//! Lore in play (L1, L2 and K1; LORE-CANON-AND-MEMORY r1/r2, D-234 to D-236).
//!
//! The engine pulls lore for the character about to speak; the voicing model
//! is never handed the whole book and never calls a tool (D-234). What it
//! pulls, in order, inside a budget:
//! 1. entries marked always on (`constant`);
//! 2. entries a recent line names by one of their keys, within the book's
//!    scan depth (secondary keys honoured when the entry is `selective`);
//! 3. entries about someone present (a cast member's name is a key or title).
//!
//! Then the speaker filter: an entry reaches a character only if they could
//! know it (`known_to`: everyone, the card's own character, a group their
//! card names, or nobody but the GM). Entries that read as instructions to
//! the model rather than lore are held back by default (L2): the player sees
//! them and can let them through.
//!
//! A book is one format with three owners (D-258): a character's version
//! line (the card's `character_book`), a world (its entries), and a story
//! (its canon, which keeps its own lane in `canon`). Play reads the cast's
//! books, the player character's, and the bound world's through this one
//! path (B1), so world lore obeys who-knows-it and held entries too. How an
//! entry is sorted (its kind, who knows it, whether it is held) lives in
//! `book_overlay`, keyed by the owner and the entry's uid, so neither the
//! card nor the world's text is edited for it. A character's accepted sorts
//! follow its version line: a new version reads its parent's until it sets
//! its own (D-266: versions are bookkeeping, not a task).
//!
//! Each reply's pull is written to `lore_fired`, which the Scene panel shows,
//! so "why did she know that?" has an answer.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::chat::ChatMessage;
use crate::library::CardView;

/// Engine schema step (no legacy number): how entries are sorted, and what each reply pulled.
pub const SCHEMA_LORE: &str = "
CREATE TABLE IF NOT EXISTS lore_sort (
    character_id TEXT NOT NULL,
    uid TEXT NOT NULL,
    kind TEXT NOT NULL,
    known_to TEXT NOT NULL DEFAULT '[]',
    held INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL,
    by TEXT NOT NULL,
    why TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL,
    PRIMARY KEY (character_id, uid)
);
CREATE TABLE IF NOT EXISTS lore_fired (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES chat_session(id) ON DELETE CASCADE,
    after_seq INTEGER NOT NULL,
    speaker_id TEXT NOT NULL,
    fired TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS lore_fired_session ON lore_fired(session_id, id);
";

/// Engine schema step (B1): the sort overlay for every book owner, carrying
/// over every sort `lore_sort` held (that table stays, read by nothing); and
/// what each entry is about (B1d): a character (by its line's first
/// version), an item, setting, scene, monster or world.
pub const SCHEMA_BOOKS: &str = "
CREATE TABLE IF NOT EXISTS book_overlay (
    owner_kind TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    uid TEXT NOT NULL,
    kind TEXT NOT NULL,
    known_to TEXT NOT NULL DEFAULT '[]',
    held INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL,
    by TEXT NOT NULL,
    why TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL,
    PRIMARY KEY (owner_kind, owner_id, uid)
);
CREATE TABLE IF NOT EXISTS book_about (
    owner_kind TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    uid TEXT NOT NULL,
    asset_kind TEXT NOT NULL,
    asset_id TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (owner_kind, owner_id, uid, asset_kind, asset_id)
);
CREATE INDEX IF NOT EXISTS book_about_asset ON book_about(asset_kind, asset_id);
INSERT OR IGNORE INTO book_overlay (owner_kind, owner_id, uid, kind, known_to, held, state, by, why, updated_at)
    SELECT 'character', character_id, uid, kind, known_to, held, state, by, why, updated_at FROM lore_sort;
";

/// Whose book: a character version (its line's sorts follow it) or a world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Own<'a> {
    Character(&'a str),
    World(&'a str),
}

impl Own<'_> {
    pub fn kind(&self) -> &'static str {
        match self {
            Own::Character(_) => "character",
            Own::World(_) => "world",
        }
    }
    pub fn id(&self) -> &str {
        match self {
            Own::Character(id) | Own::World(id) => id,
        }
    }
}

/// What an entry is (L2). Only `lore`, `npc`, `place` and `voice` reach the
/// model unasked; an `instruction` is held until the player lets it through.
pub const KINDS: [&str; 5] = ["lore", "place", "npc", "voice", "instruction"];

/// Budget for the pulled lore, in characters, and the most one entry may take.
pub const LANE_CHARS: usize = 4_000;
/// A world with this many entries or fewer has them all always on, as the
/// world lane did before it joined this path.
pub const WORLD_ALL: usize = 10;
pub const ENTRY_CHARS: usize = 1_000;
/// How many recent lines are scanned for keys when the book doesn't say.
pub const SCAN_DEPTH: usize = 4;

/// One lorebook entry as play uses it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Entry {
    pub uid: String,
    /// The card whose book it is.
    pub source: String,
    pub source_name: String,
    pub title: String,
    pub keys: Vec<String>,
    pub secondary: Vec<String>,
    pub selective: bool,
    pub constant: bool,
    pub enabled: bool,
    pub order: i64,
    pub text: String,
    /// As sorted (L2): see `KINDS`.
    pub kind: String,
    /// `everyone`, `self`, `gm`, or group words ("knights", "the clergy").
    pub known_to: Vec<String>,
    pub held: bool,
    /// `cpu` (Kyma's quick read, nothing reviewed), `proposed` (Kyma's sort waits for you) or `accepted`.
    pub sorted: String,
    /// Why it was sorted so, in a few words.
    pub why: String,
    /// What it is about (B1d): assets it pulls in by presence and shows on.
    #[serde(default)]
    pub about: Vec<About>,
    /// The session it came back from, when an agent compiled it from that
    /// session's digest (r1 §4.3): not pulled in that session, which already holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_session: Option<String>,
}

/// An asset an entry is about. A character is named by its line's first version.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct About {
    pub kind: String,
    pub id: String,
    #[serde(default)]
    pub name: String,
}

/// The kinds of thing an entry can be about.
pub const ABOUT_KINDS: [&str; 6] = ["character", "item", "setting", "scene", "monster", "world"];

/// A card's lorebook as play reads it.
#[derive(Debug, Clone, Default)]
pub struct Book {
    pub scan_depth: usize,
    pub entries: Vec<Entry>,
}

fn strings(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        Some(Value::String(s)) => s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
        _ => vec![],
    }
}

fn flag(e: &Value, k: &str) -> Option<bool> {
    e.get(k).and_then(|v| v.as_bool().or_else(|| v.as_i64().map(|n| n != 0)))
}

/// Read a SillyTavern lorebook: a card's `character_book` (or a card holding
/// one), or world info with `entries` as a map or a list. Keys, secondary
/// keys, `selective`, `constant`, enabled/`disable` and the insertion order
/// are kept; an entry with no text is passed over. Entries come back with
/// Kyma's quick sort (`sort_cpu`), not yet any stored one.
pub fn read_book(v: &Value, source: &str, source_name: &str) -> Book {
    let book = v
        .get("data")
        .and_then(|d| d.get("character_book"))
        .or_else(|| v.get("character_book"))
        .unwrap_or(v);
    let scan_depth = book
        .get("scan_depth")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .filter(|n| *n > 0)
        .unwrap_or(SCAN_DEPTH);
    let list: Vec<(String, &Value)> = match book.get("entries").or_else(|| book.get("worldinfo")) {
        Some(Value::Object(m)) => m.iter().map(|(k, e)| (k.clone(), e)).collect(),
        Some(Value::Array(a)) => a.iter().enumerate().map(|(i, e)| (i.to_string(), e)).collect(),
        _ => vec![],
    };
    let mut entries = Vec::new();
    for (i, e) in list {
        let text = e.get("content").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if text.is_empty() {
            continue;
        }
        let keys = [strings(e.get("keys")), strings(e.get("key"))].concat();
        let secondary = [strings(e.get("secondary_keys")), strings(e.get("keysecondary"))].concat();
        let title = [e.get("name"), e.get("comment")]
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::trim)
            .find(|x| !x.is_empty())
            .map(str::to_string)
            .or_else(|| keys.first().cloned())
            .unwrap_or_else(|| format!("Entry {i}"));
        let uid = e
            .get("id")
            .or_else(|| e.get("uid"))
            .map(|u| u.to_string().trim_matches('"').to_string())
            .filter(|u| !u.is_empty() && u != "null")
            .unwrap_or(i);
        let enabled = flag(e, "enabled").unwrap_or(true) && !flag(e, "disable").unwrap_or(false);
        let order = e.get("insertion_order").or_else(|| e.get("order")).and_then(Value::as_i64).unwrap_or(100);
        let mut entry = Entry {
            uid,
            source: source.to_string(),
            source_name: source_name.to_string(),
            title,
            keys,
            secondary,
            selective: flag(e, "selective").unwrap_or(false),
            constant: flag(e, "constant").unwrap_or(false),
            enabled,
            order,
            text,
            known_to: vec!["everyone".into()],
            sorted: "cpu".into(),
            from_session: crate::agent::entry_from_session(e),
            ..Entry::default()
        };
        let (kind, why) = sort_cpu(&entry);
        entry.held = kind == "instruction";
        entry.kind = kind.into();
        entry.why = why.into();
        entries.push(entry);
    }
    Book { scan_depth, entries }
}

// ───────────────────────── Kyma's quick sort (L2, CPU) ─────────────────────────

/// Words that mark an entry written to the model rather than about the story.
const INSTRUCTION_MARKS: [&str; 22] = [
    "you are an ai",
    "you are a narrator",
    "as an ai",
    "the ai ",
    "the model",
    "the assistant",
    "respond ",
    "response",
    "responses",
    "do not narrate",
    "never narrate",
    "always narrate",
    "write in ",
    "writing style",
    "word count",
    "paragraphs",
    "ooc",
    "{{user}}'s actions",
    "speak for {{user}}",
    "validator",
    "engine",
    "system:",
];

const SHEET_FIELDS: [&str; 8] = ["name:", "age:", "appearance:", "personality:", "species:", "gender:", "occupation:", "\"name\""];

/// What an entry reads as, from its words alone: an instruction to the model,
/// an NPC sheet, a place, or plain lore. Cheap and never final: the player or
/// Kyma's sort can change it.
pub fn sort_cpu(e: &Entry) -> (&'static str, &'static str) {
    let t = e.text.to_lowercase();
    let marks = INSTRUCTION_MARKS.iter().filter(|m| t.contains(*m)).count();
    let imperative = t
        .split(['.', '\n', '!'])
        .filter(|s| {
            let s = s.trim_start_matches(|c: char| !c.is_alphanumeric());
            ["always ", "never ", "do not ", "don't ", "avoid ", "ensure ", "make sure ", "remember to ", "you must "].iter().any(|w| s.starts_with(w))
        })
        .count();
    if marks >= 2 || (marks >= 1 && imperative >= 1) || imperative >= 3 {
        return ("instruction", "reads as directions to the model");
    }
    let fields = SHEET_FIELDS.iter().filter(|f| t.contains(*f)).count();
    if fields >= 3 {
        return ("npc", "reads as a character sheet");
    }
    let title = e.title.to_lowercase();
    if ["city", "town", "village", "castle", "keep", "forest", "temple", "tavern", "inn", "river", "mountain", "kingdom", "realm", "district", "harbor", "harbour"]
        .iter()
        .any(|w| title.split(|c: char| !c.is_alphanumeric()).any(|x| x == *w))
    {
        return ("place", "named as a place");
    }
    ("lore", "reads as lore")
}

// ───────────────────────── stored sorts ─────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Sort {
    pub kind: String,
    pub known_to: Vec<String>,
    pub held: bool,
    pub state: String,
    pub by: String,
    pub why: String,
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

/// The sorts stored for a book. A character version also reads the accepted
/// sorts of the versions it came from, nearest first, for entries it hasn't
/// sorted itself; a proposal stays with the version it was made on.
pub fn sorts(conn: &Connection, own: Own) -> Result<Vec<(String, Sort)>, String> {
    let mut out = own_sorts(conn, own.kind(), own.id())?;
    if let Own::Character(id) = own {
        let chain = crate::lineage::Lineage::load(conn).map(|l| l.chain(id)).unwrap_or_default();
        for v in chain.iter().skip(1) {
            for (uid, s) in own_sorts(conn, "character", v)? {
                if s.state == "accepted" && !out.iter().any(|(u, _)| *u == uid) {
                    out.push((uid, s));
                }
            }
        }
    }
    Ok(out)
}

fn own_sorts(conn: &Connection, owner_kind: &str, owner_id: &str) -> Result<Vec<(String, Sort)>, String> {
    let mut stmt = conn
        .prepare("SELECT uid, kind, known_to, held, state, by, why FROM book_overlay WHERE owner_kind = ?1 AND owner_id = ?2")
        .map_err(err)?;
    let rows = stmt
        .query_map(params![owner_kind, owner_id], |r| {
            let known: String = r.get(2)?;
            Ok((
                r.get::<_, String>(0)?,
                Sort {
                    kind: r.get(1)?,
                    known_to: serde_json::from_str(&known).unwrap_or_default(),
                    held: r.get::<_, i64>(3)? != 0,
                    state: r.get(4)?,
                    by: r.get(5)?,
                    why: r.get(6)?,
                },
            ))
        })
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    Ok(rows)
}

/// Clean a known-to list: lowercase, trimmed, deduplicated; empty means everyone.
pub fn clean_known(known: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for k in known {
        let k = k.trim().to_lowercase();
        let k = k.strip_prefix("the ").unwrap_or(&k).trim().to_string();
        if !k.is_empty() && !out.contains(&k) {
            out.push(k);
        }
    }
    if out.is_empty() {
        out.push("everyone".into());
    }
    out
}

/// Store a sort for one entry. `state` is `proposed` (Kyma's, waiting) or `accepted`.
pub fn set_sort(conn: &Connection, own: Own, uid: &str, s: &Sort) -> Result<(), String> {
    if !KINDS.contains(&s.kind.as_str()) {
        return Err(format!("\"{}\" isn't a kind of entry Kyma knows.", s.kind));
    }
    if !["proposed", "accepted"].contains(&s.state.as_str()) {
        return Err("A sort is either proposed or accepted.".into());
    }
    conn.execute(
        "INSERT INTO book_overlay (owner_kind, owner_id, uid, kind, known_to, held, state, by, why, updated_at)
         VALUES (?10, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(owner_kind, owner_id, uid) DO UPDATE SET kind = ?3, known_to = ?4, held = ?5, state = ?6, by = ?7, why = ?8, updated_at = ?9",
        params![
            own.id(),
            uid,
            s.kind,
            serde_json::to_string(&clean_known(&s.known_to)).unwrap_or_else(|_| "[]".into()),
            s.held as i64,
            s.state,
            s.by,
            s.why,
            now(),
            own.kind()
        ],
    )
    .map_err(err)?;
    Ok(())
}

/// Accept Kyma's proposed sort for one entry as it stands.
pub fn accept_sort(conn: &Connection, own: Own, uid: &str) -> Result<(), String> {
    let n = conn
        .execute(
            "UPDATE book_overlay SET state = 'accepted', updated_at = ?3 WHERE owner_kind = ?4 AND owner_id = ?1 AND uid = ?2 AND state = 'proposed'",
            params![own.id(), uid, now(), own.kind()],
        )
        .map_err(err)?;
    if n == 0 {
        return Err("There is no proposal waiting for that entry.".into());
    }
    Ok(())
}

/// Set a proposal aside: the entry goes back to Kyma's quick read.
pub fn dismiss_sort(conn: &Connection, own: Own, uid: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM book_overlay WHERE owner_kind = ?3 AND owner_id = ?1 AND uid = ?2 AND state = 'proposed'",
        params![own.id(), uid, own.kind()],
    )
        .map_err(err)?;
    Ok(())
}

/// Lay stored sorts over a book. An accepted sort is the entry's; a proposed
/// one shows as waiting and changes nothing in play except that a proposal to
/// hold an entry holds it at once (better quiet than wrong while it waits).
pub fn apply_sorts(book: &mut Book, stored: &[(String, Sort)]) {
    for e in &mut book.entries {
        let Some((_, s)) = stored.iter().find(|(u, _)| *u == e.uid) else { continue };
        if s.state == "accepted" {
            e.kind = s.kind.clone();
            e.known_to = clean_known(&s.known_to);
            e.held = s.held;
            e.sorted = "accepted".into();
            e.why = s.why.clone();
        } else {
            e.sorted = "proposed".into();
            if s.held {
                e.held = true;
            }
        }
    }
}

/// A card's book with its stored sorts laid over. None when it has none.
pub fn card_book(conn: &Connection, character_id: &str) -> Result<Option<Book>, String> {
    let row: Option<(String, String)> = conn
        .query_row("SELECT name, card_json FROM character WHERE id = ?1", params![character_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(err)?;
    let Some((name, json)) = row else { return Ok(None) };
    let card: Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    let body = crate::library::card_body(&card).map(|(_, b)| b.clone()).unwrap_or(Value::Null);
    if !body.get("character_book").is_some_and(Value::is_object) {
        return Ok(None);
    }
    let mut book = read_book(&body, character_id, &name);
    if book.entries.is_empty() {
        return Ok(None);
    }
    apply_sorts(&mut book, &sorts(conn, Own::Character(character_id))?);
    lay_about(conn, Own::Character(character_id), &mut book);
    Ok(Some(book))
}

/// A world version's entries as a book, with the world's sorts laid over.
/// An entry with no keys is keyed by its title, as the world lane read it.
pub fn world_book(conn: &Connection, world_id: &str, body: &Value) -> Book {
    let name = body["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("this world");
    let list = body["entries"].as_array().cloned().unwrap_or_default();
    let all_on = list.len() <= WORLD_ALL;
    let mut entries = Vec::new();
    for (i, e) in list.iter().enumerate() {
        let text = e["text"].as_str().unwrap_or("").trim().to_string();
        let title = e["title"].as_str().unwrap_or("").trim().to_string();
        // A world entry may be only a name ("Bell priests"); that's still the world.
        if title.is_empty() {
            continue;
        }
        let mut keys = strings(e.get("keys"));
        if keys.is_empty() {
            // As the world lane read it: the title, or a long word of it.
            keys.push(title.clone());
            for w in title.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 4) {
                if !keys.iter().any(|k| k.eq_ignore_ascii_case(w)) {
                    keys.push(w.to_string());
                }
            }
        }
        let mut entry = Entry {
            uid: e["id"].as_str().map(str::to_string).unwrap_or_else(|| i.to_string()),
            source: format!("world:{world_id}"),
            source_name: name.to_string(),
            title,
            keys,
            secondary: strings(e.get("secondary")),
            selective: flag(e, "selective").unwrap_or(false),
            constant: all_on || flag(e, "constant").unwrap_or(false),
            enabled: true,
            order: e.get("order").and_then(Value::as_i64).unwrap_or(100),
            text,
            known_to: vec!["everyone".into()],
            sorted: "cpu".into(),
            ..Entry::default()
        };
        let (kind, why) = sort_cpu(&entry);
        entry.held = kind == "instruction";
        entry.kind = kind.into();
        entry.why = why.into();
        entries.push(entry);
    }
    let mut book = Book { scan_depth: SCAN_DEPTH, entries };
    apply_sorts(&mut book, &sorts(conn, Own::World(world_id)).unwrap_or_default());
    lay_about(conn, Own::World(world_id), &mut book);
    book
}

// ───────────────────────── what an entry is about (B1d) ─────────────────────────

/// An asset's name as the library knows it (a character's as they are now);
/// None when it's gone.
pub fn asset_name(conn: &Connection, kind: &str, id: &str) -> Option<String> {
    match kind {
        "character" => {
            let now = crate::lineage::Lineage::load(conn).ok().and_then(|l| l.heads().get(&l.root(id)).cloned()).unwrap_or_else(|| id.to_string());
            conn.query_row("SELECT name FROM character WHERE id = ?1", params![now], |r| r.get(0)).ok()
        }
        "item" | "setting" => crate::things::get(conn, id).ok().map(|t| t.name().to_string()),
        "scene" => crate::scenes::get(conn, id).ok().map(|s| s.title),
        "monster" => crate::kinds::get(conn, id).ok().map(|k| k.name),
        "world" => crate::world::get(conn, id).ok().map(|w| w.name),
        _ => None,
    }
}

/// A character is linked by its line (its first version), so a link holds
/// across versions; anything else by its own id.
fn about_id(conn: &Connection, kind: &str, id: &str) -> String {
    if kind == "character" {
        crate::lineage::Lineage::load(conn).map(|l| l.root(id)).unwrap_or_else(|_| id.to_string())
    } else {
        id.to_string()
    }
}

/// The links stored for a book: a character version also has its line's.
fn about_rows(conn: &Connection, own: Own) -> Vec<(String, About)> {
    let owners: Vec<String> = match own {
        Own::Character(id) => crate::lineage::Lineage::load(conn).map(|l| l.chain(id)).unwrap_or_else(|_| vec![id.to_string()]),
        Own::World(id) => vec![id.to_string()],
    };
    let mut out: Vec<(String, About)> = Vec::new();
    for o in owners {
        let Ok(mut stmt) = conn.prepare("SELECT uid, asset_kind, asset_id FROM book_about WHERE owner_kind = ?1 AND owner_id = ?2 ORDER BY created_at") else { return out };
        let rows = stmt
            .query_map(params![own.kind(), o], |r| Ok((r.get::<_, String>(0)?, About { kind: r.get(1)?, id: r.get(2)?, name: String::new() })))
            .map(|it| it.filter_map(Result::ok).collect::<Vec<_>>())
            .unwrap_or_default();
        for (uid, a) in rows {
            if !out.iter().any(|(u, x)| *u == uid && x.kind == a.kind && x.id == a.id) {
                out.push((uid, a));
            }
        }
    }
    out
}

fn lay_about(conn: &Connection, own: Own, book: &mut Book) {
    let rows = about_rows(conn, own);
    for e in &mut book.entries {
        e.about = rows
            .iter()
            .filter(|(u, _)| *u == e.uid)
            .map(|(_, a)| About { name: asset_name(conn, &a.kind, &a.id).unwrap_or_default(), ..a.clone() })
            .filter(|a| !a.name.is_empty())
            .collect();
    }
}

/// Say an entry is about an asset (Link lore…). Linking twice is once.
pub fn link_about(conn: &Connection, own: Own, uid: &str, kind: &str, id: &str) -> Result<(), String> {
    if !ABOUT_KINDS.contains(&kind) {
        return Err(format!("An entry can't be about a {kind}."));
    }
    if asset_name(conn, kind, id).is_none() {
        return Err("That isn't in the library any more.".into());
    }
    conn.execute(
        "INSERT OR IGNORE INTO book_about (owner_kind, owner_id, uid, asset_kind, asset_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![own.kind(), own.id(), uid, kind, about_id(conn, kind, id), now()],
    )
    .map_err(err)?;
    Ok(())
}

/// Take a link off, wherever on the character's line it was made.
pub fn unlink_about(conn: &Connection, own: Own, uid: &str, kind: &str, id: &str) -> Result<(), String> {
    let owners: Vec<String> = match own {
        Own::Character(c) => crate::lineage::Lineage::load(conn).map(|l| l.chain(c)).unwrap_or_else(|_| vec![c.to_string()]),
        Own::World(w) => vec![w.to_string()],
    };
    let target = about_id(conn, kind, id);
    for o in owners {
        conn.execute(
            "DELETE FROM book_about WHERE owner_kind = ?1 AND owner_id = ?2 AND uid = ?3 AND asset_kind = ?4 AND asset_id = ?5",
            params![own.kind(), o, uid, kind, target],
        )
        .map_err(err)?;
    }
    Ok(())
}

/// One entry somewhere in the library that is about an asset.
#[derive(Debug, Clone, Serialize)]
pub struct LoreAbout {
    pub owner_kind: String,
    /// The book's owner now: a character's current version, or the world.
    pub owner_id: String,
    pub owner_name: String,
    pub entry: Entry,
}

/// Every entry, in any character's or world's book, that is about this asset (B1d).
pub fn about(conn: &Connection, kind: &str, id: &str) -> Result<Vec<LoreAbout>, String> {
    let target = about_id(conn, kind, id);
    let mut stmt = conn
        .prepare("SELECT DISTINCT owner_kind, owner_id FROM book_about WHERE asset_kind = ?1 AND asset_id = ?2")
        .map_err(err)?;
    let owners: Vec<(String, String)> = stmt.query_map(params![kind, target], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.filter_map(Result::ok).collect();
    let line = crate::lineage::Lineage::load(conn).ok();
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut out = Vec::new();
    for (ok, oid) in owners {
        // A link made on an older version shows on the character as they are now.
        let oid = match (&line, ok.as_str()) {
            (Some(l), "character") => l.heads().get(&l.root(&oid)).cloned().unwrap_or(oid),
            _ => oid,
        };
        if seen.contains(&(ok.clone(), oid.clone())) {
            continue;
        }
        seen.push((ok.clone(), oid.clone()));
        let Ok(own) = Own::parse(&ok, &oid) else { continue };
        let Ok(entries) = book(conn, own) else { continue };
        for e in entries {
            if e.about.iter().any(|a| a.kind == kind && a.id == target) {
                out.push(LoreAbout { owner_kind: ok.clone(), owner_id: oid.clone(), owner_name: e.source_name.clone(), entry: e });
            }
        }
    }
    Ok(out)
}

/// Everything an entry can be about, for Link lore…: each character as it is
/// now, items, settings, scenes, saved monsters and worlds.
pub fn link_targets(conn: &Connection) -> Vec<About> {
    let mut out = Vec::new();
    if let Ok(l) = crate::lineage::Lineage::load(conn) {
        let mut heads: Vec<String> = l.heads().into_values().collect();
        heads.sort();
        for id in heads {
            if let Some(name) = asset_name(conn, "character", &id) {
                out.push(About { kind: "character".into(), id, name });
            }
        }
    }
    for t in crate::things::list(conn, None).unwrap_or_default().into_iter().filter(|t| ABOUT_KINDS.contains(&t.kind.as_str())) {
        out.push(About { kind: t.kind, id: t.id, name: t.name });
    }
    for sc in crate::scenes::list(conn).unwrap_or_default() {
        out.push(About { kind: "scene".into(), id: sc.id, name: sc.title });
    }
    for k in crate::kinds::list(conn, true).unwrap_or_default() {
        out.push(About { kind: "monster".into(), id: k.id, name: k.name });
    }
    for w in crate::world::list(conn).unwrap_or_default() {
        out.push(About { kind: "world".into(), id: w.id, name: w.name });
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// One book, by name and entry titles, for picking entries to link.
#[derive(Debug, Clone, Serialize)]
pub struct BookIndex {
    pub owner_kind: String,
    pub owner_id: String,
    pub owner_name: String,
    pub entries: Vec<Entry>,
}

/// Every book in the library: each character's current version that has one,
/// and each world with accepted entries.
pub fn all_books(conn: &Connection) -> Vec<BookIndex> {
    let mut out = Vec::new();
    if let Ok(l) = crate::lineage::Lineage::load(conn) {
        for id in l.heads().into_values() {
            let Ok(entries) = book(conn, Own::Character(&id)) else { continue };
            if !entries.is_empty() {
                let owner_name = asset_name(conn, "character", &id).unwrap_or_default();
                out.push(BookIndex { owner_kind: "character".into(), owner_id: id, owner_name, entries });
            }
        }
    }
    for w in crate::world::list(conn).unwrap_or_default() {
        let Ok(entries) = book(conn, Own::World(&w.id)) else { continue };
        if !entries.is_empty() {
            out.push(BookIndex { owner_kind: "world".into(), owner_id: w.id, owner_name: w.name, entries });
        }
    }
    out.sort_by_key(|b| b.owner_name.to_lowercase());
    out
}

/// A book by its owner, as its Lore tab shows it: a character version's card
/// book, or a world's accepted entries as they stand now.
pub fn book(conn: &Connection, own: Own) -> Result<Vec<Entry>, String> {
    match own {
        Own::Character(id) => Ok(card_book(conn, id)?.map(|b| b.entries).unwrap_or_default()),
        Own::World(id) => Ok(world_book(conn, id, &crate::world::current_body(conn, id)?).entries),
    }
}

impl<'a> Own<'a> {
    /// From the screen's words: `character` or `world`, and the id.
    pub fn parse(kind: &str, id: &'a str) -> Result<Self, String> {
        match kind {
            "character" => Ok(Own::Character(id)),
            "world" => Ok(Own::World(id)),
            _ => Err(format!("\"{kind}\" doesn't own a book: a character or a world does.")),
        }
    }
}

/// The book of the world a session is played in, as of the version it's bound to.
pub fn bound_world_book(conn: &Connection, session_id: &str) -> Option<Book> {
    let b = crate::world::bound(conn, session_id).ok().flatten()?;
    let body = crate::world::version_body(conn, &b.world_id, b.version_seq).ok()?;
    let book = world_book(conn, &b.world_id, &body);
    (!book.entries.is_empty()).then_some(book)
}

/// Every book in play in a session: the cast's cards, the player's own
/// character, and last the bound world's (so a character's own entry comes
/// first when two tie).
pub fn session_books(conn: &Connection, session_id: &str, cast: &[CardView], pc_id: Option<&str>) -> Vec<Book> {
    let mut ids: Vec<&str> = cast.iter().map(|c| c.id.as_str()).collect();
    if let Some(pc) = pc_id {
        if !ids.contains(&pc) {
            ids.push(pc);
        }
    }
    let mut books: Vec<Book> = ids.into_iter().filter_map(|id| card_book(conn, id).ok().flatten()).collect();
    // Lore an agent compiled from this very session's digest is not doubled
    // here: the session's own lines and canon already hold it (loop-back).
    for b in &mut books {
        b.entries.retain(|e| e.from_session.as_deref() != Some(session_id));
    }
    books.extend(bound_world_book(conn, session_id));
    books
}

/// The one library character every entry of a book names, if there is one
/// (by full name, or a first name of three letters or more, in its title,
/// keys or text): then the book is about them and joins their book (D-258).
pub fn about_one_character(conn: &Connection, book: &Book) -> Option<(String, String)> {
    if book.entries.is_empty() {
        return None;
    }
    let mut stmt = conn.prepare("SELECT id, name FROM character WHERE status = 'active'").ok()?;
    let rows: Vec<(String, String)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).ok()?.filter_map(Result::ok).collect();
    let texts: Vec<String> = book.entries.iter().map(|e| format!("{}\n{}\n{}", e.title, e.keys.join("\n"), e.text).to_lowercase()).collect();
    let mut found: Vec<(String, String)> = Vec::new();
    for (id, name) in rows {
        let full = name.trim().to_lowercase();
        let first = full.split_whitespace().next().unwrap_or("").to_string();
        let named = |t: &String| names(t, &full) || (first.chars().count() >= 3 && names(t, &first));
        if !full.is_empty() && texts.iter().all(named) && !found.iter().any(|(_, n)| n.eq_ignore_ascii_case(&name)) {
            found.push((id, name));
        }
    }
    (found.len() == 1).then(|| found.remove(0))
}

// ───────────────────────── who could know it ─────────────────────────

/// The words a character's card says about who they are, for group matching.
pub fn identity_text(c: &CardView) -> String {
    let mut s = format!("{} {} {} {}", c.name, c.description, c.personality, c.tags.join(" "));
    for d in c.details.iter().filter(|d| !d.gated) {
        s.push(' ');
        s.push_str(&d.value);
    }
    s.to_lowercase()
}

fn singular(w: &str) -> &str {
    w.strip_suffix("es").filter(|s| s.ends_with("ss") || s.ends_with("sh") || s.ends_with("ch")).or_else(|| w.strip_suffix('s')).unwrap_or(w)
}

/// Whether a group word ("knights", "the clergy", "druid") names this character.
pub fn in_group(identity: &str, group: &str) -> bool {
    let g = group.trim().to_lowercase();
    if g.is_empty() {
        return false;
    }
    let words: Vec<&str> = identity.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect();
    let gw: Vec<&str> = g.split_whitespace().collect();
    if gw.len() == 1 {
        let one = singular(gw[0]);
        return words.iter().any(|w| singular(w) == one);
    }
    identity.contains(&g)
}

/// How a character comes to know an entry, or None when they can't.
pub fn knows(e: &Entry, who_id: &str, identity: &str) -> Option<String> {
    if e.known_to.iter().any(|k| k == "gm") {
        return None;
    }
    if e.known_to.is_empty() || e.known_to.iter().any(|k| k == "everyone") {
        return Some("everyone here knows".into());
    }
    if e.known_to.iter().any(|k| k == "self") && e.source == who_id {
        return Some("their own story".into());
    }
    e.known_to
        .iter()
        .filter(|k| !["self", "gm", "everyone"].contains(&k.as_str()))
        .find(|k| in_group(identity, k))
        .map(|k| format!("from their background ({k})"))
}

// ───────────────────────── activation (L1) ─────────────────────────

/// One entry pulled for a reply, and why.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Fired {
    pub uid: String,
    pub source: String,
    pub source_name: String,
    pub title: String,
    pub why: String,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '\''
}

/// Whether `text` (lowercase) names `key`: whole words for a word-like key,
/// anywhere for one with punctuation at its edges. A `/regex/` key is not
/// read (Kyma doesn't run card regexes) and never matches.
pub fn names(text: &str, key: &str) -> bool {
    let k = key.trim().to_lowercase();
    if k.chars().count() < 2 || (k.starts_with('/') && k.len() > 2 && k[1..].contains('/')) {
        return false;
    }
    let edge_word = k.chars().next().is_some_and(is_word) && k.chars().last().is_some_and(is_word);
    if !edge_word {
        return text.contains(&k);
    }
    let mut from = 0;
    while let Some(i) = text[from..].find(&k).map(|i| i + from) {
        let before = text[..i].chars().next_back();
        let after = text[i + k.len()..].chars().next();
        if !before.is_some_and(is_word) && !after.is_some_and(is_word) {
            return true;
        }
        from = i + k.len().max(1);
        while !text.is_char_boundary(from) {
            from += 1;
        }
    }
    false
}

/// What to pull for one speaker: always-on entries, keyed entries named in
/// the recent lines (newest first, each book to its own scan depth), and
/// entries about someone present; only what the speaker could know, never
/// held entries, inside `budget` characters. Returns the lines in order with
/// why each came.
pub fn activate(books: &[Book], recent: &[&str], present: &[String], present_ids: &[String], who_id: &str, identity: &str, budget: usize) -> Vec<(Entry, Fired)> {
    let present_lc: Vec<String> = present.iter().map(|p| p.trim().to_lowercase()).filter(|p| p.chars().count() > 2).collect();
    let mut picked: Vec<(u8, i64, Entry, String)> = Vec::new();
    for b in books {
        let scan = recent.iter().take(b.scan_depth.max(1)).map(|l| l.to_lowercase()).collect::<Vec<_>>().join("\n");
        for e in &b.entries {
            if !e.enabled || e.held {
                continue;
            }
            let Some(_) = knows(e, who_id, identity) else { continue };
            let why = if e.constant {
                Some((0u8, "always on".to_string()))
            } else if let Some(k) = e.keys.iter().find(|k| names(&scan, k)) {
                let second_ok = !e.selective || e.secondary.is_empty() || e.secondary.iter().any(|s| names(&scan, s));
                second_ok.then(|| (1u8, format!("named: {k}")))
            } else if let Some(a) = e.about.iter().find(|a| a.kind == "character" && present_ids.contains(&a.id)) {
                // About someone present (B1d): linked, whatever the lines call them.
                Some((2u8, format!("present: {}", a.name)))
            } else {
                let title = e.title.to_lowercase();
                present_lc
                    .iter()
                    .find(|p| {
                        let first = p.split_whitespace().next().unwrap_or(p);
                        title == **p || e.keys.iter().any(|k| k.trim().eq_ignore_ascii_case(p) || (first.chars().count() > 2 && k.trim().eq_ignore_ascii_case(first)))
                    })
                    .map(|p| (2u8, format!("present: {}", present.iter().find(|x| x.trim().eq_ignore_ascii_case(p)).cloned().unwrap_or_else(|| p.clone()))))
            };
            if let Some((rank, why)) = why {
                if !picked.iter().any(|(_, _, x, _)| x.text == e.text) {
                    picked.push((rank, e.order, e.clone(), why));
                }
            }
        }
    }
    picked.sort_by_key(|(rank, order, _, _)| (*rank, *order));
    let mut used = 0;
    let mut out = Vec::new();
    for (_, _, e, why) in picked {
        let size = e.title.len() + e.text.chars().take(ENTRY_CHARS).map(char::len_utf8).sum::<usize>() + 6;
        if used + size > budget && !out.is_empty() {
            continue;
        }
        used += size;
        let f = Fired { uid: e.uid.clone(), source: e.source.clone(), source_name: e.source_name.clone(), title: e.title.clone(), why };
        out.push((e, f));
    }
    out
}

/// The pulled lore as the speaker's prompt carries it. Empty when nothing fired.
pub fn render(pulled: &[(Entry, Fired)]) -> String {
    if pulled.is_empty() {
        return String::new();
    }
    let mut s = String::from("\n\n## Lore\nBackground that bears on this moment. Use what fits; never recite it.\n");
    for (e, _) in pulled {
        let text: String = e.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(ENTRY_CHARS).collect();
        s.push_str(&format!("- {}: {}\n", e.title, text));
    }
    s
}

/// The recent lines the scan reads, newest first: story lines only.
pub fn recent_lines(history: &[ChatMessage], n: usize) -> Vec<&str> {
    history
        .iter()
        .rev()
        .filter(|m| crate::chat::is_story(m))
        .take(n)
        .map(|m| m.content.as_str())
        .collect()
}

/// The lore lane for `who`, and what fired.
pub fn lane_for(conn: &Connection, session_id: &str, cast: &[CardView], who: &CardView, history: &[ChatMessage]) -> (String, Vec<Fired>) {
    lane_for_budget(conn, session_id, cast, who, history, LANE_CHARS)
}

/// As `lane_for`, with the most characters of lore one reply may carry (Speed › lore cap).
pub fn lane_for_budget(conn: &Connection, session_id: &str, cast: &[CardView], who: &CardView, history: &[ChatMessage], budget: usize) -> (String, Vec<Fired>) {
    let pc = crate::chat::get_session(conn, session_id).ok().and_then(|v| v.pc).map(|p| p.id);
    let books = session_books(conn, session_id, cast, pc.as_deref());
    if books.is_empty() {
        return (String::new(), vec![]);
    }
    let depth = books.iter().map(|b| b.scan_depth).max().unwrap_or(SCAN_DEPTH);
    let recent = recent_lines(history, depth);
    let mut present: Vec<String> = cast.iter().filter(|c| c.id != who.id).map(|c| c.name.clone()).collect();
    if let Ok(v) = crate::chat::get_session(conn, session_id) {
        if !v.user_name.trim().is_empty() {
            present.push(v.user_name.clone());
        }
    }
    // Who is present, by their line, for entries linked to them (B1d).
    let line = crate::lineage::Lineage::load(conn).ok();
    let root = |id: &str| line.as_ref().map(|l| l.root(id)).unwrap_or_else(|| id.to_string());
    let mut present_ids: Vec<String> = cast.iter().filter(|c| c.id != who.id).map(|c| root(&c.id)).collect();
    if let Some(p) = pc.as_deref().filter(|p| *p != who.id) {
        present_ids.push(root(p));
    }
    let pulled = activate(&books, &recent, &present, &present_ids, &who.id, &identity_text(who), budget);
    let fired = pulled.iter().map(|(_, f)| f.clone()).collect();
    (render(&pulled), fired)
}

/// Record what one reply pulled (an empty pull is recorded too, so the panel
/// can say nothing fired).
pub fn record(conn: &Connection, session_id: &str, after_seq: i64, speaker_id: &str, fired: &[Fired]) -> Result<(), String> {
    conn.execute(
        "INSERT INTO lore_fired (session_id, after_seq, speaker_id, fired, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![session_id, after_seq, speaker_id, serde_json::to_string(fired).unwrap_or_else(|_| "[]".into()), now()],
    )
    .map_err(err)?;
    // Keep the last 200 per session.
    conn.execute(
        "DELETE FROM lore_fired WHERE session_id = ?1 AND id NOT IN (SELECT id FROM lore_fired WHERE session_id = ?1 ORDER BY id DESC LIMIT 200)",
        params![session_id],
    )
    .map_err(err)?;
    Ok(())
}

/// One reply's pull, as the Scene panel shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Pull {
    pub after_seq: i64,
    pub speaker_id: String,
    pub fired: Vec<Fired>,
}

/// The latest pulls in a session, newest first.
pub fn pulls(conn: &Connection, session_id: &str, limit: usize) -> Result<Vec<Pull>, String> {
    let mut stmt = conn
        .prepare("SELECT after_seq, speaker_id, fired FROM lore_fired WHERE session_id = ?1 ORDER BY id DESC LIMIT ?2")
        .map_err(err)?;
    let rows = stmt
        .query_map(params![session_id, limit as i64], |r| {
            let f: String = r.get(2)?;
            Ok(Pull { after_seq: r.get(0)?, speaker_id: r.get(1)?, fired: serde_json::from_str(&f).unwrap_or_default() })
        })
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    Ok(rows)
}

// ───────────────────────── what your character knows (K1) ─────────────────────────

/// One thing the chat log can mark, with what the player's character knows of it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Known {
    /// Words that mark it in a line (its title or name, and its keys).
    pub terms: Vec<String>,
    pub title: String,
    pub lines: Vec<KnownLine>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct KnownLine {
    pub text: String,
    /// How the character knows it, in a few words.
    pub how: String,
}

fn terms_of(title: &str, keys: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in std::iter::once(title.to_string()).chain(keys.iter().cloned()) {
        let t = t.trim().to_string();
        let lc = t.to_lowercase();
        let regex = t.starts_with('/') && t.len() > 2 && t[1..].contains('/');
        if t.chars().count() >= 3 && !regex && !out.iter().any(|o| o.to_lowercase() == lc) {
            out.push(t);
        }
    }
    out
}

/// Everything the player's character knows that a line can name (D-236):
/// lore from the books in play that their card could know (everyone's, their
/// own book's, their groups'), the world's entries, and what the story has
/// established in front of them. Held entries and GM-only entries never show;
/// a thing the character doesn't know isn't listed at all, so its mark can't
/// leak it. `who` is the player's character, or None when the player is just
/// a name (then only what everyone knows).
pub fn known_to_player(conn: &Connection, session_id: &str, cast: &[CardView], who: Option<&CardView>) -> Vec<Known> {
    let mut out: Vec<Known> = Vec::new();
    let mut add = |terms: Vec<String>, title: &str, line: KnownLine| {
        if terms.is_empty() || line.text.trim().is_empty() {
            return;
        }
        if let Some(k) = out.iter_mut().find(|k| k.title.eq_ignore_ascii_case(title)) {
            if !k.lines.iter().any(|l| l.text == line.text) {
                k.lines.push(line);
            }
            for t in terms {
                if !k.terms.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                    k.terms.push(t);
                }
            }
        } else {
            out.push(Known { terms, title: title.to_string(), lines: vec![line] });
        }
    };
    let (who_id, identity) = who.map(|c| (c.id.clone(), identity_text(c))).unwrap_or_default();
    let cut = |t: &str| -> String { t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(600).collect() };
    // The books in play, the bound world's among them: what everyone in a
    // world knows is "known in" it.
    for b in session_books(conn, session_id, cast, who.map(|c| c.id.as_str())) {
        for e in &b.entries {
            if !e.enabled || e.held {
                continue;
            }
            let Some(how) = knows(e, &who_id, &identity) else { continue };
            let how = if e.source.starts_with("world:") && how == "everyone here knows" {
                format!("known in {}", e.source_name)
            } else {
                how.replace("their own story", "your own story").replace("from their background", "from your background")
            };
            // An entry about someone also marks their name (B1d).
            let mut terms = terms_of(&e.title, &e.keys);
            for a in &e.about {
                for t in terms_of(&a.name, &[]) {
                    if !terms.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                        terms.push(t);
                    }
                }
            }
            add(terms, &e.title, KnownLine { text: cut(&e.text), how });
        }
    }
    // What the story has established: accepted and suggested facts said in the open,
    // and facts set backstage that this character was told.
    for f in crate::canon::facts(conn, session_id).unwrap_or_default() {
        if f.state == "shelved" || f.state == "denied" {
            continue;
        }
        if f.unsaid && !f.knows.iter().any(|k| *k == who_id || k == "pc") {
            continue;
        }
        let how = if f.unsaid {
            "only you know this".to_string()
        } else if f.state == "suggested" {
            "seen in this story (unconfirmed)".to_string()
        } else {
            "seen in this story".to_string()
        };
        add(terms_of(&f.subject, &[]), &f.subject, KnownLine { text: f.text.clone(), how });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn book() -> Value {
        json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Maud", "character_book": {"name": "Maud's book", "scan_depth": 2, "entries": [
            {"id": 0, "keys": ["ferry", "ferryman"], "name": "The ferry", "content": "Crosses only at low tide.", "enabled": true, "insertion_order": 5},
            {"id": 1, "keys": ["king"], "secondary_keys": ["crown"], "selective": true, "content": "King Alfred rules from Winchester.", "enabled": true, "insertion_order": 1},
            {"id": 2, "keys": [], "constant": true, "comment": "Weather", "content": "It always rains in Dunmere.", "enabled": true},
            {"id": 3, "keys": ["validator"], "name": "Continuity Validator", "content": "You are the narrator engine. Always check continuity. Never speak for {{user}}. Responses must be three paragraphs.", "enabled": true},
            {"id": 4, "keys": ["off"], "content": "Disabled entry.", "enabled": false},
            {"id": 5, "keys": ["pip"], "name": "Pip", "content": "A jester with a crooked hat.", "enabled": true}
        ]}}})
    }

    fn sample() -> Book {
        read_book(&book(), "maud", "Maud")
    }

    #[test]
    fn reads_keys_flags_and_order() {
        let b = sample();
        assert_eq!(b.scan_depth, 2);
        assert_eq!(b.entries.len(), 6);
        let ferry = &b.entries[0];
        assert_eq!(ferry.keys, vec!["ferry", "ferryman"]);
        assert_eq!(ferry.order, 5);
        assert!(b.entries[1].selective);
        assert_eq!(b.entries[1].secondary, vec!["crown"]);
        assert!(b.entries[2].constant);
        assert_eq!(b.entries[2].title, "Weather");
        assert!(!b.entries[4].enabled);
    }

    #[test]
    fn world_info_maps_read_too() {
        let wi = json!({"entries": {"7": {"uid": 7, "key": ["dock"], "keysecondary": [], "comment": "Docks", "content": "Smells of tar.", "disable": false, "order": 3}}});
        let b = read_book(&wi, "w", "W");
        assert_eq!(b.entries.len(), 1);
        assert_eq!(b.entries[0].uid, "7");
        assert_eq!(b.entries[0].keys, vec!["dock"]);
        assert!(b.entries[0].enabled);
        assert_eq!(b.scan_depth, SCAN_DEPTH);
    }

    #[test]
    fn instructions_are_held_by_default() {
        let b = sample();
        let v = &b.entries[3];
        assert_eq!(v.kind, "instruction");
        assert!(v.held);
        assert_eq!(b.entries[0].kind, "lore");
        assert!(!b.entries[0].held);
    }

    #[test]
    fn sheets_and_places_are_told_apart() {
        let sheet = Entry { text: "Name: Bram\nAge: 40\nAppearance: tall\nPersonality: dour".into(), ..Entry::default() };
        assert_eq!(sort_cpu(&sheet).0, "npc");
        let inn = Entry { title: "The Gull Inn".into(), text: "A low room by the water.".into(), ..Entry::default() };
        assert_eq!(sort_cpu(&inn).0, "place");
    }

    #[test]
    fn keys_match_whole_words_only() {
        assert!(names("we wait for the ferry.", "ferry"));
        assert!(!names("the ferryboat leaves", "ferry"));
        assert!(names("ask the ferryman", "ferryman"));
        assert!(!names("anything", "/any.*/"));
        assert!(names("king's road", "king's"));
    }

    #[test]
    fn activation_pulls_constant_keyed_and_present_in_order() {
        let b = sample();
        let got = activate(std::slice::from_ref(&b), &["Is the ferry running?", "older line"], &["Pip".into()], &[], "bram", "bram a sailor", 3000);
        let titles: Vec<&str> = got.iter().map(|(e, _)| e.title.as_str()).collect();
        assert_eq!(titles, vec!["Weather", "The ferry", "Pip"]);
        assert_eq!(got[1].1.why, "named: ferry");
        assert_eq!(got[2].1.why, "present: Pip");
        // Held and disabled entries never come, even when named.
        let none = activate(&[b], &["validator off"], &[], &[], "bram", "", 3000);
        assert!(none.iter().all(|(e, _)| e.title == "Weather"));
    }

    #[test]
    fn selective_entries_need_a_secondary_key() {
        let b = sample();
        let without = activate(std::slice::from_ref(&b), &["the king is near"], &[], &[], "x", "", 3000);
        assert!(!without.iter().any(|(e, _)| e.uid == "1"));
        let with = activate(&[b], &["the king takes the crown"], &[], &[], "x", "", 3000);
        assert!(with.iter().any(|(e, _)| e.uid == "1"));
    }

    #[test]
    fn scan_depth_limits_how_far_back_keys_are_read() {
        let b = sample();
        let got = activate(&[b], &["now", "then", "the ferry long ago"], &[], &[], "x", "", 3000);
        assert!(!got.iter().any(|(e, _)| e.uid == "0"), "the third line is past a scan depth of 2");
    }

    #[test]
    fn budget_keeps_the_first_entries() {
        let b = sample();
        let got = activate(&[b], &["the ferry and pip"], &[], &[], "x", "", 60);
        assert_eq!(got.len(), 1, "only the always-on entry fits");
    }

    #[test]
    fn who_knows_it_filters_the_speaker() {
        let mut b = sample();
        b.entries[0].known_to = vec!["knights".into()];
        b.entries[5].known_to = vec!["self".into()];
        let druid = activate(&[b.clone()], &["the ferry, pip"], &[], &[], "bram", "bram a druid of the grove", 3000);
        assert!(!druid.iter().any(|(e, _)| e.uid == "0" || e.uid == "5"));
        let knight = activate(&[b.clone()], &["the ferry, pip"], &[], &[], "bram", "sir bram, a knight of the realm", 3000);
        assert!(knight.iter().any(|(e, _)| e.uid == "0"));
        let maud = activate(&[b], &["the ferry, pip"], &[], &[], "maud", "maud", 3000);
        assert!(maud.iter().any(|(e, _)| e.uid == "5"), "her own book's self entries are hers");
    }

    #[test]
    fn gm_entries_reach_nobody() {
        let mut b = sample();
        b.entries[2].known_to = vec!["gm".into()];
        let got = activate(&[b], &["x"], &[], &[], "maud", "maud", 3000);
        assert!(got.is_empty());
    }

    #[test]
    fn groups_match_singular_and_plural() {
        assert!(in_group("a knight sworn to the king", "knights"));
        assert!(in_group("the knights of the vale", "knight"));
        assert!(!in_group("a knightly bearing", "knight"));
        assert!(in_group("one of the clergy here", "the clergy"));
    }

    #[test]
    fn render_names_each_entry_once() {
        let b = sample();
        let got = activate(&[b], &["ferry"], &[], &[], "x", "", 3000);
        let s = render(&got);
        assert!(s.contains("## Lore"));
        assert!(s.contains("- The ferry: Crosses only at low tide."));
        assert_eq!(render(&[]), "");
    }

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE chat_session (id TEXT PRIMARY KEY);").unwrap();
        conn.execute_batch(SCHEMA_LORE).unwrap();
        conn.execute_batch(SCHEMA_BOOKS).unwrap();
        conn
    }

    #[test]
    fn sorts_store_propose_accept_and_dismiss() {
        let conn = db();
        let proposed = Sort { kind: "lore".into(), known_to: vec!["Knights".into(), "".into()], held: false, state: "proposed".into(), by: "kyma".into(), why: "court lore".into() };
        set_sort(&conn, Own::Character("maud"), "0", &proposed).unwrap();
        let mut b = sample();
        apply_sorts(&mut b, &sorts(&conn, Own::Character("maud")).unwrap());
        assert_eq!(b.entries[0].sorted, "proposed");
        assert_eq!(b.entries[0].known_to, vec!["everyone"], "a proposal changes nothing in play");
        accept_sort(&conn, Own::Character("maud"), "0").unwrap();
        let mut b = sample();
        apply_sorts(&mut b, &sorts(&conn, Own::Character("maud")).unwrap());
        assert_eq!(b.entries[0].sorted, "accepted");
        assert_eq!(b.entries[0].known_to, vec!["knights"]);
        assert!(accept_sort(&conn, Own::Character("maud"), "0").is_err());
        // Letting a held instruction through.
        set_sort(&conn, Own::Character("maud"), "3", &Sort { kind: "instruction".into(), known_to: vec![], held: false, state: "accepted".into(), by: "you".into(), why: String::new() }).unwrap();
        let mut b = sample();
        apply_sorts(&mut b, &sorts(&conn, Own::Character("maud")).unwrap());
        assert!(!b.entries[3].held);
        // A proposal to hold holds at once; setting it aside lets it go.
        set_sort(&conn, Own::Character("maud"), "5", &Sort { kind: "lore".into(), known_to: vec![], held: true, state: "proposed".into(), by: "kyma".into(), why: String::new() }).unwrap();
        let mut b = sample();
        apply_sorts(&mut b, &sorts(&conn, Own::Character("maud")).unwrap());
        assert!(b.entries[5].held);
        dismiss_sort(&conn, Own::Character("maud"), "5").unwrap();
        let mut b = sample();
        apply_sorts(&mut b, &sorts(&conn, Own::Character("maud")).unwrap());
        assert!(!b.entries[5].held);
        assert!(set_sort(&conn, Own::Character("maud"), "0", &Sort { kind: "spell".into(), ..proposed }).is_err());
    }

    #[test]
    fn pulls_are_recorded_newest_first() {
        let conn = db();
        conn.execute("INSERT INTO chat_session (id) VALUES ('s')", []).unwrap();
        record(&conn, "s", 3, "maud", &[]).unwrap();
        let f = Fired { uid: "0".into(), source: "maud".into(), source_name: "Maud".into(), title: "The ferry".into(), why: "named: ferry".into() };
        record(&conn, "s", 5, "bram", std::slice::from_ref(&f)).unwrap();
        let p = pulls(&conn, "s", 10).unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].after_seq, 5);
        assert_eq!(p[0].fired, vec![f]);
        assert!(p[1].fired.is_empty());
    }

    #[test]
    fn terms_skip_short_words_and_regexes() {
        assert_eq!(terms_of("King Alfred", &["alfred".into(), "ok".into(), "/al.*/".into(), "King Alfred".into()]), vec!["King Alfred", "alfred"]);
    }

    fn library_with(cards: &[Value]) -> (Connection, Vec<String>) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let mut ids = Vec::new();
        for c in cards {
            let text = c.to_string();
            let parsed = crate::library::parse_card(text.clone(), "json", "c.json".into(), text.into_bytes(), None).unwrap();
            ids.push(crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone());
        }
        (conn, ids)
    }

    /// Make `of` a version of `parent` the way an edit does: a new row whose
    /// parent is the old one, the old one superseded.
    fn version_of(conn: &Connection, parent: &str, of: &str) {
        conn.execute("UPDATE character SET parent_id = ?1 WHERE id = ?2", params![parent, of]).unwrap();
        conn.execute("UPDATE character SET status = 'superseded' WHERE id = ?1", params![parent]).unwrap();
    }

    #[test]
    fn the_old_sorts_carry_over_into_the_book_overlay() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE chat_session (id TEXT PRIMARY KEY);").unwrap();
        conn.execute_batch(SCHEMA_LORE).unwrap();
        conn.execute(
            "INSERT INTO lore_sort (character_id, uid, kind, known_to, held, state, by, why, updated_at) VALUES ('maud', '3', 'lore', '[\"knights\"]', 0, 'accepted', 'you', 'set by you', 'then')",
            [],
        )
        .unwrap();
        conn.execute_batch(SCHEMA_BOOKS).unwrap();
        let s = sorts(&conn, Own::Character("maud")).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].0.as_str(), s[0].1.known_to.clone(), s[0].1.state.as_str()), ("3", vec!["knights".to_string()], "accepted"));
        assert!(sorts(&conn, Own::World("maud")).unwrap().is_empty(), "a world's sorts are its own");
    }

    #[test]
    fn a_new_version_keeps_the_sorts_its_line_accepted_and_can_set_its_own() {
        let maud = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Maud", "description": "A ferrywoman.", "character_book": {"entries": [
            {"id": 0, "keys": ["ferry"], "name": "The ferry", "content": "Crosses only at low tide.", "enabled": true},
            {"id": 1, "keys": ["vault"], "name": "The vault", "content": "Under the customs house.", "enabled": true}
        ]}}});
        let maud2 = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Maud Later", "description": "A ferrywoman, older now.", "character_book": maud["data"]["character_book"].clone()}});
        let (conn, ids) = library_with(&[maud, maud2]);
        let (v1, v2) = (ids[0].as_str(), ids[1].as_str());
        let set = |own, uid: &str, known: &str, state: &str| {
            set_sort(&conn, own, uid, &Sort { kind: "lore".into(), known_to: vec![known.into()], held: false, state: state.into(), by: "you".into(), why: String::new() }).unwrap()
        };
        set(Own::Character(v1), "0", "gm", "accepted");
        set(Own::Character(v1), "1", "knights", "proposed");
        // Before it's a version, the second row is its own character: nothing carries.
        assert!(card_book(&conn, v2).unwrap().unwrap().entries.iter().all(|e| e.sorted == "cpu"));
        version_of(&conn, v1, v2);
        let b = card_book(&conn, v2).unwrap().unwrap();
        assert_eq!(b.entries[0].known_to, vec!["gm"], "the accepted sort follows the line");
        assert_eq!(b.entries[1].sorted, "cpu", "a proposal stays with the version it was made on");
        set(Own::Character(v2), "0", "everyone", "accepted");
        assert_eq!(card_book(&conn, v2).unwrap().unwrap().entries[0].known_to, vec!["everyone"]);
        assert_eq!(card_book(&conn, v1).unwrap().unwrap().entries[0].known_to, vec!["gm"], "the older version keeps its own");
    }

    /// A session in a world with three entries: one for everyone, one only
    /// the clergy know, one keyed that a GM hid.
    fn world_session() -> (Connection, String, String, String) {
        let maud = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Maud", "description": "A ferrywoman."}});
        let (conn, ids) = library_with(&[maud]);
        let s = crate::chat::create_session(&conn, &ids, None, "Ada").unwrap();
        let w = crate::world::new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        let mut edit = crate::world::get(&conn, &w.id).unwrap();
        let entry = |id: &str, title: &str, text: &str, keys: &[&str]| crate::world::Entry {
            id: id.into(),
            kind: "history".into(),
            title: title.into(),
            text: text.into(),
            origin: "desk".into(),
            keys: keys.iter().map(|k| k.to_string()).collect(),
            ..Default::default()
        };
        edit.entries = vec![
            entry("tide", "The tide", "It turns at the bell.", &[]),
            entry("vigil", "The Vigil", "The drowned god's watchers; only priests know their names.", &[]),
            entry("lamp", "The lamp", "The Drowned Lamp lies under Harrowmere.", &["drowned lamp", "lamp"]),
        ];
        crate::world::save(&conn, edit).unwrap();
        crate::world::bind(&conn, &s.id, Some(&w.id)).unwrap();
        set_sort(&conn, Own::World(&w.id), "vigil", &Sort { kind: "lore".into(), known_to: vec!["clergy".into()], held: false, state: "accepted".into(), by: "you".into(), why: String::new() }).unwrap();
        set_sort(&conn, Own::World(&w.id), "lamp", &Sort { kind: "lore".into(), known_to: vec!["gm".into()], held: false, state: "accepted".into(), by: "you".into(), why: String::new() }).unwrap();
        (conn, s.id, w.id, ids[0].clone())
    }

    #[test]
    fn a_worlds_lore_reaches_only_who_could_know_it_and_is_recorded() {
        let (conn, sid, wid, maud_id) = world_session();
        let cast = crate::chat::cast_cards(&conn, &sid).unwrap();
        let maud = cast.iter().find(|c| c.id == maud_id).unwrap();
        let history = vec![];
        let (lane, fired) = lane_for(&conn, &sid, &cast, maud, &history);
        assert!(lane.contains("- The tide: It turns at the bell."), "{lane}");
        assert!(!lane.contains("Vigil"), "Maud's card says nothing of the clergy: {lane}");
        assert!(!lane.contains("Harrowmere"), "a GM-only world entry reaches no voice: {lane}");
        assert!(fired.iter().any(|f| f.source == format!("world:{wid}") && f.source_name == "Saltmarsh" && f.title == "The tide"));
        // The keys the world was given are in its version, and fire by key once the GM lets the lamp out.
        set_sort(&conn, Own::World(&wid), "lamp", &Sort { kind: "lore".into(), known_to: vec![], held: false, state: "accepted".into(), by: "you".into(), why: String::new() }).unwrap();
        let book = bound_world_book(&conn, &sid).unwrap();
        let lamp = book.entries.iter().find(|e| e.uid == "lamp").unwrap();
        assert_eq!(lamp.keys, vec!["drowned lamp", "lamp"]);
        let pulled = activate(&[book], &["Where is the lamp?"], &[], &[], &maud_id, "", LANE_CHARS);
        assert!(pulled.iter().any(|(e, f)| e.uid == "lamp" && f.why == "always on"), "three entries: a small world is always on");
    }

    #[test]
    fn the_hover_knows_a_world_by_name_and_leaves_its_secrets_unmarked() {
        let (conn, sid, _, maud_id) = world_session();
        let cast = crate::chat::cast_cards(&conn, &sid).unwrap();
        let maud = cast.iter().find(|c| c.id == maud_id).unwrap();
        let known = known_to_player(&conn, &sid, &cast, Some(maud));
        let tide = known.iter().find(|k| k.title == "The tide").unwrap();
        assert_eq!(tide.lines[0].how, "known in Saltmarsh");
        assert!(known.iter().all(|k| k.title != "The Vigil" && k.title != "The lamp"), "{known:?}");
    }

    /// Maud's book has an entry on Bram nobody names; Bram has two versions.
    fn debt_library() -> (Connection, String, String, String) {
        let maud = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Maud", "description": "A ferrywoman.", "character_book": {"entries": [
            {"id": 0, "keys": ["ledger"], "name": "The debt", "content": "The boatman owes her for three crossings.", "enabled": true}
        ]}}});
        let bram = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Bram", "description": "A sailor."}});
        let bram2 = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Bram the Boatman", "description": "A sailor, older now."}});
        let (conn, ids) = library_with(&[maud, bram, bram2]);
        (conn, ids[0].clone(), ids[1].clone(), ids[2].clone())
    }

    #[test]
    fn an_entry_about_someone_comes_in_when_they_are_present_in_any_version() {
        let (conn, maud, bram1, bram2) = debt_library();
        assert!(link_about(&conn, Own::Character(&maud), "0", "spell", &bram1).is_err(), "only library kinds");
        assert!(link_about(&conn, Own::Character(&maud), "0", "item", "gone").is_err(), "only what's in the library");
        link_about(&conn, Own::Character(&maud), "0", "character", &bram1).unwrap();
        link_about(&conn, Own::Character(&maud), "0", "character", &bram1).unwrap();
        // Bram is edited: the link was made on his line, so it holds.
        version_of(&conn, &bram1, &bram2);
        let b = card_book(&conn, &maud).unwrap().unwrap();
        assert_eq!(b.entries[0].about, vec![About { kind: "character".into(), id: bram1.clone(), name: "Bram the Boatman".into() }], "linked once, named as he is now");
        let s = crate::chat::create_session(&conn, &[maud.clone(), bram2.clone()], None, "Kit").unwrap();
        let cast = crate::chat::cast_cards(&conn, &s.id).unwrap();
        let speaker = cast.iter().find(|c| c.id == maud).unwrap();
        let (lane, fired) = lane_for(&conn, &s.id, &cast, speaker, &[]);
        assert!(lane.contains("owes her for three crossings"), "{lane}");
        assert_eq!(fired[0].why, "present: Bram the Boatman");
        // Lore about Bram, asked from either version, finds it in Maud's book.
        for id in [&bram1, &bram2] {
            let found = about(&conn, "character", id).unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!((found[0].owner_kind.as_str(), found[0].owner_id.as_str(), found[0].owner_name.as_str(), found[0].entry.title.as_str()), ("character", maud.as_str(), "Maud", "The debt"));
        }
        // The hover knows the entry by Bram's name too.
        let known = known_to_player(&conn, &s.id, &cast, None);
        assert!(known.iter().any(|k| k.title == "The debt" && k.terms.iter().any(|t| t == "Bram the Boatman")), "{known:?}");
        // Unlinked from a later version of Maud, it's gone from the whole line.
        unlink_about(&conn, Own::Character(&maud), "0", "character", &bram2).unwrap();
        assert!(about(&conn, "character", &bram2).unwrap().is_empty());
        let (lane, _) = lane_for(&conn, &s.id, &cast, speaker, &[]);
        assert!(lane.is_empty(), "nothing names the ledger: {lane}");
    }

    #[test]
    fn a_link_follows_the_books_owner_to_its_next_version() {
        let (conn, maud, bram1, _) = debt_library();
        link_about(&conn, Own::Character(&maud), "0", "character", &bram1).unwrap();
        let maud_v2 = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Maud Retired", "description": "A ferrywoman, retired.", "character_book": {"entries": [
            {"id": 0, "keys": ["ledger"], "name": "The debt", "content": "The boatman owes her for three crossings.", "enabled": true}
        ]}}}).to_string();
        let parsed = crate::library::parse_card(maud_v2.clone(), "json", "m2.json".into(), maud_v2.into_bytes(), None).unwrap();
        let v2 = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
        version_of(&conn, &maud, &v2);
        assert_eq!(card_book(&conn, &v2).unwrap().unwrap().entries[0].about.len(), 1, "the new version keeps its line's links");
        let found = about(&conn, "character", &bram1).unwrap();
        assert_eq!(found[0].owner_id, v2, "Lore about Bram points at Maud as she is now");
        // Every book and every target is offered for Link lore…
        let books = all_books(&conn);
        assert_eq!(books.iter().map(|b| b.owner_id.as_str()).collect::<Vec<_>>(), vec![v2.as_str()], "only current versions with a book");
        let targets = link_targets(&conn);
        assert!(targets.iter().any(|t| t.kind == "character" && t.name == "Bram"));
        assert!(!targets.iter().any(|t| t.id == maud), "an older version isn't offered");
    }

    #[test]
    fn a_cards_book_reaches_the_speaker_in_a_real_session() {
        let maud = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Maud", "description": "A ferrywoman.",
            "character_book": {"entries": [
                {"id": 0, "keys": ["ferry"], "content": "Crosses only at low tide.", "enabled": true},
                {"id": 1, "keys": ["rule"], "name": "House rules", "content": "You are the narrator engine. Always write three paragraphs. Never speak for {{user}}.", "enabled": true}
            ]}}});
        let bram = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Bram", "description": "A sailor."}});
        let (conn, ids) = library_with(&[maud, bram]);
        let s = crate::chat::create_session(&conn, &ids, None, "Kit").unwrap();
        let cast = crate::chat::cast_cards(&conn, &s.id).unwrap();
        let bram = cast.iter().find(|c| c.name == "Bram").unwrap();
        let line = ChatMessage {
            id: "m1".into(), seq: 1, kind: "pc".into(), character_id: None, content: "When does the ferry run? What's the rule?".into(),
            created_at: String::new(), event_seq: None, edited: false, beat: None, test: false, turn: None,
        };
        let (lane, fired) = lane_for(&conn, &s.id, &cast, bram, std::slice::from_ref(&line));
        assert!(lane.contains("Crosses only at low tide."), "Maud's book reaches Bram: {lane}");
        assert!(!lane.contains("narrator engine"), "the instruction entry is held");
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].why, "named: ferry");
        assert_eq!(fired[0].source_name, "Maud");
        // Knowing it: the player (no character of their own) knows what everyone knows.
        let known = known_to_player(&conn, &s.id, &cast, None);
        assert!(known.iter().any(|k| k.terms.iter().any(|t| t == "ferry")));
        assert!(!known.iter().any(|k| k.title == "House rules"), "held entries never show");
    }

    #[test]
    fn known_to_player_tells_the_canon_the_story_settled_in_front_of_the_pc() {
        let kit = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Kit", "description": "A watch-woman and knight."}});
        let maud = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Maud", "description": "A ferrywoman.", "character_book": {"entries": [
            {"id": 0, "keys": ["ferry"], "name": "The ferry", "content": "Crosses only at low tide.", "enabled": true}
        ]}}});
        let (conn, ids) = library_with(&[maud]);
        let kit_text = kit.to_string();
        let parsed = crate::library::parse_card(kit_text.clone(), "json", "Kit.json".into(), kit_text.into_bytes(), None).unwrap();
        let kit_id = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
        let s = crate::chat::create_session(&conn, &ids, None, "Ada").unwrap();
        crate::chat::set_player(&conn, &s.id, Some(&kit_id)).unwrap();
        let pc = crate::chat::card(&conn, &kit_id).unwrap().unwrap();
        let (_accepted, _suggested, shelved, denied, _secret, _other) = {
            (
                crate::canon::add(&conn, &s.id, "The ferry", "thing", "It crosses at low tide only, never earlier.", "accepted", "npc", None, None).unwrap(),
                crate::canon::add(&conn, &s.id, "The dwarf", "person", "He owes Maud a season.", "suggested", "npc", None, None).unwrap(),
                crate::canon::add(&conn, &s.id, "The buried bell", "thing", "Reclaimed years ago.", "shelved", "npc", None, None).unwrap(),
                crate::canon::add(&conn, &s.id, "The sea dragon", "thing", "Seen at the quay.", "denied", "npc", None, None).unwrap(),
                crate::canon::add(&conn, &s.id, "Maud", "person", "Maud is Hesper, the priestess.", "accepted", "gm", None, None).unwrap(),
                crate::canon::add(&conn, &s.id, "The vault", "place", "Under the customs house.", "accepted", "gm", None, None).unwrap(),
            )
        };
        // Backstage secrets: told to Kit (or nobody), never said in play.
        conn.execute("UPDATE canon_fact SET unsaid = 1, knows = ?2 WHERE id = ?1", rusqlite::params![_secret, serde_json::json!([kit_id]).to_string()]).unwrap();
        conn.execute("UPDATE canon_fact SET unsaid = 1, knows = '[]' WHERE id = ?1", rusqlite::params![_other]).unwrap();
        let _ = (&shelved, &denied);
        let cast = crate::chat::cast_cards(&conn, &s.id).unwrap();
        let known = known_to_player(&conn, &s.id, &cast, Some(&pc));
        // What was said in the open: accepted and suggested facts, in their own words.
        let ferry = known.iter().find(|k| k.title == "The ferry").unwrap();
        assert!(ferry.lines.iter().any(|l| l.how == "seen in this story" && l.text == "It crosses at low tide only, never earlier."), "{ferry:?}");
        assert!(ferry.lines.iter().any(|l| l.how == "everyone here knows"), "the book's entry stands beside the fact: {ferry:?}");
        let dwarf = known.iter().find(|k| k.title == "The dwarf").unwrap();
        assert!(dwarf.lines.iter().any(|l| l.how == "seen in this story (unconfirmed)"), "{dwarf:?}");
        // A GM-only fact Kit was told behind the scenes: only Kit draws on it.
        let secret = known.iter().find(|k| k.title == "Maud").unwrap();
        assert!(secret.lines.iter().any(|l| l.how == "only you know this"), "{secret:?}");
        // Never: what the story shelved or denied, or a secret nobody knows.
        assert!(known.iter().find(|k| k.title == "The buried bell").is_none());
        assert!(known.iter().find(|k| k.title == "The sea dragon").is_none());
        assert!(known.iter().find(|k| k.title == "The vault").is_none());
        // With no character of their own the player sees only what everyone knows.
        let known = known_to_player(&conn, &s.id, &cast, None);
        assert!(known.iter().any(|k| k.title == "The ferry"));
        assert!(known.iter().find(|k| k.title == "Maud").is_none(), "an unsaid fact only Kit was told isn't the mute player's: {known:?}");
    }
}
