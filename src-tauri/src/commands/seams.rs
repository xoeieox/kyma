//! Seams commands (Final VM Run slice 7): the host side of the Seams plugin.
//! It gathers what Kyma holds for an asset (a card's version, a bundle's
//! manifest, a world's version, a session's digest), hands the plugin plain
//! data, and writes what the node answered into the plugin's ledger. The
//! screens call these and nothing else; no Seams logic lives in them.
//!
//! Every entry point has an `_in` form that takes the state and a connection,
//! so the scenario runner drives the same code the screens do.

use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::library::LibraryState;
use crate::plugins::seams::ident::{self, Identity};
use crate::plugins::seams::ledger::{Asset, Ledger, Line, Row, UseRow};
use crate::plugins::seams::lineage::{self, KymaStep, View};
use crate::plugins::seams::node::{self, NodeOne};
use crate::plugins::seams::{Candidate, Compat, Hello, Outcome, Public, Seams, SeamsError, Use};

/// Where the plugin keeps its files (`<app data>/seams`): the identity, the ledger.
pub struct SeamsState {
    pub dir: PathBuf,
}

/// The node-one default (`node server.mjs` on loopback).
pub const DEFAULT_NODE: &str = "http://127.0.0.1:8080";

pub(crate) fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub(crate) fn local(e: impl std::fmt::Display) -> SeamsError {
    SeamsError::new("local", e.to_string())
}

/// The node address: the setting, else `KYMA_SEAMS_NODE_URL`, else node-one's own default.
pub fn node_url(conn: &Connection) -> String {
    let defs = crate::content::defs();
    let set = crate::registry::find(&defs, "seams.node_url").ok().map(|d| crate::registry::resolve(conn, d, &crate::registry::Ctx::app()).value).unwrap_or_default();
    if !set.trim().is_empty() {
        return set.trim().to_string();
    }
    match std::env::var("KYMA_SEAMS_NODE_URL") {
        Ok(u) if !u.trim().is_empty() => u.trim().to_string(),
        _ => DEFAULT_NODE.to_string(),
    }
}

fn url_of(lib: &LibraryState) -> Result<String, SeamsError> {
    let conn = lib.db.lock().map_err(local)?;
    Ok(node_url(&conn))
}

fn setting_on(conn: &Connection, id: &str) -> bool {
    let defs = crate::content::defs();
    crate::registry::find(&defs, id).ok().map(|d| crate::registry::resolve(conn, d, &crate::registry::Ctx::app()).value == "on").unwrap_or(false)
}

pub fn auto_wrap_on(conn: &Connection) -> bool {
    setting_on(conn, "seams.auto_wrap")
}

pub(crate) fn ledger(st: &SeamsState) -> Result<Ledger, SeamsError> {
    Ledger::open(&st.dir).map_err(local)
}

pub(crate) fn identity(st: &SeamsState) -> Result<Option<Identity>, SeamsError> {
    Identity::load(&st.dir).map_err(local)
}

pub(crate) fn need_identity(st: &SeamsState) -> Result<Identity, SeamsError> {
    identity(st)?.ok_or_else(|| SeamsError::new("no-identity", "Set up your Seams account first (Settings, Account): Kyma signs what it deposits, and there is no key yet."))
}

/// The backend, after a hello that pins the wire. A major mismatch refuses here, so no Seams feature runs against it.
pub(crate) fn backend(url: &str) -> Result<(NodeOne, Hello), SeamsError> {
    let n = NodeOne::new(url)?;
    let h = n.hello()?;
    if let Compat::Refused { note } = &h.compat {
        return Err(SeamsError::new("incompatible", note.clone()));
    }
    Ok((n, h))
}

// ---- the account ----

#[derive(Debug, Clone, Serialize)]
pub struct Status_ {
    pub identity: Option<Public>,
    pub node_url: String,
    pub hello: Option<Hello>,
    /// Why the node could not be asked, when it could not.
    pub problem: Option<SeamsError>,
    /// Newest registration attempt for this key.
    pub registered: Option<Row>,
    pub auto_wrap: bool,
    pub wire_pin: String,
}

