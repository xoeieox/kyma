//! Bundles (Final VM Run slice 2). A bundle is a combination of mods, packs
//! and settings (and, if its maker wants, starter characters and a world)
//! shipped together; the Grounded duel is the model case. It behaves like a
//! cartridge in a mod manager (Erah 11-04):
//!
//! - **Installed** bundles are definitions: built in, or a folder in the packs
//!   folder holding a `bundle.json` (`discover`, host-given paths only, the same
//!   rules as `packs`). A broken one is listed with its reason, never dropped.
//! - **Applying** one to a world or a session puts a *copy* there
//!   (`bundle.copy.<id>`); its settings become that copy's bundle-level values
//!   (`set.bundle.<id>.<setting>`, which `registry` reads between app and
//!   world). The copy can be edited: switch packs off, swap, add, remove,
//!   change settings. `changed` compares the copy with what was applied.
//! - **Save as bundle** writes a new `bundle.json` whose `parent` records the
//!   bundle it came from (name, version, hash), as a changed character becomes
//!   a new version with lineage (D-096, D-098).
//! - **Health** says what is broken and why (a mod this app doesn't load, a pack
//!   that isn't installed, off, held back or failed, a setting nobody declares).
//!   Nothing here blocks: a broken bundle still applies.
//! - **Export** writes the bundle as a folder (manifest + its folder packs +
//!   assets); `import` is the way back. No network.
//!
//! What a copy does at run time: its settings are the bundle level the rules
//! screen already reads. Packs stay installed and switched on or off per app
//! (D-178); a copy records which of them it uses and says which are off, but the
//! mods still read the app-wide set (per-session pack choice is not built).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::packs::Listed;
use super::registry::{self, Scope, SettingDef};
use super::settings;

pub const FILE: &str = "bundle.json";
const COPY_PREFIX: &str = "bundle.copy.";
/// The packs-folder name space of a bundle's own folder: `<prefix><slug>`, so a pack
/// the bundle carries that shares the bundle's name sits beside it, not on top of it.
/// Bundles are discovered by their `bundle.json` and packs by their `manifest.json`
/// (`discover` here, `packs::discover`), so neither loader cares what the folder is called.
const FOLDER_PREFIX: &str = "bundle-";

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct PackRef {
    pub name: String,
    #[serde(default)]
    pub version: String,
    /// Switched off in this bundle: kept in the list, not used.
    #[serde(default, skip_serializing_if = "is_false")]
    pub off: bool,
}

/// A starter character (`character`: a card file) or a world (`world`: a name,
/// a center, and optionally a lorebook file) the bundle carries.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct Asset {
    pub kind: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub center: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub off: bool,
}

/// The bundle a bundle was branched from.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct Parent {
    pub name: String,
    pub version: String,
    pub hash: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct Manifest {
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default)]
    pub provenance: String,
    /// Mods it needs loaded.
    #[serde(default)]
    pub mods: Vec<String>,
    #[serde(default)]
    pub packs: Vec<PackRef>,
    /// A slice 1 settings profile at bundle level: setting id -> value.
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<Asset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Parent>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Manifest {
    /// The bytes a bundle folder holds: pretty JSON, fixed field order, a final newline.
    pub fn to_text(&self) -> String {
        let mut t = serde_json::to_string_pretty(self).expect("a manifest is plain data");
        t.push('\n');
        t
    }
    /// What a child's `parent.hash` points at: a hash of the compact JSON.
    pub fn hash(&self) -> String {
        let bytes = serde_json::to_vec(self).expect("a manifest is plain data");
        Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }
    pub fn as_parent(&self) -> Parent {
        Parent { name: self.name.clone(), version: self.version.clone(), hash: self.hash() }
    }
}

/// A word safe to use as a folder name.
pub fn slug(name: &str) -> String {
    let s: String = name.trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() {
        "bundle".into()
    } else {
        s
    }
}

// ---------------------------------------------------------------- installed

/// A bundle the app knows: built in, or read from a folder.
#[derive(Debug, Clone)]
pub struct Installed {
    pub manifest: Manifest,
    pub builtin: bool,
    /// "built in", or the folder relative to the packs folder.
    pub place: String,
    /// The folder, when it has one (assets and packs are read from here).
    pub dir: Option<PathBuf>,
}

/// A folder that looked like a bundle and couldn't be read.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Broken {
    pub place: String,
    pub why: String,
}

/// The bundles in a folder the host gave: one per subfolder with a `bundle.json`.
/// Anything that can't be read is returned as `Broken` with the reason.
pub fn discover(dir: &Path) -> (Vec<Installed>, Vec<Broken>) {
    let mut folders: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|es| es.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_dir() && p.join(FILE).exists()).collect())
        .unwrap_or_default();
    folders.sort();
    let (mut found, mut broken) = (Vec::new(), Vec::new());
    for d in folders {
        let place = d.strip_prefix(dir).unwrap_or(&d).to_string_lossy().to_string();
        match std::fs::read_to_string(d.join(FILE)).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Manifest>(&t).map_err(|e| e.to_string())) {
            Ok(m) if m.name.trim().is_empty() => broken.push(Broken { place: format!("{place}/{FILE}"), why: "it has no name".into() }),
            Ok(m) => found.push(Installed { manifest: m, builtin: false, place, dir: Some(d) }),
            Err(e) => broken.push(Broken { place: format!("{place}/{FILE}"), why: e }),
        }
    }
    (found, broken)
}

/// The app's built-in bundles (the host hands them in), then the folder's. A folder
/// bundle named like a built-in one is kept beside it with its place shown; names are
/// not required to be unique, places are.
pub fn installed(dir: &Path, builtin: Vec<Manifest>) -> (Vec<Installed>, Vec<Broken>) {
    let mut all: Vec<Installed> = builtin.into_iter().map(|m| Installed { manifest: m, builtin: true, place: "built in".into(), dir: None }).collect();
    let (found, broken) = discover(dir);
    all.extend(found);
    (all, broken)
}

