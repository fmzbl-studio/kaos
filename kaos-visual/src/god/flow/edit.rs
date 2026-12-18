//! Durable graph arrangement and user edits to real workspace relationships.
use super::*;

impl Key {
    fn saved(self) -> String {
        match self {
            Self::Engine => "engine".into(),
            Self::Agent(id) => format!("agent/{id}"),
            Self::Program(id) => format!("program/{id}"),
            Self::Run(id) => format!("run/{id}"),
            Self::Launch(id) => format!("launch/{id}"),
            Self::Message(id) => format!("message/{id}"),
        }
    }

    fn restore(value: &str) -> Option<Self> {
        if value == "engine" {
            return Some(Self::Engine);
        }
        let (kind, id) = value.split_once('/')?;
        let id = id.parse().ok()?;
        match kind {
            "agent" => Some(Self::Agent(id)),
            "program" => Some(Self::Program(id)),
            "run" => Some(Self::Run(id)),
            "launch" => Some(Self::Launch(id)),
            "message" => Some(Self::Message(id)),
            _ => None,
        }
    }
}

fn point(value: &Value) -> Option<egui::Pos2> {
    let x = value[0].as_f64()? as f32;
    let y = value[1].as_f64()? as f32;
    (x.is_finite() && y.is_finite() && x.abs() <= 1.0e7 && y.abs() <= 1.0e7)
        .then(|| egui::pos2(x, y))
}

impl View {
    /// Drop a node that no longer exists, such as a deleted agent.
    pub(in crate::god) fn forget(&mut self, key: Key) {
        self.positions.remove(&key);
        self.targets.remove(&key);
        if self.selected == key {
            self.selected = Key::Engine;
        }
        if self.dragging.is_some_and(|(dragged, _)| dragged == key) {
            self.dragging = None;
        }
    }

    pub(in crate::god) fn saved(&self) -> Value {
        json!({
            "selected": self.selected.saved(),
            "positions": self.positions.iter().map(|(key, pos)|
                json!({"key":key.saved(), "pos":[pos.x, pos.y]})).collect::<Vec<_>>(),
            "pan":[self.pan.x, self.pan.y], "zoom":self.zoom,
            "manual":self.manual, "messages":self.messages, "auto":self.auto,
            "mode":self.mode.saved(), "camera":self.camera.saved()
        })
    }

    pub(in crate::god) fn restore(value: &Value) -> Self {
        let mut view = Self::default();
        for row in value["positions"].as_array().into_iter().flatten() {
            if let (Some(key), Some(pos)) = (
                row["key"].as_str().and_then(Key::restore),
                point(&row["pos"]),
            ) {
                view.positions.insert(key, pos);
            }
        }
        view.selected = value["selected"]
            .as_str()
            .and_then(Key::restore)
            .unwrap_or(Key::Engine);
        view.pan = point(&value["pan"]).unwrap_or(egui::Pos2::ZERO).to_vec2();
        view.zoom = value["zoom"]
            .as_f64()
            .filter(|z| z.is_finite())
            .map(|z| (z as f32).clamp(0.15, 2.5))
            .unwrap_or(1.0);
        view.manual = value["manual"].as_bool().unwrap_or(false);
        view.messages = value["messages"].as_bool().unwrap_or(true);
        view.auto = value["auto"].as_bool().unwrap_or(true);
        view.mode = three_d::Mode::restore(&value["mode"]);
        view.camera = three_d::Camera::restore(&value["camera"]);
        view
    }
}

const SLOT: f32 = 250.0;
const ROW: f32 = 150.0;
const LEAF_ROW: f32 = 110.0;

impl Graph {
    /// Structural relationships only: message traffic and peer cycles must not
    /// affect the management, execution and dispatch tree.
    fn dependencies(&self) -> Vec<(Key, Key)> {
        let keys: BTreeSet<_> = self.nodes.iter().map(|n| n.key).collect();
        self.edges
            .iter()
            .filter(|e| {
                e.message.is_none()
                    && e.label != "peers ↔"
                    && keys.contains(&e.from)
                    && keys.contains(&e.to)
            })
            .map(|e| (e.from, e.to))
            .collect()
    }

