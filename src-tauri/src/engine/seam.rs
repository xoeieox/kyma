//! The plugin seam (D-168, D-316). A plugin lives outside the engine: it
//! reads what the engine recorded and hands things back only as input,
//! through the same gate as a player.
//!
//! Hand-back, each stamped with the plugin's name and version in `seam_log`
//! so lineage shows which plugin did what:
//! - [`hand_back_import`]: a package (card file) imported exactly as the
//!   player's import would, refusals and all;
//! - [`hand_back_hold`]: a held state proposed for a character.
//!
//! - [`hand_back_attach`]: a picture attached to a character as its portrait
//!   (the render provider is the first user). Always a person's action upstream:
//!   nothing here replaces an existing portrait unless the hand-back says so.
//!
//! What a plugin may read, all as stable, versioned JSON:
//! - a session's record: [`session_record`] (the full digest) and one
//!   character's view of it: [`session_view`] (the witnessed digest);
//! - the sessions a character was in: [`sessions_of`].
//!
//! Every document carries `seam_version`; a change that removes or renames
//! a field raises it.

use rusqlite::{params, Connection};

use crate::digest::{self, Ask, Digest, Shape};
use crate::gate::Mod;

pub const SEAM_VERSION: u32 = 1;

/// Who is reading or handing back, so what they hand back can be traced to them.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Plugin {
    pub name: String,
    pub version: String,
}

pub fn session_record(conn: &Connection, mods: &[&dyn Mod], session_id: &str, include_gated: bool) -> Result<Digest, String> {
    digest::build(conn, mods, session_id, &Ask { shape: Shape::Full, witness: None, include_gated })
}

pub fn session_view(conn: &Connection, mods: &[&dyn Mod], session_id: &str, character_id: &str, include_gated: bool) -> Result<Digest, String> {
    digest::build(conn, mods, session_id, &Ask { shape: Shape::Witnessed, witness: Some(character_id), include_gated })
}

/// The sessions any version of this character was in, newest first.
pub fn sessions_of(conn: &Connection, character_id: &str) -> Result<Vec<String>, String> {
    let lin = crate::lineage::Lineage::load(conn)?;
    let root = lin.root(character_id);
    let mut st = conn
        .prepare("SELECT m.session_id, m.character_id FROM chat_member m JOIN chat_session s ON s.id = m.session_id ORDER BY s.updated_at DESC")
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        let (sid, cid) = r.map_err(|e| e.to_string())?;
        if lin.root(&cid) == root && !out.contains(&sid) {
            out.push(sid);
        }
    }
    Ok(out)
}

// ───────────────────────── hand-back ─────────────────────────

/// library.db: what each plugin handed back, and what came of it.
pub const SCHEMA_SEAM: &str = "
CREATE TABLE IF NOT EXISTS seam_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    plugin TEXT NOT NULL,
    plugin_version TEXT NOT NULL,
    kind TEXT NOT NULL,
    target TEXT,
    outcome TEXT NOT NULL,
    at TEXT NOT NULL
);
";

impl Plugin {
    fn checked(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.version.trim().is_empty() {
            return Err("A plugin hands things back under its name and version.".into());
        }
        Ok(())
    }
    /// How the plugin is written where a source is recorded (a hold's `source`).
    pub fn stamp(&self) -> String {
        format!("plugin:{}@{}", self.name.trim(), self.version.trim())
    }
}

