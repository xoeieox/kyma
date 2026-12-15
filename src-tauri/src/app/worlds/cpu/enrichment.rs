use serde::{Deserialize, Serialize};

use crate::cpu::digestion::{self, NarrativeNutrients};
use crate::cpu::propagation::{self, CardMutability};
use crate::models::{SessionCardTouch, WorldCard, WorldEdge};

// --- Core types ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrichmentCandidate {
    pub card: WorldCard,
    pub mutability: CardMutability,
    pub mutable_fields: Vec<String>,
    pub enrichment_priority: f64,
    pub priority_reasons: Vec<String>,
    pub nutrients: NarrativeNutrients,
    pub edge_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrichmentPlan {
    pub enrichment_id: String,
    pub candidates: Vec<EnrichmentCandidate>,
    pub total_cards: usize,
    pub cards_needing_triage: usize,
    pub cards_needing_deepening: usize,
}

// --- Priority scoring ---

fn compute_triage_need(card: &WorldCard) -> (f64, Option<String>) {
    let surface_len = card.content.len();
    let has_known = card.content_known.as_ref().map(|s| !s.is_empty()).unwrap_or(false);
    let has_learned = card.content_learned.as_ref().map(|s| !s.is_empty()).unwrap_or(false);
    let has_secret = card.content_secret.as_ref().map(|s| !s.is_empty()).unwrap_or(false);
    let missing_count = [!has_known, !has_learned, !has_secret].iter().filter(|&&v| v).count();

    if surface_len > 200 && missing_count >= 2 {
        (1.0, Some(format!(
            "Long surface content ({} chars) with {} empty deeper layers — likely contains misplaced information",
            surface_len, missing_count
        )))
    } else if surface_len > 100 && missing_count >= 1 {
        (0.5, Some(format!(
            "Surface content ({} chars) with {} empty deeper layer(s)",
            surface_len, missing_count
        )))
    } else {
        (0.0, None)
    }
}

fn compute_depth_need(card: &WorldCard) -> (f64, Option<String>) {
    let has_known = card.content_known.as_ref().map(|s| !s.is_empty()).unwrap_or(false);
    let has_learned = card.content_learned.as_ref().map(|s| !s.is_empty()).unwrap_or(false);
    let has_secret = card.content_secret.as_ref().map(|s| !s.is_empty()).unwrap_or(false);
    let empty_count = [!has_known, !has_learned, !has_secret].iter().filter(|&&v| v).count();

    match empty_count {
        3 => (1.0, Some("All deeper layers empty — needs full enrichment".to_string())),
        2 => (0.7, Some("Two deeper layers empty".to_string())),
        1 => (0.4, Some("One deeper layer empty".to_string())),
        _ => (0.0, None),
    }
}

fn compute_priority(card: &WorldCard, nutrients: &NarrativeNutrients) -> (f64, Vec<String>) {
    let (triage, triage_reason) = compute_triage_need(card);
    let (depth, depth_reason) = compute_depth_need(card);

    let mut reasons: Vec<String> = Vec::new();
    if let Some(r) = triage_reason { reasons.push(r); }
    if let Some(r) = depth_reason { reasons.push(r); }

    if nutrients.tension_profile > 0.4 {
        reasons.push(format!("High narrative tension ({:.0}%)", nutrients.tension_profile * 100.0));
    }
    if nutrients.relational_entanglement > 0.4 {
        reasons.push(format!("Highly connected ({:.0}%)", nutrients.relational_entanglement * 100.0));
    }

    let priority = (triage * 0.4 + depth * 0.35 + nutrients.tension_profile * 0.15 + nutrients.relational_entanglement * 0.10)
        .clamp(0.0, 1.0);

    (priority, reasons)
}

// --- Plan builder ---

