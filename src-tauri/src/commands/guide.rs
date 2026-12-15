//! Thin wrappers for the test table and bug notes (guide_tests.rs).

use std::path::PathBuf;

use serde::Deserialize;
use tauri::Manager;

use crate::chat::{self, SessionView};
use crate::play::TurnOptions;
use crate::guide_tests::{self, Bug};
use crate::library::LibraryState;

/// Where bug notes are written: the folder set in Settings › Tester tools,
/// else `test-notes` in the app's data folder.
fn notes_dir(app: &tauri::AppHandle, dir: Option<String>) -> Result<PathBuf, String> {
    match dir.map(|d| d.trim().to_string()).filter(|d| !d.is_empty()) {
        Some(d) => Ok(PathBuf::from(d)),
        None => Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("test-notes")),
    }
}

/// The default bug notes folder, for Settings to show.
#[tauri::command]
pub fn guide_notes_default_dir(app: tauri::AppHandle) -> Result<String, String> {
    Ok(notes_dir(&app, None)?.to_string_lossy().to_string())
}

/// Open a new test table: Odile and Kyma, with Kyma's stored greeting.
#[tauri::command]
pub fn guide_test_table(user_name: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<SessionView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let guide = crate::assistant::ensure(&conn)?;
    let partner = crate::assistant::ensure_partner(&conn)?;
    let v = chat::create_session(&conn, &[partner.clone(), guide.clone()], None, user_name.as_deref().unwrap_or(""))?;
    conn.execute("UPDATE chat_session SET title = 'Test table' WHERE id = ?1", rusqlite::params![v.id]).map_err(|e| e.to_string())?;
    let name = chat::card(&conn, &partner)?.map(|c| c.name).unwrap_or_else(|| "Odile".into());
    chat::append(&conn, &v.id, "guide", Some(&guide), &guide_tests::greeting(&conn, &name))?;
    if let Some(c) = chat::card(&conn, &partner)? {
        if let Some(text) = chat::greeting_text(&c, 0, &v.user_name) {
            chat::append(&conn, &v.id, "npc", Some(&partner), &text)?;
        }
    }
    chat::get_session(&conn, &v.id)
}

/// Tests with no result yet (the Play home's Test what's new count).
#[tauri::command]
pub fn guide_tests_waiting(lib: tauri::State<'_, LibraryState>) -> Result<usize, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    guide_tests::waiting(&conn)
}

/// The engine's checks of a test table's record, for each test that has
/// checks (the scenarios' grammar, `verdicts.rs`).
#[tauri::command]
pub fn guide_test_verdicts(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Vec<guide_tests::TestVerdict>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    guide_tests::verdicts(&conn, &session_id)
}

#[tauri::command]
pub fn guide_tests_list(lib: tauri::State<'_, LibraryState>) -> Result<Vec<guide_tests::TestState>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    guide_tests::tests(&conn)
}

#[derive(Debug, Deserialize)]
pub struct NoteEdits {
    pub title: String,
    pub tried: String,
    pub expected: String,
    pub happened: String,
}

/// File a note Kyma drafted, with the person's wording.
#[tauri::command]
pub fn guide_note_file(
    id: String,
    edits: Option<NoteEdits>,
    dir: Option<String>,
    app: tauri::AppHandle,
    lib: tauri::State<'_, LibraryState>,
) -> Result<SessionView, String> {
    let dir = notes_dir(&app, dir)?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let bug = edits.map(|e| Bug { title: e.title, tried: e.tried, expected: e.expected, happened: e.happened });
    let n = guide_tests::file(&conn, &id, bug.as_ref(), &dir)?;
    chat::get_session(&conn, &n.session_id)
}

#[tauri::command]
pub fn guide_note_discard(id: String, lib: tauri::State<'_, LibraryState>) -> Result<SessionView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let n = guide_tests::note(&conn, &id)?;
    guide_tests::discard(&conn, &id)?;
    chat::get_session(&conn, &n.session_id)
}

/// ⚑ Report on a line: filed at once with the line and what the engine did.
#[tauri::command]
pub fn guide_report(
    session_id: String,
    message_id: String,
    text: String,
    opts: Option<TurnOptions>,
    dir: Option<String>,
    app: tauri::AppHandle,
    lib: tauri::State<'_, LibraryState>,
) -> Result<SessionView, String> {
    if text.trim().is_empty() {
        return Err("Say in a sentence what looked wrong.".into());
    }
    let dir = notes_dir(&app, dir)?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let settings = guide_tests::settings_words(&opts.unwrap_or_default());
    guide_tests::report(&conn, &session_id, &message_id, &text, &settings, &dir)?;
    chat::get_session(&conn, &session_id)
}
