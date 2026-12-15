//! The trackers mod (Final VM Run slice 3, D-168: it changes what is true).
//! Metric trackers are numbers the story leans on: a kingdom's treasury, grain
//! and popularity, how two people stand, how hungry someone is. Their types
//! are data a pack or bundle declares (`types`); this mod keeps their values
//! as engine state and changes them only through the commit gate.
//!
//! - **Claims.** `raise`, `lower`, `set`, `spend` and `gain` on a tracker are
//!   claims from the model, the player, rules or a plugin. The gate checks the
//!   shape (a stock never goes below 0, steps move a level at a time), the
//!   bounds, and who may move that tracker. A refusal is never silent: it is
//!   written to the tracker's history with its reason in words, and a model's
//!   gets one repair round like any gated claim. Table authority can set aside
//!   a "not yours to move" refusal (`gate::force`, D-177); the bounds stay hard.
//! - **Push and pull.** A pack's `links` ("taxes up, treasury up, popularity
//!   down") are applied by the engine after a change commits, each at most
//!   once per change, and recorded as caused changes beside their cause.
//!   `drift` moves a value by itself every few turns.
//! - **Engine connection.** Values and their one-line meanings go into the
//!   state block the model reads; a crossed threshold adds a frame line to it
//!   ("Unrest boils over in the lower city"). Nothing here ends a story: a
//!   threshold is an event line, never a game over.
//! - **In play** per session by the `trackers.use` setting (type ids, or
//!   `all`), which a bundle, world or session sets like any other.

pub mod state;
pub mod types;
pub mod view;

use rusqlite::Connection;

use crate::chat::{self, ChatMessage};
use crate::claims::Claim;
use crate::gate::{self, Mod, Pass, Refusal};
use state::{Event, State};
use types::{Mover, Owner, Registry, Shape, TrackerType};

pub const VERBS: &str = "raise(tracker, amount) / lower(tracker, amount): move it up or down by an amount (a level at a time for named levels)\nset(tracker, value) / set(tracker, level): say where it stands\nspend(tracker, amount) / gain(tracker, amount): take from or add to a stock\nName the owner after an @ when the tracker belongs to someone: hunger@Mara, relationship@Mara+Bram, popularity@Guilds. Add why=<short reason> last.";

const SETTING: &str = "trackers.use";

pub struct Trackers;
pub static TRACKERS: Trackers = Trackers;

pub static SCHEMA: crate::schema::Schema = crate::schema::Schema { owner: "trackers", steps: &[crate::schema::Step { legacy: 0, does: crate::schema::Do::Sql(state::SCHEMA_V1) }] };

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ------------------------------------------------------------------ owners

fn slug(s: &str) -> String {
    let t: String = s.trim().to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    t.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
}

/// An owner as the log keys it, and as it reads: `("mara+bram", "Mara & Bram")`.
/// A world or party tracker has one owner and no name.
pub fn owner_key(t: &TrackerType, raw: &str) -> Result<(String, String), String> {
    match t.owner {
        Owner::World | Owner::Party => Ok((String::new(), String::new())),
        Owner::Pair => {
            let parts: Vec<String> = raw.replace(" and ", "+").replace(['&', '/'], "+").split('+').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
            if parts.len() != 2 || slug(&parts[0]) == slug(&parts[1]) {
                return Err(format!("{} is between two people: name both, like {}@Mara+Bram.", t.label, t.id));
            }
            let mut keys = [slug(&parts[0]), slug(&parts[1])];
            keys.sort();
            Ok((keys.join("+"), format!("{} & {}", parts[0], parts[1])))
        }
        _ => {
            let n = raw.trim();
            if slug(n).is_empty() {
                return Err(format!("{} belongs to {}: name which, like {}@Name.", t.label, t.owner.word(), t.id));
            }
            Ok((slug(n), n.to_string()))
        }
    }
}

// ------------------------------------------------------------------ in play

/// The tracker ids in play in a session: the `trackers.use` setting.
pub fn used_ids(conn: &Connection, session_id: &str, reg: &Registry) -> Vec<String> {
    let Some(def) = crate::registry::APP_DEFS.iter().find(|d| d.id == SETTING) else { return Vec::new() };
    let v = crate::registry::resolve(conn, def, &crate::registry::Ctx::of_session(conn, session_id)).value;
    let words: Vec<String> = v.split([',', ';', '\n']).map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect();
    if words.iter().any(|w| w == "all") {
        return reg.types().iter().map(|t| t.id.clone()).collect();
    }
    words.into_iter().filter(|w| reg.get(w).is_some()).collect()
}

