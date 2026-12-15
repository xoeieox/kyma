//! Tests for spots (D-299): the base list is well formed, a spot word reaches
//! the limb it sits in with the finer place kept, an unknown word falls back
//! to the nearest parent, and a gated word is never read as a nearby spot.

use rusqlite::{params, Connection};

use super::*;

fn overlay() {
    // Check-and-reload by name, not `Once`: the list can be wiped mid-suite
    // by other members (`pack::take` via `packs::load`, settings reloads).
    // Every test here, and every test that can wipe, holds
    // `pack::overlay_guard()` for its whole run, so the check and the reload
    // are atomic against a wipe; each name leaks at most one pack per wipe.
    let have: Vec<String> = pack::overlays().iter().map(|p| p.name.clone()).collect();
    if !have.iter().any(|n| n == "overlay-template") {
        let p = pack::parse_overlay(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/body/packs/template.overlay.json"))).unwrap();
        pack::load_overlay(p);
    }
    if !have.iter().any(|n| n == "overlay-spots-test") {
        // A gated word that is also a base spot's word: the gated pack answers it.
        let q = pack::parse_overlay(
            r#"{"name":"overlay-spots-test","version":"0.1","extends":"body-base","families":[{"id":"fam_q","label":"Family Q (gated)","tier":"adult","parts":[{"id":"part_q","label":"part q","on":"thigh","aka":["patella"]}]}],"items":[]}"#,
        )
        .unwrap();
        pack::load_overlay(q);
    }
}

fn db() -> (Connection, String) {
    overlay();
    let conn = Connection::open_in_memory().unwrap();
    crate::schemas::migrate(&conn).unwrap();
    conn.execute("INSERT INTO chat_session (id, title, user_name, created_at, updated_at) VALUES ('s', 'T', 'Mara', 'x', 'x')", params![]).unwrap();
    track(&conn, "s", true).unwrap();
    write(&conn, "s", "engine", None, "", &Event::Enter { id: "bram".into(), name: "Bram".into(), rig: None }).unwrap();
    gm(&conn, "s", "Mara: step(toward=Bram)");
    (conn, "s".into())
}

fn verdict(conn: &Connection, sid: &str, c: &str) -> rules::Verdict {
    let s = state_of(conn, sid).unwrap();
    rules::judge(&s, &claims::parse_line(c).unwrap(), None)
}

fn gm(conn: &Connection, sid: &str, c: &str) {
    let p = commit(conn, sid, "gm", None, None, &[claims::parse_line(c).unwrap()], false).unwrap();
    assert!(p.refused.is_empty(), "{c}: {:?}", p.refused);
}

/// Mara touches `Bram.<word>`; the contact it makes.
fn touch(word: &str) -> state::Contact {
    let (conn, sid) = db();
    gm(&conn, &sid, &format!("Mara: touch(hand_r -> Bram.{word})"));
    state_of(&conn, &sid).unwrap().contacts.into_iter().find(|c| c.from == PC).expect("a contact")
}

#[test]
fn the_base_spot_list_is_well_formed() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let base = pack::base();
    assert!(base.spots.len() >= 40, "{}", base.spots.len());
    let region = |id: &str| base.regions.iter().find(|r| r.id == id);
    let mut words: Vec<(String, String)> = Vec::new();
    for s in &base.spots {
        let within = region(&s.within).unwrap_or_else(|| panic!("{}: {} isn't a region", s.id, s.within));
        assert!(!within.paired || s.paired, "{}: sits in a paired region, so it is paired", s.id);
        assert!(matches!(s.size.as_str(), "part" | "small"), "{}: size {}", s.id, s.size);
        assert!(!s.near.is_empty(), "{}: a miss has to land somewhere", s.id);
        for n in &s.near {
            assert!(base.spot(n).is_some() || region(n).is_some(), "{}: near {n} is no spot or region", s.id);
            assert_ne!(n, &s.id, "{}: near itself", s.id);
        }
        assert!(base.regions.iter().all(|r| r.id != s.id), "{}: is already a region", s.id);
        for w in std::iter::once(s.id.clone()).chain(std::iter::once(s.label.clone())).chain(s.aka.iter().cloned()) {
            let w = pack::slugify(&w);
            if let Some((_, other)) = words.iter().find(|(x, o)| *x == w && *o != s.id) {
                panic!("{w} names both {} and {other}", s.id);
            }
            words.push((w, s.id.clone()));
        }
    }
}

