//! The trackers mod's tests: shapes and bounds, refusals that are never
//! silent, who may move what, links that fire once per change, thresholds,
//! rewind. Each test loads its own pack on top of the base (`use_packs`), so
//! none of them touches the process-wide overlays.

use rusqlite::Connection;

use super::*;
use crate::claims::parse_line;

/// A small kingdom, in the shape the Ambrel pack has: all world trackers.
const KINGDOM: &str = r#"{
  "name": "test-kingdom", "extends": "trackers-base",
  "types": [
    {"id":"treasury","label":"Treasury","shape":"stock","unit":"crowns","start":100,"owner":"world","shown":"player",
     "meaning":"The crown's coin on hand.",
     "thresholds":[{"at":20,"dir":"down","label":"nearly broke","line":"The treasurer pays the garrison in promises."}]},
    {"id":"taxes","label":"Taxes","shape":"number","min":0,"max":100,"start":30,"owner":"world","shown":"player","meaning":"How heavy the levy lies."},
    {"id":"popularity","label":"Popularity","shape":"number","min":0,"max":100,"start":55,"owner":"world","shown":"player",
     "meaning":"How well the crown is liked.",
     "thresholds":[{"at":20,"dir":"down","label":"resented","line":"People stop hiding their contempt."}]},
    {"id":"unrest","label":"Unrest","shape":"number","min":0,"max":100,"start":25,"owner":"world","shown":"player",
     "meaning":"How close the lower city is to rioting.",
     "thresholds":[{"at":60,"dir":"up","label":"restless","line":"Crowds linger at the foundry gates."},{"at":85,"dir":"up","label":"rioting","line":"Unrest boils over in the lower city."}]},
    {"id":"grain","label":"Grain","shape":"stock","unit":"cartloads","start":60,"owner":"world","shown":"player","meaning":"Cartloads in the granaries."},
    {"id":"exposure","label":"Exposure","shape":"number","min":0,"max":100,"start":5,"owner":"world","shown":"gm","meaning":"How close the realm is to learning the secret.",
     "thresholds":[{"at":40,"dir":"up","label":"rumour","line":"A rumour goes round the foundry quarter."}]},
    {"id":"watch","label":"The Watch","shape":"number","min":0,"max":10,"start":0,"owner":"world","shown":"hidden","meaning":"Unseen.",
     "thresholds":[{"at":5,"dir":"up","label":"closing in","line":"Footsteps behind you are not an echo."}]},
    {"id":"patience","label":"Patience","shape":"number","owner":"character","shown":"player","meaning":"How long someone will wait.","drift":{"every":2,"by":-5},"start":50}
  ],
  "links": [
    {"from":"taxes","to":"treasury","factor":2.0,"note":"the levy fills the treasury"},
    {"from":"taxes","to":"popularity","factor":-0.5,"note":"the levy is resented"},
    {"from":"grain","to":"unrest","factor":-1.0,"when":"down","note":"hungry people riot"},
    {"from":"unrest","to":"popularity","factor":-0.5,"when":"up"},
    {"from":"unrest","to":"exposure","factor":0.5,"when":"up","note":"riots make people ask questions"},
    {"from":"exposure","to":"watch","factor":0.2,"when":"up"}
  ],
  "starts": [{"tracker":"relationship","owner":"Iselin+Ruven Teague","value":"wary"},{"tracker":"relationship","owner":"Kit+Wren","value":"warm"}]
}"#;

/// A second pack that closes a loop: popularity falling stirs unrest, which lowers popularity.
const CYCLE: &str = r#"{"name":"cycle","extends":"trackers-base","links":[{"from":"popularity","to":"unrest","factor":-0.5,"when":"down","note":"the unpopular are shouted at"}]}"#;

const ALL_IN_PLAY: &str = "treasury,taxes,popularity,unrest,grain,exposure,watch,patience,relationship,hunger,materials";

struct Table {
    conn: Connection,
    sid: String,
    wren: String,
}

fn table(in_play: &str) -> Table {
    table_with(in_play, &[KINGDOM])
}

