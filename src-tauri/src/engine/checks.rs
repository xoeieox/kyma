//! Checks in play (ENGINE-STATE-AND-MEMORY §2.4, §6.4): the engine rolls, the
//! model voices. A check is a die + modifier against a difficulty; the die's
//! shape (how many sides, what each difficulty needs, where success turns to
//! a cost) is a mod's (`Shape`; the dice mod's d20, D-160, split S4).
//! Modifiers are 0 until packs give characters stats.
//!
//! A check is a `check` line in the log, so Rewind and Retry handle it like
//! any other line. The die is seeded by the session and the check's place
//! among the checks still in the log (`chance`), so rewinding and trying
//! again rolls the same number: no rerolling by retry.
//!
//! A character asking for a roll, or the player's dice, is a `roll` claim
//! (`roll_claim`), judged and committed at the gate by the mod that owns it.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::chance;
use crate::chat::{self, ChatMessage};
use crate::claims::Claim;

/// The verb of a roll claim.
pub const ROLL: &str = "roll";

/// What a die means: a mod's (the dice mod's d20). The engine rolls it and
/// keeps the check; the shape says how the number reads.
pub trait Shape: Sync {
    fn sides(&self) -> u64;
    /// The number a difficulty needs.
    fn dc(&self, d: Difficulty) -> i32;
    /// critical | success | cost | failure | fumble
    fn outcome(&self, die: i32, total: i32, dc: i32) -> &'static str;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Difficulty {
    Easy,
    Moderate,
    Hard,
}

impl Difficulty {
    pub fn word(self) -> &'static str {
        match self {
            Self::Easy => "easy",
            Self::Moderate => "moderate",
            Self::Hard => "hard",
        }
    }

    /// Lenient: anything unrecognised is moderate.
    pub fn parse(s: &str) -> Self {
        let s = s.trim().to_ascii_lowercase();
        if s.starts_with("easy") {
            Self::Easy
        } else if s.starts_with("hard") {
            Self::Hard
        } else {
            Self::Moderate
        }
    }
}

/// What the player asks for with the composer's dice: their line is an
/// attempt at this difficulty.
#[derive(Debug, Clone, Deserialize)]
pub struct Attempt {
    pub difficulty: Difficulty,
}

/// A resolved check, stored as the `check` line's content (JSON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Check {
    /// Who rolled: a cast member's id, or `None` for the player.
    pub actor_id: Option<String>,
    pub actor: String,
    pub action: String,
    pub difficulty: Difficulty,
    pub dc: i32,
    pub die: i32,
    pub modifier: i32,
    pub total: i32,
    /// critical | success | cost | failure | fumble
    pub outcome: String,
    /// A contest: who resisted, with their roll as the `dc` to beat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub against: Option<Against>,
}

/// The one resisting in a contest (an opposed d20, ties to them).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Against {
    pub actor_id: Option<String>,
    pub actor: String,
}

pub fn outcome_words(outcome: &str) -> &'static str {
    match outcome {
        "critical" => "a clean success, better than hoped",
        "success" => "success",
        "cost" => "success, but at a cost or with a complication",
        "fumble" => "failure, and things get worse",
        _ => "failure",
    }
}

pub fn of(m: &ChatMessage) -> Option<Check> {
    (m.kind == "check").then(|| serde_json::from_str(&m.content).ok()).flatten()
}

/// The die for a session's `n`th check (0-based).
pub fn die(shape: &dyn Shape, session_id: &str, n: usize) -> i32 {
    chance::roll(&chance::check_key(session_id, n), shape.sides())
}

/// Roll a check and append it to the log.
pub fn roll(
    conn: &Connection,
    shape: &dyn Shape,
    session_id: &str,
    actor_id: Option<&str>,
    actor: &str,
    action: &str,
    difficulty: Difficulty,
) -> Result<ChatMessage, String> {
    roll_with(conn, shape, session_id, actor_id, actor, action, difficulty, None, 0)
}

