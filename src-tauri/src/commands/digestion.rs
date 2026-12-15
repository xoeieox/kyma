use crate::cpu::digestion;
use crate::db::{self, DbState};
use log::info;

#[tauri::command]
pub fn digest_card(
    card_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<digestion::DigestedCard, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let card = db::get_world_card(conn, &card_id)?.ok_or("Card not found")?;
    let edges = db::list_edges_for_card(conn, &card_id)?;
    let game_system = db_state.game_system.lock().map_err(|e| e.to_string())?;

    Ok(digestion::digest_card(&card, edges.len(), game_system.as_deref()))
}

#[tauri::command]
pub fn digest_world_cmd(
    db_state: tauri::State<'_, DbState>,
) -> Result<digestion::DigestedCampaign, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let cards = db::list_world_cards(conn)?;
    let edges = db::list_world_edges(conn)?;
    let game_system = db_state.game_system.lock().map_err(|e| e.to_string())?;

    info!("[digest_world] {} cards, {} edges", cards.len(), edges.len());
    Ok(digestion::digest_campaign(&cards, &edges, game_system.as_deref()))
}

#[tauri::command]
pub fn digest_preview(
    db_state: tauri::State<'_, DbState>,
) -> Result<String, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let cards = db::list_world_cards(conn)?;
    let edges = db::list_world_edges(conn)?;
    let game_system = db_state.game_system.lock().map_err(|e| e.to_string())?;

    let digested = digestion::digest_campaign(&cards, &edges, game_system.as_deref());
    Ok(digestion::digest_preview(&digested))
}
