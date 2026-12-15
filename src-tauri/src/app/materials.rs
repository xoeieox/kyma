//! Materials for anything made in Create (D-060, D-191): what the author pulls
//! in for Kyma to draw on. Inspire lends mood, style and themes only; Link is
//! that exact thing, kept consistent; Re-root (worlds only) makes a new local
//! version of it inside the world, with the original untouched. A character's
//! materials stay in `character_kyma.uses`; an item's, setting's, scene's,
//! monster's or world's are here, in `create_uses`. Any of them can be pulled
//! into any other.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;

use crate::{kinds, library, scenes, things, world};

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Something in the library that can be pulled in.
#[derive(Debug, Clone, Serialize)]
pub struct Material {
    pub id: String,
    /// `character`, `item`, `setting`, `scene`, `monster` or `world`.
    pub kind: String,
    pub name: String,
}

pub const OWNERS: &[&str] = &["item", "setting", "scene", "monster", "world"];

pub fn get(conn: &Connection, owner: &str, id: &str) -> Result<Vec<Value>, String> {
    let raw: Option<String> = conn
        .query_row("SELECT uses FROM create_uses WHERE owner = ?1 AND owner_id = ?2", params![owner, id], |r| r.get(0))
        .optional()
        .map_err(err)?;
    Ok(raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
}

pub fn set(conn: &Connection, owner: &str, id: &str, uses: &[Value]) -> Result<Vec<Value>, String> {
    if !OWNERS.contains(&owner) {
        return Err(format!("Materials aren't kept for {owner}."));
    }
    let kept: Vec<Value> = uses
        .iter()
        .filter(|u| u.get("materialId").and_then(Value::as_str).is_some_and(|m| m != id))
        .cloned()
        .collect();
    conn.execute(
        "INSERT INTO create_uses (owner, owner_id, uses) VALUES (?1, ?2, ?3)
         ON CONFLICT(owner, owner_id) DO UPDATE SET uses = excluded.uses",
        params![owner, id, serde_json::to_string(&kept).map_err(err)?],
    )
    .map_err(err)?;
    Ok(kept)
}

/// Everything that can be pulled in, characters first.
pub fn options(conn: &Connection) -> Result<Vec<Material>, String> {
    let mut out: Vec<Material> = library::list_cards(conn)?
        .into_iter()
        .map(|c| Material { id: c.id, kind: "character".into(), name: c.name })
        .collect();
    out.extend(
        things::list(conn, None)?
            .into_iter()
            .filter(|t| !t.name.trim().is_empty())
            .map(|t| Material { id: t.id, kind: t.kind, name: t.name }),
    );
    out.extend(
        scenes::list(conn)?
            .into_iter()
            .filter(|s| !s.title.trim().is_empty())
            .map(|s| Material { id: s.id, kind: "scene".into(), name: s.title }),
    );
    out.extend(
        kinds::list(conn, false)?
            .into_iter()
            .filter(|k| !k.name.trim().is_empty())
            .map(|k| Material { id: k.id, kind: "monster".into(), name: k.name }),
    );
    out.extend(
        world::list(conn)?
            .into_iter()
            .filter(|w| !w.name.trim().is_empty())
            .map(|w| Material { id: w.id, kind: "world".into(), name: w.name }),
    );
    Ok(out)
}

fn cut(t: &str, n: usize) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect()
}

