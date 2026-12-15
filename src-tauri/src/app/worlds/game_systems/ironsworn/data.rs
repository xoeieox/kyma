use serde::Deserialize;
use std::sync::OnceLock;

static DATA: OnceLock<DataswornData> = OnceLock::new();

const CLASSIC_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/ironsworn/classic.json"));

/// Parsed Ironsworn Classic game data.
pub struct DataswornData {
    pub oracles: Vec<OracleTable>,
    pub assets: Vec<Asset>,
    pub moves: Vec<Move>,
}

#[derive(Debug, Clone)]
pub struct OracleTable {
    pub id: String,
    pub name: String,
    pub category: String,
    pub rows: Vec<OracleRow>,
}

#[derive(Debug, Clone)]
pub struct OracleRow {
    pub min: u32,
    pub max: u32,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Asset {
    pub id: String,
    pub name: String,
    pub category: String,
    pub requirement: Option<String>,
    pub abilities: Vec<AssetAbility>,
}

#[derive(Debug, Clone)]
pub struct AssetAbility {
    pub enabled: bool,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Move {
    pub id: String,
    pub name: String,
    pub category: String,
    pub trigger_text: String,
    pub text: String,
    pub strong_hit: Option<String>,
    pub weak_hit: Option<String>,
    pub miss: Option<String>,
}

/// Get the parsed Ironsworn data (lazy-loaded on first access).
pub fn data() -> &'static DataswornData {
    DATA.get_or_init(|| parse_classic().expect("Failed to parse Ironsworn classic.json"))
}

pub fn oracles() -> &'static [OracleTable] {
    &data().oracles
}

pub fn assets() -> &'static [Asset] {
    &data().assets
}

pub fn moves() -> &'static [Move] {
    &data().moves
}

pub fn oracle_by_id(id: &str) -> Option<&'static OracleTable> {
    oracles().iter().find(|o| o.id == id)
}

pub fn asset_by_id(id: &str) -> Option<&'static Asset> {
    assets().iter().find(|a| a.id == id)
}

pub fn move_by_id(id: &str) -> Option<&'static Move> {
    moves().iter().find(|m| m.id == id)
}

// --- Parsing from raw Datasworn JSON ---

/// Raw Datasworn JSON structures (only what we need).
#[derive(Deserialize)]
struct RawRuleset {
    oracles: std::collections::HashMap<String, RawOracleCollection>,
    assets: std::collections::HashMap<String, RawAssetCollection>,
    moves: std::collections::HashMap<String, RawMoveCollection>,
}

#[derive(Deserialize)]
struct RawOracleCollection {
    name: String,
    #[serde(default)]
    contents: std::collections::HashMap<String, RawOracle>,
}

#[derive(Deserialize)]
struct RawOracle {
    _id: String,
    name: String,
    #[serde(default)]
    rows: Vec<RawOracleRow>,
}

#[derive(Deserialize)]
struct RawOracleRow {
    min: u32,
    max: u32,
    text: String,
}

#[derive(Deserialize)]
struct RawAssetCollection {
    name: String,
    #[serde(default)]
    contents: std::collections::HashMap<String, RawAsset>,
}

#[derive(Deserialize)]
struct RawAsset {
    _id: String,
    name: String,
    #[serde(default)]
    requirement: Option<String>,
    #[serde(default)]
    abilities: Vec<RawAbility>,
}

#[derive(Deserialize)]
struct RawAbility {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    text: String,
}

#[derive(Deserialize)]
struct RawMoveCollection {
    name: String,
    #[serde(default)]
    contents: std::collections::HashMap<String, RawMove>,
}

#[derive(Deserialize)]
struct RawMove {
    _id: String,
    name: String,
    #[serde(default)]
    trigger: Option<RawTrigger>,
    #[serde(default)]
    text: String,
    #[serde(default)]
    outcomes: Option<RawOutcomes>,
}

#[derive(Deserialize)]
struct RawTrigger {
    #[serde(default)]
    text: String,
}

#[derive(Deserialize)]
struct RawOutcomes {
    strong_hit: Option<RawOutcome>,
    weak_hit: Option<RawOutcome>,
    miss: Option<RawOutcome>,
}

