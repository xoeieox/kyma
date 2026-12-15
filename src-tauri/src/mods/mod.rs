//! Mods (D-168, D-175): rules loaded into the engine, behind the commit gate.
//! A mod may use the engine and the mods it says it needs, never the app.
pub mod body;
pub mod combat;
pub mod dice;
pub mod powers;
pub mod psychology;
pub mod trackers;

use crate::gate::Mod;

/// The mods the Kyma app loads, in order. The host hands this list to the engine.
/// A claim goes to the first that owns its verb, so dice (`roll`) and the trackers (`raise`, `lower`, `set`, `spend`,
/// `gain`) and the powers (`use`, `train`, `reward`, `milestone`, `lose`, `rest_up`, `new_scene`) come before the body mod, which takes every other verb.
pub static ALL: &[&dyn Mod] = &[&dice::DICE, &trackers::TRACKERS, &powers::POWERS, &body::BODIES, &combat::COMBAT, &psychology::PSYCHOLOGY];

/// Every table rule the loaded mods declare (`engine::rules`).
pub fn rule_defs() -> Vec<crate::rules::RuleDef> {
    combat::RULES.to_vec()
}

/// Presets the app offers; packs add more. "Fantasy wounds" is what a ruling
/// like D-284's default sets: wounds that can cripple, nothing severed.
pub static PRESETS: &[crate::rules::Preset] = &[
    crate::rules::Preset { id: "fantasy-wounds", label: "Fantasy wounds", sets: &[("combat.wounds", "fantasy")] },
    crate::rules::Preset { id: "grounded-duel", label: "Grounded duel", sets: &[("combat.wounds", "fantasy"), ("combat.bleeding", "on"), ("combat.carry_over", "on")] },
    crate::rules::Preset { id: "plain", label: "Plain (HP only)", sets: &[("combat.wounds", "off")] },
];

/// The mods on combat's extension points (`combat::Link`), handed to the fight.
pub static FIGHT: &[&dyn combat::Link] = &[&body::BODIES];