    /// Undirected peer links and message routes. They never change the tree,
    /// only which siblings sit next to each other.
    fn affinities(&self) -> BTreeSet<(Key, Key)> {
        self.edges
            .iter()
            .filter(|e| e.message.is_some() || e.label == "peers ↔")
            .map(|e| (e.from.min(e.to), e.from.max(e.to)))
            .collect()
    }

    /// Changes whenever a node, structural relationship, peer link or new
    /// message route arrives or leaves; status and delivery changes do not.
    pub(super) fn shape(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.nodes
            .iter()
            .map(|n| n.key)
            .collect::<Vec<_>>()
            .hash(&mut hasher);
        self.dependencies().hash(&mut hasher);
        self.affinities().hash(&mut hasher);
        hasher.finish()
    }

    /// Tidy tree: every node hangs under its deepest owner, parents are
    /// centred over their subtree, and large fans of leaves wrap into a grid.
    pub(super) fn format_nodes(&mut self) {
        let mut ranks: BTreeMap<Key, usize> = self.nodes.iter().map(|n| (n.key, 0)).collect();
        let dependencies = self.dependencies();
        // Real provenance is a DAG. Bound relaxation so malformed imported
        // lineage can never hang the UI.
        for _ in 0..self.nodes.len() {
            let mut changed = false;
            for &(from, to) in &dependencies {
                let rank = (ranks[&from] + 1).min(self.nodes.len());
                if rank > ranks[&to] {
                    ranks.insert(to, rank);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        // Strictly increasing rank keeps the spanning tree acyclic.
        let mut parents = BTreeMap::<Key, Key>::new();
        for &(from, to) in &dependencies {
            if ranks[&from] < ranks[&to]
                && parents
                    .get(&to)
                    .is_none_or(|p| (ranks[&from], *p) > (ranks[p], from))
            {
                parents.insert(to, from);
            }
        }
        let mut children = BTreeMap::<Key, Vec<Key>>::new();
        for (&child, &parent) in &parents {
            children.entry(parent).or_default().push(child);
        }
        // Chain siblings so agents that talk to each other stay adjacent.
        let affinities = self.affinities();
        let mut neighbours = BTreeMap::<Key, BTreeSet<Key>>::new();
        for (a, b) in affinities {
            neighbours.entry(a).or_default().insert(b);
            neighbours.entry(b).or_default().insert(a);
        }
        for kids in children.values_mut() {
            let mut pool: BTreeSet<_> = std::mem::take(kids).into_iter().collect();
            let mut connected: BTreeSet<_> = pool
                .iter()
                .copied()
                .filter(|key| {
                    neighbours
                        .get(key)
                        .is_some_and(|near| near.iter().any(|k| pool.contains(k)))
                })
                .collect();
            while !pool.is_empty() {
                let next = kids
                    .last()
                    .and_then(|last| neighbours.get(last))
                    .and_then(|near| near.iter().find(|k| pool.contains(k)))
                    .copied()
                    .or_else(|| connected.first().copied())
                    .unwrap_or_else(|| *pool.first().unwrap());
                pool.remove(&next);
                connected.remove(&next);
                if let Some(near) = neighbours.get(&next) {
                    for key in near {
                        if neighbours
                            .get(key)
                            .is_none_or(|others| !others.iter().any(|k| pool.contains(k)))
                        {
                            connected.remove(key);
                        }
                    }
                }
                kids.push(next);
            }
        }
        fn place(
            key: Key,
            y: f32,
            left: f32,
            children: &BTreeMap<Key, Vec<Key>>,
            placed: &mut BTreeMap<Key, egui::Pos2>,
        ) -> f32 {
            let kids = children.get(&key).map(Vec::as_slice).unwrap_or(&[]);
            if kids.is_empty() {
                placed.insert(key, egui::pos2(left + SLOT / 2.0, y));
                return SLOT;
            }
            if kids.len() > 4 && kids.iter().all(|k| !children.contains_key(k)) {
                let columns = ((kids.len() as f32).sqrt().ceil() as usize).max(4);
                for (slot, kid) in kids.iter().enumerate() {
                    placed.insert(
                        *kid,
                        egui::pos2(
                            left + (slot % columns) as f32 * SLOT + SLOT / 2.0,
                            y + ROW + (slot / columns) as f32 * LEAF_ROW,
                        ),
                    );
                }
                let width = columns as f32 * SLOT;
                placed.insert(key, egui::pos2(left + width / 2.0, y));
                return width;
            }
            let mut width = 0.0;
            for kid in kids {
                width += place(*kid, y + ROW, left + width, children, placed);
            }
            let center = (placed[&kids[0]].x + placed[&kids[kids.len() - 1]].x) / 2.0;
            placed.insert(key, egui::pos2(center, y));
            width
        }
        let mut placed = BTreeMap::new();
        let mut width = 0.0;
        for root in ranks.keys().filter(|k| !parents.contains_key(k)) {
            width += place(*root, 0.0, width, &children, &mut placed);
        }
        for node in &mut self.nodes {
            node.pos = placed[&node.key] - egui::vec2(width / 2.0, 0.0);
        }
    }
}

impl Workspace {
    /// Freeze existing node positions while placing newly arriving entities in
    /// unoccupied space. Rebuilds, new messages and status changes never reset
    /// the user's arrangement. With auto-arrange on, the tree is recomputed
    /// whenever the structure changes and nodes glide to their new places.
    /// Returns whether any node is still moving.
    pub(super) fn sync_flow_positions(&mut self, graph: &mut Graph) -> bool {
        if self.flow.auto {
            let shape = graph.shape();
            if self.flow.shape != Some(shape) {
                graph.format_nodes();
                self.flow.targets = graph.nodes.iter().map(|n| (n.key, n.pos)).collect();
                self.flow.shape = Some(shape);
            }
            let mut moving = false;
            for node in &graph.nodes {
                let target = self.flow.targets[&node.key];
                let pos = match self.flow.positions.get(&node.key) {
                    Some(pos) if pos.distance(target) > 0.5 => {
                        moving = true;
                        *pos + (target - *pos) * 0.2
                    }
                    Some(pos) if *pos == target => continue,
                    _ => target,
                };
                self.flow.positions.insert(node.key, pos);
                self.flow_dirty = true;
            }
            for node in &mut graph.nodes {
                node.pos = self.flow.positions[&node.key];
            }
            return moving;
        }
        let mut occupied: Vec<_> = graph
            .nodes
            .iter()
            .filter_map(|n| self.flow.positions.get(&n.key).copied())
            .collect();
        for node in &mut graph.nodes {
            if let Some(pos) = self.flow.positions.get(&node.key) {
                node.pos = *pos;
                continue;
            }
            while occupied
                .iter()
                .any(|p| (p.x - node.pos.x).abs() < 230.0 && (p.y - node.pos.y).abs() < 110.0)
            {
                node.pos.y += 150.0;
            }
            occupied.push(node.pos);
            self.flow.positions.insert(node.key, node.pos);
            self.flow_dirty = true;
        }
        false
    }

    /// Placing a node by hand hands the arrangement back to the user.
    pub(in crate::god) fn set_flow_auto(&mut self, auto: bool) {
        self.flow.auto = auto;
        self.flow.shape = None;
        self.flow_dirty = true;
    }

    pub(in crate::god) fn move_flow_node(&mut self, key: Key, pos: egui::Pos2) {
        if pos.x.is_finite() && pos.y.is_finite() {
            let pos = egui::pos2(pos.x.clamp(-1.0e7, 1.0e7), pos.y.clamp(-1.0e7, 1.0e7));
            self.flow.positions.insert(key, pos);
            self.flow.auto = false;
            self.flow_dirty = true;
        }
    }

    pub(super) fn format_flow(&mut self, desk: &runs::Desk) {
        let mut graph = Graph::from_workspace(self, desk);
        self.sync_flow_positions(&mut graph);
        self.flow.layout_undo = Some(self.flow.positions.clone());
        graph.format_nodes();
        for node in graph.nodes {
            self.flow.positions.insert(node.key, node.pos);
        }
        self.flow.manual = false;
        self.flow.camera.fit();
        self.flow_dirty = true;
    }

    pub(super) fn undo_flow_format(&mut self) {
        if let Some(positions) = self.flow.layout_undo.take() {
            self.flow.auto = false;
            // Keep any nodes that arrived since Format was pressed.
            self.flow.positions.extend(positions);
            self.flow.manual = false;
            self.flow.camera.fit();
            self.flow_dirty = true;
        }
    }

    /// This is a user gesture, deliberately not a new worker control opcode.
    /// Changing authority during an active descendant turn would invalidate
    /// that turn's manager prompt, so it waits until the branch is inactive.
    fn reassign_flow_manager(&mut self, id: u64, manager: u64) -> Result<(), String> {
        self.require_manager(manager)?;
        let agent = self.agents.get(&id).ok_or("unknown agent")?;
        if id == 0 || id == manager || self.is_descendant(manager, id) {
            return Err("Choose a manager outside this agent's own branch.".into());
        }
        if agent.manager == Some(manager) {
            return Ok(());
        }
        if self
            .agents
            .values()
            .any(|a| (a.id == id || self.is_descendant(a.id, id)) && a.current.is_some())
        {
            return Err("Wait for this branch's active turns to finish, or stop the branch before changing its manager.".into());
        }
        let was_held = self.branch_held(id);
        let old = agent.manager;
        self.agents.get_mut(&id).unwrap().manager = Some(manager);
        if let Err(error) = self.validate_hierarchy() {
            self.agents.get_mut(&id).unwrap().manager = old;
            return Err(error);
        }
        // Moving out of a paused ancestor must not implicitly resume work.
        if was_held && !self.branch_held(id) {
            let agent = self.agents.get_mut(&id).unwrap();
            agent.paused = true;
            agent.status = "paused".into();
        }
        for launch in &mut self.launches {
            if launch.status == "pending"
                && launch.request["op"] == "agent.turn"
                && launch.request["agent"] == id
            {
                launch.request["manager"] = json!(manager);
            }
        }
        self.record(
            "user",
            &format!("agent/{id}"),
            &format!(
                "Changed reporting manager from {} to {manager}.",
                old.unwrap_or(0)
            ),
            "applied",
        );
        self.dirty = true;
        Ok(())
    }

    pub(in crate::god) fn flow_relationship_ui(&mut self, ui: &mut egui::Ui, id: u64) {
        ui.strong("Graph relationships");
        if id == 0 {
            ui.small("God is the root manager. Select another agent to edit its manager or peer connections.");
            return;
        }
        let original = self.agents[&id].manager.unwrap_or(0);
        let mut manager = original;
        let busy = self
            .agents
            .values()
            .any(|a| (a.id == id || self.is_descendant(a.id, id)) && a.current.is_some());
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Reports to");
                egui::ComboBox::from_id_salt(("flow-manager", id))
                    .selected_text(format!("{} (#{manager})", self.agents[&manager].name))
                    .show_ui(ui, |ui| {
                        for agent in self.agents.values().filter(|a| {
                            a.role == hierarchy::AgentRole::Manager
                                && a.id != id
                                && !self.is_descendant(a.id, id)
                        }) {
                            ui.selectable_value(
                                &mut manager,
                                agent.id,
                                format!("{} (#{})", agent.name, agent.id),
                            );
                        }
                    });
            });
        });
        if busy {
            ui.small("Manager changes are available when this branch has no active turns.");
        }
        if manager != original {
            if let Err(error) = self.reassign_flow_manager(id, manager) {
                self.notice = Some(error);
            }
        }
        ui.collapsing("Peer connections", |ui| {
            ui.small(
                "Checked peers can message each other directly. Management links are automatic.",
            );
            let peers: Vec<_> = self
                .agents
                .values()
                .filter(|a| a.id != 0 && a.id != id)
                .map(|a| (a.id, a.name.clone()))
                .collect();
            for (peer, name) in peers {
                let edge = (id.min(peer), id.max(peer));
                let mut linked = self.network.links.contains(&edge);
                if ui
                    .checkbox(&mut linked, format!("{name} (#{peer})"))
                    .changed()
                {
                    if let Err(error) =
                        self.connect_agents(&json!({"from":id,"to":peer,"enabled":linked}))
                    {
                        self.notice = Some(error);
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_drag_moves_every_node_kind_without_panning_at_different_zooms() {
        let temp = crate::god::tests::Temp::new("flow-drag");
        let mut workspace = temp.workspace();
        let ctx = crate::test_context();
        let keys = [
            Key::Engine,
            Key::Agent(0),
            Key::Agent(1),
            Key::Program(1),
            Key::Run(1),
            Key::Launch(1),
        ];
        let frame =
            |workspace: &mut Workspace, events| {
                let graph =
                    Graph {
                        nodes: keys
                            .iter()
                            .enumerate()
                            .map(|(i, key)| Node {
                                key: *key,
                                title: key.saved(),
                                detail: String::new(),
                                status: String::new(),
                                pos: workspace.flow.positions.get(key).copied().unwrap_or_else(
                                    || {
                                        egui::pos2(
                                            (i % 3) as f32 * 250.0 - 250.0,
                                            (i / 3) as f32 * 170.0 - 85.0,
                                        )
                                    },
                                ),
                                active: false,
                            })
                            .collect(),
                        edges: vec![],
                    };
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1200.0, 900.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            workspace.paint_flow(ui, Ink::load(), &graph, 700.0);
                        });
                    },
                )
            };
        for zoom in [0.65, 1.25] {
            workspace.flow.manual = true;
            workspace.flow.zoom = zoom;
            workspace.flow.pan = egui::vec2(12.0, -6.0);
            workspace.flow.positions.clear();
            for (i, key) in keys.iter().enumerate() {
                let output = frame(&mut workspace, vec![]);
                let pos = output
                    .shapes
                    .iter()
                    .find_map(|s| super::super::tests::text_rect(&s.shape, &key.saved()))
                    .unwrap()
                    .center();
                let original = egui::pos2(
                    (i % 3) as f32 * 250.0 - 250.0,
                    (i / 3) as f32 * 170.0 - 85.0,
                );
                let pan = workspace.flow.pan;
                frame(&mut workspace, vec![egui::Event::PointerMoved(pos)]);
                frame(
                    &mut workspace,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
                let moved = pos + egui::vec2(28.0, 21.0);
                frame(&mut workspace, vec![egui::Event::PointerMoved(moved)]);
                frame(
                    &mut workspace,
                    vec![egui::Event::PointerButton {
                        pos: moved,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
                assert_eq!(workspace.flow.selected, *key);
                assert_eq!(workspace.flow.pan, pan, "node drag must not pan the canvas");
                let expected = original + egui::vec2(28.0, 21.0) / zoom;
                assert!(
                    workspace.flow.positions[key].distance(expected) < 0.1,
                    "{key:?}"
                );
            }
            // Background dragging still pans and leaves every node untouched.
            let nodes = workspace.flow.positions.clone();
            let pos = egui::pos2(35.0, 45.0);
            frame(&mut workspace, vec![egui::Event::PointerMoved(pos)]);
            frame(
                &mut workspace,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            frame(
                &mut workspace,
                vec![egui::Event::PointerMoved(pos + egui::vec2(18.0, 30.0))],
            );
            frame(
                &mut workspace,
                vec![egui::Event::PointerButton {
                    pos: pos + egui::vec2(18.0, 30.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert_eq!(workspace.flow.positions, nodes);
            assert_eq!(workspace.flow.pan, egui::vec2(30.0, 24.0));
        }
    }

    #[test]
    fn flow_layout_survives_updates_format_undo_and_workspace_reopen() {
        let temp = crate::god::tests::Temp::new("flow-layout-save");
        let mut workspace = temp.workspace();
        let desk = runs::Desk::default();
        workspace
            .spawn(&json!({"name":"Team", "role":"manager", "task":"coordinate"}))
            .unwrap();
        workspace
            .spawn_as(1, &json!({"name":"Worker", "task":"work"}))
            .unwrap();
        let mut graph = Graph::from_workspace(&workspace, &desk);
        workspace.sync_flow_positions(&mut graph);
        workspace.move_flow_node(Key::Agent(1), egui::pos2(-420.0, -230.0));
        workspace.move_flow_node(Key::Engine, egui::pos2(825.0, 180.0));
        let original = workspace.flow.positions.clone();
        let network = workspace.network.saved();
        workspace.format_flow(&desk);
        assert_ne!(workspace.flow.positions, original);
        let formatted = workspace.flow.positions.clone();
        assert!(formatted[&Key::Agent(0)].y < formatted[&Key::Agent(1)].y);
        assert!(formatted[&Key::Agent(1)].y < formatted[&Key::Agent(2)].y);
        let points: Vec<_> = formatted.values().collect();
        for (i, a) in points.iter().enumerate() {
            for b in &points[i + 1..] {
                assert!((a.x - b.x).abs() >= 210.0 || (a.y - b.y).abs() >= 88.0);
            }
        }
        workspace.undo_flow_format();
        assert_eq!(workspace.flow.positions, original);
        assert_eq!(workspace.network.saved(), network);
        workspace
            .spawn_as(1, &json!({"name":"New worker", "task":"new work"}))
            .unwrap();
        let mut graph = Graph::from_workspace(&workspace, &desk);
        workspace.sync_flow_positions(&mut graph);
        for (key, pos) in original {
            assert_eq!(workspace.flow.positions[&key], pos);
        }
        workspace.flow.pan = egui::vec2(90.0, -140.0);
        workspace.flow.zoom = 1.7;
        workspace.flow.manual = true;
        workspace.flow.selected = Key::Agent(2);
        let expected = workspace.flow.saved();
        workspace.save().unwrap();
        drop(workspace);
        let restored = temp.workspace();
        assert_eq!(restored.flow.saved(), expected);
        let legacy = View::restore(&Value::Null);
        assert!(legacy.positions.is_empty());
        let corrupt = View::restore(
            &json!({"positions":[{"key":"agent/2","pos":[1e100,0]}, {"key":"bogus","pos":[0,0]}],"zoom":-50}),
        );
        assert!(corrupt.positions.is_empty());
        assert_eq!(corrupt.zoom, 0.15);
    }

    #[test]
    fn flow_auto_arrange_keeps_a_tidy_tree_as_agents_arrive_until_a_node_is_dragged() {
        let temp = crate::god::tests::Temp::new("flow-auto-arrange");
        let mut workspace = temp.workspace();
        let desk = runs::Desk::default();
        let settle = |workspace: &mut Workspace| {
            for _ in 0..200 {
                let mut graph = Graph::from_workspace(workspace, &desk);
                if !workspace.sync_flow_positions(&mut graph) {
                    break;
                }
            }
        };
        workspace
            .spawn(&json!({"name":"Team", "role":"manager", "task":"coordinate"}))
            .unwrap();
        settle(&mut workspace);
        for i in 0..9 {
            workspace
                .spawn_as(1, &json!({"name":format!("Worker {i}"), "task":"work"}))
                .unwrap();
            settle(&mut workspace);
        }
        let positions = workspace.flow.positions.clone();
        let workers: Vec<_> = (2..=10).map(|id| positions[&Key::Agent(id)]).collect();
        let (left, right) = workers
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, r), p| (l.min(p.x), r.max(p.x)));
        assert!(
            (positions[&Key::Agent(1)].x - (left + right) / 2.0).abs() < 0.5,
            "manager centred over its team"
        );
        assert!(workers.iter().all(|p| p.y > positions[&Key::Agent(1)].y));
        let points: Vec<_> = positions.values().collect();
        for (i, a) in points.iter().enumerate() {
            for b in &points[i + 1..] {
                assert!((a.x - b.x).abs() >= 210.0 || (a.y - b.y).abs() >= 88.0);
            }
        }
        workspace
            .connect_agents(&json!({"from":2,"to":10}))
            .unwrap();
        settle(&mut workspace);
        let (a, b) = (
            workspace.flow.positions[&Key::Agent(2)],
            workspace.flow.positions[&Key::Agent(10)],
        );
        assert!(
            (a.x - b.x).abs() <= 250.5 && (a.y - b.y).abs() < 0.5,
            "peers sit side by side"
        );
        workspace.move_flow_node(Key::Agent(2), egui::pos2(-900.0, 900.0));
        let held = workspace.flow.positions.clone();
        workspace
            .spawn_as(1, &json!({"name":"Late worker", "task":"work"}))
            .unwrap();
        settle(&mut workspace);
        for (key, pos) in held {
            assert_eq!(workspace.flow.positions[&key], pos);
        }
        workspace.set_flow_auto(true);
        settle(&mut workspace);
        assert!(
            workspace.flow.positions[&Key::Agent(2)].y > workspace.flow.positions[&Key::Agent(1)].y
        );
    }

    #[test]
    fn flow_relationship_edits_validate_tree_and_preserve_work_and_holds() {
        let temp = crate::god::tests::Temp::new("flow-relationships");
        let mut workspace = temp.workspace();
        workspace
            .spawn(&json!({"name":"Team", "role":"manager", "task":"coordinate"}))
            .unwrap();
        workspace
            .spawn_as(
                1,
                &json!({"name":"Nested team", "role":"manager", "task":"coordinate"}),
            )
            .unwrap();
        workspace
            .spawn_as(2, &json!({"name":"Worker", "task":"work"}))
            .unwrap();
        workspace.connect_agents(&json!({"from":1,"to":3})).unwrap();
        workspace
            .route_message(1, 3, "Keep this request".into(), None)
            .unwrap();
        let network = workspace.network.saved();
        let queue = workspace.agents[&3].queue.clone();
        assert!(workspace.reassign_flow_manager(0, 1).is_err());
        assert!(workspace.reassign_flow_manager(1, 3).is_err());
        assert!(workspace.reassign_flow_manager(1, 2).is_err());
        assert!(workspace.reassign_flow_manager(2, 2).is_err());
        workspace.agents.get_mut(&3).unwrap().current = Some(987);
        assert!(workspace.reassign_flow_manager(2, 0).is_err());
        workspace.agents.get_mut(&3).unwrap().current = None;
        workspace.control_agent(1, "pause").unwrap();
        workspace.reassign_flow_manager(2, 0).unwrap();
        assert_eq!(workspace.agents[&2].manager, Some(0));
        assert!(
            workspace.branch_held(3),
            "reparenting cannot escape an existing hold"
        );
        assert_eq!(workspace.agents[&3].queue, queue);
        assert_eq!(workspace.network.saved(), network);
        assert!(workspace
            .launches
            .iter()
            .filter(|l| l.status == "pending" && l.request["agent"] == 2)
            .all(|l| l.request["manager"] == 0));
        workspace
            .connect_agents(&json!({"from":1,"to":3,"enabled":false}))
            .unwrap();
        assert!(!workspace.network.links.contains(&(1, 3)));
        assert_eq!(workspace.network.saved()["messages"], network["messages"]);
        assert_eq!(workspace.agents[&3].queue, queue);
        workspace.save().unwrap();
        drop(workspace);
        let restored = temp.workspace();
        assert_eq!(restored.agents[&2].manager, Some(0));
        assert!(restored.branch_held(3));
        assert!(!restored.network.links.contains(&(1, 3)));
        restored.validate_hierarchy().unwrap();
    }
}
