//! Kyma's own settings that the engine checks (not per-viewer look and feel,
//! which the app keeps). The first is the gated tiers' opt-in: off by default,
//! on only with the person's word that they are an adult. Nothing in a gated
//! family loads, ports or passes the gate while it is off.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

pub const SCHEMA_V28: &str = "
CREATE TABLE IF NOT EXISTS kyma_setting (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    set_at TEXT NOT NULL
);
PRAGMA user_version = 28;
";

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

pub fn get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM kyma_setting WHERE key = ?1", params![key], |r| r.get(0)).optional().ok().flatten()
}

pub fn set(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO kyma_setting (key, value, set_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, set_at = excluded.set_at",
        params![key, value, chrono::Utc::now().to_rfc3339()],
    )
    .map_err(err)?;
    Ok(())
}

/// The gated tiers' opt-in, as the app shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Adult {
    pub on: bool,
    /// When the person said they are an adult (kept when switched off).
    pub attested_at: Option<String>,
}

pub fn adult(conn: &Connection) -> Adult {
    Adult { on: adult_on(conn), attested_at: get(conn, "adult.attested_at") }
}

/// Are gated tiers allowed on this install.
pub fn adult_on(conn: &Connection) -> bool {
    get(conn, "adult.on").as_deref() == Some("1") && get(conn, "adult.attested_at").is_some()
}

/// Switch gated tiers on or off. On needs the person's own word, each time
/// it is switched on, that they are an adult.
pub fn set_adult(conn: &Connection, on: bool, attest: bool) -> Result<Adult, String> {
    if on {
        if !attest {
            return Err("Gated content needs you to confirm you are an adult.".into());
        }
        set(conn, "adult.attested_at", &chrono::Utc::now().to_rfc3339())?;
    }
    set(conn, "adult.on", if on { "1" } else { "0" })?;
    Ok(adult(conn))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gated_tiers_are_off_until_the_person_attests() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        assert!(!adult_on(&conn), "off by default");
        assert!(set_adult(&conn, true, false).is_err(), "on needs the attestation");
        assert!(!adult_on(&conn));
        let a = set_adult(&conn, true, true).unwrap();
        assert!(a.on && a.attested_at.is_some());
        let a = set_adult(&conn, false, false).unwrap();
        assert!(!a.on && a.attested_at.is_some(), "off keeps when it was attested");
        assert!(!adult_on(&conn));
    }
}
