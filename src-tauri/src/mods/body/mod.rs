//! The body mod (D-171): bodies as engine state. Postures, contacts, what's
//! worn and held, facing and distance live here, folded from `body_event`
//! rows, and every change comes through the gate in `rules.rs`: a
//! character's reply, the player's line or the GM's panel proposes a claim,
//! the gate commits it or refuses it with a reason. The model reads the
//! result as the bodies block each turn and never decides physics.
//!
//! Each row is tied to the log line it came with, so Rewind and Retry fold
//! bodies back with the story. Rows are never updated or deleted.

pub use crate::engine::claims;
pub mod contest;
pub mod fight;
pub mod items;
pub mod pack;
pub mod port;
pub mod rig;
#[cfg(test)]
mod physics_tests;
#[cfg(test)]
mod rig_tests;
pub mod rules;
pub mod sense;
pub mod state;
pub mod wounds;
#[cfg(test)]
mod spots_tests;
#[cfg(test)]
mod tiers_tests;

use rusqlite::{params, Connection};

use crate::chat::{self, ChatMessage};
use crate::gate::{self, Reader};
pub use claims::Claim;
pub use rules::{Refusal, PC};
pub use state::{Event, Logged, State};

/// The verbs, as the model is taught them.
pub const VERBS: &str = "\
assume(posture) or assume(all_fours - hand_r): change posture (standing, sitting, kneeling, kneeling_one, crouching, prone, supine, all_fours, seiza, lunge, leaning, climbing...; anything else is described in words)
guard(high) / guard(face) / guard(middle) / guard(low) / guard(hidden) / guard(long_point) / guard(): take a fighting guard (high: blade over the shoulder; face: point at their face; middle: point at the chest; low: point down; hidden: blade back behind the body; long_point: arms straight out; guard() alone: on guard)
step(toward=Name) / step(away=Name): one step closer or farther
move(to=Name, range=adjacent|near|far): go to a distance from someone
face(Name) / turn_away(Name): turn toward someone, or put your back to them
grab(hand_r -> Name.wrist_l) / touch(hand_l -> Name.shoulder_r): take hold of, or lay a hand on, a body part
pin(foot_l -> Name.chest): pin someone who is down (or against something)
lean(back -> wall), stand_on(foot_l -> table), sit_on(chair) / sit_on(Name.thigh_l): rest against or on things in the room, or on someone
release(hand_r) / release(all) / let_go(Name): let go
tie(Name.wrist_l -> post) / tie(Name.wrists) / tie(Name.wrists -> Name.wrists) / leash(Name.collar -> Name.hand_l) / untie(Name.wrists): tie a part or a worn thing to a thing in the room, to another part, or to a hand on a lead (a rope or lead in hand is used); untie it
wear(cloak@back) / take_off(cloak): put on or take off; wear(coat, target=Name) / take_off(coat, from=Name): put on or take off someone else's (in reach); pull_down(trousers) / pull_up(trousers): pulled down or aside, still worn; draw(longsword) / draw(longsword, both) / sheathe(longsword) / drop(longsword) / give(dagger -> Name)
strike(longsword -> Name.chest) / kick(foot_r -> Name.knee_l) / punch(hand_r -> Name.face) / sweep(foot_r -> Name.ankle_l) / shove(hand_l -> Name.chest): attack, trip or push with a weapon or a limb (only whether it can reach; the fight decides if it lands)
climb(wall) / hang(ledge) / vault(table) / mantle(roof) / roll() / land(): get over, up and down things (each needs a free hand but roll and land)
parry() / block() / dodge(): defend (parry needs a weapon or shield in hand)
see(Name) / feel(Name) / jump()
sleep() / wake() / yield() / resist(): whether this body would resist being moved (only for the body itself)
age(25) / age(mid-20s): how old this body is, when the story says so for the first time";

pub const SCHEMA_V27: &str = "
CREATE TABLE IF NOT EXISTS body_event (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL,
    message_id TEXT,
    source TEXT NOT NULL,
    claim TEXT NOT NULL DEFAULT '',
    event TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS body_event_by_session ON body_event(session_id, n);
";

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// The rows in play: those with no line, and those whose line is still visible.
pub fn rows(conn: &Connection, session_id: &str) -> Result<Vec<Logged>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT e.n, e.source, e.message_id, e.claim, e.event, e.created_at FROM body_event e
             LEFT JOIN chat_message m ON m.id = e.message_id
             WHERE e.session_id = ?1 AND (e.message_id IS NULL OR (m.id IS NOT NULL AND m.hidden_at IS NULL))
             ORDER BY e.n",
        )
        .map_err(err)?;
    let out = stmt
        .query_map(params![session_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?))
        })
        .map_err(err)?
        .filter_map(|x| x.ok())
        .filter_map(|(n, source, message_id, claim, event, created_at)| {
            serde_json::from_str::<Event>(&event).ok().map(|event| Logged { n, source, message_id, claim, created_at, event })
        })
        .collect();
    Ok(out)
}

pub fn state_of(conn: &Connection, session_id: &str) -> Result<State, String> {
    let mut s = state::fold(&rows(conn, session_id)?);
    s.adult_ok = crate::engine::settings::adult_on(conn);
    Ok(s)
}

pub fn on(conn: &Connection, session_id: &str) -> bool {
    state_of(conn, session_id).is_ok_and(|s| s.on)
}

/// Write one settled event. Only the gate's callers write.
pub fn write(conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, claim: &str, e: &Event) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO body_event (session_id, message_id, source, claim, event, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![session_id, message_id, source, claim, serde_json::to_string(e).map_err(err)?, chrono::Utc::now().to_rfc3339()],
    )
    .map_err(err)?;
    Ok(conn.last_insert_rowid())
}

/// The newest visible line: what a GM edit is tied to, so rewinding past it undoes it.
pub fn last_line(conn: &Connection, session_id: &str) -> Option<String> {
    chat::messages(conn, session_id).ok()?.last().map(|m| m.id.clone())
}

