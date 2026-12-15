//! Community commands (Final VM Run slice 8): share a bundle, a character or a world to the
//! Seams node, see what others shared, take a copy, and publish a changed version of a work
//! that was taken. The host side only: it gathers what Kyma holds, hands the plugin plain data
//! (`plugins/seams/share.rs`, `community.rs`), and writes what the node answered into the
//! plugin's ledger. The three hook points (`plugins/seams/hooks.rs`) sit where the machine
//! side will put consent: Kyma passes each verdict through unchanged and logs it.
//!
//! The reading of a verdict is the one from slice 7 (D-346): permitted goes, denied stops,
//! undeclared stops unless it is `view`. So against a node that cannot answer, a take (a view)
//! goes and a fork stops, with the node's own words shown. Nothing is relabelled to get past a
//! gate, and a refusal is shown as it came.
//!
//! Every step is a plain function over `(SeamsState, Connection, ...)`; the Tauri commands at
//! the bottom call the same ones and never hold the library lock while the node is asked.

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use super::seams::{candidate, character_doc, emit_in, gather, gather_for_emit, hash_with_prefix, installed_manifest, ledger, local, need_identity, node_url, now, Gathered};
use crate::library::LibraryState;
use crate::packs::Listed;
use crate::plugins::seams::community::{self, Community, Listing};
use crate::plugins::seams::hooks::{self, Call, Pass, Point};
use crate::plugins::seams::ledger::{Asset, Ledger, Taken};
use crate::plugins::seams::node::{self, NodeOne};
use crate::plugins::seams::share::{self, Delta, Work};
use crate::plugins::seams::{Candidate, Outcome, Seams, SeamsError, Status, Use};

use super::seams::SeamsState;

// ------------------------------------------------------------------ what can be shared

/// A work ready to send, with what it came from.
pub struct Prepared {
    pub g: Gathered,
    pub work: Work,
    /// The work this one is a changed copy of, when it was taken from the node.
    pub base: Option<Taken>,
    pub delta: Option<Delta>,
}

fn session_after(conn: &Connection, sql: &str, p: &[&dyn rusqlite::ToSql]) -> Option<String> {
    conn.query_row(sql, p, |r| r.get::<_, String>(0)).ok()
}

/// Did a session play this taken work after it was taken? `played` plus the session, else `authored`.
fn how_changed(conn: &Connection, kind: &str, id: &str, copy: Option<&str>, taken_at: &str) -> (String, Option<String>) {
    let session = match kind {
        "character" => crate::chat::sessions_with(conn, &[id.to_string()], false).ok().and_then(|v| v.into_iter().filter(|s| s.updated_at.as_str() > taken_at).max_by(|a, b| a.updated_at.cmp(&b.updated_at))).map(|s| s.id),
        "world" => session_after(conn, "SELECT session_id FROM world_binding WHERE world_id = ?1 AND bound_at > ?2 ORDER BY bound_at DESC LIMIT 1", &[&id, &taken_at]),
        "bundle" => copy.and_then(|c| session_after(conn, "SELECT substr(key, 16) FROM kyma_setting WHERE key LIKE 'session.bundle.%' AND value = ?1 LIMIT 1", &[&c])),
        _ => None,
    };
    match session {
        Some(s) => ("played".into(), Some(format!("session:{s}"))),
        None => ("authored".into(), None),
    }
}

fn json_of(bytes: &[u8]) -> Result<Value, SeamsError> {
    serde_json::from_slice(bytes).map_err(local)
}

