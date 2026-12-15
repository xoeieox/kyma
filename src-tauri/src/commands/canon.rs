//! Tauri commands for session canon (the Recorder) and the background pass
//! that records facts from play. Logic lives in `crate::canon`. The library
//! lock is never held across a model call.

use std::collections::HashSet;
use std::sync::Mutex;

use tauri::{Emitter, Manager};

use crate::canon::{self, CanonView, Control};
use crate::chat;
use crate::library::LibraryState;
use crate::llm::{anthropic::ApiMessage, LlmState};

/// Tells the screen a session's canon changed (or a pass failed).
pub const EVENT: &str = "canon-changed";

/// Sessions with a pass in flight: one at a time per session.
static RUNNING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Sessions where a turn ended while a pass was running: the pass goes round
/// once more when it finishes, so a slow model never skips a turn's work.
static AGAIN: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Each session's last summary attempt, for the meter (None = it worked).
static SUMMARY_ERROR: Mutex<Option<std::collections::HashMap<String, String>>> = Mutex::new(None);

fn claim(session_id: &str) -> bool {
    let mut g = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(HashSet::new).insert(session_id.to_string())
}

fn release(session_id: &str) {
    let mut g = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = g.as_mut() {
        s.remove(session_id);
    }
}

/// Whether a pass is running for this session (the meter says "summarizing").
pub fn busy(session_id: &str) -> bool {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.contains(session_id))
}

fn ask_again(session_id: &str) {
    AGAIN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).insert(session_id.to_string());
}

fn take_again(session_id: &str) -> bool {
    AGAIN.lock().unwrap_or_else(|e| e.into_inner()).as_mut().is_some_and(|s| s.remove(session_id))
}

/// Why the last summary for this session failed, if it did.
pub fn summary_error(session_id: &str) -> Option<String> {
    SUMMARY_ERROR.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(session_id).cloned())
}

fn set_summary_error(session_id: &str, error: Option<String>) {
    let mut g = SUMMARY_ERROR.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(Default::default);
    match error {
        Some(e) => m.insert(session_id.to_string(), e),
        None => m.remove(session_id),
    };
}

fn emit(app: &tauri::AppHandle, session_id: &str, error: Option<&str>) {
    let _ = app.emit(EVENT, serde_json::json!({ "session_id": session_id, "error": error }));
}

/// One recording pass over the lines since the last one. `min_new` is how
/// many new lines make it worth a call (1 for "Record now"). Returns how
/// many facts it stored, or `None` when nothing was due.
pub async fn pass(
    lib: &LibraryState,
    llm: &LlmState,
    session_id: &str,
    control: Control,
    min_new: usize,
    opts: &crate::play::TurnOptions,
) -> Result<Option<usize>, String> {
    if control == Control::Off {
        return Ok(None);
    }
    let last = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        canon::last_seq(&conn, session_id)
    };
    let Some((n, newest_seq)) = read_lines(lib, llm, session_id, control, last, min_new, usize::MAX, opts).await? else { return Ok(None) };
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    canon::set_last_seq(&conn, session_id, newest_seq)?;
    // The people the story brought in join the roster, quietly (D-294).
    if let Err(e) = crate::met::keep(&conn, session_id) {
        log::warn!("[met] {session_id}: {e}");
    }
    Ok(Some(n))
}

