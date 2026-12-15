//! Slice 7 checks at the host layer: a real library in memory, a real node-one
//! process (`KYMA_SEAMS_NODE_DIR`), and the same functions the screens call.

use std::sync::Mutex;

use rusqlite::Connection;

use super::seams::*;
use crate::create::{self, CharacterFields};
use crate::engine::fields::Detail;
use crate::library::LibraryState;
use crate::plugins::seams::tests::boot;
use crate::plugins::seams::{Status, Verdict};

fn lib() -> LibraryState {
    let c = Connection::open_in_memory().unwrap();
    crate::schemas::migrate(&c).unwrap();
    LibraryState { db: Mutex::new(c) }
}

fn state(tag: &str) -> SeamsState {
    let dir = std::env::temp_dir().join(format!("kyma-seams-host-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    SeamsState { dir }
}

fn point_at(conn: &Connection, url: &str) {
    let defs = crate::content::defs();
    let d = crate::registry::find(&defs, "seams.node_url").unwrap();
    crate::registry::set(conn, d, crate::registry::Scope::App, "", Some(url), "test").unwrap();
}

fn det(id: &str, label: &str, v: &str) -> Detail {
    Detail { id: id.into(), label: label.into(), value: v.into(), ..Default::default() }
}

fn make(conn: &Connection, name: &str) -> String {
    let d = create::new_draft(conn, "a courier").unwrap();
    let mut f: CharacterFields = d.fields.clone();
    f.name = name.into();
    f.description = "A road-worn courier who laughs easily.".into();
    f.details = vec![det("age", "Age", "34"), det("gender", "Gender", "female")];
    create::update_draft(conn, &d.id, &f, &d.provenance).unwrap();
    create::save_draft(conn, &d.id).unwrap().id
}

fn session(conn: &Connection, sid: &str, cast: &[String], lines: usize) {
    crate::chat::create_session_as(conn, sid, cast, None, "Vesna").unwrap();
    for i in 0..lines {
        crate::chat::append(conn, sid, if i % 2 == 0 { "pc" } else { "npc" }, if i % 2 == 0 { None } else { cast.first().map(|s| s.as_str()) }, &format!("Line {i} of the road to Ambrel.")).unwrap();
    }
}

#[test]
fn the_account_to_a_deposited_session_with_its_provenance_line() {
    let Some(n) = boot("host-session", true) else { return };
    let (l, st) = (lib(), state("session"));
    let conn = l.db.lock().unwrap();
    point_at(&conn, &n.url);
    let ada = make(&conn, "Ada");
    session(&conn, "s-wrap", std::slice::from_ref(&ada), 4);
    let ask = [Ask_ { kind: "session".into(), id: "s-wrap".into() }];
    // before an account: not checked
    assert_eq!(lines_in(&st, &conn, None, &ask).unwrap()[0].state, "notchecked");
    // no key, no emit
    assert_eq!(emit_session_in(&st, &conn, "s-wrap").unwrap_err().code, "no-identity");
    let p = mint_in(&st, "Vesna of Ambrel").unwrap();
    assert_eq!(p.fingerprint.len(), 8);
    // set up, never sent: local only
    assert_eq!(lines_in(&st, &conn, None, &ask).unwrap()[0].state, "local");
    let reg = register_in(&st, &node_url(&conn)).unwrap();
    assert_eq!(reg.status, Status::Deposited);
    let s = status_in(&st, &conn).unwrap();
    assert_eq!(s.registered.as_ref().map(|r| r.status.as_str()), Some("deposited"));
    assert!(matches!(s.hello.as_ref().unwrap().compat, crate::plugins::seams::Compat::Drift { .. }));
    let o = emit_session_in(&st, &conn, "s-wrap").unwrap();
    assert_eq!(o.status, Status::Deposited, "{o:?}");
    assert_eq!(o.creator_verified, Some(true));
    let line = &lines_in(&st, &conn, None, &ask).unwrap()[0];
    assert_eq!(line.state, "deposited");
    assert!(line.text.starts_with("Deposited (verified, rcpt:"), "{}", line.text);
    // the same session again, unchanged: a duplicate with the same receipt
    let again = emit_session_in(&st, &conn, "s-wrap").unwrap();
    assert!(again.duplicate && again.receipt == o.receipt);
    // one more line changes the digest: this version has not been sent
    crate::chat::append(&conn, "s-wrap", "pc", None, "One more line.").unwrap();
    assert_eq!(lines_in(&st, &conn, None, &ask).unwrap()[0].state, "local");
    // the node's export holds it and Kyma rechecks the signature itself
    let r = recheck_in(&node_url(&conn)).unwrap();
    assert!(r.signed >= 1 && r.failed.is_empty() && r.verified_here == r.signed, "{r:?}");
    // the log keeps what was sent, signed, and what came back, raw
    let log = log_in(&st).unwrap();
    let (sent, raw) = raw_in(&st, log.emits[0].id).unwrap();
    assert!(sent.contains("\"sig\"") && !sent.contains("priv"), "the private key never appears in what is sent");
    assert!(raw.contains("deposited"));
}

#[test]
fn a_character_goes_out_with_its_true_kind_and_the_refusal_is_the_nodes_own() {
    let Some(n) = boot("host-character", true) else { return };
    let (l, st) = (lib(), state("character"));
    let conn = l.db.lock().unwrap();
    point_at(&conn, &n.url);
    mint_in(&st, "Rogue").unwrap();
    register_in(&st, &node_url(&conn)).unwrap();
    let v1 = make(&conn, "Ash");
    let o = emit_asset_in(&st, &conn, None, "character", &v1).unwrap();
    assert_eq!((o.status, o.code.as_str(), o.wire_kind.as_str()), (Status::Refused, "unknown_kind", "character"));
    let ask = [Ask_ { kind: "character".into(), id: v1.clone() }];
    let line = &lines_in(&st, &conn, None, &ask).unwrap()[0];
    assert_eq!(line.state, "refused");
    assert!(line.text.starts_with("Refused: unknown_kind — kind gate closed: accept {node-key, session-log}"), "{}", line.text);
    // what was sent says what the character is, its parents, and nothing else about it
    let log = log_in(&st).unwrap();
    let (sent, _) = raw_in(&st, log.emits[0].id).unwrap();
    assert!(sent.contains("\"kind\":\"character\""), "{sent}");
}

#[test]
fn the_lineage_view_sets_a_two_version_character_beside_what_the_node_holds() {
    let Some(n) = boot("host-lineage", true) else { return };
    let (l, st) = (lib(), state("lineage"));
    let conn = l.db.lock().unwrap();
    point_at(&conn, &n.url);
    mint_in(&st, "Rogue").unwrap();
    register_in(&st, &node_url(&conn)).unwrap();
    let v1 = make(&conn, "Ash");
    let edit = crate::met::set_age(&conn, &v1, 41).unwrap();
    let v2 = edit.id;
    assert_ne!(v1, v2);
    emit_asset_in(&st, &conn, None, "character", &v2).unwrap();
    let v = lineage_in(&st, &conn, None, "character", &v2).unwrap();
    assert_eq!(v.steps.len(), 2, "two versions");
    assert!(v.steps[0].kyma.current && v.steps[0].kyma.parent_hash.as_deref() == Some(v.steps[1].kyma.hash.as_str()));
    assert_eq!(v.steps[0].seams.state, "refused");
    assert_eq!(v.steps[1].seams.state, "local");
    assert!(v.node.reachable && v.node.wire == "seams-wire/0.3-draft");
    let said: Vec<&str> = v.notes.iter().filter(|n| n.level == "differ").map(|n| n.text.as_str()).collect();
    assert!(said.iter().any(|t| t.contains("Kyma holds 2 linked versions") && t.contains("the node holds none")), "{said:?}");
    assert!(said.iter().any(|t| t.contains("as the parent of") && t.contains("the node holds no deposit")), "{said:?}");
}

#[test]
fn a_deposited_session_shows_what_the_node_holds_and_where_the_hashes_differ() {
    let Some(n) = boot("host-held", true) else { return };
    let (l, st) = (lib(), state("held"));
    let conn = l.db.lock().unwrap();
    point_at(&conn, &n.url);
    let ada = make(&conn, "Ada");
    session(&conn, "s-held", &[ada], 3);
    mint_in(&st, "Held").unwrap();
    register_in(&st, &node_url(&conn)).unwrap();
    emit_session_in(&st, &conn, "s-held").unwrap();
    let v = lineage_in(&st, &conn, None, "session", "s-held").unwrap();
    let side = &v.steps[0].seams;
    assert_eq!(side.state, "deposited");
    let held = side.held.as_ref().expect("the node's entry");
    assert!(held.creator_verified && held.parents.is_empty());
    assert_eq!(side.rechecked, Some(true));
    assert!(v.notes.iter().any(|n| n.level == "info" && n.text.contains("different things")), "{:?}", v.notes);
    assert!(!v.notes.iter().any(|n| n.level == "differ"), "a session has no Kyma parent, so there is nothing to disagree about: {:?}", v.notes);
}

#[test]
fn a_bundle_and_a_world_are_tried_with_their_own_kind_and_refused_the_same_way() {
    let Some(n) = boot("host-bw", true) else { return };
    let (l, st) = (lib(), state("bw"));
    let conn = l.db.lock().unwrap();
    point_at(&conn, &n.url);
    mint_in(&st, "Maker").unwrap();
    register_in(&st, &node_url(&conn)).unwrap();
    let dir = std::env::temp_dir().join(format!("kyma-seams-host-packs-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let b = &crate::content::builtin_bundles()[0];
    let key = format!("{}@{}", b.name, b.version);
    let ob = emit_asset_in(&st, &conn, Some(&dir), "bundle", &key).unwrap();
    assert_eq!((ob.code.as_str(), ob.wire_kind.as_str()), ("unknown_kind", "bundle"));
    let w = crate::world::new_world(&conn, "Saltmarsh", "The sun drowned.").unwrap();
    let w = crate::world::save(&conn, w).unwrap();
    let ow = emit_asset_in(&st, &conn, None, "world", &w.id).unwrap();
    assert_eq!((ow.code.as_str(), ow.wire_kind.as_str()), ("unknown_kind", "world"));
    assert_eq!(lines_in(&st, &conn, Some(&dir), &[Ask_ { kind: "bundle".into(), id: key }]).unwrap()[0].state, "refused");
}

#[test]
fn asking_before_use_is_undeclared_today_and_play_is_still_allowed() {
    let Some(n) = boot("host-use", true) else { return };
    let (l, st) = (lib(), state("use"));
    let conn = l.db.lock().unwrap();
    point_at(&conn, &n.url);
    let u = check_use_in(&st, &node_url(&conn), "sha256:abc", "Somebody's farmer", "view").unwrap();
    assert_eq!((u.verdict, u.http, u.allowed), (Verdict::Undeclared, 501, true));
    let f = check_use_in(&st, &node_url(&conn), "sha256:abc", "Somebody's farmer", "fork").unwrap();
    assert!(!f.allowed);
    let log = log_in(&st).unwrap();
    assert_eq!(log.uses.len(), 2);
    assert_eq!(log.uses[0].code, "consent_gate_unbuilt");
}

#[test]
fn a_node_that_is_down_leaves_not_checked_and_a_note_in_the_log() {
    let (l, st) = (lib(), state("down"));
    let conn = l.db.lock().unwrap();
    point_at(&conn, "http://127.0.0.1:9");
    let ada = make(&conn, "Ada");
    session(&conn, "s-down", &[ada], 2);
    mint_in(&st, "Offline").unwrap();
    let e = emit_session_in(&st, &conn, "s-down").unwrap_err();
    assert_eq!(e.code, "unreachable");
    let line = &lines_in(&st, &conn, None, &[Ask_ { kind: "session".into(), id: "s-down".into() }]).unwrap()[0];
    assert_eq!(line.state, "notchecked");
    assert!(line.text.starts_with("Not checked:"), "{}", line.text);
    // a node off this machine is refused outright
    point_at(&conn, "http://203.0.113.9:8080");
    assert_eq!(emit_session_in(&st, &conn, "s-down").unwrap_err().code, "refused-host");
}


#[test]
fn the_lineage_fork_view_shows_both_branch_heads_deduped_with_real_parentage() {
    let l = lib();
    let conn = l.db.lock().unwrap();
    let root = make(&conn, "Lenore");
    // Edit the root -> head (root superseded).
    let d = create::draft_from_character(&conn, &root).unwrap();
    let mut f = d.fields.clone();
    f.details = vec![det("age", "Age", "34")];
    create::update_draft(&conn, &d.id, &f, &d.provenance).unwrap();
    let head = create::save_draft(&conn, &d.id).unwrap().id;
    // Fork from the root -> sibling (active, child of root).
    let d2 = create::draft_from_character(&conn, &root).unwrap();
    let mut f2 = d2.fields.clone();
    f2.details = vec![det("age", "Age", "35")];
    create::update_draft(&conn, &d2.id, &f2, &d2.provenance).unwrap();
    let fork = create::save_draft(&conn, &d2.id).unwrap().id;
    // The fork view of the root contains both branch heads.
    let (_, chain) = chain_of(&conn, None, "character", &root).unwrap();
    let ids: Vec<String> = chain.iter().map(|s| s.id.clone()).collect();
    // Deduped by id.
    let mut dedup = ids.clone();
    dedup.sort();
    let n = dedup.len();
    dedup.dedup();
    assert_eq!(n, dedup.len(), "steps are deduped by id");
    // Both branch heads present.
    assert!(ids.contains(&head) && ids.contains(&fork), "both branch heads are in the view: {ids:?}");
    // Both marked in use (active).
    let head_step = chain.iter().find(|s| s.id == head).unwrap();
    let fork_step = chain.iter().find(|s| s.id == fork).unwrap();
    assert!(head_step.current && fork_step.current, "both active heads are marked in use");
    // parent_hash from each row's REAL parent_id (both branch off the root).
    let root_doc = character_doc(&conn, &root).unwrap();
    assert_eq!(head_step.parent_hash.as_deref(), Some(root_doc.2.as_str()), "head's parent_hash is the root's hash");
    assert_eq!(fork_step.parent_hash.as_deref(), Some(root_doc.2.as_str()), "fork's parent_hash is the root's hash");
    // The root itself is in the view with no parent, and is not in use.
    let root_step = chain.iter().find(|s| s.id == root).unwrap();
    assert!(root_step.parent_hash.is_none(), "the root has no parent_hash");
    assert!(!root_step.current, "the superseded root is not in use");
}
