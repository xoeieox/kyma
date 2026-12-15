//! The lineage view's data: Kyma's own chain for one asset (character versions,
//! a bundle's branches, a world's versions) set beside what the node holds for
//! each step, with every place the two disagree written out in words. Kyma's
//! chain is handed in as plain data; what Seams holds is the node's export and
//! the ledger of what it answered. Nothing is smoothed over: a parent Kyma
//! records and a node that lists `parents: []` is a note, not a bug fixed here.

use serde::Serialize;

use super::ledger::Row;
use super::node::recheck;
use super::{Export, Held};

/// One step of Kyma's chain, newest first when listed.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct KymaStep {
    pub id: String,
    pub label: String,
    /// Kyma's own hash of this version (`sha256:...`).
    pub hash: String,
    pub parent_hash: Option<String>,
    pub at: String,
    /// The version in use now.
    pub current: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Side {
    /// `deposited`, `refused`, `notchecked`, `local`.
    pub state: &'static str,
    pub attempt: Option<Row>,
    /// The node's own entry for the deposit, from its export.
    pub held: Option<Held>,
    /// Kyma's own re-check of the exported signature: `Some(true)` verified here, `Some(false)` did not, `None` nothing to check.
    pub rechecked: Option<bool>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Step {
    pub kyma: KymaStep,
    pub seams: Side,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Note {
    /// `differ` (the two disagree), `info`, `warn`.
    pub level: &'static str,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct NodeState {
    pub reachable: bool,
    pub wire: String,
    pub entries: usize,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct View {
    pub kind: String,
    pub asset: String,
    pub title: String,
    pub steps: Vec<Step>,
    pub notes: Vec<Note>,
    pub node: NodeState,
}

fn short(h: &str) -> String {
    h.trim_start_matches("sha256:").chars().take(10).collect()
}

/// Build the view. `chain` is newest first; `rows` every ledger attempt for the asset; `export` what the node holds now.
pub fn build(kind: &str, asset: &str, title: &str, chain: Vec<KymaStep>, rows: &[Row], export: Result<&Export, String>, my_key: Option<&str>) -> View {
    let mut notes: Vec<Note> = Vec::new();
    let node = match &export {
        Ok(x) => NodeState { reachable: true, wire: x.wire.clone(), entries: x.entries.len(), error: String::new() },
        Err(e) => NodeState { reachable: false, wire: String::new(), entries: 0, error: e.clone() },
    };
    let mut steps: Vec<Step> = Vec::new();
    for k in &chain {
        let attempt = rows.iter().filter(|r| r.kyma_hash == k.hash).max_by_key(|r| r.id).cloned();
        let held = match (&attempt, &export) {
            (Some(r), Ok(x)) if r.status == "deposited" => x.entries.iter().find(|h| r.payload_hash.is_some() && h.payload_hash == r.payload_hash || r.deposit_hash.as_deref().is_some_and(|d| d == h.deposit_hash)).cloned(),
            _ => None,
        };
        let rechecked = held.as_ref().and_then(|h| recheck(h).ok());
        let state = match attempt.as_ref().map(|r| r.status.as_str()) {
            Some("deposited") => "deposited",
            Some("refused") => "refused",
            Some(_) => "notchecked",
            None => "local",
        };
        steps.push(Step { kyma: k.clone(), seams: Side { state, attempt, held, rechecked } });
    }

    if steps.len() > 1 && steps.iter().all(|s| s.seams.state != "deposited") {
        notes.push(Note { level: "differ", text: format!("Kyma holds {} linked versions of this {kind}; the node holds none of them.", steps.len()) });
    }
    for s in &steps {
        let label = &s.kyma.label;
        // Kyma has a parent: what does the node say about it?
        if let Some(ph) = &s.kyma.parent_hash {
            let parent = steps.iter().find(|p| &p.kyma.hash == ph);
            match parent {
                Some(p) if p.seams.state != "deposited" => notes.push(Note {
                    level: "differ",
                    text: format!("Kyma records {} as the parent of {label}; the node holds no deposit for {} ({}).", p.kyma.label, p.kyma.label, why(&p.seams)),
                }),
                None => notes.push(Note { level: "info", text: format!("Kyma records a parent of {label} ({}) that is not among the versions Kyma still holds.", short(ph)) }),
                _ => {}
            }
        }
        match (&s.seams.state, &s.seams.held) {
            (&"deposited", Some(h)) => {
                let want: Vec<String> = s.kyma.parent_hash.iter().cloned().collect();
                if h.parents != want {
                    notes.push(Note {
                        level: "differ",
                        text: format!("Kyma lists parents {} for {label}; the node's entry lists parents {}.", list(&want), list(&h.parents)),
                    });
                }
                if let Some(r) = &s.seams.attempt {
                    if r.creator_verified != Some(h.creator_verified) {
                        notes.push(Note { level: "differ", text: format!("The receipt for {label} said creator_verified {:?}; the export says {}.", r.creator_verified, h.creator_verified) });
                    }
                }
                if let Some(mine) = my_key {
                    if h.creator_ref != mine {
                        notes.push(Note { level: "warn", text: format!("The node holds {label} under {}, not under this install's key.", h.creator_ref) });
                    }
                }
                if s.seams.rechecked == Some(false) {
                    notes.push(Note { level: "warn", text: format!("The exported signature for {label} did not verify when Kyma checked it itself.") });
                }
                notes.push(Note { level: "info", text: format!("Hashes for {label}: Kyma {} and the node {} are different things (Kyma hashes the version's bytes; the node hashes its own envelope, a placeholder until the deposits-spec ruling).", short(&s.kyma.hash), short(&h.deposit_hash)) });
            }
            (&"deposited", None) if export.is_ok() => notes.push(Note { level: "differ", text: format!("The node gave a receipt for {label}, but its export has no entry for it.") }),
            _ => {}
        }
    }
    if let Err(e) = &export {
        notes.push(Note { level: "warn", text: format!("The node could not be asked just now ({e}). What is shown is what it last answered to Kyma.") });
    }
    View { kind: kind.into(), asset: asset.into(), title: title.into(), steps, notes, node }
}

fn why(s: &Side) -> String {
    match (&s.attempt, s.state) {
        (Some(r), "refused") => format!("it answered {}: {}", r.code, r.words),
        (Some(r), _) => format!("the last try said {}", if r.words.is_empty() { "nothing" } else { &r.words }),
        (None, _) => "it was never sent".into(),
    }
}

fn list(v: &[String]) -> String {
    if v.is_empty() {
        "[]".into()
    } else {
        format!("[{}]", v.iter().map(|h| short(h)).collect::<Vec<_>>().join(", "))
    }
}
