//! Scenes with Kyma (SCENE-ENGINE r4 §4, Create C4 for scenes): talk about a
//! scene and Kyma suggests parts of it (place, stakes, roles, beats, tracks…)
//! as pending suggestions you accept or set aside. Same rules as characters
//! (`assist.rs`): the model proposes, you commit; every suggestion is checked
//! against the scene's shape first; situations must be in the catalog.

use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};

use crate::textedit;
use crate::assist::{self, DraftTurn, Proposal};
use crate::llm::anthropic::ApiMessage;
use crate::mods::psychology::scenes as psy;
use crate::scenes::{self, Scene, SceneView};

fn cat() -> Option<&'static dyn scenes::Catalog> {
    crate::gate::scene_catalog(crate::mods::ALL)
}

/// library.db v14: the conversation on a scene.
pub const SCENE_ASSIST_SCHEMA_V14: &str = r#"
CREATE TABLE IF NOT EXISTS scene_turn (
    id TEXT PRIMARY KEY,
    scene_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    proposals TEXT NOT NULL DEFAULT '[]',
    next TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS scene_turn_by_scene ON scene_turn(scene_id, seq);
"#;

const TABLE: &str = "scene_turn";
const OWNER: &str = "scene_id";

/// How a field takes a value.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Text,
    /// A list of strings: replace or add.
    List,
    /// Situation ids from the catalog: replace or add.
    Situations,
    /// One structured thing added to a list: a role, a beat or a track.
    Role,
    Beat,
    Track,
}

/// What Kyma may suggest on a scene: (path, label, shape).
const FIELDS: &[(&str, &str, Shape)] = &[
    ("title", "Title", Shape::Text),
    ("logline", "Logline (the scene in a sentence)", Shape::Text),
    ("context.place", "Place", Shape::Text),
    ("context.time", "Time", Shape::Text),
    ("context.mood", "Mood", Shape::Text),
    ("context.setting", "The room in prose: what's there, the exits, what someone might reach for", Shape::Text),
    ("tension.stakes", "Stakes", Shape::Text),
    ("tension.situations", "Situations (ids from the catalog below)", Shape::Situations),
    ("tension.secret", "Secret (GM only, never shown to players)", Shape::Text),
    ("charge.intent", "Charge: what the author wants between people, in words", Shape::Text),
    ("opener.text", "Opener (the first line of play)", Shape::Text),
    ("opener.alternates", "Other openers", Shape::List),
    ("ends", "Ways the scene can end", Shape::List),
    ("roles", "Add a role: {name, kind: pc|npc|hand-of-fate|gm, note}", Shape::Role),
    ("beats", "Add a beat: {name, text, turn} (fires on that turn)", Shape::Beat),
    ("tracks", "Add a track: {name, note, start, min, max, drift}", Shape::Track),
];

fn shape_of(path: &str) -> Option<Shape> {
    FIELDS.iter().find(|(p, _, _)| *p == path).map(|(_, _, s)| *s)
}

#[derive(Debug, Clone, Serialize)]
pub struct SceneAssistView {
    pub scene: SceneView,
    pub turns: Vec<DraftTurn>,
}

pub fn view(conn: &Connection, scene_id: &str) -> Result<SceneAssistView, String> {
    let s = scenes::get(conn, scene_id)?;
    Ok(SceneAssistView { scene: scenes::view(conn, s, cat())?, turns: assist::turns_in(conn, TABLE, OWNER, scene_id)? })
}

pub fn append(conn: &Connection, scene_id: &str, role: &str, content: &str, proposals: &[Proposal], next: &[String]) -> Result<String, String> {
    assist::append_in(conn, TABLE, OWNER, scene_id, role, content, proposals, next)
}

pub fn messages(turns: &[DraftTurn]) -> Vec<ApiMessage> {
    assist::messages(turns)
}

/// Kyma's first line on a scene, written without a model.
pub fn opening(s: &Scene) -> String {
    if s.title.trim().is_empty() && s.logline.trim().is_empty() {
        "What's the scene? A line, a place, a moment, or something you've written to build from. I'll suggest its parts as we go, and nothing changes until you accept it.".into()
    } else {
        let what = if s.logline.trim().is_empty() { s.title.trim() } else { s.logline.trim() };
        format!("Let's build \"{what}\". Tell me what you want it to feel like, or ask me for roles, stakes or an opener. Nothing changes until you accept it.")
    }
}

fn get_path<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(v, |cur, k| cur.get(k))
}

