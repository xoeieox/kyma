//! Templates (r2 §4.6) and the binding of a request onto one (§4.7).
//!
//! A template is a workflow (ComfyUI's API JSON, or a flat A1111 payload)
//! plus a map from the contract's fields to places in it. Two styles say
//! where: `placeholders` (the workflow holds `"{{subject}}"` leaves) and
//! `node_table` (a table of `{node, input}` or JSON paths). Both resolve to
//! the same paths, so one `bind` serves every backend and genericity is a
//! mapping test, not a second code path.
//!
//! A template is read through at queue time (its hash is recorded in the
//! resolved request) or pinned as a snapshot; never a name alone, so an edit
//! to the file is seen, and a pin that no longer matches refuses.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::contract::{Dim, Fields, Recipe, Refusal, POSITIVE_ORDER, R};
use super::{store, weld};

/// Every key a template may map.
pub const KEYS: [&str; 18] = [
    "prompt", "subject", "expression", "clothing", "pose", "details", "environment", "lighting", "camera", "style", "negative", "seed", "width", "height", "steps", "cfg", "prefix", "checkpoint",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Target {
    Node { node: String, input: String },
    Path(Vec<String>),
}

impl Target {
    pub fn path(&self) -> Vec<String> {
        match self {
            Target::Node { node, input } => vec![node.clone(), "inputs".into(), input.clone()],
            Target::Path(p) => p.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactDecl {
    pub node: String,
    pub output_key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TSource {
    /// Read through at queue time.
    Live { path: String },
    /// Pinned bytes in the blob store.
    Snapshot { sha: String, derived_at: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    /// `comfyui` | `a1111` | `stub`.
    pub kind: String,
    pub source: TSource,
    /// `placeholders` | `node_table`.
    pub style: String,
    #[serde(default)]
    pub map: BTreeMap<String, Target>,
    #[serde(default)]
    pub artifact: Option<ArtifactDecl>,
    #[serde(default = "sep")]
    pub prompt_sep: String,
    #[serde(default = "eight")]
    pub latent_multiple: u32,
}

fn sep() -> String {
    ", ".into()
}
fn eight() -> u32 {
    8
}

/// A template read for one job.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub template: Template,
    pub workflow: Value,
    pub sha: String,
    pub derived_at: String,
    /// Where each key lands in the workflow, resolved.
    pub paths: BTreeMap<String, Vec<String>>,
}

pub const BUILTIN: &str = "portrait-v1";

fn builtin_workflow() -> Value {
    json!({
        "3": {"class_type": "KSampler", "inputs": {"seed": "{{seed}}", "steps": "{{steps}}", "cfg": "{{cfg}}", "sampler_name": "euler", "scheduler": "normal", "denoise": 1,
              "model": ["4", 0], "positive": ["6", 0], "negative": ["7", 0], "latent_image": ["5", 0]}},
        "4": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": "{{checkpoint}}"}},
        "5": {"class_type": "EmptyLatentImage", "inputs": {"width": "{{width}}", "height": "{{height}}", "batch_size": 1}},
        "6": {"class_type": "CLIPTextEncode", "inputs": {"text": "{{prompt}}", "clip": ["4", 1]}},
        "7": {"class_type": "CLIPTextEncode", "inputs": {"text": "{{negative}}", "clip": ["4", 1]}},
        "8": {"class_type": "VAEDecode", "inputs": {"samples": ["3", 0], "vae": ["4", 2]}},
        "9": {"class_type": "SaveImage", "inputs": {"filename_prefix": "{{prefix}}", "images": ["8", 0]}}
    })
}

#[cfg(test)]
fn sha_of(v: &Value) -> String {
    format!("{:x}", Sha256::digest(crate::agent::canonical(v).as_bytes()))
}

/// The built-in portrait template: a pinned snapshot, put in the store once.
pub fn ensure_builtin(dir: &Path) -> Result<(), String> {
    let conn = store::open(dir)?;
    let have: Option<String> = conn.query_row("SELECT name FROM template WHERE name = ?1", params![BUILTIN], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    if have.is_some() {
        return Ok(());
    }
    let wf = builtin_workflow();
    let sha = store::put_blob(dir, &conn, crate::agent::canonical(&wf).as_bytes(), "application/json")?;
    register(
        dir,
        &Template {
            name: BUILTIN.into(),
            kind: "comfyui".into(),
            source: TSource::Snapshot { sha, derived_at: chrono::Utc::now().to_rfc3339() },
            style: "placeholders".into(),
            map: BTreeMap::new(),
            artifact: Some(ArtifactDecl { node: "9".into(), output_key: "images".into() }),
            prompt_sep: sep(),
            latent_multiple: 8,
        },
    )
}

pub fn register(dir: &Path, t: &Template) -> Result<(), String> {
    let conn = store::open(dir)?;
    conn.execute(
        "INSERT INTO template (name, json) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET json = excluded.json",
        params![t.name, serde_json::to_string(t).map_err(|e| e.to_string())?],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn get_path<'a>(v: &'a Value, path: &[String]) -> Option<&'a Value> {
    let mut cur = v;
    for k in path {
        cur = match cur {
            Value::Object(m) => m.get(k)?,
            Value::Array(a) => a.get(k.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

fn set_path(v: &mut Value, path: &[String], val: Value) -> bool {
    let mut cur = v;
    for k in path {
        cur = match cur {
            Value::Object(m) => match m.get_mut(k) {
                Some(x) => x,
                None => return false,
            },
            Value::Array(a) => match k.parse::<usize>().ok().and_then(|i| a.get_mut(i)) {
                Some(x) => x,
                None => return false,
            },
            _ => return false,
        };
    }
    *cur = val;
    true
}

/// Where a `{{key}}` leaf sits in the workflow.
fn find_placeholder(v: &Value, key: &str, here: &mut Vec<String>) -> Option<Vec<String>> {
    match v {
        Value::String(s) if s == &format!("{{{{{key}}}}}") => Some(here.clone()),
        Value::Object(m) => {
            for (k, x) in m {
                here.push(k.clone());
                if let Some(p) = find_placeholder(x, key, here) {
                    return Some(p);
                }
                here.pop();
            }
            None
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                here.push(i.to_string());
                if let Some(p) = find_placeholder(x, key, here) {
                    return Some(p);
                }
                here.pop();
            }
            None
        }
        _ => None,
    }
}

pub fn resolve_paths(t: &Template, wf: &Value) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for k in KEYS {
        let p = if t.style == "placeholders" { find_placeholder(wf, k, &mut Vec::new()) } else { t.map.get(k).map(Target::path).filter(|p| get_path(wf, p).is_some()) };
        if let Some(p) = p {
            out.insert(k.to_string(), p);
        }
    }
    out
}

/// Read a template for a job. `pin` is a sha the caller expects it to still be.
pub fn load(dir: &Path, name: &str, pin: Option<&str>) -> R<Loaded> {
    let conn = store::open(dir).map_err(|e| Refusal::later("backend-error", e))?;
    let row: Option<String> = conn.query_row("SELECT json FROM template WHERE name = ?1", params![name], |r| r.get(0)).optional().map_err(|e| Refusal::later("backend-error", e.to_string()))?;
    let t: Template = row
        .and_then(|j| serde_json::from_str(&j).ok())
        .ok_or_else(|| Refusal::new("unknown-template", format!("No template called {name}.")))?;
    let Some(art) = t.artifact.clone() else {
        return Err(Refusal::new("template-no-artifact-node", format!("Template {name} doesn't say which node makes the image.")));
    };
    let (bytes, sha, derived_at) = match &t.source {
        TSource::Live { path } => {
            let b = std::fs::read(path).map_err(|e| Refusal::new("unknown-template", format!("Template {name}'s file can't be read ({e}).")))?;
            let h = format!("{:x}", Sha256::digest(&b));
            // The file's own time, so the same file reads the same twice.
            let at = std::fs::metadata(path).and_then(|m| m.modified()).map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339()).unwrap_or_default();
            (b, h, at)
        }
        TSource::Snapshot { sha, derived_at } => {
            let (_, b) = store::get_blob(dir, sha).ok_or_else(|| Refusal::new("unknown-template", format!("Template {name}'s pinned copy is gone.")))?;
            (b, sha.clone(), derived_at.clone())
        }
    };
    if let Some(p) = pin {
        let p = p.strip_prefix("sha256:").unwrap_or(p);
        if p != sha {
            return Err(Refusal::new("template-changed", format!("Template {name} changed since it was pinned.")));
        }
    }
    let wf: Value = serde_json::from_slice(&bytes).map_err(|e| Refusal::new("unknown-template", format!("Template {name} is not JSON ({e}).")))?;
    // The declared image node must exist in the workflow (comfyui): found at load, not at render.
    if t.kind == "comfyui" && wf.get(&art.node).is_none() {
        return Err(Refusal::new("template-no-artifact-node", format!("Template {name} says node {} makes the image, but the workflow has no such node.", art.node)));
    }
    let paths = resolve_paths(&t, &wf);
    Ok(Loaded { template: t, workflow: wf, sha, derived_at, paths })
}

/// The result of binding one request onto a template.
#[derive(Debug, Clone)]
pub struct Bound {
    pub payload: Value,
    pub fields: Fields,
    pub joined: Vec<String>,
}

fn put(payload: &mut Value, l: &Loaded, key: &str, val: Value, required: bool, label: &str) -> R<()> {
    match l.paths.get(key) {
        Some(p) => {
            set_path(payload, p, val);
            Ok(())
        }
        None if required => Err(Refusal::new("mapping-target-missing", format!("The template has no place for {label}."))),
        None => Ok(()),
    }
}

/// Bind one seed's request onto the workflow. Nothing is flattened unless the
/// template cannot take the fields separately, and what was joined is echoed.
pub fn bind(fields: &Fields, seed: u32, dim: &Dim, recipe: &Recipe, l: &Loaded) -> R<Bound> {
    let mut payload = l.workflow.clone();
    let mut joined: Vec<String> = Vec::new();
    let mut joined_vals: Vec<String> = Vec::new();
    for f in POSITIVE_ORDER {
        let v = fields.get(f).trim();
        if v.is_empty() {
            continue;
        }
        if l.paths.contains_key(f) {
            put(&mut payload, l, f, json!(v), true, f)?;
        } else {
            joined.push(f.to_string());
            joined_vals.push(v.to_string());
        }
    }
    if !joined.is_empty() {
        put(&mut payload, l, "prompt", json!(joined_vals.join(&l.template.prompt_sep)), true, "the prompt")?;
    }
    let mut out = fields.clone();
    out.negative = weld::inject(&fields.negative);
    put(&mut payload, l, "negative", json!(out.negative), true, "negative")?;
    put(&mut payload, l, "seed", json!(seed), true, "seed")?;
    put(&mut payload, l, "width", json!(dim.w), false, "width")?;
    put(&mut payload, l, "height", json!(dim.h), false, "height")?;
    put(&mut payload, l, "steps", json!(recipe.steps), false, "steps")?;
    put(&mut payload, l, "cfg", json!(recipe.cfg), false, "cfg")?;
    put(&mut payload, l, "prefix", json!(recipe.prefix), false, "prefix")?;
    // The request's checkpoint is the only authority: it overwrites whatever the template carried.
    put(&mut payload, l, "checkpoint", json!(recipe.checkpoint), false, "checkpoint")?;
    Ok(Bound { payload, fields: out, joined })
}

#[cfg(test)]
pub fn sha_of_value(v: &Value) -> String {
    sha_of(v)
}
