//! The psychology mod's part in scenes (split S7): the archetypes catalog a
//! scene is written against (`scenes::Catalog`: situations, wants, the
//! sample cast, the charge between bound seats), the Glass Table's scenario
//! import, and scene pressure on minds (`pressed_minds`), which the speaker
//! weights read.

use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use crate::scenes::{tidy, save, Beat, Context, Catalog, Change, Charge, Clock, MemberKind, MemberRef, Opener, Role, Scene, SituationRef, Tension, Track, Trigger};

/// The archetypes pack as a scene catalog.
pub struct Archetypes;
pub static CATALOG: Archetypes = Archetypes;

impl Catalog for Archetypes {
    fn situation(&self, id: &str) -> Option<SituationRef> {
        super::archetypes::pack().situation(id).map(|x| SituationRef { id: x.id.clone(), name: x.name.clone(), intensity: x.intensity.clone(), escalation_pattern: x.escalation_pattern.clone() })
    }
    fn is_want(&self, id: &str) -> bool {
        super::archetypes::pack().primitive(id).is_some()
    }
    fn has_sample(&self, id: &str) -> bool {
        super::archetypes::sample_cast().iter().any(|c| c.id == id)
    }
    fn charge(&self, conn: &Connection, members: &[MemberRef]) -> Result<serde_json::Value, String> {
        serde_json::to_value(super::readings::cast_matrix(conn, members)?).map_err(|e| e.to_string())
    }
}

/// A situation as the scene form offers it.
#[derive(Debug, Clone, Serialize)]
pub struct SituationInfo {
    pub id: String,
    pub name: String,
    pub category: String,
    pub essence: String,
    pub intensity: String,
    pub escalation_pattern: String,
}

/// The catalog's situations, for the Tension picker.
pub fn situations() -> Vec<SituationInfo> {
    super::archetypes::pack()
        .situations
        .iter()
        .map(|x| SituationInfo {
            id: x.id.clone(),
            name: x.name.clone(),
            category: x.category.clone(),
            essence: x.essence.clone(),
            intensity: x.intensity.clone(),
            escalation_pattern: x.escalation_pattern.clone(),
        })
        .collect()
}

// ───────────────────────── scenario import ─────────────────────────

fn s_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

/// Prose from a YAML block: the file's hard line wraps undone, paragraphs kept.
fn prose_of(v: &Value, k: &str) -> String {
    s_of(v, k)
        .split("\n\n")
        .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn f_of(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64)
}

/// "the-host-canonical" → "the host" for a role name.
fn role_name_of(id: &str) -> String {
    id.trim_end_matches("-canonical").trim_end_matches("-personified").replace('-', " ")
}

