//! WWN SRD 5.1.0 Monster and NPC Statistics: mapping a described foe to the
//! nearest example stat line and seeding a fight from it (Erah direction
//! 2026-12-11, decision/kyma-wwn-510-npc-stats-direction-2026-12-11).
//!
//! The mapping is deterministic: a keyword table over the description picks
//! the nearest of the 35 example lines, and the line's numbers become a
//! proposed CombatSheet through the D-064 propose-numbers frame (Kyma proposes
//! with a reason, the GM edits and accepts, the card never changes). No line
//! matches: None, and the fight line falls back to designing the foe freely.
//!
//! This module is pure WWN: no combat types, no engine strings. The companion
//! encounter command assembles the CombatSheet from the seed.

use super::data::{self, BestiaryEntry};

/// A foe seeded from a 5.1.0 stat line: the numbers for a CombatSheet plus
/// the name and note the draft carries.
pub struct FoeSeed {
    /// The foe's name as the GM typed it (article stripped, title-cased).
    pub name: String,
    /// What it is and where the numbers come from, cited to the SRD line.
    pub note: String,
    /// Hit points: the average of the line's hit dice in d8s, rounded up.
    pub hp: i32,
    /// Armor class: the line's AC (the number already includes armor).
    pub ac: i32,
    /// Initiative: 0 - the SRD gives creatures no initiative bonus.
    pub init: i32,
    /// Attack bonus: the line's Atk column.
    pub bonus: i32,
    /// Damage dice: "Wpn" seeds the generic medium weapon (1d8) plus the
    /// line's modifier; explicit dice pass through as written.
    pub dice: String,
}

/// Keyword table: first match wins, most specific qualifier first. Each list
/// maps to a 5.1.0 stat-line id. The three foes Erah named - knight,
/// swordsman, samurai - seed from the knight line, the skilled veteran line,
/// and the knight line again (samurai are not among the 5.1.0 examples; the
/// SRD's own heroic-armored-warrior baseline is the nearest row).
const MAP: &[(&[&str], &str)] = &[
    // Unnatural entities: qualified automatons first, then the rest.
    (&["warbot", "war automaton", "battle automaton"], "automaton_warbot"),
    (&["military automaton", "war construct"], "automaton_military"),
    (&["labor automaton", "laborer automaton", "laborer construct"], "automaton_laborer"),
    (&["automaton", "android", "construct", "clockwork"], "automaton_humanlike"),
    (&["slime", "ooze", "pudding", "gelatinous"], "slime_or_ooze"),
    (&["swarm", "rats", "spiders", "insects", "locusts"], "unnatural_swarm"),
    (&["hellbeast", "hell hound", "hell-hound"], "predator_hellbeast"),
    (&["warbeast", "war beast", "battle beast"], "terrible_warbeast"),
    (&["god-titan", "god titan", "titan", "deity", "god"], "legendary_god_titan"),
    (&["hulking predator", "hulking"], "predator_hulking"),
    (&["large vicious predator", "vicious large predator"], "predator_large_vicious"),
    (&["small vicious predator", "vicious small predator"], "predator_small_vicious"),
    // Normal animals: specific predators before the general ones.
    (&["apex predator", "dire wolf", "warg", "great cat"], "apex_predator"),
    (&["elephant", "mammoth", "grazer", "megatherium"], "elephantine_grazer"),
    (&["herbivore", "triceratops"], "vicious_large_herbivore"),
    (&["herd", "bison", "deer", "ox", "cow"], "herd_beast"),
    (&["lion", "tiger", "panther", "leopard", "bear", "large predator"], "large_solitary_predator"),
    (&["wolf", "wolves", "hyena", "jackal", "pack predator", "feral dog"], "small_pack_predator"),
    // Spellcasters: the titled ranks before the bare "mage".
    (&["arch-mage", "archmage", "arch mage"], "famous_arch_mage"),
    (&["master wizard", "wizard"], "master_wizard"),
    (&["sorcerer", "sorceress", "skilled mage"], "skilled_sorcerer"),
    (&["shaman", "tribal mage", "hexslinger"], "tribal_shaman"),
    (&["petty mage", "hedge mage", "apprentice", "adept", "witch", "mage"], "petty_mage"),
    // Normal humans: the heroic tiers before the common ones.
    (&["warrior king", "war king"], "great_warrior_king"),
    (&["major hero", "legendary hero"], "major_hero"),
    (&["mighty general", "general"], "mighty_general"),
    (&["barbarian warlord", "berserker", "warlord"], "barbarian_warlord"),
    (&["war baron", "baron"], "warrior_baron"),
    (&["knight", "minor hero", "paladin", "templar", "samurai"], "knight_or_minor_hero"),
    (&["elite guard", "special guard", "bodyguard", "champion", "elite"], "elites_or_special_guards"),
    (&["skilled veteran", "veteran swordsman", "swordsman", "duelist"], "skilled_veteran"),
    (&["veteran", "soldier"], "veteran_soldier"),
    (&["barbarian", "fighter", "raider", "spear"], "barbarian_fighter"),
    (&["thug", "militia", "bandit", "watchman", "guard", "rowdy"], "thug_or_militia"),
    (&["peaceful", "villager", "commoner", "peasant", "farmer", "merchant", "artisan", "priest", "civilian", "baker"], "peaceful_human"),
];

