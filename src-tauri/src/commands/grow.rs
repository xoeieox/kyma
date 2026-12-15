//! Tauri commands for growing from a lorebook (B2). Logic lives in
//! `crate::grow` (app). A book's owner comes from the screen as a kind
//! (`character` or `world`) and an id, as in `commands/lore.rs`.

use crate::grow::{self, CouldBe, Grown};
use crate::library::LibraryState;
use crate::llm::anthropic::ApiMessage;
use crate::llm::LlmState;
use crate::lore::Own;

/// This could be…: what a book names that could be an asset, and what you chose.
#[tauri::command]
pub fn grow_could_be(owner_kind: String, owner_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Vec<CouldBe>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    grow::could_be(&conn, Own::parse(&owner_kind, &owner_id)?)
}

/// Link: it's one you already have (`kind`, `id`).
#[tauri::command]
pub fn grow_link(owner_kind: String, owner_id: String, name: String, kind: String, id: String, lib: tauri::State<'_, LibraryState>) -> Result<Vec<CouldBe>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    grow::link(&conn, Own::parse(&owner_kind, &owner_id)?, &name, &kind, &id)
}

/// Leave as lore, or (`left` false) offer it again.
#[tauri::command]
pub fn grow_leave(owner_kind: String, owner_id: String, name: String, left: bool, lib: tauri::State<'_, LibraryState>) -> Result<Vec<CouldBe>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    grow::leave(&conn, Own::parse(&owner_kind, &owner_id)?, &name, left)
}

/// Grow: make it in Create; the screen opens what comes back.
#[tauri::command]
pub fn grow_start(owner_kind: String, owner_id: String, name: String, lib: tauri::State<'_, LibraryState>) -> Result<Grown, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    grow::grow(&conn, Own::parse(&owner_kind, &owner_id)?, &name)
}

/// Ask Kyma what else the book could be (one background call).
#[tauri::command]
pub async fn grow_ask(owner_kind: String, owner_id: String, lib: tauri::State<'_, LibraryState>, llm: tauri::State<'_, LlmState>) -> Result<Vec<CouldBe>, String> {
    let prompt = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let own = Own::parse(&owner_kind, &owner_id)?;
        let name = crate::lore::asset_name(&conn, &owner_kind, &owner_id).ok_or_else(|| format!("That {owner_kind} isn't in the library any more."))?;
        grow::ask_prompt(&conn, own, &name)?
    };
    let (cfg, _) = crate::llm::ask::background_lane(&llm).ok_or_else(|| crate::llm::NOT_CONFIGURED.to_string())?;
    let msgs = vec![ApiMessage { role: "user".into(), content: prompt }];
    let (text, _) = crate::llm::trace::stage("lore.could_be", "utility", crate::llm::ask::ask_model(&llm.client, &cfg, grow::ASK_SYSTEM, msgs)).await?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    grow::take_ask(&conn, Own::parse(&owner_kind, &owner_id)?, &text)
}

/// Undo a card taking a grown character as its version: keep both.
#[tauri::command]
pub fn grow_unfollow(card_id: String, lib: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    grow::unfollow(&conn, &card_id)
}

/// Grow a world from this: a new world with it pulled in; returns the world's id.
#[tauri::command]
pub fn grow_world_from(kind: String, id: String, lib: tauri::State<'_, LibraryState>) -> Result<String, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    Ok(grow::world_from(&conn, &kind, &id)?.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tauri::{test, Manager};

    #[tokio::test]
    async fn ask_kyma_reads_a_worlds_book_and_grow_opens_what_it_made() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let w = crate::world::new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        let mut edit = crate::world::get(&conn, &w.id).unwrap();
        edit.entries = vec![crate::world::Entry { id: "bell".into(), kind: "history".into(), title: "The bell".into(), text: "The Drowned Bell rings at the turn.".into(), origin: "desk".into(), ..Default::default() }];
        crate::world::save(&conn, edit).unwrap();
        let app = test::mock_app();
        app.manage(LibraryState { db: Mutex::new(conn) });
        let lane = crate::llm::LlmConfig {
            api_key: String::new(),
            model: "scripted".into(),
            max_tokens: crate::llm::config::DEFAULT_MAX_TOKENS,
            context_window: None,
            provider: crate::llm::Provider::OpenaiCompatible,
            base_url: format!("{}b2-could-be", crate::llm::script::PREFIX),
            connect_timeout_secs: 10,
            request_timeout_secs: 300,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        };
        crate::llm::script::install(
            "b2-could-be",
            vec![crate::llm::script::Recorded {
                stage: "lore.could_be".into(),
                kind: Some("utility".into()),
                reply: r#"{"could_be": [{"name": "The Drowned Bell", "kind": "item", "uids": ["bell"]}]}"#.into(),
                ..Default::default()
            }],
        );
        app.manage(LlmState { config: Mutex::new(None), utility: Mutex::new(Some(lane)), client: reqwest::Client::new() });
        let lib = app.state::<LibraryState>();
        assert!(grow_could_be("world".into(), w.id.clone(), lib.clone()).unwrap().is_empty(), "a history names nothing on its own");
        let list = grow_ask("world".into(), w.id.clone(), lib.clone(), app.state::<LlmState>()).await.unwrap();
        assert_eq!((list[0].name.as_str(), list[0].kind.as_str(), list[0].by.as_str()), ("The Drowned Bell", "item", "kyma"));
        let g = grow_start("world".into(), w.id.clone(), "The Drowned Bell".into(), lib.clone()).unwrap();
        assert_eq!(g.kind, "item");
        let wid = grow_world_from("item".into(), g.id.clone(), lib.clone()).unwrap();
        assert_eq!(crate::world::get(&lib.inner().db.lock().unwrap(), &wid).unwrap().name, "The world of The Drowned Bell");
        assert!(grow_unfollow("nobody".into(), lib).is_err());
    }
}
