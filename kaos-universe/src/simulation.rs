//! The Cosmos: the multiverse as a living, four-dimensional simulation.
//!
//! Every universe is a galaxy, every God a star in it, every being a planet
//! around its God, every permanent being a planet with a moon that keeps watch,
//! every law a sigil turning around its galaxy, every bond a filament between
//! galaxies, and every recent fact a comet flying from its subject to its
//! object. Nothing in the picture is decoration: remove a law and its sigil
//! stops turning; a being starts work and its planet heats; a universe is
//! dissolved and its galaxy collapses.
//!
//! Positions live in four dimensions. The fourth, `w`, is where the structure
//! nobody drew lives: a being's `w` is how far its activity takes it out of the
//! plane of its God, and bonded universes are pulled together in `w` as well
//! as in space. The camera rotates through all six planes, so turning the view
//! through `w` is how you see which things are actually close.
//!
//! This module is pure: no window, no clock, no randomness beyond a hash of
//! each body's name. [`Sim::step`] with the same inputs gives the same
//! universe, which is what makes the view testable and a replay possible.

use std::collections::{BTreeMap, BTreeSet};

use crate::chronicle::Fact;
use crate::cosmos::Cosmos;
use crate::universes::Registry;

/// What a body stands for, and so how it moves and how it is drawn.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    Universe(String),
    God(String),
    Being(String, u64),
    Law(String, String),
}

impl Key {
    /// A stable number from the key, for hues and starting positions.
    #[must_use]
    pub fn seed(&self) -> u64 {
        let text = format!("{self:?}");
        text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    /// A hue in `[0, 1)`, shared by a universe and everything in it.
    #[must_use]
    pub fn hue(&self) -> f32 {
        (self.seed() % 3600) as f32 / 3600.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Galaxy,
    Star,
    Planet,
    Sigil,
}

/// One thing in the simulation.
#[derive(Clone, Debug)]
pub struct Body {
    pub key: Key,
    pub kind: Kind,
    pub label: String,
    pub detail: String,
    /// What it orbits. Galaxies orbit nothing.
    pub parent: Option<Key>,
    pub position: [f32; 4],
    pub velocity: [f32; 4],
    /// Radius of its orbit around its parent.
    pub orbit: f32,
    /// Where it is on that orbit, in radians.
    pub phase: f32,
    /// How big it is drawn — its household, its weight in memory.
    pub size: f32,
    /// How busy it is, `0..=1`. Rises when it works, cools when it does not.
    pub heat: f32,
    /// A being that keeps a vigil.
    pub awake: bool,
    /// The universe it belongs to, for colour.
    pub universe: String,
    /// Status text, for the card.
    pub status: String,
    /// Frames since it arrived: new things bloom in rather than pop.
    pub age: f32,
    /// Set when the thing it stands for no longer exists; it fades then goes.
    pub dying: f32,
}

/// A bond between universes, drawn as a filament.
#[derive(Clone, Debug, PartialEq)]
pub struct Filament {
    pub from: String,
    pub to: String,
    pub flows: Vec<String>,
}

/// A fact in flight.
#[derive(Clone, Debug)]
pub struct Comet {
    pub from: Key,
    pub to: Key,
    pub verb: String,
    /// `0..=1` along the path.
    pub progress: f32,
    pub at: u64,
}

/// A peer link between two beings of one God.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tie {
    pub a: Key,
    pub b: Key,
}

/// The whole simulated multiverse.
#[derive(Default)]
pub struct Sim {
    pub bodies: BTreeMap<Key, Body>,
    pub filaments: Vec<Filament>,
    pub ties: Vec<Tie>,
    pub comets: Vec<Comet>,
    /// Simulated seconds.
    pub time: f32,
    /// The newest fact already turned into a comet.
    pub seen_fact: u64,
    /// Activity across everything: the sum of heat, decayed. A HUD number.
    pub entropy: f32,
}

/// What the simulation is built from: the state of the multiverse, and the
/// facts recent enough to still be flying.
pub struct Scene<'a> {
    pub registry: &'a Registry,
    pub cosmos: &'a Cosmos,
    pub facts: &'a [Fact],
}