/// The nearest 5.1.0 example stat line to a described foe, or None when no
/// keyword matches (the fight line then designs the foe freely).
pub fn nearest_stat_line(description: &str) -> Option<&'static BestiaryEntry> {
    let d = description.to_lowercase();
    if d.trim().is_empty() {
        return None;
    }
    for (keywords, id) in MAP {
        if keywords.iter().any(|k| d.contains(k)) {
            return data::stat_line_by_id(id);
        }
    }
    None
}

/// Seed a foe from a stat line: the numbers for a CombatSheet plus the name
/// and note the draft carries. The note cites the SRD line so the GM sees
/// where the numbers come from (D-064: proposed with a reason).
pub fn foe_seed(entry: &BestiaryEntry, description: &str) -> FoeSeed {
    // HP: the SRD gives 1d8 per hit die; seed the average, rounded up.
    let hp = (entry.hd * 9 + 1) / 2;
    // Damage: "Wpn" is the weapon's usual damage; seed the generic medium
    // weapon (equipment.json Medium Weapon, 1d8) and keep the row's modifier.
    // Explicit dice pass through as written.
    let dice = match entry.dmg.strip_prefix("Wpn") {
        Some(rest) => format!("1d8{}", rest),
        None => entry.dmg.clone(),
    };
    let name = foe_name(description);
    let mut note = format!(
        "{name} - seeded from the WWN SRD 5.1.0 '{}' ({} table): HD {}, AC {}{}, Atk +{}{}, Dmg {}, Shock {}, Move {}', ML {}, Inst {}, Skill +{}, Save {}+.",
        entry.name,
        entry.table_name,
        entry.hd,
        entry.ac,
        if entry.armored { " (armored)" } else { "" },
        entry.atk_bonus,
        if entry.attacks > 1 { format!(" x{}", entry.attacks) } else { String::new() },
        entry.dmg,
        entry.shock,
        entry.move_ft,
        entry.ml,
        entry.instinct,
        entry.skill,
        entry.save_target,
    );
    note.push_str(&format!(
        " HP {hp} is the average of {}d8 (the SRD rolls 1d8 per hit die).",
        entry.hd
    ));
    note.push_str(" Init 0: the SRD gives creatures no initiative bonus.");
    if entry.attacks > 1 {
        note.push_str(&format!(
            " The line attacks x{} per Main Action; the d20 core has no multiattack rider yet, so this is one action - split it on edit if you want the extra blows.",
            entry.attacks
        ));
    }
    if entry.armored {
        note.push_str(" The 'a' on the AC means it wears armor; the AC given is what its usual armor is worth.");
    }
    if entry.atk_bonus > 10 {
        note.push_str(&format!(
            " The d20 core clamps attack bonuses to +10; the SRD's +{} is beyond it.",
            entry.atk_bonus
        ));
    }
    FoeSeed { name, note, hp, ac: entry.ac, init: 0, bonus: entry.atk_bonus, dice }
}

/// Propose a foe seed for a described foe: the nearest 5.1.0 line seeded, or
/// None when no line matches.
pub fn propose_for(description: &str) -> Option<FoeSeed> {
    let entry = nearest_stat_line(description)?;
    Some(foe_seed(entry, description))
}

