use crate::db::{self, DbState};
use crate::llm::{anthropic, prompts, LlmConfig, LlmState};
use crate::models::{CharacterExchange, CharacterExploreResponse, PlayerCharacter, ProposedCharacter, ProposedEdge, WorldCard, WorldEdge};
use log::info;

// --- Character management commands ---

/// Helper: read the current campaign_id under lock, or error if no campaign is open.
fn current_campaign_id(db_state: &tauri::State<'_, DbState>) -> Result<String, String> {
    db_state.campaign_id.lock().map_err(|e| e.to_string())?
        .clone()
        .ok_or_else(|| "No campaign is open".to_string())
}

#[tauri::command]
pub fn create_character(
    player_name: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<PlayerCharacter, String> {
    if player_name.trim().is_empty() {
        return Err("Player name is required".into());
    }
    let campaign_id = current_campaign_id(&db_state)?;
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let now = chrono::Utc::now().to_rfc3339();
    let pc = PlayerCharacter {
        id: uuid::Uuid::new_v4().to_string(),
        campaign_id,
        card_id: None,
        player_name: player_name.trim().to_string(),
        concept: None,
        status: "draft".to_string(),
        metadata_json: None,
        created_at: now.clone(),
        updated_at: now,
    };
    db::insert_player_character(conn, &pc)?;
    info!("[create_character] player_name={:?} id={}", pc.player_name, pc.id);
    Ok(pc)
}

#[tauri::command]
pub fn list_characters(
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<PlayerCharacter>, String> {
    let campaign_id = current_campaign_id(&db_state)?;
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_player_characters(conn, &campaign_id)
}

#[tauri::command]
pub fn get_character(
    id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Option<PlayerCharacter>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::get_player_character(conn, &id)
}

#[tauri::command]
pub fn list_character_exchanges(
    character_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<CharacterExchange>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_character_exchanges(conn, &character_id)
}

/// GM approves a submitted character — sets status to "approved".
#[tauri::command]
pub fn approve_character(
    id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<PlayerCharacter, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let pc = db::get_player_character(conn, &id)?.ok_or("Character not found")?;
    if pc.status != "pending_review" {
        return Err(format!("Character status is '{}', expected 'pending_review'", pc.status));
    }
    db::update_player_character_status(conn, &id, "approved")
}

/// GM rejects a submitted character — sets status back to "draft" so the player can continue.
#[tauri::command]
pub fn reject_character(
    id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<PlayerCharacter, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let pc = db::get_player_character(conn, &id)?.ok_or("Character not found")?;
    if pc.status != "pending_review" {
        return Err(format!("Character status is '{}', expected 'pending_review'", pc.status));
    }
    db::update_player_character_status(conn, &id, "draft")
}

/// Player submits their character for GM review.
/// Creates a world_card of type "character" from the conversation-extracted data.
#[tauri::command]
pub fn submit_character(
    id: String,
    title: String,
    content: String,
    concept: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<PlayerCharacter, String> {
    if title.trim().is_empty() {
        return Err("Character title is required".into());
    }
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let pc = db::get_player_character(conn, &id)?.ok_or("Character not found")?;
    if pc.status != "draft" {
        return Err(format!("Character status is '{}', expected 'draft'", pc.status));
    }

    // Create the world card for this character
    let now = chrono::Utc::now().to_rfc3339();
    let card = WorldCard {
        id: uuid::Uuid::new_v4().to_string(),
        card_type: "character".to_string(),
        title: title.trim().to_string(),
        content: content.trim().to_string(),
        content_known: None,
        content_learned: None,
        content_secret: None,
        learned_visible: false,
        axis_layer: Some("here".to_string()),
        seed_resonance: None,
        seed_resonance_note: None,
        source: "character_creation".to_string(),
        status: "accepted".to_string(),
        graph_x: None,
        graph_y: None,
        metadata_json: None,
        is_anchor: false,
        created_at: now.clone(),
        updated_at: now,
    };
    db::insert_world_card(conn, &card)?;

    let updated = db::link_player_character_card(conn, &id, &card.id, concept.trim())?;
    info!("[submit_character] id={} card_id={}", id, card.id);
    Ok(updated)
}

// --- Core conversational command ---

/// Conversational character creation — one exchange at a time.
///
/// Flow:
/// 1. Load player-visible world cards to build world context
/// 2. Load prior exchanges for this character (conversation history)
/// 3. Build character creation system prompt
/// 4. Call Anthropic API
/// 5. Parse <character> block if present — update character concept
/// 6. Store exchange
#[tauri::command]
pub async fn character_explore(
    character_id: String,
    phase: String,
    player_text: String,
    model_override: Option<String>,
    db_state: tauri::State<'_, DbState>,
    llm_state: tauri::State<'_, LlmState>,
) -> Result<CharacterExploreResponse, String> {
    validate_character_phase(&phase)?;

    info!("[character_explore] character_id={} phase={}", character_id, phase);

    // --- Load world state and character state ---
    let (player_cards, edges, prior_exchanges, exchange_number, skeleton, st_persona) = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;

        let pc = db::get_player_character(conn, &character_id)?
            .ok_or("Character not found")?;
        if pc.status != "draft" {
            return Err(format!("Character is not in draft status (current: {})", pc.status));
        }

        let player_cards = db::list_player_world_cards(conn)?;
        let edges = db::list_world_edges(conn)?;
        let prior_exchanges = db::list_character_exchanges(conn, &character_id)?;
        let exchange_number = db::count_character_exchanges_in_phase(conn, &character_id, &phase)? + 1;

        // Extract the behavioral record from character metadata for archetypal grounding.
        let skeleton: Option<String> = pc.metadata_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<crate::commands::creation::CharacterMetadata>(s).ok())
            .filter(|m| m.record.answered_count > 0)
            .map(|m| m.record.skeleton_description(3));

        // Intent 4: when this draft is an ST-import wrapper, assemble the
        // whitelisted persona sheet for the system prompt (data-plane; the
        // builder never reads the quarantined prompt fields, design §6).
        let st_persona: Option<String> = pc
            .card_id
            .as_deref()
            .and_then(|cid| db::get_world_card(conn, cid).ok().flatten())
            .and_then(|c| {
                let meta = c.metadata_json.clone().unwrap_or_default();
                crate::stcard::st_persona_block(&c.content, &meta)
            });

        (player_cards, edges, prior_exchanges, exchange_number, skeleton, st_persona)
    };

    // Read game_system from state
    let game_system = {
        let gs = db_state.game_system.lock().map_err(|e| e.to_string())?;
        gs.clone()
    };

    // --- Build world context for system prompt ---
    let world_context = build_world_context(&player_cards, &edges);
    let system_prompt = prompts::build_character_system_prompt(
        &world_context,
        &phase,
        exchange_number,
        game_system.as_deref(),
        skeleton.as_deref(),
        st_persona.as_deref(),
    );

    // --- LLM Phase ---
    let config: LlmConfig = {
        let guard = llm_state.config.lock().map_err(|e| e.to_string())?;
        let mut cfg = guard
            .as_ref()
            .ok_or(crate::llm::NOT_CONFIGURED)?
            .clone();
        if let Some(ref model) = model_override {
            cfg.model = model.clone();
        }
        cfg
    };

    // Build conversation history from prior character exchanges
    let mut messages: Vec<anthropic::ApiMessage> = Vec::new();
    for ex in &prior_exchanges {
        messages.push(anthropic::ApiMessage {
            role: "user".to_string(),
            content: ex.player_text.clone(),
        });
        messages.push(anthropic::ApiMessage {
            role: "assistant".to_string(),
            content: ex.llm_response.clone(),
        });
    }
    messages.push(anthropic::ApiMessage {
        role: "user".to_string(),
        content: player_text.clone(),
    });

    info!("[character_explore] LLM call (model={}, {} messages)", config.model, messages.len());
    let done = crate::llm::call_full(&llm_state.client, &config, &system_prompt, messages).await?;
    // The model the server says served it, not the one asked for (D-126).
    let served = done.voice.served_model.clone().unwrap_or_else(|| done.voice.requested_model.clone());
    let raw_response = done.text;
    info!("[character_explore] response: {} chars", raw_response.len());

    // --- Parse <character> block if present ---
    let (llm_text, proposed_character) = parse_character_response(&raw_response);

    // --- Store exchange and update character ---
    let now = chrono::Utc::now().to_rfc3339();
    let total_exchanges = prior_exchanges.len() as i32 + 1;

    let exchange = CharacterExchange {
        id: uuid::Uuid::new_v4().to_string(),
        character_id: character_id.clone(),
        phase: phase.clone(),
        turn: total_exchanges,
        player_text,
        llm_response: raw_response,
        model_used: Some(served.clone()),
        created_at: now,
    };

    let updated_pc = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;
        db::insert_character_exchange(conn, &exchange)?;

        // Update concept if the LLM extracted one
        if let Some(concept) = proposed_character.as_ref().and_then(|p| p.concept.as_deref()) {
            conn.execute(
                "UPDATE player_characters SET concept = ?1, updated_at = datetime('now') WHERE id = ?2",
                rusqlite::params![concept, character_id],
            ).map_err(|e| format!("Failed to update character concept: {}", e))?;
        }

        db::get_player_character(conn, &character_id)?
            .ok_or("Character not found after exchange")?
    };

    Ok(CharacterExploreResponse {
        llm_text,
        phase,
        exchange_number: total_exchanges,
        character: updated_pc,
        proposed_character,
    })
}

