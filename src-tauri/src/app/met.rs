//! Met in play: the roster's way of keeping the people a story brings in
//! (NPC-ROSTER r3 to r6; D-294, D-295).
//!
//! There is one roster and nothing is stored as an NPC. A person the story
//! names, and the canon pass records, is saved to the roster as a thin
//! character with the session they were met in. The roster's filter row
//! (All / Mine / Met in play) reads that origin; it is a view, not a type.
//!
//! The one age rule: any character's Age can be edited in the roster. An
//! edit is a new version, so a session already running keeps the version it
//! was cast with, and a raise from under 18 reaches only sessions started
//! afterward (the age log's under-18 fix, `age-fixed`, holds inside a
//! session). Nothing here lets a message in play move an age; this is the
//! one outside path, and it leaves a record.
//!
//! No model calls here.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::canon;
use crate::chat;
use crate::create::{self, CharacterFields};
use crate::engine::fields::{self, Detail};

/// library.db (app): every age edit made from the roster, kept beside the
/// versions it made (D-295: "recorded as a change").
pub const SCHEMA_MET: &str = r#"
CREATE TABLE IF NOT EXISTS character_age_change (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    character_id TEXT NOT NULL,
    from_id TEXT NOT NULL,
    old_age INTEGER,
    new_age INTEGER NOT NULL,
    by_author INTEGER NOT NULL,
    at TEXT NOT NULL
);
"#;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Words that open a description of someone, not a name ("the barista", "her mother").
const NOT_A_NAME: &[&str] = &["the", "a", "an", "some", "her", "his", "their", "my", "your", "our", "this", "that", "these", "those", "another", "one", "someone", "somebody", "everyone", "nobody"];

/// A subject that reads as a name: capitalised, a few words, nothing but a name in it.
fn clean_name(subject: &str) -> Option<String> {
    let s = subject.trim().trim_end_matches(|c: char| ".!?".contains(c)).trim();
    let words: Vec<&str> = s.split_whitespace().collect();
    if s.is_empty() || s.chars().count() > 40 || words.is_empty() || words.len() > 4 {
        return None;
    }
    if s.chars().any(|c| c.is_ascii_digit() || ",;:()[]/\"".contains(c)) {
        return None;
    }
    let first = words[0];
    if NOT_A_NAME.contains(&first.to_lowercase().as_str()) || !first.chars().next().is_some_and(char::is_uppercase) {
        return None;
    }
    Some(words.join(" "))
}

fn tokens(name: &str) -> Vec<String> {
    name.split_whitespace().map(|w| w.to_lowercase()).collect()
}

/// The same person by name: equal, or one is the other's first words ("Maud" and "Maud Pell").
fn same_person(a: &str, b: &str) -> bool {
    let (a, b) = (tokens(a), tokens(b));
    let n = a.len().min(b.len());
    n > 0 && a[..n] == b[..n]
}

