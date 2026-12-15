//! Chance (D-160, D-176, split S4): the one seeded dice service. Every die in
//! Kyma comes from here, keyed by a string that names its place (a session,
//! which kind of roll, its number among them), so the same place always rolls
//! the same: rewinding and trying again never rerolls. What a die *means* (a
//! d20 with natural 20s, bands of success) is a mod's shape (`checks::Shape`).
//!
//! The keys are part of the save format: old sessions replay the same rolls
//! only while every key and the hash stay exactly as they are (pinned below).

use sha2::{Digest, Sha256};

/// A die of `sides` seeded by `key`: the first eight bytes of the key's
/// SHA-256, little-endian, modulo `sides`, plus one.
pub fn roll(key: &str, sides: u64) -> i32 {
    let h = Sha256::digest(key.as_bytes());
    (u64::from_le_bytes(h[..8].try_into().unwrap()) % sides) as i32 + 1
}

/// The key of a session's `n`th check (0-based, among the checks in the log).
pub fn check_key(session_id: &str, n: usize) -> String {
    format!("{session_id}:check:{n}")
}

/// The key of the resisting side's die in the contest that is check `n`.
pub fn contest_key(session_id: &str, n: usize) -> String {
    format!("{session_id}:contest:{n}")
}

/// The key of a session's `n`th combat line; `tag` keeps that line's other
/// dice apart (`dmg:0`, `rider`, `init:2`). No tag is the line's own die.
pub fn combat_key(session_id: &str, n: usize, tag: Option<&str>) -> String {
    match tag {
        Some(t) => format!("{session_id}:combat:{n}:{t}"),
        None => format!("{session_id}:combat:{n}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Old sessions must replay the same rolls: these numbers were rolled by
    /// the dice before the split (`checks::d20`, `rounds::seeded`) and may never change.
    #[test]
    fn seeds_are_byte_identical_to_before_the_split() {
        assert_eq!(roll(&check_key("s1", 0), 20), 12);
        assert_eq!(roll(&check_key("s1", 7), 20), 16);
        assert_eq!(roll(&contest_key("s1", 3), 20), 9);
        assert_eq!(roll(&combat_key("s1", 2, None), 20), 7);
        assert_eq!(roll(&combat_key("s1", 4, Some("dmg:1")), 8), 1);
        assert_eq!(roll(&combat_key("s1", 0, Some("rider")), 100), 61);
        assert_eq!(roll(&combat_key("s1", 1, Some("init:0")), 20), 6);
    }

    #[test]
    fn the_same_key_rolls_the_same() {
        assert_eq!(roll("s:combat:3", 20), roll("s:combat:3", 20));
        assert!((1..=6).contains(&roll("x", 6)));
    }
}