fn table_with(in_play: &str, packs: &[&str]) -> Table {
    types::use_packs(packs);
    let conn = Connection::open_in_memory().unwrap();
    crate::schemas::migrate(&conn).unwrap();
    let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Wren", "description": ""}}).to_string();
    let parsed = crate::library::parse_card(json.clone(), "json", "w.json".into(), json.into_bytes(), None).unwrap();
    let wren = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
    let sid = chat::create_session(&conn, std::slice::from_ref(&wren), None, "Kit").unwrap().id;
    let def = crate::registry::APP_DEFS.iter().find(|d| d.id == "trackers.use").unwrap();
    crate::registry::set(&conn, def, crate::registry::Scope::App, "", Some(in_play), "app").unwrap();
    Table { conn, sid, wren }
}

impl Table {
    fn say(&self) -> String {
        chat::append(&self.conn, &self.sid, "pc", None, "I do something.").unwrap().id
    }
    fn reply(&self) -> String {
        chat::append(&self.conn, &self.sid, "npc", Some(&self.wren), "She answers.").unwrap().id
    }
    /// A cast reply's claims, through the gate as a reply's are.
    fn model(&self, line: &str) -> gate::Pass {
        let at = self.reply();
        let c = parse_line(line).expect("a claim");
        gate::commit(crate::mods::ALL, &self.conn, &self.sid, "npc", Some(&at), Some(&self.wren), &[c], true).unwrap()
    }
    /// The player's click, through the gate.
    fn player(&self, line: &str) -> gate::Pass {
        let at = last_line(&self.conn, &self.sid);
        let c = parse_line(line).expect("a claim");
        gate::commit(crate::mods::ALL, &self.conn, &self.sid, "pc", at.as_deref(), Some(gate::PLAYER), &[c], false).unwrap()
    }
    fn value(&self, id: &str, owner: &str) -> i64 {
        let reg = types::loaded();
        let t = reg.get(id).unwrap();
        state::state_of(&self.conn, &self.sid).unwrap().value(&reg, t, owner)
    }
    fn history(&self, id: &str, owner: &str) -> Vec<String> {
        let v = view::view_of(&self.conn, &self.sid).unwrap();
        v.rows.iter().find(|r| r.id == id && r.owner == owner).map(|r| r.history.iter().map(|h| format!("{} | {} | {}", h.kind, h.text, h.why)).collect()).unwrap_or_default()
    }
}

#[test]
fn a_stock_never_goes_below_zero_and_says_why() {
    let t = table(ALL_IN_PLAY);
    assert_eq!(t.value("treasury", ""), 100);
    let ok = t.model("Chancellor: spend(treasury, 30, why=the garrison's pay)");
    assert_eq!((ok.done.len(), ok.refused.len()), (1, 0));
    assert_eq!(t.value("treasury", ""), 70);
    let no = t.model("Chancellor: spend(treasury, 90)");
    assert_eq!(no.refused.len(), 1);
    let (_, r) = &no.refused[0];
    assert_eq!(r.reason, "short");
    assert!(r.say.contains("70 crowns") && r.say.contains("narrate the shortfall"), "{}", r.say);
    assert_eq!(t.value("treasury", ""), 70, "a refused spend changes nothing");
    let h = t.history("treasury", "");
    assert!(h.iter().any(|l| l.starts_with("refused") && l.contains("only 70 crowns")), "never silent: {h:?}");
    assert!(h.iter().any(|l| l.starts_with("move") && l.contains("100 crowns → 70 crowns") && l.contains("the garrison's pay")), "{h:?}");
    // The stock can be spent to exactly zero.
    assert_eq!(t.model("Chancellor: spend(treasury, 70)").done.len(), 1);
    assert_eq!(t.value("treasury", ""), 0);
}

