//! The powers' record (slice 5): an event log folded into who knows what, at
//! what rank, and what has been used since the last rest. Like the trackers'
//! and the body's logs, every row keeps the line it belongs to, so rewinding a
//! line takes its uses, its growth and its spends with it.
//!
//! A character begins a story with what their card carries
//! (`data.extensions.kyma.powers`, the `Base`); everything after is the log's.
//! The card never changes in play. At a wrap the folded values are saved into
//! the character's next version (`app::powers::wrap`).

use std::collections::BTreeMap;

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

pub const SCHEMA_V1: &str = "
CREATE TABLE IF NOT EXISTS powers_event (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL,
    message_id TEXT,
    source TEXT NOT NULL,
    claim TEXT NOT NULL DEFAULT '',
    event TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS powers_event_by_session ON powers_event(session_id, n);
";

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// A d20 roll a skill's use made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Roll {
    pub die: i32,
    pub modifier: i32,
    pub dc: i32,
    pub total: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "e", rename_all = "snake_case")]
pub enum Event {
    /// An ability was used and every need and cost held. `outcome` is `done`
    /// for an unrated ability, else the roll's: critical, success, cost, failure, fumble.
    Use {
        who: String,
        name: String,
        ability: String,
        #[serde(default)]
        target: String,
        outcome: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roll: Option<Roll>,
        #[serde(default)]
        danger: bool,
        /// What was paid, in words ("1 memory", "corruption +1").
        #[serde(default)]
        spent: Vec<String>,
        /// The effect claims handed to the other mods.
        #[serde(default)]
        effects: Vec<String>,
        #[serde(default)]
        why: String,
    },
    /// A thing that counts toward a growth rule other than a use: training, a milestone, a reward, a loss.
    Counted { who: String, name: String, ability: String, source: String, #[serde(default)] label: String, #[serde(default)] why: String },
    /// A rank changed because a growth rule fired (`to` 0 on an unrated ability would be a Lost).
    Grew { who: String, name: String, ability: String, from: i64, to: i64, rule: String, source: String, #[serde(default)] note: String },
    /// An ability was learned (rank 1) by a rule that teaches.
    Learned { who: String, name: String, ability: String, rank: i64, rule: String, #[serde(default)] note: String },
    /// An ability was lost, by a loss that took its last rank.
    Lost { who: String, name: String, ability: String, from: i64, rule: String, #[serde(default)] note: String },
    /// A rest (everyone's or one person's) or a new scene gave uses back.
    Rested { who: String, per: String },
    /// A claim the gate turned back, with the reason in words. Never silent.
    Refused { who: String, name: String, ability: String, claim: String, reason: String, say: String, by: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Logged {
    pub n: i64,
    pub source: String,
    pub message_id: Option<String>,
    pub claim: String,
    pub created_at: String,
    pub event: Event,
}

pub fn rows(conn: &Connection, session_id: &str) -> Result<Vec<Logged>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT e.n, e.source, e.message_id, e.claim, e.event, e.created_at FROM powers_event e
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
        .filter_map(|(n, source, message_id, claim, event, created_at)| serde_json::from_str::<Event>(&event).ok().map(|event| Logged { n, source, message_id, claim, created_at, event }))
        .collect();
    Ok(out)
}

pub fn write(conn: &Connection, session_id: &str, source: &str, message_id: Option<&str>, claim: &str, e: &Event) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO powers_event (session_id, message_id, source, claim, event, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![session_id, message_id, source, claim, serde_json::to_string(e).map_err(err)?, chrono::Utc::now().to_rfc3339()],
    )
    .map_err(err)?;
    Ok(conn.last_insert_rowid())
}

// ------------------------------------------------------------------ the card

/// One ability as a card carries it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Held {
    pub id: String,
    #[serde(default)]
    pub rank: i64,
    /// Where each growth rule stood: counted events toward its next step.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub progress: BTreeMap<String, u32>,
}

/// The abilities a card's JSON carries (`data.extensions.kyma.powers`).
pub fn card_powers(card_json: &str) -> Vec<Held> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(card_json) else { return vec![] };
    ["/data/extensions/kyma/powers", "/extensions/kyma/powers"]
        .iter()
        .find_map(|p| v.pointer(p).and_then(|d| serde_json::from_value::<Vec<Held>>(d.clone()).ok()))
        .unwrap_or_default()
}

/// What a story starts with: each person's name and what their card carries.
#[derive(Debug, Clone, Default)]
pub struct Base {
    pub people: Vec<(String, Vec<Held>)>,
}

// ------------------------------------------------------------------ folded

#[derive(Debug, Clone, PartialEq)]
pub struct Have {
    pub id: String,
    pub rank: i64,
    /// What the card carried (`None`: learned in this story).
    pub from_card: Option<i64>,
    pub used_scene: u32,
    pub used_rest: u32,
    pub uses: u32,
    /// Grew, was learned or lost rank in this story.
    pub changed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub key: String,
    pub name: String,
    pub have: Vec<Have>,
    /// Abilities lost in this story (the card had them).
    pub lost: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct State {
    pub people: Vec<Person>,
    pub log: Vec<Logged>,
    /// The base's counted progress by person key, ability and rule.
    pub carried: BTreeMap<(String, String, String), u32>,
}

pub fn slug(s: &str) -> String {
    super::types::slug(s)
}

impl State {
    fn person_mut(&mut self, who: &str, name: &str) -> &mut Person {
        if let Some(i) = self.people.iter().position(|p| p.key == who) {
            return &mut self.people[i];
        }
        self.people.push(Person { key: who.into(), name: name.into(), have: Vec::new(), lost: Vec::new() });
        self.people.last_mut().unwrap()
    }
    pub fn person(&self, who: &str) -> Option<&Person> {
        self.people.iter().find(|p| p.key == who)
    }
    /// Who a word names among the people here: their name, or a whole word of it.
    pub fn find(&self, word: &str) -> Option<&Person> {
        let w = slug(word);
        if w.is_empty() {
            return None;
        }
        self.people.iter().find(|p| p.key == w).or_else(|| {
            self.people.iter().find(|p| {
                let mine: Vec<&str> = p.key.split('-').collect();
                let theirs: Vec<&str> = w.split('-').collect();
                let sub = |a: &[&str], b: &[&str]| a.len() < b.len() && b.windows(a.len()).any(|win| win == a);
                sub(&theirs, &mine) || sub(&mine, &theirs)
            })
        })
    }
    pub fn rank(&self, who: &str, ability: &str) -> Option<i64> {
        self.person(who)?.have.iter().find(|h| h.id == ability).map(|h| h.rank)
    }
    /// Counted events toward a rule since it last fired, and the card's carried progress.
    pub fn progress(&self, who: &str, ability: &str, rule: &str, counts: &dyn Fn(&Event) -> bool) -> u32 {
        let mut n = self.carried.get(&(who.to_string(), ability.to_string(), rule.to_string())).copied().unwrap_or(0);
        for l in &self.log {
            match &l.event {
                Event::Grew { who: w, ability: a, rule: r, .. } | Event::Learned { who: w, ability: a, rule: r, .. } | Event::Lost { who: w, ability: a, rule: r, .. } if w == who && a == ability && r == rule => n = 0,
                e if counts(e) => n += 1,
                _ => {}
            }
        }
        n
    }
}

pub fn fold(base: &Base, rows: Vec<Logged>) -> State {
    let mut s = State::default();
    for (name, held) in &base.people {
        let key = slug(name);
        if key.is_empty() {
            continue;
        }
        let p = s.person_mut(&key, name);
        for h in held {
            if !p.have.iter().any(|x| x.id == h.id) {
                p.have.push(Have { id: h.id.clone(), rank: h.rank, from_card: Some(h.rank), used_scene: 0, used_rest: 0, uses: 0, changed: false });
            }
        }
        for h in held {
            for (rule, n) in &h.progress {
                s.carried.insert((key.clone(), h.id.clone(), rule.clone()), *n);
            }
        }
    }
    for r in &rows {
        match &r.event {
            Event::Use { who, name, ability, .. } => {
                let p = s.person_mut(who, name);
                if let Some(h) = p.have.iter_mut().find(|h| &h.id == ability) {
                    h.used_scene += 1;
                    h.used_rest += 1;
                    h.uses += 1;
                }
            }
            Event::Grew { who, name, ability, to, .. } => {
                let p = s.person_mut(who, name);
                if let Some(h) = p.have.iter_mut().find(|h| &h.id == ability) {
                    h.rank = *to;
                    h.changed = true;
                }
            }
            Event::Learned { who, name, ability, rank, .. } => {
                let p = s.person_mut(who, name);
                p.lost.retain(|x| x != ability);
                match p.have.iter_mut().find(|h| &h.id == ability) {
                    Some(h) => {
                        h.rank = *rank;
                        h.changed = true;
                    }
                    None => p.have.push(Have { id: ability.clone(), rank: *rank, from_card: None, used_scene: 0, used_rest: 0, uses: 0, changed: true }),
                }
            }
            Event::Lost { who, name, ability, .. } => {
                let p = s.person_mut(who, name);
                if let Some(i) = p.have.iter().position(|h| &h.id == ability) {
                    let h = p.have.remove(i);
                    if h.from_card.is_some() {
                        p.lost.push(ability.clone());
                    }
                }
            }
            Event::Rested { who, per } => {
                for p in s.people.iter_mut().filter(|p| who.is_empty() || &p.key == who) {
                    for h in &mut p.have {
                        h.used_scene = 0;
                        if per == "rest" {
                            h.used_rest = 0;
                        }
                    }
                }
            }
            Event::Counted { .. } | Event::Refused { .. } => {}
        }
    }
    s.log = rows;
    s
}

impl State {
    /// The log of one person and ability, newest first.
    #[cfg(test)]
    pub fn history(&self, who: &str, ability: &str) -> Vec<&Logged> {
        self.log
            .iter()
            .filter(|l| match &l.event {
                Event::Use { who: w, ability: a, .. }
                | Event::Counted { who: w, ability: a, .. }
                | Event::Grew { who: w, ability: a, .. }
                | Event::Learned { who: w, ability: a, .. }
                | Event::Lost { who: w, ability: a, .. }
                | Event::Refused { who: w, ability: a, .. } => w == who && a == ability,
                Event::Rested { .. } => false,
            })
            .rev()
            .collect()
    }
}
