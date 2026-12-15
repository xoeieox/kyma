//! Combat as a loaded mod (D-176): how its log lines reach the model, and
//! the fight's hold on the turn. It takes no claims; a fight's moves go
//! through its own rounds, not the commit gate.

use serde_json::Value;

use crate::chat::ChatMessage;
use crate::engine::fields::FieldDef;
use crate::gate::{Heard, Mod};
use crate::kinds::{Facet, Section};
use crate::schema::{Do, Schema, Step};

use super::{model_line, of, parse_drafts, state_of, told, turn_frame, CombatSheet, CORE, SLOT};

pub struct Combat;
pub static COMBAT: Combat = Combat;

/// Combat's tables: character sheets, monsters and the mechanics overlay
/// (steps 17 to 19 and the monster half of 30 in the old single history).
pub static SCHEMA: Schema = Schema {
    owner: "combat",
    steps: &[
        Step { legacy: 17, does: Do::Sql("CREATE TABLE IF NOT EXISTS character_combat (character_id TEXT PRIMARY KEY, sheet TEXT NOT NULL);") },
        Step {
            legacy: 18,
            does: Do::Sql(
                "CREATE TABLE IF NOT EXISTS monster (
                id TEXT PRIMARY KEY, session_id TEXT, name TEXT NOT NULL, note TEXT NOT NULL DEFAULT '',
                sheet TEXT NOT NULL, saved INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL
             );",
            ),
        },
        // Mechanics are an overlay per character and pack; the card never changes.
        // `source`: kyma (read from the card, accepted), desk (you wrote or edited it).
        Step {
            legacy: 19,
            does: Do::Sql(
                "CREATE TABLE IF NOT EXISTS mechanics_overlay (
                character_id TEXT NOT NULL, pack TEXT NOT NULL, sheet TEXT NOT NULL,
                source TEXT NOT NULL, why TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL,
                PRIMARY KEY (character_id, pack)
             );
             INSERT OR IGNORE INTO mechanics_overlay (character_id, pack, sheet, source, updated_at)
                SELECT character_id, 'd20', sheet, 'desk', datetime('now') FROM character_combat;",
            ),
        },
        // Instances carry their kind (monster kinds r3, Erah 10-22).
        Step { legacy: 30, does: Do::Run(monster_kind_v30) },
    ],
};

fn monster_kind_v30(conn: &rusqlite::Connection) -> Result<(), String> {
    let has_kind: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('monster') WHERE name = 'kind_id'", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    if has_kind == 0 {
        conn.execute_batch("ALTER TABLE monster ADD COLUMN kind_id TEXT;").map_err(|e| e.to_string())?;
    }
    Ok(())
}

