use crate::commands::corroboration;
use crate::cpu::enrichment::{self, EnrichmentPlan};
use crate::cpu::primitives_retrieval;
use crate::db::{self, DbState};
use crate::embeddings::EmbeddingState;
use crate::llm::{anthropic, parse, prompts, LlmState};
use crate::llm::parse::EnrichmentUpdate;
use crate::models::{DriftWarning, PrimitiveDecompositionEntry, WorldPrimitive};
use log::{debug, info};
use std::collections::{BTreeMap, HashSet};

/// CPU-only: compute the enrichment plan for the entire campaign.
/// Returns all cards ranked by enrichment priority.
#[tauri::command]
pub fn enrichment_plan(
    db_state: tauri::State<'_, DbState>,
) -> Result<EnrichmentPlan, String> {
    let enrichment_id = uuid::Uuid::new_v4().to_string();

    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let cards = db::list_world_cards(conn)?;
    let edges = db::list_world_edges(conn)?;

    let card_ids: Vec<String> = cards.iter().map(|c| c.id.clone()).collect();
    let touches = db::list_card_touches_for_cards(conn, &card_ids)?;

    let game_system = db_state.game_system.lock().map_err(|e| e.to_string())?;

    let plan = enrichment::build_enrichment_plan(
        &enrichment_id,
        &cards,
        &edges,
        &touches,
        game_system.as_deref(),
    );

    info!(
        "[enrichment_plan] total_cards={} candidates={} triage={} deepening={}",
        plan.total_cards, plan.candidates.len(), plan.cards_needing_triage, plan.cards_needing_deepening
    );

    // Cache plan in backend state to avoid round-tripping full card content through the bridge
    let mut cached = db_state.enrichment_plan.lock().map_err(|e| e.to_string())?;
    *cached = Some(plan.clone());

    Ok(plan)
}

