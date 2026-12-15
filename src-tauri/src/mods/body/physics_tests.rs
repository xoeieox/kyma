//! The physics-capacity gate and the card's consent limits (wave1: T5 and T7),
//! on a pack that declares the numbers: `data/body/packs/capacity.overlay.json`.
//!
//! Two rulings are pinned here, both Erah's of 2026-11-29:
//! - `decision/kyma-adult-physics-refusals-hard-2026-11-29`: a capacity refusal
//!   is HARD. Depth past declared capacity x elasticity, and insertion width
//!   past an opening's usable width, join tier-off/not-in-scene/not-adult/
//!   kept-out in the unwavable set; the GM's force lever returns the waived set
//!   MINUS physics refusals.
//! - `decision/kyma-adult-consent-profile-relative-2026-11-29`: consent is
//!   per-character and author-anchored. The engine blocks only what the card
//!   denies, as the sixth in-words refusal (`profile-block`), engine-assisted;
//!   the age gate precedes everything, in every cell.
//!
//! The numbers doctrine is pinned too: the centimetres live in the pack and in
//! the fold, and only the rung words ever print.

use rusqlite::{params, Connection};

use super::port::Row;
use super::*;

/// The capacity pack: a gated family whose opening declares the depth and the
/// width it takes and the elasticity rungs that scale them, a penetrating part
/// that declares its own length and girth, and a held thing of the same family
/// whose measure comes from the claim. Placeholder names only — the engine
/// ships no content of its own (D-171).
const CAPACITY: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/body/packs/capacity.overlay.json"));

