//! A world as a folder of markdown notes (WORLD-MARKDOWN-EXPORT-AND-IMPORT r1/r2).
//!
//! **The Kyma store stays the truth; the folder is a view of it.** Export writes
//! one note per accepted entry, with a stable `kyma_id` in its frontmatter, and
//! a baseline (`.kyma/export.json`: the world version it came from and each
//! note's hash). Import never reads "the new state": it compares the folder
//! with that baseline and with the world as it is now, and turns the
//! differences into proposals the author accepts one by one (grow-by-accept,
//! slice 2b):
//!
//! | in the folder | in Kyma now | proposal |
//! |---|---|---|
//! | edited | as exported | **Changed** |
//! | edited | also edited, differently | **Conflict** (Kyma's edit is kept unless the author takes the file's) |
//! | a note without a known id | | **New** |
//! | note gone | as exported | **Removed** (kept, set aside as pending; never deleted) |
//!
//! Foreign re-roots leave as a name and where they came from, never as text
//! (D-315), and are never read back. Zero model calls.
//!
//! Pure functions (`render`, `parse`, `diff`) work on values; `export`,
//! `plan` and `apply` add the folder and the database.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::world::{self, Entry, Source, VersionInfo, World};

pub const FORMAT: u32 = 1;
const MANIFEST_DIR: &str = ".kyma";
const MANIFEST_FILE: &str = "export.json";
const LINKS_OPEN: &str = "%% kyma:links %%";
const LINKS_CLOSE: &str = "%% /kyma:links %%";
const WORLD_NOTE: &str = "_World.md";

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn sha(s: &str) -> String {
    Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

// ── Values both sides compare ──

/// What an entry's note says, in the form both sides compare.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Fields {
    pub title: String,
    pub kind: String,
    pub layer: Option<String>,
    pub text: String,
    pub keys: Vec<String>,
    pub secondary: Vec<String>,
    pub selective: bool,
    pub constant: bool,
}

impl Fields {
    fn of(e: &Entry) -> Fields {
        Fields {
            title: e.title.trim().into(),
            kind: e.kind.clone(),
            layer: e.layer.clone(),
            text: norm(&e.text),
            keys: e.keys.clone(),
            secondary: e.secondary.clone(),
            selective: e.selective,
            constant: e.constant,
        }
    }

    /// Names of the fields that differ from `other`.
    fn differing(&self, other: &Fields) -> Vec<String> {
        let mut d = Vec::new();
        macro_rules! cmp {
            ($f:ident) => {
                if self.$f != other.$f {
                    d.push(stringify!($f).to_string());
                }
            };
        }
        cmp!(title);
        cmp!(kind);
        cmp!(layer);
        cmp!(text);
        cmp!(keys);
        cmp!(secondary);
        cmp!(selective);
        cmp!(constant);
        d
    }
}

/// Line endings and edge whitespace do not count as an edit.
fn norm(s: &str) -> String {
    s.replace("\r\n", "\n").trim().to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Note {
    pub path: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestNote {
    pub id: String,
    pub path: String,
    pub kind: String,
    pub sha256: String,
    /// A foreign re-root: exported as a name only, never read back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub foreign: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub world_id: String,
    pub name: String,
    pub version_seq: i64,
    pub version_hash: String,
    pub exported_at: String,
    /// Who the source of truth is: `kyma` (made here, the folder is a view) or `vault` (made from a folder).
    pub owner: String,
    pub notes: Vec<ManifestNote>,
}

// ── Render ──

fn folder_of(kind: &str) -> &'static str {
    match kind {
        "person" => "People",
        "place" => "Places",
        "item" => "Items",
        "creature" => "Creatures",
        "faction" => "Factions",
        _ => "Lore",
    }
}

fn kind_of_folder(f: &str) -> Option<&'static str> {
    match f.to_ascii_lowercase().as_str() {
        "people" | "person" | "characters" | "npcs" | "npc" | "cast" => Some("person"),
        "places" | "place" | "locations" | "location" | "settings" => Some("place"),
        "items" | "item" | "objects" | "artifacts" => Some("item"),
        "creatures" | "creature" | "monsters" | "monster" | "bestiary" => Some("creature"),
        "factions" | "faction" | "organizations" | "orders" | "guilds" => Some("faction"),
        "tensions" | "tension" => Some("tension"),
        "history" | "histories" | "events" | "timeline" => Some("history"),
        "themes" | "theme" | "lore" | "rules" => Some("theme"),
        _ => None,
    }
}

fn safe_name(title: &str) -> String {
    let s: String = title.chars().map(|c| if "/\\:*?\"<>|#^[]\n\r\t".contains(c) { ' ' } else { c }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_matches('.').trim().to_string();
    if s.is_empty() { "Untitled".into() } else { s.chars().take(80).collect() }
}

fn is_foreign(e: &Entry) -> bool {
    e.origin == "reroot" && e.source.as_ref().is_some_and(|s| !matches!(s.kind.as_str(), "lorebook" | "story" | "vault"))
}

fn yaml_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

fn yaml_list(v: &[String]) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "[]".into())
}

/// Entries whose title is named in this entry's text (case-insensitive).
fn mentions(text: &str, titles: &[(String, String)], me: &str) -> Vec<String> {
    let low = text.to_lowercase();
    let mut out: Vec<String> = Vec::new();
    for (id, t) in titles {
        if id != me && t.chars().count() >= 3 && low.contains(&t.to_lowercase()) && !out.contains(t) {
            out.push(t.clone());
        }
    }
    out
}

