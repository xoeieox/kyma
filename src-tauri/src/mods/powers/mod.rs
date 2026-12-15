//! The powers mod (Final VM Run slice 5, D-168: it changes what is true).
//! Kyma has no one magic system. This mod gives the building blocks, and packs
//! bring the systems: an Ambrel pack of chimes and gods, a homebrew, later a
//! published ruleset's arts. What an ability is, needs and costs is data
//! (`types`); what a character knows, at what rank, and what they have used is
//! engine state behind the gate.
//!
//! - **Use is a claim.** "She sings the second chime" becomes
//!   `Mara: use(second-chime, target=Bram)`, from the model, the player's
//!   click or the table. The gate checks that she knows it, the limits, every
//!   need (a tracker's value, a free hand, a voice, an item, a place) and
//!   every cost, then spends, rolls for a rated skill (the core d20, rank as
//!   the modifier), writes the use and hands the ability's effect claims to the
//!   mods that judge them. A refusal is never silent: it is written to the
//!   history with its reason in words, and a model's gets one repair round.
//! - **Growth.** A pack's growth rules say when a rank moves: by use,
//!   training, a milestone, a reward, or a loss (the same table, run the other
//!   way). A rule fires once for each `count` and starts over. Growth shows and
//!   applies in the session at once; the card does not change in play. At a
//!   wrap the grown values are saved into the character's next version
//!   (`app::powers::wrap`).
//! - **Costs are tracker spends** made as rules through the trackers mod, on
//!   the line of the use, so a rewind takes the spend back with the use.
//! - **In play** per session by the `powers.use` setting (ability ids, or
//!   `all`), which a bundle, world or session sets like any other.

pub mod state;
pub mod types;
pub mod view;

use rusqlite::Connection;

use crate::chat::{self, ChatMessage};
use crate::claims::Claim;
use crate::gate::{self, Mod, Pass, Refusal};
use state::{Event, Roll, State};
use types::{Ability, Growth, Kind, Need, Per, Registry, Source, When};

pub const VERBS: &str = "use(ability, target=Name, why=...): use something you know; its needs, cost and limits are checked, and the cost is paid when it works. For a skill add dc=12 for a harder or easier try, and danger if the use is in real danger.\ntrain(ability, why=...): a lesson or practice that counts toward the ability growing.\nreward(ability, why=...): the story rewards the ability (a god's favour, a mentor's gift).\nmilestone(name, why=...): a turning point that counts toward growth (a first kill, a vow kept).\nlose(ability, why=...): a curse, a wound or a forgetting takes from it.\nrest_up(): a proper rest; gives back what comes back per rest. new_scene(): a new scene; gives back what comes back per scene.";

const SETTING: &str = "powers.use";

pub struct Powers;
pub static POWERS: Powers = Powers;

pub static SCHEMA: crate::schema::Schema = crate::schema::Schema { owner: "powers", steps: &[crate::schema::Step { legacy: 0, does: crate::schema::Do::Sql(state::SCHEMA_V1) }] };

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn refuse(reason: &str, say: String) -> Refusal {
    Refusal { reason: reason.into(), say }
}

// ------------------------------------------------------------------ in play

/// The ability ids in play in a session: the `powers.use` setting.
pub fn used_ids(conn: &Connection, session_id: &str, reg: &Registry) -> Vec<String> {
    let Some(def) = crate::registry::APP_DEFS.iter().find(|d| d.id == SETTING) else { return Vec::new() };
    let v = crate::registry::resolve(conn, def, &crate::registry::Ctx::of_session(conn, session_id)).value;
    let words: Vec<String> = v.split([',', ';', '\n']).map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect();
    if words.iter().any(|w| w == "all") {
        return reg.abilities().iter().map(|a| a.id.clone()).collect();
    }
    words.into_iter().filter(|w| reg.get(w).is_some()).collect()
}

pub fn on(conn: &Connection, session_id: &str) -> bool {
    !used_ids(conn, session_id, &types::loaded()).is_empty()
}

/// Who is in the story: the cast, the player's character, the player.
pub fn participants(conn: &Connection, session_id: &str) -> Vec<(Option<String>, String)> {
    let Ok(v) = chat::get_session(conn, session_id) else { return Vec::new() };
    let mut out: Vec<(Option<String>, String)> = v.cast.iter().map(|c| (Some(c.id.clone()), c.name.clone())).collect();
    if let Some(p) = &v.pc {
        if !out.iter().any(|(_, n)| n == &p.name) {
            out.push((Some(p.id.clone()), p.name.clone()));
        }
    }
    if !v.user_name.trim().is_empty() && !out.iter().any(|(_, n)| state::slug(n) == state::slug(&v.user_name)) {
        out.push((None, v.user_name.clone()));
    }
    out
}