impl Mod for Combat {
    fn id(&self) -> &'static str {
        "combat"
    }
    fn needs(&self) -> &'static [&'static str] {
        &["dice"]
    }
    fn schema(&self) -> Option<&'static Schema> {
        Some(&SCHEMA)
    }
    fn log_kind(&self) -> Option<&'static str> {
        Some("combat")
    }
    /// A settled event is told in words; declarations and hand-overs aren't.
    fn heard(&self, m: &ChatMessage) -> Heard {
        match of(m) {
            Some(l) if told(&l.event) => Heard::Told(model_line(&l)),
            Some(_) => Heard::Untold,
            None => Heard::Unread,
        }
    }
    fn turn_note(&self, history: &[ChatMessage]) -> Option<String> {
        turn_frame(history)
    }
    fn holds_turns(&self, history: &[ChatMessage]) -> bool {
        state_of(history).active
    }
    /// Combat's slot on a monster kind: `core` is its own stat block. A pack
    /// on combat adds its own section beside it (checked by the pack).
    fn facet(&self) -> Option<Facet> {
        let num = |id: &str, label: &str, help: &str| FieldDef { id: id.into(), label: label.into(), kind: "number".into(), help: Some(help.into()), ..Default::default() };
        Some(Facet {
            slot: SLOT,
            label: "Combat",
            sections: vec![Section {
                id: CORE,
                label: "Stat block",
                help: "HP, AC, initiative and one or two attacks, for Kyma's own d20 rules.",
                fields: vec![num("hp", "HP", "3 to 60 for most"), num("ac", "AC", "9 to 18"), num("init", "Initiative", "-2 to +4, from agility")],
                ask: CORE_ASK.into(),
                drafted: true,
            }],
        })
    }
    /// A `core` section, whole or only the fields a variant changes: read
    /// over the defaults, tidied as every sheet is, and given back with only
    /// the fields it had. Other sections belong to packs and are kept as written.
    fn check_facet(&self, section: &str, v: &Value) -> Result<Value, String> {
        if section != CORE {
            return Ok(v.clone());
        }
        let Some(given) = v.as_object() else { return Err("a stat block is a set of fields".into()) };
        let base = serde_json::to_value(CombatSheet::default()).map_err(|e| e.to_string())?;
        let sheet: CombatSheet = serde_json::from_value(crate::kinds::fold(&base, v)).map_err(|e| format!("not a stat block ({e})"))?;
        let tidy = serde_json::to_value(sheet.tidy()).map_err(|e| e.to_string())?;
        Ok(Value::Object(given.keys().filter_map(|k| tidy.get(k).map(|x| (k.clone(), x.clone()))).collect()))
    }
    fn read_facet(&self, section: &str, reply: &str) -> Option<Value> {
        if section != CORE {
            return None;
        }
        parse_drafts(reply).into_iter().next().and_then(|d| serde_json::to_value(d.sheet).ok())
    }
}

/// What Kyma is asked to draft a kind's stat block from its words.
const CORE_ASK: &str = "You write the stat block for one kind of monster in a small d20 roleplay fight, from what the author says it is. Give: hp (3 to 60), ac (9 to 18), init (initiative bonus from agility, -2 to +4: a nimble thing +3, a lumbering brute -1), and actions (1 or 2, each {name, bonus (-1 to 6), amount (average damage, 1 to 12), dice (damage dice such as \"1d6+1\"), reach: engaged, near or far, and optionally effect: {name, chance (10 to 50), extra (1 to 6)} for a poison, burn or similar}). Fit the numbers to what it is: a rat is weak, a troll is not. Keep anything it already has that fits. Reply with one JSON object {\"name\", \"hp\", \"ac\", \"init\", \"actions\"} and nothing else.";

#[cfg(test)]
mod facet_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn combat_checks_its_slot_and_leaves_a_packs_section_alone() {
        let mods: &[&dyn Mod] = &[&COMBAT];
        let k = crate::kinds::Kind {
            name: "Dire wolf".into(),
            facets: json!({"combat": {"core": {"hp": 9000}, "wwn": {"hd": 4}}, "body": {"rig": "quadruped"}}),
            ..Default::default()
        };
        let c = crate::kinds::checked(mods, &k).unwrap();
        assert_eq!(c.facets["combat"]["core"], json!({"hp": 200}), "clamped as every sheet is, and only the field the variant set");
        assert_eq!(c.facets["combat"]["wwn"], json!({"hd": 4}));
        assert_eq!(c.facets["body"], json!({"rig": "quadruped"}), "a slot no loaded mod reads is kept");
        let bad = crate::kinds::Kind { facets: json!({"combat": {"core": {"hp": "lots"}}}), ..k };
        assert!(crate::kinds::checked(mods, &bad).unwrap_err().contains("Stat block"));
    }

    #[test]
    fn a_stat_block_is_drafted_from_the_kinds_words() {
        let mods: &[&dyn Mod] = &[&COMBAT];
        let k = crate::kinds::Kind { name: "Bog troll".into(), words: crate::kinds::Words { what: "A slow, huge troll.".into(), ..Default::default() }, ..Default::default() };
        let (system, about) = crate::kinds::draft_ask(mods, &k, "combat", "core").unwrap();
        assert!(system.contains("stat block") && about.contains("A slow, huge troll."));
        let v = crate::kinds::draft_read(mods, "combat", "core", "```json\n{\"name\":\"Bog troll\",\"hp\":40,\"ac\":13,\"init\":-1,\"actions\":[{\"name\":\"Club\",\"bonus\":4,\"damage\":8,\"dice\":\"2d6+1\"}]}\n```").unwrap();
        assert_eq!((v["hp"].as_i64(), v["actions"][0]["name"].as_str()), (Some(40), Some("Club")));
        assert!(crate::kinds::draft_read(mods, "combat", "core", "no idea").is_err());
        assert!(crate::kinds::draft_ask(mods, &k, "body", "rig").is_none(), "no loaded mod drafts that");
    }
}

