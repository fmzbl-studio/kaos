//! The whole view: every running multiverse as one 2D picture, with
//! everything that ties it together drawn on top.
//!
//! The geometry is room. A body is given as much of the picture across as it
//! has leaves under it, and its children divide that share between them — so
//! two siblings can never land on each other, however lopsided the household
//! is. Seen from the side that share is a width and a generation is a level;
//! seen end-on it is a wedge and a generation is a ring further out. Two ways
//! of looking at one rule. What is left of φ is the taper: a limb is the
//! golden section of the limb it grew from, and each multiverse's tunnel is
//! turned from the last by the golden angle.
//!
//! It is not only a shape. The bonds between universes, the peer links between
//! beings and the facts in flight between them are drawn over the tree, so the
//! picture answers *what is talking to what* as well as *what is under what*.
//! Clicking a body opens a floating card: what it is, what is in it, and the
//! ways in — open it, dive into it as the new root, or fly the sky to it.
//!
//! It reads nothing and changes nothing itself: every gesture leaves as an
//! [`Action`] for the place to carry out.

use eframe::egui;
use kaos_universe::simulation::Key;

// Declared here rather than beside the other pictures so it can be added
// without touching the studio; it lives at `multiverse/holo.rs`.
#[path = "holo.rs"]
mod holo;

use crate::theme::Ink;

/// 1/φ, the long part of a golden section.
const GOLDEN: f32 = 0.618_034;
/// The angle between seeds on a sunflower head, in radians.
const GOLDEN_ANGLE: f32 = 2.399_963;
/// How far apart two neighbouring bodies are allowed to sit, at rest. Nothing
/// in the picture is laid out tighter than this — a crowd is given room and
/// left to be panned across, never folded on top of itself.
const NEAREST: f32 = 40.0;
/// The complete picture sits inside this fraction of the viewport when fitted.
/// The pixel floor keeps a useful gutter in compact dock panels too.
const FIT_MARGIN: f32 = 0.09;
const FIT_MARGIN_MIN: f32 = 28.0;
/// Large groves need to travel considerably further out than the old 0.25
/// floor allowed before their outermost bodies can enter the frame.
const MIN_ZOOM: f32 = 0.02;
const MAX_ZOOM: f32 = 6.0;
/// How many generations are drawn. Past this a branch is not walked at all,
/// so a household that reports to itself cannot grow bodies without end.
const DEEPEST: usize = 6;

/// Where a body is, across every multiverse: which multiverse it belongs to,
/// and what it is inside that multiverse. A multiverse's own trunk has no key.
#[derive(Clone, Eq, Debug)]
pub(crate) struct Spot {
    pub(crate) multiverse: String,
    pub(crate) key: Option<Key>,
    /// The two names above, hashed once when the body is made.
    ///
    /// A frame looks a spot up for every body in the picture, and a spot is
    /// two strings: hashing them sixty times a second, for every agent of
    /// every God, cost more than drawing them. The grove is built on the
    /// reader's thread, so the hashing is done there, once per body, and a
    /// frame compares numbers.
    tag: u64,
}

impl Spot {
    pub(crate) fn multiverse(id: impl Into<String>) -> Self {
        Self::new(id.into(), None)
    }

    pub(crate) fn at(multiverse: &str, key: Key) -> Self {
        Self::new(multiverse.to_string(), Some(key))
    }

    fn new(multiverse: String, key: Option<Key>) -> Self {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        multiverse.hash(&mut hasher);
        key.hash(&mut hasher);
        let tag = hasher.finish();
        Self {
            multiverse,
            key,
            tag,
        }
    }
}

/// Equal spots carry equal tags, so the number settles every mismatch and the
/// names only ever answer for the few that actually match.
impl PartialEq for Spot {
    fn eq(&self, other: &Self) -> bool {
        self.tag == other.tag && self.multiverse == other.multiverse && self.key == other.key
    }
}

impl std::hash::Hash for Spot {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.tag.hash(state);
    }
}

/// What the picture asks the place to do.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Action {
    /// Walk the chain to it and inspect it.
    Open(Spot),
    /// Inspect and control an item without leaving the Map.
    Inspect(Spot, super::Inspector),
    /// Make it the root of the picture.
    Dive(Spot),
    /// Back up one root.
    Surface,
    /// Enter another multiverse.
    Enter(String),
    /// A change to the Pleroma, asked for on the map in edit mode. The place
    /// turns it into a rite, so it is the same typed change a ritual makes.
    Edit(Edit),
}

/// One change the map's editor can ask for. Every field is what the person
/// typed or pointed at; nothing here is checked until the place turns it into
/// a rite.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Edit {
    /// A new Aeon in the open Pleroma.
    CreateAeon {
        name: String,
    },
    /// A new Archon enthroned on a heaven, woken with an objective.
    FoundArchon {
        aeon: Spot,
        name: String,
        objective: String,
    },
    /// A Fate decreed (or replaced) on a heaven.
    Decree {
        aeon: Spot,
        name: String,
        text: String,
    },
    /// A Fate repealed.
    Repeal {
        aeon: Spot,
        name: String,
    },
    /// A syzygy from one heaven to another, with what flows across it.
    Bond {
        from: Spot,
        to: Spot,
        flows: Vec<String>,
    },
    /// A syzygy cut.
    Unbond {
        from: Spot,
        to: Spot,
    },
    /// An Archon moved to another heaven.
    Place {
        archon: Spot,
        aeon: Spot,
    },
    /// A new being under an Archon or under a Power: a Power if `manager`.
    Invoke {
        parent: Spot,
        name: String,
        task: String,
        manager: bool,
    },
    /// A message to a being (or to an Archon, its top being).
    Charge {
        being: Spot,
        message: String,
    },
    /// The model a being (or an Archon) thinks with.
    Attune {
        being: Spot,
        model: String,
    },
    /// A being set to watch: woken every `every` seconds with `vigil`.
    Watch {
        being: Spot,
        every: u64,
        vigil: String,
    },
    /// A being's watch released.
    Release {
        being: Spot,
    },
    /// Two beings of one Archon allowed to talk directly.
    Link {
        a: Spot,
        b: Spot,
    },
    /// A being and its branch stopped, or started again.
    Stop {
        being: Spot,
    },
    Resume {
        being: Spot,
    },
    /// A being erased with its branch; an Archon unmade; a heaven dissolved.
    Erase {
        being: Spot,
        label: String,
    },
    Unmake {
        archon: Spot,
        label: String,
    },
    Dissolve {
        aeon: Spot,
    },
    /// A word to every Archon of a heaven.
    Proclaim {
        aeon: Spot,
        text: String,
    },
    /// A fact written into a heaven's gnosis.
    Remember {
        aeon: Spot,
        text: String,
    },
    /// Hint shots for a heaven's beings, or none.
    Grant {
        aeon: Spot,
        shots: usize,
        every: usize,
    },
    Withhold {
        aeon: Spot,
    },
}

