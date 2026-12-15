//! World primitive commands — Distributed Grounding substrate.
//!
//! Flow:
//! 1. `derive_world_primitives` calls Sonnet on the world seed; LLM returns
//!    proposed primitives wrapped in `<primitives>` tags. Parsed, content-hashed
//!    into ids, persisted with `status = proposed`. No embeddings yet.
//! 2. The GM reviews each proposed primitive (edit body / accept / reject).
//!    On accept, the primitive is embedded and `status = accepted`.
//! 3. Accepted primitives become enrichment context (see `commands::enrichment`).

use log::{info, warn};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::db::{self, DbState};
use crate::embeddings::EmbeddingState;
use crate::llm::{anthropic, parse, prompts, LlmState};
use crate::models::{ProposedPrimitive, WorldPrimitive};

/// Derive world primitives from the open world's seed via the LLM.
/// Inserts proposed primitives into world.db with `status = 'proposed'`.
/// Returns the freshly proposed primitives.
#[tauri::command]
pub async fn derive_world_primitives(
    llm_state: tauri::State<'_, LlmState>,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<WorldPrimitive>, String> {
    // Snapshot seed + anchor cards + hash (so re-derivations of identical inputs
    // produce stable provenance). Anchor titles included in the hash so adding/removing
    // anchors yields a fresh provenance, not a silent dedup.
    let (seed, anchor_cards, seed_hash) = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;
        let seed = db::get_seed(conn)?
            .ok_or("Cannot derive primitives — world has no seed yet")?;
        let anchors = db::list_anchor_cards(conn)?;
        let mut combined = format!(
            "{}|{}|{}|{}",
            seed.center_text,
            seed.axis_above.as_deref().unwrap_or(""),
            seed.axis_here.as_deref().unwrap_or(""),
            seed.axis_below.as_deref().unwrap_or(""),
        );
        // Hash anchor identity AND content so editing an anchor's body invalidates
        // provenance, not just adding/removing one. Knowledge layers included since
        // they feed the derivation prompt.
        for a in &anchors {
            combined.push('|');
            combined.push_str(&a.id);
            combined.push('|');
            combined.push_str(&a.title);
            combined.push('|');
            combined.push_str(&a.content);
            if let Some(t) = a.content_known.as_deref() { combined.push('|'); combined.push_str(t); }
            if let Some(t) = a.content_learned.as_deref() { combined.push('|'); combined.push_str(t); }
            if let Some(t) = a.content_secret.as_deref() { combined.push('|'); combined.push_str(t); }
        }
        (seed, anchors, sha256_short(&combined, 16))
    };

    // Derivation always uses the largest-quality model available — one-shot per world,
    // and downstream grounding leans on this output. Honors ANTHROPIC_DERIVATION_MODEL override.
    let config = {
        let guard = llm_state.config.lock().map_err(|e| e.to_string())?;
        let mut cfg = guard.clone()
            .ok_or(crate::llm::NOT_CONFIGURED)?;
        if cfg.provider == crate::llm::Provider::Anthropic {
            cfg.model = std::env::var("ANTHROPIC_DERIVATION_MODEL")
                .unwrap_or_else(|_| "claude-sonnet-4-6".to_string());
        }
        cfg.max_tokens = cfg.max_tokens.max(4096);
        cfg
    };

    let system_prompt = prompts::build_primitive_derivation_prompt(&seed, &anchor_cards);
    info!(
        "[derive_world_primitives] model={} seed_len={} anchor_count={} prompt_len={}",
        config.model, seed.center_text.len(), anchor_cards.len(), system_prompt.len()
    );

    let messages = vec![anthropic::ApiMessage {
        role: "user".to_string(),
        content: "Decompose this world seed into a primitives catalog per the system prompt.".to_string(),
    }];

    let raw = crate::llm::trace::stage("assist.world_primitives", "chat", crate::llm::call(&llm_state.client, &config, &system_prompt, messages)).await?;
    let proposed: Vec<ProposedPrimitive> = parse::parse_primitives_response(&raw);

    if proposed.is_empty() {
        let head: String = raw.chars().take(400).collect();
        warn!("[derive_world_primitives] no primitives parsed. raw head: {}", head);
        return Err("No primitives could be derived from the seed (model returned no usable output)".into());
    }

    // Persist.
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let now = chrono::Utc::now().to_rfc3339();
    let mut inserted = Vec::new();
    for p in proposed {
        let id = primitive_id(&p.layer, &p.body);
        // Skip duplicates by id (re-derivation of identical body produces identical id).
        if db::get_world_primitive(conn, &id)?.is_some() { continue; }
        let wp = WorldPrimitive {
            id,
            name: p.name,
            body: p.body,
            layer: p.layer,
            source: "seed_derived".to_string(),
            source_seed_hash: Some(seed_hash.clone()),
            status: "proposed".to_string(),
            embedding: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        db::insert_proposed_primitive(conn, &wp)?;
        inserted.push(wp);
    }

    info!("[derive_world_primitives] proposed_count={}", inserted.len());
    Ok(inserted)
}

