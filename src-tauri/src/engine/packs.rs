//! The pack loader (D-178, split S5). Packs are data that load at run time;
//! mods are compiled in (D-175). The engine finds packs only where the host
//! tells it to look, reads each one's manifest (what it is, which mod it is
//! for, the pack it extends, the mods it needs), drops the ones switched off
//! or missing what they need, and hands the rest to the mod each is for. The
//! mod reads its packs' contents; the engine never does.
//!
//! Where packs come from:
//! - built in: each mod's own default packs (`Mod::builtin_packs`) and the
//!   app's (the host passes them);
//! - a folder the host gives: one folder per pack with a `manifest.json`
//!   (`<packs>/<id>/`), and loose pack files in the folder and in its `body/`
//!   folder (a JSON file with `extends` is a pack; anything else is left alone,
//!   so the folder can be shared with cards and assets).
//!
//! Which packs are on is chosen per app (D-178): `packs.off` in the engine's
//! settings lists the ones switched off. A pack a mod can't run without
//! (`required`) can't be switched off.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::gate::Mod;

/// What a pack says about itself. A loose pack file is its own manifest
/// (`name`, `version`, `extends`); a pack folder has a `manifest.json`.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct Manifest {
    #[serde(alias = "id")]
    pub name: String,
    #[serde(default)]
    pub version: String,
    /// The mod that reads it. Left out, it is the mod of the pack it extends.
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub for_mod: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
    /// Mods it needs loaded besides the one it is for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    #[serde(default)]
    pub provenance: String,
    /// A pack folder's data files; left out, every other JSON file in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Origin {
    /// Compiled into the app (a mod's default, or the app's own).
    Builtin,
    /// Read from a folder: where, relative to the folder the host gave.
    Folder(String),
}

/// A pack found, before any mod has read it.
#[derive(Debug, Clone)]
pub struct Found {
    pub manifest: Manifest,
    pub origin: Origin,
    /// Its mod can't run without it, so it can't be switched off.
    pub required: bool,
    /// Its data files: (file name, text).
    pub texts: Vec<(String, String)>,
}

impl Found {
    /// A built-in pack: its manifest, whether its mod needs it, its files.
    pub fn builtin(manifest: Manifest, required: bool, texts: &[(&str, &str)]) -> Found {
        Found { manifest, origin: Origin::Builtin, required, texts: texts.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect() }
    }

    pub fn name(&self) -> &str {
        &self.manifest.name
    }

    /// Where it came from, in words: "built in", or the file or folder.
    pub fn place(&self) -> String {
        match &self.origin {
            Origin::Builtin => "built in".into(),
            Origin::Folder(f) => f.clone(),
        }
    }
}

/// What a mod did with the packs handed to it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Taken {
    pub loaded: Vec<String>,
    /// Gated packs left out because gated content is switched off.
    pub held_back: Vec<String>,
    pub errors: Vec<String>,
    /// Notes: names a pack leans on another pack for, parts it carries that aren't read.
    pub warnings: Vec<String>,
}

impl Taken {
    fn join(&mut self, o: Taken) {
        self.loaded.extend(o.loaded);
        self.held_back.extend(o.held_back);
        self.errors.extend(o.errors);
        self.warnings.extend(o.warnings);
    }
}

/// One pack as Settings lists it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Listed {
    pub name: String,
    pub version: String,
    /// The mod that reads it; "" for data no loaded mod reads yet.
    pub for_mod: String,
    pub place: String,
    pub builtin: bool,
    pub required: bool,
    /// loaded | off | held back | problem | unread
    pub state: String,
    /// The pack it builds on, the mods it needs besides its own, and where it says it came from.
    pub extends: String,
    pub needs: Vec<String>,
    pub provenance: String,
    /// Why it isn't loaded, in words: off here, held back while gated content is off, or what went wrong.
    pub why: String,
}

