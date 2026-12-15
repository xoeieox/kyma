//! Tracker types as data (Final VM Run slice 3). A tracker is a number the
//! engine keeps true so the story can lean on it: a kingdom's grain, how two
//! people stand with each other, how hungry someone is. Which trackers exist is
//! not Kyma's to fix: a pack or a bundle declares them (or the person makes
//! one in the app), each on a common type with a shape, an owner, who sees it,
//! and a one-line meaning the model is told.
//!
//! Three shapes cover what a number can mean:
//! - `number`: a value in a range (`min`..`max`), like popularity 0 to 100;
//! - `stock`: a count of a thing with units, never below 0, like building
//!   materials; an optional `max` is a capacity;
//! - `steps`: named levels, lowest first, like hostile, wary, neutral, warm,
//!   devoted. The value is the step's place in the list.
//!
//! Values are whole numbers throughout. This file owns the shapes, their
//! bounds, thresholds and links, and the packs' data; it knows no database.

use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

const BASE_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/trackers/base.json"));

/// The mod id, and the name of the pack it cannot run without.
pub const MOD_ID: &str = "trackers";
pub const BASE_NAME: &str = "trackers-base";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Number,
    Stock,
    Steps,
}

/// Who or what a tracker belongs to. `World` and `Party` have one of each, so
/// a claim names no owner; the others are named in the claim (`hunger@Mara`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Owner {
    Character,
    Pair,
    Faction,
    Place,
    World,
    Party,
}

impl Owner {
    pub fn single(self) -> bool {
        matches!(self, Owner::World | Owner::Party)
    }
    pub fn word(self) -> &'static str {
        match self {
            Owner::Character => "a character",
            Owner::Pair => "two people",
            Owner::Faction => "a faction",
            Owner::Place => "a place",
            Owner::World => "the world",
            Owner::Party => "the party",
        }
    }
}

/// Who sees a tracker. `Player`: in the session's strip, and told to the
/// model. `Gm`: in the GM's view and told to the model, but not in the strip.
/// `Hidden`: the engine's alone: the GM's view shows it; the model hears only
/// the lines its thresholds write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shown {
    Player,
    Gm,
    Hidden,
}

/// Who may change a tracker's value (Erah's default: all three of the first
/// kind via the gate; a GM-only tracker moves by rules or table authority).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mover {
    Model,
    Player,
    Rules,
}

/// A number, or a step's name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Level {
    N(i64),
    Word(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dir {
    /// Fires when the value reaches `at` from below.
    #[default]
    Up,
    /// Fires when the value falls to `at` from above.
    Down,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Threshold {
    pub at: Level,
    #[serde(default)]
    pub dir: Dir,
    /// What the tracker is called while this holds ("on edge").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// The frame line the story hears when it is crossed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub line: String,
}

/// A value that moves by itself: every `every` of the player's turns, by `by`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Drift {
    pub every: u32,
    pub by: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackerType {
    pub id: String,
    pub label: String,
    pub shape: Shape,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Level>,
    /// Units for a stock ("loads", "coin").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// The levels of a `steps` tracker, lowest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    pub owner: Owner,
    pub shown: Shown,
    /// What its values mean here: the line the model is told.
    pub meaning: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thresholds: Vec<Threshold>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drift: Option<Drift>,
    /// Who may move it; left out: model, player and rules, or rules alone for a Gm or Hidden tracker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movers: Option<Vec<Mover>>,
}

/// A push or a pull: when `from` moves by some amount, `to` moves by that
/// amount times `factor` (rounded to a whole number), after the commit and
/// recorded as a caused change. "Taxes up, treasury up 2 for 1, popularity
/// down" is two links.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub from: String,
    pub to: String,
    pub factor: f64,
    /// Which way `from` must move for this to fire: up, down or both.
    #[serde(default = "both")]
    pub when: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

fn both() -> String {
    "both".into()
}

/// A starting value other than the type's own. `owner` empty: the single
/// owner of a world or party tracker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Start {
    pub tracker: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub owner: String,
    pub value: Level,
}

/// One pack's tracker data.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Data {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub provenance: String,
    #[serde(default)]
    pub extends: Option<String>,
    #[serde(default)]
    pub types: Vec<TrackerType>,
    #[serde(default)]
    pub links: Vec<Link>,
    #[serde(default)]
    pub starts: Vec<Start>,
}