#[derive(Deserialize)]
struct RawOutcome {
    text: String,
}

fn parse_classic() -> Result<DataswornData, String> {
    let raw: RawRuleset =
        serde_json::from_str(CLASSIC_JSON).map_err(|e| format!("Parse error: {}", e))?;

    let mut oracles = Vec::new();
    for (_, collection) in &raw.oracles {
        for (_, oracle) in &collection.contents {
            if oracle.rows.is_empty() {
                continue;
            }
            oracles.push(OracleTable {
                id: oracle._id.clone(),
                name: oracle.name.clone(),
                category: collection.name.clone(),
                rows: oracle
                    .rows
                    .iter()
                    .map(|r| OracleRow {
                        min: r.min,
                        max: r.max,
                        text: r.text.clone(),
                    })
                    .collect(),
            });
        }
    }
    oracles.sort_by(|a, b| a.id.cmp(&b.id));

    let mut assets = Vec::new();
    for (_, collection) in &raw.assets {
        for (_, asset) in &collection.contents {
            assets.push(Asset {
                id: asset._id.clone(),
                name: asset.name.clone(),
                category: collection.name.clone(),
                requirement: asset.requirement.clone(),
                abilities: asset
                    .abilities
                    .iter()
                    .map(|a| AssetAbility {
                        enabled: a.enabled,
                        text: a.text.clone(),
                    })
                    .collect(),
            });
        }
    }
    assets.sort_by(|a, b| a.id.cmp(&b.id));

    let mut moves = Vec::new();
    for (_, collection) in &raw.moves {
        for (_, mv) in &collection.contents {
            moves.push(Move {
                id: mv._id.clone(),
                name: mv.name.clone(),
                category: collection.name.clone(),
                trigger_text: mv
                    .trigger
                    .as_ref()
                    .map(|t| t.text.clone())
                    .unwrap_or_default(),
                text: mv.text.clone(),
                strong_hit: mv
                    .outcomes
                    .as_ref()
                    .and_then(|o| o.strong_hit.as_ref())
                    .map(|h| h.text.clone()),
                weak_hit: mv
                    .outcomes
                    .as_ref()
                    .and_then(|o| o.weak_hit.as_ref())
                    .map(|h| h.text.clone()),
                miss: mv
                    .outcomes
                    .as_ref()
                    .and_then(|o| o.miss.as_ref())
                    .map(|h| h.text.clone()),
            });
        }
    }
    moves.sort_by(|a, b| a.id.cmp(&b.id));

    Ok(DataswornData {
        oracles,
        assets,
        moves,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_data_loads() {
        let d = data();
        assert!(!d.oracles.is_empty(), "oracles should not be empty");
        assert!(!d.assets.is_empty(), "assets should not be empty");
        assert!(!d.moves.is_empty(), "moves should not be empty");
    }

    #[test]
    fn test_oracle_rows_have_valid_ranges() {
        for oracle in oracles() {
            for row in &oracle.rows {
                assert!(row.min <= row.max, "oracle {} has invalid row range", oracle.id);
                assert!(!row.text.is_empty(), "oracle {} has empty row text", oracle.id);
            }
        }
    }

    #[test]
    fn test_assets_have_abilities() {
        for asset in assets() {
            assert!(
                !asset.abilities.is_empty(),
                "asset {} has no abilities",
                asset.id
            );
        }
    }

    #[test]
    fn test_oracle_by_id() {
        let action = oracle_by_id("classic/oracles/action_and_theme/action");
        assert!(action.is_some(), "action oracle should exist");
        assert_eq!(action.unwrap().rows.len(), 100);
    }

    #[test]
    fn test_move_face_danger() {
        let m = move_by_id("classic/moves/adventure/face_danger");
        assert!(m.is_some(), "Face Danger move should exist");
        let m = m.unwrap();
        assert!(!m.trigger_text.is_empty());
        assert!(m.strong_hit.is_some());
        assert!(m.weak_hit.is_some());
        assert!(m.miss.is_some());
    }
}
