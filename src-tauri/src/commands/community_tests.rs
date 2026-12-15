//! Slice 8 checks at the host layer, against real node processes: the real node-one
//! (`KYMA_SEAMS_NODE_DIR`, run 1) and the VM-only test fork (`KYMA_SEAMS_TESTFORK_DIR`, run 2,
//! "test fork, not Seams"). Without those variables these tests say they did not run.

use std::path::PathBuf;
use std::sync::Mutex;

use rusqlite::Connection;

use super::community::*;
use super::seams::*;
use crate::create::{self, CharacterFields};
use crate::engine::fields::Detail;
use crate::library::LibraryState;
use crate::plugins::seams::tests::{boot, boot_fork};
use crate::plugins::seams::Status;

struct Install {
    lib: LibraryState,
    st: SeamsState,
    dir: PathBuf,
}

fn install(tag: &str, name: &str, url: &str) -> Install {
    let c = Connection::open_in_memory().unwrap();
    crate::schemas::migrate(&c).unwrap();
    let d = crate::content::defs();
    let def = crate::registry::find(&d, "seams.node_url").unwrap();
    crate::registry::set(&c, def, crate::registry::Scope::App, "", Some(url), "test").unwrap();
    let base = std::env::temp_dir().join(format!("kyma-community-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let st = SeamsState { dir: base.join("seams") };
    let dir = base.join("packs");
    std::fs::create_dir_all(&dir).unwrap();
    mint_in(&st, name).unwrap();
    register_in(&st, url).unwrap();
    Install { lib: LibraryState { db: Mutex::new(c) }, st, dir }
}

fn packs(dir: &std::path::Path) -> Vec<crate::packs::Listed> {
    crate::packs::load(crate::mods::ALL, crate::app_packs::builtin(), std::slice::from_ref(&dir.to_path_buf()), &[], false).packs
}

fn det(id: &str, label: &str, v: &str) -> Detail {
    Detail { id: id.into(), label: label.into(), value: v.into(), ..Default::default() }
}

fn make(conn: &Connection, name: &str, line: &str) -> String {
    let d = create::new_draft(conn, "a courier").unwrap();
    let mut f: CharacterFields = d.fields.clone();
    f.name = name.into();
    f.description = line.into();
    f.details = vec![det("age", "Age", "34"), det("gender", "Gender", "female")];
    create::update_draft(conn, &d.id, &f, &d.provenance).unwrap();
    create::save_draft(conn, &d.id).unwrap().id
}

fn write_bundle(dir: &std::path::Path, name: &str) {
    let m = crate::bundles::Manifest { name: name.into(), version: "1".into(), description: "A kingdom kept in balance.".into(), provenance: "test".into(), mods: vec!["trackers".into()], settings: [("play.thoughts".to_string(), "hidden".to_string())].into(), ..Default::default() };
    let at = dir.join(crate::bundles::slug(name));
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(at.join(crate::bundles::FILE), m.to_text()).unwrap();
}

fn run_session(conn: &Connection, sid: &str) {
    let c = make(conn, &format!("Cast of {sid}"), "Someone at the table.");
    crate::chat::create_session_as(conn, sid, &[c], None, "Player").unwrap();
}

fn apply(i: &Install, conn: &Connection, sid: &str, name: &str) -> String {
    let report = crate::packs::load(crate::mods::ALL, crate::app_packs::builtin(), std::slice::from_ref(&i.dir), &[], false);
    crate::content::apply_to(conn, &i.dir, &report, &crate::content::Target::parse("session", sid).unwrap(), name, true).unwrap();
    crate::registry::Ctx::of_session(conn, sid).bundle.unwrap()
}

#[test]
fn the_real_node_refuses_every_share_in_its_own_words_and_nothing_is_taken() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let Some(n) = boot("c-real", true) else { return };
    let a = install("real", "Iselin", &n.url);
    let conn = a.lib.db.lock().unwrap();
    write_bundle(&a.dir, "Kingdom");
    run_session(&conn, "s1");
    let copy = apply(&a, &conn, "s1", "Kingdom");
    let ch = make(&conn, "Pell", "A cat burglar.");
    let w = crate::world::new_world(&conn, "Ambrel", "Brasswane, the bell-foundry city").unwrap();
    for (kind, id) in [("bundle", format!("copy:{copy}")), ("character", ch.clone()), ("world", w.id.clone())] {
        let o = share_in(&a.st, &conn, &a.dir, &packs(&a.dir), kind, &id).unwrap();
        assert_eq!(o.state, "refused", "{kind}");
        let c = o.outcome.unwrap();
        assert_eq!((c.http, c.code.as_str(), c.wire_kind.as_str()), (400, "unknown_kind", kind));
        assert!(c.words.contains("kind gate closed: accept {node-key, session-log}"), "{}", c.words);
    }
    let seen = list_in(&a.st, &node_url(&conn)).unwrap();
    assert!(seen.works.is_empty() && !seen.test_fork, "{seen:?}");
    assert!(!seen.node.contains("test fork"));
    // each share passed the before_share hook with no verdict, logged
    let h = hooks_in(&a.st).unwrap();
    assert_eq!(h.passes.iter().filter(|p| p.hook == "before_share" && p.verdict.is_empty()).count(), 3);
    assert!(h.taken.is_empty());
    // a take note is a session-log, so the real node does take that kind
    let c = crate::plugins::seams::share::take_note("sha256:abc", "bundle", "Kingdom", "view");
    let hash = crate::plugins::seams::sha256_hex(&c);
    let g = Gathered { asset: crate::plugins::seams::ledger::Asset { kind: "take".into(), id: "sha256:abc".into(), label: "x".into(), hash: hash.clone(), parents: vec![] }, candidate: candidate("session-log", "take:abc", c, vec![], "played", None, &hash) };
    assert_eq!(emit_in(&a.st, &n.url, &g).unwrap().status, Status::Deposited);
}

#[test]
fn the_test_fork_says_what_it_is_everywhere_it_is_named() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let Some(n) = boot_fork("c-name", false) else { return };
    let a = install("name", "Iselin", &n.url);
    let conn = a.lib.db.lock().unwrap();
    let s = status_in(&a.st, &conn).unwrap();
    let h = s.hello.unwrap();
    assert!(h.wire.ends_with("+kyma-test-fork"), "{}", h.wire);
    assert!(h.label().contains("test fork, not Seams"), "{}", h.label());
    assert!(matches!(h.compat, crate::plugins::seams::Compat::Drift { .. }));
    assert!(h.kinds.contains(&"bundle".to_string()));
    let c = list_in(&a.st, &node_url(&conn)).unwrap();
    assert!(c.test_fork && c.node.contains("test fork, not Seams"));
}

