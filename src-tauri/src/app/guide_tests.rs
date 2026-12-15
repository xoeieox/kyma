//! The test table: Kyma's guide beside a test character, walking the person
//! through what changed (`assistant::changes`) and checking what the engine
//! did after each story turn. Owns the test results and bug notes (v26),
//! the guide's lane (its app knowledge, what changed, the tests and the
//! trace of the last turn), the result and bug blocks the guide writes, and
//! the Markdown files bug notes are filed as.
//!
//! At a test table, Kyma's lines are `guide` and the player's lines to Kyma
//! are `aside` (chat.rs `GUIDE_KINDS`): outside the story, so the test
//! character, the Recorder, summaries and cues never hear them.
//!
//! A test may carry `checks` (the scenarios' grammar, `verdicts.rs`): the
//! engine reads them against the table's own record, the guide is told
//! each verdict as the engine's, and a pass the engine contradicts is
//! recorded as failed (D-228, engine wins, Erah ratified 2026-10-27), with
//! a note naming the check, and said on the guide's line where the person
//! reads it (`engine_word`). `checks: []` is a test with no checks. Reading
//! the checks asks no model: a judge check comes back skipped, so the table
//! never waits on one.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::assistant;
use crate::chat::{self, ChatMessage};
use crate::library::CardView;
use crate::verdicts::{self, Outcome};

pub const SCHEMA_V26: &str = "
CREATE TABLE IF NOT EXISTS guide_test (
    id TEXT PRIMARY KEY,
    test_id TEXT NOT NULL,
    spec TEXT NOT NULL,
    result TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    session_id TEXT,
    message_id TEXT,
    build TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS guide_test_by_test ON guide_test(test_id, created_at);
CREATE TABLE IF NOT EXISTS test_note (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    message_id TEXT,
    guide_message_id TEXT,
    status TEXT NOT NULL,
    title TEXT NOT NULL,
    tried TEXT NOT NULL DEFAULT '',
    expected TEXT NOT NULL DEFAULT '',
    happened TEXT NOT NULL DEFAULT '',
    trace TEXT NOT NULL DEFAULT '',
    build TEXT NOT NULL,
    path TEXT,
    created_at TEXT NOT NULL,
    filed_at TEXT
);
CREATE INDEX IF NOT EXISTS test_note_session ON test_note(session_id, created_at);
PRAGMA user_version = 26;
";

pub const RESULTS: [&str; 3] = ["passed", "failed", "skipped"];

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

// ───────────────────────── tests and results ─────────────────────────

/// One test from `changes.yaml`, with its latest result if the test hasn't
/// changed since.
#[derive(Debug, Clone, Serialize)]
pub struct TestState {
    pub id: String,
    pub change: String,
    pub title: String,
    pub where_: String,
    pub spec: String,
    pub result: Option<String>,
    pub note: String,
    /// The ids of the engine checks the test carries.
    pub checks: Vec<String>,
}

/// What a result was recorded against: the words of the test. A test whose
/// words change is waiting again.
fn spec_of(t: &assistant::TestSpec) -> String {
    let s = match (&t.expect, &t.ask) {
        (Some(e), _) => format!("Try: {} · Expect: {}", t.try_, e),
        (None, Some(a)) => format!("Try: {} · Ask: {}", t.try_, a),
        (None, None) => format!("Try: {}", t.try_),
    };
    if t.checks.is_empty() {
        s
    } else {
        format!("{s} · Checks: {}", t.checks.iter().map(|c| c.id.as_str()).collect::<Vec<_>>().join(", "))
    }
}

pub fn tests(conn: &Connection) -> Result<Vec<TestState>, String> {
    let mut latest: HashMap<String, (String, String, String)> = HashMap::new();
    {
        let mut st = conn
            .prepare("SELECT test_id, spec, result, note FROM guide_test ORDER BY created_at")
            .map_err(err)?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))
            .map_err(err)?;
        for row in rows {
            let (id, spec, result, note) = row.map_err(err)?;
            latest.insert(id, (spec, result, note));
        }
    }
    let mut out = Vec::new();
    for c in assistant::changes() {
        for (i, t) in c.tests.iter().enumerate() {
            let id = format!("{}#{}", c.id, i + 1);
            let spec = spec_of(t);
            let (result, note) = match latest.get(&id) {
                Some((s, r, n)) if *s == spec => (Some(r.clone()), n.clone()),
                _ => (None, String::new()),
            };
            let checks = t.checks.iter().map(|c| c.id.clone()).collect();
            out.push(TestState { id, change: c.id.clone(), title: c.title.clone(), where_: c.where_.clone(), spec, result, note, checks });
        }
    }
    Ok(out)
}

/// Tests with no result yet.
pub fn waiting(conn: &Connection) -> Result<usize, String> {
    Ok(tests(conn)?.iter().filter(|t| t.result.is_none()).count())
}

/// Record a result the guide wrote. Unknown tests and results are dropped.
/// A pass the engine contradicts (one of the test's checks fails on the
/// table's record) is recorded as failed, with the check that failed.
pub fn record(conn: &Connection, test_id: &str, result: &str, note: &str, session_id: Option<&str>, message_id: Option<&str>) -> Result<bool, String> {
    let mut result = result.to_lowercase();
    if !RESULTS.contains(&result.as_str()) {
        return Ok(false);
    }
    let Some(t) = tests(conn)?.into_iter().find(|t| t.id == test_id) else { return Ok(false) };
    let mut note = note.trim().to_string();
    if let (Some(sid), "passed") = (session_id, result.as_str()) {
        let said = if note.is_empty() { String::new() } else { format!(": {note}") };
        match contradicted(conn, &t.id, sid) {
            Ok(failed) if failed.is_empty() => {}
            Ok(failed) => {
                result = "failed".into();
                note = format!("the engine's check failed ({}); the guide said passed{said}", failed.join("; "));
            }
            // Never a silent pass: the guide's word is kept, and so is why the engine couldn't check it.
            Err(e) => note = format!("the engine couldn't read its checks ({e}); the guide said passed{said}"),
        }
    }
    conn.execute(
        "INSERT INTO guide_test (id, test_id, spec, result, note, session_id, message_id, build, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![uuid::Uuid::new_v4().to_string(), t.id, t.spec, result, note, session_id, message_id, assistant::build(), now()],
    )
    .map_err(err)?;
    Ok(true)
}

