//! The beings tab: every God of the store, each with its management tree,
//! peer links, and the shell's own view of the same store underneath.
use super::*;

impl Workspace {
    /// Every God under `<store>/god/`, from the same listing the launcher
    /// shows, each unfolded into its beings from `context/network/graph.json`
    /// — so what a God publishes about itself is what the inspector shows.
    pub(super) fn graph_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        self.refresh_gods(false);
        let entries = &self.gods;
        if entries.is_empty() {
            ui.small("No Gods in the store yet.");
        }
        for entry in entries {
            ui.push_id(("god", entry.id.clone()), |ui| {
                let heading = format!(
                    "{} · {} · {} · {} agent{} · {} mail · {}",
                    entry.name,
                    entry.id,
                    entry.cwd.display(),
                    entry.agents,
                    if entry.agents == 1 { "" } else { "s" },
                    entry.mail,
                    if entry.open { "open" } else { "closed" },
                );
                ui.collapsing(heading, |ui| {
                    // A graph the shell cannot parse is shown as missing
                    // rather than crashing the inspector: whatever wrote it
                    // will publish again.
                    match std::fs::read_to_string(entry.root.join("context/network/graph.json"))
                        .ok()
                        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    {
                        Some(graph) => Self::graph_tree(ui, ink, &graph),
                        None => {
                            ui.small("This God has not published a graph yet.");
                        }
                    }
                });
            });
        }
        ui.separator();
        ui.collapsing("Shell view", |ui| {
            for entry in &self.gods {
                ui.monospace(format!(
                    "{} · {} · {} agents · {} · {}",
                    entry.id,
                    entry.name,
                    entry.agents,
                    if entry.open { "open" } else { "closed" },
                    entry.cwd.display()
                ));
            }
        });
    }

    /// One God's graph: beings as an indented tree from the manager root
    /// down, then the peer links that are not management.
    fn graph_tree(ui: &mut egui::Ui, ink: Ink, graph: &Value) {
        let nodes: Vec<(u64, &Value)> = graph["nodes"]
            .as_array()
            .map(|rows| {
                rows.iter()
                    .filter_map(|n| n["id"].as_u64().map(|id| (id, n)))
                    .collect()
            })
            .unwrap_or_default();
        // Kept as a reference the whole function: the leftover-nodes pass
        // below and the peer-links list both go through it, so it cannot own
        // `nodes` and let the loop move it.
        let name_of = |nodes: &[(u64, &Value)], id: u64| -> String {
            nodes
                .iter()
                .find(|(key, _)| *key == id)
                .map(|(_, n)| n["name"].as_str().unwrap_or_default().to_string())
                .unwrap_or_else(|| format!("agent {id}"))
        };
        // Management children by parent, so the tree can be walked from 0.
        let mut children: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        for edge in graph["management"].as_array().unwrap_or(&Vec::new()) {
            let manager = edge["manager"].as_u64().unwrap_or_default();
            let agent = edge["agent"].as_u64().unwrap_or_default();
            children.entry(manager).or_default().push(agent);
        }
        let mut walked: BTreeSet<u64> = BTreeSet::new();
        Self::graph_walk(
            ui,
            ink,
            &nodes,
            &children,
            &mut walked,
            0,
            &|id| name_of(&nodes, id),
            graph["manager"].as_u64().unwrap_or(0),
        );
        // Any node no management edge reaches still gets shown, so a
        // half-written graph hides nothing. Borrowed, not moved: the
        // peer-links list still resolves names through `nodes` below.
        for (id, node) in &nodes {
            if walked.insert(*id) {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(node["name"].as_str().unwrap_or_default()).strong(),
                    );
                    ui.colored_label(
                        ink.faint,
                        format!(
                            "#{} · {} · {} · {} (no manager edge)",
                            id,
                            node["role"].as_str().unwrap_or(""),
                            node["model"].as_str().unwrap_or(""),
                            node["status"].as_str().unwrap_or("")
                        ),
                    );
                });
            }
        }
        let empty = Vec::new();
        let links = graph["links"].as_array().unwrap_or(&empty);
        if !links.is_empty() {
            ui.separator();
            ui.strong("Peer links");
            for link in links {
                if let Some(pair) = link.as_array() {
                    let a = pair.first().and_then(Value::as_u64).unwrap_or_default();
                    let b = pair.get(1).and_then(Value::as_u64).unwrap_or_default();
                    ui.monospace(format!("{} <-> {}", name_of(&nodes, a), name_of(&nodes, b)));
                }
            }
        }
    }

    /// One being and everything it manages, indented beneath it. A cycle in
    /// the edges would recurse forever, so a being is drawn only once.
    #[allow(clippy::too_many_arguments)] // Recursive traversal carries drawing and ancestry state.
    fn graph_walk(
        ui: &mut egui::Ui,
        ink: Ink,
        nodes: &[(u64, &Value)],
        children: &BTreeMap<u64, Vec<u64>>,
        walked: &mut BTreeSet<u64>,
        depth: usize,
        name_of: &dyn Fn(u64) -> String,
        id: u64,
    ) {
        if !walked.insert(id) {
            return;
        }
        let node = nodes.iter().find(|(key, _)| *key == id).map(|(_, n)| *n);
        ui.push_id(("being", id), |ui| {
            ui.indent(("being", id), |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(name_of(id)).strong());
                    if let Some(node) = node {
                        ui.colored_label(
                            ink.faint,
                            format!(
                                "#{} · {} · {} · {}",
                                id,
                                node["role"].as_str().unwrap_or(""),
                                node["model"].as_str().unwrap_or(""),
                                node["status"].as_str().unwrap_or("")
                            ),
                        );
                    }
                });
                if depth > 24 {
                    ui.small("… the tree is deeper than this view draws");
                    return;
                }
                for child in children.get(&id).into_iter().flatten() {
                    Self::graph_walk(ui, ink, nodes, children, walked, depth + 1, name_of, *child);
                }
            });
        });
    }
}