/// Record the facts in the lines after `last` (at most `max_new` of them).
/// Returns how many facts it stored and the seq of the last line it read, or
/// `None` when nothing was due. Moves no cursor: the caller keeps its own.
#[allow(clippy::too_many_arguments)]
pub async fn read_lines(
    lib: &LibraryState,
    llm: &LlmState,
    session_id: &str,
    control: Control,
    last: i64,
    min_new: usize,
    max_new: usize,
    opts: &crate::play::TurnOptions,
) -> Result<Option<(usize, i64)>, String> {
    let cfg = opts.background_lane(llm).ok_or_else(|| crate::llm::NOT_CONFIGURED.to_string())?;
    let (prompt, log, shown, secrets, first_new_turn, newest_seq) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        // A test table's guide lines are outside the story: never recorded.
        let log = chat::story(&conn, session_id)?;
        let Some((first_new, slice)) = canon::due_window(&log, last, min_new, max_new) else { return Ok(None) };
        let cast = chat::cast_cards(&conn, session_id)?;
        let user = chat::get_session(&conn, session_id)?.user_name;
        let held = canon::facts(&conn, session_id)?;
        let shown = canon::shown_to_pass(&held);
        let secrets = canon::secrets_to_pass(&held);
        // The context lines shown before the new ones come first in the slice.
        let slice_start = first_new - slice.iter().take_while(|m| m.seq <= last).count() + 1;
        let names = |m: &chat::ChatMessage| match (m.kind.as_str(), m.character_id.as_deref()) {
            ("npc", Some(id)) => cast.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_else(|| "Someone".into()),
            ("scene", _) => "Narration".into(),
            ("check", _) | ("combat", _) => "Kyma".into(),
            _ => if user.trim().is_empty() { "Player".into() } else { format!("{} (player)", user.trim()) },
        };
        let prompt = canon::pass_prompt(slice, slice_start, first_new + 1, &names, &shown, &secrets);
        let newest = slice.last().map(|m| m.seq).unwrap_or(0);
        (prompt, log, shown, secrets, first_new + 1, newest)
    };
    let (text, _) = crate::llm::trace::stage(
        "canon.pass",
        "utility",
        crate::assist::ask_model(
            &llm.client,
            &cfg,
            "You record facts precisely and briefly. You answer only in the format asked.",
            vec![ApiMessage { role: "user".into(), content: prompt }],
        ),
    )
    .await?;
    let found = canon::parse_found(&text)?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let n = canon::store_found(&conn, session_id, control, &found, &log, &shown, &secrets, first_new_turn)?;
    log::info!("[canon] {session_id}: {n} fact(s) from lines {first_new_turn} to seq {newest_seq}");
    Ok(Some((n, newest_seq)))
}

/// Summarize the lines that have fallen out of the model's view, if enough
/// are waiting (D-070). Written from the lines, never from a summary.
pub async fn compact(lib: &LibraryState, llm: &LlmState, session_id: &str, opts: &crate::play::TurnOptions) -> Result<bool, String> {
    if !opts.compaction_on() {
        return Ok(false);
    }
    let cfg = opts.background_lane(llm).ok_or_else(|| crate::llm::NOT_CONFIGURED.to_string())?;
    let (prompt, from_seq, to_seq) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let (lanes, log) = crate::play::next_lanes(&crate::commands::chat::QUIET, &conn, session_id, opts)?;
        let done = crate::compaction::standing(&conn, session_id, &log)?;
        let Some(lines) = crate::compaction::due(&log, lanes.history_from, &done, opts.compaction_min(), opts.compaction_max()) else { return Ok(false) };
        let cast = chat::cast_cards(&conn, session_id)?;
        let user = chat::get_session(&conn, session_id)?.user_name;
        let names = |m: &chat::ChatMessage| match (m.kind.as_str(), m.character_id.as_deref()) {
            ("npc", Some(id)) => cast.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_else(|| "Someone".into()),
            ("scene", _) => "Narration".into(),
            ("check", _) | ("combat", _) => "Kyma".into(),
            _ => if user.trim().is_empty() { "The player".into() } else { user.trim().to_string() },
        };
        (crate::compaction::prompt(lines, &names, crate::mods::ALL), lines[0].seq, lines[lines.len() - 1].seq)
    };
    let (text, _) = crate::llm::trace::stage(
        "compaction.summary",
        "utility",
        crate::assist::ask_model(&llm.client, &cfg, "You summarize stories faithfully and briefly.", vec![ApiMessage { role: "user".into(), content: prompt }]),
    )
    .await?;
    let text = text.trim();
    if text.is_empty() {
        return Err("The summary came back empty.".into());
    }
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::compaction::store(&conn, session_id, from_seq, to_seq, text)?;
    log::info!("[compaction] {session_id}: summarized seq {from_seq}..{to_seq}");
    Ok(true)
}