pub fn on(conn: &Connection, session_id: &str) -> bool {
    !used_ids(conn, session_id, &types::loaded()).is_empty()
}

// ------------------------------------------------------------------ claims

/// A tracker claim read apart.
struct Asked {
    tracker: String,
    owner: Option<String>,
    amount: Option<String>,
    why: String,
}

fn read(c: &Claim) -> Asked {
    let mut pos: Vec<&str> = Vec::new();
    let mut why = String::new();
    let mut by: Option<String> = None;
    let mut it = c.args.iter();
    while let Some(a) = it.next() {
        if let Some((k, v)) = a.split_once('=') {
            match k.trim().to_lowercase().as_str() {
                "why" | "because" | "reason" => {
                    let rest: Vec<&str> = std::iter::once(v.trim()).chain(it.by_ref().map(|s| s.as_str())).collect();
                    why = rest.join(", ");
                    break;
                }
                "by" | "amount" | "to" | "value" => by = Some(v.trim().to_string()),
                _ => {}
            }
        } else {
            pos.push(a.as_str());
        }
    }
    let spec = pos.first().copied().unwrap_or("");
    let (tracker, owner) = match spec.split_once('@') {
        Some((t, o)) => (t.trim().to_string(), Some(o.trim().to_string())),
        None => (spec.trim().to_string(), None),
    };
    Asked { tracker, owner, amount: by.or_else(|| pos.get(1).map(|s| s.to_string())), why: why.trim().trim_matches('"').to_string() }
}

fn tracker_named<'a>(reg: &'a Registry, word: &str) -> Option<&'a TrackerType> {
    let w = slug(word);
    reg.get(&word.trim().to_lowercase()).or_else(|| reg.types().into_iter().find(|t| slug(&t.label) == w || slug(&t.id) == w))
}

fn refuse(reason: &str, say: String) -> Refusal {
    Refusal { reason: reason.into(), say }
}

/// A claim the gate accepted: where it moves a tracker from and to.
struct Plan {
    t: TrackerType,
    owner: String,
    name: String,
    from: i64,
    to: i64,
    why: String,
}