/// A branch takes the body as it stood at its line: each copied line's
/// events, and the ones tied to no line that came before it.
pub fn branch_session(conn: &Connection, b: &crate::branch::BranchMap) -> Result<(), String> {
    use rusqlite::types::Value;
    crate::branch::copy_rows(
        conn,
        "body_event",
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

pub fn delete_session(conn: &Connection, session_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM body_event WHERE session_id = ?1", params![session_id]).map_err(err)?;
    Ok(())
}

/// The player's character's name in this session.
pub fn pc_name(conn: &Connection, session_id: &str) -> String {
    let v = chat::get_session(conn, session_id).ok();
    v.as_ref()
        .and_then(|v| v.pc.as_ref().map(|p| p.name.clone()))
        .or_else(|| v.map(|v| v.user_name).filter(|n| !n.trim().is_empty()))
        .unwrap_or_else(|| chat::DEFAULT_USER_NAME.into())
}

/// Turn tracking on or off. On, everyone in the scene gets a body.
pub fn track(conn: &Connection, session_id: &str, on: bool) -> Result<(), String> {
    let at = last_line(conn, session_id);
    write(conn, session_id, "gm", at.as_deref(), if on { "track(on)" } else { "track(off)" }, &Event::Track { on })?;
    if on {
        ensure(conn, session_id)?;
    }
    Ok(())
}

/// Give a body to everyone in the scene who lacks one (the player, the cast, an arrival).
pub fn ensure(conn: &Connection, session_id: &str) -> Result<(), String> {
    let s = state_of(conn, session_id)?;
    if !s.on {
        return Ok(());
    }
    let mut people: Vec<(String, String)> = vec![(PC.to_string(), pc_name(conn, session_id))];
    for c in chat::cast_cards(conn, session_id)? {
        if !crate::assistant::is_guide(conn, &c.id) {
            people.push((c.id.clone(), c.name.clone()));
        }
    }
    for (id, name) in people {
        if s.body(&id).is_none_or(|b| b.name != name) {
            write(conn, session_id, "engine", None, "", &Event::Enter { id: id.clone(), name, rig: None })?;
        }
        if s.body(&id).is_none_or(|b| !b.ported) {
            port_card(conn, session_id, &id)?;
        }
    }
    Ok(())
}

/// Port a character's card into their body once (ruling 5): what the card
/// says the body has, in the card's own words. The card is never changed.
/// Gated families are ported only where Kyma allows them and the body is
/// an adult; the age the card states counts (`port::age_of`).
pub fn port_card(conn: &Connection, session_id: &str, id: &str) -> Result<(), String> {
    // The player's body is "pc"; their card is the session's player character.
    let card_id = if id == PC { chat::get_session(conn, session_id).ok().and_then(|v| v.pc.map(|p| p.id)) } else { Some(id.to_string()) };
    let Some(card_id) = card_id else { return Ok(()) };
    let card_json: Option<String> = conn.query_row("SELECT card_json FROM character WHERE id = ?1", params![card_id], |r| r.get(0)).ok();
    // No card, nothing to port: the table's own edits stay.
    let Some(card_json) = card_json else { return Ok(()) };
    let card_json = Some(card_json);
    let s = state_of(conn, session_id)?;
    let Some(b) = s.body(id) else { return Ok(()) };
    let text = match chat::card(conn, &card_id).ok().flatten() {
        Some(c) => format!("{}\n{}", c.description, c.personality),
        None => String::new(),
    };
    let json = card_json.as_deref().unwrap_or("");
    // The age the table stated wins; else the card's.
    let card_age = crate::engine::fields::character_age(conn, &card_id).years;
    // A species may ask for more than 18, never less (D-297); the card records the kind it came from (D-222).
    let floor = crate::kinds::character_floor(conn, &card_id);
    if floor != b.adult_from {
        write(conn, session_id, "engine", None, "adult_from(species)", &Event::AdultFrom { id: id.to_string(), from: floor })?;
    }
    if card_age.is_some() && b.age.is_none() {
        write(conn, session_id, "engine", None, "age(card)", &Event::Age { id: id.to_string(), age: card_age, by: Some("card".into()) })?;
    }
    let adult = b.age.or(card_age).is_some_and(|y| y >= port::ADULT_AGE.max(floor));
    let details = crate::engine::fields::details_of(conn, &card_id);
    let found = port::from_card_and_details(json, &text, &details, adult, s.adult_ok);
    // The gated details that name no part, for the block (D-189); only for an adult, with gated content on.
    let gated: Vec<crate::engine::fields::Detail> = if adult && s.adult_ok { details.into_iter().filter(|d| d.gated && d.part.is_none()).collect() } else { Vec::new() };
    if gated != b.details {
        write(conn, session_id, "engine", None, "details(card)", &Event::Details { id: id.to_string(), details: gated })?;
    }
    // The card's consent limits land on the body beside its parts (T7): the
    // same port authority, the card being authoritative for both. Nothing in
    // play lifts one — the card is the sole change path.
    if found.denies != b.denies {
        write(conn, session_id, "engine", None, "denies(card)", &Event::Deny { id: id.to_string(), denies: found.denies.clone() })?;
    }
    // Nothing found and nothing there: no row (a card with no parts costs nothing).
    if !(found.parts.is_empty() && b.parts.is_empty()) {
        write(conn, session_id, "engine", None, "port(card)", &Event::Parts { id: id.to_string(), parts: found.parts, port: true })?;
    }
    seed_worn(conn, session_id, id, &text)
}

/// What the card says the character wears goes on them once, the first time
/// they are ported (WO13): they enter the scene dressed, not naked. A body
/// that has been dressed or undressed at the table is left as it is, so
/// porting again never puts back what was taken off.
fn seed_worn(conn: &Connection, session_id: &str, id: &str, text: &str) -> Result<(), String> {
    let s = state_of(conn, session_id)?;
    let Some(b) = s.body(id) else { return Ok(()) };
    let name = b.name.clone();
    let seeded: i64 = conn
        .query_row("SELECT COUNT(*) FROM body_event WHERE session_id = ?1 AND source = 'engine' AND claim LIKE ?2", params![session_id, format!("{name}: wear(%")], |r| r.get(0))
        .map_err(err)?;
    if seeded > 0 || !b.worn.is_empty() {
        return Ok(());
    }
    for slug in port::worn_in(text) {
        let claim = claims::parse_line(&format!("{name}: wear({slug})")).ok_or("a wear claim")?;
        commit(conn, session_id, "engine", None, Some(id), &[claim], false)?;
    }
    Ok(())
}

/// Port again (the body's age was stated, or Kyma's settings changed): the
/// card's parts replace what the port gave before; the table's edits go.
pub fn report(conn: &Connection, session_id: &str, id: &str) -> Result<(), String> {
    port_card(conn, session_id, id)
}

// ───────────────────────── the table's edits ─────────────────────────

/// What a scene has in play (ruling 1): the gated families declared in, and
/// the bodies kept out of them. Gated families need Kyma's settings on.
pub fn set_scene(conn: &Connection, session_id: &str, families: Vec<String>, out: Vec<String>) -> Result<(), String> {
    let p = pack::base();
    let gated = |f: &String| p.family(f).is_none_or(|x| x.tier.is_some());
    if families.iter().any(gated) && !crate::engine::settings::adult_on(conn) {
        return Err("Gated families are switched off in Kyma's settings.".into());
    }
    let mut families: Vec<String> = families.into_iter().filter(|f| gated(f)).collect();
    families.dedup();
    let at = last_line(conn, session_id);
    let claim = format!("scene({})", families.join(", "));
    write(conn, session_id, "gm", at.as_deref(), &claim, &Event::Scene { scene: state::Scene { families, out } })?;
    Ok(())
}

pub fn set_age(conn: &Connection, session_id: &str, id: &str, age: Option<u32>) -> Result<(), String> {
    let s = state_of(conn, session_id)?;
    let b = s.body(id).ok_or("Nobody by that id.")?;
    if age.is_some_and(|y| y > 100_000) {
        return Err("State the age in years.".into());
    }
    let at = last_line(conn, session_id);
    let said = age.map(|y| y.to_string()).unwrap_or_else(|| "unstated".into());
    write(conn, session_id, "gm", at.as_deref(), &format!("age({}, {said})", b.name), &Event::Age { id: id.to_string(), age, by: None })?;
    report(conn, session_id, id)
}

/// What the card says about a body's age (for the panel: why it isn't stated).
pub fn card_age(conn: &Connection, session_id: &str, id: &str) -> port::Age {
    let card_id = if id == PC { chat::get_session(conn, session_id).ok().and_then(|v| v.pc.map(|p| p.id)) } else { Some(id.to_string()) };
    let Some(card_id) = card_id else { return port::Age { years: None, note: Some("no card".into()) } };
    if conn.query_row("SELECT 1 FROM character WHERE id = ?1", params![card_id], |_| Ok(())).is_err() {
        return port::Age { years: None, note: Some("no card".into()) };
    }
    crate::engine::fields::character_age(conn, &card_id)
}

pub fn set_parts(conn: &Connection, session_id: &str, id: &str, rows: &[port::Row]) -> Result<(), String> {
    let s = state_of(conn, session_id)?;
    let b = s.body(id).ok_or("Nobody by that id.")?;
    let mut parts = port::from_rows(rows, b.adult, s.adult_ok);
    // Gated parts this edit can't see stay as they were.
    parts.extend(b.parts.iter().filter(|x| x.tier.is_some() && !s.adult_ok).cloned());
    port::companions(&mut parts, b.adult, s.adult_ok);
    let at = last_line(conn, session_id);
    write(conn, session_id, "gm", at.as_deref(), &format!("parts({})", b.name), &Event::Parts { id: id.to_string(), parts, port: false })?;
    Ok(())
}

/// Add parts to a body (one row: `part`, `count`), keeping what it has.
pub fn add_parts(conn: &Connection, session_id: &str, id: &str, row: &port::Row) -> Result<(), String> {
    let s = state_of(conn, session_id)?;
    let b = s.body(id).ok_or("Nobody by that id.")?;
    // A module onto a rig's mount point (`at`, else the first free one of its size).
    if rig::module(&pack::slugify(&row.part)).is_some() && rig::of(b).is_some_and(|r| !r.mounts.is_empty()) {
        let at = row.attrs.get("at").and_then(|v| v.as_str()).map(pack::slugify);
        let parts = rig::fit(b, at.as_deref(), &pack::slugify(&row.part))?;
        let line = last_line(conn, session_id);
        return write(conn, session_id, "gm", line.as_deref(), &format!("parts({}, +{})", b.name, row.part), &Event::Parts { id: id.to_string(), parts, port: false }).map(|_| ());
    }
    let new = port::from_rows(std::slice::from_ref(row), b.adult, s.adult_ok);
    if new.is_empty() {
        return Err(format!("No loaded pack has a part called \"{}\" that {} may have here.", row.part, b.name));
    }
    let mut parts: Vec<state::Part> = b.parts.iter().filter(|x| !new.iter().any(|n| n.id == x.id)).cloned().collect();
    parts.extend(new);
    port::companions(&mut parts, b.adult, s.adult_ok);
    let at = last_line(conn, session_id);
    write(conn, session_id, "gm", at.as_deref(), &format!("parts({}, +{})", b.name, row.part), &Event::Parts { id: id.to_string(), parts, port: false }).map(|_| ())
}

/// Take a part off a body: every instance of that definition; for extra limbs,
/// the limb from there down.
pub fn remove_parts(conn: &Connection, session_id: &str, id: &str, def: &str) -> Result<(), String> {
    let s = state_of(conn, session_id)?;
    let b = s.body(id).ok_or("Nobody by that id.")?;
    let rig = pack::base();
    let mut gone = vec![def.to_string()];
    let mut i = 0;
    while i < gone.len() {
        let at = gone[i].clone();
        gone.extend(rig.regions.iter().filter(|r| r.parent == at).map(|r| r.id.clone()));
        i += 1;
    }
    // A module goes by its mount point too (`arm_l`), taking its grip or move with it.
    let mut parts: Vec<state::Part> = b.parts.iter().filter(|x| !(x.def == def || (x.family == "rig" && gone.contains(&x.def)) || (x.family == rig::MODULE && x.id == def))).cloned().collect();
    port::companions(&mut parts, b.adult, s.adult_ok);
    let at = last_line(conn, session_id);
    write(conn, session_id, "gm", at.as_deref(), &format!("parts({}, -{def})", b.name), &Event::Parts { id: id.to_string(), parts, port: false }).map(|_| ())
}

pub fn set_attr(conn: &Connection, session_id: &str, id: &str, part: &str, key: &str, value: Option<String>) -> Result<(), String> {
    let s = state_of(conn, session_id)?;
    let b = s.body(id).ok_or("Nobody by that id.")?;
    let key = pack::slugify(key);
    let ladder = sense::ladder(&key);
    // A ladder's word may be set on any part, the rig's too; other attributes only on a body's own parts.
    let label = match b.part(part) {
        Some(x) => x.label.clone(),
        None if ladder.is_some() && (pack::base().has_region(part) || pack::default_part(part).is_some()) => rules::says(part),
        None => return Err("That body has no such part.".into()),
    };
    if let Some(f) = rules::gated_part(b, part) {
        rules::tier_check(&s, &f, &[b], &label).map_err(|r| r.say)?;
    }
    let value = value.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if let Some((f, a)) = ladder {
        if f.tier.is_some() {
            rules::tier_check(&s, &f.id, &[b], &a.label).map_err(|r| r.say)?;
        }
        let words = a.ladder().unwrap_or_default();
        if let Some(v) = value.as_ref().filter(|v| !words.contains(v)) {
            return Err(format!("\"{v}\" isn't on the {} ladder: {}", a.label, words.join(", ")));
        }
    }
    let at = last_line(conn, session_id);
    write(conn, session_id, "gm", at.as_deref(), &format!("attr({}.{part}.{key})", b.name), &Event::Attr { id: id.to_string(), part: part.to_string(), key, value })?;
    Ok(())
}


pub use crate::gate::Pass;

/// Run claims through the gate and write what passes. A refused claim is
/// recorded; `waiting` keeps it for the player or GM to allow or let go.
pub fn commit(conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, only: Option<&str>, claims: &[Claim], waiting: bool) -> Result<Pass, String> {
    let mut pass = Pass::default();
    // A reply that lists a dozen moves is narrating, not claiming: the first eight count,
    // and each one past them is refused in words, never dropped without a line (WO21).
    let (claims, over) = claims.split_at(claims.len().min(MAX_CLAIMS));
    // The player's words at the table's reach (outside a fight): moving
    // someone who could resist takes a contest, one per person per line.
    let contests = source == "pc" && only.is_none();
    let mut rolled: Vec<(String, bool)> = Vec::new();
    for (i, c) in claims.iter().enumerate() {
        // The same line again straight after itself is a model repeating, not a second act.
        if i > 0 && claims[i - 1].raw == c.raw {
            continue;
        }
        let s = state_of(conn, session_id)?;
        let v = rules::judge(&s, c, only);
        let v = if contests && v.refusal.is_none() { contested(conn, session_id, &s, c, v, &mut rolled)? } else { v };
        match v.refusal {
            None => {
                for e in v.events.iter().chain(&sense::stims(&s, &v.events)) {
                    write(conn, session_id, source, message_id, &c.raw, e)?;
                }
                pass.done.push(c.raw.clone());
            }
            Some(r) => {
                // A claim about nobody here, or not this reply's to make, or a part nobody has, is refused with its reason and not held: waiting won't change it.
                let hold = waiting && !matches!(r.reason.as_str(), "unknown-body" | "not-your-body" | "unknown-verb" | "bad-claim" | "contested" | "not-yours-to-say" | "no-such-region" | "not-tracked") && !rules::is_hard(&r.reason);
                let id = v.actor.clone().unwrap_or_else(|| c.actor.clone());
                write(conn, session_id, source, message_id, &c.raw, &Event::Refused { id, claim: c.raw.clone(), reason: r.reason.clone(), say: r.say.clone(), waiting: hold })?;
                pass.refused.push((c.raw.clone(), r));
            }
        }
    }
    for c in over {
        let r = Refusal { reason: "too-many-claims".into(), say: format!("Kyma takes {MAX_CLAIMS} moves from a line; this one wasn't taken (say it in the next line)") };
        write(conn, session_id, source, message_id, &c.raw, &Event::Refused { id: c.actor.clone(), claim: c.raw.clone(), reason: r.reason.clone(), say: r.say.clone(), waiting: false })?;
        pass.refused.push((c.raw.clone(), r));
    }
    if !pass.done.is_empty() {
        pass.landed = recheck(conn, session_id, message_id)?;
    }
    Ok(pass)
}

/// How many claims of one line the body mod takes.
const MAX_CLAIMS: usize = 8;

/// A claim from the player's words that moves someone who could resist:
/// rolled for (once per person per line), and refused if they win.
fn contested(conn: &Connection, session_id: &str, s: &State, c: &Claim, v: rules::Verdict, rolled: &mut Vec<(String, bool)>) -> Result<rules::Verdict, String> {
    let actor = v.actor.clone().unwrap_or_default();
    let no = |reason: &str, say: String| rules::Verdict { refusal: Some(Refusal { reason: reason.into(), say }), events: Vec::new(), ..v.clone() };
    match contest::call(s, &actor, &v.events) {
        contest::Call::Free => Ok(v),
        contest::Call::NotYours(id) => Ok(no("not-yours-to-say", format!("whether {} resists is for {0} (or the GM) to say", s.name(&id)))),
        contest::Call::Contest(t) => {
            let won = match rolled.iter().find(|r| r.0 == t) {
                Some(r) => r.1,
                None => {
                    let pc = pc_name(conn, session_id);
                    let what = v.events.iter().find_map(|e| words(s, e)).unwrap_or_else(|| c.raw.clone());
                    let (_, won) = crate::checks::contest(conn, &crate::dice::D20, session_id, None, &pc, &format!("bring about: {what}"), Some(&t), &s.name(&t))?;
                    rolled.push((t.clone(), won));
                    won
                }
            };
            Ok(if won { v } else { no("contested", format!("{} resisted and won the contest, so it didn't happen", s.name(&t))) })
        }
    }
}

/// The player's new line lets go of what their last lines left waiting: a
/// held step that never became possible is stale once they act again.
pub fn expire(conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>) -> Result<usize, String> {
    let mut n = 0;
    // A pending item stays until the person decides: a new line doesn't let it go.
    for w in state_of(conn, session_id)?.waiting.into_iter().filter(|w| w.source == source && w.reason != items::REASON) {
        write(conn, session_id, "engine", message_id, &w.claim, &Event::Settle { n: w.n, allowed: false })?;
        n += 1;
    }
    Ok(n)
}

/// What a body (or one of its parts) feels goes back to rest: the GM's reset.
pub fn ease(conn: &Connection, session_id: &str, id: &str, part: Option<&str>) -> Result<(), String> {
    let s = state_of(conn, session_id)?;
    let b = s.body(id).ok_or("Nobody by that id.")?;
    let at = last_line(conn, session_id);
    let what = part.map(|p| format!("{}.{p}", b.name)).unwrap_or_else(|| b.name.clone());
    write(conn, session_id, "gm", at.as_deref(), &format!("ease({what})"), &Event::Ease { id: id.to_string(), part: part.map(str::to_string) }).map(|_| ())
}

/// Try each waiting claim again after the state moved: a player's pin refused
/// because the target stood lands once the reply puts them down. What lands is
/// tied to the line that made it possible, so rewinding that line reopens it.
pub fn recheck(conn: &Connection, session_id: &str, message_id: Option<&str>) -> Result<Vec<String>, String> {
    let mut landed = Vec::new();
    for w in state_of(conn, session_id)?.waiting {
        let Some(c) = claims::parse_line(&w.claim) else { continue };
        let s = state_of(conn, session_id)?;
        let v = rules::judge(&s, &c, Some(&w.actor));
        if v.refusal.is_some() || v.events.is_empty() {
            continue;
        }
        write(conn, session_id, "engine", message_id, &w.claim, &Event::Settle { n: w.n, allowed: true })?;
        for e in v.events.iter().chain(&sense::stims(&s, &v.events)) {
            write(conn, session_id, &w.source, message_id, &c.raw, e)?;
        }
        landed.push(w.claim);
    }
    Ok(landed)
}

/// Apply a claim whatever the gate says, for a seat holding table authority
/// (`gate::force`: the GM's call, or a waiting refusal allowed). Returns the
/// refusal set aside, if the gate had refused it.
pub fn force(conn: &Connection, session_id: &str, message_id: Option<&str>, c: &Claim) -> Result<Option<Refusal>, String> {
    let s = state_of(conn, session_id)?;
    // The gate's own word on the claim, kept beside the forced one: the
    // override record says what the table set aside (as the trackers' force
    // returns the refusal its authority set aside).
    let was = rules::judge(&s, c, None).refusal;
    let v = rules::judge_forced(&s, c, None);
    if v.actor.is_none() {
        return Err(v.refusal.map(|r| r.say).unwrap_or_else(|| "Nobody by that name.".into()));
    }
    // The gated tiers' checks, the physics-capacity rungs and a character's
    // own card are not waved through, by anyone (Erah 2026-11-29): the force
    // lever sets aside the social refusals and returns the rest, so what it
    // can waive is the refusal set MINUS the HARD set.
    if let Some(r) = v.refusal.as_ref().filter(|r| rules::is_hard(&r.reason)) {
        let why = if rules::is_physics(&r.reason) {
            "it doesn't fit; no force reaches past what the body can take"
        } else {
            "the gate won't part with it"
        };
        return Err(format!("{} ({why})", r.say));
    }
    for e in &v.events {
        write(conn, session_id, "gm", message_id, &c.raw, e)?;
    }
    if v.events.is_empty() {
        return Err(v.refusal.map(|r| format!("Nothing to apply: {}", r.say)).unwrap_or_else(|| "Nothing to apply.".into()));
    }
    Ok(v.refusal.or(was))
}

/// The verbs the gate didn't know, most seen first, across every session:
/// where new aliases come from (NOTE-06's hold-vs-drop answer: drop, and count).
pub fn unknown_verbs(conn: &Connection) -> Result<Vec<(String, i64)>, String> {
    let mut stmt = conn
        .prepare("SELECT claim FROM body_event WHERE event LIKE '%\"reason\":\"unknown-verb\"%'")
        .map_err(err)?;
    let mut counts: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    for raw in stmt.query_map([], |r| r.get::<_, String>(0)).map_err(err)?.flatten() {
        if let Some(c) = claims::parse_line(&raw) {
            *counts.entry(c.verb).or_default() += 1;
        }
    }
    let mut out: Vec<(String, i64)> = counts.into_iter().collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(out)
}

/// Close a waiting refusal, allowed or let go. Allowed, the claim comes back
/// for the host to force with its table authority (`gate::force`).
pub fn settle(conn: &Connection, session_id: &str, n: i64, allow: bool) -> Result<Option<Claim>, String> {
    let s = state_of(conn, session_id)?;
    let w = s.waiting.iter().find(|w| w.n == n).cloned().ok_or("That refusal is no longer waiting.")?;
    let at = last_line(conn, session_id);
    write(conn, session_id, "gm", at.as_deref(), &w.claim, &Event::Settle { n, allowed: allow })?;
    Ok(if allow { claims::parse_line(&w.claim) } else { None })
}


/// The items waiting on the person's say (slice 2b), grouped by item.
pub fn pending_items(conn: &Connection, session_id: &str) -> Result<Vec<items::Pending>, String> {
    Ok(items::pending(&state_of(conn, session_id)?))
}

/// An item is in the person's own pack now: note it, then let every claim held
/// for it try again. What lands gets body rows tied to the latest line; a claim
/// that still fails (no free hand, say) is closed with its reason shown, not
/// kept waiting on an item that is no longer new. Returns the claims that landed.
pub fn item_added(conn: &Connection, session_id: &str, slug: &str) -> Result<Vec<String>, String> {
    let s = state_of(conn, session_id)?;
    let p = items::pending(&s).into_iter().find(|p| p.slug == slug).ok_or("That item is no longer waiting.")?;
    let at = last_line(conn, session_id);
    write(conn, session_id, "gm", at.as_deref(), &format!("accept({slug})"), &Event::ItemAdded { slug: slug.to_string(), label: p.label.clone() })?;
    let landed = recheck(conn, session_id, at.as_deref())?;
    for h in &p.claims {
        if state_of(conn, session_id)?.waiting.iter().any(|w| w.n == h.n) {
            write(conn, session_id, "gm", at.as_deref(), &h.claim, &Event::Settle { n: h.n, allowed: false })?;
        }
    }
    Ok(landed)
}

/// Leave an item as narration: its held claims are closed and it is not asked about again.
pub fn item_declined(conn: &Connection, session_id: &str, slug: &str) -> Result<(), String> {
    let s = state_of(conn, session_id)?;
    let p = items::pending(&s).into_iter().find(|p| p.slug == slug).ok_or("That item is no longer waiting.")?;
    let at = last_line(conn, session_id);
    for h in &p.claims {
        write(conn, session_id, "gm", at.as_deref(), &h.claim, &Event::Settle { n: h.n, allowed: false })?;
    }
    write(conn, session_id, "gm", at.as_deref(), &format!("decline({slug})"), &Event::ItemDeclined { slug: slug.to_string(), label: p.label })?;
    Ok(())
}

// ───────────────────────── the hook ─────────────────────────

/// The body mod as the engine sees it (D-175): its first user. It owns every
/// claim verb for now, refusing ones it doesn't know, until a second mod takes
/// claims of its own (the dice roll request, split r1 §5 S4).
pub struct Bodies;

pub static BODIES: Bodies = Bodies;

/// The body mod's tables: body events, each tied to the log line it came
/// with (step 27 in the old single history).
pub static SCHEMA: crate::schema::Schema = crate::schema::Schema { owner: "body", steps: &[crate::schema::Step { legacy: 27, does: crate::schema::Do::Sql(SCHEMA_V27) }] };

impl gate::Mod for Bodies {
    fn id(&self) -> &'static str {
        "body"
    }
    /// The body's slot on a monster kind (M4, D-190, D-219): the rig it is
    /// built on, its own parts, and what it holds.
    fn facet(&self) -> Option<crate::kinds::Facet> {
        Some(rig::facet())
    }
    fn check_facet(&self, section: &str, v: &serde_json::Value) -> Result<serde_json::Value, String> {
        rig::check_section(section, v)
    }
    fn read_facet(&self, section: &str, reply: &str) -> Option<serde_json::Value> {
        (section == "rig").then(|| rig::json_in(reply)).flatten()
    }
    fn builtin_packs(&self) -> Vec<crate::packs::Found> {
        vec![pack::builtin()]
    }
    fn take_packs(&self, packs: &[&crate::packs::Found], gated_on: bool) -> crate::packs::Taken {
        pack::take(packs, gated_on)
    }
    fn schema(&self) -> Option<&'static crate::schema::Schema> {
        Some(&SCHEMA)
    }
    fn needs(&self) -> &'static [&'static str] {
        &["combat", "dice"] // combat optional: the fight link (`fight.rs`) runs only in a fight; dice for contests
    }
    fn on(&self, conn: &Connection, session_id: &str) -> bool {
        on(conn, session_id)
    }
    fn takes_claims(&self) -> bool {
        true
    }
    fn owns(&self, _verb: &str) -> bool {
        true
    }
    fn prepare(&self, conn: &Connection, session_id: &str) -> Result<(), String> {
        ensure(conn, session_id)
    }
    fn new_line(&self, conn: &Connection, session_id: &str, source: &str, line_id: &str) -> Result<(), String> {
        expire(conn, session_id, source, Some(line_id)).map(|_| ())
    }
    fn state_block(&self, conn: &Connection, session_id: &str, speaker_id: &str, speaker_name: &str, history: &[ChatMessage]) -> String {
        lane(conn, session_id, speaker_id, speaker_name, history)
    }
    fn table_block(&self, conn: &Connection, session_id: &str, history: &[ChatMessage]) -> String {
        table_lane(conn, session_id, history)
    }
    fn judge(&self, conn: &Connection, session_id: &str, speaker_id: &str, claims: &[Claim]) -> Result<Vec<(String, Refusal)>, String> {
        let s = state_of(conn, session_id)?;
        Ok(rules::judge_all(&s, claims, only(Some(speaker_id)))
            .into_iter()
            // A claim about nobody here, or not this speaker's to make, isn't worth a repair round.
            .filter_map(|(c, v)| v.refusal.filter(|r| r.reason != "not-your-body" && r.reason != "unknown-body" && r.reason != items::REASON && r.reason != "not-tracked").map(|r| (c.raw, r)))
            .collect())
    }
    fn repair_note(&self, refused: &[(String, Refusal)]) -> String {
        repair_note(refused)
    }
    fn commit(&self, conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, speaker_id: Option<&str>, claims: &[Claim], waiting: bool) -> Result<Pass, String> {
        commit(conn, session_id, source, message_id, only(speaker_id), claims, waiting)
    }
    fn keep_refusal(&self, conn: &Connection, session_id: &str, message_id: &str, speaker_id: &str, claim: &str, r: &Refusal) -> Result<(), String> {
        let e = Event::Refused { id: speaker_id.to_string(), claim: claim.to_string(), reason: r.reason.clone(), say: r.say.clone(), waiting: false };
        let source = if speaker_id == crate::gate::TABLE { "guide" } else { "npc" };
        write(conn, session_id, source, Some(message_id), claim, &e).map(|_| ())
    }
    fn line_reader(&self, conn: &Connection, session_id: &str, done: &str, last_reply: Option<&str>) -> Result<Option<Reader>, String> {
        ensure(conn, session_id)?;
        let s = state_of(conn, session_id)?;
        let pc = pc_name(conn, session_id);
        Ok(Some(Reader {
            system: "You turn role-play actions into precise body claims. You answer only in the format asked.",
            prompt: pc_prompt(&block(&s, Some(PC), &[]), &pc, done, last_reply),
            lean: Some(pc_prompt_lean(&block(&s, Some(PC), &[]), &pc, done, last_reply)),
            actor: pc,
        }))
    }
    fn joint_reader(&self, conn: &Connection, session_id: &str, reading: &str, last_reply: Option<&str>) -> Result<Option<Reader>, String> {
        ensure(conn, session_id)?;
        let s = state_of(conn, session_id)?;
        let pc = pc_name(conn, session_id);
        Ok(Some(Reader {
            system: "You read role-play turns precisely and turn actions into body claims. You answer only in the format asked.",
            prompt: pc_reading_prompt(reading, &block(&s, Some(PC), &[]), &pc, last_reply),
            lean: None,
            actor: pc,
        }))
    }
    fn reply_reader(&self, conn: &Connection, session_id: &str, speaker_id: &str, speaker_name: &str, reply: &str) -> Result<Option<Reader>, String> {
        let s = state_of(conn, session_id)?;
        Ok(Some(Reader {
            system: "You turn story replies into precise body claims. You answer only in the format asked.",
            prompt: reply_prompt(&block(&s, Some(speaker_id), &[]), speaker_name, reply),
            lean: Some(reply_prompt_lean(&block(&s, Some(speaker_id), &[]), speaker_name, reply)),
            actor: speaker_name.to_string(),
        }))
    }
    fn force(&self, conn: &Connection, session_id: &str, message_id: Option<&str>, claim: &Claim) -> Result<Option<Refusal>, String> {
        force(conn, session_id, message_id, claim)
    }
    fn delete_session(&self, conn: &Connection, session_id: &str) -> Result<(), String> {
        delete_session(conn, session_id)
    }
    fn branch_session(&self, conn: &Connection, b: &crate::branch::BranchMap) -> Result<(), String> {
        branch_session(conn, b)
    }
    fn digest_events(&self, conn: &Connection, session_id: &str) -> Result<Vec<serde_json::Value>, String> {
        digest_events(conn, session_id)
    }
}

