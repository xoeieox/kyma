//! Grow from a lorebook (B2; LORE-AND-WORLDS r2 §2-§3, r3 §2; D-258, D-263,
//! D-264). A book names things that could be assets: people, places, items,
//! creatures. "This could be…" lists them, each with the entries it came from,
//! and offers Link (it's one you already have), Grow (open Create with the
//! entries as its words) or Leave as lore. Nothing is automatic, and a name
//! that matches your library says so first (link before you make).
//!
//! - Kyma's quick read (CPU) takes a candidate from each entry whose kind says
//!   it is a person, place, item or creature, and gathers every entry that
//!   names it. Ask Kyma (one Utility call) proposes more; they wait as rows.
//! - What you choose is kept in `book_could_be`, by the book and the name.
//!   A grown character is linked to its entries once its draft is saved.
//! - A card that arrives after a character grown from a book, with the same
//!   name, takes it as a version (D-263): the card becomes the line's first
//!   version and the grown one follows it. `grow_follow` keeps it for Undo,
//!   which keeps both apart instead.
//! - Grow a world from this (D-264): a new world with the thing pulled in as
//!   Link material, opened in Create › World for Kyma to read.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::lore::{self, About, Own};

pub const SCHEMA_GROW: &str = "
CREATE TABLE IF NOT EXISTS book_could_be (
    owner_kind TEXT NOT NULL,
    owner_id   TEXT NOT NULL,
    name_key   TEXT NOT NULL,
    name       TEXT NOT NULL,
    kind       TEXT NOT NULL,
    uids       TEXT NOT NULL DEFAULT '[]',
    state      TEXT NOT NULL DEFAULT 'offered',
    by         TEXT NOT NULL DEFAULT 'cpu',
    asset_kind TEXT,
    asset_id   TEXT,
    draft_id   TEXT,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (owner_kind, owner_id, name_key)
);
CREATE TABLE IF NOT EXISTS grow_follow (
    card_id    TEXT PRIMARY KEY,
    grown_root TEXT NOT NULL,
    name       TEXT NOT NULL,
    created_at TEXT NOT NULL,
    undone_at  TEXT
);
";

/// What a book's names can grow into.
pub const GROW_KINDS: [&str; 4] = ["character", "setting", "item", "monster"];

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn key(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// One thing a book could be about.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CouldBe {
    pub name: String,
    /// character, setting, item or monster.
    pub kind: String,
    /// The entries it came from.
    pub uids: Vec<String>,
    pub titles: Vec<String>,
    /// offered, linked, grown or left.
    pub state: String,
    /// cpu (Kyma's quick read) or kyma (Ask Kyma).
    pub by: String,
    /// A library asset with this name: Link is the default.
    pub looks_like: Option<About>,
    /// What it was linked to or grew into.
    pub asset: Option<About>,
    /// A grown character still in Create.
    pub draft_id: Option<String>,
}

/// A book's entries as the list reads them: uid, title, keys, text, and the
/// asset kind its own kind says (None when it doesn't say).
struct Line {
    uid: String,
    title: String,
    keys: Vec<String>,
    text: String,
    kind: Option<&'static str>,
}

fn kind_of_world(k: &str) -> Option<&'static str> {
    match k {
        "person" => Some("character"),
        "place" => Some("setting"),
        "item" => Some("item"),
        "creature" => Some("monster"),
        _ => None,
    }
}

fn kind_of_lore(k: &str) -> Option<&'static str> {
    match k {
        "npc" => Some("character"),
        "place" => Some("setting"),
        _ => None,
    }
}

/// A world's every entry, waiting ones too (a book lands waiting); a
/// character's book as it reads.
fn lines(conn: &Connection, own: Own) -> Result<Vec<Line>, String> {
    match own {
        Own::World(id) => Ok(crate::world::get(conn, id)?
            .entries
            .into_iter()
            .map(|e| {
                let kind = kind_of_world(&e.kind).or_else(|| {
                    let probe = lore::Entry { title: e.title.clone(), text: e.text.clone(), ..Default::default() };
                    kind_of_lore(lore::sort_cpu(&probe).0)
                });
                Line { uid: e.id, title: e.title, keys: e.keys, text: e.text, kind }
            })
            .collect()),
        Own::Character(_) => Ok(lore::book(conn, own)?
            .into_iter()
            .map(|e| Line { kind: kind_of_lore(&e.kind), uid: e.uid, title: e.title, keys: e.keys, text: e.text })
            .collect()),
    }
}

/// Whole-word, case-blind.
fn names(hay: &str, name: &str) -> bool {
    let (h, n) = (hay.to_lowercase(), name.to_lowercase());
    if n.chars().count() < 3 {
        return false;
    }
    h.match_indices(&n).any(|(i, _)| {
        let before = h[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after = h[i + n.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        before && after
    })
}

/// Every entry that is about `name`: titled so, keyed so, or naming it.
fn entries_naming<'a>(all: &'a [Line], name: &str) -> Vec<&'a Line> {
    all.iter()
        .filter(|l| key(&l.title) == key(name) || l.keys.iter().any(|k| key(k) == key(name)) || names(&l.text, name))
        .collect()
}

