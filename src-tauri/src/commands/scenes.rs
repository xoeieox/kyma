//! Tauri commands for scenes (Scene engine S3). Logic lives in
//! `crate::scenes`; these are thin, lock-and-call wrappers.

use crate::library::LibraryState;
use crate::mods::psychology::scenes::{self as psy, SituationInfo};
use crate::scenes::{self, ClockShape, Scene, SceneSummary, SceneView};

fn cat() -> Option<&'static dyn scenes::Catalog> {
    crate::gate::scene_catalog(crate::mods::ALL)
}

#[tauri::command]
pub fn scene_list(state: tauri::State<'_, LibraryState>) -> Result<Vec<SceneSummary>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    scenes::list(&conn)
}

#[tauri::command]
pub fn scene_new(title: String, state: tauri::State<'_, LibraryState>) -> Result<SceneView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let s = scenes::new_scene(&conn, &title, cat())?;
    scenes::view(&conn, s, cat())
}

#[tauri::command]
pub fn scene_get(id: String, state: tauri::State<'_, LibraryState>) -> Result<SceneView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let s = scenes::get(&conn, &id)?;
    scenes::view(&conn, s, cat())
}

#[tauri::command]
pub fn scene_save(scene: Scene, state: tauri::State<'_, LibraryState>) -> Result<SceneView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let s = scenes::save(&conn, scene, cat())?;
    scenes::view(&conn, s, cat())
}

#[tauri::command]
pub fn scene_delete(id: String, state: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    scenes::delete(&conn, &id)
}

#[tauri::command]
pub fn scene_import(path: String, state: tauri::State<'_, LibraryState>) -> Result<SceneView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let s = psy::import_scenario(&conn, &path)?;
    scenes::view(&conn, s, cat())
}

#[tauri::command]
pub fn scene_situations() -> Vec<SituationInfo> {
    psy::situations()
}

#[tauri::command]
/// The clock a scene would have, without saving it (the form previews edits).
pub fn scene_clock(scene: Scene) -> ClockShape {
    scenes::clock_shape(&scene, cat())
}

/// Start a chat session from a scene (S5): its library seats are the cast.
#[tauri::command]
pub fn scene_play(id: String, user_name: String, state: tauri::State<'_, LibraryState>) -> Result<crate::chat::SessionView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    scenes::start_session(&conn, &id, &user_name)
}

/// The scene a session plays, as it stands (turn, pressure, tracks).
#[tauri::command]
pub fn scene_session_now(session_id: String, state: tauri::State<'_, LibraryState>) -> Result<Option<scenes::SceneNow>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    scenes::session_now(&conn, &session_id, cat())
}

/// The beats of the session's scene, with where each stands in the log.
#[tauri::command]
pub fn scene_beats(session_id: String, state: tauri::State<'_, LibraryState>) -> Result<Vec<scenes::BeatNow>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    scenes::beats_now(&conn, &session_id)
}

/// Tell a beat now. With `test`, the line is marked as a designer's test.
#[tauri::command]
pub fn scene_beat_fire(
    session_id: String,
    key: String,
    test: bool,
    state: tauri::State<'_, LibraryState>,
) -> Result<crate::chat::SessionView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    scenes::fire_beat(&conn, &session_id, &key, test)
}