/// What each person's card starts the story with.
pub fn base_of(conn: &Connection, session_id: &str) -> state::Base {
    let mut base = state::Base::default();
    for (id, name) in participants(conn, session_id) {
        let held = id
            .and_then(|id| conn.query_row("SELECT card_json FROM character WHERE id = ?1", rusqlite::params![id], |r| r.get::<_, String>(0)).ok())
            .map(|j| state::card_powers(&j))
            .unwrap_or_default();
        base.people.push((name, held));
    }
    base
}

pub fn state_of(conn: &Connection, session_id: &str) -> Result<State, String> {
    Ok(state::fold(&base_of(conn, session_id), state::rows(conn, session_id)?))
}

// ------------------------------------------------------------------ claims

struct Asked {
    first: String,
    target: Option<String>,
    dc: Option<i32>,
    danger: bool,
    why: String,
    ability: Option<String>,
}

fn read(c: &Claim) -> Asked {
    let mut pos: Vec<&str> = Vec::new();
    let (mut target, mut dc, mut danger, mut why, mut ability) = (None, None, false, String::new(), None);
    let mut it = c.args.iter();
    while let Some(a) = it.next() {
        if let Some((k, v)) = a.split_once('=') {
            match k.trim().to_lowercase().as_str() {
                "why" | "because" | "reason" => {
                    let rest: Vec<&str> = std::iter::once(v.trim()).chain(it.by_ref().map(|s| s.as_str())).collect();
                    why = rest.join(", ");
                    break;
                }
                "target" | "on" | "at" | "for" => target = Some(v.trim().to_string()),
                "dc" => dc = v.trim().parse::<i32>().ok(),
                "danger" | "risk" => danger = !matches!(v.trim().to_lowercase().as_str(), "no" | "false" | "0"),
                "ability" | "power" | "skill" => ability = Some(v.trim().to_string()),
                _ => {}
            }
        } else if matches!(a.trim().to_lowercase().as_str(), "danger" | "in_danger" | "risk") {
            danger = true;
        } else {
            pos.push(a.as_str());
        }
    }
    Asked { first: pos.first().map(|s| s.to_string()).unwrap_or_default(), target, dc, danger, why: why.trim().trim_matches('"').to_string(), ability }
}

fn mover_of(speaker: Option<&str>, source: &str) -> &'static str {
    match speaker {
        Some(s) if s == gate::PLAYER || s == gate::TABLE => "player",
        Some(_) => "model",
        None if matches!(source, "pc" | "player" | "gm" | "guide" | "table") => "player",
        None => "model",
    }
}

fn listed(reg: &Registry, used: &[String]) -> String {
    if used.is_empty() {
        "none".into()
    } else {
        used.iter().filter_map(|i| reg.get(i)).map(|a| a.id.clone()).collect::<Vec<_>>().join(", ")
    }
}

/// What someone knows, in a sentence, for a refusal.
fn knows(reg: &Registry, p: &state::Person) -> String {
    let v: Vec<String> = p.have.iter().filter_map(|h| reg.get(&h.id).map(|a| a.label.clone())).collect();
    if v.is_empty() {
        "nothing in the packs yet".into()
    } else {
        v.join(", ")
    }
}

fn clean(s: &str) -> String {
    s.replace(['(', ')', ','], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

// ------------------------------------------------------------------ needs and costs

/// Where a person's body is, if the body mod tracks it (needs read it; with no
/// body kept for them, a need on a body can't be checked and holds).
fn body_of<'a>(bodies: &'a crate::body::state::State, name: &str) -> Option<&'a crate::body::state::Body> {
    let w = state::slug(name);
    bodies.bodies.iter().find(|b| state::slug(&b.name) == w || b.id == w).or_else(|| bodies.bodies.iter().find(|b| state::slug(&b.name).split('-').any(|p| p == w)))
}

fn hands_total(b: &crate::body::state::Body) -> u32 {
    2 + b.parts.iter().filter(|p| p.id.starts_with("hand") || p.def.starts_with("hand")).count() as u32
}

fn hands_free(b: &crate::body::state::Body) -> u32 {
    let held: u32 = b.held.iter().map(|h| h.hands.len() as u32).sum();
    hands_total(b).saturating_sub(held)
}

