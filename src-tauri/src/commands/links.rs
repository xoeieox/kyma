use crate::cpu::entities;
use crate::db::{self, DbState};
use std::collections::HashSet;

/// Resolve entity mentions in text against existing world cards.
/// Returns matches with byte positions for frontend inline linking.
#[tauri::command]
pub fn resolve_entity_links(
    text: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<entities::EntityMatch>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let cards = db::list_world_cards(conn)?;
    Ok(entities::find_entity_mentions(&text, &cards))
}

/// Walk "contains" edges upward to build a breadcrumb trail.
/// Returns path from root ancestor to the target card.
#[tauri::command]
pub fn get_card_breadcrumb(
    card_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<BreadcrumbItem>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let cards = db::list_world_cards(conn)?;
    let edges = db::list_world_edges(conn)?;

    // Build a map: child_id -> parent_id (from "contains" edges where source contains target)
    let mut parent_map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for edge in &edges {
        if edge.edge_type == "contains" {
            // source_id contains target_id → target's parent is source
            parent_map.insert(edge.target_id.clone(), edge.source_id.clone());
        }
    }

    // Walk upward from the card, collecting ancestors
    let mut trail: Vec<BreadcrumbItem> = Vec::new();
    let mut visited: HashSet<String> = HashSet::new();
    let mut current = card_id.clone();

    // Add the target card itself
    if let Some(c) = cards.iter().find(|c| c.id == card_id) {
        trail.push(BreadcrumbItem { id: c.id.clone(), title: c.title.clone() });
    }
    visited.insert(current.clone());

    // Walk up the containment chain (max 10 to prevent cycles)
    for _ in 0..10 {
        if let Some(parent_id) = parent_map.get(&current) {
            if visited.contains(parent_id) {
                break; // Cycle detected
            }
            if let Some(parent) = cards.iter().find(|c| c.id == *parent_id) {
                trail.push(BreadcrumbItem { id: parent.id.clone(), title: parent.title.clone() });
                visited.insert(parent_id.clone());
                current = parent_id.clone();
            } else {
                break;
            }
        } else {
            break; // No parent — reached root
        }
    }

    // Reverse so it goes root → ... → parent → card
    trail.reverse();
    Ok(trail)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BreadcrumbItem {
    pub id: String,
    pub title: String,
}
