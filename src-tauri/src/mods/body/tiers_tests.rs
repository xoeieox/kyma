//! Tests for parts past the rig, gated families and item effects, with the
//! placeholder overlay (`data/body/packs/template.overlay.json`) only.

use rusqlite::{params, Connection};

use super::port::{self, Row};
use super::*;

fn overlay() {
    // Check-and-reload by name instead of a process `Once`: other suite
    // members wipe the overlay list mid-run (`pack::take` via `packs::load`,
    // `commands::body`, `fixtures` all reach `clear_overlays`), and a `Once`
    // that already fired never loads the template back. Every test in this
    // file holds `pack::overlay_guard()` for its whole run, and so does every
    // test that can wipe, so the check, the reload, and the word lookups
    // after them are atomic against a wipe. `load_overlay` leaks per call,
    // so reload only when the name is missing: at most one leak per name per
    // wipe, bounded.
    if pack::overlays().iter().any(|p| p.name == "overlay-template") {
        return;
    }
    let p = pack::parse_overlay(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/body/packs/template.overlay.json"))).unwrap();
    pack::load_overlay(p);
}

fn db() -> (Connection, String) {
    overlay();
    let conn = Connection::open_in_memory().unwrap();
    crate::schemas::migrate(&conn).unwrap();
    conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES ('s', 'T', 'Mara', 'x', 'x')", params![]).unwrap();
    track(&conn, "s", true).unwrap();
    write(&conn, "s", "engine", None, "", &Event::Enter { id: "bram".into(), name: "Bram".into(), rig: None }).unwrap();
    (conn, "s".into())
}

fn row(part: &str) -> Row {
    Row { part: part.into(), ..Default::default() }
}

fn try_(conn: &Connection, sid: &str, c: &str) -> Option<String> {
    let s = state_of(conn, sid).unwrap();
    rules::judge(&s, &claims::parse_line(c).unwrap(), None).refusal.map(|r| r.reason)
}

fn gm(conn: &Connection, sid: &str, c: &str) {
    let p = commit(conn, sid, "gm", None, None, &[claims::parse_line(c).unwrap()], false).unwrap();
    assert!(p.refused.is_empty(), "{c}: {:?}", p.refused);
}

#[test]
fn extras_past_the_pair_keep_the_standard_pair_and_act_as_limbs() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    assert_eq!(port::ids("part_a", true, 4), ["part_a_l", "part_a_r", "part_a_l2", "part_a_r2"]);
    assert_eq!(port::ids("part_c", false, 2), ["part_c", "part_c_2"]);
    let arms = port::extra_limbs("shoulder", 2);
    for id in ["shoulder_l2", "upper_arm_r2", "hand_l2", "fingers_r2"] {
        assert!(arms.iter().any(|x| x.id == id), "{id}");
    }
    assert_eq!(arms.iter().find(|x| x.id == "hand_l2").and_then(|x| x.class.as_deref()), Some("hand"));
    // A body with four arms grabs with the second left hand; its limb chain is its own.
    let (conn, sid) = db();
    set_parts(&conn, &sid, "bram", &[Row { part: "shoulder".into(), count: Some(4), ..Default::default() }]).unwrap();
    gm(&conn, &sid, "Bram: step(toward=Mara)");
    gm(&conn, &sid, "Bram: grab(hand_l2 -> Mara.wrist_r)");
    gm(&conn, &sid, "Bram: grab(hand_r -> Mara.wrist_l)");
    let s = state_of(&conn, &sid).unwrap();
    assert_eq!(s.contacts.iter().filter(|c| c.from == "bram").count(), 2);
    let b = block(&s, None, &[]);
    assert!(b.contains("Bram holds Mara's right wrist (left hand (2))"), "{b}");
    assert!(b.contains("Also has: shoulder (left (2), right (2))"), "{b}");
    // Morph seam: take the extra arms away and what they held falls away.
    remove_parts(&conn, &sid, "bram", "shoulder").unwrap();
    assert!(state_of(&conn, &sid).unwrap().body("bram").unwrap().parts.is_empty(), "the whole limb goes");
    add_parts(&conn, &sid, "bram", &Row { part: "part_c".into(), ..Default::default() }).unwrap();
    assert!(add_parts(&conn, &sid, "bram", &row("part_a")).is_err(), "a gated part isn't added to a body that may not have it");
    let s = state_of(&conn, &sid).unwrap();
    assert_eq!(s.contacts.iter().filter(|c| c.from == "bram").count(), 1, "{:?}", s.contacts);
}

