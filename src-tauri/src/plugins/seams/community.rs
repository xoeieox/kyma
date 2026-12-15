//! The Community view (Final VM Run slice 8): what other people shared, read from the node's
//! own export, with who made it, whether the node checked their signature, where it came from,
//! and what became of it since. Pure: it takes the export and the keys Kyma knows and returns
//! plain data. Nothing is downloaded or installed here; a Take is a click, in the host.
//!
//! "Picked up by N, changed by M" is read from the node's deposits, not kept anywhere in Kyma:
//! a *take note* (a signed `session-log` naming the work's Kyma hash) is a pick-up, and a
//! deposit that lists the work's hash among its `parents` is a change. Both are counted by
//! distinct creator, and never count the work's own creator.

use serde::Serialize;

use super::share::{self, Work};
use super::{Export, Held};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Person {
    pub name: String,
    pub fingerprint: String,
    pub verified: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ChangedBy {
    pub who: Person,
    pub deposit_hash: String,
    pub label: String,
    pub changes: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LineStep {
    pub label: String,
    pub by: String,
    /// The node holds this version (so it can be opened); false when only its hash is known.
    pub on_node: bool,
    pub kyma_hash: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Listing {
    pub deposit_hash: String,
    pub content_hash: String,
    pub v: u64,
    pub kind: String,
    pub name: String,
    pub label: String,
    pub kyma_hash: String,
    pub parents: Vec<String>,
    pub derivation: String,
    pub origin: String,
    pub session_ref: Option<String>,
    pub by: Person,
    pub creator_ref: String,
    pub mine: bool,
    pub ts: String,
    pub bytes: usize,
    /// What the maker says changed from the version they took (a fork's delta).
    pub changes: Option<String>,
    pub picked_up_by: Vec<Person>,
    pub changed_by: Vec<ChangedBy>,
    /// This install already holds a copy it took from here (set by the host).
    pub taken_here: bool,
    /// Oldest first, ending at the work before this one.
    pub came_from: Vec<LineStep>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Community {
    /// How the node is named everywhere: "node-one (test fork, not Seams)" for the VM copy.
    pub node: String,
    pub test_fork: bool,
    pub wire: String,
    pub works: Vec<Listing>,
    /// Deposits of a work kind that are not a Kyma work Kyma can read (with why), so nothing is hidden.
    pub unreadable: Vec<String>,
    /// How many deposits on the node are something else (session logs, key announcements).
    pub other: usize,
}

fn person(x: &Export, creator_ref: &str, fingerprint: &Option<String>, verified: bool) -> Person {
    let name = x.nodes.iter().find(|(k, _, _)| k == creator_ref).map(|(_, who, _)| who.clone()).filter(|w| !w.is_empty()).unwrap_or_else(|| creator_ref.trim_start_matches("key:ed25519:").chars().take(8).collect());
    Person { name, fingerprint: fingerprint.clone().unwrap_or_default(), verified }
}

fn read(h: &Held) -> Option<Result<Work, String>> {
    if share::KINDS.contains(&h.kind.as_str()) {
        return Some(share::unpack(&h.text));
    }
    // a node that files everything as session-log still shows a work if the text is one
    match share::unpack(&h.text) {
        Ok(w) => Some(Ok(w)),
        Err(_) => None,
    }
}

pub fn build(x: &Export, my_key: Option<&str>, node: &str, test_fork: bool) -> Community {
    let mut works: Vec<Listing> = Vec::new();
    let (mut unreadable, mut other) = (Vec::new(), 0usize);
    let mut notes: Vec<(String, Person, String)> = Vec::new(); // (work hash, who, creator_ref)
    for h in &x.entries {
        if let Some((work, _how)) = share::read_take_note(&h.text) {
            notes.push((work, person(x, &h.creator_ref, &h.fingerprint, h.creator_verified), h.creator_ref.clone()));
            continue;
        }
        match read(h) {
            Some(Ok(w)) => {
                let by = person(x, &h.creator_ref, &h.fingerprint, h.creator_verified);
                works.push(Listing {
                    deposit_hash: h.deposit_hash.clone(),
                    content_hash: h.content_hash.clone(),
                    v: h.v,
                    kind: w.kind.clone(),
                    name: w.name.clone(),
                    label: w.label.clone(),
                    kyma_hash: w.kyma_hash.clone(),
                    parents: if h.parents.is_empty() { w.parents.clone() } else { h.parents.clone() },
                    derivation: h.derivation.clone(),
                    origin: h.origin.clone().filter(|o| !o.is_empty()).unwrap_or_else(|| w.origin.clone()),
                    session_ref: h.session_ref.clone().or(w.session_ref.clone()),
                    by,
                    creator_ref: h.creator_ref.clone(),
                    mine: my_key == Some(h.creator_ref.as_str()),
                    ts: h.ts.clone(),
                    bytes: h.text.len(),
                    changes: w.delta.as_ref().map(|d| d.words()),
                    picked_up_by: vec![],
                    changed_by: vec![],
                    taken_here: false,
                    came_from: vec![],
                });
            }
            Some(Err(why)) => unreadable.push(format!("deposit {} (v{}, {}): {why}", h.deposit_hash.chars().take(12).collect::<String>(), h.v, h.kind)),
            None => other += 1,
        }
    }
    let snapshot = works.clone();
    for l in &mut works {
        // picked up: distinct people other than the maker
        for (work, who, cref) in &notes {
            if work == &l.kyma_hash && cref != &l.creator_ref && !l.picked_up_by.iter().any(|p| p.fingerprint == who.fingerprint && p.name == who.name) {
                l.picked_up_by.push(who.clone());
            }
        }
        // changed: someone else's deposit that lists this work among its parents
        for o in &snapshot {
            if o.creator_ref != l.creator_ref && o.parents.iter().any(|p| p == &l.kyma_hash) && !l.changed_by.iter().any(|c| c.who.fingerprint == o.by.fingerprint && c.who.name == o.by.name) {
                l.changed_by.push(ChangedBy { who: o.by.clone(), deposit_hash: o.deposit_hash.clone(), label: o.label.clone(), changes: o.changes.clone().unwrap_or_default() });
            }
        }
        // where it came from, as far as the node knows
        let mut chain: Vec<LineStep> = Vec::new();
        let mut at = l.parents.first().cloned();
        let mut guard = 0;
        while let Some(h) = at.take() {
            guard += 1;
            if guard > 16 {
                break;
            }
            match snapshot.iter().filter(|o| o.kyma_hash == h).max_by_key(|o| o.v) {
                Some(p) => {
                    chain.push(LineStep { label: p.label.clone(), by: p.by.name.clone(), on_node: true, kyma_hash: h });
                    at = p.parents.first().cloned();
                }
                None => chain.push(LineStep { label: format!("a version the node does not hold ({})", h.trim_start_matches("sha256:").chars().take(10).collect::<String>()), by: String::new(), on_node: false, kyma_hash: h }),
            }
        }
        chain.reverse();
        l.came_from = chain;
    }
    works.sort_by_key(|w| std::cmp::Reverse(w.v));
    Community { node: node.to_string(), test_fork, wire: x.wire.clone(), works, unreadable, other }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::seams::share::Work;
    use serde_json::json;

    fn held(v: u64, who: &str, fp: &str, kind: &str, text: String, parents: &[&str], verified: bool) -> Held {
        Held { v, kind: kind.into(), deposit_hash: format!("dep{v}"), content_hash: format!("con{v}"), creator_ref: who.into(), creator_verified: verified, fingerprint: Some(fp.into()), parents: parents.iter().map(|s| s.to_string()).collect(), derivation: if parents.is_empty() { "original".into() } else { "fork".into() }, ts: "t".into(), payload_hash: None, origin: None, session_ref: None, sig_b64: None, signed_b64: None, pub_b64: None, text }
    }
    fn work(kind: &str, name: &str, hash: &str, parents: &[&str]) -> String {
        String::from_utf8(share::pack(&Work { kind: kind.into(), name: name.into(), label: format!("{name} 1"), kyma_hash: hash.into(), parents: parents.iter().map(|s| s.to_string()).collect(), origin: "authored".into(), session_ref: None, delta: None, body: json!({}) })).unwrap()
    }

    #[test]
    fn a_to_b_shows_on_both_sides_with_pickups_and_changes_counted_by_person() {
        let x = Export {
            format: "f".into(),
            wire: "seams-wire/0.3-draft".into(),
            integrity_ok: true,
            test_fork: None,
            nodes: vec![("key:a".into(), "Iselin".into(), true), ("key:b".into(), "Wick".into(), true), ("key:c".into(), "Oswin".into(), true)],
            bytes: 0,
            entries: vec![
                held(1, "key:a", "AAAAAAAA", "bundle", work("bundle", "Kingdom", "sha256:k1", &[]), &[], true),
                held(2, "key:b", "BBBBBBBB", "session-log", String::from_utf8(share::take_note("sha256:k1", "bundle", "Kingdom", "copy")).unwrap(), &[], true),
                held(3, "key:b", "BBBBBBBB", "bundle", work("bundle", "Kingdom (cinder)", "sha256:k2", &["sha256:k1"]), &["sha256:k1"], true),
                held(4, "key:c", "CCCCCCCC", "session-log", String::from_utf8(share::take_note("sha256:k1", "bundle", "Kingdom", "view")).unwrap(), &[], false),
                held(5, "key:a", "AAAAAAAA", "session-log", String::from_utf8(share::take_note("sha256:k1", "bundle", "Kingdom", "view")).unwrap(), &[], true),
                held(6, "key:a", "AAAAAAAA", "session-log", "a plain wrap".into(), &[], true),
                held(7, "key:a", "AAAAAAAA", "character", "{\"of\":\"kyma-share\",\"v\":1,\"kind\":\"session-log\"}".into(), &[], true),
            ],
        };
        let c = build(&x, Some("key:a"), "node-one (test fork, not Seams)", true);
        assert_eq!(c.works.len(), 2);
        assert_eq!((c.other, c.unreadable.len()), (1, 1), "a plain log is other; a bad work deposit is named, not hidden");
        let a = c.works.iter().find(|w| w.kyma_hash == "sha256:k1").unwrap();
        assert!(a.mine);
        assert_eq!(a.picked_up_by.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["Wick", "Oswin"], "the maker's own note does not count");
        assert_eq!(a.changed_by.len(), 1);
        assert_eq!(a.changed_by[0].who.name, "Wick");
        let b = c.works.iter().find(|w| w.kyma_hash == "sha256:k2").unwrap();
        assert!(!b.mine);
        assert_eq!(b.came_from.len(), 1);
        assert_eq!((b.came_from[0].by.as_str(), b.came_from[0].on_node), ("Iselin", true));
        assert!(!c.works.iter().any(|w| w.kind == "session-log"));
    }

    #[test]
    fn a_parent_the_node_does_not_hold_is_named_as_such() {
        let x = Export { format: "f".into(), wire: "w".into(), integrity_ok: true, test_fork: None, nodes: vec![], bytes: 0, entries: vec![held(1, "key:b", "BBBBBBBB", "bundle", work("bundle", "K2", "sha256:k2", &["sha256:gone1234567890"]), &["sha256:gone1234567890"], false)] };
        let c = build(&x, None, "node-one", false);
        assert_eq!(c.works[0].came_from[0].on_node, false);
        assert!(c.works[0].came_from[0].label.contains("does not hold"));
        assert_eq!(c.works[0].by.name, "key:b".trim_start_matches("key:ed25519:").chars().take(8).collect::<String>());
    }
}
