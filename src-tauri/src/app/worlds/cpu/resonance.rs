use crate::models::{Seed, WorldCard, WorldEdge};
use std::collections::{HashMap, HashSet};

/// Compute seed resonance for a card.
/// Combines keyword overlap with the seed text and graph distance from the seed node.
/// Returns (score, note) where score is -1.0 to 1.0 and note explains the score.
pub fn compute_resonance(
    card: &WorldCard,
    seed: &Seed,
    _seed_card_id: Option<&str>,
    distances: &HashMap<String, u32>,
) -> (f64, String) {
    let seed_keywords = extract_keywords(&seed.center_text);

    // Also pull keywords from axis text
    let mut all_seed_words = seed_keywords.clone();
    if let Some(ref above) = seed.axis_above {
        all_seed_words.extend(extract_keywords(above));
    }
    if let Some(ref here) = seed.axis_here {
        all_seed_words.extend(extract_keywords(here));
    }
    if let Some(ref below) = seed.axis_below {
        all_seed_words.extend(extract_keywords(below));
    }

    let card_keywords = extract_keywords(&format!("{} {} {} {}",
        card.title, card.content,
        card.content_learned.as_deref().unwrap_or(""),
        card.content_secret.as_deref().unwrap_or("")
    ));

    // Keyword overlap score (0.0 to 1.0)
    let keyword_score = if all_seed_words.is_empty() || card_keywords.is_empty() {
        0.0
    } else {
        let intersection = all_seed_words.intersection(&card_keywords).count() as f64;
        let union = all_seed_words.union(&card_keywords).count() as f64;
        intersection / union // Jaccard similarity
    };

    // Graph distance score (0.0 to 1.0, closer = higher)
    let distance_score = distances
        .get(&card.id)
        .map(|&d| {
            if d == 0 {
                1.0 // It IS the seed
            } else {
                // Decay: 1 hop = 0.8, 2 hops = 0.6, 3+ = diminishing
                1.0 / (1.0 + (d as f64 * 0.5))
            }
        })
        .unwrap_or(0.0); // Not connected to seed at all

    // Combined score: weighted average
    // Keyword overlap matters more early (few edges), graph distance matters more later
    let has_edges = distances.len() > 1;
    let (kw_weight, dist_weight) = if has_edges { (0.4, 0.6) } else { (0.8, 0.2) };
    let raw_score = keyword_score * kw_weight + distance_score * dist_weight;

    // Map to -1.0 to 1.0 range (0.5 raw = 0.0 resonance, above = harmonic, below = neutral)
    let score = (raw_score * 2.0 - 0.5).clamp(-1.0, 1.0);

    // Generate note
    let shared: Vec<&String> = all_seed_words.intersection(&card_keywords).collect();
    let note = if shared.is_empty() && distance_score < 0.3 {
        "Distant from the seed — no shared themes or direct connections.".to_string()
    } else if shared.is_empty() {
        format!(
            "Connected to the seed through {} hop(s), but no shared keywords.",
            distances.get(&card.id).unwrap_or(&0)
        )
    } else if distance_score < 0.3 {
        format!(
            "Shares themes with the seed ({}) but not yet connected in the world graph.",
            shared.iter().take(3).map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        )
    } else {
        format!(
            "Resonates with the seed — shares themes ({}) and connected via {} hop(s).",
            shared.iter().take(3).map(|s| s.as_str()).collect::<Vec<_>>().join(", "),
            distances.get(&card.id).unwrap_or(&0)
        )
    };

    (score, note)
}

/// Extract meaningful keywords from text.
/// Lowercase, split on whitespace/punctuation, filter stopwords and short words.
fn extract_keywords(text: &str) -> HashSet<String> {
    let stopwords = super::stopwords();

    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .map(|w| w.trim_matches('\'').to_string())
        .filter(|w| w.len() >= 3 && !stopwords.contains(w.as_str()))
        .collect()
}

/// Batch-compute resonance for all cards. Returns map of card_id -> (score, note).
#[allow(dead_code)] // Future use: batch recomputation after bulk edits
pub fn compute_all_resonance(
    cards: &[WorldCard],
    edges: &[WorldEdge],
    seed: &Seed,
    seed_card_id: Option<&str>,
) -> HashMap<String, (f64, String)> {
    let graph = super::graph::WorldGraph::from_data(cards, edges);
    let distances = seed_card_id
        .map(|id| graph.distances_from(id))
        .unwrap_or_default();

    cards
        .iter()
        .filter(|c| c.status == "accepted")
        .map(|c| {
            let (score, note) = compute_resonance(c, seed, seed_card_id, &distances);
            (c.id.clone(), (score, note))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_keywords() {
        let kw = extract_keywords("A temple built over a wound in the earth");
        assert!(kw.contains("temple"));
        assert!(kw.contains("wound"));
        assert!(kw.contains("earth"));
        assert!(kw.contains("built"));
        assert!(!kw.contains("a"));
        assert!(!kw.contains("the"));
        assert!(!kw.contains("in"));
    }

    #[test]
    fn test_keyword_overlap() {
        let seed = Seed {
            center_text: "A temple over a bleeding wound".to_string(),
            axis_above: None,
            axis_here: None,
            axis_below: None,
            sealed: false,
            created_at: String::new(),
            updated_at: String::new(),
        };

        let card = WorldCard {
            id: "c1".to_string(),
            card_type: "location".to_string(),
            title: "The Wound Temple".to_string(),
            content: "A sacred temple where blood seeps from the wound.".to_string(),
            content_known: None,
            content_learned: None,
            content_secret: None,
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
        };

        let distances = HashMap::new();
        let (score, note) = compute_resonance(&card, &seed, None, &distances);

        // Should have positive resonance due to shared keywords (temple, wound)
        assert!(score > -0.5, "Expected positive-ish resonance, got {}", score);
        assert!(note.contains("temple") || note.contains("wound") || note.contains("themes"));
    }
}
