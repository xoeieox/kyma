use crate::models::WorldCard;

use super::NarrativeNutrients;

/// Heuristic-based digestion for cards without game-system metadata.
/// Uses content analysis and edge count as proxies for narrative nutrients.
pub fn digest_card(card: &WorldCard, edge_count: usize) -> NarrativeNutrients {
    let content = &card.content;
    let has_known = card.content_known.as_ref().map(|s| !s.is_empty()).unwrap_or(false);
    let has_learned = card.content_learned.as_ref().map(|s| !s.is_empty()).unwrap_or(false);
    let has_secret = card.content_secret.as_ref().map(|s| !s.is_empty()).unwrap_or(false);

    // Emotional weight: deeper content layers = more narratively significant
    let deeper_count = [has_known, has_learned, has_secret].iter().filter(|&&v| v).count();
    let layer_depth = match deeper_count {
        3 => 1.0,
        2 => 0.8,
        1 => 0.5,
        _ => 0.3,
    };
    let content_length_score = (content.len() as f64 / 500.0).min(1.0);
    let emotional_weight = (layer_depth * 0.6 + content_length_score * 0.4).clamp(0.0, 1.0);

    // Relational entanglement: edge connections
    let relational_entanglement = (edge_count as f64 / 8.0).min(1.0);

    // Tension profile: keyword heuristic
    let tension_keywords = ["conflict", "tension", "threat", "danger", "war", "struggle",
        "fear", "betrayal", "secret", "hidden", "forbidden", "dark", "enemy", "rival"];
    let lower = content.to_lowercase();
    let keyword_hits = tension_keywords.iter().filter(|k| lower.contains(*k)).count();
    let card_type_tension = match card.card_type.as_str() {
        "tension" => 0.5,
        "history" => 0.2,
        _ => 0.0,
    };
    let tension_profile = ((keyword_hits as f64 * 0.15) + card_type_tension).clamp(0.0, 1.0);

    NarrativeNutrients {
        narrative_momentum: 0.5, // no mechanical state = assume mid-story
        emotional_weight,
        relational_entanglement,
        tension_profile,
        capability_signature: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::WorldCard;

    fn make_card_full(card_type: &str, content: &str, known: Option<&str>, learned: Option<&str>, secret: Option<&str>) -> WorldCard {
        WorldCard {
            id: "c1".into(), card_type: card_type.into(), title: "Test".into(),
            content: content.into(),
            content_known: known.map(String::from),
            content_learned: learned.map(String::from),
            content_secret: secret.map(String::from),
            learned_visible: false, axis_layer: None, seed_resonance: None,
            seed_resonance_note: None, source: "manual".into(), status: "accepted".into(),
            graph_x: None, graph_y: None, metadata_json: None, is_anchor: false,
            created_at: String::new(), updated_at: String::new(),
        }
    }

    fn make_card(card_type: &str, content: &str, learned: Option<&str>, secret: Option<&str>) -> WorldCard {
        make_card_full(card_type, content, None, learned, secret)
    }

    #[test]
    fn test_deep_content_high_weight() {
        let card = make_card_full("npc", "A mysterious figure", Some("known layer"), Some("learned layer"), Some("secret layer"));
        let nutrients = digest_card(&card, 3);
        assert!(nutrients.emotional_weight > 0.5, "all deeper layers populated = high emotional weight, got {}", nutrients.emotional_weight);
    }

    #[test]
    fn test_tension_card_high_tension() {
        let card = make_card("tension", "A dark conflict threatens the city", None, None);
        let nutrients = digest_card(&card, 0);
        assert!(nutrients.tension_profile > 0.5, "tension card + keywords = high tension");
    }

    #[test]
    fn test_many_edges_high_entanglement() {
        let card = make_card("faction", "The merchant guild", None, None);
        let nutrients = digest_card(&card, 8);
        assert_eq!(nutrients.relational_entanglement, 1.0, "8+ edges = max entanglement");
    }
}
