//! Party analysis (port of `archetypes/core/engine/party.py`).
//!
//! `_apply_situation_modifiers` is deliberately not ported: it crashes in both
//! Python copies (SCENE-ENGINE §1 item 1). Situations go through `pressure` + `chain`.

use super::tcv::{compute_pair_scores, PairScores, Scales};
use super::{py_sum, r3, EngineCharacter};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PairLabel {
    pub label: &'static str,
    pub description: &'static str,
    pub icon: &'static str,
}

const fn lbl(label: &'static str, description: &'static str, icon: &'static str) -> PairLabel {
    PairLabel { label, description, icon }
}

/// Qualitative label for a pair from its T/C/V. High is > 0.5; "some" is > 0.3.
pub fn classify_pair(t: f64, c: f64, v: f64) -> PairLabel {
    let (high_t, high_c, high_v) = (t > 0.5, c > 0.5, v > 0.5);
    if high_v {
        return lbl("Unpredictable", "Shadow dynamics dominate — depends entirely on triggers", "lightning");
    }
    if high_t && high_c {
        return lbl("Explosive but rewarding", "Deep friction AND deep synergy — the richest roleplay ground", "fire");
    }
    if high_t {
        return lbl("Straight conflict", "Fundamental opposition with little to bridge the gap", "swords");
    }
    if high_c {
        return lbl("Reliable partnership", "Strong mutual support, covers each other's gaps", "handshake");
    }
    if t > 0.3 && c > 0.3 {
        return lbl("Interesting tension", "Enough friction to spark, enough synergy to sustain", "spark");
    }
    if t > 0.3 {
        return lbl("Simmering friction", "Underlying disagreement that could escalate", "heat");
    }
    if c > 0.3 {
        return lbl("Quiet synergy", "Complementary strengths without much dramatic charge", "link");
    }
    lbl("Little dynamic charge", "Neutral — their primitives rarely interact", "neutral")
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Aggregates {
    pub mean_t: f64,
    pub mean_c: f64,
    pub mean_v: f64,
    pub party_charge: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Highlight {
    /// "A + B" by name, as in Python.
    pub pair: String,
    pub a: String,
    pub b: String,
    /// The value(s) the highlight was picked on.
    pub t: Option<f64>,
    pub c: Option<f64>,
    pub v: Option<f64>,
    pub total: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Highlights {
    pub most_explosive: Highlight,
    pub most_synergistic: Highlight,
    pub most_volatile: Highlight,
    pub most_charged: Highlight,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PartyMatrix {
    pub pairs: Vec<PairScores>,
    /// None for fewer than two characters.
    pub aggregates: Option<Aggregates>,
    pub highlights: Option<Highlights>,
    pub scales: Scales,
}

impl serde::Serialize for Scales {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("Scales", 4)?;
        st.serialize_field("t_scale", &self.t)?;
        st.serialize_field("c_scale", &self.c)?;
        st.serialize_field("v_scale", &self.v)?;
        st.serialize_field("v_dampen", &self.v_dampen)?;
        st.end()
    }
}

/// First pair with the maximum key (Python `max` keeps the first on ties).
fn first_max<'a>(pairs: &'a [PairScores], key: impl Fn(&PairScores) -> f64) -> &'a PairScores {
    let mut best = &pairs[0];
    let mut best_k = key(best);
    for p in &pairs[1..] {
        let k = key(p);
        if k > best_k {
            best = p;
            best_k = k;
        }
    }
    best
}

fn highlight(p: &PairScores) -> Highlight {
    Highlight {
        pair: format!("{} + {}", p.a_name, p.b_name),
        a: p.a.clone(),
        b: p.b.clone(),
        t: None,
        c: None,
        v: None,
        total: None,
    }
}

/// All pairwise T/C/V scores (i < j, in cast order), aggregates and highlights.
pub fn compute_party_matrix(characters: &[EngineCharacter], scales: Scales) -> PartyMatrix {
    let n = characters.len();
    let mut pairs = Vec::with_capacity(n * n.saturating_sub(1) / 2);
    for i in 0..n {
        for j in (i + 1)..n {
            pairs.push(compute_pair_scores(&characters[i], &characters[j], scales));
        }
    }
    if pairs.is_empty() {
        return PartyMatrix { pairs, aggregates: None, highlights: None, scales };
    }
    let len = pairs.len() as f64;
    let mean_t = r3(py_sum(pairs.iter().map(|p| p.t)) / len);
    let mean_c = r3(py_sum(pairs.iter().map(|p| p.c)) / len);
    let mean_v = r3(py_sum(pairs.iter().map(|p| p.v)) / len);

    let explosive = first_max(&pairs, |p| p.t + p.c);
    let synergistic = first_max(&pairs, |p| p.c);
    let volatile = first_max(&pairs, |p| p.v);
    let charged = first_max(&pairs, |p| p.t + p.c + p.v);

    let highlights = Highlights {
        most_explosive: Highlight { t: Some(explosive.t), c: Some(explosive.c), ..highlight(explosive) },
        most_synergistic: Highlight { c: Some(synergistic.c), ..highlight(synergistic) },
        most_volatile: Highlight { v: Some(volatile.v), ..highlight(volatile) },
        most_charged: Highlight { total: Some(r3(charged.t + charged.c + charged.v)), ..highlight(charged) },
    };

    PartyMatrix {
        aggregates: Some(Aggregates {
            mean_t,
            mean_c,
            mean_v,
            party_charge: r3((mean_t + mean_c + mean_v) / 3.0),
        }),
        highlights: Some(highlights),
        pairs,
        scales,
    }
}
