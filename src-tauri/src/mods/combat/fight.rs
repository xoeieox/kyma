//! A fight, run (D-062, D-138): start it, declare a round (the model
//! decides for everyone but the player), read the player's move, resolve
//! the round in initiative order, hand fighters over. No Tauri here: the
//! host's commands (`commands/encounter.rs`) wrap these, and hand in the
//! mods on combat's extension points (`links`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::link::{self, Link};
use super::{Action, CombatSheet, Entrant, Event, Side, State, Zone};
use crate::encounter;
use crate::chat;
use crate::library::LibraryState;
use crate::llm::anthropic::ApiMessage;
use crate::llm::config::Lane;
use crate::llm::LlmState;
use crate::play::lane_cfg;

pub const PLAYER: &str = "player";

#[derive(Debug, Serialize)]
pub struct Candidate {
    pub id: String,
    pub name: String,
    pub has_sheet: bool,
    /// kyma | desk, or None while they're on the plain default.
    pub source: Option<String>,
    pub sheet: CombatSheet,
}

#[derive(Debug, Serialize)]
pub struct EncounterView {
    pub state: State,
    /// Who the player is in the fight: their character's id, or "player".
    pub player_id: String,
    /// Everyone who could join the party side (the cast, and you).
    pub candidates: Vec<Candidate>,
    /// The settled lines of the fight so far, in words.
    pub said: Vec<String>,
    /// What the people here hold to (D-065); shown before a fight and enforced in it.
    pub limits: Vec<crate::consent::Holds>,
    /// It's the player's turn to choose (their own fighter, or, as DM, a monster's).
    pub acting: bool,
    /// "Initiative · Ada 16 · Mordecai 12 · you act first" while a fight runs.
    pub initiative: String,
    /// What the fight waits on: declare | choose | resolve, or None.
    pub phase: Option<String>,
    /// Whom the player declares for now.
    pub choosing: Option<String>,
    /// This round's intents, telegraphed (D-144).
    pub intents: Vec<IntentView>,
    /// The combat log of the latest fight (r1 §5).
    pub log: Vec<encounter::Row>,
    /// Why the round paused for the player to choose again (D-145).
    pub stale: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct IntentView {
    pub actor: String,
    pub name: String,
    pub side: Side,
    pub kind: String,
    pub line: String,
    pub reason: String,
    /// The player chose it.
    pub yours: bool,
    /// The engine picked it.
    pub pick: bool,
}

#[derive(Debug, Deserialize)]
pub struct MonsterIn {
    pub name: String,
    pub hp: i32,
    pub ac: i32,
    #[serde(default)]
    pub init: i32,
    pub actions: Vec<Action>,
    #[serde(default)]
    pub note: String,
    /// The kind it is one of, when it came from one.
    #[serde(default)]
    pub kind_id: Option<String>,
}

pub fn who_is_the_player(conn: &rusqlite::Connection, session_id: &str) -> Result<(String, String, CombatSheet), String> {
    let view = chat::get_session(conn, session_id)?;
    Ok(match view.pc {
        Some(pc) => (pc.id.clone(), view.user_name, encounter::sheet_of(conn, &pc.id)?),
        None => (PLAYER.into(), view.user_name, CombatSheet::default()),
    })
}

pub fn view_of(conn: &rusqlite::Connection, session_id: &str) -> Result<EncounterView, String> {
    let history = chat::messages(conn, session_id)?;
    let (pid, pname, psheet) = who_is_the_player(conn, session_id)?;
    let mut candidates = vec![Candidate { id: pid.clone(), name: pname, has_sheet: encounter::has_sheet(conn, &pid), source: encounter::overlay_source(conn, &pid), sheet: psheet }];
    for c in chat::cast_cards(conn, session_id)? {
        candidates.push(Candidate { has_sheet: encounter::has_sheet(conn, &c.id), source: encounter::overlay_source(conn, &c.id), sheet: encounter::sheet_of(conn, &c.id)?, id: c.id, name: c.name });
    }
    let state = encounter::state_of(&history);
    let phase = state.phase(&pid);
    let choosing = if phase == Some("choose") { state.undeclared(&pid, true).into_iter().next() } else { None };
    let initiative = if state.active { encounter::initiative_line(&state, &pid) } else { String::new() };
    let intents = state
        .pending
        .iter()
        .filter_map(|i| {
            let f = state.fighter(&i.actor)?;
            Some(IntentView { actor: i.actor.clone(), name: f.entrant.name.clone(), side: f.entrant.side, kind: i.kind.clone(), line: i.line.clone(), reason: i.reason.clone(), yours: state.player_acts_for(&i.actor, &pid), pick: i.pick })
        })
        .collect();
    Ok(EncounterView {
        phase: phase.map(str::to_string),
        acting: choosing.is_some(),
        choosing,
        intents,
        log: encounter::rows(&history),
        stale: state.stale.clone(),
        initiative,
        limits: crate::consent::of_session(conn, session_id)?,
        state,
        player_id: pid,
        candidates,
        said: history.iter().filter_map(encounter::of).map(|l| l.said).collect(),
    })
}

/// Begin a fight: the party is you and the cast, the opposition is whatever
/// you summon. Initiative is rolled here.
pub fn start(session_id: String, monsters: Vec<MonsterIn>, dm: Option<bool>, lib: &LibraryState, links: &[&dyn Link]) -> Result<EncounterView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let history = chat::messages(&conn, &session_id)?;
    if encounter::state_of(&history).active {
        return Err("A fight is already going.".into());
    }
    if monsters.is_empty() {
        return Err("Nothing to fight yet. Summon something first.".into());
    }
    let n = encounter::dice_used(&history);
    let mut who: Vec<(String, String, Side, CombatSheet, String, Option<String>)> = Vec::new();
    let dm = dm.unwrap_or(false);
    // A DM is behind the screen: they aren't a fighter, the cast is the party.
    if !dm {
        let (pid, pname, psheet) = who_is_the_player(&conn, &session_id)?;
        who.push((pid, pname, Side::Party, psheet, String::new(), None));
    }
    for c in chat::cast_cards(&conn, &session_id)? {
        who.push((c.id.clone(), c.name.clone(), Side::Party, encounter::sheet_of(&conn, &c.id)?, String::new(), None));
    }
    for m in monsters {
        let sheet = CombatSheet { hp: m.hp, ac: m.ac, init: m.init, actions: m.actions }.tidy();
        who.push((format!("mon:{}", uuid::Uuid::new_v4()), m.name.trim().to_string(), Side::Opposition, sheet, m.note, m.kind_id));
    }
    let mut entrants = who
        .into_iter()
        .enumerate()
        .map(|(i, (id, name, side, sheet, note, kind_id))| Entrant { initiative: encounter::initiative(&session_id, n, i, &sheet), id, name, side, sheet, zone: Zone::Near, note, kyma: false, kind_id, hp: None })
        .collect::<Vec<Entrant>>();
    // Whoever fought before starts from where they were left (D-142); monsters are new each time.
    if encounter::rule(&conn, &session_id, "combat.carry_over") == "on" {
        encounter::carry_over(&mut entrants, &encounter::state_of(&history));
    }
    let monsters: Vec<(String, String)> = entrants.iter().filter(|e| e.id.starts_with("mon:")).map(|e| (e.id.clone(), e.name.clone())).collect();
    let line = encounter::log(&conn, &session_id, None, Event::Start { entrants, dm })?;
    // The mods on the fight's extension points meet the newcomers (bodies, standing).
    link::started(links, &conn, &session_id, &line.id, &monsters)?;
    view_of(&conn, &session_id)
}

