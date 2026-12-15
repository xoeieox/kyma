//! Tauri commands for Create (drafts, versions, export, import check).
//! Logic lives in `crate::create`; these are thin, lock-and-call wrappers.

use std::path::PathBuf;

use serde_json::Value;

use crate::create::{self, CharacterFields, CheckedCard, Draft, DraftSummary, Provenance};
use crate::library::{LibraryState, NamedRef};

#[tauri::command]
pub fn create_drafts(state: tauri::State<'_, LibraryState>) -> Result<Vec<DraftSummary>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    create::list_drafts(&conn)
}

/// The fields Create offers a card (D-189): Kyma's canonical ones, then each
/// loaded pack's. Gated pack fields only with gated content on; Create shows
/// them once the card's age is 18 or over.
#[derive(Debug, Clone, serde::Serialize)]
pub struct FieldDefs {
    pub canonical: Vec<crate::engine::fields::FieldDef>,
    pub packs: Vec<crate::engine::fields::FieldDef>,
    pub adult_ok: bool,
}

pub fn field_defs(conn: &rusqlite::Connection) -> FieldDefs {
    let adult_ok = crate::engine::settings::adult_on(conn);
    let packs = crate::body::pack::overlay_fields().into_iter().filter(|f| adult_ok || !f.gated).collect();
    FieldDefs { canonical: crate::engine::fields::canonical(), packs, adult_ok }
}

#[tauri::command]
pub fn create_field_defs(state: tauri::State<'_, LibraryState>) -> Result<FieldDefs, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    Ok(field_defs(&conn))
}

#[tauri::command]
pub fn create_draft_get(id: String, state: tauri::State<'_, LibraryState>) -> Result<Draft, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    create::get_draft(&conn, &id)
}

/// Start ↵ on the front page: a character draft with the line as its description.
#[tauri::command]
pub fn create_draft_new(line: String, state: tauri::State<'_, LibraryState>) -> Result<Draft, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    create::new_draft(&conn, &line)
}

/// Reader Edit: a draft over an existing version (reused if one is open).
#[tauri::command]
pub fn create_draft_edit(character_id: String, state: tauri::State<'_, LibraryState>) -> Result<Draft, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    create::draft_from_character(&conn, &character_id)
}

/// Make a twin (F4, the head-branch case): a new active version child of the
/// version in use, WITHOUT superseding it - the twin is its own character
/// (D-101). The card starts as the head's card; the sidecar, details and
/// portrait carry over.
#[tauri::command]
pub fn character_make_twin(version_id: String, state: tauri::State<'_, LibraryState>) -> Result<NamedRef, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    create::character_make_twin(&conn, &version_id)
}

#[tauri::command]
pub fn create_draft_update(
    id: String,
    fields: CharacterFields,
    provenance: Provenance,
    state: tauri::State<'_, LibraryState>,
) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    create::update_draft(&conn, &id, &fields, &provenance)
}

#[tauri::command]
pub fn create_draft_abandon(id: String, state: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    create::abandon_draft(&conn, &id)
}

/// A portrait from a dropped or picked file (read before the lock).
#[tauri::command]
pub fn create_draft_portrait(id: String, path: String, state: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let meta = std::fs::metadata(&path).map_err(|e| format!("Can't open it ({e})"))?;
    if meta.len() as usize > create::MAX_PORTRAIT_BYTES {
        return Err("That image is larger than 10 MB".to_string());
    }
    let bytes = std::fs::read(PathBuf::from(&path)).map_err(|e| format!("Can't read it ({e})"))?;
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    create::set_draft_portrait(&conn, &id, bytes)
}

#[tauri::command]
pub fn create_draft_portrait_url(id: String, state: tauri::State<'_, LibraryState>) -> Result<Option<String>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    create::draft_portrait_data_url(&conn, &id)
}

#[tauri::command]
pub fn create_draft_save(id: String, state: tauri::State<'_, LibraryState>, render: tauri::State<'_, super::render::RenderState>) -> Result<NamedRef, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let prev = create::get_draft(&conn, &id).ok().and_then(|d| d.parent_id);
    let saved = create::save_draft(&conn, &id)?;
    // A new character gets read in the background; a new version of one
    // already read inherits that reading.
    if let Err(e) = crate::reading_queue::enqueue_unread(&conn, std::slice::from_ref(&saved.id)) {
        log::warn!("[create_draft_save] reading not queued: {e}");
    }
    crate::reading_queue::wake();
    drop(conn);
    // Images (slice 4): only with the person's switches on, only a batch to look at.
    if let Some(job) = super::render::after_save_in(&render, &state, prev.as_deref(), &saved.id) {
        super::render::kick(render.dir.clone(), job);
    }
    Ok(saved)
}

