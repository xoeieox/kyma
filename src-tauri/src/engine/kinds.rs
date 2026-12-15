//! Monster kinds (MONSTERS-CREATE-AND-ASK-KYMA r1 §3 option C, r3; Erah 10-22).
//!
//! - A kind is what a monster *is*, owned by no mod: its name, its words
//!   (what it is, how it looks, how it behaves, where it's found) and the
//!   kind it varies (`extends`). Words, never numbers.
//! - What a monster *does* is in its facets: one slot per mod (`combat`,
//!   `body`…), each holding as many sections as the mod needs (`core`, and one
//!   per pack on that mod, such as `wwn`). The engine stores facets and folds
//!   them; only the owning mod reads or checks one.
//! - A variant overrides any word, section or single field of its parent.
//!   `resolved` folds the chain, nearest kind winning.
//! - A session places instances of a kind; the mod that runs them keeps the
//!   instances (combat's `monster` rows carry `kind_id`).
//! - A kind is also a species (D-297): one asset, with a `mindless` default
//!   (individual characters may break from it), a life cycle, pointers to
//!   cultures (lore or world entries, never written inside it), the adult
//!   age it asks for at the least (it may only raise 18, D-188), and, in its
//!   `psychology` facet, the pack's rows.
//! - Each save that changes a kind cuts a version with its content hash and
//!   its parent's, so lineage can go to Seams later.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// library.db v30: kinds and their versions (the migration also gives
/// combat's `monster` rows a `kind_id`).
pub const SCHEMA_V30: &str = "
CREATE TABLE IF NOT EXISTS monster_kind (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    extends TEXT,
    words TEXT NOT NULL DEFAULT '{}',
    facets TEXT NOT NULL DEFAULT '{}',
    source TEXT NOT NULL DEFAULT 'yours',
    saved INTEGER NOT NULL DEFAULT 0,
    hash TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS monster_kind_version (
    kind_id TEXT NOT NULL,
    hash TEXT NOT NULL,
    parent_hash TEXT,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (kind_id, hash)
);
";

/// A species is a kind with more to say (D-296 to D-298): whether it is mindless
/// by default, its life cycle, pointers to cultures, and the adult age it asks for;
/// and the record of which kind a character came from (D-222). A step that can
/// run again: a library cut back to an old version replays it.
pub fn species_step(conn: &Connection) -> Result<(), String> {
    for (col, def) in [
        ("mindless", "INTEGER NOT NULL DEFAULT 1"),
        ("life", "TEXT NOT NULL DEFAULT '{}'"),
        ("cultures", "TEXT NOT NULL DEFAULT '[]'"),
        ("adult_from", "INTEGER"),
    ] {
        let have: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('monster_kind') WHERE name = ?1", params![col], |r| r.get(0)).map_err(err)?;
        if have == 0 {
            conn.execute(&format!("ALTER TABLE monster_kind ADD COLUMN {col} {def}"), []).map_err(err)?;
        }
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS character_kind (
            character_id TEXT PRIMARY KEY REFERENCES character(id),
            kind_id TEXT NOT NULL,
            kind_name TEXT NOT NULL,
            met_in TEXT,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS character_kind_by_kind ON character_kind(kind_id);",
    )
    .map_err(err)
}

/// A mod's slot on a kind: the sections it reads (`Mod::facet`).
#[derive(Debug, Clone, Serialize)]
pub struct Facet {
    pub slot: &'static str,
    pub label: &'static str,
    pub sections: Vec<Section>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Section {
    pub id: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    /// The simple fields, for a form; a mod may also keep lists (attacks) it edits its own way.
    pub fields: Vec<crate::engine::fields::FieldDef>,
    /// What the model is asked, given the kind's words, to fill the section in.
    /// Empty: the section isn't drafted by Kyma.
    #[serde(skip)]
    pub ask: String,
    /// Kyma drafts it (it has an `ask`): the editor offers to.
    pub drafted: bool,
}

/// The slots of the mods loaded now.
pub fn facets(mods: &[&dyn crate::gate::Mod]) -> Vec<Facet> {
    mods.iter().filter_map(|m| m.facet()).collect()
}

/// Check every section of every loaded mod's slot through that mod. Slots
/// and sections no loaded mod declares are kept as they are, for when their
/// mod or pack is back.
pub fn checked(mods: &[&dyn crate::gate::Mod], k: &Kind) -> Result<Kind, String> {
    let mut k = k.clone();
    let Some(slots) = k.facets.as_object_mut() else { return Ok(k) };
    for m in mods {
        let Some(f) = m.facet() else { continue };
        let Some(Value::Object(secs)) = slots.get_mut(f.slot) else { continue };
        for sec in &f.sections {
            if let Some(v) = secs.get(sec.id).cloned() {
                let tidy = m.check_facet(sec.id, &v).map_err(|e| format!("{} · {}: {e}", f.label, sec.label))?;
                secs.insert(sec.id.to_string(), tidy);
            }
        }
    }
    Ok(k)
}

/// What to ask a model for one section of a kind: (system, user). None if the
/// mod isn't loaded or doesn't draft that section.
pub fn draft_ask(mods: &[&dyn crate::gate::Mod], k: &Kind, slot: &str, section: &str) -> Option<(String, String)> {
    let f = facets(mods).into_iter().find(|f| f.slot == slot)?;
    let sec = f.sections.iter().find(|s| s.id == section && !s.ask.is_empty())?;
    let w = &k.words;
    let mut about = format!("Name: {}\n", k.name);
    for (label, t) in [("What it is", &w.what), ("Looks", &w.looks), ("How it behaves", &w.behaves), ("Where it's found", &w.found)] {
        if !t.trim().is_empty() {
            about.push_str(&format!("{label}: {}\n", t.trim()));
        }
    }
    if let Some(have) = section_of(k, slot, section) {
        about.push_str(&format!("What it has now (keep what fits): {have}\n"));
    }
    Some((sec.ask.clone(), about))
}

/// The section as stored on this kind (not folded).
fn section_of(k: &Kind, slot: &str, section: &str) -> Option<Value> {
    k.facets.get(slot)?.get(section).cloned()
}

/// Read a model's reply into the section, checked. Nothing is saved.
pub fn draft_read(mods: &[&dyn crate::gate::Mod], slot: &str, section: &str, reply: &str) -> Result<Value, String> {
    let m = mods.iter().find(|m| m.facet().is_some_and(|f| f.slot == slot)).ok_or("That mod isn't loaded.")?;
    let v = m.read_facet(section, reply).ok_or("Kyma's answer wasn't in a form it could read. Try again.")?;
    m.check_facet(section, &v)
}

/// How deep a variant chain may go before it's treated as a loop.
const MAX_CHAIN: usize = 12;

/// What a kind is, in words every ruleset can read. Told to models; never read as numbers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Words {
    /// What it is, in a sentence or two.
    pub what: String,
    pub looks: String,
    /// How it behaves and fights: its instincts, habits and tricks.
    pub behaves: String,
    /// Where it's found.
    pub found: String,
}

/// One stage of a life: plain design, in years, with how the creature is then.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stage {
    pub name: String,
    pub from_years: u32,
    /// None: the stage runs to the end of life.
    pub to_years: Option<u32>,
    pub behavior_note: String,
}

/// A form a specialised species passes through (larva, pupa, winged adult).
/// Notes only: a phase changes no rig (NPC-ROSTER r6 §3).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Phase {
    pub name: String,
    pub from_years: u32,
    pub to_years: Option<u32>,
    pub note: String,
}

