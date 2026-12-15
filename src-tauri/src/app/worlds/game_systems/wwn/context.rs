use crate::models::WorldCard;

use super::mechanics::{self, WwnMetadata};
use super::factions;

/// Summarize mechanical state from all cards with WWN metadata.
/// Returns a formatted string for injection into the LLM context.
pub fn summarize_mechanical_state(cards: &[WorldCard]) -> String {
    let mut faction_summaries: Vec<String> = Vec::new();
    let mut character_summary: Option<String> = None;

    for card in cards {
        if let Some(ref json) = card.metadata_json {
            if let Ok(meta) = mechanics::deserialize_metadata(json) {
                match meta {
                    WwnMetadata::Faction(fs) => {
                        let posture = factions::narrative_posture(&fs);
                        let goal_text = fs.goal.as_deref().unwrap_or("none");
                        faction_summaries.push(format!(
                            "- {} [C{}/F{}/W{}] HP {}/{}, Treasure {}, Goal: {} — {}",
                            card.title,
                            fs.cunning, fs.force, fs.wealth,
                            fs.hp, fs.max_hp,
                            fs.treasure,
                            goal_text,
                            posture,
                        ));
                    }
                    WwnMetadata::Character(cs) => {
                        let skill_list: Vec<String> = cs.skills.iter()
                            .map(|s| format!("{} {}", s.name, s.level))
                            .collect();
                        character_summary = Some(format!(
                            "Class: {} Lv{} | HP {}/{} | AB +{} | \
                             Str {} Dex {} Con {} Int {} Wis {} Cha {} | \
                             Skills: {}",
                            cs.class, cs.level, cs.hp, cs.max_hp, cs.attack_bonus,
                            cs.strength, cs.dexterity, cs.constitution,
                            cs.intelligence, cs.wisdom, cs.charisma,
                            if skill_list.is_empty() { "none".into() } else { skill_list.join(", ") },
                        ));
                    }
                }
            }
        }
    }

    let mut sections = Vec::new();
    sections.push("**Game System: Worlds Without Number**".to_string());

    if let Some(cs) = character_summary {
        sections.push(format!("Character: {}", cs));
    }

    if !faction_summaries.is_empty() {
        sections.push(format!(
            "Active Factions ({}):\n{}",
            faction_summaries.len(),
            faction_summaries.join("\n"),
        ));
    }

    sections.join("\n")
}

/// Detect WWN-specific structural gaps in the world.
pub fn detect_wwn_gaps(cards: &[WorldCard]) -> Vec<String> {
    let mut gaps = Vec::new();

    let faction_count = cards.iter().filter(|c| c.card_type == "faction").count();
    let location_count = cards.iter().filter(|c| c.card_type == "location").count();
    let npc_count = cards.iter().filter(|c| c.card_type == "npc").count();

    if faction_count == 0 && cards.len() >= 5 {
        gaps.push(
            "- No factions defined yet — WWN worlds thrive on faction dynamics. \
             Who holds power here? Who challenges it?".into()
        );
    } else if faction_count == 1 && cards.len() >= 8 {
        gaps.push(
            "- Only one faction — faction turns need at least two factions in tension. \
             Who opposes or competes with the existing faction?".into()
        );
    }

    if location_count == 0 && cards.len() >= 3 {
        gaps.push(
            "- No locations defined — where do people live, trade, worship? \
             Settlements, ruins, and wilderness are the terrain of adventure.".into()
        );
    }

    if npc_count == 0 && faction_count > 0 {
        gaps.push(
            "- Factions exist but no named NPCs — who leads these factions? \
             Named faces make faction dynamics personal.".into()
        );
    }

    gaps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_card(card_type: &str, title: &str, metadata: Option<&str>) -> WorldCard {
        WorldCard {
            id: title.to_lowercase().replace(' ', "_"),
            card_type: card_type.into(),
            title: title.into(),
            content: "test".into(),
            content_known: None,
            content_learned: None,
            content_secret: None,
            learned_visible: false,
            axis_layer: None,
            seed_resonance: None,
            seed_resonance_note: None,
            source: "manual".into(),
            status: "accepted".into(),
            graph_x: None,
            graph_y: None,
            metadata_json: metadata.map(String::from), is_anchor: false,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn test_summarize_with_faction() {
        let faction_meta = mechanics::serialize_metadata(
            &WwnMetadata::Faction(mechanics::new_faction("medium"))
        ).unwrap();
        let cards = vec![
            make_card("faction", "Guild of Shadows", Some(&faction_meta)),
        ];
        let summary = summarize_mechanical_state(&cards);
        assert!(summary.contains("Worlds Without Number"));
        assert!(summary.contains("Guild of Shadows"));
        assert!(summary.contains("C4/F3/W5"));
    }

    #[test]
    fn test_detect_gaps_no_factions() {
        let cards: Vec<WorldCard> = (0..6)
            .map(|i| make_card("npc", &format!("NPC {}", i), None))
            .collect();
        let gaps = detect_wwn_gaps(&cards);
        assert!(gaps.iter().any(|g| g.contains("No factions")));
    }

    #[test]
    fn test_detect_gaps_factions_no_npcs() {
        let cards = vec![
            make_card("faction", "The Crown", None),
            make_card("faction", "The Rebels", None),
        ];
        let gaps = detect_wwn_gaps(&cards);
        assert!(gaps.iter().any(|g| g.contains("no named NPCs")));
    }
}