/// The file extension an export of this version will have (png or json).
#[tauri::command]
pub fn library_export_ext(id: String, state: tauri::State<'_, LibraryState>) -> Result<String, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    create::export_bytes(&conn, &id).map(|(_, ext)| ext.to_string())
}

/// Write a version as a SillyTavern card to `path`.
/// Write the character's source version (what its agent's compiler wrote) to
/// `path`, without Kyma's additions (R1.5).
#[tauri::command]
pub fn library_export_source(id: String, path: String, state: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let (bytes, _) = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        create::export_source_bytes(&conn, &id)?.ok_or_else(|| "This card was made in Kyma; it has no outside source.".to_string())?
    };
    std::fs::write(&path, bytes).map_err(|e| format!("Couldn't write the file ({e})"))
}

/// What Kyma has checked of an outside agent's recompiles, newest first (D-317).
#[tauri::command]
pub fn library_agent_checks(agent_id: String, state: tauri::State<'_, LibraryState>) -> Result<Vec<crate::agent::Check>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::agent::checks_of(&conn, &agent_id)
}

#[tauri::command]
pub fn library_export(id: String, path: String, state: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let (bytes, _) = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        create::export_bytes(&conn, &id)?
    };
    std::fs::write(&path, bytes).map_err(|e| format!("Couldn't write the file ({e})"))
}

#[tauri::command]
pub fn import_check_cards(ids: Vec<String>, state: tauri::State<'_, LibraryState>) -> Result<Vec<CheckedCard>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    ids.iter().map(|id| create::check_card(&conn, id)).collect()
}

/// Of these just-imported cards, the ones with a △ fix waiting.
#[tauri::command]
pub fn import_check_needs_look(ids: Vec<String>, state: tauri::State<'_, LibraryState>) -> Result<Vec<String>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    create::needs_a_look(&conn, &ids)
}

/// Record a fix (`fix: null` undoes it) and write the resulting version.
#[tauri::command]
pub fn import_check_fix(
    original_id: String,
    check: String,
    fix: Option<Value>,
    state: tauri::State<'_, LibraryState>,
) -> Result<CheckedCard, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    create::set_fix(&conn, &original_id, &check, fix)
}

// ───────────── the Kyma assistant in Create (C4, first slice) ─────────────

/// The assistant's side of a draft: the draft and the conversation. Opens the
/// conversation with Kyma's first line (no model call) the first time.
#[tauri::command]
pub fn create_assist(
    draft_id: String,
    open: Option<bool>,
    state: tauri::State<'_, LibraryState>,
) -> Result<crate::assist::AssistView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let v = crate::assist::view(&conn, &draft_id)?;
    // open = false: you arrived with something to say, so Kyma answers that instead.
    if v.turns.is_empty() && open.unwrap_or(true) {
        crate::assist::append(&conn, &draft_id, "kyma", &crate::assist::opening(&v.draft), &[])?;
        return crate::assist::view(&conn, &draft_id);
    }
    Ok(v)
}

/// Say something to Kyma about the draft. Your line is kept even if the model fails.
#[tauri::command]
pub async fn create_assist_send(
    draft_id: String,
    line: String,
    focus: Option<Vec<String>>,
    state: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, crate::llm::LlmState>,
) -> Result<crate::assist::AssistView, String> {
    create_assist_send_in(draft_id, line, focus, &state, &llm).await
}