// ───────────────────────── engine verdicts ─────────────────────────

/// The checks of `test_id` that fail on session `sid`'s record, as
/// "id: why". Empty for a test with no checks.
pub fn contradicted(conn: &Connection, test_id: &str, sid: &str) -> Result<Vec<String>, String> {
    let all: Vec<(String, &assistant::TestSpec)> = assistant::changes().iter().flat_map(|c| c.tests.iter().enumerate().map(move |(i, t)| (format!("{}#{}", c.id, i + 1), t))).filter(|(id, t)| id == test_id && !t.checks.is_empty()).collect();
    failed_in(conn, sid, &all)
}

fn failed_in(conn: &Connection, sid: &str, tests: &[(String, &assistant::TestSpec)]) -> Result<Vec<String>, String> {
    Ok(verdicts_for(conn, sid, tests)?.into_iter().flat_map(|v| v.checks).filter(|v| v.outcome.mark() == "FAIL").map(|v| format!("{}: {}", v.outcome.id, v.why)).collect())
}

/// What the person reads under the guide's words when the engine overrules
/// a "passed" the guide is recording (D-228): one sentence per test, naming
/// the checks. `None` when the engine agrees, or has nothing to say.
pub fn engine_word(conn: &Connection, sid: &str, results: &[(String, String, String)]) -> Option<String> {
    let said: Vec<String> = results
        .iter()
        .filter(|(_, r, _)| r.eq_ignore_ascii_case("passed"))
        .filter_map(|(t, _, _)| match contradicted(conn, t, sid) {
            Ok(f) if f.is_empty() => None,
            Ok(f) => Some(format!("Engine: {t} is recorded as failed, not passed, because its check failed ({}).", f.join("; "))),
            Err(e) => Some(format!("Engine: {t} is recorded as the guide said, but the engine couldn't read its checks ({e}).")),
        })
        .collect();
    (!said.is_empty()).then(|| said.join(" "))
}

/// One test's checks, read against a table's record.
#[derive(Debug, Clone, Serialize)]
pub struct TestVerdict {
    pub test_id: String,
    pub checks: Vec<Verdict>,
}

/// A check's verdict, with what its failure means (the check's `why`).
#[derive(Debug, Clone, Serialize)]
pub struct Verdict {
    #[serde(flatten)]
    pub outcome: Outcome,
    pub why: String,
}

/// Every test with checks, read against session `sid` as it stands. A
/// judge check is not the engine's to read: it comes back skipped, with its
/// question, for the guide and the person.
pub fn verdicts(conn: &Connection, sid: &str) -> Result<Vec<TestVerdict>, String> {
    let all: Vec<(String, &assistant::TestSpec)> = assistant::changes().iter().flat_map(|c| c.tests.iter().enumerate().map(move |(i, t)| (format!("{}#{}", c.id, i + 1), t))).collect();
    verdicts_for(conn, sid, &all)
}

fn verdicts_for(conn: &Connection, sid: &str, tests: &[(String, &assistant::TestSpec)]) -> Result<Vec<TestVerdict>, String> {
    let with: Vec<&(String, &assistant::TestSpec)> = tests.iter().filter(|(_, t)| !t.checks.is_empty()).collect();
    if with.is_empty() {
        return Ok(Vec::new());
    }
    let user = chat::get_session(conn, sid)?.user_name;
    // A table makes nothing in Create; the kind lane reads the library's kinds.
    let kinds = verdicts::kinds_lane(conn, &[])?;
    let lanes = [("kind".to_string(), if kinds.is_empty() { String::new() } else { serde_json::Value::Array(kinds).to_string() })].into_iter().collect();
    let seen = verdicts::seen_in(conn, sid, &user, lanes)?;
    Ok(with
        .into_iter()
        .map(|(id, t)| {
            let mut out: Vec<Outcome> = Vec::new();
            for c in &t.checks {
                let o = verdicts::engine_outcome(c, &seen, &out).unwrap_or_else(|| {
                    let ask = match &c.test {
                        verdicts::Test::Judge { ask, want } => format!("{ask} (passes on {})", if *want == verdicts::Want::Yes { "YES" } else { "NO" }),
                        _ => String::new(),
                    };
                    Outcome { id: c.id.clone(), pass: false, skipped: true, by: "judge", detail: format!("not the engine's to read; ask: {ask}"), void: None, retries: 0 }
                });
                out.push(o);
            }
            let checks = t.checks.iter().zip(out).map(|(c, outcome)| Verdict { outcome, why: c.why.clone() }).collect();
            TestVerdict { test_id: id.clone(), checks }
        })
        .collect())
}

// ───────────────────────── what the guide writes ─────────────────────────

/// A bug the guide drafted, for the person to file or set aside.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Bug {
    pub title: String,
    pub tried: String,
    pub expected: String,
    pub happened: String,
}

/// A guide reply with its blocks taken out: the words shown, the results
/// (test id, result, note) and a bug, if it drafted one.
#[derive(Debug, Default, PartialEq)]
pub struct Taken {
    pub text: String,
    pub results: Vec<(String, String, String)>,
    pub bug: Option<Bug>,
}

