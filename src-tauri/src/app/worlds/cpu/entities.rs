use crate::models::WorldCard;

/// A matched entity in GM text.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EntityMatch {
    pub card_id: String,
    pub card_title: String,
    pub matched_text: String,
    pub similarity: f64,
    pub start: usize,
    pub end: usize,
}

/// Find mentions of existing world card titles in freeform GM text.
/// Uses normalized Levenshtein distance with a threshold.
pub fn find_entity_mentions(gm_text: &str, cards: &[WorldCard]) -> Vec<EntityMatch> {
    let gm_lower = gm_text.to_lowercase();
    let mut matches: Vec<EntityMatch> = Vec::new();

    for card in cards {
        if card.status != "accepted" {
            continue;
        }

        let title_lower = card.title.to_lowercase();
        let title_words: Vec<&str> = title_lower.split_whitespace().collect();

        // Strategy 1: exact substring match (case-insensitive)
        if let Some(pos) = gm_lower.find(&title_lower) {
            matches.push(EntityMatch {
                card_id: card.id.clone(),
                card_title: card.title.clone(),
                matched_text: gm_text[pos..pos + title_lower.len()].to_string(),
                similarity: 1.0,
                start: pos,
                end: pos + title_lower.len(),
            });
            continue;
        }

        // Strategy 2: fuzzy match using sliding window over GM text words
        let gm_words: Vec<&str> = gm_lower.split_whitespace().collect();
        let window_size = title_words.len();
        if window_size == 0 || gm_words.len() < window_size {
            continue;
        }

        for i in 0..=gm_words.len() - window_size {
            let window: String = gm_words[i..i + window_size].join(" ");
            let sim = normalized_similarity(&window, &title_lower);
            if sim >= 0.75 {
                // Find byte positions for the matched window
                let word_start = find_word_byte_pos(&gm_lower, &gm_words, i);
                let word_end_start = find_word_byte_pos(&gm_lower, &gm_words, i + window_size - 1);
                if let (Some(ws), Some(we)) = (word_start, word_end_start) {
                    let we = we + gm_words[i + window_size - 1].len();
                    matches.push(EntityMatch {
                        card_id: card.id.clone(),
                        card_title: card.title.clone(),
                        matched_text: gm_text[ws..we].to_string(),
                        similarity: sim,
                        start: ws,
                        end: we,
                    });
                    break; // One match per card is enough
                }
            }
        }
    }

    // Sort by position in text
    matches.sort_by_key(|m| m.start);
    matches
}

/// Normalized Levenshtein similarity (1.0 = identical, 0.0 = completely different).
pub fn normalized_similarity(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    let max_len = a.chars().count().max(b.chars().count());
    if max_len == 0 {
        return 1.0;
    }
    let dist = levenshtein(a, b);
    1.0 - (dist as f64 / max_len as f64)
}

/// Standard Levenshtein distance.
fn levenshtein(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let m = a_chars.len();
    let n = b_chars.len();

    let mut dp = vec![vec![0usize; n + 1]; m + 1];

    for i in 0..=m {
        dp[i][0] = i;
    }
    for j in 0..=n {
        dp[0][j] = j;
    }

    for i in 1..=m {
        for j in 1..=n {
            let cost = if a_chars[i - 1] == b_chars[j - 1] { 0 } else { 1 };
            dp[i][j] = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
        }
    }

    dp[m][n]
}

/// Find byte position of the nth word in text.
/// Returns None if the word is not found at the expected position.
fn find_word_byte_pos(text: &str, words: &[&str], word_idx: usize) -> Option<usize> {
    let mut pos = 0;
    for (i, word) in words.iter().enumerate() {
        if let Some(found) = text[pos..].find(word) {
            if i == word_idx {
                return Some(pos + found);
            }
            pos += found + word.len();
        } else {
            // Word not found — positions are unreliable
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, title: &str) -> WorldCard {
        WorldCard {
            id: id.to_string(),
            card_type: "faction".to_string(),
            title: title.to_string(),
            content: String::new(),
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
        }
    }

    #[test]
    fn test_exact_match() {
        let cards = vec![card("1", "The Merchant City")];
        let matches = find_entity_mentions("We traveled to the merchant city yesterday.", &cards);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].card_id, "1");
        assert_eq!(matches[0].similarity, 1.0);
    }

    #[test]
    fn test_fuzzy_match() {
        let cards = vec![card("1", "Magistrate's Court")];
        let matches = find_entity_mentions("The magistrates court issued a decree.", &cards);
        assert_eq!(matches.len(), 1);
        assert!(matches[0].similarity >= 0.75);
    }

    #[test]
    fn test_no_match() {
        let cards = vec![card("1", "The Northern Reach")];
        let matches = find_entity_mentions("Something completely unrelated happened.", &cards);
        assert!(matches.is_empty());
    }

    #[test]
    fn test_levenshtein() {
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("", "abc"), 3);
        assert_eq!(levenshtein("same", "same"), 0);
    }
}
