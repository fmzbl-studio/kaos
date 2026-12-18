//! A live, inspectable view of the workspace's actual agent and execution graph.
use super::*;

mod edit;
#[path = "flow_3d.rs"]
mod three_d;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Key {
    Engine,
    Agent(u64),
    Program(u64),
    Run(u64),
    Launch(u64),
    Message(u64),
}

pub(super) struct View {
    pub(super) selected: Key,
    pan: egui::Vec2,
    zoom: f32,
    manual: bool,
    messages: bool,
    auto: bool,
    shape: Option<u64>,
    targets: BTreeMap<Key, egui::Pos2>,
    positions: BTreeMap<Key, egui::Pos2>,
    layout_undo: Option<BTreeMap<Key, egui::Pos2>>,
    dragging: Option<(Key, egui::Vec2)>,
    mode: three_d::Mode,
    camera: three_d::Camera,
}
impl Default for View {
    fn default() -> Self {
        Self {
            selected: Key::Engine,
            pan: egui::Vec2::ZERO,
            zoom: 1.0,
            manual: false,
            messages: true,
            auto: true,
            shape: None,
            targets: BTreeMap::new(),
            positions: BTreeMap::new(),
            layout_undo: None,
            dragging: None,
            mode: three_d::Mode::default(),
            camera: three_d::Camera::default(),
        }
    }
}

struct Node {
    key: Key,
    title: String,
    detail: String,
    status: String,
    pos: egui::Pos2,
    active: bool,
}
struct Edge {
    from: Key,
    to: Key,
    label: String,
    message: Option<u64>,
    active: bool,
}
struct Graph {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
}

impl Graph {
    fn from_workspace(workspace: &Workspace, desk: &runs::Desk) -> Self {
        let mut nodes = vec![Node {
            key: Key::Engine,
            title: "Rebis engine".into(),
            detail: "Scheduling · routing · launch policy".into(),
            status: format!("{} evaluations", workspace.engine.executions.len()),
            pos: egui::Pos2::ZERO,
            active: workspace.enabled && workspace.active_count() > 0,
        }];
        let mut edges = vec![Edge {
            from: Key::Engine,
            to: Key::Agent(0),
            label: "schedule".into(),
            message: None,
            active: workspace.enabled && workspace.agents[&0].current.is_some(),
        }];
        for agent in workspace.agents.values() {
            nodes.push(Node {
                key: Key::Agent(agent.id),
                title: agent.name.clone(),
                detail: format!("{} · {}", agent.role.label(), agent.session.model),
                status: format!("{} · {} queued", agent.status, agent.queue.len()),
                pos: egui::Pos2::ZERO,
                active: agent.current.is_some() && !workspace.branch_held(agent.id),
            });
            if let Some(manager) = agent.manager {
                edges.push(Edge {
                    from: Key::Agent(manager),
                    to: Key::Agent(agent.id),
                    label: "manages · reports ↑".into(),
                    message: None,
                    active: agent.current.is_some() && !workspace.branch_held(agent.id),
                });
            }
        }
        for &(from, to) in &workspace.network.links {
            edges.push(Edge {
                from: Key::Agent(from),
                to: Key::Agent(to),
                label: "peers ↔".into(),
                message: None,
                active: false,
            });
        }
        // Show the latest delivery on each path; all messages remain in its inspector.
        let mut traffic = BTreeMap::new();
        for message in workspace.network.messages.values() {
            traffic.insert((message.from, message.to), message);
        }
        for message in traffic.values() {
            edges.push(Edge {
                from: Key::Agent(message.from),
                to: Key::Agent(message.to),
                label: format!("#{} · {}", message.id, message.delivery.label()),
                message: Some(message.id),
                active: message.delivery == network::Delivery::Queued,
            });
        }
        for program in workspace.programs.values() {
            nodes.push(Node {
                key: Key::Program(program.id),
                title: program.current().title.clone(),
                detail: "Rebis program".into(),
                status: format!("revision {}", program.revision()),
                pos: egui::Pos2::ZERO,
                active: false,
            });
            edges.push(Edge {
                from: Key::Agent(0),
                to: Key::Program(program.id),
                label: "coordinates".into(),
                message: None,
                active: false,
            });
        }
        let owned = workspace.owned_run_ids(desk);
        for run in desk.runs.iter().filter(|r| owned.contains(&r.id)) {
            nodes.push(Node {
                key: Key::Run(run.id),
                title: format!("Run #{}", run.id),
                detail: run.model.clone(),
                status: run.status_label(),
                pos: egui::Pos2::ZERO,
                active: !run.state.terminal() && !run.paused,
            });
            let parent = workspace
                .programs
                .values()
                .find(|p| p.runs.iter().any(|(id, _)| *id == run.id))
                .map(|p| Key::Program(p.id))
                .or_else(|| {
                    run.lineage
                        .parent
                        .filter(|id| owned.contains(id))
                        .map(Key::Run)
                })
                .unwrap_or(Key::Agent(0));
            edges.push(Edge {
                from: parent,
                to: Key::Run(run.id),
                label: "executes".into(),
                message: None,
                active: !run.state.terminal(),
            });
        }
        for launch in workspace.launches.iter().filter(|l| l.status == "pending") {
            nodes.push(Node {
                key: Key::Launch(launch.id),
                title: format!("Launch #{}", launch.id),
                detail: launch.request["title"]
                    .as_str()
                    .unwrap_or("Rebis execution")
                    .into(),
                status: if workspace.auto {
                    if workspace.enabled {
                        "queued automatically"
                    } else {
                        "held"
                    }
                } else {
                    "awaiting review"
                }
                .into(),
                pos: egui::Pos2::ZERO,
                active: false,
            });
            edges.push(Edge {
                from: Key::Engine,
                to: Key::Launch(launch.id),
                label: "dispatch".into(),
                message: None,
                active: false,
            });
        }
        let mut graph = Self { nodes, edges };
        // Layout only seeds nodes without a saved position; skip it otherwise.
        if graph
            .nodes
            .iter()
            .any(|node| !workspace.flow.positions.contains_key(&node.key))
        {
            graph.format_nodes();
        }
        for node in &mut graph.nodes {
            if let Some(pos) = workspace.flow.positions.get(&node.key) {
                node.pos = *pos;
            }
        }
        graph
    }
    fn bounds(&self) -> egui::Rect {
        self.nodes.iter().fold(egui::Rect::NOTHING, |rect, node| {
            rect.union(egui::Rect::from_center_size(
                node.pos,
                egui::vec2(210.0, 88.0),
            ))
        })
    }
}

