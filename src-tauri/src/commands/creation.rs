//! Seed QA (Phase 5): scenario generation, answer submission, skeleton reveal, backstory synthesis.

use crate::cpu::primitives_scoring::BehavioralRecord;
use crate::db::{self, DbState};
use crate::llm::{anthropic, parse, prompts, LlmConfig, LlmState};
use crate::models::{
    CreationAnswer, CreationScenario, PlayerCharacter, ScenarioOption, ScenarioWithOptions,
    SkeletonReveal,
};
use log::info;
use serde::{Deserialize, Serialize};

/// Number of scenarios the player will answer before the reveal screen.
/// Lives as a constant for now — could become a campaign setting later.
const TARGET_SCENARIO_COUNT: i32 = 8;

// --- Metadata shape stored on player_characters.metadata_json ---

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct CharacterMetadata {
    #[serde(default)]
    pub record: BehavioralRecord,
    #[serde(default)]
    pub qa_completed_at: Option<String>,
    /// Composted notes produced at/after submit; replaces raw conversation on the GM review page.
    #[serde(default)]
    pub gm_notes: Vec<crate::llm::parse::GmNote>,
    /// Player-controlled privacy flag. When false (default) the GM cannot see the raw
    /// creation conversation — only the composted notes.
    #[serde(default)]
    pub conversation_shared_with_gm: bool,
}

fn load_metadata(pc: &PlayerCharacter) -> CharacterMetadata {
    pc.metadata_json
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default()
}

fn save_metadata(
    conn: &rusqlite::Connection,
    character_id: &str,
    meta: &CharacterMetadata,
) -> Result<(), String> {
    let json = serde_json::to_string(meta)
        .map_err(|e| format!("Failed to serialize character metadata: {}", e))?;
    conn.execute(
        "UPDATE player_characters SET metadata_json = ?1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![json, character_id],
    )
    .map_err(|e| format!("Failed to save character metadata: {}", e))?;
    Ok(())
}

// --- generate_next_scenario ---

