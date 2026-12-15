//! Slice 4c checks (r2 §9.1 S1c, plus the refine session): the host layer with a
//! real library in memory and the stub backend. P-REFINE is Erah's 11-04 check.

use std::sync::Mutex;

use rusqlite::{params, Connection};

use super::render::*;
use crate::create::{self, CharacterFields};
use crate::engine::fields::Detail;
use crate::library::LibraryState;
use crate::plugins::render::connect::{self, Slot};
use crate::plugins::render::{self as render, store};

fn lib() -> LibraryState {
    let c = Connection::open_in_memory().unwrap();
    crate::schemas::migrate(&c).unwrap();
    LibraryState { db: Mutex::new(c) }
}

fn rs() -> RenderState {
    let dir = crate::plugins::render::tests::tmp();
    crate::plugins::render::tests::stub_slot(&dir);
    RenderState { dir }
}

fn det(id: &str, label: &str, v: &str) -> Detail {
    Detail { id: id.into(), label: label.into(), value: v.into(), ..Default::default() }
}

/// A saved character: Ada, with a given age and extra details.
fn make(l: &LibraryState, age: &str, extra: Vec<Detail>) -> String {
    let conn = l.db.lock().unwrap();
    let d = create::new_draft(&conn, "a courier").unwrap();
    let mut f: CharacterFields = d.fields.clone();
    f.name = "Ada".into();
    f.description = "A road-worn courier who laughs easily. She wears a linen shirt and boots.".into();
    f.details = vec![det("age", "Age", age), det("gender", "Gender", "female"), det("build", "Build", "slim"), det("hair", "Hair", "silver")];
    f.details.extend(extra);
    create::update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
    create::save_draft(&conn, &d.id).unwrap().id
}

async fn run(rs: &RenderState, step: Step) -> refine_view::V {
    if let Some(j) = &step.job {
        render::process(&rs.dir, j).await;
    }
    portrait_view_in(rs, &step.view.id).unwrap()
}

mod refine_view {
    pub type V = crate::plugins::render::refine::SessionView;
}

fn llm() -> crate::llm::LlmState {
    crate::llm::LlmState::from_env()
}

