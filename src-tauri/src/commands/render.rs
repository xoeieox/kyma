//! Image commands (Final VM Run slice 4c): the host side of the render
//! plugin. It builds what the plugin reads (`FaceSource`, from the card or the
//! draft and, in a session, the ledger), carries what the plugin hands back
//! (a portrait, through the seam, only when the person accepts one), and runs
//! the refine conversation on the Chat lane. The plugin itself never reaches
//! the library or the chat.
//!
//! Nothing here waits on a picture: every entry point returns at once; the
//! commands start the job in the background and the screen looks again.

use std::path::PathBuf;

use rusqlite::Connection;
use serde::Serialize;

use crate::library::LibraryState;
use crate::plugins::render::connect::{self, Slot, Validation, DEFAULT_SLOT};
use crate::plugins::render::contract::Refusal;
use crate::plugins::render::face::{self, FaceDetail, FaceSource};
use crate::plugins::render::refine::{self, Patch, SessionView};
use crate::plugins::render::{self as render, store};

/// Where the plugin keeps its files (`<app data>/render`).
pub struct RenderState {
    pub dir: PathBuf,
}

/// A refusal the screen can show in words and branch on by `code`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RenderError {
    pub code: String,
    pub words: String,
}

impl From<Refusal> for RenderError {
    fn from(r: Refusal) -> Self {
        RenderError { code: r.code, words: r.words }
    }
}

impl From<String> for RenderError {
    fn from(words: String) -> Self {
        // The tree's own refusals read `code — words`.
        match words.split_once(" — ") {
            Some((c, w)) if !c.contains(' ') => RenderError { code: c.into(), words: w.into() },
            _ => RenderError { code: "render-error".into(), words },
        }
    }
}

impl From<RenderError> for String {
    fn from(e: RenderError) -> String {
        e.words
    }
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.words)
    }
}

pub type RR<T> = Result<T, RenderError>;

// ───────────────────────── what the plugin reads ─────────────────────────

/// The details a picture may be made from. Gated ones (and any in a gated family)
/// are left here, counted and never sent: not even when adult content is on.
fn detail_rows(ds: &[crate::engine::fields::Detail]) -> (Vec<FaceDetail>, usize) {
    let dropped = ds.iter().filter(|d| (d.gated || d.family.is_some()) && !d.value.trim().is_empty()).count();
    (ds.iter().filter(|d| !d.gated && d.family.is_none()).map(|d| FaceDetail { label: d.label.clone(), value: d.value.clone(), gated: false, family: None }).collect(), dropped)
}

fn value_of(ds: &[crate::engine::fields::Detail], id: &str) -> String {
    ds.iter().find(|d| d.id == id).map(|d| d.value.trim().to_string()).unwrap_or_default()
}

/// A saved character as the plugin reads it. Without a session the clothing
/// is what the card says its character wears; with one, what the ledger shows.
pub fn face_for_card(conn: &Connection, card_id: &str, session: Option<&str>) -> Result<FaceSource, String> {
    let card = crate::chat::card(conn, card_id)?.ok_or("That character isn't in the library.")?;
    let root = crate::lineage::Lineage::load(conn)?.root(card_id);
    let (rows, gated_dropped) = detail_rows(&card.details);
    let mut f = FaceSource {
        gated_dropped,
        root,
        version: card_id.to_string(),
        name: card.name.clone(),
        age: crate::engine::fields::character_age(conn, card_id).years,
        gender: value_of(&card.details, "gender"),
        species: card.species.clone(),
        details: rows,
        description: card.description.clone(),
        worn: crate::body::port::worn_in(&format!("{}\n{}", card.description, card.personality)),
        posture: "standing".into(),
        setting: None,
    };
    if f.species.trim().is_empty() {
        f.species = value_of(&card.details, "species");
    }
    if let Some(sid) = session {
        ledger_into(conn, sid, card_id, &mut f);
    }
    Ok(f)
}

