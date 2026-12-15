//! A creature that speaks or is named becomes a character (D-222, D-296,
//! D-298). The kind stays what it was; the character is a new, thin card made
//! from the kind's words that records which kind it came from, so a species'
//! life cycle, adult age and psychology rows still apply to it.
//!
//! A mindless species names nothing by being named: a pet rock stays a
//! monster until it speaks (D-294). A sentient species becomes a character as
//! soon as one of it is named. Either way the same name makes one character
//! (a second mention finds it). The character has no stated age until the
//! player or the story states one (D-275: prose ages are for characters met in
//! play); its kind's age floor holds from the first line (D-188).

use rusqlite::Connection;

use crate::app::create::{self, CharacterFields, Provenance};
use crate::kinds;

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Became {
    pub character_id: String,
    pub name: String,
    /// False when this name already had a character of this kind.
    pub made: bool,
}

/// The card a creature of this kind starts as: its words, nothing invented.
fn fields_for(k: &kinds::Kind, name: &str) -> CharacterFields {
    let w = &k.words;
    let join = |parts: &[&str]| parts.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    CharacterFields {
        name: name.trim().to_string(),
        description: join(&[&format!("A {}.", k.name.trim()), &w.what, &w.looks]),
        personality: w.behaves.trim().to_string(),
        tags: vec![k.name.trim().to_string()],
        ..Default::default()
    }
}

/// Make the character for a named or speaking instance of a kind, or find the
/// one already made. `speaks`: it has said something (a mindless kind needs
/// that); `met_in`: the session it was met in. None when nothing becomes a
/// character yet.
pub fn become_character(conn: &Connection, kind_id: &str, name: &str, speaks: bool, met_in: Option<&str>) -> Result<Option<Became>, String> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(None);
    }
    let k = kinds::resolved(conn, kind_id)?;
    if let Some(id) = kinds::character_named(conn, kind_id, name) {
        return Ok(Some(Became { character_id: id, name: name.to_string(), made: false }));
    }
    if k.mindless && !speaks {
        return Ok(None);
    }
    let f = fields_for(&k, name);
    let card = create::fresh_card(&f);
    let id = create::insert_version(conn, &card, None, "met in play", "active")?;
    create::write_sidecar(conn, &id, &f, &None, &Provenance::new())?;
    kinds::record_kind(conn, &id, kind_id, met_in)?;
    Ok(Some(Became { character_id: id, name: name.to_string(), made: true }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::{Kind, Life, Stage, Words};

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    fn chicken(conn: &Connection, mindless: bool) -> Kind {
        kinds::save(conn, &Kind { name: "Chicken".into(), words: Words { what: "A farmyard bird.".into(), behaves: "Pecks, panics.".into(), ..Default::default() }, mindless, ..Default::default() }).unwrap()
    }

    #[test]
    fn a_name_alone_changes_nothing_for_a_mindless_kind_but_speech_does() {
        let conn = db();
        let k = chicken(&conn, true);
        assert_eq!(become_character(&conn, &k.id, "Henrietta", false, None).unwrap(), None);
        let b = become_character(&conn, &k.id, "Henrietta", true, Some("s1")).unwrap().unwrap();
        assert!(b.made);
        assert_eq!(kinds::character_kind(&conn, &b.character_id), Some(k.id.clone()), "the character records its kind (D-222)");
        let again = become_character(&conn, &k.id, "henrietta", false, None).unwrap().unwrap();
        assert!(!again.made && again.character_id == b.character_id, "the same name finds the same character");
        let card = crate::chat::card(&conn, &b.character_id).unwrap().unwrap();
        assert!(card.description.contains("A Chicken.") && card.description.contains("farmyard bird"));
        assert_eq!(card.personality, "Pecks, panics.");
        assert!(crate::engine::fields::character_age(&conn, &b.character_id).years.is_none(), "no age is made up");
    }

    #[test]
    fn a_sentient_kind_becomes_a_character_when_named() {
        let conn = db();
        let k = chicken(&conn, false);
        assert!(become_character(&conn, &k.id, "Henrietta", false, None).unwrap().is_some());
        assert!(become_character(&conn, &k.id, "  ", true, None).unwrap().is_none(), "a nameless one is not a character");
    }

    #[test]
    fn the_prompt_says_what_kind_and_what_stage_for_that_kind() {
        let conn = db();
        let elf = kinds::save(
            &conn,
            &Kind {
                name: "Elf".into(),
                mindless: false,
                life: Life {
                    lifespan: Some(900),
                    stages: vec![
                        Stage { name: "youth".into(), from_years: 0, to_years: Some(100), behavior_note: "restless".into() },
                        Stage { name: "prime".into(), from_years: 100, to_years: Some(600), behavior_note: "lively and eloquent.".into() },
                    ],
                    phases: vec![],
                },
                ..Default::default()
            },
        )
        .unwrap();
        let b = become_character(&conn, &elf.id, "Aelith", false, None).unwrap().unwrap();
        assert_eq!(kinds::species_line(&conn, &b.character_id), "an Elf", "no age stated: just the kind");
        crate::engine::fields::set_details(&conn, &b.character_id, &[crate::engine::fields::Detail { id: crate::engine::fields::AGE.into(), label: "Age".into(), value: "300".into(), ..Default::default() }]).unwrap();
        assert_eq!(kinds::species_line(&conn, &b.character_id), "300, an Elf (prime): lively and eloquent");
        let card = crate::chat::card(&conn, &b.character_id).unwrap().unwrap();
        assert!(crate::chat::character_block_for_test(&card).contains("Aelith is 300, an Elf (prime)"));
    }
}