fn log(conn: &Connection, p: &Plugin, kind: &str, target: Option<&str>, outcome: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO seam_log (plugin, plugin_version, kind, target, outcome, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![p.name.trim(), p.version.trim(), kind, target, outcome, chrono::Utc::now().to_rfc3339()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Import a package as input: the same parse and import a player's file
/// gets, so a refusal is the same refusal, with its reason.
pub fn hand_back_import(conn: &Connection, p: &Plugin, path: &std::path::Path) -> Result<crate::library::ImportResult, String> {
    p.checked()?;
    let parsed = match crate::library::parse_file(path) {
        Ok(c) => c,
        Err(e) => {
            log(conn, p, "import", None, &format!("refused: {e}"))?;
            return Err(e);
        }
    };
    let out = crate::library::import_parsed(conn, vec![parsed], None)?;
    for r in &out.added {
        log(conn, p, "import", Some(&r.id), "added")?;
    }
    for r in &out.recompiled {
        log(conn, p, "import", Some(&r.incoming.id), "new-version")?;
    }
    for r in out.rechecked.iter().chain(&out.unchanged) {
        log(conn, p, "import", Some(&r.id), "unchanged")?;
    }
    for r in &out.conflicts {
        log(conn, p, "import", Some(&r.incoming.id), "pending")?;
    }
    Ok(out)
}

/// Propose a held state for a character. It stands as the player's would,
/// with the plugin as its source; an empty one is refused.
pub fn hand_back_hold(conn: &Connection, p: &Plugin, character_id: &str, text: &str, session_id: Option<&str>) -> Result<crate::agent::Held, String> {
    p.checked()?;
    match crate::agent::hold(conn, character_id, text, session_id, &p.stamp()) {
        Ok(h) => {
            log(conn, p, "hold", Some(character_id), "held")?;
            Ok(h)
        }
        Err(e) => {
            log(conn, p, "hold", Some(character_id), &format!("refused: {e}"))?;
            Err(e)
        }
    }
}

/// A picture a plugin attaches to a character (or to a draft, as `draft:<id>`).
#[derive(Debug, Clone)]
pub struct Attach {
    /// A character version id, or `draft:<draft id>`.
    pub target: String,
    /// What it is for. Only `portrait` is built.
    pub kind: String,
    pub sha256: String,
    pub bytes: Vec<u8>,
    pub replace: bool,
}

/// Attach a picture. The same image checks the player's own upload gets, with
/// the refusal's reason; every outcome is logged under the plugin's name.
pub fn hand_back_attach(conn: &Connection, p: &Plugin, a: &Attach) -> Result<(), String> {
    p.checked()?;
    if a.kind != "portrait" {
        let m = format!("kind-not-built — Only portraits can be attached for now, not {}.", a.kind);
        log(conn, p, "attach", Some(&a.target), &format!("refused: {m}"))?;
        return Err(m);
    }
    let done = match a.target.strip_prefix("draft:") {
        Some(draft) => crate::library::set_draft_portrait(conn, draft, &a.bytes),
        None => crate::library::set_portrait(conn, &a.target, &a.bytes, a.replace),
    };
    match done {
        Ok(_) => {
            log(conn, p, "attach", Some(&a.target), &format!("portrait {}", a.sha256))?;
            Ok(())
        }
        Err(e) => {
            log(conn, p, "attach", Some(&a.target), &format!("refused: {e}"))?;
            Err(e)
        }
    }
}

/// What a plugin has handed back, newest first.
#[derive(Debug, Clone, serde::Serialize, PartialEq)]
pub struct HandBack {
    pub plugin: String,
    pub plugin_version: String,
    pub kind: String,
    pub target: Option<String>,
    pub outcome: String,
    pub at: String,
}

pub fn handed_back(conn: &Connection, plugin: Option<&str>) -> Result<Vec<HandBack>, String> {
    let mut st = conn
        .prepare("SELECT plugin, plugin_version, kind, target, outcome, at FROM seam_log WHERE ?1 IS NULL OR plugin = ?1 ORDER BY id DESC")
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map(params![plugin], |r| {
            Ok(HandBack { plugin: r.get(0)?, plugin_version: r.get(1)?, kind: r.get(2)?, target: r.get(3)?, outcome: r.get(4)?, at: r.get(5)? })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schemas::migrate;

    #[test]
    fn hand_back_is_stamped_and_refusals_are_logged_with_a_reason() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let dir = std::env::temp_dir().join(format!("kyma-seam-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let card = dir.join("ada.json");
        std::fs::write(&card, r#"{"spec":"chara_card_v3","spec_version":"3.0","data":{"name":"Ada","description":"An engineer.","extensions":{"kyma":{"source":{"agent_id":"ada-1","rev":"a"}}}}}"#).unwrap();
        let p = Plugin { name: "agent-bridge".into(), version: "0.1.0".into() };
        assert!(hand_back_import(&conn, &Plugin { name: "".into(), version: "1".into() }, &card).is_err(), "no name, no hand-back");
        let out = hand_back_import(&conn, &p, &card).unwrap();
        let id = out.added[0].id.clone();
        let again = hand_back_import(&conn, &p, &card).unwrap();
        assert_eq!(again.unchanged[0].id, id, "the same bytes again: nothing to do");
        assert!(hand_back_import(&conn, &p, &dir.join("missing.json")).is_err());
        assert!(hand_back_hold(&conn, &p, &id, "  ", None).is_err());
        let h = hand_back_hold(&conn, &p, &id, "Sitting at the desk.", None).unwrap();
        assert_eq!(h.source, "plugin:agent-bridge@0.1.0");
        let log: Vec<(String, String)> = handed_back(&conn, Some("agent-bridge")).unwrap().into_iter().map(|h| (h.kind, h.outcome)).collect();
        assert_eq!(log[0], ("hold".to_string(), "held".to_string()));
        assert!(log[1].1.starts_with("refused: "));
        assert!(log[2].1.starts_with("refused: "));
        assert_eq!(&log[3..], &[("import".to_string(), "unchanged".to_string()), ("import".to_string(), "added".to_string())]);
        std::fs::remove_dir_all(dir).ok();
    }
}