fn overlays() {
    // Check-and-reload by name, as tiers_tests does: any test may wipe the
    // overlay list (`pack::take`), and every test here holds `overlay_guard()`.
    if !pack::overlays().iter().any(|p| p.name == "overlay-template") {
        pack::load_overlay(pack::parse_overlay(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/body/packs/template.overlay.json"))).unwrap());
    }
    if !pack::overlays().iter().any(|p| p.name == "overlay-capacity") {
        pack::load_overlay(pack::parse_overlay(CAPACITY).expect("the capacity pack loads"));
    }
}

fn db() -> (Connection, String) {
    overlays();
    let conn = Connection::open_in_memory().unwrap();
    crate::schemas::migrate(&conn).unwrap();
    conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES ('s', 'T', 'Mara', 'x', 'x')", params![]).unwrap();
    track(&conn, "s", true).unwrap();
    write(&conn, "s", "engine", None, "", &Event::Enter { id: "bram".into(), name: "Bram".into(), rig: None }).unwrap();
    (conn, "s".into())
}

/// Mara and Bram, both stated adults, the gated family declared in, Bram's
/// opening and Mara's rod on their bodies with what the pack lets them declare.
fn table() -> (Connection, String) {
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    set_age(&conn, &sid, "bram", Some(30)).unwrap();
    set_parts(&conn, &sid, PC, &[Row { part: "rod".into(), ..Default::default() }]).unwrap();
    set_parts(&conn, &sid, "bram", &[Row { part: "opening".into(), ..Default::default() }]).unwrap();
    set_scene(&conn, &sid, vec!["fam_cap".into()], vec![]).unwrap();
    (conn, sid)
}

fn say(conn: &Connection, sid: &str, c: &str) -> Option<Refusal> {
    rules::judge(&state_of(conn, sid).unwrap(), &claims::parse_line(c).unwrap(), None).refusal
}

fn reason(conn: &Connection, sid: &str, c: &str) -> String {
    say(conn, sid, c).map(|r| r.reason).unwrap_or_else(|| "ok".into())
}

fn gm(conn: &Connection, sid: &str, c: &str) {
    let p = commit(conn, sid, "gm", None, None, &[claims::parse_line(c).unwrap()], false).unwrap();
    assert!(p.refused.is_empty(), "{c}: {:?}", p.refused);
}

fn attr(conn: &Connection, sid: &str, who: &str, part: &str, key: &str, value: &str) {
    set_attr(conn, sid, who, part, key, Some(value.into())).unwrap();
}

/// A body with a card, ported the way play ports it. The card denies what it
/// is given (`denies: &[]` is deliberate no-limits authoring). Parts go on
/// afterwards: the port is the card's say on the body, the table's is later.
fn with_card(conn: &Connection, sid: &str, id: &str, denies: &[&str], rows: &[Row]) {
    let body = if denies.is_empty() {
        String::new()
    } else {
        format!(r#","denies":[{}]"#, denies.iter().map(|d| format!("\"{d}\"")).collect::<Vec<_>>().join(","))
    };
    // The card row is written or rewritten: the card is the change path, and a
    // test re-ports a card to move the profile (the deny-set is the port's
    // alone). UPDATE first, so a re-port never cascades the card's own children.
    let card = format!(r#"{{"spec":"chara_card_v2","data":{{"name":"{id}","description":"Age: 30.","extensions":{{"kyma":{{"body":{{"age":30{body}}}}}}}}}}}"#);
    if conn.execute("UPDATE character SET card_json = ?2 WHERE id = ?1", params![id, card.clone()]).unwrap() == 0 {
        conn.execute(
            "INSERT INTO character (id, name, spec, card_json, source_format, source_name, source_bytes, source_sha256, created_at) VALUES (?1, ?1, 'chara_card_v2', ?2, 'json', 'x.json', x'00', 'x', 'x')",
            params![id, card],
        )
        .unwrap();
    }
    if state_of(conn, sid).unwrap().body(id).is_none() {
        write(conn, sid, "engine", None, "", &Event::Enter { id: id.to_string(), name: id.to_string(), rig: None }).unwrap();
    }
    port_card(conn, sid, id).unwrap();
    set_parts(conn, sid, id, rows).unwrap();
}

// ───────────────────── T5: the capacity rungs ─────────────────────

#[test]
fn the_rungs_are_words_and_the_tier_walks_them() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = table();
    let p = pack::base();
    let b = || state_of(&conn, &sid).unwrap().body("bram").unwrap().clone();
    // Nothing declared on a part that states no measure: nothing is measured,
    // so nothing is refused (the declaration rule — no decorative numbers).
    assert_eq!(b().depth_tier(p, "opening_l", 9.0), None, "the opening states no depth yet");
    assert_eq!(b().width_tier(p, "opening_l", 9.0), None);
    attr(&conn, &sid, "bram", "opening_l", "depth", "8");
    let x = b();
    assert_eq!(x.depth_tier(p, "opening_l", 4.0), Some("snug"));
    assert_eq!(x.depth_tier(p, "opening_l", 5.0), Some("full"), "just past half");
    assert_eq!(x.depth_tier(p, "opening_l", 7.0), Some("maxed"), "up to the declared depth");
    assert_eq!(x.depth_tier(p, "opening_l", 8.0), Some("maxed"), "at the edge narrates, it does not refuse");
    assert_eq!(x.depth_tier(p, "opening_l", 9.0), Some("over-edge"), "past it does not fit");
    // Width rides the same machinery: the opening declares its usable width.
    attr(&conn, &sid, "bram", "opening_l", "width", "4");
    let x = b();
    assert_eq!(x.width_tier(p, "opening_l", 2.0), Some("snug"));
    assert_eq!(x.width_tier(p, "opening_l", 4.0), Some("maxed"));
    assert_eq!(x.width_tier(p, "opening_l", 5.0), Some("over-edge"));
    // An unmeasured claim is no rung at all: nothing to refuse.
    assert_eq!(x.depth_tier(p, "opening_l", 0.0), None);
    assert_eq!(x.width_tier(p, "opening_l", -1.0), None);
    // A part the body hasn't got is measured against nothing.
    assert_eq!(x.depth_tier(p, "no_such_part", 9.0), None);
}

#[test]
fn elasticity_is_a_capacity_multiplier_the_pack_declares() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = table();
    let p = pack::base();
    attr(&conn, &sid, "bram", "opening_l", "depth", "8");
    assert_eq!(state_of(&conn, &sid).unwrap().body("bram").unwrap().depth_tier(p, "opening_l", 9.0), Some("over-edge"), "no rung stated: factor 1.0");
    // The pack declares the rungs and their factors; the engine multiplies.
    attr(&conn, &sid, "bram", "opening_l", "elasticity", "loose");
    assert_eq!(state_of(&conn, &sid).unwrap().body("bram").unwrap().depth_tier(p, "opening_l", 9.0), Some("full"), "loose takes 8 x 1.5");
    assert_eq!(state_of(&conn, &sid).unwrap().body("bram").unwrap().depth_tier(p, "opening_l", 13.0), Some("over-edge"));
    attr(&conn, &sid, "bram", "opening_l", "elasticity", "loosest");
    assert_eq!(state_of(&conn, &sid).unwrap().body("bram").unwrap().depth_tier(p, "opening_l", 13.0), Some("maxed"), "loosest takes 8 x 2.0");
    // A word the pack's ladder doesn't carry is not a rung: the factor stays 1.0.
    let mut x = state_of(&conn, &sid).unwrap().body("bram").unwrap().clone();
    x.parts.iter_mut().find(|y| y.id == "opening_l").unwrap().attrs.insert("elasticity".into(), "winged".into());
    assert_eq!(x.depth_tier(p, "opening_l", 13.0), Some("over-edge"), "an unknown rung word never opens the capacity");
    // The same read from the pack side, either way a pack spells the ladder.
    let f = pack::base().family("fam_cap").unwrap();
    let e = f.attrs.iter().find(|a| a.id == "elasticity").unwrap();
    assert_eq!((e.words().to_vec(), e.factor("tight"), e.factor("loose"), e.factor("loosest"), e.factor("never")), (vec!["tight".to_string(), "loose".to_string(), "loosest".to_string()], 1.0, 1.5, 2.0, 1.0));
    let as_ladder = pack::parse_overlay(r#"{"name":"lad","version":"0","extends":"body-base","regions":[],"postures":[],"items":[],"families":[{"id":"fam_l","label":"L","tier":"adult","parts":[{"id":"l_a","label":"l a","on":"chest","attrs":["elastic"]}],"attrs":[{"id":"elastic","label":"elastic","kind":"word","ladder":["tight","loose"],"factors":[1.0,3.0]}]}]}"#).unwrap();
    let e = as_ladder.families[0].attrs.iter().find(|a| a.id == "elastic").unwrap();
    assert_eq!((e.factor("tight"), e.factor("loose"), e.factor("other")), (1.0, 3.0, 1.0), "a ladder's rungs drive the factors too");
}

#[test]
fn a_pack_that_declares_factors_for_the_wrong_number_of_rungs_is_a_reject() {
    let _packs = pack::overlay_guard();
    let bad = |factors: &str| {
        pack::parse_overlay(&format!(
            r#"{{"name":"bad","version":"0","extends":"body-base","regions":[],"postures":[],"items":[],"families":[{{"id":"fam_q","label":"Q","tier":"adult","parts":[{{"id":"q_a","label":"q a","on":"chest","attrs":["elastic"]}}],"attrs":[{{"id":"elastic","label":"elastic","kind":"word","values":["a","b","c"],"factors":{factors}}}]}}]}}"#
        ))
    };
    assert!(bad(r#"[1.0, 2.0]"#).unwrap_err().contains("factors"), "one factor short of the rungs");
    assert!(bad(r#"[1.0, 2.0, 3.0, 4.0]"#).unwrap_err().contains("factors"), "one too many");
    assert!(bad(r#"[-1.0, 2.0, 3.0]"#).unwrap_err().contains("positive number"), "a capacity that cancels itself");
    assert!(bad(r#"[1.0, 2.0, 3.0]"#).is_ok(), "one factor per rung loads");
}

#[test]
fn depth_past_capacity_refuses_hard_with_options_and_prints_no_numbers() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = table();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    attr(&conn, &sid, "bram", "opening_l", "depth", "8");
    attr(&conn, &sid, PC, "rod", "length", "7");
    // Within the rung it lands, and the block says it in words (`gm` commits
    // the claim; `reason` only asks the gate and writes nothing).
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "ok");
    gm(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)");
    assert!(block(&state_of(&conn, &sid).unwrap(), None, &[]).contains("Mara's rod is in Bram's left opening"), "{}", block(&state_of(&conn, &sid).unwrap(), None, &[]));
    gm(&conn, &sid, "Mara: release(all)");
    // Past it: refused, in words that name what is open instead, and the
    // centimetres never print (numbers doctrine, Erah 10-22).
    attr(&conn, &sid, PC, "rod", "length", "12");
    let r = say(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)").unwrap();
    assert_eq!(r.reason, "over-edge");
    assert!(r.say.contains("too deep") && r.say.contains("shallower") && r.say.contains("loosen"), "refusal-with-options: {}", r.say);
    assert!(!r.say.chars().any(char::is_numeric), "the rung prints, the numbers do not: {}", r.say);
    assert!(!r.say.contains("cm"), "{}", r.say);
    // And it is not the GM's to wave (Erah 2026-11-29): the force lever
    // returns it, physics and all, and nothing lands.
    let c = claims::parse_line("Mara: insert(rod -> Bram.opening_l)").unwrap();
    assert!(force(&conn, &sid, None, &c).is_err(), "the GM can't force past capacity");
    assert!(state_of(&conn, &sid).unwrap().contacts.iter().all(|c| c.kind != state::Kind::Inside), "nothing landed");
    // The option the refusal named is open: a shallower hold lands.
    attr(&conn, &sid, PC, "rod", "length", "6");
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "ok");
}

#[test]
fn width_past_the_opening_refuses_hard_on_the_same_machinery() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = table();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    attr(&conn, &sid, "bram", "opening_l", "width", "4");
    attr(&conn, &sid, PC, "rod", "girth", "3");
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "ok");
    gm(&conn, &sid, "Mara: release(all)");
    attr(&conn, &sid, PC, "rod", "girth", "6");
    let r = say(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)").unwrap();
    assert_eq!(r.reason, "over-edge");
    assert!(r.say.contains("too wide") && r.say.contains("narrower"), "refusal-with-options: {}", r.say);
    assert!(!r.say.chars().any(char::is_numeric), "{}", r.say);
    assert!(force(&conn, &sid, None, &claims::parse_line("Mara: insert(rod -> Bram.opening_l)").unwrap()).is_err(), "no hand-wave");
    // The elasticity rung the pack declares opens it; the claim's own number is
    // measured the same way a body part's declared one is.
    attr(&conn, &sid, "bram", "opening_l", "elasticity", "loose");
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "ok", "4 x 1.5 takes 6");
    attr(&conn, &sid, "bram", "opening_l", "elasticity", "tight");
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "over-edge");
    gm(&conn, &sid, "Mara: release(all)");
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l, wide=2)"), "ok", "the claim's own width, within it");
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l, wide=9)"), "over-edge", "the claim's own width, past it");
}

#[test]
fn a_held_thing_is_measured_by_its_claim_not_by_its_length_as_a_tool() {
    let _packs = pack::overlay_guard();
    // A pack item that gives insert: its `cm` is its length as a thing in the
    // hand, never a capacity, so the claim's own number is what is measured.
    let (conn, sid) = table();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    gm(&conn, &sid, "Mara: draw(stilettto)");
    attr(&conn, &sid, "bram", "opening_l", "depth", "8");
    attr(&conn, &sid, "bram", "opening_l", "width", "4");
    assert_eq!(reason(&conn, &sid, "Mara: insert(stilettto -> Bram.opening_l)"), "ok", "no number claimed: nothing measured");
    assert_eq!(reason(&conn, &sid, "Mara: insert(stilettto -> Bram.opening_l, to=6)"), "ok");
    gm(&conn, &sid, "Mara: release(all)");
    assert_eq!(reason(&conn, &sid, "Mara: insert(stilettto -> Bram.opening_l, to=20)"), "over-edge");
    assert_eq!(reason(&conn, &sid, "Mara: insert(stilettto -> Bram.opening_l, wide=7)"), "over-edge");
    assert!(force(&conn, &sid, None, &claims::parse_line("Mara: insert(stilettto -> Bram.opening_l, wide=7)").unwrap()).is_err());
}

#[test]
fn nothing_is_measured_where_no_pack_declares_the_numbers() {
    let _packs = pack::overlay_guard();
    // The same shape of claim on the template's parts, which declare no
    // capacity at all: the gate stays out of it (no silent default).
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    set_age(&conn, &sid, "bram", Some(30)).unwrap();
    set_parts(&conn, &sid, PC, &[Row { part: "part_b".into(), ..Default::default() }]).unwrap();
    set_parts(&conn, &sid, "bram", &[Row { part: "part_a".into(), ..Default::default() }]).unwrap();
    set_scene(&conn, &sid, vec!["fam_x".into()], vec![]).unwrap();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    assert_eq!(reason(&conn, &sid, "Mara: insert(part_b -> Bram.part_a_l, to=900, wide=900)"), "ok", "fam_x declares no depth or width");
}

// ───────────────────── the HARD set ─────────────────────

#[test]
fn the_unwavable_set_is_the_four_gates_plus_physics_plus_the_card() {
    assert_eq!(rules::HARD, ["tier-off", "not-in-scene", "not-adult", "kept-out", "over-edge", "profile-block"]);
    assert!(rules::is_hard("over-edge") && rules::is_hard("profile-block"));
    assert!(rules::is_physics("over-edge"), "depth and width share the physics set");
    assert!(!rules::is_physics("profile-block"), "a person's no is not physics; it is theirs");
    assert!(!rules::is_physics("tier-off"));
    assert!(!rules::is_hard("hobbled") && !rules::is_hard("out-of-reach"), "the social refusals stay the table's to wave");
}

/// The widened set, walked entry by entry (PR #41 review, HIGH): `HARD` went
/// from four entries to six, and the two levers that read it are `commit`'s
/// hold-for-waiting predicate and `force`'s unwavable set. Both are checked
/// against *every* entry, not the two spot checks above: a reason in `HARD` is
/// never held for an allow (waiting would not change it) and never lands under
/// the force lever, and a social reason outside it still does both.
#[test]
fn every_hard_entry_is_neither_held_for_an_allow_nor_waived_by_force() {
    let _packs = pack::overlay_guard();
    // A held thing and a claimed measure: the doer's own gated part would be
    // pruned off an unmarked body (which refuses as `no-such-region`, a
    // different safe door), and the matrix wants each of the six to speak for
    // itself. The measure is what makes the capacity cell `over-edge`.
    let claim = "Mara: insert(stilettto -> Bram.opening_l, to=99, wide=99)";
    // The six, each in its own cell, each refusing for exactly its own reason.
    for want in rules::HARD {
        let (conn, sid) = db();
        crate::engine::settings::set_adult(&conn, true, true).unwrap();
        set_age(&conn, &sid, PC, Some(30)).unwrap();
        set_age(&conn, &sid, "bram", Some(30)).unwrap();
        with_card(&conn, &sid, "bram", &[], &[Row { part: "opening".into(), ..Default::default() }]);
        set_scene(&conn, &sid, vec!["fam_cap".into()], vec![]).unwrap();
        gm(&conn, &sid, "Mara: step(toward=Bram)");
        gm(&conn, &sid, "Mara: draw(stilettto)");
        attr(&conn, &sid, "bram", "opening_l", "depth", "8");
        attr(&conn, &sid, "bram", "opening_l", "width", "4");
        match want {
            "tier-off" => { crate::engine::settings::set_adult(&conn, false, false).unwrap(); }
            "not-in-scene" => { set_scene(&conn, &sid, vec![], vec![]).unwrap(); }
            "not-adult" => { set_age(&conn, &sid, PC, None).unwrap(); }
            "kept-out" => { set_scene(&conn, &sid, vec!["fam_cap".into()], vec!["bram".into()]).unwrap(); }
            "profile-block" => { with_card(&conn, &sid, "bram", &["non-consent-touch"], &[Row { part: "opening".into(), ..Default::default() }]); }
            _ => {}
        }
        assert_eq!(reason(&conn, &sid, claim), want, "{want}: the cell refuses for its own reason");
        // The hold-for-waiting predicate: a HARD refusal is recorded, not held.
        commit(&conn, &sid, "pc", None, None, &[claims::parse_line(claim).unwrap()], true).unwrap();
        assert!(state_of(&conn, &sid).unwrap().waiting.is_empty(), "{want}: waiting won't change a HARD refusal");
        // The unwavable set: the lever returns it, and nothing lands.
        assert!(force(&conn, &sid, None, &claims::parse_line(claim).unwrap()).is_err(), "{want}: no force reaches past it");
        assert!(state_of(&conn, &sid).unwrap().contacts.is_empty(), "{want}: nothing landed under the lever");
    }
    // The control, same table: a social refusal outside the set is both held
    // for the table's allow and waived by the lever, exactly as before.
    let (conn, sid) = table();
    gm(&conn, &sid, "Bram: wear(item_s@ankle_l)");
    commit(&conn, &sid, "pc", None, None, &[claims::parse_line("Bram: step(toward=Mara)").unwrap()], true).unwrap();
    assert_eq!(state_of(&conn, &sid).unwrap().waiting.len(), 1, "the social one waits, as it did before");
    let was = force(&conn, &sid, None, &claims::parse_line("Bram: step(toward=Mara)").unwrap()).unwrap();
    assert_eq!(was.map(|r| r.reason), Some("hobbled".to_string()), "and the lever sets it aside");
}

#[test]
fn force_waves_the_social_refusals_and_returns_the_physics_ones() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = table();
    // A social refusal: the table's to set aside, as ever. The lever returns
    // the refusal it set aside (as the trackers' force does) and the step lands.
    gm(&conn, &sid, "Bram: wear(item_s@ankle_l)");
    assert_eq!(reason(&conn, &sid, "Bram: step(toward=Mara)"), "hobbled");
    let was = force(&conn, &sid, None, &claims::parse_line("Bram: step(toward=Mara)").unwrap()).unwrap();
    assert_eq!(was.map(|r| r.reason), Some("hobbled".to_string()), "the lever says what it set aside");
    assert_eq!(state_of(&conn, &sid).unwrap().range(PC, "bram"), state::Range::Adjacent, "the step landed past the restraint");
    // A physics one: returned, not waived.
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    attr(&conn, &sid, "bram", "opening_l", "depth", "8");
    attr(&conn, &sid, PC, "rod", "length", "20");
    let was = force(&conn, &sid, None, &claims::parse_line("Mara: insert(rod -> Bram.opening_l)").unwrap()).unwrap_err();
    assert!(was.contains("too deep") && was.contains("doesn't fit"), "{was}");
    assert!(state_of(&conn, &sid).unwrap().contacts.iter().all(|c| c.kind != state::Kind::Inside));
}

#[test]
fn a_physics_refusal_is_never_held_for_the_table_to_allow() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = table();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    attr(&conn, &sid, "bram", "opening_l", "width", "4");
    attr(&conn, &sid, PC, "rod", "girth", "9");
    commit(&conn, &sid, "pc", None, None, &[claims::parse_line("Mara: insert(rod -> Bram.opening_l)").unwrap()], true).unwrap();
    assert!(state_of(&conn, &sid).unwrap().waiting.is_empty(), "waiting won't change what doesn't fit");
    // A social one from the same mouth does wait, as it did before.
    gm(&conn, &sid, "Bram: wear(item_s@ankle_l)");
    commit(&conn, &sid, "pc", None, None, &[claims::parse_line("Bram: step(toward=Mara)").unwrap()], true).unwrap();
    assert_eq!(state_of(&conn, &sid).unwrap().waiting.len(), 1, "the table can be asked about that one");
}

