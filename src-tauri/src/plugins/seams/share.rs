//! What Kyma puts on the node when it shares a work, and reads back when it takes one
//! (Final VM Run slice 8).
//!
//! A shared work is one JSON document, `kyma-share/1`. It names the work (`kind`, `name`,
//! `kyma_hash` = Kyma's own hash of this version, `parents` = Kyma hashes it came from), says
//! where the version came from (`origin`: `authored`, `assisted` or `played`, with the session)
//! and carries the body: a character's version document, a world's body, or a bundle's
//! manifest and the text files of its export folder. When the work is someone else's,
//! changed, it also carries `delta`: what is different from the base it was taken at.
//!
//! The document goes to the node as the deposit's content (base64, signed like any emit). The
//! node never reads it; Kyma does, on the way back. Nothing here asks the node anything or
//! invents a rule about who may do what: that is the node's (and, today, nobody's) to say.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::canon;

pub const OF: &str = "kyma-share";
pub const VERSION: u64 = 1;
/// A signed note that someone picked a work up (a `session-log`, so any node takes it).
pub const TAKE_OF: &str = "kyma-take";

/// The kinds Kyma shares, as the node is asked to keep them.
pub const KINDS: [&str; 3] = ["character", "world", "bundle"];

/// A bundle folder's files: text kept, a binary file named and left out.
const FILE_MAX: usize = 300 * 1024;
const FILES_MAX: usize = 1_500_000;
const CHANGES_MAX: usize = 120;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Change {
    pub path: String,
    pub before: Value,
    pub after: Value,
}

/// What is different between a taken work and the version being shared.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Delta {
    /// The base Kyma hash the changes are against.
    pub against: String,
    pub changes: Vec<Change>,
    /// More changes than are listed.
    #[serde(default)]
    pub more: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Work {
    pub kind: String,
    pub name: String,
    pub label: String,
    pub kyma_hash: String,
    pub parents: Vec<String>,
    pub origin: String,
    pub session_ref: Option<String>,
    pub delta: Option<Delta>,
    pub body: Value,
}

/// The bytes the node keeps for a work.
pub fn pack(w: &Work) -> Vec<u8> {
    let mut d = json!({
        "of": OF, "v": VERSION, "kind": w.kind, "name": w.name, "label": w.label,
        "kyma_hash": w.kyma_hash, "parents": w.parents, "origin": w.origin, "body": w.body,
    });
    if let Some(s) = &w.session_ref {
        d["session_ref"] = json!(s);
    }
    if let Some(x) = &w.delta {
        d["delta"] = serde_json::to_value(x).unwrap_or(Value::Null);
    }
    canon::canon(&d).into_bytes()
}

/// Read a deposit's text back. `Err` says why it is not a Kyma work (a session-log, a wrap record, anything else).
pub fn unpack(text: &str) -> Result<Work, String> {
    let v: Value = serde_json::from_str(text).map_err(|_| "not JSON".to_string())?;
    if v.get("of").and_then(Value::as_str) != Some(OF) {
        return Err(format!("not a {OF} document"));
    }
    if v.get("v").and_then(Value::as_u64) != Some(VERSION) {
        return Err(format!("{OF} version {:?} is not one Kyma reads", v.get("v")));
    }
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let kind = s("kind");
    if !KINDS.contains(&kind.as_str()) {
        return Err(format!("{kind:?} is not a kind Kyma shares"));
    }
    let parents = v.get("parents").and_then(Value::as_array).map(|a| a.iter().filter_map(|p| p.as_str().map(String::from)).collect()).unwrap_or_default();
    Ok(Work {
        kind,
        name: s("name"),
        label: s("label"),
        kyma_hash: s("kyma_hash"),
        parents,
        origin: s("origin"),
        session_ref: v.get("session_ref").and_then(Value::as_str).map(String::from),
        delta: v.get("delta").and_then(|d| serde_json::from_value(d.clone()).ok()),
        body: v.get("body").cloned().unwrap_or(Value::Null),
    })
}

/// A take note: who picked up which work, in what way. Goes out as a `session-log`.
pub fn take_note(work_hash: &str, kind: &str, name: &str, how: &str) -> Vec<u8> {
    canon::canon(&json!({"of": TAKE_OF, "v": 1, "work": work_hash, "kind": kind, "name": name, "how": how})).into_bytes()
}

