//! The powers mod's tests: needs and costs checked with refusals in words, a
//! limit per scene and per rest, a growth rule that fires once for each
//! `count`, a loss, effects handed to the trackers, a rewind that takes a
//! spend back, and the card's abilities in and out. Each test loads its own
//! packs (`use_packs`), so none touches the process-wide overlays.

use rusqlite::Connection;

use super::types::Data;
use super::*;
use crate::claims::parse_line;

/// Three stocks and a number, on top of the trackers base.
const TRACKERS: &str = r#"{
  "name": "test-resources", "extends": "trackers-base",
  "types": [
    {"id":"faith","label":"Faith","shape":"stock","unit":"points","start":3,"owner":"character","shown":"player","meaning":"The gods' favour a person has stored."},
    {"id":"memory","label":"Memory","shape":"stock","unit":"memories","start":4,"owner":"character","shown":"player","meaning":"Remembrance a chimer can spend."},
    {"id":"stamina","label":"Stamina","shape":"stock","unit":"breaths","start":6,"owner":"character","shown":"player","meaning":"Wind and strength for hard work."}
  ]
}"#;

const POWERS: &str = r#"{
  "name": "test-powers",
  "abilities": [
    {"id":"chime-warmth","label":"Chime of Warmth","kind":"spell","meaning":"A struck chime warms a hearth or a cold hand.",
     "needs":[{"tracker":"faith","min":"1"}],"cost":[{"tracker":"memory","spend":1}],
     "effect":["{actor}: lower(agitation@{target}, 5, why=soothed by the chime)"],"limit":{"per":"scene","uses":2}},
    {"id":"smite","label":"Smite","kind":"miracle","meaning":"The god answers with light.","cost":[{"tracker":"faith","spend":2}],"limit":{"per":"rest","uses":1}},
    {"id":"forbidden-chord","label":"The Forbidden Chord","kind":"art","meaning":"A chord that was struck from the liturgy.","cost":[{"tracker":"corruption","raise":5}]},
    {"id":"swordwork","label":"Swordwork","kind":"skill","meaning":"Fighting with a blade.","rating":{"steps":["novice","skilled","expert"]},"dc":12},
    {"id":"lunge","label":"Lunge","kind":"technique","meaning":"A hard thrust.","needs":[{"hands":1}],"cost":[{"tracker":"stamina","spend":2}]},
    {"id":"sing","label":"Sung Blessing","kind":"spell","meaning":"A blessing sung aloud.","needs":[{"voice":true}]},
    {"id":"prayer","label":"Hour Prayer","kind":"miracle","meaning":"A prayer to the Hour.","needs":[{"item":"holy symbol","say":"A prayer wants a holy symbol in hand."}]}
  ],
  "growth": [
    {"ability":"swordwork","on":"use","when":"danger","count":3,"step":1,"note":"the blade starts to feel like part of the hand"},
    {"ability":"swordwork","on":"training","count":2,"step":1},
    {"ability":"swordwork","on":"loss","step":-1},
    {"ability":"chime-warmth","on":"reward","teaches":true,"step":1},
    {"ability":"smite","on":"milestone","label":"vow kept","count":1,"step":1}
  ]
}"#;

struct Table {
    conn: Connection,
    sid: String,
    wren: String,
}