#[test]
fn a_number_stays_in_its_range() {
    let t = table(ALL_IN_PLAY);
    let up = t.model("Chancellor: raise(popularity, 60)");
    assert_eq!(up.refused[0].1.reason, "above-ceiling");
    assert!(up.refused[0].1.say.contains("at most it can rise by 45"), "{}", up.refused[0].1.say);
    assert_eq!(t.model("Chancellor: raise(popularity, 45)").done.len(), 1);
    assert_eq!(t.value("popularity", ""), 100);
    let down = t.model("Chancellor: lower(popularity, 101)");
    assert_eq!(down.refused[0].1.reason, "below-floor");
    let bad = t.model("Chancellor: raise(popularity, lots)");
    assert_eq!(bad.refused[0].1.reason, "bad-amount");
    let set = t.model("Chancellor: set(popularity, 40)");
    assert_eq!(set.done.len(), 1);
    assert_eq!(t.value("popularity", ""), 40);
    assert_eq!(t.model("Chancellor: set(popularity, 40)").done.len(), 1, "setting it where it stands is not a refusal");
}

#[test]
fn steps_move_a_level_at_a_time_and_carry_a_pairs_owner() {
    let t = table(ALL_IN_PLAY);
    let owner = "iselin+ruven-teague";
    assert_eq!(t.value("relationship", owner), 1, "the pack starts them wary");
    t.model("Ruven Teague: raise(relationship@Iselin)");
    assert_eq!(t.value("relationship", owner), 2);
    t.model("Ruven Teague: raise(relationship@Iselin, 2)");
    assert_eq!(t.value("relationship", owner), 4);
    let over = t.model("Ruven Teague: raise(relationship@Iselin)");
    assert_eq!(over.refused[0].1.reason, "above-ceiling");
    assert!(over.refused[0].1.say.contains("highest level (devoted)"), "{}", over.refused[0].1.say);
    let wrong = t.model("Ruven Teague: gain(relationship@Iselin, 1)");
    assert_eq!(wrong.refused[0].1.reason, "wrong-verb");
    let word = t.model("Ruven Teague: set(relationship@Iselin, hostile, why=the audit)");
    assert_eq!(word.done.len(), 1);
    assert_eq!(t.value("relationship", owner), 0);
    assert_eq!(t.model("Ruven Teague: set(relationship@Iselin, friendly)").refused[0].1.reason, "bad-level");
    assert_eq!(t.model("Ruven Teague: raise(relationship)").refused[0].1.reason, "no-owner", "the claimant is one of two, so it names the other");
    // The pair is the same pair whichever way it is named.
    t.model("Iselin: raise(relationship@Ruven Teague+Iselin)");
    assert_eq!(t.value("relationship", owner), 1);
    // A character-owned tracker belongs to the claimant unless it names someone.
    t.model("Wren: raise(hunger)");
    assert_eq!(t.value("hunger", "wren"), 1);
    t.model("Wren: raise(hunger@Kit, 2)");
    assert_eq!(t.value("hunger", "kit"), 2);
    assert_eq!(t.value("hunger", "wren"), 1);
}

#[test]
fn an_unknown_or_unused_tracker_is_turned_back_with_the_list() {
    let t = table("treasury,popularity");
    let r = t.model("Chancellor: raise(piety, 5)").refused;
    assert_eq!(r[0].1.reason, "unknown-tracker");
    assert!(r[0].1.say.contains("treasury, popularity"), "{}", r[0].1.say);
    let r = t.model("Chancellor: raise(grain, 5)").refused;
    assert_eq!(r[0].1.reason, "not-in-play", "declared but not switched on for this story");
    // Judging before committing finds the same refusals (the repair round's input).
    let c = parse_line("Chancellor: raise(piety, 5)").unwrap();
    let judged = gate::judge(crate::mods::ALL, &t.conn, &t.sid, &t.wren, &[c]).unwrap();
    assert_eq!(judged.len(), 1);
    assert_eq!(judged[0].0, "trackers");
    let note = gate::repair_note(crate::mods::ALL, &judged);
    assert!(note.contains("keeper of the trackers") && note.contains("unknown-tracker"), "{note}");
}