/// Between fights (D-142): rest, first aid, a potion or magic mends everyone
/// who was in the last fight, by `hp` or fully. A fight in progress can't rest.
pub fn rest(conn: &rusqlite::Connection, session_id: &str, hp: Option<i32>, why: &str, links: &[&dyn Link]) -> Result<EncounterView, String> {
    let history = chat::messages(conn, session_id)?;
    let state = encounter::state_of(&history);
    if state.active {
        return Err("There's a fight going. Finish it first.".into());
    }
    let ids: Vec<String> = state.fighters.iter().filter(|f| f.entrant.side == Side::Party && f.hp < f.entrant.sheet.hp).map(|f| f.entrant.id.clone()).collect();
    if !ids.is_empty() {
        let ev = Event::Rest { ids, hp, why: why.into() };
        let line = encounter::log(conn, session_id, None, ev.clone())?;
        // A full rest also mends wounds (bodies); first aid only the HP.
        link::after(links, conn, session_id, &line.id, &state, &ev, &who_is_the_player(conn, session_id).map(|p| p.0).unwrap_or_default());
    }
    view_of(conn, session_id)
}

pub fn json_in(text: &str) -> Option<Value> {
    let a = text.find('{')?;
    let b = text.rfind('}')?;
    serde_json::from_str(text.get(a..=b)?).ok()
}

fn json_list(text: &str) -> Vec<Value> {
    let (a, b) = (text.find('['), text.rfind(']'));
    match a.zip(b).and_then(|(a, b)| text.get(a..=b)).and_then(|t| serde_json::from_str::<Value>(t).ok()) {
        Some(Value::Array(v)) => v,
        _ => json_in(text).map(|v| vec![v]).unwrap_or_default(),
    }
}

/// The quick structured calls of a fight (declares, reading your move, a word
/// with Kyma) go on the Utility lane, and on Chat when no Utility is set.
pub fn quick_cfg(llm: &LlmState) -> Result<crate::llm::LlmConfig, String> {
    lane_cfg(llm, Lane::Utility).or_else(|_| lane_cfg(llm, Lane::Chat))
}

pub fn find_target(state: &State, name: &str) -> Option<String> {
    let n = name.trim().to_lowercase();
    state.fighters.iter().find(|f| f.entrant.id == name || f.entrant.name.to_lowercase() == n).map(|f| f.entrant.id.clone())
}

fn non_empty(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null")).map(str::to_string)
}

/// A difficulty word as WWN numbers: easy 6, typical 8, hard 10, very hard 12.
fn dc_of(v: &Value) -> i32 {
    match v.as_str().unwrap_or("").trim().to_lowercase().as_str() {
        "easy" => 6,
        "hard" => 10,
        "very hard" | "extreme" => 12,
        _ => v.as_i64().map_or(8, |n| n as i32),
    }
}

/// A fighter's moves as the model hears them, with the moves everyone has.
/// A move barred now (its weapon out of hand) is named as not usable, and
/// with every attack barred, bare hands stand in.
fn moves_of(state: &State, f: &encounter::Fighter) -> String {
    let id = &f.entrant.id;
    let mut own: Vec<String> = f.entrant.sheet.actions.iter().filter(|a| state.barred_why(id, &a.name).is_none()).map(|a| format!("{} ({})", a.name, if a.amount < 0 { "heals an ally" } else { "attack" })).collect();
    let barred: Vec<String> = f.entrant.sheet.actions.iter().filter_map(|a| state.barred_why(id, &a.name).map(|w| format!("{} ({w})", a.name))).collect();
    if !barred.is_empty() && !f.entrant.sheet.actions.iter().any(|a| a.amount >= 0 && state.barred_why(id, &a.name).is_none()) {
        own.push(format!("{} (attack)", encounter::UNARMED));
    }
    let not_now = if barred.is_empty() { String::new() } else { format!("; not now: {}", barred.join(", ")) };
    format!("{}{not_now}; and, like everyone, {} (no damage) or an Attempt (anything physical that isn't an attack)", own.join("; "), encounter::SOCIAL.join(", "))
}