/// A shares a bundle; B finds it, takes it, plays with it changed, and publishes the change.
fn bundle_loop(permit: bool, tag: &str) {
    let Some(n) = boot_fork(tag, permit) else { return };
    let a = install(&format!("{tag}-a"), "Iselin of the Ledger", &n.url);
    let b = install(&format!("{tag}-b"), "Wick of the Foundry Yard", &n.url);
    let ca = a.lib.db.lock().unwrap();
    write_bundle(&a.dir, "Ambrel Kingdom");
    run_session(&ca, "sa");
    let copy_a = apply(&a, &ca, "sa", "Ambrel Kingdom");
    let o = share_in(&a.st, &ca, &a.dir, &packs(&a.dir), "bundle", &format!("copy:{copy_a}")).unwrap();
    assert_eq!(o.state, "shared", "{o:?}");
    assert!(!o.fork && o.node.contains("test fork, not Seams"));
    assert_eq!(o.outcome.as_ref().unwrap().creator_verified, Some(true));
    // sharing it again unchanged is a duplicate, not a second copy
    let again = share_in(&a.st, &ca, &a.dir, &packs(&a.dir), "bundle", &format!("copy:{copy_a}")).unwrap();
    assert!(again.outcome.unwrap().duplicate);

    // B discovers it: creator, fingerprint, verified, nothing installed yet
    let cb = b.lib.db.lock().unwrap();
    let seen = list_in(&b.st, &node_url(&cb)).unwrap();
    let w = seen.works.iter().find(|w| w.kind == "bundle").unwrap();
    assert_eq!((w.by.name.as_str(), w.by.verified, w.mine), ("Iselin of the Ledger", true, false));
    assert_eq!(w.by.fingerprint.len(), 8);
    assert!(crate::bundles::installed(&b.dir, vec![]).0.is_empty(), "listing downloads nothing");
    let d = detail_in(&b.st, &node_url(&cb), &w.deposit_hash).unwrap();
    assert_eq!(d.rechecked, Some(true));
    assert!(d.summary[0].contains("Ambrel Kingdom"));
    assert!(crate::bundles::installed(&b.dir, vec![]).0.is_empty(), "viewing downloads nothing either");
    assert!(hooks_in(&b.st).unwrap().passes.is_empty(), "a look is not a take: no hook, no note");

    // B takes it: asks first (view, undeclared on a node with no consent, allowed), installs, announces
    let t = take_in(&b.st, &cb, &b.dir, &w.deposit_hash, true).unwrap();
    assert_eq!(t.state, "taken", "{t:?}");
    let v = t.verdict.as_ref().unwrap();
    assert!(v.allowed);
    assert_eq!(format!("{:?}", v.verdict), if permit { "Permitted" } else { "Undeclared" });
    assert_eq!(t.installed.as_ref().unwrap().local_ref, "Ambrel Kingdom@1");
    assert_eq!(t.announced.as_ref().unwrap().status, Status::Deposited);
    assert!(take_in(&b.st, &cb, &b.dir, &w.deposit_hash, true).unwrap_err().code == "already-taken");
    assert!(crate::bundles::installed(&b.dir, vec![]).0.iter().any(|i| i.manifest.name == "Ambrel Kingdom"));
    let line = lines_in(&b.st, &cb, Some(&b.dir), &[Ask_ { kind: "bundle".into(), id: "Ambrel Kingdom@1".into() }]).unwrap();
    assert!(line[0].taken.as_ref().unwrap().contains("Taken from Iselin of the Ledger"), "{:?}", line[0].taken);

    // B plays it, changes it, and tries to publish the change
    run_session(&cb, "sb");
    let copy_b = apply(&b, &cb, "sb", "Ambrel Kingdom");
    let unchanged = share_in(&b.st, &cb, &b.dir, &packs(&b.dir), "bundle", &format!("copy:{copy_b}")).unwrap_err();
    assert_eq!(unchanged.code, "unchanged", "{unchanged}");
    crate::bundles::need_mod(&cb, &copy_b, "powers", true).unwrap();
    crate::bundles::save_as(&cb, &copy_b, "Ambrel Kingdom, Cinder Edition", &b.dir).unwrap();
    let before = list_in(&b.st, &node_url(&cb)).unwrap().works.len();
    let f = share_in(&b.st, &cb, &b.dir, &packs(&b.dir), "bundle", &format!("copy:{copy_b}")).unwrap();
    assert!(f.fork && f.origin == "played" && f.session_ref.as_deref() == Some("session:sb"), "{f:?}");
    assert!(f.taken_from.as_ref().unwrap().contains("Iselin"));
    assert!(f.delta.as_ref().unwrap().contains("change"));
    let hk = hooks_in(&b.st).unwrap();
    let fork_pass = hk.passes.iter().find(|p| p.hook == "before_publish_fork").unwrap();
    assert_eq!(fork_pass.capability, "fork");
    assert_eq!(fork_pass.code, if permit { "test-fork-not-seams" } else { "consent_gate_unbuilt" }, "{fork_pass:?}");
    if permit {
        assert_eq!(f.state, "shared", "{f:?}");
        assert_eq!(f.outcome.as_ref().unwrap().wire_kind, "bundle");
        // lineage shows A → B from both sides
        let seen_b = list_in(&b.st, &node_url(&cb)).unwrap();
        let mine = seen_b.works.iter().find(|w| w.mine).unwrap();
        assert_eq!(mine.came_from.len(), 1);
        assert_eq!((mine.came_from[0].by.as_str(), mine.came_from[0].on_node), ("Iselin of the Ledger", true));
        assert_eq!(mine.derivation, "fork");
        assert_eq!(mine.origin, "played");
        let seen_a = list_in(&a.st, &node_url(&ca)).unwrap();
        let orig = seen_a.works.iter().find(|w| w.mine && w.derivation == "original").unwrap();
        assert_eq!(orig.picked_up_by.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["Wick of the Foundry Yard"]);
        assert_eq!(orig.changed_by.iter().map(|c| c.who.name.as_str()).collect::<Vec<_>>(), vec!["Wick of the Foundry Yard"]);
        // B sees its copy's line
        let l = lines_in(&b.st, &cb, Some(&b.dir), &[Ask_ { kind: "bundle".into(), id: format!("copy:{copy_b}") }]).unwrap();
        assert_eq!(l[0].state, "deposited");
        assert!(l[0].taken.is_some());
        // every signature on the node verifies with Kyma's own check
        let r = recheck_in(&node_url(&cb)).unwrap();
        assert!(r.failed.is_empty() && r.verified_here == r.signed, "{r:?}");
    } else {
        // the node cannot answer, so a fork is "not allowed yet": nothing was sent, and the words are the node's
        assert_eq!(f.state, "blocked");
        assert!(f.blocked.as_ref().unwrap().contains("501 consent_gate_unbuilt"), "{:?}", f.blocked);
        assert!(f.outcome.is_none());
        assert_eq!(list_in(&b.st, &node_url(&cb)).unwrap().works.len(), before, "nothing new on the node");
        assert!(list_in(&a.st, &node_url(&ca)).unwrap().works.iter().all(|w| w.changed_by.is_empty()));
    }
    // either way the pick-up is counted for A (the note is a session-log and needs no consent)
    let seen_a = list_in(&a.st, &node_url(&ca)).unwrap();
    assert_eq!(seen_a.works.iter().find(|w| w.derivation == "original").unwrap().picked_up_by.len(), 1);
}