/// As `create_assist_send`, without Tauri (replay fixtures, headless runs).
pub async fn create_assist_send_in(
    draft_id: String,
    line: String,
    focus: Option<Vec<String>>,
    state: &LibraryState,
    llm: &crate::llm::LlmState,
) -> Result<crate::assist::AssistView, String> {
    let (system, messages) = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        let focus = focus.unwrap_or_default();
        if !line.trim().is_empty() || !focus.is_empty() {
            let mut said = line.trim().to_string();
            if !focus.is_empty() {
                let names: Vec<&str> = focus
                    .iter()
                    .filter_map(|k| crate::assist::FIELDS.iter().find(|(f, _)| f == k).map(|(_, l)| l.split(" (").next().unwrap_or(l)))
                    .chain(focus.iter().filter(|k| *k == "limits").map(|_| "Limits"))
                    .chain(focus.iter().filter(|k| *k == "details").map(|_| "Details (age, height and the rest)"))
                    .collect();
                said = format!("{said}\n\n(About: {})", names.join(", ")).trim().to_string();
            }
            crate::assist::append(&conn, &draft_id, "you", &said, &[])?;
        }
        let v = crate::assist::view(&conn, &draft_id)?;
        (crate::assist::system_prompt_with(&v.draft, &crate::assist::materials_text(&conn, &v.draft)), crate::assist::messages(&v.turns))
    };
    let cfg = crate::play::lane_cfg(llm, crate::llm::config::Lane::Chat)?;
    let done = crate::llm::trace::stage("assist.create", "chat", crate::assist::ask_model_full(&llm.client, &cfg, &system, messages)).await?;
    let (text, truncated) = (done.text.clone(), done.truncated);
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let draft = create::get_draft(&conn, &draft_id)?;
    let (text, next) = crate::assist::take_next(crate::assist::drop_unfinished(&text));
    let (mut prose, proposals, dropped) = crate::assist::parse_reply_with(&text, &draft.fields, &crate::assist::ask_defs());
    if !dropped.is_empty() {
        log::info!("[create_assist_send] dropped proposals: {dropped:?}");
    }
    if prose.is_empty() && proposals.is_empty() {
        prose = crate::assist::nothing_read(truncated, &dropped);
    } else if truncated {
        prose = format!("{prose}\n\n(The model hit its length limit here, so a suggestion or two may be missing. Ask again to continue.)");
    }
    let row = crate::assist::append_with_next(&conn, &draft_id, "kyma", &prose, &proposals, &next)?;
    crate::replies::record(&conn, crate::replies::Row { surface: "create", owner_id: &draft_id, table: "draft_turn", id: &row, step: "replying", lane: "chat" }, &done)?;
    crate::assist::view(&conn, &draft_id)
}

/// Accept (with your edit, if you made one) or reject one of Kyma's suggestions.
#[tauri::command]
pub fn create_assist_resolve(
    draft_id: String,
    proposal_id: String,
    accept: bool,
    value: Option<Value>,
    state: tauri::State<'_, LibraryState>,
) -> Result<crate::assist::AssistView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::assist::resolve(&conn, &draft_id, &proposal_id, accept, value)
}

// ───────────── scenes with Kyma ─────────────

#[tauri::command]
pub fn scene_assist(
    scene_id: String,
    open: Option<bool>,
    state: tauri::State<'_, LibraryState>,
) -> Result<crate::scene_assist::SceneAssistView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let v = crate::scene_assist::view(&conn, &scene_id)?;
    if v.turns.is_empty() && open.unwrap_or(true) {
        crate::scene_assist::append(&conn, &scene_id, "kyma", &crate::scene_assist::opening(&v.scene.scene), &[], &[])?;
        return crate::scene_assist::view(&conn, &scene_id);
    }
    Ok(v)
}

#[tauri::command]
pub async fn scene_assist_send(
    scene_id: String,
    line: String,
    focus: Option<Vec<String>>,
    state: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, crate::llm::LlmState>,
) -> Result<crate::scene_assist::SceneAssistView, String> {
    let (system, messages) = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        let focus = focus.unwrap_or_default();
        if !line.trim().is_empty() || !focus.is_empty() {
            let said = if focus.is_empty() { line.trim().to_string() } else { format!("{}\n\n(About: {})", line.trim(), focus.join(", ")).trim().to_string() };
            crate::scene_assist::append(&conn, &scene_id, "you", &said, &[], &[])?;
        }
        let v = crate::scene_assist::view(&conn, &scene_id)?;
        (
            format!("{}{}", crate::scene_assist::system_prompt(&v.scene.scene), crate::materials::section(&crate::materials::text(&conn, "scene", &scene_id))),
            crate::scene_assist::messages(&v.turns),
        )
    };
    let cfg = crate::play::lane_cfg(&llm, crate::llm::config::Lane::Chat)?;
    let done = crate::llm::trace::stage("assist.create", "chat", crate::assist::ask_model_full(&llm.client, &cfg, &system, messages)).await?;
    let (text, truncated) = (done.text.clone(), done.truncated);
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let scene = crate::scenes::get(&conn, &scene_id)?;
    let (text, next) = crate::assist::take_next(crate::assist::drop_unfinished(&text));
    let (mut prose, proposals, dropped) = crate::scene_assist::parse_reply(&text, &scene);
    if !dropped.is_empty() {
        log::info!("[scene_assist_send] dropped proposals: {dropped:?}");
    }
    if prose.is_empty() && proposals.is_empty() {
        prose = crate::assist::nothing_read(truncated, &dropped);
    } else if truncated {
        prose = format!("{prose}\n\n(The model hit its length limit here, so a suggestion or two may be missing. Ask again to continue.)");
    }
    let row = crate::scene_assist::append(&conn, &scene_id, "kyma", &prose, &proposals, &next)?;
    crate::replies::record(&conn, crate::replies::Row { surface: "scene", owner_id: &scene_id, table: "scene_turn", id: &row, step: "replying", lane: "chat" }, &done)?;
    crate::scene_assist::view(&conn, &scene_id)
}

