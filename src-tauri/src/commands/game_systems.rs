use crate::db::{self, DbState};
use crate::game_systems::ironsworn::{data, mechanics, oracles};
use crate::game_systems::wwn::{
    data as wwn_data,
    factions as wwn_factions,
    mechanics as wwn_mechanics,
};
use log::info;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

// --- Oracle commands ---

#[derive(Serialize)]
pub struct OracleRollResult {
    pub table_id: String,
    pub table_name: String,
    pub result: String,
}

#[tauri::command]
pub fn roll_oracle(table_id: String) -> Result<OracleRollResult, String> {
    let table = data::oracle_by_id(&table_id)
        .ok_or_else(|| format!("Oracle table not found: {}", table_id))?;
    let result = oracles::roll_oracle(&table_id)
        .ok_or("Failed to roll oracle")?;
    info!("[roll_oracle] table={} result={:?}", table_id, result);
    Ok(OracleRollResult {
        table_id,
        table_name: table.name.clone(),
        result,
    })
}

#[derive(Serialize)]
pub struct OracleTableSummary {
    pub id: String,
    pub name: String,
    pub category: String,
    pub row_count: usize,
}

#[tauri::command]
pub fn list_oracle_tables() -> Vec<OracleTableSummary> {
    data::oracles()
        .iter()
        .map(|o| OracleTableSummary {
            id: o.id.clone(),
            name: o.name.clone(),
            category: o.category.clone(),
            row_count: o.rows.len(),
        })
        .collect()
}

// --- Asset commands ---

#[derive(Serialize)]
pub struct AssetSummary {
    pub id: String,
    pub name: String,
    pub category: String,
    pub requirement: Option<String>,
    pub ability_count: usize,
}

#[tauri::command]
pub fn list_assets() -> Vec<AssetSummary> {
    data::assets()
        .iter()
        .map(|a| AssetSummary {
            id: a.id.clone(),
            name: a.name.clone(),
            category: a.category.clone(),
            requirement: a.requirement.clone(),
            ability_count: a.abilities.len(),
        })
        .collect()
}

// --- Move commands ---

#[derive(Serialize)]
pub struct MoveSummary {
    pub id: String,
    pub name: String,
    pub category: String,
    pub trigger_text: String,
}

#[tauri::command]
pub fn list_moves() -> Vec<MoveSummary> {
    data::moves()
        .iter()
        .map(|m| MoveSummary {
            id: m.id.clone(),
            name: m.name.clone(),
            category: m.category.clone(),
            trigger_text: m.trigger_text.clone(),
        })
        .collect()
}

// --- Metadata commands ---

#[tauri::command]
pub fn update_card_metadata(
    card_id: String,
    metadata_json: Option<String>,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::update_card_metadata(conn, &card_id, metadata_json.as_deref())?;
    info!("[update_card_metadata] card_id={}", card_id);
    Ok(())
}

#[tauri::command]
pub fn mark_vow_progress(
    card_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<String, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let card = db::get_world_card(conn, &card_id)?.ok_or("Card not found")?;
    let json = card.metadata_json.as_deref().ok_or("Card has no metadata")?;

    let meta = mechanics::deserialize_metadata(json)?;
    match meta {
        mechanics::IronswornMetadata::Vow(mut vow) => {
            mechanics::mark_progress(&mut vow);
            let updated = mechanics::serialize_metadata(&mechanics::IronswornMetadata::Vow(vow))?;
            db::update_card_metadata(conn, &card_id, Some(&updated))?;
            info!("[mark_vow_progress] card_id={}", card_id);
            Ok(updated)
        }
        _ => Err("Card metadata is not an Ironsworn vow".into()),
    }
}

// --- WWN commands ---

#[derive(Serialize)]
pub struct WwnClassSummary {
    pub id: String,
    pub name: String,
    pub class_type: String,
    pub hit_die: String,
    pub has_arts: bool,
    pub art_count: usize,
}

