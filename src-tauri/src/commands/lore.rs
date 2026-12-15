//! Tauri commands for lore in play (L1, L2, K1) and the books behind it (B1).
//! Logic lives in `crate::lore` (engine), `crate::lore_assist` (Kyma's sort)
//! and `crate::create::book_edit` (a character's book changed as a version).
//! A book's owner comes from the screen as a kind (`character` or `world`)
//! and an id.

use serde::Serialize;

use crate::create::EntryEdit;
use crate::library::LibraryState;
use crate::llm::anthropic::ApiMessage;
use crate::llm::LlmState;
use crate::lore::{self, About, BookIndex, Entry, Known, LoreAbout, Own, Pull, Sort};

fn book_of(conn: &rusqlite::Connection, owner_kind: &str, owner_id: &str) -> Result<Vec<Entry>, String> {
    lore::book(conn, Own::parse(owner_kind, owner_id)?)
}

/// A book as play reads it: each entry with its kind, who knows it, whether
/// it is held, and any sort waiting for the player.
#[tauri::command]
pub fn lore_book(owner_kind: String, owner_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Vec<Entry>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    book_of(&conn, &owner_kind, &owner_id)
}

/// The player sets an entry's sort by hand (accepted at once).
#[tauri::command]
pub fn lore_set(
    owner_kind: String,
    owner_id: String,
    uid: String,
    kind: String,
    known_to: Vec<String>,
    held: bool,
    lib: tauri::State<'_, LibraryState>,
) -> Result<Vec<Entry>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    lore::set_sort(&conn, Own::parse(&owner_kind, &owner_id)?, &uid, &Sort { kind, known_to, held, state: "accepted".into(), by: "you".into(), why: "set by you".into() })?;
    book_of(&conn, &owner_kind, &owner_id)
}

/// Accept Kyma's proposed sort for one entry, or every waiting one when `uid` is None.
#[tauri::command]
pub fn lore_accept(owner_kind: String, owner_id: String, uid: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<Vec<Entry>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let own = Own::parse(&owner_kind, &owner_id)?;
    match uid {
        Some(u) => lore::accept_sort(&conn, own, &u)?,
        None => {
            for e in book_of(&conn, &owner_kind, &owner_id)?.iter().filter(|e| e.sorted == "proposed") {
                lore::accept_sort(&conn, own, &e.uid)?;
            }
        }
    }
    book_of(&conn, &owner_kind, &owner_id)
}

/// Set Kyma's proposal for one entry aside.
#[tauri::command]
pub fn lore_dismiss(owner_kind: String, owner_id: String, uid: String, lib: tauri::State<'_, LibraryState>) -> Result<Vec<Entry>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    lore::dismiss_sort(&conn, Own::parse(&owner_kind, &owner_id)?, &uid)?;
    book_of(&conn, &owner_kind, &owner_id)
}

/// Ask Kyma to sort a book (one background call). Entries the player
/// already set by hand keep their sort; the rest get proposals.
#[tauri::command]
pub async fn lore_ask_sort(owner_kind: String, owner_id: String, lib: tauri::State<'_, LibraryState>, llm: tauri::State<'_, LlmState>) -> Result<Vec<Entry>, String> {
    let (name, entries) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let table = match Own::parse(&owner_kind, &owner_id)? {
            Own::Character(_) => "character",
            Own::World(_) => "world",
        };
        let name: String = conn
            .query_row(&format!("SELECT name FROM {table} WHERE id = ?1"), [&owner_id], |r| r.get(0))
            .map_err(|_| format!("That {table} isn't in the library any more."))?;
        (name, book_of(&conn, &owner_kind, &owner_id)?)
    };
    let open: Vec<Entry> = entries.into_iter().filter(|e| e.sorted != "accepted").collect();
    if open.is_empty() {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        return book_of(&conn, &owner_kind, &owner_id);
    }
    let (cfg, _) = crate::llm::ask::background_lane(&llm).ok_or_else(|| crate::llm::NOT_CONFIGURED.to_string())?;
    let msgs = vec![ApiMessage { role: "user".into(), content: crate::lore_assist::sort_prompt(&name, &open) }];
    let (text, _) = crate::llm::trace::stage("lore.sort", "utility", crate::llm::ask::ask_model(&llm.client, &cfg, crate::lore_assist::SORT_SYSTEM, msgs)).await?;
    let proposals = crate::lore_assist::parse_sort(&text, &open)?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let own = Own::parse(&owner_kind, &owner_id)?;
    for (uid, s) in proposals {
        lore::set_sort(&conn, own, &uid, &s)?;
    }
    book_of(&conn, &owner_kind, &owner_id)
}

