//! The Seams plugin (Final VM Run slice 7; SEAMS-KYMA-CONTRACT, D-168).
//!
//! Seams is the other half of the contract: it holds deposits, checks
//! signatures, answers "may I use this". Kyma never computes a deposit hash,
//! never keeps Seams logic in a screen, and never sends a private key. This
//! module is the one place that talks to it, behind the `Seams` trait; the
//! one real backend is `node::NodeOne`, the Seams node over HTTP on loopback
//! (`seams-wire/0.3-draft`). The paper contract describes a stdin/stdout
//! sidecar with `emit`/`check_use`/`declare`; the real node differs, and where
//! it does the difference is kept, not hidden (`SEAMS-KYMA-FINDINGS.md`).
//!
//! Nothing here is the model's call. A refusal from the node is kept verbatim
//! (code, words, raw body) and shown as it came; nothing is relabelled to get
//! past a gate.
//!
//! Layout: `canon` (signed bytes), `ident` (the install's one Ed25519 key),
//! `http` (loopback-only client), `node` (the backend), `ledger` (what the
//! node answered, per asset), `lineage` (Kyma's chain beside what Seams holds).
//! Reaches no other engine module: the host (`commands/seams.rs`) hands it
//! plain data.

pub mod canon;
pub mod community;
pub mod hooks;
pub mod http;
pub mod ident;
pub mod ledger;
pub mod lineage;
pub mod node;
pub mod share;
#[cfg(test)]
pub(crate) mod tests;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use ident::{Identity, Public};

pub const VERSION: &str = "1";
/// The wire Kyma pins: the major number. A different major refuses Seams features.
pub const WIRE_PIN_MAJOR: u32 = 0;
/// What the paper contract and WIRE-V0 name, for the record of drift.
pub const WIRE_PAPER: &str = "seams-wire/0.1-draft";
/// Stated in every deposit Kyma signs (`provenance.engine_build`).
pub const ENGINE_BUILD: &str = "kyma-final-vm-run-slice8";

/// Why a call to the node did not produce an answer worth recording.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SeamsError {
    /// `unreachable` (no node there), `refused-host` (not loopback), `incompatible` (wire major), `local` (Kyma's own problem).
    pub code: String,
    pub words: String,
}

impl SeamsError {
    pub fn new(code: &str, words: impl Into<String>) -> Self {
        SeamsError { code: code.into(), words: words.into() }
    }
}
impl std::fmt::Display for SeamsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.words)
    }
}
impl From<SeamsError> for String {
    fn from(e: SeamsError) -> String {
        e.words
    }
}

/// How the node's wire compares with the one Kyma pins.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Compat {
    /// Same major, same minor as the paper contract.
    Match,
    /// Same major, a different minor (0.x is draft: minors may break). Features stay on, with a note.
    Drift { note: String },
    /// A different major (or no wire at all). Seams features are off.
    Refused { note: String },
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Hello {
    pub node: String,
    pub wire: String,
    pub format: String,
    /// The kinds the node's gate says it accepts (`gate.kinds`).
    pub kinds: Vec<String>,
    pub integrity: String,
    pub max_text: u64,
    pub compat: Compat,
    /// "test fork, not Seams" when the node says it is the VM-only copy (slice 8); `None` for a node that says nothing of the kind.
    pub test_fork: Option<String>,
    pub raw: Value,
}

impl Hello {
    /// How Kyma names this node anywhere it shows or logs it.
    pub fn label(&self) -> String {
        node_label(&self.node, self.test_fork.as_deref())
    }
}

/// The name a node goes by on every screen and in every log: a test fork is always called one.
pub fn node_label(node: &str, test_fork: Option<&str>) -> String {
    match test_fork {
        Some(t) if !node.contains(t) => format!("{node} ({t})"),
        Some(_) => node.to_string(),
        None => node.to_string(),
    }
}

/// Read `seams-wire/MAJOR.MINOR-tag`.
pub fn wire_parts(wire: &str) -> Option<(u32, u32)> {
    let v = wire.strip_prefix("seams-wire/")?;
    let (maj, rest) = v.split_once('.')?;
    let min: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    Some((maj.parse().ok()?, min.parse().ok()?))
}

pub fn compat_of(wire: &str) -> Compat {
    match (wire_parts(wire), wire_parts(WIRE_PAPER)) {
        (Some((a, _)), _) if a != WIRE_PIN_MAJOR => Compat::Refused { note: format!("The node speaks {wire}; Kyma is built for major {WIRE_PIN_MAJOR}. Seams features stay off.") },
        (Some(got), Some(paper)) if got != paper => Compat::Drift { note: format!("The node speaks {wire}; the paper contract names {WIRE_PAPER}. Same major, so Seams features stay on, but a draft minor can differ.") },
        (Some(_), _) => Compat::Match,
        (None, _) => Compat::Refused { note: format!("The node did not name a wire Kyma can read ({wire:?}). Seams features stay off.") },
    }
}