fn card(name: &str, powers: &str) -> String {
    format!(r#"{{"spec":"chara_card_v2","spec_version":"2.0","data":{{"name":"{name}","description":"","extensions":{{"kyma":{{"powers":{powers}}}}}}}}}"#)
}

fn table(in_play: &str) -> Table {
    table_with(in_play, r#"[{"id":"chime-warmth","rank":1},{"id":"swordwork","rank":1},{"id":"smite","rank":1},{"id":"forbidden-chord","rank":1},{"id":"lunge","rank":1},{"id":"sing","rank":1},{"id":"prayer","rank":1}]"#)
}

fn table_with(in_play: &str, powers: &str) -> Table {
    crate::trackers::types::use_packs(&[TRACKERS]);
    types::use_packs(&[POWERS]);
    let conn = Connection::open_in_memory().unwrap();
    crate::schemas::migrate(&conn).unwrap();
    let json = card("Wren", powers);
    let parsed = crate::library::parse_card(json.clone(), "json", "w.json".into(), json.into_bytes(), None).unwrap();
    let wren = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();
    let sid = chat::create_session(&conn, std::slice::from_ref(&wren), None, "Kit").unwrap().id;
    for (id, v) in [("powers.use", in_play), ("trackers.use", "faith,memory,stamina,corruption,hunger,agitation")] {
        let def = crate::registry::APP_DEFS.iter().find(|d| d.id == id).unwrap();
        crate::registry::set(&conn, def, crate::registry::Scope::App, "", Some(v), "app").unwrap();
    }
    Table { conn, sid, wren }
}

impl Table {
    fn say(&self) -> String {
        chat::append(&self.conn, &self.sid, "pc", None, "I do something.").unwrap().id
    }
    fn reply(&self) -> String {
        chat::append(&self.conn, &self.sid, "npc", Some(&self.wren), "She answers.").unwrap().id
    }
    fn model(&self, line: &str) -> gate::Pass {
        let at = self.reply();
        let c = parse_line(line).expect("a claim");
        gate::commit(crate::mods::ALL, &self.conn, &self.sid, "npc", Some(&at), Some(&self.wren), &[c], true).unwrap()
    }
    fn player(&self, line: &str) -> gate::Pass {
        let at = last_line(&self.conn, &self.sid);
        let c = parse_line(line).expect("a claim");
        gate::commit(crate::mods::ALL, &self.conn, &self.sid, "pc", at.as_deref(), Some(gate::PLAYER), &[c], false).unwrap()
    }
    fn state(&self) -> State {
        state_of(&self.conn, &self.sid).unwrap()
    }
    fn rank(&self, who: &str, ability: &str) -> Option<i64> {
        self.state().rank(who, ability)
    }
    fn tracker(&self, id: &str, owner: &str) -> i64 {
        let reg = crate::trackers::types::loaded();
        let t = reg.get(id).unwrap();
        crate::trackers::state::state_of(&self.conn, &self.sid).unwrap().value(&reg, t, owner)
    }
    fn history(&self, who: &str, ability: &str) -> Vec<String> {
        let st = self.state();
        let reg = types::loaded();
        st.history(who, ability).iter().filter_map(|l| view::event_pairs(&reg, &l.event)).map(|(k, t)| format!("{k} | {t}")).collect()
    }
}

const ALL: &str = "all";

/// Uses a pass made (its effects are claims of their own and count in `done` too).
fn n(p: &gate::Pass) -> usize {
    p.done.iter().filter(|c| c.contains(": use(")).count()
}

#[test]
fn a_use_checks_pays_and_is_written_with_what_it_cost() {
    let t = table(ALL);
    assert_eq!(t.tracker("memory", "wren"), 4);
    let p = t.model("Wren: use(chime-warmth, target=Kit, why=Kit's hands are cold)");
    assert_eq!((n(&p), p.refused.len()), (1, 0), "{:?}", p.refused);
    assert_eq!(t.tracker("memory", "wren"), 3, "one memory spent, as the pack says");
    let h = t.history("wren", "chime-warmth");
    assert!(h.iter().any(|l| l.starts_with("use") && l.contains("paid 1 memory") && l.contains("on Kit")), "{h:?}");
    // The effect was handed to the trackers and judged there: Kit's agitation (10) fell by five.
    assert_eq!(t.tracker("agitation", "kit"), 5);
    // And a refused effect is kept in words by the mod that refused it (agitation floors at 0).
    t.player("Kit: new_scene()");
    t.model("Wren: use(chime-warmth, target=Kit)");
    assert_eq!(t.tracker("agitation", "kit"), 0);
    let p = t.model("Wren: use(chime-warmth, target=Kit)");
    assert_eq!(p.refused.len(), 1, "the effect that would take it under 0 is refused in the tracker's own words");
    assert_eq!(p.refused[0].1.reason, "below-floor");
    assert_eq!(t.tracker("memory", "wren"), 1, "the chime was struck and paid for all the same");
}

#[test]
fn what_the_card_does_not_carry_is_refused_in_words_and_recorded() {
    let t = table(ALL);
    let p = t.player("Kit: use(chime-warmth)");
    assert_eq!(p.refused.len(), 1);
    assert_eq!(p.refused[0].1.reason, "not-known");
    assert!(p.refused[0].1.say.contains("Kit doesn't know Chime of Warmth"), "{}", p.refused[0].1.say);
    let nobody = t.player("Brann: use(chime-warmth)");
    assert_eq!(nobody.refused[0].1.reason, "unknown-who");
    let nothing = t.model("Wren: use(moonbeam)");
    assert_eq!(nothing.refused[0].1.reason, "unknown-ability");
    assert!(nothing.refused[0].1.say.contains("In play here: chime-warmth"), "{}", nothing.refused[0].1.say);
    assert!(t.history("kit", "chime-warmth").iter().any(|l| l.starts_with("refused")), "never silent");
    assert_eq!(t.tracker("memory", "kit"), 4, "a refused use pays nothing");
}

#[test]
fn only_what_a_story_switches_on_is_in_play() {
    let t = table("swordwork");
    let p = t.model("Wren: use(chime-warmth)");
    assert_eq!(p.refused[0].1.reason, "not-in-play");
    assert!(p.refused[0].1.say.contains("In play here: swordwork"));
    let off = table("");
    assert!(!on(&off.conn, &off.sid));
    assert!(view::block(&off.conn, &off.sid, &[], Some("Wren")).is_empty());
}

#[test]
fn a_priest_who_is_out_of_faith_hits_a_refusal_with_the_number() {
    let t = table(ALL);
    assert_eq!(t.model("Wren: use(smite, why=the Hour answers)").done.len(), 1);
    assert_eq!(t.tracker("faith", "wren"), 1);
    // Smite is once per rest; the limit speaks before the cost does.
    let again = t.model("Wren: use(smite)");
    assert_eq!(again.refused[0].1.reason, "limit");
    assert!(again.refused[0].1.say.contains("used Smite 1 time this rest") && again.refused[0].1.say.contains("a proper rest"), "{}", again.refused[0].1.say);
    t.player("Kit: rest_up(Wren)");
    let short = t.model("Wren: use(smite)");
    assert_eq!(short.refused[0].1.reason, "short", "{:?}", short.refused);
    assert!(short.refused[0].1.say.contains("can't pay for Smite (2 faith)") && short.refused[0].1.say.contains("only 1 points on hand"), "{}", short.refused[0].1.say);
    assert_eq!(t.tracker("faith", "wren"), 1, "nothing was spent by the refusal");
}

#[test]
fn a_need_on_a_tracker_says_where_it_stands() {
    let t = table(ALL);
    t.model("Wren: spend(faith@Wren, 3)");
    assert_eq!(t.tracker("faith", "wren"), 0);
    let p = t.model("Wren: use(chime-warmth)");
    assert_eq!(p.refused[0].1.reason, "needs-tracker");
    assert!(p.refused[0].1.say.contains("needs Faith at 1 points or more, and it stands at 0 points"), "{}", p.refused[0].1.say);
}

#[test]
fn a_limit_comes_back_with_a_new_scene_and_a_rest_with_a_rest() {
    let t = table(ALL);
    assert_eq!(n(&t.model("Wren: use(chime-warmth)")), 1);
    assert_eq!(n(&t.model("Wren: use(chime-warmth)")), 1);
    let third = t.model("Wren: use(chime-warmth)");
    assert_eq!(third.refused[0].1.reason, "limit");
    assert!(third.refused[0].1.say.contains("2 times this scene") && third.refused[0].1.say.contains("a new scene"));
    t.player("Kit: new_scene()");
    assert_eq!(n(&t.model("Wren: use(chime-warmth)")), 1, "a new scene gave the uses back");
    // A per-rest limit does not come back with a scene.
    t.model("Wren: use(smite)");
    t.player("Kit: new_scene()");
    assert_eq!(t.model("Wren: use(smite)").refused[0].1.reason, "limit");
    t.player("Kit: rest_up(all)");
    assert_eq!(t.state().person("wren").unwrap().have.iter().find(|h| h.id == "smite").unwrap().used_rest, 0);
}

#[test]
fn a_cost_can_be_a_step_up_a_number_and_shows_in_the_history() {
    let t = table(ALL);
    assert_eq!(t.model("Wren: use(forbidden-chord)").done.len(), 1);
    assert_eq!(t.tracker("corruption", "wren"), 5);
    let h = t.history("wren", "forbidden-chord");
    assert!(h.iter().any(|l| l.contains("paid corruption +5")), "{h:?}");
}

#[test]
fn a_technique_needs_a_free_hand_and_spends_stamina() {
    let t = table(ALL);
    assert_eq!(t.model("Wren: use(lunge)").done.len(), 1, "no body kept: the hand can't be checked and the need holds");
    assert_eq!(t.tracker("stamina", "wren"), 4);
    assert_eq!(t.model("Wren: use(lunge)").done.len(), 1);
    assert_eq!(t.model("Wren: use(lunge)").done.len(), 1);
    let out = t.model("Wren: use(lunge)");
    assert_eq!(out.refused[0].1.reason, "short");
    assert!(out.refused[0].1.say.contains("(2 stamina)"), "{}", out.refused[0].1.say);
}

#[test]
fn a_skill_rolls_the_core_d20_with_its_rank_and_a_roll_never_rerolls() {
    let t = table(ALL);
    let p = t.model("Wren: use(swordwork, dc=14)");
    assert_eq!(p.done.len(), 1);
    let st = t.state();
    let use_ev = st.log.iter().find_map(|l| match &l.event {
        Event::Use { roll: Some(r), outcome, .. } => Some((r.clone(), outcome.clone())),
        _ => None,
    });
    let (r, outcome) = use_ev.expect("a skill use carries its roll");
    assert_eq!((r.modifier, r.dc), (1, 14));
    assert_eq!(r.total, r.die + 1);
    let want = if r.die == 20 { "critical" } else if r.die == 1 { "fumble" } else if r.total >= 14 { "success" } else if r.total >= 11 { "cost" } else { "failure" };
    assert_eq!(outcome, want);
    // The check is a line in the log, so a rewind past it takes the roll with it, and the same place rolls the same die.
    let checks: Vec<_> = chat::messages(&t.conn, &t.sid).unwrap().into_iter().filter(|m| m.kind == "check").collect();
    assert_eq!(checks.len(), 1);
    assert_eq!(crate::checks::of(&checks[0]).unwrap().die, r.die);
}

#[test]
fn growth_by_use_in_danger_fires_once_for_each_count_and_stops_at_the_top() {
    let t = table(ALL);
    for i in 1..=2 {
        t.model("Wren: use(swordwork, danger)");
        assert_eq!(t.rank("wren", "swordwork"), Some(1), "use {i}: not yet");
    }
    // A use not in danger does not count toward a danger rule.
    t.model("Wren: use(swordwork)");
    assert_eq!(t.rank("wren", "swordwork"), Some(1));
    t.model("Wren: use(swordwork, danger)");
    assert_eq!(t.rank("wren", "swordwork"), Some(2), "the third danger use: novice to skilled");
    let grew = t.state().log.iter().filter(|l| matches!(l.event, Event::Grew { .. })).count();
    assert_eq!(grew, 1, "the rule fired once");
    t.model("Wren: use(swordwork, danger)");
    t.model("Wren: use(swordwork, danger)");
    assert_eq!(t.rank("wren", "swordwork"), Some(2), "and starts over");
    t.model("Wren: use(swordwork, danger)");
    assert_eq!(t.rank("wren", "swordwork"), Some(3), "skilled to expert after three more");
    for _ in 0..6 {
        t.model("Wren: use(swordwork, danger)");
    }
    assert_eq!(t.rank("wren", "swordwork"), Some(3), "expert is the top");
    assert_eq!(t.state().log.iter().filter(|l| matches!(l.event, Event::Grew { .. })).count(), 2);
    // It shows mid-session, marked as grown, with the card's rank beside it.
    let v = view::view_of(&t.conn, &t.sid).unwrap();
    let row = v.people.iter().find(|p| p.key == "wren").unwrap().abilities.iter().find(|a| a.id == "swordwork").unwrap();
    assert!(row.grew && row.card_rank == Some(1) && row.rank == 3, "{row:?}");
    assert!(v.history.iter().any(|h| h.kind == "grew" && h.text.contains("rose from novice to skilled")), "{:?}", v.history.iter().map(|h| &h.text).collect::<Vec<_>>());
}

#[test]
fn training_milestones_and_rewards_count_by_the_packs_rules() {
    let t = table(ALL);
    t.player("Kit: train(swordwork, why=a week with the drill-sergeant)");
    assert_eq!(t.rank("wren", "swordwork"), Some(1), "one lesson is not two");
    let wrong = t.model("Wren: train(smite)");
    assert_eq!(wrong.refused[0].1.reason, "no-rule", "{:?}", wrong.refused);
    assert!(wrong.refused[0].1.say.contains("changes through training"), "{}", wrong.refused[0].1.say);
    // Training counted for Kit, who knows nothing: refused. Wren trains twice.
    t.model("Wren: train(swordwork)");
    t.model("Wren: train(swordwork)");
    assert_eq!(t.rank("wren", "swordwork"), Some(2));
    // A milestone by name earns smite a rank.
    t.model("Wren: milestone(vow kept)");
    assert_eq!(t.rank("wren", "smite"), Some(1), "smite has one rank only, so a milestone has nothing further to give");
    assert_eq!(t.state().log.iter().filter(|l| matches!(l.event, Event::Counted { .. })).count(), 3, "but it counted, and the history says so");
    let none = t.model("Wren: milestone(first blood)");
    assert_eq!(none.refused[0].1.reason, "no-rule");
}

#[test]
fn a_reward_teaches_someone_who_did_not_know_it_and_a_loss_takes_it_away() {
    let t = table_with(ALL, "[{\"id\":\"swordwork\",\"rank\":1}]");
    assert_eq!(t.rank("wren", "chime-warmth"), None);
    let p = t.model("Wren: reward(chime-warmth, why=the Hour's gift)");
    assert_eq!(p.done.len(), 1);
    assert_eq!(t.rank("wren", "chime-warmth"), Some(1));
    let v = view::view_of(&t.conn, &t.sid).unwrap();
    let row = v.people.iter().find(|p| p.key == "wren").unwrap().abilities.iter().find(|a| a.id == "chime-warmth").unwrap();
    assert!(row.learned_here && row.grew && row.card_rank.is_none());
    assert_eq!(n(&t.model("Wren: use(chime-warmth)")), 1, "and it can be used");
    // A loss takes a rank, and the last rank takes the ability.
    t.model("Wren: lose(swordwork, why=the curse)");
    let st = t.state();
    assert!(st.rank("wren", "swordwork").is_none() && st.person("wren").unwrap().lost.contains(&"swordwork".to_string()));
    let p = t.model("Wren: use(swordwork)");
    assert_eq!(p.refused[0].1.reason, "lost");
    assert!(p.refused[0].1.say.contains("no longer has Swordwork"));
}

#[test]
fn rewinding_a_line_takes_its_spend_its_use_and_its_growth_back() {
    let t = table(ALL);
    let before = t.say();
    t.model("Wren: use(swordwork, danger)");
    t.model("Wren: use(swordwork, danger)");
    let mid = chat::messages(&t.conn, &t.sid).unwrap().last().unwrap().id.clone();
    t.model("Wren: use(chime-warmth)");
    t.model("Wren: use(swordwork, danger)");
    assert_eq!((t.tracker("memory", "wren"), t.rank("wren", "swordwork")), (3, Some(2)));
    chat::rewind_to(&t.conn, &t.sid, &mid).unwrap();
    assert_eq!(t.tracker("memory", "wren"), 4, "the spend went with its line");
    assert_eq!(t.rank("wren", "swordwork"), Some(1), "so did the growth the third use caused");
    chat::rewind_to(&t.conn, &t.sid, &before).unwrap();
    assert!(t.state().log.is_empty(), "everything tied to the lines after it is gone");
}

#[test]
fn table_authority_can_use_what_the_gate_refused_and_the_override_is_kept() {
    let t = table(ALL);
    let seat = gate::Seat { id: "erah".into(), name: "Erah".into(), table_authority: true };
    let at = t.say();
    let c = parse_line("Kit: use(chime-warmth)").unwrap();
    let was = gate::force(crate::mods::ALL, &t.conn, &t.sid, Some(&at), &seat, &c).unwrap();
    assert_eq!(was.unwrap().reason, "not-known");
    assert_eq!(t.rank("kit", "chime-warmth"), Some(1), "the table taught it for the moment");
    assert_eq!(t.tracker("memory", "kit"), 3);
    assert_eq!(gate::overrides(&t.conn, &t.sid).unwrap().len(), 1);
}

#[test]
fn the_model_hears_what_the_speaker_can_do_and_what_it_costs() {
    let t = table(ALL);
    t.model("Wren: use(chime-warmth)");
    let msgs = chat::messages(&t.conn, &t.sid).unwrap();
    let b = view::block(&t.conn, &t.sid, &msgs, Some("Wren"));
    assert!(b.contains("[chime-warmth] Chime of Warmth (spell)") && b.contains("Costs 1 memory") && b.contains("Limit 2 per scene; 1 left."), "{b}");
    assert!(b.contains("[swordwork] Swordwork (skill, novice (1 of 3))"), "{b}");
    assert!(b.contains("Just happened") && b.contains("Wren used Chime of Warmth"), "{b}");
    assert!(b.contains("<ACTIONS>") && b.contains("use(ability, target=Name"), "{b}");
    // Another speaker is not told Wren's list.
    assert!(!view::block(&t.conn, &t.sid, &msgs, Some("Kit")).contains("[chime-warmth]"), "another speaker is not told Wren's list (only that she did something)");
    let table_block = view::block(&t.conn, &t.sid, &msgs, None);
    assert!(table_block.contains("Wren can do"), "{table_block}");
}

#[test]
fn a_voice_and_an_item_are_checked_only_where_the_body_shows_them() {
    let t = table(ALL);
    // No body kept: a voice holds; an item can't be shown, and the refusal says so.
    assert_eq!(t.model("Wren: use(sing)").done.len(), 1);
    let p = t.model("Wren: use(prayer)");
    assert_eq!(p.refused[0].1.reason, "needs-item");
    assert_eq!(p.refused[0].1.say, "A prayer wants a holy symbol in hand.", "the pack's own words win");
}

#[test]
fn the_card_carries_abilities_and_a_pack_that_is_not_loaded_still_shows() {
    let json = card("Wren", r#"[{"id":"swordwork","rank":2,"progress":{"swordwork:use:danger:-":2}},{"id":"gone-art","rank":1}]"#);
    let held = state::card_powers(&json);
    assert_eq!(held.len(), 2);
    assert_eq!(held[0].progress.get("swordwork:use:danger:-"), Some(&2));
    types::use_packs(&[POWERS]);
    let sheet = view::card_sheet(&json);
    assert!(sheet[0].known && sheet[0].rank_text.starts_with("skilled"));
    assert!(!sheet[1].known && sheet[1].meaning.contains("isn't loaded"));
}

#[test]
fn progress_the_card_carried_counts_toward_the_next_step() {
    let t = table_with(ALL, r#"[{"id":"swordwork","rank":1,"progress":{"swordwork:use:danger:-":2}}]"#);
    t.model("Wren: use(swordwork, danger)");
    assert_eq!(t.rank("wren", "swordwork"), Some(2), "two carried plus one");
}

#[test]
fn a_bad_pack_is_a_problem_with_its_reason_and_a_rule_for_nothing_is_a_warning() {
    let bad = Data::parse(r#"{"abilities":[{"id":"x","label":"X","kind":"skill","meaning":"m"}]}"#);
    assert!(bad.unwrap_err().contains("rated"));
    let warn = Data::parse(r#"{"name":"w","abilities":[],"growth":[{"ability":"nothing","on":"use"}]}"#).unwrap();
    let reg = types::Registry { packs: vec![warn] };
    assert!(reg.warnings().iter().any(|w| w.contains("names nothing")), "{:?}", reg.warnings());
}

// ------------------------------------------------------------ the Ambrel arts

const ARTS_BUNDLE: &str = include_str!("../../../fixtures/powers/ambrel-arts/bundle.json");
const ARTS_PACK: &str = include_str!("../../../fixtures/powers/ambrel-arts/packs/ambrel-arts/powers.json");
const ARTS_MANIFEST: &str = include_str!("../../../fixtures/powers/ambrel-arts/packs/ambrel-arts/manifest.json");
const ARTS_RESOURCES: &str = include_str!("../../../fixtures/powers/ambrel-arts/packs/ambrel-resources/trackers.json");

#[test]
fn the_ambrel_arts_pack_loads_and_its_bundle_puts_abilities_in_play() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let dir = std::env::temp_dir().join(format!("kyma-powers-arts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("ambrel-arts")).unwrap();
    std::fs::write(dir.join("ambrel-arts/manifest.json"), ARTS_MANIFEST).unwrap();
    std::fs::write(dir.join("ambrel-arts/powers.json"), ARTS_PACK).unwrap();
    let report = crate::packs::load(crate::mods::ALL, vec![], std::slice::from_ref(&dir), &[], false);
    let row = report.packs.iter().find(|p| p.name == "ambrel-arts").expect("the loader lists the pack");
    assert_eq!((row.state.as_str(), row.for_mod.as_str()), ("loaded", "powers"), "{:?} {:?}", row, report.errors);
    let data = Data::parse(ARTS_PACK).unwrap();
    assert_eq!((data.abilities.len(), data.growth.len()), (13, 14));
    // The bundle's settings put those abilities and their resources in play.
    let t = table_with("", "[]");
    types::use_packs(&[ARTS_PACK]);
    crate::trackers::types::use_packs(&[ARTS_RESOURCES]);
    let manifest: crate::bundles::Manifest = serde_json::from_str(ARTS_BUNDLE).unwrap();
    let defs = crate::registry::all_defs(&crate::mods::rule_defs());
    let applied = crate::bundles::apply(&t.conn, &defs, &manifest).unwrap();
    crate::registry::set_bundle(&t.conn, &t.sid, Some(&applied.id)).unwrap();
    let reg = types::loaded();
    let ids = used_ids(&t.conn, &t.sid, &reg);
    assert_eq!(ids.len(), 13, "{ids:?}");
    types::clear_overlays();
    crate::trackers::types::clear_overlays();
    let _ = std::fs::remove_dir_all(dir);
}