/// CPU + LLM: generate enrichment proposals for a chunk of cards.
/// Called by the frontend in a loop (one chunk at a time).
/// Reads the cached plan from backend state (set by enrichment_plan).
#[tauri::command]
pub async fn enrichment_draft_chunk(
    enrichment_id: String,
    chunk_card_ids: Vec<String>,
    llm_state: tauri::State<'_, LlmState>,
    db_state: tauri::State<'_, DbState>,
    embed_state: tauri::State<'_, EmbeddingState>,
) -> Result<EnrichmentChunkResult, String> {
    // Read the cached plan from backend state
    let plan = {
        let cached = db_state.enrichment_plan.lock().map_err(|e| e.to_string())?;
        cached.as_ref()
            .filter(|p| p.enrichment_id == enrichment_id)
            .cloned()
            .ok_or_else(|| format!("No cached enrichment plan for id={} — call enrichment_plan first", enrichment_id))?
    };

    // Filter candidates to just the chunk
    let chunk_candidates: Vec<_> = plan.candidates.iter()
        .filter(|c| chunk_card_ids.contains(&c.card.id))
        .cloned()
        .collect();

    if chunk_candidates.is_empty() {
        return Ok(EnrichmentChunkResult {
            llm_text: "No cards to enrich in this chunk.".to_string(),
            updates: Vec::new(),
            primitive_decomposition: Vec::new(),
            drift_warnings: Vec::new(),
        });
    }

    // Build world context for the LLM (use CPU enrichment with dummy explore params)
    // and load accepted primitives + anchor decomposition under the same lock.
    let (world_context, accepted_primitives, anchor_primitive_ids) = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;
        let cards = db::list_world_cards(conn)?;
        let edges = db::list_world_edges(conn)?;
        let seed = db::get_seed(conn)?;
        let cpu_result = crate::cpu::context::enrich(&seed, &cards, &edges, "", "review", 0);
        let primitives = db::list_world_primitives(conn, Some("accepted"))?;
        // Anchor backbone: union of decomposition primitive ids across all anchor cards.
        // These get force-included in every chunk's primitive set so coherence doesn't
        // depend on which cards happened to be batched together.
        let anchors = db::list_anchor_cards(conn)?;
        let mut anchor_ids: HashSet<String> = HashSet::new();
        for a in &anchors {
            for entry in db::get_card_primitive_decomposition(conn, &a.id)? {
                anchor_ids.insert(entry.primitive_id);
            }
        }
        (cpu_result.llm_context, primitives, anchor_ids)
    };

    // Distributed Grounding: retrieve top-k primitives per candidate via cosine
    // similarity, then dedup into a per-chunk set capped at 15. Anchor-decomposition
    // primitives are prepended unconditionally as a cross-batch backbone.
    let chunk_primitives = retrieve_primitives_for_chunk(
        &embed_state,
        &chunk_candidates,
        &accepted_primitives,
        &anchor_primitive_ids,
    );

    let system_prompt = prompts::build_enrichment_prompt(&world_context, &chunk_candidates, &chunk_primitives);

    let config = {
        let guard = llm_state.config.lock().map_err(|e| e.to_string())?;
        let mut cfg = guard.clone().ok_or(crate::llm::NOT_CONFIGURED)?;
        if cfg.provider == crate::llm::Provider::Anthropic {
            cfg.model = crate::llm::pick_enrichment_model(chunk_candidates.len());
        }
        cfg.max_tokens = cfg.max_tokens.max(4096);
        cfg
    };

    debug!(
        "[enrichment_draft_chunk] enrichment_id={} chunk_size={} model={} primitives={} prompt_len={}",
        enrichment_id, chunk_candidates.len(), config.model, chunk_primitives.len(), system_prompt.len()
    );

    let messages = vec![anthropic::ApiMessage {
        role: "user".to_string(),
        content: format!(
            "Please propose enrichment updates for the {} card(s) described in the system prompt.",
            chunk_candidates.len()
        ),
    }];

    let raw_response = crate::llm::call(&llm_state.client, &config, &system_prompt, messages).await?;

    let (llm_text, raw_updates) = parse::parse_enrichment_response(&raw_response);
    let pre_validate_count = raw_updates.len();
    let updates = parse::validate_enrichment_updates(raw_updates, &chunk_candidates);

    // Compost invariant: capture the primitives the LLM cited as grounding this enrichment.
    // Persisted on apply (not draft) so rejected drafts don't pollute the decomposition.
    let decomposition = parse::parse_primitive_decomposition(&raw_response);

    info!(
        "[enrichment_draft_chunk] enrichment_id={} pre_validate={} post_validate={} chunk_size={} decomposition_entries={}",
        enrichment_id, pre_validate_count, updates.len(), chunk_candidates.len(), decomposition.len()
    );

    // If the LLM produced zero updates, log the raw response head to help diagnose silent failures.
    if pre_validate_count == 0 {
        let head: String = raw_response.chars().take(500).collect();
        info!("[enrichment_draft_chunk] no updates parsed. raw_response head: {}", head);
    }

    // --- Lore-grounding corroboration pass (flag-shaped, non-blocking) ---
    // Corroborates the proposed enrichment content (after-enrichment, proposed updates only).
    let drift_warnings: Vec<DriftWarning> = if !updates.is_empty() {
        let claims: Vec<(String, String)> = updates.iter().filter_map(|u| {
            u.updates.get("content").map(|content| (u.card_title.clone(), content.clone()))
        }).collect();
        if !claims.is_empty() {
            corroboration::batch_corroborate(&claims, &db_state, &llm_state).await
                .unwrap_or_else(|e| {
                    debug!("[enrichment_draft_chunk] corroboration skipped: {}", e);
                    vec![]
                })
        } else {
            vec![]
        }
    } else {
        vec![]
    };

    Ok(EnrichmentChunkResult { llm_text, updates, primitive_decomposition: decomposition, drift_warnings })
}

// --- Chunk primitive retrieval budgets ---

