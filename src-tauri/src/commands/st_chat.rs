//! Tauri commands for importing a SillyTavern chat. Logic lives in
//! `crate::st_chat`; these read the file and lock the library.

use std::path::Path;

use std::collections::HashSet;
use std::sync::Mutex;

use tauri::Emitter;

use crate::canon::Control;
use crate::library::LibraryState;
use crate::llm::LlmState;
use crate::st_chat::{self, Imported, Preview, ScanStatus, SpeakerMap};

/// Tells the screen how far reading an imported chat for canon has come.
pub const SCAN_EVENT: &str = "st-chat-scan";

/// Imported lines read per model call.
const SCAN_STRETCH: usize = 30;

/// Sessions being read: one read at a time per session.
static SCANNING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

/// Read a `.jsonl` chat and say what it will become. Touches nothing.
#[tauri::command]
pub fn st_chat_preview(path: String, lib: tauri::State<'_, LibraryState>) -> Result<Preview, String> {
    let bytes = st_chat::read_file(Path::new(path.trim()))?;
    let chat = st_chat::parse(&bytes)?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    st_chat::preview(&conn, &file_name(&path), &chat)
}

/// Make the session. `sha256` is the preview's: a file that changed since
/// is refused, so what was previewed is what lands.
#[tauri::command]
pub fn st_chat_import(
    path: String,
    sha256: String,
    speakers: Vec<SpeakerMap>,
    play_as: Option<String>,
    user_name: Option<String>,
    lib: tauri::State<'_, LibraryState>,
) -> Result<Imported, String> {
    let bytes = st_chat::read_file(Path::new(path.trim()))?;
    let chat = st_chat::parse(&bytes)?;
    if chat.sha256 != sha256 {
        return Err("The chat file changed since its preview. Preview it again.".into());
    }
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let out = st_chat::import(&conn, &file_name(&path), &bytes, &chat, &speakers, play_as.as_deref(), user_name.as_deref().unwrap_or(""))?;
    log::info!("[st_chat_import] {} -> {} ({} landed, {} parked)", file_name(&path), out.session_id, out.landed, out.parked);
    Ok(out)
}

/// How far reading this session for canon has come; `None` when it wasn't
/// imported from SillyTavern.
#[tauri::command]
pub fn st_chat_scan_status(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Option<ScanStatus>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    st_chat::scan_status(&conn, &session_id)
}

/// Read an imported chat for canon, a stretch at a time, from where the last
/// read stopped. Facts land as suggested (Strict) in the session's canon, each
/// tied to the line that established it, for the player to accept or deny.
/// A failed call stops the read; the next one picks up there.
#[tauri::command]
pub async fn st_chat_scan_canon(
    session_id: String,
    app: tauri::AppHandle,
    lib: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, LlmState>,
) -> Result<ScanStatus, String> {
    if !SCANNING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).insert(session_id.clone()) {
        return Err("Kyma is already reading this chat.".into());
    }
    let r = scan(&session_id, &app, &lib, &llm).await;
    if let Some(s) = SCANNING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        s.remove(&session_id);
    }
    r
}

async fn scan(session_id: &str, app: &tauri::AppHandle, lib: &LibraryState, llm: &LlmState) -> Result<ScanStatus, String> {
    let opts = crate::play::TurnOptions::default();
    loop {
        let (status, stop_at) = {
            let conn = lib.db.lock().map_err(|e| e.to_string())?;
            let status = st_chat::scan_status(&conn, session_id)?.ok_or("This session wasn't imported from SillyTavern.")?;
            (status, st_chat::last_imported_seq(&conn, session_id)?)
        };
        if status.canon_seq >= stop_at {
            return Ok(status);
        }
        let max_new = SCAN_STRETCH.min(status.total - status.read).max(1);
        match crate::commands::canon::read_lines(lib, llm, session_id, Control::Strict, status.canon_seq, 1, max_new, &opts).await? {
            Some((n, seq)) => {
                let conn = lib.db.lock().map_err(|e| e.to_string())?;
                st_chat::set_canon_seq(&conn, session_id, seq.min(stop_at))?;
                let now = st_chat::scan_status(&conn, session_id)?;
                log::info!("[st_chat_scan] {session_id}: {n} fact(s), read to seq {seq}");
                let _ = app.emit(SCAN_EVENT, serde_json::json!({ "session_id": session_id, "status": now }));
                let _ = app.emit(crate::commands::canon::EVENT, serde_json::json!({ "session_id": session_id, "error": null }));
            }
            None => return Ok(status),
        }
    }
}
