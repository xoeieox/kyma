use crate::game_systems::wwn::mechanics::{self, WwnMetadata};
use crate::models::WorldCard;

use super::NarrativeNutrients;

/// Digest a WWN card. If it has metadata, decompose mechanically.
/// If not, fall back to generic digestion.
pub fn digest_card(card: &WorldCard, edge_count: usize) -> NarrativeNutrients {
    if let Some(ref json) = card.metadata_json {
        // Instantiated characters (kyma-wwn-a1-instantiate-v0) store the
        // WwnMetadata::Character payload inside a provenance-marked envelope;
        // unwrap it so the digester reports class/skills for those cards too.
        let meta_json = mechanics::instantiated_character_json(json)
            .unwrap_or_else(|| json.clone());
        if let Ok(meta) = mechanics::deserialize_metadata(&meta_json) {
            return match meta {
                WwnMetadata::Faction(fs) => digest_faction(&fs, edge_count),
                WwnMetadata::Character(cs) => digest_character(&cs, edge_count),
            };
        }
    }
    // No WWN metadata — use generic
    super::generic::digest_card(card, edge_count)
}

fn digest_faction(fs: &mechanics::WwnFactionState, edge_count: usize) -> NarrativeNutrients {
    // Narrative momentum: how close to achieving their goal?
    // Without goal progress tracking, use HP ratio + treasure as proxy
    let hp_ratio = if fs.max_hp > 0 {
        fs.hp as f64 / fs.max_hp as f64
    } else {
        0.5
    };
    let narrative_momentum = hp_ratio;

    // Emotional weight: based on faction size (total attributes) and involvement
    let total_attrs = (fs.cunning + fs.force + fs.wealth) as f64;
    let attr_weight = (total_attrs / 24.0).clamp(0.0, 1.0); // max is 8+8+8=24
    let emotional_weight = attr_weight;

    // Relational entanglement: edges + assets
    let asset_score = (fs.asset_ids.len() as f64 / 8.0).min(1.0);
    let edge_score = (edge_count as f64 / 10.0).min(1.0);
    let relational_entanglement = (asset_score * 0.5 + edge_score * 0.5).clamp(0.0, 1.0);

    // Tension profile: low HP + active goal = high tension
    let damage_tension = 1.0 - hp_ratio;
    let goal_tension = if fs.goal.is_some() { 0.3 } else { 0.0 };
    let tension_profile = (damage_tension * 0.7 + goal_tension).clamp(0.0, 1.0);

    // Capability signature: narrative description of faction's nature
    let mut capabilities = Vec::new();
    let best = fs.cunning.max(fs.force).max(fs.wealth);
    if best == fs.cunning && fs.cunning >= 4 {
        capabilities.push("politically sophisticated".into());
    }
    if best == fs.force && fs.force >= 4 {
        capabilities.push("militarily powerful".into());
    }
    if best == fs.wealth && fs.wealth >= 4 {
        capabilities.push("economically dominant".into());
    }
    if fs.cunning <= 2 {
        capabilities.push("politically naive".into());
    }
    if fs.force <= 2 {
        capabilities.push("militarily weak".into());
    }
    if fs.wealth <= 2 {
        capabilities.push("resource-poor".into());
    }
    match fs.magic.as_str() {
        "high" => capabilities.push("magically potent".into()),
        "medium" => capabilities.push("magically capable".into()),
        "low" => capabilities.push("minor magical resources".into()),
        _ => {}
    }
    for tag in &fs.tags {
        capabilities.push(tag.clone());
    }

    NarrativeNutrients {
        narrative_momentum,
        emotional_weight,
        relational_entanglement,
        tension_profile,
        capability_signature: capabilities,
    }
}

