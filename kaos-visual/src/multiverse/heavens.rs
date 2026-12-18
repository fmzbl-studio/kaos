//! The Pleroma, drawn as the heavens of the Gnostic cosmology.
//!
//! A multiverse is not one sky with things circling in it: it is many worlds
//! over one another. The cosmology drew it that way too — heavens stacked
//! over heavens, three hundred and sixty-five of them under Abraxas, the light
//! of the Fullness falling through each in turn. So:
//!
//! - **A Pleroma is a column of heavens** in an open dark. Its light, the
//!   source everything emanated from, burns above the column, and a shaft of
//!   it — the axis of the worlds — runs down through every heaven.
//! - **An Aeon is a heaven:** a plane of engraved glass hung in that column,
//!   its Fates set into its rim like signs into a zodiac.
//! - **An Archon is a seal on its heaven,** and its host rises from the seal
//!   as a ladder: its Powers and Angels climb a helix above it, each one's
//!   thread tied to whoever it answers to. A ladder at work carries light
//!   up its rungs, and the heaven it stands on ripples.
//! - **A syzygy is a string between two heavens,** paired, the way two Aeons
//!   are; a peer link is a dashed thread between two beings; a fact in flight
//!   is light running along an arc.
//!
//! Emanation is shown as it is told: opening the chart, the light appears
//! first, the heavens descend from it one after another, the seals are set
//! and the ladders climb. A body that comes into being later rises out of the
//! one it serves.
//!
//! The camera is the traveller. Drag turns the heavens, the right button (or
//! Shift) pans, scroll descends toward the hand. A double click flies to a
//! body: down onto a heaven from above, up to a ladder from beside it. The
//! altimeter on the left is the column itself, and PageUp and PageDown are
//! the ascent. Arrows walk the hierarchy, Esc rises out, and the trail,
//! search, legend, full screen and a guided tour sit on the chart.
//!
//! It reads nothing and changes nothing: what the hand asks of the place
//! leaves as an [`Action`], as it does from the tree.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::{Add, Mul, Sub};

use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};

use super::tree::{Action, Edit, Grove, Layers, Limb, Spot};
use crate::theme::Ink;

const TAU: f32 = std::f32::consts::TAU;
const PI: f32 = std::f32::consts::PI;
/// Seals are set on a heaven the way seeds are on a sunflower head.
const GOLDEN_ANGLE: f32 = 2.399_963;
/// Deeper than this a hierarchy is not walked.
const DEEPEST: usize = 14;
/// Seconds a body takes to emanate.
const EMANATION: f64 = 0.9;
/// How quickly the camera closes on where it is flying, per second.
const FLIGHT: f32 = 4.2;
/// Seconds the tour rests on each stop.
const TOUR_REST: f64 = 6.0;
/// Past this many bodies the first opening is not staged.
const STAGED: usize = 4000;
/// Space left between the top of a heaven's tallest ladder and the heaven
/// above it.
const VEIL: f32 = 18.0;
/// Where the first rung of a ladder sits above its seal.
const FOOT: f32 = 1.6;

/// A point in the heavens: x and z across, y up.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct V3 {
    x: f32,
    y: f32,
    z: f32,
}

impl V3 {
    const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
}

impl Add for V3 {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl Sub for V3 {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Mul<f32> for V3 {
    type Output = Self;
    fn mul(self, k: f32) -> Self {
        Self::new(self.x * k, self.y * k, self.z * k)
    }
}

/// How the world itself has been turned in the hand: a rotation (a unit
/// quaternion) and the offset that keeps the point it was turned about in
/// place. A point of the chart is seen where `place` puts it; the camera
/// never knows. Level — the identity — until a right drag turns it, and eased
/// back to level by any flight.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tumble {
    w: f32,
    x: f32,
    y: f32,
    z: f32,
    shift: V3,
}

impl Default for Tumble {
    fn default() -> Self {
        Self::LEVEL
    }
}

impl Tumble {
    const LEVEL: Self = Self {
        w: 1.0,
        x: 0.0,
        y: 0.0,
        z: 0.0,
        shift: V3::new(0.0, 0.0, 0.0),
    };

    /// The rotation alone, applied to a direction.
    fn rotate(&self, v: V3) -> V3 {
        // v + 2w(q×v) + 2q×(q×v)
        let q = V3::new(self.x, self.y, self.z);
        let t = cross(q, v) * 2.0;
        v + t * self.w + cross(q, t)
    }

    fn unrotate(&self, v: V3) -> V3 {
        Self {
            x: -self.x,
            y: -self.y,
            z: -self.z,
            ..*self
        }
        .rotate(v)
    }

    /// Where a point of the chart is, the world turned.
    fn place(&self, p: V3) -> V3 {
        self.rotate(p) + self.shift
    }

    /// Where a point of the turned world is on the chart.
    fn unplace(&self, p: V3) -> V3 {
        self.unrotate(p - self.shift)
    }

    /// Turned further by `angle` about `axis` (a direction in the turned
    /// world), through the point `about` (also there), which stays put.
    #[cfg(test)]
    fn turned(self, axis: V3, angle: f32, about: V3) -> Self {
        let n = axis.length();
        if n < 1e-6 || angle.abs() < 1e-7 {
            return self;
        }
        let (s, c) = (angle * 0.5).sin_cos();
        let a = axis * (s / n);
        let (w1, x1, y1, z1) = (c, a.x, a.y, a.z);
        let (w2, x2, y2, z2) = (self.w, self.x, self.y, self.z);
        let mut next = Self {
            w: w1 * w2 - x1 * x2 - y1 * y2 - z1 * z2,
            x: w1 * x2 + x1 * w2 + y1 * z2 - z1 * y2,
            y: w1 * y2 - x1 * z2 + y1 * w2 + z1 * x2,
            z: w1 * z2 + x1 * y2 - y1 * x2 + z1 * w2,
            shift: V3::default(),
        };
        let len = (next.w * next.w + next.x * next.x + next.y * next.y + next.z * next.z).sqrt();
        next.w /= len;
        next.x /= len;
        next.y /= len;
        next.z /= len;
        // The step alone: about `about`, p -> about + step(p - about).
        let step = Self {
            w: w1,
            x: x1,
            y: y1,
            z: z1,
            shift: V3::default(),
        };
        next.shift = step.rotate(self.shift - about) + about;
        next
    }

    /// A share `k` of the way toward `goal`.
    fn toward(self, goal: Self, k: f32) -> Self {
        let dot = self.w * goal.w + self.x * goal.x + self.y * goal.y + self.z * goal.z;
        let sign = if dot < 0.0 { -1.0 } else { 1.0 };
        let mix = |a: f32, b: f32| a + (b * sign - a) * k;
        let mut next = Self {
            w: mix(self.w, goal.w),
            x: mix(self.x, goal.x),
            y: mix(self.y, goal.y),
            z: mix(self.z, goal.z),
            shift: self.shift + (goal.shift - self.shift) * k,
        };
        let len = (next.w * next.w + next.x * next.x + next.y * next.y + next.z * next.z).sqrt();
        if len > 1e-6 {
            next.w /= len;
            next.x /= len;
            next.y /= len;
            next.z /= len;
        }
        next
    }
}

fn cross(a: V3, b: V3) -> V3 {
    V3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

/// What a body is in the cosmology.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Pleroma,
    Aeon,
    Archon,
    Power,
    Angel,
}

impl Kind {
    /// The grove's name for it. A Fate is not a body: it is set into the rim
    /// of the heaven it binds.
    fn of(kind: &str) -> Option<Self> {
        match kind {
            "multiverse" => Some(Self::Pleroma),
            "universe" => Some(Self::Aeon),
            "God" => Some(Self::Archon),
            "agent · manager" => Some(Self::Power),
            "agent" | "agent · program" => Some(Self::Angel),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Pleroma => "Pleroma",
            Self::Aeon => "Aeon",
            Self::Archon => "Archon",
            Self::Power => "Power",
            Self::Angel => "Angel",
        }
    }

    fn gloss(self) -> &'static str {
        match self {
            Self::Pleroma => "a fullness: a column of heavens under one light",
            Self::Aeon => "a heaven, with its own Fate and gnosis",
            Self::Archon => "rules a sphere; its host climbs the ladder above it",
            Self::Power => "an Archon's lieutenant: a manager",
            Self::Angel => "who does the work",
        }
    }

    /// The radius of the body as a mark, in chart units.
    fn core(self) -> f32 {
        match self {
            Self::Pleroma => 2.2,
            Self::Aeon => 0.9,
            Self::Archon => 0.95,
            Self::Power => 0.42,
            Self::Angel => 0.27,
        }
    }

    /// Below this many pixels of mark its name is not written unasked.
    fn legible(self) -> f32 {
        match self {
            Self::Pleroma | Self::Aeon => 0.0,
            Self::Archon => 2.2,
            Self::Power => 6.5,
            Self::Angel => 7.5,
        }
    }

    fn font(self) -> f32 {
        match self {
            Self::Pleroma => 15.0,
            Self::Aeon => 13.5,
            Self::Archon => 12.0,
            Self::Power => 11.0,
            Self::Angel => 10.5,
        }
    }
}

/// A ladder: the helix an Archon's host climbs.
#[derive(Clone, Copy, Default)]
struct Ladder {
    radius: f32,
    rise: f32,
    turn: f32,
    start: f32,
    rungs: usize,
}

impl Ladder {
    /// Where rung `u` is, above the seal. Fractional rungs are between two.
    fn at(self, u: f32) -> V3 {
        let a = self.start + u * self.turn;
        V3::new(
            self.radius * a.cos(),
            FOOT + u * self.rise,
            self.radius * a.sin(),
        )
    }

    fn height(self) -> f32 {
        if self.rungs == 0 {
            2.4
        } else {
            FOOT + (self.rungs - 1) as f32 * self.rise + 1.4
        }
    }
}

/// What joins two bodies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Bond {
    /// A being answers to the one above it on its ladder, or to its Archon.
    Command,
    /// Two heavens paired: what one gives, the other receives.
    Syzygy,
    /// Two beings that talk without a relay.
    Link,
    /// A fact in flight, now.
    Talk,
    /// The same Fate binds both heavens.
    Fate,
}

/// One relationship, drawn as a thread between its two ends.
pub(crate) struct Tie {
    pub(crate) a: usize,
    pub(crate) b: usize,
    pub(crate) bond: Bond,
    label: String,
}

/// Everything one body is bound up with: the bodies to keep lit, and the
/// ties to draw.
#[derive(Default)]
struct Web {
    bodies: std::collections::HashSet<usize>,
    ties: Vec<usize>,
}

/// One body of the chart, where it rests, and what it holds.
pub(crate) struct Body {
    pub(crate) spot: Spot,
    pub(crate) label: String,
    note: String,
    pub(crate) kind: Kind,
    hot: bool,
    crowned: bool,
    parent: Option<usize>,
    depth: usize,
    children: Vec<usize>,
    fates: Vec<(String, String)>,
    /// The Rebis program it is animated by, when it is an animated Angel.
    program: Option<String>,
    /// What that program did the last time it was charged.
    performed: Option<super::tree::Performed>,
    busy: bool,
    total: usize,
    /// How many in its household are working, itself included.
    working: usize,
    /// The body it is placed from, and where it rests relative to it.
    anchor: Option<usize>,
    offset: V3,
    /// A heaven's radius; a Pleroma's is its widest heaven's.
    radius: f32,
    /// An Archon's ladder.
    ladder: Ladder,
    /// A Pleroma's deepest heaven, below its light.
    depth_of_column: f32,
    /// Seconds after the chart opens that it emanates.
    delay: f64,
    /// Where it rests, and where it is this frame, and how far it has come.
    home: V3,
    at: V3,
    shown: f32,
}

/// The whole chart at rest.
#[derive(Default)]
pub(crate) struct Chart {
    pub(crate) bodies: Vec<Body>,
    index: HashMap<Spot, usize>,
    roots: Vec<usize>,
    /// The centre of everything and how far it goes.
    centre: V3,
    reach: f32,
    /// How many of each kind there are, and how many are working.
    census: [usize; 5],
    working: usize,
    fates: usize,
    /// Every relationship in the chart, and which of them touch each body.
    pub(crate) ties: Vec<Tie>,
    touching: Vec<Vec<usize>>,
    /// How brightly each body is drawn this frame: 1 unless something else
    /// is being looked at and it is not bound up with it.
    emphasis: Vec<f32>,
}

impl Chart {
    pub(crate) fn of(grove: &Grove, all: bool) -> Self {
        let mut chart = Self::default();
        let roots: Vec<&Limb> = if all {
            grove.roots.iter().collect()
        } else {
            grove.roots.iter().take(1).collect()
        };
        for root in roots {
            if let Some(index) = chart.grow(root, None, 0) {
                chart.roots.push(index);
            }
        }
        chart.raise();
        for body in &chart.bodies {
            chart.census[body.kind as usize] += 1;
            chart.working += usize::from(body.hot);
            chart.fates += body.fates.len();
        }
        chart.index = chart
            .bodies
            .iter()
            .enumerate()
            .map(|(n, body)| (body.spot.clone(), n))
            .collect();
        chart.weave(grove);
        chart
    }

    /// Every relationship as a tie: command down every ladder, the grove's
    /// syzygies, links and talk, and a Fate shared by two heavens.
    fn weave(&mut self, grove: &Grove) {
        let mut ties = Vec::new();
        for (n, body) in self.bodies.iter().enumerate() {
            if matches!(body.kind, Kind::Power | Kind::Angel) {
                if let Some(parent) = body.parent {
                    ties.push(Tie {
                        a: n,
                        b: parent,
                        bond: Bond::Command,
                        label: "answers to".into(),
                    });
                }
            }
        }
        for (from, to, flows) in &grove.bonds {
            if let (Some(a), Some(b)) = (self.find(from), self.find(to)) {
                ties.push(Tie {
                    a,
                    b,
                    bond: Bond::Syzygy,
                    label: flows.clone(),
                });
            }
        }
        for (x, y) in &grove.links {
            if let (Some(a), Some(b)) = (self.find(x), self.find(y)) {
                ties.push(Tie {
                    a,
                    b,
                    bond: Bond::Link,
                    label: "talks with".into(),
                });
            }
        }
        for (from, to, verb) in &grove.talk {
            if let (Some(a), Some(b)) = (self.find(from), self.find(to)) {
                ties.push(Tie {
                    a,
                    b,
                    bond: Bond::Talk,
                    label: verb.clone(),
                });
            }
        }
        // A Fate by the same name in several heavens joins them, in order, so
        // a Fate that binds a whole column reads as one thread down it.
        let mut bound: std::collections::BTreeMap<&str, Vec<usize>> = Default::default();
        for (n, body) in self.bodies.iter().enumerate() {
            for (name, _) in &body.fates {
                bound.entry(name.as_str()).or_default().push(n);
            }
        }
        for (name, heavens) in bound {
            for pair in heavens.windows(2) {
                ties.push(Tie {
                    a: pair[0],
                    b: pair[1],
                    bond: Bond::Fate,
                    label: name.to_string(),
                });
            }
        }
        let mut touching = vec![Vec::new(); self.bodies.len()];
        for (k, tie) in ties.iter().enumerate() {
            touching[tie.a].push(k);
            touching[tie.b].push(k);
        }
        self.ties = ties;
        self.touching = touching;
    }

    /// What one body is bound up with: what it serves, up to the light; all
    /// that serves it; and every tie that reaches into it, with whatever is
    /// at the far end and the line up from that.
    fn web(&self, focus: usize) -> Web {
        let mut web = Web::default();
        let reach = |web: &mut Web, n: usize| {
            for step in self.lineage(n) {
                web.bodies.insert(step);
            }
        };
        reach(&mut web, focus);
        let inside = focus..focus + self.bodies[focus].total;
        for member in inside.clone() {
            web.bodies.insert(member);
        }
        let mut seen = std::collections::HashSet::new();
        for member in inside.clone() {
            for &k in &self.touching[member] {
                if !seen.insert(k) {
                    continue;
                }
                let tie = &self.ties[k];
                let far = if inside.contains(&tie.a) {
                    tie.b
                } else {
                    tie.a
                };
                web.ties.push(k);
                reach(&mut web, far);
            }
        }
        // And the command above it: its own line up the ladder.
        for step in self.lineage(focus) {
            for &k in &self.touching[step] {
                let tie = &self.ties[k];
                if tie.bond == Bond::Command && tie.a == step && seen.insert(k) {
                    web.ties.push(k);
                }
            }
        }
        web
    }

    fn grow(&mut self, limb: &Limb, parent: Option<usize>, depth: usize) -> Option<usize> {
        let kind = Kind::of(limb.kind)?;
        let index = self.bodies.len();
        self.bodies.push(Body {
            spot: limb.spot.clone(),
            label: limb.label.clone(),
            note: limb.note.clone(),
            kind,
            hot: limb.hot,
            crowned: limb.crowned,
            parent,
            depth,
            children: Vec::new(),
            fates: Vec::new(),
            program: limb.program.clone(),
            performed: limb.performed.clone(),
            busy: limb.hot,
            total: 1,
            working: usize::from(limb.hot),
            anchor: None,
            offset: V3::default(),
            radius: 0.0,
            ladder: Ladder::default(),
            depth_of_column: 0.0,
            delay: 0.0,
            home: V3::default(),
            at: V3::default(),
            shown: 1.0,
        });
        let mut children = Vec::new();
        let mut fates = Vec::new();
        if depth < DEEPEST {
            for child in &limb.children {
                if child.kind == "law" {
                    fates.push((child.label.clone(), child.note.clone()));
                } else if let Some(grown) = self.grow(child, Some(index), depth + 1) {
                    children.push(grown);
                }
            }
        }
        let busy = limb.hot || children.iter().any(|&c| self.bodies[c].busy);
        let total = 1 + children
            .iter()
            .map(|&c| self.bodies[c].total)
            .sum::<usize>();
        let working = usize::from(limb.hot)
            + children
                .iter()
                .map(|&c| self.bodies[c].working)
                .sum::<usize>();
        let body = &mut self.bodies[index];
        body.working = working;
        body.children = children;
        body.fates = fates;
        body.busy = busy;
        body.total = total;
        Some(index)
    }

    /// Hang every heaven in its column, set every seal on its heaven, and
    /// raise every ladder; then stand the columns side by side.
    fn raise(&mut self) {
        let mut widths = Vec::new();
        for &root in &self.roots.clone() {
            let aeons: Vec<usize> = self.bodies[root]
                .children
                .iter()
                .copied()
                .filter(|&c| self.bodies[c].kind == Kind::Aeon)
                .collect();
            let mut heights = Vec::new();
            let mut radii = Vec::new();
            let mut widest: f32 = 10.0;
            for &aeon in &aeons {
                let (radius, tallest) = self.set_seals(aeon);
                widest = widest.max(radius);
                heights.push(tallest);
                radii.push(radius);
            }
            // The first heaven hangs under the light, each next one under the
            // last with room for its own ladders to stand.
            let light = heights.first().copied().unwrap_or(0.0).max(4.0) + VEIL + 2.0;
            let mut y = -light;
            for (n, &aeon) in aeons.iter().enumerate() {
                if n > 0 {
                    // Wide heavens hang further apart, so that seen from the
                    // side of the column one never lies across the next.
                    let apart = VEIL.max((radii[n] + radii[n - 1]) * 0.5 * 0.9);
                    y -= heights[n] + apart;
                }
                let body = &mut self.bodies[aeon];
                body.anchor = Some(root);
                body.offset = V3::new(0.0, y, 0.0);
                body.delay = 0.35 + n as f64 * 0.24;
            }
            let body = &mut self.bodies[root];
            body.radius = widest;
            body.depth_of_column = -y;
            widths.push(widest);
            // Anything else a Pleroma holds directly waits beside its light.
            for (n, &other) in self.bodies[root].children.clone().iter().enumerate() {
                if self.bodies[other].kind != Kind::Aeon {
                    let body = &mut self.bodies[other];
                    body.anchor = Some(root);
                    body.offset = V3::new(4.0 + n as f32 * 2.0, 0.0, 0.0);
                }
            }
        }
        // The columns stand side by side, far enough apart to walk between.
        let total: f32 = widths.iter().map(|w| w * 2.0 + 56.0).sum::<f32>() - 56.0;
        let mut x = -total * 0.5;
        for (n, &root) in self.roots.clone().iter().enumerate() {
            x += widths[n];
            self.bodies[root].home = V3::new(x, 0.0, 0.0);
            self.bodies[root].offset = V3::new(x, 0.0, 0.0);
            x += widths[n] + 56.0;
        }
        // Everything rests where its anchor puts it. Anchors come first in
        // the list, because the list is the hierarchy in order.
        let mut lowest: f32 = 0.0;
        let mut spread: f32 = 10.0;
        for n in 0..self.bodies.len() {
            let home = match self.bodies[n].anchor {
                Some(anchor) => self.bodies[anchor].home + self.bodies[n].offset,
                None => self.bodies[n].offset,
            };
            self.bodies[n].home = home;
            self.bodies[n].at = home;
            lowest = lowest.min(home.y);
            spread = spread.max(home.x.abs() + self.bodies[n].radius);
        }
        self.centre = V3::new(0.0, lowest * 0.5, 0.0);
        self.reach = (spread * spread + (lowest * 0.5) * (lowest * 0.5))
            .sqrt()
            .max(12.0);
    }

    /// Set a heaven's seals, sunflower-wise, and raise each one's ladder.
    /// Returns the heaven's radius and its tallest ladder.
    fn set_seals(&mut self, aeon: usize) -> (f32, f32) {
        let archons: Vec<usize> = self.bodies[aeon]
            .children
            .iter()
            .copied()
            .filter(|&c| self.bodies[c].kind == Kind::Archon)
            .collect();
        let mut footprint: f32 = 0.0;
        let mut tallest: f32 = 0.0;
        let aeon_delay = 0.35 + 0.24 * self.roots.len() as f64;
        for &archon in &archons {
            let rungs = self.bodies[archon].total - 1;
            let radius = (1.6 + (rungs as f32).sqrt() * 0.42).min(9.0);
            let ladder = Ladder {
                radius,
                rise: (34.0 / rungs.max(1) as f32).clamp(0.5, 1.7),
                turn: (2.6 / radius).clamp(0.3, 1.1),
                start: seed(&self.bodies[archon].spot),
                rungs,
            };
            footprint = footprint.max(radius + 3.2);
            tallest = tallest.max(ladder.height());
            self.bodies[archon].ladder = ladder;
            // The host, in the order it stands in the hierarchy: a Power and
            // then everyone under it, so a team climbs together.
            let mut delay = 0.0;
            for (rung, being) in (archon + 1..archon + 1 + rungs).enumerate() {
                let body = &mut self.bodies[being];
                body.anchor = Some(archon);
                body.offset = ladder.at(rung as f32);
                body.delay = 0.3 + delay;
                delay = (delay + 0.035).min(1.6);
            }
        }
        let spacing = (2.0 * footprint + 6.0) / 1.3;
        let turn = seed(&self.bodies[aeon].spot);
        let mut reach: f32 = 0.0;
        for (n, &archon) in archons.iter().enumerate() {
            let r = if archons.len() == 1 {
                0.0
            } else {
                spacing * (n as f32 + 0.5).sqrt()
            };
            let a = turn + n as f32 * GOLDEN_ANGLE;
            let body = &mut self.bodies[archon];
            body.anchor = Some(aeon);
            // The heaven's own light pierces it at the centre; no seal sits there.
            let r = r + if archons.len() == 1 { 0.0 } else { 2.5 };
            body.offset = V3::new(r * a.cos(), 0.0, r * a.sin());
            body.delay = 0.35 + (n as f64 * 0.05).min(1.0);
            reach = reach.max(r);
        }
        let _ = aeon_delay;
        let radius = (reach + footprint + 4.0).max(12.0);
        self.bodies[aeon].radius = radius;
        (radius, tallest)
    }

    pub(crate) fn find(&self, spot: &Spot) -> Option<usize> {
        self.index.get(spot).copied()
    }

    fn lineage(&self, index: usize) -> Vec<usize> {
        let mut line = vec![index];
        let mut at = index;
        while let Some(parent) = self.bodies[at].parent {
            line.push(parent);
            at = parent;
        }
        line.reverse();
        line
    }

    fn siblings(&self, index: usize) -> &[usize] {
        match self.bodies[index].parent {
            Some(parent) => &self.bodies[parent].children,
            None => &self.roots,
        }
    }

    /// The heaven a body belongs to, if it belongs to one.
    fn heaven_of(&self, index: usize) -> Option<usize> {
        self.lineage(index)
            .into_iter()
            .find(|&n| self.bodies[n].kind == Kind::Aeon)
    }

    /// The Pleroma a body belongs to.
    fn column_of(&self, index: usize) -> usize {
        self.lineage(index)[0]
    }
}

fn seed(spot: &Spot) -> f32 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    spot.hash(&mut hasher);
    (hasher.finish() % 10_000) as f32 / 10_000.0 * TAU
}

/// The traveller's eye: what it looks at, from which bearing and height, and
/// how far away.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Eye {
    target: V3,
    yaw: f32,
    pitch: f32,
    distance: f32,
    /// How the world has been turned in the hand, in front of the eye.
    world: Tumble,
}

impl Default for Eye {
    fn default() -> Self {
        Self {
            target: V3::default(),
            yaw: 0.55,
            pitch: 0.5,
            distance: 60.0,
            world: Tumble::LEVEL,
        }
    }
}

