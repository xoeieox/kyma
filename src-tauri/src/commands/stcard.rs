use std::fs;

use crate::db::{self, DbState};
use crate::stcard::{self, StImportOutcome};
use log::info;

/// Helper: read the current campaign_id under lock, or error if no campaign
/// is open (same idiom as commands/character.rs).
fn current_campaign_id(db_state: &tauri::State<'_, DbState>) -> Result<String, String> {
    db_state
        .campaign_id
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .ok_or_else(|| "No campaign is open".to_string())
}

/// Import one SillyTavern character card (V2 JSON export; the V3 spec
/// string is tolerated) from a file path into the open world + campaign.
/// Data-plane only: no LLM calls, no chat-behavior change, and ST itself
/// stays read-only (Erah ruling). Idempotent — `db::upsert_st_character`
/// documents the created / updated / skipped-unchanged / skipped-protected
/// contract for a re-import of the same name + character_version.
#[tauri::command]
pub fn import_st_card(
    path: String,
    db_state: tauri::State<'_, DbState>,
) -> Result<StImportOutcome, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("Card file path is required".to_string());
    }
    use std::io::Read as _;
    // Reviewer A round-4 N3 size cap, hardened for round-5 F2: the cap now
    // guards the READER itself (open + take(cap+1)), so a file that mutates
    // between stat and read can never exceed the cap in memory. The stat
    // check stays as the cheap early-out; the error text is unchanged.
    const MAX_ST_CARD_BYTES: u64 = 10 * 1024 * 1024;
    let file = fs::File::open(path).map_err(|e| format!("Cannot read card file {path}: {e}"))?;
    let size = file
        .metadata()
        .map_err(|e| format!("Cannot stat card file {path}: {e}"))?
        .len();
    let over_cap = |size: u64| {
        format!(
            "Card file {path} is {size} bytes — exceeds the {} MiB import cap",
            MAX_ST_CARD_BYTES / (1024 * 1024)
        )
    };
    if size > MAX_ST_CARD_BYTES {
        return Err(over_cap(size));
    }
    let mut buf = Vec::new();
    file.take(MAX_ST_CARD_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Cannot read card file {path}: {e}"))?;
    if buf.len() as u64 > MAX_ST_CARD_BYTES {
        return Err(over_cap(buf.len() as u64));
    }
    let text = String::from_utf8(buf)
        .map_err(|_| format!("Card file {path} is not valid UTF-8 — import requires JSON text"))?;
    let card = stcard::parse_st_card_json(&text)?;
    let mapping = stcard::map_st_card(&card);
    let campaign_id = current_campaign_id(&db_state)?;
    let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
    let conn = world_db.as_ref().ok_or("No world is open")?;
    let now = chrono::Utc::now().to_rfc3339();
    let card_id = uuid::Uuid::new_v4().to_string();
    let character_id = uuid::Uuid::new_v4().to_string();
    let (world_card, pc) =
        stcard::build_rows(&card, &mapping, &campaign_id, &card_id, &character_id, &now);
    let out = db::upsert_st_character(conn, &world_card, &pc)?;
    apply_card_extras(conn, &card, &mapping, &out.card_id)?;
    info!(
        "[import_st_card] {} v{} -> {} ({})",
        out.name, out.character_version, out.outcome, out.source_sha256
    );
    Ok(out)
}

/// r7 SS3/SS4 converter mapping applied on every card-import write path
/// (single and bulk). AI-free; reuses the lorebook module's primitives:
///   * ST `system_prompt` -> the EDITABLE persona_instructions card field
///     (user-visible card field; the default-off st_prompt_import quarantine
///     block in metadata_json is a SEPARATE copy and stays untouched).
///   * ST `character_book` -> card_world_info blob + normalized
///     card_lore_entries rows (upsert, never delete).
fn apply_card_extras(
    conn: &rusqlite::Connection,
    card: &stcard::StCard,
    mapping: &stcard::StCardMapping,
    card_id: &str,
) -> Result<(), String> {
    if !mapping.persona_instructions.trim().is_empty() {
        crate::lorebook::set_card_persona_instructions(
            conn,
            card_id,
            Some(&mapping.persona_instructions),
        )?;
    }
    if let Some(book) = card.data.character_book.as_ref() {
        crate::lorebook::confirm_card_book(conn, card_id, book)?;
    }
    Ok(())
}

