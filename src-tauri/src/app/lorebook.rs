//! AI-free world-info/lorebook importer (Kyma Sandbox v0, r7 §3).
//!
//! Data plane only: parse -> preview -> confirm on every path; zero LLM
//! calls. Sources: ST chara_card_v2/v3 JSON (parsed through the existing
//! crate::stcard pipeline), PNG-embedded cards (tEXt `chara` keyword with
//! the base64 JSON envelope), and standalone ST world-info export
//! (`{"worldinfo": [...]}`, the lorebook shape).
//!
//! Confirm writes the ratified storage shape (db.rs migration v2):
//!   * world_cards.card_world_info - the character_book / worldinfo blob,
//!     JSON verbatim (lossless; mirrors the metadata_json no-silent-drops
//!     posture).
//!   * card_lore_entries - normalized, queryable rows, upserted on
//!     (card_id, entry_key): re-import refreshes, never duplicates, never
//!     deletes (no-deletion red line).
//!   * world_cards.persona_instructions - the EDITABLE card field from the
//!     converter mapping (ST system_prompt -> card persona instructions).
//!     This is the user-visible copy shown on the card; the quarantine of
//!     metadata_json.st_prompt_import (default-off, r7 §6 posture of the
//!     card module) is untouched and this column is never auto-injected.
//!
//! Session start (r7 §2): enabled lore rides as plain world_info entries
//! after the opener - deterministic plain-text lines, CPU-side. The thin GM
//! never narrates environment (r7 §4): world-info arrives as system lines.

use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use crate::db;
use crate::models::SessionEntry;
use crate::stcard;

// --- PNG tEXt `chara` extraction (AI-free; no image crate) ---

const PNG_SIG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Extract the embedded ST card JSON from a PNG's `chara` tEXt chunk
/// (SillyTavern card-in-PNG convention). CRC bytes are skipped, not
/// re-verified (the image pipeline checks them at render time; this parser
/// only needs the payload and is honest about that simplification).
/// zTXt/iTXt-compressed `chara` chunks are a declared follow-up - this is
/// the same honest boundary the JSON-first card module shipped with.
pub fn png_card_json(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() < PNG_SIG.len() || &bytes[..PNG_SIG.len()] != PNG_SIG {
        return Err("Not a PNG file".into());
    }
    let mut i = PNG_SIG.len();
    while i + 8 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]) as usize;
        let ctype = &bytes[i + 4..i + 8];
        let data_end = match i.checked_add(8).and_then(|x| x.checked_add(len)) {
            Some(e) if e + 4 <= bytes.len() => e,
            _ => return Err("Truncated PNG chunk".into()),
        };
        if ctype == b"tEXt" {
            let data = &bytes[i + 8..data_end];
            if let Some(nul) = data.iter().position(|b| *b == 0) {
                if &data[..nul] == b"chara" {
                    let decoded = b64_decode(&data[nul + 1..])?;
                    return String::from_utf8(decoded)
                        .map_err(|_| "PNG chara chunk is not valid UTF-8 JSON".into());
                }
            }
        }
        i = data_end + 4; // skip CRC
    }
    Err("PNG carries no `chara` tEXt chunk - not an embedded ST card".into())
}