/// The eye over a rectangle of screen.
#[derive(Clone, Copy)]
struct View {
    rect: Rect,
    eye: Eye,
    focal: f32,
}

/// A point as the eye sees it.
#[derive(Clone, Copy)]
struct Seen {
    at: Pos2,
    /// Pixels per chart unit, there.
    scale: f32,
    depth: f32,
}

impl View {
    fn new(rect: Rect, eye: Eye) -> Self {
        Self {
            rect,
            eye,
            focal: rect.width().min(rect.height()) * 1.25,
        }
    }

    fn turn(&self, d: V3) -> V3 {
        let (sy, cy) = self.eye.yaw.sin_cos();
        let (sp, cp) = self.eye.pitch.sin_cos();
        let x1 = d.x * cy - d.z * sy;
        let z1 = d.x * sy + d.z * cy;
        V3::new(x1, d.y * cp + z1 * sp, -d.y * sp + z1 * cp)
    }

    fn unturn(&self, c: V3) -> V3 {
        let (sy, cy) = self.eye.yaw.sin_cos();
        let (sp, cp) = self.eye.pitch.sin_cos();
        let y = c.y * cp - c.z * sp;
        let z1 = c.y * sp + c.z * cp;
        V3::new(c.x * cy + z1 * sy, y, -c.x * sy + z1 * cy)
    }

    fn see(&self, p: V3) -> Option<Seen> {
        let c = self.turn(self.eye.world.place(p) - self.eye.target);
        let depth = self.eye.distance + c.z;
        if depth < 0.4 {
            return None;
        }
        let scale = self.focal / depth;
        Some(Seen {
            at: self.rect.center() + egui::vec2(c.x * scale, -c.y * scale),
            scale,
            depth,
        })
    }

    /// Where the eye is.
    fn origin(&self) -> V3 {
        self.eye.target + self.unturn(V3::new(0.0, 0.0, -self.eye.distance))
    }

    /// Where the ray through a screen point meets the level `y`.
    fn ground(&self, screen: Pos2, y: f32) -> Option<V3> {
        let d = screen - self.rect.center();
        let ray = self.unturn(V3::new(d.x / self.focal, -d.y / self.focal, 1.0));
        let from = self.origin();
        if ray.y.abs() < 1e-4 {
            return None;
        }
        let t = (y - from.y) / ray.y;
        (t > 0.0).then(|| from + ray * t)
    }

    /// Where the ray through a screen point meets the chart's level `y`, the
    /// world turned: the answer is a point of the chart.
    fn ground_of_chart(&self, screen: Pos2, y: f32) -> Option<V3> {
        let d = screen - self.rect.center();
        let world = self.eye.world;
        let ray = world.unrotate(self.unturn(V3::new(d.x / self.focal, -d.y / self.focal, 1.0)));
        let from = world.unplace(self.origin());
        if ray.y.abs() < 1e-4 {
            return None;
        }
        let t = (y - from.y) / ray.y;
        (t > 0.0).then(|| from + ray * t)
    }
}

#[derive(Clone)]
struct Flight {
    eye: Eye,
    follow: Option<Spot>,
}

/// The editor's forms. One card is open at a time, so one set of fields
/// serves every kind of body; they are cleared when the card changes.
#[derive(Default)]
struct EditForm {
    for_spot: Option<Spot>,
    name: String,
    text: String,
    model: String,
    message: String,
    every: String,
    vigil: String,
    shots: String,
    steps: String,
    manager: bool,
}

/// The heavens and everything the hand does to them.
pub(crate) struct Heavens {
    eye: Eye,
    flight: Option<Flight>,
    fitted: bool,
    framing: Option<f32>,
    born: HashMap<Spot, f64>,
    opened: bool,
    last_time: f64,
    hovered: Option<Spot>,
    card: Option<Spot>,
    followed: Option<Spot>,
    search: String,
    pub(crate) full: bool,
    legend: bool,
    /// What a thrown hand is still carrying: a slide and a turn, in pixels a
    /// second, dying away.
    glide: Vec2,
    spin: Vec2,
    /// A thrown look, still turning the head.
    sway: Vec2,
    /// What the hand took hold of when it pressed, and how deep: panned at
    /// that depth, orbited about that point.
    grasp: Option<(V3, f32)>,
    /// Whether every relationship is drawn, not only those of what is in hand.
    web_on: bool,
    /// Whether this chart may edit what it shows: on in the Multiverse tab,
    /// off where it is only a picture (Home). Set by the owner every frame.
    pub(crate) editable: bool,
    /// Edit mode: cards grow their forms and a drag from a body is a gesture.
    edit_on: bool,
    /// What the editor's forms hold, for the body whose card is open.
    form: EditForm,
    /// A gesture in progress: the body a drag in edit mode began on.
    wire: Option<usize>,
    /// The Now panel: shown, hidden, or left to the width of the chart.
    now: Option<bool>,
    tour: Option<(usize, f64)>,
    /// Whether the map has the keyboard: taken by a press on it, given back
    /// by a press anywhere else. Hovering never takes it.
    engaged: bool,
    /// Whose performance the open card is replaying, and when that began in
    /// the UI's clock: a new card starts its replay from the beginning.
    replay: Option<(usize, f64)>,
    /// The fly camera's speed, carried between frames so a key eases in and
    /// out rather than jerking, in chart units per second.
    drift: V3,
    chart: Chart,
    built: Option<(usize, usize, usize, usize, bool)>,
    #[cfg(test)]
    pub(crate) painted: usize,
}

impl Default for Heavens {
    fn default() -> Self {
        Self {
            eye: Eye::default(),
            flight: None,
            fitted: false,
            framing: None,
            born: HashMap::new(),
            opened: false,
            last_time: 0.0,
            hovered: None,
            card: None,
            followed: None,
            search: String::new(),
            full: false,
            legend: false,
            glide: Vec2::ZERO,
            spin: Vec2::ZERO,
            sway: Vec2::ZERO,
            grasp: None,
            web_on: true,
            editable: false,
            edit_on: false,
            form: EditForm::default(),
            wire: None,
            now: None,
            tour: None,
            engaged: false,
            replay: None,
            drift: V3::new(0.0, 0.0, 0.0),
            chart: Chart::default(),
            built: None,
            #[cfg(test)]
            painted: 0,
        }
    }
}

/// How far away the eye stands to hold a sphere of this radius in the frame.
/// The focal length is a fixed share of the frame, so this does not depend
/// on the frame's size; it is taken so a call site reads as what it means.
fn distance_for(_rect: Rect, radius: f32) -> f32 {
    radius.max(1.0) * 1.25 / 0.46
}

impl Heavens {
    pub(crate) fn fit(&mut self) {
        self.fitted = false;
        self.tour = None;
    }

    /// Where the eye goes to see this body: down onto a heaven, level with a
    /// ladder, close to a being.
    fn eye_for(&self, chart: &Chart, index: usize, rect: Rect) -> Eye {
        let body = &chart.bodies[index];
        let yaw = self.eye.yaw;
        match body.kind {
            Kind::Pleroma => {
                let half = body.depth_of_column * 0.5;
                Eye {
                    target: body.home + V3::new(0.0, -half, 0.0),
                    yaw,
                    pitch: 0.34,
                    distance: distance_for(rect, (half * half + body.radius * body.radius).sqrt()),
                    world: Tumble::LEVEL,
                }
            }
            Kind::Aeon => {
                let tallest = body
                    .children
                    .iter()
                    .map(|&c| chart.bodies[c].ladder.height())
                    .fold(0.0, f32::max);
                Eye {
                    target: body.home + V3::new(0.0, tallest * 0.3, 0.0),
                    yaw,
                    pitch: 0.92,
                    distance: distance_for(rect, body.radius * 1.15),
                    world: Tumble::LEVEL,
                }
            }
            Kind::Archon => {
                let height = body.ladder.height();
                Eye {
                    target: body.home + V3::new(0.0, height * 0.5, 0.0),
                    yaw,
                    pitch: 0.28,
                    distance: distance_for(rect, (height * 0.55).max(body.ladder.radius + 2.0)),
                    world: Tumble::LEVEL,
                }
            }
            Kind::Power | Kind::Angel => Eye {
                target: body.home,
                yaw,
                pitch: 0.3,
                distance: distance_for(rect, 3.2),
                world: Tumble::LEVEL,
            },
        }
    }

    fn fly_to(&mut self, chart: &Chart, index: usize, rect: Rect) {
        self.framing = None;
        self.flight = Some(Flight {
            eye: self.eye_for(chart, index, rect),
            follow: Some(chart.bodies[index].spot.clone()),
        });
    }

    fn whole(&self, chart: &Chart, rect: Rect) -> Eye {
        Eye {
            // A little low, so the whole sits clear of the census along the
            // bottom edge.
            target: chart.centre + V3::new(0.0, -chart.reach * 0.05, 0.0),
            yaw: self.eye.yaw,
            pitch: 0.5,
            distance: distance_for(rect, chart.reach * 1.02),
            world: Tumble::LEVEL,
        }
    }

    fn fly_home(&mut self, chart: &Chart, rect: Rect) {
        self.framing = Some(chart.reach);
        self.flight = Some(Flight {
            eye: self.whole(chart, rect),
            follow: None,
        });
    }

    /// Slide the heavens with the hand: what is at the depth being looked at
    /// moves exactly as far as the pointer did.
    fn pan_by(&mut self, rect: Rect, d: Vec2) {
        let view = View::new(rect, self.eye);
        // At the depth of what was grasped, not of the camera's own focus:
        // close in, those are far apart, and panning by the focus crawls.
        let depth = self.grasp.map_or(self.eye.distance, |(_, depth)| depth);
        let per = depth.max(0.5) / view.focal;
        let right = view.unturn(V3::new(1.0, 0.0, 0.0));
        let up = view.unturn(V3::new(0.0, 1.0, 0.0));
        self.eye.target = self.eye.target - right * (d.x * per) + up * (d.y * per);
    }

    /// Orbit: across goes round the grasped point in the level of the heavens
    /// (about the vertical), down or up swings over them or under them. The
    /// grasped point stays exactly where it is on the screen; with nothing
    /// grasped the orbit is about what the eye looks at.
    fn turn_by(&mut self, rect: Rect, d: Vec2) {
        let pivot = self.grasp.map(|(point, _)| point);
        let held = pivot.map(|p| View::new(rect, self.eye).turn(p - self.eye.target));
        self.eye.yaw -= d.x * 0.006;
        self.eye.pitch = (self.eye.pitch + d.y * 0.004).clamp(-1.45, 1.45);
        if let (Some(p), Some(c)) = (pivot, held) {
            self.eye.target = p - View::new(rect, self.eye).unturn(c);
        }
    }