#[test]
fn the_port_reads_the_cards_list_or_its_words_and_gates_what_it_ports() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    overlay();
    let text = "Kit is tall. Kit has two part a, about 12 cm and pale. A part c hangs at the back.";
    let ungated = port::scan(text, false, true);
    assert!(ungated.iter().all(|x| x.family == "fam_y"), "not adult: only ungated parts {ungated:?}");
    assert!(port::scan(text, true, false).iter().all(|x| x.family == "fam_y"), "settings off: only ungated parts");
    let all = port::scan(text, true, true);
    let a = all.iter().find(|x| x.id == "part_a_r").expect("both sides");
    assert_eq!(a.attrs.get("size").map(String::as_str), Some("12"));
    assert_eq!(a.attrs.get("shade").map(String::as_str), Some("pale"));
    assert_eq!(a.card.as_deref(), Some("Kit has two part a, about 12 cm and pale."), "the card's sentence, verbatim");
    assert!(all.iter().any(|x| x.id == "part_c" && x.tier.is_none()));
    // The card's own list wins, keeps only the family's attributes, and
    // brings a part no pack declares in gated.
    let card = r#"{"spec":"chara_card_v2","data":{"name":"Kit","extensions":{"kyma":{"body":{"age":30,"parts":[
        {"part":"part b","attrs":{"size":4,"bogus":1},"text":"as written"},{"part":"thing_z"}]}}}}}"#;
    let f = port::from_card(card, text, true, true);
    assert_eq!(f.age.years, Some(30));
    let b = f.parts.iter().find(|x| x.id == "part_b").unwrap();
    assert_eq!(b.attrs.len(), 1);
    assert_eq!(b.card.as_deref(), Some("as written"));
    let z = f.parts.iter().find(|x| x.id == "thing_z").unwrap();
    assert_eq!((z.family.as_str(), z.tier.is_some()), (port::CARD_FAMILY, true));
    assert!(port::from_card(card, text, false, false).parts.iter().all(|x| x.tier.is_none()), "settings off: nothing gated ports");
    // A local model's reading comes back as the same rows.
    assert_eq!(port::read_reply("ok {\"parts\":[{\"part\":\"part_a\",\"count\":2}]} done"), vec![Row { part: "part_a".into(), count: Some(2), ..Default::default() }]);
    assert!(port::reading_prompt(text, true, true).contains("part_a (paired)"));
    assert!(!port::reading_prompt(text, false, true).contains("part_a"), "the catalog leaves out what isn't allowed");
}

#[test]
fn gated_contact_needs_the_setting_the_scene_and_two_adults_and_cant_be_forced() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    set_parts(&conn, &sid, PC, &[row("part_b")]).unwrap();
    set_parts(&conn, &sid, "bram", &[row("part_a")]).unwrap();
    assert!(state_of(&conn, &sid).unwrap().body("bram").unwrap().parts.is_empty(), "not adult: the gated parts don't attach");
    set_age(&conn, &sid, "bram", Some(30)).unwrap();
    set_parts(&conn, &sid, "bram", &[row("part_a")]).unwrap();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    let ins = "Mara: insert(part_b -> Bram.part_a_l)";
    assert_eq!(try_(&conn, &sid, ins).as_deref(), Some("not-in-scene"));
    assert!(force(&conn, &sid, None, &claims::parse_line(ins).unwrap()).is_err(), "the GM can't force a gated check");
    let s = state_of(&conn, &sid).unwrap();
    assert!(!block(&s, None, &[]).contains("part a"), "undeclared: not in the block");
    set_scene(&conn, &sid, vec!["fam_x".into()], vec![]).unwrap();
    assert!(block(&state_of(&conn, &sid).unwrap(), None, &[]).contains("Also has: part a (left, right)"));
    assert_eq!(try_(&conn, &sid, "Mara: insert(hand_r -> Bram.part_a_l)").as_deref(), Some("cant-insert"), "a hand gives nothing here");
    gm(&conn, &sid, ins);
    let s = state_of(&conn, &sid).unwrap();
    let c = s.contacts.iter().find(|c| c.kind == state::Kind::Inside).unwrap();
    assert_eq!(c.gated.as_deref(), Some("fam_x"));
    assert!(block(&s, None, &[]).contains("Mara's part b is in Bram's left part a"), "{}", block(&s, None, &[]));
    // Age unstated: the contact ends and the gated parts go.
    set_age(&conn, &sid, "bram", None).unwrap();
    let s = state_of(&conn, &sid).unwrap();
    assert!(s.contacts.iter().all(|c| c.gated.is_none()));
    assert_eq!(try_(&conn, &sid, ins).as_deref(), Some("no-such-region"), "the part isn't on them any more");
    // A body kept out of the scene: refused, and the GM can't force it.
    set_age(&conn, &sid, "bram", Some(30)).unwrap();
    set_parts(&conn, &sid, "bram", &[row("part_a")]).unwrap();
    set_scene(&conn, &sid, vec!["fam_x".into()], vec!["bram".into()]).unwrap();
    assert_eq!(try_(&conn, &sid, ins).as_deref(), Some("kept-out"));
    // Settings off: nothing gated is named, shown or listed.
    set_scene(&conn, &sid, vec!["fam_x".into()], vec![]).unwrap();
    gm(&conn, &sid, ins);
    crate::engine::settings::set_adult(&conn, false, false).unwrap();
    let s = state_of(&conn, &sid).unwrap();
    assert_eq!(try_(&conn, &sid, ins).as_deref(), Some("tier-off"));
    let b = block(&s, None, &[]);
    assert!(!b.contains("part a") && !b.contains("part b") && !b.contains("Contacts:"), "{b}");
    assert!(set_scene(&conn, &sid, vec!["fam_x".into()], vec![]).is_err(), "can't declare a gated family with it off");
}

#[test]
fn a_gated_part_never_touches_a_body_not_marked_adult() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    set_parts(&conn, &sid, PC, &[row("part_b")]).unwrap();
    set_scene(&conn, &sid, vec!["fam_x".into()], vec![]).unwrap();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    // Bram is unmarked: an ungated region of theirs is still out of reach of a gated part or item.
    assert_eq!(try_(&conn, &sid, "Mara: touch(part_b -> Bram.hand_r)").as_deref(), Some("not-adult"));
    assert_eq!(try_(&conn, &sid, "Mara: kick(part_b -> Bram.chest)").as_deref(), Some("not-adult"));
    assert_eq!(try_(&conn, &sid, "Mara: put_on(item_r -> Bram.waist)").as_deref(), Some("not-adult"));
    assert_eq!(try_(&conn, &sid, "Bram: draw(item_q)").as_deref(), Some("not-adult"));
    assert!(force(&conn, &sid, None, &claims::parse_line("Mara: touch(part_b -> Bram.hand_r)").unwrap()).is_err());
    // An ordinary touch is ordinary.
    assert_eq!(try_(&conn, &sid, "Mara: touch(hand_r -> Bram.hand_r)"), None);
}

