//! Wounds (D-291): where a blow landed and what it did to the limb. The fight
//! asks the body mod to place a blow (`fight.where`); the blow's damage then
//! stays on the body as a wound on that limb or region. A crippled arm or leg
//! stops working through the same gate that refuses a grip with a busy hand
//! (`limb-crippled`), so the model can't narrate a sword in a hand that no
//! longer works. Off unless the session's `combat.wounds` rule is on.
//!
//! Numbers here are a first cut, tuned in play (D-293): a limb that has taken
//! a fifth of the wearer's max HP is wounded, a third badly wounded, half
//! crippled. Head and torso never cripple.

use rusqlite::Connection;

use super::pack::{self, Pack};
use super::rules::{self, place_of, region_words, side, stem, Place};
use super::state::{Body, State, Wound};
use crate::encounter::{self, Hit};

/// The limb or region a wound belongs to, for a region or spot id (`forearm_l`, `collarbone_r`).
pub fn zone_of(id: &str) -> Option<String> {
    let s = side(id).map(|x| &x[..1]);
    let base = stem(id);
    let region = pack::base().spot(base).map_or(base, |d| d.within.as_str());
    let sided = |z: &str| s.map(|s| format!("{z}_{s}"));
    match stem(region) {
        "head" | "face" | "ear" | "neck" => Some("head".into()),
        "chest" | "back" | "waist" => Some("torso".into()),
        "shoulder" | "upper_arm" | "elbow" | "forearm" | "wrist" | "hand" | "fingers" => sided("arm"),
        "thigh" | "knee" | "shin" | "calf" | "ankle" | "foot" => sided("leg"),
        _ => None,
    }
}

pub fn zone_words(zone: &str) -> String {
    region_words(zone)
}

fn share(w: &Wound) -> f64 {
    w.taken.max(0) as f64 / w.max.max(1) as f64
}

/// 0 bruised, 1 wounded, 2 badly wounded, 3 crippled (limbs only).
pub fn level(w: &Wound) -> i32 {
    let l = match share(w) {
        s if s < 0.2 => 0,
        s if s < 0.35 => 1,
        s if s < 0.5 => 2,
        _ => 3,
    };
    if l == 3 && !(w.zone.starts_with("arm") || w.zone.starts_with("leg")) {
        2
    } else {
        l
    }
}

pub fn grade(w: &Wound) -> &'static str {
    ["bruised", "wounded", "badly wounded", "crippled"][level(w) as usize]
}

pub fn crippled(w: &Wound) -> bool {
    level(w) == 3
}

/// What an attacker's wounded arms take off their roll: the better arm decides
/// (one good arm still fights), 0 to -3.
pub fn arm_penalty(b: &Body) -> i32 {
    let worst = |side: &str| b.wounds.iter().find(|w| w.zone == format!("arm_{side}")).map_or(0, level);
    -worst("l").min(worst("r"))
}

const MARKERS: [&str; 8] = ["at", "for", "to", "into", "through", "across", "on", "in"];
const SKIP: [&str; 10] = ["the", "a", "an", "his", "her", "their", "its", "my", "your", "that"];
const NOT_A_PLACE: [&str; 10] = ["left", "right", "him", "her", "them", "it", "me", "you", "us", "ground"];

/// The place the move's words aim at, if they name one ("a wide cut for his throat").
fn aimed(s: &State, b: &Body, p: &Pack, words: &str) -> Option<Place> {
    let w: Vec<String> = words.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|x| !x.is_empty()).map(str::to_string).collect();
    for (i, t) in w.iter().enumerate() {
        if !MARKERS.contains(&t.as_str()) {
            continue;
        }
        let rest: Vec<&str> = w[i + 1..].iter().map(String::as_str).skip_while(|x| SKIP.contains(x)).take(2).collect();
        for n in (1..=rest.len()).rev() {
            let phrase = rest[..n].join(" ");
            if NOT_A_PLACE.contains(&phrase.as_str()) {
                continue;
            }
            if let Ok(place) = place_of(s, b, p, &phrase) {
                return Some(place);
            }
        }
    }
    None
}

fn roll(session_id: &str, n: usize, tag: &str, sides: u64) -> usize {
    (crate::chance::roll(&crate::chance::combat_key(session_id, n, Some(tag)), sides) - 1).max(0) as usize
}

