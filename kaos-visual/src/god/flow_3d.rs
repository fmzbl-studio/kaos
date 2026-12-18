//! Perspective view over the same graph and durable layout as the 2D editor.
//! Cards face the camera; the scene, connections and hit testing use 3D depth.
use super::*;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    TwoD,
    ThreeD,
}

impl Mode {
    pub(super) fn selector(&mut self, ui: &mut egui::Ui) -> bool {
        let before = *self;
        egui::ComboBox::from_label("Graph view")
            .selected_text(if self.is_3d() { "3D" } else { "2D" })
            .width(65.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(self, Self::TwoD, "2D");
                ui.selectable_value(self, Self::ThreeD, "3D");
            });
        *self != before
    }

    pub(super) fn is_3d(&self) -> bool {
        *self == Self::ThreeD
    }

    pub(super) fn help(&self) -> &'static str {
        if self.is_3d() {
            "Drag node to move · drag background to rotate · Shift-drag or right-drag to pan · scroll to zoom · double-click background to fit"
        } else {
            "Drag node to move · drag background to pan · scroll to zoom · select a node or message to inspect"
        }
    }

    pub(super) fn saved(&self) -> Value {
        json!(if self.is_3d() { "3d" } else { "2d" })
    }

    pub(super) fn restore(value: &Value) -> Self {
        if value.as_str() == Some("3d") {
            Self::ThreeD
        } else {
            Self::TwoD
        }
    }
}

// Keeping the layout plane facing the camera avoids edge-on, unbounded node
// drags. These ranges still allow looking around both sides and above/below.
const MAX_YAW: f32 = 1.15;
const MAX_PITCH: f32 = 1.05;

pub(super) struct Camera {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    pan: egui::Vec2,
    target: [f32; 3],
    distance: f32,
    fitted: bool,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.35,
            pitch: -0.24,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            target: [0.0; 3],
            distance: 1000.0,
            fitted: false,
        }
    }
}

#[derive(Clone, Copy)]
struct Projected {
    center: egui::Pos2,
    depth: f32,
    scale: f32,
}

impl Projected {
    fn rect(self) -> egui::Rect {
        egui::Rect::from_center_size(self.center, egui::vec2(210.0, 88.0) * self.scale)
    }
}

impl Camera {
    pub(super) fn fit(&mut self) {
        *self = Self::default();
    }

    pub(super) fn saved(&self) -> Value {
        json!({"yaw":self.yaw,"pitch":self.pitch,"zoom":self.zoom,
            "pan":[self.pan.x,self.pan.y],"target":self.target,
            "distance":self.distance,"fitted":self.fitted})
    }

    pub(super) fn restore(value: &Value) -> Self {
        let finite = |value: &Value| value.as_f64().map(|v| v as f32).filter(|v| v.is_finite());
        let components = [
            &value["yaw"],
            &value["pitch"],
            &value["zoom"],
            &value["pan"][0],
            &value["pan"][1],
            &value["target"][0],
            &value["target"][1],
            &value["target"][2],
            &value["distance"],
        ]
        .map(finite);
        let [Some(yaw), Some(pitch), Some(zoom), Some(px), Some(py), Some(x), Some(y), Some(z), Some(distance)] =
            components
        else {
            return Self::default();
        };
        // Corrupt or extreme persisted input must never reach the painter.
        if [px, py, x, y, z, distance].iter().any(|v| v.abs() > 1.0e7) || distance <= 0.0 {
            return Self::default();
        }
        Self {
            yaw: yaw.clamp(-MAX_YAW, MAX_YAW),
            pitch: pitch.clamp(-MAX_PITCH, MAX_PITCH),
            zoom: zoom.clamp(0.08, 8.0),
            pan: egui::vec2(px, py),
            target: [x, y, z],
            distance,
            fitted: value["fitted"].as_bool().unwrap_or(false),
        }
    }

    fn rotate(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let (x, z) = (cy * x + sy * z, -sy * x + cy * z);
        [x, cp * y - sp * z, sp * y + cp * z]
    }

    fn inverse_rotate(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let (y, z) = (cp * y + sp * z, -sp * y + cp * z);
        [cy * x - sy * z, y, sy * x + cy * z]
    }