/// Take ```tests and ```bug blocks out of a guide reply. A block left open
/// at the end is taken to the end.
pub fn take_blocks(reply: &str) -> Taken {
    let mut out = Taken::default();
    let mut shown: Vec<&str> = Vec::new();
    let mut lines = reply.lines();
    while let Some(line) = lines.next() {
        let fence = line.trim().strip_prefix("```").map(|s| s.trim().to_lowercase());
        match fence.as_deref() {
            Some("tests") | Some("bug") => {
                let mut body = Vec::new();
                for l in lines.by_ref() {
                    if l.trim().starts_with("```") {
                        break;
                    }
                    body.push(l);
                }
                if fence.as_deref() == Some("tests") {
                    out.results.extend(body.iter().filter_map(|l| result_line(l)));
                } else {
                    out.bug = bug_of(&body);
                }
            }
            _ => shown.push(line),
        }
    }
    out.text = shown.join("\n").trim().to_string();
    out
}

/// `turn-beats#1 passed: note` (also `-` or `—` before the note).
fn result_line(line: &str) -> Option<(String, String, String)> {
    let line = line.trim().trim_start_matches(['-', '*']).trim();
    let (id, rest) = line.split_once(char::is_whitespace)?;
    let rest = rest.trim().trim_start_matches([':', '-', '—']).trim();
    let (word, note) = match rest.find([':', '—', '-', ' ']) {
        Some(i) => (&rest[..i], rest[i..].trim_start_matches([':', '—', '-', ' ']).trim()),
        None => (rest, ""),
    };
    let word = word.trim().to_lowercase();
    if !id.contains('#') || !RESULTS.contains(&word.as_str()) {
        return None;
    }
    Some((id.trim_end_matches(':').to_string(), word, note.to_string()))
}

fn bug_of(body: &[&str]) -> Option<Bug> {
    let mut b = Bug::default();
    let mut field: Option<&str> = None;
    for l in body {
        let key = l.split_once(':').map(|(k, v)| (k.trim().to_lowercase(), v.trim()));
        let slot = match key {
            Some((k, v)) if ["title", "tried", "expected", "happened"].contains(&k.as_str()) => {
                field = Some(match k.as_str() {
                    "title" => "title",
                    "tried" => "tried",
                    "expected" => "expected",
                    _ => "happened",
                });
                Some(v)
            }
            _ => field.map(|_| l.trim()),
        };
        let (Some(f), Some(v)) = (field, slot) else { continue };
        let target = match f {
            "title" => &mut b.title,
            "tried" => &mut b.tried,
            "expected" => &mut b.expected,
            _ => &mut b.happened,
        };
        if !v.is_empty() {
            if !target.is_empty() {
                target.push(' ');
            }
            target.push_str(v);
        }
    }
    (!b.title.is_empty() || !b.happened.is_empty()).then(|| {
        if b.title.is_empty() {
            b.title = b.happened.chars().take(80).collect();
        }
        b
    })
}

// ───────────────────────── the trace ─────────────────────────

/// Settings in play when a trace was taken, in words.
pub fn settings_words(opts: &crate::play::TurnOptions) -> String {
    format!(
        "turns read by the Utility model: {}; thoughts: {}; canon: {:?}; who speaks next: {:?}; characters may ask for rolls: {}",
        if opts.read_turns == Some(false) { "off (markup only)" } else { "on" },
        match opts.thoughts.unwrap_or_default() {
            crate::turn::Thoughts::Subtext => "subtext",
            crate::turn::Thoughts::Hidden => "kept out",
        },
        opts.canon.unwrap_or_default(),
        opts.who.unwrap_or_default(),
        if opts.rolls == Some(false) { "no" } else { "yes" },
    )
}

fn name_in(cast: &[CardView], id: Option<&str>) -> String {
    id.and_then(|id| cast.iter().find(|c| c.id == id)).map(|c| c.name.clone()).unwrap_or_else(|| "Someone".into())
}

fn clip(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if t.chars().count() < s.chars().count() {
        format!("{t}…")
    } else {
        t
    }
}

/// What the engine did with the story turn at `pc` (an index into the story
/// log) and everything after it, up to the next player line: how the line
/// was read, who answered with which model, rolls, beats, and canon recorded
/// from those lines.
pub fn trace_at(conn: &Connection, session_id: &str, story: &[ChatMessage], cast: &[CardView], pc: usize) -> String {
    let Some(line) = story.get(pc) else { return String::new() };
    let mut s = format!("Their line: \"{}\"\n", clip(&line.content, 600));
    let beats = crate::turn::beats_of(line);
    let source = match line.turn.as_deref().and_then(|t| serde_json::from_str::<crate::turn::Reading>(t).ok()) {
        Some(r) if r.source == "player" => "their own fix (Read as)".to_string(),
        Some(_) => "the Utility model (the line had unmarked writing)".to_string(),
        None if crate::turn::needs_reading(&crate::turn::parse(&line.content)) => {
            "markup only; the unmarked writing was NOT read (light mode, no Utility lane, or the reading failed)".to_string()
        }
        None => "markup only (fully marked, so no Utility call)".to_string(),
    };
    s.push_str(&format!("Read by: {source}\n"));
    for (i, b) in beats.iter().enumerate() {
        let k = serde_json::to_value(b.kind).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
        s.push_str(&format!("  {}. {}: {}\n", i + 1, k, clip(&b.text, 200)));
    }
    let after: Vec<&ChatMessage> = story[pc + 1..].iter().take_while(|m| m.kind != "pc").collect();
    let ids: Vec<String> = after.iter().map(|m| m.id.clone()).collect();
    let voices = crate::replies::voices(conn, "chat_message", &ids).unwrap_or_default();
    if after.is_empty() {
        s.push_str("Nobody has answered it yet.\n");
    }
    for m in &after {
        match m.kind.as_str() {
            "npc" => {
                let v = voices.get(&m.id);
                let by = v
                    .and_then(|v| v.model.clone().map(|model| {
                        let mut t = format!("voiced by {model}");
                        if let Some(n) = &v.setup_name {
                            t.push_str(&format!(" · {n}"));
                        }
                        if let Some(ms) = v.ms {
                            t.push_str(&format!(" · {:.1} s", ms as f64 / 1000.0));
                        }
                        if let Some(a) = &v.asked_for {
                            t.push_str(&format!(" · asked for {a}"));
                        }
                        t
                    }))
                    .unwrap_or_else(|| "no model recorded".into());
                s.push_str(&format!("Reply: {} ({by}): \"{}\"\n", name_in(cast, m.character_id.as_deref()), clip(&m.content, 400)));
            }
            "check" => {
                if let Some(c) = crate::checks::of(m) {
                    s.push_str(&format!("Roll: {} · {:?} {} · d20 {} · {}\n", c.actor, c.difficulty, c.dc, c.die, c.outcome));
                }
            }
            "scene" => s.push_str(&format!("Scene line{}: \"{}\"\n", m.beat.as_deref().map(|b| format!(" (beat {b})")).unwrap_or_default(), clip(&m.content, 200))),
            "combat" => s.push_str(&format!("Fight event: {}\n", clip(&m.content, 200))),
            _ => {}
        }
    }
    let mut from: Vec<&str> = vec![line.id.as_str()];
    from.extend(after.iter().map(|m| m.id.as_str()));
    let facts: Vec<_> = crate::canon::facts(conn, session_id)
        .unwrap_or_default()
        .into_iter()
        .filter(|f| f.source_message_id.as_deref().is_some_and(|id| from.contains(&id)))
        .collect();
    if facts.is_empty() {
        s.push_str("Canon from these lines: none yet (the Recorder runs every few story lines, in the background).\n");
    } else {
        s.push_str("Canon from these lines:\n");
        for f in facts {
            s.push_str(&format!("  - {}: {} ({}, by {})\n", f.subject, f.text, f.state, f.established_by));
        }
    }
    s
}

