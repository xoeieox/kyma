//! The test backend: a deterministic picture of colour blocks drawn from a
//! hash of the payload. It proves the shape of the code and the flow. It is
//! never evidence of a real model, real determinism or genericity.

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{read_path, RunOut};
use crate::plugins::render::contract::R;
use crate::plugins::render::png;

pub async fn run(delay_ms: u64, payload: &Value, seed_path: Option<&[String]>) -> R<RunOut> {
    if delay_ms > 0 {
        tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
    }
    let h: [u8; 32] = Sha256::digest(crate::agent::canonical(payload).as_bytes()).into();
    let seed = seed_path.and_then(|p| read_path(payload, p)).and_then(Value::as_u64).map(|s| s as u32);
    Ok(RunOut { bytes: png::stub_portrait(&h, 96, 144), mime: "image/png".into(), seed_read_back: seed, deterministic: true })
}