#[test]
fn who_may_move_a_tracker_follows_who_sees_it() {
    let t = table(ALL_IN_PLAY);
    // GM-only: neither the model nor the player's click moves it.
    let by_model = t.model("Chancellor: raise(exposure, 10)");
    assert_eq!(by_model.refused[0].1.reason, "not-yours");
    assert!(by_model.refused[0].1.say.contains("moves by its own rules"), "{}", by_model.refused[0].1.say);
    assert_eq!(t.player("Kit: raise(exposure, 10)").refused[0].1.reason, "not-yours");
    assert_eq!(t.value("exposure", ""), 5);
    // A player-shown one: all three claimants may.
    assert_eq!(t.player("Kit: lower(taxes, 10)").done.len(), 1);
    assert_eq!(t.model("Chancellor: raise(taxes, 5)").done.len(), 1);
    // Table authority sets aside "not yours", and the override is recorded.
    let seat = gate::Seat { id: "erah".into(), name: "Erah".into(), table_authority: true };
    let c = parse_line("Kit: raise(exposure, 10, why=a leak the GM decided on)").unwrap();
    let was = gate::force(crate::mods::ALL, &t.conn, &t.sid, last_line(&t.conn, &t.sid).as_deref(), &seat, &c).unwrap();
    assert_eq!(was.unwrap().reason, "not-yours");
    assert_eq!(t.value("exposure", ""), 15);
    assert_eq!(gate::overrides(&t.conn, &t.sid).unwrap().len(), 1);
    assert!(t.history("exposure", "").iter().any(|l| l.contains("table authority")), "{:?}", t.history("exposure", ""));
    // ...but never a bound: a stock stays at or above zero even for the table.
    let c = parse_line("Kit: spend(grain, 999)").unwrap();
    assert!(gate::force(crate::mods::ALL, &t.conn, &t.sid, None, &seat, &c).is_err());
    let plain = gate::Seat { id: "x".into(), name: "A guest".into(), table_authority: false };
    assert!(gate::force(crate::mods::ALL, &t.conn, &t.sid, None, &plain, &parse_line("Kit: raise(exposure, 1)").unwrap()).is_err());
}

#[test]
fn links_push_and_pull_once_per_change_and_record_their_cause() {
    let t = table(ALL_IN_PLAY);
    // Taxes up 10: treasury +20, popularity -5. Two links, each fired once.
    let p = t.player("Kit: raise(taxes, 10, why=the Wyrmwall must be recast)");
    assert_eq!(p.done.len(), 1);
    assert_eq!((t.value("taxes", ""), t.value("treasury", ""), t.value("popularity", "")), (40, 120, 50));
    let st = state::state_of(&t.conn, &t.sid).unwrap();
    let moves: Vec<_> = st.log.iter().filter_map(|l| if let Event::Move { t, by, cause, link, .. } = &l.event { Some((t.clone(), by.clone(), *cause, link.clone(), l.n)) } else { None }).collect();
    let root = moves.iter().find(|m| m.0 == "taxes").unwrap();
    assert_eq!(root.1, "player");
    for caused in moves.iter().filter(|m| m.1 == "link") {
        assert_eq!(caused.2, Some(root.4), "each caused change points at the change that pushed it");
    }
    assert_eq!(moves.iter().filter(|m| m.1 == "link" && m.0 == "treasury").count(), 1, "once per change");
    assert!(moves.iter().any(|m| m.3 == "the levy fills the treasury"));
    // Pulling the other way: taxes down 10 undoes both.
    t.player("Kit: lower(taxes, 10)");
    assert_eq!((t.value("treasury", ""), t.value("popularity", "")), (100, 55));
    // A chain: grain down 20 -> unrest +20 -> popularity -10 and exposure +10 (a GM-only tracker,
    // but links are rules, so they move it) -> the hidden Watch +2.
    t.model("Chancellor: spend(grain, 20, why=a barge sank)");
    assert_eq!((t.value("grain", ""), t.value("unrest", ""), t.value("popularity", ""), t.value("exposure", ""), t.value("watch", "")), (40, 45, 45, 15, 2));
    // The same, with a loop closed by a second pack: popularity falling stirs unrest again, which
    // would lower popularity again. Each link fires once for the change that started it, so the loop
    // goes round once and stops (unrest +20, popularity -10, unrest +5; exposure not pushed twice).
    let c = table_with(ALL_IN_PLAY, &[KINGDOM, CYCLE]);
    c.model("Chancellor: spend(grain, 20)");
    assert_eq!((c.value("unrest", ""), c.value("popularity", ""), c.value("exposure", "")), (50, 45, 15));
    // A push into a limit holds at the limit and says what it wanted.
    let t2 = table(ALL_IN_PLAY);
    t2.model("Chancellor: raise(unrest, 70)");
    assert_eq!(t2.value("unrest", ""), 95);
    t2.model("Chancellor: raise(unrest, 5)");
    t2.model("Chancellor: spend(grain, 50)");
    assert_eq!(t2.value("unrest", ""), 100, "held at the ceiling, not refused: it is a consequence, not a claim");
    assert!(t2.history("unrest", "").iter().any(|l| l.contains("wanted")), "{:?}", t2.history("unrest", ""));
}

