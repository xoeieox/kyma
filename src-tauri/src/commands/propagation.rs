use crate::cpu::propagation::{self, PropagationPlan};
use crate::db::{self, DbState};
use crate::llm::{anthropic, parse, prompts, LlmState};
use crate::llm::parse::PropagationUpdate;
use log::{debug, info};

/// CPU-only: compute the propagation plan for a card change.
/// Returns the plan with affected cards, mutability, and edge paths.
#[tauri::command]
pub fn propagation_plan(
    card_id: String,
    field_changed: String,
    old_value: Option<String>,
    new_value: Option<String>,
    max_depth: Option<usize>,
    db_state: tauri::State<'_, DbState>,
) -> Result<PropagationPlan, String> {
    let depth = max_depth.unwrap_or(3);
    let propagation_id = uuid::Uuid::new_v4().to_string();

    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let cards = db::list_world_cards(conn)?;
    let edges = db::list_world_edges(conn)?;

    // Gather card IDs that are reachable, then batch-query their touches
    let card_ids: Vec<String> = cards.iter().map(|c| c.id.clone()).collect();
    let touches = db::list_card_touches_for_cards(conn, &card_ids)?;

    let plan = propagation::build_propagation_plan(
        &propagation_id,
        &card_id,
        &field_changed,
        old_value.as_deref(),
        new_value.as_deref(),
        &cards,
        &edges,
        &touches,
        depth,
    );

    info!(
        "[propagation_plan] trigger={} field={} affected_cards={}",
        card_id, field_changed, plan.affected_cards.len()
    );

    Ok(plan)
}

/// CPU + LLM: generate draft updates for a propagation plan.
/// Uses Sonnet model for precision.
#[tauri::command]
pub async fn propagation_draft(
    plan: PropagationPlan,
    llm_state: tauri::State<'_, LlmState>,
) -> Result<PropagationDraft, String> {
    if plan.affected_cards.is_empty() {
        return Ok(PropagationDraft {
            plan,
            llm_text: "No cards need updating — all downstream cards are either unreachable or fully constrained by session history.".to_string(),
            proposed_updates: Vec::new(),
        });
    }

    // Build the propagation prompt
    let system_prompt = prompts::build_propagation_prompt(&plan);

    // Get LLM config; optionally override model via env var (falls back to user's configured model)
    let config = {
        let guard = llm_state.config.lock().map_err(|e| e.to_string())?;
        let mut cfg = guard.clone().ok_or(crate::llm::NOT_CONFIGURED)?;
        if let Ok(model) = std::env::var("ANTHROPIC_PROPAGATION_MODEL") {
            cfg.model = model;
        }
        cfg.max_tokens = cfg.max_tokens.max(4096);
        cfg
    };

    debug!(
        "[propagation_draft] model={} affected_cards={} prompt_len={}",
        config.model, plan.affected_cards.len(), system_prompt.len()
    );

    // Single message: describe the change
    let messages = vec![anthropic::ApiMessage {
        role: "user".to_string(),
        content: format!(
            "Please propose coherence updates for the {} affected card(s) based on the change described in the system prompt.",
            plan.affected_cards.len()
        ),
    }];

    let raw_response = crate::llm::call(&llm_state.client, &config, &system_prompt, messages).await?;

    // Parse and validate
    let (llm_text, raw_updates) = parse::parse_propagation_response(&raw_response);
    let proposed_updates = parse::validate_propagation_updates(raw_updates, &plan);

    info!(
        "[propagation_draft] proposed_updates={} (validated from LLM response)",
        proposed_updates.len()
    );

    Ok(PropagationDraft {
        plan,
        llm_text,
        proposed_updates,
    })
}

/// Apply accepted propagation updates as an atomic batch (wrapped in a transaction).
#[tauri::command]
pub fn propagation_apply(
    propagation_id: String,
    accepted_updates: Vec<PropagationUpdate>,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<String>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    conn.execute_batch("BEGIN TRANSACTION")
        .map_err(|e| format!("Failed to begin transaction: {}", e))?;

    let result = (|| -> Result<Vec<String>, String> {
        let mut updated_card_ids = Vec::new();

        for update in &accepted_updates {
            let card = db::get_world_card(conn, &update.card_id)?
                .ok_or_else(|| format!("Card {} not found", update.card_id))?;

            let new_content = update.updates.get("content")
                .map(|s| s.as_str())
                .unwrap_or(&card.content);
            let new_known = update.updates.get("content_known")
                .map(|s| Some(s.as_str()))
                .unwrap_or(card.content_known.as_deref().map(Some).unwrap_or(None));
            let new_learned = update.updates.get("content_learned")
                .map(|s| Some(s.as_str()))
                .unwrap_or(card.content_learned.as_deref().map(Some).unwrap_or(None));
            let new_secret = update.updates.get("content_secret")
                .map(|s| Some(s.as_str()))
                .unwrap_or(card.content_secret.as_deref().map(Some).unwrap_or(None));

            db::update_world_card_with_changelog(
                conn,
                &update.card_id,
                &card.title,
                new_content,
                new_known,
                new_learned,
                new_secret,
                card.learned_visible,
                &card.card_type,
                card.axis_layer.as_deref(),
                "propagation",
                Some(&propagation_id),
            )?;

            updated_card_ids.push(update.card_id.clone());
        }

        Ok(updated_card_ids)
    })();

    match &result {
        Ok(ids) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit transaction: {}", e))?;
            info!(
                "[propagation_apply] propagation_id={} applied_cards={}",
                propagation_id, ids.len()
            );
        }
        Err(_) => {
            let _ = conn.execute_batch("ROLLBACK");
        }
    }

    result
}

/// Undo a propagation batch by reverting all changes via changelog.
#[tauri::command]
pub fn propagation_undo(
    propagation_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<String>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let reverted = db::revert_propagation(conn, &propagation_id)?;

    info!(
        "[propagation_undo] propagation_id={} reverted_cards={}",
        propagation_id, reverted.len()
    );

    Ok(reverted)
}

// --- Response types ---

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PropagationDraft {
    pub plan: PropagationPlan,
    pub llm_text: String,
    pub proposed_updates: Vec<PropagationUpdate>,
}
