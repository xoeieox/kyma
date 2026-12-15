//! Tauri commands for saved model setups and lane bindings. Logic lives in
//! `crate::setups`; these lock, call, and unlock. The library lock is never
//! held across a model call or while lanes are rebuilt.
//!
//! Nothing here returns a key. Reads carry `key_hint` only.

use tauri::State;

use crate::commands::chat::check_config;
use crate::library::LibraryState;
use crate::llm::anthropic;
use crate::llm::config::Lane;
use crate::llm::LlmConfig;
use crate::llm::{self, LlmState, Provider};
use crate::setups::{self, ModelSetup, SetupInput, SetupKeys};

fn lane_of(lane: &str) -> Result<Lane, String> {
    match lane {
        "chat" => Ok(Lane::Chat),
        "utility" => Ok(Lane::Utility),
        _ => Err(format!("Unknown lane {lane:?}.")),
    }
}

/// Rebuild both lanes so a bind, edit, hide or key change applies at once.
fn refresh(lib: &LibraryState, llm: &LlmState, keys: &SetupKeys) -> Result<(), String> {
    setups::apply_lanes(lib, llm, keys.0.as_ref())
        .map_err(|e| format!("Saved, but the model lanes could not be updated: {e}"))?;
    // A lane may have just been connected: readings waiting for one can start.
    crate::reading_queue::wake();
    Ok(())
}

/// Visible setups. Reads the hint from the row; never touches the key store.
#[tauri::command]
pub fn setup_list(lib: State<'_, LibraryState>) -> Result<Vec<ModelSetup>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    setups::list(&conn)
}

#[tauri::command]
pub fn setup_create(
    input: SetupInput,
    lib: State<'_, LibraryState>,
    keys: State<'_, SetupKeys>,
) -> Result<ModelSetup, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    setups::create(&conn, keys.0.as_ref(), &input)
}

#[tauri::command]
pub fn setup_update(
    id: String,
    input: SetupInput,
    lib: State<'_, LibraryState>,
    llm: State<'_, LlmState>,
    keys: State<'_, SetupKeys>,
) -> Result<ModelSetup, String> {
    let setup = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        setups::update(&conn, keys.0.as_ref(), &id, &input)?
    };
    refresh(&lib, &llm, &keys)?;
    Ok(setup)
}

#[tauri::command]
pub fn setup_hide(
    id: String,
    lib: State<'_, LibraryState>,
    llm: State<'_, LlmState>,
    keys: State<'_, SetupKeys>,
) -> Result<(), String> {
    {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        setups::hide(&conn, &id)?;
    }
    refresh(&lib, &llm, &keys)
}

/// Remove a setup's saved key. The setup stays, without a key.
#[tauri::command]
pub fn setup_clear_key(
    id: String,
    lib: State<'_, LibraryState>,
    llm: State<'_, LlmState>,
    keys: State<'_, SetupKeys>,
) -> Result<(), String> {
    {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        setups::clear_key(&conn, keys.0.as_ref(), &id)?;
    }
    refresh(&lib, &llm, &keys)
}

/// Bind a lane ("chat" or "utility") to a setup, or to .env when `setup_id`
/// is null.
#[tauri::command]
pub fn lane_bind(
    lane: String,
    setup_id: Option<String>,
    lib: State<'_, LibraryState>,
    llm: State<'_, LlmState>,
    keys: State<'_, SetupKeys>,
) -> Result<(), String> {
    let lane = lane_of(&lane)?;
    {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        setups::bind_lane(&conn, lane, setup_id.as_deref())?;
    }
    refresh(&lib, &llm, &keys)
}

/// The one test both Test buttons run. OpenAI-compatible: the models the
/// endpoint serves (Check connection). Anthropic: a model-list call with the
/// key, since a valid key is the only thing it checks. A refused key says so
/// by name. Nothing is written here.
async fn test_config(client: &reqwest::Client, cfg: &LlmConfig) -> Result<Vec<String>, String> {
    if cfg.provider == Provider::Anthropic && cfg.api_key.is_empty() {
        let name = cfg.setup_name.as_deref().unwrap_or("this setup");
        return Err(format!("Add a key for {name} before testing it."));
    }
    match cfg.provider {
        Provider::Anthropic => {
            anthropic::probe_key(client, cfg).await.map_err(|e| llm::lane_error(cfg, e))?;
            Ok(vec![cfg.model.clone()])
        }
        Provider::OpenaiCompatible => check_config(cfg).await.map_err(|e| llm::lane_error(cfg, e)),
    }
}

/// Test a saved setup's connection without binding it.
#[tauri::command]
pub async fn setup_test(
    id: String,
    lib: State<'_, LibraryState>,
    llm: State<'_, LlmState>,
    keys: State<'_, SetupKeys>,
) -> Result<Vec<String>, String> {
    let cfg = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let setup = setups::visible(&conn, &id)?;
        let key = setups::stored_key(keys.0.as_ref(), &setup)?;
        setups::config_for_setup(&|k: &str| std::env::var(k).ok(), keys.0.as_ref(), &setup, key)?
    };
    test_config(&llm.client, &cfg).await
}

/// Test the form's contents without saving them. The key is the form's key,
/// or the saved key for `id` (the setup being edited) when the form's is blank.
/// Writes nothing to the database or the key store.
#[tauri::command]
pub async fn setup_try(
    input: SetupInput,
    id: Option<String>,
    llm: State<'_, LlmState>,
    keys: State<'_, SetupKeys>,
) -> Result<Vec<String>, String> {
    let cfg = setups::config_for_try(&|k: &str| std::env::var(k).ok(), keys.0.as_ref(), &input, id.as_deref())?;
    test_config(&llm.client, &cfg).await
}
