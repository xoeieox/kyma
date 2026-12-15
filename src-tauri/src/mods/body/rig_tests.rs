//! M4 rigs: Tentacled and Construct bodies through the gate, the body facet,
//! and a monster entering a fight on its kind's rig.

use serde_json::json;
use std::collections::BTreeMap;

use super::claims::parse_line;
use super::rig::{self, Rig};
use super::rules::{judge, Verdict};
use super::state::{Event, Kind, Range, State};

fn scene(rig: Option<&str>) -> State {
    let mut s = State { on: true, ..Default::default() };
    s.apply(&Event::Enter { id: "oct".into(), name: "Octo".into(), rig: rig.map(str::to_string) }, 0, "engine", "");
    s.apply(&Event::Enter { id: "vol".into(), name: "Vol".into(), rig: None }, 0, "engine", "");
    s
}

fn run(s: &mut State, line: &str) -> Verdict {
    let v = judge(s, &parse_line(line).unwrap(), None);
    if v.ok() {
        for e in &v.events {
            s.apply(e, 0, "gm", line);
        }
    }
    v
}

fn reason(v: &Verdict) -> &str {
    v.refusal.as_ref().map(|r| r.reason.as_str()).unwrap_or("ok")
}

fn construct(on: &[(&str, &str)]) -> State {
    let mut s = scene(Some("construct"));
    let mounts: BTreeMap<String, String> = on.iter().map(|(a, m)| (a.to_string(), m.to_string())).collect();
    let parts = rig::mounted(rig::get("construct").unwrap(), &mounts).unwrap();
    s.apply(&Event::Parts { id: "oct".into(), parts, port: false }, 0, "gm", "");
    s
}

// ───────────────────────── tentacled ─────────────────────────

#[test]
fn a_tentacled_body_enters_with_its_tentacles_and_no_hands() {
    let s = scene(Some("tentacled"));
    let b = s.body("oct").unwrap();
    assert_eq!(b.rig, "tentacled");
    assert_eq!(b.parts.len(), 8);
    assert_eq!(b.parts[0].id, "tentacle_1");
    assert_eq!(b.parts[0].attrs.get("length").map(String::as_str), Some("150 cm"));
    assert!(!b.has(super::pack::base(), "hand_r"), "no hands on this rig");
    assert!(b.has(super::pack::base(), "head"));
    assert_eq!(rig::grips(b).len(), 8);
    assert_eq!(b.support(super::pack::base()).len(), 8, "standing on every tentacle");
}

#[test]
fn coiling_is_a_grip_that_holds_and_takes_a_free_tentacle() {
    let mut s = scene(Some("tentacled"));
    run(&mut s, "Octo: step(toward=Vol)");
    assert_eq!(reason(&run(&mut s, "Octo: coil(tentacle_2 -> Vol.wrist_l)")), "ok");
    assert!(s.contacts.iter().any(|c| c.from == "oct" && c.limb == "tentacle_2" && matches!(c.kind, Kind::Holds)));
    assert_eq!(reason(&run(&mut s, "Vol: punch(hand_l -> Octo.head)")), "limb-held", "a coiled wrist is held like a gripped one");
    // "hand" on a body with none is its next free grip.
    assert_eq!(reason(&run(&mut s, "Octo: grab(hand -> Vol.wrist_r)")), "ok");
    let used: Vec<&str> = s.contacts.iter().filter(|c| c.from == "oct").map(|c| c.limb.as_str()).collect();
    assert_eq!(used.len(), 2);
    assert!(!used.contains(&"hand_r"));
    // A tentacle that grips comes off the ground.
    assert!(s.body("oct").unwrap().lifted.contains(&"tentacle_2".to_string()));
}

