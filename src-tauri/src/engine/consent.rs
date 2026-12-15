//! Consent in play and in fights (D-065, D-039): what the people in a session
//! hold to, in one place. Consent always applies. A character's *Won't do*
//! keeps them out of it, as doer and as target; a *Never goes* is a line no
//! scene in the session crosses, so the session shows the union before a fight
//! and the cast is told it. Nothing here is the model's call: the lists come
//! from the cards, and the fight refuses a described action that crosses them.

use rusqlite::Connection;
use serde::Serialize;

use crate::chat;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Holds {
    pub id: String,
    pub name: String,
    /// False means "No consent declared": nothing is known, and the table is told so.
    pub declared: bool,
    pub wont_do: Vec<String>,
    pub never_goes: Vec<String>,
}

/// Everyone in the session who has a card: the cast, and the player's own
/// character if they play one.
pub fn of_session(conn: &Connection, session_id: &str) -> Result<Vec<Holds>, String> {
    let mut ids: Vec<String> = chat::get_session(conn, session_id)?.pc.map(|p| p.id).into_iter().collect();
    ids.extend(chat::cast_cards(conn, session_id)?.into_iter().map(|c| c.id));
    of_ids(conn, &ids)
}

/// The same for characters picked on the roster, before any session exists, so
/// the walls are known before time is invested (D-065).
pub fn of_ids(conn: &Connection, ids: &[String]) -> Result<Vec<Holds>, String> {
    let mut out = Vec::new();
    for id in ids {
        if let Some(c) = chat::card(conn, id)? {
            let (declared, wont_do, never_goes) = crate::create::limits_phrases(conn, &c.id);
            out.push(Holds { id: c.id, name: c.name, declared, wont_do, never_goes });
        }
    }
    Ok(out)
}

/// Lines nobody in the session crosses (every *Never goes*, once each).
pub fn lines(holds: &[Holds]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for h in holds {
        for p in &h.never_goes {
            if !out.iter().any(|o| o.eq_ignore_ascii_case(p)) {
                out.push(p.clone());
            }
        }
    }
    out
}

pub fn any(holds: &[Holds]) -> bool {
    holds.iter().any(|h| !h.wont_do.is_empty() || !h.never_goes.is_empty())
}

/// Told to the cast in every turn: short, concrete, and about the table.
pub fn lane(holds: &[Holds]) -> String {
    if !any(holds) {
        return String::new();
    }
    let mut s = String::from("\n\nConsent at this table (always applies, in a fight too):");
    let l = lines(holds);
    if !l.is_empty() {
        s.push_str(&format!(" nothing in this session goes to: {}. Don't write it, hint at it, or let a fight turn that way.", l.join("; ")));
    }
    for h in holds.iter().filter(|h| !h.wont_do.is_empty()) {
        s.push_str(&format!(" {} won't do, or have done to them: {}.", h.name, h.wont_do.join("; ")));
    }
    s.push_str(" When a fight is rough, keep the voicing inside this; make the result felt without the part that crosses it.");
    s
}

/// The same limits as one block for a judge that checks a described action.
pub fn for_judge(holds: &[Holds]) -> String {
    let mut parts: Vec<String> = lines(holds).into_iter().map(|p| format!("nobody: {p}")).collect();
    for h in holds {
        for p in &h.wont_do {
            parts.push(format!("{}: {p}", h.name));
        }
    }
    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(name: &str, wont: &[&str], never: &[&str]) -> Holds {
        Holds { id: name.into(), name: name.into(), declared: true, wont_do: wont.iter().map(|s| s.to_string()).collect(), never_goes: never.iter().map(|s| s.to_string()).collect() }
    }

    #[test]
    fn the_session_lines_are_the_union_and_the_lane_names_who_holds_what() {
        let hs = vec![h("Maud", &["gore on her"], &["graphic gore"]), h("Kit", &[], &["Graphic gore", "torture"]), h("Bo", &[], &[])];
        assert_eq!(lines(&hs), ["graphic gore", "torture"]);
        let lane = lane(&hs);
        assert!(lane.contains("graphic gore; torture") && lane.contains("Maud won't do, or have done to them: gore on her"));
        assert!(!lane.contains("Bo won't"));
        assert_eq!(lane_of_none(), "");
        assert!(for_judge(&hs).contains("Maud: gore on her") && for_judge(&hs).contains("nobody: torture"));
    }

    fn lane_of_none() -> String {
        lane(&[h("A", &[], &[])])
    }
}
