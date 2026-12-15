//! Tests against a real Seams node: `node-one` (the Seams repo's `eom-node-one`
//! branch) booted from its own folder on an ephemeral loopback port, the way a
//! user would run it. Set `KYMA_SEAMS_NODE_DIR` to the folder holding
//! `server.mjs` (`scripts/seams-node.sh` fetches it from the bundle and checks
//! its sha). Without it these tests print that they did not run: they never
//! pass against a fake and call it a node.

use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use serde_json::{json, Value};

use super::ident::{self, Identity};
use super::ledger::{Asset, Ledger};
use super::node::{self, NodeOne};
use super::*;

/// A running node-one and its data folder; killed when dropped.
pub(crate) struct NodeProc {
    child: Child,
    pub url: String,
    pub data: PathBuf,
}

impl Drop for NodeProc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.data);
    }
}

pub(crate) fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// Boot node-one if `KYMA_SEAMS_NODE_DIR` names it. The write limits are lifted for tests that
/// send many emits from one loopback address (the node's published shape is 10 emits per 10 minutes).
pub(crate) fn boot(tag: &str, lift_limits: bool) -> Option<NodeProc> {
    boot_with(tag, "KYMA_SEAMS_NODE_DIR", lift_limits, &[])
}

/// Slice 8: the VM-only test copy of node-one ("test fork, not Seams", `KYMA_SEAMS_TESTFORK_DIR`). `permit` turns on its
/// test stand-in for consent; off, it answers 501 exactly as the real node does.
pub(crate) fn boot_fork(tag: &str, permit: bool) -> Option<NodeProc> {
    boot_with(tag, "KYMA_SEAMS_TESTFORK_DIR", true, if permit { &[("KYMA_TESTFORK_CONSENT", "permit")] } else { &[] })
}

