//! Table rules: the switches a mod declares and a session sets. A mod lists
//! its rules in data (`RuleDef`: id, options, default); a pack or the app
//! offers presets (`Preset`: several rules set together, like "Grounded duel").
//! A rule's value comes from the most specific layer that set it:
//!
//!   default → app → bundle → world → preset or the session's own choice
//!
//! (the layers beneath the session live in `engine::registry`, which every
//! rule is also declared in, so Settings can set a rule for the whole app or a
//! world and a session of it reads that, with the source)
//!
//! The engine records where each value came from, so the screen can say "wounds:
//! fantasy (preset Fantasy wounds)" and a preset that overrides something the
//! person already chose lists it as a change instead of doing it silently. Mods
//! read a rule through its value, never the preset that set it, so a pack
//! like the duel is only a set of values on the same core.
//!
//! The session's value is stored in the engine's own settings as
//! `set.session.<session>.<rule>` (earlier builds wrote `rule.<session>.<rule>`,
//! which still reads).

use rusqlite::Connection;
use serde::Serialize;

use super::settings;

/// One switch a mod declares.
#[derive(Debug, Clone, Copy)]
pub struct RuleDef {
    /// `<mod>.<name>`, e.g. `combat.wounds`.
    pub id: &'static str,
    pub label: &'static str,
    pub options: &'static [&'static str],
    pub default: &'static str,
}

/// Several rules set together by a pack or the app.
#[derive(Debug, Clone, Copy)]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub sets: &'static [(&'static str, &'static str)],
}

/// A rule's value for a session, and where it came from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Resolved {
    pub id: String,
    pub label: String,
    pub options: Vec<String>,
    pub value: String,
    /// `default`, `app`, `bundle:<id>`, `world:<id>`, `preset:<id>` or `session`.
    pub source: String,
}

/// What applying a preset changed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    pub rule: String,
    pub from: String,
    pub to: String,
    /// Where the value it replaced came from, when that was a choice (a session pick or another preset).
    pub replaced: Option<String>,
}

fn key(session_id: &str, rule: &str) -> String {
    format!("set.session.{session_id}.{rule}")
}

fn legacy_key(session_id: &str, rule: &str) -> String {
    format!("rule.{session_id}.{rule}")
}

fn parse(raw: String) -> Option<(String, String)> {
    raw.split_once('\t').map(|(v, s)| (v.to_string(), s.to_string()))
}

/// The session's own value. A row under the new key, even a cleared one, wins over the earlier key.
fn stored(conn: &Connection, session_id: &str, rule: &str) -> Option<(String, String)> {
    match settings::get(conn, &key(session_id, rule)) {
        Some(raw) => parse(raw),
        None => settings::get(conn, &legacy_key(session_id, rule)).and_then(parse),
    }
}

fn def<'a>(defs: &'a [RuleDef], rule: &str) -> Result<&'a RuleDef, String> {
    defs.iter().find(|d| d.id == rule).ok_or_else(|| format!("There's no table rule called {rule}."))
}

/// The rule's value and where it came from. A stored value the rule no longer offers falls back to the default.
pub fn resolve(conn: &Connection, defs: &[RuleDef], session_id: &str, rule: &str) -> Result<Resolved, String> {
    let d = def(defs, rule)?;
    let own = stored(conn, session_id, rule).filter(|(v, _)| d.options.contains(&v.as_str()));
    let (value, source) = match own {
        Some(x) => x,
        // Beneath the session: the world, a bundle, the app (registry), else the rule's default.
        None => {
            let sd = super::registry::from_rule(d.id, d.label, d.options, d.default);
            let ctx = super::registry::Ctx::of_session(conn, session_id);
            super::registry::below_session(conn, &sd, &ctx).filter(|(v, _)| d.options.contains(&v.as_str())).unwrap_or_else(|| (d.default.to_string(), "default".to_string()))
        }
    };
    Ok(Resolved { id: d.id.into(), label: d.label.into(), options: d.options.iter().map(|o| o.to_string()).collect(), value, source })
}