#[test]
fn a_shares_a_bundle_b_takes_plays_and_publishes_a_fork() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    bundle_loop(true, "c-loop");
}

#[test]
fn with_consent_unbuilt_a_take_goes_and_a_fork_stops_with_the_nodes_words() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    bundle_loop(false, "c-501");
}

/// A character and a world go the same way.
#[test]
fn a_character_and_a_world_travel_and_come_back_the_same() {
    let _packs = crate::mods::body::pack::overlay_guard(); // suite-wide overlay lock, see pack::overlay_guard
    let Some(n) = boot_fork("c-char", true) else { return };
    let a = install("char-a", "Iselin", &n.url);
    let b = install("char-b", "Wick", &n.url);
    let (ca, cb) = (a.lib.db.lock().unwrap(), b.lib.db.lock().unwrap());
    let pell = make(&ca, "Pell Ashgrove", "A cat burglar with oiled boots.");
    let want = character_doc(&ca, &pell).unwrap().2;
    let w = crate::world::new_world(&ca, "Ambrel", "Brasswane, the bell-foundry city").unwrap();
    let wv = world_gather(&ca, &w.id);
    assert!(wv.is_err(), "a world with no version cannot be gathered yet");
    for (kind, id) in [("character", pell.clone()), ("world", w.id.clone())] {
        let o = share_in(&a.st, &ca, &a.dir, &packs(&a.dir), kind, &id).unwrap();
        assert_eq!(o.state, "shared", "{kind}: {o:?}");
    }
    let seen = list_in(&b.st, &node_url(&cb)).unwrap();
    assert_eq!(seen.works.len(), 2);
    let ch = seen.works.iter().find(|w| w.kind == "character").unwrap();
    assert_eq!(ch.kyma_hash, want);
    let t = take_in(&b.st, &cb, &b.dir, &ch.deposit_hash, false).unwrap();
    let inst = t.installed.unwrap();
    assert_eq!(inst.local_hash, want, "the copy is the same version, byte for byte");
    assert!(t.announced.is_none());
    let wd = seen.works.iter().find(|w| w.kind == "world").unwrap();
    let tw = take_in(&b.st, &cb, &b.dir, &wd.deposit_hash, false).unwrap().installed.unwrap();
    assert_eq!(tw.kind, "world");
    assert!(crate::world::get(&cb, &tw.local_ref).unwrap().center.contains("Brasswane"));
    // B edits Pell (a new version) and publishes: a fork of A's, with the delta
    let edited = crate::met::set_age(&cb, &inst.local_ref, 41).unwrap().id;
    let f = share_in(&b.st, &cb, &b.dir, &packs(&b.dir), "character", &edited).unwrap();
    assert!(f.fork && f.state == "shared", "{f:?}");
    assert!(f.delta.unwrap().contains("change"), "the delta names what changed");
    let seen_a = list_in(&a.st, &node_url(&ca)).unwrap();
    let orig = seen_a.works.iter().find(|w| w.kind == "character" && w.mine).unwrap();
    assert_eq!(orig.changed_by.len(), 1);
    assert!(orig.changed_by[0].changes.contains("change"), "{:?}", orig.changed_by);
}