/// One material in words Kyma can use; None when it's gone.
pub fn describe(conn: &Connection, kind: &str, id: &str) -> Option<(String, String)> {
    match kind {
        "item" | "setting" => {
            let t = things::get(conn, id).ok()?;
            Some((t.name().to_string(), cut(&things::entry_text(&t), 700)))
        }
        "scene" => {
            let s = scenes::get(conn, id).ok()?;
            let mut about = vec![s.logline.clone(), s.context.place.clone(), s.context.mood.clone(), s.context.setting.clone()];
            about.retain(|x| !x.trim().is_empty());
            Some((s.title, cut(&about.join(". "), 700)))
        }
        "monster" => {
            let k = kinds::resolved(conn, id).ok()?;
            let w = &k.words;
            let about = [&w.what, &w.looks, &w.behaves, &w.found].iter().filter(|x| !x.trim().is_empty()).map(|x| x.as_str()).collect::<Vec<_>>().join(" ");
            Some((k.name, cut(&about, 700)))
        }
        "world" => {
            let w = world::get(conn, id).ok()?;
            let mut about = format!("At its center: {}", w.center.trim());
            for e in w.entries.iter().filter(|e| !e.pending).take(8) {
                about.push_str(&format!(". {}", if e.title.is_empty() { &e.text } else { &e.title }));
            }
            Some((w.name, cut(&about, 700)))
        }
        _ => {
            let (spec, json): (String, String) =
                conn.query_row("SELECT spec, card_json FROM character WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?))).ok()?;
            let c = library::view_of(id.to_string(), spec, &json).ok()?;
            let mut about = cut(&c.description, 700);
            if !c.personality.trim().is_empty() {
                about.push_str(&format!("\n  Personality: {}", cut(&c.personality, 300)));
            }
            Some((c.name, about))
        }
    }
}

/// The materials as prompt lines; a use with no `kind` is a character (the
/// workbench's older uses).
pub fn text_of(conn: &Connection, uses: &[Value]) -> String {
    let mut out = String::new();
    for u in uses {
        let id = u.get("materialId").and_then(Value::as_str).unwrap_or("");
        let kind = u.get("kind").and_then(Value::as_str).unwrap_or("character");
        let verb = u.get("verb").and_then(Value::as_str).unwrap_or("inspire");
        let Some((name, about)) = describe(conn, kind, id) else { continue };
        let (its, it) = if kind == "character" { ("their", "them") } else { ("its", "it") };
        let how = if verb == "inspire" {
            format!("inspire: borrow mood, style and themes only. Do not copy {its} name, facts, lines or history.")
        } else if verb == "re-root" {
            format!("re-rooted: a new version of {it} lives in this world, adapted to its center; the original stays as it is.")
        } else {
            format!("linked: this exact {kind} exists alongside what's being made. Stay consistent with {it} and never change or contradict {it}.")
        };
        // A character reads as before (the workbench's materials); anything else says what it is.
        let what = match kind {
            "character" => String::new(),
            "item" => ", an item".into(),
            k => format!(", a {k}"),
        };
        out.push_str(&format!("- {name}{what} ({how})\n  {about}\n"));
    }
    out
}

pub fn text(conn: &Connection, owner: &str, id: &str) -> String {
    get(conn, owner, id).map(|u| text_of(conn, &u)).unwrap_or_default()
}

/// What a re-rooted material becomes in a world: a person, an item, a place…
fn entry_kind(material: &str) -> Option<&'static str> {
    Some(match material {
        "character" => "person",
        "item" => "item",
        "setting" => "place",
        "scene" => "tension",
        "monster" => "creature",
        _ => return None,
    })
}

