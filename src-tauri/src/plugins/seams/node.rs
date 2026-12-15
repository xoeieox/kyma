//! The one real backend: a Seams node (`node-one`) over HTTP on loopback,
//! `seams-wire/0.3-draft`. Routes used: `GET /api/hello`, `POST /api/ingest`
//! (emit), `POST /api/consent` (check_use), `GET /api/export`. Everything the
//! node says is kept as it came.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Value};

use super::http::{self, Reply};
use super::{compat_of, ident, sha256_hex, Candidate, Compat, Export, Hello, Held, Identity, Outcome, SeamsError, Status, Use, Verdict, ENGINE_BUILD};

pub struct NodeOne {
    base: String,
}

fn unreachable(e: String) -> SeamsError {
    let code = if e.contains("loopback only") || e.contains("is not on this machine") || e.contains("starts with http://") || e.contains("without a path") { "refused-host" } else { "unreachable" };
    SeamsError::new(code, e)
}

fn json_of(r: &Reply) -> Value {
    serde_json::from_str(&r.body).unwrap_or(Value::Null)
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

impl NodeOne {
    /// A backend for the node at `base` (`http://127.0.0.1:PORT`). Anything off this machine is refused.
    pub fn new(base: &str) -> Result<NodeOne, SeamsError> {
        http::loopback(base).map_err(|e| SeamsError::new("refused-host", e))?;
        Ok(NodeOne { base: base.trim().trim_end_matches('/').to_string() })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn get(&self, path: &str) -> Result<Reply, SeamsError> {
        http::request(&self.base, "GET", path, None).map_err(unreachable)
    }

    /// POST an already-built (and signed, or deliberately not) body to the ingest door. Used by `emit`,
    /// and by tests that send a tampered or unsigned body to see the node refuse it.
    pub fn post_ingest(&self, body: &Value) -> Result<Reply, SeamsError> {
        http::request(&self.base, "POST", "/api/ingest", Some(&body.to_string())).map_err(unreachable)
    }

    fn outcome(&self, wire_kind: &str, r: &Reply, sent: Value) -> Outcome {
        let v = json_of(r);
        let deposited = r.status == 200 && v.get("status").and_then(Value::as_str) == Some("deposited");
        let opt = |k: &str| v.get(k).and_then(Value::as_str).map(String::from);
        Outcome {
            status: if deposited { Status::Deposited } else { Status::Refused },
            wire_kind: wire_kind.to_string(),
            http: r.status,
            code: if deposited { String::new() } else { let c = text(&v, "error"); if c.is_empty() { format!("http_{}", r.status) } else { c } },
            words: if deposited { String::new() } else { let w = text(&v, "message"); if w.is_empty() { r.body.chars().take(300).collect() } else { w } },
            receipt: opt("receipt"),
            deposit_hash: opt("deposit_hash"),
            content_hash: opt("content_hash"),
            payload_hash: opt("payload_hash"),
            creator_verified: v.get("creator_verified").or_else(|| v.get("verified")).and_then(Value::as_bool),
            duplicate: v.get("duplicate").and_then(Value::as_bool).unwrap_or(false),
            node_version: v.get("v").and_then(Value::as_u64),
            raw: r.body.clone(),
            sent,
        }
    }
}

/// The body for a candidate, before signing. It carries both `node_key` (what node-one reads) and
/// `creator_key_ref` (what WIRE-V0 names): the node ignores the second, the paper contract has only that one.
pub fn body_for(id: &Identity, c: &Candidate) -> Value {
    let mut prov = json!({"origin": c.origin, "engine_build": ENGINE_BUILD, "consent_enforced": false, "attributed_to": {"name": id.display_name}});
    if let Some(s) = &c.session_ref {
        prov["session_ref"] = json!(s);
    }
    json!({
        "op": "emit",
        "kind": c.kind,
        "node_key": id.node_key,
        "creator_key_ref": id.node_key,
        "id": c.id,
        "content_b64": B64.encode(&c.content),
        "parents": c.parents,
        "derivation": c.derivation,
        "tier": "player",
        "contexts": [],
        "provenance": prov,
    })
}

pub fn register_body(id: &Identity) -> Value {
    json!({
        "op": "emit",
        "kind": "node-key",
        "node_key": id.node_key,
        "creator_key_ref": id.node_key,
        "id": format!("kyma:register:{}", ident::fingerprint(&id.node_key)),
        "tier": "player",
        "provenance": {"origin": "authored", "engine_build": ENGINE_BUILD, "consent_enforced": false, "attributed_to": {"name": id.display_name}},
    })
}

impl super::Seams for NodeOne {
    fn hello(&self) -> Result<Hello, SeamsError> {
        let r = self.get("/api/hello")?;
        let v = json_of(&r);
        if r.status != 200 || v.is_null() {
            return Err(SeamsError::new("unreachable", format!("The node answered {} to hello, not a handshake.", r.status)));
        }
        let wire = text(&v, "wire");
        let kinds = v.pointer("/gate/kinds").and_then(Value::as_array).map(|a| a.iter().filter_map(|k| k.as_str().map(String::from)).collect()).unwrap_or_default();
        Ok(Hello {
            node: text(&v, "node"),
            compat: compat_of(&wire),
            wire,
            format: text(&v, "format"),
            kinds,
            integrity: text(&v, "integrity"),
            max_text: v.pointer("/limits/max_text").and_then(Value::as_u64).unwrap_or(0),
            test_fork: v.get("test_fork").and_then(Value::as_str).map(String::from),
            raw: v,
        })
    }

    fn register_key(&self, id: &Identity) -> Result<Outcome, SeamsError> {
        let mut body = register_body(id);
        id.sign(&mut body).map_err(|e| SeamsError::new("local", e))?;
        let r = self.post_ingest(&body)?;
        Ok(self.outcome("node-key", &r, body))
    }

    fn emit(&self, id: &Identity, c: &Candidate) -> Result<Outcome, SeamsError> {
        let mut body = body_for(id, c);
        id.sign(&mut body).map_err(|e| SeamsError::new("local", e))?;
        let r = self.post_ingest(&body)?;
        Ok(self.outcome(&c.kind, &r, body))
    }

    fn check_use(&self, work: &str, capability: &str) -> Result<Use, SeamsError> {
        let body = json!({"op": "check_use", "work": work, "capability": capability, "aspect": "whole", "contexts": [], "surface_profile": "local"});
        let r = http::request(&self.base, "POST", "/api/consent", Some(&body.to_string())).map_err(unreachable)?;
        let v = json_of(&r);
        let said = v.get("verdict").and_then(Value::as_str);
        let verdict = match (r.status, said) {
            (200, Some("permitted")) => Verdict::Permitted,
            (200, Some("denied")) => Verdict::Denied,
            // 501 consent_gate_unbuilt, 404, 4xx, an unknown word: the node did not decide.
            _ => Verdict::Undeclared,
        };
        let code = if r.status == 200 && said.is_some() { text(&v, "decided_by") } else { let c = text(&v, "error"); if c.is_empty() { format!("http_{}", r.status) } else { c } };
        Ok(Use { verdict, capability: capability.to_string(), http: r.status, code, words: text(&v, "message"), allowed: super::allowed(verdict, capability), raw: r.body })
    }

    fn export(&self) -> Result<Export, SeamsError> {
        let r = self.get("/api/export")?;
        let v = json_of(&r);
        if r.status != 200 {
            return Err(SeamsError::new("unreachable", format!("The node answered {} to export: {} {}", r.status, text(&v, "error"), text(&v, "message"))));
        }
        let entries = v.get("entries").and_then(Value::as_array).map(|a| a.iter().map(held_of).collect()).unwrap_or_default();
        let nodes = v
            .get("nodes")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|n| (text(n, "node_key"), text(n, "who"), n.get("verified").and_then(Value::as_bool).unwrap_or(false))).collect())
            .unwrap_or_default();
        Ok(Export {
            format: text(&v, "format"),
            wire: text(&v, "wire"),
            integrity_ok: v.pointer("/integrity/ok").and_then(Value::as_bool).unwrap_or(false),
            test_fork: v.get("test_fork").and_then(Value::as_str).map(String::from),
            entries,
            nodes,
            bytes: r.body.len(),
        })
    }
}