#[test]
fn a_long_reach_takes_hold_from_farther_than_arms_do() {
    let mut s = scene(Some("tentacled"));
    s.apply(&Event::Range { a: "oct".into(), b: "vol".into(), range: Range::Near }, 0, "gm", "");
    assert_eq!(reason(&run(&mut s, "Octo: grab(tentacle_1 -> Vol.wrist_l)")), "out-of-reach", "an ordinary tentacle reaches as far as an arm");
    let mut parts = s.body("oct").unwrap().parts.clone();
    parts[0].attrs.insert("reach".into(), "near".into());
    s.apply(&Event::Parts { id: "oct".into(), parts, port: false }, 0, "gm", "");
    assert_eq!(reason(&run(&mut s, "Vol: grab(hand_r -> Octo.head)")), "out-of-reach", "Vol's arm still doesn't reach");
    assert_eq!(reason(&run(&mut s, "Octo: grab(tentacle_1 -> Vol.wrist_l)")), "ok");
}

#[test]
fn postures_check_against_the_rig() {
    let mut s = scene(Some("tentacled"));
    assert_eq!(reason(&run(&mut s, "Octo: kneel()")), "rig-posture");
    assert_eq!(reason(&run(&mut s, "Octo: assume(prone)")), "ok");
    assert_eq!(s.body("oct").unwrap().support(super::pack::base()), vec!["head"]);
}

#[test]
fn every_tentacle_busy_means_no_free_grip() {
    let mut s = scene(Some("tentacled"));
    let one = rig::limbs(rig::get("tentacled").unwrap().limbs.as_ref().unwrap(), 1, None, None);
    s.apply(&Event::Parts { id: "oct".into(), parts: one, port: false }, 0, "gm", "");
    run(&mut s, "Octo: step(toward=Vol)");
    assert_eq!(reason(&run(&mut s, "Octo: grab(hand -> Vol.wrist_l)")), "support-limb-committed", "its one tentacle holds it up");
    assert_eq!(reason(&run(&mut s, "Octo: assume(prone)")), "ok");
    assert_eq!(reason(&run(&mut s, "Octo: grab(hand -> Vol.wrist_l)")), "ok");
    assert_eq!(reason(&run(&mut s, "Octo: draw(knife)")), "hand-full");
}

// ───────────────────────── construct ─────────────────────────

#[test]
fn a_module_goes_only_on_a_mount_of_its_size() {
    let r = rig::get("construct").unwrap();
    let on = |a: &str, m: &str| rig::mounted(r, &BTreeMap::from([(a.to_string(), m.to_string())]));
    assert!(on("arm_l", "claw").is_ok());
    assert!(on("arm_l", "legs").unwrap_err().contains("takes medium"));
    assert!(on("tail", "claw").unwrap_err().contains("no mount point"));
    assert!(on("arm_l", "wings").unwrap_err().contains("no module"));
}

#[test]
fn the_modules_weigh_no_more_than_the_chassis_carries() {
    let light = Rig { carry_kg: Some(20.0), ..rig::get("construct").unwrap().clone() };
    let two = BTreeMap::from([("arm_l".to_string(), "claw".to_string()), ("arm_r".to_string(), "claw".to_string())]);
    assert!(rig::mounted(&light, &two).is_ok(), "16 kg");
    let three = BTreeMap::from([("arm_l".to_string(), "claw".to_string()), ("arm_r".to_string(), "claw".to_string()), ("back".to_string(), "power_cell".to_string())]);
    let e = rig::mounted(&light, &three).unwrap_err();
    assert!(e.contains("36 kg") && e.contains("20 kg"), "{e}");
}

#[test]
fn a_construct_grips_with_its_claws_and_moves_on_its_treads() {
    let mut s = construct(&[("arm_r", "claw"), ("base", "treads"), ("head", "sensor")]);
    let b = s.body("oct").unwrap();
    assert_eq!(rig::grips(b), vec!["arm_r"]);
    assert_eq!(rig::movers(b), vec!["base"]);
    assert_eq!(reason(&run(&mut s, "Octo: step(toward=Vol)")), "ok");
    assert_eq!(reason(&run(&mut s, "Octo: grab(hand -> Vol.wrist_l)")), "ok");
    assert!(s.contacts.iter().any(|c| c.from == "oct" && c.limb == "arm_r"));
    assert_eq!(reason(&run(&mut s, "Octo: assume(sitting)")), "rig-posture");
}