    fn focal(canvas: egui::Rect) -> f32 {
        canvas.width().min(canvas.height()).max(1.0) * 1.35
    }

    fn project(&self, world: [f32; 3], canvas: egui::Rect) -> Option<Projected> {
        let point = self.rotate(std::array::from_fn(|i| world[i] - self.target[i]));
        let depth = self.distance - point[2];
        if !depth.is_finite() || depth < 1.0 {
            return None;
        }
        let scale = Self::focal(canvas) * self.zoom / depth;
        let center = canvas.center() + self.pan + egui::vec2(point[0], point[1]) * scale;
        (center.x.is_finite() && center.y.is_finite()).then_some(Projected {
            center,
            depth,
            scale: scale.clamp(0.08, 2.5),
        })
    }

    /// Intersect the pointer ray with the node's fixed Z plane. The resulting
    /// XY is the common graph position, so switching views preserves an edit.
    fn unproject(&self, screen: egui::Pos2, z: f32, canvas: egui::Rect) -> Option<egui::Pos2> {
        let ray = (screen - canvas.center() - self.pan) / (Self::focal(canvas) * self.zoom);
        let origin = self.inverse_rotate([0.0, 0.0, self.distance]);
        let direction = self.inverse_rotate([ray.x, ray.y, -1.0]);
        if direction[2].abs() < 0.02 {
            return None;
        }
        let t = (z - self.target[2] - origin[2]) / direction[2];
        let pos = egui::pos2(
            self.target[0] + origin[0] + direction[0] * t,
            self.target[1] + origin[1] + direction[1] * t,
        );
        (t > 0.0 && pos.x.is_finite() && pos.y.is_finite()).then_some(pos)
    }

    fn fit_graph(&mut self, graph: &Graph, canvas: egui::Rect) {
        let center = graph.bounds().center();
        self.target = [center.x, center.y, 0.0];
        let radius = graph
            .nodes
            .iter()
            .map(|node| {
                let p = world(node);
                ((p[0] - center.x).powi(2) + (p[1] - center.y).powi(2) + p[2].powi(2)).sqrt()
            })
            .fold(100.0_f32, f32::max);
        self.distance = radius * 3.0 + 300.0;
        self.pan = egui::Vec2::ZERO;
        self.zoom = 1.0;
        let bounds = graph
            .nodes
            .iter()
            .filter_map(|n| self.project(world(n), canvas))
            .fold(egui::Rect::NOTHING, |r, p| r.union(p.rect()));
        if bounds.is_finite() {
            self.zoom = ((canvas.width() - 48.0).max(1.0) / bounds.width().max(1.0))
                .min((canvas.height() - 48.0).max(1.0) / bounds.height().max(1.0))
                .clamp(0.08, 3.0);
            self.pan = (canvas.center() - bounds.center()) * self.zoom;
        }
        self.fitted = true;
    }

    fn zoom_at(&mut self, factor: f32, anchor: egui::Pos2, canvas: egui::Rect) {
        let before = self.zoom;
        self.zoom = (self.zoom * factor).clamp(0.08, 8.0);
        let anchor = anchor - canvas.center();
        self.pan = anchor - (anchor - self.pan) * (self.zoom / before);
    }
}

fn world(node: &Node) -> [f32; 3] {
    // Stable layers add spatial separation without maintaining a second graph
    // or changing the editor's authoritative layout and hierarchy.
    let z = match node.key {
        Key::Engine => -160.0,
        Key::Agent(0) => 0.0,
        Key::Agent(id) => (id % 4) as f32 * 70.0 - 105.0,
        Key::Program(_) => 180.0,
        Key::Run(_) => 320.0,
        Key::Launch(_) => -260.0,
        Key::Message(_) => 0.0,
    };
    [node.pos.x, node.pos.y, z]
}