#[test]
fn a_crossed_threshold_is_an_event_line_in_the_block_not_a_game_over() {
    let t = table(ALL_IN_PLAY);
    t.say();
    t.model("Chancellor: raise(unrest, 40, why=the bakers shut their doors)");
    assert_eq!(t.value("unrest", ""), 65);
    let hist = chat::messages(&t.conn, &t.sid).unwrap();
    let block = gate::state_blocks(crate::mods::ALL, &t.conn, &t.sid, &t.wren, "Wren", &hist);
    assert!(block.contains("Crowds linger at the foundry gates"), "{block}");
    assert!(block.contains("Just happened"), "{block}");
    assert!(block.contains("Unrest (the lower city") || block.contains("Unrest: 65 of 100, restless"), "{block}");
    // Up past the second threshold; then the first one does not fire again going up from above it.
    t.model("Chancellor: raise(unrest, 30)");
    let hist = chat::messages(&t.conn, &t.sid).unwrap();
    let block = gate::state_blocks(crate::mods::ALL, &t.conn, &t.sid, &t.wren, "Wren", &hist);
    assert!(block.contains("Unrest boils over in the lower city"), "{block}");
    assert!(t.history("unrest", "").iter().filter(|l| l.starts_with("cross")).count() == 2);
    // Nothing ended: the story and the gate carry on at the maximum.
    t.model("Chancellor: raise(unrest, 5)");
    assert_eq!(t.model("Chancellor: lower(unrest, 50)").done.len(), 1);
    // A hidden tracker is never listed, but its threshold line is told when it fires.
    t.model("Chancellor: raise(taxes, 1)");
    let hist = chat::messages(&t.conn, &t.sid).unwrap();
    let block = gate::state_blocks(crate::mods::ALL, &t.conn, &t.sid, &t.wren, "Wren", &hist);
    assert!(!block.contains("The Watch:"), "{block}");
}

#[test]
fn hidden_trackers_surface_only_through_their_lines() {
    let t = table(ALL_IN_PLAY);
    t.say();
    // Table authority pushes exposure over 40: the link raises the Watch, a hidden tracker.
    let seat = gate::Seat { id: "erah".into(), name: "Erah".into(), table_authority: true };
    let at = last_line(&t.conn, &t.sid);
    gate::force(crate::mods::ALL, &t.conn, &t.sid, at.as_deref(), &seat, &parse_line("Kit: set(exposure, 45)").unwrap()).unwrap();
    assert_eq!(t.value("watch", ""), 8, "exposure rose 40; the link is 0.2 a point");
    gate::force(crate::mods::ALL, &t.conn, &t.sid, at.as_deref(), &seat, &parse_line("Kit: raise(exposure, 20)").unwrap()).unwrap();
    assert_eq!(t.value("watch", ""), 10, "held at its maximum of 10: it wanted 12");
    let hist = chat::messages(&t.conn, &t.sid).unwrap();
    let block = gate::state_blocks(crate::mods::ALL, &t.conn, &t.sid, &t.wren, "Wren", &hist);
    assert!(block.contains("Footsteps behind you are not an echo"), "{block}");
    assert!(block.contains("A rumour goes round"), "{block}");
    assert!(!block.contains("The Watch"), "the hidden tracker itself is not listed: {block}");
    assert!(block.contains("Exposure") && block.contains("moves by Kyma's rules alone"), "{block}");
}