#[tauri::command]
pub fn list_wwn_classes() -> Vec<WwnClassSummary> {
    wwn_data::classes()
        .iter()
        .map(|c| WwnClassSummary {
            id: c.id.clone(),
            name: c.name.clone(),
            class_type: c.class_type.clone(),
            hit_die: c.hit_die.clone(),
            has_arts: c.has_arts,
            art_count: c.arts.len(),
        })
        .collect()
}

#[derive(Serialize)]
pub struct WwnFocusSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub has_level_2: bool,
}

#[tauri::command]
pub fn list_wwn_foci() -> Vec<WwnFocusSummary> {
    wwn_data::foci()
        .iter()
        .map(|f| WwnFocusSummary {
            id: f.id.clone(),
            name: f.name.clone(),
            description: f.description.clone(),
            has_level_2: !f.level_2.is_empty(),
        })
        .collect()
}

#[derive(Serialize)]
pub struct WwnFactionAssetSummary {
    pub id: String,
    pub name: String,
    pub asset_type: String,
    pub min_rating: i32,
    pub cost: i32,
    pub hp: i32,
    pub magic_requirement: String,
}

#[tauri::command]
pub fn list_wwn_faction_assets() -> Vec<WwnFactionAssetSummary> {
    wwn_data::faction_assets()
        .iter()
        .map(|a| WwnFactionAssetSummary {
            id: a.id.clone(),
            name: a.name.clone(),
            asset_type: a.asset_type.clone(),
            min_rating: a.min_rating,
            cost: a.cost,
            hp: a.hp,
            magic_requirement: a.magic_requirement.clone(),
        })
        .collect()
}

#[tauri::command]
pub fn suggest_faction_actions(
    card_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<wwn_factions::SuggestedAction>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let card = db::get_world_card(conn, &card_id)?.ok_or("Card not found")?;
    let json = card.metadata_json.as_deref().ok_or("Card has no metadata")?;

    let meta = wwn_mechanics::deserialize_metadata(json)?;
    match meta {
        wwn_mechanics::WwnMetadata::Faction(fs) => {
            let actions = wwn_factions::suggest_actions(&fs);
            info!("[suggest_faction_actions] card_id={} suggestions={}", card_id, actions.len());
            Ok(actions)
        }
        _ => Err("Card metadata is not a WWN faction".into()),
    }
}

#[tauri::command]
pub fn compute_faction_income(
    card_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<wwn_factions::IncomeResult, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let card = db::get_world_card(conn, &card_id)?.ok_or("Card not found")?;
    let json = card.metadata_json.as_deref().ok_or("Card has no metadata")?;

    let meta = wwn_mechanics::deserialize_metadata(json)?;
    match meta {
        wwn_mechanics::WwnMetadata::Faction(fs) => {
            let income = wwn_factions::compute_income(&fs);
            info!("[compute_faction_income] card_id={} net={}", card_id, income.net_income);
            Ok(income)
        }
        _ => Err("Card metadata is not a WWN faction".into()),
    }
}

// --- WWN character instantiation (kyma-wwn-a1-instantiate-v0) ---

/// Provenance marks per D-064: every field in the written metadata carries a
/// "why" mark. The command itself is the "desk" actor (GM-invoked), so values
/// transcribed from the caller's options are "desk:transcribed"; derived
/// defaults from new_character are "kyma:llm:propose". Nothing is confirmed
/// until a human confirms it ("confirmed_by" starts null).
const WHY_PROPOSE: &str = "kyma:llm:propose";
const WHY_TRANSCRIBED: &str = "desk:transcribed";

