//! The canvas: elements, cables, and the pointer work over them.
//!
//! Draws from [`crate::spec::Graph`] and emits [`super::Intent`]. It holds
//! only what a *gesture in progress* needs — what is being dragged, what
//! cable is half-made — because everything durable belongs to the model.

use crate::spec::{cost, Element, Graph, NodeId};
use crate::ui::{theme::Ink, Intent};
use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};

/// The transient state of a gesture.
pub struct Canvas {
    /// A cable being pulled from an outlet.
    pulling: Option<(NodeId, usize)>,
    /// Where a drag started, so a move is relative.
    dragging: Option<(NodeId, Vec2)>,
    pub selected: Option<NodeId>,
    pub scroll: Vec2,
    /// View scale. Gear coordinates remain in world units while the camera
    /// can zoom from a full-system overview to close-up wiring work.
    pub zoom: f32,
    /// Whether the system is running, so the faces move.
    pub live: bool,
    /// A clock the faces read: platters turn, scopes travel, a loop
    /// chases its own tail. One value, shared, so nothing drifts out of
    /// step with anything else.
    pub phase: f32,
    /// A knob being turned right now.
    turning: Option<crate::ui::controls::Turning>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            pulling: None,
            dragging: None,
            selected: None,
            scroll: Vec2::ZERO,
            zoom: 1.0,
            live: false,
            phase: 0.0,
            turning: None,
        }
    }
}

const GRID: f32 = 24.0;

/// How big an element is — see [`crate::ui::card::size`], where the
/// argument for the sizes lives.
fn size_of(kind: &Element) -> Vec2 {
    crate::ui::card::size(kind)
}

