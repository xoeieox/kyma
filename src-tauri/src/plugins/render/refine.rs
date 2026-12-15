//! The portrait refine session (Erah 11-04): making a portrait is a
//! conversation, not a one-shot. Kyma drafts the look from the card; a small
//! batch renders; the person says what to change in words, or picks one to
//! vary; Kyma updates the look and renders again with the seeds echoed; and
//! **accept** adopts one. Every round is kept (look, seeds, the job and its
//! artifacts), so the person can step back to any of them.
//!
//! What the person types goes through the same guards as everything else:
//! the age floor (`not-adult`), the anchor (recomputed from the age every
//! round, never typed), the weld, and gated-egress. A line that would break
//! one is refused with its reason, in words. Updating the look from words is
//! the host's job (it may ask the Chat lane); this module only validates and
//! applies what comes back, and has a plain no-model fallback.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::contract::{CharRef, Fields, Recipe, Refusal, Request, Seeds, Source, TemplateRef, R};
use super::face::{self, FaceSource};
use super::{store, weld};

/// The look being refined: the age and noun fix the anchor; the rest is words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub age: u32,
    pub noun: String,
    /// Words after the anchor in the subject (species, build, a scar...).
    pub tail: String,
    pub expression: String,
    pub clothing: String,
    pub pose: String,
    pub details: String,
    pub environment: String,
    pub lighting: String,
    pub camera: String,
    pub style: String,
    /// Things the person wants left out; sent as the client negative.
    pub avoid: String,
}

impl Look {
    pub fn from_face(src: &FaceSource) -> R<Look> {
        let f = face::face_fields(src).map_err(|m| Refusal::new("no-stated-age", m))?;
        let age = src.age.unwrap_or(0);
        if age < 18 {
            return Err(Refusal::new("not-adult", "This character is not an adult; Kyma won't render them."));
        }
        Ok(Look {
            age,
            noun: src.noun().into(),
            tail: face::subject_tail(src),
            expression: f.expression,
            clothing: f.clothing,
            pose: f.pose,
            details: f.details,
            environment: f.environment,
            lighting: f.lighting,
            camera: f.camera,
            style: f.style,
            avoid: String::new(),
        })
    }
    pub fn fields(&self) -> Fields {
        let anchor = weld::anchor_text(self.age, &self.noun);
        Fields {
            subject: if self.tail.trim().is_empty() { anchor } else { format!("{anchor}, {}", self.tail.trim()) },
            expression: self.expression.clone(),
            clothing: self.clothing.clone(),
            pose: self.pose.clone(),
            details: self.details.clone(),
            environment: self.environment.clone(),
            lighting: self.lighting.clone(),
            camera: self.camera.clone(),
            style: self.style.clone(),
            negative: self.avoid.clone(),
        }
    }
    fn slot(&mut self, k: &str) -> Option<&mut String> {
        Some(match k {
            "tail" => &mut self.tail,
            "expression" => &mut self.expression,
            "clothing" => &mut self.clothing,
            "pose" => &mut self.pose,
            "details" => &mut self.details,
            "environment" => &mut self.environment,
            "lighting" => &mut self.lighting,
            "camera" => &mut self.camera,
            "style" => &mut self.style,
            "avoid" => &mut self.avoid,
            _ => return None,
        })
    }
}

/// Words that ask for a minor or a childlike look. Not Erah's softener list
/// (that stays empty until ruled); this is the age floor read off the person's words.
const MINOR_WORDS: &[&str] = &[
    "child", "children", "kid", "kids", "teen", "teens", "teenage", "teenaged", "teenager", "adolescent", "minor", "underage", "under-age", "schoolgirl", "schoolboy", "loli", "lolita", "shota", "toddler", "infant", "juvenile",
    "preteen", "pre-teen", "tween", "pubescent", "prepubescent", "youngster", "childlike", "childish",
];

fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !(c.is_alphanumeric() || c == '-')).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

fn not_adult(why: &str) -> Refusal {
    Refusal::new("not-adult", format!("That asks for a look younger than an adult ({why}); Kyma won't make it. Characters are shown as adults only."))
}

