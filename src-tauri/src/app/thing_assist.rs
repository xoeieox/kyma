//! Items and settings with Kyma (D-059): talk about the thing and Kyma
//! suggests its fields as pending suggestions you accept or set aside. Same
//! rules as characters and scenes (`assist.rs`, `scene_assist.rs`): the model
//! proposes, you commit; each suggestion is checked against the kind's fields.

use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use crate::textedit;
use crate::assist::{self, DraftTurn, Proposal};
use crate::llm::anthropic::ApiMessage;
use crate::things::{self, Thing, ThingView};

const TABLE: &str = "thing_turn";
const OWNER: &str = "thing_id";

#[derive(Debug, Clone, Serialize)]
pub struct ThingAssistView {
    pub thing: ThingView,
    pub turns: Vec<DraftTurn>,
}

pub fn view(conn: &Connection, id: &str) -> Result<ThingAssistView, String> {
    Ok(ThingAssistView { thing: things::view(conn, id)?, turns: assist::turns_in(conn, TABLE, OWNER, id)? })
}

pub fn append(conn: &Connection, id: &str, role: &str, content: &str, proposals: &[Proposal], next: &[String]) -> Result<String, String> {
    assist::append_in(conn, TABLE, OWNER, id, role, content, proposals, next)
}

pub fn messages(turns: &[DraftTurn]) -> Vec<ApiMessage> {
    assist::messages(turns)
}

fn noun(kind: &str) -> &'static str {
    if kind == "setting" {
        "place"
    } else {
        "item"
    }
}

/// Kyma's first line, written without a model.
pub fn opening(t: &Thing) -> String {
    let n = noun(&t.kind);
    if t.name().is_empty() {
        format!("What's the {n}? A name, a line, a feeling, or something you've written to build from. I'll suggest its parts, and nothing changes until you accept it.")
    } else {
        format!("Let's build {}. Tell me what it should feel like, or ask me for any part of it. Nothing changes until you accept it.", t.name())
    }
}

pub fn system_prompt(t: &Thing) -> String {
    let n = noun(&t.kind);
    let mut p = format!(
        "You are Kyma, the assistant built into the Kyma app, helping someone make a{} {n} for roleplay in Create. \
You are a collaborator, not a character: never narrate it as play, never use asterisk actions.\n\n\
How to work:\n\
- Answer what the author actually said first. If they give material (a poem, a premise, a fragment), tell them what you see in it before asking anything.\n\
- Take their material seriously: build on its themes and tone; never push one they haven't chosen.\n\
- Talk briefly, in plain text (no markdown). Ask at most one or two questions, only ones their material raises.\n\
- Propose fields when you have enough. You may propose several at once. Keep what the author wrote unless they ask for a change.\n\
- Concrete and usable at the table beats grand: things a player can touch, notice or use.\n\
- The author accepts or rejects each proposal; say what you proposed in a sentence, not the full text again.\n\n\
To propose, put one fenced block after your reply:\n\
```changes\n\
[{{\"field\": \"name\", \"value\": \"...\"}}, {{\"field\": \"tags\", \"op\": \"add\", \"value\": [\"...\"]}}]\n\
```\n\
For tags use \"op\": \"add\" to append.\n\
Then always end with a block of two or three short things the author might say next, grounded in their material (plain words):\n\
```next\n\
[\"...\", \"...\"]\n\
```\n\n",
        if n == "item" { "n" } else { "" }
    );
    p.push_str(textedit::PROMPT);
    p.push_str("\nFields you may propose:\n");
    for d in things::fields_of(&t.kind) {
        p.push_str(&format!("- {}: {} ({}){}\n", d.key, d.label, d.hint, if d.list { ", a list" } else { "" }));
    }
    p.push_str(&format!("\nThe {n} as it stands now:\n"));
    for d in things::fields_of(&t.kind) {
        let x = t.text(d.key);
        p.push_str(&format!("[{}] {}:\n{}\n\n", d.key, d.label, if x.trim().is_empty() { "(empty)".into() } else { x }));
    }
    p
}

