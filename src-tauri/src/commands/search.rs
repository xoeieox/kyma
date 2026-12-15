use crate::db::{self, DbState};
use crate::models::{WorldCard, WorldEdge};
use crate::cpu::entities::find_entity_mentions;
use crate::cpu::graph::WorldGraph;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardSearchResult {
    pub card: WorldCard,
    pub relevance: f64,
    pub match_reason: String,
    pub connected_cards: Vec<WorldCard>,
}

/// Core search logic: entity matching + keyword search + graph neighborhood.
/// Callable from both the Tauri command and the surfacing module.
pub fn search_world_inner(
    query: &str,
    cards: &[WorldCard],
    edges: &[WorldEdge],
) -> Vec<CardSearchResult> {
    let accepted: Vec<&WorldCard> = cards.iter().filter(|c| c.status == "accepted").collect();
    if accepted.is_empty() || query.trim().is_empty() {
        return vec![];
    }

    // WorldGraph and find_entity_mentions need owned slices — build refs
    let accepted_owned: Vec<WorldCard> = accepted.iter().map(|c| (*c).clone()).collect();
    let graph = WorldGraph::from_data(&accepted_owned, edges);

    let mut scored: HashMap<String, (f64, String)> = HashMap::new();

    // Strategy 1: fuzzy title matching via entity matcher
    let entity_matches = find_entity_mentions(query, &accepted_owned);
    for m in &entity_matches {
        let score = if m.similarity >= 1.0 { 1.0 } else { 0.5 + m.similarity * 0.4 };
        let reason = if m.similarity >= 1.0 { "title_exact" } else { "title_fuzzy" };
        let entry = scored.entry(m.card_id.clone()).or_insert((0.0, String::new()));
        if score > entry.0 {
            *entry = (score, reason.to_string());
        }
    }

    // Strategy 2: keyword search in card content
    let query_lower = query.to_lowercase();
    let query_tokens: Vec<&str> = query_lower.split_whitespace()
        .filter(|w| w.len() >= 3) // skip short words
        .collect();

    if !query_tokens.is_empty() {
        for card in &accepted_owned {
            let content_lower = card.content.to_lowercase();
            let title_lower = card.title.to_lowercase();
            let combined = format!("{} {}", title_lower, content_lower);

            let matched_count = query_tokens.iter()
                .filter(|t| combined.contains(**t))
                .count();

            if matched_count > 0 {
                let overlap_ratio = matched_count as f64 / query_tokens.len() as f64;
                let score = 0.3 + overlap_ratio * 0.4; // 0.3 to 0.7 range

                let entry = scored.entry(card.id.clone()).or_insert((0.0, String::new()));
                if score > entry.0 {
                    *entry = (score, "content_match".to_string());
                }
            }
        }
    }

    // Build card lookup
    let card_map: HashMap<&str, &WorldCard> = accepted_owned.iter()
        .map(|c| (c.id.as_str(), c))
        .collect();

    // Sort by relevance, take top 10
    let mut results: Vec<(String, f64, String)> = scored.into_iter()
        .map(|(id, (score, reason))| (id, score, reason))
        .collect();
    results.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    results.truncate(10);

    // Build results with 1-hop neighbors
    let matched_ids: HashSet<String> = results.iter().map(|(id, _, _)| id.clone()).collect();
    results.into_iter()
        .filter_map(|(id, relevance, match_reason)| {
            let card = card_map.get(id.as_str())?;
            let neighbors = graph.neighborhood(&id, 1);
            let connected_cards: Vec<WorldCard> = neighbors.iter()
                .filter(|n| *n != &id && !matched_ids.contains(n.as_str()))
                .filter_map(|n| card_map.get(n.as_str()).map(|c| (*c).clone()))
                .collect();

            Some(CardSearchResult {
                card: (*card).clone(),
                relevance,
                match_reason,
                connected_cards,
            })
        })
        .collect()
}

#[tauri::command]
pub fn search_world(
    query: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<CardSearchResult>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let cards = db::list_world_cards(conn)?;
    let edges = db::list_world_edges(conn)?;

    Ok(search_world_inner(&query, &cards, &edges))
}