/// How a fighter stands, in words (no numbers reach the model).
fn standing_of(f: &encounter::Fighter) -> String {
    let left = if f.down { "down" } else { encounter::severity(0, f.hp, f.entrant.sheet.hp).1 };
    let mut c: Vec<String> = f.conditions.iter().map(|c| c.split(':').next().unwrap_or(c).to_string()).collect();
    c.retain(|c| c != "yielded");
    if c.is_empty() {
        left.to_string()
    } else {
        format!("{left}, {}", c.join(", "))
    }
}

/// Make a model's declaration into an intent the engine can run, or `None`
/// when it named nothing this fighter can do.
fn intent_of(state: &State, actor: &str, v: &Value) -> Option<encounter::Intent> {
    let f = state.fighter(actor)?;
    let side = f.entrant.side;
    let target = non_empty(&v["target"]).and_then(|t| find_target(state, &t));
    let foe = |t: &Option<String>| t.clone().filter(|id| state.fighter(id).is_some_and(|x| !x.down && x.entrant.side != side));
    let ally = |t: &Option<String>| t.clone().filter(|id| state.fighter(id).is_some_and(|x| x.entrant.side == side));
    let first_foe = || state.order.iter().find(|id| state.fighter(id).is_some_and(|x| !x.down && x.entrant.side != side)).cloned();
    let mv = non_empty(&v["move"]).unwrap_or_default();
    let line = non_empty(&v["intent"]).unwrap_or_default();
    let reason = non_empty(&v["reason"]).unwrap_or_default();
    let base = encounter::Intent { actor: actor.into(), line, reason, ..Default::default() };
    let kind = v["kind"].as_str().unwrap_or("").trim().to_lowercase();
    let social = encounter::social_move(&mv);
    Some(match kind.as_str() {
        "hold" => encounter::Intent { kind: "hold".into(), action: "Hold".into(), ..base },
        // An attempt keeps who it's aimed at, so what it settles lands on the right body.
        "attempt" | "maneuver" => encounter::Intent { kind: "attempt".into(), action: if !mv.is_empty() { mv } else { non_empty(&v["why"]).or_else(|| non_empty(&v["intent"])).unwrap_or_else(|| "press the advantage".into()) }, target: target.clone().filter(|t| t != actor).unwrap_or_default(), dc: dc_of(&v["difficulty"]), ..base },
        "social" if social.is_some() => encounter::Intent { kind: "social".into(), action: social?.into(), target: foe(&target).or_else(first_foe)?, ..base },
        "heal" if f.entrant.sheet.actions.iter().any(|a| a.amount < 0) => {
            let a = f.entrant.sheet.action(&mv).filter(|a| a.amount < 0).or_else(|| f.entrant.sheet.actions.iter().find(|a| a.amount < 0))?;
            encounter::Intent { kind: "heal".into(), action: a.name.clone(), target: ally(&target).unwrap_or_else(|| actor.into()), ..base }
        }
        _ => {
            // A move whose weapon is out of hand isn't declared (D-223): another move, else bare hands.
            let usable = |a: &&encounter::Action| a.amount >= 0 && state.barred_why(actor, &a.name).is_none();
            let action = match f.entrant.sheet.action(&mv).filter(usable).or_else(|| f.entrant.sheet.actions.iter().find(usable)) {
                Some(a) => a.name.clone(),
                None if f.entrant.sheet.actions.iter().any(|a| a.amount >= 0) => encounter::UNARMED.to_string(),
                None => return None,
            };
            let target = foe(&target).or_else(first_foe)?;
            match state.barred_why(actor, &mv) {
                // The telegraph says what will happen, not the weapon that's gone.
                Some(no) => {
                    let tn = state.fighter(&target).map(|t| t.entrant.name.clone()).unwrap_or_default();
                    encounter::Intent { kind: "attack".into(), line: format!("goes for {tn} with {action}"), why: format!("{no}, so not {mv}"), action, target, ..base }
                }
                None => encounter::Intent { kind: "attack".into(), action, target, ..base },
            }
        }
    })
}

/// When the model gave nothing usable: the first attack on the first foe still standing.
fn engine_pick(state: &State, actor: &str) -> encounter::Intent {
    let v = serde_json::json!({ "kind": "attack" });
    let mut i = intent_of(state, actor, &v).unwrap_or(encounter::Intent { actor: actor.into(), kind: "hold".into(), action: "Hold".into(), ..Default::default() });
    let t = state.fighter(&i.target).map(|t| t.entrant.name.clone()).unwrap_or_default();
    i.line = if i.kind == "hold" { "holds back".into() } else { format!("goes for {t} with {}", i.action) };
    i.pick = true;
    i
}

