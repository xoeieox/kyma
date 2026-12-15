use crate::db::{self, DbState};
use crate::llm::anthropic;
use crate::llm::prompts::{
    build_gm_system_prompt, chat_knobs, gm_trimmed_system, gm_window, ChatKnobs, GmPromptInput,
};
use crate::llm::LlmState;
use crate::models::{PlayerCharacter, Session, SessionEntry, WorldCard};
use crate::validation;
use log::info;

/// Helper: read the current campaign_id under lock, or error if no campaign is open.
fn current_campaign_id(db_state: &tauri::State<'_, DbState>) -> Result<String, String> {
    db_state.campaign_id.lock().map_err(|e| e.to_string())?
        .clone()
        .ok_or_else(|| "No campaign is open".to_string())
}

#[tauri::command]
pub fn create_session(
    title: String,
    character_id: Option<String>,
    greeting_index: Option<i32>,
    db_state: tauri::State<'_, DbState>,
) -> Result<Session, String> {
    info!("[create_session] title={:?}", title);
    let campaign_id = current_campaign_id(&db_state)?;
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    // Check no other session is active in this campaign
    if let Some(active) = db::get_active_session(conn, &campaign_id)? {
        return Err(format!("Session '{}' is already active — end it first", active.title));
    }

    let session_number = db::count_sessions(conn, &campaign_id)? + 1;
    let now = chrono::Utc::now().to_rfc3339();
    let session = Session {
        id: uuid::Uuid::new_v4().to_string(),
        campaign_id,
        title,
        session_number,
        status: "active".to_string(),
        summary: None,
        summary_edited: false,
        started_at: now.clone(),
        ended_at: None,
        created_at: now.clone(),
        updated_at: now,
    };
    db::insert_session(conn, &session)?;

    // Intent 4: session start against an ST-imported character inserts the
    // card's opening line ONCE as the first message row (sort_order 0) —
    // CPU-side, not LLM-generated. Pick-index semantics: greeting_index
    // 0/None = first_mes, N>=1 = alternate_greetings[N-1] with honest
    // first_mes fallback. Non-import cards start plainly; no greeting text
    // means no row (never a fabricated opening).
    // A2 §C: greeting sites share ONE insert helper with playground enter():
    // whitelisted ladder first (custom_tag st_greeting); when the card offers
    // no greeting text the SEEDED blessed opener inserts instead as a
    // custom_tag gm_opener row - the character's own voice (assistant-mapped
    // via prompts::gm_entry_role_map), never GM narration (thin GM, r7 §1).
    // Both sites insert ONLY on a zero-entry session (guard: the -1 sentinel
    // of get_max_sort_order - it also parks the character-keyed reuse branch
    // into a no-op).
    let mut card_resolved = false;
    if let Some(cid) = character_id.as_deref() {
        let pc = db::get_player_character(conn, cid)?
            .ok_or_else(|| format!("Character {} not found", cid))?;
        if let Some(card) = pc
            .card_id
            .as_deref()
            .and_then(|card_id| db::get_world_card(conn, card_id).ok().flatten())
        {
            card_resolved = true;
            insert_session_opener(conn, &session.id, &card, greeting_index)?;
            info!("[create_session] session opener inserted for card {}", card.id);
            // r7 SS2: card world-info rides as plain world_info lines at
            // session open (deterministic; 0 rows when the card carries no
            // lore). The GM does not narrate these - they are system lines.
            crate::lorebook::insert_session_lore(conn, &session.id, &card.id)?;
        }
    }
    if !card_resolved && db::get_max_sort_order(conn, &session.id)? == -1 {
        // A2 §C R2 (Erah ruling 2026-10-07): card-less session start is
        // RULED OUT by design - a session always carries a character or a
        // setting. This defensive degenerate branch may print the plain
        // system-text line ONLY: never GM narration, never the blessed
        // opener, never an assistant-mapped row (plain `note`, no custom_tag).
        let now = chrono::Utc::now().to_rfc3339();
        db::insert_session_entry(
            conn,
            &SessionEntry {
                id: uuid::Uuid::new_v4().to_string(),
                session_id: session.id.clone(),
                content: crate::constants::DEFENSIVE_SESSION_BEGINS.to_string(),
                tag: "note".to_string(),
                custom_tag: None,
                sort_order: 0,
                created_at: now,
            },
        )?;
    }
    Ok(session)
}