/// What the session's ledger says about this character's clothes, posture and room.
fn ledger_into(conn: &Connection, sid: &str, card_id: &str, f: &mut FaceSource) {
    if let Ok(st) = crate::body::state_of(conn, sid) {
        if let Some(b) = st.body(card_id) {
            let mut worn: Vec<&crate::body::state::Worn> = b.worn.iter().filter(|w| !w.down).collect();
            worn.sort_by_key(|w| std::cmp::Reverse(w.layer.unwrap_or(0)));
            f.worn = worn.iter().map(|w| w.label.clone()).collect();
            f.posture = crate::body::rules::posture_words(b, crate::body::pack::base());
        }
    }
    if let Some(s) = crate::scenes::of_session(conn, sid) {
        if !s.context.setting.trim().is_empty() {
            f.setting = Some(s.context.setting.trim().to_string());
        }
    }
}

/// A draft, before it is a card.
pub fn face_for_draft(conn: &Connection, draft_id: &str) -> Result<FaceSource, String> {
    let d = crate::create::get_draft(conn, draft_id)?;
    let ds = &d.fields.details;
    let root = match &d.parent_id {
        Some(p) => crate::lineage::Lineage::load(conn)?.root(p),
        None => format!("draft:{draft_id}"),
    };
    let (rows, gated_dropped) = detail_rows(ds);
    Ok(FaceSource {
        gated_dropped,
        root,
        version: format!("draft:{draft_id}"),
        name: d.fields.name.clone(),
        age: crate::engine::fields::age_in_details(ds).and_then(|a| a.years),
        gender: value_of(ds, "gender"),
        species: value_of(ds, "species"),
        details: rows,
        description: d.fields.description.clone(),
        worn: crate::body::port::worn_in(&format!("{}\n{}", d.fields.description, d.fields.personality)),
        posture: "standing".into(),
        setting: None,
    })
}

/// `card:<id>` or `draft:<id>`.
pub fn face_for_key(conn: &Connection, key: &str, session: Option<&str>) -> Result<FaceSource, String> {
    match key.split_once(':') {
        Some(("card", id)) => face_for_card(conn, id, session),
        Some(("draft", id)) => face_for_draft(conn, id),
        _ => Err("Say which character: card:<id> or draft:<id>.".into()),
    }
}

// ───────────────────────── settings ─────────────────────────

fn setting(conn: &Connection, id: &str) -> String {
    crate::registry::APP_DEFS.iter().find(|d| d.id == id).map(|d| crate::registry::resolve(conn, d, &crate::registry::Ctx::app()).value).unwrap_or_default()
}

pub fn is_on(conn: &Connection, id: &str) -> bool {
    setting(conn, id) == "on"
}

pub fn batch_size(conn: &Connection) -> usize {
    setting(conn, "render.batch").parse::<usize>().ok().filter(|n| (1..=8).contains(n)).unwrap_or(3)
}

// ───────────────────────── the slot ─────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct SlotView {
    pub slot: Option<Slot>,
    pub validation: Option<Validation>,
    /// In words: what the person should know about it now.
    pub status: String,
    /// Whether it was checked since it last changed.
    pub fresh: bool,
    /// The plugin as the Content screen lists it.
    pub plugin: &'static crate::plugins::PluginRow,
}

pub fn slot_view_in(rs: &RenderState) -> SlotView {
    let slot = connect::load_slot(&rs.dir, DEFAULT_SLOT);
    let validation = connect::latest(&rs.dir, DEFAULT_SLOT);
    let fresh = matches!((&slot, &validation), (Some(s), Some(v)) if s.config_hash() == v.config_hash) || slot.as_ref().is_some_and(|s| s.kind == "stub");
    let status = match (&slot, &validation, fresh) {
        (None, _, _) => "No image backend is set up yet.".to_string(),
        (Some(s), _, _) if s.kind == "stub" => "The test backend: it draws colour blocks so you can try the flow. No model is used.".to_string(),
        (Some(_), None, _) => "Not checked yet. Check the connection before making pictures.".to_string(),
        (Some(_), Some(v), false) => format!("Settings changed since it was last checked ({}). Check again.", v.state),
        (Some(_), Some(v), true) => match v.state.as_str() {
            "ok" => "Connected.".into(),
            "down-but-raisable" => "Not running, but it can be started; pictures wait for it.".into(),
            _ => format!("Can't be reached: {}.", v.reason),
        },
    };
    SlotView { slot, validation, status, fresh, plugin: &crate::plugins::ALL[0] }
}

