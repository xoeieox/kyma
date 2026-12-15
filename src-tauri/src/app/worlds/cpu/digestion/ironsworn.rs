use crate::game_systems::ironsworn::mechanics::{self, IronswornMetadata};
use crate::models::WorldCard;

use super::NarrativeNutrients;

/// Digest an Ironsworn card. If it has metadata, decompose mechanically.
/// If not, fall back to generic digestion.
pub fn digest_card(card: &WorldCard, edge_count: usize) -> NarrativeNutrients {
    if let Some(ref json) = card.metadata_json {
        if let Ok(meta) = mechanics::deserialize_metadata(json) {
            return match meta {
                IronswornMetadata::Character(cs) => digest_character(&cs, edge_count),
                IronswornMetadata::Vow(vow) => digest_vow(&vow),
            };
        }
    }
    // No Ironsworn metadata — use generic
    super::generic::digest_card(card, edge_count)
}

fn digest_character(cs: &mechanics::IronswornCharacterState, edge_count: usize) -> NarrativeNutrients {
    // Narrative momentum: momentum relative to max
    let narrative_momentum = if cs.momentum_max > 0 {
        ((cs.momentum as f64) / (cs.momentum_max as f64)).clamp(0.0, 1.0)
    } else {
        0.0
    };

    // Emotional weight: combination of harm (inverse health/spirit) and invested bonds
    let harm_pressure = 1.0 - ((cs.health as f64 + cs.spirit as f64) / 10.0);
    let bond_investment = (cs.bonds as f64 / 40.0).min(1.0);
    let emotional_weight = (harm_pressure * 0.5 + bond_investment * 0.5).clamp(0.0, 1.0);

    // Relational entanglement: bonds + edge connections
    let bond_score = (cs.bonds as f64 / 40.0).min(1.0);
    let edge_score = (edge_count as f64 / 10.0).min(1.0);
    let relational_entanglement = (bond_score * 0.6 + edge_score * 0.4).clamp(0.0, 1.0);

    // Tension profile: low supply + low health = high tension
    let resource_tension = 1.0 - ((cs.health as f64 + cs.spirit as f64 + cs.supply as f64) / 15.0);
    let tension_profile = resource_tension.clamp(0.0, 1.0);

    // Capability signature: translate asset IDs to narrative descriptions
    let capability_signature: Vec<String> = cs.asset_ids.iter().map(|id| {
        crate::game_systems::ironsworn::data::asset_by_id(id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| id.clone())
    }).collect();

    NarrativeNutrients {
        narrative_momentum,
        emotional_weight,
        relational_entanglement,
        tension_profile,
        capability_signature,
    }
}

fn digest_vow(vow: &mechanics::IronswornVowState) -> NarrativeNutrients {
    let max_progress = 40.0;
    let progress_ratio = (vow.progress as f64) / max_progress;

    // Narrative momentum: how far along
    let narrative_momentum = if vow.fulfilled {
        1.0
    } else if vow.forsaken {
        0.0
    } else {
        progress_ratio
    };

    // Emotional weight: rank determines how much this matters
    let emotional_weight = vow.rank.weight();

    // Tension profile: unresolved vows carry tension inversely proportional to progress
    let tension_profile = if vow.fulfilled || vow.forsaken {
        0.0
    } else {
        (1.0 - progress_ratio) * vow.rank.weight()
    };

    NarrativeNutrients {
        narrative_momentum,
        emotional_weight,
        relational_entanglement: 0.0, // vows don't track this directly
        tension_profile,
        capability_signature: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_systems::ironsworn::mechanics::{
        default_character_state, new_vow, VowRank,
        IronswornMetadata, serialize_metadata,
    };
    use crate::models::WorldCard;

    fn make_card(metadata: Option<&str>) -> WorldCard {
        WorldCard {
            id: "c1".into(), card_type: "tension".into(), title: "Test".into(),
            content: "test".into(), content_known: None, content_learned: None, content_secret: None,
            learned_visible: false, axis_layer: None, seed_resonance: None,
            seed_resonance_note: None, source: "manual".into(), status: "accepted".into(),
            graph_x: None, graph_y: None,
            metadata_json: metadata.map(String::from), is_anchor: false,
            created_at: String::new(), updated_at: String::new(),
        }
    }

    #[test]
    fn test_digest_character_high_momentum() {
        let mut cs = default_character_state();
        cs.momentum = 8;
        cs.bonds = 20; // half max bonds
        let nutrients = digest_character(&cs, 5);
        assert!(nutrients.narrative_momentum > 0.7, "high momentum = high narrative momentum");
        assert!(nutrients.relational_entanglement > 0.2, "bonds contribute to entanglement");
    }

    #[test]
    fn test_digest_character_low_resources() {
        let mut cs = default_character_state();
        cs.health = 1;
        cs.spirit = 1;
        cs.supply = 1;
        let nutrients = digest_character(&cs, 0);
        assert!(nutrients.tension_profile > 0.7, "low resources = high tension");
    }

    #[test]
    fn test_digest_dangerous_vow_halfway() {
        let mut vow = new_vow(VowRank::Dangerous);
        vow.progress = 20; // exactly halfway (5 of 10 boxes)
        let nutrients = digest_vow(&vow);
        assert!((nutrients.narrative_momentum - 0.5).abs() < 0.01);
        assert!((nutrients.emotional_weight - 0.4).abs() < 0.01);
        assert!(nutrients.tension_profile > 0.15);
    }

    #[test]
    fn test_digest_fulfilled_vow() {
        let mut vow = new_vow(VowRank::Epic);
        vow.fulfilled = true;
        let nutrients = digest_vow(&vow);
        assert_eq!(nutrients.narrative_momentum, 1.0);
        assert_eq!(nutrients.tension_profile, 0.0);
    }

    #[test]
    fn test_digest_card_with_metadata() {
        let vow = new_vow(VowRank::Formidable);
        let meta = IronswornMetadata::Vow(vow);
        let json = serialize_metadata(&meta).unwrap();
        let card = make_card(Some(&json));
        let nutrients = digest_card(&card, 3);
        assert_eq!(nutrients.narrative_momentum, 0.0); // no progress yet
        assert!((nutrients.emotional_weight - 0.6).abs() < 0.01); // formidable
    }

    #[test]
    fn test_digest_card_without_metadata_falls_back() {
        let card = make_card(None);
        let nutrients = digest_card(&card, 5);
        // Generic digester should still produce reasonable values
        assert!(nutrients.relational_entanglement > 0.0);
    }
}
