//! The fight link, first cut (F5 with the body mod, D-171): bodies give
//! edge on attack rolls, and what the fight settles moves bodies. A fighter
//! is the same id as their body, except the player's fighter, whose body
//! is `PC`. Monsters without a body are left alone both ways.

use rusqlite::Connection;

use super::state::{Contact, Event, Held, Kind, Range, State};
use super::{pack, state_of, write, PC};
use crate::encounter;

/// A fighter's body id.
fn body_of<'a>(s: &State, fighter: &'a str, player: &str) -> Option<&'a str> {
    let id = if fighter == player { PC } else { fighter };
    s.body(id).map(|_| if fighter == player { PC } else { fighter })
}

fn on_the_ground(s: &State, id: &str) -> bool {
    s.body(id).is_some_and(|b| matches!(b.base(pack::base()), "prone" | "supine" | "pinned" | "all_fours" | "sitting"))
}

/// What the bodies add to `attacker`'s roll against `target`, with the
/// reasons in words. Pinned or down: +2 (one of them); held by anyone: +1;
/// the attacker pinned: -2, on the ground against someone standing: -2.
pub fn edge(s: &State, attacker: &str, target: &str) -> (i32, Vec<String>) {
    let mut e = 0;
    let mut why = Vec::new();
    if s.pinned_by(target).is_some() {
        e += 2;
        why.push(format!("{} is pinned", s.name(target)));
    } else if on_the_ground(s, target) && !on_the_ground(s, attacker) {
        e += 2;
        why.push(format!("{} is on the ground", s.name(target)));
    }
    if s.onto(target).any(|c| matches!(c.kind, Kind::Holds)) && s.pinned_by(target).is_none() {
        e += 1;
        why.push(format!("{} is held", s.name(target)));
    }
    if s.pinned_by(attacker).is_some() {
        e -= 2;
        why.push(format!("{} is pinned", s.name(attacker)));
    } else if on_the_ground(s, attacker) && !on_the_ground(s, target) {
        e -= 2;
        why.push(format!("{} fights from the ground", s.name(attacker)));
    }
    (e, why)
}

/// Every attacker-target pair's body edge, for the fight engine to add.
pub fn edges(conn: &Connection, session_id: &str, fight: &encounter::State, player: &str) -> Vec<(String, String, i32)> {
    let Ok(s) = state_of(conn, session_id) else { return Vec::new() };
    if !s.on {
        return Vec::new();
    }
    let mut out = Vec::new();
    for a in &fight.fighters {
        for t in &fight.fighters {
            let (ai, ti) = (a.entrant.id.as_str(), t.entrant.id.as_str());
            if ai == ti {
                continue;
            }
            if let (Some(ab), Some(tb)) = (body_of(&s, ai, player), body_of(&s, ti, player)) {
                let (e, _) = edge(&s, ab, tb);
                // A hurt sword arm fights worse (D-291); the better arm decides.
                let e = e + s.body(ab).map_or(0, super::wounds::arm_penalty);
                if e != 0 {
                    out.push((ai.to_string(), ti.to_string(), e));
                }
            }
        }
    }
    out
}

const TAKEDOWNS: [&str; 9] = ["trip", "sweep", "throw", "takedown", "take down", "tackle", "knock down", "knock them down", "wrestle"];
const PUSHES: [&str; 3] = ["shove", "push", "drive back"];
const HOLDS: [&str; 6] = ["grapple", "grab", "seize", "grip", "clinch", "headlock"];
const BREAKS: [&str; 9] = ["break free", "break the hold", "break his hold", "break her hold", "break loose", "wriggle free", "slip free", "pull free", "twist free"];
const TAKES: [&str; 8] = ["take", "snatch", "steal", "wrest", "keep", "for myself", "grab the", "seize the"];
// Not a bare "knee": a knee to the gut is thrown standing.
const KNEELS: [&str; 10] = ["knee drop", "drop to a knee", "drop to one knee", "kneel", "knee on", "knee onto", "with my knee", "with your knee", "with his knee", "with her knee"];
const DIVES: [&str; 3] = ["dive", "slide", "roll under"];
/// A success this far over the difficulty is a strong one (D-216).
const STRONG: i32 = 3;

fn any(w: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| w.contains(k))
}

/// Pinning someone as the move ("pin him", "pins"), not a word about where
/// they are ("pinned against the rail").
fn pins(w: &str) -> bool {
    w.split(|c: char| !c.is_alphanumeric()).any(|x| matches!(x, "pin" | "pins" | "pinning"))
}

/// Getting a weapon out of someone's hand.
fn disarms(w: &str) -> bool {
    any(w, &["disarm", "wrest", "wrench", "knock the", "strip the"]) || (w.contains("out of") && any(w, &["hand", "grip", "grasp"]))
}

/// Where a hold lands on the target, from the move's words.
fn hold_region(w: &str, pin: bool, knee: bool) -> &'static str {
    match () {
        _ if any(w, &["neck", "throat", "headlock"]) => "neck",
        _ if w.contains("wrist") => "wrist_r",
        _ if w.contains("collar") || w.contains("shirt") => "chest",
        _ if any(w, &["waist", "bear hug", "around him", "around her"]) => "waist",
        _ if pin && knee => "back",
        _ if pin => "shoulder_r",
        _ => "upper_arm_r",
    }
}