// ------------------------------------------------------------------- health

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Problem {
    /// `mod:combat`, `pack:wwn`, `setting:combat.wounds`, `asset:cards/a.json`.
    pub part: String,
    /// `missing` (not there), `off` (there, switched off), `held back`, `broken`, `note`.
    pub kind: &'static str,
    pub why: String,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Health {
    pub problems: Vec<Problem>,
    /// Installed packs the bundle uses that are switched off in this app: applying asks to switch them on.
    pub needs_on: Vec<String>,
}

impl Health {
    /// Nothing wrong (notes and off packs don't count as broken).
    pub fn ok(&self) -> bool {
        self.problems.iter().all(|p| p.kind == "note" || p.kind == "off")
    }
}

/// What is broken in a bundle and why. `mods` are the ids this app loads,
/// `packs` the loader's report, `dir` the bundle's own folder (for assets).
pub fn health(m: &Manifest, mods: &[&str], packs: &[Listed], defs: &[SettingDef], dir: Option<&Path>) -> Health {
    let mut h = Health::default();
    let mut add = |part: String, kind: &'static str, why: String| h.problems.push(Problem { part, kind, why });
    for id in &m.mods {
        if !mods.contains(&id.as_str()) {
            add(format!("mod:{id}"), "missing", format!("it needs the {id} mod, which this app doesn't load"));
        }
    }
    let mut needs_on = Vec::new();
    for p in m.packs.iter().filter(|p| !p.off) {
        let part = format!("pack:{}", p.name);
        match packs.iter().find(|l| l.name == p.name) {
            None => add(part, "missing", format!("the pack {} isn't installed; put it in your packs folder", p.name)),
            Some(l) => {
                match l.state.as_str() {
                    "off" => {
                        needs_on.push(p.name.clone());
                        add(part.clone(), "off", format!("the pack {} is switched off in this app", p.name));
                    }
                    "held back" => add(part.clone(), "held back", format!("the pack {} is held back while gated content is off", p.name)),
                    "problem" => add(part.clone(), "broken", format!("the pack {} didn't load (see its row under Packs)", p.name)),
                    _ => {}
                }
                if !p.version.is_empty() && !l.version.is_empty() && p.version != l.version {
                    add(part, "note", format!("made with {} version {}, you have {}", p.name, p.version, l.version));
                }
            }
        }
    }
    h.needs_on = needs_on;
    for (id, v) in &m.settings {
        let part = format!("setting:{id}");
        match defs.iter().find(|d| d.id == *id) {
            None => add(part, "missing", "no mod or app that is loaded declares this setting".into()),
            Some(d) if d.gated => add(part, "broken", "gated settings never travel in a bundle".into()),
            Some(d) if !d.scopes.contains(&Scope::Bundle) => add(part, "broken", format!("{} can't be set at the bundle level", d.label)),
            Some(d) => {
                if let Err(e) = registry::normalize(d, v) {
                    add(part, "broken", e);
                }
            }
        }
    }
    for a in m.assets.iter().filter(|a| !a.off) {
        let part = format!("asset:{}", if a.file.is_empty() { &a.name } else { &a.file });
        if !matches!(a.kind.as_str(), "character" | "world") {
            add(part, "broken", format!("{} isn't a kind of asset Kyma knows (character or world)", a.kind));
        } else if a.kind == "character" && a.file.is_empty() {
            add(part, "broken", "a character asset needs a card file".into());
        } else if !a.file.is_empty() {
            if let Some(d) = dir {
                if !safe_rel(&a.file) || !d.join(&a.file).is_file() {
                    add(part, "missing", format!("the file {} isn't in the bundle's folder", a.file));
                }
            }
        }
    }
    h
}

/// A path inside the bundle's folder: relative, no climbing out.
fn safe_rel(p: &str) -> bool {
    let path = Path::new(p);
    !p.is_empty() && path.is_relative() && !path.components().any(|c| matches!(c, std::path::Component::ParentDir))
}

// ------------------------------------------------------------------- copies

/// A bundle applied to a world or a session: its own editable copy.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Applied {
    pub id: String,
    /// The bundle it was applied from (name, version, hash of that manifest).
    pub origin: Option<Parent>,
    /// The parts, minus settings (those are registry rows) and minus `held` ones.
    pub manifest: Manifest,
    /// Settings the registry wouldn't take, kept so nothing is lost; the Content tab says why.
    #[serde(default)]
    pub held: BTreeMap<String, String>,
    /// Hash of the current manifest as applied; `changed` compares against it.
    pub base_hash: String,
    pub applied_at: String,
}

fn copy_key(id: &str) -> String {
    format!("{COPY_PREFIX}{id}")
}

pub fn get_copy(conn: &Connection, id: &str) -> Option<Applied> {
    settings::get(conn, &copy_key(id)).filter(|v| !v.is_empty()).and_then(|v| serde_json::from_str(&v).ok())
}

fn put_copy(conn: &Connection, c: &Applied) -> Result<(), String> {
    settings::set(conn, &copy_key(&c.id), &serde_json::to_string(c).map_err(|e| e.to_string())?)
}

