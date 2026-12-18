//! Loom: the Multiverse as a digital audio workstation.
//!
//! A DAW is the one professional tool built for exactly this shape of work:
//! many voices running at once, each on its own track, over time, with a
//! transport that starts and stops all of it, a mixer that shows every level
//! at a glance, and devices that make each track sound the way it does. The
//! Multiverse is that shape, so Loom draws it as one — and every control does
//! the real thing:
//!
//! - **Transport**: Play resumes the Pleroma and starts its host, Pause holds
//!   it, Stop is the confirmed stop of every agent, Record arms Auto-accept
//!   (Abraxas's rites land without asking), Loop keeps work running when Kaos
//!   closes, and Seq runs every model call in sequence. The LCD reads the
//!   clock, the tempo of the chronicle, the voices at work and the token rate.
//! - **Arrangement**: an Aeon is a folder track, an Archon a track, an Angel a
//!   lane. A clip is one turn, paired from the chronicle — handed out, then
//!   answered or failed, or still live under the playhead. Rites are markers.
//! - **Mixer**: a channel strip per Archon, a bus per Aeon, the Pleroma as
//!   master. Meters are live voices and recent events; Mute holds an Archon's
//!   dispatch, Solo isolates it in view, Arm is Auto; the instrument is the
//!   model, the inserts its Rebis programs, talkback a charge.
//! - **Devices, Clip, Events, Rites, Details** under it, the **Browser** at the
//!   left (tracks, instruments, programs, rituals), **Abraxas** at the right.
//!
//! Contour's rules hold: paper and ink, red only for live work, blue for
//! information and selection, moss and amber for states, and never a state by
//! colour alone.

mod arrange;
pub(crate) mod atlas;
mod browser;
mod chain;
pub(crate) mod command;
pub(crate) mod control;
mod detail;
mod editor;
pub(crate) mod insert;
mod insights;
mod mixer;
mod monitor;
mod session;
mod shell;
mod stalls;
pub(crate) mod tempo;
mod transport;

use std::collections::{BTreeSet, HashSet};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use kaos_core::tokens::Usage;
use kaos_universe::chronicle::{Chronicle, Fact};
use kaos_universe::simulation::Key;
use kaos_universe::universes::Universe;
use serde_json::Value;

use super::{tree, Studio, World};
use crate::theme::{Ink, State};

/// How often the chronicle of every Aeon is read again, off the window.
const FACTS_EVERY: Duration = Duration::from_secs(5);
/// The most facts kept for one Aeon: a week of a busy one, in a few hundred KB.
const FACTS_PER_AEON: usize = 2_500;

/// Which interface the Multiverse tab is drawn in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Interface {
    #[default]
    Classic,
    Loom,
}

impl Interface {
    pub(crate) const ALL: [Self; 2] = [Self::Loom, Self::Classic];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Loom => "Loom",
        }
    }

    pub(crate) fn about(self) -> &'static str {
        match self {
            Self::Classic => "Home and the docked Workspace, as you arranged them",
            Self::Loom => {
                "One console: vitals, strata, the Weave, Census and Rites, Abraxas beside"
            }
        }
    }

    pub(crate) fn saved(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Loom => "loom",
        }
    }

    pub(crate) fn restored(text: &str) -> Self {
        match text {
            "loom" => Self::Loom,
            _ => Self::Classic,
        }
    }
}

/// What the main area shows: the timeline, or the console.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Page {
    Arrange,
    Session,
    Mixer,
    Editor,
    /// The Pleroma live: figures, charts, live turns, failures, hosts.
    Monitor,
}

/// What the panel under the main area shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Bottom {
    Devices,
    Clip,
    Events,
    Rites,
    Insights,
    Log,
    Details,
    /// The chain of clocks above the selection.
    Time,
    /// Every stalled being and the fix its reason names.
    Stalls,
}

impl Bottom {
    pub(super) const ALL: [Self; 9] = [
        Self::Devices,
        Self::Clip,
        Self::Events,
        Self::Rites,
        Self::Insights,
        Self::Log,
        Self::Details,
        Self::Time,
        Self::Stalls,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Devices => "Devices",
            Self::Clip => "Clip",
            Self::Events => "Events",
            Self::Rites => "Rites",
            Self::Insights => "Insights",
            Self::Log => "Log",
            Self::Details => "Details",
            Self::Time => "Chain",
            Self::Stalls => "Stalls",
        }
    }

    pub(super) fn about(self) -> &'static str {
        match self {
            Self::Devices => "The selected track's chain: its instrument (model), its Rebis programs, its Aeon's laws",
            Self::Clip => "The selected turn: when it started, how it ended, and its controls",
            Self::Events => "Every chronicle event in the selection, or in view",
            Self::Rites => "Rebis waiting for your consent, applied castings, and the programs Angels run",
            Self::Insights => "How the Pleroma is performing: turn lengths, failure rates, throughput by hour, where the tokens go",
            Self::Log => "The background host's dispatch log, live",
            Self::Details => "Everything Classic's Detail inspector shows for the selection",
            Self::Time => "The chain of clocks above the selection: each rate, how they multiply, who may bend them",
            Self::Stalls => "Every being that waits on something nobody is doing, and the one fix its reason names",
        }
    }
}

/// What the browser lists.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Shelf {
    Tracks,
    Instruments,
    Programs,
    Rituals,
    /// The focused Aeon's imaginary space: `{ … }` notes and `(imagine …)`
    /// drafts, never cast.
    Imaginary,
    /// Imaginary planes: worlds that run and are never kept.
    Planes,
    /// Who brought forth whom: the begettings, each one's depth and time
    /// window, and the Pleroma's steward.
    Lineage,
}

/// Which bodies the strata list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Filter {
    All,
    Working,
    Attention,
}

/// An Angel's state as the console draws it. Ordered by how much it asks of
/// the reader, so a summary can lead with the loudest.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub(super) enum Cell {
    Failed,
    Working,
    Waiting,
    Held,
    Idle,
}

impl Cell {
    pub(super) const ALL: [Self; 5] = [
        Self::Working,
        Self::Waiting,
        Self::Held,
        Self::Failed,
        Self::Idle,
    ];

    fn of(being: &kaos_universe::cosmos::Being) -> Self {
        if being.status == "failed" {
            Self::Failed
        } else if being.paused || being.held {
            Self::Held
        } else if being.working() {
            Self::Working
        } else if being.busy() {
            Self::Waiting
        } else {
            Self::Idle
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Working => "at work",
            Self::Waiting => "waiting",
            Self::Held => "held",
            Self::Failed => "failed",
            Self::Idle => "idle",
        }
    }

    pub(super) fn colour(self, k: Ink) -> Color32 {
        match self {
            Self::Working => k.accent,
            Self::Waiting | Self::Held => k.warning(),
            Self::Failed => k.danger,
            Self::Idle => k.control(),
        }
    }

    /// Whether a person is the next thing this body is waiting for.
    fn needs_you(self) -> bool {
        matches!(self, Self::Failed | Self::Held)
    }
}

/// One Angel, as every lens reads it.
#[derive(Clone, Debug)]
pub(super) struct Angel {
    pub(super) key: Key,
    pub(super) id: u64,
    pub(super) name: String,
    pub(super) task: String,
    pub(super) model: String,
    pub(super) status: String,
    pub(super) cell: Cell,
    pub(super) manager: bool,
    /// The being it reports to, by id: `None` for the Archon's own lead.
    /// What builds its chain of clocks without reading the household again.
    #[allow(dead_code)]
    pub(super) boss: Option<u64>,
    pub(super) program: bool,
    pub(super) permanent: bool,
    pub(super) queued: usize,
    pub(super) spend: Usage,
}

/// One Archon and its household.
#[derive(Clone, Debug)]
pub(super) struct Archon {
    pub(super) key: Key,
    pub(super) id: String,
    pub(super) name: String,
    pub(super) universe: String,
    pub(super) root: std::path::PathBuf,
    /// Armed: the God coordinates on its own (Auto).
    pub(super) auto: bool,
    /// Muted: new work is held.
    pub(super) held: bool,
    /// Its Rebis programs, newest last: the inserts on its strip.
    pub(super) programs: Vec<String>,
    pub(super) angels: Vec<Angel>,
    pub(super) spend: Usage,
}

/// One Aeon and its Archons.
#[derive(Clone, Debug)]
pub(super) struct Aeon {
    pub(super) key: Key,
    pub(super) id: String,
    pub(super) name: String,
    pub(super) archons: Vec<Archon>,
    pub(super) spend: Usage,
}

/// How many of a set of Angels are in each state.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) struct Counts([usize; 5]);

impl Counts {
    fn add(&mut self, cell: Cell) {
        self.0[Cell::ALL.iter().position(|c| *c == cell).unwrap_or(4)] += 1;
    }

    pub(super) fn of(&self, cell: Cell) -> usize {
        self.0[Cell::ALL.iter().position(|c| *c == cell).unwrap_or(4)]
    }

    pub(super) fn total(&self) -> usize {
        self.0.iter().sum()
    }
}

impl Archon {
    pub(super) fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        for angel in &self.angels {
            counts.add(angel.cell);
        }
        counts
    }
}

impl Aeon {
    pub(super) fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        for angel in self.archons.iter().flat_map(|a| &a.angels) {
            counts.add(angel.cell);
        }
        counts
    }
}

/// The open Pleroma, shaped for the console and rebuilt only when what it is
/// read from has moved.
#[derive(Default)]
pub(super) struct Model {
    pub(super) aeons: Vec<Aeon>,
    stamp: u64,
}

