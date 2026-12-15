//! Domain structs for the Worlds half (worlds, campaigns, seeds, cards, edges,
//! sessions, player characters), shared by `db.rs` and its commands.

use serde::{Deserialize, Serialize};

// --- World index ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct World {
    pub id: String,
    pub name: String,
    pub seed_preview: Option<String>,
    pub deleted_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

// --- Campaign index ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Campaign {
    pub id: String,
    pub world_id: String,
    pub name: String,
    pub game_system: Option<String>,
    pub campaign_seed: Option<String>,
    pub campaign_seed_preview: Option<String>,
    #[serde(default)]
    pub is_playground: bool,
    pub deleted_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

// --- World Seed ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Seed {
    pub center_text: String,
    pub axis_above: Option<String>,
    pub axis_here: Option<String>,
    pub axis_below: Option<String>,
    pub sealed: bool,
    pub created_at: String,
    pub updated_at: String,
}

// --- World cards (nodes in the world graph) ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldCard {
    pub id: String,
    pub card_type: String, // "seed", "faction", "npc", "location", "tension", "history", "theme", "item", "character"
    pub title: String,
    pub content: String,              // Surface layer — publicly known
    pub content_known: Option<String>,   // Per-character — GM assigns visibility per PC
    pub content_learned: Option<String>, // Deeper context — GM-controlled party visibility
    pub content_secret: Option<String>,  // GM only — never shown to players
    pub learned_visible: bool,         // Party-level toggle for learned layer
    pub axis_layer: Option<String>, // "above", "here", "below"
    pub seed_resonance: Option<f64>,
    pub seed_resonance_note: Option<String>,
    pub source: String,  // "seed_dialogue", "session", "manual"
    pub status: String,  // "proposed", "accepted"
    pub graph_x: Option<f64>,
    pub graph_y: Option<f64>,
    pub metadata_json: Option<String>,
    /// User-flagged anchor: this card represents the world's spirit/intent.
    /// Anchors get privileged treatment in primitive derivation and enrichment grounding.
    #[serde(default)]
    pub is_anchor: bool,
    pub created_at: String,
    pub updated_at: String,
}

// --- World edges (relationships between nodes) ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldEdge {
    pub id: String,
    pub source_id: String,
    pub target_id: String,
    pub edge_type: String, // "tension", "complement", "generates", "overcomes", "contains", "guards", "threatens"
    pub label: Option<String>,
    pub weight: f64,
    pub bidirectional: bool,
    pub propagates: bool,
    pub created_at: String,
}

// --- Change tracking ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardChangelog {
    pub id: String,
    pub card_id: String,
    pub field_changed: String,       // "content", "content_learned", "content_secret"
    pub old_value: Option<String>,
    pub new_value: Option<String>,
    pub change_source: String,       // "manual", "propagation", "session_review"
    pub propagation_id: Option<String>,
    pub created_at: String,
}

// --- Exploration exchanges ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExplorationExchange {
    pub id: String,
    pub phase: String, // "seed", "axis_above", "axis_here", "axis_below", "connections", "review"
    pub turn: i32,
    pub gm_text: String,
    pub llm_response: String,
    pub cpu_context_json: Option<String>,
    pub cards_extracted_json: Option<String>,
    pub model_used: Option<String>,
    pub created_at: String,
}

