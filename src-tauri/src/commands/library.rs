//! Tauri commands for the character library (Play home roster + import).
//! Logic lives in `crate::library`; these are thin, lock-and-call wrappers.

use std::path::PathBuf;

use crate::library::{self, CardView, FlagView, ImportResult, LibraryState, NamedRef, PartView, Resolution, VersionRef};
use log::info;

#[tauri::command]
pub fn library_list(state: tauri::State<'_, LibraryState>) -> Result<Vec<CardView>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    library::list_cards(&conn)
}

/// Set a character's Age from the roster (D-295): a new version, the next session's.
#[tauri::command]
pub fn character_set_age(id: String, years: u32, state: tauri::State<'_, LibraryState>) -> Result<crate::met::AgeEdit, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::met::set_age(&conn, &id, years)
}

#[tauri::command]
pub fn library_flags(state: tauri::State<'_, LibraryState>) -> Result<Vec<FlagView>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    library::list_flags(&conn)
}

#[tauri::command]
pub fn library_create_flag(label: String, state: tauri::State<'_, LibraryState>) -> Result<FlagView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    library::create_flag(&conn, &label)
}

#[tauri::command]
pub fn library_portrait(id: String, state: tauri::State<'_, LibraryState>) -> Result<Option<String>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    library::portrait_data_url(&conn, &id)
}

#[tauri::command]
pub fn library_mark_seen(id: String, state: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    library::mark_seen(&conn, &id)
}

/// Import files and folders (from the file dialog or a drop on the roster).
/// Parsing happens before the lock; failures are reported per file and never
/// stop the rest.
#[tauri::command]
pub fn library_import_paths(
    paths: Vec<String>,
    shelf: Option<String>,
    state: tauri::State<'_, LibraryState>,
) -> Result<ImportResult, String> {
    let roots: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let (files, skipped) = library::expand_paths(&roots);
    let mut parsed = Vec::new();
    let mut failed = Vec::new();
    for f in files {
        match library::parse_file(&f) {
            Ok(card) => parsed.push(card),
            Err(reason) => failed.push(library::ImportFailure {
                file: f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                reason,
            }),
        }
    }
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let mut out = library::import_parsed(&conn, parsed, shelf.as_deref())?;
    crate::grow::follow_cards(&conn, &mut out)?;
    out.failed.extend(failed);
    out.skipped = skipped;
    queue_reads(&conn, &out);
    info!(
        "[library_import_paths] added {} conflicts {} unchanged {} failed {} skipped {}",
        out.added.len(), out.conflicts.len(), out.unchanged.len(), out.failed.len(), out.skipped
    );
    Ok(out)
}

/// Import stays instant; the new cards' readings start in the background
/// (SCENE-ENGINE §3.5). A queueing failure never fails the import.
fn queue_reads(conn: &rusqlite::Connection, out: &ImportResult) {
    let ids: Vec<String> = out.added.iter().map(|n| n.id.clone()).collect();
    if let Err(e) = crate::reading_queue::enqueue_unread(conn, &ids) {
        log::warn!("[library_import] readings not queued: {e}");
    }
    crate::reading_queue::wake();
}

/// Paste JSON… : one card's JSON text.
#[tauri::command]
pub fn library_import_text(
    text: String,
    shelf: Option<String>,
    state: tauri::State<'_, LibraryState>,
) -> Result<ImportResult, String> {
    let bytes = text.clone().into_bytes();
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    match library::parse_card(text, "json", "pasted JSON".to_string(), bytes, None) {
        Ok(card) => {
            let mut out = library::import_parsed(&conn, vec![card], shelf.as_deref())?;
            crate::grow::follow_cards(&conn, &mut out)?;
            queue_reads(&conn, &out);
            Ok(out)
        }
        Err(reason) => Ok(ImportResult {
            failed: vec![library::ImportFailure { file: "the pasted JSON".to_string(), reason }],
            ..Default::default()
        }),
    }
}

/// Settle pending duplicates from the result toast.
#[tauri::command]
pub fn library_resolve(
    ids: Vec<String>,
    action: String,
    state: tauri::State<'_, LibraryState>,
) -> Result<(), String> {
    let how = match action.as_str() {
        "replace" => Resolution::Replace,
        "keep_both" => Resolution::KeepBoth,
        "dismiss" => Resolution::Dismiss,
        other => return Err(format!("Unknown resolution {other:?}")),
    };
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    for id in &ids {
        library::resolve_conflict(&conn, id, how)?;
    }
    // A kept version inherits its ancestor's reading; one with none gets read.
    if how != Resolution::Dismiss {
        if let Err(e) = crate::reading_queue::enqueue_unread(&conn, &ids) {
            log::warn!("[library_resolve] readings not queued: {e}");
        }
        crate::reading_queue::wake();
    }
    Ok(())
}

/// The person answers a contested recompile's carry-over fork (REVIEW-D 4.3):
/// carry puts their Kyma edits back on top, stay leaves them in history.
#[tauri::command]
pub fn library_carry_resolve(state: tauri::State<'_, LibraryState>, source_version_id: String, carry: bool) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    library::resolve_carry(&conn, &source_version_id, carry)
}

/// Promote a version to be the character's head (F2): the Reader's version
/// dropdown. Picking a version changes which version the character IS.
#[tauri::command]
pub fn character_set_head(version_id: String, state: tauri::State<'_, LibraryState>) -> Result<CardView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::create::character_set_head(&conn, &version_id)
}

/// Archive a character (F5): soft, reversible, whole. Walks the descendant
/// closure of the character's root and sets every active or pending row aside.
/// The shipped guide and partner refuse (they re-add themselves).
#[tauri::command]
pub fn character_archive(root_or_version_id: String, state: tauri::State<'_, LibraryState>) -> Result<Vec<NamedRef>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    library::character_archive(&conn, &root_or_version_id)
}

/// Restore an archived character (F5): flips every archived row of its line
/// back to what it was before it was set aside.
#[tauri::command]
pub fn character_restore(root_or_version_id: String, state: tauri::State<'_, LibraryState>) -> Result<Vec<NamedRef>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    library::character_restore(&conn, &root_or_version_id)
}

/// The parts bin (F1): every met-in-play generation still a part (`pending`) or
/// set aside (`archived`), with where and when they were met and whether the
/// lineage already has a finished descendant.
#[tauri::command]
pub fn library_list_parts(state: tauri::State<'_, LibraryState>) -> Result<Vec<PartView>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    library::list_parts(&conn)
}

/// The version family of a character (F2's Reader dropdown, F3's in-session
/// switch list): the merged chains of every active row sharing the root, deduped
/// by id, newest first. A fork's sibling appears; the hash disambiguates fork
/// branches that collide on the same v-number.
#[tauri::command]
pub fn character_versions(root_or_version_id: String, state: tauri::State<'_, LibraryState>) -> Result<Vec<VersionRef>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    library::list_versions(&conn, &root_or_version_id)
}
