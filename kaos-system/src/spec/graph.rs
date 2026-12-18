//! The patch: elements on a floor, and what feeds what.
//!
//! Plain data with no opinions about drawing. The UI reads it, the
//! compiler reads it, and the god agent edits it through
//! [`super::edit::Edit`] — three consumers, one shape, so a patch
//! cannot mean one thing on screen and another when it runs.

use super::element::Element;
use serde::{Deserialize, Serialize};

pub type NodeId = u32;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub element: Element,
    /// What the person called it, if anything.
    pub label: String,
    pub x: f32,
    pub y: f32,
}

impl Node {
    #[must_use]
    pub fn name(&self) -> String {
        if self.label.trim().is_empty() {
            self.element.default_label()
        } else {
            self.label.clone()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wire {
    pub from: NodeId,
    /// Which outlet. A router has two; everything else has one.
    pub out: usize,
    pub to: NodeId,
    pub inlet: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub wires: Vec<Wire>,
    next: NodeId,
}

impl Graph {
    #[must_use]
    pub fn new() -> Graph {
        Graph::default()
    }

    pub fn place(&mut self, element: Element, x: f32, y: f32) -> NodeId {
        self.next += 1;
        let id = self.next;
        self.nodes.push(Node {
            id,
            element,
            label: String::new(),
            x,
            y,
        });
        id
    }

    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    /// Find a node by the name a person would use for it — the label they
    /// set, or failing that the kind. Case-insensitive, because the god
    /// agent is quoting a person and people do not capitalise carefully.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<NodeId> {
        let want = name.trim().to_lowercase();
        self.nodes
            .iter()
            .find(|n| n.name().to_lowercase() == want)
            .or_else(|| self.nodes.iter().find(|n| n.element.kind() == want))
            .map(|n| n.id)
    }

    pub fn remove(&mut self, id: NodeId) {
        self.nodes.retain(|n| n.id != id);
        self.wires.retain(|w| w.from != id && w.to != id);
    }

    /// Graph one outlet into one inlet, replacing whatever was in it.
    ///
    /// An inlet holds one thing: patching over it unplugs the old cable,
    /// which is what a physical patchbay does and what stops a silent
    /// double-feed.
    pub fn connect(&mut self, from: NodeId, out: usize, to: NodeId, inlet: usize) {
        self.wires.retain(|w| !(w.to == to && w.inlet == inlet));
        self.wires.push(Wire {
            from,
            out,
            to,
            inlet,
        });
    }

    /// Arrange a generated circuit as a left-to-right signal flow.
    ///
    /// Sources sit on the left, downstream gear advances by one column, and
    /// parallel branches receive separate lanes. This is a model operation
    /// rather than a drawing trick, so a chat-built patch remains readable
    /// after it is resumed or rendered by another surface.
    pub fn tidy(&mut self) {
        let count = self.nodes.len();
        if count < 2 {
            return;
        }
        let mut indegree = vec![0usize; count];
        let mut edges = vec![Vec::<usize>::new(); count];
        for wire in &self.wires {
            let Some(from) = self.nodes.iter().position(|node| node.id == wire.from) else {
                continue;
            };
            let Some(to) = self.nodes.iter().position(|node| node.id == wire.to) else {
                continue;
            };
            edges[from].push(to);
            indegree[to] = indegree[to].saturating_add(1);
        }

        let mut depth = vec![0usize; count];
        let mut queue: std::collections::VecDeque<usize> = indegree
            .iter()
            .enumerate()
            .filter_map(|(index, degree)| (*degree == 0).then_some(index))
            .collect();
        let mut visited = vec![false; count];
        while let Some(index) = queue.pop_front() {
            visited[index] = true;
            for &next in &edges[index] {
                depth[next] = depth[next].max(depth[index] + 1);
                indegree[next] = indegree[next].saturating_sub(1);
                if indegree[next] == 0 {
                    queue.push_back(next);
                }
            }
        }

        // A feedback circuit has no source in a topological pass. Keep it
        // intact but place each unseen member after the forward columns.
        let last = depth.iter().copied().max().unwrap_or(0);
        for (index, was_visited) in visited.iter().enumerate() {
            if !was_visited {
                depth[index] = last + index;
            }
        }

        let max_depth = depth.iter().copied().max().unwrap_or(0);
        let mut lanes = vec![0usize; max_depth + 1];
        for (index, node) in self.nodes.iter_mut().enumerate() {
            let column = depth[index];
            let lane = lanes[column];
            lanes[column] += 1;
            node.x = 36.0 + column as f32 * 236.0;
            node.y = 52.0 + lane as f32 * 188.0;
        }
    }

    pub fn disconnect(&mut self, to: NodeId, inlet: usize) {
        self.wires.retain(|w| !(w.to == to && w.inlet == inlet));
    }

    #[must_use]
    pub fn feeding(&self, id: NodeId) -> Vec<Wire> {
        let mut v: Vec<Wire> = self.wires.iter().copied().filter(|w| w.to == id).collect();
        v.sort_by_key(|w| w.inlet);
        v
    }

    /// Everything nothing else reads from — where the patch ends.
    #[must_use]
    pub fn sinks(&self) -> Vec<NodeId> {
        self.nodes
            .iter()
            .filter(|n| !self.wires.iter().any(|w| w.from == n.id))
            .map(|n| n.id)
            .collect()
    }

    /// Whether a cable would close a cycle — which is allowed, and is how
    /// a refinement loop is drawn. Reported so the meter can say the floor
    /// is one pass rather than a total.
    #[must_use]
    pub fn has_cycle(&self) -> bool {
        fn walk(p: &Graph, at: NodeId, seen: &mut Vec<NodeId>) -> bool {
            if seen.contains(&at) {
                return true;
            }
            seen.push(at);
            for w in p.wires.iter().filter(|w| w.from == at) {
                if walk(p, w.to, &mut seen.clone()) {
                    return true;
                }
            }
            false
        }
        self.nodes.iter().any(|n| walk(self, n.id, &mut Vec::new()))
    }

    /// Whether a recorder on this floor is armed. Recording is an explicit
    /// side effect; a disarmed recorder remains a transparent wire.
    #[must_use]
    pub fn has_armed_recorder(&self) -> bool {
        self.nodes
            .iter()
            .any(|node| matches!(node.element, Element::Recorder { armed: true }))
    }

    /// The strictest enabled answer-length guard in the system.
    #[must_use]
    pub fn answer_limit(&self) -> Option<u32> {
        self.nodes
            .iter()
            .filter_map(|node| match &node.element {
                Element::Policy(policy) => policy.limit,
                _ => None,
            })
            .min()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}
