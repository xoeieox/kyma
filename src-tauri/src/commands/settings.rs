//! Settings (slice 1): the registry, the value a setting has on the path it is
//! read from (with its source), setting and clearing at a level, the first-run
//! path, and the JSON profile. Nothing here decides what a setting means; mods
//! and the screen read the resolved value.

use crate::library::LibraryState;
use crate::llm::LlmState;
use crate::mods;
use crate::registry::{self, Ctx, FirstRun, Imported, Profile, Resolved, Scope, SettingDef};

fn defs() -> Vec<SettingDef> {
    registry::all_defs(&mods::rule_defs())
}

/// The path a read is for: a session (its world and bundle follow), or a world
/// or bundle edited on its own.
fn ctx(conn: &rusqlite::Connection, session_id: Option<String>, world_id: Option<String>, bundle_id: Option<String>) -> Ctx {
    match session_id.filter(|s| !s.is_empty()) {
        Some(s) => Ctx::of_session(conn, &s),
        None => Ctx { session: None, world: world_id.filter(|w| !w.is_empty()), bundle: bundle_id.filter(|b| !b.is_empty()) },
    }
}

/// Every setting, resolved on the given path (no ids: the app level).
#[tauri::command]
pub fn settings_get(session_id: Option<String>, world_id: Option<String>, bundle_id: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<Vec<Resolved>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let c = ctx(&conn, session_id, world_id, bundle_id);
    Ok(registry::resolve_all(&conn, &defs(), &c))
}

/// Set (`value`) or clear (none) a setting at one level. `scope_id` is the
/// session, world or bundle id; empty at the app level.
#[tauri::command]
pub fn settings_set(scope: String, scope_id: Option<String>, id: String, value: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<Resolved, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let ds = defs();
    let def = registry::find(&ds, &id)?;
    let scope = Scope::parse(&scope)?;
    let sid = scope_id.unwrap_or_default();
    registry::set(&conn, def, scope, &sid, value.as_deref(), "session")?;
    let c = match scope {
        Scope::Session => Ctx::of_session(&conn, &sid),
        Scope::World => Ctx { world: Some(sid), ..Ctx::default() },
        Scope::Bundle => Ctx { bundle: Some(sid), ..Ctx::default() },
        Scope::App => Ctx::app(),
    };
    Ok(registry::resolve(&conn, def, &c))
}

/// A session is started from a bundle (slice 2 calls this; none until then).
#[tauri::command]
pub fn settings_bundle_set(session_id: String, bundle_id: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    registry::set_bundle(&conn, &session_id, bundle_id.as_deref())
}

/// The profile to save: app level, bundles and (when asked) worlds. The app window adds its own `client` entries.
#[tauri::command]
pub fn settings_export(with_worlds: bool, lib: tauri::State<'_, LibraryState>) -> Result<Profile, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    Ok(registry::export_profile(&conn, &defs(), with_worlds))
}

/// Read a profile. `dry_run` says what would change and writes nothing.
#[tauri::command]
pub fn settings_import(profile: Profile, dry_run: bool, lib: tauri::State<'_, LibraryState>) -> Result<Imported, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    registry::import_profile(&conn, &defs(), &profile, dry_run)
}

/// Where a new install stands: a model, a character, (optionally) a world.
#[tauri::command]
pub fn first_run_state(lib: tauri::State<'_, LibraryState>, llm: tauri::State<'_, LlmState>) -> Result<FirstRun, String> {
    let model = llm.config.lock().map_err(|e| e.to_string())?.is_some();
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    Ok(registry::first_run(&conn, model))
}