fn set_path(v: &mut Value, path: &str, x: Value) {
    let mut cur = v;
    let keys: Vec<&str> = path.split('.').collect();
    for k in &keys[..keys.len() - 1] {
        cur = &mut cur[*k];
    }
    cur[keys[keys.len() - 1]] = x;
}

fn show(v: &Value) -> String {
    match v {
        Value::String(s) if s.trim().is_empty() => "(empty)".into(),
        Value::String(s) => s.clone(),
        Value::Array(a) if a.is_empty() => "(none)".into(),
        Value::Null => "(empty)".into(),
        other => other.to_string(),
    }
}

/// The system prompt: who Kyma is here, the scene as it stands, the catalog, and the protocol.
pub fn system_prompt(s: &Scene) -> String {
    let mut p = String::from(
        "You are Kyma, the assistant built into the Kyma app, helping someone design a roleplay scene in Create. \
You are a collaborator, not a character: never narrate the scene as play, never use asterisk actions.\n\n\
A Kyma scene is: roles (seats that characters or the player fill, each with a note), a context (place, time, mood, the room), \
tension (stakes, situations from a catalog that put pressure on people, a GM-only secret), a charge (what the author wants between people), \
an opener, beats (things that happen on a turn), tracks (numbers that drift and move, like food or suspicion), a clock, and ways it can end.\n\n\
How to work:\n\
- Answer what the author actually said first. If they give material (a poem, a premise, a place), tell them what you see in it before asking anything.\n\
- Take their material seriously: build on its themes and tone; never push one they haven't chosen.\n\
- Talk briefly, in plain text (no markdown). Ask at most one or two questions, only ones their material raises.\n\
- Propose parts when you have enough. You may propose several at once. Keep what the author wrote unless they ask for a change.\n\
- In the opener, refer to the player as {{user}}.\n\
- The author accepts or rejects each proposal; say what you proposed in a sentence, not the full text again.\n\n\
To propose, put one fenced block after your reply:\n\
```changes\n\
[{\"field\": \"context.mood\", \"value\": \"...\"}, {\"field\": \"roles\", \"value\": {\"name\": \"the keeper\", \"kind\": \"npc\", \"note\": \"...\"}}]\n\
```\n\
For list fields (situations, other openers, ends) use \"op\": \"add\" to append. Roles, beats and tracks go one per entry; to change one that exists, propose it again with the same name.\n\
Then always end with a block of two or three short things the author might say next, grounded in their material (plain words, no {{user}}):\n\
```next\n\
[\"...\", \"...\"]\n\
```\n\n\
",
    );
    p.push_str(textedit::PROMPT);
    p.push_str("\nFields you may propose:\n");
    for (k, label, _) in FIELDS {
        p.push_str(&format!("- {k}: {label}\n"));
    }
    p.push_str("\nSituations in the catalog (id: name, essence):\n");
    for si in psy::situations() {
        p.push_str(&format!("- {}: {}, {}\n", si.id, si.name, si.essence));
    }
    let v = serde_json::to_value(s).unwrap_or(Value::Null);
    p.push_str("\nThe scene as it stands now:\n");
    for (k, label, shape) in FIELDS {
        let x = get_path(&v, k).cloned().unwrap_or(Value::Null);
        let shown = match shape {
            Shape::Role => s.roles.iter().map(|r| format!("- {} ({}): {}", r.name, r.kind, r.note)).collect::<Vec<_>>().join("\n"),
            Shape::Beat => s.beats.iter().map(|b| format!("- {}: {}", b.name, b.text)).collect::<Vec<_>>().join("\n"),
            Shape::Track => s.tracks.iter().map(|t| format!("- {} ({}..{}, starts {}): {}", t.name, t.min, t.max, t.start, t.note)).collect::<Vec<_>>().join("\n"),
            _ => show(&x),
        };
        p.push_str(&format!("[{k}] {label}:\n{}\n\n", if shown.is_empty() { "(none)".into() } else { shown }));
    }
    p
}

fn str_list(raw: &Value) -> Vec<String> {
    match raw {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        Value::String(s) if !s.trim().is_empty() => vec![s.trim().to_string()],
        _ => vec![],
    }
}

fn slug(s: &str) -> String {
    let out: String = s.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    out.split('-').filter(|x| !x.is_empty()).collect::<Vec<_>>().join("-")
}