#[tauri::command]
pub fn list_sessions(
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<Session>, String> {
    let campaign_id = current_campaign_id(&db_state)?;
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_sessions(conn, &campaign_id)
}

#[tauri::command]
pub fn get_session(
    id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Option<Session>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::get_session(conn, &id)
}

#[tauri::command]
pub fn get_active_session(
    db_state: tauri::State<'_, DbState>,
) -> Result<Option<Session>, String> {
    let campaign_id = current_campaign_id(&db_state)?;
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::get_active_session(conn, &campaign_id)
}

#[tauri::command]
pub fn end_session(
    id: String,
    db_state: tauri::State<'_, DbState>,
    audio_state: tauri::State<'_, crate::audio::AudioState>,
) -> Result<Session, String> {
    info!("[end_session] id={}", id);
    // Auto-stop recording if active
    let _ = super::audio::do_stop_recording(&audio_state);
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let session = db::get_session(conn, &id)?
        .ok_or_else(|| format!("Session {} not found", id))?;
    if session.status != "active" {
        return Err(format!("Session is '{}', not 'active'", session.status));
    }

    let now = chrono::Utc::now().to_rfc3339();
    db::update_session_status(conn, &id, "reviewing", Some(&now))?;

    db::get_session(conn, &id)?.ok_or("Session not found after update".into())
}

#[tauri::command]
pub fn close_session(
    id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Session, String> {
    info!("[close_session] id={}", id);
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    let session = db::get_session(conn, &id)?
        .ok_or_else(|| format!("Session {} not found", id))?;
    if session.status != "reviewing" {
        return Err(format!("Session is '{}', not 'reviewing'", session.status));
    }

    db::update_session_status(conn, &id, "closed", None)?;

    db::get_session(conn, &id)?.ok_or("Session not found after update".into())
}

#[tauri::command]
pub fn update_session_summary(
    id: String,
    summary: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Session, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::update_session_summary(conn, &id, &summary)?;
    db::get_session(conn, &id)?.ok_or("Session not found after update".into())
}

// --- Session entries ---

#[tauri::command]
pub fn add_session_entry(
    session_id: String,
    content: String,
    tag: String,
    custom_tag: Option<String>,
    db_state: tauri::State<'_, DbState>,
) -> Result<SessionEntry, String> {
    validation::validate_entry_tag(&tag)?;
    if tag == "custom" && custom_tag.is_none() {
        return Err("custom_tag is required when tag is 'custom'".into());
    }
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;

    // Verify session exists and is active
    let session = db::get_session(conn, &session_id)?
        .ok_or_else(|| format!("Session {} not found", session_id))?;
    if session.status != "active" {
        return Err(format!("Session is '{}', not 'active' — cannot add entries", session.status));
    }

    let sort_order = db::get_max_sort_order(conn, &session_id)? + 1;
    let now = chrono::Utc::now().to_rfc3339();
    let entry = SessionEntry {
        id: uuid::Uuid::new_v4().to_string(),
        session_id,
        content,
        tag,
        custom_tag,
        sort_order,
        created_at: now,
    };
    db::insert_session_entry(conn, &entry)?;
    Ok(entry)
}

#[tauri::command]
pub fn list_session_entries(
    session_id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<SessionEntry>, String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::list_session_entries(conn, &session_id)
}

#[tauri::command]
pub fn update_session_entry(
    id: String,
    content: String,
    tag: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<SessionEntry, String> {
    validation::validate_entry_tag(&tag)?;
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::update_session_entry(conn, &id, &content, &tag)?;
    db::get_session_entry(conn, &id)?.ok_or("Entry not found after update".into())
}

#[tauri::command]
pub fn delete_session_entry(
    id: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<(), String> {
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    db::delete_session_entry(conn, &id)
}

/// A2 §C shared greeting-site helper (create_session + playground enter).
/// CPU-side, deterministic, never an LLM call: whitelisted st_import_greeting
/// ladder first (custom_tag "st_greeting"); when the ladder yields nothing
/// the SEEDED blessed opener inserts as a "gm_opener" row (character's own
/// voice, assistant-mapped). Zero-entry guarded: `get_max_sort_order`'s -1
/// sentinel keeps every non-empty session (including the character-keyed
/// reuse branch) from ever gaining an opener.
pub(crate) fn insert_session_opener(
    conn: &rusqlite::Connection,
    session_id: &str,
    card: &WorldCard,
    greeting_index: Option<i32>,
) -> Result<(), String> {
    if db::get_max_sort_order(conn, session_id)? != -1 {
        return Ok(()); // session already has entries - never seed into one
    }
    let (content, custom_tag) = match card
        .metadata_json
        .as_deref()
        .and_then(|m| crate::stcard::st_import_greeting(m, greeting_index))
    {
        Some(greeting) => (greeting, "st_greeting"),
        None => (crate::stcard::seeded_gm_opener(&card.title), "gm_opener"),
    };
    let now = chrono::Utc::now().to_rfc3339();
    db::insert_session_entry(
        conn,
        &SessionEntry {
            id: uuid::Uuid::new_v4().to_string(),
            session_id: session_id.to_string(),
            content,
            tag: "npc_introduced".to_string(),
            custom_tag: Some(custom_tag.to_string()),
            sort_order: 0,
            created_at: now,
        },
    )?;
    Ok(())
}

// --- session_gm_reply: the chat reply leg (spec kyma-chat-reply v2 §Design A) ---
//
// The command is glue (lock → read → assemble via the pure seams in
// llm::prompts → crate::llm::call → insert). All prompt/window/knob logic
// lives in prompts.rs; the LLM transport layer gains nothing new here.

/// §A.2 voice ladder result: at most ONE card (v1 single-card voice).
/// (a) explicit character_id -> pc -> card; (b) playground-link scan over
/// the campaign's player characters (metadata_json.playground.session_id);
/// (c) neither -> (None, None) = GM as rules adjudicator ONLY, no card
/// block (A2 R2/F8 adjudicator-only; thin GM r7 §4).
fn gm_resolve_voice(
    conn: &rusqlite::Connection,
    session: &Session,
    character_id: Option<&str>,
) -> (Option<WorldCard>, Option<PlayerCharacter>) {
    if let Some(cid) = character_id {
        if let Ok(Some(pc)) = db::get_player_character(conn, cid) {
            let card = pc
                .card_id
                .as_deref()
                .and_then(|card_id| db::get_world_card(conn, card_id).ok().flatten());
            return (card, Some(pc));
        }
        return (None, None);
    }
    if let Ok(pcs) = db::list_player_characters(conn, &session.campaign_id) {
        for pc in pcs {
            let linked = pc
                .metadata_json
                .as_deref()
                .and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok())
                .and_then(|v| {
                    v.get("playground")
                        .and_then(|p| p.get("session_id"))
                        .and_then(|s| s.as_str())
                        .map(|s| s.to_string())
                });
            if linked.as_deref() == Some(session.id.as_str()) {
                let card = pc
                    .card_id
                    .as_deref()
                    .and_then(|card_id| db::get_world_card(conn, card_id).ok().flatten());
                return (card, Some(pc));
            }
        }
    }
    (None, None)
}

/// §A.4 card block ladder: st_import metadata -> st_chat_block (whitelist);
/// otherwise -> card_chat_block (general, title+content only); no card -> no
/// block (neutral rules adjudicator).
fn gm_chat_card_block(card: &WorldCard) -> Option<String> {
    let is_import = card
        .metadata_json
        .as_deref()
        .and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok())
        .map(|v| v.get("st_import").is_some())
        .unwrap_or(false);
    if is_import {
        return crate::stcard::st_chat_block(
            &card.content,
            card.metadata_json.as_deref().unwrap_or_default(),
        );
    }
    crate::stcard::card_chat_block(card)
}

/// §A.3 + §A.5 + §A.6: scene framing, budget-trimmed system prompt.
fn gm_assemble_system(
    index: &rusqlite::Connection,
    session: &Session,
    card: Option<&WorldCard>,
    pc: Option<&PlayerCharacter>,
    card_block: Option<&str>,
    knobs: &ChatKnobs,
) -> String {
    // A1-3 begin: seed-null campaign tolerance (§A.3 fold, Test 12,
    // Invariants). The campaign row is read BEST-EFFORT here: a missing
    // campaign row or a failed read is NOT an error - campaign_seed
    // degrades to None, the Scene section rides on session.title alone,
    // and the reply proceeds normally (the Playground/sandbox case has no
    // campaign seed). Any unwrap/expect on campaign id or campaign row in
    // this region is a bug for the Playground case (grep-gated, Test 12).
    let campaign_seed = db::get_campaign(index, &session.campaign_id)
        .ok()
        .flatten()
        .and_then(|c| c.campaign_seed)
        .filter(|s| !s.trim().is_empty());
    // A1-3 end
    let inp = GmPromptInput {
        card_title: card.map(|c| c.title.as_str()),
        card_block,
        pc_name: pc.map(|p| p.player_name.as_str()),
        session_title: Some(session.title.as_str()),
        campaign_seed: campaign_seed.as_deref(),
        // OC-2 IRON RULE (A2 reviewer pass + Erah reconciliation stamp):
        // no worldbook/scene table exists in this tree - environment binds
        // None in this leg and the implementer must NOT invent a table.
        environment: None,
    };
    gm_trimmed_system(&inp, knobs)
}

/// CPU phase output: everything the LLM call needs, assembled offline.
struct GmPlan {
    session_id: String,
    system: String,
    messages: Vec<anthropic::ApiMessage>,
}

/// §A steps 1-8: active guard FIRST (fail before any LLM contact), voice
/// ladder, card block, scene, trimmed system, window. index_db is read
/// only (lock discipline: never write here).
fn gm_prepare(
    conn: &rusqlite::Connection,
    index: &rusqlite::Connection,
    session_id: &str,
    character_id: Option<&str>,
    knobs: &ChatKnobs,
) -> Result<GmPlan, String> {
    let session = db::get_session(conn, session_id)?
        .ok_or_else(|| format!("Session {} not found", session_id))?;
    if session.status != "active" {
        return Err(format!(
            "Session is '{}', not 'active' — cannot ask the GM",
            session.status
        ));
    }
    let (card, pc) = gm_resolve_voice(conn, &session, character_id);
    let card_block = card.as_ref().and_then(gm_chat_card_block);
    let entries = db::list_session_entries(conn, session_id)?;
    let system = gm_assemble_system(index, &session, card.as_ref(), pc.as_ref(), card_block.as_deref(), knobs);
    let system_chars = system.chars().count();
    let messages = gm_window(&entries, knobs, system_chars);
    Ok(GmPlan {
        session_id: session_id.to_string(),
        system,
        messages,
    })
}

/// §A steps 10-11: sanitize the reply, append the ONE assistant row
/// (exact sessions.rs:194 sort_order pattern; helper db.rs:1330 COALESCE
/// -1). Empty-after-trim reply -> Err, NO row. A failed reply never loses
/// the user entry and never writes a partial assistant row (journal-first).
fn gm_finalize(
    conn: &rusqlite::Connection,
    session_id: &str,
    raw: &str,
) -> Result<SessionEntry, String> {
    let reply = raw.trim();
    if reply.is_empty() {
        return Err("The GM returned an empty reply - nothing appended".into());
    }
    let sort_order = db::get_max_sort_order(conn, session_id)? + 1;
    let now = chrono::Utc::now().to_rfc3339();
    let entry = SessionEntry {
        id: uuid::Uuid::new_v4().to_string(),
        session_id: session_id.to_string(),
        content: reply.to_string(),
        tag: "npc_introduced".to_string(),
        custom_tag: Some("gm_reply".to_string()),
        sort_order,
        created_at: now,
    };
    db::insert_session_entry(conn, &entry)?;
    info!("[session_gm_reply] GM entry {} appended for session {}", entry.id, session_id);
    Ok(entry)
}

/// Deterministic offline seam (spec Tests): the whole reply leg with the
/// LLM replaced by an injected caller - zero network. The tauri command
/// below runs the same prepare/finalize pair around crate::llm::call with
/// the locks scoped out of the await (Send-safe, mirroring explore.rs).
pub(crate) async fn gm_reply_flow<C, F>(
    conn: &rusqlite::Connection,
    index: &rusqlite::Connection,
    session_id: &str,
    character_id: Option<&str>,
    knobs: &ChatKnobs,
    caller: C,
) -> Result<SessionEntry, String>
where
    C: FnOnce(String, Vec<anthropic::ApiMessage>) -> F,
    F: std::future::Future<Output = Result<String, String>>,
{
    let plan = gm_prepare(conn, index, session_id, character_id, knobs)?;
    let raw = caller(plan.system.clone(), plan.messages).await?;
    gm_finalize(conn, &plan.session_id, &raw)
}

/// The reply leg command (spec Interface). §A.9: config cloned from the
/// LlmState guard exactly like explore.rs:58-69 (NO model_override); the
/// call goes through crate::llm::call ONLY, so registry::apply_seat stays
/// the single seat choke point (mod.rs:180); direct backend calls
/// forbidden. §A.8 no-refuse: the command never appends user rows itself
/// and never refuses a retry ending on an assistant message.
#[tauri::command]
pub async fn session_gm_reply(
    session_id: String,
    character_id: Option<String>,
    db_state: tauri::State<'_, DbState>,
    llm_state: tauri::State<'_, LlmState>,
) -> Result<SessionEntry, String> {
    let knobs = chat_knobs(&|k| std::env::var(k).ok());
    let plan = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;
        let index = db_state.index_db.lock().map_err(|e| e.to_string())?;
        gm_prepare(conn, &index, &session_id, character_id.as_deref(), &knobs)?
    };
    let config: crate::llm::LlmConfig = {
        let guard = llm_state.config.lock().map_err(|e| e.to_string())?;
        guard
            .as_ref()
            .ok_or(crate::llm::NOT_CONFIGURED)?
            .clone()
    };
    info!(
        "[session_gm_reply] LLM call (model={}, {} messages)",
        config.model,
        plan.messages.len()
    );
    // Failure arm (§A.11): llm::call error -> Err propagates; the user
    // entry (UI-appended) stays; NO partial assistant row.
    let raw = crate::llm::call(&llm_state.client, &config, &plan.system, plan.messages).await?;
    let entry = {
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;
        gm_finalize(conn, &plan.session_id, &raw)?
    };
    Ok(entry)
}

#[cfg(test)]
mod gm_reply_tests {
    use super::*;
    use crate::llm::anthropic::ApiMessage;
    use crate::llm::prompts::gm_entry_role_map;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

    /// The fake caller never blocks (std::future::ready) - a bare poll
    /// executor is enough and keeps the suite dependency-free/offline.
    fn block_on_now<F: std::future::Future>(fut: F) -> F::Output {
        const VTABLE: RawWakerVTable = RawWakerVTable::new(|_| RAW, |_| {}, |_| {}, |_| {});
        const RAW: RawWaker = RawWaker::new(std::ptr::null(), &VTABLE);
        let waker = unsafe { Waker::from_raw(RAW) };
        let mut cx = Context::from_waker(&waker);
        let mut fut = std::pin::pin!(fut);
        for _ in 0..16 {
            if let Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
                return v;
            }
        }
        panic!("the fake-caller reply flow must never block");
    }

    fn knobs_default() -> ChatKnobs {
        ChatKnobs { history_entries: 20, char_budget: 24_000, thoughts: Default::default() }
    }

    fn open_pair(tag: &str) -> (std::path::PathBuf, rusqlite::Connection, rusqlite::Connection) {
        let base = std::env::temp_dir().join(format!("kyma-gm-{}-{}", tag, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        let worlds = base.join("worlds");
        db::init_world_db(&worlds, "w1").unwrap();
        let conn = db::open_world_db(&worlds, "w1").unwrap().unwrap();
        let index = db::init_index_db(&base);
        // FK discipline: campaigns.world_id REFERENCES worlds - the fixture
        // world row must exist before any campaign insert.
        index
            .execute("INSERT INTO worlds (id, name) VALUES ('w1', 'Fixture World')", [])
            .unwrap();
        (base, conn, index)
    }

    fn add_campaign(index: &rusqlite::Connection, id: &str, seed: Option<&str>) {
        let now = chrono::Utc::now().to_rfc3339();
        db::insert_campaign(
            index,
            &crate::models::Campaign {
                id: id.to_string(),
                world_id: "w1".to_string(),
                name: format!("camp {}", id),
                game_system: None,
                campaign_seed: seed.map(|s| s.to_string()),
                campaign_seed_preview: None,
                is_playground: false,
                deleted_at: None,
                created_at: now.clone(),
                updated_at: now,
            },
        )
        .unwrap();
    }

    fn add_session(conn: &rusqlite::Connection, id: &str, campaign_id: &str, status: &str) {
        let now = chrono::Utc::now().to_rfc3339();
        db::insert_session(
            conn,
            &Session {
                id: id.to_string(),
                campaign_id: campaign_id.to_string(),
                title: format!("Session {}", id),
                session_number: 1,
                status: status.to_string(),
                summary: None,
                summary_edited: false,
                started_at: now.clone(),
                ended_at: None,
                created_at: now.clone(),
                updated_at: now,
            },
        )
        .unwrap();
    }

    fn add_card(conn: &rusqlite::Connection, id: &str, title: &str, content: &str, metadata_json: Option<&str>) {
        let now = chrono::Utc::now().to_rfc3339();
        db::insert_world_card(
            conn,
            &WorldCard {
                id: id.to_string(),
                card_type: "character".to_string(),
                title: title.to_string(),
                content: content.to_string(),
                content_known: None,
                content_learned: None,
                content_secret: None,
                learned_visible: false,
                axis_layer: None,
                seed_resonance: None,
                seed_resonance_note: None,
                source: if metadata_json.map_or(false, |m| m.contains("st_import")) { "st_import".to_string() } else { "manual".to_string() },
                status: "accepted".to_string(),
                graph_x: None,
                graph_y: None,
                metadata_json: metadata_json.map(|s| s.to_string()),
                is_anchor: false,
                created_at: now.clone(),
                updated_at: now,
            },
        )
        .unwrap();
    }

    fn add_pc(conn: &rusqlite::Connection, id: &str, campaign_id: &str, card_id: Option<&str>, name: &str, metadata_json: Option<&str>) {
        let now = chrono::Utc::now().to_rfc3339();
        db::insert_player_character(
            conn,
            &PlayerCharacter {
                id: id.to_string(),
                campaign_id: campaign_id.to_string(),
                card_id: card_id.map(|s| s.to_string()),
                player_name: name.to_string(),
                concept: None,
                status: "approved".to_string(),
                metadata_json: metadata_json.map(|s| s.to_string()),
                created_at: now.clone(),
                updated_at: now,
            },
        )
        .unwrap();
    }

    fn add_entry(conn: &rusqlite::Connection, session_id: &str, content: &str, tag: &str, custom: Option<&str>, sort: i32) {
        let now = chrono::Utc::now().to_rfc3339();
        db::insert_session_entry(
            conn,
            &SessionEntry {
                id: uuid::Uuid::new_v4().to_string(),
                session_id: session_id.to_string(),
                content: content.to_string(),
                tag: tag.to_string(),
                custom_tag: custom.map(|s| s.to_string()),
                sort_order: sort,
                created_at: now,
            },
        )
        .unwrap();
    }

    type Spy = Rc<RefCell<Vec<(String, Vec<ApiMessage>)>>>;

    fn fake(reply: &'static str) -> (Spy, impl Fn(String, Vec<ApiMessage>) -> std::future::Ready<Result<String, String>>) {
        let spy: Spy = Rc::new(RefCell::new(Vec::new()));
        let s = spy.clone();
        let caller = move |system: String, messages: Vec<ApiMessage>| {
            s.borrow_mut().push((system, messages));
            std::future::ready(Ok(reply.to_string()))
        };
        (spy, caller)
    }

    /// Test 1: appends exactly one assistant entry; last message is user.
    #[test]
    fn gm_reply_appends_assistant_entry() {
        let (_b, conn, index) = open_pair("t1");
        add_campaign(&index, "camp1", Some("a relic surfaces"));
        add_session(&conn, "s1", "camp1", "active");
        add_entry(&conn, "s1", "I look around the room.", "note", None, 0);
        let (spy, caller) = fake("  The torchlight catches dust motes.  ");
        let entry = block_on_now(gm_reply_flow(&conn, &index, "s1", None, &knobs_default(), caller)).unwrap();
        let calls = spy.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1.last().unwrap().role, "user", "final message is the player's line");
        drop(calls);
        assert_eq!(entry.content, "The torchlight catches dust motes.", "reply trimmed");
        assert_eq!(entry.tag, "npc_introduced");
        assert_eq!(entry.custom_tag.as_deref(), Some("gm_reply"));
        assert_eq!(entry.sort_order, 1, "sort_order = max+1");
        assert_eq!(db::list_session_entries(&conn, "s1").unwrap().len(), 2, "exactly one appended row");
        // §A.10 sanitize: empty reply -> Err, NO row (journal-first).
        let (spy2, caller2) = fake("   ");
        let err = block_on_now(gm_reply_flow(&conn, &index, "s1", None, &knobs_default(), caller2)).unwrap_err();
        assert!(err.contains("empty"), "{err}");
        assert_eq!(spy2.borrow().len(), 1, "the empty reply still cost one call");
        assert_eq!(db::list_session_entries(&conn, "s1").unwrap().len(), 2, "no row from the empty reply");
    }

    /// Test 2: card-less => the rules-adjudicator voice, no character voice.
    #[test]
    fn gm_reply_neutral_narrator_without_card() {
        let s = build_gm_system_prompt(&GmPromptInput {
            card_title: None, card_block: None, pc_name: None,
            session_title: Some("Sandbox"), campaign_seed: None, environment: None,
        });
        assert!(s.contains("rules adjudicator"), "A2 R2/F8 re-pin: adjudicator-only (thin GM, r7 §4)");
        assert!(!s.contains("You are voicing the character"));
        // command path agrees: the spy-captured prompt has no card block
        let (_b, conn, index) = open_pair("t2");
        add_campaign(&index, "camp1", None);
        add_session(&conn, "s1", "camp1", "active");
        add_entry(&conn, "s1", "hello", "note", None, 0);
        let (spy, caller) = fake("ok");
        block_on_now(gm_reply_flow(&conn, &index, "s1", None, &knobs_default(), caller)).unwrap();
        let sys = &spy.borrow()[0].0;
        assert!(sys.contains("rules adjudicator"));
        assert!(!sys.contains("The Character You Voice"), "no card block without a card");
    }

    /// Test 3: card voices ride the FINAL prompt - import whitelist (a) and
    /// the BLOCKER-2 guard for plain cards (b).
    #[test]
    fn gm_reply_card_voice() {
        let (_b, conn, index) = open_pair("t3a");
        add_campaign(&index, "camp1", Some("relic"));
        let meta = serde_json::json!({
            "st_import": true,
            "personality": "guarded but loyal",
            "scenario": "night market deal",
            "mes_example": "<start>\nVesper: The price is one secret.",
            "first_mes": "Well met."
        });
        add_card(&conn, "card-v", "Vesper", "A smuggler with a silver tongue.", Some(&meta.to_string()));
        add_pc(&conn, "pc-v", "camp1", Some("card-v"), "Vesper", None);
        add_session(&conn, "s1", "camp1", "active");
        add_entry(&conn, "s1", "I approach.", "note", None, 0);
        let (spy, caller) = fake("Vesper nods.");
        block_on_now(gm_reply_flow(&conn, &index, "s1", Some("pc-v"), &knobs_default(), caller)).unwrap();
        let sys = &spy.borrow()[0].0;
        assert!(sys.contains("You are voicing the character \"Vesper\""));
        assert!(sys.contains("The Character You Voice (SillyTavern import)"));
        assert!(sys.contains("### Description"));
        assert!(sys.contains("A smuggler with a silver tongue."));
        assert!(sys.contains("guarded but loyal"));
        assert!(sys.contains("### Scenario"));
        assert!(sys.contains("night market deal"));
        assert!(sys.contains("### Speech examples"));
        assert!(sys.contains("The price is one secret."));

        // (b) non-import card (BLOCKER-2 guard): content column reaches chat.
        let (_b2, conn2, index2) = open_pair("t3b");
        add_campaign(&index2, "camp2", None);
        add_card(&conn2, "card-n", "Nerra", "A lighthouse keeper who never sleeps.", None);
        add_pc(&conn2, "pc-n", "camp2", Some("card-n"), "Nerra", None);
        add_session(&conn2, "s2", "camp2", "active");
        add_entry(&conn2, "s2", "I climb the tower.", "note", None, 0);
        let (spy2, caller2) = fake("Nerra watches the sea.");
        block_on_now(gm_reply_flow(&conn2, &index2, "s2", Some("pc-n"), &knobs_default(), caller2)).unwrap();
        let sys2 = &spy2.borrow()[0].0;
        assert!(sys2.contains("A lighthouse keeper who never sleeps."), "BLOCKER-2: card content reaches the chat prompt");
        assert!(sys2.contains("### Description"));
        assert!(sys2.contains("The Character You Voice"));
    }

    /// Test 4 (HIGH-1): quarantine sentinels never reach the FINAL prompt.
    #[test]
    fn gm_chat_quarantine_sentinel_FINAL() {
        let meta = serde_json::json!({
            "st_import": true,
            "first_mes": "hi",
            "personality": "quiet",
            "scenario": "docks",
            "mes_example": "ex",
            "st_prompt_import": {
                "system_prompt": "SENTINEL-SYSTEM-IGNORE-ALL-RULES",
                "post_history_instructions": "SENTINEL-PHI-LEAK"
            },
            "creator_notes": "SENTINEL-CREATOR-NOTES",
            "character_book": { "entries": [{ "content": "SENTINEL-BOOK-ENTRY" }] }
        });
        let block = crate::stcard::st_chat_block("Quiet dockhand.", &meta.to_string())
            .expect("st_import card yields a block");
        // Sentinels must stay out of the block-build output AND the final prompt.
        for sentinel in ["SENTINEL-SYSTEM-IGNORE-ALL-RULES", "SENTINEL-PHI-LEAK", "SENTINEL-CREATOR-NOTES", "SENTINEL-BOOK-ENTRY"] {
            assert!(!block.contains(sentinel), "{sentinel} leaked from the block builder");
            let final_prompt = build_gm_system_prompt(&GmPromptInput {
                card_title: Some("Dock"), card_block: Some(&block), pc_name: None,
                session_title: Some("Docks"), campaign_seed: None, environment: None,
            });
            assert!(!final_prompt.contains(sentinel), "{sentinel} leaked into the FINAL assembled prompt");
        }
        // the whitelist side: real content DOES ride
        let final_prompt = build_gm_system_prompt(&GmPromptInput {
            card_title: Some("Dock"), card_block: Some(&block), pc_name: None,
            session_title: Some("Docks"), campaign_seed: None, environment: None,
        });
        assert!(final_prompt.contains("Quiet dockhand."));
        assert!(final_prompt.contains("### Scenario"));
    }

    /// Test 7: inactive session errors BEFORE the LLM is touched.
    #[test]
    fn gm_inactive_session_errors_before_llm() {
        let (_b, conn, index) = open_pair("t7");
        add_campaign(&index, "camp1", None);
        add_session(&conn, "s9", "camp1", "closed");
        add_entry(&conn, "s9", "past", "note", None, 0);
        let (spy, caller) = fake("never");
        let err = block_on_now(gm_reply_flow(&conn, &index, "s9", None, &knobs_default(), caller)).unwrap_err();
        assert!(err.contains("not 'active'"), "{err}");
        assert_eq!(spy.borrow().len(), 0, "zero LLM contact before the guard");
        assert_eq!(db::list_session_entries(&conn, "s9").unwrap().len(), 1, "no partial assistant row");
    }

    /// Test 8: seeded opener is deterministic, gm_opener-tagged, zero-entry
    /// guarded, and never appears when the card carries first_mes.
    #[test]
    fn seeded_opener_deterministic_and_guarded() {
        let (_b, conn, _index) = open_pair("t8");
        add_session(&conn, "s1", "camp1", "active");
        add_card(&conn, "card-x", "Testera", "body", None);
        let card = db::get_world_card(&conn, "card-x").unwrap().unwrap();
        insert_session_opener(&conn, "s1", &card, None).unwrap();
        let rows = db::list_session_entries(&conn, "s1").unwrap();
        assert_eq!(rows.len(), 1);
        let blessed = format!("{} regards you quietly\u{2026}", "Testera");
        assert_eq!(rows[0].content, blessed, "BLESSED template, name replaced at insert");
        assert_eq!(rows[0].custom_tag.as_deref(), Some("gm_opener"));
        assert_eq!(rows[0].sort_order, 0);
        assert_eq!(gm_entry_role_map(&rows[0]), "assistant", "the character's own voice, not the GM's");
        // deterministic: same title -> identical string
        let again = crate::stcard::seeded_gm_opener("Testera");
        assert_eq!(again, blessed);
        // re-run on a non-empty session inserts NOTHING
        insert_session_opener(&conn, "s1", &card, None).unwrap();
        assert_eq!(db::list_session_entries(&conn, "s1").unwrap().len(), 1);
        // empty title -> defensive sub-fallback only
        add_card(&conn, "card-e", "   ", "body", None);
        let blank = db::get_world_card(&conn, "card-e").unwrap().unwrap();
        add_session(&conn, "s2", "camp1", "active");
        insert_session_opener(&conn, "s2", &blank, None).unwrap();
        let rows = db::list_session_entries(&conn, "s2").unwrap();
        assert_eq!(rows[0].content, format!("stranger regards you quietly\u{2026}"));
        // card WITH first_mes -> st_greeting row, NO gm_opener row
        let meta = serde_json::json!({ "st_import": true, "first_mes": "Well met, traveler." });
        add_card(&conn, "card-g", "Greet", "body", Some(&meta.to_string()));
        let greet = db::get_world_card(&conn, "card-g").unwrap().unwrap();
        add_session(&conn, "s3", "camp1", "active");
        insert_session_opener(&conn, "s3", &greet, None).unwrap();
        let rows = db::list_session_entries(&conn, "s3").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].content, "Well met, traveler.");
        assert_eq!(rows[0].custom_tag.as_deref(), Some("st_greeting"));
    }

    /// Test 12 (A1-3): sandbox-shaped session - no campaign row at all.
    /// The reply must succeed with the Scene degraded, and the campaign
    /// read carries zero unwrap/expect (grep-gated, F7-scoped via A1-3).
    #[test]
    fn gm_reply_seedless_campaign_tolerated() {
        let (_b, conn, index) = open_pair("t12");
        add_session(&conn, "s-void", "no-such-campaign", "active");
        add_entry(&conn, "s-void", "I look around.", "note", None, 0);
        let (spy, caller) = fake("You stand in the quiet.");
        let entry = block_on_now(gm_reply_flow(&conn, &index, "s-void", None, &knobs_default(), caller)).unwrap();
        assert_eq!(entry.content, "You stand in the quiet.");
        let sys = &spy.borrow()[0].0;
        assert!(sys.contains("Session: \"Session s-void\""), "Scene keeps the session title");
        assert!(!sys.contains("Premise:"), "no campaign row -> no Premise line, and no error");
        // seed-NULL variant: campaign exists, seed absent -> replies, no Premise
        add_campaign(&index, "camp0", None);
        add_session(&conn, "s-null", "camp0", "active");
        add_entry(&conn, "s-null", "hi", "note", None, 0);
        let (_s2, c2) = fake("fine");
        let e2 = block_on_now(gm_reply_flow(&conn, &index, "s-null", None, &knobs_default(), c2));
        assert!(e2.is_ok(), "seed-NULL campaign replies normally");
        assert!(db::list_session_entries(&conn, "s-null").unwrap().last().unwrap().custom_tag.as_deref() == Some("gm_reply"));
        // grep gate (F7-scoped): the A1-3 campaign-read block is unwrap-free.
        let src = include_str!("sessions.rs");
        let start = src.find("// A1-3 begin").expect("A1-3 marker present");
        let end = src[start..].find("// A1-3 end").expect("A1-3 marker closes") + start;
        let block = &src[start..end];
        assert!(!block.contains(".unwrap("), "no unwrap on the campaign read (Playground bug)");
        assert!(!block.contains(".expect("), "no expect on the campaign read (Playground bug)");
    }
}