/// Just the value; an undeclared rule reads as empty so a mod never fails on it.
pub fn value(conn: &Connection, defs: &[RuleDef], session_id: &str, rule: &str) -> String {
    resolve(conn, defs, session_id, rule).map(|r| r.value).unwrap_or_default()
}

/// Every declared rule for a session.
pub fn all(conn: &Connection, defs: &[RuleDef], session_id: &str) -> Vec<Resolved> {
    defs.iter().filter_map(|d| resolve(conn, defs, session_id, d.id).ok()).collect()
}

/// The session's own choice for one rule.
pub fn set(conn: &Connection, defs: &[RuleDef], session_id: &str, rule: &str, value: &str) -> Result<Resolved, String> {
    write(conn, defs, session_id, rule, value, "session")?;
    resolve(conn, defs, session_id, rule)
}

/// Back to whatever the layers beneath it say (the default; a preset is not remembered underneath).
pub fn clear(conn: &Connection, defs: &[RuleDef], session_id: &str, rule: &str) -> Result<Resolved, String> {
    def(defs, rule)?;
    settings::set(conn, &key(session_id, rule), "")?;
    settings::set(conn, &legacy_key(session_id, rule), "")?;
    resolve(conn, defs, session_id, rule)
}

fn write(conn: &Connection, defs: &[RuleDef], session_id: &str, rule: &str, value: &str, source: &str) -> Result<(), String> {
    let d = def(defs, rule)?;
    if !d.options.contains(&value) {
        return Err(format!("{} can be {}, not {value}.", d.label, d.options.join(", ")));
    }
    settings::set(conn, &key(session_id, rule), &format!("{value}\t{source}"))
}