/// The trace for the player's newest story line, if there is one.
pub fn last_trace(conn: &Connection, session_id: &str, story: &[ChatMessage], cast: &[CardView]) -> Option<String> {
    let pc = story.iter().rposition(|m| m.kind == "pc")?;
    Some(trace_at(conn, session_id, story, cast, pc))
}

// ───────────────────────── the guide's lane ─────────────────────────

/// Kyma's knowledge for one reply: the app, what changed, and at a test
/// table the tests, how to record results and bugs, and the last turn's trace.
pub fn lane(
    conn: &Connection,
    session_id: &str,
    guide: &CardView,
    cast: &[CardView],
    history: &[ChatMessage],
    opts: &crate::play::TurnOptions,
) -> String {
    let mut s = format!("\n\n{}", guide.system_prompt.trim());
    s.push_str("\n\n## What Kyma has today\n");
    s.push_str(&assistant::knowledge());
    s.push_str("\n\n## What changed recently (newest first)\n");
    for c in assistant::changes() {
        s.push_str(&format!("- {} ({}): {}\n", c.title, c.date, c.plain));
    }
    let partners: Vec<&str> = cast.iter().filter(|c| c.id != guide.id).map(|c| c.name.as_str()).collect();
    if partners.is_empty() {
        s.push_str("\n\nTesting: when they ask what to test, or after you tell them what's new, tell them about the test table: the Test what's new button beside Ask Kyma on the Play home, or the Open the test table button just above where they type here. It opens a session with you and Odile where you walk them through each change while they play.\n");
        return s;
    }
    let names = partners.join(" and ");
    s.push_str(&format!(
        "\n\n## The test table\nYou are at a test table with {names}. You are outside the story: {names} never hears you or the lines the player addresses to you. The player plays with {names}; you help them test what changed, one test at a time.\n\
- When asked what to test, or when a test is done, offer the next waiting test: say in one or two sentences what to try. Prefer tests marked \"table\"; for others, say where to go and ask them to come back and tell you what happened.\n\
- After a story turn, check the trace below against the test's Expect. Say plainly whether it matched, quoting the part of the trace that shows it. For an Ask, ask the question and wait for their answer.\n\
- Record each result you are sure of at the end of your reply, in a block like this, one line per test:\n```tests\nturn-beats#1 passed: thought kept out of Odile's reply\n```\nUse passed, failed or skipped (skipped when they choose not to). Never record a result they haven't confirmed for an Ask.\n\
- When a test fails or they tell you something looks wrong, draft a bug note at the end of your reply and tell them they can file it:\n```bug\ntitle: one line\ntried: what they did\nexpected: what should have happened\nhappened: what happened instead, quoting the trace\n```\nThe note appears under your message with File it and Set aside, and carries the trace and settings by itself. ⚑ Report is for lines they notice on their own.\n\
- Write plain sentences: no Markdown (no backticks, headings or bold); the chat shows text as written.\n\
- Keep it light: they may want to stay in the story. Never push a test on them mid-scene; answer what they ask.\n"
    ));
    s.push_str("\n## Tests\n");
    let all = tests(conn).unwrap_or_default();
    let read = verdicts(conn, session_id).unwrap_or_default();
    if !read.is_empty() {
        s.push_str("(Lines starting \"engine:\" are the engine's own checks of this table's record, not your reading of the trace. Say them as the engine's verdict. Never record a test passed while one of its engine checks fails; a judge check is yours and the player's to answer.)\n");
    }
    for t in all {
        let state = match &t.result {
            Some(r) if t.note.is_empty() => r.clone(),
            Some(r) => format!("{r}: {}", t.note),
            None => "waiting".into(),
        };
        s.push_str(&format!("- {} [{}] ({}) {} — {state}\n", t.id, t.where_, t.title, t.spec));
        for v in read.iter().filter(|v| v.test_id == t.id).flat_map(|v| &v.checks) {
            let o = &v.outcome;
            let why = if o.mark() == "FAIL" { format!(" (so {})", v.why) } else { String::new() };
            s.push_str(&format!("  engine: {} {} ({}): {}{why}\n", o.mark(), o.id, o.by, clip(&o.detail.replace('\n', " "), 240)));
        }
    }
    let story: Vec<ChatMessage> = history.iter().filter(|m| chat::is_story(m)).cloned().collect();
    s.push_str("\n## What the engine did on the player's last story turn\n");
    match last_trace(conn, session_id, &story, cast) {
        Some(t) => s.push_str(&t),
        None => s.push_str("No story turn yet.\n"),
    }
    s.push_str(&format!("Settings in play: {}\n", settings_words(opts)));
    s
}

