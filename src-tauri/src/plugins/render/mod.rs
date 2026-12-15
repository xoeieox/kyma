//! The render plugin (Final VM Run slice 4, spec r2): pictures made from what
//! Kyma recorded, starting with portraits. It reads data the host hands it
//! (`face::FaceSource`), keeps its own `render.db` and blob folder, and hands
//! an image back only through `seam` when the person accepts one.
//!
//! The rules that hold everywhere:
//! - nothing here is waited on by play: `submit` does no network and returns a
//!   job; a worker (`process`) does the rest;
//! - every refusal is a value (`Refusal{code, words}`) and a log row;
//! - the age line (`weld`) is verified on the bytes about to be sent, at queue
//!   time and again at submit time;
//! - the plugin never writes the ledger and never reaches `library` or `chat`.

pub mod backend;
pub mod connect;
pub mod contract;
pub mod face;
pub mod geometry;
pub mod png;
pub mod refine;
pub mod seed;
pub mod store;
pub mod templates;
pub mod weld;

#[cfg(test)]
pub(crate) mod tests;

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use contract::{Outcome, Refusal, Request, Resolved, Response, WeldEcho, R};

pub const PLUGIN_NAME: &str = "render";
pub const VERSION: &str = "0.1.0";

/// One seed's request, bound and checked, waiting to be sent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Prepared {
    pub resolved: Resolved,
    pub payload: Value,
}

/// What the worker needs that is the same for every seed of a job.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Meta {
    pub negative_path: Vec<String>,
    pub seed_path: Option<Vec<String>>,
    pub artifact: templates::ArtifactDecl,
    pub character_root: Option<String>,
    pub character_version: Option<String>,
    pub purpose: String,
    pub source_kind: String,
    pub session: Option<String>,
    pub line: Option<String>,
    pub template_sha: String,
    pub look_hash: Option<String>,
}

fn e<T: std::fmt::Display>(x: T) -> String {
    x.to_string()
}

fn log_refusal(conn: &Connection, request_id: &str, r: &Refusal) {
    let _ = conn.execute("INSERT INTO refusal_log (request_id, code, words, at) VALUES (?1,?2,?3,?4)", params![request_id, r.code, r.words, chrono::Utc::now().to_rfc3339()]);
}

#[cfg(test)]
/// The log rows (`refused: <code> — <words>`), newest first.
pub fn refusal_rows(dir: &Path) -> Vec<String> {
    let Ok(conn) = store::open(dir) else { return Vec::new() };
    let Ok(mut st) = conn.prepare("SELECT code, words FROM refusal_log ORDER BY id DESC") else { return Vec::new() };
    st.query_map([], |r| Ok(Refusal::new(&r.get::<_, String>(0)?, r.get::<_, String>(1)?).row())).map(|rows| rows.flatten().collect()).unwrap_or_default()
}

fn refused(conn: &Connection, request_id: &str, r: Refusal) -> Response {
    log_refusal(conn, request_id, &r);
    Response { job_id: String::new(), state: "refused".into(), results: Vec::new(), refusal: Some(r) }
}

/// Enter a request. Does no network. Every refusal happens here, before anything is
/// queued, so a refused batch queues nothing. Returns at once with a job.
pub fn submit(dir: &Path, slot_id: &str, mut req: Request) -> Response {
    let conn = match store::open(dir) {
        Ok(c) => c,
        Err(m) => return Response { job_id: String::new(), state: "failed".into(), results: Vec::new(), refusal: Some(Refusal::later("backend-error", m)) },
    };
    if req.request_id.trim().is_empty() {
        req.request_id = uuid::Uuid::new_v4().to_string();
    }
    // (1) The same request id gives the same job back.
    if let Ok(Some(id)) = conn.query_row("SELECT job_id FROM job WHERE request_id = ?1", params![req.request_id], |r| r.get::<_, String>(0)).optional() {
        if let Some(r) = job_get(dir, &id) {
            return r;
        }
    }
    match prepare(dir, &conn, slot_id, &mut req) {
        Err(r) => refused(&conn, &req.request_id, r),
        Ok((prepared, meta, park)) => {
            let job_id = uuid::Uuid::new_v4().to_string();
            let state = if park { "waiting_raise" } else { "queued" };
            let now = chrono::Utc::now().to_rfc3339();
            let ins = conn.execute(
                "INSERT INTO job (job_id, request_id, slot_id, state, prepared_json, meta_json, raw_request, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?8)",
                params![
                    job_id,
                    req.request_id,
                    slot_id,
                    state,
                    serde_json::to_string(&prepared).unwrap_or_default(),
                    serde_json::to_string(&meta).unwrap_or_default(),
                    serde_json::to_string(&req).unwrap_or_default(),
                    now
                ],
            );
            if let Err(m) = ins {
                return refused(&conn, &req.request_id, Refusal::later("backend-error", m.to_string()));
            }
            if let Some(c) = &req.character {
                if !c.root.is_empty() {
                    let _ = conn.execute("INSERT INTO last_subject (character_root, subject) VALUES (?1,?2) ON CONFLICT(character_root) DO UPDATE SET subject = excluded.subject", params![c.root, req.fields.subject]);
                }
            }
            job_get(dir, &job_id).unwrap_or(Response { job_id, state: state.into(), results: Vec::new(), refusal: None })
        }
    }
}