/// A place on the body for a blow that nobody aimed.
fn from_table(b: &Body, p: &Pack, session_id: &str, n: usize) -> Option<Place> {
    let rows: Vec<&pack::HitRow> = pack::base().hit_table.iter().filter(|r| b.has(p, &r.region)).collect();
    let total: u32 = rows.iter().map(|r| r.weight).sum();
    if total == 0 {
        return None;
    }
    let mut at = roll(session_id, n, "where", total as u64) as u32;
    for r in &rows {
        if at < r.weight {
            return Some(Place { region: r.region.clone(), spot: None });
        }
        at -= r.weight;
    }
    None
}

/// Where a blow that hurt landed (D-283, D-291). Aimed at a spot, it lands there
/// when it beat the defence by enough (3 for a part, 5 for a small target) and
/// spills to a neighbour otherwise; aimed at a limb, it lands there; unaimed,
/// the pack's table picks. Humanoid bodies only for now (D-299).
pub fn locate(conn: &Connection, session_id: &str, fight: &encounter::State, ev: &encounter::Event, n: usize, player: &str) -> Option<Hit> {
    let encounter::Event::Act { actor, action, target, die, style, edge, result, delta, why, .. } = ev else { return None };
    let s = super::state_of(conn, session_id).ok().filter(|s| s.on)?;
    let tid = if target == player { super::PC } else { target.as_str() };
    let b = s.body(tid)?;
    if super::rig::of(b).is_some() {
        return None;
    }
    let p = pack::base();
    let target_f = fight.fighter(target)?;
    let bonus = fight.fighter(actor).and_then(|f| f.entrant.sheet.action(action)).map_or(0, |a| a.bonus);
    let margin = if result == "critical" { 99 } else { die + bonus + style + edge - target_f.entrant.sheet.ac };
    let line = format!("{} {}", fight.intent(actor).map_or("", |i| i.line.as_str()), why);
    let mut place = aimed(&s, b, p, &line);
    if let Some(pl) = &place {
        let need = pl.spot.as_deref().and_then(|id| p.spots.iter().find(|d| d.id == stem(id))).map_or(0, |d| match d.size.as_str() {
            "small" => 5,
            "part" => 3,
            _ => 0,
        });
        if margin < need {
            let d = pl.spot.as_deref().and_then(|id| p.spots.iter().find(|d| d.id == stem(id)));
            let near = d.map(|d| d.near.as_slice()).unwrap_or(&[]);
            let sd = pl.spot.as_deref().and_then(|id| side(id)).or_else(|| side(&pl.region)).map(|x| if x.starts_with('l') { "left " } else { "right " }).unwrap_or("");
            let pick = (!near.is_empty()).then(|| near[roll(session_id, n, "spill", near.len() as u64)].replace('_', " "));
            place = pick.and_then(|w| place_of(&s, b, p, &format!("{sd}{w}")).ok()).or_else(|| Some(Place { region: pl.region.clone(), spot: None }));
        }
    }
    let place = place.or_else(|| from_table(b, p, session_id, n))?;
    let id = place.spot.clone().unwrap_or_else(|| place.region.clone());
    let zone = zone_of(&place.region).or_else(|| zone_of(&id))?;
    let label = place.spot.as_deref().map(rules::spot_words).unwrap_or_else(|| region_words(&place.region));
    // Armour where it landed turns some of it aside, by how the weapon hurts.
    let kind = super::fight::weapon_of(action).and_then(|i| i.strikes.clone()).unwrap_or_else(|| "blunt".into());
    let (soak, worn_name) = armour(b, &place.region, &kind, -delta);
    let dealt = (-delta - soak).max(0);
    // What this blow does to the limb, given what it had already taken.
    let max = target_f.entrant.sheet.hp;
    let had = b.wounds.iter().find(|w| w.zone == zone).map_or(0, |w| w.taken);
    let after = Wound { zone: zone.clone(), label: label.clone(), taken: had + dealt, max, bleeds: false };
    let was = Wound { taken: had, ..after.clone() };
    let name = &b.name;
    let note = if crippled(&after) && !crippled(&was) {
        let held = b.held.iter().filter(|h| h.hands.iter().any(|x| zone_of(x).as_deref() == Some(zone.as_str()))).map(|h| h.label.clone()).collect::<Vec<_>>();
        let drops = if held.is_empty() { String::new() } else { format!(" What it held falls: {}.", held.join(", ")) };
        let does = if zone.starts_with("arm") { "can no longer hold or strike" } else { "can no longer bear weight" };
        format!("{name}'s {} is crippled: it {does}.{drops}", zone_words(&zone))
    } else if level(&after) > level(&was) && level(&after) >= 2 {
        format!("{name}'s {} is {} and slows them.", zone_words(&zone), grade(&after))
    } else {
        String::new()
    };
    let note = match (soak > 0, worn_name) {
        (true, Some(n)) => format!("{} The {n} turns {} of the {kind} blow aside.", note, if soak * 2 >= -delta { "most" } else { "some" }).trim().to_string(),
        _ => note,
    };
    Some(Hit { id, label, note, soak })
}