/// After a settled fight line, the bodies follow (D-215, option A):
/// - a fighter who went down falls prone and lets go of what they held;
/// - a melee blow or a hands-on move, hit or miss, closed to arm's reach
///   first; being in the fight doesn't (D-217: closeness is one measure);
/// - a successful takedown floors the target; a shove puts a step between them;
/// - a successful grab, grapple or pin is a hold the body record enforces
///   until someone breaks free (D-218), and breaking free lets go of them;
/// - a successful disarm takes the weapon out of the target's hand: into the
///   disarmer's on a strong success when they meant to take it, knocked well
///   away on a strong success otherwise, else at the target's feet (D-216);
/// - a knee drop or a dive puts the mover on the ground, whatever the roll.
///
/// Written as `engine` rows tied to the combat line, so rewinding the fight folds them back.
/// The rows that carry an outcome say it ("fight: taken down", "fight: Kit pins the
/// thug"), whatever words the move was read as, so a scenario can find them.
pub fn after(conn: &Connection, session_id: &str, line_id: &str, before: &encounter::State, ev: &encounter::Event, player: &str) -> Result<Vec<String>, String> {
    super::wounds::after(conn, session_id, line_id, before, ev, player)?;
    let s = state_of(conn, session_id)?;
    if !s.on {
        return Ok(Vec::new());
    }
    let after = encounter::state_of(&crate::chat::messages(conn, session_id)?);
    let mut done = Vec::new();
    let put = |why: &str, e: &Event| write(conn, session_id, "engine", Some(line_id), why, e);
    let down = |id: &str, why: &str, done: &mut Vec<String>| -> Result<(), String> {
        let s = state_of(conn, session_id)?;
        if let Some(b) = body_of(&s, id, player) {
            if !on_the_ground(&s, b) {
                put(why, &Event::Posture { id: b.to_string(), slug: "prone".into(), lifted: vec![], custom: None })?;
                // Whoever goes down lets go of what they had hold of.
                if s.from(b).any(|c| !c.to.starts_with("anchor:")) {
                    for c in s.from(b).filter(|c| !c.to.starts_with("anchor:")).map(|c| c.to.clone()).collect::<std::collections::BTreeSet<_>>() {
                        put(why, &Event::Release { id: b.to_string(), limb: None, to: Some(c) })?;
                    }
                }
                done.push(format!("{} goes down", s.name(b)));
            }
        }
        Ok(())
    };
    // Close to arm's reach (never farther apart than they are).
    let close = |a: &str, b: &str, why: &str, done: &mut Vec<String>| -> Result<(), String> {
        let s = state_of(conn, session_id)?;
        if s.range(a, b) > Range::Adjacent {
            put(why, &Event::Range { a: a.to_string(), b: b.to_string(), range: Range::Adjacent })?;
            done.push(format!("{} closes on {}", s.name(a), s.name(b)));
        }
        Ok(())
    };
    match ev {
        encounter::Event::Act { actor, action, target, .. } => {
            let melee = before.fighter(actor).and_then(|f| f.entrant.sheet.action(action)).is_some_and(|a| a.reach == encounter::Zone::Engaged);
            if let (true, Some(a), Some(b)) = (melee, body_of(&s, actor, player), body_of(&s, target, player)) {
                close(a, b, &format!("fight: {action}"), &mut done)?;
            }
            if after.fighter(target).is_some_and(|f| f.down) && before.fighter(target).is_some_and(|f| !f.down) {
                down(target, "fight: goes down", &mut done)?;
            }
        }
        encounter::Event::Attempt { actor, what, dice, style, dc, result } => {
            let w = what.to_lowercase();
            let why = format!("fight: {what}");
            let worked = result == "success";
            let strong = worked && dice.iter().sum::<i32>() + style - dc >= STRONG;
            // The mover's own body, whatever the roll: a knee drop kneels, a dive lands.
            if let Some(a) = body_of(&s, actor, player) {
                let slug = if any(&w, &DIVES) { Some("prone") } else if any(&w, &KNEELS) { Some("kneeling") } else { None };
                if let Some(slug) = slug.filter(|_| !on_the_ground(&s, a)) {
                    put(&why, &Event::Posture { id: a.to_string(), slug: slug.into(), lifted: vec![], custom: None })?;
                    done.push(format!("{} is {}", s.name(a), if slug == "prone" { "on the ground" } else { "down on a knee" }));
                }
            }
            // Breaking free: everyone holding the mover lets go.
            if worked && any(&w, &BREAKS) {
                let s = state_of(conn, session_id)?;
                if let Some(a) = body_of(&s, actor, player) {
                    let holders: std::collections::BTreeSet<String> = s.onto(a).filter(|c| c.from != a).map(|c| c.from.clone()).collect();
                    for h in &holders {
                        put(&why, &Event::Release { id: h.clone(), limb: None, to: Some(a.to_string()) })?;
                        done.push(format!("{} breaks free of {}", s.name(a), s.name(h)));
                    }
                }
                return Ok(done);
            }
            let target = before
                .intent(actor)
                .map(|i| i.target.clone())
                .filter(|t| !t.is_empty())
                .or_else(|| before.fighters.iter().filter(|f| f.entrant.id != *actor && !f.down).find(|f| named_in(&w, &f.entrant.name)).map(|f| f.entrant.id.clone()))
                .or_else(|| facing(before, actor));
            let Some(t) = target else { return Ok(done) };
            let (Some(a), Some(b)) = (body_of(&s, actor, player), body_of(&s, &t, player)) else {
                if worked && any(&w, &TAKEDOWNS) {
                    down(&t, "fight: taken down", &mut done)?;
                }
                return Ok(done);
            };
            let (a, b) = (a.to_string(), b.to_string());
            let hold = (any(&w, &HOLDS) || pins(&w)) && !(disarms(&w) && !pins(&w) && !any(&w, &["grapple", "clinch", "headlock"]) && any(&w, &["grab the", "seize the"]));
            let hands_on = any(&w, &TAKEDOWNS) || any(&w, &PUSHES) || hold || disarms(&w);
            if hands_on {
                close(&a, &b, &why, &mut done)?;
            }
            if !worked {
                return Ok(done);
            }
            if disarms(&w) {
                let s = state_of(conn, session_id)?;
                let tb = s.body(&b).expect("body_of found it");
                let weapon = |h: &&Held| pack::base().item(&h.item).is_some_and(|i| i.is_weapon());
                let lost = tb.held.iter().filter(weapon).find(|h| named_in(&w, &h.label)).or_else(|| tb.held.iter().find(weapon)).or_else(|| tb.held.iter().find(|h| named_in(&w, &h.label))).cloned();
                if let Some(h) = lost {
                    put(&why, &Event::Unhold { id: b.clone(), item: h.item.clone() })?;
                    let free = s.body(&a).map(|ab| super::rules::hands_free(&s, ab, pack::base())).unwrap_or_default();
                    let (who, tn) = (s.name(&a).to_string(), s.name(&b).to_string());
                    match (strong, any(&w, &TAKES), free.first()) {
                        (true, true, Some(hand)) => {
                            let said = format!("{who} takes the {} from {tn}", h.label);
                            put(&format!("fight: {said}"), &Event::Hold { id: a.clone(), held: Held { item: h.item.clone(), label: h.label.clone(), hands: vec![hand.clone()] } })?;
                            done.push(said);
                        }
                        (true, false, _) => {
                            let what = format!("the {} is knocked well away from {tn}", h.label);
                            put(&format!("fight: {what}"), &Event::Did { id: b.clone(), what, touch: None })?;
                            done.push(format!("{tn}'s {} is knocked well away", h.label));
                        }
                        _ => {
                            let what = format!("the {} falls at {tn}'s feet", h.label);
                            put(&format!("fight: {what}"), &Event::Did { id: b.clone(), what, touch: None })?;
                            done.push(format!("{tn}'s {} falls at their feet", h.label));
                        }
                    }
                }
            }
            if hold {
                let s = state_of(conn, session_id)?;
                let pin = pins(&w);
                let knee = w.contains("knee");
                let limb = if knee {
                    Some("knee_r".to_string())
                } else {
                    s.body(&a).and_then(|ab| super::rules::hands_free(&s, ab, pack::base()).into_iter().next())
                };
                match limb {
                    Some(limb) => {
                        if pin && !on_the_ground(&s, &b) {
                            put(&why, &Event::Posture { id: b.clone(), slug: "prone".into(), lifted: vec![], custom: None })?;
                        }
                        let kind = if knee { Kind::FootOn } else { Kind::Holds };
                        let region = hold_region(&w, pin, knee);
                        let said = format!("{} {} {}", s.name(&a), if pin { "pins" } else { "has hold of" }, s.name(&b));
                        put(&format!("fight: {said}"), &Event::Touch { contact: Contact { from: a.clone(), limb, kind, to: b.clone(), region: Some(region.into()), pin, with: None, gated: None, spot: None } })?;
                        done.push(said);
                    }
                    None => done.push(format!("{} has no hand free to hold {}", s.name(&a), s.name(&b))),
                }
            }
            if any(&w, &TAKEDOWNS) && !(hold && pins(&w)) {
                down(&t, "fight: taken down", &mut done)?;
            } else if any(&w, &PUSHES) {
                let s = state_of(conn, session_id)?;
                // Shoved from arm's reach, or out of a hold: a step apart.
                let r = s.range(&a, &b).max(Range::Adjacent).farther();
                for c in s.from(&a).filter(|c| c.to == b).map(|c| c.limb.clone()).collect::<Vec<_>>() {
                    put(&why, &Event::Release { id: a.clone(), limb: Some(c), to: Some(b.clone()) })?;
                }
                let said = format!("{} is driven back", s.name(&b));
                put(&format!("fight: {said}"), &Event::Range { a: a.clone(), b: b.clone(), range: r })?;
                done.push(said);
            }
        }
        _ => {}
    }
    // Whatever is thrown leaves the hand, whether or not the throw works.
    if let encounter::Event::Attempt { actor, what, .. } = ev {
        let w = what.to_lowercase();
        if ["throw", "hurl", "toss", "fling", "splash"].iter().any(|k| w.contains(k)) {
            let s = state_of(conn, session_id)?;
            if let Some(b) = body_of(&s, actor, player).and_then(|id| s.body(id)) {
                if let Some(h) = b.held.iter().find(|h| named_in(&w, &h.label) || named_in(&w, &h.item.replace('_', " "))) {
                    write(conn, session_id, "engine", Some(line_id), &format!("fight: {what}"), &Event::Unhold { id: b.id.clone(), item: h.item.clone() })?;
                    done.push(format!("{} throws the {}", b.name, h.label));
                }
            }
        }
    }
    Ok(done)
}