#[test]
fn worn_items_grant_and_refuse_like_a_pin_and_go_on_others_within_reach() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    // An ungated restraint: hobbled ankles can't step, the GM may still allow it.
    gm(&conn, &sid, "Bram: wear(item_s@ankle_l)");
    assert_eq!(try_(&conn, &sid, "Bram: step(toward=Mara)").as_deref(), Some("hobbled"));
    assert!(block(&state_of(&conn, &sid).unwrap(), None, &[]).contains("item s (left ankle) [hobbled]"));
    gm(&conn, &sid, "Bram: take_off(item_s)");
    // Putting it on someone else needs them within reach.
    gm(&conn, &sid, "Mara: draw(item_s)");
    assert_eq!(try_(&conn, &sid, "Mara: put_on(item_s -> Bram.ankle_r)").as_deref(), Some("out-of-reach"));
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    gm(&conn, &sid, "Mara: put_on(item_s -> Bram.ankle_r)");
    let s = state_of(&conn, &sid).unwrap();
    assert!(s.body(PC).unwrap().held.is_empty() && s.body("bram").unwrap().worn.iter().any(|w| w.item == "item_s"));
    assert_eq!(try_(&conn, &sid, "Bram: step(away=Mara)").as_deref(), Some("hobbled"));
    gm(&conn, &sid, "Mara: take_off(item_s, from=Bram)");
    let s = state_of(&conn, &sid).unwrap();
    assert!(s.body(PC).unwrap().held.iter().any(|h| h.item == "item_s"));
    // A gated item's block on a part: closed refuses contact by and onto it.
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    for id in [PC, "bram"] {
        set_age(&conn, &sid, id, Some(30)).unwrap();
    }
    set_parts(&conn, &sid, PC, &[row("part_b")]).unwrap();
    set_parts(&conn, &sid, "bram", &[row("part_a")]).unwrap();
    set_scene(&conn, &sid, vec!["fam_x".into()], vec![]).unwrap();
    gm(&conn, &sid, "Mara: wear(item_r)");
    assert_eq!(try_(&conn, &sid, "Mara: insert(part_b -> Bram.part_a_r)").as_deref(), Some("item-closed"));
    assert_eq!(try_(&conn, &sid, "Bram: touch(hand_l -> Mara.part_b)").as_deref(), Some("item-closed"));
    // A held thing that gives the mode makes the contact, from the hand that holds it.
    gm(&conn, &sid, "Mara: drop(item_s)");
    gm(&conn, &sid, "Mara: draw(item_q)");
    gm(&conn, &sid, "Mara: insert(item_q -> Bram.part_a_r)");
    let s = state_of(&conn, &sid).unwrap();
    let c = s.contacts.iter().find(|c| c.kind == state::Kind::Inside).unwrap();
    assert_eq!((c.with.as_deref(), c.limb.as_str()), (Some("item_q"), "hand_r"));
    assert!(block(&s, None, &[]).contains("the item q in Mara's right hand is in Bram's right part a"));
    gm(&conn, &sid, "Mara: release(hand_r)");
    assert!(state_of(&conn, &sid).unwrap().contacts.iter().all(|c| c.kind != state::Kind::Inside));
}

