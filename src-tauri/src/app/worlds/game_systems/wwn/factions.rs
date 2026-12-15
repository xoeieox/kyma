use super::data;
use super::mechanics::WwnFactionState;
use serde::Serialize;

/// A suggested action for a faction during a faction turn.
#[derive(Debug, Clone, Serialize)]
pub struct SuggestedAction {
    pub action_id: String,
    pub action_name: String,
    pub reasoning: String,
    /// How strongly the CPU recommends this action (0.0-1.0).
    pub priority: f64,
}

/// Result of a faction's income phase.
#[derive(Debug, Clone, Serialize)]
pub struct IncomeResult {
    pub base_income: i32,
    pub upkeep: i32,
    pub net_income: i32,
}

/// Compute faction income for the turn.
pub fn compute_income(faction: &WwnFactionState) -> IncomeResult {
    let base = super::mechanics::faction_income(
        faction.cunning,
        faction.force,
        faction.wealth,
    );

    // Upkeep: 1 Treasure per Asset exceeding its attribute cap
    let cunning_assets = faction.asset_ids.iter()
        .filter(|id| {
            data::faction_asset_by_id(id)
                .map(|a| a.asset_type == "cunning")
                .unwrap_or(false)
        })
        .count() as i32;
    let force_assets = faction.asset_ids.iter()
        .filter(|id| {
            data::faction_asset_by_id(id)
                .map(|a| a.asset_type == "force")
                .unwrap_or(false)
        })
        .count() as i32;
    let wealth_assets = faction.asset_ids.iter()
        .filter(|id| {
            data::faction_asset_by_id(id)
                .map(|a| a.asset_type == "wealth")
                .unwrap_or(false)
        })
        .count() as i32;

    let excess = (cunning_assets - faction.cunning).max(0)
        + (force_assets - faction.force).max(0)
        + (wealth_assets - faction.wealth).max(0);

    IncomeResult {
        base_income: base,
        upkeep: excess,
        net_income: base - excess,
    }
}

/// Suggest faction actions based on current state and goals.
/// This is the CPU-only intelligence: no LLM needed.
pub fn suggest_actions(faction: &WwnFactionState) -> Vec<SuggestedAction> {
    let mut suggestions = Vec::new();

    let hp_ratio = if faction.max_hp > 0 {
        faction.hp as f64 / faction.max_hp as f64
    } else {
        1.0
    };

    let has_assets = !faction.asset_ids.is_empty();

    // Always suggest Attack if the faction has assets and is healthy
    if has_assets && hp_ratio > 0.3 {
        suggestions.push(SuggestedAction {
            action_id: "attack".into(),
            action_name: "Attack".into(),
            reasoning: format!(
                "Faction has {} assets and is at {:.0}% HP — capable of offensive action.",
                faction.asset_ids.len(),
                hp_ratio * 100.0,
            ),
            priority: if hp_ratio > 0.7 { 0.6 } else { 0.3 },
        });
    }

    // Suggest Repair if damaged
    if hp_ratio < 0.8 && faction.treasure > 0 {
        let repair_urgency = 1.0 - hp_ratio;
        suggestions.push(SuggestedAction {
            action_id: "repair_asset".into(),
            action_name: "Repair Asset".into(),
            reasoning: format!(
                "Faction is at {:.0}% HP with {} Treasure available for repairs.",
                hp_ratio * 100.0,
                faction.treasure,
            ),
            priority: repair_urgency.min(0.9),
        });
    }

    // Suggest Create Asset if faction has treasure and room
    let total_assets = faction.asset_ids.len() as i32;
    let max_assets = faction.cunning + faction.force + faction.wealth;
    if faction.treasure >= 2 && total_assets < max_assets {
        let best_attr = faction.cunning.max(faction.force).max(faction.wealth);
        let attr_name = if best_attr == faction.cunning {
            "Cunning"
        } else if best_attr == faction.force {
            "Force"
        } else {
            "Wealth"
        };
        suggestions.push(SuggestedAction {
            action_id: "create_asset".into(),
            action_name: "Create Asset".into(),
            reasoning: format!(
                "Room for {} more assets. Best attribute is {} at {}. {} Treasure available.",
                max_assets - total_assets,
                attr_name,
                best_attr,
                faction.treasure,
            ),
            priority: 0.5,
        });
    }

    // Suggest Expand Influence if faction has assets but might need new bases
    if has_assets && faction.treasure >= 3 {
        suggestions.push(SuggestedAction {
            action_id: "expand_influence".into(),
            action_name: "Expand Influence".into(),
            reasoning: "Faction could establish presence in a new location.".into(),
            priority: 0.3,
        });
    }

    // Suggest Hide Asset if Cunning >= 3 and has unhidden assets
    if faction.cunning >= 3 && has_assets && faction.treasure >= 2 {
        suggestions.push(SuggestedAction {
            action_id: "hide_asset".into(),
            action_name: "Hide Asset".into(),
            reasoning: format!(
                "Cunning {} qualifies for hiding assets. Good for intelligence operations.",
                faction.cunning,
            ),
            priority: 0.2,
        });
    }

    // Goal-driven priority boost
    if let Some(ref goal) = faction.goal {
        for suggestion in &mut suggestions {
            match (goal.as_str(), suggestion.action_id.as_str()) {
                ("blood_the_enemy", "attack") => suggestion.priority += 0.3,
                ("destroy_the_foe", "attack") => suggestion.priority += 0.3,
                ("peaceable_kingdom", "attack") => suggestion.priority = 0.0,
                ("expand_influence", "expand_influence") => suggestion.priority += 0.3,
                ("inside_enemy_territory", "hide_asset") => suggestion.priority += 0.3,
                ("wealth_of_kingdoms", "create_asset") => {
                    // Prefer wealth-generating assets
                    suggestion.priority += 0.2;
                }
                _ => {}
            }
        }
    }

    // Sort by priority descending
    suggestions.sort_by(|a, b| b.priority.partial_cmp(&a.priority).unwrap_or(std::cmp::Ordering::Equal));
    // Cap priorities at 1.0
    for s in &mut suggestions {
        s.priority = s.priority.min(1.0);
    }

    suggestions
}