/// Render the world's accepted entries as notes, and the baseline that goes with them.
pub fn render(w: &World, version: &VersionInfo, exported_at: &str) -> (Vec<Note>, Manifest) {
    let spoke_name = |id: &Option<String>| id.as_ref().and_then(|s| w.spokes.iter().find(|x| &x.id == s)).map(|s| s.name.clone()).filter(|n| !n.is_empty());
    let accepted: Vec<&Entry> = w.entries.iter().filter(|e| !e.pending).collect();
    let titles: Vec<(String, String)> = accepted.iter().filter(|e| !e.title.trim().is_empty()).map(|e| (e.id.clone(), e.title.trim().to_string())).collect();
    let mut used: HashSet<String> = HashSet::new();
    used.insert(WORLD_NOTE.to_lowercase());
    let mut notes = Vec::new();
    let mut manifest_notes = Vec::new();
    let mut index: Vec<(String, String, String)> = Vec::new(); // (layer word, link target, kind)

    for e in &accepted {
        let title = if e.title.trim().is_empty() { e.text.split_whitespace().take(6).collect::<Vec<_>>().join(" ") } else { e.title.trim().to_string() };
        let folder = folder_of(&e.kind);
        let base = safe_name(&title);
        let mut stem = base.clone();
        let mut n = 2;
        while !used.insert(format!("{folder}/{stem}.md").to_lowercase()) {
            stem = format!("{base} ({n})");
            n += 1;
        }
        let path = format!("{folder}/{stem}.md");
        let foreign = is_foreign(e);
        let mut fm = vec![
            format!("kyma_id: {}", yaml_str(&e.id)),
            format!("kyma_kind: {}", yaml_str(&e.kind)),
            format!("kyma_world: {}", yaml_str(&format!("{}@{}", w.id, version.hash))),
            format!("title: {}", yaml_str(&title)),
        ];
        if let Some(l) = &e.layer {
            fm.push(format!("layer: {}", yaml_str(l)));
        }
        if let Some(s) = spoke_name(&e.spoke) {
            fm.push(format!("spoke: {}", yaml_str(&s)));
        }
        let body = if foreign {
            let s = e.source.as_ref().cloned().unwrap_or_default();
            fm.push("kyma_foreign: true".into());
            fm.push(format!("kyma_source: {}", yaml_str(&format!("{}:{}", s.kind, s.id))));
            format!("Re-rooted from {} ({}). Its text is not exported: another author's work leaves Kyma as a name only.", if s.name.is_empty() { "another asset" } else { &s.name }, s.kind)
        } else {
            if !e.keys.is_empty() {
                fm.push(format!("keys: {}", yaml_list(&e.keys)));
                fm.push(format!("aliases: {}", yaml_list(&e.keys)));
            }
            if !e.secondary.is_empty() {
                fm.push(format!("secondary: {}", yaml_list(&e.secondary)));
            }
            if e.selective {
                fm.push("selective: true".into());
            }
            if e.constant {
                fm.push("constant: true".into());
            }
            if let Some(d) = &e.diverges {
                fm.push(format!("diverges: {}", yaml_str(d)));
            }
            fm.push(format!("tags: [\"kyma/{}\"]", e.kind));
            let links = mentions(&e.text, &titles, &e.id);
            let mut b = norm(&e.text);
            if !links.is_empty() {
                let l: Vec<String> = links.iter().map(|t| format!("[[{}]]", safe_name(t))).collect();
                b.push_str(&format!("\n\n{LINKS_OPEN}\nSee also: {}\n{LINKS_CLOSE}", l.join(", ")));
            }
            b
        };
        let text = format!("---\n{}\n---\n{}\n", fm.join("\n"), body);
        index.push((e.layer.clone().unwrap_or_else(|| "wheel".into()), stem.clone(), e.kind.clone()));
        manifest_notes.push(ManifestNote { id: e.id.clone(), path: path.clone(), kind: e.kind.clone(), sha256: sha(&text), foreign });
        notes.push(Note { path, text });
    }

    // The world note: a map of the folder; read back only for its name and center.
    let mut wn = format!(
        "---\nkyma_id: {}\nkyma_kind: \"world\"\nkyma_version: {}\nkyma_owner: \"kyma\"\ntitle: {}\n---\n# {}\n\n",
        yaml_str(&w.id),
        yaml_str(&version.hash),
        yaml_str(&w.name),
        if w.name.is_empty() { "This world" } else { &w.name }
    );
    if !w.center.trim().is_empty() {
        wn.push_str(&format!("## Center\n\n{}\n\n", norm(&w.center)));
    }
    if w.spokes.iter().any(|s| !s.pending) {
        wn.push_str("## The wheel\n\n");
        for s in w.spokes.iter().filter(|s| !s.pending) {
            let ties: Vec<String> = s
                .ties
                .iter()
                .filter_map(|t| w.spokes.iter().find(|x| x.id == t.to).map(|x| format!("{} {}", t.how, x.name)))
                .collect();
            wn.push_str(&format!("- **{}**: {}{}\n", s.name, norm(&s.nature), if ties.is_empty() { String::new() } else { format!(" ({})", ties.join(", ")) }));
        }
        wn.push('\n');
    }
    for (title, layer) in [("Above", "above"), ("Here", "here"), ("Below", "below"), ("On the wheel only", "wheel")] {
        let rows: Vec<&(String, String, String)> = index.iter().filter(|(l, _, _)| l == layer).collect();
        if rows.is_empty() {
            continue;
        }
        wn.push_str(&format!("## {title}\n\n"));
        for (_, stem, kind) in rows {
            wn.push_str(&format!("- [[{stem}]] ({kind})\n"));
        }
        wn.push('\n');
    }
    wn.push_str("*This note is a map. Edit the notes it links to; changes here are not read back.*\n");
    notes.insert(0, Note { path: WORLD_NOTE.into(), text: wn });

    let manifest = Manifest {
        format: FORMAT,
        world_id: w.id.clone(),
        name: w.name.clone(),
        version_seq: version.seq,
        version_hash: version.hash.clone(),
        exported_at: exported_at.into(),
        owner: "kyma".into(),
        notes: manifest_notes,
    };
    (notes, manifest)
}

// ── Parse ──

/// A note read from a folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Parsed {
    pub path: String,
    pub kyma_id: Option<String>,
    pub foreign: bool,
    pub fields: Fields,
    pub spoke: Option<String>,
    pub raw_sha: String,
}

fn parse_scalar(v: &str) -> Value {
    let v = v.trim();
    if v.is_empty() {
        return Value::Null;
    }
    if let Ok(j) = serde_json::from_str::<Value>(v) {
        return j;
    }
    if v.starts_with('[') && v.ends_with(']') {
        let items: Vec<Value> = v[1..v.len() - 1]
            .split(',')
            .map(|s| s.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
            .filter(|s| !s.is_empty())
            .map(Value::String)
            .collect();
        return Value::Array(items);
    }
    Value::String(v.trim_matches(|c| c == '"' || c == '\'').to_string())
}

/// Frontmatter and body of a note. Frontmatter is read leniently (hand-written
/// notes use unquoted values and `- item` lists); a note without it is all body.
fn split_frontmatter(text: &str) -> (BTreeMap<String, Value>, String) {
    let t = text.replace("\r\n", "\n");
    let t = t.strip_prefix('\u{feff}').unwrap_or(&t).to_string();
    let mut fm = BTreeMap::new();
    let Some(rest) = t.strip_prefix("---\n") else { return (fm, t) };
    let Some(end) = rest.find("\n---") else { return (fm, t) };
    let head = &rest[..end];
    let after = &rest[end + 4..];
    let body = after.strip_prefix('\n').unwrap_or(after).to_string();
    let mut cur: Option<String> = None;
    for line in head.lines() {
        if let Some(item) = line.trim_start().strip_prefix("- ") {
            if let Some(k) = &cur {
                let e = fm.entry(k.clone()).or_insert_with(|| Value::Array(vec![]));
                if !e.is_array() {
                    *e = Value::Array(vec![]);
                }
                e.as_array_mut().unwrap().push(Value::String(item.trim().trim_matches(|c| c == '"' || c == '\'').to_string()));
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim().to_string();
            if k.is_empty() || k.contains(' ') {
                continue;
            }
            fm.insert(k.clone(), parse_scalar(v));
            cur = Some(k);
        }
    }
    (fm, body)
}

fn strip_links(body: &str) -> String {
    match (body.find(LINKS_OPEN), body.find(LINKS_CLOSE)) {
        (Some(a), Some(b)) if b > a => format!("{}{}", &body[..a], &body[b + LINKS_CLOSE.len()..]),
        _ => body.to_string(),
    }
}

fn strs(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
        _ => vec![],
    }
}

fn flag(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("yes"),
        _ => false,
    }
}

fn kind_from_tags(tags: &[String]) -> Option<&'static str> {
    tags.iter().find_map(|t| kind_of_folder(t.trim_start_matches('#').rsplit('/').next().unwrap_or("")))
}