impl TrackerType {
    pub fn lo(&self) -> i64 {
        match self.shape {
            Shape::Number => self.min.unwrap_or(0),
            _ => 0,
        }
    }
    /// The highest value, if there is one (a stock may have none).
    pub fn hi(&self) -> Option<i64> {
        match self.shape {
            Shape::Number => Some(self.max.unwrap_or(100)),
            Shape::Stock => self.max,
            Shape::Steps => Some(self.steps.len() as i64 - 1),
        }
    }
    pub fn start_value(&self) -> i64 {
        self.start.as_ref().and_then(|l| self.level(l).ok()).unwrap_or(self.lo()).clamp(self.lo(), self.hi().unwrap_or(i64::MAX))
    }
    /// A level as a value: a number as it is, a step by name.
    pub fn level(&self, l: &Level) -> Result<i64, String> {
        match l {
            Level::N(n) if self.shape != Shape::Steps => Ok(*n),
            Level::N(n) => Err(format!("{} takes a level name ({}), not {n}.", self.label, self.steps.join(", "))),
            Level::Word(w) => self.parse(w),
        }
    }
    /// What a person or model wrote ("60", "wary") as a value.
    pub fn parse(&self, w: &str) -> Result<i64, String> {
        let w = w.trim();
        match self.shape {
            Shape::Steps => self
                .steps
                .iter()
                .position(|s| s.eq_ignore_ascii_case(w))
                .map(|i| i as i64)
                .ok_or_else(|| format!("{} has the levels {}; {w:?} isn't one.", self.label, self.steps.join(", "))),
            _ => w.parse::<i64>().map_err(|_| format!("{} takes a whole number, not {w:?}.", self.label)),
        }
    }
    /// A value in words: "60 of 100", "120 loads", "wary".
    pub fn show(&self, v: i64) -> String {
        match self.shape {
            Shape::Steps => self.steps.get(v as usize).cloned().unwrap_or_else(|| v.to_string()),
            Shape::Stock => format!("{v}{}", if self.unit.is_empty() { String::new() } else { format!(" {}", self.unit) }),
            Shape::Number => format!("{v} of {}", self.hi().unwrap_or(100)),
        }
    }
    /// A threshold's `at` as a value.
    pub fn at(&self, t: &Threshold) -> i64 {
        self.level(&t.at).unwrap_or(self.lo())
    }
    /// The thresholds a move from `from` to `to` crosses, in the order met.
    pub fn crossed(&self, from: i64, to: i64) -> Vec<&Threshold> {
        let mut out: Vec<(i64, &Threshold)> = self
            .thresholds
            .iter()
            .filter(|t| {
                let at = self.at(t);
                match t.dir {
                    Dir::Up => from < at && to >= at,
                    Dir::Down => from > at && to <= at,
                }
            })
            .map(|t| (self.at(t), t))
            .collect();
        out.sort_by_key(|(at, _)| if to >= from { *at } else { -*at });
        out.into_iter().map(|(_, t)| t).collect()
    }
    /// What it is called now: a step's name, else the nearest threshold that
    /// holds and has a label.
    pub fn band(&self, v: i64) -> Option<String> {
        if self.shape == Shape::Steps {
            return self.steps.get(v as usize).cloned();
        }
        self.thresholds
            .iter()
            .filter(|t| !t.label.is_empty())
            .filter(|t| match t.dir {
                Dir::Up => v >= self.at(t),
                Dir::Down => v <= self.at(t),
            })
            .min_by_key(|t| (v - self.at(t)).abs())
            .map(|t| t.label.clone())
    }
    /// Who may move it by a claim or a click.
    pub fn may(&self, who: Mover) -> bool {
        match &self.movers {
            Some(m) => m.contains(&who),
            None => who == Mover::Rules || self.shown == Shown::Player,
        }
    }
    /// Check a type a pack or the Create form wrote: the words of every
    /// refusal say what to fix.
    pub fn check(&self) -> Result<(), String> {
        let bad = |why: &str| Err(format!("Tracker {}: {why}", if self.id.is_empty() { "(no id)" } else { &self.id }));
        if self.id.is_empty() || !self.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') {
            return bad("the id is lowercase letters, digits, - and _.");
        }
        if self.label.trim().is_empty() {
            return bad("it needs a label.");
        }
        if self.meaning.trim().is_empty() {
            return bad("it needs a meaning line, so the model knows what its values mean here.");
        }
        match self.shape {
            Shape::Number => {
                let (lo, hi) = (self.lo(), self.hi().unwrap_or(100));
                if lo >= hi {
                    return bad("min must be below max.");
                }
            }
            Shape::Stock => {
                if self.min.is_some_and(|m| m != 0) {
                    return bad("a stock starts at 0 and can't go below it; leave min out.");
                }
                if self.max.is_some_and(|m| m < 1) {
                    return bad("a stock's max (its capacity) must be at least 1.");
                }
            }
            Shape::Steps => {
                if self.steps.len() < 2 {
                    return bad("steps needs at least two named levels.");
                }
                let mut seen = std::collections::BTreeSet::new();
                if !self.steps.iter().all(|s| !s.trim().is_empty() && seen.insert(s.to_lowercase())) {
                    return bad("each level needs its own name.");
                }
            }
        }
        if let Some(s) = &self.start {
            let v = self.level(s).map_err(|e| format!("Tracker {}: start: {e}", self.id))?;
            if v < self.lo() || self.hi().is_some_and(|h| v > h) {
                return bad("start is outside its range.");
            }
        }
        for t in &self.thresholds {
            if let Err(e) = self.level(&t.at) {
                return bad(&format!("a threshold's at: {e}"));
            }
        }
        if let Some(d) = &self.drift {
            if d.every == 0 || d.by == 0 {
                return bad("drift needs every >= 1 and a nonzero by.");
            }
        }
        Ok(())
    }
}

