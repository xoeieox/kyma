//! Seeds (r2 §4.2): bounds, batches, and the one place a wrap is defined.

use super::contract::{Refusal, Seeds, R};

pub const SEED_MAX: i64 = 4_294_967_295;
/// Most images in one request.
pub const MAX_BATCH: i64 = 16;

fn check(s: i64) -> R<u32> {
    if !(0..=SEED_MAX).contains(&s) {
        return Err(Refusal::new("seed-out-of-range", format!("Seed {s} is outside 0 to 4294967295.")));
    }
    Ok(s as u32)
}

/// One seed, or a batch: a list is verbatim (never wrapped), a count wraps mod 2^32.
/// With neither, the provider draws one itself and records it (never left to the backend).
pub fn expand(seed: Option<i64>, seeds: &Option<Seeds>) -> R<Vec<u32>> {
    match (seed, seeds) {
        (Some(_), Some(_)) => Err(Refusal::new("seed-and-seeds", "Give one seed or a batch, not both.")),
        (Some(s), None) => Ok(vec![check(s)?]),
        (None, None) => Ok(vec![rand::random::<u32>()]),
        (None, Some(Seeds::List(xs))) => {
            if xs.is_empty() || xs.len() as i64 > MAX_BATCH {
                return Err(Refusal::new("batch-size", format!("A batch is 1 to {MAX_BATCH} images.")));
            }
            xs.iter().map(|x| check(*x)).collect()
        }
        (None, Some(Seeds::Count { count, base })) => {
            if !(1..=MAX_BATCH).contains(count) {
                return Err(Refusal::new("batch-size", format!("A batch is 1 to {MAX_BATCH} images.")));
            }
            let b = check(*base)? as u64;
            Ok((0..*count as u64).map(|i| ((b + i) % (SEED_MAX as u64 + 1)) as u32).collect())
        }
    }
}