#[test]
fn the_words_play_reaches_for_find_their_spot_in_the_limb_it_sits_in() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    // The audit's gaps first (BODY-PART-COVERAGE r1 §2), then the everyday ones.
    for (word, spot, region) in [
        ("eyes", "eye_r", "face"),
        ("ribs", "ribs_r", "chest"),
        ("jaw", "jaw_r", "face"),
        ("throat", "throat", "neck"),
        ("palm", "palm_r", "hand_r"),
        ("knuckles", "knuckles_r", "hand_r"),
        ("spine", "spine", "back"),
        ("belly", "belly", "waist"),
        ("stomach", "belly", "waist"),
        ("heel", "heel_r", "foot_r"),
        ("thumb", "thumb_r", "hand_r"),
        ("teeth", "teeth", "face"),
        ("mouth", "mouth", "face"),
        ("chin", "chin", "face"),
        ("nose", "nose", "face"),
        ("collar bone", "collarbone_r", "chest"),
        ("nape", "nape", "neck"),
        ("armpit", "armpit_r", "shoulder_r"),
        ("back of the knee", "back_of_knee_r", "knee_r"),
        ("toes", "toes_r", "foot_r"),
        ("sole", "sole_r", "foot_r"),
        ("forehead", "forehead", "head"),
        ("lips", "lips", "face"),
        ("tongue", "tongue", "face"),
        // Ordinary parts of everyone's body (D-301): the groin, buttocks and breasts.
        ("groin", "groin", "waist"),
        ("buttocks", "buttock_r", "waist"),
        ("her breasts", "breast_r", "chest"),
    ] {
        let c = touch(word);
        assert_eq!((c.spot.as_deref(), c.region.as_deref()), (Some(spot), Some(region)), "{word}");
    }
}

#[test]
fn a_side_goes_to_the_spot_and_the_limb_it_sits_in() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let c = touch("left palm");
    assert_eq!((c.spot.as_deref(), c.region.as_deref()), (Some("palm_l"), Some("hand_l")));
    let c = touch("right collarbone");
    assert_eq!((c.spot.as_deref(), c.region.as_deref()), (Some("collarbone_r"), Some("chest")));
    let c = touch("collarbone_l");
    assert_eq!(c.spot.as_deref(), Some("collarbone_l"));
}

#[test]
fn the_record_says_the_spot_not_just_the_limb() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    gm(&conn, &sid, "Mara: touch(hand_r -> Bram.left collarbone)");
    let b = block(&state_of(&conn, &sid).unwrap(), None, &[]);
    assert!(b.contains("Mara touches Bram's left collarbone (right hand)"), "{b}");
    // The same spot again is the same touch; another spot on the same limb is another.
    gm(&conn, &sid, "Mara: touch(hand_r -> Bram.left collarbone)");
    gm(&conn, &sid, "Mara: release(all)");
    gm(&conn, &sid, "Mara: touch(hand_r -> Bram.sternum)");
    let b = block(&state_of(&conn, &sid).unwrap(), None, &[]);
    assert!(b.contains("Bram's sternum") && !b.contains("collarbone"), "{b}");
}

#[test]
fn a_word_with_no_spot_falls_back_to_the_nearest_parent_and_keeps_the_finer_word() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let c = touch("upper chest");
    assert_eq!((c.region.as_deref(), c.spot.as_deref()), (Some("chest"), Some("upper_chest")));
    let c = touch("outer left thigh");
    assert_eq!((c.region.as_deref(), c.spot.as_deref()), (Some("thigh_l"), Some("outer_thigh")));
    let (conn, sid) = db();
    gm(&conn, &sid, "Mara: touch(hand_r -> Bram.upper chest)");
    assert!(block(&state_of(&conn, &sid).unwrap(), None, &[]).contains("Bram's upper chest"));
    // A spot's own word with more around it still finds the spot.
    assert_eq!(touch("scar on the throat").spot.as_deref(), Some("throat"));
    // Parts the body already has are untouched by any of this.
    assert_eq!((touch("wrist_l").spot, touch("fist").region.as_deref().map(str::to_string)), (None, Some("hand_r".into())));
}

