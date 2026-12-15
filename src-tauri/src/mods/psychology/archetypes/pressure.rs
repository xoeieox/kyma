//! Situation pressure → T/C/V modifiers (port of `archetypes/core/engine/pressure.py`,
//! with the local copy's per-pair resonance).

use super::{pack, py_sum, r3, r4, EngineCharacter};
use serde::Serialize;

/// Intensity → scale modifier.
pub fn intensity_modifier(intensity: &str) -> f64 {
    match intensity {
        "low" => 1.0,
        "moderate" => 1.15,
        "high" => 1.3,
        "extreme" => 1.5,
        _ => 1.0,
    }
}

/// Shadow trigger boost per intensity.
pub fn shadow_boost(intensity: &str) -> f64 {
    match intensity {
        "moderate" => 0.05,
        "high" => 0.10,
        "extreme" => 0.20,
        _ => 0.0,
    }
}

/// Weight boost per situation that targets a primitive.
pub const TARGET_AMPLIFICATION: f64 = 1.2;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TcvModifiers {
    pub t_scale_modifier: f64,
    pub c_scale_modifier: f64,
    pub v_scale_modifier: f64,
    pub shadow_trigger_boost: f64,
    /// primitive id → factor, in first-targeted order.
    pub weight_amplifications: Vec<(String, f64)>,
}

impl Default for TcvModifiers {
    fn default() -> Self {
        TcvModifiers {
            t_scale_modifier: 1.0,
            c_scale_modifier: 1.0,
            v_scale_modifier: 1.0,
            shadow_trigger_boost: 0.0,
            weight_amplifications: Vec::new(),
        }
    }
}

impl TcvModifiers {
    pub fn amplification(&self, id: &str) -> f64 {
        self.weight_amplifications.iter().find(|(k, _)| k == id).map(|(_, f)| *f).unwrap_or(1.0)
    }

    /// Same text as Python's `describe()`.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if self.t_scale_modifier != 1.0 {
            parts.push(format!("T×{:.2}", self.t_scale_modifier));
        }
        if self.c_scale_modifier != 1.0 {
            parts.push(format!("C×{:.2}", self.c_scale_modifier));
        }
        if self.v_scale_modifier != 1.0 {
            parts.push(format!("V×{:.2}", self.v_scale_modifier));
        }
        if self.shadow_trigger_boost > 0.0 {
            parts.push(format!("shadow+{:.2}", self.shadow_trigger_boost));
        }
        if !self.weight_amplifications.is_empty() {
            parts.push(format!("{} primitives amplified", self.weight_amplifications.len()));
        }
        if parts.is_empty() {
            "no modifiers".to_string()
        } else {
            parts.join(", ")
        }
    }
}

/// Active situations → modifiers. Scales compound multiplicatively, shadow boost adds,
/// and each targeting situation multiplies a primitive's weight by 1.2.
/// Unknown situation ids are skipped.
pub fn compute_modifiers<S: AsRef<str>>(situation_ids: &[S]) -> TcvModifiers {
    let p = pack();
    let mut m = TcvModifiers::default();
    for sid in situation_ids {
        let Some(sit) = p.situation(sid.as_ref()) else { continue };
        let im = intensity_modifier(&sit.intensity);
        m.t_scale_modifier *= im;
        m.v_scale_modifier *= im;
        // Pressure tests bonds: complement is slightly dampened.
        m.c_scale_modifier *= 1.0 / (1.0 + (im - 1.0) * 0.3);
        m.shadow_trigger_boost += shadow_boost(&sit.intensity);
        for pt in &sit.pressure_targets {
            match m.weight_amplifications.iter_mut().find(|(k, _)| *k == pt.primitive_id) {
                Some((_, f)) => *f *= TARGET_AMPLIFICATION,
                None => m.weight_amplifications.push((pt.primitive_id.clone(), TARGET_AMPLIFICATION)),
            }
        }
    }
    m
}

/// Copies of the characters with amplified weights. Primaries are renormalized to
/// sum to 1 (rounded to 4 places); shadows are amplified but not renormalized.
pub fn apply_weight_amplifications(characters: &[EngineCharacter], m: &TcvModifiers) -> Vec<EngineCharacter> {
    characters
        .iter()
        .map(|c| {
            let mut c = c.clone();
            let mut total = 0.0;
            for p in &mut c.primary {
                p.weight *= m.amplification(&p.primitive_id);
                total += p.weight;
            }
            if total > 0.0 {
                for p in &mut c.primary {
                    p.weight = r4(p.weight / total);
                }
            }
            for s in &mut c.shadow {
                s.weight = r4(s.weight * m.amplification(&s.primitive_id));
            }
            c
        })
        .collect()
}

