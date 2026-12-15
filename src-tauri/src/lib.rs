//! The Tauri app: managed state (library, worlds, model lanes, embeddings,
//! audio) and the registration of every command. See ARCHITECTURE.md.

mod app;
mod commands;
mod engine;
mod mods;
mod plugins;
mod schemas;
#[cfg(test)]
mod a11y_labels;
#[cfg(test)]
mod boundaries;
#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod scenarios;

// Every module keeps its old `crate::` path while the split settles (split r1
// §4 step 1); where a file lives says which tier it belongs to.
#[rustfmt::skip]
pub(crate) use engine::{agent, branch, budget, bundles, canon, chance, chat, checks, claims, gate, compaction, consent, constants, digest, seam, kinds, library, lineage, llm, lore, packs, play, registry, replies, rounds, rules, scenes, schema, staging, things, turn, vault, world};
pub(crate) use mods::{body, combat, combat as encounter, dice, powers, trackers};
pub(crate) use mods::psychology::{archetypes, decompose, primitives, reading_queue, readings};
#[rustfmt::skip]
pub(crate) use app::{content, species, assist, assistant, backstage, create, drafts, envfile, grow, guide_tests, journal, kind_assist, lore_assist, lorebook, materials, met, packs as app_packs, scene_assist, setups, st_chat, stcard, textedit, thing_assist, verdicts, world_assist};
pub(crate) use app::worlds::{audio, cpu, db, embeddings, game_systems, models, surfacing, validation};
pub(crate) use app::gui_scenario;

/// kyma-core-headless-v0: the additive public surface the headless bin
/// (`src/bin/kyma-core.rs`) links against. Re-exports the engine's own `pub`
/// items through the crate root so a bin target can drive scripted sessions
/// headless (spec 2026-11-30); no behavior lives here, and the engine itself
/// is untouched (the `boundaries.rs` tiers and every existing test stay as they were).
#[rustfmt::skip]
pub mod headless {
    pub use crate::engine::{canon, chat, gate, library, llm, play, registry, turn};
    /// Bring a library up to date with every schema, exactly what the
    /// `#[cfg(test)]` `crate::schemas::migrate` does for the tests; repeated
    /// here (additive glue) because the test-only item cannot reach a bin.
    pub fn migrate(conn: &rusqlite::Connection) -> Result<(), String> {
        crate::library::migrate(conn, &crate::schemas::all())
    }
    pub use crate::mods::{ALL, rule_defs};
}

use db::DbState;
use embeddings::EmbeddingState;
use llm::LlmState;
use log::{info, debug};
use models::{World, Campaign};
use std::sync::Mutex;
use tauri::Manager;

// --- World commands (standalone substrate: system-agnostic cosmogonic layer) ---

#[tauri::command]
fn create_world(name: String, state: tauri::State<'_, DbState>) -> Result<World, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    let world = World {
        id: id.clone(),
        name,
        seed_preview: None,
        deleted_at: None,
        created_at: now.clone(),
        updated_at: now,
    };
    info!("[create_world] name={:?} id={}", world.name, id);

    db::init_world_db(&state.worlds_dir, &id)?;
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::insert_world(&index, &world)?;
    Ok(world)
}

#[tauri::command]
fn list_worlds(state: tauri::State<'_, DbState>) -> Result<Vec<World>, String> {
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::list_worlds(&index)
}

#[tauri::command]
fn list_trashed_worlds(state: tauri::State<'_, DbState>) -> Result<Vec<World>, String> {
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::list_trashed_worlds(&index)
}

#[tauri::command]
fn open_world(id: String, state: tauri::State<'_, DbState>) -> Result<World, String> {
    info!("[open_world] id={}", id);
    let world = {
        let index = state.index_db.lock().map_err(|e| e.to_string())?;
        db::get_world(&index, &id)?
            .ok_or_else(|| format!("World {} not found", id))?
    };

    let conn = db::open_world_db(&state.worlds_dir, &id)?
        .ok_or_else(|| format!("World database not found for {}", id))?;

    *state.world_db.lock().map_err(|e| e.to_string())? = Some(conn);
    *state.world_id.lock().map_err(|e| e.to_string())? = Some(id);
    *state.campaign_id.lock().map_err(|e| e.to_string())? = None;
    *state.game_system.lock().map_err(|e| e.to_string())? = None;

    Ok(world)
}

#[tauri::command]
fn delete_world(id: String, state: tauri::State<'_, DbState>) -> Result<(), String> {
    info!("[delete_world] id={}", id);
    let clear_open = {
        let cur = state.world_id.lock().map_err(|e| e.to_string())?;
        cur.as_deref() == Some(&id)
    };
    if clear_open {
        *state.world_db.lock().map_err(|e| e.to_string())? = None;
        *state.world_id.lock().map_err(|e| e.to_string())? = None;
        *state.campaign_id.lock().map_err(|e| e.to_string())? = None;
        *state.game_system.lock().map_err(|e| e.to_string())? = None;
    }
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::soft_delete_world(&index, &id)
}