/// Read one note. `path` is relative to the folder.
pub fn parse(path: &str, text: &str) -> Parsed {
    let (fm, body) = split_frontmatter(text);
    let stem = Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
    let title = fm.get("title").and_then(Value::as_str).map(str::to_string).filter(|t| !t.trim().is_empty()).unwrap_or(stem);
    let tags = strs(fm.get("tags"));
    let folder = Path::new(path).parent().and_then(|p| p.components().next()).and_then(|c| c.as_os_str().to_str()).and_then(kind_of_folder);
    let kind = fm
        .get("kyma_kind")
        .or_else(|| fm.get("type"))
        .and_then(Value::as_str)
        .and_then(|k| world::ENTRY_KINDS.iter().find(|x| x.eq_ignore_ascii_case(k)).copied().or_else(|| kind_of_folder(k)))
        .or_else(|| kind_from_tags(&tags))
        .or(folder)
        .unwrap_or("theme")
        .to_string();
    let layer = fm.get("layer").and_then(Value::as_str).map(|l| l.to_lowercase()).filter(|l| world::LAYERS.contains(&l.as_str()));
    Parsed {
        path: path.replace('\\', "/"),
        kyma_id: fm.get("kyma_id").and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty()),
        foreign: flag(fm.get("kyma_foreign")),
        fields: Fields {
            title: title.trim().to_string(),
            kind,
            layer,
            text: norm(&strip_links(&body)),
            keys: strs(fm.get("keys")),
            secondary: strs(fm.get("secondary")),
            selective: flag(fm.get("selective")),
            constant: flag(fm.get("constant")),
        },
        spoke: fm.get("spoke").and_then(Value::as_str).map(str::to_string),
        raw_sha: sha(text),
    }
}

// ── Diff ──

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    New,
    Changed,
    Conflict,
    Removed,
}

#[derive(Debug, Clone, Serialize)]
pub struct Change {
    /// What the author accepts by: the entry id, or the note path for a new one.
    pub key: String,
    pub kind: ChangeKind,
    pub title: String,
    pub path: String,
    /// For Changed and Conflict: the fields that differ.
    pub fields: Vec<String>,
    /// The note's side (None for Removed).
    pub file: Option<Fields>,
    /// Kyma's side now (None for New).
    pub kyma: Option<Fields>,
    /// For a Conflict: whether the note's words are pre-ticked. True only when the folder owns the world and carry-over is off (D-313, D-353).
    #[serde(default)]
    pub take_file_default: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Diff {
    pub changes: Vec<Change>,
    pub same: usize,
    /// Notes ignored and why: foreign, or the entry is gone from Kyma.
    pub ignored: Vec<String>,
    pub baseline: bool,
}

/// Compare the folder with the baseline and with the world now. `base` is the
/// world as exported (the version the manifest names); without it, everything
/// that differs from Kyma shows as Changed, with Kyma's words beside it.
pub fn diff(now: &World, base: Option<&[Entry]>, manifest: Option<&Manifest>, notes: &[Parsed]) -> Diff {
    let mut d = Diff { baseline: base.is_some(), ..Diff::default() };
    let mut seen: HashSet<String> = HashSet::new();
    for n in notes {
        if n.path == WORLD_NOTE {
            continue;
        }
        let known = n.kyma_id.as_ref().filter(|id| !seen.contains(*id));
        let Some(id) = known else {
            // No id, or a copy of a note already seen (a twin): a new entry.
            d.changes.push(Change { key: n.path.clone(), kind: ChangeKind::New, title: n.fields.title.clone(), path: n.path.clone(), fields: vec![], file: Some(n.fields.clone()), kyma: None, take_file_default: false });
            continue;
        };
        seen.insert(id.clone());
        if n.foreign {
            d.ignored.push(format!("{}: another author's work, not read back", n.path));
            continue;
        }
        let Some(cur) = now.entries.iter().find(|e| &e.id == id && !e.pending) else {
            let was_exported = manifest.is_some_and(|m| m.notes.iter().any(|x| &x.id == id));
            if was_exported {
                d.ignored.push(format!("{}: the entry is no longer in the world", n.path));
            } else {
                d.changes.push(Change { key: n.path.clone(), kind: ChangeKind::New, title: n.fields.title.clone(), path: n.path.clone(), fields: vec![], file: Some(n.fields.clone()), kyma: None, take_file_default: false });
            }
            continue;
        };
        let cur_f = Fields::of(cur);
        // The note says what the file holds; fast path when the file is byte-for-byte what was exported.
        if manifest.and_then(|m| m.notes.iter().find(|x| &x.id == id)).is_some_and(|x| x.sha256 == n.raw_sha) {
            d.same += 1;
            continue;
        }
        if is_foreign(cur) {
            d.ignored.push(format!("{}: another author's work, not read back", n.path));
            continue;
        }
        let base_f = base.and_then(|b| b.iter().find(|e| &e.id == id)).map(Fields::of);
        let file_f = &n.fields;
        match &base_f {
            Some(b) if file_f == b => d.same += 1, // file as exported (only formatting changed)
            Some(b) if &cur_f == b => d.changes.push(Change {
                key: id.clone(),
                kind: ChangeKind::Changed,
                title: cur_f.title.clone(),
                path: n.path.clone(),
                fields: file_f.differing(b),
                file: Some(file_f.clone()),
                kyma: Some(cur_f),
                take_file_default: false,
            }),
            Some(_) if file_f == &cur_f => d.same += 1, // both made the same edit
            Some(b) => d.changes.push(Change {
                key: id.clone(),
                kind: ChangeKind::Conflict,
                title: cur_f.title.clone(),
                path: n.path.clone(),
                fields: file_f.differing(b),
                file: Some(file_f.clone()),
                kyma: Some(cur_f),
                take_file_default: false,
            }),
            None if file_f == &cur_f => d.same += 1,
            None => d.changes.push(Change {
                key: id.clone(),
                kind: ChangeKind::Changed,
                title: cur_f.title.clone(),
                path: n.path.clone(),
                fields: file_f.differing(&cur_f),
                file: Some(file_f.clone()),
                kyma: Some(cur_f),
                take_file_default: false,
            }),
        }
    }
    // Notes that were exported and are gone from the folder.
    if let Some(m) = manifest {
        for mn in m.notes.iter().filter(|x| !x.foreign) {
            if seen.contains(&mn.id) {
                continue;
            }
            if let Some(cur) = now.entries.iter().find(|e| e.id == mn.id && !e.pending) {
                let f = Fields::of(cur);
                d.changes.push(Change { key: mn.id.clone(), kind: ChangeKind::Removed, title: f.title.clone(), path: mn.path.clone(), fields: vec![], file: None, kyma: Some(f), take_file_default: false });
            }
        }
    }
    d
}

// ── Folder and database ──

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for e in std::fs::read_dir(dir).map_err(|e| format!("Couldn't read the folder ({e})"))? {
        let e = e.map_err(err)?;
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue; // .kyma, .obsidian, .git, .trash
        }
        if p.is_dir() {
            walk(&p, out)?;
        } else if name.to_lowercase().ends_with(".md") {
            out.push(p);
        }
    }
    Ok(())
}

const MAX_NOTE: u64 = 512 * 1024;