fn unit(seed: u64, salt: u64) -> f32 {
    let mixed =
        (seed ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    ((mixed >> 11) % 10_000) as f32 / 10_000.0
}

impl Sim {
    /// Bring the simulation in line with the multiverse, keeping everything
    /// that still exists exactly where it is. Arrivals bloom; departures fade.
    pub fn sync(&mut self, scene: &Scene) {
        let mut alive: BTreeSet<Key> = BTreeSet::new();
        let universes = scene.registry.all();
        let count = universes.len().max(1) as f32;
        for (index, universe) in universes.iter().enumerate() {
            let key = Key::Universe(universe.id.clone());
            alive.insert(key.clone());
            let gods = scene.cosmos.in_universe(universe);
            let laws = crate::law::read(universe);
            // Galaxies start on a wide ring, spread through w by their seed.
            let angle = index as f32 / count * std::f32::consts::TAU;
            let seed = key.seed();
            let ring = 520.0 + 90.0 * count.sqrt();
            let start = [
                angle.cos() * ring,
                angle.sin() * ring,
                (unit(seed, 1) - 0.5) * 260.0,
                (unit(seed, 2) - 0.5) * 320.0,
            ];
            self.upsert(Body {
                key: key.clone(),
                kind: Kind::Galaxy,
                label: universe.name.clone(),
                detail: format!("{} God(s) · {} law(s)", gods.len(), laws.len()),
                parent: None,
                position: start,
                velocity: [0.0; 4],
                orbit: 0.0,
                phase: 0.0,
                size: 60.0 + 14.0 * (gods.len() as f32).sqrt() * 3.0,
                heat: 0.0,
                awake: false,
                universe: universe.id.clone(),
                status: universe.id.clone(),
                age: 0.0,
                dying: 0.0,
            });
            for (n, law) in laws.iter().enumerate() {
                let law_key = Key::Law(universe.id.clone(), law.name.clone());
                alive.insert(law_key.clone());
                self.upsert(Body {
                    key: law_key.clone(),
                    kind: Kind::Sigil,
                    label: law.name.clone(),
                    detail: law.text.clone(),
                    parent: Some(key.clone()),
                    position: start,
                    velocity: [0.0; 4],
                    orbit: 150.0 + 18.0 * n as f32,
                    phase: unit(law_key.seed(), 3) * std::f32::consts::TAU,
                    size: 9.0,
                    heat: 0.0,
                    awake: false,
                    universe: universe.id.clone(),
                    status: if law.god.is_empty() {
                        "law of the universe".into()
                    } else {
                        format!("law of God {}", law.god)
                    },
                    age: 0.0,
                    dying: 0.0,
                });
            }
            for (n, god) in gods.iter().enumerate() {
                let god_key = Key::God(god.id.clone());
                alive.insert(god_key.clone());
                let active = god.active() as f32;
                self.upsert(Body {
                    key: god_key.clone(),
                    kind: Kind::Star,
                    label: god.name.clone(),
                    detail: format!(
                        "{} being(s) · {} working · {}",
                        god.beings.len(),
                        god.active(),
                        if god.open { "open" } else { "closed" }
                    ),
                    parent: Some(key.clone()),
                    position: start,
                    velocity: [0.0; 4],
                    orbit: 70.0 + 46.0 * n as f32,
                    phase: unit(god_key.seed(), 4) * std::f32::consts::TAU,
                    size: 16.0 + 3.0 * (god.beings.len() as f32).sqrt() * 2.0,
                    heat: (active / god.beings.len().max(1) as f32).min(1.0),
                    awake: !god.vigilant().is_empty(),
                    universe: universe.id.clone(),
                    status: if god.open {
                        "open".into()
                    } else {
                        "closed".into()
                    },
                    age: 0.0,
                    dying: 0.0,
                });
                for being in god.beings.iter().filter(|being| being.id != 0) {
                    let being_key = Key::Being(god.id.clone(), being.id);
                    alive.insert(being_key.clone());
                    let lord = being
                        .manager
                        .filter(|id| *id != 0)
                        .map_or_else(|| god_key.clone(), |id| Key::Being(god.id.clone(), id));
                    let depth = if lord == god_key { 0.0 } else { 1.0 };
                    self.upsert(Body {
                        key: being_key.clone(),
                        kind: Kind::Planet,
                        label: being.name.clone(),
                        detail: shorten(&being.task, 120),
                        parent: Some(lord),
                        position: start,
                        velocity: [0.0; 4],
                        orbit: 26.0 + 9.0 * ((being.id % 5) as f32) - depth * 8.0,
                        phase: unit(being_key.seed(), 5) * std::f32::consts::TAU,
                        size: if being.role == "manager" { 7.5 } else { 5.0 },
                        heat: if being.busy() { 1.0 } else { 0.0 },
                        awake: being.vigil.is_some(),
                        universe: universe.id.clone(),
                        status: being.status.clone(),
                        age: 0.0,
                        dying: 0.0,
                    });
                }
            }
        }
        for body in self.bodies.values_mut() {
            if !alive.contains(&body.key) && body.dying == 0.0 {
                body.dying = 0.001;
            }
            if alive.contains(&body.key) {
                body.dying = 0.0;
            }
        }
        self.filaments = universes
            .iter()
            .flat_map(|universe| {
                scene
                    .registry
                    .bonds_from(&universe.id)
                    .into_iter()
                    .map(|(to, flows)| Filament {
                        from: universe.id.clone(),
                        to,
                        flows: flows.iter().map(|flow| flow.label().to_string()).collect(),
                    })
            })
            .collect();
        self.ties = scene
            .cosmos
            .gods
            .iter()
            .flat_map(|god| {
                god.links.iter().map(|(a, b)| Tie {
                    a: Key::Being(god.id.clone(), *a),
                    b: Key::Being(god.id.clone(), *b),
                })
            })
            .collect();
        self.launch_comets(scene);
    }

    /// Insert a body, or refresh what it says while keeping where it is.
    fn upsert(&mut self, fresh: Body) {
        match self.bodies.get_mut(&fresh.key) {
            Some(body) => {
                body.label = fresh.label;
                body.detail = fresh.detail;
                body.parent = fresh.parent;
                body.orbit = fresh.orbit;
                body.size = fresh.size;
                // Heat is a target the body eases toward, so a turn starting
                // warms a planet over a second rather than flashing it.
                body.heat = body.heat.max(fresh.heat * 0.999);
                body.awake = fresh.awake;
                body.universe = fresh.universe;
                body.status = fresh.status;
                if fresh.heat > 0.5 {
                    body.heat = 1.0;
                }
            }
            None => {
                self.bodies.insert(fresh.key.clone(), fresh);
            }
        }
    }

    /// Recent facts become comets from their subject to their object, when
    /// both are things the simulation can see.
    fn launch_comets(&mut self, scene: &Scene) {
        let names: BTreeMap<String, Key> = self
            .bodies
            .values()
            .filter(|body| body.dying == 0.0)
            .map(|body| (body.label.to_lowercase(), body.key.clone()))
            .collect();
        let find = |name: &str| -> Option<Key> {
            let lowered = name.to_lowercase();
            names.get(&lowered).cloned().or_else(|| {
                // A universe id, a God id, or a law name all count.
                self.bodies
                    .keys()
                    .find(|key| match key {
                        Key::Universe(id) | Key::God(id) => *id == lowered,
                        Key::Law(_, law) => law.to_lowercase() == lowered,
                        Key::Being(..) => false,
                    })
                    .cloned()
            })
        };
        let mut newest = self.seen_fact;
        let mut launched = Vec::new();
        for fact in scene.facts.iter().filter(|fact| fact.at > self.seen_fact) {
            newest = newest.max(fact.at);
            let (Some(from), Some(to)) = (find(&fact.subject), find(&fact.object)) else {
                continue;
            };
            if from == to {
                continue;
            }
            launched.push(Comet {
                from,
                to,
                verb: fact.verb.clone(),
                progress: 0.0,
                at: fact.at,
            });
        }
        // The first sync would launch the whole history at once; only the
        // latest few are still in flight when the view opens.
        if self.seen_fact == 0 && launched.len() > 12 {
            launched.drain(..launched.len() - 12);
        }
        self.comets.extend(launched);
        self.seen_fact = newest;
    }

    /// Advance the simulation by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        self.time += dt;
        self.drift_galaxies(dt);
        // Orbits resolve parents before children: galaxies, then stars and
        // sigils, then planets around stars, then planets around planets.
        let order: Vec<Key> = {
            let mut keys: Vec<(u8, Key)> = self
                .bodies
                .values()
                .map(|body| {
                    let rank = match (&body.kind, &body.parent) {
                        (Kind::Galaxy, _) => 0,
                        (Kind::Star | Kind::Sigil, _) => 1,
                        (Kind::Planet, Some(Key::God(_))) => 2,
                        _ => 3,
                    };
                    (rank, body.key.clone())
                })
                .collect();
            keys.sort();
            keys.into_iter().map(|(_, key)| key).collect()
        };
        for key in order {
            let Some(body) = self.bodies.get(&key) else {
                continue;
            };
            let Some(parent) = body.parent.clone() else {
                continue;
            };
            let Some(centre) = self.bodies.get(&parent).map(|p| p.position) else {
                continue;
            };
            let body = self.bodies.get_mut(&key).expect("present above");
            // Kepler-ish: nearer orbits turn faster. Hot bodies spin faster
            // still, so work is visible as motion before anyone reads a label.
            let speed = (60.0 / body.orbit.max(8.0)).sqrt() * (0.35 + 0.9 * body.heat);
            let speed = if body.kind == Kind::Sigil {
                speed * 0.4
            } else {
                speed
            };
            body.phase = (body.phase + speed * dt) % std::f32::consts::TAU;
            // Activity lifts a body out of its God's plane through w.
            let lift = body.heat * 38.0 * (self.time * 0.8 + unit(key.seed(), 7) * 6.0).sin();
            let mut position = orbit_at(&key, centre, body.orbit, body.phase);
            position[3] += lift;
            body.position = position;
            body.heat = (body.heat - dt * 0.12).max(0.0);
            body.age = (body.age + dt).min(10.0);
            if body.dying > 0.0 {
                body.dying += dt;
            }
        }
        for body in self
            .bodies
            .values_mut()
            .filter(|body| body.parent.is_none())
        {
            body.age = (body.age + dt).min(10.0);
            if body.dying > 0.0 {
                body.dying += dt;
            }
        }
        self.bodies.retain(|_, body| body.dying < 1.5);
        for comet in &mut self.comets {
            comet.progress += dt * 0.35;
        }
        let bodies = &self.bodies;
        self.comets.retain(|comet| {
            comet.progress < 1.0
                && bodies.contains_key(&comet.from)
                && bodies.contains_key(&comet.to)
        });
        let heat: f32 = self.bodies.values().map(|body| body.heat).sum();
        self.entropy = self.entropy * (1.0 - dt * 0.5) + heat * dt * 0.5;
    }

    /// Galaxies are free bodies: they repel each other, are held loosely to
    /// the centre, and bonded pairs are springs — so a connected multiverse
    /// visibly draws together, in space and in w.
    fn drift_galaxies(&mut self, dt: f32) {
        let galaxies: Vec<(Key, [f32; 4])> = self
            .bodies
            .values()
            .filter(|body| body.kind == Kind::Galaxy)
            .map(|body| (body.key.clone(), body.position))
            .collect();
        let mut forces: BTreeMap<Key, [f32; 4]> = BTreeMap::new();
        for (key, position) in &galaxies {
            let mut force = [0.0_f32; 4];
            for axis in 0..4 {
                force[axis] -= position[axis] * 0.02;
            }
            for (other, there) in &galaxies {
                if other == key {
                    continue;
                }
                let delta: [f32; 4] = std::array::from_fn(|axis| position[axis] - there[axis]);
                let distance = delta.iter().map(|d| d * d).sum::<f32>().sqrt().max(40.0);
                let push = 90_000.0 / (distance * distance);
                for axis in 0..4 {
                    force[axis] += delta[axis] / distance * push;
                }
            }
            forces.insert(key.clone(), force);
        }
        for filament in &self.filaments {
            let a = Key::Universe(filament.from.clone());
            let b = Key::Universe(filament.to.clone());
            let (Some(pa), Some(pb)) = (
                self.bodies.get(&a).map(|body| body.position),
                self.bodies.get(&b).map(|body| body.position),
            ) else {
                continue;
            };
            let delta: [f32; 4] = std::array::from_fn(|axis| pb[axis] - pa[axis]);
            let distance = delta.iter().map(|d| d * d).sum::<f32>().sqrt().max(1.0);
            let pull = (distance - 420.0) * 0.03 * filament.flows.len() as f32;
            for axis in 0..4 {
                let component = delta[axis] / distance * pull;
                if let Some(force) = forces.get_mut(&a) {
                    force[axis] += component;
                }
                if let Some(force) = forces.get_mut(&b) {
                    force[axis] -= component;
                }
            }
        }
        for (key, force) in forces {
            if let Some(body) = self.bodies.get_mut(&key) {
                for (axis, component) in force.iter().enumerate() {
                    body.velocity[axis] = (body.velocity[axis] + component * dt) * (1.0 - dt * 1.6);
                    body.position[axis] += body.velocity[axis] * dt;
                }
            }
        }
    }

    /// A point on a body's orbit at `angle`, around where its parent is now —
    /// the path it actually travels, for drawing. The renderer and [`Sim::step`]
    /// share `orbit_at`, so a drawn orbit cannot disagree with the motion.
    #[must_use]
    pub fn orbit_point(&self, key: &Key, angle: f32) -> Option<[f32; 4]> {
        let body = self.bodies.get(key)?;
        let centre = self.bodies.get(body.parent.as_ref()?)?.position;
        Some(orbit_at(key, centre, body.orbit, angle))
    }

    /// Warm a body right now — a gesture landed on it, or a fact named it.
    pub fn kindle(&mut self, key: &Key) {
        if let Some(body) = self.bodies.get_mut(key) {
            body.heat = 1.0;
        }
    }

    /// Where a comet is, in 4D.
    #[must_use]
    pub fn comet_position(&self, comet: &Comet) -> Option<[f32; 4]> {
        let from = self.bodies.get(&comet.from)?.position;
        let to = self.bodies.get(&comet.to)?.position;
        let t = comet.progress;
        // An arc, bowed through w, so a comet between neighbours still reads.
        let bow = (t * std::f32::consts::PI).sin() * 60.0;
        Some([
            from[0] + (to[0] - from[0]) * t,
            from[1] + (to[1] - from[1]) * t - bow,
            from[2] + (to[2] - from[2]) * t,
            from[3] + (to[3] - from[3]) * t + bow,
        ])
    }
}

