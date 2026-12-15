//! Powers as data (Final VM Run slice 5). Kyma does not hard-code a magic
//! system: this mod gives the building blocks and packs bring the systems.
//!
//! - An **ability** is something a character can do: a skill, a spell, an art,
//!   a technique, a miracle. It names what it **needs** (a tracker's value, a
//!   free hand, a voice, an item, a place), what it **costs** (a spend from a
//!   tracker, or a step on one), its **effect** as claims the other mods
//!   already judge, its **limits** (per scene, per rest) and a **meaning** line
//!   the model is told.
//! - A **skill** is a rated ability: a rank checked with the core d20 chance
//!   (D-160), the rank as the modifier.
//! - **Growth rules** say when a rank rises (or falls): by use, training, a
//!   milestone, a reward, or a loss. The same table runs the other way for
//!   unlearning.
//!
//! This file owns the shapes and their checks; it knows no database.

use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

pub const MOD_ID: &str = "powers";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Skill,
    Spell,
    Art,
    Technique,
    Miracle,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Skill => "skill",
            Kind::Spell => "spell",
            Kind::Art => "art",
            Kind::Technique => "technique",
            Kind::Miracle => "miracle",
        }
    }
}

/// One thing an ability needs. Exactly one field is set.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Need {
    /// A tracker that must stand at least at `min` (a number, or a step's name) for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<String>,
    /// At least this many free hands (none held, none bound).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hands: Option<u32>,
    /// A voice: nothing over the mouth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<bool>,
    /// An item held or worn, found by a word in its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// A place: a word the scene's place must contain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// What to say when this isn't met, in place of the standard words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub say: String,
}

/// What using an ability takes: a spend from a stock, or a step on a number or
/// named levels (corruption +1).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    pub tracker: String,
    /// Whose it is, for a tracker with an owner: `{actor}` (the default for a
    /// character's), `{target}`, or a name. Left out: the user for a character's tracker.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub owner: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raise: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lower: Option<i64>,
}