/// A species' life cycle. Most humanoids need no phases.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Life {
    /// Years; none: not stated, or it does not die of age.
    pub lifespan: Option<u32>,
    pub stages: Vec<Stage>,
    pub phases: Vec<Phase>,
}

impl Life {
    pub fn is_empty(&self) -> bool {
        self.lifespan.is_none() && self.stages.is_empty() && self.phases.is_empty()
    }

    /// The stage an age falls in: the last one that has begun and not ended.
    pub fn stage_at(&self, years: u32) -> Option<&Stage> {
        self.stages.iter().rfind(|s| years >= s.from_years && s.to_years.is_none_or(|t| years < t))
    }

    /// The phase an age falls in, if the species has any.
    pub fn phase_at(&self, years: u32) -> Option<&Phase> {
        self.phases.iter().rfind(|p| years >= p.from_years && p.to_years.is_none_or(|t| years < t))
    }

    /// The prompt's plain words for an age ("300, an elf (prime of life): lively and eloquent").
    pub fn words(&self, species: &str, years: u32) -> String {
        let mut out = format!("{years}, {}", article(species));
        if let Some(s) = self.stage_at(years) {
            out.push_str(&format!(" ({})", s.name.trim()));
            if !s.behavior_note.trim().is_empty() {
                out.push_str(&format!(": {}", s.behavior_note.trim().trim_end_matches('.')));
            }
        }
        if let Some(p) = self.phase_at(years) {
            out.push_str(&format!(", now in its {} form", p.name.trim()));
            if !p.note.trim().is_empty() {
                out.push_str(&format!(" ({})", p.note.trim().trim_end_matches('.')));
            }
        }
        out
    }
}

