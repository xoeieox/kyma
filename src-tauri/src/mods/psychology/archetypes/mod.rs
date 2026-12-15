//! Archetypal Intelligence: the archetypes pack and the pure-CPU engine.
//!
//! Pack: `data/archetypes/` (Apache-2.0, see LICENSE and NOTICE there), compiled by
//! `scripts/archetypes/compile_pack.py` from archetypes-core's 88-primitive catalog
//! (scoring, D-042) and the Archetypal Intelligence YAML cards (bodies, situations).
//!
//! Engine: a port of `archetypes/core/engine/{tcv,party,pressure,chain}.py` from the
//! local Archetypal Intelligence copy and `relationships/trajectory.py` from
//! archetypes-core. Pinned to Python goldens in `testdata/goldens.json` (3 decimals).
//! Design: SCENE-ENGINE r4 §2.
//!
//! This is separate from the older `primitives` module (68-primitive catalog used by
//! creation prompts), which is untouched.

pub mod chain;
pub mod party;
pub mod perception;
pub mod pressure;
pub mod tcv;
pub mod trajectory;

#[cfg(test)]
mod goldens;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

const PACK_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/archetypes/pack.json"));
const SAMPLE_CAST_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/archetypes/sample-cast.json"));

/// Fallback when a shadow names a primitive the catalog lacks (Python default).
pub const DEFAULT_SHADOW_VOLATILITY: f64 = 0.3;