/// A need, said: "a chime in hand".
pub fn need_words(n: &Need) -> String {
    if let Some(t) = &n.tracker {
        return format!("{t} at {} or more", n.min.clone().unwrap_or_else(|| "1".into()));
    }
    if let Some(h) = n.hands {
        return format!("{h} free hand{}", if h == 1 { "" } else { "s" });
    }
    if n.voice == Some(true) {
        return "a voice (nothing over the mouth)".into();
    }
    if let Some(i) = &n.item {
        return format!("{i} held or worn");
    }
    if let Some(p) = &n.place {
        return format!("being in {p}");
    }
    String::new()
}

fn check_need(conn: &Connection, session_id: &str, who: &state::Person, n: &Need, bodies: &Option<crate::body::state::State>) -> Result<(), Refusal> {
    let say = |reason: &str, standard: String| Err(refuse(reason, if n.say.trim().is_empty() { standard } else { n.say.trim().to_string() }));
    if let Some(t) = &n.tracker {
        match crate::trackers::standing(conn, session_id, &who.name, t, n.min.as_deref()) {
            None => return say("needs-tracker", format!("{} needs {t}, which this story doesn't keep for them.", who.name)),
            Some(s) if !s.in_play => return say("needs-tracker", format!("{} needs {}, which isn't being tracked in this story.", who.name, s.label)),
            Some(s) => {
                let want = s.min.unwrap_or(1);
                if s.value < want {
                    return say("needs-tracker", format!("{} needs {} at {} or more, and it stands at {}.", who.name, s.label, if s.min_show.is_empty() { want.to_string() } else { s.min_show }, s.show));
                }
            }
        }
        return Ok(());
    }
    let body = bodies.as_ref().and_then(|b| body_of(b, &who.name));
    if let Some(h) = n.hands {
        if let Some(b) = body {
            if hands_free(b) < h {
                let holding: Vec<String> = b.held.iter().map(|x| x.label.clone()).collect();
                return say("needs-hands", format!("{} needs {h} free hand{} for this, and is holding {}.", who.name, if h == 1 { "" } else { "s" }, if holding.is_empty() { "nothing but is bound".to_string() } else { holding.join(" and ") }));
            }
        }
        return Ok(());
    }
    if n.voice == Some(true) {
        if let Some(b) = body {
            let covered = b.worn.iter().any(|w| !w.down && (w.covering().iter().any(|r| *r == "mouth" || *r == "lips") || w.label.to_lowercase().contains("gag")));
            if covered {
                return say("needs-voice", format!("{} can't voice this with the mouth covered.", who.name));
            }
        }
        return Ok(());
    }
    if let Some(item) = &n.item {
        if let Some(b) = body {
            let w = item.to_lowercase();
            let has = b.held.iter().any(|h| h.label.to_lowercase().contains(&w) || h.item.to_lowercase().contains(&w)) || b.worn.iter().any(|x| x.label.to_lowercase().contains(&w) || x.item.to_lowercase().contains(&w));
            if !has {
                return say("needs-item", format!("{} needs {item} in hand or worn, and doesn't have one.", who.name));
            }
            return Ok(());
        }
        // No body kept for them: the item can't be seen, so it can't be shown.
        return say("needs-item", format!("{} needs {item}, and nothing in the story shows they have one (bodies aren't being tracked for them).", who.name));
    }
    if let Some(place) = &n.place {
        let here = chat::get_session(conn, session_id)
            .ok()
            .and_then(|v| v.scene_id)
            .and_then(|id| crate::scenes::get(conn, &id).ok())
            .map(|s| format!("{} {}", s.context.place, s.context.setting).to_lowercase())
            .unwrap_or_default();
        if !here.contains(&place.to_lowercase()) {
            return say("needs-place", format!("This works only in {place}, and nothing says {} is there.", who.name));
        }
    }
    Ok(())
}

/// The tracker claim for one cost, as rules make it.
fn cost_claim(c: &types::Cost, actor: &str, target: &str, ability: &str) -> Claim {
    let (verb, n) = c.verb();
    let owner = c.owner.replace("{actor}", actor).replace("{target}", target);
    let spec = if owner.trim().is_empty() { c.tracker.clone() } else { format!("{}@{}", c.tracker, owner.trim()) };
    let raw = format!("{actor}: {verb}({spec}, {n}, why={})", clean(&format!("{actor} used {ability}")));
    crate::claims::parse_line(&raw).unwrap_or(Claim { actor: actor.into(), verb: verb.into(), args: vec![spec, n.to_string()], raw })
}

pub(crate) fn cost_words(c: &types::Cost, conn: &Connection, session_id: &str, actor: &str) -> String {
    let (verb, n) = c.verb();
    let label = crate::trackers::standing(conn, session_id, actor, &c.tracker, None).map(|s| s.label).unwrap_or_else(|| c.tracker.clone());
    match verb {
        "spend" => format!("{n} {}", label.to_lowercase()),
        "raise" => format!("{} +{n}", label.to_lowercase()),
        _ => format!("{} -{n}", label.to_lowercase()),
    }
}