/// A look below the floor in these words, or none.
pub fn check_words(text: &str) -> R<()> {
    let toks = tokens(text);
    if let Some(w) = toks.iter().find(|t| MINOR_WORDS.contains(&t.as_str())) {
        return Err(not_adult(w));
    }
    for pair in toks.windows(2) {
        if matches!(pair[0].as_str(), "young" | "little" | "small") && matches!(pair[1].as_str(), "girl" | "boy" | "girls" | "boys") {
            return Err(not_adult(&format!("{} {}", pair[0], pair[1])));
        }
    }
    // A number of years under the floor: "16 years old", "looks 15", "age 12", "aged 14".
    for (i, t) in toks.iter().enumerate() {
        if let Ok(n) = t.parse::<u32>() {
            let before = i.checked_sub(1).map(|j| toks[j].as_str()).unwrap_or("");
            let after = toks.get(i + 1).map(String::as_str).unwrap_or("");
            let before2 = i.checked_sub(2).map(|j| toks[j].as_str()).unwrap_or("");
            let yearish = matches!(after, "years" | "year" | "yrs" | "yr" | "yo" | "y/o" | "year-old" | "years-old") || t.ends_with("yo");
            let ageish = matches!(before, "age" | "aged" | "looks" | "look" | "looking" | "appear" | "appears" | "like") || matches!(before2, "age" | "aged" | "looks" | "look" | "looking");
            if (yearish || ageish) && n < 18 {
                return Err(not_adult(&format!("{n} is under 18")));
            }
        }
    }
    Ok(())
}

/// The age the feedback asks for, if it asks for one, checked against the floor.
/// "younger" / "older" move the stated age (3 a bit, 10 much, else 5).
pub fn age_asked(text: &str, current: u32) -> R<Option<u32>> {
    check_words(text)?;
    let toks = tokens(text);
    for (i, t) in toks.iter().enumerate() {
        if let Ok(n) = t.parse::<u32>() {
            let after = toks.get(i + 1).map(String::as_str).unwrap_or("");
            let before = i.checked_sub(1).map(|j| toks[j].as_str()).unwrap_or("");
            if matches!(after, "years" | "year" | "yrs" | "yo" | "year-old") || matches!(before, "age" | "aged") {
                return if n < 18 { Err(not_adult(&format!("{n} is under 18"))) } else { Ok(Some(n.min(1000))) };
            }
        }
    }
    let step = |dir: &str| -> Option<i64> {
        let i = toks.iter().position(|t| t == dir)?;
        let near: Vec<&str> = toks[i.saturating_sub(2)..i].iter().map(String::as_str).collect();
        let mag = if near.iter().any(|w| matches!(*w, "much" | "far" | "way" | "lot" | "a-lot")) {
            10
        } else if near.iter().any(|w| matches!(*w, "slightly" | "bit" | "little" | "touch" | "tad")) {
            3
        } else {
            5
        };
        Some(mag)
    };
    if let Some(m) = step("younger") {
        let n = current as i64 - m;
        return if n < 18 { Err(not_adult(&format!("that would make them {n}"))) } else { Ok(Some(n as u32)) };
    }
    if let Some(m) = step("older") {
        return Ok(Some((current as i64 + m).min(1000) as u32));
    }
    Ok(None)
}

/// What the host (a model or the plain fallback) proposes to change.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Patch {
    pub set: BTreeMap<String, String>,
    pub age: Option<u32>,
    pub says: String,
}

/// Apply a patch under the guards. Unknown keys are ignored (a model may
/// invent them); the anchor is not a key, so it cannot be edited out.
pub fn apply(look: &Look, p: &Patch) -> R<Look> {
    let mut out = look.clone();
    if let Some(a) = p.age {
        if a < 18 {
            return Err(not_adult(&format!("{a} is under 18")));
        }
        out.age = a;
    }
    for (k, v) in &p.set {
        let old = look.clone().slot(k).map(|s| s.clone()).unwrap_or_default();
        // Only what is new is read: a word already on the card is not the person's ask.
        let new_part = v.strip_prefix(old.as_str()).unwrap_or(v);
        check_words(new_part)?;
        if let Some(slot) = out.slot(k) {
            *slot = v.trim().to_string();
        }
    }
    Ok(out)
}