/// Minimal std base64 decoder (alphabet + padding); ST PNG envelopes are
/// standard-alphabet base64. Rejects on invalid bytes rather than guessing.
fn b64_decode(input: &[u8]) -> Result<Vec<u8>, String> {
    fn val(b: u8) -> Result<u32, String> {
        match b {
            b'A'..=b'Z' => Ok((b - b'A') as u32),
            b'a'..=b'z' => Ok((b - b'a') as u32 + 26),
            b'0'..=b'9' => Ok((b - b'0') as u32 + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("Invalid base64 byte {:?}", b as char)),
        }
    }
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    let mut out = Vec::new();
    for &b in input {
        if b == b'=' || b == b'\n' || b == b'\r' {
            continue;
        }
        acc = (acc << 6) | val(b)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

// --- Normalized lore rows (pure; preview shares with confirm) ---

/// One normalized world-info entry as it will be stored in
/// `card_lore_entries` (r7 §3 preview table row).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LorePreviewRow {
    pub entry_key: String,
    pub content: String,
    pub position: String,
    pub insertion_order: i64,
    pub enabled: bool,
    pub group: String,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

/// Normalize ST character_book entries (V2/V3 card shape).
pub fn lore_rows_from_book(book: &Value) -> Vec<LorePreviewRow> {
    let group = s(book, "name");
    let Some(entries) = book.get("entries").and_then(|e| e.as_array()) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|e| {
            let content = s(e, "content");
            if content.trim().is_empty() {
                return None;
            }
            let keys: Vec<String> = e
                .get("keys")
                .and_then(|k| k.as_array())
                .map(|a| a.iter().filter_map(|k| k.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let entry_key = {
                let name = s(e, "name");
                if !name.trim().is_empty() {
                    name
                } else if !keys.is_empty() {
                    keys.join(",")
                } else {
                    format!("entry-{}", e.get("id").and_then(|i| i.as_i64()).unwrap_or(0))
                }
            };
            Some(LorePreviewRow {
                entry_key,
                content,
                position: {
                    let p = s(e, "position");
                    if p.is_empty() { "before_char".into() } else { p }
                },
                insertion_order: e.get("insertion_order").and_then(|v| v.as_i64()).unwrap_or(0),
                enabled: e.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
                group: group.clone(),
            })
        })
        .collect()
}

/// Normalize standalone ST world-info export entries
/// (`{"worldinfo": [{key, comment, content, constant, insertion_order, ...}]}`).
pub fn lore_rows_from_worldinfo(world: &Value) -> Vec<LorePreviewRow> {
    let group = s(world, "name");
    let Some(entries) = world.get("worldinfo").and_then(|e| e.as_array()) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|e| {
            let content = s(e, "content");
            if content.trim().is_empty() {
                return None;
            }
            let key = s(e, "key");
            let comment = s(e, "comment");
            let entry_key = if !key.trim().is_empty() {
                key
            } else if !comment.trim().is_empty() {
                comment
            } else {
                format!("entry-{}", e.get("uid").and_then(|i| i.as_i64()).unwrap_or(0))
            };
            Some(LorePreviewRow {
                entry_key,
                content,
                position: {
                    let p = s(e, "position");
                    if p.is_empty() { "before_char".into() } else { p }
                },
                insertion_order: e.get("insertion_order").and_then(|v| v.as_i64()).unwrap_or(0),
                enabled: e.get("disable").and_then(|v| v.as_i64()).map(|d| d == 0).unwrap_or(true),
                group: group.clone(),
            })
        })
        .collect()
}

// --- Confirm-side writes (idempotent upserts; no deletes) ---

fn upsert_entry(conn: &Connection, card_id: &str, row: &LorePreviewRow) -> Result<(), String> {
    conn.execute(
        "INSERT INTO card_lore_entries \
         (id, card_id, entry_key, content, position, insertion_order, enabled, source, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'st_book', datetime('now')) \
         ON CONFLICT(card_id, entry_key) DO UPDATE SET \
           content = excluded.content, position = excluded.position, \
           insertion_order = excluded.insertion_order, enabled = excluded.enabled",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(),
            card_id,
            row.entry_key,
            row.content,
            row.position,
            row.insertion_order,
            row.enabled as i32
        ],
    )
    .map_err(|e| format!("card_lore_entries upsert failed: {e}"))?;
    Ok(())
}

fn store_blob(conn: &Connection, card_id: &str, blob: &Value) -> Result<(), String> {
    conn.execute(
        "UPDATE world_cards SET card_world_info = ?1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![blob.to_string(), card_id],
    )
    .map_err(|e| format!("card_world_info store failed: {e}"))?;
    Ok(())
}

/// Confirm a parsed card's `data.character_book` onto the card (r7 §3).
/// Returns the number of normalized entries written. Idempotent: re-import
/// refreshes the same (card_id, entry_key) rows.
pub fn confirm_card_book(conn: &Connection, card_id: &str, book: &Value) -> Result<usize, String> {
    let rows = lore_rows_from_book(book);
    store_blob(conn, card_id, book)?;
    for r in &rows {
        upsert_entry(conn, card_id, r)?;
    }
    Ok(rows.len())
}

/// Confirm a standalone world-info export onto the card (r7 §3).
pub fn confirm_worldinfo(conn: &Connection, card_id: &str, world: &Value) -> Result<usize, String> {
    let rows = lore_rows_from_worldinfo(world);
    store_blob(conn, card_id, world)?;
    for r in &rows {
        upsert_entry(conn, card_id, r)?;
    }
    Ok(rows.len())
}

/// Seed lore storage for a playground copy card from its copied metadata
/// (r7 §2): the copy is byte-identical in metadata, so the copy's card rows
/// must carry the same world-info blob + entries the source card had
/// (re-derived, never cross-world-read). Also seeds the editable persona
/// field from the quarantined system_prompt copy (converter mapping - the
/// user-visible card field, distinct from the default-off quarantine).
pub fn seed_copy_lore_from_metadata(
    conn: &Connection,
    card_id: &str,
    metadata_json: Option<&str>,
) -> Result<(), String> {
    let Some(meta) = metadata_json else { return Ok(()) };
    let Ok(v) = serde_json::from_str::<Value>(meta) else { return Ok(()) };
    if let Some(book) = v.get("character_book") {
        if !book.is_null() {
            confirm_card_book(conn, card_id, book)?;
        }
    }
    if let Some(sp) = v
        .get("st_prompt_import")
        .and_then(|q| q.get("system_prompt"))
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())
    {
        set_card_persona_instructions(conn, card_id, Some(sp))?;
    }
    Ok(())
}