/// The weapon a fight move is named for ("Knife", "Rusty sword"), if a pack has it.
pub(super) fn weapon_of(action: &str) -> Option<&'static pack::Item> {
    let words = action.to_lowercase();
    pack::base()
        .item_named(&words)
        .or_else(|| words.split(|c: char| !c.is_alphanumeric()).filter(|x| x.len() >= 3).find_map(|x| pack::base().item_named(x)))
        .filter(|i| i.is_weapon())
}

/// Weapon moves a fighter can't use now (`fight.gear`): the record shows
/// the body held that weapon, and it isn't in hand any more (knocked away,
/// thrown, dropped or sheathed). A weapon the record never saw bars nothing,
/// so a card whose gear was never put on its body fights as its sheet says.
pub fn barred(conn: &Connection, session_id: &str, fight: &encounter::State, player: &str) -> Vec<(String, String, String)> {
    let (Ok(s), Ok(rows)) = (state_of(conn, session_id), super::rows(conn, session_id)) else { return Vec::new() };
    if !s.on {
        return Vec::new();
    }
    let mut out = Vec::new();
    for f in &fight.fighters {
        let Some(b) = body_of(&s, &f.entrant.id, player).and_then(|id| s.body(id)) else { continue };
        for a in f.entrant.sheet.actions.iter().filter(|a| a.amount >= 0) {
            let Some(w) = weapon_of(&a.name) else { continue };
            let had = rows.iter().any(|r| matches!(&r.event, Event::Hold { id, held } if *id == b.id && held.item == w.slug));
            if had && !b.held.iter().any(|h| h.item == w.slug) {
                out.push((f.entrant.id.clone(), a.name.clone(), format!("{} has no {} in hand", b.name, w.label)));
            }
        }
    }
    out
}