impl Data {
    pub fn parse(text: &str) -> Result<Data, String> {
        let d: Data = serde_json::from_str(text).map_err(|e| format!("not a trackers pack: {e}"))?;
        d.check()?;
        Ok(d)
    }
    /// Every type checks, and links and starts point at types that exist here.
    /// A link or start naming a type from the base pack (or another pack) is
    /// fine at load: `Registry::warnings` says so once everything is in.
    pub fn check(&self) -> Result<(), String> {
        let mut seen = std::collections::BTreeSet::new();
        for t in &self.types {
            t.check()?;
            if !seen.insert(t.id.clone()) {
                return Err(format!("Tracker {} is declared twice in one pack.", t.id));
            }
        }
        for l in &self.links {
            if !matches!(l.when.as_str(), "up" | "down" | "both") {
                return Err(format!("Link {} -> {}: when is up, down or both.", l.from, l.to));
            }
            if !l.factor.is_finite() || l.factor == 0.0 {
                return Err(format!("Link {} -> {}: factor needs a nonzero number.", l.from, l.to));
            }
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ loaded

/// The data in play: the base pack, then the packs the loader handed in.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    pub packs: Vec<Data>,
}

fn base() -> &'static Data {
    static B: OnceLock<Data> = OnceLock::new();
    B.get_or_init(|| Data::parse(BASE_JSON).expect("data/trackers/base.json is valid"))
}

fn overlays() -> &'static RwLock<Vec<Data>> {
    static O: OnceLock<RwLock<Vec<Data>>> = OnceLock::new();
    O.get_or_init(|| RwLock::new(Vec::new()))
}

pub fn clear_overlays() {
    if let Ok(mut o) = overlays().write() {
        o.clear();
    }
}

