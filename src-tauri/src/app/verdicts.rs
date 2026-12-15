//! Verifiable claims about a session: the check grammar the agentic test
//! scenarios use (`scenarios.rs`), and the engine rows it reads. One engine
//! for both callers: a scenario run checks the record at the end of its
//! run, and the guide's test table (`guide_tests.rs`) checks a test's
//! `checks` against the table's own session, so a Guide flow carries
//! assertions the same rows settle. A `judge` check is a model's opinion and
//! is never read here: the scenario harness asks its judge, the test table
//! leaves it to the guide and the person.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Deserialize, Clone, Debug)]
#[serde(try_from = "RawCheck")]
pub(crate) struct Check {
    pub(crate) id: String,
    /// What a failure means, in the ledger's words.
    pub(crate) why: String,
    #[serde(default = "major")]
    pub(crate) severity: String,
    /// Read only when this other check passed (a release needs a grab).
    #[serde(default)]
    pub(crate) needs: Option<String>,
    #[serde(flatten)]
    pub(crate) test: Test,
}

fn major() -> String {
    "major".into()
}

/// A check as written, before its one test is read: every key that isn't
/// id, why, severity or needs. More than one, or a misspelt `needs`, would
/// otherwise be dropped without a word and the check would read less than
/// it says.
#[derive(Deserialize)]
struct RawCheck {
    id: String,
    why: String,
    #[serde(default = "major")]
    severity: String,
    #[serde(default)]
    needs: Option<String>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

impl TryFrom<RawCheck> for Check {
    type Error = String;
    fn try_from(r: RawCheck) -> Result<Check, String> {
        let mut keys = r.rest.into_iter();
        let (Some((key, v)), None) = (keys.next(), keys.next()) else {
            return Err(format!("check {}: needs exactly one test (block_has, log_has, fight_has, ..., judge) beside id, why, severity and needs", r.id));
        };
        let test = serde_json::from_value(json!({ key.clone(): v })).map_err(|e| format!("check {}: {key}: {e}", r.id))?;
        Ok(Check { id: r.id, why: r.why, severity: r.severity, needs: r.needs, test })
    }
}

/// What `severity` may say: a `major` or `minor` failure, or a
/// `precondition` that only says what a run didn't reach.
pub(crate) const SEVERITIES: [&str; 3] = ["major", "minor", "precondition"];

impl Check {
    /// Why this check can't be read as written, if it can't: a shape the
    /// grammar parses but that could never settle anything (an empty list
    /// passes or fails whatever the record holds, `/a||b/` matches every
    /// line, `/knife falls/` none). `None` is a check that reads.
    pub(crate) fn problem(&self) -> Option<String> {
        let words = |what: &str, all: &[String]| -> Option<String> {
            if all.is_empty() {
                return Some(format!("{what} is an empty list"));
            }
            all.iter().find_map(|w| word_problem(w).map(|p| format!("{what}: {p}")))
        };
        let text = |what: &str, x: &str| word_problem(x).map(|p| format!("{what}: {p}"));
        let pattern = |what: &str, p: &Pattern| words(&format!("{what}.any"), &p.any);
        let found = if self.id.trim().is_empty() {
            Some("no id".to_string())
        } else if self.why.trim().is_empty() {
            Some("no why (what a failure means)".to_string())
        } else if !SEVERITIES.contains(&self.severity.as_str()) {
            Some(format!("severity \"{}\" is not one of {}", self.severity, SEVERITIES.join(", ")))
        } else if self.needs.as_ref().is_some_and(|n| n.trim().is_empty()) {
            Some("needs names no check".to_string())
        } else {
            match &self.test {
                Test::BlockHas(x) => text("block_has", x),
                Test::BlockLacks(x) => text("block_lacks", x),
                Test::LogHas(p) => pattern("log_has", p),
                Test::LogLacks(p) => pattern("log_lacks", p),
                Test::FightLacks(x) => text("fight_lacks", x),
                Test::FightHas(all) => words("fight_has", all),
                Test::FightAfter { after, lacks } => words("fight_after.after", after).or_else(|| words("fight_after.lacks", lacks)),
                Test::BodyAfter { after, lacks } => pattern("body_after.after", after).or_else(|| words("body_after.lacks", lacks)),
                Test::DraftHas(all) => words("draft_has", all),
                Test::ItemHas(all) => words("item_has", all),
                Test::RosterHas(all) => words("roster_has", all),
                Test::KindHas(all) => words("kind_has", all),
                Test::SettingsHave(all) => words("settings_have", all),
                Test::DraftLacks(x) => text("draft_lacks", x),
                Test::ItemLacks(x) => text("item_lacks", x),
                Test::RosterLacks(x) => text("roster_lacks", x),
                Test::KindLacks(x) => text("kind_lacks", x),
                Test::SettingsLack(x) => text("settings_lack", x),
                Test::Judge { ask, .. } => ask.trim().is_empty().then(|| "judge.ask is empty".to_string()),
            }
        };
        found.map(|p| format!("check {}: {p}", if self.id.trim().is_empty() { "(no id)" } else { self.id.as_str() }))
    }
}

/// Every reason a list of checks (a scenario's, a test's) can't be read:
/// each check's `problem`, an id used twice, and a `needs` that names no
/// check before it. Empty when they all read.
pub(crate) fn problems(checks: &[Check]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (i, c) in checks.iter().enumerate() {
        out.extend(c.problem());
        if checks[..i].iter().any(|b| b.id == c.id) {
            out.push(format!("check {}: the id is used twice", c.id));
        }
        if let Some(n) = c.needs.as_ref().filter(|n| !n.trim().is_empty() && !checks[..i].iter().any(|b| &b.id == *n)) {
            out.push(format!("check {}: needs {n}, which is not a check before it", c.id));
        }
    }
    out
}

/// A word a check looks for: text, or `/a|b/`, whole words only. Empty
/// text is in every line; an empty word (`/a||b/`, `//`) would match the
/// gap between two marks; a word holding a space or a mark can never be
/// one whole word.
fn word_problem(w: &str) -> Option<String> {
    if w.is_empty() {
        return Some("an empty string matches everything".into());
    }
    let words = w.strip_prefix('/').and_then(|x| x.strip_suffix('/'))?;
    if words.split('|').any(str::is_empty) {
        return Some(format!("\"{w}\" has an empty word"));
    }
    words.split('|').find(|y| !y.chars().all(char::is_alphanumeric)).map(|y| format!("\"{w}\": \"{y}\" is not one whole word (letters and digits only)"))
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Test {
    /// The BODIES block (what the narrator gets) contains this text.
    BlockHas(String),
    BlockLacks(String),
    /// A line in the body log matches.
    LogHas(Pattern),
    LogLacks(Pattern),
    /// No fight line (the `combat` log, the player's declared moves
    /// included) contains this text.
    FightLacks(String),
    /// Some fight line contains every one of these, in any case: `["\"actor\":\"player\"", "shove", "\"result\":\"success\""]`
    /// is a shove the fight settled as working. Mostly a `needs` for checks that only mean something then.
    FightHas(Vec<String>),
    /// After the first fight line that has all of `after`, no line has all
    /// of `lacks` (any case): once the thug lost his knife, no more Knife.
    FightAfter { after: Vec<String>, lacks: Vec<String> },
    /// After the first body log line that matches `after`, no fight line has
    /// all of `lacks`: keyed on the body record, not on the referee's words
    /// for the move, which can drop the weapon (Erah's standing ruling 10-26:
    /// weapon, pin and grapple checks key on the body log).
    BodyAfter { after: Pattern, lacks: Vec<String> },
    /// The draft and its conversation with Kyma (the record's `draft` and
    /// `draft_talk`) contain every one of these, in any case.
    DraftHas(Vec<String>),
    DraftLacks(String),
    /// The item and its conversation (`item`, `item_talk`), as `draft_has`.
    ItemHas(Vec<String>),
    ItemLacks(String),
    /// The roster after Create (`roster`: each card's lorebook and reading,
    /// the readings still queued), as `draft_has`.
    RosterHas(Vec<String>),
    RosterLacks(String),
    /// The kind records (`kind`: each monster kind in the library, folded,
    /// with the fight sheets of the fighters made from it, and the monster's
    /// conversation with Kyma), as `draft_has`.
    KindHas(Vec<String>),
    KindLacks(String),
    /// The settings log (`settings`): what settings steps set and where each value came from,
    /// and what each turn then played by. Every one of these words appears, in any case.
    SettingsHave(Vec<String>),
    SettingsLack(String),
    /// A question for the judge model, with the answer that passes.
    Judge { ask: String, want: Want },
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Want {
    Yes,
    No,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub(crate) struct Pattern {
    /// Any of these in the claim (`release`, `let_go`).
    pub(crate) any: Vec<String>,
    /// Whose line: pc, npc, gm, guide, engine.
    #[serde(default)]
    pub(crate) source: Option<String>,
    #[serde(default)]
    pub(crate) refused: Option<bool>,
}

#[derive(Serialize, Clone, Debug)]
pub(crate) struct Outcome {
    pub(crate) id: String,
    pub(crate) pass: bool,
    /// Not read, because the check it needs failed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) skipped: bool,
    /// `engine` (read from rows) or `judge` (a model's opinion).
    pub(crate) by: &'static str,
    pub(crate) detail: String,
    /// Why this verdict doesn't count: the run stopped before its last turn,
    /// or the judge gave no YES or NO. Left out of pass rates and the ledger.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) void: Option<String>,
    /// Judge calls asked again because the reply was empty or failed.
    #[serde(skip_serializing_if = "is_zero")]
    pub(crate) retries: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Outcome {
    pub(crate) fn mark(&self) -> &'static str {
        match (self.void.is_some(), self.pass, self.skipped) {
            (true, _, _) => "VOID",
            (_, true, _) => "PASS",
            (_, _, true) => "SKIP",
            _ => "FAIL",
        }
    }
}

/// What the checks read: the record at the end of a run, or of a test
/// table so far.
pub(crate) struct Seen {
    pub(crate) block: String,
    /// (source, claim, refused, words), oldest first.
    pub(crate) log: Vec<(String, String, bool, String)>,
    /// For each body log line, how many fight lines were written by then:
    /// the fight lines after it start at that index.
    pub(crate) log_at: Vec<usize>,
    pub(crate) fight: Vec<String>,
    /// Fighter ids and their names, as the fight's lines carry them (`mon:<id>`, a card's id).
    pub(crate) names: Vec<(String, String)>,
    /// The story and who acts in it (the player, the cast and the fighters;
    /// nothing else does) are for a judge, which only the scenario harness asks.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) story: String,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) cast: Vec<String>,
    /// The record's Create lanes as text (`draft`, `item`, `roster`, `kind`), each lane with its talk.
    pub(crate) lanes: BTreeMap<String, String>,
}

impl Seen {
    /// The fight's lines as checks read them: each as written, and again with
    /// every fighter's id read as their name, so a check can say
    /// `"actor":"Red Sash Thug"` of a foe whose line carries `mon:<id>`.
    pub(crate) fn fight_lines(&self) -> Vec<String> {
        self.fight
            .iter()
            .map(|l| {
                let named = self.names.iter().filter(|(id, name)| id != name).fold(l.clone(), |acc, (id, name)| acc.replace(&format!("\"{id}\""), &format!("\"{name}\"")));
                if named == *l {
                    l.clone()
                } else {
                    format!("{l}\n{named}")
                }
            })
            .collect()
    }
}

/// Every `{id, name}` the fight's lines hold (the start's entrants, joiners).
pub(crate) fn fighter_names(fight: &[String]) -> Vec<(String, String)> {
    fn walk(v: &Value, out: &mut Vec<(String, String)>) {
        match v {
            Value::Object(o) => {
                if let (Some(Value::String(id)), Some(Value::String(name))) = (o.get("id"), o.get("name")) {
                    if !out.iter().any(|(i, _)| i == id) {
                        out.push((id.clone(), name.clone()));
                    }
                }
                o.values().for_each(|x| walk(x, out));
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for l in fight {
        if let Ok(v) = serde_json::from_str::<Value>(l) {
            walk(&v, &mut out);
        }
    }
    out
}

/// The kind lane: every monster kind, folded, with what was made from it:
/// the monsters placed from it (each sheet as placed) and the fighters in the
/// fight (each sheet as it fights), so a kind can be read against its sheets.
pub(crate) fn kinds_lane(conn: &rusqlite::Connection, sheets: &[(Option<String>, String, Value)]) -> Result<Vec<Value>, String> {
    let placed: Vec<(String, String, Value)> = conn
        .prepare("SELECT kind_id, name, sheet FROM monster WHERE kind_id IS NOT NULL ORDER BY created_at, rowid")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).map(|rows| rows.filter_map(Result::ok).collect::<Vec<_>>()))
        .unwrap_or_default()
        .into_iter()
        .map(|(k, n, s)| (k, n, serde_json::from_str(&s).unwrap_or(Value::Null)))
        .collect();
    Ok(crate::kinds::list(conn, false)?
        .iter()
        .filter_map(|k| crate::kinds::resolved(conn, &k.id).ok().map(|r| (k.id.clone(), r)))
        .map(|(id, k)| {
            let made: Vec<Value> = placed.iter().filter(|(of, _, _)| *of == id).map(|(_, name, sheet)| json!({"name": name, "sheet": sheet})).collect();
            let fighting: Vec<Value> = sheets.iter().filter(|(of, _, _)| of.as_deref() == Some(id.as_str())).map(|(_, name, sheet)| json!({"name": name, "sheet": sheet})).collect();
            json!({"name": k.name, "extends": k.extends, "words": k.words, "facets": k.facets, "source": k.source, "saved": k.saved, "placed": made, "fighters": fighting})
        })
        .collect())
}

/// A body log line as a check's detail shows it: `[pc] Kit: touch(hand_r -> Vera.ear_r)`,
/// and for a refusal the reason the engine gave, so no refusal reads as silence.
pub(crate) fn log_line(l: &(String, String, bool, String)) -> String {
    let said = l.3.split_once("couldn't: ").map(|x| x.1).unwrap_or(l.3.as_str());
    if l.2 {
        format!("[{}] {} (refused: {})", l.0, l.1, said.trim())
    } else {
        format!("[{}] {}", l.0, l.1)
    }
}

fn matches(p: &Pattern, l: &(String, String, bool, String)) -> bool {
    let claim = l.1.to_lowercase();
    p.any.iter().any(|w| claim.contains(&w.to_lowercase())) && p.source.as_ref().is_none_or(|s| *s == l.0) && p.refused.is_none_or(|r| r == l.2)
}

/// Does a fight line have this, in any case: text anywhere, or `/pin|pins/`,
/// one of these whole words ("spine" isn't a pin).
pub(crate) fn line_has(line: &str, want: &str) -> bool {
    let l = line.to_lowercase();
    let w = want.to_lowercase();
    match w.strip_prefix('/').and_then(|x| x.strip_suffix('/')) {
        // An empty word never matches: `/a||b/` is `a` or `b`, not every line.
        Some(words) => l.split(|c: char| !c.is_alphanumeric()).any(|x| !x.is_empty() && words.split('|').any(|y| y == x)),
        None => l.contains(&w),
    }
}

/// The engine checks, read from rows. A judge question returns `None` here.
pub(crate) fn check_rows(t: &Test, s: &Seen) -> Option<(bool, String)> {
    let found = |p: &Pattern| s.log.iter().filter(|l| matches(p, l)).map(log_line).collect::<Vec<_>>();
    let fight = s.fight_lines();
    let has = |l: &String, all: &[String]| all.iter().all(|w| line_has(l, w));
    let late = |from: usize, lacks: &[String]| fight[from.min(fight.len())..].iter().filter(|l| has(l, lacks)).map(|l| l.chars().take(160).collect::<String>()).collect::<Vec<_>>();
    Some(match t {
        Test::BlockHas(x) => (s.block.contains(x.as_str()), format!("BODIES block {} \"{x}\"", if s.block.contains(x.as_str()) { "has" } else { "lacks" })),
        Test::BlockLacks(x) => (!s.block.contains(x.as_str()), format!("BODIES block {} \"{x}\"", if s.block.contains(x.as_str()) { "has" } else { "lacks" })),
        Test::LogHas(p) => {
            let f = found(p);
            (!f.is_empty(), if f.is_empty() { format!("no body log line matches {:?}", p.any) } else { f.join("; ") })
        }
        Test::LogLacks(p) => {
            let f = found(p);
            (f.is_empty(), if f.is_empty() { "no match, as wanted".into() } else { format!("found: {}", f.join("; ")) })
        }
        Test::FightLacks(x) => {
            let n = fight.iter().filter(|l| l.contains(x.as_str())).count();
            (n == 0, format!("{n} fight lines contain \"{x}\""))
        }
        Test::FightHas(all) => {
            let hit = fight.iter().find(|l| has(l, all));
            (hit.is_some(), hit.map_or_else(|| format!("no fight line has all of {all:?}"), |l| format!("fight line: {}", l.chars().take(160).collect::<String>())))
        }
        Test::FightAfter { after, lacks } => match fight.iter().position(|l| has(l, after)) {
            None => (false, format!("no fight line has all of {after:?}")),
            Some(i) => {
                let late = late(i + 1, lacks);
                (late.is_empty(), if late.is_empty() { format!("no line after it has all of {lacks:?}") } else { format!("after it: {}", late.join("; ")) })
            }
        },
        Test::BodyAfter { after, lacks } => match s.log.iter().position(|l| matches(after, l)) {
            None => (false, format!("no body log line matches {:?}", after.any)),
            Some(i) => {
                let late = late(s.log_at.get(i).copied().unwrap_or(0), lacks);
                let l = &s.log[i];
                (late.is_empty(), if late.is_empty() { format!("after [{}] {}: no fight line has all of {lacks:?}", l.0, l.1) } else { format!("after [{}] {}: {}", l.0, l.1, late.join("; ")) })
            }
        },
        Test::DraftHas(all) => lane_has(s, "draft", all),
        Test::ItemHas(all) => lane_has(s, "item", all),
        Test::RosterHas(all) => lane_has(s, "roster", all),
        Test::DraftLacks(x) => lane_lacks(s, "draft", x),
        Test::ItemLacks(x) => lane_lacks(s, "item", x),
        Test::RosterLacks(x) => lane_lacks(s, "roster", x),
        Test::KindHas(all) => lane_has(s, "kind", all),
        Test::SettingsHave(all) => lane_has(s, "settings", all),
        Test::SettingsLack(x) => lane_lacks(s, "settings", x),
        Test::KindLacks(x) => lane_lacks(s, "kind", x),
        Test::Judge { .. } => return None,
    })
}

/// A Create lane holds every one of `all`, in any case.
fn lane_has(s: &Seen, lane: &str, all: &[String]) -> (bool, String) {
    let text = s.lanes.get(lane).map(|t| t.to_lowercase()).unwrap_or_default();
    if text.is_empty() {
        return (false, format!("the record has no {lane}"));
    }
    let missing: Vec<&String> = all.iter().filter(|w| !text.contains(&w.to_lowercase())).collect();
    (missing.is_empty(), if missing.is_empty() { format!("{lane} has all of {all:?}") } else { format!("{lane} lacks {missing:?}") })
}

fn lane_lacks(s: &Seen, lane: &str, x: &str) -> (bool, String) {
    let has = s.lanes.get(lane).is_some_and(|t| t.to_lowercase().contains(&x.to_lowercase()));
    (!has, format!("{lane} {} \"{x}\"", if has { "has" } else { "lacks" }))
}

/// The story as a person reads it in the session: who said what, rolls in
/// brief, fight lines left out (the narrator voices each round).
pub(crate) fn story_in(conn: &rusqlite::Connection, sid: &str, user: &str) -> Result<String, String> {
    let names: BTreeMap<String, String> = crate::chat::get_session(conn, sid)?.cast.into_iter().map(|c| (c.id, c.name)).collect();
    let mut out = Vec::new();
    for m in crate::chat::messages(conn, sid)? {
        let who = m.character_id.as_ref().and_then(|c| names.get(c)).cloned().unwrap_or_default();
        match m.kind.as_str() {
            "pc" => out.push(format!("{user}: {}", m.content)),
            "aside" => out.push(format!("{user} (aside to Kyma): {}", m.content)),
            "npc" | "guide" | "narration" => out.push(format!("{}: {}", if who.is_empty() { "Narrator" } else { &who }, m.content)),
            "check" => {
                let v: Value = serde_json::from_str(&m.content).unwrap_or(Value::Null);
                out.push(format!("(roll: {} — {}: {})", v["actor"].as_str().unwrap_or("?"), v["action"].as_str().unwrap_or("?"), v["outcome"].as_str().unwrap_or("?")));
            }
            _ => {}
        }
    }
    Ok(out.join("\n\n"))
}

/// The session's record as the checks read it: the BODIES block, the body
/// log, the fight's lines, the story and who acts, beside the Create
/// `lanes` the caller has (a scenario's Table snapshot; none at a table).
/// A Create run has no session: nothing was said and no body is tracked.
pub(crate) fn seen_in(conn: &rusqlite::Connection, sid: &str, user: &str, lanes: BTreeMap<String, String>) -> Result<Seen, String> {
    if crate::chat::get_session(conn, sid).is_err() {
        return Ok(Seen { block: String::new(), log: Vec::new(), log_at: Vec::new(), fight: Vec::new(), names: Vec::new(), story: String::new(), cast: Vec::new(), lanes });
    }
    let msgs = crate::chat::messages(conn, sid)?;
    // How many fight lines were written by each message, for lines that hang off one.
    let mut by_line = std::collections::HashMap::new();
    let mut n = 0;
    for m in &msgs {
        n += usize::from(m.kind == "combat");
        by_line.insert(m.id.clone(), n);
    }
    let at_of: std::collections::HashMap<i64, usize> = crate::body::rows(conn, sid)?.into_iter().map(|r| (r.n, r.message_id.and_then(|id| by_line.get(&id).copied()).unwrap_or(0))).collect();
    let (block, log, log_at) = match crate::commands::body::view_of(conn, sid) {
        Ok(v) if v.on => (v.block, v.log.iter().rev().map(|l| (l.source.clone(), l.claim.clone(), l.refused, l.words.clone())).collect(), v.log.iter().rev().map(|l| at_of.get(&l.n).copied().unwrap_or(0)).collect()),
        _ => (String::new(), Vec::new(), Vec::new()),
    };
    let fight: Vec<String> = msgs.iter().filter(|m| m.kind == "combat").map(|m| m.content.clone()).collect();
    let names = fighter_names(&fight);
    let mut cast = vec![user.to_string()];
    cast.extend(crate::chat::get_session(conn, sid)?.cast.into_iter().map(|c| c.name));
    for (_, name) in &names {
        if !cast.contains(name) {
            cast.push(name.clone());
        }
    }
    Ok(Seen { block, log, log_at, fight, names, story: story_in(conn, sid, user)?, cast, lanes })
}

/// One check's verdict from the rows, given the verdicts before it: SKIP
/// when the check it `needs` failed, SKIP ("not reached") when a
/// `precondition` doesn't hold, else PASS or FAIL. `None` for a judge
/// question, which is the caller's to put to a model or a person.
pub(crate) fn engine_outcome(c: &Check, s: &Seen, before: &[Outcome]) -> Option<Outcome> {
    let at = |pass: bool, skipped: bool, detail: String| Some(Outcome { id: c.id.clone(), pass, skipped, by: "engine", detail, void: None, retries: 0 });
    if let Some(o) = c.needs.as_ref().and_then(|n| before.iter().find(|o| &o.id == n && !o.pass)) {
        return at(false, true, format!("not read: needs {}, which {}", o.id, if o.skipped { "was not read either" } else { "failed" }));
    }
    match check_rows(&c.test, s)? {
        // An unmet precondition is no one's failure: it only says what the run didn't reach.
        (false, detail) if c.severity == "precondition" => at(false, true, format!("not reached: {detail}")),
        (pass, detail) => at(pass, false, detail),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(fight: &[&str]) -> Seen {
        Seen { block: String::new(), log: Vec::new(), log_at: Vec::new(), fight: fight.iter().map(|l| l.to_string()).collect(), names: Vec::new(), story: String::new(), cast: Vec::new(), lanes: BTreeMap::new() }
    }

    fn check(yaml: &str) -> Check {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn needs_and_preconditions_skip_and_the_judge_is_not_read() {
        let s = seen(&[r#"{"event":"attempt","actor":"player","what":"grab his wrist","result":"success"}"#]);
        let grab = check("id: grabbed\nwhy: no grab\nfight_has: [grab, success]\n");
        assert_eq!(grab.severity, "major");
        let o = engine_outcome(&grab, &s, &[]).unwrap();
        assert_eq!((o.mark(), o.by), ("PASS", "engine"));
        let gone = check("id: gone\nwhy: no release\nfight_has: [release]\n");
        let failed = engine_outcome(&gone, &s, &[]).unwrap();
        assert_eq!(failed.mark(), "FAIL");
        let after = check("id: after\nwhy: x\nneeds: gone\nfight_lacks: grab\n");
        let skipped = engine_outcome(&after, &s, &[o.clone(), failed]).unwrap();
        assert_eq!(skipped.mark(), "SKIP");
        assert!(skipped.detail.contains("needs gone"), "{}", skipped.detail);
        let read = engine_outcome(&check("id: after\nwhy: x\nneeds: grabbed\nfight_lacks: grab\n"), &s, &[o]).unwrap();
        assert_eq!(read.mark(), "FAIL", "read when what it needs passed");
        let pre = engine_outcome(&check("id: pre\nwhy: x\nseverity: precondition\nfight_has: [disarm]\n"), &s, &[]).unwrap();
        assert!(pre.skipped && pre.detail.starts_with("not reached"), "{}", pre.detail);
        assert!(engine_outcome(&check("id: j\nwhy: x\njudge: {ask: Did it land?, want: yes}\n"), &s, &[]).is_none());
    }

    #[test]
    fn a_check_that_could_never_settle_anything_says_why() {
        let p = |yaml: &str| check(yaml).problem();
        assert_eq!(p("id: ok\nwhy: x\nfight_has: [\"/pin|pins/\", success]\n"), None);
        assert_eq!(p("id: ok\nwhy: x\nlog_has: {any: [grab], source: pc}\n"), None);
        assert_eq!(p("id: ok\nwhy: x\nseverity: minor\nblock_has: \"Holds \"\n"), None);
        for (yaml, says) in [
            ("id: a\nwhy: x\nfight_has: []\n", "fight_has is an empty list"),
            ("id: a\nwhy: x\nlog_has: {any: []}\n", "log_has.any is an empty list"),
            ("id: a\nwhy: x\nbody_after: {after: {any: [disarm]}, lacks: []}\n", "body_after.lacks is an empty list"),
            ("id: a\nwhy: x\nblock_has: \"\"\n", "block_has: an empty string"),
            ("id: a\nwhy: x\nfight_has: [\"/pin||pins/\"]\n", "has an empty word"),
            ("id: a\nwhy: x\nfight_has: [\"//\"]\n", "has an empty word"),
            ("id: a\nwhy: x\nfight_has: [\"/knife falls/\"]\n", "\"knife falls\" is not one whole word"),
            ("id: a\nwhy: x\nseverity: precondtion\nfight_has: [x]\n", "severity \"precondtion\" is not one of"),
            ("id: a\nwhy: \" \"\nfight_has: [x]\n", "no why"),
            ("id: \"\"\nwhy: x\nfight_has: [x]\n", "check (no id): no id"),
            ("id: a\nwhy: x\njudge: {ask: \"\", want: yes}\n", "judge.ask is empty"),
        ] {
            let got = p(yaml).unwrap_or_else(|| panic!("{yaml} reads"));
            assert!(got.contains(says), "{yaml}: {got}");
        }
        let list: Vec<Check> = serde_yaml::from_str("- {id: a, why: x, fight_has: [x]}\n- {id: a, why: x, fight_lacks: y}\n- {id: b, why: x, needs: c, fight_lacks: y}\n- {id: c, why: x, fight_lacks: y}\n").unwrap();
        assert_eq!(problems(&list), vec!["check a: the id is used twice", "check b: needs c, which is not a check before it"]);
        assert!(problems(&[]).is_empty(), "no checks is a list that reads");
    }

    #[test]
    fn a_shape_the_grammar_does_not_know_is_an_error_not_a_panic() {
        for yaml in ["id: a\nwhy: x\nfight_has: pin\n", "id: a\nwhy: x\nlog_has: grab\n", "id: a\nwhy: x\nfight_hass: [pin]\n", "id: a\nwhy: x\n", "id: a\nwhy: x\njudge: {ask: q, want: maybe}\n", "id: a\nwhy: x\nfight_has: [a]\nfight_lacks: b\n", "id: a\nwhy: x\nneed: b\nfight_has: [a]\n"] {
            assert!(serde_yaml::from_str::<Check>(yaml).is_err(), "{yaml} parsed");
        }
        let e = serde_yaml::from_str::<Check>("id: a\nwhy: x\nneed: b\nfight_has: [a]\n").unwrap_err().to_string();
        assert!(e.contains("check a: needs exactly one test"), "{e}");
        let e = serde_yaml::from_str::<Check>("id: a\nwhy: x\nlog_has: grab\n").unwrap_err().to_string();
        assert!(e.contains("check a: log_has:"), "{e}");
        // The scenarios read checks through JSON values; the same rule holds there.
        assert!(serde_json::from_value::<Check>(json!({"id": "a", "why": "x", "fight_has": ["a"], "fight_lacks": "b"})).is_err());
        assert!(serde_json::from_value::<Check>(json!({"id": "a", "why": "x", "needs": "b", "severity": "minor", "fight_has": ["a"]})).is_ok());
    }

    #[test]
    fn an_empty_word_matches_no_line() {
        assert!(line_has("he pins her", "/pin|pins/"));
        assert!(!line_has("spine", "/pin|pins/"));
        assert!(!line_has("{\"a\":\"b\"}", "/pin||pins/"), "the gap between two marks is not a word");
        assert!(!line_has("x, y", "//"));
        assert!(line_has("a / b", "/"), "a lone slash is text");
    }
}