impl Model {
    pub(super) fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        for angel in self.angels() {
            counts.add(angel.cell);
        }
        counts
    }

    pub(super) fn angels(&self) -> impl Iterator<Item = &Angel> {
        self.aeons
            .iter()
            .flat_map(|aeon| &aeon.archons)
            .flat_map(|archon| &archon.angels)
    }

    pub(super) fn archon(&self, id: &str) -> Option<&Archon> {
        self.aeons
            .iter()
            .flat_map(|aeon| &aeon.archons)
            .find(|archon| archon.id == id)
    }

    #[cfg(test)]
    pub(super) fn archons(&self) -> usize {
        self.aeons.iter().map(|aeon| aeon.archons.len()).sum()
    }

    pub(super) fn spend(&self) -> Usage {
        self.aeons
            .iter()
            .fold(Usage::default(), |sum, aeon| sum + aeon.spend)
    }

    /// The Aeon a fact belongs to, by id, as the weave lays its bands out.
    pub(super) fn aeon_index(&self, universe: &str) -> Option<usize> {
        self.aeons.iter().position(|aeon| aeon.id == universe)
    }

    /// Every body in strata order: each Aeon, then each of its Archons
    /// followed by its Angels. What a Shift-click picks a range of.
    pub(super) fn order(&self) -> Vec<Key> {
        let mut out = Vec::new();
        for aeon in &self.aeons {
            out.push(aeon.key.clone());
            for archon in &aeon.archons {
                out.push(archon.key.clone());
                out.extend(archon.angels.iter().map(|angel| angel.key.clone()));
            }
        }
        out
    }

    /// Whether a key names a body in the model.
    pub(super) fn holds(&self, key: &Key) -> bool {
        match key {
            Key::Universe(id) => self.aeons.iter().any(|aeon| &aeon.id == id),
            Key::God(god) => self.archon(god).is_some(),
            Key::Being(god, id) => self
                .archon(god)
                .is_some_and(|a| a.angels.iter().any(|angel| angel.id == *id)),
            Key::Law(..) => false,
        }
    }
}

/// A cheap fingerprint of what the model is built from: the households are
/// shared `Arc`s that are replaced whenever a God is re-read, so their
/// addresses and stamps move exactly when the model has to.
fn stamp(universes: &[(Universe, Value)], world: &World, grove: &tree::Grove) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for (universe, _) in universes {
        universe.id.hash(&mut hasher);
        universe.name.hash(&mut hasher);
    }
    for god in &world.gods {
        (std::sync::Arc::as_ptr(god) as usize).hash(&mut hasher);
        god.updated.hash(&mut hasher);
    }
    grove.roots.len().hash(&mut hasher);
    (grove.roots.as_ptr() as usize).hash(&mut hasher);
    hasher.finish()
}

/// Every Angel the grove says is animated by a Rebis program.
fn programs(grove: &tree::Grove) -> HashSet<(String, u64)> {
    fn walk(limb: &tree::Limb, out: &mut HashSet<(String, u64)>) {
        if let (Some(Key::Being(god, id)), Some(_)) = (&limb.spot.key, &limb.program) {
            out.insert((god.clone(), *id));
        }
        for child in &limb.children {
            walk(child, out);
        }
    }
    let mut out = HashSet::new();
    for root in &grove.roots {
        walk(root, &mut out);
    }
    out
}

fn model_of(universes: &[(Universe, Value)], world: &World, grove: &tree::Grove) -> Model {
    let animated = programs(grove);
    let mut aeons: Vec<Aeon> = universes
        .iter()
        .map(|(universe, _)| Aeon {
            key: Key::Universe(universe.id.clone()),
            id: universe.id.clone(),
            name: universe.name.clone(),
            archons: Vec::new(),
            spend: Usage::default(),
        })
        .collect();
    for god in &world.gods {
        let index = match aeons.iter().position(|aeon| aeon.id == god.universe) {
            Some(index) => index,
            None => {
                aeons.push(Aeon {
                    key: Key::Universe(god.universe.clone()),
                    id: god.universe.clone(),
                    name: god.universe.clone(),
                    archons: Vec::new(),
                    spend: Usage::default(),
                });
                aeons.len() - 1
            }
        };
        let mut angels: Vec<Angel> = god
            .beings
            .iter()
            .map(|being| Angel {
                key: Key::Being(god.id.clone(), being.id),
                id: being.id,
                name: being.name.clone(),
                task: being.task.clone(),
                model: being.model.clone(),
                status: being.status.clone(),
                cell: Cell::of(being),
                manager: being.role == "manager" || being.manager.is_none(),
                boss: being.manager,
                program: animated.contains(&(god.id.clone(), being.id)),
                permanent: being.vigil.is_some(),
                queued: being.queued,
                spend: being.tokens,
            })
            .collect();
        // The household reads top-down: whoever leads it first.
        angels.sort_by_key(|angel| {
            (
                !angel.manager,
                matches!(angel.key, Key::Being(_, id) if id > 0),
                angel.name.clone(),
            )
        });
        let spend = angels.iter().fold(Usage::default(), |sum, a| sum + a.spend);
        let aeon = &mut aeons[index];
        aeon.spend = aeon.spend + spend;
        aeon.archons.push(Archon {
            key: Key::God(god.id.clone()),
            id: god.id.clone(),
            name: god.name.clone(),
            universe: god.universe.clone(),
            root: god.root.clone(),
            auto: god.auto,
            held: god.held,
            programs: god.programs.clone(),
            angels,
            spend,
        });
    }
    for aeon in &mut aeons {
        aeon.archons
            .sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    }
    Model { aeons, stamp: 0 }
}

/// The console's own state: what the reader chose, and what it keeps read.
pub(crate) struct Loom {
    pub(super) page: Page,
    pub(super) bottom: Bottom,
    pub(super) shelf: Shelf,
    pub(super) browser: bool,
    /// Whether the panel under the main area stands open.
    pub(super) detail: bool,
    filter: Filter,
    query: String,
    /// Aeons folded shut, by id: in the strata and as folder tracks.
    pub(super) folded: HashSet<String>,
    /// Archons opened to their Angel lanes, by God id.
    pub(super) opened: HashSet<String>,
    /// Archons soloed: only they are shown, in the arrangement and mixer.
    pub(super) solo: HashSet<String>,
    pub(super) model: Model,
    pub(super) facts: Vec<Fact>,
    reading: Option<Receiver<Vec<Fact>>>,
    read_at: Option<Instant>,
    /// Which multiverse the facts were read for.
    read_for: String,
    pub(super) arrange: arrange::View,
    pub(super) session: arrange::Session,
    pub(super) meters: mixer::Meters,
    pub(super) transport: transport::Gauges,
    /// The instrument picked in the browser, waiting to be loaded.
    pub(super) instrument: Option<String>,
    pub(super) instrument_query: String,
    /// The model typed into the Devices instrument, before Load.
    pub(super) device_model: String,
    /// The Editor page: the Rebis being written, and its plan.
    pub(super) editor: editor::Editor,
    /// The Session view's slot cursor and the scenes it lists.
    pub(super) launcher: session::Launcher,
    /// The application chrome: the palette, the overlays, Abraxas's panel.
    pub(super) shell: shell::Chrome,
    /// Insights' cached figures and the host log's tail.
    pub(super) insights: insights::Insights,
    /// The Monitor's window, its samples of the live figures, its board.
    pub(super) monitor: monitor::Monitor,
    /// The open Pleroma as one picture, read off the window: borrow it per
    /// frame, never keep it.
    pub(crate) atlas: Option<Arc<kaos_universe::atlas::Atlas>>,
    pub(crate) atlas_reader: atlas::Reader,
    /// The tempo popover, while it is open.
    pub(crate) tempo: Option<tempo::Popover>,
    /// What the Loom did that Ctrl+Z can take back.
    pub(crate) ledger: command::Ledger,
    /// Bodies picked together (Ctrl- and Shift-click), beside the one
    /// selected; what a batch acts on. Pruned when the model is rebuilt.
    pub(crate) picked: BTreeSet<Key>,
    /// Batches over the picked, and the steward read for the Lineage shelf.
    pub(crate) control: control::Control,
    /// The Chain panel's own state: the clock it looks into, a pending
    /// "Restore all".
    pub(super) chain: chain::Panel,
    /// The stall desk: who waits on what, read off the window.
    pub(crate) stalls: stalls::Desk,
    /// The Insert menu's composer, while one is open.
    pub(super) insert: insert::Composer,
    /// The Devices panel's Fate and hint-grant drafts.
    pub(super) devices: detail::Drafts,
}

impl Default for Loom {
    fn default() -> Self {
        Self {
            page: Page::Arrange,
            bottom: Bottom::Devices,
            shelf: Shelf::Tracks,
            browser: true,
            detail: true,
            filter: Filter::All,
            query: String::new(),
            folded: HashSet::new(),
            opened: HashSet::new(),
            solo: HashSet::new(),
            model: Model::default(),
            facts: Vec::new(),
            reading: None,
            read_at: None,
            read_for: String::new(),
            arrange: arrange::View::default(),
            session: arrange::Session::default(),
            meters: mixer::Meters::default(),
            transport: transport::Gauges::default(),
            instrument: None,
            instrument_query: String::new(),
            device_model: String::new(),
            editor: editor::Editor::default(),
            launcher: session::Launcher::default(),
            shell: shell::Chrome::default(),
            insights: insights::Insights::default(),
            monitor: monitor::Monitor::default(),
            atlas: None,
            atlas_reader: atlas::Reader::default(),
            tempo: None,
            ledger: command::Ledger::default(),
            picked: BTreeSet::new(),
            control: control::Control::default(),
            chain: chain::Panel::default(),
            stalls: stalls::Desk::default(),
            insert: insert::Composer::default(),
            devices: detail::Drafts::default(),
        }
    }
}