/// Bulk card path (r7 SS3): folder/file drop -> parse-everything -> preview
/// -> confirm -> bulk insert, reusing the single-card pipeline
/// (parse_st_card_json / map_st_card / build_rows / upsert_st_character /
/// apply_card_extras). AI-free on every path. PNG-embedded cards ride the
/// lorebook module's tEXt `chara` extractor.
#[derive(Debug, Clone, serde::Serialize)]
pub struct StCardPreview {
    pub path: String,
    pub name: Option<String>,
    pub character_version: Option<String>,
    pub source_sha256: Option<String>,
    /// Honest per-file error; Some = excluded from confirm.
    pub error: Option<String>,
}

fn read_card_text(path: &str) -> Result<String, String> {
    let bytes = crate::lorebook::read_capped(path)?;
    if crate::lorebook::looks_like_png(&bytes) {
        return crate::lorebook::png_card_json(&bytes);
    }
    String::from_utf8(bytes)
        .map_err(|_| format!("Card file {path} is not valid UTF-8 - import requires JSON text or an embedded PNG"))
}

fn preview_one(path: &str) -> StCardPreview {
    match read_card_text(path).and_then(|t| stcard::parse_st_card_json(&t)) {
        Ok(card) => StCardPreview {
            path: path.to_string(),
            name: Some(card.data.name.clone()),
            character_version: Some(card.data.character_version.clone()),
            source_sha256: Some(card.source_sha256.clone()),
            error: None,
        },
        Err(e) => StCardPreview {
            path: path.to_string(),
            name: None,
            character_version: None,
            source_sha256: None,
            error: Some(e),
        },
    }
}

/// Parse everything under the given files/folders (.json/.png), return the
/// preview table in deterministic order. Touches no database.
#[tauri::command]
pub fn import_st_cards_preview(paths: Vec<String>) -> Result<Vec<StCardPreview>, String> {
    let mut out = Vec::new();
    for p in &paths {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        let meta = fs::metadata(p).map_err(|e| format!("Cannot read {p}: {e}"))?;
        if meta.is_dir() {
            let mut entries: Vec<String> = fs::read_dir(p)
                .map_err(|e| format!("Cannot read folder {p}: {e}"))?
                .flatten()
                .map(|e| e.path().to_string_lossy().to_string())
                .filter(|p| {
                    let l = p.to_lowercase();
                    l.ends_with(".json") || l.ends_with(".png")
                })
                .collect();
            entries.sort();
            for e in entries {
                out.push(preview_one(&e));
            }
        } else {
            out.push(preview_one(p));
        }
    }
    Ok(out)
}

/// Confirm the previewed files: re-parses each source and bulk-inserts via
/// the existing single-card pipeline. Per-file idempotent upserts (same
/// contract as import_st_card); an invalid file fails the batch honestly
/// rather than half-landing (preview first, then confirm the clean list).
#[tauri::command]
pub fn import_st_cards_confirm(
    paths: Vec<String>,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<StImportOutcome>, String> {
    let campaign_id = current_campaign_id(&db_state)?;
    let mut out = Vec::new();
    for path in &paths {
        let path = path.trim();
        if path.is_empty() {
            continue;
        }
        let text = read_card_text(path)?;
        let card = stcard::parse_st_card_json(&text)?;
        let mapping = stcard::map_st_card(&card);
        let world_db = db_state.world_db.lock().map_err(|e| e.to_string())?;
        let conn = world_db.as_ref().ok_or("No world is open")?;
        let now = chrono::Utc::now().to_rfc3339();
        let card_id = uuid::Uuid::new_v4().to_string();
        let character_id = uuid::Uuid::new_v4().to_string();
        let (world_card, pc) =
            stcard::build_rows(&card, &mapping, &campaign_id, &card_id, &character_id, &now);
        let outcome = db::upsert_st_character(conn, &world_card, &pc)?;
        apply_card_extras(conn, &card, &mapping, &outcome.card_id)?;
        info!(
            "[import_st_cards_confirm] {} v{} -> {} ({})",
            outcome.name, outcome.character_version, outcome.outcome, outcome.source_sha256
        );
        out.push(outcome);
    }
    Ok(out)
}