/// The enabled lore lines for a card, in deterministic session order
/// (r7 §2): insertion_order ASC, then entry_key, then id.
pub fn enabled_lore_lines(conn: &Connection, card_id: &str) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT entry_key, content FROM card_lore_entries \
             WHERE card_id = ?1 AND enabled = 1 \
             ORDER BY insertion_order ASC, entry_key ASC, id ASC",
        )
        .map_err(|e| format!("lore lines prepare failed: {e}"))?;
    let rows = stmt
        .query_map([card_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| format!("lore lines query failed: {e}"))?;
    Ok(rows
        .map(|r| r.map(|(k, c)| format!("{k}: {c}")))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("lore lines row failed: {e}"))?)
}

/// Insert the card's enabled lore as plain world_info session entries after
/// the opener (r7 §2). CPU-side data plane: deterministic, zero LLM calls.
/// Returns the number of lines inserted (0 = card carries no lore).
pub fn insert_session_lore(
    conn: &Connection,
    session_id: &str,
    card_id: &str,
) -> Result<usize, String> {
    let lines = enabled_lore_lines(conn, card_id)?;
    let last: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(sort_order), -1) FROM session_entries WHERE session_id = ?1",
            [session_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("lore sort_order read failed: {e}"))?;
    let mut inserted = 0usize;
    for (i, content) in lines.into_iter().enumerate() {
        let entry = SessionEntry {
            id: uuid::Uuid::new_v4().to_string(),
            session_id: session_id.to_string(),
            content,
            // The session_entries tag CHECK is a ratified vocabulary - lore
            // rides under 'custom' with a world_info custom_tag (same
            // pattern as the st_greeting opener and the gm_reply entry).
            tag: "custom".to_string(),
            custom_tag: Some("world_info".to_string()),
            sort_order: (last + 1 + i as i64) as i32,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        db::insert_session_entry(conn, &entry)?;
        inserted += 1;
    }
    Ok(inserted)
}

// --- persona_instructions: the editable card field (r7 §4 mapping) ---

pub fn set_card_persona_instructions(
    conn: &Connection,
    card_id: &str,
    instructions: Option<&str>,
) -> Result<(), String> {
    conn.execute(
        "UPDATE world_cards SET persona_instructions = ?1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![instructions, card_id],
    )
    .map_err(|e| format!("persona_instructions update failed: {e}"))?;
    Ok(())
}