pub fn slot_save_in(rs: &RenderState, kind: &str, url: &str, raisable: bool, checkpoint: &str, stub_delay_ms: u64) -> RR<SlotView> {
    // The test backend has no model to name; it still needs something to put in the request.
    let checkpoint = if kind.trim() == "stub" && checkpoint.trim().is_empty() { "test-backend" } else { checkpoint.trim() };
    let s = Slot { id: DEFAULT_SLOT.into(), kind: kind.trim().into(), url: url.trim().into(), raisable, checkpoint: checkpoint.into(), stub_delay_ms, auth: None };
    if s.kind == "comfyui" && s.url.is_empty() {
        return Err(RenderError { code: "no-url".into(), words: "Give the address of the ComfyUI server, for example http://127.0.0.1:8188.".into() });
    }
    if s.kind == "comfyui" && s.checkpoint.is_empty() {
        return Err(RenderError { code: "no-checkpoint".into(), words: "Name the checkpoint to draw with, as ComfyUI lists it.".into() });
    }
    connect::save_slot(&rs.dir, &s)?;
    Ok(slot_view_in(rs))
}

pub async fn slot_validate_in(rs: &RenderState) -> RR<SlotView> {
    let slot = connect::load_slot(&rs.dir, DEFAULT_SLOT).ok_or(RenderError { code: "no-backend".into(), words: "Set the backend up first.".into() })?;
    let v = connect::validate(&rs.dir, &slot).await?;
    if v.state == "ok" {
        // Whatever waited for the backend takes its turn.
        let _ = render::release_parked(&rs.dir, DEFAULT_SLOT);
    }
    Ok(slot_view_in(rs))
}

pub fn slot_ack_in(rs: &RenderState) -> RR<SlotView> {
    let slot = connect::load_slot(&rs.dir, DEFAULT_SLOT).ok_or(RenderError { code: "no-backend".into(), words: "Set the backend up first.".into() })?;
    connect::ack_egress(&rs.dir, &slot)?;
    Ok(slot_view_in(rs))
}

pub fn slot_raise_in(rs: &RenderState) -> RR<()> {
    connect::raise_request(&rs.dir, DEFAULT_SLOT)?;
    Ok(())
}

// ───────────────────────── the portrait session ─────────────────────────

/// A view and the job (if any) the caller should start in the background.
#[derive(Debug, Clone, Serialize)]
pub struct Step {
    pub view: SessionView,
    #[serde(skip)]
    pub job: Option<String>,
}

fn dir_of(rs: &RenderState) -> &std::path::Path {
    &rs.dir
}

/// Submit one round's request. A refusal at submit stays on the round, in words.
fn submit_round(rs: &RenderState, sid: &str, n: u32) -> RR<Option<String>> {
    let req = refine::request_for(dir_of(rs), sid, n)?;
    let r = render::submit(dir_of(rs), DEFAULT_SLOT, req);
    if let Some(refusal) = &r.refusal {
        refine::set_refusal(dir_of(rs), sid, n, refusal)?;
        return Ok(None);
    }
    refine::set_job(dir_of(rs), sid, n, &r.job_id)?;
    Ok(if r.state == "queued" { Some(r.job_id) } else { None })
}

/// Begin a portrait session for `card:<id>` or `draft:<id>`: Kyma drafts the look
/// from the card and renders the first small batch.
pub fn portrait_start_in(rs: &RenderState, lib: &LibraryState, key: &str, session: Option<&str>) -> RR<Step> {
    let (face, batch) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        (face_for_key(&conn, key, session)?, batch_size(&conn))
    };
    let v = refine::start(dir_of(rs), key, &face, batch)?;
    let job = submit_round(rs, &v.id, 1)?;
    Ok(Step { view: refine::view(dir_of(rs), &v.id)?, job })
}

