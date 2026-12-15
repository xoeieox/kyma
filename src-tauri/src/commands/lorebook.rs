//! Command surface for the AI-free world-info/lorebook importer (r7 §3).
//!
//! Parse -> preview -> confirm on every path; zero LLM calls. Previews
//! persist nothing; confirm is the only write gate (besides the editable
//! persona-instructions card field). The confirm gate re-parses the source
//! - preview is informational, never a trust token.

use crate::db::DbState;
use crate::lorebook::{self, LorePreviewRow, WorldbookPreview};

/// Preview one source file: PNG-embedded ST card, chara_card_v2/v3 JSON, or
/// standalone world-info export. Touches no database.
#[tauri::command]
pub fn worldbook_preview(path: String) -> Result<WorldbookPreview, String> {
    let path = path.trim().to_string();
    if path.is_empty() {
        return Err("A card or world-info file path is required".into());
    }
    let bytes = lorebook::read_capped(&path)?;
    Ok(lorebook::preview_bytes(path, &bytes))
}

/// Write-gate: re-parse the file and land the world-info blob + normalized
/// entries onto an existing card of the open world. Returns entries written.
#[tauri::command]
pub fn worldbook_import_confirm(
    path: String,
    card_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<usize, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM world_cards WHERE id = ?1",
            [card_id.as_str()],
            |r| r.get(0),
        )
        .map_err(|e| format!("card lookup failed: {e}"))?;
    if exists != 1 {
        return Err(format!("Card {card_id} not found in the open world"));
    }
    lorebook::confirm_file(conn, path.trim(), &card_id)
}

/// The card's normalized world-info rows, session order (preview shape).
#[tauri::command]
pub fn list_card_lore_entries(
    card_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<LorePreviewRow>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    lorebook::list_entries(conn, &card_id)
}

/// Read the editable persona-instructions card field (r7 §4 mapping).
#[tauri::command]
pub fn get_card_persona_instructions(
    card_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Option<String>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    lorebook::get_card_persona_instructions(conn, &card_id)
}

/// Edit the persona-instructions card field (None clears it). This is the
/// user-visible card field from the converter mapping - it is NOT the
/// default-off quarantined st_prompt_import copy, which stays untouched.
#[tauri::command]
pub fn set_card_persona_instructions(
    card_id: String,
    instructions: Option<String>,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    lorebook::set_card_persona_instructions(conn, &card_id, instructions.as_deref())
}
