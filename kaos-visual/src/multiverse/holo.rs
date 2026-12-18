//! The Hologram: the multiverse projected as light above a plate.
//!
//! The other pictures are drawn on paper; this one is a projection you walk
//! around. Each multiverse stands on its own projector plate. Its universes
//! float above it as platforms of light, their Gods as rings above those, and
//! the agents as points orbiting their God. Every body hangs on a thin beam
//! from the one it grew from, so the chain is read as height and containment
//! as orbit. Live work is the only bright red: it glows, and it pulses.
//! Facts in flight arc between bodies as light, with packets travelling the
//! arc. Bonds between universes are dashed arcs over the plate.
//!
//! The look is the brand's, not a borrowed sci-fi palette: one red ink on the
//! theme's ground, with scanlines, a sweep and a little flicker to say
//! "projection". Drag to orbit, scroll to come closer, click a body to fly to
//! it and open its card, double-click for its controls, right-click or Escape
//! to fly back out. Like the other pictures it reads nothing and changes
//! nothing: every gesture leaves as an [`Action`].

use eframe::egui::{self, Color32, Pos2, Rect, Stroke};

use super::super::Inspector;
use super::{Action, Grove, Layers, Limb, Spot};
use crate::theme::Ink;

/// How far each generation floats above the one it grew from.
const RISE: [f32; 7] = [0.0, 0.46, 0.34, 0.22, 0.14, 0.1, 0.08];
/// The widest ring a body's children may orbit on, by the body's depth.
const ORBIT: [f32; 7] = [0.95, 0.34, 0.12, 0.05, 0.022, 0.012, 0.008];
/// How many generations are drawn; deeper bodies are a fly-in away.
const DEEPEST: usize = 6;
/// How strongly depth shrinks what is far: a projection seen from across the
/// room, not through a wide lens. Scaled by the stage's size, so a wide
/// multiverse is not distorted more than a small one.
const PERSPECTIVE: f32 = 0.24;
const GOLDEN_ANGLE: f32 = 2.399_963;
/// How long a flight between views takes, in seconds.
const FLIGHT: f64 = 0.7;
/// Pitch limits: from nearly side-on to nearly straight down.
const PITCH: (f32, f32) = (0.16, 1.3);

/// Where the eye is: turned about the stage, tipped down onto it, how close,
/// and the point it looks at.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Eye {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    at: [f32; 3],
    /// Where the projection's centre sits in the frame, as a fraction of the
    /// frame from its middle; set by fitting, zero when flown to a body.
    pan: [f32; 2],
}

impl Default for Eye {
    fn default() -> Self {
        Self {
            yaw: 0.6,
            pitch: 0.62,
            zoom: 1.0,
            at: [0.0, 0.35, 0.0],
            pan: [0.0, 0.0],
        }
    }
}

pub(crate) struct Holo {
    eye: Eye,
    /// A flight in progress: where it began, where it goes, when it began.
    flight: Option<(Eye, Eye, f64)>,
    /// The body flown to, if any.
    focus: Option<Spot>,
    hovered: Option<Spot>,
    card: Option<(Spot, Pos2)>,
    /// The projection turns slowly by itself until the hand takes it.
    pub(crate) spin: bool,
    /// Only bodies with live work in them stay bright.
    pub(crate) live_only: bool,
    /// When the hand last moved the view; the turn resumes a while after.
    touched: f64,
    last: Option<f64>,
    /// Frame the whole projection on the next paint.
    fit_pending: bool,
    /// The zoom of the whole view, so flying to a body is relative to it.
    home: f32,
}

impl Default for Holo {
    fn default() -> Self {
        Self {
            eye: Eye::default(),
            flight: None,
            focus: None,
            hovered: None,
            card: None,
            spin: true,
            live_only: false,
            touched: f64::NEG_INFINITY,
            last: None,
            fit_pending: true,
            home: 1.0,
        }
    }
}

/// A body once placed on the stage.
struct Node<'a> {
    limb: &'a Limb,
    at: [f32; 3],
    parent: Option<usize>,
    depth: usize,
    /// Working bodies under and including this one.
    live: usize,
    /// The radius its children orbit on (zero for a leaf).
    orbit: f32,
}

fn live_under(limb: &Limb, depth: usize) -> usize {
    usize::from(limb.hot)
        + if depth >= DEEPEST {
            0
        } else {
            limb.children.iter().map(|c| live_under(c, depth + 1)).sum()
        }
}

/// A stable angle for a body, so the projection does not reshuffle when the
/// chain changes elsewhere.
fn turn_of(spot: &Spot) -> f32 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    spot.hash(&mut h);
    (h.finish() % 10_000) as f32 / 10_000.0 * std::f32::consts::TAU
}

/// Place every body: multiverses on a ring of plates, children orbiting the
/// body they grew from, each generation higher. A child ring is never wider
/// than half the gap to the body's siblings, so orbits do not cross.
fn stage<'a>(roots: &[&'a Limb]) -> Vec<Node<'a>> {
    let mut nodes = Vec::with_capacity(roots.iter().map(|r| r.count()).sum());
    let n = roots.len();
    let ring = if n > 1 { 1.25 } else { 0.0 };
    let room = if n > 1 {
        2.0 * ring * (std::f32::consts::PI / n as f32).sin()
    } else {
        f32::INFINITY
    };
    // A plate is as wide as what it carries: a sandbox with one universe does
    // not stand on the same disc as a multiverse with forty.
    let largest = roots.iter().map(|r| r.count()).max().unwrap_or(1) as f32;
    for (i, root) in roots.iter().enumerate() {
        let a = i as f32 / n.max(1) as f32 * std::f32::consts::TAU;
        let share = (root.count() as f32 / largest).sqrt().max(0.25);
        place(
            root,
            [ring * a.cos(), 0.0, ring * a.sin()],
            None,
            0,
            room.min(2.2 * share),
            &mut nodes,
        );
    }
    nodes
}