impl Loom {
    /// Bring the model and the facts up to what the place holds. Cheap when
    /// nothing moved: one fingerprint over the households.
    fn refresh(
        &mut self,
        open: &str,
        universes: &[(Universe, Value)],
        world: &World,
        grove: &tree::Grove,
        wake: Option<&egui::Context>,
    ) {
        let now = stamp(universes, world, grove);
        if now != self.model.stamp {
            self.model = model_of(universes, world, grove);
            self.model.stamp = now;
            let model = &self.model;
            self.picked.retain(|key| model.holds(key));
        }
        self.session.follow(&self.model, &self.facts);
        self.meters.follow(&self.session, &self.facts);
        self.monitor.sample(&self.model);
        if let Some(reading) = &self.reading {
            if let Ok(facts) = reading.try_recv() {
                self.facts = facts;
                self.reading = None;
            }
        }
        if self.read_for != open {
            self.read_for = open.to_string();
            self.facts.clear();
            self.read_at = None;
            self.reading = None;
        }
        let due = self.read_at.is_none_or(|at| at.elapsed() >= FACTS_EVERY);
        if due && self.reading.is_none() && !universes.is_empty() {
            self.read_at = Some(Instant::now());
            let sources: Vec<Universe> = universes.iter().map(|(u, _)| u.clone()).collect();
            let (send, receive) = channel();
            let wake = wake.cloned();
            std::thread::spawn(move || {
                let mut facts: Vec<Fact> = sources
                    .iter()
                    .flat_map(|universe| {
                        let mut facts = Chronicle::open(universe).recent(FACTS_PER_AEON);
                        // A chronicle a bond carried over still names its
                        // own universe; this band is the one it was read in.
                        for fact in &mut facts {
                            if fact.universe.is_empty() {
                                fact.universe.clone_from(&universe.id);
                            }
                        }
                        facts
                    })
                    .collect();
                facts.sort_by_key(|fact| fact.at);
                let _ = send.send(facts);
                if let Some(wake) = wake {
                    wake.request_repaint();
                }
            });
            self.reading = Some(receive);
        }
    }

    /// Whether an Archon is shown: every one, unless some are soloed.
    pub(super) fn audible(&self, archon: &str) -> bool {
        self.solo.is_empty() || self.solo.contains(archon)
    }

    /// Whether a body passes the strata's filter and search.
    fn admits(&self, angel: &Angel) -> bool {
        let filtered = match self.filter {
            Filter::All => true,
            Filter::Working => matches!(angel.cell, Cell::Working | Cell::Waiting),
            Filter::Attention => angel.cell.needs_you(),
        };
        filtered && self.matches(&[&angel.name, &angel.task, &angel.model])
    }

    fn matches(&self, fields: &[&str]) -> bool {
        let query = self.query.trim().to_lowercase();
        query.is_empty()
            || query.split_whitespace().all(|needle| {
                fields
                    .iter()
                    .any(|field| field.to_lowercase().contains(needle))
            })
    }
}

/// Now, in ms since the epoch.
pub(super) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// What a fact is, as the weave threads it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Thread {
    /// Work handed out or started.
    Work,
    /// Work that came back: answered, verified, reported.
    Outcome,
    /// Work that came back failed.
    Failure,
    /// The Pleroma changed: a rite, a charge, a decree, a founding.
    Rite,
}

impl Thread {
    pub(super) fn of(verb: &str) -> Self {
        let verb = verb.to_lowercase();
        let starts = |words: &[&str]| words.iter().any(|w| verb.starts_with(w));
        if starts(&["fail", "error", "refus", "timed", "crash", "reject"]) {
            Self::Failure
        } else if starts(&[
            "charg",
            "resum",
            "decree",
            "found",
            "consecrat",
            "proclaim",
            "amend",
            "wove",
            "repeal",
            "summon",
            "dissolv",
            "emanat",
            "bond",
            "link",
            "pause",
            "hold",
            "releas",
            "steward",
            "cast",
            "appl",
            "rite",
            "bent",
            "imagin",
            "woke",
        ]) {
            Self::Rite
        } else if starts(&[
            "dispatch", "invok", "start", "ask", "brief", "rout", "trial", "queue",
        ]) {
            Self::Work
        } else {
            Self::Outcome
        }
    }

    pub(super) fn colour(self, k: Ink) -> Color32 {
        match self {
            Self::Work => k.mid,
            Self::Outcome => k.success(),
            Self::Failure => k.danger,
            Self::Rite => k.secondary,
        }
    }
}

/// A short count with its noun, singular when it is one.
pub(super) fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Tokens, briefly: what the console shows where a person would read a price.
pub(super) fn spent(usage: Usage) -> String {
    if usage.is_empty() {
        "—".into()
    } else {
        usage.detailed_summary()
    }
}

/// Paint one Angel's cell: its state in a shape, so it never reads by colour
/// alone. A program Angel is a diamond, a leader carries a ring, a permanent
/// one a notch.
pub(super) fn paint_cell(painter: &egui::Painter, rect: Rect, angel: &Angel, k: Ink, pulse: f32) {
    let colour = angel.cell.colour(k);
    let centre = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    let outline = |points: Vec<Pos2>, fill: Color32, stroke: Stroke| {
        painter.add(egui::Shape::convex_polygon(points, fill, stroke));
    };
    let shape = |inset: f32| -> Vec<Pos2> {
        let r = r - inset;
        if angel.program {
            vec![
                centre + Vec2::new(0.0, -r),
                centre + Vec2::new(r, 0.0),
                centre + Vec2::new(0.0, r),
                centre + Vec2::new(-r, 0.0),
            ]
        } else {
            let half = Vec2::splat(r * 0.86);
            let b = Rect::from_center_size(centre, half * 2.0);
            vec![
                b.left_top(),
                b.right_top(),
                b.right_bottom(),
                b.left_bottom(),
            ]
        }
    };
    match angel.cell {
        Cell::Working => {
            if pulse > 0.0 {
                let glow = Rect::from_center_size(centre, Vec2::splat(r * 2.0 + 6.0 * pulse));
                painter.rect_filled(
                    glow,
                    3.0,
                    crate::theme::blend(k.ground, k.accent, 0.25 * (1.0 - pulse)),
                );
            }
            outline(shape(0.0), colour, Stroke::NONE);
        }
        Cell::Failed => {
            outline(shape(0.0), colour, Stroke::NONE);
            let d = r * 0.42;
            let s = Stroke::new(1.6, k.on_accent());
            painter.line_segment([centre + Vec2::new(-d, -d), centre + Vec2::new(d, d)], s);
            painter.line_segment([centre + Vec2::new(-d, d), centre + Vec2::new(d, -d)], s);
        }
        Cell::Held => {
            outline(shape(0.0), k.wash(State::Warning), Stroke::new(1.4, colour));
            let d = r * 0.3;
            let s = Stroke::new(1.6, colour);
            painter.line_segment(
                [
                    centre + Vec2::new(-d, -r * 0.4),
                    centre + Vec2::new(-d, r * 0.4),
                ],
                s,
            );
            painter.line_segment(
                [
                    centre + Vec2::new(d, -r * 0.4),
                    centre + Vec2::new(d, r * 0.4),
                ],
                s,
            );
        }
        Cell::Waiting => {
            outline(shape(0.0), k.wash(State::Warning), Stroke::new(1.4, colour));
            painter.circle_filled(centre, r * 0.26, colour);
        }
        Cell::Idle => {
            outline(shape(0.5), Color32::TRANSPARENT, Stroke::new(1.2, colour));
        }
    }
    if angel.manager {
        painter.circle_stroke(centre, r + 2.5, Stroke::new(1.0, k.mid));
    }
    if angel.permanent {
        let corner = rect.right_top();
        painter.add(egui::Shape::convex_polygon(
            vec![
                corner,
                corner + Vec2::new(-r * 0.7, 0.0),
                corner + Vec2::new(0.0, r * 0.7),
            ],
            k.ink,
            Stroke::NONE,
        ));
    }
}

/// The slow breath of live work: 0 → 1 → 0 over two seconds.
pub(super) fn pulse(ui: &egui::Ui) -> f32 {
    let t = ui.input(|i| i.time) as f32;
    (t * std::f32::consts::PI * 0.5).sin().abs()
}

/// One horizontal bar split by state, in the state colours.
pub(super) fn state_bar(painter: &egui::Painter, rect: Rect, counts: Counts, k: Ink) {
    let total = counts.total();
    painter.rect_filled(rect, 1.5, k.fill);
    if total == 0 {
        return;
    }
    let mut x = rect.left();
    for cell in Cell::ALL {
        let n = counts.of(cell);
        if n == 0 {
            continue;
        }
        let w = rect.width() * n as f32 / total as f32;
        let part = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(w, rect.height()));
        let colour = if cell == Cell::Idle {
            crate::theme::blend(k.fill, k.mid, 0.35)
        } else {
            cell.colour(k)
        };
        painter.rect_filled(part, 0.0, colour);
        x += w;
    }
}

/// A segmented control: one choice of a few, the chosen one on a raised
/// surface. Returns the clicked option.
pub(super) fn segmented<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    k: Ink,
    options: &[(T, &str, &str)],
    chosen: T,
) -> Option<T> {
    let mut picked = None;
    let font = FontId::proportional(12.5);
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, label, _)| {
            ui.painter()
                .layout_no_wrap(label.to_string(), font.clone(), k.ink)
                .size()
                .x
                + 22.0
        })
        .collect();
    let size = Vec2::new(widths.iter().sum::<f32>() + 4.0, 28.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, 7.0, k.fill);
    let mut x = rect.left() + 2.0;
    for ((value, label, about), width) in options.iter().zip(widths) {
        let part = Rect::from_min_size(
            Pos2::new(x, rect.top() + 2.0),
            Vec2::new(width, rect.height() - 4.0),
        );
        let response = ui
            .interact(part, ui.id().with(("segment", label)), Sense::click())
            .on_hover_text(*about);
        let on = *value == chosen;
        if on {
            ui.painter()
                .rect(part, 5.0, k.chrome, Stroke::new(1.0, k.rule));
        } else if response.hovered() {
            ui.painter()
                .rect_filled(part, 5.0, crate::theme::blend(k.fill, k.chrome, 0.5));
        }
        ui.painter().text(
            part.center(),
            Align2::CENTER_CENTER,
            *label,
            if on {
                kaos_system::ui::theme::medium(12.5)
            } else {
                font.clone()
            },
            if on { k.ink } else { k.mid },
        );
        if response.clicked() {
            picked = Some(*value);
        }
        x += width;
    }
    picked
}