#[test]
fn a_lost_module_takes_its_grip_or_move_with_it() {
    let mut s = construct(&[("arm_r", "claw"), ("base", "treads")]);
    let left: Vec<_> = s.body("oct").unwrap().parts.iter().filter(|x| x.id != "base").cloned().collect();
    s.apply(&Event::Parts { id: "oct".into(), parts: left, port: false }, 0, "gm", "");
    assert_eq!(reason(&run(&mut s, "Octo: step(toward=Vol)")), "cant-move");
    let none: Vec<_> = s.body("oct").unwrap().parts.iter().filter(|x| x.id != "arm_r").cloned().collect();
    s.apply(&Event::Parts { id: "oct".into(), parts: none, port: false }, 0, "gm", "");
    assert_eq!(reason(&run(&mut s, "Octo: draw(knife)")), "hand-full", "no claw, nothing to hold it with");
}

#[test]
fn fitting_a_module_in_play_keeps_the_build_straight() {
    let s = construct(&[("arm_r", "claw")]);
    let b = s.body("oct").unwrap();
    let parts = rig::fit(b, Some("arm_l"), "weapon_mount").unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts.iter().find(|x| x.id == "arm_l").unwrap().attrs.get("adds").map(String::as_str), Some("weapon"));
    assert!(rig::fit(b, Some("arm_r"), "claw").unwrap_err().contains("already has"));
    assert!(rig::fit(b, Some("base"), "claw").unwrap_err().contains("takes large"));
    assert_eq!(rig::fit(b, None, "claw").unwrap().iter().filter(|x| x.def == "claw").map(|x| x.id.as_str()).collect::<Vec<_>>(), ["arm_l", "arm_r"], "the first free mount of its size");
    assert!(rig::fit(s.body("vol").unwrap(), Some("arm_r"), "claw").is_err(), "a humanoid has no mount points");
}

// ───────────────────────── the body facet ─────────────────────────

#[test]
fn the_rig_section_is_checked_and_tidied() {
    let c = |v| rig::check_section("rig", &v);
    assert_eq!(c(json!("tentacled")).unwrap(), json!({"rig": "tentacled"}));
    assert_eq!(c(json!({"rig": "Tentacled", "limbs": "6", "length": "300 cm", "reach": "Near"})).unwrap(), json!({"rig": "tentacled", "limbs": 6, "length": 300, "reach": "near"}));
    assert!(c(json!({"rig": "tentacled", "limbs": 40})).unwrap_err().contains("1 to 16"));
    assert!(c(json!({"rig": "tentacled", "reach": "miles"})).unwrap_err().contains("isn't a reach"));
    assert!(c(json!({"rig": "plant"})).unwrap_err().contains("no rig called"));
    assert!(c(json!({"rig": "construct", "mount.base": "claw"})).unwrap_err().contains("takes large"));
    assert_eq!(c(json!({"rig": "construct", "mount.base": "treads", "mount.head": "none"})).unwrap(), json!({"rig": "construct", "mount.base": "treads"}));
    assert!(c(json!({"rig": "humanoid", "limbs": 3})).is_err());
    assert!(rig::check_section("parts", &json!({"list": "no_such_part"})).unwrap_err().contains("no_such_part"));
    assert_eq!(rig::check_section("gear", &json!({"list": " Rusty sword ,, shield"})).unwrap(), json!({"list": "Rusty sword, shield"}));
}

#[test]
fn the_body_slot_lists_every_rig_and_mount() {
    let f = rig::facet();
    assert_eq!(f.slot, "body");
    let rig_sec = &f.sections[0];
    assert!(rig_sec.drafted && !f.sections[1].drafted);
    let rig_field = rig_sec.fields.iter().find(|x| x.id == "rig").unwrap();
    assert_eq!(rig_field.values, ["humanoid", "tentacled", "construct", "quadruped", "serpent", "winged", "many_limbed", "swarm"]);
    assert!(rig_sec.ask.contains("\"members\"") && rig_sec.fields.iter().any(|x| x.id == "flies"));
    let base = rig_sec.fields.iter().find(|x| x.id == "mount.base").unwrap();
    assert!(base.values.contains(&"treads".to_string()) && !base.values.contains(&"claw".to_string()));
    assert!(rig_sec.ask.contains("construct.base"));
    assert_eq!(rig::json_in("Sure: {\"rig\": \"tentacled\", \"limbs\": 8} done"), Some(json!({"rig": "tentacled", "limbs": 8})));
}