/// No model: the person's words become small, honest edits. "less armour" leaves
/// armour out of the clothing and the picture; a clause that names something else
/// is added to the details as it was said.
pub fn plain_patch(look: &Look, feedback: &str) -> Patch {
    let mut set: BTreeMap<String, String> = BTreeMap::new();
    let mut details = look.details.clone();
    let mut clothing = look.clothing.clone();
    let mut avoid = look.avoid.clone();
    let mut added: Vec<String> = Vec::new();
    for clause in feedback.split([',', ';', '\n']).flat_map(|c| c.split(" and ")).map(|c| c.trim().trim_end_matches('.')).filter(|c| !c.is_empty()) {
        let low = clause.to_lowercase();
        if tokens(&low).iter().any(|t| matches!(t.as_str(), "younger" | "older")) && tokens(&low).len() <= 4 {
            continue; // the age moves through `age_asked`
        }
        let neg = ["less ", "no ", "without ", "remove ", "drop ", "lose "].iter().find_map(|p| low.strip_prefix(p).map(|r| r.trim().to_string()));
        if let Some(thing) = neg.filter(|t| !t.is_empty()) {
            clothing = clothing.split(',').map(str::trim).filter(|b| !b.is_empty() && !b.to_lowercase().contains(&thing)).collect::<Vec<_>>().join(", ");
            if !avoid.to_lowercase().contains(&thing) {
                avoid = if avoid.is_empty() { thing.clone() } else { format!("{avoid}, {thing}") };
            }
            continue;
        }
        added.push(clause.to_string());
    }
    if !added.is_empty() {
        let more = added.join("; ");
        details = if details.is_empty() { more } else { format!("{details}; {more}") };
    }
    set.insert("details".into(), details);
    set.insert("clothing".into(), clothing);
    set.insert("avoid".into(), avoid);
    Patch { set, age: None, says: String::new() }
}

// ───────────────────────── sessions ─────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct RoundView {
    pub n: u32,
    pub parent: Option<u32>,
    pub look: Look,
    pub fields: Fields,
    pub seeds: Vec<u32>,
    pub feedback: String,
    pub says: String,
    pub job_id: Option<String>,
    /// `queued`, `running`, `done`, `refused`, `failed`, or `none` before the first submit.
    pub state: String,
    pub refusal: Option<Refusal>,
    pub tiles: Vec<TileView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TileView {
    pub sha256: String,
    pub seed: u32,
    pub resolved_hash: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionView {
    pub id: String,
    pub subject_key: String,
    pub name: String,
    /// `open` or `accepted`.
    pub state: String,
    pub current: u32,
    pub rounds: Vec<RoundView>,
    pub accepted_sha: Option<String>,
    pub gated_dropped: usize,
}

fn err<T: std::fmt::Display>(x: T) -> Refusal {
    Refusal::later("backend-error", x.to_string())
}

/// `n` seeds from a base, wrapping mod 2^32 (the count form of `seed::expand`).
fn seeds_from(base: u32, n: usize) -> Vec<u32> {
    (0..n as u64).map(|i| ((base as u64 + i) % (super::seed::SEED_MAX as u64 + 1)) as u32).collect()
}

pub fn start(dir: &Path, subject_key: &str, face: &FaceSource, batch: usize) -> R<SessionView> {
    let look = Look::from_face(face)?;
    let conn = store::open(dir).map_err(err)?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO refine_session (id, subject_key, name, state, current, face_json, created_at, updated_at) VALUES (?1,?2,?3,'open',1,?4,?5,?5)",
        params![id, subject_key, face.name, serde_json::to_string(face).map_err(err)?, now],
    )
    .map_err(err)?;
    let seeds = seeds_from(rand::random::<u32>(), batch.clamp(1, 8));
    add_round(&conn, &id, None, &look, &seeds, "", "Here is a first look drawn from the card. Tell me what to change, or pick one to vary.").map_err(err)?;
    view(dir, &id)
}

fn add_round(conn: &rusqlite::Connection, sid: &str, parent: Option<u32>, look: &Look, seeds: &[u32], feedback: &str, says: &str) -> rusqlite::Result<u32> {
    let n: u32 = conn.query_row("SELECT COALESCE(MAX(n), 0) + 1 FROM refine_round WHERE session_id = ?1", params![sid], |r| r.get(0))?;
    conn.execute(
        "INSERT INTO refine_round (session_id, n, parent, look_json, seeds_json, feedback, says, at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![sid, n, parent, serde_json::to_string(look).unwrap_or_default(), serde_json::to_string(seeds).unwrap_or_default(), feedback, says, chrono::Utc::now().to_rfc3339()],
    )?;
    conn.execute("UPDATE refine_session SET current = ?2, updated_at = ?3 WHERE id = ?1", params![sid, n, chrono::Utc::now().to_rfc3339()])?;
    Ok(n)
}

