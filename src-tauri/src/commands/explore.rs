use crate::commands::corroboration;
use crate::cpu::{context, entities, positioning, resonance};
use crate::db::{self, DbState};
use crate::llm::{anthropic, parse, prompts, LlmConfig, LlmState};
use crate::models::{ExploreResponse, ExplorationExchange, WorldCard, WorldEdge};
use crate::validation;
use log::{info, debug};

/// The main CPU/LLM handoff command.
///
/// 1. CPU loads seed, existing cards/edges, computes structural context
/// 2. CPU builds enriched system prompt (entities, gaps, resonance, graph)
/// 3. LLM call via Anthropic API
/// 4. Parse response: extract conversational text + proposed cards
/// 5. CPU enriches proposed cards (axis positioning, resonance scoring)
/// 6. Store exchange and proposed cards/edges in DB
/// 7. Return ExploreResponse with structural context
#[tauri::command]
pub async fn explore(
    phase: String,
    gm_text: String,
    model_override: Option<String>,
    db_state: tauri::State<'_, DbState>,
    llm_state: tauri::State<'_, LlmState>,
) -> Result<ExploreResponse, String> {
    validation::validate_phase(&phase)?;

    info!("[explore] phase={} gm_text_len={}", phase, gm_text.len());

    // --- CPU Phase: gather world state ---
    let (seed, cards, edges, exchange_number, prior_exchanges) = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;

        let seed = db::get_seed(conn)?;
        let cards = db::list_world_cards(conn)?;
        let edges = db::list_world_edges(conn)?;
        let exchange_number = db::count_exchanges_in_phase(conn, &phase)? + 1;
        let prior_exchanges = db::list_exchanges(conn)?;

        (seed, cards, edges, exchange_number, prior_exchanges)
    };

    info!("[explore] exchange_number={}", exchange_number);

    // Read game_system from state
    let game_system = {
        let gs = db_state.game_system.lock().map_err(|e| e.to_string())?;
        gs.clone()
    };

    // --- CPU Phase: full enrichment ---
    let enrichment = context::enrich_with_system(&seed, &cards, &edges, &gm_text, &phase, exchange_number, game_system.as_deref());
    let system_prompt = prompts::build_system_prompt_with_hint(&enrichment.llm_context, &phase, exchange_number, game_system.as_deref());

    debug!("[explore] cpu_context built: {} cards, {} edges, {} gaps", cards.len(), edges.len(), enrichment.structural_context.gaps.len());

    // --- LLM Phase: call Anthropic API ---
    let config: LlmConfig = {
        let guard = llm_state.config.lock().map_err(|e| e.to_string())?;
        let mut cfg = guard
            .as_ref()
            .ok_or(crate::llm::NOT_CONFIGURED)?
            .clone();
        if let Some(ref model) = model_override {
            info!("[explore] deep dive: overriding model to {}", model);
            cfg.model = model.clone();
        }
        cfg
    };

    // Build conversation history from prior exchanges
    let mut messages: Vec<anthropic::ApiMessage> = Vec::new();
    for ex in &prior_exchanges {
        messages.push(anthropic::ApiMessage {
            role: "user".to_string(),
            content: ex.gm_text.clone(),
        });
        messages.push(anthropic::ApiMessage {
            role: "assistant".to_string(),
            content: ex.llm_response.clone(),
        });
    }
    messages.push(anthropic::ApiMessage {
        role: "user".to_string(),
        content: gm_text.clone(),
    });

    info!("[explore] LLM call (model={}, {} messages)", config.model, messages.len());
    let done = crate::llm::call_full(&llm_state.client, &config, &system_prompt, messages).await?;
    // The model the server says served it, not the one asked for (D-126).
    let served = done.voice.served_model.clone().unwrap_or_else(|| done.voice.requested_model.clone());
    let raw_response = done.text;
    info!("[explore] LLM response received: {} chars", raw_response.len());

    // --- CPU Phase: parse response and enrich proposed cards ---
    let (llm_text, proposed_cards) = parse::parse_response(&raw_response);
    debug!("[explore] parsed {} proposed cards from response", proposed_cards.len());

    let now = chrono::Utc::now().to_rfc3339();

    // Find seed card ID for resonance computation
    let seed_card_id = cards
        .iter()
        .find(|c| c.card_type == "seed")
        .map(|c| c.id.as_str());

    // Build graph distances for resonance
    let graph = crate::cpu::graph::WorldGraph::from_data(&cards, &edges);
    let distances = seed_card_id
        .map(|id| graph.distances_from(id))
        .unwrap_or_default();

    let mut new_cards: Vec<WorldCard> = Vec::new();
    let mut new_edges: Vec<WorldEdge> = Vec::new();
    let mut updated_card_ids: Vec<String> = Vec::new();

    for proposed in &proposed_cards {
        // --- Card Evolution: check if this card replaces an existing one ---
        let replacement_target = proposed.replaces.as_ref().and_then(|replaces_title| {
            let replaces_lower = replaces_title.to_lowercase();
            // Exact match first
            cards.iter().find(|c| c.title.to_lowercase() == replaces_lower)
                .or_else(|| {
                    // Fuzzy match fallback (threshold 0.75)
                    cards.iter()
                        .filter(|c| c.card_type != "seed")
                        .max_by(|a, b| {
                            let sim_a = entities::normalized_similarity(&a.title.to_lowercase(), &replaces_lower);
                            let sim_b = entities::normalized_similarity(&b.title.to_lowercase(), &replaces_lower);
                            sim_a.partial_cmp(&sim_b).unwrap_or(std::cmp::Ordering::Equal)
                        })
                        .filter(|c| {
                            entities::normalized_similarity(&c.title.to_lowercase(), &replaces_lower) >= 0.75
                        })
                })
        });

        if let Some(existing) = replacement_target {
            // Card evolution: update the existing card in place
            let card_id = existing.id.clone();
            let was_accepted = existing.status == "accepted";
            let new_status = if was_accepted { "revised" } else { "proposed" };

            let axis_layer = proposed.axis_layer.clone()
                .or_else(|| existing.axis_layer.clone())
                .or_else(|| {
                    positioning::suggest_axis_layer(&format!("{} {}", proposed.title, proposed.content))
                });

            // Compute resonance for updated content
            let (res_score, res_note) = if let Some(ref s) = seed {
                let temp_card = WorldCard {
                    id: card_id.clone(),
                    card_type: proposed.card_type.clone(),
                    title: proposed.title.clone(),
                    content: proposed.content.clone(),
                    content_known: None,
                    content_learned: None,
                    content_secret: None,
                    learned_visible: false,
                    axis_layer: axis_layer.clone(),
                    seed_resonance: None,
                    seed_resonance_note: None,
                    source: "seed_dialogue".to_string(),
                    status: new_status.to_string(),
                    graph_x: existing.graph_x,
                    graph_y: existing.graph_y,
                    metadata_json: None,
                    is_anchor: existing.is_anchor,
                    created_at: existing.created_at.clone(),
                    updated_at: now.clone(),
                };
                resonance::compute_resonance(&temp_card, s, seed_card_id, &distances)
            } else {
                (0.0, String::new())
            };

            info!("[explore] card evolution: {:?} -> {:?} (status: {} -> {})",
                existing.title, proposed.title, existing.status, new_status);

            updated_card_ids.push(card_id.clone());

            // Build the evolved card for the response (DB update happens below)
            new_cards.push(WorldCard {
                id: card_id.clone(),
                card_type: proposed.card_type.clone(),
                title: proposed.title.clone(),
                content: proposed.content.clone(),
                content_known: existing.content_known.clone(),
                content_learned: existing.content_learned.clone(),
                content_secret: existing.content_secret.clone(),
                learned_visible: existing.learned_visible,
                axis_layer,
                seed_resonance: Some(res_score),
                seed_resonance_note: if res_note.is_empty() { None } else { Some(res_note) },
                source: existing.source.clone(),
                status: new_status.to_string(),
                graph_x: existing.graph_x,
                graph_y: existing.graph_y,
                metadata_json: existing.metadata_json.clone(),
                is_anchor: existing.is_anchor,
                created_at: existing.created_at.clone(),
                updated_at: now.clone(),
            });

            // Create edges from LLM-proposed connections (existing edges are preserved)
            for conn_to in &proposed.connects_to {
                let target_id = cards
                    .iter()
                    .find(|c| c.title.to_lowercase() == conn_to.target_title.to_lowercase())
                    .map(|c| c.id.clone())
                    .or_else(|| {
                        new_cards.iter()
                            .find(|c| c.title.to_lowercase() == conn_to.target_title.to_lowercase())
                            .map(|c| c.id.clone())
                    });

                if let Some(tid) = target_id {
                    // Don't duplicate edges that already exist for this card
                    let already_exists = edges.iter().any(|e| {
                        (e.source_id == card_id && e.target_id == tid)
                            || (e.source_id == tid && e.target_id == card_id)
                    });
                    if !already_exists {
                        new_edges.push(WorldEdge {
                            id: uuid::Uuid::new_v4().to_string(),
                            source_id: card_id.clone(),
                            target_id: tid,
                            edge_type: conn_to.edge_type.clone(),
                            label: conn_to.label.clone(),
                            weight: 1.0,
                            bidirectional: true,
                            propagates: db::default_propagates(&conn_to.edge_type),
                            created_at: now.clone(),
                        });
                    }
                }
            }

            continue; // Skip normal card creation path
        }

        // --- Normal path: new card ---
        let card_id = uuid::Uuid::new_v4().to_string();

        // CPU enrichment: suggest axis layer if LLM didn't provide one
        let axis_layer = proposed.axis_layer.clone().or_else(|| {
            positioning::suggest_axis_layer(&format!("{} {}", proposed.title, proposed.content))
        });

        // CPU enrichment: compute seed resonance
        let (res_score, res_note) = if let Some(ref s) = seed {
            let temp_card = WorldCard {
                id: card_id.clone(),
                card_type: proposed.card_type.clone(),
                title: proposed.title.clone(),
                content: proposed.content.clone(),
                content_known: None,
                content_learned: None,
                content_secret: None,
                learned_visible: false,
                axis_layer: axis_layer.clone(),
                seed_resonance: None,
                seed_resonance_note: None,
                source: "seed_dialogue".to_string(),
                status: "proposed".to_string(),
                graph_x: None,
                graph_y: None,
                metadata_json: None,
                is_anchor: false,
                created_at: now.clone(),
                updated_at: now.clone(),
            };
            resonance::compute_resonance(&temp_card, s, seed_card_id, &distances)
        } else {
            (0.0, String::new())
        };

        debug!("[explore] proposed card: type={} title={:?} axis={:?} resonance={:.2}", proposed.card_type, proposed.title, axis_layer, res_score);

        new_cards.push(WorldCard {
            id: card_id.clone(),
            card_type: proposed.card_type.clone(),
            title: proposed.title.clone(),
            content: proposed.content.clone(),
            content_known: None,
            content_learned: None,
            content_secret: None,
            learned_visible: false,
            axis_layer,
            seed_resonance: Some(res_score),
            seed_resonance_note: if res_note.is_empty() { None } else { Some(res_note) },
            source: "seed_dialogue".to_string(),
            status: "proposed".to_string(),
            graph_x: None,
            graph_y: None,
            metadata_json: proposed.metadata_json.clone(),
            is_anchor: false,
            created_at: now.clone(),
            updated_at: now.clone(),
        });

        // Create edges from LLM-proposed connections
        for conn_to in &proposed.connects_to {
            let target_id = cards
                .iter()
                .find(|c| c.title.to_lowercase() == conn_to.target_title.to_lowercase())
                .map(|c| c.id.clone())
                .or_else(|| {
                    new_cards
                        .iter()
                        .find(|c| c.title.to_lowercase() == conn_to.target_title.to_lowercase())
                        .map(|c| c.id.clone())
                });

            if let Some(tid) = target_id {
                new_edges.push(WorldEdge {
                    id: uuid::Uuid::new_v4().to_string(),
                    source_id: card_id.clone(),
                    target_id: tid,
                    edge_type: conn_to.edge_type.clone(),
                    label: conn_to.label.clone(),
                    weight: 1.0,
                    bidirectional: true,
                    propagates: db::default_propagates(&conn_to.edge_type),
                    created_at: now.clone(),
                });
            }
        }

        // CPU enrichment: suggest additional connections based on keyword overlap
        let suggested = positioning::suggest_connections(
            new_cards.last().unwrap(),
            &cards,
        );
        for (target_id, reason) in suggested {
            // Don't duplicate edges already proposed by LLM
            let already_exists = new_edges.iter().any(|e| {
                (e.source_id == card_id && e.target_id == target_id)
                    || (e.source_id == target_id && e.target_id == card_id)
            });
            if !already_exists {
                new_edges.push(WorldEdge {
                    id: uuid::Uuid::new_v4().to_string(),
                    source_id: card_id.clone(),
                    target_id,
                    edge_type: "related".to_string(),
                    label: Some(reason),
                    weight: 0.5, // Lower weight for CPU-suggested edges
                    bidirectional: true,
                    propagates: false, // "related" edges don't propagate by default
                    created_at: now.clone(),
                });
            }
        }
    }

    info!("[explore] storing exchange + {} cards ({} updated) + {} edges",
        new_cards.len(), updated_card_ids.len(), new_edges.len());

    // --- Store in DB ---
    {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;

        let exchange = ExplorationExchange {
            id: uuid::Uuid::new_v4().to_string(),
            phase: phase.clone(),
            turn: exchange_number,
            gm_text,
            llm_response: raw_response.clone(),
            cpu_context_json: Some(serde_json::to_string(&enrichment.structural_context).unwrap_or_default()),
            cards_extracted_json: serde_json::to_string(&proposed_cards).ok(),
            model_used: Some(served.clone()),
            created_at: now.clone(),
        };
        db::insert_exchange(conn, &exchange)?;

        for card in &new_cards {
            if updated_card_ids.contains(&card.id) {
                // Card evolution: update existing card in place
                db::update_world_card(
                    conn,
                    &card.id,
                    &card.title,
                    &card.content,
                    card.content_known.as_deref(),
                    card.content_learned.as_deref(),
                    card.content_secret.as_deref(),
                    card.learned_visible,
                    &card.card_type,
                    card.axis_layer.as_deref(),
                )?;
                // Update status separately (accepted cards become "revised")
                db::update_world_card_status(conn, &card.id, &card.status)?;
            } else {
                db::insert_world_card(conn, card)?;
            }
        }

        for edge in &new_edges {
            db::insert_world_edge(conn, edge)?;
        }
    }

    // --- Lore-grounding corroboration pass (flag-shaped, non-blocking) ---
    // Runs only when world primitives are seeded. One extra LLM call for the whole batch.
    let drift_warnings = if !new_cards.is_empty() {
        let claims: Vec<(String, String)> = new_cards.iter()
            .map(|c| (c.title.clone(), c.content.clone()))
            .collect();
        corroboration::batch_corroborate(&claims, &db_state, &llm_state).await
            .unwrap_or_else(|e| {
                debug!("[explore] corroboration skipped: {}", e);
                vec![]
            })
    } else {
        vec![]
    };

    Ok(ExploreResponse {
        llm_text,
        proposed_cards: new_cards,
        proposed_edges: new_edges,
        updated_card_ids,
        phase,
        exchange_number,
        structural_context: Some(enrichment.structural_context),
        drift_warnings,
    })
}