impl Workspace {
    pub(super) fn paint_flow_3d(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        graph: &Graph,
        height: f32,
    ) {
        let (canvas, background) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(1.0), height.max(1.0)),
            egui::Sense::click_and_drag(),
        );
        if graph.nodes.is_empty() {
            return;
        }
        if !self.flow.camera.fitted {
            self.flow.camera.fit_graph(graph, canvas);
        }
        let points: BTreeMap<_, _> = graph
            .nodes
            .iter()
            .filter_map(|n| {
                self.flow
                    .camera
                    .project(world(n), canvas)
                    .map(|p| (n.key, p))
            })
            .collect();
        let painter = ui.painter().with_clip_rect(canvas);
        painter.rect_stroke(canvas, 6.0, egui::Stroke::new(1.0, ink.rule));
        let time = ui.input(|i| i.time) as f32;
        let mut selected = None;
        let mut moved = None;
        let mut edges: Vec<_> = graph
            .edges
            .iter()
            .filter_map(|edge| {
                if edge.message.is_some() && !self.flow.messages {
                    return None;
                }
                Some((edge, *points.get(&edge.from)?, *points.get(&edge.to)?))
            })
            .collect();
        edges.sort_by(|a, b| (b.1.depth + b.2.depth).total_cmp(&(a.1.depth + a.2.depth)));
        for (edge, from, to) in edges {
            let direction = (to.center - from.center).normalized();
            let start = from.center + direction * (46.0 * from.scale);
            let end = to.center - direction * (46.0 * to.scale);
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
                start,
                end - start,
                egui::Stroke::new(if edge.message.is_some() { 2.0 } else { 1.0 }, color),
            );
            let middle = start.lerp(end, 0.5)
                + egui::vec2(0.0, if edge.message.is_some() { -12.0 } else { 8.0 });
            let scale = (from.scale + to.scale) * 0.5;
            let labelled = focus && scale >= 0.55;
            if labelled {
                painter.text(
                    middle,
                    egui::Align2::CENTER_CENTER,
                    &edge.label,
                    egui::FontId::proportional((11.0 * scale).clamp(9.0, 14.0).round()),
                    if edge.message.is_some() {
                        ink.secondary
                    } else {
                        ink.faint
                    },
                );
            } else if edge.message.is_some() {
                painter.circle_filled(middle, 3.5, ink.secondary);
            }
            if edge.active {
                painter.circle_filled(start.lerp(end, (time * 0.45).fract()), 3.5, ink.accent);
            }
            if let Some(id) = edge.message {
                let hit = egui::Rect::from_center_size(
                    middle,
                    if labelled {
                        egui::vec2(110.0, 22.0)
                    } else {
                        egui::vec2(20.0, 20.0)
                    },
                )
                .intersect(canvas);
                if hit.is_positive() {
                    let response = ui.interact(
                        hit,
                        ui.id().with(("flow-3d-message", id)),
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
        }
        let mut nodes: Vec<_> = graph
            .nodes
            .iter()
            .filter_map(|n| points.get(&n.key).map(|p| (n, *p)))
            .collect();
        // Paint and register cards back-to-front: the visible front card also
        // owns pointer input where projected rectangles overlap.
        nodes.sort_by(|a, b| b.1.depth.total_cmp(&a.1.depth));
        for (node, point) in nodes {
            let rect = point.rect();
            if !rect.intersects(canvas) {
                continue;
            }
            let color = if node.status.to_ascii_lowercase().contains("failed")
                || node.status.to_ascii_lowercase().contains("cancelled")
            {
                ink.danger
            } else if node.active {
                ink.accent
            } else {
                ink.secondary
            };
            let picked = self.flow.selected == node.key;
            painter.rect_filled(rect, 10.0, ink.ground);
            painter.rect_stroke(
                rect,
                10.0,
                egui::Stroke::new(
                    if picked { 2.5 } else { 1.0 },
                    if picked { ink.accent } else { color },
                ),
            );
            if point.scale < 0.55 {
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
                        egui::pos2(rect.center().x, rect.top() + y * point.scale),
                        egui::Align2::CENTER_CENTER,
                        text,
                        egui::FontId::proportional((size * point.scale).clamp(9.0, 22.0).round()),
                        color,
                    );
                }
            }
            let response = ui.interact(
                rect.intersect(canvas),
                ui.id().with(("flow-3d-node", node.key)),
                egui::Sense::click_and_drag(),
            );
            if response.clicked() || response.drag_started_by(egui::PointerButton::Primary) {
                selected = Some(node.key);
            }
            if response.clicked() {
                self.agent_modal = if let Key::Agent(id) = node.key {
                    Some(id)
                } else {
                    None
                };
            }
            if response.dragged_by(egui::PointerButton::Primary) && !ui.input(|i| i.modifiers.shift)
            {
                let delta = ui.input(|i| i.pointer.delta());
                if delta != egui::Vec2::ZERO {
                    if let Some(pos) =
                        self.flow
                            .camera
                            .unproject(point.center + delta, world(node)[2], canvas)
                    {
                        moved = Some((node.key, pos));
                    }
                }
            }
            // Pan works even when a gesture starts over a card.
            if response.dragged_by(egui::PointerButton::Secondary)
                || response.dragged_by(egui::PointerButton::Middle)
                || response.dragged_by(egui::PointerButton::Primary)
                    && ui.input(|i| i.modifiers.shift)
            {
                self.flow.camera.pan += ui.input(|i| i.pointer.delta());
                self.flow_dirty = true;
            }
            response.on_hover_ui(|ui| {
                ui.label(format!(
                    "{}\n{}\n{}\nDrag to move; select to inspect and edit connections.",
                    node.title, node.detail, node.status
                ));
            });
        }
        if let Some(key) = selected {
            self.flow.selected = key;
            self.flow_dirty = true;
        }
        if let Some((key, pos)) = moved {
            self.move_flow_node(key, pos);
        }
        if background.dragged() {
            let delta = ui.input(|i| i.pointer.delta());
            if background.dragged_by(egui::PointerButton::Secondary)
                || background.dragged_by(egui::PointerButton::Middle)
                || ui.input(|i| i.modifiers.shift)
            {
                self.flow.camera.pan += delta;
            } else {
                self.flow.camera.yaw =
                    (self.flow.camera.yaw + delta.x * 0.006).clamp(-MAX_YAW, MAX_YAW);
                self.flow.camera.pitch =
                    (self.flow.camera.pitch - delta.y * 0.006).clamp(-MAX_PITCH, MAX_PITCH);
            }
            self.flow_dirty = true;
        }
        if background.double_clicked() {
            self.flow.camera.fit();
            self.flow_dirty = true;
        }
        if ui.rect_contains_pointer(canvas) {
            let (scroll, pinch, anchor) = ui.input(|i| {
                (
                    i.smooth_scroll_delta.y,
                    i.zoom_delta(),
                    i.pointer.hover_pos(),
                )
            });
            let factor = (scroll * 0.004).exp() * pinch;
            if factor != 1.0 {
                self.flow
                    .camera
                    .zoom_at(factor, anchor.unwrap_or(canvas.center()), canvas);
                self.flow_dirty = true;
            }
        }
        paint_axes(&painter, &self.flow.camera, canvas, ink);
        if graph.nodes.iter().any(|n| n.active) || graph.edges.iter().any(|e| e.active) {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
    }
}