/// After a turn, in the background: record what the new lines established
/// (when enough are in) and summarize what fell out of view, side by side.
/// A turn that ends while this runs is not dropped: the pass goes round again.
pub fn after_turn(app: &tauri::AppHandle, session_id: &str, opts: &crate::play::TurnOptions) {
    if !claim(session_id) {
        ask_again(session_id);
        return;
    }
    let app = app.clone();
    let sid = session_id.to_string();
    let opts = opts.clone();
    let _ = app.emit(crate::commands::chat::CONTEXT_EVENT, serde_json::json!({ "session_id": sid }));
    tauri::async_runtime::spawn(crate::llm::trace::background(async move {
        let lib = app.state::<LibraryState>();
        let llm = app.state::<LlmState>();
        let control = opts.canon.unwrap_or_default();
        loop {
            // Long sessions may have several stretches waiting; one per round is enough.
            let (r, c) = tokio::join!(pass(&lib, &llm, &sid, control, canon::PASS_EVERY, &opts), compact(&lib, &llm, &sid, &opts));
            match r {
                Ok(Some(_)) => emit(&app, &sid, None),
                Ok(None) => {}
                Err(e) => {
                    log::warn!("[canon] {sid}: {e}");
                    emit(&app, &sid, Some(&e));
                }
            }
            match c {
                Ok(done) => {
                    if done {
                        set_summary_error(&sid, None);
                    }
                }
                Err(e) => {
                    log::warn!("[compaction] {sid}: {e}");
                    set_summary_error(&sid, Some(e));
                }
            }
            if !take_again(&sid) {
                break;
            }
        }
        release(&sid);
        let _ = app.emit(crate::commands::chat::CONTEXT_EVENT, serde_json::json!({ "session_id": sid }));
    }));
}

fn with_view(lib: &LibraryState, session_id: &str, f: impl FnOnce(&rusqlite::Connection) -> Result<(), String>) -> Result<CanonView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    f(&conn)?;
    canon::view(&conn, session_id)
}

