/// KymaWorldAdapter — world-primitive lore-grounding corroboration (cross-node-corroboration-v0).
///
/// Invariants:
/// - World primitives are GM-authored, not Haiku-generated.
///   The seed-assistance phase is conversational; the GM decides what to persist.
/// - Adapter is flag-shaped, not block-shaped at v0. `drift_class = "role"` is surfaced
///   as advisory (trip-sitter territory flag), never as a block.
/// - Haiku calls happen only here (adapter layer). The primitive + DB layers are LLM-free.
use crate::db::{self, DbState};
use crate::llm::{anthropic, prompts, LlmState};
use crate::models::{CorroborationResult, DriftWarning, ProposedWorldArchetypePrimitive, WorldArchetypePrimitive};
use log::{debug, info, warn};

// ---------------------------------------------------------------------------
// GM-authored primitive management
// ---------------------------------------------------------------------------

/// List all world archetype primitives for the currently open world.
#[tauri::command]
pub fn list_world_archetype_primitives(
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<WorldArchetypePrimitive>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_world_archetype_primitives(conn)
}

/// Upsert a GM-approved world archetype primitive.
/// If `id` is provided and the row exists, updates payload + weight.
/// If `id` is None (or the row doesn't exist), inserts a new primitive.
#[tauri::command]
pub fn upsert_world_archetype_primitive(
    id: Option<String>,
    kind: String,
    payload: String,
    weight: f64,
    db_state: tauri::State<'_, DbState>,
) -> Result<WorldArchetypePrimitive, String> {
    if kind != "theme" && kind != "isomorphic_link" {
        return Err(format!("Invalid primitive kind '{}'; must be 'theme' or 'isomorphic_link'", kind));
    }
    // Validate payload is valid JSON
    serde_json::from_str::<serde_json::Value>(&payload)
        .map_err(|e| format!("payload must be valid JSON: {}", e))?;

    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let now = chrono::Utc::now().to_rfc3339();
    let primitive_id = id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

    // Check if row exists for the given id
    let existing = db::get_world_archetype_primitive(conn, &primitive_id)?;
    let primitive = WorldArchetypePrimitive {
        id: primitive_id.clone(),
        kind: kind.clone(),
        payload: payload.clone(),
        weight,
        created_at: existing.as_ref().map(|p| p.created_at.clone()).unwrap_or_else(|| now.clone()),
    };

    if existing.is_some() {
        db::update_world_archetype_primitive(conn, &primitive_id, &payload, weight)?;
        info!("[upsert_world_archetype_primitive] updated id={} kind={}", primitive_id, kind);
    } else {
        db::insert_world_archetype_primitive(conn, &primitive)?;
        info!("[upsert_world_archetype_primitive] inserted id={} kind={}", primitive_id, kind);
    }

    Ok(primitive)
}

/// Delete a world archetype primitive by ID.
#[tauri::command]
pub fn delete_world_archetype_primitive(
    id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::delete_world_archetype_primitive(conn, &id)?;
    info!("[delete_world_archetype_primitive] id={}", id);
    Ok(())
}

// ---------------------------------------------------------------------------
// Primitive seeding (GM-conversational phase)
// ---------------------------------------------------------------------------

/// Response from the primitive-seeding LLM call.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PrimitiveSeedResponse {
    /// Kyma's conversational response guiding the GM toward naming primitives.
    pub llm_text: String,
    /// Proposed primitives extracted from the LLM's <primitives> block (if present).
    /// The GM reviews these and calls `upsert_world_archetype_primitive` for the ones they accept.
    pub proposed_primitives: Vec<ProposedWorldArchetypePrimitive>,
}