// --- Command request/response types ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposedCard {
    pub card_type: String,
    pub title: String,
    pub content: String,
    pub axis_layer: Option<String>,
    pub connects_to: Vec<ProposedEdge>,
    /// Title of an existing card this one supersedes (card evolution).
    #[serde(default)]
    pub replaces: Option<String>,
    /// Game-system-specific mechanical data (e.g. Ironsworn vow state, asset data).
    #[serde(default)]
    pub metadata_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposedEdge {
    pub target_title: String,
    pub edge_type: String,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExploreResponse {
    pub llm_text: String,
    pub proposed_cards: Vec<WorldCard>,
    pub proposed_edges: Vec<WorldEdge>,
    /// IDs of existing cards that were updated in-place by card evolution.
    pub updated_card_ids: Vec<String>,
    pub phase: String,
    pub exchange_number: i32,
    pub structural_context: Option<crate::cpu::context::StructuralContext>,
    /// Advisory drift warnings from the KymaWorldAdapter (populated when world primitives exist).
    /// Flag-shaped only — does NOT block card acceptance.
    #[serde(default)]
    pub drift_warnings: Vec<DriftWarning>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldGraph {
    pub nodes: Vec<WorldCard>,
    pub edges: Vec<WorldEdge>,
}

// --- Player characters ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerCharacter {
    pub id: String,
    pub campaign_id: String,
    /// card_id links to a world_cards row once the character is submitted/approved.
    /// Null while still in draft (creation conversation not yet submitted).
    pub card_id: Option<String>,
    pub player_name: String,
    pub concept: Option<String>, // short concept line the player chose
    pub status: String, // "draft", "pending_review", "approved", "rejected"
    pub metadata_json: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterExchange {
    pub id: String,
    pub character_id: String,
    pub phase: String, // "concept", "background", "connections", "finalization"
    pub turn: i32,
    pub player_text: String,
    pub llm_response: String,
    pub model_used: Option<String>,
    pub created_at: String,
}

/// Proposed character card parsed out of the LLM's <character> block.
/// Surfaced to the frontend for inline preview during the conversational flow.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposedCharacter {
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub concept: Option<String>,
    #[serde(default)]
    pub connects_to: Vec<ProposedEdge>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterExploreResponse {
    pub llm_text: String,
    pub phase: String,
    pub exchange_number: i32,
    pub character: PlayerCharacter,
    /// Present when the LLM emitted a <character> block this turn.
    #[serde(default)]
    pub proposed_character: Option<ProposedCharacter>,
}

// --- Seed QA (character creation) ---

/// One scenario shown to a player during seed QA.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreationScenario {
    pub id: String,
    pub character_id: String,
    pub plot_seed_card_id: Option<String>,
    pub turn: i32,
    pub prompt: String,
    /// JSON array of ScenarioOption. Stored as a string so rusqlite doesn't need a JSON extension.
    pub options_json: String,
    pub model_used: Option<String>,
    pub created_at: String,
}

/// One preset option inside a scenario, with weights already resolved by the LLM.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioOption {
    pub text: String,
    /// primitive_id → delta (cumulative weight contributed to the affinity vector).
    pub weights: std::collections::HashMap<String, f64>,
}

/// Convenience struct returned by `generate_next_scenario` — parsed options alongside DB row metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioWithOptions {
    pub scenario: CreationScenario,
    pub options: Vec<ScenarioOption>,
    pub plot_seed_title: Option<String>,
}

/// Recorded player answer to a scenario.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreationAnswer {
    pub id: String,
    pub character_id: String,
    pub scenario_id: String,
    /// None when the player wrote free text.
    pub choice_index: Option<i32>,
    /// Present when choice_index is None.
    pub free_text: Option<String>,
    /// JSON object of primitive_id → delta actually applied.
    pub resolved_deltas_json: String,
    pub created_at: String,
}

/// Top-N primitives + narrative description for the skeleton reveal screen.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkeletonReveal {
    pub dominant: Vec<crate::primitives::Primitive>,
    pub narrative: String,
    pub answered_count: i32,
}

// --- World primitives (Distributed Grounding substrate) ---

/// One world primitive — a load-bearing concept derived from the world seed
/// that grounds enrichment so the LLM doesn't invent world-incoherent content.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldPrimitive {
    pub id: String,                     // {layer}-{12-char sha256 of body}
    pub name: String,
    pub body: String,                   // 1-3 sentences; the primitive itself
    pub layer: String,                  // 'tonal' | 'axis' | 'wheel'
    pub source: String,                 // 'seed_derived' | 'manual' | 'edited'
    pub source_seed_hash: Option<String>,
    pub status: String,                 // 'proposed' | 'accepted' | 'rejected'
    pub embedding: Option<Vec<f32>>,    // 384-dim from fastembed; None for proposed
    pub created_at: String,
    pub updated_at: String,
}

