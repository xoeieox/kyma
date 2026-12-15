//! Encounter commands (D-062): the host's side of a fight. The fight itself
//! runs in the combat mod (`mods/combat/fight.rs`); these wrap it for the
//! screen and hand it the mods on its extension points (`mods::FIGHT`).

use serde::Serialize;

use crate::chat;
use crate::combat::fight::{self, hand, view_of, PLAYER, EncounterView, MonsterIn, Resolved, Said};
use crate::db::DbState;
use crate::encounter::{self, Action, CombatSheet, Event, Zone};
use crate::library::LibraryState;
use crate::llm::anthropic::ApiMessage;
use crate::llm::config::Lane;
use crate::llm::LlmState;
use crate::mods::FIGHT;
use crate::play::lane_cfg;

#[tauri::command]
pub fn encounter_get(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<EncounterView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    view_of(&conn, &session_id)
}

#[tauri::command]
pub fn encounter_start(session_id: String, monsters: Vec<MonsterIn>, dm: Option<bool>, lib: tauri::State<'_, LibraryState>) -> Result<EncounterView, String> {
    fight::start(session_id, monsters, dm, &lib, FIGHT)
}

#[tauri::command]
pub async fn encounter_declare(session_id: String, lib: tauri::State<'_, LibraryState>, llm: tauri::State<'_, LlmState>) -> Result<EncounterView, String> {
    fight::declare_round(session_id, &lib, &llm, FIGHT).await
}

#[tauri::command]
pub async fn encounter_say(
    session_id: String,
    text: String,
    action: Option<String>,
    target: Option<String>,
    lib: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, LlmState>,
) -> Result<Said, String> {
    fight::say(session_id, text, action, target, &lib, &llm, FIGHT).await
}

