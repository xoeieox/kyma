use serde::Deserialize;
use std::sync::OnceLock;

static DATA: OnceLock<WwnData> = OnceLock::new();

const SKILLS_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/wwn/skills.json"));
const FOCI_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/wwn/foci.json"));
const CLASSES_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/wwn/classes.json"));
const FACTIONS_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/wwn/factions.json"));
const EQUIPMENT_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/wwn/equipment.json"));
const BESTIARY_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/wwn/bestiary.json"));
// TODO: load spells.json when spell commands are added (bestiary is wired; spells are B4)
// const SPELLS_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/wwn/spells.json"));

/// All parsed WWN SRD data.
pub struct WwnData {
    pub skills: Vec<Skill>,
    pub foci: Vec<Focus>,
    pub classes: Vec<Class>,
    pub factions: FactionData,
    pub equipment: EquipmentData,
    pub bestiary: BestiaryData,
}

// --- Skill ---

#[derive(Debug, Clone, Deserialize)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub description: String,
}

// --- Focus ---

#[derive(Debug, Clone, Deserialize)]
pub struct Focus {
    pub id: String,
    pub name: String,
    pub description: String,
    pub level_1: String,
    pub level_2: String,
}

// --- Class ---

#[derive(Debug, Clone, Deserialize)]
pub struct ClassArt {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Class {
    pub id: String,
    pub name: String,
    pub section: String,
    pub class_type: String,  // "full_only", "partial_only", "full_or_partial"
    pub hit_die: String,
    pub has_arts: bool,
    pub arts: Vec<ClassArt>,
}

// --- Faction data ---

#[derive(Debug, Clone, Deserialize)]
pub struct FactionRating {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FactionAction {
    pub id: String,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FactionTag {
    pub id: String,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FactionGoal {
    pub id: String,
    pub name: String,
    pub difficulty: serde_json::Value,  // can be int or string like "2 + avg(F,C,W)"
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FactionAsset {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub asset_type: String,  // "cunning", "force", "wealth"
    pub min_rating: i32,
    pub cost: i32,
    pub hp: i32,
    pub magic_requirement: String,
    pub attack: String,
    pub counterattack: String,
    pub qualities: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct HpTableEntry {
    pub rating: i32,
    pub xp_cost: i32,
    pub hp_value: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FactionData {
    pub ratings: Vec<FactionRating>,
    pub actions: Vec<FactionAction>,
    pub tags: Vec<FactionTag>,
    pub goals: Vec<FactionGoal>,
    pub assets: Vec<FactionAsset>,
    pub hp_table: Vec<HpTableEntry>,
}

// --- Equipment ---

#[derive(Debug, Clone, Deserialize)]
pub struct Armor {
    pub id: String,
    pub name: String,
    pub ac: i32,
    pub encumbrance: i32,
    pub cost: i32,
    #[serde(rename = "type")]
    pub armor_type: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Weapon {
    pub id: String,
    pub name: String,
    pub damage: String,
    pub shock: String,
    pub attribute: String,
    pub encumbrance: i32,
    pub cost: i32,
    pub traits: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EquipmentData {
    pub armor: Vec<Armor>,
    pub weapons: Vec<Weapon>,
}

// --- Bestiary (SRD 5.1.0 Monster and NPC Statistics) ---

#[derive(Debug, Clone, Deserialize)]
pub struct BestiaryFormatRef {
    pub id: String,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BestiaryRule {
    pub id: String,
    pub section: String,
    pub rule: String,
}

/// One example stat line from the 5.1.0 tables.
#[derive(Debug, Clone, Deserialize)]
pub struct BestiaryEntry {
    pub id: String,
    pub name: String,
    /// Section ref, always "5.1.0".
    pub section: String,
    /// Table id: normal_humans, spellcasters, normal_animals, unnatural_entities.
    pub table: String,
    pub table_name: String,
    pub hd: i32,
    pub ac: i32,
    /// The "a" annotation: the AC is what the creature's usual armor is worth.
    pub armored: bool,
    pub atk_bonus: i32,
    /// Attacks per Main Action: 1, or 2/3/4 when the line marks x2/x3/x4.
    pub attacks: i32,
    /// Raw Dmg column: "Wpn", "Wpn+N", or explicit dice like "2d6+3".
    pub dmg: String,
    /// Raw Shock column: "Wpn", "Wpn+N", "None", "N/max", or "N/-".
    pub shock: String,
    pub move_ft: i32,
    pub ml: i32,
    pub instinct: i32,
    pub skill: i32,
    /// Saving throw target (roll N+); the SRD floor is 2+.
    pub save_target: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BestiaryData {
    pub section: String,
    pub title: String,
    pub source: String,
    pub format_reference: BestiaryFormatRef,
    pub rules: Vec<BestiaryRule>,
    pub entries: Vec<BestiaryEntry>,
}

// --- Data access ---

pub fn data() -> &'static WwnData {
    DATA.get_or_init(|| parse_all().expect("Failed to parse WWN data"))
}

pub fn skills() -> &'static [Skill] {
    &data().skills
}

pub fn foci() -> &'static [Focus] {
    &data().foci
}

pub fn classes() -> &'static [Class] {
    &data().classes
}

pub fn factions() -> &'static FactionData {
    &data().factions
}

pub fn faction_assets() -> &'static [FactionAsset] {
    &data().factions.assets
}

pub fn faction_asset_by_id(id: &str) -> Option<&'static FactionAsset> {
    faction_assets().iter().find(|a| a.id == id)
}

pub fn focus_by_id(id: &str) -> Option<&'static Focus> {
    foci().iter().find(|f| f.id == id)
}

pub fn class_by_id(id: &str) -> Option<&'static Class> {
    classes().iter().find(|c| c.id == id)
}

pub fn equipment() -> &'static EquipmentData {
    &data().equipment
}

pub fn bestiary() -> &'static BestiaryData {
    &data().bestiary
}

