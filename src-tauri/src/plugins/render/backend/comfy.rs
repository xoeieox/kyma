//! ComfyUI: `POST /prompt`, poll `/history/<id>`, fetch `/view`. The image is
//! taken from the node the template declares, never by scanning for any
//! `SaveImage`. Written against fixtures in the VM; a real server is the
//! rig's check (V7), raised on Erah's go.

use std::time::Duration;

use serde_json::{json, Value};

use super::{read_path, RunOut};
use crate::plugins::render::contract::{Refusal, R};
use crate::plugins::render::templates::ArtifactDecl;

const POLL_EVERY_MS: u64 = 400;
const GIVE_UP_S: u64 = 180;

fn err(m: impl Into<String>) -> Refusal {
    let m: String = m.into();
    let m: String = m.chars().take(300).collect();
    Refusal::later("backend-error", format!("The backend refused: {m}."))
}

fn with_auth(rq: reqwest::RequestBuilder, auth: Option<&str>) -> reqwest::RequestBuilder {
    match auth {
        Some(a) => match a.split_once(':') {
            Some((h, v)) if !a.starts_with("Bearer ") => rq.header(h.trim(), v.trim()),
            _ => rq.header("Authorization", a),
        },
        None => rq,
    }
}

pub async fn run(url: &str, auth: Option<&str>, loopback: bool, payload: &Value, art: &ArtifactDecl, seed_path: Option<&[String]>) -> R<RunOut> {
    let mut b = reqwest::Client::builder().timeout(Duration::from_secs(30));
    if loopback {
        b = b.no_proxy();
    }
    let client = b.build().map_err(|e| err(e.to_string()))?;
    let base = url.trim_end_matches('/');
    let body = json!({"prompt": payload, "client_id": "kyma-render"});
    let r = with_auth(client.post(format!("{base}/prompt")), auth).json(&body).send().await.map_err(|e| err(e.to_string()))?;
    if !r.status().is_success() {
        let status = r.status();
        let t = r.text().await.unwrap_or_default();
        return Err(err(format!("{status} {t}")));
    }
    let queued: Value = r.json().await.map_err(|e| err(e.to_string()))?;
    let pid = queued.get("prompt_id").and_then(Value::as_str).ok_or_else(|| err("no prompt_id in the answer"))?.to_string();
    let started = std::time::Instant::now();
    let hist = loop {
        let h = with_auth(client.get(format!("{base}/history/{pid}")), auth).send().await.map_err(|e| err(e.to_string()))?;
        if h.status().is_success() {
            let j: Value = h.json().await.map_err(|e| err(e.to_string()))?;
            if let Some(entry) = j.get(&pid) {
                if entry.get("outputs").is_some() {
                    break entry.clone();
                }
            }
        }
        if started.elapsed() > Duration::from_secs(GIVE_UP_S) {
            return Err(Refusal::later("backend-error", "The backend took too long to finish."));
        }
        tokio::time::sleep(Duration::from_millis(POLL_EVERY_MS)).await;
    };
    // Only the declared node counts.
    let file = hist
        .get("outputs")
        .and_then(|o| o.get(&art.node))
        .and_then(|n| n.get(&art.output_key))
        .and_then(|a| a.get(0))
        .ok_or_else(|| Refusal::new("artifact-node-empty", format!("The workflow finished but node {} made no image.", art.node)))?;
    let q = |k: &str| file.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let img = with_auth(client.get(format!("{base}/view")).query(&[("filename", q("filename")), ("subfolder", q("subfolder")), ("type", q("type"))]), auth)
        .send()
        .await
        .map_err(|e| err(e.to_string()))?;
    if !img.status().is_success() {
        return Err(err(format!("the image could not be fetched ({})", img.status())));
    }
    let mime = img.headers().get("content-type").and_then(|v| v.to_str().ok()).map(|s| s.split(';').next().unwrap_or("").trim().to_string()).filter(|s| s.starts_with("image/")).unwrap_or_else(|| "image/png".into());
    let bytes = img.bytes().await.map_err(|e| err(e.to_string()))?.to_vec();
    // The seed the server says it ran: the prompt as executed, at the seed's place.
    let seed_read_back = seed_path.and_then(|p| hist.get("prompt").and_then(|p0| p0.get(2)).and_then(|wf| read_path(wf, p))).and_then(Value::as_u64).map(|s| s as u32);
    Ok(RunOut { bytes, mime, seed_read_back, deterministic: false })
}
