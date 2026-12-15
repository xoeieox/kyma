//! SillyTavern character-card import (intent 3, design §1).
//!
//! Data-plane only: parses an ST V2 card JSON (V3 `spec` tolerated cheaply)
//! and maps it onto the Kyma character shape — a `world_cards` row
//! (card_type="character") plus a `player_characters` wrapper — per the
//! ratified mapping table in the character-creation design §1.3.
//!
//! Posture (Erah ruling): SillyTavern is READ-ONLY; Kyma accommodates ST
//! field conventions wholesale. No LLM calls, no chat-behavior change.
//! Fields with no native Kyma home are stored losslessly in
//! `metadata_json` (no silent drops); shape adaptations are recorded as
//! SHAPE NOTES in the mapping doc table. PNG-embedded (`tEXt`/base64)
//! cards are a declared follow-up: this module is JSON-first.

use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::models::{PlayerCharacter, WorldCard};

/// Envelope `{spec, spec_version, data:{…}}` per the ST card spec.
#[derive(Debug, Clone, Deserialize)]
pub struct StCardEnvelope {
    pub spec: String,
    #[serde(default)]
    pub spec_version: String,
    pub data: StCardData,
}

/// The V2 `data` object. Everything except `name` is defaulted so V3's
/// additional optional fields (and unknown keys, which serde ignores)
/// never break the parse.
#[derive(Debug, Clone, Deserialize)]
pub struct StCardData {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub personality: String,
    #[serde(default)]
    pub scenario: String,
    #[serde(default)]
    pub first_mes: String,
    #[serde(default)]
    pub mes_example: String,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default)]
    pub creator_notes: String,
    #[serde(default)]
    pub post_history_instructions: String,
    #[serde(default)]
    pub alternate_greetings: Vec<String>,
    /// Raw JSON parked verbatim — Kyma has no lorebook runtime in v0.
    #[serde(default)]
    pub character_book: Option<Value>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub creator: String,
    #[serde(default)]
    pub character_version: String,
    #[serde(default)]
    pub extensions: Map<String, Value>,
}

/// A parsed card plus the lineage hash of the exact source bytes.
#[derive(Debug, Clone)]
pub struct StCard {
    pub spec: String,
    pub spec_version: String,
    pub data: StCardData,
    /// sha256 hex of the raw JSON text — idempotency + lineage stamp.
    pub source_sha256: String,
}