/// Every pack the loader saw and what came of it: the `Taken` totals, and
/// one row per pack for Settings.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    pub loaded: Vec<String>,
    pub held_back: Vec<String>,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    /// Switched off in Settings.
    pub off: Vec<String>,
    pub packs: Vec<Listed>,
}

/// A pack file read loose: it is a pack only when it says what it extends.
fn loose(file: String, text: String) -> Option<Found> {
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("extends")?;
    let manifest: Manifest = serde_json::from_value(v).unwrap_or_default();
    Some(Found { manifest, origin: Origin::Folder(file.clone()), required: false, texts: vec![(file, text)] })
}

/// The packs in a folder the host gave: loose pack files in it and in its
/// `body/` folder, then one pack per folder that holds a `manifest.json`.
/// Files that can't be read are problems; JSON that isn't a pack is passed over.
pub fn discover(dir: &std::path::Path) -> (Vec<Found>, Vec<String>) {
    let json_in = |d: &std::path::Path| -> Vec<std::path::PathBuf> {
        std::fs::read_dir(d)
            .map(|es| es.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "json")).collect())
            .unwrap_or_default()
    };
    let rel = |f: &std::path::Path| f.strip_prefix(dir).unwrap_or(f).to_string_lossy().to_string();
    let mut files = json_in(dir);
    if dir.file_name().is_none_or(|n| n != "body") {
        files.extend(json_in(&dir.join("body")));
    }
    files.sort();
    let (mut found, mut errors) = (Vec::new(), Vec::new());
    for f in files {
        match std::fs::read_to_string(&f) {
            Err(e) => errors.push(format!("{}: {e}", rel(&f))),
            Ok(t) => found.extend(loose(rel(&f), t)),
        }
    }
    let mut folders: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map(|es| es.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.join("manifest.json").is_file()).collect())
        .unwrap_or_default();
    folders.sort();
    for d in folders {
        let at = rel(&d);
        let manifest: Manifest = match std::fs::read_to_string(d.join("manifest.json")).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
            Ok(m) => m,
            Err(e) => {
                errors.push(format!("{at}/manifest.json: {e}"));
                continue;
            }
        };
        let mut names: Vec<String> = if manifest.files.is_empty() {
            json_in(&d).iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).filter(|n| n != "manifest.json").collect()
        } else {
            manifest.files.clone()
        };
        names.sort();
        let mut texts = Vec::new();
        for n in names {
            match std::fs::read_to_string(d.join(&n)) {
                Ok(t) => texts.push((format!("{at}/{n}"), t)),
                Err(e) => errors.push(format!("{at}/{n}: {e}")),
            }
        }
        found.push(Found { manifest, origin: Origin::Folder(at), required: false, texts });
    }
    (found, errors)
}