/// What the declare call is told: the round so far, everyone's state, and
/// the fighters it decides for, with any orders the player gave them.
fn declare_ask(conn: &rusqlite::Connection, session_id: &str, state: &State, ids: &[String], orders: &[(String, String)]) -> Result<String, String> {
    let history = chat::messages(conn, session_id)?;
    let recent = history.iter().filter_map(encounter::of).filter(|l| encounter::told(&l.event)).map(|l| l.said).collect::<Vec<_>>();
    let recent = recent[recent.len().saturating_sub(6)..].join(" ");
    let words = history.iter().rev().find(|m| m.kind == "pc").map(|m| m.content.chars().take(400).collect::<String>()).unwrap_or_default();
    let cards = chat::cast_cards(conn, session_id)?;
    let who = |f: &encounter::Fighter| {
        let about = if !f.entrant.note.is_empty() {
            f.entrant.note.clone()
        } else {
            cards.iter().find(|c| c.id == f.entrant.id).map(|c| format!("{} {}", c.personality, c.description).chars().take(240).collect::<String>()).unwrap_or_default()
        };
        about.trim().to_string()
    };
    let side_word = |s: Side| if s == Side::Party { "with the party" } else { "against the party" };
    let everyone = state
        .order
        .iter()
        .filter_map(|id| state.fighter(id))
        .map(|f| format!("{} ({}, {})", f.entrant.name, side_word(f.entrant.side), standing_of(f)))
        .collect::<Vec<_>>()
        .join("; ");
    let mut decide = String::new();
    for id in ids {
        let Some(f) = state.fighter(id) else { continue };
        let provoked = state.provoker(id).map(|p| format!(" Provoked by {}: attacking anyone else is at a disadvantage.", state.fighter(p).map_or("someone", |x| x.entrant.name.as_str()))).unwrap_or_default();
        let order = orders.iter().find(|(to, _)| to == id).map(|(_, says)| format!(" The player's order to them: \"{says}\". Decide in character whether they follow, adapt or refuse it.")).unwrap_or_default();
        decide.push_str(&format!("- {} ({}): {} Moves: {}.{provoked}{order}\n", f.entrant.name, side_word(f.entrant.side), who(f), moves_of(state, f)));
    }
    let holds = crate::consent::of_session(conn, session_id)?;
    let limits = if crate::consent::any(&holds) { format!("\nStay inside these limits in what they choose and how (who: what):\n{}", crate::consent::for_judge(&holds)) } else { String::new() };
    let said = if words.is_empty() { String::new() } else { format!("\nThe player's latest words: {words}") };
    Ok(format!(
        "Round {} of a fight. Settled so far: {}\nEveryone, in turn order: {everyone}{said}\n\nDecide for these fighters only:\n{decide}{limits}\nEach decides for themselves, in character: who they are, how they stand, what just happened. A bark, a jeer or a feint is a social move, never an attack. Reply with one JSON array, one object per fighter: {{\"name\": \"<exact name>\", \"kind\": \"attack\" | \"heal\" | \"social\" | \"attempt\" | \"hold\", \"move\": \"<one of their moves, a social move, or for an attempt what they try>\", \"target\": \"<exact name>\" or null, \"intent\": \"<what they mean to do, as the others can see it coming, a few words: lunges to grab Scarlett>\", \"reason\": \"<in character, a few words>\"}}.",
        state.round,
        if recent.is_empty() { "nothing yet" } else { &recent }
    ))
}

const DECLARE_SYSTEM: &str = "You decide what fighters in a tabletop roleplay fight mean to do this round, each in character. The engine rolls; you never narrate or decide outcomes. Reply with the JSON array only.";

/// One model call for `ids`; the intents it gave that the engine can run.
async fn declare_call(llm: &LlmState, ask: String, state: &State, ids: &[String]) -> Vec<encounter::Intent> {
    let Ok(cfg) = quick_cfg(llm) else { return vec![] };
    let call = crate::llm::ask::ask_decision(&llm.client, &cfg, DECLARE_SYSTEM, vec![ApiMessage { role: "user".into(), content: ask }]);
    let Ok((reply, _)) = crate::llm::trace::stage("fight.declare", "decision", call).await else {
        return vec![];
    };
    json_list(&reply)
        .iter()
        .filter_map(|v| {
            let id = find_target(state, v["name"].as_str()?)?;
            ids.contains(&id).then(|| intent_of(state, &id, v)).flatten()
        })
        .collect()
}

/// Decide `ids` (D-139): one call for all of them, then one per side for any
/// it missed, then the engine's pick, and log the round's intents.
async fn declare(lib: &LibraryState, llm: &LlmState, session_id: &str, ids: Vec<String>, orders: &[(String, String)], links: &[&dyn Link]) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    let (state, ask) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let mut state = encounter::state_of(&chat::messages(&conn, session_id)?);
        // What the bodies say can't be used now is never declared (lb-weaponless, 10-26).
        let (pid, _, _) = who_is_the_player(&conn, session_id)?;
        state.barred = link::barred(links, &conn, session_id, &state, &pid);
        let ask = declare_ask(&conn, session_id, &state, &ids, orders)?;
        (state, ask)
    };
    let t0 = std::time::Instant::now();
    let mut got = declare_call(llm, ask, &state, &ids).await;
    let mut calls = 1;
    for side in [Side::Party, Side::Opposition] {
        let missing: Vec<String> = ids.iter().filter(|id| !got.iter().any(|i| &i.actor == *id) && state.fighter(id).is_some_and(|f| f.entrant.side == side)).cloned().collect();
        if missing.is_empty() || missing.len() == ids.len() && calls > 1 {
            continue;
        }
        let ask = {
            let conn = lib.db.lock().map_err(|e| e.to_string())?;
            declare_ask(&conn, session_id, &state, &missing, orders)?
        };
        calls += 1;
        got.extend(crate::llm::trace::retry("side_missing", declare_call(llm, ask, &state, &missing)).await);
    }
    for id in &ids {
        if !got.iter().any(|i| &i.actor == id) {
            got.push(engine_pick(&state, id));
        }
    }
    let ms = t0.elapsed().as_millis() as u64;
    log::info!("[fight] {session_id}: round {} declared for {} in {calls} call(s), {ms} ms", state.round, ids.len());
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    // Two windows on one fight can declare at once: only the first counts,
    // unless this is an order re-declaring allies on purpose.
    let now = encounter::state_of(&chat::messages(&conn, session_id)?);
    if now.round != state.round {
        return Ok(());
    }
    if orders.is_empty() {
        got.retain(|i| now.intent(&i.actor).is_none());
        if got.is_empty() {
            return Ok(());
        }
    }
    // In declare order, as the turn order runs.
    got.sort_by_key(|i| state.order.iter().position(|o| o == &i.actor));
    encounter::log(&conn, session_id, None, Event::Declare { round: state.round, intents: got, chosen: false, ms, calls })?;
    Ok(())
}

