//! Session canon: the facts a story has established, kept by the engine so
//! the model stops forgetting and inventing over them (D-070 to D-089).
//!
//! A fact has a subject (a person, place, thing, event or rule), a state
//! (suggested, accepted, denied, shelved; D-074) and who established it. Facts
//! the model or the player state in play are recorded by a background pass
//! over the new lines; the player can also write one directly, which never
//! appears in the log (D-078). A fact recorded from a line lives and dies
//! with that line: Rewind hides the line, and the fact folds back with it.
//!
//! Scope is `session` until the author sends a fact to a world (D-084: world
//! canon is always the author's call). How strictly the session's own canon
//! is reviewed is the player's setting (`Control`).

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::chat::{self, ChatMessage};

/// library.db v20.
pub const SCHEMA_V20: &str = "
CREATE TABLE IF NOT EXISTS canon_fact (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES chat_session(id) ON DELETE CASCADE,
    subject TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'thing',
    text TEXT NOT NULL,
    state TEXT NOT NULL,
    scope TEXT NOT NULL DEFAULT 'session',
    established_by TEXT NOT NULL,
    source_message_id TEXT,
    conflicts_with TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS canon_fact_session ON canon_fact(session_id, subject);
CREATE TABLE IF NOT EXISTS canon_pass (
    session_id TEXT PRIMARY KEY REFERENCES chat_session(id) ON DELETE CASCADE,
    last_seq INTEGER NOT NULL
);
PRAGMA user_version = 20;
";

pub const STATES: [&str; 4] = ["suggested", "accepted", "denied", "shelved"];
pub const KINDS: [&str; 5] = ["person", "place", "thing", "event", "rule"];

/// How tightly the session's canon is held (Settings › Canon, D-084).
/// World canon is always the author's call, whatever this says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Control {
    /// Recorded as play goes and kept for this session; review when you like.
    #[default]
    Hybrid,
    /// The model's facts wait as suggested until you accept them.
    Strict,
    /// Nothing is recorded.
    Off,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Fact {
    pub id: String,
    pub subject: String,
    pub kind: String,
    pub text: String,
    pub state: String,
    pub scope: String,
    /// card | pc | npc | gm (gm: written by the player as author, not said in play).
    pub established_by: String,
    pub source_message_id: Option<String>,
    /// Position of the source line in the visible log (1-based), for "turn 51".
    pub source_turn: Option<usize>,
    /// Who spoke the source line.
    pub source_name: Option<String>,
    pub conflicts_with: Option<String>,
    pub created_at: String,
    /// Set backstage and not yet said in play (journal.rs v22): only the
    /// characters in `knows` can draw on it until a line reveals it.
    pub unsaid: bool,
    /// Character ids (or `pc`) who know an unsaid fact.
    pub knows: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CanonView {
    pub facts: Vec<Fact>,
    /// Facts waiting for the player (suggested).
    pub waiting: usize,
    /// Open contradictions: (newer fact, the fact it contradicts).
    pub contradictions: Vec<(String, String)>,
    /// A pass is due or running for this session (for a quiet "recording…").
    pub last_seq: i64,
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Every fact in a session that still stands: a fact from a hidden line has
/// folded back with it (Rewind), so it is left out everywhere. A set fact
/// that a line revealed goes back to set when that line is hidden: it was
/// never the line's to lose.
pub fn facts(conn: &Connection, session_id: &str) -> Result<Vec<Fact>, String> {
    let log = chat::messages(conn, session_id)?;
    let cast = chat::cast_cards(conn, session_id).unwrap_or_default();
    let user = chat::get_session(conn, session_id).map(|v| v.user_name).unwrap_or_default();
    let mut st = conn
        .prepare(
            "SELECT id, subject, kind, text, state, scope, established_by, source_message_id, conflicts_with, created_at, unsaid, knows
             FROM canon_fact WHERE session_id = ?1 ORDER BY created_at, rowid",
        )
        .map_err(err)?;
    let rows = st
        .query_map(params![session_id], |r| {
            let knows: String = r.get(11)?;
            Ok(Fact {
                id: r.get(0)?,
                subject: r.get(1)?,
                kind: r.get(2)?,
                text: r.get(3)?,
                state: r.get(4)?,
                scope: r.get(5)?,
                established_by: r.get(6)?,
                source_message_id: r.get(7)?,
                source_turn: None,
                source_name: None,
                conflicts_with: r.get(8)?,
                created_at: r.get(9)?,
                unsaid: r.get::<_, i64>(10)? != 0,
                knows: serde_json::from_str(&knows).unwrap_or_default(),
            })
        })
        .map_err(err)?;
    let mut out = Vec::new();
    for f in rows {
        let mut f = f.map_err(err)?;
        if let Some(src) = f.source_message_id.as_deref() {
            let Some(i) = log.iter().position(|m| m.id == src) else {
                // Revealed from a line that was since hidden: back to set.
                if f.established_by == "gm" {
                    f.source_message_id = None;
                    f.unsaid = true;
                    out.push(f);
                }
                continue;
            };
            f.source_turn = Some(i + 1);
            f.source_name = Some(speaker_name(&log[i], &cast, &user));
        }
        out.push(f);
    }
    // A contradiction whose other side folded back is no longer open.
    let ids: std::collections::HashSet<String> = out.iter().map(|f| f.id.clone()).collect();
    for f in out.iter_mut() {
        if f.conflicts_with.as_ref().is_some_and(|c| !ids.contains(c)) {
            f.conflicts_with = None;
        }
    }
    Ok(out)
}

fn speaker_name(m: &ChatMessage, cast: &[crate::library::CardView], user: &str) -> String {
    match m.kind.as_str() {
        "npc" => m
            .character_id
            .as_deref()
            .and_then(|id| cast.iter().find(|c| c.id == id))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Someone".into()),
        "scene" => "Narration".into(),
        "check" => "Roll".into(),
        "combat" => "Fight".into(),
        _ => if user.trim().is_empty() { "You".into() } else { user.to_string() },
    }
}

/// The story's book (D-258) as SillyTavern chat lore: its accepted facts said
/// in the open, one entry each, keyed by the subject. Suggested, shelved,
/// denied and unsaid facts stay in the story.
pub fn as_lorebook(conn: &Connection, session_id: &str, title: &str) -> Result<serde_json::Value, String> {
    let mut entries = serde_json::Map::new();
    for (i, f) in facts(conn, session_id)?.into_iter().filter(|f| f.state == "accepted" && !f.unsaid).enumerate() {
        entries.insert(
            i.to_string(),
            serde_json::json!({
                "uid": i, "key": [f.subject], "keysecondary": [], "comment": f.subject, "content": f.text,
                "constant": false, "selective": true, "order": 100, "position": 0, "disable": false,
                "extensions": {"kyma": {"story": session_id, "fact": f.id, "kind": f.kind}},
            }),
        );
    }
    Ok(serde_json::json!({ "name": title, "entries": entries }))
}

pub fn view(conn: &Connection, session_id: &str) -> Result<CanonView, String> {
    let facts = facts(conn, session_id)?;
    let waiting = facts.iter().filter(|f| f.state == "suggested").count();
    let contradictions = facts
        .iter()
        .filter_map(|f| f.conflicts_with.clone().map(|c| (f.id.clone(), c)))
        .collect();
    Ok(CanonView { facts, waiting, contradictions, last_seq: last_seq(conn, session_id) })
}

pub fn last_seq(conn: &Connection, session_id: &str) -> i64 {
    conn.query_row("SELECT last_seq FROM canon_pass WHERE session_id = ?1", params![session_id], |r| r.get(0))
        .optional()
        .ok()
        .flatten()
        .unwrap_or(0)
}

pub fn set_last_seq(conn: &Connection, session_id: &str, seq: i64) -> Result<(), String> {
    conn.execute(
        "INSERT INTO canon_pass (session_id, last_seq) VALUES (?1, ?2)
         ON CONFLICT(session_id) DO UPDATE SET last_seq = excluded.last_seq",
        params![session_id, seq],
    )
    .map_err(err)?;
    Ok(())
}

fn clean_kind(kind: &str) -> String {
    let k = kind.trim().to_lowercase();
    if KINDS.contains(&k.as_str()) { k } else { "thing".into() }
}

/// Add a fact. `source` is the line it came from, if any; a fact the player
/// writes as author has none and never shows in the log (D-078).
#[allow(clippy::too_many_arguments)]
pub fn add(
    conn: &Connection,
    session_id: &str,
    subject: &str,
    kind: &str,
    text: &str,
    state: &str,
    established_by: &str,
    source: Option<&str>,
    conflicts_with: Option<&str>,
) -> Result<String, String> {
    let subject = subject.trim();
    let text = text.trim();
    if subject.is_empty() || text.is_empty() {
        return Err("A fact needs a subject and some words.".into());
    }
    if !STATES.contains(&state) {
        return Err(format!("Unknown state: {state}"));
    }
    let id = uuid::Uuid::new_v4().to_string();
    let at = now();
    conn.execute(
        "INSERT INTO canon_fact (id, session_id, subject, kind, text, state, established_by, source_message_id, conflicts_with, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
        params![id, session_id, subject, clean_kind(kind), text, state, established_by, source, conflicts_with, at],
    )
    .map_err(err)?;
    Ok(id)
}

/// Accept, deny, shelve, or send back to suggested.
pub fn set_state(conn: &Connection, id: &str, state: &str) -> Result<(), String> {
    if !STATES.contains(&state) {
        return Err(format!("Unknown state: {state}"));
    }
    conn.execute("UPDATE canon_fact SET state = ?2, updated_at = ?3 WHERE id = ?1", params![id, state, now()])
        .map_err(err)?;
    Ok(())
}

pub fn edit(conn: &Connection, id: &str, subject: &str, kind: &str, text: &str) -> Result<(), String> {
    if subject.trim().is_empty() || text.trim().is_empty() {
        return Err("A fact needs a subject and some words.".into());
    }
    conn.execute(
        "UPDATE canon_fact SET subject = ?2, kind = ?3, text = ?4, updated_at = ?5 WHERE id = ?1",
        params![id, subject.trim(), clean_kind(kind), text.trim(), now()],
    )
    .map_err(err)?;
    Ok(())
}

/// A fact the player wrote as author can be removed; recorded facts are
/// denied or shelved instead, so the record of play stays whole.
pub fn remove(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM canon_fact WHERE id = ?1 AND source_message_id IS NULL", params![id])
        .map_err(err)?;
    Ok(())
}

/// Settle a contradiction (r4 §2): `wrong` means the older fact was a
/// mistake, so it is denied and the newer one stands; `changed` means
/// something happened in the story, so both stand at their own times;
/// `keep` means the newer one is the mistake, so it is denied.
pub fn resolve(conn: &Connection, id: &str, how: &str) -> Result<(), String> {
    let other: Option<String> = conn
        .query_row("SELECT conflicts_with FROM canon_fact WHERE id = ?1", params![id], |r| r.get(0))
        .optional()
        .map_err(err)?
        .flatten();
    let Some(other) = other else { return Ok(()) };
    match how {
        "wrong" => {
            set_state(conn, &other, "denied")?;
            set_state(conn, id, "accepted")?;
        }
        "keep" => set_state(conn, id, "denied")?,
        "changed" => set_state(conn, id, "accepted")?,
        _ => return Err(format!("Unknown answer: {how}")),
    }
    conn.execute("UPDATE canon_fact SET conflicts_with = NULL, updated_at = ?2 WHERE id = ?1", params![id, now()])
        .map_err(err)?;
    Ok(())
}

// ───────────────────────── the recording pass ─────────────────────────

/// Lines since the last pass before another is worth a model call.
pub const PASS_EVERY: usize = 3;
/// Lines of earlier context shown with the new ones, so a reference reads.
const CONTEXT_LINES: usize = 4;
const MAX_FACTS_SHOWN: usize = 80;

/// The visible lines a pass should read: the ones after `last_seq`, or
/// `None` when fewer than `min_new` have arrived.
#[cfg(test)]
pub fn due(log: &[ChatMessage], last_seq: i64, min_new: usize) -> Option<(usize, &[ChatMessage])> {
    due_window(log, last_seq, min_new, usize::MAX)
}

/// As `due`, reading at most `max_new` new lines: a long log (an imported
/// chat) is read a stretch at a time.
pub fn due_window(log: &[ChatMessage], last_seq: i64, min_new: usize, max_new: usize) -> Option<(usize, &[ChatMessage])> {
    let first_new = log.iter().position(|m| m.seq > last_seq)?;
    let new = log.len() - first_new;
    if new < min_new.max(1) {
        return None;
    }
    let start = first_new.saturating_sub(CONTEXT_LINES);
    let end = first_new + new.min(max_new.max(1));
    Some((first_new, &log[start..end]))
}

/// The prompt for one pass. Lines are numbered by their place in the log;
/// facts already held are listed with short ids so the model can name a
/// contradiction rather than judge the whole story (FlawedFictions: models
/// are weak at that; r4 §2 checks pairwise against same-subject facts).
pub fn pass_prompt(
    log_slice: &[ChatMessage],
    slice_start_turn: usize,
    first_new_turn: usize,
    names: &dyn Fn(&ChatMessage) -> String,
    held: &[Fact],
    secrets: &[Fact],
) -> String {
    let mut p = String::from(
        "You keep the canon for a role-play story: the facts the story has established about its people, places, things, events and rules.\n\n",
    );
    let shown: Vec<&Fact> = held
        .iter()
        .filter(|f| f.state != "shelved")
        .rev()
        .take(MAX_FACTS_SHOWN)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if shown.is_empty() {
        p.push_str("No facts are recorded yet.\n\n");
    } else {
        p.push_str("Facts already recorded (id, subject: fact):\n");
        for (i, f) in shown.iter().enumerate() {
            let mark = if f.state == "denied" { " [NOT TRUE in this story]" } else { "" };
            p.push_str(&format!("f{} {}: {}{}\n", i + 1, f.subject, f.text, mark));
        }
        p.push('\n');
    }
    if !secrets.is_empty() {
        p.push_str(
            "Set backstage, not yet said in play (s1, s2 ...). These are not recorded facts. Only a line below that reveals one makes it true in the story.\n",
        );
        for (i, f) in secrets.iter().enumerate() {
            p.push_str(&format!("s{} {}: {}\n", i + 1, f.subject, f.text));
        }
        p.push('\n');
    }
    p.push_str("The story so far, recent lines (number. speaker: text):\n");
    for (i, m) in log_slice.iter().enumerate() {
        let n = slice_start_turn + i;
        let text = crate::turn::heard(m);
        let text = if m.kind == "check" {
            crate::checks::of(m).map(|c| crate::checks::model_line(&c)).unwrap_or(text)
        } else {
            text
        };
        p.push_str(&format!("{n}. {}: {}\n", names(m), text.replace('\n', " ")));
    }
    p.push_str(&format!(
        "\nList the NEW durable facts established in lines {first_new_turn} onward: names given, who someone is to whom, \
what a place is, who holds an object, what someone wears after a change, a decision, a rule of the world, an event that \
happened. Leave out passing actions, feelings of the moment, dialogue tone, anything already recorded above, and anything \
said only out of character in ((double parentheses)). One fact per item, a short plain sentence that stands on its own.\n\
If a new fact contradicts a recorded one, give that fact's id in \"contradicts\" (like \"f3\"). If two of the new lines \
disagree (one person says a thing and another denies it, or a reply overrides what the player established), record both \
facts and give the later one \"contradicts\": \"n\" plus the earlier one's place in your list (like \"n1\" for your first item). \
A change that happens in the story (a relationship turns, someone changes clothes) is still a contradiction of the old fact; \
say so, and the player decides. Never settle a disagreement yourself by recording only one side.\n\
If a new line reveals one of the set-backstage facts (s1, s2 ...), give that id in \"reveals\" on the item that says it, \
like \"s2\", and do not list the fact again as a new one. A line reveals a set fact only when it is said or shown in the story, \
not when it is merely near it.\n\n\
Answer with only a fenced block:\n```facts\n[{{\"subject\": \"Jahani\", \"kind\": \"person\", \"fact\": \"Jahani keeps the temple's initiates.\", \"line\": {first_new_turn}, \"by\": \"npc\", \"contradicts\": null, \"reveals\": null}}]\n```\n\
kind is one of person, place, thing, event, rule. by is \"pc\" when the player's own line established it, otherwise \"npc\". \
If nothing new was established, answer with an empty list.",
    ));
    p
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Found {
    pub subject: String,
    #[serde(default)]
    pub kind: String,
    pub fact: String,
    #[serde(default)]
    pub line: Option<usize>,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub contradicts: Option<String>,
    /// "s2": this line reveals a fact set backstage (`secrets_to_pass` order).
    #[serde(default)]
    pub reveals: Option<String>,
}

/// Read a pass's answer. Accepts a ```facts or ```json block, or a bare
/// JSON list; an empty list is a fine answer.
pub fn parse_found(text: &str) -> Result<Vec<Found>, String> {
    let body = ["```facts", "```json", "```"]
        .iter()
        .find_map(|tag| {
            let start = text.find(tag)? + tag.len();
            let end = text[start..].find("```")? + start;
            Some(text[start..end].trim())
        })
        .unwrap_or_else(|| text.trim());
    let body = match (body.find('['), body.rfind(']')) {
        (Some(a), Some(b)) if b > a => &body[a..=b],
        _ => return Err("No list of facts in the answer.".into()),
    };
    let found: Vec<Found> = serde_json::from_str(body).map_err(|e| format!("Facts not readable: {e}"))?;
    Ok(found
        .into_iter()
        .filter(|f| !f.subject.trim().is_empty() && !f.fact.trim().is_empty())
        .collect())
}

/// Store what a pass found. Model facts arrive as suggested under Strict and
/// accepted for this session under Hybrid; the player's own facts arrive
/// accepted (they still meet the contradiction check, D-073).
#[allow(clippy::too_many_arguments)]
pub fn store_found(
    conn: &Connection,
    session_id: &str,
    control: Control,
    found: &[Found],
    log: &[ChatMessage],
    shown: &[Fact],
    secrets: &[Fact],
    first_new_turn: usize,
) -> Result<usize, String> {
    let mut n = 0;
    // The id each item of the answer was stored under, by its place in the list.
    let mut stored: Vec<Option<String>> = Vec::new();
    let mut revealed: std::collections::HashSet<String> = std::collections::HashSet::new();
    for f in found {
        let turn = source_turn(f, log, first_new_turn);
        let Some(src) = log.get(turn.wrapping_sub(1)) else {
            stored.push(None);
            continue;
        };
        // "s2": a line said a fact that was set backstage. It is no longer
        // unsaid and now lives with the line that said it; it is not stored again.
        let secret = f.reveals.as_deref().map(str::trim).and_then(|r| r.strip_prefix('s')).and_then(|i| i.parse::<usize>().ok()).and_then(|i| i.checked_sub(1)).and_then(|i| secrets.get(i));
        if let Some(sec) = secret {
            if revealed.insert(sec.id.clone()) {
                conn.execute(
                    "UPDATE canon_fact SET unsaid = 0, source_message_id = ?2, updated_at = ?3 WHERE id = ?1",
                    params![sec.id, src.id, now()],
                )
                .map_err(err)?;
                n += 1;
                stored.push(Some(sec.id.clone()));
            } else {
                stored.push(None);
            }
            continue;
        }
        // Who established it is read from the line, not taken from the model.
        let by = if src.kind == "pc" { "pc" } else { "npc" };
        let state = match (by, control) {
            ("pc", _) | (_, Control::Hybrid) => "accepted",
            _ => "suggested",
        };
        // "f3": a recorded fact; "n1": an earlier item of this same answer.
        let conflicts = f.contradicts.as_deref().map(str::trim).and_then(|c| {
            let (list, i) = c.split_at(c.len().min(1));
            let i = i.parse::<usize>().ok()?.checked_sub(1)?;
            match list {
                "f" => shown.get(i).map(|h| h.id.clone()),
                "n" => stored.get(i).cloned().flatten(),
                _ => None,
            }
        });
        // A contradiction always waits for the player, whatever the setting.
        let state = if conflicts.is_some() { "suggested" } else { state };
        stored.push(Some(add(conn, session_id, &f.subject, &f.kind, &f.fact, state, by, Some(&src.id), conflicts.as_deref())?));
        n += 1;
    }
    Ok(n)
}

/// Rough stems (the first four letters of longer words), so "unbuckle"
/// and "unbuckled" meet.
fn words(text: &str) -> std::collections::HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 3)
        .map(|w| w.to_lowercase().chars().take(4).collect())
        .collect()
}

/// Which new line a fact came from. Models misnumber lines, so each new line
/// is scored by the words it shares with the fact (leaving out the subject's
/// own name, which every line about them repeats). The model's pick stands
/// unless another line shares at least twice as much.
fn source_turn(f: &Found, log: &[ChatMessage], first_new_turn: usize) -> usize {
    let name = words(&f.subject);
    let fact: std::collections::HashSet<String> = words(&f.fact).difference(&name).cloned().collect();
    let score = |t: usize| words(&log[t - 1].content).intersection(&fact).count();
    let claimed = f.line.filter(|t| *t >= first_new_turn.max(1) && *t <= log.len());
    let (mut best, mut most) = (log.len(), 0usize);
    for t in first_new_turn.max(1)..=log.len() {
        let n = score(t);
        if n > most {
            (best, most) = (t, n);
        }
    }
    match claimed {
        Some(t) if score(t) * 2 >= most => t,
        _ if most > 0 => best,
        Some(t) => t,
        None => log.len(),
    }
}

/// The facts a pass is shown, in the order `pass_prompt` numbers them. Set
/// backstage facts are left out; `secrets_to_pass` shows those.
pub fn shown_to_pass(held: &[Fact]) -> Vec<Fact> {
    let v: Vec<Fact> = held.iter().filter(|f| f.state != "shelved" && !f.unsaid).cloned().collect();
    let skip = v.len().saturating_sub(MAX_FACTS_SHOWN);
    v.into_iter().skip(skip).collect()
}

/// The set-backstage facts a pass is shown as `s1..sn`: a line that reveals
/// one is the only way it becomes true in the story.
pub fn secrets_to_pass(held: &[Fact]) -> Vec<Fact> {
    let v: Vec<Fact> = held.iter().filter(|f| f.state != "shelved" && f.unsaid).cloned().collect();
    let skip = v.len().saturating_sub(MAX_FACTS_SHOWN);
    v.into_iter().skip(skip).collect()
}

// ───────────────────────── what the model is told ─────────────────────────

/// Budget for the canon lane, in characters.
pub const LANE_CHARS: usize = 4_000;

/// The lore lane's canon: what is established, grouped by subject. Subjects
/// named in the recent lines come first, so a long canon spends its budget
/// where the scene is. Suggested facts go in marked unconfirmed (D-071);
/// denied facts go in as plainly not so; shelved facts stay out (D-074).
///
/// Facts set backstage and not yet said (`unsaid`) go only to the character
/// `speaker` who knows them, under their own heading; everyone else never
/// sees them (D-079, D-081).
pub fn lane(held: &[Fact], recent: &[ChatMessage], speaker: &str) -> String {
    let live: Vec<&Fact> = held.iter().filter(|f| f.state != "shelved").collect();
    let public: Vec<&Fact> = live.iter().copied().filter(|f| !f.unsaid).collect();
    let private: Vec<&Fact> = live
        .iter()
        .copied()
        .filter(|f| f.unsaid && !speaker.is_empty() && f.knows.iter().any(|k| k == speaker))
        .collect();
    if public.is_empty() && private.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    if !public.is_empty() {
        let recent_text: String = recent.iter().rev().take(8).map(|m| m.content.to_lowercase()).collect::<Vec<_>>().join(" ");
        let mut subjects: Vec<String> = Vec::new();
        for f in &public {
            if !subjects.iter().any(|s| s.eq_ignore_ascii_case(&f.subject)) {
                subjects.push(f.subject.clone());
            }
        }
        // Stable: named-recently first, then the rest in order of first record.
        subjects.sort_by_key(|s| !recent_text.contains(&s.to_lowercase()));
        out.push_str(
            "\n\n## Established in this story\nKeep to these. Where a line is marked unconfirmed, it may still change. Where it says not so, it is not true in this story.\n",
        );
        let head = out.len();
        for s in subjects {
            let mut block = format!("\n{s}:\n");
            for f in public.iter().filter(|f| f.subject.eq_ignore_ascii_case(&s)) {
                block.push_str(&fact_line(f));
            }
            if out.len() + block.len() > LANE_CHARS && out.len() > head {
                break;
            }
            out.push_str(&block);
        }
    }
    if !private.is_empty() {
        let mut block = String::from(
            "\n\n## Known only to you\nOnly you know this, and nobody has said it yet. Let it show in what you do and say, without stating it outright:\n",
        );
        // Always in: the player set these, and they are few.
        for f in private {
            block.push_str(&fact_line(f));
        }
        out.push_str(&block);
    }
    out
}

fn fact_line(f: &Fact) -> String {
    match f.state.as_str() {
        "suggested" => format!("- {} (unconfirmed)\n", f.text),
        "denied" => format!("- Not so: {}\n", f.text),
        _ => format!("- {}\n", f.text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(seq: i64, kind: &str, content: &str) -> ChatMessage {
        ChatMessage {
            id: format!("m{seq}"),
            seq,
            kind: kind.into(),
            character_id: None,
            content: content.into(),
            created_at: String::new(),
            event_seq: None,
            edited: false,
            beat: None,
            test: false,
            turn: None,
        }
    }

    fn fact(id: &str, subject: &str, text: &str, state: &str) -> Fact {
        Fact {
            id: id.into(),
            subject: subject.into(),
            kind: "person".into(),
            text: text.into(),
            state: state.into(),
            scope: "session".into(),
            established_by: "npc".into(),
            source_message_id: None,
            source_turn: None,
            source_name: None,
            conflicts_with: None,
            created_at: String::new(),
            unsaid: false,
            knows: vec![],
        }
    }

    #[test]
    fn due_waits_for_enough_new_lines_and_adds_context() {
        let log: Vec<_> = (1..=10).map(|i| msg(i, "npc", "x")).collect();
        assert!(due(&log, 9, 3).is_none());
        let (first_new, slice) = due(&log, 7, 3).unwrap();
        assert_eq!(first_new, 7);
        assert_eq!(slice.len(), 7); // 4 context + 3 new
        assert_eq!(slice[0].seq, 4);
        assert!(due(&log, 10, 1).is_none());
        assert_eq!(due(&log, 0, 3).unwrap().1.len(), 10);
    }

    #[test]
    fn parses_fenced_bare_and_empty_answers() {
        let a = "Here.\n```facts\n[{\"subject\":\"Jahani\",\"kind\":\"person\",\"fact\":\"Jahani keeps the initiates.\",\"line\":3,\"by\":\"npc\",\"contradicts\":\"f2\"}]\n```";
        let f = parse_found(a).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].contradicts.as_deref(), Some("f2"));
        assert_eq!(parse_found("```facts\n[]\n```").unwrap(), vec![]);
        assert_eq!(parse_found("[{\"subject\":\"The temple\",\"fact\":\"It has no records.\"}]").unwrap().len(), 1);
        assert!(parse_found("nothing here").is_err());
        // Blank items are dropped, not stored.
        assert_eq!(parse_found("[{\"subject\":\"\",\"fact\":\"x\"}]").unwrap().len(), 0);
    }

    #[test]
    fn lane_orders_by_recent_mention_and_marks_states() {
        let held = vec![
            fact("a", "The temple", "The temple keeps no records of past New Moons.", "accepted"),
            fact("b", "Jahani", "Jahani keeps the initiates.", "suggested"),
            fact("c", "Jahani", "Jahani is Scarlett's brother.", "denied"),
            fact("d", "The sword", "Scarlett's sword is at the inn.", "shelved"),
        ];
        let recent = vec![msg(1, "pc", "I ask Jahani about the rite.")];
        let l = lane(&held, &recent, "");
        assert!(l.find("Jahani:").unwrap() < l.find("The temple:").unwrap());
        assert!(l.contains("Jahani keeps the initiates. (unconfirmed)"));
        assert!(l.contains("Not so: Jahani is Scarlett's brother."));
        assert!(!l.contains("sword"));
        assert_eq!(lane(&[fact("d", "x", "y", "shelved")], &recent, ""), "");
    }

    #[test]
    fn a_misnumbered_fact_is_credited_to_the_line_that_says_it() {
        let log = vec![
            msg(1, "npc", "In, in, before the river follows you."),
            msg(2, "pc", "Who keeps this temple?"),
            msg(3, "npc", "I do, love, these thirty years, broom and keys."),
        ];
        let f = |line| Found { subject: "Maud".into(), kind: "person".into(), fact: "Maud has kept the temple for thirty years.".into(), line, by: None, contradicts: None, reveals: None };
        assert_eq!(source_turn(&f(Some(1)), &log, 1), 3);
        assert_eq!(source_turn(&f(None), &log, 1), 3);
        // Close enough: the model's pick stands.
        let h = Found { subject: "Kit".into(), kind: "event".into(), fact: "Kit unbuckled the sword and handed it over.".into(), line: Some(2), by: None, contradicts: None, reveals: None };
        let log2 = vec![msg(1, "pc", "I unbuckle my sword and hand it to her."), msg(2, "npc", "Kit's sword, then. Maud leans the sword by the door.")];
        assert_eq!(source_turn(&h, &log2, 1), 1);
        // Nothing matches: the model's pick stands.
        let g = Found { subject: "Zed".into(), kind: "thing".into(), fact: "Zed.".into(), line: Some(2), by: None, contradicts: None, reveals: None };
        assert_eq!(source_turn(&g, &log, 1), 2);
    }

    #[test]
    fn lane_keeps_to_its_budget() {
        let held: Vec<Fact> = (0..400).map(|i| fact(&format!("f{i}"), &format!("Subject {i}"), &"word ".repeat(10), "accepted")).collect();
        let l = lane(&held, &[], "");
        assert!(l.len() <= LANE_CHARS + 200);
        assert!(l.contains("Subject 0:"));
    }

    #[test]
    fn prompt_numbers_lines_and_facts() {
        let log = vec![msg(1, "pc", "Hello."), msg(2, "npc", "I am Jahani.")];
        let held = vec![fact("a", "Jahani", "Jahani is old.", "accepted"), fact("b", "x", "y", "denied")];
        let p = pass_prompt(&log, 1, 2, &|m| if m.kind == "pc" { "Kit".into() } else { "Maud".into() }, &held, &[]);
        assert!(p.contains("f1 Jahani: Jahani is old."));
        assert!(p.contains("f2 x: y [NOT TRUE in this story]"));
        assert!(p.contains("1. Kit: Hello."));
        assert!(p.contains("2. Maud: I am Jahani."));
        assert!(p.contains("lines 2 onward"));
    }

    fn session() -> (Connection, String, String) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0",
            "data": {"name": "Maud", "description": "", "personality": "", "scenario": "", "first_mes": "", "mes_example": ""}}).to_string();
        let parsed = crate::library::parse_card(json.clone(), "json", "m.json".into(), json.into_bytes(), None).unwrap();
        let card = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added.remove(0).id;
        let s = chat::create_session(&conn, &[card.clone()], None, "Kit").unwrap();
        (conn, s.id, card)
    }

    #[test]
    fn store_follows_the_setting_and_folds_back_with_rewind() {
        let (conn, sid, card) = session();
        chat::append(&conn, &sid, "pc", None, "My name is Kit and I carry a sword.").unwrap();
        chat::append(&conn, &sid, "npc", Some(&card), "I'm Maud. Jahani keeps the initiates.").unwrap();
        let log = chat::messages(&conn, &sid).unwrap();
        let found = vec![
            Found { subject: "Kit".into(), kind: "person".into(), fact: "Kit carries a sword.".into(), line: Some(1), by: Some("npc".into()), contradicts: None, reveals: None },
            Found { subject: "Jahani".into(), kind: "person".into(), fact: "Jahani keeps the initiates.".into(), line: Some(2), by: Some("npc".into()), contradicts: None, reveals: None },
        ];
        // Strict: the model's fact waits; the player's own is accepted, and
        // credited from the line, not from what the model said.
        store_found(&conn, &sid, Control::Strict, &found, &log, &[], &[], 1).unwrap();
        let v = view(&conn, &sid).unwrap();
        assert_eq!(v.waiting, 1);
        let kit = v.facts.iter().find(|f| f.subject == "Kit").unwrap();
        assert_eq!((kit.state.as_str(), kit.established_by.as_str(), kit.source_turn), ("accepted", "pc", Some(1)));
        assert_eq!(v.facts.iter().find(|f| f.subject == "Jahani").unwrap().source_name.as_deref(), Some("Maud"));
        // Rewind to the first line: Jahani's fact folds back with Maud's line.
        chat::rewind_to(&conn, &sid, &log[0].id).unwrap();
        let v = view(&conn, &sid).unwrap();
        assert_eq!(v.facts.len(), 1);
        assert_eq!(v.waiting, 0);
        // Hybrid: a model fact is accepted for the session.
        chat::append(&conn, &sid, "npc", Some(&card), "The temple has no records.").unwrap();
        let log = chat::messages(&conn, &sid).unwrap();
        let f = vec![Found { subject: "The temple".into(), kind: "place".into(), fact: "The temple keeps no records.".into(), line: Some(2), by: None, contradicts: None, reveals: None }];
        store_found(&conn, &sid, Control::Hybrid, &f, &log, &[], &[], 2).unwrap();
        assert_eq!(view(&conn, &sid).unwrap().facts.iter().filter(|f| f.state == "accepted").count(), 2);
    }

    #[test]
    fn a_contradiction_waits_and_resolves_three_ways() {
        let (conn, sid, card) = session();
        chat::append(&conn, &sid, "npc", Some(&card), "Lord Vey applauds you.").unwrap();
        let log = chat::messages(&conn, &sid).unwrap();
        let old = add(&conn, &sid, "Lord Vey", "person", "Lord Vey admires Kit.", "accepted", "npc", Some(&log[0].id), None).unwrap();
        chat::append(&conn, &sid, "npc", Some(&card), "Lord Vey calls you a liar.").unwrap();
        let log = chat::messages(&conn, &sid).unwrap();
        let shown = shown_to_pass(&facts(&conn, &sid).unwrap());
        let f = vec![Found { subject: "Lord Vey".into(), kind: "person".into(), fact: "Lord Vey distrusts Kit.".into(), line: Some(2), by: None, contradicts: Some("f1".into()), reveals: None }];
        // Even under Hybrid, a contradiction waits for the player.
        store_found(&conn, &sid, Control::Hybrid, &f, &log, &shown, &[], 2).unwrap();
        let v = view(&conn, &sid).unwrap();
        assert_eq!(v.contradictions.len(), 1);
        let (new, was) = v.contradictions[0].clone();
        assert_eq!(was, old);
        // Two new lines that disagree with each other, in one answer.
        let g = vec![
            Found { subject: "Maud".into(), kind: "person".into(), fact: "Maud is really Hesper, the priestess.".into(), line: Some(1), by: None, contradicts: None, reveals: None },
            Found { subject: "Maud".into(), kind: "person".into(), fact: "Maud says she is not Hesper.".into(), line: Some(2), by: None, contradicts: Some("n1".into()), reveals: None },
        ];
        store_found(&conn, &sid, Control::Hybrid, &g, &log, &shown, &[], 1).unwrap();
        let v2 = view(&conn, &sid).unwrap();
        assert_eq!(v2.contradictions.len(), 2);
        let hesper = v2.facts.iter().find(|f| f.text.starts_with("Maud is really")).unwrap();
        let denies = v2.facts.iter().find(|f| f.text.starts_with("Maud says")).unwrap();
        assert_eq!(denies.conflicts_with.as_deref(), Some(hesper.id.as_str()));
        assert_eq!(denies.state, "suggested");
        resolve(&conn, &denies.id, "keep").unwrap();
        // Something changed: both stand.
        resolve(&conn, &new, "changed").unwrap();
        let v = view(&conn, &sid).unwrap();
        assert!(v.contradictions.is_empty());
        assert!(v.facts.iter().all(|f| f.state == "accepted" || f.text.starts_with("Maud says")));
        // Wrong (on a fresh pair): the old one is denied.
        let n2 = add(&conn, &sid, "Lord Vey", "person", "Lord Vey is Kit's uncle.", "suggested", "npc", Some(&log[1].id), Some(&old)).unwrap();
        resolve(&conn, &n2, "wrong").unwrap();
        let st = |id: &str| facts(&conn, &sid).unwrap().into_iter().find(|f| f.id == id).unwrap().state;
        assert_eq!((st(&old), st(&n2)), ("denied".to_string(), "accepted".to_string()));
        // Keep the old one: the new one is denied.
        let n3 = add(&conn, &sid, "Lord Vey", "person", "Lord Vey is a woman.", "suggested", "npc", Some(&log[1].id), Some(&n2)).unwrap();
        resolve(&conn, &n3, "keep").unwrap();
        assert_eq!(st(&n3), "denied");
        // An author's own fact can be removed; a recorded one can't.
        let mine = add(&conn, &sid, "The Flowing Mother", "rule", "The temple serves the Flowing Mother.", "accepted", "gm", None, None).unwrap();
        remove(&conn, &mine).unwrap();
        remove(&conn, &n3).unwrap();
        let ids: Vec<String> = facts(&conn, &sid).unwrap().into_iter().map(|f| f.id).collect();
        assert!(!ids.contains(&mine) && ids.contains(&n3));
    }

    #[test]
    fn a_secret_set_backstage_is_known_only_to_its_knowers_until_a_line_reveals_it() {
        let (conn, sid, card) = session();
        chat::append(&conn, &sid, "npc", Some(&card), "Maud looks up from the broom.").unwrap();
        let secret = add(&conn, &sid, "Maud", "person", "Maud is Hesper, the priestess.", "accepted", "gm", None, None).unwrap();
        conn.execute("UPDATE canon_fact SET unsaid = 1, knows = ?2 WHERE id = ?1", params![secret, serde_json::json!([card]).to_string()]).unwrap();
        let held = facts(&conn, &sid).unwrap();
        let s = held.iter().find(|f| f.id == secret).unwrap();
        assert!(s.unsaid && s.knows == vec![card.clone()]);
        // Maud knows it; nobody else in the cast, or no speaker, is told.
        assert!(lane(&held, &[], &card).contains("Maud is Hesper, the priestess."));
        assert!(lane(&held, &[], &card).contains("Known only to you"));
        assert!(!lane(&held, &[], "someone-else").contains("Hesper"));
        assert!(!lane(&held, &[], "").contains("Hesper"));
        // The pass sees it as a set fact, never as a recorded one.
        assert!(shown_to_pass(&held).iter().all(|f| f.id != secret));
        let secrets = secrets_to_pass(&held);
        assert_eq!(secrets.len(), 1);
        assert!(pass_prompt(&[], 1, 1, &|_| "Maud".into(), &[], &secrets).contains("s1 Maud: Maud is Hesper, the priestess."));
        // A line says it: the fact is in play, sourced to that line, and not stored again.
        chat::append(&conn, &sid, "npc", Some(&card), "I am Hesper. I have been the priestess all along.").unwrap();
        let log = chat::messages(&conn, &sid).unwrap();
        let found = vec![Found { subject: "Maud".into(), kind: "person".into(), fact: "Maud is Hesper.".into(), line: Some(2), by: None, contradicts: None, reveals: Some("s1".into()) }];
        assert_eq!(store_found(&conn, &sid, Control::Strict, &found, &log, &shown_to_pass(&held), &secrets, 2).unwrap(), 1);
        let v = view(&conn, &sid).unwrap();
        assert_eq!(v.facts.len(), 1);
        assert!(!v.facts[0].unsaid);
        assert_eq!(v.facts[0].source_turn, Some(2));
        assert!(lane(&v.facts, &log, "someone-else").contains("Hesper"));
        // Rewind past the revealing line: the fact was set backstage, so it
        // goes back to set rather than vanishing.
        chat::rewind_to(&conn, &sid, &log[0].id).unwrap();
        let back = facts(&conn, &sid).unwrap();
        assert_eq!(back.len(), 1);
        assert!(back[0].unsaid && back[0].source_message_id.is_none());
        assert!(lane(&back, &[], &card).contains("Hesper"));
        assert!(!lane(&back, &[], "someone-else").contains("Hesper"));
    }

    #[test]
    fn a_set_fact_stays_out_of_the_lane_when_its_knowers_are_not_the_speaker() {
        let secret = Fact { unsaid: true, knows: vec!["pc".into()], ..fact("x", "Kit", "Kit has a second name.", "accepted") };
        assert_eq!(lane(&[secret.clone()], &[], "pc"), "\n\n## Known only to you\nOnly you know this, and nobody has said it yet. Let it show in what you do and say, without stating it outright:\n- Kit has a second name.\n");
        assert_eq!(lane(&[secret], &[], "npc1"), "");
    }
}