/// Where on its tilted orbit a body is at `angle`. Each body's orbital plane
/// is tilted by its own seed, so a household is a sphere of paths rather than
/// a flat disc — and every caller that needs the path uses this one function.
fn orbit_at(key: &Key, centre: [f32; 4], radius: f32, angle: f32) -> [f32; 4] {
    let tilt = unit(key.seed(), 6) * 0.9 - 0.45;
    let (sin, cos) = angle.sin_cos();
    [
        centre[0] + cos * radius,
        centre[1] + sin * radius * tilt.cos(),
        centre[2] + sin * radius * tilt.sin(),
        centre[3],
    ]
}

/// A camera through four dimensions: rotations in all six planes, then a
/// perspective in w (4D to 3D) and in z (3D to 2D).
#[derive(Clone, Copy, Debug)]
pub struct Lens {
    /// Rotation in xz — left and right.
    pub yaw: f32,
    /// Rotation in yz — up and down.
    pub pitch: f32,
    /// Rotation in xw — through the fourth dimension.
    pub turn: f32,
    /// Rotation in yw.
    pub fold: f32,
    pub zoom: f32,
    pub pan: [f32; 2],
    /// Where the camera looks.
    pub focus: [f32; 4],
}

impl Default for Lens {
    fn default() -> Self {
        Self {
            yaw: 0.35,
            pitch: -0.55,
            turn: 0.0,
            fold: 0.0,
            zoom: 0.55,
            pan: [0.0, 0.0],
            focus: [0.0; 4],
        }
    }
}