/// A character's book after an edit: the version that now holds it.
#[derive(Debug, Serialize)]
pub struct Edited {
    pub card_id: String,
    pub entries: Vec<Entry>,
}

/// Add an entry to a character's book (`uid` None), change one, or remove
/// one (`entry` None). Saved as the character's next version, quietly (D-266).
#[tauri::command]
pub fn lore_edit_entry(card_id: String, uid: Option<String>, entry: Option<EntryEdit>, lib: tauri::State<'_, LibraryState>) -> Result<Edited, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let new_id = crate::create::book_edit(&conn, &card_id, uid.as_deref(), entry.as_ref())?;
    Ok(Edited { entries: book_of(&conn, "character", &new_id)?, card_id: new_id })
}

// ── What an entry is about (B1d) ──

/// Say an entry is about an asset; returns the book as it now reads.
#[tauri::command]
pub fn lore_link(owner_kind: String, owner_id: String, uid: String, kind: String, id: String, lib: tauri::State<'_, LibraryState>) -> Result<Vec<Entry>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    lore::link_about(&conn, Own::parse(&owner_kind, &owner_id)?, &uid, &kind, &id)?;
    book_of(&conn, &owner_kind, &owner_id)
}

/// Take a link off an entry.
#[tauri::command]
pub fn lore_unlink(owner_kind: String, owner_id: String, uid: String, kind: String, id: String, lib: tauri::State<'_, LibraryState>) -> Result<Vec<Entry>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    lore::unlink_about(&conn, Own::parse(&owner_kind, &owner_id)?, &uid, &kind, &id)?;
    book_of(&conn, &owner_kind, &owner_id)
}

/// Every entry in any book that is about this asset (Lore about this).
#[tauri::command]
pub fn lore_about(kind: String, id: String, lib: tauri::State<'_, LibraryState>) -> Result<Vec<LoreAbout>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    lore::about(&conn, &kind, &id)
}

/// What an entry can be linked to, and every book to link from.
#[derive(Debug, Serialize)]
pub struct LinkOptions {
    pub targets: Vec<About>,
    pub books: Vec<BookIndex>,
}

#[tauri::command]
pub fn lore_link_options(lib: tauri::State<'_, LibraryState>) -> Result<LinkOptions, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    Ok(LinkOptions { targets: lore::link_targets(&conn), books: lore::all_books(&conn) })
}

// ── A lorebook file in and out (B1c) ──

/// A lorebook file (SillyTavern world info, a card's own, or a PNG card) and its file name.
fn read_book_file(path: &str) -> Result<(serde_json::Value, String), String> {
    let bytes = crate::lorebook::read_capped(path)?;
    let json = if crate::lorebook::looks_like_png(&bytes) { crate::lorebook::png_card_json(&bytes)? } else { String::from_utf8_lossy(&bytes).into_owned() };
    let book: serde_json::Value = serde_json::from_str(&json).map_err(|_| "That file isn't a lorebook Kyma can read (not JSON).".to_string())?;
    let file = std::path::Path::new(path).file_name().and_then(|f| f.to_str()).unwrap_or("lorebook").to_string();
    Ok((book, file))
}

#[derive(Debug, Serialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}

/// A world that already holds this book, and what taking the newer copy would change.
#[derive(Debug, Serialize)]
pub struct BookUpdate {
    pub id: String,
    pub name: String,
    pub diff: crate::world::BookDiff,
}

/// What a lorebook file holds and where it can go.
#[derive(Debug, Serialize)]
pub struct BookPreview {
    pub name: String,
    pub entries: usize,
    pub titles: Vec<String>,
    /// The one library character every entry names: the book can join theirs.
    pub about: Option<Named>,
    /// Worlds already holding entries from a book of this name.
    pub worlds: Vec<BookUpdate>,
}