/// GM-conversational world-primitive seeding phase.
///
/// The GM describes what makes their world unique in thematic/structural terms.
/// Haiku assists by surfacing implications and proposing candidate primitives.
/// The GM decides what to persist — authoring shape, not generative shape.
///
/// This is the "primitive seed" phase appended to the world-seed flow after the
/// Phase 1 cosmogonic phases (per spec §"MVP shape for the Dead God world").
#[tauri::command]
pub async fn seed_world_archetype_primitives(
    gm_text: String,
    db_state: tauri::State<'_, DbState>,
    llm_state: tauri::State<'_, LlmState>,
) -> Result<PrimitiveSeedResponse, String> {
    // Read world state (seed, cards, existing primitives)
    let (seed_text, world_cards_summary, existing_primitives_text) = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;

        let seed = db::get_seed(conn)?;
        let seed_text = seed.map(|s| {
            let mut parts = vec![s.center_text];
            if let Some(a) = s.axis_above { parts.push(format!("Above: {}", a)); }
            if let Some(h) = s.axis_here  { parts.push(format!("Here: {}", h)); }
            if let Some(b) = s.axis_below { parts.push(format!("Below: {}", b)); }
            parts.join("\n")
        }).unwrap_or_default();

        let cards = db::list_world_cards(conn)?;
        let world_cards_summary = cards
            .iter()
            .filter(|c| c.status == "accepted")
            .map(|c| format!("- {} ({})", c.title, c.card_type))
            .collect::<Vec<_>>()
            .join("\n");

        let primitives = db::list_world_archetype_primitives(conn)?;
        let existing_primitives_text = format_primitives_for_prompt(&primitives);

        (seed_text, world_cards_summary, existing_primitives_text)
    };

    let system_prompt = prompts::build_primitive_seed_prompt(
        &seed_text,
        &world_cards_summary,
        &existing_primitives_text,
    );

    let config = {
        let guard = llm_state.config.lock().map_err(|e| e.to_string())?;
        guard.clone().ok_or("No API key configured. Add ANTHROPIC_API_KEY to .env")?
    };

    info!("[seed_world_archetype_primitives] calling LLM seed phase");
    let messages = vec![anthropic::ApiMessage {
        role: "user".to_string(),
        content: gm_text,
    }];

    let raw_response = crate::llm::call(&llm_state.client, &config, &system_prompt, messages).await?;

    let (llm_text, proposed_primitives) = parse_primitive_seed_response(&raw_response);
    info!("[seed_world_archetype_primitives] proposed_primitives={}", proposed_primitives.len());

    Ok(PrimitiveSeedResponse { llm_text, proposed_primitives })
}

// ---------------------------------------------------------------------------
// KymaWorldAdapter — corroborate a card or character claim
// ---------------------------------------------------------------------------

/// Corroborate the content of a world card against the world's primitive composition.
///
/// Flag-shaped only — returns a DriftWarning if drift is detected, None if clean/uncertain.
/// Never blocks card acceptance.
///
/// `card_id` — the world_cards row to corroborate.
#[tauri::command]
pub async fn corroborate_card(
    card_id: String,
    db_state: tauri::State<'_, DbState>,
    llm_state: tauri::State<'_, LlmState>,
) -> Result<Option<DriftWarning>, String> {
    let (card_title, card_content, primitives, world_context) = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;

        let card = db::get_world_card(conn, &card_id)?
            .ok_or_else(|| format!("Card {} not found", card_id))?;
        let primitives = db::list_world_archetype_primitives(conn)?;
        let all_cards = db::list_world_cards(conn)?;

        // Build a brief world context from the card's title keywords
        let context = all_cards
            .iter()
            .filter(|c| c.status == "accepted" && c.id != card_id)
            .take(10)
            .map(|c| format!("- **{}** ({}): {}", c.title, c.card_type, &c.content.chars().take(80).collect::<String>()))
            .collect::<Vec<_>>()
            .join("\n");

        (card.title, card.content, primitives, context)
    };

    run_kyma_corroboration(
        &card_title,
        &card_content,
        &primitives,
        &world_context,
        &llm_state,
        &db_state,
    ).await
}

