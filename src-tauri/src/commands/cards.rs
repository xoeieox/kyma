use crate::db::{self, DbState};
use crate::models::WorldCard;
use crate::validation;
use std::collections::HashSet;

#[tauri::command]
pub fn list_world_cards(
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<WorldCard>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_world_cards(conn)
}

#[tauri::command]
pub fn get_world_card(
    id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Option<WorldCard>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::get_world_card(conn, &id)
}

#[tauri::command]
pub fn create_world_card(
    card_type: String,
    title: String,
    content: String,
    content_known: Option<String>,
    content_learned: Option<String>,
    content_secret: Option<String>,
    axis_layer: Option<String>,
    db_state: tauri::State<'_, DbState>,
) -> Result<WorldCard, String> {
    validation::validate_card_type(&card_type)?;
    validation::validate_axis_layer(axis_layer.as_deref())?;
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let now = chrono::Utc::now().to_rfc3339();
    let card = WorldCard {
        id: uuid::Uuid::new_v4().to_string(),
        card_type,
        title,
        content,
        content_known,
        content_learned,
        content_secret,
        learned_visible: false,
        axis_layer,
        seed_resonance: None,
        seed_resonance_note: None,
        source: "manual".to_string(),
        status: "accepted".to_string(),
        graph_x: None,
        graph_y: None,
        metadata_json: None,
        is_anchor: false,
        created_at: now.clone(),
        updated_at: now,
    };
    db::insert_world_card(conn, &card)?;
    Ok(card)
}

#[tauri::command]
pub fn update_world_card(
    id: String,
    title: String,
    content: String,
    content_known: Option<String>,
    content_learned: Option<String>,
    content_secret: Option<String>,
    learned_visible: bool,
    card_type: String,
    axis_layer: Option<String>,
    db_state: tauri::State<'_, DbState>,
) -> Result<WorldCard, String> {
    validation::validate_card_type(&card_type)?;
    validation::validate_axis_layer(axis_layer.as_deref())?;
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::update_world_card(
        conn, &id, &title, &content,
        content_known.as_deref(), content_learned.as_deref(), content_secret.as_deref(),
        learned_visible, &card_type, axis_layer.as_deref(),
    )?;
    db::get_world_card(conn, &id)?.ok_or("Card not found after update".into())
}

#[tauri::command]
pub fn delete_world_card(
    id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::delete_world_card(conn, &id)
}

#[tauri::command]
pub fn get_world_graph(
    db_state: tauri::State<'_, DbState>,
) -> Result<crate::models::WorldGraph, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let cards = db::list_world_cards(conn)?;
    let edges = db::list_world_edges(conn)?;
    let nodes: Vec<WorldCard> = cards.into_iter().filter(|c| c.status == "accepted").collect();
    let accepted_ids: HashSet<&str> = nodes.iter().map(|c| c.id.as_str()).collect();
    let filtered_edges = edges.into_iter()
        .filter(|e| accepted_ids.contains(e.source_id.as_str()) && accepted_ids.contains(e.target_id.as_str()))
        .collect();
    Ok(crate::models::WorldGraph {
        nodes,
        edges: filtered_edges,
    })
}

/// Toggle the learned_visible flag on a card (quick action without full update).
#[tauri::command]
pub fn toggle_learned_visible(
    card_id: String,
    visible: bool,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::toggle_learned_visible(conn, &card_id, visible)
}

/// Flag a card as a world anchor — load-bearing for the world's spirit.
/// Anchored cards inform primitive derivation and ground every enrichment batch.
/// Only accepted cards can be anchored — anchoring a proposed card would silently
/// have no effect on derivation/enrichment (both filter to accepted) until acceptance.
#[tauri::command]
pub fn set_card_anchor(
    card_id: String,
    is_anchor: bool,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let card = db::get_world_card(conn, &card_id)?
        .ok_or_else(|| format!("Card {} not found", card_id))?;
    if card.status != "accepted" {
        return Err(format!(
            "Cannot anchor card '{}' — only accepted cards can be anchored (current status: {})",
            card.title, card.status
        ));
    }
    db::set_card_anchor(conn, &card_id, is_anchor)
}

#[tauri::command]
pub fn list_anchor_cards(
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<WorldCard>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_anchor_cards(conn)
}

#[tauri::command]
pub fn set_campaign_plot_seed(
    campaign_id: String,
    card_id: String,
    is_plot_seed: bool,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::set_campaign_plot_seed(conn, &campaign_id, &card_id, is_plot_seed)
}

#[tauri::command]
pub fn list_campaign_plot_seed_cards(
    campaign_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<WorldCard>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_campaign_plot_seed_cards(conn, &campaign_id)
}

// --- Player view commands (content filtered for player visibility) ---

#[tauri::command]
pub fn get_player_world_cards(
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<WorldCard>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_player_world_cards(conn)
}

#[tauri::command]
pub fn get_player_world_card(
    id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Option<WorldCard>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::get_player_world_card(conn, &id)
}

// --- Per-character Known visibility commands ---

#[tauri::command]
pub fn set_known_visibility(
    card_id: String,
    character_ids: Vec<String>,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let refs: Vec<&str> = character_ids.iter().map(|s| s.as_str()).collect();
    db::set_card_known_visibility(conn, &card_id, &refs)
}

#[tauri::command]
pub fn get_known_visibility(
    card_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<String>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::get_card_known_visibility(conn, &card_id)
}

#[tauri::command]
pub fn get_character_world_cards(
    character_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<WorldCard>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_character_world_cards(conn, &character_id)
}

#[tauri::command]
pub fn get_character_world_card(
    character_id: String,
    card_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Option<WorldCard>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::get_character_world_card(conn, &character_id, &card_id)
}