fn article(species: &str) -> String {
    let n = species.trim();
    if n.is_empty() {
        return String::new();
    }
    let a = if n.to_lowercase().starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
    format!("{a} {n}")
}

/// A pointer from a species to a culture. A culture is lore or world territory
/// (D-298): where they live, what they have, how that shapes them. The species
/// holds the link and the name; the culture is written where it lives.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CulturePointer {
    /// `lorebook` (an entry of a lorebook), `world` (an entry of a world), or `open`:
    /// a culture named but not yet written anywhere.
    pub target: String,
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kind {
    pub id: String,
    pub name: String,
    /// The kind this one varies, if any.
    pub extends: Option<String>,
    pub words: Words,
    /// `{mod: {section: {field: value}}}`; only the owning mod reads its slot.
    pub facets: Value,
    /// `yours`, `drafted` (made in play), or a pack's name.
    pub source: String,
    /// On your roster, offered in every session.
    pub saved: bool,
    pub hash: String,
    /// Mindless unless said otherwise (D-297). A character made from this kind may break from it.
    pub mindless: bool,
    pub life: Life,
    pub cultures: Vec<CulturePointer>,
    /// The youngest age at which one of this kind may count as an adult. It can
    /// only raise 18, never lower it (D-188).
    pub adult_from: Option<u32>,
}

impl Default for Kind {
    fn default() -> Kind {
        Kind {
            id: String::new(),
            name: String::new(),
            extends: None,
            words: Words::default(),
            facets: Value::Null,
            source: String::new(),
            saved: false,
            hash: String::new(),
            mindless: true,
            life: Life::default(),
            cultures: Vec::new(),
            adult_from: None,
        }
    }
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Kind> {
    let words: String = r.get(3)?;
    let facets: String = r.get(4)?;
    Ok(Kind {
        id: r.get(0)?,
        name: r.get(1)?,
        extends: r.get(2)?,
        words: serde_json::from_str(&words).unwrap_or_default(),
        facets: serde_json::from_str(&facets).unwrap_or_else(|_| Value::Object(Map::new())),
        source: r.get(5)?,
        saved: r.get::<_, i64>(6)? != 0,
        hash: r.get(7)?,
        mindless: r.get::<_, i64>(8)? != 0,
        life: serde_json::from_str(&r.get::<_, String>(9)?).unwrap_or_default(),
        cultures: serde_json::from_str(&r.get::<_, String>(10)?).unwrap_or_default(),
        adult_from: r.get::<_, Option<i64>>(11)?.map(|y| y as u32),
    })
}

const COLS: &str = "id, name, extends, words, facets, source, saved, hash, mindless, life, cultures, adult_from";

/// One kind as stored (not folded).
pub fn get(conn: &Connection, id: &str) -> Result<Kind, String> {
    conn.query_row(&format!("SELECT {COLS} FROM monster_kind WHERE id = ?1"), params![id], row)
        .optional()
        .map_err(err)?
        .ok_or_else(|| "That kind of monster isn't here any more.".to_string())
}

/// Your kinds, saved ones first, by name.
pub fn list(conn: &Connection, saved_only: bool) -> Result<Vec<Kind>, String> {
    let sql = format!("SELECT {COLS} FROM monster_kind {} ORDER BY saved DESC, name COLLATE NOCASE", if saved_only { "WHERE saved = 1" } else { "" });
    let mut st = conn.prepare(&sql).map_err(err)?;
    let out = st.query_map([], row).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err);
    out
}

/// A kind's content hash: everything but its id, saved flag and hash.
fn hash_of(k: &Kind) -> String {
    let mut h = Sha256::new();
    h.update(body_of(k).to_string().as_bytes());
    format!("{:x}", h.finalize())[..16].to_string()
}

