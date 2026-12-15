//! Create: drafts, card versions and the import check (Create vertical C0–C3).
//!
//! Rules this module keeps (CREATE-VERTICAL-REVIEW-AND-BUILD-PLAN r5 §5):
//! - An imported card's row (its bytes and card JSON) is never changed. Every
//!   edit writes a new `character` row with `parent_id` pointing at the row it
//!   came from; the parent is kept as `superseded` and its library metadata
//!   (favourite, flags, play count) carries over.
//! - Drafts live in their own table and never show in the roster.
//! - Kyma-only fields (tagline, history, limits, ties) live in the
//!   `character_kyma` sidecar, never in the card JSON. Export writes them under
//!   `data.extensions.kyma`, so a SillyTavern card stays clean.
//! - Limits are phrases for now ("written, not yet tagged"); consent edges come
//!   with the assistant (C4). Nothing is inferred from tags or text (D-024).
//! - A card's author-declared limits (a Kyma card's `extensions.kyma.limits`)
//!   are recognized and locked: a later version may add to them, never remove
//!   (D-028, D-033).
//! - Import checks are computed on the CPU. Each fix writes a child version;
//!   Undo writes the next version without that fix.
//!
//! No model calls here.

use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::engine::fields::{self, Detail};
use crate::library::{self, LorebookSummary, NamedRef};

pub const CREATE_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS draft (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL DEFAULT 'character',
    fields TEXT NOT NULL,
    provenance TEXT NOT NULL DEFAULT '{}',
    parent_id TEXT,
    portrait_mime TEXT,
    portrait_bytes BLOB,
    status TEXT NOT NULL DEFAULT 'open',
    saved_as TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS character_kyma (
    character_id TEXT PRIMARY KEY REFERENCES character(id),
    tagline TEXT NOT NULL DEFAULT '',
    history TEXT NOT NULL DEFAULT '',
    limits TEXT NOT NULL DEFAULT 'null',
    author_limits TEXT NOT NULL DEFAULT 'null',
    ties TEXT NOT NULL DEFAULT '[]',
    uses TEXT NOT NULL DEFAULT '[]',
    provenance TEXT NOT NULL DEFAULT '{}'
);
CREATE TABLE IF NOT EXISTS character_portrait (
    character_id TEXT PRIMARY KEY REFERENCES character(id),
    mime TEXT NOT NULL,
    bytes BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS import_check (
    original_id TEXT PRIMARY KEY REFERENCES character(id),
    current_id TEXT NOT NULL,
    fixes TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL
);
"#;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

// ───────────────────────── shapes ─────────────────────────

/// One limits answer: a list of phrases, or the explicit word "nothing".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Answer {
    List(Vec<String>),
    Word(String),
}

impl Answer {
    fn is_nothing(&self) -> bool {
        matches!(self, Answer::Word(w) if w == "nothing")
    }
    fn items(&self) -> &[String] {
        match self {
            Answer::List(v) => v,
            Answer::Word(_) => &[],
        }
    }
}

/// The two optional limits fields (contracts: `Limits`). `declared: false`
/// reads "No consent declared". `by` is `author` (the person making or
/// owning the card) or `suggested` (a player's settings for a card whose
/// author declared none, D-033).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    #[serde(default)]
    pub wont_do: Option<Answer>,
    #[serde(default)]
    pub never_goes: Option<Answer>,
    #[serde(default)]
    pub declared: bool,
    #[serde(default = "author")]
    pub by: String,
}

fn author() -> String {
    "author".to_string()
}

/// A character draft's fields: the SillyTavern card fields plus Kyma's own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CharacterFields {
    pub name: String,
    pub description: String,
    pub personality: String,
    pub scenario: String,
    pub first_mes: String,
    pub alternate_greetings: Vec<String>,
    pub mes_example: String,
    pub system_prompt: String,
    pub post_history_instructions: String,
    pub creator: String,
    pub creator_notes: String,
    pub character_version: String,
    pub tags: Vec<String>,
    // Kyma-only (exported under extensions.kyma)
    pub tagline: String,
    pub history: String,
    pub limits: Option<Limits>,
    pub ties: Vec<Value>,
    /// Material pulled in (contracts: `MaterialUse`). Inspire uses are kept so
    /// a later publish can run `check_use(context)` honestly.
    pub uses: Vec<Value>,
    /// The card's details (D-189): canonical fields, pack fields and your own,
    /// answered in your words. Age is required.
    pub details: Vec<Detail>,
}

pub type Provenance = BTreeMap<String, String>;

#[derive(Debug, Clone, Serialize)]
pub struct Draft {
    pub id: String,
    pub kind: String,
    pub fields: CharacterFields,
    pub provenance: Provenance,
    pub parent_id: Option<String>,
    /// The parent version's name, for "editing Lenore".
    pub parent_name: Option<String>,
    pub has_portrait: bool,
    /// From the parent card; travels verbatim, never edited here.
    pub lorebook: Option<LorebookSummary>,
    /// Author-declared limits on the card this draft edits: shown and locked.
    pub author_limits: Option<Limits>,
    /// Card keys kept verbatim that no form field shows (V3 extras, extensions).
    pub kept_keys: Vec<String>,
    pub status: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DraftSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub parent_id: Option<String>,
    pub updated_at: String,
}

// ───────────────────────── reading cards ─────────────────────────

/// The field keys a card JSON's body uses for each draft field (legacy cards
/// use other names).
fn body_of(card: &Value) -> Option<&Map<String, Value>> {
    if card.get("spec").is_some() {
        card.get("data").and_then(Value::as_object)
    } else {
        card.as_object()
    }
}

/// Author-declared limits a card carries in `extensions.kyma.limits`.
/// Only a declaration made by the author counts; `suggested` ones don't.
pub fn recognized_limits(card_json: &str) -> Option<Limits> {
    let card: Value = serde_json::from_str(card_json).ok()?;
    let lim = body_of(&card)?.get("extensions")?.get("kyma")?.get("limits")?.clone();
    let lim: Limits = serde_json::from_value(lim).ok()?;
    (lim.declared && lim.by == "author").then_some(lim)
}

const SHOWN_KEYS: &[&str] = &[
    "name", "description", "personality", "scenario", "first_mes", "alternate_greetings",
    "mes_example", "system_prompt", "post_history_instructions", "creator", "creator_notes",
    "character_version", "tags",
];

fn kept_keys(card_json: &str) -> Vec<String> {
    let Ok(card) = serde_json::from_str::<Value>(card_json) else { return vec![] };
    let Some(body) = body_of(&card) else { return vec![] };
    body.keys().filter(|k| !SHOWN_KEYS.contains(&k.as_str())).cloned().collect()
}

struct Version {
    spec: String,
    card_json: String,
    source_format: String,
}

fn version(conn: &Connection, id: &str) -> Result<Version, String> {
    conn.query_row(
        "SELECT spec, card_json, source_format FROM character WHERE id = ?1",
        params![id],
        |r| Ok(Version { spec: r.get(0)?, card_json: r.get(1)?, source_format: r.get(2)? }),
    )
    .optional()
    .map_err(err)?
    .ok_or_else(|| "That character isn't in the library".to_string())
}

#[derive(Debug, Clone, Default)]
struct Sidecar {
    tagline: String,
    history: String,
    limits: Option<Limits>,
    author_limits: Option<Limits>,
    ties: Vec<Value>,
    uses: Vec<Value>,
    provenance: Provenance,
}

fn sidecar(conn: &Connection, id: &str) -> Result<Option<Sidecar>, String> {
    conn.query_row(
        "SELECT tagline, history, limits, author_limits, ties, provenance, uses FROM character_kyma WHERE character_id = ?1",
        params![id],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
            ))
        },
    )
    .optional()
    .map_err(err)?
    .map(|(tagline, history, limits, author_limits, ties, prov, uses)| {
        Ok(Sidecar {
            tagline,
            history,
            limits: serde_json::from_str(&limits).map_err(err)?,
            author_limits: serde_json::from_str(&author_limits).map_err(err)?,
            ties: serde_json::from_str(&ties).map_err(err)?,
            uses: serde_json::from_str(&uses).map_err(err)?,
            provenance: serde_json::from_str(&prov).map_err(err)?,
        })
    })
    .transpose()
}

/// Kyma fields for a version: the sidecar, or for a card made elsewhere by
/// another Kyma, what its `extensions.kyma` says.
fn kyma_fields(conn: &Connection, id: &str, card_json: &str) -> Result<Sidecar, String> {
    if let Some(s) = sidecar(conn, id)? {
        return Ok(s);
    }
    let mut s = Sidecar::default();
    if let Ok(card) = serde_json::from_str::<Value>(card_json) {
        if let Some(k) = body_of(&card).and_then(|b| b.get("extensions")).and_then(|e| e.get("kyma")) {
            s.tagline = k.get("tagline").and_then(Value::as_str).unwrap_or("").to_string();
            s.history = k.get("history").and_then(Value::as_str).unwrap_or("").to_string();
            s.ties = k.get("ties").and_then(Value::as_array).cloned().unwrap_or_default();
        }
    }
    s.author_limits = recognized_limits(card_json);
    s.limits = s.author_limits.clone();
    Ok(s)
}

/// The *Won't do* phrases in force for a version (its sidecar's limits, else
/// the author's declaration on the card), for reading into "holds to" lines.
pub fn wont_do_phrases(conn: &Connection, id: &str) -> Result<Vec<String>, String> {
    let v = version(conn, id)?;
    let k = kyma_fields(conn, id, &v.card_json)?;
    Ok(k.limits.and_then(|l| l.wont_do).map(|a| a.items().to_vec()).unwrap_or_default())
}

/// What a character holds to, for play and fights (D-065): whether limits are
/// declared, the *Won't do* phrases, and the *Never goes* phrases. A character
/// with none declared returns `declared: false` and empty lists.
pub fn limits_phrases(conn: &Connection, id: &str) -> (bool, Vec<String>, Vec<String>) {
    let Ok(v) = version(conn, id) else { return (false, vec![], vec![]) };
    let Ok(k) = kyma_fields(conn, id, &v.card_json) else { return (false, vec![], vec![]) };
    let mut wont: Vec<String> = vec![];
    let mut never: Vec<String> = vec![];
    let mut declared = false;
    // The author's locked limits and the draft's own both count.
    for l in [k.author_limits.as_ref(), k.limits.as_ref()].into_iter().flatten() {
        declared |= l.declared || l.wont_do.is_some() || l.never_goes.is_some();
        for (src, dst) in [(&l.wont_do, &mut wont), (&l.never_goes, &mut never)] {
            for p in src.as_ref().map(|a| a.items().to_vec()).unwrap_or_default() {
                if !dst.contains(&p) {
                    dst.push(p);
                }
            }
        }
    }
    (declared, wont, never)
}

/// The draft fields for an existing version, and which ones have text.
fn fields_of(conn: &Connection, id: &str) -> Result<(CharacterFields, Sidecar, Version), String> {
    let v = version(conn, id)?;
    let view = library::view_of(id.to_string(), v.spec.clone(), &v.card_json)?;
    let k = kyma_fields(conn, id, &v.card_json)?;
    // The view promotes the first alternate when first_mes is empty; a draft
    // shows the card as written, so read the raw fields back.
    let raw: Value = serde_json::from_str(&v.card_json).map_err(err)?;
    let body = body_of(&raw).cloned().unwrap_or_default();
    let legacy = v.spec == "legacy";
    let raw_str = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let first_mes = raw_str(if legacy { "char_greeting" } else { "first_mes" });
    let alternate_greetings = body
        .get("alternate_greetings")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let f = CharacterFields {
        name: view.name,
        description: view.description,
        personality: view.personality,
        scenario: view.scenario,
        first_mes,
        alternate_greetings,
        mes_example: view.mes_example,
        system_prompt: view.system_prompt,
        post_history_instructions: view.post_history_instructions,
        creator: view.creator,
        creator_notes: view.creator_notes,
        character_version: view.character_version,
        tags: view.tags,
        tagline: k.tagline.clone(),
        history: k.history.clone(),
        limits: k.limits.clone(),
        ties: k.ties.clone(),
        uses: k.uses.clone(),
        details: details_for(conn, id),
    };
    Ok((f, k, v))
}

/// A version's details for a draft: Kyma's record (or the card's own), and an
/// Age the card's words state plainly when it has no Age field yet.
fn details_for(conn: &Connection, id: &str) -> Vec<Detail> {
    let mut d = fields::details_of(conn, id);
    if fields::age_in_details(&d).is_none() {
        if let Some(y) = fields::character_age(conn, id).years {
            d.insert(0, Detail { id: fields::AGE.into(), label: "Age".into(), value: y.to_string(), ..Default::default() });
        }
    }
    d
}

/// The details as a card keeps them: blank answers dropped, labels trimmed.
/// Age must be answered (D-188); a gated pack's fields need an age of 18 or over.
fn check_details(details: &[Detail]) -> Result<Vec<Detail>, String> {
    let d: Vec<Detail> = details
        .iter()
        .filter(|x| !x.value.trim().is_empty() && !x.label.trim().is_empty())
        .map(|x| Detail {
            // Your own fields are named by their label.
            id: if x.id.starts_with("own.") { fields::own_id(&x.label) } else { x.id.clone() },
            label: x.label.trim().to_string(),
            value: x.value.trim().to_string(),
            ..x.clone()
        })
        .collect();
    let Some(age) = fields::age_in_details(&d) else {
        return Err("A character needs an age. Write it in Age (a number; adult is 18 or over).".to_string());
    };
    if d.iter().any(|x| x.gated) && !age.years.is_some_and(|y| y >= fields::ADULT_AGE) {
        return Err("Fields from gated packs need an age of 18 or over.".to_string());
    }
    Ok(d)
}

fn filled(f: &CharacterFields) -> Vec<&'static str> {
    let mut out = Vec::new();
    let pairs: [(&'static str, bool); 16] = [
        ("name", !f.name.trim().is_empty()),
        ("description", !f.description.trim().is_empty()),
        ("personality", !f.personality.trim().is_empty()),
        ("scenario", !f.scenario.trim().is_empty()),
        ("first_mes", !f.first_mes.trim().is_empty()),
        ("alternate_greetings", !f.alternate_greetings.is_empty()),
        ("mes_example", !f.mes_example.trim().is_empty()),
        ("system_prompt", !f.system_prompt.trim().is_empty()),
        ("post_history_instructions", !f.post_history_instructions.trim().is_empty()),
        ("creator", !f.creator.trim().is_empty()),
        ("creator_notes", !f.creator_notes.trim().is_empty()),
        ("character_version", !f.character_version.trim().is_empty()),
        ("tags", !f.tags.is_empty()),
        ("tagline", !f.tagline.trim().is_empty()),
        ("history", !f.history.trim().is_empty()),
        ("details", !f.details.is_empty()),
    ];
    for (k, on) in pairs {
        if on {
            out.push(k);
        }
    }
    out
}