    /// Take hold of what is under the hand: the nearest mark there, or else
    /// the glass of the nearest heaven the ray passes through. Returns the
    /// point and how deep it is from the eye.
    fn grasp_at(&self, chart: &Chart, view: View, at: Pos2) -> Option<(V3, f32)> {
        if let Some(n) = hit(chart, view, at) {
            let body = &chart.bodies[n];
            if body.kind != Kind::Aeon {
                return view
                    .see(body.at)
                    .map(|seen| (view.eye.world.place(body.at), seen.depth));
            }
        }
        chart
            .bodies
            .iter()
            .filter(|b| b.kind == Kind::Aeon && b.shown > 0.2)
            .filter_map(|b| {
                let point = view.ground_of_chart(at, b.at.y)?;
                let d = point - b.at;
                ((d.x * d.x + d.z * d.z).sqrt() <= b.radius * 1.4)
                    .then(|| {
                        view.see(point)
                            .map(|seen| (view.eye.world.place(point), seen.depth))
                    })
                    .flatten()
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// Turn the eye where it stands, as a head turns: across looks left or
    /// right, down looks down. The eye does not move; what it looks at does.
    fn look_by(&mut self, rect: Rect, d: Vec2) {
        let origin = View::new(rect, self.eye).origin();
        self.eye.yaw += d.x * 0.004;
        self.eye.pitch = (self.eye.pitch + d.y * 0.003).clamp(-1.45, 1.45);
        let view = View::new(rect, self.eye);
        self.eye.target = origin + view.unturn(V3::new(0.0, 0.0, self.eye.distance));
    }

    fn take_hold(&mut self) {
        self.framing = None;
        self.flight = None;
        self.tour = None;
        self.engaged = true;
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
        if self.full {
            let (rect, response) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), height),
                egui::Sense::click(),
            );
            ui.painter()
                .rect_stroke(rect, 6.0, Stroke::new(1.0, ink.rule));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "The heavens are open full screen · Esc returns",
                egui::FontId::proportional(12.0),
                ink.faint,
            );
            if response.clicked() {
                self.full = false;
            }
            let screen = ui.ctx().screen_rect();
            let mut actions = Vec::new();
            egui::Area::new(egui::Id::new("heavens-full"))
                .order(egui::Order::Foreground)
                .fixed_pos(screen.min)
                .show(ui.ctx(), |ui| {
                    ui.set_min_size(screen.size());
                    ui.painter().rect_filled(screen, 0.0, ink.ground);
                    actions = self.chart_ui(ui, ink, grove, layers, selected, screen, unread);
                });
            return actions;
        }
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::hover(),
        );
        self.chart_ui(ui, ink, grove, layers, selected, rect, unread)
    }

    #[allow(clippy::too_many_arguments)]
    fn chart_ui(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        grove: &Grove,
        layers: Layers,
        selected: Option<&Spot>,
        rect: Rect,
        unread: bool,
    ) -> Vec<Action> {
        // A grove is only ever replaced whole, and the new one is built while
        // the old still lives, so its buffer is never the one it replaced.
        let built = (
            grove.roots.as_ptr() as usize,
            grove.roots.len(),
            grove.bonds.len(),
            grove.talk.len(),
            layers.all,
        );
        if self.built != Some(built) {
            self.chart = Chart::of(grove, layers.all);
            self.built = Some(built);
        }
        let mut chart = std::mem::take(&mut self.chart);
        let actions = self.frame(ui, ink, grove, layers, selected, rect, unread, &mut chart);
        self.chart = chart;
        actions
    }

    #[allow(clippy::too_many_arguments)]
    fn frame(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        grove: &Grove,
        layers: Layers,
        selected: Option<&Spot>,
        rect: Rect,
        unread: bool,
        chart: &mut Chart,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        let response = ui.interact(rect, ui.id().with("heavens"), egui::Sense::click_and_drag());
        let now = ui.input(|i| i.time);
        let dt = if self.last_time == 0.0 {
            0.0
        } else {
            (now - self.last_time).clamp(0.0, 0.1) as f32
        };
        self.last_time = now;
        let mut animating = self.emanate(chart, now);

        if !self.fitted && !chart.bodies.is_empty() {
            self.eye = self.whole(chart, rect);
            self.fitted = true;
            self.flight = None;
            self.framing = Some(chart.reach);
        }
        if self
            .framing
            .is_some_and(|framed| (chart.reach - framed).abs() > framed * 0.02)
        {
            self.fly_home(chart, rect);
        }
        let farthest = distance_for(rect, chart.reach) * 3.0;

        // The keyboard is the map's once it is clicked (or dragged) and until
        // a press lands anywhere else; merely passing over it takes nothing.
        if ui.input(|i| i.pointer.any_pressed()) {
            let on_map = ui
                .input(|i| i.pointer.press_origin())
                .is_some_and(|at| rect.contains(at))
                && response.contains_pointer();
            if on_map {
                self.engaged = true;
            } else if !self.full {
                self.engaged = false;
            }
        }
        animating |= self.fly(ui, rect, dt);
        // The hand: pressing takes hold of what is under it. A plain drag
        // carries the heavens so that point stays under the pointer, at any
        // zoom; the right button, the middle one, or a drag with Ctrl or Alt
        // held orbits the eye around that point, over the heavens or under
        // them. Either keeps going a little when let go.
        // A plain drag moves the camera, as a person turns their head: it
        // looks around from where the eye stands. The right button (or
        // Ctrl/Alt) does not move the camera at all: it turns the world
        // itself, about its centre, like a globe in the hand. Shift or the
        // middle button slides the view, keeping the point taken under the
        // hand.
        let modifiers = ui.input(|i| i.modifiers);
        let turning = response.dragged_by(egui::PointerButton::Secondary)
            || (response.dragged_by(egui::PointerButton::Primary)
                && (modifiers.ctrl || modifiers.alt || modifiers.command));
        let panning = response.dragged_by(egui::PointerButton::Middle)
            || (response.dragged_by(egui::PointerButton::Primary) && modifiers.shift);
        let grabbing = response.dragged() && panning;
        if response.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin());
            self.grasp = origin.and_then(|at| self.grasp_at(chart, View::new(rect, self.eye), at));
            // In edit mode a plain drag that begins on a body is a gesture:
            // it draws a thread to wherever it is let go.
            self.wire = None;
            if self.edit_on && self.editable && !turning && !panning {
                self.wire = origin.and_then(|at| hit(chart, View::new(rect, self.eye), at));
            }
        }
        let wiring = self.wire.is_some() && response.dragged() && !turning && !panning;
        if response.drag_stopped() {
            if let Some(from) = self.wire.take() {
                let view = View::new(rect, self.eye);
                let to = ui
                    .input(|i| i.pointer.interact_pos())
                    .and_then(|at| hit(chart, view, at));
                if let Some(edit) = to.and_then(|to| gesture(chart, from, to).map(|(edit, _)| edit))
                {
                    actions.push(Action::Edit(edit));
                }
            }
        }
        if wiring {
            // The thread, and what letting go here would do.
            let view = View::new(rect, self.eye);
            if let (Some(from), Some(at)) = (
                self.wire.and_then(|from| view.see(chart.bodies[from].at)),
                ui.input(|i| i.pointer.interact_pos()),
            ) {
                let target = hit(chart, view, at);
                let said = self
                    .wire
                    .zip(target)
                    .and_then(|(a, b)| gesture(chart, a, b))
                    .map(|(_, said)| said);
                let painter = ui.painter_at(rect);
                let colour = if said.is_some() {
                    ink.accent
                } else {
                    ink.faint
                };
                painter.extend(egui::Shape::dashed_line(
                    &[from.at, at],
                    Stroke::new(1.6, colour),
                    6.0,
                    4.0,
                ));
                painter.circle_filled(from.at, 4.0, colour);
                if let Some(seen) = target.and_then(|t| view.see(chart.bodies[t].at)) {
                    painter.circle_stroke(seen.at, 10.0, Stroke::new(1.6, colour));
                }
                let label = said.unwrap_or_else(|| "let go on something this can reach".into());
                let galley =
                    painter.layout_no_wrap(label, egui::FontId::proportional(12.0), ink.ink);
                let place = Rect::from_min_size(at + egui::vec2(14.0, 10.0), galley.size())
                    .expand2(egui::vec2(8.0, 4.0));
                painter.rect_filled(place, 6.0, ink.chrome);
                painter.rect_stroke(place, 6.0, Stroke::new(1.0, colour));
                painter.galley(place.min + egui::vec2(8.0, 4.0), galley, ink.ink);
            }
            animating = true;
        }
        if response.dragged() && !wiring {
            self.take_hold();
            let d = response.drag_delta();
            let velocity = d / dt.max(1.0 / 240.0);
            if turning {
                // Across turns round, up and down tilts — never a roll, never
                // over the top, so the heavens stay the right way up.
                self.turn_by(rect, d);
                self.spin = self.spin * 0.5 + velocity * 0.5;
                self.glide = Vec2::ZERO;
                self.sway = Vec2::ZERO;
            } else if panning {
                self.pan_by(rect, d);
                self.glide = self.glide * 0.5 + velocity * 0.5;
                self.spin = Vec2::ZERO;
                self.sway = Vec2::ZERO;
            } else {
                self.look_by(rect, d);
                // A head turned and let go drifts on a little, not far: a
                // look that kept spinning would lose what was being looked at.
                self.sway = self.sway * 0.5 + velocity * 0.125;
                self.spin = Vec2::ZERO;
                self.glide = Vec2::ZERO;
            }
        } else if response.drag_stopped() {
            // A hand that stopped before letting go throws nothing.
            if ui.input(|i| i.pointer.velocity().length()) < 40.0 {
                self.glide = Vec2::ZERO;
                self.spin = Vec2::ZERO;
                self.sway = Vec2::ZERO;
            }
        } else if self.glide.length() > 6.0 || self.spin.length() > 6.0 || self.sway.length() > 6.0
        {
            let decay = (-dt * 5.0).exp();
            self.pan_by(rect, self.glide * dt);
            self.turn_by(rect, self.spin * dt);
            self.look_by(rect, self.sway * dt);
            self.glide *= decay;
            self.spin *= decay;
            self.sway *= decay;
            animating = true;
        } else {
            self.glide = Vec2::ZERO;
            self.spin = Vec2::ZERO;
            self.sway = Vec2::ZERO;
            if !response.dragged() {
                self.grasp = None;
            }
        }
        if response.hovered() {
            // Sideways scrolling (a trackpad's) slides the heavens sideways.
            let sideways = ui.input(|i| i.smooth_scroll_delta.x);
            if sideways.abs() > 0.01 {
                self.take_hold();
                self.pan_by(rect, egui::vec2(sideways, 0.0));
            }
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            // The wheel is the chart's while the hand is on it: a page the
            // chart sits in must not scroll away under a zoom.
            ui.input_mut(|i| {
                i.smooth_scroll_delta = Vec2::ZERO;
                i.raw_scroll_delta = Vec2::ZERO;
            });
            let factor = (-scroll * 0.0018).exp() / pinch;
            if (factor - 1.0).abs() > 1e-4 {
                self.take_hold();
                let view = View::new(rect, self.eye);
                let before = self.eye.distance;
                let wanted = self.eye.distance * factor;
                self.eye.distance = wanted.clamp(1.2, farthest);
                // Toward the hand: what is under it comes nearer by the same
                // share, so it stays under the pointer as you close in.
                let under = response.hover_pos().and_then(|at| {
                    self.grasp_at(chart, view, at)
                        .map(|(point, _)| point)
                        .or_else(|| view.ground(at, self.eye.target.y))
                });
                if let Some(under) = under {
                    let k = 1.0 - self.eye.distance / before;
                    self.eye.target = self.eye.target + (under - self.eye.target) * k;
                }
                // Past the nearest the eye may stand, it flies on instead of
                // stopping short: the whole eye moves forward.
                if wanted < 1.2 {
                    let forward = view.unturn(V3::new(0.0, 0.0, 1.0));
                    self.eye.target = self.eye.target + forward * (1.2 - wanted) * 3.0;
                }
            }
        }

        if selected != self.followed.as_ref() {
            self.followed = selected.cloned();
            if let Some(index) = selected.and_then(|spot| chart.find(spot)) {
                self.fly_to(chart, index, rect);
            }
        }
        self.tour_step(chart, rect, now, dt);
        animating |= self.tour.is_some();

        if let Some(flight) = self.flight.clone() {
            let mut goal = flight.eye;
            if let Some(index) = flight.follow.as_ref().and_then(|spot| chart.find(spot)) {
                let rest = self.eye_for(chart, index, rect);
                goal.target = rest.target;
            }
            goal.distance = goal.distance.clamp(1.2, farthest);
            let k = 1.0 - (-FLIGHT * dt.max(1.0 / 60.0)).exp();
            let e = &mut self.eye;
            e.target = e.target + (goal.target - e.target) * k;
            e.world = e.world.toward(goal.world, k);
            e.pitch += (goal.pitch - e.pitch) * k;
            let mut turn = (goal.yaw - e.yaw) % TAU;
            if turn > PI {
                turn -= TAU;
            } else if turn < -PI {
                turn += TAU;
            }
            e.yaw += turn * k;
            let (from, to) = (e.distance.ln(), goal.distance.ln());
            e.distance = (from + (to - from) * k).exp();
            let settled = (goal.target - e.target).length() < e.distance * 0.002
                && (to - e.distance.ln()).abs() < 0.004
                && (goal.pitch - e.pitch).abs() < 0.002
                && {
                    let d = e.world;
                    let g = goal.world;
                    (d.w * g.w + d.x * g.x + d.y * g.y + d.z * g.z).abs() > 0.999_99
                        && (d.shift - g.shift).length() < e.distance * 0.002
                };
            if settled {
                self.eye.world = goal.world;
                self.flight = None;
            } else {
                animating = true;
            }
        }

        let view = View::new(rect, self.eye);
        let pointer = response.hover_pos().filter(|at| rect.contains(*at));
        let over = pointer.and_then(|at| hit(chart, view, at));
        self.hovered = over.map(|index| chart.bodies[index].spot.clone());
        // A right-click on a body offers its name — and its program, for an
        // Angel animated by one — in the window's menu.
        if let (Some(index), Some(at)) = (over, pointer) {
            let body = &chart.bodies[index];
            let spot = Rect::from_center_size(at, egui::vec2(28.0, 28.0));
            crate::chrome::note_target(
                ui,
                spot,
                crate::chrome::Target::Copy {
                    what: "name".into(),
                    text: body.label.clone(),
                },
            );
            if let Some(program) = &body.program {
                crate::chrome::note_target(
                    ui,
                    spot,
                    crate::chrome::Target::Copy {
                        what: "program".into(),
                        text: program.clone(),
                    },
                );
            }
        }
        if turning {
            if let Some(at) = self
                .grasp
                .and_then(|(point, _)| View::new(rect, self.eye).see(point))
            {
                let painter = ui.painter_at(rect);
                painter.circle_stroke(at.at, 9.0, Stroke::new(1.2, ink.ink.gamma_multiply(0.85)));
                for dir in [egui::vec2(1.0, 0.0), egui::vec2(0.0, 1.0)] {
                    painter.line_segment(
                        [at.at - dir * 14.0, at.at - dir * 5.0],
                        Stroke::new(1.0, ink.ink.gamma_multiply(0.8)),
                    );
                    painter.line_segment(
                        [at.at + dir * 5.0, at.at + dir * 14.0],
                        Stroke::new(1.0, ink.ink.gamma_multiply(0.8)),
                    );
                }
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::AllScroll);
        } else if grabbing {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if over.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        } else if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        let lit: Vec<usize> = [over, self.card.as_ref().and_then(|s| chart.find(s))]
            .into_iter()
            .flatten()
            .chain(selected.and_then(|spot| chart.find(spot)))
            .collect();

        // Whatever the hand is on, or the card is open for, lights its web
        // and lets everything it is not bound up with fall back.
        let focus = over.or_else(|| self.card.as_ref().and_then(|s| chart.find(s)));
        let web = focus.map(|f| chart.web(f));
        chart.emphasis = match &web {
            Some(web) if web.bodies.len() < chart.bodies.len() => (0..chart.bodies.len())
                .map(|n| if web.bodies.contains(&n) { 1.0 } else { 0.2 })
                .collect(),
            _ => Vec::new(),
        };
        let painter = ui.painter_at(rect);
        let activity = paint(
            &painter,
            ink,
            chart,
            view,
            layers,
            grove,
            &lit,
            if layers.animate { now } else { 0.0 },
            web.as_ref(),
            self.web_on,
            focus,
        );
        #[cfg(test)]
        {
            self.painted = chart.bodies.len();
        }
        if chart.bodies.is_empty() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if unread {
                    "Reading the store…"
                } else {
                    "Nothing has emanated here yet."
                },
                egui::FontId::proportional(13.0),
                ink.faint,
            );
        }

        if response.clicked() {
            self.engaged = true;
            self.tour = None;
            self.card = over.map(|index| chart.bodies[index].spot.clone());
        }
        if response.double_clicked() {
            match over {
                Some(index) => self.fly_to(chart, index, rect),
                None => self.fly_home(chart, rect),
            }
        }

        actions.extend(self.keys(ui, chart, rect));
        // The keyboard is the map's: said by a hairline in the focus blue.
        if self.engaged && !self.full {
            ui.painter_at(rect)
                .rect_stroke(rect.shrink(1.0), 6.0, Stroke::new(1.5, ink.focus()));
        }
        if let Some(index) = over.filter(|_| self.card.is_none() && !response.dragged()) {
            hover_tip(ui, &response, ink, chart, grove, index);
        }
        self.overlays(ui, ink, chart, view, rect, grove);
        if let Some(index) = self.card.as_ref().and_then(|spot| chart.find(spot)) {
            actions.extend(self.card_ui(ui, ink, chart, index, view, rect, grove));
        } else {
            self.card = None;
        }
        if animating {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        } else if layers.animate && activity {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        actions
    }

    /// Births. Returns whether anything is still emanating.
    fn emanate(&mut self, chart: &mut Chart, now: f64) -> bool {
        let mut moving = false;
        let first = !self.opened && !chart.bodies.is_empty();
        let staged = chart.bodies.len() <= STAGED;
        for n in 0..chart.bodies.len() {
            // A body's moment is its anchor's, and then its own delay.
            let delay = chart.bodies[n].delay;
            let after = chart.bodies[n]
                .anchor
                .and_then(|a| self.born.get(&chart.bodies[a].spot).copied());
            let body = &chart.bodies[n];
            let born = *self.born.entry(body.spot.clone()).or_insert_with(|| {
                if first && staged {
                    after.unwrap_or(now) + delay
                } else if first || !staged {
                    f64::NEG_INFINITY
                } else {
                    now
                }
            });
            let age = ((now - born) / EMANATION).clamp(0.0, 1.0) as f32;
            let shown = age * age * (3.0 - 2.0 * age);
            moving |= age < 1.0;
            let (origin, above) = match body.anchor {
                Some(a) => (chart.bodies[a].at, chart.bodies[a].shown),
                None => (V3::default(), 1.0),
            };
            let body = &mut chart.bodies[n];
            body.shown = shown.min(above.max(0.0));
            body.at = match body.anchor {
                Some(_) => origin + body.offset * body.shown,
                None => body.home,
            };
        }
        if first {
            self.opened = true;
        }
        if self.born.len() > chart.bodies.len() * 2 + 64 {
            self.born.retain(|spot, _| chart.index.contains_key(spot));
        }
        moving
    }

    fn tour_step(&mut self, chart: &Chart, rect: Rect, now: f64, dt: f32) {
        let Some((at, since)) = self.tour else {
            return;
        };
        let stops = tour_stops(chart);
        // The tour turns the heavens slowly while it rests, as a guide walks
        // round what it is showing.
        self.eye.yaw += dt * 0.07;
        if let Some(flight) = &mut self.flight {
            flight.eye.yaw += dt * 0.07;
        }
        if since == 0.0 || now - since >= TOUR_REST {
            let next = if since == 0.0 {
                at
            } else {
                (at + 1) % stops.len()
            };
            self.tour = Some((next, now));
            match stops[next] {
                usize::MAX => {
                    self.flight = Some(Flight {
                        eye: self.whole(chart, rect),
                        follow: None,
                    })
                }
                index => {
                    self.flight = Some(Flight {
                        eye: self.eye_for(chart, index, rect),
                        follow: Some(chart.bodies[index].spot.clone()),
                    })
                }
            }
        }
    }

    /// The fly camera: WASD across and along the way the eye looks, E and Q
    /// up and down, Shift three times as fast. The speed scales with how far
    /// out the eye stands, so the same keys cross the Pleroma from afar and
    /// creep along a ladder up close; it eases in and out. Only while the map
    /// has the keyboard, and never while a field is being typed in.
    fn fly(&mut self, ui: &egui::Ui, rect: Rect, dt: f32) -> bool {
        let active = (self.engaged || self.full) && !ui.ctx().wants_keyboard_input();
        let down = |key| active && ui.input(|i| i.key_down(key));
        let view = View::new(rect, self.eye);
        let forward = view.unturn(V3::new(0.0, 0.0, 1.0));
        let right = view.unturn(V3::new(1.0, 0.0, 0.0));
        let up = V3::new(0.0, 1.0, 0.0);
        let mut wish = V3::new(0.0, 0.0, 0.0);
        for (key, direction) in [
            (egui::Key::W, forward),
            (egui::Key::S, forward * -1.0),
            (egui::Key::D, right),
            (egui::Key::A, right * -1.0),
            (egui::Key::E, up),
            (egui::Key::Q, up * -1.0),
        ] {
            if down(key) {
                wish = wish + direction;
            }
        }
        let steering = wish.length() > 0.0;
        let fast = if ui.input(|i| i.modifiers.shift) {
            3.0
        } else {
            1.0
        };
        // About a screen's depth a second at any distance.
        let speed = self.eye.distance.max(2.0) * 0.9 * fast;
        let goal = if steering {
            wish * (speed / wish.length())
        } else {
            V3::new(0.0, 0.0, 0.0)
        };
        // Ease toward the wanted speed: quick to start, quick to stop.
        let k = 1.0 - (-dt.max(1.0 / 240.0) * if steering { 8.0 } else { 10.0 }).exp();
        self.drift = self.drift + (goal - self.drift) * k;
        if self.drift.length() < speed * 0.002 && !steering {
            self.drift = V3::new(0.0, 0.0, 0.0);
            return false;
        }
        if steering {
            // A key takes the camera from whatever was flying it.
            self.flight = None;
            self.tour = None;
            self.framing = None;
            self.grasp = None;
        }
        self.eye.target = self.eye.target + self.drift * dt;
        true
    }

    fn keys(&mut self, ui: &egui::Ui, chart: &Chart, rect: Rect) -> Vec<Action> {
        let mut actions = Vec::new();
        if !(self.engaged || self.full) || ui.ctx().wants_keyboard_input() {
            return actions;
        }
        let pressed = |key| ui.input(|i| i.key_pressed(key));
        let current = self.card.as_ref().and_then(|spot| chart.find(spot));
        let mut go = None;
        if pressed(egui::Key::Escape) {
            self.tour = None;
            match current.and_then(|index| chart.bodies[index].parent) {
                Some(parent) => go = Some(parent),
                None if current.is_some() => {
                    self.card = None;
                    self.fly_home(chart, rect);
                }
                None if self.full => self.full = false,
                None => self.fly_home(chart, rect),
            }
        }
        // The ascent: the heaven above or below wherever you are.
        let heaven = current
            .and_then(|index| chart.heaven_of(index))
            .or_else(|| context_heaven(chart, View::new(rect, self.eye)));
        for (key, step) in [(egui::Key::PageUp, -1_isize), (egui::Key::PageDown, 1)] {
            if !pressed(key) {
                continue;
            }
            let column = heaven
                .map(|h| chart.column_of(h))
                .or_else(|| chart.roots.first().copied());
            let Some(column) = column else {
                continue;
            };
            let heavens = &chart.bodies[column].children;
            if heavens.is_empty() {
                continue;
            }
            let here = heaven
                .and_then(|h| heavens.iter().position(|&x| x == h))
                .map_or(if step > 0 { -1 } else { heavens.len() as isize }, |p| {
                    p as isize
                });
            let next = (here + step).clamp(0, heavens.len() as isize - 1) as usize;
            go = Some(heavens[next]);
        }
        if let Some(index) = current {
            let siblings = chart.siblings(index);
            let place = siblings.iter().position(|&s| s == index).unwrap_or(0);
            if pressed(egui::Key::ArrowRight) && !siblings.is_empty() {
                go = Some(siblings[(place + 1) % siblings.len()]);
            }
            if pressed(egui::Key::ArrowLeft) && !siblings.is_empty() {
                go = Some(siblings[(place + siblings.len() - 1) % siblings.len()]);
            }
            if pressed(egui::Key::ArrowDown) {
                go = chart.bodies[index].children.first().copied().or(go);
            }
            if pressed(egui::Key::ArrowUp) {
                go = chart.bodies[index].parent.or(go);
            }
            if pressed(egui::Key::Enter) && chart.bodies[index].spot.key.is_some() {
                actions.push(Action::Open(chart.bodies[index].spot.clone()));
            }
        } else if (pressed(egui::Key::ArrowDown) || pressed(egui::Key::ArrowRight))
            && !chart.roots.is_empty()
        {
            go = Some(chart.roots[0]);
        }
        if pressed(egui::Key::F) {
            self.tour = None;
            self.card = None;
            self.fly_home(chart, rect);
        }
        if let Some(index) = go {
            self.tour = None;
            self.card = Some(chart.bodies[index].spot.clone());
            self.fly_to(chart, index, rect);
        }
        actions
    }

    /// The trail, search, altimeter, buttons, legend and the tour's caption.
    fn overlays(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        chart: &Chart,
        view: View,
        rect: Rect,
        grove: &Grove,
    ) {
        let painter = ui.painter_at(rect);
        let inset = rect.shrink(10.0);

        let context = self
            .card
            .as_ref()
            .and_then(|spot| chart.find(spot))
            .or_else(|| context_heaven(chart, view));
        if let Some(index) = context {
            let mut go = None;
            let line = chart.lineage(index);
            ui.allocate_new_ui(
                egui::UiBuilder::new().max_rect(Rect::from_min_size(
                    inset.min,
                    egui::vec2(inset.width() * 0.62, 22.0),
                )),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (n, &step) in line.iter().enumerate() {
                            if n > 0 {
                                ui.label(egui::RichText::new("›").color(ink.faint));
                            }
                            let body = &chart.bodies[step];
                            let text = egui::RichText::new(&body.label)
                                .size(12.0)
                                .color(if step == index { ink.ink } else { ink.mid });
                            if ui
                                .add(egui::Button::new(text).frame(false))
                                .on_hover_text(body.kind.name())
                                .clicked()
                            {
                                go = Some(step);
                            }
                        }
                    });
                },
            );
            if let Some(step) = go {
                self.take_hold();
                self.card = Some(chart.bodies[step].spot.clone());
                self.fly_to(chart, step, rect);
            }
        }

        // Search.
        let field = Rect::from_min_size(
            egui::pos2(inset.right() - 190.0, inset.top()),
            egui::vec2(190.0, 22.0),
        );
        let edit = ui.put(
            field,
            egui::TextEdit::singleline(&mut self.search)
                .hint_text("Find in the Pleroma…  /")
                .desired_width(190.0),
        );
        if self.engaged
            && !ui.ctx().wants_keyboard_input()
            && ui.input(|i| i.key_pressed(egui::Key::Slash))
        {
            edit.request_focus();
        }
        let wanted = self.search.trim().to_lowercase();
        if !wanted.is_empty() {
            let found: Vec<usize> = chart
                .bodies
                .iter()
                .enumerate()
                .filter(|(_, body)| body.label.to_lowercase().contains(&wanted))
                .map(|(n, _)| n)
                .take(8)
                .collect();
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let mut go = enter.then(|| found.first().copied()).flatten();
            egui::Area::new(ui.id().with("heavens-found"))
                .order(egui::Order::Foreground)
                .fixed_pos(field.left_bottom() + egui::vec2(0.0, 4.0))
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_width(field.width() - 12.0);
                        if found.is_empty() {
                            ui.colored_label(ink.faint, "nothing by that name");
                        }
                        for &n in &found {
                            let body = &chart.bodies[n];
                            let under = body
                                .parent
                                .map(|p| chart.bodies[p].label.as_str())
                                .unwrap_or_default();
                            if ui
                                .selectable_label(
                                    false,
                                    format!("{}  ·  {} {}", body.label, body.kind.name(), under),
                                )
                                .clicked()
                            {
                                go = Some(n);
                            }
                        }
                    });
                });
            if let Some(n) = go {
                self.search.clear();
                self.take_hold();
                self.card = Some(chart.bodies[n].spot.clone());
                self.fly_to(chart, n, rect);
            }
        }

        // The altimeter: the column you are in, heaven by heaven.
        let column = context
            .map(|index| chart.column_of(index))
            .or_else(|| chart.roots.first().copied());
        if let Some(column) = column {
            let heavens: Vec<usize> = chart.bodies[column]
                .children
                .iter()
                .copied()
                .filter(|&c| chart.bodies[c].kind == Kind::Aeon)
                .collect();
            if !heavens.is_empty() {
                let here = context.and_then(|index| chart.heaven_of(index));
                let top = inset.top() + 62.0;
                let bottom = (inset.bottom() - 60.0).max(top + 40.0);
                let x = inset.left() + 6.0;
                painter.line_segment(
                    [egui::pos2(x, top - 14.0), egui::pos2(x, bottom + 8.0)],
                    Stroke::new(1.0, ink.mid.gamma_multiply(0.5)),
                );
                glow(
                    &painter,
                    egui::pos2(x, top - 18.0),
                    9.0,
                    ink.ink.gamma_multiply(0.35),
                );
                painter.circle_filled(egui::pos2(x, top - 18.0), 2.6, ink.ink);
                let gap = ((bottom - top) / heavens.len().max(1) as f32).min(34.0);
                let mut go = None;
                for (n, &heaven) in heavens.iter().enumerate() {
                    let y = top + gap * (n as f32 + 0.5);
                    let chosen = here == Some(heaven);
                    let body = &chart.bodies[heaven];
                    let tick = Rect::from_center_size(egui::pos2(x, y), egui::vec2(12.0, 3.0));
                    painter.rect_filled(
                        tick,
                        1.0,
                        if chosen {
                            ink.accent
                        } else if body.busy {
                            ink.accent.gamma_multiply(0.55)
                        } else {
                            ink.mid
                        },
                    );
                    let name =
                        Rect::from_min_size(egui::pos2(x + 10.0, y - 8.0), egui::vec2(140.0, 16.0));
                    let hand = ui.interact(
                        name.union(tick.expand(4.0)),
                        ui.id().with(("altimeter", heaven)),
                        egui::Sense::click(),
                    );
                    if chosen || hand.hovered() || gap >= 16.0 {
                        painter.text(
                            egui::pos2(x + 12.0, y),
                            egui::Align2::LEFT_CENTER,
                            &body.label,
                            egui::FontId::proportional(if chosen { 11.5 } else { 10.5 }),
                            if chosen || hand.hovered() {
                                ink.ink
                            } else {
                                ink.faint
                            },
                        );
                    }
                    if hand.clicked() {
                        go = Some(heaven);
                    }
                }
                if let Some(heaven) = go {
                    self.take_hold();
                    self.card = Some(chart.bodies[heaven].spot.clone());
                    self.fly_to(chart, heaven, rect);
                }
            }
        }

        self.dial(ui, ink, inset);

        // Buttons.
        let buttons = Rect::from_min_size(
            egui::pos2(inset.right() - 380.0, inset.bottom() - 24.0),
            egui::vec2(380.0, 24.0),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(buttons), |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button(if self.full {
                        "Exit full screen"
                    } else {
                        "Full screen"
                    })
                    .on_hover_text("The whole window for the heavens · Esc returns")
                    .clicked()
                {
                    self.full = !self.full;
                    self.engaged = true;
                }
                let touring = self.tour.is_some();
                if ui
                    .selectable_label(touring, "Tour")
                    .on_hover_text("Descend through every heaven and climb every ladder")
                    .clicked()
                {
                    self.tour = if touring { None } else { Some((0, 0.0)) };
                    self.card = None;
                }
                if ui
                    .small_button("Fit")
                    .on_hover_text("Everything · F")
                    .clicked()
                {
                    self.card = None;
                    self.tour = None;
                    self.fly_home(chart, rect);
                }
                if ui
                    .small_button("Above")
                    .on_hover_text("Look down the column")
                    .clicked()
                {
                    self.take_hold();
                    let mut eye = self.eye;
                    eye.pitch = 1.38;
                    self.flight = Some(Flight { eye, follow: None });
                }
                if ui
                    .small_button("Level")
                    .on_hover_text("Look across the heavens")
                    .clicked()
                {
                    self.take_hold();
                    let mut eye = self.eye;
                    eye.pitch = 0.08;
                    self.flight = Some(Flight { eye, follow: None });
                }
                if ui.selectable_label(self.legend, "Legend").clicked() {
                    self.legend = !self.legend;
                }
                if self.editable
                    && ui
                        .selectable_label(self.edit_on, "Edit")
                        .on_hover_text(
                            "Change the Pleroma from here: cards gain their forms, and a drag from \
                             a body moves, links or joins it",
                        )
                        .clicked()
                {
                    self.edit_on = !self.edit_on;
                    self.wire = None;
                }
                if self.edit_on && self.editable {
                    if let Some(&root) = chart.roots.first() {
                        if ui
                            .small_button("+ Aeon")
                            .on_hover_text("A new heaven in this Pleroma")
                            .clicked()
                        {
                            self.card = Some(chart.bodies[root].spot.clone());
                        }
                    }
                }
                if ui
                    .selectable_label(self.web_on, "Web")
                    .on_hover_text(
                        "Every relationship as a thread: who answers to whom, syzygies, links, \
                         what is in flight, and Fates two heavens share. Off, only what the \
                         hand is on shows its web.",
                    )
                    .clicked()
                {
                    self.web_on = !self.web_on;
                }
                let now = self.now.unwrap_or(rect.width() >= 880.0);
                if ui
                    .selectable_label(now, "Now")
                    .on_hover_text("What is working and what is in flight, right now")
                    .clicked()
                {
                    self.now = Some(!now);
                }
            });
        });

        if self.edit_on && self.editable {
            let line = "Editing · open a card to create or change · drag an Archon onto a heaven to \
                        move it · drag between beings to link them · drag between heavens for a syzygy";
            let galley = painter.layout(
                line.to_string(),
                egui::FontId::proportional(11.5),
                ink.ink,
                (rect.width() - 520.0).max(240.0),
            );
            let place = Rect::from_min_size(
                egui::pos2(rect.center().x - galley.size().x * 0.5, inset.top() + 30.0),
                galley.size(),
            )
            .expand2(egui::vec2(10.0, 5.0));
            painter.rect_filled(place, 6.0, ink.wash(crate::theme::State::Accent));
            painter.galley(place.min + egui::vec2(10.0, 5.0), galley, ink.ink);
        }

        // The census, and how to move.
        let ties = grove.bonds.len() + grove.links.len() + grove.talk.len();
        let c = chart.census;
        let mut census = vec![
            plural(c[Kind::Pleroma as usize], "Pleroma", "Pleromas"),
            plural(c[Kind::Aeon as usize], "heaven", "heavens"),
            plural(c[Kind::Archon as usize], "Archon", "Archons"),
            plural(c[Kind::Power as usize], "Power", "Powers"),
            plural(c[Kind::Angel as usize], "Angel", "Angels"),
            plural(chart.fates, "Fate", "Fates"),
            plural(grove.bonds.len(), "syzygy", "syzygies"),
        ];
        let animated = chart.bodies.iter().filter(|b| b.program.is_some()).count();
        if animated > 0 {
            census.push(plural(animated, "program Angel", "program Angels"));
        }
        if !grove.talk.is_empty() {
            census.push(format!("{} in flight", grove.talk.len()));
        }
        let line = painter.layout_no_wrap(
            census.join("  ·  "),
            egui::FontId::proportional(11.5),
            ink.mid,
        );
        let width = line.size().x;
        // On a narrow chart the buttons need the bottom row to themselves.
        let lift = if rect.width() < 1040.0 { 28.0 } else { 0.0 };
        painter.galley(
            egui::pos2(inset.left() + 22.0, inset.bottom() - 30.0 - lift),
            line,
            ink.mid,
        );
        if chart.working > 0 {
            painter.text(
                egui::pos2(inset.left() + 22.0 + width, inset.bottom() - 30.0 - lift),
                egui::Align2::LEFT_TOP,
                format!("  ·  ● {} working", chart.working),
                egui::FontId::proportional(11.5),
                ink.accent,
            );
        }
        painter.text(
            egui::pos2(inset.left() + 22.0, inset.bottom() - lift),
            egui::Align2::LEFT_BOTTOM,
            format!(
                "{} bodies · {ties} ties · click, then WASD · E/Q up·down · drag to look · right-drag to turn",
                chart.bodies.len(),
            ),
            egui::FontId::proportional(10.0),
            ink.faint,
        );
        if !self.legend && self.now.unwrap_or(rect.width() >= 880.0) {
            self.now_ui(ui, ink, chart, rect, grove);
        }

        if self.legend {
            legend(ui, ink, inset);
        }

        if let Some((at, _)) = self.tour {
            let stops = tour_stops(chart);
            if let Some(&stop) = stops.get(at) {
                let (title, line) = if stop == usize::MAX {
                    (
                        "The Pleroma".to_string(),
                        format!(
                            "{} heavens, {} bodies",
                            chart.bodies.iter().filter(|b| b.kind == Kind::Aeon).count(),
                            chart.bodies.len()
                        ),
                    )
                } else {
                    let body = &chart.bodies[stop];
                    (
                        format!("{} · {}", body.kind.name(), body.label),
                        if body.note.is_empty() {
                            body.kind.gloss().to_string()
                        } else {
                            body.note.clone()
                        },
                    )
                };
                let base = egui::pos2(rect.center().x, inset.bottom() - 36.0);
                painter.text(
                    base,
                    egui::Align2::CENTER_BOTTOM,
                    title,
                    egui::FontId::proportional(19.0),
                    ink.ink,
                );
                painter.text(
                    base + egui::vec2(0.0, 4.0),
                    egui::Align2::CENTER_TOP,
                    line,
                    egui::FontId::proportional(12.0),
                    ink.mid,
                );
            }
        }
    }

    /// The turn dial: a compass of the bearing with the tilt across it. Drag
    /// it to turn the heavens; double-click it to stand where you started.
    fn dial(&mut self, ui: &mut egui::Ui, ink: Ink, inset: Rect) {
        let centre = egui::pos2(inset.right() - 26.0, inset.bottom() - 58.0);
        let radius = 20.0;
        let area = Rect::from_center_size(centre, Vec2::splat(radius * 2.0 + 6.0));
        let hand = ui
            .interact(
                area,
                ui.id().with("heavens-dial"),
                egui::Sense::click_and_drag(),
            )
            .on_hover_text("Drag to turn the heavens · double-click to reset");
        if hand.dragged() {
            self.take_hold();
            self.grasp = None;
            self.turn_by(inset, hand.drag_delta() * 1.6);
            self.spin = Vec2::ZERO;
            self.glide = Vec2::ZERO;
        }
        if hand.double_clicked() {
            let eye = Eye {
                target: self.eye.target,
                distance: self.eye.distance,
                ..Eye::default()
            };
            self.flight = Some(Flight { eye, follow: None });
        }
        if hand.hovered() || hand.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::AllScroll);
        }
        let painter = ui.painter_at(area.expand(2.0));
        let lit = hand.hovered() || hand.dragged();
        painter.circle_filled(centre, radius, ink.ground.gamma_multiply(0.9));
        painter.circle_stroke(
            centre,
            radius,
            Stroke::new(1.0, if lit { ink.ink } else { ink.mid }),
        );
        for k in 0..12 {
            let a = k as f32 / 12.0 * TAU - self.eye.yaw;
            let dir = egui::vec2(a.sin(), -a.cos());
            let long = k % 3 == 0;
            painter.line_segment(
                [
                    centre + dir * radius,
                    centre + dir * (radius - if long { 5.0 } else { 2.5 }),
                ],
                Stroke::new(0.8, ink.mid),
            );
        }
        // Where the column's first bearing points now.
        let north = egui::vec2((-self.eye.yaw).sin(), -(-self.eye.yaw).cos());
        painter.add(egui::Shape::convex_polygon(
            vec![
                centre + north * (radius - 1.0),
                centre + north * (radius - 8.0) + egui::vec2(-north.y, north.x) * 3.0,
                centre + north * (radius - 8.0) - egui::vec2(-north.y, north.x) * 3.0,
            ],
            ink.accent,
            Stroke::NONE,
        ));
        // The tilt: a horizon that sinks as you rise above the heavens.
        let tilt = ((self.eye.pitch + 1.45) / 2.9).clamp(0.0, 1.0);
        let y = centre.y - radius * 0.55 + tilt * radius * 1.1;
        let half = (radius * radius - (y - centre.y).powi(2)).max(0.0).sqrt() * 0.8;
        painter.line_segment(
            [
                egui::pos2(centre.x - half, y),
                egui::pos2(centre.x + half, y),
            ],
            Stroke::new(1.2, ink.ink.gamma_multiply(0.8)),
        );
        painter.circle_filled(centre, 1.8, ink.ink);
    }

    /// The Now panel: everything working and everything in flight, each a
    /// way to fly there.
    fn now_ui(&mut self, ui: &mut egui::Ui, ink: Ink, chart: &Chart, rect: Rect, grove: &Grove) {
        let working: Vec<usize> = chart
            .bodies
            .iter()
            .enumerate()
            .filter(|(_, b)| b.hot)
            .map(|(n, _)| n)
            .collect();
        let area = Rect::from_min_size(
            egui::pos2(rect.right() - 10.0 - 236.0, rect.top() + 44.0),
            egui::vec2(236.0, (rect.height() - 160.0).clamp(80.0, 420.0)),
        );
        let mut go = None;
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(area), |ui| {
            egui::Frame::none()
                .fill(ink.ground.gamma_multiply(0.86))
                .stroke(Stroke::new(1.0, ink.rule))
                .rounding(8.0)
                .inner_margin(egui::Margin::same(8.0))
                .show(ui, |ui| {
                    ui.set_width(area.width() - 16.0);
                    egui::ScrollArea::vertical()
                        .id_salt("heavens-now")
                        .max_height(area.height() - 16.0)
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new("NOW").size(10.0).color(ink.faint));
                            if working.is_empty() && grove.talk.is_empty() {
                                ui.colored_label(ink.faint, "Everything is at rest.");
                            }
                            if !working.is_empty() {
                                ui.colored_label(
                                    ink.accent,
                                    format!("● {} working", working.len()),
                                );
                                for &n in working.iter().take(24) {
                                    let body = &chart.bodies[n];
                                    let heaven = chart
                                        .heaven_of(n)
                                        .map(|h| chart.bodies[h].label.as_str())
                                        .unwrap_or_default();
                                    let text = egui::RichText::new(format!(
                                        "{}  ·  {} in {heaven}",
                                        body.label,
                                        body.kind.name()
                                    ))
                                    .size(11.0)
                                    .color(ink.ink);
                                    if ui
                                        .add(egui::Button::new(text).frame(false))
                                        .on_hover_text(&body.note)
                                        .clicked()
                                    {
                                        go = Some(n);
                                    }
                                }
                            }
                            if !grove.talk.is_empty() {
                                ui.add_space(4.0);
                                ui.colored_label(
                                    ink.mid,
                                    format!("{} in flight", grove.talk.len()),
                                );
                                for (from, to, verb) in grove.talk.iter().take(24) {
                                    let name = |spot: &Spot| {
                                        chart
                                            .find(spot)
                                            .map_or("elsewhere", |n| chart.bodies[n].label.as_str())
                                    };
                                    let text = egui::RichText::new(format!(
                                        "{} {verb} {}",
                                        name(from),
                                        name(to)
                                    ))
                                    .size(11.0)
                                    .color(ink.mid);
                                    if ui.add(egui::Button::new(text).frame(false)).clicked() {
                                        go = chart.find(from);
                                    }
                                }
                            }
                            if !grove.bonds.is_empty() {
                                ui.add_space(4.0);
                                ui.colored_label(
                                    ink.mid,
                                    plural(grove.bonds.len(), "syzygy", "syzygies"),
                                );
                                for (from, to, flows) in grove.bonds.iter().take(16) {
                                    let name = |spot: &Spot| {
                                        chart
                                            .find(spot)
                                            .map_or("elsewhere", |n| chart.bodies[n].label.as_str())
                                    };
                                    let text = egui::RichText::new(format!(
                                        "{} → {}  ·  {flows}",
                                        name(from),
                                        name(to)
                                    ))
                                    .size(11.0)
                                    .color(ink.faint);
                                    if ui.add(egui::Button::new(text).frame(false)).clicked() {
                                        go = chart.find(to);
                                    }
                                }
                            }
                        });
                });
        });
        if let Some(n) = go {
            self.take_hold();
            self.card = Some(chart.bodies[n].spot.clone());
            self.fly_to(chart, n, rect);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn card_ui(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        chart: &Chart,
        index: usize,
        view: View,
        rect: Rect,
        grove: &Grove,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        let body = &chart.bodies[index];
        let at = view.see(body.at).map_or(rect.center(), |seen| seen.at);
        let place = egui::pos2(
            (at.x + 22.0)
                .min(rect.right() - 290.0)
                .max(rect.left() + 8.0),
            (at.y - 40.0).clamp(
                rect.top() + 36.0,
                (rect.bottom() - 230.0).max(rect.top() + 36.0),
            ),
        );
        let mut close = false;
        let mut go = None;
        egui::Area::new(ui.id().with(("heavens-card", &body.spot)))
            .order(egui::Order::Foreground)
            .fixed_pos(place)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(320.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(body.kind.name().to_uppercase())
                                .size(10.0)
                                .color(if body.busy { ink.accent } else { ink.faint }),
                        );
                        if body.hot {
                            ui.label(egui::RichText::new("working").size(10.0).color(ink.accent));
                        }
                        if body.crowned {
                            ui.label(egui::RichText::new("on watch").size(10.0).color(ink.mid));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("✕").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.label(crate::theme::title(&body.label, ink));
                    let line = chart.lineage(index);
                    if line.len() > 1 {
                        ui.colored_label(
                            ink.faint,
                            format!(
                                "in {}",
                                line[..line.len() - 1]
                                    .iter()
                                    .map(|&n| chart.bodies[n].label.as_str())
                                    .collect::<Vec<_>>()
                                    .join(" › ")
                            ),
                        );
                    }
                    // Editing, the card is for the forms: what the body is, in
                    // a sentence, and the rest of its account on hover.
                    let said = account(chart, grove, index);
                    let editing = self.edit_on && self.editable;
                    for sentence in said.iter().take(if editing { 1 } else { usize::MAX }) {
                        ui.label(egui::RichText::new(sentence).size(12.0).color(ink.ink))
                            .on_hover_text(said.join(" "));
                    }
                    // An Aeon's note is its census, which the sentences say.
                    if !body.note.is_empty() && body.kind != Kind::Aeon {
                        ui.colored_label(ink.mid, &body.note);
                    }
                    // An animated Angel's program, drawn as what it does.
                    if let Some(program) = &body.program {
                        let (calls, gates, rites) = super::program_view::census(program);
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "PROGRAM · {calls} model call{} · {gates} gate{} · {rites} rite{}",
                                if calls == 1 { "" } else { "s" },
                                if gates == 1 { "" } else { "s" },
                                if rites == 1 { "" } else { "s" },
                            ))
                            .monospace()
                            .size(10.0)
                            .color(ink.focus()),
                        )
                        .on_hover_text(program.as_str());
                        // Its last performance over it: the path it took, and a
                        // replay that walks that path one question at a time.
                        match &body.performed {
                            Some(performed) => {
                                let now = ui.input(|i| i.time);
                                let began = match self.replay {
                                    Some((at, began)) if at == index => began,
                                    _ => {
                                        self.replay = Some((index, now));
                                        now
                                    }
                                };
                                let reveal = ((now - began) / 0.9) as usize;
                                if reveal <= performed.asked.len() {
                                    ui.ctx().request_repaint_after(
                                        std::time::Duration::from_millis(100),
                                    );
                                }
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "LAST PERFORMANCE · {} · charged “{}”",
                                            crate::home::ago(performed.at / 1000),
                                            performed.charge.chars().take(60).collect::<String>()
                                        ))
                                        .size(10.5)
                                        .color(ink.mid),
                                    );
                                    if ui.small_button("Replay").clicked() {
                                        self.replay = Some((index, now));
                                    }
                                });
                                super::program_view::show(
                                    ui,
                                    ink,
                                    program,
                                    14,
                                    Some(&super::program_view::Trace {
                                        asked: &performed.asked,
                                        reveal,
                                    }),
                                );
                                if !performed.said.is_empty() {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "said: {}",
                                            performed.said.lines().next().unwrap_or_default()
                                        ))
                                        .size(11.0)
                                        .color(ink.ink),
                                    );
                                }
                                for rite in performed.rites.iter().take(4) {
                                    ui.colored_label(ink.faint, format!("▣ {rite}"));
                                }
                            }
                            None => {
                                self.replay = None;
                                super::program_view::show(ui, ink, program, 14, None);
                            }
                        }
                    }
                    if body.working > 0 && body.total > 1 {
                        ui.colored_label(ink.accent, format!("● {} working in it", body.working));
                    }
                    if !body.fates.is_empty() {
                        ui.add_space(2.0);
                        for (name, text) in body.fates.iter().take(4) {
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(ink.accent, "◆");
                                ui.label(egui::RichText::new(name).strong());
                                ui.colored_label(ink.faint, text);
                            });
                        }
                    }
                    // Its ties: what it is joined to, and what is moving.
                    let name = |spot: &Spot| {
                        chart.find(spot).map_or_else(
                            || "elsewhere".to_string(),
                            |n| chart.bodies[n].label.clone(),
                        )
                    };
                    let mut ties: Vec<(String, Option<usize>, bool)> = Vec::new();
                    for (from, to, flows) in &grove.bonds {
                        if *from == body.spot {
                            ties.push((
                                format!("syzygy → {} · {flows}", name(to)),
                                chart.find(to),
                                false,
                            ));
                        } else if *to == body.spot {
                            ties.push((
                                format!("syzygy ← {} · {flows}", name(from)),
                                chart.find(from),
                                false,
                            ));
                        }
                    }
                    for (a, b) in &grove.links {
                        if *a == body.spot || *b == body.spot {
                            let other = if *a == body.spot { b } else { a };
                            ties.push((
                                format!("talks with {}", name(other)),
                                chart.find(other),
                                false,
                            ));
                        }
                    }
                    for (from, to, verb) in &grove.talk {
                        if *from == body.spot {
                            ties.push((format!("{verb} → {}", name(to)), chart.find(to), true));
                        } else if *to == body.spot {
                            ties.push((
                                format!("{} {verb} it", name(from)),
                                chart.find(from),
                                true,
                            ));
                        }
                    }
                    if !ties.is_empty() {
                        ui.add_space(2.0);
                        for (text, target, live) in ties.into_iter().take(6) {
                            let label = egui::RichText::new(text).size(11.0).color(if live {
                                ink.accent
                            } else {
                                ink.mid
                            });
                            if ui.add(egui::Button::new(label).frame(false)).clicked() {
                                go = target;
                            }
                        }
                    }
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if body.spot.key.is_some()
                            && ui
                                .button("Open")
                                .on_hover_text("Inspect it in the workspace · Enter")
                                .clicked()
                        {
                            actions.push(Action::Open(body.spot.clone()));
                            close = true;
                        }
                        if ui.button("Fly to").on_hover_text("Double-click").clicked() {
                            go = Some(index);
                        }
                        if let Some(parent) = body.parent {
                            if ui
                                .button("Rise")
                                .on_hover_text("To what it serves · Esc")
                                .clicked()
                            {
                                go = Some(parent);
                            }
                        }
                        if body.kind == Kind::Pleroma
                            && ui
                                .button("Enter")
                                .on_hover_text("Make it the open Pleroma")
                                .clicked()
                        {
                            actions.push(Action::Enter(body.spot.multiverse.clone()));
                            close = true;
                        }
                    });
                    if self.edit_on && self.editable {
                        for edit in editor(ui, ink, chart, grove, index, &mut self.form) {
                            actions.push(Action::Edit(edit));
                        }
                    }
                    ui.colored_label(
                        ink.faint,
                        "← → siblings · ↓ into · ↑ out · PgUp/PgDn heavens",
                    );
                });
            });
        if let Some(next) = go {
            self.take_hold();
            self.card = Some(chart.bodies[next].spot.clone());
            self.fly_to(chart, next, rect);
        }
        if close {
            self.card = None;
        }
        actions
    }
}