#[tauri::command]
pub fn scene_assist_resolve(
    scene_id: String,
    proposal_id: String,
    accept: bool,
    value: Option<Value>,
    state: tauri::State<'_, LibraryState>,
) -> Result<crate::scene_assist::SceneAssistView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::scene_assist::resolve(&conn, &scene_id, &proposal_id, accept, value)
}

// ───────────── items and settings (D-059) ─────────────

#[tauri::command]
pub fn thing_new(kind: String, name: Option<String>, state: tauri::State<'_, LibraryState>) -> Result<crate::things::ThingView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let t = crate::things::new_thing(&conn, &kind, name.as_deref().unwrap_or(""))?;
    crate::things::view(&conn, &t.id)
}

#[tauri::command]
pub fn thing_get(id: String, state: tauri::State<'_, LibraryState>) -> Result<crate::things::ThingView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::things::view(&conn, &id)
}

#[tauri::command]
pub fn thing_save(thing: crate::things::Thing, state: tauri::State<'_, LibraryState>) -> Result<crate::things::ThingView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let t = crate::things::save(&conn, thing)?;
    crate::things::view(&conn, &t.id)
}

#[tauri::command]
pub fn thing_list(kind: Option<String>, state: tauri::State<'_, LibraryState>) -> Result<Vec<crate::things::ThingSummary>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::things::list(&conn, kind.as_deref())
}

#[tauri::command]
pub fn thing_delete(id: String, state: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::things::delete(&conn, &id)
}

/// Cut a version if the thing changed since its last one (on leaving it).
#[tauri::command]
pub fn thing_snapshot(id: String, state: tauri::State<'_, LibraryState>) -> Result<crate::things::ThingView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::things::snapshot(&conn, &id)?;
    crate::things::view(&conn, &id)
}

/// Write these things to `path` as SillyTavern world info.
#[tauri::command]
pub fn thing_export(ids: Vec<String>, path: String, state: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let book = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        for id in &ids {
            crate::things::snapshot(&conn, id)?;
        }
        crate::things::lorebook(&conn, &ids)?
    };
    let text = serde_json::to_string_pretty(&book).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("Couldn't write the file ({e})"))
}

#[tauri::command]
pub fn thing_assist(id: String, open: Option<bool>, state: tauri::State<'_, LibraryState>) -> Result<crate::thing_assist::ThingAssistView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let v = crate::thing_assist::view(&conn, &id)?;
    if v.turns.is_empty() && open.unwrap_or(true) {
        crate::thing_assist::append(&conn, &id, "kyma", &crate::thing_assist::opening(&v.thing.thing), &[], &[])?;
        return crate::thing_assist::view(&conn, &id);
    }
    Ok(v)
}

#[tauri::command]
pub async fn thing_assist_send(
    id: String,
    line: String,
    focus: Option<Vec<String>>,
    state: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, crate::llm::LlmState>,
) -> Result<crate::thing_assist::ThingAssistView, String> {
    thing_assist_send_in(id, line, focus, &state, &llm).await
}