/// Check one suggested value against its field. None drops it.
fn valid(path: &str, shape: Shape, raw: &Value) -> Option<Value> {
    match shape {
        Shape::Text => raw.as_str().map(str::trim).filter(|s| !s.is_empty()).map(Value::from),
        Shape::List => Some(str_list(raw)).filter(|l| !l.is_empty()).map(Value::from),
        Shape::Situations => {
            let known: Vec<String> = psy::situations().into_iter().map(|s| s.id).collect();
            Some(str_list(raw).into_iter().filter(|id| known.contains(id)).collect::<Vec<_>>()).filter(|l| !l.is_empty()).map(Value::from)
        }
        Shape::Role => {
            let name = raw.get("name")?.as_str()?.trim();
            if name.is_empty() {
                return None;
            }
            let kind = raw.get("kind").and_then(Value::as_str).filter(|k| ["pc", "npc", "hand-of-fate", "gm"].contains(k)).unwrap_or("npc");
            let note = raw.get("note").and_then(Value::as_str).unwrap_or("").trim();
            Some(json!({"name": name, "kind": kind, "note": note}))
        }
        Shape::Beat => {
            let name = raw.get("name")?.as_str()?.trim();
            let text = raw.get("text").and_then(Value::as_str).unwrap_or("").trim();
            if name.is_empty() || text.is_empty() {
                return None;
            }
            let turn = raw.get("turn").and_then(Value::as_u64).unwrap_or(3).clamp(1, 99);
            Some(json!({"name": name, "text": text, "trigger": {"kind": "turn", "turn": turn}, "changes": [], "repeatable": false}))
        }
        Shape::Track => {
            let name = raw.get("name")?.as_str()?.trim();
            if name.is_empty() {
                return None;
            }
            let num = |k: &str, d: f64| raw.get(k).and_then(Value::as_f64).unwrap_or(d);
            let (min, max) = (num("min", 0.0), num("max", 10.0));
            if max <= min {
                return None;
            }
            let start = num("start", (min + max) / 2.0).clamp(min, max);
            let note = raw.get("note").and_then(Value::as_str).unwrap_or("").trim();
            let _ = path;
            Some(json!({"id": slug(name), "name": name, "note": note, "start": start, "min": min, "max": max, "drift": num("drift", 0.0)}))
        }
    }
}

fn name_key(v: &Value) -> String {
    v.get("name").and_then(Value::as_str).unwrap_or("").trim().to_lowercase()
}

/// The role, beat or track already in the scene with this suggestion's name.
fn named<'a>(scene: &'a Value, field: &str, after: &Value) -> Option<&'a Value> {
    let key = name_key(after);
    get_path(scene, field)?.as_array()?.iter().find(|x| !key.is_empty() && name_key(x) == key)
}

/// The existing entry cut down to the keys the suggestion carries, so before and after compare.
fn shown_like(existing: &Value, after: &Value) -> Value {
    let keys = after.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
    Value::Object(keys.into_iter().filter_map(|k| existing.get(&k).map(|x| (k, x.clone()))).collect())
}

