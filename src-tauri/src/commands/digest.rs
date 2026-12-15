//! Tauri commands for session digests (R2, D-314, D-315). Logic lives in
//! `crate::digest`; nothing here sends a digest anywhere.

use crate::digest::{self, Digest, Shape};
use crate::library::LibraryState;

fn shape(s: &str) -> Result<Shape, String> {
    match s {
        "full" => Ok(Shape::Full),
        "witnessed" => Ok(Shape::Witnessed),
        _ => Err(format!("No digest shape called {s:?}; use full or witnessed.")),
    }
}

/// Build a session's digest (witnessed needs `witness`, a cast member's id).
#[tauri::command]
pub fn session_digest(session_id: String, kind: String, witness: Option<String>, include_gated: bool, lib: tauri::State<'_, LibraryState>) -> Result<Digest, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    read(&conn, &session_id, &kind, witness.as_deref(), include_gated)
}

/// Through the plugin seam's read side, so the app reads what a plugin would.
fn read(conn: &rusqlite::Connection, session_id: &str, kind: &str, witness: Option<&str>, include_gated: bool) -> Result<Digest, String> {
    match (shape(kind)?, witness) {
        (Shape::Full, _) => crate::seam::session_record(conn, crate::mods::ALL, session_id, include_gated),
        (Shape::Witnessed, Some(w)) => crate::seam::session_view(conn, crate::mods::ALL, session_id, w, include_gated),
        (Shape::Witnessed, None) => Err("A witnessed digest needs the character whose view it takes.".into()),
    }
}

/// Build a digest and write it to `path`; returns its sha256.
#[tauri::command]
pub fn session_digest_export(
    session_id: String,
    kind: String,
    witness: Option<String>,
    include_gated: bool,
    path: String,
    lib: tauri::State<'_, LibraryState>,
) -> Result<String, String> {
    let d = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        read(&conn, &session_id, &kind, witness.as_deref(), include_gated)?
    };
    std::fs::write(&path, &d.json).map_err(|e| format!("Couldn't write the file ({e})"))?;
    Ok(d.sha256)
}

/// Build a digest and write it to `path` as a markdown note (read-only view of the record); returns its sha256.
#[tauri::command]
pub fn session_digest_markdown_export(
    session_id: String,
    kind: String,
    witness: Option<String>,
    include_gated: bool,
    path: String,
    lib: tauri::State<'_, LibraryState>,
) -> Result<String, String> {
    let d = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        read(&conn, &session_id, &kind, witness.as_deref(), include_gated)?
    };
    std::fs::write(&path, digest::to_markdown(&d)?).map_err(|e| format!("Couldn't write the file ({e})"))?;
    Ok(d.sha256)
}

/// The folder digests are written to when a sitting ends ("" = off).
#[tauri::command]
pub fn digest_folder_get(lib: tauri::State<'_, LibraryState>) -> Result<String, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    Ok(crate::engine::settings::get(&conn, digest::FOLDER_KEY).unwrap_or_default())
}

#[tauri::command]
pub fn digest_folder_set(folder: String, lib: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::engine::settings::set(&conn, digest::FOLDER_KEY, folder.trim())
}

/// Whether a chapter's end may write the digests on its own (REVIEW-D 2c).
/// "" = off: digests come on ask, never unasked.
#[tauri::command]
pub fn digest_auto_write_get(lib: tauri::State<'_, LibraryState>) -> Result<String, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    Ok(crate::engine::settings::get(&conn, digest::AUTO_WRITE_KEY).unwrap_or_default())
}

#[tauri::command]
pub fn digest_auto_write_set(on: bool, lib: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::engine::settings::set(&conn, digest::AUTO_WRITE_KEY, if on { "on" } else { "off" })
}

/// The sessions any version of a character was in, newest first (seam read side).
#[tauri::command]
pub fn seam_sessions_of(character_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Vec<String>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::seam::sessions_of(&conn, &character_id)
}

/// A plugin hands a package back as input: imported as the player's would be.
#[tauri::command]
pub fn seam_import(plugin: crate::seam::Plugin, path: String, lib: tauri::State<'_, LibraryState>) -> Result<crate::library::ImportResult, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::seam::hand_back_import(&conn, &plugin, std::path::Path::new(&path))
}

/// A plugin proposes a held state for a character.
#[tauri::command]
pub fn seam_hold(plugin: crate::seam::Plugin, character_id: String, text: String, session_id: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<crate::agent::Held, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::seam::hand_back_hold(&conn, &plugin, &character_id, &text, session_id.as_deref())
}

/// What plugins have handed back, newest first.
#[tauri::command]
pub fn seam_handed_back(plugin: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<Vec<crate::seam::HandBack>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::seam::handed_back(&conn, plugin.as_deref())
}
