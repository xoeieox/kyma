use crate::db::{self, DbState};
use crate::llm::{self, LlmState};
use crate::models::{SessionFlag, SessionCardTouch, WorldCard};
use crate::cpu::entities::find_entity_mentions;
use crate::cpu::graph::WorldGraph;
use crate::validation;
use log::info;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

// --- Flag generation ---

#[tauri::command]
pub fn generate_session_flags(
    session_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<SessionFlag>, String> {
    info!("[generate_session_flags] session_id={}", session_id);
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let session = db::get_session(conn, &session_id)?
        .ok_or_else(|| format!("Session {} not found", session_id))?;
    if session.status == "active" {
        return Err("Cannot generate flags for an active session — end it first".into());
    }

    // Clear previous flags and touches to make this idempotent
    db::delete_session_flags(conn, &session_id)?;
    db::delete_session_card_touches(conn, &session_id)?;

    let entries = db::list_session_entries(conn, &session_id)?;
    let cards = db::list_world_cards(conn)?;
    let edges = db::list_world_edges(conn)?;
    let accepted: Vec<WorldCard> = cards.iter().filter(|c| c.status == "accepted").cloned().collect();
    let graph = WorldGraph::from_data(&accepted, &edges);

    let now = chrono::Utc::now().to_rfc3339();
    let mut flags: Vec<SessionFlag> = Vec::new();

    // Record card touches from entity mentions across all entries
    let mut touched_card_ids: HashSet<String> = HashSet::new();
    for entry in &entries {
        let mentions = find_entity_mentions(&entry.content, &accepted);
        for m in &mentions {
            touched_card_ids.insert(m.card_id.clone());
            // Record the touch
            let touch = SessionCardTouch {
                id: uuid::Uuid::new_v4().to_string(),
                session_id: session_id.clone(),
                card_id: m.card_id.clone(),
                touch_type: "mentioned".to_string(),
                entry_id: Some(entry.id.clone()),
                created_at: now.clone(),
            };
            let _ = db::insert_card_touch(conn, &touch);
        }
    }

    // Flag 1: New entity detection — capitalized phrases not matching any card
    let card_titles_lower: HashSet<String> = accepted.iter()
        .map(|c| c.title.to_lowercase())
        .collect();

    for entry in &entries {
        let potential_entities = extract_capitalized_phrases(&entry.content);
        for entity in potential_entities {
            let entity_lower = entity.to_lowercase();
            // Check it doesn't match any existing card (exact or fuzzy)
            if card_titles_lower.contains(&entity_lower) {
                continue;
            }
            let mentions = find_entity_mentions(&entity, &accepted);
            if !mentions.is_empty() {
                continue;
            }
            // Check we haven't already flagged this entity name
            if flags.iter().any(|f| f.title.to_lowercase() == entity_lower) {
                continue;
            }
            flags.push(SessionFlag {
                id: uuid::Uuid::new_v4().to_string(),
                session_id: session_id.clone(),
                flag_type: "new_entity".to_string(),
                title: entity.clone(),
                description: format!("\"{}\" was mentioned but has no world card.", entity),
                reference_entry_id: Some(entry.id.clone()),
                reference_card_id: None,
                resolution: "pending".to_string(),
                resolved_card_id: None,
                created_at: now.clone(),
            });
        }
    }

    // Flag 2: Isolated cards touched this session
    for card_id in &touched_card_ids {
        let degree = graph.degree(card_id);
        if degree == 0 {
            if let Some(card) = accepted.iter().find(|c| &c.id == card_id) {
                flags.push(SessionFlag {
                    id: uuid::Uuid::new_v4().to_string(),
                    session_id: session_id.clone(),
                    flag_type: "isolated_card".to_string(),
                    title: format!("{} is disconnected", card.title),
                    description: format!("\"{}\" was mentioned this session but has no connections to other cards.", card.title),
                    reference_entry_id: None,
                    reference_card_id: Some(card.id.clone()),
                    resolution: "pending".to_string(),
                    resolved_card_id: None,
                    created_at: now.clone(),
                });
            }
        }
    }

    // Flag 3: Unmentioned locations — location cards never touched in any session
    let untouched_locations = db::cards_never_touched(conn, Some("location"))?;
    for card_id in untouched_locations {
        if let Some(card) = accepted.iter().find(|c| c.id == card_id) {
            flags.push(SessionFlag {
                id: uuid::Uuid::new_v4().to_string(),
                session_id: session_id.clone(),
                flag_type: "unmentioned_location".to_string(),
                title: format!("{} hasn't appeared in play", card.title),
                description: format!("Location card \"{}\" has never been mentioned in any session.", card.title),
                reference_entry_id: None,
                reference_card_id: Some(card.id.clone()),
                resolution: "pending".to_string(),
                resolved_card_id: None,
                created_at: now.clone(),
            });
        }
    }

    // Flag 4: Tension shifts — entries tagged tension_escalated that mention cards with tension edges
    for entry in &entries {
        if entry.tag != "tension_escalated" {
            continue;
        }
        let mentions = find_entity_mentions(&entry.content, &accepted);
        for m in &mentions {
            // Check if this card has tension edges
            let card_edges = db::list_edges_for_card(conn, &m.card_id)?;
            let tension_edges: Vec<_> = card_edges.iter()
                .filter(|e| e.edge_type == "tension")
                .collect();
            if !tension_edges.is_empty() {
                let connected_titles: Vec<String> = tension_edges.iter()
                    .filter_map(|e| {
                        let other_id = if e.source_id == m.card_id { &e.target_id } else { &e.source_id };
                        accepted.iter().find(|c| c.id == *other_id).map(|c| c.title.clone())
                    })
                    .collect();
                flags.push(SessionFlag {
                    id: uuid::Uuid::new_v4().to_string(),
                    session_id: session_id.clone(),
                    flag_type: "tension_shift".to_string(),
                    title: format!("Tension escalated around {}", m.card_title),
                    description: format!(
                        "Tension was escalated involving \"{}\", which has tension relationships with: {}",
                        m.card_title,
                        connected_titles.join(", ")
                    ),
                    reference_entry_id: Some(entry.id.clone()),
                    reference_card_id: Some(m.card_id.clone()),
                    resolution: "pending".to_string(),
                    resolved_card_id: None,
                    created_at: now.clone(),
                });
            }
        }
    }

    // Insert all flags
    for flag in &flags {
        db::insert_session_flag(conn, flag)?;
    }

    Ok(flags)
}

/// Extract capitalized phrases from text that might be entity names.
/// Simple heuristic: sequences of capitalized words (excluding sentence starts).
fn extract_capitalized_phrases(text: &str) -> Vec<String> {
    let mut phrases: Vec<String> = Vec::new();
    let sentences: Vec<&str> = text.split(|c: char| c == '.' || c == '!' || c == '?').collect();

    for sentence in sentences {
        let words: Vec<&str> = sentence.split_whitespace().collect();
        let mut i = 0;
        while i < words.len() {
            let word = words[i];
            // Skip the first word of a sentence (always capitalized)
            if i == 0 {
                i += 1;
                continue;
            }
            // Skip very short words or words that are all caps (acronyms)
            let clean = word.trim_matches(|c: char| !c.is_alphanumeric());
            if clean.len() < 2 {
                i += 1;
                continue;
            }
            // Check if word starts with uppercase
            if clean.chars().next().map(|c| c.is_uppercase()).unwrap_or(false) {
                // Collect consecutive capitalized words
                let start = i;
                while i < words.len() {
                    let w = words[i].trim_matches(|c: char| !c.is_alphanumeric());
                    if w.is_empty() || !w.chars().next().map(|c| c.is_uppercase()).unwrap_or(false) {
                        break;
                    }
                    i += 1;
                }
                let phrase: String = words[start..i].iter()
                    .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
                    .collect::<Vec<_>>()
                    .join(" ");
                if phrase.len() >= 2 && !is_common_word(&phrase) {
                    phrases.push(phrase);
                }
                continue;
            }
            i += 1;
        }
    }

    phrases.sort();
    phrases.dedup();
    phrases
}

fn is_common_word(word: &str) -> bool {
    matches!(word.to_lowercase().as_str(),
        "the" | "this" | "that" | "these" | "those" | "they" | "them" | "there" |
        "their" | "then" | "than" | "also" | "just" | "very" | "much" | "many" |
        "some" | "each" | "every" | "both" | "more" | "most" | "other" | "another" |
        "such" | "only" | "even" | "still" | "well" | "back" | "here" |
        "however" | "although" | "because" | "since" | "while" | "after" | "before" |
        "during" | "between" | "through" | "where" | "when" | "what" | "which" | "who"
    )
}

// --- Flag CRUD ---

#[tauri::command]
pub fn list_session_flags(
    session_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<SessionFlag>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_session_flags(conn, &session_id)
}

#[tauri::command]
pub fn resolve_flag(
    flag_id: String,
    resolution: String,
    card_type: Option<String>,
    card_title: Option<String>,
    card_content: Option<String>,
    axis_layer: Option<String>,
    db_state: tauri::State<'_, DbState>,
) -> Result<SessionFlag, String> {
    info!("[resolve_flag] flag_id={}, resolution={}", flag_id, resolution);
    validation::validate_flag_resolution(&resolution)?;

    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let flag = db::get_session_flag(conn, &flag_id)?
        .ok_or_else(|| format!("Flag {} not found", flag_id))?;

    let mut resolved_card_id: Option<String> = None;

    // If accepting and card data provided, create a new world card
    if resolution == "accepted" {
        if let (Some(ct), Some(title), Some(content)) = (card_type.as_ref(), card_title.as_ref(), card_content.as_ref()) {
            validation::validate_card_type(ct)?;
            validation::validate_axis_layer(axis_layer.as_deref())?;
            let now = chrono::Utc::now().to_rfc3339();
            let card = WorldCard {
                id: uuid::Uuid::new_v4().to_string(),
                card_type: ct.clone(),
                title: title.clone(),
                content: content.clone(),
                content_known: None,
                content_learned: None,
                content_secret: None,
                learned_visible: false,
                axis_layer,
                seed_resonance: None,
                seed_resonance_note: None,
                source: "session".to_string(),
                status: "accepted".to_string(),
                graph_x: None,
                graph_y: None,
                metadata_json: None,
                is_anchor: false,
                created_at: now.clone(),
                updated_at: now.clone(),
            };
            db::insert_world_card(conn, &card)?;

            // Record as a card touch
            let touch = SessionCardTouch {
                id: uuid::Uuid::new_v4().to_string(),
                session_id: flag.session_id.clone(),
                card_id: card.id.clone(),
                touch_type: "created".to_string(),
                entry_id: flag.reference_entry_id.clone(),
                created_at: now,
            };
            let _ = db::insert_card_touch(conn, &touch);

            resolved_card_id = Some(card.id);
        }
    }

    db::update_flag_resolution(conn, &flag_id, &resolution, resolved_card_id.as_deref())?;

    db::get_session_flag(conn, &flag_id)?
        .ok_or("Flag not found after update".into())
}

// --- Session summary (LLM) ---

#[tauri::command]
pub async fn generate_session_summary(
    session_id: String,
    db_state: tauri::State<'_, DbState>,
    llm_state: tauri::State<'_, LlmState>,
) -> Result<String, String> {
    info!("[generate_session_summary] session_id={}", session_id);

    // Gather entries while holding the lock, then release
    let entries_text = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;
        let entries = db::list_session_entries(conn, &session_id)?;
        if entries.is_empty() {
            return Err("No entries to summarize".into());
        }
        entries.iter().map(|e| {
            let tag = if e.tag == "note" { String::new() } else { format!(" [{}]", e.tag) };
            format!("[{}]{} {}", e.created_at, tag, e.content)
        }).collect::<Vec<_>>().join("\n")
    };

    let config = {
        let cfg = llm_state.config.lock().map_err(|e| e.to_string())?;
        cfg.clone().ok_or("No API key configured — set ANTHROPIC_API_KEY in .env")?
    };

    let system_prompt = llm::prompts::session_summary_prompt().to_string();
    let messages = vec![llm::anthropic::ApiMessage {
        role: "user".to_string(),
        content: format!("Here are the session entries:\n\n{}", entries_text),
    }];

    let summary = llm::call(&llm_state.client, &config, &system_prompt, messages).await?;

    // Save the summary
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::update_session_summary(conn, &session_id, &summary)?;

    Ok(summary)
}