#[test]
fn rewinding_a_line_takes_its_changes_and_their_consequences_back() {
    let t = table(ALL_IN_PLAY);
    let before = t.say();
    t.say();
    t.player("Kit: lower(taxes, 10)"); // tied to the second line
    assert_eq!((t.value("taxes", ""), t.value("treasury", ""), t.value("popularity", "")), (20, 80, 60));
    t.say();
    t.player("Kit: raise(taxes, 30)");
    assert_eq!(t.value("taxes", ""), 50);
    let second = chat::messages(&t.conn, &t.sid).unwrap()[1].id.clone();
    chat::rewind_to(&t.conn, &t.sid, &second).unwrap();
    assert_eq!(t.value("taxes", ""), 20, "the later line's change is gone, the kept line's stays");
    chat::rewind_to(&t.conn, &t.sid, &before).unwrap();
    assert_eq!(t.value("taxes", ""), 30, "everything tied to the lines after the first is gone, consequences with it");
    assert_eq!((t.value("treasury", ""), t.value("popularity", "")), (100, 55));
    assert!(t.history("taxes", "").is_empty());
}

#[test]
fn drift_moves_a_value_on_its_own_every_few_turns() {
    let t = table(ALL_IN_PLAY);
    t.model("Wren: raise(patience, 1)"); // makes Wren's patience exist: 51
    for i in 1..=4 {
        let line = t.say();
        gate::new_line(crate::mods::ALL, &t.conn, &t.sid, "pc", &line).unwrap();
        gate::new_line(crate::mods::ALL, &t.conn, &t.sid, "pc", &line).unwrap(); // a second call for the same line moves nothing
        t.reply();
        let want = 51 - 5 * (i / 2);
        assert_eq!(t.value("patience", "wren"), want, "turn {i}");
    }
    let h = t.history("patience", "wren");
    assert!(h.iter().filter(|l| l.contains("drift") || l.contains("falls by 5 every 2")).count() >= 2, "{h:?}");
}

#[test]
fn the_block_tells_the_model_what_the_numbers_mean_and_how_to_move_them() {
    let t = table("treasury,popularity,relationship,exposure");
    t.say();
    let hist = chat::messages(&t.conn, &t.sid).unwrap();
    let b = gate::state_blocks(crate::mods::ALL, &t.conn, &t.sid, &t.wren, "Wren", &hist);
    assert!(b.contains("Treasury: 100 crowns. The crown's coin on hand."), "{b}");
    assert!(b.contains("Popularity: 55 of 100. How well the crown is liked."), "{b}");
    assert!(b.contains("Relationship (Kit & Wren): warm."), "a pack's starting value for a pair here lists it before anyone moves it: {b}");
    assert!(!b.contains("Iselin"), "a pair who aren't in the story isn't listed: {b}");
    assert!(b.contains("<ACTIONS>") && b.contains("spend(tracker, amount)"), "{b}");
    // Off when nothing is in play.
    let off = table("");
    let hist = chat::messages(&off.conn, &off.sid).unwrap();
    assert_eq!(gate::state_blocks(crate::mods::ALL, &off.conn, &off.sid, &off.wren, "Wren", &hist), "");
    assert!(!view::view_of(&off.conn, &off.sid).unwrap().on);
}

#[test]
fn the_players_strip_is_the_engines_state() {
    let t = table(ALL_IN_PLAY);
    t.player("Kit: raise(taxes, 10)");
    let v = view::view_of(&t.conn, &t.sid).unwrap();
    let strip: Vec<String> = v.strip().iter().map(|r| view::line(r)).collect();
    assert!(strip.contains(&"Taxes: 40 of 100".to_string()), "{strip:?}");
    assert!(strip.contains(&"Treasury: 120 crowns".to_string()), "{strip:?}");
    assert!(!strip.iter().any(|l| l.starts_with("Exposure") || l.starts_with("The Watch")), "GM-only and hidden stay out of the strip: {strip:?}");
    assert!(v.rows.iter().any(|r| r.id == "exposure"), "the GM's view has all of them");
    for r in &v.rows {
        let reg = types::loaded();
        let ty = reg.get(&r.id).unwrap();
        assert_eq!(r.value, state::state_of(&t.conn, &t.sid).unwrap().value(&reg, ty, &r.owner), "{} on screen is {} in the engine", r.id, r.value);
    }
    let types_in_play = v.types.iter().filter(|x| x.in_play).count();
    assert_eq!(types_in_play, 11);
}

