//! The 68 behavioral primitives catalog, bundled at compile time.
//!
//! Source of truth: `Lapis/Products/Archetypal-Intelligence/Documentation/Primitive-Element-Catalog.md`.
//! Mirror file in-repo: `src-tauri/data/primitives.json`.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const PRIMITIVES_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/data/primitives.json"));

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Primitive {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
}

#[derive(Debug, Deserialize)]
struct Catalog {
    #[allow(dead_code)]
    version: i32,
    #[allow(dead_code)]
    source: String,
    primitives: Vec<Primitive>,
}

static CATALOG: OnceLock<Vec<Primitive>> = OnceLock::new();

fn load() -> &'static Vec<Primitive> {
    CATALOG.get_or_init(|| {
        let catalog: Catalog = serde_json::from_str(PRIMITIVES_JSON)
            .expect("Failed to parse primitives.json — check data/primitives.json for syntax errors");
        catalog.primitives
    })
}

pub fn all() -> &'static [Primitive] {
    load()
}

pub fn by_id(id: &str) -> Option<&'static Primitive> {
    load().iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn loads_catalog() {
        let primitives = all();
        assert!(!primitives.is_empty(), "catalog must not be empty");
    }

    #[test]
    fn ids_are_unique() {
        let primitives = all();
        let mut seen = HashSet::new();
        for p in primitives {
            assert!(seen.insert(&p.id), "duplicate primitive id: {}", p.id);
        }
    }

    #[test]
    fn categories_are_known() {
        let known = [
            "behavioral",
            "cognitive",
            "emotional",
            "coping",
            "values",
            "growth_shadow",
            "relational",
        ];
        for p in all() {
            assert!(
                known.contains(&p.category.as_str()),
                "unknown category '{}' on primitive {}",
                p.category,
                p.id
            );
        }
    }

    #[test]
    fn by_id_roundtrip() {
        let first = all().first().expect("catalog has at least one primitive");
        let found = by_id(&first.id).expect("by_id should find a known primitive");
        assert_eq!(found.id, first.id);
        assert!(by_id("__nonexistent__").is_none());
    }

    #[test]
    fn expected_count() {
        // Catalog is living — tolerate growth, but assert a floor so we catch truncation.
        let n = all().len();
        assert!(n >= 60, "expected at least 60 primitives, got {}", n);
    }
}