// --- Thread surfacing (CPU) ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SurfacedThread {
    pub title: String,
    pub description: String,
    pub thread_type: String, // "recently_touched", "untouched_faction", "seed_divergence", "unresolved_tension"
    pub related_card_ids: Vec<String>,
    pub weight: f64,
}

#[tauri::command]
pub fn surface_threads(
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<SurfacedThread>, String> {
    let campaign_id = db_state.campaign_id.lock().map_err(|e| e.to_string())?
        .clone()
        .ok_or("No campaign is open")?;
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let cards = db::list_world_cards(conn)?;
    let sessions = db::list_sessions(conn, &campaign_id)?;
    let accepted: Vec<&WorldCard> = cards.iter().filter(|c| c.status == "accepted").collect();

    let mut threads: Vec<SurfacedThread> = Vec::new();

    // 1. Untouched factions
    let untouched_factions = db::cards_never_touched(conn, Some("faction"))?;
    for card_id in &untouched_factions {
        if let Some(card) = accepted.iter().find(|c| c.id == *card_id) {
            threads.push(SurfacedThread {
                title: format!("{} hasn't appeared in play", card.title),
                description: format!("Faction \"{}\" has never been mentioned in any session. What are they doing while the story unfolds elsewhere?", card.title),
                thread_type: "untouched_faction".to_string(),
                related_card_ids: vec![card_id.clone()],
                weight: 0.7,
            });
        }
    }

    // 2. Seed divergence — low resonance cards that were recently touched
    if !sessions.is_empty() {
        let recent_session_ids: Vec<&str> = sessions.iter()
            .take(2) // most recent 2 sessions (already sorted DESC)
            .map(|s| s.id.as_str())
            .collect();

        let mut recently_touched: HashSet<String> = HashSet::new();
        for sid in &recent_session_ids {
            let touches = db::list_card_touches_for_session(conn, sid)?;
            for t in touches {
                recently_touched.insert(t.card_id);
            }
        }

        for card_id in &recently_touched {
            if let Some(card) = accepted.iter().find(|c| c.id == *card_id) {
                if let Some(res) = card.seed_resonance {
                    if res < 0.2 {
                        threads.push(SurfacedThread {
                            title: format!("{} is pulling away from the center", card.title),
                            description: format!("\"{}\" has low seed resonance ({:.1}) and was active in recent sessions. Play is exploring the edges of the world.", card.title, res),
                            thread_type: "seed_divergence".to_string(),
                            related_card_ids: vec![card_id.clone()],
                            weight: 0.5,
                        });
                    }
                }
            }
        }

        // 3. Recently touched with unresolved tensions
        for card_id in &recently_touched {
            let card_edges = db::list_edges_for_card(conn, card_id)?;
            let tension_edges: Vec<_> = card_edges.iter().filter(|e| e.edge_type == "tension").collect();
            if !tension_edges.is_empty() {
                if let Some(card) = accepted.iter().find(|c| c.id == *card_id) {
                    let tension_targets: Vec<String> = tension_edges.iter()
                        .filter_map(|e| {
                            let other = if e.source_id == *card_id { &e.target_id } else { &e.source_id };
                            accepted.iter().find(|c| c.id == *other).map(|c| c.title.clone())
                        })
                        .collect();
                    if !tension_targets.is_empty() {
                        threads.push(SurfacedThread {
                            title: format!("Active tensions around {}", card.title),
                            description: format!("\"{}\" was active recently and has tension relationships with: {}. Where is this heading?", card.title, tension_targets.join(", ")),
                            thread_type: "unresolved_tension".to_string(),
                            related_card_ids: std::iter::once(card_id.clone())
                                .chain(tension_edges.iter().map(|e| {
                                    if e.source_id == *card_id { e.target_id.clone() } else { e.source_id.clone() }
                                }))
                                .collect(),
                            weight: 0.8,
                        });
                    }
                }
            }
        }
    }

    // 4. Untouched locations
    let untouched_locations = db::cards_never_touched(conn, Some("location"))?;
    for card_id in untouched_locations.iter().take(3) {
        if let Some(card) = accepted.iter().find(|c| c.id == *card_id) {
            threads.push(SurfacedThread {
                title: format!("{} awaits", card.title),
                description: format!("Location \"{}\" exists in the world but hasn't appeared in play yet.", card.title),
                thread_type: "untouched_location".to_string(),
                related_card_ids: vec![card_id.clone()],
                weight: 0.4,
            });
        }
    }

    // Sort by weight descending
    threads.sort_by(|a, b| b.weight.partial_cmp(&a.weight).unwrap_or(std::cmp::Ordering::Equal));

    Ok(threads)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_capitalized_mid_sentence() {
        let phrases = extract_capitalized_phrases("The party traveled to the Northern Reach by noon.");
        assert!(phrases.contains(&"Northern Reach".to_string()));
    }

    #[test]
    fn test_extract_capitalized_skips_sentence_start() {
        // "The" at the start of a sentence should not be extracted
        let phrases = extract_capitalized_phrases("The road was long.");
        assert!(phrases.is_empty());
    }

    #[test]
    fn test_extract_capitalized_multiple() {
        let phrases = extract_capitalized_phrases("We met Captain Thorne near the Iron Gate yesterday.");
        assert!(phrases.contains(&"Captain Thorne".to_string()));
        assert!(phrases.contains(&"Iron Gate".to_string()));
    }

    #[test]
    fn test_extract_capitalized_common_words_filtered() {
        let phrases = extract_capitalized_phrases("I went However the path was blocked.");
        // "However" is a common word and should be filtered
        assert!(!phrases.iter().any(|p| p.to_lowercase() == "however"));
    }

    #[test]
    fn test_extract_capitalized_single_word() {
        let phrases = extract_capitalized_phrases("The merchant sold us Dreamwine for three gold.");
        assert!(phrases.contains(&"Dreamwine".to_string()));
    }

    #[test]
    fn test_extract_capitalized_deduplicates() {
        let phrases = extract_capitalized_phrases("We saw the Iron Gate. Then we passed the Iron Gate again.");
        let count = phrases.iter().filter(|p| *p == "Iron Gate").count();
        assert_eq!(count, 1);
    }

    #[test]
    fn test_is_common_word() {
        assert!(is_common_word("However"));
        assert!(is_common_word("Because"));
        assert!(!is_common_word("Thorne"));
        assert!(!is_common_word("Dreamwine"));
    }
}