/// How the same chain is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Mode {
    /// As the cosmology tells it: every Pleroma a column of heavens, every
    /// Aeon a heaven, every Archon's host a ladder. See [`super::heavens`].
    #[default]
    Pleroma,
    /// From the side: a trunk, its boughs, their branches, their leaves.
    Tree,
    /// From the end: a ring a generation, each body holding the wedge its
    /// leaves are worth.
    Tunnel,
    /// From above: rooms inside rooms, each sized by what it holds and
    /// saying what it is doing. See [`super::map`].
    Map,
    /// As light: every multiverse a projection on its own plate, orbits for
    /// containment and height for the chain. See [`holo`].
    Holo,
}

impl Mode {
    pub(crate) const ALL: [Self; 5] = [
        Self::Map,
        Self::Holo,
        Self::Pleroma,
        Self::Tree,
        Self::Tunnel,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Pleroma => "Pleroma",
            Self::Tree => "Tree",
            Self::Tunnel => "Tunnel",
            Self::Map => "Map",
            Self::Holo => "Hologram",
        }
    }

    /// "tree" was what every view saved before the Pleroma was drawn, chosen
    /// or not, so it opens the Pleroma; the tree itself is now "branches".
    pub(crate) fn restored(text: &str) -> Self {
        match text {
            "tunnel" => Self::Tunnel,
            "branches" => Self::Tree,
            "map" => Self::Map,
            "hologram" => Self::Holo,
            _ => Self::Pleroma,
        }
    }

    pub(crate) fn saved(self) -> &'static str {
        match self {
            Self::Pleroma => "pleroma",
            Self::Tree => "branches",
            Self::Tunnel => "tunnel",
            Self::Map => "map",
            Self::Holo => "hologram",
        }
    }
}

/// Which dimensions of the picture are drawn. Everything is there; these say
/// how much of it speaks at once.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Layers {
    /// Every multiverse, not only the open one.
    pub(crate) all: bool,
    pub(crate) bonds: bool,
    pub(crate) links: bool,
    /// Facts in flight: who is talking to whom, right now.
    pub(crate) talk: bool,
    pub(crate) laws: bool,
    pub(crate) names: bool,
    /// Optional decorative motion. Status and output refresh independently.
    pub(crate) animate: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Self {
            all: true,
            bonds: true,
            links: true,
            talk: true,
            // The Pleroma draws each Fate as a mark on its Aeon's rim, so the
            // layer is on; the tree hangs them as leaves, which is what made
            // it opt-in there.
            laws: true,
            names: true,
            animate: false,
        }
    }
}

impl Layers {
    pub(crate) fn saved(self) -> serde_json::Value {
        serde_json::json!({"all":self.all,"bonds":self.bonds,"links":self.links,
            "talk":self.talk,"laws":self.laws,"names":self.names,"animate":self.animate})
    }

    pub(crate) fn restored(value: &serde_json::Value) -> Self {
        let mut layers = Self::default();
        let flag = |key: &str, fallback: bool| value[key].as_bool().unwrap_or(fallback);
        layers.all = flag("all", layers.all);
        layers.bonds = flag("bonds", layers.bonds);
        layers.links = flag("links", layers.links);
        layers.talk = flag("talk", layers.talk);
        layers.laws = flag("laws", layers.laws);
        layers.names = flag("names", layers.names);
        layers.animate = flag("animate", layers.animate);
        layers
    }
}

/// One body of the chain, with whatever hangs under it.
pub(crate) struct Limb {
    pub(crate) spot: Spot,
    pub(crate) label: String,
    /// What it is, for the card.
    pub(crate) kind: &'static str,
    /// One line of what is in it, for the card.
    pub(crate) note: String,
    /// The universe whose hue it wears.
    pub(crate) universe: String,
    pub(crate) hot: bool,
    pub(crate) crowned: bool,
    /// The Rebis program a being is animated by, when it is one.
    pub(crate) program: Option<String>,
    /// What its program did the last time it was charged.
    pub(crate) performed: Option<Performed>,
    pub(crate) children: Vec<Limb>,
    /// Its own subtree, measured the first time the geometry asks. A frame
    /// asks at every body, and a multiverse with a few hundred Gods is a few
    /// thousand nodes — re-walking a subtree to count it again, once per body,
    /// is what made the picture cost more than the system it shows.
    measure: std::cell::OnceCell<Span>,
}

/// A program Angel's latest performance: what it was charged with, every
/// question it asked and the answer, in order, the rites it decided, and what
/// it said. See `kaos_universe::theurgy::latest`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Performed {
    pub(crate) at: u64,
    pub(crate) charge: String,
    pub(crate) said: String,
    pub(crate) asked: Vec<(String, String)>,
    pub(crate) rites: Vec<String>,
}

impl Performed {
    pub(crate) fn of(value: &serde_json::Value) -> Self {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_string();
        Self {
            at: value["at"].as_u64().unwrap_or_default(),
            charge: text("charge"),
            said: text("said"),
            asked: value["asked"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|a| {
                    (
                        a["prompt"].as_str().unwrap_or_default().to_string(),
                        a["answer"].as_str().unwrap_or_default().to_string(),
                    )
                })
                .collect(),
            rites: value["rites"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| r.as_str().map(str::to_string))
                .collect(),
        }
    }
}

/// What hangs under one body, at every depth the picture draws.
///
/// The room a body is worth depends on how deep in the picture it is counted
/// from — past [`DEEPEST`] a branch is not walked at all — so the measures are
/// one row per depth rather than one number.
#[derive(Clone, Copy)]
struct Span {
    /// `leaves[d]` is the room this body holds when it hangs at depth `d`.
    leaves: [usize; DEEPEST + 1],
    /// `depths[d]` is the last generation drawn under it from depth `d`.
    depths: [usize; DEEPEST + 1],
    /// Every body under and including this one.
    bodies: usize,
}

impl Limb {
    pub(crate) fn new(
        spot: Spot,
        label: impl Into<String>,
        kind: &'static str,
        universe: impl Into<String>,
    ) -> Self {
        Self {
            spot,
            label: label.into(),
            kind,
            note: String::new(),
            universe: universe.into(),
            hot: false,
            crowned: false,
            program: None,
            performed: None,
            children: Vec::new(),
            measure: std::cell::OnceCell::new(),
        }
    }

    /// A being animated by `program`.
    pub(crate) fn animated(mut self, program: impl Into<String>) -> Self {
        self.program = Some(program.into());
        self
    }

