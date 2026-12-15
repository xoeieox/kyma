//! Tauri commands for chat sessions and the model lanes. Logic lives in
//! `crate::chat`, `crate::play` (the turn) and `crate::llm`; these lock, call,
//! and unlock. `KymaHost` is the Kyma app as the turn's host. The library
//! lock is never held across a model call.

use serde::Serialize;
use tauri::Emitter;

use crate::chat::{self, Opener, SessionSummary, SessionView};
use crate::gate::Mod;
use crate::play::{self, lane_cfg, Turn, TurnOptions};
use crate::mods::ALL as MODS;
use crate::library::LibraryState;
use crate::llm::config::{self, Lane, ProviderPreset};
use crate::llm::{self, LaneStatus, LlmConfig, LlmState, Provider};

#[derive(Serialize)]
pub struct LlmStatus {
    pub chat: LaneStatus,
    pub utility: LaneStatus,
    pub catalog: Vec<ProviderPreset>,
    pub env_files: crate::envfile::EnvFiles,
}

#[tauri::command]
pub fn llm_status(
    llm: tauri::State<'_, LlmState>,
    env_files: tauri::State<'_, crate::envfile::EnvFiles>,
) -> Result<LlmStatus, String> {
    let chat = llm.config.lock().map_err(|e| e.to_string())?.clone();
    let utility = llm.utility.lock().map_err(|e| e.to_string())?.clone();
    Ok(LlmStatus {
        chat: llm::lane_status(Lane::Chat, chat.as_ref()),
        utility: llm::lane_status(Lane::Utility, utility.as_ref()),
        catalog: config::catalog(),
        env_files: env_files.inner().clone(),
    })
}

/// Check connection: the models a lane serves (OpenAI-compatible), or the
/// configured model (Anthropic, which has no unauthenticated list).
#[tauri::command]
pub async fn llm_check(lane: String, llm: tauri::State<'_, LlmState>) -> Result<Vec<String>, String> {
    let lane = if lane == "utility" { Lane::Utility } else { Lane::Chat };
    let cfg = lane_cfg(&llm, lane)?;
    check_config(&cfg).await.map_err(|e| llm::lane_error(&cfg, e))
}

/// The check-connection rule, for any config (a lane's, or a saved setup
/// being tested). Shared by `llm_check` and `setup_test`.
pub async fn check_config(cfg: &LlmConfig) -> Result<Vec<String>, String> {
    match cfg.provider {
        Provider::OpenaiCompatible => llm::openai::list_models(cfg).await,
        Provider::Anthropic => Ok(vec![cfg.model.clone()]),
    }
}

#[tauri::command]
pub fn chat_list(lib: tauri::State<'_, LibraryState>) -> Result<Vec<SessionSummary>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::list_sessions(&conn)
}

/// The sessions with these characters (D-185); `exact`: and nobody else.
#[tauri::command]
pub fn chat_list_with(ids: Vec<String>, exact: bool, lib: tauri::State<'_, LibraryState>) -> Result<Vec<SessionSummary>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::sessions_with(&conn, &ids, exact)
}

#[tauri::command]
pub fn chat_get(id: String, lib: tauri::State<'_, LibraryState>) -> Result<SessionView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::get_session(&conn, &id)
}

/// The built-in guide's character id, added to the roster the first time.
#[tauri::command]
pub fn assistant_ensure(lib: tauri::State<'_, LibraryState>) -> Result<String, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::assistant::ensure(&conn)
}

#[tauri::command]
pub fn chat_create(
    character_ids: Vec<String>,
    opener: Option<Opener>,
    user_name: String,
    player_id: Option<String>,
    lib: tauri::State<'_, LibraryState>,
) -> Result<SessionView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    if let Some(pid) = player_id.as_deref().filter(|p| character_ids.iter().any(|c| c == p)) {
        return Err(format!("{pid} can't be both the cast and the player."));
    }
    // Their name is {{user}} from the very first greeting.
    let user_name = player_id
        .as_deref()
        .and_then(|pid| chat::card(&conn, pid).ok().flatten())
        .map(|c| c.name)
        .unwrap_or(user_name);
    let v = chat::create_session(&conn, &character_ids, opener.as_ref(), &user_name)?;
    match player_id {
        Some(pid) => chat::set_player(&conn, &v.id, Some(&pid)),
        None => Ok(v),
    }
}

/// Play as one of your own characters from here on (or `None` for just a name).
#[tauri::command]
pub fn chat_set_player(session_id: String, character_id: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<SessionView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::set_player(&conn, &session_id, character_id.as_deref())
}

/// Move a cast member onto another version of the same character (F3): the
/// in-session version switch. History carries; only the member row moves.
#[tauri::command]
pub fn chat_switch_member_version(session_id: String, from: String, to: String, lib: tauri::State<'_, LibraryState>) -> Result<SessionView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::chat_switch_member_version(&conn, &session_id, &from, &to)
}

/// Move the player's character onto another version (F3): updates `pc_id`
/// only, never the player's name.
#[tauri::command]
pub fn chat_switch_player_version(session_id: String, to: String, lib: tauri::State<'_, LibraryState>) -> Result<SessionView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::chat_switch_player_version(&conn, &session_id, &to)
}

/// Hide every line after `message_id` (kept, not deleted) and return the log.
#[tauri::command]
pub fn chat_rewind(
    session_id: String,
    message_id: String,
    lib: tauri::State<'_, LibraryState>,
) -> Result<SessionView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::staging::rewind(&conn, &session_id, &message_id)?;
    chat::get_session(&conn, &session_id)
}

/// Replace a line's text; the old text stays as a revision. Returns the log.
#[tauri::command]
pub fn chat_edit(
    session_id: String,
    message_id: String,
    content: String,
    lib: tauri::State<'_, LibraryState>,
) -> Result<SessionView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::check_visible_in(&conn, &session_id, &message_id)?;
    chat::edit_message(&conn, &message_id, &content)?;
    chat::get_session(&conn, &session_id)
}

/// A player line's beats as the engine reads them now: its kept reading,
/// else its markup (turn beats, "read as").
#[tauri::command]
pub fn chat_turn_beats(session_id: String, message_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Vec<crate::turn::Beat>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let m = chat::messages(&conn, &session_id)?.into_iter().find(|m| m.id == message_id).ok_or("That line no longer exists.")?;
    Ok(crate::turn::beats_of(&m))
}