#[tauri::command]
pub fn encounter_resolve(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Resolved, String> {
    fight::resolve(session_id, &lib, FIGHT)
}

/// As DM, hand opposition fighters to Kyma or take them back (D-153).
#[tauri::command]
pub fn encounter_hand(session_id: String, ids: Vec<String>, kyma: bool, lib: tauri::State<'_, LibraryState>) -> Result<EncounterView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    hand(&conn, &session_id, &ids, kyma)?;
    view_of(&conn, &session_id)
}

/// An out-of-character line in a fight goes to Kyma, not the cast (r4 §2.2):
/// Kyma answers as the fight's referee and, for a DM, hands monsters over or
/// back when asked ("Kyma, run the two wolves").
#[tauri::command]
pub async fn encounter_aside(session_id: String, text: String, lib: tauri::State<'_, LibraryState>, llm: tauri::State<'_, LlmState>) -> Result<EncounterView, String> {
    fight::aside(session_id, text, &lib, &llm).await
}

#[tauri::command]
pub fn encounter_end(session_id: String, reason: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<EncounterView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let history = chat::messages(&conn, &session_id)?;
    if encounter::state_of(&history).active {
        encounter::log(&conn, &session_id, None, Event::End { reason: reason.unwrap_or_else(|| "it ends".into()) })?;
    }
    view_of(&conn, &session_id)
}

/// Rest, first aid, a potion or magic between fights (D-142): `hp` back for
/// each who fought, or all of it.
#[tauri::command]
pub fn encounter_rest(session_id: String, hp: Option<i32>, why: Option<String>, lib: tauri::State<'_, LibraryState>) -> Result<EncounterView, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    fight::rest(&conn, &session_id, hp, &why.unwrap_or_else(|| "they rest".into()), FIGHT)
}

#[tauri::command]
pub fn encounter_sheet_set(character_id: String, sheet: CombatSheet, lib: tauri::State<'_, LibraryState>) -> Result<CombatSheet, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    encounter::set_sheet(&conn, &character_id, sheet)
}

// ───────────────────────── monsters ─────────────────────────

#[derive(Debug, Serialize)]
pub struct Monsters {
    /// Made in this session; kept even after they fall.
    pub here: Vec<encounter::Monster>,
    /// Saved from anywhere: your roster.
    pub saved: Vec<encounter::Monster>,
}

#[tauri::command]
pub fn monster_list(session_id: String, lib: tauri::State<'_, LibraryState>) -> Result<Monsters, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    let (here, saved) = encounter::monsters(&conn, &session_id)?;
    Ok(Monsters { here, saved })
}

/// Accept a draft (as it is, or as you edited it): the session keeps it.
#[tauri::command]
pub fn monster_keep(session_id: String, draft: encounter::MonsterDraft, lib: tauri::State<'_, LibraryState>) -> Result<Monsters, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    encounter::keep_monster(&conn, Some(&session_id), draft)?;
    let (here, saved) = encounter::monsters(&conn, &session_id)?;
    Ok(Monsters { here, saved })
}

#[tauri::command]
pub fn monster_save(session_id: String, id: String, saved: bool, lib: tauri::State<'_, LibraryState>) -> Result<Monsters, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    encounter::set_monster_saved(&conn, &id, saved)?;
    let (here, saved) = encounter::monsters(&conn, &session_id)?;
    Ok(Monsters { here, saved })
}

#[tauri::command]
pub fn monster_forget(session_id: String, id: String, lib: tauri::State<'_, LibraryState>) -> Result<Monsters, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    encounter::forget_monster(&conn, &id)?;
    let (here, saved) = encounter::monsters(&conn, &session_id)?;
    Ok(Monsters { here, saved })
}

/// Seed a foe draft from the WWN bestiary when the open campaign runs WWN.
/// The draft carries the SRD citation as its reason (D-064: proposed with a
/// reason, the GM edits and accepts, the card never changes). None when the
/// campaign is not WWN or no 5.1.0 line matches the description.
fn wwn_seed_draft(text: &str, game_system: Option<&str>) -> Option<encounter::MonsterDraft> {
    if game_system != Some("wwn") {
        return None;
    }
    let seed = crate::game_systems::wwn::bestiary::propose_for(text)?;
    Some(encounter::MonsterDraft {
        name: seed.name,
        note: seed.note,
        sheet: CombatSheet {
            hp: seed.hp,
            ac: seed.ac,
            init: seed.init,
            actions: vec![Action {
                name: "Strike".into(),
                bonus: seed.bonus,
                amount: 0,
                dice: seed.dice,
                reach: Zone::Engaged,
                effect: None,
            }],
        }
        .tidy(),
        kind_id: None,
    })
}

/// Kyma drafts monsters for you to accept or edit. With `from_roster`, it only
/// chooses among the monsters you've saved; otherwise it invents them.
#[tauri::command]
pub async fn monster_draft(
    session_id: String,
    text: String,
    from_roster: Option<bool>,
    lib: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, LlmState>,
    db_state: tauri::State<'_, DbState>,
) -> Result<Vec<encounter::MonsterDraft>, String> {
    let from_roster = from_roster.unwrap_or(false);
    // WWN campaigns seed generic foes from the SRD 5.1.0 stat lines: a
    // described foe maps to the nearest example line and proposes a sheet
    // through the D-064 frame. No line matches: free design below, untouched.
    if !from_roster {
        let gs = db_state.game_system.lock().map_err(|e| e.to_string())?;
        if let Some(draft) = wwn_seed_draft(&text, gs.as_deref()) {
            return Ok(vec![draft]);
        }
    }
    let (system, ask, roster) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let history = chat::messages(&conn, &session_id)?;
        let recent = history
            .iter()
            .filter(|m| matches!(m.kind.as_str(), "npc" | "pc" | "scene"))
            .rev()
            .take(5)
            .map(|m| m.content.chars().take(400).collect::<String>())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        let v = view_of(&conn, &session_id)?;
        let party = v.candidates.iter().map(|c| format!("{} (HP {}, AC {})", c.name, c.sheet.hp, c.sheet.ac)).collect::<Vec<_>>().join("; ");
        let (here, saved) = encounter::monsters(&conn, &session_id)?;
        let roster: Vec<encounter::Monster> = here.into_iter().chain(saved).collect();
        let judge = crate::consent::for_judge(&v.limits);
        let keep_clear = if judge.is_empty() { String::new() } else { format!("\nLimits at this table: keep the monster's note and attacks clear of these, as designed and as described (who: what):\n{judge}") };
        let want = if text.trim().is_empty() { "something that suits the scene" } else { text.trim() };
        if from_roster {
            let list = roster.iter().map(|m| format!("{} (HP {}, AC {}): {}", m.name, m.sheet.hp, m.sheet.ac, m.note)).collect::<Vec<_>>().join("\n");
            (
                "You pick monsters for a fight from the author's own roster. Reply with one JSON array of 1 to 3 exact roster names, nothing else.".to_string(),
                format!("Roster:\n{list}\n\nParty: {party}\nRecent story:\n{recent}\n\nWhat's wanted: {want}{keep_clear}"),
                roster,
            )
        } else {
            (
                "You design quick monsters for a small d20 roleplay fight. Each has: name, hp (3 to 60), ac (9 to 18), init (initiative bonus from agility, -2 to +4: a nimble rogue +3, a lumbering brute -1), note (one or two sentences: what it is, how it fights, any special trick), and actions (1 or 2, each {name, bonus (-1 to 6), amount (average damage, 1 to 12), dice (damage dice such as \"1d6+1\", which are rolled each hit; a heal's dice is how much it heals, and its amount is then negative), reach: engaged, near or far, and optionally effect: {name, chance (a percent, 10 to 50), extra (1 to 6 more damage)} for a poison, burn or similar that may take hold on a hit}). Tune it to the party: a fair fight, not a wall. Reply with one JSON array of 1 to 3 monsters and nothing else.".to_string(),
                format!("Party: {party}\nRecent story:\n{recent}\n\nWhat's wanted: {want}{keep_clear}"),
                roster,
            )
        }
    };
    let cfg = lane_cfg(&llm, Lane::Chat)?;
    let (reply, _) = crate::llm::trace::stage("assist.foes", "chat", crate::assist::ask_model(&llm.client, &cfg, &system, vec![ApiMessage { role: "user".into(), content: ask }])).await?;
    if from_roster {
        let picked: Vec<String> = serde_json::from_str::<Vec<String>>(reply.get(reply.find('[').unwrap_or(0)..=reply.rfind(']').unwrap_or(0)).unwrap_or("[]")).unwrap_or_default();
        let out: Vec<_> = picked
            .iter()
            .filter_map(|n| roster.iter().find(|m| m.name.eq_ignore_ascii_case(n.trim())))
            .map(|m| encounter::MonsterDraft { name: m.name.clone(), note: m.note.clone(), sheet: m.sheet.clone(), kind_id: m.kind_id.clone() })
            .collect();
        return if out.is_empty() { Err("Kyma didn't find a fit in your roster. Try describing one instead.".into()) } else { Ok(out) };
    }
    let drafts = encounter::parse_drafts(&reply);
    if drafts.is_empty() {
        return Err("Kyma didn't send a usable stat block. Try again, or describe it a little differently.".into());
    }
    Ok(drafts)
}