/// Narrative description of a faction's strategic posture.
/// Used for LLM context injection — tells the LLM what the faction is doing.
/// Tie-breaking priority: Force > Cunning > Wealth (militant > scheming > mercantile).
pub fn narrative_posture(faction: &WwnFactionState) -> String {
    let best_attr = faction.cunning.max(faction.force).max(faction.wealth);
    // Ties resolve Force > Cunning > Wealth — a faction equally strong and
    // cunning is described as militant, matching WWN's combat-first ethos.
    let orientation = if best_attr == faction.force {
        "militant"
    } else if best_attr == faction.cunning {
        "scheming"
    } else {
        "mercantile"
    };

    let health = if faction.hp == faction.max_hp {
        "at full strength"
    } else if faction.hp as f64 / faction.max_hp as f64 > 0.5 {
        "somewhat weakened"
    } else {
        "badly damaged"
    };

    let resources = if faction.treasure >= 10 {
        "flush with resources"
    } else if faction.treasure >= 3 {
        "adequately funded"
    } else {
        "cash-strapped"
    };

    format!(
        "A {} faction, {}, {}. Cunning {}, Force {}, Wealth {}.",
        orientation, health, resources,
        faction.cunning, faction.force, faction.wealth,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::mechanics::new_faction;

    #[test]
    fn test_compute_income_small() {
        let f = new_faction("small");
        let income = compute_income(&f);
        assert!(income.base_income > 0, "should have positive income");
        assert_eq!(income.upkeep, 0, "no assets = no upkeep");
    }

    #[test]
    fn test_suggest_actions_healthy_faction() {
        let mut f = new_faction("medium");
        f.treasure = 10;
        f.asset_ids = vec!["infantry_force".into()];
        let actions = suggest_actions(&f);
        assert!(!actions.is_empty(), "should suggest at least one action");
        // Attack should be suggested for a healthy faction with assets
        assert!(
            actions.iter().any(|a| a.action_id == "attack"),
            "should suggest attack"
        );
    }

    #[test]
    fn test_suggest_actions_damaged_faction() {
        let mut f = new_faction("medium");
        f.hp = 1;
        f.treasure = 5;
        f.asset_ids = vec!["infantry_force".into()];
        let actions = suggest_actions(&f);
        // Repair should be high priority
        let repair = actions.iter().find(|a| a.action_id == "repair_asset");
        assert!(repair.is_some(), "should suggest repair when damaged");
        assert!(repair.unwrap().priority > 0.5, "repair should be high priority");
    }

    #[test]
    fn test_suggest_actions_peaceable_goal() {
        let mut f = new_faction("medium");
        f.treasure = 10;
        f.asset_ids = vec!["infantry_force".into()];
        f.goal = Some("peaceable_kingdom".into());
        let actions = suggest_actions(&f);
        let attack = actions.iter().find(|a| a.action_id == "attack");
        assert!(
            attack.map(|a| a.priority == 0.0).unwrap_or(true),
            "attack should have 0 priority with peaceable goal"
        );
    }

    #[test]
    fn test_narrative_posture() {
        let f = new_faction("large");
        let posture = narrative_posture(&f);
        assert!(posture.contains("militant"), "large faction has Force 7 = militant");
        assert!(posture.contains("full strength"), "new faction is undamaged");
    }
}