/// The player's fix to how a line was read (D-121). The words stay as
/// written; only which beat is said, done or thought changes.
#[tauri::command]
pub fn chat_set_turn(
    session_id: String,
    message_id: String,
    beats: Vec<crate::turn::Beat>,
    lib: tauri::State<'_, LibraryState>,
) -> Result<SessionView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let m = chat::messages(&conn, &session_id)?.into_iter().find(|m| m.id == message_id).ok_or("That line no longer exists.")?;
    crate::turn::set_by_player(&conn, &m, beats)?;
    chat::get_session(&conn, &session_id)
}

#[tauri::command]
pub fn chat_delete(id: String, lib: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::delete_session(&conn, MODS, &id)
}

/// Move sessions to Trash (D-249); starred ones stay unless `include_starred` (D-251).
#[tauri::command]
pub fn chat_trash(ids: Vec<String>, include_starred: bool, lib: tauri::State<'_, LibraryState>) -> Result<chat::Trashed, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::trash_sessions(&conn, &ids, include_starred)
}

#[tauri::command]
pub fn chat_restore(ids: Vec<String>, lib: tauri::State<'_, LibraryState>) -> Result<usize, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::restore_sessions(&conn, &ids)
}

#[tauri::command]
pub fn chat_trash_list(lib: tauri::State<'_, LibraryState>) -> Result<Vec<SessionSummary>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::list_trash(&conn)
}

/// What deleting these for good would take, for the confirm.
#[tauri::command]
pub fn chat_delete_cost(ids: Vec<String>, lib: tauri::State<'_, LibraryState>) -> Result<chat::DeleteCost, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::delete_cost(&conn, &ids)
}

/// Delete sessions for good, from Trash. Only sessions already in Trash go.
#[tauri::command]
pub fn chat_delete_for_good(ids: Vec<String>, lib: tauri::State<'_, LibraryState>) -> Result<usize, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let trash: Vec<String> = chat::list_trash(&conn)?.into_iter().map(|s| s.id).filter(|id| ids.contains(id)).collect();
    for id in &trash {
        chat::delete_session(&conn, MODS, id)?;
    }
    Ok(trash.len())
}

#[tauri::command]
pub fn chat_star(ids: Vec<String>, on: bool, lib: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::set_starred(&conn, &ids, on)
}

/// My order (D-255): the sessions as dragged, first at the top.
#[tauri::command]
pub fn chat_order(ids: Vec<String>, lib: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::set_order(&conn, &ids)
}

#[tauri::command]
pub fn chat_rename(id: String, title: String, lib: tauri::State<'_, LibraryState>) -> Result<(), String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    chat::rename_session(&conn, &id, &title)
}

/// Branch a session at a line (its last when `at` is empty), D-250: the new
/// session opens with what was true then. All or nothing.
#[tauri::command]
pub fn chat_branch(id: String, at: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<SessionView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    branch(&conn, &id, at.as_deref())
}

pub fn branch(conn: &rusqlite::Connection, id: &str, at: Option<&str>) -> Result<SessionView, String> {
    conn.execute_batch("SAVEPOINT branch").map_err(|e| e.to_string())?;
    let made = crate::branch::branch_session(conn, MODS, id, at).and_then(|b| branch_app_rows(conn, &b).map(|_| b));
    match made {
        Ok(b) => {
            conn.execute_batch("RELEASE branch").map_err(|e| e.to_string())?;
            chat::get_session(conn, &b.to)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK TO branch; RELEASE branch; DROP TABLE IF EXISTS temp.branch_map;");
            Err(e)
        }
    }
}