/// Corroborate a character's backstory against the world's primitive composition.
///
/// Called at character-submission time (Phase-5 lore-grounding).
/// Flag-shaped — the result is advisory; the GM decides whether to approve/reject.
///
/// `character_id` — the player_characters row to corroborate.
#[tauri::command]
pub async fn corroborate_character(
    character_id: String,
    db_state: tauri::State<'_, DbState>,
    llm_state: tauri::State<'_, LlmState>,
) -> Result<Option<DriftWarning>, String> {
    let (char_title, char_content, primitives, world_context) = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;

        let pc = db::get_player_character(conn, &character_id)?
            .ok_or_else(|| format!("Character {} not found", character_id))?;

        // Get the character's world card if it exists (post-submit)
        let (title, content) = if let Some(ref card_id) = pc.card_id {
            if let Some(card) = db::get_world_card(conn, card_id)? {
                (card.title, card.content)
            } else {
                (pc.player_name.clone(), String::new())
            }
        } else {
            (pc.player_name.clone(), pc.concept.clone().unwrap_or_default())
        };

        let primitives = db::list_world_archetype_primitives(conn)?;
        let all_cards = db::list_world_cards(conn)?;
        let context = all_cards
            .iter()
            .filter(|c| c.status == "accepted")
            .take(10)
            .map(|c| format!("- **{}** ({}): {}", c.title, c.card_type, &c.content.chars().take(80).collect::<String>()))
            .collect::<Vec<_>>()
            .join("\n");

        (title, content, primitives, context)
    };

    if char_content.is_empty() {
        return Ok(None);
    }

    run_kyma_corroboration(
        &char_title,
        &char_content,
        &primitives,
        &world_context,
        &llm_state,
        &db_state,
    ).await
}

// ---------------------------------------------------------------------------
// Batch corroboration — used by explore + enrichment paths
// ---------------------------------------------------------------------------