pub fn get_card_persona_instructions(
    conn: &Connection,
    card_id: &str,
) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT persona_instructions FROM world_cards WHERE id = ?1",
        [card_id],
        |r| r.get::<_, Option<String>>(0),
    )
    .map_err(|e| format!("persona_instructions read failed: {e}"))
}

// --- parse -> preview -> confirm source handling ---

/// The AI-free import preview for one card/world-info file: PNG (tEXt
/// `chara`), ST chara_card_v2/v3 JSON, or standalone world-info export.
/// Touches no database - preview persists nothing (r7 §3 confirm gate).
#[derive(Debug, Clone, Serialize)]
pub struct WorldbookPreview {
    pub path: String,
    pub source_kind: String, // "card-png" | "card-json" | "worldinfo-json"
    pub source_format: Option<String>,
    pub source_sha256: Option<String>,
    pub persona_instructions: Option<String>,
    pub greeting_options: usize,
    pub entries: Vec<LorePreviewRow>,
    /// Honest per-file error; Some = excluded from confirm.
    pub error: Option<String>,
}

pub fn read_capped(path: &str) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    const MAX_LORE_BYTES: u64 = 10 * 1024 * 1024;
    let mut file = std::fs::File::open(path).map_err(|e| format!("Cannot read {path}: {e}"))?;
    let mut buf = Vec::new();
    file.take(MAX_LORE_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Cannot read {path}: {e}"))?;
    if buf.len() as u64 > MAX_LORE_BYTES {
        return Err(format!("{path} exceeds the 10 MiB import cap"));
    }
    Ok(buf)
}

/// Pure preview core (tests never need Tauri state).
pub fn preview_bytes(path: String, bytes: &[u8]) -> WorldbookPreview {
    let fail = |e: String| WorldbookPreview {
        path: path.clone(),
        source_kind: "unknown".into(),
        source_format: None,
        source_sha256: None,
        persona_instructions: None,
        greeting_options: 0,
        entries: Vec::new(),
        error: Some(e),
    };
    let is_png = bytes.len() >= PNG_SIG.len() && &bytes[..PNG_SIG.len()] == PNG_SIG;
    let json_text = if is_png {
        match png_card_json(bytes) {
            Ok(t) => t,
            Err(e) => return fail(e),
        }
    } else {
        match std::str::from_utf8(bytes) {
            Ok(t) => t.to_string(),
            Err(_) => return fail(format!("{path} is neither PNG nor UTF-8 JSON")),
        }
    };
    let value: Value = match serde_json::from_str(&json_text) {
        Ok(v) => v,
        Err(e) => return fail(format!("{path} JSON invalid: {e}")),
    };
    // Card? (chara_card_v2/v3 envelope via the stcard pipeline)
    let spec = value.get("spec").and_then(|s| s.as_str()).unwrap_or("");
    if spec == "chara_card_v2" || spec == "chara_card_v3" {
        let card = match stcard::parse_st_card_json(&json_text) {
            Ok(c) => c,
            Err(e) => return fail(e),
        };
        let mapping = stcard::map_st_card(&card);
        let book = value.get("data").and_then(|d| d.get("character_book"));
        let entries = book.map(lore_rows_from_book).unwrap_or_default();
        return WorldbookPreview {
            path,
            source_kind: if is_png { "card-png".into() } else { "card-json".into() },
            source_format: Some(card.spec.clone()),
            source_sha256: Some(card.source_sha256.clone()),
            persona_instructions: Some(mapping.persona_instructions.clone()),
            greeting_options: stcard::st_import_greeting_options(&mapping.metadata_json).len(),
            entries,
            error: None,
        };
    }
    // Standalone world-info export?
    if value.get("worldinfo").is_some() {
        let entries = lore_rows_from_worldinfo(&value);
        if entries.is_empty() {
            return fail(format!("{path} carries worldinfo but no usable entries"));
        }
        return WorldbookPreview {
            path,
            source_kind: "worldinfo-json".into(),
            source_format: Some("worldinfo_export".into()),
            source_sha256: None,
            persona_instructions: None,
            greeting_options: 0,
            entries,
            error: None,
        };
    }
    fail(format!("{path} is neither an ST card (chara_card_v2/v3) nor a world-info export"))
}