/// A monster's weapons from its fight sheet (D-219, first cut): each move
/// named for a weapon in the packs ("Knife", "Rusty sword") is that weapon
/// in hand, as far as the hands go.
#[cfg(test)]
pub fn gear(sheet: &encounter::CombatSheet) -> Vec<Held> {
    held_in(sheet.actions.iter().filter_map(|a| weapon_of(&a.name)).map(|i| (i.slug.clone(), i.label.clone(), i.hands_needed() == "2")).collect(), vec!["hand_r".into(), "hand_l".into()])
}

/// Things put in hand, in order, as far as the grips go: (slug, label, two-handed).
fn held_in(things: Vec<(String, String, bool)>, mut hands: Vec<String>) -> Vec<Held> {
    let mut out: Vec<Held> = Vec::new();
    for (item, label, two) in things {
        if out.iter().any(|h| h.item == item) {
            continue;
        }
        let need = if two { 2 } else { 1 };
        if hands.len() < need {
            break;
        }
        out.push(Held { item, label, hands: hands.drain(..need).collect() });
    }
    out
}

/// A newcomer's body from its kind's body facet (M4, D-190, D-219): the rig
/// it enters on, its parts (the rig's limbs and modules, then the facet's
/// own), and what it holds: the facet's `gear`, else the weapons its sheet names.
pub struct Built {
    pub rig: Option<String>,
    pub parts: Option<Vec<super::state::Part>>,
    pub held: Vec<Held>,
}

pub fn built(facet: Option<&serde_json::Value>, sheet: &encounter::CombatSheet) -> Built {
    use super::rig;
    let plan = facet.and_then(|f| f.get("rig")).map(rig::plan_of).unwrap_or_default();
    let on = rig::get(&plan.rig);
    let usual = on.map(rig::usual).unwrap_or_default();
    let mut parts = rig::parts_of(&plan).unwrap_or_else(|_| usual.clone());
    let rows: Vec<super::port::Row> = facet.and_then(|f| f.get("parts")).map(rig::list_of).unwrap_or_default().into_iter().map(|w| super::port::Row { part: w, count: None, attrs: Default::default(), text: None }).collect();
    parts.extend(super::port::from_rows(&rows, false, false));
    let mut b = super::state::Body::new("", "");
    b.rig = on.map(|r| r.id.clone()).unwrap_or_default();
    b.parts = parts.clone();
    let hands = rig::grips(&b);
    let named: Vec<String> = facet.and_then(|f| f.get("gear")).map(rig::list_of).unwrap_or_default();
    let held = if named.is_empty() {
        held_in(sheet.actions.iter().filter_map(|a| weapon_of(&a.name)).map(|i| (i.slug.clone(), i.label.clone(), i.hands_needed() == "2")).collect(), hands)
    } else {
        held_in(
            named
                .iter()
                .map(|n| match pack::base().item_named(n) {
                    Some(i) => (i.slug.clone(), i.label.clone(), i.hands_needed() == "2"),
                    None => (pack::slugify(n), n.clone(), false),
                })
                .collect(),
            hands,
        )
    };
    Built { rig: on.map(|r| r.id.clone()), parts: (parts != usual).then_some(parts), held }
}

/// The body mod on combat's extension points (`combat::Link`).
impl encounter::Link for super::Bodies {
    fn id(&self) -> &'static str {
        "body"
    }
    /// With bodies tracked, the summoned get bodies too, standing, with their weapons in hand, tied to the fight's start.
    fn started(&self, conn: &Connection, session_id: &str, line_id: &str, newcomers: &[(String, String)]) -> Result<(), String> {
        if super::on(conn, session_id) {
            let fight = encounter::state_of(&crate::chat::messages(conn, session_id)?);
            for (id, name) in newcomers {
                let Some(f) = fight.fighter(id) else {
                    write(conn, session_id, "engine", Some(line_id), "", &Event::Enter { id: id.clone(), name: name.clone(), rig: None })?;
                    continue;
                };
                let kind = f.entrant.kind_id.as_deref().and_then(|k| crate::kinds::resolved(conn, k).ok());
                let b = built(kind.as_ref().and_then(|k| k.facets.get("body")), &f.entrant.sheet);
                write(conn, session_id, "engine", Some(line_id), "", &Event::Enter { id: id.clone(), name: name.clone(), rig: b.rig })?;
                if let Some(parts) = b.parts {
                    write(conn, session_id, "engine", Some(line_id), "fight: body", &Event::Parts { id: id.clone(), parts, port: false })?;
                }
                for held in b.held {
                    write(conn, session_id, "engine", Some(line_id), "fight: armed", &Event::Hold { id: id.clone(), held })?;
                }
            }
        }
        Ok(())
    }
    fn edges(&self, conn: &Connection, session_id: &str, fight: &encounter::State, player: &str) -> Vec<(String, String, i32)> {
        edges(conn, session_id, fight, player)
    }
    /// A weapon move can't be used with the weapon out of hand.
    fn barred(&self, conn: &Connection, session_id: &str, fight: &encounter::State, player: &str) -> Vec<(String, String, String)> {
        barred(conn, session_id, fight, player)
    }
    /// Where a hurtful blow landed on the body (`wounds::locate`).
    fn locate(&self, conn: &Connection, session_id: &str, fight: &encounter::State, ev: &encounter::Event, n: usize, player: &str) -> Option<encounter::Hit> {
        super::wounds::locate(conn, session_id, fight, ev, n, player)
    }
    /// Open wounds bleed at a round's end (`wounds::bleeding`).
    fn bleeding(&self, conn: &Connection, session_id: &str, fight: &encounter::State, player: &str) -> Vec<(String, i32, String)> {
        super::wounds::bleeding(conn, session_id, fight, player)
    }
    /// What the fight settled moves bodies (see `after`).
    fn after(&self, conn: &Connection, session_id: &str, line_id: &str, before: &encounter::State, ev: &encounter::Event, player: &str) -> Result<Vec<String>, String> {
        after(conn, session_id, line_id, before, ev, player)
    }
}