fn held_of(e: &Value) -> Held {
    let opt = |k: &str| e.get(k).and_then(Value::as_str).map(String::from);
    Held {
        v: e.get("v").and_then(Value::as_u64).unwrap_or(0),
        kind: text(e, "kind"),
        deposit_hash: text(e, "deposit_hash"),
        content_hash: text(e, "content_hash"),
        creator_ref: text(e, "creator_ref"),
        creator_verified: e.get("creator_verified").and_then(Value::as_bool).unwrap_or(false),
        fingerprint: opt("node_key_fingerprint"),
        parents: e.get("parents").and_then(Value::as_array).map(|a| a.iter().filter_map(|p| p.as_str().map(String::from)).collect()).unwrap_or_default(),
        derivation: text(e, "derivation"),
        ts: text(e, "ts"),
        payload_hash: e.pointer("/provenance/payload_hash").and_then(Value::as_str).map(String::from),
        origin: e.pointer("/provenance/declared_origin").and_then(Value::as_str).map(String::from),
        session_ref: e.pointer("/provenance/session_ref").and_then(Value::as_str).map(String::from),
        sig_b64: opt("creator_sig_b64"),
        signed_b64: opt("creator_signed_b64"),
        pub_b64: opt("creator_pub_b64"),
        text: text(e, "text"),
    }
}

