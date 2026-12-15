use crate::models::{WorldCard, WorldEdge};
use std::collections::{HashMap, HashSet, VecDeque};

/// Adjacency list representation of the world graph.
pub struct WorldGraph {
    /// node_id -> set of (neighbor_id, edge_id)
    adj: HashMap<String, Vec<(String, String)>>,
}

impl WorldGraph {
    /// Build an adjacency list from cards and edges.
    pub fn from_data(cards: &[WorldCard], edges: &[WorldEdge]) -> Self {
        let mut adj: HashMap<String, Vec<(String, String)>> = HashMap::new();

        // Ensure every card has an entry even if it has no edges
        for card in cards {
            adj.entry(card.id.clone()).or_default();
        }

        for edge in edges {
            adj.entry(edge.source_id.clone())
                .or_default()
                .push((edge.target_id.clone(), edge.id.clone()));
            if edge.bidirectional {
                adj.entry(edge.target_id.clone())
                    .or_default()
                    .push((edge.source_id.clone(), edge.id.clone()));
            }
        }

        WorldGraph { adj }
    }

    /// BFS shortest path distance from `start` to every reachable node.
    /// Returns a map of node_id -> distance (0 for start itself).
    pub fn distances_from(&self, start: &str) -> HashMap<String, u32> {
        let mut dist: HashMap<String, u32> = HashMap::new();
        let mut queue: VecDeque<String> = VecDeque::new();

        if self.adj.contains_key(start) {
            dist.insert(start.to_string(), 0);
            queue.push_back(start.to_string());
        }

        while let Some(current) = queue.pop_front() {
            let current_dist = dist[&current];
            if let Some(neighbors) = self.adj.get(&current) {
                for (neighbor, _) in neighbors {
                    if !dist.contains_key(neighbor) {
                        dist.insert(neighbor.clone(), current_dist + 1);
                        queue.push_back(neighbor.clone());
                    }
                }
            }
        }

        dist
    }

    /// Find all connected components. Returns a vec of sets of node_ids.
    pub fn connected_components(&self) -> Vec<HashSet<String>> {
        let mut visited: HashSet<String> = HashSet::new();
        let mut components: Vec<HashSet<String>> = Vec::new();

        for node in self.adj.keys() {
            if !visited.contains(node) {
                let mut component: HashSet<String> = HashSet::new();
                let mut queue: VecDeque<String> = VecDeque::new();
                queue.push_back(node.clone());
                visited.insert(node.clone());

                while let Some(current) = queue.pop_front() {
                    component.insert(current.clone());
                    if let Some(neighbors) = self.adj.get(&current) {
                        for (neighbor, _) in neighbors {
                            if !visited.contains(neighbor) {
                                visited.insert(neighbor.clone());
                                queue.push_back(neighbor.clone());
                            }
                        }
                    }
                }

                components.push(component);
            }
        }

        components
    }

    /// Get all nodes within `max_hops` of `center`.
    #[allow(dead_code)] // Future use: neighborhood queries for live session
    pub fn neighborhood(&self, center: &str, max_hops: u32) -> HashSet<String> {
        let distances = self.distances_from(center);
        distances
            .into_iter()
            .filter(|(_, d)| *d <= max_hops)
            .map(|(id, _)| id)
            .collect()
    }

    /// Nodes with no edges (degree 0).
    pub fn isolated_nodes(&self) -> Vec<String> {
        self.adj
            .iter()
            .filter(|(_, neighbors)| neighbors.is_empty())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Nodes with exactly one edge (leaf nodes).
    pub fn leaf_nodes(&self) -> Vec<String> {
        self.adj
            .iter()
            .filter(|(_, neighbors)| neighbors.len() == 1)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Degree (number of connections) for a node.
    #[allow(dead_code)] // Future use: degree-based analysis
    pub fn degree(&self, node_id: &str) -> usize {
        self.adj.get(node_id).map(|n| n.len()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str) -> WorldCard {
        WorldCard {
            id: id.to_string(),
            card_type: "faction".to_string(),
            title: id.to_string(),
            content: String::new(),
            content_known: None,
            content_learned: None,
            content_secret: None,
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

    fn edge(id: &str, src: &str, tgt: &str) -> WorldEdge {
        WorldEdge {
            id: id.to_string(),
            source_id: src.to_string(),
            target_id: tgt.to_string(),
            edge_type: "tension".to_string(),
            label: None,
            weight: 1.0,
            bidirectional: true,
            propagates: false,
            created_at: String::new(),
        }
    }

    #[test]
    fn test_distances() {
        // seed -- A -- B, seed -- C (C is 1 hop, B is 2 hops)
        let cards = vec![card("seed"), card("A"), card("B"), card("C")];
        let edges = vec![edge("e1", "seed", "A"), edge("e2", "A", "B"), edge("e3", "seed", "C")];
        let g = WorldGraph::from_data(&cards, &edges);

        let dist = g.distances_from("seed");
        assert_eq!(dist["seed"], 0);
        assert_eq!(dist["A"], 1);
        assert_eq!(dist["B"], 2);
        assert_eq!(dist["C"], 1);
    }

    #[test]
    fn test_isolated_and_leaf() {
        let cards = vec![card("seed"), card("A"), card("lonely")];
        let edges = vec![edge("e1", "seed", "A")];
        let g = WorldGraph::from_data(&cards, &edges);

        assert_eq!(g.isolated_nodes(), vec!["lonely".to_string()]);
        // seed and A each have 1 connection (bidirectional counted once per direction)
        // but in adjacency they each have 1 entry
        let mut leaves = g.leaf_nodes();
        leaves.sort();
        assert_eq!(leaves, vec!["A", "seed"]);
    }

    #[test]
    fn test_connected_components() {
        let cards = vec![card("A"), card("B"), card("C"), card("D")];
        let edges = vec![edge("e1", "A", "B")]; // C and D are isolated
        let g = WorldGraph::from_data(&cards, &edges);
        let comps = g.connected_components();
        assert_eq!(comps.len(), 3); // {A,B}, {C}, {D}
    }
}