/// Total primitives forwarded to the LLM per chunk.
const CHUNK_CAP: usize = 15;
/// Hard cap on anchor-backbone slots. Reserves CHUNK_CAP - ANCHOR_BACKBONE_CAP
/// (currently 7) slots for per-card cosine retrieval, so a world with many
/// anchors cannot starve fresh per-card grounding.
const ANCHOR_BACKBONE_CAP: usize = 8;
/// Top-k cosine matches retrieved per candidate card.
const PER_CARD_K: usize = 5;

/// Retrieve a deduplicated, capped set of primitives most relevant to the chunk.
/// Anchor-backbone primitives are prepended first (capped at ANCHOR_BACKBONE_CAP),
/// then per-card cosine matches fill the remaining slots up to CHUNK_CAP.
fn retrieve_primitives_for_chunk(
    embed_state: &EmbeddingState,
    candidates: &[crate::cpu::enrichment::EnrichmentCandidate],
    accepted: &[WorldPrimitive],
    anchor_primitive_ids: &HashSet<String>,
) -> Vec<WorldPrimitive> {
    if accepted.is_empty() || candidates.is_empty() {
        return Vec::new();
    }

    let mut seen: HashSet<String> = HashSet::new();
    let mut ordered = select_anchor_backbone(accepted, anchor_primitive_ids, ANCHOR_BACKBONE_CAP);
    for p in &ordered {
        seen.insert(p.id.clone());
    }

    for cand in candidates {
        let text = format!("{}. {}", cand.card.title, cand.card.content);
        let q = match embed_state.embed(&text) {
            Ok(v) => v,
            Err(e) => {
                debug!("[enrichment] embed failed for card {}: {} — skipping primitive injection", cand.card.id, e);
                continue;
            }
        };
        let top = primitives_retrieval::top_k_primitives(&q, accepted, PER_CARD_K);
        for p in top {
            if seen.insert(p.id.clone()) {
                ordered.push(p.clone());
                if ordered.len() >= CHUNK_CAP { break; }
            }
        }
        if ordered.len() >= CHUNK_CAP { break; }
    }
    ordered
}

