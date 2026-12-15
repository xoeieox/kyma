//! `PSYCHOLOGY`, the psychology mod's `gate::Mod` (split S7): it takes no
//! claims. It gives the engine speaker weights (who a line stirs, from the
//! cast's readings, sharpened by a scene's pressure) and the catalog scenes
//! are written against, and it carries the archetypes pack.

use crate::schema::{Do, Schema, Step};
use rusqlite::Connection;

use crate::chat::{ChatMessage, Stir, Weigher};
use crate::gate::Mod;
use crate::library::CardView;
use crate::packs::{Found, Manifest, Taken};

use super::archetypes::perception::{self, Mind};
use super::readings;
use super::scenes::{pressed_minds, CATALOG};

pub struct Psychology;
pub static PSYCHOLOGY: Psychology = Psychology;

/// The cast's readings as perception sees them. Cards with no reading are
/// left out, so they're never "stirred" and keep the responder rule.
pub fn minds_of(conn: &Connection, cast: &[CardView]) -> Vec<Mind> {
    cast.iter().filter_map(|c| readings::get_reading(conn, &c.id).ok().flatten()).map(|r| readings::mind_of(&r)).collect()
}

/// Minds as speaker weights.
pub struct Minds(pub Vec<Mind>);

impl Weigher for Minds {
    fn stir(&self, character_id: &str, line: &str) -> Option<Stir> {
        self.0.iter().find(|m| m.id == character_id).map(|m| {
            let a = perception::activation(m, line);
            Stir { score: a.score, stirred_by: a.stirred_by }
        })
    }
}

/// The psychology mod's tables: readings and their queue (steps 7 and 8 in
/// the old single history).
pub static SCHEMA: Schema = Schema {
    owner: "psychology",
    steps: &[Step { legacy: 7, does: Do::Sql(super::readings::READINGS_SCHEMA) }, Step { legacy: 8, does: Do::Sql(super::readings::READINGS_SCHEMA_V8) }],
};

