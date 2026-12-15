use crate::models::{Seed, WorldCard, WorldEdge};
use std::collections::HashMap;

use super::entities::{self, EntityMatch};
use super::graph::WorldGraph;

/// Structural context computed by the CPU layer — exposed to frontend for transparency.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StructuralContext {
    pub card_count: i32,
    pub edge_count: i32,
    pub card_counts_by_type: HashMap<String, i32>,
    pub gaps: Vec<String>,
    pub entity_matches: Vec<EntityMatch>,
    pub graph_components: i32,
    pub isolated_nodes: Vec<String>,
}

/// Full CPU enrichment result: the LLM context string + structural context for frontend.
pub struct CpuEnrichment {
    pub llm_context: String,
    pub structural_context: StructuralContext,
}

/// Run all CPU enrichment and build the LLM context string.
pub fn enrich(
    seed: &Option<Seed>,
    cards: &[WorldCard],
    edges: &[WorldEdge],
    gm_text: &str,
    phase: &str,
    exchange_number: i32,
) -> CpuEnrichment {
    enrich_with_system(seed, cards, edges, gm_text, phase, exchange_number, None)
}

/// Run all CPU enrichment with optional game system awareness.
pub fn enrich_with_system(
    seed: &Option<Seed>,
    cards: &[WorldCard],
    edges: &[WorldEdge],
    gm_text: &str,
    phase: &str,
    exchange_number: i32,
    game_system: Option<&str>,
) -> CpuEnrichment {
    let accepted: Vec<&WorldCard> = cards.iter().filter(|c| c.status == "accepted").collect();
    let accepted_owned: Vec<WorldCard> = accepted.iter().map(|c| (*c).clone()).collect();
    let accepted_ids: std::collections::HashSet<&str> = accepted.iter().map(|c| c.id.as_str()).collect();
    let accepted_edges: Vec<WorldEdge> = edges.iter()
        .filter(|e| accepted_ids.contains(e.source_id.as_str()) && accepted_ids.contains(e.target_id.as_str()))
        .cloned()
        .collect();
    let graph = WorldGraph::from_data(&accepted_owned, &accepted_edges);

    // Entity matching against GM input (includes all cards for fuzzy matching)
    let entity_matches = entities::find_entity_mentions(gm_text, cards);

    // Graph analysis
    let components = graph.connected_components();
    let isolated = graph.isolated_nodes();
    let isolated_titles: Vec<String> = isolated
        .iter()
        .filter_map(|id| cards.iter().find(|c| c.id == *id))
        .map(|c| c.title.clone())
        .collect();

    // Card type counts
    let mut type_counts: HashMap<String, i32> = HashMap::new();
    for card in &accepted {
        *type_counts.entry(card.card_type.clone()).or_insert(0) += 1;
    }

    // Gaps
    let mut gaps = detect_gaps(seed, &accepted, edges, &graph, &type_counts);

    // Game-system-specific gaps
    if let Some("ironsworn") = game_system {
        let is_gaps = crate::game_systems::ironsworn::context::detect_ironsworn_gaps(cards);
        gaps.extend(is_gaps);
    }
    if let Some("wwn") = game_system {
        let wwn_gaps = crate::game_systems::wwn::context::detect_wwn_gaps(cards);
        gaps.extend(wwn_gaps);
    }

    // Build the LLM context string
    let mut llm_context = build_llm_context_string(
        seed,
        &accepted,
        edges,
        &entity_matches,
        &gaps,
        cards,
        phase,
        exchange_number,
    );

    // Append game-system-specific context
    if let Some("ironsworn") = game_system {
        let is_context = crate::game_systems::ironsworn::context::summarize_mechanical_state(cards);
        llm_context = format!("{}\n\n{}", llm_context, is_context);
    }
    if let Some("wwn") = game_system {
        let wwn_context = crate::game_systems::wwn::context::summarize_mechanical_state(cards);
        llm_context = format!("{}\n\n{}", llm_context, wwn_context);
    }

    let structural_context = StructuralContext {
        card_count: accepted.len() as i32,
        edge_count: edges.len() as i32,
        card_counts_by_type: type_counts,
        gaps,
        entity_matches,
        graph_components: components.len() as i32,
        isolated_nodes: isolated_titles,
    };

    CpuEnrichment {
        llm_context,
        structural_context,
    }
}