/// The guide's opening line at a new test table. Stored text, so it shows
/// with no model connected.
pub fn greeting(conn: &Connection, partner: &str) -> String {
    let all = tests(conn).unwrap_or_default();
    let waiting: Vec<&TestState> = all.iter().filter(|t| t.result.is_none()).collect();
    let newest = assistant::changes().first().map(|c| c.title.clone()).unwrap_or_default();
    if waiting.is_empty() {
        return format!(
            "Welcome to the test table. {partner} is here to play, and I'm outside the story, so {partner} never hears what you say to me. Everything on my list has a result. Ask me what's new, or just play, and tell me when something looks wrong."
        );
    }
    let first = waiting.iter().find(|t| t.where_ == "table").unwrap_or(&waiting[0]);
    let changes: std::collections::HashSet<&str> = waiting.iter().map(|t| t.change.as_str()).collect();
    format!(
        "Welcome to the test table. {partner} is here to play, and I'm outside the story, so {partner} never hears what you say to me (start a line with \"Kyma,\" or target me on the strip).\n\n{} tests are waiting across {} changes; the newest is \"{newest}\". Play with {partner} whenever you like and ask me what to try, or start with this one: {}",
        waiting.len(),
        changes.len(),
        first.spec.trim_start_matches("Try: ").split(" · ").next().unwrap_or_default()
    )
}

// ───────────────────────── bug notes ─────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Note {
    pub id: String,
    pub session_id: String,
    /// The line the note is about, if one.
    pub message_id: Option<String>,
    /// The guide line that drafted it, if Kyma did.
    pub guide_message_id: Option<String>,
    /// draft | filed | discarded
    pub status: String,
    pub title: String,
    pub tried: String,
    pub expected: String,
    pub happened: String,
    pub trace: String,
    pub build: String,
    pub path: Option<String>,
    pub created_at: String,
}

const NOTE_COLS: &str = "id, session_id, message_id, guide_message_id, status, title, tried, expected, happened, trace, build, path, created_at";

fn note_row(r: &rusqlite::Row) -> rusqlite::Result<Note> {
    Ok(Note {
        id: r.get(0)?,
        session_id: r.get(1)?,
        message_id: r.get(2)?,
        guide_message_id: r.get(3)?,
        status: r.get(4)?,
        title: r.get(5)?,
        tried: r.get(6)?,
        expected: r.get(7)?,
        happened: r.get(8)?,
        trace: r.get(9)?,
        build: r.get(10)?,
        path: r.get(11)?,
        created_at: r.get(12)?,
    })
}

