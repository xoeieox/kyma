//! Worlds half, live sessions: the pool of cards surfaced from what is being
//! said, decaying over time, emitted to the screen as `surfaced-cards`.

use crate::commands::search::CardSearchResult;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;

const MAX_CARDS: usize = 8;
const DECAY_RATE: f64 = 0.82;
const FLOOR_THRESHOLD: f64 = 0.12;

/// A single card in the surfacing pool, emitted to the frontend.
#[derive(Debug, Clone, Serialize)]
pub struct SurfacedCard {
    pub card_id: String,
    pub title: String,
    pub card_type: String,
    pub axis_layer: Option<String>,
    pub content_snippet: String,
    pub score: f64,
    pub hit_count: u32,
    pub brightness: f64,
    pub connected_titles: Vec<String>,
}

/// Snapshot of the pool state, emitted as a Tauri event.
#[derive(Debug, Clone, Serialize)]
pub struct CardPoolSnapshot {
    pub cards: Vec<SurfacedCard>,
    pub removed: Vec<String>,
}

/// Internal pool entry (not serialized directly).
struct PoolEntry {
    card_id: String,
    title: String,
    card_type: String,
    axis_layer: Option<String>,
    content_snippet: String,
    score: f64,
    hit_count: u32,
    connected_titles: Vec<String>,
}

impl PoolEntry {
    fn brightness(&self) -> f64 {
        (self.hit_count as f64 * 0.12 + self.score * 0.55).min(1.0)
    }

    fn to_surfaced(&self) -> SurfacedCard {
        SurfacedCard {
            card_id: self.card_id.clone(),
            title: self.title.clone(),
            card_type: self.card_type.clone(),
            axis_layer: self.axis_layer.clone(),
            content_snippet: self.content_snippet.clone(),
            score: self.score,
            hit_count: self.hit_count,
            brightness: self.brightness(),
            connected_titles: self.connected_titles.clone(),
        }
    }
}

/// Brightness/decay card pool ported from Kami's pondering interface.
pub struct CardPool {
    entries: HashMap<String, PoolEntry>,
}