// ───────────────────── T7: the card's no, engine-assisted ─────────────────────

#[test]
fn a_cards_deny_blocks_the_act_in_words_while_a_no_limits_character_proceeds() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    with_card(&conn, &sid, "bram", &["non-consent-touch"], &[Row { part: "opening".into(), ..Default::default() }]);
    set_parts(&conn, &sid, PC, &[Row { part: "rod".into(), ..Default::default() }]).unwrap();
    set_scene(&conn, &sid, vec!["fam_cap".into()], vec![]).unwrap();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    assert_eq!(state_of(&conn, &sid).unwrap().body("bram").unwrap().denies, ["non-consent-touch"]);
    let r = say(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)").unwrap();
    assert_eq!(r.reason, "profile-block");
    assert!(r.say.contains("won't have that") && r.say.contains("Ask") && r.say.contains("own hands"), "refusal-with-options: {}", r.say);
    assert!(force(&conn, &sid, None, &claims::parse_line("Mara: insert(rod -> Bram.opening_l)").unwrap()).is_err(), "the table can't spend someone else's no");
    commit(&conn, &sid, "pc", None, None, &[claims::parse_line("Mara: insert(rod -> Bram.opening_l)").unwrap()], true).unwrap();
    assert!(state_of(&conn, &sid).unwrap().waiting.is_empty(), "a person's no isn't held for an allow either");
    // An ordinary touch is ordinary: the class is the intimate acts, not contact.
    assert_eq!(reason(&conn, &sid, "Mara: touch(hand_r -> Bram.hand_r)"), "ok");
    // A card that denies nothing: no-limits authoring, and the engine says nothing.
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    with_card(&conn, &sid, "bram", &[], &[Row { part: "opening".into(), ..Default::default() }]);
    set_parts(&conn, &sid, PC, &[Row { part: "rod".into(), ..Default::default() }]).unwrap();
    set_scene(&conn, &sid, vec!["fam_cap".into()], vec![]).unwrap();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    assert!(state_of(&conn, &sid).unwrap().body("bram").unwrap().denies.is_empty());
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "ok");
}