/// `Some((work hash, how))` when a deposit's text is a take note.
pub fn read_take_note(text: &str) -> Option<(String, String)> {
    let v: Value = serde_json::from_str(text).ok()?;
    if v.get("of").and_then(Value::as_str) != Some(TAKE_OF) {
        return None;
    }
    Some((v.get("work")?.as_str()?.to_string(), v.get("how").and_then(Value::as_str).unwrap_or("view").to_string()))
}

// ---------------------------------------------------------------- deltas

fn short(v: &Value) -> Value {
    match v {
        Value::String(s) if s.chars().count() > 160 => Value::String(format!("{}… ({} characters)", s.chars().take(160).collect::<String>(), s.chars().count())),
        Value::Array(a) if a.len() > 6 => Value::String(format!("a list of {}", a.len())),
        Value::Object(m) if m.len() > 6 => Value::String(format!("an object of {} keys", m.len())),
        other => other.clone(),
    }
}

fn walk(path: &str, a: &Value, b: &Value, out: &mut Vec<Change>, more: &mut u64) {
    if a == b {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let mut keys: Vec<&String> = x.keys().chain(y.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                let p = if path.is_empty() { k.to_string() } else { format!("{path}.{k}") };
                walk(&p, x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), out, more);
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                walk(&format!("{path}[{i}]"), p, q, out, more);
            }
        }
        _ => {
            if out.len() < CHANGES_MAX {
                out.push(Change { path: path.to_string(), before: short(a), after: short(b) });
            } else {
                *more += 1;
            }
        }
    }
}

/// What differs between two bodies, by path. Equal bodies give no changes.
pub fn delta(base: &Value, now: &Value, against: &str) -> Delta {
    let (mut changes, mut more) = (Vec::new(), 0);
    walk("", base, now, &mut changes, &mut more);
    Delta { against: against.to_string(), changes, more }
}

impl Delta {
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.more == 0
    }
    /// A sentence for a screen or a log.
    pub fn words(&self) -> String {
        if self.is_empty() {
            return "no changes from the version taken".into();
        }
        let n = self.changes.len() as u64 + self.more;
        let first: Vec<String> = self.changes.iter().take(4).map(|c| c.path.clone()).collect();
        format!("{n} change{} from the version taken ({}{})", if n == 1 { "" } else { "s" }, first.join(", "), if n as usize > first.len() { ", …" } else { "" })
    }
}

// ---------------------------------------------------------------- bundle folders

fn rel_ok(p: &str) -> bool {
    !p.is_empty() && !p.starts_with('/') && !p.starts_with('\\') && !p.contains("..") && !p.contains(':') && !p.split('/').any(|s| s.is_empty())
}

fn read_tree(root: &Path, dir: &Path, files: &mut Map<String, Value>, skipped: &mut Vec<String>, total: &mut usize) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let rel = p.strip_prefix(root).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
        if p.is_dir() {
            read_tree(root, &p, files, skipped, total)?;
            continue;
        }
        let bytes = std::fs::read(&p).map_err(|e| format!("{rel}: {e}"))?;
        match String::from_utf8(bytes) {
            Ok(t) if t.len() <= FILE_MAX && *total + t.len() <= FILES_MAX && !t.contains('\r') => {
                *total += t.len();
                files.insert(rel, json!({"text": t}));
            }
            Ok(t) => skipped.push(format!("{rel} ({} bytes: too large or carries carriage returns)", t.len())),
            Err(e) => skipped.push(format!("{rel} ({} bytes, not text)", e.into_bytes().len())),
        }
    }
    Ok(())
}

/// The body of a bundle share: its manifest and every text file of its export folder.
pub fn bundle_body(manifest: &Value, folder: &Path) -> Result<Value, String> {
    let (mut files, mut skipped, mut total) = (Map::new(), Vec::new(), 0usize);
    read_tree(folder, folder, &mut files, &mut skipped, &mut total)?;
    Ok(json!({"manifest": manifest, "files": files, "skipped": skipped}))
}