/// Options for instantiate_wwn_character. All fields optional; absent fields
/// take new_character defaults.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct WwnInstantiateOptions {
    /// Focus ids, validated against wwn_data::foci().
    pub foci: Vec<String>,
    /// Skill entries {id, rank}; ids validated against wwn_data::skills().
    pub skills: Vec<WwnSkillOption>,
    /// Attribute overrides: {str, con, dex, int, wis, cha}.
    pub attributes: Option<WwnAttributeOptions>,
    /// HP override; max_hp follows hp.
    pub hp: Option<i32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WwnSkillOption {
    pub id: String,
    pub rank: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WwnAttributeOptions {
    pub str: i32,
    pub con: i32,
    pub dex: i32,
    pub int: i32,
    pub wis: i32,
    pub cha: i32,
}

/// Wrap one mechanical field with its D-064 provenance mark.
fn provenance(value: Value, why: &str) -> Value {
    json!({ "value": value, "why": why, "confirmed_by": Value::Null })
}

/// Which fields of a freshly instantiated character were actually supplied by
/// the caller (via options) vs derived from new_character(). Used to classify
/// each field's provenance mark per D-064: caller-supplied = "desk:transcribed",
/// derived default = "kyma:llm:propose".
struct SuppliedFields {
    /// Class is always transcribed (required positional argument).
    class: bool,
    /// Foci were transcribed only when the caller supplied a non-empty list.
    foci: bool,
    /// Skills were transcribed only when the caller supplied a non-empty list.
    skills: bool,
    /// HP was transcribed only when the caller supplied an hp override.
    hp: bool,
    /// max_hp follows hp; transcribed iff hp was transcribed.
    max_hp: bool,
    /// Each attribute was transcribed only when the caller supplied the
    /// corresponding attributes override.
    strength: bool,
    dexterity: bool,
    constitution: bool,
    intelligence: bool,
    wisdom: bool,
    charisma: bool,
}

/// Build the D-064 provenance-marked metadata envelope for a freshly
/// instantiated character. The inner "character" object is the exact
/// WwnMetadata::Character payload the digester and round-trip path consume
/// (the tagged-enum serialization with fields flattened under the tag); the
/// sibling "provenance" map marks every field's origin. Fields the caller
/// actually supplied carry "desk:transcribed"; derived defaults from
/// new_character carry "kyma:llm:propose".
fn instantiate_metadata_json(
    state: &wwn_mechanics::WwnCharacterState,
    supplied: &SuppliedFields,
) -> Result<String, String> {
    let character = serde_json::to_value(wwn_mechanics::WwnMetadata::Character(state.clone()))
        .map_err(|e| format!("Failed to serialize WWN character: {}", e))?;
    // WwnMetadata is a tagged enum (tag = "wwn_type"): the serialized form is
    // {"wwn_type": "character", ...mechanical fields flattened...}. The
    // mechanical fields are everything except the tag itself.
    let fields = character
        .as_object()
        .ok_or("Internal error: character serialization is not an object")?
        .iter()
        .filter(|(k, _)| k.as_str() != "wwn_type")
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect::<Map<String, Value>>();

    let mut provenance_map = Map::new();
    for (key, value) in &fields {
        // Class and explicitly-supplied options are transcribed from the GM's
        // call; everything else (derived defaults from new_character) is
        // proposed. Only mark transcribed when the corresponding option was
        // actually supplied by the caller.
        let why = match key.as_str() {
            "class" if supplied.class => WHY_TRANSCRIBED,
            "foci" if supplied.foci => WHY_TRANSCRIBED,
            "skills" if supplied.skills => WHY_TRANSCRIBED,
            "hp" if supplied.hp => WHY_TRANSCRIBED,
            "max_hp" if supplied.max_hp => WHY_TRANSCRIBED,
            "strength" if supplied.strength => WHY_TRANSCRIBED,
            "dexterity" if supplied.dexterity => WHY_TRANSCRIBED,
            "constitution" if supplied.constitution => WHY_TRANSCRIBED,
            "intelligence" if supplied.intelligence => WHY_TRANSCRIBED,
            "wisdom" if supplied.wisdom => WHY_TRANSCRIBED,
            "charisma" if supplied.charisma => WHY_TRANSCRIBED,
            _ => WHY_PROPOSE,
        };
        provenance_map.insert(key.clone(), provenance(value.clone(), why));
    }

    let envelope = json!({
        "wwn_type": "instantiated_character",
        "schema_version": state.schema_version,
        // The inner object is the exact WwnMetadata::Character serialization
        // (tag + flattened fields), so the digester's deserialize_metadata
        // path consumes it unchanged.
        "character": character,
        "provenance": Value::Object(provenance_map),
    });
    serde_json::to_string(&envelope).map_err(|e| format!("Failed to serialize WWN envelope: {}", e))
}

/// Core of instantiate_wwn_character, split from the command so tests can
/// drive it against a bare connection without a tauri::State handle.
/// Validates the class against wwn_data::classes(), builds WwnCharacterState
/// via new_character + chosen foci/skills, and writes via
/// db::update_card_metadata with D-064 provenance marks. Returns the written
/// metadata envelope JSON.
pub fn instantiate_wwn_character_impl(
    conn: &rusqlite::Connection,
    card_id: &str,
    class: &str,
    options: Option<WwnInstantiateOptions>,
) -> Result<String, String> {
    let options = options.unwrap_or_default();

    // Guard: the card must exist before we write metadata to it.
    db::get_world_card(conn, card_id)?.ok_or("Card not found")?;

    // Validate class against the WWN class data; refusal names the valid list.
    if wwn_data::class_by_id(class).is_none() {
        let mut valid: Vec<&str> = wwn_data::classes().iter().map(|c| c.id.as_str()).collect();
        valid.sort_unstable();
        return Err(format!(
            "Unknown WWN class '{}'. Valid classes: {}",
            class,
            valid.join(", ")
        ));
    }

    // Validate foci ids against the WWN focus data.
    for focus_id in &options.foci {
        if wwn_data::focus_by_id(focus_id).is_none() {
            let mut valid: Vec<&str> = wwn_data::foci().iter().map(|f| f.id.as_str()).collect();
            valid.sort_unstable();
            return Err(format!(
                "Unknown WWN focus '{}'. Valid foci: {}",
                focus_id,
                valid.join(", ")
            ));
        }
    }

    // Validate skill ids and rank bounds (WWN skills are rated 0-4).
    for skill in &options.skills {
        if !wwn_data::skills().iter().any(|s| s.id == skill.id) {
            let mut valid: Vec<&str> = wwn_data::skills().iter().map(|s| s.id.as_str()).collect();
            valid.sort_unstable();
            return Err(format!(
                "Unknown WWN skill '{}'. Valid skills: {}",
                skill.id,
                valid.join(", ")
            ));
        }
        if !(0..=4).contains(&skill.rank) {
            return Err(format!(
                "WWN skill '{}' rank {} out of bounds (0-4).",
                skill.id, skill.rank
            ));
        }
    }

    // Build the state: new_character defaults, then GM-chosen overrides.
    let mut state = wwn_mechanics::new_character(class);
    state.foci = options.foci.clone();
    state.skills = options
        .skills
        .iter()
        .map(|s| wwn_mechanics::SkillEntry { name: s.id.clone(), level: s.rank })
        .collect();
    if let Some(attrs) = &options.attributes {
        state.strength = attrs.str;
        state.constitution = attrs.con;
        state.dexterity = attrs.dex;
        state.intelligence = attrs.int;
        state.wisdom = attrs.wis;
        state.charisma = attrs.cha;
    }
    if let Some(hp) = options.hp {
        state.hp = hp;
        state.max_hp = hp;
    }

    // Determine which fields were actually supplied by the caller vs derived
    // from new_character(), so provenance marks are accurate per D-064.
    let supplied = SuppliedFields {
        class: true, // class is always a required positional argument
        foci: !options.foci.is_empty(),
        skills: !options.skills.is_empty(),
        hp: options.hp.is_some(),
        max_hp: options.hp.is_some(),
        strength: options.attributes.is_some(),
        dexterity: options.attributes.is_some(),
        constitution: options.attributes.is_some(),
        intelligence: options.attributes.is_some(),
        wisdom: options.attributes.is_some(),
        charisma: options.attributes.is_some(),
    };

    let metadata = instantiate_metadata_json(&state, &supplied)?;
    db::update_card_metadata(conn, card_id, Some(&metadata))?;
    info!(
        "[instantiate_wwn_character] card_id={} class={} foci={} skills={}",
        card_id, class, state.foci.len(), state.skills.len()
    );
    Ok(metadata)
}

#[tauri::command]
pub fn instantiate_wwn_character(
    card_id: String,
    class: String,
    options: Option<Value>,
    db_state: tauri::State<'_, DbState>,
) -> Result<String, String> {
    let options: Option<WwnInstantiateOptions> = match options {
        Some(v) if v.is_null() => None,
        Some(v) => serde_json::from_value(v).map_err(|e| format!("Invalid options: {}", e))?,
        None => None,
    };
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    instantiate_wwn_character_impl(conn, &card_id, &class, options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::WorldCard;

    /// A migrated in-memory world DB with one card inserted.
    fn test_conn_with_card(card_id: &str) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(crate::db::WORLD_SCHEMA).unwrap();
        let card = WorldCard {
            id: card_id.into(),
            card_type: "character".into(),
            title: "Test PC".into(),
            content: "A test character.".into(),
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
            metadata_json: None,
            is_anchor: false,
            created_at: String::new(),
            updated_at: String::new(),
        };
        crate::db::insert_world_card(&conn, &card).unwrap();
        conn
    }

    fn read_metadata(conn: &rusqlite::Connection, card_id: &str) -> Option<String> {
        crate::db::get_world_card(conn, card_id)
            .unwrap()
            .and_then(|c| c.metadata_json)
    }

    /// T1. Round-trip: instantiate, read back the metadata, deserialize the
    /// inner character to WwnCharacterState, assert field equality.
    #[test]
    fn t1_instantiate_roundtrip_serialize_deserialize() {
        let conn = test_conn_with_card("pc1");
        let options = WwnInstantiateOptions {
            foci: vec!["armsmaster".into(), "die_hard".into()],
            skills: vec![
                WwnSkillOption { id: "stab".into(), rank: 3 },
                WwnSkillOption { id: "exert".into(), rank: 1 },
            ],
            attributes: Some(WwnAttributeOptions {
                str: 13, con: 12, dex: 15, int: 10, wis: 11, cha: 9,
            }),
            hp: Some(9),
        };
        let written = instantiate_wwn_character_impl(&conn, "pc1", "warrior", Some(options)).unwrap();

        // Read back from the DB and pull the inner character object out.
        let stored = read_metadata(&conn, "pc1").expect("metadata written");
        assert_eq!(stored, written);
        let envelope: Value = serde_json::from_str(&stored).unwrap();
        let character = envelope.get("character").cloned().unwrap();

        // Deserialize through the existing mechanics round-trip path.
        let meta = wwn_mechanics::deserialize_metadata(&character.to_string()).unwrap();
        match meta {
            wwn_mechanics::WwnMetadata::Character(c) => {
                assert_eq!(c.class, "warrior");
                assert_eq!(c.level, 1);
                assert_eq!(c.hp, 9);
                assert_eq!(c.max_hp, 9);
                assert_eq!(c.attack_bonus, 1); // warrior default from new_character
                assert_eq!(c.strength, 13);
                assert_eq!(c.constitution, 12);
                assert_eq!(c.dexterity, 15);
                assert_eq!(c.intelligence, 10);
                assert_eq!(c.wisdom, 11);
                assert_eq!(c.charisma, 9);
                assert_eq!(c.foci, vec!["armsmaster".to_string(), "die_hard".to_string()]);
                assert_eq!(c.skills.len(), 2);
                assert_eq!(c.skills[0].name, "stab");
                assert_eq!(c.skills[0].level, 3);
                assert_eq!(c.physical_save, 15); // new_character default
                assert_eq!(c.evasion_save, 15);
                assert_eq!(c.mental_save, 15);
            }
            _ => panic!("Expected Character variant"),
        }
    }

    /// T2. Invalid class refusal: error names the valid class list; no
    /// metadata written.
    #[test]
    fn t2_invalid_class_refusal() {
        let conn = test_conn_with_card("pc2");
        let err = instantiate_wwn_character_impl(&conn, "pc2", "not-a-class", None).unwrap_err();
        assert!(err.contains("not-a-class"), "error names the bad class: {}", err);
        assert!(err.contains("warrior"), "error lists valid classes: {}", err);
        assert!(err.contains("adventurer"), "error lists valid classes: {}", err);
        assert!(read_metadata(&conn, "pc2").is_none(), "no metadata written on refusal");
    }

    /// T3. Invalid foci refusal: error; no metadata written.
    #[test]
    fn t3_invalid_foci_refusal() {
        let conn = test_conn_with_card("pc3");
        let options = WwnInstantiateOptions {
            foci: vec!["not-a-focus".into()],
            ..Default::default()
        };
        let err = instantiate_wwn_character_impl(&conn, "pc3", "warrior", Some(options)).unwrap_err();
        assert!(err.contains("not-a-focus"), "error names the bad focus: {}", err);
        assert!(err.contains("armsmaster"), "error lists valid foci: {}", err);
        assert!(read_metadata(&conn, "pc3").is_none(), "no metadata written on refusal");

        // Invalid skill id refuses too.
        let options = WwnInstantiateOptions {
            skills: vec![WwnSkillOption { id: "not-a-skill".into(), rank: 1 }],
            ..Default::default()
        };
        let err = instantiate_wwn_character_impl(&conn, "pc3", "warrior", Some(options)).unwrap_err();
        assert!(err.contains("not-a-skill"), "error names the bad skill: {}", err);
        assert!(read_metadata(&conn, "pc3").is_none(), "no metadata written on skill refusal");
    }

    /// T4. Digestion reports class/skills: after instantiation, the WWN
    /// digester reports the class and skills for that card.
    #[test]
    fn t4_digestion_reports_class_and_skills() {
        let conn = test_conn_with_card("pc4");
        let options = WwnInstantiateOptions {
            foci: vec!["armsmaster".into()],
            skills: vec![WwnSkillOption { id: "stab".into(), rank: 3 }],
            ..Default::default()
        };
        instantiate_wwn_character_impl(&conn, "pc4", "warrior", Some(options)).unwrap();

        let card = crate::db::get_world_card(&conn, "pc4").unwrap().unwrap();
        let nutrients = crate::cpu::digestion::wwn::digest_card(&card, 2);
        assert!(
            nutrients.capability_signature.iter().any(|c| c.contains("warrior")),
            "digester reports the class: {:?}",
            nutrients.capability_signature
        );
        assert!(
            nutrients.capability_signature.iter().any(|c| c.contains("expert stab")),
            "digester reports expert skills: {:?}",
            nutrients.capability_signature
        );
        assert!(
            nutrients.capability_signature.iter().any(|c| c.contains("armsmaster")),
            "digester reports foci: {:?}",
            nutrients.capability_signature
        );
    }

    /// T5. Provenance marks present: every field in the written metadata
    /// carries a "why" mark; no field is pre-confirmed.
    #[test]
    fn t5_provenance_marks_on_every_field() {
        let conn = test_conn_with_card("pc5");
        instantiate_wwn_character_impl(&conn, "pc5", "warrior", None).unwrap();
        let stored = read_metadata(&conn, "pc5").unwrap();
        let envelope: Value = serde_json::from_str(&stored).unwrap();

        let provenance = envelope
            .get("provenance")
            .and_then(Value::as_object)
            .expect("provenance map present");
        let character = envelope
            .get("character")
            .and_then(Value::as_object)
            .expect("character object present");

        // Every mechanical field carries a mark; none is unmarked. The tag
        // itself ("wwn_type") is envelope structure, not a mechanical field.
        assert!(!provenance.is_empty());
        for (key, _field) in character {
            if key == "wwn_type" {
                continue;
            }
            let mark = provenance
                .get(key)
                .unwrap_or_else(|| panic!("field '{}' missing provenance mark", key));
            let why = mark.get("why").and_then(Value::as_str).unwrap_or_else(|| {
                panic!("field '{}' has no 'why' mark: {}", key, mark)
            });
            assert!(
                why == WHY_PROPOSE || why == WHY_TRANSCRIBED,
                "field '{}' has unknown why mark '{}'",
                key,
                why
            );
            // D-064: proposed != converted; nothing is confirmed by default.
            assert!(
                mark.get("confirmed_by").is_some(),
                "field '{}' missing confirmed_by",
                key
            );
            assert!(
                mark.get("confirmed_by").unwrap().is_null(),
                "field '{}' must not be pre-confirmed",
                key
            );
            assert!(mark.get("value").is_some(), "field '{}' missing value", key);
        }

        // Derived defaults carry the propose mark; GM-chosen values the
        // transcribed mark. With options=None, only class is transcribed;
        // all other fields (hp, attributes, foci, skills) are derived
        // defaults from new_character and must carry the propose mark.
        assert_eq!(
            provenance["class"]["why"].as_str(),
            Some(WHY_TRANSCRIBED)
        );
        assert_eq!(
            provenance["level"]["why"].as_str(),
            Some(WHY_PROPOSE)
        );
        assert_eq!(
            provenance["physical_save"]["why"].as_str(),
            Some(WHY_PROPOSE)
        );
        // With options=None, derived fields must NOT be mislabeled as transcribed.
        assert_eq!(
            provenance["hp"]["why"].as_str(),
            Some(WHY_PROPOSE),
            "hp with options=None is a derived default, not transcribed"
        );
        assert_eq!(
            provenance["strength"]["why"].as_str(),
            Some(WHY_PROPOSE),
            "strength with options=None is a derived default, not transcribed"
        );
        assert_eq!(
            provenance["foci"]["why"].as_str(),
            Some(WHY_PROPOSE),
            "foci with options=None is empty/derived, not transcribed"
        );
        assert_eq!(
            provenance["skills"]["why"].as_str(),
            Some(WHY_PROPOSE),
            "skills with options=None is empty/derived, not transcribed"
        );
    }

    /// T6. Defaults-until-converted: a card with no instantiation carries no
    /// confirmed WWN numbers (the D-064 proposed frame); after instantiation
    /// the confirmed numbers replace the proposed frame - and even then every
    /// number stays proposed until a human confirms it.
    #[test]
    fn t6_defaults_until_converted() {
        let conn = test_conn_with_card("pc6");

        // Before instantiation: no metadata, so no confirmed numbers exist.
        assert!(read_metadata(&conn, "pc6").is_none());

        // After instantiation: the written state carries real numbers...
        instantiate_wwn_character_impl(&conn, "pc6", "warrior", None).unwrap();
        let stored = read_metadata(&conn, "pc6").unwrap();
        let envelope: Value = serde_json::from_str(&stored).unwrap();
        let character = envelope.get("character").cloned().unwrap();
        let meta = wwn_mechanics::deserialize_metadata(&character.to_string()).unwrap();
        match meta {
            wwn_mechanics::WwnMetadata::Character(c) => {
                assert_eq!(c.hp, 8, "warrior default HP from new_character");
                assert_eq!(c.max_hp, 8);
            }
            _ => panic!("Expected Character variant"),
        }

        // ...but nothing is confirmed yet: every field is still proposed, so
        // the confirmed frame has not replaced the proposed one.
        let provenance = envelope.get("provenance").and_then(Value::as_object).unwrap();
        for (key, mark) in provenance {
            assert!(
                mark["confirmed_by"].is_null(),
                "field '{}' confirmed without an ask: {}",
                key,
                mark
            );
        }
    }

    /// T7. Card-not-found guard: instantiating on a nonexistent card_id
    /// returns "Card not found" rather than silently succeeding.
    #[test]
    fn t7_card_not_found_guard() {
        let conn = test_conn_with_card("pc7");
        // "nonexistent" card was never inserted.
        let err = instantiate_wwn_character_impl(&conn, "nonexistent", "warrior", None).unwrap_err();
        assert!(
            err.contains("Card not found"),
            "expected 'Card not found' error, got: {}",
            err
        );
    }

    /// T8. Skill rank bounds: rank outside 0-4 is rejected.
    #[test]
    fn t8_skill_rank_bounds() {
        let conn = test_conn_with_card("pc8");

        // Negative rank rejected.
        let options = WwnInstantiateOptions {
            skills: vec![WwnSkillOption { id: "stab".into(), rank: -1 }],
            ..Default::default()
        };
        let err = instantiate_wwn_character_impl(&conn, "pc8", "warrior", Some(options)).unwrap_err();
        assert!(err.contains("out of bounds"), "negative rank rejected: {}", err);
        assert!(err.contains("-1"), "error names the bad rank: {}", err);

        // Rank > 4 rejected.
        let options = WwnInstantiateOptions {
            skills: vec![WwnSkillOption { id: "stab".into(), rank: 5 }],
            ..Default::default()
        };
        let err = instantiate_wwn_character_impl(&conn, "pc8", "warrior", Some(options)).unwrap_err();
        assert!(err.contains("out of bounds"), "rank 5 rejected: {}", err);
        assert!(err.contains("5"), "error names the bad rank: {}", err);

        // Rank 0 and 4 are valid (boundary).
        let options = WwnInstantiateOptions {
            skills: vec![
                WwnSkillOption { id: "stab".into(), rank: 0 },
                WwnSkillOption { id: "exert".into(), rank: 4 },
            ],
            ..Default::default()
        };
        instantiate_wwn_character_impl(&conn, "pc8", "warrior", Some(options)).unwrap();
    }

    /// T9. Provenance classification with full options: when the caller
    /// supplies foci/skills/attributes/hp, those fields carry transcribed;
    /// fields NOT supplied (level, saves, attack_bonus) carry propose.
    #[test]
    fn t9_provenance_with_full_options() {
        let conn = test_conn_with_card("pc9");
        let options = WwnInstantiateOptions {
            foci: vec!["armsmaster".into()],
            skills: vec![WwnSkillOption { id: "stab".into(), rank: 2 }],
            attributes: Some(WwnAttributeOptions {
                str: 14, con: 13, dex: 16, int: 11, wis: 12, cha: 10,
            }),
            hp: Some(10),
        };
        instantiate_wwn_character_impl(&conn, "pc9", "warrior", Some(options)).unwrap();
        let stored = read_metadata(&conn, "pc9").unwrap();
        let envelope: Value = serde_json::from_str(&stored).unwrap();
        let provenance = envelope.get("provenance").and_then(Value::as_object).unwrap();

        // Supplied fields are transcribed.
        assert_eq!(provenance["class"]["why"].as_str(), Some(WHY_TRANSCRIBED));
        assert_eq!(provenance["foci"]["why"].as_str(), Some(WHY_TRANSCRIBED));
        assert_eq!(provenance["skills"]["why"].as_str(), Some(WHY_TRANSCRIBED));
        assert_eq!(provenance["hp"]["why"].as_str(), Some(WHY_TRANSCRIBED));
        assert_eq!(provenance["max_hp"]["why"].as_str(), Some(WHY_TRANSCRIBED));
        assert_eq!(provenance["strength"]["why"].as_str(), Some(WHY_TRANSCRIBED));
        assert_eq!(provenance["dexterity"]["why"].as_str(), Some(WHY_TRANSCRIBED));
        assert_eq!(provenance["constitution"]["why"].as_str(), Some(WHY_TRANSCRIBED));
        assert_eq!(provenance["intelligence"]["why"].as_str(), Some(WHY_TRANSCRIBED));
        assert_eq!(provenance["wisdom"]["why"].as_str(), Some(WHY_TRANSCRIBED));
        assert_eq!(provenance["charisma"]["why"].as_str(), Some(WHY_TRANSCRIBED));

        // Derived fields are propose.
        assert_eq!(provenance["level"]["why"].as_str(), Some(WHY_PROPOSE));
        assert_eq!(provenance["attack_bonus"]["why"].as_str(), Some(WHY_PROPOSE));
        assert_eq!(provenance["physical_save"]["why"].as_str(), Some(WHY_PROPOSE));
        assert_eq!(provenance["evasion_save"]["why"].as_str(), Some(WHY_PROPOSE));
        assert_eq!(provenance["mental_save"]["why"].as_str(), Some(WHY_PROPOSE));
    }
}
