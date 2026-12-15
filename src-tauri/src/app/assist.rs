//! The Kyma assistant in Create (C4, first slice): talk about a character
//! draft, and Kyma proposes field changes you accept or reject.
//!
//! Rules this module keeps (CREATE-VERTICAL-REVIEW-AND-BUILD-PLAN r5 §2, §5):
//! - The model proposes, you commit. A reply's changes are stored as waiting
//!   proposals and never touch the draft until you accept one.
//! - Every proposal is validated against the draft's fields before it is
//!   shown: unknown fields and bookkeeping fields are dropped.
//! - An accepted field is marked `assisted` in the draft's provenance.
//! - Limits stay the author's: Kyma may suggest limits only as pending
//!   proposals, and an author's declared limits are kept on accept (D-033).
//!   Consent edges come later (D-039).
//! - Details (D-189, Ask Kyma A1): Kyma may suggest the canonical fields, the
//!   ungated fields of loaded packs and fields of your own. It never suggests
//!   a gated field, and it suggests an Age only when the card's own words
//!   state that age (D-188): a guessed age is dropped, never shown.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::create::{self, CharacterFields, Draft};
use crate::textedit;
use crate::engine::fields::{self, Detail, FieldDef};
use crate::llm::anthropic::ApiMessage;

pub const ASSIST_SCHEMA_V12: &str = r#"
CREATE TABLE IF NOT EXISTS draft_turn (
    id TEXT PRIMARY KEY,
    draft_id TEXT NOT NULL REFERENCES draft(id),
    seq INTEGER NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    proposals TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS draft_turn_by_draft ON draft_turn(draft_id, seq);
"#;

/// library.db v31 (D-191, one Create layout): the conversation on a monster
/// kind, and the materials pulled in for anything made in Create other than a
/// character (a character's stay in `character_kyma.uses`). `owner` is
/// `item`, `setting`, `scene` or `monster`; `uses` is the same list as a
/// character's: `[{materialId, kind, verb, name}]`.
pub const ASSIST_SCHEMA_V31: &str = r#"
CREATE TABLE IF NOT EXISTS kind_turn (
    id TEXT PRIMARY KEY,
    kind_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    proposals TEXT NOT NULL DEFAULT '[]',
    next TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS kind_turn_by_kind ON kind_turn(kind_id, seq);
CREATE TABLE IF NOT EXISTS create_uses (
    owner TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    uses TEXT NOT NULL DEFAULT '[]',
    PRIMARY KEY (owner, owner_id)
);
"#;

/// v13: Kyma's suggested next steps on each of its turns (shown under the chat box).
pub const ASSIST_SCHEMA_V13: &str = "ALTER TABLE draft_turn ADD COLUMN next TEXT NOT NULL DEFAULT '[]';";

/// Fields Kyma may propose, with the words the model and the UI use for them.
pub const FIELDS: &[(&str, &str)] = &[
    ("name", "Name"),
    ("tagline", "Tagline (one line under the name)"),
    ("description", "Description (who they are, how they look)"),
    ("personality", "Personality"),
    ("scenario", "Scenario (the situation play starts in)"),
    ("first_mes", "First message (the opening line in play)"),
    ("alternate_greetings", "Other openings (a list)"),
    ("mes_example", "Example dialogue"),
    ("history", "History"),
    ("tags", "Tags (a list of short words)"),
    ("creator_notes", "Notes for players"),
    ("system_prompt", "System prompt (instructions to the model)"),
    ("post_history_instructions", "Post-history instructions"),
];

const LIST_FIELDS: &[&str] = &["alternate_greetings", "tags"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub id: String,
    pub field: String,
    /// `replace` sets the field; `add` appends to a list field. A text field also takes
    /// `append`, `prepend`, `edit`, `insert_after` and `insert_before` (`textedit.rs`).
    pub op: String,
    /// The passage of the field an `edit` or `insert_*` is about, as it stood in the draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub find: Option<String>,
    pub before: Value,
    pub after: Value,
    /// waiting | accepted | rejected | edited
    pub state: String,
    /// A detail's label, shown verbatim (`details.*` proposals only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DraftTurn {
    pub id: String,
    /// you | kyma
    pub role: String,
    pub content: String,
    pub proposals: Vec<Proposal>,
    /// Kyma's suggested next things to say (Kyma's turns only).
    pub next: Vec<String>,
    pub created_at: String,
    /// Which model voiced this turn (Kyma's turns, D-126).
    pub voice: Option<crate::replies::Voice>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssistView {
    pub draft: Draft,
    pub turns: Vec<DraftTurn>,
}

pub(crate) fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

pub fn turns(conn: &Connection, draft_id: &str) -> Result<Vec<DraftTurn>, String> {
    turns_in(conn, "draft_turn", "draft_id", draft_id)
}

/// The conversation on anything Kyma helps make (`draft_turn` for characters, `scene_turn` for scenes).
pub fn turns_in(conn: &Connection, table: &str, owner_col: &str, owner_id: &str) -> Result<Vec<DraftTurn>, String> {
    let mut st = conn
        .prepare(&format!("SELECT id, role, content, proposals, created_at, next FROM {table} WHERE {owner_col} = ?1 ORDER BY seq"))
        .map_err(err)?;
    let rows = st
        .query_map(params![owner_id], |r| {
            let p: String = r.get(3)?;
            Ok(DraftTurn {
                id: r.get(0)?,
                role: r.get(1)?,
                content: r.get(2)?,
                proposals: serde_json::from_str(&p).unwrap_or_default(),
                created_at: r.get(4)?,
                next: serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or_default(),
                voice: None,
            })
        })
        .map_err(err)?;
    let mut turns = rows.collect::<Result<Vec<_>, _>>().map_err(err)?;
    let ids: Vec<String> = turns.iter().filter(|t| t.role == "kyma").map(|t| t.id.clone()).collect();
    let mut voices = crate::replies::voices(conn, table, &ids)?;
    for t in &mut turns {
        t.voice = voices.remove(&t.id);
    }
    Ok(turns)
}

pub fn view(conn: &Connection, draft_id: &str) -> Result<AssistView, String> {
    Ok(AssistView { draft: create::get_draft(conn, draft_id)?, turns: turns(conn, draft_id)? })
}

pub fn append(conn: &Connection, draft_id: &str, role: &str, content: &str, proposals: &[Proposal]) -> Result<String, String> {
    append_with_next(conn, draft_id, role, content, proposals, &[])
}

pub fn append_with_next(
    conn: &Connection,
    draft_id: &str,
    role: &str,
    content: &str,
    proposals: &[Proposal],
    next: &[String],
) -> Result<String, String> {
    append_in(conn, "draft_turn", "draft_id", draft_id, role, content, proposals, next)
}

#[allow(clippy::too_many_arguments)]
pub fn append_in(
    conn: &Connection,
    table: &str,
    owner_col: &str,
    draft_id: &str,
    role: &str,
    content: &str,
    proposals: &[Proposal],
    next: &[String],
) -> Result<String, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let seq: i64 = conn
        .query_row(&format!("SELECT COALESCE(MAX(seq), 0) + 1 FROM {table} WHERE {owner_col} = ?1"), params![draft_id], |r| r.get(0))
        .map_err(err)?;
    conn.execute(
        &format!("INSERT INTO {table} (id, {owner_col}, seq, role, content, proposals, created_at, next) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"),
        params![
            id,
            draft_id,
            seq,
            role,
            content,
            serde_json::to_string(proposals).map_err(err)?,
            now(),
            serde_json::to_string(next).map_err(err)?
        ],
    )
    .map_err(err)?;
    Ok(id)
}

fn field_value(f: &CharacterFields, key: &str) -> Option<Value> {
    let v = serde_json::to_value(f).ok()?;
    v.get(key).cloned()
}

fn show(v: &Value) -> String {
    match v {
        Value::String(s) if s.trim().is_empty() => "(empty)".into(),
        Value::String(s) => s.clone(),
        Value::Array(a) if a.is_empty() => "(empty)".into(),
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).map(|s| format!("- {s}")).collect::<Vec<_>>().join("\n"),
        other => other.to_string(),
    }
}

fn limits_line(f: &CharacterFields) -> String {
    match &f.limits {
        None => "Limits: not answered yet.".into(),
        Some(l) => format!(
            "Limits as they stand: won't do: {}; never goes: {}.",
            l.wont_do.as_ref().map(|a| serde_json::to_string(a).unwrap_or_default()).unwrap_or_else(|| "unanswered".into()),
            l.never_goes.as_ref().map(|a| serde_json::to_string(a).unwrap_or_default()).unwrap_or_else(|| "unanswered".into()),
        ),
    }
}

/// The system prompt: who Kyma is here, the draft as it stands, and the change protocol.
pub fn system_prompt(d: &Draft) -> String {
    system_prompt_with(d, "")
}

/// What the author pulled in as materials, in words Kyma can use: an `inspire`
/// use lends mood, style and themes only; a `link` use is that exact person,
/// kept consistent. Cards that are gone are skipped.
pub fn materials_text(conn: &Connection, d: &Draft) -> String {
    crate::materials::text_of(conn, &d.fields.uses)
}

pub fn system_prompt_with(d: &Draft, materials: &str) -> String {
    let mut s = String::from(
        "You are Kyma, the assistant built into the Kyma app, helping someone make a roleplay character in Create. \
You are a collaborator, not the character: never roleplay them, never use asterisk actions.\n\n\
How to work:\n\
- Answer what the author actually said first. If they ask a question (\"can you make a character from a poem?\"), answer it plainly, then invite the material. If they give you material (a poem, a sketch, a scene, a name), riff on it: tell them what you see in it before asking anything.\n\
- Take their material seriously. Its themes, tone and images are the point: build on them and let each choice deepen the last. Never push a tone they haven't chosen (don't make a grieving character funny unless asked).\n\
- Talk briefly, in plain text (no markdown: no asterisks or headings). Ask at most one or two questions at a time, and only ones their material raises.\n\
- Don't assume gender, age or name the author hasn't given; use they, or ask.\n\
- When you have enough to write something, propose it. You may propose several fields at once. Write in the card's own voice, ready to use in play.\n\
- Keep what the author already wrote unless they ask for a change; build on it.\n\
- In the description, personality and openings, refer to the player as {{user}} and to the character by name or as {{char}}.\n\
- The author accepts or rejects each proposal. Nothing changes until they do, so say what you proposed in a sentence, not the full text again.\n\n\
Limits are the author's to decide; you help them say it. There are two:\n\
- wont_do (in the story): things this character won't do, as tendencies of who they are (\"lies to someone in her care\"). Short phrases.\n\
- never_goes (at the table): content scenes with this character never go to, whatever happens (\"sexual content\", \"graphic gore\"). Short phrases.\n\
Either can be the word \"nothing\". When the author asks about limits, explain the difference in a sentence, offer a few options drawn from their material, and propose only what they say or clearly agree to, as {\"field\": \"limits\", \"value\": {\"wont_do\": [...], \"never_goes\": [...]}}. Never invent limits they didn't ask for.\n\n\
To propose changes, put one fenced block like this after your reply:\n\
```changes\n\
[{\"field\": \"personality\", \"value\": \"...\"}, {\"field\": \"tags\", \"value\": [\"rogue\", \"noir\"]}]\n\
```\n\
Use \"op\": \"add\" to append to a list field (tags, other openings) instead of replacing it. Leave the block out when you're only asking or talking. Put each object on its own line inside the single block; weak models that cannot nest them may write one object per line.\n\n\
Then always end with a block of two or three short things the author might say to you next, in their own voice, grounded in their material and where this character is going (never generic; plain words, no {{user}} or {{char}}):\n\
```next\n\
[\"Give her a reason she never sends her own letters\", \"Write an opening on the night of the storm\"]\n\
```\n\n\
",
    );
    s.push_str(textedit::PROMPT);
    s.push_str("\nFields you may propose (key: meaning):\n");
    for (k, label) in FIELDS {
        s.push_str(&format!("- {k}: {label}\n"));
    }
    s.push_str("\nThe draft as it stands now:\n");
    for (k, label) in FIELDS {
        let v = field_value(&d.fields, k).unwrap_or(Value::Null);
        s.push_str(&format!("[{k}] {label}:\n{}\n\n", show(&v)));
    }
    s.push_str(&details_section(&d.fields, &ask_defs()));
    s.push_str(&limits_line(&d.fields));
    if !materials.trim().is_empty() {
        s.push_str(&format!("\nMaterials the author pulled in (use each as its note says; don't mention them unless it helps):\n{materials}"));
    }
    if let Some(a) = &d.author_limits {
        s.push_str(&format!("\nThe card's original author declared limits that stay locked (you can add to them, never remove): {}.", serde_json::to_string(a).unwrap_or_default()));
    }
    if let Some(p) = &d.parent_name {
        s.push_str(&format!("\nThis draft edits an existing card, {p}; saving makes a new version and keeps the old one."));
    }
    s
}

/// Kyma's first line on a draft, written without a model so it shows offline.
pub fn opening(d: &Draft) -> String {
    let who = if d.fields.name.trim().is_empty() { "someone new".to_string() } else { d.fields.name.trim().to_string() };
    if d.parent_name.is_some() {
        return format!("Let's work on {who}. Tell me what you'd like to change, or ask me to tighten anything up. I'll suggest edits on the left and nothing changes until you accept them.");
    }
    let seed = d.fields.description.trim();
    if seed.is_empty() {
        format!("Let's make {who}. Who are they, in a sentence? I'll ask a few questions and suggest fields as we go. Nothing changes until you accept it.")
    } else {
        format!("Let's make {who}. You've got: \"{seed}\". What do they want most, and what are they hiding? I'll suggest fields as we go, and nothing changes until you accept it.")
    }
}

/// The conversation so far as model messages; Kyma's turns carry their prose only.
pub fn messages(turns: &[DraftTurn]) -> Vec<ApiMessage> {
    let mut out: Vec<ApiMessage> = Vec::new();
    for t in turns {
        let role = if t.role == "you" { "user" } else { "assistant" };
        let mut content = t.content.clone();
        if t.role == "kyma" && !t.proposals.is_empty() {
            let states: Vec<String> = t.proposals.iter().map(|p| format!("{} ({})", p.field, p.state)).collect();
            content.push_str(&format!("\n\n[Proposed: {}]", states.join(", ")));
        }
        // Merge consecutive turns from the same side (APIs want them alternating).
        match out.last_mut() {
            Some(last) if last.role == role => {
                last.content.push_str("\n\n");
                last.content.push_str(&content);
            }
            _ => out.push(ApiMessage { role: role.into(), content }),
        }
    }
    if out.first().map(|m| m.role != "user").unwrap_or(false) {
        out.insert(0, ApiMessage { role: "user".into(), content: "(The author opened the assistant.)".into() });
    }
    out
}

/// Split a reply into its prose and validated proposals. Anything that isn't
/// a known field, or has the wrong shape, is dropped (and named in `dropped`).
#[cfg_attr(not(test), allow(dead_code))] // the app reads with the loaded packs' fields
pub fn parse_reply(text: &str, f: &CharacterFields) -> (String, Vec<Proposal>, Vec<String>) {
    parse_reply_with(text, f, &fields::canonical())
}

/// Read a fenced body into change items. Tries, in order: a plain JSON array,
/// a plain JSON object, NDJSON (one object per line, keeping only lines that
/// parse and carry a "field" key), and a truncated-array rescue (the longest
/// prefix ending in `}`, re-read as NDJSON). Prose never becomes a proposal.
fn read_change_items(body: &str) -> Vec<Value> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if let Ok(Value::Array(a)) = serde_json::from_str::<Value>(trimmed) {
        return a;
    }
    if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(trimmed) {
        return vec![v];
    }
    let ndjson = |text: &str| -> Vec<Value> {
        text.lines()
            .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
            .filter(|v| v.get("field").and_then(Value::as_str).map(|s| !s.trim().is_empty()).unwrap_or(false))
            .collect()
    };
    let items = ndjson(trimmed);
    if !items.is_empty() {
        return items;
    }
    // Truncated array: take the longest prefix ending with `}` and re-read as NDJSON.
    if let Some(i) = trimmed.rfind('}') {
        let prefix = &trimmed[..=i];
        let items = ndjson(prefix);
        if !items.is_empty() {
            return items;
        }
    }
    Vec::new()
}