    pub(crate) fn noting(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    /// Hang another body under this one, and drop what this body had already
    /// measured — the room it is worth just changed. A limb is hung while the
    /// picture is being built, bottom-up and before anything is measured, so
    /// no body above it has a number to be wrong about yet.
    pub(crate) fn hang(&mut self, limb: Limb) {
        self.measure = std::cell::OnceCell::new();
        self.children.push(limb);
    }

    /// Hang a whole household under this one.
    pub(crate) fn hang_all(&mut self, limbs: Vec<Limb>) {
        self.measure = std::cell::OnceCell::new();
        self.children = limbs;
    }

    /// What hangs under this body, at every depth the picture draws. Read once
    /// per body per frame, and never walked twice.
    fn span(&self) -> Span {
        if let Some(span) = self.measure.get() {
            return *span;
        }
        MEASURED.with(|count| count.set(count.get() + 1));
        let mut span = Span {
            leaves: [1; DEEPEST + 1],
            depths: [0; DEEPEST + 1],
            bodies: 1,
        };
        if !self.children.is_empty() {
            let children: Vec<Span> = self.children.iter().map(Limb::span).collect();
            span.bodies += children.iter().map(|child| child.bodies).sum::<usize>();
            for depth in 0..=DEEPEST {
                if depth >= DEEPEST {
                    // Past the depth the picture goes, a branch is not walked:
                    // it counts as the single room it is drawn with.
                    span.leaves[depth] = 1;
                    span.depths[depth] = depth;
                    continue;
                }
                span.leaves[depth] = children
                    .iter()
                    .map(|child| child.leaves[depth + 1])
                    .sum::<usize>()
                    .max(1);
                span.depths[depth] = children
                    .iter()
                    .map(|child| child.depths[depth + 1])
                    .max()
                    .unwrap_or(depth);
            }
        } else {
            for depth in 0..=DEEPEST {
                span.depths[depth] = depth;
            }
        }
        let _ = self.measure.set(span);
        span
    }

    pub(crate) fn count(&self) -> usize {
        self.span().bodies
    }

    /// The limb at `spot`, for diving into it.
    pub(super) fn find(&self, spot: &Spot) -> Option<&Limb> {
        if self.spot == *spot {
            return Some(self);
        }
        self.children.iter().find_map(|child| child.find(spot))
    }
}

/// Everything there is: every multiverse's tree, and the ties across each one.
#[derive(Default)]
pub(crate) struct Grove {
    pub(crate) roots: Vec<Limb>,
    /// A universe receives from another: from, to, what flows.
    pub(crate) bonds: Vec<(Spot, Spot, String)>,
    /// Two beings may talk without their manager relaying.
    pub(crate) links: Vec<(Spot, Spot)>,
    /// A fact in flight, right now: who, to whom, doing what.
    pub(crate) talk: Vec<(Spot, Spot, String)>,
}

impl Grove {
    pub(super) fn find(&self, spot: &Spot) -> Option<&Limb> {
        self.roots.iter().find_map(|root| root.find(spot))
    }
}

/// Where a body landed once the geometry has been walked.
struct Placed<'a> {
    limb: &'a Limb,
    at: egui::Pos2,
    from: egui::Pos2,
    radius: f32,
    width: f32,
    depth: usize,
    /// How much room across this body has to itself — its own share of the
    /// picture. A name is cut to fit it, so no two names can collide.
    room: f32,
}

thread_local! {
    /// How many bodies have actually been walked, since the last reset. The
    /// geometry reads the measures of every body in the picture several times
    /// — a body's room, its share, its neighbour's crowding — and a subtree
    /// walked again for each of those is what made the picture's cost grow as
    /// the square of the multiverse. Counting the walks lets a test say so.
    static MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) struct Tree {
    pub(crate) mode: Mode,
    pub(crate) layers: Layers,
    /// The body the picture is rooted at, when you have dived into one.
    pub(crate) focus: Option<Spot>,
    pan: egui::Vec2,
    zoom: f32,
    /// Set by the toolbar (and on first paint), then resolved once the viewport
    /// and the currently rooted grove are both known.
    fit_pending: bool,
    hovered: Option<Spot>,
    /// The body whose card is open, and where the card hangs.
    card: Option<(Spot, egui::Pos2)>,
    /// The view changed since it was last written.
    pub(crate) moved: bool,
    /// The chart the Pleroma mode draws.
    pub(crate) heavens: super::heavens::Heavens,
    /// The rooms the Map mode draws.
    pub(crate) map: super::map::Map,
    /// The projection the Hologram mode draws.
    pub(crate) holo: holo::Holo,
}

impl Default for Tree {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            layers: Layers::default(),
            focus: None,
            pan: egui::Vec2::ZERO,
            zoom: 1.0,
            fit_pending: true,
            hovered: None,
            card: None,
            moved: false,
            heavens: super::heavens::Heavens::default(),
            map: super::map::Map::default(),
            holo: holo::Holo::default(),
        }
    }
}

impl Tree {
    pub(crate) fn fit(&mut self) {
        self.fit_pending = true;
        self.moved = true;
        self.heavens.fit();
        self.map.fit();
        self.holo.fit();
    }

