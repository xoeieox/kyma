use serde::{Deserialize, Serialize};

/// Ironsworn character mechanical state, stored in metadata_json.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IronswornCharacterState {
    pub schema_version: u32,
    // Stats (1-3 each, starting total = 14 split across 5)
    pub edge: i32,
    pub heart: i32,
    pub iron: i32,
    pub shadow: i32,
    pub wits: i32,
    // Condition meters
    pub health: i32,   // 0-5, starts at 5
    pub spirit: i32,   // 0-5, starts at 5
    pub supply: i32,   // 0-5, starts at 5
    pub momentum: i32, // -6 to +10, starts at +2
    pub momentum_max: i32,   // normally 10
    pub momentum_reset: i32, // normally 2
    // Progress
    pub bonds: i32,    // 0-40 ticks (0-10 boxes)
    pub experience: i32,
    // Assets (IDs from Datasworn)
    pub asset_ids: Vec<String>,
}

/// Ironsworn iron vow state, stored in metadata_json on tension cards.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IronswornVowState {
    pub schema_version: u32,
    pub rank: VowRank,
    pub progress: i32, // 0-40 ticks (0-10 boxes, 4 ticks per box)
    pub fulfilled: bool,
    pub forsaken: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum VowRank {
    Troublesome,
    Dangerous,
    Formidable,
    Extreme,
    Epic,
}

impl VowRank {
    /// Ticks of progress marked per Reach a Milestone.
    pub fn ticks_per_milestone(&self) -> i32 {
        match self {
            VowRank::Troublesome => 12, // 3 boxes
            VowRank::Dangerous => 8,    // 2 boxes
            VowRank::Formidable => 4,   // 1 box
            VowRank::Extreme => 2,      // half box
            VowRank::Epic => 1,         // quarter box
        }
    }

    /// Narrative weight for digestion (0.0-1.0).
    pub fn weight(&self) -> f64 {
        match self {
            VowRank::Troublesome => 0.2,
            VowRank::Dangerous => 0.4,
            VowRank::Formidable => 0.6,
            VowRank::Extreme => 0.8,
            VowRank::Epic => 1.0,
        }
    }
}

/// Wrapper enum for Ironsworn metadata_json contents.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "ironsworn_type")]
pub enum IronswornMetadata {
    #[serde(rename = "character")]
    Character(IronswornCharacterState),
    #[serde(rename = "vow")]
    Vow(IronswornVowState),
}

/// Create default starting character state.
pub fn default_character_state() -> IronswornCharacterState {
    IronswornCharacterState {
        schema_version: 1,
        edge: 1,
        heart: 1,
        iron: 1,
        shadow: 1,
        wits: 1,
        health: 5,
        spirit: 5,
        supply: 5,
        momentum: 2,
        momentum_max: 10,
        momentum_reset: 2,
        bonds: 0,
        experience: 0,
        asset_ids: Vec::new(),
    }
}

/// Create a new vow with the given rank.
pub fn new_vow(rank: VowRank) -> IronswornVowState {
    IronswornVowState {
        schema_version: 1,
        rank,
        progress: 0,
        fulfilled: false,
        forsaken: false,
    }
}

/// Mark progress on a vow (one milestone).
pub fn mark_progress(vow: &mut IronswornVowState) {
    if !vow.fulfilled && !vow.forsaken {
        vow.progress = (vow.progress + vow.rank.ticks_per_milestone()).min(40);
    }
}

/// Serialize metadata to JSON string.
pub fn serialize_metadata(meta: &IronswornMetadata) -> Result<String, String> {
    serde_json::to_string(meta).map_err(|e| format!("Failed to serialize Ironsworn metadata: {}", e))
}

/// Deserialize metadata from JSON string.
pub fn deserialize_metadata(json: &str) -> Result<IronswornMetadata, String> {
    serde_json::from_str(json).map_err(|e| format!("Failed to deserialize Ironsworn metadata: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_character_state() {
        let cs = default_character_state();
        assert_eq!(cs.health, 5);
        assert_eq!(cs.momentum, 2);
        assert_eq!(cs.momentum_max, 10);
        assert!(cs.asset_ids.is_empty());
    }

    #[test]
    fn test_vow_progress() {
        let mut vow = new_vow(VowRank::Dangerous);
        assert_eq!(vow.progress, 0);
        mark_progress(&mut vow);
        assert_eq!(vow.progress, 8); // dangerous = 2 boxes = 8 ticks
        mark_progress(&mut vow);
        assert_eq!(vow.progress, 16);
    }

    #[test]
    fn test_vow_progress_caps_at_40() {
        let mut vow = new_vow(VowRank::Troublesome);
        for _ in 0..10 {
            mark_progress(&mut vow);
        }
        assert_eq!(vow.progress, 40);
    }

    #[test]
    fn test_fulfilled_vow_no_more_progress() {
        let mut vow = new_vow(VowRank::Dangerous);
        vow.fulfilled = true;
        mark_progress(&mut vow);
        assert_eq!(vow.progress, 0);
    }

    #[test]
    fn test_serialize_roundtrip_character() {
        let cs = default_character_state();
        let meta = IronswornMetadata::Character(cs);
        let json = serialize_metadata(&meta).unwrap();
        let parsed = deserialize_metadata(&json).unwrap();
        match parsed {
            IronswornMetadata::Character(c) => {
                assert_eq!(c.health, 5);
                assert_eq!(c.momentum, 2);
            }
            _ => panic!("Expected Character variant"),
        }
    }

    #[test]
    fn test_serialize_roundtrip_vow() {
        let vow = new_vow(VowRank::Formidable);
        let meta = IronswornMetadata::Vow(vow);
        let json = serialize_metadata(&meta).unwrap();
        let parsed = deserialize_metadata(&json).unwrap();
        match parsed {
            IronswornMetadata::Vow(v) => {
                assert_eq!(v.rank, VowRank::Formidable);
                assert_eq!(v.progress, 0);
            }
            _ => panic!("Expected Vow variant"),
        }
    }

    #[test]
    fn test_vow_rank_weights() {
        assert_eq!(VowRank::Troublesome.weight(), 0.2);
        assert_eq!(VowRank::Epic.weight(), 1.0);
    }
}
