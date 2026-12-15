//! Content (Final VM Run slice 2): mods, packs and bundles as the one Content
//! screen and the session list see them. The engine owns the formats and the
//! rules (`engine::bundles`, `engine::packs`); this is the app side that knows
//! which mods are compiled in, which bundles ship with the app, and how to
//! bring a bundle's starter characters and world into the library.
//!
//! Four words, in the order the screen teaches them: a **mod** is rules and
//! their switches, compiled in; a **pack** is content (and saved settings) for
//! a mod, loaded from a folder; a **bundle** is mods, packs and settings shipped
//! together; a **plugin** lives outside the engine and is not managed here.

use std::path::Path;

use rusqlite::Connection;
use serde::Serialize;

use crate::bundles::{self, Applied, Asset, Broken, Health, Installed, Manifest, Parent};
use crate::packs::{Listed, Report};
use crate::registry::{self, SettingDef};

/// The bundles that ship with the app. Grounded duel is the first (Erah 11-04).
pub fn builtin_bundles() -> Vec<Manifest> {
    let preset = crate::mods::PRESETS.iter().find(|p| p.id == "grounded-duel");
    vec![Manifest {
        name: "Grounded duel".into(),
        version: "1".into(),
        description: "A one-on-one fight where wounds land on the body, open wounds bleed, and health carries over.".into(),
        provenance: "Kyma, built in".into(),
        mods: vec!["body".into(), "combat".into()],
        packs: Vec::new(),
        settings: preset.map(|p| p.sets.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()).unwrap_or_default(),
        assets: Vec::new(),
        parent: None,
    }]
}

pub fn defs() -> Vec<SettingDef> {
    registry::all_defs(&crate::mods::rule_defs())
}

fn mod_ids() -> Vec<&'static str> {
    crate::mods::ALL.iter().map(|m| m.id()).collect()
}

fn about(id: &str) -> &'static str {
    match id {
        "dice" => "Rolls for attempts: the table rolls, the model only describes what happened.",
        "body" => "Keeps bodies as state: posture, contact, what is worn and held, checked by rules before the story may say it.",
        "combat" => "Fights in rounds: declared moves, hit points, wounds on the body, bleeding.",
        "psychology" => "Reads how characters feel and what they will and won't do.",
        "trackers" => "Keeps the story's running numbers (a treasury, popularity, how two people stand, hunger) as state; a pack says which exist, and changes go through the same checks as everything else.",
        _ => "",
    }
}

/// One compiled-in mod as the Mods tab shows it.
#[derive(Debug, Clone, Serialize)]
pub struct ModRow {
    pub id: String,
    pub about: String,
    pub needs: Vec<String>,
    /// Table rules it declares (setting ids).
    pub rules: Vec<String>,
    /// Packs (by name) that are for it.
    pub packs: Vec<String>,
    pub bundles: Vec<String>,
}

pub fn mod_rows(packs: &[Listed], bundles: &[Manifest]) -> Vec<ModRow> {
    let rules = crate::mods::rule_defs();
    crate::mods::ALL
        .iter()
        .map(|m| {
            let id = m.id();
            ModRow {
                id: id.into(),
                about: about(id).into(),
                needs: m.needs().iter().map(|s| s.to_string()).collect(),
                rules: rules.iter().filter(|r| r.id.split('.').next() == Some(id)).map(|r| r.id.to_string()).collect(),
                packs: packs.iter().filter(|p| p.for_mod == id).map(|p| p.name.clone()).collect(),
                bundles: bundles.iter().filter(|b| b.mods.iter().any(|x| x == id)).map(|b| b.name.clone()).collect(),
            }
        })
        .collect()
}

/// An installed bundle with its health, for the Bundles tab.
#[derive(Debug, Clone, Serialize)]
pub struct BundleRow {
    #[serde(flatten)]
    pub manifest: Manifest,
    pub hash: String,
    pub place: String,
    pub builtin: bool,
    pub lineage: String,
    pub health: Health,
}

/// Where a copy is applied.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Placement {
    /// `session` or `world`.
    pub kind: &'static str,
    pub id: String,
    pub name: String,
}