/// Split a reply into prose and checked suggestions (dropped ones are named).
pub fn parse_reply(text: &str, t: &Thing) -> (String, Vec<Proposal>, Vec<String>) {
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
    for it in items {
        let key = it.get("field").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let Some(d) = things::field(&t.kind, &key) else {
            dropped.push(if key.is_empty() { "a change with no field".into() } else { key });
            continue;
        };
        if !d.list {
            let current = t.text(&key);
            match textedit::read(&it, &current, &key, key == "name") {
                Ok(Some(r)) => proposals.push(Proposal {
                    id: uuid::Uuid::new_v4().to_string(),
                    field: key,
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
        let Some(after) = it.get("value").and_then(|v| things::clean(&d, v)) else {
            dropped.push(key);
            continue;
        };
        let op = if it.get("op").and_then(Value::as_str) == Some("add") { "add" } else { "replace" };
        let before = t.fields.get(&key).cloned().unwrap_or(Value::Null);
        if op == "replace" && before == after {
            continue;
        }
        proposals.push(Proposal { id: uuid::Uuid::new_v4().to_string(), field: key, op: op.into(), find: None, before, after, state: "waiting".into(), label: None });
    }
    (prose, proposals, dropped)
}

/// Accept (with your edit) or set aside one suggestion. The version is cut when
/// you leave the thing, so Accept all makes one version, not one each.
pub fn resolve(conn: &Connection, id: &str, proposal_id: &str, accept: bool, edited: Option<Value>) -> Result<ThingAssistView, String> {
    let turns = assist::turns_in(conn, TABLE, OWNER, id)?;
    let turn = turns
        .iter()
        .find(|t| t.proposals.iter().any(|p| p.id == proposal_id))
        .ok_or("That suggestion isn't here any more.")?;
    let mut props = turn.proposals.clone();
    let p = props.iter_mut().find(|p| p.id == proposal_id).expect("found above");
    if p.state != "waiting" {
        return view(conn, id);
    }
    if accept {
        let t = things::get(conn, id)?;
        let d = things::field(&t.kind, &p.field).ok_or("Unknown field")?;
        let value = match &edited {
            Some(e) => things::clean(&d, e).ok_or("That edit doesn't fit the field.")?,
            None => p.after.clone(),
        };
        let next = if !d.list && textedit::is_text_op(&p.op) && textedit::is_partial(&p.op) {
            let text = value.as_str().ok_or("That edit doesn't fit the field.")?;
            Value::from(textedit::apply(&t.text(&p.field), &p.op, p.find.as_deref(), text, &format!("the {}", d.label.to_lowercase()))?)
        } else if p.op == "add" {
            let mut list = t.fields.get(&p.field).and_then(Value::as_array).cloned().unwrap_or_default();
            for x in value.as_array().cloned().unwrap_or_default() {
                if !list.contains(&x) {
                    list.push(x);
                }
            }
            Value::from(list)
        } else {
            value
        };
        things::set_assisted(conn, id, &p.field, next)?;
        p.state = if edited.is_some() { "edited".into() } else { "accepted".into() };
    } else {
        p.state = "rejected".into();
    }
    conn.execute(
        "UPDATE thing_turn SET proposals = ?2 WHERE id = ?1",
        rusqlite::params![turn.id, serde_json::to_string(&props).map_err(assist::err)?],
    )
    .map_err(assist::err)?;
    view(conn, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn db() -> (Connection, String) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let t = things::new_thing(&conn, "item", "").unwrap();
        (conn, t.id)
    }

    #[test]
    fn suggestions_are_checked_against_the_kind() {
        let (conn, id) = db();
        let t = things::get(&conn, &id).unwrap();
        let text = "A jar that remembers.\n```changes\n[{\"field\":\"name\",\"value\":\"Salt jar\"},{\"field\":\"tags\",\"op\":\"add\",\"value\":[\"coast\",\"\"]},\
{\"field\":\"mood\",\"value\":\"x\"},{\"field\":\"does\",\"value\":\"\"}]\n```";
        let (prose, props, dropped) = parse_reply(text, &t);
        assert_eq!(prose, "A jar that remembers.");
        assert_eq!(props.iter().map(|p| (p.field.as_str(), p.op.as_str())).collect::<Vec<_>>(), [("name", "replace"), ("tags", "add")]);
        assert_eq!(props[1].after, json!(["coast"]));
        assert_eq!(dropped, ["mood", "does"]);
        assert!(system_prompt(&t).contains("[whereabouts]"));
    }

    #[test]
    fn accepting_writes_the_field_as_assisted() {
        let (conn, id) = db();
        let t = things::get(&conn, &id).unwrap();
        let (_, props, _) = parse_reply(
            "```changes\n[{\"field\":\"name\",\"value\":\"Salt jar\"},{\"field\":\"tags\",\"op\":\"add\",\"value\":[\"coast\"]},{\"field\":\"history\",\"value\":\"h\"}]\n```",
            &t,
        );
        append(&conn, &id, "kyma", "", &props, &[]).unwrap();
        resolve(&conn, &id, &props[0].id, true, Some(json!("The salt jar"))).unwrap();
        resolve(&conn, &id, &props[1].id, true, None).unwrap();
        let v = resolve(&conn, &id, &props[2].id, false, None).unwrap();
        let t = &v.thing.thing;
        assert_eq!(t.name(), "The salt jar");
        assert_eq!(t.fields["tags"], json!(["coast"]));
        assert!(!t.fields.contains_key("history"));
        assert_eq!(t.provenance["name"], "assisted");
        assert!(v.thing.versions.is_empty());
        assert_eq!(things::snapshot(&conn, &id).unwrap().unwrap().origin, "assisted");
        assert_eq!(v.turns[0].proposals.iter().map(|p| p.state.as_str()).collect::<Vec<_>>(), ["edited", "accepted", "rejected"]);
    }

    #[test]
    fn a_narrow_edit_to_an_item_field_keeps_the_rest_and_refuses_a_lost_passage() {
        let (conn, id) = db();
        things::set_assisted(&conn, &id, "does", json!("It hums. It warms the hand.")).unwrap();
        let t = things::get(&conn, &id).unwrap();
        let (_, props, _) = parse_reply(
            "```changes\n[{\"field\":\"does\",\"op\":\"edit\",\"find\":\"It hums.\",\"value\":\"It sings.\"},{\"field\":\"does\",\"op\":\"append\",\"value\":\"It cracks in frost.\"}]\n```",
            &t,
        );
        append(&conn, &id, "kyma", "", &props, &[]).unwrap();
        // The author changes the text first: the edit's passage is gone, so it is refused.
        things::set_assisted(&conn, &id, "does", json!("It warms the hand.")).unwrap();
        let err = resolve(&conn, &id, &props[0].id, true, None).unwrap_err();
        assert!(err.contains("Couldn't find"), "{err}");
        assert_eq!(things::get(&conn, &id).unwrap().text("does"), "It warms the hand.");
        let v = resolve(&conn, &id, &props[1].id, true, None).unwrap();
        assert_eq!(v.thing.thing.text("does"), "It warms the hand.\n\nIt cracks in frost.");
    }
}
