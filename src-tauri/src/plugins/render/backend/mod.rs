//! Backends (r2 §4.8): the stub (colour blocks, for the flow and the tests),
//! and ComfyUI. A1111 is a later slice. A backend gets a payload that has
//! already been bound and weld-checked and returns bytes; it never decides
//! what to draw. A seed it cannot read back is reported `false`, never assumed.

pub mod comfy;
pub mod stub;

use serde_json::Value;

use super::connect::Slot;
use super::contract::R;
use super::templates::ArtifactDecl;

#[derive(Debug, Clone)]
pub struct RunOut {
    pub bytes: Vec<u8>,
    pub mime: String,
    pub seed_read_back: Option<u32>,
    pub deterministic: bool,
}

pub enum Backend {
    Stub { delay_ms: u64 },
    Comfy { url: String, auth: Option<String>, loopback: bool },
}

impl Backend {
    pub fn for_slot(s: &Slot) -> Backend {
        if s.kind == "stub" {
            Backend::Stub { delay_ms: s.stub_delay_ms }
        } else {
            Backend::Comfy { url: s.url.clone(), auth: s.auth.clone(), loopback: s.is_loopback() }
        }
    }
    pub async fn run(&self, payload: &Value, art: &ArtifactDecl, seed_path: Option<&[String]>) -> R<RunOut> {
        match self {
            Backend::Stub { delay_ms } => stub::run(*delay_ms, payload, seed_path).await,
            Backend::Comfy { url, auth, loopback } => comfy::run(url, auth.as_deref(), *loopback, payload, art, seed_path).await,
        }
    }
}

pub fn read_path<'a>(v: &'a Value, path: &[String]) -> Option<&'a Value> {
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