#[allow(clippy::too_many_arguments)]
fn plan(reg: &Registry, st: &State, used: &[String], mover: Mover, authority: bool, c: &Claim) -> Result<Option<Plan>, Refusal> {
    let a = read(c);
    if a.tracker.is_empty() {
        return Err(refuse("no-tracker", format!("{} needs a tracker: {}(popularity, 5).", c.verb, c.verb)));
    }
    let Some(t) = tracker_named(reg, &a.tracker) else {
        return Err(refuse("unknown-tracker", format!("There's no tracker called {:?}. In play here: {}.", a.tracker, listed(reg, used))));
    };
    if !used.contains(&t.id) {
        return Err(refuse("not-in-play", format!("{} isn't being tracked in this story. In play here: {}.", t.label, listed(reg, used))));
    }
    // Who: the claim names the owner, else the claimant is it.
    let given = match (t.owner, a.owner.as_deref()) {
        (Owner::Pair, Some(o)) if !o.contains(['+', '&', '/']) && !o.to_lowercase().contains(" and ") => format!("{}+{o}", c.actor),
        (Owner::Character, None) => c.actor.clone(),
        (_, Some(o)) => o.to_string(),
        (_, None) => String::new(),
    };
    let (owner, name) = owner_key(t, &given).map_err(|e| refuse("no-owner", e))?;
    if !authority && !t.may(mover) {
        let who = match mover {
            Mover::Model => "the story can narrate it but not set it",
            Mover::Player => "the table can set it with its authority, not by a plain claim",
            Mover::Rules => "rules don't move it",
        };
        return Err(refuse("not-yours", format!("{} moves by its own rules ({who}). Narrate what happened and leave the number to Kyma.", t.label)));
    }
    let from = st.value(reg, t, &owner);
    let (lo, hi) = (t.lo(), t.hi());
    let verb = c.verb.as_str();
    let amount = |default: Option<i64>| -> Result<i64, Refusal> {
        match a.amount.as_deref() {
            Some(w) => w.trim().trim_start_matches('+').parse::<i64>().ok().filter(|n| *n > 0).ok_or_else(|| refuse("bad-amount", format!("{verb} needs a whole number above 0, not {w:?}."))),
            None => default.ok_or_else(|| refuse("bad-amount", format!("{verb}({}, how much?) needs an amount.", t.id))),
        }
    };
    if matches!(verb, "spend" | "gain") && t.shape == Shape::Steps {
        return Err(refuse("wrong-verb", format!("{} moves by levels ({}): use raise, lower or set, not {verb}.", t.label, t.steps.join(", "))));
    }
    let to = match verb {
        "set" => {
            let w = a.amount.as_deref().ok_or_else(|| refuse("bad-level", format!("set({}, value) needs a value.", t.id)))?;
            t.parse(w).map_err(|e| refuse("bad-level", e))?
        }
        "raise" | "gain" => from + amount(if t.shape == Shape::Steps { Some(1) } else { None })?,
        "lower" | "spend" => from - amount(if t.shape == Shape::Steps { Some(1) } else { None })?,
        other => return Err(refuse("wrong-verb", format!("{other} isn't a tracker verb."))),
    };
    let who = if name.is_empty() { t.label.clone() } else { format!("{} ({name})", t.label) };
    if to < lo {
        let say = match t.shape {
            Shape::Stock => format!("{who}: only {} on hand, so {} can't come out of it. Spend up to {} or narrate the shortfall.", t.show(from), if verb == "set" { format!("setting it to {to}") } else { format!("{} more than that", from - to) }, t.show(from)),
            Shape::Steps if from == lo => format!("{who} is already at its lowest level ({}); it can't go lower.", t.show(from)),
            Shape::Steps => format!("{who} is at {} and can only go down {} more level{}, to {}.", t.show(from), from - lo, if from - lo == 1 { "" } else { "s" }, t.show(lo)),
            Shape::Number => format!("{who} is at {} and can't go below {lo}; at most it can fall by {}.", t.show(from), from - lo),
        };
        return Err(refuse(if t.shape == Shape::Stock { "short" } else { "below-floor" }, say));
    }
    if let Some(h) = hi.filter(|h| to > *h) {
        let say = match t.shape {
            Shape::Steps if from == h => format!("{who} is already at its highest level ({}); it can't go higher.", t.show(from)),
            Shape::Steps => format!("{who} is at {} and can only go up {} more level{}, to {}.", t.show(from), h - from, if h - from == 1 { "" } else { "s" }, t.show(h)),
            _ => format!("{who} is at {} and can't go over {h}; at most it can rise by {}.", t.show(from), h - from),
        };
        return Err(refuse("above-ceiling", say));
    }
    if to == from {
        return Ok(None);
    }
    Ok(Some(Plan { t: t.clone(), owner, name, from, to, why: a.why }))
}

fn listed(reg: &Registry, used: &[String]) -> String {
    let v: Vec<String> = used.iter().filter_map(|i| reg.get(i)).map(|t| t.id.clone()).collect();
    if v.is_empty() {
        "none".into()
    } else {
        v.join(", ")
    }
}

fn mover_of(speaker: Option<&str>, source: &str) -> Mover {
    match speaker {
        Some(s) if s == gate::PLAYER || s == gate::TABLE => Mover::Player,
        Some(_) => Mover::Model,
        None if matches!(source, "pc" | "player" | "gm" | "guide" | "table") => Mover::Player,
        None => Mover::Model,
    }
}

fn by_word(m: Mover) -> &'static str {
    match m {
        Mover::Model => "model",
        Mover::Player => "player",
        Mover::Rules => "rules",
    }
}

// ------------------------------------------------------------------ writing

/// Write a settled change, then its thresholds, then everything it pushes.
#[allow(clippy::too_many_arguments)]
fn apply(conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, claim: &str, p: &Plan, by: &str, actor: &str, forced: bool, used: &[String]) -> Result<(), String> {
    let n = write_move(conn, session_id, source, message_id, claim, &p.t, &p.owner, &p.name, p.from, p.to, by, actor, &p.why, None, "", None, forced)?;
    cross(conn, session_id, source, message_id, claim, &p.t, &p.owner, &p.name, p.from, p.to, n)?;
    push(conn, session_id, source, message_id, n, &p.t, &p.owner, &p.name, p.to - p.from, used)
}

