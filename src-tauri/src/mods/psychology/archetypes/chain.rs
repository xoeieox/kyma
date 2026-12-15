//! Chained T/C/V over a sequence of scenario blocks (port of the local
//! `archetypes/core/engine/chain.py`, with trajectory reversals).
//!
//! Each block: situation modifiers → amplified weights → per-pair resonance →
//! rescored pairs → critical moments (spikes, shadow wake-ups, reversals).
//! Each block rescores from the original characters; what carries forward is a
//! cumulative shadow boost (+0.02 per activation). In Kyma the chain forecasts and
//! paces; the event log is the real memory (SCENE-ENGINE §1 item 6).

use super::party::compute_party_matrix;
use super::pressure::{apply_weight_amplifications, compute_modifiers, compute_pair_resonance, Resonance, TcvModifiers};
use super::tcv::{compute_pair_scores, PairScores, Scales, ShadowSource};
use super::{r3, Block, EngineCharacter};
use serde::Serialize;
use std::collections::HashSet;

/// A per-block jump bigger than this is a critical moment.
pub const CRITICAL_THRESHOLD: f64 = 0.15;
/// Lower bar for a reversal: a change of direction is itself significant.
pub const REVERSAL_THRESHOLD: f64 = 0.05;
/// History needed before a reversal can be called.
pub const REVERSAL_MIN_HISTORY: usize = 2;
/// Added to the shadow boost for later blocks, per shadow activation.
pub const SHADOW_CARRY_PER_ACTIVATION: f64 = 0.02;
/// The untriggered-shadow dampen never drops below this.
pub const MIN_V_DAMPEN: f64 = 0.05;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CriticalMoment {
    pub block_id: String,
    pub block_name: String,
    /// tension_spike, complementarity_breakthrough, volatility_surge, shadow_trigger,
    /// or {tension,complementarity,volatility}_reversal.
    pub moment_type: String,
    pub pair_key: String,
    pub char_a_name: String,
    pub char_b_name: String,
    pub magnitude: f64,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShadowActivation {
    pub pair_key: String,
    pub shadow_primitive: String,
    pub triggered_by: Vec<String>,
    pub contribution: f64,
    pub char_name: String,
    pub triggered_by_name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PairState {
    pub pair_key: String,
    pub char_a_id: String,
    pub char_b_id: String,
    pub char_a_name: String,
    pub char_b_name: String,
    pub baseline_t: f64,
    pub baseline_c: f64,
    pub baseline_v: f64,
    pub t_history: Vec<f64>,
    pub c_history: Vec<f64>,
    pub v_history: Vec<f64>,
    pub label_history: Vec<String>,
    pub critical_moments: Vec<CriticalMoment>,
}

impl PairState {
    fn net(hist: &[f64], base: f64) -> f64 {
        hist.last().map(|x| r3(x - base)).unwrap_or(0.0)
    }
    pub fn net_t_shift(&self) -> f64 {
        Self::net(&self.t_history, self.baseline_t)
    }
    pub fn net_c_shift(&self) -> f64 {
        Self::net(&self.c_history, self.baseline_c)
    }
    pub fn net_v_shift(&self) -> f64 {
        Self::net(&self.v_history, self.baseline_v)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScoredPair {
    #[serde(flatten)]
    pub scores: PairScores,
    pub resonance: Resonance,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockResult {
    pub block_id: String,
    pub block_name: String,
    pub situation_ids: Vec<String>,
    pub modifiers: TcvModifiers,
    pub pair_scores: Vec<ScoredPair>,
    pub activated_shadows: Vec<ShadowActivation>,
    pub critical_moments: Vec<CriticalMoment>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChainState {
    /// In cast pair order (i < j).
    pub pair_states: Vec<PairState>,
    pub block_results: Vec<BlockResult>,
}

impl ChainState {
    pub fn pair_state(&self, key: &str) -> Option<&PairState> {
        self.pair_states.iter().find(|p| p.pair_key == key)
    }
}

/// Canonical pair key: ids in byte order, joined by ':'.
pub fn pair_key(a: &str, b: &str) -> String {
    if a <= b { format!("{a}:{b}") } else { format!("{b}:{a}") }
}

fn title_case(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn detect_shadow_activations(current: &[ScoredPair], previous: &[&PairScores]) -> Vec<ShadowActivation> {
    let mut out = Vec::new();
    for curr in current {
        let cp = &curr.scores;
        let pk = pair_key(&cp.a, &cp.b);
        let Some(prev) = previous.iter().find(|pp| pair_key(&pp.a, &pp.b) == pk) else { continue };
        let prev_triggered: HashSet<&str> = prev
            .volatility_detail
            .iter()
            .filter(|vd| !vd.triggered_by.is_empty())
            .map(|vd| vd.shadow_primitive.as_str())
            .collect();
        for vd in &cp.volatility_detail {
            if vd.triggered_by.is_empty() || prev_triggered.contains(vd.shadow_primitive.as_str()) {
                continue;
            }
            let a_side = vd.source == ShadowSource::AShadow;
            out.push(ShadowActivation {
                pair_key: pk.clone(),
                shadow_primitive: vd.shadow_primitive.clone(),
                triggered_by: vd.triggered_by.clone(),
                contribution: vd.contribution,
                char_name: if a_side { cp.a_name.clone() } else { cp.b_name.clone() },
                triggered_by_name: if a_side { cp.b_name.clone() } else { cp.a_name.clone() },
                description: format!(
                    "{} shadow activated in {}",
                    vd.shadow_primitive,
                    if a_side { "A" } else { "B" }
                ),
            });
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn detect_reversals(
    moments: &mut Vec<CriticalMoment>,
    block: &Block,
    pk: &str,
    a_name: &str,
    b_name: &str,
    axes: [(&[f64], f64, &str); 3],
) {
    for (history, delta, axis) in axes {
        if delta.abs() < REVERSAL_THRESHOLD {
            continue;
        }
        let n = history.len();
        let prev_delta = history[n - 1] - history[n - 2];
        if prev_delta * delta >= 0.0 {
            continue;
        }
        if n >= 3 {
            let prev_prev = history[n - 2] - history[n - 3];
            if prev_prev * prev_delta < 0.0 {
                continue; // the earlier "trend" was itself a reversal
            }
        }
        let was = if prev_delta > 0.0 { "rising" } else { "falling" };
        let now = if delta > 0.0 { "surged" } else { "dropped" };
        moments.push(CriticalMoment {
            block_id: block.block_id.clone(),
            block_name: block.name.clone(),
            moment_type: format!("{axis}_reversal"),
            pair_key: pk.to_string(),
            char_a_name: a_name.to_string(),
            char_b_name: b_name.to_string(),
            magnitude: r3(delta.abs() + prev_delta.abs()),
            description: format!(
                "{} reversed between {} and {}: was {}, {} {:.2}",
                title_case(axis),
                a_name,
                b_name,
                was,
                now,
                delta.abs()
            ),
        });
    }
}

fn detect_critical_moments(
    block: &Block,
    current: &[ScoredPair],
    previous: &[&PairScores],
    shadows: &[ShadowActivation],
    pair_states: &[PairState],
) -> Vec<CriticalMoment> {
    let mut moments = Vec::new();
    for curr in current {
        let c = &curr.scores;
        let pk = pair_key(&c.a, &c.b);
        let Some(prev) = previous.iter().find(|pp| pair_key(&pp.a, &pp.b) == pk) else { continue };
        let dt = c.t - prev.t;
        let dc = c.c - prev.c;
        let dv = c.v - prev.v;
        let mut spike = |delta: f64, kind: &str, what: &str| {
            if delta > CRITICAL_THRESHOLD {
                moments.push(CriticalMoment {
                    block_id: block.block_id.clone(),
                    block_name: block.name.clone(),
                    moment_type: kind.to_string(),
                    pair_key: pk.clone(),
                    char_a_name: c.a_name.clone(),
                    char_b_name: c.b_name.clone(),
                    magnitude: r3(delta),
                    description: format!("{what} +{delta:.2} between {} and {}", c.a_name, c.b_name),
                });
            }
        };
        spike(dt, "tension_spike", "Tension surged");
        spike(dc, "complementarity_breakthrough", "Complementarity breakthrough");
        spike(dv, "volatility_surge", "Volatility surged");

        if let Some(ps) = pair_states.iter().find(|p| p.pair_key == pk) {
            if ps.t_history.len() >= REVERSAL_MIN_HISTORY {
                detect_reversals(
                    &mut moments,
                    block,
                    &pk,
                    &c.a_name,
                    &c.b_name,
                    [
                        (&ps.t_history, dt, "tension"),
                        (&ps.c_history, dc, "complementarity"),
                        (&ps.v_history, dv, "volatility"),
                    ],
                );
            }
        }
    }
    for s in shadows {
        moments.push(CriticalMoment {
            block_id: block.block_id.clone(),
            block_name: block.name.clone(),
            moment_type: "shadow_trigger".to_string(),
            pair_key: s.pair_key.clone(),
            char_a_name: s.char_name.clone(),
            char_b_name: s.triggered_by_name.clone(),
            magnitude: s.contribution,
            description: s.description.clone(),
        });
    }
    moments
}

/// Run blocks in order against a cast. Order matters: shadows woken early make
/// later blocks hotter.
pub fn run_chain(characters: &[EngineCharacter], blocks: &[Block], scales: Scales) -> ChainState {
    if characters.is_empty() || blocks.is_empty() {
        return ChainState { pair_states: Vec::new(), block_results: Vec::new() };
    }
    let n = characters.len();
    let baseline = compute_party_matrix(characters, scales);

    let mut pair_states: Vec<PairState> = baseline
        .pairs
        .iter()
        .map(|p| PairState {
            pair_key: pair_key(&p.a, &p.b),
            char_a_id: p.a.clone(),
            char_b_id: p.b.clone(),
            char_a_name: p.a_name.clone(),
            char_b_name: p.b_name.clone(),
            baseline_t: p.t,
            baseline_c: p.c,
            baseline_v: p.v,
            t_history: Vec::new(),
            c_history: Vec::new(),
            v_history: Vec::new(),
            label_history: Vec::new(),
            critical_moments: Vec::new(),
        })
        .collect();

    let mut block_results: Vec<BlockResult> = Vec::with_capacity(blocks.len());
    let mut cumulative_shadow_boost = 0.0;

    for block in blocks {
        let modifiers = compute_modifiers(&block.situation_ids);
        let effective_shadow_boost = modifiers.shadow_trigger_boost + cumulative_shadow_boost;
        let modified: Vec<EngineCharacter> = if modifiers.weight_amplifications.is_empty() {
            characters.to_vec()
        } else {
            apply_weight_amplifications(characters, &modifiers)
        };
        let base_t = scales.t * modifiers.t_scale_modifier;
        let base_c = scales.c * modifiers.c_scale_modifier;
        let base_v = scales.v * modifiers.v_scale_modifier;
        let dampen = MIN_V_DAMPEN.max(scales.v_dampen - effective_shadow_boost);

        let mut pairs = Vec::with_capacity(n * (n - 1) / 2);
        for i in 0..n {
            for j in (i + 1)..n {
                let res = compute_pair_resonance(&modified[i], &modified[j], &block.situation_ids);
                let scores = compute_pair_scores(
                    &modified[i],
                    &modified[j],
                    Scales { t: base_t * res.t, c: base_c * res.c, v: base_v * res.v, v_dampen: dampen },
                );
                pairs.push(ScoredPair { scores, resonance: res });
            }
        }

        let previous: Vec<&PairScores> = match block_results.last() {
            Some(br) => br.pair_scores.iter().map(|p| &p.scores).collect(),
            None => baseline.pairs.iter().collect(),
        };
        let activated = detect_shadow_activations(&pairs, &previous);
        let moments = detect_critical_moments(block, &pairs, &previous, &activated, &pair_states);

        for ps in &mut pair_states {
            if let Some(cur) = pairs.iter().find(|p| pair_key(&p.scores.a, &p.scores.b) == ps.pair_key) {
                ps.t_history.push(cur.scores.t);
                ps.c_history.push(cur.scores.c);
                ps.v_history.push(cur.scores.v);
                ps.label_history.push(cur.scores.label.label.to_string());
                ps.critical_moments.extend(moments.iter().filter(|m| m.pair_key == ps.pair_key).cloned());
            }
        }

        if !activated.is_empty() {
            cumulative_shadow_boost += SHADOW_CARRY_PER_ACTIVATION * activated.len() as f64;
        }

        block_results.push(BlockResult {
            block_id: block.block_id.clone(),
            block_name: block.name.clone(),
            situation_ids: block.situation_ids.clone(),
            modifiers,
            pair_scores: pairs,
            activated_shadows: activated,
            critical_moments: moments,
        });
    }

    ChainState { pair_states, block_results }
}