// ---------------------------------------------------------------------------
// Pack
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Primitive {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub tension_with: Vec<String>,
    pub complementary_with: Vec<String>,
    pub shadow_volatility: f64,
    /// "card" when a full card body ships in `bodies.json`, else "scoring-only".
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PressureTarget {
    pub primitive_id: String,
    pub activation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Situation {
    pub id: String,
    pub name: String,
    pub category: String,
    pub essence: String,
    pub psychological_pressure: String,
    pub shadow_trigger: String,
    #[serde(default)]
    pub observable_markers: Vec<String>,
    pub pressure_targets: Vec<PressureTarget>,
    pub shadow_activators: Vec<String>,
    pub intensity: String,
    pub escalation_pattern: String,
    #[serde(default)]
    pub complementary_situations: Vec<String>,
    #[serde(default)]
    pub tension_situations: Vec<String>,
    #[serde(default)]
    pub agent_prompt_fragment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Block {
    pub block_id: String,
    pub name: String,
    pub situation_ids: Vec<String>,
    pub narrative_seed: String,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize)]
struct TextureRow {
    a: String,
    b: String,
    text: String,
}

#[derive(Debug, Deserialize)]
struct Textures {
    tension: Vec<TextureRow>,
    complement: Vec<TextureRow>,
}

#[derive(Debug, Deserialize)]
struct PackFile {
    catalog_hash: String,
    scoring_only: Vec<String>,
    warnings: Vec<String>,
    primitives: Vec<Primitive>,
    situations: Vec<Situation>,
    blocks: Vec<Block>,
    textures: Textures,
}

/// The loaded archetypes pack, indexed for the engine.
pub struct Pack {
    pub catalog_hash: String,
    pub scoring_only: Vec<String>,
    pub warnings: Vec<String>,
    pub primitives: Vec<Primitive>,
    pub situations: Vec<Situation>,
    /// In the source order (the Python `SCENARIO_BLOCKS` order).
    pub blocks: Vec<Block>,
    prim_index: HashMap<String, usize>,
    sit_index: HashMap<String, usize>,
    block_index: HashMap<String, usize>,
    tension_textures: HashMap<(String, String), String>,
    complement_textures: HashMap<(String, String), String>,
}

impl Pack {
    fn from_json(json: &str) -> Result<Self, String> {
        let f: PackFile = serde_json::from_str(json).map_err(|e| format!("archetypes pack: {e}"))?;
        let prim_index = f.primitives.iter().enumerate().map(|(i, p)| (p.id.clone(), i)).collect();
        let sit_index = f.situations.iter().enumerate().map(|(i, s)| (s.id.clone(), i)).collect();
        let block_index = f.blocks.iter().enumerate().map(|(i, b)| (b.block_id.clone(), i)).collect();
        let key = |r: &TextureRow| (r.a.clone(), r.b.clone());
        Ok(Pack {
            catalog_hash: f.catalog_hash,
            scoring_only: f.scoring_only,
            warnings: f.warnings,
            prim_index,
            sit_index,
            block_index,
            tension_textures: f.textures.tension.iter().map(|r| (key(r), r.text.clone())).collect(),
            complement_textures: f.textures.complement.iter().map(|r| (key(r), r.text.clone())).collect(),
            primitives: f.primitives,
            situations: f.situations,
            blocks: f.blocks,
        })
    }

    pub fn primitive(&self, id: &str) -> Option<&Primitive> {
        self.prim_index.get(id).map(|&i| &self.primitives[i])
    }

    pub fn situation(&self, id: &str) -> Option<&Situation> {
        self.sit_index.get(id).map(|&i| &self.situations[i])
    }

    pub fn block(&self, id: &str) -> Option<&Block> {
        self.block_index.get(id).map(|&i| &self.blocks[i])
    }

    /// Texture phrase for a primitive pair, keyed by sorted category pair.
    /// Empty when either category is unknown (as in Python).
    pub fn texture(&self, a: &str, b: &str, axis: Axis) -> &str {
        let cat = |id: &str| self.primitive(id).map(|p| p.category.as_str()).unwrap_or("unknown");
        let (ca, cb) = (cat(a), cat(b));
        let k = if ca <= cb { (ca.to_string(), cb.to_string()) } else { (cb.to_string(), ca.to_string()) };
        let table = match axis {
            Axis::Tension => &self.tension_textures,
            Axis::Complement => &self.complement_textures,
        };
        table.get(&k).map(|s| s.as_str()).unwrap_or("")
    }

    pub(crate) fn tension_with(&self, id: &str) -> &[String] {
        self.primitive(id).map(|p| p.tension_with.as_slice()).unwrap_or(&[])
    }

    pub(crate) fn complementary_with(&self, id: &str) -> &[String] {
        self.primitive(id).map(|p| p.complementary_with.as_slice()).unwrap_or(&[])
    }

    pub(crate) fn shadow_volatility(&self, id: &str) -> f64 {
        self.primitive(id).map(|p| p.shadow_volatility).unwrap_or(DEFAULT_SHADOW_VOLATILITY)
    }

    /// Bidirectional tension check.
    pub fn is_tension(&self, a: &str, b: &str) -> bool {
        self.tension_with(a).iter().any(|x| x == b) || self.tension_with(b).iter().any(|x| x == a)
    }

    /// Bidirectional complement check.
    pub fn is_complementary(&self, a: &str, b: &str) -> bool {
        self.complementary_with(a).iter().any(|x| x == b) || self.complementary_with(b).iter().any(|x| x == a)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Tension,
    Complement,
}

static PACK: OnceLock<Pack> = OnceLock::new();

/// The bundled archetypes pack.
pub fn pack() -> &'static Pack {
    PACK.get_or_init(|| Pack::from_json(PACK_JSON).expect("bundled data/archetypes/pack.json must parse"))
}

// ---------------------------------------------------------------------------
// Characters as the engine sees them (a reading's weights)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Weighted {
    pub primitive_id: String,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineCharacter {
    pub id: String,
    pub name: String,
    pub primary: Vec<Weighted>,
    #[serde(default)]
    pub shadow: Vec<Weighted>,
}

#[derive(Debug, Deserialize)]
struct CastFile {
    characters: Vec<CastCard>,
}

#[derive(Debug, Deserialize)]
struct CastCard {
    character_id: String,
    character_name: String,
    primitive_composition: CastComposition,
}

#[derive(Debug, Deserialize)]
struct CastComposition {
    primary: Vec<Weighted>,
    #[serde(default)]
    shadow: Vec<Weighted>,
}

static SAMPLE_CAST: OnceLock<Vec<EngineCharacter>> = OnceLock::new();

/// The 15 archetype canonicals (D-047) as engine characters, in file order.
/// Full cards (manifestations, synthesis, flavor) are in `data/archetypes/sample-cast.json`.
pub fn sample_cast() -> &'static [EngineCharacter] {
    SAMPLE_CAST.get_or_init(|| {
        let f: CastFile = serde_json::from_str(SAMPLE_CAST_JSON).expect("bundled sample-cast.json must parse");
        f.characters
            .into_iter()
            .map(|c| EngineCharacter {
                id: c.character_id,
                name: c.character_name,
                primary: c.primitive_composition.primary,
                shadow: c.primitive_composition.shadow,
            })
            .collect()
    })
}

// ---------------------------------------------------------------------------
// Rounding that matches Python's round(x, n)
// ---------------------------------------------------------------------------

/// Python `round(x, n)`: correctly rounded on the exact binary value, ties to even.
/// Rust's `{:.n}` formatting has the same semantics, so go through it.
pub(crate) fn round_to(x: f64, places: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    format!("{:.*}", places, x).parse().unwrap_or(x)
}

/// Python's built-in `sum()` over floats. Since 3.12 it uses Neumaier compensated
/// summation, so a plain `+` fold can differ in the last bit and flip a rounding.
pub(crate) fn py_sum(values: impl IntoIterator<Item = f64>) -> f64 {
    let (mut total, mut comp) = (0.0_f64, 0.0_f64);
    for x in values {
        let t = total + x;
        if total.abs() >= x.abs() {
            comp += (total - t) + x;
        } else {
            comp += (x - t) + total;
        }
        total = t;
    }
    if comp != 0.0 && comp.is_finite() {
        total += comp;
    }
    total
}

pub(crate) fn r3(x: f64) -> f64 {
    round_to(x, 3)
}

pub(crate) fn r4(x: f64) -> f64 {
    round_to(x, 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_loads_with_expected_counts() {
        let p = pack();
        assert_eq!(p.primitives.len(), 88);
        assert_eq!(p.situations.len(), 43);
        assert_eq!(p.blocks.len(), 14);
        assert_eq!(p.scoring_only.len(), 8);
        assert_eq!(p.catalog_hash.len(), 64);
        assert_eq!(p.primitives.iter().filter(|x| x.body == "scoring-only").count(), 8);
    }

    #[test]
    fn every_block_situation_resolves() {
        let p = pack();
        for b in &p.blocks {
            for s in &b.situation_ids {
                assert!(p.situation(s).is_some(), "{} -> {}", b.block_id, s);
            }
        }
    }

    #[test]
    fn dangling_ids_are_warned_not_shipped() {
        let p = pack();
        for id in ["scattered-attention", "predatory-behavior", "decisive-logic", "empathy", "trust"] {
            assert!(p.primitive(id).is_none());
            assert!(p.warnings.iter().any(|w| w.contains(id)), "no warning for {id}");
        }
    }

    #[test]
    fn sample_cast_is_fifteen_canonicals_on_the_catalog() {
        let cast = sample_cast();
        assert_eq!(cast.len(), 15);
        let p = pack();
        for c in cast {
            assert!(c.id.ends_with("-canonical") || c.id.ends_with("-personified"), "{}", c.id);
            for w in c.primary.iter().chain(c.shadow.iter()) {
                assert!(p.primitive(&w.primitive_id).is_some(), "{} {}", c.id, w.primitive_id);
            }
        }
    }

    #[test]
    fn textures_are_symmetric() {
        let p = pack();
        assert_eq!(p.texture("analytical-detachment", "connection-seeking", Axis::Tension),
                   p.texture("connection-seeking", "analytical-detachment", Axis::Tension));
        assert_eq!(p.texture("nope", "connection-seeking", Axis::Tension), "");
    }

    #[test]
    fn python_sum_is_compensated() {
        // Python 3.13: sum([0.1] * 10) == 1.0, a plain fold gives 0.9999999999999999.
        assert_eq!(py_sum(std::iter::repeat(0.1).take(10)), 1.0);
    }

    #[test]
    fn python_rounding() {
        assert_eq!(r3(0.1235), 0.123); // 0.1235 is below the tie in binary
        assert_eq!(r3(0.2675), 0.268); // binary 0.26750000000000001554
        assert_eq!(r3(2.5e-4), 0.0);
        assert_eq!(r4(0.06249999), 0.0625);
    }
}
