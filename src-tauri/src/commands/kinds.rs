//! Monster kinds (r3): made in Create › Monster, varied, placed in fights.
//! What a kind is lives in `engine::kinds`; each loaded mod checks its own
//! slot (`Mod::facet`, `check_facet`) and drafts it from the kind's words.

use serde::Serialize;
use serde_json::Value;

use crate::encounter;
use crate::kinds::{self, Facet, Kind};
use crate::library::LibraryState;
use crate::llm::anthropic::ApiMessage;
use crate::llm::config::Lane;
use crate::llm::LlmState;
use crate::mods::ALL;
use crate::play::lane_cfg;

/// One kind for the editor: as stored (yours to edit), as play reads it
/// (folded through its variants), the slots of the mods loaded now, and its
/// family (parent name, variants).
#[derive(Debug, Serialize)]
pub struct KindView {
    pub kind: Kind,
    pub resolved: Kind,
    pub facets: Vec<Facet>,
    pub parent_name: Option<String>,
    pub variants: Vec<(String, String)>,
    /// How many instances of it sessions hold.
    pub placed: i64,
}

pub(crate) fn view(conn: &rusqlite::Connection, id: &str) -> Result<KindView, String> {
    let kind = kinds::get(conn, id)?;
    let resolved = kinds::resolved(conn, id)?;
    let parent_name = kind.extends.as_deref().and_then(|p| kinds::get(conn, p).ok()).map(|p| p.name);
    let mut st = conn.prepare("SELECT id, name FROM monster_kind WHERE extends = ?1 ORDER BY name").map_err(|e| e.to_string())?;
    let variants = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    let placed: i64 = conn.query_row("SELECT COUNT(*) FROM monster WHERE kind_id = ?1", [id], |r| r.get(0)).map_err(|e| e.to_string())?;
    Ok(KindView { kind, resolved, facets: kinds::facets(ALL), parent_name, variants, placed })
}

/// Your kinds, saved ones first. Older monsters become kinds on the way.
#[tauri::command]
pub fn kind_list(lib: tauri::State<'_, LibraryState>) -> Result<Vec<Kind>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    encounter::adopt_kinds(&conn)?;
    kinds::list(&conn, false)
}

#[tauri::command]
pub fn kind_get(id: String, lib: tauri::State<'_, LibraryState>) -> Result<KindView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    view(&conn, &id)
}

/// A new kind with just a name (Create's front page), saved to your roster.
#[tauri::command]
pub fn kind_new(name: String, lib: tauri::State<'_, LibraryState>) -> Result<KindView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let name = if name.trim().is_empty() { "New monster".to_string() } else { name };
    let k = kinds::save(&conn, &Kind { name, saved: true, ..Default::default() })?;
    view(&conn, &k.id)
}

/// Save your edit: each loaded mod checks its slot first.
#[tauri::command]
pub fn kind_save(kind: Kind, lib: tauri::State<'_, LibraryState>) -> Result<KindView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let k = kinds::save(&conn, &kinds::checked(ALL, &kind)?)?;
    view(&conn, &k.id)
}

#[tauri::command]
pub fn kind_variant(parent: String, name: String, lib: tauri::State<'_, LibraryState>) -> Result<KindView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let k = kinds::variant(&conn, &parent, &name)?;
    kinds::set_saved(&conn, &k.id, true)?;
    view(&conn, &k.id)
}

#[tauri::command]
pub fn kind_set_saved(id: String, saved: bool, lib: tauri::State<'_, LibraryState>) -> Result<KindView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    kinds::set_saved(&conn, &id, saved)?;
    view(&conn, &id)
}

/// Forget a kind nothing uses; false if it has variants, instances or is saved.
#[tauri::command]
pub fn kind_forget(id: String, lib: tauri::State<'_, LibraryState>) -> Result<bool, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    kinds::forget(&conn, &id)
}

/// Kyma drafts one section of a mod's slot from the kind's words. Nothing is
/// saved: the editor shows it for you to accept or change.
#[tauri::command]
pub async fn kind_draft_facet(
    id: String,
    slot: String,
    section: String,
    lib: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, LlmState>,
) -> Result<Value, String> {
    let (system, about) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let k = kinds::resolved(&conn, &id)?;
        kinds::draft_ask(ALL, &k, &slot, &section).ok_or("Kyma can't draft that part.")?
    };
    let cfg = lane_cfg(&llm, Lane::Chat)?;
    let (reply, _) = crate::llm::trace::stage("assist.monster_part", "chat", crate::assist::ask_model(&llm.client, &cfg, &system, vec![ApiMessage { role: "user".into(), content: about }])).await?;
    kinds::draft_read(ALL, &slot, &section, &reply)
}

/// Place `count` of a kind in a session's fight setup ("three goblins").
#[tauri::command]
pub fn monster_place(session_id: String, kind_id: String, count: Option<usize>, lib: tauri::State<'_, LibraryState>) -> Result<super::encounter::Monsters, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    encounter::place_kind(&conn, &session_id, &kind_id, count.unwrap_or(1))?;
    let (here, saved) = encounter::monsters(&conn, &session_id)?;
    Ok(super::encounter::Monsters { here, saved })
}