#[test]
fn a_kinds_facet_builds_the_body_it_enters_on() {
    let sheet = crate::encounter::CombatSheet::default();
    let none = super::fight::built(None, &sheet);
    assert!(none.rig.is_none() && none.parts.is_none() && none.held.is_empty(), "no facet: the humanoid, as before");
    let facet = json!({"rig": {"rig": "tentacled", "limbs": 3, "reach": "near"}, "gear": {"list": "knife, longsword"}});
    let b = super::fight::built(Some(&facet), &sheet);
    assert_eq!(b.rig.as_deref(), Some("tentacled"));
    let parts = b.parts.unwrap();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[2].attrs.get("reach").map(String::as_str), Some("near"));
    assert_eq!(b.held.iter().map(|h| (h.item.as_str(), h.hands.clone())).collect::<Vec<_>>(), [("knife", vec!["tentacle_1".to_string()]), ("longsword", vec!["tentacle_2".to_string()])], "gear goes in its grips (D-219)");
    let bot = json!({"rig": {"rig": "construct", "mount.arm_r": "claw", "mount.base": "legs"}, "gear": {"list": "knife, dagger"}});
    let b = super::fight::built(Some(&bot), &sheet);
    assert_eq!(b.held.len(), 1, "one claw, one thing held");
    assert_eq!(b.held[0].hands, ["arm_r"]);
}

#[test]
fn a_monster_enters_a_fight_on_its_kinds_rig() {
    use crate::encounter;
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::schemas::migrate(&conn).unwrap();
    conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES ('s', 'T', 'Mara', 'x', 'x')", []).unwrap();
    crate::body::track(&conn, "s", true).unwrap();
    let k = crate::kinds::save(&conn, &crate::kinds::Kind { name: "Reef horror".into(), facets: json!({"body": {"rig": {"rig": "tentacled", "limbs": 6}, "gear": {"list": "knife"}}}), ..Default::default() }).unwrap();
    let ent = |id: &str, name: &str, side, kind_id: Option<String>| encounter::Entrant { id: id.into(), name: name.into(), side, sheet: encounter::CombatSheet::default(), zone: encounter::Zone::Near, initiative: 10, note: String::new(), kyma: false, kind_id, hp: None };
    let start = encounter::Event::Start { entrants: vec![ent("player", "Mara", encounter::Side::Party, None), ent("rh", "Reef horror", encounter::Side::Opposition, Some(k.id.clone()))], dm: false };
    let line = encounter::log(&conn, "s", None, start).unwrap();
    encounter::Link::started(&super::Bodies, &conn, "s", &line.id, &[("rh".into(), "Reef horror".into())]).unwrap();
    let s = super::state_of(&conn, "s").unwrap();
    let b = s.body("rh").unwrap();
    assert_eq!(b.rig, "tentacled");
    assert_eq!(b.parts.len(), 6);
    assert_eq!(b.held.iter().map(|h| h.item.as_str()).collect::<Vec<_>>(), ["knife"]);
    assert_eq!(b.held[0].hands, ["tentacle_1"]);
}