pub fn portrait_view_in(rs: &RenderState, sid: &str) -> RR<SessionView> {
    Ok(refine::view(dir_of(rs), sid)?)
}

pub fn portrait_latest_in(rs: &RenderState, key: &str) -> Option<String> {
    refine::latest_for(dir_of(rs), key)
}

/// Ask the Chat lane to turn the person's words into a change of look. `None`
/// when no lane is set or the answer can't be read: the plain fallback then applies.
async fn model_patch(llm: &crate::llm::LlmState, look: &refine::Look, text: &str) -> Option<Patch> {
    let cfg = crate::play::lane_cfg(llm, crate::llm::config::Lane::Chat).ok()?;
    let system = "You are Kyma, helping someone refine a portrait of an adult character they are making. You get the current look as JSON and what the person wants changed. \
Answer with ONLY a JSON object: {\"says\": \"one short sentence to the person about what you changed\", \"set\": {<only the fields that change, each with its full new text>}, \"age\": <a number only if they asked to look older or younger, else null>}. \
The fields you may set: tail (species, build, marks on the face or body), expression, clothing, pose, details (hair, eyes, skin, scars, accessories), environment, lighting, camera, style, avoid (things to leave out of the picture). \
Keep what they did not mention. The character is an adult and stays one: never write an age under 18 or a childlike look. The adult line and the age are handled for you; do not write them.";
    let look_json = serde_json::to_string(look).ok()?;
    let ask = vec![crate::llm::anthropic::ApiMessage { role: "user".into(), content: format!("Current look:\n{look_json}\n\nThe person says: {text}") }];
    let done = crate::llm::trace::stage("assist.portrait", "chat", crate::assist::ask_model_full(&llm.client, &cfg, system, ask)).await.ok()?;
    parse_patch(&done.text)
}

/// The first JSON object in a model's reply, as a patch.
pub fn parse_patch(text: &str) -> Option<Patch> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    let v: serde_json::Value = serde_json::from_str(text.get(start..=end)?).ok()?;
    let mut p = Patch::default();
    if let Some(o) = v.get("set").and_then(|s| s.as_object()) {
        for (k, val) in o {
            if let Some(s) = val.as_str() {
                p.set.insert(k.clone(), s.to_string());
            }
        }
    }
    p.age = v.get("age").and_then(|a| a.as_u64()).map(|a| a as u32);
    p.says = v.get("says").and_then(|s| s.as_str()).unwrap_or("").to_string();
    (!p.set.is_empty() || p.age.is_some()).then_some(p)
}

/// The person says what to change. Guarded as typed, then (maybe) the Chat lane
/// reads it; the patch is applied under the same guards and a new round is drawn.
pub async fn portrait_say_in(rs: &RenderState, lib: &LibraryState, llm: &crate::llm::LlmState, sid: &str, text: &str) -> RR<Step> {
    let text = text.trim();
    if text.is_empty() {
        return Err(RenderError { code: "nothing-said".into(), words: "Say what to change, or pick one to vary.".into() });
    }
    let v = refine::view(dir_of(rs), sid)?;
    let cur = v.rounds.iter().find(|r| r.n == v.current).ok_or("This session has no rounds.".to_string())?;
    // The words, before any model sees them.
    refine::age_asked(text, cur.look.age)?;
    let batch = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        batch_size(&conn)
    };
    let patch = model_patch(llm, &cur.look, text).await;
    let n = refine::feedback(dir_of(rs), sid, text, patch, batch)?;
    let job = submit_round(rs, sid, n)?;
    Ok(Step { view: refine::view(dir_of(rs), sid)?, job })
}

pub fn portrait_vary_in(rs: &RenderState, lib: &LibraryState, sid: &str, sha: &str) -> RR<Step> {
    let batch = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        batch_size(&conn)
    };
    let n = refine::vary(dir_of(rs), sid, sha, batch)?;
    let job = submit_round(rs, sid, n)?;
    Ok(Step { view: refine::view(dir_of(rs), sid)?, job })
}

