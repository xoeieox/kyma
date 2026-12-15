pub mod ironsworn;
pub mod generic;
pub mod wwn;

use serde::{Deserialize, Serialize};

use crate::models::WorldCard;

/// System-agnostic narrative nutrients decomposed from mechanical state.
/// All values are 0.0-1.0 normalized scores.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NarrativeNutrients {
    /// How close to resolution (high = near completion, low = just begun).
    pub narrative_momentum: f64,
    /// How much this matters (high = epic stakes, low = minor concern).
    pub emotional_weight: f64,
    /// How tangled with other entities (high = deeply connected, low = isolated).
    pub relational_entanglement: f64,
    /// How much pressure carried (high = unresolved tension, low = at peace).
    pub tension_profile: f64,
    /// Narrative capability descriptions (system-agnostic).
    pub capability_signature: Vec<String>,
}

impl NarrativeNutrients {
    pub fn zero() -> Self {
        Self {
            narrative_momentum: 0.0,
            emotional_weight: 0.0,
            relational_entanglement: 0.0,
            tension_profile: 0.0,
            capability_signature: Vec::new(),
        }
    }
}

/// A single card after digestion.
#[derive(Debug, Clone, Serialize)]
pub struct DigestedCard {
    pub card_id: String,
    pub card_type: String,
    pub title: String,
    pub nutrients: NarrativeNutrients,
    pub source_system: String,
}

/// An entire campaign after digestion.
#[derive(Debug, Clone, Serialize)]
pub struct DigestedCampaign {
    pub cards: Vec<DigestedCard>,
    pub campaign_nutrients: NarrativeNutrients,
}

/// Digest a single card, dispatching to the appropriate system digester.
pub fn digest_card(card: &WorldCard, edge_count: usize, game_system: Option<&str>) -> DigestedCard {
    let nutrients = match game_system {
        Some("ironsworn") => ironsworn::digest_card(card, edge_count),
        Some("wwn") => wwn::digest_card(card, edge_count),
        _ => generic::digest_card(card, edge_count),
    };

    DigestedCard {
        card_id: card.id.clone(),
        card_type: card.card_type.clone(),
        title: card.title.clone(),
        nutrients,
        source_system: game_system.unwrap_or("system_agnostic").to_string(),
    }
}

/// Digest an entire campaign, producing per-card and aggregate nutrients.
pub fn digest_campaign(
    cards: &[WorldCard],
    edges: &[crate::models::WorldEdge],
    game_system: Option<&str>,
) -> DigestedCampaign {
    let edge_counts: std::collections::HashMap<&str, usize> = {
        let mut counts = std::collections::HashMap::new();
        for edge in edges {
            *counts.entry(edge.source_id.as_str()).or_insert(0) += 1;
            *counts.entry(edge.target_id.as_str()).or_insert(0) += 1;
        }
        counts
    };

    let digested_cards: Vec<DigestedCard> = cards
        .iter()
        .filter(|c| c.status == "accepted")
        .map(|c| {
            let ec = edge_counts.get(c.id.as_str()).copied().unwrap_or(0);
            digest_card(c, ec, game_system)
        })
        .collect();

    let campaign_nutrients = aggregate_nutrients(&digested_cards);

    DigestedCampaign {
        cards: digested_cards,
        campaign_nutrients,
    }
}

/// Aggregate nutrients across all cards into campaign-level nutrients.
fn aggregate_nutrients(cards: &[DigestedCard]) -> NarrativeNutrients {
    if cards.is_empty() {
        return NarrativeNutrients::zero();
    }

    let n = cards.len() as f64;
    let mut total_momentum = 0.0;
    let mut total_weight = 0.0;
    let mut total_entanglement = 0.0;
    let mut total_tension = 0.0;
    let mut all_capabilities: Vec<String> = Vec::new();

    for card in cards {
        total_momentum += card.nutrients.narrative_momentum;
        total_weight += card.nutrients.emotional_weight;
        total_entanglement += card.nutrients.relational_entanglement;
        total_tension += card.nutrients.tension_profile;
        all_capabilities.extend(card.nutrients.capability_signature.clone());
    }

    // Deduplicate capabilities
    all_capabilities.sort();
    all_capabilities.dedup();

    NarrativeNutrients {
        narrative_momentum: total_momentum / n,
        emotional_weight: total_weight / n,
        relational_entanglement: total_entanglement / n,
        tension_profile: total_tension / n,
        capability_signature: all_capabilities,
    }
}

/// Human-readable summary of campaign nutrients.
pub fn digest_preview(campaign: &DigestedCampaign) -> String {
    let n = &campaign.campaign_nutrients;
    let mut lines = Vec::new();

    lines.push(format!("Campaign digest ({} cards):", campaign.cards.len()));
    lines.push(format!("  Narrative momentum: {:.0}%", n.narrative_momentum * 100.0));
    lines.push(format!("  Emotional weight:   {:.0}%", n.emotional_weight * 100.0));
    lines.push(format!("  Entanglement:       {:.0}%", n.relational_entanglement * 100.0));
    lines.push(format!("  Tension profile:    {:.0}%", n.tension_profile * 100.0));

    if !n.capability_signature.is_empty() {
        lines.push(format!("  Capabilities: {}", n.capability_signature.join(", ")));
    }

    lines.join("\n")
}
