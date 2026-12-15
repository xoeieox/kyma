use crate::models::WorldPrimitive;

/// Cosine similarity between two equal-length vectors. Returns 0.0 if either is
/// degenerate (zero-norm) or if dimensions don't match — callers can treat that
/// as "no signal."
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        return 0.0;
    }
    dot / (na.sqrt() * nb.sqrt())
}

/// Return the top-k primitives by cosine similarity to the query embedding.
/// Primitives without an embedding are skipped. Stable order: highest similarity first.
pub fn top_k_primitives<'a>(
    query: &[f32],
    primitives: &'a [WorldPrimitive],
    k: usize,
) -> Vec<&'a WorldPrimitive> {
    if k == 0 || primitives.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(&WorldPrimitive, f32)> = primitives.iter()
        .filter_map(|p| p.embedding.as_ref().map(|e| (p, cosine(query, e))))
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().take(k).map(|(p, _)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(id: &str, embedding: Vec<f32>) -> WorldPrimitive {
        WorldPrimitive {
            id: id.to_string(),
            name: id.to_string(),
            body: format!("body for {}", id),
            layer: "tonal".to_string(),
            source: "seed_derived".to_string(),
            source_seed_hash: None,
            status: "accepted".to_string(),
            embedding: Some(embedding),
            created_at: "x".to_string(),
            updated_at: "x".to_string(),
        }
    }

    #[test]
    fn cosine_identity() {
        let v = vec![1.0, 2.0, 3.0];
        assert!((cosine(&v, &v) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn cosine_orthogonal() {
        let a = vec![1.0, 0.0];
        let b = vec![0.0, 1.0];
        assert!((cosine(&a, &b)).abs() < 1e-6);
    }

    #[test]
    fn cosine_mismatched_or_empty() {
        assert_eq!(cosine(&[], &[]), 0.0);
        assert_eq!(cosine(&[1.0, 2.0], &[1.0]), 0.0);
        assert_eq!(cosine(&[0.0, 0.0], &[1.0, 1.0]), 0.0);
    }

    #[test]
    fn top_k_orders_by_similarity() {
        let query = vec![1.0, 0.0, 0.0];
        let primitives = vec![
            p("orthogonal", vec![0.0, 1.0, 0.0]),
            p("aligned", vec![1.0, 0.0, 0.0]),
            p("partial", vec![0.7, 0.7, 0.0]),
        ];
        let top = top_k_primitives(&query, &primitives, 2);
        assert_eq!(top.len(), 2);
        assert_eq!(top[0].id, "aligned");
        assert_eq!(top[1].id, "partial");
    }

    #[test]
    fn top_k_skips_primitives_without_embedding() {
        let query = vec![1.0, 0.0];
        let mut no_embed = p("missing", vec![1.0, 0.0]);
        no_embed.embedding = None;
        let primitives = vec![no_embed, p("present", vec![1.0, 0.0])];
        let top = top_k_primitives(&query, &primitives, 5);
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].id, "present");
    }

    #[test]
    fn top_k_empty_inputs() {
        let query = vec![1.0, 0.0];
        assert!(top_k_primitives(&query, &[], 3).is_empty());
        assert!(top_k_primitives(&query, &[p("a", vec![1.0, 0.0])], 0).is_empty());
    }
}
