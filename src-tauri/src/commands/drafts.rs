//! Tauri commands for unsent text (`crate::drafts`). The screen loads every
//! draft once at startup and sends changes in small batches.

use std::collections::BTreeMap;

use crate::drafts::{Draft, DraftChange, DraftsState};

#[tauri::command]
pub fn drafts_all(drafts: tauri::State<'_, DraftsState>) -> Result<BTreeMap<String, Draft>, String> {
    drafts.all()
}

#[tauri::command]
pub fn drafts_put(changes: Vec<DraftChange>, drafts: tauri::State<'_, DraftsState>) -> Result<(), String> {
    drafts.apply(changes)
}
