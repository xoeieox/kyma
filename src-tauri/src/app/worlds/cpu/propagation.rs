use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

use crate::models::{SessionCardTouch, WorldCard, WorldEdge};

// --- Core types ---

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum CardMutability {
    /// Never surfaced in any session. All three content layers are mutable.
    Untouched,
    /// Surface content was revealed (touch_type = "mentioned").
    /// Surface frozen; learned and secret are mutable.
    SurfaceFrozen,
    /// Learned content was revealed (touch_type = "created" or "updated").
    /// Surface and learned frozen; only secret is mutable.
    LearnedFrozen,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EdgeHop {
    pub edge_id: String,
    pub edge_type: String,
    pub from_card_id: String,
    pub from_title: String,
    pub to_card_id: String,
    pub to_title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AffectedCard {
    pub card: WorldCard,
    pub mutability: CardMutability,
    pub mutable_fields: Vec<String>,
    pub edge_path: Vec<EdgeHop>,
    pub graph_distance: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PropagationPlan {
    pub propagation_id: String,
    pub trigger_card_id: String,
    pub trigger_card_title: String,
    pub trigger_field: String,
    pub old_value: Option<String>,
    pub new_value: Option<String>,
    pub affected_cards: Vec<AffectedCard>,
}

// --- Propagation graph (filtered by propagates=true) ---

struct PropagationEdge {
    target_id: String,
    edge_id: String,
    edge_type: String,
}

struct PropagationGraph {
    adj: HashMap<String, Vec<PropagationEdge>>,
}

impl PropagationGraph {
    /// Build adjacency list from edges, only including those with propagates=true.
    /// For non-bidirectional edges, only source→target is included.
    /// For bidirectional edges, both directions are included.
    fn from_edges(edges: &[WorldEdge]) -> Self {
        let mut adj: HashMap<String, Vec<PropagationEdge>> = HashMap::new();
        for edge in edges {
            if !edge.propagates {
                continue;
            }
            adj.entry(edge.source_id.clone())
                .or_default()
                .push(PropagationEdge {
                    target_id: edge.target_id.clone(),
                    edge_id: edge.id.clone(),
                    edge_type: edge.edge_type.clone(),
                });
            if edge.bidirectional {
                adj.entry(edge.target_id.clone())
                    .or_default()
                    .push(PropagationEdge {
                        target_id: edge.source_id.clone(),
                        edge_id: edge.id.clone(),
                        edge_type: edge.edge_type.clone(),
                    });
            }
        }
        PropagationGraph { adj }
    }

    /// BFS from start, recording the full edge path to each reachable node.
    /// Returns vec of (node_id, distance, path) excluding the start node.
    fn walk(
        &self,
        start: &str,
        max_depth: usize,
    ) -> Vec<(String, usize, Vec<EdgeHop>)> {
        let mut visited: HashSet<String> = HashSet::new();
        // Queue entries: (node_id, distance, path_so_far)
        let mut queue: VecDeque<(String, usize, Vec<EdgeHop>)> = VecDeque::new();
        let mut results: Vec<(String, usize, Vec<EdgeHop>)> = Vec::new();

        visited.insert(start.to_string());
        queue.push_back((start.to_string(), 0, Vec::new()));

        while let Some((current, dist, path)) = queue.pop_front() {
            if dist >= max_depth {
                continue;
            }
            if let Some(neighbors) = self.adj.get(&current) {
                for edge in neighbors {
                    if visited.contains(&edge.target_id) {
                        continue;
                    }
                    visited.insert(edge.target_id.clone());
                    let mut new_path = path.clone();
                    new_path.push(EdgeHop {
                        edge_id: edge.edge_id.clone(),
                        edge_type: edge.edge_type.clone(),
                        from_card_id: current.clone(),
                        from_title: String::new(), // Filled in by plan builder
                        to_card_id: edge.target_id.clone(),
                        to_title: String::new(),
                    });
                    results.push((
                        edge.target_id.clone(),
                        dist + 1,
                        new_path.clone(),
                    ));
                    queue.push_back((edge.target_id.clone(), dist + 1, new_path));
                }
            }
        }

        results
    }
}

// --- Mutability classification ---

/// Classify a card's mutability based on its session touch history.
pub fn classify_mutability(card_id: &str, touches: &[SessionCardTouch]) -> CardMutability {
    let card_touches: Vec<&SessionCardTouch> = touches
        .iter()
        .filter(|t| t.card_id == card_id)
        .collect();

    if card_touches.is_empty() {
        return CardMutability::Untouched;
    }

    let has_deep_touch = card_touches.iter().any(|t| {
        t.touch_type == "created" || t.touch_type == "updated"
    });

    if has_deep_touch {
        CardMutability::LearnedFrozen
    } else {
        CardMutability::SurfaceFrozen
    }
}

/// Return the list of content fields that are mutable given a mutability classification.
pub fn mutable_fields(mutability: &CardMutability) -> Vec<String> {
    match mutability {
        CardMutability::Untouched => vec![
            "content".to_string(),
            "content_known".to_string(),
            "content_learned".to_string(),
            "content_secret".to_string(),
        ],
        CardMutability::SurfaceFrozen => vec![
            "content_known".to_string(),
            "content_learned".to_string(),
            "content_secret".to_string(),
        ],
        CardMutability::LearnedFrozen => vec![
            "content_secret".to_string(),
        ],
    }
}

// --- Plan builder ---

/// Build a propagation plan starting from a trigger card change.
pub fn build_propagation_plan(
    propagation_id: &str,
    trigger_card_id: &str,
    trigger_field: &str,
    old_value: Option<&str>,
    new_value: Option<&str>,
    cards: &[WorldCard],
    edges: &[WorldEdge],
    touches: &[SessionCardTouch],
    max_depth: usize,
) -> PropagationPlan {
    let card_map: HashMap<&str, &WorldCard> = cards
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();

    let trigger_title = card_map
        .get(trigger_card_id)
        .map(|c| c.title.clone())
        .unwrap_or_default();

    let graph = PropagationGraph::from_edges(edges);
    let walk_results = graph.walk(trigger_card_id, max_depth);

    let mut affected_cards: Vec<AffectedCard> = Vec::new();

    for (node_id, distance, mut path) in walk_results {
        let card = match card_map.get(node_id.as_str()) {
            Some(c) => (*c).clone(),
            None => continue,
        };

        // Fill in titles on the edge path
        for hop in &mut path {
            hop.from_title = card_map
                .get(hop.from_card_id.as_str())
                .map(|c| c.title.clone())
                .unwrap_or_default();
            hop.to_title = card_map
                .get(hop.to_card_id.as_str())
                .map(|c| c.title.clone())
                .unwrap_or_default();
        }

        let mutability = classify_mutability(&node_id, touches);
        let fields = mutable_fields(&mutability);

        // Skip fully-frozen cards (no mutable fields)
        if fields.is_empty() {
            continue;
        }

        affected_cards.push(AffectedCard {
            card,
            mutability,
            mutable_fields: fields,
            edge_path: path,
            graph_distance: distance,
        });
    }

    // Sort by distance (closest first)
    affected_cards.sort_by_key(|a| a.graph_distance);

    PropagationPlan {
        propagation_id: propagation_id.to_string(),
        trigger_card_id: trigger_card_id.to_string(),
        trigger_card_title: trigger_title,
        trigger_field: trigger_field.to_string(),
        old_value: old_value.map(|s| s.to_string()),
        new_value: new_value.map(|s| s.to_string()),
        affected_cards,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_card(id: &str, title: &str) -> WorldCard {
        WorldCard {
            id: id.to_string(),
            card_type: "faction".to_string(),
            title: title.to_string(),
            content: format!("{} content", title),
            content_known: None,
            content_learned: Some(format!("{} learned", title)),
            content_secret: Some(format!("{} secret", title)),
            learned_visible: false,
            axis_layer: None,
            seed_resonance: None,
            seed_resonance_note: None,
            source: "manual".to_string(),
            status: "accepted".to_string(),
            graph_x: None,
            graph_y: None,
            metadata_json: None,
            is_anchor: false,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn make_edge(id: &str, src: &str, tgt: &str, edge_type: &str, propagates: bool) -> WorldEdge {
        WorldEdge {
            id: id.to_string(),
            source_id: src.to_string(),
            target_id: tgt.to_string(),
            edge_type: edge_type.to_string(),
            label: None,
            weight: 1.0,
            bidirectional: true,
            propagates,
            created_at: String::new(),
        }
    }

    fn make_touch(card_id: &str, touch_type: &str) -> SessionCardTouch {
        SessionCardTouch {
            id: uuid::Uuid::new_v4().to_string(),
            session_id: "s1".to_string(),
            card_id: card_id.to_string(),
            touch_type: touch_type.to_string(),
            entry_id: None,
            created_at: String::new(),
        }
    }

    #[test]
    fn test_depth_limit() {
        // A --contains--> B --contains--> C
        let cards = vec![make_card("a", "A"), make_card("b", "B"), make_card("c", "C")];
        let edges = vec![
            make_edge("e1", "a", "b", "contains", true),
            make_edge("e2", "b", "c", "contains", true),
        ];
        let plan = build_propagation_plan("p1", "a", "content_secret", None, Some("new"), &cards, &edges, &[], 1);
        // Depth 1: only B should be reached
        assert_eq!(plan.affected_cards.len(), 1);
        assert_eq!(plan.affected_cards[0].card.id, "b");
        assert_eq!(plan.affected_cards[0].graph_distance, 1);
    }

    #[test]
    fn test_propagates_false_skipped() {
        // A --related(no propagate)--> B --contains(propagate)--> C
        let cards = vec![make_card("a", "A"), make_card("b", "B"), make_card("c", "C")];
        let edges = vec![
            make_edge("e1", "a", "b", "related", false),
            make_edge("e2", "b", "c", "contains", true),
        ];
        let plan = build_propagation_plan("p1", "a", "content_secret", None, Some("new"), &cards, &edges, &[], 3);
        // Nothing reachable from A via propagation-eligible edges
        assert_eq!(plan.affected_cards.len(), 0);
    }

    #[test]
    fn test_bidirectional_propagation() {
        // A --contains(bidir)--> B; trigger from B should reach A
        let cards = vec![make_card("a", "A"), make_card("b", "B")];
        let edges = vec![make_edge("e1", "a", "b", "contains", true)];
        let plan = build_propagation_plan("p1", "b", "content_secret", None, Some("new"), &cards, &edges, &[], 3);
        assert_eq!(plan.affected_cards.len(), 1);
        assert_eq!(plan.affected_cards[0].card.id, "a");
    }

    #[test]
    fn test_circular_graph() {
        // A --> B --> C --> A (cycle)
        let cards = vec![make_card("a", "A"), make_card("b", "B"), make_card("c", "C")];
        let edges = vec![
            make_edge("e1", "a", "b", "contains", true),
            make_edge("e2", "b", "c", "contains", true),
            make_edge("e3", "c", "a", "contains", true),
        ];
        let plan = build_propagation_plan("p1", "a", "content_secret", None, Some("new"), &cards, &edges, &[], 5);
        // Should visit B and C exactly once, not loop
        assert_eq!(plan.affected_cards.len(), 2);
    }

    #[test]
    fn test_mutability_untouched() {
        assert_eq!(classify_mutability("x", &[]), CardMutability::Untouched);
    }

    #[test]
    fn test_mutability_surface_frozen() {
        let touches = vec![make_touch("x", "mentioned")];
        assert_eq!(classify_mutability("x", &touches), CardMutability::SurfaceFrozen);
    }

    #[test]
    fn test_mutability_learned_frozen() {
        let touches = vec![make_touch("x", "mentioned"), make_touch("x", "updated")];
        assert_eq!(classify_mutability("x", &touches), CardMutability::LearnedFrozen);
    }

    #[test]
    fn test_mutable_fields() {
        assert_eq!(mutable_fields(&CardMutability::Untouched).len(), 4);
        assert_eq!(mutable_fields(&CardMutability::SurfaceFrozen).len(), 3);
        assert_eq!(mutable_fields(&CardMutability::LearnedFrozen).len(), 1);
        assert_eq!(mutable_fields(&CardMutability::LearnedFrozen)[0], "content_secret");
    }

    #[test]
    fn test_frozen_cards_excluded() {
        // Card B is LearnedFrozen — but still has content_secret mutable, so it's included.
        // We need a scenario where ALL fields are frozen. CardMutability::LearnedFrozen
        // still allows content_secret, so no card is ever fully frozen in current design.
        // This test verifies the plan builder works with session constraints.
        let cards = vec![make_card("a", "A"), make_card("b", "B")];
        let edges = vec![make_edge("e1", "a", "b", "contains", true)];
        let touches = vec![make_touch("b", "updated")];
        let plan = build_propagation_plan("p1", "a", "content_secret", None, Some("new"), &cards, &edges, &touches, 3);
        assert_eq!(plan.affected_cards.len(), 1);
        assert_eq!(plan.affected_cards[0].mutability, CardMutability::LearnedFrozen);
        assert_eq!(plan.affected_cards[0].mutable_fields, vec!["content_secret"]);
    }

    #[test]
    fn test_edge_path_recorded() {
        // A --contains--> B --guards--> C
        let cards = vec![make_card("a", "A"), make_card("b", "B"), make_card("c", "C")];
        let edges = vec![
            make_edge("e1", "a", "b", "contains", true),
            make_edge("e2", "b", "c", "guards", true),
        ];
        let plan = build_propagation_plan("p1", "a", "content_secret", None, Some("new"), &cards, &edges, &[], 3);
        assert_eq!(plan.affected_cards.len(), 2);

        // Card C should have a 2-hop path
        let card_c = plan.affected_cards.iter().find(|a| a.card.id == "c").unwrap();
        assert_eq!(card_c.edge_path.len(), 2);
        assert_eq!(card_c.edge_path[0].edge_type, "contains");
        assert_eq!(card_c.edge_path[1].edge_type, "guards");
        assert_eq!(card_c.edge_path[0].from_title, "A");
        assert_eq!(card_c.edge_path[0].to_title, "B");
        assert_eq!(card_c.edge_path[1].from_title, "B");
        assert_eq!(card_c.edge_path[1].to_title, "C");
    }

    #[test]
    fn test_sorted_by_distance() {
        // A --contains--> B --contains--> C
        let cards = vec![make_card("a", "A"), make_card("b", "B"), make_card("c", "C")];
        let edges = vec![
            make_edge("e1", "a", "b", "contains", true),
            make_edge("e2", "b", "c", "contains", true),
        ];
        let plan = build_propagation_plan("p1", "a", "content_secret", None, Some("new"), &cards, &edges, &[], 3);
        assert_eq!(plan.affected_cards[0].graph_distance, 1);
        assert_eq!(plan.affected_cards[1].graph_distance, 2);
    }
}
