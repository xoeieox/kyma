//! The render contract (r2 §3): what a request is, what comes back, and the
//! refusal every guard speaks in. Plain data; no behaviour beyond equality.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{PLUGIN_NAME, VERSION};

/// A refusal is a value: a kebab-case `code` and the words the person reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Refusal {
    pub code: String,
    pub words: String,
    /// `no`, `after_fix` or `later`.
    pub retry: String,
}

impl Refusal {
    pub fn new(code: &str, words: impl Into<String>) -> Refusal {
        Refusal { code: code.into(), words: words.into(), retry: "after_fix".into() }
    }
    pub fn later(code: &str, words: impl Into<String>) -> Refusal {
        Refusal { retry: "later".into(), ..Refusal::new(code, words) }
    }
    /// The log row: `refused: <code> — <words>`.
    pub fn row(&self) -> String {
        format!("refused: {} — {}", self.code, self.words)
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.words)
    }
}

pub type R<T> = Result<T, Refusal>;

pub fn plugin() -> crate::seam::Plugin {
    crate::seam::Plugin { name: PLUGIN_NAME.into(), version: VERSION.into() }
}

/// `plugin:render@x.y.z`.
pub fn stamp() -> String {
    plugin().stamp()
}

/// The nine positive fields, in the order a template joins them.
pub const POSITIVE_ORDER: [&str; 9] = ["subject", "expression", "clothing", "pose", "details", "environment", "lighting", "camera", "style"];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fields {
    pub subject: String,
    pub expression: String,
    pub clothing: String,
    pub pose: String,
    pub details: String,
    pub environment: String,
    pub lighting: String,
    pub camera: String,
    pub style: String,
    /// The client's negative. Never the enforcement point: the weld is appended after it.
    pub negative: String,
}

impl Fields {
    pub fn get(&self, f: &str) -> &str {
        match f {
            "subject" => &self.subject,
            "expression" => &self.expression,
            "clothing" => &self.clothing,
            "pose" => &self.pose,
            "details" => &self.details,
            "environment" => &self.environment,
            "lighting" => &self.lighting,
            "camera" => &self.camera,
            "style" => &self.style,
            "negative" => &self.negative,
            _ => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Seeds {
    List(Vec<i64>),
    Count { count: i64, base: i64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Geometry {
    pub aspect: String,
    pub megapixels: f64,
    pub multiple: Option<u32>,
}

impl Default for Geometry {
    fn default() -> Self {
        Geometry { aspect: "2:3".into(), megapixels: 1.0, multiple: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recipe {
    pub checkpoint: String,
    pub steps: u32,
    pub cfg: f32,
    pub prefix: String,
    /// A request may not switch the weld off; saying `false` here is refused.
    pub keep_weld: Option<bool>,
}

impl Default for Recipe {
    fn default() -> Self {
        Recipe { checkpoint: String::new(), steps: 28, cfg: 5.5, prefix: "kyma".into(), keep_weld: None }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TemplateRef {
    pub name: String,
    pub pin: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CharRef {
    pub root: String,
    pub version: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub kind: String,
    pub session: Option<String>,
    pub line: Option<String>,
}

/// What the host or a trigger hands in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Request {
    pub request_id: String,
    /// `face`, `raw` (S1). `you` and `scene` are S2.
    pub mode: String,
    pub character: Option<CharRef>,
    pub fields: Fields,
    /// What the host knows of the character's age and noun; the anchor is checked against it.
    pub age: Option<u32>,
    pub noun: String,
    pub seed: Option<i64>,
    pub seeds: Option<Seeds>,
    pub geometry: Option<Geometry>,
    pub recipe: Recipe,
    pub template_ref: TemplateRef,
    pub canon_intent: bool,
    /// `ref` (default), `inline`, `silent`.
    pub deliver: String,
    /// `portrait`, `illustration`, `scratch`.
    pub purpose: String,
    /// Gated detail ids the caller asks to include. Any is refused (`gated-egress`).
    pub gated: Vec<String>,
    pub source: Source,
    /// Anything else the caller sent; used only to refuse an attempt at the weld.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dim {
    pub w: u32,
    pub h: u32,
    pub latent_w: u32,
    pub latent_h: u32,
    pub aspect_requested: String,
    pub aspect_effective: String,
    pub aspect_error: f64,
    pub aspect_warn: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeldEcho {
    pub tokens: Vec<String>,
    pub position: String,
    /// `anchor` when the negative is inert (cfg ≤ 1.0), else `both`.
    pub leg_enforcing: String,
}

/// The request after mapping and guard injection: exactly what goes to the
/// backend, and what lineage will carry. Its hash is the idempotency key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resolved {
    pub mode: String,
    pub purpose: String,
    pub fields: Fields,
    pub fields_joined: Vec<String>,
    pub seed: u32,
    pub geometry: Dim,
    pub recipe: Recipe,
    pub template_ref: Value,
    pub backend_slot: Value,
    pub weld: WeldEcho,
    pub plugin: String,
}

impl Resolved {
    pub fn hash(&self) -> String {
        use sha2::{Digest, Sha256};
        let v = serde_json::to_value(self).unwrap_or(Value::Null);
        format!("{:x}", Sha256::digest(crate::agent::canonical(&v).as_bytes()))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub artifact_ref: String,
    pub sha256: String,
    pub mime: String,
    pub bytes: usize,
    pub dimensions: Dim,
    pub resolved_request: Resolved,
    pub resolved_hash: String,
    pub seed: u32,
    pub seed_honored: bool,
    pub deterministic: bool,
    pub plugin: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub job_id: String,
    /// `queued`, `waiting_raise`, `running`, `done`, `refused`, `failed`.
    pub state: String,
    pub results: Vec<Outcome>,
    pub refusal: Option<Refusal>,
}

pub fn sha_ref(sha: &str) -> String {
    format!("sha256:{sha}")
}