/// Kyma's quick read: a candidate per entry whose kind says it could be an
/// asset, named by its title, with every entry that names it.
fn quick_read(all: &[Line]) -> Vec<(String, String, Vec<String>)> {
    let mut out: Vec<(String, String, Vec<String>)> = Vec::new();
    for l in all {
        let (Some(kind), name) = (l.kind, l.title.trim()) else { continue };
        if name.is_empty() || out.iter().any(|(n, _, _)| key(n) == key(name)) {
            continue;
        }
        let uids = entries_naming(all, name).iter().map(|x| x.uid.clone()).collect();
        out.push((name.to_string(), kind.to_string(), uids));
    }
    out
}

/// The library asset a name most likely is: same kind, and the same name,
/// one of the entries' keys, or (for a one-word name) a character's first name.
fn looks_like(targets: &[About], kind: &str, name: &str, keys: &[String]) -> Option<About> {
    let same = |t: &&About| t.kind == kind;
    targets
        .iter()
        .filter(same)
        .find(|t| key(&t.name) == key(name))
        .or_else(|| targets.iter().filter(same).find(|t| keys.iter().any(|k| key(k) == key(&t.name))))
        .or_else(|| {
            (kind == "character" && !name.trim().contains(' ') && name.trim().chars().count() >= 3)
                .then(|| targets.iter().filter(same).find(|t| t.name.split_whitespace().next().is_some_and(|f| key(f) == key(name))))
                .flatten()
        })
        .cloned()
}

struct Row {
    name: String,
    kind: String,
    uids: Vec<String>,
    state: String,
    by: String,
    asset_kind: Option<String>,
    asset_id: Option<String>,
    draft_id: Option<String>,
}