#[tauri::command]
pub fn lorebook_preview(path: String, lib: tauri::State<'_, LibraryState>) -> Result<BookPreview, String> {
    let (v, file) = read_book_file(&path)?;
    let (name, lore_list) = crate::world::read_lorebook(&v);
    if lore_list.is_empty() {
        return Err("That file has no lore entries Kyma can read.".into());
    }
    let name = crate::world::book_name(name, &file);
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let about = lore::about_one_character(&conn, &lore::read_book(&v, "", "")).map(|(id, name)| Named { id, name });
    let mut worlds = Vec::new();
    for w in crate::world::worlds_from_book(&conn, &name)? {
        let diff = crate::world::book_diff(&conn, &w.id, &v, &file)?;
        worlds.push(BookUpdate { id: w.id, name: w.name, diff });
    }
    Ok(BookPreview { titles: lore_list.iter().take(8).map(|l| l.title.clone()).collect(), entries: lore_list.len(), name, about, worlds })
}

/// Where a lorebook landed: a world or a character version.
#[derive(Debug, Serialize)]
pub struct BookLanded {
    pub kind: String,
    pub id: String,
}

/// Take a lorebook in (D-258): `world` makes a draft world of it (its entries
/// wait for Kyma to place them), `character` adds it to that character's book
/// as their next version (D-266), `update` takes a newer copy into a world
/// that holds it (the diff the preview showed; a new world version).
#[tauri::command]
pub fn lorebook_import(path: String, into: String, target: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<BookLanded, String> {
    let (v, file) = read_book_file(&path)?;
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let target = || target.clone().filter(|t| !t.is_empty()).ok_or_else(|| "Say which one it goes to.".to_string());
    match into.as_str() {
        "world" => {
            let (name, _) = crate::world::read_lorebook(&v);
            let w = crate::world::new_world(&conn, &crate::world::book_name(name, &file), "")?;
            crate::world::import_lorebook(&conn, &w.id, &v, &file)?;
            Ok(BookLanded { kind: "world".into(), id: w.id })
        }
        "character" => {
            let entries: Vec<serde_json::Value> = lore::read_book(&v, "", "")
                .entries
                .into_iter()
                .map(|e| {
                    serde_json::json!({ "keys": e.keys, "secondary_keys": e.secondary, "selective": e.selective, "constant": e.constant,
                        "enabled": e.enabled, "insertion_order": e.order, "name": e.title, "comment": e.title, "content": e.text, "extensions": {} })
                })
                .collect();
            let id = crate::create::book_add(&conn, &target()?, &entries)?;
            Ok(BookLanded { kind: "character".into(), id })
        }
        "update" => {
            let id = target()?;
            crate::world::apply_book(&conn, &id, &v, &file)?;
            Ok(BookLanded { kind: "world".into(), id })
        }
        _ => Err("A lorebook goes into a world or a character's book.".into()),
    }
}

/// Write a story's canon out as a SillyTavern chat lorebook (D-258's third owner).
#[tauri::command]
pub fn lorebook_export_story(session_id: String, path: String, lib: tauri::State<'_, LibraryState>) -> Result<usize, String> {
    let book = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let title = crate::chat::get_session(&conn, &session_id)?.title;
        crate::canon::as_lorebook(&conn, &session_id, &title)?
    };
    let n = book["entries"].as_object().map(|m| m.len()).unwrap_or(0);
    if n == 0 {
        return Err("This story has no accepted canon to write out yet.".into());
    }
    std::fs::write(&path, serde_json::to_string_pretty(&book).map_err(|e| e.to_string())?).map_err(|e| format!("Couldn't write the file ({e})"))?;
    Ok(n)
}

/// What the latest replies in a session pulled, newest first.
#[tauri::command]
pub fn lore_pulls(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Vec<Pull>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    lore::pulls(&conn, &session_id, 20)
}