    /// The bar above the picture: how it is drawn, what it draws, and the way
    /// back up when you have dived in.
    pub(crate) fn toolbar(&mut self, ui: &mut egui::Ui, ink: Ink, grove: &Grove) -> Vec<Action> {
        let mut actions = Vec::new();
        let before = (self.mode, self.layers);
        ui.horizontal_wrapped(|ui| {
            for mode in Mode::ALL {
                if ui
                    .selectable_label(self.mode == mode, mode.label())
                    .clicked()
                {
                    self.mode = mode;
                }
            }
            ui.separator();
            for (label, on, hint) in [
                (
                    "All",
                    &mut self.layers.all,
                    "Every Pleroma, not only the open one",
                ),
                (
                    "Syzygies",
                    &mut self.layers.bonds,
                    "What one Aeon receives from another",
                ),
                (
                    "Links",
                    &mut self.layers.links,
                    "Angels that talk without their Power relaying",
                ),
                (
                    "Talk",
                    &mut self.layers.talk,
                    "Facts in flight: who is acting on whom",
                ),
                (
                    "Fates",
                    &mut self.layers.laws,
                    "Every Fate in force, on its Aeon",
                ),
                ("Names", &mut self.layers.names, "Name every body"),
                (
                    "Animate",
                    &mut self.layers.animate,
                    "Animate activity and decorative effects. Off uses less CPU; status and output still update.",
                ),
            ] {
                if ui
                    .selectable_label(*on, label)
                    .on_hover_text(hint)
                    .clicked()
                {
                    *on = !*on;
                }
            }
            ui.separator();
            if ui
                .small_button("Fit all")
                .on_hover_text("Show the complete structure with room around it")
                .clicked()
            {
                self.fit();
            }
        });
        if let Some(spot) = self.focus.clone() {
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("↑ Whole view").clicked() {
                    actions.push(Action::Surface);
                }
                let name = grove
                    .find(&spot)
                    .map_or_else(|| "here".to_string(), |limb| limb.label.clone());
                ui.colored_label(ink.faint, format!("rooted at {name}"));
            });
        }
        if before.0 != self.mode
            || before.1.all != self.layers.all
            || before.1.laws != self.layers.laws
        {
            self.fit();
        }
        self.moved |= before != (self.mode, self.layers);
        actions
    }

    /// The picture. Returns what the hand asked for.
    pub(crate) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        grove: &Grove,
        selected: Option<&Spot>,
        height: f32,
        // The store has not been read yet, so an empty picture means "not
        // yet" rather than "nothing here".
        unread: bool,
    ) -> Vec<Action> {
        if self.mode == Mode::Pleroma {
            return self
                .heavens
                .ui(ui, ink, grove, self.layers, selected, height, unread);
        }
        if self.mode == Mode::Map {
            return self
                .map
                .ui(ui, ink, grove, self.layers, selected, height, unread);
        }
        if self.mode == Mode::Holo {
            return self
                .holo
                .ui(ui, ink, grove, self.layers, selected, height, unread);
        }
        let mut actions = Vec::new();
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::click_and_drag(),
        );
        if !ui.is_rect_visible(rect) {
            return actions;
        }
        let painter = ui.painter_at(rect);
        let mark = ink.ink;
        painter.rect_stroke(rect, 6.0, egui::Stroke::new(1.0, ink.rule));

        if response.dragged() {
            self.fit_pending = false;
            self.pan += response.drag_delta();
            self.moved = true;
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.fit_pending = false;
                self.zoom = (self.zoom * (1.0 + scroll * 0.0015)).clamp(MIN_ZOOM, MAX_ZOOM);
                self.moved = true;
            }
        }

        // What is being drawn: the whole grove, one multiverse, or whatever
        // body you dived into.
        let rooted: Vec<&Limb> = match &self.focus {
            Some(spot) => grove.find(spot).into_iter().collect(),
            None if self.layers.all => grove.roots.iter().collect(),
            None => grove.roots.iter().take(1).collect(),
        };
        if self.fit_pending && !rooted.is_empty() {
            self.fit_to_content(rect, &rooted);
            self.fit_pending = false;
        }
        let placed = self.place(rect, &rooted);
        // Only the ends of a tie ever need to be found by name. Everything
        // else in the picture is drawn where it was placed, so a map of every
        // body — a few tens of thousands of them, rebuilt every frame — was
        // paying for lookups nobody made.
        let mut wanted: std::collections::HashSet<&Spot> = std::collections::HashSet::new();
        if self.layers.bonds {
            for (from, to, _) in &grove.bonds {
                wanted.insert(from);
                wanted.insert(to);
            }
        }
        if self.layers.links {
            for (a, b) in &grove.links {
                wanted.insert(a);
                wanted.insert(b);
            }
        }
        if self.layers.talk {
            for (from, to, _) in &grove.talk {
                wanted.insert(from);
                wanted.insert(to);
            }
        }
        let mut where_is: std::collections::HashMap<&Spot, egui::Pos2> =
            std::collections::HashMap::with_capacity(wanted.len());
        if !wanted.is_empty() {
            for body in &placed {
                if wanted.contains(&body.limb.spot) {
                    where_is.insert(&body.limb.spot, body.at);
                }
            }
        }
        // Only what can be seen is laid out as text or stroked: a large grove
        // mostly hangs outside the frame once you zoom in.
        let seen = rect.expand(48.0);

        // The other dimensions, under the tree: what a universe receives, who
        // may talk to whom, and what is in flight between them right now.
        let mut ties: Vec<(egui::Pos2, egui::Pos2, egui::Color32, f32, &str, bool)> = Vec::new();
        if self.layers.bonds {
            for (from, to, flows) in &grove.bonds {
                if let (Some(a), Some(b)) = (where_is.get(from), where_is.get(to)) {
                    ties.push((*a, *b, ink.secondary, 1.4, flows, false));
                }
            }
        }
        if self.layers.links {
            for (a, b) in &grove.links {
                if let (Some(from), Some(to)) = (where_is.get(a), where_is.get(b)) {
                    ties.push((*from, *to, ink.mid, 1.0, "talks with", false));
                }
            }
        }
        if self.layers.talk {
            for (from, to, verb) in &grove.talk {
                if let (Some(a), Some(b)) = (where_is.get(from), where_is.get(to)) {
                    ties.push((*a, *b, ink.accent, 1.2, verb, true));
                }
            }
        }
        let time = if self.layers.animate {
            ui.input(|i| i.time) as f32
        } else {
            0.0
        };
        let near = self
            .hovered
            .as_ref()
            .and_then(|spot| where_is.get(spot).copied());
        let mut live = false;
        for (from, to, colour, width, label, moving) in &ties {
            let lift = (to.x - from.x).abs().mul_add(0.18, 24.0);
            let bow = egui::pos2((from.x + to.x) * 0.5, (from.y + to.y) * 0.5 - lift);
            if !egui::Rect::from_points(&[*from, bow, *to]).intersects(seen) {
                continue;
            }
            let curve = egui::epaint::QuadraticBezierShape::from_points_stroke(
                [*from, bow, *to],
                false,
                egui::Color32::TRANSPARENT,
                egui::Stroke::new(
                    *width,
                    colour.gamma_multiply(if *moving { 0.75 } else { 0.3 }),
                ),
            );
            painter.add(curve);
            if *moving {
                live = true;
                let t = (time * 0.4).fract();
                painter.circle_filled(quadratic(*from, bow, *to, t), 2.5, *colour);
            }
            if self.layers.names
                && near.is_some_and(|at| at.distance(*from) < 1.0 || at.distance(*to) < 1.0)
            {
                painter.text(
                    bow,
                    egui::Align2::CENTER_BOTTOM,
                    *label,
                    egui::FontId::proportional(10.0),
                    *colour,
                );
            }
        }

        // The limbs, then the bodies on top of them.
        for body in &placed {
            if body.depth == 0 || !egui::Rect::from_two_pos(body.from, body.at).intersects(seen) {
                continue;
            }
            let lit =
                selected == Some(&body.limb.spot) || self.hovered.as_ref() == Some(&body.limb.spot);
            painter.line_segment(
                [body.from, body.at],
                egui::Stroke::new(
                    body.width,
                    (if body.limb.hot { ink.accent } else { ink.mid }).gamma_multiply(if lit {
                        0.9
                    } else {
                        0.34
                    }),
                ),
            );
        }
        let pointer = response.hover_pos().filter(|at| rect.contains(*at));
        let mut over = None;
        for body in &placed {
            if !seen.contains(body.at) {
                continue;
            }
            let touching =
                pointer.is_some_and(|pointer| body.at.distance(pointer) <= body.radius + 5.0);
            if touching {
                over = Some(body.limb.spot.clone());
            }
            let chosen = selected == Some(&body.limb.spot);
            let carded = self
                .card
                .as_ref()
                .is_some_and(|(spot, _)| *spot == body.limb.spot);
            painter.circle_filled(
                body.at,
                body.radius,
                // Contour keeps the tree in ink; red is reserved for work
                // that is live, so a resting node never reads as information.
                if body.limb.hot { ink.accent } else { ink.mid },
            );
            if body.limb.crowned {
                painter.circle_stroke(
                    body.at,
                    body.radius + 3.0,
                    egui::Stroke::new(1.0, ink.accent.gamma_multiply(0.9)),
                );
            }
            if chosen || touching || carded {
                painter.circle_stroke(
                    body.at,
                    body.radius + 5.0,
                    egui::Stroke::new(
                        if chosen || carded { 2.0 } else { 1.0 },
                        if chosen || carded {
                            ink.accent
                        } else {
                            ink.ink.gamma_multiply(0.55)
                        },
                    ),
                );
            }
            // Every body says its name, sized with the body so the ranking the
            // circles make is made again in the text. A name only gets the
            // room its branch has; what does not fit is cut, and the whole
            // name comes back under the hand.
            let focused = touching || chosen || carded;
            if self.layers.names || focused {
                let font = body.radius.mul_add(0.5, 8.0).clamp(9.0, 17.0);
                let label = if focused {
                    body.limb.label.clone()
                } else {
                    elide(&body.limb.label, body.room, font)
                };
                if !label.is_empty() {
                    painter.text(
                        body.at + egui::vec2(0.0, -(body.radius + 4.0)),
                        egui::Align2::CENTER_BOTTOM,
                        label,
                        egui::FontId::proportional(font),
                        mark.gamma_multiply(if body.depth <= 1 || focused {
                            1.0
                        } else {
                            0.62
                        }),
                    );
                }
            }
        }
        self.hovered = over.clone();
        if placed.is_empty() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if unread {
                    "Reading the store…"
                } else {
                    "Nothing has grown here yet."
                },
                egui::FontId::proportional(12.0),
                mark.gamma_multiply(0.45),
            );
        }
        painter.text(
            rect.right_bottom() + egui::vec2(-8.0, -6.0),
            egui::Align2::RIGHT_BOTTOM,
            format!(
                "{} bodies · {} ties · drag to pan · scroll to zoom",
                placed.len(),
                ties.len()
            ),
            egui::FontId::proportional(10.0),
            mark.gamma_multiply(0.45),
        );

        if response.clicked() {
            match (&over, pointer) {
                (Some(spot), Some(at)) => self.card = Some((spot.clone(), at)),
                _ => self.card = None,
            }
        }
        if let Some((spot, at)) = self.card.clone() {
            match grove.find(&spot) {
                Some(limb) => actions.extend(self.card_ui(ui, ink, limb, at)),
                None => self.card = None,
            }
        }
        if live && self.layers.animate {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        actions
    }

    /// Where every body goes, for the whole picture. Both ways of drawing it
    /// share one rule: a body is given as much room across as it has leaves
    /// under it, so siblings never land on each other however lopsided the
    /// chain is. What does not fit the frame is panned and zoomed to.
    fn place<'a>(&self, rect: egui::Rect, rooted: &[&'a Limb]) -> Vec<Placed<'a>> {
        if rooted.is_empty() {
            return Vec::new();
        }
        // The picture holds what it holds; growing the list into it a page at
        // a time is a copy of the whole picture, several times, every frame.
        let mut placed = Vec::with_capacity(rooted.iter().map(|root| root.count()).sum());
        match self.mode {
            // Drawn by the heavens, never placed here; the side view is the
            // nearest honest answer if it is ever asked.
            Mode::Tree | Mode::Pleroma | Mode::Map | Mode::Holo => {
                let total = rooted
                    .iter()
                    .map(|root| leaves(root, 0))
                    .sum::<usize>()
                    .max(1);
                let gap = ((rect.width() - 32.0) / total as f32).clamp(NEAREST, 108.0) * self.zoom;
                let levels = rooted
                    .iter()
                    .map(|root| deepest(root, 0))
                    .max()
                    .unwrap_or(1)
                    .max(1);
                let rise = ((rect.height() - 56.0) / levels as f32).clamp(48.0, 124.0) * self.zoom;
                let bottom = rect.bottom() - 26.0 + self.pan.y;
                let step = Step {
                    unit: (gap * 0.4).clamp(6.0, 22.0),
                    leaf: gap,
                    rise,
                    depth: 0,
                };
                let mut left = (total as f32 * gap).mul_add(-0.5, rect.center().x) + self.pan.x;
                for root in rooted {
                    grow(
                        root,
                        left,
                        bottom,
                        None,
                        (3.0 * self.zoom).clamp(1.2, 6.0),
                        step,
                        &mut placed,
                    );
                    left += leaves(root, 0) as f32 * gap;
                }
            }
            Mode::Tunnel => {
                let slice = rect.width() / rooted.len() as f32;
                let spread = slice * self.zoom;
                let first = rect.center().x - spread * rooted.len() as f32 * 0.5;
                for (index, root) in rooted.iter().enumerate() {
                    let levels = deepest(root, 0).max(1) as f32;
                    // Wide enough that the tightest pair of neighbours anywhere
                    // in the chain still stands as far apart as any two bodies
                    // are ever drawn.
                    let crowd = NEAREST / tightest(root, 0, std::f32::consts::TAU);
                    let ring = ((rect.height().min(slice) * 0.44 / levels)
                        .max(crowd)
                        .max(NEAREST)
                        * self.zoom)
                        .min(4000.0);
                    let centre = egui::pos2(first + spread * (index as f32 + 0.5), rect.center().y)
                        + self.pan;
                    let step = Step {
                        unit: (ring * 0.46).clamp(6.0, 22.0),
                        leaf: ring,
                        rise: ring,
                        depth: 0,
                    };
                    bore(
                        root,
                        centre,
                        GOLDEN_ANGLE * index as f32,
                        std::f32::consts::TAU,
                        None,
                        step,
                        &mut placed,
                    );
                }
            }
        }
        placed
    }

    /// Fit every rendered body and its visible name inside an inset viewport.
    /// Layout is not a single affine transform: node radii and label sizes have
    /// readability floors. Measuring the actual result at each candidate zoom
    /// keeps those floors inside the frame too.
    fn fit_to_content(&mut self, rect: egui::Rect, rooted: &[&Limb]) {
        self.pan = egui::Vec2::ZERO;
        let frame = fit_frame(rect);
        let bounds_at = |tree: &Tree, zoom: f32| {
            let probe = Tree {
                mode: tree.mode,
                layers: tree.layers,
                focus: tree.focus.clone(),
                pan: egui::Vec2::ZERO,
                zoom,
                fit_pending: false,
                hovered: None,
                card: None,
                moved: false,
                heavens: super::heavens::Heavens::default(),
                map: super::map::Map::default(),
                holo: holo::Holo::default(),
            };
            picture_bounds(&probe.place(rect, rooted), tree.layers.names)
        };

        if bounds_fit(bounds_at(self, 1.0), frame) {
            self.zoom = 1.0;
        } else {
            let mut low = MIN_ZOOM;
            let mut high = 1.0;
            for _ in 0..14 {
                let middle = (low + high) * 0.5;
                if bounds_fit(bounds_at(self, middle), frame) {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            self.zoom = low;
        }

        let bounds = picture_bounds(&self.place(rect, rooted), self.layers.names);
        if bounds.is_finite() {
            self.pan = frame.center() - bounds.center();
        }
    }

    /// The floating card: what this body is, what is in it, and the ways in.
    fn card_ui(&mut self, ui: &mut egui::Ui, ink: Ink, limb: &Limb, at: egui::Pos2) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut close = false;
        egui::Area::new(egui::Id::new(("tree-card", &limb.label, &limb.universe)))
            .order(egui::Order::Foreground)
            .fixed_pos(at + egui::vec2(12.0, 12.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(260.0);
                    ui.horizontal(|ui| {
                        ui.label(crate::theme::title(&limb.label, ink));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("✕").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.colored_label(ink.faint, limb.kind);
                    if !limb.note.is_empty() {
                        ui.label(&limb.note);
                    }
                    if !limb.children.is_empty() {
                        ui.colored_label(
                            ink.faint,
                            format!(
                                "{} under it · {} in all",
                                limb.children.len(),
                                limb.count() - 1
                            ),
                        );
                    }
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if limb.spot.key.is_some()
                            && ui
                                .button("Open")
                                .on_hover_text("Walk the chain here and inspect it")
                                .clicked()
                        {
                            actions.push(Action::Open(limb.spot.clone()));
                            close = true;
                        }
                        if !limb.children.is_empty()
                            && ui
                                .button("Dive in")
                                .on_hover_text("Grow the picture from here")
                                .clicked()
                        {
                            actions.push(Action::Dive(limb.spot.clone()));
                            close = true;
                        }
                        if limb.spot.key.is_none()
                            && ui
                                .button("Enter")
                                .on_hover_text("Open this multiverse")
                                .clicked()
                        {
                            actions.push(Action::Enter(limb.spot.multiverse.clone()));
                            close = true;
                        }
                    });
                });
            });
        if close {
            self.card = None;
        }
        actions
    }
}