pub fn load_overlay(d: Data) {
    if let Ok(mut o) = overlays().write() {
        o.push(d);
    }
}

#[cfg(test)]
thread_local! {
    /// A test's own pack on top of the base, so tests never share the process-wide overlays.
    static TEST_PACK: std::cell::RefCell<Option<Vec<Data>>> = const { std::cell::RefCell::new(None) };
}

/// Everything loaded, base first.
pub fn loaded() -> Registry {
    let mut packs = vec![base().clone()];
    #[cfg(test)]
    if let Some(mine) = TEST_PACK.with(|t| t.borrow().clone()) {
        packs.extend(mine);
        return Registry { packs };
    }
    packs.extend(overlays().read().map(|o| o.clone()).unwrap_or_default());
    Registry { packs }
}

/// This test's packs, on top of the base (and nothing else).
#[cfg(test)]
pub fn use_packs(jsons: &[&str]) {
    let v = jsons.iter().map(|j| Data::parse(j).expect("a test pack is valid")).collect();
    TEST_PACK.with(|t| *t.borrow_mut() = Some(v));
}

impl Registry {
    /// A type by id: a later pack's declaration replaces an earlier one's.
    pub fn get(&self, id: &str) -> Option<&TrackerType> {
        self.packs.iter().rev().flat_map(|p| p.types.iter()).find(|t| t.id == id)
    }
    /// Every type, one per id, in the order first declared.
    pub fn types(&self) -> Vec<&TrackerType> {
        let mut ids: Vec<&str> = Vec::new();
        for t in self.packs.iter().flat_map(|p| p.types.iter()) {
            if !ids.contains(&t.id.as_str()) {
                ids.push(&t.id);
            }
        }
        ids.into_iter().filter_map(|i| self.get(i)).collect()
    }
    pub fn links(&self) -> Vec<&Link> {
        self.packs.iter().flat_map(|p| p.links.iter()).collect()
    }
    /// The starting value a pack sets for this owner of this tracker, else the type's own.
    pub fn start_of(&self, t: &TrackerType, owner: &str) -> i64 {
        self.packs
            .iter()
            .rev()
            .flat_map(|p| p.starts.iter())
            .find(|s| s.tracker == t.id && super::owner_key(t, &s.owner).is_ok_and(|(k, _)| k == owner))
            .and_then(|s| t.level(&s.value).ok())
            .map(|v| v.clamp(t.lo(), t.hi().unwrap_or(i64::MAX)))
            .unwrap_or_else(|| t.start_value())
    }
    /// What a pack leans on that isn't there: a link or start naming a type nobody declares.
    pub fn warnings(&self) -> Vec<String> {
        let mut w = Vec::new();
        for p in &self.packs {
            for l in &p.links {
                for id in [&l.from, &l.to] {
                    if self.get(id).is_none() {
                        w.push(format!("{}: a link names {id}, which no loaded pack declares.", p.name));
                    }
                }
            }
            for s in &p.starts {
                if self.get(&s.tracker).is_none() {
                    w.push(format!("{}: a starting value names {}, which no loaded pack declares.", p.name, s.tracker));
                }
            }
        }
        w
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ty(json: &str) -> TrackerType {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn the_base_pack_ships_erahs_six() {
        use_packs(&[]);
        let r = loaded();
        for id in ["relationship", "corruption", "agitation", "popularity", "hunger", "materials"] {
            assert!(r.get(id).is_some(), "{id} is a default");
        }
        assert_eq!(r.get("relationship").unwrap().shape, Shape::Steps);
        assert_eq!(r.get("materials").unwrap().shape, Shape::Stock);
        assert!(r.warnings().is_empty());
    }

    #[test]
    fn shapes_have_their_bounds() {
        use_packs(&[]);
        let r = loaded();
        let pop = r.get("popularity").unwrap();
        assert_eq!((pop.lo(), pop.hi(), pop.start_value()), (0, Some(100), 50));
        let mat = r.get("materials").unwrap();
        assert_eq!((mat.lo(), mat.hi(), mat.start_value()), (0, None, 0));
        let rel = r.get("relationship").unwrap();
        assert_eq!((rel.lo(), rel.hi(), rel.start_value()), (0, Some(4), 2));
        assert_eq!(rel.show(1), "wary");
        assert_eq!(rel.parse("Warm").unwrap(), 3);
        assert!(rel.parse("friendly").is_err());
        assert!(rel.level(&Level::N(3)).is_err(), "a steps tracker takes names");
        assert_eq!(mat.show(12), "12 loads");
        assert_eq!(pop.show(35), "35 of 100");
    }

    #[test]
    fn thresholds_fire_on_the_way_they_face() {
        use_packs(&[]);
        let r = loaded();
        let pop = r.get("popularity").unwrap();
        assert!(pop.crossed(30, 25).is_empty());
        let down = pop.crossed(25, 20);
        assert_eq!(down.len(), 1, "falling to 20 crosses the down threshold");
        assert!(pop.crossed(20, 15).is_empty(), "already below it");
        assert_eq!(pop.crossed(70, 85).len(), 1);
        assert!(pop.crossed(85, 70).is_empty(), "the up threshold doesn't fire going down");
        assert_eq!(pop.band(10).as_deref(), Some("resented"));
        assert_eq!(pop.band(90).as_deref(), Some("adored"));
        assert_eq!(pop.band(50), None);
        assert_eq!(r.get("hunger").unwrap().band(3).as_deref(), Some("ravenous"));
    }

    #[test]
    fn a_bad_type_says_what_to_fix() {
        let e = |j: &str| ty(j).check().unwrap_err();
        assert!(e(r#"{"id":"Bad Id","label":"x","shape":"number","owner":"world","shown":"player","meaning":"m"}"#).contains("lowercase"));
        assert!(e(r#"{"id":"a","label":"x","shape":"number","min":5,"max":5,"owner":"world","shown":"player","meaning":"m"}"#).contains("min must be below max"));
        assert!(e(r#"{"id":"a","label":"x","shape":"stock","min":-3,"owner":"world","shown":"player","meaning":"m"}"#).contains("can't go below"));
        assert!(e(r#"{"id":"a","label":"x","shape":"steps","steps":["one"],"owner":"pair","shown":"player","meaning":"m"}"#).contains("two named levels"));
        assert!(e(r#"{"id":"a","label":"x","shape":"number","owner":"world","shown":"player","meaning":""}"#).contains("meaning"));
        assert!(e(r#"{"id":"a","label":"x","shape":"number","start":500,"owner":"world","shown":"player","meaning":"m"}"#).contains("outside its range"));
        assert!(Data::parse(r#"{"name":"p","types":[{"id":"a","label":"A","shape":"number","owner":"world","shown":"player","meaning":"m"}],"links":[{"from":"a","to":"b","factor":0}]}"#).is_err());
    }

    #[test]
    fn movers_default_by_who_sees_it() {
        use_packs(&[]);
        let r = loaded();
        let pop = r.get("popularity").unwrap();
        assert!(pop.may(Mover::Model) && pop.may(Mover::Player) && pop.may(Mover::Rules));
        let gm = ty(r#"{"id":"secret","label":"Secret","shape":"number","owner":"world","shown":"gm","meaning":"m"}"#);
        assert!(gm.may(Mover::Rules) && !gm.may(Mover::Model) && !gm.may(Mover::Player), "a GM-only tracker moves by rules alone");
        let hidden = ty(r#"{"id":"h","label":"H","shape":"number","owner":"world","shown":"hidden","meaning":"m"}"#);
        assert!(hidden.may(Mover::Rules) && !hidden.may(Mover::Player));
        let custom = ty(r#"{"id":"c","label":"C","shape":"number","owner":"world","shown":"gm","meaning":"m","movers":["player"]}"#);
        assert!(custom.may(Mover::Player) && !custom.may(Mover::Rules), "movers is the pack's own say");
    }
}