// ───────────────────────── drafts ─────────────────────────

fn draft_row(conn: &Connection, id: &str) -> Result<Draft, String> {
    let row = conn
        .query_row(
            "SELECT kind, fields, provenance, parent_id, portrait_mime IS NOT NULL, status, updated_at
             FROM draft WHERE id = ?1",
            params![id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                ))
            },
        )
        .optional()
        .map_err(err)?
        .ok_or_else(|| "That draft isn't here any more".to_string())?;
    let (kind, fields, prov, parent_id, own_portrait, status, updated_at) = row;
    let mut d = Draft {
        id: id.to_string(),
        kind,
        fields: serde_json::from_str(&fields).map_err(err)?,
        provenance: serde_json::from_str(&prov).map_err(err)?,
        parent_id: parent_id.clone(),
        parent_name: None,
        has_portrait: own_portrait,
        lorebook: None,
        author_limits: None,
        kept_keys: Vec::new(),
        status,
        updated_at,
    };
    if let Some(pid) = parent_id {
        let v = version(conn, &pid)?;
        let view = library::view_of(pid.clone(), v.spec, &v.card_json)?;
        d.parent_name = Some(view.name);
        d.lorebook = view.lorebook;
        d.author_limits = kyma_fields(conn, &pid, &v.card_json)?.author_limits;
        d.kept_keys = kept_keys(&v.card_json);
        if !own_portrait {
            d.has_portrait = portrait_of(conn, &pid)?.is_some();
        }
    }
    Ok(d)
}

pub fn get_draft(conn: &Connection, id: &str) -> Result<Draft, String> {
    draft_row(conn, id)
}

pub fn list_drafts(conn: &Connection) -> Result<Vec<DraftSummary>, String> {
    let mut stmt = conn
        .prepare("SELECT id, fields, parent_id, updated_at FROM draft WHERE status = 'open' ORDER BY updated_at DESC")
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?))
        })
        .map_err(err)?;
    let mut out = Vec::new();
    for row in rows {
        let (id, fields, parent_id, updated_at) = row.map_err(err)?;
        let f: CharacterFields = serde_json::from_str(&fields).unwrap_or_default();
        out.push(DraftSummary { id, name: f.name, description: f.description, parent_id, updated_at });
    }
    Ok(out)
}

fn insert_draft(conn: &Connection, fields: &CharacterFields, prov: &Provenance, parent: Option<&str>) -> Result<String, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let t = now();
    conn.execute(
        "INSERT INTO draft (id, kind, fields, provenance, parent_id, created_at, updated_at)
         VALUES (?1, 'character', ?2, ?3, ?4, ?5, ?5)",
        params![id, serde_json::to_string(fields).map_err(err)?, serde_json::to_string(prov).map_err(err)?, parent, t],
    )
    .map_err(err)?;
    Ok(id)
}

/// A new character draft. `line` is what was typed on the front page; it
/// becomes the authored description.
pub fn new_draft(conn: &Connection, line: &str) -> Result<Draft, String> {
    let mut f = CharacterFields::default();
    let mut prov = Provenance::new();
    let line = line.trim();
    if !line.is_empty() {
        f.description = line.to_string();
        prov.insert("description".into(), "authored".into());
    }
    let id = insert_draft(conn, &f, &prov, None)?;
    draft_row(conn, &id)
}

/// A draft that edits an existing roster character (Reader Edit, D-034). An
/// open draft for the same version is reused, so Edit twice doesn't fork.
pub fn draft_from_character(conn: &Connection, character_id: &str) -> Result<Draft, String> {
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM draft WHERE parent_id = ?1 AND status = 'open' ORDER BY updated_at DESC LIMIT 1",
            params![character_id],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .map_err(err)?
    {
        return draft_row(conn, &id);
    }
    let (f, k, v) = fields_of(conn, character_id)?;
    let mut prov = k.provenance.clone();
    let origin = if v.source_format == "kyma" { "authored" } else { "imported" };
    for key in filled(&f) {
        prov.entry(key.to_string()).or_insert_with(|| origin.to_string());
    }
    let id = insert_draft(conn, &f, &prov, Some(character_id))?;
    draft_row(conn, &id)
}

pub fn update_draft(conn: &Connection, id: &str, fields: &CharacterFields, prov: &Provenance) -> Result<(), String> {
    let n = conn
        .execute(
            "UPDATE draft SET fields = ?2, provenance = ?3, updated_at = ?4 WHERE id = ?1 AND status = 'open'",
            params![id, serde_json::to_string(fields).map_err(err)?, serde_json::to_string(prov).map_err(err)?, now()],
        )
        .map_err(err)?;
    if n == 0 {
        return Err("That draft is already saved or set aside".to_string());
    }
    Ok(())
}

/// Set aside a draft (kept as `abandoned`, never deleted).
pub fn abandon_draft(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("UPDATE draft SET status = 'abandoned', updated_at = ?2 WHERE id = ?1 AND status = 'open'", params![id, now()])
        .map(|_| ())
        .map_err(err)
}

pub const MAX_PORTRAIT_BYTES: usize = 10 * 1024 * 1024;

/// Sniff an image's type from its first bytes: PNG, JPEG or WebP.
pub fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

pub fn set_draft_portrait(conn: &Connection, id: &str, bytes: Vec<u8>) -> Result<(), String> {
    if bytes.len() > MAX_PORTRAIT_BYTES {
        return Err("That image is larger than 10 MB".to_string());
    }
    let mime = image_mime(&bytes).ok_or_else(|| "That isn't a PNG, JPEG or WebP image".to_string())?;
    conn.execute(
        "UPDATE draft SET portrait_mime = ?2, portrait_bytes = ?3, updated_at = ?4 WHERE id = ?1",
        params![id, mime, bytes, now()],
    )
    .map(|_| ())
    .map_err(err)
}