/// Run corroboration on a batch of (title, content) claims.
///
/// Returns a list of DriftWarnings — only for claims that are "flagged".
/// Returns empty vec if no primitives exist (no-op) or all claims are clean/uncertain.
///
/// This is the internal function used by explore and enrichment commands.
/// One LLM call for the whole batch (not one per card).
pub async fn batch_corroborate(
    claims: &[(String, String)],
    db_state: &tauri::State<'_, DbState>,
    llm_state: &tauri::State<'_, LlmState>,
) -> Result<Vec<DriftWarning>, String> {
    if claims.is_empty() {
        return Ok(vec![]);
    }

    let (primitives, world_context) = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;

        let primitives = db::list_world_archetype_primitives(conn)?;
        let all_cards = db::list_world_cards(conn)?;
        let context = all_cards
            .iter()
            .filter(|c| c.status == "accepted")
            .take(12)
            .map(|c| format!("- **{}** ({}): {}", c.title, c.card_type, &c.content.chars().take(80).collect::<String>()))
            .collect::<Vec<_>>()
            .join("\n");

        (primitives, context)
    };

    // No-op: if no world primitives, skip the LLM call
    if primitives.is_empty() {
        debug!("[batch_corroborate] no world primitives — skipping");
        return Ok(vec![]);
    }

    let world_id = {
        db_state.world_id.lock().map_err(|e| e.to_string())?
            .clone()
            .unwrap_or_else(|| "unknown".to_string())
    };

    let primitives_text = format_primitives_for_prompt(&primitives);
    let system_prompt = prompts::build_corroboration_prompt(
        &primitives_text,
        &world_context,
        claims,
    );

    let config = {
        let guard = llm_state.config.lock().map_err(|e| e.to_string())?;
        match guard.as_ref() {
            Some(c) => c.clone(),
            None => {
                debug!("[batch_corroborate] no LLM config — skipping corroboration");
                return Ok(vec![]);
            }
        }
    };

    info!("[batch_corroborate] corroborating {} claims against {} primitives", claims.len(), primitives.len());

    let messages = vec![anthropic::ApiMessage {
        role: "user".to_string(),
        content: format!("Please corroborate the {} claim(s) listed in the system prompt.", claims.len()),
    }];

    let raw_response = crate::llm::call(&llm_state.client, &config, &system_prompt, messages).await?;

    let results = parse_corroboration_response(&raw_response, claims, &primitives, &world_id);
    let warnings: Vec<DriftWarning> = results
        .into_iter()
        .filter(|(_, r)| r.verdict == "flagged")
        .map(|(title, result)| DriftWarning { card_title: title, result })
        .collect();

    info!("[batch_corroborate] drift_warnings={}", warnings.len());
    Ok(warnings)
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Run the KymaWorldAdapter for a single claim — used by corroborate_card + corroborate_character.
async fn run_kyma_corroboration(
    title: &str,
    content: &str,
    primitives: &[WorldArchetypePrimitive],
    world_context: &str,
    llm_state: &tauri::State<'_, LlmState>,
    db_state: &tauri::State<'_, DbState>,
) -> Result<Option<DriftWarning>, String> {
    if primitives.is_empty() {
        debug!("[kyma_corroboration] no world primitives — returning None");
        return Ok(None);
    }

    let world_id = {
        db_state.world_id.lock().map_err(|e| e.to_string())?
            .clone()
            .unwrap_or_else(|| "unknown".to_string())
    };

    let primitives_text = format_primitives_for_prompt(primitives);
    let claims = vec![(title.to_string(), content.to_string())];
    let system_prompt = prompts::build_corroboration_prompt(&primitives_text, world_context, &claims);

    let config = {
        let guard = llm_state.config.lock().map_err(|e| e.to_string())?;
        match guard.as_ref() {
            Some(c) => c.clone(),
            None => {
                debug!("[kyma_corroboration] no LLM config — returning None");
                return Ok(None);
            }
        }
    };

    let messages = vec![anthropic::ApiMessage {
        role: "user".to_string(),
        content: "Please corroborate the claim listed in the system prompt.".to_string(),
    }];

    let raw_response = crate::llm::call(&llm_state.client, &config, &system_prompt, messages).await?;
    let results = parse_corroboration_response(&raw_response, &claims, primitives, &world_id);

    Ok(results.into_iter().find(|(_, r)| r.verdict == "flagged").map(|(t, r)| DriftWarning {
        card_title: t,
        result: r,
    }))
}

/// Format world primitives into a concise text block for LLM prompts.
fn format_primitives_for_prompt(primitives: &[WorldArchetypePrimitive]) -> String {
    if primitives.is_empty() {
        return String::new();
    }
    primitives.iter().map(|p| {
        let payload: serde_json::Value = serde_json::from_str(&p.payload).unwrap_or(serde_json::Value::Null);
        match p.kind.as_str() {
            "theme" => {
                let name = payload["name"].as_str().unwrap_or("(unnamed)");
                let desc = payload["description"].as_str().unwrap_or("(no description)");
                format!("- [theme] **{}**: {} (weight: {:.1})", name, desc, p.weight)
            }
            "isomorphic_link" => {
                let domains = payload["domains"].as_array()
                    .map(|d| d.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" ↔ "))
                    .unwrap_or_else(|| "(unknown domains)".to_string());
                let shared = payload["shared_primitive"].as_str().unwrap_or("(unspecified)");
                format!("- [isomorphic_link] **{}** via shared primitive: {} (weight: {:.1})", domains, shared, p.weight)
            }
            _ => format!("- [{}] {}", p.kind, p.payload),
        }
    }).collect::<Vec<_>>().join("\n")
}