#[tauri::command]
pub async fn generate_next_scenario(
    character_id: String,
    model_override: Option<String>,
    db_state: tauri::State<'_, DbState>,
    llm_state: tauri::State<'_, LlmState>,
) -> Result<ScenarioWithOptions, String> {
    // --- Load campaign seed from index.db (campaign-scoped focal pitch) ---
    let (campaign_id, campaign_seed_text) = {
        let cid = db_state.campaign_id.lock().map_err(|e| e.to_string())?
            .clone()
            .ok_or("No campaign is open")?;
        let index = db_state.index_db.lock().map_err(|e| e.to_string())?;
        let campaign = db::get_campaign(&index, &cid)?
            .ok_or_else(|| format!("Campaign {} not found", cid))?;
        (cid, campaign.campaign_seed)
    };

    // --- Load world-scoped inputs under a single world.db lock, then release before LLM call ---
    let (world_seed_text, plot_seed_cards, prior_prompts, turn, affinity_summary) = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;

        let pc = db::get_player_character(conn, &character_id)?
            .ok_or("Character not found")?;
        if pc.status != "draft" {
            return Err(format!("Character is not in draft status (current: {})", pc.status));
        }

        let meta = load_metadata(&pc);
        if meta.qa_completed_at.is_some() {
            return Err("Seed QA is already complete for this character".into());
        }

        let seed = db::get_seed(conn)?;
        let world_seed_text = seed.map(|s| s.center_text);

        let plot_seed_cards = db::list_campaign_plot_seed_cards(conn, &campaign_id)?;
        let prior = db::list_creation_scenarios(conn, &character_id)?;
        let prior_prompts: Vec<String> = prior.iter().map(|s| s.prompt.clone()).collect();
        let turn = prior.len() as i32 + 1;
        if turn > TARGET_SCENARIO_COUNT {
            return Err(format!(
                "All {} scenarios have already been generated",
                TARGET_SCENARIO_COUNT
            ));
        }

        let affinity_summary = meta.record.affinity_summary();

        (world_seed_text, plot_seed_cards, prior_prompts, turn, affinity_summary)
    };

    // --- Build system prompt, call LLM ---
    let system_prompt = prompts::build_scenario_prompt(
        world_seed_text.as_deref(),
        campaign_seed_text.as_deref(),
        &plot_seed_cards,
        &prior_prompts,
        &affinity_summary,
        turn,
        TARGET_SCENARIO_COUNT,
    );

    let config: LlmConfig = {
        let guard = llm_state.config.lock().map_err(|e| e.to_string())?;
        let mut cfg = guard
            .as_ref()
            .ok_or(crate::llm::NOT_CONFIGURED)?
            .clone();
        if let Some(ref m) = model_override {
            cfg.model = m.clone();
        }
        cfg
    };

    let user_msg = vec![anthropic::ApiMessage {
        role: "user".to_string(),
        content: format!("Generate scenario {} of {}.", turn, TARGET_SCENARIO_COUNT),
    }];

    info!("[generate_next_scenario] character={} turn={} plot_seeds={} model={}",
        character_id, turn, plot_seed_cards.len(), config.model);

    let done = crate::llm::call_full(&llm_state.client, &config, &system_prompt, user_msg).await?;
    // The model the server says served it, not the one asked for (D-126).
    let served = done.voice.served_model.clone().unwrap_or_else(|| done.voice.requested_model.clone());
    let raw = done.text;

    let payload = parse::parse_scenario_response(&raw)
        .ok_or_else(|| format!("LLM response did not contain a valid <scenario> block. Raw: {}", &raw[..raw.len().min(400)]))?;

    if payload.options.len() < 2 {
        return Err("Scenario must have at least 2 options".into());
    }

    // --- Persist scenario row ---
    let options: Vec<ScenarioOption> = payload
        .options
        .into_iter()
        .map(|o| ScenarioOption { text: o.text, weights: o.weights })
        .collect();
    let options_json = serde_json::to_string(&options)
        .map_err(|e| format!("Failed to serialize options: {}", e))?;

    // Resolve plot_seed_card_id by matching title
    let plot_seed_card_id = payload.plot_seed_title.as_ref().and_then(|title| {
        plot_seed_cards
            .iter()
            .find(|c| c.title.eq_ignore_ascii_case(title))
            .map(|c| c.id.clone())
    });
    let plot_seed_title = plot_seed_card_id.as_ref().and_then(|id| {
        plot_seed_cards.iter().find(|c| &c.id == id).map(|c| c.title.clone())
    });

    let scenario = CreationScenario {
        id: uuid::Uuid::new_v4().to_string(),
        character_id: character_id.clone(),
        plot_seed_card_id,
        turn,
        prompt: payload.prompt,
        options_json,
        model_used: Some(served.clone()),
        created_at: chrono::Utc::now().to_rfc3339(),
    };

    {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;
        db::insert_creation_scenario(conn, &scenario)?;
    }

    Ok(ScenarioWithOptions { scenario, options, plot_seed_title })
}

// --- submit_scenario_answer ---

/// Enum-like input from the frontend. One of `choice_index` or `free_text` must be provided.
#[derive(Debug, Deserialize)]
pub struct AnswerInput {
    pub choice_index: Option<i32>,
    pub free_text: Option<String>,
}