fn prepare(dir: &Path, conn: &Connection, slot_id: &str, req: &mut Request) -> R<(Vec<Prepared>, Meta, bool)> {
    // Normalise.
    if req.mode.is_empty() {
        req.mode = "raw".into();
    }
    if !matches!(req.mode.as_str(), "face" | "raw") {
        return Err(Refusal::new("mode-not-built", format!("The {} mode is not built yet.", req.mode)));
    }
    weld::refuse_override(req)?;
    if !req.gated.is_empty() {
        return Err(Refusal::new("gated-egress", "Adult details aren't sent to a render backend."));
    }
    if req.purpose.is_empty() {
        req.purpose = if req.mode == "face" { "portrait".into() } else { "scratch".into() };
    }
    let seeds = seed::expand(req.seed, &req.seeds)?;
    // Canon: changing how a character looks is meant, and said.
    if let Some(c) = &req.character {
        if !c.root.is_empty() && !req.canon_intent {
            let last: Option<String> = conn.query_row("SELECT subject FROM last_subject WHERE character_root = ?1", params![c.root], |r| r.get(0)).optional().map_err(|x| Refusal::later("backend-error", e(x)))?;
            if last.is_some_and(|l| l != req.fields.subject) {
                return Err(Refusal::new("canon-intent-required", "This changes how the character looks. Say it's meant to (canon intent) first."));
            }
        }
    }
    let slot = connect::load_slot(dir, slot_id).ok_or_else(|| Refusal::new("no-backend", "No image backend is set up. Set one up under Content, Plugins, Images, or use the test backend to try it."))?;
    templates::ensure_builtin(dir).map_err(|m| Refusal::later("backend-error", m))?;
    let tname = if req.template_ref.name.is_empty() { templates::BUILTIN.to_string() } else { req.template_ref.name.clone() };
    let loaded = templates::load(dir, &tname, req.template_ref.pin.as_deref())?;
    let mut recipe = req.recipe.clone();
    if recipe.checkpoint.trim().is_empty() {
        recipe.checkpoint = slot.checkpoint.clone();
    }
    if recipe.checkpoint.trim().is_empty() {
        return Err(Refusal::new("no-checkpoint", "A request has to name its checkpoint."));
    }
    let dim = geometry::effective(&req.geometry.clone().unwrap_or_default(), loaded.template.latent_multiple)?;
    let age = req.age;
    let noun = if req.noun.is_empty() { "person".to_string() } else { req.noun.clone() };
    let leg = weld::guard(&weld::Guard { fields: &req.fields, mode: &req.mode, purpose: &req.purpose, cfg: recipe.cfg, age, noun: &noun })?;
    let neg_path = loaded.paths.get("negative").cloned().ok_or_else(|| Refusal::new("mapping-target-missing", "The template has no place for negative."))?;
    let mut prepared = Vec::new();
    for s in &seeds {
        let b = templates::bind(&req.fields, *s, &dim, &recipe, &loaded)?;
        weld::verify_payload(&b.payload, &neg_path)?;
        let resolved = Resolved {
            mode: req.mode.clone(),
            purpose: req.purpose.clone(),
            fields: b.fields,
            fields_joined: b.joined,
            seed: *s,
            geometry: dim.clone(),
            recipe: recipe.clone(),
            template_ref: serde_json::json!({"name": tname, "sha": loaded.sha, "derived_at": loaded.derived_at}),
            backend_slot: serde_json::json!({"id": slot.id, "kind": slot.kind, "config_hash": slot.config_hash()}),
            weld: WeldEcho { tokens: weld::WELD_TOKENS.iter().map(|t| t.to_string()).collect(), position: "suffix".into(), leg_enforcing: leg.into() },
            plugin: contract::stamp(),
        };
        prepared.push(Prepared { resolved, payload: b.payload });
    }
    let park = connect::gate(dir, &slot)? == connect::Gate::Park;
    let meta = Meta {
        negative_path: neg_path,
        seed_path: loaded.paths.get("seed").cloned(),
        artifact: loaded.template.artifact.clone().unwrap_or(templates::ArtifactDecl { node: String::new(), output_key: "images".into() }),
        character_root: req.character.as_ref().map(|c| c.root.clone()).filter(|r| !r.is_empty()),
        character_version: req.character.as_ref().map(|c| c.version.clone()).filter(|r| !r.is_empty()),
        purpose: req.purpose.clone(),
        source_kind: req.source.kind.clone(),
        session: req.source.session.clone(),
        line: req.source.line.clone(),
        template_sha: loaded.sha.clone(),
        look_hash: req.extra.get("look_hash").and_then(Value::as_str).map(str::to_string),
    };
    Ok((prepared, meta, park))
}