/// The app's rows a branch takes: chapters begun by its line (the last one
/// left open), journal marks whose lines all came along, entrances and
/// backstage talk from before the line (an entrance that fired later waits again).
fn branch_app_rows(conn: &rusqlite::Connection, b: &crate::branch::BranchMap) -> Result<(), String> {
    use rusqlite::types::Value;
    let copy = crate::branch::copy_rows;
    let to = Value::Text(b.to.clone());
    let from = Value::Text(b.from.clone());
    let at = Value::Text(b.fork_at.clone());
    let fresh = || Value::Text(uuid::Uuid::new_v4().to_string());
    copy(conn, "chat_sitting", "session_id = ?1 AND (n = 1 OR after_seq < ?2)", &[from.clone(), Value::Integer(b.fork_seq)], &|c, v| match c {
        "session_id" => Some(to.clone()),
        _ => Some(v),
    })?;
    conn.execute(
        "UPDATE chat_sitting SET ended_at = NULL WHERE session_id = ?1 AND n = (SELECT MAX(n) FROM chat_sitting WHERE session_id = ?1)",
        rusqlite::params![b.to],
    )
    .map_err(|e| e.to_string())?;
    let mut st = conn.prepare("SELECT id, message_ids FROM journal_entry WHERE session_id = ?1").map_err(|e| e.to_string())?;
    let marks: Vec<(String, String)> = st.query_map(rusqlite::params![b.from], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    for (mark, ids) in marks {
        let old: Vec<String> = serde_json::from_str(&ids).unwrap_or_default();
        let Some(new) = old.iter().map(|o| b.new_id(o).map(str::to_string)).collect::<Option<Vec<_>>>() else { continue };
        let new = serde_json::to_string(&new).map_err(|e| e.to_string())?;
        copy(conn, "journal_entry", "id = ?1", &[Value::Text(mark)], &|c, v| match c {
            "id" => Some(fresh()),
            "session_id" => Some(to.clone()),
            "message_ids" => Some(Value::Text(new.clone())),
            _ => Some(v),
        })?;
    }
    copy(conn, "staged_entrance", "session_id = ?1 AND created_at <= ?2", &[from.clone(), at.clone()], &|c, v| match c {
        "id" => Some(fresh()),
        "session_id" => Some(to.clone()),
        "fired_message_id" => Some(match &v {
            Value::Text(o) => b.new_id(o).map_or(Value::Null, |n| Value::Text(n.into())),
            _ => v,
        }),
        _ => Some(v),
    })?;
    conn.execute(
        "UPDATE staged_entrance SET state = 'waiting' WHERE session_id = ?1 AND state = 'entered' AND fired_message_id IS NULL",
        rusqlite::params![b.to],
    )
    .map_err(|e| e.to_string())?;
    copy(conn, "backstage_turn", "session_id = ?1 AND created_at <= ?2", &[from, at], &|c, v| match c {
        "id" => Some(fresh()),
        "session_id" => Some(to.clone()),
        _ => Some(v),
    })?;
    Ok(())
}

/// Delete for good the sessions whose 30 days in Trash are up (at start).
pub fn empty_due_trash(conn: &rusqlite::Connection) -> Result<usize, String> {
    let due = chat::trash_due(conn, chat::TRASH_DAYS)?;
    for id in &due {
        chat::delete_session(conn, MODS, id)?;
    }
    Ok(due.len())
}

/// The context in view changed (a summary landed): the meter reads again.
pub const CONTEXT_EVENT: &str = "context-changed";

/// What the next reply's prompt holds, for the meter: sizes by lane, the
/// budget, and where the lines in view begin. Tokens are estimated at four
/// characters each, so the meter says "about".
#[derive(Serialize)]
pub struct ContextView {
    pub frame: usize,
    pub voice: usize,
    pub state: usize,
    pub lore: usize,
    pub history: usize,
    /// Characters the whole prompt may use (KYMA_CHAT_CHAR_BUDGET): the soft line.
    pub budget: usize,
    /// The model's own window in tokens, if set (KYMA_LLM_CHAT_CONTEXT_TOKENS).
    pub window_tokens: Option<usize>,
    /// The first line the model can see; None when it sees them all.
    pub first_in_view: Option<String>,
    pub lines_in_view: usize,
    pub lines: usize,
    /// Lines out of view that a summary covers.
    pub summarized: usize,
    /// Lines out of view that no summary covers yet.
    pub waiting: usize,
    /// Lines that must wait out of view before a summary is written.
    pub summarize_after: usize,
    /// Summaries are on (Settings › Context).
    pub compaction: bool,
    /// A background pass (canon and summary) is running for this session.
    pub summarizing: bool,
    /// Why the last summary failed, until one works.
    pub summary_error: Option<String>,
}

#[tauri::command]
pub fn chat_context(session_id: String, opts: Option<TurnOptions>, lib: tauri::State<'_, LibraryState>) -> Result<ContextView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let opts = opts.unwrap_or_default();
    let (lanes, log) = play::next_lanes(&QUIET, &conn, &session_id, &opts)?;
    let done = crate::compaction::standing(&conn, &session_id, &log)?;
    let chars = |s: &str| s.chars().count();
    let first = log.get(lanes.history_from).map(|m| m.seq);
    let summarized = log[..lanes.history_from.min(log.len())]
        .iter()
        .filter(|m| done.iter().any(|s| s.from_seq <= m.seq && m.seq <= s.to_seq))
        .count();
    Ok(ContextView {
        frame: chars(&lanes.frame),
        voice: chars(&lanes.voice),
        state: chars(&lanes.state),
        lore: chars(&lanes.lore),
        history: lanes.history.iter().map(|m| chars(&m.content)).sum(),
        budget: opts.knobs().char_budget,
        window_tokens: std::env::var("KYMA_LLM_CHAT_CONTEXT_TOKENS").ok().and_then(|v| v.trim().parse().ok()),
        first_in_view: if lanes.history_from > 0 { log.get(lanes.history_from).map(|m| m.id.clone()) } else { None },
        lines_in_view: log.len() - lanes.history_from.min(log.len()),
        lines: log.len(),
        summarized: if first.is_some() { summarized } else { 0 },
        waiting: crate::compaction::waiting(&log, lanes.history_from, &done).len(),
        summarize_after: opts.compaction_min(),
        compaction: opts.compaction_on(),
        summarizing: crate::commands::canon::busy(&session_id),
        summary_error: crate::commands::canon::summary_error(&session_id),
    })
}


/// The Kyma app as the engine's host (D-167): the mods it loads, the screen
/// (`chat-line` events), the canon and summary passes after a turn, and the
/// guide at a test table. Without an app handle it is quiet (tests, the meter).
pub(crate) struct KymaHost<'a> {
    pub app: Option<&'a tauri::AppHandle>,
}

impl play::Host for KymaHost<'_> {
    fn mods(&self) -> &[&dyn Mod] {
        MODS
    }
    /// A line has just been stored: tell the screen at once, so the engine's
    /// rolls show while the model is still working (Erah, 10-15). The turn's
    /// final result still carries the whole log; this is only the early look.
    fn tell(&self, session_id: &str, m: &chat::ChatMessage) {
        if let Some(app) = self.app {
            let _ = app.emit("chat-line", serde_json::json!({ "session_id": session_id, "message": m }));
        }
    }
    fn after_turn(&self, session_id: &str, opts: &TurnOptions) {
        if let Some(app) = self.app {
            // "Add small props myself": plain props the story handled join My items before the next turn.
            {
                use tauri::Manager;
                if let (Ok(dir), Some(lib)) = (app.path().app_data_dir(), app.try_state::<LibraryState>()) {
                    if let Ok(conn) = lib.db.lock() {
                        let _ = crate::commands::body::auto_items(&conn, &dir, session_id);
                    }
                }
            }
            crate::commands::canon::after_turn(app, session_id, opts);
        }
    }
    fn table_guide(&self, conn: &rusqlite::Connection, cast: &[crate::library::CardView]) -> Option<String> {
        crate::assistant::table_guide(conn, cast)
    }
    fn is_guide(&self, conn: &rusqlite::Connection, id: &str) -> bool {
        crate::assistant::is_guide(conn, id)
    }
    fn is_aside(&self, guide: Option<&str>, speaker: Option<&str>, line: &str) -> bool {
        crate::assistant::is_aside(guide, speaker, line)
    }
    fn guide_lane(&self, conn: &rusqlite::Connection, session_id: &str, who: &crate::library::CardView, cast: &[crate::library::CardView], history: &[chat::ChatMessage], opts: &TurnOptions) -> String {
        crate::guide_tests::lane(conn, session_id, who, cast, history, opts)
    }
    /// The guide's reply at a test table: its result and bug blocks are taken
    /// out and kept, and the words go in the log as a `guide` line.
    fn guide_reply(&self, lib: &LibraryState, session_id: &str, guide_id: &str, guide_name: &str, user_name: &str, opts: &TurnOptions, done: &llm::Completion) -> Result<bool, String> {
        let taken = crate::guide_tests::take_blocks(&chat::clean_reply(&done.text, guide_name, user_name));
        if taken.text.is_empty() && taken.results.is_empty() && taken.bug.is_none() {
            return Err(format!("{guide_name}'s reply came back empty. Try again."));
        }
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let text = if taken.text.is_empty() { "Noted.".to_string() } else { taken.text.clone() };
        // A pass the engine overrules is said on the line the person reads (D-228), not only in the record.
        let text = match crate::guide_tests::engine_word(&conn, session_id, &taken.results) {
            Some(w) => format!("{text}\n\n{w}"),
            None => text,
        };
        let m = chat::append(&conn, session_id, "guide", Some(guide_id), &text)?;
        crate::replies::record(&conn, crate::replies::Row { surface: "session", owner_id: session_id, table: "chat_message", id: &m.id, step: "guide", lane: "chat" }, done)?;
        for (test, result, note) in &taken.results {
            if !crate::guide_tests::record(&conn, test, result, note, Some(session_id), Some(&m.id))? {
                log::info!("[guide] dropped result {test} {result}");
            }
        }
        if let Some(bug) = &taken.bug {
            let story = chat::story(&conn, session_id)?;
            let cast = chat::cast_cards(&conn, session_id)?;
            let mut trace = crate::guide_tests::last_trace(&conn, session_id, &story, &cast).unwrap_or_default();
            trace.push_str(&format!("Settings in play: {}\n", crate::guide_tests::settings_words(opts)));
            let about = story.iter().rev().find(|x| x.kind == "npc").map(|x| x.id.clone());
            crate::guide_tests::draft(&conn, session_id, about.as_deref(), Some(&m.id), bug, &trace)?;
        }
        self.tell(session_id, &m);
        Ok(done.truncated)
    }
}