impl Studio {
    /// The Multiverse tab in the Loom interface.
    pub(super) fn loom_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let open = self.open.id.clone();
        self.loom.refresh(
            &open,
            &self.universes,
            &self.world,
            &self.grove,
            self.wake.as_ref(),
        );
        let pleroma = self.open.clone();
        let loom = &mut self.loom;
        loom.atlas_reader.follow(
            &mut loom.atlas,
            &pleroma,
            &self.universes,
            &self.world.gods,
            self.wake.as_ref(),
        );
        self.loom_stalls_follow();
        let live = self.loom.model.counts().of(Cell::Working) > 0 || self.abraxas_active();
        if live {
            // Live work moves the playhead and the meters; a still Pleroma
            // costs no frames.
            ui.ctx().request_repaint_after(Duration::from_millis(120));
        }
        self.loom_keys(ui);
        self.loom_menu(ui, ink);
        self.loom_transport(ui, ink);
        let chrome = egui::Frame::none()
            .fill(ink.chrome)
            .inner_margin(egui::Margin::symmetric(12.0, 10.0));
        // The status bar runs the whole width, under the side panels too.
        egui::TopBottomPanel::bottom(ui.id().with("loom-status"))
            .resizable(false)
            .exact_height(24.0)
            .frame(
                egui::Frame::none()
                    .fill(ink.chrome)
                    .inner_margin(egui::Margin::symmetric(12.0, 3.0)),
            )
            .show_inside(ui, |ui| self.loom_status(ui, ink));
        if self.loom.browser {
            egui::SidePanel::left(ui.id().with("loom-browser"))
                .resizable(true)
                .default_width(272.0)
                .width_range(210.0..=440.0)
                .frame(chrome)
                .show_inside(ui, |ui| self.loom_browser(ui, ink));
        }
        if self.loom.shell.abraxas {
            egui::SidePanel::right(ui.id().with("loom-abraxas"))
                .resizable(true)
                .default_width(380.0)
                .width_range(300.0..=680.0)
                .frame(chrome)
                .show_inside(ui, |ui| {
                    ui.set_min_height(ui.available_height());
                    self.abraxas_panel_body(ui, ink)
                });
        }
        if self.loom.detail {
            egui::TopBottomPanel::bottom(ui.id().with("loom-detail"))
                .resizable(true)
                .default_height(chain::detail_height())
                .height_range(120.0..=640.0)
                .frame(
                    egui::Frame::none()
                        .fill(ink.chrome)
                        .inner_margin(egui::Margin::symmetric(14.0, 8.0)),
                )
                .show_inside(ui, |ui| self.loom_detail(ui, ink));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(ink.ground))
            .show_inside(ui, |ui| match self.loom.page {
                Page::Arrange => self.loom_arrange(ui, ink),
                Page::Session => self.loom_session(ui, ink),
                Page::Mixer => self.loom_mixer(ui, ink),
                Page::Editor => self.loom_editor(ui, ink),
                Page::Monitor => self.loom_monitor(ui, ink),
            });
        self.loom_overlays(ui.ctx(), ink);
    }

    /// The workstation's keys. Every one is an entry in the shell's action
    /// table, so the menus, the palette, the shortcuts overlay and the keys
    /// themselves cannot drift apart: Space plays and pauses, Tab flips
    /// arrangement and mixer, F and Home follow the playhead, B shows the
    /// browser, M, S and A mute, solo and arm the selected track, 1–7 pick the
    /// panel under the main area, Ctrl+K searches every action and F1 lists
    /// them all.
    fn loom_keys(&mut self, ui: &egui::Ui) {
        self.loom_shortcuts(ui.ctx());
    }

    /// The Archon the selection is in, if any.
    pub(super) fn loom_selected_archon(&self) -> Option<String> {
        match &self.selected {
            Some(Key::God(god) | Key::Being(god, _)) => Some(god.clone()),
            _ => self.trail.god.clone(),
        }
    }

    /// Mute: hold an Archon's new work, or release it. The God obeys it from
    /// its own workspace, as the Classic controls do.
    pub(super) fn loom_mute(&mut self, archon: &str) {
        let Some(found) = self.loom.model.archon(archon) else {
            return;
        };
        let held = found.held;
        if self
            .issue(command::Command::Hold {
                archon: archon.to_string(),
                on: !held,
            })
            .is_ok()
        {
            self.stale();
        }
    }

    /// Solo: show only the soloed Archons. A view, not an order — nothing
    /// else stops running.
    pub(super) fn loom_solo(&mut self, archon: &str) {
        if !self.loom.solo.remove(archon) {
            self.loom.solo.insert(archon.to_string());
        }
    }

    /// Arm: switch an Archon's Auto, so it coordinates without asking.
    pub(super) fn loom_arm(&mut self, archon: &str) {
        let Some(found) = self.loom.model.archon(archon) else {
            return;
        };
        let auto = found.auto;
        if self
            .issue(command::Command::Auto {
                archon: archon.to_string(),
                on: !auto,
            })
            .is_ok()
        {
            self.stale();
        }
    }

    /// Select a body everywhere at once: the strata, the lenses, the focus,
    /// and the Classic chain, which walks to the same place.
    pub(super) fn loom_select(&mut self, key: Key) {
        self.walk_to(&key);
        if let Key::Being(god, _) = &key {
            self.loom.opened.insert(god.clone());
        }
        self.selected = Some(key);
        self.view_dirty = true;
    }

    /// A click on a body, with the keys held: Ctrl adds it to the picked
    /// set or takes it out, Shift picks every body from the selection to it
    /// in strata order, and a plain click selects it alone. The selection
    /// follows the click whenever the body ends up picked or alone.
    pub(crate) fn loom_pick(&mut self, key: Key, modifiers: egui::Modifiers) {
        if modifiers.command || modifiers.ctrl {
            if self.loom.picked.is_empty() {
                if let Some(selected) = self.selected.clone().filter(|s| *s != key) {
                    self.loom.picked.insert(selected);
                }
            }
            if self.loom.picked.remove(&key) {
                return;
            }
            self.loom.picked.insert(key.clone());
            self.loom_select(key);
        } else if modifiers.shift {
            let order = self.loom.model.order();
            let to = order.iter().position(|k| *k == key);
            let from = self
                .selected
                .as_ref()
                .and_then(|s| order.iter().position(|k| k == s));
            if let (Some(a), Some(b)) = (from, to) {
                let (a, b) = (a.min(b), a.max(b));
                self.loom.picked.extend(order[a..=b].iter().cloned());
            } else {
                self.loom.picked.insert(key.clone());
            }
            self.loom_select(key);
        } else {
            self.loom.picked.clear();
            self.loom_select(key);
        }
    }

    fn loom_selected(&self, key: &Key) -> bool {
        if self.loom.picked.contains(key) {
            return true;
        }
        match (key, &self.selected) {
            (key, Some(selected)) if key == selected => true,
            // Walking the chain sets the trail, not always the selection.
            (Key::Universe(id), None) => {
                self.trail.universe.as_deref() == Some(id.as_str()) && self.trail.god.is_none()
            }
            _ => false,
        }
    }

    /// The strata: search, a filter, and the outline of the Pleroma.
    pub(super) fn loom_strata(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let counts = self.loom.model.counts();
        ui.add(
            egui::TextEdit::singleline(&mut self.loom.query)
                .id_salt("loom-strata-search")
                .hint_text("Find an Aeon, Archon or Angel")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(6.0);
        let attention = counts.of(Cell::Failed) + counts.of(Cell::Held);
        let moving = counts.of(Cell::Working) + counts.of(Cell::Waiting);
        let all = format!("All {}", counts.total());
        let work = format!("Moving {moving}");
        let you = format!("Needs you {attention}");
        if let Some(filter) = segmented(
            ui,
            ink,
            &[
                (Filter::All, &all, "Every body in the Pleroma"),
                (
                    Filter::Working,
                    &work,
                    "Angels at work or with work waiting",
                ),
                (
                    Filter::Attention,
                    &you,
                    "Angels failed or held: they wait for a person",
                ),
            ],
            self.loom.filter,
        ) {
            self.loom.filter = filter;
        }
        ui.add_space(8.0);
        let filtering = self.loom.filter != Filter::All || !self.loom.query.trim().is_empty();
        let mut picked: Option<Key> = None;
        let mut fold: Option<String> = None;
        let mut open: Option<String> = None;
        let pulse = pulse(ui);
        egui::ScrollArea::vertical()
            .id_salt("loom-strata-list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let aeons = &self.loom.model.aeons;
                if aeons.is_empty() {
                    ui.add_space(12.0);
                    ui.label(RichText::new("No Aeon is here yet.").color(ink.mid));
                    return;
                }
                for aeon in aeons {
                    let admitted: Vec<(&Archon, Vec<&Angel>)> = aeon
                        .archons
                        .iter()
                        .map(|archon| {
                            let named = self.loom.matches(&[&archon.name]);
                            let angels: Vec<&Angel> = archon
                                .angels
                                .iter()
                                .filter(|angel| {
                                    self.loom.admits(angel)
                                        || (named && self.loom.filter == Filter::All)
                                })
                                .collect();
                            (archon, angels)
                        })
                        .filter(|(archon, angels)| {
                            !filtering
                                || !angels.is_empty()
                                || (self.loom.filter == Filter::All
                                    && self.loom.matches(&[&archon.name]))
                        })
                        .collect();
                    if filtering && admitted.is_empty() && !self.loom.matches(&[&aeon.name]) {
                        continue;
                    }
                    let shut = self.loom.folded.contains(&aeon.id) && !filtering;
                    let row = strata_row(
                        ui,
                        ink,
                        0,
                        &aeon.name,
                        &format!("{} · {}", aeon.archons.len(), aeon.counts().total()),
                        Some(!shut),
                        self.loom_selected(&aeon.key),
                        |painter, rect| state_bar(painter, rect, aeon.counts(), ink),
                    );
                    if row.toggled {
                        fold = Some(aeon.id.clone());
                    } else if row.response.clicked() {
                        picked = Some(aeon.key.clone());
                    }
                    if shut {
                        continue;
                    }
                    for (archon, angels) in admitted {
                        let Key::God(god) = &archon.key else { continue };
                        let expanded =
                            self.loom.opened.contains(god) || (filtering && !angels.is_empty());
                        let counts = archon.counts();
                        let row = strata_row(
                            ui,
                            ink,
                            1,
                            &archon.name,
                            &counts.total().to_string(),
                            Some(expanded),
                            self.loom_selected(&archon.key),
                            |painter, rect| {
                                // A strip of its Angels, one tick each.
                                let n = archon.angels.len().min(18);
                                let step = (rect.width() / 18.0).min(6.0);
                                for (i, angel) in archon.angels.iter().take(n).enumerate() {
                                    let x = rect.right() - step * (n - i) as f32;
                                    let tick = Rect::from_min_size(
                                        Pos2::new(x, rect.top() - 2.0),
                                        Vec2::new(step - 1.5, rect.height() + 4.0),
                                    );
                                    let colour = if angel.cell == Cell::Idle {
                                        crate::theme::blend(ink.fill, ink.mid, 0.35)
                                    } else {
                                        angel.cell.colour(ink)
                                    };
                                    painter.rect_filled(tick, 1.0, colour);
                                }
                            },
                        );
                        if row.toggled {
                            open = Some(god.clone());
                        } else if row.response.clicked() {
                            picked = Some(archon.key.clone());
                        }
                        if !expanded {
                            continue;
                        }
                        for angel in angels {
                            let selected = self.loom_selected(&angel.key);
                            let response = angel_row(ui, ink, angel, selected, pulse);
                            if response.clicked() {
                                picked = Some(angel.key.clone());
                            }
                        }
                    }
                }
            });
        if let Some(id) = fold {
            if !self.loom.folded.remove(&id) {
                self.loom.folded.insert(id);
            }
        }
        if let Some(god) = open {
            if !self.loom.opened.remove(&god) {
                self.loom.opened.insert(god);
            }
        }
        if let Some(key) = picked {
            let modifiers = ui.input(|i| i.modifiers);
            self.loom_pick(key, modifiers);
        }
    }

    /// Details: where the selection is, and everything Classic's Detail
    /// inspector can do to it.
    pub(super) fn loom_details(&mut self, ui: &mut egui::Ui, ink: Ink) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let mut path: Vec<String> = vec![self.open.name.clone()];
            if let Some(universe) = &self.trail.universe {
                path.push(
                    self.loom
                        .model
                        .aeons
                        .iter()
                        .find(|aeon| &aeon.id == universe)
                        .map_or_else(|| universe.clone(), |aeon| aeon.name.clone()),
                );
            }
            if let Some(god) = &self.trail.god {
                path.push(
                    self.world
                        .gods
                        .iter()
                        .find(|found| &found.id == god)
                        .map_or_else(|| god.clone(), |found| found.name.clone()),
                );
                if let Some(agent) = self.trail.agent {
                    let name = self
                        .world
                        .gods
                        .iter()
                        .find(|found| &found.id == god)
                        .and_then(|found| found.beings.iter().find(|b| b.id == agent))
                        .map_or_else(|| format!("agent {agent}"), |b| b.name.clone());
                    path.push(name);
                }
            }
            let last = path.len() - 1;
            for (n, step) in path.iter().enumerate() {
                if n > 0 {
                    ui.label(RichText::new("›").color(ink.faint));
                }
                ui.label(RichText::new(step).size(13.0).color(if n == last {
                    ink.ink
                } else {
                    ink.mid
                }));
            }
        });
        ui.add_space(6.0);
        crate::kit::rule(ui, ink);
        ui.add_space(6.0);
        egui::ScrollArea::vertical()
            .id_salt("loom-focus-body")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.push_id("loom-focus-detail", |ui| self.detail_panel(ui, ink));
            });
    }

    /// The Rites lens: the Rebis that changes the Pleroma, in the order a
    /// person meets it — waiting for them, then what was applied, then the
    /// programs Angels are animated by.
    pub(super) fn loom_rites(&mut self, ui: &mut egui::Ui, ink: Ink) {
        ui.set_max_width(ui.available_width().min(980.0));
        crate::kit::section(
            ui,
            ink,
            "Waiting for you",
            &match self.pending.as_ref() {
                Some(casting) => counted(casting.rites.len(), "rite", "rites"),
                None => "nothing waiting".into(),
            },
        );
        if let Some(casting) = self.pending.clone() {
            self.consent_ui(ui, ink, &casting);
        } else {
            ui.label(
                RichText::new(
                    "Abraxas writes changes to the Pleroma as Rebis rites. They wait here, \
                     read out in plain words with their source, until you apply them — or \
                     apply themselves when Auto-accept is on.",
                )
                .color(ink.mid)
                .size(13.0),
            );
        }
        if !self.staged.is_empty() || !self.waiting.is_empty() {
            ui.add_space(18.0);
            crate::kit::section(
                ui,
                ink,
                "Queued",
                &counted(self.staged.len() + self.waiting.len(), "plan", "plans"),
            );
            for (rite, why) in &self.staged {
                rite_line(ui, ink, rite, why);
            }
            for (casting, multiverse) in &self.waiting {
                ui.label(
                    RichText::new(format!(
                        "{} for {} · by {}",
                        counted(casting.rites.len(), "rite", "rites"),
                        multiverse.name,
                        casting.by
                    ))
                    .color(ink.mid),
                );
            }
        }
        ui.add_space(18.0);
        crate::kit::section(
            ui,
            ink,
            "Applied",
            &counted(self.accepted.len(), "casting", "castings"),
        );
        if self.accepted.is_empty() {
            ui.label(
                RichText::new("No rite has been applied in this session.")
                    .color(ink.mid)
                    .size(13.0),
            );
        }
        for (n, casting) in self.accepted.iter().rev().enumerate() {
            casting_card(ui, ink, n, casting);
        }
        ui.add_space(18.0);
        let mut programs: Vec<&tree::Limb> = Vec::new();
        fn animated<'a>(limb: &'a tree::Limb, out: &mut Vec<&'a tree::Limb>) {
            if limb.program.is_some() {
                out.push(limb);
            }
            for child in &limb.children {
                animated(child, out);
            }
        }
        for root in self
            .grove
            .roots
            .iter()
            .filter(|root| root.spot.multiverse == self.open.id)
        {
            animated(root, &mut programs);
        }
        crate::kit::section(
            ui,
            ink,
            "Programs",
            &counted(programs.len(), "animated Angel", "animated Angels"),
        );
        if programs.is_empty() {
            ui.label(
                RichText::new("No Angel here is animated by a Rebis program yet.")
                    .color(ink.mid)
                    .size(13.0),
            );
        }
        let mut picked = None;
        for (n, limb) in programs.into_iter().enumerate() {
            if program_card(ui, ink, n, limb) {
                picked = limb.spot.key.clone();
            }
        }
        if let Some(key) = picked {
            self.loom_select(key);
        }
    }
}

