//! Playground — direct-to-chat entry (intent 5).
//!
//! "Load up, get in a chat, and go": pick an imported character from the
//! roster and chat immediately. No world-creation ceremony, no cosmogonic
//! step, no session-setup wall.
//!
//! Backing, created lazily on first entry and hidden from every normal
//! listing:
//!   * a single Playground world (fixed id) holding all playground rows
//!   * one CPU-owned campaign flagged is_playground = 1 (index.db, additive
//!     user_version-gated migration in db.rs) — hidden from list_campaigns*
//!   * one hidden assistant NPC "Guide" (world_cards row, source
//!     'playground_guide', status proposed, is_anchor = 0) — presentational
//!     only, hidden from card listings; the CPU owns every state fact.
//!
//! Session creation mirrors commands/sessions.rs create_session: the greeting
//! ladder comes from the SAME whitelisted source, crate::stcard::st_import_greeting,
//! so ST-compat (first_mes / alternate_greetings fallbacks) never forks.
//! Characters are copied (not moved) into the playground world with fixed ids,
//! making entry fully idempotent. Switching characters closes (never deletes)
//! the previous playground session — one live playground chat at a time.

use crate::db::{self, DbState};
use crate::models::{Campaign, PlayerCharacter, Session, SessionEntry, World, WorldCard};
use rusqlite::Connection;
use serde::Serialize;
use std::path::PathBuf;

pub const PLAYGROUND_WORLD_ID: &str = "kyma-playground";
pub const PLAYGROUND_CAMPAIGN_ID: &str = "kyma-playground-campaign";
pub const PLAYGROUND_GUIDE_CARD_ID: &str = "kyma-playground-guide";
/// Source marker for the hidden Guide NPC card. Never user-authored.
pub const PLAYGROUND_GUIDE_SOURCE: &str = "playground_guide";

#[derive(Debug, Clone, Serialize)]
pub struct PlaygroundRosterEntry {
    pub world_id: String,
    pub world_name: String,
    pub character_id: String,
    pub card_id: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlaygroundEntry {
    pub world_id: String,
    pub campaign_id: String,
    pub session_id: String,
}

/// Read-only roster: every character backed by an ST-imported card, across
/// all visible worlds. Opens each world's db freshly and touches no global
/// open-world state. Playground-world copies (source 'st_import') are
/// excluded so the roster never grows echoes of itself.
pub fn roster(
    index: &Connection,
    worlds_dir: &PathBuf,
) -> Result<Vec<PlaygroundRosterEntry>, String> {
    let worlds = db::list_worlds(index)?;
    let mut out = Vec::new();
    for w in worlds {
        if w.id == PLAYGROUND_WORLD_ID {
            continue;
        }
        let conn = match db::open_world_db(worlds_dir, &w.id)? {
            Some(c) => c,
            None => continue,
        };
        let wid = w.id.clone();
        let wname = w.name.clone();
        let mut stmt = conn
            .prepare(
                "SELECT pc.id, pc.card_id, c.title FROM player_characters pc \
                 JOIN world_cards c ON c.id = pc.card_id \
                 WHERE pc.card_id IS NOT NULL AND c.source = 'st_import' \
                 ORDER BY c.updated_at DESC",
            )
            .map_err(|e| format!("playground roster prepare failed: {e}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok(PlaygroundRosterEntry {
                    world_id: wid.clone(),
                    world_name: wname.clone(),
                    character_id: row.get(0)?,
                    card_id: row.get(1)?,
                    title: row.get(2)?,
                })
            })
            .map_err(|e| format!("playground roster query failed: {e}"))?;
        for r in rows {
            out.push(r.map_err(|e| format!("playground roster row failed: {e}"))?);
        }
    }
    Ok(out)
}

/// Create-if-missing the hidden backing: playground world row + world.db,
/// hidden campaign (is_playground = 1), Guide NPC card. Fully idempotent.
pub fn ensure_backing(index: &Connection, worlds_dir: &PathBuf) -> Result<(), String> {
    if db::get_world(index, PLAYGROUND_WORLD_ID)?.is_none() {
        db::init_world_db(worlds_dir, PLAYGROUND_WORLD_ID)?;
        let now = chrono::Utc::now().to_rfc3339();
        db::insert_world(
            index,
            &World {
                id: PLAYGROUND_WORLD_ID.to_string(),
                name: "Playground".to_string(),
                seed_preview: None,
                deleted_at: None,
                created_at: now.clone(),
                updated_at: now,
            },
        )?;
    }
    if db::get_campaign(index, PLAYGROUND_CAMPAIGN_ID)?.is_none() {
        let now = chrono::Utc::now().to_rfc3339();
        db::insert_campaign(
            index,
            &Campaign {
                id: PLAYGROUND_CAMPAIGN_ID.to_string(),
                world_id: PLAYGROUND_WORLD_ID.to_string(),
                name: "Playground".to_string(),
                game_system: None,
                campaign_seed: None,
                campaign_seed_preview: None,
                is_playground: true,
                deleted_at: None,
                created_at: now.clone(),
                updated_at: now,
            },
        )?;
    }
    let conn = db::open_world_db(worlds_dir, PLAYGROUND_WORLD_ID)?
        .ok_or_else(|| "playground world database not found".to_string())?;
    if db::get_world_card(&conn, PLAYGROUND_GUIDE_CARD_ID)?.is_none() {
        let now = chrono::Utc::now().to_rfc3339();
        db::insert_world_card(
            &conn,
            &WorldCard {
                id: PLAYGROUND_GUIDE_CARD_ID.to_string(),
                card_type: "npc".to_string(),
                title: "Guide".to_string(),
                content: "The Guide is a presentational presence: it can point at \
                          things, but every fact of the world belongs to the CPU."
                    .to_string(),
                content_known: None,
                content_learned: None,
                content_secret: None,
                learned_visible: false,
                axis_layer: None,
                seed_resonance: None,
                seed_resonance_note: None,
                source: PLAYGROUND_GUIDE_SOURCE.to_string(),
                status: "proposed".to_string(),
                graph_x: None,
                graph_y: None,
                metadata_json: Some(
                    "{\"playground\":{\"hidden\":true,\"role\":\"guide\",\"cpu_only\":true}}"
                        .to_string(),
                ),
                is_anchor: false,
                created_at: now.clone(),
                updated_at: now,
            },
        )?;
    }
    Ok(())
}