/// As `roll`, with a modifier (a skill's rank, from the powers mod) and, when
/// `dc` is given, a number to beat in place of the difficulty's own. The die is
/// the same die for the same place in the log, so a modifier never rerolls.
#[allow(clippy::too_many_arguments)]
pub fn roll_with(
    conn: &Connection,
    shape: &dyn Shape,
    session_id: &str,
    actor_id: Option<&str>,
    actor: &str,
    action: &str,
    difficulty: Difficulty,
    dc: Option<i32>,
    modifier: i32,
) -> Result<ChatMessage, String> {
    let n = chat::messages(conn, session_id)?.iter().filter(|m| m.kind == "check").count();
    let die = die(shape, session_id, n);
    let dc = dc.unwrap_or_else(|| shape.dc(difficulty));
    let total = die + modifier;
    let c = Check {
        actor_id: actor_id.map(str::to_string),
        actor: actor.to_string(),
        action: action.trim().to_string(),
        difficulty,
        dc,
        die,
        modifier,
        total,
        outcome: shape.outcome(die, total, dc).to_string(),
        against: None,
    };
    log::info!("[check] {} {:?} d20 {} vs {}: {}", c.actor, c.action, die, dc, c.outcome);
    chat::append(conn, session_id, "check", actor_id, &serde_json::to_string(&c).map_err(|e| e.to_string())?)
}

/// Roll a contest and append it to the log: `actor` tries `action` and
/// `against` resists, each with a d20; a tie goes to the one resisting.
/// Not a fight: it settles this one thing. True when the actor wins.
#[allow(clippy::too_many_arguments)]
pub fn contest(conn: &Connection, shape: &dyn Shape, session_id: &str, actor_id: Option<&str>, actor: &str, action: &str, against_id: Option<&str>, against: &str) -> Result<(ChatMessage, bool), String> {
    let n = chat::messages(conn, session_id)?.iter().filter(|m| m.kind == "check").count();
    let die = die(shape, session_id, n);
    let theirs = chance::roll(&chance::contest_key(session_id, n), shape.sides());
    let won = die > theirs;
    let c = Check {
        actor_id: actor_id.map(str::to_string),
        actor: actor.to_string(),
        action: action.trim().to_string(),
        difficulty: Difficulty::Moderate,
        dc: theirs,
        die,
        modifier: 0,
        total: die,
        outcome: if won { "success" } else { "failure" }.to_string(),
        against: Some(Against { actor_id: against_id.map(str::to_string), actor: against.to_string() }),
    };
    log::info!("[check] contest {} {:?} d20 {} vs {} {}: {}", c.actor, c.action, die, against, theirs, c.outcome);
    let m = chat::append(conn, session_id, "check", actor_id, &serde_json::to_string(&c).map_err(|e| e.to_string())?)?;
    Ok((m, won))
}

/// What the model is told: the result in words, settled. No numbers, so the
/// prose doesn't talk dice unless the player does.
pub fn model_line(c: &Check) -> String {
    if let Some(a) = &c.against {
        let result = if c.outcome == "success" { format!("{} wins: it happens", c.actor) } else { format!("{} resists and it doesn't happen", a.actor) };
        return format!(
            "(Kyma rolled a contest: {} tries to {}, and {} resists. Result: {result}. This is settled, and it is not a fight: voice exactly this result, and don't roll again or change it.)",
            c.actor, c.action, a.actor
        );
    }
    format!(
        "(Kyma rolled for {}'s attempt: {} ({}). Result: {}. This is settled: voice exactly this result, and don't roll again or change it.)",
        c.actor,
        c.action,
        c.difficulty.word(),
        outcome_words(&c.outcome)
    )
}

/// The frame-lane rule that lets a character ask for a roll.
pub fn roll_rule(speaker: &str) -> String {
    format!(
        "\n\nRolls: Kyma rolls the dice, not you. If {speaker} attempts something risky whose outcome is genuinely uncertain and matters (a climb, a fight, a lie under scrutiny), write up to the moment of the attempt, then stop and end your reply with one tag: [[roll: what {speaker} attempts | easy, moderate or hard]]. Never decide the result yourself. Most replies need no roll; don't ask for one for ordinary actions."
    )
}

/// A roll claim: `actor` attempts `action` at `difficulty`. The action is free
/// words (commas and all), so it is built here, never parsed from a block line.
pub fn roll_claim(actor: &str, action: &str, difficulty: Difficulty) -> Claim {
    Claim {
        actor: actor.to_string(),
        verb: ROLL.to_string(),
        args: vec![action.to_string(), difficulty.word().to_string()],
        raw: format!("{actor}: {ROLL}({action} | {})", difficulty.word()),
    }
}

/// What a roll claim attempts, and how hard; `None` for any other claim.
pub fn of_claim(c: &Claim) -> Option<(String, Difficulty)> {
    (c.verb == ROLL).then(|| (c.args.first().cloned().unwrap_or_default(), Difficulty::parse(c.args.get(1).map_or("", |d| d.as_str()))))
}