/// Everyone the player doesn't decide declares for this round (F1). The
/// intents show before the player chooses (D-144).
pub async fn declare_round(session_id: String, lib: &LibraryState, llm: &LlmState, links: &[&dyn Link]) -> Result<EncounterView, String> {
    let sid = session_id.clone();
    crate::llm::trace::turn(&sid, "fight.declare", async move {
        // A reply's put-off reading (Speed › reply reading) lands before the fight reads the bodies.
        crate::play::settle(&session_id).await;
        let ids = {
            let conn = lib.db.lock().map_err(|e| e.to_string())?;
            let (pid, _, _) = who_is_the_player(&conn, &session_id)?;
            encounter::state_of(&chat::messages(&conn, &session_id)?).undeclared(&pid, false)
        };
        declare(&lib, &llm, &session_id, ids, &[], links).await?;
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        view_of(&conn, &session_id)
    })
    .await
}

/// What a player's line in a fight comes to (r4 §2.2): its kind before its
/// move, on whom, how well it's described, and orders to allies.
struct ReadMove {
    kind: String,
    action: Option<String>,
    target: Option<String>,
    style: i32,
    why: String,
    dc: i32,
    crosses: Option<String>,
    orders: Vec<(String, String)>,
}

/// Read a player's own words as a move (D-066): attack, heal, social,
/// attempt, maneuver, talk or unclear first, then which move, on whom, and a
/// -3..+3 for how it's done. The engine rolls.
async fn read_move(llm: &LlmState, actor: &str, moves: &str, foes: &str, allies: &str, text: &str, chosen: Option<&str>, limits: &str) -> ReadMove {
    let none = ReadMove { kind: "unclear".into(), action: None, target: None, style: 0, why: String::new(), dc: 8, crosses: None, orders: vec![] };
    let system = "You referee a tabletop roleplay fight. The player writes what their fighter means to do this round, in their own words. First decide its kind: \"attack\" (hurting a foe with one of the listed attacks), \"heal\" (a listed heal on an ally), \"social\" (doing no damage to unsettle a foe: Distract, Taunt, Trick or Demand surrender; a bark, a jeer, a feint, an order to give up), \"attempt\" (anything physical that isn't an attack: jump, climb, push the cart over, grab the lantern), \"maneuver\" (grab, grapple, shove, trip, disarm, body slam), \"talk\" (only speech, or a word to an ally, with no move), or \"unclear\" (you can't tell). Never turn something that does no damage into an attack: a bark is never a Bite. For attack or heal, \"move\" is the ONE listed move it most resembles (exactly as listed); for social, one of Distract, Taunt, Trick, Demand surrender; for attempt or maneuver, a few words of what they try, and \"difficulty\": easy, typical or hard. \"target\": exactly as named, or null. Then score HOW it is done, from -3 (a clear disadvantage: bad guard, poor footing, an obviously foolish try) through 0 (plain) to +3 (clever, well-set, uses the surroundings or the foe's weakness). Reward technique and creativity; never punish length; flourish that doesn't help THIS move earns 0. If the player tells an ally what to do, list it in \"orders\" as {\"to\": \"<ally>\", \"says\": \"<the order>\"}. Also check the words against the table's limits (below, if any): name what they cross in \"crosses\", else null. Reply with one JSON object only: {\"kind\": \"...\", \"move\": \"...\" or null, \"target\": \"...\" or null, \"difficulty\": \"typical\", \"style\": <integer>, \"why\": \"<six words or fewer>\", \"orders\": [], \"crosses\": null}.";
    let limits_block = if limits.is_empty() { String::new() } else { format!("\nLimits at this table (who: what):\n{limits}") };
    let picked = chosen.map(|c| format!("\nThe player picked the move: {c}. Use it.")).unwrap_or_default();
    let ask = format!("Fighter: {actor}\nTheir moves: {moves}\nFoes: {foes}\nAllies: {allies}{picked}\nThe player writes: {text}{limits_block}");
    let Ok(cfg) = quick_cfg(llm) else { return none };
    let call = crate::llm::ask::ask_decision(&llm.client, &cfg, system, vec![ApiMessage { role: "user".into(), content: ask }]);
    let Ok((reply, _)) = crate::llm::trace::stage("fight.read_move", "decision", call).await else {
        return none;
    };
    match json_in(&reply) {
        Some(v) => ReadMove {
            kind: v["kind"].as_str().unwrap_or("unclear").trim().to_lowercase(),
            action: non_empty(&v["move"]),
            target: non_empty(&v["target"]),
            style: v["style"].as_i64().unwrap_or(0).clamp(-3, 3) as i32,
            why: v["why"].as_str().unwrap_or("").trim().to_string(),
            dc: dc_of(&v["difficulty"]),
            crosses: non_empty(&v["crosses"]),
            orders: v["orders"].as_array().map(|o| o.iter().filter_map(|x| Some((non_empty(&x["to"])?, non_empty(&x["says"])?))).collect()).unwrap_or_default(),
        },
        None => none,
    }
}

#[derive(Debug, Serialize)]
pub struct Said {
    pub view: EncounterView,
    /// False when the line was talk: nothing was declared, so send it as a line.
    pub acted: bool,
}