/// Build the LLM context string from enriched world state.
fn build_llm_context_string(
    seed: &Option<Seed>,
    accepted: &[&WorldCard],
    edges: &[WorldEdge],
    entity_matches: &[EntityMatch],
    gaps: &[String],
    all_cards: &[WorldCard],
    phase: &str,
    exchange_number: i32,
) -> String {
    let mut sections: Vec<String> = Vec::new();

    // Seed
    if let Some(s) = seed {
        sections.push(format!("**Seed (the center):** {}", s.center_text));

        let mut axis_parts: Vec<String> = Vec::new();
        if let Some(ref above) = s.axis_above {
            axis_parts.push(format!("Above: {}", above));
        }
        if let Some(ref here) = s.axis_here {
            axis_parts.push(format!("Here: {}", here));
        }
        if let Some(ref below) = s.axis_below {
            axis_parts.push(format!("Below: {}", below));
        }
        if !axis_parts.is_empty() {
            sections.push(format!("**Axis:**\n{}", axis_parts.join("\n")));
        }
    } else {
        sections.push("No seed has been planted yet.".to_string());
    }

    // Cards with resonance info (all content layers visible to LLM)
    if !accepted.is_empty() {
        let card_lines: Vec<String> = accepted
            .iter()
            .map(|card| {
                let layer = card.axis_layer.as_deref().unwrap_or("unplaced");
                let resonance = card
                    .seed_resonance
                    .map(|r| format!(" [resonance: {:.1}]", r))
                    .unwrap_or_default();
                let mut line = format!(
                    "- [{}] {} ({}){}: {}",
                    card.card_type, card.title, layer, resonance, card.content
                );
                if let Some(ref known) = card.content_known {
                    if !known.is_empty() {
                        line.push_str(&format!("\n  [known]: {}", known));
                    }
                }
                if let Some(ref learned) = card.content_learned {
                    if !learned.is_empty() {
                        line.push_str(&format!("\n  [learned]: {}", learned));
                    }
                }
                if let Some(ref secret) = card.content_secret {
                    if !secret.is_empty() {
                        line.push_str(&format!("\n  [secret]: {}", secret));
                    }
                }
                line
            })
            .collect();
        sections.push(format!(
            "**World cards ({} total):**\n{}",
            accepted.len(),
            card_lines.join("\n")
        ));
    } else {
        sections.push("No world cards exist yet.".to_string());
    }

    // Edges
    if !edges.is_empty() {
        let edge_lines: Vec<String> = edges
            .iter()
            .map(|e| {
                let source = find_card_title(all_cards, &e.source_id);
                let target = find_card_title(all_cards, &e.target_id);
                let label = e.label.as_deref().unwrap_or("");
                format!("- {} --[{}]--> {} {}", source, e.edge_type, target, label)
            })
            .collect();
        sections.push(format!(
            "**Connections ({}):**\n{}",
            edges.len(),
            edge_lines.join("\n")
        ));
    }

    // Entity matches from GM input
    if !entity_matches.is_empty() {
        let match_lines: Vec<String> = entity_matches
            .iter()
            .map(|m| format!("- \"{}\" matches card [{}]", m.matched_text, m.card_title))
            .collect();
        sections.push(format!(
            "**Entities the GM mentioned:**\n{}",
            match_lines.join("\n")
        ));
    }

    // Gaps
    if !gaps.is_empty() {
        sections.push(format!("**Gaps to explore:**\n{}", gaps.join("\n")));
    }

    // Phase context
    sections.push(format!(
        "**Exploration:** phase={}, exchange #{}",
        phase, exchange_number
    ));

    sections.join("\n\n")
}