impl Cost {
    /// The tracker verb and amount.
    pub fn verb(&self) -> (&'static str, i64) {
        match (self.spend, self.raise, self.lower) {
            (Some(n), _, _) => ("spend", n),
            (_, Some(n), _) => ("raise", n),
            (_, _, Some(n)) => ("lower", n),
            _ => ("spend", 0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Per {
    Scene,
    Rest,
}

impl Per {
    pub fn word(self) -> &'static str {
        match self {
            Per::Scene => "scene",
            Per::Rest => "rest",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    pub per: Per,
    pub uses: u32,
}

/// A skill's rank: whole numbers up to `max`, optionally with names (rank 1 is the first name).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rating {
    #[serde(default = "five")]
    pub max: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
}

fn five() -> i64 {
    5
}

impl Rating {
    pub fn top(&self) -> i64 {
        if self.steps.is_empty() {
            self.max
        } else {
            self.steps.len() as i64
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ability {
    pub id: String,
    pub label: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<Need>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cost: Vec<Cost>,
    /// Claims other mods judge, written with `{actor}` and `{target}`:
    /// `{actor}: lower(hunger@{target}, 1)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effect: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<Limit>,
    /// Rated: a rank, and a d20 check when used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<Rating>,
    /// The number a use of a rated ability must beat; a claim's `dc=` replaces it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dc: Option<i32>,
    /// The line the model is told.
    pub meaning: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Use,
    Training,
    Milestone,
    Reward,
    Loss,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Source::Use => "use",
            Source::Training => "training",
            Source::Milestone => "milestone",
            Source::Reward => "reward",
            Source::Loss => "loss",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum When {
    #[default]
    Any,
    Success,
    Failure,
    Danger,
}

impl When {
    pub fn word(self) -> &'static str {
        match self {
            When::Any => "any",
            When::Success => "a success",
            When::Failure => "a failure",
            When::Danger => "danger",
        }
    }
}

/// When a rank moves: `count` qualifying events move the ability by `step`
/// (negative for a loss). A rule fires once for each `count`, then starts over.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Growth {
    pub ability: String,
    pub on: Source,
    #[serde(default)]
    pub when: When,
    #[serde(default = "one_u32")]
    pub count: u32,
    #[serde(default = "one_i64")]
    pub step: i64,
    /// For a milestone: the milestone's name. Left out: any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Teaches the ability to someone who doesn't know it yet (rank 1), then raises it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub teaches: bool,
    /// A line for the history ("the blade starts to feel like part of the hand").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

fn one_u32() -> u32 {
    1
}
fn one_i64() -> i64 {
    1
}

impl Growth {
    /// A stable name for the rule, so progress keeps its place between packs.
    pub fn id(&self) -> String {
        format!("{}:{}:{}:{}", self.ability, self.on.word(), if self.when == When::Any { "any" } else { self.when.word() }, if self.label.is_empty() { "-" } else { &self.label })
    }
}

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
    pub abilities: Vec<Ability>,
    #[serde(default)]
    pub growth: Vec<Growth>,
}

impl Ability {
    pub fn rated(&self) -> bool {
        self.rating.is_some()
    }
    /// The highest rank (1 for an ability with no rating: known or not).
    pub fn top(&self) -> i64 {
        self.rating.as_ref().map(|r| r.top()).unwrap_or(1)
    }
    /// A rank in words: a step's name, or the number.
    pub fn rank_word(&self, rank: i64) -> String {
        match &self.rating {
            Some(r) if rank >= 1 && (rank as usize) <= r.steps.len() => r.steps[rank as usize - 1].clone(),
            Some(_) => format!("rank {rank}"),
            None => String::new(),
        }
    }
    pub fn check(&self) -> Result<(), String> {
        let bad = |why: &str| Err(format!("Ability {}: {why}", if self.id.is_empty() { "(no id)" } else { &self.id }));
        if self.id.is_empty() || !self.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') {
            return bad("the id is lowercase letters, digits, - and _.");
        }
        if self.label.trim().is_empty() {
            return bad("it needs a label.");
        }
        if self.meaning.trim().is_empty() {
            return bad("it needs a meaning line, so the model knows what it is.");
        }
        if self.kind == Kind::Skill && self.rating.is_none() {
            return bad("a skill is rated: give it a rating (max, or named steps).");
        }
        if let Some(r) = &self.rating {
            if r.top() < 1 {
                return bad("a rating needs at least rank 1.");
            }
        }
        for n in &self.needs {
            let set = [n.tracker.is_some(), n.hands.is_some(), n.voice.is_some(), n.item.is_some(), n.place.is_some()].iter().filter(|b| **b).count();
            if set != 1 {
                return bad("each need names exactly one thing: a tracker (with min), hands, voice, item or place.");
            }
            if n.min.is_some() && n.tracker.is_none() {
                return bad("min belongs to a tracker need.");
            }
        }
        for c in &self.cost {
            let set = [c.spend, c.raise, c.lower].iter().filter(|x| x.is_some()).count();
            if c.tracker.trim().is_empty() || set != 1 || c.verb().1 < 1 {
                return bad("each cost names a tracker and one of spend, raise or lower, by a whole number above 0.");
            }
        }
        if let Some(l) = &self.limit {
            if l.uses == 0 {
                return bad("a limit allows at least 1 use.");
            }
        }
        for e in &self.effect {
            match crate::claims::parse_line(&e.replace("{actor}", "Actor").replace("{target}", "Target")) {
                Some(_) => {}
                None => return bad(&format!("the effect {e:?} isn't a claim; write it like {{actor}}: lower(hunger@{{target}}, 1).")),
            }
        }
        Ok(())
    }
}

impl Data {
    pub fn parse(text: &str) -> Result<Data, String> {
        let d: Data = serde_json::from_str(text).map_err(|e| format!("not a powers pack: {e}"))?;
        d.check()?;
        Ok(d)
    }
    pub fn check(&self) -> Result<(), String> {
        let mut seen = std::collections::BTreeSet::new();
        for a in &self.abilities {
            a.check()?;
            if !seen.insert(a.id.clone()) {
                return Err(format!("Ability {} is declared twice in one pack.", a.id));
            }
        }
        for g in &self.growth {
            if g.count == 0 {
                return Err(format!("Growth rule for {}: count is at least 1.", g.ability));
            }
            if g.step == 0 {
                return Err(format!("Growth rule for {}: step can't be 0.", g.ability));
            }
            if (g.on == Source::Loss) != (g.step < 0) {
                return Err(format!("Growth rule for {} on {}: a loss takes a negative step, anything else a positive one.", g.ability, g.on.word()));
            }
            if g.on == Source::Milestone && g.label.is_empty() {
                // allowed: any milestone
            }
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ loaded

#[derive(Debug, Clone, Default)]
pub struct Registry {
    pub packs: Vec<Data>,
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
    static TEST_PACK: std::cell::RefCell<Option<Vec<Data>>> = const { std::cell::RefCell::new(None) };
}

/// Everything loaded. There is no built-in pack: the mod gives the blocks and
/// packs the systems, so with none loaded nothing exists to use.
pub fn loaded() -> Registry {
    #[cfg(test)]
    if let Some(mine) = TEST_PACK.with(|t| t.borrow().clone()) {
        return Registry { packs: mine };
    }
    Registry { packs: overlays().read().map(|o| o.clone()).unwrap_or_default() }
}

#[cfg(test)]
pub fn use_packs(jsons: &[&str]) {
    let v = jsons.iter().map(|j| Data::parse(j).expect("a test pack is valid")).collect();
    TEST_PACK.with(|t| *t.borrow_mut() = Some(v));
}

pub fn slug(s: &str) -> String {
    let t: String = s.trim().to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    t.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
}

impl Registry {
    pub fn get(&self, id: &str) -> Option<&Ability> {
        self.packs.iter().rev().flat_map(|p| p.abilities.iter()).find(|a| a.id == id)
    }
    /// An ability by what a person or model wrote: its id, or its label.
    pub fn named(&self, word: &str) -> Option<&Ability> {
        let w = slug(word);
        self.get(word.trim()).or_else(|| self.abilities().into_iter().find(|a| slug(&a.id) == w || slug(&a.label) == w))
    }
    pub fn abilities(&self) -> Vec<&Ability> {
        let mut ids: Vec<&str> = Vec::new();
        for a in self.packs.iter().flat_map(|p| p.abilities.iter()) {
            if !ids.contains(&a.id.as_str()) {
                ids.push(&a.id);
            }
        }
        ids.into_iter().filter_map(|i| self.get(i)).collect()
    }
    pub fn growth(&self) -> Vec<&Growth> {
        self.packs.iter().flat_map(|p| p.growth.iter()).collect()
    }
    pub fn warnings(&self) -> Vec<String> {
        let mut w = Vec::new();
        for p in &self.packs {
            for g in &p.growth {
                if self.get(&g.ability).is_none() {
                    w.push(format!("{}: a growth rule names {}, which no loaded pack declares.", p.name, g.ability));
                }
            }
        }
        w
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ab(json: &str) -> Ability {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_skill_is_rated_and_says_so() {
        let e = ab(r#"{"id":"swordwork","label":"Swordwork","kind":"skill","meaning":"m"}"#).check().unwrap_err();
        assert!(e.contains("rated"), "{e}");
        let a = ab(r#"{"id":"swordwork","label":"Swordwork","kind":"skill","rating":{"steps":["novice","skilled","expert"]},"meaning":"m"}"#);
        assert!(a.check().is_ok());
        assert_eq!((a.top(), a.rank_word(2).as_str(), a.rank_word(0).as_str()), (3, "skilled", "rank 0"));
    }

    #[test]
    fn bad_abilities_say_what_to_fix() {
        let e = |j: &str| ab(j).check().unwrap_err();
        assert!(e(r#"{"id":"Bad","label":"x","kind":"spell","meaning":"m"}"#).contains("lowercase"));
        assert!(e(r#"{"id":"a","label":"x","kind":"spell","meaning":"m","needs":[{"hands":1,"voice":true}]}"#).contains("exactly one"));
        assert!(e(r#"{"id":"a","label":"x","kind":"spell","meaning":"m","cost":[{"tracker":"mana","spend":2,"raise":1}]}"#).contains("one of spend"));
        assert!(e(r#"{"id":"a","label":"x","kind":"spell","meaning":"m","limit":{"per":"rest","uses":0}}"#).contains("at least 1"));
        assert!(e(r#"{"id":"a","label":"x","kind":"spell","meaning":"m","effect":["not a claim"]}"#).contains("isn't a claim"));
        assert!(Data::parse(r#"{"abilities":[],"growth":[{"ability":"a","on":"loss","step":1}]}"#).unwrap_err().contains("negative"));
        assert!(Data::parse(r#"{"abilities":[],"growth":[{"ability":"a","on":"use","count":0}]}"#).is_err());
    }

    #[test]
    fn names_find_abilities_by_id_or_label() {
        use_packs(&[r#"{"name":"p","abilities":[{"id":"chime-warmth","label":"Tapper's Warmth","kind":"spell","meaning":"m"}]}"#]);
        let r = loaded();
        assert!(r.named("chime-warmth").is_some() && r.named("Tapper's warmth").is_some());
        assert!(r.named("nothing").is_none());
    }
}
