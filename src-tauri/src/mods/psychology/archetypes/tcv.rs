//! T/C/V pairwise scoring (port of `archetypes/core/engine/tcv.py`, with textures).
//!
//! T (Tension): opposing primaries create friction.
//! C (Complement): synergistic primaries create mutual strength.
//! V (Volatile): shadows create unpredictability; a shadow fires fully when the
//! other character's primaries are in its tension list, otherwise it is dampened.

use super::party::{classify_pair, PairLabel};
use super::{pack, r3, r4, Axis, EngineCharacter};
use serde::{Deserialize, Serialize};

/// Empirical scaling, calibrated in the research against all 252 party combinations.
pub const T_SCALE: f64 = 5.0;
pub const C_SCALE: f64 = 5.0;
pub const V_SCALE: f64 = 1.5;
/// Untriggered shadows contribute at this fraction.
pub const V_UNTRIGGERED_DAMPEN: f64 = 0.2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scales {
    pub t: f64,
    pub c: f64,
    pub v: f64,
    pub v_dampen: f64,
}

impl Default for Scales {
    fn default() -> Self {
        Scales { t: T_SCALE, c: C_SCALE, v: V_SCALE, v_dampen: V_UNTRIGGERED_DAMPEN }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairContribution {
    pub a_primitive: String,
    pub b_primitive: String,
    pub contribution: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShadowSource {
    AShadow,
    BShadow,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShadowContribution {
    pub source: ShadowSource,
    pub shadow_primitive: String,
    pub triggered_by: Vec<String>,
    pub contribution: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PairScores {
    pub a: String,
    pub b: String,
    pub a_name: String,
    pub b_name: String,
    pub t: f64,
    pub c: f64,
    pub v: f64,
    pub label: PairLabel,
    pub tension_detail: Vec<PairContribution>,
    pub complementarity_detail: Vec<PairContribution>,
    pub volatility_detail: Vec<ShadowContribution>,
}

fn axis_scores(
    a: &EngineCharacter,
    b: &EngineCharacter,
    axis: Axis,
    scale: f64,
) -> (f64, Vec<PairContribution>) {
    let p = pack();
    let mut raw = 0.0;
    let mut out = Vec::new();
    for pa in &a.primary {
        for pb in &b.primary {
            let hit = match axis {
                Axis::Tension => p.is_tension(&pa.primitive_id, &pb.primitive_id),
                Axis::Complement => p.is_complementary(&pa.primitive_id, &pb.primitive_id),
            };
            if !hit {
                continue;
            }
            let contribution = pa.weight * pb.weight;
            raw += contribution;
            let texture = p.texture(&pa.primitive_id, &pb.primitive_id, axis);
            out.push(PairContribution {
                a_primitive: pa.primitive_id.clone(),
                b_primitive: pb.primitive_id.clone(),
                contribution: r4(contribution),
                texture: (!texture.is_empty()).then(|| texture.to_string()),
            });
        }
    }
    (r3((raw * scale).min(1.0)), out)
}

pub fn compute_tension(a: &EngineCharacter, b: &EngineCharacter, t_scale: f64) -> (f64, Vec<PairContribution>) {
    axis_scores(a, b, Axis::Tension, t_scale)
}

pub fn compute_complementarity(a: &EngineCharacter, b: &EngineCharacter, c_scale: f64) -> (f64, Vec<PairContribution>) {
    axis_scores(a, b, Axis::Complement, c_scale)
}

pub fn compute_volatility(
    a: &EngineCharacter,
    b: &EngineCharacter,
    v_scale: f64,
    v_dampen: f64,
) -> (f64, Vec<ShadowContribution>) {
    let p = pack();
    let mut raw = 0.0;
    let mut out = Vec::new();
    for (me, other, source) in [(a, b, ShadowSource::AShadow), (b, a, ShadowSource::BShadow)] {
        for shadow in &me.shadow {
            let sid = &shadow.primitive_id;
            let base = shadow.weight * p.shadow_volatility(sid);
            let tensions = p.tension_with(sid);
            let triggers: Vec<String> = other
                .primary
                .iter()
                .filter(|po| tensions.iter().any(|t| *t == po.primitive_id))
                .map(|po| po.primitive_id.clone())
                .collect();
            let contribution = if triggers.is_empty() { base * v_dampen } else { base };
            raw += contribution;
            out.push(ShadowContribution {
                source,
                shadow_primitive: sid.clone(),
                triggered_by: triggers,
                contribution: r4(contribution),
            });
        }
    }
    (r3((raw * v_scale).min(1.0)), out)
}

/// Full T/C/V analysis for one ordered pair.
pub fn compute_pair_scores(a: &EngineCharacter, b: &EngineCharacter, scales: Scales) -> PairScores {
    let (t, tension_detail) = compute_tension(a, b, scales.t);
    let (c, complementarity_detail) = compute_complementarity(a, b, scales.c);
    let (v, volatility_detail) = compute_volatility(a, b, scales.v, scales.v_dampen);
    PairScores {
        a: a.id.clone(),
        b: b.id.clone(),
        a_name: a.name.clone(),
        b_name: b.name.clone(),
        t,
        c,
        v,
        label: classify_pair(t, c, v),
        tension_detail,
        complementarity_detail,
        volatility_detail,
    }
}
