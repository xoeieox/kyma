//! Worlds made in Create (D-097, D-205, D-206; WORLD-CREATION r2). A world
//! starts from a named center (the cosmogonic seed) and grows outward along
//! two structures: the **axis** (above, here, below) and the **wheel** (spokes
//! radiating from the center, each generating or overcoming others).
//!
//! - A world is its name, its center and a list of entries (a faction, a
//!   person, a place, a tension, a history, a theme, an item, a creature).
//!   Each entry sits on a layer of the axis, on a spoke of the wheel, or both.
//! - Every entry remembers where it came from: `desk` (written here),
//!   `assisted` (accepted from Kyma) or `reroot` (a new local version of
//!   something from the library; the original is never touched, D-060).
//! - Entries Kyma or a re-root proposes wait as `pending` until the author
//!   accepts them; pending entries are never part of a version.
//! - An entry may be marked as diverging from the center: a signal shown to
//!   the author, never a block (MVP Scope "seed resonance").
//! - Versions are hashed manifests of the accepted content, each naming its
//!   parent, like items and settings. Changing the center is a new version of
//!   the same world, and the version says so (D-206).
//!
//! - Kyma's world conversation (`app/world_assist.rs`, W2 and W3) proposes
//!   entries and spokes as pending, and centers as suggestions in its turn.
//!   An entry it proposes may replace an accepted one (`replaces`): accepting
//!   puts the new words in the old entry's place.
//! - Sealing (W4) derives the world's primitives (tonal, axis, wheel) for the
//!   author to review, then cuts a version marked sealed.
//! - A story can be played in a world (W5): the session is bound to a version,
//!   the world reaches the cast as lore, and what the story establishes can be
//!   sent back as pending entries (`origin: play`), the author's call (D-084).
//!
//! The earlier Worlds half (`app/worlds`, one world.db per world) is separate
//! and unchanged; this is the library's world asset.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