/// Parse the `<primitives>[...]</primitives>` block from a seed-assistance response.
fn parse_primitive_seed_response(raw: &str) -> (String, Vec<ProposedWorldArchetypePrimitive>) {
    let (before, after) = match (raw.find("<primitives>"), raw.find("</primitives>")) {
        (Some(start), Some(end)) => {
            let json_str = &raw[start + "<primitives>".len()..end];
            let text = format!("{}{}", &raw[..start], &raw[end + "</primitives>".len()..]);
            (text.trim().to_string(), json_str.trim().to_string())
        }
        _ => return (raw.trim().to_string(), vec![]),
    };

    let proposed = match serde_json::from_str::<Vec<serde_json::Value>>(&after) {
        Ok(arr) => arr.into_iter().filter_map(|v| {
            let kind = v["kind"].as_str()?.to_string();
            if kind != "theme" && kind != "isomorphic_link" { return None; }
            let payload = v["payload"].to_string();
            let weight = v["weight"].as_f64().unwrap_or(1.0).clamp(0.1, 1.0);
            Some(ProposedWorldArchetypePrimitive { kind, payload, weight })
        }).collect(),
        Err(e) => {
            warn!("[parse_primitive_seed_response] failed to parse primitives JSON: {}", e);
            vec![]
        }
    };

    (before, proposed)
}

/// Parse the `<corroboration>[...]</corroboration>` block from a scoring response.
/// Returns (card_title, CorroborationResult) pairs, indexed by claim_index into `claims`.
fn parse_corroboration_response(
    raw: &str,
    claims: &[(String, String)],
    primitives: &[WorldArchetypePrimitive],
    world_id: &str,
) -> Vec<(String, CorroborationResult)> {
    let now = chrono::Utc::now().to_rfc3339();
    let json_str = match (raw.find("<corroboration>"), raw.find("</corroboration>")) {
        (Some(start), Some(end)) => raw[start + "<corroboration>".len()..end].trim().to_string(),
        _ => {
            warn!("[parse_corroboration_response] no <corroboration> block found");
            return uncertain_fallback(claims, world_id, &now);
        }
    };

    let arr: Vec<serde_json::Value> = match serde_json::from_str(&json_str) {
        Ok(v) => v,
        Err(e) => {
            warn!("[parse_corroboration_response] JSON parse error: {}", e);
            return uncertain_fallback(claims, world_id, &now);
        }
    };

    let mut results = Vec::new();
    for item in &arr {
        let idx = item["claim_index"].as_u64().unwrap_or(0) as usize;
        if idx >= claims.len() { continue; }

        let verdict = item["verdict"].as_str().unwrap_or("uncertain").to_string();
        let drift_class = item["drift_class"].as_str().unwrap_or("none").to_string();
        let notes = item["notes"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_string());

        // Map violated primitive names → IDs
        let violated_names: Vec<String> = item["violated_primitive_names"]
            .as_array()
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();

        let violated_primitive_ids: Vec<String> = violated_names.iter().filter_map(|name| {
            primitives.iter().find(|p| {
                let payload: serde_json::Value = serde_json::from_str(&p.payload).unwrap_or(serde_json::Value::Null);
                payload["name"].as_str().map(|n| n == name.as_str()).unwrap_or(false)
                    || payload["shared_primitive"].as_str().map(|n| n == name.as_str()).unwrap_or(false)
            }).map(|p| p.id.clone())
        }).collect();

        let (claim_title, claim_content) = &claims[idx];
        results.push((
            claim_title.clone(),
            CorroborationResult {
                verdict,
                claim: format!("{}: {}", claim_title, claim_content.chars().take(200).collect::<String>()),
                drift_class,
                notes,
                violated_primitive_ids,
                scope_id: world_id.to_string(),
                freshness_stamp: now.clone(),
            },
        ));
    }

    // Fill in any claims that weren't in the response
    let covered: std::collections::HashSet<usize> = arr.iter()
        .filter_map(|item| item["claim_index"].as_u64().map(|i| i as usize))
        .collect();
    for (i, (title, content)) in claims.iter().enumerate() {
        if !covered.contains(&i) {
            results.push((
                title.clone(),
                CorroborationResult {
                    verdict: "uncertain".to_string(),
                    claim: format!("{}: {}", title, content.chars().take(200).collect::<String>()),
                    drift_class: "none".to_string(),
                    notes: Some("Corroboration response did not cover this claim.".to_string()),
                    violated_primitive_ids: vec![],
                    scope_id: world_id.to_string(),
                    freshness_stamp: now.clone(),
                },
            ));
        }
    }

    results
}

