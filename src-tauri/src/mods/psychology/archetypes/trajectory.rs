//! Relationship trajectory over a chain (port of archetypes-core
//! `relationships/trajectory.py`): deepening, fracturing, oscillating, stable,
//! transforming.

use super::chain::{ChainState, CriticalMoment, PairState};
use super::py_sum;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArcType {
    Deepening,
    Fracturing,
    Oscillating,
    Stable,
    Transforming,
}

impl ArcType {
    pub fn as_str(self) -> &'static str {
        match self {
            ArcType::Deepening => "deepening",
            ArcType::Fracturing => "fracturing",
            ArcType::Oscillating => "oscillating",
            ArcType::Stable => "stable",
            ArcType::Transforming => "transforming",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Tcv {
    pub t: f64,
    pub c: f64,
    pub v: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrajectoryArc {
    pub pair_key: String,
    pub arc_type: ArcType,
    pub description: String,
    /// 0–1, how clearly the numbers support the call.
    pub confidence: f64,
    pub key_moments: Vec<CriticalMoment>,
    pub before: Tcv,
    pub after: Tcv,
    pub net_shift: Tcv,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChainSummary {
    /// In cast pair order.
    pub pair_trajectories: Vec<TrajectoryArc>,
    /// Block with the largest summed critical-moment magnitude ("" if none).
    pub critical_block: String,
    /// Pair with the largest total net shift ("" if none).
    pub critical_pair: String,
    pub party_trajectory: String,
}

fn monotonic_increasing(values: &[f64]) -> bool {
    if values.len() < 2 {
        return false;
    }
    let n = (1..values.len()).filter(|&i| values[i] > values[i - 1] - 0.02).count();
    n as f64 >= values.len() as f64 * 0.6
}

fn monotonic_decreasing(values: &[f64]) -> bool {
    if values.len() < 2 {
        return false;
    }
    let n = (1..values.len()).filter(|&i| values[i] < values[i - 1] + 0.02).count();
    n as f64 >= values.len() as f64 * 0.6
}

fn max_swing(values: &[f64]) -> f64 {
    (1..values.len()).map(|i| (values[i] - values[i - 1]).abs()).fold(0.0, f64::max)
}

pub fn classify_trajectory(ps: &PairState) -> TrajectoryArc {
    let (th, ch, vh, labels) = (&ps.t_history, &ps.c_history, &ps.v_history, &ps.label_history);
    let before = Tcv { t: ps.baseline_t, c: ps.baseline_c, v: ps.baseline_v };
    let (net_t, net_c, net_v) = (ps.net_t_shift(), ps.net_c_shift(), ps.net_v_shift());
    let net = Tcv { t: net_t, c: net_c, v: net_v };
    let (a, b) = (&ps.char_a_name, &ps.char_b_name);
    let arc = |arc_type, description: String, confidence| TrajectoryArc {
        pair_key: ps.pair_key.clone(),
        arc_type,
        description,
        confidence,
        key_moments: ps.critical_moments.clone(),
        before,
        after: match (th.last(), ch.last(), vh.last()) {
            (Some(&t), Some(&c), Some(&v)) => Tcv { t, c, v },
            _ => before,
        },
        net_shift: net,
    };

    if th.is_empty() {
        return TrajectoryArc {
            key_moments: Vec::new(),
            ..arc(ArcType::Stable, "No blocks processed — relationship unchanged.".into(), 1.0)
        };
    }

    let label_changed = labels.first() != labels.last();
    let t_swing = max_swing(th);
    let c_swing = max_swing(ch);
    let all_small = (1..th.len()).all(|i| {
        (th[i] - th[i - 1]).abs() < 0.05 && (ch[i] - ch[i - 1]).abs() < 0.05 && (vh[i] - vh[i - 1]).abs() < 0.05
    });

    if all_small && net_t.abs() < 0.05 && net_c.abs() < 0.05 && net_v.abs() < 0.05 {
        return arc(
            ArcType::Stable,
            format!("{a} and {b}'s relationship held steady throughout — neither pressure nor opportunity shifted their dynamic."),
            0.9,
        );
    }
    if label_changed {
        return arc(
            ArcType::Transforming,
            format!(
                "{a} and {b} transformed from '{}' to '{}' — a fundamental shift in their dynamic.",
                labels[0],
                labels[labels.len() - 1]
            ),
            0.85,
        );
    }
    if (t_swing > 0.12 || c_swing > 0.12) && !monotonic_increasing(th) && !monotonic_decreasing(th) {
        return arc(
            ArcType::Oscillating,
            format!("{a} and {b} oscillated — their relationship swung between states without settling."),
            0.7,
        );
    }
    if net_c > 0.10 && net_t <= 0.05 {
        return arc(
            ArcType::Deepening,
            format!("{a} and {b} deepened their bond — complementarity grew as pressures revealed shared ground."),
            0.9_f64.min(0.5 + net_c.abs()),
        );
    }
    if net_t > 0.10 && (net_c < -0.05 || net_v > 0.05) {
        return arc(
            ArcType::Fracturing,
            format!("{a} and {b} fractured under pressure — tension grew while their connection eroded."),
            0.9_f64.min(0.5 + net_t.abs()),
        );
    }

    let dominant = net_t.abs().max(net_c.abs()).max(net_v.abs());
    let (arc_type, desc) = if net_c.abs() == dominant && net_c > 0.0 {
        (ArcType::Deepening, format!("{a} and {b} gradually deepened their connection through shared pressure."))
    } else if net_t.abs() == dominant && net_t > 0.0 {
        (ArcType::Fracturing, format!("{a} and {b} drifted apart as tension accumulated."))
    } else {
        (
            ArcType::Stable,
            format!("{a} and {b}'s relationship shifted subtly but maintained its essential character."),
        )
    };
    arc(arc_type, desc, 0.5)
}

pub fn summarize_chain(cs: &ChainState) -> ChainSummary {
    let pair_trajectories: Vec<TrajectoryArc> = cs.pair_states.iter().map(classify_trajectory).collect();

    let mut critical_block = String::new();
    let mut max_block = 0.0;
    for br in &cs.block_results {
        let d = py_sum(br.critical_moments.iter().map(|m| m.magnitude));
        if d > max_block {
            max_block = d;
            critical_block = br.block_id.clone();
        }
    }

    let mut critical_pair = String::new();
    let mut max_pair = 0.0;
    for ps in &cs.pair_states {
        let s = ps.net_t_shift().abs() + ps.net_c_shift().abs() + ps.net_v_shift().abs();
        if s > max_pair {
            max_pair = s;
            critical_pair = ps.pair_key.clone();
        }
    }

    // Counts in first-seen order; Python's max() keeps the first on ties.
    let mut counts: Vec<(ArcType, usize)> = Vec::new();
    for t in &pair_trajectories {
        match counts.iter_mut().find(|(k, _)| *k == t.arc_type) {
            Some((_, n)) => *n += 1,
            None => counts.push((t.arc_type, 1)),
        }
    }
    let mut dominant = ArcType::Stable;
    let mut best = 0usize;
    for &(k, n) in &counts {
        if n > best {
            best = n;
            dominant = k;
        }
    }
    let stable_n = counts.iter().find(|(k, _)| *k == ArcType::Stable).map(|&(_, n)| n).unwrap_or(0);
    let stable_all = stable_n == pair_trajectories.len();

    let party_trajectory = match dominant {
        ArcType::Stable if stable_all => "The party weathered all pressures without significant relationship shifts.",
        ArcType::Deepening => "The party emerged closer — shared pressures forged stronger bonds across multiple pairs.",
        ArcType::Fracturing => "The pressures took their toll — the party's internal tensions widened into fractures.",
        ArcType::Transforming => "The party was fundamentally transformed — key relationships changed their essential character.",
        ArcType::Oscillating => "The party's relationships swung wildly — pressures created instability without resolution.",
        _ => "The party experienced a mix of deepening, fracturing, and shifting dynamics.",
    }
    .to_string();

    ChainSummary { pair_trajectories, critical_block, critical_pair, party_trajectory }
}