#[test]
fn a_branch_carries_the_numbers_as_they_stood() {
    let t = table(ALL_IN_PLAY);
    let l1 = t.say();
    t.player("Kit: raise(taxes, 10)");
    t.say();
    t.player("Kit: raise(taxes, 20)");
    let b = crate::branch::branch_session(&t.conn, crate::mods::ALL, &t.sid, Some(&l1)).unwrap();
    let reg = types::loaded();
    let ty = reg.get("taxes").unwrap();
    assert_eq!(state::state_of(&t.conn, &b.to).unwrap().value(&reg, ty, ""), 40, "the branch has the change made at its line and not the later one");
    assert_eq!(t.value("taxes", ""), 60);
}

// ------------------------------------------------------------ the Ambrel kingdom

const AMBREL_BUNDLE: &str = include_str!("../../../fixtures/trackers/ambrel-kingdom/bundle.json");
const AMBREL_PACK: &str = include_str!("../../../fixtures/trackers/ambrel-kingdom/packs/ambrel-trackers/trackers.json");
const AMBREL_PACK_MANIFEST: &str = include_str!("../../../fixtures/trackers/ambrel-kingdom/packs/ambrel-trackers/manifest.json");

fn scratch(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("kyma-trackers-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_bundle_carries_tracker_types_and_starting_values_through_export_and_import() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (a, b, out) = (scratch("rt-a"), scratch("rt-b"), scratch("rt-out"));
    std::fs::create_dir_all(a.join("ambrel-trackers")).unwrap();
    std::fs::write(a.join("ambrel-trackers/manifest.json"), AMBREL_PACK_MANIFEST).unwrap();
    std::fs::write(a.join("ambrel-trackers/trackers.json"), AMBREL_PACK).unwrap();
    let manifest: crate::bundles::Manifest = serde_json::from_str(AMBREL_BUNDLE).unwrap();
    // The pack loads through the loader and the trackers mod, from the packs folder.
    let report = crate::packs::load(crate::mods::ALL, vec![], std::slice::from_ref(&a), &[], false);
    let row = report.packs.iter().find(|p| p.name == "ambrel-trackers").expect("the loader lists the pack");
    assert_eq!((row.state.as_str(), row.for_mod.as_str()), ("loaded", "trackers"), "{:?} {:?}", row, report.errors);
    // Exported with the bundle, installed elsewhere, loaded again: the same types, links and starts.
    let folder = crate::bundles::export(&manifest, None, &a, &report.packs, &out).unwrap();
    assert!(folder.join("packs/ambrel-trackers/trackers.json").is_file(), "its tracker pack travels with it");
    let (back, _) = crate::bundles::import(&folder, &b).unwrap();
    assert_eq!(back, manifest);
    let read = |dir: &std::path::Path| -> types::Data {
        let (found, errs) = crate::packs::discover(dir);
        assert!(errs.is_empty(), "{errs:?}");
        let f = found.iter().find(|f| f.name() == "ambrel-trackers").expect("found");
        types::Data::parse(&f.texts.iter().find(|(n, _)| n.ends_with("trackers.json")).unwrap().1).unwrap()
    };
    let (before, after) = (read(&a), read(&b));
    assert_eq!(before, after, "types, links and starting values survive the round trip");
    assert_eq!((after.types.len(), after.links.len(), after.starts.len()), (7, 8, 6));
    assert_eq!(after.starts[0].value, types::Level::Word("wary".into()));
    // The bundle's setting puts exactly those trackers in play in a session that runs it.
    let t = table_with("", &[AMBREL_PACK]);
    let defs = crate::registry::all_defs(&crate::mods::rule_defs());
    let applied = crate::bundles::apply(&t.conn, &defs, &manifest).unwrap();
    crate::registry::set_bundle(&t.conn, &t.sid, Some(&applied.id)).unwrap();
    let reg = types::loaded();
    let mut used = used_ids(&t.conn, &t.sid, &reg);
    used.sort();
    assert_eq!(used, ["exposure", "faith", "grain", "popularity", "relationship", "taxes", "treasury", "unrest"]);
    types::clear_overlays();
    for x in [a, b, out] {
        let _ = std::fs::remove_dir_all(x);
    }
}

#[test]
fn running_a_kingdom_pushes_and_pulls_without_it_coming_apart() {
    let t = table_with("", &[AMBREL_PACK]);
    let manifest: crate::bundles::Manifest = serde_json::from_str(AMBREL_BUNDLE).unwrap();
    let defs = crate::registry::all_defs(&crate::mods::rule_defs());
    let applied = crate::bundles::apply(&t.conn, &defs, &manifest).unwrap();
    crate::registry::set_bundle(&t.conn, &t.sid, Some(&applied.id)).unwrap();
    let v = |id: &str| t.value(id, "");
    assert_eq!((v("treasury"), v("grain"), v("popularity"), v("unrest"), v("faith"), v("exposure"), v("taxes")), (400, 60, 55, 25, 70, 5, 30));
    t.say();
    // The Regent raises the levy to recast the Wyrmwall bells: treasury up, the commons sour.
    t.player("Iselin: raise(taxes, 20, why=the Wyrmwall bells must be recast)");
    // (taxes +20 -> popularity -10 -> unrest +5 -> popularity -3 more: the loop goes round once.)
    assert_eq!((v("taxes"), v("treasury"), v("popularity"), v("unrest")), (50, 440, 42, 30));
    // A barge sinks on the Salt Road: grain falls, hungry people riot, the riots sour the commons,
    // and a GM-only number the story never touched moves by rule.
    t.model("Ruven Teague: spend(grain, 45, why=a barge sank at the Salt Gate)");
    assert_eq!(v("grain"), 15, "grain below 20 is scarce");
    assert_eq!(v("unrest"), 87, "unrest crossed 60 and 85 (rioting)");
    assert!(v("popularity") < 45 && v("exposure") > 5, "unrest pushed popularity down and exposure up");
    let reg = types::loaded();
    let crossings: Vec<String> = state::state_of(&t.conn, &t.sid)
        .unwrap()
        .log
        .iter()
        .filter_map(|l| if let Event::Cross { line, .. } = &l.event { Some(line.clone()) } else { None })
        .collect();
    assert!(crossings.iter().any(|l| l.contains("rationing loaves")) && crossings.iter().any(|l| l.contains("foundry gates")), "{crossings:?}");
    // The table can't be talked into emptying a stock past zero or a number past its range.
    assert_eq!(t.model("Ruven Teague: spend(treasury, 5000)").refused[0].1.reason, "short");
    assert_eq!(t.model("Ruven Teague: raise(unrest, 90)").refused[0].1.reason, "above-ceiling");
    assert_eq!(t.model("Ruven Teague: raise(exposure, 10)").refused[0].1.reason, "not-yours", "the crown's secret moves by rules alone");
    // Push it all the way: the realm comes apart as a story event, and play goes on.
    assert_eq!(t.model("Ruven Teague: raise(unrest, 13)").done.len(), 1);
    assert_eq!(v("unrest"), 100);
    let lines: Vec<String> = state::state_of(&t.conn, &t.sid).unwrap().log.iter().filter_map(|l| if let Event::Cross { line, .. } = &l.event { Some(line.clone()) } else { None }).collect();
    assert!(lines.iter().any(|l| l.contains("open revolt")), "{lines:?}");
    let hist = chat::messages(&t.conn, &t.sid).unwrap();
    assert!(gate::state_blocks(crate::mods::ALL, &t.conn, &t.sid, &t.wren, "Wren", &hist).contains("open revolt"), "the model hears it as a line in the scene");
    assert_eq!(t.player("Iselin: lower(taxes, 30, why=the Regent relents)").done.len(), 1, "no game over: the gate still takes claims");
    assert_eq!(reg.get("unrest").unwrap().thresholds.len(), 3);
}
