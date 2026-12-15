use crate::db::{self, DbState};
use crate::models::WorldEdge;
use crate::validation;

#[tauri::command]
pub fn create_edge(
    source_id: String,
    target_id: String,
    edge_type: String,
    label: Option<String>,
    db_state: tauri::State<'_, DbState>,
) -> Result<WorldEdge, String> {
    validation::validate_edge_type(&edge_type)?;
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let now = chrono::Utc::now().to_rfc3339();
    let propagates = db::default_propagates(&edge_type);
    let edge = WorldEdge {
        id: uuid::Uuid::new_v4().to_string(),
        source_id,
        target_id,
        edge_type,
        label,
        weight: 1.0,
        bidirectional: true,
        propagates,
        created_at: now,
    };
    db::insert_world_edge(conn, &edge)?;
    Ok(edge)
}

#[tauri::command]
pub fn update_edge(
    id: String,
    edge_type: String,
    label: Option<String>,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    validation::validate_edge_type(&edge_type)?;
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::update_world_edge(conn, &id, &edge_type, label.as_deref())
}

#[tauri::command]
pub fn delete_edge(
    id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::delete_world_edge(conn, &id)
}

#[tauri::command]
pub fn list_edges_for_card(
    card_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<WorldEdge>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_edges_for_card(conn, &card_id)
}