// ------------------------------------------------------------------ planning a use

pub(crate) struct UsePlan {
    who: String,
    name: String,
    ability: Ability,
    rank: i64,
    target: String,
    dc: Option<i32>,
    danger: bool,
    why: String,
    costs: Vec<Claim>,
}

/// Why a use can't happen now, or the plan for it. Writes nothing.
pub(crate) fn plan_use(conn: &Connection, session_id: &str, reg: &Registry, st: &State, used: &[String], c: &Claim) -> Result<UsePlan, Refusal> {
    let a = read(c);
    let word = a.ability.clone().unwrap_or(a.first.clone());
    if word.trim().is_empty() {
        return Err(refuse("no-ability", format!("use needs an ability: use({}).", used.first().map(String::as_str).unwrap_or("swordwork"))));
    }
    let Some(ab) = reg.named(&word) else {
        return Err(refuse("unknown-ability", format!("There's no ability called {word:?}. In play here: {}.", listed(reg, used))));
    };
    if !used.contains(&ab.id) {
        return Err(refuse("not-in-play", format!("{} isn't in use in this story. In play here: {}.", ab.label, listed(reg, used))));
    }
    let Some(p) = st.find(&c.actor) else {
        return Err(refuse("unknown-who", format!("{} isn't one of the people in this story, so there's no record of what they can do.", c.actor)));
    };
    let Some(have) = p.have.iter().find(|h| h.id == ab.id) else {
        let lost = p.lost.contains(&ab.id);
        return Err(refuse(
            if lost { "lost" } else { "not-known" },
            if lost {
                format!("{} no longer has {}; it was taken from them. They know: {}.", p.name, ab.label, knows(reg, p))
            } else {
                format!("{} doesn't know {}. They know: {}. Narrate the attempt falling flat, or have someone teach them.", p.name, ab.label, knows(reg, p))
            },
        ));
    };
    if let Some(l) = &ab.limit {
        let used_n = match l.per {
            Per::Scene => have.used_scene,
            Per::Rest => have.used_rest,
        };
        if used_n >= l.uses {
            let back = match l.per {
                Per::Scene => "a new scene",
                Per::Rest => "a proper rest",
            };
            return Err(refuse(
                "limit",
                format!("{} has used {} {} time{} this {} (the limit is {}). It comes back with {back}.", p.name, ab.label, used_n, if used_n == 1 { "" } else { "s" }, l.per.word(), l.uses),
            ));
        }
    }
    let bodies = crate::body::state_of(conn, session_id).ok().filter(|s| s.on);
    for n in &ab.needs {
        check_need(conn, session_id, p, n, &bodies)?;
    }
    let target = a.target.clone().unwrap_or_default();
    let costs: Vec<Claim> = ab.cost.iter().map(|c| cost_claim(c, &p.name, if target.is_empty() { &p.name } else { &target }, &ab.label)).collect();
    // Costs on one tracker are checked as a sum, so two small ones can't each pass and together overdraw.
    let mut seen: Vec<(String, String)> = Vec::new();
    for cl in &costs {
        let key = (cl.verb.clone(), cl.args.first().cloned().unwrap_or_default());
        if seen.contains(&key) {
            continue;
        }
        seen.push(key.clone());
        let total: i64 = costs.iter().filter(|x| x.verb == key.0 && x.args.first() == Some(&key.1)).map(|x| x.args.get(1).and_then(|n| n.parse::<i64>().ok()).unwrap_or(0)).sum();
        let mut sum = cl.clone();
        if sum.args.len() > 1 {
            sum.args[1] = total.to_string();
        }
        if let Err(r) = crate::trackers::would(conn, session_id, &sum) {
            let c = ab.cost.iter().find(|c| cost_claim(c, &p.name, &p.name, &ab.label).args.first() == cl.args.first());
            let what = c.map(|c| cost_words(c, conn, session_id, &p.name)).unwrap_or_default();
            return Err(refuse(
                if r.reason == "short" { "short" } else { "cost" },
                format!("{} can't pay for {} ({what}): {}", p.name, ab.label, r.say),
            ));
        }
    }
    Ok(UsePlan { who: p.key.clone(), name: p.name.clone(), ability: ab.clone(), rank: have.rank, target, dc: a.dc, danger: a.danger, why: a.why, costs })
}

// ------------------------------------------------------------------ growth