#[allow(clippy::too_many_arguments)]
fn write_move(conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, claim: &str, t: &TrackerType, owner: &str, name: &str, from: i64, to: i64, by: &str, actor: &str, why: &str, cause: Option<i64>, link: &str, wanted: Option<i64>, forced: bool) -> Result<i64, String> {
    state::write(
        conn,
        session_id,
        source,
        message_id,
        claim,
        &Event::Move { t: t.id.clone(), owner: owner.into(), name: name.into(), from, to, by: by.into(), actor: actor.into(), why: why.into(), cause, link: link.into(), wanted, forced },
    )
}

#[allow(clippy::too_many_arguments)]
fn cross(conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, claim: &str, t: &TrackerType, owner: &str, name: &str, from: i64, to: i64, cause: i64) -> Result<(), String> {
    for th in t.crossed(from, to) {
        let label = if th.label.is_empty() { t.band(to).unwrap_or_default() } else { th.label.clone() };
        state::write(conn, session_id, source, message_id, claim, &Event::Cross { t: t.id.clone(), owner: owner.into(), name: name.into(), value: to, label, line: th.line.clone(), cause: Some(cause) })?;
    }
    Ok(())
}

const MAX_DEPTH: u8 = 4;

/// Pull and push: the links out of `t` fire for a change of `delta`, then the
/// links out of what those changes moved, and so on. Breadth first, so every
/// first-order effect uses the full change; each link fires at most once for
/// the change that started it, so a loop (popularity falling stirs unrest,
/// which lowers popularity) goes round once and stops. Each pushed change is
/// recorded as caused, with the row of the change that started it.
#[allow(clippy::too_many_arguments)]
fn push(conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, root: i64, t: &TrackerType, owner: &str, name: &str, delta: i64, used: &[String]) -> Result<(), String> {
    let reg = types::loaded();
    let links: Vec<types::Link> = reg.links().into_iter().cloned().collect();
    let mut fired: Vec<usize> = Vec::new();
    let mut queue: std::collections::VecDeque<(TrackerType, String, String, i64, u8)> = std::collections::VecDeque::new();
    queue.push_back((t.clone(), owner.to_string(), name.to_string(), delta, 0));
    while let Some((t, owner, name, delta, depth)) = queue.pop_front() {
        if delta == 0 || depth >= MAX_DEPTH {
            continue;
        }
        for (i, l) in links.iter().enumerate() {
            if l.from != t.id || fired.contains(&i) || !(l.when == "both" || (l.when == "up") == (delta > 0)) {
                continue;
            }
            let Some(target) = reg.get(&l.to).filter(|x| used.contains(&x.id)) else { continue };
            let (to_owner, to_name) = if target.owner.single() {
                (String::new(), String::new())
            } else if target.owner == t.owner {
                (owner.clone(), name.clone())
            } else {
                continue;
            };
            let amount = (delta as f64 * l.factor).round() as i64;
            if amount == 0 {
                continue;
            }
            fired.push(i);
            let st = state::state_of(conn, session_id)?;
            let cur = st.value(&reg, target, &to_owner);
            let want = cur + amount;
            let to = want.clamp(target.lo(), target.hi().unwrap_or(i64::MAX));
            let note = if l.note.is_empty() { format!("{} moved {}", t.label, target.label) } else { l.note.clone() };
            let why = format!("{} went {} by {}", t.label, if delta > 0 { "up" } else { "down" }, delta.abs());
            let claim = format!("link({} -> {})", t.id, target.id);
            let n = write_move(conn, session_id, source, message_id, &claim, target, &to_owner, &to_name, cur, to, "link", "", &why, Some(root), &note, (want != to).then_some(want), false)?;
            cross(conn, session_id, source, message_id, &claim, target, &to_owner, &to_name, cur, to, n)?;
            queue.push_back((target.clone(), to_owner, to_name, to - cur, depth + 1));
        }
    }
    Ok(())
}