fn digest_character(cs: &mechanics::WwnCharacterState, edge_count: usize) -> NarrativeNutrients {
    // Narrative momentum: HP ratio as a proxy for how battered they are
    let hp_ratio = if cs.max_hp > 0 {
        cs.hp as f64 / cs.max_hp as f64
    } else {
        1.0
    };
    let narrative_momentum = hp_ratio;

    // Emotional weight: level + number of foci/skills as investment
    let level_weight = (cs.level as f64 / 10.0).min(1.0);
    let foci_weight = (cs.foci.len() as f64 / 4.0).min(1.0);
    let emotional_weight = (level_weight * 0.6 + foci_weight * 0.4).clamp(0.0, 1.0);

    // Relational entanglement
    let edge_score = (edge_count as f64 / 8.0).min(1.0);
    let relational_entanglement = edge_score;

    // Tension profile: low HP = high tension
    let tension_profile = (1.0 - hp_ratio).clamp(0.0, 1.0);

    // Capability signature from class and skills
    let mut capabilities = Vec::new();
    capabilities.push(format!("{} (Lv{})", cs.class, cs.level));
    for skill in &cs.skills {
        if skill.level >= 2 {
            capabilities.push(format!("expert {}", skill.name));
        }
    }
    for focus in &cs.foci {
        capabilities.push(focus.clone());
    }

    NarrativeNutrients {
        narrative_momentum,
        emotional_weight,
        relational_entanglement,
        tension_profile,
        capability_signature: capabilities,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_systems::wwn::mechanics::{
        new_faction, new_character, WwnMetadata, serialize_metadata,
    };
    use crate::models::WorldCard;

    fn make_card(metadata: Option<&str>) -> WorldCard {
        WorldCard {
            id: "c1".into(), card_type: "faction".into(), title: "Test".into(),
            content: "test".into(), content_known: None, content_learned: None, content_secret: None,
            learned_visible: false, axis_layer: None, seed_resonance: None,
            seed_resonance_note: None, source: "manual".into(), status: "accepted".into(),
            graph_x: None, graph_y: None,
            metadata_json: metadata.map(String::from), is_anchor: false,
            created_at: String::new(), updated_at: String::new(),
        }
    }

    #[test]
    fn test_digest_faction_high_cunning() {
        let mut f = new_faction("medium");
        f.cunning = 6;
        f.force = 2;
        f.wealth = 3;
        let nutrients = digest_faction(&f, 5);
        assert!(
            nutrients.capability_signature.iter().any(|c| c.contains("politically sophisticated")),
            "high cunning should note political sophistication"
        );
        assert!(
            nutrients.capability_signature.iter().any(|c| c.contains("militarily weak")),
            "low force should note military weakness"
        );
    }

    #[test]
    fn test_digest_damaged_faction() {
        let mut f = new_faction("medium");
        f.hp = 2;
        f.max_hp = 15;
        let nutrients = digest_faction(&f, 3);
        assert!(nutrients.tension_profile > 0.5, "badly damaged faction = high tension");
        assert!(nutrients.narrative_momentum < 0.3, "low HP = low momentum");
    }

    #[test]
    fn test_digest_card_with_faction_metadata() {
        let f = new_faction("small");
        let meta = WwnMetadata::Faction(f);
        let json = serialize_metadata(&meta).unwrap();
        let card = make_card(Some(&json));
        let nutrients = digest_card(&card, 2);
        assert!(!nutrients.capability_signature.is_empty());
    }

    #[test]
    fn test_digest_card_without_metadata_falls_back() {
        let card = make_card(None);
        let nutrients = digest_card(&card, 5);
        // Generic digester should still produce reasonable values
        assert!(nutrients.relational_entanglement > 0.0);
    }

    #[test]
    fn test_digest_character() {
        let mut c = new_character("warrior");
        c.level = 5;
        c.foci = vec!["Armsmaster".into(), "Die Hard".into()];
        c.skills = vec![
            mechanics::SkillEntry { name: "Stab".into(), level: 3 },
            mechanics::SkillEntry { name: "Exert".into(), level: 1 },
        ];
        let nutrients = digest_character(&c, 4);
        assert!(nutrients.emotional_weight > 0.2, "level 5 + foci = meaningful weight");
        assert!(
            nutrients.capability_signature.iter().any(|c| c.contains("warrior")),
            "should include class"
        );
        assert!(
            nutrients.capability_signature.iter().any(|c| c.contains("expert Stab")),
            "skill level 3 = expert"
        );
    }
}
