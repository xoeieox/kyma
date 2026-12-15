//! What the node answered, kept per asset in the plugin's own file
//! (`<app data>/seams/seams.db`, never in library.db). A row is one attempt:
//! the true kind Kyma asked to deposit, the hashes Kyma holds, and the node's
//! answer verbatim (HTTP status, code, words, receipt, the raw body, and the
//! signed body that was sent). The provenance line on cards, bundles, worlds
//! and sessions is read from here.

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use super::{Outcome, Status, Use};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS seams_emit (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL,
    asset_kind TEXT NOT NULL,
    asset_ref TEXT NOT NULL,
    asset_label TEXT NOT NULL DEFAULT '',
    kyma_hash TEXT NOT NULL,
    parents TEXT NOT NULL DEFAULT '[]',
    wire_kind TEXT NOT NULL,
    status TEXT NOT NULL,
    http INTEGER NOT NULL,
    code TEXT NOT NULL DEFAULT '',
    words TEXT NOT NULL DEFAULT '',
    receipt TEXT,
    deposit_hash TEXT,
    content_hash TEXT,
    payload_hash TEXT,
    creator_verified INTEGER,
    duplicate INTEGER NOT NULL DEFAULT 0,
    node TEXT NOT NULL,
    sent TEXT NOT NULL DEFAULT '',
    raw TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS seams_emit_asset ON seams_emit(asset_kind, asset_ref);
CREATE TABLE IF NOT EXISTS seams_taken (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL,
    kind TEXT NOT NULL,
    local_ref TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    base_hash TEXT NOT NULL,
    local_hash TEXT NOT NULL,
    deposit_hash TEXT NOT NULL DEFAULT '',
    content_hash TEXT NOT NULL DEFAULT '',
    creator_ref TEXT NOT NULL DEFAULT '',
    creator_name TEXT NOT NULL DEFAULT '',
    fingerprint TEXT NOT NULL DEFAULT '',
    creator_verified INTEGER NOT NULL DEFAULT 0,
    node TEXT NOT NULL DEFAULT '',
    node_label TEXT NOT NULL DEFAULT '',
    base_body TEXT NOT NULL DEFAULT 'null'
);
CREATE INDEX IF NOT EXISTS seams_taken_ref ON seams_taken(kind, local_ref);
CREATE TABLE IF NOT EXISTS seams_hook (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL,
    hook TEXT NOT NULL,
    kind TEXT NOT NULL,
    work TEXT NOT NULL,
    label TEXT NOT NULL DEFAULT '',
    capability TEXT NOT NULL DEFAULT '',
    verdict TEXT NOT NULL DEFAULT '',
    http INTEGER NOT NULL DEFAULT 0,
    code TEXT NOT NULL DEFAULT '',
    words TEXT NOT NULL DEFAULT '',
    allowed INTEGER,
    note TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS seams_use (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL,
    work TEXT NOT NULL,
    label TEXT NOT NULL DEFAULT '',
    capability TEXT NOT NULL,
    verdict TEXT NOT NULL,
    http INTEGER NOT NULL,
    code TEXT NOT NULL DEFAULT '',
    words TEXT NOT NULL DEFAULT '',
    allowed INTEGER NOT NULL,
    raw TEXT NOT NULL DEFAULT ''
);
";

pub struct Ledger {
    conn: Connection,
}

/// The Kyma asset an attempt was about.
#[derive(Debug, Clone)]
pub struct Asset {
    /// `character`, `bundle`, `world`, `pack`, `session`.
    pub kind: String,
    pub id: String,
    pub label: String,
    /// Kyma's own hash of this version (`sha256:...`).
    pub hash: String,
    pub parents: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Row {
    pub id: i64,
    pub at: String,
    pub asset_kind: String,
    pub asset_ref: String,
    pub asset_label: String,
    pub kyma_hash: String,
    pub parents: Vec<String>,
    pub wire_kind: String,
    pub status: String,
    pub http: u16,
    pub code: String,
    pub words: String,
    pub receipt: Option<String>,
    pub deposit_hash: Option<String>,
    pub content_hash: Option<String>,
    pub payload_hash: Option<String>,
    pub creator_verified: Option<bool>,
    pub duplicate: bool,
    pub node: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UseRow {
    pub id: i64,
    pub at: String,
    pub work: String,
    pub label: String,
    pub capability: String,
    pub verdict: String,
    pub http: u16,
    pub code: String,
    pub words: String,
    pub allowed: bool,
}

/// A work Kyma took from the node: what it was when taken, and what the copy was at that moment.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Taken {
    pub id: i64,
    pub at: String,
    /// `character`, `world`, `bundle`.
    pub kind: String,
    /// The local id (a character's first version, a world, `name@version` of the installed bundle).
    pub local_ref: String,
    pub name: String,
    /// The shared work's Kyma hash: the base every later version is a change against.
    pub base_hash: String,
    /// The hash of the local copy as it was made (a world can differ from the base by Kyma's own tidying).
    pub local_hash: String,
    pub deposit_hash: String,
    pub content_hash: String,
    pub creator_ref: String,
    pub creator_name: String,
    pub fingerprint: String,
    pub creator_verified: bool,
    pub node: String,
    pub node_label: String,
    /// The body of the work as shared, for the delta.
    pub base_body: serde_json::Value,
}

/// One provenance line, in the four states the screens show.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Line {
    /// `local`, `deposited`, `refused`, `notchecked`.
    pub state: &'static str,
    pub text: String,
    /// More words for a tooltip or a detail row.
    pub detail: String,
    pub receipt: Option<String>,
    pub code: Option<String>,
    pub verified: Option<bool>,
    /// Slice 8: where this copy came from, when it was taken from the node.
    pub taken: Option<String>,
}

fn status_word(s: Status) -> &'static str {
    match s {
        Status::Deposited => "deposited",
        Status::Refused => "refused",
        Status::Unreachable => "unreachable",
    }
}

const COLS: &str = "id, at, asset_kind, asset_ref, asset_label, kyma_hash, parents, wire_kind, status, http, code, words, receipt, deposit_hash, content_hash, payload_hash, creator_verified, duplicate, node";

fn row_of(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    let parents: String = r.get(6)?;
    Ok(Row {
        id: r.get(0)?,
        at: r.get(1)?,
        asset_kind: r.get(2)?,
        asset_ref: r.get(3)?,
        asset_label: r.get(4)?,
        kyma_hash: r.get(5)?,
        parents: serde_json::from_str(&parents).unwrap_or_default(),
        wire_kind: r.get(7)?,
        status: r.get(8)?,
        http: r.get::<_, i64>(9)? as u16,
        code: r.get(10)?,
        words: r.get(11)?,
        receipt: r.get(12)?,
        deposit_hash: r.get(13)?,
        content_hash: r.get(14)?,
        payload_hash: r.get(15)?,
        creator_verified: r.get::<_, Option<i64>>(16)?.map(|b| b != 0),
        duplicate: r.get::<_, i64>(17)? != 0,
        node: r.get(18)?,
    })
}

impl Ledger {
    pub fn open(dir: &Path) -> Result<Ledger, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let conn = Connection::open(dir.join("seams.db")).map_err(|e| e.to_string())?;
        Self::init(conn)
    }

    #[cfg(test)]
    pub fn memory() -> Ledger {
        Self::init(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn init(conn: Connection) -> Result<Ledger, String> {
        conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
        Ok(Ledger { conn })
    }

    /// Keep one attempt and what the node said, verbatim.
    pub fn record(&self, a: &Asset, o: &Outcome, node: &str, at: &str) -> Result<i64, String> {
        self.conn
            .execute(
                "INSERT INTO seams_emit (at, asset_kind, asset_ref, asset_label, kyma_hash, parents, wire_kind, status, http, code, words, receipt, deposit_hash, content_hash, payload_hash, creator_verified, duplicate, node, sent, raw)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
                params![
                    at,
                    a.kind,
                    a.id,
                    a.label,
                    a.hash,
                    serde_json::to_string(&a.parents).unwrap_or_else(|_| "[]".into()),
                    o.wire_kind,
                    status_word(o.status),
                    o.http as i64,
                    o.code,
                    o.words,
                    o.receipt,
                    o.deposit_hash,
                    o.content_hash,
                    o.payload_hash,
                    o.creator_verified.map(|b| b as i64),
                    o.duplicate as i64,
                    node,
                    o.sent.to_string(),
                    o.raw
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    /// The node could not be reached: kept as an attempt that checked nothing.
    pub fn record_unreachable(&self, a: &Asset, wire_kind: &str, words: &str, node: &str, at: &str) -> Result<i64, String> {
        let o = Outcome {
            status: Status::Unreachable,
            wire_kind: wire_kind.into(),
            http: 0,
            code: "unreachable".into(),
            words: words.into(),
            receipt: None,
            deposit_hash: None,
            content_hash: None,
            payload_hash: None,
            creator_verified: None,
            duplicate: false,
            node_version: None,
            raw: String::new(),
            sent: serde_json::Value::Null,
        };
        self.record(a, &o, node, at)
    }

    /// Every attempt about one asset, newest first.
    pub fn rows_for(&self, kind: &str, id: &str) -> Result<Vec<Row>, String> {
        let mut s = self.conn.prepare(&format!("SELECT {COLS} FROM seams_emit WHERE asset_kind = ?1 AND asset_ref = ?2 ORDER BY id DESC")).map_err(|e| e.to_string())?;
        let rows = s.query_map(params![kind, id], row_of).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        Ok(rows)
    }

    /// The newest attempt for this exact version of an asset.
    pub fn latest(&self, kind: &str, id: &str, hash: &str) -> Result<Option<Row>, String> {
        self.conn
            .query_row(&format!("SELECT {COLS} FROM seams_emit WHERE asset_kind = ?1 AND asset_ref = ?2 AND kyma_hash = ?3 ORDER BY id DESC LIMIT 1"), params![kind, id, hash], row_of)
            .optional()
            .map_err(|e| e.to_string())
    }

    /// Every attempt, newest first (for the Account screen's log and the findings).
    pub fn all(&self, limit: usize) -> Result<Vec<Row>, String> {
        let mut s = self.conn.prepare(&format!("SELECT {COLS} FROM seams_emit ORDER BY id DESC LIMIT ?1")).map_err(|e| e.to_string())?;
        let rows = s.query_map(params![limit as i64], row_of).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        Ok(rows)
    }

    /// The raw body the node sent for an attempt, and the body Kyma signed and sent.
    pub fn raw(&self, id: i64) -> Result<(String, String), String> {
        self.conn.query_row("SELECT sent, raw FROM seams_emit WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())
    }

    // ---- slice 8: what was taken, and the hooks that were passed ----

    pub fn taken_add(&self, t: &Taken, ) -> Result<i64, String> {
        self.conn
            .execute(
                "INSERT INTO seams_taken (at, kind, local_ref, name, base_hash, local_hash, deposit_hash, content_hash, creator_ref, creator_name, fingerprint, creator_verified, node, node_label, base_body)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
                params![t.at, t.kind, t.local_ref, t.name, t.base_hash, t.local_hash, t.deposit_hash, t.content_hash, t.creator_ref, t.creator_name, t.fingerprint, t.creator_verified as i64, t.node, t.node_label, t.base_body.to_string()],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    fn taken_of(r: &rusqlite::Row) -> rusqlite::Result<Taken> {
        let body: String = r.get(15)?;
        Ok(Taken {
            id: r.get(0)?,
            at: r.get(1)?,
            kind: r.get(2)?,
            local_ref: r.get(3)?,
            name: r.get(4)?,
            base_hash: r.get(5)?,
            local_hash: r.get(6)?,
            deposit_hash: r.get(7)?,
            content_hash: r.get(8)?,
            creator_ref: r.get(9)?,
            creator_name: r.get(10)?,
            fingerprint: r.get(11)?,
            creator_verified: r.get::<_, i64>(12)? != 0,
            node: r.get(13)?,
            node_label: r.get(14)?,
            base_body: serde_json::from_str(&body).unwrap_or(serde_json::Value::Null),
        })
    }

    const TAKEN: &'static str = "id, at, kind, local_ref, name, base_hash, local_hash, deposit_hash, content_hash, creator_ref, creator_name, fingerprint, creator_verified, node, node_label, base_body";

    /// What was taken into this local id, newest take first.
    pub fn taken_for(&self, kind: &str, local_ref: &str) -> Result<Option<Taken>, String> {
        self.conn
            .query_row(&format!("SELECT {} FROM seams_taken WHERE kind = ?1 AND local_ref = ?2 ORDER BY id DESC LIMIT 1", Self::TAKEN), params![kind, local_ref], Self::taken_of)
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn taken_all(&self) -> Result<Vec<Taken>, String> {
        let mut s = self.conn.prepare(&format!("SELECT {} FROM seams_taken ORDER BY id DESC", Self::TAKEN)).map_err(|e| e.to_string())?;
        let rows = s.query_map([], Self::taken_of).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        Ok(rows)
    }

    pub fn record_hook(&self, c: &super::hooks::Call, v: Option<&Use>, at: &str) -> Result<(), String> {
        let verdict = v.and_then(|u| serde_json::to_value(u.verdict).ok()).and_then(|j| j.as_str().map(String::from)).unwrap_or_default();
        self.conn
            .execute(
                "INSERT INTO seams_hook (at, hook, kind, work, label, capability, verdict, http, code, words, allowed, note) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![at, c.point.name(), c.kind, c.work, c.label, c.capability.unwrap_or(""), verdict, v.map(|u| u.http as i64).unwrap_or(0), v.map(|u| u.code.clone()).unwrap_or_default(), v.map(|u| u.words.clone()).unwrap_or_default(), v.map(|u| u.allowed as i64), c.note],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The hooks passed, newest first.
    pub fn hooks(&self, limit: usize) -> Result<Vec<super::hooks::Pass>, String> {
        let mut s = self.conn.prepare("SELECT id, at, hook, kind, work, label, capability, verdict, http, code, words, allowed, note FROM seams_hook ORDER BY id DESC LIMIT ?1").map_err(|e| e.to_string())?;
        let rows = s
            .query_map([limit as i64], |r| {
                Ok(super::hooks::Pass { id: r.get(0)?, at: r.get(1)?, hook: r.get(2)?, kind: r.get(3)?, work: r.get(4)?, label: r.get(5)?, capability: r.get(6)?, verdict: r.get(7)?, http: r.get::<_, i64>(8)? as u16, code: r.get(9)?, words: r.get(10)?, allowed: r.get::<_, Option<i64>>(11)?.map(|b| b != 0), note: r.get(12)? })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(rows)
    }

    pub fn record_use(&self, work: &str, label: &str, u: &Use, at: &str) -> Result<(), String> {
        let verdict = serde_json::to_value(u.verdict).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
        self.conn
            .execute(
                "INSERT INTO seams_use (at, work, label, capability, verdict, http, code, words, allowed, raw) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![at, work, label, u.capability, verdict, u.http as i64, u.code, u.words, u.allowed as i64, u.raw],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn uses(&self, limit: usize) -> Result<Vec<UseRow>, String> {
        let mut s = self.conn.prepare("SELECT id, at, work, label, capability, verdict, http, code, words, allowed FROM seams_use ORDER BY id DESC LIMIT ?1").map_err(|e| e.to_string())?;
        let rows = s
            .query_map([limit as i64], |r| {
                Ok(UseRow { id: r.get(0)?, at: r.get(1)?, work: r.get(2)?, label: r.get(3)?, capability: r.get(4)?, verdict: r.get(5)?, http: r.get::<_, i64>(6)? as u16, code: r.get(7)?, words: r.get(8)?, allowed: r.get::<_, i64>(9)? != 0 })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(rows)
    }

    /// The provenance line for one version of an asset. `ready` is whether this install has set Seams up.
    pub fn line(&self, ready: bool, kind: &str, id: &str, hash: &str) -> Result<Line, String> {
        let line = |state, text: String, detail: String| Line { state, text, detail, receipt: None, code: None, verified: None, taken: None };
        match self.latest(kind, id, hash)? {
            Some(r) if r.status == "deposited" => {
                let rc = r.receipt.clone().unwrap_or_default();
                let short = rc.clone();
                let (text, verified) = match r.creator_verified {
                    Some(true) => (format!("Deposited (verified, {short})"), Some(true)),
                    Some(false) => (format!("Deposited (not verified, {short})"), Some(false)),
                    None => (format!("Deposited ({short})"), None),
                };
                Ok(Line { state: "deposited", text, detail: format!("The node at {} kept this as {} and answered with receipt {rc}{}.", r.node, r.wire_kind, if r.duplicate { " (it already had this exact deposit)" } else { "" }), receipt: r.receipt, code: None, verified, taken: None })
            }
            Some(r) if r.status == "refused" => {
                let words: String = r.words.chars().take(160).collect();
                Ok(Line { state: "refused", text: format!("Refused: {} — {}", r.code, words), detail: format!("Kyma asked to deposit this as a {} and the node at {} answered {} {}. Nothing was stored.", r.wire_kind, r.node, r.http, r.code), receipt: None, code: Some(r.code), verified: None, taken: None })
            }
            Some(r) => Ok(line("notchecked", format!("Not checked: {}", if r.words.is_empty() { "the node did not answer" } else { &r.words }), "The last attempt reached no node, so nothing was asked and nothing was stored.".into())),
            None if !ready => Ok(line("notchecked", "Not checked".into(), "Seams is not set up on this install (Settings, Account).".into())),
            None => {
                let earlier = self.rows_for(kind, id)?;
                let detail = match earlier.first() {
                    Some(e) => format!("An earlier version was tried ({}: {}). This version was never sent.", e.status, if e.code.is_empty() { e.receipt.clone().unwrap_or_default() } else { e.code.clone() }),
                    None => "Never sent. Making something does not publish it.".into(),
                };
                Ok(line("local", "Local only".into(), detail))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(kind: &str, hash: &str) -> Asset {
        Asset { kind: kind.into(), id: "c1".into(), label: "Ash".into(), hash: hash.into(), parents: vec![] }
    }
    fn refused() -> Outcome {
        Outcome { status: Status::Refused, wire_kind: "character".into(), http: 400, code: "unknown_kind".into(), words: "kind gate closed".into(), receipt: None, deposit_hash: None, content_hash: None, payload_hash: None, creator_verified: None, duplicate: false, node_version: None, raw: "{}".into(), sent: serde_json::json!({}) }
    }

    #[test]
    fn the_line_has_four_states() {
        let l = Ledger::memory();
        assert_eq!(l.line(false, "character", "c1", "sha256:a").unwrap().state, "notchecked");
        assert_eq!(l.line(true, "character", "c1", "sha256:a").unwrap().state, "local");
        l.record(&asset("character", "sha256:a"), &refused(), "http://127.0.0.1:1", "t").unwrap();
        let r = l.line(true, "character", "c1", "sha256:a").unwrap();
        assert_eq!((r.state, r.code.as_deref()), ("refused", Some("unknown_kind")));
        assert!(r.text.starts_with("Refused: unknown_kind — kind gate closed"));
        // another version of the same asset is local, and says an earlier one was tried
        let n = l.line(true, "character", "c1", "sha256:b").unwrap();
        assert_eq!(n.state, "local");
        assert!(n.detail.contains("earlier version was tried"));
        let mut dep = refused();
        dep.status = Status::Deposited;
        dep.code.clear();
        dep.words.clear();
        dep.receipt = Some("rcpt:0123456789abcdef".into());
        dep.creator_verified = Some(true);
        l.record(&asset("character", "sha256:b"), &dep, "http://127.0.0.1:1", "t").unwrap();
        let d = l.line(true, "character", "c1", "sha256:b").unwrap();
        assert_eq!(d.state, "deposited");
        assert!(d.text.contains("verified") && d.text.contains("rcpt:0123456789"));
        l.record_unreachable(&asset("character", "sha256:c"), "character", "No Seams node answered", "http://127.0.0.1:1", "t").unwrap();
        assert_eq!(l.line(true, "character", "c1", "sha256:c").unwrap().state, "notchecked");
    }
}