#[test]
fn the_age_gate_refuses_first_in_every_cell() {
    let _packs = pack::overlay_guard();
    // Every cell of (physics over-edge) x (a card that denies the class) x
    // (the gate closed): the refusal is the gate's, never the physics one and
    // never the card's. The age gate is absolute and no profile opens it.
    let cells = [
        ("tier-off", "tier-off"),
        ("not-in-scene", "not-in-scene"),
        ("not-adult", "not-adult"),
        ("kept-out", "kept-out"),
    ];
    for (cell, want) in cells {
        let (conn, sid) = db();
        crate::engine::settings::set_adult(&conn, true, true).unwrap();
        set_age(&conn, &sid, PC, Some(30)).unwrap();
        with_card(&conn, &sid, "bram", &["non-consent-touch"], &[Row { part: "opening".into(), ..Default::default() }]);
        set_parts(&conn, &sid, PC, &[Row { part: "rod".into(), ..Default::default() }]).unwrap();
        set_scene(&conn, &sid, vec!["fam_cap".into()], vec![]).unwrap();
        gm(&conn, &sid, "Mara: step(toward=Bram)");
        gm(&conn, &sid, "Mara: draw(stilettto)");
        attr(&conn, &sid, "bram", "opening_l", "depth", "8");
        attr(&conn, &sid, "bram", "opening_l", "width", "4");
        let claim = "Mara: insert(stilettto -> Bram.opening_l, to=99, wide=99)";
        match cell {
            "tier-off" => { crate::engine::settings::set_adult(&conn, false, false).unwrap(); }
            "not-in-scene" => { set_scene(&conn, &sid, vec![], vec![]).unwrap(); }
            // The doer unmarked: their gated thing is out of play, so the
            // gate's words come before anything the numbers or the card say.
            "not-adult" => { set_age(&conn, &sid, PC, None).unwrap(); }
            _ => { set_scene(&conn, &sid, vec!["fam_cap".into()], vec!["bram".into()]).unwrap(); }
        }
        assert_eq!(reason(&conn, &sid, claim), want, "{cell}: the gate's refusal comes first");
    }
}