/// The player declares for the fighter they decide next (their character,
/// or as DM a monster), in their own words and optionally a picked move and
/// target. Nothing rolls until everyone has declared (D-138).
pub async fn say(
    session_id: String,
    text: String,
    action: Option<String>,
    target: Option<String>,
    lib: &LibraryState,
    llm: &LlmState,
    links: &[&dyn Link],
) -> Result<Said, String> {
    let sid = session_id.clone();
    crate::llm::trace::turn(&sid, "fight.say", async move {
        crate::play::settle(&session_id).await;
        let (state, actor, limits) = {
            let conn = lib.db.lock().map_err(|e| e.to_string())?;
            let mut state = encounter::state_of(&chat::messages(&conn, &session_id)?);
            if !state.active {
                return Err("There's no fight going.".into());
            }
            let (pid, _, _) = who_is_the_player(&conn, &session_id)?;
            state.barred = link::barred(links, &conn, &session_id, &state, &pid);
            let actor = state.undeclared(&pid, true).into_iter().next().ok_or("You've chosen for this round; the engine is resolving it.")?;
            let limits = crate::consent::for_judge(&crate::consent::of_session(&conn, &session_id)?);
            (state, actor, limits)
        };
        let me = state.fighter(&actor).ok_or("That fighter isn't here.")?;
        let side = me.entrant.side;
        let names = |same: bool| state.fighters.iter().filter(|f| !f.down && (f.entrant.side == side) == same).map(|f| f.entrant.name.clone()).collect::<Vec<_>>().join(", ");
        let text = text.trim().to_string();
        let chosen = action.as_deref().filter(|a| !a.is_empty());
        let read = if text.is_empty() {
            ReadMove { kind: chosen.map_or("unclear", |c| if encounter::social_move(c).is_some() { "social" } else { "attack" }).into(), action: None, target: None, style: 0, why: String::new(), dc: 8, crosses: None, orders: vec![] }
        } else {
            read_move(&llm, &me.entrant.name, &moves_of(&state, me), &names(false), &names(true), &text, chosen, &limits).await
        };
        if let Some(x) = read.crosses {
            return Err(format!("That crosses a limit at this table ({x}). Nothing was declared; describe it another way."));
        }
        // Orders reach the allies at once: they think again before anything rolls.
        let orders: Vec<(String, String)> = read.orders.iter().filter_map(|(to, says)| find_target(&state, to).filter(|id| state.fighter(id).is_some_and(|f| f.entrant.side == side && id != &actor && !f.down)).map(|id| (id, says.clone()))).collect();
        if !text.is_empty() && (chosen.is_some() || read.kind != "unclear") {
            let conn = lib.db.lock().map_err(|e| e.to_string())?;
            chat::append(&conn, &session_id, "pc", None, &text)?;
        }
        if !orders.is_empty() {
            declare(&lib, &llm, &session_id, orders.iter().map(|(id, _)| id.clone()).collect(), &orders, links).await?;
        }
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let kind = match (chosen, read.kind.as_str()) {
            (Some(c), _) if encounter::social_move(c).is_some() => "social",
            (Some(c), _) if me.entrant.sheet.action(c).is_some_and(|a| a.amount < 0) => "heal",
            (Some(_), _) => "attack",
            (None, "maneuver") => "attempt",
            (None, k) => k,
        };
        match kind {
            "talk" => return Ok(Said { view: view_of(&conn, &session_id)?, acted: false }),
            "attack" | "heal" | "social" | "attempt" => {}
            _ => return Err("Kyma couldn't tell what move that is. Say it another way, or pick a move below.".into()),
        }
        let mv = chosen.map(str::to_string).or(read.action.clone()).unwrap_or_default();
        let target_name = target.as_deref().and_then(|t| state.fighter(t)).map(|f| f.entrant.name.clone()).or(read.target.clone());
        // With no move named, the reader's own few words say what was tried (seed 2).
        let v = serde_json::json!({ "kind": kind, "move": mv, "target": target_name, "difficulty": read.dc, "why": read.why });
        let mut i = intent_of(&state, &actor, &v).ok_or("There's nobody to use that on.")?;
        // As DM you describe monsters' moves; only the player's character earns the how bonus (D-067).
        i.style = if state.dm { 0 } else { read.style };
        i.why = read.why.clone();
        if read.kind == "maneuver" {
            i.why = format!("{} (grapples and shoves get their own rules later; for now it's an attempt)", i.why).trim().to_string();
        }
        let tn = state.fighter(&i.target).map(|f| f.entrant.name.clone()).unwrap_or_default();
        i.line = match i.kind.as_str() {
            "attempt" => format!("try to {}", i.action),
            "social" => format!("{} {tn}", i.action.to_lowercase()),
            _ => format!("{} {tn}", i.action),
        };
        encounter::log(&conn, &session_id, Some(&actor), Event::Declare { round: state.round, intents: vec![i], chosen: true, ms: 0, calls: 0 })?;
        Ok(Said { view: view_of(&conn, &session_id)?, acted: true })
    })
    .await
}

