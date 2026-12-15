//! Power commands (slice 5): the session's sheet, the player's uses and clicks
//! (through the same gate as the cast's claims), the wrap that saves growth
//! into the character's next version, and a card's abilities for the Reader
//! and Create. Thin wrappers around `mods::powers` and `app::powers`.

use serde::Serialize;

use crate::library::LibraryState;
use crate::powers::types;
use crate::powers::view::{self, CardAbility, View};

#[derive(Debug, Clone, Serialize)]
pub struct UseResult {
    pub view: View,
    /// Why the gate turned the claim back, in words; none when it landed.
    pub refusal: Option<RefusalView>,
    /// Refusals of the effects the use handed on (another mod's words), if any.
    pub effect_refusals: Vec<RefusalView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RefusalView {
    pub reason: String,
    pub say: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sheet {
    pub view: View,
    /// People whose changes the next wrap would save onto their card.
    pub pending: Vec<String>,
}

#[tauri::command]
pub fn powers_view(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Sheet, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    sheet_in(&conn, &session_id)
}

pub fn sheet_in(conn: &rusqlite::Connection, session_id: &str) -> Result<Sheet, String> {
    Ok(Sheet { view: view::view_of(conn, session_id)?, pending: crate::app::powers::pending(conn, session_id) })
}

/// A claim line from the player or the table ("Mara: use(smite, why=...)"). `force` is the seat's
/// table authority: it sets aside a limit, a need or not knowing the ability, never the cost.
#[tauri::command]
pub fn power_claim(session_id: String, claim: String, force: Option<bool>, lib: tauri::State<'_, LibraryState>) -> Result<UseResult, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    claim_in(&conn, &session_id, &claim, force.unwrap_or(false))
}

pub fn claim_in(conn: &rusqlite::Connection, session_id: &str, claim: &str, force: bool) -> Result<UseResult, String> {
    let c = crate::claims::parse_line(claim).ok_or("Write a use as Name: use(ability).")?;
    let at = crate::powers::last_line(conn, session_id);
    if force {
        crate::gate::force(crate::mods::ALL, conn, session_id, at.as_deref(), &super::body::table_seat(conn, session_id), &c)?;
        return Ok(UseResult { view: view::view_of(conn, session_id)?, refusal: None, effect_refusals: vec![] });
    }
    let pass = crate::gate::commit(crate::mods::ALL, conn, session_id, "pc", at.as_deref(), Some(crate::gate::PLAYER), std::slice::from_ref(&c), false)?;
    let mut mine = pass.refused.into_iter().map(|(raw, r)| (raw == c.raw, RefusalView { reason: r.reason, say: r.say }));
    let all: Vec<(bool, RefusalView)> = mine.by_ref().collect();
    let refusal = all.iter().find(|(own, _)| *own).map(|(_, r)| r.clone());
    let effect_refusals = all.into_iter().filter(|(own, _)| !*own).map(|(_, r)| r).collect();
    Ok(UseResult { view: view::view_of(conn, session_id)?, refusal, effect_refusals })
}

/// Which abilities this session lets characters use: the `powers.use` setting, at session level.
#[tauri::command]
pub fn powers_use(session_id: String, ids: String, lib: tauri::State<'_, LibraryState>) -> Result<Sheet, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let defs = crate::registry::all_defs(&crate::mods::rule_defs());
    let def = crate::registry::find(&defs, "powers.use")?;
    let v = crate::registry::normalize(def, &ids)?;
    crate::registry::set(&conn, def, crate::registry::Scope::Session, &session_id, if v.is_empty() { None } else { Some(&v) }, "session")?;
    sheet_in(&conn, &session_id)
}

/// Save what the session changed into each character's next version (a wrap).
#[tauri::command]
pub fn powers_wrap(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<crate::app::powers::WrapResult, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::app::powers::wrap(&conn, &session_id)
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogEntry {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub rated: bool,
    pub top: i64,
    pub steps: Vec<String>,
    pub meaning: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CardSheet {
    pub id: String,
    pub abilities: Vec<CardAbility>,
    /// What the loaded packs offer, for the picker.
    pub catalog: Vec<CatalogEntry>,
}

fn catalog() -> Vec<CatalogEntry> {
    types::loaded()
        .abilities()
        .into_iter()
        .map(|a| CatalogEntry { id: a.id.clone(), label: a.label.clone(), kind: a.kind.word().into(), rated: a.rated(), top: a.top(), steps: a.rating.as_ref().map(|r| r.steps.clone()).unwrap_or_default(), meaning: a.meaning.clone() })
        .collect()
}

pub fn card_sheet_in(conn: &rusqlite::Connection, id: &str) -> Result<CardSheet, String> {
    let json: String = conn.query_row("SELECT card_json FROM character WHERE id = ?1", rusqlite::params![id], |r| r.get(0)).map_err(|_| "That character isn't in the library.".to_string())?;
    Ok(CardSheet { id: id.into(), abilities: view::card_sheet(&json), catalog: catalog() })
}

/// A card's abilities, and what the packs in play could add.
#[tauri::command]
pub fn power_card_get(character_id: String, lib: tauri::State<'_, LibraryState>) -> Result<CardSheet, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    card_sheet_in(&conn, &character_id)
}

/// Add an ability to a saved character, change its rank, or (`rank` none) take it off: a new
/// version of the character, as a lorebook edit makes one. The sheet comes back for the new version.
#[tauri::command]
pub fn power_card_set(character_id: String, ability: String, rank: Option<i64>, lib: tauri::State<'_, LibraryState>) -> Result<CardSheet, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let new_id = crate::app::powers::set_rank(&conn, &character_id, &ability, rank)?;
    card_sheet_in(&conn, &new_id)
}

/// Abilities from the loaded packs that fit a card (Kyma's own reading of the card's words).
#[tauri::command]
pub fn power_suggest(character_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Vec<crate::app::powers::Suggestion>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::app::powers::suggest(&conn, &character_id)
}