pub fn draft_portrait_data_url(conn: &Connection, id: &str) -> Result<Option<String>, String> {
    use base64::Engine as _;
    let own: Option<(Option<String>, Option<Vec<u8>>, Option<String>)> = conn
        .query_row(
            "SELECT portrait_mime, portrait_bytes, parent_id FROM draft WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(err)?;
    let Some((mime, bytes, parent)) = own else { return Ok(None) };
    if let (Some(m), Some(b)) = (mime, bytes) {
        return Ok(Some(format!("data:{m};base64,{}", base64::engine::general_purpose::STANDARD.encode(b))));
    }
    match parent {
        Some(p) => portrait_data_url(conn, &p),
        None => Ok(None),
    }
}

// ───────────────────────── portraits ─────────────────────────

/// A version's portrait: one set in Kyma, else the PNG it was imported from.
pub fn portrait_of(conn: &Connection, id: &str) -> Result<Option<(String, Vec<u8>)>, String> {
    if let Some(p) = conn
        .query_row("SELECT mime, bytes FROM character_portrait WHERE character_id = ?1", params![id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        })
        .optional()
        .map_err(err)?
    {
        return Ok(Some(p));
    }
    let row: Option<(Option<String>, Vec<u8>)> = conn
        .query_row("SELECT portrait_mime, source_bytes FROM character WHERE id = ?1", params![id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()
        .map_err(err)?;
    Ok(row.and_then(|(m, b)| m.map(|m| (m, b))))
}

pub fn portrait_data_url(conn: &Connection, id: &str) -> Result<Option<String>, String> {
    use base64::Engine as _;
    Ok(portrait_of(conn, id)?.map(|(m, b)| format!("data:{m};base64,{}", base64::engine::general_purpose::STANDARD.encode(b))))
}

// ───────────────────────── versions ─────────────────────────

/// Make sure a card is a V2/V3 envelope so its fields live in `data`.
/// V1 and legacy cards become V2 (field names mapped); the original row is
/// untouched, this only shapes a new version.
fn as_envelope(card: Value, spec: &str) -> Value {
    if card.get("spec").is_some() && card.get("data").map(Value::is_object).unwrap_or(false) {
        return card;
    }
    let mut data = card.as_object().cloned().unwrap_or_default();
    if spec == "legacy" {
        for (old, new) in [
            ("char_name", "name"),
            ("char_persona", "description"),
            ("world_scenario", "scenario"),
            ("char_greeting", "first_mes"),
            ("example_dialogue", "mes_example"),
        ] {
            if let Some(v) = data.remove(old) {
                data.insert(new.to_string(), v);
            }
        }
    }
    json!({ "spec": "chara_card_v2", "spec_version": "2.0", "data": Value::Object(data) })
}

/// Write the draft's card fields into a card body. Keys the form doesn't show
/// (lorebook, V3 extras, extensions) are left exactly as they were.
fn write_fields(data: &mut Map<String, Value>, f: &CharacterFields) {
    let s = |v: &str| Value::String(v.to_string());
    data.insert("name".into(), s(f.name.trim()));
    data.insert("description".into(), s(&f.description));
    data.insert("personality".into(), s(&f.personality));
    data.insert("scenario".into(), s(&f.scenario));
    data.insert("first_mes".into(), s(&f.first_mes));
    data.insert("alternate_greetings".into(), json!(f.alternate_greetings));
    data.insert("mes_example".into(), s(&f.mes_example));
    data.insert("system_prompt".into(), s(&f.system_prompt));
    data.insert("post_history_instructions".into(), s(&f.post_history_instructions));
    data.insert("creator".into(), s(&f.creator));
    data.insert("creator_notes".into(), s(&f.creator_notes));
    data.insert("character_version".into(), s(&f.character_version));
    data.insert("tags".into(), json!(f.tags));
    data.entry("extensions").or_insert_with(|| json!({}));
}

/// A new card from scratch: V3, with the V2 fields every reader knows.
pub(crate) fn fresh_card(f: &CharacterFields) -> Value {
    let mut data = Map::new();
    write_fields(&mut data, f);
    data.insert("group_only_greetings".into(), json!([]));
    json!({ "spec": "chara_card_v3", "spec_version": "3.0", "data": Value::Object(data) })
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Insert a Kyma-made version (its "source" is its own card JSON). `status` is
/// the row's starting status: 'active' for a roster version, 'pending' for a
/// met-in-play part that lands in the bin (F1).
pub(crate) fn insert_version(conn: &Connection, card: &Value, parent: Option<&str>, source_name: &str, status: &str) -> Result<String, String> {
    let json_text = serde_json::to_string(card).map_err(err)?;
    let spec = card.get("spec").and_then(Value::as_str).unwrap_or("chara_card_v3").to_string();
    let body = body_of(card).cloned().unwrap_or_default();
    let get = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let id = uuid::Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO character (id, name, creator, character_version, spec, card_json, source_format,
            source_name, source_bytes, source_sha256, portrait_mime, parent_id, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'kyma', ?7, ?8, ?9, NULL, ?10, ?11, ?12)",
        params![
            id, get("name").trim(), get("creator").trim(), get("character_version"), spec, json_text,
            source_name, json_text.as_bytes(), sha256_hex(json_text.as_bytes()), parent, status, now()
        ],
    )
    .map_err(err)?;
    conn.execute("INSERT INTO character_library (character_id) VALUES (?1)", params![id]).map_err(err)?;
    Ok(id)
}

/// A character made without a draft: one the story brought in (met in play).
/// Nothing here asks for an Age; a character with none is saved as it is and
/// shows "No age stated" (D-295). The Create save still needs one (D-188).
/// `status` is 'pending' for a met-in-play part (F1: it lands in the bin, not
/// the roster) or 'active' for a card made in Kyma.
pub(crate) fn insert_character(conn: &Connection, f: &CharacterFields, source_name: &str, status: &str) -> Result<String, String> {
    let id = insert_version(conn, &fresh_card(f), None, source_name, status)?;
    write_sidecar(conn, &id, f, &None, &Provenance::new())?;
    fields::set_details(conn, &id, &f.details)?;
    Ok(id)
}

/// Promote a version to be the character's head (F2): the Reader's version
/// dropdown. Picking a version changes which version the character IS. The
/// picked row is flipped to `active` explicitly (supersede never activates),
/// the old head is superseded, library metadata carries over, and an import
/// check following the card follows the new head. On a fork, promoting one
/// sibling supersedes the other head: the A/B pair collapses to a single head,
/// and the demoted variant stays in the chain view as a superseded step. The
/// Undo toast is this same command reversed (re-promote the previous head).
pub fn character_set_head(conn: &Connection, version_id: &str) -> Result<crate::library::CardView, String> {
    let lin = crate::lineage::Lineage::load(conn)?;
    let (picked_status, root): (String, String) = conn
        .query_row("SELECT status FROM character WHERE id = ?1", params![version_id], |r| r.get(0))
        .optional()
        .map_err(err)?
        .map(|s| (s, lin.root(version_id)))
        .ok_or_else(|| "That character isn't in the library.".to_string())?;
    if matches!(picked_status.as_str(), "pending" | "archived" | "dismissed") {
        return Err(format!("That version is {picked_status}; it can't be the head."));
    }
    // The head is keyed by root, so it is same-root as the picked row by
    // construction; a character with no active row has no head to promote from.
    let head = lin
        .heads()
        .get(&root)
        .cloned()
        .ok_or_else(|| "That character has no version in the roster to promote from.".to_string())?;
    if head == version_id {
        return Err("That version is already the head.".to_string());
    }
    // Flip the picked row to active explicitly: supersede does not activate.
    conn.execute("UPDATE character SET status = 'active' WHERE id = ?1", params![version_id]).map_err(err)?;
    // The old head is superseded; favourite, like-to-play, play count, the
    // unseen mark and flags carry to the promoted version.
    supersede(conn, &head, version_id)?;
    // An import check following this card follows the new head.
    conn.execute("UPDATE import_check SET current_id = ?2 WHERE current_id = ?1", params![head, version_id]).map_err(err)?;
    crate::chat::card(conn, version_id)?.ok_or_else(|| "That character isn't in the library.".to_string())
}

/// Make a twin (F4, the head-branch case): a new `active` version that is a
/// child of the version in use, WITHOUT superseding it. The draft save
/// supersedes its parent, so branching an ACTIVE head through the draft would
/// never fire the twin rule (child + parent must both be `active`); this
/// inserts directly, the head untouched, and the twin is its own character
/// (D-101). The card starts as the head's card, verbatim; the sidecar, details
/// and portrait carry over. Branch from a superseded ancestor instead goes
/// through the draft save (superseding the already-superseded ancestor is
/// harmless and keeps the A/B pair on one root).
pub fn character_make_twin(conn: &Connection, version_id: &str) -> Result<NamedRef, String> {
    let (status, name): (String, String) = conn
        .query_row("SELECT status, name FROM character WHERE id = ?1", params![version_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(err)?
        .ok_or_else(|| "That character isn't in the library.".to_string())?;
    if status != "active" {
        return Err(format!("A twin branches from the version in use; {name} is {status}, not in use."));
    }
    let (f, k, v) = fields_of(conn, version_id)?;
    let raw: Value = serde_json::from_str(&v.card_json).map_err(err)?;
    // The twin starts as the head's card, verbatim - no write_fields.
    let card = as_envelope(raw, &v.spec);
    let twin_id = insert_version(conn, &card, Some(version_id), "branched in Kyma", "active")?;
    write_sidecar(conn, &twin_id, &f, &k.author_limits, &k.provenance)?;
    fields::set_details(conn, &twin_id, &f.details)?;
    // The portrait carries over, the same as a draft save from a parent.
    if let Some((mime, bytes)) = portrait_of(conn, version_id)? {
        conn.execute(
            "INSERT INTO character_portrait (character_id, mime, bytes) VALUES (?1, ?2, ?3)",
            params![twin_id, mime, bytes],
        )
        .map_err(err)?;
    }
    Ok(NamedRef { id: twin_id, name: f.name })
}

/// `new` takes `old`'s place in the roster: `old` is kept as `superseded`, and
/// favourite, "I like to play", play count, the unseen mark and flags carry over.
pub(crate) fn supersede(conn: &Connection, old: &str, new: &str) -> Result<(), String> {
    conn.execute("UPDATE character SET status = 'superseded' WHERE id = ?1", params![old]).map_err(err)?;
    conn.execute(
        "UPDATE character_library SET
            favorite = (SELECT favorite FROM character_library WHERE character_id = ?1),
            like_to_play = (SELECT like_to_play FROM character_library WHERE character_id = ?1),
            sessions_played = (SELECT sessions_played FROM character_library WHERE character_id = ?1),
            is_new = (SELECT is_new FROM character_library WHERE character_id = ?1)
         WHERE character_id = ?2",
        params![old, new],
    )
    .map_err(err)?;
    conn.execute(
        "INSERT OR IGNORE INTO character_flag (character_id, flag_id)
         SELECT ?2, flag_id FROM character_flag WHERE character_id = ?1",
        params![old, new],
    )
    .map_err(err)?;
    Ok(())
}

pub(crate) fn write_sidecar(conn: &Connection, id: &str, f: &CharacterFields, author_limits: &Option<Limits>, prov: &Provenance) -> Result<(), String> {
    conn.execute(
        "INSERT OR REPLACE INTO character_kyma (character_id, tagline, history, limits, author_limits, ties, provenance, uses)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            f.tagline,
            f.history,
            serde_json::to_string(&f.limits).map_err(err)?,
            serde_json::to_string(author_limits).map_err(err)?,
            serde_json::to_string(&f.ties).map_err(err)?,
            serde_json::to_string(prov).map_err(err)?,
            serde_json::to_string(&f.uses).map_err(err)?
        ],
    )
    .map(|_| ())
    .map_err(err)
}

fn clean(a: &Option<Answer>) -> Option<Answer> {
    match a {
        Some(Answer::List(v)) => {
            let v: Vec<String> = v.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            (!v.is_empty()).then_some(Answer::List(v))
        }
        Some(Answer::Word(w)) if w == "nothing" => Some(Answer::Word(w.clone())),
        _ => None,
    }
}

/// Tighten-only against the author's declaration: every author phrase stays,
/// and "nothing" can only become a list (more limits), never fewer.
fn check_tighten(author: &Limits, mine: &Option<Limits>) -> Result<(), String> {
    let Some(mine) = mine else {
        return Err("This card's author declared limits; they can't be removed".to_string());
    };
    for (a, m, label) in [
        (&author.wont_do, &mine.wont_do, "Won't do"),
        (&author.never_goes, &mine.never_goes, "Never goes"),
    ] {
        let Some(a) = a else { continue };
        if a.is_nothing() {
            if m.is_none() {
                return Err(format!("The author answered {label}; it can't be cleared"));
            }
            continue;
        }
        let have = m.as_ref().map(|x| x.items().to_vec()).unwrap_or_default();
        for item in a.items() {
            if !have.contains(item) {
                return Err(format!("\"{item}\" is the author's limit; it can be added to, not removed"));
            }
        }
    }
    Ok(())
}

/// Normalize limits before saving: blank phrases dropped, and `declared`
/// is true only when at least one half was answered.
fn normalize_limits(l: &Option<Limits>) -> Option<Limits> {
    let l = l.as_ref()?;
    let wont_do = clean(&l.wont_do);
    let never_goes = clean(&l.never_goes);
    if wont_do.is_none() && never_goes.is_none() {
        return None;
    }
    Some(Limits { wont_do, never_goes, declared: true, by: if l.by == "suggested" { l.by.clone() } else { author() } })
}

/// Save a draft to the roster. A draft with a parent writes a child version
/// that takes the parent's place; the parent row is never changed.
pub fn save_draft(conn: &Connection, id: &str) -> Result<NamedRef, String> {
    let d = draft_row(conn, id)?;
    if d.status != "open" {
        return Err("That draft is already saved or set aside".to_string());
    }
    let mut f = d.fields.clone();
    f.name = f.name.trim().to_string();
    if f.name.is_empty() {
        return Err("A character needs a name".to_string());
    }
    if f.description.trim().is_empty() {
        return Err("A character needs a description".to_string());
    }
    f.tags = f.tags.iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
    f.details = check_details(&f.details)?;
    f.limits = normalize_limits(&f.limits);
    if let Some(a) = &d.author_limits {
        check_tighten(a, &f.limits)?;
    }
    // A draft whose parent has been archived refuses to save (F5): no archived
    // → superseded clobber, no resurrection. Restore it first.
    if let Some(pid) = &d.parent_id {
        let pstatus: Option<String> = conn
            .query_row("SELECT status FROM character WHERE id = ?1", params![pid], |r| r.get(0))
            .optional()
            .map_err(err)?;
        if pstatus.as_deref() == Some("archived") {
            return Err("That character is archived. Restore it before saving an edit of it.".to_string());
        }
    }
    let card = match &d.parent_id {
        Some(pid) => {
            let v = version(conn, pid)?;
            let raw: Value = serde_json::from_str(&v.card_json).map_err(err)?;
            let mut card = as_envelope(raw, &v.spec);
            if let Some(data) = card.get_mut("data").and_then(Value::as_object_mut) {
                write_fields(data, &f);
            }
            card
        }
        None => fresh_card(&f),
    };
    let source_name = if d.parent_id.is_some() { "edited in Kyma" } else { "made in Kyma" };
    let new_id = insert_version(conn, &card, d.parent_id.as_deref(), source_name, "active")?;
    write_sidecar(conn, &new_id, &f, &d.author_limits, &d.provenance)?;
    fields::set_details(conn, &new_id, &f.details)?;
    // Portrait: the draft's own, else the parent's carries over.
    let own: Option<(String, Vec<u8>)> = conn
        .query_row("SELECT portrait_mime, portrait_bytes FROM draft WHERE id = ?1 AND portrait_mime IS NOT NULL", params![id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()
        .map_err(err)?;
    let portrait = match own {
        Some(p) => Some(p),
        None => match &d.parent_id {
            Some(pid) => portrait_of(conn, pid)?,
            None => None,
        },
    };
    if let Some((mime, bytes)) = portrait {
        conn.execute(
            "INSERT INTO character_portrait (character_id, mime, bytes) VALUES (?1, ?2, ?3)",
            params![new_id, mime, bytes],
        )
        .map_err(err)?;
    }
    if let Some(pid) = &d.parent_id {
        supersede(conn, pid, &new_id)?;
        // An import check following this card follows the new version.
        conn.execute("UPDATE import_check SET current_id = ?2 WHERE current_id = ?1", params![pid, new_id]).map_err(err)?;
    }
    conn.execute(
        "UPDATE draft SET status = 'saved', saved_as = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, new_id, now()],
    )
    .map_err(err)?;
    Ok(NamedRef { id: new_id, name: f.name })
}

// ───────────────────────── book edits (B1b) ─────────────────────────

/// One entry of a character's book as the Lore tab writes it.
#[derive(Debug, Clone, Default, serde::Deserialize, serde::Serialize, PartialEq)]
pub struct EntryEdit {
    pub title: String,
    #[serde(default)]
    pub keys: Vec<String>,
    pub text: String,
    #[serde(default)]
    pub constant: bool,
}

/// The uid play reads for the entry at `i` (as `lore::read_book` does).
fn entry_uid(e: &Value, i: &str) -> String {
    e.get("id")
        .or_else(|| e.get("uid"))
        .map(|u| u.to_string().trim_matches('"').to_string())
        .filter(|u| !u.is_empty() && u != "null")
        .unwrap_or_else(|| i.to_string())
}

/// Change a character's book: add an entry (`uid` None), change one, or
/// remove one (`edit` None). It's an edit like any other (D-266): the card
/// as it was stays as the version before, the new version takes its place in
/// the roster with the changed book, and nothing asks. Returns the new
/// version's id. Entries keep their uid, so their sorts follow (B1a).
pub fn book_edit(conn: &Connection, id: &str, uid: Option<&str>, edit: Option<&EntryEdit>) -> Result<String, String> {
    if let Some(e) = edit {
        if e.title.trim().is_empty() || e.text.trim().is_empty() {
            return Err("An entry needs a title and some text.".into());
        }
    }
    let keys = |e: &EntryEdit| -> Vec<String> { e.keys.iter().map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect() };
    rewrite_book(conn, id, |list| {
        match (uid, edit) {
            (Some(u), Some(e)) => {
                let (_, entry) = list.iter_mut().find(|(x, _)| x == u).ok_or("That entry isn't in the book any more.")?;
                entry["name"] = json!(e.title.trim());
                entry["comment"] = json!(e.title.trim());
                entry["keys"] = json!(keys(e));
                entry["content"] = json!(e.text.trim());
                entry["constant"] = json!(e.constant);
            }
            (Some(u), None) => {
                let before = list.len();
                list.retain(|(x, _)| x != u);
                if list.len() == before {
                    return Err("That entry isn't in the book any more.".into());
                }
            }
            (None, Some(e)) => {
                let next = next_uid(list);
                list.push((
                    next.to_string(),
                    json!({ "id": next, "keys": keys(e), "name": e.title.trim(), "comment": e.title.trim(), "content": e.text.trim(),
                            "enabled": true, "constant": e.constant, "selective": false, "secondary_keys": [], "insertion_order": 100, "extensions": {} }),
                ));
            }
            (None, None) => return Err("Nothing to change.".into()),
        }
        Ok(())
    })
}

fn next_uid(list: &[(String, Value)]) -> i64 {
    list.iter().filter_map(|(u, _)| u.parse::<i64>().ok()).max().map(|n| n + 1).unwrap_or(0).max(list.len() as i64)
}

/// Add a lorebook's entries to a character's book, as they came (keys,
/// secondary keys, flags), each with a fresh uid: one new version (D-258,
/// a book about one character joins theirs; D-266, without a question).
pub fn book_add(conn: &Connection, id: &str, entries: &[Value]) -> Result<String, String> {
    if entries.is_empty() {
        return Err("That book has no entries to add.".into());
    }
    rewrite_book(conn, id, |list| {
        for e in entries {
            let next = next_uid(list);
            let mut e = e.clone();
            if let Some(o) = e.as_object_mut() {
                o.remove("uid");
                o.insert("id".into(), json!(next));
                // World info names its keys `key`; a card book `keys`.
                if let Some(k) = o.remove("key") {
                    o.entry("keys").or_insert(k);
                }
                if let Some(k) = o.remove("keysecondary") {
                    o.entry("secondary_keys").or_insert(k);
                }
                if let Some(d) = o.remove("disable") {
                    o.entry("enabled").or_insert(json!(!d.as_bool().unwrap_or(false)));
                }
            }
            list.push((next.to_string(), e));
        }
        Ok(())
    })
}

/// Change a character's book through `change` and save the result as its
/// next version, carrying the Kyma fields, details and portrait along.
fn rewrite_book(conn: &Connection, id: &str, change: impl FnOnce(&mut Vec<(String, Value)>) -> Result<(), String>) -> Result<String, String> {
    rewrite_data(conn, id, |data, name| {
        let book = data.entry("character_book").or_insert_with(|| json!({ "name": format!("{name}'s book"), "entries": [] }));
        if !book.is_object() {
            *book = json!({ "name": format!("{name}'s book"), "entries": [] });
        }
        // One list to work on, whatever shape the book came in (a map keeps its keys as uids).
        let mut list: Vec<(String, Value)> = match book.get("entries") {
            Some(Value::Object(m)) => m.iter().map(|(k, e)| (entry_uid(e, k), e.clone())).collect(),
            Some(Value::Array(a)) => a.iter().enumerate().map(|(i, e)| (entry_uid(e, &i.to_string()), e.clone())).collect(),
            _ => vec![],
        };
        change(&mut list)?;
        // Written back as a list with each uid on its entry, so the uids stay put.
        let entries: Vec<Value> = list
            .into_iter()
            .map(|(u, mut e)| {
                if e.get("id").is_none() && e.get("uid").is_none() {
                    e["id"] = u.parse::<i64>().map(Value::from).unwrap_or(Value::String(u));
                }
                e
            })
            .collect();
        book["entries"] = Value::Array(entries);
        Ok(())
    })
}

/// An edit that makes the next version of a saved character without a draft
/// (D-266): `change` gets the card's `data` and the character's name. The
/// version before stays; the new one takes its place in the roster with the
/// sidecar, details and portrait carried over. Returns the new version's id.
pub(crate) fn rewrite_data(conn: &Connection, id: &str, change: impl FnOnce(&mut Map<String, Value>, &str) -> Result<(), String>) -> Result<String, String> {
    let v = version(conn, id)?;
    let raw: Value = serde_json::from_str(&v.card_json).map_err(err)?;
    let mut card = as_envelope(raw, &v.spec);
    let name = card["data"]["name"].as_str().unwrap_or("").trim().to_string();
    let data = card.get_mut("data").and_then(Value::as_object_mut).ok_or("That card has no data to change.")?;
    change(data, &name)?;
    let new_id = insert_version(conn, &card, Some(id), "edited in Kyma", "active")?;
    conn.execute(
        "INSERT INTO character_kyma (character_id, tagline, history, limits, author_limits, ties, provenance, uses)
         SELECT ?2, tagline, history, limits, author_limits, ties, provenance, uses FROM character_kyma WHERE character_id = ?1",
        params![id, new_id],
    )
    .map_err(err)?;
    fields::set_details(conn, &new_id, &fields::details_of(conn, id))?;
    if let Some((mime, bytes)) = portrait_of(conn, id)? {
        conn.execute("INSERT INTO character_portrait (character_id, mime, bytes) VALUES (?1, ?2, ?3)", params![new_id, mime, bytes]).map_err(err)?;
    }
    supersede(conn, id, &new_id)?;
    conn.execute("UPDATE import_check SET current_id = ?2 WHERE current_id = ?1", params![id, new_id]).map_err(err)?;
    Ok(new_id)
}

// ───────────────────────── export ─────────────────────────

/// The card JSON as it leaves Kyma: Kyma's fields under `data.extensions.kyma`
/// (with the parent version's hash), everything else as stored.
fn export_card(conn: &Connection, id: &str, v: &Version) -> Result<Value, String> {
    let mut card: Value = serde_json::from_str(&v.card_json).map_err(err)?;
    // The card's abilities (slice 5, `extensions.kyma.powers`) are the card's own; they travel through the rewrite below.
    let powers = card.pointer("/data/extensions/kyma/powers").cloned();
    let Some(k) = sidecar(conn, id)? else { return Ok(card) };
    let parent: Option<(String, String)> = conn
        .query_row(
            "SELECT p.id, p.source_sha256 FROM character c JOIN character p ON p.id = c.parent_id WHERE c.id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(err)?;
    let mut kyma = Map::new();
    kyma.insert("version".into(), json!(1));
    if !k.tagline.is_empty() {
        kyma.insert("tagline".into(), json!(k.tagline));
    }
    if !k.history.is_empty() {
        kyma.insert("history".into(), json!(k.history));
    }
    if let Some(l) = &k.limits {
        kyma.insert("limits".into(), serde_json::to_value(l).map_err(err)?);
    }
    if !k.ties.is_empty() {
        kyma.insert("ties".into(), json!(k.ties));
    }
    if !k.uses.is_empty() {
        kyma.insert("uses".into(), json!(k.uses));
    }
    if !k.provenance.is_empty() {
        kyma.insert("provenance".into(), json!(k.provenance));
    }
    if let Some(p) = powers.filter(|p| p.as_array().is_some_and(|a| !a.is_empty())) {
        kyma.insert("powers".into(), p);
    }
    // The details, for any engine reading the card (D-189); the age also on its own.
    let details = fields::details_of(conn, id);
    if let Some(y) = fields::age_in_details(&details).and_then(|a| a.years) {
        kyma.insert("age".into(), json!(y));
    }
    if !details.is_empty() {
        kyma.insert("details".into(), serde_json::to_value(&details).map_err(err)?);
    }
    if let Some((pid, sha)) = parent {
        kyma.insert("parent".into(), json!({ "id": pid, "sha256": sha }));
    }
    // An outside agent's stamp travels with every version (D-312), so a Kyma
    // version brought back is still that agent's character.
    if let Some(src) = crate::agent::source_of(&card) {
        kyma.insert("source".into(), serde_json::to_value(src).map_err(err)?);
        // What the person carries travels with the file (D-316): the standing
        // state rides the export, so an agent that reads the card back sees
        // what their character walked in with.
        if let Some(h) = crate::agent::held(conn, id)? {
            kyma.insert("retained_state".into(), json!(h.text));
        }
    }
    if let Some(data) = card.get_mut("data").and_then(Value::as_object_mut) {
        let ext = data.entry("extensions").or_insert_with(|| json!({}));
        if let Some(ext) = ext.as_object_mut() {
            ext.insert("kyma".into(), Value::Object(kyma));
        }
    }
    Ok(card)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for b in bytes {
        c ^= *b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// A PNG with the card in `ccv3` (as stored) and `chara` (the same data as a
/// V2 envelope, for older readers). Old card chunks are dropped.
pub fn png_with_card(png: &[u8], card: &Value) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    const SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
    if !png.starts_with(SIG) {
        return Err("not a PNG".to_string());
    }
    let mut v2 = card.clone();
    v2["spec"] = json!("chara_card_v2");
    v2["spec_version"] = json!("2.0");
    let chunk = |key: &str, val: &Value| -> Result<Vec<u8>, String> {
        let mut data = key.as_bytes().to_vec();
        data.push(0);
        data.extend(base64::engine::general_purpose::STANDARD.encode(serde_json::to_string(val).map_err(err)?).as_bytes());
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        let mut typed = b"tEXt".to_vec();
        typed.extend(&data);
        out.extend(&typed);
        out.extend(crc32(&typed).to_be_bytes());
        Ok(out)
    };
    let mut out = SIG.to_vec();
    let mut i = 8usize;
    while i + 8 <= png.len() {
        let len = u32::from_be_bytes([png[i], png[i + 1], png[i + 2], png[i + 3]]) as usize;
        let kind = &png[i + 4..i + 8];
        let end = (i + 12 + len).min(png.len());
        let is_card = kind == b"tEXt" && {
            let data = &png[i + 8..(i + 8 + len).min(png.len())];
            let key = data.iter().position(|b| *b == 0).map(|n| data[..n].to_ascii_lowercase()).unwrap_or_default();
            key == b"chara" || key == b"ccv3"
        };
        if kind == b"IEND" {
            out.extend(chunk("chara", &v2)?);
            out.extend(chunk("ccv3", card)?);
        }
        if !is_card {
            out.extend(&png[i..end]);
        }
        if kind == b"IEND" {
            break;
        }
        i = end;
    }
    Ok(out)
}

/// What an export writes. An unedited import is its original file, byte for
/// byte. A Kyma version is JSON, or a PNG when it has a PNG portrait.
pub fn export_bytes(conn: &Connection, id: &str) -> Result<(Vec<u8>, &'static str), String> {
    let v = version(conn, id)?;
    if v.source_format == "png" || v.source_format == "json" {
        let bytes: Vec<u8> = conn
            .query_row("SELECT source_bytes FROM character WHERE id = ?1", params![id], |r| r.get(0))
            .map_err(err)?;
        let ext = if v.source_format == "png" { "png" } else { "json" };
        // A pasted card's bytes are its JSON text, so this holds for it too.
        return Ok((bytes, ext));
    }
    let card = export_card(conn, id, &v)?;
    if let Some((mime, png)) = portrait_of(conn, id)? {
        if mime == "image/png" {
            return Ok((png_with_card(&png, &card)?, "png"));
        }
    }
    Ok((serde_json::to_vec_pretty(&card).map_err(err)?, "json"))
}

/// The character's source version as it came in, byte for byte: for a card
/// compiled from an outside agent, what that agent's compiler wrote, without
/// anything Kyma added since (R1.5, D-313). `None` for a card made in Kyma.
pub fn export_source_bytes(conn: &Connection, id: &str) -> Result<Option<(Vec<u8>, &'static str)>, String> {
    let Some((src, _)) = crate::agent::source_row(conn, id)? else { return Ok(None) };
    let (fmt, bytes): (String, Vec<u8>) = conn
        .query_row("SELECT source_format, source_bytes FROM character WHERE id = ?1", params![src], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?;
    Ok(Some((bytes, if fmt == "png" { "png" } else { "json" })))
}

// ───────────────────────── import check ─────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct ImportCheck {
    /// first-message | tags | limits | lorebook | creator
    pub id: String,
    /// look (△, a fix), optional (○), info, ok (✓)
    pub level: String,
    pub message: String,
    /// The fix recorded for this check, if any.
    pub resolution: Option<Value>,
    /// Extra facts the row shows (alternates, tag text, entry count…).
    pub detail: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckedCard {
    pub original_id: String,
    pub current_id: String,
    pub name: String,
    pub file: String,
    pub checks: Vec<ImportCheck>,
    /// Open △ / ○ rows. Zero means the card skips itself in the queue.
    pub open: usize,
}

fn fixes_of(conn: &Connection, original: &str) -> Result<(String, Map<String, Value>), String> {
    let row: Option<(String, String)> = conn
        .query_row("SELECT current_id, fixes FROM import_check WHERE original_id = ?1", params![original], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()
        .map_err(err)?;
    match row {
        Some((cur, fixes)) => Ok((cur, serde_json::from_str(&fixes).map_err(err)?)),
        None => Ok((original.to_string(), Map::new())),
    }
}

fn split_tag_strings(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        for part in t.split(',') {
            let p = part.trim().to_string();
            if !p.is_empty() && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// The checks for one imported card, read from the original (so a fix never
/// hides the reason it was made).
pub fn check_card(conn: &Connection, original: &str) -> Result<CheckedCard, String> {
    let (current, fixes) = fixes_of(conn, original)?;
    let v = version(conn, original)?;
    let file: String = conn
        .query_row("SELECT source_name FROM character WHERE id = ?1", params![original], |r| r.get(0))
        .map_err(err)?;
    let raw: Value = serde_json::from_str(&v.card_json).map_err(err)?;
    let view = library::view_of(original.to_string(), v.spec.clone(), &v.card_json)?;
    let body = body_of(&raw).cloned().unwrap_or_default();
    let raw_first = body
        .get(if v.spec == "legacy" { "char_greeting" } else { "first_mes" })
        .and_then(Value::as_str)
        .unwrap_or("");
    let alts: Vec<String> = body
        .get("alternate_greetings")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let fix = |k: &str| fixes.get(k).cloned();
    let mut checks = Vec::new();

    if raw_first.trim().is_empty() {
        let usable: Vec<&String> = alts.iter().filter(|a| !a.trim().is_empty()).collect();
        checks.push(ImportCheck {
            id: "first-message".into(),
            level: if usable.is_empty() { "optional".into() } else { "look".into() },
            message: if usable.is_empty() {
                "First message empty".into()
            } else {
                format!("First message empty · {} {}", usable.len(), if usable.len() == 1 { "alternate" } else { "alternates" })
            },
            resolution: fix("first-message"),
            detail: json!({ "alternates": alts }),
        });
    }
    if view.tags.iter().any(|t| t.contains(',')) {
        let split = split_tag_strings(&view.tags);
        checks.push(ImportCheck {
            id: "tags".into(),
            level: "look".into(),
            message: "Tags came in as one string".into(),
            resolution: fix("tags"),
            detail: json!({ "tags": view.tags, "split": split }),
        });
    }
    match recognized_limits(&v.card_json) {
        Some(l) => checks.push(ImportCheck {
            id: "limits".into(),
            level: "info".into(),
            message: "The author declared limits. They're kept and locked".into(),
            resolution: None,
            detail: json!({ "limits": l }),
        }),
        None => checks.push(ImportCheck {
            id: "limits".into(),
            level: "optional".into(),
            message: "No consent declared".into(),
            resolution: fix("limits"),
            detail: json!({}),
        }),
    }
    if let Some(book) = &view.lorebook {
        checks.push(ImportCheck {
            id: "lorebook".into(),
            level: "optional".into(),
            message: format!("{} lore {}, verbatim", book.entries, if book.entries == 1 { "entry" } else { "entries" }),
            resolution: fix("lorebook"),
            detail: json!({ "entries": book.entries, "name": book.name }),
        });
    }
    checks.push(ImportCheck {
        id: "creator".into(),
        level: "info".into(),
        message: if view.creator.is_empty() { "No creator named".into() } else { format!("Creator: {}", view.creator) },
        resolution: None,
        detail: json!({ "creator": view.creator }),
    });
    let open = checks
        .iter()
        .filter(|c| (c.level == "look" || c.level == "optional") && c.resolution.is_none())
        .count();
    Ok(CheckedCard { original_id: original.to_string(), current_id: current, name: view.name, file, checks, open })
}

/// Which of these cards need a look (any open △ row). The roster toast
/// counts these; cards with only optional rows don't nag.
pub fn needs_a_look(conn: &Connection, ids: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for id in ids {
        let c = check_card(conn, id)?;
        if c.checks.iter().any(|x| x.level == "look" && x.resolution.is_none()) {
            out.push(id.clone());
        }
    }
    Ok(out)
}

/// Rebuild the card from the original with every recorded fix applied.
/// Returns None when no fix changes the card (only Leave / Later).
fn apply_fixes(conn: &Connection, original: &str, fixes: &Map<String, Value>) -> Result<Option<(Value, Option<Limits>)>, String> {
    let v = version(conn, original)?;
    let raw: Value = serde_json::from_str(&v.card_json).map_err(err)?;
    let mut card = as_envelope(raw, &v.spec);
    let mut changed = false;
    let mut limits = None;
    {
        let data = card.get_mut("data").and_then(Value::as_object_mut).ok_or("card has no data")?;
        if let Some(i) = fixes.get("first-message").and_then(|f| f.get("use")).and_then(Value::as_u64) {
            let alt = data
                .get("alternate_greetings")
                .and_then(Value::as_array)
                .and_then(|a| a.get(i as usize))
                .and_then(Value::as_str)
                .ok_or("That greeting isn't on the card")?
                .to_string();
            data.insert("first_mes".into(), json!(alt));
            changed = true;
        }
        if fixes.get("tags").and_then(|f| f.get("split")).is_some() {
            let tags: Vec<String> = data
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            data.insert("tags".into(), json!(split_tag_strings(&tags)));
            changed = true;
        }
    }
    if let Some(s) = fixes.get("limits").and_then(|f| f.get("suggested")) {
        let mut l: Limits = serde_json::from_value(s.clone()).map_err(err)?;
        l.by = "suggested".into();
        limits = normalize_limits(&Some(l)).map(|mut l| {
            l.by = "suggested".into();
            l
        });
        changed = true;
    }
    Ok(changed.then_some((card, limits)))
}

/// Record a fix (or Leave / Later / Undo with `fix: null`) and write the
/// version that results. Returns the card's checks afterwards.
pub fn set_fix(conn: &Connection, original: &str, check: &str, fix: Option<Value>) -> Result<CheckedCard, String> {
    let (current, mut fixes) = fixes_of(conn, original)?;
    // A card that already carries author limits can't take suggested ones.
    if check == "limits" && fix.as_ref().and_then(|f| f.get("suggested")).is_some() {
        let v = version(conn, original)?;
        if recognized_limits(&v.card_json).is_some() {
            return Err("This card's author declared limits; those stand".to_string());
        }
    }
    let before = apply_fixes(conn, original, &fixes)?.map(|(c, l)| (serde_json::to_string(&c).unwrap_or_default(), l));
    match fix {
        Some(f) => fixes.insert(check.to_string(), f),
        None => fixes.remove(check),
    };
    let after = apply_fixes(conn, original, &fixes)?;
    let after_key = after.as_ref().map(|(c, l)| (serde_json::to_string(c).unwrap_or_default(), l.clone()));
    let mut new_current = current.clone();
    if after_key != before {
        match after {
            Some((card, limits)) => {
                let id = insert_version(conn, &card, Some(&current), "fixed in Kyma's import check", "active")?;
                let (f, k, _) = fields_of(conn, &current)?;
                let mut f = f;
                f.limits = limits.or(k.author_limits.clone());
                let mut prov = k.provenance.clone();
                let origin = "imported";
                for key in filled(&f) {
                    prov.entry(key.to_string()).or_insert_with(|| origin.to_string());
                }
                write_sidecar(conn, &id, &f, &k.author_limits, &prov)?;
                if let Some((mime, bytes)) = portrait_of(conn, &current)? {
                    conn.execute(
                        "INSERT INTO character_portrait (character_id, mime, bytes) VALUES (?1, ?2, ?3)",
                        params![id, mime, bytes],
                    )
                    .map_err(err)?;
                }
                supersede(conn, &current, &id)?;
                new_current = id;
            }
            None => {
                // Every changing fix undone: the original comes back as it was.
                if current != original {
                    supersede(conn, &current, original)?;
                    conn.execute("UPDATE character SET status = 'active' WHERE id = ?1", params![original]).map_err(err)?;
                    new_current = original.to_string();
                }
            }
        }
    }
    conn.execute(
        "INSERT INTO import_check (original_id, current_id, fixes, created_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(original_id) DO UPDATE SET current_id = excluded.current_id, fixes = excluded.fixes",
        params![original, new_current, serde_json::to_string(&fixes).map_err(err)?, now()],
    )
    .map_err(err)?;
    check_card(conn, original)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{import_parsed, list_cards, parse_card};
    use crate::schemas::migrate;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c
    }

    fn v3(name: &str, first: &str, tags: &[&str]) -> String {
        json!({
            "spec": "chara_card_v3", "spec_version": "3.0",
            "data": {
                "name": name, "description": "Keeper of the northern light.", "creator": "inkwell",
                "first_mes": first, "alternate_greetings": ["The lamp room, after the storm.", "Low tide."],
                "tags": tags, "group_only_greetings": [], "nickname": "Len",
                "extensions": {"x_unknown": {"keep": true}},
                "character_book": {"name": "Book", "entries": [{"id": 0, "keys": ["k"], "content": "c", "enabled": true, "insertion_order": 1}]}
            }
        })
        .to_string()
    }

    fn import(conn: &Connection, json_text: &str) -> String {
        let p = parse_card(json_text.to_string(), "json", "lenore.json".into(), json_text.as_bytes().to_vec(), None).unwrap();
        import_parsed(conn, vec![p], None).unwrap().added[0].id.clone()
    }

    fn original_bytes(conn: &Connection, id: &str) -> (String, Vec<u8>) {
        conn.query_row("SELECT card_json, source_bytes FROM character WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    }

    /// Every saved card states an age (D-188).
    fn with_age(f: &mut CharacterFields) {
        if fields::age_in_details(&f.details).is_none() {
            f.details.push(Detail { id: "age".into(), label: "Age".into(), value: "30".into(), ..Default::default() });
        }
    }

    #[test]
    fn unedited_import_exports_byte_identical() {
        let conn = mem();
        let j = v3("Lenore", "Hello.", &["gothic"]);
        let id = import(&conn, &j);
        let (bytes, ext) = export_bytes(&conn, &id).unwrap();
        assert_eq!(ext, "json");
        assert_eq!(bytes, j.as_bytes());
    }

    fn agent_card(name: &str, desc: &str, rev: &str, lore: &[(&str, &str)]) -> String {
        let entries: Vec<Value> = lore.iter().map(|(n, c)| json!({"comment": n, "keys": [n], "content": c, "enabled": true})).collect();
        serde_json::to_string_pretty(&json!({
            "spec": "chara_card_v3", "spec_version": "3.0",
            "data": {
                "name": name, "description": desc, "creator": "agent-compiler", "first_mes": "Hello.",
                "character_version": rev, "source": [format!("agent:yuki-0@{rev}")],
                "character_book": {"name": "Self", "entries": entries},
                "extensions": {"kyma": {"source": {"agent_id": "yuki-0", "rev": rev, "compiler": "test", "compiler_version": "0"}}}
            }
        }))
        .unwrap()
    }

    fn import_all(conn: &Connection, json_text: &str) -> crate::library::ImportResult {
        let p = parse_card(json_text.to_string(), "json", "agent.json".into(), json_text.as_bytes().to_vec(), None).unwrap();
        import_parsed(conn, vec![p], None).unwrap()
    }

    fn status(conn: &Connection, id: &str) -> String {
        conn.query_row("SELECT status FROM character WHERE id = ?1", params![id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn an_agent_recompile_with_nothing_new_makes_no_version() {
        let conn = mem();
        let first = import_all(&conn, &agent_card("Yuki", "A synthetic woman.", "r1", &[("Home", "The tower.")]));
        let id = first.added[0].id.clone();
        // A new rev, the same material, written in another key order and spacing.
        let again = agent_card("Yuki", "A synthetic woman.", "r2", &[("Home", "The tower.")]).replace("  ", "\t");
        let out = import_all(&conn, &again);
        assert!(out.added.is_empty() && out.conflicts.is_empty() && out.recompiled.is_empty());
        assert_eq!(out.rechecked[0].id, id);
        assert_eq!(list_cards(&conn).unwrap().len(), 1);
        let checks = crate::agent::checks_of(&conn, "yuki-0").unwrap();
        assert_eq!((checks[0].rev.as_str(), checks[0].outcome.as_str()), ("r2", "unchanged"));
    }

    #[test]
    fn an_agent_recompile_with_new_material_is_the_next_version_even_renamed() {
        let conn = mem();
        let id = import_all(&conn, &agent_card("Yuki", "A synthetic woman.", "r1", &[("Home", "The tower."), ("Old", "x")])).added[0].id.clone();
        let out = import_all(&conn, &agent_card("Yuki-chan", "A synthetic woman.", "r2", &[("Home", "The tower, rebuilt."), ("Sister", "Forma.")]));
        assert!(out.conflicts.is_empty(), "matched by agent id, not by name");
        let r = &out.recompiled[0];
        assert_eq!(r.previous.id, id);
        assert_eq!(r.changed, vec!["lore added: Sister", "lore changed: Home", "lore removed: Old", "name"]);
        assert!(!r.set_aside);
        assert_eq!(status(&conn, &id), "superseded");
        let cards = list_cards(&conn).unwrap();
        assert_eq!((cards.len(), cards[0].name.as_str()), (1, "Yuki-chan"));
        assert_eq!(cards[0].agent_source.as_ref().map(|s| s.rev.as_str()), Some("r2"));
        let lin = crate::lineage::Lineage::load(&conn).unwrap();
        assert_eq!(lin.root(&r.incoming.id), lin.root(&id), "one character across the recompile");
    }

    #[test]
    fn a_kyma_edit_keeps_the_stamp_and_a_recompile_sets_it_aside() {
        let conn = mem();
        let src = agent_card("Yuki", "A synthetic woman.", "r1", &[("Home", "The tower.")]);
        let id = import_all(&conn, &src).added[0].id.clone();
        let d = draft_from_character(&conn, &id).unwrap();
        let mut f = d.fields.clone();
        with_age(&mut f);
        f.personality = "Edited in Kyma.".into();
        update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
        let edited = save_draft(&conn, &d.id).unwrap();
        // The edit is still that agent's character, and its export says so.
        let (bytes, _) = export_bytes(&conn, &edited.id).unwrap();
        let exported: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(crate::agent::source_of(&exported).unwrap().agent_id, "yuki-0");
        // The source export is what the compiler wrote, byte for byte, and it comes back as unchanged.
        let (orig, _) = export_source_bytes(&conn, &edited.id).unwrap().unwrap();
        assert_eq!(orig, src.as_bytes());
        let back = import_all(&conn, std::str::from_utf8(&orig).unwrap());
        assert_eq!(back.rechecked[0].id, edited.id);
        // Bringing the Kyma version itself back makes no version either.
        let back2 = import_all(&conn, std::str::from_utf8(&bytes).unwrap());
        assert_eq!(back2.rechecked.len(), 1);
        // A recompile with new material starts from the source; the edit stays in history.
        let out = import_all(&conn, &agent_card("Yuki", "A synthetic woman, taller.", "r2", &[("Home", "The tower.")]));
        let r = &out.recompiled[0];
        assert_eq!((r.previous.id.as_str(), r.set_aside), (edited.id.as_str(), true));
        assert_eq!(r.changed, vec!["description"]);
        assert_eq!(status(&conn, &edited.id), "superseded");
        assert_eq!(list_cards(&conn).unwrap()[0].personality, "");
    }

    fn kyma_edit(conn: &Connection, id: &str, personality: &str, tagline: &str) -> String {
        let d = draft_from_character(conn, id).unwrap();
        let mut f = d.fields.clone();
        with_age(&mut f);
        f.personality = personality.into();
        f.tagline = tagline.into();
        update_draft(conn, &d.id, &f, &d.provenance).unwrap();
        save_draft(conn, &d.id).unwrap().id
    }

    #[test]
    fn an_edited_agent_character_is_marked_diverged() {
        let conn = mem();
        let id = import_all(&conn, &agent_card("Yuki", "A synthetic woman.", "r1", &[])).added[0].id.clone();
        assert!(list_cards(&conn).unwrap()[0].diverged.is_empty(), "the import is the source");
        kyma_edit(&conn, &id, "Edited in Kyma.", "");
        assert_eq!(list_cards(&conn).unwrap()[0].diverged, vec!["personality"]);
    }

    #[test]
    fn with_carry_over_on_the_kyma_edits_ride_on_top_of_a_recompile() {
        let conn = mem();
        crate::engine::settings::set(&conn, crate::agent::CARRY_DEFAULT_KEY, "on").unwrap();
        let id = import_all(&conn, &agent_card("Yuki", "A synthetic woman.", "r1", &[])).added[0].id.clone();
        let edited = kyma_edit(&conn, &id, "Edited in Kyma.", "keeper of the tower");
        let out = import_all(&conn, &agent_card("Yuki", "A synthetic woman, taller.", "r2", &[]));
        let r = &out.recompiled[0];
        assert_eq!((r.carried.clone(), r.conflicts.is_empty(), r.set_aside), (vec!["personality".to_string()], true, false));
        let cards = list_cards(&conn).unwrap();
        assert_eq!(cards.len(), 1);
        let now = &cards[0];
        assert_eq!(now.id, r.incoming.id);
        assert_eq!((now.description.as_str(), now.personality.as_str()), ("A synthetic woman, taller.", "Edited in Kyma."));
        assert_eq!(now.diverged, vec!["personality"], "still marked against the new source");
        assert_eq!(now.agent_source.as_ref().map(|s| s.rev.as_str()), Some("r2"));
        let tagline: String = conn
            .query_row("SELECT tagline FROM character_kyma WHERE character_id = ?1", params![now.id], |r| r.get(0))
            .unwrap();
        assert_eq!(tagline, "keeper of the tower", "what Kyma keeps beside the card follows the edit");
        // The import itself stands as the source version under the carried one.
        let parent: String = conn.query_row("SELECT parent_id FROM character WHERE id = ?1", params![now.id], |r| r.get(0)).unwrap();
        assert_eq!(status(&conn, &parent), "superseded");
        assert_eq!(status(&conn, &edited), "superseded");
        let checks = crate::agent::checks_of(&conn, "yuki-0").unwrap();
        assert_eq!(checks[0].outcome, "new-version-carried");
    }

    #[test]
    fn a_contested_recompile_asks_and_the_answer_is_the_persons() {
        let conn = mem();
        let id = import_all(&conn, &agent_card("Yuki", "A synthetic woman.", "r1", &[])).added[0].id.clone();
        // Even with carry-over on for this agent, a contested field asks (REVIEW-D 4.3).
        crate::agent::set_carries(&conn, "yuki-0", Some(true)).unwrap();
        kyma_edit(&conn, &id, "Edited in Kyma.", "");
        let mut c: Value = serde_json::from_str(&agent_card("Yuki", "A synthetic woman.", "r2", &[])).unwrap();
        c["data"]["personality"] = json!("Compiled anew.");
        let out = import_all(&conn, &c.to_string());
        let r = &out.recompiled[0];
        assert_eq!(
            (r.carry_ask.clone(), r.conflicts.clone(), r.carried.is_empty(), r.set_aside),
            (vec!["personality".to_string()], vec!["personality".to_string()], true, true),
            "the contested field is asked, not decided"
        );
        assert_eq!(list_cards(&conn).unwrap()[0].personality, "Compiled anew.", "the casting shows while the question stands");
        assert!(crate::agent::pending_carry(&conn, &r.incoming.id).unwrap().is_some(), "the ask waits at the import");
        // Carry: the edits go back on top, and the row says whose they are (REVIEW-D 4.6).
        crate::library::resolve_carry(&conn, &r.incoming.id, true).unwrap();
        let cards = list_cards(&conn).unwrap();
        assert_eq!((cards.len(), cards[0].personality.as_str()), (1, "Edited in Kyma."));
        assert_eq!(cards[0].diverged, vec!["personality"], "still marked against the new source");
        let src_name: String = conn
            .query_row("SELECT source_name FROM character WHERE id = ?1", params![cards[0].id], |r| r.get(0))
            .unwrap();
        assert_eq!(src_name, "Your edits in Kyma, carried over");
        // Answered once: the second answer is inert.
        assert!(crate::agent::pending_carry(&conn, &r.incoming.id).unwrap().is_none());
        crate::library::resolve_carry(&conn, &r.incoming.id, true).unwrap();
        assert_eq!(list_cards(&conn).unwrap().len(), 1, "the answer is not asked twice");
    }

    #[test]
    fn a_stay_answer_leaves_the_edits_in_history() {
        let conn = mem();
        let id = import_all(&conn, &agent_card("Yuki", "A synthetic woman.", "r1", &[])).added[0].id.clone();
        crate::agent::set_carries(&conn, "yuki-0", Some(true)).unwrap();
        let edited = kyma_edit(&conn, &id, "Edited in Kyma.", "");
        let mut c: Value = serde_json::from_str(&agent_card("Yuki", "A synthetic woman.", "r2", &[])).unwrap();
        c["data"]["personality"] = json!("Compiled anew.");
        let out = import_all(&conn, &c.to_string());
        let r = &out.recompiled[0];
        assert_eq!(r.carry_ask, vec!["personality"]);
        crate::library::resolve_carry(&conn, &r.incoming.id, false).unwrap();
        let cards = list_cards(&conn).unwrap();
        assert_eq!((cards.len(), cards[0].personality.as_str()), (1, "Compiled anew."), "stay is the import as it came");
        assert_eq!(status(&conn, &edited), "superseded", "the edit is history, not gone");
        assert!(crate::agent::pending_carry(&conn, &r.incoming.id).unwrap().is_none());
    }

    #[test]
    fn an_uncontested_recompile_off_carries_nothing_and_asks_nothing() {
        let conn = mem();
        let id = import_all(&conn, &agent_card("Yuki", "A synthetic woman.", "r1", &[])).added[0].id.clone();
        kyma_edit(&conn, &id, "Edited in Kyma.", "");
        // Nothing collides (the recompile moves the description only) and the
        // agent's choice is off: the standing choice decides, no ask (4.3).
        let out = import_all(&conn, &agent_card("Yuki", "A synthetic woman, taller.", "r2", &[]));
        let r = &out.recompiled[0];
        assert!(r.carry_ask.is_empty() && r.carried.is_empty() && r.set_aside);
        assert_eq!(list_cards(&conn).unwrap()[0].personality, "");
    }

    #[test]
    fn the_standing_state_travels_with_the_file_a_linked_card_leaves_in() {
        let conn = mem();
        let src = agent_card("Yuki", "A synthetic woman.", "r1", &[]);
        let id = import_all(&conn, &src).added[0].id.clone();
        crate::agent::hold(&conn, &id, "Mending the net at the rail.", None, "card").unwrap();
        let edited = kyma_edit(&conn, &id, "Edited in Kyma.", "");
        let (bytes, _) = export_bytes(&conn, &edited).unwrap();
        let exported: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            exported["data"]["extensions"]["kyma"]["retained_state"],
            json!("Mending the net at the rail."),
            "what the character carries travels with the file (D-316)"
        );
        // The compiler's own bytes still come back byte for byte (R1.5).
        let (orig, _) = export_source_bytes(&conn, &edited).unwrap().unwrap();
        assert_eq!(orig, src.as_bytes());
        // A linked card holding nothing exports without the key.
        let mut b: Value = serde_json::from_str(&v3("Brick", "Hello.", &[])).unwrap();
        b["data"]["extensions"] = json!({"kyma": {"source": {"agent_id": "brick-9", "rev": "r1"}}});
        let brick = import_all(&conn, &b.to_string()).added[0].id.clone();
        let brick_edit = kyma_edit(&conn, &brick, "Edited.", "");
        let (bytes2, _) = export_bytes(&conn, &brick_edit).unwrap();
        let exported2: Value = serde_json::from_slice(&bytes2).unwrap();
        assert!(exported2["data"]["extensions"]["kyma"].get("retained_state").is_none());
    }

    /// An old save opens on the new Kyma and gains the ledger and the fork
    /// tables on the way up, with the hold behaving the same on it.
    #[test]
    fn an_old_save_opens_the_ledger_and_the_fork_on_upgrade() {
        let conn = Connection::open_in_memory().unwrap();
        // The library as it shipped before P1c's ledger: engine steps up to
        // the one that creates the held-state table, nothing past it.
        let full = &crate::library::SCHEMA;
        let cut = full
            .steps
            .iter()
            .take_while(|s| !matches!(&s.does, crate::schema::Do::Sql(sql) if sql.contains("CREATE TABLE IF NOT EXISTS held_state")))
            .count();
        assert!(cut > 0 && cut < full.steps.len(), "the ledger step is where the cut is");
        let old = crate::schema::Schema { owner: full.owner, steps: &full.steps[..cut] };
        let mut schemas: Vec<&crate::schema::Schema> = crate::schemas::all().into_iter().collect();
        schemas[0] = &old;
        crate::library::migrate(&conn, &schemas).unwrap();
        let mut q = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name IN ('held_state','hold_showing','carry_ask')")
            .unwrap();
        let tables: Vec<String> = q
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(tables.is_empty(), "the old save has none of them: {tables:?}");
        // A character lives and plays in the old save.
        let id = import(&conn, &v3("Yuki", "Hello.", &[]));
        // Opening the same file with this Kyma builds the new tables, and the ledger works.
        crate::schemas::migrate(&conn).unwrap();
        for t in ["held_state", "hold_showing", "carry_ask"] {
            let n: i64 = conn
                .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name = ?1", params![t], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 1, "{t} arrives on upgrade");
        }
        crate::agent::hold(&conn, &id, "Mending the net at the rail.", None, "player").unwrap();
        assert_eq!(crate::agent::held(&conn, &id).unwrap().unwrap().text, "Mending the net at the rail.");
        crate::agent::ask_carry(&conn, "yuki-0", "ver-1", "src-1", "head-1", &["personality".to_string()]).unwrap();
        assert_eq!(crate::agent::pending_carry(&conn, "ver-1").unwrap().unwrap().4, vec!["personality".to_string()]);
    }

    #[test]
    fn a_compiled_hold_is_shown_first_at_the_next_session_and_released_by_a_new_row() {
        let conn = mem();
        let mut c: Value = serde_json::from_str(&agent_card("Yuki", "A synthetic woman.", "r1", &[])).unwrap();
        c["data"]["extensions"]["kyma"]["retained_state"] = json!("Kneeling, wrists crossed behind her back.");
        let id = import_all(&conn, &c.to_string()).added[0].id.clone();
        let h = crate::agent::held(&conn, &id).unwrap().unwrap();
        assert_eq!((h.text.as_str(), h.source.as_str()), ("Kneeling, wrists crossed behind her back.", "card"));
        // A Kyma edit is the same character: the hold stands for it.
        let edited = kyma_edit(&conn, &id, "Edited in Kyma.", "");
        assert!(crate::agent::held(&conn, &edited).unwrap().is_some());
        let s = crate::chat::create_session(&conn, std::slice::from_ref(&edited), None, "You").unwrap();
        let lines: Vec<(String, String)> = {
            let mut q = conn.prepare("SELECT kind, content FROM chat_message WHERE session_id = ?1 ORDER BY seq").unwrap();
            q.query_map(params![s.id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
        };
        assert_eq!(lines[0], ("scene".to_string(), "Yuki is still holding as they were left: Kneeling, wrists crossed behind her back.".to_string()));
        // A new hold releases the old one; a release ends it; nothing is deleted.
        crate::agent::hold(&conn, &edited, "Standing.", Some(&s.id), "player").unwrap();
        assert_eq!(crate::agent::held(&conn, &id).unwrap().unwrap().text, "Standing.");
        assert!(crate::agent::release(&conn, &edited, "player").unwrap());
        assert!(crate::agent::held(&conn, &edited).unwrap().is_none());
        let rows: i64 = conn.query_row("SELECT COUNT(*) FROM held_state", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 4, "two holds and two releases, append-only");
        let s2 = crate::chat::create_session(&conn, &[edited], None, "You").unwrap();
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM chat_message WHERE session_id = ?1", params![s2.id], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "no line for a character holding nothing");
    }

    /// The showing of an agent's hold consumes (REVIEW-D 4.1): verbatim once,
    /// folded narration for a few more, then memory rather than a billboard.
    #[test]
    fn an_agents_hold_shows_verbatim_once_then_fades_to_memory() {
        let conn = mem();
        let mut c: Value = serde_json::from_str(&agent_card("Yuki", "A synthetic woman.", "r1", &[])).unwrap();
        c["data"]["extensions"]["kyma"]["retained_state"] = json!("Mending the net at the rail.");
        let id = import_all(&conn, &c.to_string()).added[0].id.clone();
        let lines = |sid: &str| -> Vec<String> {
            let mut q = conn.prepare("SELECT content FROM chat_message WHERE session_id = ?1 ORDER BY seq").unwrap();
            q.query_map(params![sid], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect::<Vec<_>>()
        };
        // The first opening tells the hold verbatim, as the engine's own word.
        let s = crate::chat::create_session(&conn, &[id.clone()], None, "You").unwrap();
        assert_eq!(lines(&s.id), vec!["Yuki is still holding as they were left: Mending the net at the rail."]);
        // The next openings fold it into ordinary scene narration; the words
        // travel verbatim, the billboard's promise is not repeated.
        for n in 2..=crate::agent::HOLD_MEMORY_AFTER {
            let s = crate::chat::create_session(&conn, &[id.clone()], None, "You").unwrap();
            assert_eq!(lines(&s.id), vec![format!("The scene opens where it left Yuki: Mending the net at the rail.")], "opening {n}");
        }
        // After that the hold is memory, not a billboard: openings say nothing,
        // and the ledger stands until a Release row ends it.
        let s = crate::chat::create_session(&conn, &[id.clone()], None, "You").unwrap();
        assert!(lines(&s.id).is_empty(), "the billboard does not repeat forever");
        assert!(crate::agent::held(&conn, &id).unwrap().is_some(), "the hold stands in the ledger");
    }

    /// A hold the person set themselves keeps its verbatim treatment: only
    /// agent-side holds fade (Erah's copy-only rule, 2026-10-30).
    #[test]
    fn a_hold_the_player_set_never_fades() {
        let conn = mem();
        let id = import_all(&conn, &agent_card("Yuki", "A synthetic woman.", "r1", &[])).added[0].id.clone();
        crate::agent::hold(&conn, &id, "Mending the net at the rail.", None, "player").unwrap();
        for _ in 1..=crate::agent::HOLD_MEMORY_AFTER + 2 {
            let s = crate::chat::create_session(&conn, &[id.clone()], None, "You").unwrap();
            let mut q = conn.prepare("SELECT content FROM chat_message WHERE session_id = ?1 ORDER BY seq").unwrap();
            let lines: Vec<String> = q.query_map(params![s.id], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect();
            assert_eq!(lines, vec!["Yuki is still holding as they were left: Mending the net at the rail."]);
        }
    }

    /// Two openings, one scene (REVIEW-D 4.4): a held cast member's card
    /// greeting yields to the hold — the two authoritative openings never
    /// contradict each other in the same voice. Someone else's greeting,
    /// unheld, opens as it always did.
    #[test]
    fn a_greeting_yields_to_the_hold_of_the_same_speaker() {
        let conn = mem();
        let mut c: Value = serde_json::from_str(&agent_card("Yuki", "A synthetic woman.", "r1", &[])).unwrap();
        c["data"]["first_mes"] = json!("She stands at the window, waiting.");
        c["data"]["extensions"]["kyma"]["retained_state"] = json!("Mending the net at the rail.");
        let yuki = import_all(&conn, &c.to_string()).added[0].id.clone();
        let lines = |sid: &str| -> Vec<(String, String)> {
            let mut q = conn.prepare("SELECT kind, content FROM chat_message WHERE session_id = ?1 ORDER BY seq").unwrap();
            q.query_map(params![sid], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect::<Vec<_>>()
        };
        // The held character's own greeting: it yields, the hold alone opens.
        let s = crate::chat::create_session(&conn, &[yuki.clone()], Some(&crate::chat::Opener { character_id: yuki.clone(), index: 0 }), "You").unwrap();
        let got = lines(&s.id);
        assert_eq!(got.len(), 1, "no greeting contradicts the hold from the same voice");
        assert_eq!(got[0].0, "scene");
        assert!(got[0].1.contains("Mending the net at the rail"));
        // A cast mate's greeting is nobody else's contradiction: it stands.
        let brick = import(&conn, &v3("Brick", "Brick snorts.", &[]));
        let s = crate::chat::create_session(&conn, &[yuki, brick.clone()], Some(&crate::chat::Opener { character_id: brick.clone(), index: 0 }), "You").unwrap();
        let got = lines(&s.id);
        assert_eq!(got.len(), 2);
        assert_eq!(&got[0].0, "scene");
        assert!(got[0].1.contains("Mending the net at the rail"));
        assert_eq!(got[1], ("npc".to_string(), "Brick snorts.".to_string()));
    }

    #[test]
    fn lore_compiled_from_a_session_is_not_read_back_into_that_session() {
        let conn = mem();
        let mut c: Value = serde_json::from_str(&agent_card("Yuki", "A synthetic woman.", "r1", &[("Home", "The tower."), ("The duel", "She lost.")])).unwrap();
        let id = import_all(&conn, &c.to_string()).added[0].id.clone();
        let s = crate::chat::create_session(&conn, std::slice::from_ref(&id), None, "You").unwrap();
        c["data"]["character_version"] = json!("r2");
        c["data"]["extensions"]["kyma"]["source"]["rev"] = json!("r2");
        c["data"]["character_book"]["entries"][1]["extensions"] = json!({"kyma": {"from": {"session": s.id}}});
        let now = import_all(&conn, &c.to_string()).recompiled[0].incoming.id.clone();
        let cast = vec![list_cards(&conn).unwrap().into_iter().find(|v| v.id == now).unwrap()];
        let titles = |sid: &str| -> Vec<String> {
            crate::lore::session_books(&conn, sid, &cast, None).iter().flat_map(|b| b.entries.iter().map(|e| e.title.clone())).collect()
        };
        assert_eq!(titles(&s.id), vec!["Home"]);
        assert_eq!(titles("another-session"), vec!["Home", "The duel"]);
    }

    #[test]
    fn the_starting_compilers_packages_import_as_linked_agents() {
        let conn = mem();
        for (text, agent, held) in [
            (include_str!("../../../scripts/agent_compile/fixtures/expected/plain-agent/wren-calder.card.json"), "example-wren-01", true),
            (include_str!("../../../scripts/agent_compile/fixtures/expected/letta/orrin-vale.card.json"), "agent-3b6c1e5a-0000-4000-8000-00000000a0f1", false),
        ] {
            let out = import_all(&conn, text);
            assert!(out.failed.is_empty(), "{:?}", out.failed);
            let id = out.added[0].id.clone();
            let v = list_cards(&conn).unwrap().into_iter().find(|c| c.id == id).unwrap();
            assert_eq!(v.agent_source.as_ref().map(|s| s.agent_id.as_str()), Some(agent));
            assert!(v.diverged.is_empty());
            assert_eq!(crate::agent::held(&conn, &id).unwrap().is_some(), held);
            // The compiler's bytes come back out unchanged (R1.5), and again in, unchanged.
            assert_eq!(export_source_bytes(&conn, &id).unwrap().unwrap().0, text.as_bytes());
            assert_eq!(import_all(&conn, text).unchanged.len(), 1);
        }
    }

    #[test]
    fn a_card_made_in_kyma_has_no_source_export() {
        let conn = mem();
        let id = import(&conn, &v3("Lenore", "Hello.", &[]));
        assert!(export_source_bytes(&conn, &id).unwrap().is_some(), "an import is its own source");
        let d = new_draft(&conn, "a lighthouse keeper").unwrap();
        let mut f = d.fields.clone();
        f.name = "Made".into();
        f.description = "Here.".into();
        with_age(&mut f);
        update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
        let made = save_draft(&conn, &d.id).unwrap();
        assert!(export_source_bytes(&conn, &made.id).unwrap().is_none());
    }

    #[test]
    fn edit_writes_a_child_and_keeps_the_original() {
        let conn = mem();
        let j = v3("Lenore", "Hello.", &["gothic"]);
        let id = import(&conn, &j);
        let before = original_bytes(&conn, &id);
        let d = draft_from_character(&conn, &id).unwrap();
        assert_eq!(d.provenance.get("description").map(String::as_str), Some("imported"));
        assert!(d.kept_keys.contains(&"nickname".to_string()));
        let mut f = d.fields.clone();
        with_age(&mut f);
        f.personality = "Patient until she isn't.".into();
        f.tagline = "keeper of the northern light".into();
        let mut prov = d.provenance.clone();
        prov.insert("personality".into(), "authored".into());
        update_draft(&conn, &d.id, &f, &prov).unwrap();
        let saved = save_draft(&conn, &d.id).unwrap();
        assert_ne!(saved.id, id);
        assert_eq!(original_bytes(&conn, &id), before, "the original row is untouched");
        let cards = list_cards(&conn).unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].id, saved.id);
        assert_eq!(cards[0].personality, "Patient until she isn't.");
        let parent: Option<String> = conn
            .query_row("SELECT parent_id FROM character WHERE id = ?1", params![saved.id], |r| r.get(0))
            .unwrap();
        assert_eq!(parent.as_deref(), Some(id.as_str()));
        // Export: child JSON with the original as parent, Kyma fields under extensions.kyma,
        // V3 extras and unknown extensions kept.
        let (bytes, ext) = export_bytes(&conn, &saved.id).unwrap();
        assert_eq!(ext, "json");
        let out: Value = serde_json::from_slice(&bytes).unwrap();
        let data = &out["data"];
        assert_eq!(data["nickname"], "Len");
        assert_eq!(data["extensions"]["x_unknown"]["keep"], true);
        assert_eq!(data["extensions"]["kyma"]["tagline"], "keeper of the northern light");
        assert_eq!(data["extensions"]["kyma"]["parent"]["id"], id.as_str());
        assert_eq!(data["character_book"]["entries"].as_array().unwrap().len(), 1);
        assert!(data.get("tagline").is_none(), "Kyma fields stay out of the card fields");
    }

    #[test]
    fn edit_twice_reuses_the_open_draft() {
        let conn = mem();
        let id = import(&conn, &v3("Lenore", "Hello.", &[]));
        let a = draft_from_character(&conn, &id).unwrap();
        let b = draft_from_character(&conn, &id).unwrap();
        assert_eq!(a.id, b.id);
    }

    #[test]
    fn new_draft_needs_name_and_description_only() {
        let conn = mem();
        let d = new_draft(&conn, "a lighthouse keeper's apprentice").unwrap();
        assert_eq!(d.provenance.get("description").map(String::as_str), Some("authored"));
        assert!(list_drafts(&conn).unwrap().len() == 1);
        assert!(list_cards(&conn).unwrap().is_empty(), "drafts never show in the roster");
        assert_eq!(save_draft(&conn, &d.id).unwrap_err(), "A character needs a name");
        let mut f = d.fields.clone();
        f.name = "Maud".into();
        update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
        assert!(save_draft(&conn, &d.id).unwrap_err().contains("needs an age"));
        with_age(&mut f);
        update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
        let saved = save_draft(&conn, &d.id).unwrap();
        let cards = list_cards(&conn).unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].name, "Maud");
        assert!(list_drafts(&conn).unwrap().is_empty());
        let (bytes, _) = export_bytes(&conn, &saved.id).unwrap();
        let out: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(out["spec"], "chara_card_v3");
        assert_eq!(out["data"]["description"], "a lighthouse keeper's apprentice");
        assert!(out["data"]["extensions"]["kyma"].get("parent").is_none());
        assert_eq!(out["data"]["extensions"]["kyma"]["age"], 30, "the age goes out with the card");
        assert_eq!(out["data"]["extensions"]["kyma"]["details"][0]["label"], "Age");
    }

    #[test]
    fn gated_pack_fields_need_an_age_of_eighteen_or_over() {
        let gated = Detail { id: "fam_x.field_a".into(), label: "Field A".into(), value: "v".into(), gated: true, ..Default::default() };
        let age = |v: &str| Detail { id: "age".into(), label: "Age".into(), value: v.into(), ..Default::default() };
        assert!(check_details(&[gated.clone()]).unwrap_err().contains("needs an age"));
        assert!(check_details(&[age("17"), gated.clone()]).unwrap_err().contains("18 or over"));
        assert!(check_details(&[age("ageless"), gated.clone()]).is_err(), "no number, not adult");
        assert_eq!(check_details(&[age(" 30 "), gated, age("")]).unwrap().len(), 2, "trimmed, blanks dropped");
    }

    #[test]
    fn limits_save_as_phrases_and_nothing_is_an_answer() {
        let conn = mem();
        let d = new_draft(&conn, "ferry hand").unwrap();
        let mut f = d.fields.clone();
        with_age(&mut f);
        f.name = "Maud".into();
        f.limits = Some(Limits {
            wont_do: Some(Answer::List(vec!["lie to a passenger".into(), "  ".into()])),
            never_goes: Some(Answer::Word("nothing".into())),
            declared: false,
            by: "author".into(),
        });
        update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
        let saved = save_draft(&conn, &d.id).unwrap();
        let (bytes, _) = export_bytes(&conn, &saved.id).unwrap();
        let out: Value = serde_json::from_slice(&bytes).unwrap();
        let l = &out["data"]["extensions"]["kyma"]["limits"];
        assert_eq!(l["wontDo"], json!(["lie to a passenger"]));
        assert_eq!(l["neverGoes"], "nothing");
        assert_eq!(l["declared"], true);
        // Re-imported elsewhere, these are the author's and are recognized.
        let text = String::from_utf8(bytes).unwrap();
        assert!(recognized_limits(&text).is_some());
    }

    #[test]
    fn author_limits_are_locked_tighten_only() {
        let conn = mem();
        let mut card: Value = serde_json::from_str(&v3("Lenore", "Hi", &[])).unwrap();
        card["data"]["extensions"]["kyma"] = json!({"limits": {"wontDo": ["harm a child"], "neverGoes": null, "declared": true, "by": "author"}});
        let id = import(&conn, &card.to_string());
        let d = draft_from_character(&conn, &id).unwrap();
        assert!(d.author_limits.is_some());
        let mut f = d.fields.clone();
        with_age(&mut f);
        f.limits = Some(Limits { wont_do: Some(Answer::List(vec![])), never_goes: None, declared: true, by: "author".into() });
        update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
        assert!(save_draft(&conn, &d.id).is_err(), "clearing the author's limits is refused");
        f.limits = Some(Limits {
            wont_do: Some(Answer::List(vec!["betray the crew".into()])),
            never_goes: None,
            declared: true,
            by: "author".into(),
        });
        update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
        assert!(save_draft(&conn, &d.id).unwrap_err().contains("harm a child"));
        f.limits = Some(Limits {
            wont_do: Some(Answer::List(vec!["harm a child".into(), "betray the crew".into()])),
            never_goes: None,
            declared: true,
            by: "author".into(),
        });
        update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
        assert!(save_draft(&conn, &d.id).is_ok(), "adding is tightening");
        // The import check shows them locked and won't take suggestions.
        let c = check_card(&conn, &id).unwrap();
        assert_eq!(c.checks.iter().find(|x| x.id == "limits").unwrap().level, "info");
        assert!(set_fix(&conn, &id, "limits", Some(json!({"suggested": {"neverGoes": ["horror"]}}))).is_err());
    }

    #[test]
    fn import_check_fixes_write_children_and_undo() {
        let conn = mem();
        let j = v3("Lenore", "", &["gothic, slow-burn,lighthouse"]);
        let id = import(&conn, &j);
        let before = original_bytes(&conn, &id);
        let c = check_card(&conn, &id).unwrap();
        let ids: Vec<&str> = c.checks.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["first-message", "tags", "limits", "lorebook", "creator"]);
        assert_eq!(c.open, 4);
        assert_eq!(needs_a_look(&conn, &[id.clone()]).unwrap(), vec![id.clone()]);

        let c = set_fix(&conn, &id, "first-message", Some(json!({"use": 0}))).unwrap();
        let v1 = c.current_id.clone();
        assert_ne!(v1, id);
        let c = set_fix(&conn, &id, "tags", Some(json!({"split": true}))).unwrap();
        let v2 = c.current_id.clone();
        assert_ne!(v2, v1);
        let cards = list_cards(&conn).unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].id, v2);
        assert_eq!(cards[0].first_mes, "The lamp room, after the storm.");
        assert_eq!(cards[0].alternate_greetings.len(), 2, "the greeting stays an alternate too");
        assert_eq!(cards[0].tags, vec!["gothic", "slow-burn", "lighthouse"]);
        assert!(needs_a_look(&conn, &[id.clone()]).unwrap().is_empty());

        // Suggested limits go on a child, marked suggested.
        let c = set_fix(&conn, &id, "limits", Some(json!({"suggested": {"neverGoes": ["graphic horror"]}}))).unwrap();
        let (bytes, _) = export_bytes(&conn, &c.current_id).unwrap();
        let out: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(out["data"]["extensions"]["kyma"]["limits"]["by"], "suggested");
        assert!(recognized_limits(&String::from_utf8(bytes).unwrap()).is_none(), "suggested isn't the author's");

        // Undo tags: a new version with first-message + limits only.
        let c = set_fix(&conn, &id, "tags", None).unwrap();
        let cards = list_cards(&conn).unwrap();
        assert_eq!(cards[0].id, c.current_id);
        assert_eq!(cards[0].tags, vec!["gothic, slow-burn,lighthouse"]);
        assert_eq!(cards[0].first_mes, "The lamp room, after the storm.");
        // Undo everything: the original is back, untouched.
        set_fix(&conn, &id, "first-message", None).unwrap();
        let c = set_fix(&conn, &id, "limits", None).unwrap();
        assert_eq!(c.current_id, id);
        assert_eq!(list_cards(&conn).unwrap()[0].id, id);
        assert_eq!(original_bytes(&conn, &id), before);
        let (bytes, _) = export_bytes(&conn, &id).unwrap();
        assert_eq!(bytes, j.as_bytes());
    }

    #[test]
    fn leave_and_later_resolve_without_a_new_version() {
        let conn = mem();
        let id = import(&conn, &v3("Lenore", "", &["a, b"]));
        set_fix(&conn, &id, "tags", Some(json!({"leave": true}))).unwrap();
        set_fix(&conn, &id, "lorebook", Some(json!({"later": true}))).unwrap();
        let c = set_fix(&conn, &id, "limits", Some(json!({"leave": true}))).unwrap();
        assert_eq!(c.current_id, id);
        assert_eq!(c.open, 1, "only the first message is left");
    }

    #[test]
    fn legacy_card_edit_becomes_v2() {
        let conn = mem();
        let legacy = r#"{"char_name":"Old","char_persona":"persona. Age: 25.","char_greeting":"hey"}"#;
        let id = import(&conn, legacy);
        let d = draft_from_character(&conn, &id).unwrap();
        assert_eq!(d.fields.first_mes, "hey");
        assert_eq!(fields::age_in_details(&d.fields.details).and_then(|a| a.years), Some(25), "the card's stated age fills Age");
        let saved = save_draft(&conn, &d.id).unwrap();
        let (bytes, _) = export_bytes(&conn, &saved.id).unwrap();
        let out: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(out["spec"], "chara_card_v2");
        assert_eq!(out["data"]["name"], "Old");
        assert_eq!(out["data"]["first_mes"], "hey");
        assert!(out["data"].get("char_name").is_none());
    }

    #[test]
    fn png_export_carries_the_card_and_valid_crcs() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        // IHDR-less toy PNG: an old chara chunk then IEND.
        let mut t = b"tEXtchara\0".to_vec();
        t.extend(b"e30=");
        png.extend(((t.len() - 4) as u32).to_be_bytes());
        png.extend(&t);
        png.extend(crc32(&t).to_be_bytes());
        png.extend(0u32.to_be_bytes());
        png.extend(b"IEND");
        png.extend(crc32(b"IEND").to_be_bytes());
        let card = json!({"spec": "chara_card_v3", "spec_version": "3.0", "data": {"name": "Maud"}});
        let out = png_with_card(&png, &card).unwrap();
        let json_text = library::card_json_from_png(&out).unwrap();
        let back: Value = serde_json::from_str(&json_text).unwrap();
        assert_eq!(back["spec"], "chara_card_v3");
        let chunks = library::png_text_chunks(&out).unwrap();
        assert_eq!(chunks.iter().filter(|(k, _)| k == "chara").count(), 1, "the old chara chunk is replaced");
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    }

    // ── version promote (F2) and branching (F4) ──

    /// Build a two-version line: an imported root, then an edited head that
    /// supersedes it. Returns (root, head).
    fn two_versions(conn: &Connection, name: &str) -> (String, String) {
        let j = v3(name, "Hello.", &[]);
        let root = import(conn, &j);
        let d = draft_from_character(conn, &root).unwrap();
        let mut f = d.fields.clone();
        with_age(&mut f);
        update_draft(conn, &d.id, &f, &d.provenance).unwrap();
        let head = save_draft(conn, &d.id).unwrap().id;
        (root, head)
    }

    fn lib_of(conn: &Connection, id: &str) -> (i64, i64, i64, i64) {
        conn.query_row("SELECT favorite, like_to_play, sessions_played, is_new FROM character_library WHERE character_id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap()
    }

    fn status_of(conn: &Connection, id: &str) -> String {
        conn.query_row("SELECT status FROM character WHERE id = ?1", params![id], |r| r.get::<_, String>(0)).unwrap()
    }

    #[test]
    fn set_head_promotes_with_the_full_order_and_undo_reverses_it() {
        let conn = mem();
        let (root, head) = two_versions(&conn, "Lenore");
        // Library metadata on the head, and an import check following it.
        conn.execute("UPDATE character_library SET favorite = 1, like_to_play = 1, sessions_played = 7, is_new = 0 WHERE character_id = ?1", params![head]).unwrap();
        let flag = crate::library::create_flag(&conn, "cozy").unwrap();
        conn.execute("INSERT INTO character_flag (character_id, flag_id) VALUES (?1, ?2)", params![head, flag.id]).unwrap();
        conn.execute("INSERT INTO import_check (original_id, current_id, fixes, created_at) VALUES (?1, ?2, '{}', '2026-01-01T00:00:00Z')", params![root, head]).unwrap();

        // Promote the root back to head.
        let view = character_set_head(&conn, &root).unwrap();
        assert_eq!(view.id, root, "the promoted version's card view comes back");
        // The picked row is active (explicit flip), the old head is superseded.
        assert_eq!(status_of(&conn, &root), "active");
        assert_eq!(status_of(&conn, &head), "superseded");
        // Library metadata carried from the old head to the promoted version.
        assert_eq!(lib_of(&conn, &root), (1, 1, 7, 0), "favorite, like_to_play, sessions_played, is_new carried");
        let flags: String = conn.query_row("SELECT GROUP_CONCAT(flag_id) FROM character_flag WHERE character_id = ?1", params![root], |r| r.get(0)).unwrap();
        assert!(flags.contains(&flag.id), "flags carried");
        // The import check follows the new head.
        let cur: String = conn.query_row("SELECT current_id FROM import_check WHERE original_id = ?1", params![root], |r| r.get(0)).unwrap();
        assert_eq!(cur, root, "import_check.current_id follows the promoted version");
        // Roster reload shows the promoted version, not the demoted head.
        let cards = list_cards(&conn).unwrap();
        assert!(cards.iter().any(|c| c.id == root), "the promoted version is in the roster");
        assert!(cards.iter().all(|c| c.id != head), "the demoted head is not");

        // Undo: re-promote the previous head; the same command reversed.
        character_set_head(&conn, &head).unwrap();
        assert_eq!(status_of(&conn, &head), "active");
        assert_eq!(status_of(&conn, &root), "superseded");
        let cur: String = conn.query_row("SELECT current_id FROM import_check WHERE original_id = ?1", params![root], |r| r.get(0)).unwrap();
        assert_eq!(cur, head, "import_check follows back on undo");
    }

    #[test]
    fn set_head_refuses_same_head_pending_archived_and_dismissed_targets() {
        let conn = mem();
        let (_root, head) = two_versions(&conn, "Lenore");
        // Same head.
        assert!(character_set_head(&conn, &head).is_err(), "already the head");
        // A pending part.
        let mut f = CharacterFields { name: "Part".into(), description: "A part.".into(), ..Default::default() };
        with_age(&mut f);
        let part = insert_character(&conn, &f, "met in play", "pending").unwrap();
        assert!(character_set_head(&conn, &part).is_err(), "a pending part is not the head");
        // An archived row.
        let (root2, head2) = two_versions(&conn, "Bram");
        crate::library::character_archive(&conn, &head2).unwrap();
        assert!(character_set_head(&conn, &head2).is_err(), "an archived row is not the head");
        // A dismissed row.
        conn.execute("UPDATE character SET status = 'dismissed' WHERE id = ?1", params![root2]).unwrap();
        assert!(character_set_head(&conn, &root2).is_err(), "a dismissed row is not the head");
        // A missing row.
        assert!(character_set_head(&conn, "nope").is_err(), "no such character");
    }

    #[test]
    fn set_head_on_a_fork_collapses_the_pair() {
        let conn = mem();
        let (root, head) = two_versions(&conn, "Lenore");
        // Branch from the root: a fork sibling, also active, same root.
        let d = draft_from_character(&conn, &root).unwrap();
        let mut f = d.fields.clone();
        with_age(&mut f);
        update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
        let fork = save_draft(&conn, &d.id).unwrap().id;
        // heads() picks the newest active: the fork (created after the head).
        let lin = crate::lineage::Lineage::load(&conn).unwrap();
        assert_eq!(lin.heads().get(&lin.root(&head)).map(String::as_str), Some(fork.as_str()), "the fork is the newest active");
        // Promote the head: the fork is superseded, the pair collapses.
        character_set_head(&conn, &head).unwrap();
        assert_eq!(status_of(&conn, &head), "active");
        assert_eq!(status_of(&conn, &fork), "superseded", "the other head is superseded");
    }

    #[test]
    fn branching_from_a_superseded_ancestor_makes_an_ab_pair() {
        let conn = mem();
        let (root, head) = two_versions(&conn, "Lenore"); // root superseded, head active
        // Branch from the root (a superseded ancestor): a new active child of the root.
        let d = draft_from_character(&conn, &root).unwrap();
        let mut f = d.fields.clone();
        with_age(&mut f);
        update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
        let branch = save_draft(&conn, &d.id).unwrap().id;
        // The branch is active, the old head stays active, shared root.
        assert_eq!(status_of(&conn, &branch), "active");
        assert_eq!(status_of(&conn, &head), "active", "the old head stays active");
        let lin = crate::lineage::Lineage::load(&conn).unwrap();
        assert_eq!(lin.root(&branch), lin.root(&head), "shared root");
        // Both in the roster.
        let cards = list_cards(&conn).unwrap();
        assert!(cards.iter().any(|c| c.id == branch) && cards.iter().any(|c| c.id == head), "both variants in the roster");
        // heads() picks the newest (the branch).
        assert_eq!(lin.heads().get(&lin.root(&head)).map(String::as_str), Some(branch.as_str()), "heads picks the newest");
        // Sessions group both (D-185): a session casting the head groups with the branch by root.
        let s = crate::chat::create_session(&conn, std::slice::from_ref(&head), None, "Kit").unwrap();
        let grouped = crate::chat::sessions_with(&conn, std::slice::from_ref(&branch), false).unwrap();
        assert!(grouped.iter().any(|x| x.id == s.id), "the session groups with the branch by root");
    }

    #[test]
    fn branching_from_the_head_makes_a_twin_not_a_variant() {
        let conn = mem();
        let (_root, head) = two_versions(&conn, "Lenore"); // head active
        // Branch from the head: a new active child of the head. The branch does
        // NOT supersede the head (the current head is untouched), so child and
        // parent are both active and the twin rule fires. (Branch from a
        // superseded ancestor goes through the draft save, which supersedes the
        // already-superseded ancestor harmlessly; branching from an ACTIVE head
        // must insert without superseding, or the twin link never forms.)
        let mut f = CharacterFields { name: "Lenore".into(), description: "A twin, starting from this card.".into(), ..Default::default() };
        with_age(&mut f);
        let twin = insert_version(&conn, &fresh_card(&f), Some(&head), "branched in Kyma", "active").unwrap();
        assert_eq!(status_of(&conn, &head), "active", "the current head is untouched");
        let lin = crate::lineage::Lineage::load(&conn).unwrap();
        // The twin is its OWN root (twin rule: child + parent both active).
        assert_eq!(lin.root(&twin), twin, "the twin is its own character");
        assert_ne!(lin.root(&twin), lin.root(&head), "not the same root as the head");
        // Separate roster entries.
        let cards = list_cards(&conn).unwrap();
        assert!(cards.iter().any(|c| c.id == twin) && cards.iter().any(|c| c.id == head), "both are roster entries");
        // Sessions do NOT group them.
        let s = crate::chat::create_session(&conn, std::slice::from_ref(&head), None, "Kit").unwrap();
        let grouped = crate::chat::sessions_with(&conn, std::slice::from_ref(&twin), false).unwrap();
        assert!(grouped.iter().all(|x| x.id != s.id), "the session does not group with the twin");
    }

    #[test]
    fn character_make_twin_inserts_without_superseding_and_carries_the_card() {
        let conn = mem();
        let (root, head) = two_versions(&conn, "Lenore"); // head active, root superseded
        // Give the head a sidecar tagline, details and a portrait to carry over.
        conn.execute("UPDATE character_kyma SET tagline = 'twinry' WHERE character_id = ?1", params![head]).unwrap();
        conn.execute("INSERT INTO character_portrait (character_id, mime, bytes) VALUES (?1, 'image/png', ?2)", params![head, vec![1u8, 2, 3]]).unwrap();

        let twin = character_make_twin(&conn, &head).unwrap();
        // The head is untouched: still active, NOT superseded.
        assert_eq!(status_of(&conn, &head), "active", "the current head is untouched");
        // The twin is active and its OWN root (twin rule: child + parent both active).
        assert_eq!(status_of(&conn, &twin.id), "active");
        let lin = crate::lineage::Lineage::load(&conn).unwrap();
        assert_eq!(lin.root(&twin.id), twin.id, "the twin is its own character");
        assert_ne!(lin.root(&twin.id), lin.root(&head), "not the same root as the head");
        // Both are roster entries.
        let cards = list_cards(&conn).unwrap();
        assert!(cards.iter().any(|c| c.id == twin.id) && cards.iter().any(|c| c.id == head), "both are roster entries");
        // The twin's card is the head's card, verbatim.
        let head_json: String = conn.query_row("SELECT card_json FROM character WHERE id = ?1", params![head], |r| r.get(0)).unwrap();
        let twin_json: String = conn.query_row("SELECT card_json FROM character WHERE id = ?1", params![twin.id], |r| r.get(0)).unwrap();
        assert_eq!(head_json, twin_json, "the twin starts as the head's card");
        // The sidecar tagline and the portrait carry over.
        let tagline: String = conn.query_row("SELECT tagline FROM character_kyma WHERE character_id = ?1", params![twin.id], |r| r.get(0)).unwrap();
        assert_eq!(tagline, "twinry", "the sidecar carries over");
        let portrait: i64 = conn.query_row("SELECT COUNT(*) FROM character_portrait WHERE character_id = ?1", params![twin.id], |r| r.get(0)).unwrap();
        assert_eq!(portrait, 1, "the portrait carries over");
        // A twin branches from the version in use: a superseded root refuses.
        assert!(character_make_twin(&conn, &root).is_err(), "a superseded version is not in use");
    }
}

/// Real-card check against a folder of SillyTavern cards (not in the repo):
/// `KYMA_SAMPLE_CARDS=/path cargo test --no-default-features sample_cards_check -- --ignored --nocapture`
#[cfg(test)]
mod sample_cards {
    use super::*;
    use crate::library::{expand_paths, import_parsed, parse_file};
    use crate::schemas::migrate;
    use std::path::PathBuf;

    #[test]
    #[ignore]
    fn sample_cards_check() {
        let Ok(dir) = std::env::var("KYMA_SAMPLE_CARDS") else { return };
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let (files, _) = expand_paths(&[PathBuf::from(dir)]);
        let parsed: Vec<_> = files.iter().filter_map(|f| parse_file(f).ok()).collect();
        let originals: Vec<(String, Vec<u8>)> = parsed.iter().map(|p| (p.name.clone(), p.source_bytes.clone())).collect();
        let res = import_parsed(&conn, parsed, None).unwrap();
        for added in &res.added {
            let c = check_card(&conn, &added.id).unwrap();
            println!("{} ({}) open {}", c.name, c.file, c.open);
            for ch in &c.checks {
                println!("  {} {} {}", ch.level, ch.id, ch.message);
            }
            // Every fix, then every undo: the original comes back byte-identical.
            for ch in c.checks.iter().filter(|x| x.level == "look") {
                let fix = if ch.id == "tags" { json!({"split": true}) } else { json!({"use": 0}) };
                set_fix(&conn, &added.id, &ch.id, Some(fix)).unwrap();
            }
            set_fix(&conn, &added.id, "limits", Some(json!({"suggested": {"neverGoes": ["test"]}}))).unwrap();
            let edited = check_card(&conn, &added.id).unwrap();
            let (bytes, ext) = export_bytes(&conn, &edited.current_id).unwrap();
            println!("  edited export: {ext}, {} bytes, readable: {}", bytes.len(), if ext == "png" { library::card_json_from_png(&bytes).is_ok() } else { serde_json::from_slice::<Value>(&bytes).is_ok() });
            for id in ["first-message", "tags", "limits"] {
                set_fix(&conn, &added.id, id, None).unwrap();
            }
            let (bytes, _) = export_bytes(&conn, &added.id).unwrap();
            let orig = &originals.iter().find(|(n, _)| *n == added.name).unwrap().1;
            assert_eq!(&bytes, orig, "{} exports byte-identical after undo", added.name);
            println!("  original exports byte-identical: yes");
        }
    }
}