/// What a version holds. The species fields join only when they differ from a
/// plain kind's, so a kind saved before species keeps its hash.
fn body_of(k: &Kind) -> Value {
    let mut body = serde_json::json!({"name": k.name, "extends": k.extends, "words": k.words, "facets": k.facets});
    let o = body.as_object_mut().expect("an object");
    if !k.mindless {
        o.insert("mindless".into(), Value::Bool(false));
    }
    if !k.life.is_empty() {
        o.insert("life".into(), serde_json::to_value(&k.life).unwrap_or_default());
    }
    if !k.cultures.is_empty() {
        o.insert("cultures".into(), serde_json::to_value(&k.cultures).unwrap_or_default());
    }
    if let Some(y) = k.adult_from {
        o.insert("adult_from".into(), Value::from(y));
    }
    body
}

/// The chain from this kind up to its root, nearest first. A loop or a
/// missing parent ends the chain there.
pub fn chain(conn: &Connection, id: &str) -> Result<Vec<Kind>, String> {
    let mut out = vec![get(conn, id)?];
    while let Some(parent) = out.last().and_then(|k| k.extends.clone()) {
        if out.len() >= MAX_CHAIN || out.iter().any(|k| k.id == parent) {
            break;
        }
        match get(conn, &parent) {
            Ok(k) => out.push(k),
            Err(_) => break,
        }
    }
    Ok(out)
}

/// The kind a character records it came from (D-222), if any.
pub fn character_kind(conn: &Connection, character_id: &str) -> Option<String> {
    conn.query_row("SELECT kind_id FROM character_kind WHERE character_id = ?1", params![character_id], |r| r.get(0)).optional().ok().flatten()
}

/// Record that a character came from a kind. A character has one.
pub fn record_kind(conn: &Connection, character_id: &str, kind_id: &str, met_in: Option<&str>) -> Result<(), String> {
    let k = get(conn, kind_id)?;
    conn.execute(
        "INSERT OR REPLACE INTO character_kind (character_id, kind_id, kind_name, met_in, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![character_id, kind_id, k.name, met_in, now()],
    )
    .map_err(err)?;
    Ok(())
}

/// A character of this kind and name that was already made from it, if any.
pub fn character_named(conn: &Connection, kind_id: &str, name: &str) -> Option<String> {
    conn.query_row(
        "SELECT c.id FROM character_kind k JOIN character c ON c.id = k.character_id
          WHERE k.kind_id = ?1 AND c.status = 'active' AND lower(c.name) = lower(?2) LIMIT 1",
        params![kind_id, name.trim()],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

/// The plain words for what a character is and how old that is for its kind;
/// empty if it records no kind. The age is the one it states.
pub fn species_line(conn: &Connection, character_id: &str) -> String {
    let Some(kind) = character_kind(conn, character_id) else { return String::new() };
    let Ok(k) = resolved(conn, &kind) else { return String::new() };
    // The card's stated age only: `character_age` reads the card view, which calls this.
    let json: String = conn.query_row("SELECT card_json FROM character WHERE id = ?1", params![character_id], |r| r.get(0)).optional().ok().flatten().unwrap_or_default();
    let stated = crate::engine::fields::age_in_details(&crate::engine::fields::details_of(conn, character_id)).unwrap_or_else(|| crate::engine::fields::age_of(&json, ""));
    match stated.years {
        Some(y) if !k.life.is_empty() => k.life.words(&k.name, y),
        Some(y) => format!("{y}, {}", article(&k.name)),
        None => article(&k.name),
    }
}

/// The age a kind asks for before one of it counts as an adult: 18, or higher
/// if the kind (or a parent) says so. Never lower than 18 (D-188).
pub fn adult_floor(conn: &Connection, kind_id: &str) -> u32 {
    resolved(conn, kind_id).ok().and_then(|k| k.adult_from).unwrap_or(0).max(crate::engine::fields::ADULT_AGE)
}

/// The floor for a character: its kind's, else 0 (it asks for nothing beyond the rule).
pub fn character_floor(conn: &Connection, character_id: &str) -> u32 {
    character_kind(conn, character_id).map(|k| adult_floor(conn, &k)).filter(|f| *f > crate::engine::fields::ADULT_AGE).unwrap_or(0)
}

/// The kind's root: what foe knowledge keys on (D-147).
pub fn root(conn: &Connection, id: &str) -> Result<String, String> {
    Ok(chain(conn, id)?.last().map(|k| k.id.clone()).unwrap_or_else(|| id.to_string()))
}

/// Lay `over` onto `base`: objects merge key by key, anything else replaces.
pub fn fold(base: &Value, over: &Value) -> Value {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            let mut m = b.clone();
            for (k, v) in o {
                let next = match m.get(k) {
                    Some(prev) => fold(prev, v),
                    None => v.clone(),
                };
                m.insert(k.clone(), next);
            }
            Value::Object(m)
        }
        (_, Value::Null) => base.clone(),
        _ => over.clone(),
    }
}