impl Canvas {
    /// Draw the canvas and collect what the pointer did.
    pub fn show(&mut self, ui: &mut egui::Ui, graph: &Graph, ink: Ink) -> Vec<Intent> {
        let mut intents = Vec::new();
        if self.live {
            // Only while something is running: a floor that animates at
            // rest is a floor that keeps a laptop warm for nothing.
            self.phase += ui.input(|i| i.stable_dt).min(0.05) * 2.4;
            ui.ctx().request_repaint();
        }
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let zoom_delta = ui.input(|i| i.zoom_delta());
        let (wheel, ctrl) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers.ctrl));
        let wheel_zoom = if ctrl && wheel.y.abs() > 0.1 {
            (1.0 + wheel.y * 0.0015).clamp(0.75, 1.35)
        } else {
            1.0
        };
        let factor = (zoom_delta * wheel_zoom).clamp(0.5, 2.0);
        if response.hovered() && factor != 1.0 {
            let pointer = ui
                .ctx()
                .pointer_latest_pos()
                .unwrap_or_else(|| rect.center());
            let world = (pointer - rect.min - self.scroll) / self.zoom.max(0.01);
            self.zoom = (self.zoom * factor).clamp(0.5, 3.0);
            self.scroll = pointer - rect.min - world * self.zoom;
        }
        if response.hovered() && !ctrl && wheel != Vec2::ZERO {
            self.scroll += wheel;
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, ink.paper);
        self.grid(&painter, rect, ink);
        painter.text(
            rect.right_bottom() - Vec2::new(8.0, 8.0),
            egui::Align2::RIGHT_BOTTOM,
            format!(
                "{}%  ·  drag to pan  ·  ctrl+wheel to zoom",
                (self.zoom * 100.0).round() as u32
            ),
            egui::FontId::proportional(11.5),
            ink.faint,
        );

        // ── cables under everything ──────────────────────────────────
        for wire in &graph.wires {
            let (Some(a), Some(b)) = (graph.node(wire.from), graph.node(wire.to)) else {
                continue;
            };
            let from = self.outlet_pos(rect, a, wire.out);
            let to = self.inlet_pos(rect, b, wire.inlet);
            let backward = to.x < from.x;
            self.cable(&painter, from, to, backward, ink);
        }

        // ── elements ──────────────────────────────────────────────
        for node in &graph.nodes {
            let size = size_of(&node.element);
            let at = rect.min + self.scroll + Vec2::new(node.x, node.y) * self.zoom;
            let size = size * self.zoom;
            let plate = Rect::from_min_size(at, size);
            if !rect.intersects(plate) {
                continue;
            }
            let price = cost::of_node(graph, node.id);
            let picked = self.selected == Some(node.id);

            // the chassis: an outline, because definition on a light floor
            // comes from a drawn line rather than from a fill
            let silhouette = shape_points(plate, &node.element);
            painter.add(egui::Shape::convex_polygon(
                silhouette.clone(),
                ink.panel,
                Stroke::NONE,
            ));
            painter.add(egui::Shape::closed_line(
                silhouette,
                Stroke::new(
                    if picked { 1.8 } else { 1.2 },
                    if picked { ink.gold } else { ink.ink },
                ),
            ));
            if matches!(node.element, Element::Component { .. }) {
                let inset = (plate.width().min(plate.height()) * 0.16).max(5.0);
                painter.rect_stroke(
                    plate.shrink(inset),
                    0.0,
                    Stroke::new(1.0, if picked { ink.gold } else { ink.dim }),
                );
            }
            // the type strip
            let strip = Rect::from_min_size(plate.min, Vec2::new(size.x, 15.0 * self.zoom));
            painter.rect_filled(strip, 0.0, ink.sunk);
            painter.line_segment(
                [strip.left_bottom(), strip.right_bottom()],
                Stroke::new(1.0, ink.ink),
            );
            // the icon, then what it does, then what it is
            crate::ui::card::icon(
                &painter,
                strip.left_center() + Vec2::new(9.0, 0.0),
                4.5,
                &node.element,
                ink,
            );
            painter.text(
                strip.left_center() + Vec2::new(17.0, 0.0),
                egui::Align2::LEFT_CENTER,
                format!(
                    "{}  {} → {}",
                    node.element.kind(),
                    node.element.gives().label(),
                    node.element.accepts().label()
                ),
                egui::FontId::proportional(10.5),
                ink.faint,
            );
            // the price, in the one colour that means money
            painter.text(
                strip.right_center() - Vec2::new(5.0, 0.0),
                egui::Align2::RIGHT_CENTER,
                if price.is_free() {
                    "free".to_string()
                } else {
                    format!("{}", price.fires)
                },
                egui::FontId::monospace(10.5),
                ink.price(price.fires),
            );
            // the face: the gear itself, which is the fastest way to read
            // a floor — a mixer has faders, a loop has a footswitch
            let face = Rect::from_min_max(
                Pos2::new(plate.left(), strip.bottom()),
                Pos2::new(plate.right(), plate.bottom() - 15.0 * self.zoom),
            );
            // The face is a real element, not a text placeholder: the
            // original controls (knobs, faders, switches and meters) remain
            // visible and line up with the hit areas below.
            crate::ui::card::draw(&painter, face, &node.element, ink, self.live, self.phase);
            // the nameplate along the bottom
            let name_strip = Rect::from_min_max(
                Pos2::new(plate.left(), plate.bottom() - 15.0 * self.zoom),
                plate.max,
            );
            painter.rect_filled(name_strip, 0.0, ink.sunk);
            painter.line_segment(
                [name_strip.left_top(), name_strip.right_top()],
                Stroke::new(1.0, ink.ink),
            );
            painter.text(
                name_strip.center(),
                egui::Align2::CENTER_CENTER,
                node.name(),
                egui::FontId::proportional(11.5),
                ink.ink,
            );

            // ── the body a pointer can grab ──────────────────────────
            let id = ui.id().with(node.id);
            let hit = ui.interact(plate, id, Sense::click_and_drag());
            hit.clone().on_hover_text(format!(
                "{}\n{}\n{} → {}",
                node.element.kind(),
                node.element.blurb(),
                node.element.gives().label(),
                node.element.accepts().label()
            ));
            if hit.clicked() {
                self.selected = Some(node.id);
                intents.push(Intent::Select(Some(node.id)));
            }
            if hit.drag_started() {
                self.dragging = Some((node.id, hit.interact_pointer_pos().unwrap_or(at) - at));
            }
            if hit.dragged() {
                if let (Some((dragging, grab)), Some(p)) =
                    (self.dragging, hit.interact_pointer_pos())
                {
                    if dragging == node.id {
                        let local = (p - grab - rect.min - self.scroll) / self.zoom.max(0.01);
                        intents.push(Intent::Move {
                            id: node.id,
                            x: (local.x / GRID).round() * GRID,
                            y: (local.y / GRID).round() * GRID,
                        });
                    }
                }
            }
            if hit.drag_stopped() {
                self.dragging = None;
            }

            // ── the controls, which really turn ─────────────────────
            //
            // Over the face and under the ports, so a cable is never lost
            // behind a knob — a port you cannot reach is a worse failure
            // than a knob you have to aim at.
            let face_size = Vec2::new(face.width(), face.height()) / self.zoom.max(0.01);
            for (ci, control) in crate::ui::controls::of(&node.element, face_size)
                .into_iter()
                .enumerate()
            {
                let spot = Rect::from_min_size(
                    face.min + control.at.min.to_vec2() * self.zoom,
                    control.at.size() * self.zoom,
                );
                let hit = ui.interact(spot, id.with(("knob", ci)), Sense::click_and_drag());
                if hit.hovered() || self.turning.map(|t| t.node) == Some(node.id) {
                    painter.rect_filled(spot, 2.0, ink.gold.gamma_multiply(0.10));
                }
                if hit.drag_started() {
                    self.turning = Some(crate::ui::controls::Turning {
                        node: node.id,
                        knob: control.knob,
                        from: crate::ui::controls::value(&node.element, control.knob),
                        vertical: control.vertical,
                    });
                }
                if hit.dragged() {
                    if let Some(turning) = self.turning {
                        if turning.node == node.id && turning.knob == control.knob {
                            let delta = if control.vertical {
                                hit.drag_delta().y * 3.0
                            } else {
                                hit.drag_delta().x * 3.0
                            };
                            // From where the knob is NOW rather than from
                            // where the drag began: each frame applies its
                            // own step, so accumulating twice would make a
                            // knob leap.
                            let now = crate::ui::controls::value(&node.element, control.knob);
                            let notch = crate::ui::controls::notch_from_drag(
                                now,
                                delta,
                                control.vertical,
                                control.knob,
                            );
                            intents.push(Intent::Turn {
                                id: node.id,
                                knob: control.knob,
                                notch,
                            });
                            // what it is doing, beside the hand
                            if let Some(p) = hit.interact_pointer_pos() {
                                let text = control.knob.reads(notch);
                                let where_ = p + Vec2::new(14.0, -10.0);
                                let box_ = painter
                                    .text(
                                        where_,
                                        egui::Align2::LEFT_CENTER,
                                        &text,
                                        egui::FontId::monospace(10.5),
                                        ink.paper,
                                    )
                                    .expand(3.0);
                                painter.rect_filled(box_, 1.5, ink.gold);
                                painter.text(
                                    where_,
                                    egui::Align2::LEFT_CENTER,
                                    text,
                                    egui::FontId::monospace(10.5),
                                    ink.paper,
                                );
                            }
                        }
                    }
                }
                if hit.drag_stopped() {
                    self.turning = None;
                }
                // A click steps it on, for anyone who would rather tap
                // than drag — the same value, reached another way.
                if hit.clicked() {
                    let now = crate::ui::controls::value(&node.element, control.knob);
                    intents.push(Intent::Turn {
                        id: node.id,
                        knob: control.knob,
                        notch: control.knob.next(now),
                    });
                }
                hit.on_hover_text(
                    control
                        .knob
                        .reads(crate::ui::controls::value(&node.element, control.knob)),
                );
            }

            // ── ports ───────────────────────────────────────────────
            for inlet in 0..node.element.inlets() {
                let p = self.inlet_pos(rect, node, inlet);
                let r = Rect::from_center_size(p, Vec2::splat(11.0 * self.zoom));
                painter.circle_filled(p, 5.5 * self.zoom, ink.panel);
                painter.circle_stroke(p, 5.5 * self.zoom, Stroke::new(1.3, ink.ink));
                let hit = ui.interact(r, id.with(("in", inlet)), Sense::click());
                if hit.clicked() {
                    match self.pulling.take() {
                        // finishing a cable
                        Some((from, out)) if from != node.id => intents.push(Intent::Connect {
                            from,
                            out,
                            to: node.id,
                            inlet,
                        }),
                        // clicking an inlet with nothing in hand unplugs it
                        _ => intents.push(Intent::Disconnect { at: node.id, inlet }),
                    }
                }
            }
            for out in 0..node.element.outlets() {
                let p = self.outlet_pos(rect, node, out);
                let r = Rect::from_center_size(p, Vec2::splat(11.0 * self.zoom));
                let pulling = self.pulling == Some((node.id, out));
                painter.circle_filled(
                    p,
                    5.5 * self.zoom,
                    if pulling { ink.gold } else { ink.panel },
                );
                painter.circle_stroke(p, 5.5 * self.zoom, Stroke::new(1.3, ink.ink));
                if ui
                    .interact(r, id.with(("out", out)), Sense::click())
                    .clicked()
                {
                    self.pulling = Some((node.id, out));
                }
            }
        }

        // ── the cable in hand ────────────────────────────────────────
        if let Some((from, out)) = self.pulling {
            if let (Some(node), Some(p)) = (graph.node(from), ui.ctx().pointer_latest_pos()) {
                let a = self.outlet_pos(rect, node, out);
                painter.line_segment([a, p], Stroke::new(1.4, ink.gold));
            }
            if response.clicked() {
                // clicking empty floor drops it
                self.pulling = None;
            }
        } else if response.clicked() {
            self.selected = None;
            intents.push(Intent::Select(None));
        }
        if response.dragged() && self.dragging.is_none() {
            self.scroll += response.drag_delta();
        }
        intents
    }

    fn grid(&self, painter: &egui::Painter, rect: Rect, ink: Ink) {
        let fine = Color32::from_rgba_unmultiplied(ink.rule.r(), ink.rule.g(), ink.rule.b(), 40);
        let coarse = Color32::from_rgba_unmultiplied(ink.rule.r(), ink.rule.g(), ink.rule.b(), 90);
        let grid = (GRID * self.zoom).max(6.0);
        let ox = self.scroll.x.rem_euclid(grid);
        let oy = self.scroll.y.rem_euclid(grid);
        let mut x = rect.min.x + ox;
        let mut i = 0;
        while x < rect.max.x {
            let heavy = ((x - rect.min.x - ox) / grid).round() as i32 % 5 == 0;
            painter.line_segment(
                [Pos2::new(x, rect.min.y), Pos2::new(x, rect.max.y)],
                Stroke::new(1.0, if heavy { coarse } else { fine }),
            );
            x += grid;
            i += 1;
            if i > 400 {
                break;
            }
        }
        let mut y = rect.min.y + oy;
        i = 0;
        while y < rect.max.y {
            let heavy = ((y - rect.min.y - oy) / grid).round() as i32 % 5 == 0;
            painter.line_segment(
                [Pos2::new(rect.min.x, y), Pos2::new(rect.max.x, y)],
                Stroke::new(1.0, if heavy { coarse } else { fine }),
            );
            y += grid;
            i += 1;
            if i > 400 {
                break;
            }
        }
    }

    /// A cable. Backward means a loop, which is drawn over the top in gold
    /// because it is the one structural thing worth catching the eye.
    fn cable(&self, painter: &egui::Painter, a: Pos2, b: Pos2, backward: bool, ink: Ink) {
        let colour = if backward { ink.gold } else { ink.dim };
        let width = if backward { 1.8 } else { 1.4 };
        let lift = if backward { -70.0 * self.zoom } else { 0.0 };
        let dx = (b.x - a.x).abs().max(46.0) * 0.55;
        let points = [
            a,
            Pos2::new(a.x + dx, a.y + lift),
            Pos2::new(b.x - dx, b.y + lift),
            b,
        ];
        let curve = egui::epaint::CubicBezierShape::from_points_stroke(
            points,
            false,
            Color32::TRANSPARENT,
            Stroke::new(width, colour),
        );
        painter.add(curve);
    }

    /// Where a unit's editor should sit: beside it, flipping to the other
    /// side when it would leave the window. Anchored to the element
    /// because that is the thing being edited — a panel across the room
    /// makes you look at one place and type in another.
    pub fn editor_anchor(&self, ctx: &egui::Context, node: &crate::spec::Node) -> Pos2 {
        let screen = ctx.screen_rect();
        let size = size_of(&node.element);
        // The floor starts after the palette; close enough for an anchor, and
        // the flip below covers the rest.
        let origin = Pos2::new(screen.min.x + 150.0, screen.min.y + 27.0);
        let right = origin.x + self.scroll.x + node.x * self.zoom + size.x * self.zoom + 10.0;
        let x = if right + 250.0 > screen.max.x - 300.0 {
            (origin.x + self.scroll.x + node.x * self.zoom - 250.0).max(screen.min.x + 154.0)
        } else {
            right
        };
        let y = (origin.y + self.scroll.y + node.y * self.zoom)
            .clamp(screen.min.y + 30.0, screen.max.y - 300.0);
        Pos2::new(x, y)
    }

    fn inlet_pos(&self, rect: Rect, node: &crate::spec::Node, inlet: usize) -> Pos2 {
        let size = size_of(&node.element);
        let n = node.element.inlets().max(1);
        rect.min
            + self.scroll
            + Vec2::new(node.x, node.y) * self.zoom
            + Vec2::new(
                0.0,
                (15.0 + (size.y - 15.0) * (inlet as f32 + 1.0) / (n as f32 + 1.0)) * self.zoom,
            )
    }

    fn outlet_pos(&self, rect: Rect, node: &crate::spec::Node, out: usize) -> Pos2 {
        let size = size_of(&node.element);
        let n = node.element.outlets().max(1);
        rect.min
            + self.scroll
            + Vec2::new(node.x, node.y) * self.zoom
            + Vec2::new(
                size.x * self.zoom,
                (15.0 + (size.y - 15.0) * (out as f32 + 1.0) / (n as f32 + 1.0)) * self.zoom,
            )
    }
}

