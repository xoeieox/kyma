//! Monsters with Kyma: talk about the kind and Kyma suggests its name and
//! words as pending suggestions you accept or set aside. Same rules as items
//! (`thing_assist.rs`): the model proposes, you commit. The numbers (the stat
//! block) are drafted on the profile, so Kyma talks about them only in words.

use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use crate::textedit;
use crate::assist::{self, DraftTurn, Proposal};
use crate::kinds::{self, Kind};
use crate::llm::anthropic::ApiMessage;

const TABLE: &str = "kind_turn";
const OWNER: &str = "kind_id";

/// The fields Kyma may propose: key, label the editor shows, and a hint for the model.
const FIELDS: &[(&str, &str, &str)] = &[
    ("name", "Name", "one line"),
    ("what", "What it is", "a sentence or two: what kind of thing it is"),
    ("looks", "How it looks", "what you see, hear and smell when it's near"),
    ("behaves", "How it behaves and fights", "its instincts, habits and tricks"),
    ("found", "Where it's found", "places, times, company"),
];

#[derive(Debug, Serialize)]
pub struct KindAssistView {
    pub kind: crate::commands::kinds::KindView,
    pub turns: Vec<DraftTurn>,
}

pub fn view(conn: &Connection, id: &str) -> Result<KindAssistView, String> {
    Ok(KindAssistView { kind: crate::commands::kinds::view(conn, id)?, turns: assist::turns_in(conn, TABLE, OWNER, id)? })
}

pub fn append(conn: &Connection, id: &str, role: &str, content: &str, proposals: &[Proposal], next: &[String]) -> Result<String, String> {
    assist::append_in(conn, TABLE, OWNER, id, role, content, proposals, next)
}

pub fn messages(turns: &[DraftTurn]) -> Vec<ApiMessage> {
    assist::messages(turns)
}

/// The label a field shows in the editor, if Kyma may propose it.
pub fn label(key: &str) -> Option<&'static str> {
    FIELDS.iter().find(|f| f.0 == key).map(|f| f.1)
}

/// Kyma's first line, written without a model.
pub fn opening(k: &Kind) -> String {
    // The placeholder kind_new gives a kind before it has a name.
    if k.name.trim().is_empty() || k.name == "New monster" {
        "What's the monster? A name, a line, a feeling, or something you've written to build from. I'll suggest its parts, and nothing changes until you accept it.".into()
    } else {
        format!("Let's build {}. Tell me what it should feel like, or ask me for any part of it. Nothing changes until you accept it.", k.name.trim())
    }
}

/// `k` is the kind as play reads it (folded through its variants), so a
/// variant shows its parent's answers. `parent` is the name of the kind it varies.
pub fn system_prompt(k: &Kind, parent: Option<&str>, materials: &str) -> String {
    let mut p = String::from(
        "You are Kyma, the assistant built into the Kyma app, helping someone make a monster for roleplay in Create: a creature or foe for fights and stories. \
You are a collaborator, not the monster: never narrate it as play, never use asterisk actions.\n\n\
How to work:\n\
- Answer what the author actually said first. If they give material (a poem, a premise, a fragment), tell them what you see in it before asking anything.\n\
- Take their material seriously: build on its themes and tone; never push one they haven't chosen.\n\
- Talk briefly, in plain text (no markdown). Ask at most one or two questions, only ones their material raises.\n\
- Propose fields when you have enough. You may propose several at once. Keep what the author wrote unless they ask for a change.\n\
- Concrete and usable at the table beats grand: things a player can see, hear, avoid or fight.\n\
- The author accepts or rejects each proposal; say what you proposed in a sentence, not the full text again.\n\
- The numbers (the stat block: hit points, armour, attacks) are drafted separately on the monster's profile. Talk about how it fights in words only; never propose or quote numbers.\n\n\
To propose, put one fenced block after your reply:\n\
```changes\n\
[{\"field\": \"name\", \"value\": \"...\"}, {\"field\": \"behaves\", \"value\": \"...\"}]\n\
```\n\
Then always end with a block of two or three short things the author might say next, grounded in their material (plain words):\n\
```next\n\
[\"...\", \"...\"]\n\
```\n\n\
",
    );
    p.push_str(textedit::PROMPT);
    p.push_str("\nFields you may propose (each a single value of plain text):\n");
    for (key, label, hint) in FIELDS {
        p.push_str(&format!("- {key}: {label} ({hint})\n"));
    }
    if k.extends.is_some() {
        p.push_str(&format!("This is a variant of {}: propose only what differs.\n", parent.unwrap_or("another monster")));
    }
    p.push_str("\nThe monster as it stands now:\n");
    for (key, label, _) in FIELDS {
        let x = stored(k, key);
        p.push_str(&format!("[{key}] {label}:\n{}\n\n", if x.trim().is_empty() { "(empty)".into() } else { x }));
    }
    if !materials.trim().is_empty() {
        p.push_str(&format!("\nMaterials the author pulled in:\n{materials}"));
    }
    p
}

