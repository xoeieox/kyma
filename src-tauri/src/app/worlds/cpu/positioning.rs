use crate::models::WorldCard;

/// Suggest an axis layer for a card based on content analysis.
/// Returns None if no strong signal is detected.
pub fn suggest_axis_layer(content: &str) -> Option<String> {
    let lower = content.to_lowercase();

    let above_signals = [
        "god", "gods", "divine", "deity", "deities", "cosmic", "celestial", "heaven",
        "heavens", "fate", "destiny", "stars", "sky", "prophecy", "oracle", "sacred",
        "transcendent", "eternal", "immortal", "spirit", "spirits", "pantheon", "myth",
        "creation", "primordial", "cosmic force", "overarching", "theme",
    ];
    let below_signals = [
        "ancient", "long ago", "before the", "centuries", "millennia", "once was",
        "buried", "forgotten", "lost", "ruins", "ruin", "underworld", "underground",
        "beneath", "deep", "depths", "tomb", "crypt", "grave", "dead", "ancestor",
        "ancestors", "history", "historical", "legacy", "origin", "founding", "old war",
        "fell", "collapse", "extinction", "before time", "ages past",
    ];
    let here_signals = [
        "currently", "now", "today", "the people", "citizens", "inhabitants",
        "traders", "merchants", "soldiers", "guards", "council", "government",
        "market", "tavern", "street", "city", "town", "village", "port",
        "trade", "commerce", "politics", "faction", "guild", "daily", "everyday",
    ];

    let above_score: usize = above_signals.iter().filter(|s| lower.contains(*s)).count();
    let here_score: usize = here_signals.iter().filter(|s| lower.contains(*s)).count();
    let below_score: usize = below_signals.iter().filter(|s| lower.contains(*s)).count();

    let max = above_score.max(here_score).max(below_score);
    if max == 0 {
        return None;
    }

    // Need at least a 2-signal lead or 2+ signals to be confident
    if max < 2 {
        return None;
    }

    if above_score == max && above_score > here_score && above_score > below_score {
        Some("above".to_string())
    } else if below_score == max && below_score > here_score && below_score > above_score {
        Some("below".to_string())
    } else if here_score == max && here_score > above_score && here_score > below_score {
        Some("here".to_string())
    } else {
        None // Ambiguous
    }
}

/// Suggest which existing card a new card should connect to,
/// based on keyword overlap between the new card's content and existing card titles/content.
pub fn suggest_connections(
    new_card: &WorldCard,
    existing_cards: &[WorldCard],
) -> Vec<(String, String)> {
    // (card_id, reason)
    let new_words: std::collections::HashSet<String> = extract_content_words(
        &format!("{} {}", new_card.title, new_card.content),
    );

    let mut suggestions: Vec<(String, String, usize)> = Vec::new();

    for card in existing_cards {
        if card.id == new_card.id || card.status != "accepted" {
            continue;
        }
        let card_words = extract_content_words(&format!("{} {}", card.title, card.content));
        let shared: Vec<&String> = new_words.intersection(&card_words).collect();
        if shared.len() >= 2 {
            let reason = format!(
                "shares: {}",
                shared.iter().take(3).map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
            );
            suggestions.push((card.id.clone(), reason, shared.len()));
        }
    }

    suggestions.sort_by(|a, b| b.2.cmp(&a.2));
    suggestions
        .into_iter()
        .take(3)
        .map(|(id, reason, _)| (id, reason))
        .collect()
}

fn extract_content_words(text: &str) -> std::collections::HashSet<String> {
    let stopwords = super::stopwords();

    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.to_string())
        .filter(|w| w.len() >= 3 && !stopwords.contains(w.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_suggest_above() {
        assert_eq!(
            suggest_axis_layer("The gods and divine spirits watch from the heavens"),
            Some("above".to_string())
        );
    }

    #[test]
    fn test_suggest_below() {
        assert_eq!(
            suggest_axis_layer("Long ago, the ancient ruins were buried beneath the earth"),
            Some("below".to_string())
        );
    }

    #[test]
    fn test_suggest_here() {
        assert_eq!(
            suggest_axis_layer("The merchants and traders fill the city market daily"),
            Some("here".to_string())
        );
    }

    #[test]
    fn test_ambiguous() {
        assert_eq!(suggest_axis_layer("A simple rock"), None);
    }
}