#[tauri::command]
pub async fn submit_scenario_answer(
    scenario_id: String,
    input: AnswerInput,
    db_state: tauri::State<'_, DbState>,
    llm_state: tauri::State<'_, LlmState>,
) -> Result<BehavioralRecord, String> {
    // --- Load scenario + character state ---
    let (scenario, mut meta, character_id, options) = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;

        let scenario = db::get_creation_scenario(conn, &scenario_id)?
            .ok_or("Scenario not found")?;

        let already = db::count_answers_for_scenario(conn, &scenario_id)?;
        if already > 0 {
            return Err("This scenario has already been answered".into());
        }

        let pc = db::get_player_character(conn, &scenario.character_id)?
            .ok_or("Character not found")?;
        if pc.status != "draft" {
            return Err(format!("Character is not in draft status (current: {})", pc.status));
        }

        let options: Vec<ScenarioOption> = serde_json::from_str(&scenario.options_json)
            .map_err(|e| format!("Corrupt scenario options JSON: {}", e))?;

        let meta = load_metadata(&pc);
        (scenario, meta, pc.id.clone(), options)
    };

    // --- Resolve deltas from preset choice or LLM inference on free text ---
    let (deltas, choice_index, free_text) = match (input.choice_index, input.free_text.as_ref()) {
        (Some(idx), _) => {
            let i = idx as usize;
            let opt = options.get(i).ok_or_else(|| format!("choice_index {} out of range", idx))?;
            (opt.weights.clone(), Some(idx), None)
        }
        (None, Some(text)) if !text.trim().is_empty() => {
            // LLM-infer weights
            let config: LlmConfig = {
                let guard = llm_state.config.lock().map_err(|e| e.to_string())?;
                guard.as_ref()
                    .ok_or(crate::llm::NOT_CONFIGURED)?
                    .clone()
            };
            let system = prompts::build_free_text_weights_prompt(&scenario.prompt, text);
            let msg = vec![anthropic::ApiMessage {
                role: "user".to_string(),
                content: format!("Player's response: {}", text),
            }];
            info!("[submit_scenario_answer] inferring weights for free text (chars={})", text.len());
            let raw = crate::llm::call(&llm_state.client, &config, &system, msg).await?;
            let weights = parse::parse_weights_response(&raw)
                .ok_or_else(|| format!("LLM did not emit a valid <weights> block. Raw: {}", &raw[..raw.len().min(400)]))?;
            (weights, None, Some(text.clone()))
        }
        _ => return Err("Must provide either choice_index or non-empty free_text".into()),
    };

    // --- Apply deltas, persist both the answer and the updated metadata ---
    meta.record.apply_deltas(&deltas);
    let resolved_json = serde_json::to_string(&deltas)
        .map_err(|e| format!("Failed to serialize deltas: {}", e))?;

    let answer = CreationAnswer {
        id: uuid::Uuid::new_v4().to_string(),
        character_id: character_id.clone(),
        scenario_id: scenario_id.clone(),
        choice_index,
        free_text,
        resolved_deltas_json: resolved_json,
        created_at: chrono::Utc::now().to_rfc3339(),
    };

    {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;
        db::insert_creation_answer(conn, &answer)?;
        save_metadata(conn, &character_id, &meta)?;
    }

    Ok(meta.record)
}

// --- read-only accessors ---

#[tauri::command]
pub fn get_behavioral_record(
    character_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<BehavioralRecord, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let pc = db::get_player_character(conn, &character_id)?
        .ok_or("Character not found")?;
    Ok(load_metadata(&pc).record)
}

#[tauri::command]
pub fn get_gm_notes(
    character_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<crate::llm::parse::GmNote>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let pc = db::get_player_character(conn, &character_id)?
        .ok_or("Character not found")?;
    Ok(load_metadata(&pc).gm_notes)
}

/// Player-owned privacy flag — controls whether the GM can see the raw conversation.
#[tauri::command]
pub fn set_conversation_shared(
    character_id: String,
    shared: bool,
    db_state: tauri::State<'_, DbState>,
) -> Result<PlayerCharacter, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let pc = db::get_player_character(conn, &character_id)?
        .ok_or("Character not found")?;
    let mut meta = load_metadata(&pc);
    meta.conversation_shared_with_gm = shared;
    save_metadata(conn, &character_id, &meta)?;
    db::get_player_character(conn, &character_id)?
        .ok_or_else(|| "Character disappeared after save".to_string())
}