pub fn status_in(st: &SeamsState, conn: &Connection) -> Result<Status_, SeamsError> {
    let id = identity(st)?;
    let (hello, problem) = match NodeOne::new(&node_url(conn)).and_then(|n| n.hello()) {
        Ok(h) => (Some(h), None),
        Err(e) => (None, Some(e)),
    };
    let registered = match &id {
        Some(i) => ledger(st)?.latest("identity", &ident::fingerprint(&i.node_key), &i.node_key).map_err(local)?,
        None => None,
    };
    Ok(Status_ { identity: id.as_ref().map(|i| i.public(&st.dir)), node_url: node_url(conn), hello, problem, registered, auto_wrap: auto_wrap_on(conn), wire_pin: format!("seams-wire/{}.x", crate::plugins::seams::WIRE_PIN_MAJOR) })
}

pub fn mint_in(st: &SeamsState, name: &str) -> Result<Public, SeamsError> {
    let id = Identity::mint(&st.dir, name, &now()).map_err(local)?;
    Ok(id.public(&st.dir))
}

pub fn rename_in(st: &SeamsState, name: &str) -> Result<Public, SeamsError> {
    let mut id = need_identity(st)?;
    id.set_name(&st.dir, name).map_err(local)?;
    Ok(id.public(&st.dir))
}

fn identity_asset(id: &Identity) -> Asset {
    Asset { kind: "identity".into(), id: ident::fingerprint(&id.node_key), label: id.display_name.clone(), hash: id.node_key.clone(), parents: vec![] }
}

pub fn register_in(st: &SeamsState, url: &str) -> Result<Outcome, SeamsError> {
    let id = need_identity(st)?;
    let lg = ledger(st)?;
    let a = identity_asset(&id);
    let (n, _) = match backend(url) {
        Ok(b) => b,
        Err(e) => {
            if e.code == "unreachable" {
                lg.record_unreachable(&a, "node-key", &e.words, url, &now()).map_err(local)?;
            }
            return Err(e);
        }
    };
    let o = n.register_key(&id)?;
    lg.record(&a, &o, n.base(), &now()).map_err(local)?;
    Ok(o)
}

pub fn backup_in(st: &SeamsState, path: &str) -> Result<String, SeamsError> {
    let id = need_identity(st)?;
    id.backup_to(std::path::Path::new(path)).map(|p| p.display().to_string()).map_err(local)
}

pub fn import_in(st: &SeamsState, path: &str, replace: bool) -> Result<Public, SeamsError> {
    Identity::import_from(&st.dir, std::path::Path::new(path), replace).map(|i| i.public(&st.dir)).map_err(local)
}

// ---- gathering what Kyma holds ----

pub struct Gathered {
    pub asset: Asset,
    pub candidate: Candidate,
}

pub(crate) fn hash_with_prefix(h: &str) -> String {
    if h.starts_with("sha256:") {
        h.to_string()
    } else {
        format!("sha256:{h}")
    }
}

pub(crate) fn candidate(kind: &str, id: &str, content: Vec<u8>, parents: Vec<String>, origin: &str, session: Option<&str>, hash: &str) -> Candidate {
    Candidate {
        kind: kind.into(),
        content,
        derivation: if parents.is_empty() { "original".into() } else { "fork".into() },
        parents,
        origin: origin.into(),
        session_ref: session.map(String::from),
        id: format!("kyma:{kind}:{id}:{}", hash.trim_start_matches("sha256:").chars().take(16).collect::<String>()),
    }
}