/// A creature of a kind that speaks, or is named, becomes a character that
/// records its kind (D-222, D-296). A mindless kind needs `speaks`; None means
/// it stays a monster. The same name finds the character already made.
#[tauri::command]
pub fn kind_become_character(kind_id: String, name: String, speaks: Option<bool>, session_id: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<Option<crate::species::Became>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::species::become_character(&conn, &kind_id, &name, speaks.unwrap_or(false), session_id.as_deref())
}

/// Name a placed creature. It keeps its place in the fight; if it is of a
/// sentient kind (or has spoken), it also becomes a character.
#[tauri::command]
pub fn monster_name(session_id: String, id: String, name: String, speaks: Option<bool>, lib: tauri::State<'_, LibraryState>) -> Result<NamedMonster, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let m = encounter::monster(&conn, &id)?;
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("A name can't be empty.".into());
    }
    conn.execute("UPDATE monster SET name = ?2 WHERE id = ?1", rusqlite::params![id, name]).map_err(|e| e.to_string())?;
    let character = match m.kind_id.as_deref() {
        Some(k) => crate::species::become_character(&conn, k, &name, speaks.unwrap_or(false), Some(&session_id))?,
        None => None,
    };
    let (here, saved) = encounter::monsters(&conn, &session_id)?;
    Ok(NamedMonster { monsters: super::encounter::Monsters { here, saved }, character })
}

#[derive(Debug, Serialize)]
pub struct NamedMonster {
    pub monsters: super::encounter::Monsters,
    pub character: Option<crate::species::Became>,
}

/// Kyma's first line on a kind, written without a model. Shows the
/// conversation when it's empty (`open`, the default).
#[tauri::command]
pub fn kind_assist(id: String, open: Option<bool>, lib: tauri::State<'_, LibraryState>) -> Result<crate::kind_assist::KindAssistView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let v = crate::kind_assist::view(&conn, &id)?;
    if v.turns.is_empty() && open.unwrap_or(true) {
        let k = kinds::get(&conn, &id)?;
        crate::kind_assist::append(&conn, &id, "kyma", &crate::kind_assist::opening(&k), &[], &[])?;
        return crate::kind_assist::view(&conn, &id);
    }
    Ok(v)
}

#[tauri::command]
pub async fn kind_assist_send(
    id: String,
    line: String,
    focus: Option<Vec<String>>,
    lib: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, LlmState>,
) -> Result<crate::kind_assist::KindAssistView, String> {
    kind_assist_send_in(id, line, focus, &lib, &llm).await
}

/// As `kind_assist_send`, without Tauri (replay fixtures, headless runs).
pub async fn kind_assist_send_in(
    id: String,
    line: String,
    focus: Option<Vec<String>>,
    lib: &LibraryState,
    llm: &LlmState,
) -> Result<crate::kind_assist::KindAssistView, String> {
    let (system, messages) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let focus = focus.unwrap_or_default();
        if !line.trim().is_empty() || !focus.is_empty() {
            let names: Vec<&str> = focus.iter().filter_map(|k| crate::kind_assist::label(k)).collect();
            let said = if names.is_empty() { line.trim().to_string() } else { format!("{}\n\n(About: {})", line.trim(), names.join(", ")).trim().to_string() };
            crate::kind_assist::append(&conn, &id, "you", &said, &[], &[])?;
        }
        let v = crate::kind_assist::view(&conn, &id)?;
        let materials = crate::materials::text(&conn, "monster", &id);
        let resolved = kinds::resolved(&conn, &id)?;
        (crate::kind_assist::system_prompt(&resolved, v.kind.parent_name.as_deref(), &materials), crate::kind_assist::messages(&v.turns))
    };
    let cfg = lane_cfg(llm, Lane::Chat)?;
    let done = crate::llm::trace::stage("assist.monster", "chat", crate::assist::ask_model_full(&llm.client, &cfg, &system, messages)).await?;
    let (text, truncated) = (done.text.clone(), done.truncated);
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let k = kinds::get(&conn, &id)?;
    let (text, next) = crate::assist::take_next(crate::assist::drop_unfinished(&text));
    let (mut prose, proposals, dropped) = crate::kind_assist::parse_reply(&text, &k);
    if !dropped.is_empty() {
        log::info!("[kind_assist_send] dropped proposals: {dropped:?}");
    }
    if prose.is_empty() && proposals.is_empty() {
        prose = crate::assist::nothing_read(truncated, &dropped);
    } else if truncated {
        prose = format!("{prose}\n\n(The model hit its length limit here, so a suggestion or two may be missing. Ask again to continue.)");
    }
    let row = crate::kind_assist::append(&conn, &id, "kyma", &prose, &proposals, &next)?;
    crate::replies::record(&conn, crate::replies::Row { surface: "monster", owner_id: &id, table: "kind_turn", id: &row, step: "replying", lane: "chat" }, &done)?;
    crate::kind_assist::view(&conn, &id)
}

#[tauri::command]
pub fn kind_assist_resolve(
    id: String,
    proposal_id: String,
    accept: bool,
    value: Option<Value>,
    lib: tauri::State<'_, LibraryState>,
) -> Result<crate::kind_assist::KindAssistView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::kind_assist::resolve(&conn, &id, &proposal_id, accept, value)
}