/// The packs switched off in this app (D-178: chosen per app).
pub fn off(conn: &Connection) -> Vec<String> {
    crate::engine::settings::get(conn, "packs.off").and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

/// Switch a pack on or off for this app.
pub fn set_on(conn: &Connection, name: &str, on: bool) -> Result<Vec<String>, String> {
    let mut list = off(conn);
    list.retain(|n| n != name);
    if !on {
        list.push(name.to_string());
        list.sort();
    }
    crate::engine::settings::set(conn, "packs.off", &serde_json::to_string(&list).map_err(|e| e.to_string())?)?;
    Ok(list)
}

/// The mod a pack is for: its own word, else the mod of the pack it extends.
fn mod_of(p: &Found, all: &[Found]) -> Option<String> {
    if let Some(m) = &p.manifest.for_mod {
        return Some(m.clone());
    }
    let mut at = p;
    for _ in 0..8 {
        let base = all.iter().find(|q| Some(&q.manifest.name) == at.manifest.extends.as_ref())?;
        if let Some(m) = &base.manifest.for_mod {
            return Some(m.clone());
        }
        at = base;
    }
    None
}

/// Find, filter and hand out every pack. `app` are the app's own built-in
/// packs; `dirs` the folders the host reads; `off` the packs switched off;
/// `gated_on` whether gated content is allowed (a mod holds gated packs back
/// otherwise). Each mod gets its packs in the order found, built-in first.
pub fn load(mods: &[&dyn Mod], app: Vec<Found>, dirs: &[std::path::PathBuf], off: &[String], gated_on: bool) -> Report {
    let mut all: Vec<Found> = mods.iter().flat_map(|m| m.builtin_packs()).chain(app).collect();
    let mut report = Report::default();
    for d in dirs {
        let (found, errors) = discover(d);
        all.extend(found);
        report.errors.extend(errors);
    }
    let ids: Vec<&str> = mods.iter().map(|m| m.id()).collect();
    let mut given: Vec<(&dyn Mod, Vec<&Found>)> = mods.iter().map(|m| (*m, Vec::new())).collect();
    let mut rows: Vec<(usize, Listed)> = Vec::new();
    for (i, p) in all.iter().enumerate() {
        let target = mod_of(p, &all);
        let row = |state: &str| Listed {
            name: p.name().to_string(),
            version: p.manifest.version.clone(),
            for_mod: target.clone().unwrap_or_default(),
            place: p.place(),
            builtin: p.origin == Origin::Builtin,
            required: p.required,
            state: state.to_string(),
            extends: p.manifest.extends.clone().unwrap_or_default(),
            needs: p.manifest.needs.clone(),
            provenance: p.manifest.provenance.clone(),
            why: String::new(),
        };
        if !p.required && off.iter().any(|o| o == p.name()) {
            report.off.push(p.name().to_string());
            rows.push((i, row("off")));
            continue;
        }
        let Some(target) = target.clone() else {
            // Data no mod reads (yet): listed, never an error. A folder pack
            // that names nothing Kyma knows is a problem, said plainly.
            if p.origin == Origin::Builtin {
                rows.push((i, row("unread")));
            } else {
                let extends = p.manifest.extends.as_deref().unwrap_or("nothing");
                report.errors.push(format!("{}: {} extends {extends}, which is no pack Kyma has", p.place(), p.name()));
                rows.push((i, row("problem")));
            }
            continue;
        };
        if !ids.contains(&target.as_str()) {
            if p.origin == Origin::Builtin {
                rows.push((i, row("unread")));
            } else {
                report.errors.push(format!("{}: {} is for the {target} mod, which this app doesn't load", p.place(), p.name()));
                rows.push((i, row("problem")));
            }
            continue;
        }
        if let Some(n) = p.manifest.needs.iter().find(|n| !ids.contains(&n.as_str())) {
            report.errors.push(format!("{}: {} needs the {n} mod, which this app doesn't load", p.place(), p.name()));
            rows.push((i, row("problem")));
            continue;
        }
        if let Some((_, v)) = given.iter_mut().find(|(m, _)| m.id() == target) {
            v.push(p);
        }
        rows.push((i, row("")));
    }
    let mut taken = Taken::default();
    for (m, packs) in &given {
        if !packs.is_empty() {
            taken.join(m.take_packs(packs, gated_on));
        }
    }
    for (_, r) in rows.iter_mut().filter(|(_, r)| r.state.is_empty()) {
        r.state = if taken.loaded.contains(&r.name) {
            "loaded"
        } else if taken.held_back.contains(&r.name) {
            "held back"
        } else if taken.errors.iter().any(|e| e.starts_with(&r.place)) {
            "problem"
        } else {
            // Given to its mod, which doesn't read packs of this kind yet.
            "unread"
        }
        .into();
    }
    report.loaded = taken.loaded;
    report.held_back = taken.held_back;
    report.errors.extend(taken.errors);
    report.warnings = taken.warnings;
    report.packs = rows.into_iter().map(|(_, r)| r).collect();
    for r in report.packs.iter_mut() {
        r.why = match r.state.as_str() {
            "off" => "switched off in this app".to_string(),
            "held back" => "held back while gated content is off".to_string(),
            "problem" => report.errors.iter().find(|e| e.starts_with(&r.place)).cloned().unwrap_or_else(|| "it didn't load".into()),
            "unread" if !r.builtin || r.for_mod.is_empty() => "no mod reads packs of this kind yet".to_string(),
            "unread" => "its mod doesn't read packs of this kind yet".to_string(),
            _ => String::new(),
        };
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mod for the engine's own tests, with one default pack it can't run without.
    struct Toy;
    impl Mod for Toy {
        fn id(&self) -> &'static str {
            "toy"
        }
        fn builtin_packs(&self) -> Vec<Found> {
            vec![Found::builtin(Manifest { name: "toy-base".into(), version: "1".into(), for_mod: Some("toy".into()), ..Default::default() }, true, &[("toy.json", "{}")])]
        }
        fn take_packs(&self, packs: &[&Found], gated_on: bool) -> Taken {
            let mut t = Taken::default();
            for p in packs {
                if p.texts.iter().any(|(_, x)| x.contains("\"gated\"")) && !gated_on {
                    t.held_back.push(p.name().into());
                } else {
                    t.loaded.push(p.name().into());
                }
            }
            t
        }
    }

    fn folder(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("kyma-packs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn packs_go_to_the_mod_they_extend_or_name() {
        let d = folder("route");
        std::fs::write(d.join("loose.json"), r#"{"name":"loose","extends":"toy-base"}"#).unwrap();
        std::fs::create_dir_all(d.join("kit")).unwrap();
        std::fs::write(d.join("kit").join("manifest.json"), r#"{"id":"kit","version":"2","for":"toy"}"#).unwrap();
        std::fs::write(d.join("kit").join("a.json"), r#"{"gated":true}"#).unwrap();
        std::fs::write(d.join("card.json"), r#"{"spec":"chara_card_v2"}"#).unwrap();
        let mods: [&dyn Mod; 1] = [&Toy];
        let r = load(&mods, vec![], std::slice::from_ref(&d), &[], false);
        assert_eq!(r.loaded, ["toy-base", "loose"]);
        assert_eq!(r.held_back, ["kit"]);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        let kit = r.packs.iter().find(|p| p.name == "kit").unwrap();
        assert_eq!((kit.state.as_str(), kit.version.as_str(), kit.place.as_str()), ("held back", "2", "kit"));
        let r = load(&mods, vec![], std::slice::from_ref(&d), &[], true);
        assert_eq!(r.loaded, ["toy-base", "loose", "kit"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn switched_off_needing_or_orphaned_packs_stay_out() {
        let d = folder("out");
        std::fs::write(d.join("a.json"), r#"{"name":"a","extends":"toy-base"}"#).unwrap();
        std::fs::write(d.join("b.json"), r#"{"name":"b","extends":"toy-base","needs":["dice"]}"#).unwrap();
        std::fs::write(d.join("c.json"), r#"{"name":"c","extends":"elsewhere"}"#).unwrap();
        let app = vec![Found::builtin(Manifest { name: "lore".into(), ..Default::default() }, false, &[])];
        let mods: [&dyn Mod; 1] = [&Toy];
        let r = load(&mods, app, std::slice::from_ref(&d), &["a".into(), "toy-base".into()], false);
        assert_eq!(r.loaded, ["toy-base"], "a required pack can't be switched off");
        assert_eq!(r.off, ["a"]);
        assert_eq!(r.errors.len(), 2, "{:?}", r.errors);
        assert!(r.errors[0].contains("needs the dice mod") && r.errors[1].contains("extends elsewhere"));
        assert_eq!(r.packs.iter().find(|p| p.name == "lore").unwrap().state, "unread");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn packs_are_switched_off_per_app() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        assert!(off(&conn).is_empty());
        set_on(&conn, "wwn", false).unwrap();
        set_on(&conn, "ironsworn", false).unwrap();
        assert_eq!(off(&conn), ["ironsworn", "wwn"]);
        set_on(&conn, "wwn", true).unwrap();
        assert_eq!(off(&conn), ["ironsworn"]);
    }
}