/// What a strata row reported.
struct Row {
    response: egui::Response,
    toggled: bool,
}

/// One row of the strata: a disclosure triangle when it has children, its
/// name, a note at the right, and a small picture of its state.
#[allow(clippy::too_many_arguments)]
fn strata_row(
    ui: &mut egui::Ui,
    k: Ink,
    depth: usize,
    name: &str,
    note: &str,
    open: Option<bool>,
    selected: bool,
    picture: impl FnOnce(&egui::Painter, Rect),
) -> Row {
    let height = if depth == 0 { 30.0 } else { 26.0 };
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let painter = ui.painter_at(rect);
    if selected {
        painter.rect_filled(rect, 5.0, k.wash(State::Info));
        painter.rect_filled(
            Rect::from_min_size(
                rect.left_top() + Vec2::new(0.0, 5.0),
                Vec2::new(2.0, height - 10.0),
            ),
            1.0,
            k.focus(),
        );
    } else if response.hovered() {
        painter.rect_filled(rect, 5.0, crate::theme::blend(k.chrome, k.fill, 0.6));
    }
    let indent = 6.0 + depth as f32 * 14.0;
    let mut toggled = false;
    if let Some(open) = open {
        let chevron = Rect::from_center_size(
            Pos2::new(rect.left() + indent + 6.0, rect.center().y),
            Vec2::splat(14.0),
        );
        let hit = ui.interact(
            chevron.expand(3.0),
            response.id.with("chevron"),
            Sense::click(),
        );
        toggled = hit.clicked();
        let c = chevron.center();
        let points = if open {
            vec![
                c + Vec2::new(-3.5, -1.5),
                c + Vec2::new(3.5, -1.5),
                c + Vec2::new(0.0, 2.5),
            ]
        } else {
            vec![
                c + Vec2::new(-1.5, -3.5),
                c + Vec2::new(2.5, 0.0),
                c + Vec2::new(-1.5, 3.5),
            ]
        };
        painter.add(egui::Shape::convex_polygon(
            points,
            if hit.hovered() { k.ink } else { k.mid },
            Stroke::NONE,
        ));
    }
    let text_left = rect.left() + indent + 18.0;
    let picture_width = if depth == 0 { 56.0 } else { 70.0 };
    let note_galley = painter.layout_no_wrap(note.to_string(), FontId::monospace(10.5), k.faint);
    let note_x = rect.right() - 8.0 - picture_width - 10.0 - note_galley.size().x;
    let font = if depth == 0 {
        kaos_system::ui::theme::medium(13.5)
    } else {
        FontId::proportional(13.0)
    };
    let room = (note_x - text_left - 6.0).max(10.0);
    let fits = ((room / 7.0) as usize).max(4);
    let name_galley = painter.layout_no_wrap(clip(name, fits), font, k.ink);
    painter.galley(
        Pos2::new(text_left, rect.center().y - name_galley.size().y * 0.5),
        name_galley,
        k.ink,
    );
    painter.galley(
        Pos2::new(note_x, rect.center().y - note_galley.size().y * 0.5),
        note_galley,
        k.faint,
    );
    let picture_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 8.0 - picture_width, rect.center().y - 2.5),
        Vec2::new(picture_width, 5.0),
    );
    picture(&painter, picture_rect);
    Row {
        response: response.on_hover_cursor(egui::CursorIcon::PointingHand),
        toggled,
    }
}