/// As `thing_assist_send`, without Tauri (replay fixtures, headless runs).
pub async fn thing_assist_send_in(
    id: String,
    line: String,
    focus: Option<Vec<String>>,
    state: &LibraryState,
    llm: &crate::llm::LlmState,
) -> Result<crate::thing_assist::ThingAssistView, String> {
    let (system, messages) = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        let focus = focus.unwrap_or_default();
        if !line.trim().is_empty() || !focus.is_empty() {
            let kind = crate::things::get(&conn, &id)?.kind;
            let names: Vec<&str> = focus.iter().filter_map(|k| crate::things::field(&kind, k).map(|d| d.label)).collect();
            let said = if names.is_empty() { line.trim().to_string() } else { format!("{}\n\n(About: {})", line.trim(), names.join(", ")).trim().to_string() };
            crate::thing_assist::append(&conn, &id, "you", &said, &[], &[])?;
        }
        let v = crate::thing_assist::view(&conn, &id)?;
        (
            format!("{}{}", crate::thing_assist::system_prompt(&v.thing.thing), crate::materials::section(&crate::materials::text(&conn, &v.thing.thing.kind, &id))),
            crate::thing_assist::messages(&v.turns),
        )
    };
    let cfg = crate::play::lane_cfg(llm, crate::llm::config::Lane::Chat)?;
    let done = crate::llm::trace::stage("assist.create", "chat", crate::assist::ask_model_full(&llm.client, &cfg, &system, messages)).await?;
    let (text, truncated) = (done.text.clone(), done.truncated);
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let t = crate::things::get(&conn, &id)?;
    let (text, next) = crate::assist::take_next(crate::assist::drop_unfinished(&text));
    let (mut prose, proposals, dropped) = crate::thing_assist::parse_reply(&text, &t);
    if !dropped.is_empty() {
        log::info!("[thing_assist_send] dropped proposals: {dropped:?}");
    }
    if prose.is_empty() && proposals.is_empty() {
        prose = crate::assist::nothing_read(truncated, &dropped);
    } else if truncated {
        prose = format!("{prose}\n\n(The model hit its length limit here, so a suggestion or two may be missing. Ask again to continue.)");
    }
    let row = crate::thing_assist::append(&conn, &id, "kyma", &prose, &proposals, &next)?;
    crate::replies::record(&conn, crate::replies::Row { surface: "thing", owner_id: &id, table: "thing_turn", id: &row, step: "replying", lane: "chat" }, &done)?;
    crate::thing_assist::view(&conn, &id)
}

#[tauri::command]
pub fn thing_assist_resolve(
    id: String,
    proposal_id: String,
    accept: bool,
    value: Option<Value>,
    state: tauri::State<'_, LibraryState>,
) -> Result<crate::thing_assist::ThingAssistView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::thing_assist::resolve(&conn, &id, &proposal_id, accept, value)
}

/// Everything in the library that can be pulled in as a material (D-191).
#[tauri::command]
pub fn create_materials(state: tauri::State<'_, LibraryState>) -> Result<Vec<crate::materials::Material>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::materials::options(&conn)
}

/// The materials pulled into an item, setting, scene or monster.
#[tauri::command]
pub fn create_uses(owner: String, id: String, state: tauri::State<'_, LibraryState>) -> Result<Vec<Value>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::materials::get(&conn, &owner, &id)
}

#[tauri::command]
pub fn create_uses_set(owner: String, id: String, uses: Vec<Value>, state: tauri::State<'_, LibraryState>) -> Result<Vec<Value>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::materials::set(&conn, &owner, &id, &uses)
}

// ── Worlds (D-205, D-206): center, axis, wheel; versions and re-root ──

#[tauri::command]
pub fn world_new(name: Option<String>, center: Option<String>, state: tauri::State<'_, LibraryState>) -> Result<crate::world::WorldView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let w = crate::world::new_world(&conn, name.as_deref().unwrap_or(""), center.as_deref().unwrap_or(""))?;
    crate::world::view(&conn, &w.id)
}

#[tauri::command]
pub fn world_get(id: String, state: tauri::State<'_, LibraryState>) -> Result<crate::world::WorldView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::world::view(&conn, &id)
}

#[tauri::command]
pub fn world_save(world: crate::world::World, state: tauri::State<'_, LibraryState>) -> Result<crate::world::WorldView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let w = crate::world::save(&conn, world)?;
    crate::world::view(&conn, &w.id)
}

#[tauri::command]
pub fn world_list(state: tauri::State<'_, LibraryState>) -> Result<Vec<crate::world::WorldSummary>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::world::list(&conn)
}

#[tauri::command]
pub fn world_delete(id: String, state: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::materials::set(&conn, "world", &id, &[])?;
    crate::world::delete(&conn, &id)
}

/// Cut a version if the world's accepted content changed (on leaving it).
#[tauri::command]
pub fn world_snapshot(id: String, state: tauri::State<'_, LibraryState>) -> Result<crate::world::WorldView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::world::snapshot(&conn, &id)?;
    crate::world::view(&conn, &id)
}

/// Accept or reject an entry waiting on the profile.
#[tauri::command]
pub fn world_resolve(id: String, entry_id: String, accept: bool, state: tauri::State<'_, LibraryState>) -> Result<crate::world::WorldView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::world::resolve(&conn, &id, &entry_id, accept)?;
    crate::world::view(&conn, &id)
}

/// Re-root a library material into this world: a new entry waits for the author.
#[tauri::command]
pub fn world_reroot(id: String, kind: String, material_id: String, state: tauri::State<'_, LibraryState>) -> Result<crate::world::WorldView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::materials::reroot(&conn, &id, &kind, &material_id)?;
    crate::world::view(&conn, &id)
}