/// Every name this library or this session already has: the cast, the player,
/// and every character row of any status (a removed one is not met again).
fn known_names(conn: &Connection, session_id: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = chat::cast_cards(conn, session_id)?.into_iter().map(|c| c.name).collect();
    let v = chat::get_session(conn, session_id)?;
    out.extend(v.pc.map(|p| p.name));
    out.push(v.user_name);
    let mut st = conn.prepare("SELECT name FROM character").map_err(err)?;
    out.extend(st.query_map([], |r| r.get::<_, String>(0)).map_err(err)?.collect::<Result<Vec<_>, _>>().map_err(err)?);
    out.retain(|n| !n.trim().is_empty());
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Met {
    pub id: String,
    pub name: String,
}

/// Save the people this session's story has brought in and canon has recorded
/// (D-294). Quiet: no prompt. A person is kept once, when their name is not
/// already a character, the cast or the player. Only facts said in play
/// count (not ones the player wrote as author), only accepted ones, and
/// Rewind folds a fact back before it is read here. An age is carried only if
/// the body log has one for them (the first age the story told, D-273); with
/// none the roster says "No age stated". They are saved as `pending` parts
/// (F1): deliberately unfinished, they land in the Create parts bin rather
/// than the play roster, and the user finishes or sets them aside from there.
pub fn keep(conn: &Connection, session_id: &str) -> Result<Vec<Met>, String> {
    let mut people: Vec<(String, Vec<String>)> = Vec::new();
    for f in canon::facts(conn, session_id)?.iter().filter(|f| f.kind == "person" && f.state == "accepted" && !f.unsaid && f.source_message_id.is_some()) {
        let Some(name) = clean_name(&f.subject) else { continue };
        let text = f.text.trim().to_string();
        match people.iter_mut().find(|(n, _)| same_person(n, &name)) {
            Some((n, texts)) => {
                if name.split_whitespace().count() > n.split_whitespace().count() {
                    *n = name;
                }
                if !texts.contains(&text) {
                    texts.push(text);
                }
            }
            None => people.push((name, vec![text])),
        }
    }
    if people.is_empty() {
        return Ok(Vec::new());
    }
    let mut known = known_names(conn, session_id)?;
    let title: String = conn.query_row("SELECT title FROM chat_session WHERE id = ?1", params![session_id], |r| r.get(0)).map_err(err)?;
    let state = crate::body::state_of(conn, session_id).ok();
    let mut kept = Vec::new();
    for (name, texts) in people {
        if known.iter().any(|k| same_person(k, &name)) {
            continue;
        }
        let age = state.as_ref().and_then(|s| s.bodies.iter().find(|b| same_person(&b.name, &name)).and_then(|b| b.age));
        let mut f = CharacterFields { name: name.clone(), description: texts.join(" "), ..Default::default() };
        if let Some(y) = age {
            f.details = vec![Detail { id: fields::AGE.into(), label: "Age".into(), value: y.to_string(), ..Default::default() }];
        }
        let id = create::insert_character(conn, &f, "met in play", "pending")?;
        conn.execute(
            "INSERT INTO character_origin (character_id, session_id, session_title, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, session_id, title, now()],
        )
        .map_err(err)?;
        known.push(name.clone());
        kept.push(Met { id, name });
    }
    Ok(kept)
}

/// Whether this is the person's own to age: the story that brought them in
/// was yours, or the card was made in Kyma. An imported card is someone
/// else's, and an edit of its age is recorded as not the author's.
fn by_author(conn: &Connection, character_id: &str) -> Result<bool, String> {
    let root = crate::lineage::Lineage::load(conn)?.root(character_id);
    if crate::library::origin_of(conn, &root).is_some() {
        return Ok(true);
    }
    let format: String = conn.query_row("SELECT source_format FROM character WHERE id = ?1", params![character_id], |r| r.get(0)).map_err(err)?;
    Ok(format == "kyma")
}

#[derive(Debug, Clone, Serialize)]
pub struct AgeEdit {
    /// The version in the roster now.
    pub id: String,
    /// Said to the person when the edit has a reach worth saying.
    pub note: Option<String>,
}

/// Set a character's Age from the roster (D-295). Any character, player's or
/// not. The edit is a new version with the old one kept; sessions already
/// started keep the version they were cast with, so a raise from under 18
/// to 18 or over takes effect from the next session. Who made the edit
/// (the author or not) is recorded on the change.
pub fn set_age(conn: &Connection, character_id: &str, years: u32) -> Result<AgeEdit, String> {
    if years == 0 || years > 100_000 {
        return Err("State the age in years.".into());
    }
    let (name, status): (String, String) = conn
        .query_row("SELECT name, status FROM character WHERE id = ?1", params![character_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(err)?
        .ok_or("Nobody by that id.")?;
    if status != "active" {
        return Err(format!("{name} has a newer version; edit that one."));
    }
    let old = fields::character_age(conn, character_id).years;
    if old == Some(years) {
        return Ok(AgeEdit { id: character_id.to_string(), note: None });
    }
    let open: Option<String> = conn
        .query_row("SELECT id FROM draft WHERE parent_id = ?1 AND status = 'open' LIMIT 1", params![character_id], |r| r.get(0))
        .optional()
        .map_err(err)?;
    if open.is_some() {
        return Err(format!("{name} is open in Create. Save or set aside that edit first."));
    }
    let author = by_author(conn, character_id)?;
    let d = create::draft_from_character(conn, character_id)?;
    let mut f = d.fields.clone();
    f.details.retain(|x| x.id != fields::AGE);
    f.details.insert(0, Detail { id: fields::AGE.into(), label: "Age".into(), value: years.to_string(), ..Default::default() });
    let saved = create::update_draft(conn, &d.id, &f, &d.provenance).and_then(|_| create::save_draft(conn, &d.id));
    let saved = match saved {
        Ok(s) => s,
        Err(e) => {
            let _ = create::abandon_draft(conn, &d.id);
            return Err(e);
        }
    };
    conn.execute(
        "INSERT INTO character_age_change (character_id, from_id, old_age, new_age, by_author, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![saved.id, character_id, old, years, author, now()],
    )
    .map_err(err)?;
    let note = (old.is_some_and(|o| o < fields::ADULT_AGE) && years >= fields::ADULT_AGE).then(|| "Takes effect from your next session.".to_string());
    Ok(AgeEdit { id: saved.id, note })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    fn card(conn: &Connection, name: &str, age: Option<&str>) -> String {
        let mut f = CharacterFields { name: name.into(), description: format!("{name}, as the card says."), ..Default::default() };
        if let Some(a) = age {
            f.details = vec![Detail { id: "age".into(), label: "Age".into(), value: a.into(), ..Default::default() }];
        }
        create::insert_character(conn, &f, "made in Kyma", "active").unwrap()
    }

    /// A session with `Lira` cast and a line each for her and the player; returns its id and the line to cite.
    fn play(conn: &Connection) -> (String, String) {
        play_with(conn).0
    }

    fn play_with(conn: &Connection) -> ((String, String), String) {
        let lira = card(conn, "Lira Vane", Some("30"));
        let s = chat::create_session(conn, std::slice::from_ref(&lira), None, "Kit").unwrap();
        let first = chat::append(conn, &s.id, "pc", None, "I order a coffee.").unwrap();
        let line = chat::append(conn, &s.id, "npc", Some(&lira), "Maud slides it over. She says she has run the counter for years.").unwrap();
        ((s.id, line.id), first.id)
    }

    fn fact(conn: &Connection, sid: &str, line: &str, subject: &str, kind: &str, text: &str, state: &str) {
        canon::add(conn, sid, subject, kind, text, state, "npc", Some(line), None).unwrap();
    }

    #[test]
    fn a_named_person_the_story_brought_in_is_kept_once_as_a_part_with_where_they_were_met() {
        let conn = db();
        let (sid, line) = play(&conn);
        fact(&conn, &sid, &line, "Maud", "person", "Runs the counter at the harbour café.", "accepted");
        fact(&conn, &sid, &line, "Maud", "person", "Has a limp from a fall years ago.", "accepted");
        let kept = keep(&conn, &sid).unwrap();
        assert_eq!(kept.len(), 1);
        // F1: the met-in-play generation is a pending part, not a roster card.
        let parts = crate::library::list_parts(&conn).unwrap();
        let maud = parts.iter().find(|p| p.name == "Maud").unwrap();
        assert_eq!(maud.status, "pending");
        assert_eq!(maud.met_in.as_deref(), Some("Lira Vane"), "the session's title, which is its cast");
        assert!(maud.description.contains("harbour café") && maud.description.contains("limp"));
        assert!(!maud.finished_elsewhere);
        assert_eq!(fields::character_age(&conn, &maud.id).years, None, "no age told, none made up");
        // The roster never sees the part.
        let cards = crate::library::list_cards(&conn).unwrap();
        assert!(cards.iter().all(|c| c.name != "Maud"), "a pending part is not in the roster");
        let lira = cards.iter().find(|c| c.name == "Lira Vane").unwrap();
        assert_eq!((lira.met_in.clone(), lira.age), (None, Some(30)), "a card you made is Mine");
        // A second pass finds her already kept (the part is in the bin).
        assert!(keep(&conn, &sid).unwrap().is_empty());
        assert_eq!(crate::library::list_parts(&conn).unwrap().iter().filter(|p| p.name == "Maud").count(), 1);
    }

    #[test]
    fn only_a_name_said_in_play_and_accepted_is_kept_and_nobody_you_already_have() {
        let conn = db();
        let (sid, line) = play(&conn);
        fact(&conn, &sid, &line, "The barista", "person", "Wears an apron.", "accepted");
        fact(&conn, &sid, &line, "a guard", "person", "Stands at the gate.", "accepted");
        fact(&conn, &sid, &line, "Harrowmere", "place", "A drowned town.", "accepted");
        fact(&conn, &sid, &line, "Orsk", "person", "Waits to be accepted.", "suggested");
        fact(&conn, &sid, &line, "Pell", "person", "Was denied.", "denied");
        fact(&conn, &sid, &line, "Lira", "person", "The cast's own Lira, by her first name.", "accepted");
        fact(&conn, &sid, &line, "Kit", "person", "The player.", "accepted");
        // Written by the player as author, never said in play.
        canon::add(&conn, &sid, "Tamsin", "person", "Set backstage.", "accepted", "gm", None, None).unwrap();
        assert!(keep(&conn, &sid).unwrap().is_empty());
        // Accepting Orsk later keeps him.
        let o = canon::facts(&conn, &sid).unwrap().into_iter().find(|f| f.subject == "Orsk").unwrap();
        canon::set_state(&conn, &o.id, "accepted").unwrap();
        assert_eq!(keep(&conn, &sid).unwrap().iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Orsk"]);
    }

    #[test]
    fn an_age_the_story_told_is_carried_and_a_name_in_another_session_is_not_met_again() {
        let conn = db();
        let (sid, line) = play(&conn);
        fact(&conn, &sid, &line, "Maud Pell", "person", "Runs the counter.", "accepted");
        crate::body::track(&conn, &sid, true).unwrap();
        crate::body::write(&conn, &sid, "engine", None, "", &crate::body::state::Event::Enter { id: "maud".into(), name: "Maud".into(), rig: None }).unwrap();
        crate::body::write(&conn, &sid, "npc", None, "age(Maud, 16)", &crate::body::state::Event::Age { id: "maud".into(), age: Some(16), by: Some("story".into()) }).unwrap();
        keep(&conn, &sid).unwrap();
        let maud = crate::library::list_parts(&conn).unwrap().into_iter().find(|p| p.name == "Maud Pell").unwrap();
        assert_eq!(fields::character_age(&conn, &maud.id).years, Some(16), "the body log's age, whatever name the body was entered under");
        // Another session meets "Maud" again: she is the one already kept (the part).
        let lira = crate::library::list_cards(&conn).unwrap().into_iter().find(|c| c.name == "Lira Vane").unwrap().id;
        let s2 = chat::create_session(&conn, &[lira], None, "Kit").unwrap();
        let l2 = chat::append(&conn, &s2.id, "npc", None, "Maud again.").unwrap();
        fact(&conn, &s2.id, &l2.id, "Maud", "person", "Back at the counter.", "accepted");
        assert!(keep(&conn, &s2.id).unwrap().is_empty());
    }

    #[test]
    fn rewind_takes_the_person_back_before_they_are_kept() {
        let conn = db();
        let ((sid, line), first) = play_with(&conn);
        fact(&conn, &sid, &line, "Maud", "person", "Runs the counter.", "accepted");
        chat::rewind_to(&conn, &sid, &first).unwrap();
        assert!(keep(&conn, &sid).unwrap().is_empty());
    }

    #[test]
    fn a_roster_age_edit_is_a_new_version_that_a_running_session_does_not_see() {
        let conn = db();
        let (sid, line) = play(&conn);
        fact(&conn, &sid, &line, "Maud", "person", "Runs the counter.", "accepted");
        crate::body::track(&conn, &sid, true).unwrap();
        crate::body::write(&conn, &sid, "engine", None, "", &crate::body::state::Event::Enter { id: "maud".into(), name: "Maud".into(), rig: None }).unwrap();
        crate::body::write(&conn, &sid, "npc", None, "age(Maud, 16)", &crate::body::state::Event::Age { id: "maud".into(), age: Some(16), by: Some("story".into()) }).unwrap();
        let m = keep(&conn, &sid).unwrap().remove(0);
        // A session that casts the binned part at 16 starts before she is finished.
        let before = chat::create_session(&conn, std::slice::from_ref(&m.id), None, "Kit").unwrap();
        // Finish the part: a draft parented at the pending row, saved to an active head.
        let d = create::draft_from_character(&conn, &m.id).unwrap();
        let grad = create::save_draft(&conn, &d.id).unwrap();
        // The graduated head is in the roster; the met line survives graduation.
        let cards = crate::library::list_cards(&conn).unwrap();
        let maud: Vec<_> = cards.iter().filter(|c| c.name == "Maud").collect();
        assert_eq!((maud.len(), maud[0].id.as_str()), (1, grad.id.as_str()), "one Maud in the roster, the graduated head");
        assert_eq!(maud[0].met_in.as_deref(), Some("Lira Vane"), "the met line survives graduation");
        // Now the roster age edit: a new version at 24.
        let edit = set_age(&conn, &grad.id, 24).unwrap();
        assert_ne!(edit.id, grad.id, "a new version");
        assert_eq!(edit.note.as_deref(), Some("Takes effect from your next session."));
        let cards = crate::library::list_cards(&conn).unwrap();
        let maud: Vec<_> = cards.iter().filter(|c| c.name == "Maud").collect();
        assert_eq!((maud.len(), maud[0].id.as_str(), maud[0].age), (1, edit.id.as_str(), Some(24)), "one Maud in the roster, at 24");
        // The session that started before still has the version it was cast with (the binned part, at 16).
        let cast = chat::cast_cards(&conn, &before.id).unwrap();
        assert_eq!(cast[0].id, m.id);
        assert_eq!(fields::character_age(&conn, &cast[0].id).years, Some(16));
        // A session started after plays her at 24.
        let after = chat::create_session(&conn, std::slice::from_ref(&edit.id), None, "Kit").unwrap();
        assert_eq!(fields::character_age(&conn, &chat::cast_cards(&conn, &after.id).unwrap()[0].id).years, Some(24));
        // The change is on record; it was the author's story.
        let (old, new, author): (Option<u32>, u32, bool) = conn
            .query_row("SELECT old_age, new_age, by_author FROM character_age_change WHERE character_id = ?1", params![edit.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!((old, new, author), (Some(16), 24, true));
        // Editing the same age again is nothing; no age and no raise has no note.
        assert!(set_age(&conn, &edit.id, 24).unwrap().note.is_none());
        assert_eq!(set_age(&conn, &edit.id, 30).unwrap().note, None);
    }

    #[test]
    fn a_pending_part_cannot_be_cast_from_the_roster_but_a_session_that_cast_it_still_plays() {
        let conn = db();
        let (sid, line) = play(&conn);
        fact(&conn, &sid, &line, "Maud", "person", "Runs the counter.", "accepted");
        let m = keep(&conn, &sid).unwrap().remove(0);
        // Roster-driven casting never sees the part: list_cards hides it.
        assert!(crate::library::list_cards(&conn).unwrap().iter().all(|c| c.id != m.id));
        // But a session cast with the part's id directly still resolves and plays.
        let s = chat::create_session(&conn, std::slice::from_ref(&m.id), None, "Kit").unwrap();
        let cast = chat::cast_cards(&conn, &s.id).unwrap();
        assert_eq!(cast[0].id, m.id, "the session resolves the binned part by id");
        let l = chat::append(&conn, &s.id, "npc", Some(&m.id), "Maud slides the coffee over.").unwrap();
        assert_eq!(l.character_id.as_deref(), Some(m.id.as_str()), "the line is attributed to the part");
    }

    #[test]
    fn the_rosters_met_row_survives_iff_an_adopted_child_resolves_it() {
        let conn = db();
        let (sid, line) = play(&conn);
        fact(&conn, &sid, &line, "Maud", "person", "Runs the counter.", "accepted");
        let m = keep(&conn, &sid).unwrap().remove(0);
        // No adopted child: the binned root is not in the roster, so the Met
        // filter row has nothing to count for her.
        assert!(crate::library::list_cards(&conn).unwrap().iter().all(|c| c.name != "Maud"));
        // Adopt her: an active child of the binned root resolves met_in through
        // the root's origin row, so the Met row survives with the adopted child.
        let d = create::draft_from_character(&conn, &m.id).unwrap();
        let mut f = d.fields.clone();
        f.details.retain(|x| x.id != fields::AGE);
        f.details.insert(0, Detail { id: fields::AGE.into(), label: "Age".into(), value: "30".into(), ..Default::default() });
        create::update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
        let child = create::save_draft(&conn, &d.id).unwrap();
        let maud = crate::library::list_cards(&conn).unwrap().into_iter().find(|c| c.id == child.id).unwrap();
        assert_eq!(maud.met_in.as_deref(), Some("Lira Vane"), "the adopted child resolves the met line");
    }

    #[test]
    fn anyone_can_set_an_age_on_any_character_and_an_imported_card_is_recorded_as_not_the_authors() {
        let conn = db();
        let text = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Bram", "description": "A sailor."}}).to_string();
        let parsed = crate::library::parse_card(text.clone(), "json", "Bram.json".into(), text.into_bytes(), None).unwrap();
        let bram = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
        assert_eq!(crate::library::list_cards(&conn).unwrap()[0].age, None, "an imported card with no age says so");
        let e = set_age(&conn, &bram, 40).unwrap();
        assert!(e.note.is_none(), "no age before: nothing to raise from");
        let by: bool = conn.query_row("SELECT by_author FROM character_age_change WHERE character_id = ?1", params![e.id], |r| r.get(0)).unwrap();
        assert!(!by);
        // The old version is kept, with no age; the imported card's bytes were never touched.
        let old: String = conn.query_row("SELECT status FROM character WHERE id = ?1", params![bram], |r| r.get(0)).unwrap();
        assert_eq!(old, "superseded");
        assert!(set_age(&conn, &bram, 41).is_err(), "the old version is not edited");
        assert!(set_age(&conn, &e.id, 0).is_err());
    }

    #[test]
    fn names_are_names_not_descriptions() {
        for ok in ["Maud", "Maud Pell", "Old Jorun", "Captain Ines Vale."] {
            assert!(clean_name(ok).is_some(), "{ok}");
        }
        for no in ["the barista", "A guard", "her mother", "someone", "maud", "Maud (the barista)", "Room 12", "Maud, the barista", "One Two Three Four Five", ""] {
            assert!(clean_name(no).is_none(), "{no}");
        }
        assert!(same_person("Maud", "Maud Pell") && same_person("maud pell", "Maud"));
        assert!(!same_person("Maud", "Maude") && !same_person("Pell Maud", "Maud"));
    }
}