/// Write a shared bundle's files into a fresh folder (so `bundles::import` can take it), refusing any path that leaves it.
pub fn write_bundle(body: &Value, into: &Path) -> Result<(), String> {
    let files = body.get("files").and_then(Value::as_object).ok_or("This bundle carries no files.")?;
    for (rel, f) in files {
        if !rel_ok(rel) {
            return Err(format!("The bundle names a file Kyma won't write ({rel:?})."));
        }
        let text = f.get("text").and_then(Value::as_str).ok_or_else(|| format!("{rel} has no text."))?;
        let to = into.join(rel);
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&to, text).map_err(|e| format!("{rel}: {e}"))?;
    }
    if !into.join("bundle.json").is_file() {
        return Err("The bundle carries no bundle.json.".into());
    }
    Ok(())
}

/// A map of the named files and their sizes for a screen.
pub fn file_list(body: &Value) -> BTreeMap<String, usize> {
    body.get("files").and_then(Value::as_object).map(|m| m.iter().map(|(k, v)| (k.clone(), v.get("text").and_then(Value::as_str).map(str::len).unwrap_or(0))).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::STANDARD as B64;
    use base64::Engine;

    fn work() -> Work {
        Work { kind: "character".into(), name: "Pell".into(), label: "Pell 1".into(), kyma_hash: "sha256:aa".into(), parents: vec!["sha256:bb".into()], origin: "played".into(), session_ref: Some("session:s1".into()), delta: None, body: json!({"card": {"x": 1.5}}) }
    }

    #[test]
    fn a_work_round_trips_and_floats_are_fine_inside_it() {
        let w = work();
        let bytes = pack(&w);
        let back = unpack(std::str::from_utf8(&bytes).unwrap()).unwrap();
        assert_eq!(back, w);
        assert!(canon::check(&json!({"content_b64": B64.encode(&bytes)})).is_ok(), "the float is inside base64, so the body still signs");
    }

    #[test]
    fn what_is_not_a_work_says_so() {
        assert!(unpack("{\"form\":\"wrap\"}").unwrap_err().contains("kyma-share"));
        assert!(unpack("plain text").is_err());
        assert!(unpack(&canon::canon(&json!({"of": OF, "v": 1, "kind": "session-log"}))).unwrap_err().contains("not a kind"));
        assert!(unpack(&canon::canon(&json!({"of": OF, "v": 2, "kind": "bundle"}))).is_err());
    }

    #[test]
    fn a_delta_names_paths_and_equal_is_empty() {
        let a = json!({"settings": {"a": "1", "b": "2"}, "packs": ["x", "y"], "name": "K"});
        let b = json!({"settings": {"a": "1", "b": "3", "c": "9"}, "packs": ["x", "z"], "name": "K"});
        let d = delta(&a, &b, "sha256:base");
        let paths: Vec<&str> = d.changes.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(paths, vec!["packs[1]", "settings.b", "settings.c"]);
        assert!(delta(&a, &a, "x").is_empty());
        assert!(d.words().contains("3 changes"));
    }

    #[test]
    fn a_take_note_reads_back_and_other_text_is_not_one() {
        let n = take_note("sha256:aa", "bundle", "K", "view");
        assert_eq!(read_take_note(std::str::from_utf8(&n).unwrap()), Some(("sha256:aa".into(), "view".into())));
        assert_eq!(read_take_note("{\"form\":\"wrap\"}"), None);
    }

    #[test]
    fn a_bundle_folder_travels_as_text_and_never_leaves_its_folder() {
        let dir = std::env::temp_dir().join(format!("kyma-share-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("packs/p")).unwrap();
        std::fs::write(dir.join("bundle.json"), "{\"name\":\"K\"}\n").unwrap();
        std::fs::write(dir.join("packs/p/manifest.json"), "{}").unwrap();
        std::fs::write(dir.join("packs/p/pic.bin"), [0xff, 0xfe, 0x00]).unwrap();
        let body = bundle_body(&json!({"name": "K"}), &dir).unwrap();
        assert_eq!(file_list(&body).keys().cloned().collect::<Vec<_>>(), vec!["bundle.json", "packs/p/manifest.json"]);
        assert!(body["skipped"][0].as_str().unwrap().contains("not text"));
        let out = dir.join("out");
        write_bundle(&body, &out).unwrap();
        assert!(out.join("packs/p/manifest.json").is_file());
        let mut bad = body.clone();
        bad["files"]["../escape.txt"] = json!({"text": "x"});
        assert!(write_bundle(&bad, &dir.join("out2")).unwrap_err().contains("won't write"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