/// The foe's name as the GM typed it: article stripped, capped at 60 chars,
/// title-cased per word. The GM edits it on accept.
fn foe_name(description: &str) -> String {
    let t = description.trim();
    let t = t
        .strip_prefix("a ")
        .or_else(|| t.strip_prefix("an "))
        .or_else(|| t.strip_prefix("the "))
        .unwrap_or(t);
    let t: String = t.chars().take(60).collect();
    t.split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_knight_seeds_from_the_knight_line() {
        let seed = propose_for("a knight in black armor").expect("knight maps");
        assert_eq!(seed.hp, 18); // HD 4 x d8 average, rounded up
        assert_eq!(seed.ac, 18);
        assert_eq!(seed.bonus, 6);
        assert_eq!(seed.dice, "1d8+2");
        assert_eq!(seed.init, 0);
        assert_eq!(seed.name, "Knight In Black Armor");
        assert!(seed.note.contains("5.1.0"), "the note cites the section");
        assert!(seed.note.contains("Knight or Minor Hero"), "the note cites the line");
        assert!(seed.note.contains("armored"), "the 'a' annotation is carried");
    }

    #[test]
    fn a_swordsman_seeds_from_the_skilled_veteran_line() {
        let seed = propose_for("a swordsman for hire").expect("swordsman maps");
        assert_eq!(seed.hp, 9); // HD 2 x d8 average
        assert_eq!(seed.ac, 15);
        assert_eq!(seed.bonus, 3);
        assert_eq!(seed.dice, "1d8+1");
        assert!(seed.note.contains("Skilled Veteran"));
    }

    #[test]
    fn a_samurai_seeds_from_the_heroic_knight_line() {
        let seed = propose_for("a samurai").expect("samurai maps");
        assert_eq!(seed.hp, 18);
        assert_eq!(seed.ac, 18);
        assert_eq!(seed.bonus, 6);
        assert!(seed.note.contains("Knight or Minor Hero"));
    }

    #[test]
    fn two_wolves_seed_from_the_pack_predator_line() {
        let seed = propose_for("two wolves").expect("wolves map");
        assert_eq!(seed.hp, 5); // HD 1 x d8 average
        assert_eq!(seed.ac, 12);
        assert_eq!(seed.bonus, 2);
        assert_eq!(seed.dice, "1d4");
        assert!(seed.note.contains("Small Pack Predator"));
    }

    #[test]
    fn an_archmage_seeds_from_the_famous_line() {
        let seed = propose_for("an arch-mage").expect("arch-mage maps");
        assert_eq!(seed.hp, 45); // HD 10 x d8 average
        assert_eq!(seed.ac, 13);
        assert_eq!(seed.bonus, 2);
        assert_eq!(seed.dice, "1d8");
        assert!(seed.note.contains("Famous Arch-Mage"));
    }

    #[test]
    fn a_slime_seeds_from_the_ooze_line_with_multattack_noted() {
        let seed = propose_for("a slime").expect("slime maps");
        assert_eq!(seed.hp, 27); // HD 6 x d8 average
        assert_eq!(seed.ac, 10);
        assert_eq!(seed.bonus, 6);
        assert_eq!(seed.dice, "1d8");
        assert!(seed.note.contains("x2"), "the multiattack is noted for the GM");
    }

    #[test]
    fn a_god_titan_notes_the_clamp() {
        let seed = propose_for("a god-titan").expect("god-titan maps");
        assert_eq!(seed.hp, 90); // HD 20 x d8 average
        assert_eq!(seed.ac, 22);
        assert_eq!(seed.bonus, 20);
        assert_eq!(seed.dice, "2d10+5");
        assert!(seed.note.contains("clamps"), "the +10 clamp is noted");
        assert!(seed.note.contains("x3"), "the multiattack is noted");
    }

    #[test]
    fn no_line_matches_an_empty_or_unrelated_description() {
        assert!(propose_for("").is_none());
        assert!(propose_for("   ").is_none());
        assert!(propose_for("something that suits the scene").is_none());
        assert!(nearest_stat_line("the weather is fine").is_none());
    }

    #[test]
    fn every_mapped_id_exists_in_the_bestiary() {
        for (_keywords, id) in MAP {
            assert!(
                data::stat_line_by_id(id).is_some(),
                "MAP points at a missing stat line: {id}"
            );
        }
    }
}