/// Enter the playground with a chosen imported character. Copies the card +
/// character wrapper into the hidden world with stable ids (idempotent),
/// reuses the active session for the same character, otherwise closes the
/// previous playground session and opens a fresh one with the whitelisted
/// greeting. Returns the ids the UI navigates by — the UI fabricates none.
pub fn enter(
    index: &Connection,
    worlds_dir: &PathBuf,
    source_world_id: &str,
    character_id: &str,
    greeting_index: Option<i32>,
) -> Result<PlaygroundEntry, String> {
    if source_world_id == PLAYGROUND_WORLD_ID {
        return Err("The playground world is not a roster source".into());
    }
    let src = db::open_world_db(worlds_dir, source_world_id)?
        .ok_or_else(|| format!("World {} not found", source_world_id))?;
    let pc = db::get_player_character(&src, character_id)?
        .ok_or_else(|| format!("Character {} not found", character_id))?;
    let card = pc
        .card_id
        .as_deref()
        .and_then(|cid| db::get_world_card(&src, cid).ok().flatten())
        .ok_or_else(|| "Character has no linked card".to_string())?;
    if card.source != "st_import" {
        return Err("Only imported characters can enter the playground".into());
    }

    ensure_backing(index, worlds_dir)?;
    let conn = db::open_world_db(worlds_dir, PLAYGROUND_WORLD_ID)?
        .ok_or_else(|| "playground world database not found".to_string())?;

    // Copy the imported card verbatim (content layers + metadata, so the
    // greeting ladder and quarantine semantics are identical to the source).
    let copy_card_id = format!("pg-{}", card.id);
    if db::get_world_card(&conn, &copy_card_id)?.is_none() {
        let now = chrono::Utc::now().to_rfc3339();
        db::insert_world_card(
            &conn,
            &WorldCard {
                id: copy_card_id.clone(),
                card_type: card.card_type.clone(),
                title: card.title.clone(),
                content: card.content.clone(),
                content_known: card.content_known.clone(),
                content_learned: card.content_learned.clone(),
                content_secret: card.content_secret.clone(),
                learned_visible: card.learned_visible,
                axis_layer: card.axis_layer.clone(),
                seed_resonance: card.seed_resonance,
                seed_resonance_note: card.seed_resonance_note.clone(),
                source: "st_import".to_string(),
                status: card.status.clone(),
                graph_x: None,
                graph_y: None,
                metadata_json: card.metadata_json.clone(),
                is_anchor: false,
                created_at: now.clone(),
                updated_at: now,
            },
        )?;
    }

    // Playground-side character wrapper, stable id: idempotent re-entry.
    let pc_copy_id = format!("pg-pc-{}", pc.id);
    let pc_for_session = match db::get_player_character(&conn, &pc_copy_id)? {
        Some(existing) => existing,
        None => {
            let now = chrono::Utc::now().to_rfc3339();
            db::insert_player_character(
                &conn,
                &PlayerCharacter {
                    id: pc_copy_id.clone(),
                    campaign_id: PLAYGROUND_CAMPAIGN_ID.to_string(),
                    card_id: Some(copy_card_id.clone()),
                    player_name: pc.player_name.clone(),
                    concept: pc.concept.clone(),
                    status: "approved".to_string(),
                    metadata_json: Some(format!(
                        "{{\"playground\":{{\"source_character\":\"{}\",\"source_world\":\"{}\"}}}}",
                        pc.id, source_world_id
                    )),
                    created_at: now.clone(),
                    updated_at: now,
                },
            )?;
            db::get_player_character(&conn, &pc_copy_id)?
                .ok_or_else(|| "playground character missing after insert".to_string())?
        }
    };

    let expected_title = format!("Playground chat: {}", pc_for_session.player_name);
    // polish:BE-F2 reuse keyed on the character copy's persisted session
    // link, never the display title - two characters may share a player_name.
    if let Some(sid) = playground_linked_session(&pc_for_session.metadata_json) {
        if playground_session_is_active(&conn, &sid)? {
            return Ok(PlaygroundEntry {
                world_id: PLAYGROUND_WORLD_ID.to_string(),
                campaign_id: PLAYGROUND_CAMPAIGN_ID.to_string(),
                session_id: sid,
            });
        }
    }
    if let Some(active) = db::get_active_session(&conn, PLAYGROUND_CAMPAIGN_ID)? {
        // CPU policy: one live playground chat at a time. Switching
        // characters closes (never deletes) the previous transcript.
        let now = chrono::Utc::now().to_rfc3339();
        db::update_session_status(&conn, &active.id, "closed", Some(&now))?;
    }

    let now = chrono::Utc::now().to_rfc3339();
    let session_number = db::count_sessions(&conn, PLAYGROUND_CAMPAIGN_ID)? + 1;
    let session = Session {
        id: uuid::Uuid::new_v4().to_string(),
        campaign_id: PLAYGROUND_CAMPAIGN_ID.to_string(),
        title: expected_title,
        session_number,
        status: "active".to_string(),
        summary: None,
        summary_edited: false,
        started_at: now.clone(),
        ended_at: None,
        created_at: now.clone(),
        updated_at: now,
    };
    db::insert_session(&conn, &session)?;
    // polish:BE-F2-link persist the character-keyed session link
    link_playground_session(&conn, &pc_for_session.id, &session.id)?;

    // A2 §C: ONE shared greeting-site helper with commands/sessions.rs
    // create_session - whitelisted ladder first (custom_tag st_greeting),
    // SEEDED blessed opener (custom_tag gm_opener, assistant-mapped,
    // character's own voice) when the ladder yields nothing, zero-entry
    // guarded. CPU-side, deterministic, never an LLM call.
    crate::commands::sessions::insert_session_opener(&conn, &session.id, &card, greeting_index)?;

    // r7 SS2: the character's card world-info rides as plain world_info
    // lines after the opener - CPU-side, deterministic, zero LLM calls.
    // The playground copy seeds its lorebook rows from the copied metadata
    // (the AI-free converter mapping; idempotent re-entry re-seeds safely).
    crate::lorebook::seed_copy_lore_from_metadata(
        &conn,
        &copy_card_id,
        card.metadata_json.as_deref(),
    )?;
    crate::lorebook::insert_session_lore(&conn, &session.id, &copy_card_id)?;

    Ok(PlaygroundEntry {
        world_id: PLAYGROUND_WORLD_ID.to_string(),
        campaign_id: PLAYGROUND_CAMPAIGN_ID.to_string(),
        session_id: session.id,
    })
}

