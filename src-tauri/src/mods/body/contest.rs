//! Contests (Lab follow-up item 1, Erah 10-23). Outside a fight the player's
//! words may move someone else's body, unless that someone could resist: then
//! the engine rolls an opposed d20 and the winner's way stands. It is not a
//! fight. It settles this one thing, and a guard who slips the grab may still
//! not want to fight. Someone asleep, yielding, tied or pinned can't resist,
//! so it simply happens. Intimate contact is never settled by dice.

use super::rules::PC;
use super::state::{Event, Kind, State};

/// What a claim from the player's words needs before it stands.
#[derive(Debug, PartialEq)]
pub enum Call {
    /// Nobody here could resist it: it happens.
    Free,
    /// This body could resist: roll for it.
    Contest(String),
    /// Whether someone resists is theirs to say (or the GM's), not the player's.
    NotYours(String),
}

/// Could this body resist being moved right now.
pub fn could_resist(s: &State, id: &str) -> bool {
    let Some(b) = s.body(id) else { return false };
    b.will.is_none() && s.pinned_by(id).is_none() && !s.ties.iter().any(|t| t.what.to == id)
}

/// The call on one judged claim from the player's words, by what it would do.
pub fn call(s: &State, actor: &str, events: &[Event]) -> Call {
    let intimate = events.iter().any(|e| matches!(e, Event::Touch { contact } if contact.gated.is_some() || contact.kind == Kind::Inside));
    let mut target = None;
    for e in events {
        match e {
            Event::Will { id, .. } if id != PC => return Call::NotYours(id.clone()),
            _ if intimate => {}
            Event::Touch { contact: c } if c.from == PC && c.to != PC && s.body(&c.to).is_some() && (c.kind == Kind::Holds || c.pin) => target = target.or(Some(c.to.clone())),
            Event::Attach { tie } => {
                for end in [&tie.what, &tie.to] {
                    if end.to != PC && s.body(&end.to).is_some() {
                        target = target.or(Some(end.to.clone()));
                    }
                }
            }
            _ => {}
        }
    }
    // A claim that moves someone else's own body ("I sit him down").
    if actor != PC && !intimate && !events.is_empty() {
        target = target.or(Some(actor.to_string()));
    }
    match target {
        Some(t) if could_resist(s, &t) => Call::Contest(t),
        _ => Call::Free,
    }
}