/// The kind as play sees it: its chain folded, nearest kind winning, word by
/// word and field by field. Keeps its own id, name and extends.
pub fn resolved(conn: &Connection, id: &str) -> Result<Kind, String> {
    let chain = chain(conn, id)?;
    let mut words = Words::default();
    let mut facets = Value::Object(Map::new());
    for k in chain.iter().rev() {
        let w = &k.words;
        for (into, from) in [(&mut words.what, &w.what), (&mut words.looks, &w.looks), (&mut words.behaves, &w.behaves), (&mut words.found, &w.found)] {
            if !from.trim().is_empty() {
                *into = from.clone();
            }
        }
        facets = fold(&facets, &k.facets);
    }
    // Species: the nearest kind that says something wins, except the adult age,
    // where the strictest in the chain holds (a variant can't loosen its parent's).
    let life = chain.iter().map(|k| k.life.clone()).find(|l| !l.is_empty()).unwrap_or_default();
    let cultures = chain.iter().find(|k| !k.cultures.is_empty()).map(|k| k.cultures.clone()).unwrap_or_default();
    let adult_from = chain.iter().filter_map(|k| k.adult_from).max();
    let mut k = chain.into_iter().next().unwrap_or_default();
    k.words = words;
    k.facets = facets;
    k.life = life;
    k.cultures = cultures;
    k.adult_from = adult_from;
    Ok(k)
}

/// One section of a mod's slot on a folded kind (`combat`, `core`).
pub fn section<'a>(k: &'a Kind, slot: &str, section: &str) -> Option<&'a Value> {
    k.facets.get(slot)?.get(section).filter(|v| !v.is_null())
}

/// Save a kind, new or changed. A change of content cuts a version.
pub fn save(conn: &Connection, k: &Kind) -> Result<Kind, String> {
    let name = k.name.trim();
    if name.is_empty() {
        return Err("A kind of monster needs a name.".into());
    }
    let mut k = Kind { name: name.to_string(), ..k.clone() };
    if k.id.is_empty() {
        k.id = uuid::Uuid::new_v4().to_string();
    }
    if !k.facets.is_object() {
        k.facets = Value::Object(Map::new());
    }
    if k.source.trim().is_empty() {
        k.source = "yours".into();
    }
    if k.adult_from.is_some_and(|y| y <= crate::engine::fields::ADULT_AGE) {
        return Err(format!("A species can only raise the adult age above {}, never lower it.", crate::engine::fields::ADULT_AGE));
    }
    k.life = tidy_life(k.life)?;
    k.cultures = tidy_cultures(k.cultures);
    if let Some(p) = &k.extends {
        if p == &k.id || chain(conn, p)?.iter().any(|x| x.id == k.id) {
            return Err("A kind can't be a variant of itself.".into());
        }
    }
    let parent_hash: Option<String> = conn.query_row("SELECT hash FROM monster_kind WHERE id = ?1", params![k.id], |r| r.get(0)).optional().map_err(err)?;
    let hash = hash_of(&k);
    let t = now();
    conn.execute(
        "INSERT INTO monster_kind (id, name, extends, words, facets, source, saved, hash, created_at, updated_at, mindless, life, cultures, adult_from)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(id) DO UPDATE SET name = ?2, extends = ?3, words = ?4, facets = ?5, source = ?6, saved = ?7, hash = ?8, updated_at = ?9,
             mindless = ?10, life = ?11, cultures = ?12, adult_from = ?13",
        params![
            k.id,
            k.name,
            k.extends,
            serde_json::to_string(&k.words).map_err(err)?,
            k.facets.to_string(),
            k.source,
            k.saved as i64,
            hash,
            t,
            k.mindless as i64,
            serde_json::to_string(&k.life).map_err(err)?,
            serde_json::to_string(&k.cultures).map_err(err)?,
            k.adult_from.map(|y| y as i64)
        ],
    )
    .map_err(err)?;
    if parent_hash.as_deref() != Some(hash.as_str()) {
        let body = body_of(&k);
        conn.execute(
            "INSERT OR IGNORE INTO monster_kind_version (kind_id, hash, parent_hash, body, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![k.id, hash, parent_hash.filter(|h| !h.is_empty()), body.to_string(), t],
        )
        .map_err(err)?;
    }
    k.hash = hash;
    Ok(k)
}