#[test]
fn overlays_must_extend_the_base_and_not_reshape_the_rig() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let bad = |j: &str| pack::parse_overlay(j).unwrap_err();
    assert!(bad(r#"{"name":"x","version":"1","regions":[],"postures":[],"items":[]}"#).contains("must extend"));
    assert!(bad(r#"{"name":"x","version":"1","extends":"body-base","regions":[],"postures":[],"items":[],"families":[{"id":"f","label":"F","parts":[{"id":"hand","label":"hand"}]}]}"#).contains("already on the rig"));
    assert!(bad(r#"{"name":"x","version":"1","extends":"body-base","regions":[],"postures":[],"items":[],"families":[{"id":"f","label":"F","parts":[{"id":"p","label":"p","attrs":["z"]}]}]}"#).contains("doesn't declare"));
    let p = pack::parse_overlay(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/body/packs/template.overlay.json"))).unwrap();
    assert!(p.gated(), "the template has a gated family");
}

#[test]
fn unused_costs_nothing() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    let s = state_of(&conn, &sid).unwrap();
    assert_eq!(extra_rule(&s), "", "no parts, no extra verbs in the prompt");
    assert!(!block(&s, None, &[]).contains("Also has"));
}

#[test]
fn a_species_may_ask_for_more_than_eighteen_and_never_less() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    let card = |id: &str, age: u32| {
        conn.execute(
            "INSERT INTO character (id, name, spec, card_json, source_format, source_name, source_bytes, source_sha256, created_at) VALUES (?1, ?1, 'chara_card_v2', ?2, 'json', 'x.json', x'00', 'x', 'x')",
            params![id, format!(r#"{{"spec":"chara_card_v2","data":{{"name":"{id}","description":"Age: {age}."}}}}"#)],
        )
        .unwrap();
        write(&conn, &sid, "engine", None, "", &Event::Enter { id: id.into(), name: id.into(), rig: None }).unwrap();
    };
    let elf = crate::kinds::save(&conn, &crate::kinds::Kind { name: "Elf".into(), adult_from: Some(100), ..Default::default() }).unwrap();
    let human = crate::kinds::save(&conn, &crate::kinds::Kind { name: "Human".into(), ..Default::default() }).unwrap();
    card("aelith", 30);
    card("kit", 17);
    card("pia", 30);
    crate::kinds::record_kind(&conn, "aelith", &elf.id, None).unwrap();
    crate::kinds::record_kind(&conn, "kit", &human.id, None).unwrap();
    for id in ["aelith", "kit", "pia"] {
        port_card(&conn, &sid, id).unwrap();
    }
    let s = state_of(&conn, &sid).unwrap();
    let b = |id: &str| s.body(id).map(|b| (b.age, b.adult, b.adult_from)).unwrap();
    assert_eq!(b("aelith"), (Some(30), false, 100), "30 is grown for a human but not for an elf who asks for 100");
    assert_eq!(b("kit"), (Some(17), false, 0), "a species that asks for nothing more leaves the rule where it is");
    assert_eq!(b("pia"), (Some(30), true, 0), "no kind: 18");
    set_age(&conn, &sid, "aelith", Some(120)).unwrap();
    assert!(state_of(&conn, &sid).unwrap().body("aelith").unwrap().adult, "120 is");
    set_age(&conn, &sid, "aelith", Some(99)).unwrap();
    let a = state_of(&conn, &sid).unwrap().body("aelith").cloned().unwrap();
    assert!(!a.adult && a.adult_from == 100, "the table's age is held to the species floor too");
    // The floor falling away (a kind's own words changed) never reaches below 18.
    write(&conn, &sid, "engine", None, "", &Event::AdultFrom { id: "aelith".into(), from: 5 }).unwrap();
    set_age(&conn, &sid, "aelith", Some(17)).unwrap();
    assert!(!state_of(&conn, &sid).unwrap().body("aelith").unwrap().adult);
}

#[test]
fn adult_is_a_stated_age_of_eighteen_or_over() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let age = |t: &str| port::age_of("{}", t);
    assert_eq!(age("Name: Kit. Age: 24. Tall.").years, Some(24));
    assert_eq!(age("[Kit: Age(\"31\"), Height(\"tall\")]").years, Some(31));
    assert_eq!(age("Kit is 40 years old and runs the inn.").years, Some(40));
    assert_eq!(age("Kit runs the inn.").note.as_deref(), Some("not stated"));
    assert!(age("Kit is 40 years old; her 9-year-old ward helps.").years.is_none(), "two loose ages: none assumed");
    assert!(age("Age: 25. Looks after a 10 years old ward.").years.is_none(), "a labelled adult age with an under-18 age beside it: none assumed");
    assert!(age("Page 3: the stage.").years.is_none(), "\"age\" inside a word isn't a label");
    assert_eq!(port::age_of(r#"{"data":{"extensions":{"kyma":{"age":"52"}}}}"#, "Age: 9").years, Some(52), "the card's own field wins");
    // A card's stated age sets the body's; the table's statement wins over it.
    let (conn, sid) = db();
    conn.execute(
        "INSERT INTO character (id, name, spec, card_json, source_format, source_name, source_bytes, source_sha256, created_at) VALUES ('kit', 'Kit', 'chara_card_v2', ?1, 'json', 'kit.json', x'00', 'x', 'x')",
        params![r#"{"spec":"chara_card_v2","data":{"name":"Kit","description":"Age: 17."}}"#],
    )
    .unwrap();
    write(&conn, &sid, "engine", None, "", &Event::Enter { id: "kit".into(), name: "Kit".into(), rig: None }).unwrap();
    port_card(&conn, &sid, "kit").unwrap();
    let k = state_of(&conn, &sid).unwrap().body("kit").cloned().unwrap();
    assert_eq!((k.age, k.adult), (Some(17), false), "the card's 17 is read, and 17 is not adult");
    set_age(&conn, &sid, "kit", Some(30)).unwrap();
    port_card(&conn, &sid, "kit").unwrap();
    assert_eq!(state_of(&conn, &sid).unwrap().body("kit").unwrap().age, Some(30), "the table's age wins over the card's");
    set_age(&conn, &sid, "bram", Some(18)).unwrap();
    assert!(state_of(&conn, &sid).unwrap().body("bram").unwrap().adult, "18 is");
    set_age(&conn, &sid, "bram", Some(17)).unwrap();
    assert!(!state_of(&conn, &sid).unwrap().body("bram").unwrap().adult);
}

#[test]
fn packs_declare_card_fields_and_the_port_reads_their_answers() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    use crate::engine::fields::{set_details, Detail};
    overlay();
    let p = pack::parse_overlay(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/body/packs/template.overlay.json"))).unwrap();
    let f = p.card_fields();
    let gated = |id: &str| f.iter().find(|x| x.id == id).unwrap().gated;
    assert!(gated("fam_x.field_a") && gated("fam_x.part_a_size") && !gated("fam_y.part_c"), "a field is gated with its family");
    assert!(f.iter().all(|x| x.source == "overlay-template"));
    // A pack can't redeclare Kyma's own fields, or point at what it doesn't have.
    let bad = |fields: &str| pack::parse_overlay(&format!(r#"{{"name":"bad","version":"0","extends":"body-base","regions":[],"postures":[],"items":[],"families":[{{"id":"fam_z","label":"z","parts":[{{"id":"part_z","label":"part z","on":"back","attrs":["size"]}}],"attrs":[{{"id":"size","label":"size","kind":"number"}}]}}],"fields":{fields}}}"#));
    assert!(bad(r#"[{"id":"fz","label":"Z","family":"fam_z","part":"part_z","attr":"size"}]"#).is_ok());
    assert!(bad(r#"[{"id":"age","label":"Age"}]"#).unwrap_err().contains("Kyma's own"));
    assert!(bad(r#"[{"id":"fz","label":"Z","family":"fam_q"}]"#).unwrap_err().contains("isn't in this pack"));
    assert!(bad(r#"[{"id":"fz","label":"Z","part":"part_q"}]"#).unwrap_err().contains("part part_q"));
    assert!(bad(r#"[{"id":"fz","label":"Z","part":"part_z","attr":"shade"}]"#).unwrap_err().contains("no attribute shade"));
    assert!(bad(r#"[{"id":"fz","label":"Z","attr":"size"}]"#).unwrap_err().contains("needs a part"));

    // A card whose fields answer a part: two of part c, from the field, not the scan.
    let (conn, sid) = db();
    conn.execute(
        "INSERT INTO character (id, name, spec, card_json, source_format, source_name, source_bytes, source_sha256, created_at) VALUES ('kit', 'Kit', 'chara_card_v2', ?1, 'json', 'kit.json', x'00', 'x', 'x')",
        params![r#"{"spec":"chara_card_v2","data":{"name":"Kit","description":"Kit has a part c."}}"#],
    )
    .unwrap();
    let d = |id: &str, label: &str, value: &str| Detail { id: id.into(), label: label.into(), value: value.into(), ..Default::default() };
    let mut pc = d("fam_y.part_c", "Part C", "2");
    pc.family = Some("fam_y".into());
    pc.part = Some("part_c".into());
    let mut fa = d("fam_x.field_a", "Field A", "value a");
    fa.family = Some("fam_x".into());
    fa.gated = true;
    set_details(&conn, "kit", &[d("age", "Age", "30"), pc, fa]).unwrap();
    write(&conn, &sid, "engine", None, "", &Event::Enter { id: "kit".into(), name: "Kit".into(), rig: None }).unwrap();
    port_card(&conn, &sid, "kit").unwrap();
    let s = state_of(&conn, &sid).unwrap();
    let k = s.body("kit").unwrap();
    assert_eq!(k.age, Some(30), "the Age field is the card's age");
    assert_eq!(k.parts.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["part_c", "part_c_2"]);
    assert!(k.details.is_empty(), "gated content off: no gated details on the body");
    assert!(!block(&s, None, &[]).contains("Field A"));

    // On, adult, declared: the gated detail is in the block; kept out or undeclared, it isn't.
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    port_card(&conn, &sid, "kit").unwrap();
    assert!(!block(&state_of(&conn, &sid).unwrap(), None, &[]).contains("Field A"), "not declared in the scene");
    set_scene(&conn, &sid, vec!["fam_x".into()], vec![]).unwrap();
    assert!(block(&state_of(&conn, &sid).unwrap(), None, &[]).contains("Details: Field A: value a"));
    set_scene(&conn, &sid, vec!["fam_x".into()], vec!["kit".into()]).unwrap();
    assert!(!block(&state_of(&conn, &sid).unwrap(), None, &[]).contains("Field A"), "kept out");
    set_scene(&conn, &sid, vec!["fam_x".into()], vec![]).unwrap();
    set_age(&conn, &sid, "kit", Some(17)).unwrap();
    let s = state_of(&conn, &sid).unwrap();
    assert!(s.body("kit").unwrap().details.is_empty() && !block(&s, None, &[]).contains("Field A"), "under 18: gone");
    crate::engine::settings::set_adult(&conn, false, false).unwrap();
}

#[test]
fn claims_name_parts_by_any_word_their_pack_gives() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    set_parts(&conn, &sid, "bram", &[row("part_c")]).unwrap();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    gm(&conn, &sid, "Mara: touch(hand_r -> Bram.other word c)");
    let s = state_of(&conn, &sid).unwrap();
    assert_eq!(s.from(PC).next().and_then(|c| c.region.clone()).as_deref(), Some("part_c"));
    assert_eq!(try_(&conn, &sid, "Mara: touch(hand_l -> Bram.word_d)").as_deref(), Some("no-such-region"));
    // A gated part's words resolve only where its family is in play.
    let x = state::Part { id: "part_a_l".into(), def: "part_a".into(), label: "part a".into(), family: "fam_x".into(), tier: Some("adult".into()), class: None, gives: vec![], accepts: vec![], attrs: Default::default(), card: None, moves: false };
    let mut s = state_of(&conn, &sid).unwrap();
    s.apply(&Event::Parts { id: "bram".into(), parts: vec![x.clone(), state::Part { id: "part_a_r".into(), ..x }], port: false }, 0, "gm", "");
    let j = |s: &State, l: &str| rules::judge(s, &claims::parse_line(l).unwrap(), None).refusal.map(|r| r.reason);
    assert_eq!(j(&s, "Mara: touch(hand_l -> Bram.left part-a)").as_deref(), Some("tier-off"), "found by its word, then gated");
    s.adult_ok = true;
    s.apply(&Event::Scene { scene: state::Scene { families: vec!["fam_x".into()], out: vec![] } }, 0, "gm", "");
    for (id, age) in [("bram", 30), (PC, 30)] {
        s.apply(&Event::Age { id: id.into(), age: Some(age), by: None }, 0, "gm", "");
    }
    s.apply(&Event::Parts { id: "bram".into(), parts: vec![state::Part { id: "part_a_l".into(), def: "part_a".into(), label: "part a".into(), family: "fam_x".into(), tier: Some("adult".into()), class: None, gives: vec![], accepts: vec![], attrs: Default::default(), card: None, moves: false }], port: false }, 0, "gm", "");
    let v = rules::judge(&s, &claims::parse_line("Mara: touch(hand_l -> Bram.left part-a)").unwrap(), None);
    assert!(v.ok(), "{:?}", v.refusal);
    assert!(matches!(&v.events.last(), Some(Event::Touch { contact }) if contact.region.as_deref() == Some("part_a_l")));
}

#[test]
fn a_gated_thing_tied_still_gates_as_a_whole() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    let mut s = state_of(&conn, &sid).unwrap();
    s.apply(&Event::Hold { id: PC.into(), held: state::Held { item: "item_q".into(), label: "item q".into(), hands: vec!["hand_r".into()] } }, 0, "gm", "");
    let j = |s: &State, l: &str| rules::judge(s, &claims::parse_line(l).unwrap(), None).refusal.map(|r| r.reason);
    assert_eq!(j(&s, "Mara: tie(item_q -> post)").as_deref(), Some("tier-off"));
    assert_eq!(j(&s, "Mara: tie(lead -> post)").as_deref(), Some("bad-claim"), "nothing named that Mara has");
}

/// The stim loop's goldens (Option B), on the template's placeholder ladders:
/// feel_y (universal, ungated, raised by touches) and feel_x (part a's, gated).
fn touch_on(conn: &Connection, sid: &str, line: Option<&str>, c: &str) {
    let p = commit(conn, sid, "pc", line, None, &[claims::parse_line(c).unwrap()], false).unwrap();
    assert!(p.refused.is_empty(), "{c}: {:?}", p.refused);
}

fn felt(conn: &Connection, sid: &str, who: &str) -> String {
    let s = state_of(conn, sid).unwrap();
    sense::words(&s, s.body(who).unwrap())
}

#[test]
fn touch_raises_what_both_parts_feel_one_word_at_a_time_and_clamps_at_the_top() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    let line = |t: &str| crate::chat::append(&conn, &sid, "npc", None, t).unwrap().id;
    let l1 = line("one");
    touch_on(&conn, &sid, Some(&l1), "Mara: touch(hand_r -> Bram.chest)");
    assert_eq!(felt(&conn, &sid, "bram"), "", "one touch: still at rest");
    let stims = rows(&conn, &sid).unwrap().into_iter().filter(|r| matches!(r.event, Event::Stim { .. })).collect::<Vec<_>>();
    assert_eq!(stims.len(), 2, "both sides: the part touched and the hand touching");
    assert!(stims.iter().all(|r| r.source == "pc" && r.message_id.as_deref() == Some(l1.as_str())), "on the touch's line, with its source");
    let l2 = line("two");
    touch_on(&conn, &sid, Some(&l2), "Mara: touch(hand_r -> Bram.chest)");
    assert_eq!(felt(&conn, &sid, "bram"), "chest low y");
    assert_eq!(felt(&conn, &sid, PC), "right hand low y");
    let all = rows(&conn, &sid).unwrap();
    let told = changed_since(&all, &[], "bram");
    assert!(told.iter().any(|w| w == "Bram's chest turns low y"), "{told:?}");
    assert_eq!(told.iter().filter(|w| w.contains("turns")).count(), 2, "a change of word is told, not each step: {told:?}");
    for t in ["three", "four", "five", "six", "seven"] {
        let l = line(t);
        touch_on(&conn, &sid, Some(&l), "Mara: touch(hand_r -> Bram.chest)");
    }
    let s = state_of(&conn, &sid).unwrap();
    assert_eq!(felt(&conn, &sid, "bram"), "chest top y");
    let x = s.senses.iter().find(|x| x.id == "bram").unwrap();
    assert_eq!(x.step, sense::top("feel_y"), "clamped at the top word");
    let b = block(&s, None, &[]);
    assert!(b.contains("Sensing: chest top y."), "{b}");
    assert!(!b.chars().any(|c| c.is_ascii_digit()), "no number ever prints: {b}");
    assert!(extra_rule(&s).contains("\"Sensing\""));
}

#[test]
fn what_a_part_feels_falls_back_a_word_at_a_time_as_the_story_moves() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    for _ in 0..6 {
        gm(&conn, &sid, "Mara: touch(hand_r -> Bram.chest)");
    }
    for _ in 0..6 {
        gm(&conn, &sid, "Bram: face(Mara)");
    }
    assert_eq!(felt(&conn, &sid, "bram"), "chest top y", "a hand that stays holds it");
    gm(&conn, &sid, "Mara: release(hand_r)");
    let order = ["", "chest low y", "chest top y"];
    let mut last = order.iter().position(|w| *w == felt(&conn, &sid, "bram")).unwrap();
    assert_eq!(last, 2);
    for _ in 0..12 {
        gm(&conn, &sid, "Bram: face(Mara)");
        let now = order.iter().position(|w| *w == felt(&conn, &sid, "bram")).unwrap();
        assert!(now <= last, "it only falls");
        last = now;
    }
    assert_eq!(last, 0, "back at rest, and not said");
    // A grab isn't a touch this ladder counts; a held thing's hand feels nothing.
    gm(&conn, &sid, "Mara: grab(hand_l -> Bram.wrist_r)");
    assert!(!state_of(&conn, &sid).unwrap().senses.iter().any(|x| x.part == "wrist_r"), "raised by touches only");
}

#[test]
fn a_gated_ladder_is_felt_and_said_only_where_its_family_is_in_play() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    set_age(&conn, &sid, "bram", Some(30)).unwrap();
    set_parts(&conn, &sid, "bram", &[row("part_a")]).unwrap();
    set_scene(&conn, &sid, vec!["fam_x".into()], vec![]).unwrap();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    for _ in 0..3 {
        gm(&conn, &sid, "Mara: touch(hand_r -> Bram.part_a_l)");
    }
    assert_eq!(felt(&conn, &sid, "bram"), "left part a low x and low y", "its own ladder and the universal one");
    assert_eq!(felt(&conn, &sid, PC), "right hand low y", "a hand has no part-a ladder");
    // Out of the scene, kept out, or settings off: the gated word goes unsaid.
    set_scene(&conn, &sid, vec![], vec![]).unwrap();
    assert!(!felt(&conn, &sid, "bram").contains(" x"), "{}", felt(&conn, &sid, "bram"));
    set_scene(&conn, &sid, vec!["fam_x".into()], vec!["bram".into()]).unwrap();
    assert!(!felt(&conn, &sid, "bram").contains(" x"));
    set_scene(&conn, &sid, vec!["fam_x".into()], vec![]).unwrap();
    crate::engine::settings::set_adult(&conn, false, false).unwrap();
    let s = state_of(&conn, &sid).unwrap();
    assert!(!block(&s, None, &[]).contains(" x"), "{}", block(&s, None, &[]));
    // And no stim is written for it while it is out of play.
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, None).unwrap();
    let before = rows(&conn, &sid).unwrap().iter().filter(|r| matches!(&r.event, Event::Stim { key, .. } if key == "feel_x")).count();
    let s = state_of(&conn, &sid).unwrap();
    let c = state::Contact { from: PC.into(), limb: "hand_r".into(), kind: state::Kind::HandOn, to: "bram".into(), region: Some("part_a_l".into()), pin: false, with: None, gated: Some("fam_x".into()), spot: None };
    assert!(sense::stims(&s, &[Event::Touch { contact: c }]).iter().all(|e| !matches!(e, Event::Stim { key, .. } if key == "feel_x")), "a toucher not marked adult raises no gated ladder");
    assert_eq!(before, rows(&conn, &sid).unwrap().iter().filter(|r| matches!(&r.event, Event::Stim { key, .. } if key == "feel_x")).count());
}

#[test]
fn a_word_set_by_hand_wins_then_clears_back_to_the_engines_and_rest_resets() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    gm(&conn, &sid, "Mara: touch(hand_r -> Bram.chest)");
    gm(&conn, &sid, "Mara: touch(hand_r -> Bram.chest)");
    assert_eq!(felt(&conn, &sid, "bram"), "chest low y");
    // On a part of the rig: kept, and said, where an attribute used to be dropped.
    set_attr(&conn, &sid, "bram", "chest", "feel_y", Some("top y".into())).unwrap();
    assert_eq!(felt(&conn, &sid, "bram"), "chest top y");
    gm(&conn, &sid, "Mara: touch(hand_r -> Bram.chest)");
    assert_eq!(felt(&conn, &sid, "bram"), "chest top y", "the GM's word wins over the engine's");
    assert!(set_attr(&conn, &sid, "bram", "chest", "feel_y", Some("7".into())).is_err(), "only the ladder's words");
    assert!(set_attr(&conn, &sid, "bram", "chest", "size", Some("3".into())).is_err(), "other attributes stay on a body's own parts");
    set_attr(&conn, &sid, "bram", "chest", "feel_y", None).unwrap();
    assert_eq!(felt(&conn, &sid, "bram"), "chest low y", "cleared: back to what the touches left");
    ease(&conn, &sid, "bram", None).unwrap();
    assert_eq!(felt(&conn, &sid, "bram"), "");
    assert_eq!(felt(&conn, &sid, PC), "right hand low y", "only the body eased");
    ease(&conn, &sid, PC, Some("hand_r")).unwrap();
    assert_eq!(felt(&conn, &sid, PC), "");
}

#[test]
fn a_pack_naming_another_packs_parts_loads_with_a_note_not_an_error() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    overlay();
    let p = pack::parse_overlay(r#"{"name": "lean-test", "version": "0", "extends": "body-base", "regions": [], "postures": [], "families": [],
        "items": [{"slug": "item_t", "label": "item t", "usual": "part_c", "allowed": ["part_c", "hand_r", "part_z", "part_d", "shelf t", "furniture f"], "kg": 0.1,
            "effects": [{"id": "e", "blocks": [{"verbs": ["contact"], "parts": ["part_c"], "reason": "r", "say": "s"}]}]}],
        "furniture": [{"slug": "shelf_t", "label": "shelf t"}]}"#).unwrap();
    let notes = pack::cross_refs(&p);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(pack::ignored(&p).is_empty());
    let q = pack::parse_overlay(r#"{"name": "poses", "version": "0", "extends": "body-base", "postures": [{"slug": "x", "label": "x", "base": "standing", "height": "high", "support": []}], "items": [], "families": []}"#);
    assert!(pack::ignored(&q.unwrap())[0].contains("1 postures are not read"));
    assert!(notes[0].contains("leans on overlay-template for part_c;"), "{notes:?}");
    assert!(notes[1].contains("\"part_z\" (named by item_t)"), "{notes:?}");
    // Furniture (its own, or another pack's) and a part every body has are known names, not notes.
    assert_eq!(pack::furniture_named("word f").map(|f| f.slug.as_str()), Some("furniture_f"));
    assert!(pack::parse_overlay(r#"{"name": "f", "version": "0", "extends": "body-base", "items": [], "furniture": [{"slug": "hand", "label": "x"}]}"#).is_err(), "furniture is never a body part");
}

#[test]
fn touching_ones_own_body_feels_like_a_partners_touch() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    for _ in 0..2 {
        gm(&conn, &sid, "Mara: touch(hand_r -> Mara.chest)");
    }
    let s = state_of(&conn, &sid).unwrap();
    assert!(s.contacts.is_empty(), "still on the record only, not a standing contact");
    assert_eq!(felt(&conn, &sid, PC), "chest low y, right hand low y");
}

#[test]
fn a_cards_fields_follow_the_anatomy_it_has() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    overlay();
    use crate::engine::fields::{applies, parts_present, Detail};
    let defs = pack::overlay_fields();
    let f = |id: &str| defs.iter().find(|x| x.id == id).unwrap().clone();
    let answer = |id: &str, v: &str| Detail { id: id.into(), value: v.into(), ..Default::default() };
    let shown = |details: &[Detail]| {
        let present = parts_present(&defs, details);
        defs.iter().filter(|x| applies(x, &present)).map(|x| x.id.clone()).collect::<Vec<_>>()
    };
    // No part c: its own field asks whether it is there; what's about it stays out of sight.
    let none = shown(&[]);
    assert!(none.contains(&"fam_y.part_c".to_string()) && !none.contains(&"fam_y.about_c".to_string()), "{none:?}");
    assert!(!none.contains(&"fam_x.part_a_size".to_string()), "a part's attribute needs the part");
    assert!(!shown(&[answer("fam_y.part_c", "0")]).contains(&"fam_y.about_c".to_string()), "none is none");
    assert!(shown(&[answer("fam_y.part_c", "1")]).contains(&"fam_y.about_c".to_string()));
    assert_eq!(f("fam_y.about_c").requires, ["part_c"]);
}

#[test]
fn every_body_has_the_default_parts_and_a_part_that_comes_with_an_anatomy_only_with_it() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    // A default family's part is on every body, nameable by its pack's words, and never listed.
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    gm(&conn, &sid, "Mara: grab(hand_r -> Bram.word of d)");
    let s = state_of(&conn, &sid).unwrap();
    assert!(s.contacts.iter().any(|c| c.to == "bram" && c.region.as_deref() == Some("part_d")), "{:?}", s.contacts);
    let shown = block(&s, None, &[]);
    assert!(shown.contains("Mara holds Bram's part d") && !shown.contains("Also has"), "hidden: said when touched, never listed: {shown}");
    assert!(port::from_rows(&[row("part_d")], true, true).is_empty(), "a card doesn't port what every body has");
    let p = pack::parse_overlay(r#"{"name":"bad","extends":"body-base","families":[{"id":"f","label":"F","tier":"adult","default":true,"parts":[]}]}"#);
    assert!(p.is_err(), "a default family can't be gated");
    // A part that comes with another: there with its anchor, gone without it, gated with its family.
    set_age(&conn, &sid, "bram", Some(30)).unwrap();
    set_parts(&conn, &sid, "bram", &[row("part_b")]).unwrap();
    let b = state_of(&conn, &sid).unwrap().body("bram").unwrap().clone();
    let root = b.part("part_b_root").expect("comes with part b");
    assert_eq!(root.family, "fam_x");
    set_scene(&conn, &sid, vec!["fam_x".into()], vec![]).unwrap();
    let shown = block(&state_of(&conn, &sid).unwrap(), None, &[]);
    assert!(shown.contains("Also has: part b") && !shown.contains("part b root"), "{shown}");
    remove_parts(&conn, &sid, "bram", "part_b").unwrap();
    assert!(state_of(&conn, &sid).unwrap().body("bram").unwrap().parts.is_empty(), "goes with its anchor");
    add_parts(&conn, &sid, "bram", &row("part_c")).unwrap();
    assert!(state_of(&conn, &sid).unwrap().body("bram").unwrap().part("part_b_root").is_none(), "no anchor, no companion");
}

#[test]
fn a_card_that_says_what_she_wears_enters_the_scene_dressed_once() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let said = port::worn_in("Odett the sail-loft owner, 50s: laconical. She wears a long grey wool coat, tall black boots, and fingerless gloves. She keeps a mail shirt in the loft.");
    assert_eq!(said, ["gloves", "coat", "boots"], "inner layer first; only what is worn, and a gated or unworn piece isn't");
    assert_eq!(port::worn_in("Brann wears a mail shirt over a gambeson, and a helmet."), ["gambeson", "mail_shirt", "helmet"], "a longer name wins over the shirt inside it");
    assert!(port::worn_in("Odett owns three coats and sells boots.").is_empty());
    let (conn, sid) = db();
    conn.execute(
        "INSERT INTO character (id, name, spec, card_json, source_format, source_name, source_bytes, source_sha256, created_at) VALUES ('kit', 'Kit', 'chara_card_v2', ?1, 'json', 'kit.json', x'00', 'x', 'x')",
        params![r#"{"spec":"chara_card_v2","data":{"name":"Kit","description":"Kit wears a long grey wool coat and tall black boots."}}"#],
    )
    .unwrap();
    write(&conn, &sid, "engine", None, "", &Event::Enter { id: "kit".into(), name: "Kit".into(), rig: None }).unwrap();
    port_card(&conn, &sid, "kit").unwrap();
    let k = state_of(&conn, &sid).unwrap().body("kit").cloned().unwrap();
    let mut on: Vec<&str> = k.worn.iter().map(|w| w.item.as_str()).collect();
    on.sort();
    assert_eq!(on, ["boots", "coat"]);
    let b = block(&state_of(&conn, &sid).unwrap(), None, &[]);
    assert!(b.contains("Wears:") && b.contains("coat"), "{b}");
    // Taken off at the table, and ported again: not put back.
    gm(&conn, &sid, "Kit: take_off(coat)");
    port_card(&conn, &sid, "kit").unwrap();
    let k = state_of(&conn, &sid).unwrap().body("kit").cloned().unwrap();
    assert_eq!(k.worn.iter().map(|w| w.item.as_str()).collect::<Vec<_>>(), ["boots"]);
}