/// An applied copy: the cartridge in the slot.
#[derive(Debug, Clone, Serialize)]
pub struct AppliedRow {
    pub id: String,
    pub origin: Option<Parent>,
    /// The parts and settings it holds now.
    pub manifest: Manifest,
    pub changed: bool,
    pub health: Health,
    pub placed: Vec<Placement>,
    pub lineage: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub dir: String,
    pub mods: Vec<ModRow>,
    pub packs: Report,
    pub bundles: Vec<BundleRow>,
    /// Bundle folders that couldn't be read, with the reason.
    pub broken: Vec<Broken>,
    pub applied: Vec<AppliedRow>,
}

fn placements(conn: &Connection, copy_id: &str) -> Vec<Placement> {
    let mut out = Vec::new();
    let mut ask = |sql: &str, prefix: &str, kind: &'static str, name: &dyn Fn(&str) -> String| {
        if let Ok(mut st) = conn.prepare(sql) {
            if let Ok(rows) = st.query_map([copy_id], |r| r.get::<_, String>(0)) {
                for k in rows.flatten() {
                    let id = k[prefix.len()..].to_string();
                    out.push(Placement { kind, name: name(&id), id });
                }
            }
        }
    };
    ask("SELECT key FROM kyma_setting WHERE key LIKE 'session.bundle.%' AND value = ?1", "session.bundle.", "session", &|id| {
        conn.query_row("SELECT title FROM chat_session WHERE id = ?1", [id], |r| r.get::<_, String>(0)).unwrap_or_else(|_| id.to_string())
    });
    ask("SELECT key FROM kyma_setting WHERE key LIKE 'bundle.world.%' AND value = ?1", "bundle.world.", "world", &|id| {
        conn.query_row("SELECT name FROM world WHERE id = ?1", [id], |r| r.get::<_, String>(0)).unwrap_or_else(|_| id.to_string())
    });
    out
}

fn row_of(conn: &Connection, c: &Applied, report: &Report, defs: &[SettingDef]) -> AppliedRow {
    let m = bundles::current(conn, c);
    AppliedRow {
        id: c.id.clone(),
        origin: c.origin.clone(),
        health: bundles::health(&m, &mod_ids(), &report.packs, defs, None),
        changed: bundles::changed(conn, c),
        placed: placements(conn, &c.id),
        lineage: bundles::lineage(&m),
        manifest: m,
    }
}

/// Everything the Content screen shows.
pub fn view(conn: &Connection, dir: &Path, report: Report) -> View {
    let ds = defs();
    let (installed, broken) = bundles::installed(dir, builtin_bundles());
    let ids = mod_ids();
    let rows: Vec<BundleRow> = installed
        .iter()
        .map(|i| BundleRow {
            hash: i.manifest.hash(),
            place: i.place.clone(),
            builtin: i.builtin,
            lineage: bundles::lineage(&i.manifest),
            health: bundles::health(&i.manifest, &ids, &report.packs, &ds, i.dir.as_deref()),
            manifest: i.manifest.clone(),
        })
        .collect();
    let applied = bundles::copies(conn).iter().map(|c| row_of(conn, c, &report, &ds)).collect();
    let manifests: Vec<Manifest> = installed.into_iter().map(|i| i.manifest).collect();
    View { dir: dir.to_string_lossy().to_string(), mods: mod_rows(&report.packs, &manifests), packs: report, bundles: rows, broken, applied }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Session(String),
    World(String),
}

