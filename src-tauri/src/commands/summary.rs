use crate::cpu::graph::WorldGraph;
use crate::db::{self, DbState};
use std::collections::HashMap;

#[derive(serde::Serialize)]
pub struct WorldSummary {
    pub seed_center: Option<String>,
    pub axis_above: Option<String>,
    pub axis_here: Option<String>,
    pub axis_below: Option<String>,
    pub card_count: i32,
    pub edge_count: i32,
    pub cards_by_type: HashMap<String, i32>,
    pub cards_by_layer: HashMap<String, i32>,
    pub graph_components: i32,
    pub exchange_count: i32,
}

#[tauri::command]
pub fn get_world_summary(
    db_state: tauri::State<'_, DbState>,
) -> Result<WorldSummary, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let seed = db::get_seed(conn)?;
    let cards = db::list_world_cards(conn)?;
    let edges = db::list_world_edges(conn)?;
    let exchange_count = db::count_all_exchanges(conn)?;

    let accepted: Vec<_> = cards.iter().filter(|c| c.status == "accepted").collect();

    let mut cards_by_type: HashMap<String, i32> = HashMap::new();
    let mut cards_by_layer: HashMap<String, i32> = HashMap::new();
    for card in &accepted {
        *cards_by_type.entry(card.card_type.clone()).or_insert(0) += 1;
        let layer = card.axis_layer.as_deref().unwrap_or("unplaced").to_string();
        *cards_by_layer.entry(layer).or_insert(0) += 1;
    }

    let graph = WorldGraph::from_data(&cards, &edges);
    let components = graph.connected_components();

    Ok(WorldSummary {
        seed_center: seed.as_ref().map(|s| s.center_text.clone()),
        axis_above: seed.as_ref().and_then(|s| s.axis_above.clone()),
        axis_here: seed.as_ref().and_then(|s| s.axis_here.clone()),
        axis_below: seed.as_ref().and_then(|s| s.axis_below.clone()),
        card_count: accepted.len() as i32,
        edge_count: edges.len() as i32,
        cards_by_type,
        cards_by_layer,
        graph_components: components.len() as i32,
        exchange_count,
    })
}