/// The settings a copy holds now: its registry rows plus the ones held back.
fn settings_rows(conn: &Connection, id: &str) -> BTreeMap<String, String> {
    let prefix = format!("set.bundle.{id}.");
    let esc = format!("{}%", prefix.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let mut out = BTreeMap::new();
    if let Ok(mut st) = conn.prepare("SELECT key, value FROM kyma_setting WHERE key LIKE ?1 ESCAPE '\\' AND value <> ''") {
        if let Ok(rows) = st.query_map([esc], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
            for (k, v) in rows.flatten() {
                out.insert(k[prefix.len()..].to_string(), v);
            }
        }
    }
    out
}

fn settings_of(conn: &Connection, c: &Applied) -> BTreeMap<String, String> {
    let mut out = c.held.clone();
    out.extend(settings_rows(conn, &c.id));
    out
}

/// The copy as a manifest, with the settings it holds now.
pub fn current(conn: &Connection, c: &Applied) -> Manifest {
    let mut m = c.manifest.clone();
    m.settings = settings_of(conn, c);
    m
}

pub fn changed(conn: &Connection, c: &Applied) -> bool {
    current(conn, c).hash() != c.base_hash
}

/// Put a bundle on a world or a session as a new copy. Its settings go in as
/// the copy's bundle-level values; ones the registry won't take are kept
/// aside and reported, never lost. Nothing blocks.
pub fn apply(conn: &Connection, defs: &[SettingDef], m: &Manifest) -> Result<Applied, String> {
    let id = format!("bc-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    let mut held = BTreeMap::new();
    for (sid, v) in &m.settings {
        let ok = defs.iter().find(|d| d.id == *sid).is_some_and(|d| registry::set(conn, d, Scope::Bundle, &id, Some(v), "bundle").is_ok());
        if !ok {
            held.insert(sid.clone(), v.clone());
        }
    }
    let mut manifest = m.clone();
    manifest.settings.clear();
    let mut c = Applied { id, origin: Some(m.as_parent()), manifest, held, base_hash: String::new(), applied_at: chrono::Utc::now().to_rfc3339() };
    c.base_hash = current(conn, &c).hash();
    put_copy(conn, &c)?;
    Ok(c)
}

/// Delete a copy and its settings rows.
pub fn discard(conn: &Connection, id: &str) -> Result<(), String> {
    let prefix = format!("set.bundle.{id}.");
    let esc = format!("{}%", prefix.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    conn.execute("DELETE FROM kyma_setting WHERE key LIKE ?1 ESCAPE '\\'", [esc]).map_err(|e| e.to_string())?;
    settings::set(conn, &copy_key(id), "")
}

/// A second copy with the same parts, values and "as applied" mark (a branch of a
/// session starts from its bundle; an edited one stays marked edited).
pub fn clone_copy(conn: &Connection, id: &str) -> Result<String, String> {
    let c = get_copy(conn, id).ok_or("That bundle copy is gone.")?;
    let new_id = format!("bc-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    for (sid, v) in settings_rows(conn, id) {
        settings::set(conn, &format!("set.bundle.{new_id}.{sid}"), &v)?;
    }
    put_copy(conn, &Applied { id: new_id.clone(), ..c })?;
    Ok(new_id)
}

/// Which copy sits on a world, or on a session (a session's own wins, then its world's).
pub fn of_world(conn: &Connection, world_id: &str) -> Option<String> {
    settings::get(conn, &format!("bundle.world.{world_id}")).filter(|b| !b.is_empty())
}

pub fn set_world(conn: &Connection, world_id: &str, copy: Option<&str>) -> Result<(), String> {
    settings::set(conn, &format!("bundle.world.{world_id}"), copy.unwrap_or(""))
}

/// Every live copy (applied anywhere), newest first.
pub fn copies(conn: &Connection) -> Vec<Applied> {
    let esc = format!("{}%", COPY_PREFIX);
    let mut out: Vec<Applied> = Vec::new();
    if let Ok(mut st) = conn.prepare("SELECT value FROM kyma_setting WHERE key LIKE ?1 AND value <> ''") {
        if let Ok(rows) = st.query_map([esc], |r| r.get::<_, String>(0)) {
            out.extend(rows.flatten().filter_map(|v| serde_json::from_str(&v).ok()));
        }
    }
    out.sort_by(|a, b| b.applied_at.cmp(&a.applied_at));
    out
}

// ---------------------------------------------------------------- editing

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part<'a> {
    Pack(&'a str),
    Asset(&'a str),
}

fn edit(conn: &Connection, id: &str, f: impl FnOnce(&mut Applied) -> Result<(), String>) -> Result<Applied, String> {
    let mut c = get_copy(conn, id).ok_or("That bundle copy is gone.")?;
    f(&mut c)?;
    put_copy(conn, &c)?;
    Ok(c)
}

/// Switch a pack or asset in the copy off or on (kept in the list either way).
pub fn set_on(conn: &Connection, id: &str, part: Part, on: bool) -> Result<Applied, String> {
    edit(conn, id, |c| match part {
        Part::Pack(n) => c.manifest.packs.iter_mut().find(|p| p.name == n).map(|p| p.off = !on).ok_or_else(|| format!("This bundle has no pack called {n}.")),
        Part::Asset(n) => c.manifest.assets.iter_mut().find(|a| a.file == n || a.name == n).map(|a| a.off = !on).ok_or_else(|| format!("This bundle has no {n}.")),
    })
}

/// Take a part out of the copy altogether.
pub fn remove(conn: &Connection, id: &str, part: Part) -> Result<Applied, String> {
    edit(conn, id, |c| {
        let before = (c.manifest.packs.len(), c.manifest.assets.len());
        match part {
            Part::Pack(n) => c.manifest.packs.retain(|p| p.name != n),
            Part::Asset(n) => c.manifest.assets.retain(|a| a.file != n && a.name != n),
        }
        if before == (c.manifest.packs.len(), c.manifest.assets.len()) {
            return Err("That part isn't in this bundle.".into());
        }
        Ok(())
    })
}

/// Add a pack to the copy (an already-listed one is switched on instead).
pub fn add_pack(conn: &Connection, id: &str, name: &str, version: &str) -> Result<Applied, String> {
    edit(conn, id, |c| {
        match c.manifest.packs.iter_mut().find(|p| p.name == name) {
            Some(p) => p.off = false,
            None => c.manifest.packs.push(PackRef { name: name.into(), version: version.into(), off: false }),
        }
        Ok(())
    })
}

/// Swap one pack for another in the same place in the list.
pub fn swap_pack(conn: &Connection, id: &str, old: &str, new: &str, version: &str) -> Result<Applied, String> {
    edit(conn, id, |c| {
        let i = c.manifest.packs.iter().position(|p| p.name == old).ok_or_else(|| format!("This bundle has no pack called {old}."))?;
        if c.manifest.packs.iter().any(|p| p.name == new) {
            return Err(format!("{new} is already in this bundle."));
        }
        c.manifest.packs[i] = PackRef { name: new.into(), version: version.into(), off: false };
        Ok(())
    })
}

/// Add or take out a mod the copy says it needs.
pub fn need_mod(conn: &Connection, id: &str, name: &str, needed: bool) -> Result<Applied, String> {
    edit(conn, id, |c| {
        c.manifest.mods.retain(|m| m != name);
        if needed {
            c.manifest.mods.push(name.into());
            c.manifest.mods.sort();
        }
        Ok(())
    })
}

// ------------------------------------------------------------------- branch

/// Save a copy as a bundle of its own: a new `bundle.json` in the packs folder,
/// `parent` naming the bundle it came from. The copy then stands on the new
/// bundle (not "changed" any more). A name already in the folder is refused.
pub fn save_as(conn: &Connection, id: &str, name: &str, packs_dir: &Path) -> Result<(Applied, Manifest, PathBuf), String> {
    let mut c = get_copy(conn, id).ok_or("That bundle copy is gone.")?;
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the new bundle a name.".into());
    }
    let dest = packs_dir.join(slug(name));
    if dest.exists() {
        return Err(format!("{} already exists in your packs folder; pick another name.", dest.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
    }
    let mut m = current(conn, &c);
    let parent = c.origin.clone();
    let version = match parent.as_ref().filter(|p| p.name == name).and_then(|p| p.version.parse::<u32>().ok()) {
        Some(n) => (n + 1).to_string(),
        None => "1".into(),
    };
    m.name = name.into();
    m.version = version;
    m.parent = parent;
    std::fs::create_dir_all(&dest).map_err(|e| format!("Couldn't make {}: {e}", dest.display()))?;
    std::fs::write(dest.join(FILE), m.to_text()).map_err(|e| format!("Couldn't write {}: {e}", dest.join(FILE).display()))?;
    c.manifest = Manifest { settings: BTreeMap::new(), ..m.clone() };
    c.held = m.settings.iter().filter(|(k, _)| c.held.contains_key(*k)).map(|(k, v)| (k.clone(), v.clone())).collect();
    c.origin = Some(m.as_parent());
    c.base_hash = current(conn, &c).hash();
    put_copy(conn, &c)?;
    Ok((c, m, dest))
}

/// A line of lineage: "Ash duel 1, a branch of Grounded duel 1".
pub fn lineage(m: &Manifest) -> String {
    match &m.parent {
        Some(p) => format!("{} {}, a branch of {} {}", m.name, m.version, p.name, p.version),
        None => format!("{} {}", m.name, m.version),
    }
}

/// What a session row shows: the bundle it runs, its branch, whether it was edited.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Label {
    pub copy: String,
    pub name: String,
    pub version: String,
    pub branch_of: Option<String>,
    pub changed: bool,
    /// "world" when the session runs it because its world does.
    pub via: &'static str,
}

pub fn label_of(conn: &Connection, copy_id: &str, via: &'static str) -> Option<Label> {
    let c = get_copy(conn, copy_id)?;
    let origin = c.origin.clone().unwrap_or_default();
    Some(Label {
        copy: c.id.clone(),
        name: c.manifest.name.clone(),
        version: c.manifest.version.clone(),
        branch_of: c.manifest.parent.as_ref().map(|p| format!("{} {}", p.name, p.version)).or_else(|| (origin.name != c.manifest.name).then(|| format!("{} {}", origin.name, origin.version))),
        changed: changed(conn, &c),
        via,
    })
}

/// The bundle a session runs: its own, else its world's.
pub fn session_label(conn: &Connection, session_id: &str) -> Option<Label> {
    if let Some(b) = registry::bundle_of(conn, session_id) {
        return label_of(conn, &b, "session");
    }
    let world = conn.query_row("SELECT world_id FROM world_binding WHERE session_id = ?1", [session_id], |r| r.get::<_, String>(0)).ok()?;
    of_world(conn, &world).and_then(|b| label_of(conn, &b, "world"))
}

/// The words the persona logs and the screen use for a bundle-level value's source.
pub fn source_words(conn: &Connection, copy_id: &str) -> String {
    match get_copy(conn, copy_id) {
        Some(c) => format!("bundle {}{}", c.manifest.name, if changed(conn, &c) { " (edited)" } else { "" }),
        None => format!("bundle {copy_id}"),
    }
}

// ----------------------------------------------------------- export / import

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    if from.is_dir() {
        std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
        for e in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else {
        if let Some(p) = to.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::copy(from, to).map(|_| ()).map_err(|e| format!("{}: {e}", from.display()))
    }
}

/// Write a bundle as a folder `<dest>/<slug>/`: `bundle.json`, the folder packs
/// it uses under `packs/`, and its asset files. Refuses to write over a folder.
/// `source_dir` is the bundle's own folder (assets), `packs_dir` the packs folder
/// the packs are copied from, `packs` the loader's report (where each pack is).
pub fn export(m: &Manifest, source_dir: Option<&Path>, packs_dir: &Path, packs: &[Listed], dest: &Path) -> Result<PathBuf, String> {
    let out = dest.join(slug(&m.name));
    if out.exists() {
        return Err(format!("{} already exists there; export to another folder.", out.display()));
    }
    std::fs::create_dir_all(&out).map_err(|e| format!("Couldn't make {}: {e}", out.display()))?;
    std::fs::write(out.join(FILE), m.to_text()).map_err(|e| e.to_string())?;
    for p in &m.packs {
        let Some(l) = packs.iter().find(|l| l.name == p.name && !l.builtin) else { continue };
        let from = packs_dir.join(&l.place);
        if from.exists() {
            let name = Path::new(&l.place).file_name().map(|n| n.to_os_string()).unwrap_or_else(|| l.place.clone().into());
            copy_tree(&from, &out.join("packs").join(name))?;
        }
    }
    if let Some(src) = source_dir {
        for a in &m.assets {
            if safe_rel(&a.file) && src.join(&a.file).is_file() {
                copy_tree(&src.join(&a.file), &out.join(&a.file))?;
            }
        }
    }
    Ok(out)
}

/// Install a bundle folder: it is copied into the packs folder as `bundle-<slug>/`, and
/// the packs it carries are copied beside the others (never over one that is there).
/// The prefix gives the bundle folder its own name space, so a pack that shares the
/// bundle's name is installed beside the bundle instead of silently dropping (A2).
/// Every refusal happens in words before anything is copied; nothing half-imports.
/// The way back from `export`.
pub fn import(src: &Path, packs_dir: &Path) -> Result<(Manifest, PathBuf), String> {
    let text = std::fs::read_to_string(src.join(FILE)).map_err(|e| format!("{} has no {FILE}: {e}", src.display()))?;
    let m: Manifest = serde_json::from_str(&text).map_err(|e| format!("{FILE} in {} can't be read: {e}", src.display()))?;
    if m.name.trim().is_empty() {
        return Err("That bundle has no name.".into());
    }
    let base = slug(&m.name);
    let dest = packs_dir.join(format!("{FOLDER_PREFIX}{base}"));
    // The re-import guard sees both the prefixed home and a pre-fix folder at the bare slug.
    if dest.join(FILE).is_file() || packs_dir.join(&base).join(FILE).is_file() {
        return Err(format!("{} is already installed; remove it first or rename the bundle.", m.name));
    }
    if dest.exists() {
        return Err(format!("A folder called {FOLDER_PREFIX}{base} is already in your packs folder and it isn't this bundle; rename the bundle or remove that folder."));
    }
    let carried: Vec<std::fs::DirEntry> = std::fs::read_dir(src.join("packs")).map(|es| es.flatten().collect()).unwrap_or_default();
    for e in &carried {
        if packs_dir.join(e.file_name()) == dest {
            return Err(format!("{} carries a pack called {FOLDER_PREFIX}{base}; it would land where the bundle's own folder goes. Rename that pack before importing.", m.name));
        }
    }
    std::fs::create_dir_all(packs_dir).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        if e.file_name() == "packs" {
            continue;
        }
        copy_tree(&e.path(), &dest.join(e.file_name()))?;
    }
    for e in carried {
        let to = packs_dir.join(e.file_name());
        if !to.exists() {
            copy_tree(&e.path(), &to)?;
        }
    }
    Ok((m, dest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&c).unwrap();
        c
    }
    static RULES: &[crate::rules::RuleDef] = &[
        crate::rules::RuleDef { id: "combat.carry_over", label: "Carry-over", options: &["on", "off"], default: "on" },
        crate::rules::RuleDef { id: "combat.bleeding", label: "Bleeding", options: &["on", "off"], default: "on" },
        crate::rules::RuleDef { id: "combat.wounds", label: "Wounds on the body", options: &["off", "fantasy"], default: "off" },
    ];
    fn defs() -> Vec<SettingDef> {
        registry::all_defs(RULES)
    }
    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kyma-bundles-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn listed(name: &str, state: &str, builtin: bool) -> Listed {
        Listed { name: name.into(), version: "1".into(), for_mod: "combat".into(), place: name.into(), builtin, required: false, state: state.into(), extends: String::new(), needs: Vec::new(), provenance: String::new(), why: String::new() }
    }
    fn grounded() -> Manifest {
        Manifest {
            name: "Grounded duel".into(),
            version: "1".into(),
            mods: vec!["body".into(), "combat".into()],
            settings: [("combat.wounds", "fantasy"), ("combat.bleeding", "on"), ("combat.carry_over", "on")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_broken_bundle_is_listed_with_its_reason_never_dropped() {
        let d = dir("broken");
        for (n, t) in [("good", r#"{"name":"Good","version":"1"}"#), ("bad", "{not json"), ("nameless", r#"{"version":"1","name":"  "}"#)] {
            std::fs::create_dir_all(d.join(n)).unwrap();
            std::fs::write(d.join(n).join(FILE), t).unwrap();
        }
        let (all, broken) = installed(&d, vec![grounded()]);
        assert_eq!(all.iter().map(|i| i.manifest.name.as_str()).collect::<Vec<_>>(), ["Grounded duel", "Good"]);
        assert_eq!(broken.len(), 2, "{broken:?}");
        assert!(broken.iter().any(|b| b.place == "bad/bundle.json" && !b.why.is_empty()));
        assert!(broken.iter().any(|b| b.why == "it has no name"));
        // A folder with a manifest.json is a pack, not a bundle: the pack loader still sees it.
        std::fs::create_dir_all(d.join("kit")).unwrap();
        std::fs::write(d.join("kit").join("manifest.json"), r#"{"name":"kit"}"#).unwrap();
        assert_eq!(discover(&d).0.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn health_says_what_is_broken_and_why() {
        let m = Manifest {
            name: "Odd".into(),
            mods: vec!["combat".into(), "sorcery".into()],
            packs: vec![
                PackRef { name: "wwn".into(), version: "srd".into(), off: false },
                PackRef { name: "gone".into(), ..Default::default() },
                PackRef { name: "spicy".into(), ..Default::default() },
                PackRef { name: "off-pack".into(), ..Default::default() },
                PackRef { name: "set-aside".into(), off: true, ..Default::default() },
            ],
            settings: [("combat.wounds".to_string(), "bloody".to_string()), ("sorcery.mana".to_string(), "on".to_string()), ("content.adult".to_string(), "on".to_string())].into(),
            assets: vec![Asset { kind: "character".into(), file: "cards/a.json".into(), ..Default::default() }, Asset { kind: "dragon".into(), name: "Smaug".into(), ..Default::default() }],
            ..Default::default()
        };
        let packs = [
            Listed { version: "other".into(), ..listed("wwn", "loaded", true) },
            listed("spicy", "held back", false),
            listed("off-pack", "off", false),
        ];
        let d = dir("health");
        let h = health(&m, &["combat", "body"], &packs, &defs(), Some(&d));
        let why = |part: &str| h.problems.iter().find(|p| p.part == part).map(|p| (p.kind, p.why.clone()));
        assert_eq!(why("mod:sorcery").unwrap().0, "missing");
        assert_eq!(why("mod:combat"), None);
        assert!(why("pack:gone").unwrap().1.contains("isn't installed"));
        assert_eq!(why("pack:spicy").unwrap().0, "held back");
        assert_eq!(why("pack:off-pack").unwrap().0, "off");
        assert_eq!(why("pack:set-aside"), None, "a part switched off in the bundle isn't judged");
        assert!(why("pack:wwn").unwrap().1.contains("version srd"));
        assert!(why("setting:combat.wounds").unwrap().1.contains("fantasy"), "the bad value is explained");
        assert_eq!(why("setting:sorcery.mana").unwrap().0, "missing");
        assert!(why("setting:content.adult").unwrap().1.contains("never travel"));
        assert_eq!(why("asset:cards/a.json").unwrap().0, "missing");
        assert_eq!(why("asset:Smaug").unwrap().0, "broken");
        assert_eq!(h.needs_on, ["off-pack"]);
        assert!(!h.ok());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn applying_sets_the_bundle_level_and_a_session_override_wins() {
        let c = conn();
        let ds = defs();
        c.execute("INSERT INTO world_binding (session_id, world_id, version_seq, bound_at) VALUES ('s1','w1',1,'n')", []).unwrap();
        let copy = apply(&c, &ds, &grounded()).unwrap();
        registry::set_bundle(&c, "s1", Some(&copy.id)).unwrap();
        let wounds = registry::find(&ds, "combat.wounds").unwrap();
        let r = registry::resolve(&c, wounds, &registry::Ctx::of_session(&c, "s1"));
        assert_eq!((r.value.as_str(), r.source.as_str()), ("fantasy", format!("bundle:{}", copy.id).as_str()));
        assert_eq!(source_words(&c, &copy.id), "bundle Grounded duel");
        // A world's own value sits above the bundle's; the session's above both.
        registry::set(&c, wounds, Scope::World, "w1", Some("off"), "session").unwrap();
        assert_eq!(registry::resolve(&c, wounds, &registry::Ctx::of_session(&c, "s1")).value, "off");
        registry::set(&c, wounds, Scope::World, "w1", None, "session").unwrap();
        registry::set(&c, wounds, Scope::Session, "s1", Some("off"), "session").unwrap();
        assert_eq!(registry::resolve(&c, wounds, &registry::Ctx::of_session(&c, "s1")).source, "session");
        // Removing the bundle puts the values below it back.
        registry::set(&c, wounds, Scope::Session, "s1", None, "session").unwrap();
        registry::set_bundle(&c, "s1", None).unwrap();
        discard(&c, &copy.id).unwrap();
        let r = registry::resolve(&c, wounds, &registry::Ctx::of_session(&c, "s1"));
        assert_eq!((r.value.as_str(), r.source.as_str()), ("off", "default"), "back to the default, no trace of the bundle");
        assert!(get_copy(&c, &copy.id).is_none());
    }

    #[test]
    fn a_world_can_run_a_bundle_and_its_sessions_follow() {
        let c = conn();
        let ds = defs();
        c.execute("INSERT INTO world_binding (session_id, world_id, version_seq, bound_at) VALUES ('s1','w1',1,'n')", []).unwrap();
        let copy = apply(&c, &ds, &grounded()).unwrap();
        set_world(&c, "w1", Some(&copy.id)).unwrap();
        let wounds = registry::find(&ds, "combat.wounds").unwrap();
        assert_eq!(registry::resolve(&c, wounds, &registry::Ctx::of_session(&c, "s1")).value, "fantasy");
        assert_eq!(session_label(&c, "s1").unwrap().via, "world");
        // A session can run another one of its own.
        let plain = apply(&c, &ds, &Manifest { name: "Plain".into(), settings: [("combat.wounds".to_string(), "off".to_string())].into(), ..Default::default() }).unwrap();
        registry::set_bundle(&c, "s1", Some(&plain.id)).unwrap();
        assert_eq!(registry::resolve(&c, wounds, &registry::Ctx::of_session(&c, "s1")).value, "off");
        assert_eq!(session_label(&c, "s1").unwrap().name, "Plain");
    }

    #[test]
    fn a_copy_is_editable_and_knows_it_changed() {
        let c = conn();
        let ds = defs();
        let mut m = grounded();
        m.packs = vec![PackRef { name: "wwn".into(), version: "srd".into(), off: false }];
        m.settings.insert("combat.wounds".into(), "bloody".into()); // not a value the rule takes
        let copy = apply(&c, &ds, &m).unwrap();
        assert!(copy.held.contains_key("combat.wounds"), "an unusable value is kept aside, not lost");
        assert!(!changed(&c, &copy));
        assert!(current(&c, &copy).settings.contains_key("combat.wounds"));
        // Switch a pack off, add one, swap, and change a setting through the registry.
        set_on(&c, &copy.id, Part::Pack("wwn"), false).unwrap();
        assert!(changed(&c, &get_copy(&c, &copy.id).unwrap()));
        set_on(&c, &copy.id, Part::Pack("wwn"), true).unwrap();
        assert!(!changed(&c, &get_copy(&c, &copy.id).unwrap()), "put back, it is as applied again");
        add_pack(&c, &copy.id, "ironsworn", "classic").unwrap();
        swap_pack(&c, &copy.id, "wwn", "my-wwn", "2").unwrap();
        assert!(swap_pack(&c, &copy.id, "nope", "x", "").is_err());
        let now = get_copy(&c, &copy.id).unwrap();
        assert_eq!(now.manifest.packs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["my-wwn", "ironsworn"]);
        remove(&c, &copy.id, Part::Pack("ironsworn")).unwrap();
        assert!(remove(&c, &copy.id, Part::Pack("ironsworn")).is_err());
        need_mod(&c, &copy.id, "psychology", true).unwrap();
        let wounds = registry::find(&ds, "combat.wounds").unwrap();
        registry::set(&c, wounds, Scope::Bundle, &copy.id, Some("off"), "session").unwrap();
        assert_eq!(current(&c, &get_copy(&c, &copy.id).unwrap()).settings.get("combat.wounds").map(String::as_str), Some("off"));
    }

    #[test]
    fn saving_a_changed_copy_makes_a_new_bundle_with_a_parent() {
        let c = conn();
        let ds = defs();
        let d = dir("save");
        let g = grounded();
        let copy = apply(&c, &ds, &g).unwrap();
        let bleed = registry::find(&ds, "combat.bleeding").unwrap();
        registry::set(&c, bleed, Scope::Bundle, &copy.id, Some("off"), "session").unwrap();
        assert!(changed(&c, &get_copy(&c, &copy.id).unwrap()));
        let (saved, m, at) = save_as(&c, &copy.id, "Dry duel", &d).unwrap();
        assert_eq!(at, d.join("dry-duel"));
        assert_eq!(m.parent, Some(g.as_parent()), "the parent names the bundle it came from, with its hash");
        assert_eq!(m.settings.get("combat.bleeding").map(String::as_str), Some("off"));
        assert!(!changed(&c, &saved), "after saving, the copy stands on the new bundle");
        assert_eq!(lineage(&m), "Dry duel 1, a branch of Grounded duel 1");
        // It is now an installed bundle with the same bytes.
        let (all, broken) = installed(&d, vec![grounded()]);
        assert!(broken.is_empty());
        let found = all.iter().find(|i| i.manifest.name == "Dry duel").unwrap();
        assert_eq!(found.manifest, m);
        assert_eq!(found.manifest.hash(), saved.origin.unwrap().hash);
        // The same name again is refused, not overwritten; a second save under the parent's name bumps the version.
        assert!(save_as(&c, &copy.id, "Dry duel", &d).is_err());
        let again = apply(&c, &ds, &found.manifest).unwrap();
        let (_, m2, _) = save_as(&c, &again.id, "Dry duel", &d.join("elsewhere")).unwrap();
        assert_eq!((m2.version.as_str(), m2.parent.unwrap().version), ("2", "1".to_string()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn export_and_import_round_trip_the_manifest_byte_for_byte() {
        let (a, b, out) = (dir("exp-a"), dir("exp-b"), dir("exp-out"));
        // A bundle with a folder pack and a card file.
        std::fs::create_dir_all(a.join("my-pack")).unwrap();
        std::fs::write(a.join("my-pack").join("manifest.json"), r#"{"name":"my-pack","version":"3","for":"combat"}"#).unwrap();
        std::fs::write(a.join("my-pack").join("data.json"), "{}").unwrap();
        let m = Manifest {
            name: "Ash & Iron".into(),
            version: "2".into(),
            description: "A test".into(),
            provenance: "tests".into(),
            mods: vec!["combat".into()],
            packs: vec![PackRef { name: "my-pack".into(), version: "3".into(), off: false }, PackRef { name: "wwn".into(), version: "srd".into(), off: true }],
            settings: [("combat.wounds".to_string(), "fantasy".to_string())].into(),
            assets: vec![Asset { kind: "character".into(), file: "cards/a.json".into(), name: "Ash".into(), ..Default::default() }],
            parent: Some(Parent { name: "Grounded duel".into(), version: "1".into(), hash: "ab".into() }),
        };
        let src = dir("exp-src");
        std::fs::create_dir_all(src.join("cards")).unwrap();
        std::fs::write(src.join("cards").join("a.json"), r#"{"name":"Ash"}"#).unwrap();
        let packs = vec![listed("my-pack", "loaded", false), listed("wwn", "loaded", true)];
        let folder = export(&m, Some(&src), &a, &packs, &out).unwrap();
        assert_eq!(folder, out.join("ash-iron"));
        assert!(folder.join("packs/my-pack/manifest.json").is_file(), "its folder packs travel with it");
        assert!(!folder.join("packs/wwn").exists(), "a built-in pack is only named");
        assert!(export(&m, Some(&src), &a, &packs, &out).is_err(), "never over an existing folder");
        let (back, at) = import(&folder, &b).unwrap();
        assert_eq!(back, m);
        assert_eq!(std::fs::read(folder.join(FILE)).unwrap(), std::fs::read(at.join(FILE)).unwrap(), "byte-equal manifest");
        assert!(b.join("my-pack/data.json").is_file(), "its packs install beside the others");
        assert!(at.join("cards/a.json").is_file());
        assert!(!at.join("packs").exists());
        let (found, _) = discover(&b);
        assert_eq!(found[0].manifest.to_text(), m.to_text());
        assert!(import(&folder, &b).is_err(), "installing twice is refused");
        // The discovered pack loader still sees the pack, and nothing of the bundle.
        let (pk, _) = crate::packs::discover(&b);
        assert_eq!(pk.iter().map(|p| p.name().to_string()).collect::<Vec<_>>(), ["my-pack"]);
        for x in [a, b, out, src] {
            let _ = std::fs::remove_dir_all(x);
        }
    }

    /// The A2 bundle: folder slug `ambrel-arts` carrying a pack folder also called
    /// `ambrel-arts`. The pack used to be silently dropped by the bundle's own folder.
    fn ambrel_src(tag: &str, carried_pack: &str) -> (Manifest, PathBuf) {
        let src = dir(tag);
        std::fs::create_dir_all(src.join("packs").join(carried_pack)).unwrap();
        std::fs::write(src.join("packs").join(carried_pack).join("manifest.json"), format!(r#"{{"name":"{carried_pack}","version":"1","for":"combat"}}"#)).unwrap();
        std::fs::write(src.join("packs").join(carried_pack).join("data.json"), "{}").unwrap();
        std::fs::write(src.join("notes.md"), "read me").unwrap();
        let m = Manifest {
            name: "Ambrel Arts".into(),
            version: "1".into(),
            packs: vec![PackRef { name: carried_pack.into(), ..Default::default() }],
            ..Default::default()
        };
        std::fs::write(src.join(FILE), m.to_text()).unwrap();
        (m, src)
    }

    #[test]
    fn a_bundle_carrying_a_pack_named_like_itself_imports_whole_and_healthy() {
        let packs = dir("collide-ok");
        let (m, src) = ambrel_src("collide-ok-src", "ambrel-arts");
        let (back, at) = import(&src, &packs).unwrap();
        assert_eq!(back, m);
        assert_eq!(at, packs.join("bundle-ambrel-arts"), "the bundle folder keeps its own prefix");
        assert!(at.join(FILE).is_file() && at.join("notes.md").is_file());
        assert!(!at.join("packs").exists(), "carried packs install beside the others, not inside");
        assert!(packs.join("ambrel-arts/manifest.json").is_file(), "the identically-named pack is installed, not silently dropped");
        assert!(packs.join("ambrel-arts/data.json").is_file());
        assert!(!at.join("ambrel-arts").exists());
        // The bundle loader sees the bundle (by its bundle.json, whatever the folder is called) ...
        let (found, broken) = installed(&packs, vec![]);
        assert!(broken.is_empty(), "{broken:?}");
        assert_eq!(found.iter().map(|i| (i.manifest.name.as_str(), i.place.as_str())).collect::<Vec<_>>(), [("Ambrel Arts", "bundle-ambrel-arts")]);
        // ... and the pack loader sees the pack, once, without the bundle folder's name among them.
        let (pk, perr) = crate::packs::discover(&packs);
        assert!(perr.is_empty(), "{perr:?}");
        assert_eq!(pk.iter().map(|p| p.name().to_string()).collect::<Vec<_>>(), ["ambrel-arts"]);
        // The health line no longer says the pack isn't installed.
        let h = health(&m, &[], &[listed("ambrel-arts", "loaded", false)], &defs(), Some(&at));
        assert!(!h.problems.iter().any(|p| p.part == "pack:ambrel-arts"), "{:?}", h.problems);
        assert!(h.ok(), "{:?}", h.problems);
        // The re-import guard still refuses the second install.
        let again = import(&src, &packs).unwrap_err();
        assert!(again.contains("Ambrel Arts is already installed; remove it first or rename the bundle."), "{again}");
        for x in [packs, src] {
            let _ = std::fs::remove_dir_all(x);
        }
    }

    #[test]
    fn a_collided_import_is_refused_in_words_with_nothing_half_imported() {
        // Someone else's folder already sits on the bundle's prefixed place: refuse in words.
        let packs = dir("collide-taken");
        let (m, src) = ambrel_src("collide-taken-src", "ambrel-arts");
        std::fs::create_dir_all(packs.join("bundle-ambrel-arts")).unwrap();
        std::fs::write(packs.join("bundle-ambrel-arts").join("manifest.json"), r#"{"name":"bundle-ambrel-arts","version":"1","for":"combat"}"#).unwrap();
        let err = import(&src, &packs).unwrap_err();
        assert!(err.contains("bundle-ambrel-arts") && err.contains("rename the bundle or remove that folder"), "{err}");
        assert!(!packs.join("ambrel-arts").exists(), "refused before copying: nothing half-imported");
        assert_eq!(std::fs::read_dir(&packs).unwrap().count(), 1, "only the pre-existing folder is there");
        // A bundle that carries a pack claiming its own bundle folder's place is refused likewise.
        let packs2 = dir("collide-carried");
        let (_, src2) = ambrel_src("collide-carried-src", "bundle-ambrel-arts");
        let err2 = import(&src2, &packs2).unwrap_err();
        assert!(err2.contains("carries a pack called bundle-ambrel-arts") && err2.contains("Rename that pack before importing"), "{err2}");
        assert_eq!(std::fs::read_dir(&packs2).unwrap().count(), 0, "nothing half-imported");
        // An old-style (pre-prefix) install of the same bundle is still recognised as already installed.
        let packs3 = dir("collide-legacy");
        std::fs::create_dir_all(packs3.join("ambrel-arts")).unwrap();
        std::fs::write(packs3.join("ambrel-arts").join(FILE), m.to_text()).unwrap();
        let err3 = import(&src, &packs3).unwrap_err();
        assert!(err3.contains("Ambrel Arts is already installed; remove it first or rename the bundle."), "{err3}");
        assert!(!packs3.join("bundle-ambrel-arts").exists());
        for x in [packs, packs2, packs3, src, src2] {
            let _ = std::fs::remove_dir_all(x);
        }
    }

    #[test]
    fn a_branch_of_a_session_gets_its_own_copy() {
        let c = conn();
        let ds = defs();
        let copy = apply(&c, &ds, &grounded()).unwrap();
        registry::set_bundle(&c, "s1", Some(&copy.id)).unwrap();
        registry::carry(&c, "s1", "s2").unwrap();
        let theirs = registry::bundle_of(&c, "s2").unwrap();
        assert_ne!(theirs, copy.id, "editing the branch's bundle leaves the original alone");
        assert_eq!(label_of(&c, &theirs, "session").unwrap().name, "Grounded duel");
        let bleed = registry::find(&ds, "combat.bleeding").unwrap();
        registry::set(&c, bleed, Scope::Bundle, &theirs, Some("off"), "session").unwrap();
        assert_eq!(registry::resolve(&c, bleed, &registry::Ctx::of_session(&c, "s1")).value, "on");
        assert!(label_of(&c, &theirs, "session").unwrap().changed);
    }
}