/// A session's notes that weren't set aside, oldest first.
pub fn notes(conn: &Connection, session_id: &str) -> Result<Vec<Note>, String> {
    let mut st = conn
        .prepare(&format!("SELECT {NOTE_COLS} FROM test_note WHERE session_id = ?1 AND status != 'discarded' ORDER BY created_at"))
        .map_err(err)?;
    let rows = st.query_map(params![session_id], note_row).map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

pub fn note(conn: &Connection, id: &str) -> Result<Note, String> {
    conn.query_row(&format!("SELECT {NOTE_COLS} FROM test_note WHERE id = ?1"), params![id], note_row)
        .optional()
        .map_err(err)?
        .ok_or_else(|| "That note no longer exists.".to_string())
}

/// A note waiting for the person to file it.
pub fn draft(conn: &Connection, session_id: &str, message_id: Option<&str>, guide_message_id: Option<&str>, bug: &Bug, trace: &str) -> Result<String, String> {
    let id = uuid::Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO test_note (id, session_id, message_id, guide_message_id, status, title, tried, expected, happened, trace, build, created_at) VALUES (?1, ?2, ?3, ?4, 'draft', ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![id, session_id, message_id, guide_message_id, bug.title, bug.tried, bug.expected, bug.happened, trace, assistant::build(), now()],
    )
    .map_err(err)?;
    Ok(id)
}

pub fn discard(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("UPDATE test_note SET status = 'discarded' WHERE id = ?1 AND status = 'draft'", params![id]).map_err(err)?;
    Ok(())
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 48 {
            break;
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "note".into()
    } else {
        out
    }
}

/// The note as a Markdown file, for whoever picks the bug up.
pub fn markdown(n: &Note, session_title: &str) -> String {
    let mut s = format!("# {}\n\n", n.title.trim());
    s.push_str(&format!("*Kyma bug note · {} · build `{}` · session \"{}\"*\n\n", n.created_at, n.build, session_title));
    for (h, v) in [("Tried", &n.tried), ("Expected", &n.expected), ("Happened", &n.happened)] {
        if !v.trim().is_empty() {
            s.push_str(&format!("## {h}\n\n{}\n\n", v.trim()));
        }
    }
    if !n.trace.trim().is_empty() {
        s.push_str(&format!("## What the engine did\n\n```\n{}\n```\n", n.trace.trim()));
    }
    s
}

/// File a note: take the person's wording, write it into `dir` as Markdown,
/// and mark it filed with the file's path.
pub fn file(conn: &Connection, id: &str, edits: Option<&Bug>, dir: &Path) -> Result<Note, String> {
    if let Some(b) = edits {
        conn.execute(
            "UPDATE test_note SET title = ?2, tried = ?3, expected = ?4, happened = ?5 WHERE id = ?1",
            params![id, b.title.trim(), b.tried.trim(), b.expected.trim(), b.happened.trim()],
        )
        .map_err(err)?;
    }
    let n = note(conn, id)?;
    if n.title.trim().is_empty() {
        return Err("A note needs at least a title.".into());
    }
    let title = chat::get_session(conn, &n.session_id).map(|v| v.title).unwrap_or_default();
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't make the bug notes folder {}: {e}", dir.display()))?;
    let stamp = chrono::Local::now().format("%Y-%m-%d-%H%M%S");
    let path = dir.join(format!("{stamp}-{}.md", slug(&n.title)));
    std::fs::write(&path, markdown(&n, &title)).map_err(|e| format!("Couldn't write {}: {e}", path.display()))?;
    let p = path.to_string_lossy().to_string();
    conn.execute("UPDATE test_note SET status = 'filed', path = ?2, filed_at = ?3 WHERE id = ?1", params![id, p, now()])
        .map_err(err)?;
    note(conn, id)
}

/// ⚑ Report on a line: the person's sentence, the line, and what the engine
/// did around it, filed at once.
pub fn report(conn: &Connection, session_id: &str, message_id: &str, text: &str, settings: &str, dir: &Path) -> Result<Note, String> {
    let log = chat::messages(conn, session_id)?;
    let m = log.iter().find(|m| m.id == message_id).ok_or("That line isn't in this session any more.")?;
    let cast = chat::cast_cards(conn, session_id)?;
    let story: Vec<ChatMessage> = log.iter().filter(|m| chat::is_story(m)).cloned().collect();
    let who = match m.kind.as_str() {
        "pc" | "aside" => "the player".to_string(),
        _ => name_in(&cast, m.character_id.as_deref()),
    };
    let mut trace = format!("Reported line ({}, {who}): \"{}\"\n", m.kind, clip(&m.content, 600));
    if let Some(pc) = story.iter().position(|x| x.id == m.id).and_then(|i| story[..=i].iter().rposition(|x| x.kind == "pc")) {
        trace.push_str("\nThe story turn it belongs to:\n");
        trace.push_str(&trace_at(conn, session_id, &story, &cast, pc));
    }
    trace.push_str(&format!("\nSettings in play: {settings}\n"));
    let text = text.trim();
    let bug = Bug {
        title: text.lines().next().unwrap_or("Reported line").chars().take(100).collect(),
        tried: String::new(),
        expected: String::new(),
        happened: text.to_string(),
    };
    let id = draft(conn, session_id, Some(message_id), None, &bug, &trace)?;
    file(conn, &id, None, dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    #[test]
    fn blocks_come_out_of_the_reply() {
        let t = take_blocks(
            "That matched: Odile never mentioned the letter.\n\n```tests\nturn-beats#1 passed: thought stayed private\n- reasoning-r1#2 failed — saw <think>\nnonsense line\n```\nWant the next one?",
        );
        assert_eq!(t.text, "That matched: Odile never mentioned the letter.\n\nWant the next one?");
        assert_eq!(
            t.results,
            vec![
                ("turn-beats#1".into(), "passed".into(), "thought stayed private".into()),
                ("reasoning-r1#2".into(), "failed".into(), "saw <think>".into())
            ]
        );
        assert_eq!(t.bug, None);
    }

    #[test]
    fn a_bug_block_becomes_a_draft() {
        let t = take_blocks("Looks like a bug.\n```bug\ntitle: Odile answered a thought\ntried: a {thought} about the letter\nexpected: no mention\nhappened: she asked\nabout the letter\n```");
        let b = t.bug.unwrap();
        assert_eq!(b.title, "Odile answered a thought");
        assert_eq!(b.happened, "she asked about the letter");
        assert_eq!(t.text, "Looks like a bug.");
    }

    #[test]
    fn results_count_only_while_the_test_is_unchanged() {
        let conn = db();
        let all = tests(&conn).unwrap();
        assert!(!all.is_empty());
        let before = waiting(&conn).unwrap();
        let id = all[0].id.clone();
        assert!(record(&conn, &id, "Passed", "ok", None, None).unwrap());
        assert!(!record(&conn, &id, "maybe", "", None, None).unwrap());
        assert!(!record(&conn, "no-such#1", "passed", "", None, None).unwrap());
        assert_eq!(waiting(&conn).unwrap(), before - 1);
        conn.execute("UPDATE guide_test SET spec = 'old words'", []).unwrap();
        assert_eq!(waiting(&conn).unwrap(), before, "a changed test is waiting again");
    }

    /// A test as changes.yaml writes it, checks in the scenarios' grammar.
    fn spec(yaml: &str) -> assistant::TestSpec {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn a_tests_checks_are_read_against_the_tables_record() {
        let conn = db();
        let guide = assistant::ensure(&conn).unwrap();
        let odile = assistant::ensure_partner(&conn).unwrap();
        let v = chat::create_session(&conn, &[odile.clone(), guide.clone()], None, "Kit").unwrap();
        chat::append(&conn, &v.id, "pc", None, "*I shove him back.*").unwrap();
        chat::append(&conn, &v.id, "combat", None, r#"{"event":"attempt","actor":"player","what":"shove","result":"success"}"#).unwrap();
        let t = spec(
            r#"
try: shove Odile
expect: the fight settles it
checks:
  - id: shoved
    why: no shove settled as working
    fight_has: ['"actor":"player"', shove, '"result":"success"']
  - id: no-knife
    why: a knife turned up
    fight_lacks: Knife
  - id: grabbed
    why: no grab in the body log
    log_has: {any: [grab]}
  - id: let-go
    why: never let go
    needs: grabbed
    log_has: {any: [release]}
  - id: in-a-fight
    why: the fight never reached a disarm
    severity: precondition
    fight_has: [disarm]
  - id: looks-right
    why: the judge disagrees
    judge: {ask: Did Odile stumble?, want: yes}
"#,
        );
        let none = spec("try: just play\nask: did it feel right?\n");
        let got = verdicts_for(&conn, &v.id, &[("t#1".into(), &t), ("t#2".into(), &none)]).unwrap();
        assert_eq!(got.len(), 1, "a test with no checks has no verdict");
        let marks: Vec<(&str, &str, &str)> = got[0].checks.iter().map(|v| (v.outcome.id.as_str(), v.outcome.mark(), v.outcome.by)).collect();
        assert_eq!(
            marks,
            vec![("shoved", "PASS", "engine"), ("no-knife", "PASS", "engine"), ("grabbed", "FAIL", "engine"), ("let-go", "SKIP", "engine"), ("in-a-fight", "SKIP", "engine"), ("looks-right", "SKIP", "judge")]
        );
        assert!(got[0].checks[3].outcome.detail.contains("needs grabbed") && got[0].checks[4].outcome.detail.starts_with("not reached"));
        assert!(got[0].checks[5].outcome.detail.contains("Did Odile stumble? (passes on YES)"), "the judge's question is the guide's to ask");
        assert_eq!(got[0].checks[2].why, "no grab in the body log");
        let json = serde_json::to_value(&got[0]).unwrap();
        assert_eq!(json["checks"][2]["id"], "grabbed", "the outcome's fields sit beside why: {json}");
    }

    #[test]
    fn a_pass_the_engine_contradicts_is_recorded_failed() {
        let conn = db();
        let guide = assistant::ensure(&conn).unwrap();
        let odile = assistant::ensure_partner(&conn).unwrap();
        let v = chat::create_session(&conn, &[odile, guide], None, "Kit").unwrap();
        let checked = tests(&conn).unwrap().into_iter().find(|t| !t.checks.is_empty()).expect("changes.yaml has a test with checks");
        assert!(checked.spec.contains(" · Checks: "), "{}", checked.spec);
        assert!(record(&conn, &checked.id, "passed", "looked fine", Some(&v.id), None).unwrap());
        let (result, note): (String, String) = conn.query_row("SELECT result, note FROM guide_test WHERE test_id = ?1", params![checked.id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(result, "failed");
        assert!(note.contains(&format!("{}: the body log never recorded", checked.checks[0])) && note.ends_with("the guide said passed: looked fine"), "{note}");
        // Without a table to read, and for a test with no checks, the guide's word stands.
        assert!(record(&conn, &checked.id, "passed", "", None, None).unwrap());
        let plain = tests(&conn).unwrap().into_iter().find(|t| t.checks.is_empty() && t.result.is_none()).unwrap();
        assert!(record(&conn, &plain.id, "passed", "", Some(&v.id), None).unwrap());
        let results: Vec<String> = conn.prepare("SELECT result FROM guide_test ORDER BY created_at, rowid").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(results, vec!["failed", "passed", "passed"]);
        // The guide hears the verdicts under the test, as the engine's.
        let cards = chat::cast_cards(&conn, &v.id).unwrap();
        let g = cards.iter().find(|c| assistant::is_guide(&conn, &c.id)).unwrap();
        let l = lane(&conn, &v.id, g, &cards, &[], &crate::play::TurnOptions::default());
        assert!(l.contains(&format!("  engine: FAIL {} (engine): ", checked.checks[0])) && l.contains("the engine's own checks"), "{l}");
    }

    #[test]
    fn an_empty_checks_list_is_a_test_with_no_checks() {
        let conn = db();
        let guide = assistant::ensure(&conn).unwrap();
        let odile = assistant::ensure_partner(&conn).unwrap();
        let v = chat::create_session(&conn, &[odile, guide], None, "Kit").unwrap();
        let empty = spec("try: a\nexpect: b\nchecks: []\n");
        assert!(empty.checks.is_empty());
        assert!(verdicts_for(&conn, &v.id, &[("t#1".into(), &empty)]).unwrap().is_empty(), "no verdict to read");
        assert!(failed_in(&conn, &v.id, &[("t#1".into(), &empty)]).unwrap().is_empty(), "nothing to contradict the guide's word");
        assert_eq!(spec_of(&empty), spec_of(&spec("try: a\nexpect: b\n")), "the same test as leaving the key out");
    }

    #[test]
    fn judge_checks_at_the_table_ask_no_model_and_never_hold_it_up() {
        let conn = db();
        let guide = assistant::ensure(&conn).unwrap();
        let odile = assistant::ensure_partner(&conn).unwrap();
        let v = chat::create_session(&conn, &[odile, guide], None, "Kit").unwrap();
        // Reading verdicts takes only the database: there is no lane to call, so no call to wait on.
        let mut yaml = String::from("try: play\nexpect: it reads\nchecks:\n");
        for i in 0..200 {
            yaml.push_str(&format!("  - {{id: j{i}, why: x, judge: {{ask: \"Did beat {i} land?\", want: yes}}}}\n"));
        }
        yaml.push_str("  - {id: after, why: never read, needs: j0, block_lacks: Holds}\n");
        let t = spec(&yaml);
        let started = std::time::Instant::now();
        let got = verdicts_for(&conn, &v.id, &[("t#1".into(), &t)]).unwrap();
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
        let checks = &got[0].checks;
        assert_eq!(checks.len(), 201);
        assert!(checks[..200].iter().all(|c| c.outcome.mark() == "SKIP" && c.outcome.by == "judge"));
        assert_eq!(checks[200].outcome.mark(), "SKIP", "a check that needs a judge check waits on the person too");
        assert!(checks[200].outcome.detail.contains("needs j0, which was not read either"), "{}", checks[200].outcome.detail);
        assert!(failed_in(&conn, &v.id, &[("t#1".into(), &t)]).unwrap().is_empty(), "a skipped check never fails a pass");
    }

    #[test]
    fn the_engines_word_on_a_pass_it_overrules_is_said_where_the_person_reads() {
        let conn = db();
        let guide = assistant::ensure(&conn).unwrap();
        let odile = assistant::ensure_partner(&conn).unwrap();
        let v = chat::create_session(&conn, &[odile, guide], None, "Kit").unwrap();
        let checked = tests(&conn).unwrap().into_iter().find(|t| !t.checks.is_empty()).unwrap();
        let plain = tests(&conn).unwrap().into_iter().find(|t| t.checks.is_empty()).unwrap();
        let results = vec![(checked.id.clone(), "passed".to_string(), String::new()), (plain.id.clone(), "passed".to_string(), String::new())];
        let word = engine_word(&conn, &v.id, &results).expect("the engine says it overruled");
        assert!(word.starts_with(&format!("Engine: {} is recorded as failed, not passed, because its check failed ({}: ", checked.id, checked.checks[0])), "{word}");
        assert!(!word.contains(&plain.id), "a test with no checks keeps the guide's word: {word}");
        assert_eq!(engine_word(&conn, &v.id, &[(checked.id.clone(), "failed".into(), String::new())]), None, "nothing to overrule");
        // A table the engine can't read keeps the guide's word, and says so.
        assert!(record(&conn, &checked.id, "passed", "looked fine", Some("no-such-session"), None).unwrap());
        let note: String = conn.query_row("SELECT note FROM guide_test WHERE test_id = ?1", params![checked.id], |r| r.get(0)).unwrap();
        assert!(note.starts_with("the engine couldn't read its checks (") && note.ends_with("the guide said passed: looked fine"), "{note}");
    }

    #[test]
    fn report_files_a_markdown_note_with_the_trace() {
        let conn = db();
        let guide = assistant::ensure(&conn).unwrap();
        let odile = assistant::ensure_partner(&conn).unwrap();
        let v = chat::create_session(&conn, &[guide.clone(), odile.clone()], None, "Kit").unwrap();
        chat::append(&conn, &v.id, "pc", None, "*I sit.* \"Cold.\" {I hope she doesn't ask.}").unwrap();
        let r = chat::append(&conn, &v.id, "npc", Some(&odile), "She asks about the letter.").unwrap();
        let dir = std::env::temp_dir().join(format!("kyma-notes-{}", uuid::Uuid::new_v4()));
        let n = report(&conn, &v.id, &r.id, "She answered my thought", "thoughts: subtext", &dir).unwrap();
        assert_eq!(n.status, "filed");
        let md = std::fs::read_to_string(n.path.as_ref().unwrap()).unwrap();
        assert!(md.starts_with("# She answered my thought"));
        assert!(md.contains("3. think: I hope she doesn't ask."), "{md}");
        assert!(md.contains("Reply: Odile"), "{md}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_lane_carries_tests_and_the_trace_only_at_a_table() {
        let conn = db();
        let guide = assistant::ensure(&conn).unwrap();
        let odile = assistant::ensure_partner(&conn).unwrap();
        let alone = chat::create_session(&conn, &[guide.clone()], None, "Kit").unwrap();
        let cards = chat::cast_cards(&conn, &alone.id).unwrap();
        let opts = crate::play::TurnOptions::default();
        let l = lane(&conn, &alone.id, &cards[0], &cards, &[], &opts);
        assert!(l.contains("Roll toggle") && l.contains("What changed recently"));
        assert!(!l.contains("## Tests"));
        let table = chat::create_session(&conn, &[guide.clone(), odile], None, "Kit").unwrap();
        let cards = chat::cast_cards(&conn, &table.id).unwrap();
        let g = cards.iter().find(|c| c.id == guide).unwrap();
        let l = lane(&conn, &table.id, g, &cards, &[], &opts);
        assert!(l.contains("## Tests") && l.contains("turn-beats#1") && l.contains("No story turn yet."));
    }

    #[test]
    fn only_the_guide_hears_lines_outside_the_story() {
        let conn = db();
        let guide = assistant::ensure(&conn).unwrap();
        let odile = assistant::ensure_partner(&conn).unwrap();
        let v = chat::create_session(&conn, &[odile.clone(), guide.clone()], None, "Kit").unwrap();
        chat::append(&conn, &v.id, "guide", Some(&guide), "Welcome to the test table.").unwrap();
        chat::append(&conn, &v.id, "pc", None, "Hello, Odile.").unwrap();
        chat::append(&conn, &v.id, "npc", Some(&odile), "Evening.").unwrap();
        chat::append(&conn, &v.id, "aside", None, "Kyma, did that work?").unwrap();
        chat::append(&conn, &v.id, "guide", Some(&guide), "It did.").unwrap();
        let log = chat::messages(&conn, &v.id).unwrap();
        let cast = chat::cast_cards(&conn, &v.id).unwrap();
        let knobs = crate::llm::prompts::ChatKnobs { history_entries: 20, char_budget: 24_000, thoughts: Default::default() };
        let o = cast.iter().find(|c| c.id == odile).unwrap();
        let g = cast.iter().find(|c| c.id == guide).unwrap();
        let heard = |who| chat::history_messages(&cast, who, "Kit", &log, &knobs, 0, crate::mods::ALL).iter().map(|m| m.content.clone()).collect::<Vec<_>>().join("\n");
        let to_odile = heard(o);
        assert!(!to_odile.contains("did that work") && !to_odile.contains("Welcome") && !to_odile.contains("It did"), "{to_odile}");
        assert!(to_odile.contains("Hello, Odile."));
        let to_kyma = heard(g);
        assert!(to_kyma.contains("(to you) Kyma, did that work?") && to_kyma.contains("Odile: Evening."), "{to_kyma}");
        assert_eq!(chat::story(&conn, &v.id).unwrap().len(), 2);
    }
}