/// What one character version is, as one document: the card as stored, what Kyma keeps beside it
/// (tagline, history, limits, ties, uses, provenance) and its card details. `character.source_sha256`
/// is NOT a version's identity (an edit made in Kyma copies it from the version before), so the hash
/// Kyma sends as a version's own is the hash of this document. The portrait's bytes are not in it.
pub fn character_doc(conn: &Connection, id: &str) -> Result<(String, Vec<u8>, String), SeamsError> {
    use serde_json::{json, Value};
    let (name, card): (String, String) = conn.query_row("SELECT name, card_json FROM character WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(local)?.ok_or_else(|| local("No such character."))?;
    let parse = |t: &str| serde_json::from_str::<Value>(t).unwrap_or(Value::String(t.to_string()));
    let kyma: Value = conn
        .query_row("SELECT tagline, history, limits, author_limits, ties, uses, provenance FROM character_kyma WHERE character_id = ?1", [id], |r| {
            Ok(json!({"tagline": r.get::<_, String>(0)?, "history": r.get::<_, String>(1)?, "limits": parse(&r.get::<_, String>(2)?), "author_limits": parse(&r.get::<_, String>(3)?), "ties": parse(&r.get::<_, String>(4)?), "uses": parse(&r.get::<_, String>(5)?), "provenance": parse(&r.get::<_, String>(6)?)}))
        })
        .optional()
        .map_err(local)?
        .unwrap_or(Value::Null);
    let details: Value = conn.query_row("SELECT details FROM character_detail WHERE character_id = ?1", [id], |r| r.get::<_, String>(0)).optional().map_err(local)?.map(|t| parse(&t)).unwrap_or(Value::Null);
    let doc = json!({"v": 1, "of": "kyma-character-version", "card": parse(&card), "kyma": kyma, "details": details});
    let bytes = crate::plugins::seams::canon::canon(&doc).into_bytes();
    let hash = crate::plugins::seams::sha256_hex(&bytes);
    Ok((name, bytes, hash))
}

/// A character version: its version document, its parent version's hash as the one parent.
pub fn character_gather(conn: &Connection, id: &str) -> Result<Gathered, SeamsError> {
    let (name, bytes, hash) = character_doc(conn, id)?;
    let lin = crate::lineage::Lineage::load(conn).map_err(local)?;
    let chain = lin.chain(id);
    let parents: Vec<String> = match chain.get(1) {
        Some(p) => vec![character_doc(conn, p)?.2],
        None => vec![],
    };
    Ok(Gathered { asset: Asset { kind: "character".into(), id: id.into(), label: name, hash: hash.clone(), parents: parents.clone() }, candidate: candidate("character", id, bytes, parents, "authored", None, &hash) })
}

/// A bundle by its manifest (an installed bundle or a running copy).
pub fn bundle_gather(id: &str, m: &crate::bundles::Manifest) -> Gathered {
    let hash = hash_with_prefix(&m.hash());
    let parents: Vec<String> = m.parent.iter().map(|p| hash_with_prefix(&p.hash)).collect();
    Gathered { asset: Asset { kind: "bundle".into(), id: id.into(), label: format!("{} {}", m.name, m.version), hash: hash.clone(), parents: parents.clone() }, candidate: candidate("bundle", id, m.to_text().into_bytes(), parents, "authored", None, &hash) }
}

/// A world's newest version: its body as kept, its previous version's hash as the one parent.
pub fn world_gather(conn: &Connection, id: &str) -> Result<Gathered, SeamsError> {
    let (hash, parent, body, name): (String, Option<String>, String, String) = conn
        .query_row(
            "SELECT v.hash, v.parent_hash, v.body_json, COALESCE(w.name, '') FROM world_version v LEFT JOIN world w ON w.id = v.world_id WHERE v.world_id = ?1 ORDER BY v.seq DESC LIMIT 1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(local)?
        .ok_or_else(|| local("This world has no saved version yet."))?;
    let hash = hash_with_prefix(&hash);
    let parents: Vec<String> = parent.filter(|p| !p.is_empty()).map(|p| hash_with_prefix(&p)).into_iter().collect();
    Ok(Gathered { asset: Asset { kind: "world".into(), id: id.into(), label: name, hash: hash.clone(), parents: parents.clone() }, candidate: candidate("world", id, body.into_bytes(), parents, "authored", None, &hash) })
}

/// What the node's text field takes, with a margin (it cleans text and caps it at 8000 characters).
const SESSION_CHARS: usize = 7500;

/// A session: the full digest when it fits what the node takes, else a wrap record that names the digest by its hash.
/// Both go out as `session-log`; the form is kept in the asset's label so nothing about it is hidden.
pub fn session_gather(conn: &Connection, id: &str) -> Result<Gathered, SeamsError> {
    let d = crate::digest::build(conn, crate::mods::ALL, id, &crate::digest::Ask { shape: crate::digest::Shape::Full, witness: None, include_gated: false }).map_err(local)?;
    let s = crate::chat::get_session(conn, id).map_err(local)?;
    let hash = format!("sha256:{}", d.sha256);
    let (form, content) = if d.json.chars().count() <= SESSION_CHARS {
        ("digest", d.json.clone().into_bytes())
    } else {
        let names: Vec<String> = s.cast.iter().map(|c| c.name.clone()).collect();
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM chat_message WHERE session_id = ?1", [id], |r| r.get(0)).unwrap_or(0);
        let wrap = serde_json::json!({"form": "wrap", "session": id, "title": s.title, "cast": names, "lines": n, "digest_sha256": hash, "digest_chars": d.json.chars().count()});
        ("wrap", crate::plugins::seams::canon::canon(&wrap).into_bytes())
    };
    Ok(Gathered { asset: Asset { kind: "session".into(), id: id.into(), label: format!("{} ({form})", s.title), hash: hash.clone(), parents: vec![] }, candidate: candidate("session-log", id, content, vec![], "played", Some(&format!("session:{id}")), &hash) })
}

// ---- emit ----

/// Send a gathered asset and keep the node's answer verbatim, whatever it is.
pub fn emit_in(st: &SeamsState, url: &str, g: &Gathered) -> Result<Outcome, SeamsError> {
    let id = need_identity(st)?;
    let lg = ledger(st)?;
    let (n, _) = match backend(url) {
        Ok(b) => b,
        Err(e) => {
            if e.code == "unreachable" {
                lg.record_unreachable(&g.asset, &g.candidate.kind, &e.words, url, &now()).map_err(local)?;
            }
            return Err(e);
        }
    };
    let o = n.emit(&id, &g.candidate)?;
    lg.record(&g.asset, &o, n.base(), &now()).map_err(local)?;
    Ok(o)
}

#[cfg(test)]
pub fn emit_session_in(st: &SeamsState, conn: &Connection, session_id: &str) -> Result<Outcome, SeamsError> {
    emit_in(st, &node_url(conn), &session_gather(conn, session_id)?)
}

/// `kind` is character | bundle | world | session; for a bundle `id` is `<name>@<version>` of an installed bundle or `copy:<id>`.
#[cfg(test)]
pub fn emit_asset_in(st: &SeamsState, conn: &Connection, bundles_dir: Option<&std::path::Path>, kind: &str, id: &str) -> Result<Outcome, SeamsError> {
    let g = gather_for_emit(conn, bundles_dir, kind, id)?;
    emit_in(st, &node_url(conn), &g)
}

pub(crate) fn installed_manifest(dir: &std::path::Path, key: &str) -> Option<crate::bundles::Manifest> {
    let (name, version) = key.rsplit_once('@')?;
    let (found, _) = crate::bundles::installed(dir, crate::content::builtin_bundles());
    found.into_iter().map(|i| i.manifest).find(|m| m.name == name && m.version == version)
}

/// Gathering for a send may cut a world's version first (accepted content that changed since the last one).
pub fn gather_for_emit(conn: &Connection, bundles_dir: Option<&std::path::Path>, kind: &str, id: &str) -> Result<Gathered, SeamsError> {
    if kind == "world" {
        crate::world::snapshot(conn, id).map_err(local)?;
    }
    gather(conn, bundles_dir, kind, id)
}

pub fn gather(conn: &Connection, bundles_dir: Option<&std::path::Path>, kind: &str, id: &str) -> Result<Gathered, SeamsError> {
    match kind {
        "character" => character_gather(conn, id),
        "world" => world_gather(conn, id),
        "session" => session_gather(conn, id),
        "bundle" => {
            if let Some(copy) = id.strip_prefix("copy:") {
                let c = crate::bundles::get_copy(conn, copy).ok_or_else(|| local("No such running bundle."))?;
                Ok(bundle_gather(id, &crate::bundles::current(conn, &c)))
            } else {
                let dir = bundles_dir.ok_or_else(|| local("The bundles folder is not known here."))?;
                let m = installed_manifest(dir, id).ok_or_else(|| local("No such bundle."))?;
                Ok(bundle_gather(id, &m))
            }
        }
        k => Err(local(format!("Kyma has no {k} to deposit."))),
    }
}

// ---- the provenance line ----

#[derive(Debug, Clone, Deserialize)]
pub struct Ask_ {
    pub kind: String,
    pub id: String,
}

pub fn lines_in(st: &SeamsState, conn: &Connection, bundles_dir: Option<&std::path::Path>, items: &[Ask_]) -> Result<Vec<Line>, SeamsError> {
    let lg = ledger(st)?;
    let ready = identity(st)?.is_some();
    items
        .iter()
        .map(|a| {
            let line = match if lg.rows_for(&a.kind, &a.id).map(|r| r.is_empty()).unwrap_or(true) { Err(local("nothing sent yet")) } else { gather(conn, bundles_dir, &a.kind, &a.id) } {
                Ok(g) => lg.line(ready, &g.asset.kind, &g.asset.id, &g.asset.hash).map_err(local),
                // nothing was ever sent for it (so no hash is worked out: a list of sessions stays cheap), or it cannot be
                // gathered now (a world with no version): the ledger says what it knows, else it is local
                Err(_) => lg.line(ready, &a.kind, &a.id, "").map_err(local),
            };
            line.map(|mut l| {
                // slice 8: a copy taken from the node says where it came from
                l.taken = super::community::taken_words(st, conn, bundles_dir, &a.kind, &a.id);
                l
            })
        })
        .collect()
}

// ---- lineage ----

pub fn chain_of(conn: &Connection, bundles_dir: Option<&std::path::Path>, kind: &str, id: &str) -> Result<(String, Vec<KymaStep>), SeamsError> {
    match kind {
        "character" => {
            let lin = crate::lineage::Lineage::load(conn).map_err(local)?;
            let root = lin.root(id);
            // Merge the chains of every active row sharing the root, deduped by
            // id: a fork's sibling never appears in a single upward walk, and
            // the route keys steps by id (a duplicate id breaks the keyed each).
            let mut ids: Vec<String> = Vec::new();
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            let actives: Vec<String> = conn
                .prepare("SELECT id FROM character WHERE status = 'active'")
                .map_err(local)?
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(local)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(local)?;
            for a in actives {
                if lin.root(&a) != root {
                    continue;
                }
                for v in lin.chain(&a) {
                    if seen.insert(v.clone()) {
                        ids.push(v);
                    }
                }
            }
            // A family with no active row (all set aside or out of the way) falls
            // back to the walked chain of the id itself, so the page still shows it.
            if ids.is_empty() {
                for v in lin.chain(id) {
                    if seen.insert(v.clone()) {
                        ids.push(v);
                    }
                }
            }
            // One step per row: parent_hash from each row's REAL parent_id hash
            // (positional parentage is wrong at a branch point), and current per
            // the row's own active status (both "in use" chips are honest for an
            // A/B pair).
            let mut steps: Vec<KymaStep> = Vec::new();
            for v in &ids {
                let (at, ver, parent, status): (String, String, Option<String>, String) = conn
                    .query_row("SELECT created_at, character_version, parent_id, status FROM character WHERE id = ?1", [v], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                    .map_err(local)?;
                let (name, _, hash) = character_doc(conn, v)?;
                let parent_hash = match parent {
                    Some(p) => Some(character_doc(conn, &p).map(|d| d.2).map_err(local)?),
                    None => None,
                };
                steps.push(KymaStep {
                    id: v.clone(),
                    label: format!("{}{}", name, if ver.is_empty() { String::new() } else { format!(" {ver}") }),
                    hash,
                    parent_hash,
                    at: at.clone(),
                    current: status == "active",
                });
            }
            // Newest first.
            steps.sort_by(|a, b| b.at.cmp(&a.at));
            let title = steps.first().map(|s| s.label.clone()).unwrap_or_default();
            Ok((title, steps))
        }
        "world" => {
            let w = crate::world::get(conn, id).map_err(local)?;
            let mut vs = crate::world::versions(conn, id).map_err(local)?;
            vs.reverse();
            let n = vs.len();
            let out = vs
                .into_iter()
                .enumerate()
                .map(|(i, v)| KymaStep { id: format!("{id}#{}", v.seq), label: format!("{} v{}", w.name, v.seq), hash: hash_with_prefix(&v.hash), parent_hash: v.parent_hash.filter(|p| !p.is_empty()).map(|p| hash_with_prefix(&p)), at: v.created_at, current: i == 0 })
                .collect::<Vec<_>>();
            let _ = n;
            Ok((w.name, out))
        }
        "bundle" => {
            let g = gather(conn, bundles_dir, "bundle", id)?;
            let m = if let Some(copy) = id.strip_prefix("copy:") {
                let c = crate::bundles::get_copy(conn, copy).ok_or_else(|| local("No such running bundle."))?;
                crate::bundles::current(conn, &c)
            } else {
                installed_manifest(bundles_dir.ok_or_else(|| local("no bundles folder"))?, id).ok_or_else(|| local("No such bundle."))?
            };
            let mut out = vec![KymaStep { id: id.into(), label: format!("{} {}", m.name, m.version), hash: g.asset.hash.clone(), parent_hash: g.asset.parents.first().cloned(), at: String::new(), current: true }];
            if let Some(p) = &m.parent {
                // The parent's own manifest may be installed; if not, Kyma knows it only by name, version and hash.
                out.push(KymaStep { id: format!("{}@{}", p.name, p.version), label: format!("{} {}", p.name, p.version), hash: hash_with_prefix(&p.hash), parent_hash: None, at: String::new(), current: false });
            }
            Ok((format!("{} {}", m.name, m.version), out))
        }
        "session" => {
            let g = session_gather(conn, id)?;
            Ok((g.asset.label.clone(), vec![KymaStep { id: id.into(), label: g.asset.label, hash: g.asset.hash, parent_hash: None, at: String::new(), current: true }]))
        }
        k => Err(local(format!("Kyma has no lineage for a {k}."))),
    }
}

#[cfg(test)]
pub fn lineage_in(st: &SeamsState, conn: &Connection, bundles_dir: Option<&std::path::Path>, kind: &str, id: &str) -> Result<View, SeamsError> {
    let (title, chain) = chain_of(conn, bundles_dir, kind, id)?;
    lineage_finish(st, &node_url(conn), kind, id, title, chain)
}

/// The part that asks the node: no library lock is held while it does.
pub fn lineage_finish(st: &SeamsState, url: &str, kind: &str, id: &str, title: String, chain: Vec<KymaStep>) -> Result<View, SeamsError> {
    let lg = ledger(st)?;
    // The ledger keys a character/world by its asset id, not by a step id: collect rows for the asset and its steps.
    let mut rows: Vec<Row> = lg.rows_for(kind, id).map_err(local)?;
    if kind == "character" {
        for s in &chain {
            rows.extend(lg.rows_for(kind, &s.id).map_err(local)?);
        }
    }
    rows.sort_by_key(|r| r.id);
    rows.dedup_by_key(|r| r.id);
    let mine = identity(st)?.map(|i| i.node_key);
    let export = NodeOne::new(url).and_then(|n| n.export());
    Ok(lineage::build(kind, id, &title, chain, &rows, export.as_ref().map_err(|e| e.words.clone()), mine.as_deref()))
}

// ---- asking before use ----

pub fn check_use_in(st: &SeamsState, url: &str, work: &str, label: &str, capability: &str) -> Result<Use, SeamsError> {
    let (n, _) = backend(url)?;
    let u = n.check_use(work, capability)?;
    ledger(st)?.record_use(work, label, &u, &now()).map_err(local)?;
    Ok(u)
}

// ---- the log and the raw answers ----

#[derive(Debug, Clone, Serialize)]
pub struct Log {
    pub emits: Vec<Row>,
    pub uses: Vec<UseRow>,
}

pub fn log_in(st: &SeamsState) -> Result<Log, SeamsError> {
    let lg = ledger(st)?;
    Ok(Log { emits: lg.all(60).map_err(local)?, uses: lg.uses(30).map_err(local)? })
}

pub fn raw_in(st: &SeamsState, id: i64) -> Result<(String, String), SeamsError> {
    ledger(st)?.raw(id).map_err(local)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Rechecked {
    pub entries: usize,
    pub signed: usize,
    pub verified_here: usize,
    pub failed: Vec<u64>,
    pub node_said_verified: usize,
}

/// Re-check every exported signature with Kyma's own crypto.
pub fn recheck_in(url: &str) -> Result<Rechecked, SeamsError> {
    let n = NodeOne::new(url)?;
    let x = n.export()?;
    let mut r = Rechecked { entries: x.entries.len(), signed: 0, verified_here: 0, failed: vec![], node_said_verified: x.entries.iter().filter(|h| h.creator_verified).count() };
    for h in &x.entries {
        if h.sig_b64.is_some() {
            r.signed += 1;
            match node::recheck(h) {
                Ok(true) => r.verified_here += 1,
                _ => r.failed.push(h.v),
            }
        }
    }
    Ok(r)
}

// ---- Tauri commands ----

#[tauri::command]
pub fn seams_status(st: tauri::State<'_, SeamsState>, lib: tauri::State<'_, LibraryState>) -> Result<Status_, SeamsError> {
    let conn = lib.db.lock().map_err(local)?;
    status_in(&st, &conn)
}

#[tauri::command]
pub fn seams_mint(name: String, st: tauri::State<'_, SeamsState>) -> Result<Public, SeamsError> {
    mint_in(&st, &name)
}

#[tauri::command]
pub fn seams_rename(name: String, st: tauri::State<'_, SeamsState>) -> Result<Public, SeamsError> {
    rename_in(&st, &name)
}

#[tauri::command]
pub async fn seams_register(st: tauri::State<'_, SeamsState>, lib: tauri::State<'_, LibraryState>) -> Result<Outcome, SeamsError> {
    let url = url_of(&lib)?;
    register_in(&st, &url)
}

#[tauri::command]
pub fn seams_backup(path: String, st: tauri::State<'_, SeamsState>) -> Result<String, SeamsError> {
    backup_in(&st, &path)
}

#[tauri::command]
pub fn seams_import(path: String, replace: bool, st: tauri::State<'_, SeamsState>) -> Result<Public, SeamsError> {
    import_in(&st, &path, replace)
}

pub(crate) fn packs_dir(app: &tauri::AppHandle, conn: &Connection) -> Option<PathBuf> {
    use tauri::Manager;
    let data = app.path().app_data_dir().ok()?;
    Some(super::body::packs_dir(conn, &data))
}

#[tauri::command]
pub async fn seams_emit(kind: String, id: String, app: tauri::AppHandle, st: tauri::State<'_, SeamsState>, lib: tauri::State<'_, LibraryState>) -> Result<Outcome, SeamsError> {
    let (g, url) = {
        let conn = lib.db.lock().map_err(local)?;
        let dir = packs_dir(&app, &conn);
        (gather_for_emit(&conn, dir.as_deref(), &kind, &id)?, node_url(&conn))
    };
    emit_in(&st, &url, &g)
}

#[tauri::command]
pub fn seams_lines(items: Vec<Ask_>, app: tauri::AppHandle, st: tauri::State<'_, SeamsState>, lib: tauri::State<'_, LibraryState>) -> Result<Vec<Line>, SeamsError> {
    let conn = lib.db.lock().map_err(local)?;
    let dir = packs_dir(&app, &conn);
    lines_in(&st, &conn, dir.as_deref(), &items)
}

#[tauri::command]
pub async fn seams_lineage(kind: String, id: String, app: tauri::AppHandle, st: tauri::State<'_, SeamsState>, lib: tauri::State<'_, LibraryState>) -> Result<View, SeamsError> {
    let (title, chain, url) = {
        let conn = lib.db.lock().map_err(local)?;
        let dir = packs_dir(&app, &conn);
        let (t, c) = chain_of(&conn, dir.as_deref(), &kind, &id)?;
        (t, c, node_url(&conn))
    };
    lineage_finish(&st, &url, &kind, &id, title, chain)
}

#[tauri::command]
pub async fn seams_check_use(work: String, label: String, capability: String, st: tauri::State<'_, SeamsState>, lib: tauri::State<'_, LibraryState>) -> Result<Use, SeamsError> {
    let url = url_of(&lib)?;
    check_use_in(&st, &url, &work, &label, &capability)
}

#[tauri::command]
pub fn seams_log(st: tauri::State<'_, SeamsState>) -> Result<Log, SeamsError> {
    log_in(&st)
}

#[tauri::command]
pub fn seams_raw(id: i64, st: tauri::State<'_, SeamsState>) -> Result<(String, String), SeamsError> {
    raw_in(&st, id)
}

#[tauri::command]
pub async fn seams_recheck(lib: tauri::State<'_, LibraryState>) -> Result<Rechecked, SeamsError> {
    let url = url_of(&lib)?;
    recheck_in(&url)
}

