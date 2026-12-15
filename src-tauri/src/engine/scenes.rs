//! Scenes (SCENE-ENGINE §4, step S3): the entity, the By hand form's storage,
//! scenario YAML import, and escalation patterns as default clock shapes.
//!
//! A scene is built around roles (slots), not characters: people, context,
//! tension, charge and opener, with optional beats and a small scene pack of
//! tracks. Readings belong to characters; a scene only binds roles to them,
//! and its charge is computed from whoever is bound. Nothing here plays a
//! scene yet (S5) or reads one with a model (S4).

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};


/// library.db v9.
pub const SCENES_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS scene (
    id          TEXT PRIMARY KEY,
    title       TEXT NOT NULL,
    body_json   TEXT NOT NULL,
    origin      TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);
";

/// library.db v10: a session remembers the scene it plays (S5).
pub const SCENES_SCHEMA_V10: &str = "ALTER TABLE chat_session ADD COLUMN scene_id TEXT;";

/// library.db v11: a scene's narration remembers which beat it told, so the
/// tracks can be worked out again from the log (and Rewind folds them back).
pub const SCENES_SCHEMA_V11: &str = "ALTER TABLE chat_message ADD COLUMN beat TEXT;";

const ROLE_KINDS: &[&str] = &["pc", "npc", "hand-of-fate", "gm"];

/// Who fills a seat: one of the psychology mod's sample cast, or a card in
/// the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemberKind {
    Sample,
    Library,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberRef {
    pub kind: MemberKind,
    pub id: String,
}

impl MemberRef {
    pub fn key(&self) -> String {
        match self.kind {
            MemberKind::Sample => format!("sample:{}", self.id),
            MemberKind::Library => format!("library:{}", self.id),
        }
    }
}

/// A situation as the clock and the lane read it.
#[derive(Debug, Clone, PartialEq)]
pub struct SituationRef {
    pub id: String,
    pub name: String,
    /// low | moderate | high | extreme
    pub intensity: String,
    pub escalation_pattern: String,
}