// --- Helpers ---

fn validate_character_phase(phase: &str) -> Result<(), String> {
    match phase {
        "concept" | "background" | "connections" | "finalization" => Ok(()),
        _ => Err(format!("Invalid character creation phase: '{}'", phase)),
    }
}

/// Build a concise world context string from player-visible cards and their edges.
pub fn build_world_context(cards: &[WorldCard], edges: &[WorldEdge]) -> String {
    if cards.is_empty() {
        return "The world is still being built. Ask the GM about the setting.".to_string();
    }

    let mut parts: Vec<String> = Vec::new();

    // Seed card first
    if let Some(seed) = cards.iter().find(|c| c.card_type == "seed") {
        parts.push(format!("**World seed**: {}", seed.content));
        parts.push(String::new());
    }

    // Group remaining cards by type
    let non_seed: Vec<&WorldCard> = cards.iter().filter(|c| c.card_type != "seed").collect();
    for card in &non_seed {
        let mut entry = format!("**{}** ({}): {}", card.title, card.card_type, card.content);
        // Append learned layer if visible
        if card.learned_visible {
            if let Some(ref learned) = card.content_learned {
                if !learned.is_empty() {
                    entry.push_str(&format!(" — {}", learned));
                }
            }
        }
        // Append edges from this card
        let card_edges: Vec<&WorldEdge> = edges.iter()
            .filter(|e| e.source_id == card.id || (e.bidirectional && e.target_id == card.id))
            .collect();
        if !card_edges.is_empty() {
            let targets: Vec<String> = card_edges.iter().filter_map(|e| {
                let other_id = if e.source_id == card.id { &e.target_id } else { &e.source_id };
                let other: &WorldCard = non_seed.iter().find(|c| c.id == *other_id).copied()
                    .or_else(|| cards.iter().find(|c| c.id == *other_id))?;
                let label = e.label.as_deref().unwrap_or(&e.edge_type);
                Some(format!("{} → {}", label, other.title))
            }).collect();
            if !targets.is_empty() {
                entry.push_str(&format!(" [{}]", targets.join("; ")));
            }
        }
        parts.push(entry);
    }

    parts.join("\n")
}