/// LLM-proposed primitive prior to id assignment / embedding.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposedPrimitive {
    pub layer: String,
    pub name: String,
    pub body: String,
}

/// Persisted record of which primitives grounded a card's enrichment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrimitiveDecompositionEntry {
    pub primitive_id: String,
    pub weight: f64,
}

// --- World archetype primitives (corroboration substrate) ---

/// A world-level archetype primitive: either a thematic primitive or an isomorphic-link primitive.
///
/// Thematic primitive payload: `{"name": str, "description": str}`
/// Isomorphic-link primitive payload: `{"domains": [str, str, ...], "shared_primitive": str, "manifestation_examples": [str]}`
///
/// World archetype primitives are GM-authored (the seed phase is conversational but the GM decides).
/// They form the substrate that `KymaWorldAdapter` grounds corroboration calls against.
/// Distinct from `WorldPrimitive` (distributed-grounding RAG layer) — different concept, different table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldArchetypePrimitive {
    pub id: String,
    /// "theme" | "isomorphic_link"
    pub kind: String,
    /// JSON payload — structured per `kind` (see above).
    pub payload: String,
    pub weight: f64,
    pub created_at: String,
}

/// A proposed archetype primitive returned from the seed-assistance LLM call.
/// The GM reviews and approves (or discards) each one before it is persisted.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposedWorldArchetypePrimitive {
    pub kind: String,
    pub payload: String,
    pub weight: f64,
}

/// Result of running the KymaWorldAdapter against a claim.
///
/// Shape-stable from day 1: the `CorroborationResult` is the evidence-packet contract
/// that downstream consumers (GM UI, mem.db evidence keys, future federation) depend on.
/// Flag-shaped at v0 — both adapters surface findings; neither hard-blocks the user action.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CorroborationResult {
    /// "clean" | "flagged" | "uncertain"
    pub verdict: String,
    /// The claim that was corroborated.
    pub claim: String,
    /// "tonal" | "thematic" | "isomorphic" | "factual" | "role" | "none"
    /// "role" flags trip-sitter territory: generation crossing into what the GM does live.
    pub drift_class: String,
    /// Short adapter explanation of the verdict.
    pub notes: Option<String>,
    /// IDs of world_archetype_primitives rows that the claim violated (empty for clean/uncertain).
    pub violated_primitive_ids: Vec<String>,
    /// Which world (world_id) was queried.
    pub scope_id: String,
    /// RFC3339 timestamp when corroboration ran.
    pub freshness_stamp: String,
}

/// A lightweight drift warning attached to an ExploreResponse or EnrichmentChunkResult.
/// Flag-shaped only — surfaces in the GM UI as advisory; does not block the user action.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriftWarning {
    pub card_title: String,
    pub result: CorroborationResult,
}
// --- Sessions ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub campaign_id: String,
    pub title: String,
    pub session_number: i32,
    pub status: String, // "active", "reviewing", "closed"
    pub summary: Option<String>,
    pub summary_edited: bool,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionEntry {
    pub id: String,
    pub session_id: String,
    pub content: String,
    pub tag: String,
    pub custom_tag: Option<String>,
    pub sort_order: i32,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionFlag {
    pub id: String,
    pub session_id: String,
    pub flag_type: String,
    pub title: String,
    pub description: String,
    pub reference_entry_id: Option<String>,
    pub reference_card_id: Option<String>,
    pub resolution: String, // "pending", "accepted", "dismissed"
    pub resolved_card_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionCardTouch {
    pub id: String,
    pub session_id: String,
    pub card_id: String,
    pub touch_type: String, // "mentioned", "created", "updated"
    pub entry_id: Option<String>,
    pub created_at: String,
}