fn uncertain_fallback(claims: &[(String, String)], world_id: &str, now: &str) -> Vec<(String, CorroborationResult)> {
    claims.iter().map(|(title, content)| (
        title.clone(),
        CorroborationResult {
            verdict: "uncertain".to_string(),
            claim: format!("{}: {}", title, content.chars().take(200).collect::<String>()),
            drift_class: "none".to_string(),
            notes: Some("Corroboration response could not be parsed.".to_string()),
            violated_primitive_ids: vec![],
            scope_id: world_id.to_string(),
            freshness_stamp: now.to_string(),
        },
    )).collect()
}

// ---------------------------------------------------------------------------
// Tests — fixture-based, no LLM calls
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use crate::db::{self as db, WORLD_SCHEMA};

    fn in_memory_world() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        conn.execute_batch(WORLD_SCHEMA).unwrap();
        conn
    }

    fn dead_god_fixture_primitives() -> Vec<WorldArchetypePrimitive> {
        // Minimal Dead-God-shaped fixture: 2 thematic + 1 isomorphic-link primitive
        vec![
            WorldArchetypePrimitive {
                id: "p1".to_string(),
                kind: "theme".to_string(),
                payload: r#"{"name":"divine absence","description":"The dead god's absence is a presence — silence shapes action as much as voice ever did."}"#.to_string(),
                weight: 1.0,
                created_at: "2026-04-30T00:00:00Z".to_string(),
            },
            WorldArchetypePrimitive {
                id: "p2".to_string(),
                kind: "theme".to_string(),
                payload: r#"{"name":"grief as inheritance","description":"The world's factions each claim the god's legacy differently; grief is political and generational."}"#.to_string(),
                weight: 0.9,
                created_at: "2026-04-30T00:00:00Z".to_string(),
            },
            WorldArchetypePrimitive {
                id: "p3".to_string(),
                kind: "isomorphic_link".to_string(),
                payload: r#"{"domains":["seasons","divine breath"],"shared_primitive":"rhythmic process as expression of internal state","manifestation_examples":["Winter = the god's last exhale","Spring = nothing; no renewal; the cycle broke"]}"#.to_string(),
                weight: 0.8,
                created_at: "2026-04-30T00:00:00Z".to_string(),
            },
        ]
    }

    // --- DB round-trip tests ---

    #[test]
    fn world_archetype_primitives_table_exists_after_schema_init() {
        let conn = in_memory_world();
        // Verify we can insert + list without errors
        let p = WorldArchetypePrimitive {
            id: "test-p1".to_string(),
            kind: "theme".to_string(),
            payload: r#"{"name":"test","description":"testing"}"#.to_string(),
            weight: 1.0,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        db::insert_world_archetype_primitive(&conn, &p).unwrap();
        let list = db::list_world_archetype_primitives(&conn).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "test-p1");
        assert_eq!(list[0].kind, "theme");
    }

    #[test]
    fn migration_forward_and_back_on_nonempty_db() {
        // "Forward": fresh schema includes world_archetype_primitives (CREATE TABLE IF NOT EXISTS is idempotent)
        let conn = in_memory_world();
        // Insert some world cards to simulate a non-empty database
        let card = crate::models::WorldCard {
            id: "card1".to_string(),
            card_type: "faction".to_string(),
            title: "The Church of the Wound".to_string(),
            content: "They worship the scar where the god died.".to_string(),
            content_known: None, content_learned: None, content_secret: None,
            learned_visible: false, axis_layer: Some("here".to_string()),
            seed_resonance: None, seed_resonance_note: None,
            source: "manual".to_string(), status: "accepted".to_string(),
            graph_x: None, graph_y: None, metadata_json: None,
            is_anchor: false,
            created_at: "2026-01-01".to_string(), updated_at: "2026-01-01".to_string(),
        };
        db::insert_world_card(&conn, &card).unwrap();

        // Apply schema again (idempotent) — simulates re-opening an existing DB
        conn.execute_batch(WORLD_SCHEMA).unwrap();

        // Cards still intact
        let cards = db::list_world_cards(&conn).unwrap();
        assert_eq!(cards.len(), 1);

        // Insert a primitive
        let p = WorldArchetypePrimitive {
            id: "p1".to_string(), kind: "theme".to_string(),
            payload: r#"{"name":"grief","description":"..."}"#.to_string(),
            weight: 1.0, created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        db::insert_world_archetype_primitive(&conn, &p).unwrap();

        // "Backward": drop world_archetype_primitives (simulate rollback)
        conn.execute_batch("DROP TABLE IF EXISTS world_archetype_primitives;").unwrap();
        // World cards still intact after backward migration
        let cards_after = db::list_world_cards(&conn).unwrap();
        assert_eq!(cards_after.len(), 1);
    }

    #[test]
    fn primitive_kind_constraint_enforced() {
        let conn = in_memory_world();
        let bad = WorldArchetypePrimitive {
            id: "bad".to_string(),
            kind: "invalid_kind".to_string(),  // violates CHECK constraint
            payload: "{}".to_string(),
            weight: 1.0,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        assert!(db::insert_world_archetype_primitive(&conn, &bad).is_err());
    }

    #[test]
    fn update_world_archetype_primitive_changes_payload_and_weight() {
        let conn = in_memory_world();
        let p = WorldArchetypePrimitive {
            id: "p-update".to_string(),
            kind: "theme".to_string(),
            payload: r#"{"name":"old","description":"old desc"}"#.to_string(),
            weight: 0.5,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        db::insert_world_archetype_primitive(&conn, &p).unwrap();
        let new_payload = r#"{"name":"new","description":"new desc"}"#;
        db::update_world_archetype_primitive(&conn, "p-update", new_payload, 0.9).unwrap();
        let updated = db::get_world_archetype_primitive(&conn, "p-update").unwrap().unwrap();
        assert_eq!(updated.payload, new_payload);
        assert!((updated.weight - 0.9).abs() < 1e-9);
    }

    #[test]
    fn delete_world_archetype_primitive_removes_row() {
        let conn = in_memory_world();
        let p = WorldArchetypePrimitive {
            id: "p-del".to_string(), kind: "isomorphic_link".to_string(),
            payload: r#"{"domains":["A","B"],"shared_primitive":"x","manifestation_examples":[]}"#.to_string(),
            weight: 0.7, created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        db::insert_world_archetype_primitive(&conn, &p).unwrap();
        assert!(db::get_world_archetype_primitive(&conn, "p-del").unwrap().is_some());
        db::delete_world_archetype_primitive(&conn, "p-del").unwrap();
        assert!(db::get_world_archetype_primitive(&conn, "p-del").unwrap().is_none());
    }

    // --- Adapter logic tests (no LLM) ---

    #[test]
    fn format_primitives_for_prompt_includes_theme_name() {
        let primitives = dead_god_fixture_primitives();
        let text = format_primitives_for_prompt(&primitives);
        assert!(text.contains("divine absence"), "theme name should appear in prompt text");
        assert!(text.contains("isomorphic_link"), "isomorphic_link kind should appear");
        assert!(text.contains("rhythmic process"), "shared_primitive should appear");
    }

    #[test]
    fn parse_primitive_seed_response_extracts_primitives() {
        let raw = r#"Let me help you surface the world's themes.

<primitives>[
  {"kind":"theme","weight":0.9,"payload":{"name":"divine silence","description":"The god's death left only silence."}},
  {"kind":"isomorphic_link","weight":0.8,"payload":{"domains":["seasons","grief"],"shared_primitive":"cyclical loss","manifestation_examples":["autumn as mourning"]}}
]</primitives>

What else comes to mind?"#;

        let (text, proposed) = parse_primitive_seed_response(raw);
        assert_eq!(proposed.len(), 2);
        assert_eq!(proposed[0].kind, "theme");
        assert_eq!(proposed[1].kind, "isomorphic_link");
        assert!(!text.contains("<primitives>"), "primitives block should be stripped from text");
    }

    #[test]
    fn parse_primitive_seed_response_no_block_returns_empty() {
        let raw = "I need more from you before I can propose primitives. What is the world's central tension?";
        let (text, proposed) = parse_primitive_seed_response(raw);
        assert!(proposed.is_empty());
        assert_eq!(text, raw.trim());
    }

    #[test]
    fn parse_corroboration_response_flagged_maps_violated_primitive() {
        let primitives = dead_god_fixture_primitives();
        let claims = vec![
            ("The Joyful Renewal Festival".to_string(), "Every spring the city celebrates renewal and hope.".to_string()),
        ];
        let world_id = "world-dead-god";

        // Simulate LLM output that flags a clash with "divine absence"
        let raw = r#"<corroboration>[
  {
    "claim_index": 0,
    "verdict": "flagged",
    "drift_class": "isomorphic",
    "violated_primitive_names": ["rhythmic process as expression of internal state"],
    "notes": "Spring renewal contradicts the isomorphic link: in this world, spring = the broken cycle, not renewal."
  }
]</corroboration>"#;

        let results = parse_corroboration_response(raw, &claims, &primitives, world_id);
        assert_eq!(results.len(), 1);
        let (title, result) = &results[0];
        assert_eq!(title, "The Joyful Renewal Festival");
        assert_eq!(result.verdict, "flagged");
        assert_eq!(result.drift_class, "isomorphic");
        assert!(!result.violated_primitive_ids.is_empty(), "should resolve primitive ID p3");
        assert_eq!(result.violated_primitive_ids[0], "p3");
    }

    #[test]
    fn parse_corroboration_response_clean_returns_no_violations() {
        let primitives = dead_god_fixture_primitives();
        let claims = vec![
            ("The Wound Keepers".to_string(), "A faction that guards the crater where the god fell, refusing to let anyone profit from the sacred scar.".to_string()),
        ];
        let raw = r#"<corroboration>[
  {
    "claim_index": 0,
    "verdict": "clean",
    "drift_class": "none",
    "violated_primitive_names": [],
    "notes": null
  }
]</corroboration>"#;

        let results = parse_corroboration_response(raw, &claims, &primitives, "world-dead-god");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].1.verdict, "clean");
        assert!(results[0].1.violated_primitive_ids.is_empty());
    }

    #[test]
    fn parse_corroboration_response_missing_claim_index_fills_uncertain() {
        let primitives = dead_god_fixture_primitives();
        let claims = vec![
            ("Card A".to_string(), "content A".to_string()),
            ("Card B".to_string(), "content B".to_string()),
        ];
        // Response only covers claim_index 0, not 1
        let raw = r#"<corroboration>[
  {"claim_index":0,"verdict":"clean","drift_class":"none","violated_primitive_names":[],"notes":null}
]</corroboration>"#;

        let results = parse_corroboration_response(raw, &claims, &primitives, "world-x");
        // Should have both claims — Card B filled in as uncertain
        let titles: Vec<&str> = results.iter().map(|(t, _)| t.as_str()).collect();
        assert!(titles.contains(&"Card B"), "missing claim should be filled in as uncertain");
        let card_b = results.iter().find(|(t, _)| t == "Card B").unwrap();
        assert_eq!(card_b.1.verdict, "uncertain");
    }
}