fn find_card_title(cards: &[WorldCard], id: &str) -> String {
    cards
        .iter()
        .find(|c| c.id == id)
        .map(|c| c.title.clone())
        .unwrap_or_else(|| format!("[{}]", &id[..8.min(id.len())]))
}

/// Enhanced gap detection using graph analysis.
fn detect_gaps(
    seed: &Option<Seed>,
    cards: &[&WorldCard],
    edges: &[WorldEdge],
    graph: &WorldGraph,
    type_counts: &HashMap<String, i32>,
) -> Vec<String> {
    let mut gaps = Vec::new();

    // Axis gaps
    if let Some(s) = seed {
        if s.axis_above.is_none() {
            gaps.push("- The 'above' axis (cosmology, themes) hasn't been explored yet.".into());
        }
        if s.axis_here.is_none() {
            gaps.push("- The 'here' axis (lived world, factions) hasn't been explored yet.".into());
        }
        if s.axis_below.is_none() {
            gaps.push(
                "- The 'below' axis (history, buried conflicts) hasn't been explored yet.".into(),
            );
        }
    }

    if cards.is_empty() {
        gaps.push("- No world cards exist yet.".into());
        return gaps;
    }

    // Type balance
    if !type_counts.contains_key("npc") && cards.len() >= 3 {
        gaps.push("- No NPC cards yet — who are the people in this world?".into());
    }
    if !type_counts.contains_key("tension") && cards.len() >= 3 {
        gaps.push("- No tension cards yet — what conflicts drive this world?".into());
    }
    if !type_counts.contains_key("history") && cards.len() >= 4 {
        gaps.push("- No history cards yet — what happened before?".into());
    }

    // Axis layer balance
    let above_count = cards.iter().filter(|c| c.axis_layer.as_deref() == Some("above")).count();
    let below_count = cards.iter().filter(|c| c.axis_layer.as_deref() == Some("below")).count();
    let unplaced = cards.iter().filter(|c| c.axis_layer.is_none()).count();

    if cards.len() >= 4 && above_count == 0 {
        gaps.push("- No cards placed on the 'above' axis layer.".into());
    }
    if cards.len() >= 4 && below_count == 0 {
        gaps.push("- No cards placed on the 'below' axis layer.".into());
    }
    if unplaced > 2 {
        gaps.push(format!("- {} cards have no axis layer assigned.", unplaced));
    }

    // Graph structure gaps
    let isolated = graph.isolated_nodes();
    let isolated_titles: Vec<&str> = isolated
        .iter()
        .filter_map(|id| cards.iter().find(|c| c.id == *id))
        .map(|c| c.title.as_str())
        .collect();
    if !isolated_titles.is_empty() && edges.len() >= 1 {
        gaps.push(format!(
            "- Disconnected cards (no relationships): {}",
            isolated_titles.join(", ")
        ));
    }

    let leaves = graph.leaf_nodes();
    let leaf_titles: Vec<&str> = leaves
        .iter()
        .filter_map(|id| cards.iter().find(|c| c.id == *id))
        .map(|c| c.title.as_str())
        .collect();
    if leaf_titles.len() >= 3 && edges.len() >= 3 {
        gaps.push(format!(
            "- {} cards have only one connection — potential for more relationships: {}",
            leaf_titles.len(),
            leaf_titles.iter().take(4).copied().collect::<Vec<_>>().join(", ")
        ));
    }

    // Connected components (fragmented world)
    let components = graph.connected_components();
    if components.len() > 1 && edges.len() >= 2 {
        gaps.push(format!(
            "- The world graph has {} disconnected clusters — what connects them?",
            components.len()
        ));
    }

    gaps
}