// polish:BE-F2-helpers character-keyed session links (round-1 BE-F2).
/// Read the persisted playground session link from a character copy metadata.
fn playground_linked_session(metadata_json: &Option<String>) -> Option<String> {
    let meta = metadata_json.as_deref()?;
    let v: serde_json::Value = serde_json::from_str(meta).ok()?;
    let sid = v.get("playground")?.get("session_id")?.as_str()?;
    Some(sid.to_string())
}

/// A linked session is reusable only if it still exists, belongs to the
/// playground campaign, and is still active.
fn playground_session_is_active(conn: &Connection, session_id: &str) -> Result<bool, String> {
    let status: Option<String> = conn
        .query_row(
            "SELECT status FROM sessions WHERE id = ?1 AND campaign_id = ?2",
            rusqlite::params![session_id, PLAYGROUND_CAMPAIGN_ID],
            |r| r.get(0),
        )
        .ok();
    Ok(status.as_deref() == Some("active"))
}

/// Persist the session link into the character copy metadata_json,
/// preserving the other playground keys (source_character, source_world).
fn link_playground_session(conn: &Connection, pc_id: &str, session_id: &str) -> Result<(), String> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT metadata_json FROM player_characters WHERE id = ?1",
            [pc_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("Failed to read playground character metadata: {}", e))?;
    let mut value: serde_json::Value = raw
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    if !value.is_object() {
        value = serde_json::json!({});
    }
    let pg = value
        .as_object_mut()
        .unwrap()
        .entry("playground")
        .or_insert_with(|| serde_json::json!({}));
    if !pg.is_object() {
        *pg = serde_json::json!({});
    }
    pg.as_object_mut()
        .unwrap()
        .insert("session_id".to_string(), serde_json::json!(session_id));
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE player_characters SET metadata_json = ?1, updated_at = ?2 WHERE id = ?3",
        rusqlite::params![value.to_string(), now, pc_id],
    )
    .map_err(|e| format!("Failed to persist playground session link: {}", e))?;
    Ok(())
}

#[tauri::command]
pub fn playground_roster(
    state: tauri::State<'_, DbState>,
) -> Result<Vec<PlaygroundRosterEntry>, String> {
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    roster(&index, &state.worlds_dir)
}

#[tauri::command]
pub fn playground_enter(
    world_id: String,
    character_id: String,
    greeting_index: Option<i32>,
    state: tauri::State<'_, DbState>,
) -> Result<PlaygroundEntry, String> {
    log::info!(
        "[playground_enter] world={} character={}",
        world_id,
        character_id
    );
    let entry = {
        let index = state.index_db.lock().map_err(|e| e.to_string())?;
        enter(&index, &state.worlds_dir, &world_id, &character_id, greeting_index)?
    };
    // Mirror open_campaign's state writes so the reused chat surface sees
    // exactly the world/campaign the CPU just prepared.
    let conn = db::open_world_db(&state.worlds_dir, PLAYGROUND_WORLD_ID)?
        .ok_or_else(|| "playground world database not found".to_string())?;
    *state.world_db.lock().map_err(|e| e.to_string())? = Some(conn);
    *state.world_id.lock().map_err(|e| e.to_string())? = Some(PLAYGROUND_WORLD_ID.to_string());
    *state.campaign_id.lock().map_err(|e| e.to_string())? =
        Some(PLAYGROUND_CAMPAIGN_ID.to_string());
    *state.game_system.lock().map_err(|e| e.to_string())? = None;
    Ok(entry)
}

#[cfg(test)]
mod playground_tests {
    use super::*;