/// Read every markdown note under `dir` (hidden folders skipped). A note over
/// 512 KB or not UTF-8 is listed in `skipped` and left alone.
pub fn read_folder(dir: &Path) -> Result<(Vec<Parsed>, Vec<String>), String> {
    let mut files = Vec::new();
    walk(dir, &mut files)?;
    files.sort();
    let mut out = Vec::new();
    let mut skipped = Vec::new();
    for f in files {
        let rel = f.strip_prefix(dir).unwrap_or(&f).to_string_lossy().replace('\\', "/");
        if std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0) > MAX_NOTE {
            skipped.push(format!("{rel}: over 512 KB"));
            continue;
        }
        match std::fs::read(&f).ok().and_then(|b| String::from_utf8(b).ok()) {
            Some(t) => out.push(parse(&rel, &t)),
            None => skipped.push(format!("{rel}: not UTF-8 text")),
        }
    }
    Ok((out, skipped))
}

pub fn read_manifest(dir: &Path) -> Option<Manifest> {
    let t = std::fs::read_to_string(dir.join(MANIFEST_DIR).join(MANIFEST_FILE)).ok()?;
    serde_json::from_str(&t).ok()
}

/// Who the source of truth is for this world's notes: `kyma` (made here, the
/// folder is a view) or `vault` (made from a folder; the folder is the source).
/// None until the person has said (D-352: asked at the first export or import).
pub fn owner_of(conn: &Connection, world_id: &str) -> Option<String> {
    crate::engine::settings::get(conn, &format!("world.notes.owner.{world_id}")).filter(|o| o == "kyma" || o == "vault")
}

pub fn set_owner(conn: &Connection, world_id: &str, owner: &str) -> Result<(), String> {
    if owner != "kyma" && owner != "vault" {
        return Err("The owner is either kyma or vault.".into());
    }
    world::get(conn, world_id)?;
    crate::engine::settings::set(conn, &format!("world.notes.owner.{world_id}"), owner)
}

/// Does a vault-owned world keep Kyma's edits over a re-read? The one Settings
/// default for linked sources (D-313), shared with agents (D-353).
fn carries(conn: &Connection) -> bool {
    crate::engine::settings::get(conn, crate::agent::CARRY_DEFAULT_KEY).as_deref() == Some("on")
}

#[derive(Debug, Clone, Serialize)]
pub struct Exported {
    pub dir: String,
    pub notes: usize,
    pub foreign: usize,
    pub version_seq: i64,
}

/// Write the world to `dir` as notes plus the baseline. Cuts a version first so
/// the baseline names something that exists. Files Kyma wrote before and the
/// world no longer has are left in place: Kyma never deletes in your vault.
pub fn export(conn: &Connection, world_id: &str, dir: &Path) -> Result<Exported, String> {
    world::snapshot(conn, world_id)?;
    let w = world::get(conn, world_id)?;
    if w.center.trim().is_empty() && w.entries.iter().all(|e| e.pending) {
        return Err("Nothing to export yet: name the center or accept an entry first.".into());
    }
    let version = world::versions(conn, world_id)?.pop().ok_or("Nothing to export yet.")?;
    let (notes, mut manifest) = render(&w, &version, &chrono::Utc::now().to_rfc3339());
    manifest.owner = owner_of(conn, world_id).unwrap_or_else(|| "kyma".into());
    std::fs::create_dir_all(dir.join(MANIFEST_DIR)).map_err(|e| format!("Couldn't create the folder ({e})"))?;
    for n in &notes {
        let p = dir.join(&n.path);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(err)?;
        }
        std::fs::write(&p, &n.text).map_err(|e| format!("Couldn't write {} ({e})", n.path))?;
    }
    std::fs::write(dir.join(MANIFEST_DIR).join(MANIFEST_FILE), serde_json::to_string_pretty(&manifest).map_err(err)?).map_err(err)?;
    Ok(Exported { dir: dir.to_string_lossy().into_owned(), notes: manifest.notes.len(), foreign: manifest.notes.iter().filter(|n| n.foreign).count(), version_seq: version.seq })
}

/// What importing `dir` into the world would change. Nothing is written.
pub fn plan(conn: &Connection, world_id: &str, dir: &Path) -> Result<(Diff, Vec<String>), String> {
    let now = world::get(conn, world_id)?;
    let manifest = read_manifest(dir).filter(|m| m.world_id == world_id);
    let base: Option<Vec<Entry>> = manifest.as_ref().and_then(|m| world::version_body(conn, world_id, m.version_seq).ok()).map(|b| {
        b["entries"].as_array().cloned().unwrap_or_default().into_iter().filter_map(|e| serde_json::from_value::<Entry>(e).ok()).collect()
    });
    let (notes, skipped) = read_folder(dir)?;
    let mut d = diff(&now, base.as_deref(), manifest.as_ref(), &notes);
    if owner_of(conn, world_id).as_deref() == Some("vault") && !carries(conn) {
        for c in d.changes.iter_mut().filter(|c| c.kind == ChangeKind::Conflict) {
            c.take_file_default = true;
        }
    }
    Ok((d, skipped))
}

fn entry_from_note(f: &Fields, path: &str, world_name: &str, spoke: Option<String>) -> Entry {
    Entry {
        kind: if world::ENTRY_KINDS.contains(&f.kind.as_str()) { f.kind.clone() } else { "theme".into() },
        title: f.title.clone(),
        text: f.text.clone(),
        layer: f.layer.clone(),
        spoke,
        origin: "desk".into(),
        source: Some(Source { kind: "vault".into(), id: path.into(), name: world_name.into() }),
        keys: f.keys.clone(),
        secondary: f.secondary.clone(),
        selective: f.selective,
        constant: f.constant,
        ..Entry::default()
    }
}

/// A long note with several `##` sections reads as one entry per section: the
/// words before the first heading keep the note's title, each section takes its
/// heading (and the note's kind and keys). Short notes, and notes with fewer
/// than three sections, stay whole. Words are kept verbatim.
fn split_at_headings(f: &Fields) -> Vec<Fields> {
    let mut sections: Vec<(String, String)> = vec![(String::new(), String::new())];
    let mut fence = false;
    for line in f.text.lines() {
        if line.trim_start().starts_with("```") {
            fence = !fence;
        }
        match (!fence).then(|| line.strip_prefix("## ")).flatten() {
            Some(h) => sections.push((h.trim().to_string(), String::new())),
            None => {
                let cur = &mut sections.last_mut().unwrap().1;
                if !cur.is_empty() {
                    cur.push('\n');
                }
                cur.push_str(line);
            }
        }
    }
    let named = sections.iter().filter(|(h, _)| !h.is_empty()).count();
    if named < 3 || f.text.chars().count() < 1200 {
        return vec![f.clone()];
    }
    sections
        .into_iter()
        .filter(|(h, b)| !(h.is_empty() && b.trim().is_empty()))
        .map(|(h, b)| Fields { title: if h.is_empty() { f.title.clone() } else { h }, text: norm(&b), ..f.clone() })
        .collect()
}

