//! The dice mod (D-160, D-166, split S4): the d20. The engine keeps chance
//! (`chance`, one seeded service) and the idea of a check (`checks`); this
//! mod gives the die its shape and owns the `roll` claim, so a character's
//! roll tag and the player's dice reach the log through the gate like any
//! other claim. Combat and the body mod's contests roll this shape too.

use rusqlite::Connection;

use crate::checks::{self, Difficulty, Shape};
use crate::claims::Claim;
use crate::gate::{self, Mod, Pass};

/// The d20: easy 8, moderate 12, hard 16.
pub struct D20;

impl Shape for D20 {
    fn sides(&self) -> u64 {
        20
    }
    fn dc(&self, d: Difficulty) -> i32 {
        match d {
            Difficulty::Easy => 8,
            Difficulty::Moderate => 12,
            Difficulty::Hard => 16,
        }
    }
    /// A natural 20 or 1 decides on its own; otherwise meeting the DC
    /// succeeds, and missing by 3 or less succeeds at a cost.
    fn outcome(&self, die: i32, total: i32, dc: i32) -> &'static str {
        match die {
            20 => "critical",
            1 => "fumble",
            _ if total >= dc => "success",
            _ if total >= dc - 3 => "cost",
            _ => "failure",
        }
    }
}

pub struct Dice;
pub static DICE: Dice = Dice;

impl Mod for Dice {
    fn id(&self) -> &'static str {
        "dice"
    }
    fn owns(&self, verb: &str) -> bool {
        verb == checks::ROLL
    }
    /// Each roll claim becomes a `check` line: a character's under its id,
    /// the player's (or the table's) under none.
    fn commit(&self, conn: &Connection, session_id: &str, _source: &str, _message_id: Option<&str>, speaker_id: Option<&str>, claims: &[Claim], _waiting: bool) -> Result<Pass, String> {
        let actor_id = speaker_id.filter(|s| *s != gate::PLAYER && *s != gate::TABLE);
        let mut pass = Pass::default();
        for c in claims {
            if let Some((action, d)) = checks::of_claim(c) {
                checks::roll(conn, &D20, session_id, actor_id, &c.actor, &action, d)?;
                pass.done.push(c.raw.clone());
            }
        }
        Ok(pass)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcomes_by_margin() {
        assert_eq!(D20.outcome(20, 20, 30), "critical");
        assert_eq!(D20.outcome(1, 1, 2), "fumble");
        assert_eq!(D20.outcome(12, 12, 12), "success");
        assert_eq!(D20.outcome(9, 9, 12), "cost");
        assert_eq!(D20.outcome(8, 8, 12), "failure");
    }

    #[test]
    fn a_roll_claim_rolls_the_same_die_as_before() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Wren", "description": ""}}).to_string();
        let parsed = crate::library::parse_card(json.clone(), "json", "w.json".into(), json.into_bytes(), None).unwrap();
        let wren = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
        let v = crate::chat::create_session(&conn, std::slice::from_ref(&wren), None, "Kit").unwrap().id;
        let claim = checks::roll_claim("Wren", "climb the wall", Difficulty::Hard);
        let mods: [&dyn Mod; 1] = [&DICE];
        let pass = gate::commit(&mods, &conn, &v, "npc", None, Some(&wren), &[claim], false).unwrap();
        assert_eq!(pass.done.len(), 1);
        let c = crate::chat::messages(&conn, &v).unwrap().iter().find_map(checks::of).unwrap();
        assert_eq!(c.actor_id.as_deref(), Some(wren.as_str()));
        assert_eq!((c.dc, c.die), (16, crate::chance::roll(&format!("{v}:check:0"), 20)));
    }
}