/// Drop a library material onto one of the world's slots.
#[tauri::command]
pub fn world_slot_fill(id: String, slot_id: String, kind: String, material_id: String, state: tauri::State<'_, LibraryState>) -> Result<crate::world::WorldView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::materials::fill_slot(&conn, &id, &slot_id, &kind, &material_id)?;
    crate::world::view(&conn, &id)
}

/// Write a line onto a slot.
#[tauri::command]
pub fn world_slot_write(id: String, slot_id: String, title: String, text: String, state: tauri::State<'_, LibraryState>) -> Result<crate::world::WorldView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::world::write_in_slot(&conn, &id, &slot_id, &title, &text)?;
    crate::world::view(&conn, &id)
}

/// Write the world to `path` as SillyTavern world info (keeps a version first).
#[tauri::command]
pub fn world_export(id: String, path: String, state: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let book = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        crate::world::snapshot(&conn, &id)?;
        crate::world::lorebook(&conn, &id)?
    };
    let text = serde_json::to_string_pretty(&book).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("Couldn't write the file ({e})"))
}

// ── A world as a folder of markdown notes (WORLD-MARKDOWN-EXPORT-AND-IMPORT) ──

/// Write the world to `dir` as markdown notes with stable ids and a baseline.
#[tauri::command]
pub fn world_vault_export(id: String, dir: String, state: tauri::State<'_, LibraryState>) -> Result<crate::vault::Exported, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::vault::export(&conn, &id, std::path::Path::new(&dir))
}

/// What reading `dir` back would change in the world. Nothing is written.
#[tauri::command]
pub fn world_vault_plan(id: String, dir: String, state: tauri::State<'_, LibraryState>) -> Result<serde_json::Value, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let (diff, skipped) = crate::vault::plan(&conn, &id, std::path::Path::new(&dir))?;
    Ok(serde_json::json!({ "diff": diff, "skipped": skipped }))
}

/// Take the changes the author accepted (`accept` holds change keys; a conflict
/// takes the note's words only when its key is also in `take_file`).
#[tauri::command]
pub fn world_vault_apply(id: String, dir: String, accept: Vec<String>, take_file: Vec<String>, state: tauri::State<'_, LibraryState>) -> Result<crate::vault::Applied, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::vault::apply(&conn, &id, std::path::Path::new(&dir), &accept, &take_file)
}

/// Make a draft world from a folder of notes Kyma never exported.
#[tauri::command]
pub fn world_vault_import_new(dir: String, split: bool, state: tauri::State<'_, LibraryState>) -> Result<serde_json::Value, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let (w, n, skipped) = crate::vault::import_new(&conn, std::path::Path::new(&dir), split)?;
    Ok(serde_json::json!({ "id": w.id, "name": w.name, "entries": n, "skipped": skipped }))
}

/// Who owns a world's notes: "kyma", "vault", or null until the person says.
#[tauri::command]
pub fn world_vault_owner(id: String, state: tauri::State<'_, LibraryState>) -> Result<Option<String>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    Ok(crate::vault::owner_of(&conn, &id))
}

#[tauri::command]
pub fn world_vault_set_owner(id: String, owner: String, state: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::vault::set_owner(&conn, &id, &owner)
}

// ── Worlds with Kyma (W2, W3), the seal (W4) and stories in a world (W5) ──

#[tauri::command]
pub fn world_assist(id: String, open: Option<bool>, state: tauri::State<'_, LibraryState>) -> Result<crate::world_assist::WorldAssistView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let v = crate::world_assist::view(&conn, &id)?;
    if v.turns.is_empty() && open.unwrap_or(true) {
        let material = !crate::materials::get(&conn, "world", &id)?.is_empty();
        let (line, next) = crate::world_assist::opening(&v.world.world, material);
        crate::world_assist::append(&conn, &id, "kyma", &line, &[], &next)?;
        return crate::world_assist::view(&conn, &id);
    }
    Ok(v)
}

#[tauri::command]
pub async fn world_assist_send(
    id: String,
    line: String,
    focus: Option<Vec<String>>,
    state: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, crate::llm::LlmState>,
) -> Result<crate::world_assist::WorldAssistView, String> {
    world_assist_send_in(id, line, focus, &state, &llm).await
}

