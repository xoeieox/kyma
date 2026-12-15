//! Behavioral-record scoring: running affinity totals over primitive IDs.
//!
//! Scoring is purely additive (weighted deltas per scenario answer). No normalization —
//! we want the raw magnitudes to surface "dominant" primitives clearly.

use crate::primitives::{self, Primitive};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Running affinity vector for a character in progress.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BehavioralRecord {
    /// Keyed by primitive id (snake_case). Scores are cumulative — may be negative.
    pub affinities: HashMap<String, f64>,
    /// Number of scenarios answered so far.
    #[serde(default)]
    pub answered_count: i32,
}

impl BehavioralRecord {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add weighted deltas for each primitive id. Unknown ids are silently dropped —
    /// the LLM occasionally hallucinates primitive names, and we'd rather lose a weight
    /// than poison the record with noise.
    pub fn apply_deltas(&mut self, deltas: &HashMap<String, f64>) {
        for (id, delta) in deltas {
            if primitives::by_id(id).is_none() {
                continue;
            }
            *self.affinities.entry(id.clone()).or_insert(0.0) += *delta;
        }
        self.answered_count += 1;
    }

    /// Top-N primitives by affinity score, highest first. Ties broken by id for stability.
    pub fn dominant_primitives(&self, top_n: usize) -> Vec<&'static Primitive> {
        let mut scored: Vec<(&String, &f64)> = self
            .affinities
            .iter()
            .filter(|(_, v)| **v > 0.0)
            .collect();
        scored.sort_by(|a, b| {
            b.1.partial_cmp(a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(b.0))
        });
        scored
            .into_iter()
            .take(top_n)
            .filter_map(|(id, _)| primitives::by_id(id))
            .collect()
    }

    /// Short LLM-context line: "Leaning: risk_taking (2.4), charismatic_leadership (1.8) ..."
    pub fn affinity_summary(&self) -> String {
        let dominant = self.dominant_primitives(5);
        if dominant.is_empty() {
            return "No dominant affinities yet.".to_string();
        }
        let parts: Vec<String> = dominant
            .iter()
            .map(|p| {
                let score = self.affinities.get(&p.id).copied().unwrap_or(0.0);
                format!("{} ({:.1})", p.name, score)
            })
            .collect();
        format!("Leaning: {}", parts.join(", "))
    }

    /// Longer narrative form for the reveal screen and system prompt. Includes name + description
    /// for each dominant primitive so the LLM has enough grounding to shape questions.
    pub fn skeleton_description(&self, top_n: usize) -> String {
        let dominant = self.dominant_primitives(top_n);
        if dominant.is_empty() {
            return "The character's skeleton is still forming — no strong affinities yet.".to_string();
        }
        let blocks: Vec<String> = dominant
            .iter()
            .map(|p| format!("- **{}**: {}", p.name, p.description))
            .collect();
        blocks.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(pairs: &[(&str, f64)]) -> HashMap<String, f64> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn apply_deltas_accumulates() {
        let mut rec = BehavioralRecord::new();
        rec.apply_deltas(&d(&[("risk_taking", 1.0), ("humility", 0.5)]));
        rec.apply_deltas(&d(&[("risk_taking", 0.5), ("rage_response", 0.8)]));
        assert_eq!(rec.answered_count, 2);
        assert!((rec.affinities["risk_taking"] - 1.5).abs() < 1e-9);
        assert!((rec.affinities["humility"] - 0.5).abs() < 1e-9);
        assert!((rec.affinities["rage_response"] - 0.8).abs() < 1e-9);
    }

    #[test]
    fn unknown_ids_dropped_silently() {
        let mut rec = BehavioralRecord::new();
        rec.apply_deltas(&d(&[("risk_taking", 1.0), ("made_up_primitive", 9.0)]));
        assert_eq!(rec.affinities.len(), 1);
        assert!(rec.affinities.contains_key("risk_taking"));
        assert!(!rec.affinities.contains_key("made_up_primitive"));
    }

    #[test]
    fn negative_deltas_work() {
        let mut rec = BehavioralRecord::new();
        rec.apply_deltas(&d(&[("risk_taking", 1.0)]));
        rec.apply_deltas(&d(&[("risk_taking", -0.6)]));
        assert!((rec.affinities["risk_taking"] - 0.4).abs() < 1e-9);
    }

    #[test]
    fn dominant_primitives_sorted_desc() {
        let mut rec = BehavioralRecord::new();
        rec.apply_deltas(&d(&[
            ("risk_taking", 1.0),
            ("humility", 2.5),
            ("rage_response", 1.8),
            ("pride", -0.4),
        ]));
        let top = rec.dominant_primitives(3);
        assert_eq!(top.len(), 3);
        assert_eq!(top[0].id, "humility");
        assert_eq!(top[1].id, "rage_response");
        assert_eq!(top[2].id, "risk_taking");
    }

    #[test]
    fn dominant_excludes_zero_and_negative() {
        let mut rec = BehavioralRecord::new();
        rec.apply_deltas(&d(&[("humility", 1.0), ("pride", -0.5), ("envy", 0.0)]));
        let top = rec.dominant_primitives(10);
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].id, "humility");
    }

    #[test]
    fn affinity_summary_empty_when_no_data() {
        let rec = BehavioralRecord::new();
        assert!(rec.affinity_summary().contains("No dominant"));
    }

    #[test]
    fn affinity_summary_lists_dominant() {
        let mut rec = BehavioralRecord::new();
        rec.apply_deltas(&d(&[("risk_taking", 2.0), ("humility", 1.0)]));
        let s = rec.affinity_summary();
        assert!(s.starts_with("Leaning:"));
        assert!(s.contains("Risk-Taking"));
        assert!(s.contains("Humility"));
    }

    #[test]
    fn skeleton_description_includes_name_and_description() {
        let mut rec = BehavioralRecord::new();
        rec.apply_deltas(&d(&[("risk_taking", 1.0)]));
        let s = rec.skeleton_description(3);
        assert!(s.contains("Risk-Taking"));
        assert!(s.contains("danger"), "should include full description");
    }
}