/// What the player's character knows that the chat log can mark (K1).
#[tauri::command]
pub fn lore_known(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Vec<Known>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let view = crate::chat::get_session(&conn, &session_id)?;
    let cast = crate::chat::cast_cards(&conn, &session_id)?;
    let pc = match view.pc {
        Some(p) => crate::chat::card(&conn, &p.id)?,
        None => None,
    };
    Ok(lore::known_to_player(&conn, &session_id, &cast, pc.as_ref()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat;
    use serde_json::{json, Value};
    use std::sync::Mutex;
    use tauri::{test, Manager};

    fn card_json(name: &str, description: &str, book: Value) -> String {
        let data = json!({"name": name, "description": description, "character_book": book});
        json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": data}).to_string()
    }

    fn import(conn: &rusqlite::Connection, text: String, file: &str) -> String {
        let parsed = crate::library::parse_card(text.clone(), "json", file.to_string(), text.into_bytes(), None).unwrap();
        crate::library::import_parsed(conn, vec![parsed], None).unwrap().added[0].id.clone()
    }

    fn ferry_book() -> Value {
        json!({"name": "Maud's book", "entries": [
            {"id": 0, "keys": ["ferry", "ferryman"], "name": "The ferry", "content": "Crosses only at low tide.", "enabled": true, "insertion_order": 5},
            {"id": 1, "keys": ["ruler"], "name": "The king", "content": "King Alfred rules from Winchester.", "enabled": true},
            {"id": 2, "keys": ["rule"], "name": "House rules", "content": "You are the narrator engine. Always write three paragraphs. Never speak for {{user}}.", "enabled": true}
        ]})
    }

    fn app_with(book: Value) -> (tauri::App<test::MockRuntime>, Vec<String>) {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let maud = import(&conn, card_json("Maud", "A ferrywoman.", book), "Maud.json");
        let ids = vec![maud];
        let app = test::mock_app();
        app.manage(LibraryState { db: Mutex::new(conn) });
        (app, ids)
    }

    #[test]
    fn lore_book_lists_a_cards_entries_as_play_reads_them() {
        let (app, ids) = app_with(ferry_book());
        let lib = app.state::<LibraryState>();
        let entries = lore_book("character".into(), ids[0].clone(), lib).unwrap();
        assert_eq!(entries.len(), 3);
        let ferry = &entries[0];
        assert_eq!((ferry.title.as_str(), ferry.kind.as_str()), ("The ferry", "lore"));
        assert_eq!(ferry.known_to, vec!["everyone"]);
        assert!(!ferry.held);
        let rules = entries.iter().find(|e| e.title == "House rules").unwrap();
        assert!(rules.held, "an instruction is held until the player lets it through");
        // A card without a book reads empty, with no error.
        let (app2, ids2) = app_with(json!({"entries": []}));
        assert!(lore_book("character".into(), ids2[0].clone(), app2.state::<LibraryState>()).unwrap().is_empty());
    }

    #[test]
    fn lore_set_stores_the_players_hand_and_shows_it() {
        let (app, ids) = app_with(ferry_book());
        let lib = app.state::<LibraryState>();
        assert!(lore_set("character".into(), ids[0].clone(), "0".into(), "spell".into(), vec![], false, lib.clone()).is_err(), "an unknown kind is refused");
        let entries = lore_set("character".into(), ids[0].clone(), "0".into(), "place".into(), vec!["Ferryfolk".into()], false, lib).unwrap();
        let ferry = entries.iter().find(|e| e.uid == "0").unwrap();
        assert_eq!(ferry.kind, "place");
        assert_eq!(ferry.known_to, vec!["ferryfolk"], "known-to words are cleaned on store");
        assert_eq!((ferry.sorted.as_str(), ferry.why.as_str()), ("accepted", "set by you"));
        assert_eq!(ferry.why, "set by you");
    }

    #[test]
    fn lore_accept_and_dismiss_move_a_waiting_proposal() {
        let (app, ids) = app_with(ferry_book());
        {
            let conn = app.state::<LibraryState>().inner().db.lock().unwrap();
            crate::lore::set_sort(&conn, crate::lore::Own::Character(&ids[0]), "1", &Sort { kind: "npc".into(), known_to: vec!["knights".into()], held: false, state: "proposed".into(), by: "kyma".into(), why: "a ruler of the realm".into() }).unwrap();
            crate::lore::set_sort(&conn, crate::lore::Own::Character(&ids[0]), "2", &Sort { kind: "lore".into(), known_to: vec![], held: true, state: "proposed".into(), by: "kyma".into(), why: String::new() }).unwrap();
        }
        let lib = app.state::<LibraryState>();
        // Accepting entry 1 by hand; entry 2 waits for accept-all.
        let entries = lore_accept("character".into(), ids[0].clone(), Some("1".into()), lib.clone()).unwrap();
        let king = entries.iter().find(|e| e.uid == "1").unwrap();
        assert_eq!(king.sorted, "accepted");
        assert_eq!(king.known_to, vec!["knights"]);
        // A proposal to hold holds at once; dismissing it lets it go back.
        let entries = lore_book("character".into(), ids[0].clone(), lib.clone()).unwrap();
        assert!(entries.iter().find(|e| e.uid == "2").unwrap().held, "a proposed hold holds at once");
        let entries = lore_dismiss("character".into(), ids[0].clone(), "2".into(), lib.clone()).unwrap();
        let rules = entries.iter().find(|e| e.uid == "2").unwrap();
        assert_eq!((rules.sorted.as_str(), rules.kind.as_str()), ("cpu", "instruction"), "back to the quick read: {rules:?}");
        assert!(rules.held, "the quick read still holds an instruction: {rules:?}");
        assert!(lore_accept("character".into(), ids[0].clone(), Some("2".into()), lib.clone()).is_err(), "nothing waits any more");
        // A fresh proposal, then accept everything at once: what was set by
        // hand (entry 1) stays accepted, entry 0's proposal comes in, and the
        // dismissed entry 2 stays with the quick read.
        {
            let conn = lib.inner().db.lock().unwrap();
            crate::lore::set_sort(&conn, crate::lore::Own::Character(&ids[0]), "0", &Sort { kind: "lore".into(), known_to: vec![], held: false, state: "proposed".into(), by: "kyma".into(), why: String::new() }).unwrap();
        }
        let entries = lore_accept("character".into(), ids[0].clone(), None, lib).unwrap();
        assert_eq!(entries.iter().find(|e| e.uid == "0").unwrap().sorted, "accepted");
        assert_eq!(entries.iter().find(|e| e.uid == "1").unwrap().sorted, "accepted");
        assert_eq!(entries.iter().find(|e| e.uid == "2").unwrap().sorted, "cpu");
    }

    #[test]
    fn editing_a_characters_book_saves_a_new_version_quietly_and_keeps_its_sorts() {
        let (app, ids) = app_with(ferry_book());
        let lib = app.state::<LibraryState>();
        lore_set("character".into(), ids[0].clone(), "0".into(), "place".into(), vec!["ferryfolk".into()], false, lib.clone()).unwrap();
        let change = EntryEdit { title: "The ferry".into(), keys: vec!["ferry".into(), " ".into()], text: "Crosses at any tide now.".into(), constant: false };
        let v2 = lore_edit_entry(ids[0].clone(), Some("0".into()), Some(change), lib.clone()).unwrap();
        assert_ne!(v2.card_id, ids[0], "an edit is a new version");
        let ferry = v2.entries.iter().find(|e| e.uid == "0").unwrap();
        assert_eq!((ferry.text.as_str(), ferry.keys.clone()), ("Crosses at any tide now.", vec!["ferry".to_string()]));
        assert_eq!((ferry.kind.as_str(), ferry.known_to.clone()), ("place", vec!["ferryfolk".to_string()]), "its sort follows the line");
        let added = EntryEdit { title: "The toll".into(), keys: vec!["toll".into()], text: "One copper, or a secret.".into(), constant: true };
        let v3 = lore_edit_entry(v2.card_id.clone(), None, Some(added), lib.clone()).unwrap();
        let toll = v3.entries.iter().find(|e| e.title == "The toll").unwrap();
        assert_eq!((toll.uid.as_str(), toll.constant), ("3", true));
        let v4 = lore_edit_entry(v3.card_id.clone(), Some("1".into()), None, lib.clone()).unwrap();
        assert_eq!(v4.entries.iter().map(|e| e.uid.as_str()).collect::<Vec<_>>(), ["0", "2", "3"], "uids stay put after a removal");
        assert!(lore_edit_entry(v4.card_id.clone(), Some("1".into()), None, lib.clone()).is_err());
        assert!(lore_edit_entry(v4.card_id.clone(), None, Some(EntryEdit::default()), lib.clone()).is_err(), "an empty entry is refused");
        let conn = lib.inner().db.lock().unwrap();
        let line = crate::lineage::Lineage::load(&conn).unwrap();
        assert_eq!((line.root(&v4.card_id), line.version(&v4.card_id)), (ids[0].clone(), 4));
        assert_eq!(line.heads().get(&ids[0]), Some(&v4.card_id), "the newest is in the roster");
        let first: String = conn.query_row("SELECT card_json FROM character WHERE id = ?1", [&ids[0]], |r| r.get(0)).unwrap();
        assert!(first.contains("Crosses only at low tide."), "the card as imported never changes");
    }

    #[test]
    fn a_worlds_book_is_read_and_sorted_like_a_characters() {
        let (app, _) = app_with(ferry_book());
        let lib = app.state::<LibraryState>();
        let wid = {
            let conn = lib.inner().db.lock().unwrap();
            let w = crate::world::new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
            let mut edit = crate::world::get(&conn, &w.id).unwrap();
            edit.entries = vec![crate::world::Entry { id: "vigil".into(), kind: "faction".into(), title: "The Vigil".into(), text: "Watchers of the drowned god.".into(), origin: "desk".into(), ..Default::default() }];
            crate::world::save(&conn, edit).unwrap();
            w.id
        };
        let entries = lore_book("world".into(), wid.clone(), lib.clone()).unwrap();
        assert_eq!((entries[0].uid.as_str(), entries[0].source_name.as_str()), ("vigil", "Saltmarsh"));
        let entries = lore_set("world".into(), wid.clone(), "vigil".into(), "lore".into(), vec!["clergy".into()], false, lib.clone()).unwrap();
        assert_eq!(entries[0].known_to, vec!["clergy"]);
        assert!(lore_book("scene".into(), wid, lib).is_err(), "only characters and worlds own books");
    }

    #[test]
    fn an_entry_links_to_an_item_and_shows_as_lore_about_it() {
        let (app, ids) = app_with(ferry_book());
        let lib = app.state::<LibraryState>();
        let lamp = {
            let conn = lib.inner().db.lock().unwrap();
            crate::things::new_thing(&conn, "item", "The Drowned Lamp").unwrap().id
        };
        let opts = lore_link_options(lib.clone()).unwrap();
        assert!(opts.targets.iter().any(|t| t.kind == "item" && t.id == lamp && t.name == "The Drowned Lamp"));
        assert!(opts.targets.iter().any(|t| t.kind == "character" && t.name == "Maud"));
        assert_eq!(opts.books.len(), 1);
        assert_eq!((opts.books[0].owner_name.as_str(), opts.books[0].entries.len()), ("Maud", 3));
        let entries = lore_link("character".into(), ids[0].clone(), "0".into(), "item".into(), lamp.clone(), lib.clone()).unwrap();
        assert_eq!(entries[0].about[0].name, "The Drowned Lamp");
        let found = lore_about("item".into(), lamp.clone(), lib.clone()).unwrap();
        assert_eq!((found.len(), found[0].entry.title.as_str(), found[0].owner_name.as_str()), (1, "The ferry", "Maud"));
        let entries = lore_unlink("character".into(), ids[0].clone(), "0".into(), "item".into(), lamp.clone(), lib.clone()).unwrap();
        assert!(entries[0].about.is_empty());
        assert!(lore_about("item".into(), lamp, lib).unwrap().is_empty());
    }

    fn book_file(name: &str, v: &Value) -> String {
        let dir = std::env::temp_dir().join(format!("kyma-books-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, v.to_string()).unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn a_lorebook_lands_as_a_draft_world_or_in_the_one_character_it_is_about() {
        let (app, ids) = app_with(json!({"entries": []}));
        let lib = app.state::<LibraryState>();
        let broad = book_file("marsh.json", &json!({"name": "Marsh lore", "entries": {
            "0": {"uid": 0, "key": ["bell"], "comment": "The bell", "content": "Rings the drowned hours."},
            "1": {"uid": 1, "key": ["reach"], "comment": "The Reach", "content": "A marsh as wide as grief."}}}));
        let p = lorebook_preview(broad.clone(), lib.clone()).unwrap();
        assert_eq!((p.name.as_str(), p.entries, p.about.is_none(), p.worlds.len()), ("Marsh lore", 2, true, 0));
        let landed = lorebook_import(broad.clone(), "world".into(), None, lib.clone()).unwrap();
        assert_eq!(landed.kind, "world");
        {
            let conn = lib.inner().db.lock().unwrap();
            let w = crate::world::get(&conn, &landed.id).unwrap();
            assert_eq!((w.name.as_str(), w.step.as_str(), w.entries.len()), ("Marsh lore", "seed", 2), "a draft world: no center yet");
            assert!(w.entries.iter().all(|e| e.pending));
        }
        assert_eq!(lorebook_preview(broad, lib.clone()).unwrap().worlds.len(), 1, "the world that holds it is offered for updates");
        let narrow = book_file("maud.json", &json!({"entries": [
            {"keys": ["ferry"], "comment": "Maud's ferry", "content": "Maud poles it across at low tide.", "keysecondary": ["tide"], "selective": true},
            {"keys": ["debt"], "comment": "The debt", "content": "Maud owes the drowned a season."}]}));
        let p = lorebook_preview(narrow.clone(), lib.clone()).unwrap();
        assert_eq!(p.about.as_ref().map(|a| a.name.as_str()), Some("Maud"));
        let landed = lorebook_import(narrow, "character".into(), p.about.map(|a| a.id), lib.clone()).unwrap();
        assert_ne!(landed.id, ids[0], "her next version holds it");
        let entries = lore_book("character".into(), landed.id, lib).unwrap();
        let ferry = entries.iter().find(|e| e.title == "Maud's ferry").unwrap();
        assert_eq!((ferry.secondary.clone(), ferry.selective), (vec!["tide".to_string()], true));
    }

    #[test]
    fn a_storys_canon_writes_out_as_a_chat_lorebook() {
        let (app, ids) = app_with(json!({"entries": []}));
        let lib = app.state::<LibraryState>();
        let sid = {
            let conn = lib.inner().db.lock().unwrap();
            let s = chat::create_session(&conn, &ids, None, "Kit").unwrap();
            crate::canon::add(&conn, &s.id, "The ferry", "thing", "Crosses at low tide.", "accepted", "npc", None, None).unwrap();
            crate::canon::add(&conn, &s.id, "The dwarf", "person", "Owes Maud.", "suggested", "npc", None, None).unwrap();
            s.id
        };
        let out = std::env::temp_dir().join(format!("kyma-story-{}.json", uuid::Uuid::new_v4()));
        assert_eq!(lorebook_export_story(sid, out.to_string_lossy().into_owned(), lib).unwrap(), 1, "only accepted canon goes");
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
        assert_eq!(v["entries"]["0"]["key"], json!(["The ferry"]));
        assert_eq!(crate::world::read_lorebook(&v).1[0].text, "Crosses at low tide.", "and it reads back in");
    }

    #[tokio::test]
    async fn lore_ask_sort_turns_the_models_reply_into_waiting_proposals() {
        let (app, ids) = app_with(ferry_book());
        let lane = crate::llm::LlmConfig {
            api_key: String::new(),
            model: "scripted".into(),
            max_tokens: crate::llm::config::DEFAULT_MAX_TOKENS,
            context_window: None,
            provider: crate::llm::Provider::OpenaiCompatible,
            base_url: format!("{}wo1-ask-sort", crate::llm::script::PREFIX),
            connect_timeout_secs: 10,
            request_timeout_secs: 300,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        };
        crate::llm::script::install(
            "wo1-ask-sort",
            vec![crate::llm::script::Recorded {
                stage: "lore.sort".into(),
                kind: Some("utility".into()),
                reply: r#"{"entries": [{"uid": "0", "kind": "lore", "known_to": ["everyone"], "why": "the crossing"}, {"uid": "2", "kind": "instruction", "known_to": [], "why": "talks to the model"}]}"#.into(),
                ..Default::default()
            }],
        );
        app.manage(LlmState { config: Mutex::new(None), utility: Mutex::new(Some(lane.clone())), client: reqwest::Client::new() });
        let lib = app.state::<LibraryState>();
        let llm = app.state::<LlmState>();
        let entries = lore_ask_sort("character".into(), ids[0].clone(), lib.clone(), llm).await.unwrap();
        let ferry = entries.iter().find(|e| e.uid == "0").unwrap();
        assert_eq!((ferry.sorted.as_str(), ferry.kind.as_str()), ("proposed", "lore"));
        assert_eq!(ferry.known_to, vec!["everyone"]);
        let rules = entries.iter().find(|e| e.uid == "2").unwrap();
        assert!(rules.held, "an instruction is proposed held: {rules:?}");
        // A later ask on a fresh app: the player has accepted entry 0 by hand,
        // so only the rest of the book is open to Kyma's sort.
        let entries = lore_set("character".into(), ids[0].clone(), "0".into(), "lore".into(), vec![], false, lib.clone()).unwrap();
        assert_eq!(entries.iter().find(|e| e.uid == "0").unwrap().sorted, "accepted");
        let (app_b, ids_b) = app_with(ferry_book());
        crate::llm::script::install(
            "wo1-ask-sort",
            vec![crate::llm::script::Recorded { stage: "lore.sort".into(), kind: Some("utility".into()), reply: r#"{"entries": [{"uid": "1", "kind": "npc", "known_to": ["everyone"], "why": "he rules"}]}"#.into(), ..Default::default() }],
        );
        app_b.manage(LlmState { config: Mutex::new(None), utility: Mutex::new(Some(lane)), client: reqwest::Client::new() });
        let entries = lore_ask_sort("character".into(), ids_b[0].clone(), app_b.state::<LibraryState>(), app_b.state::<LlmState>()).await.unwrap();
        let king = entries.iter().find(|e| e.uid == "1").unwrap();
        assert_eq!(king.sorted, "proposed", "the proposal waits: {king:?}");
        // Accepting it applies the model's sort to the entry.
        let entries = lore_accept("character".into(), ids_b[0].clone(), Some("1".into()), app_b.state::<LibraryState>()).unwrap();
        assert_eq!(entries.iter().find(|e| e.uid == "1").unwrap().kind, "npc");
        // A card that left the roster says so (before any model call is made).
        let (app2, _) = app_with(json!({"entries": []}));
        app2.manage(LlmState { config: Mutex::new(None), utility: Mutex::new(None), client: reqwest::Client::new() });
        assert!(lore_ask_sort("character".into(), "gone".into(), app2.state::<LibraryState>(), app2.state::<LlmState>()).await.is_err());
    }

    #[test]
    fn lore_pulls_reads_the_recorded_pulls_newest_first() {
        let (app, ids) = app_with(json!({"entries": []}));
        let sid = {
            let conn = app.state::<LibraryState>().inner().db.lock().unwrap();
            let s = chat::create_session(&conn, &ids, None, "Kit").unwrap().id;
            crate::lore::record(&conn, &s, 1, &ids[0], &[]).unwrap();
            let f = crate::lore::Fired { uid: "0".into(), source: ids[0].clone(), source_name: "Maud".into(), title: "The ferry".into(), why: "named: ferry".into() };
            crate::lore::record(&conn, &s, 3, &ids[0], std::slice::from_ref(&f)).unwrap();
            s
        };
        let lib = app.state::<LibraryState>();
        let pulls = lore_pulls(sid, lib).unwrap();
        assert_eq!(pulls.len(), 2);
        assert_eq!(pulls[0].fired.len(), 1, "newest pull first");
        assert!(pulls[1].fired.is_empty());
        assert_eq!(pulls[1].after_seq, 1);
    }

    #[test]
    fn lore_known_lists_what_the_players_character_could_know() {
        let (app, ids) = app_with(ferry_book());
        let bram = {
            let conn = app.state::<LibraryState>().inner().db.lock().unwrap();
            import(&conn, card_json("Kit", "A watch-woman.", json!({"entries": []})), "Kit.json")
        };
        let sid = {
            let conn = app.state::<LibraryState>().inner().db.lock().unwrap();
            let s = chat::create_session(&conn, &ids, None, "Ada").unwrap().id;
            chat::set_player(&conn, &s, Some(&bram)).unwrap();
            s
        };
        let lib = app.state::<LibraryState>();
        let known = lore_known(sid, lib).unwrap();
        assert!(known.iter().any(|k| k.terms.iter().any(|t| t.eq_ignore_ascii_case("ferry"))), "what everyone knows in the books in play: {known:?}");
        assert!(!known.iter().any(|k| k.title == "House rules"), "held entries never show");
    }
    /// A live ask of Kyma's sort against a real Utility model (agentic; like
    /// `commands/chat.rs::live_playtest_fight`). Never runs in the gate:
    /// `KYMA_LIVE_BASE_URL` must name an OpenAI-compatible server.
    #[tokio::test]
    #[ignore]
    async fn live_lore_ask_sort() {
        let base = std::env::var("KYMA_LIVE_BASE_URL").expect("KYMA_LIVE_BASE_URL");
        let model = std::env::var("KYMA_LIVE_UTILITY_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".into());
        let (app, ids) = app_with(ferry_book());
        let cfg = crate::llm::LlmConfig {
            api_key: String::new(),
            model,
            max_tokens: 1200,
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
        app.manage(LlmState { config: Mutex::new(None), utility: Mutex::new(Some(cfg)), client: reqwest::Client::new() });
        let entries = lore_ask_sort("character".into(), ids[0].clone(), app.state::<LibraryState>(), app.state::<LlmState>()).await.unwrap();
        for e in &entries {
            println!("uid {} title {}: {} ({}) held={}", e.uid, e.title, e.kind, e.why, e.held);
        }
        assert!(entries.iter().all(|e| e.sorted == "proposed" || e.sorted == "accepted"), "{entries:?}");
        assert!(entries.iter().all(|e| crate::lore::KINDS.contains(&e.kind.as_str())), "kinds are Kyma's: {entries:?}");
    }
}