/// How far the stage reaches from its middle, across the floor.
fn extent(nodes: &[Node]) -> f32 {
    let n = nodes.len().max(1) as f32;
    let (cx, cz) = (
        nodes.iter().map(|node| node.at[0]).sum::<f32>() / n,
        nodes.iter().map(|node| node.at[2]).sum::<f32>() / n,
    );
    nodes
        .iter()
        .map(|node| {
            ((node.at[0] - cx).powi(2) + (node.at[2] - cz).powi(2)).sqrt() + node.orbit * 1.2
        })
        .fold(0.5, f32::max)
}

fn place<'a>(
    limb: &'a Limb,
    at: [f32; 3],
    parent: Option<usize>,
    depth: usize,
    room: f32,
    nodes: &mut Vec<Node<'a>>,
) {
    let index = nodes.len();
    let kids: &[Limb] = if depth >= DEEPEST {
        &[]
    } else {
        &limb.children
    };
    let orbit = if kids.is_empty() {
        0.0
    } else {
        ORBIT[depth.min(DEEPEST)].min(room * 0.45)
    };
    nodes.push(Node {
        limb,
        at,
        parent,
        depth,
        live: live_under(limb, depth),
        orbit,
    });
    if kids.is_empty() {
        return;
    }
    let k = kids.len();
    // Siblings on this orbit are this far apart, which bounds their own rings.
    let chord = if k > 1 {
        2.0 * orbit * (std::f32::consts::PI / k as f32).sin()
    } else {
        orbit * 2.0
    };
    let start = turn_of(&limb.spot);
    let rise = RISE[(depth + 1).min(DEEPEST)];
    for (j, child) in kids.iter().enumerate() {
        let a = start + j as f32 * std::f32::consts::TAU / k as f32 + (depth as f32) * GOLDEN_ANGLE;
        let p = [
            at[0] + orbit * a.cos(),
            at[1] + rise,
            at[2] + orbit * a.sin(),
        ];
        place(child, p, Some(index), depth + 1, chord, nodes);
    }
}

/// The projection of one stage point onto the frame.
#[derive(Clone, Copy)]
struct Seen {
    at: Pos2,
    /// Distance into the screen; larger is farther.
    depth: f32,
    /// Pixels per stage unit at this point.
    scale: f32,
}

struct Lens {
    persp: f32,
    yaw: (f32, f32),
    pitch: (f32, f32),
    at: [f32; 3],
    origin: Pos2,
    unit: f32,
}

impl Lens {
    fn new(eye: Eye, frame: Rect, extent: f32) -> Self {
        Self {
            persp: PERSPECTIVE / extent.max(0.5),
            yaw: eye.yaw.sin_cos(),
            pitch: eye.pitch.sin_cos(),
            at: eye.at,
            origin: egui::pos2(
                frame.center().x + eye.pan[0] * frame.width(),
                frame.center().y + eye.pan[1] * frame.height(),
            ),
            unit: frame.width().min(frame.height() * 1.5) * 0.36 * eye.zoom,
        }
    }

    fn see(&self, p: [f32; 3]) -> Seen {
        let (q0, q1, q2) = (p[0] - self.at[0], p[1] - self.at[1], p[2] - self.at[2]);
        let (sy, cy) = self.yaw;
        let x = q0 * cy - q2 * sy;
        let z = q0 * sy + q2 * cy;
        let (sp, cp) = self.pitch;
        let up = q1 * cp + z * sp;
        let depth = z * cp - q1 * sp;
        let f = 1.0 / (1.0 + depth * self.persp).max(0.4);
        let scale = self.unit * f;
        Seen {
            at: egui::pos2(self.origin.x + x * scale, self.origin.y - up * scale),
            depth,
            scale,
        }
    }

    /// A horizontal circle on the stage, as screen points.
    fn ring(&self, c: [f32; 3], r: f32, segments: usize) -> Vec<Pos2> {
        (0..segments)
            .map(|i| {
                let a = i as f32 / segments as f32 * std::f32::consts::TAU;
                self.see([c[0] + r * a.cos(), c[1], c[2] + r * a.sin()]).at
            })
            .collect()
    }
}

/// The brand red as light: a core and a soft halo under it.
fn glow(painter: &egui::Painter, points: Vec<Pos2>, closed: bool, color: Color32, width: f32) {
    if points.len() < 2 {
        return;
    }
    let halo = Stroke::new(width * 4.0, color.gamma_multiply(0.08));
    let core = Stroke::new(width, color);
    if closed {
        painter.add(egui::Shape::closed_line(points.clone(), halo));
        painter.add(egui::Shape::closed_line(points, core));
    } else {
        painter.add(egui::Shape::line(points.clone(), halo));
        painter.add(egui::Shape::line(points, core));
    }
}