/// One Angel in the strata: its cell, its name and what it is on.
fn angel_row(
    ui: &mut egui::Ui,
    k: Ink,
    angel: &Angel,
    selected: bool,
    pulse: f32,
) -> egui::Response {
    let height = 24.0;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let painter = ui.painter_at(rect);
    if selected {
        painter.rect_filled(rect, 5.0, k.wash(State::Info));
        painter.rect_filled(
            Rect::from_min_size(
                rect.left_top() + Vec2::new(0.0, 5.0),
                Vec2::new(2.0, height - 10.0),
            ),
            1.0,
            k.focus(),
        );
    } else if response.hovered() {
        painter.rect_filled(rect, 5.0, crate::theme::blend(k.chrome, k.fill, 0.6));
    }
    let indent = 6.0 + 2.0 * 14.0 + 4.0;
    let cell = Rect::from_center_size(
        Pos2::new(rect.left() + indent + 5.0, rect.center().y),
        Vec2::splat(10.0),
    );
    paint_cell(
        &painter,
        cell,
        angel,
        k,
        if angel.cell == Cell::Working {
            pulse
        } else {
            0.0
        },
    );
    let left = cell.right() + 9.0;
    let name = painter.text(
        Pos2::new(left, rect.center().y),
        Align2::LEFT_CENTER,
        clip(&angel.name, 22),
        FontId::proportional(12.5),
        k.ink,
    );
    let doing = if angel.cell == Cell::Idle {
        String::new()
    } else {
        angel.cell.label().to_string()
    };
    painter.text(
        Pos2::new(rect.right() - 8.0, rect.center().y),
        Align2::RIGHT_CENTER,
        &doing,
        FontId::proportional(11.0),
        angel.cell.colour(k),
    );
    let task_left = name.right() + 8.0;
    let task_room = rect.right() - 16.0 - task_left - doing.len() as f32 * 6.0;
    if task_room > 40.0 && !angel.task.is_empty() {
        let chars = (task_room / 6.0) as usize;
        painter.text(
            Pos2::new(task_left, rect.center().y),
            Align2::LEFT_CENTER,
            clip(angel.task.lines().next().unwrap_or_default(), chars),
            FontId::proportional(11.0),
            k.faint,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(angel_tip(angel))
}

/// Everything a hover should say about an Angel.
pub(super) fn angel_tip(angel: &Angel) -> String {
    let mut lines = vec![format!(
        "{} · {}{}{}",
        angel.name,
        angel.cell.label(),
        if angel.program {
            " · Rebis program"
        } else {
            ""
        },
        if angel.permanent { " · permanent" } else { "" }
    )];
    if !angel.task.trim().is_empty() {
        lines.push(clip(angel.task.trim(), 220));
    }
    let mut facts = Vec::new();
    if !angel.model.is_empty() {
        facts.push(angel.model.clone());
    }
    if angel.queued > 0 {
        facts.push(format!("{} queued", angel.queued));
    }
    if !angel.spend.is_empty() {
        facts.push(format!("{} tokens", spent(angel.spend)));
    }
    if !angel.status.is_empty() && angel.status != angel.cell.label() {
        facts.push(format!("status {}", angel.status));
    }
    if !facts.is_empty() {
        lines.push(facts.join(" · "));
    }
    lines.join("\n")
}

/// At most `chars` characters, with an ellipsis when cut.
pub(super) fn clip(text: &str, chars: usize) -> String {
    let mut out: String = text.chars().take(chars).collect();
    if text.chars().count() > chars {
        out.pop();
        out.push('…');
    }
    out
}

fn rite_colour(k: Ink, rite: &kaos_universe::rite::Rite) -> Color32 {
    use kaos_universe::rite::Scope;
    if rite.destructive() {
        k.danger
    } else {
        match rite.scope() {
            Scope::God => k.ink,
            Scope::Universe => k.accent,
            Scope::Multiverse => k.secondary,
        }
    }
}

fn rite_line(ui: &mut egui::Ui, k: Ink, rite: &kaos_universe::rite::Rite, why: &str) {
    ui.horizontal_wrapped(|ui| {
        let (dot, _) = ui.allocate_exact_size(Vec2::new(10.0, 16.0), Sense::hover());
        ui.painter()
            .circle_filled(dot.center(), 3.0, rite_colour(k, rite));
        ui.label(RichText::new(rite.describe()).size(13.0).color(k.ink));
        if !why.is_empty() {
            ui.label(RichText::new(why).size(12.0).color(k.faint));
        }
    });
}

/// An applied casting: who cast it, where, the rites in plain words, and its
/// Rebis, folded.
fn casting_card(ui: &mut egui::Ui, k: Ink, n: usize, casting: &kaos_universe::ritual::Casting) {
    egui::Frame::none()
        .fill(k.chrome)
        .stroke(Stroke::new(1.0, k.rule))
        .rounding(10.0)
        .inner_margin(egui::Margin::same(12.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                crate::kit::badge(ui, k, State::Success, "applied");
                ui.label(
                    RichText::new(counted(casting.rites.len(), "rite", "rites"))
                        .font(kaos_system::ui::theme::medium(13.5))
                        .color(k.ink),
                );
                ui.label(
                    RichText::new(format!(
                        "by {} · {}{}",
                        if casting.by.is_empty() {
                            "a person"
                        } else {
                            &casting.by
                        },
                        if casting.universe.is_empty() {
                            "the Pleroma"
                        } else {
                            &casting.universe
                        },
                        if casting.at > 0 {
                            format!(" · {}", kaos_universe::chronicle::ago(casting.at))
                        } else {
                            String::new()
                        }
                    ))
                    .size(12.0)
                    .color(k.faint),
                );
            });
            ui.add_space(4.0);
            for rite in &casting.rites {
                rite_line(ui, k, rite, "");
            }
            egui::CollapsingHeader::new(RichText::new("Rebis source").size(12.0).color(k.mid))
                .id_salt(("loom-casting-source", n))
                .show(ui, |ui| crate::paint_rebis_source(ui, &casting.source, k));
        });
    ui.add_space(8.0);
}