/// Work out what sharing `kind`/`id` would send. A bundle is read with its folder; the packs list says which folder packs it carries.
pub fn prepare(st: &SeamsState, conn: &Connection, dir: &Path, packs: &[Listed], kind: &str, id: &str) -> Result<Prepared, SeamsError> {
    let lg = ledger(st)?;
    let (name, label, hash, parents, body, base, copy): (String, String, String, Vec<String>, Value, Option<Taken>, Option<String>) = match kind {
        "character" => {
            let (name, bytes, hash) = character_doc(conn, id)?;
            let g = gather(conn, Some(dir), "character", id)?;
            let root = crate::lineage::Lineage::load(conn).map_err(local)?.root(id);
            let base = lg.taken_for("character", &root).map_err(local)?;
            (name.clone(), g.asset.label.clone(), hash, g.asset.parents.clone(), json_of(&bytes)?, base, None)
        }
        "world" => {
            let g = gather_for_emit(conn, Some(dir), "world", id)?;
            let base = lg.taken_for("world", id).map_err(local)?;
            (g.asset.label.clone(), g.asset.label.clone(), g.asset.hash.clone(), g.asset.parents.clone(), json_of(&g.candidate.content)?, base, None)
        }
        "bundle" => {
            let (m, source_dir, copy, origin) = if let Some(c) = id.strip_prefix("copy:") {
                let a = crate::bundles::get_copy(conn, c).ok_or_else(|| local("No such running bundle."))?;
                let m = crate::bundles::current(conn, &a);
                let (all, _) = crate::bundles::installed(dir, crate::content::builtin_bundles());
                let src = a.origin.as_ref().and_then(|o| all.iter().find(|i| i.manifest.name == o.name).and_then(|i| i.dir.clone()));
                (m, src, Some(c.to_string()), a.origin.clone())
            } else {
                let m = installed_manifest(dir, id).ok_or_else(|| local("No such bundle."))?;
                let (all, _) = crate::bundles::installed(dir, crate::content::builtin_bundles());
                let src = all.iter().find(|i| i.manifest.name == m.name && i.manifest.version == m.version).and_then(|i| i.dir.clone());
                (m, src, None, None)
            };
            let hash = hash_with_prefix(&m.hash());
            let base = bundle_base(&lg, dir, &m, origin.as_ref().map(|o| hash_with_prefix(&o.hash)))?;
            let tmp = std::env::temp_dir().join(format!("kyma-share-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&tmp).map_err(local)?;
            let out = crate::bundles::export(&m, source_dir.as_deref(), dir, packs, &tmp).map_err(local);
            let body = out.and_then(|folder| share::bundle_body(&serde_json::to_value(&m).map_err(local)?, &folder).map_err(local));
            let _ = std::fs::remove_dir_all(&tmp);
            let parents: Vec<String> = m.parent.iter().map(|p| hash_with_prefix(&p.hash)).collect();
            (m.name.clone(), format!("{} {}", m.name, m.version), hash, parents, body?, base, copy)
        }
        k => return Err(local(format!("Kyma shares characters, worlds and bundles, not a {k}."))),
    };

    let (parents, delta, origin, session_ref) = match &base {
        Some(t) => {
            if hash == t.local_hash || hash == t.base_hash {
                return Err(SeamsError::new("unchanged", format!("{label} is still the version you took from {}. Nothing has changed, so there is nothing to publish.", t.creator_name)));
            }
            let (origin, session) = how_changed(conn, kind, if kind == "character" { id } else { &t.local_ref }, copy.as_deref(), &t.at);
            (vec![t.base_hash.clone()], Some(share::delta(&t.base_body, &body, &t.base_hash)), origin, session)
        }
        None => (parents, None, "authored".to_string(), None),
    };
    let work = Work { kind: kind.into(), name, label: label.clone(), kyma_hash: hash.clone(), parents: parents.clone(), origin: origin.clone(), session_ref: session_ref.clone(), delta: delta.clone(), body };
    let content = share::pack(&work);
    let g = Gathered { asset: Asset { kind: kind.into(), id: id.into(), label, hash: hash.clone(), parents: parents.clone() }, candidate: candidate(kind, id, content, parents, &origin, session_ref.as_deref(), &hash) };
    Ok(Prepared { g, work, base, delta })
}

/// The taken bundle a manifest is a changed copy of: its parent (or an ancestor, through installed bundles), or the bundle a running copy was applied from.
fn bundle_base(lg: &Ledger, dir: &Path, m: &crate::bundles::Manifest, applied_from: Option<String>) -> Result<Option<Taken>, SeamsError> {
    let all = lg.taken_all().map_err(local)?;
    let find = |h: &str| all.iter().find(|t| t.kind == "bundle" && (t.local_hash == h || t.base_hash == h)).cloned();
    if let Some(t) = find(&hash_with_prefix(&m.hash())) {
        return Ok(Some(t));
    }
    if let Some(h) = applied_from.as_deref().and_then(find) {
        return Ok(Some(h));
    }
    let (inst, _) = crate::bundles::installed(dir, crate::content::builtin_bundles());
    let mut up = m.parent.clone();
    for _ in 0..16 {
        let Some(p) = up else { return Ok(None) };
        let h = hash_with_prefix(&p.hash);
        if let Some(t) = find(&h) {
            return Ok(Some(t));
        }
        up = inst.iter().find(|i| hash_with_prefix(&i.manifest.hash()) == h).and_then(|i| i.manifest.parent.clone());
    }
    Ok(None)
}

// ------------------------------------------------------------------ share / publish a fork

#[derive(Debug, Clone, Serialize)]
pub struct ShareOut {
    /// `shared` (the node kept it), `refused` (the node answered no, verbatim in `outcome`), `blocked` (Kyma did not send: the verdict for a fork stopped it).
    pub state: String,
    pub fork: bool,
    pub kind: String,
    pub label: String,
    pub node: String,
    pub origin: String,
    pub session_ref: Option<String>,
    /// What changed from the version taken, in words.
    pub delta: Option<String>,
    pub taken_from: Option<String>,
    pub verdict: Option<Use>,
    pub blocked: Option<String>,
    pub outcome: Option<Outcome>,
}

/// The part that asks the node: hooks, the fork verdict, then the emit. No library lock is held.
pub fn finish_share(st: &SeamsState, url: &str, p: &Prepared) -> Result<ShareOut, SeamsError> {
    let lg = ledger(st)?;
    let (n, h) = super::seams::backend(url)?;
    let node = h.label();
    let (state_fork, taken_from) = (p.base.is_some(), p.base.as_ref().map(|t| format!("{} ({})", t.creator_name, t.fingerprint)));
    let mut out = ShareOut {
        state: "shared".into(),
        fork: state_fork,
        kind: p.g.asset.kind.clone(),
        label: p.g.asset.label.clone(),
        node,
        origin: p.work.origin.clone(),
        session_ref: p.work.session_ref.clone(),
        delta: p.delta.as_ref().map(|d| d.words()),
        taken_from,
        verdict: None,
        blocked: None,
        outcome: None,
    };
    match &p.base {
        Some(t) => {
            let work = if t.content_hash.is_empty() { t.base_hash.as_str() } else { t.content_hash.as_str() };
            let verdict = n.check_use(work, "fork")?;
            lg.record_use(work, &format!("{} (to publish a changed version)", t.name), &verdict, &now()).map_err(local)?;
            let call = Call { point: Point::BeforePublishFork, kind: &p.g.asset.kind, work: &t.base_hash, label: &p.g.asset.label, capability: Some("fork"), note: "" };
            let verdict = hooks::pass(&lg, &call, Some(verdict), &now()).map_err(local)?;
            if let Some(u) = &verdict {
                if !u.allowed {
                    out.state = "blocked".into();
                    out.blocked = Some(format!(
                        "Not sent. Publishing a changed version of {} is a fork, and the node answered {} {} — {}. Kyma reads that as \"not allowed yet\" (only viewing goes without an answer). Your version stays on this machine.",
                        t.name, u.http, u.code, u.words
                    ));
                    out.verdict = verdict;
                    return Ok(out);
                }
            }
            out.verdict = verdict;
        }
        None => {
            let call = Call { point: Point::BeforeShare, kind: &p.g.asset.kind, work: &p.g.asset.hash, label: &p.g.asset.label, capability: None, note: "your own work: Kyma asks the node nothing before sharing it" };
            hooks::pass(&lg, &call, None, &now()).map_err(local)?;
        }
    }
    let o = emit_in(st, url, &p.g)?;
    out.state = if o.status == Status::Deposited { "shared".into() } else { "refused".into() };
    out.outcome = Some(o);
    Ok(out)
}

/// Share (or publish a changed copy of) one thing, start to finish.
#[cfg(test)]
pub fn share_in(st: &SeamsState, conn: &Connection, dir: &Path, packs: &[Listed], kind: &str, id: &str) -> Result<ShareOut, SeamsError> {
    need_identity(st)?;
    let p = prepare(st, conn, dir, packs, kind, id)?;
    finish_share(st, &node_url(conn), &p)
}

// ------------------------------------------------------------------ discover

/// What the node holds that others shared, with this install's own marked and the copies it already took.
pub fn list_in(st: &SeamsState, url: &str) -> Result<Community, SeamsError> {
    let n = NodeOne::new(url)?;
    let h = n.hello()?;
    let x = n.export()?;
    let mine = super::seams::identity(st)?.map(|i| i.node_key);
    let mut c = community::build(&x, mine.as_deref(), &h.label(), h.test_fork.is_some());
    let lg = ledger(st)?;
    let taken = lg.taken_all().map_err(local)?;
    for l in &mut c.works {
        l.taken_here = taken.iter().any(|t| t.base_hash == l.kyma_hash);
    }
    Ok(c)
}

#[derive(Debug, Clone, Serialize)]
pub struct Detail {
    pub listing: Listing,
    /// What is in it, in words, read from the work itself.
    pub summary: Vec<String>,
    /// Kyma's own check of the signature on this deposit: `Some(true)` verified here.
    pub rechecked: Option<bool>,
    pub files: Vec<(String, usize)>,
    pub changes: Vec<share::Change>,
}

fn summary_of(w: &Work) -> Vec<String> {
    let b = &w.body;
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let cut = |t: String| -> String { if t.chars().count() > 240 { format!("{}…", t.chars().take(240).collect::<String>()) } else { t } };
    match w.kind.as_str() {
        "character" => {
            let d = b.pointer("/card/data").cloned().unwrap_or(Value::Null);
            let mut v = vec![format!("A character: {}", s(&d["name"]))];
            if !s(&d["description"]).is_empty() {
                v.push(cut(s(&d["description"])));
            }
            if let Some(t) = b.pointer("/kyma/tagline").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                v.push(format!("Tagline: {t}"));
            }
            v
        }
        "world" => {
            let n = b["entries"].as_array().map(Vec::len).unwrap_or(0);
            vec![format!("A world: {}", s(&b["name"])), cut(format!("Center: {}", s(&b["center"]))), format!("{n} lore entries, {} spokes", b["spokes"].as_array().map(Vec::len).unwrap_or(0))]
        }
        _ => {
            let m = &b["manifest"];
            let list = |k: &str| m[k].as_array().map(|a| a.iter().map(|x| if x.is_string() { s(x) } else { s(&x["name"]) }).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            vec![
                format!("A bundle: {} {}", s(&m["name"]), s(&m["version"])),
                cut(s(&m["description"])),
                format!("Mods: {}", list("mods")),
                format!("Packs: {}", list("packs")),
                format!("{} settings; {} files carried", m["settings"].as_object().map(|o| o.len()).unwrap_or(0), share::file_list(b).len()),
            ]
        }
    }
}

/// Look at one shared work without taking it: nothing is installed and nothing is announced.
pub fn detail_in(st: &SeamsState, url: &str, deposit_hash: &str) -> Result<Detail, SeamsError> {
    let c = list_in(st, url)?;
    let listing = c.works.into_iter().find(|l| l.deposit_hash == deposit_hash).ok_or_else(|| SeamsError::new("not-found", "The node holds no shared work with that deposit hash."))?;
    let x = NodeOne::new(url)?.export()?;
    let held = x.entries.iter().find(|h| h.deposit_hash == deposit_hash).ok_or_else(|| local("The deposit is gone."))?;
    let w = share::unpack(&held.text).map_err(local)?;
    Ok(Detail { summary: summary_of(&w), rechecked: node::recheck(held).ok(), files: share::file_list(&w.body).into_iter().collect(), changes: w.delta.map(|d| d.changes).unwrap_or_default(), listing })
}

// ------------------------------------------------------------------ take

/// A shared work found on the node, read and checked.
pub struct Found {
    pub listing: Listing,
    pub work: Work,
    pub rechecked: Option<bool>,
    pub node: String,
    pub node_url: String,
}

pub fn take_find(st: &SeamsState, url: &str, deposit_hash: &str) -> Result<Found, SeamsError> {
    let c = list_in(st, url)?;
    let listing = c.works.iter().find(|l| l.deposit_hash == deposit_hash).cloned().ok_or_else(|| SeamsError::new("not-found", "The node holds no shared work with that deposit hash."))?;
    let x = NodeOne::new(url)?.export()?;
    let held = x.entries.iter().find(|h| h.deposit_hash == deposit_hash).ok_or_else(|| local("The deposit is gone."))?;
    let work = share::unpack(&held.text).map_err(local)?;
    Ok(Found { rechecked: node::recheck(held).ok(), listing, work, node: c.node, node_url: url.to_string() })
}

/// Ask the node before importing: taking a copy to play is a `view`. Returns the verdict as given and whether Kyma lets it go on.
pub fn take_gate(st: &SeamsState, f: &Found) -> Result<(Option<Use>, bool), SeamsError> {
    let lg = ledger(st)?;
    let (n, _) = super::seams::backend(&f.node_url)?;
    let work = if f.listing.content_hash.is_empty() { f.listing.kyma_hash.as_str() } else { f.listing.content_hash.as_str() };
    let u = n.check_use(work, "view")?;
    lg.record_use(work, &format!("{} (to take a copy)", f.listing.name), &u, &now()).map_err(local)?;
    let call = Call { point: Point::BeforeTake, kind: &f.work.kind, work: &f.work.kyma_hash, label: &f.listing.label, capability: Some("view"), note: "" };
    let v = hooks::pass(&lg, &call, Some(u), &now()).map_err(local)?;
    let ok = v.as_ref().map(|u| u.allowed).unwrap_or(false);
    Ok((v, ok))
}

#[derive(Debug, Clone, Serialize)]
pub struct Installed {
    pub kind: String,
    pub name: String,
    pub local_ref: String,
    pub local_hash: String,
    pub notes: Vec<String>,
}

fn install_character(conn: &Connection, body: &Value) -> Result<String, SeamsError> {
    let card = body.get("card").filter(|c| c.is_object()).ok_or_else(|| local("That character carries no card."))?;
    let id = crate::create::insert_version(conn, card, None, "taken from the community", "active").map_err(local)?;
    let k = &body["kyma"];
    if k.is_object() {
        let j = |key: &str| serde_json::to_string(&k[key]).unwrap_or_else(|_| "null".into());
        let t = |key: &str| k[key].as_str().unwrap_or("").to_string();
        conn.execute(
            "INSERT OR REPLACE INTO character_kyma (character_id, tagline, history, limits, author_limits, ties, provenance, uses) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            rusqlite::params![id, t("tagline"), t("history"), j("limits"), j("author_limits"), j("ties"), j("provenance"), j("uses")],
        )
        .map_err(local)?;
    }
    if !body["details"].is_null() {
        conn.execute("INSERT OR REPLACE INTO character_detail (character_id, details) VALUES (?1, ?2)", rusqlite::params![id, body["details"].to_string()]).map_err(local)?;
    }
    Ok(id)
}

/// Make the local copy and remember where it came from. The shared work's hash is its base for good.
pub fn take_install(st: &SeamsState, conn: &Connection, dir: &Path, f: &Found) -> Result<Installed, SeamsError> {
    let lg = ledger(st)?;
    if let Some(t) = lg.taken_all().map_err(local)?.into_iter().find(|t| t.base_hash == f.work.kyma_hash) {
        return Err(SeamsError::new("already-taken", format!("You already took {} ({} {}). Open that copy instead of taking it twice.", f.listing.name, t.kind, t.local_ref)));
    }
    let mut notes: Vec<String> = Vec::new();
    match f.rechecked {
        Some(true) => notes.push("The signature on this deposit verifies with Kyma's own check.".into()),
        Some(false) => notes.push("The signature on this deposit did NOT verify with Kyma's own check; the copy is made anyway and says so.".into()),
        None => notes.push("The deposit carries no signature Kyma could check.".into()),
    }
    let (local_ref, local_hash) = match f.work.kind.as_str() {
        "character" => {
            let id = install_character(conn, &f.work.body)?;
            let h = character_doc(conn, &id)?.2;
            (id, h)
        }
        "world" => {
            let w = crate::world::adopt(conn, &f.work.body).map_err(local)?;
            let g = super::seams::world_gather(conn, &w.id)?;
            (w.id, g.asset.hash)
        }
        "bundle" => {
            let m: crate::bundles::Manifest = serde_json::from_value(f.work.body["manifest"].clone()).map_err(|e| local(format!("The bundle's manifest can't be read: {e}")))?;
            let tmp = std::env::temp_dir().join(format!("kyma-take-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
            share::write_bundle(&f.work.body, &tmp).map_err(local)?;
            let done = crate::bundles::import(&tmp, dir).map_err(|e| SeamsError::new("install", e));
            let _ = std::fs::remove_dir_all(&tmp);
            let (m2, _) = done?;
            if let Some(sk) = f.work.body["skipped"].as_array().filter(|a| !a.is_empty()) {
                notes.push(format!("Left out when it was shared: {}", sk.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("; ")));
            }
            if hash_with_prefix(&m.hash()) != f.work.kyma_hash {
                notes.push("The manifest's hash is not the one the maker named: the node cleans text, so a bundle with unusual characters can differ by a little.".into());
            }
            (format!("{}@{}", m2.name, m2.version), hash_with_prefix(&m2.hash()))
        }
        k => return Err(local(format!("Kyma doesn't take a {k}."))),
    };
    if f.work.kind == "character" && local_hash != f.work.kyma_hash {
        notes.push("The copy's hash is not the one the maker named: the node cleans text, so a card with unusual characters can differ by a little.".into());
    }
    let t = Taken {
        id: 0,
        at: now(),
        kind: f.work.kind.clone(),
        local_ref: local_ref.clone(),
        name: f.work.name.clone(),
        base_hash: f.work.kyma_hash.clone(),
        local_hash: local_hash.clone(),
        deposit_hash: f.listing.deposit_hash.clone(),
        content_hash: f.listing.content_hash.clone(),
        creator_ref: f.listing.creator_ref.clone(),
        creator_name: f.listing.by.name.clone(),
        fingerprint: f.listing.by.fingerprint.clone(),
        creator_verified: f.listing.by.verified,
        node: f.node_url.clone(),
        node_label: f.node.clone(),
        base_body: f.work.body.clone(),
    };
    lg.taken_add(&t).map_err(local)?;
    Ok(Installed { kind: f.work.kind.clone(), name: f.work.name.clone(), local_ref, local_hash, notes })
}

/// Tell the node this work was picked up: a signed take note, a `session-log` any node takes. The answer is kept verbatim.
pub fn take_announce(st: &SeamsState, f: &Found, how: &str) -> Result<Outcome, SeamsError> {
    let content = share::take_note(&f.work.kyma_hash, &f.work.kind, &f.work.name, how);
    let hash = crate::plugins::seams::sha256_hex(&content);
    let cand: Candidate = candidate("session-log", &format!("take:{}", f.work.kyma_hash), content, vec![], "played", None, &hash);
    let g = Gathered { asset: Asset { kind: "take".into(), id: f.work.kyma_hash.clone(), label: format!("picked up {}", f.listing.label), hash, parents: vec![] }, candidate: cand };
    emit_in(st, &f.node_url, &g)
}

#[derive(Debug, Clone, Serialize)]
pub struct TakeOut {
    /// `taken`, or `blocked` (the verdict for a view was a denial).
    pub state: String,
    pub node: String,
    pub verdict: Option<Use>,
    pub installed: Option<Installed>,
    pub announced: Option<Outcome>,
    pub blocked: Option<String>,
    pub listing: Listing,
}

/// Take a copy, start to finish (for the harness; the screen calls the pieces so the library lock is never held across the node).
#[cfg(test)]
pub fn take_in(st: &SeamsState, conn: &Connection, dir: &Path, deposit_hash: &str, announce: bool) -> Result<TakeOut, SeamsError> {
    need_identity(st)?;
    let f = take_find(st, &node_url(conn), deposit_hash)?;
    take_finish(st, conn, dir, &f, announce)
}

#[cfg(test)]
pub fn take_finish(st: &SeamsState, conn: &Connection, dir: &Path, f: &Found, announce: bool) -> Result<TakeOut, SeamsError> {
    let (verdict, ok) = take_gate(st, f)?;
    let mut out = TakeOut { state: "taken".into(), node: f.node.clone(), verdict: verdict.clone(), installed: None, announced: None, blocked: None, listing: f.listing.clone() };
    if !ok {
        out.state = "blocked".into();
        out.blocked = Some(match &verdict {
            Some(u) => format!("Not taken. The node answered {} {} — {} for viewing {}.", u.http, u.code, u.words, f.listing.name),
            None => "Not taken: no verdict.".into(),
        });
        return Ok(out);
    }
    out.installed = Some(take_install(st, conn, dir, f)?);
    if announce {
        out.announced = Some(take_announce(st, f, "copy")?);
    }
    Ok(out)
}

// ------------------------------------------------------------------ the provenance line, and the log

/// Where a copy came from, for the line on a card, a bundle or a world. `None` when it was not taken.
pub fn taken_words(st: &SeamsState, conn: &Connection, dir: Option<&Path>, kind: &str, id: &str) -> Option<String> {
    let lg = ledger(st).ok()?;
    let (t, changed) = match kind {
        "character" => {
            let root = crate::lineage::Lineage::load(conn).ok()?.root(id);
            let t = lg.taken_for("character", &root).ok()??;
            let now_hash = character_doc(conn, id).ok()?.2;
            let c = now_hash != t.local_hash;
            (t, c)
        }
        "bundle" => {
            let dir = dir?;
            let (m, applied_from) = match id.strip_prefix("copy:") {
                Some(c) => {
                    let a = crate::bundles::get_copy(conn, c)?;
                    (crate::bundles::current(conn, &a), a.origin.as_ref().map(|o| hash_with_prefix(&o.hash)))
                }
                None => (installed_manifest(dir, id)?, None),
            };
            let t = bundle_base(&lg, dir, &m, applied_from).ok()??;
            let c = hash_with_prefix(&m.hash()) != t.local_hash;
            (t, c)
        }
        _ => {
            let t = lg.taken_for(kind, id).ok()??;
            let c = super::seams::gather(conn, dir, kind, id).map(|g| g.asset.hash != t.local_hash).unwrap_or(false);
            (t, c)
        }
    };
    Some(format!(
        "Taken from {} ({}{}) on {}; base {}{}",
        t.creator_name,
        t.fingerprint,
        if t.creator_verified { ", verified" } else { ", not verified" },
        t.node_label,
        t.base_hash.trim_start_matches("sha256:").chars().take(10).collect::<String>(),
        if changed { "; changed since" } else { "" }
    ))
}

#[derive(Debug, Clone, Serialize)]
pub struct Hooked {
    pub passes: Vec<Pass>,
    pub taken: Vec<Taken>,
}

pub fn hooks_in(st: &SeamsState) -> Result<Hooked, SeamsError> {
    let lg = ledger(st)?;
    Ok(Hooked { passes: lg.hooks(60).map_err(local)?, taken: lg.taken_all().map_err(local)? })
}

// ------------------------------------------------------------------ Tauri commands

fn dirs(app: &tauri::AppHandle, conn: &Connection) -> Result<(PathBuf, Vec<Listed>), SeamsError> {
    use tauri::Manager;
    let data = app.path().app_data_dir().map_err(local)?;
    Ok((super::body::packs_dir(conn, &data), super::body::reload(conn, &data).packs))
}

#[tauri::command]
pub async fn community_list(st: tauri::State<'_, SeamsState>, lib: tauri::State<'_, LibraryState>) -> Result<Community, SeamsError> {
    let url = {
        let c = lib.db.lock().map_err(local)?;
        node_url(&c)
    };
    list_in(&st, &url)
}

#[tauri::command]
pub async fn community_detail(deposit_hash: String, st: tauri::State<'_, SeamsState>, lib: tauri::State<'_, LibraryState>) -> Result<Detail, SeamsError> {
    let url = {
        let c = lib.db.lock().map_err(local)?;
        node_url(&c)
    };
    detail_in(&st, &url, &deposit_hash)
}

/// What sharing this would send (and whether it is a changed copy of something taken), so the screen can say so before the click.
#[derive(Debug, Clone, Serialize)]
pub struct Preview {
    pub kind: String,
    pub label: String,
    pub fork: bool,
    pub taken_from: Option<String>,
    pub delta: Option<String>,
    pub changes: Vec<share::Change>,
    pub origin: String,
    pub session_ref: Option<String>,
    pub bytes: usize,
}

#[tauri::command]
pub fn community_preview(kind: String, id: String, app: tauri::AppHandle, st: tauri::State<'_, SeamsState>, lib: tauri::State<'_, LibraryState>) -> Result<Preview, SeamsError> {
    let conn = lib.db.lock().map_err(local)?;
    let (dir, packs) = dirs(&app, &conn)?;
    let p = prepare(&st, &conn, &dir, &packs, &kind, &id)?;
    Ok(Preview {
        kind,
        label: p.g.asset.label.clone(),
        fork: p.base.is_some(),
        taken_from: p.base.as_ref().map(|t| format!("{} ({})", t.creator_name, t.fingerprint)),
        delta: p.delta.as_ref().map(|d| d.words()),
        changes: p.delta.map(|d| d.changes).unwrap_or_default(),
        origin: p.work.origin,
        session_ref: p.work.session_ref,
        bytes: p.g.candidate.content.len(),
    })
}

#[tauri::command]
pub async fn community_share(kind: String, id: String, app: tauri::AppHandle, st: tauri::State<'_, SeamsState>, lib: tauri::State<'_, LibraryState>) -> Result<ShareOut, SeamsError> {
    need_identity(&st)?;
    let (p, url) = {
        let conn = lib.db.lock().map_err(local)?;
        let (dir, packs) = dirs(&app, &conn)?;
        (prepare(&st, &conn, &dir, &packs, &kind, &id)?, node_url(&conn))
    };
    finish_share(&st, &url, &p)
}

#[tauri::command]
pub async fn community_take(deposit_hash: String, announce: bool, app: tauri::AppHandle, st: tauri::State<'_, SeamsState>, lib: tauri::State<'_, LibraryState>) -> Result<TakeOut, SeamsError> {
    need_identity(&st)?;
    let url = {
        let c = lib.db.lock().map_err(local)?;
        node_url(&c)
    };
    let f = take_find(&st, &url, &deposit_hash)?;
    let (verdict, ok) = take_gate(&st, &f)?;
    let mut out = TakeOut { state: "taken".into(), node: f.node.clone(), verdict: verdict.clone(), installed: None, announced: None, blocked: None, listing: f.listing.clone() };
    if !ok {
        out.state = "blocked".into();
        out.blocked = verdict.map(|u| format!("Not taken. The node answered {} {} — {} for viewing {}.", u.http, u.code, u.words, f.listing.name));
        return Ok(out);
    }
    let installed = {
        let conn = lib.db.lock().map_err(local)?;
        let (dir, _) = dirs(&app, &conn)?;
        let i = take_install(&st, &conn, &dir, &f)?;
        use tauri::Manager;
        if let Ok(data) = app.path().app_data_dir() {
            super::body::reload(&conn, &data);
        }
        i
    };
    out.installed = Some(installed);
    if announce {
        out.announced = Some(take_announce(&st, &f, "copy")?);
    }
    Ok(out)
}

#[tauri::command]
pub fn community_hooks(st: tauri::State<'_, SeamsState>) -> Result<Hooked, SeamsError> {
    hooks_in(&st)
}
