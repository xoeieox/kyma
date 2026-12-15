//! The combat mod's extension points (D-175): what another mod that needs
//! combat may add to a fight. Combat never names those mods; the host hands
//! it the list (`crate::mods::FIGHT` for the Kyma app), as it hands the
//! engine its mods.
//!
//! - `fight.start`: a fight began, with newcomers who weren't in the scene.
//! - `fight.edge`: what the mod adds to an attack roll, per attacker and target.
//! - `fight.after`: a fight line was settled; the mod moves its own state.
//! - `fight.gear`: moves a fighter can't use now (a weapon move, weapon out of hand).
//! - `fight.bleed`: at a round's end, who loses HP to an open wound.
//! - `fight.where`: where a blow that hurt landed on the target (D-291), before
//!   the line is written, so the narrator hears it.

use rusqlite::Connection;

use super::{Event, Hit, State};

pub trait Link: Sync {
    fn id(&self) -> &'static str;
    /// `fight.start`: the fight's first line is `line_id`; `newcomers` are
    /// the summoned fighters, `(id, name)`.
    fn started(&self, _conn: &Connection, _session_id: &str, _line_id: &str, _newcomers: &[(String, String)]) -> Result<(), String> {
        Ok(())
    }
    /// `fight.edge`: `(attacker, target, edge)` for every pair it has a say in.
    fn edges(&self, _conn: &Connection, _session_id: &str, _fight: &State, _player: &str) -> Vec<(String, String, i32)> {
        Vec::new()
    }
    /// `fight.gear`: `(fighter, move, why)` for every move it says can't be used now.
    fn barred(&self, _conn: &Connection, _session_id: &str, _fight: &State, _player: &str) -> Vec<(String, String, String)> {
        Vec::new()
    }
    /// `fight.where`: where the hurtful blow `ev` landed on its target, if this
    /// mod says. `n` is the fight's next die, for a roll that must not change on a replay.
    fn locate(&self, _conn: &Connection, _session_id: &str, _fight: &State, _ev: &Event, _n: usize, _player: &str) -> Option<Hit> {
        None
    }
    /// `fight.bleed`: at a round's end, who is losing HP to an open wound:
    /// `(fighter, hp, where)`.
    fn bleeding(&self, _conn: &Connection, _session_id: &str, _fight: &State, _player: &str) -> Vec<(String, i32, String)> {
        Vec::new()
    }
    /// `fight.after`: `ev` was settled as `line_id`, from `before`. Rows it
    /// writes should hang off `line_id`, so rewinding the fight folds them
    /// back. Answers what changed, in words.
    fn after(&self, _conn: &Connection, _session_id: &str, _line_id: &str, _before: &State, _ev: &Event, _player: &str) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
}

/// Every link's edges, for `State::edges`.
pub fn edges(links: &[&dyn Link], conn: &Connection, session_id: &str, fight: &State, player: &str) -> Vec<(String, String, i32)> {
    links.iter().flat_map(|l| l.edges(conn, session_id, fight, player)).collect()
}

/// The first link that places a blow.
pub fn locate(links: &[&dyn Link], conn: &Connection, session_id: &str, fight: &State, ev: &Event, n: usize, player: &str) -> Option<Hit> {
    links.iter().find_map(|l| l.locate(conn, session_id, fight, ev, n, player))
}

/// Every link's bleeders, for a round's end.
pub fn bleeding(links: &[&dyn Link], conn: &Connection, session_id: &str, fight: &State, player: &str) -> Vec<(String, i32, String)> {
    links.iter().flat_map(|l| l.bleeding(conn, session_id, fight, player)).collect()
}

/// Every link's barred moves, for `State::barred`.
pub fn barred(links: &[&dyn Link], conn: &Connection, session_id: &str, fight: &State, player: &str) -> Vec<(String, String, String)> {
    links.iter().flat_map(|l| l.barred(conn, session_id, fight, player)).collect()
}

pub fn started(links: &[&dyn Link], conn: &Connection, session_id: &str, line_id: &str, newcomers: &[(String, String)]) -> Result<(), String> {
    links.iter().try_for_each(|l| l.started(conn, session_id, line_id, newcomers))
}

/// Each link after a settled line. A link that fails is logged, never the fight's failure.
pub fn after(links: &[&dyn Link], conn: &Connection, session_id: &str, line_id: &str, before: &State, ev: &Event, player: &str) {
    for l in links {
        if let Err(e) = l.after(conn, session_id, line_id, before, ev, player) {
            log::warn!("[{}] {session_id}: fight link: {e}", l.id());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Plus(i32);
    impl Link for Plus {
        fn id(&self) -> &'static str {
            "plus"
        }
        fn edges(&self, _: &Connection, _: &str, _: &State, _: &str) -> Vec<(String, String, i32)> {
            vec![("a".into(), "b".into(), self.0)]
        }
    }

    #[test]
    fn every_links_edge_adds_up_on_the_roll() {
        let conn = Connection::open_in_memory().unwrap();
        let mut st = State { edges: edges(&[&Plus(2), &Plus(-1)], &conn, "s", &State::default(), "pc"), ..State::default() };
        assert_eq!(super::super::edge_of(&st, "a", "b"), 1);
        st.edges.clear();
        assert_eq!(super::super::edge_of(&st, "a", "b"), 0, "no link, no edge");
    }
}