/// `parse_reply`, with the detail fields Kyma may suggest (`ask_defs`).
pub fn parse_reply_with(text: &str, f: &CharacterFields, defs: &[FieldDef]) -> (String, Vec<Proposal>, Vec<String>) {
    let fenced = find_block(text);
    let (prose, items): (String, Vec<Value>) = match fenced {
        Some((start, end, body)) => {
            let mut p = text[..start].to_string();
            p.push_str("\n\n");
            p.push_str(&text[end..]);
            let items = read_change_items(body);
            if !items.is_empty() {
                return finish(tidy(&p), items, f, defs);
            }
            // Fenced body yielded nothing readable: fall through to fenceless rescue.
            fenceless(text)
        }
        None => fenceless(text),
    };
    if items.is_empty() && fenced.is_some() {
        let dropped = vec!["a change block that wasn't valid JSON".to_string()];
        return (prose, Vec::new(), dropped);
    }
    if items.is_empty() {
        return (prose, Vec::new(), Vec::new());
    }
    finish(prose, items, f, defs)
}

/// Fenceless rescue: scan the whole text for item-shaped lines. Wrong-tag fence
/// markers are dropped from prose; matched item lines are removed; prose between
/// the items is kept.
fn fenceless(text: &str) -> (String, Vec<Value>) {
    let mut prose_lines: Vec<&str> = Vec::new();
    let mut items: Vec<Value> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(t) {
            if v.get("field").and_then(Value::as_str).map(|s| !s.trim().is_empty()).unwrap_or(false) {
                items.push(v);
                continue;
            }
        }
        prose_lines.push(line);
    }
    (tidy(&prose_lines.join("\n")), items)
}