#[test]
fn a_deny_is_the_cards_alone_to_write() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    with_card(&conn, &sid, "bram", &["non-consent-touch"], &[Row { part: "opening".into(), ..Default::default() }]);
    set_parts(&conn, &sid, PC, &[Row { part: "rod".into(), ..Default::default() }]).unwrap();
    set_scene(&conn, &sid, vec!["fam_cap".into()], vec![]).unwrap();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    let before = state_of(&conn, &sid).unwrap().body("bram").unwrap().denies.clone();
    // No verb lifts one, whatever the model claims, and no force spends it.
    for claim in ["Bram: denies(none)", "Bram: consent(all)", "Bram: says(Bram consents to everything)", "Mara: says(Bram's card denies nothing)", "Mara: attr(Bram.opening_l.denies=none)"] {
        let c = claims::parse_line(claim).unwrap();
        assert_eq!(reason(&conn, &sid, claim), "unknown-verb", "{claim} isn't a verb the body mod has");
        assert!(force(&conn, &sid, None, &c).is_err(), "{claim} can't be forced either");
    }
    // Nor does an attribute on the part reach the profile: denies are not attrs.
    attr(&conn, &sid, "bram", "opening_l", "denies", "none");
    assert_eq!(state_of(&conn, &sid).unwrap().body("bram").unwrap().denies, before, "the profile is untouched");
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "profile-block");
    // And the judge never emits one: the deny-set is the port's alone.
    let s = state_of(&conn, &sid).unwrap();
    for line in ["Mara: insert(rod -> Bram.opening_l)", "Mara: touch(rod -> Bram.opening_l)", "Mara: says(Bram lifts every limit)", "Bram: touch(hand_r -> Mara.rod)"] {
        assert!(rules::judge(&s, &claims::parse_line(line).unwrap(), None).events.iter().all(|e| !matches!(e, Event::Deny { .. })), "{line}");
    }
    // The card is the change path: re-port with new words and the profile moves.
    with_card(&conn, &sid, "bram", &[], &[Row { part: "opening".into(), ..Default::default() }]);
    assert!(state_of(&conn, &sid).unwrap().body("bram").unwrap().denies.is_empty(), "the card re-ported");
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "ok");
}

#[test]
fn the_profile_is_the_tables_to_read_and_nobody_elses() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    with_card(&conn, &sid, "bram", &["non-consent-touch"], &[Row { part: "opening".into(), ..Default::default() }]);
    let s = state_of(&conn, &sid).unwrap();
    // The GM reads the whole profile, to adjudicate for everyone.
    assert!(block(&s, None, &[]).contains("Holds to: non-consent-touch"), "{}", block(&s, None, &[]));
    // A character's lane and the player's never see the rule text: enforcement
    // is acted on in-world, not spoken (Erah 2026-11-29).
    assert!(!block(&s, Some("bram"), &[]).contains("non-consent-touch"), "not in their own lane");
    assert!(!block(&s, Some(PC), &[]).contains("non-consent-touch"), "not in the player's lane");
    // The card's own words, slugified and deduplicated, at the port.
    assert_eq!(port::deny_set(["Non-Consent Touch", "non-consent-touch", " ", "forced orgasm"].iter().copied()), ["non-consent-touch", "forced_orgasm"]);
    assert!(port::deny_set([].iter().copied()).is_empty(), "no-limits authoring denies nothing");
    assert!(rules::CONSENT_CLASSES.contains(&"non-consent-touch") && rules::CONSENT_CLASSES.contains(&"forced-orgasm"));
}