/// If a side is down, write the closing line.
pub fn close_if_over(conn: &rusqlite::Connection, session_id: &str) -> Result<(), String> {
    let history = chat::messages(conn, session_id)?;
    let state = encounter::state_of(&history);
    if !state.active {
        let ended = history.iter().rev().find_map(encounter::of).is_some_and(|l| matches!(l.event, Event::End { .. }));
        if !ended && state.fighters.iter().any(|f| f.down) {
            let reason = match state.beaten_side() {
                Some(Side::Opposition) => "the opposition is down",
                Some(Side::Party) => "the party is down",
                None => "it's over",
            };
            encounter::log(conn, session_id, None, Event::End { reason: reason.into() })?;
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct Resolved {
    pub view: EncounterView,
    /// The round (or the fight) is over: one reply narrates it.
    pub voice: bool,
}

/// The engine resolves the round in initiative order, with no model calls
/// (D-138): each fighter does what they declared, checked against what
/// happened first. It stops at the round's end, at the fight's end, or when
/// the player's own action went stale (D-145).
pub fn resolve(session_id: String, lib: &LibraryState, links: &[&dyn Link]) -> Result<Resolved, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let (pid, _, _) = who_is_the_player(&conn, &session_id)?;
    let start = encounter::state_of(&chat::messages(&conn, &session_id)?);
    if start.phase(&pid) != Some("resolve") {
        return Err("Not everyone has chosen yet.".into());
    }
    let mut voice = false;
    for _ in 0..64 {
        let history = chat::messages(&conn, &session_id)?;
        let mut state = encounter::state_of(&history);
        if !state.active || state.round != start.round {
            voice = true;
            break;
        }
        state.edges = link::edges(links, &conn, &session_id, &state, &pid);
        state.barred = link::barred(links, &conn, &session_id, &state, &pid);
        let Some(ev) = encounter::settle(&state, &session_id, encounter::dice_used(&history), &pid)? else { break };
        let actor = match &ev {
            Event::Act { actor, .. } | Event::Social { actor, .. } | Event::Attempt { actor, .. } | Event::Hold { actor, .. } | Event::Stale { actor, .. } => Some(actor.clone()),
            _ => None,
        };
        let paused = matches!(ev, Event::Stale { .. });
        let mut ev = ev;
        if matches!(&ev, Event::Act { delta, .. } if *delta < 0) && encounter::rule(&conn, &session_id, "combat.wounds") != "off" {
            let hit = link::locate(links, &conn, &session_id, &state, &ev, encounter::dice_used(&history), &pid);
            if let Event::Act { at, delta, .. } = &mut ev {
                // Armour turns some of the blow aside before it counts.
                *delta += hit.as_ref().map_or(0, |h| h.soak);
                *at = hit;
            }
        }
        let line = encounter::log(&conn, &session_id, actor.as_deref(), ev.clone())?;
        // What the fight settled moves other mods' state (bodies: down is prone, a takedown floors).
        link::after(links, &conn, &session_id, &line.id, &state, &ev, &pid);
        // A round ended with this line: open wounds bleed (D-291), once each round.
        let now = encounter::state_of(&chat::messages(&conn, &session_id)?);
        if now.active && now.round > state.round && encounter::rule(&conn, &session_id, "combat.bleeding") == "on" {
            for (id, hp, label) in link::bleeding(links, &conn, &session_id, &now, &pid) {
                if now.fighter(&id).is_some_and(|f| !f.down) {
                    encounter::log(&conn, &session_id, None, Event::Bleed { target: id, hp, label })?;
                }
            }
        }
        close_if_over(&conn, &session_id)?;
        if paused {
            break;
        }
    }
    Ok(Resolved { view: view_of(&conn, &session_id)?, voice })
}

pub fn hand(conn: &rusqlite::Connection, session_id: &str, ids: &[String], kyma: bool) -> Result<(), String> {
    let state = encounter::state_of(&chat::messages(conn, session_id)?);
    if !state.dm {
        return Err("Only a DM hands fighters to Kyma.".into());
    }
    for id in ids {
        if state.fighter(id).is_some_and(|f| f.entrant.side == Side::Opposition && f.entrant.kyma != kyma) {
            encounter::log(conn, session_id, None, Event::Hand { id: id.clone(), kyma })?;
        }
    }
    Ok(())
}


/// An out-of-character line in a fight goes to Kyma, not the cast (r4 §2.2):
/// Kyma answers as the fight's referee and, for a DM, hands monsters over or
/// back when asked ("Kyma, run the two wolves").
pub async fn aside(session_id: String, text: String, lib: &LibraryState, llm: &LlmState) -> Result<EncounterView, String> {
    let sid = session_id.clone();
    crate::llm::trace::turn(&sid, "fight.aside", async move {
        let text = text.trim().to_string();
        let (state, ask) = {
            let conn = lib.db.lock().map_err(|e| e.to_string())?;
            chat::append(&conn, &session_id, "aside", None, &text)?;
            let state = encounter::state_of(&chat::messages(&conn, &session_id)?);
            let who = state
                .order
                .iter()
                .filter_map(|id| state.fighter(id))
                .map(|f| format!("{} ({}, {}{})", f.entrant.name, if f.entrant.side == Side::Party { "party" } else { "opposition" }, standing_of(f), if state.dm && f.entrant.side == Side::Opposition { if f.entrant.kyma { ", Kyma plays it" } else { ", the DM plays it" } } else { "" }))
                .collect::<Vec<_>>()
                .join("; ");
            let rows = encounter::rows(&chat::messages(&conn, &session_id)?);
            let lines: Vec<String> = rows.iter().filter(|r| r.kind != "declare").map(|r| format!("R{} {}", r.round, r.text)).collect();
            let recent = lines[lines.len().saturating_sub(24)..].join("\n");
            let (pid, pname, _) = who_is_the_player(&conn, &session_id)?;
            let plays = if state.dm { "the player is the DM and plays the opposition".to_string() } else { format!("the player plays {}", state.fighter(&pid).map_or(pname, |f| f.entrant.name.clone())) };
            (state.clone(), format!("Fight, round {}; {plays}. Fighters: {who}\nThe combat log so far:\n{recent}\n\nThe player says to you, out of character: {text}", state.round))
        };
        let system = "You are Kyma, the referee of a tabletop roleplay fight, talking with the player out of character, never as a character. How fights run here: each round everyone declares, the engine resolves in initiative order, and one reply narrates the round. Everyone has their sheet's moves plus Distract, Taunt, Trick and Demand surrender (no damage, an opposed d20) and Attempt (2d6 against a difficulty for anything physical). Grapples and other maneuvers get their own rules later. Answer plainly in one to three sentences, without judgement, and lay out options when asked how something hard could go. If the player (as DM) asks you to run some opposition fighters, list their exact names in \"kyma_plays\" and say in the first person that you'll decide their moves from now on (they declare on their own; the player doesn't declare for them); if they take some back, in \"player_plays\". Reply with one JSON object only: {\"answer\": \"...\", \"kyma_plays\": [], \"player_plays\": []}.";
        let cfg = quick_cfg(llm)?;
        let reply = crate::llm::trace::stage("fight.aside", "chat", crate::llm::ask::ask_model(&llm.client, &cfg, system, vec![ApiMessage { role: "user".into(), content: ask }])).await.map(|(t, _)| t).unwrap_or_default();
        let v = json_in(&reply);
        let names = |k: &str| v.as_ref().and_then(|v| v[k].as_array().cloned()).unwrap_or_default().iter().filter_map(|n| find_target(&state, n.as_str()?)).collect::<Vec<_>>();
        let answer = v.as_ref().and_then(|v| non_empty(&v["answer"])).unwrap_or_else(|| if reply.trim().is_empty() { "I couldn't answer just now. Ask again?".into() } else { reply.trim().to_string() });
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        if state.dm && state.active {
            hand(&conn, &session_id, &names("kyma_plays"), true)?;
            hand(&conn, &session_id, &names("player_plays"), false)?;
        }
        chat::append(&conn, &session_id, "guide", None, &answer)?;
        view_of(&conn, &session_id)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st() -> State {
        let f = |id: &str, side, actions: Vec<Action>| Entrant { id: id.into(), name: id.into(), side, sheet: CombatSheet { hp: 12, ac: 12, init: 0, actions }, zone: Zone::Near, initiative: 10, note: String::new(), kyma: false, kind_id: None, hp: None };
        let bite = Action { name: "Bite".into(), bonus: 3, amount: 4, dice: String::new(), reach: Zone::Engaged, effect: None };
        let mend = Action { name: "Mend".into(), bonus: 0, amount: -4, dice: String::new(), reach: Zone::Near, effect: None };
        encounter::fold(&[Event::Start { dm: true, entrants: vec![f("Scarlett", Side::Party, vec![bite.clone(), mend]), f("Wolf", Side::Opposition, vec![bite])] }])
    }

    #[test]
    fn a_bark_is_a_distract_and_never_a_bite() {
        let s = st();
        let i = intent_of(&s, "Wolf", &serde_json::json!({"kind": "social", "move": "bark", "target": "Scarlett", "intent": "barks to draw her eye"})).unwrap();
        assert_eq!((i.kind.as_str(), i.action.as_str(), i.target.as_str()), ("social", "Distract", "Scarlett"));
        // A move that isn't on the sheet falls back to one that is; a heal goes to an ally.
        let i = intent_of(&s, "Wolf", &serde_json::json!({"kind": "attack", "move": "Fireball", "target": "nobody"})).unwrap();
        assert_eq!((i.action.as_str(), i.target.as_str()), ("Bite", "Scarlett"));
        let i = intent_of(&s, "Scarlett", &serde_json::json!({"kind": "heal", "move": "Mend", "target": "Wolf"})).unwrap();
        assert_eq!((i.kind.as_str(), i.target.as_str()), ("heal", "Scarlett"), "never a heal on a foe");
        let i = intent_of(&s, "Scarlett", &serde_json::json!({"kind": "maneuver", "move": "grab him", "difficulty": "hard"})).unwrap();
        assert_eq!((i.kind.as_str(), i.dc), ("attempt", 10), "maneuvers are attempts until F5");
        let i = intent_of(&s, "Scarlett", &serde_json::json!({"kind": "maneuver", "move": null, "target": "Wolf", "why": "Pins shoulder, twists knife free"})).unwrap();
        assert_eq!((i.action.as_str(), i.target.as_str()), ("Pins shoulder, twists knife free", "Wolf"), "no move named: the reader's words, and the target kept");
        let p = engine_pick(&s, "Wolf");
        assert!(p.pick && p.kind == "attack" && p.line.contains("Scarlett"));
    }

    #[test]
    fn a_move_barred_by_the_bodies_is_never_declared() {
        let mut s = st();
        s.barred = vec![("Wolf".into(), "Bite".into(), "Wolf has no bite in hand".into())];
        // The model asked for the barred move: bare hands, and the telegraph says so.
        let i = intent_of(&s, "Wolf", &serde_json::json!({"kind": "attack", "move": "Bite", "target": "Scarlett", "intent": "lunges to bite her"})).unwrap();
        assert_eq!((i.action.as_str(), i.target.as_str()), (encounter::UNARMED, "Scarlett"));
        assert!(i.line.contains(encounter::UNARMED) && !i.line.contains("bite") && i.why.contains("so not Bite"), "{} / {}", i.line, i.why);
        assert_eq!(engine_pick(&s, "Wolf").action, encounter::UNARMED, "the engine's own pick too");
        let told = moves_of(&s, s.fighter("Wolf").unwrap());
        assert!(told.starts_with("Unarmed strike (attack); not now: Bite (Wolf has no bite in hand)"), "{told}");
        // Another usable move on the sheet comes first.
        let claw = Action { name: "Claw".into(), bonus: 2, amount: 3, dice: String::new(), reach: Zone::Engaged, effect: None };
        s.fighters.iter_mut().find(|f| f.entrant.id == "Wolf").unwrap().entrant.sheet.actions.push(claw);
        assert_eq!(intent_of(&s, "Wolf", &serde_json::json!({"kind": "attack", "move": "Bite"})).unwrap().action, "Claw");
        assert_eq!(intent_of(&s, "Scarlett", &serde_json::json!({"kind": "attack", "move": "Bite"})).unwrap().action, "Bite", "only the fighter whose move is barred");
    }

    #[test]
    fn the_declare_reply_is_read_as_an_array_or_a_lone_object() {
        assert_eq!(json_list("Sure:\n[{\"name\": \"Wolf\"}, {\"name\": \"Cub\"}]").len(), 2);
        assert_eq!(json_list("{\"name\": \"Wolf\"}").len(), 1);
        assert!(json_list("no").is_empty());
    }
}