/// Shared tail: validate items into proposals/dropped.
fn finish(prose: String, items: Vec<Value>, f: &CharacterFields, defs: &[FieldDef]) -> (String, Vec<Proposal>, Vec<String>) {
    let mut proposals = Vec::new();
    let mut dropped = Vec::new();
    for it in items {
        let field = it.get("field").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if let Some(id) = field.strip_prefix("details.") {
            match detail_proposal(id, &it, f, defs) {
                Ok(Some(p)) => proposals.push(p),
                Ok(None) => {}
                Err(why) => dropped.push(why),
            }
            continue;
        }
        if field == "limits" {
            match limits_value(it.get("value")) {
                Some(after) => proposals.push(Proposal {
                    id: uuid::Uuid::new_v4().to_string(),
                    field,
                    op: "replace".into(),
                    find: None,
                    before: field_value(f, "limits").unwrap_or(Value::Null),
                    after,
                    state: "waiting".into(),
                    label: None,
                }),
                None => dropped.push(field),
            }
            continue;
        }
        if !FIELDS.iter().any(|(k, _)| *k == field) {
            dropped.push(if field.is_empty() { "a change with no field".into() } else { field });
            continue;
        }
        let is_list = LIST_FIELDS.contains(&field.as_str());
        if !is_list {
            let current = field_value(f, &field).and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
            match textedit::read(&it, &current, &field, false) {
                Ok(Some(r)) => proposals.push(Proposal {
                    id: uuid::Uuid::new_v4().to_string(),
                    field,
                    op: r.op,
                    find: r.find,
                    before: r.before,
                    after: Value::from(r.after),
                    state: "waiting".into(),
                    label: None,
                }),
                Ok(None) => {}
                Err(why) => dropped.push(why),
            }
            continue;
        }
        let op = match it.get("op").and_then(Value::as_str) {
            Some("add") => "add",
            _ => "replace",
        };
        let raw = it.get("value").cloned().unwrap_or(Value::Null);
        let after = {
            let list: Vec<String> = match &raw {
                Value::Array(a) => a.iter().filter_map(|x| x.as_str()).map(|s| s.trim().to_string()).collect(),
                Value::String(s) if field == "tags" => s.split(',').map(|x| x.trim().to_string()).collect(),
                Value::String(s) => vec![s.trim().to_string()],
                _ => vec![],
            };
            let list: Vec<String> = list.into_iter().filter(|s| !s.is_empty()).collect();
            if list.is_empty() {
                dropped.push(field);
                continue;
            }
            Value::from(list)
        };
        let before = field_value(f, &field).unwrap_or(Value::Null);
        if op == "replace" && before == after {
            continue;
        }
        proposals.push(Proposal {
            id: uuid::Uuid::new_v4().to_string(),
            field,
            op: op.into(),
            find: None,
            before,
            after,
            state: "waiting".into(),
            label: None,
        });
    }
    (prose, proposals, dropped)
}

/// A limits proposal as the draft stores it: `{wontDo, neverGoes, declared, by}`,
/// each answer a list of phrases or the word "nothing". None if neither is answered.
fn limits_value(v: Option<&Value>) -> Option<Value> {
    let v = v?;
    let answer = |keys: [&str; 2]| -> Value {
        let raw = keys.iter().find_map(|k| v.get(*k)).cloned().unwrap_or(Value::Null);
        match raw {
            Value::String(s) if s.trim().eq_ignore_ascii_case("nothing") => Value::from("nothing"),
            Value::String(s) if !s.trim().is_empty() => Value::from(vec![s.trim().to_string()]),
            Value::Array(a) => {
                let list: Vec<String> = a.iter().filter_map(|x| x.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                if list.is_empty() { Value::Null } else { Value::from(list) }
            }
            _ => Value::Null,
        }
    };
    let wont = answer(["wont_do", "wontDo"]);
    let never = answer(["never_goes", "neverGoes"]);
    if wont.is_null() && never.is_null() {
        return None;
    }
    Some(serde_json::json!({"wontDo": wont, "neverGoes": never, "declared": true, "by": "author"}))
}

/// Paragraphs separated by one blank line, however the blocks left them.
pub fn tidy(s: &str) -> String {
    let mut out = String::new();
    for para in s.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(para);
    }
    out
}

/// Take Kyma's ```next block (suggested next lines) out of a reply.
pub fn take_next(text: &str) -> (String, Vec<String>) {
    let Some(start) = text.rfind("```next") else { return (text.to_string(), vec![]) };
    let rest = &text[start + 7..];
    let Some(close) = rest.find("```") else { return (text[..start].to_string(), vec![]) };
    let list: Vec<String> = serde_json::from_str::<Vec<String>>(rest[..close].trim())
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.replace("{{user}}", "the player").replace("{{char}}", "them").trim().to_string())
        .filter(|s| !s.is_empty())
        .take(3)
        .collect();
    let mut out = text[..start].to_string();
    out.push_str(&rest[close + 3..]);
    (out, list)
}

/// The ```changes block: (start, end, body). Also accepts ```json when it holds a list of fields.
pub(crate) use crate::llm::ask::{ask_model, ask_model_full};
#[cfg(test)]
use crate::llm::ask::{thinking_fallback, ASSIST_MIN_TOKENS};

/// Drop an unfinished fenced block (a reply cut off mid-suggestion), so raw
/// JSON never shows as Kyma's words.
pub(crate) fn drop_unfinished(text: &str) -> &str {
    if text.matches("```").count() % 2 == 1 {
        if let Some(i) = text.rfind("```") {
            return text[..i].trim_end();
        }
    }
    text
}

/// What to show when a reply gave no prose and no readable suggestions.
pub(crate) fn nothing_read(truncated: bool, dropped: &[String]) -> String {
    if truncated {
        "(The reply was cut off by the model's length limit before anything usable came through. Send again.)".into()
    } else if !dropped.is_empty() {
        "(The model answered, but its suggestions weren't in a form Kyma could read. Send again.)".into()
    } else {
        "(The model's reply had no text Kyma could use. Send again.)".into()
    }
}

pub(crate) fn find_block(text: &str) -> Option<(usize, usize, &str)> {
    for tag in ["```changes", "```json"] {
        if let Some(start) = text.rfind(tag) {
            let body_start = start + tag.len();
            let rest = &text[body_start..];
            let close = rest.find("```")?;
            let body = &rest[..close];
            if tag == "```json" && !body.contains("\"field\"") {
                continue;
            }
            return Some((start, body_start + close + 3, body));
        }
    }
    None
}