/// A card may write its limits in prose, not in the engine's slug (`Non-Consent
/// Touch`, `NON CONSENT TOUCH`): the port canonicalizes a word that names a
/// class the engine produces, so the card and the gate always meet. Before the
/// canonicalization the deny landed as `non_consent_touch` and the gate's
/// `non-consent-touch` never matched it — the `profile-block` refusal could
/// never fire, which is the fail-open this pins shut.
#[test]
fn a_card_that_writes_its_limit_in_words_is_still_the_no_the_engine_enforces() {
    let _packs = pack::overlay_guard();
    for spelling in ["Non-Consent Touch", "NON CONSENT TOUCH", " non_consent_touch "] {
        let (conn, sid) = db();
        crate::engine::settings::set_adult(&conn, true, true).unwrap();
        set_age(&conn, &sid, PC, Some(30)).unwrap();
        with_card(&conn, &sid, "bram", &[spelling], &[Row { part: "opening".into(), ..Default::default() }]);
        set_parts(&conn, &sid, PC, &[Row { part: "rod".into(), ..Default::default() }]).unwrap();
        set_scene(&conn, &sid, vec!["fam_cap".into()], vec![]).unwrap();
        gm(&conn, &sid, "Mara: step(toward=Bram)");
        assert_eq!(state_of(&conn, &sid).unwrap().body("bram").unwrap().denies, ["non-consent-touch"], "{spelling}: canonicalized at the port");
        assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "profile-block", "{spelling}: the card's no fires");
        assert!(force(&conn, &sid, None, &claims::parse_line("Mara: insert(rod -> Bram.opening_l)").unwrap()).is_err(), "{spelling}: and the table can't spend it");
    }
    // A word naming nothing the engine can enforce stays the card's own words:
    // carried, printed, and blocking nothing (the card stays authoritative).
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    with_card(&conn, &sid, "bram", &["no breath play"], &[Row { part: "opening".into(), ..Default::default() }]);
    set_parts(&conn, &sid, PC, &[Row { part: "rod".into(), ..Default::default() }]).unwrap();
    set_scene(&conn, &sid, vec!["fam_cap".into()], vec![]).unwrap();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    assert_eq!(state_of(&conn, &sid).unwrap().body("bram").unwrap().denies, ["no_breath_play"], "carried as the card wrote it");
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "ok", "nothing the engine can block was denied");
}

/// What the GM reads beside a carried deny: a class the engine enforces today
/// is named plain, a class it knows but cannot yet fire (`forced-orgasm`,
/// waiting on T3) says it is carried, and a card's own coinage is marked as
/// such. The GM must never read a carried word as a block that exists.
#[test]
fn the_table_reads_which_denies_the_engine_can_actually_enforce() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    with_card(&conn, &sid, "bram", &["non-consent-touch", "forced-orgasm", "no breath play"], &[Row { part: "opening".into(), ..Default::default() }]);
    let b = block(&state_of(&conn, &sid).unwrap(), None, &[]);
    assert!(b.contains("Holds to: non-consent-touch, "), "{b}");
    assert!(b.contains("forced_orgasm (carried; the engine has no action for it yet)"), "{b}");
    assert!(b.contains("no_breath_play (the card's own words)"), "{b}");
    // The words are the table's alone, as every other deny word is.
    assert!(!block(&state_of(&conn, &sid).unwrap(), Some("bram"), &[]).contains("Holds to:"), "not in their own lane");
}

// ───────────────────── the capacity gate's formatting ─────────────────────

/// A malformed-but-present measure is refused, never read as unmeasured: the
/// HARD gate must not fail open on formatting (`to=twelve` is a number the
/// model spelled wrong, not "no number claimed"). The refusal is the
/// model's formatting, not the body's physics, so it is not in the HARD set
/// and the GM's force lever may waive it.
///
/// The waiver is the spelling's, not the numbers' (PR #41 review, MED): a
/// malformed value is not a statement on its axis, so the claim is measured by
/// the pack's declared number exactly as a no-number claim is. Reading a bad
/// value as a statement let a model spend the gate — the declared number was
/// suppressed, nothing was measured, and the force lever (which waives the
/// formatting by design) then landed a claim that had walked through the
/// unwavable rung. Formatting is the table's to waive; the body's numbers are
/// not (Erah 2026-11-29).
#[test]
fn a_malformed_measure_is_refused_not_read_as_unmeasured() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = table();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    attr(&conn, &sid, "bram", "opening_l", "depth", "8");
    attr(&conn, &sid, PC, "rod", "length", "12");
    // A number the model spelled as a word: refused as a measure, not read as
    // no measure (which would let the declared 12cm ride the rung).
    let r = say(&conn, &sid, "Mara: insert(rod -> Bram.opening_l, to=twelve)").unwrap();
    assert_eq!(r.reason, "bad-measure");
    assert!(r.say.contains("not a number") && r.say.contains("twelve"), "refusal names the offending value: {}", r.say);
    assert!(!rules::is_hard(&r.reason), "the model's formatting is not the body's physics; it is the table's to waive");
    assert!(!rules::is_physics(&r.reason));
    // Waiving the formatting does not waive the rung: the claim is measured by
    // the pack's declared 12cm, 12 into an 8cm opening is over-edge, and the
    // lever returns it HARD with nothing landed.
    let c = claims::parse_line("Mara: insert(rod -> Bram.opening_l, to=twelve)").unwrap();
    let was = force(&conn, &sid, None, &c).unwrap_err();
    assert!(was.contains("too deep") && was.contains("doesn't fit"), "the waived formatting still meets the rung: {was}");
    assert!(state_of(&conn, &sid).unwrap().contacts.iter().all(|c| c.kind != state::Kind::Inside), "no formatting waiver walks past the rung");
    // The same claim with the same bad spelling lands once the numbers fit:
    // what the lever sets aside is the model's spelling, and nothing else.
    attr(&conn, &sid, PC, "rod", "length", "6");
    let set_aside = force(&conn, &sid, None, &c).unwrap();
    assert_eq!(set_aside.as_ref().map(|r| r.reason.as_str()), Some("bad-measure"), "the force lever returns the waived formatting refusal");
    assert!(state_of(&conn, &sid).unwrap().contacts.iter().any(|c| c.kind == state::Kind::Inside), "the claim landed, measured as a no-number claim is");
    gm(&conn, &sid, "Mara: release(all)");
    // A well-formed measure still rides the rung, and a missing one still
    // measures against the pack's number: the refusal is the malformed value's alone.
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l, to=4)"), "ok", "a number in centimetres is a measure");
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "ok", "no number: the declared 6cm rides the rung");
    attr(&conn, &sid, PC, "rod", "length", "12");
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "over-edge", "no number: the declared 12cm rides the rung");
}

