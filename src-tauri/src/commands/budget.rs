//! The budget view's command (slice 6): the Tester tools read the model-call log (D-183) for
//! what each turn cost the player's wait.

use crate::budget::{self, Budget};

/// The newest turns, from the call log the app keeps (`KYMA_CALL_LOG`, `logs/model-calls.jsonl` in
/// the data folder), for one session or all. Only the end of a large log is read.
#[tauri::command]
pub fn budget_get(session_id: Option<String>, last: Option<usize>) -> Result<Budget, String> {
    let Some(path) = std::env::var("KYMA_CALL_LOG").ok().filter(|p| !p.trim().is_empty() && p.trim() != "0") else {
        return Err("The model-call log is off (KYMA_CALL_LOG=0).".into());
    };
    let text = match std::fs::read(&path) {
        Ok(b) => {
            // The last 4 MB is plenty for the newest turns; a cut first line is skipped by the reader.
            let from = b.len().saturating_sub(4 << 20);
            String::from_utf8_lossy(&b[from..]).into_owned()
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("Can't read the model-call log: {e}")),
    };
    Ok(budget::from_log(&text, session_id.as_deref().filter(|s| !s.is_empty()), last.unwrap_or(20)))
}