/// What Kyma wants kept. `kind` is the true Kyma kind, never relabelled.
#[derive(Debug, Clone)]
pub struct Candidate {
    /// `session-log`, `character`, `bundle`, `world`, `pack`: the asset's own kind.
    pub kind: String,
    pub content: Vec<u8>,
    /// Kyma's parent hashes (`sha256:...`), `[]` for a first version.
    pub parents: Vec<String>,
    /// `original`, or `fork` when there are parents (the wire's word for a derivative).
    pub derivation: String,
    /// `authored`, `assisted` or `played`.
    pub origin: String,
    pub session_ref: Option<String>,
    /// Stable per (asset, version): a replay is byte-identical and acked as a duplicate.
    pub id: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Deposited,
    Refused,
    Unreachable,
}

/// What the node answered to one emit, kept verbatim.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Outcome {
    pub status: Status,
    pub wire_kind: String,
    pub http: u16,
    /// The node's refusal code (`unknown_kind`, `signature_required`...); empty on a deposit.
    pub code: String,
    /// The node's own words for it.
    pub words: String,
    pub receipt: Option<String>,
    pub deposit_hash: Option<String>,
    pub content_hash: Option<String>,
    pub payload_hash: Option<String>,
    /// What the node says about the signature; `None` when it said nothing (a refusal).
    pub creator_verified: Option<bool>,
    pub duplicate: bool,
    pub node_version: Option<u64>,
    pub raw: String,
    /// The signed body that was sent.
    pub sent: Value,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Permitted,
    Denied,
    Undeclared,
}

/// The answer to "may I do this with that work".
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Use {
    pub verdict: Verdict,
    pub capability: String,
    pub http: u16,
    /// The node's code when it could not decide (`consent_gate_unbuilt`).
    pub code: String,
    pub words: String,
    /// Whether Kyma lets the action go ahead on this verdict (the contract: undeclared means view only).
    pub allowed: bool,
    pub raw: String,
}

/// One entry of the node's export, with what a reader needs to re-check it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Held {
    pub v: u64,
    pub kind: String,
    pub deposit_hash: String,
    pub content_hash: String,
    pub creator_ref: String,
    pub creator_verified: bool,
    pub fingerprint: Option<String>,
    pub parents: Vec<String>,
    pub derivation: String,
    pub ts: String,
    pub payload_hash: Option<String>,
    /// `provenance.declared_origin` and `provenance.session_ref`, when the node keeps them (the test fork does).
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default)]
    pub session_ref: Option<String>,
    pub sig_b64: Option<String>,
    pub signed_b64: Option<String>,
    pub pub_b64: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Export {
    pub format: String,
    pub wire: String,
    pub integrity_ok: bool,
    /// "test fork, not Seams" when the node says so.
    pub test_fork: Option<String>,
    pub entries: Vec<Held>,
    /// Registered keys: key, name, verified.
    pub nodes: Vec<(String, String, bool)>,
    pub bytes: usize,
}

/// The one interface Kyma uses for Seams. A backend is swapped here and nowhere else.
pub trait Seams {
    /// Ask the node who it is and which wire it speaks. A major mismatch is an `Ok(Hello{compat: Refused})`:
    /// the caller refuses Seams features, it is not a transport error.
    fn hello(&self) -> Result<Hello, SeamsError>;
    /// Announce this install's key: a signed `node-key` emit carrying the display name.
    fn register_key(&self, id: &Identity) -> Result<Outcome, SeamsError>;
    /// Sign and send a candidate. A refusal is an `Ok(Outcome{status: Refused})`, kept verbatim.
    fn emit(&self, id: &Identity, c: &Candidate) -> Result<Outcome, SeamsError>;
    /// Ask before using someone's work. Anything the node cannot decide is `Undeclared`.
    fn check_use(&self, work: &str, capability: &str) -> Result<Use, SeamsError>;
    /// Everything the node holds.
    fn export(&self) -> Result<Export, SeamsError>;
}

/// Kyma's rule for a verdict (contract section 2): permitted goes; denied stops; undeclared stops except `view`.
pub fn allowed(verdict: Verdict, capability: &str) -> bool {
    match verdict {
        Verdict::Permitted => true,
        Verdict::Denied => false,
        Verdict::Undeclared => capability == "view",
    }
}

/// `sha256:` + hex of bytes, the form Kyma keeps its own hashes in.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("sha256:{}", Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>())
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn the_wire_pin_checks_the_major_only() {
        assert_eq!(wire_parts("seams-wire/0.3-draft"), Some((0, 3)));
        assert!(matches!(compat_of("seams-wire/0.1-draft"), Compat::Match));
        assert!(matches!(compat_of("seams-wire/0.3-draft"), Compat::Drift { .. }));
        assert!(matches!(compat_of("seams-wire/1.0"), Compat::Refused { .. }));
        assert!(matches!(compat_of("something-else"), Compat::Refused { .. }));
    }

    #[test]
    fn undeclared_allows_view_and_nothing_else() {
        assert!(allowed(Verdict::Undeclared, "view"));
        assert!(!allowed(Verdict::Undeclared, "fork"));
        assert!(!allowed(Verdict::Denied, "view"));
        assert!(allowed(Verdict::Permitted, "remix"));
    }
}