impl Target {
    pub fn parse(kind: &str, id: &str) -> Result<Target, String> {
        match kind {
            "session" => Ok(Target::Session(id.into())),
            "world" => Ok(Target::World(id.into())),
            o => Err(format!("A bundle can run in a session or a world, not a {o}.")),
        }
    }
    fn current(&self, conn: &Connection) -> Option<String> {
        match self {
            Target::Session(s) => registry::bundle_of(conn, s),
            Target::World(w) => bundles::of_world(conn, w),
        }
    }
    fn set(&self, conn: &Connection, copy: Option<&str>) -> Result<(), String> {
        match self {
            Target::Session(s) => registry::set_bundle(conn, s, copy),
            Target::World(w) => bundles::set_world(conn, w, copy),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Applying {
    pub copy: String,
    pub name: String,
    pub health: Health,
    pub line: String,
}

/// Find an installed bundle by name (or place when two share a name).
pub fn find<'a>(all: &'a [Installed], which: &str) -> Result<&'a Installed, String> {
    all.iter()
        .find(|i| i.place == which)
        .or_else(|| all.iter().find(|i| i.manifest.name == which))
        .ok_or_else(|| format!("There's no bundle called {which} here."))
}

/// Put a bundle on a session or a world. Never blocks on a broken part: the health
/// comes back with it. A target already running an edited bundle is refused until
/// the person saves it as a bundle or says to discard it.
pub fn apply_to(conn: &Connection, dir: &Path, report: &Report, target: &Target, which: &str, discard_edits: bool) -> Result<Applying, String> {
    let ds = defs();
    let (all, _) = bundles::installed(dir, builtin_bundles());
    let b = find(&all, which)?;
    if let Some(old) = target.current(conn) {
        if let Some(c) = bundles::get_copy(conn, &old) {
            if bundles::changed(conn, &c) && !discard_edits {
                return Err(format!("This already runs an edited {}. Save it as a bundle first, or choose to discard the edits.", c.manifest.name));
            }
        }
        bundles::discard(conn, &old)?;
    }
    let copy = bundles::apply(conn, &ds, &b.manifest)?;
    target.set(conn, Some(&copy.id))?;
    let health = bundles::health(&bundles::current(conn, &copy), &mod_ids(), &report.packs, &ds, b.dir.as_deref());
    let line = format!(
        "{} now runs {}{}",
        match target {
            Target::Session(_) => "this session",
            Target::World(_) => "this world",
        },
        b.manifest.name,
        if health.ok() { String::new() } else { format!("; {} part(s) need attention", health.problems.iter().filter(|p| p.kind != "note").count()) }
    );
    Ok(Applying { copy: copy.id, name: b.manifest.name.clone(), health, line })
}

/// Take the bundle off a session or a world; the values below it show again.
/// An edited copy is kept unless the person says to discard it.
pub fn remove_from(conn: &Connection, target: &Target, discard_edits: bool) -> Result<String, String> {
    let Some(old) = target.current(conn) else { return Err("Nothing is running here.".into()) };
    let name = match bundles::get_copy(conn, &old) {
        Some(c) => {
            if bundles::changed(conn, &c) && !discard_edits {
                return Err(format!("This runs an edited {}. Save it as a bundle first, or choose to discard the edits.", c.manifest.name));
            }
            c.manifest.name
        }
        None => String::new(),
    };
    target.set(conn, None)?;
    bundles::discard(conn, &old)?;
    Ok(name)
}

/// What bringing a bundle's starter characters and world in did.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AssetsDone {
    pub characters: Vec<String>,
    pub worlds: Vec<String>,
    pub problems: Vec<String>,
}