/// A projected point: screen offset from centre, depth for sorting, and a
/// scale for size and brightness.
#[derive(Clone, Copy, Debug)]
pub struct Projected {
    pub x: f32,
    pub y: f32,
    pub depth: f32,
    pub scale: f32,
}

impl Lens {
    /// Project a 4D position to the screen.
    #[must_use]
    pub fn project(&self, position: [f32; 4]) -> Projected {
        let [mut x, mut y, mut z, mut w] = [
            position[0] - self.focus[0],
            position[1] - self.focus[1],
            position[2] - self.focus[2],
            position[3] - self.focus[3],
        ];
        // xw and yw first: the fourth dimension folds into space.
        let (s, c) = self.turn.sin_cos();
        (x, w) = (x * c - w * s, x * s + w * c);
        let (s, c) = self.fold.sin_cos();
        (y, w) = (y * c - w * s, y * s + w * c);
        // Then the ordinary camera.
        let (s, c) = self.yaw.sin_cos();
        (x, z) = (x * c - z * s, x * s + z * c);
        let (s, c) = self.pitch.sin_cos();
        (y, z) = (y * c - z * s, y * s + z * c);
        // w perspective: things further along w are smaller and dimmer.
        let wscale = 900.0 / (900.0 + w).max(120.0);
        let zscale = 1600.0 / (1600.0 + z * wscale).max(160.0);
        let scale = wscale * zscale * self.zoom;
        Projected {
            x: x * scale + self.pan[0],
            y: y * scale + self.pan[1],
            depth: z + w * 0.35,
            scale,
        }
    }
}