/// The card's normalized entries (preview shape), session order.
pub fn list_entries(conn: &Connection, card_id: &str) -> Result<Vec<LorePreviewRow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT entry_key, content, position, insertion_order, enabled, COALESCE(group_name, '') \
             FROM card_lore_entries WHERE card_id = ?1 \
             ORDER BY insertion_order ASC, entry_key ASC, id ASC",
        )
        .map_err(|e| format!("list_entries prepare failed: {e}"))?;
    let rows = stmt
        .query_map([card_id], |r| {
            Ok(LorePreviewRow {
                entry_key: r.get(0)?,
                content: r.get(1)?,
                position: r.get(2)?,
                insertion_order: r.get(3)?,
                enabled: r.get::<_, i32>(4)? != 0,
                group: r.get(5)?,
            })
        })
        .map_err(|e| format!("list_entries query failed: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| format!("list_entries row failed: {e}"))
}

/// Confirm a file (PNG card, ST card JSON, or world-info export) onto an
/// existing card. Re-parses at confirm time (the preview is informational;
/// the confirm gate is the write gate). Returns entries written.
pub fn confirm_file(conn: &Connection, path: &str, card_id: &str) -> Result<usize, String> {
    let bytes = read_capped(path)?;
    let is_png = bytes.len() >= PNG_SIG.len() && &bytes[..PNG_SIG.len()] == PNG_SIG;
    let json_text = if is_png {
        png_card_json(&bytes)?
    } else {
        std::str::from_utf8(&bytes)
            .map_err(|_| format!("{path} is neither PNG nor UTF-8 JSON"))?
            .to_string()
    };
    let value: Value =
        serde_json::from_str(&json_text).map_err(|e| format!("{path} JSON invalid: {e}"))?;
    let spec = value.get("spec").and_then(|s| s.as_str()).unwrap_or("");
    if spec == "chara_card_v2" || spec == "chara_card_v3" {
        stcard::parse_st_card_json(&json_text)?; // honest reject via the card pipeline
        match value.get("data").and_then(|d| d.get("character_book")) {
            Some(book) if !book.is_null() => confirm_card_book(conn, card_id, book),
            _ => Err(format!("{path} card carries no character_book to import")),
        }
    } else if value.get("worldinfo").is_some() {
        confirm_worldinfo(conn, card_id, &value)
    } else {
        Err(format!("{path} is neither an ST card (chara_card_v2/v3) nor a world-info export"))
    }
}

/// True when `bytes` opens with the 8-byte PNG signature (shared sniff for
/// the bulk card path, which routes PNG sources through png_card_json).
pub fn looks_like_png(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && &bytes[..8] == PNG_SIG
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::stcard::fixture_card_json;
    use serde_json::json;

    fn base(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("kyma-lore-{}-{}", tag, uuid::Uuid::new_v4()))
    }

    fn open_world(tag: &str) -> (std::path::PathBuf, Connection) {
        let b = base(tag);
        std::fs::create_dir_all(&b).unwrap();
        let worlds = b.join("worlds");
        std::fs::create_dir_all(&worlds).unwrap();
        db::init_world_db(&worlds, "w1").unwrap();
        let conn = db::open_world_db(&worlds, "w1").unwrap().unwrap();
        (worlds, conn)
    }

    fn put_card(conn: &Connection, id: &str) {
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO world_cards (id, card_type, title, content, source, status, created_at, updated_at) \
             VALUES (?1, 'character', 'Testera', 'DESC', 'st_import', 'proposed', ?2, ?2)",
            rusqlite::params![id, now],
        )
        .unwrap();
    }

    #[test]
    fn base64_known_vectors() {
        assert_eq!(b64_decode(b"TWFudA==").unwrap(), b"Mant");
        assert_eq!(b64_decode(b"aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        assert!(b64_decode(b"!!!!").is_err());
    }

    #[test]
    fn png_text_chara_round_trip() {
        let json = fixture_card_json("1.0", "DESC-MAIN");
        let png = synthetic_png_with_chara(json.as_bytes());
        let extracted = png_card_json(&png).expect("chara chunk extracts");
        assert_eq!(extracted, json);
        let card = stcard::parse_st_card_json(&extracted).expect("extracted JSON parses");
        assert_eq!(card.data.name, "Testera the Keeper");
        // Honest error for a PNG without the chunk.
        assert!(png_card_json(&synthetic_png_without_chara()).unwrap_err().contains("chara"));
    }

    fn synthetic_png_with_chara(card_json: &[u8]) -> Vec<u8> {
        fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
            out.extend((data.len() as u32).to_be_bytes());
            out.extend(ty);
            out.extend(data);
            out.extend([0u8; 4]); // CRC placeholder (parser skips CRC)
        }
        let mut png = PNG_SIG.to_vec();
        chunk(&mut png, b"IHDR", &[0u8; 13]);
        let mut text = b"chara".to_vec();
        text.push(0);
        text.extend(b64_encode(card_json));
        chunk(&mut png, b"tEXt", &text);
        chunk(&mut png, b"IDAT", b"not-really-data");
        chunk(&mut png, b"IEND", &[]);
        png
    }

    fn synthetic_png_without_chara() -> Vec<u8> {
        let mut png = PNG_SIG.to_vec();
        png.extend((13u32).to_be_bytes());
        png.extend(b"IHDR");
        png.extend([0u8; 13]);
        png.extend([0u8; 4]);
        png
    }

    fn b64_encode(data: &[u8]) -> Vec<u8> {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = Vec::new();
        for c in data.chunks(3) {
            let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
            let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
            out.push(T[(n >> 18) as usize & 63]);
            out.push(T[(n >> 12) as usize & 63]);
            out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] } else { b'=' });
            out.push(if c.len() > 2 { T[n as usize & 63] } else { b'=' });
        }
        out
    }

    #[test]
    fn book_entries_normalize_dropping_empty_content() {
        let book = json!({"name": "Testera Lore", "entries": [
            {"id": 7, "name": "Lore-7", "content": "CB-ENTRY-CONTENT", "keys": ["keeper"],
             "enabled": true, "insertion_order": 2},
            {"id": 8, "name": "Empty", "content": "   ", "keys": []},
            {"id": 9, "content": "", "keys": ["k9", "k9b"], "enabled": false}
        ]});
        let rows = lore_rows_from_book(&book);
        assert_eq!(rows.len(), 1, "empty-content entries are dropped at preview");
        assert_eq!(rows[0].entry_key, "Lore-7");
        assert_eq!(rows[0].group, "Testera Lore");
        assert_eq!(rows[0].insertion_order, 2);
        assert_eq!(rows[0].position, "before_char");
    }

    #[test]
    fn worldinfo_export_normalizes() {
        let w = json!({"name": "Deep", "worldinfo": [
            {"uid": 1, "key": "gate", "comment": "", "content": "Stone gate.", "disable": 0, "insertion_order": 5},
            {"uid": 2, "key": "", "comment": "hidden", "content": "Whisper.", "disable": 1},
            {"uid": 3, "key": "gone", "content": "  "}
        ]});
        let rows = lore_rows_from_worldinfo(&w);
        assert_eq!(rows.len(), 2, "empty content dropped; disabled KEPT as disabled rows (preview honesty)");
        assert!(!rows[1].enabled);
        assert_eq!(rows[1].entry_key, "hidden");
    }

    #[test]
    fn confirm_stores_blob_entries_idempotently_and_orders_session_lore() {
        let (_b, conn) = open_world("confirm");
        put_card(&conn, "c1");
        let card: serde_json::Value =
            serde_json::from_str(&fixture_card_json("1.0", "DESC")).unwrap();
        let book = card["data"]["character_book"].clone();
        assert_eq!(confirm_card_book(&conn, "c1", &book).unwrap(), 1);
        // Idempotent: second confirm refreshes, never duplicates.
        assert_eq!(confirm_card_book(&conn, "c1", &book).unwrap(), 1);
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM card_lore_entries WHERE card_id='c1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 1);
        // Blob stored verbatim (lossless).
        let blob: String = conn
            .query_row("SELECT card_world_info FROM world_cards WHERE id='c1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(serde_json::from_str::<Value>(&blob).unwrap(), book);
        // Ordered enabled lines.
        conn.execute(
            "INSERT INTO card_lore_entries (id, card_id, entry_key, content, position, insertion_order, enabled, source) \
             VALUES ('x2','c1','Second','two','before_char',1,1,'st_book'), \
                    ('x1','c1','First','one','before_char',0,1,'st_book'), \
                    ('x0','c1','Off','hidden','before_char',-1,0,'st_book')",
            [],
        )
        .unwrap();
        assert_eq!(
            enabled_lore_lines(&conn, "c1").unwrap(),
            vec!["First: one".to_string(), "Second: two".to_string(), "Lore-7: CB-ENTRY-CONTENT".to_string()],
            "insertion_order ASC (First=0, Second=1, book entry=2), disabled excluded"
        );
    }

    #[test]
    fn session_lore_inserts_after_opener_as_plain_lines() {
        let (_b, conn) = open_world("session");
        put_card(&conn, "c1");
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO sessions (id, campaign_id, title, session_number, status, started_at, created_at, updated_at) \
             VALUES ('s1','camp','S',1,'active',?1,?1,?1)",
            [&now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_entries (id, session_id, content, tag, custom_tag, sort_order, created_at) \
             VALUES ('e0','s1','Opener…','npc_introduced','st_greeting',0,?1)",
            [&now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO card_lore_entries (id, card_id, entry_key, content, position, insertion_order, enabled, source) \
             VALUES ('l1','c1','Gate','Stone gate.','before_char',0,1,'st_book'), \
                    ('l2','c1','Whisper','Hush.','after_char',1,1,'st_book')",
            [],
        )
        .unwrap();
        assert_eq!(insert_session_lore(&conn, "s1", "c1").unwrap(), 2);
        assert_eq!(insert_session_lore(&conn, "s1", "c1").unwrap(), 2, "append continues, never collides");
        let rows: Vec<(i64, String, String)> = {
            let mut st = conn
                .prepare("SELECT sort_order, tag, content FROM session_entries WHERE session_id='s1' ORDER BY sort_order")
                .unwrap();
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert_eq!(rows.len(), 5);
        let lore_tag: Option<String> = conn
            .query_row(
                "SELECT custom_tag FROM session_entries WHERE session_id='s1' AND sort_order=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(lore_tag.as_deref(), Some("world_info"));
        assert_eq!(rows[0].2, "Opener…");
        assert_eq!((rows[1].0, rows[1].1.as_str(), rows[1].2.as_str()), (1, "custom", "Gate: Stone gate."));
        assert_eq!((rows[2].0, rows[2].2.as_str()), (2, "Whisper: Hush."));
    }

    #[test]
    fn persona_instructions_round_trip_editable_field() {
        let (_b, conn) = open_world("persona");
        put_card(&conn, "c1");
        assert_eq!(get_card_persona_instructions(&conn, "c1").unwrap(), None);
        set_card_persona_instructions(&conn, "c1", Some("Speak only in riddles.")).unwrap();
        assert_eq!(
            get_card_persona_instructions(&conn, "c1").unwrap().as_deref(),
            Some("Speak only in riddles.")
        );
        set_card_persona_instructions(&conn, "c1", None).unwrap();
        assert_eq!(get_card_persona_instructions(&conn, "c1").unwrap(), None);
    }

    #[test]
    fn seed_copy_seeds_book_and_persona_from_copied_metadata() {
        let (_b, conn) = open_world("seedcopy");
        put_card(&conn, "pg-card-x");
        let card = stcard::parse_st_card_json(&fixture_card_json("1.0", "DESC")).unwrap();
        let meta = stcard::map_st_card(&card).metadata_json;
        seed_copy_lore_from_metadata(&conn, "pg-card-x", Some(&meta)).unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM card_lore_entries WHERE card_id='pg-card-x'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(
            get_card_persona_instructions(&conn, "pg-card-x").unwrap().as_deref(),
            Some("SYS-PROMPT"),
            "converter mapping: ST system_prompt -> editable persona field (quarantine untouched)"
        );
        // Idempotent re-seed.
        seed_copy_lore_from_metadata(&conn, "pg-card-x", Some(&meta)).unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM card_lore_entries WHERE card_id='pg-card-x'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn migration_v2_is_additive_idempotent_and_legacy_safe() {
        // Fresh db: version 2, new column + table present, and re-open no-ops.
        let (worlds, conn) = open_world("migr");
        let v: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 2);
        assert!(super_test_col(&conn, "world_cards", "card_world_info"));
        assert!(super_test_col(&conn, "world_cards", "persona_instructions"));
        drop(conn);
        assert!(db::open_world_db(&worlds, "w1").unwrap().is_some(), "reopen clean");

        // Legacy world.db at v1 shape (no new columns, user_version=1).
        let b = base("migr-legacy");
        std::fs::create_dir_all(&b).unwrap();
        let worlds = b.join("worlds/w-legacy");
        std::fs::create_dir_all(&worlds).unwrap();
        {
            let legacy = Connection::open(worlds.join("world.db")).unwrap();
            legacy.execute_batch(
                "CREATE TABLE world_cards (
                    id TEXT PRIMARY KEY, card_type TEXT NOT NULL, title TEXT NOT NULL,
                    content TEXT NOT NULL, content_known TEXT, content_learned TEXT,
                    content_secret TEXT, learned_visible INTEGER NOT NULL DEFAULT 0,
                    axis_layer TEXT, seed_resonance REAL, seed_resonance_note TEXT,
                    source TEXT NOT NULL DEFAULT 'seed_dialogue',
                    status TEXT NOT NULL DEFAULT 'accepted', graph_x REAL, graph_y REAL,
                    metadata_json TEXT, is_anchor INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL DEFAULT (datetime('now')),
                    updated_at TEXT NOT NULL DEFAULT (datetime('now')));
                 INSERT INTO world_cards (id, card_type, title, content, created_at, updated_at)
                    VALUES ('old', 'npc', 'Old', 'legacy row', datetime('now'), datetime('now'));
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }
        let legacy = db::open_world_db(&b.join("worlds"), "w-legacy").unwrap().unwrap();
        assert!(super_test_col(&legacy, "world_cards", "card_world_info"), "legacy gains the column");
        let kept: i64 = legacy
            .query_row("SELECT COUNT(*) FROM world_cards WHERE id='old'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, 1, "legacy rows untouched (no-deletion red line)");
        let v: i32 = legacy.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 2);
    }

    fn super_test_col(conn: &Connection, table: &str, column: &str) -> bool {
        let mut stmt = conn
            .prepare(&format!("PRAGMA table_info({table})"))
            .unwrap();
        let out = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .any(|r| r.unwrap() == column);
        out
    }

    #[test]
    fn preview_card_json_and_worldinfo_and_errors_are_honest() {
        let p = preview_bytes("card.json".into(), fixture_card_json("1.0", "D").as_bytes());
        assert!(p.error.is_none());
        assert_eq!(p.source_kind, "card-json");
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.greeting_options, 3, "FIRST-MES + ALT-1 + ALT-2");
        assert_eq!(p.persona_instructions.as_deref(), Some("SYS-PROMPT"));

        let w = json!({"worldinfo": [{"key": "k", "content": "c"}]}).to_string();
        let p = preview_bytes("w.json".into(), w.as_bytes());
        assert!(p.error.is_none());
        assert_eq!(p.source_kind, "worldinfo-json");

        let p = preview_bytes("junk.json".into(), b"{\"hello\": 1}");
        assert!(p.error.unwrap().contains("neither an ST card"));
    }
}