pub fn job_get(dir: &Path, job_id: &str) -> Option<Response> {
    let conn = store::open(dir).ok()?;
    let row: Option<(String, Option<String>, String)> = conn.query_row("SELECT state, refusal_json, results_json FROM job WHERE job_id = ?1", params![job_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().ok()?;
    let (state, refusal, results) = row?;
    Some(Response { job_id: job_id.to_string(), state, results: serde_json::from_str::<Vec<Outcome>>(&results).unwrap_or_default(), refusal: refusal.and_then(|j| serde_json::from_str(&j).ok()) })
}

fn set_state(conn: &Connection, job_id: &str, state: &str, refusal: Option<&Refusal>) {
    let _ = conn.execute(
        "UPDATE job SET state = ?2, refusal_json = ?3, updated_at = ?4 WHERE job_id = ?1",
        params![job_id, state, refusal.map(|r| serde_json::to_string(r).unwrap_or_default()), chrono::Utc::now().to_rfc3339()],
    );
}

static WORKER: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();

/// Run one queued job to its end. One at a time (a FIFO per install in S1): the
/// provider is the only serializer. Safe to call twice for the same job.
pub async fn process(dir: &Path, job_id: &str) -> Response {
    let _turn = WORKER.get_or_init(|| tokio::sync::Mutex::new(())).lock().await;
    let conn = match store::open(dir) {
        Ok(c) => c,
        Err(m) => return Response { job_id: job_id.into(), state: "failed".into(), results: Vec::new(), refusal: Some(Refusal::later("backend-error", m)) },
    };
    let row: Option<(String, String, String, String)> = conn
        .query_row("SELECT state, slot_id, prepared_json, meta_json FROM job WHERE job_id = ?1", params![job_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .optional()
        .ok()
        .flatten();
    let Some((state, slot_id, prepared, meta)) = row else {
        return Response { job_id: job_id.into(), state: "failed".into(), results: Vec::new(), refusal: Some(Refusal::new("unknown-job", "No such job.")) };
    };
    if state != "queued" {
        return job_get(dir, job_id).unwrap();
    }
    let (prepared, meta): (Vec<Prepared>, Meta) = match (serde_json::from_str(&prepared), serde_json::from_str(&meta)) {
        (Ok(p), Ok(m)) => (p, m),
        _ => {
            let r = Refusal::new("backend-error", "The job could not be read.");
            set_state(&conn, job_id, "failed", Some(&r));
            return job_get(dir, job_id).unwrap();
        }
    };
    let Some(slot) = connect::load_slot(dir, &slot_id) else {
        let r = Refusal::new("no-backend", "No image backend is set up.");
        set_state(&conn, job_id, "failed", Some(&r));
        return job_get(dir, job_id).unwrap();
    };
    set_state(&conn, job_id, "running", None);
    let backend = backend::Backend::for_slot(&slot);
    let mut results: Vec<Outcome> = Vec::new();
    for p in &prepared {
        // The proof is on the bytes being sent now, not on what was checked earlier.
        if let Err(r) = weld::verify_payload(&p.payload, &meta.negative_path) {
            log_refusal(&conn, job_id, &r);
            set_state(&conn, job_id, "refused", Some(&r));
            return job_get(dir, job_id).unwrap();
        }
        match backend.run(&p.payload, &meta.artifact, meta.seed_path.as_deref()).await {
            Ok(out) => {
                let sha = match store::put_blob(dir, &conn, &out.bytes, &out.mime) {
                    Ok(s) => s,
                    Err(m) => {
                        set_state(&conn, job_id, "failed", Some(&Refusal::later("backend-error", m)));
                        return job_get(dir, job_id).unwrap();
                    }
                };
                let honored = out.seed_read_back == Some(p.resolved.seed);
                let mut resolved = p.resolved.clone();
                resolved.fields = p.resolved.fields.clone();
                let rh = resolved.hash();
                let _ = conn.execute(
                    "INSERT INTO artifact_use (sha256, job_id, resolved_request_json, resolved_hash, seed, character_root, character_version, purpose, source_kind, session_id, line_id, template_sha, backend_slot, look_hash, at)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
                    params![
                        sha,
                        job_id,
                        serde_json::to_string(&resolved).unwrap_or_default(),
                        rh,
                        p.resolved.seed as i64,
                        meta.character_root,
                        meta.character_version,
                        meta.purpose,
                        meta.source_kind,
                        meta.session,
                        meta.line,
                        meta.template_sha,
                        slot.id,
                        meta.look_hash,
                        chrono::Utc::now().to_rfc3339()
                    ],
                );
                results.push(Outcome {
                    artifact_ref: contract::sha_ref(&sha),
                    sha256: sha,
                    mime: out.mime,
                    bytes: out.bytes.len(),
                    dimensions: p.resolved.geometry.clone(),
                    resolved_request: resolved,
                    resolved_hash: rh,
                    seed: p.resolved.seed,
                    seed_honored: honored,
                    deterministic: out.deterministic,
                    plugin: contract::stamp(),
                });
            }
            Err(r) => {
                // A transport failure re-checks the slot so the next try says what is true.
                if r.code == "backend-error" {
                    let _ = connect::validate(dir, &slot).await;
                }
                log_refusal(&conn, job_id, &r);
                let _ = conn.execute("UPDATE job SET results_json = ?2 WHERE job_id = ?1", params![job_id, serde_json::to_string(&results).unwrap_or_default()]);
                set_state(&conn, job_id, if r.code == "backend-error" { "failed" } else { "refused" }, Some(&r));
                return job_get(dir, job_id).unwrap();
            }
        }
    }
    let _ = conn.execute("UPDATE job SET results_json = ?2 WHERE job_id = ?1", params![job_id, serde_json::to_string(&results).unwrap_or_default()]);
    set_state(&conn, job_id, "done", None);
    job_get(dir, job_id).unwrap()
}

/// A slot that was down-but-raisable has come up: its parked jobs wait their turn again.
pub fn release_parked(dir: &Path, slot_id: &str) -> Result<Vec<String>, String> {
    let conn = store::open(dir)?;
    let mut st = conn.prepare("SELECT job_id FROM job WHERE slot_id = ?1 AND state = 'waiting_raise' ORDER BY created_at").map_err(e)?;
    let ids: Vec<String> = st.query_map(params![slot_id], |r| r.get(0)).map_err(e)?.flatten().collect();
    for id in &ids {
        set_state(&conn, id, "queued", None);
    }
    Ok(ids)
}

/// Every queued job, oldest first (the worker's list after a restart).
pub fn queued(dir: &Path) -> Vec<String> {
    let Ok(conn) = store::open(dir) else { return Vec::new() };
    let Ok(mut st) = conn.prepare("SELECT job_id FROM job WHERE state = 'queued' ORDER BY created_at") else { return Vec::new() };
    st.query_map([], |r| r.get(0)).map(|rows| rows.flatten().collect()).unwrap_or_default()
}