fn rows(conn: &Connection, own: Own) -> Result<Vec<Row>, String> {
    let mut st = conn
        .prepare("SELECT name, kind, uids, state, by, asset_kind, asset_id, draft_id FROM book_could_be WHERE owner_kind = ?1 AND owner_id = ?2 ORDER BY rowid")
        .map_err(err)?;
    let out = st
        .query_map(params![own.kind(), own.id()], |r| {
            Ok(Row {
                name: r.get(0)?,
                kind: r.get(1)?,
                uids: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
                state: r.get(3)?,
                by: r.get(4)?,
                asset_kind: r.get(5)?,
                asset_id: r.get(6)?,
                draft_id: r.get(7)?,
            })
        })
        .map_err(err)?
        .filter_map(Result::ok)
        .collect();
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn put(conn: &Connection, own: Own, name: &str, kind: &str, uids: &[String], state: &str, by: &str, asset: Option<(&str, &str)>, draft: Option<&str>) -> Result<(), String> {
    conn.execute(
        "INSERT INTO book_could_be (owner_kind, owner_id, name_key, name, kind, uids, state, by, asset_kind, asset_id, draft_id, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(owner_kind, owner_id, name_key) DO UPDATE SET name = excluded.name, kind = excluded.kind, uids = excluded.uids,
           state = excluded.state, by = excluded.by, asset_kind = excluded.asset_kind, asset_id = excluded.asset_id,
           draft_id = excluded.draft_id, updated_at = excluded.updated_at",
        params![
            own.kind(),
            own.id(),
            key(name),
            name.trim(),
            kind,
            serde_json::to_string(uids).map_err(err)?,
            state,
            by,
            asset.map(|a| a.0),
            asset.map(|a| a.1),
            draft,
            now()
        ],
    )
    .map_err(err)?;
    Ok(())
}

/// A grown character whose draft has been saved since: link its entries to it.
fn settle(conn: &Connection, own: Own) -> Result<(), String> {
    for r in rows(conn, own)?.into_iter().filter(|r| r.state == "grown" && r.asset_id.is_none()) {
        let Some(d) = &r.draft_id else { continue };
        let saved: Option<String> = conn
            .query_row("SELECT saved_as FROM draft WHERE id = ?1 AND status = 'saved'", params![d], |x| x.get(0))
            .optional()
            .map_err(err)?
            .flatten();
        let Some(id) = saved else { continue };
        for uid in &r.uids {
            lore::link_about(conn, own, uid, "character", &id)?;
        }
        put(conn, own, &r.name, &r.kind, &r.uids, "grown", &r.by, Some(("character", &id)), Some(d))?;
    }
    Ok(())
}

/// This could be…: Kyma's quick read and its asked-for proposals, each with
/// what you chose for it.
pub fn could_be(conn: &Connection, own: Own) -> Result<Vec<CouldBe>, String> {
    settle(conn, own)?;
    let all = lines(conn, own)?;
    let stored = rows(conn, own)?;
    let targets = lore::link_targets(conn);
    let mut out: Vec<CouldBe> = Vec::new();
    let mut add = |name: &str, kind: &str, uids: Vec<String>, by: &str| {
        let row = stored.iter().find(|r| key(&r.name) == key(name));
        let uids: Vec<String> = match row {
            Some(r) if r.state != "offered" => r.uids.clone(),
            _ => uids,
        };
        let titles = uids.iter().filter_map(|u| all.iter().find(|l| &l.uid == u)).map(|l| l.title.clone()).collect();
        let keys: Vec<String> = uids.iter().filter_map(|u| all.iter().find(|l| &l.uid == u)).flat_map(|l| l.keys.clone()).collect();
        let asset = row.and_then(|r| {
            let (k, id) = (r.asset_kind.as_deref()?, r.asset_id.as_deref()?);
            Some(About { kind: k.into(), id: id.into(), name: lore::asset_name(conn, k, id)? })
        });
        out.push(CouldBe {
            name: name.to_string(),
            kind: row.map(|r| r.kind.clone()).unwrap_or_else(|| kind.to_string()),
            looks_like: looks_like(&targets, row.map(|r| r.kind.as_str()).unwrap_or(kind), name, &keys),
            uids,
            titles,
            state: row.map(|r| r.state.clone()).unwrap_or_else(|| "offered".into()),
            by: row.map(|r| r.by.clone()).unwrap_or_else(|| by.to_string()),
            asset,
            draft_id: row.and_then(|r| r.draft_id.clone()),
        });
    };
    let quick = quick_read(&all);
    for (name, kind, uids) in &quick {
        add(name, kind, uids.clone(), "cpu");
    }
    for r in stored.iter().filter(|r| !quick.iter().any(|(n, _, _)| key(n) == key(&r.name))) {
        add(&r.name, &r.kind, r.uids.clone(), &r.by);
    }
    let rank = |k: &str| GROW_KINDS.iter().position(|x| *x == k).unwrap_or(9);
    out.sort_by(|a, b| rank(&a.kind).cmp(&rank(&b.kind)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(out)
}

fn find(conn: &Connection, own: Own, name: &str) -> Result<CouldBe, String> {
    could_be(conn, own)?
        .into_iter()
        .find(|c| key(&c.name) == key(name))
        .ok_or_else(|| format!("This book doesn't name \"{name}\" any more."))
}

/// Link: "this is the one I already have". Every entry it came from is about it.
pub fn link(conn: &Connection, own: Own, name: &str, kind: &str, id: &str) -> Result<Vec<CouldBe>, String> {
    let c = find(conn, own, name)?;
    for uid in &c.uids {
        lore::link_about(conn, own, uid, kind, id)?;
    }
    put(conn, own, &c.name, &c.kind, &c.uids, "linked", &c.by, Some((kind, id)), None)?;
    could_be(conn, own)
}

/// Leave as lore (it stays text in the book), or bring it back to offered.
pub fn leave(conn: &Connection, own: Own, name: &str, left: bool) -> Result<Vec<CouldBe>, String> {
    let c = find(conn, own, name)?;
    put(conn, own, &c.name, &c.kind, &c.uids, if left { "left" } else { "offered" }, &c.by, None, None)?;
    could_be(conn, own)
}

/// Where Grow opened Create: the kind of screen and the id to open.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Grown {
    /// character (a draft id), item, setting or monster.
    pub kind: String,
    pub id: String,
}

/// Grow: make it in Create, its entries as its words and the world it came
/// from as Link material. An item, setting or monster is in the library at
/// once and its entries are about it; a character is a draft until you save
/// it, and its entries are linked then.
pub fn grow(conn: &Connection, own: Own, name: &str) -> Result<Grown, String> {
    let c = find(conn, own, name)?;
    if c.state == "grown" {
        return Err(format!("{} was grown already.", c.name));
    }
    let all = lines(conn, own)?;
    let words: Vec<String> = c
        .uids
        .iter()
        .filter_map(|u| all.iter().find(|l| &l.uid == u))
        .map(|l| l.text.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let words = words.join("\n\n");
    let material: Vec<Value> = match own {
        Own::World(id) => {
            let name = crate::world::get(conn, id).map(|w| w.name).unwrap_or_default();
            vec![json!({"materialId": id, "verb": "link", "name": name, "kind": "world"})]
        }
        Own::Character(id) => {
            let name = lore::asset_name(conn, "character", id).unwrap_or_default();
            vec![json!({"materialId": id, "verb": "inspire", "name": name, "kind": "character"})]
        }
    };
    let grown = match c.kind.as_str() {
        "character" => {
            let d = crate::create::new_draft(conn, "")?;
            let mut f = d.fields.clone();
            let mut prov = d.provenance.clone();
            f.name = c.name.clone();
            f.description = words;
            f.uses = material;
            prov.insert("name".into(), "imported".into());
            prov.insert("description".into(), "imported".into());
            crate::create::update_draft(conn, &d.id, &f, &prov)?;
            put(conn, own, &c.name, &c.kind, &c.uids, "grown", &c.by, None, Some(&d.id))?;
            return Ok(Grown { kind: "character".into(), id: d.id });
        }
        "item" | "setting" => {
            let mut t = crate::things::new_thing(conn, &c.kind, &c.name)?;
            if !words.is_empty() {
                let field = if c.kind == "setting" { "sight" } else { "description" };
                t.fields.insert(field.into(), Value::from(words));
                t.provenance.insert(field.into(), "desk".into());
                t = crate::things::save(conn, t)?;
            }
            crate::materials::set(conn, &c.kind, &t.id, &material)?;
            Grown { kind: c.kind.clone(), id: t.id }
        }
        "monster" => {
            let k = crate::kinds::save(
                conn,
                &crate::kinds::Kind { name: c.name.clone(), saved: true, words: crate::kinds::Words { what: words, ..Default::default() }, ..Default::default() },
            )?;
            crate::materials::set(conn, "monster", &k.id, &material)?;
            Grown { kind: "monster".into(), id: k.id }
        }
        other => return Err(format!("A {other} can't be grown yet.")),
    };
    for uid in &c.uids {
        lore::link_about(conn, own, uid, &grown.kind, &grown.id)?;
    }
    put(conn, own, &c.name, &c.kind, &c.uids, "grown", &c.by, Some((&grown.kind, &grown.id)), None)?;
    Ok(grown)
}

// ── Ask Kyma: one Utility call for what the quick read missed ──

pub const ASK_SYSTEM: &str = "You read a lorebook for a role-play app and list the things in it that could become assets of their own: \
characters (named people or beings with a mind), settings (named places), items (named objects) and monsters (kinds of creature). \
Name each as the book names it, and give the uids of every entry about it or naming it. Leave out factions, events, themes and \
anything unnamed. Reply with JSON only, no prose, in this shape:\n\
{\"could_be\": [{\"name\": \"...\", \"kind\": \"character\", \"uids\": [\"...\"]}]}";

/// The user message: the book's name and its entries, each cut short.
pub fn ask_prompt(conn: &Connection, own: Own, book_name: &str) -> Result<String, String> {
    let mut s = format!("Lorebook: {book_name}\n");
    for l in lines(conn, own)?.iter().take(crate::lore_assist::MAX_ENTRIES) {
        let text: String = l.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(crate::lore_assist::ENTRY_CHARS).collect();
        s.push_str(&format!("\nuid: {}\ntitle: {}\nkeys: {}\ntext: {}\n", l.uid, l.title, l.keys.join(", "), text));
    }
    Ok(s)
}

#[derive(Deserialize)]
struct AskReply {
    could_be: Vec<AskItem>,
}

#[derive(Deserialize)]
struct AskItem {
    name: String,
    kind: String,
    #[serde(default)]
    uids: Vec<Value>,
}

/// Read Kyma's list into waiting rows. Unknown kinds and uids are dropped;
/// a name you already chose for keeps your choice.
pub fn take_ask(conn: &Connection, own: Own, text: &str) -> Result<Vec<CouldBe>, String> {
    let start = text.find('{').ok_or("Kyma's list came back without any JSON.")?;
    let end = text.rfind('}').ok_or("Kyma's list came back cut off.")?;
    let r: AskReply = serde_json::from_str(&text[start..=end]).map_err(|e| format!("Kyma's list didn't read as JSON: {e}"))?;
    let all = lines(conn, own)?;
    let stored = rows(conn, own)?;
    let mut n = 0;
    for it in r.could_be {
        let kind = it.kind.trim().to_lowercase();
        let name = it.name.trim();
        if name.is_empty() || !GROW_KINDS.contains(&kind.as_str()) || stored.iter().any(|s| key(&s.name) == key(name) && s.state != "offered") {
            continue;
        }
        let mut uids: Vec<String> = it
            .uids
            .iter()
            .map(|u| u.as_str().map(str::to_string).unwrap_or_else(|| u.to_string()))
            .filter(|u| all.iter().any(|l| &l.uid == u))
            .collect();
        for l in entries_naming(&all, name) {
            if !uids.contains(&l.uid) {
                uids.push(l.uid.clone());
            }
        }
        if uids.is_empty() {
            continue;
        }
        put(conn, own, name, &kind, &uids, "offered", "kyma", None, None)?;
        n += 1;
    }
    if n == 0 {
        return Err("Kyma found nothing new in this book to grow.".into());
    }
    could_be(conn, own)
}

// ── A card that arrives after a grown character (D-263) ──

/// The line a grown character is on, if `id` is one.
fn grown_line(conn: &Connection, id: &str) -> Result<Option<String>, String> {
    let line = crate::lineage::Lineage::load(conn)?;
    let root = line.root(id);
    let mut st = conn
        .prepare("SELECT asset_id FROM book_could_be WHERE state = 'grown' AND asset_kind = 'character' AND asset_id IS NOT NULL")
        .map_err(err)?;
    let ids: Vec<String> = st.query_map([], |r| r.get(0)).map_err(err)?.filter_map(Result::ok).collect();
    Ok(ids.iter().any(|g| line.root(g) == root).then_some(root))
}

/// After an import: each incoming card waiting as a namesake of a character
/// grown from a book takes that character as its version. The card becomes
/// the line's first version (kept, not in the roster); the grown one, as you
/// made it, stays in the roster on the card's line. Who now follows a card
/// moves from `conflicts` to `followed`.
pub fn follow_cards(conn: &Connection, out: &mut crate::library::ImportResult) -> Result<(), String> {
    settle_all(conn)?;
    for i in (0..out.conflicts.len()).rev() {
        let c = &out.conflicts[i];
        let Some(root) = grown_line(conn, &c.existing.id)? else { continue };
        let card = c.incoming.id.clone();
        conn.execute("UPDATE character SET status = 'superseded', parent_id = NULL WHERE id = ?1", params![card]).map_err(err)?;
        conn.execute("UPDATE character SET parent_id = ?2 WHERE id = ?1", params![root, card]).map_err(err)?;
        conn.execute(
            "INSERT INTO grow_follow (card_id, grown_root, name, created_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(card_id) DO UPDATE SET grown_root = excluded.grown_root, name = excluded.name, created_at = excluded.created_at, undone_at = NULL",
            params![card, root, c.incoming.name, now()],
        )
        .map_err(err)?;
        let c = out.conflicts.remove(i);
        out.followed.push(c.incoming);
    }
    Ok(())
}

/// Grown characters whose drafts were saved since, in every book, so a card
/// can find them.
fn settle_all(conn: &Connection) -> Result<(), String> {
    let mut st = conn.prepare("SELECT DISTINCT owner_kind, owner_id FROM book_could_be WHERE state = 'grown' AND asset_id IS NULL").map_err(err)?;
    let owners: Vec<(String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.filter_map(Result::ok).collect();
    for (k, id) in &owners {
        if let Ok(own) = Own::parse(k, id) {
            settle(conn, own)?;
        }
    }
    Ok(())
}

/// Undo: keep both. The card stands on its own in the roster beside the
/// grown character, whose line starts again from itself.
pub fn unfollow(conn: &Connection, card_id: &str) -> Result<(), String> {
    let root: Option<String> = conn
        .query_row("SELECT grown_root FROM grow_follow WHERE card_id = ?1 AND undone_at IS NULL", params![card_id], |r| r.get(0))
        .optional()
        .map_err(err)?;
    let Some(root) = root else { return Err("There's nothing to undo for that card.".into()) };
    // An archived card can't be unfollowed: restore it first (F5).
    let status: Option<String> = conn
        .query_row("SELECT status FROM character WHERE id = ?1", params![card_id], |r| r.get(0))
        .optional()
        .map_err(err)?;
    if status.as_deref() == Some("archived") {
        return Err("That card is archived. Restore it before undoing the follow.".into());
    }
    conn.execute("UPDATE character SET parent_id = NULL WHERE id = ?1 AND parent_id = ?2", params![root, card_id]).map_err(err)?;
    conn.execute("UPDATE character SET status = 'active' WHERE id = ?1", params![card_id]).map_err(err)?;
    conn.execute("UPDATE grow_follow SET undone_at = ?2 WHERE card_id = ?1", params![card_id, now()]).map_err(err)?;
    Ok(())
}

// ── Grow a world from this (D-264) ──

/// The kinds a world can be grown from (a book is grown from its owner).
pub const WORLD_FROM: [&str; 5] = ["character", "item", "setting", "scene", "monster"];

/// A new world with this thing pulled in as Link material; Create › World
/// opens on it and Kyma reads it for a center.
pub fn world_from(conn: &Connection, kind: &str, id: &str) -> Result<crate::world::World, String> {
    if !WORLD_FROM.contains(&kind) {
        return Err(format!("A world can't be grown from a {kind}."));
    }
    let name = lore::asset_name(conn, kind, id).ok_or("That isn't in the library any more.")?;
    let world_name = if kind == "setting" { name.clone() } else { format!("The world of {name}") };
    let w = crate::world::new_world(conn, &world_name, "")?;
    crate::materials::set(conn, "world", &w.id, &[json!({"materialId": id, "verb": "link", "name": name, "kind": kind})])?;
    Ok(w)
}

/// The lorebooks of the characters pulled into a world, as material lines:
/// a rich card brings its book's names with it (r3 §2). Empty when none has one.
pub fn book_material(conn: &Connection, owner: &str, id: &str) -> String {
    let uses = crate::materials::get(conn, owner, id).unwrap_or_default();
    let mut s = String::new();
    for u in uses.iter().filter(|u| u.get("kind").and_then(Value::as_str).unwrap_or("character") == "character") {
        let Some(cid) = u.get("materialId").and_then(Value::as_str) else { continue };
        let Ok(entries) = lore::book(conn, Own::Character(cid)) else { continue };
        let entries: Vec<_> = entries.into_iter().filter(|e| !e.held).take(20).collect();
        if entries.is_empty() {
            continue;
        }
        let name = lore::asset_name(conn, "character", cid).unwrap_or_default();
        s.push_str(&format!("\n- {name}'s lorebook:"));
        for e in entries {
            let text: String = e.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
            s.push_str(&format!("\n  - {}: {}", e.title, text));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world;

    fn library(cards: &[(&str, &str)]) -> (Connection, Vec<String>) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let mut ids = Vec::new();
        for (name, desc) in cards {
            let text = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": name, "description": desc}}).to_string();
            let parsed = crate::library::parse_card(text.clone(), "json", format!("{name}.json"), text.into_bytes(), None).unwrap();
            ids.push(crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone());
        }
        (conn, ids)
    }

    /// Give a grown draft an age (Create asks for one) and save it.
    fn save_grown(conn: &Connection, draft: &str) -> String {
        let d = crate::create::get_draft(conn, draft).unwrap();
        let mut f = d.fields.clone();
        f.details.push(crate::engine::fields::Detail { id: "age".into(), label: "Age".into(), value: "40".into(), ..Default::default() });
        crate::create::update_draft(conn, draft, &f, &d.provenance).unwrap();
        crate::create::save_draft(conn, draft).unwrap().id
    }

    /// Harrowmere: a person, a place, a creature and a tide that's only lore.
    fn harrowmere(conn: &Connection) -> String {
        let w = world::new_world(conn, "Harrowmere", "The sun drowned.").unwrap();
        let mut edit = world::get(conn, &w.id).unwrap();
        let entry = |id: &str, kind: &str, title: &str, text: &str| world::Entry { id: id.into(), kind: kind.into(), title: title.into(), text: text.into(), origin: "desk".into(), ..Default::default() };
        edit.entries = vec![
            entry("maud", "person", "Maud", "The ferrywoman of Harrowmere; she owes the Vigil a debt."),
            entry("town", "place", "Harrowmere", "A drowned town where the bells ring under water."),
            entry("hounds", "creature", "Drowned hounds", "They hunt the shallows at low tide."),
            entry("tide", "history", "The tide", "It turns at the bell. Maud reads it."),
        ];
        world::save(conn, edit).unwrap();
        w.id
    }

    #[test]
    fn a_book_offers_what_it_names_and_says_when_you_have_one_already() {
        let (conn, ids) = library(&[("Maud Fenn", "A ferrywoman.")]);
        let wid = harrowmere(&conn);
        let own = Own::World(&wid);
        let list = could_be(&conn, own).unwrap();
        let names: Vec<(&str, &str)> = list.iter().map(|c| (c.name.as_str(), c.kind.as_str())).collect();
        assert_eq!(names, vec![("Maud", "character"), ("Harrowmere", "setting"), ("Drowned hounds", "monster")], "the tide is only lore");
        let maud = &list[0];
        assert_eq!(maud.uids, vec!["maud", "tide"], "every entry naming her");
        assert_eq!(maud.looks_like.as_ref().map(|a| (a.id.as_str(), a.name.as_str())), Some((ids[0].as_str(), "Maud Fenn")), "link before you make");
        assert_eq!(list[1].uids, vec!["maud", "town"]);
        assert!(list.iter().all(|c| c.state == "offered" && c.by == "cpu"));
        // Link: her entries are now about Maud Fenn, and show as Lore about her.
        let list = link(&conn, own, "Maud", "character", &ids[0]).unwrap();
        assert_eq!((list[0].state.as_str(), list[0].asset.as_ref().unwrap().name.as_str()), ("linked", "Maud Fenn"));
        let about = lore::about(&conn, "character", &ids[0]).unwrap();
        assert_eq!(about.iter().map(|a| a.entry.title.as_str()).collect::<Vec<_>>(), vec!["Maud", "The tide"]);
        // Leave as lore, then offer it again.
        assert_eq!(leave(&conn, own, "Drowned hounds", true).unwrap()[2].state, "left");
        assert_eq!(leave(&conn, own, "Drowned hounds", false).unwrap()[2].state, "offered");
        assert!(leave(&conn, own, "Nobody", true).is_err());
    }

    #[test]
    fn grow_makes_it_in_create_with_its_entries_and_links_them() {
        let (conn, _) = library(&[]);
        let wid = harrowmere(&conn);
        let own = Own::World(&wid);
        // A place is in the library at once, its words from the book, the world as Link material.
        let g = grow(&conn, own, "Harrowmere").unwrap();
        assert_eq!(g.kind, "setting");
        let t = crate::things::get(&conn, &g.id).unwrap();
        assert_eq!(t.name(), "Harrowmere");
        assert!(t.text("sight").contains("The ferrywoman of Harrowmere") && t.text("sight").contains("bells ring under water"));
        let uses = crate::materials::get(&conn, "setting", &g.id).unwrap();
        assert_eq!((uses[0]["materialId"].as_str(), uses[0]["verb"].as_str()), (Some(wid.as_str()), Some("link")));
        assert_eq!(lore::about(&conn, "setting", &g.id).unwrap().len(), 2);
        assert!(grow(&conn, own, "Harrowmere").is_err(), "once");
        // A monster too.
        let g = grow(&conn, own, "Drowned hounds").unwrap();
        assert_eq!(crate::kinds::get(&conn, &g.id).unwrap().words.what, "They hunt the shallows at low tide.");
        // A character is a draft until saved; then her entries are about her.
        let g = grow(&conn, own, "Maud").unwrap();
        assert_eq!(g.kind, "character");
        let d = crate::create::get_draft(&conn, &g.id).unwrap();
        assert_eq!((d.fields.name.as_str(), d.provenance.get("description").map(String::as_str)), ("Maud", Some("imported")));
        assert_eq!(d.fields.uses[0]["kind"], "world");
        let row = |conn: &Connection| could_be(conn, own).unwrap().into_iter().find(|c| c.name == "Maud").unwrap();
        assert_eq!((row(&conn).state.as_str(), row(&conn).asset.is_none()), ("grown", true));
        let saved = save_grown(&conn, &g.id);
        let maud = row(&conn);
        assert_eq!(maud.asset.map(|a| a.id), Some(saved.clone()));
        assert_eq!(lore::about(&conn, "character", &saved).unwrap().len(), 2);
    }

    #[test]
    fn a_card_arriving_after_a_grown_character_takes_her_as_its_version_until_undone() {
        let (conn, _) = library(&[]);
        let wid = harrowmere(&conn);
        let g = grow(&conn, Own::World(&wid), "Maud").unwrap();
        let grown = save_grown(&conn, &g.id);
        let text = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Maud", "description": "The ferrywoman, as published."}}).to_string();
        let parsed = crate::library::parse_card(text.clone(), "json", "Maud.json".into(), text.into_bytes(), None).unwrap();
        let mut out = crate::library::import_parsed(&conn, vec![parsed], None).unwrap();
        assert_eq!(out.conflicts.len(), 1, "a namesake waits as a conflict");
        follow_cards(&conn, &mut out).unwrap();
        assert!(out.conflicts.is_empty());
        let card = out.followed[0].id.clone();
        let line = crate::lineage::Lineage::load(&conn).unwrap();
        assert_eq!(line.root(&grown), card, "the card is the line's first version");
        assert_eq!(line.heads().get(&card), Some(&grown), "the grown Maud is the one in the roster");
        assert_eq!(crate::library::list_cards(&conn).unwrap().iter().filter(|c| c.name == "Maud").count(), 1);
        // Undo keeps both.
        unfollow(&conn, &card).unwrap();
        let line = crate::lineage::Lineage::load(&conn).unwrap();
        assert_eq!(line.root(&grown), grown);
        assert_eq!(crate::library::list_cards(&conn).unwrap().iter().filter(|c| c.name == "Maud").count(), 2);
        assert!(unfollow(&conn, &card).is_err(), "once");
        // A namesake of a character nobody grew stays a conflict.
        let (conn2, _) = library(&[("Bram", "A sailor.")]);
        let text = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Bram", "description": "Another sailor."}}).to_string();
        let parsed = crate::library::parse_card(text.clone(), "json", "Bram.json".into(), text.into_bytes(), None).unwrap();
        let mut out = crate::library::import_parsed(&conn2, vec![parsed], None).unwrap();
        follow_cards(&conn2, &mut out).unwrap();
        assert_eq!((out.conflicts.len(), out.followed.len()), (1, 0));
    }

    #[test]
    fn kymas_list_adds_rows_and_keeps_your_choices() {
        let (conn, _) = library(&[]);
        let wid = harrowmere(&conn);
        let own = Own::World(&wid);
        leave(&conn, own, "Harrowmere", true).unwrap();
        assert!(ask_prompt(&conn, own, "Harrowmere").unwrap().contains("uid: tide"));
        let reply = r#"Here: {"could_be": [{"name": "The Vigil", "kind": "faction", "uids": ["maud"]}, {"name": "The bell", "kind": "item", "uids": ["tide", "nope"]}, {"name": "Harrowmere", "kind": "setting", "uids": ["town"]}]}"#;
        let list = take_ask(&conn, own, reply).unwrap();
        let bell = list.iter().find(|c| c.name == "The bell").unwrap();
        assert_eq!((bell.kind.as_str(), bell.by.as_str(), bell.uids.clone()), ("item", "kyma", vec!["tide".to_string()]));
        assert!(!list.iter().any(|c| c.name == "The Vigil"), "factions aren't assets");
        assert_eq!(list.iter().find(|c| c.name == "Harrowmere").unwrap().state, "left", "your choice stands");
        assert!(take_ask(&conn, own, r#"{"could_be": []}"#).is_err());
    }

    #[test]
    fn a_world_grows_from_anything_and_a_thin_one_only_grows_when_asked() {
        let (conn, ids) = library(&[("Maud", "A ferrywoman.")]);
        // Maud's card has a book of her own: it comes with her as material.
        crate::create::book_edit(&conn, &ids[0], None, Some(&crate::create::EntryEdit { title: "The Vigil".into(), keys: vec!["vigil".into()], text: "Watchers of the drowned god.".into(), constant: false })).unwrap();
        let maud = crate::lineage::Lineage::load(&conn).unwrap().heads().get(&ids[0]).cloned().unwrap();
        let w = world_from(&conn, "character", &maud).unwrap();
        assert_eq!(w.name, "The world of Maud");
        let uses = crate::materials::get(&conn, "world", &w.id).unwrap();
        assert_eq!((uses[0]["kind"].as_str(), uses[0]["verb"].as_str()), (Some("character"), Some("link")));
        assert!(book_material(&conn, "world", &w.id).contains("- Maud's lorebook:\n  - The Vigil: Watchers of the drowned god."));
        assert!(world_from(&conn, "world", &w.id).is_err());
        // No center yet: Kyma proposes centers first, nothing layer by layer.
        let materials = crate::materials::text(&conn, "world", &w.id);
        let lib = vec![("item".to_string(), "The Drowned Lamp".to_string())];
        assert!(crate::world_assist::thin(&w, &materials, &lib, true).is_empty());
        let mut w = world::get(&conn, &w.id).unwrap();
        w.center = "A ferrywoman who owes the dead.".into();
        assert!(crate::world_assist::thin(&w, &materials, &lib, false).is_empty(), "Kyma suggests nothing unprompted (D-274)");
        let thin = crate::world_assist::thin(&w, &materials, &lib, true);
        assert!(thin.contains("Empty now: Above, Here, Below") && thin.contains("- The Drowned Lamp (item)"), "{thin}");
        assert!(crate::world_assist::thin(&w, "", &lib, true).is_empty(), "a world from scratch keeps the April rule");
    }

    // ── archive guards on the grow follow (F5) ──

    #[test]
    fn unfollow_refuses_an_archived_card() {
        let (conn, _) = library(&[]);
        let wid = harrowmere(&conn);
        let g = grow(&conn, Own::World(&wid), "Maud").unwrap();
        let _grown = save_grown(&conn, &g.id);
        let text = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Maud", "description": "The ferrywoman, as published."}}).to_string();
        let parsed = crate::library::parse_card(text.clone(), "json", "Maud.json".into(), text.into_bytes(), None).unwrap();
        let mut out = crate::library::import_parsed(&conn, vec![parsed], None).unwrap();
        follow_cards(&conn, &mut out).unwrap();
        let card = out.followed[0].id.clone();
        // The card is archived (however it got there): unfollow refuses.
        conn.execute("UPDATE character SET status = 'archived' WHERE id = ?1", params![card]).unwrap();
        assert!(unfollow(&conn, &card).is_err(), "an archived card can't be unfollowed");
        // Back to superseded, then unfollow works.
        conn.execute("UPDATE character SET status = 'superseded' WHERE id = ?1", params![card]).unwrap();
        unfollow(&conn, &card).unwrap();
    }

    #[test]
    fn a_card_follows_into_a_binned_root_and_the_reparent_holds() {
        let (conn, _) = library(&[]);
        let wid = harrowmere(&conn);
        let g = grow(&conn, Own::World(&wid), "Maud").unwrap();
        let grown = save_grown(&conn, &g.id);
        let text = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Maud", "description": "The ferrywoman, as published."}}).to_string();
        let parsed = crate::library::parse_card(text.clone(), "json", "Maud.json".into(), text.into_bytes(), None).unwrap();
        let mut out = crate::library::import_parsed(&conn, vec![parsed], None).unwrap();
        assert_eq!(out.conflicts.len(), 1, "a namesake waits as a conflict");
        // Bin the grown root before the follow: it becomes a pending part.
        conn.execute("UPDATE character SET status = 'pending' WHERE id = ?1", params![grown]).unwrap();
        follow_cards(&conn, &mut out).unwrap();
        let card = out.followed[0].id.clone();
        // The reparent happened: the card is the line's first version, the grown
        // one sits on the card's line.
        let lin = crate::lineage::Lineage::load(&conn).unwrap();
        assert_eq!(lin.root(&grown), card, "the card is the line's first version");
        // The binned root stays pending; the follow does not activate it.
        let st: String = conn.query_row("SELECT status FROM character WHERE id = ?1", params![grown], |r| r.get(0)).unwrap();
        assert_eq!(st, "pending", "the binned root stays pending");
        let st_card: String = conn.query_row("SELECT status FROM character WHERE id = ?1", params![card], |r| r.get(0)).unwrap();
        assert_eq!(st_card, "superseded", "the card is the line's first version, kept not in the roster");
    }
}