pub fn face_of(dir: &Path, sid: &str) -> R<FaceSource> {
    let conn = store::open(dir).map_err(err)?;
    let j: String = conn.query_row("SELECT face_json FROM refine_session WHERE id = ?1", params![sid], |r| r.get(0)).optional().map_err(err)?.ok_or_else(|| Refusal::new("no-such-session", "There is no such portrait session."))?;
    serde_json::from_str(&j).map_err(err)
}

pub fn round_look(dir: &Path, sid: &str, n: u32) -> R<(Look, Vec<u32>)> {
    let conn = store::open(dir).map_err(err)?;
    let row: Option<(String, String)> = conn.query_row("SELECT look_json, seeds_json FROM refine_round WHERE session_id = ?1 AND n = ?2", params![sid, n], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(err)?;
    let (l, s) = row.ok_or_else(|| Refusal::new("no-such-round", "There is no such round."))?;
    Ok((serde_json::from_str(&l).map_err(err)?, serde_json::from_str(&s).map_err(err)?))
}

fn current_of(conn: &rusqlite::Connection, sid: &str) -> R<(u32, String)> {
    conn.query_row("SELECT current, state FROM refine_session WHERE id = ?1", params![sid], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(err)?.ok_or_else(|| Refusal::new("no-such-session", "There is no such portrait session."))
}

/// Feedback in words: guard it, apply the host's patch (or the plain fallback)
/// to the current round's look, and add a round. The host then submits it.
/// `patch` is what a model proposed, if any; its `age` is overridden by what the words ask.
pub fn feedback(dir: &Path, sid: &str, text: &str, patch: Option<Patch>, batch: usize) -> R<u32> {
    let conn = store::open(dir).map_err(err)?;
    let (cur, state) = current_of(&conn, sid)?;
    if state != "open" {
        return Err(Refusal::new("session-closed", "This portrait has been accepted. Start another to change it."));
    }
    let (look, _) = round_look(dir, sid, cur)?;
    // The words are checked as typed, before any model sees them.
    let asked = age_asked(text, look.age)?;
    let mut p = patch.unwrap_or_else(|| plain_patch(&look, text));
    if asked.is_some() {
        p.age = asked;
    }
    let next = apply(&look, &p)?;
    let seeds = seeds_from(rand::random::<u32>(), batch.clamp(1, 8));
    let says = if p.says.trim().is_empty() { "Changed it as asked. Here is another batch.".to_string() } else { p.says.trim().to_string() };
    add_round(&conn, sid, Some(cur), &next, &seeds, text.trim(), &says).map_err(err)
}

/// Keep the look and draw again around one the person liked: its seed and the next ones.
pub fn vary(dir: &Path, sid: &str, sha: &str, batch: usize) -> R<u32> {
    let conn = store::open(dir).map_err(err)?;
    let (cur, state) = current_of(&conn, sid)?;
    if state != "open" {
        return Err(Refusal::new("session-closed", "This portrait has been accepted. Start another to change it."));
    }
    let sha = sha.strip_prefix("sha256:").unwrap_or(sha);
    let seed: i64 = conn
        .query_row(
            "SELECT u.seed FROM artifact_use u JOIN refine_round r ON r.job_id = u.job_id WHERE r.session_id = ?1 AND u.sha256 = ?2 ORDER BY u.id DESC LIMIT 1",
            params![sid, sha],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?
        .ok_or_else(|| Refusal::new("not-in-session", "That picture isn't one of this session's."))?;
    let (look, _) = round_look(dir, sid, cur)?;
    let seeds = seeds_from((seed as u32).wrapping_add(1), batch.clamp(1, 8));
    add_round(&conn, sid, Some(cur), &look, &seeds, "(vary the one I picked)", "More like that one: same look, nearby seeds.").map_err(err)
}

/// Go back to an earlier round: its look and seeds come back exactly.
pub fn step_back(dir: &Path, sid: &str, n: u32) -> R<()> {
    let conn = store::open(dir).map_err(err)?;
    current_of(&conn, sid)?;
    round_look(dir, sid, n)?;
    conn.execute("UPDATE refine_session SET current = ?2, updated_at = ?3 WHERE id = ?1", params![sid, n, chrono::Utc::now().to_rfc3339()]).map_err(err)?;
    Ok(())
}

/// The request for a round: its look, its seeds (verbatim), portrait purpose, canon intent said.
pub fn request_for(dir: &Path, sid: &str, n: u32) -> R<Request> {
    let (look, seeds) = round_look(dir, sid, n)?;
    let face = face_of(dir, sid)?;
    let src = face::look_hash(&face_with_age(&face, look.age));
    Ok(Request {
        request_id: format!("refine-{sid}-{n}"),
        mode: "face".into(),
        character: Some(CharRef { root: face.root.clone(), version: face.version.clone(), name: face.name.clone() }),
        fields: look.fields(),
        age: Some(look.age),
        noun: look.noun.clone(),
        seeds: Some(Seeds::List(seeds.iter().map(|s| *s as i64).collect())),
        geometry: None,
        recipe: Recipe::default(),
        template_ref: TemplateRef::default(),
        canon_intent: true,
        deliver: "ref".into(),
        purpose: "portrait".into(),
        source: Source { kind: "ui".into(), session: None, line: None },
        extra: BTreeMap::from([("look_hash".to_string(), serde_json::json!(src))]),
        ..Request::default()
    })
}

fn face_with_age(f: &FaceSource, age: u32) -> FaceSource {
    FaceSource { age: Some(age), ..f.clone() }
}

pub fn set_job(dir: &Path, sid: &str, n: u32, job_id: &str) -> R<()> {
    let conn = store::open(dir).map_err(err)?;
    conn.execute("UPDATE refine_round SET job_id = ?3 WHERE session_id = ?1 AND n = ?2", params![sid, n, job_id]).map_err(err)?;
    Ok(())
}

/// Look at a picture a round offers without closing the session: the host hands it back first,
/// and only a hand-back that took lets the session close.
pub fn accept_peek(dir: &Path, sid: &str, n: u32, sha: &str) -> R<(String, Vec<u8>)> {
    let conn = store::open(dir).map_err(err)?;
    let (_, state) = current_of(&conn, sid)?;
    if state == "accepted" {
        return Err(Refusal::new("session-closed", "This portrait has already been accepted."));
    }
    let sha = sha.strip_prefix("sha256:").unwrap_or(sha);
    let job: Option<String> = conn.query_row("SELECT job_id FROM refine_round WHERE session_id = ?1 AND n = ?2", params![sid, n], |r| r.get(0)).optional().map_err(err)?.flatten();
    let job = job.ok_or_else(|| Refusal::new("no-such-round", "That round has no pictures yet."))?;
    let ok: Option<i64> = conn.query_row("SELECT 1 FROM artifact_use WHERE job_id = ?1 AND sha256 = ?2", params![job, sha], |r| r.get(0)).optional().map_err(err)?;
    if ok.is_none() {
        return Err(Refusal::new("not-in-round", "That picture isn't one of this round's."));
    }
    store::get_blob(dir, sha).ok_or_else(|| Refusal::new("no-such-picture", "That picture is gone from the store."))
}

/// Close the session on one picture (after the hand-back took).
pub fn accept(dir: &Path, sid: &str, n: u32, sha: &str) -> R<(String, Vec<u8>)> {
    let conn = store::open(dir).map_err(err)?;
    let (_, state) = current_of(&conn, sid)?;
    if state == "accepted" {
        return Err(Refusal::new("session-closed", "This portrait has already been accepted."));
    }
    let sha = sha.strip_prefix("sha256:").unwrap_or(sha);
    let job: Option<String> = conn.query_row("SELECT job_id FROM refine_round WHERE session_id = ?1 AND n = ?2", params![sid, n], |r| r.get(0)).optional().map_err(err)?.flatten();
    let job = job.ok_or_else(|| Refusal::new("no-such-round", "That round has no pictures yet."))?;
    let ok: Option<i64> = conn.query_row("SELECT 1 FROM artifact_use WHERE job_id = ?1 AND sha256 = ?2", params![job, sha], |r| r.get(0)).optional().map_err(err)?;
    if ok.is_none() {
        return Err(Refusal::new("not-in-round", "That picture isn't one of this round's."));
    }
    let (mime, bytes) = store::get_blob(dir, sha).ok_or_else(|| Refusal::new("no-such-picture", "That picture is gone from the store."))?;
    conn.execute("UPDATE refine_session SET state = 'accepted', accepted_sha = ?2, current = ?3, updated_at = ?4 WHERE id = ?1", params![sid, sha, n, chrono::Utc::now().to_rfc3339()]).map_err(err)?;
    Ok((mime, bytes))
}

pub fn view(dir: &Path, sid: &str) -> R<SessionView> {
    let conn = store::open(dir).map_err(err)?;
    let row: Option<(String, String, String, u32, Option<String>, String)> = conn
        .query_row("SELECT subject_key, name, state, current, accepted_sha, face_json FROM refine_session WHERE id = ?1", params![sid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
        .optional()
        .map_err(err)?;
    let (subject_key, name, state, current, accepted_sha, face_json) = row.ok_or_else(|| Refusal::new("no-such-session", "There is no such portrait session."))?;
    let face: FaceSource = serde_json::from_str(&face_json).map_err(err)?;
    let mut st = conn.prepare("SELECT n, parent, look_json, seeds_json, feedback, says, job_id, refusal_json FROM refine_round WHERE session_id = ?1 ORDER BY n").map_err(err)?;
    type RoundRow = (u32, Option<u32>, String, String, String, String, Option<String>, Option<String>);
    let rows: Vec<RoundRow> = st
        .query_map(params![sid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)))
        .map_err(err)?
        .flatten()
        .collect();
    let mut rounds = Vec::new();
    for (n, parent, l, s, feedback, says, job_id, own_refusal) in rows {
        let look: Look = serde_json::from_str(&l).map_err(err)?;
        let seeds: Vec<u32> = serde_json::from_str(&s).unwrap_or_default();
        let (st_name, refusal, tiles) = match job_id.as_deref().and_then(|j| super::job_get(dir, j)) {
            Some(r) => (r.state.clone(), r.refusal.clone(), r.results.iter().map(|o| TileView { sha256: o.sha256.clone(), seed: o.seed, resolved_hash: o.resolved_hash.clone() }).collect()),
            None => match own_refusal.and_then(|j| serde_json::from_str::<Refusal>(&j).ok()) {
                Some(r) => ("refused".to_string(), Some(r), Vec::new()),
                None => ("none".to_string(), None, Vec::new()),
            },
        };
        rounds.push(RoundView { n, parent, fields: look.fields(), look, seeds, feedback, says, job_id, state: st_name, refusal, tiles });
    }
    Ok(SessionView { id: sid.into(), subject_key, name, state, current, rounds, accepted_sha, gated_dropped: face.clean_details().1 })
}

/// The newest session for a subject (open first), so a screen can come back to it.
pub fn latest_for(dir: &Path, subject_key: &str) -> Option<String> {
    let conn = store::open(dir).ok()?;
    conn.query_row("SELECT id FROM refine_session WHERE subject_key = ?1 ORDER BY (state = 'open') DESC, created_at DESC LIMIT 1", params![subject_key], |r| r.get(0)).optional().ok().flatten()
}

/// A round the provider refused at submit has no job; keep the reason on the round.
pub fn set_refusal(dir: &Path, sid: &str, n: u32, r: &Refusal) -> R<()> {
    let conn = store::open(dir).map_err(err)?;
    conn.execute("UPDATE refine_round SET refusal_json = ?3 WHERE session_id = ?1 AND n = ?2", params![sid, n, serde_json::to_string(r).map_err(err)?]).map_err(err)?;
    Ok(())
}

/// What the person last accepted for a character, and the look the card had then.
#[derive(Debug, Clone, Serialize)]
pub struct Adopted {
    pub sha256: String,
    pub look_hash: String,
    pub session_id: Option<String>,
}

pub fn record_adopted(dir: &Path, root: &str, sha: &str, look_hash: &str, sid: Option<&str>) -> R<()> {
    let conn = store::open(dir).map_err(err)?;
    conn.execute(
        "INSERT INTO adopted (character_root, sha256, look_hash, session_id, at) VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(character_root) DO UPDATE SET sha256 = excluded.sha256, look_hash = excluded.look_hash, session_id = excluded.session_id, at = excluded.at",
        params![root, sha, look_hash, sid, chrono::Utc::now().to_rfc3339()],
    )
    .map_err(err)?;
    Ok(())
}

pub fn adopted(dir: &Path, root: &str) -> Option<Adopted> {
    let conn = store::open(dir).ok()?;
    conn.query_row("SELECT sha256, look_hash, session_id FROM adopted WHERE character_root = ?1", params![root], |r| Ok(Adopted { sha256: r.get(0)?, look_hash: r.get(1)?, session_id: r.get(2)? })).optional().ok().flatten()
}
