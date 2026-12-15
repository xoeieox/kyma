use log::warn;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::cpu::propagation::PropagationPlan;
use crate::models::{ProposedCard, ProposedPrimitive, PrimitiveDecompositionEntry};

/// Parse LLM response into conversational text and proposed cards.
/// Cards are extracted from <cards>...</cards> JSON blocks.
pub fn parse_response(raw: &str) -> (String, Vec<ProposedCard>) {
    let (text, cards_json) = extract_cards_block(raw);
    let cards = cards_json
        .and_then(|json| parse_cards_json(&json))
        .unwrap_or_default();
    (text.trim().to_string(), cards)
}

/// Split response into text (outside <cards> tags) and optional JSON (inside).
fn extract_cards_block(raw: &str) -> (String, Option<String>) {
    let open = "<cards>";
    let close = "</cards>";

    if let Some(start) = raw.find(open) {
        if let Some(end) = raw.find(close) {
            let json = raw[start + open.len()..end].trim().to_string();
            let pre = raw[..start].trim();
            let post = raw[end + close.len()..].trim();
            let text = if !pre.is_empty() && !post.is_empty() {
                format!("{} {}", pre, post)
            } else {
                format!("{}{}", pre, post)
            };
            return (text, Some(json));
        }
    }

    // Fallback: detect trailing JSON array without <cards> tags
    // Look for a standalone JSON array at the end of the response
    let trimmed = raw.trim();
    if let Some(last_bracket) = trimmed.rfind("\n[") {
        let candidate = trimmed[last_bracket..].trim();
        if candidate.ends_with(']') {
            // Verify it's valid JSON before stripping
            if serde_json::from_str::<Vec<serde_json::Value>>(candidate).is_ok() {
                let text = trimmed[..last_bracket].trim().to_string();
                return (text, Some(candidate.to_string()));
            }
        }
    }
    // Also handle case where the entire response after some text starts with [ on same line
    if let Some(bracket_pos) = trimmed.rfind("\n\n[") {
        let candidate = trimmed[bracket_pos..].trim();
        if candidate.ends_with(']') {
            if serde_json::from_str::<Vec<serde_json::Value>>(candidate).is_ok() {
                let text = trimmed[..bracket_pos].trim().to_string();
                return (text, Some(candidate.to_string()));
            }
        }
    }

    (raw.to_string(), None)
}

/// Parse the JSON array of proposed cards. Returns None on parse failure (logged).
fn parse_cards_json(json: &str) -> Option<Vec<ProposedCard>> {
    match serde_json::from_str(json) {
        Ok(cards) => Some(cards),
        Err(e) => {
            warn!("[parse] Failed to parse <cards> JSON: {} — input: {}…", e, &json[..json.len().min(200)]);
            None
        }
    }
}

// --- Propagation response parsing ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PropagationUpdate {
    pub card_id: String,
    pub card_title: String,
    pub updates: HashMap<String, String>,
    pub reasoning: String,
}

/// Parse LLM propagation response into text and proposed updates.
pub fn parse_propagation_response(raw: &str) -> (String, Vec<PropagationUpdate>) {
    let open = "<propagation_updates>";
    let close = "</propagation_updates>";

    if let Some(start) = raw.find(open) {
        if let Some(end) = raw.find(close) {
            let json = raw[start + open.len()..end].trim();
            let pre = raw[..start].trim();
            let post = raw[end + close.len()..].trim();
            let text = if !pre.is_empty() && !post.is_empty() {
                format!("{} {}", pre, post)
            } else {
                format!("{}{}", pre, post)
            };
            let updates: Vec<PropagationUpdate> = match serde_json::from_str(json) {
                Ok(u) => u,
                Err(e) => {
                    warn!("[parse] Failed to parse <propagation_updates> JSON: {} — input: {}…", e, &json[..json.len().min(200)]);
                    Vec::new()
                }
            };
            return (text, updates);
        }
    }

    (raw.to_string(), Vec::new())
}