/// Insertion-ordered accumulator (keeps Python's dict summation order).
#[derive(Default)]
struct OrderedSums(Vec<(String, f64)>);

impl OrderedSums {
    fn add(&mut self, id: &str, w: f64) {
        match self.0.iter_mut().find(|(k, _)| k == id) {
            Some((_, v)) => *v += w,
            None => self.0.push((id.to_string(), w)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Resonance {
    pub t: f64,
    pub c: f64,
    pub v: f64,
}

impl Resonance {
    pub const NEUTRAL: Resonance = Resonance { t: 1.0, c: 1.0, v: 1.0 };
}

/// How strongly this pair responds to these situations: per-axis multipliers,
/// 0.9 (the pressure misses them) to 1.6 (it lands squarely on what drives them).
/// Primitives the situations target count fully; their tension/complement
/// neighbours count at 0.35.
pub fn compute_pair_resonance<S: AsRef<str>>(a: &EngineCharacter, b: &EngineCharacter, situation_ids: &[S]) -> Resonance {
    if situation_ids.is_empty() {
        return Resonance::NEUTRAL;
    }
    let p = pack();

    // Python builds dicts from the primaries; a repeated id keeps the last weight
    // at its first position.
    let dedup = |list: &[super::Weighted]| {
        let mut out: Vec<(String, f64)> = Vec::new();
        for w in list {
            match out.iter_mut().find(|(k, _)| *k == w.primitive_id) {
                Some((_, v)) => *v = w.weight,
                None => out.push((w.primitive_id.clone(), w.weight)),
            }
        }
        out
    };
    let a_prims = dedup(&a.primary);
    let b_prims = dedup(&b.primary);

    let mut t_w = OrderedSums::default();
    let mut c_w = OrderedSums::default();
    for (pa, wa) in &a_prims {
        for (pb, wb) in &b_prims {
            let contribution = wa * wb;
            let tension = p.tension_with(pa).iter().any(|x| x == pb) || p.tension_with(pb).iter().any(|x| x == pa);
            if tension {
                t_w.add(pa, contribution);
                t_w.add(pb, contribution);
            }
            let comp = p.complementary_with(pa).iter().any(|x| x == pb)
                || p.complementary_with(pb).iter().any(|x| x == pa);
            if comp {
                c_w.add(pa, contribution);
                c_w.add(pb, contribution);
            }
        }
    }
    let mut v_w = OrderedSums::default();
    for s in a.shadow.iter().chain(b.shadow.iter()) {
        v_w.add(&s.primitive_id, s.weight * p.shadow_volatility(&s.primitive_id));
    }

    let mut targeted: Vec<&str> = Vec::new();
    let mut neighbors: Vec<&str> = Vec::new();
    for sid in situation_ids {
        let Some(sit) = p.situation(sid.as_ref()) else { continue };
        for pt in &sit.pressure_targets {
            if pt.primitive_id.is_empty() {
                continue;
            }
            targeted.push(&pt.primitive_id);
            neighbors.extend(p.tension_with(&pt.primitive_id).iter().map(|s| s.as_str()));
            neighbors.extend(p.complementary_with(&pt.primitive_id).iter().map(|s| s.as_str()));
        }
        for sa in &sit.shadow_activators {
            if !sa.is_empty() {
                targeted.push(sa);
            }
        }
    }
    if targeted.is_empty() {
        return Resonance::NEUTRAL;
    }

    let axis = |w: &OrderedSums| -> f64 {
        if w.0.is_empty() {
            return 1.0;
        }
        let total = py_sum(w.0.iter().map(|(_, v)| *v));
        if total == 0.0 {
            return 1.0;
        }
        let direct = py_sum(w.0.iter().filter(|(k, _)| targeted.contains(&k.as_str())).map(|(_, v)| *v));
        let indirect = py_sum(
            w.0.iter()
                .filter(|(k, _)| neighbors.contains(&k.as_str()) && !targeted.contains(&k.as_str()))
                .map(|(_, v)| v * 0.35),
        );
        0.9 + (direct + indirect) / total * 0.7
    };

    Resonance { t: r3(axis(&t_w)), c: r3(axis(&c_w)), v: r3(axis(&v_w)) }
}