pub(crate) fn counts_for(source: Source, g: &Growth) -> impl Fn(&Event) -> bool + '_ {
    move |e: &Event| match e {
        Event::Use { ability, outcome, danger, .. } if source == Source::Use && ability == &g.ability => match g.when {
            When::Any => true,
            When::Success => matches!(outcome.as_str(), "done" | "success" | "critical" | "cost"),
            When::Failure => matches!(outcome.as_str(), "failure" | "fumble"),
            When::Danger => *danger,
        },
        Event::Counted { ability, source: s, label, .. } => ability == &g.ability && s == source.word() && (g.label.is_empty() || state::slug(label) == state::slug(&g.label)),
        _ => false,
    }
}

/// Fire the rules of `source` for (who, ability) that have enough counted, once each.
#[allow(clippy::too_many_arguments)]
fn grow(conn: &Connection, session_id: &str, reg: &Registry, source_word: &str, message_id: Option<&str>, claim: &str, who: &str, name: &str, ability: &str, source: Source) -> Result<(), String> {
    for g in reg.growth().into_iter().filter(|g| g.ability == ability && g.on == source) {
        let st = state_of(conn, session_id)?;
        let Some(ab) = reg.get(ability) else { continue };
        let n = st.progress(who, ability, &g.id(), &counts_for(source, g));
        if n < g.count {
            continue;
        }
        let rank = st.rank(who, ability);
        let note = g.note.clone();
        match rank {
            None if g.teaches && g.step > 0 => {
                let to = g.step.min(ab.top());
                state::write(conn, session_id, source_word, message_id, claim, &Event::Learned { who: who.into(), name: name.into(), ability: ability.into(), rank: to, rule: g.id(), note })?;
            }
            None => {}
            Some(r) if g.step > 0 => {
                if r >= ab.top() {
                    continue; // at the top: nothing further to give; the count waits
                }
                let to = (r + g.step).min(ab.top());
                state::write(conn, session_id, source_word, message_id, claim, &Event::Grew { who: who.into(), name: name.into(), ability: ability.into(), from: r, to, rule: g.id(), source: source.word().into(), note })?;
            }
            Some(r) => {
                let to = r + g.step;
                if to < 1 || !ab.rated() {
                    state::write(conn, session_id, source_word, message_id, claim, &Event::Lost { who: who.into(), name: name.into(), ability: ability.into(), from: r, rule: g.id(), note })?;
                } else {
                    state::write(conn, session_id, source_word, message_id, claim, &Event::Grew { who: who.into(), name: name.into(), ability: ability.into(), from: r, to, rule: g.id(), source: source.word().into(), note })?;
                }
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ commit

fn refusal_event(c: &Claim, r: &Refusal, by: &str, st: &State, reg: &Registry) -> Event {
    let a = read(c);
    let word = a.ability.clone().unwrap_or(a.first);
    let (who, name) = st.find(&c.actor).map(|p| (p.key.clone(), p.name.clone())).unwrap_or((state::slug(&c.actor), c.actor.clone()));
    Event::Refused { who, name, ability: reg.named(&word).map(|a| a.id.clone()).unwrap_or(word), claim: c.raw.clone(), reason: r.reason.clone(), say: r.say.clone(), by: by.into() }
}

fn record_refusal(conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, speaker: Option<&str>, c: &Claim, r: &Refusal) -> Result<(), String> {
    let reg = types::loaded();
    let st = state_of(conn, session_id)?;
    state::write(conn, session_id, source, message_id, &c.raw, &refusal_event(c, r, mover_of(speaker, source), &st, &reg)).map(|_| ())
}

fn substitute(effect: &str, actor: &str, target: &str) -> Option<Claim> {
    crate::claims::parse_line(&effect.replace("{actor}", actor).replace("{target}", if target.is_empty() { actor } else { target }))
}

/// Make a use: pay, roll, write, hand the effects on, count growth.
#[allow(clippy::too_many_arguments)]
fn do_use(conn: &Connection, session_id: &str, reg: &Registry, source: &str, message_id: Option<&str>, c: &Claim, p: UsePlan, pass: &mut Pass) -> Result<(), String> {
    let mut spent: Vec<String> = Vec::new();
    for (cost, claim) in p.ability.cost.iter().zip(&p.costs) {
        if let Some(r) = crate::trackers::charge(conn, session_id, source, message_id, claim)? {
            // Planned and checked just before; if the numbers moved under us, say so and stop paying.
            pass.refused.push((claim.raw.clone(), r));
            continue;
        }
        spent.push(cost_words(cost, conn, session_id, &p.name));
    }
    // A rated skill is checked with the core d20; rank is the modifier.
    let (outcome, roll) = if p.ability.rated() {
        let dc = p.dc.or(p.ability.dc).unwrap_or(12);
        let m = crate::checks::roll_with(conn, &crate::dice::D20, session_id, None, &p.name, &p.ability.label, crate::checks::Difficulty::Moderate, Some(dc), p.rank as i32)?;
        match crate::checks::of(&m) {
            Some(ch) => (ch.outcome.clone(), Some(Roll { die: ch.die, modifier: ch.modifier, dc: ch.dc, total: ch.total })),
            None => ("success".to_string(), None),
        }
    } else {
        ("done".to_string(), None)
    };
    let works = matches!(outcome.as_str(), "done" | "success" | "critical" | "cost");
    let effects: Vec<String> = if works { p.ability.effect.iter().filter_map(|e| substitute(e, &p.name, &p.target)).map(|c| c.raw).collect() } else { Vec::new() };
    state::write(
        conn,
        session_id,
        source,
        message_id,
        &c.raw,
        &Event::Use { who: p.who.clone(), name: p.name.clone(), ability: p.ability.id.clone(), target: p.target.clone(), outcome: outcome.clone(), roll, danger: p.danger || in_danger(conn, session_id), spent, effects: effects.clone(), why: p.why.clone() },
    )?;
    for e in &effects {
        if let Some(cl) = crate::claims::parse_line(e) {
            pass.follow.push(cl);
        }
    }
    grow(conn, session_id, reg, source, message_id, &c.raw, &p.who, &p.name, &p.ability.id, Source::Use)?;
    pass.done.push(c.raw.clone());
    Ok(())
}

/// A fight is on: the log's last lines hold a combat event and no end.
fn in_danger(conn: &Connection, session_id: &str) -> bool {
    chat::messages(conn, session_id).map(|m| m.iter().rev().take(8).any(|x| x.kind == "combat")).unwrap_or(false)
}

/// Train, reward, milestone or lose: the claim only counts; the pack's rules decide what it earns.
#[allow(clippy::type_complexity)]
fn plan_count(reg: &Registry, st: &State, used: &[String], c: &Claim) -> Result<(String, String, Vec<(String, Source)>, String, String), Refusal> {
    let a = read(c);
    let source = match c.verb.as_str() {
        "train" => Source::Training,
        "reward" => Source::Reward,
        "milestone" => Source::Milestone,
        _ => Source::Loss,
    };
    let Some(p) = st.find(&c.actor) else {
        return Err(refuse("unknown-who", format!("{} isn't one of the people in this story, so there's no record of what they can do.", c.actor)));
    };
    let rules: Vec<&Growth> = reg.growth().into_iter().filter(|g| g.on == source).collect();
    let (label, abilities): (String, Vec<String>) = if source == Source::Milestone {
        let label = a.first.clone();
        if label.is_empty() {
            return Err(refuse("no-ability", "milestone needs a name: milestone(first kill).".into()));
        }
        let hit: Vec<String> = rules.iter().filter(|g| g.label.is_empty() || state::slug(&g.label) == state::slug(&label)).map(|g| g.ability.clone()).filter(|ab| used.contains(ab)).collect();
        (label, hit)
    } else {
        let word = a.ability.clone().unwrap_or(a.first.clone());
        if word.trim().is_empty() {
            return Err(refuse("no-ability", format!("{} needs an ability: {}({}).", c.verb, c.verb, used.first().map(String::as_str).unwrap_or("swordwork"))));
        }
        let Some(ab) = reg.named(&word) else {
            return Err(refuse("unknown-ability", format!("There's no ability called {word:?}. In play here: {}.", listed(reg, used))));
        };
        if !used.contains(&ab.id) {
            return Err(refuse("not-in-play", format!("{} isn't in use in this story. In play here: {}.", ab.label, listed(reg, used))));
        }
        if !rules.iter().any(|g| g.ability == ab.id) {
            return Err(refuse("no-rule", format!("Nothing in the packs says {} changes through {}. It can grow by: {}.", ab.label, source.word(), sources_of(reg, &ab.id))));
        }
        (String::new(), vec![ab.id.clone()])
    };
    let mut keep = Vec::new();
    for id in abilities {
        let knows = p.have.iter().any(|h| h.id == id);
        let teaches = rules.iter().any(|g| g.ability == id && g.teaches);
        if knows || (teaches && source != Source::Loss) {
            keep.push((id, source));
        }
    }
    if keep.is_empty() {
        let w = a.ability.clone().unwrap_or(a.first.clone());
        return Err(refuse(
            if source == Source::Milestone { "no-rule" } else { "not-known" },
            if source == Source::Milestone {
                format!("No ability {} knows grows from the milestone {:?}.", p.name, a.first)
            } else {
                format!("{} doesn't know {w}, and nothing here teaches it through {}. They know: {}.", p.name, source.word(), knows_of(reg, p))
            },
        ));
    }
    Ok((p.key.clone(), p.name.clone(), keep, label, a.why))
}

fn knows_of(reg: &Registry, p: &state::Person) -> String {
    knows(reg, p)
}

fn sources_of(reg: &Registry, ability: &str) -> String {
    let v: Vec<&str> = {
        let mut v: Vec<&str> = reg.growth().iter().filter(|g| g.ability == ability).map(|g| g.on.word()).collect();
        v.dedup();
        v
    };
    if v.is_empty() {
        "nothing".into()
    } else {
        v.join(", ")
    }
}

impl Mod for Powers {
    fn id(&self) -> &'static str {
        types::MOD_ID
    }
    fn needs(&self) -> &'static [&'static str] {
        &["trackers", "dice", "body"]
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
        matches!(verb, "use" | "train" | "reward" | "milestone" | "lose" | "rest_up" | "new_scene")
    }
    fn state_block(&self, conn: &Connection, session_id: &str, _speaker_id: &str, speaker_name: &str, history: &[ChatMessage]) -> String {
        view::block(conn, session_id, history, Some(speaker_name))
    }
    fn table_block(&self, conn: &Connection, session_id: &str, history: &[ChatMessage]) -> String {
        view::block(conn, session_id, history, None)
    }
    fn judge(&self, conn: &Connection, session_id: &str, _speaker_id: &str, claims: &[Claim]) -> Result<Vec<(String, Refusal)>, String> {
        let reg = types::loaded();
        let (st, used) = (state_of(conn, session_id)?, used_ids(conn, session_id, &reg));
        let mut out = Vec::new();
        for c in claims {
            let r = match c.verb.as_str() {
                "use" => plan_use(conn, session_id, &reg, &st, &used, c).err(),
                "train" | "reward" | "milestone" | "lose" => plan_count(&reg, &st, &used, c).err(),
                _ => None,
            };
            // A claim about nobody here isn't worth a repair round.
            if let Some(r) = r.filter(|r| r.reason != "unknown-who") {
                out.push((c.raw.clone(), r));
            }
        }
        Ok(out)
    }
    fn repair_note(&self, refused: &[(String, Refusal)]) -> String {
        let lines: Vec<String> = refused.iter().map(|(c, r)| format!("- {c}: refused ({}) because {}", r.reason, r.say)).collect();
        format!(
            "(Kyma, keeper of the powers: some of your ability claims can't happen as things stand.\n{}\nRewrite your reply so it matches. Keep everything else as it was, word for word where you can; change only what these refusals touch (the attempt can fail for the reason given, or the character can do something else). End with the corrected <ACTIONS> block.)",
            lines.join("\n")
        )
    }
    fn commit(&self, conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, speaker_id: Option<&str>, claims: &[Claim], _waiting: bool) -> Result<Pass, String> {
        let reg = types::loaded();
        let used = used_ids(conn, session_id, &reg);
        let mut pass = Pass::default();
        for c in claims {
            // Each claim sees the record as the one before left it.
            let st = state_of(conn, session_id)?;
            match c.verb.as_str() {
                "use" => match plan_use(conn, session_id, &reg, &st, &used, c) {
                    Ok(p) => do_use(conn, session_id, &reg, source, message_id, c, p, &mut pass)?,
                    Err(r) => {
                        record_refusal(conn, session_id, source, message_id, speaker_id, c, &r)?;
                        pass.refused.push((c.raw.clone(), r));
                    }
                },
                "train" | "reward" | "milestone" | "lose" => match plan_count(&reg, &st, &used, c) {
                    Ok((who, name, list, label, why)) => {
                        for (ability, src) in list {
                            state::write(conn, session_id, source, message_id, &c.raw, &Event::Counted { who: who.clone(), name: name.clone(), ability: ability.clone(), source: src.word().into(), label: label.clone(), why: why.clone() })?;
                            grow(conn, session_id, &reg, source, message_id, &c.raw, &who, &name, &ability, src)?;
                        }
                        pass.done.push(c.raw.clone());
                    }
                    Err(r) => {
                        record_refusal(conn, session_id, source, message_id, speaker_id, c, &r)?;
                        pass.refused.push((c.raw.clone(), r));
                    }
                },
                "rest_up" => {
                    let who = read(c).first;
                    let who = if who.is_empty() { c.actor.clone() } else { who };
                    let key = if matches!(state::slug(&who).as_str(), "all" | "everyone" | "party") { String::new() } else { st.find(&who).map(|p| p.key.clone()).unwrap_or_default() };
                    state::write(conn, session_id, source, message_id, &c.raw, &Event::Rested { who: key, per: "rest".into() })?;
                    pass.done.push(c.raw.clone());
                }
                "new_scene" => {
                    state::write(conn, session_id, source, message_id, &c.raw, &Event::Rested { who: String::new(), per: "scene".into() })?;
                    pass.done.push(c.raw.clone());
                }
                _ => {}
            }
        }
        Ok(pass)
    }
    fn keep_refusal(&self, conn: &Connection, session_id: &str, message_id: &str, speaker_id: &str, claim: &str, r: &Refusal) -> Result<(), String> {
        let Some(c) = crate::claims::parse_line(claim) else { return Ok(()) };
        record_refusal(conn, session_id, if speaker_id == gate::TABLE { "guide" } else { "npc" }, Some(message_id), Some(speaker_id), &c, r)
    }
    /// Table authority sets aside a limit, a missing need or a missing know-how; the cost still tries, and the record says forced.
    fn force(&self, conn: &Connection, session_id: &str, message_id: Option<&str>, c: &Claim) -> Result<Option<Refusal>, String> {
        let reg = types::loaded();
        let (st, used) = (state_of(conn, session_id)?, used_ids(conn, session_id, &reg));
        if c.verb != "use" {
            return Err(format!("{} can't be forced; the table can use it plainly.", c.verb));
        }
        let was = plan_use(conn, session_id, &reg, &st, &used, c).err();
        let a = read(c);
        let word = a.ability.clone().unwrap_or(a.first.clone());
        let ab = reg.named(&word).ok_or_else(|| format!("There's no ability called {word:?}."))?;
        let p = st.find(&c.actor).ok_or_else(|| format!("{} isn't in this story.", c.actor))?;
        // Teach it for the moment if they didn't know it: the table said so.
        if !p.have.iter().any(|h| h.id == ab.id) {
            state::write(conn, session_id, "gm", message_id, &c.raw, &Event::Learned { who: p.key.clone(), name: p.name.clone(), ability: ab.id.clone(), rank: 1, rule: "table".into(), note: "the table said so".into() })?;
        }
        let st = state_of(conn, session_id)?;
        let p = st.find(&c.actor).ok_or("gone")?;
        let have = p.have.iter().find(|h| h.id == ab.id).ok_or("gone")?;
        let costs: Vec<Claim> = ab.cost.iter().map(|x| cost_claim(x, &p.name, &a.target.clone().unwrap_or_default(), &ab.label)).collect();
        let plan = UsePlan { who: p.key.clone(), name: p.name.clone(), ability: ab.clone(), rank: have.rank, target: a.target.unwrap_or_default(), dc: a.dc, danger: a.danger, why: a.why, costs };
        let mut pass = Pass::default();
        do_use(conn, session_id, &reg, "gm", message_id, c, plan, &mut pass)?;
        if let Some((_, r)) = pass.refused.first() {
            return Err(format!("It was set aside, but paying for it failed: {}", r.say));
        }
        Ok(was)
    }
    fn delete_session(&self, conn: &Connection, session_id: &str) -> Result<(), String> {
        conn.execute("DELETE FROM powers_event WHERE session_id = ?1", rusqlite::params![session_id]).map_err(err)?;
        Ok(())
    }
    fn branch_session(&self, conn: &Connection, b: &crate::branch::BranchMap) -> Result<(), String> {
        use rusqlite::types::Value;
        crate::branch::copy_rows(
            conn,
            "powers_event",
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
    /// Packs for the powers mod: each file is checked and put in play; a bad
    /// one is a problem listed with its reason. Overlays from before go out
    /// first, so this is also a reload.
    fn take_packs(&self, packs: &[&crate::packs::Found], _gated_on: bool) -> crate::packs::Taken {
        types::clear_overlays();
        let mut out = crate::packs::Taken::default();
        for f in packs.iter() {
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

/// The newest visible line: what a table edit is tied to, so rewinding past it undoes it.
pub fn last_line(conn: &Connection, session_id: &str) -> Option<String> {
    chat::messages(conn, session_id).ok()?.last().map(|m| m.id.clone())
}

/// Kinds in the order a sheet lists them.
pub fn kind_order(k: Kind) -> u8 {
    match k {
        Kind::Skill => 0,
        Kind::Technique => 1,
        Kind::Art => 2,
        Kind::Spell => 3,
        Kind::Miracle => 4,
    }
}

#[cfg(test)]
mod tests;