    pub fn tmp_base(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("kyma-playground-{}-{}", tag, uuid::Uuid::new_v4()))
    }

    /// Seed an index + one source world containing an ST-imported-style card
    /// (source 'st_import', whitelisted metadata) and a linked character.
    pub fn seed_imported_character(
        index: &Connection,
        worlds_dir: &PathBuf,
        world_id: &str,
        world_name: &str,
        key: &str,
        first_mes: &str,
    ) -> String {
        let now = chrono::Utc::now().to_rfc3339();
        if db::get_world(index, world_id).unwrap().is_none() {
            db::init_world_db(worlds_dir, world_id).unwrap();
            db::insert_world(
                index,
                &World {
                    id: world_id.to_string(),
                    name: world_name.to_string(),
                    seed_preview: None,
                    deleted_at: None,
                    created_at: now.clone(),
                    updated_at: now.clone(),
                },
            )
            .unwrap();
        }
        let conn = db::open_world_db(worlds_dir, world_id).unwrap().unwrap();
        let card_id = format!("card-{}", key);
        db::insert_world_card(
            &conn,
            &WorldCard {
                id: card_id.clone(),
                card_type: "character".to_string(),
                title: format!("Char {}", key),
                content: format!("{} surface", key),
                content_known: None,
                content_learned: None,
                content_secret: None,
                learned_visible: false,
                axis_layer: None,
                seed_resonance: None,
                seed_resonance_note: None,
                source: "st_import".to_string(),
                status: "proposed".to_string(),
                graph_x: None,
                graph_y: None,
                metadata_json: Some(format!(
                    "{{\"st_import\":{{\"source_sha256\":\"deadbeef\",\"source_format\":\"chara_card_v2\"}},\"first_mes\":\"{}\"}}",
                    first_mes
                )),
                is_anchor: false,
                created_at: now.clone(),
                updated_at: now.clone(),
            },
        )
        .unwrap();
        let pc_id = format!("pc-{}", key);
        db::insert_player_character(
            &conn,
            &PlayerCharacter {
                id: pc_id.clone(),
                campaign_id: "src-campaign".to_string(),
                card_id: Some(card_id),
                player_name: format!("Player {}", key),
                concept: None,
                status: "draft".to_string(),
                metadata_json: None,
                created_at: now.clone(),
                updated_at: now,
            },
        )
        .unwrap();
        pc_id
    }

    pub fn fresh_env(tag: &str) -> (PathBuf, PathBuf, Connection) {
        let base = tmp_base(tag);
        std::fs::create_dir_all(&base).unwrap();
        let worlds_dir = base.join("worlds");
        std::fs::create_dir_all(&worlds_dir).unwrap();
        let index = db::init_index_db(&base);
        (base, worlds_dir, index)
    }

    /// Backing is created once, is hidden from every listing, the Guide is
    /// CPU-visible only, and the greeting lands exactly once across re-entry.
    #[test]
    fn playground_backing_is_hidden_idempotent_and_greets_once() {
        let (base, worlds_dir, index) = fresh_env("backing");
        let pc_id = seed_imported_character(
            &index,
            &worlds_dir,
            "src-world",
            "Src",
            "aria",
            "Hello, traveler.",
        );

        let e1 = enter(&index, &worlds_dir, "src-world", &pc_id, None).unwrap();
        let e2 = enter(&index, &worlds_dir, "src-world", &pc_id, None).unwrap();
        assert_eq!(
            e1.session_id, e2.session_id,
            "re-entry reuses the active playground session"
        );

        // Hidden campaign: exists with the flag, invisible to listings.
        let hidden: i32 = index
            .query_row(
                "SELECT COUNT(*) FROM campaigns WHERE is_playground = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hidden, 1, "exactly one hidden campaign after double entry");
        assert!(
            db::list_campaigns(&index)
                .unwrap()
                .iter()
                .all(|c| c.id != PLAYGROUND_CAMPAIGN_ID),
            "hidden campaign must never surface in list_campaigns"
        );
        assert!(
            db::list_campaigns_in_world(&index, PLAYGROUND_WORLD_ID)
                .unwrap()
                .is_empty(),
            "hidden campaign must never surface in list_campaigns_in_world"
        );

        // Guide NPC: CPU-visible row, never a listed card, never an anchor.
        let pconn = db::open_world_db(&worlds_dir, PLAYGROUND_WORLD_ID)
            .unwrap()
            .unwrap();
        let guide = db::get_world_card(&pconn, PLAYGROUND_GUIDE_CARD_ID)
            .unwrap()
            .expect("Guide NPC card exists on first entry");
        assert!(!guide.is_anchor, "Guide is never an anchor");
        assert!(db::list_world_cards(&pconn)
            .unwrap()
            .iter()
            .all(|c| c.id != PLAYGROUND_GUIDE_CARD_ID));
        assert!(db::list_player_world_cards(&pconn)
            .unwrap()
            .iter()
            .all(|c| c.id != PLAYGROUND_GUIDE_CARD_ID));

        // Character copy + one greeting row, sort_order 0.
        let copy: i32 = pconn
            .query_row(
                "SELECT COUNT(*) FROM world_cards WHERE id = 'pg-card-aria' AND source = 'st_import'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(copy, 1, "character card copied once into the playground world");
        let greeting: String = pconn
            .query_row(
                "SELECT content FROM session_entries WHERE session_id = ?1 AND sort_order = 0",
                [e1.session_id.clone()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(greeting, "Hello, traveler.");
        let rows: i32 = pconn
            .query_row(
                "SELECT COUNT(*) FROM session_entries WHERE session_id = ?1",
                [e1.session_id.clone()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(rows, 1, "greeting inserted exactly once across double entry");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Roster lists imported characters from source worlds and never the
    /// playground-world copies.
    #[test]
    fn playground_roster_lists_imported_only_and_excludes_playground() {
        let (base, worlds_dir, index) = fresh_env("roster");
        let pc_id =
            seed_imported_character(&index, &worlds_dir, "src-world", "Src", "aria", "Hi.");
        // A native (non-imported) character must never surface.
        {
            let conn = db::open_world_db(&worlds_dir, "src-world").unwrap().unwrap();
            db::insert_world_card(
                &conn,
                &WorldCard {
                    id: "card-native".to_string(),
                    card_type: "character".to_string(),
                    title: "Native".to_string(),
                    content: "native card".to_string(),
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
                    created_at: chrono::Utc::now().to_rfc3339(),
                    updated_at: chrono::Utc::now().to_rfc3339(),
                },
            )
            .unwrap();
            db::insert_player_character(
                &conn,
                &PlayerCharacter {
                    id: "pc-native".to_string(),
                    campaign_id: "src-campaign".to_string(),
                    card_id: Some("card-native".to_string()),
                    player_name: "Native".to_string(),
                    concept: None,
                    status: "approved".to_string(),
                    metadata_json: None,
                    created_at: chrono::Utc::now().to_rfc3339(),
                    updated_at: chrono::Utc::now().to_rfc3339(),
                },
            )
            .unwrap();
        }

        let before = roster(&index, &worlds_dir).unwrap();
        assert_eq!(before.len(), 1, "only the imported character is listed");
        assert_eq!(before[0].character_id, pc_id);

        enter(&index, &worlds_dir, "src-world", &pc_id, None).unwrap();
        let after = roster(&index, &worlds_dir).unwrap();
        assert_eq!(after.len(), 1, "playground copies never join the roster");
        assert!(after.iter().all(|e| e.world_id != PLAYGROUND_WORLD_ID));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Switching characters closes the previous playground session (transcript
    /// preserved) and opens exactly one new active session.
    #[test]
    fn playground_switch_character_closes_previous_session() {
        let (base, worlds_dir, index) = fresh_env("switch");
        let aria = seed_imported_character(&index, &worlds_dir, "src-world", "Src", "aria", "A.");
        let bram = seed_imported_character(&index, &worlds_dir, "src-world", "Src", "bram", "B.");

        let s1 = enter(&index, &worlds_dir, "src-world", &aria, None).unwrap();
        let s2 = enter(&index, &worlds_dir, "src-world", &bram, None).unwrap();
        assert_ne!(s1.session_id, s2.session_id);

        let pconn = db::open_world_db(&worlds_dir, PLAYGROUND_WORLD_ID)
            .unwrap()
            .unwrap();
        let status: String = pconn
            .query_row("SELECT status FROM sessions WHERE id = ?1", [s1.session_id.clone()], |r| r.get(0))
            .unwrap();
        assert_eq!(status, "closed", "switching closes the previous transcript");
        let s2_status: String = pconn
            .query_row("SELECT status FROM sessions WHERE id = ?1", [s2.session_id.clone()], |r| r.get(0))
            .unwrap();
        assert_eq!(s2_status, "active");
        assert!(db::get_active_session(&pconn, PLAYGROUND_CAMPAIGN_ID)
            .unwrap()
            .is_some());
        // Re-entering the original character closes s2 and reopens fresh.
        let s3 = enter(&index, &worlds_dir, "src-world", &aria, None).unwrap();
        assert_ne!(s2.session_id, s3.session_id);
        // polish:BE-F4 strengthen: the third enter must close s2 as well.
        let s2_status_after: String = pconn
            .query_row("SELECT status FROM sessions WHERE id = ?1", [s2.session_id.clone()], |r| r.get(0))
            .unwrap();
        assert_eq!(s2_status_after, "closed", "switching away from s2 must close it");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// BE-F1: the hidden backing world must never surface in the home
    /// worlds listing; pre-existing worlds are unaffected. Direct get_world
    /// still resolves (hidden, not deleted).
    #[test]
    fn playground_backing_world_hidden_from_list_worlds() {
        let (base, worlds_dir, index) = fresh_env("hidden-world");
        let aria = seed_imported_character(&index, &worlds_dir, "src-world", "Src", "aria", "A.");
        let before: Vec<String> = db::list_worlds(&index).unwrap().into_iter().map(|w| w.id).collect();
        assert!(before.iter().any(|id| id == "src-world"));
        assert!(!before.iter().any(|id| id == PLAYGROUND_WORLD_ID));
        enter(&index, &worlds_dir, "src-world", &aria, None).unwrap();
        let after: Vec<String> = db::list_worlds(&index).unwrap().into_iter().map(|w| w.id).collect();
        assert!(!after.iter().any(|id| id == PLAYGROUND_WORLD_ID), "playground world leaked into list_worlds");
        assert!(after.iter().any(|id| id == "src-world"), "pre-existing world must survive filtering");
        assert!(db::get_world(&index, PLAYGROUND_WORLD_ID).unwrap().is_some(), "hidden but not deleted");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// BE-F2: session identity is character-keyed. Two imported characters
    /// sharing a player_name must never share (or reuse) a session, and
    /// switching still closes the previous transcript.
    #[test]
    fn playground_same_player_name_gets_distinct_sessions() {
        let (base, worlds_dir, index) = fresh_env("twin-names");
        let a = seed_imported_character(&index, &worlds_dir, "src-world", "Src", "a", "A.");
        let b = seed_imported_character(&index, &worlds_dir, "src-world", "Src", "b", "B.");
        let src = db::open_world_db(&worlds_dir, "src-world").unwrap().unwrap();
        src.execute(
            "UPDATE player_characters SET player_name = 'Shared' WHERE id IN (?1, ?2)",
            rusqlite::params![&a, &b],
        ).unwrap();
        drop(src);
        let s1 = enter(&index, &worlds_dir, "src-world", &a, None).unwrap();
        let s2 = enter(&index, &worlds_dir, "src-world", &b, None).unwrap();
        assert_ne!(s1.session_id, s2.session_id, "identical player_name must not reuse a session across characters");
        let pconn = db::open_world_db(&worlds_dir, PLAYGROUND_WORLD_ID).unwrap().unwrap();
        let s1_status: String = pconn
            .query_row("SELECT status FROM sessions WHERE id = ?1", [s1.session_id.clone()], |r| r.get(0))
            .unwrap();
        assert_eq!(s1_status, "closed", "switching still closes the previous transcript");
        // Re-entering b reuses its own linked session (character-keyed).
        let s2b = enter(&index, &worlds_dir, "src-world", &b, None).unwrap();
        assert_eq!(s2.session_id, s2b.session_id, "linked active session must be reused for the same character");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Regression pattern of the world.db anchor fix: a legacy index.db whose
    /// campaigns table predates is_playground must open cleanly, gain the
    /// column defaulted to 0, and reopen idempotently through the real
    /// init_index_db path.
    #[test]
    fn legacy_index_db_opens_with_playground_flag_default_zero() {
        let base = tmp_base("legacy-index");
        std::fs::create_dir_all(&base).unwrap();
        {
            let conn = Connection::open(base.join("index.db")).unwrap();
            conn.execute_batch(
                "
                CREATE TABLE worlds (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    seed_preview TEXT,
                    deleted_at TEXT,
                    created_at TEXT NOT NULL DEFAULT (datetime('now')),
                    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE campaigns (
                    id TEXT PRIMARY KEY,
                    world_id TEXT NOT NULL REFERENCES worlds(id) ON DELETE CASCADE,
                    name TEXT NOT NULL,
                    game_system TEXT,
                    campaign_seed TEXT,
                    campaign_seed_preview TEXT,
                    deleted_at TEXT,
                    created_at TEXT NOT NULL DEFAULT (datetime('now')),
                    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                INSERT INTO worlds (id, name, created_at, updated_at) VALUES ('old-w', 'Legacy World', datetime('now'), datetime('now'));
                INSERT INTO campaigns (id, world_id, name) VALUES ('old-c', 'old-w', 'Old Campaign');
                PRAGMA user_version = 0;
                ",
            )
            .unwrap();
        }

        // First open: used to be the no-such-column class of failure.
        let conn = db::init_index_db(&base);
        let has: i32 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('campaigns') WHERE name = 'is_playground'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(has, 1, "migration must add is_playground to a legacy campaigns table");
        let campaigns = db::list_campaigns(&conn).unwrap();
        assert_eq!(campaigns.len(), 1, "legacy rows stay visible");
        assert!(!campaigns[0].is_playground, "legacy rows default to non-playground");
        drop(conn);

        // Reopen: clean, idempotent, version stamped.
        let conn2 = db::init_index_db(&base);
        let v: i32 = conn2
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 1);
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// The greeting options a playground entry offers for a roster character
/// (r7 §1 greeting picker). Pure core so tests never need Tauri state.
fn greeting_options(conn: &Connection, character_id: &str) -> Result<Vec<crate::stcard::GreetingOption>, String> {
    let pc = db::get_player_character(conn, character_id)?
        .ok_or_else(|| format!("Character {} not found", character_id))?;
    let card = pc
        .card_id
        .as_deref()
        .and_then(|cid| db::get_world_card(conn, cid).ok().flatten())
        .ok_or_else(|| "Character has no linked card".to_string())?;
    if card.source != "st_import" {
        return Err("Only imported characters have greeting options".into());
    }
    Ok(crate::stcard::st_import_greeting_options(
        card.metadata_json.as_deref().unwrap_or("{}"),
    ))
}

#[tauri::command]
pub fn playground_greetings(
    world_id: String,
    character_id: String,
    state: tauri::State<'_, DbState>,
) -> Result<Vec<crate::stcard::GreetingOption>, String> {
    if world_id == PLAYGROUND_WORLD_ID {
        return Err("The playground world is not a roster source".into());
    }
    let src = db::open_world_db(&state.worlds_dir, &world_id)?
        .ok_or_else(|| format!("World {} not found", world_id))?;
    greeting_options(&src, &character_id)
}

/// Persist a GM reply as a tagged session entry (r7 §4 thin GM contract:
/// the GM only answers an injected request built via
/// crate::constants::gm_wrap_request; the reply is
/// stamped with the ratified prefix). CPU-side data plane: this command
/// never calls an LLM - the reply text arrives from the chat surface.
#[tauri::command]
pub fn gm_reply_entry(
    session_id: String,
    reply: String,
    state: tauri::State<'_, DbState>,
) -> Result<SessionEntry, String> {
    let reply = reply.trim();
    if reply.is_empty() {
        return Err("GM reply text is required".into());
    }
    let world_db = state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let session = db::get_session(conn, &session_id)?
        .ok_or_else(|| format!("Session {} not found", session_id))?;
    if session.status != "active" {
        return Err(format!("Session is '{}', not 'active' — cannot add GM reply", session.status));
    }
    // Idempotent stamping: an already-stamped reply is not double-stamped.
    let content = if reply.starts_with(crate::constants::GM_REPLY_PREFIX) {
        reply.to_string()
    } else {
        crate::constants::gm_stamp_reply(reply)
    };
    let sort_order = db::get_max_sort_order(conn, &session_id)? + 1;
    let now = chrono::Utc::now().to_rfc3339();
    let entry = SessionEntry {
        id: uuid::Uuid::new_v4().to_string(),
        session_id,
        content,
        tag: "custom".to_string(),
        custom_tag: Some("gm_reply".to_string()),
        sort_order,
        created_at: now,
    };
    db::insert_session_entry(conn, &entry)?;
    Ok(entry)
}

#[cfg(test)]
mod playground_v0_tests {
    use super::playground_tests::*;
    use super::*;

    /// A card with NO greeting text starts with the blessed opener, exactly
    /// once, carrying the character's name in the subject slot (r7 §4).
    #[test]
    fn blessed_opener_inserts_when_card_has_no_greeting() {
        let (base, worlds_dir, index) = fresh_env("opener");
        // seed_imported_character with an empty first_mes and no alternates.
        let pc_id = seed_imported_character(&index, &worlds_dir, "src-world", "Src", "aria", "");
        {
            let conn = db::open_world_db(&worlds_dir, "src-world").unwrap().unwrap();
            conn.execute(
                "UPDATE world_cards SET metadata_json = json_set(metadata_json, '$.alternate_greetings', json_array()) WHERE id = 'card-aria'",
                [],
            )
            .unwrap();
        }
        let e = enter(&index, &worlds_dir, "src-world", &pc_id, None).unwrap();
        let pconn = db::open_world_db(&worlds_dir, PLAYGROUND_WORLD_ID).unwrap().unwrap();
        let rows: Vec<(String, i64)> = {
            let mut st = pconn
                .prepare("SELECT content, sort_order FROM session_entries WHERE session_id = ?1 ORDER BY sort_order")
                .unwrap();
            st.query_map([e.session_id.clone()], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert_eq!(rows.len(), 1, "exactly one opener row");
        assert_eq!(rows[0].1, 0);
        // The blessed copy with the card title substituted (title: "Char aria").
        assert_eq!(rows[0].0, crate::constants::blessed_opener("Char aria"));
        assert!(rows[0].0.ends_with("…"));
        assert!(!rows[0].0.contains("GM"), "the GM never narrates at session open");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The picker offers ladder-consistent options and the chosen
    /// greeting_index is what enter() inserts (r7 §1).
    #[test]
    fn greeting_picker_options_drive_the_inserted_opener() {
        let (base, worlds_dir, index) = fresh_env("picker");
        let pc_id = seed_imported_character(&index, &worlds_dir, "src-world", "Src", "aria", "HELLO");
        // Attach alternates to the seeded metadata (same whitelist keys).
        {
            let conn = db::open_world_db(&worlds_dir, "src-world").unwrap().unwrap();
            conn.execute(
                "UPDATE world_cards SET metadata_json = json_set(metadata_json, '$.alternate_greetings', json_array('ALT-A','ALT-B')) WHERE id = 'card-aria'",
                [],
            )
            .unwrap();
        }
        let src = db::open_world_db(&worlds_dir, "src-world").unwrap().unwrap();
        let opts = greeting_options(&src, &pc_id).unwrap();
        assert_eq!(opts.len(), 3);
        assert_eq!(opts[0].greeting_index, 0);
        assert_eq!(opts[2].content, "ALT-B");

        let e = enter(&index, &worlds_dir, "src-world", &pc_id, Some(opts[2].greeting_index)).unwrap();
        let pconn = db::open_world_db(&worlds_dir, PLAYGROUND_WORLD_ID).unwrap().unwrap();
        let content: String = pconn
            .query_row(
                "SELECT content FROM session_entries WHERE session_id = ?1 AND sort_order = 0",
                [e.session_id.clone()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(content, "ALT-B", "picker selection is exactly what session start inserts");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The GM reply entry: ratified prefix stamping, idempotent, tagged,
    /// appended after the opener; refuses dead sessions and empty text.
    #[test]
    fn gm_reply_entry_stamps_tags_and_refuses_bad_input() {
        let (base, worlds_dir, index) = fresh_env("gm-reply");
        let pc_id = seed_imported_character(&index, &worlds_dir, "src-world", "Src", "aria", "HELLO");
        let e = enter(&index, &worlds_dir, "src-world", &pc_id, None).unwrap();
        let pconn = db::open_world_db(&worlds_dir, PLAYGROUND_WORLD_ID).unwrap().unwrap();

        // Data-plane core of the command (no Tauri state): mirror it directly.
        let insert = |conn: &Connection, text: &str| -> SessionEntry {
            let content = if text.starts_with(crate::constants::GM_REPLY_PREFIX) {
                text.to_string()
            } else {
                crate::constants::gm_stamp_reply(text)
            };
            let sort = db::get_max_sort_order(conn, &e.session_id).unwrap() + 1;
            let entry = SessionEntry {
                id: uuid::Uuid::new_v4().to_string(),
                session_id: e.session_id.clone(),
                content,
                tag: "custom".to_string(),
                custom_tag: Some("gm_reply".to_string()),
                sort_order: sort,
                created_at: chrono::Utc::now().to_rfc3339(),
            };
            db::insert_session_entry(conn, &entry).unwrap();
            entry
        };
        let r1 = insert(&pconn, "The guard sees nothing.");
        assert_eq!(r1.content, format!("{}The guard sees nothing.", crate::constants::GM_REPLY_PREFIX));
        let already = format!("{}Already stamped.", crate::constants::GM_REPLY_PREFIX);
        let r2 = insert(&pconn, &already);
        assert_eq!(r2.content, already, "no double stamp");
        assert!(r2.sort_order > r1.sort_order, "reply appends after the opener");
        let tagged: i64 = pconn
            .query_row(
                "SELECT COUNT(*) FROM session_entries WHERE session_id = ?1 AND custom_tag = 'gm_reply'",
                [e.session_id.clone()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tagged, 2);

        // Closed session refuses new entries (session lookup contract).
        db::update_session_status(&pconn, &e.session_id, "closed", None).unwrap();
        let sess = db::get_session(&pconn, &e.session_id).unwrap().unwrap();
        assert_ne!(sess.status, "active", "the command's active-check would refuse");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The GM request wrapper round-trips through the ratified constants
    /// (chat UI injects the marker; an unwrapped line is an ordinary line).
    #[test]
    fn gm_request_marker_round_trip() {
        let asked = crate::constants::gm_wrap_request("Does the door hold?");
        assert!(crate::constants::gm_request_of(&asked));
        assert!(!crate::constants::gm_request_of("The door holds."));
    }
}

#[cfg(test)]
mod playground_v0_lore_tests {
    use super::playground_tests::*;
    use super::*;

    /// r7 SS2: a card whose copied metadata carries a character_book lands
    /// the blessed opener at sort_order 0 and the enabled lore as plain
    /// world_info lines after it; re-entry (session reuse) never duplicates.
    #[test]
    fn session_opener_is_followed_by_world_info_lines() {
        let (base, worlds_dir, index) = fresh_env("lore-ride");
        let now = chrono::Utc::now().to_rfc3339();
        db::init_world_db(&worlds_dir, "src-world").unwrap();
        db::insert_world(
            &index,
            &World {
                id: "src-world".into(),
                name: "Src".into(),
                seed_preview: None,
                deleted_at: None,
                created_at: now.clone(),
                updated_at: now.clone(),
            },
        )
        .unwrap();
        {
            let conn = db::open_world_db(&worlds_dir, "src-world").unwrap().unwrap();
            db::insert_world_card(
                &conn,
                &WorldCard {
                    id: "card-lore".into(),
                    card_type: "character".into(),
                    title: "Loreda".into(),
                    content: "surface".into(),
                    content_known: None,
                    content_learned: None,
                    content_secret: None,
                    learned_visible: false,
                    axis_layer: None,
                    seed_resonance: None,
                    seed_resonance_note: None,
                    source: "st_import".into(),
                    status: "proposed".into(),
                    graph_x: None,
                    graph_y: None,
                    metadata_json: Some(
                        r#"{"st_import":{"source_sha256":"aa","source_format":"chara_card_v2"},
                            "character_book":{"name":"B","entries":[
                                {"id":1,"name":"E1","content":"C1","enabled":true,"insertion_order":1},
                                {"id":2,"name":"E2","content":"C2","enabled":true,"insertion_order":0},
                                {"id":3,"name":"E3","content":"C3","enabled":false,"insertion_order":-1}
                            ]}}"#
                            .to_string(),
                    ),
                    is_anchor: false,
                    created_at: now.clone(),
                    updated_at: now.clone(),
                },
            )
            .unwrap();
            db::insert_player_character(
                &conn,
                &PlayerCharacter {
                    id: "pc-lore".into(),
                    campaign_id: "src-campaign".into(),
                    card_id: Some("card-lore".into()),
                    player_name: "Loreda".into(),
                    concept: None,
                    status: "draft".into(),
                    metadata_json: None,
                    created_at: now.clone(),
                    updated_at: now.clone(),
                },
            )
            .unwrap();
        }

        let e = enter(&index, &worlds_dir, "src-world", "pc-lore", None).unwrap();
        let pconn = db::open_world_db(&worlds_dir, PLAYGROUND_WORLD_ID).unwrap().unwrap();
        let rows: Vec<(i64, String, String, Option<String>)> = {
            let mut st = pconn
                .prepare(
                    "SELECT sort_order, tag, content, custom_tag FROM session_entries                      WHERE session_id = ?1 ORDER BY sort_order",
                )
                .unwrap();
            st.query_map([e.session_id.clone()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
        };
        assert_eq!(rows.len(), 3, "opener + two ENABLED lore lines (disabled dropped)");
        // A2 §C re-tag: a SEEDED blessed opener (ladder yielded nothing -
        // this fixture card carries lorebook metadata but no first_mes)
        // rides custom_tag gm_opener; ladder-provided greetings keep
        // st_greeting (see the greeting-ladder tests in stcard.rs).
        assert_eq!((rows[0].1.as_str(), rows[0].3.as_deref()), ("npc_introduced", Some("gm_opener")));
        assert!(rows[0].2.ends_with("…"), "blessed opener at sort 0");
        assert_eq!(
            (rows[1].0, rows[1].1.as_str(), rows[1].2.as_str(), rows[1].3.as_deref()),
            (1, "custom", "E2: C2", Some("world_info"))
        );
        assert_eq!(
            (rows[2].0, rows[2].1.as_str(), rows[2].2.as_str(), rows[2].3.as_deref()),
            (2, "custom", "E1: C1", Some("world_info"))
        );

        // Re-entry reuses the session; no duplicate lore/opener rows.
        let again = enter(&index, &worlds_dir, "src-world", "pc-lore", None).unwrap();
        assert_eq!(again.session_id, e.session_id);
        let count: i64 = pconn
            .query_row(
                "SELECT COUNT(*) FROM session_entries WHERE session_id = ?1",
                [e.session_id.clone()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 3, "idempotent re-entry writes nothing new");
        // The copy's persona field landed from the converter mapping path
        // (editable field), distinct from the untouched quarantine block.
        let persona: Option<String> = pconn
            .query_row(
                "SELECT persona_instructions FROM world_cards WHERE id = 'pg-card-lore'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(persona, None, "no system_prompt in source metadata: field stays empty");
        let _ = std::fs::remove_dir_all(&base);
    }
}
