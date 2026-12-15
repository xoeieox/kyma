//! The plugin's own files (r2 §4.9): `render.db` and a content-addressed blob
//! folder, both outside `library.db`. The gallery is a view over `artifact_use`;
//! nothing is stored twice and nothing here writes the ledger.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS artifact (
    sha256 TEXT PRIMARY KEY, mime TEXT NOT NULL, bytes_len INTEGER NOT NULL, created_at TEXT NOT NULL, plugin TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS artifact_use (
    id INTEGER PRIMARY KEY AUTOINCREMENT, sha256 TEXT NOT NULL REFERENCES artifact(sha256), job_id TEXT NOT NULL,
    resolved_request_json TEXT NOT NULL, resolved_hash TEXT NOT NULL, seed INTEGER NOT NULL,
    character_root TEXT, character_version TEXT, purpose TEXT NOT NULL, source_kind TEXT NOT NULL,
    session_id TEXT, line_id TEXT, template_sha TEXT, backend_slot TEXT, look_hash TEXT, at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS job (
    job_id TEXT PRIMARY KEY, request_id TEXT NOT NULL UNIQUE, slot_id TEXT NOT NULL, state TEXT NOT NULL,
    refusal_json TEXT, prepared_json TEXT NOT NULL DEFAULT '[]', results_json TEXT NOT NULL DEFAULT '[]',
    meta_json TEXT NOT NULL DEFAULT '{}', raw_request TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS slot_config (slot_id TEXT PRIMARY KEY, kind TEXT NOT NULL, url TEXT NOT NULL, raisable INTEGER NOT NULL, checkpoint TEXT NOT NULL DEFAULT '', stub_delay_ms INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS slot_validation (
    slot_id TEXT NOT NULL, config_hash TEXT NOT NULL, state TEXT NOT NULL, reason TEXT NOT NULL, at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS template (name TEXT PRIMARY KEY, json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS refusal_log (id INTEGER PRIMARY KEY AUTOINCREMENT, request_id TEXT, code TEXT NOT NULL, words TEXT NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS raise_request (id INTEGER PRIMARY KEY AUTOINCREMENT, slot_id TEXT NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS egress_ack (slot_id TEXT NOT NULL, config_hash TEXT NOT NULL, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS adopted (character_root TEXT PRIMARY KEY, sha256 TEXT NOT NULL, look_hash TEXT NOT NULL, session_id TEXT, at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS last_subject (character_root TEXT PRIMARY KEY, subject TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS refine_session (
    id TEXT PRIMARY KEY, subject_key TEXT NOT NULL, name TEXT NOT NULL, state TEXT NOT NULL, current INTEGER NOT NULL,
    face_json TEXT NOT NULL, accepted_sha TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS refine_round (
    session_id TEXT NOT NULL, n INTEGER NOT NULL, parent INTEGER, look_json TEXT NOT NULL, seeds_json TEXT NOT NULL,
    feedback TEXT NOT NULL DEFAULT '', says TEXT NOT NULL DEFAULT '', job_id TEXT, refusal_json TEXT, at TEXT NOT NULL,
    PRIMARY KEY (session_id, n)
);
";

pub fn open(dir: &Path) -> Result<Connection, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let conn = Connection::open(dir.join("render.db")).map_err(|e| e.to_string())?;
    conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e| e.to_string())?;
    conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
    Ok(conn)
}

fn blob_path(dir: &Path, sha: &str, mime: &str) -> PathBuf {
    let ext = match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        _ => "json",
    };
    dir.join("blobs").join(&sha[..2.min(sha.len())]).join(format!("{sha}.{ext}"))
}

pub fn sha_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Write the bytes if absent. The same bytes are the same file.
pub fn put_blob(dir: &Path, conn: &Connection, bytes: &[u8], mime: &str) -> Result<String, String> {
    let sha = sha_hex(bytes);
    let p = blob_path(dir, &sha, mime);
    if !p.exists() {
        std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&p, bytes).map_err(|e| e.to_string())?;
    }
    conn.execute(
        "INSERT OR IGNORE INTO artifact (sha256, mime, bytes_len, created_at, plugin) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![sha, mime, bytes.len() as i64, chrono::Utc::now().to_rfc3339(), super::contract::stamp()],
    )
    .map_err(|e| e.to_string())?;
    Ok(sha)
}

/// The mime and bytes behind a sha. The panel asks through a command; it keeps no copy of its own.
pub fn get_blob(dir: &Path, sha: &str) -> Option<(String, Vec<u8>)> {
    let sha = sha.strip_prefix("sha256:").unwrap_or(sha);
    let conn = open(dir).ok()?;
    let mime: String = conn.query_row("SELECT mime FROM artifact WHERE sha256 = ?1", params![sha], |r| r.get(0)).optional().ok().flatten()?;
    std::fs::read(blob_path(dir, sha, &mime)).ok().map(|b| (mime, b))
}

#[cfg(test)]
/// How many uses of an image there are (the same image twice is two uses, one blob).
pub fn uses_of(conn: &Connection, sha: &str) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM artifact_use WHERE sha256 = ?1", params![sha], |r| r.get(0)).unwrap_or(0)
}