#[tauri::command]
pub fn get_conversation_shared(
    character_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<bool, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let pc = db::get_player_character(conn, &character_id)?
        .ok_or("Character not found")?;
    Ok(load_metadata(&pc).conversation_shared_with_gm)
}

#[tauri::command]
pub fn list_creation_scenarios(
    character_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<CreationScenario>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_creation_scenarios(conn, &character_id)
}

#[tauri::command]
pub fn list_creation_answers(
    character_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<CreationAnswer>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_creation_answers(conn, &character_id)
}

// --- reveal + completion ---

#[tauri::command]
pub fn reveal_skeleton(
    character_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<SkeletonReveal, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let pc = db::get_player_character(conn, &character_id)?
        .ok_or("Character not found")?;
    let meta = load_metadata(&pc);
    let dominant: Vec<crate::primitives::Primitive> = meta
        .record
        .dominant_primitives(3)
        .into_iter()
        .cloned()
        .collect();
    let narrative = meta.record.skeleton_description(3);
    Ok(SkeletonReveal { dominant, narrative, answered_count: meta.record.answered_count })
}

#[tauri::command]
pub fn complete_seed_qa(
    character_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<PlayerCharacter, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let pc = db::get_player_character(conn, &character_id)?
        .ok_or("Character not found")?;
    if pc.status != "draft" {
        return Err(format!("Character is not in draft status (current: {})", pc.status));
    }
    let mut meta = load_metadata(&pc);
    if meta.qa_completed_at.is_some() {
        return Err("Seed QA is already marked complete".into());
    }
    if meta.record.answered_count < TARGET_SCENARIO_COUNT {
        return Err(format!(
            "Seed QA requires {} answered scenarios (have {})",
            TARGET_SCENARIO_COUNT, meta.record.answered_count
        ));
    }
    meta.qa_completed_at = Some(chrono::Utc::now().to_rfc3339());
    save_metadata(conn, &character_id, &meta)?;
    db::get_player_character(conn, &character_id)?
        .ok_or_else(|| "Character disappeared after metadata save".to_string())
}

// --- Backstory synthesis ---

/// Default model for backstory synthesis. Sonnet-tier since this is the one call where
/// prose quality is most visible to the player (and the GM).
const DEFAULT_BACKSTORY_MODEL: &str = "claude-sonnet-4-6";

#[tauri::command]
pub async fn synthesize_backstory(
    character_id: String,
    title: String,
    model_override: Option<String>,
    db_state: tauri::State<'_, DbState>,
    llm_state: tauri::State<'_, LlmState>,
) -> Result<String, String> {
    if title.trim().is_empty() {
        return Err("Character title is required for backstory synthesis".into());
    }

    let (world_context, skeleton, transcript) = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;

        let pc = db::get_player_character(conn, &character_id)?
            .ok_or("Character not found")?;
        if pc.status != "draft" {
            return Err(format!("Character is not in draft status (current: {})", pc.status));
        }

        let player_cards = db::list_player_world_cards(conn)?;
        let edges = db::list_world_edges(conn)?;
        let world_context = crate::commands::character::build_world_context(&player_cards, &edges);

        let meta = load_metadata(&pc);
        let skeleton = if meta.record.answered_count > 0 {
            meta.record.skeleton_description(3)
        } else {
            String::new()
        };

        let exchanges = db::list_character_exchanges(conn, &character_id)?;
        let transcript = format_transcript(&exchanges);

        (world_context, skeleton, transcript)
    };

    let config: LlmConfig = {
        let guard = llm_state.config.lock().map_err(|e| e.to_string())?;
        let mut cfg = guard
            .as_ref()
            .ok_or(crate::llm::NOT_CONFIGURED)?
            .clone();
        if let Some(m) = model_override {
            cfg.model = m;
        } else if cfg.provider == crate::llm::Provider::Anthropic {
            cfg.model = DEFAULT_BACKSTORY_MODEL.to_string();
        }
        cfg
    };

    let system = prompts::build_backstory_prompt(&world_context, &skeleton, &transcript, title.trim());
    let msg = vec![anthropic::ApiMessage {
        role: "user".to_string(),
        content: format!("Please write the backstory for {}.", title.trim()),
    }];

    info!("[synthesize_backstory] character={} title={:?} model={}", character_id, title, config.model);
    let raw = crate::llm::call(&llm_state.client, &config, &system, msg).await?;
    Ok(raw.trim().to_string())
}