/// A field as the kind stores it now (not folded).
fn stored(k: &Kind, key: &str) -> String {
    match key {
        "name" => k.name.clone(),
        "what" => k.words.what.clone(),
        "looks" => k.words.looks.clone(),
        "behaves" => k.words.behaves.clone(),
        _ => k.words.found.clone(),
    }
}

fn set(k: &mut Kind, key: &str, value: String) {
    match key {
        "name" => k.name = value,
        "what" => k.words.what = value,
        "looks" => k.words.looks = value,
        "behaves" => k.words.behaves = value,
        _ => k.words.found = value,
    }
}

/// A suggested value: non-empty text after trim. A name is one line.
fn clean(key: &str, v: &Value) -> Option<String> {
    let s = v.as_str()?;
    let s = if key == "name" { s.split_whitespace().collect::<Vec<_>>().join(" ") } else { s.trim().to_string() };
    (!s.is_empty()).then_some(s)
}

/// Split a reply into prose and checked suggestions (dropped ones are named).
/// `k` is the kind as stored: suggestions are measured against it.
pub fn parse_reply(text: &str, k: &Kind) -> (String, Vec<Proposal>, Vec<String>) {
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
        if label(&key).is_none() {
            dropped.push(if key.is_empty() { "a change with no field".into() } else { key });
            continue;
        }
        match textedit::read(&it, &stored(k, &key), &key, key == "name") {
            Ok(Some(r)) => proposals.push(Proposal {
                id: uuid::Uuid::new_v4().to_string(),
                field: key,
                op: r.op,
                find: r.find,
                before: Value::from(match &r.before {
                    Value::Null => String::new(),
                    b => b.as_str().unwrap_or("").to_string(),
                }),
                after: Value::from(r.after),
                state: "waiting".into(),
                label: None,
            }),
            Ok(None) => {}
            Err(why) => dropped.push(why),
        }
    }
    (prose, proposals, dropped)
}