/// HP of a blow of `dmg` that what is worn over `region` turns aside, and the
/// best piece's name. Pieces stack (each stops its percent of what is left),
/// and a blow always does at least 1.
fn armour(b: &Body, region: &str, kind: &str, dmg: i32) -> (i32, Option<String>) {
    let p = pack::base();
    let mut left = 1.0_f64;
    let mut best: Option<(u32, String)> = None;
    for w in b.worn.iter().filter(|w| w.covering().contains(&region)) {
        let pct = p.item(&w.item).and_then(|i| i.stops.get(kind).copied()).unwrap_or(0);
        if pct > 0 {
            left *= 1.0 - pct as f64 / 100.0;
            if best.as_ref().is_none_or(|(x, _)| pct > *x) {
                best = Some((pct, w.label.clone()));
            }
        }
    }
    let soak = ((dmg as f64) * (1.0 - left)).round() as i32;
    ((soak.min(dmg - 1)).max(0), best.map(|(_, n)| n))
}

/// Who is losing HP to an open wound at a round's end: one HP for each wound
/// that still bleeds, up to three.
pub fn bleeding(conn: &Connection, session_id: &str, fight: &encounter::State, player: &str) -> Vec<(String, i32, String)> {
    let Some(s) = super::state_of(conn, session_id).ok().filter(|s| s.on) else { return Vec::new() };
    fight
        .fighters
        .iter()
        .filter_map(|f| {
            let id = if f.entrant.id == player { super::PC } else { f.entrant.id.as_str() };
            let open: Vec<&Wound> = s.body(id)?.wounds.iter().filter(|w| w.bleeds).collect();
            (!open.is_empty()).then(|| (f.entrant.id.clone(), (open.len() as i32).min(3), open[0].label.clone()))
        })
        .collect()
}

/// After a settled line: a blow that landed leaves its wound, a crippled arm
/// lets go of what it held, rest mends. Rows hang off the fight line, so
/// rewinding the fight takes them back.
pub fn after(conn: &Connection, session_id: &str, line_id: &str, before: &encounter::State, ev: &encounter::Event, player: &str) -> Result<(), String> {
    let s = super::state_of(conn, session_id)?;
    if !s.on {
        return Ok(());
    }
    let body = |f: &str| s.body(if f == player { super::PC } else { f }).map(|b| b.id.clone());
    match ev {
        encounter::Event::Act { target, action, delta, at: Some(h), .. } if *delta < 0 => {
            let (Some(id), Some(zone)) = (body(target), zone_of(&h.id)) else { return Ok(()) };
            let max = before.fighter(target).map_or(1, |f| f.entrant.sheet.hp);
            // A cut or a thrust that took a fifth of their health stays open and bleeds.
            let kind = super::fight::weapon_of(action).and_then(|i| i.strikes.clone()).unwrap_or_else(|| "blunt".into());
            let bleeds = kind != "blunt" && -delta * 5 >= max;
            super::write(conn, session_id, "engine", Some(line_id), &format!("fight: wound to the {}", h.label), &super::Event::Wound { id: id.clone(), zone: zone.clone(), label: h.label.clone(), hp: -delta, max, bleeds })?;
            let now = super::state_of(conn, session_id)?;
            let b = now.body(&id).ok_or("no body")?;
            if b.wounds.iter().any(|w| w.zone == zone && crippled(w)) && zone.starts_with("arm") {
                for held in b.held.iter().filter(|x| x.hands.iter().any(|hand| zone_of(hand).as_deref() == Some(zone.as_str()))) {
                    super::write(conn, session_id, "engine", Some(line_id), &format!("fight: the {} falls from a crippled {}", held.label, zone_words(&zone)), &super::Event::Unhold { id: id.clone(), item: held.item.clone() })?;
                }
            }
        }
        // Rest mends wounds (the bad ones scar); first aid or a potion only binds them, so they stop bleeding.
        encounter::Event::Rest { ids, hp, .. } => {
            for f in ids {
                if let Some(id) = body(f) {
                    let (why, full) = if hp.is_none() { ("fight: rest mends", true) } else { ("fight: wounds bound", false) };
                    super::write(conn, session_id, "engine", Some(line_id), why, &super::Event::Mend { id, full })?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}