fn spoke_id(w: &World, name: &Option<String>) -> Option<String> {
    let n = name.as_ref()?.trim().to_lowercase();
    w.spokes.iter().find(|s| s.name.trim().to_lowercase() == n).map(|s| s.id.clone())
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Applied {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
    pub kept_kyma: usize,
    pub version_seq: Option<i64>,
}

/// Take the proposals the author accepted. `accept` holds change keys; for a
/// Conflict, a key in `take_file` takes the note's words, otherwise Kyma's stay
/// (D-313: a Kyma edit is kept, never merged silently). Removed entries are set
/// aside as pending (kept, not in a version, not in play), never deleted. One
/// new version is cut when anything was accepted.
pub fn apply(conn: &Connection, world_id: &str, dir: &Path, accept: &[String], take_file: &[String]) -> Result<Applied, String> {
    let (d, _) = plan(conn, world_id, dir)?;
    let (notes, _) = read_folder(dir)?;
    let mut w = world::get(conn, world_id)?;
    let mut out = Applied::default();
    for c in d.changes.iter().filter(|c| accept.contains(&c.key)) {
        match c.kind {
            ChangeKind::New => {
                let n = notes.iter().find(|n| n.path == c.path).ok_or("A note changed while you were deciding. Check again.")?;
                let sp = spoke_id(&w, &n.spoke);
                w.entries.push(entry_from_note(&n.fields, &n.path, &w.name, sp));
                out.added += 1;
            }
            ChangeKind::Changed | ChangeKind::Conflict => {
                if c.kind == ChangeKind::Conflict && !take_file.contains(&c.key) {
                    out.kept_kyma += 1;
                    continue;
                }
                let f = c.file.as_ref().ok_or("A note changed while you were deciding. Check again.")?;
                if let Some(e) = w.entries.iter_mut().find(|e| e.id == c.key) {
                    e.title = f.title.clone();
                    e.text = f.text.clone();
                    if world::ENTRY_KINDS.contains(&f.kind.as_str()) {
                        e.kind = f.kind.clone();
                    }
                    e.layer = f.layer.clone();
                    e.keys = f.keys.clone();
                    e.secondary = f.secondary.clone();
                    e.selective = f.selective;
                    e.constant = f.constant;
                    out.changed += 1;
                }
            }
            ChangeKind::Removed => {
                if let Some(e) = w.entries.iter_mut().find(|e| e.id == c.key) {
                    e.pending = true;
                    out.removed += 1;
                }
            }
        }
    }
    if out.added + out.changed + out.removed == 0 {
        return Ok(out);
    }
    world::put(conn, w)?;
    out.version_seq = world::snapshot(conn, world_id)?.map(|v| v.seq);
    Ok(out)
}

/// A folder Kyma never exported (existing notes): make a draft world from it.
/// The folder name is the world's name unless `_World.md` gives one; its first
/// paragraph under "Center" (if any) becomes the center. Every note becomes an
/// entry, kinds guessed from the folder, `type:` or tags, and nothing is
/// generated. The world is a draft until sealed.
pub fn import_new(conn: &Connection, dir: &Path, split: bool) -> Result<(World, usize, Vec<String>), String> {
    let (notes, skipped) = read_folder(dir)?;
    if notes.is_empty() {
        return Err("No markdown notes in that folder.".into());
    }
    let folder_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("Imported world").to_string();
    let mut name = folder_name;
    let mut center = String::new();
    if let Ok(t) = std::fs::read_to_string(dir.join(WORLD_NOTE)) {
        let (fm, body) = split_frontmatter(&t);
        if let Some(n) = fm.get("title").and_then(Value::as_str).filter(|n| !n.is_empty()) {
            name = n.to_string();
        }
        if let Some(i) = body.find("## Center") {
            center = body[i + 9..].trim_start().split("\n\n").next().unwrap_or("").trim().to_string();
        }
    }
    let w = world::new_world(conn, &name, &center)?;
    let mut w = world::get(conn, &w.id)?;
    let mut n = 0;
    for p in notes.iter().filter(|p| p.path != WORLD_NOTE && !p.foreign) {
        if p.fields.title.is_empty() && p.fields.text.is_empty() {
            continue;
        }
        let parts = if split { split_at_headings(&p.fields) } else { vec![p.fields.clone()] };
        for f in parts {
            w.entries.push(entry_from_note(&f, &p.path, &w.name, None));
            n += 1;
        }
    }
    let w = world::put(conn, w)?;
    set_owner(conn, &w.id, "vault")?;
    world::snapshot(conn, &w.id)?;
    Ok((w, n, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("kyma-vault-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn entry(kind: &str, title: &str, text: &str, layer: Option<&str>) -> Entry {
        Entry { kind: kind.into(), title: title.into(), text: text.into(), layer: layer.map(Into::into), origin: "desk".into(), ..Entry::default() }
    }

    fn sample(conn: &Connection) -> World {
        let w = world::new_world(conn, "Ambrel", "A kingdom paying one name a year to a bound god.").unwrap();
        let w = world::add_entry(conn, &w.id, entry("place", "Brasswane", "The capital. Bell-foundries climb the caldera. The Hollow Bell hangs below.", Some("here"))).unwrap();
        let w = world::add_entry(conn, &w.id, {
            let mut e = entry("theme", "The Hollow Bell", "Binds the Tenth Hour. One name a year.", Some("below"));
            e.keys = vec!["hollow bell".into(), "tenth hour".into()];
            e.constant = true;
            e
        })
        .unwrap();
        let w = world::add_entry(conn, &w.id, entry("person", "Chancellor Teague", "Picks the name by politics.", Some("here"))).unwrap();
        let _ = w;
        world::snapshot(conn, &w.id).unwrap();
        world::get(conn, &w.id).unwrap()
    }

    #[test]
    fn export_writes_notes_ids_wikilinks_and_a_baseline() {
        let conn = db();
        let w = sample(&conn);
        let dir = tmp("export");
        let r = export(&conn, &w.id, &dir).unwrap();
        assert_eq!(r.notes, 3);
        let brass = std::fs::read_to_string(dir.join("Places/Brasswane.md")).unwrap();
        assert!(brass.starts_with("---\nkyma_id: \""));
        assert!(brass.contains("kyma_kind: \"place\""));
        assert!(brass.contains("[[The Hollow Bell]]"), "{brass}");
        let bell = std::fs::read_to_string(dir.join("Lore/The Hollow Bell.md")).unwrap();
        assert!(bell.contains("keys: [\"hollow bell\",\"tenth hour\"]") && bell.contains("constant: true"));
        assert!(std::fs::read_to_string(dir.join("_World.md")).unwrap().contains("[[Brasswane]]"));
        let m = read_manifest(&dir).unwrap();
        assert_eq!(m.world_id, w.id);
        assert_eq!(m.notes.len(), 3);
        assert_eq!(m.owner, "kyma");
    }

    #[test]
    fn an_untouched_export_reads_back_as_no_change() {
        let conn = db();
        let w = sample(&conn);
        let dir = tmp("same");
        export(&conn, &w.id, &dir).unwrap();
        let (d, skipped) = plan(&conn, &w.id, &dir).unwrap();
        assert!(d.changes.is_empty(), "{:?}", d.changes);
        assert_eq!(d.same, 3);
        assert!(skipped.is_empty() && d.baseline);
    }

    #[test]
    fn a_hand_edit_is_changed_and_accepting_it_cuts_one_version_keeping_the_id() {
        let conn = db();
        let w = sample(&conn);
        let dir = tmp("changed");
        export(&conn, &w.id, &dir).unwrap();
        let p = dir.join("Places/Brasswane.md");
        let t = std::fs::read_to_string(&p).unwrap().replace("The capital.", "The capital, rebuilt after the fire.");
        std::fs::write(&p, t).unwrap();
        let (d, _) = plan(&conn, &w.id, &dir).unwrap();
        assert_eq!(d.changes.len(), 1);
        let c = &d.changes[0];
        assert_eq!(c.kind, ChangeKind::Changed);
        assert_eq!(c.fields, vec!["text".to_string()]);
        let id = w.entries.iter().find(|e| e.title == "Brasswane").unwrap().id.clone();
        assert_eq!(c.key, id);
        let before = world::versions(&conn, &w.id).unwrap().len();
        let a = apply(&conn, &w.id, &dir, &[c.key.clone()], &[]).unwrap();
        assert_eq!((a.changed, a.added, a.removed), (1, 0, 0));
        let w2 = world::get(&conn, &w.id).unwrap();
        let e = w2.entries.iter().find(|e| e.id == id).unwrap();
        assert!(e.text.contains("rebuilt after the fire"));
        assert_eq!(world::versions(&conn, &w.id).unwrap().len(), before + 1);
        // The new state, exported again, reads as unchanged.
        export(&conn, &w.id, &dir).unwrap();
        assert!(plan(&conn, &w.id, &dir).unwrap().0.changes.is_empty());
    }

    #[test]
    fn an_edit_in_kyma_only_is_not_a_change_and_an_edit_in_both_is_a_conflict_kyma_keeps() {
        let conn = db();
        let w = sample(&conn);
        let dir = tmp("conflict");
        export(&conn, &w.id, &dir).unwrap();
        let id = w.entries.iter().find(|e| e.title == "Chancellor Teague").unwrap().id.clone();
        // Kyma edits Teague.
        let mut w1 = world::get(&conn, &w.id).unwrap();
        w1.entries.iter_mut().find(|e| e.id == id).unwrap().text = "Picks the name by politics, and by grudge.".into();
        world::put(&conn, w1).unwrap();
        world::snapshot(&conn, &w.id).unwrap();
        assert!(plan(&conn, &w.id, &dir).unwrap().0.changes.is_empty(), "the file is just stale");
        // The file edits Teague too, differently.
        let p = dir.join("People/Chancellor Teague.md");
        let t = std::fs::read_to_string(&p).unwrap().replace("Picks the name by politics.", "Picks the name by coin.");
        std::fs::write(&p, t).unwrap();
        let (d, _) = plan(&conn, &w.id, &dir).unwrap();
        assert_eq!(d.changes[0].kind, ChangeKind::Conflict);
        let a = apply(&conn, &w.id, &dir, &[id.clone()], &[]).unwrap();
        assert_eq!(a.kept_kyma, 1);
        assert!(world::get(&conn, &w.id).unwrap().entries.iter().find(|e| e.id == id).unwrap().text.contains("grudge"));
        let a = apply(&conn, &w.id, &dir, &[id.clone()], &[id.clone()]).unwrap();
        assert_eq!(a.changed, 1);
        assert!(world::get(&conn, &w.id).unwrap().entries.iter().find(|e| e.id == id).unwrap().text.contains("by coin"));
    }

    #[test]
    fn a_new_note_is_new_and_a_deleted_note_sets_the_entry_aside_never_deletes() {
        let conn = db();
        let w = sample(&conn);
        let dir = tmp("newgone");
        export(&conn, &w.id, &dir).unwrap();
        std::fs::create_dir_all(dir.join("Creatures")).unwrap();
        std::fs::write(dir.join("Creatures/Cinderback.md"), "---\ntags: [creatures]\n---\nAsh-hided boar-wolf with an ember ridge.\n").unwrap();
        std::fs::remove_file(dir.join("People/Chancellor Teague.md")).unwrap();
        let (d, _) = plan(&conn, &w.id, &dir).unwrap();
        let kinds: Vec<ChangeKind> = d.changes.iter().map(|c| c.kind).collect();
        assert!(kinds.contains(&ChangeKind::New) && kinds.contains(&ChangeKind::Removed));
        let keys: Vec<String> = d.changes.iter().map(|c| c.key.clone()).collect();
        let a = apply(&conn, &w.id, &dir, &keys, &[]).unwrap();
        assert_eq!((a.added, a.removed), (1, 1));
        let w2 = world::get(&conn, &w.id).unwrap();
        let t = w2.entries.iter().find(|e| e.title == "Chancellor Teague").unwrap();
        assert!(t.pending, "kept, set aside");
        let c = w2.entries.iter().find(|e| e.title == "Cinderback").unwrap();
        assert_eq!(c.kind, "creature", "guessed from the folder");
        assert!(!c.pending && c.source.as_ref().unwrap().kind == "vault");
    }

    #[test]
    fn nothing_is_written_until_accepted() {
        let conn = db();
        let w = sample(&conn);
        let dir = tmp("nowrite");
        export(&conn, &w.id, &dir).unwrap();
        std::fs::write(dir.join("Places/Salt Gate.md"), "The gate on the Salt Road.").unwrap();
        let before = world::get(&conn, &w.id).unwrap().entries.len();
        plan(&conn, &w.id, &dir).unwrap();
        apply(&conn, &w.id, &dir, &[], &[]).unwrap();
        assert_eq!(world::get(&conn, &w.id).unwrap().entries.len(), before);
    }

    #[test]
    fn foreign_re_roots_leave_as_a_name_and_are_never_read_back() {
        let conn = db();
        let w = sample(&conn);
        let mut w1 = world::get(&conn, &w.id).unwrap();
        let mut e = entry("person", "Maud of the Ferry", "SECRET CARD TEXT that belongs to another author.", Some("here"));
        e.origin = "reroot".into();
        e.source = Some(Source { kind: "character".into(), id: "card-77".into(), name: "Maud".into() });
        w1.entries.push(e);
        world::put(&conn, w1).unwrap();
        let dir = tmp("foreign");
        let r = export(&conn, &w.id, &dir).unwrap();
        assert_eq!(r.foreign, 1);
        let note = std::fs::read_to_string(dir.join("People/Maud of the Ferry.md")).unwrap();
        assert!(!note.contains("SECRET") && note.contains("kyma_foreign: true") && note.contains("character:card-77"));
        // Editing the placeholder changes nothing.
        std::fs::write(dir.join("People/Maud of the Ferry.md"), note.replace("Re-rooted", "Hacked")).unwrap();
        let (d, _) = plan(&conn, &w.id, &dir).unwrap();
        assert!(d.changes.is_empty() && d.ignored.len() == 1, "{:?}", d);
    }

    #[test]
    fn a_copied_note_with_the_same_id_is_a_twin_and_comes_in_as_new() {
        let conn = db();
        let w = sample(&conn);
        let dir = tmp("twin");
        export(&conn, &w.id, &dir).unwrap();
        std::fs::copy(dir.join("Places/Brasswane.md"), dir.join("Places/Brasswane copy.md")).unwrap();
        let (d, _) = plan(&conn, &w.id, &dir).unwrap();
        assert_eq!(d.changes.iter().filter(|c| c.kind == ChangeKind::New).count(), 1);
    }

    #[test]
    fn hand_written_frontmatter_and_crlf_are_read_leniently() {
        let p = parse("Factions/The Sable Tithe.md", "---\r\ntype: faction\r\naliases:\r\n  - Tithe\r\ntags:\r\n  - worldbuilding\r\nconstant: yes\r\n---\r\nBlack-coated enforcers.\r\n");
        assert_eq!(p.fields.kind, "faction");
        assert_eq!(p.fields.title, "The Sable Tithe");
        assert_eq!(p.fields.text, "Black-coated enforcers.");
        assert!(p.fields.constant && p.kyma_id.is_none());
        let q = parse("x.md", "Just prose, no frontmatter.");
        assert_eq!((q.fields.kind.as_str(), q.fields.text.as_str()), ("theme", "Just prose, no frontmatter."));
    }

    #[test]
    fn a_folder_kyma_never_exported_becomes_a_draft_world_verbatim() {
        let conn = db();
        let dir = tmp("vault").join("Dreadmoor");
        std::fs::create_dir_all(dir.join("Places")).unwrap();
        std::fs::create_dir_all(dir.join(".obsidian")).unwrap();
        std::fs::write(dir.join(".obsidian/app.md"), "ignored").unwrap();
        std::fs::write(dir.join("_World.md"), "---\ntitle: Dreadmoor\n---\n# Dreadmoor\n\n## Center\n\nThe moor remembers every drowned army.\n\n## Above\n").unwrap();
        std::fs::write(dir.join("Places/Gallows Tor.md"), "A hill of hanged banners.").unwrap();
        std::fs::write(dir.join("Warden Ash.md"), "---\nkyma_kind: person\n---\nKeeps the tor.").unwrap();
        let (w, n, _) = import_new(&conn, &dir, false).unwrap();
        assert_eq!((w.name.as_str(), n), ("Dreadmoor", 2));
        assert_eq!(w.center, "The moor remembers every drowned army.");
        let tor = w.entries.iter().find(|e| e.title == "Gallows Tor").unwrap();
        assert_eq!((tor.kind.as_str(), tor.text.as_str()), ("place", "A hill of hanged banners."));
        // Exporting it back gives it ids; re-import is then quiet.
        let out = tmp("back");
        export(&conn, &w.id, &out).unwrap();
        assert!(plan(&conn, &w.id, &out).unwrap().0.changes.is_empty());
    }

    #[test]
    fn without_a_baseline_a_difference_shows_as_changed_with_kyma_beside_it() {
        let conn = db();
        let w = sample(&conn);
        let dir = tmp("nobase");
        export(&conn, &w.id, &dir).unwrap();
        std::fs::remove_dir_all(dir.join(".kyma")).unwrap();
        let p = dir.join("Places/Brasswane.md");
        std::fs::write(&p, std::fs::read_to_string(&p).unwrap().replace("The capital.", "The old capital.")).unwrap();
        let (d, _) = plan(&conn, &w.id, &dir).unwrap();
        assert!(!d.baseline);
        assert_eq!(d.changes.len(), 1);
        assert_eq!(d.changes[0].kind, ChangeKind::Changed);
        assert!(d.changes[0].kyma.is_some());
    }

    #[test]
    fn a_vault_owned_world_preticks_the_notes_words_unless_carry_over_is_on() {
        let conn = db();
        let w = sample(&conn);
        assert_eq!(owner_of(&conn, &w.id), None, "asked at the first export or import");
        assert!(set_owner(&conn, &w.id, "nobody").is_err());
        let dir = tmp("owner");
        export(&conn, &w.id, &dir).unwrap();
        assert_eq!(read_manifest(&dir).unwrap().owner, "kyma");
        set_owner(&conn, &w.id, "vault").unwrap();
        export(&conn, &w.id, &dir).unwrap();
        assert_eq!(read_manifest(&dir).unwrap().owner, "vault");
        let id = w.entries.iter().find(|e| e.title == "Chancellor Teague").unwrap().id.clone();
        let mut w1 = world::get(&conn, &w.id).unwrap();
        w1.entries.iter_mut().find(|e| e.id == id).unwrap().text = "Kyma's words.".into();
        world::put(&conn, w1).unwrap();
        world::snapshot(&conn, &w.id).unwrap();
        let p = dir.join("People/Chancellor Teague.md");
        std::fs::write(&p, std::fs::read_to_string(&p).unwrap().replace("Picks the name by politics.", "The note's words.")).unwrap();
        let c = |conn: &Connection| plan(conn, &w.id, &dir).unwrap().0.changes.into_iter().find(|c| c.kind == ChangeKind::Conflict).unwrap();
        assert!(c(&conn).take_file_default, "the folder owns it and carry-over is off");
        crate::engine::settings::set(&conn, crate::agent::CARRY_DEFAULT_KEY, "on").unwrap();
        assert!(!c(&conn).take_file_default, "carry-over on keeps Kyma's");
        set_owner(&conn, &w.id, "kyma").unwrap();
        crate::engine::settings::set(&conn, crate::agent::CARRY_DEFAULT_KEY, "off").unwrap();
        assert!(!c(&conn).take_file_default, "a Kyma-owned world always keeps Kyma's");
    }

    #[test]
    fn a_long_note_splits_at_its_headings_only_when_asked_and_a_new_world_is_vault_owned() {
        let conn = db();
        let dir = tmp("split").join("Long Doc World");
        std::fs::create_dir_all(&dir).unwrap();
        let sec = |h: &str| format!("## {h}\n{}\n\n", format!("{h} has a long history of its own. ").repeat(14));
        let doc = format!("The overview of the realm.\n\n{}{}{}", sec("Brasswane"), sec("The Wyrmwall"), sec("The Salt Road"));
        std::fs::write(dir.join("Realm.md"), &doc).unwrap();
        std::fs::write(dir.join("Short.md"), "## A\nx\n## B\ny\n## C\nz\n").unwrap();
        let (whole, n, _) = import_new(&conn, &dir, false).unwrap();
        assert_eq!(n, 2);
        assert!(whole.entries.iter().any(|e| e.title == "Realm" && e.text.contains("## The Wyrmwall")), "verbatim when not split");
        let (w, n, _) = import_new(&conn, &dir, true).unwrap();
        let titles: Vec<&str> = w.entries.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(n, 5, "{titles:?}");
        for t in ["Realm", "Brasswane", "The Wyrmwall", "The Salt Road", "Short"] {
            assert!(titles.contains(&t), "{t} in {titles:?}");
        }
        assert_eq!(owner_of(&conn, &w.id).as_deref(), Some("vault"));
        let wall = w.entries.iter().find(|e| e.title == "The Wyrmwall").unwrap();
        assert!(wall.text.starts_with("The Wyrmwall has a long history") && !wall.text.contains("##"));
    }

    /// Builds the Ambrel sample vault and runs the loop on it (ignored: it writes to
    /// `KYMA_VAULT_OUT`). Run: `KYMA_VAULT_OUT=/path cargo test ... ambrel_sample_vault -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn ambrel_sample_vault() {
        let out = PathBuf::from(std::env::var("KYMA_VAULT_OUT").expect("KYMA_VAULT_OUT"));
        let conn = db();
        let w = world::new_world(&conn, "Ambrel", "A mountain kingdom whose luck is a bound god, paid for with one name a year that the realm forgets it ever had.").unwrap();
        let rows: &[(&str, &str, &str, &str, &[&str])] = &[
            ("place", "Brasswane", "here", "The capital, climbing the outer flank of the cooled caldera called the Old Kettle in terraces of bell-foundries. The Cathedral of the Nine Hours sits on the upper terrace beside the Regent's Brazen Hall. A day here is nine peals.", &["brasswane", "capital"]),
            ("place", "The Wyrmwall", "here", "A chain of bronze-ringed forts on the northern Cinderstep holding back the slag-wyrms of the lava tubes. Its drake-songs are failing and bronze to recast the bells is short.", &["wyrmwall", "the wall"]),
            ("person", "Queen-Regent Odalys Marrek", "here", "Rules for her nine-year-old son King Tamsin until he is sixteen. Knows what hangs under the cathedral, and what it costs.", &["odalys", "regent"]),
            ("person", "Chancellor Ruven Teague", "here", "Sits on the council and picks the year's name from a sealed list by politics: three of the last five names were his rivals.", &["teague", "chancellor"]),
            ("person", "High Cantor Ysolde Verrin", "here", "Keeper of the crypt. Knows all three halves of the secret and is ashamed of it.", &["ysolde", "high cantor"]),
            ("faction", "The Sable Tithe", "here", "The Crown's black-coated enforcers. Their short iron tithe-hooks are used on debtors and doors alike. Captain Aubrin Thole cuts the year's name from the registers and never reads it.", &["sable tithe", "tithe-hook"]),
            ("faction", "The Hollow Choir", "below", "A lower-terrace cult wearing an empty chime-loop at the throat. They preach a stolen Tenth Hour and are hanged at the Ninth Toll.", &["hollow choir"]),
            ("theme", "The Nine Hours", "above", "The gods of Ambrel, each the Hour of a day, rung by cantors on tuned bronze bells: Kesh, Tamsel, Ovrane, Brannic, Silvane, Ilse of the Slow Afternoon, Vesper Quill, Mourne and Nenn.", &["nine hours", "the hours"]),
            ("theme", "Chiming", "above", "Magic as tuned bronze chimes struck to an Hour's pitch, in three grades: Tapper, Ringer, Peal-master. Every working costs remembrance: the chimer spends a memory chosen by the working, not by them.", &["chime", "chiming", "peal-master"]),
            ("creature", "Cinderbacks", "here", "Ash-hided boar-wolves with an ember ridge down the spine that flares when enraged and lights dry brush. They hunt in packs of five or six: Gore, Trample, Ember Spit.", &["cinderback"]),
            ("creature", "The Ringed", "below", "People whose names were eaten. They linger faint on the crypt stairs, unremembered by their own families. Speaking one's name aloud hurts the speaker.", &["the ringed", "ringed"]),
            ("history", "The Hollow Bell", "below", "Cast by Founding Queen Maelis to bind the Tenth Hour, the Unrung, a god struck from the liturgy. The binding is the realm's luck. The price is one name a year, eaten from every mind and record at the Ninth Toll of the Autumn Turning. The Church calls it Nenn's mercy.", &["hollow bell", "tenth hour", "the unrung"]),
            ("tension", "The Autumn Turning", "here", "Five days off. If the secret came out the Church's Nine would collapse, the commons would riot, the Choir would storm the crypt and the Regency would fall.", &["autumn turning", "ninth toll"]),
        ];
        let mut ids = Vec::new();
        for (kind, title, layer, text, keys) in rows {
            let mut e = entry(kind, title, text, Some(layer));
            e.keys = keys.iter().map(|k| k.to_string()).collect();
            if *title == "The Hollow Bell" {
                e.constant = false;
            }
            let w2 = world::add_entry(&conn, &w.id, e).unwrap();
            ids.push(w2.entries.last().unwrap().id.clone());
        }
        world::snapshot(&conn, &w.id).unwrap();
        let first = out.join("1-exported");
        let r = export(&conn, &w.id, &first).unwrap();
        println!("EXPORT: {} notes to {}", r.notes, r.dir);
        // A person works on it in Obsidian: edits two notes, adds one, deletes one.
        let edit = |rel: &str, from: &str, to: &str| {
            let p = first.join(rel);
            let t = std::fs::read_to_string(&p).unwrap();
            assert!(t.contains(from), "{rel}");
            std::fs::write(&p, t.replace(from, to)).unwrap();
        };
        edit("Places/The Wyrmwall.md", "Its drake-songs are failing", "Its drake-songs are failing since the Chancellor cut the bronze levy");
        edit("People/Chancellor Ruven Teague.md", "three of the last five", "four of the last six");
        std::fs::write(first.join("People/Captain Aubrin Thole.md"), "---\ntags: [npc]\n---\nCaptain of the Sable Tithe. Cuts the year's name from the registers and never reads it. Drinks alone at the Ledger-House.\n").unwrap();
        std::fs::remove_file(first.join("Factions/The Hollow Choir.md")).unwrap();
        // Meanwhile Kyma edits Teague too (so it conflicts).
        let mut w1 = world::get(&conn, &w.id).unwrap();
        w1.entries.iter_mut().find(|e| e.title == "Chancellor Ruven Teague").unwrap().text.push_str(" He keeps the list in a hollow candle.");
        world::put(&conn, w1).unwrap();
        world::snapshot(&conn, &w.id).unwrap();
        let (d, _) = plan(&conn, &w.id, &first).unwrap();
        for c in &d.changes {
            println!("PROPOSAL {:?}: {} ({}) fields={:?}", c.kind, c.title, c.path, c.fields);
        }
        println!("UNCHANGED: {}", d.same);
        let keys: Vec<String> = d.changes.iter().map(|c| c.key.clone()).collect();
        let a = apply(&conn, &w.id, &first, &keys, &[]).unwrap();
        println!("APPLIED: added {} changed {} removed {} kept-kyma {} -> version {:?}", a.added, a.changed, a.removed, a.kept_kyma, a.version_seq);

        // A vault that was never exported: plain Obsidian notes.
        let wild = out.join("2-existing-vault/Cinderstep Notes");
        std::fs::create_dir_all(wild.join("Characters")).unwrap();
        std::fs::create_dir_all(wild.join("Geography")).unwrap();
        std::fs::write(wild.join("Characters/Mother Quench.md"), "---\ntags: [npc, hedge-chimer]\naliases: [Quench]\n---\nA hedge-chimer on the Salt Road. She knows the Ringed by sight and not what makes them, and sells tappers' chimes to anyone who can pay in salt. See [[Salt Gate]].\n").unwrap();
        std::fs::write(wild.join("Characters/Dessa Rook.md"), "Salt Gate quartermaster. Counts every sack twice and trusts the second count less.\n").unwrap();
        std::fs::write(wild.join("Geography/Salt Gate.md"), "---\ntype: place\n---\nThe gate where the Salt Road meets Brasswane. Grain comes up from the coast through it. [[Dessa Rook]] keeps the tally.\n").unwrap();
        std::fs::write(wild.join("Session notes.md"), "Played 3 sessions. Remember: the party owes Mother Quench a favour.\n").unwrap();
        let (w2, n, _) = import_new(&conn, &wild, true).unwrap();
        println!("IMPORT NEW: {} -> {} entries", w2.name, n);
        for e in &w2.entries {
            println!("  {:<10} {}", e.kind, e.title);
        }
    }
}