/// An Angel animated by a program: the program, and what it did the last
/// time it was charged — every question it asked and the answer. Returns
/// whether the reader asked to focus it.
fn program_card(ui: &mut egui::Ui, k: Ink, n: usize, limb: &tree::Limb) -> bool {
    let mut focus = false;
    egui::Frame::none()
        .fill(k.chrome)
        .stroke(Stroke::new(1.0, k.rule))
        .rounding(10.0)
        .inner_margin(egui::Margin::same(12.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (mark, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                let c = mark.center();
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![
                        c + Vec2::new(0.0, -6.0),
                        c + Vec2::new(6.0, 0.0),
                        c + Vec2::new(0.0, 6.0),
                        c + Vec2::new(-6.0, 0.0),
                    ],
                    if limb.hot { k.accent } else { k.secondary },
                    Stroke::NONE,
                ));
                ui.label(
                    RichText::new(&limb.label)
                        .font(kaos_system::ui::theme::medium(14.0))
                        .color(k.ink),
                );
                if limb.hot {
                    crate::kit::badge(ui, k, State::Accent, "performing");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    focus = crate::kit::quiet(ui, k, "Focus").clicked();
                });
            });
            if let Some(performed) = &limb.performed {
                ui.add_space(6.0);
                ui.label(crate::kit::signpost("Last charge", k));
                ui.label(RichText::new(&performed.charge).size(13.0).color(k.ink));
                for (question, answer) in &performed.asked {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("asked")
                                .monospace()
                                .size(11.0)
                                .color(k.secondary),
                        );
                        ui.label(RichText::new(clip(question, 160)).size(12.5).color(k.mid));
                        ui.label(RichText::new("→").color(k.faint));
                        ui.label(RichText::new(clip(answer, 120)).size(12.5).color(k.ink));
                    });
                }
                for rite in &performed.rites {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("rite").monospace().size(11.0).color(k.accent));
                        ui.label(RichText::new(rite).monospace().size(12.0).color(k.ink));
                    });
                }
                if !performed.said.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("said")
                                .monospace()
                                .size(11.0)
                                .color(k.success()),
                        );
                        ui.label(RichText::new(&performed.said).size(12.5).color(k.ink));
                    });
                }
            }
            if let Some(program) = &limb.program {
                egui::CollapsingHeader::new(RichText::new("Program").size(12.0).color(k.mid))
                    .id_salt(("loom-program", n))
                    .show(ui, |ui| crate::paint_rebis_source(ui, program, k));
            }
        });
    ui.add_space(8.0);
    focus
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::multiverse::{heavens, shot, Studio};
    use kaos_universe::cosmos::{Being, God};
    use std::path::PathBuf;
    use std::sync::Arc;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaos-loom-{name}-{}-{}",
            std::process::id(),
            super::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A Pleroma with every state in it: the grove fixture's three Aeons, a
    /// household per Archon, and six hours of chronicle.
    pub(crate) fn populate(studio: &mut Studio, store: &std::path::Path) {
        studio.open.id = "home".into();
        studio.open.name = "Home".into();
        studio.grove = heavens::tests::grove(4, 6);
        studio.grove_open = "home".into();
        studio.unread = false;
        studio.synced = Instant::now();
        let aeons = [
            ("origin", "Origin"),
            ("kenoma", "Kenoma"),
            ("ledger", "Ledger"),
        ];
        studio.universes = aeons
            .iter()
            .map(|(id, name)| {
                (
                    Universe {
                        id: (*id).into(),
                        name: (*name).into(),
                        root: store.join(id),
                    },
                    Value::Null,
                )
            })
            .collect();
        let tasks = [
            "Reconcile the ledger against yesterday's settlements",
            "Draft the release notes from merged pull requests",
            "Triage new customer reports and route them",
            "Verify the checkout fix on staging",
            "Summarise the overnight backtest",
            "",
        ];
        let mut gods = Vec::new();
        for (a, (uid, _)) in aeons.iter().enumerate() {
            for g in 0..4 {
                let gid = format!("{uid}-{g}");
                let mut beings = vec![Being {
                    id: 1,
                    name: "Lead".into(),
                    role: "manager".into(),
                    manager: None,
                    task: tasks[(a + g) % tasks.len()].into(),
                    status: if (a + g) % 3 == 0 {
                        "running".into()
                    } else {
                        "idle".into()
                    },
                    model: "openrouter:z-ai/glm-5.3".into(),
                    paused: false,
                    held: false,
                    queued: 0,
                    runtime_pid: None,
                    vigil: None,
                    tokens: kaos_core::tokens::Usage {
                        prompt: 40_000 * (g as u64 + 1) * (a as u64 + 1),
                        output: 9_000 * (g as u64 + 2),
                        calls: 12,
                        ..Default::default()
                    },
                }];
                let angels = 3 + (a * 5 + g * 3) % 11;
                for w in 0..angels {
                    let n = a * 31 + g * 7 + w * 3;
                    let (status, paused, held, queued) = match n % 13 {
                        0 | 5 => ("running", false, false, 0),
                        3 => ("failed", false, false, 0),
                        7 => ("idle", true, false, 0),
                        9 | 11 => ("queued", false, false, 2),
                        _ => ("idle", false, false, 0),
                    };
                    beings.push(Being {
                        id: 10 + w as u64,
                        name: format!("Angel {w}"),
                        role: "worker".into(),
                        manager: Some(1),
                        task: tasks[n % tasks.len()].into(),
                        status: status.into(),
                        model: if n % 2 == 0 {
                            "ollama:qwen3:14b".into()
                        } else {
                            "openrouter:z-ai/glm-5.3-flash".into()
                        },
                        paused,
                        held,
                        queued,
                        runtime_pid: None,
                        vigil: None,
                        tokens: kaos_core::tokens::Usage {
                            prompt: (n as u64 % 9) * 21_000,
                            output: (n as u64 % 5) * 4_000,
                            calls: 3,
                            ..Default::default()
                        },
                    });
                }
                if a == 1 && g == 0 {
                    beings.push(Being {
                        id: 90,
                        name: "Triage".into(),
                        role: "worker".into(),
                        manager: Some(1),
                        task: "When I press Pay at checkout the page goes blank.".into(),
                        status: "running".into(),
                        model: "openrouter:z-ai/glm-5.3".into(),
                        paused: false,
                        held: false,
                        queued: 0,
                        runtime_pid: None,
                        vigil: None,
                        tokens: Default::default(),
                    });
                }
                gods.push(Arc::new(God {
                    id: gid.clone(),
                    name: format!("Archon {a}.{g}"),
                    root: store.join(&gid),
                    cwd: store.to_path_buf(),
                    universe: (*uid).into(),
                    beings,
                    links: Vec::new(),
                    programs: match (a + g) % 3 {
                        0 => vec!["Triage routing".into(), "Nightly digest".into()],
                        1 => vec!["Release gate".into()],
                        _ => Vec::new(),
                    },
                    auto: g != 3,
                    held: a == 2 && g == 1,
                    open: false,
                    updated: 1,
                }));
            }
        }
        studio.world = World {
            store: store.to_path_buf(),
            gods,
        };
        // Six hours of a working Pleroma, deterministic: every Angel takes
        // turns of a few minutes — handed out, then answered, verified or
        // failed — with rites between them, and the ones at work now hold a
        // turn open under the playhead.
        // Pinned to the minute, so every frame of a shot sees the same turns.
        let now = super::now_ms() / 60_000 * 60_000;
        let mut seed: u64 = 7;
        let mut next = move |n: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n.max(1)
        };
        let mut facts = Vec::new();
        let fact = |at: u64,
                    universe: &str,
                    god: &str,
                    subject: String,
                    verb: &str,
                    object: &str,
                    text: &str| Fact {
            at,
            universe: universe.into(),
            god: god.into(),
            subject,
            verb: verb.into(),
            object: object.into(),
            weight: 1,
            text: text.into(),
        };
        for god in &studio.world.gods {
            for being in &god.beings {
                let mut t = now - 6 * 3_600_000 + next(40) * 60_000;
                loop {
                    let length = (2 + next(14)) * 60_000;
                    let busy = being.status == "running";
                    if t + length >= now {
                        if busy {
                            facts.push(fact(
                                t.min(now - 60_000),
                                &god.universe,
                                &god.id,
                                being.id.to_string(),
                                "dispatched",
                                &god.name,
                                "via openrouter:z-ai/glm-5.3 · asked the model",
                            ));
                        }
                        break;
                    }
                    facts.push(fact(
                        t,
                        &god.universe,
                        &god.id,
                        being.id.to_string(),
                        "dispatched",
                        &god.name,
                        "via openrouter:z-ai/glm-5.3 · asked the model",
                    ));
                    let roll = next(100);
                    let (verb, text) = if roll < 9 {
                        ("failed", "openrouter: bad json: timed out reading response")
                    } else if roll < 18 {
                        ("verified", "the gate passed: 379 tests, 0 failed")
                    } else if roll < 22 {
                        ("", "")
                    } else {
                        ("answered", "reported back to its manager")
                    };
                    if !verb.is_empty() {
                        facts.push(fact(
                            t + length,
                            &god.universe,
                            &god.id,
                            being.id.to_string(),
                            verb,
                            &god.name,
                            text,
                        ));
                    }
                    t += length + (3 + next(45)) * 60_000;
                }
            }
            for _ in 0..2 {
                let verb = ["charged", "decreed", "resumed"][next(3) as usize];
                facts.push(fact(
                    now - next(6 * 60) * 60_000,
                    &god.universe,
                    "-",
                    "abraxas".into(),
                    verb,
                    &god.name,
                    "by abraxas",
                ));
            }
        }
        facts.sort_by_key(|f| f.at);
        studio.loom.facts = facts;
        studio.loom.read_at = Some(Instant::now());
        studio.loom.read_for = "home".into();
        studio.interface = Interface::Loom;
    }

    /// A host keeping the Pleroma running, with a log, and two of Abraxas's
    /// schedules: what the Monitor's last card lists.
    fn monitor_fixture(studio: &mut Studio, store: &std::path::Path) {
        let log = store.join("host.log");
        std::fs::write(
            &log,
            "pass 41 · origin · 3 dispatched\npass 42 · kenoma · 2 answered, 1 failed\n",
        )
        .unwrap();
        let started = super::now_ms() / 1_000 - 2 * 3_600 - 17 * 60;
        studio.hosts = vec![kaos_core::processes::Record {
            id: "monitor-shot-host".into(),
            pid: std::process::id(),
            label: "Host · Home".into(),
            cwd: store.to_path_buf(),
            started,
            argv: vec![
                "universe".into(),
                "run".into(),
                "--foreground".into(),
                "--mv".into(),
                "home".into(),
            ],
        }];
        studio.loom.monitor_tail_for_shot(
            "monitor-shot-host",
            "pass 42 · kenoma · 2 answered, 1 failed",
        );
        let now = super::now_ms();
        studio.scheduled_jobs = vec![
            serde_json::json!({"id": "s-7f2a", "status": "pending", "runs": 3, "next_at": now + 23 * 60_000, "note": "Every hour: summarise what the ledger Archons settled"}),
            serde_json::json!({"id": "s-91c0", "status": "running", "runs": 12, "next_at": now + 4 * 60_000, "note": "Watch the checkout fix on staging and report regressions"}),
        ];
    }

    /// Loom as a person sees it, in both themes and every lens, rendered to
    /// PNGs when KAOS_SKY_SHOTS names a directory.
    #[test]
    fn loom_shots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for light in [false, true] {
            for (page, bottom, name) in [
                (Page::Arrange, Bottom::Devices, "arrange"),
                (Page::Mixer, Bottom::Events, "mixer"),
                (Page::Arrange, Bottom::Clip, "arrange-lanes"),
                (Page::Session, Bottom::Clip, "session"),
                (Page::Arrange, Bottom::Insights, "insights"),
                (Page::Mixer, Bottom::Log, "log"),
                (Page::Editor, Bottom::Rites, "editor"),
                (Page::Monitor, Bottom::Events, "monitor"),
                // The time fixture, with the tempo popover open on a frozen
                // Archon and the Chain panel under it.
                (Page::Arrange, Bottom::Time, "tempo"),
                // A batch over five picked bodies in three Aeons, its card
                // asking for the one message they all get.
                (Page::Arrange, Bottom::Devices, "batch"),
                // Queued work in the launcher's empty slots, one Archon frozen.
                (Page::Session, Bottom::Time, "session-queue"),
                // The Lineage shelf: who begot whom, depth, window, steward.
                (Page::Mixer, Bottom::Details, "lineage"),
                // The console's clocks: chips, steppers, FRZ, a CLIP light,
                // two strips picked; the master's FASTEST and Pleroma clock.
                (Page::Mixer, Bottom::Events, "mixer-time"),
                // The Pleroma frozen: the Time key lit, the LCD's TEMPO
                // FROZEN, a still Angel's own clock on the second row.
                (Page::Arrange, Bottom::Devices, "transport-frozen"),
                // The stall desk over the time fixture: frozen, muted,
                // paused-lead and parked beings, each with its one fix.
                (Page::Arrange, Bottom::Stalls, "stalls"),
                // Devices with the Fates binding the track and Sophia's
                // grant, a Fate being decreed.
                (Page::Arrange, Bottom::Devices, "devices-fates"),
                // Insert → Fast dream: rates past the plane's window hatched.
                (Page::Arrange, Bottom::Stalls, "insert-dream"),
                // Time on the timeline: tempo chips, frozen lanes hatched,
                // tempo lanes with a leap, the warp ruler, two Archons picked.
                (Page::Arrange, Bottom::Time, "arrange-time"),
                // The Chain panel, tall, over an Angel of the leapt Archon:
                // the insert chain, the bent clocks, its eras, what is next.
                (Page::Arrange, Bottom::Time, "chain"),
                // The Monitor over the time fixture: the clock map and the
                // cost of time under the wall.
                (Page::Monitor, Bottom::Events, "monitor-time"),
            ] {
                // KAOS_LOOM_SHOT=a,b renders only those cases.
                if std::env::var("KAOS_LOOM_SHOT")
                    .is_ok_and(|only| !only.split(',').any(|o| o.trim() == name))
                {
                    continue;
                }
                // KAOS_LOOM_SHOT=<name> renders that case alone.
                if std::env::var("KAOS_LOOM_SHOT").is_ok_and(|only| only != name) {
                    continue;
                }
                let store = scratch("shot");
                let mut studio = Studio::open_in(store.clone());
                if bottom == Bottom::Log {
                    insights::tests::fixture_log(&studio.open.root);
                }
                if page == Page::Editor {
                    editor::tests::stage(&mut studio, &store);
                }
                if matches!(page, Page::Monitor | Page::Mixer) {
                    // The whole wall, and the whole console: the bottom panel shut.
                    studio.loom.detail = false;
                }
                let ink = Ink::in_mode(light);
                let ctx = crate::test_context();
                crate::theme::install_theme(&ctx, ink);
                crate::theme::install_fonts(&ctx);
                let mut atlas = shot::Atlas::default();
                studio.loom.page = page;
                studio.loom.bottom = bottom;
                for n in 0..40 {
                    populate(&mut studio, &store);
                    if page == Page::Monitor {
                        monitor_fixture(&mut studio, &store);
                    }
                    if n == 0 && name == "tempo" {
                        atlas::tests::pin_time_fixture(&mut studio);
                    }
                    control::tests::shot(&mut studio, name, n);
                    session::tests::shot(&mut studio, name, n);
                    browser::tests::shot(&mut studio, name, n);
                    mixer::tests::shot(&mut studio, name, n);
                    stalls::tests::shot(&mut studio, name, n);
                    arrange::tests::shot(&mut studio, name, n);
                    chain::tests::shot(&mut studio, name, n);
                    if n == 21 && name == "tempo" {
                        studio.loom_select(Key::God("kenoma-1".into()));
                        let from = Rect::from_min_size(Pos2::new(640.0, 150.0), Vec2::ZERO);
                        studio.loom_tempo_open(
                            kaos_universe::time::Scope::Archon("kenoma-1".into()),
                            from,
                            &ctx,
                        );
                    }
                    if n == 20 {
                        studio.loom_select(Key::God("kenoma-0".into()));
                        if name == "arrange-lanes" {
                            studio.loom.opened.insert("kenoma-0".into());
                            let turn = studio
                                .loom
                                .session
                                .clips
                                .iter()
                                .rev()
                                .find(|c| {
                                    c.key.god == "kenoma-0" && c.outcome == arrange::Outcome::Done
                                })
                                .map(|c| c.key.clone());
                            studio.loom.arrange.clip = turn;
                        }
                    }
                    // The Monitor is a tall wall: shown whole.
                    let height = if page == Page::Monitor {
                        2000.0
                    } else {
                        1000.0
                    };
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                Vec2::new(1680.0, height),
                            )),
                            time: Some(1.0 + n as f64 * 0.1),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| studio.ui(ui, ink));
                        },
                    );
                    atlas.absorb(&output);
                    if n == 39 {
                        shot::rasterise(&ctx, output, ink, &atlas)
                            .save_png(dir.join(format!(
                                "loom-{}-{}.png",
                                name,
                                if light { "light" } else { "dark" }
                            )))
                            .unwrap();
                    }
                }
                drop(studio);
                let _ = std::fs::remove_dir_all(store);
            }
        }
    }

    /// The imaginary space as a person tends it: Loom's `{ }` shelf and
    /// Classic's Imaginary inspector over the same notes and drafts, one dry
    /// run read, in both themes. PNGs when KAOS_SKY_SHOTS names a directory.
    #[test]
    fn imaginary_shots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for light in [false, true] {
            for loom in [true, false] {
                let store = scratch("imaginary-shot");
                let mut studio = Studio::open_in(store.clone());
                let registry = studio.registry().unwrap();
                let universe = registry.resolve(&studio.focus).unwrap();
                std::fs::create_dir_all(universe.rituals_dir()).unwrap();
                std::fs::write(
                    universe.rituals_dir().join("ledger.rebis"),
                    "((# pleroma/hierarchies)\n (crew \"Ledger\" \"Make billing honest.\")\n { \"watch the fee schedule before the champion changes\" }\n { (crew \"Auditor\" \"Check every invoice against the contract.\") }\n (imagine (yoke \"nobody/God\" \"Nobody\")))\n",
                )
                .unwrap();
                for idea in kaos_universe::imaginary::ideas(&universe) {
                    let reading = kaos_universe::imaginary::dry_run(
                        &idea,
                        &kaos_universe::ritual::Officiant {
                            registry: &registry,
                            cosmos: &studio.world,
                            universe: universe.clone(),
                            god: String::new(),
                            by: "shot".into(),
                        },
                    );
                    studio.dry_runs.insert(idea.id.clone(), reading);
                }
                if loom {
                    studio.interface = Interface::Loom;
                    studio.loom.browser = true;
                    studio.loom.shelf = Shelf::Imaginary;
                } else {
                    studio.interface = Interface::Classic;
                    studio.face = super::super::Face::Workspace;
                    studio.inspector = super::super::Inspector::Imaginary;
                }
                let ink = Ink::in_mode(light);
                let ctx = crate::test_context();
                crate::theme::install_theme(&ctx, ink);
                crate::theme::install_fonts(&ctx);
                let mut atlas = shot::Atlas::default();
                for n in 0..30 {
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                Vec2::new(1680.0, 1000.0),
                            )),
                            time: Some(1.0 + n as f64 * 0.1),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| studio.ui(ui, ink));
                        },
                    );
                    atlas.absorb(&output);
                    if n == 29 {
                        shot::rasterise(&ctx, output, ink, &atlas)
                            .save_png(dir.join(format!(
                                "imaginary-{}-{}.png",
                                if loom { "loom" } else { "classic" },
                                if light { "light" } else { "dark" }
                            )))
                            .unwrap();
                    }
                }
                drop(studio);
                let _ = std::fs::remove_dir_all(store);
            }
        }
    }

    /// Imaginary planes as a person sees them: a plane with a plane inside
    /// it, in Loom's ✧ shelf and Classic's Planes inspector, both themes.
    /// PNGs when KAOS_SKY_SHOTS names a directory.
    #[test]
    fn planes_shots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let planes = scratch("planes-home");
        std::env::set_var(kaos_universe::plane::DIR_ENV, &planes);
        let outer = kaos_universe::plane::Plane::blank("Trial").unwrap();
        // A world in the world: the inner plane lives in the outer one's own
        // planes directory, as one opened inside it would.
        std::env::set_var(
            kaos_universe::plane::DIR_ENV,
            outer.dir.join(".pleroma/state/planes"),
        );
        kaos_universe::plane::Plane::blank("Rehearsal").unwrap();
        std::env::set_var(kaos_universe::plane::DIR_ENV, &planes);
        for light in [false, true] {
            for loom in [true, false] {
                let store = scratch("planes-shot");
                let mut studio = Studio::open_in(store.clone());
                if loom {
                    studio.interface = Interface::Loom;
                    studio.loom.browser = true;
                    studio.loom.shelf = Shelf::Planes;
                } else {
                    studio.interface = Interface::Classic;
                    studio.face = super::super::Face::Workspace;
                    studio.inspector = super::super::Inspector::Planes;
                }
                let ink = Ink::in_mode(light);
                let ctx = crate::test_context();
                crate::theme::install_theme(&ctx, ink);
                crate::theme::install_fonts(&ctx);
                let mut atlas = shot::Atlas::default();
                for n in 0..30 {
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                Vec2::new(1680.0, 1000.0),
                            )),
                            time: Some(1.0 + n as f64 * 0.1),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| studio.ui(ui, ink));
                        },
                    );
                    atlas.absorb(&output);
                    if n == 29 {
                        shot::rasterise(&ctx, output, ink, &atlas)
                            .save_png(dir.join(format!(
                                "planes-{}-{}.png",
                                if loom { "loom" } else { "classic" },
                                if light { "light" } else { "dark" }
                            )))
                            .unwrap();
                    }
                }
                drop(studio);
                let _ = std::fs::remove_dir_all(store);
            }
        }
        let _ = outer.dissolve();
        std::env::remove_var(kaos_universe::plane::DIR_ENV);
        let _ = std::fs::remove_dir_all(planes);
    }

    #[test]
    fn the_model_reads_every_state_and_the_programs() {
        let store = scratch("model");
        let mut studio = Studio::open_in(store.clone());
        populate(&mut studio, &store);
        let model = model_of(&studio.universes, &studio.world, &studio.grove);
        assert_eq!(model.aeons.len(), 3);
        assert_eq!(model.archons(), 12);
        let counts = model.counts();
        for cell in Cell::ALL {
            assert!(
                counts.of(cell) > 0,
                "the fixture holds every state: {cell:?}"
            );
        }
        assert!(
            model.angels().any(|a| a.program && a.name == "Triage"),
            "the grove marks program Angels"
        );
        // Leaders first in every household.
        for archon in model.aeons.iter().flat_map(|a| &a.archons) {
            assert!(archon.angels[0].manager, "{}", archon.name);
        }
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn the_interface_choice_survives_reopening() {
        let store = scratch("persist");
        let mut studio = Studio::open_in(store.clone());
        assert_eq!(
            studio.interface,
            Interface::Classic,
            "a new view opens Classic"
        );
        studio.interface = Interface::Loom;
        studio.save_now();
        drop(studio);
        let studio = Studio::open_in(store.clone());
        assert_eq!(studio.interface, Interface::Loom);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }
}