/// What a body is worth in the picture, before where it sits: a multiverse
/// holds universes, a universe holds Gods, a God holds agents, a manager holds
/// agents under it, and a law is a leaf. Size says this first, so the shape of
/// the system is read without reading a word of it.
fn rank(kind: &str) -> f32 {
    match kind {
        "multiverse" => 1.0,
        "universe" => 0.78,
        "God" => 0.6,
        "agent · manager" => 0.46,
        "agent" => 0.36,
        // A law, and anything else that can only hang as a leaf.
        _ => 0.26,
    }
}

/// How big a body is drawn: what it is, then how deep it hangs. Depth only
/// tapers what kind already decided, so a God three generations down is still
/// larger than an agent beside it.
fn size(kind: &str, step: Step) -> f32 {
    let taper = (step.depth as f32).mul_add(0.18, 1.0);
    (step.unit * rank(kind) / taper).clamp(2.0, 28.0)
}

/// The measures of one picture, fixed before the walk begins: the one length
/// every body is sized against, the room one leaf is given, how far a
/// generation steps from the last, and how far down the walk has come.
/// Carried together so the geometry stays one argument.
#[derive(Clone, Copy)]
struct Step {
    unit: f32,
    /// A gap across, seen from the side; a ring's width, seen end-on.
    leaf: f32,
    /// How far one generation stands above the last. Side view only.
    rise: f32,
    depth: usize,
}