impl Mod for Psychology {
    fn id(&self) -> &'static str {
        "psychology"
    }
    fn schema(&self) -> Option<&'static Schema> {
        Some(&SCHEMA)
    }
    /// Its slot on a species: the psychology rows (D-298).
    fn facet(&self) -> Option<crate::kinds::Facet> {
        Some(super::species::facet())
    }
    fn check_facet(&self, section: &str, v: &serde_json::Value) -> Result<serde_json::Value, String> {
        super::species::check_section(section, v)
    }
    fn builtin_packs(&self) -> Vec<Found> {
        let m = Manifest { name: "archetypes".into(), version: "1".into(), for_mod: Some("psychology".into()), provenance: "Archetypes pack (data/archetypes, Apache-2.0)".into(), ..Default::default() };
        vec![Found::builtin(m, true, &[])]
    }
    /// The archetypes pack is compiled in and read by the mod's own loader.
    fn take_packs(&self, packs: &[&Found], _gated_on: bool) -> Taken {
        Taken { loaded: packs.iter().filter(|f| f.origin == crate::packs::Origin::Builtin).map(|f| f.name().to_string()).collect(), ..Default::default() }
    }
    /// Who a line stirs: the cast's minds, pressed by the scene's situations
    /// as its clock runs (S5). None when nobody here has a reading.
    fn speaker_weights(&self, conn: &Connection, session_id: &str, cast: &[CardView], history: &[ChatMessage]) -> Option<Box<dyn Weigher>> {
        let minds = minds_of(conn, cast);
        if minds.is_empty() {
            return None;
        }
        let minds = match crate::scenes::of_session(conn, session_id) {
            Some(s) => {
                let now = crate::scenes::now_of(&s, history, Some(&CATALOG));
                log::debug!("[scene] {} after turn {}, pressure {:.3}", s.title, now.turn, now.pressure);
                pressed_minds(&minds, &s, now.pressure)
            }
            None => minds,
        };
        Some(Box::new(Minds(minds)))
    }
    fn scene_catalog(&self) -> Option<&'static dyn crate::scenes::Catalog> {
        Some(&CATALOG)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{pick_next, WhoNext};

    fn card(conn: &Connection, name: &str) -> String {
        let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": name, "description": ""}}).to_string();
        let parsed = crate::library::parse_card(json.clone(), "json", format!("{name}.json"), json.into_bytes(), None).unwrap();
        crate::library::import_parsed(conn, vec![parsed], None).unwrap().added[0].id.clone()
    }

    #[test]
    fn the_room_picks_whoever_the_line_stirs() {
        use perception::Cue;
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let ids: Vec<String> = ["Mara Vell", "Bram", "Wick"].iter().map(|n| card(&conn, n)).collect();
        let cast: Vec<CardView> = ids.iter().map(|i| crate::chat::card(&conn, i).unwrap().unwrap()).collect();
        let cue = |p: &str, w: f64, t: &str| Cue { primitive_id: p.into(), weight: w, text: t.into() };
        // Bram fears deep water; Mara keeps the lighthouse log. Wick has no reading.
        let minds = Minds(vec![
            Mind { id: ids[0].clone(), primary: vec![cue("memory-based-processing", 0.4, "Keeps the lighthouse logbook, every ship and storm")], shadow: vec![] },
            Mind { id: ids[1].clone(), primary: vec![], shadow: vec![cue("fragmentation", 0.2, "When he has to face deep water")] },
        ]);
        let said = |who: &str, kind: &str, text: &str| ChatMessage {
            id: text.into(), seq: 1, kind: kind.into(), character_id: (kind == "npc").then(|| who.to_string()),
            content: text.into(), created_at: "t".into(), event_seq: None, edited: false, beat: None, test: false, turn: None,
        };
        let hist = vec![said(&ids[0], "npc", "The lamp needs oil.")];
        let pick = |text: &str, h: &[ChatMessage], rule| pick_next(&cast, None, text, h, Some(&minds), rule).unwrap();

        // Mara spoke last, but the line is about deep water: Bram cuts in.
        let p = pick("The deep water scares me tonight.", &hist, WhoNext::Room);
        assert_eq!((p.card.name.as_str(), p.how), ("Bram", "stirred"));
        assert_eq!(p.stirred_by, ["fragmentation"]);
        // With the old rule, the last speaker answers.
        assert_eq!(pick("The deep water scares me tonight.", &hist, WhoNext::Last).card.name, "Mara Vell");
        // Nothing stirs anyone: the last speaker answers.
        assert_eq!(pick("and then?", &hist, WhoNext::Room).how, "last");
        // Naming still wins over stirring.
        assert_eq!(pick("Wick, the deep water scares me.", &hist, WhoNext::Room).card.name, "Wick");
        // Out of character goes to whoever spoke last.
        assert_eq!(pick("((deep water, faster pacing))", &hist, WhoNext::Room).how, "last");

        // "Go on" after a reply: the room reacts to it, and its speaker
        // isn't scored. Bram talked about the logbook; Mara cares.
        let hist = vec![said(&ids[1], "npc", "Who even reads that logbook of ships?")];
        let p = pick("", &hist, WhoNext::Room);
        assert_eq!((p.card.name.as_str(), p.how), ("Mara Vell", "stirred"));
        // Nobody stirred by Bram's line: Bram goes on.
        let hist = vec![said(&ids[1], "npc", "Mm.")];
        assert_eq!(pick("", &hist, WhoNext::Room).card.name, "Bram");
    }

    #[test]
    fn no_readings_no_weights() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let id = card(&conn, "Hal");
        let cast = vec![crate::chat::card(&conn, &id).unwrap().unwrap()];
        assert!(PSYCHOLOGY.speaker_weights(&conn, "s", &cast, &[]).is_none());
    }
}