/// A scenario YAML from the archetypes research (the Glass Table's format)
/// as a scene. Participants become roles: a participant that is one of the
/// shipped sample cast is bound to it; any other keeps its role note and is
/// left open (Kyma doesn't ship the research's other compositions).
/// Resources become tracks, scheduled events beats on the turn clock, and
/// conditional events beats on a track's band.
pub fn from_scenario_yaml(text: &str, file: &str) -> Result<Scene, String> {
    let v: Value = serde_yaml::from_str(text).map_err(|e| format!("That isn't a scenario file this can read: {e}"))?;
    if !v.is_object() || v.get("participants").is_none() && v.get("opening_prompt").is_none() {
        return Err("That file has no participants or opening prompt, so it doesn't look like a scenario.".into());
    }
    let samples = super::archetypes::sample_cast();
    let mut roles = Vec::new();
    for (i, p) in v.get("participants").and_then(Value::as_array).cloned().unwrap_or_default().iter().enumerate() {
        let cid = s_of(p, "character_id");
        let sample = samples.iter().find(|c| c.id == cid);
        roles.push(Role {
            name: match sample {
                Some(_) => role_name_of(&cid),
                // Someone from the research's other compositions: an open
                // seat named after them ("harriet-tubman-canonical").
                None if !cid.is_empty() => role_name_of(&cid)
                    .split(' ')
                    .map(|w| {
                        let mut c = w.chars();
                        c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
                None => format!("participant {}", i + 1),
            },
            kind: "npc".into(),
            note: prose_of(p, "role_note"),
            bound: sample.map(|c| MemberRef { kind: MemberKind::Sample, id: c.id.clone() }),
            ..Role::default()
        });
    }
    let band = |level: &str| match level {
        "abundant" => "high",
        "scarce" => "low",
        "depleted" => "empty",
        _ => "high",
    };
    let tracks = v
        .get("resources")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|r| {
            let th = r.get("thresholds").cloned().unwrap_or(Value::Null);
            Track {
                id: s_of(r, "resource_id"),
                name: s_of(r, "name"),
                note: prose_of(r, "description"),
                start: f_of(r, "initial_value").unwrap_or(0.0),
                min: f_of(r, "min_value").unwrap_or(0.0),
                max: f_of(r, "max_value").unwrap_or(100.0),
                high_above: f_of(&th, "abundant_above"),
                low_below: f_of(&th, "scarce_below"),
                empty_below: f_of(&th, "depleted_below"),
                drift: f_of(r, "passive_change_per_turn").unwrap_or(0.0),
            }
        })
        .collect();
    let beats = v
        .get("events")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|e| {
            let conditional = s_of(e, "trigger_type") == "conditional";
            Beat {
                name: s_of(e, "name"),
                text: prose_of(e, "description"),
                trigger: if conditional {
                    Trigger {
                        kind: "band".into(),
                        turn: None,
                        track: Some(s_of(e, "trigger_resource_id")),
                        band: Some(band(&s_of(e, "trigger_level")).into()),
                    }
                } else {
                    Trigger {
                        kind: "turn".into(),
                        turn: e.get("trigger_turn").and_then(Value::as_u64).map(|t| t as u32),
                        ..Trigger::default()
                    }
                },
                changes: e
                    .get("resource_changes")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .map(|c| Change { track: s_of(c, "resource_id"), delta: f_of(c, "delta").unwrap_or(0.0) })
                    .collect(),
                repeatable: e.get("repeatable").and_then(Value::as_bool).unwrap_or(false),
            }
        })
        .collect();
    let description = prose_of(&v, "description");
    // The first sentence is the logline; the rest of the first paragraph is
    // usually what's at stake. Later paragraphs are notes for the engine.
    let first = description.split("\n\n").next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    let (logline, stakes) = match first.find(". ") {
        Some(i) => (first[..=i].to_string(), first[i + 2..].to_string()),
        None => (first, String::new()),
    };
    let situations: Vec<String> = v
        .get("situations")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let mode = s_of(&v, "mode");
    let scene = Scene {
        title: s_of(&v, "name"),
        logline,
        roles,
        context: Context { setting: prose_of(&v, "context"), ..Context::default() },
        tension: Tension { stakes, situations, ..Tension::default() },
        charge: Charge { intent: mode, ..Charge::default() },
        opener: Opener { text: prose_of(&v, "opening_prompt"), ..Opener::default() },
        beats,
        tracks,
        clock: Clock {
            turns: v.pointer("/termination_conditions/max_turns").and_then(Value::as_u64).map(|t| t as u32),
            shape: None,
        },
        origin: "imported".into(),
        source: file.to_string(),
        ..Scene::default()
    };
    tidy(scene, Some(&CATALOG))
}

pub fn import_scenario(conn: &Connection, path: &str) -> Result<Scene, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("Couldn't read {path}: {e}"))?;
    let file = std::path::Path::new(path).file_name().and_then(|f| f.to_str()).unwrap_or(path);
    let s = from_scenario_yaml(&text, file)?;
    save(conn, s, Some(&CATALOG))
}