impl Step {
    const fn down(self) -> Self {
        Self {
            depth: self.depth + 1,
            ..self
        }
    }
}

/// The breathing room around a fitted structure. It scales with the panel,
/// then stops growing so a large canvas is still used well.
fn fit_frame(rect: egui::Rect) -> egui::Rect {
    let x = (rect.width() * FIT_MARGIN)
        .max(FIT_MARGIN_MIN)
        .min(rect.width() * 0.22);
    let y = (rect.height() * FIT_MARGIN)
        .max(FIT_MARGIN_MIN)
        .min(rect.height() * 0.22);
    rect.shrink2(egui::vec2(x, y))
}

/// Bounds of what the user can see, including selection rings and the names
/// that sit above nodes. The parent-child limbs remain within these bounds.
fn picture_bounds(placed: &[Placed<'_>], names: bool) -> egui::Rect {
    placed.iter().fold(egui::Rect::NOTHING, |bounds, body| {
        let reach = body.radius + 6.0;
        let mut visible = egui::Rect::from_center_size(body.at, egui::Vec2::splat(reach * 2.0));
        if names {
            let font = body.radius.mul_add(0.5, 8.0).clamp(9.0, 17.0);
            let label = elide(&body.limb.label, body.room, font);
            if !label.is_empty() {
                let width = label.chars().count() as f32 * font * 0.56;
                let bottom = body.at.y - body.radius - 4.0;
                visible = visible.union(egui::Rect::from_min_max(
                    egui::pos2(body.at.x - width * 0.5, bottom - font * 1.2),
                    egui::pos2(body.at.x + width * 0.5, bottom),
                ));
            }
        }
        bounds.union(visible)
    })
}

fn bounds_fit(bounds: egui::Rect, frame: egui::Rect) -> bool {
    bounds.is_finite()
        && bounds.width() <= frame.width() + 0.01
        && bounds.height() <= frame.height() + 0.01
}

fn quadratic(a: egui::Pos2, b: egui::Pos2, c: egui::Pos2, t: f32) -> egui::Pos2 {
    let one = 1.0 - t;
    egui::pos2(
        one * one * a.x + 2.0 * one * t * b.x + t * t * c.x,
        one * one * a.y + 2.0 * one * t * b.y + t * t * c.y,
    )
}

/// How wide a body's own share of the picture is: every leaf under it counts
/// one, and a body with nothing under it counts one itself. Laying a tree out
/// by this is what keeps siblings apart — a crowded branch is given the room
/// it needs rather than being folded into the same fan as a bare one.
fn leaves(limb: &Limb, depth: usize) -> usize {
    limb.span().leaves[depth.min(DEEPEST)]
}

/// How many generations are actually drawn under a body, so the levels are
/// spread over the height there is rather than a height there might be.
fn deepest(limb: &Limb, depth: usize) -> usize {
    limb.span().depths[depth.min(DEEPEST)]
}

/// How close two neighbours would sit if a ring were one pixel wide, over the
/// whole chain. The tunnel is blown up by what this asks for, so a lopsided
/// household — one branch holding almost everything, its siblings holding one
/// each — is still drawn with every body clear of the next.
fn tightest(limb: &Limb, depth: usize, sweep: f32) -> f32 {
    if depth >= DEEPEST || limb.children.is_empty() {
        return f32::INFINITY;
    }
    let whole = leaves(limb, depth) as f32;
    let shares: Vec<f32> = limb
        .children
        .iter()
        .map(|child| sweep * leaves(child, depth + 1) as f32 / whole)
        .collect();
    let mut least = f32::INFINITY;
    let neighbours = shares.windows(2).map(|pair| pair[0] + pair[1]);
    // At the root the ring closes on itself, so the last body neighbours the first.
    let round = (depth == 0 && shares.len() > 1).then(|| shares[shares.len() - 1] + shares[0]);
    for apart in neighbours.chain(round) {
        least = least.min(apart * 0.5 * (depth + 1) as f32);
    }
    for (child, share) in limb.children.iter().zip(shares) {
        least = least.min(tightest(child, depth + 1, share));
    }
    least
}

/// A name cut to the room its body has. What is cut comes back whole under
/// the hand, so nothing is lost — only quiet.
fn elide(label: &str, room: f32, font: f32) -> String {
    let fits = (room / (font * 0.56)).floor().max(0.0) as usize;
    if fits < 3 {
        return String::new();
    }
    if label.chars().count() <= fits {
        return label.to_string();
    }
    label
        .chars()
        .take(fits.saturating_sub(1))
        .collect::<String>()
        + "…"
}

/// The tree, from the side: one level a generation, and every branch given as
/// much width as it has leaves. Nothing overlaps, however lopsided the chain.
fn grow<'a>(
    limb: &'a Limb,
    left: f32,
    bottom: f32,
    from: Option<egui::Pos2>,
    width: f32,
    step: Step,
    placed: &mut Vec<Placed<'a>>,
) {
    let room = leaves(limb, step.depth) as f32 * step.leaf;
    let at = egui::pos2(left + room * 0.5, bottom - step.rise * step.depth as f32);
    placed.push(Placed {
        limb,
        at,
        from: from.unwrap_or(at),
        radius: size(limb.kind, step),
        width,
        depth: step.depth,
        room,
    });
    if step.depth >= DEEPEST {
        return;
    }
    let mut x = left;
    for child in &limb.children {
        grow(
            child,
            x,
            bottom,
            Some(at),
            (width * GOLDEN).max(1.0),
            step.down(),
            placed,
        );
        x += leaves(child, step.depth + 1) as f32 * step.leaf;
    }
}