/// Parse an ST card JSON document. Accepts `chara_card_v2`; tolerates the
/// in-field `chara_card_v3` spec string (same `data` shape superset).
pub fn parse_st_card_json(text: &str) -> Result<StCard, String> {
    let env: StCardEnvelope =
        serde_json::from_str(text).map_err(|e| format!("ST card JSON invalid: {e}"))?;
    if env.spec != "chara_card_v2" && env.spec != "chara_card_v3" {
        return Err(format!(
            "Unsupported ST card spec {:?} (accepts chara_card_v2, tolerates chara_card_v3)",
            env.spec
        ));
    }
    if env.data.name.trim().is_empty() {
        return Err("ST card data.name is required".to_string());
    }
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    Ok(StCard {
        spec: env.spec,
        spec_version: env.spec_version,
        data: env.data,
        source_sha256: hex_lower(&hasher.finalize()),
    })
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Derived Kyma-side field values for an imported card (pure; no ids or
/// timestamps — see [`build_rows`] for full rows).
#[derive(Debug, Clone)]
pub struct StCardMapping {
    /// `world_cards.content`: description (surface layer, SHAPE NOTE: ST's
    /// flat blob lands whole in `content`; re-layering across
    /// known/learned/secret is the assistant-loop job, design §2) plus the
    /// personality block appended under a `## Personality` heading
    /// (SHAPE NOTE: structure flattened; raw kept in metadata).
    pub content: String,
    /// The character's permanent instructions (ST `system_prompt`, r7 §4):
    /// an editable card field, persisted on `world_cards.persona_instructions`
    /// by the lorebook module's converter mapping (commit #2). The quarantine
    /// posture of metadata_json.st_prompt_import (default-off) is untouched.
    pub persona_instructions: String,
    /// `world_cards.metadata_json`: every ST field without a native Kyma
    /// home, verbatim — no silent drops.
    pub metadata_json: String,
}

/// ST → Kyma field mapping per design §1.3 (wholesale; ST is read-only).
pub fn map_st_card(card: &StCard) -> StCardMapping {
    let d = &card.data;
    let content = if d.personality.trim().is_empty() {
        d.description.clone()
    } else {
        format!("{}\n\n## Personality\n\n{}", d.description.trim_end(), d.personality.trim())
    };
    // Quarantine (design §6): ST-authored prompt-injection surfaces are
    // stored but default OFF and never auto-activate.
    let quarantined =
        !d.system_prompt.trim().is_empty() || !d.post_history_instructions.trim().is_empty();
    let mut meta = Map::new();
    meta.insert("personality".into(), json!(d.personality));
    meta.insert("scenario".into(), json!(d.scenario));
    meta.insert("first_mes".into(), json!(d.first_mes));
    meta.insert("mes_example".into(), json!(d.mes_example));
    meta.insert("creator_notes".into(), json!(d.creator_notes));
    meta.insert("alternate_greetings".into(), json!(d.alternate_greetings));
    meta.insert("tags".into(), json!(d.tags));
    meta.insert("creator".into(), json!(d.creator));
    meta.insert("character_version".into(), json!(d.character_version));
    meta.insert("extensions".into(), Value::Object(d.extensions.clone()));
    if let Some(book) = &d.character_book {
        // Parked verbatim — Kyma v0 has no per-card lorebook runtime
        // (honest gap note; the raw book survives intact for a v1 home).
        meta.insert("character_book".into(), book.clone());
    }
    meta.insert(
        "st_prompt_import".into(),
        json!({
            "system_prompt": d.system_prompt,
            "post_history_instructions": d.post_history_instructions,
            "enabled": false,
            "quarantined": quarantined,
        }),
    );
    meta.insert(
        "st_import".into(),
        json!({
            "source_format": card.spec,
            "source_spec_version": card.spec_version,
            "source_sha256": card.source_sha256,
        }),
    );
    StCardMapping {
        content,
        persona_instructions: d.system_prompt.clone(),
        metadata_json: Value::Object(meta).to_string(),
    }
}

/// Assemble the two persisted rows from a parsed card + mapping.
/// Ids/timestamps are injected so tests stay deterministic.
pub fn build_rows(
    card: &StCard,
    m: &StCardMapping,
    campaign_id: &str,
    card_id: &str,
    character_id: &str,
    now: &str,
) -> (WorldCard, PlayerCharacter) {
    let world_card = WorldCard {
        id: card_id.to_string(),
        card_type: "character".to_string(),
        title: card.data.name.clone(),
        content: m.content.clone(),
        content_known: None,
        content_learned: None,
        content_secret: None,
        learned_visible: false,
        axis_layer: None,
        seed_resonance: None,
        seed_resonance_note: None,
        source: "st_import".to_string(),
        status: "proposed".to_string(),
        graph_x: None,
        graph_y: None,
        metadata_json: Some(m.metadata_json.clone()),
        is_anchor: false,
        created_at: now.to_string(),
        updated_at: now.to_string(),
    };
    let pc = PlayerCharacter {
        id: character_id.to_string(),
        campaign_id: campaign_id.to_string(),
        card_id: Some(card_id.to_string()),
        player_name: card.data.name.clone(),
        concept: None,
        status: "draft".to_string(),
        metadata_json: Some(format!(
            "{{\"st_import\":{{\"source_sha256\":\"{}\",\"source_format\":\"{}\"}}}}",
            card.source_sha256, card.spec
        )),
        created_at: now.to_string(),
        updated_at: now.to_string(),
    };
    (world_card, pc)
}

/// Spec-faithful V2 fixture (authored from the canonical ST V2 field set,
/// including a full `character_book` entry) — never Erah's ST install.
#[cfg(test)]
pub fn fixture_card_json(version: &str, description: &str) -> String {
    json!({
        "spec": "chara_card_v2",
        "spec_version": "v2.0",
        "data": {
            "name": "Testera the Keeper",
            "description": description,
            "personality": "PERS-MAIN",
            "scenario": "SCEN-TEXT",
            "first_mes": "FIRST-MES",
            "mes_example": "MES-EXAMPLE",
            "system_prompt": "SYS-PROMPT",
            "creator_notes": "CREATOR-NOTES",
            "post_history_instructions": "PHI-TEXT",
            "alternate_greetings": ["ALT-1", "ALT-2"],
            "character_book": {
                "name": "Testera Lore",
                "description": "CB-DESC",
                "scan_depth": 3,
                "token_budget": 2048,
                "recursive_scanning": false,
                "extensions": {"cb_ext": true},
                "entries": [{
                    "id": 7,
                    "comment": "",
                    "name": "Lore-7",
                    "enabled": true,
                    "constant": false,
                    "position": "before_char",
                    "content": "CB-ENTRY-CONTENT",
                    "extensions": {"e": 1},
                    "insertion_order": 2,
                    "case_sensitive": false,
                    "keys": ["keeper"],
                    "secondary_keys": ["vault"],
                    "selective": true,
                    "priority": 10
                }]
            },
            "creator": "Tester",
            "character_version": version,
            "create_date": 1700000000u64,
            "date_of_last_edit": 1700000001u64,
            "tags": ["fantasy", "imported"],
            "extensions": {"depth": 2, "root": {"nested": [1, 2]}}
        }
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::{fixture_card_json, map_st_card, parse_st_card_json};
    use serde_json::json;

    #[test]
    fn parses_full_v2_fixture_and_hashes_source() {
        let text = fixture_card_json("1.0", "DESC-MAIN");
        let card = parse_st_card_json(&text).expect("fixture must parse");
        assert_eq!(card.spec, "chara_card_v2");
        assert_eq!(card.data.name, "Testera the Keeper");
        assert_eq!(card.source_sha256.len(), 64);
        assert!(card.source_sha256.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn tolerates_v3_spec_string() {
        let text = fixture_card_json("1.0", "DESC-MAIN").replace("chara_card_v2", "chara_card_v3");
        let card = parse_st_card_json(&text).expect("v3 spec must be tolerated");
        assert_eq!(card.spec, "chara_card_v3");
    }

    #[test]
    fn rejects_unknown_spec_with_clear_banner() {
        let text = fixture_card_json("1.0", "DESC-MAIN").replace("chara_card_v2", "chara_card_v9");
        let err = parse_st_card_json(&text).unwrap_err();
        assert!(err.contains("Unsupported ST card spec"), "{err}");
    }

    #[test]
    fn rejects_empty_name() {
        let text = fixture_card_json("1.0", "DESC").replace("Testera the Keeper", "   ");
        assert!(parse_st_card_json(&text).is_err());
    }

    #[test]
    fn missing_optional_fields_default_to_empty() {
        let minimal = r#"{"spec":"chara_card_v2","spec_version":"v2.0","data":{"name":"Min"}}"#;
        let card = parse_st_card_json(minimal).expect("name-only data must parse");
        assert!(card.data.description.is_empty());
        assert!(card.data.alternate_greetings.is_empty());
        assert!(card.data.character_book.is_none());
        assert!(card.data.extensions.is_empty());
    }

    #[test]
    fn personality_appended_to_content_and_kept_raw() {
        let card = parse_st_card_json(&fixture_card_json("1.0", "DESC-MAIN")).unwrap();
        let m = map_st_card(&card);
        assert_eq!(m.content, "DESC-MAIN\n\n## Personality\n\nPERS-MAIN");
        let meta: serde_json::Value = serde_json::from_str(&m.metadata_json).unwrap();
        assert_eq!(meta["personality"], json!("PERS-MAIN"));
    }

    #[test]
    fn prompt_fields_quarantined_default_off() {
        let card = parse_st_card_json(&fixture_card_json("1.0", "DESC-MAIN")).unwrap();
        let meta: serde_json::Value =
            serde_json::from_str(&map_st_card(&card).metadata_json).unwrap();
        assert_eq!(meta["st_prompt_import"]["system_prompt"], json!("SYS-PROMPT"));
        assert_eq!(meta["st_prompt_import"]["post_history_instructions"], json!("PHI-TEXT"));
        assert_eq!(meta["st_prompt_import"]["enabled"], json!(false));
        assert_eq!(meta["st_prompt_import"]["quarantined"], json!(true));
    }

    #[test]
    fn character_book_and_extensions_preserved_verbatim() {
        let text = fixture_card_json("1.0", "DESC-MAIN");
        let src: serde_json::Value = serde_json::from_str(&text).unwrap();
        let card = parse_st_card_json(&text).unwrap();
        let meta: serde_json::Value =
            serde_json::from_str(&map_st_card(&card).metadata_json).unwrap();
        assert_eq!(meta["character_book"], src["data"]["character_book"]);
        assert_eq!(meta["extensions"], src["data"]["extensions"]);
    }

    #[test]
    fn source_hash_changes_with_bytes() {
        let a = parse_st_card_json(&fixture_card_json("1.0", "DESC-A")).unwrap();
        let b = parse_st_card_json(&fixture_card_json("1.0", "DESC-B")).unwrap();
        assert_ne!(a.source_sha256, b.source_sha256);
    }
}

/// Outcome of an ST-card import (returned by the `import_st_card` command
/// and surfaced in the characters page).
#[derive(Debug, Clone, serde::Serialize)]
pub struct StImportOutcome {
    /// Honest line for skip branches when the wrapper row is gone.
    pub detail: Option<String>,
    /// "created" | "updated" | "skipped-unchanged" | "skipped-protected"
    pub outcome: String,
    pub card_id: String,
    pub character_id: Option<String>,
    pub name: String,
    pub character_version: String,
    pub source_sha256: String,
}

// --- Intent 4: chat glue (greeting + persona assembly, data-plane) ---

/// The opening line a session starts with for an ST-imported character
/// (dispatch INTENT 4 (1); round-5 F1 ladder). CHOICE: pick-index
/// semantics — `greeting_index` 0/None = `first_mes`; N>=1 =
/// `alternate_greetings[N-1]`. An out-of-range or empty pick falls through an
/// honest ladder — `first_mes` (non-empty) then the first non-empty
/// `alternate_greetings` — so a valid alternate never strands a session
/// greetingless (deterministic, never empty-fails a session start when any
/// greeting text exists). Returns `None` for non-ST-import metadata or when
/// every candidate is empty or absent (then the session simply starts
/// without a greeting row).
///
/// WHITELIST: reads only `st_import` (the import gate), `first_mes` and
/// `alternate_greetings`. It structurally cannot see `st_prompt_import`.
pub fn st_import_greeting(metadata_json: &str, greeting_index: Option<i32>) -> Option<String> {
    let meta = serde_json::from_str::<Value>(metadata_json).ok()?;
    if meta.get("st_import").is_none() {
        return None;
    }
    let non_empty = |s: &str| !s.trim().is_empty();
    let first = meta
        .get("first_mes")
        .and_then(|v| v.as_str())
        .filter(|s| non_empty(s))
        .map(|s| s.to_string());
    let alts: Vec<String> = meta
        .get("alternate_greetings")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let idx = greeting_index.unwrap_or(0).max(0) as usize;
    if idx == 0 {
        return first.or_else(|| alts.iter().find(|s| non_empty(s.as_str())).cloned());
    }
    alts.get(idx - 1)
        .filter(|s| non_empty(s.as_str()))
        .cloned()
        .or(first)
        .or_else(|| alts.iter().find(|s| non_empty(s.as_str())).cloned())
}

/// The system-prompt persona section for an ST-imported character
/// (dispatch INTENT 4 (2)). WHITELIST ONLY: the card's `content` column —
/// which for imported cards is the ST description with the `## Personality`
/// append (shape note, design §1.3) — and `scenario` from metadata.
///
/// QUARANTINE IS SACRED (§6): this builder never reads
/// `metadata_json.st_prompt_import` (system_prompt /
/// post_history_instructions), `creator_notes`, or `character_book`; a test
/// pins sentinel absence end-to-end through the assembled prompt.
pub fn st_persona_block(card_content: &str, metadata_json: &str) -> Option<String> {
    let meta = serde_json::from_str::<Value>(metadata_json).ok()?;
    if meta.get("st_import").is_none() {
        return None;
    }
    let scenario = meta
        .get("scenario")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    let mut block = String::from(
        "## The Imported Character Sheet (SillyTavern import)\n\
         You are continuing work on this character, imported wholesale from a\n\
         SillyTavern card. Treat this sheet as the current truth of who the\n\
         character is — do not invent contradictions:\n",
    );
    let content = card_content.trim();
    if !content.is_empty() {
        block.push_str("\n### Description\n");
        block.push_str(content);
        block.push('\n');
    }
    if let Some(sc) = scenario {
        block.push_str("\n### Scenario\n");
        block.push_str(sc.trim());
        block.push('\n');
    }
    Some(block)
}

#[cfg(test)]
mod chat_glue_tests {
    use super::{fixture_card_json, parse_st_card_json, st_import_greeting, st_persona_block, StCard};
    use serde_json::{json, Value};

    fn parsed() -> StCard {
        parse_st_card_json(&fixture_card_json("1.0", "DESC-MAIN")).unwrap()
    }

    /// The card metadata with sentinel values in the quarantined fields.
    fn quarantined_meta() -> (String, String) {
        let mut card: Value = serde_json::from_str(&fixture_card_json("1.0", "DESC-MAIN")).unwrap();
        card["data"]["system_prompt"] = json!("SENTINEL-SYSTEM-PROMPT-LEAK");
        card["data"]["post_history_instructions"] = json!("SENTINEL-PHI-LEAK");
        let parsed = parse_st_card_json(&card.to_string()).unwrap();
        let meta = super::map_st_card(&parsed).metadata_json;
        (meta, "SENTINEL-SYSTEM-PROMPT-LEAK".to_string())
    }

    #[test]
    fn greeting_defaults_to_first_mes() {
        let m = parsed();
        let mapping = super::map_st_card(&m);
        let meta = mapping.metadata_json;
        assert_eq!(st_import_greeting(&meta, None).as_deref(), Some("FIRST-MES"));
        assert_eq!(st_import_greeting(&meta, Some(0)).as_deref(), Some("FIRST-MES"));
    }

    #[test]
    fn greeting_picks_alternate_by_index_with_fallback() {
        let meta = super::map_st_card(&parsed()).metadata_json;
        assert_eq!(st_import_greeting(&meta, Some(1)).as_deref(), Some("ALT-1"));
        assert_eq!(st_import_greeting(&meta, Some(2)).as_deref(), Some("ALT-2"));
        // Out of range -> honest fallback to first_mes, never None.
        assert_eq!(st_import_greeting(&meta, Some(99)).as_deref(), Some("FIRST-MES"));
    }

    #[test]
    fn greeting_none_for_native_or_contentless() {
        // Native (non-ST-import) metadata -> None.
        assert_eq!(st_import_greeting(r#"{"tags":[]}"#, None), None);
        // ST-import card whose source had no greeting text at all.
        let mut card: Value = serde_json::from_str(&fixture_card_json("1.0", "DESC-MAIN")).unwrap();
        card["data"]["first_mes"] = json!("");
        card["data"]["alternate_greetings"] = json!([]);
        let parsed = parse_st_card_json(&card.to_string()).unwrap();
        let meta = super::map_st_card(&parsed).metadata_json;
        assert_eq!(st_import_greeting(&meta, Some(3)), None);
    }

    #[test]
    fn greeting_empty_first_mes_falls_back_to_first_nonempty_alternate() {
        // Round-5 F1: an empty first_mes must never strand a session that has
        // valid alternates; all-empty stays an honest None.
        let mut card: Value = serde_json::from_str(&fixture_card_json("1.0", "DESC-MAIN")).unwrap();
        card["data"]["first_mes"] = json!("");
        card["data"]["alternate_greetings"] = json!(["", "   ", "ALT-NONEMPTY"]);
        let parsed = parse_st_card_json(&card.to_string()).unwrap();
        let meta = super::map_st_card(&parsed).metadata_json;
        // Default pick: empty first_mes -> first NON-EMPTY alternate.
        assert_eq!(st_import_greeting(&meta, None).as_deref(), Some("ALT-NONEMPTY"));
        assert_eq!(st_import_greeting(&meta, Some(0)).as_deref(), Some("ALT-NONEMPTY"));
        // Out-of-range pick with empty first_mes -> same honest ladder.
        assert_eq!(st_import_greeting(&meta, Some(99)).as_deref(), Some("ALT-NONEMPTY"));
        // The selected alternate itself empty -> ladder, not None.
        assert_eq!(st_import_greeting(&meta, Some(1)).as_deref(), Some("ALT-NONEMPTY"));
        // Every candidate empty or absent -> None (session starts greetingless).
        card["data"]["alternate_greetings"] = json!(["", "  ", ""]);
        let parsed = parse_st_card_json(&card.to_string()).unwrap();
        let meta = super::map_st_card(&parsed).metadata_json;
        assert_eq!(st_import_greeting(&meta, None), None);
        assert_eq!(st_import_greeting(&meta, Some(2)), None);
    }

    #[test]
    fn persona_block_carries_whitelist_only() {
        let (meta, sentinel_sp) = quarantined_meta();
        let (_, sentinel_phi) = {
            // PHI sentinel lives in the same doc; carry both names.
            ((), "SENTINEL-PHI-LEAK".to_string())
        };
        let block = st_persona_block("DESC-MAIN\n\n## Personality\n\nPERS-MAIN", &meta)
            .expect("st_import card must yield a persona block");
        assert!(block.contains("DESC-MAIN"), "content whitelisted");
        assert!(block.contains("PERS-MAIN"), "## Personality append rides with content");
        assert!(block.contains("SCEN-TEXT"), "scenario whitelisted");
        assert!(!block.contains(&sentinel_sp), "quarantined system_prompt must never appear");
        assert!(!block.contains(&sentinel_phi), "quarantined post_history_instructions must never appear");
        assert!(!block.contains("CREATOR-NOTES"), "creator_notes is not persona");
    }

    #[test]
    fn persona_block_none_for_native_cards() {
        assert_eq!(st_persona_block("anything", r#"{"tags":[]}"#), None);
        assert_eq!(st_persona_block("anything", "not json"), None);
    }
}

/// One greeting option for the playground picker (r7 §1). `greeting_index`
/// carries the SAME pick-index semantics as [`st_import_greeting`] (0 =
/// first_mes, N>=1 = alternate_greetings[N-1]), so whatever the picker
/// selects is exactly what session start inserts - no fork.
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct GreetingOption {
    pub greeting_index: i32,
    pub content: String,
}

/// The ordered greeting options an ST-imported card presents (r7 §1 greeting
/// picker). WHITELIST: reads only `st_import` (the import gate), `first_mes`
/// and `alternate_greetings` - structurally cannot see `st_prompt_import`.
/// Whitespace-only candidates are dropped; empty for non-ST-import metadata.
pub fn st_import_greeting_options(metadata_json: &str) -> Vec<GreetingOption> {
    let Ok(meta) = serde_json::from_str::<Value>(metadata_json) else {
        return Vec::new();
    };
    if meta.get("st_import").is_none() {
        return Vec::new();
    }
    let keep = |s: &str| !s.trim().is_empty();
    let mut out = Vec::new();
    if let Some(f) = meta.get("first_mes").and_then(|v| v.as_str()).filter(|s| keep(s)) {
        out.push(GreetingOption { greeting_index: 0, content: f.to_string() });
    }
    if let Some(arr) = meta.get("alternate_greetings").and_then(|v| v.as_array()) {
        for (i, v) in arr.iter().enumerate() {
            if let Some(s) = v.as_str().filter(|s| keep(s)) {
                out.push(GreetingOption { greeting_index: (i + 1) as i32, content: s.to_string() });
            }
        }
    }
    out
}

#[cfg(test)]
mod greeting_options_tests {
    use super::{fixture_card_json, map_st_card, parse_st_card_json, st_import_greeting, st_import_greeting_options, GreetingOption};
    use serde_json::{json, Value};

    #[test]
    fn options_carry_pick_indices_matching_the_greeting_ladder() {
        let meta = map_st_card(&parse_st_card_json(&fixture_card_json("1.0", "D")).unwrap()).metadata_json;
        assert_eq!(
            st_import_greeting_options(&meta),
            vec![
                GreetingOption { greeting_index: 0, content: "FIRST-MES".into() },
                GreetingOption { greeting_index: 1, content: "ALT-1".into() },
                GreetingOption { greeting_index: 2, content: "ALT-2".into() },
            ]
        );
        // Whatever the picker offers, st_import_greeting reproduces exactly.
        for opt in st_import_greeting_options(&meta) {
            assert_eq!(st_import_greeting(&meta, Some(opt.greeting_index)).as_deref(), Some(opt.content.as_str()));
        }
    }

    #[test]
    fn options_drop_empty_candidates_and_non_import_metadata() {
        let mut card: Value = serde_json::from_str(&fixture_card_json("1.0", "D")).unwrap();
        card["data"]["first_mes"] = json!("   ");
        card["data"]["alternate_greetings"] = json!(["", "OK-A", "  ", "OK-B"]);
        let meta = map_st_card(&parse_st_card_json(&card.to_string()).unwrap()).metadata_json;
        let opts = st_import_greeting_options(&meta);
        assert_eq!(
            opts,
            vec![
                GreetingOption { greeting_index: 2, content: "OK-A".into() },
                GreetingOption { greeting_index: 4, content: "OK-B".into() },
            ],
            "raw pick indices survive the drop: index 4 is alternate_greetings[3]"
        );
        assert!(st_import_greeting_options(r#"{"tags":[]}"#).is_empty());
        assert!(st_import_greeting_options("not json").is_empty());
    }
}

// --- GM chat reply card blocks (spec kyma-chat-reply v2 §A.7) ----------------
// st_persona_block and st_import_greeting above are UNTOUCHED by this feature
// (regression guard Test 11); the two builders below share the private
// chat_sections renderer (MEDIUM-2 shared-section decision).

fn chat_sections(header: &str, sections: &[(&str, Option<&str>)]) -> Option<String> {
    let mut body = String::new();
    for (title, value) in sections {
        if let Some(v) = value.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            body.push_str(&format!("\n### {}\n{}\n", title, v));
        }
    }
    if body.is_empty() {
        return None;
    }
    Some(format!("{}{}", header, body))
}

/// General any-card chat block (non-import path, BLOCKER-2 fold). Reads ONLY
/// the card `title` + `content` columns (db.rs:206-207; content NOT NULL).
/// Structurally cannot read metadata/st_prompt_import (it never takes
/// metadata_json). None when content is empty.
pub fn card_chat_block(card: &crate::models::WorldCard) -> Option<String> {
    chat_sections(
        "## The Character You Voice\n\
         Treat this sheet as the truth of who the character is \u{2014} do not invent contradictions:\n",
        &[("Description", Some(card.content.as_str()))],
    )
}

/// ST-import chat block (v1 contract, unchanged). GATE: metadata carries
/// `st_import` (else None). WHITELIST ONLY: the `content` column plus
/// metadata `personality`, `scenario`, `mes_example`. NEVER reads
/// `st_prompt_import`, `creator_notes`, or `character_book` (quarantine
/// doctrine; sentinel-pinned against the FINAL assembled prompt - Test 4).
pub fn st_chat_block(card_content: &str, metadata_json: &str) -> Option<String> {
    let meta = serde_json::from_str::<Value>(metadata_json).ok()?;
    if meta.get("st_import").is_none() {
        return None;
    }
    let get = |k: &str| meta.get(k).and_then(|v| v.as_str()).map(|s| s.to_string());
    let pers = get("personality");
    let scen = get("scenario");
    let mes = get("mes_example");
    chat_sections(
        "## The Character You Voice (SillyTavern import)\n\
         Treat this sheet as the truth of who the character is \u{2014} do not invent contradictions:\n",
        &[
            ("Description", Some(card_content)),
            ("Personality", pers.as_deref()),
            ("Scenario", scen.as_deref()),
            ("Speech examples", mes.as_deref()),
        ],
    )
}

/// Deterministic seeded opener when the card ladder yields nothing (§C).
/// Same title -> identical string; the blessed copy lives ONLY in
/// constants.rs (grep-gated), so this delegates to `blessed_opener`: the
/// placeholder is replaced at insert time and `stranger` fills it ONLY for
/// an empty name. The row this feeds carries custom_tag "gm_opener"
/// (assistant-mapped via prompts::gm_entry_role_map - the character's own
/// voice, never GM narration).
pub fn seeded_gm_opener(card_title: &str) -> String {
    crate::constants::blessed_opener(card_title)
}