/// What a drag from one body to another means in edit mode, and how to say
/// it before the hand lets go: an Archon dropped on another heaven moves
/// there; a being dropped on another of the same Archon is linked to it; a
/// heaven dropped on another is joined to it by a syzygy.
fn gesture(chart: &Chart, from: usize, to: usize) -> Option<(Edit, String)> {
    if from == to {
        return None;
    }
    let (a, b) = (&chart.bodies[from], &chart.bodies[to]);
    let archon_of = |n: usize| {
        chart
            .lineage(n)
            .into_iter()
            .find(|&x| chart.bodies[x].kind == Kind::Archon)
    };
    match (a.kind, b.kind) {
        (Kind::Archon, Kind::Aeon) if a.parent != Some(to) => Some((
            Edit::Place {
                archon: a.spot.clone(),
                aeon: b.spot.clone(),
            },
            format!("Move {} to {}", a.label, b.label),
        )),
        (Kind::Archon, _) => {
            let heaven = chart.heaven_of(to)?;
            (a.parent != Some(heaven)).then(|| {
                (
                    Edit::Place {
                        archon: a.spot.clone(),
                        aeon: chart.bodies[heaven].spot.clone(),
                    },
                    format!("Move {} to {}", a.label, chart.bodies[heaven].label),
                )
            })
        }
        (Kind::Power | Kind::Angel, Kind::Power | Kind::Angel)
            if archon_of(from) == archon_of(to) =>
        {
            Some((
                Edit::Link {
                    a: a.spot.clone(),
                    b: b.spot.clone(),
                },
                format!("Let {} and {} talk directly", a.label, b.label),
            ))
        }
        (Kind::Aeon, Kind::Aeon) => Some((
            Edit::Bond {
                from: a.spot.clone(),
                to: b.spot.clone(),
                flows: vec!["law".into(), "memory".into()],
            },
            format!(
                "Syzygy: {} gives its Fate and gnosis to {}",
                a.label, b.label
            ),
        )),
        _ => None,
    }
}

/// The editor inside a card: every change that can be made to this body, in
/// forms. Each returns an edit for the place to stage; nothing here changes
/// anything by itself.
#[allow(clippy::too_many_lines)]
fn editor(
    ui: &mut egui::Ui,
    ink: Ink,
    chart: &Chart,
    grove: &Grove,
    index: usize,
    form: &mut EditForm,
) -> Vec<Edit> {
    let mut edits = Vec::new();
    let body = &chart.bodies[index];
    if form.for_spot.as_ref() != Some(&body.spot) {
        *form = EditForm {
            for_spot: Some(body.spot.clone()),
            every: "600".into(),
            shots: "3".into(),
            steps: "6".into(),
            ..EditForm::default()
        };
    }
    let spot = body.spot.clone();
    let field = |ui: &mut egui::Ui, value: &mut String, hint: &str| {
        ui.add(
            egui::TextEdit::singleline(value)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
        );
    };
    let heading = |ui: &mut egui::Ui, text: &str| {
        ui.add_space(6.0);
        ui.label(crate::kit::signpost(text, ink));
    };
    let written = |text: &str| !text.trim().is_empty();
    ui.add_space(4.0);
    crate::kit::rule(ui, ink);
    egui::ScrollArea::vertical()
        .id_salt(("heavens-editor", &spot))
        .max_height(340.0)
        .show(ui, |ui| match body.kind {
            Kind::Pleroma => {
                heading(ui, "New Aeon");
                field(ui, &mut form.name, "its name");
                if ui
                    .add_enabled(written(&form.name), egui::Button::new("Create Aeon"))
                    .clicked()
                {
                    edits.push(Edit::CreateAeon {
                        name: std::mem::take(&mut form.name),
                    });
                }
            }
            Kind::Aeon => {
                heading(ui, "New Archon");
                field(ui, &mut form.name, "its name");
                field(ui, &mut form.text, "the objective it rules for");
                if ui
                    .add_enabled(
                        written(&form.name) && written(&form.text),
                        egui::Button::new("Enthrone Archon"),
                    )
                    .clicked()
                {
                    edits.push(Edit::FoundArchon {
                        aeon: spot.clone(),
                        name: std::mem::take(&mut form.name),
                        objective: std::mem::take(&mut form.text),
                    });
                }
                heading(ui, "Fates");
                for (name, text) in &body.fates {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(name).strong());
                        ui.colored_label(ink.faint, text);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Repeal").clicked() {
                                edits.push(Edit::Repeal {
                                    aeon: spot.clone(),
                                    name: name.clone(),
                                });
                            }
                        });
                    });
                }
                field(ui, &mut form.model, "a new Fate's name");
                field(ui, &mut form.message, "what every being here must do");
                if ui
                    .add_enabled(
                        written(&form.model) && written(&form.message),
                        egui::Button::new("Decree Fate"),
                    )
                    .clicked()
                {
                    edits.push(Edit::Decree {
                        aeon: spot.clone(),
                        name: std::mem::take(&mut form.model),
                        text: std::mem::take(&mut form.message),
                    });
                }
                heading(ui, "Syzygies");
                for (from, to, flows) in &grove.bonds {
                    let other = if *from == spot {
                        Some((to, "gives to"))
                    } else if *to == spot {
                        Some((from, "receives from"))
                    } else {
                        None
                    };
                    if let Some((other, how)) = other {
                        let name = chart
                            .find(other)
                            .map_or("a heaven elsewhere", |n| chart.bodies[n].label.as_str());
                        ui.horizontal(|ui| {
                            ui.label(format!("{how} {name} · {flows}"));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("Sever").clicked() {
                                        edits.push(Edit::Unbond {
                                            from: from.clone(),
                                            to: to.clone(),
                                        });
                                    }
                                },
                            );
                        });
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ink.faint, "Give its Fate and gnosis to");
                    for other in chart.bodies.iter().filter(|b| {
                        b.kind == Kind::Aeon
                            && b.spot != spot
                            && b.spot.multiverse == spot.multiverse
                    }) {
                        if ui.small_button(&other.label).clicked() {
                            edits.push(Edit::Bond {
                                from: spot.clone(),
                                to: other.spot.clone(),
                                flows: vec!["law".into(), "memory".into()],
                            });
                        }
                    }
                });
                heading(ui, "Say and remember");
                field(
                    ui,
                    &mut form.vigil,
                    "a word to every Archon here, or a fact to keep",
                );
                ui.horizontal(|ui| {
                    let ready = written(&form.vigil);
                    if ui
                        .add_enabled(ready, egui::Button::new("Proclaim"))
                        .clicked()
                    {
                        edits.push(Edit::Proclaim {
                            aeon: spot.clone(),
                            text: std::mem::take(&mut form.vigil),
                        });
                    } else if ui
                        .add_enabled(ready, egui::Button::new("Remember"))
                        .clicked()
                    {
                        edits.push(Edit::Remember {
                            aeon: spot.clone(),
                            text: std::mem::take(&mut form.vigil),
                        });
                    }
                });
                heading(ui, "Hint shots");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut form.shots).desired_width(36.0));
                    ui.colored_label(ink.faint, "shots, one back every");
                    ui.add(egui::TextEdit::singleline(&mut form.steps).desired_width(36.0));
                    ui.colored_label(ink.faint, "steps");
                });
                ui.horizontal(|ui| {
                    let parsed = form
                        .shots
                        .trim()
                        .parse::<usize>()
                        .ok()
                        .zip(form.steps.trim().parse::<usize>().ok());
                    if ui
                        .add_enabled(parsed.is_some(), egui::Button::new("Grant"))
                        .clicked()
                    {
                        if let Some((shots, every)) = parsed {
                            edits.push(Edit::Grant {
                                aeon: spot.clone(),
                                shots,
                                every,
                            });
                        }
                    }
                    if ui.button("Withhold").clicked() {
                        edits.push(Edit::Withhold { aeon: spot.clone() });
                    }
                });
                ui.add_space(6.0);
                if ui
                    .button(egui::RichText::new("Dissolve this Aeon…").color(ink.danger))
                    .clicked()
                {
                    edits.push(Edit::Dissolve { aeon: spot.clone() });
                }
            }
            Kind::Archon | Kind::Power | Kind::Angel => {
                let archon = body.kind == Kind::Archon;
                heading(
                    ui,
                    if archon {
                        "New being on its ladder"
                    } else {
                        "New Angel under it"
                    },
                );
                field(ui, &mut form.name, "its name");
                field(ui, &mut form.text, "the work it is for");
                if archon {
                    ui.checkbox(
                        &mut form.manager,
                        "a Power (a manager) rather than an Angel",
                    );
                }
                if ui
                    .add_enabled(
                        written(&form.name) && written(&form.text),
                        egui::Button::new(if form.manager && archon {
                            "Invest Power"
                        } else {
                            "Emanate Angel"
                        }),
                    )
                    .clicked()
                {
                    edits.push(Edit::Invoke {
                        parent: spot.clone(),
                        name: std::mem::take(&mut form.name),
                        task: std::mem::take(&mut form.text),
                        manager: form.manager && archon,
                    });
                }
                heading(ui, "Model");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut form.model)
                            .hint_text("e.g. openrouter:z-ai/glm-5.3-flash")
                            .desired_width(200.0),
                    );
                    if ui
                        .add_enabled(written(&form.model), egui::Button::new("Attune"))
                        .clicked()
                    {
                        edits.push(Edit::Attune {
                            being: spot.clone(),
                            model: std::mem::take(&mut form.model),
                        });
                    }
                });
                heading(ui, "Message");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut form.message)
                            .hint_text("what to do next")
                            .desired_width(200.0),
                    );
                    if ui
                        .add_enabled(written(&form.message), egui::Button::new("Command"))
                        .clicked()
                    {
                        edits.push(Edit::Charge {
                            being: spot.clone(),
                            message: std::mem::take(&mut form.message),
                        });
                    }
                });
                if !archon {
                    heading(ui, "Watch");
                    if body.crowned {
                        if ui.button("Release its watch").clicked() {
                            edits.push(Edit::Release {
                                being: spot.clone(),
                            });
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.colored_label(ink.faint, "every");
                            ui.add(egui::TextEdit::singleline(&mut form.every).desired_width(48.0));
                            ui.colored_label(ink.faint, "seconds");
                        });
                        field(ui, &mut form.vigil, "what it checks each time");
                        let every = form.every.trim().parse::<u64>().ok();
                        if ui
                            .add_enabled(
                                every.is_some() && written(&form.vigil),
                                egui::Button::new("Set to watch"),
                            )
                            .clicked()
                        {
                            if let Some(every) = every {
                                edits.push(Edit::Watch {
                                    being: spot.clone(),
                                    every,
                                    vigil: std::mem::take(&mut form.vigil),
                                });
                            }
                        }
                    }
                    heading(ui, "Talk directly with");
                    ui.horizontal_wrapped(|ui| {
                        let ladder = chart
                            .lineage(index)
                            .into_iter()
                            .find(|&n| chart.bodies[n].kind == Kind::Archon);
                        if let Some(ladder) = ladder {
                            let host = ladder + 1..ladder + chart.bodies[ladder].total;
                            for other in host.filter(|&n| n != index) {
                                if ui.small_button(&chart.bodies[other].label).clicked() {
                                    edits.push(Edit::Link {
                                        a: spot.clone(),
                                        b: chart.bodies[other].spot.clone(),
                                    });
                                }
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui
                            .button("Stop")
                            .on_hover_text("Stop it and its branch")
                            .clicked()
                        {
                            edits.push(Edit::Stop {
                                being: spot.clone(),
                            });
                        }
                        if ui
                            .button("Resume")
                            .on_hover_text("Run its last assignment again")
                            .clicked()
                        {
                            edits.push(Edit::Resume {
                                being: spot.clone(),
                            });
                        }
                        if ui
                            .button(egui::RichText::new("Erase…").color(ink.danger))
                            .clicked()
                        {
                            edits.push(Edit::Erase {
                                being: spot.clone(),
                                label: body.label.clone(),
                            });
                        }
                    });
                } else {
                    heading(ui, "Move to");
                    ui.horizontal_wrapped(|ui| {
                        for other in chart.bodies.iter().filter(|b| {
                            b.kind == Kind::Aeon
                                && Some(chart.find(&b.spot).unwrap_or(usize::MAX)) != body.parent
                                && b.spot.multiverse == spot.multiverse
                        }) {
                            if ui.small_button(&other.label).clicked() {
                                edits.push(Edit::Place {
                                    archon: spot.clone(),
                                    aeon: other.spot.clone(),
                                });
                            }
                        }
                    });
                    ui.add_space(6.0);
                    if ui
                        .button(egui::RichText::new("Unmake this Archon…").color(ink.danger))
                        .clicked()
                    {
                        edits.push(Edit::Unmake {
                            archon: spot.clone(),
                            label: body.label.clone(),
                        });
                    }
                }
            }
        });
    edits
}

