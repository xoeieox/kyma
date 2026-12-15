//! Items and settings (D-059): small authored things, made With Kyma or By
//! hand, kept beside characters and scenes.
//!
//! - A thing is a kind (`item` or `setting`) and a map of fields. Which fields
//!   a kind has is fixed here (`fields_of`); unknown keys are dropped on save.
//! - Each field remembers who last wrote it: `desk` (by hand) or `assisted`
//!   (accepted from Kyma), the origins the Seams handoff names.
//! - The editor saves as you go. A version is cut when you leave a thing or
//!   export it, and only when the content changed: each version
//!   has a content hash and its parent's hash, so lineage can be sent to Seams
//!   later without guessing (`requests/2026-10-14-kyma-to-seams-create-flow-lineage-handoff.md`).
//! - Export writes SillyTavern world info: one lorebook entry per thing,
//!   keyed by its name. GM-only fields never go in the entry's text.

use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

/// library.db v15.
pub const THINGS_SCHEMA_V15: &str = r#"
CREATE TABLE IF NOT EXISTS thing (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    body_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS thing_version (
    id TEXT PRIMARY KEY,
    thing_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    hash TEXT NOT NULL,
    parent_hash TEXT,
    origin TEXT NOT NULL,
    body_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS thing_version_by_thing ON thing_version(thing_id, seq);
CREATE TABLE IF NOT EXISTS thing_turn (
    id TEXT PRIMARY KEY,
    thing_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    proposals TEXT NOT NULL DEFAULT '[]',
    next TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS thing_turn_by_thing ON thing_turn(thing_id, seq);
"#;

pub const KINDS: &[&str] = &["item", "setting"];

/// One field of a kind.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct FieldDef {
    pub key: &'static str,
    pub label: &'static str,
    /// What Kyma is told the field is for.
    pub hint: &'static str,
    pub list: bool,
    /// Never sent to a model in play, never in an exported entry's text.
    pub gm_only: bool,
}

const fn f(key: &'static str, label: &'static str, hint: &'static str) -> FieldDef {
    FieldDef { key, label, hint, list: false, gm_only: false }
}

const ITEM: &[FieldDef] = &[
    f("name", "Name", "what people call it"),
    f("description", "Description", "what it looks like, sounds like, how it feels in the hand"),
    f("does", "What it does", "what it can do, its cost or catch, how it's used"),
    f("history", "History", "where it came from, who made it, who has carried it"),
    f("whereabouts", "Where it is, or who holds it", "where it can be found now, or whose it is"),
    FieldDef { key: "tags", label: "Tags", hint: "short tags", list: true, gm_only: false },
];

const SETTING: &[FieldDef] = &[
    f("name", "Name", "what the place is called"),
    f("sight", "What you see", "the place as someone arriving takes it in: light, sound, smell, size"),
    f("mood", "Mood", "a few words for how it feels"),
    f("features", "Notable features and exits", "what's here to use or notice, and the ways in and out"),
    f("regulars", "Who's usually here", "the people (or creatures) found here, and what they're doing"),
    FieldDef { key: "secrets", label: "Secrets", hint: "what the place hides; GM only, never shown to players", list: false, gm_only: true },
    FieldDef { key: "tags", label: "Tags", hint: "short tags", list: true, gm_only: false },
    f("arrival", "Arrival line", "the first thing said when someone walks in, in the voice of the story"),
];

pub fn fields_of(kind: &str) -> &'static [FieldDef] {
    match kind {
        "setting" => SETTING,
        _ => ITEM,
    }
}

pub fn field(kind: &str, key: &str) -> Option<FieldDef> {
    fields_of(kind).iter().find(|d| d.key == key).copied()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Thing {
    pub id: String,
    pub kind: String,
    /// Field key → string (or list of strings, for list fields).
    #[serde(default)]
    pub fields: BTreeMap<String, Value>,
    /// Field key → who last wrote it: `desk` or `assisted`.
    #[serde(default)]
    pub provenance: BTreeMap<String, String>,
    /// `open` until the author saves it, then `saved`, as a draft is. Things
    /// written before the field existed were saved, so they read `saved`.
    #[serde(default = "saved")]
    pub status: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

impl Thing {
    pub fn text(&self, key: &str) -> String {
        match self.fields.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
            _ => String::new(),
        }
    }
    pub fn name(&self) -> String {
        self.text("name").trim().to_string()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ThingSummary {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub blurb: String,
    pub status: String,
    pub versions: usize,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct VersionInfo {
    pub seq: i64,
    pub hash: String,
    pub parent_hash: Option<String>,
    pub origin: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThingView {
    pub thing: Thing,
    pub fields: Vec<FieldDef>,
    pub versions: Vec<VersionInfo>,
}

fn saved() -> String {
    "saved".into()
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// A value cleaned for its field, or None for empty.
pub fn clean(d: &FieldDef, v: &Value) -> Option<Value> {
    if d.list {
        let items: Vec<String> = match v {
            Value::Array(a) => a.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            Value::String(s) => s.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            _ => vec![],
        };
        let mut seen = Vec::new();
        for i in items {
            if !seen.contains(&i) {
                seen.push(i);
            }
        }
        (!seen.is_empty()).then(|| Value::from(seen))
    } else {
        v.as_str().map(|s| s.trim_end().to_string()).filter(|s| !s.trim().is_empty()).map(Value::from)
    }
}

/// Keep only this kind's fields, cleaned.
fn tidy(mut t: Thing) -> Result<Thing, String> {
    if !KINDS.contains(&t.kind.as_str()) {
        return Err(format!("Kyma doesn't make a \"{}\" yet.", t.kind));
    }
    let defs = fields_of(&t.kind);
    t.fields = t
        .fields
        .iter()
        .filter_map(|(k, v)| defs.iter().find(|d| d.key == k).and_then(|d| clean(d, v)).map(|v| (k.clone(), v)))
        .collect();
    t.provenance.retain(|k, o| t.fields.contains_key(k) && (o == "desk" || o == "assisted"));
    Ok(t)
}

pub fn new_thing(conn: &Connection, kind: &str, name: &str) -> Result<Thing, String> {
    let mut t = Thing { id: uuid::Uuid::new_v4().to_string(), kind: kind.into(), status: "open".into(), ..Thing::default() };
    if !name.trim().is_empty() {
        t.fields.insert("name".into(), Value::from(name.trim()));
        t.provenance.insert("name".into(), "desk".into());
    }
    write(conn, t)
}

fn write(conn: &Connection, t: Thing) -> Result<Thing, String> {
    let mut t = tidy(t)?;
    let at = now();
    if t.created_at.is_empty() {
        t.created_at = at.clone();
    }
    t.updated_at = at;
    let body = serde_json::to_string(&t).map_err(err)?;
    conn.execute(
        "INSERT INTO thing (id, kind, name, body_json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET name = ?3, body_json = ?4, updated_at = ?6",
        params![t.id, t.kind, t.name(), body, t.created_at, t.updated_at],
    )
    .map_err(err)?;
    Ok(t)
}

/// Save what the form holds. Fields that changed are marked `desk`, and the
/// thing is `saved` from now on.
pub fn save(conn: &Connection, t: Thing) -> Result<Thing, String> {
    let t = tidy(t)?;
    let old = get(conn, &t.id).ok();
    let mut t = t;
    t.status = saved();
    if let Some(old) = &old {
        t.kind = old.kind.clone();
        t.created_at = old.created_at.clone();
        t.provenance = old.provenance.clone();
        for (k, v) in &t.fields {
            if old.fields.get(k) != Some(v) {
                t.provenance.insert(k.clone(), "desk".into());
            }
        }
    } else {
        for k in t.fields.keys() {
            t.provenance.entry(k.clone()).or_insert_with(|| "desk".into());
        }
    }
    write(conn, t)
}

/// Set one field as Kyma suggested it (accepted by the author).
pub fn set_assisted(conn: &Connection, id: &str, key: &str, value: Value) -> Result<Thing, String> {
    let mut t = get(conn, id)?;
    let d = field(&t.kind, key).ok_or("That field isn't on this kind.")?;
    match clean(&d, &value) {
        Some(v) => {
            t.fields.insert(key.into(), v);
            t.provenance.insert(key.into(), "assisted".into());
        }
        None => {
            t.fields.remove(key);
        }
    }
    write(conn, t)
}

pub fn get(conn: &Connection, id: &str) -> Result<Thing, String> {
    let body: String = conn
        .query_row("SELECT body_json FROM thing WHERE id = ?1", params![id], |r| r.get(0))
        .optional()
        .map_err(err)?
        .ok_or("That isn't here any more.")?;
    serde_json::from_str(&body).map_err(err)
}

pub fn versions(conn: &Connection, id: &str) -> Result<Vec<VersionInfo>, String> {
    let mut st = conn
        .prepare("SELECT seq, hash, parent_hash, origin, created_at FROM thing_version WHERE thing_id = ?1 ORDER BY seq")
        .map_err(err)?;
    let rows = st
        .query_map(params![id], |r| Ok(VersionInfo { seq: r.get(0)?, hash: r.get(1)?, parent_hash: r.get(2)?, origin: r.get(3)?, created_at: r.get(4)? }))
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn view(conn: &Connection, id: &str) -> Result<ThingView, String> {
    let thing = get(conn, id)?;
    Ok(ThingView { fields: fields_of(&thing.kind).to_vec(), versions: versions(conn, id)?, thing })
}

pub fn list(conn: &Connection, kind: Option<&str>) -> Result<Vec<ThingSummary>, String> {
    let mut st = conn
        .prepare(
            "SELECT t.body_json, (SELECT COUNT(*) FROM thing_version v WHERE v.thing_id = t.id)
             FROM thing t WHERE ?1 IS NULL OR t.kind = ?1 ORDER BY t.updated_at DESC",
        )
        .map_err(err)?;
    let rows = st.query_map(params![kind], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).map_err(err)?;
    let mut out = Vec::new();
    for row in rows {
        let (body, n) = row.map_err(err)?;
        let t: Thing = serde_json::from_str(&body).map_err(err)?;
        let first = if t.kind == "setting" { "sight" } else { "description" };
        let blurb: String = t.text(first).chars().take(120).collect();
        out.push(ThingSummary { id: t.id.clone(), kind: t.kind.clone(), name: t.name(), blurb, status: t.status.clone(), versions: n as usize, updated_at: t.updated_at.clone() });
    }
    Ok(out)
}

pub fn delete(conn: &Connection, id: &str) -> Result<(), String> {
    for sql in ["DELETE FROM thing_turn WHERE thing_id = ?1", "DELETE FROM thing_version WHERE thing_id = ?1", "DELETE FROM thing WHERE id = ?1"] {
        conn.execute(sql, params![id]).map_err(err)?;
    }
    Ok(())
}

/// The content a version is made of: kind and fields, nothing about when or who.
fn content(t: &Thing) -> Value {
    json!({"kind": t.kind, "fields": t.fields})
}

fn hash(v: &Value) -> String {
    Sha256::digest(serde_json::to_string(v).unwrap_or_default().as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Cut a version if the content changed since the last one. A version is
/// `assisted` when any field that changed was last written by Kyma.
pub fn snapshot(conn: &Connection, id: &str) -> Result<Option<VersionInfo>, String> {
    let t = get(conn, id)?;
    if t.fields.is_empty() {
        return Ok(None);
    }
    let c = content(&t);
    let h = hash(&c);
    let last: Option<(i64, String, String)> = conn
        .query_row("SELECT seq, hash, body_json FROM thing_version WHERE thing_id = ?1 ORDER BY seq DESC LIMIT 1", params![id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()
        .map_err(err)?;
    if last.as_ref().is_some_and(|(_, lh, _)| *lh == h) {
        return Ok(None);
    }
    let before: BTreeMap<String, Value> = last
        .as_ref()
        .and_then(|(_, _, b)| serde_json::from_str::<Value>(b).ok())
        .and_then(|v| serde_json::from_value(v["fields"].clone()).ok())
        .unwrap_or_default();
    let changed = t.fields.iter().filter(|(k, v)| before.get(*k) != Some(*v)).map(|(k, _)| k);
    let origin = if changed.clone().any(|k| t.provenance.get(k).map(String::as_str) == Some("assisted")) { "assisted" } else { "desk" };
    let v = VersionInfo {
        seq: last.as_ref().map(|(s, _, _)| s + 1).unwrap_or(1),
        hash: h,
        parent_hash: last.map(|(_, lh, _)| lh),
        origin: origin.into(),
        created_at: now(),
    };
    conn.execute(
        "INSERT INTO thing_version (id, thing_id, seq, hash, parent_hash, origin, body_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![uuid::Uuid::new_v4().to_string(), id, v.seq, v.hash, v.parent_hash, v.origin, serde_json::to_string(&c).map_err(err)?, v.created_at],
    )
    .map_err(err)?;
    Ok(Some(v))
}

/// The text of a lorebook entry: every filled field but the name and GM-only ones.
pub fn entry_text(t: &Thing) -> String {
    let mut lines = vec![format!("{} ({})", t.name(), t.kind)];
    for d in fields_of(&t.kind) {
        if d.key == "name" || d.gm_only {
            continue;
        }
        let x = t.text(d.key);
        if !x.trim().is_empty() {
            lines.push(format!("{}: {}", d.label, x.trim()));
        }
    }
    lines.join("\n")
}

/// SillyTavern world info holding these things, one entry each.
pub fn lorebook(conn: &Connection, ids: &[String]) -> Result<Value, String> {
    let mut entries = Map::new();
    for (uid, id) in ids.iter().enumerate() {
        let t = get(conn, id)?;
        let name = t.name();
        if name.is_empty() {
            return Err("Give it a name first: the name is what calls the entry up in play.".into());
        }
        entries.insert(
            uid.to_string(),
            json!({
                "uid": uid,
                "key": [name],
                "keysecondary": [],
                "comment": name,
                "content": entry_text(&t),
                "constant": false,
                "selective": true,
                "selectiveLogic": 0,
                "order": 100,
                "position": 0,
                "disable": false,
                "excludeRecursion": false,
                "probability": 100,
                "useProbability": true,
                "depth": 4,
                "group": "",
                "extensions": {"kyma": {"kind": t.kind, "fields": t.fields, "provenance": t.provenance}},
            }),
        );
    }
    Ok(json!({ "entries": entries }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    #[test]
    fn save_keeps_the_kinds_fields_and_marks_who_wrote_them() {
        let conn = db();
        let t = new_thing(&conn, "setting", "The Tide Chapel").unwrap();
        let mut edit = t.clone();
        edit.fields.insert("mood".into(), json!("hushed, salt-damp"));
        edit.fields.insert("does".into(), json!("not a setting field"));
        edit.fields.insert("tags".into(), json!("coast, shrine, coast"));
        let t = save(&conn, edit).unwrap();
        assert!(!t.fields.contains_key("does"));
        assert_eq!(t.fields["tags"], json!(["coast", "shrine"]));
        assert_eq!(t.provenance["mood"], "desk");
        let t = set_assisted(&conn, &t.id, "secrets", json!("The bell is rung from below.")).unwrap();
        assert_eq!(t.provenance["secrets"], "assisted");
        assert!(set_assisted(&conn, &t.id, "does", json!("x")).is_err());
    }

    #[test]
    fn a_thing_is_open_until_saved() {
        let conn = db();
        let t = new_thing(&conn, "item", "Salt Lantern").unwrap();
        assert_eq!(t.status, "open");
        assert_eq!(list(&conn, Some("item")).unwrap()[0].status, "open");
        let t = set_assisted(&conn, &t.id, "does", json!("Burns without oil.")).unwrap();
        assert_eq!(t.status, "open", "accepting a suggestion is not a save");
        let mut edit = t.clone();
        edit.fields.insert("tags".into(), json!(["light"]));
        let t = save(&conn, edit).unwrap();
        assert_eq!(t.status, "saved");
        let stored = get(&conn, &t.id).unwrap();
        assert!(serde_json::to_string(&stored).unwrap().contains("\"status\":\"saved\""));
        assert_eq!(list(&conn, Some("item")).unwrap()[0].status, "saved");
        assert_eq!(set_assisted(&conn, &t.id, "history", json!("Found in a wreck.")).unwrap().status, "saved", "a later suggestion keeps it saved");
        let old: Thing = serde_json::from_value(json!({"id": "x", "kind": "item", "fields": {"name": "Old Lamp"}})).unwrap();
        assert_eq!(old.status, "saved", "a thing written before status existed was saved");
    }

    #[test]
    fn versions_are_cut_only_on_change_and_name_their_origin() {
        let conn = db();
        let t = new_thing(&conn, "item", "Salt jar").unwrap();
        let v1 = snapshot(&conn, &t.id).unwrap().unwrap();
        assert_eq!((v1.seq, v1.origin.as_str(), v1.parent_hash.is_none()), (1, "desk", true));
        assert!(snapshot(&conn, &t.id).unwrap().is_none());
        set_assisted(&conn, &t.id, "does", json!("Keeps one memory from spoiling.")).unwrap();
        let v2 = snapshot(&conn, &t.id).unwrap().unwrap();
        assert_eq!((v2.seq, v2.origin.as_str()), (2, "assisted"));
        assert_eq!(v2.parent_hash.as_deref(), Some(v1.hash.as_str()));
        assert_eq!(list(&conn, Some("item")).unwrap()[0].versions, 2);
        assert!(list(&conn, Some("setting")).unwrap().is_empty());
    }

    #[test]
    fn lorebook_entries_leave_out_secrets() {
        let conn = db();
        let t = new_thing(&conn, "setting", "The Tide Chapel").unwrap();
        set_assisted(&conn, &t.id, "sight", json!("A chapel the sea comes into twice a day.")).unwrap();
        set_assisted(&conn, &t.id, "secrets", json!("The bell is rung from below.")).unwrap();
        let book = lorebook(&conn, &[t.id.clone()]).unwrap();
        let e = &book["entries"]["0"];
        assert_eq!(e["key"], json!(["The Tide Chapel"]));
        let text = e["content"].as_str().unwrap();
        assert!(text.contains("What you see: A chapel the sea"));
        assert!(!text.contains("bell"));
        let unnamed = new_thing(&conn, "item", "").unwrap();
        assert!(lorebook(&conn, &[unnamed.id]).is_err());
    }
}