/// The convex hull of screen points (monotone chain), for light volumes.
fn hull(mut points: Vec<Pos2>) -> Vec<Pos2> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    if points.len() < 3 {
        return points;
    }
    let cross = |o: Pos2, a: Pos2, b: Pos2| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let mut lower: Vec<Pos2> = Vec::new();
    for &p in &points {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<Pos2> = Vec::new();
    for &p in points.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn ease(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

fn mix(a: Eye, b: Eye, u: f32) -> Eye {
    let l = |x: f32, y: f32| x + (y - x) * u;
    // Shortest way round.
    let mut dy = (b.yaw - a.yaw) % std::f32::consts::TAU;
    if dy > std::f32::consts::PI {
        dy -= std::f32::consts::TAU;
    } else if dy < -std::f32::consts::PI {
        dy += std::f32::consts::TAU;
    }
    Eye {
        yaw: a.yaw + dy * u,
        pitch: l(a.pitch, b.pitch),
        zoom: (a.zoom.ln() + (b.zoom.ln() - a.zoom.ln()) * u).exp(),
        at: [
            l(a.at[0], b.at[0]),
            l(a.at[1], b.at[1]),
            l(a.at[2], b.at[2]),
        ],
        pan: [l(a.pan[0], b.pan[0]), l(a.pan[1], b.pan[1])],
    }
}

fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

fn clip_text(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.pop();
        out.push('…');
    }
    out
}

impl Holo {
    /// Back to the whole projection.
    pub(crate) fn fit(&mut self) {
        self.focus = None;
        self.card = None;
        self.fit_pending = true;
    }

    /// The eye that shows every body and every plate inside the frame, at
    /// whatever heading the turn reaches: bounds are taken over a full turn,
    /// so the slow spin never carries part of the picture out of view.
    fn whole(&self, nodes: &[Node], frame: Rect) -> Eye {
        let mut eye = Eye {
            yaw: self.eye.yaw,
            ..Eye::default()
        };
        if nodes.is_empty() {
            return eye;
        }
        let n = nodes.len() as f32;
        let mid = |k: usize| nodes.iter().map(|node| node.at[k]).sum::<f32>() / n;
        let top = nodes.iter().map(|node| node.at[1]).fold(0.0, f32::max);
        eye.at = [mid(0), top * 0.5, mid(2)];
        let mut points: Vec<[f32; 3]> = nodes.iter().map(|node| node.at).collect();
        for node in nodes.iter().filter(|node| node.depth == 0) {
            let r = node.orbit.max(0.3) * 1.15;
            for k in 0..16 {
                let a = k as f32 / 16.0 * std::f32::consts::TAU;
                points.push([node.at[0] + r * a.cos(), 0.0, node.at[2] + r * a.sin()]);
            }
        }
        let mut bounds = Rect::NOTHING;
        for turn in 0..8 {
            let probe = Eye {
                yaw: eye.yaw + turn as f32 / 8.0 * std::f32::consts::TAU,
                ..eye
            };
            let lens = Lens::new(probe, frame, extent(nodes));
            for p in &points {
                bounds.extend_with(lens.see(*p).at);
            }
        }
        let origin = Lens::new(eye, frame, extent(nodes)).origin;
        // Screen offsets from the origin scale with zoom; perspective does not.
        let k = (frame.width() * 0.84 / bounds.width().max(1.0))
            .min((frame.height() - 70.0).max(60.0) * 0.86 / bounds.height().max(1.0))
            .clamp(0.05, 40.0);
        let centre = bounds.center() - origin;
        eye.zoom = k;
        let want = frame.center() + egui::vec2(0.0, 6.0);
        eye.pan = [
            (want.x - (origin.x + centre.x * k)) / frame.width(),
            (want.y - (origin.y + centre.y * k)) / frame.height(),
        ];
        eye
    }

    fn fly_to(&mut self, to: Eye) {
        self.flight = Some((self.eye, to, now()));
    }

    /// The view that frames a body: closer the deeper it hangs.
    fn eye_on(&self, node: &Node) -> Eye {
        let zoom = self.home
            * match node.depth {
                0 => 1.5,
                1 => 3.4,
                2 => 9.0,
                3 => 20.0,
                _ => 34.0,
            };
        Eye {
            yaw: self.eye.yaw,
            pitch: self.eye.pitch.clamp(0.45, 0.9),
            zoom,
            at: [node.at[0], node.at[1] + node.orbit * 0.4, node.at[2]],
            pan: [0.0, 0.0],
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        grove: &Grove,
        layers: Layers,
        selected: Option<&Spot>,
        height: f32,
        unread: bool,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        let top = ui.cursor().top();
        let mut home = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.focus.is_some(), egui::Button::new("Whole view"))
                .clicked()
            {
                home = true;
            }
            ui.add_enabled(layers.animate, egui::Checkbox::new(&mut self.spin, "Turn"))
                .on_hover_text("Enable Animate in the view toolbar for automatic rotation");
            ui.checkbox(&mut self.live_only, "Highlight working");
            if let Some(spot) = &self.focus {
                if let Some(limb) = grove.find(spot) {
                    ui.colored_label(ink.faint, format!("focused on {}", limb.label));
                }
            }
        });
        if home {
            self.fit();
        }
        let used = ui.cursor().top() - top;
        let (frame, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), (height - used).max(120.0)),
            egui::Sense::click_and_drag(),
        );
        if !ui.is_rect_visible(frame) {
            self.last = None;
            return actions;
        }
        let painter = ui.painter_at(frame);
        let time = ui.input(|i| i.time);
        let dt = self.last.map_or(0.0, |last| (time - last).clamp(0.0, 0.1)) as f32;
        self.last = Some(time);

        // The hand: orbit, tilt, zoom.
        if response.dragged() {
            let d = response.drag_delta();
            self.eye.yaw -= d.x * 0.008;
            self.eye.pitch = (self.eye.pitch + d.y * 0.005).clamp(PITCH.0, PITCH.1);
            self.flight = None;
            self.touched = time;
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.eye.zoom = (self.eye.zoom * (scroll * 0.0018).exp()).clamp(0.35, 40.0);
                self.flight = None;
                self.touched = time;
            }
        }
        if let Some((from, to, start)) = self.flight {
            let u = ((now() - start) / FLIGHT) as f32;
            if u >= 1.0 {
                self.eye = to;
                self.flight = None;
            } else {
                self.eye = mix(from, to, ease(u));
            }
        }
        if layers.animate
            && self.spin
            && self.flight.is_none()
            && time - self.touched > 4.0
            && !response.dragged()
        {
            self.eye.yaw += dt * 0.07;
        }

        let roots: Vec<&Limb> = if layers.all {
            grove.roots.iter().collect()
        } else {
            grove.roots.iter().take(1).collect()
        };
        let nodes = stage(&roots);
        if self.fit_pending && !nodes.is_empty() {
            let to = self.whole(&nodes, frame);
            self.home = to.zoom;
            if self.last.is_some_and(|_| self.eye != Eye::default()) {
                self.fly_to(to);
            } else {
                self.eye = to;
            }
            self.fit_pending = false;
        }
        let lens = Lens::new(self.eye, frame, extent(&nodes));
        let seen: Vec<Seen> = nodes.iter().map(|n| lens.see(n.at)).collect();
        let red = ink.accent;
        // Camera flights use real time; decorative motion is independently optional.
        let time = if layers.animate { time } else { 0.0 };
        // A projection flickers a little; it never strobes.
        let flicker = 0.93 + 0.07 * ((time * 13.0).sin() * (time * 7.3).sin()) as f32;
        let beat = ((time * std::f64::consts::TAU / 1.6).sin() * 0.5 + 0.5) as f32;
        let line = ink.ink.gamma_multiply(0.45 * flicker);
        let faint = ink.ink.gamma_multiply(0.16 * flicker);

        painter.rect_stroke(frame, 6.0, Stroke::new(1.0, ink.rule));

        // The floor: a grid under every plate, fading with distance.
        let reach = extent(&nodes) * 1.25;
        let n = nodes.len().max(1) as f32;
        let (cx, cz) = (
            nodes.iter().map(|node| node.at[0]).sum::<f32>() / n,
            nodes.iter().map(|node| node.at[2]).sum::<f32>() / n,
        );
        let steps = 12;
        for i in 0..=steps {
            let v = -reach + 2.0 * reach * i as f32 / steps as f32;
            for (a, b) in [
                ([cx + v, -0.02, cz - reach], [cx + v, -0.02, cz + reach]),
                ([cx - reach, -0.02, cz + v], [cx + reach, -0.02, cz + v]),
            ] {
                let (pa, pb) = (lens.see(a), lens.see(b));
                let far = ((pa.depth + pb.depth) * 0.5 / (reach * 2.0)).clamp(-1.0, 1.0);
                let alpha = (0.5 - far * 0.45).clamp(0.05, 0.9);
                painter.line_segment(
                    [pa.at, pb.at],
                    Stroke::new(0.6, faint.gamma_multiply(alpha)),
                );
            }
        }

        // Projector plates: the rings a multiverse stands on, and a sweep.
        for (index, node) in nodes.iter().enumerate().filter(|(_, n)| n.depth == 0) {
            let r = node.orbit.max(0.3) * 1.12;
            for (k, w) in [(1.0, 1.4), (0.72, 0.8), (0.4, 0.8)] {
                glow(
                    &painter,
                    lens.ring(node.at, r * k, 72),
                    true,
                    red.gamma_multiply(0.55 * flicker),
                    w,
                );
            }
            // Ticks round the rim, turning with time.
            for t in 0..48 {
                let a = t as f32 / 48.0 * std::f32::consts::TAU + time as f32 * 0.05;
                let (inner, outer) = (r * 1.02, r * if t % 4 == 0 { 1.1 } else { 1.05 });
                let p = lens.see([
                    node.at[0] + inner * a.cos(),
                    0.0,
                    node.at[2] + inner * a.sin(),
                ]);
                let q = lens.see([
                    node.at[0] + outer * a.cos(),
                    0.0,
                    node.at[2] + outer * a.sin(),
                ]);
                painter.line_segment([p.at, q.at], Stroke::new(0.8, line));
            }
            let sweep = time as f32 * 0.9 + index as f32;
            for s in 0..10 {
                let a = sweep - s as f32 * 0.06;
                let edge = lens.see([node.at[0] + r * a.cos(), 0.0, node.at[2] + r * a.sin()]);
                painter.line_segment(
                    [seen[index].at, edge.at],
                    Stroke::new(
                        1.2,
                        red.gamma_multiply(0.22 * (1.0 - s as f32 / 10.0) * flicker),
                    ),
                );
            }
        }

        // Beams: every body hangs on light from the one it grew from.
        for (i, node) in nodes.iter().enumerate() {
            let Some(p) = node.parent else { continue };
            let dim = if self.live_only && node.live == 0 {
                0.25
            } else {
                1.0
            };
            let hot = node.live > 0;
            let color = if hot { red.gamma_multiply(0.7) } else { line };
            painter.line_segment(
                [seen[p].at, seen[i].at],
                Stroke::new(if hot { 1.4 } else { 0.8 }, color.gamma_multiply(dim)),
            );
            if node.depth == 1 {
                // The plate projects the universe: a faint cone of light from
                // the plate's centre up to the platform's rim.
                let parent = &nodes[p];
                let mut cone = lens.ring([parent.at[0], 0.0, parent.at[2]], 0.03, 12);
                cone.extend(lens.ring(node.at, node.orbit.max(0.06) * 1.2, 32));
                let light = if hot {
                    red.gamma_multiply(0.06)
                } else {
                    red.gamma_multiply(0.025)
                };
                painter.add(egui::Shape::convex_polygon(
                    hull(cone),
                    light.gamma_multiply(dim * flicker),
                    Stroke::NONE,
                ));
                // A universe also stands on a faint column from the floor.
                let floor = lens.see([node.at[0], 0.0, node.at[2]]);
                painter.add(egui::Shape::dashed_line(
                    &[floor.at, seen[i].at],
                    Stroke::new(0.7, faint.gamma_multiply(dim * 2.0)),
                    3.0,
                    4.0,
                ));
            }
        }

        // Bonds and links: what flows between universes, who may talk.
        let index_of = |spot: &Spot| nodes.iter().position(|n| n.limb.spot == *spot);
        let arc = |a: [f32; 3], b: [f32; 3], lift: f32| -> Vec<Pos2> {
            let mid = [
                (a[0] + b[0]) * 0.5,
                (a[1] + b[1]) * 0.5 + lift,
                (a[2] + b[2]) * 0.5,
            ];
            (0..=28)
                .map(|k| {
                    let t = k as f32 / 28.0;
                    let s = 1.0 - t;
                    lens.see([
                        s * s * a[0] + 2.0 * s * t * mid[0] + t * t * b[0],
                        s * s * a[1] + 2.0 * s * t * mid[1] + t * t * b[1],
                        s * s * a[2] + 2.0 * s * t * mid[2] + t * t * b[2],
                    ])
                    .at
                })
                .collect()
        };
        let distance = |a: [f32; 3], b: [f32; 3]| {
            ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
        };
        if layers.bonds {
            for (from, to, what) in &grove.bonds {
                let (Some(a), Some(b)) = (index_of(from), index_of(to)) else {
                    continue;
                };
                let pts = arc(
                    nodes[a].at,
                    nodes[b].at,
                    distance(nodes[a].at, nodes[b].at) * 0.45,
                );
                painter.add(egui::Shape::dashed_line(
                    &pts,
                    Stroke::new(1.0, line),
                    6.0,
                    5.0,
                ));
                if layers.names {
                    painter.text(
                        pts[14],
                        egui::Align2::CENTER_BOTTOM,
                        what,
                        egui::FontId::monospace(10.0),
                        line,
                    );
                }
            }
        }
        if layers.links {
            for (a, b) in &grove.links {
                let (Some(a), Some(b)) = (index_of(a), index_of(b)) else {
                    continue;
                };
                painter.line_segment(
                    [seen[a].at, seen[b].at],
                    Stroke::new(0.7, faint.gamma_multiply(2.0)),
                );
            }
        }

        // Bodies, from the back of the stage to the front.
        let mut order: Vec<usize> = (0..nodes.len()).collect();
        order.sort_by(|&a, &b| seen[b].depth.total_cmp(&seen[a].depth));
        let pointer = response.hover_pos().filter(|p| frame.contains(*p));
        let mut over: Option<(usize, f32)> = None;
        let mut labels: Vec<Rect> = Vec::new();
        for &i in &order {
            let node = &nodes[i];
            let s = seen[i];
            if !frame.expand(40.0).contains(s.at) {
                continue;
            }
            let dim = if self.live_only && node.live == 0 {
                0.25
            } else {
                1.0
            };
            let hot = node.limb.hot;
            let chosen =
                selected == Some(&node.limb.spot) || self.focus.as_ref() == Some(&node.limb.spot);
            let lit = self.hovered.as_ref() == Some(&node.limb.spot);
            let body = if hot {
                red
            } else {
                ink.ink.gamma_multiply(0.75)
            }
            .gamma_multiply(dim * flicker);
            let size = match node.depth {
                0 => 0.0,
                1 => (s.scale * 0.035).clamp(3.0, 14.0),
                2 => (s.scale * 0.018).clamp(2.2, 10.0),
                _ => (s.scale * 0.008).clamp(1.4, 7.0),
            };
            match node.depth {
                0 => {}
                1 => {
                    // A platform of light.
                    let r = node.orbit.max(0.06) * 1.2;
                    let ring = lens.ring(node.at, r, 56);
                    painter.add(egui::Shape::convex_polygon(
                        ring.clone(),
                        red.gamma_multiply(0.035 * dim),
                        Stroke::NONE,
                    ));
                    glow(
                        &painter,
                        ring,
                        true,
                        if node.live > 0 { red } else { line }.gamma_multiply(dim),
                        1.1,
                    );
                    painter.circle_filled(s.at, size * 0.35, body);
                }
                2 => {
                    // A God: a hexagon ring over its agents.
                    let r = node.orbit.max(0.025) * 1.25;
                    let hex: Vec<Pos2> = (0..6)
                        .map(|k| {
                            let a = k as f32 / 6.0 * std::f32::consts::TAU + time as f32 * 0.2;
                            lens.see([
                                node.at[0] + r * a.cos(),
                                node.at[1],
                                node.at[2] + r * a.sin(),
                            ])
                            .at
                        })
                        .collect();
                    glow(
                        &painter,
                        hex,
                        true,
                        if node.live > 0 { red } else { line }.gamma_multiply(dim),
                        1.0,
                    );
                    painter.circle_filled(s.at, size * 0.4, body);
                }
                _ => {
                    painter.circle_filled(s.at, size, body);
                    painter.circle_stroke(
                        s.at,
                        size * 1.8,
                        Stroke::new(0.6, body.gamma_multiply(0.5)),
                    );
                }
            }
            if node.limb.program.is_some() && node.depth > 0 {
                // A program-animated body carries a bracket, the mark of code.
                let r = size * 2.4;
                for side in [-1.0, 1.0] {
                    let x = s.at.x + side * r;
                    painter.line_segment(
                        [
                            egui::pos2(x, s.at.y - r * 0.8),
                            egui::pos2(x, s.at.y + r * 0.8),
                        ],
                        Stroke::new(1.0, body),
                    );
                    painter.line_segment(
                        [
                            egui::pos2(x, s.at.y - r * 0.8),
                            egui::pos2(x - side * r * 0.35, s.at.y - r * 0.8),
                        ],
                        Stroke::new(1.0, body),
                    );
                    painter.line_segment(
                        [
                            egui::pos2(x, s.at.y + r * 0.8),
                            egui::pos2(x - side * r * 0.35, s.at.y + r * 0.8),
                        ],
                        Stroke::new(1.0, body),
                    );
                }
            }
            if hot {
                // Live work: a glow and a ring that keeps leaving it.
                let r = size.max(3.0);
                painter.circle_filled(s.at, r * (2.6 + beat), red.gamma_multiply(0.12 * dim));
                let wave = ((time * 0.8 + i as f64 * 0.13) % 1.0) as f32;
                painter.circle_stroke(
                    s.at,
                    r * (1.5 + 5.0 * wave),
                    Stroke::new(1.2, red.gamma_multiply((1.0 - wave) * 0.7 * dim)),
                );
            }
            if chosen || lit {
                let r = size.max(4.0) * 2.2 + 4.0;
                let c = if chosen { red } else { ink.ink };
                // Targeting corners.
                for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    let corner = s.at + egui::vec2(dx * r, dy * r);
                    painter.line_segment(
                        [corner, corner - egui::vec2(dx * r * 0.45, 0.0)],
                        Stroke::new(1.3, c),
                    );
                    painter.line_segment(
                        [corner, corner - egui::vec2(0.0, dy * r * 0.45)],
                        Stroke::new(1.3, c),
                    );
                }
            }
            // Names: the upper generations always, deeper ones when close.
            let named = layers.names
                && (node.depth <= 1
                    || (node.depth == 2 && s.scale > 420.0)
                    || (node.depth >= 3 && s.scale > 1100.0)
                    || chosen);
            if named {
                let font = egui::FontId::monospace(if node.depth == 0 { 12.0 } else { 10.5 });
                let text = if node.depth == 0 {
                    format!("{} · {}", node.limb.label.to_uppercase(), node.limb.kind)
                } else {
                    clip_text(&node.limb.label, 22)
                };
                let anchor = if node.depth == 0 {
                    lens.see([node.at[0], 0.0, node.at[2] - node.orbit.max(0.3) * 1.25])
                        .at
                } else {
                    s.at + egui::vec2(size + 6.0, -size - 4.0)
                };
                let galley = painter.layout_no_wrap(
                    text,
                    font,
                    if node.live > 0 { red } else { ink.ink }.gamma_multiply(dim),
                );
                let rect =
                    Rect::from_min_size(anchor - egui::vec2(0.0, galley.size().y), galley.size());
                if chosen || !labels.iter().any(|r| r.intersects(rect.expand(2.0))) {
                    painter.galley(rect.min, galley, ink.ink);
                    labels.push(rect);
                }
            }
            if let Some(p) = pointer {
                let d = p.distance(s.at);
                let reach = size.max(5.0) + 6.0;
                if d < reach && over.is_none_or(|(_, best)| d < best) {
                    over = Some((i, d));
                }
            }
        }

        // Facts in flight: light arcing from who acts to whom, with packets.
        if layers.talk {
            for (from, to, verb) in &grove.talk {
                let (Some(a), Some(b)) = (index_of(from), index_of(to)) else {
                    continue;
                };
                let lift = distance(nodes[a].at, nodes[b].at) * 0.6 + 0.08;
                let pts = arc(nodes[a].at, nodes[b].at, lift);
                glow(
                    &painter,
                    pts.clone(),
                    false,
                    red.gamma_multiply(0.8 * flicker),
                    1.4,
                );
                for k in 0..4 {
                    let t = ((time * 0.5) as f32 + k as f32 / 4.0).fract();
                    let at = pts[((t * 28.0) as usize).min(28)];
                    painter.circle_filled(at, 3.2, red);
                    painter.circle_filled(at, 7.0, red.gamma_multiply(0.15));
                }
                painter.text(
                    pts[14] - egui::vec2(0.0, 4.0),
                    egui::Align2::CENTER_BOTTOM,
                    verb,
                    egui::FontId::monospace(10.5),
                    red,
                );
            }
        }

        // Scanlines and a slow sweep band: this is a projection.
        let mut y = frame.top() + ((time * 12.0) % 3.0) as f32;
        let scan = ink.ink.gamma_multiply(0.035);
        while y < frame.bottom() {
            painter.line_segment(
                [egui::pos2(frame.left(), y), egui::pos2(frame.right(), y)],
                Stroke::new(1.0, scan),
            );
            y += 3.0;
        }
        let band = frame.top() + ((time * 0.12) % 1.0) as f32 * frame.height();
        painter.rect_filled(
            Rect::from_min_size(
                egui::pos2(frame.left(), band),
                egui::vec2(frame.width(), 26.0),
            )
            .intersect(frame),
            0.0,
            red.gamma_multiply(0.025),
        );

        // The HUD: corners, readouts and the way to use it.
        let hud = ink.ink.gamma_multiply(0.7);
        let m = 10.0;
        for (corner, dx, dy) in [
            (frame.left_top() + egui::vec2(m, m), 1.0, 1.0),
            (frame.right_top() + egui::vec2(-m, m), -1.0, 1.0),
            (frame.right_bottom() + egui::vec2(-m, -m), -1.0, -1.0),
            (frame.left_bottom() + egui::vec2(m, -m), 1.0, -1.0),
        ] {
            painter.line_segment(
                [corner, corner + egui::vec2(dx * 18.0, 0.0)],
                Stroke::new(1.4, hud),
            );
            painter.line_segment(
                [corner, corner + egui::vec2(0.0, dy * 18.0)],
                Stroke::new(1.4, hud),
            );
        }
        let mono = egui::FontId::monospace(10.5);
        let total: usize = roots.iter().map(|r| r.count()).sum();
        let working: usize = nodes.iter().filter(|n| n.limb.hot).count();
        painter.text(
            frame.left_top() + egui::vec2(m + 8.0, m + 6.0),
            egui::Align2::LEFT_TOP,
            "MULTIVERSE · PROJECTION",
            mono.clone(),
            hud,
        );
        painter.text(
            frame.right_top() + egui::vec2(-m - 8.0, m + 6.0),
            egui::Align2::RIGHT_TOP,
            format!("{total} BODIES · {working} LIVE"),
            mono.clone(),
            if working > 0 { red } else { hud },
        );
        let heading = self.eye.yaw.to_degrees().rem_euclid(360.0);
        painter.text(
            frame.left_bottom() + egui::vec2(m + 8.0, -m - 6.0),
            egui::Align2::LEFT_BOTTOM,
            format!(
                "HDG {heading:03.0}°  TILT {:02.0}°  ×{:.1}",
                self.eye.pitch.to_degrees(),
                self.eye.zoom
            ),
            mono.clone(),
            hud,
        );
        painter.text(
            frame.right_bottom() + egui::vec2(-m - 8.0, -m - 6.0),
            egui::Align2::RIGHT_BOTTOM,
            "drag: orbit · scroll: closer · click: fly to · double-click: controls · right-click: back",
            egui::FontId::monospace(9.5),
            ink.faint,
        );
        if nodes.is_empty() {
            painter.text(
                frame.center(),
                egui::Align2::CENTER_CENTER,
                if unread {
                    "Reading the store…"
                } else {
                    "Nothing is projected yet."
                },
                egui::FontId::monospace(12.0),
                ink.faint,
            );
        }

        // A callout for what the hand is over.
        self.hovered = over.map(|(i, _)| nodes[i].limb.spot.clone());
        if let Some((i, _)) = over {
            let node = &nodes[i];
            let s = seen[i];
            let elbow = s.at + egui::vec2(28.0, -28.0);
            let end = elbow + egui::vec2(24.0, 0.0);
            painter.line_segment([s.at, elbow], Stroke::new(1.0, red));
            painter.line_segment([elbow, end], Stroke::new(1.0, red));
            let lines = [
                format!("{} · {}", node.limb.label, node.limb.kind),
                if node.live > 0 {
                    format!("{} working", node.live)
                } else {
                    "idle".into()
                },
                clip_text(
                    node.limb
                        .performed
                        .as_ref()
                        .map(|p| p.said.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&node.limb.note),
                    48,
                ),
            ];
            let mut y = end.y - 8.0;
            let x = end.x + 6.0;
            let width =
                lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32 * 6.4 + 12.0;
            let card = Rect::from_min_size(egui::pos2(x - 6.0, y - 4.0), egui::vec2(width, 50.0));
            painter.rect_filled(card, 3.0, ink.ground.gamma_multiply(0.9));
            painter.rect_stroke(card, 3.0, Stroke::new(1.0, red.gamma_multiply(0.6)));
            for (n, text) in lines.iter().enumerate() {
                if text.is_empty() {
                    continue;
                }
                painter.text(
                    egui::pos2(x, y),
                    egui::Align2::LEFT_TOP,
                    text,
                    egui::FontId::monospace(if n == 0 { 11.0 } else { 10.0 }),
                    if n == 1 && node.live > 0 {
                        red
                    } else if n == 0 {
                        ink.ink
                    } else {
                        ink.faint
                    },
                );
                y += 15.0;
            }
        }

        // The hand's clicks.
        let escape = response.hovered() && ui.input(|i| i.key_pressed(egui::Key::Escape));
        if (response.secondary_clicked() || escape) && (self.focus.is_some() || self.card.is_some())
        {
            self.fit();
        } else if response.double_clicked() {
            if let Some((i, _)) = over {
                actions.push(Action::Inspect(
                    nodes[i].limb.spot.clone(),
                    Inspector::Detail,
                ));
                self.card = None;
            }
        } else if response.clicked() {
            match (over, pointer) {
                (Some((i, _)), Some(at)) => {
                    let node = &nodes[i];
                    self.focus = Some(node.limb.spot.clone());
                    let to = self.eye_on(node);
                    self.fly_to(to);
                    self.card = Some((node.limb.spot.clone(), at));
                }
                _ => self.card = None,
            }
        }
        if let Some((spot, at)) = self.card.clone() {
            match grove.find(&spot) {
                Some(limb) => actions.extend(self.card_ui(ui, ink, limb, at)),
                None => self.card = None,
            }
        }
        // Navigation remains smooth. Passive effects never run at display speed,
        // and a settled projection with Animate off requests no animation frames.
        if self.flight.is_some() || response.dragged() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        } else if layers.animate {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        actions
    }

    fn card_ui(&mut self, ui: &mut egui::Ui, ink: Ink, limb: &Limb, at: Pos2) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut open = true;
        let bounds = ui.ctx().screen_rect().shrink(8.0);
        egui::Window::new(format!("{} · {}", limb.label, limb.kind))
            .id(egui::Id::new(("holo-card", &limb.spot)))
            .open(&mut open)
            .default_pos(at + egui::vec2(16.0, 16.0))
            .default_size(egui::vec2(340.0, 220.0).min(bounds.size()))
            .constrain_to(bounds)
            .show(ui.ctx(), |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.horizontal_wrapped(|ui| {
                    for (label, tab) in [
                        ("Details & controls", Inspector::Detail),
                        ("Output & chat", Inspector::Output),
                        ("Activity", Inspector::Activity),
                    ] {
                        if ui.button(label).clicked() {
                            actions.push(Action::Inspect(limb.spot.clone(), tab));
                        }
                    }
                    if ui.button("Open workspace").clicked() {
                        actions.push(Action::Inspect(limb.spot.clone(), Inspector::Detail));
                        actions.push(Action::Open(limb.spot.clone()));
                    }
                });
                ui.separator();
                let live = live_under(limb, 0);
                ui.colored_label(
                    if live > 0 { ink.accent } else { ink.faint },
                    if live > 0 {
                        format!("{live} working")
                    } else {
                        "idle".into()
                    },
                );
                if !limb.note.is_empty() {
                    ui.label(&limb.note);
                }
                if let Some(performed) = &limb.performed {
                    if !performed.said.is_empty() {
                        ui.label(format!("said: {}", performed.said));
                    }
                }
                if !limb.children.is_empty() {
                    ui.colored_label(ink.faint, format!("{} inside", limb.count() - 1));
                }
            });
        if !open {
            self.card = None;
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiverse::heavens::tests::grove;
    use crate::multiverse::shot::{rasterise, Atlas};

    fn framed(
        ctx: &egui::Context,
        holo: &mut Holo,
        grove: &Grove,
        events: Vec<egui::Event>,
        time: f64,
        ink: Ink,
    ) -> (Vec<Action>, egui::FullOutput) {
        let mut actions = Vec::new();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 780.0))),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    actions = holo.ui(ui, ink, grove, Layers::default(), None, 740.0, false);
                });
            },
        );
        (actions, output)
    }

    #[test]
    fn every_body_is_placed_once_and_orbits_never_cross() {
        let grove = grove(5, 7);
        let roots: Vec<&Limb> = grove.roots.iter().collect();
        let nodes = stage(&roots);
        let want: usize = roots.iter().map(|r| r.count()).sum();
        assert_eq!(nodes.len(), want, "every body is projected");
        assert!(nodes.iter().all(|n| n.at.iter().all(|v| v.is_finite())));
        // Children rise above their parent and stay within its orbit.
        for node in &nodes {
            if let Some(p) = node.parent {
                let parent = &nodes[p];
                assert!(
                    node.at[1] > parent.at[1],
                    "{} hangs above {}",
                    node.limb.label,
                    parent.limb.label
                );
                let d = ((node.at[0] - parent.at[0]).powi(2) + (node.at[2] - parent.at[2]).powi(2))
                    .sqrt();
                assert!(
                    (d - parent.orbit).abs() < 1e-4,
                    "{} sits on {}'s orbit",
                    node.limb.label,
                    parent.limb.label
                );
            }
        }
        // Sibling orbits do not overlap.
        for (i, a) in nodes.iter().enumerate() {
            for b in &nodes[i + 1..] {
                if a.parent == b.parent && a.parent.is_some() && a.orbit > 0.0 && b.orbit > 0.0 {
                    let d = ((a.at[0] - b.at[0]).powi(2) + (a.at[2] - b.at[2]).powi(2)).sqrt();
                    assert!(
                        d + 1e-4 >= a.orbit + b.orbit,
                        "{} and {} orbits cross",
                        a.limb.label,
                        b.limb.label
                    );
                }
            }
        }
        let home = nodes.iter().find(|n| n.limb.label == "Home").unwrap();
        assert!(home.live >= 3, "live work is counted up the chain");
    }

    #[test]
    fn a_click_flies_to_a_body_and_a_right_click_flies_back() {
        let grove = grove(3, 4);
        let ink = Ink::in_mode(true);
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(1.0);
        let mut holo = Holo {
            spin: false,
            ..Holo::default()
        };
        let mut t = 1.0;
        framed(&ctx, &mut holo, &grove, vec![], t, ink);
        // Find a universe on screen the way the frame projects it.
        let roots: Vec<&Limb> = grove.roots.iter().collect();
        let nodes = stage(&roots);
        let frame = Rect::from_min_max(egui::pos2(8.0, 8.0 + 22.0), egui::pos2(1092.0, 772.0));
        let lens = Lens::new(holo.eye, frame, extent(&nodes));
        let kenoma = nodes.iter().position(|n| n.limb.label == "Kenoma").unwrap();
        let mut at = lens.see(nodes[kenoma].at).at;
        // The toolbar height is the frame's own business: search near the guess.
        let mut hit = false;
        for dy in [
            0.0, -4.0, 4.0, -8.0, 8.0, -12.0, 12.0, -16.0, 16.0, -20.0, 20.0,
        ] {
            let probe = at + egui::vec2(0.0, dy);
            t += 0.05;
            framed(
                &ctx,
                &mut holo,
                &grove,
                vec![egui::Event::PointerMoved(probe)],
                t,
                ink,
            );
            if holo.hovered.as_ref() == Some(&nodes[kenoma].limb.spot) {
                at = probe;
                hit = true;
                break;
            }
        }
        assert!(hit, "the hand finds the universe where it is drawn");
        let press = |button| {
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button,
                    pressed: true,
                    modifiers: Default::default(),
                },
                egui::Event::PointerButton {
                    pos: at,
                    button,
                    pressed: false,
                    modifiers: Default::default(),
                },
            ]
        };
        t += 0.1;
        framed(
            &ctx,
            &mut holo,
            &grove,
            press(egui::PointerButton::Primary),
            t,
            ink,
        );
        assert_eq!(holo.focus.as_ref(), Some(&nodes[kenoma].limb.spot));
        assert!(holo.flight.is_some(), "a click flies to the body");
        // The card is a window that may sit over the body; close it, as a
        // person would, before right-clicking the projection.
        holo.card = None;
        t += 1.0;
        framed(&ctx, &mut holo, &grove, vec![], t, ink);
        t += 0.1;
        framed(
            &ctx,
            &mut holo,
            &grove,
            press(egui::PointerButton::Secondary),
            t,
            ink,
        );
        assert!(holo.focus.is_none(), "a right-click flies back out");
    }

    #[test]
    fn a_large_multiverse_projects_within_a_frame_budget() {
        let grove = grove(40, 12);
        let ink = Ink::in_mode(false);
        let ctx = egui::Context::default();
        let mut holo = Holo::default();
        framed(&ctx, &mut holo, &grove, vec![], 1.0, ink);
        let started = std::time::Instant::now();
        for k in 0..5 {
            framed(&ctx, &mut holo, &grove, vec![], 1.1 + k as f64 * 0.016, ink);
        }
        let each = started.elapsed() / 5;
        assert!(
            each < std::time::Duration::from_millis(if cfg!(debug_assertions) { 600 } else { 60 }),
            "{each:?} a frame"
        );
    }

    /// The projection as a person sees it, in both themes: set KAOS_SKY_SHOTS
    /// to a directory.
    #[test]
    fn shots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for light in [true, false] {
            let ink = Ink::in_mode(light);
            let mode = if light { "light" } else { "dark" };
            let grove = grove(5, 7);
            let ctx = egui::Context::default();
            crate::theme::install_theme(&ctx, ink);
            crate::theme::install_fonts(&ctx);
            ctx.set_pixels_per_point(1.0);
            let mut atlas = Atlas::default();
            let mut holo = Holo {
                spin: false,
                ..Holo::default()
            };
            let mut shoot = |holo: &mut Holo, name: &str, t: f64, events: Vec<egui::Event>| {
                let (_, output) = framed(&ctx, holo, &grove, events, t, ink);
                atlas.absorb(&output);
                if !name.is_empty() {
                    rasterise(&ctx, output, ink, &atlas)
                        .save_png(dir.join(format!("holo-{mode}-{name}.png")))
                        .unwrap();
                }
            };
            shoot(&mut holo, "", 1.0, vec![]);
            shoot(&mut holo, "01-whole", 1.4, vec![]);
            holo.eye.yaw += 1.1;
            holo.eye.pitch = 0.4;
            shoot(&mut holo, "02-turned-low", 2.0, vec![]);
            // Fly to Origin and settle.
            let roots: Vec<&Limb> = grove.roots.iter().collect();
            let nodes = stage(&roots);
            let origin = nodes.iter().find(|n| n.limb.label == "Origin").unwrap();
            holo.eye = holo.eye_on(origin);
            holo.focus = Some(origin.limb.spot.clone());
            shoot(&mut holo, "03-universe", 3.0, vec![]);
            let god = nodes.iter().find(|n| n.limb.label == "Archon 0.0").unwrap();
            holo.eye = holo.eye_on(god);
            holo.focus = Some(god.limb.spot.clone());
            shoot(&mut holo, "04-god", 4.0, vec![]);
        }
    }
}