pub fn portrait_back_in(rs: &RenderState, sid: &str, n: u32) -> RR<SessionView> {
    refine::step_back(dir_of(rs), sid, n)?;
    Ok(refine::view(dir_of(rs), sid)?)
}

/// Adopt one picture: onto the card (through the seam) or the draft, only now,
/// only because the person said so. An existing portrait asks first.
pub fn portrait_accept_in(rs: &RenderState, lib: &LibraryState, sid: &str, n: u32, sha: &str, replace: bool) -> RR<SessionView> {
    let v = refine::view(dir_of(rs), sid)?;
    let (mime, bytes) = refine::accept_peek(dir_of(rs), sid, n, sha)?;
    let _ = mime;
    let sha_plain = sha.strip_prefix("sha256:").unwrap_or(sha).to_string();
    let target = match v.subject_key.split_once(':') {
        Some(("card", id)) => id.to_string(),
        Some(("draft", id)) => format!("draft:{id}"),
        _ => return Err(RenderError { code: "bad-subject".into(), words: "This session isn't for a character or a draft.".into() }),
    };
    {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        crate::seam::hand_back_attach(&conn, &render::contract::plugin(), &crate::seam::Attach { target: target.clone(), kind: "portrait".into(), sha256: sha_plain.clone(), bytes: bytes.clone(), replace })?;
    }
    // Only now is the session closed and the look remembered for stale marking.
    refine::accept(dir_of(rs), sid, n, sha)?;
    let face = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        face_for_key(&conn, &v.subject_key, None)?
    };
    refine::record_adopted(dir_of(rs), &face.root, &sha_plain, &face::look_hash(&face), Some(sid))?;
    Ok(refine::view(dir_of(rs), sid)?)
}

// ───────────────────────── stale, and the hooks ─────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PortraitState {
    /// A portrait the plugin made and the person accepted exists for this character.
    pub made: bool,
    /// The card's look changed since: a new picture would differ.
    pub stale: bool,
    pub session: Option<String>,
    /// Whether the backend is set up, so a screen can say what "Make a portrait" will do.
    pub backend: bool,
}

pub fn portrait_state_in(rs: &RenderState, lib: &LibraryState, key: &str) -> RR<PortraitState> {
    let face = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        face_for_key(&conn, key, None)?
    };
    let ad = refine::adopted(dir_of(rs), &face.root);
    Ok(PortraitState {
        made: ad.is_some(),
        stale: ad.as_ref().is_some_and(|a| a.look_hash != face::look_hash(&face)),
        session: portrait_latest_in(rs, key),
        backend: connect::load_slot(&rs.dir, DEFAULT_SLOT).is_some(),
    })
}

/// After a draft is saved as a card (or a new version): when the matching switch
/// is on, queue a batch to look at. Never adopts, never fails the save.
pub fn after_save_in(rs: &RenderState, lib: &LibraryState, prev: Option<&str>, new_id: &str) -> Option<String> {
    let go = || -> Result<Option<String>, RenderError> {
        let (new_face, on_new, on_redo, had) = {
            let conn = lib.db.lock().map_err(|e| e.to_string())?;
            let f = face_for_card(&conn, new_id, None)?;
            (f, is_on(&conn, "render.auto_portrait"), is_on(&conn, "render.auto_rerender"), prev.is_some())
        };
        let ad = refine::adopted(dir_of(rs), &new_face.root);
        let fire = if had || ad.is_some() { on_redo && ad.is_some_and(|a| a.look_hash != face::look_hash(&new_face)) } else { on_new && prev.is_none() };
        if !fire || connect::load_slot(&rs.dir, DEFAULT_SLOT).is_none() {
            return Ok(None);
        }
        Ok(portrait_start_in(rs, lib, &format!("card:{new_id}"), None)?.job)
    };
    match go() {
        Ok(j) => j,
        Err(e) => {
            log::info!("[render] no portrait draft after save: {}", e.words);
            None
        }
    }
}

/// Run a job in the background; the screen looks again.
pub fn kick(dir: PathBuf, job: String) {
    tauri::async_runtime::spawn(async move {
        render::process(&dir, &job).await;
    });
}