/// Import the copy's starter characters (a card file each) and worlds (a name,
/// a center, and optionally a lorebook file), reading the files from `dir`, the
/// folder of the bundle it came from. Parts switched off are left alone.
pub fn import_assets(conn: &Connection, c: &Applied, dir: &Path) -> AssetsDone {
    let mut out = AssetsDone::default();
    let assets: Vec<Asset> = c.manifest.assets.iter().filter(|a| !a.off).cloned().collect();
    for a in assets {
        let file = dir.join(&a.file);
        match a.kind.as_str() {
            "character" => match crate::library::parse_file(&file).and_then(|p| crate::library::import_parsed(conn, vec![p], None)) {
                Ok(r) => out.characters.extend(r.added.into_iter().chain(r.unchanged).map(|n| n.name)),
                Err(e) => out.problems.push(format!("{}: {e}", a.file)),
            },
            "world" => {
                let name = if a.name.is_empty() { "A world from a bundle".to_string() } else { a.name.clone() };
                match crate::world::new_world(conn, &name, &a.center) {
                    Ok(w) => {
                        if !a.file.is_empty() {
                            match std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())).and_then(|v: serde_json::Value| crate::world::import_lorebook(conn, &w.id, &v, &a.file)) {
                                Ok(_) => {}
                                Err(e) => out.problems.push(format!("{}: {e}", a.file)),
                            }
                        }
                        out.worlds.push(w.name);
                    }
                    Err(e) => out.problems.push(format!("{name}: {e}")),
                }
            }
            o => out.problems.push(format!("{o} isn't a kind of asset Kyma knows")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&c).unwrap();
        c
    }
    fn report() -> Report {
        crate::packs::load(crate::mods::ALL, crate::app_packs::builtin(), &[], &[], false)
    }
    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("kyma-content-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn grounded_duel_is_built_in_and_applies_with_its_source_shown() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let g = &builtin_bundles()[0];
        assert_eq!(g.settings.get("combat.wounds").map(String::as_str), Some("fantasy"));
        assert_eq!(g.settings.get("combat.bleeding").map(String::as_str), Some("on"));
        assert_eq!(g.settings.get("combat.carry_over").map(String::as_str), Some("on"));
        let c = conn();
        let d = dir("grounded");
        c.execute("INSERT INTO world_binding (session_id, world_id, version_seq, bound_at) VALUES ('s1','w1',1,'n')", []).unwrap();
        let a = apply_to(&c, &d, &report(), &Target::Session("s1".into()), "Grounded duel", false).unwrap();
        assert!(a.health.ok(), "{:?}", a.health);
        let ds = defs();
        assert_eq!(registry::describe(&c, &ds, "s1", "combat.wounds"), "combat.wounds: fantasy (from bundle Grounded duel)");
        // The wounds rule the fight reads is the same value.
        assert_eq!(crate::mods::combat::rule(&c, "s1", "combat.wounds"), "fantasy");
        // A session override wins; clearing it shows the bundle again; removing the bundle restores the level below.
        registry::set(&c, registry::find(&ds, "combat.wounds").unwrap(), registry::Scope::Session, "s1", Some("off"), "session").unwrap();
        assert_eq!(registry::describe(&c, &ds, "s1", "combat.wounds"), "combat.wounds: off (from this session)");
        registry::set(&c, registry::find(&ds, "combat.wounds").unwrap(), registry::Scope::Session, "s1", None, "session").unwrap();
        assert_eq!(remove_from(&c, &Target::Session("s1".into()), false).unwrap(), "Grounded duel");
        assert_eq!(registry::describe(&c, &ds, "s1", "combat.wounds"), "combat.wounds: off (from default)");
        assert!(bundles::session_label(&c, "s1").is_none());
    }

    #[test]
    fn an_edited_bundle_is_not_thrown_away_by_a_swap_or_a_removal() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let c = conn();
        let d = dir("edited");
        let (r, ds) = (report(), defs());
        let t = Target::Session("s1".into());
        let a = apply_to(&c, &d, &r, &t, "Grounded duel", false).unwrap();
        registry::set(&c, registry::find(&ds, "combat.bleeding").unwrap(), registry::Scope::Bundle, &a.copy, Some("off"), "session").unwrap();
        assert!(bundles::session_label(&c, "s1").unwrap().changed);
        assert!(remove_from(&c, &t, false).unwrap_err().contains("Save it as a bundle first"));
        assert!(apply_to(&c, &d, &r, &t, "Grounded duel", false).is_err());
        // Saving it as a bundle makes a branch with a parent, and then the session's row shows the branch.
        let (_, m, _) = bundles::save_as(&c, &a.copy, "Dry duel", &d).unwrap();
        assert_eq!(m.parent.as_ref().map(|p| p.name.as_str()), Some("Grounded duel"));
        let l = bundles::session_label(&c, "s1").unwrap();
        assert_eq!((l.name.as_str(), l.branch_of.as_deref(), l.changed), ("Dry duel", Some("Grounded duel 1"), false));
        // Now it can be swapped for the original.
        let b = apply_to(&c, &d, &r, &t, "Grounded duel", false).unwrap();
        assert_ne!(b.copy, a.copy);
        assert_eq!(registry::describe(&c, &ds, "s1", "combat.bleeding"), "combat.bleeding: on (from bundle Grounded duel)");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_content_view_lists_mods_packs_bundles_and_the_broken() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let c = conn();
        let d = dir("view");
        std::fs::create_dir_all(d.join("lost")).unwrap();
        std::fs::write(d.join("lost").join("bundle.json"), r#"{"name":"Lost","version":"1","mods":["sorcery"],"packs":[{"name":"nowhere"}],"settings":{"combat.wounds":"fantasy"}}"#).unwrap();
        std::fs::create_dir_all(d.join("torn")).unwrap();
        std::fs::write(d.join("torn").join("bundle.json"), "{").unwrap();
        let v = view(&c, &d, report());
        assert_eq!(v.mods.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["dice", "trackers", "powers", "body", "combat", "psychology"]);
        let combat = v.mods.iter().find(|m| m.id == "combat").unwrap();
        assert!(combat.rules.iter().any(|r| r == "combat.wounds") && combat.packs.contains(&"wwn".to_string()) && combat.bundles.contains(&"Grounded duel".to_string()));
        assert_eq!(v.bundles.len(), 2);
        let lost = v.bundles.iter().find(|b| b.manifest.name == "Lost").unwrap();
        let parts: Vec<&str> = lost.health.problems.iter().map(|p| p.part.as_str()).collect();
        assert_eq!(parts, ["mod:sorcery", "pack:nowhere"]);
        assert_eq!(v.broken.len(), 1, "the torn one is listed with its reason");
        // A broken bundle still applies: nothing blocks, the health comes with it.
        let a = apply_to(&c, &d, &report(), &Target::World("w1".into()), "Lost", false).unwrap();
        assert!(!a.health.ok() && a.line.contains("need attention"));
        assert_eq!(crate::mods::combat::rule(&c, "none", "combat.wounds"), "off", "an unrelated session is untouched");
        let v = view(&c, &d, report());
        assert_eq!(v.applied.len(), 1);
        assert_eq!(v.applied[0].placed, [Placement { kind: "world", id: "w1".into(), name: "w1".into() }]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_bundle_brings_its_starter_characters_and_world() {
        let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
        let c = conn();
        let d = dir("assets");
        let b = d.join("starter");
        std::fs::create_dir_all(b.join("cards")).unwrap();
        std::fs::write(b.join("cards").join("vey.json"), r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"Vey","description":"A bell-founder's apprentice.","personality":"","scenario":"","first_mes":"Hello.","mes_example":""}}"#).unwrap();
        std::fs::write(b.join("lore.json"), r#"{"name":"Ambrel","entries":{"0":{"uid":0,"key":["bell"],"content":"The bells ring the hours.","comment":"Bells"}}}"#).unwrap();
        let m = Manifest {
            name: "Starter".into(),
            version: "1".into(),
            assets: vec![
                Asset { kind: "character".into(), file: "cards/vey.json".into(), name: "Vey".into(), ..Default::default() },
                Asset { kind: "world".into(), file: "lore.json".into(), name: "Ambrel".into(), center: "A kingdom of bells".into(), ..Default::default() },
                Asset { kind: "character".into(), file: "cards/off.json".into(), off: true, ..Default::default() },
            ],
            ..Default::default()
        };
        std::fs::write(b.join("bundle.json"), m.to_text()).unwrap();
        let a = apply_to(&c, &d, &report(), &Target::World("w1".into()), "Starter", false).unwrap();
        assert!(a.health.ok(), "{:?}", a.health);
        let copy = bundles::get_copy(&c, &a.copy).unwrap();
        let done = import_assets(&c, &copy, &b);
        assert!(done.problems.is_empty(), "{:?}", done.problems);
        assert_eq!((done.characters, done.worlds), (vec!["Vey".to_string()], vec!["Ambrel".to_string()]));
        let _ = std::fs::remove_dir_all(&d);
    }
}