/// The trackers' record of a refusal, in words.
fn record_refusal(conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, speaker: Option<&str>, c: &Claim, r: &Refusal) -> Result<(), String> {
    let reg = types::loaded();
    let a = read(c);
    let t = tracker_named(&reg, &a.tracker);
    let (owner, name) = t
        .and_then(|t| {
            let given = match (t.owner, a.owner.as_deref()) {
                (Owner::Character, None) => c.actor.clone(),
                (_, Some(o)) => o.to_string(),
                _ => String::new(),
            };
            owner_key(t, &given).ok()
        })
        .unwrap_or_default();
    let by = by_word(mover_of(speaker, source)).to_string();
    state::write(
        conn,
        session_id,
        source,
        message_id,
        &c.raw,
        &Event::Refused { t: t.map(|t| t.id.clone()).unwrap_or_else(|| a.tracker.clone()), owner, name, claim: c.raw.clone(), reason: r.reason.clone(), say: r.say.clone(), by },
    )
    .map(|_| ())
}

// ------------------------------------------------------------------ for other mods

/// Would this tracker claim pass the gate if rules made it (a power's cost)?
/// Nothing is written. A tracker not in play here is a refusal in words.
pub fn would(conn: &Connection, session_id: &str, c: &Claim) -> Result<(), Refusal> {
    let reg = types::loaded();
    let (st, used) = (state::state_of(conn, session_id).map_err(|e| refuse("error", e))?, used_ids(conn, session_id, &reg));
    plan(&reg, &st, &used, Mover::Rules, false, c).map(|_| ())
}

/// Make this tracker claim as rules (a power's cost): the same checks, the same
/// log rows, tied to `message_id` so a rewind takes the spend back. A refusal
/// is returned in words and is not recorded here; the caller keeps it.
pub fn charge(conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, c: &Claim) -> Result<Option<Refusal>, String> {
    let reg = types::loaded();
    let (st, used) = (state::state_of(conn, session_id)?, used_ids(conn, session_id, &reg));
    match plan(&reg, &st, &used, Mover::Rules, false, c) {
        Ok(Some(p)) => {
            apply(conn, session_id, source, message_id, &c.raw, &p, "rules", &c.actor, false, &used)?;
            Ok(None)
        }
        Ok(None) => Ok(None),
        Err(r) => Ok(Some(r)),
    }
}

/// Where a tracker stands for someone, for another mod's needs and sheets.
pub struct Standing {
    pub label: String,
    pub value: i64,
    pub show: String,
    /// The `min` asked about, as a value, when it parsed.
    pub min: Option<i64>,
    pub min_show: String,
    pub in_play: bool,
}

/// `tracker` (a word, for the owner `claim.actor` unless the tracker belongs to the world) and what `min` means on it.
pub fn standing(conn: &Connection, session_id: &str, actor: &str, tracker: &str, min: Option<&str>) -> Option<Standing> {
    let reg = types::loaded();
    let t = tracker_named(&reg, tracker)?;
    let st = state::state_of(conn, session_id).ok()?;
    let (owner, _) = match t.owner {
        Owner::Character => owner_key(t, actor).ok()?,
        Owner::World | Owner::Party => (String::new(), String::new()),
        _ => return None,
    };
    let min_v = min.and_then(|m| t.parse(m).ok());
    Some(Standing { label: t.label.clone(), value: st.value(&reg, t, &owner), show: t.show(st.value(&reg, t, &owner)), min: min_v, min_show: min_v.map(|v| t.show(v)).unwrap_or_default(), in_play: used_ids(conn, session_id, &reg).contains(&t.id) })
}

/// The newest visible line: what a table edit is tied to, so rewinding past it undoes it.
pub fn last_line(conn: &Connection, session_id: &str) -> Option<String> {
    chat::messages(conn, session_id).ok()?.last().map(|m| m.id.clone())
}

// ------------------------------------------------------------------ the mod