/// Split a reply into prose and checked suggestions (dropped ones are named).
pub fn parse_reply(text: &str, s: &Scene) -> (String, Vec<Proposal>, Vec<String>) {
    let (prose, block) = match assist::find_block(text) {
        Some((start, end, body)) => (assist::tidy(&format!("{}\n\n{}", &text[..start], &text[end..])), Some(body)),
        None => (assist::tidy(text), None),
    };
    let mut proposals = Vec::new();
    let mut dropped = Vec::new();
    let Some(body) = block else { return (prose, proposals, dropped) };
    let items: Vec<Value> = match serde_json::from_str::<Value>(body.trim()) {
        Ok(Value::Array(a)) => a,
        Ok(v @ Value::Object(_)) => vec![v],
        _ => {
            dropped.push("a change block that wasn't valid JSON".into());
            return (prose, proposals, dropped);
        }
    };
    let current = serde_json::to_value(s).unwrap_or(Value::Null);
    for it in items {
        let field = it.get("field").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let Some(shape) = shape_of(&field) else {
            dropped.push(if field.is_empty() { "a change with no field".into() } else { field });
            continue;
        };
        if matches!(shape, Shape::Text) {
            let current = get_path(&current, &field).and_then(Value::as_str).unwrap_or("").to_string();
            match textedit::read(&it, &current, &field, field == "title") {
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
        let raw = it.get("value").cloned().unwrap_or(Value::Null);
        let Some(after) = valid(&field, shape, &raw) else {
            dropped.push(field);
            continue;
        };
        let existing = named(&current, &field, &after).cloned();
        let op = match shape {
            Shape::Role | Shape::Beat | Shape::Track if existing.is_some() => "update",
            Shape::Role | Shape::Beat | Shape::Track => "add",
            Shape::List | Shape::Situations if it.get("op").and_then(Value::as_str) == Some("add") => "add",
            _ => "replace",
        };
        let before = match shape {
            Shape::Role | Shape::Beat | Shape::Track => existing.map(|e| shown_like(&e, &after)).unwrap_or(Value::Null),
            _ => get_path(&current, &field).cloned().unwrap_or(Value::Null),
        };
        if op != "add" && before == after {
            continue;
        }
        proposals.push(Proposal { id: uuid::Uuid::new_v4().to_string(), field, op: op.into(), find: None, before, after, state: "waiting".into(), label: None });
    }
    (prose, proposals, dropped)
}

/// Accept (with your edit, for text and lists) or set aside one suggestion.
pub fn resolve(conn: &Connection, scene_id: &str, proposal_id: &str, accept: bool, edited: Option<Value>) -> Result<SceneAssistView, String> {
    let turns = assist::turns_in(conn, TABLE, OWNER, scene_id)?;
    let turn = turns
        .iter()
        .find(|t| t.proposals.iter().any(|p| p.id == proposal_id))
        .ok_or("That suggestion isn't on this scene any more.")?;
    let mut props = turn.proposals.clone();
    let p = props.iter_mut().find(|p| p.id == proposal_id).expect("found above");
    if p.state != "waiting" {
        return view(conn, scene_id);
    }
    if accept {
        let shape = shape_of(&p.field).ok_or("Unknown field")?;
        let value = match &edited {
            Some(e) => valid(&p.field, shape, e).ok_or("That edit doesn't fit the field.")?,
            None => p.after.clone(),
        };
        let mut v = serde_json::to_value(scenes::get(conn, scene_id)?).map_err(assist::err)?;
        let next = if matches!(shape, Shape::Text) && textedit::is_partial(&p.op) && textedit::is_text_op(&p.op) {
            let text = value.as_str().ok_or("That edit doesn't fit the field.")?;
            let current = get_path(&v, &p.field).and_then(Value::as_str).unwrap_or("").to_string();
            Value::from(textedit::apply(&current, &p.op, p.find.as_deref(), text, &format!("the {}", p.field.rsplit('.').next().unwrap_or(&p.field)))?)
        } else if matches!(shape, Shape::Role | Shape::Beat | Shape::Track) {
            // Same name: update that one in place (keeping what isn't proposed, like who fills a seat).
            let mut list = get_path(&v, &p.field).and_then(Value::as_array).cloned().unwrap_or_default();
            let key = name_key(&value);
            match list.iter_mut().find(|x| name_key(x) == key) {
                Some(Value::Object(o)) => {
                    for (k, x) in value.as_object().cloned().unwrap_or_default() {
                        if k != "id" {
                            o.insert(k, x);
                        }
                    }
                }
                _ => list.push(value),
            }
            Value::from(list)
        } else if p.op == "add" {
            let mut list = get_path(&v, &p.field).and_then(Value::as_array).cloned().unwrap_or_default();
            for x in value.as_array().cloned().unwrap_or_else(|| vec![value.clone()]) {
                if !list.contains(&x) {
                    list.push(x);
                }
            }
            Value::from(list)
        } else {
            value
        };
        set_path(&mut v, &p.field, next);
        let s: Scene = serde_json::from_value(v).map_err(|e| format!("That change doesn't fit the scene: {e}"))?;
        scenes::save(conn, s, cat())?;
        p.state = if edited.is_some() { "edited".into() } else { "accepted".into() };
    } else {
        p.state = "rejected".into();
    }
    conn.execute(
        "UPDATE scene_turn SET proposals = ?2 WHERE id = ?1",
        rusqlite::params![turn.id, serde_json::to_string(&props).map_err(assist::err)?],
    )
    .map_err(assist::err)?;
    view(conn, scene_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (Connection, String) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let s = scenes::new_scene(&conn, "", cat()).unwrap();
        (conn, s.id)
    }

    #[test]
    fn suggestions_are_checked_against_the_scene() {
        let (conn, id) = db();
        let s = scenes::get(&conn, &id).unwrap();
        let sit = psy::situations()[0].id.clone();
        let text = format!(
            "A storm night.\n```changes\n[{{\"field\":\"context.mood\",\"value\":\"hushed\"}},\
{{\"field\":\"tension.situations\",\"op\":\"add\",\"value\":[\"{sit}\",\"not-a-situation\"]}},\
{{\"field\":\"roles\",\"value\":{{\"name\":\"the keeper\",\"kind\":\"wizard\",\"note\":\"tends the lamp\"}}}},\
{{\"field\":\"beats\",\"value\":{{\"name\":\"The lamp fails\",\"text\":\"The light goes out.\",\"turn\":4}}}},\
{{\"field\":\"tracks\",\"value\":{{\"name\":\"Oil\",\"min\":0,\"max\":10,\"start\":6,\"drift\":-1}}}},\
{{\"field\":\"origin\",\"value\":\"x\"}}]\n```"
        );
        let (prose, props, dropped) = parse_reply(&text, &s);
        assert_eq!(prose, "A storm night.");
        assert_eq!(props.iter().map(|p| p.field.as_str()).collect::<Vec<_>>(), ["context.mood", "tension.situations", "roles", "beats", "tracks"]);
        assert_eq!(props[1].after, json!([sit]));
        assert_eq!(props[2].after["kind"], "npc");
        assert_eq!(dropped, ["origin"]);
    }

    #[test]
    fn a_role_with_the_same_name_updates_that_seat() {
        let (conn, id) = db();
        let mut s = scenes::get(&conn, &id).unwrap();
        let first = s.roles.first().map(|r| r.name.clone()).expect("a new scene has a seat");
        let before = s.roles.len();
        let text = format!("```changes\n[{{\"field\":\"roles\",\"value\":{{\"name\":\"{}\",\"kind\":\"pc\",\"note\":\"the keeper\"}}}}]\n```", first.to_uppercase());
        let (_, props, _) = parse_reply(&text, &s);
        assert_eq!(props[0].op, "update");
        append(&conn, &id, "kyma", "", &props, &[]).unwrap();
        s = resolve(&conn, &id, &props[0].id, true, None).unwrap().scene.scene;
        assert_eq!(s.roles.len(), before);
        assert_eq!(s.roles[0].note, "the keeper");
    }

    #[test]
    fn accepting_changes_the_scene_and_set_aside_does_not() {
        let (conn, id) = db();
        let s = scenes::get(&conn, &id).unwrap();
        let (_, props, _) = parse_reply(
            "```changes\n[{\"field\":\"context.place\",\"value\":\"A lighthouse\"},{\"field\":\"roles\",\"value\":{\"name\":\"the keeper\",\"note\":\"n\"}},\
{\"field\":\"tracks\",\"value\":{\"name\":\"Oil\"}},{\"field\":\"title\",\"value\":\"Storm\"}]\n```",
            &s,
        );
        append(&conn, &id, "kyma", "", &props, &[]).unwrap();
        resolve(&conn, &id, &props[0].id, true, None).unwrap();
        resolve(&conn, &id, &props[1].id, true, None).unwrap();
        resolve(&conn, &id, &props[2].id, true, None).unwrap();
        let v = resolve(&conn, &id, &props[3].id, false, None).unwrap();
        let s = v.scene.scene;
        assert_eq!(s.context.place, "A lighthouse");
        assert_eq!(s.roles.len(), 2);
        assert_eq!(s.tracks[0].id, "oil");
        assert_eq!(s.title, "");
    }

    #[test]
    fn prompt_has_the_catalog_and_the_scene() {
        let (conn, id) = db();
        let s = scenes::get(&conn, &id).unwrap();
        let p = system_prompt(&s);
        assert!(p.contains(&psy::situations()[0].id));
        assert!(p.contains("[roles]"));
    }

    #[test]
    fn a_narrow_edit_to_a_scene_text_field_leaves_the_rest() {
        let (conn, id) = db();
        let mut sc = scenes::get(&conn, &id).unwrap();
        sc.context.setting = "A low room. A stove in the corner. One door.".into();
        scenes::save(&conn, sc, cat()).unwrap();
        let sc = scenes::get(&conn, &id).unwrap();
        let (_, props, _) = parse_reply(
            "```changes\n[{\"field\":\"context.setting\",\"op\":\"edit\",\"find\":\"One door.\",\"value\":\"Two doors, one barred.\"}]\n```",
            &sc,
        );
        assert_eq!((props[0].op.as_str(), props[0].find.as_deref()), ("edit", Some("One door.")));
        append(&conn, &id, "kyma", "", &props, &[]).unwrap();
        let v = resolve(&conn, &id, &props[0].id, true, None).unwrap();
        assert_eq!(v.scene.scene.context.setting, "A low room. A stove in the corner. Two doors, one barred.");
    }
}