/// Accept (with your edit) or set aside one suggestion. Accepting writes the
/// stored kind, not the folded one.
pub fn resolve(conn: &Connection, id: &str, proposal_id: &str, accept: bool, edited: Option<Value>) -> Result<KindAssistView, String> {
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
        if label(&p.field).is_none() {
            return Err("Unknown field".into());
        }
        let value = match &edited {
            Some(e) => clean(&p.field, e).ok_or("That edit doesn't fit the field.")?,
            None if p.op == "edit" => p.after.as_str().unwrap_or("").trim().to_string(), // an empty edit deletes the passage
            None => clean(&p.field, &p.after).ok_or("That suggestion is empty.")?,
        };
        let mut k = kinds::get(conn, id)?;
        let value = if textedit::is_partial(&p.op) && p.field != "name" {
            let label = label(&p.field).unwrap_or("the field").to_lowercase();
            textedit::apply(&stored(&k, &p.field), &p.op, p.find.as_deref(), &value, &format!("the {label}"))?
        } else {
            value
        };
        set(&mut k, &p.field, value);
        kinds::save(conn, &k)?;
        p.state = if edited.is_some() { "edited".into() } else { "accepted".into() };
    } else {
        p.state = "rejected".into();
    }
    conn.execute(
        "UPDATE kind_turn SET proposals = ?2 WHERE id = ?1",
        rusqlite::params![turn.id, serde_json::to_string(&props).map_err(assist::err)?],
    )
    .map_err(assist::err)?;
    view(conn, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::Words;
    use serde_json::json;

    fn db() -> (Connection, String) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let k = kinds::save(&conn, &Kind { name: "Wolf".into(), ..Default::default() }).unwrap();
        (conn, k.id)
    }

    #[test]
    fn suggestions_are_checked_against_the_fields() {
        let (conn, id) = db();
        let k = kinds::get(&conn, &id).unwrap();
        let text = "A pack hunter.\n```changes\n[{\"field\":\"name\",\"value\":\"Grey wolf\"},{\"field\":\"behaves\",\"value\":\"Circles the prey.\"},\
{\"field\":\"hp\",\"value\":\"11\"},{\"field\":\"looks\",\"value\":\"  \"},{\"field\":\"found\",\"value\":3}]\n```";
        let (prose, props, dropped) = parse_reply(text, &k);
        assert_eq!(prose, "A pack hunter.");
        assert_eq!(props.iter().map(|p| (p.field.as_str(), p.op.as_str())).collect::<Vec<_>>(), [("name", "replace"), ("behaves", "replace")]);
        assert_eq!(props[1].after, json!("Circles the prey."));
        assert_eq!(props[1].before, json!(""));
        assert_eq!(dropped, ["hp", "looks", "found"]);
        assert!(system_prompt(&k, None, "").contains("[what] What it is:"));
    }

    #[test]
    fn accepting_writes_the_stored_kind_and_rejecting_does_not() {
        let (conn, id) = db();
        let k = kinds::get(&conn, &id).unwrap();
        let (_, props, _) = parse_reply(
            "```changes\n[{\"field\":\"name\",\"value\":\"Grey  wolf\"},{\"field\":\"what\",\"value\":\"A grey wolf.\"},{\"field\":\"behaves\",\"value\":\"Circles the prey.\"}]\n```",
            &k,
        );
        assert_eq!(props[0].after, json!("Grey wolf"), "a name is one line");
        append(&conn, &id, "kyma", "", &props, &[]).unwrap();
        assert!(resolve(&conn, &id, &props[1].id, true, Some(json!("   "))).is_err(), "an empty edit is refused");
        resolve(&conn, &id, &props[0].id, true, None).unwrap();
        resolve(&conn, &id, &props[1].id, true, Some(json!("A grey wolf of the high passes."))).unwrap();
        let v = resolve(&conn, &id, &props[2].id, false, None).unwrap();
        let k = &v.kind.kind;
        assert_eq!(k.name, "Grey wolf");
        assert_eq!(k.words.what, "A grey wolf of the high passes.");
        assert_eq!(k.words.behaves, "", "a set-aside suggestion writes nothing");
        assert_eq!(v.turns[0].proposals.iter().map(|p| p.state.as_str()).collect::<Vec<_>>(), ["accepted", "edited", "rejected"]);
    }

    #[test]
    fn a_variant_prompt_carries_its_parents_answers_and_the_variant_line() {
        let (conn, _) = db();
        let w = kinds::save(
            &conn,
            &Kind {
                name: "Wolf".into(),
                words: Words { what: "A grey wolf.".into(), behaves: "Circles the prey.".into(), ..Default::default() },
                ..Default::default()
            },
        )
        .unwrap();
        let dire = kinds::variant(&conn, &w.id, "Dire wolf").unwrap();
        let r = kinds::resolved(&conn, &dire.id).unwrap();
        let p = system_prompt(&r, Some("Wolf"), "- Old Ben (inspire)\n");
        assert!(p.contains("[what] What it is:\nA grey wolf.\n"), "the parent's answer shows through");
        assert!(p.contains("This is a variant of Wolf: propose only what differs.\n"));
        assert!(p.ends_with("\nMaterials the author pulled in:\n- Old Ben (inspire)\n"));
        assert!(!system_prompt(&kinds::resolved(&conn, &w.id).unwrap(), None, "").contains("variant of"));
    }

    #[test]
    fn a_narrow_edit_changes_one_sentence_of_a_monster_field() {
        let (conn, id) = db();
        let mut k = kinds::get(&conn, &id).unwrap();
        k.words.behaves = "Circles the prey. Never fights alone. Flees from fire.".into();
        kinds::save(&conn, &k).unwrap();
        let k = kinds::get(&conn, &id).unwrap();
        let (_, props, _) = parse_reply(
            "```changes\n[{\"field\":\"behaves\",\"op\":\"edit\",\"find\":\"Flees from fire.\",\"value\":\"Is drawn to fire.\"},{\"field\":\"behaves\",\"op\":\"edit\",\"find\":\"Bites often.\",\"value\":\"x\"}]\n```",
            &k,
        );
        assert_eq!(props.len(), 1, "the passage that isn't there is dropped");
        append(&conn, &id, "kyma", "", &props, &[]).unwrap();
        let v = resolve(&conn, &id, &props[0].id, true, None).unwrap();
        assert_eq!(v.kind.kind.words.behaves, "Circles the prey. Never fights alone. Is drawn to fire.");
    }
}