/// As `world_assist_send`, without Tauri (replay fixtures, headless runs).
pub async fn world_assist_send_in(
    id: String,
    line: String,
    focus: Option<Vec<String>>,
    state: &LibraryState,
    llm: &crate::llm::LlmState,
) -> Result<crate::world_assist::WorldAssistView, String> {
    let (system, messages) = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        let focus = focus.unwrap_or_default();
        if !line.trim().is_empty() || !focus.is_empty() {
            let said = if focus.is_empty() { line.trim().to_string() } else { format!("{}\n\n(About: {})", line.trim(), focus.join(", ")).trim().to_string() };
            crate::world_assist::append(&conn, &id, "you", &said, &[], &[])?;
        }
        let v = crate::world_assist::view(&conn, &id)?;
        let materials = format!("{}{}", crate::materials::text(&conn, "world", &id), crate::grow::book_material(&conn, "world", &id));
        let library: Vec<(String, String)> = crate::materials::options(&conn)?.into_iter().filter(|m| m.id != id).map(|m| (m.kind, m.name)).collect();
        // Kyma proposes only when the author's latest line asks it to (D-277).
        let asked = v.turns.iter().rev().find(|t| t.role == "you").is_some_and(|t| crate::world_assist::asks_for_proposals(&t.content));
        (
            format!(
                "{}{}{}",
                crate::world_assist::system_prompt_for(&v.world.world, &materials, asked),
                crate::world_assist::thin(&v.world.world, &materials, &library, asked),
                crate::materials::section(&materials)
            ),
            crate::world_assist::messages(&v.turns),
        )
    };
    let cfg = crate::play::lane_cfg(llm, crate::llm::config::Lane::Chat)?;
    let done = crate::llm::trace::stage("assist.create", "chat", crate::assist::ask_model_full(&llm.client, &cfg, &system, messages)).await?;
    let (text, truncated) = (done.text.clone(), done.truncated);
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let w = crate::world::get(&conn, &id)?;
    let (text, next) = crate::assist::take_next(crate::assist::drop_unfinished(&text));
    let (mut prose, parsed, dropped) = crate::world_assist::parse_reply(&text, &w);
    if !dropped.is_empty() {
        log::info!("[world_assist_send] dropped proposals: {dropped:?}");
    }
    let nothing = parsed == crate::world_assist::Parsed::default();
    if prose.is_empty() && nothing {
        prose = crate::assist::nothing_read(truncated, &dropped);
    } else if prose.is_empty() {
        prose = crate::world_assist::summary(&parsed);
    } else if truncated {
        prose = format!("{prose}\n\n(The model hit its length limit here, so a suggestion or two may be missing. Ask again to continue.)");
    }
    crate::world_assist::apply(&conn, &id, &parsed)?;
    let row = crate::world_assist::append(&conn, &id, "kyma", &prose, &parsed.centers, &next)?;
    crate::replies::record(&conn, crate::replies::Row { surface: "world", owner_id: &id, table: "world_turn", id: &row, step: "replying", lane: "chat" }, &done)?;
    crate::world_assist::view(&conn, &id)
}

/// Accept (with your edit) or set aside a center Kyma suggested.
#[tauri::command]
pub fn world_assist_resolve(
    id: String,
    proposal_id: String,
    accept: bool,
    value: Option<Value>,
    state: tauri::State<'_, LibraryState>,
) -> Result<crate::world_assist::WorldAssistView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::world_assist::resolve(&conn, &id, &proposal_id, accept, value)
}

/// Pull a lorebook file (SillyTavern world info, or a card holding one) into
/// the world: its entries wait for Kyma to place them and for you to accept.
#[tauri::command]
pub fn world_import_lorebook(id: String, path: String, state: tauri::State<'_, LibraryState>) -> Result<crate::world::WorldView, String> {
    let bytes = crate::lorebook::read_capped(&path)?;
    let json = if crate::lorebook::looks_like_png(&bytes) { crate::lorebook::png_card_json(&bytes)? } else { String::from_utf8_lossy(&bytes).into_owned() };
    let book: Value = serde_json::from_str(&json).map_err(|_| "That file isn't a lorebook Kyma can read (not JSON).".to_string())?;
    let file = std::path::Path::new(&path).file_name().and_then(|f| f.to_str()).unwrap_or("lorebook").to_string();
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::world::import_lorebook(&conn, &id, &book, &file)?;
    crate::world::view(&conn, &id)
}

/// Derive the world's primitives for review before sealing it (W4).
#[tauri::command]
pub async fn world_derive(
    id: String,
    state: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, crate::llm::LlmState>,
) -> Result<crate::world::WorldView, String> {
    world_derive_in(id, &state, &llm).await
}

