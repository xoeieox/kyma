//! The stim loop (Option B, ratified 2026-10-22): a touch between two bodies
//! raises what each touching part feels, on the ladders packs declare. The
//! counters live in the fold and never print; the block says a ladder's word.
//! A contact that stays holds them; once it is gone, time walks them back
//! down, counted in lines of the log, not the clock.
//! No ladder declared in any loaded pack: no stims, no Sensing words.

use super::pack::{self, AttrDef, Family};
use super::rules;
use super::state::{Body, Event, Kind, State};

/// Steps of a counter per word of its ladder.
pub const RUNG: i32 = 2;
/// Beats (lines of the log) per step a counter falls back while nothing raises it.
pub const FADE: i64 = 2;

fn kind_word(k: Kind) -> &'static str {
    match k {
        Kind::Holds => "holds",
        Kind::HandOn => "touches",
        Kind::FootOn => "foot",
        Kind::RestsOn => "rests",
        Kind::Inside => "inside",
    }
}

/// Every ladder in the loaded packs, with the family that declares it.
fn ladders() -> Vec<(&'static Family, &'static AttrDef)> {
    pack::base().all_families().into_iter().flat_map(|f| f.attrs.iter().filter(|a| a.ladder().is_some()).map(move |a| (f, a))).collect()
}

/// A ladder by its key: the first loaded pack to declare it.
pub fn ladder(key: &str) -> Option<(&'static Family, &'static AttrDef)> {
    ladders().into_iter().find(|(_, a)| a.id == key)
}

/// The highest step a counter on this ladder reaches: its top word.
pub fn top(key: &str) -> i32 {
    ladder(key).and_then(|(_, a)| a.ladder()).map(|w| (w.len() as i32 - 1) * RUNG).unwrap_or(0)
}

/// Does a contact that raises this ladder stay on this part (either side of it)?
pub fn held(s: &State, id: &str, part: &str, key: &str) -> bool {
    let Some((_, a)) = ladder(key) else { return false };
    let raises = |k: Kind| a.raised_by.is_empty() || a.raised_by.iter().any(|w| w == kind_word(k));
    s.contacts.iter().any(|c| c.anchor().is_none() && raises(c.kind) && ((c.to == id && c.region.as_deref() == Some(part)) || (c.from == id && c.limb == part && c.with.is_none())))
}

fn rung(step: i32, len: usize) -> usize {
    ((step.max(0) / RUNG) as usize).min(len.saturating_sub(1))
}

/// The ladders this part of this body feels: every universal ladder, and the
/// ladders its own family gives that part.
pub fn feels(b: &Body, part: &str) -> Vec<(&'static Family, &'static AttrDef)> {
    let own = b.part(part);
    ladders()
        .into_iter()
        .filter(|(f, a)| a.universal || own.is_some_and(|x| x.family == f.id && f.parts.iter().find(|d| d.id == x.def).is_some_and(|d| d.attrs.is_empty() || d.attrs.contains(&a.id))))
        .collect()
}

/// May these bodies' touch reach this ladder on this part: the part in play,
/// and a gated ladder's family in play for every body involved.
fn in_play(s: &State, b: &Body, part: &str, f: &Family, with: &[&Body]) -> bool {
    rules::in_play(s, b, part) && (f.tier.is_none() || rules::tier_check(s, &f.id, with, "").is_ok())
}

