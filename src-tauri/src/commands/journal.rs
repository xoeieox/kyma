//! Tauri commands for the Journal and sittings. Logic lives in
//! `crate::journal`; writes return the full story view so the screen can
//! replace its state from the reply.

use rusqlite::Connection;

use crate::journal::{self, JournalRef, JournalView, Note, Range, Sitting};
use crate::library::LibraryState;

fn with_view(lib: &LibraryState, session_id: &str, f: impl FnOnce(&Connection) -> Result<(), String>) -> Result<JournalView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    f(&conn)?;
    journal::view(&conn, session_id)
}

#[tauri::command]
pub fn sitting_get(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Sitting, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    journal::current(&conn, &session_id)
}

#[tauri::command]
pub fn sitting_end(session_id: String, lib: tauri::State<'_, LibraryState>, seams: tauri::State<'_, super::seams::SeamsState>) -> Result<Sitting, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let out = journal::sitting_end(&conn, &session_id)?;
    // A sitting's end is a scene close: write its digests if the user picked
    // a folder for them (R2.3, D-314). A failure here never blocks the end.
    match crate::digest::write_on_close(&conn, crate::mods::ALL, &session_id) {
        Ok(files) if !files.is_empty() => log::info!("[sitting_end] digests: {}", files.join(", ")),
        Ok(_) => {}
        Err(e) => log::warn!("[sitting_end] digests not written: {e}"),
    }
    // So is a wrap: what the session grew goes into each character's next version (slice 5).
    match crate::app::powers::wrap(&conn, &session_id) {
        Ok(w) if !w.saved.is_empty() => log::info!("[sitting_end] powers saved: {}", w.saved.iter().map(|x| format!("{} ({})", x.name, x.changes.join("; "))).collect::<Vec<_>>().join(", ")),
        Ok(_) => {}
        Err(e) => log::warn!("[sitting_end] powers not saved: {e}"),
    }
    // And, only if the person turned it on (Settings, Account), the wrap goes to their Seams node, signed. The node's
    // answer is kept as it came; a refusal or a node that is down never blocks the end (the library lock is let go first).
    if super::seams::auto_wrap_on(&conn) && crate::plugins::seams::Identity::load(&seams.dir).ok().flatten().is_some() {
        let ready = super::seams::session_gather(&conn, &session_id).map(|g| (g, super::seams::node_url(&conn)));
        drop(conn);
        match ready.and_then(|(g, url)| super::seams::emit_in(&seams, &url, &g)) {
            Ok(o) => log::info!("[sitting_end] seams: {:?} {} {}", o.status, o.code, o.receipt.unwrap_or_default()),
            Err(e) => log::warn!("[sitting_end] seams: not sent: {e}"),
        }
    }
    Ok(out)
}

#[tauri::command]
pub fn sitting_reopen(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Sitting, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    journal::sitting_reopen(&conn, &session_id)
}

#[tauri::command]
pub fn sitting_next(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Sitting, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    journal::sitting_next(&conn, &session_id)
}

#[tauri::command]
pub fn journal_get(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<JournalView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    journal::view(&conn, &session_id)
}

/// Keep lines as a clue (`mark` "clue") or a liked line (`mark` "liked").
#[tauri::command]
pub fn journal_keep(
    session_id: String,
    message_ids: Vec<String>,
    speaker: String,
    quote: String,
    ranges: Vec<Range>,
    mark: String,
    lib: tauri::State<'_, LibraryState>,
) -> Result<JournalView, String> {
    with_view(&lib, &session_id, |c| journal::keep(c, &session_id, &message_ids, &speaker, &quote, &ranges, &mark).map(|_| ()))
}

/// `status`: "open" | "answered".
#[tauri::command]
pub fn journal_set_clue(session_id: String, id: String, status: String, lib: tauri::State<'_, LibraryState>) -> Result<JournalView, String> {
    with_view(&lib, &session_id, |c| journal::set_clue(c, &session_id, &id, &status))
}

#[tauri::command]
pub fn journal_remove(session_id: String, id: String, lib: tauri::State<'_, LibraryState>) -> Result<JournalView, String> {
    with_view(&lib, &session_id, |c| journal::remove(c, &session_id, &id))
}

/// Write a note. `link` is `{sitting, message_ids?}`, or absent when unlinked.
#[tauri::command]
pub fn journal_note(
    session_id: String,
    text: String,
    quote: Option<String>,
    link: Option<serde_json::Value>,
    lib: tauri::State<'_, LibraryState>,
) -> Result<JournalView, String> {
    with_view(&lib, &session_id, |c| journal::add_note(c, &session_id, &text, quote.as_deref(), link.as_ref()).map(|_| ()))
}

#[tauri::command]
pub fn journal_note_remove(session_id: String, id: String, lib: tauri::State<'_, LibraryState>) -> Result<JournalView, String> {
    with_view(&lib, &session_id, |c| journal::remove_note(c, &id))
}

#[tauri::command]
pub fn journal_all_notes(lib: tauri::State<'_, LibraryState>) -> Result<Vec<Note>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    journal::all_notes(&conn)
}

/// `as_` (JSON key `as`): "voice-example" | "seed" | "scene-note".
#[tauri::command]
pub fn journal_use(
    session_id: String,
    id: String,
    as_: String,
    target_id: String,
    lib: tauri::State<'_, LibraryState>,
) -> Result<JournalView, String> {
    with_view(&lib, &session_id, |c| journal::use_in(c, &session_id, &id, &as_, &target_id))
}

#[tauri::command]
pub fn journal_refs(lib: tauri::State<'_, LibraryState>) -> Result<Vec<JournalRef>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    journal::refs(&conn)
}