#[tauri::command]
pub fn list_world_primitives(
    status: Option<String>,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<WorldPrimitive>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_world_primitives(conn, status.as_deref())
}

#[tauri::command]
pub fn accept_world_primitive(
    id: String,
    edited_body: Option<String>,
    db_state: tauri::State<'_, DbState>,
    embed_state: tauri::State<'_, EmbeddingState>,
) -> Result<WorldPrimitive, String> {
    // Read the primitive so we know what to embed (body + name).
    let mut current = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;
        db::get_world_primitive(conn, &id)?
            .ok_or_else(|| format!("Primitive {} not found", id))?
    };

    if let Some(b) = edited_body.as_ref() { current.body = b.clone(); }

    // Embed `name. body` so name carries some weight in retrieval.
    let text = format!("{}. {}", current.name, current.body);
    let embedding = embed_state.embed(&text)?;

    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::accept_world_primitive_with_embedding(conn, &id, edited_body.as_deref(), &embedding)?;
    db::get_world_primitive(conn, &id)?
        .ok_or_else(|| format!("Primitive {} disappeared after accept", id))
}

#[tauri::command]
pub fn reject_world_primitive(
    id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::reject_world_primitive(conn, &id)
}

#[tauri::command]
pub fn edit_accepted_world_primitive(
    id: String,
    name: String,
    body: String,
    layer: String,
    db_state: tauri::State<'_, DbState>,
    embed_state: tauri::State<'_, EmbeddingState>,
) -> Result<WorldPrimitive, String> {
    if !matches!(layer.as_str(), "tonal" | "axis" | "wheel") {
        return Err(format!("Invalid layer: {}", layer));
    }
    let new_id = primitive_id(&layer, &body);
    let text = format!("{}. {}", name, body);
    let embedding = embed_state.embed(&text)?;

    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::update_accepted_world_primitive(conn, &id, &new_id, &name, &body, &layer, &embedding)?;
    db::get_world_primitive(conn, &new_id)?
        .ok_or_else(|| format!("Primitive {} not found after edit", new_id))
}

#[tauri::command]
pub fn delete_world_primitive(
    id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::delete_world_primitive(conn, &id)
}

/// Manual creation (rare path — most primitives come from derivation).
#[tauri::command]
pub fn create_manual_primitive(
    layer: String,
    name: String,
    body: String,
    db_state: tauri::State<'_, DbState>,
    embed_state: tauri::State<'_, EmbeddingState>,
) -> Result<WorldPrimitive, String> {
    if !matches!(layer.as_str(), "tonal" | "axis" | "wheel") {
        return Err(format!("Invalid layer: {}", layer));
    }
    let id = primitive_id(&layer, &body);
    let text = format!("{}. {}", name, body);
    let embedding = embed_state.embed(&text)?;

    let now = chrono::Utc::now().to_rfc3339();
    let wp = WorldPrimitive {
        id: id.clone(),
        name,
        body,
        layer,
        source: "manual".to_string(),
        source_seed_hash: None,
        status: "accepted".to_string(),
        embedding: Some(embedding.clone()),
        created_at: now.clone(),
        updated_at: now,
    };
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::insert_proposed_primitive(conn, &wp)?;
    db::accept_world_primitive_with_embedding(conn, &id, None, &embedding)?;
    db::get_world_primitive(conn, &id)?
        .ok_or_else(|| format!("Primitive {} not found after manual create", id))
}

/// Read-only: which primitives grounded a given card's enrichment.
#[tauri::command]
pub fn get_card_primitive_decomposition(
    card_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<crate::models::PrimitiveDecompositionEntry>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::get_card_primitive_decomposition(conn, &card_id)
}

// --- helpers ---

fn primitive_id(layer: &str, body: &str) -> String {
    format!("{}-{}", layer, sha256_short(body, 12))
}

fn sha256_short(text: &str, n: usize) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    hex.chars().take(n).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrimitiveSummary {
    pub total: usize,
    pub by_status: std::collections::HashMap<String, usize>,
    pub by_layer: std::collections::HashMap<String, usize>,
}

#[tauri::command]
pub fn primitive_summary(
    db_state: tauri::State<'_, DbState>,
) -> Result<PrimitiveSummary, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let all = db::list_world_primitives(conn, None)?;
    let mut by_status = std::collections::HashMap::new();
    let mut by_layer = std::collections::HashMap::new();
    for p in &all {
        *by_status.entry(p.status.clone()).or_insert(0) += 1;
        if p.status == "accepted" {
            *by_layer.entry(p.layer.clone()).or_insert(0) += 1;
        }
    }
    Ok(PrimitiveSummary { total: all.len(), by_status, by_layer })
}