/// What is under the hand, before it is clicked.
fn hover_tip(
    ui: &egui::Ui,
    response: &egui::Response,
    ink: Ink,
    chart: &Chart,
    grove: &Grove,
    index: usize,
) {
    let body = &chart.bodies[index];
    // Drawn in a layer that takes no input and kept off the pointer, so the
    // tip can never be what a press lands on: the hand stays the chart's.
    let Some(pointer) = response.hover_pos() else {
        return;
    };
    if ui.input(|i| i.pointer.any_down()) {
        return;
    }
    let screen = ui.ctx().screen_rect();
    let width = 316.0;
    let at = egui::pos2(
        if pointer.x + 22.0 + width > screen.right() {
            pointer.x - 22.0 - width
        } else {
            pointer.x + 22.0
        },
        (pointer.y + 18.0)
            .min(screen.bottom() - 180.0)
            .max(screen.top()),
    );
    egui::Area::new(response.id.with("heavens-tip"))
        .order(egui::Order::Tooltip)
        .interactable(false)
        .fixed_pos(at)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(300.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(body.kind.name().to_uppercase())
                            .size(9.5)
                            .color(if body.busy { ink.accent } else { ink.faint }),
                    );
                    ui.label(egui::RichText::new(&body.label).strong());
                });
                for sentence in account(chart, grove, index) {
                    ui.label(egui::RichText::new(sentence).size(11.5).color(ink.ink));
                }
                if !body.note.is_empty() {
                    ui.label(egui::RichText::new(&body.note).size(10.5).color(ink.mid));
                }
                ui.colored_label(ink.faint, "click for its card · double-click to fly to it");
            });
        });
}

fn ordinal(n: usize) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// The Archon whose ladder a being stands on, and the rung (from one).
fn rung_of(chart: &Chart, being: usize) -> Option<(usize, usize, usize)> {
    let archon = chart
        .lineage(being)
        .into_iter()
        .find(|&n| chart.bodies[n].kind == Kind::Archon)?;
    let rungs = chart.bodies[archon].total - 1;
    Some((archon, being - archon, rungs))
}

/// A heaven's place in its column: which it is, of how many, and the
/// heavens above and below it.
fn heaven_place(chart: &Chart, heaven: usize) -> (usize, usize, Option<usize>, Option<usize>) {
    let column = chart.column_of(heaven);
    let heavens: Vec<usize> = chart.bodies[column]
        .children
        .iter()
        .copied()
        .filter(|&c| chart.bodies[c].kind == Kind::Aeon)
        .collect();
    let at = heavens.iter().position(|&h| h == heaven).unwrap_or(0);
    (
        at + 1,
        heavens.len(),
        at.checked_sub(1).map(|a| heavens[a]),
        heavens.get(at + 1).copied(),
    )
}

/// What flows into and out of a heaven along its syzygies: (from, what) in,
/// (to, what) out.
/// The other heaven along a syzygy, and what flows along it.
type Flow = (String, String);

fn syzygies_of(chart: &Chart, grove: &Grove, heaven: usize) -> (Vec<Flow>, Vec<Flow>) {
    let spot = &chart.bodies[heaven].spot;
    let name = |s: &Spot| {
        chart.find(s).map_or_else(
            || "a heaven elsewhere".to_string(),
            |n| chart.bodies[n].label.clone(),
        )
    };
    let (mut into, mut out) = (Vec::new(), Vec::new());
    for (from, to, flows) in &grove.bonds {
        if to == spot {
            into.push((name(from), flows.clone()));
        }
        if from == spot {
            out.push((name(to), flows.clone()));
        }
    }
    (into, out)
}

/// One short line under a body's name: how it relates to where it stands.
fn relation(chart: &Chart, grove: &Grove, n: usize) -> String {
    let body = &chart.bodies[n];
    let label = |i: usize| chart.bodies[i].label.as_str();
    match body.kind {
        Kind::Pleroma => {
            let heavens = body
                .children
                .iter()
                .filter(|&&c| chart.bodies[c].kind == Kind::Aeon)
                .count();
            format!(
                "a Pleroma · {} under its light",
                plural(heavens, "heaven", "heavens")
            )
        }
        Kind::Aeon => {
            let (at, of, _, _) = heaven_place(chart, n);
            let column = label(chart.column_of(n));
            let mut line = if of == 1 {
                format!("the only heaven in {column}")
            } else {
                format!("{} of {of} heavens in {column}", ordinal(at))
            };
            let (into, out) = syzygies_of(chart, grove, n);
            if let Some((from, _)) = into.first() {
                line.push_str(&format!(" · receives from {from}"));
            } else if let Some((to, _)) = out.first() {
                line.push_str(&format!(" · gives to {to}"));
            }
            line
        }
        Kind::Archon => {
            let heaven = chart.heaven_of(n).map_or("its heaven", label);
            let host = body.total - 1;
            if host == 0 {
                format!("rules on {heaven} · no host yet")
            } else {
                format!(
                    "rules on {heaven} · {} on its ladder",
                    plural(host, "being", "beings")
                )
            }
        }
        Kind::Power | Kind::Angel => {
            let Some((archon, rung, rungs)) = rung_of(chart, n) else {
                return body.kind.gloss().to_string();
            };
            let role = if body.kind == Kind::Power {
                "manager"
            } else if body.program.is_some() {
                "animated by a program"
            } else {
                "worker"
            };
            let above = match body.parent {
                Some(p) if p != archon => format!("answers to {}", label(p)),
                _ => format!("answers to {}", label(archon)),
            };
            let under = body.children.len();
            let mut line = format!("{role} · rung {rung} of {rungs} · {above}");
            if under > 0 {
                line.push_str(&format!(" · {} under it", under));
            }
            line
        }
    }
}

/// What a body is and where it stands, in sentences: for the hover tip and
/// the card.
fn account(chart: &Chart, grove: &Grove, n: usize) -> Vec<String> {
    let body = &chart.bodies[n];
    let label = |i: usize| chart.bodies[i].label.clone();
    let mut said = Vec::new();
    let beneath = |i: usize| {
        let b = &chart.bodies[i];
        let archons = chart.bodies.get(i + 1..i + b.total).map_or(0, |range| {
            range.iter().filter(|x| x.kind == Kind::Archon).count()
        });
        let beings = chart.bodies.get(i + 1..i + b.total).map_or(0, |range| {
            range
                .iter()
                .filter(|x| matches!(x.kind, Kind::Power | Kind::Angel))
                .count()
        });
        (archons, beings)
    };
    let working = |i: usize| {
        let w = chart.bodies[i].working;
        if w == 0 {
            String::new()
        } else {
            format!(", {w} of them working now")
        }
    };
    match body.kind {
        Kind::Pleroma => {
            let heavens = body
                .children
                .iter()
                .filter(|&&c| chart.bodies[c].kind == Kind::Aeon)
                .count();
            said.push(format!(
                "{} is a Pleroma: a fullness of its own, drawn as a column of {} hanging under one light.",
                body.label,
                plural(heavens, "heaven", "heavens")
            ));
            let (archons, beings) = beneath(n);
            said.push(format!(
                "It holds {} and {}{}.",
                plural(archons, "Archon", "Archons"),
                plural(beings, "being", "beings"),
                working(n)
            ));
            if chart.roots.len() > 1 {
                let at = chart.roots.iter().position(|&r| r == n).unwrap_or(0) + 1;
                said.push(format!(
                    "It is the {} of {} Pleromas in view; nothing passes between them but what is carried.",
                    ordinal(at),
                    chart.roots.len()
                ));
            }
        }
        Kind::Aeon => {
            let (at, of, above, below) = heaven_place(chart, n);
            let column = label(chart.column_of(n));
            said.push(format!(
                "{} is an Aeon, drawn as a heaven: a realm with its own Fate and its own gnosis.",
                body.label
            ));
            let mut place = format!(
                "It is the {} of {of} heavens under {column}'s light",
                ordinal(at)
            );
            match (above, below) {
                (Some(a), Some(b)) => {
                    place.push_str(&format!(", below {} and above {}", label(a), label(b)))
                }
                (Some(a), None) => place.push_str(&format!(", the lowest, below {}", label(a))),
                (None, Some(b)) => {
                    place.push_str(&format!(", the nearest the light, above {}", label(b)))
                }
                (None, None) => place.push_str(", and the only one"),
            }
            place.push('.');
            said.push(place);
            let (archons, beings) = beneath(n);
            said.push(if archons == 0 {
                "No Archon has set a seal on it yet.".to_string()
            } else {
                format!(
                    "{} set their seals on it, with {} on their ladders{}.",
                    plural(archons, "Archon has", "Archons have"),
                    plural(beings, "being", "beings"),
                    working(n)
                )
            });
            if !body.fates.is_empty() {
                let names: Vec<&str> = body.fates.iter().map(|(name, _)| name.as_str()).collect();
                said.push(format!(
                    "Every being on it lives under its Fate: {}.",
                    names.join(", ")
                ));
                for (name, _) in &body.fates {
                    let others: Vec<String> = chart
                        .bodies
                        .iter()
                        .enumerate()
                        .filter(|(i, b)| *i != n && b.fates.iter().any(|(f, _)| f == name))
                        .map(|(_, b)| b.label.clone())
                        .collect();
                    if !others.is_empty() {
                        said.push(format!(
                            "The same Fate, {name}, binds {} too: a dotted thread joins them.",
                            others.join(" and ")
                        ));
                    }
                }
            }
            let (into, out) = syzygies_of(chart, grove, n);
            for (from, flows) in into {
                said.push(format!("By a syzygy it receives {flows} from {from}."));
            }
            for (to, flows) in out {
                said.push(format!("By a syzygy it gives {flows} to {to}."));
            }
        }
        Kind::Archon => {
            let heaven = chart.heaven_of(n);
            let heaven_name = heaven.map_or_else(|| "its heaven".to_string(), label);
            let where_ = heaven.map_or(String::new(), |h| {
                let (at, _, _, _) = heaven_place(chart, h);
                format!(
                    ", the {} heaven of {}",
                    ordinal(at),
                    label(chart.column_of(h))
                )
            });
            said.push(format!(
                "{} is an Archon: it rules a sphere of {heaven_name}{where_}.",
                body.label
            ));
            let (_, beings) = beneath(n);
            if beings == 0 {
                said.push("No being serves it yet; its ladder is empty.".to_string());
            } else {
                let powers = chart.bodies[n + 1..n + body.total]
                    .iter()
                    .filter(|b| b.kind == Kind::Power)
                    .count();
                said.push(format!(
                    "Its host climbs the ladder above its seal: {} and {}{}.",
                    plural(powers, "Power", "Powers"),
                    plural(beings - powers, "Angel", "Angels"),
                    working(n)
                ));
            }
            if body.hot {
                said.push("It is working now.".to_string());
            }
        }
        Kind::Power | Kind::Angel => {
            let (archon, rung, rungs) = rung_of(chart, n).unwrap_or((n, 0, 0));
            let heaven = chart
                .heaven_of(n)
                .map_or_else(|| "its heaven".to_string(), label);
            let role = if body.kind == Kind::Power {
                "a Power: a manager"
            } else if body.program.is_some() {
                "an Angel animated by a Rebis program — each charge runs it, live"
            } else {
                "an Angel: a worker"
            };
            said.push(format!(
                "{} is {role} in {}'s host, on {heaven}.",
                body.label,
                label(archon)
            ));
            let answers = match body.parent {
                Some(p) if p != archon => label(p),
                _ => label(archon),
            };
            let mut place = format!("It stands on rung {rung} of {rungs} and answers to {answers}");
            if !body.children.is_empty() {
                place.push_str(&format!(
                    "; {} to it",
                    plural(body.children.len(), "being answers", "beings answer")
                ));
            }
            place.push('.');
            said.push(place);
            if body.hot {
                said.push("It is working now.".to_string());
            }
            if body.crowned {
                said.push("It is on watch: it wakes on its own.".to_string());
            }
            let name = |s: &Spot| {
                chart.find(s).map_or_else(
                    || "someone elsewhere".to_string(),
                    |i| chart.bodies[i].label.clone(),
                )
            };
            for (a, b) in &grove.links {
                if *a == body.spot || *b == body.spot {
                    let other = if *a == body.spot { b } else { a };
                    said.push(format!(
                        "It talks with {} directly, without relay.",
                        name(other)
                    ));
                }
            }
            for (from, to, verb) in &grove.talk {
                if *from == body.spot {
                    said.push(format!("Right now it {verb} {}.", name(to)));
                } else if *to == body.spot {
                    said.push(format!("Right now {} {verb} it.", name(from)));
                }
            }
        }
    }
    // How far its web reaches: what it is bound up with, and in how many
    // heavens, by every thread and every line of command.
    let web = chart.web(n);
    let others = web.bodies.len().saturating_sub(1);
    let heavens = web
        .bodies
        .iter()
        .filter(|&&i| chart.bodies[i].kind == Kind::Aeon)
        .count();
    if others > 0 && body.kind != Kind::Pleroma {
        let ties = web
            .ties
            .iter()
            .filter(|&&k| chart.ties[k].bond != Bond::Command)
            .count();
        said.push(format!(
            "Its web: bound up with {} across {}{}.",
            plural(others, "body", "bodies"),
            plural(heavens.max(1), "heaven", "heavens"),
            if ties > 0 {
                format!(", by {} beyond command", plural(ties, "thread", "threads"))
            } else {
                String::new()
            }
        ));
    }
    said
}

/// A heaven's census, for the line under its name: what it holds, and how
/// much of it is working.
fn heaven_line(chart: &Chart, heaven: usize) -> (String, usize) {
    let body = &chart.bodies[heaven];
    let archons = body
        .children
        .iter()
        .filter(|&&c| chart.bodies[c].kind == Kind::Archon)
        .count();
    let beings = body.total - 1 - archons;
    let mut parts = vec![format!(
        "{archons} {}",
        if archons == 1 { "Archon" } else { "Archons" }
    )];
    if beings > 0 {
        parts.push(format!("{beings} beings"));
    }
    if !body.fates.is_empty() {
        parts.push(format!(
            "{} {}",
            body.fates.len(),
            if body.fates.len() == 1 {
                "Fate"
            } else {
                "Fates"
            }
        ));
    }
    (parts.join(" · "), body.working)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn tour_stops(chart: &Chart) -> Vec<usize> {
    let mut stops = vec![usize::MAX];
    for (n, body) in chart.bodies.iter().enumerate() {
        if body.kind == Kind::Aeon || (body.kind == Kind::Archon && (body.busy || body.total > 1)) {
            stops.push(n);
        }
        if stops.len() > 48 {
            break;
        }
    }
    stops
}

/// The heaven nearest what the eye looks at.
fn context_heaven(chart: &Chart, view: View) -> Option<usize> {
    let target = view.eye.world.unplace(view.eye.target);
    chart
        .bodies
        .iter()
        .enumerate()
        .filter(|(_, body)| body.kind == Kind::Aeon)
        .filter(|(_, body)| {
            let d = body.home - target;
            (d.x * d.x + d.z * d.z).sqrt() <= body.radius * 1.2
                && (view.eye.distance < body.radius * 5.0)
        })
        .min_by(|(_, a), (_, b)| {
            (a.home.y - target.y)
                .abs()
                .total_cmp(&(b.home.y - target.y).abs())
        })
        .map(|(n, _)| n)
}

/// What is under the hand: the nearest mark it touches, else the heaven whose
/// glass it is over.
fn hit(chart: &Chart, view: View, at: Pos2) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (n, body) in chart.bodies.iter().enumerate() {
        if body.shown < 0.2 || body.kind == Kind::Aeon {
            continue;
        }
        let Some(seen) = view.see(body.at) else {
            continue;
        };
        let radius = (body.kind.core() * seen.scale).max(3.0) + 3.0;
        // The mark the pointer is most squarely on wins; how near it is to
        // the eye only breaks a tie.
        let off = seen.at.distance(at) / radius;
        let score = off + seen.depth * 1e-4;
        if off <= 1.0 && best.is_none_or(|(_, d)| score < d) {
            best = Some((n, score));
        }
    }
    if best.is_some() {
        return best.map(|(n, _)| n);
    }
    // Over a heaven's glass: the one the pointer is most squarely on, as a
    // share of how large that glass looks. Not simply the nearest: heavens
    // stack in a column, and looking down onto one — which is where opening
    // or flying to it leaves the eye — every heaven beneath shows through its
    // glass, so "nearest" would answer the top one for a click aimed at any
    // of them. How near only breaks a tie.
    let mut glass: Option<(usize, f32)> = None;
    for (n, body) in chart.bodies.iter().enumerate() {
        if body.kind != Kind::Aeon || body.shown < 0.2 {
            continue;
        }
        let rim: Vec<Pos2> = (0..32)
            .filter_map(|k| {
                let a = k as f32 / 32.0 * TAU;
                view.see(body.at + V3::new(a.cos(), 0.0, a.sin()) * (body.radius * body.shown))
                    .map(|seen| seen.at)
            })
            .collect();
        if rim.len() < 32 || !inside(&rim, at) {
            continue;
        }
        let Some(centre) = view.see(body.at) else {
            continue;
        };
        // How far out from its centre the pointer is, towards the rim in
        // that direction: 0 at the centre, 1 on the rim.
        let toward = at - centre.at;
        let reach = rim
            .iter()
            .map(|p| *p - centre.at)
            .filter(|r| toward.length() < 1e-3 || r.normalized().dot(toward.normalized()) > 0.92)
            .map(|r| r.length())
            .fold(0.0_f32, f32::max)
            .max(1.0);
        let score = toward.length() / reach + centre.depth * 1e-4;
        if glass.is_none_or(|(_, d)| score < d) {
            glass = Some((n, score));
        }
    }
    glass.map(|(n, _)| n)
}

fn inside(polygon: &[Pos2], at: Pos2) -> bool {
    let mut odd = false;
    let mut j = polygon.len() - 1;
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[j]);
        if (a.y > at.y) != (b.y > at.y) && at.x < (b.x - a.x) * (at.y - a.y) / (b.y - a.y) + a.x {
            odd = !odd;
        }
        j = i;
    }
    odd
}

/// What is already on the screen, for names to keep clear of.
#[derive(Default)]
struct Room {
    cells: HashMap<(i32, i32), Vec<(usize, Rect)>>,
}

impl Room {
    const CELL: f32 = 64.0;

    fn cells(rect: Rect) -> impl Iterator<Item = (i32, i32)> {
        let (x0, y0) = (
            (rect.left() / Self::CELL).floor() as i32,
            (rect.top() / Self::CELL).floor() as i32,
        );
        let (x1, y1) = (
            (rect.right() / Self::CELL).floor() as i32,
            (rect.bottom() / Self::CELL).floor() as i32,
        );
        (y0..=y1.min(y0 + 40)).flat_map(move |y| (x0..=x1.min(x0 + 40)).map(move |x| (x, y)))
    }

    fn take(&mut self, owner: usize, rect: Rect) {
        for cell in Self::cells(rect) {
            self.cells.entry(cell).or_default().push((owner, rect));
        }
    }

    fn free(&self, rect: Rect, owner: usize, names_only: bool) -> bool {
        Self::cells(rect).all(|cell| {
            self.cells.get(&cell).is_none_or(|taken| {
                taken.iter().all(|(whose, other)| {
                    *whose == owner
                        || (names_only && *whose != usize::MAX)
                        || !other.intersects(rect)
                })
            })
        })
    }
}