fn paint_axes(painter: &egui::Painter, camera: &Camera, canvas: egui::Rect, ink: Ink) {
    if canvas.width() < 120.0 || canvas.height() < 120.0 {
        return;
    }
    let origin = canvas.left_bottom() + egui::vec2(42.0, -42.0);
    for (label, axis, color) in [
        ("X", [1.0, 0.0, 0.0], ink.secondary),
        ("Y", [0.0, 1.0, 0.0], ink.faint),
        ("Z", [0.0, 0.0, 1.0], ink.accent),
    ] {
        let axis = camera.rotate(axis);
        let delta = egui::vec2(axis[0], axis[1]) * 25.0;
        painter.arrow(origin, delta, egui::Stroke::new(1.0, color));
        painter.text(
            origin + delta * 1.35,
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(10.0),
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perspective_drag_returns_the_shared_layout_position_at_every_camera_limit() {
        let canvas = egui::Rect::from_min_size(egui::pos2(30.0, 60.0), egui::vec2(900.0, 700.0));
        for yaw in [-MAX_YAW, 0.35, MAX_YAW] {
            for pitch in [-MAX_PITCH, -0.24, MAX_PITCH] {
                let camera = Camera {
                    yaw,
                    pitch,
                    pan: egui::vec2(18.0, -26.0),
                    target: [120.0, 350.0, 0.0],
                    zoom: 1.6,
                    ..Camera::default()
                };
                for world in [[0.0, 140.0, -160.0], [240.0, 460.0, 320.0]] {
                    let screen = camera.project(world, canvas).unwrap();
                    let restored = camera.unproject(screen.center, world[2], canvas).unwrap();
                    assert!(
                        restored.distance(egui::pos2(world[0], world[1])) < 0.005,
                        "yaw={yaw} pitch={pitch}: {restored:?}"
                    );
                    let delta = egui::vec2(12.0, -8.0);
                    let moved = camera
                        .unproject(screen.center + delta, world[2], canvas)
                        .unwrap();
                    let projected = camera
                        .project([moved.x, moved.y, world[2]], canvas)
                        .unwrap();
                    assert!(projected.center.distance(screen.center + delta) < 0.005);
                }
            }
        }
    }

    #[test]
    fn camera_persistence_and_pointer_anchored_zoom_are_stable() {
        let mut camera = Camera {
            yaw: 0.7,
            pitch: 0.3,
            zoom: 1.2,
            pan: egui::vec2(32.0, -45.0),
            target: [120.0, 350.0, 0.0],
            fitted: true,
            ..Camera::default()
        };
        assert_eq!(Camera::restore(&camera.saved()).saved(), camera.saved());
        assert!(!Camera::restore(&json!({"zoom": 1.0e100})).fitted);
        assert_eq!(Mode::restore(&Mode::ThreeD.saved()), Mode::ThreeD);
        assert_eq!(Mode::restore(&Value::Null), Mode::TwoD);
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let p = [120.0, 300.0, 105.0];
        let anchor = camera.project(p, canvas).unwrap().center;
        camera.zoom_at(1.7, anchor, canvas);
        assert!(camera.project(p, canvas).unwrap().center.distance(anchor) < 0.001);
        camera.fit();
        assert!(!camera.fitted);
        assert_eq!(camera.pan, egui::Vec2::ZERO);
    }

    fn text_rect(shape: &egui::Shape, text: &str) -> Option<egui::Rect> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == text => {
                Some(t.galley.rect.translate(t.pos.to_vec2()))
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_rect(s, text)),
            _ => None,
        }
    }

    fn button(pos: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn frame(
        ctx: &egui::Context,
        workspace: &mut Workspace,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut graph = Graph::from_workspace(workspace, &runs::Desk::default());
        workspace.sync_flow_positions(&mut graph);
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100.0, 900.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    workspace.flow.mode.selector(ui);
                    if workspace.flow.mode.is_3d() {
                        workspace.paint_flow_3d(ui, Ink::load(), &graph, 750.0);
                    } else {
                        workspace.paint_flow(ui, Ink::load(), &graph, 750.0);
                    }
                });
            },
        )
    }

    fn click(ctx: &egui::Context, workspace: &mut Workspace, pos: egui::Pos2) {
        frame(ctx, workspace, vec![egui::Event::PointerMoved(pos)]);
        frame(
            ctx,
            workspace,
            vec![button(pos, egui::PointerButton::Primary, true)],
        );
        frame(
            ctx,
            workspace,
            vec![button(pos, egui::PointerButton::Primary, false)],
        );
    }

    fn label(output: &egui::FullOutput, text: &str) -> egui::Pos2 {
        output
            .shapes
            .iter()
            .find_map(|s| text_rect(&s.shape, text))
            .unwrap_or_else(|| panic!("missing {text}"))
            .center()
    }

    #[test]
    fn three_d_selects_nodes_messages_and_moves_the_same_graph_as_two_d() {
        let temp = super::super::super::tests::Temp::new("flow-3d-interactions");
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
        workspace.flow.mode = Mode::ThreeD;
        let ctx = crate::test_context();
        for (title, key) in [
            ("Author", Key::Agent(1)),
            ("#1 · queued", Key::Message(1)),
            ("Rebis engine", Key::Engine),
        ] {
            let output = frame(&ctx, &mut workspace, vec![]);
            click(&ctx, &mut workspace, label(&output, title));
            assert_eq!(workspace.flow.selected, key);
            let expected_modal = if let Key::Agent(id) = key {
                Some(id)
            } else {
                None
            };
            assert_eq!(workspace.agent_modal, expected_modal);
        }
        let output = frame(&ctx, &mut workspace, vec![]);
        let start = label(&output, "Author");
        let old = workspace.flow.positions[&Key::Agent(1)];
        let yaw = workspace.flow.camera.yaw;
        frame(&ctx, &mut workspace, vec![egui::Event::PointerMoved(start)]);
        frame(
            &ctx,
            &mut workspace,
            vec![button(start, egui::PointerButton::Primary, true)],
        );
        let end = start + egui::vec2(65.0, -35.0);
        frame(&ctx, &mut workspace, vec![egui::Event::PointerMoved(end)]);
        frame(
            &ctx,
            &mut workspace,
            vec![button(end, egui::PointerButton::Primary, false)],
        );
        assert!(workspace.flow.positions[&Key::Agent(1)].distance(old) > 20.0);
        assert_eq!(
            workspace.flow.camera.yaw, yaw,
            "node drag must not rotate background"
        );
        assert_eq!(workspace.flow.selected, Key::Agent(1));
        let moved = workspace.flow.positions[&Key::Agent(1)];
        workspace.flow.mode = Mode::TwoD;
        let output = frame(&ctx, &mut workspace, vec![]);
        click(&ctx, &mut workspace, label(&output, "Author"));
        assert_eq!(workspace.flow.selected, Key::Agent(1));
        assert_eq!(workspace.flow.positions[&Key::Agent(1)], moved);
        let graph = Graph::from_workspace(&workspace, &runs::Desk::default());
        assert_eq!(
            graph
                .nodes
                .iter()
                .find(|n| n.key == Key::Agent(1))
                .unwrap()
                .pos,
            moved
        );
        workspace.flow.mode = Mode::ThreeD;
        workspace.flow.messages = false;
        let output = frame(&ctx, &mut workspace, vec![]);
        assert!(!output
            .shapes
            .iter()
            .any(|s| text_rect(&s.shape, "#1 · queued").is_some()));
    }

    #[test]
    fn labeled_dropdown_switches_modes_and_background_navigation_preserves_layout() {
        let temp = super::super::super::tests::Temp::new("flow-3d-navigation");
        let mut workspace = temp.workspace();
        let ctx = crate::test_context();
        let output = frame(&ctx, &mut workspace, vec![]);
        label(&output, "Graph view");
        click(&ctx, &mut workspace, label(&output, "2D"));
        let output = frame(&ctx, &mut workspace, vec![]);
        click(&ctx, &mut workspace, label(&output, "3D"));
        assert_eq!(workspace.flow.mode, Mode::ThreeD);
        frame(&ctx, &mut workspace, vec![]);
        let positions = workspace.flow.positions.clone();
        let start = egui::pos2(1030.0, 700.0);
        for button_kind in [
            egui::PointerButton::Primary,
            egui::PointerButton::Secondary,
            egui::PointerButton::Middle,
        ] {
            let before = workspace.flow.camera.saved();
            frame(&ctx, &mut workspace, vec![egui::Event::PointerMoved(start)]);
            frame(&ctx, &mut workspace, vec![button(start, button_kind, true)]);
            let end = start + egui::vec2(35.0, -25.0);
            frame(&ctx, &mut workspace, vec![egui::Event::PointerMoved(end)]);
            frame(&ctx, &mut workspace, vec![button(end, button_kind, false)]);
            assert_ne!(
                workspace.flow.camera.saved(),
                before,
                "navigation {button_kind:?}"
            );
            assert_eq!(workspace.flow.positions, positions);
        }
        let zoom = workspace.flow.camera.zoom;
        frame(&ctx, &mut workspace, vec![egui::Event::Zoom(1.3)]);
        assert!(workspace.flow.camera.zoom > zoom);
        let output = frame(&ctx, &mut workspace, vec![]);
        click(&ctx, &mut workspace, label(&output, "3D"));
        let output = frame(&ctx, &mut workspace, vec![]);
        click(&ctx, &mut workspace, label(&output, "2D"));
        assert_eq!(workspace.flow.mode, Mode::TwoD);
        assert_eq!(workspace.flow.positions, positions);
    }
}
