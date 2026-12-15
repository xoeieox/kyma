//! Table rules (`engine::rules`): what a session's mods let it switch, and the
//! presets that set several at once. The screen lists `rules_get` and calls the
//! others; nothing here decides what a rule means.

use crate::library::LibraryState;
use crate::mods;
use crate::rules::{self, Change, Preset, Resolved};

#[derive(serde::Serialize)]
pub struct Rules {
    pub rules: Vec<Resolved>,
    pub presets: Vec<PresetView>,
}

#[derive(serde::Serialize)]
pub struct PresetView {
    pub id: &'static str,
    pub label: &'static str,
    pub sets: Vec<(&'static str, &'static str)>,
}

fn view(conn: &rusqlite::Connection, session_id: &str) -> Rules {
    let p = |p: &Preset| PresetView { id: p.id, label: p.label, sets: p.sets.to_vec() };
    Rules { rules: rules::all(conn, &mods::rule_defs(), session_id), presets: mods::PRESETS.iter().map(p).collect() }
}

#[tauri::command]
pub fn rules_get(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Rules, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    Ok(view(&conn, &session_id))
}

#[tauri::command]
pub fn rules_set(session_id: String, rule: String, value: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<Rules, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    match value {
        Some(v) => rules::set(&conn, &mods::rule_defs(), &session_id, &rule, &v)?,
        None => rules::clear(&conn, &mods::rule_defs(), &session_id, &rule)?,
    };
    Ok(view(&conn, &session_id))
}

#[derive(serde::Serialize)]
pub struct Applied {
    pub changed: Vec<Change>,
    pub rules: Rules,
}

#[tauri::command]
pub fn rules_preset(session_id: String, preset: String, lib: tauri::State<'_, LibraryState>) -> Result<Applied, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let changed = rules::apply(&conn, &mods::rule_defs(), mods::PRESETS, &session_id, &preset)?;
    Ok(Applied { changed, rules: view(&conn, &session_id) })
}