#[test]
fn the_table_fits_and_takes_off_modules_by_mount() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::schemas::migrate(&conn).unwrap();
    conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES ('s', 'T', 'Mara', 'x', 'x')", []).unwrap();
    crate::body::track(&conn, "s", true).unwrap();
    super::write(&conn, "s", "engine", None, "", &Event::Enter { id: "bot".into(), name: "Bot".into(), rig: Some("construct".into()) }).unwrap();
    let row = |part: &str, at: Option<&str>| super::port::Row { part: part.into(), count: None, attrs: at.map(|a| BTreeMap::from([("at".to_string(), json!(a))])).unwrap_or_default(), text: None };
    super::add_parts(&conn, "s", "bot", &row("claw", Some("arm_l"))).unwrap();
    super::add_parts(&conn, "s", "bot", &row("claw", None)).unwrap();
    super::add_parts(&conn, "s", "bot", &row("Treads", None)).unwrap();
    assert!(super::add_parts(&conn, "s", "bot", &row("legs", None)).unwrap_err().contains("already has"), "the one large mount is taken");
    let s = super::state_of(&conn, "s").unwrap();
    assert_eq!(rig::grips(s.body("bot").unwrap()), ["arm_l", "arm_r"]);
    super::remove_parts(&conn, "s", "bot", "arm_l").unwrap();
    let s = super::state_of(&conn, "s").unwrap();
    assert_eq!(rig::grips(s.body("bot").unwrap()), ["arm_r"], "only the module on that mount came off");
}

#[test]
fn the_block_says_what_a_body_is_built_on() {
    let mut s = scene(Some("tentacled"));
    s.apply(&Event::Hold { id: "oct".into(), held: super::state::Held { item: "knife".into(), label: "knife".into(), hands: vec!["tentacle_1".into()] } }, 0, "gm", "");
    let s2 = construct(&[("arm_r", "claw")]);
    let text = format!("{}\n{}", super::block(&s, None, &[]), super::block(&s2, None, &[]));
    println!("{text}");
    assert!(text.contains("Octo (tentacled body): standing"));
    assert!(text.contains("tentacle (1)"));
    assert!(!text.contains("airborne"), "a construct with nothing to move on rests on its chassis");
}

// ───────────────────────── quadruped, serpent, winged ─────────────────────────

fn on(rig: &str) -> State {
    let mut s = scene(Some(rig));
    s.apply(&Event::Range { a: "oct".into(), b: "vol".into(), range: Range::Adjacent }, 0, "gm", "");
    s
}

#[test]
fn a_quadruped_stands_on_four_paws_bites_and_kicks_but_holds_nothing() {
    let mut s = on("quadruped");
    let b = s.body("oct").unwrap();
    assert!(b.has(super::pack::base(), "forepaw_l") && b.has(super::pack::base(), "hindpaw_r") && !b.has(super::pack::base(), "hand_r"));
    assert_eq!(b.support(super::pack::base()).len(), 4);
    assert_eq!(reason(&run(&mut s, "Octo: draw(knife)")), "hand-full", "a wolf can't hold a sword (D-219)");
    assert_eq!(reason(&run(&mut s, "Octo: grab(Vol.forearm_l)")), "ok", "it takes hold with its jaws");
    assert!(s.contacts.iter().any(|c| c.from == "oct" && c.limb == "head" && matches!(c.kind, Kind::Holds)));
    assert_eq!(reason(&run(&mut s, "Octo: kick(foot -> Vol.knee_l)")), "ok");
    assert_eq!(reason(&run(&mut s, "Octo: kneel()")), "rig-posture");
    assert_eq!(reason(&run(&mut s, "Octo: sit()")), "ok");
    assert_eq!(s.body("oct").unwrap().support(super::pack::base()), vec!["hindpaw_l", "hindpaw_r", "waist"]);
}

#[test]
fn a_serpent_rests_coiled_and_constricts_with_its_coils() {
    let mut s = on("serpent");
    let b = s.body("oct").unwrap();
    assert_eq!(b.posture, "coiled");
    assert_eq!(b.base(super::pack::base()), "standing");
    assert_eq!(b.height(super::pack::base()), "mid");
    assert!(super::block(&s, None, &[]).contains("Octo (serpent body): coiled, head raised"));
    assert_eq!(reason(&run(&mut s, "Octo: coil(Vol.chest)")), "ok");
    assert!(s.contacts.iter().any(|c| c.from == "oct" && c.limb == "coils" && matches!(c.kind, Kind::Holds)));
    assert_eq!(reason(&run(&mut s, "Octo: assume(standing)")), "rig-posture");
    assert_eq!(reason(&run(&mut s, "Octo: release(all)")), "ok");
    assert_eq!(reason(&run(&mut s, "Octo: stretch_out()")), "ok");
    assert_eq!(s.body("oct").unwrap().base(super::pack::base()), "prone");
    assert_eq!(reason(&run(&mut s, "Octo: draw(knife)")), "hand-full");
}