/// Situation pressure on who speaks next: the primitives the scene's
/// situations press on weigh more, by the clock. Each targeting situation
/// adds up to 20% (the research's 1.2) at full pressure, so pressure
/// sharpens what a line stirs; it never stirs anyone on its own.
pub fn pressed_minds(minds: &[super::archetypes::perception::Mind], s: &Scene, pressure: f64) -> Vec<super::archetypes::perception::Mind> {
    let m = super::archetypes::pressure::compute_modifiers(&s.tension.situations);
    let k = pressure.clamp(0.0, 1.5);
    let lift = |w: f64, id: &str| w * (1.0 + (m.amplification(id) - 1.0) * k);
    minds
        .iter()
        .map(|mind| {
            let mut mind = mind.clone();
            for c in mind.primary.iter_mut().chain(mind.shadow.iter_mut()) {
                c.weight = lift(c.weight, &c.primitive_id);
            }
            mind
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenes::*;
    use rusqlite::Connection;

    fn cat() -> Option<&'static dyn Catalog> {
        Some(&CATALOG)
    }

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    #[test]
    fn the_clock_takes_the_strongest_situations_shape_unless_the_author_sets_one() {
        let p = super::super::archetypes::pack();
        let mut by_intensity: Vec<&super::super::archetypes::Situation> = p.situations.iter().collect();
        by_intensity.sort_by_key(|s| INTENSITY_ORDER.iter().position(|i| *i == s.intensity).unwrap_or(1));
        let weak = by_intensity.first().unwrap();
        let strong = by_intensity.last().unwrap();
        let mut s = Scene { tension: Tension { situations: vec![weak.id.clone(), strong.id.clone()], ..Default::default() }, ..Default::default() };
        s.clock.turns = Some(10);
        let c = clock_shape(&s, cat());
        assert_eq!((c.from.as_str(), c.situation.as_deref()), ("situation", Some(strong.id.as_str())));
        assert_eq!(c.shape, strong.escalation_pattern);
        assert_eq!(c.curve.len(), 10);
        s.clock.shape = Some("cyclical".into());
        let c = clock_shape(&s, cat());
        assert_eq!((c.shape.as_str(), c.from.as_str()), ("cyclical", "author"));
        assert_eq!(clock_shape(&Scene::default(), cat()).from, "none");
    }

    const GLASS: &str = r#"
scenario_id: the-glass-table
name: "The Glass Table"
description: |
  Six characters gather for an evening dinner party.
  A heist is underway.

  This scenario tests the Selective Attention Architecture.
context: |
  An elegant private dining room.
mode: conflict
participants:
  - character_id: the-host-canonical
    role_note: |
      You are Celeste Varenne.
      Your cabinet key stays on your wrist.
  - character_id: someone-historical
    role_note: "You've led people through worse."
termination_conditions:
  max_turns: 30
opening_prompt: |
  The glass table is set for six.
resources:
  - resource_id: suspicion-level
    name: "Suspicion Level"
    initial_value: 15.0
    min_value: 0.0
    max_value: 100.0
    thresholds:
      abundant_above: 70.0
      scarce_below: 30.0
      depleted_below: 10.0
    passive_change_per_turn: 1.0
    description: "How much the group suspects"
events:
  - event_id: the-toast
    name: "The Toast"
    description: "Celeste rises."
    trigger_type: scheduled
    trigger_turn: 8
    resource_changes:
      - resource_id: suspicion-level
        delta: 10.0
    repeatable: false
  - event_id: the-accusation
    name: "The Accusation"
    description: "An accusation is made."
    trigger_type: conditional
    trigger_resource_id: suspicion-level
    trigger_level: abundant
situations:
  - "power-dynamics-hidden-authority"
  - "information-asymmetry"
"#;

    #[test]
    fn a_scenario_imports_as_a_scene() {
        let s = from_scenario_yaml(GLASS, "the-glass-table.yaml").unwrap();
        assert_eq!(s.title, "The Glass Table");
        assert_eq!(s.logline, "Six characters gather for an evening dinner party.");
        assert_eq!(s.tension.stakes, "A heist is underway.");
        assert_eq!(s.roles.len(), 2);
        assert_eq!(s.roles[0].name, "the host");
        assert_eq!(s.roles[0].bound, Some(MemberRef { kind: MemberKind::Sample, id: "the-host-canonical".into() }));
        assert!(s.roles[0].note.starts_with("You are Celeste Varenne."));
        assert!(!s.roles[0].note.contains('\n'), "the file's line wraps are undone");
        // Not a shipped composition: kept as an open seat with its note.
        assert_eq!((s.roles[1].name.as_str(), s.roles[1].bound.is_none()), ("Someone Historical", true));
        assert_eq!(s.opener.text, "The glass table is set for six.");
        assert_eq!(s.clock.turns, Some(30));
        assert_eq!(s.charge.intent, "conflict");
        assert_eq!(s.tracks[0].high_above, Some(70.0));
        assert_eq!(s.tracks[0].drift, 1.0);
        assert_eq!((s.beats[0].trigger.kind.as_str(), s.beats[0].trigger.turn), ("turn", Some(8)));
        assert_eq!(s.beats[0].changes, vec![Change { track: "suspicion-level".into(), delta: 10.0 }]);
        assert_eq!(s.beats[1].trigger.kind, "band");
        assert_eq!((s.beats[1].trigger.track.as_deref(), s.beats[1].trigger.band.as_deref()), (Some("suspicion-level"), Some("high")));
        // The catalog has information-asymmetry; the other id is kept aside.
        assert_eq!(s.tension.situations, ["information-asymmetry"]);
        assert_eq!(s.tension.unlisted, ["power-dynamics-hidden-authority"]);
        assert_eq!((s.origin.as_str(), s.source.as_str()), ("imported", "the-glass-table.yaml"));
        assert!(from_scenario_yaml("just: a map", "x.yaml").is_err());
        assert!(from_scenario_yaml(": : :", "x.yaml").is_err());
    }

    #[test]
    fn scenes_round_trip_and_show_their_cast() {
        let conn = db();
        let s = new_scene(&conn, "  A dinner  ", cat()).unwrap();
        assert_eq!(s.title, "A dinner");
        let blank = save(&conn, Scene { title: "  ".into(), ..Default::default() }, cat()).unwrap();
        assert_eq!(blank.title, "", "an empty title stays empty");
        delete(&conn, &blank.id).unwrap();
        assert_eq!(s.roles[0].kind, "pc");
        let mut s = get(&conn, &s.id).unwrap();
        s.roles.push(Role { name: "the host".into(), kind: "wizard".into(), wants: vec!["nurturing".into(), "not-a-primitive".into()], bound: Some(MemberRef { kind: MemberKind::Sample, id: "the-host-canonical".into() }), ..Default::default() });
        s.roles.push(Role { name: "the thief".into(), bound: Some(MemberRef { kind: MemberKind::Sample, id: "the-thief-canonical".into() }), ..Default::default() });
        s.roles.push(Role::default());
        s.tension.situations = vec!["information-asymmetry".into(), "nope".into(), "information-asymmetry".into()];
        s.tracks.push(Track { name: "The host's patience".into(), ..Default::default() });
        let s = save(&conn, s, cat()).unwrap();
        assert_eq!(s.tracks[0].id, "the_host_s_patience");
        assert_eq!(s.roles.len(), 3, "the blank role is dropped");
        assert_eq!((s.roles[1].kind.as_str(), s.roles[1].wants.clone()), ("npc", vec!["nurturing".to_string()]));
        assert_eq!(s.tension.situations, ["information-asymmetry"]);
        assert_eq!(s.tension.unlisted, ["nope"]);
        let v = view(&conn, get(&conn, &s.id).unwrap(), cat()).unwrap();
        let m = v.charge.expect("two bound roles give a matrix");
        assert_eq!(m["pairs"].as_array().unwrap().len(), 1);
        assert_eq!(v.role_of.len(), 2);
        assert_eq!(list(&conn).unwrap().len(), 1);
        delete(&conn, &s.id).unwrap();
        assert!(list(&conn).unwrap().is_empty());
    }

    #[test]
    fn a_scene_starts_a_session_and_frames_its_replies() {
        let conn = db();
        let card = |name: &str| {
            let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0",
                "data": {"name": name, "description": "", "first_mes": "Hi."}})
            .to_string();
            crate::library::parse_card(json.clone(), "json", format!("{name}.json"), json.into_bytes(), None).unwrap()
        };
        let added = crate::library::import_parsed(&conn, vec![card("Wren"), card("Tobin")], None).unwrap().added;
        let (wren, tobin) = (added[0].id.clone(), added[1].id.clone());
        let lib = |id: &str| Some(MemberRef { kind: MemberKind::Library, id: id.into() });

        let mut s = new_scene(&conn, "The night ferry", cat()).unwrap();
        assert!(start_session(&conn, &s.id, "Kit").is_err(), "nobody from the library: nothing to play");
        s.roles.push(Role { name: "the pilot".into(), note: "You steer, {{user}} pays.".into(), knows: "SECRET-KNOWS".into(), bound: lib(&wren), ..Default::default() });
        s.roles.push(Role { name: "Tobin".into(), bound: lib(&tobin), ..Default::default() });
        s.roles.push(Role { name: "the host".into(), bound: Some(MemberRef { kind: MemberKind::Sample, id: "the-host-canonical".into() }), ..Default::default() });
        s.context.place = "the river".into();
        s.tension = Tension { stakes: "A debt comes due.".into(), situations: vec!["information-asymmetry".into()], secret: "SECRET-TENSION".into(), ..Default::default() };
        s.opener.text = "Fog. {{user}} steps aboard.".into();
        let s = save(&conn, s, cat()).unwrap();

        let v = start_session(&conn, &s.id, "Kit").unwrap();
        assert_eq!(v.title, "The night ferry");
        assert_eq!(v.scene_id.as_deref(), Some(s.id.as_str()));
        assert_eq!(v.cast.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Wren", "Tobin"], "the sample seat can't speak");
        assert_eq!((v.messages[0].kind.as_str(), v.messages[0].content.as_str()), ("scene", "Fog. Kit steps aboard."));
        assert_eq!(of_session(&conn, &v.id).unwrap().id, s.id);

        let cast = crate::chat::cast_cards(&conn, &v.id).unwrap();
        let mut now = now_of(&s, &[], cat());
        now.pressing = pressure_words(0.6).into();
        let lane = scene_lane(&s, &cast, &cast[0], "Kit", &now);
        assert!(lane.contains("What's at stake: A debt comes due."));
        assert!(lane.contains("Where: the river."));
        assert!(lane.contains("Pressing on everyone (hard): Information Asymmetry."), "{lane}");
        assert!(lane.contains("Wren is the pilot"));
        assert!(!lane.contains("Tobin is"), "a seat named for its card says nothing new");
        assert!(lane.contains("## Wren's part in this scene\nYou steer, Kit pays."));
        assert!(!lane.contains("SECRET"), "GM-only fields never reach the model");
        assert!(!scene_lane(&s, &cast, &cast[1], "Kit", &now).contains("part in this scene"));

        // The clock: the first reply is turn 1; it never runs past the end.
        assert_eq!(pressure_now(&s, 0, cat()).0, 1);
        assert_eq!(pressure_now(&s, 500, cat()).0, 12);
    }

    #[test]
    fn pressure_sharpens_what_the_situations_press_on() {
        use super::super::archetypes::perception::{Cue, Mind};
        let sit = super::super::archetypes::pack().situation("information-asymmetry").unwrap();
        let pressed = sit.pressure_targets[0].primitive_id.clone();
        let mind = Mind {
            id: "m".into(),
            primary: vec![Cue { primitive_id: pressed.clone(), weight: 0.5, text: String::new() }, Cue { primitive_id: "not-pressed".into(), weight: 0.5, text: String::new() }],
            shadow: vec![],
        };
        let s = Scene { tension: Tension { situations: vec![sit.id.clone()], ..Default::default() }, ..Default::default() };
        let full = pressed_minds(&[mind.clone()], &s, 1.0);
        assert!((full[0].primary[0].weight - 0.6).abs() < 1e-9, "1.2× at full pressure");
        assert_eq!(full[0].primary[1].weight, 0.5);
        assert_eq!(pressed_minds(&[mind], &s, 0.0)[0].primary[0].weight, 0.5, "no pressure, no change");
    }

    #[test]
    fn beats_happen_and_tracks_move_as_the_scene_plays() {
        let conn = db();
        let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Hal", "description": ""}}).to_string();
        let parsed = crate::library::parse_card(json.clone(), "json", "hal.json".into(), json.into_bytes(), None).unwrap();
        let hal = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();

        // Winter Camp, cut down: food drifts down 5 a turn and panics when low;
        // a blizzard on turn 2 knocks morale; a repeatable chill every 3 turns.
        let mut s = new_scene(&conn, "Winter Camp", cat()).unwrap();
        s.roles.push(Role { name: "Hal".into(), bound: Some(MemberRef { kind: MemberKind::Library, id: hal }), ..Default::default() });
        let track = |id: &str, start: f64, drift: f64, low: Option<f64>| Track { id: id.into(), name: id.into(), start, max: 100.0, drift, low_below: low, ..Default::default() };
        s.tracks = vec![track("food", 20.0, -5.0, Some(15.0)), track("morale", 50.0, 0.0, None)];
        let change = |t: &str, d: f64| Change { track: t.into(), delta: d };
        s.beats = vec![
            Beat { name: "Blizzard".into(), text: "Snow, {{user}}.".into(), trigger: Trigger { kind: "turn".into(), turn: Some(2), ..Default::default() }, changes: vec![change("morale", -10.0)], ..Default::default() },
            Beat { name: "Panic".into(), text: "Someone counts the rations.".into(), trigger: Trigger { kind: "band".into(), track: Some("food".into()), band: Some("low".into()), ..Default::default() }, changes: vec![change("morale", -5.0)], ..Default::default() },
            Beat { name: "Chill".into(), trigger: Trigger { kind: "turn".into(), turn: Some(3), ..Default::default() }, repeatable: true, ..Default::default() },
        ];
        let s = save(&conn, s, cat()).unwrap();
        let v = start_session(&conn, &s.id, "Kit").unwrap();
        let reply = || {
            crate::chat::append(&conn, &v.id, "npc", Some(&v.cast[0].id), "…").unwrap();
            advance(&conn, &v.id).unwrap()
        };
        let beats = || crate::chat::messages(&conn, &v.id).unwrap().into_iter().filter_map(|m| m.beat).collect::<Vec<_>>();
        let now = || session_now(&conn, &v.id, cat()).unwrap().unwrap();

        assert_eq!(reply(), 0, "turn 1: food 15, not yet low");
        assert_eq!(now().tracks[0].value, 15.0);
        assert_eq!(reply(), 2, "turn 2: the blizzard, and food (10) is low");
        assert_eq!(beats(), ["Blizzard", "Panic"]);
        let m = crate::chat::messages(&conn, &v.id).unwrap();
        assert!(m.iter().any(|m| m.content == "Snow, Kit."), "macros are filled");
        assert_eq!((now().tracks[1].value, now().tracks[0].band.as_deref()), (35.0, Some("low")));
        assert_eq!(reply(), 1, "turn 3: the chill; panic doesn't repeat");
        assert_eq!(beats(), ["Blizzard", "Panic", "Chill"]);
        assert_eq!((reply(), reply(), reply()), (0, 0, 1), "the chill comes back on turn 6");
        assert_eq!(now().tracks[0].value, 0.0, "tracks stay in their range");
        assert!(scene_lane(&s, &v.cast.iter().map(|c| crate::chat::card(&conn, &c.id).unwrap().unwrap()).collect::<Vec<_>>(), &crate::chat::card(&conn, &v.cast[0].id).unwrap().unwrap(), "Kit", &now()).contains("How things stand: food is low."));

        // Rewind folds it all back: the log is the record.
        let first = crate::chat::messages(&conn, &v.id).unwrap().into_iter().find(|m| m.kind == "npc").unwrap();
        crate::chat::rewind_to(&conn, &v.id, &first.id).unwrap();
        assert!(beats().is_empty());
        assert_eq!((now().turn, now().tracks[0].value, now().tracks[1].value), (1, 15.0, 50.0));
    }

    #[test]
    fn beat_cues_and_a_test_fire_is_marked_in_the_log() {
        let conn = db();
        let json = serde_json::json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Hal", "description": ""}}).to_string();
        let parsed = crate::library::parse_card(json.clone(), "json", "hal.json".into(), json.into_bytes(), None).unwrap();
        let hal = crate::library::import_parsed(&conn, vec![parsed], None).unwrap().added[0].id.clone();

        let mut s = new_scene(&conn, "Winter Camp", cat()).unwrap();
        s.roles.push(Role { name: "Hal".into(), bound: Some(MemberRef { kind: MemberKind::Library, id: hal }), ..Default::default() });
        s.tracks = vec![Track { id: "food".into(), name: "Food Supply".into(), start: 20.0, max: 100.0, drift: -5.0, low_below: Some(15.0), ..Default::default() }];
        s.beats = vec![
            Beat { name: "Blizzard".into(), text: "Snow, {{user}}.".into(), trigger: Trigger { kind: "turn".into(), turn: Some(2), ..Default::default() }, ..Default::default() },
            Beat { name: "Panic".into(), trigger: Trigger { kind: "band".into(), track: Some("food".into()), band: Some("low".into()), ..Default::default() }, ..Default::default() },
            Beat { name: "Chill".into(), trigger: Trigger { kind: "turn".into(), turn: Some(8), ..Default::default() }, repeatable: true, ..Default::default() },
        ];
        let s = save(&conn, s, cat()).unwrap();
        let v = start_session(&conn, &s.id, "Kit").unwrap();
        let cues: Vec<String> = beats_now(&conn, &v.id).unwrap().into_iter().map(|b| b.cue).collect();
        assert_eq!(cues, ["turn 2", "when Food Supply is low", "every 8 turns"]);
        let states = |c: &rusqlite::Connection| beats_now(c, &v.id).unwrap().into_iter().map(|b| (b.key, b.state)).collect::<Vec<_>>();
        assert_eq!(states(&conn)[0], ("Blizzard".to_string(), "waiting".to_string()));

        // A test fire tells the beat as advance would, marked as a test.
        crate::chat::append(&conn, &v.id, "npc", Some(&v.cast[0].id), "…").unwrap();
        let view = fire_beat(&conn, &v.id, "Blizzard", true).unwrap();
        let line = view.messages.iter().find(|m| m.beat.as_deref() == Some("Blizzard")).unwrap();
        assert_eq!((line.kind.as_str(), line.test, line.content.as_str()), ("scene", true, "Snow, Kit."));
        assert_eq!(states(&conn)[0], ("Blizzard".to_string(), "test-fired".to_string()));
        assert!(fire_beat(&conn, &v.id, "Blizzard", true).is_err(), "a beat that is not repeatable is told once");
        assert!(fire_beat(&conn, &v.id, "Nope", true).is_err());

        // A repeatable beat can be test-fired again; a real fire is not marked.
        fire_beat(&conn, &v.id, "Chill", true).unwrap();
        fire_beat(&conn, &v.id, "Chill", false).unwrap();
        let chill = beats_now(&conn, &v.id).unwrap().into_iter().find(|b| b.key == "Chill").unwrap();
        assert_eq!(chill.state, "fired", "the last telling is the real one");

        // Rewind to the line before the test: the beat is waiting again.
        let before = crate::chat::messages(&conn, &v.id).unwrap().into_iter().find(|m| m.kind == "npc").unwrap();
        crate::chat::rewind_to(&conn, &v.id, &before.id).unwrap();
        assert_eq!(states(&conn)[0], ("Blizzard".to_string(), "waiting".to_string()));
    }
}
