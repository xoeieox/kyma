//! Character library — the global roster behind Play home.
//!
//! Characters are global entities, independent of worlds (ruling 10-07).
//! Imports are verbatim-first (SILLYTAVERN-CARDS doctrine): every row keeps
//! the original file bytes and the card JSON text exactly as received; the
//! Kyma view (`CardView`) is derived at read time and never written back.
//! Library metadata (favourite, "I like to play", flags, the "new" ring)
//! lives in its own tables and never touches the card.
//!
//! Format sniff follows SillyTavern's order: `spec` present → V2/V3 envelope;
//! else `name` → V1 flat card; else `char_name` → legacy gradio/Pygmalion.
//! PNG cards carry the JSON as base64 in a `tEXt` chunk: `ccv3` is preferred
//! over `chara`, keywords matched case-insensitively.
//!
//! Pure functions here; Tauri commands live in `commands/library.rs`.

use base64::Engine as _;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use crate::schema::{Do, Schema, Step};

/// Same per-file cap as the slice1 card importer.
pub const MAX_CARD_BYTES: u64 = 10 * 1024 * 1024;

pub struct LibraryState {
    pub db: Mutex<Connection>,
}

// ───────────────────────── schema ─────────────────────────

const LIBRARY_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS character (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    creator TEXT NOT NULL DEFAULT '',
    character_version TEXT NOT NULL DEFAULT '',
    spec TEXT NOT NULL,
    card_json TEXT NOT NULL,
    source_format TEXT NOT NULL,
    source_name TEXT NOT NULL,
    source_bytes BLOB NOT NULL,
    source_sha256 TEXT NOT NULL,
    portrait_mime TEXT,
    parent_id TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS character_name_creator ON character(name, creator);
CREATE TABLE IF NOT EXISTS character_library (
    character_id TEXT PRIMARY KEY REFERENCES character(id),
    favorite INTEGER NOT NULL DEFAULT 0,
    like_to_play INTEGER NOT NULL DEFAULT 0,
    is_new INTEGER NOT NULL DEFAULT 1,
    sessions_played INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS flag (
    id TEXT PRIMARY KEY,
    label TEXT NOT NULL,
    icon TEXT NOT NULL DEFAULT '⚑',
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS character_flag (
    character_id TEXT NOT NULL,
    flag_id TEXT NOT NULL,
    PRIMARY KEY (character_id, flag_id)
);
"#;

/// A character the story brought in is saved with the session that did it. The
/// row sits on the character's first version; later versions follow the line.
pub const SCHEMA_ORIGIN: &str = r#"
CREATE TABLE IF NOT EXISTS character_origin (
    character_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    session_title TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);
"#;

pub fn init_library_db(app_data_dir: &Path, schemas: &[&Schema]) -> Connection {
    fs::create_dir_all(app_data_dir).expect("Failed to create app data directory");
    let conn = Connection::open(app_data_dir.join("library.db")).expect("Failed to open library.db");
    migrate(&conn, schemas).expect("Failed to migrate library.db");
    conn
}

/// Bring the library up to date: the engine's tables first, then each loaded
/// mod's and the app's, as the host lists them (split S8, `engine::schema`).
pub fn migrate(conn: &Connection, schemas: &[&Schema]) -> Result<(), String> {
    crate::schema::migrate(conn, schemas)
}

/// The engine's own tables. Each step keeps its number from the old single
/// history; steps 5 to 8, 12 to 14, 17 to 19, 22, 23, 26, 27 and 31 moved to
/// the mod or app that owns their tables.
pub static SCHEMA: Schema = Schema {
    owner: "engine",
    steps: &[
        Step { legacy: 1, does: Do::Sql(LIBRARY_SCHEMA) },
        Step { legacy: 2, does: Do::Sql(crate::chat::CHAT_SCHEMA) },
        Step { legacy: 3, does: Do::Sql(crate::chat::CHAT_SCHEMA_V3) },
        Step { legacy: 4, does: Do::Sql(crate::chat::CHAT_SCHEMA_V4) },
        Step { legacy: 9, does: Do::Sql(crate::scenes::SCENES_SCHEMA) },
        Step { legacy: 10, does: Do::Sql(crate::scenes::SCENES_SCHEMA_V10) },
        Step { legacy: 11, does: Do::Sql(crate::scenes::SCENES_SCHEMA_V11) },
        Step { legacy: 15, does: Do::Sql(crate::things::THINGS_SCHEMA_V15) },
        Step { legacy: 16, does: Do::Sql("ALTER TABLE chat_session ADD COLUMN pc_id TEXT;") },
        // Session canon (D-070 to D-089).
        Step { legacy: 20, does: Do::Sql(crate::canon::SCHEMA_V20) },
        // Summaries of lines out of the model's view (D-070).
        Step { legacy: 21, does: Do::Sql(crate::compaction::SCHEMA_V21) },
        // Turn beats: a player line's reading into said, done and thought.
        Step { legacy: 24, does: Do::Run(turn_v24) },
        // Which model voiced each reply; setup options; seat bindings and a
        // session's own pick (REASONING-LIFECYCLE r1-r3, D-123 to D-136).
        Step { legacy: 25, does: Do::Sql(crate::replies::SCHEMA_V25) },
        // Kyma's settings the engine checks: the gated tiers' opt-in (adult overlay).
        Step { legacy: 28, does: Do::Sql(crate::engine::settings::SCHEMA_V28) },
        // A character's details: canonical, pack and its own fields (D-189).
        Step { legacy: 29, does: Do::Sql(crate::engine::fields::SCHEMA_V29) },
        // Monster kinds: words, variants and per-mod facets (r3, Erah 10-22).
        Step { legacy: 30, does: Do::Sql(crate::engine::kinds::SCHEMA_V30) },
        // Table authority (D-177): every forced claim, and whose seat forced it.
        Step { legacy: 32, does: Do::Sql(crate::gate::SCHEMA_V32) },
        // Worlds made in Create: center, axis, wheel and versions (D-205).
        Step { legacy: 0, does: Do::Sql(crate::world::SCHEMA_WORLDS) },
        // Kyma's world conversation, and stories played in a world version (W2, W5).
        Step { legacy: 0, does: Do::Sql(crate::world::SCHEMA_WORLDS_PLAY) },
        // Monster kinds are species too: mindless default, life cycle, culture pointers, adult floor (D-297, D-298).
        Step { legacy: 0, does: Do::Run(crate::engine::kinds::species_step) },
        // Lore in play: how lorebook entries are sorted, and what each reply pulled (L1, L2).
        Step { legacy: 0, does: Do::Sql(crate::lore::SCHEMA_LORE) },
        // One sort overlay for every book owner (B1): characters (following the version line) and worlds.
        Step { legacy: 0, does: Do::Sql(crate::lore::SCHEMA_BOOKS) },
        // Where a character was met: the session that brought them into the story (D-294).
        Step { legacy: 0, does: Do::Sql(SCHEMA_ORIGIN) },
        // Keeping sessions: Trash, stars and My order (D-249, D-251, D-255).
        Step { legacy: 0, does: Do::Run(crate::chat::schema_session_keep) },
        // Branch: where a session came from, kept on the branch (D-250).
        Step { legacy: 0, does: Do::Run(crate::branch::schema_session_branch) },
        // Agent to character: each recompile check on record (D-317).
        Step { legacy: 0, does: Do::Sql(crate::agent::SCHEMA_AGENT) },
        // Agent to character: carry-over choice per agent and held state (D-313, R6).
        Step { legacy: 0, does: Do::Sql(crate::agent::SCHEMA_AGENT_LINK) },
        // The plugin seam: what each plugin handed back (D-316).
        Step { legacy: 0, does: Do::Sql(crate::seam::SCHEMA_SEAM) },
        // The showing of a hold consumes (REVIEW-D 4.1): openings count here,
        // never in `held_state` itself.
        Step { legacy: 0, does: Do::Sql(crate::agent::SCHEMA_HOLD_SHOWING) },
        // The carry-over decision waits at the fork (REVIEW-D 4.3).
        Step { legacy: 0, does: Do::Sql(crate::agent::SCHEMA_CARRY_ASK) },
        // Parts bin (F1): the met-in-play generations the story brought in are
        // deliberately unfinished parts, so their roots land in the bin.
        // Archive (F5): the two columns the archive stamps and the restore reads.
        // Both append at the END of the engine list on purpose. The migration is
        // position-based: an owner's recorded version is how many of its steps have
        // run, and only steps at or above that index run, so a new step re-runs on
        // an existing library only when it sits at or above that library's recorded
        // engine version (30 for a pre-branch library). Bundle 1 inserted these
        // beside SCHEMA_ORIGIN (index 23/24), below the version-30 mark, so a real
        // library skipped them: its met roots never flipped and the archive columns
        // never landed. Appended here they run on every library, old and new.
        Step { legacy: 0, does: Do::Run(met_roots_to_pending) },
        Step { legacy: 0, does: Do::Run(archive_columns) },
    ],
};

/// The first cut of step 24 never set the version, so a library that already
/// has the column only gets stamped.
fn turn_v24(conn: &Connection) -> Result<(), String> {
    let has_turn: bool = conn
        .query_row("SELECT COUNT(*) FROM pragma_table_info('chat_message') WHERE name = 'turn'", [], |r| r.get::<_, i64>(0))
        .map_err(|e| e.to_string())?
        > 0;
    if !has_turn {
        conn.execute_batch(crate::turn::SCHEMA_V24).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Parts bin (F1): every met-in-play root the story brought in is a
/// deliberately unfinished part, so it lands in the bin as `pending` instead
/// of the roster. One engine-owned step, idempotent: a flipped row is
/// `pending`, which the IN clause excludes on a re-run, so a second pass
/// matches nothing. Already-edited (superseded) roots flip too, so the
/// "finished elsewhere" badge has its population. Adopted children (active
/// descendants of a binned root) keep their own status, and WWN-style rows
/// carry no origin row, so neither is touched. `dismissed` is never touched.
fn met_roots_to_pending(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "UPDATE character SET status = 'pending'
         WHERE id IN (SELECT character_id FROM character_origin) AND status IN ('active', 'superseded')",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Archive (F5): the two columns the archive stamps (`archived_at`, when the
/// row was set aside) and the restore reads back (`prior_status`, what the row
/// was before). Add-if-missing, so a library that already has them is left be.
fn archive_columns(conn: &Connection) -> Result<(), String> {
    for (col, ty) in [("archived_at", "TEXT"), ("prior_status", "TEXT")] {
        let has: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_table_info('character') WHERE name = ?1", params![col], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if has == 0 {
            conn.execute_batch(&format!("ALTER TABLE character ADD COLUMN {col} {ty};")).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// ───────────────────────── parsing ─────────────────────────

/// A card read from a source, before it touches the database.
#[derive(Debug, Clone)]
pub struct ParsedCard {
    pub spec: String,
    /// The card JSON text exactly as received (decoded from PNG if needed).
    pub card_json: String,
    pub name: String,
    pub creator: String,
    pub character_version: String,
    pub source_format: &'static str,
    pub source_name: String,
    pub source_bytes: Vec<u8>,
    pub source_sha256: String,
    pub portrait_mime: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SourceKind {
    Png,
    Json,
    Charx,
    Unsupported,
}

pub fn source_kind(path: &Path) -> SourceKind {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => SourceKind::Png,
        Some("json") => SourceKind::Json,
        Some("charx") => SourceKind::Charx,
        _ => SourceKind::Unsupported,
    }
}

/// Text chunks of a PNG, keyword lowercased. Errors only on a non-PNG.
pub fn png_text_chunks(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    const SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 8 || &bytes[..8] != SIG {
        return Err("not a PNG file".to_string());
    }
    let mut out = Vec::new();
    let mut i = 8usize;
    while i + 8 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]) as usize;
        let kind = &bytes[i + 4..i + 8];
        let start = i + 8;
        let end = match start.checked_add(len) {
            Some(e) if e <= bytes.len() => e,
            _ => break, // truncated chunk: keep what we have
        };
        if kind == b"tEXt" {
            let data = &bytes[start..end];
            if let Some(nul) = data.iter().position(|b| *b == 0) {
                let key = String::from_utf8_lossy(&data[..nul]).to_ascii_lowercase();
                out.push((key, data[nul + 1..].to_vec()));
            }
        }
        if kind == b"IEND" {
            break;
        }
        i = end + 4; // skip CRC
    }
    Ok(out)
}

/// Pull the card JSON text out of a PNG: `ccv3` first, else `chara`.
pub fn card_json_from_png(bytes: &[u8]) -> Result<String, String> {
    let chunks = png_text_chunks(bytes)?;
    let pick = |k: &str| chunks.iter().find(|(key, _)| key == k).map(|(_, v)| v);
    let payload = pick("ccv3")
        .or_else(|| pick("chara"))
        .ok_or_else(|| "no character data inside".to_string())?;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(payload.iter().copied().filter(|b| !b.is_ascii_whitespace()).collect::<Vec<_>>())
        .map_err(|_| "the character data isn't valid base64".to_string())?;
    String::from_utf8(raw).map_err(|_| "the character data isn't UTF-8 text".to_string())
}

fn str_at<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The object the view reads fields from, plus the spec label.
/// V2/V3 → `data`; V1 → the card itself; legacy → the card (mapped names).
pub(crate) fn card_body(card: &Value) -> Result<(String, &Value), String> {
    if let Some(spec) = card.get("spec").and_then(Value::as_str) {
        let data = card
            .get("data")
            .filter(|d| d.is_object())
            .ok_or_else(|| format!("{spec} card has no data object"))?;
        return Ok((spec.to_string(), data));
    }
    if card.get("name").is_some() {
        return Ok(("chara_card_v1".to_string(), card));
    }
    if card.get("char_name").is_some() {
        return Ok(("legacy".to_string(), card));
    }
    Err("no character data inside".to_string())
}

/// Parse card JSON text (from any source) into a [`ParsedCard`].
pub fn parse_card(
    card_json: String,
    source_format: &'static str,
    source_name: String,
    source_bytes: Vec<u8>,
    portrait_mime: Option<&'static str>,
) -> Result<ParsedCard, String> {
    let card: Value =
        serde_json::from_str(&card_json).map_err(|_| "the character data isn't valid JSON".to_string())?;
    if !card.is_object() {
        return Err("the character data isn't a JSON object".to_string());
    }
    let (spec, body) = card_body(&card)?;
    if spec != "chara_card_v2" && spec != "chara_card_v3" && spec != "chara_card_v1" && spec != "legacy" {
        return Err(format!("unsupported card format {spec:?}"));
    }
    let name = if spec == "legacy" { str_at(body, "char_name") } else { str_at(body, "name") };
    if name.trim().is_empty() {
        return Err("the card has no name".to_string());
    }
    let mut hasher = Sha256::new();
    hasher.update(&source_bytes);
    Ok(ParsedCard {
        name: name.trim().to_string(),
        creator: str_at(body, "creator").trim().to_string(),
        character_version: str_at(body, "character_version").to_string(),
        spec,
        card_json,
        source_format,
        source_name,
        source_sha256: hasher.finalize().iter().map(|b| format!("{b:02x}")).collect(),
        source_bytes,
        portrait_mime,
    })
}

/// Read and parse one file. CharX is reported as not supported yet.
pub fn parse_file(path: &Path) -> Result<ParsedCard, String> {
    use std::io::Read as _;
    let file_name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let kind = source_kind(path);
    if kind == SourceKind::Charx {
        return Err("CharX files aren't supported yet".to_string());
    }
    if kind == SourceKind::Unsupported {
        return Err("not a PNG, JSON or CharX file".to_string());
    }
    let file = fs::File::open(path).map_err(|e| format!("can't open it ({e})"))?;
    let mut bytes = Vec::new();
    file.take(MAX_CARD_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("can't read it ({e})"))?;
    if bytes.len() as u64 > MAX_CARD_BYTES {
        return Err(format!("it's larger than {} MB", MAX_CARD_BYTES / (1024 * 1024)));
    }
    match kind {
        SourceKind::Png => {
            let json = card_json_from_png(&bytes)?;
            parse_card(json, "png", file_name, bytes, Some("image/png"))
        }
        _ => {
            let json = String::from_utf8(bytes.clone()).map_err(|_| "it isn't UTF-8 text".to_string())?;
            parse_card(json, "json", file_name, bytes, None)
        }
    }
}

/// Expand dropped paths: files as-is, folders walked recursively. Returns the
/// supported files and how many unsupported files were skipped.
pub fn expand_paths(paths: &[PathBuf]) -> (Vec<PathBuf>, usize) {
    let mut files = Vec::new();
    let mut skipped = 0usize;
    fn walk(dir: &Path, files: &mut Vec<PathBuf>, skipped: &mut usize, depth: usize) {
        if depth > 12 {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, files, skipped, depth + 1);
            } else if source_kind(&p) == SourceKind::Unsupported {
                *skipped += 1;
            } else {
                files.push(p);
            }
        }
    }
    for p in paths {
        if p.is_dir() {
            walk(p, &mut files, &mut skipped, 0);
        } else {
            files.push(p.clone());
        }
    }
    (files, skipped)
}

// ───────────────────────── import ─────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct NamedRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportConflict {
    pub incoming: NamedRef,
    pub existing: NamedRef,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportFailure {
    pub file: String,
    pub reason: String,
}

/// What one import gesture did. `conflicts` hold incoming cards as `pending`
/// until the player picks Replace or Keep both (never blocking the rest).
#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportResult {
    pub added: Vec<NamedRef>,
    pub conflicts: Vec<ImportConflict>,
    /// Byte-identical to a card already in the library: nothing to do.
    pub unchanged: Vec<NamedRef>,
    pub failed: Vec<ImportFailure>,
    /// Unsupported files skipped while walking a folder.
    pub skipped: usize,
    pub shelf: Option<String>,
    /// Namesakes of a character grown from a lorebook, now that character's
    /// first version (D-263; filled by the app after the import).
    #[serde(default)]
    pub followed: Vec<NamedRef>,
    /// Cards compiled from an outside agent that brought new material: each is
    /// the next version of the character with that agent id (D-317).
    #[serde(default)]
    pub recompiled: Vec<Recompile>,
    /// Recompiles with nothing new: no version made, the check is on record.
    #[serde(default)]
    pub rechecked: Vec<NamedRef>,
}

/// One recompile that made a new version.
#[derive(Debug, Clone, Serialize)]
pub struct Recompile {
    pub incoming: NamedRef,
    pub previous: NamedRef,
    /// What differs, in plain words (`agent::diff`).
    pub changed: Vec<String>,
    /// The character had edits made in Kyma and they were not carried over:
    /// they stay in its history and the new version starts from the source.
    pub set_aside: bool,
    /// Kyma edits put back on top of the recompile (the carry-over setting, D-313).
    pub carried: Vec<String>,
    /// Of those, the ones the recompile also changed: the Kyma edit was kept.
    pub conflicts: Vec<String>,
    /// The fields the person's edits and the recompile both changed, still
    /// waiting on their answer at the fork (REVIEW-D 4.3): non-empty means the
    /// import asked "carry over, or stay in history?" and the decision stands
    /// until [`resolve_carry`] answers it.
    pub carry_ask: Vec<String>,
}

fn sha256_hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn insert_card(conn: &Connection, c: &ParsedCard, status: &str) -> Result<String, String> {
    let id = uuid::Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO character (id, name, creator, character_version, spec, card_json, source_format,
            source_name, source_bytes, source_sha256, portrait_mime, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            id, c.name, c.creator, c.character_version, c.spec, c.card_json, c.source_format,
            c.source_name, c.source_bytes, c.source_sha256, c.portrait_mime, status, now()
        ],
    )
    .map_err(|e| e.to_string())?;
    conn.execute("INSERT INTO character_library (character_id) VALUES (?1)", params![id])
        .map_err(|e| e.to_string())?;
    Ok(id)
}

fn tag_with_flag(conn: &Connection, character_id: &str, flag_id: &str) -> Result<(), String> {
    conn.execute(
        "INSERT OR IGNORE INTO character_flag (character_id, flag_id) VALUES (?1, ?2)",
        params![character_id, flag_id],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Add parsed cards to the library. `shelf` is a user flag id when the cards
/// were dropped onto a flag shelf; they're tagged with it.
pub fn import_parsed(
    conn: &Connection,
    cards: Vec<ParsedCard>,
    shelf: Option<&str>,
) -> Result<ImportResult, String> {
    let flag = match shelf {
        Some(id) => conn
            .query_row("SELECT id FROM flag WHERE id = ?1", params![id], |r| r.get::<_, String>(0))
            .optional()
            .map_err(|e| e.to_string())?,
        None => None,
    };
    let mut out = ImportResult { shelf: flag.clone(), ..Default::default() };
    for c in cards {
        let same_bytes: Option<(String, String)> = conn
            .query_row(
                "SELECT id, name FROM character WHERE source_sha256 = ?1 AND status = 'active'",
                params![c.source_sha256],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some((id, name)) = same_bytes {
            if let Some(f) = &flag {
                tag_with_flag(conn, &id, f)?;
            }
            out.unchanged.push(NamedRef { id, name });
            continue;
        }
        if recompile(conn, &c, flag.as_ref(), &mut out)?.is_some() {
            continue;
        }
        let existing: Option<(String, String)> = conn
            .query_row(
                "SELECT id, name FROM character WHERE name = ?1 AND creator = ?2 AND status = 'active'
                 ORDER BY created_at DESC LIMIT 1",
                params![c.name, c.creator],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let status = if existing.is_some() { "pending" } else { "active" };
        let id = insert_card(conn, &c, status)?;
        if let Some(f) = &flag {
            tag_with_flag(conn, &id, f)?;
        }
        match existing {
            Some((eid, ename)) => {
                conn.execute("UPDATE character SET parent_id = ?1 WHERE id = ?2", params![eid, id])
                    .map_err(|e| e.to_string())?;
                out.conflicts.push(ImportConflict {
                    incoming: NamedRef { id, name: c.name.clone() },
                    existing: NamedRef { id: eid, name: ename },
                });
            }
            None => {
                // A compiled card that left its character holding something (R6.1).
                if let Some(t) = serde_json::from_str::<Value>(&c.card_json).ok().as_ref().and_then(crate::agent::retained_of) {
                    crate::agent::hold(conn, &id, &t, None, "card")?;
                }
                out.added.push(NamedRef { id, name: c.name.clone() })
            }
        }
    }
    Ok(out)
}

/// A new version takes the old one's place in the library: favorite, like to
/// play, sessions played and shelves carry over.
fn carry_library(conn: &Connection, old: &str, new: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE character_library SET
            favorite = (SELECT favorite FROM character_library WHERE character_id = ?1),
            like_to_play = (SELECT like_to_play FROM character_library WHERE character_id = ?1),
            sessions_played = (SELECT sessions_played FROM character_library WHERE character_id = ?1)
         WHERE character_id = ?2",
        params![old, new],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR IGNORE INTO character_flag (character_id, flag_id)
         SELECT ?2, flag_id FROM character_flag WHERE character_id = ?1",
        params![old, new],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// A card stamped by an outside agent that is already in the library under
/// that agent id: a new version on new material, a recorded check otherwise
/// (D-312, D-317). `None` when the agent isn't here yet.
fn recompile(conn: &Connection, c: &ParsedCard, flag: Option<&String>, out: &mut ImportResult) -> Result<Option<()>, String> {
    let Ok(incoming) = serde_json::from_str::<Value>(&c.card_json) else { return Ok(None) };
    let Some(src) = crate::agent::source_of(&incoming) else { return Ok(None) };
    let Some((head, head_json)) = crate::agent::current_of(conn, &src.agent_id)? else { return Ok(None) };
    let head_card: Value = serde_json::from_str(&head_json).map_err(|e| e.to_string())?;
    let (source_id, source_json) = crate::agent::source_row(conn, &head)?.unwrap_or((head.clone(), head_json.clone()));
    let source_card: Value = serde_json::from_str(&source_json).map_err(|e| e.to_string())?;
    let changed = crate::agent::diff(&source_card, &incoming);
    let head_name: String = conn
        .query_row("SELECT name FROM character WHERE id = ?1", params![head], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    // Nothing new against the source, or the very card the character is now
    // (an export of a Kyma version brought back): no version.
    if changed.is_empty() || crate::agent::same_as_version(&head_card, &incoming) {
        crate::agent::record_check(conn, &src, &head, "unchanged", &[])?;
        if let Some(f) = flag {
            tag_with_flag(conn, &head, f)?;
        }
        out.rechecked.push(NamedRef { id: head, name: head_name });
        return Ok(Some(()));
    }
    let diverged = source_id != head;
    let id = insert_card(conn, c, "active")?;
    conn.execute("UPDATE character SET parent_id = ?1 WHERE id = ?2", params![head, id]).map_err(|e| e.to_string())?;
    conn.execute("UPDATE character SET status = 'superseded' WHERE id = ?1", params![head]).map_err(|e| e.to_string())?;
    // Carry the Kyma edits over (D-313): the import is the new source version,
    // and a Kyma version on top of it holds the edits again, still marked.
    // Where the recompile changed the very fields the person edited, nothing
    // is decided for them: the fork asks at the import (REVIEW-D 4.3) and
    // `resolve_carry` is the answer. Where nothing collides, the person's
    // standing choice decides (D-313).
    let (mut now_id, mut carried, mut conflicts, mut carry_ask) = (id.clone(), Vec::new(), Vec::new(), Vec::new());
    if diverged {
        let (card, k, x) = crate::agent::carry_edits(&source_card, &head_card, &incoming);
        if !k.is_empty() {
            if x.is_empty() {
                if crate::agent::carries(conn, &src.agent_id) {
                    now_id = insert_carried_card(conn, &card, &id, &head, &c.name)?;
                    carried = k;
                }
            } else {
                crate::agent::ask_carry(conn, &src.agent_id, &id, &source_id, &head, &x)?;
                conflicts = x.clone();
                carry_ask = x;
            }
        }
    }
    carry_library(conn, &head, &now_id)?;
    if let Some(f) = flag {
        tag_with_flag(conn, &now_id, f)?;
    }
    crate::agent::record_check(conn, &src, &id, if carried.is_empty() { "new-version" } else { "new-version-carried" }, &changed)?;
    if let Some(t) = crate::agent::retained_of(&incoming) {
        crate::agent::hold(conn, &now_id, &t, None, "card")?;
    }
    out.recompiled.push(Recompile {
        incoming: NamedRef { id: now_id, name: c.name.clone() },
        previous: NamedRef { id: head.clone(), name: head_name },
        changed,
        set_aside: diverged && carried.is_empty(),
        carried,
        conflicts,
        carry_ask,
    });
    Ok(Some(()))
}

/// What a carried version's row credits as its source (REVIEW-D 4.6): the
/// tool is Kyma, the edits are the person's. The format stays `kyma` (the
/// source row walks by format); only this name speaks in the person's voice.
const CARRIED_SOURCE_NAME: &str = "Your edits in Kyma, carried over";

/// The carried version as it lands (D-313): the import with the person's Kyma
/// edits put back on top, and the sidecar rows that follow the edit. The row
/// credits the person who made the edits and describes itself as what it is
/// (REVIEW-D 4.6): Kyma is the tool, the edits are the person's. Returns the
/// new row's id.
fn insert_carried_card(conn: &Connection, card: &Value, source_version_id: &str, edited_head_id: &str, fallback_name: &str) -> Result<String, String> {
    let json = serde_json::to_string(card).map_err(|e| e.to_string())?;
    let cid = uuid::Uuid::new_v4().to_string();
    let name = card.get("data").and_then(|d| d.get("name")).and_then(Value::as_str).unwrap_or(fallback_name).to_string();
    conn.execute(
        "INSERT INTO character (id, name, creator, character_version, spec, card_json, source_format,
            source_name, source_bytes, source_sha256, portrait_mime, parent_id, status, created_at)
         SELECT ?1, ?2, creator, character_version, spec, ?3, 'kyma', ?8, ?4, ?5, portrait_mime, ?6, 'active', ?7
         FROM character WHERE id = ?6",
        params![cid, name, json, json.as_bytes(), sha256_hex(json.as_bytes()), source_version_id, now(), CARRIED_SOURCE_NAME],
    )
    .map_err(|e| e.to_string())?;
    conn.execute("INSERT INTO character_library (character_id) VALUES (?1)", params![cid]).map_err(|e| e.to_string())?;
    conn.execute("UPDATE character SET status = 'superseded' WHERE id = ?1", params![source_version_id]).map_err(|e| e.to_string())?;
    // What Kyma keeps beside the card follows the edit: tagline, history, limits, details.
    for (table, cols) in [
        ("character_kyma", "tagline, history, limits, author_limits, ties, provenance, uses"),
        ("character_detail", "details"),
        ("character_portrait", "mime, bytes"),
    ] {
        conn.execute(
            &format!("INSERT OR IGNORE INTO {table} (character_id, {cols}) SELECT ?2, {cols} FROM {table} WHERE character_id = ?1"),
            params![edited_head_id, cid],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(cid)
}

/// The person answers the fork (REVIEW-D 4.3): `carry` puts their Kyma edits
/// back on top of the recompile; `stay` leaves them in history, where the
/// import already left them. An ask is answered once; an import that has
/// moved on (no longer the agent's active head) resolves to nothing. The
/// import stands either way — the question rides on top of it, it never
/// blocks it.
pub fn resolve_carry(conn: &Connection, source_version_id: &str, carry: bool) -> Result<(), String> {
    let Some((ask_id, source_id, head_id, agent_id, _fields)) = crate::agent::pending_carry(conn, source_version_id)? else { return Ok(()) };
    // Answered once: the row is stamped, never rewritten or deleted.
    conn.execute("UPDATE carry_ask SET resolved_at = ?2 WHERE id = ?1", params![ask_id, chrono::Utc::now().to_rfc3339()]).map_err(|e| e.to_string())?;
    if !carry {
        return Ok(());
    }
    // The import must still stand as the agent's active head: nothing carries
    // over a character that has moved on since the ask.
    if crate::agent::current_of(conn, &agent_id)?.map(|(h, _)| h).as_deref() != Some(source_version_id) {
        return Ok(());
    }
    let card_of = |id: &str| -> Result<Value, String> {
        conn.query_row("SELECT card_json FROM character WHERE id = ?1", params![id], |r| r.get::<_, String>(0))
            .optional()
            .map_err(|e| e.to_string())?
            .and_then(|j| serde_json::from_str::<Value>(&j).ok())
            .ok_or_else(|| "The version the ask waited on is gone.".to_string())
    };
    let (source, head, incoming) = (card_of(&source_id)?, card_of(&head_id)?, card_of(source_version_id)?);
    let (card, carried, _conflicts) = crate::agent::carry_edits(&source, &head, &incoming);
    if carried.is_empty() {
        return Ok(());
    }
    let head_name: String = conn.query_row("SELECT name FROM character WHERE id = ?1", params![head_id], |r| r.get(0)).unwrap_or_default();
    let cid = insert_carried_card(conn, &card, source_version_id, &head_id, &head_name)?;
    carry_library(conn, &head_id, &cid)?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Resolution {
    /// The incoming card takes the existing one's place; the old row is kept
    /// as `superseded` (no deletion), and its library metadata carries over.
    Replace,
    KeepBoth,
    /// Drop the incoming card from view (kept as `dismissed`).
    Dismiss,
}

pub fn resolve_conflict(conn: &Connection, incoming_id: &str, how: Resolution) -> Result<(), String> {
    let row: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT status, parent_id FROM character WHERE id = ?1",
            params![incoming_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((status, parent)) = row else { return Err("No such import".to_string()) };
    if status != "pending" {
        return Ok(()); // already resolved
    }
    match how {
        Resolution::KeepBoth => {
            conn.execute("UPDATE character SET status = 'active' WHERE id = ?1", params![incoming_id])
                .map_err(|e| e.to_string())?;
        }
        Resolution::Dismiss => {
            conn.execute("UPDATE character SET status = 'dismissed' WHERE id = ?1", params![incoming_id])
                .map_err(|e| e.to_string())?;
        }
        Resolution::Replace => {
            conn.execute("UPDATE character SET status = 'active' WHERE id = ?1", params![incoming_id])
                .map_err(|e| e.to_string())?;
            if let Some(old) = parent {
                conn.execute("UPDATE character SET status = 'superseded' WHERE id = ?1", params![old])
                    .map_err(|e| e.to_string())?;
                carry_library(conn, &old, incoming_id)?;
            }
        }
    }
    Ok(())
}

// ───────────────────────── views ─────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct LorebookSummary {
    pub name: String,
    pub entries: usize,
}

/// Kyma's read view of a card (derived; never stored).
#[derive(Debug, Clone, Serialize)]
pub struct CardView {
    pub id: String,
    pub spec: String,
    pub name: String,
    pub creator: String,
    pub character_version: String,
    pub description: String,
    pub personality: String,
    pub scenario: String,
    pub first_mes: String,
    pub alternate_greetings: Vec<String>,
    pub mes_example: String,
    pub system_prompt: String,
    pub post_history_instructions: String,
    pub creator_notes: String,
    pub tags: Vec<String>,
    /// Kyma's tagline: the sidecar's, else one a Kyma export carries in `data.extensions.kyma`.
    pub tagline: String,
    pub lorebook: Option<LorebookSummary>,
    pub has_portrait: bool,
    pub favorite: bool,
    pub like_to_play: bool,
    pub is_new: bool,
    pub sessions_played: i64,
    pub flags: Vec<String>,
    /// The reading's label (`readings::reading_label`): none | inherited |
    /// authored | assisted | unreviewed. Set by `list_cards`.
    pub reading: String,
    /// The card's details (D-189): what it carries, or Kyma's record of them
    /// where `chat::card` reads it.
    pub details: Vec<crate::engine::fields::Detail>,
    /// The session this character was met in, when the story brought them in
    /// (D-294); `None` for a card you made or imported. Set by `list_cards`.
    pub met_in: Option<String>,
    /// The age in years this version states, if any ("No age stated" when none).
    /// Set by `list_cards`.
    pub age: Option<u32>,
    /// The kind it came from, in plain words with its age ("300, an elf in her
    /// prime: lively"), where `chat::card` reads it (D-222, D-296). Empty: none.
    pub species: String,
    /// The outside agent this card was compiled from (D-312), when it carries a stamp.
    pub agent_source: Option<crate::agent::AgentSource>,
    /// Where this version differs from its agent's source (D-313). Set by `list_cards`.
    pub diverged: Vec<String>,
}

pub fn view_of(id: String, spec: String, card_json: &str) -> Result<CardView, String> {
    let card: Value = serde_json::from_str(card_json).map_err(|e| e.to_string())?;
    let body = card_body(&card).map(|(_, b)| b.clone()).unwrap_or(Value::Null);
    let legacy = spec == "legacy";
    let s = |k: &str, legacy_k: &str| str_at(&body, if legacy { legacy_k } else { k }).to_string();
    let strings = |k: &str| -> Vec<String> {
        body.get(k)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    };
    let mut first_mes = s("first_mes", "char_greeting");
    let mut alternate_greetings = strings("alternate_greetings");
    // ST promotes the first alternate when first_mes is empty.
    if first_mes.trim().is_empty() && !alternate_greetings.is_empty() {
        first_mes = alternate_greetings.remove(0);
    }
    let lorebook = body.get("character_book").filter(|b| b.is_object()).map(|b| LorebookSummary {
        name: str_at(b, "name").to_string(),
        entries: b.get("entries").and_then(Value::as_array).map(Vec::len).unwrap_or(0),
    });
    Ok(CardView {
        id,
        name: s("name", "char_name"),
        creator: s("creator", "creator"),
        character_version: s("character_version", "character_version"),
        description: s("description", "char_persona"),
        personality: s("personality", "personality"),
        scenario: s("scenario", "world_scenario"),
        first_mes,
        alternate_greetings,
        mes_example: s("mes_example", "example_dialogue"),
        system_prompt: s("system_prompt", "system_prompt"),
        post_history_instructions: s("post_history_instructions", "post_history_instructions"),
        creator_notes: s("creator_notes", "creator_notes"),
        tags: strings("tags"),
        tagline: body.pointer("/extensions/kyma/tagline").and_then(Value::as_str).unwrap_or("").trim().to_string(),
        lorebook,
        spec,
        has_portrait: false,
        favorite: false,
        like_to_play: false,
        is_new: false,
        sessions_played: 0,
        flags: Vec::new(),
        reading: "none".to_string(),
        details: crate::engine::fields::card_details(card_json),
        met_in: None,
        age: None,
        species: String::new(),
        agent_source: crate::agent::source_of(&card),
        diverged: Vec::new(),
    })
}

pub fn list_cards(conn: &Connection) -> Result<Vec<CardView>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT c.id, c.spec, c.card_json,
                    c.portrait_mime IS NOT NULL OR EXISTS (SELECT 1 FROM character_portrait p WHERE p.character_id = c.id),
                    l.favorite, l.like_to_play, l.is_new, l.sessions_played,
                    COALESCE((SELECT k.tagline FROM character_kyma k WHERE k.character_id = c.id), '')
             FROM character c JOIN character_library l ON l.character_id = c.id
             WHERE c.status = 'active'
             ORDER BY c.name COLLATE NOCASE, c.created_at",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
                r.get::<_, bool>(4)?,
                r.get::<_, bool>(5)?,
                r.get::<_, bool>(6)?,
                r.get::<_, i64>(7)?,
                r.get::<_, String>(8)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut flag_stmt = conn
        .prepare("SELECT flag_id FROM character_flag WHERE character_id = ?1")
        .map_err(|e| e.to_string())?;
    let lineage = crate::lineage::Lineage::load(conn)?;
    let mut out = Vec::new();
    for row in rows {
        let (id, spec, json, has_portrait, favorite, like_to_play, is_new, played, tagline) =
            row.map_err(|e| e.to_string())?;
        let flags = flag_stmt
            .query_map(params![id], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let mut v = view_of(id, spec, &json)?;
        v.has_portrait = has_portrait;
        v.favorite = favorite;
        v.like_to_play = like_to_play;
        v.is_new = is_new;
        v.sessions_played = played;
        v.flags = flags;
        v.reading = crate::readings::reading_label(crate::readings::get_reading(conn, &v.id)?.as_ref());
        v.met_in = origin_of(conn, &lineage.root(&v.id));
        v.age = crate::engine::fields::character_age(conn, &v.id).years;
        if v.agent_source.is_some() {
            v.diverged = serde_json::from_str::<Value>(&json).map(|c| crate::agent::diverged(conn, &v.id, &c)).unwrap_or_default();
        }
        if !tagline.trim().is_empty() {
            v.tagline = tagline.trim().to_string();
        }
        out.push(v);
    }
    Ok(out)
}

/// The session title a character was met in, by the id of its first version.
pub fn origin_of(conn: &Connection, root: &str) -> Option<String> {
    conn.query_row("SELECT session_title FROM character_origin WHERE character_id = ?1", params![root], |r| r.get(0)).optional().ok().flatten()
}

// ───────────────────────── archive & the parts bin ─────────────────────────

/// The shipped guide and test partner carry these source names; the canonical
/// constants live in `app/assistant.rs`, which aliases these so there is one
/// source of truth. Archiving them would not pause them: `ensure_card`
/// re-adds a fresh shipped copy as a new root on the next ensure, so archive
/// refuses them by design (F5).
pub const GUIDE_SOURCE_NAME: &str = "kyma-assistant";
pub const PARTNER_SOURCE_NAME: &str = "kyma-test-partner";

/// Every row at or below `root` in the version tree: the root itself plus all
/// its descendants at any depth, forks included. The archive walks this
/// DESCENDANT closure, not `Lineage::chain` (which walks ancestors and would
/// be a no-op at the root).
fn descendant_closure(conn: &Connection, root: &str) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(
            "WITH RECURSIVE down(id) AS (SELECT ?1 UNION SELECT c.id FROM character c JOIN down d ON c.parent_id = d.id)
             SELECT id FROM down",
        )
        .map_err(err)?;
    let ids = stmt
        .query_map(params![root], |r| r.get::<_, String>(0))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    Ok(ids)
}

/// The archive's descendant closure, STOPPING AT TWIN LINKS (r2.1 amendment).
/// At archive start, a candidate row whose parent is `active` is a twin root of
/// a separate character (D-101: a parent-child pair both `active` is a twin
/// link, `lineage.rs` `up()`) - it and its own subtree are excluded from this
/// archive. The root itself is always in the closure; children of an `active`
/// row never join. `character_restore` keeps the full `descendant_closure`
/// (the spec's restore rule is "every archived row of that chain"), so only the
/// archive direction twin-stops. For a dupe-heavy library this is the difference
/// between archiving one of several same-name cards binning only that card and
/// binning its twins too - the twins are separate roster entries the user sees.
fn twin_stopped_closure(conn: &Connection, root: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    let mut stack: Vec<String> = vec![root.to_string()];
    while let Some(id) = stack.pop() {
        out.push(id.clone());
        // Children of an 'active' row are twin roots of separate characters:
        // excluded together with their own subtrees. Children of any other row
        // are ordinary version links and join the closure. Statuses are read
        // before any flip in this archive call - the stop is evaluated at
        // archive start, per the r2.1 amendment.
        let parent_status: String = conn
            .query_row("SELECT status FROM character WHERE id = ?1", params![&id], |r| r.get(0))
            .map_err(err)?;
        if parent_status == "active" {
            continue;
        }
        let mut stmt = conn
            .prepare("SELECT id FROM character WHERE parent_id = ?1")
            .map_err(err)?;
        let kids: Vec<String> = stmt
            .query_map(params![&id], |r| r.get::<_, String>(0))
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        stack.extend(kids);
    }
    Ok(out)
}

/// Archive is soft, reversible and whole (F5): there is no hard delete in v1.
/// Archiving a character walks the DESCENDANT closure of its root - stopped at
/// twin links (r2.1: a candidate row whose parent is `active` is a twin root of
/// a separate character, excluded with its own subtree) - and flips every
/// `active` or `pending` row to `archived`, stamping when it was set aside and
/// what it was before. `superseded` and `dismissed` rows are history and stay
/// exactly as they are. A D-101 twin is its own root, so archiving one
/// character never reaches its twin's own line, in either direction. Fails
/// loudly when nothing flipped, so a no-op archive is never mistaken for done.
/// Returns the rows it archived, newest first by the caller's interest in
/// undoing it.
pub fn character_archive(conn: &Connection, root_or_version_id: &str) -> Result<Vec<NamedRef>, String> {
    let lin = crate::lineage::Lineage::load(conn)?;
    let root = lin.root(root_or_version_id);
    let source: String = conn
        .query_row("SELECT source_name FROM character WHERE id = ?1", params![root], |r| r.get(0))
        .optional()
        .map_err(err)?
        .ok_or_else(|| "That character isn't in the library.".to_string())?;
    if source == GUIDE_SOURCE_NAME || source == PARTNER_SOURCE_NAME {
        return Err(format!("The {source} ships with Kyma and re-adds itself on the next ensure; it isn't archived."));
    }
    let mut flipped: Vec<NamedRef> = Vec::new();
    for id in twin_stopped_closure(conn, &root)? {
        let (status, name): (String, String) = conn
            .query_row("SELECT status, name FROM character WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?;
        if status == "active" || status == "pending" {
            conn.execute(
                "UPDATE character SET status = 'archived', archived_at = ?2, prior_status = ?3 WHERE id = ?1",
                params![id, now(), status],
            )
            .map_err(err)?;
            flipped.push(NamedRef { id, name });
        }
    }
    if flipped.is_empty() {
        return Err("Nothing to archive — that character is already set aside or out of the way.".to_string());
    }
    Ok(flipped)
}

/// Restore flips every `archived` row of that character's line back to what it
/// was before it was set aside (`prior_status`), and clears the stamps. A
/// roster character's head returns to `active`; a parts-bin part returns to
/// `pending` and never auto-enters the roster (F1's rule preserved). There is
/// no "recorded head" machinery: the context-derived `prior_status` is what
/// each row was, so an A/B pair restores both variants and a binned part does
/// not resurrect as active. Fails loudly when nothing was archived.
pub fn character_restore(conn: &Connection, root_or_version_id: &str) -> Result<Vec<NamedRef>, String> {
    let lin = crate::lineage::Lineage::load(conn)?;
    let root = lin.root(root_or_version_id);
    let mut restored: Vec<NamedRef> = Vec::new();
    for id in descendant_closure(conn, &root)? {
        let (status, name, prior): (String, String, Option<String>) = conn
            .query_row("SELECT status, name, prior_status FROM character WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(err)?;
        if status == "archived" {
            let back = prior.unwrap_or_else(|| "active".to_string());
            conn.execute(
                "UPDATE character SET status = ?2, archived_at = NULL, prior_status = NULL WHERE id = ?1",
                params![id, back],
            )
            .map_err(err)?;
            restored.push(NamedRef { id, name });
        }
    }
    if restored.is_empty() {
        return Err("Nothing to restore — that character isn't archived.".to_string());
    }
    Ok(restored)
}

/// One part in the bin (F1): a met-in-play generation still waiting to be
/// finished (`pending`), or one set aside (`archived`). The bin sources its
/// rows from here, a `list_cards`-style view, not `chat::card`.
#[derive(Debug, Clone, Serialize)]
pub struct PartView {
    pub id: String,
    pub name: String,
    /// The fact text the story recorded, as the part's description.
    pub description: String,
    /// The session they were met in, and when (the origin row).
    pub met_in: Option<String>,
    pub met_at: Option<String>,
    pub has_portrait: bool,
    /// 'pending' (in the bin) or 'archived' (set aside, restorable).
    pub status: String,
    /// The lineage already has an active descendant: this part is finished
    /// elsewhere, and the bin badges it.
    pub finished_elsewhere: bool,
}

/// The parts bin (F1): every met-in-play generation that is still a part
/// (`pending`) or set aside (`archived`), with where and when they were met,
/// the fact text as description, and whether the lineage already has a
/// finished (active) descendant. Roster-driven casting never sees these; the
/// bin is where they are finished or set aside.
pub fn list_parts(conn: &Connection) -> Result<Vec<PartView>, String> {
    let lin = crate::lineage::Lineage::load(conn)?;
    // Roots that already have an active row: a part whose root is here is
    // finished elsewhere (an adopted child is active and shares the root).
    let mut active_roots: std::collections::HashSet<String> = std::collections::HashSet::new();
    let actives: Vec<String> = conn
        .prepare("SELECT id FROM character WHERE status = 'active'")
        .map_err(err)?
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    for id in actives {
        active_roots.insert(lin.root(&id));
    }
    let mut stmt = conn
        .prepare(
            "SELECT c.id, c.name, c.spec, c.card_json,
                    c.portrait_mime IS NOT NULL OR EXISTS (SELECT 1 FROM character_portrait p WHERE p.character_id = c.id),
                    c.status, o.session_title, o.created_at
             FROM character c LEFT JOIN character_origin o ON o.character_id = c.id
             WHERE c.status IN ('pending', 'archived')
             ORDER BY o.created_at IS NULL, o.created_at, c.created_at",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, bool>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
            ))
        })
        .map_err(err)?;
    let mut out = Vec::new();
    for row in rows {
        let (id, name, spec, json, has_portrait, status, met_in, met_at) = row.map_err(err)?;
        let description = view_of(id.clone(), spec, &json).map(|v| v.description).unwrap_or_default();
        let finished_elsewhere = active_roots.contains(&lin.root(&id));
        out.push(PartView {
            id,
            name,
            description,
            met_in,
            met_at,
            has_portrait,
            status,
            finished_elsewhere,
        });
    }
    Ok(out)
}

/// One version of a character's family (F2/F3): the Reader's version dropdown
/// and the in-session switch list these. `version` is the lineage depth (1 for
/// the root); fork branches off one ancestor collide on the same number, so
/// `hash8` disambiguates the label. `status` marks the head(s) in use: an A/B
/// pair shows both as active, honestly.
#[derive(Debug, Clone, Serialize)]
pub struct VersionRef {
    pub id: String,
    pub name: String,
    /// Lineage depth: 1 for the root, +1 per version link above it.
    pub version: u32,
    pub created_at: String,
    /// Where this version came from: "imported.json", "edited in Kyma", "met in play"…
    pub source_name: String,
    /// The first 8 hex of the card's sha256 - the disambiguator when two fork
    /// branches render the same v-number.
    pub hash8: String,
    /// The row's own status; 'active' is the head (or one of two, in a fork).
    pub status: String,
}

/// The version family of a character (F2's dropdown, F3's switch list): the
/// same family walk `chain_of` serves - the merged chains of every active row
/// sharing the root, deduped by id, newest first. A fork's sibling appears;
/// a family with no active row (all set aside or out of the way) falls back to
/// the walked chain of the id itself, so the surfaces still list it.
pub fn list_versions(conn: &Connection, root_or_version_id: &str) -> Result<Vec<VersionRef>, String> {
    let lin = crate::lineage::Lineage::load(conn)?;
    let root = lin.root(root_or_version_id);
    let mut ids: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let actives: Vec<String> = conn
        .prepare("SELECT id FROM character WHERE status = 'active'")
        .map_err(err)?
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    for a in actives {
        if lin.root(&a) != root {
            continue;
        }
        for v in lin.chain(&a) {
            if seen.insert(v.clone()) {
                ids.push(v);
            }
        }
    }
    if ids.is_empty() {
        for v in lin.chain(root_or_version_id) {
            if seen.insert(v.clone()) {
                ids.push(v);
            }
        }
    }
    let mut out: Vec<VersionRef> = Vec::new();
    for v in &ids {
        let (name, created_at, source_name, status, sha): (String, String, String, String, String) = conn
            .query_row(
                "SELECT name, created_at, source_name, status, source_sha256 FROM character WHERE id = ?1",
                params![v],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            )
            .map_err(err)?;
        out.push(VersionRef {
            id: v.clone(),
            name,
            version: lin.version(v),
            created_at,
            source_name,
            hash8: sha.chars().take(8).collect(),
            status,
        });
    }
    // Newest first, the same order the dropdown and the switch list in.
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(out)
}

/// Set a version's own portrait (Final VM Run slice 4, E3). Refusals are
/// `code — words`, so a plugin that hands a picture back gets the reason in
/// the tree's own style. An own portrait is never replaced unless `replace`.
pub fn set_portrait(conn: &Connection, id: &str, bytes: &[u8], replace: bool) -> Result<&'static str, String> {
    let known: Option<i64> = conn.query_row("SELECT 1 FROM character WHERE id = ?1", params![id], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    if known.is_none() {
        return Err("no-such-character — That character isn't in the library.".into());
    }
    let mime = crate::create::image_mime(bytes).ok_or("not-an-image — That isn't a PNG, JPEG or WebP image.")?;
    if bytes.len() > crate::create::MAX_PORTRAIT_BYTES {
        return Err("image-too-large — That image is larger than 10 MB.".into());
    }
    let own: Option<i64> = conn.query_row("SELECT 1 FROM character_portrait WHERE character_id = ?1", params![id], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    if own.is_some() && !replace {
        return Err("portrait-exists — This character already has a portrait. Replace it?".into());
    }
    conn.execute("INSERT OR REPLACE INTO character_portrait (character_id, mime, bytes) VALUES (?1, ?2, ?3)", params![id, mime, bytes]).map_err(|e| e.to_string())?;
    Ok(mime)
}

/// Set a draft's portrait; it travels to the card when the draft is saved.
pub fn set_draft_portrait(conn: &Connection, draft_id: &str, bytes: &[u8]) -> Result<&'static str, String> {
    let mime = crate::create::image_mime(bytes).ok_or("not-an-image — That isn't a PNG, JPEG or WebP image.")?;
    if bytes.len() > crate::create::MAX_PORTRAIT_BYTES {
        return Err("image-too-large — That image is larger than 10 MB.".into());
    }
    crate::create::set_draft_portrait(conn, draft_id, bytes.to_vec())?;
    Ok(mime)
}

/// The portrait as a `data:` URL: one set in Kyma, else the PNG it came in.
pub fn portrait_data_url(conn: &Connection, id: &str) -> Result<Option<String>, String> {
    crate::create::portrait_data_url(conn, id)
}

#[derive(Debug, Clone, Serialize)]
pub struct FlagView {
    pub id: String,
    pub label: String,
    pub icon: String,
}

pub fn list_flags(conn: &Connection) -> Result<Vec<FlagView>, String> {
    let mut stmt = conn
        .prepare("SELECT id, label, icon FROM flag ORDER BY created_at")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok(FlagView { id: r.get(0)?, label: r.get(1)?, icon: r.get(2)? }))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn create_flag(conn: &Connection, label: &str) -> Result<FlagView, String> {
    let label = label.trim();
    if label.is_empty() {
        return Err("A flag needs a name".to_string());
    }
    let id = uuid::Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO flag (id, label, icon, created_at) VALUES (?1, ?2, '⚑', ?3)",
        params![id, label, now()],
    )
    .map_err(|e| e.to_string())?;
    Ok(FlagView { id, label: label.to_string(), icon: "⚑".to_string() })
}

pub fn mark_seen(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("UPDATE character_library SET is_new = 0 WHERE character_id = ?1", params![id])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&c).unwrap();
        c
    }

    fn v3_json(name: &str, desc: &str) -> String {
        serde_json::json!({
            "spec": "chara_card_v3", "spec_version": "3.0",
            "data": {
                "name": name, "description": desc, "creator": "tester", "first_mes": "",
                "alternate_greetings": ["Hello from II", "Hello from III"],
                "tags": ["a", "b"], "group_only_greetings": [], "extensions": {"x_unknown": {"keep": true}},
                "character_book": {"name": "Book", "scan_depth": 4,
                    "entries": [{"id": 0, "name": "E", "keys": ["k"], "content": "c", "enabled": true, "insertion_order": 1}]}
            }
        })
        .to_string()
    }

    /// Minimal PNG: signature + one tEXt chunk + IEND (CRCs zeroed; we don't check them).
    fn png_with(chunks: &[(&str, &str)]) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
        for (k, v) in chunks {
            let mut data = k.as_bytes().to_vec();
            data.push(0);
            data.extend(base64::engine::general_purpose::STANDARD.encode(v).as_bytes());
            b.extend((data.len() as u32).to_be_bytes());
            b.extend(b"tEXt");
            b.extend(&data);
            b.extend([0, 0, 0, 0]);
        }
        b.extend(0u32.to_be_bytes());
        b.extend(b"IEND");
        b.extend([0, 0, 0, 0]);
        b
    }

    #[test]
    fn migrating_twice_is_harmless_and_lands_on_32() {
        let c = mem();
        crate::schemas::migrate(&c).unwrap();
        let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 32);
    }

    #[test]
    fn a_database_from_the_first_turn_beats_cut_still_migrates() {
        // That cut added chat_message.turn but left the version at 23.
        let c = mem();
        c.execute_batch(
            "DROP TABLE model_reply; DROP TABLE session_model;
             ALTER TABLE model_setup DROP COLUMN options; ALTER TABLE model_setup DROP COLUMN capabilities;
             ALTER TABLE lane_binding DROP COLUMN seat_port; DROP TABLE schema_version; PRAGMA user_version = 23;",
        )
        .unwrap();
        crate::schemas::migrate(&c).unwrap();
        let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 32);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM pragma_table_info('model_setup') WHERE name = 'options'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn png_prefers_ccv3_over_chara_case_insensitively() {
        let png = png_with(&[("Chara", "{\"name\":\"Old\"}"), ("CCV3", &v3_json("New", "d"))]);
        let json = card_json_from_png(&png).unwrap();
        assert!(json.contains("\"New\""));
    }

    #[test]
    fn png_without_card_data_is_reported() {
        let png = png_with(&[("comment", "hi")]);
        assert_eq!(card_json_from_png(&png).unwrap_err(), "no character data inside");
        assert_eq!(card_json_from_png(b"nope").unwrap_err(), "not a PNG file");
    }

    #[test]
    fn card_json_is_stored_verbatim_and_unknown_keys_survive() {
        let conn = mem();
        let json = v3_json("Wren", "desc {{char}}");
        let parsed = parse_card(json.clone(), "json", "wren.json".into(), json.clone().into_bytes(), None).unwrap();
        let res = import_parsed(&conn, vec![parsed], None).unwrap();
        assert_eq!(res.added.len(), 1);
        let stored: String = conn
            .query_row("SELECT card_json FROM character WHERE id = ?1", params![res.added[0].id], |r| r.get(0))
            .unwrap();
        assert_eq!(stored, json);
        assert!(stored.contains("x_unknown"));
    }

    #[test]
    fn view_promotes_first_alternate_and_counts_lorebook() {
        let v = view_of("id".into(), "chara_card_v3".into(), &v3_json("Wren", "d")).unwrap();
        assert_eq!(v.first_mes, "Hello from II");
        assert_eq!(v.alternate_greetings, vec!["Hello from III"]);
        assert_eq!(v.lorebook.as_ref().map(|b| b.entries), Some(1));
    }

    #[test]
    fn v1_and_legacy_cards_parse() {
        let v1 = r#"{"name":"Pell","description":"flat","first_mes":"hi"}"#.to_string();
        let p = parse_card(v1.clone(), "json", "p.json".into(), v1.into_bytes(), None).unwrap();
        assert_eq!(p.spec, "chara_card_v1");
        let legacy = r#"{"char_name":"Old","char_persona":"persona","char_greeting":"hey"}"#.to_string();
        let p = parse_card(legacy.clone(), "json", "o.json".into(), legacy.clone().into_bytes(), None).unwrap();
        assert_eq!(p.name, "Old");
        let v = view_of("x".into(), p.spec, &legacy).unwrap();
        assert_eq!(v.description, "persona");
        assert_eq!(v.first_mes, "hey");
    }

    #[test]
    fn reimport_identical_is_unchanged_and_changed_is_a_pending_conflict() {
        let conn = mem();
        let a = v3_json("Ada", "one");
        let mk = |j: &String| parse_card(j.clone(), "json", "a.json".into(), j.clone().into_bytes(), None).unwrap();
        import_parsed(&conn, vec![mk(&a)], None).unwrap();
        let again = import_parsed(&conn, vec![mk(&a)], None).unwrap();
        assert_eq!(again.unchanged.len(), 1);
        let b = v3_json("Ada", "two");
        let res = import_parsed(&conn, vec![mk(&b)], None).unwrap();
        assert_eq!(res.conflicts.len(), 1);
        assert_eq!(list_cards(&conn).unwrap().len(), 1, "pending cards stay hidden");
        resolve_conflict(&conn, &res.conflicts[0].incoming.id, Resolution::Replace).unwrap();
        let cards = list_cards(&conn).unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].description, "two");
        let superseded: i64 = conn
            .query_row("SELECT COUNT(*) FROM character WHERE status = 'superseded'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(superseded, 1, "the replaced card is kept, not deleted");
    }

    #[test]
    fn dropping_on_a_flag_shelf_tags_the_card() {
        let conn = mem();
        let f = create_flag(&conn, "cozy").unwrap();
        let j = v3_json("Fenna", "baker");
        let p = parse_card(j.clone(), "json", "f.json".into(), j.into_bytes(), None).unwrap();
        let res = import_parsed(&conn, vec![p], Some(&f.id)).unwrap();
        assert_eq!(res.shelf.as_deref(), Some(f.id.as_str()));
        assert_eq!(list_cards(&conn).unwrap()[0].flags, vec![f.id]);
    }

    #[test]
    fn folder_walk_skips_unsupported_files() {
        let dir = std::env::temp_dir().join(format!("kyma-lib-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("a.json"), "{}").unwrap();
        fs::write(dir.join("sub/b.png"), "x").unwrap();
        fs::write(dir.join("notes.txt"), "x").unwrap();
        let (files, skipped) = expand_paths(&[dir.clone()]);
        assert_eq!(files.len(), 2);
        assert_eq!(skipped, 1);
        fs::remove_dir_all(dir).unwrap();
    }

    // ── parts bin, archive, restore (F1, F5) ──

    /// Put a character row down directly, at a given status and parent, with a
    /// valid v3 card so `view_of`/`list_parts` can read it.
    fn put_char(conn: &Connection, id: &str, name: &str, status: &str, parent: Option<&str>, source_name: &str) {
        let json = v3_json(name, "a part, not a character.");
        conn.execute(
            "INSERT INTO character (id, name, creator, character_version, spec, card_json, source_format, source_name, source_bytes, source_sha256, portrait_mime, parent_id, status, created_at)
             VALUES (?1, ?2, '', '', 'chara_card_v3', ?3, 'kyma', ?4, ?5, ?6, NULL, ?7, ?8, '2026-01-01T00:00:00Z')",
            params![id, name, json, source_name, json.as_bytes(), sha256_hex(json.as_bytes()), parent, status],
        )
        .unwrap();
        conn.execute("INSERT INTO character_library (character_id) VALUES (?1)", params![id]).unwrap();
    }

    fn put_origin(conn: &Connection, char_id: &str, session_id: &str, title: &str) {
        conn.execute(
            "INSERT INTO character_origin (character_id, session_id, session_title, created_at) VALUES (?1, ?2, ?3, '2026-01-01T00:00:00Z')",
            params![char_id, session_id, title],
        )
        .unwrap();
    }

    fn status_of(conn: &Connection, id: &str) -> String {
        conn.query_row("SELECT status FROM character WHERE id = ?1", params![id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn the_parts_bin_step_flips_met_roots_and_leaves_the_rest_alone() {
        let conn = mem();
        // An active met-in-play root: flips to pending.
        put_char(&conn, "maud", "Maud", "active", None, "met in play");
        put_origin(&conn, "maud", "s1", "Lira Vane");
        // A superseded met-in-play root (the Entaeon case): flips to pending too.
        put_char(&conn, "ent", "Entaeon", "superseded", None, "met in play");
        put_origin(&conn, "ent", "s1", "Lira Vane");
        // Its finished active child stays active (an adopted child).
        put_char(&conn, "ent2", "Entaeon Stonebreaker", "active", Some("ent"), "edited in Kyma");
        // A dismissed met root: untouched.
        put_char(&conn, "dis", "Dismissed", "dismissed", None, "met in play");
        put_origin(&conn, "dis", "s1", "Lira Vane");
        // A WWN-style metadata row: no origin, untouched.
        put_char(&conn, "wwn", "WWN", "active", None, "met in play");
        // A plain imported card: no origin, untouched.
        put_char(&conn, "plain", "Plain", "active", None, "imported.json");

        met_roots_to_pending(&conn).unwrap();

        assert_eq!(status_of(&conn, "maud"), "pending", "an active met root bins");
        assert_eq!(status_of(&conn, "ent"), "pending", "a superseded met root bins too (Entaeon)");
        assert_eq!(status_of(&conn, "ent2"), "active", "the finished child stays active");
        assert_eq!(status_of(&conn, "dis"), "dismissed", "dismissed is never touched");
        assert_eq!(status_of(&conn, "wwn"), "active", "a row with no origin is untouched");
        assert_eq!(status_of(&conn, "plain"), "active", "a plain card is untouched");
        // The adopted child still resolves met_in through the root's origin row.
        let lin = crate::lineage::Lineage::load(&conn).unwrap();
        assert_eq!(origin_of(&conn, &lin.root("ent2")).as_deref(), Some("Lira Vane"));
        // Idempotent: a re-run matches nothing (flipped rows are pending).
        met_roots_to_pending(&conn).unwrap();
        assert_eq!(status_of(&conn, "maud"), "pending");
        assert_eq!(status_of(&conn, "ent"), "pending");
    }

    #[test]
    fn the_bin_step_runs_on_an_existing_library_through_the_real_migration() {
        let conn = mem(); // full schema; the engine version is at the end
        put_char(&conn, "maud", "Maud", "active", None, "met in play");
        put_origin(&conn, "maud", "s1", "Lira Vane");
        // Wind the engine's recorded version back to the bin step so it re-runs
        // on this already-populated library. Every step after it is idempotent
        // (CREATE TABLE IF NOT EXISTS and add-if-missing columns).
        let idx = SCHEMA
            .steps
            .iter()
            .position(|s| matches!(s.does, Do::Run(f) if f as usize == met_roots_to_pending as fn(&Connection) -> Result<(), String> as usize))
            .expect("the bin step is in the engine schema");
        conn.execute("UPDATE schema_version SET version = ?1 WHERE owner = 'engine'", params![idx as i64]).unwrap();
        crate::schemas::migrate(&conn).unwrap();
        assert_eq!(status_of(&conn, "maud"), "pending", "the real migration flips the met root");
        // The archive columns are present after a real migration too.
        let has: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_table_info('character') WHERE name = 'archived_at'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(has, 1);
    }

    /// A library built by the base (be0ef21) ran its 30-step engine schema and
    /// recorded engine version 30. The migration is position-based: an owner's
    /// recorded version is how many of its steps have run, and only steps at or
    /// above that index run. So a NEW step only re-runs on an existing library
    /// if it sits at an index >= the recorded version. Bundle 1 inserted the bin
    /// and archive steps beside SCHEMA_ORIGIN (index 23/24), below the version-30
    /// mark, so a real pre-branch library skipped them and its met-in-play roots
    /// never flipped. This test winds a fresh library back to version 30 - exactly
    /// what a real pre-branch library looks like - and demands the bin step run.
    #[test]
    fn the_bin_step_runs_on_a_library_recorded_at_the_base_version() {
        let conn = mem(); // full new schema; the engine version is at the end
        put_char(&conn, "maud", "Maud", "active", None, "met in play");
        put_origin(&conn, "maud", "s1", "Lira Vane");
        conn.execute("UPDATE schema_version SET version = 30 WHERE owner = 'engine'", []).unwrap();
        crate::schemas::migrate(&conn).unwrap();
        assert_eq!(status_of(&conn, "maud"), "pending", "the bin step runs on a version-30 library");
        let has: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_table_info('character') WHERE name = 'archived_at'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(has, 1, "the archive columns are added on a version-30 library");
    }

    /// The migration rehearsal (spec section 5 item 12): run the app's real
    /// migrate path against a COPY of a real library.db and assert the parts-bin
    /// migration landed. Gated on KYMA_REHEARSAL_DB so the normal suite skips it;
    /// bundle 3 runs it against rehearsal/library.db and records the counts in
    /// REHEARSAL-NOTES.md.
    #[test]
    fn rehearsal_on_a_copy_of_the_real_library() {
        let path = std::env::var("KYMA_REHEARSAL_DB").unwrap_or_default();
        if path.is_empty() {
            eprintln!("rehearsal: KYMA_REHEARSAL_DB not set; skipping");
            return;
        }
        let conn = Connection::open(&path).expect("open the rehearsal copy");
        let one = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        let pairs = |sql: &str| -> Vec<(String, i64)> {
            let mut st = conn.prepare(sql).unwrap();
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<Vec<_>, _>>().unwrap()
        };
        let strings = |sql: &str| -> Vec<String> {
            let mut st = conn.prepare(sql).unwrap();
            st.query_map([], |r| r.get(0)).unwrap().collect::<Result<Vec<_>, _>>().unwrap()
        };
        let roots = "SELECT COUNT(*) FROM character_origin";
        let root_status = "SELECT status, COUNT(*) FROM character WHERE id IN (SELECT character_id FROM character_origin) GROUP BY status ORDER BY status";
        let adopted = "SELECT status, COUNT(*) FROM character WHERE parent_id IN (SELECT character_id FROM character_origin) GROUP BY status ORDER BY status";
        let dismissed = "SELECT COUNT(*) FROM character WHERE status='dismissed'";
        let cols = "SELECT name FROM pragma_table_info('character') WHERE name IN ('archived_at','prior_status') ORDER BY name";
        let integrity = "PRAGMA integrity_check";

        let pre_roots = one(roots);
        let pre_root_status = pairs(root_status);
        let pre_adopted = pairs(adopted);
        let pre_dismissed = one(dismissed);
        let pre_cols = strings(cols);
        let pre_integrity = strings(integrity);

        // The app's real migrate path, against the copy.
        crate::schemas::migrate(&conn).expect("the real migration runs against the copy");

        let post_roots = one(roots);
        let post_roots_pending = one("SELECT COUNT(*) FROM character WHERE id IN (SELECT character_id FROM character_origin) AND status='pending'");
        let post_root_status = pairs(root_status);
        let post_adopted = pairs(adopted);
        let post_dismissed = one(dismissed);
        let post_cols = strings(cols);
        let post_integrity = strings(integrity);

        println!("REHEARSAL pre: roots={pre_roots} root_status={pre_root_status:?} adopted={pre_adopted:?} dismissed={pre_dismissed} cols={pre_cols:?} integrity={pre_integrity:?}");
        println!("REHEARSAL post: roots={post_roots} roots_pending={post_roots_pending} root_status={post_root_status:?} adopted={post_adopted:?} dismissed={post_dismissed} cols={post_cols:?} integrity={post_integrity:?}");

        assert_eq!(post_roots_pending, post_roots, "every met-in-play root is pending after the migration");
        assert_eq!(post_adopted, pre_adopted, "adopted children are untouched");
        assert_eq!(post_dismissed, pre_dismissed, "dismissed rows are untouched");
        assert_eq!(post_cols, vec!["archived_at".to_string(), "prior_status".to_string()], "archive columns exist");
        assert_eq!(post_integrity, vec!["ok".to_string()], "PRAGMA integrity_check is ok");
    }

    #[test]
    fn archive_flips_the_whole_line_and_restore_puts_each_row_back() {
        let conn = mem();
        // Roster case: root (superseded) -> mid (superseded) -> head (active).
        put_char(&conn, "r", "Root", "superseded", None, "imported.json");
        put_char(&conn, "m", "Mid", "superseded", Some("r"), "edited in Kyma");
        put_char(&conn, "h", "Head", "active", Some("m"), "edited in Kyma");
        // A dismissed row in the closure stays dismissed.
        put_char(&conn, "dis", "Dismissed", "dismissed", Some("m"), "x");

        let flipped = character_archive(&conn, "h").unwrap();
        // Only the active head flips; superseded and dismissed rows are history.
        assert_eq!(flipped.len(), 1);
        assert_eq!(flipped[0].id, "h");
        let (st, at, prior): (String, Option<String>, Option<String>) = conn
            .query_row("SELECT status, archived_at, prior_status FROM character WHERE id = 'h'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!(st, "archived");
        assert!(at.is_some(), "archived_at stamped");
        assert_eq!(prior.as_deref(), Some("active"), "prior_status stamped");
        assert_eq!(status_of(&conn, "r"), "superseded", "superseded history stays");
        assert_eq!(status_of(&conn, "dis"), "dismissed", "dismissed history stays");
        assert!(list_cards(&conn).unwrap().iter().all(|c| c.id != "h"), "the head leaves the roster");

        // Restore returns the head to active and clears the stamps.
        let restored = character_restore(&conn, "h").unwrap();
        assert_eq!(restored.len(), 1);
        let (st, at, prior): (String, Option<String>, Option<String>) = conn
            .query_row("SELECT status, archived_at, prior_status FROM character WHERE id = 'h'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!((st, at, prior), ("active".to_string(), None, None), "restore clears the stamps");
        assert!(list_cards(&conn).unwrap().iter().any(|c| c.id == "h"), "the head is back in the roster");
        // A second archive of an already-archived-free line still works; a no-op restore fails loudly.
        assert!(character_restore(&conn, "h").is_err(), "nothing archived to restore");
    }

    #[test]
    fn a_binned_part_archives_to_pending_and_restores_to_pending_not_active() {
        let conn = mem();
        put_char(&conn, "part", "Maud", "pending", None, "met in play");
        put_origin(&conn, "part", "s1", "Lira Vane");
        character_archive(&conn, "part").unwrap();
        let (st, prior): (String, Option<String>) = conn
            .query_row("SELECT status, prior_status FROM character WHERE id = 'part'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((st, prior), ("archived".to_string(), Some("pending".to_string())));
        character_restore(&conn, "part").unwrap();
        assert_eq!(status_of(&conn, "part"), "pending", "a part restores to pending, never auto-enters the roster");
        assert!(list_cards(&conn).unwrap().iter().all(|c| c.id != "part"));
    }

    #[test]
    fn an_ab_pair_archives_both_variants_and_restores_both() {
        let conn = mem();
        // Root R (superseded), head H (active), fork child C (active, child of R).
        put_char(&conn, "r", "R", "superseded", None, "imported.json");
        put_char(&conn, "h", "H", "active", Some("r"), "edited in Kyma");
        put_char(&conn, "c", "C", "active", Some("r"), "branched in Kyma");
        character_archive(&conn, "r").unwrap();
        assert_eq!(status_of(&conn, "h"), "archived", "the head variant archives");
        assert_eq!(status_of(&conn, "c"), "archived", "the fork variant archives");
        character_restore(&conn, "r").unwrap();
        assert_eq!(status_of(&conn, "h"), "active", "the head variant restores to active");
        assert_eq!(status_of(&conn, "c"), "active", "the fork variant restores to active");
    }

    #[test]
    fn archiving_a_twin_never_touches_its_namesake() {
        let conn = mem();
        // Mara (active root), her twin mara2 (active child of mara, twin rule),
        // mara2's own twin mara3 (active child of mara2, twin rule again), and
        // a pending part mara2b hanging off the twin (an import-conflict row).
        put_char(&conn, "mara", "Mara", "active", None, "imported.json");
        put_char(&conn, "mara2", "Mara", "active", Some("mara"), "kept both");
        put_char(&conn, "mara3", "Mara", "active", Some("mara2"), "kept both too");
        put_char(&conn, "mara2b", "Mara", "pending", Some("mara2"), "kept both too");
        let lin = crate::lineage::Lineage::load(&conn).unwrap();
        assert_eq!(lin.root("mara2"), "mara2", "the twin is its own root");
        assert_eq!(lin.root("mara3"), "mara3", "the twin's twin is its own root too");
        // Archive the twin (its own root): the namesake is untouched, and the
        // twin's own subtree is excluded with it - mara3 is mara2's twin (a
        // separate root), and the pending part mara2b stays a part, not swept.
        character_archive(&conn, "mara2").unwrap();
        assert_eq!(status_of(&conn, "mara2"), "archived");
        assert_eq!(status_of(&conn, "mara3"), "active", "the twin's own twin is a separate character, not swept");
        assert_eq!(status_of(&conn, "mara2b"), "pending", "the twin's pending part stays a part, not swept");
        assert_eq!(status_of(&conn, "mara"), "active", "the namesake is never touched by the twin's archive");
        // The other direction, with the r2.1 twin stop: the namesake's closure
        // STOPS at the twin link. mara2's parent (mara) is 'active' at archive
        // start, so mara2 is a twin root of a separate character - it and its
        // own subtree (mara3, mara2b) are NOT swept when the namesake is archived.
        character_restore(&conn, "mara2").unwrap();
        assert_eq!(status_of(&conn, "mara2"), "active", "restore brings the twin back");
        character_archive(&conn, "mara").unwrap();
        assert_eq!(status_of(&conn, "mara"), "archived", "the namesake archives");
        assert_eq!(status_of(&conn, "mara2"), "active", "the twin-descendant row is not swept when the namesake archives");
        assert_eq!(status_of(&conn, "mara3"), "active", "nor is the twin's own twin");
        assert_eq!(status_of(&conn, "mara2b"), "pending", "nor the twin's pending part");
    }

    #[test]
    fn export_is_byte_identical_for_archived_pending_and_superseded_rows() {
        let conn = mem();
        let j = v3_json("Lenore", "Hello.");
        let parsed = parse_card(j.clone(), "json", "lenore.json".into(), j.clone().into_bytes(), None).unwrap();
        let id = import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
        let (before, _) = crate::create::export_bytes(&conn, &id).unwrap();
        // Archive the active head, then export again: reads by id, byte-identical.
        character_archive(&conn, &id).unwrap();
        let (after, _) = crate::create::export_bytes(&conn, &id).unwrap();
        assert_eq!(before, after, "archive doesn't change the export");
        // A superseded row and a pending part export their bytes by id too
        // (export has no status filter).
        let j2 = v3_json("Sup", "Hello.");
        let p2 = parse_card(j2.clone(), "json", "sup.json".into(), j2.clone().into_bytes(), None).unwrap();
        let sup = import_parsed(&conn, vec![p2], None).unwrap().added[0].id.clone();
        conn.execute("UPDATE character SET status = 'superseded' WHERE id = ?1", params![sup]).unwrap();
        let (b_sup, _) = crate::create::export_bytes(&conn, &sup).unwrap();
        assert_eq!(b_sup, j2.as_bytes(), "a superseded row exports its bytes by id");
        let j3 = v3_json("Part", "Hello.");
        let p3 = parse_card(j3.clone(), "json", "part.json".into(), j3.clone().into_bytes(), None).unwrap();
        let part = import_parsed(&conn, vec![p3], None).unwrap().added[0].id.clone();
        conn.execute("UPDATE character SET status = 'pending' WHERE id = ?1", params![part]).unwrap();
        let (b_part, _) = crate::create::export_bytes(&conn, &part).unwrap();
        assert_eq!(b_part, j3.as_bytes(), "a pending row exports its bytes by id");
    }

    #[test]
    fn the_parts_bin_lists_pending_parts_with_origin_and_the_finished_elsewhere_badge() {
        let conn = mem();
        put_char(&conn, "part", "Maud", "pending", None, "met in play");
        put_origin(&conn, "part", "s1", "Lira Vane");
        // A pending part that is finished elsewhere: an active descendant.
        put_char(&conn, "part2", "Pell", "pending", None, "met in play");
        put_origin(&conn, "part2", "s1", "Lira Vane");
        put_char(&conn, "pell2", "Pell", "active", Some("part2"), "edited in Kyma");
        // An archived part (set aside).
        put_char(&conn, "part3", "Orsk", "archived", None, "met in play");
        put_origin(&conn, "part3", "s1", "Lira Vane");

        let parts = list_parts(&conn).unwrap();
        assert_eq!(parts.len(), 3);
        let maud = parts.iter().find(|p| p.id == "part").unwrap();
        assert_eq!(maud.status, "pending");
        assert_eq!(maud.met_in.as_deref(), Some("Lira Vane"));
        assert!(maud.met_at.is_some());
        assert_eq!(maud.description, "a part, not a character.");
        assert!(!maud.finished_elsewhere);
        let pell = parts.iter().find(|p| p.id == "part2").unwrap();
        assert!(pell.finished_elsewhere, "an active descendant badges the part");
        let orsk = parts.iter().find(|p| p.id == "part3").unwrap();
        assert_eq!(orsk.status, "archived");
        // A plain active card is not a part.
        put_char(&conn, "plain", "Plain", "active", None, "imported.json");
        assert_eq!(list_parts(&conn).unwrap().len(), 3, "active cards are not parts");
    }

    #[test]
    fn the_version_family_lists_the_merged_chain_newest_first_with_forks_and_twins() {
        let conn = mem();
        // Linear family: root -> v2 -> v3 (head).
        put_char(&conn, "r", "Lin", "superseded", None, "imported.json");
        put_char(&conn, "v2", "Lin", "superseded", Some("r"), "edited in Kyma");
        put_char(&conn, "v3", "Lin", "active", Some("v2"), "edited in Kyma");
        // Distinct stamps so newest-first is deterministic.
        conn.execute("UPDATE character SET created_at = '2026-01-01T00:00:00Z' WHERE id = 'r'", []).unwrap();
        conn.execute("UPDATE character SET created_at = '2026-01-02T00:00:00Z' WHERE id = 'v2'", []).unwrap();
        conn.execute("UPDATE character SET created_at = '2026-01-03T00:00:00Z' WHERE id = 'v3'", []).unwrap();

        let fam = list_versions(&conn, "v3").unwrap();
        let ids: Vec<&str> = fam.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, vec!["v3", "v2", "r"], "newest first, the whole linear family");
        assert_eq!(fam[0].version, 3, "v3 is lineage depth 3");
        assert_eq!(fam[1].version, 2);
        assert_eq!(fam[2].version, 1, "the root is v1");
        assert_eq!(fam[0].status, "active", "the head is marked");
        assert_eq!(fam[0].source_name, "edited in Kyma");
        assert_eq!(fam[0].hash8.len(), 8, "the hash disambiguator is 8 hex");

        // A fork: both active heads share the root; the family shows both.
        put_char(&conn, "f", "Lin", "active", Some("r"), "branched in Kyma");
        conn.execute("UPDATE character SET created_at = '2026-01-04T00:00:00Z' WHERE id = 'f'", []).unwrap();
        let fam2 = list_versions(&conn, "v3").unwrap();
        let ids2: Vec<&str> = fam2.iter().map(|v| v.id.as_str()).collect();
        assert!(ids2.contains(&"f") && ids2.contains(&"v3"), "a fork's sibling appears");
        assert_eq!(ids2.len(), ids2.iter().collect::<std::collections::HashSet<_>>().len(), "deduped by id");
        let head_f = fam2.iter().find(|v| v.id == "f").unwrap();
        let head_v3 = fam2.iter().find(|v| v.id == "v3").unwrap();
        assert_eq!(head_f.status, "active");
        assert_eq!(head_v3.status, "active", "both heads are marked in use, honestly");

        // A twin is its own root: the namesake's family does not include it.
        put_char(&conn, "twin", "Twin", "active", None, "imported.json");
        let fam_twin = list_versions(&conn, "twin").unwrap();
        assert_eq!(fam_twin.len(), 1, "a twin's family is just itself");
        let fam_lin = list_versions(&conn, "r").unwrap();
        assert!(!fam_lin.iter().any(|v| v.id == "twin"), "the twin is not in the linear family");

        // No active row: the family falls back to the walked chain of the id.
        put_char(&conn, "dead", "Dead", "superseded", None, "imported.json");
        put_char(&conn, "dead2", "Dead", "superseded", Some("dead"), "edited in Kyma");
        let fam_dead = list_versions(&conn, "dead2").unwrap();
        let ids_dead: Vec<&str> = fam_dead.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids_dead, vec!["dead2", "dead"], "a family with no active row still lists its chain");
    }
}

/// Real-card check against a folder of SillyTavern cards (not in the repo):
/// `KYMA_SAMPLE_CARDS=/path cargo test --no-default-features sample_cards -- --ignored --nocapture`
#[cfg(test)]
mod sample_cards {
    use super::*;

    #[test]
    #[ignore]
    fn sample_cards_import() {
        let Ok(dir) = std::env::var("KYMA_SAMPLE_CARDS") else { return };
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let (files, skipped) = expand_paths(&[PathBuf::from(dir)]);
        let mut parsed = Vec::new();
        for f in &files {
            match parse_file(f) {
                Ok(c) => parsed.push(c),
                Err(e) => println!("FAILED {}: {e}", f.display()),
            }
        }
        let res = import_parsed(&conn, parsed, None).unwrap();
        println!("added {} skipped {skipped}", res.added.len());
        for c in list_cards(&conn).unwrap() {
            println!(
                "{} | {} | greetings {} | lorebook {:?} | tags {}",
                c.name, c.spec, 1 + c.alternate_greetings.len(), c.lorebook.map(|b| b.entries), c.tags.len()
            );
        }
    }
}