/// The catalog a scene is written against (split S7): its situations, the
/// wants a seat may ask for, the sample cast and the charge between bound
/// seats. The psychology mod gives it (`Mod::scene_catalog`), so the engine
/// names no mod. Without one, a scene keeps what it was given, its clock
/// takes the author's shape or the default, and nothing is charged.
pub trait Catalog: Sync {
    fn situation(&self, id: &str) -> Option<SituationRef>;
    fn is_want(&self, id: &str) -> bool;
    fn has_sample(&self, id: &str) -> bool;
    /// The cast matrix of these members (two or more), as JSON for the view.
    fn charge(&self, conn: &Connection, members: &[MemberRef]) -> Result<serde_json::Value, String>;
}
const SHAPES: &[&str] = &["acute", "building", "slow-burn", "cyclical"];
const BANDS: &[&str] = &["high", "low", "empty"];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Role {
    /// "the host", "the thief", "you".
    pub name: String,
    /// pc | npc | hand-of-fate | gm
    pub kind: String,
    /// The role note, as the Glass Table writes them ("You are Celeste…").
    pub note: String,
    /// GM-tier facts this role holds. Never emitted.
    pub knows: String,
    /// Primitives the role should bring, for casting an open seat.
    pub wants: Vec<String>,
    /// Who fills it, if anyone yet.
    pub bound: Option<MemberRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Context {
    pub place: String,
    pub time: String,
    pub mood: String,
    /// The room in prose: what's there, the exits, what someone might reach for.
    pub setting: String,
    /// Context tags as the author wrote them (Seams taxonomy later, §4.5).
    /// Empty means "No context declared"; nothing is inferred.
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tension {
    /// The author's words for what's at stake.
    pub stakes: String,
    /// Situation ids from the archetypes pack.
    pub situations: Vec<String>,
    /// Ids an imported scenario named that the catalog doesn't have. Kept so
    /// nothing is lost; they add no pressure.
    pub unlisted: Vec<String>,
    /// GM-tier. Never emitted.
    pub secret: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChargeTarget {
    /// Two role names.
    pub between: Vec<String>,
    /// The pair label the author wants, e.g. "Straight conflict".
    pub want: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Charge {
    /// The author's words: "everyone performs; someone is lying".
    pub intent: String,
    pub targets: Vec<ChargeTarget>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opener {
    /// With {{char}} / {{user}} macros.
    pub text: String,
    pub alternates: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trigger {
    /// turn | band
    pub kind: String,
    /// For `turn`: the turn it fires on.
    pub turn: Option<u32>,
    /// For `band`: the track and the band it fires in (high | low | empty).
    pub track: Option<String>,
    pub band: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Change {
    pub track: String,
    pub delta: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Beat {
    pub name: String,
    pub text: String,
    pub trigger: Trigger,
    pub changes: Vec<Change>,
    pub repeatable: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: String,
    pub name: String,
    pub note: String,
    pub start: f64,
    pub min: f64,
    pub max: f64,
    /// Band edges: high above, low below, empty below.
    pub high_above: Option<f64>,
    pub low_below: Option<f64>,
    pub empty_below: Option<f64>,
    /// Change per turn.
    pub drift: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clock {
    /// How many turns the scene runs before it should land.
    pub turns: Option<u32>,
    /// The author's shape; `None` takes the default from the situations.
    pub shape: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub id: String,
    pub title: String,
    pub logline: String,
    pub roles: Vec<Role>,
    pub context: Context,
    pub tension: Tension,
    pub charge: Charge,
    pub opener: Opener,
    pub beats: Vec<Beat>,
    pub tracks: Vec<Track>,
    pub clock: Clock,
    /// Plain-words end conditions.
    pub ends: Vec<String>,
    /// authored | imported | greeting | derived
    pub origin: String,
    /// The file an imported scene came from.
    pub source: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SceneSummary {
    pub id: String,
    pub title: String,
    pub logline: String,
    pub roles: usize,
    pub origin: String,
    pub updated_at: String,
}

/// The clock's shape and where it came from.
#[derive(Debug, Clone, Serialize)]
pub struct ClockShape {
    pub shape: String,
    /// author | situation | none
    pub from: String,
    /// The situation that set it, when one did.
    pub situation: Option<String>,
    /// low | moderate | high | extreme
    pub intensity: String,
    /// Pressure per turn, 1..=turns (or 12 when the scene sets no length).
    pub curve: Vec<f64>,
}

/// A scene with what the engine reads from it.
#[derive(Debug, Clone, Serialize)]
pub struct SceneView {
    pub scene: Scene,
    pub clock: ClockShape,
    /// The cast matrix of the bound roles, when two or more are bound.
    pub charge: Option<serde_json::Value>,
    /// Role name per member key, for showing the matrix as roles.
    pub role_of: Vec<(String, String)>,
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// ───────────────────────── escalation ─────────────────────────

fn intensity_base(intensity: &str) -> f64 {
    match intensity {
        "low" => 0.25,
        "high" => 0.75,
        "extreme" => 1.0,
        _ => 0.5,
    }
}

/// Situation pressure at `turn` of `max_turns`: a port of `body.py`'s
/// `compute_escalation`. Acute holds; building ramps to 1.5×; slow burn
/// stays at 0.3× for the first 60% and then jumps to 1.5×; cyclical peaks
/// every 4 turns.
pub fn escalation(shape: &str, intensity: &str, turn: u32, max_turns: u32) -> f64 {
    let base = intensity_base(intensity);
    let progress = turn as f64 / max_turns.max(1) as f64;
    match shape {
        "building" => base * (1.0 + progress).min(1.5),
        "slow-burn" => {
            if progress < 0.6 {
                base * 0.3
            } else {
                base * 1.5
            }
        }
        "cyclical" => base * (0.5 + 0.5 * (turn as f64 * std::f64::consts::PI / 4.0).sin()),
        _ => base,
    }
}

pub const INTENSITY_ORDER: &[&str] = &["low", "moderate", "high", "extreme"];

/// The clock's shape: the author's, else the escalation pattern of the
/// scene's most intense situation (the first one on a tie).
pub fn clock_shape(s: &Scene, cat: Option<&dyn Catalog>) -> ClockShape {
    let strongest = s
        .tension
        .situations
        .iter()
        .filter_map(|id| cat.and_then(|c| c.situation(id)))
        .fold(None, |best: Option<SituationRef>, sit| {
            let rank = |x: &SituationRef| INTENSITY_ORDER.iter().position(|i| *i == x.intensity).unwrap_or(1);
            match best {
                Some(b) if rank(&b) >= rank(&sit) => Some(b),
                _ => Some(sit),
            }
        });
    let (shape, from, situation, intensity) = match (&s.clock.shape, strongest) {
        (Some(shape), sit) => (
            shape.clone(),
            "author".to_string(),
            None,
            sit.map(|x| x.intensity.clone()).unwrap_or_else(|| "moderate".into()),
        ),
        (None, Some(sit)) => (sit.escalation_pattern, "situation".into(), Some(sit.id), sit.intensity),
        (None, None) => ("acute".into(), "none".into(), None, "moderate".into()),
    };
    let turns = s.clock.turns.unwrap_or(12).clamp(1, 200);
    let curve = (1..=turns).map(|t| (escalation(&shape, &intensity, t, turns) * 1000.0).round() / 1000.0).collect();
    ClockShape { shape, from, situation, intensity, curve }
}

// ───────────────────────── checks ─────────────────────────

fn slug(name: &str) -> String {
    let s: String = name.trim().to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    s.split('_').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("_")
}

fn trimmed(v: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in v.iter().map(|x| x.trim()).filter(|x| !x.is_empty()) {
        if !out.iter().any(|o| o == x) {
            out.push(x.to_string());
        }
    }
    out
}

/// Tidy a scene before it's stored: known kinds and shapes, catalog ids,
/// no blank rows. What the catalog doesn't know moves to `unlisted` rather
/// than being dropped.
pub fn tidy(mut s: Scene, cat: Option<&dyn Catalog>) -> Result<Scene, String> {
    // An empty title stays empty: the form shows "Untitled scene" in its place.
    s.title = s.title.trim().to_string();
    s.roles.retain(|r| !(r.name.trim().is_empty() && r.note.trim().is_empty() && r.bound.is_none()));
    for r in &mut s.roles {
        r.name = r.name.trim().to_string();
        if !ROLE_KINDS.contains(&r.kind.as_str()) {
            r.kind = "npc".into();
        }
        r.wants = trimmed(&r.wants).into_iter().filter(|w| cat.is_none_or(|c| c.is_want(w))).collect();
    }
    s.context.tags = trimmed(&s.context.tags);
    let mut unlisted = trimmed(&s.tension.unlisted);
    let mut known = Vec::new();
    for id in trimmed(&s.tension.situations) {
        if cat.is_none_or(|c| c.situation(&id).is_some()) {
            known.push(id);
        } else if !unlisted.contains(&id) {
            unlisted.push(id);
        }
    }
    s.tension.situations = known;
    s.tension.unlisted = unlisted;
    s.charge.targets.retain(|t| t.between.len() == 2 && t.between.iter().all(|b| !b.trim().is_empty()));
    s.opener.alternates = trimmed(&s.opener.alternates);
    s.beats.retain(|b| !(b.name.trim().is_empty() && b.text.trim().is_empty()));
    for b in &mut s.beats {
        if b.trigger.kind != "band" {
            b.trigger.kind = "turn".into();
            b.trigger.track = None;
            b.trigger.band = None;
        } else if !b.trigger.band.as_deref().is_some_and(|x| BANDS.contains(&x)) {
            b.trigger.band = Some("high".into());
        }
    }
    s.tracks.retain(|t| !t.id.trim().is_empty() || !t.name.trim().is_empty());
    for t in &mut s.tracks {
        // Beats name a track by id; one written by hand gets it from its name.
        if t.id.trim().is_empty() {
            t.id = slug(&t.name);
        }
    }
    if let Some(shape) = &s.clock.shape {
        if !SHAPES.contains(&shape.as_str()) {
            s.clock.shape = None;
        }
    }
    s.ends = trimmed(&s.ends);
    if s.origin.is_empty() {
        s.origin = "authored".into();
    }
    Ok(s)
}

// ───────────────────────── storage ─────────────────────────

pub fn new_scene(conn: &Connection, title: &str, cat: Option<&dyn Catalog>) -> Result<Scene, String> {
    let t = now();
    let s = Scene {
        id: uuid::Uuid::new_v4().to_string(),
        title: title.trim().to_string(),
        roles: vec![Role { name: "you".into(), kind: "pc".into(), ..Role::default() }],
        origin: "authored".into(),
        created_at: t.clone(),
        updated_at: t,
        ..Scene::default()
    };
    save(conn, s, cat)
}

pub fn save(conn: &Connection, s: Scene, cat: Option<&dyn Catalog>) -> Result<Scene, String> {
    let mut s = tidy(s, cat)?;
    if s.id.is_empty() {
        s.id = uuid::Uuid::new_v4().to_string();
    }
    let t = now();
    if s.created_at.is_empty() {
        s.created_at = t.clone();
    }
    s.updated_at = t;
    let body = serde_json::to_string(&s).map_err(err)?;
    conn.execute(
        "INSERT INTO scene (id, title, body_json, origin, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET title = ?2, body_json = ?3, origin = ?4, updated_at = ?6",
        params![s.id, s.title, body, s.origin, s.created_at, s.updated_at],
    )
    .map_err(err)?;
    Ok(s)
}

pub fn get(conn: &Connection, id: &str) -> Result<Scene, String> {
    let body: String = conn
        .query_row("SELECT body_json FROM scene WHERE id = ?1", params![id], |r| r.get(0))
        .optional()
        .map_err(err)?
        .ok_or("That scene isn't here any more.")?;
    serde_json::from_str(&body).map_err(err)
}

pub fn list(conn: &Connection) -> Result<Vec<SceneSummary>, String> {
    let mut st = conn.prepare("SELECT body_json FROM scene ORDER BY updated_at DESC").map_err(err)?;
    let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(err)?;
    let mut out = Vec::new();
    for body in rows {
        let s: Scene = serde_json::from_str(&body.map_err(err)?).map_err(err)?;
        out.push(SceneSummary {
            id: s.id,
            title: s.title,
            logline: s.logline,
            roles: s.roles.len(),
            origin: s.origin,
            updated_at: s.updated_at,
        });
    }
    Ok(out)
}

pub fn delete(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM scene WHERE id = ?1", params![id]).map_err(err)?;
    Ok(())
}

/// A scene with its clock and, when two or more roles are bound, the cast
/// matrix of whoever fills them. Bindings to characters that are gone are
/// left out of the matrix rather than failing the whole view.
pub fn view(conn: &Connection, s: Scene, cat: Option<&dyn Catalog>) -> Result<SceneView, String> {
    let clock = clock_shape(&s, cat);
    let mut members: Vec<MemberRef> = Vec::new();
    let mut role_of = Vec::new();
    for r in &s.roles {
        if let Some(m) = &r.bound {
            let ok = match m.kind {
                MemberKind::Sample => cat.is_some_and(|c| c.has_sample(&m.id)),
                MemberKind::Library => conn
                    .query_row("SELECT 1 FROM character WHERE id = ?1", params![m.id], |_| Ok(()))
                    .optional()
                    .map_err(err)?
                    .is_some(),
            };
            if ok && !members.contains(m) {
                role_of.push((m.key(), if r.name.is_empty() { "someone".into() } else { r.name.clone() }));
                members.push(m.clone());
            }
        }
    }
    let charge = match cat {
        Some(c) if members.len() >= 2 => Some(c.charge(conn, &members)?),
        _ => None,
    };
    Ok(SceneView { scene: s, clock, charge, role_of })
}

// ───────────────────────── in play (S5) ─────────────────────────

/// The library characters a scene's seats name, in seat order, once each.
/// Sample-cast seats have no card to speak from, and the player's own seat
/// is the player.
fn playable(conn: &Connection, s: &Scene) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = Vec::new();
    for r in s.roles.iter().filter(|r| r.kind != "pc") {
        let Some(m) = r.bound.as_ref().filter(|m| m.kind == MemberKind::Library) else { continue };
        let here = conn
            .query_row("SELECT 1 FROM character WHERE id = ?1", params![m.id], |_| Ok(()))
            .optional()
            .map_err(err)?
            .is_some();
        if here && !out.iter().any(|(id, _)| *id == m.id) {
            out.push((m.id.clone(), r.name.clone()));
        }
    }
    Ok(out)
}

/// Start a chat session from a scene: its library seats are the cast, and
/// its opener (if any) is the first line, told as the scene's narration.
pub fn start_session(conn: &Connection, scene_id: &str, user_name: &str) -> Result<crate::chat::SessionView, String> {
    let s = get(conn, scene_id)?;
    let seats = playable(conn, &s)?;
    if seats.is_empty() {
        return Err("Fill at least one seat with someone from your library to play this. The sample cast has no cards to speak from.".into());
    }
    let ids: Vec<String> = seats.iter().map(|(id, _)| id.clone()).collect();
    let view = crate::chat::create_session(conn, &ids, None, user_name)?;
    if !s.title.trim().is_empty() {
        conn.execute("UPDATE chat_session SET title = ?2 WHERE id = ?1", params![view.id, s.title.trim()]).map_err(err)?;
    }
    conn.execute("UPDATE chat_session SET scene_id = ?2 WHERE id = ?1", params![view.id, s.id]).map_err(err)?;
    let first = view.cast.first().map(|c| c.name.clone()).unwrap_or_default();
    let opener = crate::chat::resolve_macros(&s.opener.text, &first, &view.user_name);
    if !opener.trim().is_empty() {
        crate::chat::append(conn, &view.id, "scene", None, opener.trim())?;
    }
    crate::chat::get_session(conn, &view.id)
}

/// The scene a session plays, if it has one that still exists.
pub fn of_session(conn: &Connection, session_id: &str) -> Option<Scene> {
    let id: Option<String> = conn
        .query_row("SELECT scene_id FROM chat_session WHERE id = ?1", params![session_id], |r| r.get(0))
        .ok()
        .flatten();
    get(conn, &id?).ok()
}

/// Where the scene is on its clock: the turn (characters' replies so far,
/// plus the one being written) and the pressure at that turn.
pub fn pressure_now(s: &Scene, replies: usize, cat: Option<&dyn Catalog>) -> (u32, f64) {
    let c = clock_shape(s, cat);
    let turns = c.curve.len().max(1);
    let turn = (replies + 1).min(turns);
    (turn as u32, c.curve.get(turn - 1).copied().unwrap_or(0.0))
}

/// Beats told in one turn at most, so a chain of beats can't run away.
const MAX_BEATS_PER_TURN: usize = 3;

/// A beat's key in the log: its name, else its place in the list.
fn beat_key(i: usize, b: &Beat) -> String {
    match b.name.trim() {
        "" => format!("#{}", i + 1),
        n => n.to_string(),
    }
}

/// What the log says has happened: the turn (characters' replies so far)
/// and each beat told, with the turn it was told after.
fn told_in(history: &[crate::chat::ChatMessage]) -> (u32, Vec<(u32, String)>) {
    let mut turn = 0;
    let mut told = Vec::new();
    let mut prev: Option<&crate::chat::ChatMessage> = None;
    for m in history {
        // A character voicing the outcome of its own roll is still the
        // turn in which it made the attempt.
        let own_roll = prev.is_some_and(|p| p.kind == "check" && p.character_id.is_some() && p.character_id == m.character_id);
        prev = Some(m);
        match (m.kind.as_str(), &m.beat) {
            ("npc", _) if own_roll => {}
            ("npc", _) => turn += 1,
            ("scene", Some(b)) => told.push((turn, b.clone())),
            _ => {}
        }
    }
    (turn, told)
}

fn track_index(s: &Scene, id: Option<&str>) -> Option<usize> {
    let id = id?;
    s.tracks.iter().position(|t| t.id == id || t.name == id)
}

fn clamp_to(t: &Track, v: f64) -> f64 {
    v.max(t.min.min(t.max)).min(t.max.max(t.min))
}

/// The band a value sits in. Empty is below low, so it counts as low too.
fn band_of(t: &Track, v: f64) -> Option<&'static str> {
    if t.empty_below.is_some_and(|e| v < e) {
        Some("empty")
    } else if t.low_below.is_some_and(|e| v < e) {
        Some("low")
    } else if t.high_above.is_some_and(|e| v > e) {
        Some("high")
    } else {
        None
    }
}

fn in_band(t: &Track, v: f64, band: &str) -> bool {
    match band_of(t, v) {
        Some("empty") => band == "empty" || band == "low",
        Some(b) => b == band,
        None => false,
    }
}

/// Track values after each turn, from 0 (the start) to `turn`: each turn
/// adds its drift, then the changes of the beats told after it.
fn run_tracks(s: &Scene, turn: u32, told: &[(u32, String)]) -> Vec<Vec<f64>> {
    let mut v: Vec<f64> = s.tracks.iter().map(|t| clamp_to(t, t.start)).collect();
    let mut out = Vec::new();
    for at in 0..=turn {
        if at > 0 {
            for (x, t) in v.iter_mut().zip(&s.tracks) {
                *x = clamp_to(t, *x + t.drift);
            }
        }
        for (_, key) in told.iter().filter(|(when, _)| *when == at) {
            let Some(b) = s.beats.iter().enumerate().find(|(i, b)| beat_key(*i, b) == *key).map(|(_, b)| b) else { continue };
            for c in &b.changes {
                if let Some(i) = track_index(s, Some(&c.track)) {
                    v[i] = clamp_to(&s.tracks[i], v[i] + c.delta);
                }
            }
        }
        out.push(v.clone());
    }
    out
}

/// The first beat due now, if any: a turn beat on its turn (a repeatable
/// one on every multiple of it), or a band beat whose track is in its band
/// (a repeatable one again each time the track comes back into it). A beat
/// is told once per turn at most.
fn due(s: &Scene, turn: u32, told: &[(u32, String)]) -> Option<usize> {
    let runs = run_tracks(s, turn, told);
    let now = runs.last()?;
    let before = &runs[runs.len().saturating_sub(2)];
    s.beats.iter().enumerate().position(|(i, b)| {
        let key = beat_key(i, b);
        if told.iter().any(|(t, k)| *t == turn && *k == key) {
            return false;
        }
        let ever = told.iter().any(|(_, k)| *k == key);
        match b.trigger.kind.as_str() {
            "band" => {
                let Some(ti) = track_index(s, b.trigger.track.as_deref()) else { return false };
                let band = b.trigger.band.as_deref().unwrap_or("high");
                let t = &s.tracks[ti];
                in_band(t, now[ti], band) && (!ever || (b.repeatable && !in_band(t, before[ti], band)))
            }
            _ => match b.trigger.turn {
                Some(n) if n > 0 && b.repeatable => turn % n == 0,
                Some(n) if n > 0 => !ever && turn >= n,
                _ => false,
            },
        }
    })
}

/// After a character's reply: tell whatever beats are now due, as the
/// scene's narration. Returns how many were told.
pub fn advance(conn: &Connection, session_id: &str) -> Result<usize, String> {
    let Some(s) = of_session(conn, session_id) else { return Ok(0) };
    if s.beats.is_empty() {
        return Ok(0);
    }
    let view = crate::chat::get_session(conn, session_id)?;
    let (turn, mut told) = told_in(&view.messages);
    if turn == 0 {
        return Ok(0);
    }
    let first = view.cast.first().map(|c| c.name.clone()).unwrap_or_default();
    let mut n = 0;
    while n < MAX_BEATS_PER_TURN {
        let Some(i) = due(&s, turn, &told) else { break };
        let key = beat_key(i, &s.beats[i]);
        tell(conn, session_id, &s, i, &first, &view.user_name, false)?;
        log::info!("[scene] {} turn {turn}: {key}", s.title);
        told.push((turn, key));
        n += 1;
    }
    Ok(n)
}

/// Tell one beat now, as the scene's narration. `test` marks the line as a
/// designer's test (◇ TEST in the log).
fn tell(conn: &Connection, session_id: &str, s: &Scene, i: usize, first: &str, user: &str, test: bool) -> Result<(), String> {
    let b = &s.beats[i];
    let key = beat_key(i, b);
    let raw = if b.text.trim().is_empty() { b.name.trim() } else { b.text.trim() };
    let text = crate::chat::resolve_macros(raw, first, user);
    let m = crate::chat::append(conn, session_id, "scene", None, text.trim())?;
    conn.execute("UPDATE chat_message SET beat = ?2, test = ?3 WHERE id = ?1", params![m.id, key, i64::from(test)]).map_err(err)?;
    Ok(())
}

/// A beat as the designer's Beats tab shows it.
#[derive(Debug, Clone, Serialize)]
pub struct BeatNow {
    pub key: String,
    pub name: String,
    /// The cue in plain words: "turn 8", "every 8 turns", "when Food Supply is low".
    pub cue: String,
    /// waiting | fired | test-fired
    pub state: String,
    /// The line it was last told in, if it has been.
    pub message_id: Option<String>,
}

/// A beat's cue in plain words. Mirrors `due`: any kind but `band` is a turn beat.
fn cue_of(s: &Scene, b: &Beat) -> String {
    if b.trigger.kind == "band" {
        let track = match track_index(s, b.trigger.track.as_deref()) {
            Some(i) => s.tracks[i].name.clone(),
            None => b.trigger.track.clone().unwrap_or_default(),
        };
        // Mid-sentence: "when the tide is high", not "when The tide is high".
        let track = match track.strip_prefix("The ") {
            Some(rest) => format!("the {rest}"),
            None => track,
        };
        return format!("when {track} is {}", b.trigger.band.as_deref().unwrap_or("high"));
    }
    match b.trigger.turn {
        Some(1) if b.repeatable => "every turn".into(),
        Some(n) if b.repeatable => format!("every {n} turns"),
        Some(n) => format!("turn {n}"),
        None => "no turn set".into(),
    }
}

/// The session's scene beats and where each stands in the log.
pub fn beats_now(conn: &Connection, session_id: &str) -> Result<Vec<BeatNow>, String> {
    let Some(s) = of_session(conn, session_id) else { return Ok(Vec::new()) };
    let log = crate::chat::messages(conn, session_id)?;
    Ok(s
        .beats
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let key = beat_key(i, b);
            let last = log.iter().rev().find(|m| m.beat.as_deref() == Some(key.as_str()));
            let (state, message_id) = match last {
                Some(m) if m.test => ("test-fired", Some(m.id.clone())),
                Some(m) => ("fired", Some(m.id.clone())),
                None => ("waiting", None),
            };
            let name = match b.name.trim() {
                "" => key.clone(),
                n => n.to_string(),
            };
            BeatNow { cue: cue_of(&s, b), key, name, state: state.into(), message_id }
        })
        .collect())
}

/// Tell a beat now, out of its turn, exactly as `advance` would tell it.
/// A beat that is not repeatable can be told once.
pub fn fire_beat(conn: &Connection, session_id: &str, key: &str, test: bool) -> Result<crate::chat::SessionView, String> {
    let s = of_session(conn, session_id).ok_or("This session isn't playing a scene.")?;
    let i = s.beats.iter().enumerate().position(|(i, b)| beat_key(i, b) == key).ok_or("This scene has no beat with that name.")?;
    let view = crate::chat::get_session(conn, session_id)?;
    if !s.beats[i].repeatable && told_in(&view.messages).1.iter().any(|(_, k)| k == key) {
        return Err("That beat has already been told.".into());
    }
    let first = view.cast.first().map(|c| c.name.clone()).unwrap_or_default();
    tell(conn, session_id, &s, i, &first, &view.user_name, test)?;
    log::info!("[scene] {} fired {key} (test: {test})", s.title);
    crate::chat::get_session(conn, session_id)
}

#[derive(Debug, Clone, Serialize)]
pub struct TrackNow {
    pub id: String,
    pub name: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    /// high | low | empty, or none
    pub band: Option<String>,
}

/// A scene in play, as it stands: for the session's Scene panel and the
/// prompt. `pressure` is for the reply about to be written.
#[derive(Debug, Clone, Serialize)]
pub struct SceneNow {
    pub scene_id: String,
    pub title: String,
    pub logline: String,
    pub place: String,
    pub time: String,
    pub mood: String,
    /// Characters' replies so far.
    pub turn: u32,
    pub turns: u32,
    pub pressure: f64,
    pub pressing: String,
    pub situations: Vec<String>,
    pub tracks: Vec<TrackNow>,
}

pub fn now_of(s: &Scene, history: &[crate::chat::ChatMessage], cat: Option<&dyn Catalog>) -> SceneNow {
    let (turn, told) = told_in(history);
    let values = run_tracks(s, turn, &told).pop().unwrap_or_default();
    let (_, pressure) = pressure_now(s, turn as usize, cat);
    SceneNow {
        scene_id: s.id.clone(),
        title: s.title.clone(),
        logline: s.logline.clone(),
        place: s.context.place.clone(),
        time: s.context.time.clone(),
        mood: s.context.mood.clone(),
        turn,
        turns: clock_shape(s, cat).curve.len() as u32,
        pressure,
        pressing: pressure_words(pressure).to_string(),
        situations: s.tension.situations.iter().filter_map(|id| cat.and_then(|c| c.situation(id))).map(|x| x.name).collect(),
        tracks: s
            .tracks
            .iter()
            .zip(values)
            .map(|(t, v)| TrackNow {
                id: t.id.clone(),
                name: t.name.clone(),
                value: (v * 100.0).round() / 100.0,
                min: t.min,
                max: t.max,
                band: band_of(t, v).map(str::to_string),
            })
            .collect(),
    }
}

/// The scene a session plays, as it stands now.
pub fn session_now(conn: &Connection, session_id: &str, cat: Option<&dyn Catalog>) -> Result<Option<SceneNow>, String> {
    let Some(s) = of_session(conn, session_id) else { return Ok(None) };
    Ok(Some(now_of(&s, &crate::chat::messages(conn, session_id)?, cat)))
}

/// How hard the scene presses, in words: the model is told the mood, never
/// a number.
pub fn pressure_words(p: f64) -> &'static str {
    match p {
        x if x < 0.3 => "barely, for now",
        x if x < 0.6 => "steadily",
        x if x < 0.9 => "hard",
        _ => "as hard as it will",
    }
}

/// The scene as the speaker's prompt carries it (the state lane). What the
/// author marked GM-only (a role's "knows", the secret) is never included.
pub fn scene_lane(s: &Scene, cast: &[crate::library::CardView], speaker: &crate::library::CardView, user_name: &str, now: &SceneNow) -> String {
    let fill = |t: &str| crate::chat::resolve_macros(t, &speaker.name, user_name);
    let mut lines: Vec<String> = Vec::new();
    if !s.title.trim().is_empty() {
        lines.push(format!("This is \"{}\".", s.title.trim()));
    }
    if !s.logline.trim().is_empty() {
        lines.push(fill(s.logline.trim()));
    }
    let when: Vec<String> = [("Where", &s.context.place), ("When", &s.context.time), ("Mood", &s.context.mood)]
        .iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(k, v)| format!("{k}: {}", v.trim()))
        .collect();
    if !when.is_empty() {
        lines.push(when.join(". ") + ".");
    }
    if !s.context.setting.trim().is_empty() {
        lines.push(fill(s.context.setting.trim()));
    }
    if !s.tension.stakes.trim().is_empty() {
        lines.push(format!("What's at stake: {}", fill(s.tension.stakes.trim())));
    }
    if !now.situations.is_empty() {
        lines.push(format!("Pressing on everyone ({}): {}.", now.pressing, now.situations.join(", ")));
    }
    // Tracks in words, and only the ones in a band: "Food Supply is low".
    let standing: Vec<String> = now
        .tracks
        .iter()
        .filter_map(|t| t.band.as_ref().map(|b| format!("{} is {}", t.name, b)))
        .collect();
    if !standing.is_empty() {
        lines.push(format!("How things stand: {}.", standing.join("; ")));
    }
    // Who is who, when a seat's name says more than the card's.
    let mut seats = Vec::new();
    let mut note = String::new();
    for r in &s.roles {
        let Some(m) = r.bound.as_ref().filter(|m| m.kind == MemberKind::Library) else { continue };
        let Some(c) = cast.iter().find(|c| c.id == m.id) else { continue };
        if c.id == speaker.id && !r.note.trim().is_empty() && note.is_empty() {
            note = fill(r.note.trim());
        }
        if !r.name.trim().is_empty() && !r.name.trim().eq_ignore_ascii_case(c.name.trim()) {
            seats.push(format!("{} is {}", c.name, r.name.trim()));
        }
    }
    if !seats.is_empty() {
        lines.push(seats.join("; ") + ".");
    }
    let mut out = String::new();
    if !lines.is_empty() {
        out.push_str("\n\n## The scene\n");
        out.push_str(&lines.join("\n\n"));
    }
    if !note.is_empty() {
        out.push_str(&format!("\n\n## {}'s part in this scene\n{}", speaker.name, note));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escalation_matches_body_py() {
        // Values from compute_escalation(pattern, intensity, turn, max_turns).
        assert_eq!(escalation("acute", "high", 3, 10), 0.75);
        assert_eq!(escalation("building", "moderate", 5, 10), 0.75);
        assert_eq!(escalation("building", "moderate", 10, 10), 0.75);
        assert!((escalation("building", "moderate", 2, 10) - 0.6).abs() < 1e-12);
        assert!((escalation("slow-burn", "extreme", 5, 10) - 0.3).abs() < 1e-12);
        assert_eq!(escalation("slow-burn", "extreme", 6, 10), 1.5);
        assert!((escalation("cyclical", "low", 2, 10) - 0.25).abs() < 1e-12);
        assert!((escalation("cyclical", "low", 4, 10) - 0.125).abs() < 1e-12);
    }
}