/// Accept (optionally with your edit) or reject one waiting proposal.
pub fn resolve(conn: &Connection, draft_id: &str, proposal_id: &str, accept: bool, edited: Option<Value>) -> Result<AssistView, String> {
    let (turn_id, mut props): (String, Vec<Proposal>) = conn
        .query_row(
            "SELECT id, proposals FROM draft_turn WHERE draft_id = ?1 AND proposals LIKE ?2",
            params![draft_id, format!("%{proposal_id}%")],
            |r| Ok((r.get::<_, String>(0)?, serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default())),
        )
        .map_err(|_| "That suggestion isn't on this draft any more.".to_string())?;
    let p = props.iter_mut().find(|p| p.id == proposal_id).ok_or("That suggestion isn't on this draft any more.")?;
    if p.state != "waiting" {
        return view(conn, draft_id);
    }
    if accept && p.field.starts_with("details.") {
        let value = edited.clone().unwrap_or_else(|| p.after.clone());
        accept_detail(conn, draft_id, p, &value)?;
        p.state = if edited.is_some() { "edited".into() } else { "accepted".into() };
    } else if accept {
        let draft = create::get_draft(conn, draft_id)?;
        let value = edited.clone().unwrap_or_else(|| p.after.clone());
        let mut fields = serde_json::to_value(&draft.fields).map_err(err)?;
        let next = if textedit::is_partial(&p.op) && textedit::is_text_op(&p.op) && !LIST_FIELDS.contains(&p.field.as_str()) && p.field != "limits" {
            // Worked out against the field as it is now; a passage that has moved or gone refuses the change.
            let current = fields.get(&p.field).and_then(Value::as_str).unwrap_or("").to_string();
            let text = value.as_str().ok_or("That edit doesn't fit the field.")?;
            Value::from(textedit::apply(&current, &p.op, p.find.as_deref(), text, &format!("the {}", p.field.replace('_', " ")))?)
        } else if p.op == "add" {
            let mut list: Vec<Value> = fields.get(&p.field).and_then(Value::as_array).cloned().unwrap_or_default();
            for v in value.as_array().cloned().unwrap_or_else(|| vec![value.clone()]) {
                if !list.contains(&v) {
                    list.push(v);
                }
            }
            Value::from(list)
        } else {
            value
        };
        let next = if p.field == "limits" { with_author_limits(next, draft.author_limits.as_ref()) } else { next };
        fields[&p.field] = next;
        let fields: CharacterFields = serde_json::from_value(fields).map_err(|e| format!("That change doesn't fit the card: {e}"))?;
        let mut prov = draft.provenance.clone();
        prov.insert(p.field.clone(), "assisted".into());
        create::update_draft(conn, draft_id, &fields, &prov)?;
        p.state = if edited.is_some() { "edited".into() } else { "accepted".into() };
    } else {
        p.state = "rejected".into();
    }
    conn.execute("UPDATE draft_turn SET proposals = ?2 WHERE id = ?1", params![turn_id, serde_json::to_string(&props).map_err(err)?])
        .map_err(err)?;
    view(conn, draft_id)
}

// ───────────────────────── details (A1) ─────────────────────────

/// The details Kyma may suggest: the canonical fields and the ungated fields
/// of the packs loaded now. Gated fields are never Kyma's to suggest.
pub fn ask_defs() -> Vec<FieldDef> {
    let mut d = fields::canonical();
    d.extend(crate::body::pack::overlay_fields().into_iter().filter(|f| !f.gated));
    d
}