impl CardPool {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    /// Integrate search results into the pool. Returns a snapshot for the frontend.
    pub fn update(&mut self, results: &[CardSearchResult]) -> CardPoolSnapshot {
        let mut hit_ids: std::collections::HashSet<String> = std::collections::HashSet::new();

        for r in results {
            let card_id = &r.card.id;
            hit_ids.insert(card_id.clone());

            if let Some(entry) = self.entries.get_mut(card_id) {
                // Blend score upward — never let a weaker re-hit drop the score
                entry.score = entry.score.max(entry.score * 0.7 + r.relevance * 0.3);
                entry.hit_count += 1;
                // Update connected titles if we got new neighbors
                if !r.connected_cards.is_empty() {
                    entry.connected_titles = r.connected_cards.iter()
                        .take(3)
                        .map(|c| c.title.clone())
                        .collect();
                }
            } else {
                // Try to add a new card
                if self.entries.len() >= MAX_CARDS {
                    // Find the dimmest card
                    let dimmest = self.entries.values()
                        .min_by(|a, b| a.brightness().partial_cmp(&b.brightness())
                            .unwrap_or(std::cmp::Ordering::Equal));
                    if let Some(dimmest) = dimmest {
                        // Only displace if incoming is clearly brighter
                        if r.relevance * 0.55 > dimmest.brightness() {
                            let remove_id = dimmest.card_id.clone();
                            self.entries.remove(&remove_id);
                        } else {
                            continue;
                        }
                    }
                }

                let snippet: String = r.card.content.chars().take(200).collect();
                self.entries.insert(card_id.clone(), PoolEntry {
                    card_id: card_id.clone(),
                    title: r.card.title.clone(),
                    card_type: r.card.card_type.clone(),
                    axis_layer: r.card.axis_layer.clone(),
                    content_snippet: snippet,
                    score: r.relevance,
                    hit_count: 1,
                    connected_titles: r.connected_cards.iter()
                        .take(3)
                        .map(|c| c.title.clone())
                        .collect(),
                });
            }
        }

        // Decay cards not hit by this query; collect removals
        let mut removed = Vec::new();
        let remove_ids: Vec<String> = self.entries.iter()
            .filter(|(id, _)| !hit_ids.contains(id.as_str()))
            .filter_map(|(id, entry)| {
                // Check after decay
                let decayed_score = entry.score * DECAY_RATE;
                let decayed_brightness = (entry.hit_count as f64 * 0.12 + decayed_score * 0.55).min(1.0);
                if decayed_brightness < FLOOR_THRESHOLD {
                    Some(id.clone())
                } else {
                    None
                }
            })
            .collect();

        for id in &remove_ids {
            self.entries.remove(id);
            removed.push(id.clone());
        }

        // Apply decay to surviving non-hit cards
        for (id, entry) in self.entries.iter_mut() {
            if !hit_ids.contains(id.as_str()) {
                entry.score *= DECAY_RATE;
            }
        }

        // Build sorted snapshot
        let mut cards: Vec<SurfacedCard> = self.entries.values()
            .map(|e| e.to_surfaced())
            .collect();
        cards.sort_by(|a, b| b.brightness.partial_cmp(&a.brightness)
            .unwrap_or(std::cmp::Ordering::Equal));

        CardPoolSnapshot { cards, removed }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Tauri-managed state for the live surfacing pool.
pub struct SurfacingState {
    pub pool: Mutex<CardPool>,
}

impl SurfacingState {
    pub fn new() -> Self {
        Self {
            pool: Mutex::new(CardPool::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::WorldCard;

    fn make_card(id: &str, title: &str) -> WorldCard {
        WorldCard {
            id: id.to_string(),
            card_type: "npc".to_string(),
            title: title.to_string(),
            content: format!("Content about {}", title),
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

    fn make_result(id: &str, title: &str, relevance: f64) -> CardSearchResult {
        CardSearchResult {
            card: make_card(id, title),
            relevance,
            match_reason: "title_exact".to_string(),
            connected_cards: vec![],
        }
    }

    #[test]
    fn test_card_enters_pool() {
        let mut pool = CardPool::new();
        let results = vec![make_result("1", "Dragon", 0.8)];
        let snap = pool.update(&results);
        assert_eq!(snap.cards.len(), 1);
        assert_eq!(snap.cards[0].card_id, "1");
        assert_eq!(snap.cards[0].hit_count, 1);
    }

    #[test]
    fn test_repeated_hit_increases_brightness() {
        let mut pool = CardPool::new();
        let results = vec![make_result("1", "Dragon", 0.5)];
        pool.update(&results);
        let snap = pool.update(&results);
        assert_eq!(snap.cards[0].hit_count, 2);
        assert!(snap.cards[0].brightness > 0.12 + 0.5 * 0.55); // higher than single hit
    }

    #[test]
    fn test_decay_reduces_brightness() {
        let mut pool = CardPool::new();
        let results = vec![make_result("1", "Dragon", 0.8)];
        let snap1 = pool.update(&results);
        let b1 = snap1.cards[0].brightness;

        // Decay without hits
        let snap2 = pool.update(&[]);
        let b2 = snap2.cards[0].brightness;
        assert!(b2 < b1, "brightness should decrease after decay");

        // Further decay
        let snap3 = pool.update(&[]);
        let b3 = snap3.cards[0].brightness;
        assert!(b3 < b2, "brightness should keep decreasing");
    }

    #[test]
    fn test_dim_card_displaced_by_brighter() {
        let mut pool = CardPool::new();
        // Add a dim card
        let results = vec![make_result("dim", "Faint", 0.3)];
        pool.update(&results);

        // Decay it down
        for _ in 0..5 {
            pool.update(&[]);
        }

        // Fill to max with other cards
        let fillers: Vec<CardSearchResult> = (0..MAX_CARDS - 1)
            .map(|i| make_result(&format!("f{}", i), &format!("Filler{}", i), 0.5))
            .collect();
        pool.update(&fillers);
        assert_eq!(pool.entries.len(), MAX_CARDS);

        // A bright card should displace the dimmest (the decayed one)
        let bright = vec![make_result("bright", "Bright", 0.95)];
        pool.update(&bright);
        assert!(pool.entries.contains_key("bright"));
        assert!(!pool.entries.contains_key("dim"), "dim card should have been displaced");
    }

    #[test]
    fn test_max_cards_displacement() {
        let mut pool = CardPool::new();
        // Fill pool to max
        let results: Vec<CardSearchResult> = (0..MAX_CARDS)
            .map(|i| make_result(&i.to_string(), &format!("Card{}", i), 0.5))
            .collect();
        pool.update(&results);
        assert_eq!(pool.entries.len(), MAX_CARDS);

        // Try to add a brighter card — should displace the dimmest
        let bright = vec![make_result("new", "Bright", 0.95)];
        pool.update(&bright);
        assert!(pool.entries.contains_key("new"));
        assert_eq!(pool.entries.len(), MAX_CARDS);
    }

    #[test]
    fn test_clear_resets_pool() {
        let mut pool = CardPool::new();
        pool.update(&[make_result("1", "Dragon", 0.8)]);
        assert_eq!(pool.entries.len(), 1);
        pool.clear();
        assert_eq!(pool.entries.len(), 0);
    }
}
