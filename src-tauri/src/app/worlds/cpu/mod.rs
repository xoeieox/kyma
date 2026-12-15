//! Worlds half: the CPU layer that works out structure (graph, resonance,
//! entity matching, enrichment, propagation) before any model call.

pub mod context;
pub mod digestion;
pub mod enrichment;
pub mod entities;
pub mod graph;
pub mod positioning;
pub mod primitives_retrieval;
pub mod primitives_scoring;
pub mod propagation;
pub mod resonance;

use std::collections::HashSet;

pub fn stopwords() -> HashSet<&'static str> {
    [
        "a", "an", "the", "and", "or", "but", "in", "on", "at", "to", "for", "of", "with",
        "by", "from", "is", "are", "was", "were", "be", "been", "being", "have", "has", "had",
        "do", "does", "did", "will", "would", "could", "should", "may", "might", "shall",
        "can", "that", "this", "these", "those", "it", "its", "they", "them", "their",
        "he", "she", "him", "her", "his", "we", "us", "our", "you", "your", "not", "no",
        "all", "each", "every", "both", "few", "more", "most", "some", "any", "who", "what",
        "which", "when", "where", "how", "than", "then", "into", "over", "about", "up",
        "out", "if", "as", "so", "just", "also", "very", "too", "much", "many",
    ].into_iter().collect()
}