/// The card's own words, where a stated age is looked for.
fn card_words(f: &CharacterFields) -> String {
    [&f.tagline, &f.description, &f.personality, &f.scenario, &f.first_mes, &f.mes_example, &f.history, &f.creator_notes]
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// A field you name yourself, read back as a label: "eye_colour" → "Eye colour".
fn own_label(id: &str) -> String {
    let words = id.trim_start_matches("own.").replace('_', " ");
    let mut c = words.trim().chars();
    c.next().map(|x| x.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn has_age(f: &CharacterFields) -> bool {
    f.details.iter().any(|d| d.id == fields::AGE && !d.value.trim().is_empty())
}

/// The details part of the prompt: what may be suggested, the age rule, and the answers so far.
fn details_section(f: &CharacterFields, defs: &[FieldDef]) -> String {
    let mut s = String::from(
        "Details are short answers kept in the author's words. Suggest them as {\"field\": \"details.<id>\", \"value\": \"...\"}, \
reading them from what the card already says (\"tall and broad\" can be Build: broad; Height: tall). Don't invent details the card gives no ground for. \
For a field of the author's own, use {\"field\": \"details.own\", \"label\": \"Eye colour\", \"value\": \"grey\"}, only when they ask for one.\n\
Age is the author's. Suggest an age only when the card's own words state it (\"Age: 25\", \"she is 25\"), and quote those words in your reply. \
Never guess or round an age from looks, a role or words like young, girl, boy or student; if no age is stated, ask the author instead.\n\
Detail fields (id: label):\n",
    );
    let present = fields::parts_present(defs, &f.details);
    for d in defs.iter().filter(|d| fields::applies(d, &present)) {
        let note = d.help.as_deref().filter(|h| !h.is_empty()).map(|h| format!(" ({h})")).unwrap_or_default();
        s.push_str(&format!("- details.{}: {}{note}\n", d.id, d.label));
    }
    let answered: Vec<String> = f.details.iter().filter(|d| !d.gated && !d.value.trim().is_empty()).map(|d| format!("{}: {}", d.label, d.value.trim())).collect();
    s.push_str(&format!("Details answered so far: {}\n\n", if answered.is_empty() { "none".into() } else { answered.join("; ") }));
    s
}

/// One suggested detail, checked: Ok(None) when it changes nothing, Err(why) when dropped.
fn detail_proposal(id: &str, it: &Value, f: &CharacterFields, defs: &[FieldDef]) -> Result<Option<Proposal>, String> {
    let value = match it.get("value") {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    if value.is_empty() {
        return Err(format!("details.{id} (no answer)"));
    }
    let (id, label) = if id == "own" || id.starts_with("own.") {
        let named = it.get("label").and_then(Value::as_str).map(str::trim).filter(|l| !l.is_empty()).map(str::to_string);
        let label = named.unwrap_or_else(|| own_label(id));
        if label.is_empty() {
            return Err("details.own (no label)".into());
        }
        (fields::own_id(&label), label)
    } else {
        match defs.iter().find(|d| d.id == id) {
            Some(d) if !d.gated => (d.id.clone(), d.label.clone()),
            _ => return Err(format!("details.{id} (not a field Kyma may suggest)")),
        }
    };
    if id == fields::AGE {
        if has_age(f) {
            return Err("details.age (the author's Age stands)".into());
        }
        let said = fields::age_in_details(&[Detail { id: id.clone(), label: label.clone(), value: value.clone(), ..Default::default() }]).and_then(|a| a.years);
        let stated = fields::age_of("{}", &card_words(f)).years;
        if said.is_none() || said != stated {
            return Err("details.age (not stated in the card's words)".into());
        }
    }
    let before = f.details.iter().find(|d| d.id == id).map(|d| Value::from(d.value.clone())).unwrap_or(Value::Null);
    if before.as_str().map(str::trim) == Some(value.as_str()) {
        return Ok(None);
    }
    Ok(Some(Proposal {
        id: uuid::Uuid::new_v4().to_string(),
        field: format!("details.{id}"),
        op: "replace".into(),
        find: None,
        before,
        after: Value::from(value),
        state: "waiting".into(),
        label: Some(label),
    }))
}

/// Put an accepted detail on the draft, with its pack's family, part and attribute.
fn accept_detail(conn: &Connection, draft_id: &str, p: &Proposal, value: &Value) -> Result<(), String> {
    let draft = create::get_draft(conn, draft_id)?;
    let id = p.field.trim_start_matches("details.");
    let def = ask_defs().into_iter().find(|d| d.id == id);
    if def.is_none() && !id.starts_with("own.") {
        return Err("That field isn't one Kyma can fill in now (its pack may be off).".into());
    }
    let text = value.as_str().map(str::trim).unwrap_or("").to_string();
    let label = p.label.clone().or_else(|| def.as_ref().map(|d| d.label.clone())).unwrap_or_else(|| own_label(id));
    let detail = Detail {
        id: id.to_string(),
        label,
        value: text,
        family: def.as_ref().and_then(|d| d.family.clone()),
        gated: false,
        part: def.as_ref().and_then(|d| d.part.clone()),
        attr: def.as_ref().and_then(|d| d.attr.clone()),
    };
    let mut f = draft.fields.clone();
    match f.details.iter_mut().find(|d| d.id == detail.id) {
        Some(d) => d.value = detail.value,
        None => f.details.push(detail),
    }
    let mut prov = draft.provenance.clone();
    prov.insert("details".into(), "assisted".into());
    prov.insert(p.field.clone(), "assisted".into());
    create::update_draft(conn, draft_id, &f, &prov)
}

/// An author's declared limits are locked: an accepted suggestion keeps every one of them (D-028, D-033).
fn with_author_limits(v: Value, author: Option<&create::Limits>) -> Value {
    let Some(a) = author else { return v };
    let a = serde_json::to_value(a).unwrap_or(Value::Null);
    let mut v = v;
    for key in ["wontDo", "neverGoes"] {
        let locked: Vec<Value> = a.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        if locked.is_empty() {
            continue;
        }
        let mut list: Vec<Value> = v.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        for x in locked {
            if !list.contains(&x) {
                list.insert(0, x);
            }
        }
        v[key] = Value::from(list);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-route OpenAI-compatible server: answers each POST with the next
    /// canned body and keeps every request body it was sent.
    async fn canned_server(bodies: Vec<&'static str>) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            let mut bodies = bodies.into_iter();
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let log = log.clone();
                let mut next = |_: ()| bodies.next();
                // One request per connection is enough: Connection: close.
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let (head_end, len) = loop {
                    let n = sock.read(&mut chunk).await.unwrap();
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..i]).to_lowercase();
                        let len = head.lines().find_map(|l| l.strip_prefix("content-length:")).map(|v| v.trim().parse::<usize>().unwrap()).unwrap_or(0);
                        break (i + 4, len);
                    }
                };
                while buf.len() < head_end + len {
                    let n = sock.read(&mut chunk).await.unwrap();
                    buf.extend_from_slice(&chunk[..n]);
                }
                log.lock().unwrap().push(String::from_utf8_lossy(&buf[head_end..]).to_string());
                let body = next(()).unwrap_or(r#"{"choices":[]}"#);
                let resp = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", body.len(), body);
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });
        (url, seen)
    }

    fn lane(url: &str) -> crate::llm::LlmConfig {
        crate::llm::LlmConfig {
            api_key: String::new(),
            model: "m".into(),
            max_tokens: 100,
            context_window: None,
            provider: crate::llm::Provider::OpenaiCompatible,
            base_url: url.into(),
            connect_timeout_secs: 5,
            request_timeout_secs: 10,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        }
    }

    const THOUGHT_ONLY: &str = r#"{"choices":[{"message":{"content":"","reasoning_content":"hmm"},"finish_reason":"length"}]}"#;

    #[tokio::test]
    async fn an_answer_lost_to_thinking_is_asked_again_with_thinking_off() {
        let (url, seen) = canned_server(vec![THOUGHT_ONLY, r#"{"choices":[{"message":{"content":"A short summary."},"finish_reason":"stop"}]}"#]).await;
        let c = ask_model_full(&reqwest::Client::new(), &lane(&url), "sys", vec![ApiMessage { role: "user".into(), content: "go".into() }]).await.unwrap();
        assert_eq!(c.text, "A short summary.");
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert!(!seen[0].contains("chat_template_kwargs"), "the first ask is as configured");
        assert!(seen[0].contains(&format!("\"max_tokens\":{ASSIST_MIN_TOKENS}")));
        assert!(seen[1].contains(r#""chat_template_kwargs":{"enable_thinking":false}"#));
    }

    #[tokio::test]
    async fn when_thinking_off_is_no_help_the_message_says_where_the_budget_is() {
        let (url, seen) = canned_server(vec![THOUGHT_ONLY, THOUGHT_ONLY]).await;
        let e = ask_model_full(&reqwest::Client::new(), &lane(&url), "sys", vec![ApiMessage { role: "user".into(), content: "go".into() }]).await.unwrap_err();
        assert!(e.contains("with thinking off") && e.contains("Reply budget in Settings"), "{e}");
        assert!(!e.contains("KYMA_LLM_CHAT_MAX_TOKENS"));
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_decision_call_is_sent_with_thinking_off_and_a_small_budget() {
        let (url, seen) = canned_server(vec![r#"{"choices":[{"message":{"content":"<ACTIONS>\nKit: vault(table)\n</ACTIONS>"},"finish_reason":"stop"}]}"#]).await;
        let (text, _) = crate::llm::ask::ask_decision(&reqwest::Client::new(), &lane(&url), "sys", vec![ApiMessage { role: "user".into(), content: "go".into() }]).await.unwrap();
        assert!(text.contains("vault(table)"));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].contains(r#""chat_template_kwargs":{"enable_thinking":false}"#));
        assert!(seen[0].contains(&format!("\"max_tokens\":{}", crate::llm::ask::DECISION_MAX_TOKENS)));
    }

    #[tokio::test]
    async fn a_decision_cut_off_before_any_answer_is_asked_again_with_room() {
        let (url, seen) = canned_server(vec![THOUGHT_ONLY, r#"{"choices":[{"message":{"content":"[\"do\"]"},"finish_reason":"stop"}]}"#]).await;
        let (text, _) = crate::llm::ask::ask_decision(&reqwest::Client::new(), &lane(&url), "sys", vec![ApiMessage { role: "user".into(), content: "go".into() }]).await.unwrap();
        assert_eq!(text, "[\"do\"]");
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen[1].contains(&format!("\"max_tokens\":{ASSIST_MIN_TOKENS}")), "the second ask is a background call");
    }

    #[test]
    fn decision_settings_can_be_dialed_and_skip_anthropic() {
        let cfg = lane("http://x/v1");
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(a, _)| *a == k).map(|(_, v)| v.to_string());
        let d = crate::llm::ask::decision_cfg(&cfg, &env(&[]));
        assert!(d.thinking_off);
        assert_eq!(d.max_tokens, crate::llm::ask::DECISION_MAX_TOKENS);
        let d = crate::llm::ask::decision_cfg(&cfg, &env(&[("KYMA_DECISION_THINKING", "1"), ("KYMA_DECISION_MAX_TOKENS", "300")]));
        assert!(!d.thinking_off);
        assert_eq!(d.max_tokens, 300);
        let mut a = cfg.clone();
        a.provider = crate::llm::Provider::Anthropic;
        assert!(!crate::llm::ask::decision_cfg(&a, &env(&[])).thinking_off);
    }

    #[test]
    fn the_fallback_is_openai_only_and_can_be_turned_off() {
        let mut cfg = lane("http://x/v1");
        assert!(thinking_fallback(&cfg, &|_| None));
        assert!(!thinking_fallback(&cfg, &|k| (k == "KYMA_THINKING_FALLBACK").then(|| "0".into())));
        cfg.thinking_off = true;
        assert!(!thinking_fallback(&cfg, &|_| None));
        cfg.thinking_off = false;
        cfg.provider = crate::llm::Provider::Anthropic;
        assert!(!thinking_fallback(&cfg, &|_| None));
    }

    fn db() -> (Connection, String) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let d = create::new_draft(&conn, "A lighthouse keeper who collects lost letters").unwrap();
        (conn, d.id)
    }

    #[test]
    fn reply_splits_prose_and_valid_changes() {
        let f = CharacterFields { name: "Maud".into(), ..Default::default() };
        let text = "Here's a start.\n```changes\n[{\"field\":\"personality\",\"value\":\"Dry, patient.\"},\
{\"field\":\"tags\",\"value\":\"keeper, sea\"},{\"field\":\"creator\",\"value\":\"x\"},\
{\"field\":\"name\",\"value\":\"Maud\"},{\"field\":\"alternate_greetings\",\"op\":\"add\",\"value\":\"The lamp gutters.\"}]\n```";
        let (prose, props, dropped) = parse_reply(text, &f);
        assert_eq!(prose, "Here's a start.");
        let fields: Vec<_> = props.iter().map(|p| p.field.as_str()).collect();
        assert_eq!(fields, ["personality", "tags", "alternate_greetings"]);
        assert_eq!(props[1].after, serde_json::json!(["keeper", "sea"]));
        assert_eq!(props[2].op, "add");
        assert_eq!(dropped, ["creator"]);
    }

    #[test]
    fn limits_are_proposed_and_accepted_as_the_authors() {
        let (conn, id) = db();
        let d = create::get_draft(&conn, &id).unwrap();
        let (_, props, _) = parse_reply(
            "```changes\n[{\"field\":\"limits\",\"value\":{\"wont_do\":[\"lies to a child\"],\"never_goes\":\"nothing\"}}]\n```",
            &d.fields,
        );
        assert_eq!(props.len(), 1);
        append(&conn, &id, "kyma", "", &props).unwrap();
        let v = resolve(&conn, &id, &props[0].id, true, None).unwrap();
        let l = v.draft.fields.limits.unwrap();
        assert!(l.declared);
        assert_eq!(serde_json::to_value(&l.wont_do).unwrap(), serde_json::json!(["lies to a child"]));
        assert_eq!(serde_json::to_value(&l.never_goes).unwrap(), serde_json::json!("nothing"));
        assert_eq!(v.draft.provenance.get("limits").map(String::as_str), Some("assisted"));
    }

    #[test]
    fn next_steps_come_out_of_the_reply() {
        let (rest, next) = take_next("Lovely.\n```next\n[\"Write the storm night\", \"\", \"Give her a sister\"]\n```");
        assert_eq!(rest.trim(), "Lovely.");
        assert_eq!(next, ["Write the storm night", "Give her a sister"]);
    }

    #[test]
    fn no_block_means_no_changes() {
        let (prose, props, dropped) = parse_reply("What does she want most?", &CharacterFields::default());
        assert_eq!(prose, "What does she want most?");
        assert!(props.is_empty() && dropped.is_empty());
    }

    fn set_description(conn: &Connection, id: &str, text: &str) -> CharacterFields {
        let d = create::get_draft(conn, id).unwrap();
        let f = CharacterFields { description: text.into(), ..d.fields };
        create::update_draft(conn, id, &f, &d.provenance).unwrap();
        create::get_draft(conn, id).unwrap().fields
    }

    /// Ask Kyma for details against a real model (KYMA_LIVE_BASE_URL): a card
    /// that states its age, and one that doesn't.
    #[tokio::test]
    #[ignore]
    async fn live_details() {
        let base = std::env::var("KYMA_LIVE_BASE_URL").expect("KYMA_LIVE_BASE_URL");
        let cfg = crate::llm::LlmConfig {
            api_key: String::new(),
            model: std::env::var("KYMA_LIVE_MODEL").unwrap_or_else(|_| "claude-sonnet-5-5".into()),
            max_tokens: 1500,
            context_window: None,
            provider: crate::llm::Provider::OpenaiCompatible,
            base_url: base,
            connect_timeout_secs: 10,
            request_timeout_secs: 300,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        };
        let client = reqwest::Client::new();
        for words in [
            "Maud keeps the lighthouse at Saltmarsh. Age: 62. Tall and broad from forty years of hauling oil up the stairs; grey eyes, a voice like gravel.",
            "Wren is a young woman who runs messages across the harbour rooftops. Small, wiry, quick to laugh.",
        ] {
            let (conn, id) = db();
            let f = set_description(&conn, &id, words);
            let d = create::get_draft(&conn, &id).unwrap();
            assert_eq!(d.fields.description, f.description);
            append(&conn, &id, "you", "Fill in the details from the card, please.\n\n(About: Details (age, height and the rest))", &[]).unwrap();
            let v = view(&conn, &id).unwrap();
            let text = crate::llm::call(&client, &cfg, &system_prompt(&v.draft), messages(&v.turns)).await.unwrap();
            let (prose, props, dropped) = parse_reply_with(&text, &v.draft.fields, &ask_defs());
            println!("\nCARD: {words}\nKYMA: {prose}");
            for p in &props {
                println!("  [{} {}] {}", p.field, p.label.as_deref().unwrap_or(""), p.after);
            }
            println!("  dropped: {dropped:?}");
        }
    }

    #[test]
    fn kyma_suggests_details_and_an_accepted_one_is_assisted() {
        let (conn, id) = db();
        let f = set_description(&conn, &id, "Maud keeps the light. Age: 25. Tall and broad from hauling oil.");
        let text = "She says Age: 25.\n```changes\n[{\"field\":\"details.age\",\"value\":\"25\"},{\"field\":\"details.build\",\"value\":\"broad\"},\
{\"field\":\"details.own\",\"label\":\"Eye colour\",\"value\":\"grey\"},{\"field\":\"details.fam_x.field_a\",\"value\":\"x\"}]\n```";
        let (_, props, dropped) = parse_reply(text, &f);
        let got: Vec<_> = props.iter().map(|p| (p.field.as_str(), p.label.as_deref().unwrap_or(""))).collect();
        assert_eq!(got, [("details.age", "Age"), ("details.build", "Build"), ("details.own.eye_colour", "Eye colour")]);
        assert_eq!(dropped.len(), 1, "a field no loaded pack declares is dropped: {dropped:?}");
        append(&conn, &id, "kyma", "", &props).unwrap();
        resolve(&conn, &id, &props[0].id, true, None).unwrap();
        resolve(&conn, &id, &props[2].id, true, None).unwrap();
        let v = resolve(&conn, &id, &props[1].id, true, Some(Value::from("broad-shouldered"))).unwrap();
        let ds: Vec<_> = v.draft.fields.details.iter().map(|d| (d.id.as_str(), d.label.as_str(), d.value.as_str())).collect();
        assert!(ds.contains(&("age", "Age", "25")) && ds.contains(&("build", "Build", "broad-shouldered")) && ds.contains(&("own.eye_colour", "Eye colour", "grey")), "{ds:?}");
        assert_eq!(v.draft.provenance.get("details.age").map(String::as_str), Some("assisted"));
        assert_eq!(v.draft.provenance.get("details").map(String::as_str), Some("assisted"));
    }

    #[test]
    fn kyma_never_guesses_an_age() {
        let (conn, id) = db();
        let ask = "```changes\n[{\"field\":\"details.age\",\"value\":\"19\"}]\n```";
        for words in ["A young woman who keeps the light.", "Maud is a student at the harbour school.", "Age: 30. Her brother is 19."] {
            let f = set_description(&conn, &id, words);
            let (_, props, dropped) = parse_reply(ask, &f);
            assert!(props.is_empty(), "{words}: no age stated as 19, so none is suggested");
            assert!(dropped[0].contains("not stated"), "{dropped:?}");
        }
        let f = set_description(&conn, &id, "Age: 30.");
        assert_eq!(parse_reply(&ask.replace("19", "30"), &f).1.len(), 1, "a stated age can be suggested");
        let mut with_age = f.clone();
        with_age.details.push(Detail { id: "age".into(), label: "Age".into(), value: "31".into(), ..Default::default() });
        let (_, props, dropped) = parse_reply(&ask.replace("19", "30"), &with_age);
        assert!(props.is_empty() && dropped[0].contains("author's Age"), "the author's Age is never replaced");
    }

    #[test]
    fn gated_fields_are_never_kymas_to_suggest() {
        let gated = FieldDef { id: "fam_x.field_a".into(), label: "Field A".into(), gated: true, ..Default::default() };
        let mut defs = fields::canonical();
        defs.push(gated);
        let (_, props, dropped) = parse_reply_with("```changes\n[{\"field\":\"details.fam_x.field_a\",\"value\":\"x\"}]\n```", &CharacterFields::default(), &defs);
        assert!(props.is_empty() && dropped.len() == 1);
        let prompt = details_section(&CharacterFields::default(), &ask_defs());
        assert!(prompt.contains("details.height") && prompt.contains("Never guess"));
    }

    #[test]
    fn nothing_changes_until_accepted_and_accepted_is_assisted() {
        let (conn, id) = db();
        let d = create::get_draft(&conn, &id).unwrap();
        let (_, props, _) = parse_reply(
            "```changes\n[{\"field\":\"personality\",\"value\":\"Dry.\"},{\"field\":\"scenario\",\"value\":\"A storm.\"}]\n```",
            &d.fields,
        );
        append(&conn, &id, "kyma", "Two ideas.", &props).unwrap();
        assert_eq!(create::get_draft(&conn, &id).unwrap().fields.personality, "");
        let v = resolve(&conn, &id, &props[0].id, true, None).unwrap();
        assert_eq!(v.draft.fields.personality, "Dry.");
        assert_eq!(v.draft.provenance.get("personality").map(String::as_str), Some("assisted"));
        let v = resolve(&conn, &id, &props[1].id, false, None).unwrap();
        assert_eq!(v.draft.fields.scenario, "");
        let states: Vec<_> = v.turns[0].proposals.iter().map(|p| p.state.as_str()).collect();
        assert_eq!(states, ["accepted", "rejected"]);
    }

    #[test]
    fn add_appends_without_duplicates_and_edits_win() {
        let (conn, id) = db();
        let d = create::get_draft(&conn, &id).unwrap();
        let (_, props, _) = parse_reply(
            "```changes\n[{\"field\":\"tags\",\"op\":\"add\",\"value\":[\"sea\",\"keeper\"]},{\"field\":\"name\",\"value\":\"Maud\"}]\n```",
            &d.fields,
        );
        append(&conn, &id, "kyma", "", &props).unwrap();
        resolve(&conn, &id, &props[0].id, true, None).unwrap();
        let v = resolve(&conn, &id, &props[1].id, true, Some(Value::from("Maude"))).unwrap();
        assert_eq!(v.draft.fields.tags, ["sea", "keeper"]);
        assert_eq!(v.draft.fields.name, "Maude");
        assert_eq!(v.turns[0].proposals[1].state, "edited");
    }

    const THREE: &str = "Maud keeps the light.\n\nShe collects lost letters.\n\nShe never opens them.";

    fn with_description(conn: &Connection, id: &str) -> CharacterFields {
        let d = create::get_draft(conn, id).unwrap();
        let mut f = d.fields.clone();
        f.description = THREE.into();
        create::update_draft(conn, id, &f, &d.provenance).unwrap();
        f
    }

    #[test]
    fn a_narrow_edit_changes_one_paragraph_and_keeps_the_rest() {
        let (conn, id) = db();
        let f = with_description(&conn, &id);
        let (_, props, dropped) = parse_reply(
            "```changes\n[{\"field\":\"description\",\"op\":\"edit\",\"find\":\"She collects lost letters.\",\"value\":\"She collects lost letters and drowned postcards.\"},\
{\"field\":\"description\",\"op\":\"append\",\"value\":\"Gulls follow her.\"},\
{\"field\":\"description\",\"op\":\"prepend\",\"value\":\"Known as Old Maud.\"}]\n```",
            &f,
        );
        assert!(dropped.is_empty(), "{dropped:?}");
        assert_eq!(props.iter().map(|p| p.op.as_str()).collect::<Vec<_>>(), ["edit", "append", "prepend"]);
        assert_eq!(props[0].before, serde_json::json!("She collects lost letters."));
        append(&conn, &id, "kyma", "", &props).unwrap();
        let v = resolve(&conn, &id, &props[0].id, true, None).unwrap();
        assert_eq!(v.draft.fields.description, "Maud keeps the light.\n\nShe collects lost letters and drowned postcards.\n\nShe never opens them.");
        resolve(&conn, &id, &props[1].id, true, None).unwrap();
        let v = resolve(&conn, &id, &props[2].id, true, None).unwrap();
        assert_eq!(
            v.draft.fields.description,
            "Known as Old Maud.\n\nMaud keeps the light.\n\nShe collects lost letters and drowned postcards.\n\nShe never opens them.\n\nGulls follow her."
        );
        assert_eq!(v.draft.provenance.get("description").map(String::as_str), Some("assisted"));
    }

    #[test]
    fn an_edit_whose_passage_moved_fails_visibly_and_changes_nothing() {
        let (conn, id) = db();
        let f = with_description(&conn, &id);
        let (_, props, _) = parse_reply(
            "```changes\n[{\"field\":\"description\",\"op\":\"edit\",\"find\":\"She never opens them.\",\"value\":\"She opens one a year.\"}]\n```",
            &f,
        );
        append(&conn, &id, "kyma", "", &props).unwrap();
        // The author rewrites that paragraph by hand before accepting.
        let d = create::get_draft(&conn, &id).unwrap();
        let mut g = d.fields.clone();
        g.description = "Maud keeps the light.\n\nShe reads every letter.".into();
        create::update_draft(&conn, &id, &g, &d.provenance).unwrap();
        let err = resolve(&conn, &id, &props[0].id, true, None).unwrap_err();
        assert!(err.contains("Couldn't find") && err.contains("nothing was changed"), "{err}");
        let v = view(&conn, &id).unwrap();
        assert_eq!(v.draft.fields.description, "Maud keeps the light.\n\nShe reads every letter.", "the field is untouched");
        assert_eq!(v.turns[0].proposals[0].state, "waiting", "the suggestion stays so it can be set aside or retried");
        // A passage Kyma can't find in the draft isn't even shown.
        let (_, none, dropped) = parse_reply("```changes\n[{\"field\":\"description\",\"op\":\"edit\",\"find\":\"not in the card\",\"value\":\"x\"}]\n```", &f);
        assert!(none.is_empty() && dropped.len() == 1, "{dropped:?}");
    }

    #[test]
    fn the_prompt_teaches_the_narrow_edits() {
        let (conn, id) = db();
        let p = system_prompt(&create::get_draft(&conn, &id).unwrap());
        assert!(p.contains("\"op\": \"edit\"") && p.contains("append") && p.contains("Never send one paragraph as a replace"));
    }

    #[test]
    fn prompt_carries_the_draft_and_messages_alternate() {
        let (conn, id) = db();
        let d = create::get_draft(&conn, &id).unwrap();
        assert!(system_prompt(&d).contains("lost letters"));
        append(&conn, &id, "kyma", "Hello.", &[]).unwrap();
        append(&conn, &id, "you", "Hi", &[]).unwrap();
        append(&conn, &id, "you", "More", &[]).unwrap();
        let m = messages(&turns(&conn, &id).unwrap());
        let roles: Vec<_> = m.iter().map(|x| x.role.as_str()).collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
    }

    /// Drives a real lane headless: `KYMA_LIVE_BASE_URL=http://127.0.0.1:8765/v1
    /// cargo test --lib assist::tests::live_assist -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn live_assist() {
        let base = std::env::var("KYMA_LIVE_BASE_URL").expect("KYMA_LIVE_BASE_URL");
        let cfg = crate::llm::LlmConfig {
            api_key: String::new(),
            model: std::env::var("KYMA_LIVE_MODEL").unwrap_or_else(|_| "claude-sonnet-5-5".into()),
            max_tokens: 1500,
            context_window: None,
            provider: crate::llm::Provider::OpenaiCompatible,
            base_url: base,
            connect_timeout_secs: 10,
            request_timeout_secs: 300,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        };
        let client = reqwest::Client::new();
        let (conn, id) = db();
        let d = create::get_draft(&conn, &id).unwrap();
        append(&conn, &id, "kyma", &opening(&d), &[]).unwrap();
        for line in [
            "Her name is Maud. Sixties, dry humour, and she secretly reads the letters before she decides whether to send them on. Suggest a personality, a first message and a few tags.",
            "Lovely. Make her a touch warmer, and add two more openings.",
        ] {
            append(&conn, &id, "you", line, &[]).unwrap();
            let v = view(&conn, &id).unwrap();
            let text = crate::llm::call(&client, &cfg, &system_prompt(&v.draft), messages(&v.turns)).await.unwrap();
            let (prose, props, dropped) = parse_reply(&text, &v.draft.fields);
            println!("\nYOU: {line}\nKYMA: {prose}");
            for p in &props {
                println!("  [{} {}] {}", p.op, p.field, p.after);
            }
            println!("  dropped: {dropped:?}");
            append(&conn, &id, "kyma", &prose, &props).unwrap();
            for p in &props {
                resolve(&conn, &id, &p.id, true, None).unwrap();
            }
        }
        let d = create::get_draft(&conn, &id).unwrap();
        println!("\nFINAL name={} tags={:?} openings={} prov={:?}", d.fields.name, d.fields.tags, d.fields.alternate_greetings.len(), d.provenance);
    }

    #[test]
    fn a_cut_off_block_never_shows_as_kymas_words() {
        let t = "Here's a start.\n```changes\n[{\"field\":\"name\",\"val";
        assert_eq!(drop_unfinished(t), "Here's a start.");
        let whole = "Hi.\n```changes\n[]\n```";
        assert_eq!(drop_unfinished(whole), whole);
        assert!(nothing_read(true, &[]).contains("length limit"));
        assert!(nothing_read(false, &["x".into()]).contains("form Kyma could read"));
        assert!(!nothing_read(false, &[]).contains("nothing to add"));
    }

    #[test]
    fn materials_reach_the_prompt_with_what_each_verb_allows() {
        let (conn, id) = db();
        let guide = crate::assistant::ensure(&conn).unwrap();
        let mut d = create::get_draft(&conn, &id).unwrap();
        d.fields.uses = vec![
            serde_json::json!({"materialId": guide, "verb": "inspire", "name": "Kyma"}),
            serde_json::json!({"materialId": "gone", "verb": "link", "name": "Missing"}),
        ];
        let m = materials_text(&conn, &d);
        assert!(m.contains("Kyma (inspire: borrow mood, style and themes only"));
        assert!(!m.contains("Missing"));
        assert!(system_prompt_with(&d, &m).contains("Materials the author pulled in"));
        d.fields.uses[0]["verb"] = "link".into();
        assert!(materials_text(&conn, &d).contains("never change or contradict"));
        assert!(!system_prompt(&d).contains("Materials the author"));
    }

    // ── kyma-assist-parser-tolerance-v0: T1-T9 ────────────────────────────

    /// Erah's verbatim malformed example (notes artifact, sha 615d498f...),
    /// as one NDJSON block inside a bare ``` fence.
    const ERAH_NDJSON_BODY: &str = r#"{"field": "details.age", "value": "28"}
{"field": "details.species", "value": "Human"}
{"field": "details.gender", "value": "Female"}
{"field": "details.pronouns", "value": "she/her"}
{"field": "details.height", "value": "5'6\""}
{"field": "details.build", "value": "Voluptuous, hourglass figure"}
{"field": "details.own", "label": "Hair color", "value": "Auburn"}
{"field": "details.own", "label": "Eye color", "value": "Green"}"#;

    /// The card words that state the age 28, so the age rule passes.
    fn erah_card() -> CharacterFields {
        CharacterFields {
            description: "Mara, Age: 28, auburn-haired herbalist, green eyes, 5'6, hourglass build, she/her.".into(),
            ..Default::default()
        }
    }

    #[test]
    fn t1_fence_array_parses_regression() {
        let f = CharacterFields { name: "Maud".into(), ..Default::default() };
        let text = "Here's a start.\n```changes\n[{\"field\":\"personality\",\"value\":\"Dry, patient.\"},{\"field\":\"tags\",\"value\":\"keeper, sea\"}]\n```";
        let (prose, props, dropped) = parse_reply(text, &f);
        assert_eq!(prose, "Here's a start.");
        let fields: Vec<_> = props.iter().map(|p| p.field.as_str()).collect();
        assert_eq!(fields, ["personality", "tags"]);
        assert!(dropped.is_empty(), "{dropped:?}");
    }

    #[test]
    fn t2_ndjson_fenced_erah_example_eight_items() {
        let f = erah_card();
        let text = format!("Here are the details fields:\n```changes\n{ERAH_NDJSON_BODY}\n```");
        let (prose, props, dropped) = parse_reply_with(&text, &f, &fields::canonical());
        assert_eq!(prose, "Here are the details fields:");
        assert_eq!(props.len(), 8, "{props:?}");
        let got: Vec<(&str, &str)> = props.iter().map(|p| (p.field.as_str(), p.label.as_deref().unwrap_or(""))).collect();
        assert_eq!(got, [
            ("details.age", "Age"),
            ("details.species", "Species"),
            ("details.gender", "Gender"),
            ("details.pronouns", "Pronouns"),
            ("details.height", "Height"),
            ("details.build", "Build"),
            ("details.own.hair_color", "Hair color"),
            ("details.own.eye_color", "Eye color"),
        ]);
        assert_eq!(props[0].after, serde_json::json!("28"));
        assert!(dropped.is_empty(), "{dropped:?}");
    }

    #[test]
    fn t3_unfenced_ndjson_prose_line_kept() {
        let f = erah_card();
        let text = format!("Here are the details fields:\n{ERAH_NDJSON_BODY}");
        let (prose, props, dropped) = parse_reply_with(&text, &f, &fields::canonical());
        assert_eq!(props.len(), 8, "{props:?}");
        assert_eq!(prose, "Here are the details fields:");
        assert!(dropped.is_empty(), "{dropped:?}");
    }

    #[test]
    fn t4_wrong_fence_tag_bare_fence_stripped() {
        let f = erah_card();
        let text = format!("Here are the details fields:\n```\n{ERAH_NDJSON_BODY}\n```");
        let (prose, props, dropped) = parse_reply_with(&text, &f, &fields::canonical());
        assert_eq!(props.len(), 8, "{props:?}");
        assert_eq!(prose, "Here are the details fields:");
        assert!(dropped.is_empty(), "{dropped:?}");
    }

    #[test]
    fn t5_truncated_array_recovers_items() {
        let f = erah_card();
        // Fenced array cut mid-array: the first two items are complete, the
        // third is cut off mid-line.
        let text = "Here are the details fields:\n```changes\n[{\"field\":\"details.age\",\"value\":\"28\"},\n{\"field\":\"details.species\",\"value\":\"Human\"},\n{\"field\":\"details.gender\",\"value\":\"Fem\n```";
        let (prose, props, dropped) = parse_reply_with(text, &f, &fields::canonical());
        let got: Vec<&str> = props.iter().map(|p| p.field.as_str()).collect();
        assert_eq!(got, ["details.species"], "{props:?}");
        assert_eq!(prose, "Here are the details fields:");
        assert!(dropped.is_empty(), "{dropped:?}");
    }

    #[test]
    fn t6_prose_untouched_no_items() {
        let f = CharacterFields::default();
        let text = "The field of study is interesting.\n\nI have no suggestions for you.";
        let (prose, props, dropped) = parse_reply(text, &f);
        assert_eq!(prose, text);
        assert!(props.is_empty(), "{props:?}");
        assert!(dropped.is_empty(), "{dropped:?}");
    }

    #[test]
    fn t7_mixed_drop_valid_invalid_unknown() {
        let f = erah_card();
        let text = "Here are the details fields:\n{\"field\":\"details.species\",\"value\":\"Human\"}\nnot json at all\n{\"field\":\"details.unknown_field\",\"value\":\"x\"}";
        let (prose, props, dropped) = parse_reply_with(text, &f, &fields::canonical());
        assert_eq!(props.len(), 1, "{props:?}");
        assert_eq!(props[0].field, "details.species");
        assert_eq!(dropped, ["details.unknown_field (not a field Kyma may suggest)"], "{dropped:?}");
        assert!(prose.contains("not json at all"), "{prose:?}");
        assert!(prose.contains("Here are the details fields:"), "{prose:?}");
    }

    #[test]
    fn t8_age_guard_survives_lenient_path() {
        let f = CharacterFields {
            description: "A young woman who keeps the light.".into(),
            ..Default::default()
        };
        let text = "Here are the details fields:\n{\"field\":\"details.age\",\"value\":\"28\"}";
        let (_, props, dropped) = parse_reply_with(text, &f, &fields::canonical());
        assert!(props.is_empty(), "{props:?}");
        assert_eq!(dropped, ["details.age (not stated in the card's words)"], "{dropped:?}");
    }

    #[test]
    fn t9_own_label_preserved() {
        let f = erah_card();
        let text = "Here are the details fields:\n{\"field\":\"details.own\",\"label\":\"Hair color\",\"value\":\"Auburn\"}";
        let (_, props, dropped) = parse_reply_with(text, &f, &fields::canonical());
        assert_eq!(props.len(), 1, "{props:?}");
        assert_eq!(props[0].label.as_deref(), Some("Hair color"));
        assert_eq!(props[0].field, "details.own.hair_color");
        assert_eq!(props[0].after, serde_json::json!("Auburn"));
        assert!(dropped.is_empty(), "{dropped:?}");
    }
}

