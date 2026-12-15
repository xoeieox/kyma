use serde::{Deserialize, Serialize};

/// A character skill with its level, serialized as {"name": "Stab", "level": 3}.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillEntry {
    pub name: String,
    pub level: i32,
}

/// WWN faction mechanical state, stored in metadata_json on faction cards.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WwnFactionState {
    pub schema_version: u32,
    pub cunning: i32,
    pub force: i32,
    pub wealth: i32,
    pub hp: i32,
    pub max_hp: i32,
    pub treasure: i32,
    pub experience: i32,
    pub magic: String,  // "none", "low", "medium", "high"
    pub homeworld: Option<String>,  // base location card_id
    pub asset_ids: Vec<String>,
    pub tags: Vec<String>,
    pub goal: Option<String>,
}

/// WWN character mechanical state, stored in metadata_json on NPC/PC cards.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WwnCharacterState {
    pub schema_version: u32,
    pub class: String,
    pub level: i32,
    pub hp: i32,
    pub max_hp: i32,
    pub attack_bonus: i32,
    // Attributes
    pub strength: i32,
    pub dexterity: i32,
    pub constitution: i32,
    pub intelligence: i32,
    pub wisdom: i32,
    pub charisma: i32,
    // Skills and foci
    pub foci: Vec<String>,
    pub skills: Vec<SkillEntry>,
    // Saving throws
    pub physical_save: i32,
    pub evasion_save: i32,
    pub mental_save: i32,
}

/// Wrapper enum for WWN metadata_json contents.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "wwn_type")]
pub enum WwnMetadata {
    #[serde(rename = "faction")]
    Faction(WwnFactionState),
    #[serde(rename = "character")]
    Character(WwnCharacterState),
}

/// Compute max HP for a faction from its ratings.
pub fn faction_max_hp(cunning: i32, force: i32, wealth: i32) -> i32 {
    fn hp_for_rating(rating: i32) -> i32 {
        match rating {
            1 => 1,
            2 => 2,
            3 => 4,
            4 => 6,
            5 => 9,
            6 => 12,
            7 => 16,
            8 => 20,
            _ => 0,
        }
    }
    hp_for_rating(cunning) + hp_for_rating(force) + hp_for_rating(wealth)
}

/// Compute treasure income for a faction turn.
/// Income = ceil(Wealth/2 + (Force + Cunning)/4)
pub fn faction_income(cunning: i32, force: i32, wealth: i32) -> i32 {
    let raw = (wealth as f64 / 2.0) + ((force + cunning) as f64 / 4.0);
    raw.ceil() as i32
}

/// Create a default faction state for a given size.
pub fn new_faction(size: &str) -> WwnFactionState {
    let (cunning, force, wealth) = match size {
        "small" => (2, 1, 3),
        "medium" => (4, 3, 5),
        "large" => (5, 7, 6),
        _ => (2, 1, 3),
    };
    let max_hp = faction_max_hp(cunning, force, wealth);
    WwnFactionState {
        schema_version: 1,
        cunning,
        force,
        wealth,
        hp: max_hp,
        max_hp,
        treasure: 0,
        experience: 0,
        magic: "none".to_string(),
        homeworld: None,
        asset_ids: Vec::new(),
        tags: Vec::new(),
        goal: None,
    }
}

/// Create a default character state.
pub fn new_character(class: &str) -> WwnCharacterState {
    let (hp, attack_bonus) = match class {
        "warrior" => (8, 1),  // 1d6+2 HP at level 1 (Warriors use d6+2, not d10)
        _ => (4, 0),          // 1d6 HP at level 1
    };
    WwnCharacterState {
        schema_version: 1,
        class: class.to_string(),
        level: 1,
        hp,
        max_hp: hp,
        attack_bonus,
        strength: 10,
        dexterity: 10,
        constitution: 10,
        intelligence: 10,
        wisdom: 10,
        charisma: 10,
        foci: Vec::new(),
        skills: Vec::new(),
        physical_save: 15,
        evasion_save: 15,
        mental_save: 15,
    }
}

/// Serialize metadata to JSON string.
pub fn serialize_metadata(meta: &WwnMetadata) -> Result<String, String> {
    serde_json::to_string(meta).map_err(|e| format!("Failed to serialize WWN metadata: {}", e))
}

/// Deserialize metadata from JSON string.
pub fn deserialize_metadata(json: &str) -> Result<WwnMetadata, String> {
    serde_json::from_str(json).map_err(|e| format!("Failed to deserialize WWN metadata: {}", e))
}

/// Pull the inner WwnMetadata::Character serialization out of a written
/// instantiation envelope ({"wwn_type": "instantiated_character", ...}).
/// Returns None for envelopes that are not instantiation output (e.g.
/// hand-written metadata blobs or faction state). This is the shared
/// envelope-unwrap helper used by both the digester and the command layer,
/// so the cpu -> commands dependency direction is not inverted.
pub fn instantiated_character_json(metadata_json: &str) -> Option<String> {
    let envelope: serde_json::Value = serde_json::from_str(metadata_json).ok()?;
    let is_instantiation = envelope.get("wwn_type").and_then(serde_json::Value::as_str)
        == Some("instantiated_character");
    if !is_instantiation {
        return None;
    }
    envelope.get("character").cloned().and_then(|c| serde_json::to_string(&c).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_faction_max_hp() {
        // Force 3, Wealth 5, Cunning 2 = 4 + 9 + 2 = 15
        assert_eq!(faction_max_hp(2, 3, 5), 15);
        // All 1s = 3
        assert_eq!(faction_max_hp(1, 1, 1), 3);
        // All 8s = 60
        assert_eq!(faction_max_hp(8, 8, 8), 60);
    }

    #[test]
    fn test_faction_income() {
        // Wealth 5, Force 3, Cunning 2 = ceil(2.5 + 1.25) = 4
        assert_eq!(faction_income(2, 3, 5), 4);
    }

    #[test]
    fn test_new_faction_small() {
        let f = new_faction("small");
        assert_eq!(f.cunning, 2);
        assert_eq!(f.force, 1);
        assert_eq!(f.wealth, 3);
        assert!(f.hp > 0);
        assert_eq!(f.hp, f.max_hp);
    }

    #[test]
    fn test_serialize_roundtrip_faction() {
        let f = new_faction("medium");
        let meta = WwnMetadata::Faction(f);
        let json = serialize_metadata(&meta).unwrap();
        let parsed = deserialize_metadata(&json).unwrap();
        match parsed {
            WwnMetadata::Faction(f) => {
                assert_eq!(f.cunning, 4);
                assert_eq!(f.force, 3);
            }
            _ => panic!("Expected Faction variant"),
        }
    }

    #[test]
    fn test_serialize_roundtrip_character() {
        let c = new_character("warrior");
        let meta = WwnMetadata::Character(c);
        let json = serialize_metadata(&meta).unwrap();
        let parsed = deserialize_metadata(&json).unwrap();
        match parsed {
            WwnMetadata::Character(c) => {
                assert_eq!(c.class, "warrior");
                assert_eq!(c.attack_bonus, 1);
            }
            _ => panic!("Expected Character variant"),
        }
    }
}