/// Extract the conversational text and optional proposed-character payload from an LLM response.
/// The LLM may include a `<character>...</character>` JSON block.
pub(crate) fn parse_character_response(raw: &str) -> (String, Option<ProposedCharacter>) {
    if let Some(start) = raw.find("<character>") {
        if let Some(end) = raw.find("</character>") {
            let before = raw[..start].trim();
            let after = raw[end + "</character>".len()..].trim();
            let json_str = raw[start + "<character>".len()..end].trim();

            let proposed: Option<ProposedCharacter> = serde_json::from_str::<serde_json::Value>(json_str)
                .ok()
                .and_then(|v| {
                    let obj = v.as_object()?;
                    let title = obj.get("title").and_then(|s| s.as_str()).map(|s| s.to_string())?;
                    let content = obj.get("content").and_then(|s| s.as_str()).map(|s| s.to_string())?;
                    let concept = obj.get("concept").and_then(|s| s.as_str()).map(|s| s.to_string());
                    let connects_to: Vec<ProposedEdge> = obj.get("connects_to")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter().filter_map(|item| {
                                serde_json::from_value::<ProposedEdge>(item.clone()).ok()
                            }).collect()
                        })
                        .unwrap_or_default();
                    Some(ProposedCharacter { title, content, concept, connects_to })
                });

            let llm_text = if after.is_empty() {
                before.to_string()
            } else {
                format!("{}\n\n{}", before, after)
            };

            return (llm_text, proposed);
        }
    }
    (raw.trim().to_string(), None)
}