/// Who an unnamed move is aimed at: the one opponent fighting this actor, or the
/// only opponent left standing. Two or more, and nobody is guessed.
fn facing(st: &encounter::State, actor: &str) -> Option<String> {
    let side = st.fighter(actor)?.entrant.side.clone();
    let foes: Vec<&encounter::Fighter> = st.fighters.iter().filter(|f| f.entrant.side != side && !f.down).collect();
    let on_me: Vec<&&encounter::Fighter> = foes.iter().filter(|f| st.intent(&f.entrant.id).is_some_and(|i| i.target == actor)).collect();
    match (on_me.as_slice(), foes.as_slice()) {
        ([one], _) => Some(one.entrant.id.clone()),
        (_, [one]) => Some(one.entrant.id.clone()),
        _ => None,
    }
}

/// "the thug" names the Red Sash Thug; "the glass" names the glass of water.
fn named_in(words: &str, name: &str) -> bool {
    let name = name.to_lowercase();
    words.contains(&name) || name.split_whitespace().filter(|w| w.len() >= 4 && !matches!(*w, "with" | "from" | "the")).any(|w| words.split(|c: char| !c.is_alphanumeric()).any(|x| x == w || x.trim_end_matches('s') == w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::rules;

    fn ent(id: &str, name: &str, side: encounter::Side, hp: i32) -> encounter::Entrant {
        encounter::Entrant {
            id: id.into(),
            name: name.into(),
            side,
            sheet: encounter::CombatSheet { hp, ac: 10, init: 0, actions: vec![] },
            zone: encounter::Zone::Engaged,
            initiative: 10,
            note: String::new(),
            kyma: false,
            kind_id: None,
            hp: None,
        }
    }

    #[test]
    fn the_fight_moves_bodies_and_bodies_give_the_fight_edge() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES ('s', 'T', 'Mara', 'x', 'x')", []).unwrap();
        crate::body::track(&conn, "s", true).unwrap();
        write(&conn, "s", "engine", None, "", &Event::Enter { id: "bram".into(), name: "Bram".into(), rig: None }).unwrap();
        let start = encounter::Event::Start { entrants: vec![ent("player", "Mara", encounter::Side::Party, 10), ent("bram", "Bram", encounter::Side::Opposition, 4)], dm: false };
        encounter::log(&conn, "s", None, start).unwrap();
        let before = encounter::state_of(&crate::chat::messages(&conn, "s").unwrap());
        assert!(edges(&conn, "s", &before, "player").is_empty(), "both standing: no edge");
        write(&conn, "s", "gm", None, "", &Event::Touch { contact: Contact { from: "bram".into(), limb: "hand_r".into(), kind: Kind::Holds, to: PC.into(), region: Some("wrist_l".into()), pin: false, with: None, gated: None, spot: None } }).unwrap();
        let trip = encounter::Event::Attempt { actor: "player".into(), what: "throw water in face, then sweep legs to trip".into(), dice: vec![6, 6], style: 0, dc: 8, result: "success".into() };
        let line = encounter::log(&conn, "s", Some("player"), trip.clone()).unwrap();
        let moved = after(&conn, "s", &line.id, &before, &trip, "player").unwrap();
        assert_eq!(moved, ["Bram goes down"], "nobody named: the only foe is the one swept");
        assert_eq!(state_of(&conn, "s").unwrap().from("bram").count(), 0, "going down lets go");
        let fight = encounter::state_of(&crate::chat::messages(&conn, "s").unwrap());
        let e = edges(&conn, "s", &fight, "player");
        assert!(e.contains(&("player".into(), "bram".into(), 2)) && e.contains(&("bram".into(), "player".into(), -2)), "{e:?}");
        // Rewinding the combat line folds the fall back.
        crate::chat::rewind_to(&conn, "s", &crate::chat::messages(&conn, "s").unwrap()[0].id).unwrap();
        assert!(!on_the_ground(&state_of(&conn, "s").unwrap(), "bram"));
    }

    /// A session with Mara (the player) and Bram tracked, Bram near, and a
    /// fight between them started; returns the state before any line settles.
    fn fight_with(conn: &Connection, bram: encounter::CombatSheet) -> encounter::State {
        crate::schemas::migrate(conn).unwrap();
        conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES ('s', 'T', 'Mara', 'x', 'x')", []).unwrap();
        crate::body::track(conn, "s", true).unwrap();
        let mut b = ent("bram", "Bram", encounter::Side::Opposition, 9);
        b.sheet = bram;
        let start = encounter::Event::Start { entrants: vec![ent("player", "Mara", encounter::Side::Party, 10), b], dm: false };
        let line = encounter::log(conn, "s", None, start).unwrap();
        encounter::Link::started(&super::super::Bodies, conn, "s", &line.id, &[("bram".into(), "Bram".into())]).unwrap();
        encounter::state_of(&crate::chat::messages(conn, "s").unwrap())
    }

    fn knife() -> encounter::CombatSheet {
        encounter::CombatSheet { hp: 9, ac: 11, init: 1, actions: vec![encounter::Action { name: "Knife".into(), bonus: 3, amount: 4, dice: String::new(), reach: encounter::Zone::Engaged, effect: None }] }
    }

    /// Settle `ev` as the player's line and run the link on it.
    fn settle(conn: &Connection, before: &encounter::State, ev: encounter::Event) -> Vec<String> {
        let line = encounter::log(conn, "s", Some("player"), ev.clone()).unwrap();
        after(conn, "s", &line.id, before, &ev, "player").unwrap()
    }

    fn try_(what: &str, dice: [i32; 2], style: i32) -> encounter::Event {
        let sum = dice[0] + dice[1] + style;
        encounter::Event::Attempt { actor: "player".into(), what: what.into(), dice: dice.to_vec(), style, dc: 8, result: if sum >= 8 { "success" } else { "fail" }.into() }
    }

    fn aim_at(conn: &Connection, line: &str) -> encounter::State {
        crate::rules::set(conn, crate::combat::RULES, "s", "combat.wounds", "fantasy").unwrap();
        let intent = encounter::Intent { actor: "player".into(), kind: "attack".into(), action: "Strike".into(), target: "bram".into(), line: line.into(), ..Default::default() };
        encounter::log(conn, "s", None, encounter::Event::Declare { round: 1, intents: vec![intent], chosen: true, ms: 0, calls: 0 }).unwrap();
        encounter::state_of(&crate::chat::messages(conn, "s").unwrap())
    }

    fn blow(delta: i32) -> encounter::Event {
        encounter::Event::Act { actor: "player".into(), action: "Strike".into(), target: "bram".into(), die: 15, style: 0, why: String::new(), result: "hit".into(), delta, effect: None, dmg: delta.abs().to_string(), edge: 0, at: None }
    }

    #[test]
    fn a_blow_leaves_a_wound_where_it_landed_and_a_crippled_arm_drops_the_weapon() {
        let conn = Connection::open_in_memory().unwrap();
        fight_with(&conn, knife());
        let before = aim_at(&conn, "a wide cut at his forearm");
        let held = state_of(&conn, "s").unwrap().body("bram").unwrap().held.iter().map(|h| h.item.clone()).collect::<Vec<_>>();
        assert_eq!(held, ["knife"]);
        // 6 of Bram's 9 HP into the forearm: past half, so the arm is crippled.
        let mut ev = blow(-6);
        if let encounter::Event::Act { action, .. } = &mut ev {
            *action = "Knife".into();
        }
        let hit = encounter::Link::locate(&super::super::Bodies, &conn, "s", &before, &ev, 0, "player").expect("aimed at the forearm");
        assert!(hit.label.contains("forearm"), "{hit:?}");
        assert!(hit.note.contains("crippled") && hit.note.contains("falls"), "{hit:?}");
        if let encounter::Event::Act { at, .. } = &mut ev {
            *at = Some(hit);
        }
        settle(&conn, &before, ev);
        let s = state_of(&conn, "s").unwrap();
        let b = s.body("bram").unwrap();
        assert_eq!(b.wounds.len(), 1);
        assert!(super::super::wounds::crippled(&b.wounds[0]), "{:?}", b.wounds);
        assert!(b.held.is_empty(), "the knife falls from the crippled hand");
        let hand = b.wounds[0].zone.replace("arm", "hand");
        let why = rules::limb_free(&s, b, pack::base(), &hand).unwrap_err();
        assert_eq!(why.reason, "limb-crippled", "{}", why.say);
        let block = crate::body::block(&state_of(&conn, "s").unwrap(), None, &[]);
        assert!(block.contains("Hurt: right arm (crippled)"), "the model reads it: {block}");
        // A knife cut that took a fifth of Bram's health stays open and bleeds one HP a round.
        let fight = encounter::state_of(&crate::chat::messages(&conn, "s").unwrap());
        let open = super::super::wounds::bleeding(&conn, "s", &fight, "player");
        assert_eq!(open.len(), 1, "{open:?}");
        assert_eq!((open[0].0.as_str(), open[0].1), ("bram", 1));
        // First aid binds it: no more bleeding, the wound stays.
        let aid = encounter::Event::Rest { ids: vec!["bram".into()], hp: Some(3), why: "first aid".into() };
        let line = encounter::log(&conn, "s", None, aid.clone()).unwrap();
        after(&conn, "s", &line.id, &before, &aid, "player").unwrap();
        assert!(super::super::wounds::bleeding(&conn, "s", &fight, "player").is_empty());
        assert_eq!(state_of(&conn, "s").unwrap().body("bram").unwrap().wounds.len(), 1);
        // A full rest mends; the bad wound leaves a scar; rewinding takes it all back.
        let line = encounter::log(&conn, "s", None, encounter::Event::Rest { ids: vec!["bram".into()], hp: None, why: "a night's sleep".into() }).unwrap();
        after(&conn, "s", &line.id, &before, &encounter::Event::Rest { ids: vec!["bram".into()], hp: None, why: String::new() }, "player").unwrap();
        let healed = state_of(&conn, "s").unwrap();
        assert!(healed.body("bram").unwrap().wounds.is_empty());
        assert_eq!(healed.body("bram").unwrap().scars.len(), 1, "a crippling wound scars");
        assert!(crate::body::block(&healed, None, &[]).contains("Scars:"));
        crate::chat::rewind_to(&conn, "s", &crate::chat::messages(&conn, "s").unwrap()[0].id).unwrap();
        let rewound = state_of(&conn, "s").unwrap();
        assert!(rewound.body("bram").unwrap().wounds.is_empty() && rewound.body("bram").unwrap().scars.is_empty());
    }

    #[test]
    fn armour_turns_a_cut_aside_more_than_a_mace_blow() {
        let conn = Connection::open_in_memory().unwrap();
        fight_with(&conn, knife());
        let mail = pack::base().item("mail_shirt").unwrap();
        let worn = super::super::state::Worn { item: "mail_shirt".into(), label: "mail shirt".into(), region: "chest".into(), weird: false, covers: mail.covers.clone(), layer: mail.layer, down: false };
        write(&conn, "s", "gm", None, "", &Event::Wear { id: "bram".into(), worn }).unwrap();
        let before = aim_at(&conn, "a hard blow at his chest");
        let hit = |action: &str| {
            let mut e = blow(-8);
            if let encounter::Event::Act { action: a, .. } = &mut e {
                *a = action.into();
            }
            encounter::Link::locate(&super::super::Bodies, &conn, "s", &before, &e, 0, "player").expect("aimed at the chest")
        };
        let (cut, blunt) = (hit("Longsword"), hit("Mace"));
        assert!(cut.soak > blunt.soak && blunt.soak >= 1, "mail stops a cut better: {cut:?} {blunt:?}");
        assert!(cut.note.contains("mail shirt"), "{cut:?}");
        assert!(cut.soak < 8, "a blow always does something");
    }

    #[test]
    fn an_unaimed_blow_is_placed_by_the_table_the_same_way_every_time() {
        let conn = Connection::open_in_memory().unwrap();
        fight_with(&conn, knife());
        let before = aim_at(&conn, "swings wildly");
        let one = encounter::Link::locate(&super::super::Bodies, &conn, "s", &before, &blow(-2), 4, "player").expect("the table places it");
        let two = encounter::Link::locate(&super::super::Bodies, &conn, "s", &before, &blow(-2), 4, "player").unwrap();
        assert_eq!(one, two, "the same die, the same place");
        let spread: std::collections::BTreeSet<String> = (0..60).filter_map(|n| encounter::Link::locate(&super::super::Bodies, &conn, "s", &before, &blow(-1), n, "player")).map(|h| h.id).collect();
        assert!(spread.len() >= 5, "the table varies: {spread:?}");
        // Wounds off (the default): nothing is placed by the fight loop, and a bare body keeps nothing.
        crate::rules::clear(&conn, crate::combat::RULES, "s", "combat.wounds").unwrap();
        assert_eq!(crate::combat::rule(&conn, "s", "combat.wounds"), "off");
    }

    #[test]
    fn a_monster_holds_the_weapon_its_sheet_names() {
        let conn = Connection::open_in_memory().unwrap();
        fight_with(&conn, knife());
        let s = state_of(&conn, "s").unwrap();
        assert_eq!(s.body("bram").unwrap().held.iter().map(|h| h.item.as_str()).collect::<Vec<_>>(), ["knife"]);
        let claws = encounter::CombatSheet { actions: vec![encounter::Action { name: "Claw".into(), bonus: 3, amount: 4, dice: String::new(), reach: encounter::Zone::Engaged, effect: None }], ..knife() };
        assert!(gear(&claws).is_empty(), "natural weapons are parts, not things held");
        let two = encounter::CombatSheet { actions: vec![encounter::Action { name: "Greatsword cleave".into(), ..claws.actions[0].clone() }, encounter::Action { name: "Dagger".into(), ..claws.actions[0].clone() }], ..knife() };
        assert_eq!(gear(&two).len(), 1, "a two-handed weapon fills both hands");
    }

    #[test]
    fn melee_closes_the_distance_and_being_in_the_fight_doesnt() {
        let conn = Connection::open_in_memory().unwrap();
        let before = fight_with(&conn, knife());
        assert_eq!(state_of(&conn, "s").unwrap().range(PC, "bram"), Range::Near, "engaged in the fight, still near (D-217)");
        let strike = encounter::Event::Act { actor: "bram".into(), action: "Knife".into(), target: "player".into(), die: 4, style: 0, why: String::new(), result: "miss".into(), delta: 0, effect: None, dmg: String::new(), edge: 0, at: None };
        let line = encounter::log(&conn, "s", Some("bram"), strike.clone()).unwrap();
        let moved = after(&conn, "s", &line.id, &before, &strike, "player").unwrap();
        assert_eq!(moved, ["Bram closes on Mara"], "a knife thrust, even a miss, came within reach");
        assert_eq!(state_of(&conn, "s").unwrap().range(PC, "bram"), Range::Adjacent);
    }

    #[test]
    fn a_won_grapple_is_a_hold_the_record_enforces_until_broken() {
        let conn = Connection::open_in_memory().unwrap();
        let before = fight_with(&conn, knife());
        assert!(settle(&conn, &before, try_("grapple Bram by the wrist", [2, 3], 0)).iter().all(|d| !d.contains("hold")), "a failed grapple holds nothing");
        assert_eq!(state_of(&conn, "s").unwrap().range(PC, "bram"), Range::Adjacent, "but Mara stepped in to try");
        let moved = settle(&conn, &before, try_("grapple Bram by the wrist", [5, 4], 0));
        assert!(moved.contains(&"Mara has hold of Bram".to_string()), "{moved:?}");
        let s = state_of(&conn, "s").unwrap();
        let c = s.onto("bram").next().expect("a hold");
        assert_eq!((c.kind, c.region.as_deref(), c.limb.starts_with("hand")), (Kind::Holds, Some("wrist_r"), true));
        let away = rules::judge(&s, &crate::engine::claims::parse_line("Bram: back_off(Mara)").unwrap(), None);
        assert_eq!(away.refusal.map(|r| r.reason), Some("held-by".to_string()), "the held fighter can't step away (D-218)");
        // Bram breaks free on his turn: Mara lets go.
        let brk = encounter::Event::Attempt { actor: "bram".into(), what: "break free".into(), dice: vec![6, 5], style: 0, dc: 8, result: "success".into() };
        let line = encounter::log(&conn, "s", Some("bram"), brk.clone()).unwrap();
        assert_eq!(after(&conn, "s", &line.id, &before, &brk, "player").unwrap(), ["Bram breaks free of Mara"]);
        assert_eq!(state_of(&conn, "s").unwrap().onto("bram").count(), 0);
    }

    #[test]
    fn a_knee_pin_floors_and_pins_and_kneels_the_pinner() {
        let conn = Connection::open_in_memory().unwrap();
        let before = fight_with(&conn, knife());
        settle(&conn, &before, try_("pin him with my knee", [5, 5], 0));
        let s = state_of(&conn, "s").unwrap();
        assert!(s.pinned_by("bram").is_some() && on_the_ground(&s, "bram"));
        assert_eq!(s.body(PC).unwrap().base(pack::base()), "kneeling");
        assert_eq!(edge(&s, PC, "bram").0, 2);
    }

    #[test]
    fn a_disarm_goes_where_the_intent_and_the_roll_send_it() {
        // Plain success: at the target's feet.
        let conn = Connection::open_in_memory().unwrap();
        let before = fight_with(&conn, knife());
        let moved = settle(&conn, &before, try_("twist the knife out of his hand", [4, 4], 0));
        assert!(moved.contains(&"Bram's knife falls at their feet".to_string()), "{moved:?}");
        assert!(state_of(&conn, "s").unwrap().body("bram").unwrap().held.is_empty());
        // Strong, meaning to take it: in the disarmer's hand.
        let conn = Connection::open_in_memory().unwrap();
        let before = fight_with(&conn, knife());
        let moved = settle(&conn, &before, try_("wrest the knife from him and take it", [6, 5], 1));
        assert!(moved.contains(&"Mara takes the knife from Bram".to_string()), "{moved:?}");
        assert_eq!(state_of(&conn, "s").unwrap().body(PC).unwrap().held[0].item, "knife");
        // Strong, a plain disarm: knocked well away (D-216's open case, working default).
        let conn = Connection::open_in_memory().unwrap();
        let before = fight_with(&conn, knife());
        let moved = settle(&conn, &before, try_("disarm him", [6, 5], 0));
        assert!(moved.contains(&"Bram's knife is knocked well away".to_string()), "{moved:?}");
        assert!(state_of(&conn, "s").unwrap().body(PC).unwrap().held.is_empty());
        // Failed: nothing moves but the step in.
        let conn = Connection::open_in_memory().unwrap();
        let before = fight_with(&conn, knife());
        assert_eq!(settle(&conn, &before, try_("disarm him", [1, 2], 0)), ["Mara closes on Bram"]);
    }

    #[test]
    fn pinned_against_the_rail_is_where_they_are_not_a_pin() {
        let conn = Connection::open_in_memory().unwrap();
        let before = fight_with(&conn, knife());
        let moved = settle(&conn, &before, try_("trip, a heel-hook sweep while the foe is pinned against the rail", [6, 3], 2));
        assert!(moved.contains(&"Bram goes down".to_string()), "{moved:?}");
        assert!(state_of(&conn, "s").unwrap().pinned_by("bram").is_none());
    }

    #[test]
    fn a_disarmed_fighter_cant_use_the_weapon_move() {
        let conn = Connection::open_in_memory().unwrap();
        let before = fight_with(&conn, knife());
        let fight = encounter::state_of(&crate::chat::messages(&conn, "s").unwrap());
        assert!(barred(&conn, "s", &fight, "player").is_empty(), "knife in hand");
        settle(&conn, &before, try_("twist the knife out of his hand", [4, 4], 0));
        let fight = encounter::state_of(&crate::chat::messages(&conn, "s").unwrap());
        assert_eq!(barred(&conn, "s", &fight, "player"), [("bram".to_string(), "Knife".to_string(), "Bram has no knife in hand".to_string())]);
    }

    #[test]
    fn a_weapon_the_record_never_saw_bars_nothing() {
        let conn = Connection::open_in_memory().unwrap();
        fight_with(&conn, knife());
        let mut fight = encounter::state_of(&crate::chat::messages(&conn, "s").unwrap());
        // Mara's sheet has a longsword move, but her body never held one: her card's gear was never ported.
        fight.fighters.iter_mut().find(|f| f.entrant.id == "player").unwrap().entrant.sheet = encounter::CombatSheet { actions: vec![encounter::Action { name: "Longsword".into(), ..knife().actions[0].clone() }], ..knife() };
        assert!(barred(&conn, "s", &fight, "player").is_empty());
    }

    #[test]
    fn a_shove_from_arms_reach_is_one_step_not_two() {
        let conn = Connection::open_in_memory().unwrap();
        let before = fight_with(&conn, knife());
        settle(&conn, &before, try_("shove him back against the rail", [5, 4], 0));
        assert_eq!(state_of(&conn, "s").unwrap().range(PC, "bram"), Range::Near, "stepped in to shove, then a step apart");
    }

    #[test]
    fn bodies_give_edge_both_ways() {
        let mut s = State::default();
        for e in [
            Event::Track { on: true },
            Event::Enter { id: "a".into(), name: "Ana".into(), rig: None },
            Event::Enter { id: "b".into(), name: "Bo".into(), rig: None },
            Event::Range { a: "a".into(), b: "b".into(), range: Range::Adjacent },
        ] {
            s.apply(&e, 0, "gm", "");
        }
        assert_eq!(edge(&s, "a", "b").0, 0);
        s.apply(&Event::Posture { id: "b".into(), slug: "supine".into(), lifted: vec![], custom: None }, 1, "gm", "");
        assert_eq!(edge(&s, "a", "b").0, 2, "{:?}", edge(&s, "a", "b").1);
        assert_eq!(edge(&s, "b", "a").0, -2, "fighting from the ground");
        s.apply(&Event::Touch { contact: Contact { from: "a".into(), limb: "knee_r".into(), kind: Kind::FootOn, to: "b".into(), region: Some("chest".into()), pin: true, with: None, gated: None, spot: None } }, 2, "gm", "");
        let (e, why) = edge(&s, "a", "b");
        assert_eq!(e, 2, "pinned counts once: {why:?}");
        assert_eq!(edge(&s, "b", "a").0, -2);
    }
}