#[tauri::command]
fn restore_world(id: String, state: tauri::State<'_, DbState>) -> Result<(), String> {
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::restore_world(&index, &id)
}

#[tauri::command]
fn rename_world(id: String, name: String, state: tauri::State<'_, DbState>) -> Result<World, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("World name cannot be empty".into());
    }
    info!("[rename_world] id={} name={:?}", id, trimmed);
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::rename_world(&index, &id, trimmed)?;
    db::get_world(&index, &id)?
        .ok_or_else(|| format!("World {} not found after rename", id))
}

#[tauri::command]
fn purge_world(id: String, state: tauri::State<'_, DbState>) -> Result<(), String> {
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::delete_world_index(&index, &id)?;
    drop(index);
    let dir = db::world_dir(&state.worlds_dir, &id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// --- Campaign commands (lens over a world) ---

#[tauri::command]
fn create_campaign(
    world_id: String,
    name: String,
    game_system: Option<String>,
    campaign_seed: Option<String>,
    state: tauri::State<'_, DbState>,
) -> Result<Campaign, String> {
    validation::validate_game_system(game_system.as_deref())?;
    {
        let index = state.index_db.lock().map_err(|e| e.to_string())?;
        db::get_world(&index, &world_id)?
            .ok_or_else(|| format!("World {} not found", world_id))?;
    }
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    let preview = campaign_seed.as_deref().map(|s| s.chars().take(100).collect::<String>());
    let campaign = Campaign {
        id: id.clone(),
        world_id: world_id.clone(),
        name,
        game_system,
        campaign_seed,
        campaign_seed_preview: preview,
        is_playground: false,
        deleted_at: None,
        created_at: now.clone(),
        updated_at: now,
    };
    info!("[create_campaign] name={:?} id={} world={} game_system={:?}",
        campaign.name, id, world_id, campaign.game_system);

    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::insert_campaign(&index, &campaign)?;
    Ok(campaign)
}

#[tauri::command]
fn list_campaigns(state: tauri::State<'_, DbState>) -> Result<Vec<Campaign>, String> {
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::list_campaigns(&index)
}

#[tauri::command]
fn list_campaigns_in_world(world_id: String, state: tauri::State<'_, DbState>) -> Result<Vec<Campaign>, String> {
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::list_campaigns_in_world(&index, &world_id)
}

#[tauri::command]
fn list_trashed_campaigns(state: tauri::State<'_, DbState>) -> Result<Vec<Campaign>, String> {
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::list_trashed_campaigns(&index)
}

#[tauri::command]
fn open_campaign(id: String, state: tauri::State<'_, DbState>) -> Result<Campaign, String> {
    info!("[open_campaign] id={}", id);
    let campaign = {
        let index = state.index_db.lock().map_err(|e| e.to_string())?;
        db::get_campaign(&index, &id)?
            .ok_or_else(|| format!("Campaign {} not found", id))?
    };

    // Auto-open parent world (idempotent if same world already open)
    let already_open = {
        let cur = state.world_id.lock().map_err(|e| e.to_string())?;
        cur.as_deref() == Some(&campaign.world_id)
    };
    if !already_open {
        let conn = db::open_world_db(&state.worlds_dir, &campaign.world_id)?
            .ok_or_else(|| format!("World database not found for {}", campaign.world_id))?;
        *state.world_db.lock().map_err(|e| e.to_string())? = Some(conn);
        *state.world_id.lock().map_err(|e| e.to_string())? = Some(campaign.world_id.clone());
    }

    *state.campaign_id.lock().map_err(|e| e.to_string())? = Some(id);
    *state.game_system.lock().map_err(|e| e.to_string())? = campaign.game_system.clone();

    Ok(campaign)
}

#[tauri::command]
fn delete_campaign(id: String, state: tauri::State<'_, DbState>) -> Result<(), String> {
    info!("[delete_campaign] id={}", id);
    let clear_open = {
        let cur = state.campaign_id.lock().map_err(|e| e.to_string())?;
        cur.as_deref() == Some(&id)
    };
    if clear_open {
        *state.campaign_id.lock().map_err(|e| e.to_string())? = None;
        *state.game_system.lock().map_err(|e| e.to_string())? = None;
    }
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::soft_delete_campaign(&index, &id)
}

#[tauri::command]
fn restore_campaign(id: String, state: tauri::State<'_, DbState>) -> Result<(), String> {
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::restore_campaign(&index, &id)
}

#[tauri::command]
fn purge_campaign(id: String, state: tauri::State<'_, DbState>) -> Result<(), String> {
    let world_id = {
        let index = state.index_db.lock().map_err(|e| e.to_string())?;
        db::get_campaign(&index, &id)?.map(|c| c.world_id)
    };
    if let Some(wid) = world_id {
        if let Some(conn) = db::open_world_db(&state.worlds_dir, &wid)? {
            db::purge_campaign_scoped_rows(&conn, &id)?;
        }
    }
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::delete_campaign_index(&index, &id)
}

#[tauri::command]
fn update_campaign_game_system(id: String, game_system: Option<String>, state: tauri::State<'_, DbState>) -> Result<(), String> {
    validation::validate_game_system(game_system.as_deref())?;
    info!("[update_campaign_game_system] id={} game_system={:?}", id, game_system);

    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::update_campaign_game_system(&index, &id, game_system.as_deref())?;
    drop(index);

    let current_id = state.campaign_id.lock().map_err(|e| e.to_string())?;
    if current_id.as_deref() == Some(&id) {
        *state.game_system.lock().map_err(|e| e.to_string())? = game_system;
    }
    Ok(())
}

#[tauri::command]
fn rename_campaign(id: String, name: String, state: tauri::State<'_, DbState>) -> Result<Campaign, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Campaign name cannot be empty".into());
    }
    info!("[rename_campaign] id={} name={:?}", id, trimmed);
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::rename_campaign(&index, &id, trimmed)?;
    db::get_campaign(&index, &id)?
        .ok_or_else(|| format!("Campaign {} not found after rename", id))
}

#[tauri::command]
fn update_campaign_seed(id: String, campaign_seed: String, state: tauri::State<'_, DbState>) -> Result<Campaign, String> {
    info!("[update_campaign_seed] id={} chars={}", id, campaign_seed.len());
    let index = state.index_db.lock().map_err(|e| e.to_string())?;
    db::update_campaign_seed(&index, &id, &campaign_seed)?;
    db::get_campaign(&index, &id)?
        .ok_or_else(|| format!("Campaign {} not found after update", id))
}

// --- World seed commands (cosmogonic, per world.db) ---

#[tauri::command]
fn set_seed(center_text: String, state: tauri::State<'_, DbState>) -> Result<models::Seed, String> {
    let preview: String = center_text.chars().take(80).collect();
    info!("[set_seed] center_text={:?}...", preview);
    let world_db = state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let seed = db::upsert_seed(conn, &center_text)?;

    let world_id = state.world_id.lock().map_err(|e| e.to_string())?;
    if let Some(id) = world_id.as_ref() {
        let preview: String = center_text.chars().take(100).collect();
        let index = state.index_db.lock().map_err(|e| e.to_string())?;
        db::update_world_seed_preview(&index, id, &preview)?;
    }

    Ok(seed)
}

#[tauri::command]
fn set_seed_axis(axis: String, text: String, state: tauri::State<'_, DbState>) -> Result<models::Seed, String> {
    info!("[set_seed_axis] axis={:?}", axis);
    let world_db = state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::update_seed_axis(conn, &axis, &text)
}

#[tauri::command]
fn get_seed(state: tauri::State<'_, DbState>) -> Result<Option<models::Seed>, String> {
    debug!("[get_seed] called");
    let world_db = state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::get_seed(conn)
}

#[tauri::command]
fn seal_world(state: tauri::State<'_, DbState>) -> Result<models::Seed, String> {
    info!("[seal_world] sealing world");
    let world_db = state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::seal_world(conn)
}

// --- App entry ---

#[cfg_attr(mobile, tauri::mobile_entry_point)]
// --- Intent 2: ST-style model chooser (design §2.5) ---
// Registry-bound seat listing + selection. Thin wrappers over llm::registry:
// the seat registry (KYMA_REGISTRY_URL, optional) is truth — no seat list is hardcoded in Rust
// or TS; an unreachable registry degrades to the single default lane with a
// visible status (exit-B), never a crash.

fn chat_lane_base_url(llm: &LlmState) -> Option<String> {
    llm.config.lock().ok()?.as_ref().map(|c| c.base_url.clone())
}

#[tauri::command]
async fn model_seats(llm: tauri::State<'_, LlmState>) -> Result<llm::registry::SeatListing, String> {
    let base = chat_lane_base_url(&llm);
    Ok(llm::registry::seat_listing(llm::registry::selected(), base.as_deref()).await)
}

#[tauri::command]
async fn set_model_seat(
    port: Option<u16>,
    llm: tauri::State<'_, LlmState>,
) -> Result<llm::registry::SeatListing, String> {
    llm::registry::set_selected(port);
    let base = chat_lane_base_url(&llm);
    Ok(llm::registry::seat_listing(port, base.as_deref()).await)
}

pub fn run() {
    // Load .env from the working directory (dev runs). The app-data .env is
    // loaded in setup, once the app-data path is known.
    let cwd_env = dotenvy::dotenv().ok();

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("kyma=debug,kyma_lib=debug"))
        .format_timestamp_millis()
        .init();

    // Worker threads get a 32 MB stack. The replies' async chains are deep; in a debug build (what
    // `pnpm tauri dev` makes) the default 2 MB worker stack overflowed on the first chat_send and
    // the app died with no message. A bigger stack costs address space only.
    match tokio::runtime::Builder::new_multi_thread().enable_all().thread_stack_size(32 * 1024 * 1024).build() {
        Ok(rt) => {
            // Kept for the life of the app; Tauri holds only a handle to it.
            let rt: &'static tokio::runtime::Runtime = Box::leak(Box::new(rt));
            tauri::async_runtime::set(rt.handle().clone());
        }
        Err(e) => log::warn!("[run] could not build the 32 MB-stack runtime, using the default: {e}"),
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .expect("Failed to resolve app data directory");
            let worlds_dir = app_data_dir.join("worlds");

            // Packaged apps launched from Finder/Dock have cwd `/`, so also read
            // the .env in the app-data folder. Shell env and cwd .env win.
            let env_files = envfile::load(cwd_env.clone(), &app_data_dir);
            app.manage(env_files);
            // KYMA_GUI_SCENARIO: boot onto one screen for the computer-use
            // lane; unsent text then stays in memory, so every boot is alike.
            let scenario = gui_scenario::from_env();
            // Unsent text from every box (drafts.json), read before any screen.
            app.manage(if scenario.is_some() { drafts::DraftsState::in_memory() } else { drafts::DraftsState::open(&app_data_dir) });
            app.manage(gui_scenario::GuiScenarioState(scenario));
            // Every model call is logged (sizes and times, never the words);
            // KYMA_CALL_LOG names another file, or 0 turns it off.
            if std::env::var_os("KYMA_CALL_LOG").is_none() {
                std::env::set_var("KYMA_CALL_LOG", app_data_dir.join("logs").join("model-calls.jsonl"));
            }

            let index_db = db::init_index_db(&app_data_dir);
            app.manage(library::LibraryState {
                db: Mutex::new(library::init_library_db(&app_data_dir, &schemas::all())),
            });
            // Packs (D-178): built in, and the ones the person added (the folder
            // chosen in Settings, else packs/); gated ones only with gated
            // families switched on, none that is switched off.
            {
                let lib = app.state::<library::LibraryState>();
                let (dir, on, off) = lib
                    .db
                    .lock()
                    .map(|c| (commands::body::packs_dir(&c, &app_data_dir), crate::engine::settings::adult_on(&c), crate::packs::off(&c)))
                    .unwrap_or_else(|_| (commands::body::default_packs_dir(&app_data_dir), false, Vec::new()));
                let packs = commands::body::load_packs(&dir, on, &off);
                if !packs.errors.is_empty() {
                    log::warn!("[packs] {}", packs.errors.join("; "));
                }
            }

            // Sessions 30 days in Trash, starred ones aside, go for good (D-249).
            if let Ok(c) = app.state::<library::LibraryState>().db.lock() {
                match commands::chat::empty_due_trash(&c) {
                    Ok(0) => {}
                    Ok(n) => log::info!("[trash] {n} sessions deleted for good after {} days", crate::chat::TRASH_DAYS),
                    Err(e) => log::warn!("[trash] {e}"),
                }
            }

            // Purge worlds and campaigns in trash for >14 days.
            // Expired campaigns: clean their campaign-scoped rows in their world.db.
            if let Ok(expired) = db::purge_expired_campaigns(&index_db) {
                for (campaign_id, world_id) in expired {
                    if let Ok(Some(conn)) = db::open_world_db(&worlds_dir, &world_id) {
                        let _ = db::purge_campaign_scoped_rows(&conn, &campaign_id);
                    }
                }
            }
            // Expired worlds: drop their directory + row entirely.
            let _ = db::purge_expired_worlds(&index_db, &worlds_dir);

            app.manage(DbState {
                index_db: Mutex::new(index_db),
                world_db: Mutex::new(None),
                world_id: Mutex::new(None),
                campaign_id: Mutex::new(None),
                game_system: Mutex::new(None),
                worlds_dir,
                enrichment_plan: Mutex::new(None),
            });

            // Lanes start from .env, then follow any saved setup bindings in
            // library.db (opened above). Changes after startup call apply_lanes.
            let llm = LlmState::from_env();
            let keys = setups::SetupKeys(Box::new(setups::Keychain));
            if let Err(e) = setups::apply_lanes(&app.state::<library::LibraryState>(), &llm, keys.0.as_ref()) {
                log::warn!("[setups] saved setups not applied; lanes stay on .env: {e}");
            }
            app.manage(llm);
            app.manage(keys);
            app.manage(EmbeddingState::new());

            let model_path = audio::model::model_path(&app_data_dir);
            app.manage(audio::AudioState::new(model_path));

            app.manage(surfacing::SurfacingState::new());
            // The render plugin keeps its own files beside the app's, never in library.db.
            app.manage(commands::render::RenderState { dir: app_data_dir.join("render") });
            // The Seams plugin: this install's identity key and its ledger of what a node answered (never in library.db).
            app.manage(commands::seams::SeamsState { dir: app_data_dir.join("seams") });

            // Readings in the background (S2): jobs queued at import, read one
            // by one when a model lane is connected.
            reading_queue::start(app.handle().clone());

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Model chooser (intent 2 — registry-bound)
            model_seats,
            set_model_seat,
            // Model lanes (.env, or a saved setup per lane)
            commands::chat::llm_status,
            commands::chat::llm_check,
            // Unsent text in any box, kept on disk until sent or saved
            commands::drafts::drafts_all,
            commands::drafts::drafts_put,
            commands::gui_scenario::gui_scenario,
            commands::gui_scenario::gui_scenario_ready,
            // Saved model setups (keys in the OS credential store)
            commands::setups::setup_list,
            commands::setups::setup_create,
            commands::setups::setup_update,
            commands::setups::setup_hide,
            commands::setups::setup_clear_key,
            commands::setups::lane_bind,
            commands::setups::setup_test,
            commands::setups::setup_try,
            // Chat sessions (Play home → Converse)
            commands::chat::chat_list,
            commands::chat::chat_list_with,
            commands::chat::chat_get,
            commands::chat::chat_create,
            commands::chat::chat_set_player,
            commands::chat::chat_switch_member_version,
            commands::chat::chat_switch_player_version,
            commands::encounter::encounter_get,
            commands::encounter::encounter_start,
            commands::encounter::encounter_say,
            commands::body::body_view,
            commands::body::body_pack,
            commands::body::body_track,
            commands::body::body_do,
            commands::body::body_settle,
            commands::body::body_item_accept,
            commands::body::body_item_decline,
            commands::body::body_anchor,
            commands::body::body_scene,
            commands::body::body_age,
            commands::body::body_parts,
            commands::body::body_part_add,
            commands::body::body_part_remove,
            commands::body::body_attr,
            commands::body::body_port,
            commands::body::body_unknown_verbs,
            commands::body::body_ease,
            commands::body::body_packs_reload,
            commands::body::packs_set_on,
            commands::body::settings_packs_get,
            commands::body::settings_packs_set,
            commands::body::settings_adult_get,
            commands::body::settings_adult_set,
            commands::encounter::encounter_declare,
            commands::encounter::encounter_resolve,
            commands::encounter::encounter_hand,
            commands::encounter::encounter_aside,
            commands::encounter::encounter_end,
            commands::encounter::encounter_rest,
            commands::rules::rules_get,
            commands::rules::rules_set,
            commands::rules::rules_preset,
            commands::budget::budget_get,
            commands::settings::settings_get,
            commands::settings::settings_set,
            commands::settings::settings_bundle_set,
            commands::settings::settings_export,
            commands::settings::settings_import,
            commands::settings::first_run_state,
            commands::bundles::content_get,
            commands::bundles::bundle_apply,
            commands::bundles::bundle_remove,
            commands::bundles::bundle_edit,
            commands::bundles::bundle_save_as,
            commands::bundles::bundle_export,
            commands::bundles::bundle_import,
            commands::bundles::bundle_assets,
            commands::seams::seams_status,
            commands::seams::seams_mint,
            commands::seams::seams_rename,
            commands::seams::seams_register,
            commands::seams::seams_backup,
            commands::seams::seams_import,
            commands::seams::seams_emit,
            commands::seams::seams_lines,
            commands::seams::seams_lineage,
            commands::seams::seams_check_use,
            commands::seams::seams_log,
            commands::seams::seams_raw,
            commands::seams::seams_recheck,
            commands::community::community_list,
            commands::community::community_detail,
            commands::community::community_preview,
            commands::community::community_share,
            commands::community::community_take,
            commands::community::community_hooks,
            commands::render::render_slot_get,
            commands::render::render_slot_save,
            commands::render::render_slot_validate,
            commands::render::render_slot_ack,
            commands::render::render_slot_raise,
            commands::render::render_portrait_start,
            commands::render::render_portrait_get,
            commands::render::render_portrait_latest,
            commands::render::render_portrait_say,
            commands::render::render_portrait_vary,
            commands::render::render_portrait_back,
            commands::render::render_portrait_accept,
            commands::render::render_portrait_state,
            commands::render::render_artifact_get,
            commands::render::plugins_get,
            commands::powers::powers_view,
            commands::powers::power_claim,
            commands::powers::powers_use,
            commands::powers::powers_wrap,
            commands::powers::power_card_get,
            commands::powers::power_card_set,
            commands::powers::power_suggest,
            commands::trackers::trackers_view,
            commands::trackers::tracker_move,
            commands::trackers::trackers_use,
            commands::trackers::tracker_type_save,
            commands::trackers::tracker_type_remove,
            commands::encounter::encounter_sheet_set,
            commands::encounter::consent_for,
            commands::encounter::overlay_draft,
            commands::encounter::overlay_accept,
            commands::encounter::monster_list,
            commands::encounter::monster_keep,
            commands::encounter::monster_save,
            commands::encounter::monster_forget,
            commands::encounter::monster_draft,
            commands::kinds::kind_list,
            commands::kinds::kind_get,
            commands::kinds::kind_new,
            commands::kinds::kind_save,
            commands::kinds::kind_variant,
            commands::kinds::kind_set_saved,
            commands::kinds::kind_forget,
            commands::kinds::kind_draft_facet,
            commands::kinds::kind_assist,
            commands::kinds::kind_assist_send,
            commands::kinds::kind_assist_resolve,
            commands::kinds::monster_place,
            commands::kinds::monster_name,
            commands::kinds::kind_become_character,
            commands::chat::assistant_ensure,
            commands::create::create_assist,
            commands::create::create_field_defs,
            commands::create::create_assist_send,
            commands::create::create_assist_resolve,
            commands::create::scene_assist,
            commands::create::scene_assist_send,
            commands::create::scene_assist_resolve,
            commands::backstage::backstage_get,
            commands::backstage::backstage_send,
            commands::backstage::backstage_bring,
            commands::backstage::backstage_resolve,
            commands::backstage::backstage_unset,
            commands::backstage::backstage_withdraw,
            commands::create::thing_new,
            commands::create::thing_get,
            commands::create::thing_save,
            commands::create::thing_list,
            commands::create::thing_delete,
            commands::create::thing_snapshot,
            commands::create::thing_export,
            commands::create::thing_assist,
            commands::create::thing_assist_send,
            commands::create::thing_assist_resolve,
            commands::create::create_materials,
            commands::create::create_uses,
            commands::create::create_uses_set,
            commands::create::world_new,
            commands::create::world_get,
            commands::create::world_save,
            commands::create::world_list,
            commands::create::world_delete,
            commands::create::world_snapshot,
            commands::create::world_resolve,
            commands::create::world_reroot,
            commands::create::world_slot_fill,
            commands::create::world_slot_write,
            commands::create::world_export,
            commands::create::world_assist,
            commands::create::world_assist_send,
            commands::create::world_assist_resolve,
            commands::create::world_import_lorebook,
            commands::create::world_vault_export,
            commands::create::world_vault_plan,
            commands::create::world_vault_apply,
            commands::create::world_vault_import_new,
            commands::create::world_vault_owner,
            commands::create::world_vault_set_owner,
            commands::lore::lore_book,
            commands::lore::lore_set,
            commands::lore::lore_accept,
            commands::lore::lore_dismiss,
            commands::lore::lore_ask_sort,
            commands::lore::lore_pulls,
            commands::lore::lore_known,
            commands::lore::lore_edit_entry,
            commands::lore::lorebook_preview,
            commands::lore::lorebook_import,
            commands::lore::lorebook_export_story,
            commands::lore::lore_link,
            commands::lore::lore_unlink,
            commands::lore::lore_about,
            commands::lore::lore_link_options,
            commands::grow::grow_could_be,
            commands::grow::grow_link,
            commands::grow::grow_leave,
            commands::grow::grow_start,
            commands::grow::grow_ask,
            commands::grow::grow_unfollow,
            commands::grow::grow_world_from,
            commands::create::world_derive,
            commands::create::world_seal,
            commands::create::world_bind,
            commands::create::world_bound,
            commands::create::world_from_story,
            commands::create::world_send_canon,
            commands::chat::chat_delete,
            commands::chat::chat_trash,
            commands::chat::chat_restore,
            commands::chat::chat_trash_list,
            commands::chat::chat_delete_cost,
            commands::chat::chat_delete_for_good,
            commands::chat::chat_star,
            commands::chat::chat_order,
            commands::chat::chat_rename,
            commands::chat::chat_branch,
            commands::chat::chat_send,
            commands::chat::chat_next_speaker,
            commands::chat::chat_retry,
            commands::chat::chat_continue,
            commands::chat::chat_context,
            commands::canon::canon_get,
            commands::canon::canon_set_state,
            commands::canon::canon_edit,
            commands::canon::canon_add,
            commands::canon::canon_remove,
            commands::canon::canon_resolve,
            commands::canon::canon_record_now,
            // Sittings and the Journal (Kyma Canon)
            commands::journal::sitting_get,
            commands::journal::sitting_end,
            commands::digest::session_digest,
            commands::digest::session_digest_export,
            commands::digest::session_digest_markdown_export,
            commands::digest::digest_folder_get,
            commands::digest::digest_folder_set,
            commands::digest::digest_auto_write_get,
            commands::digest::digest_auto_write_set,
            commands::digest::seam_sessions_of,
            commands::digest::seam_import,
            commands::digest::seam_hold,
            commands::digest::seam_handed_back,
            commands::journal::sitting_reopen,
            commands::journal::sitting_next,
            commands::journal::journal_get,
            commands::journal::journal_keep,
            commands::journal::journal_set_clue,
            commands::journal::journal_remove,
            commands::journal::journal_note,
            commands::journal::journal_note_remove,
            commands::journal::journal_all_notes,
            commands::journal::journal_use,
            commands::journal::journal_refs,
            commands::chat::chat_rewind,
            commands::chat::chat_edit,
            commands::chat::chat_turn_beats,
            commands::guide::guide_notes_default_dir,
            commands::guide::guide_test_table,
            commands::guide::guide_tests_waiting,
            commands::guide::guide_tests_list,
            commands::guide::guide_test_verdicts,
            commands::guide::guide_note_file,
            commands::guide::guide_note_discard,
            commands::guide::guide_report,
            commands::chat::chat_set_turn,
            // Character library (Play home roster + import)
            commands::library::library_list,
            commands::library::character_set_age,
            commands::library::character_set_head,
            commands::library::character_archive,
            commands::library::character_restore,
            commands::library::library_list_parts,
            commands::library::character_versions,
            commands::st_chat::st_chat_preview,
            commands::st_chat::st_chat_import,
            commands::st_chat::st_chat_scan_status,
            commands::st_chat::st_chat_scan_canon,
            commands::library::library_flags,
            commands::library::library_create_flag,
            commands::library::library_portrait,
            commands::library::library_mark_seen,
            commands::library::library_import_paths,
            commands::library::library_import_text,
            commands::library::library_resolve,
            commands::library::library_carry_resolve,
            // Create (drafts, versions, export, import check)
            commands::cast::archetypes_catalog,
            commands::cast::archetypes_sample_cast,
            commands::cast::reading_get,
            commands::cast::reading_save,
            commands::cast::reading_clear,
            commands::cast::cast_matrix,
            commands::cast::readings_status,
            commands::cast::reading_request,
            commands::cast::cast_suggest,
            commands::scenes::scene_list,
            commands::scenes::scene_new,
            commands::scenes::scene_get,
            commands::scenes::scene_save,
            commands::scenes::scene_delete,
            commands::scenes::scene_import,
            commands::scenes::scene_situations,
            commands::scenes::scene_clock,
            commands::scenes::scene_play,
            commands::scenes::scene_session_now,
            commands::scenes::scene_beats,
            commands::scenes::scene_beat_fire,
            commands::create::create_drafts,
            commands::create::create_draft_get,
            commands::create::create_draft_new,
            commands::create::create_draft_edit,
            commands::create::character_make_twin,
            commands::create::create_draft_update,
            commands::create::create_draft_abandon,
            commands::create::create_draft_portrait,
            commands::create::create_draft_portrait_url,
            commands::create::create_draft_save,
            commands::create::library_export_ext,
            commands::create::library_export,
            commands::create::library_export_source,
            commands::create::library_agent_checks,
            commands::create::agent_carry_get,
            commands::create::agent_carry_set,
            commands::create::character_held,
            commands::create::character_hold,
            commands::create::character_release,
            commands::create::import_check_cards,
            commands::create::import_check_needs_look,
            commands::create::import_check_fix,
            // ST card import (intent 3 — data-plane)
            commands::stcard::import_st_card,
            // Playground (intent 5 - direct-to-chat)
            commands::playground::playground_roster,
            commands::playground::playground_enter,
            commands::playground::playground_greetings,
            commands::playground::gm_reply_entry,
            // World-info / lorebook (r7 SS3 - AI-free parse->preview->confirm)
            commands::lorebook::worldbook_preview,
            commands::lorebook::worldbook_import_confirm,
            commands::lorebook::list_card_lore_entries,
            commands::lorebook::get_card_persona_instructions,
            commands::lorebook::set_card_persona_instructions,
            // Bulk card import (r7 SS3 - folder/file drop, same pipeline)
            commands::stcard::import_st_cards_preview,
            commands::stcard::import_st_cards_confirm,
            // World commands
            create_world,
            list_worlds,
            list_trashed_worlds,
            open_world,
            rename_world,
            delete_world,
            restore_world,
            purge_world,
            // Campaign commands
            create_campaign,
            list_campaigns,
            list_campaigns_in_world,
            open_campaign,
            rename_campaign,
            delete_campaign,
            restore_campaign,
            update_campaign_game_system,
            update_campaign_seed,
            list_trashed_campaigns,
            purge_campaign,
            // World seed (cosmogonic)
            set_seed,
            set_seed_axis,
            get_seed,
            seal_world,
            commands::explore::explore,
            commands::explore::accept_cards,
            commands::explore::reject_cards,
            commands::explore::get_exploration_state,
            commands::explore::list_exploration_exchanges,
            commands::cards::list_world_cards,
            commands::cards::get_world_card,
            commands::cards::create_world_card,
            commands::cards::update_world_card,
            commands::cards::delete_world_card,
            commands::cards::get_world_graph,
            commands::cards::toggle_learned_visible,
            commands::cards::set_card_anchor,
            commands::cards::list_anchor_cards,
            commands::cards::set_campaign_plot_seed,
            commands::cards::list_campaign_plot_seed_cards,
            commands::cards::get_player_world_cards,
            commands::cards::get_player_world_card,
            commands::cards::set_known_visibility,
            commands::cards::get_known_visibility,
            commands::cards::get_character_world_cards,
            commands::cards::get_character_world_card,
            commands::links::resolve_entity_links,
            commands::links::get_card_breadcrumb,
            commands::edges::create_edge,
            commands::edges::update_edge,
            commands::edges::delete_edge,
            commands::edges::list_edges_for_card,
            commands::summary::get_world_summary,
            commands::search::search_world,
            commands::review::generate_session_flags,
            commands::review::list_session_flags,
            commands::review::resolve_flag,
            commands::review::generate_session_summary,
            commands::review::surface_threads,
            commands::sessions::create_session,
            commands::sessions::list_sessions,
            commands::sessions::get_session,
            commands::sessions::get_active_session,
            commands::sessions::end_session,
            commands::sessions::close_session,
            commands::sessions::update_session_summary,
            commands::sessions::add_session_entry,
            commands::sessions::session_gm_reply,
            commands::sessions::list_session_entries,
            commands::sessions::update_session_entry,
            commands::sessions::delete_session_entry,
            commands::audio::get_model_status,
            commands::audio::download_model,
            commands::audio::is_recording,
            commands::audio::start_recording,
            commands::audio::stop_recording,
            commands::audio::reset_surfacing,
            commands::character::create_character,
            commands::character::list_characters,
            commands::character::get_character,
            commands::character::list_character_exchanges,
            commands::character::submit_character,
            commands::character::approve_character,
            commands::character::reject_character,
            commands::character::character_explore,
            commands::creation::generate_next_scenario,
            commands::creation::submit_scenario_answer,
            commands::creation::get_behavioral_record,
            commands::creation::list_creation_scenarios,
            commands::creation::list_creation_answers,
            commands::creation::reveal_skeleton,
            commands::creation::complete_seed_qa,
            commands::creation::synthesize_backstory,
            commands::creation::synthesize_gm_notes,
            commands::creation::get_gm_notes,
            commands::creation::set_conversation_shared,
            commands::creation::get_conversation_shared,
            commands::propagation::propagation_plan,
            commands::propagation::propagation_draft,
            commands::propagation::propagation_apply,
            commands::propagation::propagation_undo,
            commands::digestion::digest_card,
            commands::digestion::digest_world_cmd,
            commands::digestion::digest_preview,
            commands::game_systems::roll_oracle,
            commands::game_systems::list_oracle_tables,
            commands::game_systems::list_assets,
            commands::game_systems::list_moves,
            commands::game_systems::update_card_metadata,
            commands::game_systems::mark_vow_progress,
            // Enrichment commands
            commands::enrichment::enrichment_plan,
            commands::enrichment::enrichment_draft_chunk,
            commands::enrichment::enrichment_apply,
            commands::enrichment::enrichment_undo,
            // World primitives (Distributed Grounding)
            commands::world_primitives::derive_world_primitives,
            commands::world_primitives::list_world_primitives,
            commands::world_primitives::accept_world_primitive,
            commands::world_primitives::reject_world_primitive,
            commands::world_primitives::edit_accepted_world_primitive,
            commands::world_primitives::delete_world_primitive,
            commands::world_primitives::create_manual_primitive,
            commands::world_primitives::get_card_primitive_decomposition,
            commands::world_primitives::primitive_summary,
            // Corroboration commands (cross-node-corroboration-v0, KymaWorldAdapter)
            commands::corroboration::list_world_archetype_primitives,
            commands::corroboration::upsert_world_archetype_primitive,
            commands::corroboration::delete_world_archetype_primitive,
            commands::corroboration::seed_world_archetype_primitives,
            commands::corroboration::corroborate_card,
            commands::corroboration::corroborate_character,
            // WWN game system commands
            commands::game_systems::list_wwn_classes,
            commands::game_systems::list_wwn_foci,
            commands::game_systems::list_wwn_faction_assets,
            commands::game_systems::suggest_faction_actions,
            commands::game_systems::compute_faction_income,
            commands::game_systems::instantiate_wwn_character,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