/// Accept proposed cards (change status from "proposed" to "accepted").
#[tauri::command]
pub fn accept_cards(
    card_ids: Vec<String>,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    info!("[accept_cards] accepting {} cards", card_ids.len());
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    for id in &card_ids {
        db::update_world_card_status(conn, id, "accepted")?;
    }
    Ok(())
}

/// Reject proposed cards (change status to "rejected").
#[tauri::command]
pub fn reject_cards(
    card_ids: Vec<String>,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    info!("[reject_cards] rejecting {} cards", card_ids.len());
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    for id in &card_ids {
        db::update_world_card_status(conn, id, "rejected")?;
    }
    Ok(())
}

/// Get the current exploration state (phase progress, exchange counts).
#[tauri::command]
pub fn get_exploration_state(
    db_state: tauri::State<'_, DbState>,
) -> Result<ExplorationState, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let seed = db::get_seed(conn)?;
    let cards = db::list_world_cards(conn)?;
    let edges = db::list_world_edges(conn)?;

    let phases = vec!["seed", "axis_above", "axis_here", "axis_below", "connections", "review"];
    let mut phase_counts: Vec<(String, i32)> = Vec::new();
    for p in &phases {
        phase_counts.push((p.to_string(), db::count_exchanges_in_phase(conn, p)?));
    }

    Ok(ExplorationState {
        has_seed: seed.is_some(),
        card_count: cards.len() as i32,
        edge_count: edges.len() as i32,
        phase_counts,
    })
}

/// List all exploration exchanges for the current campaign.
#[tauri::command]
pub fn list_exploration_exchanges(
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<ExplorationExchange>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_exchanges(conn)
}

#[derive(serde::Serialize)]
pub struct ExplorationState {
    pub has_seed: bool,
    pub card_count: i32,
    pub edge_count: i32,
    pub phase_counts: Vec<(String, i32)>,
}