/// A silhouette is a second, visual type system. Cards remain easy to hit,
/// but their outline tells a person what kind of thing they are before they
/// read the label.
fn shape_points(rect: Rect, kind: &Element) -> Vec<Pos2> {
    let c = rect.center();
    let l = rect.left();
    let r = rect.right();
    let t = rect.top();
    let b = rect.bottom();
    let cut = (rect.width().min(rect.height()) * 0.14).max(4.0);
    match kind {
        // A request enters as a round signal.
        Element::Source { .. } => (0..16)
            .map(|i| {
                let a = i as f32 * std::f32::consts::TAU / 16.0;
                c + Vec2::new(
                    a.cos() * rect.width() * 0.48,
                    a.sin() * rect.height() * 0.48,
                )
            })
            .collect(),
        // An answer leaves as a forward-facing monitor/trapezoid.
        Element::Out => vec![
            Pos2::new(l, t + cut),
            Pos2::new(r - cut, t),
            Pos2::new(r, c.y),
            Pos2::new(r - cut, b),
            Pos2::new(l, b - cut),
        ],
        // A single model pass is deliberately plain and direct.
        Element::Agent { .. } => vec![
            Pos2::new(l, t),
            Pos2::new(r, t),
            Pos2::new(r, b),
            Pos2::new(l, b),
        ],
        // A generated program has six sides: it can branch into structure.
        Element::Author { .. } => vec![
            Pos2::new(l + cut, t),
            Pos2::new(r - cut, t),
            Pos2::new(r, c.y),
            Pos2::new(r - cut, b),
            Pos2::new(l + cut, b),
            Pos2::new(l, c.y),
        ],
        // A panel is a wide, stepped console.
        Element::Panel { .. } => vec![
            Pos2::new(l, t + cut),
            Pos2::new(l + cut, t),
            Pos2::new(r - cut * 2.0, t),
            Pos2::new(r - cut, t + cut),
            Pos2::new(r, t + cut),
            Pos2::new(r, b - cut),
            Pos2::new(r - cut, b),
            Pos2::new(l + cut, b),
            Pos2::new(l, b - cut),
        ],
        // Escalation is a decision point.
        Element::Escalate { .. } => vec![
            c + Vec2::new(0.0, -rect.height() * 0.5),
            c + Vec2::new(rect.width() * 0.5, 0.0),
            c + Vec2::new(0.0, rect.height() * 0.5),
            c + Vec2::new(-rect.width() * 0.5, 0.0),
        ],
        // Verification has a shield-like point at its base.
        Element::Verify { .. } => vec![
            Pos2::new(l + cut, t),
            Pos2::new(r - cut, t),
            Pos2::new(r, t + cut),
            Pos2::new(r - cut, b - cut),
            Pos2::new(c.x, b),
            Pos2::new(l + cut, b - cut),
            Pos2::new(l, t + cut),
        ],
        // Refinement is a loop with no sharp entry or exit.
        Element::Refine { .. } => (0..12)
            .map(|i| {
                let a = i as f32 * std::f32::consts::TAU / 12.0;
                c + Vec2::new(
                    a.cos() * rect.width() * 0.48,
                    a.sin() * rect.height() * 0.48,
                )
            })
            .collect(),
        // A router is a directional hexagon.
        Element::Router { .. } => vec![
            Pos2::new(l, t + cut),
            Pos2::new(r - cut, t),
            Pos2::new(r, c.y),
            Pos2::new(r - cut, b),
            Pos2::new(l, b - cut),
            Pos2::new(l + cut, c.y),
        ],
        // Memory has an arch, a visual cue for retrieval.
        Element::Recall { .. } => vec![
            Pos2::new(l, b),
            Pos2::new(l, t + cut),
            Pos2::new(l + cut, t),
            Pos2::new(r - cut, t),
            Pos2::new(r, t + cut),
            Pos2::new(r, b),
        ],
        // Keep is a tagged document.
        Element::Keep => vec![
            Pos2::new(l, t),
            Pos2::new(r - cut, t),
            Pos2::new(r, t + cut),
            Pos2::new(r, b),
            Pos2::new(l, b),
        ],
        // Private work is sealed in a capsule.
        Element::Private => (0..8)
            .map(|i| {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                c + Vec2::new(
                    a.cos() * rect.width() * 0.48,
                    a.sin() * rect.height() * 0.34,
                )
            })
            .collect(),
        // A recorder is a tape window: a narrow trapezoid.
        Element::Recorder { .. } => vec![
            Pos2::new(l + cut, t),
            Pos2::new(r - cut, t),
            Pos2::new(r, b - cut),
            Pos2::new(r - cut, b),
            Pos2::new(l + cut, b),
            Pos2::new(l, b - cut),
        ],
        // Policies are applied in a slanted chain.
        Element::Policy(_) => vec![
            Pos2::new(l + cut, t),
            Pos2::new(r, t),
            Pos2::new(r - cut, b),
            Pos2::new(l, b),
        ],
        // A nested system is a square-within-a-square.
        Element::Component { .. } => vec![
            Pos2::new(l + cut, t),
            Pos2::new(r - cut, t),
            Pos2::new(r, t + cut),
            Pos2::new(r, b - cut),
            Pos2::new(r - cut, b),
            Pos2::new(l + cut, b),
            Pos2::new(l, b - cut),
            Pos2::new(l, t + cut),
        ],
    }
}