/// Drift: a value that moves by itself every `every` of the player's turns.
fn drift(conn: &Connection, session_id: &str, line_id: &str) -> Result<(), String> {
    let reg = types::loaded();
    let used = used_ids(conn, session_id, &reg);
    if used.is_empty() {
        return Ok(());
    }
    let turn = chat::messages(conn, session_id)?.iter().filter(|m| m.kind == "pc").count() as u32;
    let st = state::state_of(conn, session_id)?;
    for t in reg.types().into_iter().filter(|t| used.contains(&t.id)) {
        let Some(d) = &t.drift else { continue };
        if turn == 0 || !turn.is_multiple_of(d.every) {
            continue;
        }
        let mut owners: Vec<(String, String)> = st.inst.iter().filter(|i| i.t == t.id).map(|i| (i.owner.clone(), i.name.clone())).collect();
        if t.owner.single() && owners.is_empty() {
            owners.push((String::new(), String::new()));
        }
        for (owner, name) in owners {
            let already = st.log.iter().any(|l| l.message_id.as_deref() == Some(line_id) && matches!(&l.event, Event::Move { t: x, owner: o, by, .. } if x == &t.id && o == &owner && by == "drift"));
            if already {
                continue;
            }
            let from = st.value(&reg, t, &owner);
            let to = (from + d.by).clamp(t.lo(), t.hi().unwrap_or(i64::MAX));
            if to == from {
                continue;
            }
            let why = format!("{} {} by {} every {} turn(s)", t.label, if d.by > 0 { "rises" } else { "falls" }, d.by.abs(), d.every);
            let claim = format!("drift({})", t.id);
            let n = write_move(conn, session_id, "rules", Some(line_id), &claim, t, &owner, &name, from, to, "drift", "", &why, None, "", None, false)?;
            cross(conn, session_id, "rules", Some(line_id), &claim, t, &owner, &name, from, to, n)?;
            push(conn, session_id, "rules", Some(line_id), n, t, &owner, &name, to - from, &used)?;
        }
    }
    Ok(())
}