/// Validate propagation updates against the plan's mutability constraints.
/// Strips any update that proposes changes to frozen fields.
pub fn validate_propagation_updates(
    updates: Vec<PropagationUpdate>,
    plan: &PropagationPlan,
) -> Vec<PropagationUpdate> {
    updates
        .into_iter()
        .filter_map(|mut update| {
            // Find this card in the plan to get its mutable fields
            let affected = plan.affected_cards.iter().find(|a| a.card.id == update.card_id)?;
            let mutable: std::collections::HashSet<&str> = affected.mutable_fields.iter().map(|s| s.as_str()).collect();

            // Remove any updates to non-mutable fields
            update.updates.retain(|field, _| mutable.contains(field.as_str()));

            if update.updates.is_empty() {
                None
            } else {
                Some(update)
            }
        })
        .collect()
}

// --- Enrichment response parsing ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrichmentUpdate {
    pub card_id: String,
    pub card_title: String,
    pub updates: HashMap<String, String>,
    pub reasoning: String,
    pub change_type: String, // "triage" | "deepen" | "both"
}

/// Strip `<primitive_decomposition>...</primitive_decomposition>` blocks from a string.
/// The decomposition is parsed separately by `parse_primitive_decomposition`; the raw tag
/// must not leak into user-facing reasoning text.
fn strip_decomposition_block(text: &str) -> String {
    let open = "<primitive_decomposition>";
    let close = "</primitive_decomposition>";
    let mut out = text.to_string();
    while let Some(start) = out.find(open) {
        if let Some(end_rel) = out[start..].find(close) {
            let end = start + end_rel + close.len();
            out.replace_range(start..end, "");
        } else {
            break;
        }
    }
    out.trim().to_string()
}

/// Parse LLM enrichment response into text and proposed updates.
pub fn parse_enrichment_response(raw: &str) -> (String, Vec<EnrichmentUpdate>) {
    let open = "<enrichment_updates>";
    let close = "</enrichment_updates>";

    if let Some(start) = raw.find(open) {
        if let Some(end) = raw.find(close) {
            let json = raw[start + open.len()..end].trim();
            let pre = raw[..start].trim();
            let post = raw[end + close.len()..].trim();
            let text = if !pre.is_empty() && !post.is_empty() {
                format!("{} {}", pre, post)
            } else {
                format!("{}{}", pre, post)
            };
            let text = strip_decomposition_block(&text);
            let updates: Vec<EnrichmentUpdate> = match serde_json::from_str(json) {
                Ok(u) => u,
                Err(e) => {
                    warn!("[parse] Failed to parse <enrichment_updates> JSON: {} — input: {}…", e, &json[..json.len().min(200)]);
                    Vec::new()
                }
            };
            return (text, updates);
        }
    }

    (strip_decomposition_block(raw), Vec::new())
}

/// Validate enrichment updates: strip frozen-field updates and no-op updates.
pub fn validate_enrichment_updates(
    updates: Vec<EnrichmentUpdate>,
    candidates: &[crate::cpu::enrichment::EnrichmentCandidate],
) -> Vec<EnrichmentUpdate> {
    updates
        .into_iter()
        .filter_map(|mut update| {
            let candidate = candidates.iter().find(|c| c.card.id == update.card_id)?;
            let mutable: std::collections::HashSet<&str> = candidate.mutable_fields.iter().map(|s| s.as_str()).collect();

            // Remove updates to frozen fields
            update.updates.retain(|field, _| mutable.contains(field.as_str()));

            // Remove no-op updates (proposed = current)
            update.updates.retain(|field, new_val| {
                let current = match field.as_str() {
                    "content" => Some(candidate.card.content.as_str()),
                    "content_known" => candidate.card.content_known.as_deref(),
                    "content_learned" => candidate.card.content_learned.as_deref(),
                    "content_secret" => candidate.card.content_secret.as_deref(),
                    _ => None,
                };
                current != Some(new_val.as_str())
            });

            if update.updates.is_empty() {
                None
            } else {
                Some(update)
            }
        })
        .collect()
}

// --- Seed QA scenario parsing (Phase 5) ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioOptionPayload {
    pub text: String,
    #[serde(default)]
    pub weights: HashMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioPayload {
    #[serde(default)]
    pub plot_seed_title: Option<String>,
    pub prompt: String,
    pub options: Vec<ScenarioOptionPayload>,
}