/// Re-root a library material into a world (D-060, D-205): a new local entry,
/// waiting for the author on the middle layer, that names its source. The
/// original is never touched.
pub fn reroot(conn: &Connection, world_id: &str, kind: &str, id: &str) -> Result<world::World, String> {
    let ek = entry_kind(kind).ok_or("A world can't be re-rooted into another world yet. Link it, or let it inspire.")?;
    let (name, about) = describe(conn, kind, id).ok_or("That isn't in your library any more.")?;
    // An item or setting brings its words, without its labels or GM-only fields.
    let about = match kind {
        "item" | "setting" => {
            let t = things::get(conn, id)?;
            things::fields_of(&t.kind)
                .iter()
                .filter(|d| !d.gm_only && !d.list && d.key != "name")
                .map(|d| t.text(d.key).trim().to_string())
                .filter(|x| !x.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        }
        _ => about,
    };
    let w = world::get(conn, world_id)?;
    if w.entries.iter().any(|e| e.source.as_ref().is_some_and(|s| s.id == id)) {
        return Ok(w);
    }
    // A character brings its lorebook with it (W3): each entry waits beside them, off the axis for Kyma to place.
    if kind == "character" {
        if let Some(book) = card_book(conn, id) {
            world::import_lorebook(conn, world_id, &book, id).map_err(|e| e.replace("That file has", "Their lorebook has"))?;
        }
    }
    world::add_entry(
        conn,
        world_id,
        world::Entry {
            kind: ek.into(),
            title: name.clone(),
            text: about,
            layer: Some("here".into()),
            origin: "reroot".into(),
            source: Some(world::Source { kind: kind.into(), id: id.into(), name }),
            pending: true,
            ..world::Entry::default()
        },
    )
}

/// Drop a library material onto a slot (D-276): a re-root, placed where the
/// author put it and accepted, since they chose the place.
pub fn fill_slot(conn: &Connection, world_id: &str, slot_id: &str, kind: &str, id: &str) -> Result<world::World, String> {
    let w = reroot(conn, world_id, kind, id)?;
    let e = w.entries.iter().find(|e| e.source.as_ref().is_some_and(|s| s.id == id && s.kind == kind)).ok_or("That couldn't be placed.")?;
    world::place_in_slot(conn, world_id, &e.id.clone(), slot_id)
}

/// A character card's own lorebook (`character_book`), if it has entries.
fn card_book(conn: &Connection, id: &str) -> Option<Value> {
    let json: String = conn.query_row("SELECT card_json FROM character WHERE id = ?1", params![id], |r| r.get(0)).ok()?;
    let card: Value = serde_json::from_str(&json).ok()?;
    let (_, body) = library::card_body(&card).ok()?;
    let mut book = body.get("character_book").filter(|b| b.get("entries").and_then(Value::as_array).is_some_and(|a| !a.is_empty()))?.clone();
    if book.get("name").and_then(Value::as_str).is_none_or(|n| n.trim().is_empty()) {
        let name = body.get("name").and_then(Value::as_str).unwrap_or("Their");
        book["name"] = Value::from(format!("{name}'s lorebook"));
    }
    Some(book)
}

/// The prompt section, or nothing when there are no materials.
pub fn section(materials: &str) -> String {
    if materials.trim().is_empty() {
        String::new()
    } else {
        format!("\nMaterials the author pulled in:\n{materials}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn uses_are_kept_per_owner_and_read_in_words() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let jar = things::new_thing(&conn, "item", "Salt jar").unwrap();
        let hall = things::new_thing(&conn, "setting", "Drowned hall").unwrap();
        assert!(get(&conn, "setting", &hall.id).unwrap().is_empty());
        let kept = set(
            &conn,
            "setting",
            &hall.id,
            &[
                json!({"materialId": jar.id, "kind": "item", "verb": "link", "name": "Salt jar"}),
                json!({"materialId": hall.id, "kind": "setting", "verb": "inspire", "name": "itself"}),
                json!({"materialId": "gone", "kind": "scene", "verb": "inspire", "name": "Gone"}),
            ],
        )
        .unwrap();
        assert_eq!(kept.len(), 2, "never itself");
        let t = text(&conn, "setting", &hall.id);
        assert!(t.contains("- Salt jar, an item (linked") && !t.contains("Gone"), "{t}");
        assert!(options(&conn).unwrap().iter().any(|m| m.id == jar.id && m.kind == "item"));
        assert!(set(&conn, "character", "x", &[]).is_err());
    }

    #[test]
    fn rerooting_into_a_world_proposes_a_new_entry_and_leaves_the_original() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let rod = things::new_thing(&conn, "item", "Sapphire Rod").unwrap();
        things::set_assisted(&conn, &rod.id, "description", json!("A splinter of blue fire.")).unwrap();
        let w = world::new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        let w = reroot(&conn, &w.id, "item", &rod.id).unwrap();
        let e = &w.entries[0];
        assert!(e.pending && e.origin == "reroot" && e.kind == "item" && e.layer.as_deref() == Some("here"));
        assert_eq!(e.source.as_ref().unwrap().id, rod.id);
        assert_eq!(e.text, "A splinter of blue fire.");
        assert_eq!(reroot(&conn, &w.id, "item", &rod.id).unwrap().entries.len(), 1, "once is enough");
        assert_eq!(things::get(&conn, &rod.id).unwrap().text("description"), "A splinter of blue fire.", "the original is untouched");
        assert!(reroot(&conn, &w.id, "world", &w.id).is_err());
        assert!(options(&conn).unwrap().iter().any(|m| m.kind == "world" && m.name == "Saltmarsh"));
        assert!(set(&conn, "world", &w.id, &[json!({"materialId": rod.id, "kind": "item", "verb": "re-root", "name": "Sapphire Rod"})]).is_ok());
        assert!(text(&conn, "world", &w.id).contains("re-rooted"));
    }

    #[test]
    fn dropping_a_thing_on_a_slot_places_it_there_accepted() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let rod = things::new_thing(&conn, "item", "Sapphire Rod").unwrap();
        things::set_assisted(&conn, &rod.id, "description", json!("A splinter of blue fire.")).unwrap();
        let w = world::new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        let w = fill_slot(&conn, &w.id, "frame:buried", "item", &rod.id).unwrap();
        let e = &w.entries[0];
        assert!(!e.pending && e.slot.as_deref() == Some("frame:buried") && e.layer.as_deref() == Some("below"), "the author chose the place, so it is accepted");
        assert_eq!(e.source.as_ref().unwrap().id, rod.id);
        // The same thing dropped on another slot moves rather than doubling; one entry stays.
        let w = fill_slot(&conn, &w.id, "frame:start", "item", &rod.id).unwrap();
        assert_eq!((w.entries.len(), w.entries[0].slot.as_deref(), w.entries[0].layer.as_deref()), (1, Some("frame:start"), Some("here")));
        assert!(fill_slot(&conn, &w.id, "no-such", "item", &rod.id).is_err());
    }

    #[test]
    fn a_rerooted_character_brings_its_lorebook() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let card = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Maud", "description": "A ferrywoman.",
            "character_book": {"entries": [{"id": 0, "keys": ["ferry"], "content": "Crosses only at low tide."}]}}})
        .to_string();
        let parsed = library::parse_card(card.clone(), "json", "maud.json".into(), card.into_bytes(), None).unwrap();
        let maud = library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
        let w = world::new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
        let w = reroot(&conn, &w.id, "character", &maud).unwrap();
        assert_eq!(w.entries.len(), 2);
        let lore = w.entries.iter().find(|e| e.title == "ferry").unwrap();
        assert_eq!(lore.source.as_ref().unwrap().name, "Maud's lorebook");
        assert!(w.entries.iter().any(|e| e.kind == "person" && e.title == "Maud"));
        assert_eq!(reroot(&conn, &w.id, "character", &maud).unwrap().entries.len(), 2);
    }

}