fn short(text: &str, count: usize) -> String {
    if text.chars().nth(count).is_some() {
        format!("{}…", text.chars().take(count).collect::<String>())
    } else {
        text.into()
    }
}

impl Workspace {
    pub(super) fn flow_ui(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        desk: &mut runs::Desk,
        _height: f32,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Live flow");
            if ui.small_button("Fit").clicked() {
                self.flow.manual = false;
                self.flow.camera.fit();
                self.flow_dirty = true;
            }
            if ui.button("Format graph").on_hover_text("Arrange every node by its relationships. Undo format restores your previous arrangement.").clicked() {
                self.format_flow(desk);
            }
            if ui.add_enabled(self.flow.layout_undo.is_some(), egui::Button::new("Undo format")).clicked() {
                self.undo_flow_format();
            }
            let mut auto = self.flow.auto;
            if ui.checkbox(&mut auto, "Auto-arrange").on_hover_text("Keep the graph arranged as a tree while agents and relationships change. Dragging a node turns this off.").changed() {
                self.set_flow_auto(auto);
            }
            self.flow_dirty |= self.flow.mode.selector(ui);
            self.flow_dirty |= ui.checkbox(&mut self.flow.messages, "Messages").changed();
            if ui.small_button("Rebis source & trace").clicked() {
                self.flow.selected = Key::Engine;
                self.flow_dirty = true;
            }
        });
        ui.small(self.flow.mode.help());
        let panels = [
            crate::DockPanel::new(0, "Agent graph", [220.0, 180.0]),
            crate::DockPanel::new(1, "Selected node", [220.0, 140.0]),
        ];
        crate::DockLayout::stored(
            ui,
            "flow-sections",
            || crate::DockLayout::rows(&[(0, 3.0), (1, 2.0)]),
            &panels,
            None,
            |ui, id| {
                if id == 0 {
                    let mut graph = Graph::from_workspace(self, desk);
                    if self.sync_flow_positions(&mut graph) {
                        ui.ctx().request_repaint();
                    }
                    if self.flow.mode.is_3d() {
                        self.paint_flow_3d(ui, ink, &graph, ui.available_height());
                    } else {
                        self.paint_flow(ui, ink, &graph, ui.available_height());
                    }
                    return;
                }
                egui::ScrollArea::vertical()
                    .id_salt("flow-detail")
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.flow.selected {
                        Key::Engine => self.engine.ui(ui, ink),
                        Key::Agent(id) if self.agents.contains_key(&id) => {
                            self.selected = id;
                            self.flow_relationship_ui(ui, id);
                            ui.separator();
                            self.agent_ui(ui, ink);
                        }
                        Key::Program(id) if self.programs.contains_key(&id) => {
                            self.selected_program = Some(id);
                            self.programs_ui(ui, ink, desk);
                        }
                        Key::Run(id) if self.owned_run_ids(desk).contains(&id) => {
                            self.selected_run = Some(id);
                            self.runs_ui(ui, desk);
                        }
                        Key::Launch(id) => {
                            if let Some(launch) = self.launches.iter().find(|l| l.id == id) {
                                ui.strong(format!("Launch #{id} · {}", launch.status));
                                paint_chat_text(
                                    ui,
                                    launch.request["objective"].as_str().unwrap_or(""),
                                    ink,
                                );
                                ui.label(format!(
                                    "Model: {}",
                                    launch.request["model"].as_str().unwrap_or("")
                                ));
                                if let Some(source) = launch.request["source"].as_str() {
                                    crate::paint_rebis_panel(ui, source, ink);
                                }
                            }
                        }
                        Key::Message(id) => {
                            if let Some(message) = self.network.messages.get(&id) {
                                ui.strong(format!(
                                    "Message #{id} · {} → {} · {}",
                                    self.agents
                                        .get(&message.from)
                                        .map(|a| a.name.clone())
                                        .unwrap_or_else(|| format!(
                                            "agent {} (removed)",
                                            message.from
                                        )),
                                    self.agents
                                        .get(&message.to)
                                        .map(|a| a.name.clone())
                                        .unwrap_or_else(|| format!(
                                            "agent {} (removed)",
                                            message.to
                                        )),
                                    message.delivery.label()
                                ));
                                if let Some(parent) = message.reply_to {
                                    ui.small(format!("Reply to #{parent}"));
                                }
                                if let Some(turn) = message.turn {
                                    ui.small(format!("Delivered in turn {turn}"));
                                }
                                paint_chat_text(ui, &message.body, ink);
                            }
                            ui.collapsing("All messages & connections", |ui| {
                                self.network_ui(ui, ink)
                            });
                        }
                        _ => {
                            ui.label("Select an available node to inspect it.");
                        }
                    });
            },
        );
    }

    fn paint_flow(&mut self, ui: &mut egui::Ui, ink: Ink, graph: &Graph, height: f32) {
        let (canvas, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::click_and_drag(),
        );
        let bounds = graph.bounds();
        if !self.flow.manual {
            self.flow.zoom = ((canvas.width() - 36.0) / bounds.width())
                .min((canvas.height() - 36.0) / bounds.height())
                .clamp(0.15, 1.25);
            self.flow.pan = -bounds.center().to_vec2() * self.flow.zoom;
        }
        if response.dragged() {
            self.flow.pan += ui.input(|i| i.pointer.delta());
            self.flow.manual = true;
            self.flow_dirty = true;
        }
        if ui.rect_contains_pointer(canvas) && self.flow.dragging.is_none() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let old = self.flow.zoom;
                self.flow.zoom = (old * (scroll * 0.004).exp()).clamp(0.15, 2.5);
                let anchor = ui
                    .input(|i| i.pointer.hover_pos())
                    .unwrap_or(canvas.center())
                    - canvas.center();
                self.flow.pan = anchor - (anchor - self.flow.pan) * (self.flow.zoom / old);
                self.flow.manual = true;
                self.flow_dirty = true;
            }
        }
        let zoom = self.flow.zoom;
        let screen = |point: egui::Pos2| canvas.center() + self.flow.pan + point.to_vec2() * zoom;
        let positions: BTreeMap<_, _> = graph
            .nodes
            .iter()
            .map(|node| (node.key, screen(node.pos)))
            .collect();
        let painter = ui.painter().with_clip_rect(canvas);
        painter.rect_stroke(canvas, 6.0, egui::Stroke::new(1.0, ink.rule));
        let time = ui.input(|i| i.time) as f32;
        let mut selected = None;
        for edge in &graph.edges {
            if edge.message.is_some() && !self.flow.messages {
                continue;
            }
            let (Some(&from), Some(&to)) = (positions.get(&edge.from), positions.get(&edge.to))
            else {
                continue;
            };
            let delta = to - from;
            if !delta.is_finite() || delta.length_sq() < 0.01 {
                continue;
            }
            let direction = delta.normalized();
            let from = from + direction * (46.0 * zoom);
            let to = to - direction * (46.0 * zoom);
            // Only the relations of the selected node speak; the rest are a
            // faint trace, so a large team still reads as a picture.
            let focus = self.flow.selected == edge.from || self.flow.selected == edge.to;
            let color = if edge.message.is_some() {
                ink.secondary
            } else if edge.active {
                ink.accent
            } else if focus {
                ink.mid
            } else {
                ink.rule.gamma_multiply(0.55)
            };
            painter.arrow(
                from,
                to - from,
                egui::Stroke::new(if edge.message.is_some() { 2.0 } else { 1.0 }, color),
            );
            let middle = from.lerp(to, 0.5)
                + egui::vec2(0.0, if edge.message.is_some() { -12.0 } else { 8.0 });
            let labelled = focus && zoom >= 0.55;
            if labelled {
                painter.text(
                    middle,
                    egui::Align2::CENTER_CENTER,
                    &edge.label,
                    egui::FontId::proportional((11.0 * zoom).max(9.0).round()),
                    if edge.message.is_some() {
                        ink.secondary
                    } else {
                        ink.faint
                    },
                );
            } else if edge.message.is_some() {
                painter.circle_filled(middle, 3.0, ink.secondary);
            }
            if edge.active {
                painter.circle_filled(from.lerp(to, (time * 0.45).fract()), 3.5, ink.accent);
            }
            if let Some(id) = edge.message {
                let hit = egui::Rect::from_center_size(
                    middle,
                    if labelled {
                        egui::vec2(100.0, 22.0)
                    } else {
                        egui::vec2(18.0, 18.0)
                    },
                )
                .intersect(canvas);
                let response = ui.interact(
                    hit,
                    ui.id().with(("flow-message", id)),
                    egui::Sense::click(),
                );
                if response.clicked() {
                    selected = Some(Key::Message(id));
                    self.agent_modal = None;
                }
                if let Some(message) = self.network.messages.get(&id) {
                    response.on_hover_ui(|ui| {
                        ui.label(&message.body);
                    });
                }
            }
        }
        for node in &graph.nodes {
            let rect =
                egui::Rect::from_center_size(positions[&node.key], egui::vec2(210.0, 88.0) * zoom);
            if !rect.intersects(canvas) {
                continue;
            }
            let color = if node.status.contains("failed") || node.status.contains("CANCELLED") {
                ink.danger
            } else if node.active {
                ink.accent
            } else {
                ink.secondary
            };
            painter.rect_filled(rect, 10.0, ink.ground);
            painter.rect_stroke(
                rect,
                10.0,
                egui::Stroke::new(
                    if self.flow.selected == node.key {
                        2.5
                    } else {
                        1.0
                    },
                    if self.flow.selected == node.key {
                        ink.accent
                    } else {
                        color
                    },
                ),
            );
            let x = rect.center().x;
            if zoom < 0.55 {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    short(&node.title, ((rect.width() - 8.0) / 5.5).max(3.0) as usize),
                    egui::FontId::proportional(9.0),
                    ink.ink,
                );
            } else {
                for (y, text, size, color) in [
                    (20.0, short(&node.title, 26), 14.0, ink.ink),
                    (43.0, short(&node.detail, 29), 11.0, ink.faint),
                    (66.0, short(&node.status, 30), 11.0, color),
                ] {
                    painter.text(
                        egui::pos2(x, rect.top() + y * zoom),
                        egui::Align2::CENTER_CENTER,
                        text,
                        egui::FontId::proportional((size * zoom).max(9.0).round()),
                        color,
                    );
                }
            }
            let response = ui.interact(
                rect.intersect(canvas),
                ui.id().with(("flow-node", node.key)),
                egui::Sense::click_and_drag(),
            );
            if response.clicked() {
                selected = Some(node.key);
                self.agent_modal = if let Key::Agent(id) = node.key {
                    Some(id)
                } else {
                    None
                };
            }
            if response.drag_started() {
                let pointer = ui
                    .input(|i| i.pointer.press_origin())
                    .unwrap_or(rect.center());
                self.flow.dragging = Some((node.key, (pointer - rect.center()) / zoom));
                self.flow.manual = true;
                selected = Some(node.key);
            }
            if response.dragged() {
                if let (Some((key, grab)), Some(pointer)) =
                    (self.flow.dragging, response.interact_pointer_pos())
                {
                    if key == node.key {
                        let point = (pointer - canvas.center() - self.flow.pan) / zoom - grab;
                        self.move_flow_node(key, point.to_pos2());
                        ui.ctx().request_repaint();
                    }
                }
            }
            if response.drag_stopped() {
                self.flow.dragging = None;
            }
            response
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_ui(|ui| {
                    ui.label(format!(
                        "{}\n{}\n{}\nDrag to move",
                        node.title, node.detail, node.status
                    ));
                });
        }
        if let Some(key) = selected {
            self.flow.selected = key;
            self.flow_dirty = true;
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.flow.dragging = None;
        }
        if graph.nodes.iter().any(|n| n.active) || graph.edges.iter().any(|e| e.active) {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_and_overlapping_graphs_render_finite_geometry_after_deletion() {
        let temp = super::super::tests::Temp::new("flow-stress");
        let mut workspace = temp.workspace();
        for id in 1..=256 {
            workspace.agents.insert(
                id,
                Agent::new(
                    id,
                    format!("worker {id}"),
                    "inspect".into(),
                    "sim".into(),
                    &temp.0,
                ),
            );
        }
        let desk = runs::Desk::default();
        let before = Instant::now();
        let mut graph = Graph::from_workspace(&workspace, &desk);
        assert_eq!(graph.nodes.len(), 258);
        workspace.sync_flow_positions(&mut graph);
        assert!(
            before.elapsed() < Duration::from_secs(2),
            "layout must not do cubic sibling searches"
        );
        let ctx = crate::test_context();
        for overlap in [false, true] {
            if overlap {
                for node in &mut graph.nodes {
                    node.pos = egui::Pos2::ZERO;
                }
            }
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 800.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        workspace.paint_flow(ui, Ink::load(), &graph, 700.0)
                    });
                },
            );
            for clipped in ctx.tessellate(output.shapes, output.pixels_per_point) {
                if let egui::epaint::Primitive::Mesh(mesh) = clipped.primitive {
                    assert!(mesh.vertices.iter().all(|vertex| vertex.pos.is_finite()));
                }
            }
        }
        workspace.selected = 255;
        workspace.delete_agent(255).unwrap();
        workspace.selected = 255; // a stale inspector from the preceding frame
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| workspace.agent_ui(ui, Ink::load()));
        });
        assert_eq!(workspace.selected, 0);
    }

    #[test]
    fn hierarchy_flow_uses_parent_edges_and_separate_management_levels() {
        let temp = super::super::tests::Temp::new("hierarchy-flow");
        let mut workspace = temp.workspace();
        workspace
            .spawn(&json!({"name":"Team God","role":"manager","task":"coordinate"}))
            .unwrap();
        workspace
            .spawn_as(
                1,
                &json!({"name":"Nested God","role":"manager","task":"coordinate"}),
            )
            .unwrap();
        workspace
            .spawn_as(2, &json!({"name":"Implementer","task":"work"}))
            .unwrap();
        let graph = Graph::from_workspace(&workspace, &runs::Desk::default());
        for (parent, child) in [(0, 1), (1, 2), (2, 3)] {
            assert!(graph
                .edges
                .iter()
                .any(|e| e.from == Key::Agent(parent) && e.to == Key::Agent(child)));
            let manager = graph
                .nodes
                .iter()
                .find(|n| n.key == Key::Agent(parent))
                .unwrap();
            let report = graph
                .nodes
                .iter()
                .find(|n| n.key == Key::Agent(child))
                .unwrap();
            assert!(manager.pos.y < report.pos.y);
        }
        assert!(!graph
            .edges
            .iter()
            .any(|e| e.from == Key::Agent(0) && e.to == Key::Agent(3)));
        assert!(graph
            .nodes
            .iter()
            .find(|n| n.key == Key::Agent(2))
            .unwrap()
            .detail
            .starts_with("manager"));
        assert!(graph
            .nodes
            .iter()
            .find(|n| n.key == Key::Agent(3))
            .unwrap()
            .detail
            .starts_with("worker"));
    }

    pub(super) fn text_rect(shape: &egui::Shape, text: &str) -> Option<egui::Rect> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == text => {
                Some(t.galley.rect.translate(t.pos.to_vec2()))
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_rect(s, text)),
            _ => None,
        }
    }
    #[test]
    fn flow_maps_real_entities_and_selects_agents_and_messages() {
        let temp = super::super::tests::Temp::new("flow-canvas");
        let mut workspace = temp.workspace();
        workspace
            .spawn(&json!({"name":"Author","task":"author"}))
            .unwrap();
        workspace
            .spawn(&json!({"name":"Reviewer","task":"review","peers":[1]}))
            .unwrap();
        workspace
            .route_message(1, 2, "Review this source".into(), None)
            .unwrap();
        workspace
            .write_program(&json!({"title":"Program","source":"(+ 2 3)","explanation":"Sum"}))
            .unwrap();
        let mut desk = runs::Desk::default();
        desk.mode = runs::Mode::Direct;
        let own = desk.submit("(+ 2 3)".into(), None, &temp.0, None);
        desk.runs[0].god_workspace = Some(workspace.root.clone());
        let other = desk.submit("(+ 4 5)".into(), None, &temp.0, None);
        workspace.programs.get_mut(&1).unwrap().runs.push((own, 1));
        let graph = Graph::from_workspace(&workspace, &desk);
        assert!(graph.nodes.iter().any(|n| n.key == Key::Engine));
        assert!(graph.nodes.iter().any(|n| n.key == Key::Run(own)));
        assert!(!graph.nodes.iter().any(|n| n.key == Key::Run(other)));
        assert!(graph
            .edges
            .iter()
            .any(|e| e.from == Key::Program(1) && e.to == Key::Run(own)));
        assert!(graph
            .edges
            .iter()
            .any(|e| e.message == Some(1) && e.from == Key::Agent(1) && e.to == Key::Agent(2)));
        let ctx = crate::test_context();
        let frame = |workspace: &mut Workspace, events: Vec<egui::Event>, width: f32| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        workspace.paint_flow(ui, Ink::load(), &graph, 700.0)
                    });
                },
            )
        };
        for (label, key) in [
            ("Author", Key::Agent(1)),
            ("#1 · queued", Key::Message(1)),
            ("Rebis engine", Key::Engine),
        ] {
            let output = frame(&mut workspace, vec![], 1000.0);
            let rect = output
                .shapes
                .iter()
                .find_map(|s| text_rect(&s.shape, label))
                .expect(label);
            let pos = rect.center();
            frame(&mut workspace, vec![egui::Event::PointerMoved(pos)], 1000.0);
            frame(
                &mut workspace,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
                1000.0,
            );
            frame(
                &mut workspace,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                1000.0,
            );
            assert_eq!(workspace.flow.selected, key);
            let expected_modal = if let Key::Agent(id) = key {
                Some(id)
            } else {
                None
            };
            assert_eq!(workspace.agent_modal, expected_modal);
        }
        let output = frame(&mut workspace, vec![], 600.0);
        assert!(output
            .shapes
            .iter()
            .any(|s| text_rect(&s.shape, "Reviewer").is_some()));
        assert!(workspace.flow.zoom.is_finite());
    }
}