/// A kind's stat block drafted by a real model (KYMA_LIVE_BASE_URL), from its words.
#[cfg(test)]
mod live {
    use super::*;

    #[tokio::test]
    #[ignore]
    async fn live_kind_draft() {
        let cfg = crate::llm::LlmConfig {
            api_key: String::new(),
            model: std::env::var("KYMA_LIVE_MODEL").unwrap_or_else(|_| "claude-sonnet-5-5".into()),
            max_tokens: 1500,
            context_window: None,
            provider: crate::llm::Provider::OpenaiCompatible,
            base_url: std::env::var("KYMA_LIVE_BASE_URL").expect("KYMA_LIVE_BASE_URL"),
            connect_timeout_secs: 10,
            request_timeout_secs: 300,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        };
        let mods: &[&dyn Mod] = &[&COMBAT];
        for (name, what, behaves) in [
            ("Harbour rat", "A rat the size of a cat, from the fish docks.", "Darts in, bites ankles, flees when hurt."),
            ("Bog troll", "A huge, slow troll that sleeps under peat.", "Swings a log club; regrows if not burned."),
        ] {
            let k = crate::kinds::Kind { name: name.into(), words: crate::kinds::Words { what: what.into(), behaves: behaves.into(), ..Default::default() }, ..Default::default() };
            let (system, about) = crate::kinds::draft_ask(mods, &k, "combat", "core").unwrap();
            let reply = crate::llm::call(&reqwest::Client::new(), &cfg, &system, vec![crate::llm::anthropic::ApiMessage { role: "user".into(), content: about }]).await.unwrap();
            println!("{name}: {}", crate::kinds::draft_read(mods, "combat", "core", &reply).map(|v| v.to_string()).unwrap_or_else(|e| e));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::chat::{append, card, create_session, history_messages, list_sessions, messages};
    use crate::llm::prompts::ChatKnobs;
    use crate::library;
    use rusqlite::Connection;

    const MODS: &[&dyn crate::gate::Mod] = &[&super::COMBAT];

    fn knobs() -> ChatKnobs {
        ChatKnobs { history_entries: 20, char_budget: 24_000, thoughts: Default::default() }
    }

    fn db_with(cards: &[&str]) -> (Connection, Vec<String>) {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let parsed = cards.iter().enumerate().map(|(i, json)| library::parse_card(json.to_string(), "json", format!("c{i}.json"), json.as_bytes().to_vec(), None).unwrap()).collect();
        let res = library::import_parsed(&conn, parsed, None).unwrap();
        (conn, res.added.into_iter().map(|r| r.id).collect())
    }

    fn card_json(name: &str) -> String {
        serde_json::json!({ "spec": "chara_card_v2", "spec_version": "2.0", "data": { "name": name, "description": "{{char}} keeps the lighthouse.", "first_mes": "Hello, {{user}}." } }).to_string()
    }

    #[test]
    fn a_fight_lives_in_the_log_and_folds_back_when_a_line_is_hidden() {
        use crate::combat::{self as enc, Event, Side, Zone};
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let s = create_session(&conn, &ids, None, "Kit").unwrap();
        assert_eq!(enc::sheet_of(&conn, &ids[0]).unwrap(), enc::CombatSheet::default());
        let sheet = enc::set_sheet(&conn, &ids[0], enc::CombatSheet { hp: 99999, ac: 12, init: 0, actions: vec![] }).unwrap();
        assert_eq!(sheet.hp, 200);
        let mk = |id: &str, side| enc::Entrant { id: id.into(), name: id.into(), side, sheet: enc::sheet_of(&conn, &ids[0]).unwrap(), zone: Zone::Near, initiative: if id == "m" { 20 } else { 5 }, note: String::new(), kyma: false, kind_id: None, hp: None };
        enc::log(&conn, &s.id, None, Event::Start { dm: false, entrants: vec![mk("m", Side::Party), mk("orc", Side::Opposition)] }).unwrap();
        let st = enc::state_of(&messages(&conn, &s.id).unwrap());
        let ev = enc::resolve(&st, &s.id, 1, "m", "Strike", "orc", 0, "").unwrap();
        let line = enc::log(&conn, &s.id, Some("m"), ev).unwrap();
        let h = messages(&conn, &s.id).unwrap();
        assert!(enc::model_line(&enc::of(&line).unwrap()).contains("m uses Strike on orc"));
        assert_eq!(enc::dice_used(&h), 2);
        assert!(!list_sessions(&conn).unwrap()[0].last_line.contains("event"), "combat lines never show as the preview");
    }

    #[test]
    fn a_reply_in_a_fight_voices_what_was_settled_and_stops_at_the_next_turn() {
        use crate::combat::{self as enc, Event, Side, Zone};
        let (conn, ids) = db_with(&[&card_json("Mara")]);
        let s = create_session(&conn, &ids, None, "Kit").unwrap();
        let cast = vec![card(&conn, &ids[0]).unwrap().unwrap()];
        let last = |conn: &Connection| history_messages(&cast, &cast[0], "Kit", &messages(conn, &s.id).unwrap(), &knobs(), 1000, MODS).last().unwrap().content.clone();
        assert!(!last(&conn).contains("referee"), "no fight, no frame");
        // The hobgoblin is fastest; Mara (the cast) goes next.
        let mk = |id: &str, name: &str, side, init| enc::Entrant { id: id.into(), name: name.into(), side, sheet: enc::CombatSheet::default(), zone: Zone::Near, initiative: init, note: String::new(), kyma: false, kind_id: None, hp: None };
        enc::log(&conn, &s.id, None, Event::Start { dm: true, entrants: vec![mk(&ids[0], "Mara", Side::Party, 5), mk("hob", "Hobgoblin", Side::Opposition, 20)] }).unwrap();
        let after_start = last(&conn);
        assert!(after_start.contains("1. Combat begins") && after_start.contains("What comes next in the fight (round 1) has not happened yet"), "{after_start}");
        let st = enc::state_of(&messages(&conn, &s.id).unwrap());
        let ev = enc::resolve(&st, &s.id, 1, "hob", "Strike", &ids[0], 0, "").unwrap();
        enc::log(&conn, &s.id, Some("hob"), ev).unwrap();
        let after_hit = last(&conn);
        assert!(after_hit.contains("2. Hobgoblin uses Strike on Mara") && after_hit.contains("nobody attacks"), "{after_hit}");
        // Once the cast has voiced it, the frame is spent.
        append(&conn, &s.id, "npc", Some(&ids[0]), "Mara staggers back.").unwrap();
        let spent = last(&conn);
        assert!(spent.contains("(nothing yet)") && !spent.contains("Hobgoblin uses"), "while the fight runs, the frame stays, with nothing new to voice: {spent}");
        enc::log(&conn, &s.id, None, Event::End { reason: "they fled".into() }).unwrap();
        let ended = last(&conn);
        assert!(ended.contains("1. The fight is over: they fled.") && ended.contains("no new blows land"), "{ended}");
    }
}
