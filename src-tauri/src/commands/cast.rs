//! Tauri commands for the cast view and readings (Scene engine S1, S2).
//! Logic lives in `crate::readings` and `crate::reading_queue`; these are
//! thin, lock-and-call wrappers.

use crate::archetypes::Weighted;
use crate::library::LibraryState;
use crate::llm::LlmState;
use crate::reading_queue::{self, QueueView};
use crate::readings::{self, CastMatrix, Catalog, HoldsTo, MemberRef, Reading, SampleCharacter, Suggestion, Want};

#[tauri::command]
pub fn archetypes_catalog() -> Catalog {
    readings::catalog()
}

#[tauri::command]
pub fn archetypes_sample_cast() -> Vec<SampleCharacter> {
    readings::sample_list()
}

#[tauri::command]
pub fn reading_get(character_id: String, state: tauri::State<'_, LibraryState>) -> Result<Option<Reading>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    readings::get_reading(&conn, &character_id)
}

/// Save a reading someone wrote or reviewed, for this version. Reviewing
/// one Kyma proposed accepts it. `holds_to` omitted keeps the stored lines.
#[tauri::command]
pub fn reading_save(
    character_id: String,
    primary: Vec<Weighted>,
    shadow: Vec<Weighted>,
    holds_to: Option<Vec<HoldsTo>>,
    state: tauri::State<'_, LibraryState>,
) -> Result<Reading, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    readings::save_reviewed(&conn, &character_id, &primary, &shadow, holds_to.as_deref())
}

/// Background reading: who's being read, queued, or couldn't be read.
#[tauri::command]
pub fn readings_status(state: tauri::State<'_, LibraryState>, llm: tauri::State<'_, LlmState>) -> Result<QueueView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    reading_queue::view(&conn, &llm)
}

/// Ask Kyma to read these characters (`None`: everyone without a reading).
/// `again` asks for a fresh read of one Kyma proposed and nobody reviewed.
#[tauri::command]
pub fn reading_request(
    character_ids: Option<Vec<String>>,
    again: Option<bool>,
    state: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, LlmState>,
) -> Result<QueueView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let ids = match character_ids {
        Some(ids) => ids,
        None => reading_queue::unread_ids(&conn)?,
    };
    reading_queue::enqueue(&conn, &ids, again.unwrap_or(false))?;
    reading_queue::wake();
    reading_queue::view(&conn, &llm)
}

#[tauri::command]
pub fn reading_clear(character_id: String, state: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    readings::clear_reading(&conn, &character_id)
}

#[tauri::command]
pub fn cast_matrix(members: Vec<MemberRef>, state: tauri::State<'_, LibraryState>) -> Result<CastMatrix, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    readings::cast_matrix(&conn, &members)
}

#[tauri::command]
pub fn cast_suggest(
    members: Vec<MemberRef>,
    want: Want,
    state: tauri::State<'_, LibraryState>,
) -> Result<Vec<Suggestion>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    readings::suggest(&conn, &members, want, 3)
}
