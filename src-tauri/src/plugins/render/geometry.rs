//! Geometry (r2 §4.3): the aspect asked for, snapped to the latent multiple,
//! with the error said out loud when it is more than a hair.

use super::contract::{Dim, Geometry, Refusal, R};

pub const ASPECT_WARN: f64 = 0.02;
const MAX_PIXELS: f64 = 4_200_000.0;

/// "2:3", "2/3" or a number (0.6667) as a reduced ratio.
pub fn parse_aspect(s: &str) -> Option<(u32, u32)> {
    let s = s.trim();
    let (a, b) = if let Some((a, b)) = s.split_once([':', '/']) {
        (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?)
    } else {
        // A bare ratio: scale to integers.
        let r = s.parse::<f64>().ok()?;
        ((r * 10000.0).round(), 10000.0)
    };
    if !(a.is_finite() && b.is_finite()) || a <= 0.0 || b <= 0.0 || a.fract() != 0.0 || b.fract() != 0.0 {
        return None;
    }
    let (a, b) = (a as u64, b as u64);
    let g = gcd(a, b);
    Some(((a / g) as u32, (b / g) as u32))
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

fn nearest(x: f64, m: u32) -> [u32; 2] {
    let lo = ((x / m as f64).floor() as u32).max(1) * m;
    [lo, lo + m]
}

pub fn effective(g: &Geometry, backend_multiple: u32) -> R<Dim> {
    let (an, ad) = parse_aspect(&g.aspect).ok_or_else(|| Refusal::new("aspect-unparsable", format!("I can't read \"{}\" as an aspect.", g.aspect)))?;
    let m = g.multiple.filter(|m| *m > 0).unwrap_or(backend_multiple);
    let px = g.megapixels * 1_000_000.0;
    let h0 = (px * ad as f64 / an as f64).sqrt();
    let w0 = h0 * an as f64 / ad as f64;
    let target = an as f64 / ad as f64;
    let mut best: Option<(f64, u64, u32, u32)> = None;
    for w in nearest(w0, m) {
        for h in nearest(h0, m) {
            let err = ((w as f64 / h as f64) - target).abs() / target;
            let area = w as u64 * h as u64;
            let better = match best {
                None => true,
                Some((be, ba, _, _)) => err < be - 1e-12 || ((err - be).abs() <= 1e-12 && area < ba),
            };
            if better {
                best = Some((err, area, w, h));
            }
        }
    }
    let (err, _, w, h) = best.ok_or_else(|| Refusal::new("geometry-out-of-range", "That size is too small or too large for this backend."))?;
    if w < m || h < m || (w as f64 * h as f64) > MAX_PIXELS {
        return Err(Refusal::new("geometry-out-of-range", "That size is too small or too large for this backend."));
    }
    let gg = gcd(w as u64, h as u64);
    Ok(Dim {
        w,
        h,
        latent_w: w / m,
        latent_h: h / m,
        aspect_requested: format!("{an}:{ad}"),
        aspect_effective: format!("{}:{}", w as u64 / gg, h as u64 / gg),
        aspect_error: err,
        aspect_warn: err > ASPECT_WARN,
    })
}