fn glow(painter: &egui::Painter, centre: Pos2, radius: f32, colour: Color32) {
    if radius < 1.0 {
        return;
    }
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(centre, colour);
    let segments = 32;
    for n in 0..=segments {
        let a = n as f32 / segments as f32 * TAU;
        mesh.colored_vertex(
            centre + egui::vec2(a.cos(), a.sin()) * radius,
            Color32::TRANSPARENT,
        );
    }
    for n in 0..segments {
        mesh.add_triangle(0, n + 1, n + 2);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// A shaft of light between two points, bright along its core.
fn shaft(painter: &egui::Painter, a: Pos2, b: Pos2, width: f32, colour: Color32) {
    let d = b - a;
    if d.length() < 1.0 {
        return;
    }
    let n = egui::vec2(-d.y, d.x).normalized() * width;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(a - n, Color32::TRANSPARENT);
    mesh.colored_vertex(a, colour);
    mesh.colored_vertex(a + n, Color32::TRANSPARENT);
    mesh.colored_vertex(b - n, Color32::TRANSPARENT);
    mesh.colored_vertex(b, colour.gamma_multiply(0.25));
    mesh.colored_vertex(b + n, Color32::TRANSPARENT);
    for (i, j, k) in [(0, 1, 3), (1, 4, 3), (1, 2, 4), (2, 5, 4)] {
        mesh.add_triangle(i, j, k);
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn stars(painter: &egui::Painter, ink: Ink, view: View) {
    let tile = 180.0;
    let drift = egui::vec2(view.eye.yaw * 260.0, -view.eye.pitch * 220.0);
    let rect = view.rect;
    let dark = ink.ground.r() < 128;
    let (x0, y0) = (
        ((rect.left() + drift.x) / tile).floor() as i32,
        ((rect.top() + drift.y) / tile).floor() as i32,
    );
    let (x1, y1) = (
        ((rect.right() + drift.x) / tile).ceil() as i32,
        ((rect.bottom() + drift.y) / tile).ceil() as i32,
    );
    for ty in y0..y1 {
        for tx in x0..x1 {
            let mut state =
                (tx as u32).wrapping_mul(73_856_093) ^ (ty as u32).wrapping_mul(19_349_663);
            for _ in 0..8 {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let x = (state & 0xffff) as f32 / 65_535.0;
                let y = (state >> 16) as f32 / 65_535.0;
                let at = egui::pos2(
                    (tx as f32 + x) * tile - drift.x,
                    (ty as f32 + y) * tile - drift.y,
                );
                if !rect.contains(at) {
                    continue;
                }
                let bright = ((state >> 7) & 0xff) as f32 / 255.0;
                let alpha = if dark {
                    0.14 + bright * 0.36
                } else {
                    0.06 + bright * 0.12
                };
                // A few stars in each tile burn in one of the eight.
                let tint = ink.mid;
                painter.circle_filled(at, 0.5 + bright * 0.8, tint.gamma_multiply(alpha));
            }
        }
    }
}

/// A circle on a level, as the eye sees it: `None` when any of it is behind.
fn ring(view: View, centre: V3, radius: f32, points: usize) -> Option<Vec<Pos2>> {
    (0..points)
        .map(|k| {
            let a = k as f32 / points as f32 * TAU;
            view.see(centre + V3::new(a.cos(), 0.0, a.sin()) * radius)
                .map(|seen| seen.at)
        })
        .collect()
}

fn closed(mut points: Vec<Pos2>) -> Vec<Pos2> {
    if let Some(first) = points.first().copied() {
        points.push(first);
    }
    points
}

/// Paint the heavens. Returns whether something on them is moving.
#[allow(clippy::too_many_arguments)]
fn paint(
    painter: &egui::Painter,
    ink: Ink,
    chart: &Chart,
    view: View,
    layers: Layers,
    grove: &Grove,
    lit: &[usize],
    now: f64,
    web: Option<&Web>,
    web_on: bool,
    focus: Option<usize>,
) -> bool {
    let mut moving = false;
    let rect = view.rect;
    let seen_rect = rect.expand(60.0);
    let looked_down_on = context_heaven(chart, view)
        .filter(|&h| view.eye.pitch > 0.6 && view.eye.distance < chart.bodies[h].radius * 3.6);
    stars(painter, ink, view);
    let t = now as f32;
    let mut room = Room::default();
    let mut names: Vec<(usize, f32)> = Vec::new();

    // The shaft of every column, behind everything: from its light down
    // through every heaven.
    for &root in &chart.roots {
        let body = &chart.bodies[root];
        let bottom = body.at + V3::new(0.0, -body.depth_of_column * body.shown - 6.0, 0.0);
        if let (Some(a), Some(b)) = (view.see(body.at), view.see(bottom)) {
            let width = (a.scale * 1.6).clamp(3.0, 26.0);
            shaft(
                painter,
                a.at,
                b.at,
                width,
                ink.ink.gamma_multiply(0.22 * body.shown),
            );
            painter.line_segment(
                [a.at, b.at],
                Stroke::new(1.0, ink.ink.gamma_multiply(0.35 * body.shown)),
            );
        }
    }

    // What is drawn one heaven at a time, farthest first: each light and
    // each heaven with everything standing on it.
    let mut layers_in_order: Vec<(usize, f32)> = chart
        .bodies
        .iter()
        .enumerate()
        .filter(|(_, b)| matches!(b.kind, Kind::Aeon | Kind::Pleroma) && b.shown > 0.01)
        .filter_map(|(n, b)| view.see(b.at).map(|seen| (n, seen.depth)))
        .collect();
    layers_in_order.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (layer, _) in layers_in_order {
        let body = &chart.bodies[layer];
        match body.kind {
            Kind::Pleroma => {
                let Some(seen) = view.see(body.at) else {
                    continue;
                };
                // The light the column hangs from.
                let r = (body.kind.core() * seen.scale * body.shown).max(2.5);
                // On a dark page the light is light; on a light one it is the
                // engraver's sun, an open disc among its rays.
                let dark = ink.ground.r() < 128;
                glow(
                    painter,
                    seen.at,
                    r * 7.0,
                    ink.ink.gamma_multiply(if dark { 0.16 } else { 0.07 }),
                );
                glow(
                    painter,
                    seen.at,
                    r * 3.0,
                    ink.ink.gamma_multiply(if dark { 0.34 } else { 0.12 }),
                );
                if dark {
                    painter.circle_filled(seen.at, r, ink.ink);
                } else {
                    painter.circle_filled(seen.at, r, ink.ground);
                    painter.circle_stroke(seen.at, r, Stroke::new(1.4, ink.ink));
                    painter.circle_filled(seen.at, r * 0.18, ink.ink);
                }
                painter.circle_stroke(
                    seen.at,
                    r * 1.9,
                    Stroke::new(0.8, ink.ink.gamma_multiply(0.5)),
                );
                // Rays, fine and many, as it is drawn in the old books.
                for k in 0..24 {
                    let a = k as f32 / 24.0 * TAU + t * 0.02;
                    let long = if k % 2 == 0 { 4.2 } else { 3.0 };
                    let dir = egui::vec2(a.cos(), a.sin());
                    painter.line_segment(
                        [seen.at + dir * r * 2.3, seen.at + dir * r * long],
                        Stroke::new(1.0, ink.ink.gamma_multiply(0.4)),
                    );
                }
                room.take(layer, Rect::from_center_size(seen.at, Vec2::splat(r * 3.0)));
                names.push((layer, -2.0));
                let _ = seen_rect;
            }
            Kind::Aeon => {
                // Looking down onto one heaven, the others are seen through
                // its glass: veil them, so the one you came to reads alone.
                let veil = if looked_down_on.is_some_and(|f| f != layer) {
                    0.14
                } else {
                    1.0
                };
                heaven(
                    painter,
                    ink,
                    chart,
                    view,
                    layer,
                    lit,
                    t,
                    veil,
                    &mut room,
                    &mut names,
                    &mut moving,
                )
            }
            _ => {}
        }
    }

    // The threads: every relationship, over everything.
    threads(
        painter,
        ink,
        chart,
        view,
        layers,
        web,
        web_on,
        focus,
        t,
        &mut moving,
    );

    // Names, most important first, never on top of another name or a mark.
    names.sort_by(|a, b| a.1.total_cmp(&b.1));
    for (n, priority) in names.into_iter().take(500) {
        let body = &chart.bodies[n];
        let lit_one = lit.contains(&n);
        if !(layers.names || lit_one || matches!(body.kind, Kind::Pleroma | Kind::Aeon)) {
            continue;
        }
        let Some(seen) = view.see(body.at) else {
            continue;
        };
        let (anchor, radius) = match body.kind {
            // A heaven is named off its rim's outer edge, as a callout, so
            // the name never lies across the heaven below it.
            Kind::Aeon => {
                let edge = (0..64)
                    .filter_map(|k| {
                        let a = k as f32 / 64.0 * TAU;
                        view.see(
                            body.at
                                + V3::new(a.cos(), 0.0, a.sin())
                                    * (body.radius * body.shown * 1.035),
                        )
                    })
                    .max_by(|a, b| a.at.x.total_cmp(&b.at.x));
                match edge {
                    Some(edge) => (edge.at, 0.0),
                    None => continue,
                }
            }
            _ => (
                seen.at,
                (body.kind.core() * seen.scale * body.shown).max(1.5),
            ),
        };
        let colour = match body.kind {
            Kind::Aeon | Kind::Archon => ink.ink,
            Kind::Pleroma => ink.ink,
            _ if lit_one => ink.ink,
            _ => ink.mid,
        };
        let text = if body.kind == Kind::Pleroma {
            body.label.to_uppercase()
        } else {
            body.label.clone()
        };
        let galley = painter.layout_no_wrap(
            text,
            egui::FontId::proportional(body.kind.font()),
            colour.gamma_multiply(body.shown),
        );
        let size = galley.size();
        // Under the name: what it holds (for a heaven), and how it relates to
        // where it stands, once there is room for it to be read.
        let near = lit_one
            || match body.kind {
                Kind::Pleroma | Kind::Aeon => true,
                Kind::Archon => seen.scale * body.kind.core() >= 6.0,
                _ => seen.scale * body.kind.core() >= body.kind.legible() * 1.3,
            };
        let mut lines: Vec<(
            std::sync::Arc<egui::Galley>,
            Option<std::sync::Arc<egui::Galley>>,
        )> = Vec::new();
        let small = egui::FontId::proportional(9.5);
        let hot_tail = |w: usize| {
            (w > 0).then(|| {
                painter.layout_no_wrap(format!("  ● {w} working"), small.clone(), ink.accent)
            })
        };
        if body.kind == Kind::Aeon {
            let (census, w) = heaven_line(chart, n);
            lines.push((
                painter.layout_no_wrap(census, small.clone(), ink.faint),
                hot_tail(w),
            ));
        }
        if near {
            let w = if matches!(body.kind, Kind::Archon | Kind::Pleroma) {
                body.working
            } else {
                0
            };
            lines.push((
                painter.layout_no_wrap(relation(chart, grove, n), small.clone(), ink.mid),
                hot_tail(w),
            ));
        }
        let widest = lines
            .iter()
            .map(|(a, b)| a.size().x + b.as_ref().map_or(0.0, |g| g.size().x))
            .fold(size.x, f32::max);
        let block = egui::vec2(widest, size.y + 12.0 * lines.len() as f32);
        let callout = body.kind == Kind::Aeon;
        let spots = if body.kind == Kind::Pleroma {
            vec![anchor + egui::vec2(-block.x * 0.5, -radius * 4.5 - block.y)]
        } else if callout {
            vec![
                anchor + egui::vec2(26.0, -size.y * 0.5),
                anchor + egui::vec2(26.0, -block.y + size.y * 0.5),
                anchor + egui::vec2(26.0, size.y * 0.6),
            ]
        } else {
            vec![
                anchor + egui::vec2(-block.x * 0.5, radius + 4.0),
                anchor + egui::vec2(radius + 5.0, -size.y * 0.5),
                anchor + egui::vec2(-radius - 5.0 - block.x, -size.y * 0.5),
                anchor + egui::vec2(-block.x * 0.5, -radius - 4.0 - block.y),
            ]
        };
        let sovereign = matches!(body.kind, Kind::Aeon | Kind::Pleroma);
        let fits = |top: Pos2, with: Vec2| {
            lit_one || room.free(Rect::from_min_size(top, with).expand(1.5), n, sovereign)
        };
        // With its lines if they fit anywhere; else the bare name.
        let (top, lines) = match spots.iter().copied().find(|top| fits(*top, block)) {
            Some(top) => (top, lines),
            None => match spots.iter().copied().find(|top| fits(*top, size)) {
                Some(top) => (top, Vec::new()),
                None => continue,
            },
        };
        let block = egui::vec2(
            if lines.is_empty() { size.x } else { widest },
            size.y + 12.0 * lines.len() as f32,
        );
        let place = Rect::from_min_size(top, block);
        room.take(usize::MAX, place);
        if callout {
            let end = egui::pos2(top.x - 4.0, top.y + size.y * 0.5);
            painter.line_segment(
                [anchor + egui::vec2(3.0, 0.0), end],
                Stroke::new(0.8, ink.mid.gamma_multiply(0.7 * body.shown)),
            );
            painter.circle_filled(anchor, 2.0, ink.ink.gamma_multiply(body.shown));
        }
        if sovereign || lit_one || !lines.is_empty() {
            painter.rect_filled(
                place.expand2(egui::vec2(4.0, 1.0)),
                4.0,
                ink.ground.gamma_multiply(0.72),
            );
        }
        let centred = !callout;
        let name_left = if centred {
            place.center().x - size.x * 0.5
        } else {
            top.x
        };
        painter.galley(egui::pos2(name_left, top.y), galley, colour);
        for (k, (line, tail)) in lines.into_iter().enumerate() {
            let y = top.y + size.y + 12.0 * k as f32;
            let width = line.size().x + tail.as_ref().map_or(0.0, |g| g.size().x);
            let left = if centred {
                place.center().x - width * 0.5
            } else {
                top.x
            };
            let first = line.size().x;
            painter.galley(egui::pos2(left, y), line, ink.faint);
            if let Some(tail) = tail {
                painter.galley(egui::pos2(left + first, y), tail, ink.accent);
            }
        }
        let _ = priority;
    }
    moving
}

/// The colour Fate is drawn in, marks and threads alike: ink.
fn fate_colour(ink: Ink) -> Color32 {
    ink.ink
}

/// The colour a syzygy is strung in: ink.
fn syzygy_colour(ink: Ink) -> Color32 {
    ink.ink
}

/// The colour a direct link is dashed in: the information blue.
fn link_colour(ink: Ink) -> Color32 {
    ink.secondary
}

/// Every relationship as a thread through the heavens.
///
/// Each kind of bond has its own shape, so a glance tells them apart: command
/// is a short arc from a being to whoever it answers to; a syzygy is a paired
/// string from rim to rim; a shared Fate is a dotted thread joining the same
/// mark on two rims; a link is a dashed arc; a fact in flight is light running
/// along an arc. When something is in hand its threads brighten and are named,
/// and a line of light runs from it up through everything it serves to the
/// light of its Pleroma.
#[allow(clippy::too_many_arguments)]
fn threads(
    painter: &egui::Painter,
    ink: Ink,
    chart: &Chart,
    view: View,
    layers: Layers,
    web: Option<&Web>,
    web_on: bool,
    focus: Option<usize>,
    t: f32,
    moving: &mut bool,
) {
    let seen = view.rect.expand(40.0);
    let in_web: std::collections::HashSet<usize> = web
        .map(|w| w.ties.iter().copied().collect())
        .unwrap_or_default();
    let holding = !chart.emphasis.is_empty();
    // A curve through the heavens: two ends and a bow, as the eye sees it.
    let arc = |a: V3, c: V3, b: V3, steps: usize| -> Option<Vec<Pos2>> {
        (0..=steps)
            .map(|n| {
                let s = n as f32 / steps as f32;
                let u = 1.0 - s;
                view.see(a * (u * u) + c * (2.0 * u * s) + b * (s * s))
                    .map(|p| p.at)
            })
            .collect()
    };
    let fate_mark = |heaven: usize, name: &str| -> V3 {
        let body = &chart.bodies[heaven];
        let count = body.fates.len().max(1);
        let k = body.fates.iter().position(|(n, _)| n == name).unwrap_or(0);
        let a = -PI * 0.5 + k as f32 / count as f32 * TAU;
        body.at + V3::new(a.cos(), 0.0, a.sin()) * (body.radius * body.shown * 1.035)
    };
    let mut named: Vec<(Pos2, String, Color32)> = Vec::new();
    for (k, tie) in chart.ties.iter().enumerate() {
        let shown = match tie.bond {
            Bond::Command => web_on || in_web.contains(&k),
            Bond::Syzygy => layers.bonds,
            Bond::Link => layers.links && (web_on || in_web.contains(&k)),
            Bond::Talk => layers.talk,
            Bond::Fate => layers.laws && (web_on || in_web.contains(&k)),
        };
        if !shown {
            continue;
        }
        let (a, b) = (&chart.bodies[tie.a], &chart.bodies[tie.b]);
        let fade = a.shown.min(b.shown);
        if fade < 0.05 {
            continue;
        }
        let lit = in_web.contains(&k);
        // Held: its own threads come forward, the rest all but go.
        let weight = if lit {
            1.0
        } else if holding {
            0.1
        } else {
            0.55
        };
        let alpha = fade * weight;
        match tie.bond {
            Bond::Command => {
                let to = b.at;
                let span = (a.at - to).length();
                let bow = (a.at + to) * 0.5 + V3::new(0.0, span * 0.35 + 0.3, 0.0);
                let Some(points) = arc(a.at, bow, to, 12) else {
                    continue;
                };
                if !Rect::from_points(&points).intersects(seen) {
                    continue;
                }
                painter.add(egui::Shape::line(
                    points,
                    Stroke::new(
                        if lit { 1.4 } else { 0.7 },
                        ink.mid
                            .gamma_multiply(if lit { 0.95 } else { 0.35 } * alpha),
                    ),
                ));
            }
            Bond::Syzygy => {
                let across = b.at - a.at;
                let flat = across.x.abs() + across.z.abs() > 1.0;
                let side = if flat {
                    across.z.atan2(across.x)
                } else {
                    seed(&a.spot) + k as f32 * 1.1
                };
                let out = V3::new(side.cos(), 0.0, side.sin());
                let start = a.at + out * (a.radius * a.shown);
                let end = b.at + out * (b.radius * b.shown) * if flat { -1.0 } else { 1.0 };
                let bow = (start + end) * 0.5 + out * (across.length() * 0.35).max(6.0);
                let Some(points) = arc(start, bow, end, 48) else {
                    continue;
                };
                for offset in [-1.7_f32, 1.7] {
                    let shifted: Vec<Pos2> = points
                        .windows(2)
                        .map(|w| {
                            let d = (w[1] - w[0]).normalized();
                            w[0] + egui::vec2(-d.y, d.x) * offset
                        })
                        .chain(points.last().copied())
                        .collect();
                    painter.add(egui::Shape::line(
                        shifted,
                        Stroke::new(
                            if lit { 1.4 } else { 1.0 },
                            syzygy_colour(ink).gamma_multiply(0.9 * alpha),
                        ),
                    ));
                }
                let s = (t * 0.18 + k as f32 * 0.37).fract();
                let pulse = points[((s * 48.0) as usize).min(48)];
                glow(
                    painter,
                    pulse,
                    8.0,
                    syzygy_colour(ink).gamma_multiply(0.5 * alpha),
                );
                painter.circle_filled(pulse, 1.8, syzygy_colour(ink).gamma_multiply(alpha));
                for end in [points[0], points[48]] {
                    painter.circle_filled(end, 2.4, syzygy_colour(ink).gamma_multiply(0.8 * alpha));
                }
                *moving = true;
                if lit || !holding {
                    named.push((
                        points[24],
                        format!("syzygy · {}", tie.label),
                        syzygy_colour(ink),
                    ));
                }
            }
            Bond::Fate => {
                let (from, to) = (fate_mark(tie.a, &tie.label), fate_mark(tie.b, &tie.label));
                let centre = (a.at + b.at) * 0.5;
                let out = {
                    let d = (from + to) * 0.5 - centre;
                    let l = (d.x * d.x + d.z * d.z).sqrt().max(1e-3);
                    V3::new(d.x / l, 0.0, d.z / l)
                };
                let bow = (from + to) * 0.5 + out * ((from - to).length() * 0.3 + 2.0);
                let Some(points) = arc(from, bow, to, 32) else {
                    continue;
                };
                painter.extend(egui::Shape::dotted_line(
                    &points,
                    fate_colour(ink).gamma_multiply(0.85 * alpha),
                    5.0,
                    if lit { 1.3 } else { 0.9 },
                ));
                if lit {
                    named.push((
                        points[16],
                        format!("both under the Fate {}", tie.label),
                        fate_colour(ink),
                    ));
                }
            }
            Bond::Link => {
                let span = (a.at - b.at).length();
                let bow = (a.at + b.at) * 0.5 + V3::new(0.0, span * 0.3 + 0.5, 0.0);
                let Some(points) = arc(a.at, bow, b.at, 20) else {
                    continue;
                };
                painter.extend(egui::Shape::dashed_line(
                    &points,
                    Stroke::new(
                        if lit { 1.3 } else { 0.8 },
                        link_colour(ink).gamma_multiply(0.7 * alpha),
                    ),
                    3.0,
                    3.0,
                ));
                if lit {
                    named.push((points[10], "talks directly".into(), link_colour(ink)));
                }
            }
            Bond::Talk => {
                let span = (a.at - b.at).length();
                let bow = (a.at + b.at) * 0.5 + V3::new(0.0, span * 0.45 + 2.0, 0.0);
                let Some(points) = arc(a.at, bow, b.at, 36) else {
                    continue;
                };
                painter.add(egui::Shape::line(
                    points.clone(),
                    Stroke::new(
                        if lit { 1.5 } else { 1.0 },
                        ink.accent.gamma_multiply(0.6 * alpha),
                    ),
                ));
                for m in 0..3 {
                    let s = (t * 0.35 + m as f32 / 3.0).fract();
                    let p = points[((s * 36.0) as usize).min(36)];
                    glow(painter, p, 7.0, ink.accent.gamma_multiply(0.5 * alpha));
                    painter.circle_filled(p, 2.0, ink.accent.gamma_multiply(alpha.max(0.3)));
                }
                *moving = true;
                if lit || !holding {
                    named.push((points[18], tie.label.clone(), ink.accent));
                }
            }
        }
    }
    // What is held, and its line up to the light: through every rung and
    // seal and heaven it serves, to the light its Pleroma hangs from.
    if let Some(focus) = focus.filter(|_| holding) {
        let line: Vec<Pos2> = chart
            .lineage(focus)
            .into_iter()
            .rev()
            .filter_map(|n| view.see(chart.bodies[n].at).map(|p| p.at))
            .collect();
        for pair in line.windows(2) {
            shaft(painter, pair[0], pair[1], 5.0, ink.ink.gamma_multiply(0.35));
            painter.line_segment(
                [pair[0], pair[1]],
                Stroke::new(1.6, ink.ink.gamma_multiply(0.9)),
            );
        }
        for p in &line[1.min(line.len())..] {
            painter.circle_stroke(*p, 3.5, Stroke::new(1.0, ink.ink.gamma_multiply(0.9)));
        }
    }
    for (at, text, colour) in named {
        if !view.rect.contains(at) {
            continue;
        }
        let galley = painter.layout_no_wrap(text, egui::FontId::proportional(10.5), colour);
        let place = Rect::from_center_size(at + egui::vec2(0.0, -10.0), galley.size());
        painter.rect_filled(
            place.expand2(egui::vec2(4.0, 1.0)),
            4.0,
            ink.ground.gamma_multiply(0.8),
        );
        painter.galley(place.min, galley, colour);
    }
}

/// One heaven and everything standing on it.
#[allow(clippy::too_many_arguments)]
fn heaven(
    painter: &egui::Painter,
    ink: Ink,
    chart: &Chart,
    view: View,
    index: usize,
    lit: &[usize],
    t: f32,
    veil: f32,
    room: &mut Room,
    names: &mut Vec<(usize, f32)>,
    moving: &mut bool,
) {
    let body = &chart.bodies[index];
    let emphasis = chart.emphasis.get(index).copied().unwrap_or(1.0).max(0.4);
    let fade = body.shown * veil * emphasis;
    let clear = veil >= 1.0;
    let radius = body.radius * body.shown;
    let is_lit = lit.contains(&index);
    let hue = ink.ink;
    if let Some(rim) = ring(view, body.at, radius, 96) {
        // The glass.
        painter.add(egui::Shape::convex_polygon(
            rim.clone(),
            hue.gamma_multiply(0.1 * fade),
            Stroke::NONE,
        ));
        painter.add(egui::Shape::line(
            closed(rim.clone()),
            Stroke::new(
                if is_lit { 1.8 } else { 1.2 },
                if is_lit {
                    ink.accent.gamma_multiply(fade)
                } else {
                    hue.gamma_multiply(0.9 * fade)
                },
            ),
        ));
        // A second rim just outside, and the engraving: rings and the
        // graduations of a seal.
        if let Some(outer) = ring(view, body.at, radius * 1.035, 96) {
            painter.add(egui::Shape::line(
                closed(outer),
                Stroke::new(0.6, hue.gamma_multiply(0.5 * fade)),
            ));
        }
        for share in [0.38_f32, 0.72] {
            if let Some(inner) = ring(view, body.at, radius * share, 72) {
                painter.add(egui::Shape::line(
                    closed(inner),
                    Stroke::new(0.5, hue.gamma_multiply(0.3 * fade)),
                ));
            }
        }
        for k in 0..72 {
            let a = k as f32 / 72.0 * TAU;
            let dir = V3::new(a.cos(), 0.0, a.sin());
            let long = k % 6 == 0;
            if let (Some(p), Some(q)) = (
                view.see(body.at + dir * radius),
                view.see(body.at + dir * (radius * if long { 0.955 } else { 0.978 })),
            ) {
                painter.line_segment(
                    [p.at, q.at],
                    Stroke::new(0.6, hue.gamma_multiply(0.55 * fade)),
                );
            }
        }
        // The Fates, set into the rim.
        let count = body.fates.len();
        for (k, (name, _)) in body.fates.iter().enumerate() {
            let a = -PI * 0.5 + k as f32 / count as f32 * TAU;
            let dir = V3::new(a.cos(), 0.0, a.sin());
            let Some(p) = view.see(body.at + dir * (radius * 1.035)) else {
                continue;
            };
            let s = (p.scale * 0.5).clamp(2.2, 6.0);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    p.at + egui::vec2(0.0, -s),
                    p.at + egui::vec2(s * 0.62, 0.0),
                    p.at + egui::vec2(0.0, s),
                    p.at + egui::vec2(-s * 0.62, 0.0),
                ],
                ink.ground,
                Stroke::new(1.2, fate_colour(ink).gamma_multiply(fade)),
            ));
            if p.scale > 7.0 && view.rect.shrink2(egui::vec2(40.0, 44.0)).contains(p.at) {
                let place =
                    Rect::from_min_size(p.at + egui::vec2(s + 3.0, -6.0), egui::vec2(60.0, 12.0));
                if room.free(place, usize::MAX - 1, false) {
                    room.take(usize::MAX, place);
                    painter.text(
                        p.at + egui::vec2(s + 3.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        name,
                        egui::FontId::proportional(10.0),
                        fate_colour(ink).gamma_multiply(fade),
                    );
                }
            }
        }
    }
    // Where the shaft pierces it.
    if let Some(centre) = view.see(body.at) {
        glow(
            painter,
            centre.at,
            (centre.scale * 2.8).clamp(4.0, 40.0),
            ink.ink.gamma_multiply(0.25 * fade),
        );
        painter.circle_filled(
            centre.at,
            (centre.scale * 0.35).clamp(1.2, 5.0),
            ink.ink.gamma_multiply(fade),
        );
    }
    if clear {
        names.push((index, -1.0));
    }

    // What stands on it, nearest last. First the ripples of work.
    let archons: Vec<usize> = body
        .children
        .iter()
        .copied()
        .filter(|&c| chart.bodies[c].kind == Kind::Archon)
        .collect();
    for &archon in &archons {
        let a = &chart.bodies[archon];
        if !a.busy || a.shown < 0.5 {
            continue;
        }
        *moving = true;
        for k in 0..2 {
            let s = (t * 0.28 + k as f32 * 0.5 + seed(&a.spot)).fract();
            if let Some(wave) = ring(view, a.at, 0.8 + s * body.radius * 0.45, 48) {
                painter.add(egui::Shape::line(
                    closed(wave),
                    Stroke::new(1.0, ink.accent.gamma_multiply((1.0 - s) * 0.45 * fade)),
                ));
            }
        }
    }
    let mut standing: Vec<(usize, f32)> = archons
        .iter()
        .filter_map(|&a| view.see(chart.bodies[a].at).map(|seen| (a, seen.depth)))
        .collect();
    standing.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (archon, _) in standing {
        ladder(
            painter, ink, chart, view, archon, lit, t, veil, room, names, moving,
        );
    }
}

/// An Archon's seal and the ladder its host climbs.
#[allow(clippy::too_many_arguments)]
fn ladder(
    painter: &egui::Painter,
    ink: Ink,
    chart: &Chart,
    view: View,
    archon: usize,
    lit: &[usize],
    t: f32,
    veil: f32,
    room: &mut Room,
    names: &mut Vec<(usize, f32)>,
    moving: &mut bool,
) {
    let a = &chart.bodies[archon];
    let clear = veil >= 1.0;
    if a.shown < 0.02 {
        return;
    }
    let Some(base) = view.see(a.at) else {
        return;
    };
    if !view
        .rect
        .expand(base.scale * a.ladder.height() + 80.0)
        .contains(base.at)
    {
        return;
    }
    let fade = a.shown * veil * chart.emphasis.get(archon).copied().unwrap_or(1.0);
    let hot = a.busy;
    // Ladders are ink; a working one burns in the accent.
    let hue = ink.ink;
    let tone = if hot { ink.accent } else { hue };
    // The seal: a ring on the glass with a mark at its heart.
    let seal = (a.kind.core() * base.scale * fade).max(1.2);
    if let Some(circle) = ring(view, a.at, a.kind.core() * 1.7 * fade, 40) {
        painter.add(egui::Shape::line(
            closed(circle),
            Stroke::new(1.0, tone.gamma_multiply(0.7 * fade)),
        ));
    }
    if let Some(circle) = ring(view, a.at, a.ladder.radius * fade, 48) {
        painter.add(egui::Shape::line(
            closed(circle),
            Stroke::new(0.5, tone.gamma_multiply(0.25 * fade)),
        ));
    }
    // The ladder's axis, and its rail: every rung joined to the next.
    let top = a.at + V3::new(0.0, a.ladder.height() * fade, 0.0);
    if let Some(peak) = view.see(top) {
        painter.line_segment(
            [base.at, peak.at],
            Stroke::new(1.0, tone.gamma_multiply(0.5 * fade)),
        );
        if hot {
            shaft(
                painter,
                base.at,
                peak.at,
                (base.scale * 0.6).clamp(2.0, 10.0),
                ink.accent.gamma_multiply(0.35 * fade),
            );
        }
    }
    let rungs = a.total - 1;
    let host = archon + 1..archon + 1 + rungs;
    if rungs > 0 {
        let rail: Vec<Pos2> = (0..=(rungs.saturating_sub(1)) * 4)
            .filter_map(|k| {
                let u = k as f32 / 4.0;
                view.see(a.at + a.ladder.at(u) * fade).map(|s| s.at)
            })
            .collect();
        if rail.len() > 1 {
            painter.add(egui::Shape::line(
                rail,
                Stroke::new(1.1, tone.gamma_multiply(0.55 * fade)),
            ));
        }
        // Every being is a rung: tied across to the axis at its own height.
        // A Power's rung is doubled, and its team climbs on right after it.
        for being in host.clone() {
            let b = &chart.bodies[being];
            let Some(from) = view.see(b.at) else { continue };
            let Some(to) = view.see(a.at + V3::new(0.0, b.at.y - a.at.y, 0.0)) else {
                continue;
            };
            let stroke = Stroke::new(
                if b.kind == Kind::Power { 1.2 } else { 0.7 },
                tone.gamma_multiply(
                    if b.kind == Kind::Power { 0.6 } else { 0.38 }
                        * b.shown
                        * veil
                        * chart.emphasis.get(being).copied().unwrap_or(1.0),
                ),
            );
            painter.line_segment([from.at, to.at], stroke);
        }
        // Work climbs the ladder as light.
        if hot {
            *moving = true;
            for k in 0..3 {
                let s = (t * 0.12 + k as f32 / 3.0).fract();
                let u = s * (rungs.max(1) - 1) as f32;
                if let Some(p) = view.see(a.at + a.ladder.at(u) * fade) {
                    glow(painter, p.at, 9.0, ink.accent.gamma_multiply(0.55 * fade));
                    painter.circle_filled(p.at, 2.0, ink.accent);
                }
            }
        }
    }
    // The seal's mark, flat on the glass under the axis.
    if let Some(mark) = ring(view, a.at, a.kind.core() * fade, 40) {
        let bounds = Rect::from_points(&mark);
        painter.add(egui::Shape::convex_polygon(
            mark.clone(),
            (if a.hot { ink.accent } else { hue }).gamma_multiply(fade),
            Stroke::new(1.0, ink.ink.gamma_multiply(0.9 * fade)),
        ));
        if lit.contains(&archon) {
            if let Some(halo) = ring(view, a.at, a.kind.core() * 2.4 * fade, 48) {
                painter.add(egui::Shape::line(
                    closed(halo),
                    Stroke::new(1.6, ink.accent.gamma_multiply(fade)),
                ));
            }
        }
        if clear {
            room.take(archon, bounds.expand(1.0));
        }
    }
    let _ = seal;
    if clear && (seal >= a.kind.legible() || lit.contains(&archon)) {
        names.push((
            archon,
            if lit.contains(&archon) {
                -3.0
            } else {
                a.depth as f32 - seal * 0.01
            },
        ));
    }

    // The host, farthest first.
    let mut beings: Vec<(usize, Seen)> = host
        .filter_map(|n| view.see(chart.bodies[n].at).map(|seen| (n, seen)))
        .collect();
    beings.sort_by(|x, y| y.1.depth.total_cmp(&x.1.depth));
    for (n, seen) in beings {
        let b = &chart.bodies[n];
        if b.shown < 0.02 {
            continue;
        }
        let r = (b.kind.core() * seen.scale * b.shown).max(0.8);
        let fade = b.shown * veil * chart.emphasis.get(n).copied().unwrap_or(1.0);
        if b.hot {
            glow(
                painter,
                seen.at,
                r * 4.0 + 4.0,
                ink.accent.gamma_multiply(0.4 * fade),
            );
            let pulse = ((t * 2.4).sin() * 0.5 + 0.5) * 0.4 + 1.3;
            painter.circle_stroke(
                seen.at,
                r * pulse + 2.0,
                Stroke::new(1.0, ink.accent.gamma_multiply(0.6 * fade)),
            );
            *moving = true;
        }
        match b.kind {
            Kind::Power => {
                painter.circle_filled(
                    seen.at,
                    r,
                    (if b.hot { ink.accent } else { hue }).gamma_multiply(fade),
                );
                painter.circle_stroke(
                    seen.at,
                    r,
                    Stroke::new(0.9, ink.ink.gamma_multiply(0.9 * fade)),
                );
                if r > 3.5 {
                    painter.circle_filled(seen.at, r * 0.35, ink.ground.gamma_multiply(fade));
                }
            }
            _ => {
                painter.circle_filled(
                    seen.at,
                    r,
                    (if b.hot {
                        ink.accent
                    } else {
                        crate::theme::blend(hue, ink.ink, 0.35)
                    })
                    .gamma_multiply(0.9 * fade),
                );
                // Animated by a program: a hexagon of the information blue,
                // a circuit around the soul — and, while it performs, a
                // point running round it like an instruction being read.
                if b.program.is_some() && r > 0.9 {
                    let across = r * 2.1 + 2.0;
                    let corners: Vec<Pos2> = (0..6)
                        .map(|k| {
                            let a = std::f32::consts::TAU * k as f32 / 6.0
                                + std::f32::consts::FRAC_PI_6;
                            seen.at + Vec2::new(a.cos(), a.sin()) * across
                        })
                        .collect();
                    painter.add(egui::Shape::closed_line(
                        corners.clone(),
                        Stroke::new(1.1, ink.focus().gamma_multiply(0.95 * fade)),
                    ));
                    if b.hot {
                        let along = (t * 0.9).fract() * 6.0;
                        let (k, f) = (along.floor() as usize % 6, along.fract());
                        let p = corners[k] + (corners[(k + 1) % 6] - corners[k]) * f;
                        painter.circle_filled(p, 1.8, ink.focus().gamma_multiply(fade));
                    }
                }
            }
        }
        if b.crowned && r > 1.4 {
            let points: Vec<Pos2> = (0..=32)
                .map(|k| {
                    let a = k as f32 / 32.0 * TAU;
                    seen.at + egui::vec2(a.cos(), a.sin()) * (r * 1.8 + 2.0)
                })
                .collect();
            painter.extend(egui::Shape::dashed_line(
                &points,
                Stroke::new(0.9, ink.ink.gamma_multiply(0.6 * fade)),
                2.5,
                2.5,
            ));
        }
        if lit.contains(&n) {
            painter.circle_stroke(
                seen.at,
                r + 4.0,
                Stroke::new(1.5, ink.accent.gamma_multiply(fade)),
            );
        }
        if clear && r >= 2.0 {
            room.take(n, Rect::from_center_size(seen.at, Vec2::splat(r * 2.0)));
        }
        if clear && (r >= b.kind.legible() || lit.contains(&n)) {
            names.push((
                n,
                if lit.contains(&n) {
                    -3.0
                } else {
                    b.depth as f32 - r * 0.01
                },
            ));
        }
    }
}

fn legend(ui: &mut egui::Ui, ink: Ink, inset: Rect) {
    let rows: [(&str, &str); 14] = [
        ("Light", "a Pleroma: its column hangs here"),
        ("Heaven", "an Aeon, with its Fate and gnosis"),
        ("Seal", "an Archon; its host climbs above"),
        ("Power", "a manager, on the ladder"),
        ("Angel", "a worker, on the ladder"),
        ("Program", "an Angel run by a Rebis program"),
        ("Fate", "a law, set in the rim"),
        ("Answers to", "command, down every ladder"),
        ("Syzygy", "a string between two heavens"),
        ("Shared Fate", "one law binding two heavens"),
        ("Link", "beings that talk directly"),
        ("In flight", "a fact on its way, now"),
        ("Working", "red light, ripples, a pulse"),
        ("On watch", "wakes on its own"),
    ];
    let height = 16.0 + rows.len() as f32 * 20.0;
    let area = Rect::from_min_size(
        egui::pos2(inset.right() - 280.0, inset.bottom() - 88.0 - height),
        egui::vec2(280.0, height),
    );
    let painter = ui.painter_at(area.expand(2.0));
    painter.rect_filled(area, 8.0, ink.ground.gamma_multiply(0.96));
    painter.rect_stroke(area, 8.0, Stroke::new(1.0, ink.rule));
    let line = |from: Pos2, to: Pos2, bow: f32| -> Vec<Pos2> {
        (0..=16)
            .map(|k| {
                let s = k as f32 / 16.0;
                let p = from + (to - from) * s;
                p + egui::vec2(0.0, -bow * 4.0 * s * (1.0 - s))
            })
            .collect()
    };
    for (n, (name, gloss)) in rows.iter().enumerate() {
        let y = area.top() + 16.0 + n as f32 * 20.0;
        let mark = egui::pos2(area.left() + 20.0, y);
        let (left, right) = (mark + egui::vec2(-10.0, 3.0), mark + egui::vec2(10.0, 3.0));
        match *name {
            "Light" => {
                glow(&painter, mark, 9.0, ink.ink.gamma_multiply(0.4));
                painter.circle_filled(mark, 3.0, ink.ink);
            }
            "Heaven" => {
                let points: Vec<Pos2> = (0..=40)
                    .map(|k| {
                        let a = k as f32 / 40.0 * TAU;
                        mark + egui::vec2(a.cos() * 11.0, a.sin() * 4.0)
                    })
                    .collect();
                painter.add(egui::Shape::line(points, Stroke::new(1.2, ink.ink)));
                painter.circle_filled(mark, 1.4, ink.ink);
            }
            "Seal" => {
                painter.line_segment(
                    [mark + egui::vec2(0.0, 4.0), mark + egui::vec2(0.0, -8.0)],
                    Stroke::new(1.0, ink.ink.gamma_multiply(0.5)),
                );
                painter.circle_filled(mark + egui::vec2(0.0, 4.0), 3.2, ink.mid);
                painter.circle_stroke(mark + egui::vec2(0.0, 4.0), 3.2, Stroke::new(0.8, ink.ink));
            }
            "Power" => {
                painter.circle_filled(mark, 3.4, ink.mid);
                painter.circle_stroke(mark, 3.4, Stroke::new(0.8, ink.ink));
            }
            "Angel" => {
                painter.circle_filled(mark, 2.2, crate::theme::blend(ink.mid, ink.ink, 0.35));
            }
            "Program" => {
                painter.circle_filled(mark, 2.2, crate::theme::blend(ink.mid, ink.ink, 0.35));
                let corners: Vec<Pos2> = (0..6)
                    .map(|k| {
                        let a =
                            std::f32::consts::TAU * k as f32 / 6.0 + std::f32::consts::FRAC_PI_6;
                        mark + Vec2::new(a.cos(), a.sin()) * 6.0
                    })
                    .collect();
                painter.add(egui::Shape::closed_line(
                    corners,
                    Stroke::new(1.0, ink.focus()),
                ));
            }
            "Fate" => {
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        mark + egui::vec2(0.0, -4.5),
                        mark + egui::vec2(3.0, 0.0),
                        mark + egui::vec2(0.0, 4.5),
                        mark + egui::vec2(-3.0, 0.0),
                    ],
                    ink.ground,
                    Stroke::new(1.2, fate_colour(ink)),
                ));
            }
            "Answers to" => {
                painter.add(egui::Shape::line(
                    line(left, right, 7.0),
                    Stroke::new(1.1, ink.mid),
                ));
                painter.circle_filled(left, 1.8, ink.mid);
                painter.circle_filled(right, 2.6, ink.mid);
            }
            "Syzygy" => {
                for dy in [-1.7, 1.7] {
                    painter.line_segment(
                        [mark + egui::vec2(-10.0, dy), mark + egui::vec2(10.0, dy)],
                        Stroke::new(1.0, syzygy_colour(ink)),
                    );
                }
            }
            "Shared Fate" => {
                painter.extend(egui::Shape::dotted_line(
                    &line(left, right, 5.0),
                    fate_colour(ink),
                    4.0,
                    1.1,
                ));
            }
            "Link" => {
                painter.extend(egui::Shape::dashed_line(
                    &line(left, right, 5.0),
                    Stroke::new(1.0, link_colour(ink)),
                    3.0,
                    3.0,
                ));
            }
            "In flight" => {
                painter.add(egui::Shape::line(
                    line(left, right, 7.0),
                    Stroke::new(1.0, ink.accent.gamma_multiply(0.6)),
                ));
                glow(
                    &painter,
                    mark + egui::vec2(0.0, -4.0),
                    6.0,
                    ink.accent.gamma_multiply(0.5),
                );
                painter.circle_filled(mark + egui::vec2(0.0, -4.0), 2.0, ink.accent);
            }
            "Working" => {
                glow(&painter, mark, 10.0, ink.accent.gamma_multiply(0.4));
                painter.circle_filled(mark, 3.0, ink.accent);
            }
            _ => {
                painter.circle_filled(mark, 2.4, ink.mid);
                let points: Vec<Pos2> = (0..=24)
                    .map(|k| {
                        let a = k as f32 / 24.0 * TAU;
                        mark + egui::vec2(a.cos(), a.sin()) * 6.5
                    })
                    .collect();
                painter.extend(egui::Shape::dashed_line(
                    &points,
                    Stroke::new(0.9, ink.ink.gamma_multiply(0.7)),
                    2.5,
                    2.5,
                ));
            }
        }
        painter.text(
            egui::pos2(area.left() + 40.0, y),
            egui::Align2::LEFT_CENTER,
            *name,
            egui::FontId::proportional(11.5),
            ink.ink,
        );
        painter.text(
            egui::pos2(area.left() + 118.0, y),
            egui::Align2::LEFT_CENTER,
            *gloss,
            egui::FontId::proportional(10.0),
            ink.faint,
        );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::multiverse::shot::{rasterise, Atlas};
    use kaos_universe::simulation::Key;

    fn limb(spot: Spot, label: &str, kind: &'static str) -> Limb {
        Limb::new(spot, label, kind, "")
    }

    /// A Pleroma of a few heavens, one busy Archon with a Power and Angels, a
    /// Fate each, a syzygy, a link and a fact in flight; and a second, smaller
    /// Pleroma beside it.
    /// The triage program the fixture's animated Angel performs.
    pub(crate) const PROGRAM: &str = r#"(= message (&)
   (% (judge ($ "Is this customer message reporting a bug? " message))
      (= fixer (emanate "Fixer" ($ "Fix the bug in this report: " message))
         (ask ($ "Tell the customer kindly that an engineer has it: " message)))
      (ask ($ "Draft a short, friendly reply to: " message))))"#;

    pub(crate) fn grove(archons: usize, angels: usize) -> Grove {
        let mut grove = Grove::default();
        let mut trunk = limb(Spot::multiverse("home"), "Home", "multiverse");
        for (a, name) in ["Origin", "Kenoma", "Ledger"].iter().enumerate() {
            let uid = name.to_lowercase();
            let mut aeon = limb(
                Spot::at("home", Key::Universe(uid.clone())),
                name,
                "universe",
            )
            .noting(format!("{archons} Archons · 1 Fates"));
            for g in 0..archons {
                let gid = format!("{uid}-{g}");
                let mut archon = limb(
                    Spot::at("home", Key::God(gid.clone())),
                    &format!("Archon {a}.{g}"),
                    "God",
                );
                let mut power = limb(
                    Spot::at("home", Key::Being(gid.clone(), 1)),
                    "Lead",
                    "agent · manager",
                );
                for w in 0..angels {
                    let mut angel = limb(
                        Spot::at("home", Key::Being(gid.clone(), 10 + w as u64)),
                        &format!("Angel {w}"),
                        "agent",
                    );
                    angel.hot = a == 0 && g == 0 && w == 0;
                    power.hang(angel);
                }
                archon.hot = a == 0 && g == 0;
                archon.hang(power);
                // An Angel animated by a program, working: Kenoma's first Archon.
                if a == 1 && g == 0 {
                    let mut triage = limb(
                        Spot::at("home", Key::Being(gid.clone(), 90)),
                        "Triage",
                        "agent · program",
                    )
                    .animated(PROGRAM);
                    triage.hot = true;
                    let charge = "When I press Pay at checkout the page goes blank.";
                    triage.performed = Some(crate::multiverse::tree::Performed {
                        at: 1_790_300_000_000,
                        charge: charge.into(),
                        said: "Thank you — an engineer is fixing the blank checkout page now."
                            .into(),
                        asked: vec![
                            (
                                format!("Is this customer message reporting a bug? {charge}"),
                                "1".into(),
                            ),
                            (
                                format!(
                                    "Tell the customer kindly that an engineer has it: {charge}"
                                ),
                                "Thank you — an engineer is fixing the blank checkout page now."
                                    .into(),
                            ),
                        ],
                        rites: vec!["emanate angel \"Fixer\" for archon Kenoma 0".into()],
                    });
                    archon.hang(triage);
                }
                aeon.hang(archon);
            }
            aeon.hang(limb(
                Spot::at("home", Key::Law(uid.clone(), "tested".into())),
                "tested",
                "law",
            ));
            trunk.hang(aeon);
        }
        grove.roots.push(trunk);
        let mut other = limb(Spot::multiverse("sandbox"), "Sandbox", "multiverse");
        let mut trial = limb(
            Spot::at("sandbox", Key::Universe("trial".into())),
            "Trial",
            "universe",
        );
        trial.hang(limb(
            Spot::at("sandbox", Key::God("trial-0".into())),
            "Scout",
            "God",
        ));
        other.hang(trial);
        grove.roots.push(other);
        grove.bonds.push((
            Spot::at("home", Key::Universe("origin".into())),
            Spot::at("home", Key::Universe("ledger".into())),
            "law, memory".into(),
        ));
        grove.links.push((
            Spot::at("home", Key::Being("origin-0".into(), 10)),
            Spot::at("home", Key::Being("origin-0".into(), 11)),
        ));
        grove.talk.push((
            Spot::at("home", Key::Being("origin-0".into(), 1)),
            Spot::at("home", Key::God("kenoma-0".into())),
            "asks".into(),
        ));
        grove
    }

    #[test]
    fn heavens_hang_clear_of_each_others_ladders_and_seals_do_not_collide() {
        for (archons, angels) in [(1, 1), (3, 5), (7, 20), (14, 3)] {
            let chart = Chart::of(&grove(archons, angels), true);
            for &root in &chart.roots {
                let heavens = &chart.bodies[root].children;
                for pair in heavens.windows(2) {
                    let (upper, lower) = (&chart.bodies[pair[0]], &chart.bodies[pair[1]]);
                    let tallest = lower
                        .children
                        .iter()
                        .map(|&c| chart.bodies[c].ladder.height())
                        .fold(0.0, f32::max);
                    assert!(
                        lower.home.y + tallest + 1.0 < upper.home.y,
                        "{}'s ladders reach {}",
                        lower.label,
                        upper.label
                    );
                }
                for &heaven in heavens {
                    let seals = &chart.bodies[heaven].children;
                    for (i, &a) in seals.iter().enumerate() {
                        let one = &chart.bodies[a];
                        let d = one.home - chart.bodies[heaven].home;
                        assert!(
                            (d.x * d.x + d.z * d.z).sqrt() + one.ladder.radius
                                <= chart.bodies[heaven].radius,
                            "{} stands off its heaven",
                            one.label
                        );
                        for &b in &seals[i + 1..] {
                            let other = &chart.bodies[b];
                            let gap = (one.home - other.home).length();
                            assert!(
                                gap >= one.ladder.radius + other.ladder.radius,
                                "{} and {} collide ({archons}×{angels})",
                                one.label,
                                other.label
                            );
                        }
                    }
                }
            }
            // Two Pleromas stand apart.
            let (a, b) = (&chart.bodies[chart.roots[0]], &chart.bodies[chart.roots[1]]);
            assert!((a.home.x - b.home.x).abs() > a.radius + b.radius);
        }
    }

    /// What a body is bound up with reaches up its line of command to the
    /// light, down everything under it, and out along every tie to the far
    /// end and that end's own line up; and nothing else.
    #[test]
    fn a_web_reaches_up_to_the_light_and_out_along_every_tie() {
        let chart = Chart::of(&grove(3, 4), true);
        let find = |spot: Spot| chart.find(&spot).unwrap();
        let being = |god: &str, id: u64| find(Spot::at("home", Key::Being(god.into(), id)));
        let angel = being("origin-0", 10);
        let web = chart.web(angel);
        for up in [
            being("origin-0", 1),
            find(Spot::at("home", Key::God("origin-0".into()))),
            find(Spot::at("home", Key::Universe("origin".into()))),
            find(Spot::multiverse("home")),
        ] {
            assert!(
                web.bodies.contains(&up),
                "{} is above it",
                chart.bodies[up].label
            );
        }
        assert!(web.bodies.contains(&being("origin-0", 11)), "its link");
        assert!(
            !web.bodies.contains(&being("origin-0", 12)),
            "a sibling it has no tie to"
        );
        assert!(
            !web.bodies.contains(&being("kenoma-1", 10)),
            "another heaven's worker"
        );

        // A heaven's web runs along its syzygy, its shared Fate and the facts
        // in flight out of it, into the other heavens.
        let origin = find(Spot::at("home", Key::Universe("origin".into())));
        let web = chart.web(origin);
        let bonds: Vec<Bond> = web.ties.iter().map(|&k| chart.ties[k].bond).collect();
        for bond in [Bond::Syzygy, Bond::Fate, Bond::Talk, Bond::Command] {
            assert!(bonds.contains(&bond), "{bond:?} in {bonds:?}");
        }
        for other in ["kenoma", "ledger"] {
            assert!(web
                .bodies
                .contains(&find(Spot::at("home", Key::Universe(other.into())))));
        }
        assert!(
            !web.bodies.contains(&find(Spot::multiverse("sandbox"))),
            "and no further than its ties go"
        );
        // And the words say so.
        let said = account(&chart, &grove(3, 4), origin).join(" ");
        assert!(
            said.contains("It is the 1st of 3 heavens under Home's light, the nearest the light, above Kenoma."),
            "{said}"
        );
        assert!(said.contains("binds Kenoma and Ledger too"), "{said}");
        assert!(said.contains("Its web"), "{said}");
    }

    /// A drag in edit mode means what dropping one thing on another means:
    /// an Archon moves to the heaven it is dropped on (or the heaven of what
    /// it is dropped on); two beings of one Archon are linked; two heavens are
    /// joined by a syzygy; anything else is nothing.
    #[test]
    fn gestures_move_link_and_join() {
        let chart = Chart::of(&grove(3, 4), true);
        let find = |spot: Spot| chart.find(&spot).unwrap();
        let aeon = |id: &str| find(Spot::at("home", Key::Universe(id.into())));
        let god = |id: &str| find(Spot::at("home", Key::God(id.into())));
        let being = |god: &str, id: u64| find(Spot::at("home", Key::Being(god.into(), id)));

        let (edit, said) = gesture(&chart, god("origin-0"), aeon("kenoma")).unwrap();
        assert!(matches!(edit, Edit::Place { .. }), "{said}");
        assert!(said.contains("Kenoma"));
        // Dropped on a seal in another heaven, it goes to that heaven.
        assert!(matches!(
            gesture(&chart, god("origin-0"), god("ledger-1")),
            Some((Edit::Place { aeon, .. }, _)) if aeon.key == Some(Key::Universe("ledger".into()))
        ));
        assert!(
            gesture(&chart, god("origin-0"), aeon("origin")).is_none(),
            "already there"
        );
        assert!(matches!(
            gesture(&chart, being("origin-0", 10), being("origin-0", 12)),
            Some((Edit::Link { .. }, _))
        ));
        assert!(
            gesture(&chart, being("origin-0", 10), being("kenoma-0", 10)).is_none(),
            "no link across Archons"
        );
        assert!(matches!(
            gesture(&chart, aeon("origin"), aeon("ledger")),
            Some((Edit::Bond { flows, .. }, _)) if flows == ["law", "memory"]
        ));
        assert!(gesture(&chart, being("origin-0", 10), aeon("ledger")).is_none());
        assert!(gesture(&chart, aeon("origin"), aeon("origin")).is_none());
    }

    #[test]
    fn the_eye_sees_what_it_is_pointed_at_and_finds_the_ground_back() {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0));
        let eye = Eye {
            target: V3::new(3.0, -5.0, 2.0),
            yaw: 0.7,
            pitch: 0.5,
            distance: 40.0,
            world: Tumble::LEVEL,
        };
        let view = View::new(rect, eye);
        let centre = view.see(eye.target).unwrap();
        assert!(centre.at.distance(rect.center()) < 1e-3);
        let up = view.see(eye.target + V3::new(0.0, 5.0, 0.0)).unwrap();
        assert!(up.at.y < rect.center().y, "up is up on the screen");
        let spot = V3::new(7.0, -5.0, -4.0);
        let back = view.ground(view.see(spot).unwrap().at, -5.0).unwrap();
        assert!((back - spot).length() < 1e-2, "{back:?}");
        let near = view
            .see(eye.target + view.unturn(V3::new(0.0, 0.0, -10.0)))
            .unwrap();
        assert!(near.scale > centre.scale, "nearer is bigger");
    }

    #[test]
    fn the_chart_is_the_same_every_time_and_fates_are_set_in_rims() {
        let grove = grove(3, 4);
        let (one, two) = (Chart::of(&grove, true), Chart::of(&grove, true));
        for (a, b) in one.bodies.iter().zip(&two.bodies) {
            assert_eq!(a.home, b.home);
        }
        // 2 Pleromas, 4 heavens, 3×3 + 1 Archons, 9 Powers, 36 Angels, and
        // the one Angel animated by a program.
        assert_eq!(one.bodies.len(), 2 + 4 + 10 + 9 + 36 + 1);
        let origin = &one.bodies[one
            .find(&Spot::at("home", Key::Universe("origin".into())))
            .unwrap()];
        assert_eq!(origin.fates.len(), 1);
        assert!(origin.busy);
    }

    fn framed(
        ctx: &egui::Context,
        heavens: &mut Heavens,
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
                    actions = heavens.ui(ui, ink, grove, Layers::default(), None, 740.0, false);
                });
            },
        );
        (actions, output)
    }

    fn frame(
        ctx: &egui::Context,
        heavens: &mut Heavens,
        grove: &Grove,
        events: Vec<egui::Event>,
        time: f64,
    ) -> (Vec<Action>, egui::FullOutput) {
        framed(ctx, heavens, grove, events, time, Ink::load())
    }

    /// Opening a heaven leaves the eye over it — the Studio selects what was
    /// opened and the camera flies there — and from there every other heaven
    /// on the screen still opens its own card when clicked, and its own Open
    /// opens it, again and again. (Stacked heavens show through each other's
    /// glass; the nearest glass used to win every click.)
    #[test]
    fn every_heaven_opens_again_from_over_another() {
        let grove = grove(3, 4);
        let ctx = egui::Context::default();
        crate::theme::install_theme(&ctx, Ink::load());
        crate::theme::install_fonts(&ctx);
        let mut heavens = Heavens::default();
        let mut selected: Option<Spot> = None;
        let mut t = 1.0;
        let step = |heavens: &mut Heavens,
                    events: Vec<egui::Event>,
                    t: &mut f64,
                    selected: &mut Option<Spot>| {
            *t += 0.05;
            let mut actions = Vec::new();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 780.0))),
                    time: Some(*t),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        actions = heavens.ui(
                            ui,
                            Ink::load(),
                            &grove,
                            Layers::default(),
                            selected.as_ref(),
                            740.0,
                            false,
                        );
                    });
                },
            );
            // What the Studio does with an Open: it becomes the selection.
            for action in &actions {
                if let Action::Open(spot) = action {
                    *selected = Some(spot.clone());
                }
            }
            (actions, output)
        };
        for _ in 0..60 {
            step(&mut heavens, vec![], &mut t, &mut selected);
        }
        let rect = heavens_rect(&ctx, &mut heavens, &grove, t);
        let names = ["origin", "kenoma", "ledger"];
        let mut opened = 0;
        for round in 0..2 {
            for name in names {
                let spot = Spot::at("home", Key::Universe(name.into()));
                for _ in 0..40 {
                    step(&mut heavens, vec![], &mut t, &mut selected);
                }
                let index = heavens.chart.find(&spot).unwrap();
                let Some(at) = View::new(rect, heavens.eye)
                    .see(heavens.chart.bodies[index].at)
                    .map(|seen| seen.at)
                    .filter(|at| rect.shrink(40.0).contains(*at))
                else {
                    continue;
                };
                step(
                    &mut heavens,
                    vec![egui::Event::PointerMoved(at)],
                    &mut t,
                    &mut selected,
                );
                step(&mut heavens, vec![press(at, true)], &mut t, &mut selected);
                step(&mut heavens, vec![press(at, false)], &mut t, &mut selected);
                let (_, output) = step(&mut heavens, vec![], &mut t, &mut selected);
                assert_eq!(
                    heavens.card.as_ref().and_then(|s| s.key.clone()),
                    spot.key,
                    "round {round}: a click on {name} opens its own card"
                );
                let open = texts(&output)
                    .into_iter()
                    .find(|(text, _)| text == "Open")
                    .map(|(_, at)| at)
                    .expect("the card offers Open");
                step(
                    &mut heavens,
                    vec![egui::Event::PointerMoved(open)],
                    &mut t,
                    &mut selected,
                );
                step(&mut heavens, vec![press(open, true)], &mut t, &mut selected);
                let (actions, _) = step(
                    &mut heavens,
                    vec![press(open, false)],
                    &mut t,
                    &mut selected,
                );
                assert_eq!(
                    actions,
                    vec![Action::Open(spot.clone())],
                    "round {round}: {name}"
                );
                opened += 1;
            }
        }
        assert!(
            opened >= 5,
            "most heavens were reachable on screen: {opened}"
        );
    }

    fn texts(output: &egui::FullOutput) -> Vec<(String, Pos2)> {
        fn walk(shape: &egui::Shape, into: &mut Vec<(String, Pos2)>) {
            match shape {
                egui::Shape::Text(t) => into.push((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()).center(),
                )),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, into)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut found);
        }
        found
    }

    fn press(at: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// The whole hand, headless: the heavens emanate, a click on a seal opens
    /// its card, Open asks the place to inspect it, PageDown descends to the
    /// next heaven, and Esc rises out of it.
    #[test]
    fn the_hand_opens_cards_descends_and_rises() {
        let grove = grove(3, 4);
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut heavens = Heavens::default();
        let mut t = 1.0;
        for _ in 0..60 {
            frame(&ctx, &mut heavens, &grove, vec![], t);
            t += 0.1;
        }
        let chart = Chart::of(&grove, true);
        let archon = chart
            .find(&Spot::at("home", Key::God("ledger-1".into())))
            .unwrap();
        let view = View::new(
            Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 780.0)).shrink(8.0),
            heavens.eye,
        );
        let _ = view;
        // Where the seal is painted, as the chart itself reports it.
        let (_, output) = frame(&ctx, &mut heavens, &grove, vec![], t);
        assert!(
            texts(&output).iter().any(|(text, _)| text == "Origin"),
            "a heaven is named"
        );
        let seal = {
            let rect = heavens_rect(&ctx, &mut heavens, &grove, t);
            let painted = heavens.chart.bodies[archon].at;
            View::new(rect, heavens.eye).see(painted).unwrap().at
        };
        t += 0.1;
        frame(
            &ctx,
            &mut heavens,
            &grove,
            vec![egui::Event::PointerMoved(seal)],
            t,
        );
        t += 0.1;
        frame(&ctx, &mut heavens, &grove, vec![press(seal, true)], t);
        t += 0.05;
        frame(&ctx, &mut heavens, &grove, vec![press(seal, false)], t);
        t += 0.05;
        let (_, output) = frame(&ctx, &mut heavens, &grove, vec![], t);
        assert_eq!(
            heavens.card.as_ref().and_then(|s| s.key.clone()),
            Some(Key::God("ledger-1".into())),
            "a click on a seal opens its card"
        );
        let open = texts(&output)
            .into_iter()
            .find(|(text, _)| text == "Open")
            .map(|(_, at)| at)
            .expect("the card offers Open");
        t += 0.1;
        frame(
            &ctx,
            &mut heavens,
            &grove,
            vec![egui::Event::PointerMoved(open)],
            t,
        );
        t += 0.1;
        frame(&ctx, &mut heavens, &grove, vec![press(open, true)], t);
        t += 0.05;
        let (actions, _) = frame(&ctx, &mut heavens, &grove, vec![press(open, false)], t);
        assert_eq!(
            actions,
            vec![Action::Open(Spot::at("home", Key::God("ledger-1".into())))]
        );

        // Descend: from Origin, PageDown is the heaven below it.
        heavens.card = Some(Spot::at("home", Key::Universe("origin".into())));
        heavens.engaged = true;
        let before = heavens.eye.distance;
        t += 0.1;
        frame(
            &ctx,
            &mut heavens,
            &grove,
            vec![key(egui::Key::PageDown)],
            t,
        );
        assert_eq!(
            heavens.card.as_ref().and_then(|s| s.key.clone()),
            Some(Key::Universe("kenoma".into()))
        );
        for _ in 0..50 {
            t += 0.05;
            frame(&ctx, &mut heavens, &grove, vec![], t);
        }
        assert!(heavens.eye.distance < before, "flew down to it");
        assert!(heavens.eye.pitch > 0.7, "and looks down onto it");
        t += 0.1;
        frame(&ctx, &mut heavens, &grove, vec![key(egui::Key::Escape)], t);
        assert_eq!(
            heavens.card,
            Some(Spot::multiverse("home")),
            "Esc rises out"
        );
    }

    fn drag(
        ctx: &egui::Context,
        heavens: &mut Heavens,
        grove: &Grove,
        button: egui::PointerButton,
        from: Pos2,
        by: Vec2,
        t: &mut f64,
    ) {
        drag_with(
            ctx,
            heavens,
            grove,
            button,
            egui::Modifiers::NONE,
            from,
            by,
            t,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn drag_with(
        ctx: &egui::Context,
        heavens: &mut Heavens,
        grove: &Grove,
        button: egui::PointerButton,
        modifiers: egui::Modifiers,
        from: Pos2,
        by: Vec2,
        t: &mut f64,
    ) {
        let press = |at: Pos2, pressed: bool| egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers,
        };
        let run = |heavens: &mut Heavens, events: Vec<egui::Event>, t: f64| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 780.0))),
                    time: Some(t),
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        heavens.ui(
                            ui,
                            Ink::load(),
                            grove,
                            Layers::default(),
                            None,
                            740.0,
                            false,
                        );
                    });
                },
            )
        };
        *t += 0.05;
        run(heavens, vec![egui::Event::PointerMoved(from)], *t);
        *t += 0.05;
        run(heavens, vec![press(from, true)], *t);
        for k in 1..=6 {
            *t += 0.016;
            let at = from + by * (k as f32 / 6.0);
            run(heavens, vec![egui::Event::PointerMoved(at)], *t);
        }
        *t += 0.016;
        run(heavens, vec![press(from + by, false)], *t);
    }

    /// Where a chart point is on the screen, as the chart was last painted.
    fn on_screen(heavens: &Heavens, rect: Rect, point: V3) -> Pos2 {
        View::new(rect, heavens.eye).see(point).unwrap().at
    }

    /// Dragging moves the camera. A plain drag looks around from where the
    /// eye stands: the eye does not move, and looking right sends what is in
    /// view to the left. Shift-drag slides the view, carrying what it took
    /// hold of exactly with the hand, far out or right in close. A right drag
    /// leaves the camera where it is and turns the world.
    #[test]
    fn dragging_looks_slides_and_turns_the_world() {
        let grove = grove(3, 4);
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut heavens = Heavens::default();
        let mut t = 1.0;
        for _ in 0..60 {
            t += 0.1;
            frame(&ctx, &mut heavens, &grove, vec![], t);
        }
        let rect = heavens_rect(&ctx, &mut heavens, &grove, t);
        let archon = heavens
            .chart
            .find(&Spot::at("home", Key::God("kenoma-1".into())))
            .unwrap();
        let seal = heavens.chart.bodies[archon].at;

        // A plain drag: the head turns, the eye stays.
        let stood = View::new(rect, heavens.eye).origin();
        let before = on_screen(&heavens, rect, seal);
        let empty = egui::pos2(rect.left() + 180.0, rect.bottom() - 120.0);
        drag(
            &ctx,
            &mut heavens,
            &grove,
            egui::PointerButton::Primary,
            empty,
            egui::vec2(90.0, 0.0),
            &mut t,
        );
        let after_origin = View::new(rect, heavens.eye).origin();
        assert!(
            (after_origin - stood).length() < 1e-2,
            "the eye stays where it stands"
        );
        let after = on_screen(&heavens, rect, seal);
        assert!(
            after.x < before.x - 5.0,
            "looking right sends the view left: {before:?} -> {after:?}"
        );
        for _ in 0..150 {
            t += 0.016;
            frame(&ctx, &mut heavens, &grove, vec![], t);
        }

        // Shift-drag slides, pixel for pixel with the hand.
        heavens.eye = Eye {
            target: seal,
            distance: 60.0,
            ..Eye::default()
        };
        heavens.flight = None;
        t += 0.016;
        frame(&ctx, &mut heavens, &grove, vec![], t);
        let carried = |heavens: &mut Heavens, t: &mut f64, by: Vec2| {
            let from = on_screen(heavens, rect, seal);
            let yaw = heavens.eye.yaw;
            drag_with(
                &ctx,
                heavens,
                &grove,
                egui::PointerButton::Primary,
                egui::Modifiers::SHIFT,
                from,
                by,
                t,
            );
            let landed = on_screen(heavens, rect, seal);
            assert_eq!(heavens.eye.yaw, yaw, "sliding does not turn");
            // egui keeps the first few pixels to tell a drag from a click.
            let went = landed - from;
            assert!(
                (went - by).length() < by.length() * 0.15,
                "the seal went {went:?} for a hand that went {by:?}"
            );
        };
        carried(&mut heavens, &mut t, egui::vec2(120.0, 0.0));
        for _ in 0..150 {
            t += 0.016;
            frame(&ctx, &mut heavens, &grove, vec![], t);
        }
        heavens.eye.pitch = 0.5;
        heavens.eye.distance = 1.3;
        let forward = View::new(rect, heavens.eye).unturn(V3::new(0.0, 0.0, 1.0));
        heavens.eye.target = seal - forward * 10.0;
        heavens.flight = None;
        t += 0.016;
        frame(&ctx, &mut heavens, &grove, vec![], t);
        carried(&mut heavens, &mut t, egui::vec2(0.0, 90.0));
        for _ in 0..150 {
            t += 0.016;
            frame(&ctx, &mut heavens, &grove, vec![], t);
        }

        // Back out, then turn the world with the right button.
        heavens.eye = Eye {
            target: seal,
            distance: 30.0,
            ..Eye::default()
        };
        t += 0.016;
        frame(&ctx, &mut heavens, &grove, vec![], t);
        let held = on_screen(&heavens, rect, seal);
        let before = heavens.eye;
        drag(
            &ctx,
            &mut heavens,
            &grove,
            egui::PointerButton::Secondary,
            held,
            egui::vec2(-160.0, -220.0),
            &mut t,
        );
        let after = heavens.eye;
        assert_ne!(after.yaw, before.yaw, "across turns round");
        assert_ne!(after.pitch, before.pitch, "up and down tilts");
        assert!(after.pitch.abs() <= 1.45, "and never over the top");
        assert_eq!(
            after.world,
            Tumble::LEVEL,
            "the heavens stay the right way up"
        );
        assert_eq!(after.distance, before.distance, "turning does not zoom");
    }

    /// The right hand turns the heavens round and tilts them, and nothing
    /// else: across is a turn about the vertical, up and down a tilt that
    /// stops before the pole — no roll, never upside down — and the point
    /// under the hand stays where it is on the screen.
    #[test]
    fn the_right_hand_turns_round_and_tilts_and_nothing_else() {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0));
        let point = V3::new(4.0, -2.0, 1.0);
        let mut heavens = Heavens {
            eye: Eye {
                target: point,
                distance: 40.0,
                ..Eye::default()
            },
            grasp: Some((point, 40.0)),
            ..Default::default()
        };
        let held = View::new(rect, heavens.eye).see(point).unwrap().at;

        let pitch = heavens.eye.pitch;
        heavens.turn_by(rect, egui::vec2(60.0, 0.0));
        assert_ne!(heavens.eye.yaw, Eye::default().yaw, "across turns round");
        assert_eq!(heavens.eye.pitch, pitch, "and does not tilt");

        let yaw = heavens.eye.yaw;
        heavens.turn_by(rect, egui::vec2(0.0, 40.0));
        assert_eq!(heavens.eye.yaw, yaw, "up and down does not turn round");
        assert!(heavens.eye.pitch > pitch, "it tilts");

        // Keep dragging down: the tilt stops short of the pole.
        for _ in 0..200 {
            heavens.turn_by(rect, egui::vec2(0.0, 40.0));
        }
        assert!(
            heavens.eye.pitch <= 1.45,
            "never over the top: {}",
            heavens.eye.pitch
        );
        for _ in 0..400 {
            heavens.turn_by(rect, egui::vec2(0.0, -40.0));
        }
        assert!(
            heavens.eye.pitch >= -1.45,
            "nor under: {}",
            heavens.eye.pitch
        );
        assert_eq!(
            heavens.eye.world,
            Tumble::LEVEL,
            "the heavens are never rolled"
        );

        let still = View::new(rect, heavens.eye).see(point).unwrap().at;
        assert!(
            still.distance(held) < 0.5,
            "the grasped point stays put: {held:?} -> {still:?}"
        );
    }

    /// A flight sets the world level again, gently.
    #[test]
    fn a_flight_sets_the_world_level() {
        let a = Tumble::LEVEL.turned(V3::new(1.0, 0.3, 0.0), 2.4, V3::new(3.0, 0.0, 0.0));
        let mut w = a;
        for _ in 0..400 {
            w = w.toward(Tumble::LEVEL, 0.05);
        }
        assert!(w.w.abs() > 0.999_9 && w.shift.length() < 1e-3, "{w:?}");
    }

    /// WASD flies the camera, but only once the map has been clicked: a
    /// hand merely passing over it takes nothing, and a press elsewhere
    /// gives the keys back.
    #[test]
    fn a_clicked_map_flies_on_wasd() {
        let grove = grove(3, 4);
        let ctx = crate::test_context();
        let mut heavens = Heavens::default();
        let mut t = 1.0;
        for _ in 0..40 {
            t += 0.016;
            frame(&ctx, &mut heavens, &grove, vec![], t);
        }
        heavens.flight = None;
        let rect = heavens_rect(&ctx, &mut heavens, &grove, t);
        let hold = |key: egui::Key, pressed: bool| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let fly = |heavens: &mut Heavens, key: egui::Key, t: &mut f64| {
            let before = heavens.eye;
            *t += 0.016;
            frame(&ctx, heavens, &grove, vec![hold(key, true)], *t);
            for _ in 0..30 {
                *t += 0.016;
                frame(&ctx, heavens, &grove, vec![], *t);
            }
            *t += 0.016;
            frame(&ctx, heavens, &grove, vec![hold(key, false)], *t);
            for _ in 0..60 {
                *t += 0.016;
                frame(&ctx, heavens, &grove, vec![], *t);
            }
            let view = View::new(rect, before);
            let moved = heavens.eye.target - before.target;
            let along = |d: V3| moved.x * d.x + moved.y * d.y + moved.z * d.z;
            (
                along(view.unturn(V3::new(0.0, 0.0, 1.0))),
                along(view.unturn(V3::new(1.0, 0.0, 0.0))),
                moved.y,
                moved.length(),
            )
        };
        // Hovering: nothing.
        let middle = rect.center();
        t += 0.016;
        frame(
            &ctx,
            &mut heavens,
            &grove,
            vec![egui::Event::PointerMoved(middle)],
            t,
        );
        let (_, _, _, moved) = fly(&mut heavens, egui::Key::W, &mut t);
        assert!(
            moved < 1e-3,
            "a hover does not take the keys: moved {moved}"
        );
        assert!(!heavens.engaged);
        // A click takes them.
        t += 0.016;
        frame(&ctx, &mut heavens, &grove, vec![press(middle, true)], t);
        t += 0.016;
        frame(&ctx, &mut heavens, &grove, vec![press(middle, false)], t);
        assert!(heavens.engaged, "a click on the map takes the keys");
        heavens.card = None;
        heavens.flight = None;
        let (forward, _, _, _) = fly(&mut heavens, egui::Key::W, &mut t);
        assert!(forward > 1.0, "W flies along the view: {forward}");
        let (_, right, _, _) = fly(&mut heavens, egui::Key::D, &mut t);
        assert!(right > 1.0, "D slides right: {right}");
        let (_, _, rise, _) = fly(&mut heavens, egui::Key::E, &mut t);
        assert!(rise > 1.0, "E rises: {rise}");
        assert_eq!(
            heavens.drift,
            V3::new(0.0, 0.0, 0.0),
            "and it comes to rest"
        );
        // A press outside gives them back.
        t += 0.016;
        frame(
            &ctx,
            &mut heavens,
            &grove,
            vec![press(
                egui::pos2(rect.right() + 50.0, rect.top() - 2.0),
                true,
            )],
            t,
        );
        assert!(!heavens.engaged, "a press elsewhere gives the keys back");
    }

    /// The rectangle the chart was last painted in, for tests that aim.
    fn heavens_rect(ctx: &egui::Context, heavens: &mut Heavens, grove: &Grove, t: f64) -> Rect {
        let mut rect = Rect::NOTHING;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 780.0))),
                time: Some(t),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    rect = Rect::from_min_size(
                        ui.cursor().min,
                        egui::vec2(ui.available_width(), 740.0),
                    );
                    heavens.ui(
                        ui,
                        Ink::load(),
                        grove,
                        Layers::default(),
                        None,
                        740.0,
                        false,
                    );
                });
            },
        );
        rect
    }

    #[test]
    fn a_large_pleroma_lays_out_and_paints_in_a_frame() {
        let grove = grove(60, 25);
        let ctx = egui::Context::default();
        let mut heavens = Heavens::default();
        frame(&ctx, &mut heavens, &grove, vec![], 1.0);
        let started = std::time::Instant::now();
        for n in 0..5 {
            frame(&ctx, &mut heavens, &grove, vec![], 2.0 + n as f64 * 0.016);
        }
        let each = started.elapsed() / 5;
        eprintln!("{} bodies: {each:?} a frame", heavens.painted);
        assert!(heavens.painted > 4000, "{}", heavens.painted);
        assert!(
            each < std::time::Duration::from_millis(if cfg!(debug_assertions) { 500 } else { 50 }),
            "{each:?} a frame"
        );
    }

    /// Renders the heavens to PNGs for a person to look at: set
    /// KAOS_SKY_SHOTS to a directory.
    #[test]
    fn shots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for light in [false, true] {
            shots_in(&dir, light);
        }
    }

    fn shots_in(dir: &std::path::Path, light: bool) {
        let ink = Ink::in_mode(light);
        let mode = if light { "light" } else { "dark" };
        let grove = grove(5, 7);
        let ctx = egui::Context::default();
        crate::theme::install_theme(&ctx, ink);
        crate::theme::install_fonts(&ctx);
        ctx.set_pixels_per_point(1.0);
        let mut heavens = Heavens::default();
        let mut atlas = Atlas::default();
        let mut t = 1.0;
        let mut shoot = |heavens: &mut Heavens, name: &str, t: f64, hand: Option<Pos2>| {
            let events = hand.map(egui::Event::PointerMoved).into_iter().collect();
            let (_, output) = framed(&ctx, heavens, &grove, events, t, ink);
            atlas.absorb(&output);
            if !name.is_empty() {
                rasterise(&ctx, output, ink, &atlas)
                    .save_png(dir.join(format!("{mode}-{name}.png")))
                    .unwrap();
            }
        };
        let mut run =
            |heavens: &mut Heavens, frames: usize, name: &str, t: &mut f64, hand: Option<Pos2>| {
                for _ in 0..frames {
                    *t += 0.05;
                    shoot(heavens, "", *t, hand);
                }
                *t += 0.05;
                shoot(heavens, name, *t, hand);
            };
        run(&mut heavens, 14, "01-emanating", &mut t, None);
        run(&mut heavens, 80, "02-whole", &mut t, None);
        // Hovering a being on a ladder: its account, before any click.
        let angel = heavens
            .chart
            .find(&Spot::at("home", Key::Being("kenoma-1".into(), 12)))
            .unwrap();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 780.0)).shrink(8.0);
        let hand = View::new(screen, heavens.eye)
            .see(heavens.chart.bodies[angel].at)
            .unwrap()
            .at;
        run(&mut heavens, 24, "02b-hover", &mut t, Some(hand));
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 780.0));
        let chart = Chart::of(&grove, true);
        for (name, spot) in [
            (
                "03-heaven",
                Spot::at("home", Key::Universe("origin".into())),
            ),
            ("04-ladder", Spot::at("home", Key::God("origin-0".into()))),
        ] {
            let index = chart.find(&spot).unwrap();
            heavens.card = Some(spot);
            heavens.flight = Some(Flight {
                eye: heavens.eye_for(&chart, index, rect),
                follow: Some(chart.bodies[index].spot.clone()),
            });
            run(&mut heavens, 60, name, &mut t, None);
        }
        heavens.card = None;
        heavens.legend = true;
        heavens.flight = Some(Flight {
            eye: Eye {
                pitch: 0.12,
                ..heavens.whole(&chart, rect)
            },
            follow: None,
        });
        run(&mut heavens, 60, "05-level-legend", &mut t, None);
        heavens.legend = false;
        // The editor: edit mode on, an Aeon's card open with its forms.
        heavens.editable = true;
        heavens.edit_on = true;
        heavens.card = Some(Spot::at("home", Key::Universe("kenoma".into())));
        heavens.flight = Some(Flight {
            eye: heavens.whole(&chart, rect),
            follow: None,
        });
        run(&mut heavens, 60, "07-editor", &mut t, None);
        // An animated Angel's card: its program, drawn as what it does.
        heavens.edit_on = false;
        heavens.card = Some(Spot::at("home", Key::Being("kenoma-0".into(), 90)));
        let triage = chart.find(heavens.card.as_ref().unwrap()).unwrap();
        heavens.flight = Some(Flight {
            eye: heavens.eye_for(&chart, triage, rect),
            follow: None,
        });
        run(&mut heavens, 60, "09-program", &mut t, None);
        heavens.edit_on = false;
        heavens.card = None;
        // Clicked into, flying: the focus hairline and the hint.
        heavens.engaged = true;
        run(&mut heavens, 4, "07b-focused", &mut t, None);
        heavens.engaged = false;
        // The world turned in the hand, the camera where it was.
        heavens.flight = None;
        heavens.framing = Some(chart.reach);
        for _ in 0..12 {
            heavens.turn_by(rect, egui::vec2(10.0, 14.0));
        }
        run(&mut heavens, 4, "08-world-turned", &mut t, None);
        heavens.full = true;
        heavens.tour = Some((0, 0.0));
        run(
            &mut heavens,
            (TOUR_REST as usize) * 20 + 50,
            "06-full-tour",
            &mut t,
            None,
        );
    }
}