/// Pure helper: pick the anchor-backbone primitives (capped) from an accepted set.
/// Order preserved from `accepted` so the prompt always shows them in a stable order.
fn select_anchor_backbone(
    accepted: &[WorldPrimitive],
    anchor_primitive_ids: &HashSet<String>,
    cap: usize,
) -> Vec<WorldPrimitive> {
    let mut out = Vec::new();
    if cap == 0 { return out; }
    for p in accepted {
        if anchor_primitive_ids.contains(&p.id) {
            out.push(p.clone());
            if out.len() >= cap { break; }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::WorldPrimitive;

    fn prim(id: &str) -> WorldPrimitive {
        WorldPrimitive {
            id: id.into(),
            name: format!("p-{}", id),
            body: "body".into(),
            layer: "tonal".into(),
            source: "seed_derived".into(),
            source_seed_hash: None,
            status: "accepted".into(),
            embedding: None,
            created_at: "x".into(),
            updated_at: "x".into(),
        }
    }

    #[test]
    fn backbone_respects_cap_when_anchors_exceed_it() {
        let accepted: Vec<_> = (0..12).map(|i| prim(&i.to_string())).collect();
        let anchor_ids: HashSet<String> = (0..12).map(|i| i.to_string()).collect();
        let backbone = select_anchor_backbone(&accepted, &anchor_ids, 8);
        assert_eq!(backbone.len(), 8, "must not exceed cap even when all primitives are anchored");
    }

    #[test]
    fn backbone_picks_only_anchored_ids() {
        let accepted = vec![prim("a"), prim("b"), prim("c"), prim("d")];
        let anchor_ids: HashSet<String> = ["a", "c"].iter().map(|s| s.to_string()).collect();
        let backbone = select_anchor_backbone(&accepted, &anchor_ids, 8);
        let ids: Vec<_> = backbone.iter().map(|p| p.id.clone()).collect();
        assert_eq!(ids, vec!["a", "c"]);
    }

    #[test]
    fn backbone_empty_when_no_anchors() {
        let accepted = vec![prim("a"), prim("b")];
        let backbone = select_anchor_backbone(&accepted, &HashSet::new(), 8);
        assert!(backbone.is_empty());
    }

    #[test]
    fn backbone_cap_zero_returns_empty() {
        let accepted = vec![prim("a")];
        let anchor_ids: HashSet<String> = ["a"].iter().map(|s| s.to_string()).collect();
        assert!(select_anchor_backbone(&accepted, &anchor_ids, 0).is_empty());
    }

    #[test]
    fn backbone_cap_leaves_slots_for_per_card_retrieval() {
        // Sanity check on the constants: at least 1 slot must remain for cosine.
        assert!(ANCHOR_BACKBONE_CAP < CHUNK_CAP,
            "ANCHOR_BACKBONE_CAP must be strictly less than CHUNK_CAP so per-card retrieval is never starved");
    }
}

/// Apply accepted enrichment updates as an atomic batch.
/// `primitive_decomposition` (optional) records which primitives grounded these
/// updates — applied to every card in the batch since the LLM grounds the chunk
/// as a whole, not per-card. The compost invariant is "decompose at entry."
#[tauri::command]
pub fn enrichment_apply(
    enrichment_id: String,
    accepted_updates: Vec<EnrichmentUpdate>,
    primitive_decomposition: Option<Vec<PrimitiveDecompositionEntry>>,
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
                "enrichment",
                Some(&enrichment_id),
            )?;

            // Persist the chunk's primitive decomposition onto each card we updated.
            // Merge with anything already stored (don't blow away decomposition from
            // a prior enrichment pass — accumulate weights via max).
            if let Some(entries) = primitive_decomposition.as_ref() {
                if !entries.is_empty() {
                    let existing = db::get_card_primitive_decomposition(conn, &update.card_id)?;
                    let mut merged: BTreeMap<String, f64> = existing.into_iter()
                        .map(|e| (e.primitive_id, e.weight))
                        .collect();
                    for e in entries {
                        let cur = merged.get(&e.primitive_id).copied().unwrap_or(0.0);
                        merged.insert(e.primitive_id.clone(), cur.max(e.weight));
                    }
                    let merged_vec: Vec<PrimitiveDecompositionEntry> = merged.into_iter()
                        .map(|(primitive_id, weight)| PrimitiveDecompositionEntry { primitive_id, weight })
                        .collect();
                    db::set_card_primitive_decomposition(conn, &update.card_id, &merged_vec)?;
                }
            }

            updated_card_ids.push(update.card_id.clone());
        }

        Ok(updated_card_ids)
    })();

    match &result {
        Ok(ids) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit transaction: {}", e))?;
            info!(
                "[enrichment_apply] enrichment_id={} applied_cards={}",
                enrichment_id, ids.len()
            );
        }
        Err(_) => {
            let _ = conn.execute_batch("ROLLBACK");
        }
    }

    result
}

/// Undo an enrichment batch by reverting all changes via changelog.
#[tauri::command]
pub fn enrichment_undo(
    enrichment_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<String>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let reverted = db::revert_propagation(conn, &enrichment_id)?;

    info!(
        "[enrichment_undo] enrichment_id={} reverted_cards={}",
        enrichment_id, reverted.len()
    );

    Ok(reverted)
}

// --- Response types ---

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EnrichmentChunkResult {
    pub llm_text: String,
    pub updates: Vec<EnrichmentUpdate>,
    /// The primitives the LLM cited as grounding for this chunk's enrichment.
    /// Forwarded back to the frontend so it can pass them into `enrichment_apply`
    /// for any updates the GM accepts.
    #[serde(default)]
    pub primitive_decomposition: Vec<PrimitiveDecompositionEntry>,
    /// Advisory drift warnings from the KymaWorldAdapter (populated when world archetype primitives exist).
    /// Flag-shaped only — does NOT block enrichment application.
    #[serde(default)]
    pub drift_warnings: Vec<DriftWarning>,
}