#[tauri::command]
pub fn canon_get(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<CanonView, String> {
    with_view(&lib, &session_id, |_| Ok(()))
}

#[tauri::command]
pub fn canon_set_state(session_id: String, id: String, state: String, lib: tauri::State<'_, LibraryState>) -> Result<CanonView, String> {
    with_view(&lib, &session_id, |c| {
        canon::set_state(c, &id, &state)?;
        // Accepting a person the model only suggested (Strict) keeps them.
        if state == "accepted" {
            if let Err(e) = crate::met::keep(c, &session_id) {
                log::warn!("[met] {session_id}: {e}");
            }
        }
        Ok(())
    })
}

#[tauri::command]
pub fn canon_edit(
    session_id: String,
    id: String,
    subject: String,
    kind: String,
    text: String,
    lib: tauri::State<'_, LibraryState>,
) -> Result<CanonView, String> {
    with_view(&lib, &session_id, |c| canon::edit(c, &id, &subject, &kind, &text))
}

/// Write a fact down. With `message_id` it is "write that down" from a line
/// (credited to whoever said it); without, the player writes it as author,
/// and it never appears in the log (D-078).
#[tauri::command]
pub fn canon_add(
    session_id: String,
    subject: String,
    kind: String,
    text: String,
    message_id: Option<String>,
    lib: tauri::State<'_, LibraryState>,
) -> Result<CanonView, String> {
    with_view(&lib, &session_id, |c| {
        let by = match message_id.as_deref() {
            Some(mid) => {
                let log = chat::messages(c, &session_id)?;
                let m = log.iter().find(|m| m.id == mid).ok_or("That line isn't in this session any more.")?;
                if m.kind == "pc" { "pc" } else { "npc" }
            }
            None => "gm",
        };
        canon::add(c, &session_id, &subject, &kind, &text, "accepted", by, message_id.as_deref(), None).map(|_| ())
    })
}

#[tauri::command]
pub fn canon_remove(session_id: String, id: String, lib: tauri::State<'_, LibraryState>) -> Result<CanonView, String> {
    with_view(&lib, &session_id, |c| canon::remove(c, &id))
}

/// "Was that wrong, or did something change?" `how`: wrong | changed | keep.
#[tauri::command]
pub fn canon_resolve(session_id: String, id: String, how: String, lib: tauri::State<'_, LibraryState>) -> Result<CanonView, String> {
    with_view(&lib, &session_id, |c| canon::resolve(c, &id, &how))
}

/// Record now, whatever the count of new lines.
#[tauri::command]
pub async fn canon_record_now(
    session_id: String,
    control: Option<Control>,
    lib: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, LlmState>,
) -> Result<CanonView, String> {
    let control = match control.unwrap_or_default() {
        Control::Off => Control::Hybrid,
        c => c,
    };
    if !claim(&session_id) {
        return Err("Kyma is already recording this session.".into());
    }
    let r = pass(&lib, &llm, &session_id, control, 1, &Default::default()).await;
    release(&session_id);
    r?;
    with_view(&lib, &session_id, |_| Ok(()))
}

#[cfg(test)]
mod live {
    //! Against a real model lane. Run by hand:
    //! `KYMA_LIVE_URL=http://127.0.0.1:8765/v1 KYMA_LIVE_MODEL=... cargo test --lib live_ -- --ignored --nocapture`
    use super::*;
    use std::sync::Mutex;

    fn states() -> Option<(LibraryState, LlmState, String, Vec<String>)> {
        let url = std::env::var("KYMA_LIVE_URL").ok()?;
        let model = std::env::var("KYMA_LIVE_MODEL").unwrap_or_default();
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let mut ids = Vec::new();
        for name in ["Maud", "Tobin"] {
            let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0",
                "data": {"name": name, "description": "", "personality": "", "scenario": "", "first_mes": "", "mes_example": ""}}).to_string();
            let p = crate::library::parse_card(json.clone(), "json", format!("{name}.json"), json.into_bytes(), None).unwrap();
            ids.push(crate::library::import_parsed(&conn, vec![p], None).unwrap().added.remove(0).id);
        }
        let sid = chat::create_session(&conn, &ids, None, "Kit").unwrap().id;
        let cfg = crate::llm::LlmConfig {
            api_key: "x".into(),
            model,
            max_tokens: 2048,
            context_window: None,
            provider: crate::llm::Provider::OpenaiCompatible,
            base_url: url,
            connect_timeout_secs: 5,
            request_timeout_secs: 300,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        };
        let llm = LlmState { config: Mutex::new(Some(cfg.clone())), utility: Mutex::new(Some(cfg)), client: reqwest::Client::new() };
        Some((LibraryState { db: Mutex::new(conn) }, llm, sid, ids))
    }

    #[tokio::test]
    #[ignore]
    async fn live_records_then_flags_a_contradiction() {
        let Some((lib, llm, sid, ids)) = states() else { return };
        let say = |kind: &str, who: Option<&str>, text: &str| {
            let c = lib.db.lock().unwrap();
            chat::append(&c, &sid, kind, who, text).unwrap();
        };
        say("pc", None, "I push open the temple door and shake the rain off my cloak. \"Who keeps this place?\"");
        say("npc", Some(&ids[0]), "\"Jahani does. He's the keeper of initiates, has been since the flood.\" Maud nods at a thin man by the brazier. \"And mind the sword, Kit. Steel isn't welcome past the second arch.\"");
        say("pc", None, "I unbuckle my sword and leave it with Maud. \"Then you hold it for me.\"");
        let n = pass(&lib, &llm, &sid, Control::Strict, 1, &Default::default()).await.unwrap();
        let v = { canon::view(&lib.db.lock().unwrap(), &sid).unwrap() };
        println!("first pass stored {n:?}");
        for f in &v.facts {
            println!("  [{}|{}] {}: {} (turn {:?})", f.state, f.established_by, f.subject, f.text, f.source_turn);
        }
        assert!(v.facts.iter().any(|f| f.subject.contains("Jahani")), "Jahani's role should be recorded");
        say("npc", Some(&ids[1]), "Tobin snorts. \"Jahani? Jahani drowned in the flood. The temple's had no keeper of initiates for ten years.\"");
        say("pc", None, "I look between them. \"Well, which is it?\"");
        let n = pass(&lib, &llm, &sid, Control::Strict, 1, &Default::default()).await.unwrap();
        let v = { canon::view(&lib.db.lock().unwrap(), &sid).unwrap() };
        println!("second pass stored {n:?}; contradictions {:?}", v.contradictions);
        for f in &v.facts {
            println!("  [{}|{}] {}: {} (turn {:?}) conflicts {:?}", f.state, f.established_by, f.subject, f.text, f.source_turn, f.conflicts_with);
        }
        assert!(!v.contradictions.is_empty(), "Tobin's claim should be flagged against Maud's");
        // What the next reply would be told.
        let log = { chat::messages(&lib.db.lock().unwrap(), &sid).unwrap() };
        println!("{}", canon::lane(&v.facts, &log, &ids[0]));
    }
}