/// A life cycle with nameless stages dropped and ranges that run the right way.
fn tidy_life(mut l: Life) -> Result<Life, String> {
    l.stages.retain(|s| !s.name.trim().is_empty());
    l.phases.retain(|p| !p.name.trim().is_empty());
    for s in &mut l.stages {
        s.name = s.name.trim().to_string();
        if s.to_years.is_some_and(|t| t <= s.from_years) {
            return Err(format!("The {} stage ends before it begins.", s.name));
        }
    }
    for p in &mut l.phases {
        p.name = p.name.trim().to_string();
        if p.to_years.is_some_and(|t| t <= p.from_years) {
            return Err(format!("The {} phase ends before it begins.", p.name));
        }
    }
    l.stages.sort_by_key(|s| s.from_years);
    l.phases.sort_by_key(|p| p.from_years);
    Ok(l)
}

/// Pointers with a name, once each.
fn tidy_cultures(mut c: Vec<CulturePointer>) -> Vec<CulturePointer> {
    for p in &mut c {
        p.name = p.name.trim().to_string();
        if !["lorebook", "world"].contains(&p.target.as_str()) || p.id.trim().is_empty() {
            p.target = "open".into();
            p.id.clear();
        }
    }
    c.retain(|p| !p.name.is_empty());
    let mut seen = std::collections::HashSet::new();
    c.retain(|p| seen.insert((p.target.clone(), p.id.clone(), p.name.to_lowercase())));
    c
}

/// Put a kind on your roster, or take it off.
pub fn set_saved(conn: &Connection, id: &str, saved: bool) -> Result<(), String> {
    conn.execute("UPDATE monster_kind SET saved = ?2 WHERE id = ?1", params![id, saved as i64]).map_err(err)?;
    Ok(())
}

/// A new variant of a kind: it starts with nothing of its own, so it reads
/// exactly as its parent until you change something.
pub fn variant(conn: &Connection, parent: &str, name: &str) -> Result<Kind, String> {
    let p = get(conn, parent)?;
    let name = if name.trim().is_empty() { format!("{} (variant)", p.name) } else { name.trim().to_string() };
    // A variant starts as its parent reads, and a mindless parent doesn't make a mindless variant of a sentient one.
    save(conn, &Kind { name, extends: Some(p.id), source: "yours".into(), mindless: p.mindless, ..Default::default() })
}

/// Forget a kind nobody uses: not saved, no variants, no instances.
pub fn forget(conn: &Connection, id: &str) -> Result<bool, String> {
    let used: i64 = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM monster_kind WHERE extends = ?1) + (SELECT COUNT(*) FROM monster WHERE kind_id = ?1)
               + (SELECT COUNT(*) FROM monster_kind WHERE id = ?1 AND saved = 1)",
            params![id],
            |r| r.get(0),
        )
        .map_err(err)?;
    if used > 0 {
        return Ok(false);
    }
    conn.execute("DELETE FROM monster_kind WHERE id = ?1", params![id]).map_err(err)?;
    Ok(true)
}