#[test]
fn a_word_nothing_names_still_refuses_in_words_about_the_game() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    let v = verdict(&conn, &sid, "Mara: touch(hand_r -> Bram.zorp)");
    let r = v.refusal.expect("refused");
    assert_eq!(r.reason, "no-such-region");
    assert!(r.say.contains("Kyma isn't tracking") && r.say.contains("in this game"), "{}", r.say);
    assert!(!r.say.to_lowercase().contains("has no"), "never says a body lacks it: {}", r.say);
}

#[test]
fn a_spot_is_a_target_only_the_limb_still_acts() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    // Mara's palm is not a limb that can hold: the hand does.
    assert_eq!(verdict(&conn, &sid, "Mara: grab(palm -> Bram.wrist_l)").refusal.map(|r| r.reason).as_deref(), Some("no-such-region"));
    // A held spot is held through its limb: the throat is a neck hold.
    gm(&conn, &sid, "Mara: grab(hand_r -> Bram.throat)");
    let s = state_of(&conn, &sid).unwrap();
    let c = s.contacts.iter().find(|c| c.from == PC).unwrap();
    assert_eq!((c.kind.word(), c.region.as_deref(), c.spot.as_deref()), ("holds", Some("neck"), Some("throat")));
}

#[test]
fn a_gated_word_the_game_isnt_tracking_refuses_neutrally_and_never_falls_back() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let (conn, sid) = db();
    let neutral = |c: &str| {
        let r = verdict(&conn, &sid, c).refusal.unwrap_or_else(|| panic!("{c} went through"));
        assert_eq!(r.say, rules::NOT_TRACKED, "{c}");
        r.reason
    };
    // No such part on this body: nothing recorded, and not "groin" or "waist" either.
    assert_eq!(neutral("Mara: touch(hand_r -> Bram.part-a)"), "no-such-region");
    assert_eq!(neutral("Mara: touch(hand_r -> Bram.part a on the waist)"), "no-such-region");
    // A gated pack's word that a base spot also answers to is the pack's.
    assert_eq!(neutral("Mara: touch(hand_r -> Bram.patella)"), "no-such-region");
    gm(&conn, &sid, "Mara: touch(hand_r -> Bram.kneecap)");
    gm(&conn, &sid, "Mara: release(all)");
    // The part is on the body but the gate is off, or the body is under 18:
    crate::engine::settings::set_adult(&conn, true, true).unwrap();
    set_age(&conn, &sid, "bram", Some(30)).unwrap();
    set_parts(&conn, &sid, "bram", &[port::Row { part: "part_a".into(), ..Default::default() }]).unwrap();
    assert!(!state_of(&conn, &sid).unwrap().body("bram").unwrap().parts.is_empty());
    assert_eq!(neutral("Mara: touch(hand_r -> Bram.part_a_l)"), "not-in-scene");
    set_scene(&conn, &sid, vec!["fam_x".into()], vec![]).unwrap();
    assert_eq!(neutral("Mara: touch(hand_r -> Bram.part_a_l)"), "not-adult", "Mara has no stated age: nobody is told whose age it is");
    set_age(&conn, &sid, PC, Some(30)).unwrap();
    assert!(verdict(&conn, &sid, "Mara: touch(hand_r -> Bram.part_a_l)").ok(), "declared, both adults, the setting on");
    crate::engine::settings::set_adult(&conn, false, false).unwrap();
    assert_eq!(neutral("Mara: touch(hand_r -> Bram.part_a_l)"), "tier-off");
}

#[test]
fn an_overlay_cant_take_a_base_spots_name_for_a_part() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let err = pack::parse_overlay(r#"{"name":"clash","version":"0.1","extends":"body-base","families":[{"id":"f","label":"F","parts":[{"id":"palm","label":"palm","on":"hand"}]}],"items":[]}"#).unwrap_err();
    assert!(err.contains("already a spot"), "{err}");
}

#[test]
fn the_readers_and_speakers_prompts_name_the_finer_places_wave7() {
    let _packs = pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    // WO11 / wave 8: the models were only told limbs, so a palm came back as a wrist.
    let line = mod_parts_line();
    for w in ["palm", "instep", "kneecap", "throat", "nape", "hair", "ear_l", "hip_l"] {
        assert!(line.contains(w), "{w}: {line}");
    }
    assert!(super::pc_rules("Kit").contains("palm"));
    assert!(super::reply_prompt("", "Vera", "x").contains("instep"));
    assert!(super::rule("Vera").contains("kneecap"));
    assert!(super::table_rule().contains("collarbone"));
}

fn mod_parts_line() -> String {
    super::parts_line()
}