impl Mod for Trackers {
    fn id(&self) -> &'static str {
        types::MOD_ID
    }
    fn schema(&self) -> Option<&'static crate::schema::Schema> {
        Some(&SCHEMA)
    }
    fn on(&self, conn: &Connection, session_id: &str) -> bool {
        on(conn, session_id)
    }
    fn takes_claims(&self) -> bool {
        false // its claims come from replies and clicks; there is no reading of the player's prose
    }
    fn owns(&self, verb: &str) -> bool {
        matches!(verb, "raise" | "lower" | "set" | "spend" | "gain")
    }
    fn new_line(&self, conn: &Connection, session_id: &str, source: &str, line_id: &str) -> Result<(), String> {
        if source == "pc" {
            drift(conn, session_id, line_id)?;
        }
        Ok(())
    }
    fn state_block(&self, conn: &Connection, session_id: &str, _speaker_id: &str, _speaker_name: &str, history: &[ChatMessage]) -> String {
        view::block(conn, session_id, history, false)
    }
    fn table_block(&self, conn: &Connection, session_id: &str, history: &[ChatMessage]) -> String {
        view::block(conn, session_id, history, true)
    }
    fn judge(&self, conn: &Connection, session_id: &str, speaker_id: &str, claims: &[Claim]) -> Result<Vec<(String, Refusal)>, String> {
        let reg = types::loaded();
        let (st, used) = (state::state_of(conn, session_id)?, used_ids(conn, session_id, &reg));
        let mover = mover_of(Some(speaker_id), "");
        Ok(claims.iter().filter_map(|c| plan(&reg, &st, &used, mover, false, c).err().map(|r| (c.raw.clone(), r))).collect())
    }
    fn repair_note(&self, refused: &[(String, Refusal)]) -> String {
        let lines: Vec<String> = refused.iter().map(|(c, r)| format!("- {c}: refused ({}) because {}", r.reason, r.say)).collect();
        format!(
            "(Kyma, keeper of the trackers: some of your tracker claims can't happen as the numbers stand.\n{}\nRewrite your reply so it matches the trackers block. Keep everything else as it was, word for word where you can; change only what these refusals touch (the attempt can fall short, or the story can leave the number alone). End with the corrected <ACTIONS> block.)",
            lines.join("\n")
        )
    }
    fn commit(&self, conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, speaker_id: Option<&str>, claims: &[Claim], _waiting: bool) -> Result<Pass, String> {
        let reg = types::loaded();
        let used = used_ids(conn, session_id, &reg);
        let mover = mover_of(speaker_id, source);
        let mut pass = Pass::default();
        for c in claims {
            // Each claim sees the numbers as the one before left them.
            let st = state::state_of(conn, session_id)?;
            match plan(&reg, &st, &used, mover, false, c) {
                Ok(Some(p)) => {
                    apply(conn, session_id, source, message_id, &c.raw, &p, by_word(mover), &c.actor, false, &used)?;
                    pass.done.push(c.raw.clone());
                }
                Ok(None) => pass.done.push(c.raw.clone()),
                Err(r) => {
                    record_refusal(conn, session_id, source, message_id, speaker_id, c, &r)?;
                    pass.refused.push((c.raw.clone(), r));
                }
            }
        }
        Ok(pass)
    }
    fn keep_refusal(&self, conn: &Connection, session_id: &str, message_id: &str, speaker_id: &str, claim: &str, r: &Refusal) -> Result<(), String> {
        let Some(c) = crate::claims::parse_line(claim) else { return Ok(()) };
        record_refusal(conn, session_id, if speaker_id == gate::TABLE { "guide" } else { "npc" }, Some(message_id), Some(speaker_id), &c, r)
    }
    fn force(&self, conn: &Connection, session_id: &str, message_id: Option<&str>, c: &Claim) -> Result<Option<Refusal>, String> {
        let reg = types::loaded();
        let (st, used) = (state::state_of(conn, session_id)?, used_ids(conn, session_id, &reg));
        // Authority sets aside who may move a tracker, never its bounds.
        let was = plan(&reg, &st, &used, Mover::Player, false, c).err();
        match plan(&reg, &st, &used, Mover::Player, true, c) {
            Ok(Some(p)) => {
                apply(conn, session_id, "gm", message_id, &c.raw, &p, "table", &c.actor, true, &used)?;
                Ok(was)
            }
            Ok(None) => Err("Nothing to apply: it already stands there.".into()),
            Err(r) => Err(r.say),
        }
    }
    fn delete_session(&self, conn: &Connection, session_id: &str) -> Result<(), String> {
        conn.execute("DELETE FROM tracker_event WHERE session_id = ?1", rusqlite::params![session_id]).map_err(err)?;
        Ok(())
    }
    fn branch_session(&self, conn: &Connection, b: &crate::branch::BranchMap) -> Result<(), String> {
        use rusqlite::types::Value;
        crate::branch::copy_rows(
            conn,
            "tracker_event",
            "session_id = ?1 AND (message_id IN (SELECT old FROM temp.branch_map) OR (message_id IS NULL AND created_at <= ?2))",
            &[Value::Text(b.from.clone()), Value::Text(b.fork_at.clone())],
            &|c, v| match c {
                "n" => None,
                "session_id" => Some(Value::Text(b.to.clone())),
                "message_id" => Some(match &v {
                    Value::Text(o) => b.new_id(o).map_or(Value::Null, |n| Value::Text(n.into())),
                    _ => v,
                }),
                _ => Some(v),
            },
        )?;
        Ok(())
    }
    fn digest_events(&self, conn: &Connection, session_id: &str) -> Result<Vec<serde_json::Value>, String> {
        Ok(state::rows(conn, session_id)?
            .into_iter()
            .filter(|l| !matches!(l.event, Event::Refused { .. }))
            .map(|l| serde_json::json!({"n": l.n, "line": l.message_id, "source": l.source, "claim": l.claim, "event": serde_json::to_value(&l.event).unwrap_or_default()}))
            .collect())
    }
    fn builtin_packs(&self) -> Vec<crate::packs::Found> {
        let b = types::loaded().packs[0].clone();
        let m = crate::packs::Manifest { name: b.name.clone(), version: b.version.clone(), for_mod: Some(types::MOD_ID.into()), provenance: b.provenance.clone(), ..Default::default() };
        vec![crate::packs::Found::builtin(m, true, &[("data/trackers/base.json", include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/trackers/base.json")))])]
    }
    /// Packs for the trackers mod: each file is checked and put in play; a bad
    /// one is a problem listed with its reason. Overlays from before go out
    /// first, so this is also a reload.
    fn take_packs(&self, packs: &[&crate::packs::Found], _gated_on: bool) -> crate::packs::Taken {
        types::clear_overlays();
        let mut out = crate::packs::Taken::default();
        out.loaded.extend(packs.iter().filter(|f| f.origin == crate::packs::Origin::Builtin).map(|f| f.name().to_string()));
        for f in packs.iter().filter(|f| f.origin != crate::packs::Origin::Builtin) {
            let mut ok = true;
            for (file, text) in &f.texts {
                match types::Data::parse(text) {
                    Err(e) => {
                        out.errors.push(format!("{file}: {e}"));
                        ok = false;
                    }
                    Ok(mut d) => {
                        if d.name.is_empty() {
                            d.name = f.name().to_string();
                        }
                        types::load_overlay(d);
                    }
                }
            }
            if ok {
                out.loaded.push(f.name().to_string());
            }
        }
        out.warnings = types::loaded().warnings();
        out
    }
}

#[cfg(test)]
mod tests;