fn boot_with(tag: &str, var: &str, lift_limits: bool, extra: &[(&str, &str)]) -> Option<NodeProc> {
    let dir = match std::env::var(var) {
        Ok(d) if !d.trim().is_empty() => PathBuf::from(d),
        _ => {
            eprintln!("SKIPPED ({tag}): {var} is not set, so there is no node to run against.");
            return None;
        }
    };
    let port = free_port();
    let data = std::env::temp_dir().join(format!("kyma-node-one-{tag}-{}-{port}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let mut cmd = Command::new("node");
    cmd.arg("server.mjs").current_dir(&dir).env("PORT", port.to_string()).env("DATA_DIR", &data).env("BIND_HOST", "127.0.0.1").stdout(Stdio::null()).stderr(Stdio::null());
    if lift_limits {
        cmd.env("INGEST_LIMIT", "100000").env("GLOBAL_LIMIT", "100000").env("READ_LIMIT", "0").env("READ_GLOBAL_LIMIT", "0");
    }
    for (k, v) in extra {
        cmd.env(k, v);
    }
    let child = cmd.spawn().expect("could not start node (is Node 18+ installed?)");
    let url = format!("http://127.0.0.1:{port}");
    let p = NodeProc { child, url, data };
    for _ in 0..100 {
        if http::request(&p.url, "GET", "/api/hello", None).is_ok_and(|r| r.status == 200) {
            return Some(p);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("node-one did not answer on {}", p.url);
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kyma-seams-test-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn session_candidate(id: &str, text: &str) -> Candidate {
    Candidate { kind: "session-log".into(), content: text.as_bytes().to_vec(), parents: vec![], derivation: "original".into(), origin: "played".into(), session_ref: Some(format!("session:{id}")), id: format!("kyma:session-log:{id}") }
}

#[test]
fn hello_pins_the_wire_and_names_the_gate() {
    let Some(n) = boot("hello", true) else { return };
    let node = NodeOne::new(&n.url).unwrap();
    let h = node.hello().unwrap();
    assert_eq!(h.node, "node-one");
    assert_eq!(h.wire, "seams-wire/0.3-draft");
    assert!(matches!(h.compat, Compat::Drift { .. }), "0.3 against the paper contract's 0.1 is drift, same major: {:?}", h.compat);
    assert_eq!(h.kinds, vec!["node-key".to_string(), "session-log".to_string()]);
    assert_eq!(h.max_text, 8000);
}

#[test]
fn a_different_major_refuses_seams_features() {
    // A listener that answers hello with another major. Not a node: it only proves Kyma's pin refuses.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let t = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut s, _) = l.accept().unwrap();
        let mut b = [0u8; 2048];
        let _ = s.read(&mut b);
        let body = r#"{"ok":true,"node":"future","wire":"seams-wire/1.0","gate":{"kinds":["anything"]}}"#;
        let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
    });
    let h = NodeOne::new(&url).unwrap().hello().unwrap();
    assert!(matches!(h.compat, Compat::Refused { .. }));
    t.join().unwrap();
}

#[test]
fn a_node_off_this_machine_is_refused_before_any_connection() {
    let e = NodeOne::new("http://203.0.113.9:8080").err().unwrap();
    assert_eq!(e.code, "refused-host");
    assert!(NodeOne::new("http://127.0.0.1:1").unwrap().hello().is_err(), "nothing listens there");
}

#[test]
fn mint_register_then_a_signed_session_log_is_verified_and_rechecks_here() {
    let Some(n) = boot("signed", true) else { return };
    let dir = tmp("signed");
    let id = Identity::mint(&dir, "Vesna of Ambrel", "now").unwrap();
    let node = NodeOne::new(&n.url).unwrap();
    let reg = node.register_key(&id).unwrap();
    assert_eq!(reg.status, Status::Deposited, "{reg:?}");
    assert_eq!(reg.creator_verified, Some(true), "a self-signed announce marks the key verified: {}", reg.raw);
    let o = node.emit(&id, &session_candidate("s1", "{\"session\":\"s1\",\"lines\":3}")).unwrap();
    assert_eq!(o.status, Status::Deposited, "{o:?}");
    assert_eq!(o.creator_verified, Some(true), "{}", o.raw);
    assert!(o.receipt.as_deref().is_some_and(|r| r.starts_with("rcpt:")));
    // the export carries the raw signature, the signed bytes and the public key; Kyma checks them itself
    let x = node.export().unwrap();
    let held = x.entries.iter().find(|h| h.creator_ref == id.node_key && h.kind == "session-log" && h.payload_hash == o.payload_hash).expect("the deposit is in the export");
    assert!(held.creator_verified);
    assert_eq!(node::recheck(held), Ok(true));
    // a changed byte in the signed material no longer verifies
    let mut bad = held.clone();
    let mut sb = bad.signed_b64.clone().unwrap().into_bytes();
    sb[10] = if sb[10] == b'A' { b'B' } else { b'A' };
    bad.signed_b64 = Some(String::from_utf8(sb).unwrap());
    assert_ne!(node::recheck(&bad), Ok(true));
    assert!(x.nodes.iter().any(|(k, who, v)| k == &id.node_key && who == "Vesna of Ambrel" && *v));
}

#[test]
fn a_signed_emit_from_a_key_that_never_registered_is_not_verified() {
    let Some(n) = boot("unregistered", true) else { return };
    let id = Identity::mint(&tmp("unreg"), "Quiet", "now").unwrap();
    let o = NodeOne::new(&n.url).unwrap().emit(&id, &session_candidate("q1", "{\"q\":1}")).unwrap();
    assert_eq!(o.status, Status::Deposited);
    assert_eq!(o.creator_verified, Some(false), "REQ-SIGN-4: announce first, then emit; otherwise a claim: {}", o.raw);
}

#[test]
fn replaying_an_emit_acks_the_same_receipt_as_a_duplicate() {
    let Some(n) = boot("replay", true) else { return };
    let id = Identity::mint(&tmp("replay"), "Echo", "now").unwrap();
    let node = NodeOne::new(&n.url).unwrap();
    node.register_key(&id).unwrap();
    let c = session_candidate("r1", "{\"r\":1}");
    let a = node.emit(&id, &c).unwrap();
    let b = node.emit(&id, &c).unwrap();
    assert!(!a.duplicate);
    assert!(b.duplicate, "{}", b.raw);
    assert_eq!(a.receipt, b.receipt);
    assert_eq!(a.deposit_hash, b.deposit_hash);
    let count = node.export().unwrap().entries.iter().filter(|h| h.payload_hash == a.payload_hash).count();
    assert_eq!(count, 1, "a replay grows nothing");
}

#[test]
fn a_tampered_signature_is_refused_and_nothing_is_deposited() {
    let Some(n) = boot("tamper", true) else { return };
    let id = Identity::mint(&tmp("tamper"), "Mallory's mark", "now").unwrap();
    let node = NodeOne::new(&n.url).unwrap();
    node.register_key(&id).unwrap();
    let before = node.export().unwrap().entries.len();
    // sign, then change the content: the signature no longer covers what is sent
    let mut body = node::body_for(&id, &session_candidate("t1", "{\"t\":1}"));
    id.sign(&mut body).unwrap();
    body["content_b64"] = json!(base64::Engine::encode(&base64::engine::general_purpose::STANDARD, b"{\"t\":2}"));
    let r = node.post_ingest(&body).unwrap();
    let v: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!((r.status, v["error"].as_str()), (400, Some("bad_signature")), "{}", r.body);
    // a flipped signature byte is refused the same way
    let mut body2 = node::body_for(&id, &session_candidate("t2", "{\"t\":3}"));
    id.sign(&mut body2).unwrap();
    let sig = body2["sig"].as_str().unwrap().to_string();
    body2["sig"] = json!(format!("{}{}", if sig.starts_with('A') { "B" } else { "A" }, &sig[1..]));
    let r2 = node.post_ingest(&body2).unwrap();
    assert!(r2.body.contains("bad_signature"), "{}", r2.body);
    // and unsigned is refused too
    let mut body3 = node::body_for(&id, &session_candidate("t3", "{\"t\":4}"));
    body3.as_object_mut().unwrap().remove("sig");
    let r3 = node.post_ingest(&body3).unwrap();
    assert!(r3.body.contains("signature_required"), "{}", r3.body);
    assert_eq!(node.export().unwrap().entries.len(), before, "nothing was deposited");
}

#[test]
fn every_kind_but_the_gates_two_is_refused_with_the_nodes_own_words() {
    let Some(n) = boot("kinds", true) else { return };
    let dir = tmp("kinds");
    let id = Identity::mint(&dir, "Smith", "now").unwrap();
    let node = NodeOne::new(&n.url).unwrap();
    node.register_key(&id).unwrap();
    let lg = Ledger::memory();
    for kind in ["character", "world", "bundle", "pack"] {
        let c = Candidate { kind: kind.into(), content: format!("{{\"kind\":\"{kind}\"}}").into_bytes(), parents: vec!["sha256:00ff".into()], derivation: "fork".into(), origin: "authored".into(), session_ref: None, id: format!("kyma:{kind}:x") };
        let o = node.emit(&id, &c).unwrap();
        assert_eq!(o.status, Status::Refused, "{kind}: {o:?}");
        assert_eq!(o.code, "unknown_kind", "{kind}: the kind gate answers first: {}", o.raw);
        assert_eq!(o.wire_kind, kind, "nothing is relabelled");
        let a = Asset { kind: kind.into(), id: "x".into(), label: "x".into(), hash: "sha256:aa".into(), parents: c.parents.clone() };
        lg.record(&a, &o, &n.url, "t").unwrap();
        let line = lg.line(true, kind, "x", "sha256:aa").unwrap();
        assert_eq!(line.state, "refused");
        assert!(line.text.starts_with("Refused: unknown_kind — kind gate closed"), "{}", line.text);
    }
}

#[test]
fn the_later_gates_answer_a_session_log_that_claims_a_parent() {
    let Some(n) = boot("parents", true) else { return };
    let id = Identity::mint(&tmp("parents"), "Heir", "now").unwrap();
    let node = NodeOne::new(&n.url).unwrap();
    node.register_key(&id).unwrap();
    let mut fork = session_candidate("f1", "{\"f\":1}");
    fork.parents = vec!["sha256:00ff".into()];
    fork.derivation = "fork".into();
    let o = node.emit(&id, &fork).unwrap();
    assert_eq!((o.status, o.code.as_str()), (Status::Refused, "consent_gate_unbuilt"), "{}", o.raw);
    let mut orig = session_candidate("f2", "{\"f\":2}");
    orig.parents = vec!["sha256:00ff".into()];
    let o2 = node.emit(&id, &orig).unwrap();
    assert_eq!((o2.status, o2.code.as_str()), (Status::Refused, "parents_on_original"), "{}", o2.raw);
}

#[test]
fn asking_before_use_gets_501_which_is_undeclared_and_view_stays_allowed() {
    let Some(n) = boot("consent", true) else { return };
    let node = NodeOne::new(&n.url).unwrap();
    let u = node.check_use("sha256:something", "view").unwrap();
    assert_eq!((u.http, u.verdict, u.code.as_str()), (501, Verdict::Undeclared, "consent_gate_unbuilt"));
    assert!(u.allowed, "local play of a published work is free");
    let f = node.check_use("sha256:something", "fork").unwrap();
    assert_eq!(f.verdict, Verdict::Undeclared);
    assert!(!f.allowed, "undeclared is treated as not permitted for anything but view");
}

#[test]
fn the_imported_backup_signs_as_the_same_identity() {
    let Some(n) = boot("backup", true) else { return };
    let (a, b) = (tmp("bk-a"), tmp("bk-b"));
    let id = Identity::mint(&a, "Keeper", "now").unwrap();
    let file = a.join("backup.json");
    id.backup_to(&file).unwrap();
    let again = Identity::import_from(&b, &file, false).unwrap();
    let node = NodeOne::new(&n.url).unwrap();
    node.register_key(&again).unwrap();
    let o = node.emit(&again, &session_candidate("b1", "{\"b\":1}")).unwrap();
    assert_eq!(o.creator_verified, Some(true));
    assert_eq!(ident::fingerprint(&again.node_key), ident::fingerprint(&id.node_key));
}