/// The Kyma app's host for a command that shows nothing as it goes.
pub(crate) const QUIET: KymaHost<'static> = KymaHost { app: None };

#[derive(Serialize)]
pub struct NextSpeaker {
    pub id: String,
    pub name: String,
    /// target | only | named | stirred | last | first
    pub how: String,
}

/// Who would answer this line, without sending it: the UI's "… is replying".
#[tauri::command]
pub fn chat_next_speaker(
    session_id: String,
    text: String,
    speaker: Option<String>,
    who: Option<chat::WhoNext>,
    lib: tauri::State<'_, LibraryState>,
) -> Result<NextSpeaker, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let cast = chat::cast_cards(&conn, &session_id)?;
    let history = chat::messages(&conn, &session_id)?;
    let guide = crate::assistant::table_guide(&conn, &cast);
    if crate::assistant::is_aside(guide.as_deref(), speaker.as_deref(), &text) {
        let g = cast.iter().find(|c| Some(&c.id) == guide.as_ref()).ok_or("The guide left the table.")?;
        return Ok(NextSpeaker { id: g.id.clone(), name: g.name.clone(), how: "target".into() });
    }
    let cast = play::without_guide(&QUIET, &conn, &cast);
    let weights = crate::gate::speaker_weights(crate::mods::ALL, &conn, &session_id, &cast, &history);
    // The room hears what the player's character says and does, not what it thinks.
    let heard = crate::turn::heard_text(&crate::turn::parse(text.trim()));
    let p = chat::pick_next(&cast, speaker.as_deref(), &heard, &history, weights.as_deref(), who.unwrap_or_default())
        .ok_or("This session has nobody in it to reply.")?;
    Ok(NextSpeaker { id: p.card.id.clone(), name: p.card.name.clone(), how: p.how.to_string() })
}



/// Live run against a real model lane (the VM's Claude stand-in). Ignored by
/// default: `KYMA_LIVE_BASE_URL=http://127.0.0.1:8765/v1 KYMA_LIVE_DB=/tmp/live.db
/// cargo test --lib live_rolls -- --ignored --nocapture`.
/// The player's line (if any) goes into the log first, so it survives a
/// failed reply; the UI then offers Retry, which calls this with no text.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn chat_send(
    session_id: String,
    text: String,
    speaker: Option<String>,
    opts: Option<TurnOptions>,
    attempt: Option<crate::checks::Attempt>,
    app: tauri::AppHandle,
    lib: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, LlmState>,
) -> Result<Turn, String> {
    let host = KymaHost { app: Some(&app) };
    let (turn, later) = play::send_later(&host, &session_id, &text, speaker.as_deref(), &opts.unwrap_or_default(), attempt, &lib, &llm).await?;
    // Speed › reply reading: the reply is on screen; reading it for claims goes on while the
    // player reads and types, and the next turn waits for it only if it is not done.
    if let Some(l) = later {
        read_later(&app, l);
    }
    Ok(turn)
}

/// Event: a reply's put-off reading ended, so the bodies and trackers may have moved.
pub const READING_EVENT: &str = "reading-done";

/// Run a put-off reading on its own task, then tell the screen.
fn read_later(app: &tauri::AppHandle, l: play::Later) {
    use tauri::Manager;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let sid = l.session_id().to_string();
        let lib = app.state::<LibraryState>();
        let llm = app.state::<LlmState>();
        l.run(&KymaHost { app: Some(&app) }, &lib, &llm).await;
        let _ = app.emit(READING_EVENT, serde_json::json!({ "session_id": sid }));
    });
}

/// Retry the last reply: drop it and ask the same character again. If the
/// new reply fails, the old one goes back at the end of the log.
#[tauri::command]
pub async fn chat_retry(
    session_id: String,
    opts: Option<TurnOptions>,
    app: tauri::AppHandle,
    lib: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, LlmState>,
) -> Result<Turn, String> {
    play::retry(&KymaHost { app: Some(&app) }, &session_id, &opts.unwrap_or_default(), &lib, &llm).await
}

/// Continue a reply that hit the token limit: ask the same character for
/// the rest and join it onto the same message.
#[tauri::command]
pub async fn chat_continue(
    session_id: String,
    opts: Option<TurnOptions>,
    lib: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, LlmState>,
) -> Result<Turn, String> {
    play::continue_reply(&QUIET, &session_id, &opts.unwrap_or_default(), &lib, &llm).await
}

#[cfg(test)]
mod live {
    use super::*;
    use std::sync::Mutex;