// ───────────────────────── mechanics overlays (D-064) ─────────────────────────

#[derive(Debug, Serialize)]
pub struct OverlayDraft {
    pub id: String,
    pub name: String,
    pub why: String,
    pub sheet: CombatSheet,
}

/// Kyma reads each of these characters' cards and proposes numbers for the
/// d20 pack. Nothing is stored until you accept; the card never changes.
#[tauri::command]
pub async fn overlay_draft(
    session_id: String,
    ids: Option<Vec<String>>,
    lib: tauri::State<'_, LibraryState>,
    llm: tauri::State<'_, LlmState>,
) -> Result<Vec<OverlayDraft>, String> {
    let (ask, who) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        let v = view_of(&conn, &session_id)?;
        let mut cards = chat::cast_cards(&conn, &session_id)?;
        if v.player_id != PLAYER {
            if let Some(c) = crate::chat::card(&conn, &v.player_id)? {
                cards.push(c);
            }
        }
        let who: Vec<_> = cards.into_iter().filter(|c| ids.as_ref().map_or(encounter::overlay_source(&conn, &c.id).is_none(), |l| l.contains(&c.id))).collect();
        if who.is_empty() {
            return Ok(vec![]);
        }
        let ask = who
            .iter()
            .map(|c| {
                let cut = |t: &str| t.chars().take(900).collect::<String>();
                format!("## {}\nDescription: {}\nPersonality: {}\nScenario: {}", c.name, cut(&c.description), cut(&c.personality), cut(&c.scenario))
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        (ask, who)
    };
    // A short sheet of numbers: a decision call (small budget, thinking off); a cut-off or empty
    // answer is asked again with room, so nothing is lost.
    let system = "You turn roleplay characters into numbers for a small d20 game, from their cards only. Scale: an ordinary person has hp 8-12, ac 10; a trained fighter hp 16-28, ac 13-16; a frail scholar hp 6, ac 9; a legend hp 40+, ac 17+. Attack bonus runs -1 to +6, damage 1 to 12. init is the initiative bonus from agility, -2 to +4 (a nimble rogue +3, a lumbering brute -1), separate from attacks. Read what the card says they do and how (a brawler with high endurance gets high hp and a modest bonus; a sneak gets high AC and a nimble bonus; a healer gets a heal action, written as a negative damage). Give 1 to 3 actions each, in the character's own style of fighting; each action has amount (its average damage, 1 to 12; negative for a heal) and dice (damage dice such as \"1d6+1\", which are rolled each hit; a heal's dice is how much it heals). An optional effect {name, chance (10-50), extra (1-6)} only if the card supports it. 'note' is ONE sentence saying why these numbers, citing the card. Reply with one JSON array, one object per character: {name, hp, ac, init, note, actions:[{name, bonus, amount, dice, reach}]}, nothing else.";
    let cfg = lane_cfg(&llm, Lane::Chat)?;
    let (reply, _) = crate::llm::trace::stage("assist.sheet", "decision", crate::llm::ask::ask_decision(&llm.client, &cfg, system, vec![ApiMessage { role: "user".into(), content: ask }])).await?;
    let drafts = encounter::parse_drafts(&reply);
    let out: Vec<OverlayDraft> = who
        .iter()
        .filter_map(|c| {
            let d = drafts.iter().find(|d| d.name.eq_ignore_ascii_case(c.name.trim()))?;
            Some(OverlayDraft { id: c.id.clone(), name: c.name.clone(), why: d.note.clone(), sheet: d.sheet.clone() })
        })
        .collect();
    if out.is_empty() {
        return Err("Kyma couldn't read numbers from those cards this time. Try again, or set them by hand under Sheets.".into());
    }
    Ok(out)
}

/// Keep a character's d20 overlay. `edited` says you changed Kyma's numbers.
#[tauri::command]
pub fn overlay_accept(character_id: String, sheet: CombatSheet, why: Option<String>, edited: bool, lib: tauri::State<'_, LibraryState>) -> Result<CombatSheet, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    encounter::set_overlay(&conn, &character_id, sheet, if edited { "desk" } else { "kyma" }, why.as_deref().unwrap_or(""))
}

/// What these picked characters hold to, before a session (D-065).
#[tauri::command]
pub fn consent_for(character_ids: Vec<String>, lib: tauri::State<'_, LibraryState>) -> Result<Vec<crate::consent::Holds>, String> {
    let conn = lib.db.lock().map_err(|e| e.to_string())?;
    crate::consent::of_ids(&conn, &character_ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::{Action, Zone};

    #[test]
    fn wwn_seed_draft_seeds_a_knight_for_a_wwn_campaign() {
        let d = wwn_seed_draft("a knight", Some("wwn")).expect("knight seeds");
        assert_eq!(d.sheet.hp, 18);
        assert_eq!(d.sheet.ac, 18);
        assert_eq!(d.sheet.actions[0].bonus, 6);
        assert_eq!(d.sheet.actions[0].dice, "1d8+2");
        assert_eq!(d.sheet.actions[0].amount, 7); // tidy: average of 1d8+2
        assert!(d.note.contains("5.1.0"), "the draft cites the SRD section");
        assert!(d.note.contains("Knight or Minor Hero"), "the draft cites the line");
    }

    #[test]
    fn wwn_seed_draft_is_none_for_other_systems_and_unmapped_foes() {
        assert!(wwn_seed_draft("a knight", None).is_none());
        assert!(wwn_seed_draft("a knight", Some("ironsworn")).is_none());
        assert!(wwn_seed_draft("", Some("wwn")).is_none());
        assert!(wwn_seed_draft("something that suits the scene", Some("wwn")).is_none());
    }

    /// The Jackie Chan scene from the 10-21 playtests, headless: a chase and a
    /// grapple with bodies tracked (ten lines), then a three-round fight, the
    /// way the session screen drives it (send; declare, say, resolve, then one
    /// voiced reply). Every model call goes to the call log, for timing the
    /// turn pipeline: `KYMA_LIVE_BASE_URL=... KYMA_CALL_LOG=/tmp/calls.jsonl
    /// cargo test --lib live_playtest_jackie -- --ignored --nocapture`, then
    /// `python3 scripts/model_calls_report.py /tmp/calls.jsonl`.
    #[tokio::test]
    #[ignore]
    async fn live_playtest_jackie() {
        use crate::commands::chat::QUIET;
        use crate::library::LibraryState;
        use crate::llm::{LlmConfig, LlmState};
        use crate::play::{self, TurnOptions};
        use std::sync::Mutex;
        let base = std::env::var("KYMA_LIVE_BASE_URL").expect("KYMA_LIVE_BASE_URL");
        let chat_model = std::env::var("KYMA_LIVE_CHAT_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".into());
        let util_model = std::env::var("KYMA_LIVE_UTILITY_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".into());
        let conn = rusqlite::Connection::open(std::env::var("KYMA_LIVE_DB").unwrap_or_else(|_| ":memory:".into())).unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Brick", "description": "The teahouse's bouncer: broad, patient, unhurried, proud of never losing a runner. Talks little, dry when he does.", "personality": "", "scenario": "A harbour teahouse at night, with a back door to an alley of crates, a drainpipe up to a balcony and a clothesline. {{user}} is skipping the tab with a glass of water in hand; {{char}} gives chase."}}).to_string();
        let parsed = crate::library::parse_card(json.clone(), "json", "Brick.json".into(), json.into_bytes(), None).unwrap();
        let brick = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
        let v = chat::create_session(&conn, &[brick], None, "Kit").unwrap();
        crate::body::track(&conn, &v.id, true).unwrap();
        for a in ["table", "back door", "crates", "drainpipe", "balcony", "clothesline"] {
            crate::commands::body::body_anchor_in(&conn, &v.id, a).unwrap();
        }
        for c in ["Kit: take(glass, hand_r)", "Kit: face(Brick)", "Brick: face(Kit)", "Brick: move(to=Kit, range=near)"] {
            crate::commands::body::do_claim(&conn, &v.id, c, false).unwrap();
        }
        let lib = LibraryState { db: Mutex::new(conn) };
        let cfg = |model: &str| LlmConfig {
            api_key: String::new(),
            model: model.into(),
            max_tokens: 1200,
            context_window: None,
            provider: crate::llm::Provider::OpenaiCompatible,
            base_url: base.clone(),
            connect_timeout_secs: 10,
            request_timeout_secs: 300,
            setup_id: None,
            setup_name: None,
            keep_reasoning: false,
            thinking_off: false,
            auth: crate::llm::config::AuthScheme::default(),
            extra_headers: Vec::new(),
        };
        let llm = LlmState { config: Mutex::new(Some(cfg(&chat_model))), utility: Mutex::new(Some(cfg(&util_model))), client: reqwest::Client::new() };
        // Sandbox: canon off, as Erah plays it.
        let opts = TurnOptions { canon: Some(crate::canon::Control::Off), ..Default::default() };
        let sid = v.id.clone();
        let last = |label: &str, t: std::time::Instant| {
            let conn = lib.db.lock().unwrap();
            let ms = chat::messages(&conn, &sid).unwrap();
            let reply = ms.iter().rev().find(|m| m.kind == "npc").map(|m| m.content.clone()).unwrap_or_default();
            println!("\n=== {label} ({:.1}s)\n[npc] {}", t.elapsed().as_secs_f32(), reply.chars().take(400).collect::<String>());
        };
        println!("set up (chat {chat_model}, utility {util_model})");
        for (i, line) in [
            "I keep the glass of water in my right hand, vault the nearest table with my left as Brick lunges for me, and land in a crouch on the far side. \"Evening!\"",
            "I sprint out the back door into the alley, jump onto the stack of crates and climb the drainpipe one-handed, holding the glass out to the side.",
            "Near the top I swing off the pipe and hang from the balcony edge by my left hand, glass still level.",
            "I pull myself up onto the balcony and roll across it as Brick's hand comes over the rail.",
            "*I back toward the clothesline, glass still in hand.* \"We can talk about this.\"",
            "As he reaches for my collar I duck under his arm and hook his ankle with my foot.",
            "He grabs my left wrist. I twist it free and jam my shoulder into his chest to break the grip.",
            "I step in behind him, wrap my left arm around his neck and keep the glass high and away with my right.",
            "*I take a sip of the water.* \"Thirsty work. Tap out?\"",
            "*Two men in red sashes vault onto the balcony with knives.* \"Friends of yours?\" *I let go of Brick and step back to his side.*",
        ]
        .into_iter()
        .enumerate()
        {
            let t = std::time::Instant::now();
            if let Err(e) = play::send(&QUIET, &sid, line, None, &opts, None, &lib, &llm).await {
                println!("  SEND ERROR: {e}");
            }
            last(&format!("turn {}: {line}", i + 1), t);
        }
        let knife = |name: &str, hp, ac, init, note: &str| MonsterIn {
            name: name.into(),
            hp,
            ac,
            init,
            actions: vec![Action { name: "Knife".into(), bonus: 3, amount: 4, dice: "1d4+1".into(), reach: Zone::Engaged, effect: None }],
            note: note.into(),
            kind_id: None,
        };
        fight::start(sid.clone(), vec![knife("Red Sash Thug", 7, 11, 1, "A harbour gang knifeman."), knife("Red Sash Lookout", 5, 12, 2, "Wiry, quick, cowardly.")], None, &lib, FIGHT).unwrap();
        // As the screen's carryOn: declare and resolve until the player must choose; voice once if a round closed.
        let carry_on = || async {
            let mut voice = false;
            for _ in 0..12 {
                let phase = { let conn = lib.db.lock().unwrap(); view_of(&conn, &sid).unwrap().phase };
                match phase.as_deref() {
                    Some("declare") => {
                        fight::declare_round(sid.clone(), &lib, &llm, FIGHT).await.unwrap();
                    }
                    Some("resolve") => voice |= fight::resolve(sid.clone(), &lib, FIGHT).unwrap().voice,
                    _ => break,
                }
            }
            if voice {
                if let Err(e) = play::send(&QUIET, &sid, "", None, &opts, None, &lib, &llm).await {
                    println!("  VOICE ERROR: {e}");
                }
            }
        };
        let t = std::time::Instant::now();
        carry_on().await;
        last("fight starts", t);
        for (i, line) in [
            "I throw the glass of water in the thug's face and sweep his legs out from under him.",
            "I grab a stool and shove the lookout back against the balcony rail.",
            "I pin the thug with my knee and twist the knife out of his hand.",
        ]
        .into_iter()
        .enumerate()
        {
            let t = std::time::Instant::now();
            match fight::say(sid.clone(), line.into(), None, None, &lib, &llm, FIGHT).await {
                Ok(s) if s.acted => carry_on().await,
                Ok(_) => println!("  (read as talk)"),
                Err(e) => println!("  SAY ERROR: {e}"),
            }
            last(&format!("round {}: {line}", i + 1), t);
        }
        println!("SESSION {sid}");
    }
}