#[test]
fn a_winged_body_flies_only_with_both_wings_free() {
    let mut s = on("winged");
    assert_eq!(reason(&run(&mut s, "Vol: grab(hand_r -> Octo.wing_l)")), "ok");
    assert_eq!(reason(&run(&mut s, "Octo: fly()")), "limb-held", "a held wing can't fly");
    run(&mut s, "Vol: release(all)");
    assert_eq!(reason(&run(&mut s, "Octo: fly()")), "ok");
    let b = s.body("oct").unwrap();
    assert_eq!(b.posture, "flying");
    assert!(b.support(super::pack::base()).is_empty());
    assert!(super::block(&s, None, &[]).contains("Octo (winged body): flying"));
    assert_eq!(reason(&run(&mut s, "Octo: grab(hand -> Vol.wrist_l)")), "ok", "it seizes with its talons");
    assert!(s.contacts.iter().any(|c| c.from == "oct" && c.limb == "talon_r"));
    assert_eq!(reason(&run(&mut s, "Vol: fly()")), "ok", "a humanoid's 'fly' is only words");
    assert!(s.body("vol").unwrap().custom.is_some());
}

// ───────────────────────── many-limbed, swarm ─────────────────────────

#[test]
fn a_many_limbed_body_walks_on_its_legs_and_seizes_with_its_forelegs() {
    let mut s = on("many_limbed");
    let b = s.body("oct").unwrap();
    assert_eq!(b.parts.iter().filter(|x| x.moves).count(), 6, "six walking legs");
    assert!(b.has(super::pack::base(), "foreleg_l") && b.has(super::pack::base(), "fangs") && !b.has(super::pack::base(), "hand_r"));
    assert_eq!(b.support(super::pack::base()).len(), 6);
    assert!(rig::grips(b).is_empty(), "it holds nothing in hand");
    assert_eq!(reason(&run(&mut s, "Octo: draw(knife)")), "hand-full", "no grip to carry a blade in (D-219)");
    assert_eq!(reason(&run(&mut s, "Octo: grab(Vol.wrist_l)")), "ok");
    assert_eq!(reason(&run(&mut s, "Octo: grab(Vol.wrist_r)")), "ok", "both forelegs seize");
    assert_eq!(reason(&run(&mut s, "Octo: grab(Vol.forearm_l)")), "ok", "then the fangs");
    let used: Vec<&str> = s.contacts.iter().filter(|c| c.from == "oct").map(|c| c.limb.as_str()).collect();
    assert_eq!(used, vec!["foreleg_r", "foreleg_l", "fangs"]);
    assert_eq!(s.body("oct").unwrap().support(super::pack::base()).len(), 6, "seizing lifts no walking leg");
    assert_eq!(reason(&run(&mut s, "Octo: kick(foot -> Vol.knee_l)")), "ok", "a leg kicks");
    assert!(super::block(&s, None, &[]).contains("Octo (many-limbed body): standing"));
}

#[test]
fn a_many_limbed_body_climbs_and_hangs_from_its_thread() {
    let mut s = on("many_limbed");
    assert_eq!(reason(&run(&mut s, "Octo: assume(climbing)")), "ok");
    assert_eq!(reason(&run(&mut s, "Octo: assume(hanging)")), "ok");
    assert_eq!(s.body("oct").unwrap().support(super::pack::base()), vec!["spinnerets"]);
    assert_eq!(reason(&run(&mut s, "Octo: kneel()")), "rig-posture");
    // A leg count is the plan's, in the rig's range.
    assert_eq!(rig::check_plan(&json!({"rig": "many_limbed", "limbs": 30})).unwrap()["limbs"], 30);
    assert!(rig::check_plan(&json!({"rig": "many_limbed", "limbs": 2})).is_err());
}