fn shorten(text: &str, width: usize) -> String {
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    if line.chars().count() > width {
        format!("{}…", line.chars().take(width - 1).collect::<String>())
    } else {
        line.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn world(root: &std::path::Path) -> (Registry, Cosmos) {
        let store = root.join("store");
        let god = store.join("a1b2");
        std::fs::create_dir_all(&god).unwrap();
        // Running turns carry a live pid, as a host records them.
        let pid = std::process::id();
        std::fs::write(
            god.join("workspace.json"),
            json!({"version":1,"cwd":"/tmp","agents":[
                {"id":0,"name":"Ledger","role":"manager","manager":null,"status":"running","runtime_pid":pid,"task":"","queue":[]},
                {"id":1,"name":"Maker","role":"worker","manager":0,"status":"running","runtime_pid":pid,"task":"build","queue":[]},
                {"id":2,"name":"Critic","role":"worker","manager":0,"status":"idle","task":"break","queue":[],
                 "vigil":{"every":900,"charge":"watch","last":0}}],
                "network":{"links":[[1,2]]}}).to_string(),
        )
        .unwrap();
        let mut registry = Registry::open_in(&root.join(".universe")).unwrap();
        let a = registry.create("books", "Books").unwrap();
        let b = registry.create("wilds", "Wilds").unwrap();
        registry.place("a1b2", &a).unwrap();
        crate::law::decree(&a, &crate::Law::new("tested", "Ship tests.", &a.id)).unwrap();
        registry
            .bond(&a, &b, &crate::universes::Flow::parse_set("all").unwrap())
            .unwrap();
        let cosmos = Cosmos::read_in(&store, &registry);
        (registry, cosmos)
    }

    #[test]
    fn the_multiverse_becomes_galaxies_stars_planets_sigils_and_filaments() {
        let root = std::env::temp_dir().join(format!("kaos-sim-{}", crate::stamp()));
        let (registry, cosmos) = world(&root);
        let facts = vec![crate::Fact::new("books", "Maker", "charged", "Critic", "")];
        let mut sim = Sim::default();
        sim.sync(&Scene {
            registry: &registry,
            cosmos: &cosmos,
            facts: &facts,
        });

        let count = |kind| sim.bodies.values().filter(|body| body.kind == kind).count();
        assert_eq!(count(Kind::Galaxy), 3, "origin, books, wilds");
        assert_eq!(count(Kind::Star), 1);
        assert_eq!(count(Kind::Planet), 2);
        assert_eq!(count(Kind::Sigil), 1);
        assert_eq!(sim.filaments.len(), 1);
        assert_eq!(sim.ties.len(), 1);
        assert_eq!(
            sim.comets.len(),
            1,
            "a fact between two visible things flies"
        );
        let critic = &sim.bodies[&Key::Being("a1b2".into(), 2)];
        assert!(critic.awake, "a vigil is visible");
        assert!(
            sim.bodies[&Key::Being("a1b2".into(), 1)].heat > 0.9,
            "work is visible"
        );

        // Stepping moves things, deterministically, and keeps orbits bounded.
        let mut twin = Sim::default();
        twin.sync(&Scene {
            registry: &registry,
            cosmos: &cosmos,
            facts: &facts,
        });
        for _ in 0..600 {
            sim.step(1.0 / 60.0);
            twin.step(1.0 / 60.0);
        }
        for (key, body) in &sim.bodies {
            assert_eq!(
                body.position, twin.bodies[key].position,
                "{key:?} is deterministic"
            );
            assert!(body
                .position
                .iter()
                .all(|axis| axis.is_finite() && axis.abs() < 5000.0));
        }
        let star = sim.bodies[&Key::God("a1b2".into())].position;
        let planet = sim.bodies[&Key::Being("a1b2".into(), 1)].position;
        let distance = (0..3)
            .map(|axis| (star[axis] - planet[axis]).powi(2))
            .sum::<f32>()
            .sqrt();
        assert!(distance < 80.0, "a planet stays with its star: {distance}");

        // The drawn orbit is the travelled path: a body with no heat (no w
        // lift) sits exactly on its orbit at its own phase.
        let god = Key::God("a1b2".into());
        let phase = sim.bodies[&god].phase;
        let heat = sim.bodies[&god].heat;
        let drawn = sim.orbit_point(&god, phase).unwrap();
        let actual = sim.bodies[&god].position;
        if heat == 0.0 {
            for axis in 0..4 {
                assert!(
                    (drawn[axis] - actual[axis]).abs() < 30.0,
                    "axis {axis}: {drawn:?} vs {actual:?}"
                );
            }
        }
        for axis in 0..3 {
            assert!(
                (drawn[axis] - actual[axis]).abs() < 30.0,
                "the orbit line passes through the star: {drawn:?} vs {actual:?}"
            );
        }

        // Syncing again keeps positions; a removed universe fades out.
        let before = sim.bodies[&Key::God("a1b2".into())].position;
        sim.sync(&Scene {
            registry: &registry,
            cosmos: &cosmos,
            facts: &facts,
        });
        assert_eq!(sim.bodies[&Key::God("a1b2".into())].position, before);
        assert_eq!(
            sim.comets.len(),
            0,
            "a fact already seen does not fly twice"
        );
        let mut registry = registry;
        let wilds = registry.resolve("wilds").unwrap();
        registry.delete(&wilds).unwrap();
        sim.sync(&Scene {
            registry: &registry,
            cosmos: &cosmos,
            facts: &facts,
        });
        assert!(sim.bodies[&Key::Universe("wilds".into())].dying > 0.0);
        for _ in 0..120 {
            sim.step(1.0 / 60.0);
        }
        assert!(
            !sim.bodies.contains_key(&Key::Universe("wilds".into())),
            "dissolved galaxies collapse"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_lens_turns_through_the_fourth_dimension() {
        let lens = Lens {
            yaw: 0.0,
            pitch: 0.0,
            zoom: 1.0,
            ..Lens::default()
        };
        let near = lens.project([100.0, 0.0, 0.0, 0.0]);
        let far = lens.project([100.0, 0.0, 0.0, 600.0]);
        assert!(far.scale < near.scale, "further along w is smaller");
        let turned = Lens {
            turn: std::f32::consts::FRAC_PI_2,
            ..lens
        }
        .project([100.0, 0.0, 0.0, 0.0]);
        assert!(
            turned.x.abs() < 1.0,
            "a quarter turn in xw moves x into w: {turned:?}"
        );
        assert!(Key::Universe("a".into()).hue() != Key::Universe("b".into()).hue());
    }
}