/// One example stat line from the 5.1.0 tables, by id.
pub fn stat_line_by_id(id: &str) -> Option<&'static BestiaryEntry> {
    bestiary().entries.iter().find(|e| e.id == id)
}

/// All example stat lines in one 5.1.0 table.
pub fn stat_lines_by_table(table: &str) -> Vec<&'static BestiaryEntry> {
    bestiary().entries.iter().filter(|e| e.table == table).collect()
}

// --- Parsing ---

fn parse_all() -> Result<WwnData, String> {
    let skills: Vec<Skill> =
        serde_json::from_str(SKILLS_JSON).map_err(|e| format!("skills.json: {}", e))?;
    let foci: Vec<Focus> =
        serde_json::from_str(FOCI_JSON).map_err(|e| format!("foci.json: {}", e))?;
    let classes: Vec<Class> =
        serde_json::from_str(CLASSES_JSON).map_err(|e| format!("classes.json: {}", e))?;
    let factions: FactionData =
        serde_json::from_str(FACTIONS_JSON).map_err(|e| format!("factions.json: {}", e))?;
    let equipment: EquipmentData =
        serde_json::from_str(EQUIPMENT_JSON).map_err(|e| format!("equipment.json: {}", e))?;
    let bestiary: BestiaryData =
        serde_json::from_str(BESTIARY_JSON).map_err(|e| format!("bestiary.json: {}", e))?;

    Ok(WwnData {
        skills,
        foci,
        classes,
        factions,
        equipment,
        bestiary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_data_loads() {
        let d = data();
        assert_eq!(d.skills.len(), 21, "should have 21 skills");
        assert!(d.foci.len() >= 25, "should have 25+ foci");
        assert!(d.classes.len() >= 15, "should have 15+ classes");
        assert!(!d.factions.assets.is_empty(), "should have faction assets");
    }

    #[test]
    fn test_faction_assets_have_types() {
        let cunning = faction_assets().iter().filter(|a| a.asset_type == "cunning").count();
        let force = faction_assets().iter().filter(|a| a.asset_type == "force").count();
        let wealth = faction_assets().iter().filter(|a| a.asset_type == "wealth").count();
        assert!(cunning > 20, "should have 20+ cunning assets");
        assert!(force > 20, "should have 20+ force assets");
        assert!(wealth > 20, "should have 20+ wealth assets");
    }

    #[test]
    fn test_foci_have_content() {
        for focus in foci() {
            assert!(!focus.level_1.is_empty(), "focus {} missing level 1", focus.name);
        }
    }

    #[test]
    fn test_faction_asset_lookup() {
        let smugglers = faction_asset_by_id("smugglers_cunning");
        assert!(smugglers.is_some(), "Smugglers should exist");
        let s = smugglers.unwrap();
        assert_eq!(s.min_rating, 1);
        assert_eq!(s.cost, 2);
    }

    #[test]
    fn test_hp_table() {
        let table = &factions().hp_table;
        assert_eq!(table.len(), 8);
        assert_eq!(table[0].rating, 1);
        assert_eq!(table[0].hp_value, 1);
        assert_eq!(table[7].rating, 8);
        assert_eq!(table[7].hp_value, 20);
    }

    #[test]
    fn test_bestiary_loads() {
        let b = bestiary();
        assert_eq!(b.section, "5.1.0");
        assert_eq!(b.entries.len(), 35, "35 example stat lines across four tables");
        assert_eq!(stat_lines_by_table("normal_humans").len(), 12);
        assert_eq!(stat_lines_by_table("spellcasters").len(), 5);
        assert_eq!(stat_lines_by_table("normal_animals").len(), 6);
        assert_eq!(stat_lines_by_table("unnatural_entities").len(), 12);
        assert_eq!(b.rules.len(), 5);
        assert!(!b.format_reference.description.is_empty());
        for e in &b.entries {
            assert_eq!(e.section, "5.1.0", "{} carries its section ref", e.name);
            assert!(e.save_target >= 2, "{} save floor is 2+", e.name);
            assert!(e.attacks >= 1 && e.attacks <= 4, "{} attacks per action", e.name);
        }
    }

    #[test]
    fn test_bestiary_known_rows() {
        let knight = stat_line_by_id("knight_or_minor_hero").expect("Knight or Minor Hero");
        assert_eq!(knight.hd, 4);
        assert_eq!(knight.ac, 18);
        assert!(knight.armored, "the 'a' annotation means armored");
        assert_eq!(knight.atk_bonus, 6);
        assert_eq!(knight.dmg, "Wpn+2");
        assert_eq!(knight.save_target, 13);

        let titan = stat_line_by_id("legendary_god_titan").expect("Legendary God-Titan");
        assert_eq!(titan.hd, 20);
        assert_eq!(titan.ac, 22);
        assert_eq!(titan.attacks, 3);
        assert_eq!(titan.save_target, 2, "the SRD floor");

        let peaceful = stat_line_by_id("peaceful_human").expect("Peaceful Human");
        assert_eq!(peaceful.ac, 10);
        assert!(!peaceful.armored);
        assert_eq!(peaceful.atk_bonus, 0);
        assert_eq!(peaceful.save_target, 15);
    }
}