/// Split a reply into its text and the roll it asks for, as `actor`'s claim.
pub fn take_request_as(text: &str, actor: &str) -> (String, Option<Claim>) {
    let (text, ask) = take_request(text);
    (text, ask.map(|(a, d)| roll_claim(actor, &a, d)))
}

/// Split a reply into its text and a roll it asks for, if any. Every roll tag
/// is removed from the text; only the first is used.
pub fn take_request(text: &str) -> (String, Option<(String, Difficulty)>) {
    let mut out = String::new();
    let mut ask = None;
    let mut rest = text;
    while let Some(i) = rest.find("[[") {
        let after = &rest[i + 2..];
        let Some(j) = after.find("]]") else { break };
        let inner = after[..j].trim();
        let is_roll = inner.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("roll:"));
        if is_roll {
            out.push_str(&rest[..i]);
            if ask.is_none() {
                let body = inner[5..].trim();
                let (action, diff) = match body.rsplit_once('|') {
                    Some((a, d)) => (a.trim(), Difficulty::parse(d)),
                    None => (body, Difficulty::Moderate),
                };
                if !action.is_empty() {
                    ask = Some((action.to_string(), diff));
                }
            }
        } else {
            out.push_str(&rest[..i + 2 + j + 2]);
        }
        rest = &after[j + 2..];
    }
    out.push_str(rest);
    (out.trim().to_string(), ask)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shape for the engine's own tests: the engine never names the dice mod.
    struct Plain;
    impl Shape for Plain {
        fn sides(&self) -> u64 {
            20
        }
        fn dc(&self, _: Difficulty) -> i32 {
            11
        }
        fn outcome(&self, _: i32, total: i32, dc: i32) -> &'static str {
            if total >= dc { "success" } else { "failure" }
        }
    }

    #[test]
    fn same_place_same_die() {
        assert_eq!(die(&Plain, "s1", 0), die(&Plain, "s1", 0));
        let dice: Vec<i32> = (0..400).map(|n| die(&Plain, "s1", n)).collect();
        assert!(dice.iter().all(|d| (1..=20).contains(d)));
        // Every face turns up.
        assert!((1..=20).all(|f| dice.contains(&f)));
    }

    #[test]
    fn takes_a_roll_tag() {
        let (t, a) = take_request("She sets her boot on the ice.\n\n[[roll: climb the frozen wall | hard]]");
        assert_eq!(t, "She sets her boot on the ice.");
        assert_eq!(a, Some(("climb the frozen wall".into(), Difficulty::Hard)));
        let (t, a) = take_request("No dice here [[note]].");
        assert_eq!((t.as_str(), a), ("No dice here [[note]].", None));
        let (_, a) = take_request("[[Roll: sneak past]] and [[roll: x | easy]]");
        assert_eq!(a, Some(("sneak past".into(), Difficulty::Moderate)));
    }

    #[test]
    fn a_roll_tag_is_a_roll_claim() {
        let (t, c) = take_request_as("Wren eyes the wall. [[roll: climb it, then anchor the rope | hard]]", "Wren");
        assert_eq!(t, "Wren eyes the wall.");
        let c = c.unwrap();
        assert_eq!((c.actor.as_str(), c.verb.as_str()), ("Wren", ROLL));
        assert_eq!(of_claim(&c), Some(("climb it, then anchor the rope".into(), Difficulty::Hard)));
        assert_eq!(c.raw, "Wren: roll(climb it, then anchor the rope | hard)");
    }

    #[test]
    fn rewind_rolls_the_same_die() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Hal", "description": ""}}).to_string();
        let parsed = crate::library::parse_card(json.clone(), "json", "hal.json".into(), json.into_bytes(), None).unwrap();
        let hal = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
        let v = chat::create_session(&conn, &[hal], None, "Kit").unwrap().id;
        let a = of(&roll(&conn, &Plain, &v, None, "You", "jump the gap", Difficulty::Hard).unwrap()).unwrap();
        let b = roll(&conn, &Plain, &v, None, "You", "jump the gap", Difficulty::Hard).unwrap();
        assert_eq!(a.die, die(&Plain, &v, 0));
        assert_eq!(of(&b).unwrap().die, die(&Plain, &v, 1));
        // Rewind past the second check, roll again: the same die comes back.
        chat::hide_message(&conn, &b.id).unwrap();
        let c = of(&roll(&conn, &Plain, &v, None, "You", "jump the gap", Difficulty::Hard).unwrap()).unwrap();
        assert_eq!(c.die, die(&Plain, &v, 1));
    }
}