    /// Bodies with a real model: the player's line read into claims, a reply's
    /// claims gated, a refused claim repaired. `KYMA_LIVE_BASE_URL=... cargo
    /// test --lib live_bodies -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn live_bodies() {
        let base = std::env::var("KYMA_LIVE_BASE_URL").expect("KYMA_LIVE_BASE_URL");
        let path = std::env::var("KYMA_LIVE_DB").unwrap_or_else(|_| ":memory:".into());
        let conn = rusqlite::Connection::open(&path).unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let card = |name: &str, desc: &str| {
            let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": name, "description": desc, "personality": "", "scenario": "A back room of the Gilded Eel tavern, after hours. A table, a wall, a rail by the stairs. {{user}} has come to collect a debt."}}).to_string();
            let parsed = crate::library::parse_card(json.clone(), "json", format!("{name}.json"), json.into_bytes(), None).unwrap();
            crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone()
        };
        let brute = card("Gorran", "A huge, sullen debt collector's enforcer gone rogue. Fights dirty, hates losing face.");
        let v = chat::create_session(&conn, &[brute.clone()], None, "Kit").unwrap();
        crate::body::track(&conn, &v.id, true).unwrap();
        for c in ["Kit: draw(rapier, hand_r)", "Kit: face(Gorran)", "Gorran: face(Kit)", "Gorran: wear(mail_shirt)", "Gorran: move(to=Kit, range=adjacent)"] {
            crate::commands::body::do_claim(&conn, &v.id, c, false).unwrap();
        }
        let lib = LibraryState { db: Mutex::new(conn) };
        let cfg = |model: &str| LlmConfig {
            api_key: String::new(),
            model: model.into(),
            max_tokens: 1200,
            context_window: None,
            provider: crate::llm::Provider::OpenaiCompatible,
            base_url: base.clone(),
            connect_timeout_secs: 10,
            request_timeout_secs: 300,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        };
        let llm = LlmState { config: Mutex::new(Some(cfg("claude-sonnet-5-5"))), utility: Mutex::new(Some(cfg("claude-haiku-5-5"))), client: reqwest::Client::new() };
        let opts = TurnOptions::default();
        let show = |label: &str| {
            let conn = lib.db.lock().unwrap();
            let ms = chat::messages(&conn, &v.id).unwrap();
            println!("===== {label}\n--- last line: {}\n", ms.last().map(|m| m.content.as_str()).unwrap_or(""));
            let view = crate::commands::body::view_of(&conn, &v.id).unwrap();
            println!("{}\n", view.block);
            for l in view.log.iter().take(8) {
                println!("  [{}] {}  <- {}", l.source, l.words, l.claim);
            }
            for w in &view.waiting {
                println!("  WAITING {} : {} ({})", w.claim, w.say, w.reason);
            }
        };
        let turn = |line: &'static str| {
            let lib = &lib;
            let llm = &llm;
            let opts = &opts;
            let sid = v.id.clone();
            async move {
                crate::llm::trace::turn(&sid.clone(), "send", async {
                    let m = {
                        let conn = lib.db.lock().unwrap();
                        chat::append(&conn, &sid, "pc", None, line).unwrap()
                    };
                    play::read_line(&QUIET, lib, llm, &sid, &m, opts).await;
                    play::reply(&QUIET, &sid, line, None, opts, lib, llm).await.unwrap();
                })
                .await
            }
        };
        show("set up");
        turn("*I step in close and seize Gorran's left wrist with my free hand, rapier point at his throat.* \"Pay up.\"").await;
        show("turn 1");
        turn("*I hook his ankle and shove; as he goes down on his back I plant my boot on his chest.* \"Stay.\"").await;
        show("turn 2");
        turn("*I lean my weight on the boot.* \"Last chance, Gorran.\"").await;
        show("turn 3");
        println!("SESSION {}", v.id);
    }

    /// The table's reach with a real model (NOTE-06a): the player's prose
    /// says what happens to someone, and Kyma, asked aside at a test table,
    /// sets bodies. `KYMA_LIVE_BASE_URL=... cargo test --lib live_table_reach -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn live_table_reach() {
        let base = std::env::var("KYMA_LIVE_BASE_URL").expect("KYMA_LIVE_BASE_URL");
        let model = std::env::var("KYMA_LIVE_CHAT_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".into());
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Gorran", "description": "A big, sullen smuggler, caught at last.", "personality": "", "scenario": "A harbour warehouse at night. A crate, a post, a rail. {{user}} is the harbour watch."}}).to_string();
        let parsed = crate::library::parse_card(json.clone(), "json", "g.json".into(), json.into_bytes(), None).unwrap();
        let gorran = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
        let guide = crate::assistant::ensure(&conn).unwrap();
        let v = chat::create_session(&conn, &[gorran, guide.clone()], None, "Kit").unwrap();
        // A test table opens on the guide's greeting (commands/guide.rs).
        chat::append(&conn, &v.id, "guide", Some(&guide), "Welcome to the test table.").unwrap();
        crate::body::track(&conn, &v.id, true).unwrap();
        crate::commands::body::do_claim(&conn, &v.id, "Kit: take(rope)", false).unwrap();
        let lib = LibraryState { db: Mutex::new(conn) };
        let cfg = LlmConfig {
            api_key: String::new(),
            model,
            max_tokens: 1200,
            context_window: None,
            provider: crate::llm::Provider::OpenaiCompatible,
            base_url: base.clone(),
            connect_timeout_secs: 10,
            request_timeout_secs: 300,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        };
        let llm = LlmState { config: Mutex::new(Some(cfg.clone())), utility: Mutex::new(Some(cfg)), client: reqwest::Client::new() };
        let opts = TurnOptions::default();
        let show = |label: &str| {
            let conn = lib.db.lock().unwrap();
            let ms = chat::messages(&conn, &v.id).unwrap();
            println!("===== {label}\n--- last line: {}\n", ms.last().map(|m| m.content.as_str()).unwrap_or(""));
            let view = crate::commands::body::view_of(&conn, &v.id).unwrap();
            println!("{}\n", view.block);
            for l in view.log.iter().take(10) {
                println!("  [{}] {}  <- {}", l.source, l.words, l.claim);
            }
        };
        // Dictated: the player says what happens to Gorran.
        play::send(&QUIET, &v.id, "*I walk Gorran to the post, sit him down against it and tie his wrists to it with my rope.* \"You'll wait for the magistrate.\"", None, &opts, None, &lib, &llm).await.unwrap();
        show("prose");
        // Aside: Kyma sets bodies for the table.
        play::send(&QUIET, &v.id, "Kyma, untie Gorran and stand him up by the rail, please.", None, &opts, None, &lib, &llm).await.unwrap();
        show("aside");
    }

    /// A first playtest of a whole fight with bodies tracked. Models from
    /// `KYMA_LIVE_CHAT_MODEL` / `KYMA_LIVE_UTILITY_MODEL` (default Haiku on
    /// both, standing in for a small local model). Prints each turn's reply,
    /// the BODIES block and the record, for a person to read for breaks.
    #[tokio::test]
    #[ignore]
    async fn live_playtest_fight() {
        let base = std::env::var("KYMA_LIVE_BASE_URL").expect("KYMA_LIVE_BASE_URL");
        let chat_model = std::env::var("KYMA_LIVE_CHAT_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".into());
        let util_model = std::env::var("KYMA_LIVE_UTILITY_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".into());
        let path = std::env::var("KYMA_LIVE_DB").unwrap_or_else(|_| ":memory:".into());
        let conn = rusqlite::Connection::open(&path).unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Sabine", "description": "A duellist-for-hire, lean and patient, who fights with a longsword in both hands and has never lost a bout she meant to win. Proud, dry, fair.", "personality": "", "scenario": "A torchlit practice yard behind a fencing hall at night: a sand floor, a weapons rack, a low wall. {{user}} has challenged {{char}} to a bout to first yield."}}).to_string();
        let parsed = crate::library::parse_card(json.clone(), "json", "Sabine.json".into(), json.into_bytes(), None).unwrap();
        let foe = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
        let v = chat::create_session(&conn, &[foe], None, "Kit").unwrap();
        crate::body::track(&conn, &v.id, true).unwrap();
        crate::commands::body::body_anchor_in(&conn, &v.id, "low wall").unwrap();
        for c in ["Kit: draw(arming_sword, hand_r)", "Kit: wear(buckler@forearm_l)", "Kit: face(Sabine)", "Sabine: draw(longsword, both)", "Sabine: face(Kit)", "Sabine: move(to=Kit, range=near)"] {
            let r = crate::commands::body::do_claim(&conn, &v.id, c, false).unwrap();
            assert!(r.refusal.is_none(), "{c}: {:?}", r.refusal);
        }
        let lib = LibraryState { db: Mutex::new(conn) };
        let cfg = |model: &str| LlmConfig {
            api_key: String::new(),
            model: model.into(),
            max_tokens: 1200,
            context_window: None,
            provider: crate::llm::Provider::OpenaiCompatible,
            base_url: base.clone(),
            connect_timeout_secs: 10,
            request_timeout_secs: 300,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        };
        let llm = LlmState { config: Mutex::new(Some(cfg(&chat_model))), utility: Mutex::new(Some(cfg(&util_model))), client: reqwest::Client::new() };
        let opts = TurnOptions::default();
        let seen = std::cell::Cell::new(0i64);
        let show = |label: &str| {
            let conn = lib.db.lock().unwrap();
            let ms = chat::messages(&conn, &v.id).unwrap();
            println!("\n===== {label}\n--- reply: {}\n", ms.last().map(|m| m.content.as_str()).unwrap_or(""));
            let view = crate::commands::body::view_of(&conn, &v.id).unwrap();
            println!("{}\n", view.block);
            let mut new: Vec<_> = view.log.iter().filter(|l| l.n > seen.get()).collect();
            new.reverse();
            for l in &new {
                println!("  [{}]{} {}  <- {}", l.source, if l.refused { " REFUSED" } else { "" }, l.words, l.claim);
            }
            if let Some(m) = view.log.iter().map(|l| l.n).max() {
                seen.set(m);
            }
            for w in &view.waiting {
                println!("  WAITING {} : {} ({})", w.claim, w.say, w.reason);
            }
        };
        let turn = |line: &'static str| {
            let lib = &lib;
            let llm = &llm;
            let opts = &opts;
            let sid = v.id.clone();
            async move {
                crate::llm::trace::turn(&sid.clone(), "send", async {
                    let m = {
                        let conn = lib.db.lock().unwrap();
                        chat::append(&conn, &sid, "pc", None, line).unwrap()
                    };
                    play::read_line(&QUIET, lib, llm, &sid, &m, opts).await;
                    if let Err(e) = play::reply(&QUIET, &sid, line, None, opts, lib, llm).await {
                        println!("  REPLY ERROR: {e}");
                    }
                })
                .await
            }
        };
        show(&format!("set up (chat {chat_model}, utility {util_model})"));
        for (i, line) in [
            "*I raise my sword into a high guard over my shoulder, buckler forward, and step in toward her.* \"Whenever you're ready.\"",
            "*I cut down hard at her head from the high guard.*",
            "*I bind against her blade, slide in close and grab her wrist with my buckler hand... no, I drop the buckler and grab her right wrist with my left hand.*",
            "*Still holding her wrist, I hook her front leg with my foot and shove her backward over it.*",
            "*As she goes down I follow and put my knee on her chest, sword point at her throat.* \"Yield?\"",
            "*I let her up, step back and lower my sword into a low guard.* \"Again?\"",
            "*I back away toward the low wall and sit on it, laying my sword across my knees.*",
            "*I look over my shoulder at the yard gate, turning my back to her.* \"Someone's coming.\"",
        ]
        .into_iter()
        .enumerate()
        {
            println!("\n>>> KIT: {line}");
            turn(line).await;
            show(&format!("turn {}", i + 1));
        }
        // A reply with no claim block, as a small local model may write it: the reader takes over.
        let (sid, sabine) = (v.id.clone(), v.cast[0].id.clone());
        let canned = "Sabine shrugs, walks over to the low wall and sits down beside Kit, laying her longsword across her knees. \"Let them come.\"";
        let m = {
            let conn = lib.db.lock().unwrap();
            chat::append(&conn, &sid, "npc", Some(&sabine), canned).unwrap()
        };
        play::read_reply(&QUIET, &lib, &llm, &sid, &m.id, &sabine, "Sabine", canned, &opts).await.unwrap();
        show("a reply with no block (reader fallback)");
        println!("SESSION {}", v.id);
    }

    #[tokio::test]
    #[ignore]
    async fn live_rolls() {
        let base = std::env::var("KYMA_LIVE_BASE_URL").expect("KYMA_LIVE_BASE_URL");
        let path = std::env::var("KYMA_LIVE_DB").unwrap_or_else(|_| ":memory:".into());
        let conn = rusqlite::Connection::open(&path).unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let card = |name: &str, desc: &str| {
            let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": name, "description": desc, "personality": "", "scenario": "{{char}} and {{user}} are crossing a glacier toward the Shrine of Hollow Bells, roped together. Night is coming."}}).to_string();
            let parsed = crate::library::parse_card(json.clone(), "json", format!("{name}.json"), json.into_bytes(), None).unwrap();
            crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone()
        };
        let wren = card("Wren", "A wiry mountain guide with an ice axe and a habit of understatement. Climbs first, talks last.");
        let tobin = card("Tobin", "A big, nervous sellsword hauling most of the gear. Brave when it counts, loud when it doesn't.");
        let v = chat::create_session(&conn, &[wren, tobin], None, "Kit").unwrap();
        let lib = LibraryState { db: Mutex::new(conn) };
        let cfg = LlmConfig {
            api_key: String::new(),
            model: std::env::var("KYMA_LIVE_MODEL").unwrap_or_else(|_| "claude-sonnet-5-5".into()),
            max_tokens: 1200,
            context_window: None,
            provider: crate::llm::Provider::OpenaiCompatible,
            base_url: base,
            connect_timeout_secs: 10,
            request_timeout_secs: 300,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        };
        let llm = LlmState { config: Mutex::new(Some(cfg)), utility: Mutex::new(None), client: reqwest::Client::new() };
        let opts = TurnOptions::default();
        let say = |line: &str, attempt: Option<crate::checks::Difficulty>| {
            let conn = lib.db.lock().unwrap();
            chat::append(&conn, &v.id, "pc", None, line).unwrap();
            if let Some(d) = attempt {
                crate::checks::roll(&conn, &crate::dice::D20, &v.id, None, "Kit", line, d).unwrap();
            }
        };
        let show = |from: usize| {
            let conn = lib.db.lock().unwrap();
            let ms = chat::messages(&conn, &v.id).unwrap();
            for m in &ms[from..] {
                println!("--- {} {}\n{}\n", m.kind, m.character_id.as_deref().map(|id| if id == v.cast[0].id { "Wren" } else { "Tobin" }).unwrap_or(""), m.content);
            }
            ms.len()
        };
        let mut seen = 0;
        say("I take a running start and leap the crevasse for the far ledge.", Some(crate::checks::Difficulty::Hard));
        play::reply(&QUIET, &v.id, "", Some(&v.cast[0].id), &opts, &lib, &llm).await.unwrap();
        seen = show(seen);
        say("Wren, the rope's no good down here. Can you climb that ice wall and anchor it at the top?", None);
        play::reply(&QUIET, &v.id, "Wren, the rope's no good down here. Can you climb that ice wall and anchor it at the top?", Some(&v.cast[0].id), &opts, &lib, &llm).await.unwrap();
        seen = show(seen);
        say("Tobin, haul me up, quick, the ledge is cracking!", None);
        play::reply(&QUIET, &v.id, "Tobin, haul me up, quick, the ledge is cracking!", Some(&v.cast[1].id), &opts, &lib, &llm).await.unwrap();
        show(seen);
        println!("SESSION {}", v.id);
    }

    #[test]
    fn a_guide_pass_the_engine_overrules_shows_on_the_guides_line() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let guide = crate::assistant::ensure(&conn).unwrap();
        let odile = crate::assistant::ensure_partner(&conn).unwrap();
        let v = chat::create_session(&conn, &[odile, guide.clone()], None, "Kit").unwrap();
        let checked = crate::guide_tests::tests(&conn).unwrap().into_iter().find(|t| !t.checks.is_empty()).unwrap();
        let lib = LibraryState { db: std::sync::Mutex::new(conn) };
        let done = llm::Completion { text: format!("That matched.\n```tests\n{} passed: she held the cup\n```", checked.id), ..Default::default() };
        play::Host::guide_reply(&QUIET, &lib, &v.id, &guide, "Kyma", "Kit", &TurnOptions::default(), &done).unwrap();
        let conn = lib.db.lock().unwrap();
        let line = chat::messages(&conn, &v.id).unwrap().into_iter().rev().find(|m| m.kind == "guide").unwrap();
        assert!(line.content.starts_with("That matched.\n\nEngine: ") && line.content.contains(&format!("{} is recorded as failed, not passed", checked.id)), "{}", line.content);
        let (result, note): (String, String) = conn.query_row("SELECT result, note FROM guide_test WHERE test_id = ?1", [&checked.id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(result, "failed");
        assert!(note.ends_with("the guide said passed: she held the cup"), "{note}");
    }

    #[test]
    fn a_line_to_kyma_is_an_aside_only_at_a_table() {
        let g = Some("guide-id");
        assert!(crate::assistant::is_aside(g, Some("guide-id"), "anything"));
        assert!(crate::assistant::is_aside(g, None, "Kyma, did that work?"));
        assert!(crate::assistant::is_aside(g, None, "  kyma what's next"));
        assert!(!crate::assistant::is_aside(g, None, "Kymani waves."));
        assert!(!crate::assistant::is_aside(g, None, "I look at the river."));
        assert!(!crate::assistant::is_aside(g, Some("odile"), "Hello"));
        assert!(!crate::assistant::is_aside(None, None, "Kyma, hi"));
    }
}