/// Parse a `<scenario>...</scenario>` JSON block from an LLM response.
pub fn parse_scenario_response(raw: &str) -> Option<ScenarioPayload> {
    let open = "<scenario>";
    let close = "</scenario>";
    let start = raw.find(open)?;
    let end = raw.find(close)?;
    if end <= start + open.len() {
        return None;
    }
    let json = raw[start + open.len()..end].trim();
    match serde_json::from_str::<ScenarioPayload>(json) {
        Ok(p) => Some(p),
        Err(e) => {
            warn!("[parse] Failed to parse <scenario> JSON: {} — input: {}…", e, &json[..json.len().min(200)]);
            None
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GmNote {
    pub kind: String,
    pub note: String,
}

/// Parse a `<gm_notes>[...]</gm_notes>` block. Returns an empty vec on any failure so callers
/// can fall back to an empty summary rather than erroring out the synthesis.
pub fn parse_gm_notes_response(raw: &str) -> Vec<GmNote> {
    let open = "<gm_notes>";
    let close = "</gm_notes>";
    let Some(start) = raw.find(open) else { return Vec::new(); };
    let Some(end) = raw.find(close) else { return Vec::new(); };
    if end <= start + open.len() { return Vec::new(); }
    let json = raw[start + open.len()..end].trim();
    match serde_json::from_str::<Vec<GmNote>>(json) {
        Ok(v) => v,
        Err(e) => {
            warn!("[parse] Failed to parse <gm_notes> JSON: {} — input: {}…", e, &json[..json.len().min(200)]);
            Vec::new()
        }
    }
}

// --- World primitive derivation parsing ---

/// Parse a `<primitives>[...]</primitives>` block. Returns an empty vec on any
/// failure so callers can show "no primitives derived" rather than erroring.
/// Naked-JSON fallback per project_llm_naked_json: if no tags, look for a trailing JSON array.
pub fn parse_primitives_response(raw: &str) -> Vec<ProposedPrimitive> {
    let open = "<primitives>";
    let close = "</primitives>";
    let json_str = if let (Some(start), Some(end)) = (raw.find(open), raw.find(close)) {
        if end > start + open.len() {
            raw[start + open.len()..end].trim().to_string()
        } else {
            return Vec::new();
        }
    } else {
        // Naked-JSON fallback
        let trimmed = raw.trim();
        if let Some(idx) = trimmed.rfind('[') {
            let candidate = trimmed[idx..].trim();
            if candidate.ends_with(']')
                && serde_json::from_str::<Vec<serde_json::Value>>(candidate).is_ok()
            {
                candidate.to_string()
            } else {
                return Vec::new();
            }
        } else {
            return Vec::new();
        }
    };

    match serde_json::from_str::<Vec<ProposedPrimitive>>(&json_str) {
        Ok(v) => v.into_iter()
            .filter(|p| matches!(p.layer.as_str(), "tonal" | "axis" | "wheel"))
            .filter(|p| !p.name.trim().is_empty() && !p.body.trim().is_empty())
            .collect(),
        Err(e) => {
            warn!("[parse] Failed to parse <primitives> JSON: {} — input: {}…",
                e, &json_str[..json_str.len().min(200)]);
            Vec::new()
        }
    }
}

/// Parse a `<primitive_decomposition>[...]</primitive_decomposition>` block.
/// Returns an empty vec if the block is missing or malformed (gracefully tolerated —
/// older responses + occasional Haiku omissions).
pub fn parse_primitive_decomposition(raw: &str) -> Vec<PrimitiveDecompositionEntry> {
    let open = "<primitive_decomposition>";
    let close = "</primitive_decomposition>";
    let Some(start) = raw.find(open) else { return Vec::new(); };
    let Some(end) = raw.find(close) else { return Vec::new(); };
    if end <= start + open.len() { return Vec::new(); }
    let json = raw[start + open.len()..end].trim();
    match serde_json::from_str::<Vec<PrimitiveDecompositionEntry>>(json) {
        Ok(v) => v.into_iter()
            .filter(|e| !e.primitive_id.trim().is_empty())
            .collect(),
        Err(e) => {
            warn!("[parse] Failed to parse <primitive_decomposition> JSON: {} — input: {}…",
                e, &json[..json.len().min(200)]);
            Vec::new()
        }
    }
}

/// Parse a `<weights>{primitive_id: delta}</weights>` block — used for free-text inference.
pub fn parse_weights_response(raw: &str) -> Option<HashMap<String, f64>> {
    let open = "<weights>";
    let close = "</weights>";
    let start = raw.find(open)?;
    let end = raw.find(close)?;
    if end <= start + open.len() {
        return None;
    }
    let json = raw[start + open.len()..end].trim();
    match serde_json::from_str::<HashMap<String, f64>>(json) {
        Ok(w) => Some(w),
        Err(e) => {
            warn!("[parse] Failed to parse <weights> JSON: {} — input: {}…", e, &json[..json.len().min(200)]);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_no_cards() {
        let (text, cards) = parse_response("Just some text with no cards.");
        assert_eq!(text, "Just some text with no cards.");
        assert!(cards.is_empty());
    }

    #[test]
    fn test_with_cards() {
        let raw = r#"Here is my response about the world.

<cards>[{"card_type": "faction", "title": "The Merchant City", "content": "A city that trades in sacred ichor.", "axis_layer": "here", "connects_to": [{"target_title": "The Wound Temple", "edge_type": "tension", "label": "trades in sacred blood"}]}]</cards>"#;
        let (text, cards) = parse_response(raw);
        assert_eq!(text, "Here is my response about the world.");
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].title, "The Merchant City");
        assert_eq!(cards[0].connects_to.len(), 1);
    }

    #[test]
    fn test_naked_json_array() {
        let raw = "Here is my response about the world.\n\n[{\"card_type\": \"theme\", \"title\": \"Test\", \"content\": \"Test content\", \"axis_layer\": \"above\", \"connects_to\": []}]";
        let (text, cards) = parse_response(raw);
        assert_eq!(text, "Here is my response about the world.");
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].title, "Test");
    }

    #[test]
    fn test_with_replaces() {
        let raw = r#"Updated info about the character.

<cards>[{"card_type": "npc", "title": "Kess", "content": "Six years old, remembers the bridge.", "axis_layer": "here", "connects_to": [], "replaces": "The Girl Who Remembers the Bridge"}]</cards>"#;
        let (text, cards) = parse_response(raw);
        assert_eq!(text, "Updated info about the character.");
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].title, "Kess");
        assert_eq!(cards[0].replaces.as_deref(), Some("The Girl Who Remembers the Bridge"));
    }

    #[test]
    fn test_without_replaces() {
        let raw = r#"New card.

<cards>[{"card_type": "faction", "title": "The Guard", "content": "City watch.", "axis_layer": "here", "connects_to": []}]</cards>"#;
        let (_, cards) = parse_response(raw);
        assert_eq!(cards.len(), 1);
        assert!(cards[0].replaces.is_none());
    }

    #[test]
    fn test_malformed_json() {
        let raw = "Some text.\n<cards>not valid json</cards>";
        let (text, cards) = parse_response(raw);
        assert_eq!(text, "Some text.");
        assert!(cards.is_empty());
    }

    // --- Propagation parser tests ---

    #[test]
    fn test_propagation_parse() {
        let raw = r#"The Founder's shift affects downstream cards.

<propagation_updates>[{"card_id": "c1", "card_title": "Keeper Vaelith", "updates": {"content_secret": "Now loyal to the Founder's new cause"}, "reasoning": "Vaelith serves the Founder"}]</propagation_updates>"#;
        let (text, updates) = parse_propagation_response(raw);
        assert_eq!(text, "The Founder's shift affects downstream cards.");
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].card_id, "c1");
        assert_eq!(updates[0].updates.get("content_secret").unwrap(), "Now loyal to the Founder's new cause");
    }

    #[test]
    fn test_propagation_malformed() {
        let raw = "Some text.\n<propagation_updates>not json</propagation_updates>";
        let (text, updates) = parse_propagation_response(raw);
        assert_eq!(text, "Some text.");
        assert!(updates.is_empty());
    }

    #[test]
    fn test_propagation_no_tags() {
        let raw = "Just some text, no updates.";
        let (text, updates) = parse_propagation_response(raw);
        assert_eq!(text, "Just some text, no updates.");
        assert!(updates.is_empty());
    }

    #[test]
    fn test_validate_strips_frozen_fields() {
        use crate::cpu::propagation::{AffectedCard, CardMutability, PropagationPlan};
        use crate::models::WorldCard;

        let plan = PropagationPlan {
            propagation_id: "p1".to_string(),
            trigger_card_id: "trigger".to_string(),
            trigger_card_title: "Trigger".to_string(),
            trigger_field: "content_secret".to_string(),
            old_value: None,
            new_value: Some("new".to_string()),
            affected_cards: vec![AffectedCard {
                card: WorldCard {
                    id: "c1".to_string(),
                    card_type: "npc".to_string(),
                    title: "Keeper".to_string(),
                    content: "surface".to_string(),
                    content_known: None,
                    content_learned: None,
                    content_secret: None,
                    learned_visible: false,
                    axis_layer: None,
                    seed_resonance: None,
                    seed_resonance_note: None,
                    source: "manual".to_string(),
                    status: "accepted".to_string(),
                    graph_x: None,
                    graph_y: None,
                    metadata_json: None,
                    is_anchor: false,
                    created_at: String::new(),
                    updated_at: String::new(),
                },
                mutability: CardMutability::SurfaceFrozen,
                mutable_fields: vec!["content_learned".to_string(), "content_secret".to_string()],
                edge_path: vec![],
                graph_distance: 1,
            }],
        };

        let mut bad_updates = HashMap::new();
        bad_updates.insert("content".to_string(), "trying to change frozen surface".to_string());
        bad_updates.insert("content_secret".to_string(), "valid change".to_string());

        let updates = vec![PropagationUpdate {
            card_id: "c1".to_string(),
            card_title: "Keeper".to_string(),
            updates: bad_updates,
            reasoning: "test".to_string(),
        }];

        let validated = validate_propagation_updates(updates, &plan);
        assert_eq!(validated.len(), 1);
        assert!(!validated[0].updates.contains_key("content")); // Frozen field stripped
        assert!(validated[0].updates.contains_key("content_secret")); // Mutable field kept
    }

    #[test]
    fn test_parse_scenario_valid() {
        let raw = r#"Here's the scenario.
<scenario>{
  "plot_seed_title": "The Wound Temple",
  "prompt": "The ritual is about to begin...",
  "options": [
    {"text": "Step forward", "weights": {"risk_taking": 0.8, "impulsive_action": 0.5}},
    {"text": "Hold back", "weights": {"cautious_conservatism": 0.7}},
    {"text": "Look for another way", "weights": {"lateral_thinking": 0.9}}
  ]
}</scenario>"#;
        let p = parse_scenario_response(raw).expect("should parse");
        assert_eq!(p.plot_seed_title.as_deref(), Some("The Wound Temple"));
        assert_eq!(p.options.len(), 3);
        assert!((p.options[0].weights["risk_taking"] - 0.8).abs() < 1e-9);
    }

    #[test]
    fn test_parse_scenario_missing_tags() {
        assert!(parse_scenario_response("just text").is_none());
    }

    #[test]
    fn test_parse_scenario_malformed_json() {
        let raw = "<scenario>{ not json }</scenario>";
        assert!(parse_scenario_response(raw).is_none());
    }

    #[test]
    fn test_parse_weights_valid() {
        let raw = "<weights>{\"risk_taking\": 0.7, \"humility\": 0.3}</weights>";
        let w = parse_weights_response(raw).expect("should parse");
        assert!((w["risk_taking"] - 0.7).abs() < 1e-9);
        assert!((w["humility"] - 0.3).abs() < 1e-9);
    }

    #[test]
    fn test_parse_weights_missing_tags() {
        assert!(parse_weights_response("no tags here").is_none());
    }

    // --- World primitive parsing tests ---

    #[test]
    fn test_parse_primitives_well_formed() {
        let raw = r#"<primitives>[
            {"layer": "tonal", "name": "Wound at the Center", "body": "The world's origin is a wound that never closed; everything radiates from it."},
            {"layer": "wheel", "name": "Trade in Sacred Blood", "body": "Power flows along trade routes carrying ichor."}
        ]</primitives>"#;
        let prims = parse_primitives_response(raw);
        assert_eq!(prims.len(), 2);
        assert_eq!(prims[0].layer, "tonal");
        assert_eq!(prims[0].name, "Wound at the Center");
        assert_eq!(prims[1].layer, "wheel");
    }

    #[test]
    fn test_parse_primitives_filters_invalid_layer() {
        let raw = r#"<primitives>[
            {"layer": "tonal", "name": "Valid", "body": "ok"},
            {"layer": "cosmology", "name": "Bogus Layer", "body": "should be filtered"}
        ]</primitives>"#;
        let prims = parse_primitives_response(raw);
        assert_eq!(prims.len(), 1);
        assert_eq!(prims[0].name, "Valid");
    }

    #[test]
    fn test_parse_primitives_filters_empty() {
        let raw = r#"<primitives>[
            {"layer": "tonal", "name": "", "body": "no name"},
            {"layer": "axis", "name": "Real", "body": "a real one"}
        ]</primitives>"#;
        let prims = parse_primitives_response(raw);
        assert_eq!(prims.len(), 1);
        assert_eq!(prims[0].name, "Real");
    }

    #[test]
    fn test_parse_primitives_naked_json_fallback() {
        let raw = "Some preamble.\n[{\"layer\": \"axis\", \"name\": \"Naked\", \"body\": \"json without tags\"}]";
        let prims = parse_primitives_response(raw);
        assert_eq!(prims.len(), 1);
        assert_eq!(prims[0].name, "Naked");
    }

    #[test]
    fn test_parse_primitives_missing_tags_no_array() {
        assert!(parse_primitives_response("just plain text, nothing").is_empty());
    }

    #[test]
    fn test_parse_primitives_malformed() {
        assert!(parse_primitives_response("<primitives>not json</primitives>").is_empty());
    }

    // --- Decomposition parsing tests ---

    #[test]
    fn test_parse_decomposition_present() {
        let raw = r#"some text
<primitive_decomposition>[{"primitive_id": "tonal-abc123", "weight": 1.0}, {"primitive_id": "wheel-xyz789", "weight": 0.5}]</primitive_decomposition>"#;
        let entries = parse_primitive_decomposition(raw);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].primitive_id, "tonal-abc123");
        assert!((entries[0].weight - 1.0).abs() < 1e-6);
        assert!((entries[1].weight - 0.5).abs() < 1e-6);
    }

    #[test]
    fn test_parse_decomposition_absent() {
        assert!(parse_primitive_decomposition("just text").is_empty());
    }

    #[test]
    fn test_parse_decomposition_malformed() {
        let raw = "<primitive_decomposition>not json</primitive_decomposition>";
        assert!(parse_primitive_decomposition(raw).is_empty());
    }

    #[test]
    fn test_enrichment_strips_decomposition_from_text() {
        let raw = r#"## Enrichment Approach

Some markdown reasoning here.

<enrichment_updates>[{"card_id":"c1","card_title":"X","updates":{"content":"y"},"reasoning":"r","change_type":"deepen"}]</enrichment_updates>

<primitive_decomposition>[{"primitive_id": "tonal-abc", "weight": 1.0}]</primitive_decomposition>"#;
        let (text, updates) = parse_enrichment_response(raw);
        assert!(!text.contains("<primitive_decomposition>"));
        assert!(!text.contains("primitive_id"));
        assert!(text.contains("Enrichment Approach"));
        assert_eq!(updates.len(), 1);
    }

    #[test]
    fn test_parse_decomposition_filters_empty_ids() {
        let raw = r#"<primitive_decomposition>[{"primitive_id": "", "weight": 1.0}, {"primitive_id": "real-id", "weight": 1.0}]</primitive_decomposition>"#;
        let entries = parse_primitive_decomposition(raw);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].primitive_id, "real-id");
    }
}