/// Re-check an exported entry with Kyma's own crypto (the node's boolean is a convenience, not the only check):
/// the signature must verify over the signed bytes under the public half, those bytes must carry the node key
/// the entry names, and `creator_pub_b64` must be that key's public half. `Ok(true)` only when all hold.
pub fn recheck(h: &Held) -> Result<bool, String> {
    let (Some(sig), Some(signed), Some(public)) = (&h.sig_b64, &h.signed_b64, &h.pub_b64) else {
        return Err("The entry carries no signature to check.".into());
    };
    let signed_bytes = B64.decode(signed).map_err(|_| "creator_signed_b64 is not base64".to_string())?;
    let node_key = format!("{}{}", ident::KEY_PREFIX, public);
    if node_key != h.creator_ref {
        return Ok(false);
    }
    // the signed bytes are the canonical body: the node_key inside them must be this key
    let body: Value = serde_json::from_slice(&signed_bytes).map_err(|_| "the signed bytes are not JSON".to_string())?;
    if body.get("node_key").and_then(Value::as_str) != Some(h.creator_ref.as_str()) {
        return Ok(false);
    }
    // and they must hash to what the node calls the payload (without sig the node hashes the whole body; we only tie the content)
    let content = body.get("content_b64").and_then(Value::as_str).map(|c| B64.decode(c).map_err(|_| "content_b64 is not base64".to_string())).transpose()?;
    if let Some(bytes) = content {
        // the node cleans text (NFC, CR/LF, control characters), so compare only when the clean form is unchanged
        if String::from_utf8_lossy(&bytes) == h.text && sha256_hex(&bytes) != h.content_hash {
            return Ok(false);
        }
    }
    Ok(ident::verify(&node_key, &signed_bytes, sig))
}

#[allow(dead_code)]
pub fn compat_note(c: &Compat) -> String {
    match c {
        Compat::Match => "matches the paper contract".into(),
        Compat::Drift { note } | Compat::Refused { note } => note.clone(),
    }
}