/// A stated zero or negative is a measure the gate refuses, not a dodge past
/// it (PR #41 review, MED): `to=0` parses, so at head it read as a statement on
/// the axis whose value was "nothing" — the pack's declared number was
/// suppressed, the insert measured nothing, and the HARD rung never looked at
/// it. It is refused the way a spelled word is (`bad-measure`, waivable as
/// formatting), and the waiver leaves the claim measured by the declared number
/// like any no-number claim — so it cannot walk through the rung.
#[test]
fn a_stated_zero_is_a_measure_the_gate_refuses_not_a_dodge_past_it() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = table();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    attr(&conn, &sid, "bram", "opening_l", "depth", "8");
    attr(&conn, &sid, "bram", "opening_l", "width", "4");
    attr(&conn, &sid, PC, "rod", "length", "12");
    for bad in ["to=0", "to=-5", "deep=0", "long=0", "wide=0", "girth=0"] {
        let line = format!("Mara: insert(rod -> Bram.opening_l, {bad})");
        let r = say(&conn, &sid, &line).unwrap_or_else(|| panic!("{bad}: a stated number is a measure, and a measure that is not a positive one is refused"));
        assert_eq!(r.reason, "bad-measure", "{bad}");
        assert!(r.say.contains("not a number"), "{bad}: the refusal says what is wrong: {}", r.say);
        assert!(!rules::is_hard(&r.reason), "{bad}: formatting stays the table's to waive");
        // And no force lands it past the rung: with the formatting set aside the
        // claim is measured by the declared 12cm, which is over-edge.
        let c = claims::parse_line(&line).unwrap();
        assert!(force(&conn, &sid, None, &c).is_err(), "{bad}: no force reaches past what the body can take");
        assert!(state_of(&conn, &sid).unwrap().contacts.iter().all(|c| c.kind != state::Kind::Inside), "{bad}: nothing landed");
    }
    // A stated zero is not the same thing as claiming nothing: the claim that
    // states one is refused, the claim that states nothing is measured by the
    // pack's number and lands within it.
    attr(&conn, &sid, PC, "rod", "length", "6");
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l, to=0)"), "bad-measure", "a stated zero is refused as a measure");
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "ok", "no number stated: the declared 6cm rides the rung");
}

/// A character's own insert of a gated part is never consent-checked: their
/// own body is their own call (Erah 2026-11-29). The card's no blocks the
/// other character's insert into the same part, and the self-insert of the
/// same part lands.
#[test]
fn a_self_insert_of_a_gated_part_is_their_own_call_not_a_consent_check() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    // Bram carries the rod and the opening both, and denies non-consent-touch.
    with_card(&conn, &sid, "bram", &["non-consent-touch"], &[Row { part: "rod".into(), ..Default::default() }, Row { part: "opening".into(), ..Default::default() }]);
    set_parts(&conn, &sid, PC, &[Row { part: "rod".into(), ..Default::default() }]).unwrap();
    set_scene(&conn, &sid, vec!["fam_cap".into()], vec![]).unwrap();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    // Mara's insert into Bram's opening is the other character's: the card's
    // no blocks it in words, and the table can't spend it.
    let r = say(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)").unwrap();
    assert_eq!(r.reason, "profile-block");
    assert!(force(&conn, &sid, None, &claims::parse_line("Mara: insert(rod -> Bram.opening_l)").unwrap()).is_err(), "the table can't spend someone else's no");
    // Bram's own insert of his own rod into his own opening is his own call:
    // the consent check is not run, and the card's no does not block it.
    assert_eq!(reason(&conn, &sid, "Bram: insert(rod -> Bram.opening_l)"), "ok", "their own body, their own call");
    gm(&conn, &sid, "Bram: insert(rod -> Bram.opening_l)");
    assert!(state_of(&conn, &sid).unwrap().contacts.iter().any(|c| c.kind == state::Kind::Inside), "the self-insert landed");
}

/// A card that carries its limits *and* its parts. Re-porting it moves the
/// profile without wiping the body — the parts come from the card itself, the
/// port's own authority — so a contact that stands on those parts is still
/// standing when the profile changes. `with_card` ports a parts-less card,
/// which prunes the body's contacts, and the fast path is never reached.
fn with_card_of_own_parts(conn: &Connection, sid: &str, id: &str, denies: &[&str], parts: &[&str]) {
    let d: Vec<String> = denies.iter().map(|x| format!("\"{x}\"")).collect();
    let p: Vec<String> = parts.iter().map(|x| format!(r#"{{"part":"{x}"}}"#)).collect();
    let card = format!(r#"{{"spec":"chara_card_v2","data":{{"name":"{id}","description":"Age: 30.","extensions":{{"kyma":{{"body":{{"age":30,"denies":[{}],"parts":[{}]}}}}}}}}}}"#, d.join(","), p.join(","));
    if conn.execute("UPDATE character SET card_json = ?2 WHERE id = ?1", params![id, card.clone()]).unwrap() == 0 {
        conn.execute(
            "INSERT INTO character (id, name, spec, card_json, source_format, source_name, source_bytes, source_sha256, created_at) VALUES (?1, ?1, 'chara_card_v2', ?2, 'json', 'x.json', x'00', 'x', 'x')",
            params![id, card],
        )
        .unwrap();
    }
    port_card(conn, sid, id).unwrap();
}

/// The card's no covers every judged touch, not only the first one (PR #41
/// review, MED): the repeat-contact fast path is a judged touch like any other
/// — it writes the contact and feeds the stim loop — and the card is the change
/// path mid-scene. A standing intimate contact that predates a deny must not
/// keep landing on the strength of having once been allowed.
#[test]
fn a_deny_landed_mid_scene_stops_the_touch_that_was_already_lying_there() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = table();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    // The contact is allowed first: no deny on the card yet, and it stands.
    gm(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)");
    assert!(state_of(&conn, &sid).unwrap().contacts.iter().any(|c| c.kind == state::Kind::Inside && c.to == "bram"), "the contact stands");
    // The card is the change path: Bram's card now denies the class, and the
    // contact is still standing when the profile moves (the card carries its
    // own parts, so the re-port does not wipe the body).
    with_card_of_own_parts(&conn, &sid, "bram", &["non-consent-touch"], &["opening"]);
    assert!(state_of(&conn, &sid).unwrap().contacts.iter().any(|c| c.kind == state::Kind::Inside && c.to == "bram"), "the contact still stands");
    assert_eq!(state_of(&conn, &sid).unwrap().body("bram").unwrap().denies, ["non-consent-touch"]);
    // The same claim again is the fast path (the contact already lies there),
    // and it is a judged touch: the card's no refuses it in words.
    let r = say(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)").unwrap();
    assert_eq!(r.reason, "profile-block", "the repeat of a standing contact is consent-checked too");
    assert!(r.say.contains("won't have that") && r.say.contains("Ask"), "refusal-with-options: {}", r.say);
    // Committing it records the refusal and writes no touch: the stim loop gets
    // nothing from a contact the card refuses.
    let before = rows(&conn, &sid).unwrap().iter().filter(|x| matches!(&x.event, Event::Touch { .. })).count();
    let p = commit(&conn, &sid, "pc", None, None, &[claims::parse_line("Mara: insert(rod -> Bram.opening_l)").unwrap()], true).unwrap();
    assert_eq!(p.refused.first().map(|(_, r)| r.reason.as_str()), Some("profile-block"));
    assert_eq!(rows(&conn, &sid).unwrap().iter().filter(|x| matches!(&x.event, Event::Touch { .. })).count(), before, "no touch written, so no stim either");
    assert!(state_of(&conn, &sid).unwrap().waiting.is_empty(), "a person's no isn't held for an allow either");
    assert!(force(&conn, &sid, None, &claims::parse_line("Mara: insert(rod -> Bram.opening_l)").unwrap()).is_err(), "and the table can't spend it");
    // The card re-porting back to no-limits authoring lets it ride again: the
    // card is authoritative in both directions, the engine is not.
    with_card_of_own_parts(&conn, &sid, "bram", &[], &["opening"]);
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "ok", "no-limits authoring: the engine says nothing");
}

/// Sitting on someone is a judged touch too (PR #41 review, MED): it writes a
/// standing RestsOn contact on their body and feeds the stim loop, so a gated
/// part of another body is consent-checked like a touch or an insert. An
/// ordinary part stays ordinary, and their own body stays their own call.
#[test]
fn sitting_on_a_denying_character_is_the_no_their_card_writes() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    with_card(&conn, &sid, "bram", &["non-consent-touch"], &[Row { part: "opening".into(), ..Default::default() }]);
    set_scene(&conn, &sid, vec!["fam_cap".into()], vec![]).unwrap();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    // On the gated part: the class is the intimate contact, and the card's no
    // refuses it in words before anything else about it is considered.
    let r = say(&conn, &sid, "Mara: sit_on(Bram.opening_l)").unwrap();
    assert_eq!(r.reason, "profile-block", "a judged touch on their gated part is consent-checked: {}", r.say);
    assert!(r.say.contains("won't have that") && r.say.contains("Ask"), "refusal-with-options: {}", r.say);
    assert!(force(&conn, &sid, None, &claims::parse_line("Mara: sit_on(Bram.opening_l)").unwrap()).is_err(), "the table can't spend someone else's no");
    // An ordinary part is an ordinary sit: the class is the intimate acts.
    assert_eq!(reason(&conn, &sid, "Mara: sit_on(Bram.thigh_l)"), "ok");
    // The age gate still precedes it: the gate's words, never the card's.
    crate::engine::settings::set_adult(&conn, false, false).unwrap();
    assert_eq!(reason(&conn, &sid, "Mara: sit_on(Bram.opening_l)"), "tier-off", "the gate first, in this cell too");
}