#[test]
fn a_swarm_is_one_body_with_a_count_of_members() {
    let mut s = on("swarm");
    let b = s.body("oct").unwrap();
    assert_eq!(b.posture, "massed");
    assert_eq!(b.parts.len(), 1);
    assert_eq!(b.parts[0].attrs.get("count").map(String::as_str), Some("30"));
    assert!(super::block(&s, None, &[]).contains("Octo (swarm of 30 creatures): massed together"));
    assert_eq!(reason(&run(&mut s, "Octo: draw(knife)")), "hand-full", "a swarm holds nothing");
    assert_eq!(reason(&run(&mut s, "Octo: engulf(Vol.chest)")), "ok", "it takes hold by engulfing");
    assert!(s.contacts.iter().any(|c| c.from == "oct" && c.limb == "mass" && matches!(c.kind, Kind::Holds)));
    run(&mut s, "Octo: release(all)");
    assert_eq!(reason(&run(&mut s, "Octo: spread_out()")), "ok");
    assert_eq!(s.body("oct").unwrap().posture, "spread");
    assert_eq!(reason(&run(&mut s, "Octo: step(away=Vol)")), "ok", "it moves on its members");
    assert_eq!(reason(&run(&mut s, "Octo: kneel()")), "rig-posture");
}

#[test]
fn nothing_can_get_hold_of_a_swarm() {
    let mut s = on("swarm");
    assert_eq!(reason(&run(&mut s, "Vol: grab(hand_r -> Octo)")), "nothing-to-hold");
    assert_eq!(reason(&run(&mut s, "Vol: pin(hand_r -> Octo)")), "nothing-to-hold");
    assert_eq!(reason(&run(&mut s, "Vol: touch(hand_r -> Octo)")), "ok", "a hand can still brush through it");
    assert_eq!(reason(&run(&mut s, "Vol: punch(hand_l -> Octo)")), "ok", "and strike it");
}

#[test]
fn a_swarm_flies_only_if_its_members_do_and_a_construct_only_on_rotors() {
    let mut s = on("swarm");
    assert_eq!(reason(&run(&mut s, "Octo: fly()")), "rig-posture", "rats don't fly");
    let p = rig::plan_of(&rig::check_plan(&json!({"rig": "swarm", "members": 200, "each": "bat", "flies": "yes"})).unwrap());
    s.apply(&Event::Parts { id: "oct".into(), parts: rig::parts_of(&p).unwrap(), port: false }, 0, "gm", "");
    assert_eq!(reason(&run(&mut s, "Octo: fly()")), "ok");
    assert!(super::block(&s, None, &[]).contains("Octo (swarm of 200 bats): a cloud in the air"));
    assert!(rig::check_plan(&json!({"rig": "swarm", "members": 1})).is_err());
    assert!(rig::check_plan(&json!({"rig": "quadruped", "members": 5})).is_err());
    let mut c = construct(&[("base", "treads")]);
    assert_eq!(reason(&run(&mut c, "Octo: fly()")), "rig-posture");
    let mut c = construct(&[("base", "rotors")]);
    assert_eq!(reason(&run(&mut c, "Octo: fly()")), "ok");
}

#[test]
fn a_swarm_kind_enters_a_fight_as_one_body() {
    let sheet = crate::encounter::CombatSheet::default();
    let f = json!({"rig": {"rig": "swarm", "members": 50, "each": "rat"}, "gear": "knife"});
    let b = super::fight::built(Some(&f), &sheet);
    assert_eq!(b.rig.as_deref(), Some("swarm"));
    let parts = b.parts.expect("not the usual count");
    assert_eq!(parts[0].attrs.get("each").map(String::as_str), Some("rat"));
    assert!(b.held.is_empty(), "a swarm holds no gear");
}