/// The body log for a session's digest (R2.1): each recorded event in order,
/// with the claim that made it and the line it came from.
pub fn digest_events(conn: &Connection, session_id: &str) -> Result<Vec<serde_json::Value>, String> {
    let mut st = conn
        .prepare("SELECT n, message_id, source, claim, event FROM body_event WHERE session_id = ?1 ORDER BY n")
        .map_err(err)?;
    let rows = st
        .query_map(params![session_id], |r| {
            let ev: String = r.get(4)?;
            Ok(serde_json::json!({
                "n": r.get::<_, i64>(0)?, "line": r.get::<_, Option<String>>(1)?, "source": r.get::<_, String>(2)?,
                "claim": r.get::<_, String>(3)?, "event": serde_json::from_str::<serde_json::Value>(&ev).unwrap_or(serde_json::Value::String(ev)),
            }))
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// The body a claim source may move: its own, or (the table) anyone.
fn only(speaker_id: Option<&str>) -> Option<&str> {
    speaker_id.filter(|s| *s != gate::TABLE)
}

// ───────────────────────── words ─────────────────────────

fn contact_words(s: &State, c: &state::Contact) -> String {
    let part = |id: &str, r: &str| s.body(id).map(|b| rules::part_words(b, r)).unwrap_or_else(|| rules::says(r));
    let limb = part(&c.from, &c.limb);
    let target = match (c.anchor(), &c.region) {
        (Some(a), _) => format!("the {a}"),
        (None, Some(r)) => format!("{}'s {}", s.name(&c.to), c.spot.as_deref().map(rules::spot_words).unwrap_or_else(|| part(&c.to, r))),
        (None, None) => s.name(&c.to),
    };
    let thing = c.with.as_deref().map(|w| pack::base().item(w).map(|i| i.label.clone()).unwrap_or_else(|| w.replace('_', " ")));
    if matches!(c.kind, state::Kind::Inside) {
        let what = match &thing {
            Some(t) => format!("the {t} in {}'s {limb}", s.name(&c.from)),
            None => format!("{}'s {limb}", s.name(&c.from)),
        };
        return format!("{what} is in {target}");
    }
    let verb = if c.pin { "pins" } else { c.kind.word() };
    match thing {
        Some(t) => format!("{} {verb} {target} with the {t} ({limb})", s.name(&c.from)),
        None => format!("{} {verb} {target} ({limb})", s.name(&c.from)),
    }
}

/// A tie in words: "Vol's left wrist is tied to the post (coil of rope)".
fn tie_words(s: &State, t: &state::Attachment) -> String {
    let with = t.with.as_deref().map(|w| format!(" with the {}", pack::base().item(w).map(|i| i.label.clone()).unwrap_or_else(|| w.replace('_', " ")))).unwrap_or_default();
    let reach = t.reach.filter(|r| *r > state::Range::Contact).map(|r| format!(", up to {}", r.word())).unwrap_or_default();
    format!("{} tied to {}{with}{reach}", rules::end_words(s, &t.what), rules::end_words(s, &t.to))
}

/// A tie on a gated part or thing is shown only where its family is in play.
fn tie_in_play(s: &State, t: &state::Attachment) -> bool {
    [&t.what, &t.to].iter().all(|e| {
        let Some(b) = e.body().and_then(|id| s.body(id)) else { return true };
        e.part.as_deref().is_none_or(|r| rules::in_play(s, b, r)) && e.item.as_deref().is_none_or(|i| rules::gated_item(pack::base().item(i)).is_none_or(|f| rules::tier_check(s, &f, &[b], "").is_ok()))
    })
}

/// Is this contact shown and in force here: a gated one only while its
/// family is in play for both bodies.
pub fn contact_in_play(s: &State, c: &state::Contact) -> bool {
    let Some(f) = &c.gated else { return true };
    let bodies: Vec<&state::Body> = [c.from.as_str(), c.to.as_str()].iter().filter_map(|id| s.body(id)).collect();
    rules::tier_check(s, f, &bodies, "").is_ok()
}

/// A body's own parts in play, for the block: "part a (left, right; size 3)".
/// The card's gated details in play here (D-189), verbatim. A gated detail
/// with no family is in play wherever the scene has any gated family in.
fn details_words(s: &State, b: &state::Body) -> String {
    let in_play = |d: &crate::engine::fields::Detail| match &d.family {
        Some(f) => rules::tier_check(s, f, &[b], "").is_ok(),
        None => s.scene.families.iter().any(|f| rules::tier_check(s, f, &[b], "").is_ok()),
    };
    b.details.iter().filter(|d| in_play(d)).map(|d| format!("{}: {}", d.label.trim(), d.value.trim())).collect::<Vec<_>>().join("; ")
}

fn parts_words(s: &State, b: &state::Body) -> String {
    let mut groups: Vec<(String, Vec<String>, Vec<String>)> = Vec::new();
    let rig = pack::base();
    let hidden = |x: &state::Part| rig.family(&x.family).and_then(|f| f.parts.iter().find(|d| d.id == x.def)).is_some_and(|d| d.hidden);
    for x in b.parts.iter().filter(|x| rules::in_play(s, b, &x.id) && !hidden(x)) {
        let side = rules::side_words(&x.id);
        // A ladder's word is said under Sensing, not here.
        let attrs: Vec<String> = x.attrs.iter().filter(|(k, _)| sense::ladder(k).is_none()).map(|(k, v)| format!("{} {v}", k.replace('_', " "))).collect();
        match groups.iter_mut().find(|g| g.0 == x.label && g.2 == attrs) {
            Some(g) => g.1.push(side),
            None => groups.push((x.label.clone(), vec![side], attrs)),
        }
    }
    groups
        .into_iter()
        .map(|(label, sides, attrs)| {
            let sides: Vec<String> = sides.into_iter().filter(|x| !x.is_empty()).collect();
            let mut bits = Vec::new();
            if !sides.is_empty() {
                bits.push(sides.join(", "));
            }
            if !attrs.is_empty() {
                bits.push(attrs.join(", "));
            }
            if bits.is_empty() { label } else { format!("{label} ({})", bits.join("; ")) }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// One event in plain words, against the state it led to.
pub fn words(s: &State, e: &Event) -> Option<String> {
    let p = pack::base();
    Some(match e {
        Event::Track { .. } | Event::Settle { .. } => return None,
        Event::Enter { name, .. } => format!("{name} is in the scene"),
        Event::Leave { id } => format!("{} left", s.name(id)),
        Event::Anchor { name } => format!("there is a {name} here"),
        Event::Posture { id, .. } => format!("{} is now {}", s.name(id), s.body(id).map(|b| rules::posture_words(b, p)).unwrap_or_default()),
        Event::Face { id, toward, away } => match (toward, away) {
            (Some(t), _) => format!("{} turns to face {}", s.name(id), s.name(t)),
            (_, Some(a)) => format!("{} turns their back to {}", s.name(id), s.name(a)),
            _ => return None,
        },
        Event::Range { a, b, range } => format!("{} and {} are {}", s.name(a), s.name(b), range.word()),
        Event::Touch { contact } if !contact_in_play(s, contact) => return None,
        Event::Touch { contact } => contact_words(s, contact),
        Event::Wear { id, worn } if s.body(id).is_some_and(|b| !worn_in_play(s, b, worn)) => return None,
        Event::Release { id, limb, to } => match (limb, to) {
            (Some(l), _) => format!("{} lets go with their {}", s.name(id), rules::says(l)),
            (None, Some(t)) => format!("{} lets go of {}", s.name(id), s.name(t)),
            _ => format!("{} lets go of everything", s.name(id)),
        },
        Event::Wear { id, worn } => format!("{} wears the {} on the {}{}", s.name(id), worn.label, rules::says(&worn.region), if worn.weird { " [WEIRD]" } else { "" }),
        Event::Hold { id, held } => format!("{} holds the {} in {}", s.name(id), held.label, hands_words(&held.hands)),
        Event::Attach { tie } => format!("now: {}", tie_words(s, tie)),
        Event::Detach { what } => format!("{} is untied", rules::end_words(s, what)),
        Event::Shift { id, item, down } => {
            let label = p.item(item).map(|i| i.label.as_str()).unwrap_or(item);
            if *down { format!("{}'s {label} is pulled down", s.name(id)) } else { format!("{}'s {label} is back in place", s.name(id)) }
        }
        Event::Unhold { id, item } | Event::TakeOff { id, item } => format!("{} no longer has the {}", s.name(id), p.item(item).map(|i| i.label.as_str()).unwrap_or(item)),
        Event::Capacity { id, kg } => format!("{} can carry {} kg", s.name(id), pack::trim_kg(*kg)),
        Event::Did { id, what, .. } => format!("{} {what}", s.name(id)),
        Event::Wound { id, label, .. } => format!("{} is hurt: {label}", s.name(id)),
        Event::Mend { id, full } => format!("{}'s wounds {}", s.name(id), if *full { "have mended" } else { "are bound" }),
        Event::Will { id, will } => match will.as_deref() {
            Some("asleep") => format!("{} is asleep", s.name(id)),
            Some(_) => format!("{} stops resisting", s.name(id)),
            None => format!("{} is awake and alert", s.name(id)),
        },
        // Parts, marks and the scene are shown on the panel, not told as events.
        Event::Parts { .. } | Event::Attr { .. } | Event::Age { .. } | Event::AdultFrom { .. } | Event::Details { .. } | Event::Deny { .. } | Event::Scene { .. } | Event::Ease { .. } => return None,
        Event::Stim { id, part, key, .. } => return sense::turned(s, id, part, key),
        // The table's own refusals are said as refusals, not as someone trying.
        // A pending item is told as a question, not as someone failing: the story went on without a body row.
        Event::Refused { id, claim, reason, .. } if reason == items::REASON => {
            let what = claims::parse_line(claim).and_then(|c| items::introduced(&c)).unwrap_or_default();
            format!("{} did something with a \"{what}\" Kyma doesn't know yet (new item? waiting on you)", s.name(id))
        }
        Event::ItemAdded { label, .. } => format!("\"{label}\" added to your items; it is tracked from now on"),
        Event::ItemDeclined { label, .. } => format!("\"{label}\" is not tracked: the story keeps it as narration"),
        Event::Refused { id, claim, say, .. } if id == crate::gate::TABLE => format!("refused: \"{}\": {say}", claim.trim()),
        Event::Refused { id, claim, say, .. } => format!("{} tried \"{}\" and couldn't: {say}", s.name(id), claim.split_once(':').map(|x| x.1.trim()).unwrap_or(claim)),
    })
}

fn hands_words(h: &[String]) -> String {
    if h.len() >= 2 {
        "both hands".into()
    } else {
        format!("the {}", h.first().map(|x| rules::says(x)).unwrap_or_else(|| "hand".into()))
    }
}

/// How the reader's and speakers' prompts say where on a body a claim may
/// aim (WO11, D-299): the limbs, the everyday parts every body has, and the
/// finer places by their plain words, so a palm or an instep is claimed as
/// the palm or the instep and the engine places it on the right limb.
pub fn parts_line() -> String {
    let spots: Vec<&str> = pack::base().spots.iter().map(|s| s.id.as_str()).collect();
    format!(
        "Limbs and parts are written like hand_r, foot_l, wrist_l, knee_r, ear_l, head, neck, chest, back, waist, hair, hip_l. Finer places are written by their plain word, and Kyma puts each on the right limb: {}. Name the place the words name (\"the palm\" is Name.palm, not Name.wrist_r); a place that isn't listed, write it as the nearest part.",
        spots.join(", ")
    )
}

/// The standing rule that comes with the block: read it, never contradict it, claim changes.
pub fn rule(speaker: &str) -> String {
    format!(
        "\n\nBODIES: the block below is Kyma's record of where everyone's bodies are: posture, what holds or touches what, what they wear and hold, which way they face and how far apart they are. It is settled. Narrate consistently with it; you may add texture but never contradict it, and never narrate a body as somewhere it isn't. \
If {speaker}'s body changes in your reply (moves, turns, changes posture, grabs, lets go, draws, puts on or takes off something, strikes), end the reply with an <ACTIONS> block, one claim per line, only for {speaker}, like:\n<ACTIONS>\n{speaker}: step(toward=Name)\n{speaker}: grab(hand_r -> Name.wrist_l)\n</ACTIONS>\nThe verbs:\n{}\n{parts} Kyma checks each claim; one it refuses comes back to you to fix. Claim only what your reply's words show {speaker} doing, at most five lines: where {speaker}'s body ends up and what it did on the way; never a move the words say {speaker} doesn't make (\"she stays where she is\" is no move). If someone else's move works on {speaker} in your reply (a sweep trips them, a shove drives them back, a throw puts them down), claim that for {speaker} too, like {speaker}: assume(supine). Leave the block out if nothing about {speaker}'s body changes. The block is taken out before anyone reads the reply.",
        VERBS,
        parts = parts_line()
    )
}

/// Worn things as stacks from the outside in, each piece naming only what it
/// covers that the pieces over it don't: "cloak (back, shoulders) over mail
/// shirt (chest, waist, upper arms) over gambeson over shirt (elbows, forearms)".
fn wears_words(b: &state::Body) -> String {
    // Pulled down: still on, covering nothing; said after the stacks.
    let down: Vec<String> = b.worn.iter().filter(|w| w.down).map(|w| format!("{} [pulled down]", w.label)).collect();
    let up = state::Body { worn: b.worn.iter().filter(|w| !w.down).cloned().collect(), ..b.clone() };
    let b = &up;
    let mut worn: Vec<&state::Worn> = b.worn.iter().collect();
    worn.sort_by_key(|w| std::cmp::Reverse(w.layer.unwrap_or(0)));
    let mut said: Vec<&str> = Vec::new();
    let mut stacks: Vec<String> = Vec::new();
    for top in &worn {
        if said.contains(&top.item.as_str()) || b.worn.iter().any(|o| under(b, o).is_some_and(|u| u.item == top.item)) {
            continue;
        }
        let mut seen: Vec<&str> = Vec::new();
        let mut parts: Vec<String> = Vec::new();
        let mut at = Some(*top);
        while let Some(w) = at.filter(|w| !said.contains(&w.item.as_str())) {
            let new: Vec<&str> = w.covering().into_iter().filter(|r| !seen.contains(r)).collect();
            let words = if new.is_empty() { String::new() } else { format!(" ({})", cover_words(&new)) };
            parts.push(format!("{}{}{}{}", w.label, words, if w.weird { " [WEIRD]" } else { "" }, effect_tags(w)));
            seen.extend(w.covering());
            said.push(&w.item);
            at = under(b, w);
        }
        // Over something a stack before already named: say so, without repeating it.
        if let Some(u) = at {
            parts.push(u.label.clone());
        }
        stacks.push(parts.join(" over "));
    }
    // Anything only ever under something already said (two stacks over one piece).
    for w in &worn {
        if !said.contains(&w.item.as_str()) {
            stacks.push(format!("{} ({})", w.label, cover_words(&w.covering())));
            said.push(&w.item);
        }
    }
    stacks.extend(down);
    stacks.join("; ")
}

/// What a worn piece does, as tags: " [caged: no strikes]".
fn effect_tags(w: &state::Worn) -> String {
    pack::base().item(&w.item).map(|d| d.effects.iter().filter(|e| !e.label.is_empty()).map(|e| format!(" [{}]", e.label)).collect()).unwrap_or_default()
}

/// Is this worn piece shown here (a gated family's item only where it's in play).
fn worn_in_play(s: &State, b: &state::Body, w: &state::Worn) -> bool {
    match rules::gated_item(pack::base().item(&w.item)) {
        None => true,
        Some(f) => rules::tier_check(s, &f, &[b], "").is_ok(),
    }
}

/// The piece right under this one: the next layer down sharing the most of it.
pub(crate) fn under<'a>(b: &'a state::Body, w: &state::Worn) -> Option<&'a state::Worn> {
    let l = w.layer?;
    let mine = w.covering();
    b.worn
        .iter()
        .filter(|o| o.item != w.item && o.layer.is_some_and(|x| x < l) && o.overlaps(w))
        .max_by_key(|o| (o.layer, o.covering().iter().filter(|r| mine.contains(r)).count()))
}

/// "foot_l, foot_r, ankle_l" as "feet, left ankle".
fn cover_words(regions: &[&str]) -> String {
    let mut out: Vec<String> = Vec::new();
    for r in regions {
        let stem = r.trim_end_matches("_l").trim_end_matches("_r");
        let paired = stem != *r;
        let other = if r.ends_with("_l") { format!("{stem}_r") } else { format!("{stem}_l") };
        let word = if paired && regions.contains(&other.as_str()) {
            match stem {
                "foot" => "feet".to_string(),
                "calf" => "calves".to_string(),
                "fingers" => "fingers".to_string(),
                x => format!("{}s", x.replace('_', " ")),
            }
        } else {
            rules::says(r)
        };
        if !out.contains(&word) {
            out.push(word);
        }
    }
    out.join(", ")
}

/// The bodies block, for one reader. `you`: the speaking character's body id.
pub fn block(s: &State, you: Option<&str>, changed: &[String]) -> String {
    let p = pack::base();
    let mut out = String::from("<BODIES>\n");
    for b in &s.bodies {
        let mark = if Some(b.id.as_str()) == you { " (you)" } else { "" };
        let built = rig::swarm_words(b).or_else(|| rig::of(b).map(|r| format!("{} body", r.label.to_lowercase()))).map(|w| format!(" ({w})")).unwrap_or_default();
        let mut line = format!("{}{mark}{built}: {}", b.name, rules::posture_words(b, p));
        if let Some(pin) = s.pinned_by(&b.id) {
            line.push_str(&format!(", pinned by {}", s.name(&pin.from)));
        }
        match b.will.as_deref() {
            Some("asleep") => line.push_str(", asleep"),
            Some(_) => line.push_str(", not resisting"),
            None => {}
        }
        match (&b.face, &b.back_to) {
            (Some(f), Some(a)) => line.push_str(&format!("; facing {}, back to {}", s.name(f), s.name(a))),
            (Some(f), None) => line.push_str(&format!("; facing {}", s.name(f))),
            (None, Some(a)) => line.push_str(&format!("; back to {}", s.name(a))),
            _ => {}
        }
        line.push('.');
        let support = b.support(p);
        if !support.is_empty() && b.base(p) != "standing" {
            line.push_str(&format!(" Weight on: {}.", support.iter().map(|r| rules::says(r)).collect::<Vec<_>>().join(", ")));
        } else if support.is_empty() && b.base(p) != "held" {
            line.push_str(" Nothing holds them up [airborne].");
        }
        for h in &b.held {
            let prof = p.item(&h.item).map(|i| i.profile()).unwrap_or_else(|| h.label.clone());
            line.push_str(&format!(" Holds {prof} in {}.", hands_words(&h.hands)));
        }
        if !b.wounds.is_empty() {
            let hurt = b.wounds.iter().map(|w| format!("{} ({})", wounds::zone_words(&w.zone), wounds::grade(w))).collect::<Vec<_>>().join(", ");
            line.push_str(&format!(" Hurt: {hurt}."));
            let open: Vec<String> = b.wounds.iter().filter(|w| w.bleeds).map(|w| w.label.clone()).collect();
            if !open.is_empty() {
                line.push_str(&format!(" Bleeding: {}.", open.join(", ")));
            }
        }
        if !b.scars.is_empty() {
            line.push_str(&format!(" Scars: {}.", b.scars.iter().map(|x| x.label.clone()).collect::<Vec<_>>().join(", ")));
        }
        let vis = state::Body { worn: b.worn.iter().filter(|w| worn_in_play(s, b, w)).cloned().collect(), ..b.clone() };
        let b = &vis;
        let own = parts_words(s, b);
        if !own.is_empty() {
            line.push_str(&format!(" Also has: {own}."));
        }
        let det = details_words(s, b);
        if !det.is_empty() {
            line.push_str(&format!(" Details: {det}."));
        }
        let felt = sense::words(s, b);
        if !felt.is_empty() {
            line.push_str(&format!(" Sensing: {felt}."));
        }
        // The card's consent limits are for the table alone (T7, Erah
        // 2026-11-29): the GM must read them to adjudicate for everyone, and
        // they never reach a character's or a player's lane — enforcement is
        // acted on in-world, not spoken.
        if you.is_none() && !b.denies.is_empty() {
            line.push_str(&format!(" Holds to: {} (the card's; the engine enforces it).", rules::denies_words(&b.denies)));
        }
        if !b.worn.is_empty() {
            line.push_str(&format!(" Wears: {}.", wears_words(b)));
        }
        let load = b.load_kg(p);
        if load > 0.0 {
            line.push_str(&format!(" Load {} kg: {}.", pack::trim_kg(load), b.load_tier(p)));
        }
        out.push_str(&line);
        out.push('\n');
    }
    let shown: Vec<&state::Contact> = s.contacts.iter().filter(|c| contact_in_play(s, c)).collect();
    if !shown.is_empty() {
        out.push_str("Contacts: ");
        out.push_str(&shown.iter().map(|c| contact_words(s, c)).collect::<Vec<_>>().join("; "));
        out.push_str(".\n");
    }
    let ties: Vec<String> = s.ties.iter().filter(|t| tie_in_play(s, t)).map(|t| tie_words(s, t)).collect();
    if !ties.is_empty() {
        out.push_str(&format!("Ties: {}.\n", ties.join("; ")));
    }
    let mut dist = Vec::new();
    for (i, a) in s.bodies.iter().enumerate() {
        for b in &s.bodies[i + 1..] {
            dist.push(format!("{}–{} {}", a.name, b.name, s.range(&a.id, &b.id).word()));
        }
    }
    if !dist.is_empty() {
        out.push_str(&format!("Distances: {}.\n", dist.join("; ")));
    }
    let mut blind = Vec::new();
    for a in &s.bodies {
        for b in &s.bodies {
            if a.id != b.id && s.relative(&a.id, &b.id) == "behind" {
                blind.push(format!("{} can't see {} (behind them)", a.name, b.name));
            }
        }
    }
    if !blind.is_empty() {
        out.push_str(&format!("Sight: {}.\n", blind.join("; ")));
    }
    if !s.anchors.is_empty() {
        out.push_str(&format!("In the room: {}.\n", s.anchors.join(", ")));
    }
    if !s.waiting.is_empty() {
        out.push_str("Tried, not yet possible (Kyma applies it if it becomes possible):\n");
        for w in &s.waiting {
            let tried = w.claim.split_once(':').map(|(_, c)| c.trim()).unwrap_or(&w.claim);
            out.push_str(&format!("- {} tried {tried}: {}\n", s.name(&w.actor), w.say));
        }
    }
    if !changed.is_empty() {
        out.push_str("Changed since your last reply:\n");
        for c in changed {
            out.push_str(&format!("- {c}\n"));
        }
    }
    out.push_str("</BODIES>");
    out
}

/// What changed in body state since `speaker` last spoke, in words (v0.2's CHANGED lines).
pub fn changed_since(rows: &[Logged], history: &[ChatMessage], speaker: &str) -> Vec<String> {
    let last = history.iter().rev().find(|m| m.kind == "npc" && m.character_id.as_deref() == Some(speaker));
    let mut s = State::default();
    let mut out = Vec::new();
    for r in rows {
        s.feed(r);
        let after = match last {
            Some(m) => r.created_at > m.created_at && r.message_id.as_deref() != Some(m.id.as_str()),
            None => true,
        };
        if after && !matches!(r.event, Event::Enter { .. }) {
            if let Some(w) = words(&s, &r.event) {
                out.push(w);
            }
        }
    }
    // The newest dozen is enough to correct drift.
    let keep = out.len().saturating_sub(12);
    out.split_off(keep)
}

/// The state lane's bodies section for `speaker`'s reply: the rule and the
/// block. Empty when tracking is off (zero cost unused).
pub fn lane(conn: &Connection, session_id: &str, speaker_id: &str, speaker_name: &str, history: &[ChatMessage]) -> String {
    let Ok(rows) = rows(conn, session_id) else { return String::new() };
    let s = state::fold(&rows);
    if !s.on || s.bodies.is_empty() {
        return String::new();
    }
    let changed = changed_since(&rows, history, speaker_id);
    format!("{}{}\n\n{}", rule(speaker_name), extra_rule(&s), block(&s, Some(speaker_id), &changed))
}

/// The rule for the table itself (Kyma's asides at a test table): the record
/// is Kyma's, and Kyma may set any body, through the same gate.
pub fn table_rule() -> String {
    format!(
        "\n\nBODIES: the block below is your record, as Kyma, of where everyone's bodies are: posture, what holds or touches or is tied to what, what they wear and hold, which way they face and how far apart they are. \
When the player asks you to set or change any of it, or tells you what happens to someone's body, make it so: end your reply with an <ACTIONS> block, one claim per line, each starting with the name of the body it moves, like:\n<ACTIONS>\nBram: assume(supine)\nMara: step(toward=Bram)\n</ACTIONS>\nThe verbs:\n{}\n{parts} Kyma's rules still hold: a claim that can't happen as the bodies stand comes back to you once with the reason. Tying and untying take a free hand, so a bound person can't untie themselves: start an untie with someone who could do it, like Mara: untie(Bram.wrists), or say why nobody can. Leave the block out if nothing about the bodies should change. The block is taken out before anyone reads the reply.",
        VERBS,
        parts = parts_line()
    )
}

/// The table's bodies section (Kyma's asides): the rule and the whole block.
/// Empty when tracking is off.
pub fn table_lane(conn: &Connection, session_id: &str, history: &[ChatMessage]) -> String {
    let Ok(rows) = rows(conn, session_id) else { return String::new() };
    let mut s = state::fold(&rows);
    if !s.on || s.bodies.is_empty() {
        return String::new();
    }
    s.adult_ok = crate::engine::settings::adult_on(conn);
    let changed = changed_since(&rows, history, gate::TABLE);
    format!("{}{}\n\n{}", table_rule(), extra_rule(&s), block(&s, None, &changed))
}

/// The verbs for a body's own parts and for putting things on others, told
/// only when some body here has parts or things that use them (unused costs nothing).
pub fn extra_rule(s: &State) -> String {
    let parts = s.bodies.iter().any(|b| b.parts.iter().any(|x| rules::in_play(s, b, &x.id)));
    let modes = s.bodies.iter().any(|b| b.parts.iter().any(|x| rules::in_play(s, b, &x.id) && (!x.gives.is_empty() || !x.accepts.is_empty())))
        || s.bodies.iter().any(|b| b.held.iter().any(|h| pack::base().item(&h.item).is_some_and(|i| !i.gives.is_empty())));
    let has_effects = |slug: &str| pack::base().item(slug).is_some_and(|i| !i.effects.is_empty());
    let effects = s.bodies.iter().any(|b| b.held.iter().any(|h| has_effects(&h.item)) || b.worn.iter().any(|w| has_effects(&w.item)));
    let mut out = String::new();
    if sense::any(s) {
        out.push_str("\nWhat a body feels is listed under it as \"Sensing\": settled like the rest. Let it show in how they react; never contradict it.");
    }
    if parts {
        out.push_str("\nA body's own parts beyond the usual are listed under it as \"Also has\"; name them like the rest (part_l, part_r; a second pair is part_l2, part_r2), and use only the ones listed.");
    }
    if modes {
        out.push_str("\ninsert(part -> Name.part) / insert(item -> Name.part): one in another, where the block's parts allow it; release(part) ends it.");
    }
    if effects || modes {
        out.push_str("\nput_on(item -> Name.region) / take_off(item, from=Name): put something on someone else, or take it off them (a free hand, within reach).");
    }
    out
}

/// The repair note for a reply whose claims the gate refused (v0.2 §3.3:
/// one retry, keep what was right, fix only what was refused).
pub fn repair_note(refused: &[(String, Refusal)]) -> String {
    let lines: Vec<String> = refused.iter().map(|(c, r)| format!("- {c}: refused ({}) because {}", r.reason, r.say)).collect();
    format!(
        "(Kyma, keeper of the bodies: some of your claims can't happen as the bodies stand.\n{}\nRewrite your reply so it matches the bodies block. Keep everything else as it was, word for word where you can; change only what these refusals touch (the attempt can fail, fall short, or be something else). End with the corrected <ACTIONS> block.)",
        lines.join("\n")
    )
}

/// The reader's prompt for a reply that came without a claim block: what the
/// speaking character's own body did in it.
pub fn reply_prompt(block: &str, who: &str, reply: &str) -> String {
    format!(
        "{block}\n\nThis is {who}'s latest reply in the story:\n\"{reply}\"\n\nWrite the body claims this reply shows for {who} only, one per line, in an <ACTIONS> block, in the order they happen, each starting \"{who}: \". Use only these verbs:\n{}\n{parts} Claim only what the reply says {who} actually does with their body, not what they threaten, plan or imagine, and nothing for anyone else. If {who}'s body doesn't change, answer with an empty block: <ACTIONS></ACTIONS>",
        VERBS,
        parts = parts_line()
    )
}

/// `reply_prompt` with the rules before the data (Speed › lean prompts): the verb list, which is
/// most of the prompt and never changes, leads; the bodies and the reply follow.
pub fn reply_prompt_lean(block: &str, who: &str, reply: &str) -> String {
    format!(
        "Write the body claims a story reply shows for one character's body, one per line, in an <ACTIONS> block, in the order they happen, each starting \"{who}: \". Use only these verbs:\n{}\n{parts} Claim only what the reply says {who} actually does with their body, not what they threaten, plan or imagine, and nothing for anyone else. If {who}'s body doesn't change, answer with an empty block: <ACTIONS></ACTIONS>\n\n--- the bodies now ---\n{block}\n\n--- {who}'s latest reply in the story ---\n\"{reply}\"\n\nNow write the <ACTIONS> block for {who} only.",
        VERBS,
        parts = parts_line()
    )
}

/// How the player's line is turned into claims: the shared part of the
/// reader's prompt, alone or after the turn reading.
fn pc_rules(pc: &str) -> String {
    format!(
        "Write the body claims for what {pc} does with their body this turn, for {pc} only, one per line, in an <ACTIONS> block, in the order they happen, each starting \"{pc}: \". Use only these verbs:\n{}\n{parts} Claim only what the words say {pc} does (moving, turning, posture, grabbing, letting go, drawing, wearing, striking); nothing {pc} only says, thinks or plans. A push or shove is with the hands, and a grab with a hand, unless the words name another limb. An attempt on someone else stays an attempt: a trip is sweep(), a push is shove(), a swing is strike(), and the story decides if it works. But outside a fight, where the player's words say as done what happens to someone else's body (\"I lay her down on the bed\", \"I sit him in the chair\", \"I tie his wrists to the post\"), the player decides it unless that person could resist, and then Kyma rolls a contest: claim it either way, starting with that person's name, like Bram: assume(supine), or Bram: assume(sitting) for \"I sit him down\" (sit_on is only for sitting on someone or something). Getting there counts: \"I walk him to the post\" puts {pc} beside him first, {pc}: step(toward=Bram), then Bram: move(to=post), before what happens there. A step that only works if it does (\"as he goes down I plant my boot on him\") is still claimed; Kyma holds it until it becomes possible. If nothing about {pc}'s body changes, answer with an empty block: <ACTIONS></ACTIONS>",
        VERBS,
        parts = parts_line()
    )
}

/// What just happened, for the reader: the last reply, shortened.
pub fn just_before(last: Option<&str>) -> String {
    match last.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => {
            let cut: String = t.chars().take(700).collect();
            format!("What just happened (the last reply in the story):\n\"{cut}\"\n\n")
        }
        None => String::new(),
    }
}

/// The player's line read into claims for their character (Utility lane).
pub fn pc_prompt(block: &str, pc: &str, action: &str, last: Option<&str>) -> String {
    format!("{block}\n\n{}The player's character is {pc}. This is what {pc} does this turn (their words):\n\"{action}\"\n\n{}", just_before(last), pc_rules(pc))
}

/// `pc_prompt` with the rules before the data (Speed › lean prompts).
pub fn pc_prompt_lean(block: &str, pc: &str, action: &str, last: Option<&str>) -> String {
    format!("{}\n\n--- the bodies now ---\n{block}\n\n{}--- what {pc} does this turn (their words) ---\n\"{action}\"\n\nNow write the <ACTIONS> block for {pc} only.", pc_rules(pc), just_before(last))
}

/// One call for a player line with unmarked prose while bodies are tracked:
/// the turn reading's labels first, then the body claims.
pub fn pc_reading_prompt(reading: &str, block: &str, pc: &str, last: Option<&str>) -> String {
    format!(
        "{reading}\n\nTHEN, SECOND: the bodies. After the labels block, using the same turn:\n\n{block}\n\n{}{}\n\nYour whole answer is the labels block, then the <ACTIONS> block, and nothing else.",
        just_before(last),
        pc_rules(pc)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (Connection, String) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let sid = "s1".to_string();
        conn.execute(
            "INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES (?1, 'T', 'Mara', 'x', 'x')",
            params![sid],
        )
        .unwrap();
        (conn, sid)
    }

    fn claim(s: &str) -> Claim {
        claims::parse_line(s).unwrap()
    }

    #[test]
    fn a_waiting_claim_lands_once_the_state_allows_it() {
        let (conn, sid) = db();
        track(&conn, &sid, true).unwrap();
        write(&conn, &sid, "engine", None, "", &Event::Enter { id: "c1".into(), name: "Bram".into(), rig: None }).unwrap();
        commit(&conn, &sid, "gm", None, None, &[claim("Mara: step(toward=Bram)")], false).unwrap();
        let p = commit(&conn, &sid, "pc", None, Some(PC), &[claim("Mara: pin(foot_r -> Bram.chest)")], true).unwrap();
        assert_eq!(p.refused.len(), 1);
        assert_eq!(state_of(&conn, &sid).unwrap().waiting.len(), 1);
        let p = commit(&conn, &sid, "npc", None, Some("c1"), &[claim("Bram: assume(supine)")], true).unwrap();
        assert_eq!(p.landed, ["Mara: pin(foot_r -> Bram.chest)"]);
        let s = state_of(&conn, &sid).unwrap();
        assert!(s.waiting.is_empty());
        assert_eq!(s.pinned_by("c1").map(|c| c.from.as_str()), Some(PC));
        // A held step that never became possible goes when the player acts again.
        let p = commit(&conn, &sid, "pc", None, Some(PC), &[claim("Mara: assume(supine)"), claim("Mara: jump()")], true).unwrap();
        assert_eq!(p.refused.len(), 1, "{p:?}");
        assert_eq!(expire(&conn, &sid, "pc", None).unwrap(), 1);
        assert!(state_of(&conn, &sid).unwrap().waiting.is_empty());
    }

    #[test]
    fn repeats_fold_and_room_things_have_one_spelling_and_a_step_in_keeps_a_grip() {
        let (conn, sid) = db();
        track(&conn, &sid, true).unwrap();
        write(&conn, &sid, "engine", None, "", &Event::Enter { id: "c1".into(), name: "Bram".into(), rig: None }).unwrap();
        write(&conn, &sid, "gm", None, "", &Event::Anchor { name: "low wall".into() }).unwrap();
        let p = commit(&conn, &sid, "npc", None, Some("c1"), &[claim("Bram: turn_away(Mara)"), claim("Bram: turn_away(Mara)"), claim("Bram: turn_away(Mara)")], true).unwrap();
        assert_eq!(p.done.len(), 1);
        commit(&conn, &sid, "pc", None, Some(PC), &[claim("Mara: sit_on(low_wall)"), claim("Mara: assume(standing)"), claim("Mara: step(toward=Bram)"), claim("Mara: grab(hand_l -> Bram.wrist_r)")], true).unwrap();
        commit(&conn, &sid, "npc", None, Some("c1"), &[claim("Bram: step(toward=Mara)")], true).unwrap();
        let s = state_of(&conn, &sid).unwrap();
        assert_eq!(s.anchors, ["low wall"]);
        assert_eq!(s.contacts.len(), 1, "the grip holds through a step in: {:?}", s.contacts);
        assert_eq!(s.range(PC, "c1"), crate::body::state::Range::Contact);
    }

    #[test]
    fn tracking_gives_the_player_a_body_and_commits_through_the_gate() {
        let (conn, sid) = db();
        assert_eq!(lane(&conn, &sid, PC, "Mara", &[]), "", "off costs nothing");
        track(&conn, &sid, true).unwrap();
        write(&conn, &sid, "engine", None, "", &Event::Enter { id: "bram".into(), name: "Bram".into(), rig: None }).unwrap();
        let p = commit(&conn, &sid, "gm", None, None, &[claim("Mara: step(toward=Bram)"), claim("Mara: assume(supine)"), claim("Mara: kick(foot_r -> Bram.head)")], true).unwrap();
        assert_eq!(p.done.len(), 2);
        assert_eq!(p.refused[0].1.reason, "grounded-leg-reach");
        let s = state_of(&conn, &sid).unwrap();
        assert_eq!(s.waiting.len(), 1);
        settle(&conn, &sid, s.waiting[0].n, false).unwrap();
        assert!(state_of(&conn, &sid).unwrap().waiting.is_empty());
    }

    #[test]
    fn rewinding_a_line_folds_its_body_changes_back() {
        let (conn, sid) = db();
        track(&conn, &sid, true).unwrap();
        let first = chat::append(&conn, &sid, "pc", None, "I wait.").unwrap();
        let line = chat::append(&conn, &sid, "pc", None, "I kneel.").unwrap();
        commit(&conn, &sid, "pc", Some(&line.id), Some(PC), &[claim("Mara: kneel()")], true).unwrap();
        assert_eq!(state_of(&conn, &sid).unwrap().body(PC).unwrap().posture, "kneeling");
        chat::rewind_to(&conn, &sid, &first.id).unwrap();
        assert_eq!(state_of(&conn, &sid).unwrap().body(PC).unwrap().posture, "standing");
    }

    #[test]
    fn t5f_the_block_alone_reconstructs_every_fact() {
        // Feuillet test (v0.2 §8): every pose, support, facing, contact and
        // item fact must be readable back from the block and nothing else.
        let (conn, sid) = db();
        track(&conn, &sid, true).unwrap();
        write(&conn, &sid, "engine", None, "", &Event::Enter { id: "vol".into(), name: "Vol".into(), rig: None }).unwrap();
        for c in [
            "Mara: step(toward=Vol)",
            "Vol: assume(supine)",
            "Mara: pin(foot_l -> Vol.chest)",
            "Mara: face(Vol)",
            "Vol: turn_away(Mara)",
            "Mara: draw(longsword, hand_r)",
            "Vol: wear(earrings@foot_r)",
            "Mara: lean(hand_l -> wall)",
        ] {
            let p = commit(&conn, &sid, "gm", None, None, &[claim(c)], false).unwrap();
            assert!(p.refused.is_empty(), "{c}: {:?}", p.refused);
        }
        let s = state_of(&conn, &sid).unwrap();
        let b = block(&s, None, &[]);
        for fact in [
            "Vol: pinned down, pinned by Mara",
            "Weight on: back, waist",
            "Mara pins Vol's chest (left foot)",
            "facing Vol",
            "Vol can't see Mara (behind them)",
            "Holds longsword (1.4 kg, 115 cm, hand-and-a-half, quick in the hand, reaches within arm's reach) in the right hand",
            "earrings (right foot) [WEIRD]",
            "Mara rests against the wall (left hand)",
            "Mara–Vol in contact",
            "In the room: wall",
        ] {
            assert!(b.contains(fact), "missing \"{fact}\" in\n{b}");
        }
    }

    #[test]
    fn unknown_verbs_are_dropped_and_counted() {
        let (conn, sid) = db();
        track(&conn, &sid, true).unwrap();
        let p = commit(&conn, &sid, "npc", None, None, &[claim("Mara: smooch(hand_r)"), claim("Mara: twirl()"), claim("Mara: smooch(head)")], true).unwrap();
        assert_eq!(p.refused.len(), 3);
        assert!(state_of(&conn, &sid).unwrap().waiting.is_empty(), "an unknown verb never waits");
        assert_eq!(unknown_verbs(&conn).unwrap(), [("smooch".to_string(), 2), ("twirl".to_string(), 1)]);
    }

    #[test]
    fn claims_past_the_cap_are_refused_in_words_not_dropped() {
        let (conn, sid) = db();
        track(&conn, &sid, true).unwrap();
        let claims: Vec<Claim> = (0..10).map(|i| claim(&format!("Mara: smooch(hand_r{i})"))).collect();
        let p = commit(&conn, &sid, "pc", None, None, &claims, false).unwrap();
        assert_eq!(p.refused.len(), 10, "every claim leaves a line");
        let over: Vec<_> = p.refused.iter().filter(|r| r.1.reason == "too-many-claims").collect();
        assert_eq!(over.len(), 2);
        assert!(over[0].1.say.contains("takes 8 moves"));
        let rows = rows(&conn, &sid).unwrap();
        assert_eq!(rows.iter().filter(|r| matches!(&r.event, Event::Refused { reason, .. } if reason == "too-many-claims")).count(), 2);
    }

    #[test]
    fn ties_hold_through_a_replay_and_untying_frees() {
        let (conn, sid) = db();
        track(&conn, &sid, true).unwrap();
        write(&conn, &sid, "engine", None, "", &Event::Enter { id: "vol".into(), name: "Vol".into(), rig: None }).unwrap();
        let gm = |c: &str| {
            let p = commit(&conn, &sid, "gm", None, None, &[claim(c)], false).unwrap();
            assert!(p.refused.is_empty(), "{c}: {:?}", p.refused);
        };
        let refused = |c: &str| commit(&conn, &sid, "gm", None, None, &[claim(c)], false).unwrap().refused.first().map(|r| r.1.reason.clone());
        gm("Mara: step(toward=Vol)");
        gm("Vol: wear(manacles@wrist_l)");
        gm("Mara: take(rope)");
        // Cuffs to a post: the wearer can't walk off, and the rope went into the tie.
        gm("Mara: tie(Vol.manacles -> post)");
        let s = state_of(&conn, &sid).unwrap();
        assert!(s.body(PC).unwrap().held.is_empty(), "the rope is in the tie");
        assert_eq!(refused("Vol: step(away=Mara)").as_deref(), Some("tied"));
        assert_eq!(refused("Vol: climb(wall)").as_deref(), Some("tied"));
        let b = block(&s, None, &[]);
        assert!(b.contains("Ties: Vol's manacles tied to the post with the coil of rope."), "{b}");
        assert!(s.anchors.contains(&"post".to_string()));
        // Folded again from the rows: the same.
        assert_eq!(state::fold(&rows(&conn, &sid).unwrap()).ties, s.ties);
        // Unknown anchor and unknown part are refused like elsewhere.
        assert_eq!(refused("Mara: tie(Vol.wrist_r -> Pillar)").as_deref(), Some("unknown-target"));
        assert_eq!(refused("Mara: tie(Vol.tail -> post)").as_deref(), Some("no-such-region"));
        // Untied: free to move, and the rope comes back to hand.
        gm("Mara: untie(Vol.manacles)");
        let s = state_of(&conn, &sid).unwrap();
        assert!(s.ties.is_empty());
        assert_eq!(s.body(PC).unwrap().held[0].item, "rope");
        assert!(!block(&s, None, &[]).contains("Ties:"));
        gm("Vol: step(away=Mara)");
    }

    #[test]
    fn a_lead_keeps_two_close_and_wrists_tie_to_each_other() {
        let (conn, sid) = db();
        track(&conn, &sid, true).unwrap();
        write(&conn, &sid, "engine", None, "", &Event::Enter { id: "vol".into(), name: "Vol".into(), rig: None }).unwrap();
        let gm = |c: &str| {
            let p = commit(&conn, &sid, "gm", None, None, &[claim(c)], false).unwrap();
            assert!(p.refused.is_empty(), "{c}: {:?}", p.refused);
        };
        let refused = |c: &str| commit(&conn, &sid, "gm", None, None, &[claim(c)], false).unwrap().refused.first().map(|r| r.1.reason.clone());
        gm("Mara: step(toward=Vol)");
        gm("Vol: wear(collar)");
        gm("Mara: take(lead, hand_l)");
        // Item to part: the collar to the hand holding the lead.
        gm("Mara: leash(Vol.collar -> Mara.hand_l)");
        let s = state_of(&conn, &sid).unwrap();
        assert_eq!(s.body(PC).unwrap().held[0].item, "lead", "a lead held stays in hand");
        let b = block(&s, None, &[]);
        assert!(b.contains("Vol's collar tied to Mara's left hand with the lead, up to within arm's reach"), "{b}");
        assert_eq!(refused("Vol: step(away=Mara)").as_deref(), Some("tethered"));
        assert_eq!(refused("Vol: move(to=door)").as_deref(), Some("tethered"));
        // Letting go of the lead ends it.
        gm("Mara: release(hand_l)");
        assert!(state_of(&conn, &sid).unwrap().ties.is_empty());
        // Part to part: the wrists together. The hands can't grab; Vol can still walk.
        gm("Mara: tie(Vol.wrists)");
        let s = state_of(&conn, &sid).unwrap();
        assert_eq!(s.ties.len(), 1);
        assert!(block(&s, None, &[]).contains("Vol's left wrist tied to Vol's right wrist"));
        assert_eq!(refused("Vol: grab(hand_r -> Mara.wrist_l)").as_deref(), Some("limb-bound"));
        assert_eq!(refused("Vol: untie(Vol.wrists)").as_deref(), Some("limb-bound"), "no free hand to untie them");
        gm("Vol: step(away=Mara)");
        assert_eq!(refused("Mara: untie(Vol.wrists)").as_deref(), Some("out-of-reach"));
        gm("Mara: step(toward=Vol)");
        gm("Mara: untie(Vol)");
        assert!(state_of(&conn, &sid).unwrap().ties.is_empty());
        gm("Vol: grab(hand_r -> Mara.wrist_l)");
    }

    #[test]
    fn old_rows_replay_byte_identical() {
        // A wear row written before ties and pulled-down existed reads and writes the same.
        let old = r#"{"e":"wear","id":"vol","worn":{"item":"cloak","label":"cloak","region":"back","weird":false,"covers":["back"],"layer":6}}"#;
        let e: Event = serde_json::from_str(old).unwrap();
        assert_eq!(serde_json::to_string(&e).unwrap(), old);
        let mut s = State::default();
        s.apply(&e, 1, "gm", "");
        assert!(s.ties.is_empty());
    }

    #[test]
    fn the_table_moves_anyone_and_a_character_only_itself() {
        let (conn, sid) = db();
        assert_eq!(table_lane(&conn, &sid, &[]), "", "off costs nothing");
        track(&conn, &sid, true).unwrap();
        write(&conn, &sid, "engine", None, "", &Event::Enter { id: "vol".into(), name: "Vol".into(), rig: None }).unwrap();
        let lane = table_lane(&conn, &sid, &[]);
        assert!(lane.contains("each starting with the name of the body it moves") && lane.contains("<BODIES>") && !lane.contains("(you)"), "{lane}");
        use crate::gate::Mod;
        let laid = [claim("Vol: assume(supine)"), claim("Mara: step(toward=Vol)")];
        // A character's reply may move only that character.
        let r = BODIES.judge(&conn, &sid, PC, &laid).unwrap();
        assert!(r.is_empty(), "not-your-body is filtered, not repaired: {r:?}");
        let p = BODIES.commit(&conn, &sid, "npc", None, Some(PC), &laid, true).unwrap();
        assert_eq!((p.done.len(), p.refused[0].1.reason.as_str()), (1, "not-your-body"));
        // The table (Kyma's aside, the player's dictated prose) moves anyone; the gate still judges.
        let p = BODIES.commit(&conn, &sid, "guide", None, Some(crate::gate::TABLE), &[claim("Vol: assume(supine)"), claim("Vol: jump()")], true).unwrap();
        assert_eq!(p.done, ["Vol: assume(supine)"]);
        assert_eq!(p.refused[0].1.reason, "not-on-their-feet", "physics still holds at the table's reach");
        assert_eq!(state_of(&conn, &sid).unwrap().body("vol").unwrap().posture, "supine");
    }

    #[test]
    fn moving_someone_who_could_resist_takes_a_contest_and_no_fight() {
        // s1's first contest goes to Vol, s3's to Mara (the dice are seeded by the session).
        for sid in ["s1", "s3"] {
            contest_in(sid);
        }
    }

    fn contest_in(sid: &str) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES (?1, 'T', 'Mara', 'x', 'x')", params![sid]).unwrap();
        let sid = sid.to_string();
        track(&conn, &sid, true).unwrap();
        write(&conn, &sid, "engine", None, "", &Event::Enter { id: "vol".into(), name: "Vol".into(), rig: None }).unwrap();
        commit(&conn, &sid, "gm", None, None, &[claim("Mara: step(toward=Vol)")], false).unwrap();
        let checks = |conn: &Connection| chat::messages(conn, &sid).unwrap().into_iter().filter_map(|m| crate::checks::of(&m)).collect::<Vec<_>>();
        // The player's words grab Vol, who is awake: one roll for both claims on Vol.
        let p = commit(&conn, &sid, "pc", None, None, &[claim("Mara: grab(hand_r -> Vol.wrist_l)"), claim("Vol: assume(kneeling)")], true).unwrap();
        let c = checks(&conn);
        assert_eq!(c.len(), 1, "one contest per person per line");
        assert_eq!(c[0].against.as_ref().map(|a| a.actor.as_str()), Some("Vol"));
        assert!(crate::checks::model_line(&c[0]).contains("it is not a fight"));
        let s = state_of(&conn, &sid).unwrap();
        if c[0].outcome == "success" {
            assert_eq!(p.done.len(), 2);
            assert!(s.contacts.iter().any(|x| x.from == PC && x.to == "vol"));
        } else {
            assert!(p.refused.iter().all(|r| r.1.reason == "contested"), "{:?}", p.refused);
            assert!(s.contacts.is_empty() && s.body("vol").unwrap().posture == "standing");
            assert!(s.waiting.is_empty(), "a lost contest is settled, not held");
            let told = changed_since(&rows(&conn, &sid).unwrap(), &[], "vol");
            assert!(told.iter().any(|w| w.contains("Vol resisted and won the contest")), "{told:?}");
        }
        // Whether Vol resists is Vol's to say, not the player's.
        let p = commit(&conn, &sid, "pc", None, None, &[claim("Vol: yield()")], true).unwrap();
        assert_eq!(p.refused[0].1.reason, "not-yours-to-say");
        // Vol's own reply yields: then it simply happens, no roll.
        commit(&conn, &sid, "pc", None, None, &[claim("Mara: release(hand_r)")], true).unwrap();
        commit(&conn, &sid, "npc", None, Some("vol"), &[claim("Vol: yield()")], true).unwrap();
        assert!(block(&state_of(&conn, &sid).unwrap(), None, &[]).contains(", not resisting."));
        let p = commit(&conn, &sid, "pc", None, None, &[claim("Mara: grab(hand_r -> Vol.wrist_l)")], true).unwrap();
        assert_eq!((p.done.len(), checks(&conn).len()), (1, 1), "yielding: no contest");
        // Awake again but tied to a post: nothing to resist with.
        commit(&conn, &sid, "pc", None, None, &[claim("Mara: release(hand_r)")], true).unwrap();
        commit(&conn, &sid, "npc", None, Some("vol"), &[claim("Vol: resist()")], true).unwrap();
        commit(&conn, &sid, "gm", None, None, &[claim("Mara: take(rope)"), claim("Mara: tie(Vol.wrists -> post)")], false).unwrap();
        let p = commit(&conn, &sid, "pc", None, None, &[claim("Mara: grab(hand_r -> Vol.ankle_l)")], true).unwrap();
        assert_eq!((p.done.len(), checks(&conn).len()), (1, 1), "tied: no contest");
        // Kyma's own word (an aside) and a character's reply are never contested.
        let p = commit(&conn, &sid, "guide", None, None, &[claim("Vol: assume(sitting)")], true).unwrap();
        assert_eq!((p.done.len(), checks(&conn).len()), (1, 1));
        // Asleep counts as unable to resist too.
        let s = state_of(&conn, &sid).unwrap();
        assert!(!contest::could_resist(&s, "vol"));
        let mut s2 = s.clone();
        s2.ties.clear();
        assert!(contest::could_resist(&s2, "vol"));
        s2.apply(&Event::Will { id: "vol".into(), will: Some("asleep".into()) }, 0, "npc", "");
        assert!(!contest::could_resist(&s2, "vol"));
    }

    #[test]
    fn a_contest_goes_either_way_and_a_tie_goes_to_the_one_resisting() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let mut seen = (false, false);
        for i in 0..40 {
            let sid = format!("c{i}");
            conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES (?1, 'T', 'Mara', 'x', 'x')", params![sid]).unwrap();
            let (m, won) = crate::checks::contest(&conn, &crate::dice::D20, &sid, None, "Mara", "grab", Some("vol"), "Vol").unwrap();
            let c = crate::checks::of(&m).unwrap();
            assert_eq!(won, c.die > c.dc, "{c:?}");
            if won { seen.0 = true } else { seen.1 = true }
        }
        assert_eq!(seen, (true, true));
    }

    #[test]
    fn the_gated_tiers_hold_at_the_tables_reach() {
        let (conn, sid) = db();
        track(&conn, &sid, true).unwrap();
        let s = state_of(&conn, &sid).unwrap();
        // Nothing gated is in this scene: the table can't reach past it either.
        let mut s2 = s.clone();
        s2.apply(&Event::Enter { id: "vol".into(), name: "Vol".into(), rig: None }, 0, "gm", "");
        let x = state::Part { id: "p_x".into(), def: "p_x".into(), label: "p x".into(), family: "fam_gated".into(), tier: Some("adult".into()), class: None, gives: vec![], accepts: vec![], attrs: Default::default(), card: None, moves: false };
        s2.apply(&Event::Parts { id: "vol".into(), parts: vec![x], port: false }, 0, "gm", "");
        let v = rules::judge(&s2, &claim("Mara: touch(hand_r -> Vol.p_x)"), None);
        assert!(v.refusal.as_ref().is_some_and(|r| rules::is_hard(&r.reason)), "{:?}", v.refusal);
    }
}