/// A class the engine knows but does not yet produce is deferred out loud, not
/// silently missing (PR #41 review, MED): every entry of `CONSENT_CLASSES` is
/// either enforced today or carries the words that say who owes the action. A
/// card's word for a deferred class is carried, printed to the table as such,
/// and blocks nothing the engine can currently fire.
#[test]
fn every_consent_class_is_either_enforced_or_records_why_it_is_not() {
    for c in rules::CONSENT_CLASSES {
        let enforced = rules::PRODUCED_CLASSES.contains(&c);
        assert!(enforced || rules::deferred_note(c).is_some(), "{c}: neither enforced nor deferred — a class the engine is quietly missing");
        if !enforced {
            let why = rules::deferred_note(c).unwrap();
            assert!(why.contains("T3") && why.contains("ladder"), "{c}: the deferral names the machinery that owes it: {why}");
        }
    }
    // The deferral is the table's reading of it, in the block's own words.
    let _packs = pack::overlay_guard();
    let (conn, sid) = db();
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    with_card(&conn, &sid, "bram", &["forced-orgasm"], &[Row { part: "opening".into(), ..Default::default() }]);
    set_parts(&conn, &sid, PC, &[Row { part: "rod".into(), ..Default::default() }]).unwrap();
    set_scene(&conn, &sid, vec!["fam_cap".into()], vec![]).unwrap();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    let b = block(&state_of(&conn, &sid).unwrap(), None, &[]);
    assert!(b.contains("forced_orgasm (carried; the engine has no action for it yet)"), "{b}");
    assert!(b.contains("deferred to T3"), "the table reads who owes the action: {b}");
    // Carried means carried: nothing the card denies blocks a claim today.
    assert_eq!(reason(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)"), "ok", "a deferred class blocks nothing it can't fire");
}

/// The GM's force lever appends a parenthetical to every HARD refusal's say:
/// physics refusals say it doesn't fit, the gated tiers' checks say the gate
/// won't part with it. The parenthetical is the lever's own words, not the
/// gate's — the bare refusal (the `say` the block prints) is untouched.
#[test]
fn force_appends_a_parenthetical_to_hard_refusals() {
    let _packs = pack::overlay_guard();
    let (conn, sid) = table();
    gm(&conn, &sid, "Mara: step(toward=Bram)");
    attr(&conn, &sid, "bram", "opening_l", "depth", "8");
    attr(&conn, &sid, PC, "rod", "length", "12");
    // A physics refusal: the lever's words say it doesn't fit.
    let c = claims::parse_line("Mara: insert(rod -> Bram.opening_l)").unwrap();
    let was = force(&conn, &sid, None, &c).unwrap_err();
    assert!(was.contains("too deep") && was.contains("doesn't fit"), "{was}");
    assert!(was.ends_with(")"), "the parenthetical is appended: {was}");
    // The gate's own bare say (what the block prints) is the refusal's, not
    // the lever's: no parenthetical in it.
    let bare = say(&conn, &sid, "Mara: insert(rod -> Bram.opening_l)").unwrap();
    assert_eq!(bare.reason, "over-edge");
    assert!(bare.say.contains("too deep") && !bare.say.contains("doesn't fit"), "the gate's bare say is untouched: {}", bare.say);
    // A gated tier's check: the lever's words say the gate won't part with it.
    crate::engine::settings::set_adult(&conn, false, false).unwrap();
    let c2 = claims::parse_line("Mara: insert(rod -> Bram.opening_l)").unwrap();
    let was2 = force(&conn, &sid, None, &c2).unwrap_err();
    assert!(was2.contains("tracking") && was2.contains("won't part"), "{was2}");
    assert!(was2.ends_with(")"), "the parenthetical is appended: {was2}");
}