/// The stims a judged claim's touches make. For each contact between bodies,
/// or of a body on itself (Erah 10-23: self-touch feels like a partner's):
/// the part touched, and the part touching when it is the part itself (not a
/// held thing), on every ladder each feels that the contact raises.
pub fn stims(s: &State, events: &[Event]) -> Vec<Event> {
    let mut out = Vec::new();
    for e in events {
        let c = match e {
            Event::Touch { contact } => contact,
            Event::Did { touch: Some(contact), .. } => contact,
            _ => continue,
        };
        let (Some(doer), Some(done)) = (s.body(&c.from), s.body(&c.to)) else { continue };
        let mut sides = Vec::new();
        if let Some(r) = &c.region {
            sides.push((done, r.as_str()));
        }
        if c.with.is_none() {
            sides.push((doer, c.limb.as_str()));
        }
        for (b, part) in sides {
            for (f, a) in feels(b, part) {
                if !a.raised_by.is_empty() && !a.raised_by.iter().any(|k| k == kind_word(c.kind)) {
                    continue;
                }
                if !in_play(s, b, part, f, &[doer, done]) {
                    continue;
                }
                out.push(Event::Stim { id: b.id.clone(), part: part.to_string(), key: a.id.clone(), sign: 1 });
            }
        }
    }
    out
}

/// The word set for this part's ladder by hand (the GM's), if any: on the
/// body's own part, or on a rig part.
fn set_word<'a>(s: &'a State, b: &'a Body, part: &str, key: &str) -> Option<&'a str> {
    match b.part(part) {
        Some(x) => x.attrs.get(key).map(|v| v.as_str()),
        None => s.overrides.iter().find(|o| o.id == b.id && o.part == part && o.key == key).map(|o| o.value.as_str()),
    }
}

/// The word this part's ladder stands at now, if it is anything but at rest.
fn word_now(s: &State, b: &Body, part: &str, key: &str) -> Option<String> {
    let (f, a) = ladder(key)?;
    if !in_play(s, b, part, f, &[b]) {
        return None;
    }
    if let Some(w) = set_word(s, b, part, key) {
        return Some(w.to_string());
    }
    let w = a.ladder()?;
    let x = s.senses.iter().find(|x| x.id == b.id && x.part == part && x.key == key)?;
    let r = rung(s.level(x), w.len());
    (r > 0).then(|| w[r].clone())
}

/// A body's Sensing words for the block: "chest warm, left hand stirred and damp".
pub fn words(s: &State, b: &Body) -> String {
    let mut seen: Vec<(&str, &str)> = Vec::new();
    let own = b.parts.iter().flat_map(|x| x.attrs.keys().map(move |k| (x.id.as_str(), k.as_str())));
    let rig = s.overrides.iter().filter(|o| o.id == b.id).map(|o| (o.part.as_str(), o.key.as_str()));
    let felt = s.senses.iter().filter(|x| x.id == b.id).map(|x| (x.part.as_str(), x.key.as_str()));
    for pk in felt.chain(own).chain(rig) {
        if !seen.contains(&pk) {
            seen.push(pk);
        }
    }
    let mut out: Vec<(&str, Vec<String>)> = Vec::new();
    for (part, key) in seen {
        let Some(w) = word_now(s, b, part, key) else { continue };
        match out.iter_mut().find(|o| o.0 == part) {
            Some(o) => o.1.push(w),
            None => out.push((part, vec![w])),
        }
    }
    out.into_iter().map(|(part, ws)| format!("{} {}", rules::part_words(b, part), ws.join(" and "))).collect::<Vec<_>>().join(", ")
}

/// A stim that moved a part to its ladder's next word, told: "Bram's chest
/// turns warm". Within a word, or under a word set by hand, nothing is told.
pub fn turned(s: &State, id: &str, part: &str, key: &str) -> Option<String> {
    let b = s.body(id)?;
    let (f, a) = ladder(key)?;
    if !in_play(s, b, part, f, &[b]) || set_word(s, b, part, key).is_some() {
        return None;
    }
    let w = a.ladder()?;
    let x = s.senses.iter().find(|x| x.id == id && x.part == part && x.key == key)?;
    let (now, was) = (rung(s.level(x), w.len()), rung(x.was, w.len()));
    (now != was && now > 0).then(|| format!("{}'s {} turns {}", b.name, rules::part_words(b, part), w[now]))
}

/// Is a ladder word showing for anyone (the block's rule line goes with it).
pub fn any(s: &State) -> bool {
    s.bodies.iter().any(|b| !words(s, b).is_empty())
}