/// A kind's versions, newest first: (hash, parent hash).
pub fn versions(conn: &Connection, id: &str) -> Result<Vec<(String, Option<String>)>, String> {
    let mut st = conn.prepare("SELECT hash, parent_hash FROM monster_kind_version WHERE kind_id = ?1 ORDER BY created_at DESC, rowid DESC").map_err(err)?;
    let out = st.query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    fn wolf(conn: &Connection) -> Kind {
        save(
            conn,
            &Kind {
                name: "Wolf".into(),
                words: Words { what: "A grey wolf.".into(), behaves: "Hunts in packs, circles, goes for the legs.".into(), ..Default::default() },
                facets: json!({"combat": {"core": {"hp": 11, "ac": 12, "init": 2}}, "body": {"rig": "quadruped"}}),
                ..Default::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn a_variant_reads_as_its_parent_until_it_changes_something() {
        let conn = db();
        let w = wolf(&conn);
        let dire = variant(&conn, &w.id, "Dire wolf").unwrap();
        let r = resolved(&conn, &dire.id).unwrap();
        assert_eq!((r.name.as_str(), r.words.what.as_str()), ("Dire wolf", "A grey wolf."));
        assert_eq!(r.facets, w.facets);
        let mut d = get(&conn, &dire.id).unwrap();
        d.words.what = "A wolf the size of a pony.".into();
        d.facets = json!({"combat": {"core": {"hp": 30}, "wwn": {"hd": 4}}});
        save(&conn, &d).unwrap();
        let r = resolved(&conn, &dire.id).unwrap();
        assert_eq!(r.words.what, "A wolf the size of a pony.");
        assert_eq!(r.words.behaves, "Hunts in packs, circles, goes for the legs.", "an empty word is the parent's");
        assert_eq!(r.facets["combat"]["core"], json!({"hp": 30, "ac": 12, "init": 2}), "one field overridden, the rest kept");
        assert_eq!(section(&r, "combat", "wwn"), Some(&json!({"hd": 4})), "a pack's section only on the variant");
        assert_eq!(section(&r, "body", "rig"), Some(&json!("quadruped")));
        assert_eq!(root(&conn, &dire.id).unwrap(), w.id, "foe knowledge keys on the root");
    }

    #[test]
    fn a_change_cuts_a_version_and_loops_are_refused() {
        let conn = db();
        let w = wolf(&conn);
        save(&conn, &w).unwrap();
        assert_eq!(versions(&conn, &w.id).unwrap().len(), 1, "saving the same content cuts nothing");
        let mut w2 = w.clone();
        w2.words.looks = "Grey, scarred muzzle.".into();
        let w2 = save(&conn, &w2).unwrap();
        let v = versions(&conn, &w.id).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0], (w2.hash.clone(), Some(w.hash.clone())), "the new version names its parent");
        let dire = variant(&conn, &w.id, "").unwrap();
        assert_eq!(dire.name, "Wolf (variant)");
        let mut loopy = get(&conn, &w.id).unwrap();
        loopy.extends = Some(dire.id.clone());
        assert!(save(&conn, &loopy).is_err(), "a wolf can't extend its own variant");
        assert!(!forget(&conn, &w.id).unwrap(), "a kind with a variant stays");
        assert!(forget(&conn, &dire.id).unwrap());
    }

    #[test]
    fn folding_merges_objects_and_replaces_the_rest() {
        assert_eq!(fold(&json!({"a": {"x": 1, "y": 2}, "b": [1]}), &json!({"a": {"y": 3}, "b": [2], "c": null})), json!({"a": {"x": 1, "y": 3}, "b": [2], "c": null}));
    }

    #[test]
    fn a_species_is_mindless_by_default_and_a_variant_keeps_its_parents_mind() {
        let conn = db();
        let w = wolf(&conn);
        assert!(w.mindless && get(&conn, &w.id).unwrap().mindless, "mindless unless said otherwise (D-297)");
        let mut talker = get(&conn, &w.id).unwrap();
        talker.mindless = false;
        let talker = save(&conn, &talker).unwrap();
        assert!(!get(&conn, &talker.id).unwrap().mindless);
        assert_eq!(versions(&conn, &w.id).unwrap().len(), 2, "changing the flag cuts a version");
        let v = variant(&conn, &talker.id, "Dire wolf").unwrap();
        assert!(!resolved(&conn, &v.id).unwrap().mindless, "a variant of a sentient species is sentient");
    }

    #[test]
    fn a_kind_saved_before_species_keeps_its_hash() {
        let k = Kind { name: "Wolf".into(), ..Default::default() };
        let plain = hash_of(&k);
        let body = serde_json::json!({"name": "Wolf", "extends": null, "words": Words::default(), "facets": Value::Null});
        let mut h = Sha256::new();
        h.update(body.to_string().as_bytes());
        assert_eq!(plain, format!("{:x}", h.finalize())[..16], "the species fields join the hash only when set");
        assert_ne!(plain, hash_of(&Kind { adult_from: Some(25), ..k }));
    }

    #[test]
    fn life_cycle_is_year_ranges_with_notes_and_phases_only_where_declared() {
        let conn = db();
        let life = Life {
            lifespan: Some(80),
            stages: vec![
                Stage { name: "adult".into(), from_years: 20, to_years: None, behavior_note: "settled".into() },
                Stage { name: "child".into(), from_years: 0, to_years: Some(12), behavior_note: "curious".into() },
                Stage { name: "".into(), from_years: 5, to_years: None, behavior_note: "dropped".into() },
            ],
            phases: vec![],
        };
        let k = save(&conn, &Kind { name: "Human".into(), life, ..Default::default() }).unwrap();
        let k = get(&conn, &k.id).unwrap();
        assert_eq!(k.life.stages.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["child", "adult"], "sorted by when they begin; nameless dropped");
        assert_eq!(k.life.stage_at(7).map(|s| s.name.as_str()), Some("child"));
        assert!(k.life.stage_at(15).is_none(), "a gap is a gap");
        assert_eq!(k.life.stage_at(200).map(|s| s.name.as_str()), Some("adult"));
        assert_eq!(k.life.words("human", 7), "7, a human (child): curious");
        assert!(k.life.phase_at(7).is_none(), "most species have no phases");
        let bad = Kind { life: Life { stages: vec![Stage { name: "x".into(), from_years: 10, to_years: Some(5), ..Default::default() }], ..Default::default() }, ..k.clone() };
        assert!(save(&conn, &bad).unwrap_err().contains("ends before it begins"));
        let moth = save(
            &conn,
            &Kind {
                name: "Moth-kin".into(),
                life: Life { phases: vec![Phase { name: "winged".into(), from_years: 2, to_years: None, note: "flies at dusk".into() }, Phase { name: "larva".into(), from_years: 0, to_years: Some(2), note: "".into() }], ..Default::default() },
                ..Default::default()
            },
        )
        .unwrap();
        let moth = get(&conn, &moth.id).unwrap();
        assert_eq!(moth.life.words("moth-kin", 3), "3, a moth-kin, now in its winged form (flies at dusk)");
        assert_eq!(moth.life.phase_at(1).map(|p| p.name.as_str()), Some("larva"), "phases are notes: no rig changes");
    }

    #[test]
    fn a_species_can_only_raise_the_adult_age_and_a_variant_cannot_lower_its_parents() {
        let conn = db();
        let elf = save(&conn, &Kind { name: "Elf".into(), adult_from: Some(100), ..Default::default() }).unwrap();
        assert_eq!(adult_floor(&conn, &elf.id), 100);
        for no in [0, 16, 18] {
            let e = save(&conn, &Kind { name: "Imp".into(), adult_from: Some(no), ..Default::default() }).unwrap_err();
            assert!(e.contains("only raise the adult age"), "{no}: {e}");
        }
        let plain = save(&conn, &Kind { name: "Human".into(), ..Default::default() }).unwrap();
        assert_eq!(adult_floor(&conn, &plain.id), 18, "nothing asked: the rule holds");
        let v = variant(&conn, &elf.id, "Wood elf").unwrap();
        assert_eq!(adult_floor(&conn, &v.id), 100, "a variant reads its parent's");
        let mut v2 = get(&conn, &v.id).unwrap();
        v2.adult_from = Some(40);
        save(&conn, &v2).unwrap();
        assert_eq!(adult_floor(&conn, &v.id), 100, "the strictest in the chain holds");
        v2.adult_from = Some(150);
        save(&conn, &v2).unwrap();
        assert_eq!(adult_floor(&conn, &v.id), 150);
    }

    #[test]
    fn cultures_are_pointers_and_a_name_alone_is_an_open_one() {
        let conn = db();
        let k = save(
            &conn,
            &Kind {
                name: "Elf".into(),
                cultures: vec![
                    CulturePointer { target: "lorebook".into(), id: "e1".into(), name: " Sun Court ".into() },
                    CulturePointer { target: "lorebook".into(), id: "e1".into(), name: "Sun Court".into() },
                    CulturePointer { target: "world".into(), id: "".into(), name: "Marsh clans".into() },
                    CulturePointer { target: "lorebook".into(), id: "x".into(), name: "  ".into() },
                ],
                ..Default::default()
            },
        )
        .unwrap();
        let c = get(&conn, &k.id).unwrap().cultures;
        assert_eq!(c.len(), 2, "the same pointer once; nameless dropped");
        assert_eq!((c[0].target.as_str(), c[0].id.as_str(), c[0].name.as_str()), ("lorebook", "e1", "Sun Court"));
        assert_eq!((c[1].target.as_str(), c[1].id.as_str()), ("open", ""), "no id to point at: open, to be written");
        let v = variant(&conn, &k.id, "").unwrap();
        assert_eq!(resolved(&conn, &v.id).unwrap().cultures.len(), 2, "a variant points where its parent does");
    }
}