#[cfg(test)]
mod branch_tests {
    use super::*;
    use rusqlite::{params, Connection};

    fn card() -> String {
        serde_json::json!({
            "spec": "chara_card_v2", "spec_version": "2.0",
            "data": { "name": "Mara", "description": "{{char}} keeps the lighthouse.", "first_mes": "Hello, {{user}}." }
        })
        .to_string()
    }

    /// A session of five lines, a body event on each, a canon fact on the
    /// second and fourth, and two made by hand: one long ago, one just now.
    fn story() -> (Connection, String, Vec<String>) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let json = card();
        let parsed = crate::library::parse_card(json.clone(), "json", "c.json".into(), json.into_bytes(), None).unwrap();
        let ids: Vec<String> = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added.into_iter().map(|r| r.id).collect();
        let s = chat::create_session(&conn, &ids, Some(&Opener { character_id: ids[0].clone(), index: 0 }), "Kit").unwrap();
        let mut mids = vec![s.messages[0].id.clone()];
        for (kind, text) in [("pc", "Hello there."), ("npc", "Come in, then."), ("pc", "I'd rather not."), ("npc", "The door shuts.")] {
            let who = (kind == "npc").then(|| ids[0].as_str());
            mids.push(chat::append(&conn, &s.id, kind, who, text).unwrap().id);
        }
        // Lines are made in the same instant here; spread their times out so
        // "made before the line" means something.
        for (i, m) in mids.iter().enumerate() {
            conn.execute("UPDATE chat_message SET created_at = ?1 WHERE id = ?2", params![format!("2026-10-29T10:0{i}:00Z"), m]).unwrap();
            conn.execute(
                "INSERT INTO body_event (session_id, message_id, source, event, created_at) VALUES (?1, ?2, 'model', ?3, ?4)",
                params![s.id, m, format!("e{i}"), format!("2026-10-29T10:0{i}:00Z")],
            )
            .unwrap();
        }
        let fact = |id: &str, line: Option<&str>, at: &str, conflicts: Option<&str>| {
            conn.execute(
                "INSERT INTO canon_fact (id, session_id, subject, text, state, established_by, source_message_id, conflicts_with, created_at, updated_at)
                 VALUES (?1, ?2, 'Mara', ?1, 'held', 'story', ?3, ?4, ?5, ?5)",
                params![id, s.id, line, conflicts, at],
            )
            .unwrap();
        };
        fact("f-line1", Some(&mids[1]), "2026-10-29T10:01:00Z", None);
        fact("f-line3", Some(&mids[3]), "2026-10-29T10:03:00Z", Some("f-line1"));
        fact("f-hand-old", None, "2026-10-29T09:00:00Z", Some("f-line1"));
        fact("f-hand-new", None, "2026-10-29T11:00:00Z", None);
        (conn, s.id, mids)
    }

    fn count(conn: &Connection, sql: &str, id: &str) -> i64 {
        conn.query_row(sql, params![id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn branch_copies_the_lines_up_to_the_fork_and_what_was_true_then() {
        let (conn, sid, mids) = story();
        let b = branch(&conn, &sid, Some(&mids[2])).unwrap();
        let lines: Vec<&str> = b.messages.iter().map(|m| m.content.as_str()).collect();
        assert_eq!(lines, vec!["Hello, Kit.", "Hello there.", "Come in, then."]);
        assert!(b.messages.iter().all(|m| !mids.contains(&m.id)), "a branch gets its own line ids");
        assert_eq!(b.title, "Mara · branch");
        let from = b.branched_from.clone().unwrap();
        assert_eq!((from.id.as_str(), from.line, from.exists), (sid.as_str(), 3, true));
        // Body: the events of the three copied lines, tied to the new lines.
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM body_event WHERE session_id = ?1", &b.id), 3);
        assert_eq!(
            count(&conn, "SELECT COUNT(*) FROM body_event e JOIN chat_message m ON m.id = e.message_id WHERE e.session_id = ?1 AND m.session_id = ?1", &b.id),
            3
        );
        // Canon: line 1's fact and the old hand-written one; their links point inside the branch.
        let mut st = conn.prepare("SELECT text, source_message_id, conflicts_with FROM canon_fact WHERE session_id = ?1 ORDER BY text").unwrap();
        let facts: Vec<(String, Option<String>, Option<String>)> = st.query_map(params![b.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect();
        assert_eq!(facts.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), vec!["f-hand-old", "f-line1"]);
        let line1 = conn.query_row("SELECT id FROM canon_fact WHERE session_id = ?1 AND text = 'f-line1'", params![b.id], |r| r.get::<_, String>(0)).unwrap();
        assert_eq!(facts[0].2.as_deref(), Some(line1.as_str()));
        assert_eq!(facts[1].1.as_deref(), Some(b.messages[1].id.as_str()));
        // The parent is untouched.
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM chat_message WHERE session_id = ?1", &sid), 5);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM body_event WHERE session_id = ?1", &sid), 5);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM canon_fact WHERE session_id = ?1", &sid), 4);
        let parent = chat::list_sessions(&conn).unwrap().into_iter().find(|s| s.id == sid).unwrap();
        assert_eq!(parent.branches, 1);
    }

    #[test]
    fn a_second_branch_is_numbered_and_the_last_line_is_the_default() {
        let (conn, sid, _) = story();
        branch(&conn, &sid, None).unwrap();
        let b = branch(&conn, &sid, None).unwrap();
        assert_eq!(b.title, "Mara · branch 2");
        assert_eq!(b.messages.len(), 5);
        assert_eq!(b.branched_from.unwrap().line, 5);
    }

    #[test]
    fn a_branch_outlives_its_parent_and_says_so() {
        let (conn, sid, mids) = story();
        let b = branch(&conn, &sid, Some(&mids[3])).unwrap();
        chat::delete_session(&conn, MODS, &sid).unwrap();
        let view = chat::get_session(&conn, &b.id).unwrap();
        assert_eq!(view.messages.len(), 4);
        let from = view.branched_from.unwrap();
        assert_eq!((from.title.as_str(), from.exists), ("Mara", false));
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM body_event WHERE session_id = ?1", &b.id), 4);
    }

    #[test]
    fn a_failed_branch_leaves_nothing_behind_and_trash_is_refused() {
        let (conn, sid, mids) = story();
        conn.execute_batch("CREATE TEMP TRIGGER boom BEFORE INSERT ON body_event BEGIN SELECT RAISE(ABORT, 'boom'); END;").unwrap();
        assert!(branch(&conn, &sid, Some(&mids[2])).is_err());
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM chat_session", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM chat_message", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
        conn.execute_batch("DROP TRIGGER boom;").unwrap();
        // And with the trigger gone it works, so the temp map was cleaned up.
        assert!(branch(&conn, &sid, Some(&mids[2])).is_ok());
        chat::trash_sessions(&conn, std::slice::from_ref(&sid), true).unwrap();
        assert!(branch(&conn, &sid, None).unwrap_err().contains("Trash"));
    }
}