/// The same chain, from the end: every generation a ring further out, each
/// branch holding the wedge its leaves are worth. A ring is φ wider than the
/// one inside it, so the room a body has grows as fast as the crowd does.
fn bore<'a>(
    limb: &'a Limb,
    centre: egui::Pos2,
    start: f32,
    sweep: f32,
    from: Option<egui::Pos2>,
    step: Step,
    placed: &mut Vec<Placed<'a>>,
) {
    let ring = step.leaf;
    let radius = ring * step.depth as f32;
    let middle = start + sweep * 0.5;
    let at = centre + egui::vec2(middle.cos(), middle.sin()) * radius;
    let room = if step.depth == 0 {
        ring
    } else {
        (radius * sweep).min(ring * 1.6)
    };
    placed.push(Placed {
        limb,
        at,
        from: from.unwrap_or(at),
        radius: size(limb.kind, step),
        width: (ring * 0.03).clamp(0.8, 3.0),
        depth: step.depth,
        room,
    });
    if step.depth >= DEEPEST || limb.children.is_empty() {
        return;
    }
    let whole = leaves(limb, step.depth) as f32;
    let mut angle = start;
    for child in &limb.children {
        let share = sweep * leaves(child, step.depth + 1) as f32 / whole;
        bore(child, centre, angle, share, Some(at), step.down(), placed);
        angle += share;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settled_views_do_not_continuously_repaint_working_statuses() {
        let mut worker = limb("working", "agent", Vec::new());
        worker.hot = true;
        let grove = Grove {
            roots: vec![limb(
                "multiverse",
                "multiverse",
                vec![limb(
                    "universe",
                    "universe",
                    vec![limb("god", "God", vec![worker])],
                )],
            )],
            ..Default::default()
        };
        for mode in Mode::ALL {
            let ctx = egui::Context::default();
            let mut tree = Tree {
                mode,
                ..Default::default()
            };
            let mut delay = std::time::Duration::ZERO;
            for n in 0..24 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1000.0, 700.0),
                        )),
                        time: Some(n as f64),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            tree.ui(ui, Ink::in_mode(true), &grove, None, 600.0, false);
                        });
                    },
                );
                delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            }
            assert!(
                delay >= std::time::Duration::from_millis(100),
                "{mode:?}: {delay:?}; {:?}",
                ctx.repaint_causes()
            );
        }
    }

    #[test]
    fn animation_is_opt_in_and_the_preference_survives_reload() {
        assert!(!Layers::restored(&serde_json::json!({"all": true, "talk": true})).animate);
        let layers = Layers {
            animate: true,
            ..Default::default()
        };
        assert_eq!(Layers::restored(&layers.saved()), layers);
        let layers = Layers {
            animate: false,
            ..layers
        };
        assert_eq!(Layers::restored(&layers.saved()), layers);
    }

    #[test]
    fn idle_workspace_with_narrow_chat_panels_settles() {
        let store = super::super::tests::scratch("cpu-narrow-workspace");
        let mut studio = super::super::Studio::open_in(store.clone());
        studio.voice = false;
        studio.oracle_session_dir = store.join("sessions");
        studio.tree.mode = Mode::Map;
        studio.sync(true);
        let ctx = crate::test_context();
        crate::theme::install_theme(&ctx, Ink::in_mode(false));
        let mut delay = std::time::Duration::ZERO;
        for n in 0..30 {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1048.0, 660.0),
                    )),
                    time: Some(n as f64 / 60.0),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        studio.workspace_face(ui, Ink::in_mode(false));
                    });
                },
            );
            delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }
        let causes = ctx.repaint_causes();
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
        assert!(
            delay >= std::time::Duration::from_millis(50),
            "{delay:?}; {causes:?}"
        );
    }

    fn limb(name: &str, kind: &'static str, children: Vec<Limb>) -> Limb {
        let mut limb = Limb::new(
            Spot::at("m", Key::Universe(name.to_string())),
            name,
            kind,
            "origin",
        );
        limb.children = children;
        limb
    }

    /// A crowd is given room: however lopsided the chain, no two bodies are
    /// drawn on top of each other, in either way of drawing it. And a chain
    /// deeper than the picture goes is cut rather than walked, so a household
    /// that reports to itself cannot grow bodies without end.
    #[test]
    fn every_body_stands_clear_of_the_next_and_the_walk_ends() {
        // One heavy universe, two bare ones, and a chain far deeper than the
        // picture draws — the shape that used to pile names on each other.
        let crowd = limb(
            "busy",
            "universe",
            (0..7)
                .map(|g| {
                    limb(
                        &format!("god{g}"),
                        "God",
                        (0..6)
                            .map(|a| limb(&format!("agent{g}-{a}"), "agent", Vec::new()))
                            .collect(),
                    )
                })
                .collect(),
        );
        let mut chain = limb("deep", "agent", Vec::new());
        for step in 0..24 {
            chain = limb(&format!("link{step}"), "agent", vec![chain]);
        }
        let trunk = limb(
            "trunk",
            "multiverse",
            vec![
                crowd,
                limb("quiet", "universe", vec![limb("lonely", "God", Vec::new())]),
                limb("chained", "universe", vec![chain]),
            ],
        );
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1200.0, 600.0));
        for mode in Mode::ALL {
            let tree = Tree {
                mode,
                ..Tree::default()
            };
            let placed = tree.place(rect, &[&trunk]);
            assert!(placed.len() > 40, "{mode:?} drew the whole chain");
            assert!(
                placed.iter().all(|body| body.depth <= DEEPEST),
                "{mode:?} stops at the depth it draws"
            );
            for (index, body) in placed.iter().enumerate() {
                for other in &placed[index + 1..] {
                    let apart = body.at.distance(other.at);
                    assert!(
                        apart >= body.radius + other.radius,
                        "{mode:?}: {} and {} overlap — {apart} apart, {} and {} across",
                        body.limb.label,
                        other.limb.label,
                        body.radius,
                        other.radius
                    );
                }
            }
        }
    }

    /// Fit means the bounds of the rendered picture, rather than a convenient
    /// default zoom. This covers the wide side view and the deep radial view,
    /// including multiple tunnel centres and the labels above their bodies.
    #[test]
    fn fit_keeps_the_complete_tree_and_tunnel_inside_the_margin() {
        let roots: Vec<Limb> = (0..3)
            .map(|m| {
                limb(
                    &format!("multiverse {m}"),
                    "multiverse",
                    (0..24)
                        .map(|u| {
                            limb(
                                &format!("universe {m}-{u}"),
                                "universe",
                                (0..2)
                                    .map(|g| {
                                        limb(&format!("agent {m}-{u}-{g}"), "agent", Vec::new())
                                    })
                                    .collect(),
                            )
                        })
                        .collect(),
                )
            })
            .collect();
        let rooted: Vec<&Limb> = roots.iter().collect();
        let rect = egui::Rect::from_min_size(egui::pos2(40.0, 20.0), egui::vec2(900.0, 520.0));
        let frame = fit_frame(rect);

        for mode in Mode::ALL {
            let mut tree = Tree {
                mode,
                ..Tree::default()
            };
            tree.fit_to_content(rect, &rooted);
            let placed = tree.place(rect, &rooted);
            let bounds = picture_bounds(&placed, tree.layers.names);

            assert_eq!(placed.len(), 219, "{mode:?} kept every body");
            assert!(tree.zoom < 1.0, "{mode:?} actually zoomed out");
            assert!(
                frame.expand(0.5).contains(bounds.min) && frame.expand(0.5).contains(bounds.max),
                "{mode:?} bounds {bounds:?} escaped fitted frame {frame:?} at zoom {}",
                tree.zoom
            );
        }
    }

    /// The measures the geometry reads are cached on each body now. A cached
    /// number that disagrees with the walk it replaces is a picture with the
    /// right bodies in the wrong places, so both are computed here and compared
    /// — including a body hung after the first read, which is the only way a
    /// cache goes stale.
    #[test]
    fn a_body_measures_the_same_whether_measured_once_or_twice() {
        fn naive_leaves(limb: &Limb, depth: usize) -> usize {
            if depth >= DEEPEST || limb.children.is_empty() {
                return 1;
            }
            limb.children
                .iter()
                .map(|c| naive_leaves(c, depth + 1))
                .sum::<usize>()
                .max(1)
        }
        fn naive_deepest(limb: &Limb, depth: usize) -> usize {
            if depth >= DEEPEST || limb.children.is_empty() {
                return depth;
            }
            limb.children
                .iter()
                .map(|c| naive_deepest(c, depth + 1))
                .max()
                .unwrap_or(depth)
        }
        fn naive_count(limb: &Limb) -> usize {
            1 + limb.children.iter().map(naive_count).sum::<usize>()
        }
        // A lopsided household four generations deep, plus one branch that
        // runs past the depth the picture draws.
        let deep = (0..10).fold(limb("tip", "agent", Vec::new()), |inner, n| {
            limb(&format!("d{n}"), "agent", vec![inner])
        });
        let crowd = limb(
            "busy",
            "universe",
            (0..4)
                .map(|g| {
                    limb(
                        &format!("god{g}"),
                        "God",
                        (0..3)
                            .map(|a| limb(&format!("a{g}-{a}"), "agent", Vec::new()))
                            .collect(),
                    )
                })
                .collect(),
        );
        let mut trunk = limb(
            "trunk",
            "multiverse",
            vec![crowd, deep, limb("bare", "law", Vec::new())],
        );
        fn checks(trunk: &Limb) {
            let mut stack: Vec<(usize, &Limb)> = Vec::new();
            stack.push((0, trunk));
            while let Some((depth, limb)) = stack.pop() {
                if depth <= DEEPEST {
                    assert_eq!(
                        limb.span().leaves[depth],
                        naive_leaves(limb, depth),
                        "{} at {depth}",
                        limb.label
                    );
                    assert_eq!(
                        limb.span().depths[depth],
                        naive_deepest(limb, depth),
                        "{} at {depth}",
                        limb.label
                    );
                }
                assert_eq!(limb.span().bodies, naive_count(limb), "{}", limb.label);
                stack.extend(limb.children.iter().map(|child| (depth + 1, child)));
            }
        }
        checks(&trunk);
        // Read twice: the second answer comes from the cache and must not move.
        checks(&trunk);
        // And after the picture grows, it must move exactly as far as the new
        // body makes it.
        let before = trunk.span().bodies;
        trunk.hang(limb(
            "late",
            "agent",
            vec![limb("later", "agent", Vec::new())],
        ));
        assert_eq!(trunk.span().bodies, before + 2);
        checks(&trunk);
    }

    /// The geometry walks each body once, not once per question it asks.
    /// This is the difference between a picture that opens and one that hangs
    /// the app: the room a body holds, the depth it draws to and the crowding
    /// of its neighbours all want the same subtree measure, and re-counting it
    /// per call is quadratic in the number of bodies.
    #[test]
    fn a_big_picture_measures_each_body_once_per_layout() {
        let grove = (0..4)
            .map(|m| {
                limb(
                    &format!("mv{m}"),
                    "multiverse",
                    (0..6)
                        .map(|u| {
                            limb(
                                &format!("u{m}-{u}"),
                                "universe",
                                (0..6)
                                    .map(|g| {
                                        limb(
                                            &format!("g{m}-{u}-{g}"),
                                            "God",
                                            (0..6)
                                                .map(|a| {
                                                    limb(
                                                        &format!("a{m}-{u}-{g}-{a}"),
                                                        "agent",
                                                        Vec::new(),
                                                    )
                                                })
                                                .collect(),
                                        )
                                    })
                                    .collect(),
                            )
                        })
                        .collect(),
                )
            })
            .collect::<Vec<_>>();
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 900.0));
        let refs: Vec<&Limb> = grove.iter().collect();
        let bodies: usize = grove.iter().map(Limb::count).sum();
        let counted = || MEASURED.with(|count| count.get());

        MEASURED.with(|count| count.set(0));
        let tree = Tree::default();
        let placed = tree.place(rect, &refs);
        let first = counted();
        assert_eq!(placed.len(), bodies, "every body was drawn");
        // Each body is measured once, plus the small number of reads the
        // tunnel's crowding pass makes past the depth the picture draws.
        assert!(
            first <= bodies * 2,
            "{first} measures for {bodies} bodies on the first layout"
        );

        // A second layout of the same grove measures nothing again.
        MEASURED.with(|count| count.set(0));
        tree.place(rect, &refs);
        assert_eq!(
            counted(),
            0,
            "a redraw of the same picture re-walks nothing"
        );
    }

    /// A name is cut to the room its body has, and disappears rather than
    /// being drawn over its neighbour's.
    #[test]
    fn a_name_takes_no_more_room_than_its_body_has() {
        assert_eq!(elide("Ledger", 400.0, 12.0), "Ledger");
        assert_eq!(elide("Ledger", 6.0, 12.0), "");
        let cut = elide("A very long name indeed", 40.0, 12.0);
        assert!(
            cut.ends_with('…') && cut.chars().count() <= 6,
            "{cut:?} is cut to fit"
        );
    }
}