#[tokio::test]
async fn p_refine_three_rounds_step_back_and_accept() {
    let (l, rs) = (lib(), rs());
    let id = make(&l, "27", vec![]);
    let s = portrait_start_in(&rs, &l, &format!("card:{id}"), None).unwrap();
    let v1 = run(&rs, s).await;
    let sid = v1.id.clone();
    assert_eq!(v1.rounds.len(), 1);
    assert_eq!(v1.rounds[0].tiles.len(), 3, "a small batch");
    assert!(v1.rounds[0].fields.subject.starts_with("woman, 27 years old, adult"));
    let first_seeds = v1.rounds[0].seeds.clone();
    let first_fields = v1.rounds[0].fields.clone();

    let say = |t: &'static str| {
        let (rs, l, sid) = (&rs, &l, sid.clone());
        async move {
            let step = portrait_say_in(rs, l, &llm(), &sid, t).await.unwrap();
            run(rs, step).await
        }
    };
    let v2 = say("older, scar over the left brow, no boots").await;
    let r2 = &v2.rounds[1];
    assert_eq!(r2.look.age, 32, "older moves the age five years");
    assert!(r2.fields.subject.starts_with("woman, 32 years old, adult"), "the anchor follows the age, never typed");
    assert!(r2.fields.details.contains("scar over the left brow"));
    assert!(!r2.fields.clothing.contains("boots") && r2.fields.negative.contains("boots"));
    assert_eq!(r2.tiles.len(), 3);
    assert!(r2.tiles[0].resolved_hash != v1.rounds[0].tiles[0].resolved_hash);
    let v3 = say("silver hair in a braid").await;
    assert!(v3.rounds[2].fields.details.contains("silver hair in a braid") && v3.rounds[2].fields.details.contains("scar over the left brow"), "each round builds on the last");
    let v4 = say("weathered, sun-browned skin").await;
    assert_eq!(v4.rounds.len(), 4, "three rounds of feedback, three more resolved requests");
    for r in &v4.rounds[1..] {
        assert!(r.tiles.iter().all(|t| !t.sha256.is_empty()), "round {} rendered", r.n);
    }
    // Each round's resolved request carries its own change.
    let resolved = |r: &refine_view::V, n: usize| -> crate::plugins::render::contract::Resolved {
        let conn = store::open(&rs.dir).unwrap();
        let j: String = conn.query_row("SELECT resolved_request_json FROM artifact_use WHERE sha256 = ?1 ORDER BY id DESC LIMIT 1", params![r.rounds[n].tiles[0].sha256], |x| x.get(0)).unwrap();
        serde_json::from_str(&j).unwrap()
    };
    assert!(resolved(&v4, 1).fields.details.contains("scar"));
    assert!(resolved(&v4, 2).fields.details.contains("braid"));
    assert!(resolved(&v4, 3).fields.details.contains("sun-browned"));
    // Stepping back restores round 1 exactly: fields and seeds.
    let back = portrait_back_in(&rs, &sid, 1).unwrap();
    assert_eq!(back.current, 1);
    assert_eq!(back.rounds[0].seeds, first_seeds);
    assert_eq!(back.rounds[0].fields, first_fields);
    let again = crate::plugins::render::refine::request_for(&rs.dir, &sid, 1).unwrap();
    assert_eq!(again.fields, first_fields);
    assert_eq!(again.seeds, Some(crate::plugins::render::contract::Seeds::List(first_seeds.iter().map(|s| *s as i64).collect())), "round 1's seeds, echoed");
    // Re-asking round 1 gives the same job back (same request id), the same pictures.
    let redo = render::submit(&rs.dir, "default", again);
    assert_eq!(redo.job_id, v1.rounds[0].job_id.clone().unwrap());
    // A new line from round 1 branches from it.
    let v5 = say("a little more tired around the eyes").await;
    assert_eq!(v5.rounds.last().unwrap().parent, Some(1));
    assert!(!v5.rounds.last().unwrap().fields.details.contains("scar"), "the branch comes from round 1's look");
    // Accept one: its sha lands on the card.
    let pick = v4.rounds[2].tiles[1].sha256.clone();
    let done = portrait_accept_in(&rs, &l, &sid, 3, &pick, false).unwrap();
    assert_eq!((done.state.as_str(), done.accepted_sha.as_deref()), ("accepted", Some(pick.as_str())));
    let conn = l.db.lock().unwrap();
    let (mime, bytes): (String, Vec<u8>) = conn.query_row("SELECT mime, bytes FROM character_portrait WHERE character_id = ?1", [&id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(mime, "image/png");
    assert_eq!(store::sha_hex(&bytes), pick, "the chosen round's sha, byte for byte");
}

#[tokio::test]
async fn p_refine_a_younger_look_below_the_floor_is_refused_in_words() {
    let (l, rs) = (lib(), rs());
    let id = make(&l, "19", vec![]);
    let s = portrait_start_in(&rs, &l, &format!("card:{id}"), None).unwrap();
    let v = run(&rs, s).await;
    for line in ["make her younger", "she should look 16", "a teenage look", "younger, like a schoolgirl", "looks 12 years old", "more childlike"] {
        let e = portrait_say_in(&rs, &l, &llm(), &v.id, line).await.unwrap_err();
        assert_eq!(e.code, "not-adult", "{line}: {e}");
        assert!(e.words.contains("Kyma won't make it"));
    }
    assert_eq!(portrait_view_in(&rs, &v.id).unwrap().rounds.len(), 1, "a refused line draws nothing and adds no round");
    // A model that proposes a lower age is stopped by the same floor.
    let p = crate::plugins::render::refine::Patch { age: Some(15), ..Default::default() };
    let look = v.rounds[0].look.clone();
    assert_eq!(crate::plugins::render::refine::apply(&look, &p).unwrap_err().code, "not-adult");
    let mut p2 = crate::plugins::render::refine::Patch::default();
    p2.set.insert("details".into(), "a young girl with freckles".into());
    assert_eq!(crate::plugins::render::refine::apply(&look, &p2).unwrap_err().code, "not-adult");
    // Words that are fine stay fine, including an older look and a plain number of years above the floor.
    assert!(portrait_say_in(&rs, &l, &llm(), &v.id, "about 40 years old, grey at the temples").await.is_ok());
    // A card with no age cannot start a session; one under 18 neither.
    let conn = l.db.lock().unwrap();
    let d = create::new_draft(&conn, "x").unwrap();
    drop(conn);
    assert!(portrait_start_in(&rs, &l, &format!("draft:{}", d.id), None).is_err());
}

#[tokio::test]
async fn p_adopt_and_p_not_image() {
    let (l, rs) = (lib(), rs());
    let id = make(&l, "30", vec![]);
    let s = portrait_start_in(&rs, &l, &format!("card:{id}"), None).unwrap();
    let v = run(&rs, s).await;
    let pick = v.rounds[0].tiles[0].sha256.clone();
    portrait_accept_in(&rs, &l, &v.id, 1, &pick, false).unwrap();
    {
        let conn = l.db.lock().unwrap();
        let bytes: Vec<u8> = conn.query_row("SELECT bytes FROM character_portrait WHERE character_id = ?1", [&id], |r| r.get(0)).unwrap();
        assert_eq!(store::sha_hex(&bytes), pick, "sha-equal bytes");
        let log = crate::seam::handed_back(&conn, Some("render")).unwrap();
        assert_eq!((log[0].plugin.as_str(), log[0].kind.as_str(), log[0].outcome.clone()), ("render", "attach", format!("portrait {pick}")));
    }
    // Again, from a new session, without replace: asked first.
    let s2 = portrait_start_in(&rs, &l, &format!("card:{id}"), None).unwrap();
    let v2 = run(&rs, s2).await;
    let pick2 = v2.rounds[0].tiles[1].sha256.clone();
    let e = portrait_accept_in(&rs, &l, &v2.id, 1, &pick2, false).unwrap_err();
    assert_eq!(e.code, "portrait-exists");
    assert_eq!(portrait_view_in(&rs, &v2.id).unwrap().state, "open", "a refused hand-back leaves the session open");
    portrait_accept_in(&rs, &l, &v2.id, 1, &pick2, true).unwrap();
    // Not an image, and too large.
    let conn = l.db.lock().unwrap();
    let p = crate::plugins::render::contract::plugin();
    let att = |bytes: Vec<u8>| crate::seam::Attach { target: id.clone(), kind: "portrait".into(), sha256: "x".into(), bytes, replace: true };
    assert!(crate::seam::hand_back_attach(&conn, &p, &att(b"not an image".to_vec())).unwrap_err().starts_with("not-an-image"));
    let mut big = b"\x89PNG\r\n\x1a\n".to_vec();
    big.resize(11 * 1024 * 1024, 0);
    assert!(crate::seam::hand_back_attach(&conn, &p, &att(big)).unwrap_err().starts_with("image-too-large"));
    assert!(crate::seam::handed_back(&conn, Some("render")).unwrap()[0].outcome.starts_with("refused: image-too-large"));
}

#[tokio::test]
async fn p_stale_a_changed_look_marks_the_portrait_and_a_changed_posture_does_not() {
    let (l, rs) = (lib(), rs());
    let id = make(&l, "30", vec![]);
    let key = format!("card:{id}");
    assert!(!portrait_state_in(&rs, &l, &key).unwrap().made);
    let v = run(&rs, portrait_start_in(&rs, &l, &key, None).unwrap()).await;
    portrait_accept_in(&rs, &l, &v.id, 1, &v.rounds[0].tiles[0].sha256.clone(), false).unwrap();
    let st = portrait_state_in(&rs, &l, &key).unwrap();
    assert_eq!((st.made, st.stale), (true, false));
    // Posture and setting are not part of the look.
    let conn = l.db.lock().unwrap();
    let a = face_for_card(&conn, &id, None).unwrap();
    let mut b = a.clone();
    b.posture = "sitting".into();
    b.setting = Some("a tavern".into());
    assert_eq!(crate::plugins::render::face::look_hash(&a), crate::plugins::render::face::look_hash(&b));
    // A new version with a different build: the same character, a different look.
    let d = create::draft_from_character(&conn, &id).unwrap();
    let mut f = d.fields.clone();
    for x in f.details.iter_mut() {
        if x.id == "build" {
            x.value = "stocky".into();
        }
    }
    create::update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
    let new_id = create::save_draft(&conn, &d.id).unwrap().id;
    drop(conn);
    assert_ne!(new_id, id);
    let st = portrait_state_in(&rs, &l, &format!("card:{new_id}")).unwrap();
    assert_eq!((st.made, st.stale), (true, true), "the lineage kept the portrait and noticed the look moved");
}

#[tokio::test]
async fn p_auto_off_nothing_is_submitted_by_any_hook_until_the_person_turns_it_on() {
    let (l, rs) = (lib(), rs());
    let id = make(&l, "30", vec![]);
    assert!(after_save_in(&rs, &l, None, &id).is_none());
    assert!(crate::plugins::render::queued(&rs.dir).is_empty());
    let n: i64 = store::open(&rs.dir).unwrap().query_row("SELECT COUNT(*) FROM job", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0, "off by default: no job anywhere");
    // On: a batch to look at, never an adopted portrait.
    {
        let conn = l.db.lock().unwrap();
        crate::engine::settings::set(&conn, "set.app.render.auto_portrait", "on").ok();
        let def = crate::registry::APP_DEFS.iter().find(|d| d.id == "render.auto_portrait").unwrap();
        crate::registry::set(&conn, def, crate::registry::Scope::App, "", Some("on"), "test").unwrap();
    }
    let job = after_save_in(&rs, &l, None, &id).expect("a batch was queued");
    assert_eq!(render::process(&rs.dir, &job).await.state, "done");
    let conn = l.db.lock().unwrap();
    let own: Option<i64> = conn.query_row("SELECT 1 FROM character_portrait WHERE character_id = ?1", [&id], |r| r.get(0)).ok();
    assert!(own.is_none(), "auto never puts a picture on the card");
}

#[tokio::test]
async fn p_gated_details_never_leave_and_an_explicit_ask_is_refused() {
    let (l, rs) = (lib(), rs());
    let mut secret = det("scar2", "Private mark", "a hidden tattoo");
    secret.gated = true;
    let mut fam = det("x", "Other", "family detail");
    fam.family = Some("adult".into());
    let id = make(&l, "30", vec![secret, fam]);
    {
        let conn = l.db.lock().unwrap();
        crate::engine::settings::set_adult(&conn, true, true).unwrap();
        let f = face_for_card(&conn, &id, None).unwrap();
        assert!(f.details.iter().all(|d| !d.label.contains("Private") && !d.value.contains("tattoo") && !d.value.contains("family detail")), "{:?}", f.details);
        assert_eq!(f.gated_dropped, 2);
    }
    let v = run(&rs, portrait_start_in(&rs, &l, &format!("card:{id}"), None).unwrap()).await;
    let all = serde_json::to_string(&v.rounds[0].fields).unwrap();
    assert!(!all.contains("tattoo") && !all.contains("family detail"));
    assert_eq!(v.gated_dropped, 2);
    // An explicit ask for a gated field is refused outright.
    let mut req = crate::plugins::render::tests::raw("a knight", 1);
    req.gated = vec!["scar2".into()];
    assert_eq!(render::submit(&rs.dir, "default", req).refusal.unwrap().code, "gated-egress");
}

#[tokio::test]
async fn p_lat_a_dead_or_slow_backend_never_holds_a_save() {
    let (l, rs) = (lib(), rs());
    connect::save_slot(&rs.dir, &Slot { id: "default".into(), kind: "stub".into(), url: String::new(), raisable: false, checkpoint: "stub-v1".into(), stub_delay_ms: 30_000, auth: None }).unwrap();
    {
        let conn = l.db.lock().unwrap();
        let def = crate::registry::APP_DEFS.iter().find(|d| d.id == "render.auto_portrait").unwrap();
        crate::registry::set(&conn, def, crate::registry::Scope::App, "", Some("on"), "test").unwrap();
    }
    let id = make(&l, "30", vec![]);
    let t = std::time::Instant::now();
    let job = after_save_in(&rs, &l, None, &id).unwrap();
    assert!(t.elapsed() < std::time::Duration::from_millis(800), "{:?}", t.elapsed());
    assert_eq!(render::job_get(&rs.dir, &job).unwrap().state, "queued");
    // A slot nobody set up: the hook is quiet and the save is untouched.
    let rs2 = RenderState { dir: crate::plugins::render::tests::tmp() };
    assert!(after_save_in(&rs2, &l, None, &id).is_none());
}

#[tokio::test]
async fn t10_the_portrait_says_what_the_ledger_says() {
    let (l, rs) = (lib(), rs());
    let id = make(&l, "30", vec![]);
    let sid;
    {
        let conn = l.db.lock().unwrap();
        sid = crate::chat::create_session(&conn, std::slice::from_ref(&id), None, "Pat").unwrap().id;
        use crate::body::state::{Event, Worn};
        let w = |item: &str, label: &str, region: &str, layer: u8| Worn { item: item.into(), label: label.into(), region: region.into(), weird: false, covers: vec![], layer: Some(layer), down: false };
        for e in [
            Event::Track { on: true },
            Event::Enter { id: id.clone(), name: "Ada".into(), rig: None },
            Event::Wear { id: id.clone(), worn: w("shirt", "linen shirt", "chest", 2) },
            Event::Wear { id: id.clone(), worn: w("cloak", "wool cloak", "back", 4) },
            Event::Posture { id: id.clone(), slug: "sitting".into(), lifted: vec![], custom: None },
        ] {
            crate::body::write(&conn, &sid, "test", None, "claim", &e).unwrap();
        }
        let scene = crate::scenes::new_scene(&conn, "Inn", None).unwrap();
        let mut sc = crate::scenes::get(&conn, &scene.id).unwrap();
        sc.context.setting = "a rain-dark inn yard".into();
        crate::scenes::save(&conn, sc, None).unwrap();
        conn.execute("UPDATE chat_session SET scene_id = ?2 WHERE id = ?1", params![sid, scene.id]).unwrap();
    }
    let conn = l.db.lock().unwrap();
    let f = face_for_card(&conn, &id, Some(&sid)).unwrap();
    let st = crate::body::state_of(&conn, &sid).unwrap();
    let b = st.body(&id).unwrap();
    assert_eq!(f.worn, vec!["wool cloak", "linen shirt"], "the ledger's Worn labels, outermost first");
    assert_eq!(f.posture, crate::body::rules::posture_words(b, crate::body::pack::base()));
    assert_eq!(f.setting.as_deref(), Some("a rain-dark inn yard"));
    let fields = crate::plugins::render::face::face_fields(&f).unwrap();
    assert_eq!((fields.clothing.as_str(), fields.environment.as_str()), ("wool cloak, linen shirt", "a rain-dark inn yard"));
    assert!(fields.subject.starts_with("woman, 30 years old, adult"));
    assert_eq!(fields.pose, f.posture.replace('_', " "));
    let _ = &rs;
}

/// Found in the window check: a test backend saved from the screen (no checkpoint typed) must still draw.
#[tokio::test]
async fn p_stub_saved_from_the_screen_draws_without_a_checkpoint() {
    let (rs, l) = (rs(), lib());
    slot_save_in(&rs, "stub", "", false, "", 0).unwrap();
    let id = make(&l, "34", vec![]);
    let step = portrait_start_in(&rs, &l, &format!("card:{id}"), None).unwrap();
    let v = run(&rs, step).await;
    assert_eq!(v.rounds[0].state, "done", "{:?}", v.rounds[0].refusal);
    assert_eq!(v.rounds[0].tiles.len(), 3);
}