/// Library tables for worlds (an engine step added after the split, D-205).
pub const SCHEMA_WORLDS: &str = r#"
CREATE TABLE IF NOT EXISTS world (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    body_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS world_version (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    hash TEXT NOT NULL,
    parent_hash TEXT,
    origin TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    body_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS world_version_by_world ON world_version(world_id, seq);
"#;

/// Kyma's world conversation, and which sessions are played in which world
/// version (W2, W5): a second engine step after the split.
pub const SCHEMA_WORLDS_PLAY: &str = r#"
CREATE TABLE IF NOT EXISTS world_turn (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    proposals TEXT NOT NULL DEFAULT '[]',
    next TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS world_turn_by_world ON world_turn(world_id, seq);
CREATE TABLE IF NOT EXISTS world_binding (
    session_id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    version_seq INTEGER NOT NULL,
    bound_at TEXT NOT NULL
);
"#;

/// The three layers of a world's primitives (the April derivation).
pub const PRIMITIVE_LAYERS: &[&str] = &["tonal", "axis", "wheel"];

/// The axis, top to bottom.
pub const LAYERS: &[&str] = &["above", "here", "below"];

/// What an entry can be (the April seed's card kinds, plus creature and place).
pub const ENTRY_KINDS: &[&str] = &["faction", "person", "place", "tension", "history", "theme", "item", "creature"];

/// How two spokes of the wheel bear on each other (Wu Xing: one feeds another, one checks another).
pub const SPOKE_TIES: &[&str] = &["generates", "overcomes"];

/// The interview's steps (D-205): the center first, then the axis, then the wheel.
pub const STEPS: &[&str] = &["seed", "above", "here", "below", "wheel"];

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Source {
    /// `character`, `item`, `setting`, `scene`, `monster`, `lorebook` or `story`.
    pub kind: String,
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Entry {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    /// `above`, `here` or `below`; None when it sits only on the wheel.
    #[serde(default)]
    pub layer: Option<String>,
    #[serde(default)]
    pub spoke: Option<String>,
    /// `desk`, `assisted`, `reroot` or `play` (sent back from a story).
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub source: Option<Source>,
    #[serde(default)]
    pub pending: bool,
    /// How it pulls away from the center, in words; None when it doesn't.
    #[serde(default)]
    pub diverges: Option<String>,
    /// For a pending entry: the accepted entry it would replace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
    /// The lorebook keys it came with, which bring it into play (L1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<String>,
    /// SillyTavern's secondary keys, read when `selective` (B1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secondary: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub selective: bool,
    /// Always on in play, whatever is said (B1).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub constant: bool,
    /// The slot it sits in, if the author put it in one (D-276). Never part of a version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SpokeTie {
    /// `generates` or `overcomes`.
    pub how: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Spoke {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// What this spoke is: its force, its character.
    #[serde(default)]
    pub nature: String,
    #[serde(default)]
    pub ties: Vec<SpokeTie>,
    /// Proposed by Kyma and not yet accepted.
    #[serde(default)]
    pub pending: bool,
}

/// A shape the world still wants filled (D-276). Frame slots come with every
/// world and are worked out here; the world keeps only what the author changed
/// about them (a name, a dismissal) and the slots the author added.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Slot {
    pub id: String,
    #[serde(default)]
    pub label: String,
    /// `above`, `here`, `below`, `wheel` or `center`.
    #[serde(default)]
    pub place: String,
    /// Library kinds that fit (`character`, `setting`…); empty means anything.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fits: Vec<String>,
    /// What the shape wants, in the author's words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dismissed: bool,
}

pub const SLOT_PLACES: &[&str] = &["above", "here", "below", "wheel", "center"];

/// The seed's tiers as shapes, in the order the interview walks them:
/// (id, label, place, library kinds that fit).
const FRAME: &[(&str, &str, &str, &[&str])] = &[
    ("frame:start", "Where it starts", "here", &["setting", "scene"]),
    ("frame:live", "Who lives here", "here", &["character", "monster"]),
    ("frame:rules", "What rules over it", "above", &["character", "monster"]),
    ("frame:buried", "What's buried", "below", &["item", "monster"]),
    ("frame:against", "An opposing force", "wheel", &["character", "monster"]),
    ("frame:rule", "A rule", "center", &[]),
];

/// A slot with what sits in it now, for the profile.
#[derive(Debug, Clone, Serialize)]
pub struct SlotView {
    #[serde(flatten)]
    pub slot: Slot,
    pub custom: bool,
    /// Entries on this shelf, accepted or waiting.
    pub entries: Vec<String>,
}

/// Every slot the world shows: the frame, with the author's changes laid over
/// it, then the author's own. A slot is a shelf: it keeps holding after the
/// first thing goes in, and nothing marks it as filled or empty.
pub fn slots(w: &World) -> Vec<SlotView> {
    let on = |id: &str| w.entries.iter().filter(|e| e.slot.as_deref() == Some(id)).map(|e| e.id.clone()).collect::<Vec<_>>();
    let mut out: Vec<SlotView> = FRAME
        .iter()
        .map(|(id, label, place, fits)| {
            let mine = w.slots.iter().find(|s| s.id == *id);
            let slot = Slot {
                id: (*id).into(),
                label: mine.map(|s| s.label.trim()).filter(|l| !l.is_empty()).unwrap_or(label).into(),
                place: (*place).into(),
                fits: fits.iter().map(|k| (*k).into()).collect(),
                note: mine.map(|s| s.note.clone()).unwrap_or_default(),
                dismissed: mine.is_some_and(|s| s.dismissed),
            };
            SlotView { entries: on(id), slot, custom: false }
        })
        .collect();
    out.extend(w.slots.iter().filter(|s| !s.id.starts_with("frame:")).map(|s| SlotView { entries: on(&s.id), slot: s.clone(), custom: true }));
    out
}

/// One load-bearing concept of the world, derived when it is sealed (W4).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Primitive {
    pub id: String,
    /// `tonal`, `axis` or `wheel`.
    pub layer: String,
    pub name: String,
    pub body: String,
    #[serde(default)]
    pub pending: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct World {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// The one thing everything else exists because of.
    #[serde(default)]
    pub center: String,
    /// Who last wrote the name and the center: `desk` or `assisted`.
    #[serde(default)]
    pub provenance: Map<String, Value>,
    #[serde(default)]
    pub entries: Vec<Entry>,
    #[serde(default)]
    pub spokes: Vec<Spoke>,
    #[serde(default)]
    pub primitives: Vec<Primitive>,
    /// What the author changed about the frame slots, and slots they added (D-276). Scaffolding: not in a version, never in play.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<Slot>,
    /// The story this world was continued from, if any (W5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Source>,
    /// Where the interview is.
    #[serde(default)]
    pub step: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorldSummary {
    pub id: String,
    pub name: String,
    pub center: String,
    pub entries: usize,
    pub versions: usize,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct VersionInfo {
    pub seq: i64,
    pub hash: String,
    pub parent_hash: Option<String>,
    pub origin: String,
    pub note: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorldView {
    pub world: World,
    pub versions: Vec<VersionInfo>,
    pub slots: Vec<SlotView>,
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn origin_ok(o: &str) -> bool {
    matches!(o, "desk" | "assisted" | "reroot" | "play")
}

/// Keep only what a world can hold: known layers, kinds and ties, spokes that
/// exist, no tie to itself. Unknown values are dropped, never guessed.
fn tidy(mut w: World) -> World {
    w.name = w.name.trim().to_string();
    w.center = w.center.trim_end().to_string();
    if !STEPS.contains(&w.step.as_str()) {
        w.step = if w.center.trim().is_empty() { "seed".into() } else { "above".into() };
    }
    w.provenance.retain(|k, v| (k == "name" || k == "center") && v.as_str().is_some_and(|o| o == "desk" || o == "assisted"));
    for s in &mut w.spokes {
        if s.id.is_empty() {
            s.id = new_id();
        }
        s.name = s.name.trim().to_string();
    }
    let spoke_ids: Vec<String> = w.spokes.iter().map(|s| s.id.clone()).collect();
    for s in &mut w.spokes {
        let me = s.id.clone();
        let mut seen: Vec<SpokeTie> = Vec::new();
        for t in s.ties.drain(..) {
            if SPOKE_TIES.contains(&t.how.as_str()) && t.to != me && spoke_ids.contains(&t.to) && !seen.contains(&t) {
                seen.push(t);
            }
        }
        s.ties = seen;
    }
    for e in &mut w.entries {
        if e.id.is_empty() {
            e.id = new_id();
        }
        if !ENTRY_KINDS.contains(&e.kind.as_str()) {
            e.kind = "theme".into();
        }
        if e.layer.as_deref().is_some_and(|l| !LAYERS.contains(&l)) {
            e.layer = None;
        }
        if e.spoke.as_ref().is_some_and(|s| !spoke_ids.contains(s)) {
            e.spoke = None;
        }
        if !origin_ok(&e.origin) {
            e.origin = "desk".into();
        }
        e.title = e.title.trim().to_string();
        e.diverges = e.diverges.take().map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
    }
    w.entries.retain(|e| !e.title.is_empty() || !e.text.trim().is_empty());
    let entry_ids: Vec<String> = w.entries.iter().filter(|e| !e.pending).map(|e| e.id.clone()).collect();
    for e in &mut w.entries {
        if !e.pending || e.replaces.as_ref().is_some_and(|r| !entry_ids.contains(r)) {
            e.replaces = None;
        }
    }
    let mut seen_slots: Vec<String> = Vec::new();
    w.slots.retain_mut(|s| {
        s.label = s.label.trim().to_string();
        s.note = s.note.trim().to_string();
        let frame = FRAME.iter().find(|f| f.0 == s.id);
        if s.id.is_empty() {
            s.id = new_id();
        }
        let keep = match frame {
            Some(f) => {
                s.place = f.2.into();
                s.fits = f.3.iter().map(|k| (*k).into()).collect();
                s.dismissed || !s.label.is_empty() || !s.note.is_empty()
            }
            None => {
                s.dismissed = false;
                !s.id.starts_with("frame:") && !s.label.is_empty() && SLOT_PLACES.contains(&s.place.as_str())
            }
        };
        keep && !seen_slots.contains(&s.id) && {
            seen_slots.push(s.id.clone());
            true
        }
    });
    for e in &mut w.entries {
        if e.slot.as_ref().is_some_and(|id| !FRAME.iter().any(|f| f.0 == id) && !seen_slots.contains(id)) {
            e.slot = None;
        }
    }
    for p in &mut w.primitives {
        if p.id.is_empty() {
            p.id = new_id();
        }
        p.name = p.name.trim().to_string();
        p.body = p.body.trim().to_string();
    }
    w.primitives.retain(|p| PRIMITIVE_LAYERS.contains(&p.layer.as_str()) && !(p.name.is_empty() && p.body.is_empty()));
    w
}

fn write(conn: &Connection, w: World) -> Result<World, String> {
    let mut w = tidy(w);
    let at = now();
    if w.created_at.is_empty() {
        w.created_at = at.clone();
    }
    w.updated_at = at;
    let body = serde_json::to_string(&w).map_err(err)?;
    conn.execute(
        "INSERT INTO world (id, name, body_json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET name = ?2, body_json = ?3, updated_at = ?5",
        params![w.id, w.name, body, w.created_at, w.updated_at],
    )
    .map_err(err)?;
    Ok(w)
}

/// A world taken from someone else's shared work: its accepted content as a new world of this install (a new id,
/// the first version cut now). Nothing about who made it is written into the world itself.
pub fn adopt(conn: &Connection, body: &Value) -> Result<World, String> {
    let mut b = body.clone();
    b["id"] = json!(new_id());
    let mut w: World = serde_json::from_value(b).map_err(|e| format!("That world can't be read: {e}"))?;
    w.created_at.clear();
    w.from = None;
    w.step.clear();
    let w = write(conn, w)?;
    snapshot(conn, &w.id)?;
    Ok(w)
}

/// A new world. A line typed on the Create front page becomes its center,
/// written by the author.
pub fn new_world(conn: &Connection, name: &str, center: &str) -> Result<World, String> {
    let mut w = World { id: new_id(), name: name.trim().into(), center: center.trim().into(), ..World::default() };
    for (k, v) in [("name", &w.name), ("center", &w.center)] {
        if !v.is_empty() {
            w.provenance.insert(k.into(), json!("desk"));
        }
    }
    write(conn, w)
}

pub fn get(conn: &Connection, id: &str) -> Result<World, String> {
    let body: String = conn
        .query_row("SELECT body_json FROM world WHERE id = ?1", params![id], |r| r.get(0))
        .optional()
        .map_err(err)?
        .ok_or("That world isn't here any more.")?;
    serde_json::from_str(&body).map_err(err)
}

/// Save what the profile holds. A name or center that changed is the author's
/// (`desk`); entries keep the origin they came with.
pub fn save(conn: &Connection, w: World) -> Result<World, String> {
    let mut w = w;
    if let Ok(old) = get(conn, &w.id) {
        w.created_at = old.created_at.clone();
        let mut prov = old.provenance.clone();
        if old.name.trim() != w.name.trim() {
            prov.insert("name".into(), json!("desk"));
        }
        if old.center.trim() != w.center.trim() {
            prov.insert("center".into(), json!("desk"));
        }
        w.provenance = prov;
    }
    write(conn, w)
}

/// Add an entry (pending when Kyma or a re-root proposes it).
pub fn add_entry(conn: &Connection, world_id: &str, mut e: Entry) -> Result<World, String> {
    let mut w = get(conn, world_id)?;
    e.id = new_id();
    if e.title.trim().is_empty() && e.text.trim().is_empty() {
        return Err("An entry needs a title or some words.".into());
    }
    w.entries.push(e);
    write(conn, w)
}

fn slot_place(w: &World, slot_id: &str) -> Result<String, String> {
    slots(w).into_iter().find(|s| s.slot.id == slot_id).map(|s| s.slot.place).ok_or_else(|| "That slot isn't here any more.".to_string())
}

/// What a slot's place means for an entry: its layer, or none on the wheel and at the center.
fn layer_of(place: &str) -> Option<String> {
    LAYERS.contains(&place).then(|| place.to_string())
}

/// Put an entry on a slot's shelf. The author did it, so it is accepted at
/// once and takes the slot's layer (D-276).
pub fn place_in_slot(conn: &Connection, world_id: &str, entry_id: &str, slot_id: &str) -> Result<World, String> {
    let mut w = get(conn, world_id)?;
    let layer = layer_of(&slot_place(&w, slot_id)?);
    let e = w.entries.iter_mut().find(|e| e.id == entry_id).ok_or("That entry isn't here any more.")?;
    e.slot = Some(slot_id.to_string());
    e.layer = layer;
    e.pending = false;
    e.replaces = None;
    write(conn, w)
}

/// Write a line straight onto a slot's shelf.
pub fn write_in_slot(conn: &Connection, world_id: &str, slot_id: &str, title: &str, text: &str) -> Result<World, String> {
    let w = get(conn, world_id)?;
    let place = slot_place(&w, slot_id)?;
    let kind = match place.as_str() {
        "above" => "theme",
        "here" => "place",
        "below" => "history",
        "wheel" => "faction",
        _ => "theme",
    };
    let w = add_entry(
        conn,
        world_id,
        Entry { kind: kind.into(), title: title.trim().into(), text: text.trim().into(), layer: layer_of(&place), origin: "desk".into(), slot: Some(slot_id.into()), ..Entry::default() },
    )?;
    Ok(w)
}

/// Accept or reject a pending entry, spoke or primitive. Accepting keeps it as
/// it stands now (with any edits the author made while it waited), and an
/// entry that replaces another takes that one's place; rejecting removes it.
pub fn resolve(conn: &Connection, world_id: &str, id: &str, accept: bool) -> Result<World, String> {
    let mut w = get(conn, world_id)?;
    if let Some(i) = w.entries.iter().position(|e| e.id == id) {
        if !accept {
            w.entries.remove(i);
        } else if let Some(old) = w.entries[i].replaces.clone().and_then(|r| w.entries.iter().position(|e| e.id == r)) {
            let mut e = w.entries.remove(i);
            let at = if old > i { old - 1 } else { old };
            e.id = w.entries[at].id.clone();
            e.pending = false;
            e.replaces = None;
            w.entries[at] = e;
        } else {
            w.entries[i].pending = false;
        }
    } else if let Some(i) = w.spokes.iter().position(|s| s.id == id) {
        if accept {
            w.spokes[i].pending = false;
        } else {
            w.spokes.remove(i);
            for e in &mut w.entries {
                if e.spoke.as_deref() == Some(id) {
                    e.spoke = None;
                }
            }
        }
    } else if let Some(i) = w.primitives.iter().position(|p| p.id == id) {
        if accept {
            w.primitives[i].pending = false;
        } else {
            w.primitives.remove(i);
        }
    } else {
        return Err("That isn't waiting here any more.".into());
    }
    write(conn, w)
}

/// Add Kyma's proposals to the world as pending.
pub fn propose(conn: &Connection, world_id: &str, entries: Vec<Entry>, spokes: Vec<Spoke>) -> Result<World, String> {
    let mut w = get(conn, world_id)?;
    for mut s in spokes {
        if s.id.is_empty() {
            s.id = new_id();
        }
        s.pending = true;
        w.spokes.push(s);
    }
    for mut e in entries {
        e.id = new_id();
        e.pending = true;
        w.entries.push(e);
    }
    write(conn, w)
}

/// Replace the world wholesale (Kyma's placements of pending entries, which
/// the caller has already checked touch only pending ones).
pub fn put(conn: &Connection, w: World) -> Result<World, String> {
    write(conn, w)
}

pub fn versions(conn: &Connection, id: &str) -> Result<Vec<VersionInfo>, String> {
    let mut st = conn
        .prepare("SELECT seq, hash, parent_hash, origin, note, created_at FROM world_version WHERE world_id = ?1 ORDER BY seq")
        .map_err(err)?;
    let rows = st
        .query_map(params![id], |r| {
            Ok(VersionInfo { seq: r.get(0)?, hash: r.get(1)?, parent_hash: r.get(2)?, origin: r.get(3)?, note: r.get(4)?, created_at: r.get(5)? })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn view(conn: &Connection, id: &str) -> Result<WorldView, String> {
    let world = get(conn, id)?;
    Ok(WorldView { slots: slots(&world), world, versions: versions(conn, id)? })
}

pub fn list(conn: &Connection) -> Result<Vec<WorldSummary>, String> {
    let mut st = conn
        .prepare("SELECT w.body_json, (SELECT COUNT(*) FROM world_version v WHERE v.world_id = w.id) FROM world w ORDER BY w.updated_at DESC")
        .map_err(err)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).map_err(err)?;
    let mut out = Vec::new();
    for row in rows {
        let (body, n) = row.map_err(err)?;
        let w: World = serde_json::from_str(&body).map_err(err)?;
        out.push(WorldSummary {
            id: w.id.clone(),
            name: w.name.clone(),
            center: w.center.chars().take(140).collect(),
            entries: w.entries.iter().filter(|e| !e.pending).count(),
            versions: n as usize,
            updated_at: w.updated_at.clone(),
        });
    }
    Ok(out)
}

pub fn delete(conn: &Connection, id: &str) -> Result<(), String> {
    for sql in ["DELETE FROM world_version WHERE world_id = ?1", "DELETE FROM world WHERE id = ?1"] {
        conn.execute(sql, params![id]).map_err(err)?;
    }
    Ok(())
}

/// What a version is made of: the accepted content, nothing about when or who.
/// Entries and spokes keep their order; pending entries aren't in it.
fn content(w: &World) -> Value {
    let entries: Vec<Value> = w
        .entries
        .iter()
        .filter(|e| !e.pending)
        .map(|e| {
            let mut v = json!({"id": e.id, "kind": e.kind, "title": e.title, "text": e.text, "layer": e.layer, "spoke": e.spoke, "origin": e.origin, "source": e.source, "diverges": e.diverges});
            // Keys go into the version only when an entry has them, so a world
            // without any hashes as it always did (B1).
            if !e.keys.is_empty() {
                v["keys"] = json!(e.keys);
            }
            if !e.secondary.is_empty() {
                v["secondary"] = json!(e.secondary);
            }
            if e.selective {
                v["selective"] = json!(true);
            }
            if e.constant {
                v["constant"] = json!(true);
            }
            v
        })
        .collect();
    let spokes: Vec<Value> = w
        .spokes
        .iter()
        .filter(|s| !s.pending)
        .map(|s| json!({"id": s.id, "name": s.name, "nature": s.nature, "ties": s.ties}))
        .collect();
    let mut c = json!({"name": w.name, "center": w.center, "entries": entries, "spokes": spokes});
    let prims: Vec<Value> = w.primitives.iter().filter(|p| !p.pending).map(|p| json!({"layer": p.layer, "name": p.name, "body": p.body})).collect();
    if !prims.is_empty() {
        c["primitives"] = Value::from(prims);
    }
    c
}

/// The world as it stands now (accepted content only), in the shape a
/// version keeps: what its Lore tab shows before the next version is cut.
pub fn current_body(conn: &Connection, id: &str) -> Result<Value, String> {
    Ok(content(&get(conn, id)?))
}

fn hash(v: &Value) -> String {
    Sha256::digest(serde_json::to_string(v).unwrap_or_default().as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Cut a version if the accepted content changed since the last one. A changed
/// center is still the same world: a new version that says so (D-206).
pub fn snapshot(conn: &Connection, id: &str) -> Result<Option<VersionInfo>, String> {
    let w = get(conn, id)?;
    if w.name.is_empty() && w.center.trim().is_empty() && w.entries.iter().all(|e| e.pending) {
        return Ok(None);
    }
    let c = content(&w);
    let h = hash(&c);
    let last: Option<(i64, String, String)> = conn
        .query_row("SELECT seq, hash, body_json FROM world_version WHERE world_id = ?1 ORDER BY seq DESC LIMIT 1", params![id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()
        .map_err(err)?;
    if last.as_ref().is_some_and(|(_, lh, _)| *lh == h) {
        return Ok(None);
    }
    let before: Value = last.as_ref().and_then(|(_, _, b)| serde_json::from_str(b).ok()).unwrap_or(Value::Null);
    let old_center = before["center"].as_str().unwrap_or("");
    let note = if last.is_some() && old_center.trim() != w.center.trim() {
        if old_center.trim().is_empty() { "center named".to_string() } else { format!("center changed (was: {})", old_center.trim()) }
    } else {
        String::new()
    };
    // Kyma's hand is in it when the center or any new or changed entry came from Kyma.
    let old_entries: Vec<Value> = before["entries"].as_array().cloned().unwrap_or_default();
    let assisted = (w.center.trim() != old_center.trim() && w.provenance.get("center").and_then(Value::as_str) == Some("assisted"))
        || c["entries"].as_array().into_iter().flatten().any(|e| e["origin"] == "assisted" && !old_entries.contains(e))
        || (c.get("primitives").is_some() && c.get("primitives") != before.get("primitives"));
    let v = VersionInfo {
        seq: last.as_ref().map(|(s, _, _)| s + 1).unwrap_or(1),
        hash: h,
        parent_hash: last.map(|(_, lh, _)| lh),
        origin: if assisted { "assisted" } else { "desk" }.into(),
        note,
        created_at: now(),
    };
    conn.execute(
        "INSERT INTO world_version (id, world_id, seq, hash, parent_hash, origin, note, body_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![new_id(), id, v.seq, v.hash, v.parent_hash, v.origin, v.note, serde_json::to_string(&c).map_err(err)?, v.created_at],
    )
    .map_err(err)?;
    Ok(Some(v))
}

/// Seal the world (W4): with the center named and no primitive waiting, cut a
/// version if anything changed and mark the latest one sealed.
pub fn seal(conn: &Connection, id: &str) -> Result<VersionInfo, String> {
    let w = get(conn, id)?;
    if w.center.trim().is_empty() {
        return Err("Name the center first: a sealed world is read against it.".into());
    }
    if w.primitives.iter().any(|p| p.pending) {
        return Err("Accept or set aside the primitives that are waiting first.".into());
    }
    snapshot(conn, id)?;
    conn.execute(
        "UPDATE world_version SET note = CASE WHEN note = '' THEN 'sealed' ELSE note || '; sealed' END
         WHERE world_id = ?1 AND seq = (SELECT MAX(seq) FROM world_version WHERE world_id = ?1) AND note NOT LIKE '%sealed%'",
        params![id],
    )
    .map_err(err)?;
    versions(conn, id)?.pop().ok_or_else(|| "Nothing to seal yet.".to_string())
}

// ── Stories in a world (W5) ──

/// A session played in a world: which version it reads.
#[derive(Debug, Clone, Serialize)]
pub struct Bound {
    pub world_id: String,
    pub name: String,
    pub version_seq: i64,
    pub sealed: bool,
    /// The world has versions newer than the one this story reads.
    pub newer: bool,
}

/// Play this session in a world (its latest version, cut now if needed), or
/// in none.
pub fn bind(conn: &Connection, session_id: &str, world_id: Option<&str>) -> Result<Option<Bound>, String> {
    conn.execute("DELETE FROM world_binding WHERE session_id = ?1", params![session_id]).map_err(err)?;
    let Some(wid) = world_id else { return Ok(None) };
    let w = get(conn, wid)?;
    if w.center.trim().is_empty() {
        return Err(format!("{} has no center yet, so there's nothing to play in.", if w.name.is_empty() { "That world" } else { &w.name }));
    }
    snapshot(conn, wid)?;
    let seq = versions(conn, wid)?.last().map(|v| v.seq).ok_or("That world has no version yet.")?;
    conn.execute(
        "INSERT INTO world_binding (session_id, world_id, version_seq, bound_at) VALUES (?1, ?2, ?3, ?4)",
        params![session_id, wid, seq, now()],
    )
    .map_err(err)?;
    bound(conn, session_id)
}

pub fn bound(conn: &Connection, session_id: &str) -> Result<Option<Bound>, String> {
    let row: Option<(String, i64)> = conn
        .query_row("SELECT world_id, version_seq FROM world_binding WHERE session_id = ?1", params![session_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(err)?;
    let Some((wid, seq)) = row else { return Ok(None) };
    let Ok(w) = get(conn, &wid) else { return Ok(None) };
    let vs = versions(conn, &wid)?;
    let sealed = vs.iter().find(|v| v.seq == seq).is_some_and(|v| v.note.contains("sealed"));
    Ok(Some(Bound { world_id: wid, name: w.name, version_seq: seq, sealed, newer: vs.last().is_some_and(|v| v.seq > seq) }))
}

/// The accepted content of one version, as it was cut.
pub fn version_body(conn: &Connection, world_id: &str, seq: i64) -> Result<Value, String> {
    let body: String = conn
        .query_row("SELECT body_json FROM world_version WHERE world_id = ?1 AND seq = ?2", params![world_id, seq], |r| r.get(0))
        .optional()
        .map_err(err)?
        .ok_or("That version isn't here any more.")?;
    serde_json::from_str(&body).map_err(err)
}

/// The world's frame for the cast (W5): its name, the center and the sealed
/// tonal primitives. Its entries are a book like any other and reach each
/// speaker through the lore lane (`lore::bound_world_book`, B1), so who knows
/// what holds for them too. Empty when the session isn't in a world.
pub fn lane(conn: &Connection, session_id: &str) -> String {
    let Ok(Some(b)) = bound(conn, session_id) else { return String::new() };
    let Ok(c) = version_body(conn, &b.world_id, b.version_seq) else { return String::new() };
    let name = c["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("this world");
    let mut s = format!("\n\n[The world: {name}]\nAt its center: {}\n", c["center"].as_str().unwrap_or("").trim());
    for p in c["primitives"].as_array().into_iter().flatten().filter(|p| p["layer"] == "tonal") {
        s.push_str(&format!("What this world is: {}. {}\n", p["name"].as_str().unwrap_or(""), p["body"].as_str().unwrap_or("")));
    }
    s.push_str("Keep to this world and never contradict it. What the story adds belongs to the story until the author sends it to the world.\n");
    s
}

// ───────────────────────── a lorebook again (B1c) ─────────────────────────

/// What a newer copy of a lorebook changes in a world that came from it:
/// entries matched by the book's name and each entry's uid.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct BookDiff {
    pub book: String,
    pub new: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
    pub same: usize,
}

/// The uid a lorebook entry was pulled in with, when it came from `book`.
fn book_uid<'a>(e: &'a Entry, book: &str) -> Option<&'a str> {
    let s = e.source.as_ref().filter(|s| s.kind == "lorebook" && s.name == book)?;
    s.id.rsplit_once('#').map(|(_, u)| u)
}

/// A book's name, or its file's when it has none.
pub fn book_name(name: String, file: &str) -> String {
    if name.is_empty() { file.trim_end_matches(".json").trim_end_matches(".png").to_string() } else { name }
}

/// Worlds holding entries from a lorebook of this name (for "update it?").
pub fn worlds_from_book(conn: &Connection, book: &str) -> Result<Vec<WorldSummary>, String> {
    let mut out = Vec::new();
    for s in list(conn)? {
        let w = get(conn, &s.id)?;
        if w.entries.iter().any(|e| book_uid(e, book).is_some()) {
            out.push(s);
        }
    }
    Ok(out)
}

/// What re-importing `book` into the world would change. Nothing is written.
pub fn book_diff(conn: &Connection, world_id: &str, book: &Value, file: &str) -> Result<BookDiff, String> {
    let (name, lore) = read_lorebook(book);
    let name = book_name(name, file);
    let w = get(conn, world_id)?;
    let mut d = BookDiff { book: name.clone(), ..BookDiff::default() };
    for l in &lore {
        match w.entries.iter().find(|e| book_uid(e, &name) == Some(l.uid.as_str())) {
            None => d.new.push(l.title.clone()),
            Some(e) if e.text.trim() != l.text.trim() || e.title != l.title || e.keys != l.keys || e.secondary != l.secondary || e.constant != l.constant => {
                d.changed.push(l.title.clone())
            }
            Some(_) => d.same += 1,
        }
    }
    for e in &w.entries {
        if let Some(u) = book_uid(e, &name) {
            if !lore.iter().any(|l| l.uid == u) {
                d.removed.push(if e.title.is_empty() { e.text.chars().take(40).collect() } else { e.title.clone() });
            }
        }
    }
    Ok(d)
}

/// Take a newer copy of a lorebook into the world it came from, as shown by
/// `book_diff`: changed entries change in place (their id, place and sorts
/// stay), removed ones go, new ones wait to be placed like any import; then a
/// new version is cut. Returns the world and what changed.
pub fn apply_book(conn: &Connection, world_id: &str, book: &Value, file: &str) -> Result<(World, BookDiff), String> {
    let d = book_diff(conn, world_id, book, file)?;
    let (_, lore) = read_lorebook(book);
    let name = d.book.clone();
    let mut w = get(conn, world_id)?;
    w.entries.retain(|e| match book_uid(e, &name) {
        Some(u) => lore.iter().any(|l| l.uid == u),
        None => true,
    });
    for e in &mut w.entries {
        let Some(u) = book_uid(e, &name).map(str::to_string) else { continue };
        if let Some(l) = lore.iter().find(|l| l.uid == u) {
            e.title = l.title.clone();
            e.text = l.text.clone();
            e.keys = l.keys.clone();
            e.secondary = l.secondary.clone();
            e.selective = l.selective;
            e.constant = l.constant;
        }
    }
    let fresh: Vec<Entry> = lore
        .iter()
        .filter(|l| !w.entries.iter().any(|e| book_uid(e, &name) == Some(l.uid.as_str())))
        .map(|l| Entry {
            kind: l.kind.clone().unwrap_or_else(|| "theme".into()),
            title: l.title.clone(),
            text: l.text.clone(),
            layer: l.layer.clone(),
            keys: l.keys.clone(),
            secondary: l.secondary.clone(),
            selective: l.selective,
            constant: l.constant,
            origin: "reroot".into(),
            source: Some(Source { kind: "lorebook".into(), id: format!("{file}#{}", l.uid), name: name.clone() }),
            ..Entry::default()
        })
        .collect();
    write(conn, w)?;
    let w = propose(conn, world_id, fresh, vec![])?;
    snapshot(conn, world_id)?;
    Ok((w, d))
}

/// What a canon fact becomes in a world, and where it sits by default.
fn fact_entry(kind: &str) -> (&'static str, Option<&'static str>) {
    match kind {
        "person" => ("person", Some("here")),
        "place" => ("place", Some("here")),
        "event" => ("history", Some("below")),
        "rule" => ("theme", Some("above")),
        _ => ("item", Some("here")),
    }
}

fn story_title(conn: &Connection, session_id: &str) -> Result<String, String> {
    conn.query_row("SELECT title FROM chat_session WHERE id = ?1", params![session_id], |r| r.get(0))
        .optional()
        .map_err(err)?
        .ok_or_else(|| "That story isn't here any more.".to_string())
}

fn fact_entries(facts: &[crate::canon::Fact], story: &Source) -> Vec<Entry> {
    facts
        .iter()
        .map(|f| {
            let (kind, layer) = fact_entry(&f.kind);
            Entry {
                kind: kind.into(),
                title: f.subject.trim().into(),
                text: f.text.trim().into(),
                layer: layer.map(Into::into),
                origin: "play".into(),
                source: Some(Source { kind: "story".into(), id: f.id.clone(), name: story.name.clone() }),
                ..Entry::default()
            }
        })
        .collect()
}

/// Continue a story as a world (W5, opening B): a new world named for the
/// story, its accepted canon waiting as entries, no center yet so Kyma reads
/// them and proposes one.
pub fn from_story(conn: &Connection, session_id: &str) -> Result<World, String> {
    let title = story_title(conn, session_id)?;
    let facts: Vec<_> = crate::canon::facts(conn, session_id)?.into_iter().filter(|f| f.state == "accepted").collect();
    let story = Source { kind: "story".into(), id: session_id.into(), name: title.clone() };
    let mut w = new_world(conn, &title, "")?;
    w.from = Some(story.clone());
    write(conn, w.clone())?;
    propose(conn, &w.id, fact_entries(&facts, &story), vec![])
}

/// Send what a story established back to its world (the wrap card, W5):
/// accepted facts not sent before wait in the world as entries from play, and
/// the facts' scope becomes `world`. Returns the world and how many went.
pub fn send_canon(conn: &Connection, session_id: &str) -> Result<(World, usize), String> {
    let b = bound(conn, session_id)?.ok_or("This story isn't played in a world.")?;
    let title = story_title(conn, session_id)?;
    let facts: Vec<_> = crate::canon::facts(conn, session_id)?.into_iter().filter(|f| f.state == "accepted" && f.scope != "world").collect();
    let w = get(conn, &b.world_id)?;
    let fresh: Vec<_> = facts.into_iter().filter(|f| !w.entries.iter().any(|e| e.source.as_ref().is_some_and(|s| s.id == f.id))).collect();
    let n = fresh.len();
    let story = Source { kind: "story".into(), id: session_id.into(), name: title };
    let w = propose(conn, &b.world_id, fact_entries(&fresh, &story), vec![])?;
    for f in &fresh {
        conn.execute("UPDATE canon_fact SET scope = 'world' WHERE id = ?1", params![f.id]).map_err(err)?;
    }
    Ok((w, n))
}

// ── Lorebooks pulled in (W3) ──

/// One lore entry read from a lorebook: its title, words, and (from a Kyma
/// export) the kind and layer it had.
#[derive(Debug, Clone, PartialEq)]
pub struct Lore {
    pub uid: String,
    pub title: String,
    pub keys: Vec<String>,
    pub secondary: Vec<String>,
    pub selective: bool,
    pub constant: bool,
    pub text: String,
    pub kind: Option<String>,
    pub layer: Option<String>,
}

/// Read a lorebook: SillyTavern world info (`entries` as a map or a list, or
/// the older `worldinfo` list), a character card's `character_book`, or a card
/// holding one. Returns its name and entries. One reader for every book
/// (`lore::read_book`, B1); what's added here is the place a Kyma export
/// wrote for each entry, and leaving out a Kyma export's center entry.
pub fn read_lorebook(v: &Value) -> (String, Vec<Lore>) {
    let book = v.get("data").and_then(|d| d.get("character_book")).or_else(|| v.get("character_book")).unwrap_or(v);
    let name = book.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
    // Kyma's own marks on each entry, by the uid play reads.
    let mut marks: Vec<(String, Value)> = Vec::new();
    let raw: Vec<(String, &Value)> = match book.get("entries").or_else(|| book.get("worldinfo")) {
        Some(Value::Object(m)) => m.iter().map(|(k, e)| (k.clone(), e)).collect(),
        Some(Value::Array(a)) => a.iter().enumerate().map(|(i, e)| (i.to_string(), e)).collect(),
        _ => vec![],
    };
    for (i, e) in raw {
        if let Some(k) = e.pointer("/extensions/kyma") {
            let uid = e.get("id").or_else(|| e.get("uid")).map(|u| u.to_string().trim_matches('"').to_string()).filter(|u| !u.is_empty() && u != "null").unwrap_or(i);
            marks.push((uid, k.clone()));
        }
    }
    let out = crate::lore::read_book(v, "", "")
        .entries
        .into_iter()
        .filter_map(|e| {
            let kyma = marks.iter().find(|(u, _)| *u == e.uid).map(|(_, k)| k);
            if kyma.is_some_and(|k| k["center"] == true) {
                return None;
            }
            let from = kyma.and_then(|k| k.get("entry"));
            Some(Lore {
                uid: e.uid,
                title: e.title,
                keys: e.keys,
                secondary: e.secondary,
                selective: e.selective,
                constant: e.constant,
                text: e.text,
                kind: from.and_then(|f| f["kind"].as_str()).filter(|k| ENTRY_KINDS.contains(k)).map(Into::into),
                layer: from.and_then(|f| f["layer"].as_str()).filter(|l| LAYERS.contains(l)).map(Into::into),
            })
        })
        .collect();
    (name, out)
}

/// Pull a lorebook into a world (W3): each entry waits as a re-rooted entry
/// naming the book, off the axis unless the book says where (a Kyma export),
/// so Kyma can place it. An entry already pulled in is passed over.
pub fn import_lorebook(conn: &Connection, world_id: &str, book: &Value, file: &str) -> Result<(World, usize), String> {
    let (name, lore) = read_lorebook(book);
    if lore.is_empty() {
        return Err("That file has no lore entries Kyma can read.".into());
    }
    let name = book_name(name, file);
    let w = get(conn, world_id)?;
    let entries: Vec<Entry> = lore
        .into_iter()
        .map(|l| Entry {
            kind: l.kind.unwrap_or_else(|| "theme".into()),
            title: l.title,
            text: l.text,
            layer: l.layer,
            keys: l.keys,
            secondary: l.secondary,
            selective: l.selective,
            constant: l.constant,
            origin: "reroot".into(),
            source: Some(Source { kind: "lorebook".into(), id: format!("{file}#{}", l.uid), name: name.clone() }),
            ..Entry::default()
        })
        .filter(|e| !w.entries.iter().any(|o| o.source.is_some() && o.source == e.source))
        .collect();
    let n = entries.len();
    Ok((propose(conn, world_id, entries, vec![])?, n))
}

fn layer_word(l: &str) -> &'static str {
    match l {
        "above" => "Above",
        "below" => "Below",
        _ => "Here",
    }
}

/// SillyTavern world info for a world: the center as an always-on entry, then
/// one entry per accepted entry, keyed by its title.
pub fn lorebook(conn: &Connection, id: &str) -> Result<Value, String> {
    let w = get(conn, id)?;
    if w.center.trim().is_empty() {
        return Err("Name the center first: everything in the world is read against it.".into());
    }
    let spoke_name = |sid: &Option<String>| sid.as_ref().and_then(|s| w.spokes.iter().find(|x| &x.id == s)).map(|s| s.name.clone()).filter(|n| !n.is_empty());
    let mut entries = Map::new();
    let mut push = |uid: usize, keys: Vec<String>, secondary: Vec<String>, comment: String, content: String, constant: bool, extra: Value| {
        entries.insert(
            uid.to_string(),
            json!({
                "uid": uid, "key": keys, "keysecondary": secondary, "comment": comment, "content": content,
                "constant": constant, "selective": true, "selectiveLogic": 0, "order": 100, "position": 0,
                "disable": false, "excludeRecursion": false, "probability": 100, "useProbability": true,
                "depth": 4, "group": "", "extensions": {"kyma": extra},
            }),
        );
    };
    let name = if w.name.is_empty() { "This world".to_string() } else { w.name.clone() };
    push(0, vec![name.clone()], vec![], format!("{name}: the center"), format!("At the center of {name}: {}", w.center.trim()), true, json!({"world": w.id, "center": true}));
    for (i, e) in w.entries.iter().filter(|e| !e.pending).enumerate() {
        let uid = i + 1;
        let title = if e.title.is_empty() { e.text.split_whitespace().take(6).collect::<Vec<_>>().join(" ") } else { e.title.clone() };
        let mut lines = vec![format!("{title} ({})", e.kind)];
        let mut place = Vec::new();
        if let Some(l) = &e.layer {
            place.push(layer_word(l).to_string());
        }
        if let Some(s) = spoke_name(&e.spoke) {
            place.push(format!("on the {s} spoke"));
        }
        if !place.is_empty() {
            lines.push(format!("Where in the world: {}", place.join(", ")));
        }
        if !e.text.trim().is_empty() {
            lines.push(e.text.trim().to_string());
        }
        let mut keys = vec![title.clone()];
        keys.extend(e.keys.iter().filter(|k| !k.eq_ignore_ascii_case(&title)).cloned());
        push(uid, keys, e.secondary.clone(), title, lines.join("\n"), e.constant, json!({"world": w.id, "entry": e}));
    }
    Ok(json!({ "name": name, "entries": entries }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    fn entry(kind: &str, title: &str, layer: Option<&str>) -> Entry {
        Entry { kind: kind.into(), title: title.into(), layer: layer.map(Into::into), origin: "desk".into(), ..Entry::default() }
    }

    #[test]
    fn every_world_shows_the_frame_slots_and_a_shelf_keeps_holding() {
        let conn = db();
        let w = new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        let v = view(&conn, &w.id).unwrap();
        let labels: Vec<&str> = v.slots.iter().map(|s| s.slot.label.as_str()).collect();
        assert_eq!(labels, ["Where it starts", "Who lives here", "What rules over it", "What's buried", "An opposing force", "A rule"]);
        assert!(v.slots.iter().all(|s| s.entries.is_empty() && !s.slot.dismissed && !s.custom));
        // Two lines on one shelf: it takes many and nothing about it changes (D-276).
        write_in_slot(&conn, &w.id, "frame:live", "Maud", "Keeps the ferry.").unwrap();
        write_in_slot(&conn, &w.id, "frame:live", "Bram", "Her brother.").unwrap();
        let v = view(&conn, &w.id).unwrap();
        let live = v.slots.iter().find(|s| s.slot.id == "frame:live").unwrap();
        assert_eq!(live.entries.len(), 2);
        assert_eq!(v.world.entries.iter().map(|e| (e.layer.as_deref(), e.pending)).collect::<Vec<_>>(), [(Some("here"), false), (Some("here"), false)]);
        // A wheel slot puts the line on the wheel, off the axis; the center slot likewise.
        write_in_slot(&conn, &w.id, "frame:against", "The Tide Court", "Wants the sun kept down.").unwrap();
        let w = get(&conn, &w.id).unwrap();
        assert_eq!(w.entries.last().unwrap().layer, None);
        assert!(write_in_slot(&conn, &w.id, "no-such-slot", "x", "y").is_err());
    }

    #[test]
    fn slot_changes_and_the_authors_own_slots_stay_out_of_a_version() {
        let conn = db();
        let mut w = new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        w.entries.push(entry("place", "The ferry", Some("here")));
        let w = save(&conn, w).unwrap();
        let before = hash(&content(&w));
        let mut w = get(&conn, &w.id).unwrap();
        w.slots = vec![
            Slot { id: "frame:start".into(), label: "The landing".into(), place: "above".into(), dismissed: false, ..Slot::default() },
            Slot { id: "frame:rule".into(), dismissed: true, ..Slot::default() },
            Slot { id: "mine".into(), label: "The ferryman's rival".into(), place: "here".into(), ..Slot::default() },
            Slot { id: "junk".into(), label: "  ".into(), place: "here".into(), ..Slot::default() },
            Slot { id: "also-junk".into(), label: "Nowhere".into(), place: "sideways".into(), ..Slot::default() },
        ];
        w.entries[0].slot = Some("mine".into());
        let w = save(&conn, w).unwrap();
        let v = view(&conn, &w.id).unwrap();
        let by = |id: &str| v.slots.iter().find(|s| s.slot.id == id).unwrap();
        assert_eq!(by("frame:start").slot.label, "The landing");
        assert_eq!(by("frame:start").slot.place, "here", "a frame slot keeps its place; only its name is the author's");
        assert!(by("frame:rule").slot.dismissed);
        assert!(by("mine").custom && by("mine").entries.len() == 1);
        assert_eq!(v.slots.len(), 7, "the frame, plus one slot of their own; the nameless and the misplaced are dropped");
        assert_eq!(hash(&content(&w)), before, "slots are scaffolding: no new version, no change to the hash");
        // Dropping a slot lets go of its entries rather than losing them.
        let mut w = get(&conn, &w.id).unwrap();
        w.slots.retain(|s| s.id != "mine");
        let w = save(&conn, w).unwrap();
        assert_eq!(w.entries[0].slot, None);
        assert_eq!(w.entries.len(), 1);
    }

    #[test]
    fn a_world_starts_from_its_center_and_keeps_only_what_it_can_hold() {
        let conn = db();
        let w = new_world(&conn, "Saltmarsh", "The sun drowned, and the sea kept it.").unwrap();
        assert_eq!(w.step, "above", "with a center the interview moves on to the axis");
        assert_eq!(w.provenance["center"], "desk");
        assert_eq!(new_world(&conn, "", "").unwrap().step, "seed");
        let mut edit = w.clone();
        edit.spokes = vec![Spoke { id: "tide".into(), name: "Tide".into(), ..Spoke::default() }, Spoke { id: "flame".into(), name: "Flame".into(), ..Spoke::default() }];
        edit.spokes[0].ties = vec![
            SpokeTie { how: "overcomes".into(), to: "flame".into() },
            SpokeTie { how: "overcomes".into(), to: "flame".into() },
            SpokeTie { how: "devours".into(), to: "flame".into() },
            SpokeTie { how: "generates".into(), to: "tide".into() },
            SpokeTie { how: "generates".into(), to: "gone".into() },
        ];
        let mut odd = entry("deity", "The drowned sun", Some("sky"));
        odd.spoke = Some("gone".into());
        edit.entries = vec![odd, entry("faction", "", None)];
        let w = save(&conn, edit).unwrap();
        assert_eq!(w.spokes[0].ties, vec![SpokeTie { how: "overcomes".into(), to: "flame".into() }]);
        assert_eq!(w.entries.len(), 1, "an empty entry is dropped");
        let e = &w.entries[0];
        assert_eq!((e.kind.as_str(), e.layer.as_deref(), e.spoke.as_deref()), ("theme", None, None));
        assert_eq!(list(&conn).unwrap().len(), 2);
    }

    #[test]
    fn pending_entries_wait_outside_the_version_until_accepted() {
        let conn = db();
        let w = new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        let v1 = snapshot(&conn, &w.id).unwrap().unwrap();
        let mut p = entry("item", "Sapphire Rod", Some("here"));
        p.pending = true;
        p.origin = "reroot".into();
        p.source = Some(Source { kind: "item".into(), id: "rod".into(), name: "Sapphire Rod".into() });
        let w = add_entry(&conn, &w.id, p).unwrap();
        assert!(snapshot(&conn, &w.id).unwrap().is_none(), "a pending entry isn't content yet");
        let id = w.entries[0].id.clone();
        resolve(&conn, &w.id, &id, true).unwrap();
        let v2 = snapshot(&conn, &w.id).unwrap().unwrap();
        assert_eq!(v2.parent_hash.as_deref(), Some(v1.hash.as_str()));
        assert_eq!(v2.note, "");
        let mut q = entry("tension", "Who lit the first fire", Some("below"));
        q.pending = true;
        let w = add_entry(&conn, &w.id, q).unwrap();
        let qid = w.entries.iter().find(|e| e.pending).unwrap().id.clone();
        let w = resolve(&conn, &w.id, &qid, false).unwrap();
        assert_eq!(w.entries.len(), 1, "a rejected entry is gone");
    }

    #[test]
    fn a_new_center_is_a_new_version_of_the_same_world() {
        let conn = db();
        let w = new_world(&conn, "Saltmarsh", "").unwrap();
        let v1 = snapshot(&conn, &w.id).unwrap().unwrap();
        let mut edit = get(&conn, &w.id).unwrap();
        edit.center = "The sun drowned, and the sea kept it.".into();
        save(&conn, edit).unwrap();
        let v2 = snapshot(&conn, &w.id).unwrap().unwrap();
        assert_eq!(v2.note, "center named");
        let mut edit = get(&conn, &w.id).unwrap();
        edit.center = "A city built on the bones of a dead god.".into();
        let w = save(&conn, edit).unwrap();
        let v3 = snapshot(&conn, &w.id).unwrap().unwrap();
        assert_eq!(v3.note, "center changed (was: The sun drowned, and the sea kept it.)");
        assert_eq!(v3.parent_hash.as_deref(), Some(v2.hash.as_str()));
        assert_eq!(versions(&conn, &w.id).unwrap().len(), 3);
        assert_eq!(v1.seq, 1);
        assert_eq!(list(&conn).unwrap().len(), 1, "still one world");
    }

    #[test]
    fn the_lorebook_holds_the_center_and_the_accepted_entries() {
        let conn = db();
        let w = new_world(&conn, "Saltmarsh", "").unwrap();
        assert!(lorebook(&conn, &w.id).is_err(), "no center, no world info");
        let mut edit = get(&conn, &w.id).unwrap();
        edit.center = "The sun drowned.".into();
        edit.spokes = vec![Spoke { id: "tide".into(), name: "Tide".into(), ..Spoke::default() }];
        let mut priests = entry("faction", "The tide-priests", Some("here"));
        priests.text = "Keep the hours of the drowned sun.".into();
        priests.spoke = Some("tide".into());
        let mut waiting = entry("person", "Maud", Some("here"));
        waiting.pending = true;
        edit.entries = vec![priests, waiting];
        save(&conn, edit).unwrap();
        let book = lorebook(&conn, &w.id).unwrap();
        let e = book["entries"].as_object().unwrap();
        assert_eq!(e.len(), 2, "the pending entry stays out");
        assert_eq!(e["0"]["constant"], true);
        assert!(e["0"]["content"].as_str().unwrap().contains("The sun drowned."));
        let p = e["1"]["content"].as_str().unwrap();
        assert!(p.contains("Where in the world: Here, on the Tide spoke") && p.contains("Keep the hours"), "{p}");
    }

    fn session(conn: &Connection, book: Option<serde_json::Value>) -> (String, String) {
        let mut data = json!({"name": "Maud", "description": "A ferrywoman."});
        if let Some(b) = book {
            data["character_book"] = b;
        }
        let card = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": data}).to_string();
        let parsed = crate::library::parse_card(card.clone(), "json", "maud.json".into(), card.into_bytes(), None).unwrap();
        let maud = crate::library::import_parsed(conn, vec![parsed], None).unwrap().added[0].id.clone();
        (crate::chat::create_session(conn, std::slice::from_ref(&maud), None, "Kit").unwrap().id, maud)
    }

    #[test]
    fn a_story_continues_as_a_world_and_a_bound_story_reads_and_feeds_its_world() {
        let conn = db();
        let (sid, _) = session(&conn, None);
        let ferry = crate::canon::add(&conn, &sid, "The ferry", "thing", "Crosses only at low tide.", "accepted", "npc", None, None).unwrap();
        crate::canon::add(&conn, &sid, "Maud's debt", "event", "She owes the drowned.", "suggested", "npc", None, None).unwrap();
        let w = from_story(&conn, &sid).unwrap();
        assert_eq!(w.from.as_ref().map(|f| f.kind.as_str()), Some("story"));
        assert_eq!(w.step, "seed", "no center yet: opening B proposes one");
        assert_eq!(w.entries.len(), 1, "only accepted canon comes across");
        assert!(w.entries[0].pending && w.entries[0].origin == "play" && w.entries[0].kind == "item");

        assert!(bind(&conn, &sid, Some(&w.id)).is_err(), "no center, nothing to play in");
        let mut edit = get(&conn, &w.id).unwrap();
        edit.center = "The tide owns the dead.".into();
        save(&conn, edit).unwrap();
        let b = bind(&conn, &sid, Some(&w.id)).unwrap().unwrap();
        assert_eq!((b.version_seq, b.sealed, b.newer), (1, false, false));
        let text = lane(&conn, &sid);
        assert!(text.contains("At its center: The tide owns the dead."));
        assert!(!text.contains("The ferry"), "a waiting entry isn't the world yet");
        assert!(crate::lore::bound_world_book(&conn, &sid).is_none(), "nor in its book");

        let (_, n) = send_canon(&conn, &sid).unwrap();
        assert_eq!(n, 0, "the ferry already waits in the world");
        crate::canon::add(&conn, &sid, "The bell", "thing", "Rings when the tide turns.", "accepted", "npc", None, None).unwrap();
        let (w2, n) = send_canon(&conn, &sid).unwrap();
        assert_eq!(n, 1);
        assert_eq!(send_canon(&conn, &sid).unwrap().1, 0, "sent once");
        assert!(crate::canon::facts(&conn, &sid).unwrap().iter().any(|f| f.subject == "The bell" && f.scope == "world"));
        let _ = ferry;
        for e in w2.entries.iter().filter(|e| e.pending).map(|e| e.id.clone()).collect::<Vec<_>>() {
            resolve(&conn, &w.id, &e, true).unwrap();
        }
        snapshot(&conn, &w.id).unwrap();
        assert!(bound(&conn, &sid).unwrap().unwrap().newer, "the story still reads the version it was bound to");
        bind(&conn, &sid, Some(&w.id)).unwrap();
        let book = crate::lore::bound_world_book(&conn, &sid).unwrap();
        let bell = book.entries.iter().find(|e| e.title == "The bell").unwrap();
        assert_eq!((bell.text.as_str(), bell.constant), ("Rings when the tide turns.", true), "a small world is always on");
        assert!(bind(&conn, &sid, None).unwrap().is_none());
        assert_eq!(lane(&conn, &sid), "");
        assert!(crate::lore::bound_world_book(&conn, &sid).is_none());
    }

    #[test]
    fn a_big_world_brings_only_what_the_story_mentions() {
        let conn = db();
        let (sid, _) = session(&conn, None);
        let w = new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        let mut edit = get(&conn, &w.id).unwrap();
        for i in 0..12 {
            edit.entries.push(entry("place", &format!("Harbour{i}"), Some("here")));
        }
        edit.entries.push(entry("faction", "Bell priests", Some("here")));
        save(&conn, edit).unwrap();
        bind(&conn, &sid, Some(&w.id)).unwrap();
        let book = crate::lore::bound_world_book(&conn, &sid).unwrap();
        let pulled = crate::lore::activate(&[book], &["Kit asks the PRIESTS about the bells."], &[], &[], "kit", "", crate::lore::LANE_CHARS);
        let titles: Vec<&str> = pulled.iter().map(|(e, _)| e.title.as_str()).collect();
        assert_eq!(titles, ["Bell priests"], "a big world brings only what the story names");
    }

    #[test]
    fn a_newer_copy_of_a_lorebook_changes_its_world_in_place() {
        let conn = db();
        let w = new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        let v1 = json!({"name": "Marsh lore", "entries": {
            "0": {"uid": 0, "key": ["bell"], "keysecondary": ["tide"], "selective": true, "comment": "The bell", "content": "Rings the drowned hours."},
            "1": {"uid": 1, "key": ["reach"], "comment": "The Reach", "content": "A marsh as wide as grief.", "constant": true},
            "2": {"uid": 2, "key": ["vigil"], "comment": "The Vigil", "content": "Watchers."}}});
        import_lorebook(&conn, &w.id, &v1, "marsh.json").unwrap();
        for id in get(&conn, &w.id).unwrap().entries.iter().map(|e| e.id.clone()).collect::<Vec<_>>() {
            resolve(&conn, &w.id, &id, true).unwrap();
        }
        let bell_id = get(&conn, &w.id).unwrap().entries.iter().find(|e| e.title == "The bell").unwrap().id.clone();
        let reach = get(&conn, &w.id).unwrap().entries.into_iter().find(|e| e.title == "The Reach").unwrap();
        assert!(reach.constant, "ST's always-on comes in");
        snapshot(&conn, &w.id).unwrap();
        let body = version_body(&conn, &w.id, 1).unwrap();
        let bell = body["entries"].as_array().unwrap().iter().find(|e| e["title"] == "The bell").unwrap();
        assert_eq!((bell["keys"].clone(), bell["secondary"].clone(), bell["selective"].clone()), (json!(["bell"]), json!(["tide"]), json!(true)));
        assert_eq!(worlds_from_book(&conn, "Marsh lore").unwrap().len(), 1);
        // The newer copy: the bell rings differently, the Vigil is gone, the ferry is new. Renamed file, same book.
        let v2 = json!({"name": "Marsh lore", "entries": {
            "0": {"uid": 0, "key": ["bell"], "keysecondary": ["tide"], "selective": true, "comment": "The bell", "content": "Rings only for the dead."},
            "1": {"uid": 1, "key": ["reach"], "comment": "The Reach", "content": "A marsh as wide as grief.", "constant": true},
            "3": {"uid": 3, "key": ["ferry"], "comment": "The ferry", "content": "Low tide only."}}});
        let d = book_diff(&conn, &w.id, &v2, "marsh-2.json").unwrap();
        assert_eq!((d.new.clone(), d.changed.clone(), d.removed.clone(), d.same), (vec!["The ferry".to_string()], vec!["The bell".to_string()], vec!["The Vigil".to_string()], 1));
        crate::lore::set_sort(&conn, crate::lore::Own::World(&w.id), &bell_id, &crate::lore::Sort { kind: "lore".into(), known_to: vec!["clergy".into()], held: false, state: "accepted".into(), by: "you".into(), why: String::new() }).unwrap();
        let (w2, _) = apply_book(&conn, &w.id, &v2, "marsh-2.json").unwrap();
        let bell = w2.entries.iter().find(|e| e.title == "The bell").unwrap();
        assert_eq!((bell.id.as_str(), bell.text.as_str(), bell.pending), (bell_id.as_str(), "Rings only for the dead.", false), "changed in place");
        assert!(w2.entries.iter().all(|e| e.title != "The Vigil"));
        assert!(w2.entries.iter().find(|e| e.title == "The ferry").unwrap().pending, "a new entry waits to be placed");
        assert_eq!(versions(&conn, &w.id).unwrap().len(), 2, "taking the copy cuts a version");
        let book = crate::lore::book(&conn, crate::lore::Own::World(&w.id)).unwrap();
        assert_eq!(book.iter().find(|e| e.uid == bell_id).unwrap().known_to, vec!["clergy"], "its sort stays with it");
        assert_eq!(book_diff(&conn, &w.id, &v2, "marsh-2.json").unwrap().changed.len(), 0);
    }

    #[test]
    fn lorebooks_of_every_shape_come_in_as_waiting_entries_once() {
        let conn = db();
        let w = new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        let st = json!({"entries": {"0": {"uid": 0, "key": ["bell", "bells"], "comment": "", "content": "The bells ring the drowned hours."},
            "1": {"uid": 1, "key": [], "comment": "The Reach", "content": "A marsh as wide as grief."}, "2": {"uid": 2, "content": ""}}});
        let (name, lore) = read_lorebook(&st);
        assert_eq!(name, "");
        assert_eq!(lore.iter().map(|l| l.title.as_str()).collect::<Vec<_>>(), ["bell", "The Reach"]);
        let card = json!({"data": {"character_book": {"name": "Maud's book", "entries": [{"id": 3, "name": "Ferry", "keys": ["ferry"], "content": "Low tide only."}]}}});
        assert_eq!(read_lorebook(&card).0, "Maud's book");
        let old = json!({"worldinfo": [{"key": "salt", "content": "Salt remembers."}]});
        assert_eq!(read_lorebook(&old).1[0].title, "salt");
        let (w2, n) = import_lorebook(&conn, &w.id, &st, "marsh.json").unwrap();
        assert_eq!(n, 2);
        let e = &w2.entries[0];
        assert!(e.pending && e.origin == "reroot" && e.layer.is_none());
        assert_eq!(e.source.as_ref().unwrap().name, "marsh");
        assert_eq!(import_lorebook(&conn, &w.id, &st, "marsh.json").unwrap().1, 0, "once is enough");
        assert!(import_lorebook(&conn, &w.id, &json!({"entries": {}}), "x.json").is_err());

        // A Kyma export comes back with its kinds and layers, without its center.
        for id in w2.entries.iter().map(|e| e.id.clone()).collect::<Vec<_>>() {
            resolve(&conn, &w.id, &id, true).unwrap();
        }
        let mut edit = get(&conn, &w.id).unwrap();
        edit.entries[1].kind = "place".into();
        edit.entries[1].layer = Some("below".into());
        save(&conn, edit).unwrap();
        let export = lorebook(&conn, &w.id).unwrap();
        let other = new_world(&conn, "Copy", "").unwrap();
        let (c, n) = import_lorebook(&conn, &other.id, &export, "Saltmarsh.json").unwrap();
        assert_eq!(n, 2, "the center isn't an entry");
        let reach = c.entries.iter().find(|e| e.title == "The Reach").unwrap();
        assert_eq!((reach.kind.as_str(), reach.layer.as_deref()), ("place", Some("below")));
    }


    #[test]
    fn lorebook_keys_round_trip_through_export_and_import() {
        let conn = db();
        let w = new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        let st = json!({"entries": {"0": {"uid": 0, "key": ["bell", "bells"], "comment": "", "content": "The bells ring the drowned hours."}}});
        let (w, n) = import_lorebook(&conn, &w.id, &st, "marsh.json").unwrap();
        assert_eq!(n, 1);
        let bell = w.entries.iter().find(|e| e.title == "bell").unwrap();
        assert_eq!(bell.keys, vec!["bell", "bells"], "the keys land on the entry");
        for id in w.entries.iter().filter(|e| e.pending).map(|e| e.id.clone()).collect::<Vec<_>>() {
            resolve(&conn, &w.id, &id, true).unwrap();
        }
        // The Kyma export keys each entry by its title and keeps the book's keys with it.
        let export = lorebook(&conn, &w.id).unwrap();
        let e = export["entries"].as_object().unwrap().values().find(|e| e["comment"] == "bell").unwrap();
        assert_eq!(e["key"].as_array().unwrap().iter().map(|v| v.as_str().unwrap_or("")).collect::<Vec<_>>(), vec!["bell", "bells"]);
        // Parsing the export back gives the same keys to the entry.
        let other = new_world(&conn, "Copy", "The tide owns it.").unwrap();
        let (c, n) = import_lorebook(&conn, &other.id, &export, "Saltmarsh.json").unwrap();
        assert_eq!(n, 1, "the center isn't an entry");
        assert_eq!(c.entries[0].keys, vec!["bell", "bells"]);
        assert_eq!(c.entries[0].title, "bell");
    }}
