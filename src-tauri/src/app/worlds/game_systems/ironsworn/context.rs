use crate::models::WorldCard;

use super::mechanics::{self, IronswornMetadata};

/// Summarize mechanical state from all cards with Ironsworn metadata.
/// Returns a formatted string for injection into the LLM context.
pub fn summarize_mechanical_state(cards: &[WorldCard]) -> String {
    let mut vow_summaries: Vec<String> = Vec::new();
    let mut character_summary: Option<String> = None;

    for card in cards {
        if let Some(ref json) = card.metadata_json {
            if let Ok(meta) = mechanics::deserialize_metadata(json) {
                match meta {
                    IronswornMetadata::Character(cs) => {
                        character_summary = Some(format!(
                            "Stats: Edge {}, Heart {}, Iron {}, Shadow {}, Wits {} | \
                             Health {}/5, Spirit {}/5, Supply {}/5 | \
                             Momentum {}/{} (reset {})",
                            cs.edge, cs.heart, cs.iron, cs.shadow, cs.wits,
                            cs.health, cs.spirit, cs.supply,
                            cs.momentum, cs.momentum_max, cs.momentum_reset,
                        ));
                    }
                    IronswornMetadata::Vow(vow) => {
                        let boxes = vow.progress / 4;
                        let status = if vow.fulfilled {
                            "fulfilled"
                        } else if vow.forsaken {
                            "forsaken"
                        } else {
                            "active"
                        };
                        vow_summaries.push(format!(
                            "- {} [{:?}] {}/10 boxes ({})",
                            card.title, vow.rank, boxes, status,
                        ));
                    }
                }
            }
        }
    }

    let mut sections = Vec::new();
    sections.push("**Game System: Ironsworn**".to_string());

    if let Some(cs) = character_summary {
        sections.push(format!("Character: {}", cs));
    }

    if !vow_summaries.is_empty() {
        sections.push(format!("Iron Vows ({}):\n{}", vow_summaries.len(), vow_summaries.join("\n")));
    } else {
        sections.push("No iron vows sworn yet.".to_string());
    }

    sections.join("\n")
}

/// Detect Ironsworn-specific structural gaps.
pub fn detect_ironsworn_gaps(cards: &[WorldCard]) -> Vec<String> {
    let mut gaps = Vec::new();

    let has_vow = cards.iter().any(|c| {
        c.metadata_json.as_deref()
            .and_then(|j| mechanics::deserialize_metadata(j).ok())
            .map(|m| matches!(m, IronswornMetadata::Vow(_)))
            .unwrap_or(false)
    });

    if !has_vow && cards.len() >= 3 {
        gaps.push("- No iron vows sworn yet — what drives the story forward?".into());
    }

    gaps
}