/// A stored picture as a `data:` URL (the panel asks here; it keeps no copy of its own).
pub fn artifact_url_in(rs: &RenderState, sha: &str) -> Option<String> {
    use base64::Engine as _;
    store::get_blob(dir_of(rs), sha).map(|(m, b)| format!("data:{m};base64,{}", base64::engine::general_purpose::STANDARD.encode(b)))
}

// ───────────────────────── Tauri ─────────────────────────

type Lib<'a> = tauri::State<'a, LibraryState>;
type Rs<'a> = tauri::State<'a, RenderState>;

#[tauri::command]
pub fn render_slot_get(rs: Rs<'_>) -> SlotView {
    slot_view_in(&rs)
}

#[tauri::command]
pub fn render_slot_save(kind: String, url: String, raisable: bool, checkpoint: String, rs: Rs<'_>) -> RR<SlotView> {
    slot_save_in(&rs, &kind, &url, raisable, &checkpoint, 0)
}

#[tauri::command]
pub async fn render_slot_validate(rs: Rs<'_>) -> RR<SlotView> {
    let dir = rs.dir.clone();
    let out = slot_validate_in(&rs).await?;
    for j in render::queued(&dir) {
        kick(dir.clone(), j);
    }
    Ok(out)
}

#[tauri::command]
pub fn render_slot_ack(rs: Rs<'_>) -> RR<SlotView> {
    slot_ack_in(&rs)
}

#[tauri::command]
pub fn render_slot_raise(rs: Rs<'_>) -> RR<()> {
    slot_raise_in(&rs)
}

#[tauri::command]
pub fn render_portrait_start(key: String, session: Option<String>, rs: Rs<'_>, lib: Lib<'_>) -> RR<SessionView> {
    let step = portrait_start_in(&rs, &lib, &key, session.as_deref())?;
    if let Some(j) = step.job {
        kick(rs.dir.clone(), j);
    }
    Ok(step.view)
}

#[tauri::command]
pub fn render_portrait_get(session_id: String, rs: Rs<'_>) -> RR<SessionView> {
    portrait_view_in(&rs, &session_id)
}

#[tauri::command]
pub fn render_portrait_latest(key: String, rs: Rs<'_>) -> Option<String> {
    portrait_latest_in(&rs, &key)
}

#[tauri::command]
pub async fn render_portrait_say(session_id: String, text: String, rs: Rs<'_>, lib: Lib<'_>, llm: tauri::State<'_, crate::llm::LlmState>) -> RR<SessionView> {
    let step = portrait_say_in(&rs, &lib, &llm, &session_id, &text).await?;
    if let Some(j) = step.job {
        kick(rs.dir.clone(), j);
    }
    Ok(step.view)
}

#[tauri::command]
pub fn render_portrait_vary(session_id: String, sha: String, rs: Rs<'_>, lib: Lib<'_>) -> RR<SessionView> {
    let step = portrait_vary_in(&rs, &lib, &session_id, &sha)?;
    if let Some(j) = step.job {
        kick(rs.dir.clone(), j);
    }
    Ok(step.view)
}

#[tauri::command]
pub fn render_portrait_back(session_id: String, round: u32, rs: Rs<'_>) -> RR<SessionView> {
    portrait_back_in(&rs, &session_id, round)
}

#[tauri::command]
pub fn render_portrait_accept(session_id: String, round: u32, sha: String, replace: bool, rs: Rs<'_>, lib: Lib<'_>) -> RR<SessionView> {
    portrait_accept_in(&rs, &lib, &session_id, round, &sha, replace)
}

#[tauri::command]
pub fn render_portrait_state(key: String, rs: Rs<'_>, lib: Lib<'_>) -> RR<PortraitState> {
    portrait_state_in(&rs, &lib, &key)
}

#[tauri::command]
pub fn render_artifact_get(sha: String, rs: Rs<'_>) -> Option<String> {
    artifact_url_in(&rs, &sha)
}

#[tauri::command]
pub fn plugins_get() -> Vec<crate::plugins::PluginRow> {
    crate::plugins::ALL.to_vec()
}