pub fn build_enrichment_plan(
    enrichment_id: &str,
    cards: &[WorldCard],
    edges: &[WorldEdge],
    touches: &[SessionCardTouch],
    game_system: Option<&str>,
) -> EnrichmentPlan {
    // Build edge counts
    let mut edge_counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for edge in edges {
        *edge_counts.entry(edge.source_id.as_str()).or_insert(0) += 1;
        *edge_counts.entry(edge.target_id.as_str()).or_insert(0) += 1;
    }

    let accepted: Vec<&WorldCard> = cards.iter().filter(|c| c.status == "accepted").collect();
    let total_cards = accepted.len();

    let mut candidates: Vec<EnrichmentCandidate> = Vec::new();
    let mut cards_needing_triage = 0;
    let mut cards_needing_deepening = 0;

    for card in &accepted {
        let mutability = propagation::classify_mutability(&card.id, touches);
        let mutable_fields = propagation::mutable_fields(&mutability);

        // Skip cards where no content fields are mutable
        if mutable_fields.is_empty() {
            continue;
        }

        let ec = edge_counts.get(card.id.as_str()).copied().unwrap_or(0);
        let digested = digestion::digest_card(card, ec, game_system);

        let (priority, reasons) = compute_priority(card, &digested.nutrients);

        let (triage_need, _) = compute_triage_need(card);
        let (depth_need, _) = compute_depth_need(card);
        if triage_need > 0.0 { cards_needing_triage += 1; }
        if depth_need > 0.0 { cards_needing_deepening += 1; }

        candidates.push(EnrichmentCandidate {
            card: (*card).clone(),
            mutability,
            mutable_fields,
            enrichment_priority: priority,
            priority_reasons: reasons,
            nutrients: digested.nutrients,
            edge_count: ec,
        });
    }

    // Sort by priority descending
    candidates.sort_by(|a, b| b.enrichment_priority.partial_cmp(&a.enrichment_priority).unwrap_or(std::cmp::Ordering::Equal));

    EnrichmentPlan {
        enrichment_id: enrichment_id.to_string(),
        candidates,
        total_cards,
        cards_needing_triage,
        cards_needing_deepening,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_card(id: &str, content: &str, known: Option<&str>, learned: Option<&str>, secret: Option<&str>) -> WorldCard {
        WorldCard {
            id: id.to_string(),
            card_type: "faction".to_string(),
            title: format!("Card {}", id),
            content: content.to_string(),
            content_known: known.map(String::from),
            content_learned: learned.map(String::from),
            content_secret: secret.map(String::from),
            learned_visible: false,
            axis_layer: None,
            seed_resonance: None,
            seed_resonance_note: None,
            source: "manual".to_string(),
            status: "accepted".to_string(),
            graph_x: None,
            graph_y: None,
            metadata_json: None,
            is_anchor: false,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn test_all_layers_empty_highest_priority() {
        // A card with long surface and no deeper layers should have high priority
        let long_content = "a".repeat(250);
        let card = make_card("c1", &long_content, None, None, None);
        let nutrients = NarrativeNutrients {
            narrative_momentum: 0.5,
            emotional_weight: 0.3,
            relational_entanglement: 0.0,
            tension_profile: 0.0,
            capability_signature: Vec::new(),
        };
        let (priority, reasons) = compute_priority(&card, &nutrients);
        assert!(priority > 0.7, "Long surface + all empty = high priority, got {}", priority);
        assert!(!reasons.is_empty());
    }

    #[test]
    fn test_fully_populated_low_priority() {
        let card = make_card("c2", "short", Some("known"), Some("learned"), Some("secret"));
        let nutrients = NarrativeNutrients::zero();
        let (priority, reasons) = compute_priority(&card, &nutrients);
        assert!(priority < 0.1, "All layers populated = low priority, got {}", priority);
        assert!(reasons.is_empty() || reasons.iter().all(|r| !r.contains("empty")));
    }

    #[test]
    fn test_high_tension_boosts_priority() {
        let card = make_card("c3", "conflict and betrayal abound", None, None, None);
        let nutrients = NarrativeNutrients {
            narrative_momentum: 0.5,
            emotional_weight: 0.5,
            relational_entanglement: 0.5,
            tension_profile: 0.8,
            capability_signature: Vec::new(),
        };
        let (priority, _) = compute_priority(&card, &nutrients);
        // Compare with zero tension
        let nutrients_low = NarrativeNutrients { tension_profile: 0.0, ..nutrients.clone() };
        let (priority_low, _) = compute_priority(&card, &nutrients_low);
        assert!(priority > priority_low, "High tension should boost priority");
    }

    #[test]
    fn test_plan_sorted_by_priority() {
        let cards = vec![
            make_card("c1", "short", Some("k"), Some("l"), Some("s")), // fully populated
            make_card("c2", &"x".repeat(300), None, None, None),       // needs everything
            make_card("c3", "medium length content here", None, Some("l"), None), // partial
        ];
        let plan = build_enrichment_plan("e1", &cards, &[], &[], None);
        assert_eq!(plan.candidates.len(), 3);
        assert_eq!(plan.candidates[0].card.id, "c2", "Highest priority card should be first");
        assert!(plan.candidates[0].enrichment_priority >= plan.candidates[1].enrichment_priority);
        assert!(plan.candidates[1].enrichment_priority >= plan.candidates[2].enrichment_priority);
    }

    #[test]
    fn test_plan_counts() {
        let cards = vec![
            make_card("c1", &"x".repeat(250), None, None, None),       // needs triage + deepening
            make_card("c2", "short", Some("k"), Some("l"), Some("s")), // neither
        ];
        let plan = build_enrichment_plan("e1", &cards, &[], &[], None);
        assert_eq!(plan.total_cards, 2);
        assert_eq!(plan.cards_needing_triage, 1);
        assert_eq!(plan.cards_needing_deepening, 1);
    }
}