fn format_transcript(exchanges: &[crate::models::CharacterExchange]) -> String {
    if exchanges.is_empty() {
        return String::new();
    }
    exchanges
        .iter()
        .map(|ex| format!("[{}] Player: {}\n[{}] Kyma: {}", ex.phase, ex.player_text, ex.phase, ex.llm_response))
        .collect::<Vec<_>>()
        .join("\n\n")
}

// --- GM notes composting (Phase 5) ---

/// Composts the private character-creation conversation into GM-relevant threads.
/// Persists the result under `metadata_json.gm_notes` on the character.
///
/// Re-runnable: callers may invoke after submit to backfill; each call overwrites the stored notes with fresh LLM output.
#[tauri::command]
pub async fn synthesize_gm_notes(
    character_id: String,
    model_override: Option<String>,
    db_state: tauri::State<'_, DbState>,
    llm_state: tauri::State<'_, LlmState>,
) -> Result<Vec<crate::llm::parse::GmNote>, String> {
    let (world_context, transcript, submitted_content, title) = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;

        let pc = db::get_player_character(conn, &character_id)?
            .ok_or("Character not found")?;

        let meta = load_metadata(&pc);
        if !meta.conversation_shared_with_gm {
            return Err("Player has not shared their creation conversation with the GM".into());
        }

        let player_cards = db::list_player_world_cards(conn)?;
        let edges = db::list_world_edges(conn)?;
        let world_context = crate::commands::character::build_world_context(&player_cards, &edges);

        let exchanges = db::list_character_exchanges(conn, &character_id)?;
        let transcript = format_transcript(&exchanges);

        // Pull the submitted backstory (if any) from the linked world card.
        let (submitted_content, title) = if let Some(ref card_id) = pc.card_id {
            let card = db::get_world_card(conn, card_id)?;
            let c = card.as_ref().map(|c| c.content.clone()).unwrap_or_default();
            let t = card.map(|c| c.title).unwrap_or_else(|| pc.player_name.clone());
            (c, t)
        } else {
            (String::new(), pc.concept.clone().unwrap_or_else(|| pc.player_name.clone()))
        };

        (world_context, transcript, submitted_content, title)
    };

    if transcript.is_empty() {
        return Ok(Vec::new());
    }

    let config: LlmConfig = {
        let guard = llm_state.config.lock().map_err(|e| e.to_string())?;
        let mut cfg = guard
            .as_ref()
            .ok_or(crate::llm::NOT_CONFIGURED)?
            .clone();
        if let Some(m) = model_override {
            cfg.model = m;
        }
        cfg
    };

    let system = prompts::build_gm_notes_prompt(&world_context, &transcript, &submitted_content, &title);
    let msg = vec![anthropic::ApiMessage {
        role: "user".to_string(),
        content: format!("Compost the creation conversation for {} into GM notes.", title),
    }];

    info!("[synthesize_gm_notes] character={} model={}", character_id, config.model);
    let raw = crate::llm::call(&llm_state.client, &config, &system, msg).await?;
    let notes = crate::llm::parse::parse_gm_notes_response(&raw);

    // Persist on the character so the GM can see them without re-running the LLM.
    {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;
        let pc = db::get_player_character(conn, &character_id)?
            .ok_or("Character not found")?;
        let mut meta = load_metadata(&pc);
        meta.gm_notes = notes.clone();
        save_metadata(conn, &character_id, &meta)?;
    }

    Ok(notes)
}