/// As `world_derive`, without Tauri.
pub async fn world_derive_in(id: String, state: &LibraryState, llm: &crate::llm::LlmState) -> Result<crate::world::WorldView, String> {
    let system = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        let w = crate::world::get(&conn, &id)?;
        if w.center.trim().is_empty() {
            return Err("Name the center first: the primitives are read from it.".into());
        }
        crate::world_assist::primitives_prompt(&w)
    };
    let cfg = crate::play::lane_cfg(llm, crate::llm::config::Lane::Chat)?;
    let ask = vec![crate::llm::anthropic::ApiMessage { role: "user".into(), content: "Derive the primitives.".into() }];
    let done = crate::llm::trace::stage("assist.primitives", "chat", crate::assist::ask_model_full(&llm.client, &cfg, &system, ask)).await?;
    let found = crate::world_assist::parse_primitives(&done.text);
    if found.is_empty() {
        return Err(if done.truncated { "The model hit its length limit before the primitives came through. Try again." } else { "The model's answer had no primitives Kyma could read. Try again." }.into());
    }
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::world_assist::set_primitives(&conn, &id, found)?;
    crate::replies::record(&conn, crate::replies::Row { surface: "world", owner_id: &id, table: "world", id: &id, step: "deriving", lane: "chat" }, &done)?;
    crate::world::view(&conn, &id)
}

/// Seal the world: a version marked sealed, with its reviewed primitives.
#[tauri::command]
pub fn world_seal(id: String, state: tauri::State<'_, LibraryState>) -> Result<crate::world::WorldView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::world::seal(&conn, &id)?;
    crate::world::view(&conn, &id)
}

/// Play a session in a world (its latest version), or in none.
#[tauri::command]
pub fn world_bind(session_id: String, world_id: Option<String>, state: tauri::State<'_, LibraryState>) -> Result<Option<crate::world::Bound>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::world::bind(&conn, &session_id, world_id.as_deref())
}

#[tauri::command]
pub fn world_bound(session_id: String, state: tauri::State<'_, LibraryState>) -> Result<Option<crate::world::Bound>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::world::bound(&conn, &session_id)
}

/// Continue a story as a world: its canon waits in a new world for a center.
#[tauri::command]
pub fn world_from_story(session_id: String, state: tauri::State<'_, LibraryState>) -> Result<crate::world::WorldView, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let w = crate::world::from_story(&conn, &session_id)?;
    crate::world::view(&conn, &w.id)
}

/// Send what the story established to its world, as entries waiting there.
#[tauri::command]
pub fn world_send_canon(session_id: String, state: tauri::State<'_, LibraryState>) -> Result<usize, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::world::send_canon(&conn, &session_id).map(|(_, n)| n)
}

/// Whether an agent's character carries its Kyma edits over a recompile:
/// the agent's own choice (`own`, None = follows the default) and the
/// Settings default (D-313).
#[derive(serde::Serialize)]
pub struct CarryOver {
    pub own: Option<bool>,
    pub default: bool,
    pub on: bool,
}

#[tauri::command]
pub fn agent_carry_get(agent_id: Option<String>, state: tauri::State<'_, LibraryState>) -> Result<CarryOver, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let default = crate::engine::settings::get(&conn, crate::agent::CARRY_DEFAULT_KEY).as_deref() == Some("on");
    let Some(a) = agent_id else { return Ok(CarryOver { own: None, default, on: default }) };
    let own = conn
        .query_row("SELECT carry_over FROM agent_link WHERE agent_id = ?1", rusqlite::params![a], |r| r.get::<_, String>(0))
        .ok()
        .map(|v| v == "on");
    Ok(CarryOver { own, default, on: crate::agent::carries(&conn, &a) })
}

/// Set one agent's choice (`on` None: back to the default), or with no
/// agent id, the Settings default.
#[tauri::command]
pub fn agent_carry_set(agent_id: Option<String>, on: Option<bool>, state: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    match agent_id {
        Some(a) => crate::agent::set_carries(&conn, &a, on),
        None => crate::engine::settings::set(&conn, crate::agent::CARRY_DEFAULT_KEY, if on == Some(true) { "on" } else { "off" }),
    }
}

/// What a character is left holding (R6), if anything.
#[tauri::command]
pub fn character_held(character_id: String, state: tauri::State<'_, LibraryState>) -> Result<Option<crate::agent::Held>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::agent::held(&conn, &character_id)
}

/// Leave a character holding a state, verbatim, until released.
#[tauri::command]
pub fn character_hold(character_id: String, text: String, session_id: Option<String>, state: tauri::State<'_, LibraryState>) -> Result<crate::agent::Held, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::agent::hold(&conn, &character_id, &text, session_id.as_deref(), "player")
}

#[tauri::command]
pub fn character_release(character_id: String, state: tauri::State<'_, LibraryState>) -> Result<bool, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    crate::agent::release(&conn, &character_id, "player")
}
