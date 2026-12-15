//! Content commands (slice 2): the Content screen's data, and applying,
//! editing, branching, exporting and installing bundles. Thin wrappers around
//! `app::content` and `engine::bundles`.

use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::Manager;

use crate::bundles::{self, Manifest, Part};
use crate::content::{self, Applying, AssetsDone, Target, View};
use crate::library::LibraryState;

fn dirs(app: &tauri::AppHandle, conn: &rusqlite::Connection) -> Result<(PathBuf, crate::packs::Report), String> {
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok((super::body::packs_dir(conn, &app_data), super::body::reload(conn, &app_data)))
}

/// Everything on the Content screen: mods, packs, bundles, the ones running somewhere.
#[tauri::command]
pub fn content_get(app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<View, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let (dir, report) = dirs(&app, &conn)?;
    Ok(content::view(&conn, &dir, report))
}

/// Run a bundle in a session or a world (`kind`: session | world). A broken part never blocks it.
#[tauri::command]
pub fn bundle_apply(kind: String, target_id: String, which: String, discard_edits: bool, app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<Applying, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let (dir, report) = dirs(&app, &conn)?;
    content::apply_to(&conn, &dir, &report, &Target::parse(&kind, &target_id)?, &which, discard_edits)
}

/// Take the bundle off a session or a world.
#[tauri::command]
pub fn bundle_remove(kind: String, target_id: String, discard_edits: bool, lib: tauri::State<'_, LibraryState>) -> Result<String, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    content::remove_from(&conn, &Target::parse(&kind, &target_id)?, discard_edits)
}

/// Edit a running copy: `op` is on | off | remove | add | swap; `part` is pack | asset | mod.
/// `with` is the new pack's name for add and swap; `version` is its version.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn bundle_edit(copy: String, part: String, name: String, op: String, with: Option<String>, version: Option<String>, app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<content::AppliedRow, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let (_, report) = dirs(&app, &conn)?;
    let version = version.unwrap_or_default();
    let done = match (part.as_str(), op.as_str()) {
        ("pack", "on") => bundles::set_on(&conn, &copy, Part::Pack(&name), true),
        ("pack", "off") => bundles::set_on(&conn, &copy, Part::Pack(&name), false),
        ("pack", "remove") => bundles::remove(&conn, &copy, Part::Pack(&name)),
        ("pack", "add") => bundles::add_pack(&conn, &copy, &name, &version),
        ("pack", "swap") => bundles::swap_pack(&conn, &copy, &name, with.as_deref().ok_or("Swap it for which pack?")?, &version),
        ("asset", "on") => bundles::set_on(&conn, &copy, Part::Asset(&name), true),
        ("asset", "off") => bundles::set_on(&conn, &copy, Part::Asset(&name), false),
        ("asset", "remove") => bundles::remove(&conn, &copy, Part::Asset(&name)),
        ("mod", "add") => bundles::need_mod(&conn, &copy, &name, true),
        ("mod", "remove") => bundles::need_mod(&conn, &copy, &name, false),
        (p, o) => Err(format!("You can't {o} a {p} here.")),
    }?;
    let ds = content::defs();
    let m = bundles::current(&conn, &done);
    Ok(content::AppliedRow {
        health: bundles::health(&m, &crate::mods::ALL.iter().map(|x| x.id()).collect::<Vec<_>>(), &report.packs, &ds, None),
        changed: bundles::changed(&conn, &done),
        placed: Vec::new(),
        lineage: bundles::lineage(&m),
        id: done.id,
        origin: done.origin,
        manifest: m,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct Saved {
    pub manifest: Manifest,
    pub folder: String,
    pub lineage: String,
}

/// "Save as bundle": a new bundle in the packs folder, branched from the one this copy came from.
#[tauri::command]
pub fn bundle_save_as(copy: String, name: String, app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<Saved, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let (dir, _) = dirs(&app, &conn)?;
    let (_, m, at) = bundles::save_as(&conn, &copy, &name, &dir)?;
    Ok(Saved { lineage: bundles::lineage(&m), manifest: m, folder: at.to_string_lossy().to_string() })
}

/// Export an installed bundle as a folder inside `dest`.
#[tauri::command]
pub fn bundle_export(which: String, dest: String, app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<String, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let (dir, report) = dirs(&app, &conn)?;
    let (all, _) = bundles::installed(&dir, content::builtin_bundles());
    let b = content::find(&all, &which)?;
    if !Path::new(&dest).is_dir() {
        return Err(format!("{dest} isn't a folder Kyma can write to."));
    }
    bundles::export(&b.manifest, b.dir.as_deref(), &dir, &report.packs, Path::new(&dest)).map(|p| p.to_string_lossy().to_string())
}

/// Install a bundle folder (from an export) into the packs folder.
#[tauri::command]
pub fn bundle_import(src: String, app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<Manifest, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let (dir, _) = dirs(&app, &conn)?;
    let (m, _) = bundles::import(Path::new(&src), &dir)?;
    super::body::reload(&conn, &app.path().app_data_dir().map_err(|e| e.to_string())?);
    Ok(m)
}

/// Bring a running copy's starter characters and worlds into the library.
#[tauri::command]
pub fn bundle_assets(copy: String, app: tauri::AppHandle, lib: tauri::State<'_, LibraryState>) -> Result<AssetsDone, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let (dir, _) = dirs(&app, &conn)?;
    let c = bundles::get_copy(&conn, &copy).ok_or("That bundle copy is gone.")?;
    let origin = c.origin.as_ref().map(|o| o.name.clone()).unwrap_or_default();
    let (all, _) = bundles::installed(&dir, content::builtin_bundles());
    let src = all.iter().find(|i| i.manifest.name == origin).and_then(|i| i.dir.clone()).ok_or("The bundle this came from isn't installed, so its files can't be read.")?;
    Ok(content::import_assets(&conn, &c, &src))
}