/// Apply a preset: each rule it sets takes the preset's value, recording the
/// preset as the source. What it replaced is returned, so a person's own pick
/// (or another preset's) is shown, never lost without a word. A rule the preset
/// names that no loaded mod declares is skipped, not an error: a pack may
/// outlive the mod it was written for.
pub fn apply(conn: &Connection, defs: &[RuleDef], presets: &[Preset], session_id: &str, preset: &str) -> Result<Vec<Change>, String> {
    let p = presets.iter().find(|p| p.id == preset).ok_or_else(|| format!("There's no preset called {preset}."))?;
    let mut out = Vec::new();
    for (rule, to) in p.sets {
        if def(defs, rule).is_err() {
            continue;
        }
        let before = resolve(conn, defs, session_id, rule)?;
        write(conn, defs, session_id, rule, to, &format!("preset:{}", p.id))?;
        if before.value != *to {
            out.push(Change { rule: rule.to_string(), from: before.value, to: to.to_string(), replaced: (before.source != "default").then_some(before.source) });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFS: &[RuleDef] = &[
        RuleDef { id: "combat.wounds", label: "Wounds", options: &["off", "fantasy"], default: "off" },
        RuleDef { id: "combat.carry_over", label: "Health carries over", options: &["on", "off"], default: "on" },
    ];
    const PRESETS: &[Preset] = &[
        Preset { id: "fantasy-wounds", label: "Fantasy wounds", sets: &[("combat.wounds", "fantasy")] },
        Preset { id: "clean", label: "Clean slate", sets: &[("combat.wounds", "off"), ("combat.carry_over", "off"), ("gone.rule", "x")] },
    ];

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&c).unwrap();
        c
    }

    #[test]
    fn a_rule_reads_its_default_until_a_layer_sets_it() {
        let c = conn();
        let r = resolve(&c, DEFS, "s1", "combat.wounds").unwrap();
        assert_eq!((r.value.as_str(), r.source.as_str()), ("off", "default"));
        set(&c, DEFS, "s1", "combat.wounds", "fantasy").unwrap();
        assert_eq!(value(&c, DEFS, "s1", "combat.wounds"), "fantasy");
        assert_eq!(value(&c, DEFS, "s2", "combat.wounds"), "off", "another session is untouched");
        assert!(set(&c, DEFS, "s1", "combat.wounds", "brutal").is_err(), "only declared options");
        assert!(set(&c, DEFS, "s1", "nope", "x").is_err());
        let r = clear(&c, DEFS, "s1", "combat.wounds").unwrap();
        assert_eq!((r.value.as_str(), r.source.as_str()), ("off", "default"));
    }

    #[test]
    fn a_preset_sets_several_and_says_what_it_replaced() {
        let c = conn();
        let changed = apply(&c, DEFS, PRESETS, "s1", "fantasy-wounds").unwrap();
        assert_eq!(changed, vec![Change { rule: "combat.wounds".into(), from: "off".into(), to: "fantasy".into(), replaced: None }]);
        assert_eq!(resolve(&c, DEFS, "s1", "combat.wounds").unwrap().source, "preset:fantasy-wounds");
        // A person's own pick, then a preset over it: the change names what it replaced.
        set(&c, DEFS, "s1", "combat.carry_over", "off").unwrap();
        let changed = apply(&c, DEFS, PRESETS, "s1", "clean").unwrap();
        assert_eq!(changed.len(), 1, "carry-over was already off; the unknown rule is skipped");
        assert_eq!(changed[0].replaced.as_deref(), Some("preset:fantasy-wounds"));
        // The session adjusts one switch on top of a preset.
        apply(&c, DEFS, PRESETS, "s1", "fantasy-wounds").unwrap();
        set(&c, DEFS, "s1", "combat.wounds", "off").unwrap();
        assert_eq!(resolve(&c, DEFS, "s1", "combat.wounds").unwrap().source, "session");
        assert!(apply(&c, DEFS, PRESETS, "s1", "missing").is_err());
    }

    #[test]
    fn a_rule_follows_the_app_then_the_world_and_the_session_wins() {
        use crate::registry::{self, Scope};
        let c = conn();
        c.execute("INSERT INTO world (id, name, body_json, created_at, updated_at) VALUES ('w1','Ambrel','{}','n','n')", []).unwrap();
        c.execute("INSERT INTO world_binding (session_id, world_id, version_seq, bound_at) VALUES ('s1','w1',1,'n')", []).unwrap();
        let wounds = registry::from_rule("combat.wounds", "Wounds", &["off", "fantasy"], "off");
        registry::set(&c, &wounds, Scope::App, "", Some("fantasy"), "session").unwrap();
        let r = resolve(&c, DEFS, "s1", "combat.wounds").unwrap();
        assert_eq!((r.value.as_str(), r.source.as_str()), ("fantasy", "app"));
        registry::set(&c, &wounds, Scope::World, "w1", Some("off"), "session").unwrap();
        let r = resolve(&c, DEFS, "s1", "combat.wounds").unwrap();
        assert_eq!(r.source, "world:w1", "the session is in w1: {r:?}");
        assert_eq!(value(&c, DEFS, "s2", "combat.wounds"), "fantasy", "a session in no world reads the app");
        set(&c, DEFS, "s1", "combat.wounds", "fantasy").unwrap();
        assert_eq!(resolve(&c, DEFS, "s1", "combat.wounds").unwrap().source, "session");
        clear(&c, DEFS, "s1", "combat.wounds").unwrap();
        assert_eq!(resolve(&c, DEFS, "s1", "combat.wounds").unwrap().source, "world:w1", "clearing returns to the world");
        // A row written by an earlier build still reads as the session's own choice.
        crate::engine::settings::set(&c, "rule.s3.combat.wounds", "fantasy\tsession").unwrap();
        assert_eq!(resolve(&c, DEFS, "s3", "combat.wounds").unwrap().source, "session");
    }
}
