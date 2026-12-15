//! Tauri commands for Backstage (Kyma in the room behind the stage).
//! Logic lives in `crate::backstage`; these are thin, lock-and-call wrappers.
//! The library lock is never held across a model call.

use serde_json::json;
use tauri::Emitter;

use crate::backstage::{self, BackstageView, Proposal};
use crate::library::LibraryState;
use crate::llm::{config::Lane, LlmState};

/// Facts set or unset move the stage's canon, so the screen re-reads it.
fn canon_changed(app: &tauri::AppHandle, session_id: &str) {
    let _ = app.emit(crate::commands::canon::EVENT, json!({ "session_id": session_id, "error": null }));
}

/// Backstage as the player opens it. The first call stores Kyma's opener.
#[tauri::command]
pub fn backstage_get(session_id: String, state: tauri::State<'_, LibraryState>) -> Result<BackstageView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    backstage::get(&conn, &session_id)
}

/// Say something to Kyma backstage. Your line is kept even if the model fails.
#[tauri::command]
pub async fn backstage_send(
    session_id: String,
    text: String,
    state: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, LlmState>,
) -> Result<BackstageView, String> {
    let (system, messages) = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        backstage::player_says(&conn, &session_id, &text)?;
        backstage::prompt(&conn, &session_id)?
    };
    let cfg = crate::play::lane_cfg(&llm, Lane::Utility)?;
    let done = crate::llm::trace::stage("assist.backstage", "utility", crate::assist::ask_model_full(&llm.client, &cfg, &system, messages)).await?;
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let reply = crate::assist::drop_unfinished(&done.text);
    let row = backstage::store_reply(&conn, &session_id, reply, done.truncated)?;
    crate::replies::record(&conn, crate::replies::Row { surface: "backstage", owner_id: &session_id, table: "backstage_turn", id: &row, step: "replying", lane: "utility" }, &done)?;
    backstage::view(&conn, &session_id)
}

/// Put a card on the table: `kind` is person | item | setting | scene | journal.
#[tauri::command]
pub fn backstage_bring(session_id: String, kind: String, id: String, state: tauri::State<'_, LibraryState>) -> Result<BackstageView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    backstage::bring(&conn, &session_id, &kind, &id)
}

/// Accept (with your edits, and who-knows picks per fact) or set aside one of Kyma's
/// pending suggestions. `knows_override[i]` replaces fact i's who-knows list.
#[tauri::command]
pub fn backstage_resolve(
    session_id: String,
    turn_id: String,
    accept: bool,
    knows_override: Option<Vec<Vec<String>>>,
    edits: Option<Proposal>,
    app: tauri::AppHandle,
    state: tauri::State<'_, LibraryState>,
) -> Result<BackstageView, String> {
    let view = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        backstage::resolve(&conn, &session_id, &turn_id, accept, knows_override, edits)?;
        backstage::view(&conn, &session_id)?
    };
    if accept {
        canon_changed(&app, &session_id);
    }
    Ok(view)
}

/// Remove a fact set backstage that has not been said in play.
#[tauri::command]
pub fn backstage_unset(session_id: String, fact_id: String, app: tauri::AppHandle, state: tauri::State<'_, LibraryState>) -> Result<BackstageView, String> {
    let view = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        backstage::unset(&conn, &session_id, &fact_id)?;
        backstage::view(&conn, &session_id)?
    };
    canon_changed(&app, &session_id);
    Ok(view)
}

/// Take a waiting entrance back.
#[tauri::command]
pub fn backstage_withdraw(session_id: String, entrance_id: String, state: tauri::State<'_, LibraryState>) -> Result<BackstageView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    backstage::withdraw(&conn, &session_id, &entrance_id)?;
    backstage::view(&conn, &session_id)
}
