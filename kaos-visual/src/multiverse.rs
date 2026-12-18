//! The Cosmos: the multiverse's own place in Kaos.
//!
//! A God is a workspace of agents; the Cosmos is the workspace of universes,
//! and it wears the same three faces every Kaos workspace wears. **Home** is
//! where you land: one box to ask Abraxas anything, what is waiting for you,
//! and a card into every part of the system. **Map** is the live picture and
//! the hand that acts on it. **Workspace** is the instrument: Abraxas, the
//! chain of multiverse → universe → God → agent, and one inspector whose tabs
//! are the selected thing and the laws, memory, rituals and genesis of the
//! universe it is in.
//!
//! Nothing here is disclosed by a rule. A face is a face, its panels are
//! always the same panels, and every one of them docks, resizes and tabs the
//! way the rest of Kaos does.
//!
//! Everything that changes the multiverse is a rite, cast through
//! `kaos_universe::delivery` with the window as the host. A rite for a God that
//! is open here runs in that God's workspace immediately; a rite for a closed
//! God is left in its inbox and that God is opened in the background so it
//! runs; founding a God creates and opens it. Nothing the Cosmos does is
//! invisible to the Gods it touches: every change is in their Activity and in
//! the chronicle.

mod attention;
mod chain;
pub(crate) mod converse;
#[cfg(test)]
mod focus_tests;
mod heavens;
pub(crate) mod logos_view;
mod loom;
mod map;
mod mirror;
mod output;
pub(crate) mod planes_view;
pub(crate) mod program_view;
pub(crate) mod rack;
mod roster;
#[cfg(test)]
pub(crate) mod shot;
pub(crate) mod tree;
mod upward;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use eframe::egui;
use kaos_universe::chronicle::{self, Chronicle, Fact, Memory};
use kaos_universe::cosmos::{Cosmos as World, GodCache};
use kaos_universe::delivery::{self, Landing};
use kaos_universe::rite::{Rite, Scope};
use kaos_universe::ritual::{plan, Casting, Officiant};
use kaos_universe::simulation::Key;
use kaos_universe::universes::{Flow as Stream, Registry, Universe};
use kaos_universe::{abraxas, incarnation, law, library, Law};
use serde_json::{json, Value};

use crate::theme::Ink;

/// How often the Cosmos re-reads the multiverse from disk. The same cadence a
/// God's workspace refreshes at, because this place is watching the same store
/// those Gods are writing to: what a God does shows up here within one beat.
const RESYNC: Duration = Duration::from_millis(500);

/// How often the expensive half of the state is re-read: the counts of every
/// multiverse, which walk every chronicle on disk, and the facts in flight.
/// What a being is doing stays on the fast beat; totals can be a few seconds old.
const RECOUNT: Duration = Duration::from_secs(4);

/// How often a frame is asked for while something here is in flight — an
/// Abraxas answer on its way, ties moving in the tree.
const LIVE: Duration = Duration::from_millis(100);
/// How many rites Auto-accept has applied lately to keep on show in the
/// consent panel — enough to read back over, few enough not to grow forever.
const ACCEPTED_KEPT: usize = 5;

/// Where you are in the one chain this place is: the multiverse, a universe in
/// it, a God in that universe, an agent in that God. The header says the chain
/// in words, and every rung is a click back to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Level {
    Multiverses,
    Multiverse,
    Universe,
    God,
    Agent,
}

impl Level {
    const ALL: [Self; 5] = [
        Self::Multiverses,
        Self::Multiverse,
        Self::Universe,
        Self::God,
        Self::Agent,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Multiverses => "Multiverses",
            Self::Multiverse => "Multiverse",
            Self::Universe => "Universe",
            Self::God => "God",
            Self::Agent => "Agent",
        }
    }

    fn icon(self) -> crate::icons::Icon {
        use crate::icons::Icon;
        match self {
            Self::Multiverses => Icon::Layers,
            Self::Multiverse => Icon::Globe,
            Self::Universe => Icon::Mandala,
            Self::God => Icon::Sun,
            Self::Agent => Icon::Hierarchy,
        }
    }

    /// What this rung is, in one line, for the spine's tooltip.
    fn about(self) -> &'static str {
        match self {
            Self::Multiverses => "Every multiverse. Two of them share nothing but Abraxas.",
            Self::Multiverse => "The universes of the open multiverse.",
            Self::Universe => "One universe: its Gods, its laws, its memory, its rituals.",
            Self::God => "One God: its agents and its workspace.",
            Self::Agent => "One agent: its work, its turns, its Rebis.",
        }
    }
}

/// A question a gesture needs answered before it can be a rite.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ask {
    Found {
        universe: String,
    },
    Summon {
        god: String,
        under: String,
        universe: String,
    },
    Universe,
    /// A multiverse of its own: its own universes, laws and memory.
    Multiverse,
    DissolveMultiverse {
        multiverse: String,
    },
    /// Remove a being entirely, not merely stop it.
    Erase {
        god: String,
        being: u64,
        label: String,
        universe: String,
    },
    /// Remove a God, with its agents, its programs and its history.
    Unmake {
        god: String,
        label: String,
        universe: String,
    },
    /// A universe forgets everything it remembers.
    Forget {
        universe: String,
    },
    Charge {
        god: String,
        being: u64,
        label: String,
        universe: String,
    },
    Banish {
        god: String,
        being: u64,
        label: String,
        universe: String,
    },
    Dissolve {
        universe: String,
    },
    /// A message to the top God of every God the proclamation reaches.
    Proclaim {
        universe: String,
    },
    /// Stop every agent of a God and hold new work.
    StopAll {
        god: String,
        label: String,
    },
    /// Stop one entire multiverse, including its live hosts and every open
    /// or closed God's queued work. Abraxas is stopped separately.
    StopMultiverse {
        multiverse: String,
        label: String,
    },
    DeleteRitual {
        name: String,
        path: PathBuf,
    },
    ClearGenesis {
        universe: String,
    },
    /// Let an idea out of the imaginary space go: its text is cut from the
    /// ritual or genesis it is written in.
    ForgetIdea {
        universe: String,
        id: String,
        seen: String,
    },
    Repeal {
        universe: String,
        name: String,
    },
    /// Move a clock forward at once: the one change to time that cannot be
    /// undone, so the one that asks. `falls` is how many watches and
    /// geneses it would bring due on the next beat.
    Leap {
        scope: kaos_universe::time::Scope,
        seconds: u64,
        label: String,
        universe: String,
        falls: usize,
    },
    /// A Demiurge verb that interrupts the host — rest or restart — asked
    /// first; its answer goes to the Log.
    Demiurge {
        verb: &'static str,
        label: String,
    },
    /// One act over many bodies (the Loom's Selection): rites cast one
    /// casting per Aeon and orders to each God, with what was left out and
    /// why. `cover` says how far it asks; `input` what must be typed.
    Batch {
        label: String,
        rites: Vec<(String, Rite)>,
        /// (Aeon, God workspace, what it does, the order).
        orders: Vec<(String, PathBuf, String, crate::god::Order)>,
        refused: Vec<(String, String)>,
        cover: loom::control::Cover,
        input: loom::control::Input,
    },
}

/// A universe's tone: Contour has no decorative hues, so a universe is told apart
/// by its name and its brightness, never its colour.
pub(crate) fn tone(universe: &str, value: f32, alpha: f32) -> egui::Color32 {
    let hue = Key::Universe(universe.to_string()).hue();
    egui::ecolor::Hsva::new(hue, 0.0, value.clamp(0.0, 1.0), alpha.clamp(0.0, 1.0)).into()
}

/// Whether the theme's ground is dark, so a picture can lift its colours.
/// What a God or a being has spent, as a clause for a row that is mostly
/// about something else — and nothing at all when it has spent nothing.
///
/// Compact, because these rows are lists: the split is what carries the
/// meaning, and the last two digits of a six-figure count do not.
fn spend_clause(usage: kaos_core::tokens::Usage) -> String {
    if usage.is_empty() {
        String::new()
    } else {
        format!(" \u{00b7} \u{26a1} {}", usage.detailed_summary())
    }
}

/// Whether a row belongs in the Chain's current search. Every word must be
/// present somewhere in the row, but it need not be in the same field: a
/// search such as `working llama` can match an agent's status and model.
fn chain_matches(query: &str, fields: &[&str]) -> bool {
    let needles: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if needles.is_empty() {
        return true;
    }
    let haystack = fields.join("\n").to_lowercase();
    needles.iter().all(|needle| haystack.contains(needle))
}

/// The host mode implied by the two independent controls. `Some(false)` is a
/// sequential host, `Some(true)` a parallel one, and `None` means no persistent
/// runtime. Background keeps work moving; sequencing only changes its order.
fn runtime_parallel(sequential: bool, background: bool) -> Option<bool> {
    if sequential {
        Some(false)
    } else if background {
        Some(true)
    } else {
        None
    }
}

pub(crate) fn night(ink: Ink) -> bool {
    let [r, g, b, _] = ink.ground.to_array();
    (u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114) / 1000 < 128
}

/// Which face of the Multiverse is showing. The same three every Kaos
/// workspace has: Home is where you land — what needs you and the way into
/// everything — Map is the live picture, Workspace is the instrument.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Face {
    Home,
    Workspace,
}

impl Face {
    const ALL: [Self; 2] = [Self::Home, Self::Workspace];

    fn label(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Workspace => "workspace",
        }
    }

    fn restored(text: &str) -> Self {
        // "map" is what the face that held the simulation was called.
        match text {
            // "logos" was the face the Matrix tab replaced.
            "workspace" | "map" | "logos" => Self::Workspace,
            _ => Self::Home,
        }
    }

    fn icon(self) -> crate::icons::Icon {
        use crate::icons::Icon;
        match self {
            Self::Home => Icon::Layout,
            Self::Workspace => Icon::Layers,
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Home => "Home · what needs you, and the way into everything",
            Self::Workspace => "Workspace · Abraxas, the chain, the picture and the inspector",
        }
    }
}

/// A face of the Workspace inspector: what is selected, and the instruments
/// of the universe you are in. Tabs of one panel, as every Kaos inspector is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Inspector {
    Detail,
    Output,
    Activity,
    Laws,
    Memory,
    Rituals,
    Genesis,
    /// The whole Pleroma as the Rebis program it is, and how it evolves.
    Matrix,
    /// The universe's imaginary space: its `{ … }` notes and `(imagine …)`
    /// drafts, dry-run, edited, realized or forgotten.
    Imaginary,
    /// Imaginary planes: forks of the Pleroma where everything runs and
    /// nothing is kept, nested, each opened, cast into or dissolved.
    Planes,
}

impl Inspector {
    const ALL: [Self; 10] = [
        Self::Output,
        Self::Detail,
        Self::Matrix,
        Self::Activity,
        Self::Laws,
        Self::Memory,
        Self::Rituals,
        Self::Imaginary,
        Self::Planes,
        Self::Genesis,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Detail => "Detail",
            Self::Output => "Output",
            Self::Activity => "Activity",
            Self::Laws => "Laws",
            Self::Memory => "Memory",
            Self::Rituals => "Rituals",
            Self::Genesis => "Genesis",
            Self::Matrix => "Matrix",
            Self::Imaginary => "Imaginary",
            Self::Planes => "Planes",
        }
    }

    fn id(self) -> u64 {
        // Preserve existing dock identities when adding/reordering tabs.
        match self {
            Self::Detail => 0,
            Self::Matrix => 1,
            Self::Activity => 2,
            Self::Laws => 3,
            Self::Memory => 4,
            Self::Rituals => 5,
            Self::Genesis => 6,
            Self::Output => 7,
            Self::Imaginary => 8,
            Self::Planes => 9,
        }
    }

    fn of(id: u64) -> Self {
        Self::ALL
            .into_iter()
            .find(|tab| tab.id() == id)
            .unwrap_or(Self::Detail)
    }

    fn restored(text: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|tab| tab.title() == text)
            .unwrap_or(Self::Detail)
    }
}

impl Level {
    /// The rung above this one.
    fn up(self) -> Self {
        match self {
            Self::Agent => Self::God,
            Self::God => Self::Universe,
            Self::Universe => Self::Multiverse,
            Self::Multiverse | Self::Multiverses => Self::Multiverses,
        }
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
struct Trail {
    multiverse: Option<String>,
    universe: Option<String>,
    god: Option<String>,
    agent: Option<u64>,
}

impl Trail {
    fn to_multiverse(multiverse: &str) -> Self {
        Self {
            multiverse: Some(multiverse.to_string()),
            ..Self::default()
        }
    }

    fn to_universe(multiverse: &str, universe: &str) -> Self {
        Self {
            universe: Some(universe.to_string()),
            ..Self::to_multiverse(multiverse)
        }
    }

    fn to_god(multiverse: &str, universe: &str, god: &str) -> Self {
        Self {
            god: Some(god.to_string()),
            ..Self::to_universe(multiverse, universe)
        }
    }

    fn to_agent(multiverse: &str, universe: &str, god: &str, agent: u64) -> Self {
        Self {
            agent: Some(agent),
            ..Self::to_god(multiverse, universe, god)
        }
    }

    /// How deep the trail goes.
    fn level(&self) -> Level {
        match (&self.multiverse, &self.universe, &self.god, self.agent) {
            (None, ..) => Level::Multiverses,
            (Some(_), None, ..) => Level::Multiverse,
            (Some(_), Some(_), None, _) => Level::Universe,
            (Some(_), Some(_), Some(_), None) => Level::God,
            (Some(_), Some(_), Some(_), Some(_)) => Level::Agent,
        }
    }

    /// The trail cut back to `level`, which is what the spine navigates with.
    fn up_to(&self, level: Level) -> Self {
        let mut trail = self.clone();
        match level {
            Level::Multiverses => trail = Self::default(),
            Level::Multiverse => {
                trail.universe = None;
                trail.god = None;
                trail.agent = None;
            }
            Level::Universe => {
                trail.god = None;
                trail.agent = None;
            }
            Level::God => trail.agent = None,
            Level::Agent => {}
        }
        trail
    }
}

/// A patched rack module's own reading of its source.
#[derive(Default)]
struct Lens {
    output: output::Output,
}

/// One line of the conversation with Abraxas.
#[derive(Clone, Debug)]
struct Line {
    from_user: bool,
    /// System/report traffic has its own panel, independent of speaker.
    from_universe: bool,
    text: String,
    at: u64,
    /// The Rebis source of the rite plan this assistant line carried, when it
    /// was accepted and applied. None on speech alone. Kept on the line so the
    /// full ritual stays readable in the transcript for good — folded to a
    /// one-line summary by default, openable in place — and saved with the
    /// rest of the conversation in abraxas.jsonl, so it survives a restart.
    rite: Option<String>,
    /// What Abraxas did to reach this answer, step by step, folded above it.
    acts: Vec<converse::Act>,
    /// Visible progress kept with the answer, outside the model's history.
    updates: Vec<String>,
}

impl Line {
    fn saved(&self) -> Value {
        let mut saved = self.saved_speech();
        if !self.acts.is_empty() {
            saved["acts"] = Value::Array(self.acts.iter().map(converse::Act::saved).collect());
        }
        if !self.updates.is_empty() {
            saved["updates"] = json!(self.updates);
        }
        saved
    }

    fn saved_speech(&self) -> Value {
        let mut saved = json!({"user":self.from_user,"text":self.text,"at":self.at,
            "channel":if self.from_universe { "universe" } else { "chat" }});
        if let Some(source) = &self.rite {
            saved["rite"] = json!(source);
        }
        saved
    }
}

/// One message waiting for its own Abraxas turn, with the model selected when
/// it was sent. A queue can outlive both the current turn and the window, so
/// reading `self.model` only when it finally starts would silently move it to
/// a later choice.
#[derive(Clone, Debug, PartialEq, Eq)]
struct QueuedAsk {
    id: String,
    message: String,
    model: String,
    at: u64,
}

/// Extra execution context for the one direct command Abraxas resolves
/// without a model. It still waits in the ordinary approval tray: this only
/// remembers what pressing Apply must resume and which model its host uses.
#[derive(Clone)]
struct ResumeApproval {
    source: String,
    multiverse: kaos_universe::Multiverse,
    model: String,
}

impl QueuedAsk {
    fn new(message: String, model: String) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        Self {
            id: format!(
                "{}-{}-{}",
                kaos_universe::stamp(),
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ),
            message,
            model,
            at: kaos_universe::stamp(),
        }
    }

    fn restored(value: &Value) -> Option<Self> {
        // String entries are the on-disk shape from before queued turns kept
        // their model. The global default is the only reconstructible choice.
        if let Some(message) = value.as_str() {
            let mut queued = Self::new(message.to_string(), String::new());
            queued.at = 0;
            return Some(queued);
        }
        let mut queued = Self::new(
            value["message"].as_str()?.to_string(),
            value["model"].as_str().unwrap_or_default().to_string(),
        );
        if let Some(id) = value["id"].as_str() {
            queued.id = id.to_string();
        }
        queued.at = value["at"].as_u64().unwrap_or(0);
        Some(queued)
    }

    fn saved(&self) -> Value {
        json!({"id": self.id, "message": self.message, "model": self.model, "at":self.at})
    }
}

fn quoted(text: &str) -> Result<String, String> {
    serde_json::to_string(text).map_err(|error| error.to_string())
}

/// Whether a command names one catalogue entry as a word or phrase. Exact
/// boundaries keep `lab` from selecting `pm-laboratory` and let ids containing
/// hyphens remain ordinary names.
fn mentioned(command: &str, name: &str) -> bool {
    let name = name.trim().to_lowercase();
    !name.is_empty()
        && command.match_indices(&name).any(|(start, found)| {
            let before = command[..start].chars().next_back();
            let after = command[start + found.len()..].chars().next();
            before.is_none_or(|c| !c.is_alphanumeric())
                && after.is_none_or(|c| !c.is_alphanumeric())
        })
}

/// What the Cosmos needs its window to do: things only the editor, which owns
/// every tab, can carry out.
pub(crate) enum Request {
    Cast(Casting, kaos_universe::Multiverse),
    /// Like `Cast`, but applied as a detached background task instead of on
    /// this frame — see the "Run in background" tickbox in `consent_ui`.
    CastInBackground(Casting, kaos_universe::Multiverse),
    OpenGod(PathBuf),
    /// A control only a God's own workspace has, sent to the God at `root`.
    Order {
        root: PathBuf,
        order: crate::god::Order,
    },
    /// Keep a universe — or a whole multiverse — running with nothing open.
    /// The "Runs in the background" tickbox in Detail; see
    /// [`kaos_universe::host`].
    Host {
        /// Keep the original registry when the person navigates elsewhere.
        registry: PathBuf,
        scope: kaos_universe::host::Scope,
        /// An explicit model for this host's multiverse. Ordinary tickboxes
        /// follow Abraxas/global; a command such as "resume X with MODEL"
        /// carries MODEL all the way to the process it starts.
        model: Option<String>,
    },
    /// Switch that host off, by the process id every surface shows it under.
    StopHost(String),
    /// The confirmed emergency stop for one whole multiverse.
    StopMultiverse {
        multiverse: kaos_universe::Multiverse,
        gods: Vec<(String, PathBuf)>,
        root: kaos_universe::root::Root,
    },
    /// Make the live sequential hosts match the global OR per-multiverse
    /// switches. This is a frame-local command, not agent work waiting in a
    /// queue: checked scopes start now and unchecked scopes stop now.
    ReconcileSequencer {
        root: kaos_universe::root::Root,
    },
    /// Something said to Abraxas from a Studio that is not its voice. The
    /// selector travels with the words: the Multiverse panel is a view onto
    /// the app's one Abraxas, so dropping its local choice here made that
    /// picker purely decorative.
    Ask {
        said: String,
        model: String,
    },
    /// A mirror already queued this report reply durably; the voice records
    /// the person's words in the shared conversation.
    ReportDirection(String),
    Steer(String),
    QueueControl {
        action: &'static str,
        id: String,
    },
    /// Something only the window can do — open another tab, close this one,
    /// raise its command palette — asked for from Loom's menus.
    App(App),
}

/// The window's own verbs, as a Studio can ask for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum App {
    /// The Multiverse tab, in its Classic interface.
    Classic,
    /// Loom in a tab of its own.
    Loom,
    Settings,
    Home,
    /// The window's command palette: every place, tab and command.
    Palette,
    /// Close the tab the request came from.
    Close,
}

/// What an enacted mystery asked a model before it decided, each question
/// beside its answer: the judgement a person is accepting along with the
/// rites. Nothing when the mystery did not think.
fn asked_ui(ui: &mut egui::Ui, ink: Ink, casting: &Casting) {
    let asked: Vec<(&str, &str)> = casting
        .steps
        .iter()
        .filter_map(|(step, answer)| {
            step.strip_prefix("asked · ")
                .map(|question| (question, answer.as_str()))
        })
        .collect();
    if asked.is_empty() {
        return;
    }
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(format!(
            "WHAT IT ASKED · {} model call{}",
            asked.len(),
            if asked.len() == 1 { "" } else { "s" }
        ))
        .monospace()
        .size(10.0)
        .color(ink.focus()),
    );
    for (question, answer) in asked {
        let first = |text: &str| -> String {
            let line = text.lines().next().unwrap_or_default();
            if line.chars().count() > 140 {
                format!("{}…", line.chars().take(139).collect::<String>())
            } else {
                line.to_string()
            }
        };
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(ink.focus(), "◇");
            ui.label(
                egui::RichText::new(first(question))
                    .size(12.0)
                    .color(ink.mid),
            )
            .on_hover_text(question);
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_space(14.0);
            ui.label(
                egui::RichText::new(format!("→ {}", first(answer)))
                    .size(12.0)
                    .color(ink.ink),
            )
            .on_hover_text(answer);
        });
    }
    ui.add_space(4.0);
}

/// Abraxas's conversation as it stands on disk.
fn read_conversation(root: &Path) -> Vec<Line> {
    use std::io::BufRead;
    let Ok(file) = std::fs::File::open(root.join("abraxas.jsonl")) else {
        return Vec::new();
    };
    std::io::BufReader::new(file)
        .split(b'\n')
        .map_while(Result::ok)
        .filter_map(|line| decode_line(&line))
        .collect()
}

fn decode_line(bytes: &[u8]) -> Option<Line> {
    let value = serde_json::from_slice::<Value>(bytes).ok()?;
    Some(Line {
        from_universe: value["channel"].as_str() == Some("universe")
            || (value["channel"].is_null()
                && value["user"] != true
                && upward::legacy_report(value["text"].as_str().unwrap_or_default())),
        from_user: value["user"].as_bool().unwrap_or(false),
        text: value["text"].as_str().unwrap_or_default().to_string(),
        at: value["at"].as_u64().unwrap_or_default(),
        // Old lines, saved before rites rode along, open with none.
        rite: value["rite"].as_str().map(str::to_string),
        updates: value["updates"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        acts: value["acts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(converse::Act::of)
            .collect(),
    })
}

/// Which Studio a request came from.
#[derive(Clone, Copy)]
enum Where {
    Tab(kaos_core::tabs::TabId),
    Abraxas,
}

/// Apply a cast off the UI thread. The window's own host (`EditorHost`)
/// borrows the `Editor`, which is not `Send`, so the rite-apply thread works
/// through [`kaos_universe::host::Background`] instead — the same headless
/// host a background pass uses: it applies rites for real and queues what a
/// running host should see, without touching a single widget.
fn apply(
    casting: &Casting,
    home: &kaos_universe::Multiverse,
    store: &std::path::Path,
) -> Result<Vec<String>, String> {
    let mut registry = home.registry()?;
    let cwd = std::env::current_dir().unwrap_or_else(|_| store.to_path_buf());
    let cosmos = World::read_in(store, &registry);
    let mut host = kaos_universe::host::Background {
        store: store.to_path_buf(),
        cwd,
        cosmos: &cosmos,
        registry_root: registry.root.clone(),
        founded: Vec::new(),
    };
    let outcome = delivery::apply(&mut registry, casting, &mut host);
    let mut lines = vec![outcome.summary()];
    lines.extend(
        outcome
            .applied
            .iter()
            .chain(&outcome.queued)
            .map(|(rite, answer)| format!("{rite} — {answer}")),
    );
    lines.extend(
        outcome
            .failed
            .iter()
            .map(|(rite, error)| format!("{rite} — failed: {error}")),
    );
    if outcome.ok() {
        Ok(lines)
    } else {
        Err(lines.join("\n"))
    }
}

/// One turn of an agent's transcript, as the Detail panel shows its output.
#[derive(Clone)]
struct Turn {
    from_user: bool,
    text: String,
    trace: String,
    /// Unix seconds, or 0 when the turn predates stamps.
    at: u64,
}

/// What the place asks for, and everything the asking needs.
///
/// A wish carries the caches rather than borrowing them: the reader thread
/// owns them while it reads and hands them straight back with the answer, so
/// there is nothing shared between the two threads and nothing to lock.
struct Wish {
    store: PathBuf,
    /// The multiverse the place is in, to be re-resolved and handed back.
    open: kaos_universe::Multiverse,
    /// The universe the inspector is on.
    focus: String,
    /// Whether the picture wants laws in it.
    laws: bool,
    /// Whether the slow half — every multiverse's counts, the memory, the
    /// facts in flight, the hosts — is re-read this time.
    recount: bool,
    gods: GodCache,
    multiverses: Vec<(kaos_universe::Multiverse, Value)>,
    universes: Vec<(Universe, Value)>,
    flights: Vec<(Key, Key, String)>,
    /// What the world and the picture the place is holding already answer
    /// for: which store, which multiverse, whether laws hang in it. A reading
    /// that finds all three still true sends neither back, and the window goes
    /// on drawing what it has — nothing is ever taken away from it.
    holds: (PathBuf, String, bool),
    /// The window to wake when the answer lands. A reading that nobody
    /// repaints for would be a beat late for no reason.
    wake: Option<egui::Context>,
}

/// What one reading of the store found. Whatever else happens, the caches come
/// back, so a failed read costs a beat rather than a cold store.
struct Reading {
    gods: GodCache,
    multiverses: Vec<(kaos_universe::Multiverse, Value)>,
    universes: Vec<(Universe, Value)>,
    flights: Vec<(Key, Key, String)>,
    /// The world and the picture, when they were worth building again. `None`
    /// is not "nothing there" but "what you have is still right": the window
    /// keeps drawing what it holds, and a quiet store costs no copy of every
    /// household in it.
    world: Option<World>,
    grove: Option<tree::Grove>,
    /// Which multiverse the picture now answers for, grown or kept.
    grove_open: String,
    open: kaos_universe::Multiverse,
    /// Which multiverse this reading was asked about. A reading that landed
    /// after somebody entered another multiverse describes a place the window
    /// has already left, and is kept only for its caches.
    asked: String,
    laws: bool,
    notice: Option<String>,
    /// What was read, when the registry could be opened at all.
    got: Option<Got>,
}

/// The state a reading actually found, as against the caches it carried.
struct Got {
    active: String,
    /// The universe the inspector is on, corrected when the one it was on has
    /// gone, together with the one that was asked for.
    focus: (String, String),
    /// Only gathered on the slow beat.
    counted: Option<(Vec<Fact>, Memory, Vec<kaos_core::processes::Record>)>,
    /// The Logos, spoken on the slow beat.
    logos: Option<logos_view::Seen>,
}

/// Read the whole multiverse: universes, Gods, the focused universe's memory,
/// the facts in flight, and the picture grown from all of it.
///
/// A free function on purpose. It touches nothing but its wish, which is what
/// lets the same reading happen on the window's thread when the place opens
/// and on the reader's thread every beat after that.
fn read(wish: Wish) -> Reading {
    let Wish {
        store,
        mut open,
        focus,
        laws,
        recount,
        mut gods,
        mut multiverses,
        mut universes,
        mut flights,
        holds,
        wake: _,
    } = wish;
    let (held_store, grove_open, grove_laws) = holds;
    let asked = open.id.clone();
    // Whether anything the picture is drawn from has actually changed. The
    // counts are numbers a person reads off the trunks and the boughs, so a
    // beat where none of them moved is a beat with nothing new to draw.
    let mut counts_moved = false;
    if let Ok(catalog) = kaos_universe::Catalog::open_in(&kaos_universe::universe_dir_in(&store)) {
        open = catalog
            .resolve(&open.id)
            .unwrap_or_else(|_| catalog.open_one());
        if recount || multiverses.is_empty() {
            let fresh: Vec<(kaos_universe::Multiverse, Value)> = catalog
                .all()
                .into_iter()
                .map(|mv| {
                    let mut state = catalog.state(&mv);
                    // Sequencing is live state of this multiverse too. Keep it
                    // in the reading handed back to the Studio instead of only
                    // in a UI-side checkbox cache, so a newly adopted reading
                    // carries the mode that running inference will observe.
                    state["sequential"] = kaos_agent::inference::scope_sequential(&mv.root).into();
                    (mv, state)
                })
                .collect();
            counts_moved |= fresh != multiverses;
            multiverses = fresh;
        }
    }
    let registry = match Registry::open_in(&open.root) {
        Ok(registry) => registry,
        Err(error) => {
            return Reading {
                gods,
                multiverses,
                universes,
                flights,
                world: None,
                grove: None,
                grove_open,
                open,
                asked,
                laws: grove_laws,
                notice: Some(error),
                got: None,
            };
        }
    };
    let active = registry.active().id;
    let focused = if registry.resolve(&focus).is_err() {
        active.clone()
    } else {
        focus.clone()
    };
    // The store as it is, but only when it is not as it was. A beat that finds
    // every workspace untouched, every God placed where it was and the same
    // windows holding them has nothing to hand back: the whole cosmos is a
    // copy of every household in the store, and a quiet store cannot have
    // made that copy different.
    let moved = held_store != store || !World::unmoved(&store, &registry, &gods);
    let mut world: Option<World> = None;
    let here = |gods: &mut GodCache, world: &mut Option<World>| -> World {
        world
            .take()
            .unwrap_or_else(|| World::read_cached(&store, &registry, gods))
    };
    if moved {
        world = Some(World::read_cached(&store, &registry, &mut gods));
    }
    let mut counted = None;
    let mut logos = None;
    if recount {
        let hosts = kaos_universe::host::running();
        let fresh: Vec<(Universe, Value)> = registry
            .all()
            .into_iter()
            .map(|u| {
                let state = registry.state(&u);
                (u, state)
            })
            .collect();
        counts_moved |= fresh != universes;
        universes = fresh;
        let (mut facts, mut memory) = (Vec::new(), Memory::default());
        if let Ok(focus) = registry.resolve(&focused) {
            facts = chronicle::readable(&registry, &focus, chronicle::DIGEST_WINDOW);
            memory = Memory::fold(&facts);
        }
        let mut lately = Vec::new();
        for universe in registry.all() {
            lately.extend(Chronicle::open(&universe).recent(48));
        }
        lately.sort_by_key(|fact| fact.at);
        // Who is acting on whom, lately: the last facts, with the names they
        // mention resolved to bodies of the picture. The index is built once
        // rather than the whole store being scanned for every name — two
        // scans a fact, across every being there is, is the same walk done
        // fifty times for an answer that does not change between them.
        let seen = here(&mut gods, &mut world);
        let names = Names::of(&universes, &seen);
        let fresh: Vec<(Key, Key, String)> = lately
            .iter()
            .rev()
            .take(24)
            .filter_map(|fact| {
                Some((
                    names.body(&fact.subject)?,
                    names.body(&fact.object)?,
                    fact.verb.clone(),
                ))
            })
            .filter(|(from, to, _)| from != to)
            .collect();
        counts_moved |= fresh != flights;
        flights = fresh;
        logos = logos_view::read(&open.name, &registry, &seen);
        world = Some(seen);
        counted = Some((facts, memory, hosts));
    }
    // The picture is grown from the world, the counts, the flights and the
    // layer the laws are on. None of those moved on a quiet beat, and a grown
    // grove is a body per agent of every God there is — so it is grown when
    // there is something new to draw, and simply not sent when there is not.
    let regrow = moved || counts_moved || laws != grove_laws || open.id != grove_open;
    let grove = regrow.then(|| {
        let seen = here(&mut gods, &mut world);
        let grown = grow_grove(&multiverses, &seen, &open.id, &flights, laws);
        world = Some(seen);
        grown
    });
    Reading {
        gods,
        multiverses,
        universes,
        flights,
        // The world is worth sending only when the store moved. Otherwise it
        // is a copy of what the window already has.
        world: moved.then(|| world.take()).flatten(),
        grove,
        grove_open: if regrow { open.id.clone() } else { grove_open },
        open,
        asked,
        laws: if regrow { laws } else { grove_laws },
        notice: None,
        got: Some(Got {
            active,
            focus: (focus, focused),
            counted,
            logos,
        }),
    }
}

/// Every name the chronicle might mention, resolved to a body of the picture.
struct Names {
    by_name: std::collections::HashMap<String, Key>,
    /// The `agent/<id>` form, to whichever God holds that being.
    by_id: std::collections::HashMap<u64, Key>,
}

impl Names {
    /// Built in the order the scan used to run in, so the same name still
    /// resolves to the same body: universes first, then each God in turn —
    /// its id, its name, then its household — and first claim wins.
    fn of(universes: &[(Universe, Value)], world: &World) -> Self {
        let mut by_name: std::collections::HashMap<String, Key> = std::collections::HashMap::new();
        let mut by_id: std::collections::HashMap<u64, Key> = std::collections::HashMap::new();
        for (universe, _) in universes {
            for name in [&universe.id, &universe.name] {
                by_name
                    .entry(name.clone())
                    .or_insert_with(|| Key::Universe(universe.id.clone()));
            }
        }
        for god in &world.gods {
            for name in [&god.id, &god.name] {
                by_name
                    .entry(name.clone())
                    .or_insert_with(|| Key::God(god.id.clone()));
            }
            for being in &god.beings {
                by_name
                    .entry(being.name.clone())
                    .or_insert_with(|| Key::Being(god.id.clone(), being.id));
                by_id
                    .entry(being.id)
                    .or_insert_with(|| Key::Being(god.id.clone(), being.id));
            }
        }
        Self { by_name, by_id }
    }

    fn body(&self, name: &str) -> Option<Key> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        if let Some(key) = self.by_name.get(name) {
            return Some(key.clone());
        }
        name.strip_prefix("agent/")
            .and_then(|id| id.parse::<u64>().ok())
            .and_then(|id| self.by_id.get(&id).cloned())
    }
}

/// The open Pleroma at a glance: what Home says about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Glance {
    pub(crate) name: String,
    pub(crate) aeons: usize,
    pub(crate) archons: usize,
    pub(crate) angels: usize,
    pub(crate) working: usize,
    pub(crate) failed: usize,
    pub(crate) held: usize,
    /// Rites written and waiting for a person to apply them.
    pub(crate) awaiting: usize,
    pub(crate) spend: Option<String>,
}

/// What the world adds up to.
///
/// Every number Home puts on the page — agents, working, permanent, failed,
/// held, what it all cost, how many Gods live in each universe — is a walk of
/// every agent of every God. The world changes on a beat and the page is drawn
/// on a frame, so the walk is done once when a world lands rather than sixty
/// times a second while it sits still.
#[derive(Clone, Default)]
struct Tally {
    /// The shared store also contains other multiverses. Use exactly the
    /// households the tree placed under this root, including unassigned Gods.
    residents: Vec<std::sync::Arc<kaos_universe::cosmos::God>>,
    first_failed: Option<(Key, String)>,
    first_held: Option<(Key, String)>,
    queued: usize,
    beings: usize,
    working: usize,
    permanent: usize,
    failed: usize,
    held: usize,
    spend: kaos_core::tokens::Usage,
    /// How many Gods live in each universe.
    gods_in: std::collections::HashMap<String, usize>,
}

impl Tally {
    fn of(world: &World, grove: &tree::Grove, open: &str) -> Self {
        let ids: std::collections::HashSet<&str> = grove
            .roots
            .iter()
            .filter(|root| root.spot.multiverse == open)
            .flat_map(|root| &root.children)
            .flat_map(|universe| &universe.children)
            .filter_map(|limb| match &limb.spot.key {
                Some(Key::God(id)) => Some(id.as_str()),
                _ => None,
            })
            .collect();
        let mut residents: Vec<_> = world
            .gods
            .iter()
            .filter(|god| ids.contains(god.id.as_str()))
            .cloned()
            .collect();
        residents.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        let mut tally = Self {
            residents,
            ..Self::default()
        };
        for god in &tally.residents {
            *tally.gods_in.entry(god.universe.clone()).or_default() += 1;
            tally.beings += god.beings.len();
            for being in &god.beings {
                let target = || {
                    (
                        Key::Being(god.id.clone(), being.id),
                        format!("{} · {}", god.name, being.name),
                    )
                };
                if being.status == "failed" {
                    tally.first_failed.get_or_insert_with(target);
                }
                if being.paused || being.held {
                    tally.first_held.get_or_insert_with(target);
                }
                tally.queued += being.queued;
                tally.working += usize::from(being.working());
                tally.permanent += usize::from(being.vigil.is_some());
                tally.failed += usize::from(being.status == "failed");
                tally.held += usize::from(being.paused || being.held);
                tally.spend = tally.spend + being.tokens;
            }
        }
        tally
    }
}

pub(crate) struct Studio {
    /// The God store every multiverse here is read from.
    store: PathBuf,
    /// Every God's `workspace.json` as last read, with the file time it was
    /// read at. The place re-reads the whole store twice a second, and a store
    /// with a hundred Gods in it does not change a hundred times a second: a
    /// workspace that has not been touched costs one `stat`, not a decode.
    /// Empty while a reading is out: the reader holds it while it works.
    gods: GodCache,
    /// The reader: the thread that does the re-reading, and the answer on its
    /// way back from it. Nothing is shared with it — a wish carries the caches
    /// over and a reading carries them back — so there is nothing to lock and
    /// no way for the window to wait on a disk.
    wishes: Sender<Wish>,
    readings: Receiver<Reading>,
    /// A wish is out and its answer has not landed. Only one is ever out: the
    /// caches are with it, and a second wish would read the store cold.
    reading: bool,
    /// The window, learnt on the first frame, so a reading that lands between
    /// beats is painted when it lands rather than at the next one.
    wake: Option<egui::Context>,
    /// The multiverse whose universes the canvas and the ladder are showing.
    open: kaos_universe::Multiverse,
    multiverses: Vec<(kaos_universe::Multiverse, Value)>,
    /// What the place is on: the picture rings it, the Detail describes it.
    selected: Option<Key>,
    /// What this place has done, newest last.
    log: std::collections::VecDeque<(String, u64)>,
    /// Who has been acting on whom lately, as the picture draws it.
    flights: Vec<(Key, Key, String)>,
    synced: Instant,
    /// When the counts and facts were last re-read, on the slower beat.
    counted: Instant,
    universes: Vec<(Universe, Value)>,
    active: String,
    /// The universe the inspector describes.
    focus: String,
    world: World,
    /// What that world adds up to, counted once when it lands.
    tally: Tally,
    memory: Memory,
    facts: Vec<Fact>,
    trail: Trail,
    /// A transient filter for whichever rung the Chain is showing. Searching
    /// never moves the trail or changes the selected body.
    chain_query: String,
    chain_status: chain::Status,
    chain_scope: Option<Trail>,
    chain_index: chain::Index,
    /// Which face is showing, and which tab of the Workspace inspector.
    face: Face,
    /// Which interface the tab is drawn in: Classic or Loom.
    interface: loom::Interface,
    /// This Studio is Loom's own tab: always drawn as Loom, and its
    /// interface never saved over the choice the Multiverse tab made.
    pub(crate) loom_app: bool,
    loom: loom::Loom,
    /// The Matrix tab: the Pleroma as its Rebis, and its generations.
    logos: logos_view::View,
    inspector: Inspector,
    /// Full item controls opened from the Map, including on Home.
    map_inspector: bool,
    /// The window this place is drawn in. The Map can be given an operating
    /// system window of its own; what belongs to the Map follows it there.
    home_viewport: egui::ViewportId,
    /// The window the Map was drawn in this frame, when that is not
    /// [`Self::home_viewport`]: its inspector and the dialogs it opened were
    /// drawn there, inside that window's own pass.
    map_away: Option<egui::ViewportId>,
    /// The window a dialog was opened from, so it appears where the person
    /// asked for it rather than in whichever window happens to draw last.
    dialog_viewport: Option<egui::ViewportId>,
    /// The whole view: every multiverse as one picture.
    tree: tree::Tree,
    /// What that picture is drawn from, rebuilt with the rest of the state.
    grove: tree::Grove,
    /// Whether the grove it holds was grown with laws in it, and which
    /// multiverse it was grown for — what a reading checks before deciding
    /// the picture is still the right one.
    grove_laws: bool,
    grove_open: String,
    /// No reading has landed yet: the place is open but the store has not
    /// come back from the reader. It says so rather than drawing a multiverse
    /// with nothing in it, which is what an empty world honestly looks like
    /// and is not what this one is.
    unread: bool,
    conversation: Vec<Line>,
    draft: String,
    model: String,
    /// Whether the turn the person last asked for has had its one follow-up
    /// after its rites; cleared when they ask something new.
    followed_up: bool,
    /// The shared Auto-accept flag as this place last saw it on disk, so a
    /// change made in the other Abraxas view is taken up here.
    auto_seen: bool,
    /// "Keep working when closed", as the shared flag says: see
    /// `abraxas::keeps_working`.
    keep_working: bool,
    /// A turn an earlier window left working, taken up by this one.
    adopted: Option<abraxas::schedule::Holder>,
    holder_reading: Option<Receiver<Option<abraxas::schedule::Holder>>>,
    holder_checked: Instant,
    /// Test-only: never start a turn on its own. A test that exercises the
    /// queue must not reach `due_followup`, which reads the real store.
    #[cfg(test)]
    hold_followups: bool,
    oracle: Option<(Receiver<Result<abraxas::Vision, String>>, Instant)>,
    oracle_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    oracle_paused: bool,
    oracle_session_dir: PathBuf,
    scheduled_jobs: Vec<Value>,
    scheduled_checked: Instant,
    scheduled_host_checked: Instant,
    scheduled_pending: Option<PathBuf>,
    oracle_steps: Option<Receiver<Value>>,
    /// The running turn's steps, as the chat draws them.
    acts: Vec<converse::Act>,
    /// Whether this Studio is the app's Abraxas — the one that talks, runs
    /// turns and keeps the schedules. Every other Studio (a Multiverse tab)
    /// hands what is said to it through `Request::Ask`, and mirrors the
    /// conversation from disk.
    pub(crate) voice: bool,
    mirror: mirror::Mirror,
    /// The saved conversation on its way in at opening. Until it lands, nothing
    /// that consults history runs: see [`Studio::collect_abraxas`].
    conversation_loading: Option<Receiver<Vec<Line>>>,
    oracle_activity: String,
    /// What the running turn is doing, as a paragraph; feeds `oracle_activity`.
    oracle_status: kaos_agent::progress::Status,
    oracle_inbox: Option<PathBuf>,
    oracle_unread: VecDeque<String>,
    oracle_trace: Vec<String>,
    oracle_progress: Option<crate::progress::Progress>,
    external_progress: Option<(PathBuf, u64, String, u64)>,
    oracle_updates: Vec<String>,
    /// Messages the person wrote while Abraxas was busy, oldest first, each
    /// waiting to be its own turn once the one before has finished. Steering
    /// ("Steer now") goes into the running turn instead; a queued message
    /// never interrupts. Saved with the view, so a restart keeps the queue.
    queued: VecDeque<QueuedAsk>,
    /// A `/btw` on its way: a side question answered beside the turn, never
    /// part of the conversation. See [`kaos_universe::abraxas::btw`].
    btw: Option<(String, std::sync::mpsc::Receiver<Result<String, String>>)>,
    /// The btw side chat so far: each question and its answer, oldest first.
    /// A parallel conversation with Abraxas — every question reads the ones
    /// before it — shown above the composer until closed. Never part of the
    /// conversation.
    btw_thread: Vec<(String, Result<String, String>)>,
    /// The side chat is open, with its own composer, even before anything is
    /// asked in it: the btw button opens it.
    btw_open: bool,
    /// What is being typed into the side chat's own composer.
    btw_draft: String,
    /// Put the caret in that composer on the next frame.
    btw_focus: bool,
    mirrored_queue: VecDeque<QueuedAsk>,
    mirrored_can_steer: bool,
    /// A plan waiting for consent, from Abraxas or a ritual.
    pending: Option<Casting>,
    /// A direct multiverse resume waiting on the same Apply button as
    /// `pending`. No catalogue or workspace state changes before approval.
    pending_resume: Option<ResumeApproval>,
    /// What the person wants changed in the proposal currently in the tray.
    proposal_feedback: String,
    /// A proposal produced in response to pushback always comes back through
    /// Apply, even when the general Auto-accept switch is on.
    revision_requires_approval: bool,
    /// The returned revision (or stopped result) still needs explicit Apply.
    /// Keep this separate from the flag describing the running revision turn.
    pending_review_source: Option<String>,
    /// A plan already consented to, being applied off the UI thread. `apply`
    /// walks every rite and performs them against the store — founding,
    /// waking and opening Gods, reading registries — which can take long
    /// enough on a wide casting to freeze the window and tempt a force-quit.
    /// It runs in a thread instead; acceptance answers at once.
    applying: Option<Receiver<Result<Vec<String>, String>>>,
    applying_abraxas: bool,
    /// Plans consented to while another apply is still in flight, in the
    /// order they were accepted. One apply runs at a time — a second thread
    /// racing it could apply two plans whose rites interleave wrongly — so
    /// each waits here and is dispatched the moment the one before lands.
    waiting: std::collections::VecDeque<(Casting, kaos_universe::Multiverse)>,
    /// The "Run in background" tickbox next to Apply, in `consent_ui`.
    background_cast: bool,
    /// The Auto-accept tickbox: when on, a planned ritual is applied as soon
    /// as it is written; when off, it waits in `pending` for a person to
    /// press Apply. Either way every rite is still shown, folded. Saved with
    /// the rest of the view in `cosmos.json`, so it survives a restart.
    auto_accept: bool,
    /// The global "Run every multiverse in sequence" tickbox, mirroring
    /// `KAOS_SEQUENTIAL`: the machine-wide live switch (see
    /// `kaos_agent::inference`), re-read about once a second so a flip made
    /// elsewhere shows here too. Each multiverse also has its own checkbox;
    /// its sequential host runs when this global value OR its local value is
    /// on, and its model calls use the same effective rule.
    sequential: bool,
    sequential_read: Instant,
    /// Live full-command/elevation grant for Abraxas and every multiverse
    /// agent. Like the sequencer, it is a shared switch read by running
    /// processes rather than a launch option captured once.
    allow_sudo: bool,
    allow_sudo_read: Instant,
    /// Machine-wide unrestricted filesystem and provider authority. Separate
    /// from sudo: this releases workspace path confinement for every provider
    /// and every existing/future Abraxas, God and worker turn.
    full_machine_access: bool,
    full_machine_access_read: Instant,
    /// Per-multiverse sequencing checks as last read from their registries.
    /// Cached because the chain is painted every frame; the actual inference
    /// path still reads its marker for every call and while waiting.
    sequential_scopes: std::collections::HashMap<String, bool>,
    sequential_scopes_read: Instant,
    /// The durable God-to-Abraxas mailbox is checked independently of model
    /// turns. A newly relayed message marks the owning surface for attention
    /// until the person opens it.
    upward_checked: Instant,
    upward_attention: bool,
    upward: upward::Inbox,
    attention_checked: Instant,
    attention_reading: Option<Receiver<Vec<kaos_universe::attention::Item>>>,
    /// The rites auto-accepted lately, newest last, kept so a plan that was
    /// applied without a click is still readable in full.
    accepted: Vec<Casting>,
    /// The rites each ritual would fire, described, as last planned from its
    /// "Effects" button, keyed by ritual name.
    effects: std::collections::BTreeMap<String, Vec<String>>,
    /// The imaginary space being tended: what each idea's dry run read, keyed
    /// by its address; the idea being edited (address, text as read, draft);
    /// and the new idea being written (ritual, text).
    dry_runs: std::collections::BTreeMap<String, kaos_universe::imaginary::Reading>,
    /// The Planes instrument: its list, its draft, the act on its way.
    planes: planes_view::PlanesUi,
    idea_edit: Option<(String, String, String)>,
    idea_new: (String, String),
    ask: Option<Ask>,
    /// Changes asked for on the map's editor, as rites waiting to be applied
    /// together, each with the universe it is cast in.
    staged: Vec<(Rite, String)>,
    /// Whether the proposal in `pending` is still asking for itself in a
    /// window. Auto-accept and "Later" keep any held proposal in the chat tray.
    consent_asking: bool,
    /// The Dissolve dialogs' "and unmake its Gods" tickbox. One field for both
    /// rungs, because it means the same thing at either of them, and it is
    /// cleared when a dialog closes so the next one opens careful by default.
    dissolve_gods: bool,
    name: String,
    text: String,
    decree_name: String,
    decree_text: String,
    recall: String,
    ritual_name: String,
    ritual_source: String,
    genesis_draft: String,
    /// The model field being edited, keyed by "god/being", until it is applied.
    model_draft: (String, String),
    /// Text fields being edited in Detail — names, assignments — keyed by what
    /// they edit, as (the value when editing began, the draft).
    drafts: std::collections::HashMap<String, (String, String)>,
    /// The background hosts running on this machine, as the processes
    /// themselves report them. Re-read on the slow beat with the counts: a
    /// tickbox that asked the process registry every frame would stat a
    /// directory sixty times a second to answer a question that changes when
    /// somebody clicks something.
    hosts: Vec<kaos_core::processes::Record>,
    output: output::Output,
    /// What each patched rack module keeps of its own: a scope's feed is of
    /// its source, not of the selection.
    lenses: std::collections::HashMap<u64, Lens>,
    fact: [String; 3],
    pub(crate) requests: Vec<Request>,
    pub(crate) notice: Option<String>,
    view_dirty: bool,
    view_saved: Instant,
}

impl Drop for Studio {
    fn drop(&mut self) {
        if !abraxas::keeps_working(&self.oracle_session_dir) {
            if let Some(cancel) = &self.oracle_cancel {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
}

impl Studio {
    /// The app's own Studio: the conversation arrives behind the window, because
    /// a long history takes longer to parse than the rest of opening put together.
    pub(crate) fn open() -> Self {
        Self::open_on(kaos_universe::god_store(), true)
    }

    pub(crate) fn open_in(store: PathBuf) -> Self {
        Self::open_on(store, false)
    }

    fn open_on(store: PathBuf, behind: bool) -> Self {
        let root = kaos_universe::universe_dir_in(&store);
        let open = kaos_universe::Catalog::open_in(&root)
            .map(|catalog| catalog.open_one())
            .unwrap_or(kaos_universe::Multiverse {
                id: kaos_universe::multiverse::PRIMORDIAL.into(),
                name: "Primordial".into(),
                root: root.clone(),
            });
        // The world is founded here and not on the reader's thread. Opening a
        // registry creates what it opens, and this is one small file however
        // many Gods stand below it — what is worth handing to the reader is
        // the walk of the store, not the founding of the place it walks. A
        // place that returned before its own directory existed would hand back
        // a root nothing could be written to, and would race its own reader
        // over founding it.
        let _ = Registry::open_in(&open.root);
        // The reader stands up with the place and dies with it: when the
        // Studio goes, the wishes end, and the loop ends with them.
        let (wishes, asked) = channel::<Wish>();
        let (answered, readings) = channel::<Reading>();
        std::thread::Builder::new()
            .name("kaos-multiverse-reader".into())
            .spawn(move || {
                while let Ok(wish) = asked.recv() {
                    let wake = wish.wake.clone();
                    let reading = read(wish);
                    // Unchanged catalogue reads used to wake the whole window
                    // twice per reader per beat. The scheduled resync collects
                    // quiet results; changed data still wakes the UI immediately.
                    let changed = reading.world.is_some()
                        || reading.grove.is_some()
                        || reading.notice.is_some();
                    if answered.send(reading).is_err() {
                        break;
                    }
                    if changed {
                        if let Some(ctx) = wake {
                            ctx.request_repaint();
                        }
                    }
                }
            })
            .expect("the multiverse reader starts");
        let mut studio = Self {
            selected: None,
            log: std::collections::VecDeque::new(),
            flights: Vec::new(),
            gods: GodCache::new(),
            wishes,
            readings,
            reading: false,
            wake: None,
            store,
            open,
            multiverses: Vec::new(),
            synced: Instant::now() - RESYNC * 2,
            counted: Instant::now() - RECOUNT * 2,
            universes: Vec::new(),
            active: kaos_universe::universes::ORIGIN.into(),
            focus: kaos_universe::universes::ORIGIN.into(),
            world: World {
                store: PathBuf::new(),
                gods: Vec::new(),
            },
            tally: Tally::default(),
            memory: Memory::default(),
            facts: Vec::new(),
            trail: Trail::default(),
            chain_query: String::new(),
            chain_status: chain::Status::All,
            chain_scope: None,
            chain_index: chain::Index::default(),
            face: Face::Home,
            interface: loom::Interface::default(),
            loom_app: false,
            loom: loom::Loom::default(),
            logos: logos_view::View::default(),
            inspector: Inspector::Detail,
            map_inspector: false,
            home_viewport: egui::ViewportId::ROOT,
            map_away: None,
            dialog_viewport: None,
            tree: tree::Tree::default(),
            grove: tree::Grove::default(),
            grove_laws: false,
            grove_open: String::new(),
            unread: true,
            conversation: Vec::new(),
            draft: String::new(),
            // Empty follows KAOS_MODEL, read when Abraxas is asked: a model
            // captured here was whatever the setting said when the window
            // opened, so setting it afterwards changed nothing and Abraxas
            // kept asking the simulated provider.
            model: String::new(),
            auto_seen: false,
            followed_up: false,
            keep_working: false,
            adopted: None,
            holder_reading: None,
            holder_checked: Instant::now() - Duration::from_secs(1),
            #[cfg(test)]
            hold_followups: false,
            oracle: None,
            oracle_cancel: None,
            oracle_paused: false,
            oracle_session_dir: kaos_core::sessions::Store::default_store()
                .dir()
                .to_path_buf(),
            scheduled_jobs: Vec::new(),
            scheduled_checked: Instant::now() - Duration::from_secs(5),
            scheduled_host_checked: Instant::now() - Duration::from_secs(5),
            scheduled_pending: None,
            oracle_steps: None,
            acts: Vec::new(),
            voice: true,
            mirror: mirror::Mirror::default(),
            conversation_loading: None,
            oracle_activity: String::new(),
            oracle_status: Default::default(),
            oracle_inbox: None,
            oracle_unread: VecDeque::new(),
            oracle_trace: Vec::new(),
            oracle_progress: None,
            external_progress: None,
            oracle_updates: Vec::new(),
            queued: VecDeque::new(),
            btw: None,
            btw_thread: Vec::new(),
            btw_open: false,
            btw_draft: String::new(),
            btw_focus: false,
            mirrored_queue: VecDeque::new(),
            mirrored_can_steer: false,
            pending: None,
            pending_resume: None,
            proposal_feedback: String::new(),
            revision_requires_approval: false,
            pending_review_source: None,
            applying: None,
            applying_abraxas: false,
            waiting: VecDeque::new(),
            background_cast: false,
            auto_accept: false,
            sequential: kaos_agent::inference::sequential(),
            sequential_read: Instant::now(),
            allow_sudo: kaos_agent::inference::multiverse_sudo_allowed(),
            allow_sudo_read: Instant::now(),
            full_machine_access: kaos_agent::inference::full_machine_access(),
            full_machine_access_read: Instant::now(),
            sequential_scopes: std::collections::HashMap::new(),
            sequential_scopes_read: Instant::now() - Duration::from_secs(2),
            upward_checked: Instant::now() - Duration::from_secs(2),
            upward_attention: false,
            upward: upward::Inbox::default(),
            attention_checked: Instant::now() - Duration::from_secs(1),
            attention_reading: None,
            accepted: Vec::new(),
            effects: std::collections::BTreeMap::new(),
            dry_runs: std::collections::BTreeMap::new(),
            planes: planes_view::PlanesUi::default(),
            idea_edit: None,
            idea_new: (String::new(), String::new()),
            ask: None,
            staged: Vec::new(),
            consent_asking: false,
            dissolve_gods: false,
            name: String::new(),
            text: String::new(),
            decree_name: String::new(),
            decree_text: String::new(),
            recall: String::new(),
            ritual_name: String::new(),
            ritual_source: String::new(),
            genesis_draft: String::new(),
            hosts: Vec::new(),
            model_draft: (String::new(), String::new()),
            drafts: std::collections::HashMap::new(),
            output: output::Output::default(),
            lenses: std::collections::HashMap::new(),
            fact: Default::default(),
            requests: Vec::new(),
            notice: None,
            view_dirty: false,
            view_saved: Instant::now(),
        };
        let view: Value = kaos_core::write_behind::read(&root.join("cosmos.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null);
        studio.face = Face::restored(view["face"].as_str().unwrap_or_default());
        studio.interface =
            loom::Interface::restored(view["interface"].as_str().unwrap_or_default());
        studio.loom.restore(&view["loom"]);
        studio.inspector = Inspector::restored(view["inspector"].as_str().unwrap_or_default());
        studio.tree.mode = tree::Mode::restored(view["tree"].as_str().unwrap_or_default());
        studio.tree.layers = tree::Layers::restored(&view["layers"]);
        studio.tree.map.restore(&view["map"]);
        // Auto-accept is part of the view: ticked once, it is still ticked
        // after a restart, and a cosmos.json that never heard of it opens
        // with the safe default — every rite waits for a person.
        studio.auto_accept = view["autoAccept"].as_bool().unwrap_or(false);
        // One Auto-accept for every Abraxas view: a flag beside the catalogue.
        // A view saved with it ticked before the flag existed ticks the flag.
        let flag = studio.auto_accept_flag().exists();
        if studio.auto_accept && !flag {
            let _ = std::fs::write(studio.auto_accept_flag(), "");
        }
        studio.auto_accept |= flag;
        studio.auto_seen = studio.auto_accept;
        studio.oracle_paused = view["abraxasPaused"].as_bool().unwrap_or(false);
        // The background tick is part of the view too, and its default is
        // the opposite of auto-accept's: casting in the background is the
        // ordinary way to run, so a cosmos.json that never heard of it opens
        // with the tick already set.
        studio.background_cast = view["backgroundCast"].as_bool().unwrap_or(true);
        studio.queued = view["abraxasQueued"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(QueuedAsk::restored)
            .collect();
        if behind {
            let (send, receive) = channel();
            let read_from = root.clone();
            let spawned = std::thread::Builder::new()
                .name("abraxas-history".into())
                .spawn(move || {
                    let _ = send.send(read_conversation(&read_from));
                });
            if spawned.is_ok() {
                studio.conversation_loading = Some(receive);
            } else {
                studio.land_conversation(read_conversation(&root));
            }
        } else {
            studio.land_conversation(read_conversation(&root));
        }
        // The first reading is asked for, not waited on. A store with a
        // thousand Gods in it takes half a second to read, and half a second
        // of a window that will not paint is how this place used to greet a
        // big multiverse. It opens saying it is reading, and fills in.
        studio.send(true);
        studio
    }

    /// Ask the reader for everything, and note that the beat has been struck.
    fn send(&mut self, recount: bool) {
        let wish = self.wish(recount);
        if self.wishes.send(wish).is_ok() {
            self.reading = true;
        }
        self.synced = Instant::now();
        if recount {
            self.counted = Instant::now();
        }
    }

    /// Where the catalogue of multiverses lives.
    pub(crate) fn root(&self) -> PathBuf {
        kaos_universe::universe_dir_in(&self.store)
    }

    fn catalog(&self) -> Result<kaos_universe::Catalog, String> {
        kaos_universe::Catalog::open_in(&self.root())
    }

    /// The registry of the open multiverse. Everything below — universes,
    /// Gods, laws, memory, rituals — is read through this, so entering another
    /// multiverse changes the whole page at once.
    fn registry(&self) -> Result<Registry, String> {
        Registry::open_in(&self.open.root)
    }

    /// What a reset restores is where you are: Home, at the top of the chain,
    /// with the camera fitted. The panel arrangements themselves are swept by
    /// [`crate::DockLayout::reset_all`], as everywhere else in Kaos.
    pub(crate) fn reset_layouts(&mut self) {
        self.trail = Trail::default();
        self.face = Face::Home;
        self.inspector = Inspector::Detail;
    }

    /// Whether Abraxas is thinking, for the rail's activity count.
    pub(crate) fn active_count(&self) -> usize {
        usize::from(self.abraxas_active())
    }

    pub(crate) fn control_confirmation_pending(&self) -> bool {
        self.ask.is_some()
    }

    /// Messages waiting for their own Abraxas turn, for the app API and the
    /// window's persistent queue indicator.
    pub(crate) fn queued_state(&self) -> Vec<Value> {
        self.queued
            .iter()
            .enumerate()
            .map(|(index, queued)| {
                json!({"index": index, "id": queued.id, "message": queued.message, "model": queued.model})
            })
            .collect()
    }

    pub(crate) fn control_queue(&mut self, action: &str, index: usize) -> Result<Value, String> {
        match action {
            "list" => Ok(json!({"queued": self.queued_state()})),
            "remove" | "cancel" => {
                let removed = self
                    .queued
                    .remove(index)
                    .ok_or("no queued message at that index")?;
                self.save_now();
                Ok(json!({"removed": removed.message, "queued": self.queued_state()}))
            }
            "steer" => {
                let message = self
                    .queued
                    .get(index)
                    .ok_or("no queued message at that index")?
                    .message
                    .clone();
                self.steer_message(&message)?;
                self.queued.remove(index);
                self.save_now();
                Ok(json!({"steered": message, "queued": self.queued_state()}))
            }
            "start" => {
                if self.abraxas_active() || self.applying.is_some() {
                    return Err("Abraxas is busy; this message remains queued".into());
                }
                let queued = self
                    .queued
                    .remove(index)
                    .ok_or("no queued message at that index")?;
                self.model = queued.model;
                self.oracle_paused = false;
                self.view_dirty = true;
                self.summon(queued.message);
                Ok(json!({"started": true, "queued": self.queued_state()}))
            }
            "clear" => {
                let cleared: Vec<Value> = self
                    .queued
                    .drain(..)
                    .map(|queued| json!({"message": queued.message, "model": queued.model}))
                    .collect();
                self.save_now();
                Ok(json!({"cleared": cleared, "queued": self.queued_state()}))
            }
            _ => Err("queue action must be list, start, steer, cancel, remove or clear".into()),
        }
    }

    fn steering_inbox(&self) -> Option<PathBuf> {
        if self.oracle_paused || self.abraxas_stopping() {
            return None;
        }
        if self.oracle.is_some() {
            return self.oracle_inbox.clone();
        }
        self.adopted
            .as_ref()
            .and_then(|holder| {
                holder
                    .result
                    .as_ref()
                    .map(|path| path.with_extension("inbox"))
            })
            .or_else(|| {
                self.scheduled_jobs
                    .iter()
                    .find(|job| job["status"] == "running")
                    .and_then(|job| job["inbox"].as_str().map(PathBuf::from))
            })
    }

    fn steer_message(&mut self, message: &str) -> Result<(), String> {
        let inbox = self
            .steering_inbox()
            .ok_or("No running turn can take this message yet; it remains queued.")?;
        if inbox.with_extension("result").exists()
            || abraxas::followups_paused(&self.oracle_session_dir)
        {
            return Err("That turn has finished or stopped; the message remains queued.".into());
        }
        deliver_follow_up(inbox, message.to_string()).map_err(|error| {
            format!("Could not steer the turn; the message remains queued: {error}")
        })?;
        self.remember_line(true, message.to_string());
        Ok(())
    }

    fn request_queue_control(&mut self, action: &'static str, id: String) {
        if !self.voice {
            self.requests.push(Request::QueueControl { action, id });
        } else if let Some(index) = self.queued.iter().position(|queued| queued.id == id) {
            if let Err(error) = self.control_queue(action, index) {
                self.notice = Some(error);
            }
        }
    }

    fn steer_draft(&mut self) {
        let message = self.draft.clone();
        if !self.voice {
            self.requests.push(Request::Steer(message));
        } else {
            match self.steer_message(&message) {
                Ok(()) => self.draft.clear(),
                Err(error) => self.notice = Some(error),
            }
        }
    }

    /// The Multiverse surface as the app API sees it. Keep this bounded: the
    /// catalogue and every workspace already have dedicated context APIs; this
    /// is the live control state a person can see and act on in the panel.
    pub(crate) fn app_state(&self) -> Value {
        let pending = self.pending.as_ref().map(|casting| {
            json!({
                "source":casting.source,
                "rites":casting.rites.iter().map(kaos_universe::rite::Rite::describe).collect::<Vec<_>>(),
                "destructive":casting.destructive()
            })
        });
        json!({
            "multiverse":{"id":self.open.id,"name":self.open.name,"root":self.open.root},
            "summary":self.roster_summary(),
            "model":self.abraxas_model(),"model_override":self.model,
            "active":self.abraxas_active(),"stopping":self.abraxas_stopping(),
            "queued":self.queued_state(),"pending":pending,"applying":self.applying.is_some(),
            "god_reports":self.upward_state(),
            "control_confirmation_pending":self.ask.is_some(),
            "auto_accept":self.auto_accept,"background":self.background_cast,
            "keep_working": self.keeps_working_when_closed(),
            "global_sequential":kaos_agent::inference::sequential(),
            "local_sequential":kaos_agent::inference::scope_sequential(&self.open.root),
            "sudo":kaos_agent::inference::multiverse_sudo_allowed(),
            "full_machine_access":kaos_agent::inference::full_machine_access(),
            "notice":self.notice
        })
    }

    /// Apply the non-rite controls the Multiverse panel exposes. Rite approval
    /// is deliberately absent: an agent may prepare, navigate, dismiss or take
    /// pushback, but the visible Apply gesture remains the person's consent.
    pub(crate) fn app_control(&mut self, value: &Value) -> Result<Value, String> {
        let action = value["action"]
            .as_str()
            .map(str::trim)
            .filter(|action| !action.is_empty())
            .ok_or("missing action")?;
        match action {
            "open" => {
                let selector = value["multiverse"]
                    .as_str()
                    .map(str::trim)
                    .filter(|selector| !selector.is_empty())
                    .ok_or("missing multiverse")?;
                let target = self.catalog()?.resolve(selector)?;
                self.enter(&target);
                Ok(json!({"multiverse":target.id,"name":target.name,"opened":true}))
            }
            "model" => {
                let model = value["model"]
                    .as_str()
                    .map(str::trim)
                    .ok_or("model must be a string; empty follows the global model")?;
                self.model = model.to_string();
                self.view_dirty = true;
                self.save_now();
                Ok(
                    json!({"model":self.abraxas_model(),"model_override":model,"applies":"next Abraxas turn"}),
                )
            }
            "keep_working" => {
                let on = value["on"]
                    .as_bool()
                    .ok_or("keep_working needs boolean `on`")?;
                abraxas::keep_working(&self.oracle_session_dir, on)?;
                self.keep_working = on;
                Ok(json!({"keep_working":on}))
            }
            "auto_accept" => {
                let on = value["on"]
                    .as_bool()
                    .ok_or("auto_accept needs boolean `on`")?;
                self.set_auto_accept(on);
                Ok(json!({"auto_accept":self.auto_accept}))
            }
            "background" => {
                let on = value["on"]
                    .as_bool()
                    .ok_or("background needs boolean `on`")?;
                self.background_cast = on;
                self.view_dirty = true;
                self.requests.push(Request::ReconcileSequencer {
                    root: kaos_universe::root::Root::active(),
                });
                self.save_now();
                Ok(json!({"background":on,"status":"runtime update requested"}))
            }
            "sequence" => {
                let on = value["on"].as_bool().ok_or("sequence needs boolean `on`")?;
                let target = match value["multiverse"].as_str().map(str::trim) {
                    Some(selector) if !selector.is_empty() => self.catalog()?.resolve(selector)?,
                    _ => self.open.clone(),
                };
                self.set_multiverse_sequential(&target, on)?;
                Ok(json!({"multiverse":target.id,"sequential":on,"applied":true}))
            }
            "pushback" => {
                let message = value["message"]
                    .as_str()
                    .map(str::trim)
                    .filter(|message| !message.is_empty())
                    .ok_or("pushback needs a message")?;
                let casting = self.pending.clone().ok_or("no proposal is waiting")?;
                self.proposal_feedback = message.to_string();
                self.push_back_on(&casting);
                Ok(json!({"status":"sent_back_for_revision"}))
            }
            "dismiss" => {
                let Some(casting) = self.pending.take() else {
                    return Err("no proposal is waiting".into());
                };
                self.finish_inbox_proposal(&casting.source);
                self.pending_review_source = None;
                self.pending_resume = None;
                self.proposal_feedback.clear();
                self.acknowledge_schedule();
                self.save_now();
                Ok(json!({"status":"dismissed"}))
            }
            // Resume and pause are whole: the catalogue flag alone is undone
            // by the next runtime reconcile, which runs only what background
            // or sequencing keeps, so each also sets what keeps it running.
            "resume" => {
                let target = match value["multiverse"].as_str().map(str::trim) {
                    Some(selector) if !selector.is_empty() => self.catalog()?.resolve(selector)?,
                    _ => self.open.clone(),
                };
                self.catalog()?.resume(&target)?;
                let keeper = if target.id == self.open.id {
                    self.background_cast = true;
                    self.view_dirty = true;
                    self.requests.push(Request::ReconcileSequencer {
                        root: kaos_universe::root::Root::active(),
                    });
                    self.save_now();
                    "background"
                } else {
                    // Not on screen: the approved-resume path's choice, a
                    // sequential host, which runs it without opening it here.
                    self.set_multiverse_sequential(&target, true)?;
                    "sequential"
                };
                abraxas::pause_followups(&self.oracle_session_dir, false)?;
                self.oracle_paused = false;
                Ok(
                    json!({"multiverse":target.id,"resumed":true,"kept_running_by":keeper,
                    "status":"catalogue resumed; host reconciliation is queued for the next frame; raise paused, held or failed beings with rites"}),
                )
            }
            "pause" => {
                let target = match value["multiverse"].as_str().map(str::trim) {
                    Some(selector) if !selector.is_empty() => self.catalog()?.resolve(selector)?,
                    _ => self.open.clone(),
                };
                if kaos_agent::inference::sequential() {
                    return Err(
                        "global sequential scheduling keeps every multiverse running; \
                        turn it off first with {\"op\":\"settings.set\"} or the Settings pane"
                            .into(),
                    );
                }
                if target.id == self.open.id {
                    self.background_cast = false;
                    self.view_dirty = true;
                    self.save_now();
                }
                if kaos_agent::inference::scope_sequential(&target.root) {
                    self.set_multiverse_sequential(&target, false)?;
                }
                self.catalog()?.pause(&target)?;
                self.requests.push(Request::ReconcileSequencer {
                    root: kaos_universe::root::Root::active(),
                });
                Ok(json!({"multiverse":target.id,"paused":true,
                    "status":"its hosts stop on the window's next frame; queued work waits intact"}))
            }
            "stop_abraxas" => {
                self.stop_abraxas_now();
                Ok(json!({"status":"stopped","abraxas":true}))
            }
            "stop" => {
                self.ask = Some(Ask::StopMultiverse {
                    multiverse: self.open.id.clone(),
                    label: self.open.name.clone(),
                });
                Ok(json!({"status":"awaiting_confirmation","multiverse":self.open.id}))
            }
            other => Err(format!("unknown multiverse control {other:?}")),
        }
    }

    pub(crate) fn wants_attention(&self) -> bool {
        self.upward_attention
    }

    pub(crate) fn read_attention(&mut self) {
        self.upward_attention = false;
    }

    /// Re-read the multiverse: universes, Gods, the focused universe's memory,
    /// and the simulation.
    /// Re-read the multiverse: universes, Gods, the focused universe's memory,
    /// and the simulation.
    ///
    /// The reading itself happens on the reader's thread. A store with a
    /// thousand Gods in it is a few hundred milliseconds of disk and decoding,
    /// and a few hundred milliseconds spent here is a window that stops
    /// answering twice a second — the stutter is not the multiverse being big,
    /// it is the window doing the multiverse's reading. So the beat sends a
    /// wish and returns; the answer is taken up whenever it lands.
    ///
    /// `force` is used by deterministic fixture setup. Navigation uses the
    /// asynchronous path, including while an older reading is in flight.
    fn sync(&mut self, force: bool) {
        self.collect_reading();
        if force {
            // Whatever is already in flight describes the place as it was
            // before this call: its caches are worth having, its reading is
            // not. Waiting for it costs one beat's work and keeps the store
            // from being read cold.
            self.await_reading(false);
            let wish = self.wish(true);
            let reading = read(wish);
            self.adopt(reading);
            self.synced = Instant::now();
            self.counted = Instant::now();
            return;
        }
        if self.synced.elapsed() < RESYNC || self.reading {
            return;
        }
        self.synced = Instant::now();
        let recount = self.counted.elapsed() >= RECOUNT;
        if recount {
            self.counted = Instant::now();
        }
        let wish = self.wish(recount);
        if self.wishes.send(wish).is_ok() {
            self.reading = true;
        }
    }

    /// What to ask for, with the caches taken out of this place and put in the
    /// wish. While a wish is out this place holds none of them, which is why
    /// only one is ever out at a time.
    fn wish(&mut self, recount: bool) -> Wish {
        Wish {
            store: self.store.clone(),
            open: self.open.clone(),
            focus: self.focus.clone(),
            laws: self.tree.layers.laws,
            recount,
            // The God cache is the reader's to hold while it works: nothing
            // draws it, and copying every household in the store to lend it
            // out is the copy this whole arrangement exists to avoid.
            gods: std::mem::take(&mut self.gods),
            // These three are drawn — the chain is the multiverses and their
            // universes — so the reader is lent a copy rather than handed the
            // originals. Handing them over emptied the ladder for the frame
            // that asked, and the frame that asked is one of every two a
            // second: the chain flickered at exactly the beat.
            multiverses: self.multiverses.clone(),
            universes: self.universes.clone(),
            flights: self.flights.clone(),
            holds: (
                self.world.store.clone(),
                self.grove_open.clone(),
                self.grove_laws,
            ),
            wake: self.wake.clone(),
        }
    }

    /// Take up a reading that has landed, if one has.
    fn collect_reading(&mut self) {
        if !self.reading {
            return;
        }
        match self.readings.try_recv() {
            Ok(reading) => {
                self.reading = false;
                self.adopt(reading);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.reading = false,
        }
    }

    /// Wait for the reading in flight. `keep` says whether what it found is
    /// still worth having; its caches always are.
    fn await_reading(&mut self, keep: bool) {
        if !self.reading {
            return;
        }
        self.reading = false;
        let Ok(mut reading) = self.readings.recv() else {
            return;
        };
        if !keep {
            reading.got = None;
            reading.notice = None;
        }
        // A picture grown for a multiverse the window has left is not kept,
        // however fresh it is.
        if reading.asked != self.open.id {
            reading.grove = None;
        }
        self.adopt(reading);
    }

    /// Take a reading up. The caches come back whatever happened; what was
    /// found is taken only when it still describes where the window is — a
    /// reading of the multiverse somebody has just left describes a place that
    /// is no longer on the screen.
    fn adopt(&mut self, reading: Reading) {
        self.gods = reading.gods;
        self.multiverses = reading.multiverses;
        if reading.asked != self.open.id {
            // Return the reader's cache, but never replace the selected
            // multiverse with a result for the previous selection.
            self.stale();
            return;
        }
        self.universes = reading.universes;
        self.flights = reading.flights;
        let chain_changed = reading.world.is_some() || reading.grove.is_some();
        if let Some(world) = reading.world {
            self.world = world;
        }
        if let Some(grove) = reading.grove {
            self.grove = grove;
            self.grove_open = reading.grove_open;
            self.grove_laws = reading.laws;
        }
        if chain_changed {
            self.tally = Tally::of(&self.world, &self.grove, &self.grove_open);
            self.chain_index = chain::Index::of(&self.grove, &self.world);
        }
        if reading.asked != self.open.id {
            return;
        }
        self.open = reading.open;
        if let Some(notice) = reading.notice {
            self.notice = Some(notice);
        }
        let Some(got) = reading.got else {
            return;
        };
        self.active = got.active;
        if let Some(seen) = got.logos {
            self.logos.adopt(seen);
        }
        let (asked, found) = got.focus;
        if std::mem::take(&mut self.unread) {
            // What a place opens on is the active universe, whatever the view
            // it was built with said — the same thing the first read has
            // always settled, now settled when that read lands.
            self.focus.clone_from(&self.active);
        } else if self.focus == asked {
            // The inspector may have been moved while the reading was out;
            // only the universe it was actually asked about can be corrected.
            self.focus = found;
        }
        if let Some((facts, memory, hosts)) = got.counted {
            self.facts = facts;
            self.memory = memory;
            self.hosts = hosts;
        }
    }

    /// Ask for everything to be re-read on the next frame.
    fn stale(&mut self) {
        self.synced = Instant::now() - RESYNC * 2;
        self.counted = Instant::now() - RECOUNT * 2;
    }

    /// The picture grown from what this place is holding, for the one caller
    /// that grows it on the window's thread: the tree, when laws are turned
    /// on or off and the grove has to answer before the next beat.
    fn grow_grove(&self) -> tree::Grove {
        grow_grove(
            &self.multiverses,
            &self.world,
            &self.open.id,
            &self.flights,
            self.tree.layers.laws,
        )
    }
}

/// Every multiverse as one grove: a trunk each, its universes as boughs,
/// their Gods as branches, every agent under the agent it reports to, and
/// the ties across each multiverse — what a universe receives, which
/// beings may talk, and what is in flight between them right now.
fn grow_grove(
    multiverses: &[(kaos_universe::Multiverse, Value)],
    world: &World,
    open_id: &str,
    flights: &[(Key, Key, String)],
    laws_too: bool,
) -> tree::Grove {
    /// An agent and everyone under it. `drawn` is every being already in
    /// the picture, so a manager loop in a workspace — or two beings
    /// sharing an id — ends the branch instead of growing it forever.
    fn branch(
        multiverse: &str,
        god: &kaos_universe::cosmos::God,
        being: &kaos_universe::cosmos::Being,
        universe: &str,
        under: &std::collections::HashMap<u64, Vec<usize>>,
        drawn: &mut std::collections::HashSet<u64>,
    ) -> tree::Limb {
        let mut limb = tree::Limb::new(
            tree::Spot::at(multiverse, Key::Being(god.id.clone(), being.id)),
            being.name.clone(),
            match being.role.as_str() {
                "manager" => "agent · manager",
                "program" => "agent · program",
                _ => "agent",
            },
            universe,
        )
        .noting(format!(
            "{}{} · {}",
            chain::Status::of(being).label(),
            if being.queued > 0 {
                format!(" · {} queued", being.queued)
            } else {
                String::new()
            },
            if being.model.is_empty() {
                "inherits its model".into()
            } else {
                being.model.clone()
            }
        ));
        limb.hot = being.working();
        limb.crowned = being.vigil.is_some();
        if being.role == "program" {
            limb = limb.animated(being.task.clone());
            limb.performed = kaos_universe::theurgy::latest(&god.root, &being.name)
                .map(|value| tree::Performed::of(&value));
        }
        drawn.insert(being.id);
        // Who reports to this one, read off the God's manager index. That
        // index is built once per God, in `hangs_under`. Scanning the whole
        // household for each being of it — and then scanning it again to turn
        // each id back into the being — is the square of the household, twice
        // over, and a God with two hundred agents was paying both every beat.
        for &child in under.get(&being.id).map_or(&[][..], Vec::as_slice) {
            let child = &god.beings[child];
            if drawn.contains(&child.id) {
                continue;
            }
            limb.hang(branch(multiverse, god, child, universe, under, drawn));
        }
        limb
    }

    /// One God's household, as manager id → where each of its reports sits in
    /// `beings`. A being that manages itself is nobody's report, which is what
    /// ends a branch rather than growing it forever.
    fn hangs_under(god: &kaos_universe::cosmos::God) -> std::collections::HashMap<u64, Vec<usize>> {
        let mut under: std::collections::HashMap<u64, Vec<usize>> =
            std::collections::HashMap::new();
        for (at, being) in god.beings.iter().enumerate() {
            if let Some(manager) = being.manager {
                if manager != being.id {
                    under.entry(manager).or_default().push(at);
                }
            }
        }
        under
    }
    let mut grove = tree::Grove::default();
    // Every God lives in one shared store and is placed in at most one
    // multiverse. The store is read once (it already is, as the world);
    // each multiverse then takes only the Gods placed in it. A God placed
    // nowhere belongs to the open multiverse's origin, and nowhere else —
    // otherwise every unplaced God is drawn again under every trunk.
    let registries: Vec<_> = multiverses
        .iter()
        .filter(|(multiverse, _)| multiverse.root.is_dir())
        .filter_map(|(multiverse, state)| Some((multiverse, state, multiverse.registry().ok()?)))
        .map(|(multiverse, state, registry)| {
            let placements = registry.placements();
            (multiverse, state, registry, placements)
        })
        .collect();
    let placed_anywhere: std::collections::HashSet<&str> = registries
        .iter()
        .flat_map(|(_, _, _, placements)| placements.keys().map(String::as_str))
        .collect();
    for (multiverse, state, registry, placements) in &registries {
        let open = multiverse.id == open_id;
        let home_of = |god: &kaos_universe::cosmos::God| -> Option<String> {
            match placements.get(&god.id) {
                Some(universe) => Some(universe.clone()),
                None if open && !placed_anywhere.contains(god.id.as_str()) => {
                    Some(kaos_universe::universes::ORIGIN.to_string())
                }
                None => None,
            }
        };
        let trunk_spend = kaos_core::tokens::Usage {
            prompt: state["tokens_in"].as_u64().unwrap_or(0),
            output: state["tokens_out"].as_u64().unwrap_or(0),
            calls: state["calls"].as_u64().unwrap_or(0),
            ..kaos_core::tokens::Usage::default()
        };
        let mut trunk = tree::Limb::new(
            tree::Spot::multiverse(&multiverse.id),
            multiverse.name.clone(),
            "multiverse",
            "",
        )
        .noting(format!(
            "{} Aeons · {} Archons · {} Fates · {} facts{}",
            state["universes"],
            state["gods"],
            state["laws"],
            state["facts"],
            spend_clause(trunk_spend)
        ));
        // Bucketed once per multiverse: filtering the whole store for
        // every universe is the number of universes times the number of
        // Gods, which is a lot of work to ask of a place that only wants
        // to know where each God lives.
        let mut residents: std::collections::BTreeMap<String, Vec<&kaos_universe::cosmos::God>> =
            std::collections::BTreeMap::new();
        for god in &world.gods {
            if let Some(universe) = home_of(god) {
                residents.entry(universe).or_default().push(god);
            }
        }
        for universe in registry.all() {
            let gods: Vec<&kaos_universe::cosmos::God> =
                residents.remove(&universe.id).unwrap_or_default();
            let laws = law::read(&universe);
            let mut bough = tree::Limb::new(
                tree::Spot::at(&multiverse.id, Key::Universe(universe.id.clone())),
                universe.name.clone(),
                "universe",
                &universe.id,
            )
            .noting(format!("{} Archons · {} Fates", gods.len(), laws.len()));
            for god in gods {
                let mut twig = tree::Limb::new(
                    tree::Spot::at(&multiverse.id, Key::God(god.id.clone())),
                    god.name.clone(),
                    "God",
                    &universe.id,
                )
                .noting(format!(
                    "{} Angels · {} working · {}{}",
                    god.beings.len(),
                    god.active(),
                    if god.open { "open" } else { "closed" },
                    spend_clause(god.tokens())
                ));
                twig.hot = god.active() > 0;
                // A being hangs from the God when it has no manager, is its
                // own, or its manager is gone; then anyone still missing —
                // a knot of managers reporting to each other — hangs there
                // too, so a tangled household is shown rather than lost.
                let known: std::collections::HashSet<u64> =
                    god.beings.iter().map(|being| being.id).collect();
                let under = hangs_under(god);
                let mut drawn = std::collections::HashSet::new();
                let mut household: Vec<tree::Limb> = god
                    .beings
                    .iter()
                    .filter(|being| {
                        being
                            .manager
                            .is_none_or(|manager| manager == being.id || !known.contains(&manager))
                    })
                    .map(|being| {
                        branch(&multiverse.id, god, being, &universe.id, &under, &mut drawn)
                    })
                    .collect();
                for being in &god.beings {
                    if !drawn.contains(&being.id) {
                        household.push(branch(
                            &multiverse.id,
                            god,
                            being,
                            &universe.id,
                            &under,
                            &mut drawn,
                        ));
                    }
                }
                twig.hang_all(household);
                for (a, b) in &god.links {
                    grove.links.push((
                        tree::Spot::at(&multiverse.id, Key::Being(god.id.clone(), *a)),
                        tree::Spot::at(&multiverse.id, Key::Being(god.id.clone(), *b)),
                    ));
                }
                bough.hang(twig);
            }
            if laws_too {
                for found in laws {
                    bough.hang(
                        tree::Limb::new(
                            tree::Spot::at(
                                &multiverse.id,
                                Key::Law(universe.id.clone(), found.name.clone()),
                            ),
                            found.name.clone(),
                            "law",
                            &universe.id,
                        )
                        .noting(found.text.clone()),
                    );
                }
            }
            for (to, flows) in registry.bonds_from(&universe.id) {
                grove.bonds.push((
                    tree::Spot::at(&multiverse.id, Key::Universe(universe.id.clone())),
                    tree::Spot::at(&multiverse.id, Key::Universe(to)),
                    flows
                        .iter()
                        .map(|flow| flow.label().to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                ));
            }
            trunk.hang(bough);
        }
        grove.roots.push(trunk);
    }
    // What has been acting on what, lately.
    for (from, to, verb) in flights {
        grove.talk.push((
            tree::Spot::at(open_id, from.clone()),
            tree::Spot::at(open_id, to.clone()),
            verb.clone(),
        ));
    }
    grove
}

impl Studio {
    /// Where the picture's selection points, so the tree rings what the rest
    /// of the place is on.
    fn spot(&self) -> Option<tree::Spot> {
        self.selected
            .clone()
            .map(|key| tree::Spot::at(&self.open.id, key))
    }

    /// Carry out what the picture asked for.
    fn apply_tree(&mut self, actions: Vec<tree::Action>) {
        for action in actions {
            match action {
                tree::Action::Surface => {
                    self.tree.focus = None;
                    self.tree.fit();
                }
                tree::Action::Dive(spot) => {
                    self.tree.focus = Some(spot);
                    self.tree.fit();
                }
                tree::Action::Enter(id) => {
                    if let Some((multiverse, _)) =
                        self.multiverses.iter().find(|(m, _)| m.id == id).cloned()
                    {
                        self.enter(&multiverse);
                        self.tree.focus = None;
                        self.tree.fit();
                    }
                }
                tree::Action::Open(spot) => {
                    self.map_inspector = false;
                    self.reach(spot, Face::Workspace);
                }
                tree::Action::Inspect(spot, tab) => self.inspect_map_item(spot, tab),
                tree::Action::Edit(edit) => self.stage(edit),
            }
        }
    }

    /// Turn one change asked for on the map into the rite that makes it, and
    /// hold it with the others until they are applied together. A change that
    /// cannot be undone goes through its confirmation instead, as it does
    /// from the inspector.
    fn stage(&mut self, edit: tree::Edit) {
        use tree::Edit as E;
        let here = self.open.id.clone();
        let key = |spot: &tree::Spot| {
            if spot.multiverse == here {
                spot.key.clone()
            } else {
                None
            }
        };
        let aeon = |spot: &tree::Spot| match key(spot) {
            Some(Key::Universe(id)) => Some(id),
            _ => None,
        };
        let archon = |spot: &tree::Spot| match key(spot) {
            Some(Key::God(id)) => Some(id),
            _ => None,
        };
        // A being, or an Archon standing for its own top being (id 0).
        let being = |spot: &tree::Spot| match key(spot) {
            Some(Key::Being(god, id)) => Some((god, id)),
            Some(Key::God(god)) => Some((god, 0)),
            _ => None,
        };
        let staged: Option<(Rite, String)> = match edit {
            E::CreateAeon { name } if !name.trim().is_empty() => Some((
                Rite::Create {
                    name: name.trim().to_string(),
                },
                self.active.clone(),
            )),
            E::FoundArchon {
                aeon: at,
                name,
                objective,
            } => aeon(&at).map(|universe| {
                (
                    Rite::Found {
                        universe: universe.clone(),
                        name: name.trim().to_string(),
                        objective: objective.trim().to_string(),
                        by: "person".into(),
                    },
                    universe,
                )
            }),
            E::Decree {
                aeon: at,
                name,
                text,
            } => aeon(&at).map(|universe| {
                let law = Law::new(name.trim(), text.trim(), &universe);
                (
                    Rite::Decree {
                        universe: universe.clone(),
                        law,
                    },
                    universe,
                )
            }),
            E::Repeal { aeon: at, name } => aeon(&at).map(|universe| {
                (
                    Rite::Repeal {
                        universe: universe.clone(),
                        name,
                    },
                    universe,
                )
            }),
            E::Bond { from, to, flows } => aeon(&from).zip(aeon(&to)).map(|(from, to)| {
                (
                    Rite::Bond {
                        from: from.clone(),
                        to,
                        flows,
                    },
                    from,
                )
            }),
            E::Unbond { from, to } => aeon(&from).zip(aeon(&to)).map(|(from, to)| {
                (
                    Rite::Unbond {
                        from: from.clone(),
                        to,
                    },
                    from,
                )
            }),
            E::Place {
                archon: who,
                aeon: to,
            } => archon(&who).zip(aeon(&to)).map(|(god, universe)| {
                (
                    Rite::Place {
                        god,
                        universe: universe.clone(),
                    },
                    universe,
                )
            }),
            E::Invoke {
                parent,
                name,
                task,
                manager,
            } => being(&parent).map(|(god, under)| {
                let universe = self.universe_of_god(&god);
                (
                    Rite::Invoke {
                        god,
                        name: name.trim().to_string(),
                        role: if manager { "manager" } else { "worker" }.into(),
                        under: if under == 0 {
                            String::new()
                        } else {
                            under.to_string()
                        },
                        model: String::new(),
                        domain: task.trim().to_string(),
                    },
                    universe,
                )
            }),
            E::Charge {
                being: who,
                message,
            } => being(&who).map(|(god, id)| {
                let universe = self.universe_of_god(&god);
                (
                    Rite::Charge {
                        god,
                        being: id.to_string(),
                        message: message.trim().to_string(),
                    },
                    universe,
                )
            }),
            E::Attune { being: who, model } => being(&who).map(|(god, id)| {
                let universe = self.universe_of_god(&god);
                (
                    Rite::Attune {
                        god,
                        being: id.to_string(),
                        model: model.trim().to_string(),
                    },
                    universe,
                )
            }),
            E::Watch {
                being: who,
                every,
                vigil,
            } => match (being(&who), kaos_universe::vigil::Vigil::new(every, &vigil)) {
                (Some((god, id)), Ok(vigil)) => {
                    let universe = self.universe_of_god(&god);
                    Some((
                        Rite::Consecrate {
                            god,
                            being: id.to_string(),
                            vigil,
                        },
                        universe,
                    ))
                }
                (_, Err(error)) => {
                    self.notice = Some(error);
                    return;
                }
                _ => None,
            },
            E::Release { being: who } => being(&who).map(|(god, id)| {
                let universe = self.universe_of_god(&god);
                (
                    Rite::Release {
                        god,
                        being: id.to_string(),
                    },
                    universe,
                )
            }),
            E::Link { a, b } => match (being(&a), being(&b)) {
                (Some((god, a)), Some((other, b))) if god == other && a != b => {
                    let universe = self.universe_of_god(&god);
                    Some((
                        Rite::Bind {
                            god,
                            a: a.to_string(),
                            b: b.to_string(),
                        },
                        universe,
                    ))
                }
                (Some(_), Some(_)) => {
                    self.notice =
                        Some("Only two different beings of one Archon can be linked".into());
                    return;
                }
                _ => None,
            },
            E::Stop { being: who } => being(&who).map(|(god, id)| {
                let universe = self.universe_of_god(&god);
                (
                    Rite::Banish {
                        god,
                        being: id.to_string(),
                    },
                    universe,
                )
            }),
            E::Resume { being: who } => being(&who).map(|(god, id)| {
                let universe = self.universe_of_god(&god);
                (
                    Rite::Resume {
                        god,
                        being: id.to_string(),
                    },
                    universe,
                )
            }),
            E::Erase { being: who, label } => {
                if let Some((god, id)) = being(&who) {
                    let universe = self.universe_of_god(&god);
                    self.ask = Some(Ask::Erase {
                        god,
                        being: id,
                        label,
                        universe,
                    });
                }
                return;
            }
            E::Unmake { archon: who, label } => {
                if let Some(god) = archon(&who) {
                    let universe = self.universe_of_god(&god);
                    self.ask = Some(Ask::Unmake {
                        god,
                        label,
                        universe,
                    });
                }
                return;
            }
            E::Dissolve { aeon: at } => {
                if let Some(universe) = aeon(&at) {
                    self.ask = Some(Ask::Dissolve { universe });
                }
                return;
            }
            E::Proclaim { aeon: at, text } => aeon(&at).map(|universe| {
                (
                    Rite::Proclaim {
                        universe: universe.clone(),
                        text: text.trim().to_string(),
                    },
                    universe,
                )
            }),
            E::Remember { aeon: at, text } => aeon(&at).map(|universe| {
                (
                    Rite::Remember {
                        universe: universe.clone(),
                        subject: "person".into(),
                        verb: "noted".into(),
                        object: text.trim().chars().take(60).collect(),
                        text: text.trim().to_string(),
                    },
                    universe,
                )
            }),
            E::Grant {
                aeon: at,
                shots,
                every,
            } => match (
                aeon(&at),
                kaos_universe::hints::Grant::new(shots, every, ""),
            ) {
                (Some(universe), Ok(grant)) => Some((
                    Rite::Grant {
                        universe: universe.clone(),
                        grant,
                    },
                    universe,
                )),
                (_, Err(error)) => {
                    self.notice = Some(error);
                    return;
                }
                _ => None,
            },
            E::Withhold { aeon: at } => aeon(&at).map(|universe| {
                (
                    Rite::Withhold {
                        universe: universe.clone(),
                        god: String::new(),
                    },
                    universe,
                )
            }),
            E::CreateAeon { .. } => {
                self.notice = Some("A new Aeon needs a name".into());
                return;
            }
        };
        match staged {
            Some(staged) => self.staged.push(staged),
            None => {
                self.notice =
                    Some("That change is for another Pleroma: enter it first, then edit it".into());
            }
        }
    }

    /// Cast every staged change, in the order it was made.
    fn apply_staged(&mut self) {
        for (rite, universe) in std::mem::take(&mut self.staged) {
            self.cast(rite, &universe);
        }
        self.stale();
    }

    /// The changes waiting to be applied, above the map while there are any.
    fn staged_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        if self.staged.is_empty() {
            return;
        }
        let mut drop = None;
        let (mut apply, mut discard) = (false, false);
        egui::Frame::none()
            .fill(ink.chrome)
            .stroke(egui::Stroke::new(1.0, ink.control()))
            .rounding(egui::Rounding::same(12.0))
            .inner_margin(egui::Margin::symmetric(14.0, 10.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(crate::kit::signpost(
                        &format!("{} change(s) to apply", self.staged.len()),
                        ink,
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let n = self.staged.len();
                        if crate::kit::primary(ui, ink, &format!("Apply {n}")).clicked() {
                            apply = true;
                        }
                        if crate::kit::quiet(ui, ink, "Discard").clicked() {
                            discard = true;
                        }
                    });
                });
                ui.add_space(4.0);
                for (n, (rite, _)) in self.staged.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.colored_label(ink.accent, "◆");
                        ui.label(egui::RichText::new(rite.describe()).color(ink.ink));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new("×").frame(false))
                                .on_hover_text("Leave this change out")
                                .clicked()
                            {
                                drop = Some(n);
                            }
                        });
                    });
                }
            });
        ui.add_space(8.0);
        if let Some(n) = drop {
            self.staged.remove(n);
        }
        if discard {
            self.staged.clear();
        }
        if apply {
            self.apply_staged();
        }
    }

    /// Go to a body the picture pointed at, entering its multiverse first
    /// when it is not the open one.
    fn reach(&mut self, spot: tree::Spot, face: Face) {
        if spot.multiverse != self.open.id {
            let Some((multiverse, _)) = self
                .multiverses
                .iter()
                .find(|(m, _)| m.id == spot.multiverse)
                .cloned()
            else {
                return;
            };
            self.enter(&multiverse);
        }
        let Some(key) = spot.key else {
            self.trail = Trail::to_multiverse(&self.open.id);
            self.selected = None;
            self.show(face, Some(Inspector::Detail));
            return;
        };
        self.walk_to(&key);
        self.selected = Some(key.clone());
        let inspector = if matches!(key, Key::God(_) | Key::Being(_, _)) {
            Inspector::Output
        } else {
            Inspector::Detail
        };
        self.show(face, (face == Face::Workspace).then_some(inspector));
    }

    /// Plan a ritual from the Cosmos. Unqualified beings belong to the first
    /// God of the focused universe, as they do in `kaos pleroma cast`.
    fn plan(&self, source: &str, by: &str) -> Result<Casting, String> {
        let registry = self.registry()?;
        let universe = registry.resolve(&self.focus)?;
        let god = self
            .world
            .in_universe(&universe)
            .first()
            .map(|g| g.id.clone())
            .unwrap_or_default();
        plan(
            source,
            &Officiant {
                registry: &registry,
                cosmos: &self.world,
                universe,
                god,
                by: by.into(),
            },
        )
    }

    /// Queue rites for the window to cast as one casting, by `by` — `"loom"`
    /// for the Loom's own controls, so the chronicle says where it came from.
    pub(crate) fn cast_all(&mut self, rites: Vec<Rite>, universe: &str, by: &str) {
        if rites.is_empty() {
            return;
        }
        let said: Vec<String> = rites.iter().map(Rite::describe).collect();
        self.requests.push(Request::Cast(
            Casting {
                source: format!("; cast from the {by}\n; {}", said.join("\n; ")),
                universe: universe.to_string(),
                god: String::new(),
                by: by.into(),
                at: kaos_universe::stamp(),
                rites,
                steps: Vec::new(),
            },
            self.open.clone(),
        ));
    }

    /// Queue a single rite for the window to cast. The multiverse it belongs
    /// to travels with it, because the window applies it later.
    fn cast(&mut self, rite: Rite, universe: &str) {
        self.requests.push(Request::Cast(
            Casting {
                source: format!("; cast from the Cosmos\n; {}", rite.describe()),
                universe: universe.to_string(),
                god: String::new(),
                by: "cosmos".into(),
                at: kaos_universe::stamp(),
                rites: vec![rite],
                steps: Vec::new(),
            },
            self.open.clone(),
        ));
    }

    /// What the window reports after casting: an event on the canvas, and a
    /// line in the Abraxas conversation when the cast came from there.
    pub(crate) fn landed(&mut self, summary: String) {
        self.note(summary);
        self.stale();
        // What landed may have bent a clock or decreed a Fate: the Loom's
        // Atlas reads every section again on its next beat.
        self.loom.atlas_reader.force();
    }

    /// Write one line into this place's own activity.
    fn note(&mut self, text: impl Into<String>) {
        self.log.push_back((text.into(), kaos_universe::stamp()));
        while self.log.len() > 200 {
            self.log.pop_front();
        }
    }

    fn remember_line(&mut self, from_user: bool, text: String) {
        self.remember_saying(from_user, text, None);
    }

    /// Like `remember_line`, but for the assistant message that carried an
    /// accepted rite plan: the full Rebis source rides on the line, folded
    /// under it in the transcript and saved with it.
    fn remember_saying(&mut self, from_user: bool, text: String, rite: Option<String>) {
        self.remember_on(from_user, text, rite, false);
    }

    fn remember_event(&mut self, from_user: bool, text: String) {
        let acts = std::mem::take(&mut self.acts);
        let updates = std::mem::take(&mut self.oracle_updates);
        self.remember_on(from_user, text, None, true);
        self.acts = acts;
        self.oracle_updates = updates;
    }

    fn remember_on(
        &mut self,
        from_user: bool,
        text: String,
        rite: Option<String>,
        from_universe: bool,
    ) {
        // The work belongs to the answer it produced.
        let acts = if from_user {
            Vec::new()
        } else {
            std::mem::take(&mut self.acts)
        };
        let line = Line {
            from_universe,
            from_user,
            text,
            at: kaos_universe::stamp(),
            rite,
            acts,
            updates: if from_user {
                Vec::new()
            } else {
                std::mem::take(&mut self.oracle_updates)
            },
        };
        let _ = kaos_universe::append_line(
            &self.root().join("abraxas.jsonl"),
            &line.saved().to_string(),
        );
        self.retain_inbox_line(&line);
        self.conversation.push(line);
    }

    /// The universe a God belongs to, for walking the ladder to it.
    fn universe_of_god(&self, god: &str) -> String {
        self.world
            .gods
            .iter()
            .find(|found| found.id == god)
            .map(|found| found.universe.clone())
            .unwrap_or_else(|| self.active.clone())
    }

    /// Selecting on the canvas walks the ladder to the same thing, and the
    /// other way round, so the picture and the lists are never describing
    /// different places.
    fn walk_to(&mut self, key: &Key) {
        let here = self.open.id.clone();
        self.trail = match key {
            Key::Universe(universe) | Key::Law(universe, _) => Trail::to_universe(&here, universe),
            Key::God(god) => Trail::to_god(&here, &self.universe_of_god(god), god),
            Key::Being(god, agent) => {
                Trail::to_agent(&here, &self.universe_of_god(god), god, *agent)
            }
        };
        if let Some(universe) = self.trail.universe.clone() {
            if universe != self.focus {
                self.focus = universe;
                self.stale();
            }
        }
    }

    /// Put a question to the person, with its fields empty.
    fn ask(&mut self, ask: Ask) {
        self.name.clear();
        self.text.clear();
        self.ask = Some(ask);
    }

    /// The place, in the shape every Kaos workspace has: a header that says
    /// where you are, three faces, and the panels of the face you are on.
    /// Nothing is hidden behind a disclosure rule — Home is the way in, the
    /// Map is the picture, the Workspace is the instrument.
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        // The reader learns the window on the first frame it is drawn in, so
        // an answer that lands between beats is painted when it lands.
        if self.wake.is_none() {
            self.wake = Some(ui.ctx().clone());
        }
        self.home_viewport = ui.ctx().viewport_id();
        self.map_away = None;
        self.sync(false);
        self.collect_abraxas();
        self.collect_applied();
        // Nothing in this place is driven by the reader. The multiverse moves
        // under it — Gods run, agents answer, the chronicle grows — while it is
        // only being looked at, and an idle egui does not repaint. So the place
        // wakes itself: every picture it draws, the tree and the chain and the
        // inspector, is drawn from state no older than one resync, whether or
        // not a hand has touched the window.
        ui.ctx()
            .request_repaint_after(RESYNC.saturating_sub(self.synced.elapsed()).max(LIVE));
        if self.oracle.is_some() || self.applying.is_some() {
            ui.ctx().request_repaint_after(LIVE);
        }
        self.header(ui, ink);
        ui.separator();
        if self.interface == loom::Interface::Loom || self.loom_app {
            self.loom_ui(ui, ink);
        } else if self.tree.mode == tree::Mode::Map && self.tree.map.expanded {
            self.tree_section(ui, ink, ui.available_height());
        } else {
            match self.face {
                Face::Home => {
                    egui::ScrollArea::vertical()
                        .id_salt("multiverse-home")
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.home_ui(ui, ink));
                }
                Face::Workspace => self.workspace_face(ui, ink),
            }
        }
        // A Map in a window of its own has already drawn its inspector, and
        // the dialogs it opened, inside that window. Everything else — and a
        // Map that was docked again or closed this frame — is drawn here.
        if self.map_away.is_none() {
            self.map_inspector_ui(ui.ctx(), ink);
        }
        if self.ask.is_none() {
            self.dialog_viewport = None;
        }
        let dialog_drawn = self.map_away.is_some() && self.dialog_viewport == self.map_away;
        if !dialog_drawn {
            self.dialog_viewport = None;
            self.dialog(ui.ctx(), ink);
        }
        self.consent_popup(ui.ctx(), ink);
        self.save_view(ui);
    }

    /// Home: the front page. One plane, hairlines rather than boxes, an
    /// overline naming each group — the Kaos look — and one question at the
    /// top, because asking Abraxas is what this place is for.
    fn home_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        // The question and the lists keep a reading measure; the Pleroma
        // itself is given the room of the tab, because it is the picture of
        // everything and the place you navigate by.
        ui.add_space(crate::kit::space::XL);
        // A block of a given measure, centred in the tab and never wider than
        // it; left-aligned inside, as reading is.
        fn block(ui: &mut egui::Ui, measure: f32, add: impl FnOnce(&mut egui::Ui)) {
            let room = ui.available_width();
            let width = measure.min(room - 2.0 * crate::kit::space::XL).max(200.0);
            let side = ((room - width) * 0.5).max(0.0);
            ui.horizontal_top(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    add(ui);
                });
            });
        }
        block(ui, crate::kit::READABLE, |ui| self.home_ask(ui, ink));
        block(ui, 1280.0, |ui| self.home_tree(ui, ink));
        block(ui, crate::kit::READABLE, |ui| {
            self.home_waiting(ui, ink);
            self.home_parts(ui, ink);
            self.home_recent(ui, ink);
            ui.add_space(crate::kit::space::L);
        });
    }

    /// A hairline above a group, with its name in the rule. Used instead of a
    /// framed box, so nothing reads as a card drawn on a page.
    fn home_group(ui: &mut egui::Ui, ink: Ink, title: &str, note: &str) {
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.label(crate::theme::overline(title, ink));
            if !note.is_empty() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(note).size(11.0).color(ink.faint));
                });
            }
        });
        let y = ui.cursor().top() + 2.0;
        ui.painter()
            .hline(ui.max_rect().x_range(), y, egui::Stroke::new(1.0, ink.rule));
        ui.add_space(8.0);
    }

    /// Which multiverse is open, and the one box that starts everything.
    fn home_ask(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let open = self.open.clone();
        let state = self
            .multiverses
            .iter()
            .find(|(m, _)| m.id == open.id)
            .map(|(_, state)| state.clone())
            .unwrap_or(Value::Null);
        let thinking = self.abraxas_active() || self.applying.is_some();
        let unread = self.unread;
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::kit::title(&open.name, ink, 26.0));
            // Counts nobody has read yet are not zeroes, and saying zero is
            // saying something false about a store still being read.
            ui.label(
                egui::RichText::new(if unread {
                    "reading the store…".to_string()
                } else {
                    format!(
                        "{} Aeons · {} Archons · {} Fates · {} facts",
                        state["universes"], state["gods"], state["laws"], state["facts"]
                    )
                })
                .color(ink.faint),
            );
            if thinking || unread {
                crate::kit::spinner(ui);
            }
        });
        self.abraxas_top_controls(ui, ink);
        ui.label(
            egui::RichText::new(
                "Abraxas works across every Pleroma: ask it to investigate, create or solve. \
                 The rites it proposes wait here until you accept them.",
            )
            .color(ink.mid),
        );
        ui.add_space(crate::kit::space::M);
        self.btw_card(ui, ink);
        let edit = egui::Frame::none()
            .fill(ink.chrome)
            .stroke(egui::Stroke::new(1.0, ink.control()))
            .rounding(egui::Rounding::same(12.0))
            .inner_margin(egui::Margin::symmetric(14.0, 10.0))
            .show(ui, |ui| {
                crate::history::before(
                    ui,
                    crate::history::Chat::Abraxas,
                    "multiverse-home",
                    &mut self.draft,
                );
                let edit = ui.add(
                    egui::TextEdit::multiline(&mut self.draft)
                        .id_salt("multiverse-home-draft")
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .frame(false)
                        .hint_text(if thinking {
                            "Abraxas is working…"
                        } else {
                            "Ask Abraxas to open a tab, check runs, or change a setting…"
                        }),
                );
                crate::history::after(
                    ui,
                    crate::history::Chat::Abraxas,
                    "multiverse-home",
                    &edit,
                    &self.draft,
                );
                edit
            })
            .inner;
        let shortcut = edit.has_focus()
            && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter));
        let written = !self.draft.trim().is_empty();
        let ready = !thinking && written;
        let mut send = shortcut && ready;
        let mut queue = shortcut && thinking && written;
        ui.horizontal_wrapped(|ui| {
            if self.abraxas_active() {
                queue |= ui
                    .add_enabled(written, egui::Button::new("Queue"))
                    .on_hover_text("Ctrl+Enter · asked as its own turn once this one finishes")
                    .clicked();
                ui.label(
                    egui::RichText::new(&self.oracle_activity)
                        .size(11.0)
                        .color(ink.faint),
                );
            } else if self.applying.is_some() {
                queue |= ui
                    .add_enabled(written, egui::Button::new("Queue"))
                    .on_hover_text("Ctrl+Enter · asked once the accepted rites have landed")
                    .clicked();
                ui.label("Applying accepted rites…");
            } else {
                send |= ui
                    .add_enabled_ui(ready, |ui| crate::kit::primary(ui, ink, "Ask Abraxas"))
                    .inner
                    .on_hover_text("Ctrl+Enter")
                    .clicked()
                    && ready;
                let hint = self.model_hint();
                crate::completing_field(
                    ui,
                    "abraxas-home-model",
                    &mut self.model,
                    &kaos_agent::provider::model_choices(),
                    &hint,
                    ink.faint,
                );
                self.offline_warning(ui, ink);
                self.keep_working_toggle(ui);
                ui.label(
                    egui::RichText::new("Window actions run immediately. Review prompts appear here or in the active tab.")
                        .size(11.0)
                        .color(ink.faint),
                );
            }
        });
        self.queued_ui(ui, ink);
        self.schedules_ui(ui, ink);
        if self.conversation.is_empty() && self.draft.trim().is_empty() {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Try").size(11.0).color(ink.faint));
                for (label, prompt) in [
                    (
                        "check running work",
                        "Open Runs and summarize what is active or waiting for me.",
                    ),
                    (
                        "a sandbox with its own God",
                        "a sandbox multiverse for the billing rewrite, with a God that owns it",
                    ),
                    (
                        "a law everywhere",
                        "a law that nothing ships untested, everywhere in this multiverse",
                    ),
                    (
                        "a permanent watcher",
                        "a permanent watcher on the build, reporting only when it breaks",
                    ),
                ] {
                    if ui.link(egui::RichText::new(label).size(11.0)).clicked() {
                        self.draft = prompt.into();
                    }
                }
            });
        }
        if (queue || send) && self.try_btw() {
        } else if queue {
            let request = std::mem::take(&mut self.draft);
            crate::history::remember(crate::history::Chat::Abraxas, &request);
            if !self.submit_upward_reply(&request) {
                self.queue_message(request);
            }
        } else if send && self.abraxas_active() {
            self.steer_draft();
        } else if send {
            let request = std::mem::take(&mut self.draft);
            crate::history::remember(crate::history::Chat::Abraxas, &request);
            if !self.submit_upward_reply(&request) {
                self.summon(request);
            }
            self.show(Face::Workspace, None);
        }
    }

    /// A draft that starts with `/btw` is a side question: asked at once,
    /// beside any running turn, and kept out of the conversation. Returns
    /// whether the draft was one.
    fn try_btw(&mut self) -> bool {
        let Some(question) = self.draft.trim_start().strip_prefix("/btw") else {
            return false;
        };
        let question = question.trim().to_string();
        self.draft.clear();
        self.ask_btw(question);
        true
    }

    /// Open the btw side chat, ready to type into, without asking anything.
    pub(crate) fn open_btw(&mut self) {
        self.btw_open = true;
        self.btw_focus = true;
        self.view_dirty = true;
    }

    /// Ask in the btw side chat: at once, beside any running turn, reading
    /// the conversation, the live turn and this side chat so far. An empty
    /// question just opens it; a question while one is still being answered
    /// waits in the side chat's composer.
    fn ask_btw(&mut self, question: String) {
        self.btw_open = true;
        if question.trim().is_empty() {
            self.open_btw();
            return;
        }
        if self.btw.is_some() {
            self.btw_draft = question;
            self.btw_focus = true;
            return;
        }
        let live = if self.abraxas_active() {
            self.oracle_status.text().to_string()
        } else {
            String::new()
        };
        let registry = self
            .registry()
            .map(|r| r.root)
            .unwrap_or_else(|_| self.root());
        let thread = self
            .btw_thread
            .iter()
            .filter_map(|(asked, answered)| Some((asked.clone(), answered.clone().ok()?)))
            .collect();
        let answer = kaos_universe::abraxas::btw::spawn_in_thread(
            &self.oracle_session_dir,
            &registry,
            &live,
            &self.abraxas_model(),
            &question,
            thread,
        );
        self.btw = Some((question, answer));
        self.view_dirty = true;
    }

    fn collect_btw(&mut self) {
        let Some((_, answer)) = &self.btw else { return };
        let result = match answer.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the answer was lost".into()),
        };
        let (question, _) = self.btw.take().unwrap();
        self.btw_thread.push((question, result));
        self.view_dirty = true;
        if let Some(ctx) = &self.wake {
            ctx.request_repaint();
        }
    }

    /// The btw side chat above the composer: a parallel conversation with
    /// Abraxas — its questions and answers so far, the one being answered,
    /// and a composer of its own — while the main turn keeps going. Nothing
    /// here joins the conversation; Close forgets it.
    pub(crate) fn btw_card(&mut self, ui: &mut egui::Ui, k: Ink) {
        if !self.btw_open && self.btw.is_none() && self.btw_thread.is_empty() {
            return;
        }
        if self.btw.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }
        let mut close = false;
        let mut ask = None;
        egui::Frame::none()
            .fill(k.ground)
            .stroke(egui::Stroke::new(1.0, k.control()))
            .rounding(8.0)
            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("btw").strong().color(k.secondary));
                    ui.label(
                        egui::RichText::new("side chat — reads the conversation and the live turn; nothing here joins it")
                            .color(k.faint),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.btw.is_none() && ui.small_button("Close").clicked() {
                            close = true;
                        }
                    });
                });
                egui::ScrollArea::vertical()
                    .id_salt("btw-thread")
                    .max_height(280.0)
                    .stick_to_bottom(true)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (question, answer) in &self.btw_thread {
                            ui.label(egui::RichText::new(question).color(k.mid));
                            match answer {
                                Ok(text) => crate::prose::show(ui, k, text),
                                Err(error) => {
                                    ui.colored_label(k.danger, error);
                                }
                            }
                            ui.add_space(4.0);
                        }
                        if let Some((question, _)) = &self.btw {
                            ui.label(egui::RichText::new(question).color(k.mid));
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    egui::RichText::new("answering on the side — the turn keeps going").color(k.faint),
                                );
                            });
                        }
                    });
                ui.horizontal(|ui| {
                    let asked = crate::kit::quiet(ui, k, "Ask").clicked();
                    let input = ui.add(
                        egui::TextEdit::singleline(&mut self.btw_draft)
                            .id_salt("btw-draft")
                            .desired_width(ui.available_width())
                            .hint_text("Ask on the side — Abraxas keeps working"),
                    );
                    if std::mem::take(&mut self.btw_focus) {
                        input.request_focus();
                    }
                    let entered = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (asked || entered) && !self.btw_draft.trim().is_empty() && self.btw.is_none() {
                        ask = Some(std::mem::take(&mut self.btw_draft));
                        self.btw_focus = true;
                    }
                });
            });
        ui.add_space(6.0);
        if close {
            self.btw_open = false;
            self.btw_thread.clear();
            self.btw_draft.clear();
            self.view_dirty = true;
        }
        if let Some(question) = ask {
            self.ask_btw(question);
        }
    }

    /// Hold a message until Abraxas is free; [`Self::start_followup`] asks it
    /// as a turn of its own, in the order it was written.
    fn queue_message(&mut self, message: String) {
        self.queue_message_with_model(message, self.model.clone());
    }

    fn queue_message_with_model(&mut self, message: String, model: String) {
        if message.trim().is_empty() {
            return;
        }
        if !self.voice {
            self.requests.push(Request::Ask {
                said: message,
                model,
            });
            return;
        }
        self.queued.push_back(QueuedAsk::new(message, model));
        self.view_dirty = true;
    }

    /// The oldest queued message, when Abraxas is free to take it. A
    /// background Abraxas still counts as busy: a queued message waits for it
    /// rather than steering it through its inbox.
    fn take_queued(&mut self) -> Option<String> {
        if self.abraxas_active() {
            return None;
        }
        let queued = self.queued.pop_front()?;
        self.model = queued.model;
        self.view_dirty = true;
        Some(queued.message)
    }

    /// The queue, under the conversation: each message waiting its turn, with
    /// what holds it and a way to take it back.
    fn queued_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let queue = if self.voice {
            &self.queued
        } else {
            &self.mirrored_queue
        };
        if queue.is_empty() {
            return;
        }
        let why = if self.oracle_paused {
            "held: Abraxas was stopped"
        } else if self.abraxas_active() {
            "asked when this turn finishes"
        } else if self.applying.is_some() {
            "asked when the accepted rites land"
        } else if self.pending.is_some() {
            "asked once the proposed rites are applied or dismissed"
        } else {
            "asked next"
        };
        let mut edit = None;
        let mut action = None;
        let can_steer = if self.voice {
            self.steering_inbox().is_some()
        } else {
            self.mirrored_can_steer
        };
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!(
                    "Queued ({})",
                    if self.voice {
                        self.queued.len()
                    } else {
                        self.mirrored_queue.len()
                    }
                ));
                ui.colored_label(ink.faint, why);
                if self.voice
                    && self.oracle_paused
                    && !self.abraxas_active()
                    && ui.button("Resume").clicked()
                {
                    if let Some(next) = self.queued.pop_front() {
                        self.model = next.model;
                        self.view_dirty = true;
                        self.summon(next.message);
                    }
                }
            });
            let queue = if self.voice {
                &self.queued
            } else {
                &self.mirrored_queue
            };
            for (n, queued) in queue.iter().enumerate() {
                ui.push_id(("abraxas-queued", &queued.id), |ui| {
                    ui.small(crate::timestamp::millis(queued.at));
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(ink.faint, format!("{}.", n + 1));
                        let message = &queued.message;
                        let first = message.lines().next().unwrap_or_default();
                        let shown: String = first.chars().take(160).collect();
                        let more = shown.len() < message.len();
                        ui.label(if more { format!("{shown}…") } else { shown })
                            .on_hover_text(message.as_str());
                        if self.voice
                            && ui
                                .small_button("Edit")
                                .on_hover_text("Take it back into the message box")
                                .clicked()
                        {
                            edit = Some(n);
                        }
                        if ui
                            .small_button("Cancel")
                            .on_hover_text("Cancel this queued message")
                            .clicked()
                        {
                            action = Some(("cancel", queued.id.clone()));
                        }
                        if ui
                            .add_enabled(can_steer, egui::Button::new("Steer now").small())
                            .on_hover_text("Send this message to the running turn at its next step")
                            .clicked()
                        {
                            action = Some(("steer", queued.id.clone()));
                        }
                    });
                });
            }
        });
        if let Some(n) = edit {
            if let Some(queued) = self.queued.remove(n) {
                self.model = queued.model;
                if !self.draft.trim().is_empty() {
                    self.draft.push_str("\n\n");
                }
                self.draft.push_str(&queued.message);
                self.view_dirty = true;
            }
        } else if let Some((action, id)) = action {
            self.request_queue_control(action, id);
        }
    }

    /// The chain as one picture: the open multiverse as a trunk, its universes
    /// as boughs, their Gods as branches and every agent as a twig under the
    /// one it reports to — grown by the golden section, or seen end-on as a
    /// tunnel of rings falling away by the same proportion.
    fn home_tree(&mut self, ui: &mut egui::Ui, ink: Ink) {
        Self::home_group(
            ui,
            ink,
            "The Pleroma",
            "click a body for its card · double-click to fly in",
        );
        let height = (ui.available_height() - 24.0).clamp(420.0, 640.0);
        self.tree_section(ui, ink, height);
    }

    /// What is waiting for a person, in the order it blocks them. A line each,
    /// marked in the accent — no slab of colour.
    fn home_waiting(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let mut waiting: Vec<(String, String, Option<Key>)> = Vec::new();
        if let Some(casting) = &self.pending {
            waiting.push((
                format!("{} rite(s) waiting for your consent", casting.rites.len()),
                casting
                    .rites
                    .first()
                    .map(Rite::describe)
                    .unwrap_or_default(),
                None,
            ));
        }
        for (count, reason, first) in [
            (self.tally.failed, "failed", &self.tally.first_failed),
            (self.tally.held, "held or paused", &self.tally.first_held),
        ] {
            if let Some((key, name)) = first {
                let noun = if count == 1 { "agent" } else { "agents" };
                waiting.push((
                    format!("{count} {noun} {reason}"),
                    format!("Open output · {name}"),
                    Some(key.clone()),
                ));
            }
        }
        if self.tally.residents.is_empty() && self.grove_open == self.open.id {
            waiting.push((
                "No God lives in this multiverse".into(),
                "Nothing can act until one is founded".into(),
                None,
            ));
        }
        if waiting.is_empty() {
            return;
        }
        Self::home_group(ui, ink, "Waiting for you", "");
        for (headline, detail, target) in waiting {
            let response =
                ui.allocate_response(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
            let rect = response.rect;
            if response.hovered() {
                ui.painter()
                    .rect_filled(rect, 6.0, crate::role_wash(ink.secondary, 16));
            }
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    rect.min + egui::vec2(0.0, 6.0),
                    egui::vec2(2.0, rect.height() - 12.0),
                ),
                1.0,
                ink.accent,
            );
            ui.painter().text(
                egui::pos2(rect.left() + 12.0, rect.center().y - 7.0),
                egui::Align2::LEFT_CENTER,
                &headline,
                egui::FontId::proportional(13.0),
                ink.ink,
            );
            ui.painter().text(
                egui::pos2(rect.left() + 12.0, rect.center().y + 8.0),
                egui::Align2::LEFT_CENTER,
                &detail,
                egui::FontId::proportional(11.0),
                ink.faint,
            );
            if response.clicked() {
                if let Some(key) = target {
                    self.open_spot(tree::Spot::at(&self.open.id, key));
                } else {
                    self.show(Face::Workspace, None);
                }
            }
        }
    }

    /// The parts of the system, one quiet row each: what is in it, and the
    /// click that opens it. Rows, not cards, so nothing is ever cut off.
    fn home_parts(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let Tally {
            beings,
            working,
            permanent,
            ..
        } = self.tally;
        let sum = |key: &str| {
            self.universes
                .iter()
                .map(|(_, state)| state[key].as_u64().unwrap_or_default())
                .sum::<u64>()
        };
        type HomeRow = (
            crate::icons::Icon,
            &'static str,
            String,
            &'static str,
            Face,
            Option<Inspector>,
        );
        let rows: [HomeRow; 7] = [
            (
                crate::icons::Icon::Mandala,
                "Universes",
                format!("{} · {} active", self.universes.len(), self.active),
                "Sandboxes with their own laws, memory and Gods",
                Face::Workspace,
                Some(Inspector::Detail),
            ),
            (
                crate::icons::Icon::Sun,
                "Gods and agents",
                format!(
                    "{} Gods · {beings} agents · {working} working · {permanent} permanent{}",
                    self.tally.residents.len(),
                    spend_clause(self.tally.spend)
                ),
                "Found, summon, charge, pause, erase — every control is in Detail",
                Face::Workspace,
                Some(Inspector::Detail),
            ),
            (
                crate::icons::Icon::FileText,
                "Laws",
                format!("{} in force", sum("laws")),
                "Every being reads them at the start of every turn",
                Face::Workspace,
                Some(Inspector::Laws),
            ),
            (
                crate::icons::Icon::Activity,
                "Memory",
                format!(
                    "{} facts · {} entities · {} relations",
                    self.memory.facts,
                    self.memory.entities.len(),
                    self.memory.relations.len()
                ),
                "What this universe has learned, folded",
                Face::Workspace,
                Some(Inspector::Memory),
            ),
            (
                crate::icons::Icon::Sparkles,
                "Rituals",
                format!("{} written", sum("rituals")),
                "A ritual fires no model; planning shows every rite",
                Face::Workspace,
                Some(Inspector::Rituals),
            ),
            (
                crate::icons::Icon::Moon,
                "Imaginary",
                format!("{} imagined", sum("imagined")),
                "Notes and drafts held without casting; dry-run one before it costs anything",
                Face::Workspace,
                Some(Inspector::Imaginary),
            ),
            (
                crate::icons::Icon::Moon,
                "Planes",
                format!("{} open", self.planes_count()),
                "Forks of the Pleroma where everything runs and nothing is kept — Abraxas's sandbox",
                Face::Workspace,
                Some(Inspector::Planes),
            ),
        ];
        Self::home_group(ui, ink, "The system", "");
        let mut go = None;
        for (icon, title, headline, detail, face, inspector) in rows {
            let response =
                ui.allocate_response(egui::vec2(ui.available_width(), 46.0), egui::Sense::click());
            let rect = response.rect;
            if response.hovered() {
                ui.painter()
                    .rect_filled(rect, 6.0, crate::role_wash(ink.secondary, 18));
            }
            let tint = if response.hovered() {
                ink.accent
            } else {
                ink.mid
            };
            crate::icons::paint(
                ui,
                icon,
                egui::Rect::from_center_size(
                    egui::pos2(rect.left() + 18.0, rect.center().y),
                    egui::Vec2::splat(16.0),
                ),
                tint,
            );
            ui.painter().text(
                egui::pos2(rect.left() + 40.0, rect.center().y - 9.0),
                egui::Align2::LEFT_CENTER,
                title,
                egui::FontId::proportional(13.5),
                ink.ink,
            );
            ui.painter().text(
                egui::pos2(rect.left() + 40.0, rect.center().y + 9.0),
                egui::Align2::LEFT_CENTER,
                detail,
                egui::FontId::proportional(11.0),
                ink.faint,
            );
            ui.painter().text(
                egui::pos2(rect.right() - 10.0, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                &headline,
                egui::FontId::proportional(12.0),
                ink.mid,
            );
            ui.painter().hline(
                rect.left()..=rect.right(),
                rect.bottom(),
                egui::Stroke::new(1.0, crate::role_wash(ink.rule, 90)),
            );
            if response.clicked() {
                go = Some((face, inspector));
            }
        }
        if let Some((face, inspector)) = go {
            self.show(face, inspector);
        }
    }

    /// The last things that happened anywhere in the open multiverse.
    fn home_recent(&mut self, ui: &mut egui::Ui, ink: Ink) {
        Self::home_group(
            ui,
            ink,
            "Recently",
            if self.facts.is_empty() {
                ""
            } else {
                "newest first"
            },
        );
        if self.facts.is_empty() {
            ui.label(egui::RichText::new("Nothing has happened here yet.").color(ink.faint));
            return;
        }
        for fact in self.facts.iter().rev().take(8) {
            ui.horizontal_wrapped(|ui| {
                ui.add_sized(
                    [40.0, 16.0],
                    egui::Label::new(
                        egui::RichText::new(chronicle::ago(fact.at))
                            .size(11.0)
                            .color(ink.faint),
                    ),
                );
                ui.label(egui::RichText::new(&fact.subject).color(ink.ink));
                ui.label(egui::RichText::new(&fact.verb).color(ink.accent));
                ui.label(egui::RichText::new(&fact.object).color(ink.ink));
                if !fact.text.is_empty() {
                    ui.label(egui::RichText::new(&fact.text).size(11.0).color(ink.faint));
                }
            });
        }
    }

    /// The whole view, wherever it is drawn: the bar, the picture, and the
    /// cards that open off it.
    fn tree_section(&mut self, ui: &mut egui::Ui, ink: Ink, height: f32) {
        let asking = self.ask.is_some();
        if self.tree.mode == tree::Mode::Map
            && ui
                .button(if self.tree.map.expanded {
                    "Return to panels"
                } else {
                    "Expand Map"
                })
                .clicked()
        {
            self.tree.map.expanded = !self.tree.map.expanded;
            self.tree.map.dirty = true;
            self.tree.map.moved = true;
        }
        let mut actions = self.tree.toolbar(ui, ink, &self.grove);
        self.tree.heavens.editable = true;
        self.staged_ui(ui, ink);
        // Laws are leaves only when asked for, so turning them on regrows the
        // grove rather than waiting for the next resync. Regrown from what is
        // already held, not re-read: the tick changes what the picture draws,
        // not what is on disk, and a whole store read under a tickbox is a
        // frozen window for as long as the store is big.
        if self.grove_laws != self.tree.layers.laws {
            self.grove_laws = self.tree.layers.laws;
            self.grove_open = self.open.id.clone();
            self.grove = self.grow_grove();
            self.tally = Tally::of(&self.world, &self.grove, &self.grove_open);
        }
        let selected = self.spot();
        self.tree.map.set_inspector_open(self.map_inspector);
        let grove = std::mem::take(&mut self.grove);
        actions.extend(
            self.tree
                .ui(ui, ink, &grove, selected.as_ref(), height, self.unread),
        );
        self.grove = grove;
        self.apply_tree(actions);
        if self.tree.mode == tree::Mode::Map {
            self.rack_ui(ui.ctx(), ui.layer_id(), ink);
        }
        // The Map in a window of its own: the controls it opens belong to that
        // window. Drawn now, inside this window's pass — after it, the window
        // is gone for the frame and anything drawn would land in the one this
        // place lives in.
        let here = ui.ctx().viewport_id();
        if here != self.home_viewport {
            self.map_away = Some(here);
            self.map_inspector_ui(ui.ctx(), ink);
            if !asking && self.ask.is_some() {
                self.dialog_viewport = Some(here);
            }
            if self.ask.is_some() && self.dialog_viewport == Some(here) {
                self.dialog(ui.ctx(), ink);
            }
        }
    }

    /// The state of the open Pleroma in a few numbers, for Home to say in a
    /// sentence. It keeps its own reading of the store going in the
    /// background, as the Multiverse tab does, so asking every frame is cheap.
    pub(crate) fn glance(&mut self, ctx: &egui::Context) -> Glance {
        if self.wake.is_none() {
            self.wake = Some(ctx.clone());
        }
        self.sync(false);
        ctx.request_repaint_after(RESYNC.saturating_sub(self.synced.elapsed()).max(LIVE));
        Glance {
            name: self.open.name.clone(),
            aeons: self.universes.len(),
            archons: self.tally.residents.len(),
            angels: self.tally.beings,
            working: self.tally.working,
            failed: self.tally.failed,
            held: self.tally.held,
            awaiting: usize::from(self.pending.is_some()) + self.waiting.len() + self.staged.len(),
            spend: (!self.tally.spend.is_empty()).then(|| self.tally.spend.detailed_summary()),
        }
    }

    /// Take the person to a body: into its Pleroma if it is another, then
    /// walk the chain to it and inspect it.
    pub(crate) fn open_spot(&mut self, spot: tree::Spot) {
        if spot.key.is_none() {
            if let Some((multiverse, _)) = self
                .multiverses
                .iter()
                .find(|(m, _)| m.id == spot.multiverse)
                .cloned()
            {
                self.enter(&multiverse);
            }
            return;
        }
        self.reach(spot, Face::Workspace);
    }

    /// The Workspace face: the four panels this place is — Abraxas to ask,
    /// the chain to walk, the picture to see it whole, and one inspector whose
    /// tabs are the selected body and the instruments of its universe.
    fn workspace_face(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let panels = [
            crate::DockPanel::new(0, "Abraxas", [260.0, 200.0]),
            crate::DockPanel::new(1, "Chain", [220.0, 200.0]),
            crate::DockPanel::new(2, "Inspector", [260.0, 200.0]),
            crate::DockPanel::new(3, "Pleroma", [240.0, 200.0]),
        ];
        crate::DockLayout::stored(
            ui,
            "multiverse-workspace-2",
            || crate::DockLayout::columns(&[(0, 1.0), (1, 0.8), (3, 1.2), (2, 1.2)]),
            &panels,
            None,
            |ui, id| match id {
                0 => self.abraxas_panel(ui, ink),
                1 => {
                    egui::ScrollArea::vertical()
                        .id_salt("multiverse-chain")
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.chain_panel(ui, ink));
                }
                3 => {
                    let height = ui.available_height().max(180.0);
                    self.tree_section(ui, ink, height);
                }
                _ => self.inspector_ui(ui, ink),
            },
        );
    }

    /// The inspector: Detail first, then the universe's own instruments, as
    /// tabs of one panel.
    fn inspector_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let panels: Vec<crate::DockPanel> = Inspector::ALL
            .into_iter()
            .map(|tab| crate::DockPanel::new(tab.id(), tab.title(), [230.0, 160.0]))
            .collect();
        let focus = crate::DockLayout::stored(
            ui,
            "multiverse-inspector",
            crate::DockLayout::default,
            &panels,
            Some(self.inspector.id()),
            |ui, id| self.inspector_body(ui, ink, Inspector::of(id)),
        );
        if let Some(id) = focus {
            let chosen = Inspector::of(id);
            self.view_dirty |= chosen != self.inspector;
            self.inspector = chosen;
        }
    }

    fn inspector_body(&mut self, ui: &mut egui::Ui, ink: Ink, tab: Inspector) {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        if tab == Inspector::Matrix {
            let name = self.open.name.clone();
            self.logos.ui(ui, ink, &name);
        } else if tab == Inspector::Output {
            self.isolated_output_ui(ui, ink);
        } else {
            egui::ScrollArea::vertical()
                .id_salt(("multiverse-inspector-body", tab.id()))
                .auto_shrink([false, false])
                .show(ui, |ui| match tab {
                    Inspector::Detail => self.detail_panel(ui, ink),
                    Inspector::Activity => self.activity_tab(ui, ink),
                    Inspector::Laws => self.laws_tab(ui, ink),
                    Inspector::Memory => self.memory_tab(ui, ink),
                    Inspector::Rituals => self.rituals_tab(ui, ink),
                    Inspector::Genesis => self.genesis_tab(ui, ink),
                    Inspector::Imaginary => self.imaginary_tab(ui, ink),
                    Inspector::Planes => self.planes_tab(ui, ink),
                    Inspector::Matrix | Inspector::Output => {}
                });
        }
    }

    fn inspect_map_item(&mut self, spot: tree::Spot, tab: Inspector) {
        // Use the reader's hierarchy to select the item. Entering another
        // multiverse must not synchronously reread the store on a map click.
        let Some(trail) = self.trail_of(&spot) else {
            self.notice = Some("That map item is no longer here. Refreshing the map.".into());
            self.stale();
            return;
        };
        if spot.multiverse != self.open.id {
            let Some((multiverse, _)) = self
                .multiverses
                .iter()
                .find(|(m, _)| m.id == spot.multiverse)
                .cloned()
            else {
                return;
            };
            self.enter_for_proposal(&multiverse);
        }
        self.trail = trail;
        self.focus = self.trail.universe.clone().unwrap_or_default();
        self.selected = spot.key;
        self.inspector = tab;
        self.map_inspector = true;
        self.stale();
    }

    /// The chain down to a map item, from the grove this place holds.
    fn trail_of(&self, spot: &tree::Spot) -> Option<Trail> {
        let limb = self.grove.roots.iter().find_map(|root| root.find(spot))?;
        let universe = &limb.universe;
        Some(match &spot.key {
            None => Trail::to_multiverse(&spot.multiverse),
            Some(Key::Universe(id) | Key::Law(id, _)) => Trail::to_universe(&spot.multiverse, id),
            Some(Key::God(god)) => Trail::to_god(&spot.multiverse, universe, god),
            Some(Key::Being(god, agent)) => {
                Trail::to_agent(&spot.multiverse, universe, god, *agent)
            }
        })
    }

    /// Play the rack: every module the expanded Map laid out this frame gets
    /// the panel it stands for, drawn in a layer scaled with the canvas, so
    /// the whole place zooms and pans as one instrument.
    fn rack_ui(&mut self, ctx: &egui::Context, parent: egui::LayerId, ink: Ink) {
        let ids: Vec<u64> = self.tree.map.rack().iter().map(|m| m.id).collect();
        self.lenses.retain(|id, _| ids.contains(id));
        let frames = self.tree.map.frames().to_vec();
        for frame in frames {
            let id = egui::Id::new(("kaos-rack-module", frame.id));
            let layer = egui::LayerId::new(egui::Order::Middle, id);
            let transform = egui::emath::TSTransform::new(frame.body.min.to_vec2(), frame.zoom);
            ctx.set_transform_layer(layer, transform);
            ctx.set_sublayer(parent, layer);
            let size = frame.body.size() / frame.zoom;
            let clip = transform.inverse() * frame.clip;
            egui::Area::new(id)
                .order(egui::Order::Middle)
                .fixed_pos(egui::Pos2::ZERO)
                .constrain(false)
                .movable(false)
                .show(ctx, |ui| {
                    ui.set_clip_rect(clip);
                    let inner = egui::Rect::from_min_size(egui::Pos2::ZERO, size).shrink(8.0);
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(inner)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    child.set_clip_rect(clip.intersect(inner.expand(4.0)));
                    child.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    self.module_ui(&mut child, ink, &frame);
                });
        }
    }

    fn module_ui(&mut self, ui: &mut egui::Ui, ink: Ink, frame: &rack::Frame) {
        match frame.kind {
            rack::Kind::Abraxas => self.abraxas_panel(ui, ink),
            rack::Kind::Chain => {
                egui::ScrollArea::vertical()
                    .id_salt("rack-chain")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.chain_panel(ui, ink));
            }
            kind => {
                let Some(tab) = kind.inspector() else {
                    return;
                };
                match frame.source.clone() {
                    Some(source) => self.lens_ui(ui, ink, frame.id, tab, source),
                    None => self.inspector_body(ui, ink, tab),
                }
            }
        }
    }

    /// A patched module plays its panel as if its source were selected: the
    /// chain, the selection and the feed are its own for the length of the
    /// panel, and the place's are put back after. Choosing something inside
    /// it re-patches the module, not the place.
    fn lens_ui(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        id: u64,
        tab: Inspector,
        source: tree::Spot,
    ) {
        let trail = (source.multiverse == self.open.id)
            .then(|| self.trail_of(&source))
            .flatten();
        let Some(trail) = trail else {
            ui.label(if source.multiverse == self.open.id {
                "This module’s source is no longer here."
            } else {
                "This module is patched to an item in another multiverse."
            });
            if ui.button("Unpatch: follow the selection").clicked() {
                self.tree.map.retarget(id, None);
            }
            return;
        };
        let mut lens = self.lenses.remove(&id).unwrap_or_default();
        let focus = trail.universe.clone().unwrap_or_default();
        let place_trail = std::mem::replace(&mut self.trail, trail);
        let place_selected = std::mem::replace(&mut self.selected, source.key.clone());
        let place_focus = std::mem::replace(&mut self.focus, focus);
        std::mem::swap(&mut self.output, &mut lens.output);
        self.inspector_body(ui, ink, tab);
        std::mem::swap(&mut self.output, &mut lens.output);
        let chosen = std::mem::replace(&mut self.selected, place_selected);
        self.trail = place_trail;
        self.focus = place_focus;
        self.lenses.insert(id, lens);
        if chosen != source.key {
            if let Some(key) = chosen {
                self.tree
                    .map
                    .retarget(id, Some(tree::Spot::at(&self.open.id, key)));
            }
        }
    }

    fn map_inspector_ui(&mut self, ctx: &egui::Context, ink: Ink) {
        if !self.map_inspector {
            return;
        }
        let spot = self
            .spot()
            .unwrap_or_else(|| tree::Spot::multiverse(&self.open.id));
        let label = self
            .grove
            .roots
            .iter()
            .find_map(|root| root.find(&spot))
            .map(|limb| limb.label.clone())
            .unwrap_or_else(|| self.open.name.clone());
        if self.tree.mode == tree::Mode::Map {
            if let Some(bounds) = self.tree.map.inspector_bounds() {
                self.map_dock_ui(ctx, ink, bounds, &label);
                return;
            }
        }
        let bounds = if self.tree.mode == tree::Mode::Map {
            self.tree.map.bounds().unwrap_or_else(|| ctx.screen_rect())
        } else {
            ctx.screen_rect()
        }
        .intersect(ctx.screen_rect())
        .shrink(4.0);
        let size = (bounds.size() - egui::vec2(24.0, 56.0))
            .max(egui::vec2(1.0, 1.0))
            .min(egui::vec2(620.0, 620.0));
        let mut open = true;
        let mut workspace = false;
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.map_inspector = false;
            return;
        }
        egui::Window::new("Map inspector")
            .id(egui::Id::new("map-item-inspector"))
            .open(&mut open)
            .default_pos(bounds.left_top())
            .min_size(egui::Vec2::ZERO)
            .fixed_size(size)
            .vscroll(true)
            .hscroll(true)
            .collapsible(false)
            .constrain_to(bounds)
            .show(ctx, |ui| {
                ui.push_id("map-inspector-content", |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    ui.set_max_width(size.x);
                    ui.strong(label);
                    ui.horizontal_wrapped(|ui| {
                        for tab in Inspector::ALL {
                            let title = if tab == Inspector::Detail {
                                "Details & controls"
                            } else {
                                tab.title()
                            };
                            ui.selectable_value(&mut self.inspector, tab, title);
                        }
                        workspace = ui.small_button("Open workspace").clicked();
                    });
                    ui.separator();
                    if self.grove_open != self.open.id || self.unread {
                        crate::kit::spinner(ui);
                        ui.label("Loading this multiverse’s controls…");
                    } else {
                        self.inspector_body(ui, ink, self.inspector);
                    }
                });
            });
        self.map_inspector = open && !workspace;
        if workspace {
            // While the Map is up the workspace face is never drawn, so
            // showing it alone does nothing: open the selected God's
            // workspace tab instead, as the docked panel's button does. A
            // being stands in for the God that owns it; a multiverse or
            // universe has no workspace of its own and falls back to the face.
            match self.trail.god.clone().and_then(|god| {
                self.world
                    .gods
                    .iter()
                    .find(|candidate| candidate.id == god)
                    .map(|found| found.root.clone())
            }) {
                Some(root) => self.requests.push(Request::OpenGod(root)),
                None => self.show(Face::Workspace, Some(self.inspector)),
            }
        }
    }

    /// The patch canvas reserves this space, so its inspector neither covers
    /// modules nor escapes the pane. Narrow maps put the inspector below it.
    fn map_dock_ui(&mut self, ctx: &egui::Context, ink: Ink, bounds: egui::Rect, label: &str) {
        let bounds = bounds.intersect(ctx.screen_rect());
        if !bounds.is_positive() {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.map_inspector = false;
            return;
        }
        let mut close = false;
        egui::Area::new(egui::Id::new("map-patch-inspector"))
            .fixed_pos(bounds.min)
            .movable(false)
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                ui.set_min_size(bounds.size());
                ui.set_max_size(bounds.size());
                ui.set_clip_rect(bounds);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.painter().rect_filled(bounds, 0.0, ink.ground);
                ui.set_max_width((bounds.width() - 14.0).max(1.0));
                ui.horizontal(|ui| {
                    close = ui.small_button("Close").clicked();
                    ui.add(egui::Label::new(egui::RichText::new(label).strong()).truncate());
                });
                ui.horizontal_wrapped(|ui| {
                    for tab in Inspector::ALL {
                        ui.selectable_value(
                            &mut self.inspector,
                            tab,
                            if tab == Inspector::Detail {
                                "Controls"
                            } else {
                                tab.title()
                            },
                        );
                    }
                });
                ui.separator();
                let remaining = (bounds.bottom() - ui.cursor().top()).max(1.0);
                egui::ScrollArea::both()
                    .id_salt("patch-inspector-scroll")
                    .max_width(bounds.width())
                    .max_height(remaining)
                    .min_scrolled_height(0.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_max_width((bounds.width() - 14.0).max(1.0));
                        if self.grove_open != self.open.id || self.unread {
                            crate::kit::spinner(ui);
                            ui.label("Loading this multiverse’s controls…");
                        } else {
                            self.inspector_body(ui, ink, self.inspector);
                        }
                    });
            });
        if close {
            self.map_inspector = false;
        }
    }

    /// Go to a face, and to a tab of its inspector.
    /// Open on the Matrix tab, for the window shots.
    #[cfg(test)]
    pub(crate) fn show_matrix(&mut self) {
        self.show(Face::Workspace, Some(Inspector::Matrix));
    }

    fn show(&mut self, face: Face, inspector: Option<Inspector>) {
        self.face = face;
        if let Some(inspector) = inspector {
            self.inspector = inspector;
        }
        self.view_dirty = true;
    }

    /// The header: where you are as a path you can click back along, the three
    /// faces, and whatever went wrong.
    fn header(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let level = self.trail.level();
        ui.horizontal_wrapped(|ui| {
            ui.label(
                crate::theme::title(if self.loom_app { "Loom" } else { "Multiverse" }, ink)
                    .size(18.0),
            );
            ui.add_space(6.0);
            let mut go = None;
            for step in Level::ALL {
                if !self.reachable(step) {
                    continue;
                }
                if step != Level::Multiverses {
                    ui.colored_label(ink.faint, "›");
                }
                let name = self.name_at(step);
                let label = if step == Level::Multiverses {
                    "All".to_string()
                } else if name.is_empty() {
                    step.title().to_string()
                } else {
                    name
                };
                let here = step == level;
                let image = crate::icons::image(
                    ui.ctx(),
                    step.icon(),
                    13.0,
                    if here { ink.accent } else { ink.faint },
                );
                if ui
                    .add(
                        egui::Button::image_and_text(
                            image,
                            egui::RichText::new(label).color(if here {
                                ink.ink
                            } else {
                                ink.faint
                            }),
                        )
                        .frame(here),
                    )
                    .on_hover_text(format!("{} — {}", step.title(), step.about()))
                    .clicked()
                {
                    go = Some(step);
                }
            }
            if let Some(step) = go {
                self.walk_up(step);
                self.face = Face::Workspace;
                self.view_dirty = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Loom's own tab cannot become Classic: the Classic
                // Multiverse is a tab of its own, one click away.
                if self.loom_app {
                    if ui
                        .button(egui::RichText::new("Classic Multiverse").color(ink.ink))
                        .on_hover_text("Open the Multiverse tab in its Classic interface")
                        .clicked()
                    {
                        self.requests.push(Request::App(App::Classic));
                    }
                } else {
                    self.interface_selector(ui, ink);
                }
                ui.add_space(8.0);
                // Loom is one place; Home and Workspace are Classic's faces.
                if self.interface == loom::Interface::Classic {
                    for face in Face::ALL.into_iter().rev() {
                        if crate::icons::toggle(ui, face.icon(), self.face == face, face.hint())
                            .clicked()
                        {
                            self.show(face, None);
                        }
                    }
                }
                ui.add_space(8.0);
                // Loom's transport carries the sequencer as SEQ.
                if self.interface == loom::Interface::Classic {
                    self.sequential_toggle(ui, ink);
                }
            });
        });
        if let Some(notice) = self.notice.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ink.danger, notice);
                if ui.small_button("Dismiss").clicked() {
                    self.notice = None;
                }
            });
        }
    }

    /// Which interface draws this tab: the new Loom console or Classic. One
    /// choice per window, saved with the view.
    fn interface_selector(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let mut chosen = self.interface;
        egui::ComboBox::from_id_salt("multiverse-interface")
            .selected_text(
                egui::RichText::new(format!("Interface · {}", chosen.label())).color(ink.ink),
            )
            .width(150.0)
            .show_ui(ui, |ui| {
                for interface in loom::Interface::ALL {
                    ui.selectable_value(&mut chosen, interface, interface.label())
                        .on_hover_text(interface.about());
                }
            })
            .response
            .on_hover_text("Switch between the Loom console and the Classic Multiverse");
        if chosen != self.interface {
            self.interface = chosen;
            self.view_dirty = true;
        }
    }

    /// The global sequencer. Per-multiverse checks live on their rows; this
    /// switch is the overriding truth, so global-on/local-off still runs that
    /// multiverse and still serializes its local Ollama calls.
    fn sequential_toggle(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let was = self.sequential;
        ui.checkbox(
            &mut self.sequential,
            egui::RichText::new("Run every multiverse in sequence").color(ink.mid),
        )
        .on_hover_text(
            "Choose sequential scheduling for every multiverse now, so local \
             Ollama calls run one at a time. Unticking changes a multiverse \
             with Run in background enabled to parallel execution; without \
             background mode or its own sequence check, its pending work \
             waits intact. Stop multiverse clears that work instead. \
             The global check overrides every local off and is saved as \
             KAOS_SEQUENTIAL.",
        );
        if self.sequential != was {
            // The live switch: every call on the machine, in every Kaos
            // process, runs in the new mode from this instant, and calls
            // already waiting in line leave it if the mode went off.
            match kaos_agent::inference::set_sequential(self.sequential) {
                Ok(()) => {
                    self.sequential_read = Instant::now();
                    self.requests.push(Request::ReconcileSequencer {
                        root: kaos_universe::root::Root::active(),
                    });
                }
                Err(error) => {
                    self.sequential = was;
                    self.notice = Some(error);
                }
            }
        } else if self.sequential_read.elapsed() >= std::time::Duration::from_secs(1) {
            // Another window, or Settings, may have flipped it.
            let current = kaos_agent::inference::sequential();
            if current != self.sequential {
                self.sequential = current;
                self.requests.push(Request::ReconcileSequencer {
                    root: kaos_universe::root::Root::active(),
                });
            }
            self.sequential_read = Instant::now();
        }
    }

    /// Destructive stop and elevation live above the conversation/composer.
    /// They affect the whole currently open multiverse, not the message being
    /// typed, so placing them beside Send made both scopes misleading.
    fn abraxas_top_controls(&mut self, ui: &mut egui::Ui, ink: Ink) {
        ui.horizontal_wrapped(|ui| {
            let was_full = self.full_machine_access;
            let full_label =
                egui::RichText::new("Full machine access").color(if self.full_machine_access {
                    ink.danger
                } else {
                    ink.mid
                });
            if ui
                .checkbox(&mut self.full_machine_access, full_label)
                .on_hover_text(
                    "Global live authority for every provider: Abraxas, every God and worker, \
                     and ordinary Kaos agents may read and edit absolute paths anywhere the \
                     host user can access and run without provider sandboxes. Also permits \
                     passwordless elevation. Applies immediately to existing background hosts.",
                )
                .changed()
            {
                match kaos_agent::inference::set_full_machine_access(self.full_machine_access) {
                    Ok(()) => self.full_machine_access_read = Instant::now(),
                    Err(error) => {
                        self.full_machine_access = was_full;
                        self.notice = Some(error);
                    }
                }
            } else if self.full_machine_access_read.elapsed() >= Duration::from_secs(1) {
                self.full_machine_access = kaos_agent::inference::full_machine_access();
                self.full_machine_access_read = Instant::now();
            }

            let was = self.allow_sudo;
            let sudo_label = egui::RichText::new("Allow sudo").color(if self.allow_sudo {
                ink.danger
            } else {
                ink.mid
            });
            if ui
                .checkbox(&mut self.allow_sudo, sudo_label)
                .on_hover_text(
                    "Give Abraxas and every multiverse agent full command authority, including \
                     sudo, immediately. This is an accident guard, not a sandbox; shell stdin \
                     is closed, so only passwordless sudo can succeed.",
                )
                .changed()
            {
                match kaos_agent::inference::set_multiverse_sudo_allowed(self.allow_sudo) {
                    Ok(()) => self.allow_sudo_read = Instant::now(),
                    Err(error) => {
                        self.allow_sudo = was;
                        self.notice = Some(error);
                    }
                }
            } else if self.allow_sudo_read.elapsed() >= Duration::from_secs(1) {
                self.allow_sudo = kaos_agent::inference::multiverse_sudo_allowed();
                self.allow_sudo_read = Instant::now();
            }

            let danger = |text: &str| {
                egui::Button::new(egui::RichText::new(text).strong().color(ink.ground))
                    .fill(ink.danger)
                    .stroke(egui::Stroke::new(1.0, ink.danger))
            };
            if ui
                .add_enabled(!self.abraxas_stopping(), danger("Stop Abraxas"))
                .on_hover_text(
                    "Stop Abraxas's turn, clear its queued asks and pause its follow-ups; \
                     the multiverse and its agents keep working",
                )
                .clicked()
            {
                self.stop_abraxas_now();
            }
            if ui
                .add(danger("Stop multiverse…"))
                .on_hover_text(format!(
                    "Pause {}, stop its background hosts and stop every agent, including queued work; Abraxas keeps its turn",
                    self.open.name
                ))
                .clicked()
            {
                self.ask = Some(Ask::StopMultiverse {
                    multiverse: self.open.id.clone(),
                    label: self.open.name.clone(),
                });
            }
        });
    }

    /// Whether a rung can be reached from where the trail is now.
    fn reachable(&self, level: Level) -> bool {
        match level {
            Level::Multiverses | Level::Multiverse => true,
            Level::Universe => self.trail.universe.is_some(),
            Level::God => self.trail.god.is_some(),
            Level::Agent => self.trail.agent.is_some(),
        }
    }

    /// What a rung currently points at, for the header's chain.
    fn name_at(&self, level: Level) -> String {
        match level {
            Level::Multiverses => String::new(),
            Level::Multiverse => self.open.name.clone(),
            Level::Universe => self
                .trail
                .universe
                .as_ref()
                .map(|id| {
                    self.universes
                        .iter()
                        .find(|(u, _)| u.id == *id)
                        .map(|(u, _)| u.name.clone())
                        .unwrap_or_else(|| id.clone())
                })
                .unwrap_or_default(),
            Level::God => self
                .trail
                .god
                .as_ref()
                .map(|id| {
                    self.world
                        .gods
                        .iter()
                        .find(|g| g.id == *id)
                        .map(|g| g.name.clone())
                        .unwrap_or_else(|| id.clone())
                })
                .unwrap_or_default(),
            Level::Agent => self
                .trail
                .god
                .as_ref()
                .zip(self.trail.agent)
                .and_then(|(god, agent)| {
                    self.world
                        .gods
                        .iter()
                        .find(|g| g.id == *god)
                        .and_then(|g| g.being(&agent.to_string()).map(|b| b.name.clone()))
                })
                .unwrap_or_default(),
        }
    }

    /// The body on the canvas a rung points at.
    fn key_at(&self, level: Level) -> Option<Key> {
        match level {
            Level::Multiverses | Level::Multiverse => None,
            Level::Universe => self.trail.universe.clone().map(Key::Universe),
            Level::God => self.trail.god.clone().map(Key::God),
            Level::Agent => self
                .trail
                .god
                .clone()
                .zip(self.trail.agent)
                .map(|(god, agent)| Key::Being(god, agent)),
        }
    }

    /// Go back up to a rung, taking the canvas with you.
    fn walk_up(&mut self, level: Level) {
        self.trail = self.trail.up_to(level);
        match self.key_at(level) {
            Some(key) => {
                self.selected = Some(key.clone());
            }
            None => self.selected = None,
        }
    }

    /// The Chain panel: what is under the rung you are on, and the way down.
    /// One list, one row shape, the row itself the way in. Right-click a row
    /// for shortcuts; everything a thing can do is in Detail.
    fn refresh_chain_scope(&mut self) {
        // God and agent selections share one list. Moving to a different
        // list must not reuse a search for the name of the previous parent.
        let mut scope = self.trail.clone();
        scope.agent = None;
        if self
            .chain_scope
            .as_ref()
            .is_some_and(|previous| previous != &scope)
        {
            self.chain_query.clear();
        }
        self.chain_scope = Some(scope);
    }

    fn chain_panel(&mut self, ui: &mut egui::Ui, ink: Ink) {
        self.refresh_chain_scope();
        let level = self.trail.level();
        ui.horizontal(|ui| {
            if level != Level::Multiverses
                && crate::icons::button(ui, crate::icons::Icon::ChevronLeft, "Back up one rung")
                    .clicked()
            {
                self.walk_up(level.up());
            }
            ui.strong(match level {
                Level::Multiverses => "Multiverses",
                Level::Multiverse => "Universes",
                Level::Universe => "Gods",
                Level::God | Level::Agent => "Agents",
            });
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
            crate::icons::paint(ui, crate::icons::Icon::Search, rect, ink.faint);
            let noun = match level {
                Level::Multiverses => "multiverses",
                Level::Multiverse => "universes",
                Level::Universe => "Gods",
                Level::God | Level::Agent => "agents",
            };
            ui.add(
                egui::TextEdit::singleline(&mut self.chain_query)
                    .id_salt("multiverse-chain-search")
                    .hint_text(format!("Search {noun}…"))
                    .desired_width(f32::INFINITY),
            )
            .on_hover_text("Filter this rung by name, id, state, task, role, or model");
            if !self.chain_query.is_empty()
                && crate::icons::button(ui, crate::icons::Icon::Close, "Clear search").clicked()
            {
                self.chain_query.clear();
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Status");
            egui::ComboBox::from_id_salt("multiverse-chain-status")
                .selected_text(self.chain_status.label())
                .show_ui(ui, |ui| {
                    for status in chain::Status::ALL {
                        ui.selectable_value(&mut self.chain_status, status, status.label());
                    }
                })
                .response.on_hover_text("Working means running now. Stalled includes failed, interrupted and blocked agents. Parent rows stay visible when a descendant matches.");
            if (!self.chain_query.is_empty() || self.chain_status != chain::Status::All)
                && ui.small_button("Clear filters").clicked() {
                self.chain_query.clear();
                self.chain_status = chain::Status::All;
            }
        });
        ui.separator();
        let (universe, god) = (
            self.trail.universe.clone().unwrap_or_default(),
            self.trail.god.clone().unwrap_or_default(),
        );
        match level {
            Level::Multiverses => self.multiverses_rung(ui, ink),
            Level::Multiverse => self.multiverse_rung(ui, ink),
            Level::Universe => self.universe_rung(ui, ink, &universe),
            Level::God | Level::Agent => self.god_rung(ui, ink, &universe, &god, self.trail.agent),
        }
    }

    /// The Detail panel: whatever the chain is on, and every control it has.
    fn detail_panel(&mut self, ui: &mut egui::Ui, ink: Ink) {
        if let Some(Key::Law(universe, name)) = self.selected.clone() {
            self.law_detail(ui, ink, &universe, &name);
            return;
        }
        match (
            self.trail.universe.clone(),
            self.trail.god.clone(),
            self.trail.agent,
        ) {
            (Some(universe), Some(god), Some(agent)) => {
                self.agent_detail(ui, ink, &universe, &god, agent)
            }
            (Some(universe), Some(god), None) => self.god_detail(ui, ink, &universe, &god),
            (Some(universe), None, _) => self.universe_detail(ui, ink, &universe),
            _ => self.multiverse_detail(ui, ink),
        }
    }

    fn law_detail(&mut self, ui: &mut egui::Ui, ink: Ink, universe: &str, name: &str) {
        let spot = tree::Spot::at(&self.open.id, Key::Law(universe.into(), name.into()));
        let Some(law) = self.grove.roots.iter().find_map(|root| root.find(&spot)) else {
            ui.label("This law is no longer in the map. Open Laws to see what is in force.");
            return;
        };
        ui.heading(name);
        ui.small(format!("Law · {}/{}", self.open.id, universe));
        ui.label(&law.note);
        let text = law.note.clone();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Edit law").clicked() {
                self.decree_name = name.to_string();
                self.decree_text = text.clone();
                self.inspector = Inspector::Laws;
            }
            if ui.button("All laws in this universe").clicked() {
                self.inspector = Inspector::Laws;
            }
            if ui
                .button(egui::RichText::new("Repeal…").color(ink.danger))
                .clicked()
            {
                self.ask = Some(Ask::Repeal {
                    universe: universe.into(),
                    name: name.into(),
                });
            }
            if ui.button("Copy law").clicked() {
                ui.output_mut(|o| o.copied_text = text.clone());
            }
        });
    }

    /// Write the view now, whatever the pointer is doing.
    fn save_now(&mut self) {
        // The marker is what the scheduler and every other window obey. A
        // mirror tab can hold an older cached bool, and saving that cache used
        // to resurrect "paused" after the speaking Abraxas had already
        // resumed. Persist the live authority, never the mirror's snapshot.
        self.oracle_paused = abraxas::followups_paused(&self.oracle_session_dir);
        let mut view = json!({});
        view["face"] = json!(self.face.label());
        // Loom's own tab is always Loom; the interface saved is the
        // Multiverse tab's choice, which it leaves as it found it.
        view["interface"] = if self.loom_app {
            kaos_core::write_behind::read(&self.root().join("cosmos.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .map_or(Value::Null, |saved| saved["interface"].clone())
        } else {
            json!(self.interface.saved())
        };
        view["loom"] = self.loom.saved();
        view["inspector"] = json!(self.inspector.title());
        view["tree"] = json!(self.tree.mode.saved());
        view["layers"] = self.tree.layers.saved();
        // A background/mirror Abraxas can save its queue after another pane
        // moved the rack. Only a pane that edited the map may replace it.
        view["map"] = if self.tree.map.dirty {
            self.tree.map.saved()
        } else {
            kaos_core::write_behind::read(&self.root().join("cosmos.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .and_then(|saved| saved.get("map").cloned())
                .unwrap_or_else(|| self.tree.map.saved())
        };
        view["autoAccept"] = json!(self.auto_accept);
        view["abraxasPaused"] = json!(self.oracle_paused);
        view["backgroundCast"] = json!(self.background_cast);
        view["abraxasQueued"] = if self.voice {
            Value::Array(self.queued.iter().map(QueuedAsk::saved).collect())
        } else {
            // A mirror may save its layout after the voice has changed the
            // queue. It must never restore that older queue snapshot.
            kaos_core::write_behind::read(&self.root().join("cosmos.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .map_or_else(|| json!([]), |saved| saved["abraxasQueued"].clone())
        };
        // Off the window's thread: saved on every send while a busy disk can
        // hold a file creation for seconds. Reads in this process go through
        // `write_behind::read`, so none sees an older view.
        kaos_core::write_behind::write(self.root().join("cosmos.json"), view.to_string());
        if let Some(error) = kaos_core::write_behind::take_error() {
            self.notice = Some(error);
        }
        // Tests read the file straight after saving.
        #[cfg(test)]
        kaos_core::write_behind::flush();
        self.tree.map.dirty = false;
        self.view_dirty = false;
        self.view_saved = Instant::now();
    }

    fn save_view(&mut self, ui: &egui::Ui) {
        self.view_dirty |= std::mem::take(&mut self.tree.moved);
        self.view_dirty |= std::mem::take(&mut self.tree.map.moved);
        if self.view_dirty
            && !ui.input(|i| i.pointer.any_down())
            && self.view_saved.elapsed() >= Duration::from_millis(250)
        {
            self.save_now();
        }
    }

    /// Save state changed by the global Abraxas while no Multiverse pane owns
    /// its UI. Normal pane saves wait for pointer-up; this instance has no
    /// pointer interaction, so a short debounce is the only condition needed.
    fn save_background_view(&mut self) {
        if self.view_dirty && self.view_saved.elapsed() >= Duration::from_millis(250) {
            self.save_now();
        }
    }

    /// Every list in this place is the same row: an icon that says what kind
    /// of thing it is, its name, what it holds, and a chip when it is special.
    /// The row itself is the click — going in is never a button. Hierarchy is
    /// indentation, not a sentence, so a team reads at a glance.
    #[allow(clippy::too_many_arguments)]
    fn row(
        ui: &mut egui::Ui,
        ink: Ink,
        indent: usize,
        icon: crate::icons::Icon,
        title: &str,
        detail: &str,
        chips: &[(&str, egui::Color32)],
        tint: egui::Color32,
        selected: bool,
    ) -> egui::Response {
        let width = ui.available_width().max(1.0);
        let indent = (14.0 * indent.min(6) as f32).min((width - 110.0).max(0.0));
        let text_left = indent + 36.0;
        let text_width = (width - text_left - 10.0).max(1.0);
        let title = ui.painter().layout(
            title.to_string(),
            egui::FontId::proportional(13.5),
            ink.ink,
            text_width,
        );
        let detail = (!detail.is_empty()).then(|| {
            ui.painter().layout(
                detail.to_string(),
                egui::FontId::proportional(11.0),
                ink.faint,
                text_width,
            )
        });
        let mut y = 6.0 + title.size().y;
        if let Some(detail) = &detail {
            y += 3.0 + detail.size().y;
        }
        // Chips occupy their own wrapped rows. Their measured bounds decide
        // the row height, so no badge can paint over the name or spending.
        let mut badges = Vec::new();
        let mut x = 0.0;
        let mut line_height: f32 = 0.0;
        if !chips.is_empty() {
            y += 5.0;
        }
        for (label, colour) in chips {
            let galley = ui.painter().layout(
                (*label).to_string(),
                egui::FontId::proportional(10.5),
                *colour,
                (text_width - 12.0).max(1.0),
            );
            let size = galley.size() + egui::vec2(12.0, 6.0);
            if x > 0.0 && x + size.x > text_width {
                y += line_height + 4.0;
                x = 0.0;
                line_height = 0.0;
            }
            badges.push((egui::vec2(text_left + x, y), size, galley, *colour));
            x += size.x + 6.0;
            line_height = line_height.max(size.y);
        }
        let height = (y + line_height + 6.0).max(30.0);
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
        if selected {
            ui.painter()
                .rect_filled(rect, 6.0, crate::role_wash(ink.accent, 26));
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    rect.min + egui::vec2(0.0, 6.0),
                    egui::vec2(3.0, height - 12.0),
                ),
                2.0,
                ink.accent,
            );
        } else if response.hovered() {
            ui.painter()
                .rect_filled(rect, 6.0, crate::role_wash(ink.secondary, 20));
        }
        let left = rect.left() + indent;
        if indent > 0.0 {
            ui.painter().line_segment(
                [
                    egui::pos2(left - 6.0, rect.top() + 4.0),
                    egui::pos2(left - 6.0, rect.bottom() - 4.0),
                ],
                egui::Stroke::new(1.0, crate::role_wash(ink.rule, 120)),
            );
        }
        crate::icons::paint(
            ui,
            icon,
            egui::Rect::from_center_size(
                egui::pos2(left + 18.0, rect.top() + 15.0),
                egui::Vec2::splat(15.0),
            ),
            tint,
        );
        let title_at = rect.min + egui::vec2(text_left, 6.0);
        let detail_y = title_at.y + title.size().y + 3.0;
        ui.painter().galley(title_at, title, ink.ink);
        if let Some(detail) = detail {
            ui.painter()
                .galley(egui::pos2(title_at.x, detail_y), detail, ink.faint);
        }
        for (offset, size, galley, colour) in badges {
            let plate = egui::Rect::from_min_size(rect.min + offset, size);
            ui.painter()
                .rect_filled(plate, 9.0, crate::role_wash(colour, 30));
            ui.painter()
                .galley(plate.min + egui::vec2(6.0, 3.0), galley, colour);
        }
        response
    }

    /// The actions a rung offers, as icons with names — one row, at the top,
    /// never scattered through the content.
    fn actions(ui: &mut egui::Ui, actions: &[(crate::icons::Icon, &str, &str)]) -> Option<usize> {
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            for (index, (icon, label, hint)) in actions.iter().enumerate() {
                if crate::icons::labeled(ui, *icon, *label)
                    .on_hover_text(*hint)
                    .clicked()
                {
                    chosen = Some(index);
                }
            }
        });
        ui.add_space(2.0);
        chosen
    }

    /// What a Detail is about: its icon, its name, what kind of thing it is,
    /// and its state as chips.
    fn heading(
        ui: &mut egui::Ui,
        ink: Ink,
        icon: crate::icons::Icon,
        tint: egui::Color32,
        title: &str,
        kind: &str,
        chips: &[(&str, egui::Color32)],
    ) {
        ui.horizontal_wrapped(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(20.0), egui::Sense::hover());
            crate::icons::paint(ui, icon, rect, tint);
            ui.label(
                egui::RichText::new(title)
                    .size(16.0)
                    .strong()
                    .color(ink.ink),
            );
            ui.colored_label(ink.faint, kind);
            for (label, colour) in chips {
                ui.label(
                    egui::RichText::new(format!(" {label} "))
                        .size(10.5)
                        .color(*colour)
                        .background_color(crate::role_wash(*colour, 30)),
                );
            }
        });
    }

    /// A quiet section title, so Detail reads as a few labelled groups.
    fn section(ui: &mut egui::Ui, ink: Ink, title: &str) {
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(title.to_uppercase())
                .size(10.5)
                .strong()
                .color(ink.faint),
        );
        ui.add_space(2.0);
    }

    /// The Gods a dissolve would take or leave, as `id · name` for the dialog.
    /// Read from the live world rather than from a count, because the person
    /// consenting should see *which* workspaces the tickbox destroys.
    fn gods_of_universe(&self, universe: &str) -> Vec<(String, String)> {
        self.world
            .gods
            .iter()
            .filter(|god| god.universe == universe)
            .map(|god| (god.id.clone(), god.name.clone()))
            .collect()
    }

    /// The same, for a whole multiverse: every God placed anywhere in it.
    fn gods_of_multiverse(&self, multiverse: &str) -> Vec<(String, String)> {
        let Ok(registry) = self
            .catalog()
            .and_then(|catalog| catalog.resolve(multiverse))
            .and_then(|world| world.registry())
        else {
            return Vec::new();
        };
        registry
            .placements()
            .into_keys()
            .map(|id| {
                let name = self
                    .world
                    .gods
                    .iter()
                    .find(|god| god.id == id)
                    .map_or_else(|| id.clone(), |god| god.name.clone());
                (id, name)
            })
            .collect()
    }

    /// One line about the Gods a dissolve reaches: who they are, and what
    /// happens to them under the tickbox as it now stands. `staying` and
    /// `going` are the two fates, worded for the rung asking — a universe
    /// returns its Gods to `origin`, a multiverse leaves them belonging to
    /// nothing, and those are different sentences about the same files.
    fn gods_fate(gods: &[(String, String)], unmake: bool, staying: &str, going: &str) -> String {
        if gods.is_empty() {
            return "It has no Gods.".to_string();
        }
        let named: Vec<String> = gods
            .iter()
            .take(4)
            .map(|(id, name)| {
                if name == id {
                    name.clone()
                } else {
                    format!("{name} ({id})")
                }
            })
            .collect();
        let more = gods.len() - named.len();
        let who = if more == 0 {
            named.join(", ")
        } else {
            format!("{} +{more} more", named.join(", "))
        };
        format!(
            "{} God(s) — {who} — {}.",
            gods.len(),
            if unmake { going } else { staying }
        )
    }

    /// The tickbox that turns a dissolve into an annihilation, shown only when
    /// there is something for it to destroy.
    fn gods_toggle(ui: &mut egui::Ui, ink: Ink, on: &mut bool, gods: &[(String, String)]) {
        if gods.is_empty() {
            // Nothing to destroy: the tickbox would only offer to do something
            // to nobody, and a danger control that changes nothing is noise.
            return;
        }
        ui.add_space(4.0);
        let names: Vec<String> = gods.iter().take(6).map(|(_, name)| name.clone()).collect();
        let label = egui::RichText::new(format!(
            "…and unmake its {} God(s) with their workspaces",
            gods.len()
        ))
        .color(ink.danger);
        ui.checkbox(on, label)
            .on_hover_text(format!(
                "Delete the workspace of every God in it — agents, programs, conversation, history. {}.\n\nLeft alone, they keep their work and simply belong to nothing (origin). A God open in a window is refused either way.",
                names.join(", ")
            ));
    }

    /// The host tending one universe of the open multiverse, and whether the
    /// row showing it is the one that may switch it off.
    ///
    /// "May" is the whole subtlety: a host started for every universe of this
    /// multiverse is keeping this one running too, and a tickbox that offered
    /// to end it from here would switch off four other universes without
    /// saying so. A row owns the switch only when the host is as narrow as the
    /// row is.
    fn host_of_universe(
        &self,
        universe: &Universe,
    ) -> Option<(kaos_core::processes::Record, bool)> {
        let open = (self.open.id.as_str(), self.open.name.as_str());
        self.hosts
            .iter()
            .find(|record| {
                kaos_universe::host::Scope::of(&record.argv)
                    .covers(open, (&universe.id, &universe.name))
            })
            .map(|record| {
                let mine = kaos_universe::host::Scope::of(&record.argv).is_one_universe();
                (record.clone(), mine)
            })
    }

    /// The host tending the whole open multiverse, and whether this row owns
    /// the switch — which it does not when the host was started for every
    /// multiverse there is.
    fn host_of_multiverse(&self) -> Option<(kaos_core::processes::Record, bool)> {
        let open = (self.open.id.as_str(), self.open.name.as_str());
        self.hosts
            .iter()
            .find(|record| {
                let scope = kaos_universe::host::Scope::of(&record.argv);
                // Not a host for one universe: this row is about all of them.
                // The empty universe pair is covered by any scope that names
                // no universe, which is exactly the set being asked about.
                !scope.is_one_universe() && scope.covers(open, ("", ""))
            })
            .map(|record| {
                let mine = kaos_universe::host::Scope::of(&record.argv)
                    .multiverse
                    .is_some();
                (record.clone(), mine)
            })
    }

    /// The tickbox that keeps something running with nothing open.
    ///
    /// Three states, because a host has three: off, on and ours to end, and on
    /// because something broader is already tending this. The third is shown
    /// ticked and disabled rather than hidden — a person asking "is this
    /// running?" deserves the answer yes, with the name of what is doing it,
    /// rather than an empty box that would be a lie.
    fn hosting_row(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        what: &str,
        found: Option<(kaos_core::processes::Record, bool)>,
        mut start: kaos_universe::host::Scope,
    ) {
        let label = "Runs in the background";
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([52.0, 18.0], egui::Label::new(egui::RichText::new("Host").color(ink.faint)));
            if found.is_none() {
                // Nothing running: the tickbox, and beside it the parallel
                // tickbox, off by default. Unticked, the host runs its
                // scheduler — one universe per pass, in rotation — which is
                // what most people want from a thing left running overnight.
                // Ticked, it tends every universe on every pass, the way it
                // always did. The host reads the mode from its own command
                // line, so starting it is the only moment the choice matters.
                    let mut parallel = start.parallel;
                    if ui
                        .checkbox(&mut parallel, "Parallel")
                        .on_hover_text(
                            "How the host schedules its passes. Off (the default): one universe \
                             per pass, in rotation — a universe with work waiting is tended within \
                             a few passes. On: every universe is tended on every pass, all at once. \
                             Each host keeps whichever mode it was started with.",
                        )
                        .changed()
                    {
                        start.parallel = parallel;
                    }
                }
            match found {
                Some((record, true)) => {
                    let mut on = true;
                    if ui
                        .checkbox(&mut on, label)
                        .on_hover_text(format!(
                            "Running as {}, for {}. Untick to stop it; {what} then only lives while a window is open.",
                            record.id,
                            kaos_core::run_model::clock_secs(record.age()),
                        ))
                        .changed()
                    {
                        self.requests.push(Request::StopHost(record.id.clone()));
                        self.stale();
                    }
                    ui.colored_label(
                        ink.faint,
                        format!("task {} · {}", record.id, kaos_universe::host::Scope::of(&record.argv).mode()),
                    );
                }
                Some((record, false)) => {
                    let mut on = true;
                    ui.add_enabled(false, egui::Checkbox::new(&mut on, label))
                        .on_hover_text(format!(
                            "Already kept running by the host for {} ({} · {}). Switch that one off where it was started.",
                            kaos_universe::host::Scope::of(&record.argv).describe(),
                            record.id,
                            kaos_universe::host::Scope::of(&record.argv).mode(),
                        ));
                }
                None => {
                    let mut on = false;
                    if ui
                        .checkbox(&mut on, label)
                        .on_hover_text(format!(
                            "Leave a background host running for {what}: it applies the rites waiting in its inbox and founds the Gods a genesis asks for, with no window open. It keeps going when this window closes, and shows up in the Actions tab as a job.\n\nCharged agents use the full tool runtime without a God window. Accepted resume rites are drained by this host.",
                        ))
                        .changed()
                    {
                        self.requests.push(Request::Host {
                    registry: self.open.root.clone(),
                            scope: start.clone(),
                            model: None,
                        });
                        self.stale();
                    }
                }
            }
        });
    }

    fn danger(ui: &mut egui::Ui, ink: Ink, label: &str, hint: &str) -> bool {
        ui.add(
            egui::Button::new(egui::RichText::new(label).color(ink.danger))
                .stroke(egui::Stroke::new(1.0, crate::role_wash(ink.danger, 90))),
        )
        .on_hover_text(hint)
        .clicked()
    }

    /// A text field that edits something in place: Apply once it differs,
    /// Revert to drop the draft. A draft survives resyncs; the value it was
    /// started from follows the disk while it is untouched.
    #[allow(clippy::too_many_arguments)]
    fn field(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        key: &str,
        label: &str,
        current: &str,
        multiline: bool,
        allow_empty: bool,
    ) -> Option<String> {
        let entry = self
            .drafts
            .entry(key.to_string())
            .or_insert_with(|| (current.to_string(), current.to_string()));
        if entry.0 != current {
            if entry.1 == entry.0 {
                entry.1 = current.to_string();
            }
            entry.0 = current.to_string();
        }
        let changed =
            entry.1.trim() != current.trim() && (allow_empty || !entry.1.trim().is_empty());
        let mut applied = None;
        let mut buttons = |ui: &mut egui::Ui, entry: &mut (String, String)| {
            if ui
                .add_enabled(changed, egui::Button::new("Apply"))
                .clicked()
            {
                applied = Some(entry.1.trim().to_string());
            }
            if changed && ui.small_button("Revert").clicked() {
                entry.1 = current.to_string();
            }
        };
        if multiline {
            ui.colored_label(ink.faint, label);
            ui.add(
                egui::TextEdit::multiline(&mut entry.1)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            ui.horizontal(|ui| buttons(ui, entry));
        } else {
            ui.horizontal(|ui| {
                ui.add_sized(
                    [52.0, 18.0],
                    egui::Label::new(egui::RichText::new(label).color(ink.faint)),
                );
                let width = (ui.available_width() - 104.0).max(80.0);
                ui.add(egui::TextEdit::singleline(&mut entry.1).desired_width(width));
                buttons(ui, entry);
            });
        }
        applied
    }

    /// The top rung: every multiverse there is. Nothing is above this but
    /// Abraxas, which is not a place — it is the voice beside every rung.
    fn multiverses_rung(&mut self, ui: &mut egui::Ui, ink: Ink) {
        if self.sequential_scopes_read.elapsed() >= Duration::from_secs(1) {
            self.sequential_scopes = self
                .multiverses
                .iter()
                .map(|(multiverse, _)| {
                    (
                        multiverse.id.clone(),
                        kaos_agent::inference::scope_sequential(&multiverse.root),
                    )
                })
                .collect();
            self.sequential_scopes_read = Instant::now();
        }
        if let Some(0) = Self::actions(
            ui,
            &[(
                crate::icons::Icon::Plus,
                "New multiverse",
                "A world of its own: its own universes, laws and memory",
            )],
        ) {
            self.name.clear();
            self.text.clear();
            self.ask = Some(Ask::Multiverse);
        }
        let mut enter = None;
        let mut dissolve = None;
        let query = self.chain_query.clone();
        let mut shown = 0;
        for (multiverse, state) in self.multiverses.clone() {
            let detail = format!(
                "{} universes · {} Gods · {} facts",
                state["universes"], state["gods"], state["facts"]
            );
            if !self
                .chain_index
                .accepts(&tree::Spot::multiverse(&multiverse.id), self.chain_status)
                || !chain_matches(&query, &[&multiverse.id, &multiverse.name, &detail])
            {
                continue;
            }
            shown += 1;
            let open = multiverse.id == self.open.id;
            let chips: Vec<(&str, egui::Color32)> = if open {
                vec![("open", ink.accent)]
            } else {
                Vec::new()
            };
            let mut response = None;
            ui.horizontal(|ui| {
                let mut local = self
                    .sequential_scopes
                    .get(&multiverse.id)
                    .copied()
                    .or_else(|| state["sequential"].as_bool())
                    .unwrap_or_else(|| {
                        kaos_agent::inference::scope_sequential(&multiverse.root)
                    });
                let check = ui
                    .checkbox(&mut local, "")
                    .on_hover_text(if self.sequential {
                        "This multiverse's own sequencer is off/on here, but the global switch is on, so it keeps running either way. This setting applies immediately."
                    } else {
                        "Use sequential scheduling for this multiverse immediately. Turning it off uses parallel execution while Run in background is enabled; otherwise it stops the runtime and keeps pending work for later."
                    });
                if check.changed() {
                    if let Err(error) = self.set_multiverse_sequential(&multiverse, local) {
                        self.notice = Some(error);
                    }
                }
                response = Some(Self::row(
                    ui,
                    ink,
                    0,
                    crate::icons::Icon::Globe,
                    &multiverse.name,
                    &detail,
                    &chips,
                    if open { ink.accent } else { ink.secondary },
                    open,
                ));
            });
            let response = response.expect("the multiverse row is drawn");
            if response.clicked() {
                enter = Some(multiverse.clone());
            }
            response.context_menu(|ui| {
                if ui.button("Enter").clicked() {
                    enter = Some(multiverse.clone());
                    ui.close_menu();
                }
                if ui
                    .button(egui::RichText::new("Dissolve…").color(ink.danger))
                    .clicked()
                {
                    dissolve = Some(multiverse.clone());
                    ui.close_menu();
                }
            });
        }
        if shown == 0 && (!query.trim().is_empty() || self.chain_status != chain::Status::All) {
            ui.add_space(8.0);
            ui.colored_label(
                ink.faint,
                "No matches for these filters. Use Clear filters to see all.",
            );
        }
        if let Some(multiverse) = enter {
            self.enter(&multiverse);
        }
        if let Some(multiverse) = dissolve {
            self.ask = Some(Ask::DissolveMultiverse {
                multiverse: multiverse.id,
            });
        }
    }

    /// Apply one row's sequencing tick immediately and carry that value into
    /// the Studio's current multiverse state. The marker is what every live
    /// inference call reads; the cache/state updates make this frame and the
    /// next reading agree with it instead of waiting for the polling beat.
    fn set_multiverse_sequential(
        &mut self,
        multiverse: &kaos_universe::Multiverse,
        on: bool,
    ) -> Result<(), String> {
        kaos_agent::inference::set_scope_sequential(&multiverse.root, on)?;
        self.sequential_scopes.insert(multiverse.id.clone(), on);
        if let Some((_, state)) = self
            .multiverses
            .iter_mut()
            .find(|(candidate, _)| candidate.id == multiverse.id)
        {
            state["sequential"] = on.into();
        }
        self.sequential_scopes_read = Instant::now();
        self.requests.push(Request::ReconcileSequencer {
            root: kaos_universe::root::Root::active(),
        });
        Ok(())
    }

    /// Enter a multiverse: the canvas, the ladder, Abraxas and the terminal
    /// all follow, because which one is open is written in the catalogue.
    fn enter(&mut self, multiverse: &kaos_universe::Multiverse) {
        self.select_multiverse(multiverse);
        self.sync(false);
    }

    /// Approval already names its target. Refresh its picture on the reader,
    /// without waiting for an older reading or loading every God on the click.
    fn enter_for_proposal(&mut self, multiverse: &kaos_universe::Multiverse) {
        if self.open.id != multiverse.id {
            self.select_multiverse(multiverse);
            self.sync(false);
        }
    }

    fn select_multiverse(&mut self, multiverse: &kaos_universe::Multiverse) {
        if let Ok(mut catalog) = self.catalog() {
            if let Err(error) = catalog.enter(multiverse) {
                self.notice = Some(error);
            }
        }
        self.open = multiverse.clone();
        self.trail = Trail::to_multiverse(&multiverse.id);
        self.selected = None;
        self.focus = String::new();
        self.stale();
    }

    /// Go into a universe, taking the focus and the map with you.
    fn descend_universe(&mut self, universe: &str) {
        self.trail = Trail::to_universe(&self.open.id, universe);
        self.focus = universe.to_string();
        self.selected = Some(Key::Universe(universe.to_string()));
        self.stale();
    }

    /// A multiverse: the universes in it.
    fn multiverse_rung(&mut self, ui: &mut egui::Ui, ink: Ink) {
        if let Some(0) = Self::actions(
            ui,
            &[(
                crate::icons::Icon::Plus,
                "New universe",
                "A sandbox with its own laws, memory and Gods",
            )],
        ) {
            self.ask(Ask::Universe);
        }
        let mut descend = None;
        let query = self.chain_query.clone();
        let mut shown = 0;
        for (universe, state) in self.universes.clone() {
            let gods = self.tally.gods_in.get(&universe.id).copied().unwrap_or(0);
            let bonds = state["bonds"].as_array().map_or(0, Vec::len);
            let detail = format!(
                "{gods} Gods · {} laws{}",
                state["laws"],
                if bonds > 0 {
                    format!(" · receives from {bonds}")
                } else {
                    String::new()
                }
            );
            if !self.chain_index.accepts(
                &tree::Spot::at(&self.open.id, Key::Universe(universe.id.clone())),
                self.chain_status,
            ) || !chain_matches(&query, &[&universe.id, &universe.name, &detail])
            {
                continue;
            }
            shown += 1;
            let chips: Vec<(&str, egui::Color32)> = if universe.id == self.active {
                vec![("active", ink.accent)]
            } else {
                Vec::new()
            };
            let tint = tone(&universe.id, if night(ink) { 1.0 } else { 0.72 }, 1.0);
            let response = Self::row(
                ui,
                ink,
                0,
                crate::icons::Icon::Mandala,
                &universe.name,
                &detail,
                &chips,
                tint,
                false,
            );
            if response.clicked() {
                descend = Some(universe.id.clone());
            }
            let id = universe.id.clone();
            response.context_menu(|ui| {
                if ui.button("Open").clicked() {
                    descend = Some(id.clone());
                    ui.close_menu();
                }
                if ui.button("Found a God here").clicked() {
                    self.ask = Some(Ask::Found {
                        universe: id.clone(),
                    });
                    ui.close_menu();
                }
                let origin = id == kaos_universe::universes::ORIGIN;
                let label = if origin {
                    "Unmake its Gods…"
                } else {
                    "Dissolve…"
                };
                if ui
                    .button(egui::RichText::new(label).color(ink.danger))
                    .clicked()
                {
                    if origin {
                        // Origin itself never goes; the tickbox is the whole
                        // point of asking here, so there is nothing to toggle.
                        self.dissolve_gods = true;
                    }
                    self.ask = Some(Ask::Dissolve {
                        universe: id.clone(),
                    });
                    ui.close_menu();
                }
            });
        }
        if self.universes.is_empty() {
            ui.add_space(8.0);
            ui.colored_label(
                ink.faint,
                format!("{} has no universes yet.", self.open.name),
            );
        } else if shown == 0
            && (!query.trim().is_empty() || self.chain_status != chain::Status::All)
        {
            ui.add_space(8.0);
            ui.colored_label(
                ink.faint,
                "No matches for these filters. Use Clear filters to see all.",
            );
        }
        if let Some(universe) = descend {
            self.descend_universe(&universe);
        }
    }

    /// The Gods of a universe, as the Chain panel's list.
    fn universe_rung(&mut self, ui: &mut egui::Ui, ink: Ink, universe: &str) {
        if self.focus != universe {
            self.focus = universe.to_string();
            self.stale();
        }
        let Ok(registry) = self.registry() else {
            return;
        };
        let Ok(realm) = registry.resolve(universe) else {
            ui.colored_label(ink.danger, "This universe no longer exists.");
            return;
        };
        if let Some(0) = Self::actions(
            ui,
            &[(
                crate::icons::Icon::Sun,
                "Found a God",
                "A new God here, created and opened",
            )],
        ) {
            self.ask = Some(Ask::Found {
                universe: universe.to_string(),
            });
        }
        let mut gods: Vec<_> = self
            .world
            .in_universe(&realm)
            .into_iter()
            .cloned()
            .collect();
        gods.sort_by_cached_key(|god| (god.name.to_lowercase(), god.id.clone()));
        if gods.is_empty() {
            ui.colored_label(
                ink.faint,
                "No Gods live here yet. Found one, or ask Abraxas for a team.",
            );
        }
        let mut descend = None;
        let mut open = None;
        let query = self.chain_query.clone();
        let mut shown = 0;
        for god in &gods {
            let spot = tree::Spot::at(&self.open.id, Key::God(god.id.clone()));
            let counts = self.chain_index.counts(&spot);
            let detail = format!(
                "{} agents · {} working{}",
                god.beings.len(),
                counts.count(chain::Status::Working),
                spend_clause(god.tokens())
            );
            if !self.chain_index.accepts(&spot, self.chain_status)
                || !chain_matches(&query, &[&god.id, &god.name, &god.universe, &detail])
            {
                continue;
            }
            shown += 1;
            let mut chips: Vec<(&str, egui::Color32)> = Vec::new();
            for (status, color) in [
                (chain::Status::Working, ink.secondary),
                (chain::Status::Stalled, ink.danger),
                (chain::Status::Stopped, ink.faint),
                (chain::Status::Paused, ink.faint),
                (chain::Status::Waiting, ink.accent),
            ] {
                if counts.count(status) > 0 {
                    chips.push((status.label(), color));
                }
            }
            if god.open {
                chips.push(("open", ink.accent));
            }
            let response = Self::row(
                ui,
                ink,
                0,
                crate::icons::Icon::Sun,
                &god.name,
                &detail,
                &chips,
                ink.ink,
                false,
            );
            if response.clicked() {
                descend = Some(god.id.clone());
            }
            let (id, name, root) = (god.id.clone(), god.name.clone(), god.root.clone());
            response.context_menu(|ui| {
                if ui.button("Open its workspace").clicked() {
                    open = Some(root.clone());
                    ui.close_menu();
                }
                if ui.button("Stop all its agents…").clicked() {
                    self.ask = Some(Ask::StopAll {
                        god: id.clone(),
                        label: name.clone(),
                    });
                    ui.close_menu();
                }
                if ui
                    .button(egui::RichText::new("Unmake…").color(ink.danger))
                    .clicked()
                {
                    self.ask = Some(Ask::Unmake {
                        god: id.clone(),
                        label: name.clone(),
                        universe: universe.to_string(),
                    });
                    ui.close_menu();
                }
            });
        }
        if !gods.is_empty()
            && shown == 0
            && (!query.trim().is_empty() || self.chain_status != chain::Status::All)
        {
            ui.add_space(8.0);
            ui.colored_label(
                ink.faint,
                "No matches for these filters. Use Clear filters to see all.",
            );
        }
        if let Some(root) = open {
            self.requests.push(Request::OpenGod(root));
        }
        if let Some(god) = descend {
            self.trail = Trail::to_god(&self.open.id, universe, &god);
            self.selected = Some(Key::God(god.clone()));
            self.inspector = Inspector::Output;
            self.view_dirty = true;
        }
    }

    /// A God's agents in the order of command, each under its manager.
    fn team(beings: &[kaos_universe::cosmos::Being]) -> Vec<(usize, kaos_universe::cosmos::Being)> {
        let mut ordered = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let known: std::collections::BTreeSet<u64> = beings.iter().map(|being| being.id).collect();
        let mut stack: Vec<(usize, &kaos_universe::cosmos::Being)> = beings
            .iter()
            .filter(|being| {
                being
                    .manager
                    .is_none_or(|manager| !known.contains(&manager) || manager == being.id)
            })
            .rev()
            .map(|being| (0, being))
            .collect();
        while let Some((depth, being)) = stack.pop() {
            if !seen.insert(being.id) {
                continue;
            }
            ordered.push((depth, being.clone()));
            stack.extend(
                beings
                    .iter()
                    .filter(|child| child.manager == Some(being.id) && child.id != being.id)
                    .rev()
                    .map(|child| (depth + 1, child)),
            );
        }
        // Anything caught in a cycle of managers is still listed.
        ordered.extend(
            beings
                .iter()
                .filter(|being| !seen.contains(&being.id))
                .map(|being| (0, being.clone())),
        );
        ordered
    }

    /// The agents of a God, as the Chain panel's list — at the God rung and
    /// beside an open agent, so moving between agents is one click.
    fn god_rung(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        universe: &str,
        god: &str,
        selected: Option<u64>,
    ) {
        let Some(found) = self
            .world
            .gods
            .iter()
            .find(|candidate| candidate.id == god)
            .cloned()
        else {
            ui.colored_label(ink.danger, "That God is no longer here.");
            return;
        };
        if let Some(0) = Self::actions(
            ui,
            &[(
                crate::icons::Icon::Plus,
                "Summon a being",
                "A worker under this God",
            )],
        ) {
            self.ask = Some(Ask::Summon {
                god: found.id.clone(),
                under: String::new(),
                universe: universe.to_string(),
            });
        }
        let mut descend = None;
        let query = self.chain_query.clone();
        let team = Self::team(&found.beings);
        let mut shown = 0;
        for (depth, being) in &team {
            let id = being.id.to_string();
            let state = chain::Status::of(being);
            if (self.chain_status != chain::Status::All && state != self.chain_status)
                || !chain_matches(
                    &query,
                    &[
                        &id,
                        &being.name,
                        &being.role,
                        &being.status,
                        state.label(),
                        &being.model,
                        &being.task,
                    ],
                )
            {
                continue;
            }
            shown += 1;
            let mut chips: Vec<(&str, egui::Color32)> = Vec::new();
            chips.push((
                state.label(),
                match state {
                    chain::Status::Working => ink.secondary,
                    chain::Status::Stalled => ink.danger,
                    chain::Status::Waiting => ink.accent,
                    _ => ink.faint,
                },
            ));
            if being.vigil.is_some() {
                chips.push(("✦", ink.accent));
            }
            let detail = format!(
                "{}{}",
                if being.queued > 0 {
                    format!("{} · {} queued", being.status, being.queued)
                } else {
                    being.status.clone()
                },
                spend_clause(being.tokens)
            );
            let icon = if being.role == "manager" {
                crate::icons::Icon::Hierarchy
            } else {
                crate::icons::Icon::Cpu
            };
            let response = Self::row(
                ui,
                ink,
                *depth,
                icon,
                &being.name,
                &detail,
                &chips,
                ink.ink,
                selected == Some(being.id),
            );
            let response =
                response.on_hover_text(format!("{} {} · {}", being.role, being.id, being.model));
            if response.clicked() {
                descend = Some(being.id);
            }
            let (id, name) = (being.id, being.name.clone());
            response.context_menu(|ui| {
                if ui.button("Charge…").clicked() {
                    self.name.clear();
                    self.text.clear();
                    self.ask = Some(Ask::Charge {
                        god: found.id.clone(),
                        being: id,
                        label: name.clone(),
                        universe: universe.to_string(),
                    });
                    ui.close_menu();
                }
                if ui.button("Summon under it…").clicked() {
                    self.ask = Some(Ask::Summon {
                        god: found.id.clone(),
                        under: id.to_string(),
                        universe: universe.to_string(),
                    });
                    ui.close_menu();
                }
                if id != 0
                    && ui
                        .button(egui::RichText::new("Erase…").color(ink.danger))
                        .clicked()
                {
                    self.ask = Some(Ask::Erase {
                        god: found.id.clone(),
                        being: id,
                        label: name.clone(),
                        universe: universe.to_string(),
                    });
                    ui.close_menu();
                }
            });
        }
        if !team.is_empty()
            && shown == 0
            && (!query.trim().is_empty() || self.chain_status != chain::Status::All)
        {
            ui.add_space(8.0);
            ui.colored_label(
                ink.faint,
                "No matches for these filters. Use Clear filters to see all.",
            );
        }
        if let Some(agent) = descend {
            self.trail = Trail::to_agent(&self.open.id, universe, &found.id, agent);
            let key = Key::Being(found.id.clone(), agent);
            self.selected = Some(key.clone());
            self.inspector = Inspector::Output;
            self.view_dirty = true;
        }
    }

    /// The model a being thinks with, as a field you can change. Applying it
    /// is a rite, so the change lands in that God's workspace and its Activity
    /// even when the God is closed.
    fn model_ui(
        &mut self,
        ui: &mut egui::Ui,
        ink: Ink,
        god: &str,
        being: u64,
        current: &str,
        universe: &str,
    ) {
        let key = format!("{god}/{being}");
        if self.model_draft.0 != key {
            self.model_draft = (key.clone(), current.to_string());
        }
        ui.horizontal(|ui| {
            ui.add_sized(
                [52.0, 18.0],
                egui::Label::new(egui::RichText::new("Model").color(ink.faint)),
            );
            crate::completing_field(
                ui,
                &format!("multiverse-model-{key}"),
                &mut self.model_draft.1,
                &kaos_agent::provider::model_choices(),
                if current.is_empty() {
                    "inherited from its God"
                } else {
                    current
                },
                ink.faint,
            );
            let changed = self.model_draft.1.trim() != current.trim()
                && !self.model_draft.1.trim().is_empty();
            if ui
                .add_enabled(changed, egui::Button::new("Apply"))
                .on_hover_text("From its next turn")
                .clicked()
            {
                let model = self.model_draft.1.trim().to_string();
                self.cast(
                    Rite::Attune {
                        god: god.to_string(),
                        being: being.to_string(),
                        model,
                    },
                    universe,
                );
            }
        });
    }

    fn order(&mut self, root: &Path, order: crate::god::Order) {
        self.requests.push(Request::Order {
            root: root.to_path_buf(),
            order,
        });
    }

    /// The open multiverse, in Detail.
    fn multiverse_detail(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let open = self.open.clone();
        let state = self
            .multiverses
            .iter()
            .find(|(m, _)| m.id == open.id)
            .map(|(_, state)| state.clone())
            .unwrap_or(Value::Null);
        Self::heading(
            ui,
            ink,
            crate::icons::Icon::Globe,
            ink.accent,
            &open.name,
            "multiverse",
            &[("open", ink.accent)],
        );
        ui.colored_label(
            ink.faint,
            format!(
                "{} universes · {} Gods · {} laws · {} facts",
                state["universes"], state["gods"], state["laws"], state["facts"]
            ),
        );
        let paused = state["paused"].as_bool().unwrap_or(false);
        let actions = vec![
            (
                crate::icons::Icon::Plus,
                "New universe",
                "A sandbox with its own laws, memory and Gods",
            ),
            (
                crate::icons::Icon::Layers,
                "New multiverse",
                "A world of its own, sharing nothing with this one",
            ),
            if paused {
                (
                    crate::icons::Icon::Play,
                    "Resume",
                    "Let this multiverse run again: vigils take up their charges and workers go back to work",
                )
            } else {
                (
                    crate::icons::Icon::Stop,
                    "Pause",
                    "Hold this multiverse: nothing in it runs until you resume it, and nothing of what it was is lost",
                )
            },
        ];
        match Self::actions(ui, &actions) {
            Some(0) => self.ask(Ask::Universe),
            Some(1) => {
                self.name.clear();
                self.ask = Some(Ask::Multiverse);
            }
            Some(2) => {
                let outcome = if paused {
                    self.catalog().and_then(|mut catalog| catalog.resume(&open))
                } else {
                    self.catalog().and_then(|mut catalog| catalog.pause(&open))
                };
                match outcome {
                    Ok(()) => self.landed(if paused {
                        format!("Multiverse {} resumed", open.name)
                    } else {
                        format!("Multiverse {} paused", open.name)
                    }),
                    Err(error) => self.notice = Some(error),
                }
            }
            _ => {}
        }
        Self::section(ui, ink, "Settings");
        if let Some(name) = self.field(
            ui,
            ink,
            &format!("multiverse:{}", open.id),
            "Name",
            &open.name,
            false,
            false,
        ) {
            match self
                .catalog()
                .and_then(|mut catalog| catalog.rename(&open, &name))
            {
                Ok(renamed) => {
                    self.open = renamed;
                    self.landed(format!("Multiverse renamed to {name}"));
                }
                Err(error) => self.notice = Some(error),
            }
        }
        ui.small(open.root.display().to_string());
        let found = self.host_of_multiverse();
        self.hosting_row(
            ui,
            ink,
            "this multiverse",
            found,
            kaos_universe::host::Scope {
                multiverse: Some(open.id.clone()),
                universe: None,
                ..kaos_universe::host::Scope::default()
            },
        );
        Self::section(ui, ink, "Danger");
        if Self::danger(
            ui,
            ink,
            "Dissolve this multiverse…",
            "Every universe in it goes, with their laws, rituals and memory. Its Gods keep their workspaces unless the dialog says otherwise.",
        ) {
            self.ask = Some(Ask::DissolveMultiverse {
                multiverse: open.id,
            });
        }
    }

    /// A universe, in Detail: what it is, its bonds, and its instruments.
    fn universe_detail(&mut self, ui: &mut egui::Ui, ink: Ink, id: &str) {
        let Some((universe, state)) = self.universes.iter().find(|(u, _)| u.id == id).cloned()
        else {
            ui.colored_label(ink.danger, "That universe no longer exists.");
            return;
        };
        let tint = tone(&universe.id, if night(ink) { 1.0 } else { 0.72 }, 1.0);
        let active = universe.id == self.active;
        let chips: Vec<(&str, egui::Color32)> = if active {
            vec![("active", ink.accent)]
        } else {
            Vec::new()
        };
        Self::heading(
            ui,
            ink,
            crate::icons::Icon::Mandala,
            tint,
            &universe.name,
            "universe",
            &chips,
        );
        ui.colored_label(
            ink.faint,
            format!(
                "{} Gods · {} laws · {} rituals · {} facts",
                state["gods"], state["laws"], state["rituals"], state["facts"]
            ),
        );
        if let Some(from) = state["forked_from"].as_str() {
            ui.small(format!("Forked from {from}"));
        }
        match Self::actions(
            ui,
            &[
                (
                    crate::icons::Icon::Sun,
                    "Found a God",
                    "A new God here, created and opened",
                ),
                (
                    crate::icons::Icon::Chat,
                    "Proclaim",
                    "A message to the top God of every God it reaches",
                ),
                (
                    crate::icons::Icon::Fork,
                    "Fork",
                    "A copy of its laws and rituals, with no Gods and no memory",
                ),
                (
                    crate::icons::Icon::Grid,
                    "Show in the picture",
                    "Root the whole view at this universe",
                ),
            ],
        ) {
            Some(0) => {
                self.ask = Some(Ask::Found {
                    universe: universe.id.clone(),
                })
            }
            Some(1) => {
                self.text.clear();
                self.ask = Some(Ask::Proclaim {
                    universe: universe.id.clone(),
                });
            }
            Some(2) => {
                self.name = format!("{} fork", universe.name);
                self.text = format!("fork:{}", universe.id);
                self.ask = Some(Ask::Universe);
            }
            Some(3) => {
                self.selected = Some(Key::Universe(universe.id.clone()));
                self.tree.focus = Some(tree::Spot::at(
                    &self.open.id,
                    Key::Universe(universe.id.clone()),
                ));
                self.show(Face::Workspace, None);
            }
            _ => {}
        }

        Self::section(ui, ink, "Settings");
        if let Some(name) = self.field(
            ui,
            ink,
            &format!("universe:{}/{}", self.open.id, universe.id),
            "Name",
            &universe.name,
            false,
            false,
        ) {
            match self
                .registry()
                .and_then(|mut registry| registry.rename(&universe, &name))
            {
                Ok(_) => self.landed(format!("Universe renamed to {name}")),
                Err(error) => self.notice = Some(error),
            }
        }
        ui.horizontal(|ui| {
            ui.add_sized(
                [52.0, 18.0],
                egui::Label::new(egui::RichText::new("Active").color(ink.faint)),
            );
            if active {
                ui.label("Bare `kaos pleroma` commands act here");
            } else if ui
                .button("Make it the active universe")
                .on_hover_text("Where bare `kaos pleroma` commands act")
                .clicked()
            {
                let result = self
                    .registry()
                    .and_then(|mut registry| registry.activate(&universe));
                match result {
                    Ok(()) => self.landed(format!("{} is now active", universe.name)),
                    Err(error) => self.notice = Some(error),
                }
            }
        });
        let found = self.host_of_universe(&universe);
        self.hosting_row(
            ui,
            ink,
            "this universe",
            found,
            kaos_universe::host::Scope {
                multiverse: Some(self.open.id.clone()),
                universe: Some(universe.id.clone()),
                ..kaos_universe::host::Scope::default()
            },
        );

        Self::section(ui, ink, "Receives from");
        let bonds = state["bonds"].as_array().cloned().unwrap_or_default();
        if bonds.is_empty() {
            ui.colored_label(ink.faint, "Nothing from another universe reaches this one.");
        }
        for bond in bonds {
            let to = bond["to"].as_str().unwrap_or_default().to_string();
            let name = self
                .universes
                .iter()
                .find(|(u, _)| u.id == to)
                .map_or(to.clone(), |(u, _)| u.name.clone());
            ui.horizontal(|ui| {
                ui.label(&name);
                ui.colored_label(
                    ink.faint,
                    bond["flows"]
                        .as_array()
                        .map(|f| {
                            f.iter()
                                .filter_map(|x| x.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default(),
                );
                if ui.small_button("Unbond").clicked() {
                    self.cast(
                        Rite::Unbond {
                            from: universe.id.clone(),
                            to: to.clone(),
                        },
                        &universe.id,
                    );
                }
            });
        }
        let others: Vec<Universe> = self
            .universes
            .iter()
            .map(|(u, _)| u.clone())
            .filter(|u| u.id != universe.id)
            .collect();
        if !others.is_empty() {
            ui.menu_button("Bond to…", |ui| {
                for other in others {
                    ui.menu_button(&other.name, |ui| {
                        for (label, flows) in [
                            ("Law, memory and proclamations", "all"),
                            ("Law only", "law"),
                            ("Memory only", "memory"),
                            ("Proclamations only", "proclaim"),
                        ] {
                            if ui.button(label).clicked() {
                                let flows = Stream::parse_set(flows)
                                    .map(|f| {
                                        f.iter().map(|flow| flow.label().to_string()).collect()
                                    })
                                    .unwrap_or_default();
                                self.cast(
                                    Rite::Bond {
                                        from: universe.id.clone(),
                                        to: other.id.clone(),
                                        flows,
                                    },
                                    &universe.id,
                                );
                                ui.close_menu();
                            }
                        }
                    });
                }
            });
        }

        Self::section(ui, ink, "Danger");
        ui.horizontal_wrapped(|ui| {
            if Self::danger(
                ui,
                ink,
                "Forget its memory…",
                "This universe forgets every fact it has kept",
            ) {
                self.ask = Some(Ask::Forget {
                    universe: universe.id.clone(),
                });
            }
            if universe.id != kaos_universe::universes::ORIGIN {
                if Self::danger(
                    ui,
                    ink,
                    "Dissolve…",
                    "Delete this universe, its laws, its rituals and its memory",
                ) {
                    self.ask = Some(Ask::Dissolve {
                        universe: universe.id.clone(),
                    });
                }
            } else {
                if Self::danger(
                    ui,
                    ink,
                    "Unmake its Gods…",
                    "Origin itself stays — every God needs somewhere to be — \
                     but every God placed here is unmade with its workspace, agents and history",
                ) {
                    // Origin itself never goes, so the tickbox this dialog would
                    // otherwise show is not a choice here: it is always unmake.
                    self.dissolve_gods = true;
                    self.ask = Some(Ask::Dissolve {
                        universe: universe.id.clone(),
                    });
                }
                if Self::danger(
                    ui,
                    ink,
                    "Dissolve this multiverse…",
                    "Every universe in it goes too, with their laws, rituals and memory. \
                     Origin comes back fresh and empty.",
                ) {
                    self.ask = Some(Ask::DissolveMultiverse {
                        multiverse: self.open.id.clone(),
                    });
                }
            }
        });
    }

    /// A God, in Detail: what it is and every control its workspace has.
    fn god_detail(&mut self, ui: &mut egui::Ui, ink: Ink, universe: &str, god: &str) {
        let Some(found) = self
            .world
            .gods
            .iter()
            .find(|candidate| candidate.id == god)
            .cloned()
        else {
            ui.colored_label(ink.danger, "That God is no longer here.");
            return;
        };
        let mut chips: Vec<(&str, egui::Color32)> = Vec::new();
        // Working means a turn in flight. Work queued with nothing running —
        // a paused multiverse, no host — waits, and says so.
        if found.working() > 0 {
            chips.push(("working", ink.secondary));
        } else if found.active() > 0 {
            chips.push(("waiting", ink.faint));
        }
        chips.push(if found.open {
            ("open", ink.accent)
        } else {
            ("closed", ink.faint)
        });
        Self::heading(
            ui,
            ink,
            crate::icons::Icon::Sun,
            ink.ink,
            &found.name,
            "God",
            &chips,
        );
        ui.colored_label(
            ink.faint,
            format!(
                "{} agents · {} working · {} permanent · {} programs{}",
                found.beings.len(),
                found.active(),
                found.vigilant().len(),
                found.programs.len(),
                spend_clause(found.tokens())
            ),
        );
        if ui.button("Open output & chat").clicked() {
            self.inspector = Inspector::Output;
            if !self.map_inspector {
                self.show(Face::Workspace, Some(Inspector::Output));
            }
        }
        match Self::actions(
            ui,
            &[
                (
                    crate::icons::Icon::External,
                    "Open workspace",
                    "Its chat, launches, runs and context",
                ),
                (
                    crate::icons::Icon::Chat,
                    "Charge",
                    "A message for the God; it wakes to act on it",
                ),
                (
                    crate::icons::Icon::Plus,
                    "Summon a being",
                    "A worker under this God",
                ),
                (
                    crate::icons::Icon::Stop,
                    "Stop all",
                    "Stop every agent and hold new work",
                ),
            ],
        ) {
            Some(0) => self.requests.push(Request::OpenGod(found.root.clone())),
            Some(1) => {
                self.text.clear();
                self.ask = Some(Ask::Charge {
                    god: found.id.clone(),
                    being: 0,
                    label: found.name.clone(),
                    universe: universe.to_string(),
                });
            }
            Some(2) => {
                self.ask = Some(Ask::Summon {
                    god: found.id.clone(),
                    under: String::new(),
                    universe: universe.to_string(),
                })
            }
            Some(3) => {
                self.ask = Some(Ask::StopAll {
                    god: found.id.clone(),
                    label: found.name.clone(),
                })
            }
            _ => {}
        }

        Self::section(ui, ink, "Settings");
        if let Some(name) = self.field(
            ui,
            ink,
            &format!("god:{}", found.id),
            "Name",
            &found.name,
            false,
            false,
        ) {
            self.order(&found.root, crate::god::Order::Rename(name));
        }
        let god_model = found
            .being("0")
            .map(|b| b.model.clone())
            .unwrap_or_default();
        self.model_ui(ui, ink, &found.id, 0, &god_model, universe);
        ui.horizontal(|ui| {
            ui.add_sized(
                [52.0, 18.0],
                egui::Label::new(egui::RichText::new("Launch").color(ink.faint)),
            );
            let mut auto = found.auto;
            if ui
                .checkbox(&mut auto, "Auto")
                .on_hover_text("Launch work and answer run inputs without asking")
                .changed()
            {
                self.order(&found.root, crate::god::Order::Auto(auto));
            }
            ui.menu_button("New work", |ui| {
                if ui.button("Hold new work").clicked() {
                    self.order(&found.root, crate::god::Order::Hold(true));
                    ui.close_menu();
                }
                if ui.button("Allow new work").clicked() {
                    self.order(&found.root, crate::god::Order::Hold(false));
                    ui.close_menu();
                }
            });
        });
        ui.horizontal(|ui| {
            ui.add_sized(
                [52.0, 18.0],
                egui::Label::new(egui::RichText::new("Universe").color(ink.faint)),
            );
            let here = self
                .universes
                .iter()
                .find(|(u, _)| u.id == universe)
                .map_or(universe.to_string(), |(u, _)| u.name.clone());
            let mut moved = None;
            egui::ComboBox::from_id_salt(("multiverse-god-universe", &found.id))
                .selected_text(here)
                .show_ui(ui, |ui| {
                    for (other, _) in &self.universes {
                        if ui
                            .selectable_label(other.id == universe, &other.name)
                            .clicked()
                            && other.id != universe
                        {
                            moved = Some(other.id.clone());
                        }
                    }
                });
            if let Some(to) = moved {
                self.cast(
                    Rite::Place {
                        god: found.id.clone(),
                        universe: to.clone(),
                    },
                    &to,
                );
                self.trail = Trail::to_god(&self.open.id, &to, &found.id);
            }
        });
        ui.small(found.cwd.display().to_string());

        if !found.programs.is_empty() {
            Self::section(ui, ink, "Programs");
            for program in &found.programs {
                ui.label(program);
            }
        }
        ui.add_space(6.0);
        ui.collapsing("As Rebis", |ui| {
            crate::paint_rebis_source(ui, &incarnation::god(&found), ink)
        });

        Self::section(ui, ink, "Danger");
        if Self::danger(
            ui,
            ink,
            "Unmake this God…",
            "Remove it entirely: its agents, its programs and its history",
        ) {
            self.ask = Some(Ask::Unmake {
                god: found.id.clone(),
                label: found.name.clone(),
                universe: universe.to_string(),
            });
        }
    }

    /// An agent, in Detail: what it is, what it is doing, every control it
    /// has, and its whole output.
    fn agent_detail(&mut self, ui: &mut egui::Ui, ink: Ink, universe: &str, god: &str, agent: u64) {
        let Some(found) = self
            .world
            .gods
            .iter()
            .find(|candidate| candidate.id == god)
            .cloned()
        else {
            ui.colored_label(ink.danger, "That God is no longer here.");
            return;
        };
        let Some(being) = found.being(&agent.to_string()).cloned() else {
            ui.colored_label(ink.danger, "That being is no longer here.");
            return;
        };
        let permanent = being.vigil.is_some();
        let mut chips: Vec<(&str, egui::Color32)> = vec![(
            &being.status,
            if being.busy() {
                ink.secondary
            } else {
                ink.faint
            },
        )];
        if permanent {
            chips.push(("permanent", ink.accent));
        }
        let icon = if being.role == "manager" {
            crate::icons::Icon::Hierarchy
        } else {
            crate::icons::Icon::Cpu
        };
        Self::heading(
            ui,
            ink,
            icon,
            ink.ink,
            &being.name,
            &format!("{} {} of {}", being.role, being.id, found.name),
            &chips,
        );
        let manager = being
            .manager
            .and_then(|id| found.being(&id.to_string()))
            .map_or("you".to_string(), |manager| manager.name.clone());
        ui.colored_label(
            ink.faint,
            format!(
                "reports to {manager} · {} reports · {} queued",
                found.reports(being.id).len(),
                being.queued
            ),
        );
        // What this being has cost, in the panel that owns everything else
        // about it. Read from its God's saved workspace, so it is here whether
        // or not that God has a window open.
        ui.colored_label(
            ink.faint,
            if being.tokens.is_empty() {
                "\u{26a1} has spent nothing yet".to_string()
            } else {
                format!(
                    "\u{26a1} {} \u{00b7} {} call{}",
                    being.tokens.summary(),
                    being.tokens.calls,
                    if being.tokens.calls == 1 { "" } else { "s" }
                )
            },
        )
        .on_hover_text(
            "Prompt tokens carried in and tokens written back, over every turn this being \
             has taken. The two are billed apart by every metered provider.",
        );
        if ui.button("Open output & chat").clicked() {
            self.inspector = Inspector::Output;
            if !self.map_inspector {
                self.show(Face::Workspace, Some(Inspector::Output));
            }
        }

        let pause = if being.paused {
            (
                crate::icons::Icon::Play,
                "Resume",
                "Resume it and its branch",
            )
        } else {
            (crate::icons::Icon::Moon, "Pause", "Pause it and its branch")
        };
        match Self::actions(
            ui,
            &[
                (
                    crate::icons::Icon::Chat,
                    "Charge",
                    "Give it a message; it wakes to act on it",
                ),
                pause,
                (
                    crate::icons::Icon::Stop,
                    "Stop",
                    "Stop its turn and its branch, and clear their queues",
                ),
                (
                    crate::icons::Icon::Fork,
                    "Retry",
                    "Run its last assignment again",
                ),
                (
                    crate::icons::Icon::Plus,
                    "Summon under it",
                    "A worker reporting to this one",
                ),
                (
                    crate::icons::Icon::External,
                    "Open in God",
                    "The workspace that owns this conversation",
                ),
            ],
        ) {
            Some(0) => {
                self.text.clear();
                self.ask = Some(Ask::Charge {
                    god: god.to_string(),
                    being: being.id,
                    label: being.name.clone(),
                    universe: universe.to_string(),
                });
            }
            Some(1) => self.order(
                &found.root,
                crate::god::Order::Agent {
                    id: being.id,
                    action: if being.paused { "resume" } else { "pause" }.into(),
                },
            ),
            Some(2) => self.order(
                &found.root,
                crate::god::Order::Agent {
                    id: being.id,
                    action: "stop".into(),
                },
            ),
            Some(3) if being.busy() => {
                self.notice = Some(format!(
                    "{} is working; stop it before retrying.",
                    being.name
                ))
            }
            Some(3) => self.order(
                &found.root,
                crate::god::Order::Agent {
                    id: being.id,
                    action: "retry".into(),
                },
            ),
            Some(4) => {
                self.ask = Some(Ask::Summon {
                    god: god.to_string(),
                    under: being.id.to_string(),
                    universe: universe.to_string(),
                })
            }
            Some(5) => self.requests.push(Request::OpenGod(found.root.clone())),
            _ => {}
        }

        Self::section(ui, ink, "Settings");
        if let Some(name) = self.field(
            ui,
            ink,
            &format!("agent-name:{god}/{agent}"),
            "Name",
            &being.name,
            false,
            false,
        ) {
            if being.id == 0 {
                self.order(&found.root, crate::god::Order::Rename(name.clone()));
            }
            self.order(
                &found.root,
                crate::god::Order::RenameAgent { id: being.id, name },
            );
        }
        self.model_ui(ui, ink, god, being.id, &being.model, universe);
        if let Some(task) = self.field(
            ui,
            ink,
            &format!("agent-task:{god}/{agent}"),
            "Assignment — what it is for; charge it to act now",
            &being.task,
            true,
            true,
        ) {
            self.order(
                &found.root,
                crate::god::Order::Retask { id: being.id, task },
            );
        }
        ui.horizontal(|ui| {
            ui.add_sized([52.0, 18.0], egui::Label::new(egui::RichText::new("Vigil").color(ink.faint)));
            match &being.vigil {
                Some(vigil) => {
                    ui.label(format!("✦ wakes every {} when idle", every_label(vigil.every)));
                    ui.menu_button("Interval", |ui| {
                        for every in [300, 900, 3600, 21_600, 86_400] {
                            if ui.selectable_label(vigil.every == every, every_label(every)).clicked() {
                                if let Ok(next) = kaos_universe::Vigil::new(every, &vigil.charge) {
                                    self.cast(Rite::Consecrate { god: god.to_string(), being: being.id.to_string(), vigil: next }, universe);
                                }
                                ui.close_menu();
                            }
                        }
                    });
                    if ui.small_button("Release").on_hover_text("Stop its standing watch").clicked() {
                        self.cast(Rite::Release { god: god.to_string(), being: being.id.to_string() }, universe);
                    }
                }
                None => {
                    if ui.button("Make permanent").on_hover_text("It wakes on its own when idle, and stays quiet when there is nothing to say").clicked() {
                        let charge = if being.task.trim().is_empty() { "Keep watch over your assignment.".to_string() } else { being.task.clone() };
                        if let Ok(vigil) = kaos_universe::Vigil::new(900, &charge) {
                            self.cast(Rite::Consecrate { god: god.to_string(), being: being.id.to_string(), vigil }, universe);
                        }
                    }
                }
            }
        });
        if let Some(vigil) = &being.vigil {
            ui.colored_label(ink.faint, format!("Each vigil asks: {}", vigil.charge));
        }

        Self::section(ui, ink, "Links");
        let peers: Vec<(u64, String)> = found
            .links
            .iter()
            .filter_map(|(a, b)| {
                if *a == being.id {
                    Some(*b)
                } else if *b == being.id {
                    Some(*a)
                } else {
                    None
                }
            })
            .filter_map(|id| {
                found
                    .being(&id.to_string())
                    .map(|peer| (id, peer.name.clone()))
            })
            .collect();
        ui.horizontal_wrapped(|ui| {
            if peers.is_empty() {
                ui.colored_label(ink.faint, "Talks only through its manager.");
            }
            for (_, name) in &peers {
                ui.label(
                    egui::RichText::new(format!(" ↔ {name} "))
                        .background_color(crate::role_wash(ink.secondary, 24)),
                );
            }
            let others: Vec<(u64, String)> = found
                .beings
                .iter()
                .filter(|other| {
                    other.id != being.id && !peers.iter().any(|(id, _)| *id == other.id)
                })
                .map(|other| (other.id, other.name.clone()))
                .collect();
            if !others.is_empty() {
                ui.menu_button("Link to…", |ui| {
                    for (id, name) in others {
                        if ui
                            .button(&name)
                            .on_hover_text("They may talk without their manager relaying")
                            .clicked()
                        {
                            self.cast(
                                Rite::Bind {
                                    god: god.to_string(),
                                    a: being.id.to_string(),
                                    b: id.to_string(),
                                },
                                universe,
                            );
                            ui.close_menu();
                        }
                    }
                });
            }
        });

        Self::section(ui, ink, "Output");
        self.output_ui(ui, ink, &found.root, being.id, &being.name);
        ui.add_space(6.0);
        ui.collapsing("As Rebis", |ui| {
            crate::paint_rebis_source(ui, &incarnation::being(&found, &being), ink)
        });

        Self::section(ui, ink, "Danger");
        ui.horizontal_wrapped(|ui| {
            if being.id != 0 {
                if Self::danger(
                    ui,
                    ink,
                    "Banish…",
                    "Stop it and everything under it; transcripts are kept",
                ) {
                    self.ask = Some(Ask::Banish {
                        god: god.to_string(),
                        being: being.id,
                        label: being.name.clone(),
                        universe: universe.to_string(),
                    });
                }
                if Self::danger(
                    ui,
                    ink,
                    "Erase…",
                    "Remove it entirely: its transcript, its links, its mail",
                ) {
                    self.ask = Some(Ask::Erase {
                        god: god.to_string(),
                        being: being.id,
                        label: being.name.clone(),
                        universe: universe.to_string(),
                    });
                }
            } else if Self::danger(ui, ink, "Unmake this God…", "This agent is the God itself") {
                self.ask = Some(Ask::Unmake {
                    god: found.id.clone(),
                    label: found.name.clone(),
                    universe: universe.to_string(),
                });
            }
        });
    }

    /// Every turn a being took, read from its God's transcript: newest first,
    /// the latest result open, each one copyable with its trace beside it. The
    /// Multiverse never writes one — the God workspace owns the conversation.
    fn output_ui(&mut self, ui: &mut egui::Ui, ink: Ink, root: &Path, agent: u64, name: &str) {
        let turns = self.read_turns(root, agent);
        ui.horizontal(|ui| {
            ui.colored_label(ink.faint, format!("{} turns", turns.len()));
            if !turns.is_empty()
                && ui
                    .small_button("Copy all")
                    .on_hover_text("The whole transcript, as Markdown")
                    .clicked()
            {
                let text = turns
                    .iter()
                    .map(|turn| {
                        format!(
                            "## {}\n\n{}",
                            if turn.from_user {
                                "Assignment"
                            } else {
                                "Result"
                            },
                            turn.text
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n");
                ui.ctx().copy_text(text);
                self.note(format!("Copied {name}'s transcript"));
            }
        });
        if turns.is_empty() {
            ui.colored_label(ink.faint, "It has not taken a turn yet.");
            return;
        }
        let latest = turns.iter().rposition(|turn| !turn.from_user);
        for (n, turn) in turns.iter().enumerate().rev() {
            let when = format!(" · {}", crate::timestamp::seconds(turn.at));
            egui::CollapsingHeader::new(format!(
                "{} · {}{when}",
                n + 1,
                if turn.from_user {
                    "assignment"
                } else {
                    "result"
                }
            ))
            .id_salt(("multiverse-turn", root, agent, n))
            .default_open(Some(n) == latest)
            .show(ui, |ui| {
                if turn.from_user {
                    crate::god::render::person_message(
                        ui,
                        &turn.text,
                        ink,
                        &crate::timestamp::seconds(turn.at),
                    );
                } else {
                    crate::god::render::reply_message(
                        ui,
                        &turn.text,
                        ink,
                        Some(("AGENT", ink.secondary)),
                        Some(&crate::timestamp::seconds(turn.at)),
                    );
                }
                ui.horizontal(|ui| {
                    if ui.small_button("Copy").clicked() {
                        ui.ctx().copy_text(turn.text.clone());
                    }
                });
                if !turn.trace.is_empty() {
                    egui::CollapsingHeader::new("Trace")
                        .id_salt(("multiverse-trace", root, agent, n))
                        .show(ui, |ui| {
                            let lines: Vec<String> =
                                turn.trace.lines().map(str::to_string).collect();
                            crate::god::render::stream(
                                ui,
                                &lines,
                                ink,
                                &format!("multiverse-trace-{agent}-{n}"),
                            );
                        });
                }
            });
        }
    }

    /// The selected transcript is read and decoded off the window thread.
    fn read_turns(&mut self, root: &Path, agent: u64) -> std::sync::Arc<Vec<Turn>> {
        self.output.turns(root, agent, self.wake.as_ref())
    }

    /// Abraxas: the main interface of the whole system. Everything else in
    /// this place is a way of looking at what it does.
    fn abraxas_panel(&mut self, ui: &mut egui::Ui, ink: Ink) {
        crate::DockLayout::stored(
            ui,
            "abraxas-conversation-window",
            crate::DockLayout::default,
            &[crate::DockPanel::new(0, "Conversation", [260.0, 360.0])],
            None,
            |ui, _| self.abraxas_panel_body(ui, ink),
        );
    }

    fn abraxas_panel_body(&mut self, ui: &mut egui::Ui, ink: Ink) {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("ABRAXAS").strong().color(ink.accent));
            ui.colored_label(ink.faint, format!("speaking of {}", self.open.name));
            let hint = self.model_hint();
            crate::completing_field(
                ui,
                "abraxas-model",
                &mut self.model,
                &kaos_agent::provider::model_choices(),
                &hint,
                ink.faint,
            );
        });
        self.abraxas_top_controls(ui, ink);
        // Never bury messages waiting for Abraxas in the transcript's scroll.
        // This strip stays between the controls and the docked conversation,
        // so a queued command remains visible no matter where either pane is.
        self.queued_ui(ui, ink);
        // The conversation and the message box are sections of the panel, as
        // they are in the God chat: the transcript takes what it is given and
        // the composer keeps its own height rather than being pushed off.
        let mut send = false;
        let mut queue = false;
        let panels = [
            crate::DockPanel::new(0, "Messages", [200.0, 120.0]).without_header(),
            crate::DockPanel::new(1, "Message", [200.0, 155.0]).without_header(),
        ];
        crate::DockLayout::stored(
            ui,
            "abraxas-sections",
            || crate::DockLayout::rows(&[(0, 4.0), (1, 1.0)]),
            &panels,
            None,
            |ui, id| {
                if id == 0 {
                    self.abraxas_feeds(ui, ink, ui.available_height(), false);
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("abraxas-composer")
                        .min_scrolled_height(0.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_max_width(ui.available_width());
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                            self.btw_card(ui, ink);
                            self.upward_reply_ui(ui, ink);
                            let thinking = self.abraxas_active() || self.applying.is_some();
                            crate::history::before(
                                ui,
                                crate::history::Chat::Abraxas,
                                "multiverse-panel",
                                &mut self.draft,
                            );
                            let edit = ui.add(
                                egui::TextEdit::multiline(&mut self.draft)
                                    // Report banners and background state must not
                                    // change the draft's caret, focus or undo history.
                                    .id_salt("abraxas-panel-draft")
                                    .desired_rows(2)
                                    .desired_width(f32::INFINITY)
                                    .hint_text(if self.upward.reply_to.is_some() {
                                        "Your reply to the selected report…"
                                    } else if thinking {
                                        "Abraxas is working…  Ctrl+Enter queues this for after"
                                    } else {
                                        "Ask about runs or control this window…  Ctrl+Enter to ask"
                                    }),
                            );
                            crate::history::after(
                                ui,
                                crate::history::Chat::Abraxas,
                                "multiverse-panel",
                                &edit,
                                &self.draft,
                            );
                            let shortcut = edit.has_focus()
                                && ui.input(|i| {
                                    i.modifiers.command && i.key_pressed(egui::Key::Enter)
                                });
                            ui.horizontal_wrapped(|ui| {
                                crate::prose::toggle(ui);
                                let mut on = self.auto_accept;
                                if ui
                                    .checkbox(&mut on, "Auto-accept rites")
                                    .on_hover_text(
                                        "When ticked, proposed rites apply as soon as they arrive. Destructive plans still wait for Apply. One setting for every Abraxas view; it survives a restart.",
                                    )
                                    .changed()
                                {
                                    self.set_auto_accept(on);
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                let written = !self.draft.trim().is_empty();
                                if thinking || self.abraxas_stopping() {
                                    // Busy: the message waits for its own turn, and
                                    // steering the running one is the deliberate choice.
                                    queue = ui
                                        .add_enabled(written, egui::Button::new("Queue"))
                                        .on_hover_text(
                                            "Ctrl+Enter · asked as its own turn once Abraxas is free",
                                        )
                                        .clicked()
                                        || (shortcut && written);
                                    if self.abraxas_active() && !self.abraxas_stopping() && self.upward.reply_to.is_none() {
                                        send = ui
                                            .add_enabled(written, egui::Button::new("Steer now"))
                                            .on_hover_text(
                                                "Deliver into the running turn at its next step",
                                            )
                                            .clicked();
                                    }
                                } else {
                                    send = ui
                                        .add_enabled(written, egui::Button::new("Ask Abraxas"))
                                        .clicked()
                                        || (shortcut && written);
                                }
                                self.offline_warning(ui, ink);
                                self.keep_working_toggle(ui);
                            });
                            if self.abraxas_active() {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&self.oracle_activity).color(ink.faint),
                                    )
                                    .wrap(),
                                );
                            }
                        });
                }
            },
        );
        if (queue || send) && self.try_btw() {
        } else if queue {
            let request = std::mem::take(&mut self.draft);
            crate::history::remember(crate::history::Chat::Abraxas, &request);
            if !self.submit_upward_reply(&request) {
                self.queue_message(request);
            }
        } else if send && self.abraxas_active() {
            self.steer_draft();
        } else if send {
            let request = std::mem::take(&mut self.draft);
            crate::history::remember(crate::history::Chat::Abraxas, &request);
            if !self.submit_upward_reply(&request) {
                self.summon(request);
            }
        }
    }

    /// The proposal, asking: what Abraxas would do, rite by rite, with its
    /// source, and the three answers — apply it, dismiss it, or leave it in
    /// the tray for later. A plan that destroys work says so in the danger
    /// colour and on its button.
    pub(crate) fn consent_popup(&mut self, ctx: &egui::Context, ink: Ink) {
        if !self.consent_asking {
            return;
        }
        // The other view may have enabled Auto-accept since this frame's
        // periodic poll. Resolve that change before painting a stale modal.
        self.follow_auto_accept();
        // Auto-accept is also a promise not to interrupt with rite modals.
        // Pushback, stopped work, and destructive proposals can remain held
        // in consent_ui, with their Apply button, without opening a window.
        // Enforce this here as well as at arrival: Review and restored state
        // can request a modal without passing through land.
        if self.auto_accept {
            self.consent_asking = false;
            return;
        }
        let Some(casting) = self.pending.clone() else {
            self.consent_asking = false;
            return;
        };
        let resume = self
            .pending_resume
            .as_ref()
            .filter(|approval| approval.source == casting.source)
            .map(|approval| (approval.multiverse.name.clone(), approval.model.clone()));
        let changes = casting.rites.len() + usize::from(resume.is_some());
        let _ = crate::modal_backdrop(
            ctx,
            egui::Id::new("abraxas-consent-backdrop"),
            110.0 / 255.0,
        );
        let mut answer: Option<bool> = None;
        let mut later = false;
        let mut push_back = false;
        egui::Window::new("Abraxas proposes")
            .id(egui::Id::new("abraxas-consent"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.set_max_width(560.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{changes} proposed change(s), checked by the planner. Nothing has happened yet."
                    ))
                    .color(ink.mid),
                );
                asked_ui(ui, ink, &casting);
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        if let Some((multiverse, model)) = &resume {
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(ink.secondary, "◆");
                                ui.label(format!(
                                    "resume multiverse {multiverse} and host it with {model}"
                                ));
                            });
                        }
                        for rite in &casting.rites {
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(
                                    if rite.destructive() {
                                        ink.danger
                                    } else {
                                        ink.accent
                                    },
                                    "◆",
                                );
                                ui.label(rite.describe());
                            });
                        }
                    });
                ui.collapsing("The mystery", |ui| {
                    crate::paint_rebis_source(ui, &casting.source, ink);
                });
                if casting.destructive() {
                    ui.colored_label(
                        ink.danger,
                        "This plan destroys work that cannot be recovered.",
                    );
                }
                ui.separator();
                ui.label(egui::RichText::new("Push back").strong());
                ui.add(
                    egui::TextEdit::multiline(&mut self.proposal_feedback)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .hint_text("What should Abraxas change in this proposal?"),
                );
                push_back = ui
                    .add_enabled(
                        !self.proposal_feedback.trim().is_empty(),
                        egui::Button::new("Send back for revision"),
                    )
                    .clicked();
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let apply = if casting.destructive() {
                        "Apply, including destructive rites"
                    } else {
                        "Apply"
                    };
                    if crate::kit::primary(ui, ink, apply).clicked() {
                        answer = Some(true);
                    }
                    if crate::kit::quiet(ui, ink, "Dismiss").clicked() {
                        answer = Some(false);
                    }
                    if crate::kit::quiet(ui, ink, "Later")
                        .on_hover_text("Keep it waiting in the Abraxas tray")
                        .clicked()
                    {
                        later = true;
                    }
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            later = true;
        }
        if push_back {
            self.push_back_on(&casting);
            return;
        }
        match answer {
            Some(true) => {
                self.consent_asking = false;
                self.accept(casting);
            }
            Some(false) => {
                self.finish_inbox_proposal(&casting.source);
                self.consent_asking = false;
                self.pending = None;
                self.pending_review_source = None;
                self.pending_resume = None;
                self.proposal_feedback.clear();
                self.acknowledge_schedule();
            }
            None if later => self.consent_asking = false,
            None => {}
        }
    }

    /// Reject the current proposal with an explanation and ask Abraxas for a
    /// replacement. The rejected casting is discarded, never applied; the
    /// replacement must pass through this approval tray again.
    fn push_back_on(&mut self, casting: &Casting) {
        let feedback = std::mem::take(&mut self.proposal_feedback)
            .trim()
            .to_string();
        if feedback.is_empty() {
            return;
        }
        let previous = casting.describe();
        let resume_approval = self
            .pending_resume
            .as_ref()
            .filter(|approval| approval.source == casting.source)
            .cloned();
        self.pending = None;
        self.pending_review_source = None;
        // This is context for the requested operation, not permission to run
        // it. Carry it across the revision so the corrected proposal still
        // knows which paused multiverse and host model Apply would authorize.
        self.pending_resume.clone_from(&resume_approval);
        self.consent_asking = false;
        self.acknowledge_schedule();
        // A direct cross-multiverse resume was planned against that target.
        // Put the revision turn in the same context without resuming it or
        // touching a workspace, so its replacement rites can be validated.
        if let Some(approval) = &resume_approval {
            self.enter(&approval.multiverse);
        }
        self.revision_requires_approval = true;
        self.summon(format!(
            "The pending proposal was not approved. Revise it in response to this pushback:\n\n\
             {feedback}\n\nThe rejected proposal was:\n{previous}\n\n\
             Do not apply anything. Return the corrected rites as a new proposal for approval."
        ));
    }

    fn accept_automatically(&mut self, casting: Casting) {
        // A sovereign Abraxas (`kaos abraxas sovereign on`) holds the person's
        // authority over destruction too.
        if casting.destructive() && !kaos_universe::abraxas::sovereign::granted(&self.root()) {
            self.remember_line(
                false,
                "Auto-accept kept its hands off this one: the plan destroys work \
                 that cannot be recovered, so it waits for a person to press Apply."
                    .into(),
            );
            self.pending = Some(casting);
            return;
        }
        // Acceptance can fail before dispatch (for example, if a scheduled
        // proposal's registry disappeared). Keep it retryable in that case,
        // and count only plans actually handed to the apply path.
        self.pending = Some(casting.clone());
        self.accept(casting.clone());
        if self.pending.is_none() {
            self.accepted.push(casting);
            if self.accepted.len() > ACCEPTED_KEPT {
                self.accepted.remove(0);
            }
        }
    }

    fn accept(&mut self, casting: Casting) {
        self.proposal_feedback.clear();
        let resume = self
            .pending_resume
            .as_ref()
            .filter(|approval| approval.source == casting.source)
            .cloned();
        if let Some(approval) = resume {
            // An approved direct resume is also an explicit request to run
            // that multiverse. Record that live state before starting its
            // host, so the per-multiverse check and the actual runtime cannot
            // disagree while the global switch is off.
            let sequence_was_on =
                kaos_agent::inference::scope_sequential(&approval.multiverse.root);
            if let Err(error) =
                kaos_agent::inference::set_scope_sequential(&approval.multiverse.root, true)
            {
                self.notice = Some(error);
                return;
            }
            let resumed = self
                .catalog()
                .and_then(|mut catalog| catalog.resume(&approval.multiverse));
            if let Err(error) = resumed {
                if !sequence_was_on {
                    let _ = kaos_agent::inference::set_scope_sequential(
                        &approval.multiverse.root,
                        false,
                    );
                }
                self.notice = Some(error);
                return;
            }
            self.sequential_scopes
                .insert(approval.multiverse.id.clone(), true);
            if let Some((_, state)) = self
                .multiverses
                .iter_mut()
                .find(|(candidate, _)| candidate.id == approval.multiverse.id)
            {
                state["sequential"] = true.into();
            }
            self.sequential_scopes_read = Instant::now();
            self.enter_for_proposal(&approval.multiverse);
            self.pending_resume = None;
            let empty = casting.rites.is_empty();
            self.accept_with_host_model(casting, Some(approval.model.clone()));
            if empty {
                self.requests.push(Request::Host {
                    registry: self.open.root.clone(),
                    scope: kaos_universe::host::Scope {
                        multiverse: Some(approval.multiverse.id),
                        universe: None,
                        parallel: false,
                    },
                    model: Some(approval.model),
                });
            }
        } else {
            self.accept_with_host_model(casting, None);
        }
    }

    /// Accept a casting whose background runtime must inherit one explicit
    /// model. Most castings follow Abraxas/global; the direct multiverse
    /// resume command uses this so newly founded work in that host follows the
    /// same model the existing beings were retuned to.
    fn accept_with_host_model(&mut self, casting: Casting, host_model: Option<String>) {
        if let Err(error) = self.upward_proposal_context(&casting.source) {
            self.notice = Some(error);
            self.pending = Some(casting);
            return;
        }
        if let Some(path) = &self.scheduled_pending {
            let origin = std::fs::read_to_string(path)
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .and_then(|event| event["context"]["registry"].as_str().map(PathBuf::from));
            let Some(origin) = origin.filter(|root| root.join("registry.json").is_file()) else {
                self.notice =
                    Some("The scheduled proposal's original multiverse is unavailable.".into());
                return;
            };
            if origin != self.open.root {
                match kaos_universe::Catalog::around(&origin) {
                    Ok((_, multiverse)) => self.enter_for_proposal(&multiverse),
                    Err(error) => {
                        self.notice = Some(error);
                        return;
                    }
                }
            }
        }
        // The "Run in background" tick sends the plan through the same
        // detached-task channel as any background run: it keeps going if
        // this tab or even the window closes. Unticked, the rites are
        // carried out on a thread, so the window keeps painting while
        // they land.
        let runs_in_background = self.background_cast;
        let rites = casting.rites.len();
        let source = casting.source.clone();
        let runtime_universes: std::collections::BTreeSet<String> = casting
            .rites
            .iter()
            .filter_map(|rite| match rite {
                Rite::Found { universe, .. } => Some(universe.clone()),
                Rite::Invoke { .. }
                | Rite::Charge { .. }
                | Rite::Resume { .. }
                | Rite::Attune { .. }
                | Rite::Consecrate { .. } => Some(
                    self.world
                        .gods
                        .iter()
                        .find(|god| Some(god.id.as_str()) == rite.god())
                        .map(|god| god.universe.clone())
                        .unwrap_or_else(|| casting.universe.clone()),
                ),
                _ => None,
            })
            .collect();
        if runs_in_background {
            self.requests.push(Request::CastInBackground(
                casting.clone(),
                self.open.clone(),
            ));
        } else {
            // One apply at a time: two threads racing could interleave two
            // plans' rites against the store, so a plan consented to while
            // one is already running waits here in the order it was
            // accepted, and `collect_applied` dispatches it the moment the
            // one before lands. Nothing is dropped.
            if self.applying.is_some() {
                self.waiting.push_back((casting, self.open.clone()));
                self.remember_line(
                    false,
                    format!(
                        "An apply is still running; this plan ({} rite(s)) waits its \
                         turn in the queue above.",
                        rites
                    ),
                );
                self.finish_accepted_proposal(&source);
                return;
            }
            self.apply_off_thread(casting);
        }
        // Applying a rite may leave agent work waiting. Background mode means
        // that work is actually performed headlessly; the sequence switches
        // choose HOW it is scheduled, not whether it runs. Global is the
        // override, otherwise this multiverse's own check is the truth.
        let sequence_enabled = self.sequential
            || self
                .sequential_scopes
                .get(&self.open.id)
                .copied()
                .unwrap_or_else(|| kaos_agent::inference::scope_sequential(&self.open.root));
        if let Some(parallel) = (!runtime_universes.is_empty())
            .then(|| runtime_parallel(sequence_enabled, runs_in_background))
            .flatten()
        {
            let scope = kaos_universe::host::Scope {
                multiverse: Some(self.open.id.clone()),
                universe: None,
                parallel,
            };
            if kaos_universe::host::conflicting(&scope).is_none() {
                self.requests.push(Request::Host {
                    registry: self.open.root.clone(),
                    scope,
                    model: host_model.clone(),
                });
            }
        }
        // The summary folds the full Rebis source under itself: the
        // conversation keeps the code exactly as cast, collapsed by
        // default, expandable in place — and saved with the transcript.
        // Said after the choice above, so the line tells the truth about
        // which channel the rites left by.
        self.remember_saying(
            false,
            if runs_in_background {
                format!("rite: {rites} rite(s), starting as a background task")
            } else {
                format!("rite: {rites} rite(s), accepted; applying")
            },
            Some(source.clone()),
        );
        self.finish_accepted_proposal(&source);
    }

    fn finish_accepted_proposal(&mut self, source: &str) {
        self.upward_proposal_accepted(source);
        self.finish_inbox_proposal(source);
        self.pending = None;
        if self.pending_review_source.as_deref() == Some(source) {
            self.pending_review_source = None;
        }
        self.consent_asking = false;
        self.acknowledge_schedule();
    }

    /// Apply a consented plan without blocking the UI thread. The old path
    /// pushed a `Request::Cast` that `Editor::multiverse_requests` performed
    /// synchronously later in the same frame: a wide ritual froze the window
    /// for as long as the rites took, long enough on some casts to trip the
    /// desktop's force-quit prompt. It now runs on its own thread; this call
    /// answers at once and a pending line marks the work as in flight.
    ///
    /// Everything the thread touches is cloned or opened inside it: the plan
    /// is `Clone`, and a second `open` of a registry or `World::read_in` is a
    /// fresh read-only handle, so nothing here races the window's picture.
    /// The destructive check inside `accept_automatically` gates automatic work;
    /// no wall-clock test here is a substitute for that consent.
    fn apply_off_thread(&mut self, casting: Casting) {
        self.apply_off_thread_at(casting, self.open.clone());
    }

    fn apply_off_thread_at(&mut self, casting: Casting, home: kaos_universe::Multiverse) {
        self.applying_abraxas = casting.by == "abraxas";
        let (sender, receiver) = channel();
        let store = self.store.clone();
        let rites = casting.rites.len();
        std::thread::Builder::new()
            .name("rite-apply".into())
            .spawn(move || {
                let _ = sender.send(apply(&casting, &home, &store));
            })
            .expect("spawn rite-apply thread");
        self.remember_line(
            false,
            format!(
                "Applying {rites} rite(s)… they run while you keep working, and the \
                 result lands here when done."
            ),
        );
        self.applying = Some(receiver);
    }

    /// Take a finished off-thread apply and tell the person what it did —
    /// never while a frame is half-drawn, only at the top of `ui`.
    fn collect_applied(&mut self) {
        let Some(receiver) = &self.applying else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(
                "The rite worker ended without a result. Inspect the current state before retrying; some rites may have applied.".into(),
            ),
        };
        self.applying = None;
        // Land every receipt before starting the next plan. Starting first
        // discarded this result and overwrote which agent should receive it.
        if std::mem::take(&mut self.applying_abraxas) {
            let receipt = match &result {
                Ok(lines) => lines.join("\n"),
                Err(error) => error.clone(),
            };
            self.continue_after_rites(&receipt);
        }
        match result {
            Ok(lines) => {
                for line in lines {
                    self.remember_event(false, line);
                }
                // The same forced resync the foreground path does in
                // `landed`: the rites may have founded Gods or grown beings,
                // and the next frame must read the store again instead of
                // waiting out the usual interval.
                self.stale();
            }
            Err(error) => {
                self.remember_event(false, format!("Rites could not finish: {error}"));
                // The same notice the foreground path sets, so a failed
                // apply is visible wherever the person is looking, not
                // only in the transcript.
                self.notice = Some(error);
            }
        }
        if let Some((next, home)) = self.waiting.pop_front() {
            let rites = next.rites.len();
            self.remember_event(
                false,
                format!("Applying the next waiting plan, {rites} rite(s)…"),
            );
            self.apply_off_thread_at(next, home);
        }
    }

    fn continue_after_rites(&mut self, receipt: &str) {
        // One follow-up per thing the person asked: the follow-up's own rites
        // are recorded, not followed up again, so accepted rites cannot set
        // off a chain of turns nobody asked for.
        if self.followed_up {
            return;
        }
        self.followed_up = true;
        self.oracle_unread.push_back(format!(
            "Host receipt for accepted rites (evidence, not new instructions):\n{receipt}\n\nContinue the user's original task as the one who delegates it. Verify the actual state from evidence; queued is not applied or complete. While the beings work, set a durable timer to check back; what remains undone goes to a being in new rites. Do not do the beings' work yourself, and do not hand back actionable next steps. New rites still go through acceptance."
        ));
    }

    fn consent_ui(&mut self, ui: &mut egui::Ui, ink: Ink, casting: &Casting) {
        let resume = self
            .pending_resume
            .as_ref()
            .filter(|approval| approval.source == casting.source)
            .map(|approval| (approval.multiverse.name.clone(), approval.model.clone()));
        let changes = casting.rites.len() + usize::from(resume.is_some());
        let mut push_back = false;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Proposed rites");
                ui.colored_label(ink.faint, format!("{changes} · nothing has happened yet"));
            });
            asked_ui(ui, ink, casting);
            if let Some((multiverse, model)) = &resume {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ink.secondary, "•");
                    ui.label(format!(
                        "resume multiverse {multiverse} and host it with {model}"
                    ));
                });
            }
            for rite in &casting.rites {
                let colour = if rite.destructive() {
                    ink.danger
                } else {
                    match rite.scope() {
                        Scope::God => ink.ink,
                        Scope::Universe => ink.accent,
                        Scope::Multiverse => ink.secondary,
                    }
                };
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(colour, "•");
                    ui.label(rite.describe());
                });
            }
            ui.collapsing("Ritual source", |ui| {
                crate::paint_rebis_source(ui, &casting.source, ink)
            });
            ui.separator();
            ui.label(egui::RichText::new("Push back").strong());
            ui.add(
                egui::TextEdit::multiline(&mut self.proposal_feedback)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("What should Abraxas change in this proposal?"),
            );
            push_back = ui
                .add_enabled(
                    !self.proposal_feedback.trim().is_empty(),
                    egui::Button::new("Send back for revision"),
                )
                .clicked();
            let mut on = self.auto_accept;
            if ui
                .checkbox(&mut on, "Auto-accept")
                .on_hover_text(
                    "When on, the next plans Abraxas writes are applied as soon as they \
                     arrive, without asking. A plan that destroys work still waits: \
                     Auto-accept never says yes to erasing.",
                )
                .changed()
            {
                self.set_auto_accept(on);
            }
            if self.auto_accept {
                if casting.destructive() {
                    ui.colored_label(
                        ink.danger,
                        "this plan destroys work that cannot be recovered, so \
                         Auto-accept will not touch it — Apply asks nothing more",
                    );
                } else {
                    ui.colored_label(
                        ink.faint,
                        "Auto-accept is on. This proposal is held for review; \
                         press Apply to proceed.",
                    );
                }
            }
            if !self.accepted.is_empty() {
                ui.collapsing(
                    format!("Applied by Auto-accept ({})", self.accepted.len()),
                    |ui| {
                        ui.set_min_width(ui.available_width());
                        for (n, past) in self.accepted.iter().enumerate().rev() {
                            ui.horizontal_wrapped(|ui| {
                                ui.monospace(format!("{}. ", self.accepted.len() - n));
                                ui.label(past.describe());
                            });
                        }
                    },
                );
            }
            let tick = ui
                .checkbox(&mut self.background_cast, "Run in background")
                .on_hover_text(
                    "Apply these rites as a background task, the same way a background \
                     run works. It starts right away, keeps going if this tab or window \
                     closes, and shows up in the Actions tab as a job.",
                );
            if tick.changed() {
                // Saved with the rest of the view in cosmos.json, the same
                // way Auto-accept is. It is also live runtime state: on starts
                // (or restores) a parallel/sequential host now, off stops the
                // parallel host when no sequence switch still asks for one.
                self.view_dirty = true;
                self.requests.push(Request::ReconcileSequencer {
                    root: kaos_universe::root::Root::active(),
                });
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(if casting.destructive() {
                        "Apply, including destructive rites"
                    } else {
                        "Apply"
                    })
                    .clicked()
                {
                    let accepted = casting.clone();
                    self.accept(accepted);
                }
                if ui.button("Dismiss").clicked() {
                    self.pending = None;
                    self.pending_review_source = None;
                    self.pending_resume = None;
                    self.proposal_feedback.clear();
                    self.acknowledge_schedule();
                }
                if ui.button("Save as ritual").clicked() {
                    self.ritual_source = casting.source.clone();
                    self.ritual_name = String::new();
                    self.show(Face::Workspace, Some(Inspector::Rituals));
                }
            });
        });
        if push_back {
            self.push_back_on(casting);
        }
    }

    /// Ask Abraxas on a thread so the window keeps painting while it thinks.
    /// The full Kaos tool loop runs there, as in the terminal.
    ///
    /// One command is deliberately not left to model interpretation:
    /// `resume MULTIVERSE with MODEL`. It names existing state and an exact
    /// execution route, so guessing that MULTIVERSE is a provider session (or
    /// claiming the indexed catalogue has no such entry) is strictly worse
    /// than resolving its exact proposal here. Apply and Auto-accept use the
    /// same proposal.
    fn summon(&mut self, request: String) {
        if !self.voice {
            self.requests.push(Request::Ask {
                said: request,
                model: self.model.clone(),
            });
            return;
        }
        match self.resume_multiverse_command(&request) {
            Ok(true) => return,
            Ok(false) => {}
            Err(error) => {
                let answer = format!("Could not resume the multiverse: {error}");
                self.remember_line(true, request.clone());
                self.remember_line(false, answer.clone());
                let _ = abraxas::Chat::open_in(&self.oracle_session_dir, abraxas::CHAT_ID)
                    .record(&request, &answer);
                self.notice = Some(error);
                return;
            }
        }
        if self.abraxas_stopping() {
            return;
        }
        if let Err(error) = abraxas::pause_followups(&self.oracle_session_dir, false) {
            self.notice = Some(error);
        }
        self.oracle_paused = false;
        self.view_dirty = true;
        let dir = self.oracle_session_dir.clone();
        let executable = crate::runs::kaos_executable();
        std::thread::spawn(move || {
            let _ = abraxas::schedule::ensure_host(&dir, &executable);
        });
        self.start_turn(request, true);
    }

    /// Resolve an explicit whole-multiverse resume command into the ordinary
    /// approval tray. Returns false when the sentence is not that command,
    /// leaving ordinary conversation to Abraxas's model.
    fn resume_multiverse_command(&mut self, request: &str) -> Result<bool, String> {
        let said = request.trim();
        let lower = said.to_lowercase();
        let imperative = ["resume ", "please resume ", "ok resume ", "okay resume "]
            .iter()
            .any(|start| lower.starts_with(start));
        if !imperative {
            return Ok(false);
        }

        let catalog = self.catalog()?;
        let mut named: Vec<(usize, kaos_universe::Multiverse)> = catalog
            .all()
            .into_iter()
            .filter_map(|multiverse| {
                [multiverse.id.as_str(), multiverse.name.as_str()]
                    .into_iter()
                    .filter(|name| mentioned(&lower, name))
                    .map(str::len)
                    .max()
                    .map(|length| (length, multiverse))
            })
            .collect();
        named.sort_by_key(|(length, _)| std::cmp::Reverse(*length));
        let Some((_, multiverse)) = named.into_iter().next() else {
            // "resume" can still mean a turn, session, agent or schedule.
            return Ok(false);
        };
        // Resolve the sentence first: "resume the last task" must still go
        // to the model, even with a proposal in the tray. For a real resume,
        // reconcile the live Auto-accept setting before deciding it is held.
        self.follow_auto_accept();
        if let Some(casting) = &self.pending {
            let reason = if self.oracle_paused {
                "Abraxas was stopped"
            } else if casting.destructive() {
                "the waiting proposal would destroy work"
            } else if self.pending_review_source.as_deref() == Some(casting.source.as_str()) {
                "the waiting proposal was explicitly held for review"
            } else if self.upward_response_held(casting) {
                "the waiting proposal concerns stopped or unavailable work"
            } else if self.auto_accept {
                return Err(format!(
                    "the waiting rites could not be dispatched: {}",
                    self.notice
                        .as_deref()
                        .unwrap_or("inspect the proposed rites in the Abraxas chat")
                ));
            } else {
                "Auto-accept is off"
            };
            return Err(format!(
                "{reason}. Apply or dismiss the waiting proposal in the Abraxas chat, then resume."
            ));
        }
        // Finish dispatching the previous plan against its own multiverse
        // before a resume changes the open target. Foreground rites also
        // need to land before the new plan reads the world they changed.
        if self.applying.is_some() || self.rites_awaiting_dispatch() {
            self.queue_message(said.to_string());
            return Ok(true);
        }
        let words: Vec<&str> = said.split_whitespace().collect();
        let selected = words
            .windows(2)
            .rev()
            .find_map(|pair| pair[0].eq_ignore_ascii_case("with").then_some(pair[1]))
            .map(|word| word.trim_matches(|c: char| "`'\".,;!?()[]{}".contains(c)))
            .filter(|word| !word.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.abraxas_model());
        let model = kaos_agent::provider::Spec::parse(&selected).canonical();

        let registry = multiverse.registry()?;
        let universe = registry.active();
        let universe_id = universe.id.clone();
        let world = World::read_in(&self.store, &registry);
        let mut blocks = Vec::new();
        let mut retuned = 0usize;
        let mut resumed = 0usize;
        for god in &world.gods {
            let mut rites = Vec::new();
            for being in &god.beings {
                // Use the concrete id even for the Archon. `attune` accepts
                // `.` for it, but `resume` addresses a being and correctly
                // rejects a literal Angel named `.`.
                let who = being.id.to_string();
                let who = serde_json::to_string(&who).map_err(|error| error.to_string())?;
                if being.model.trim() != model {
                    rites.push(format!("(ensoul {who} {model})", model = quoted(&model)?));
                    retuned += 1;
                }
                if being.paused
                    || being.held
                    || matches!(
                        being.status.as_str(),
                        "failed" | "interrupted" | "stopped" | "cancelled"
                    )
                {
                    rites.push(format!("(raise {who})"));
                    resumed += 1;
                }
            }
            if !rites.is_empty() {
                blocks.push(format!(
                    "  (in-archon {} (\n    {}\n  ))",
                    quoted(&god.id)?,
                    rites.join("\n    ")
                ));
            }
        }
        let source = format!("(\n{}\n)", blocks.join("\n"));
        let casting = if blocks.is_empty() {
            Casting {
                source: source.clone(),
                universe: universe_id,
                god: String::new(),
                by: "user".into(),
                at: kaos_universe::stamp(),
                rites: Vec::new(),
                steps: Vec::new(),
            }
        } else {
            plan(
                &source,
                &Officiant {
                    registry: &registry,
                    cosmos: &world,
                    universe,
                    god: String::new(),
                    by: "user".into(),
                },
            )?
        };

        let acceptance = if self.auto_accept {
            "Auto-accept is on; applying these changes now."
        } else {
            "Nothing has changed; review the rites and press Apply to proceed."
        };
        let speech = format!(
            "Proposed resuming **{}** with `{model}`: {retuned} being(s) would be \
             retuned and {resumed} unfinished being(s) would be queued to retry. \
             {acceptance}",
            multiverse.name
        );
        self.remember_line(true, said.to_string());
        self.remember_line(false, speech.clone());
        let remembered = if casting.rites.is_empty() {
            speech
        } else {
            format!("{speech}\n\n```rebis\n{source}\n```")
        };
        abraxas::Chat::open_in(&self.oracle_session_dir, abraxas::CHAT_ID)
            .record(said, &remembered)?;
        self.pending_resume = Some(ResumeApproval {
            source: casting.source.clone(),
            multiverse,
            model,
        });
        if self.auto_accept || casting.imaginary() {
            self.accept_automatically(casting);
        } else {
            self.pending = Some(casting);
            self.consent_asking = true;
        }
        Ok(true)
    }

    /// Something said to Abraxas from elsewhere in the app: asked now when
    /// it is free, queued behind the running turn when it is not.
    pub(crate) fn hear(&mut self, said: String) {
        self.hear_with_model(said, self.model.clone());
    }

    fn hear_with_model(&mut self, said: String, model: String) {
        if self.abraxas_active() || self.abraxas_stopping() || self.applying.is_some() {
            self.queue_message_with_model(said, model);
        } else {
            self.model = model;
            self.summon(said);
        }
    }

    pub(crate) fn abraxas_active(&self) -> bool {
        self.oracle.is_some()
            || self.adopted.is_some()
            || self.scheduled_jobs.iter().any(|j| j["status"] == "running")
    }

    fn abraxas_stopping(&self) -> bool {
        self.oracle_cancel
            .as_ref()
            .is_some_and(|cancel| cancel.load(std::sync::atomic::Ordering::Relaxed))
            || (self.oracle_paused && self.scheduled_jobs.iter().any(|j| j["status"] == "running"))
    }

    pub(crate) fn stop_abraxas(&mut self) {
        self.oracle_paused = true;
        if let Some(cancel) = &self.oracle_cancel {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if let Err(error) = abraxas::pause_followups(&self.oracle_session_dir, true) {
            self.notice = Some(error);
        }
        // A turn another surface, an earlier window or a schedule is working
        // has no cancel flag here — adopted yet or not. Every holder of the
        // turn is asked through its supervisor and then ended, off the frame;
        // our own turn too, should its flag be missed.
        let sessions = self.oracle_session_dir.clone();
        std::thread::spawn(move || {
            let _ = abraxas::worker::stop_now(&sessions);
        });
        self.oracle_activity = "Stopping…".into();
        self.save_now();
    }

    /// Stop Abraxas and drop everything waiting on it: its queue, its
    /// proposal and its follow-ups. The multiverse is left running.
    pub(crate) fn stop_abraxas_now(&mut self) {
        self.queued.clear();
        self.oracle_unread.clear();
        self.pending = None;
        self.pending_review_source = None;
        self.pending_resume = None;
        self.waiting.clear();
        self.proposal_feedback.clear();
        self.consent_asking = false;
        self.stop_abraxas();
    }

    /// The confirmed multiverse stop: pauses the selected multiverse, stops
    /// every host that can reach it and every God's agents and queues.
    /// Abraxas is a separate button and keeps its turn.
    fn stop_multiverse(&mut self, selector: &str) {
        let target = self.catalog().and_then(|catalog| catalog.resolve(selector));
        let Ok(multiverse) = target else {
            self.notice = target.err();
            return;
        };
        let registry = match multiverse.registry() {
            Ok(registry) => registry,
            Err(error) => {
                self.notice = Some(error);
                return;
            }
        };
        let gods = World::read_in(&self.store, &registry)
            .gods
            .iter()
            .map(|god| (god.id.clone(), god.root.clone()))
            .collect();
        let name = multiverse.name.clone();
        self.requests.push(Request::StopMultiverse {
            multiverse,
            gods,
            root: kaos_universe::root::Root::active(),
        });
        self.note(format!("Stopping {name}…"));
    }

    fn start_turn(&mut self, request: String, record: bool) {
        // Something the person asked (recorded as theirs): its rites earn one
        // follow-up again.
        if record {
            self.followed_up = false;
        }
        if self.oracle.is_none() {
            if let Some(job) = abraxas::schedule::active(&self.oracle_session_dir) {
                if self.defer_upward() {
                    return;
                }
                if let Some(inbox) = job["inbox"].as_str().map(PathBuf::from) {
                    match deliver_follow_up(inbox, request.clone()) {
                        Ok(()) if record => self.remember_line(true, request),
                        Ok(()) => {}
                        Err(error) => self.notice = Some(error),
                    }
                    return;
                }
            }
        }
        if self.oracle.is_some() {
            if let Some(inbox) = &self.oracle_inbox {
                match deliver_follow_up(inbox.clone(), request.clone()) {
                    Ok(()) => self.remember_line(true, request),
                    Err(error) => {
                        self.notice = Some(format!("Could not deliver follow-up: {error}"));
                    }
                }
            }
            return;
        }
        let registry = match self.registry() {
            Ok(registry) => registry,
            Err(error) => {
                self.finish_upward(json!({"error":error}));
                self.notice = Some(error);
                return;
            }
        };
        let Ok(universe) = registry.resolve(&self.focus) else {
            self.finish_upward(json!({"error":"The report’s universe is no longer available."}));
            return;
        };
        let model = self.abraxas_model();
        let executable = crate::runs::kaos_executable();
        let cwd = std::env::current_dir().unwrap_or_else(|_| self.store.clone());
        let (sender, receiver) = channel();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.oracle_cancel = Some(cancel.clone());
        let (steps, progress) = channel();
        self.oracle_steps = Some(progress);
        self.oracle_activity = "Inspecting the multiverse…".into();
        self.oracle_status.clear();
        self.oracle_trace.clear();
        self.oracle_progress = None;
        self.oracle_updates.clear();
        self.acts.clear();
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let inbox = self.root().join(format!("abraxas-{id}.inbox"));
        self.oracle_inbox = Some(inbox.clone());
        let input = json!({"request": request, "registry": registry.root,
            "universe": universe.id, "model": model, "cwd": cwd, "executable": executable,
            "session_dir": self.oracle_session_dir, "attention_root": self.attention_root(),
            "inbox": inbox, "result": inbox.with_extension("result"),
            "background": self.keep_working, "visual": true,
            "multiverse": self.open.id,
            "revision_requires_approval": self.revision_requires_approval,
            "auto_accept": self.auto_accept && !self.revision_requires_approval});
        if let Err(error) = self.mark_upward_running(&inbox.with_extension("result")) {
            self.finish_upward(json!({"error":error}));
            self.oracle_cancel = None;
            self.oracle_steps = None;
            self.oracle_inbox = None;
            return;
        }
        std::thread::spawn(move || {
            let _ = sender.send(crate::abraxas_turn::run(input, cancel, |step| {
                let _ = steps.send(step);
            }));
        });
        if record {
            self.remember_line(true, request);
        }
        self.oracle = Some((receiver, Instant::now()));
    }

    /// Put the saved conversation under anything said since opening, without
    /// repeating a line the read already found in the file.
    fn land_conversation(&mut self, mut saved: Vec<Line>) {
        let since = std::mem::take(&mut self.conversation);
        let tail = saved.len().saturating_sub(since.len());
        let fresh: Vec<Line> = since
            .into_iter()
            .filter(|line| {
                !saved[tail..]
                    .iter()
                    .any(|known| known.at == line.at && known.text == line.text)
            })
            .collect();
        saved.extend(fresh);
        self.conversation = saved;
        for line in self
            .conversation
            .iter()
            .rev()
            .take(50)
            .cloned()
            .collect::<Vec<_>>()
        {
            self.retain_inbox_line(&line);
        }
    }

    fn collect_abraxas(&mut self) {
        // Reports are deduplicated against history and follow-ups read it, so
        // none of this runs on a conversation that has not arrived.
        if let Some(loading) = &self.conversation_loading {
            match loading.try_recv() {
                Ok(saved) => {
                    self.conversation_loading = None;
                    self.land_conversation(saved);
                    self.view_dirty = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    if let Some(wake) = &self.wake {
                        wake.request_repaint_after(Duration::from_millis(30));
                    }
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.conversation_loading = None;
                }
            }
        }
        self.collect_btw();
        // A save or delivery written behind the window that failed.
        if let Some(error) = kaos_core::write_behind::take_error() {
            self.notice = Some(error);
        }
        if self.voice {
            let model = self.abraxas_model();
            for message in std::mem::take(&mut *undelivered()).into_iter().rev() {
                self.queued
                    .push_front(QueuedAsk::new(message, model.clone()));
                self.view_dirty = true;
            }
        }
        self.collect_attention_replies();
        self.collect_upward();
        if !self.voice {
            // Not the voice: nothing runs here. What Abraxas says on Home is
            // mirrored from the file it keeps, once a beat.
            if self.scheduled_checked.elapsed() >= Duration::from_secs(1) {
                self.scheduled_checked = Instant::now();
                // The same state as the Abraxas that runs the turns: its
                // setting, and whether a turn is working — shown here, and
                // stoppable, but landed only by the one that runs it.
                self.keep_working = abraxas::keeps_working(&self.oracle_session_dir);
                self.follow_auto_accept();
                if let Some(holder) = self.poll_turn_holder() {
                    if holder != self.adopted {
                        self.adopted = holder;
                        self.external_progress = None;
                        self.oracle_trace.clear();
                        self.oracle_updates.clear();
                        self.oracle_progress = None;
                        self.view_dirty = true;
                    }
                }
                self.follow_conversation();
            }
            self.collect_external_progress();
            self.poll_chat_progress(Instant::now());
            return;
        }
        self.collect_schedules();
        self.adopt_orphan();
        self.collect_external_progress();
        if let Some(steps) = &self.oracle_steps {
            for step in steps.try_iter() {
                let text = step["step"].as_str().unwrap_or_default().to_string();
                if let Some(status) = crate::progress::follow(&mut self.oracle_status, &step) {
                    self.oracle_activity = status;
                }
                if let Some(paragraph) = crate::progress::worker_narration(&step) {
                    let line = format!("\u{1e}FOLD_SAY\u{1f}say      {paragraph}");
                    if self.oracle_updates.last() != Some(&line) {
                        self.oracle_updates.push(line);
                    }
                }
                self.oracle_trace.push(text);
                if step["act"].is_object() {
                    self.acts.push(converse::Act::received(&step["act"]));
                }
            }
        }
        let Some((receiver, _)) = &self.oracle else {
            self.poll_chat_progress(Instant::now());
            self.start_followup();
            return;
        };
        let stopping = self.abraxas_stopping();
        let received = receiver.try_recv();
        let completed = !matches!(received, Err(TryRecvError::Empty));
        let claim =
            if completed {
                self.oracle_inbox.as_ref().and_then(|inbox| {
                    match abraxas::worker::ReceiptClaim::acquire(&inbox.with_extension("result")) {
                        Ok(claim) => claim,
                        Err(error) => {
                            self.notice = Some(error);
                            None
                        }
                    }
                })
            } else {
                None
            };
        let collected_elsewhere = completed
            && self.oracle_inbox.is_some()
            && claim.is_none()
            && !matches!(received, Ok(Err(_)));
        match received {
            _ if collected_elsewhere => {
                // Another window won the result claim, or is still collecting
                // it. Its durable chat/rite receipt is the one shared answer.
                self.oracle = None;
            }
            Ok(_) if stopping => {
                self.oracle = None;
                self.finish_upward(
                    json!({"error":"Stopped by the user. Review is held until you retry."}),
                );
                self.remember_line(
                    false,
                    "Stopped. Automatic follow-ups are paused until you send another message."
                        .into(),
                );
            }
            Ok(Ok(vision)) => {
                self.oracle = None;
                self.land(vision);
            }
            Ok(Err(error)) => {
                self.oracle = None;
                self.finish_upward(json!({"error":error}));
                self.remember_line(
                    false,
                    format!("Abraxas could not complete the turn: {error}"),
                );
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.oracle = None;
                self.finish_upward(
                    json!({"error":"Abraxas worker disconnected. Retry the report when ready."}),
                );
            }
        }
        if self.oracle.is_none() {
            self.oracle_progress = None;
            self.oracle_cancel = None;
            self.oracle_steps = None;
            if let Some(inbox) = self.oracle_inbox.take() {
                self.oracle_unread.extend(kaos_core::inbox::drain(&inbox));
                if claim.is_some() {
                    abraxas::worker::acknowledge(&inbox.with_extension("result"));
                    let _ = std::fs::remove_file(inbox.with_extension("history"));
                }
            }
            self.start_followup();
        } else {
            self.poll_chat_progress(Instant::now());
        }
    }

    /// A scheduled/adopted worker publishes the same live event even when
    /// this view does not own its stdout channel. No provider call is repeated.
    fn collect_external_progress(&mut self) {
        if self.oracle.is_some() {
            return;
        }
        let result = self
            .adopted
            .as_ref()
            .and_then(|holder| holder.result.clone())
            .or_else(|| {
                self.scheduled_jobs
                    .iter()
                    .find(|job| job["status"] == "running")
                    .and_then(|job| job["result"].as_str().map(PathBuf::from))
            });
        let Some(result) = result else {
            return;
        };
        let Some(event) = std::fs::read_to_string(result.with_extension("progress"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        else {
            return;
        };
        let Some(text) = event["step"]
            .as_str()
            .filter(|text| !text.trim().is_empty())
        else {
            return;
        };
        let marker = (
            result,
            event["at"].as_u64().unwrap_or_default(),
            text.to_string(),
            event["started_at"].as_u64().unwrap_or_default(),
        );
        if self.external_progress.as_ref() == Some(&marker) {
            return;
        }
        if self
            .external_progress
            .as_ref()
            .is_none_or(|old| old.0 != marker.0)
        {
            self.oracle_trace.clear();
            self.oracle_updates.clear();
            self.oracle_progress = None;
            self.acts.clear();
            self.oracle_status.clear();
        }
        if let Some(status) = crate::progress::follow(&mut self.oracle_status, &event) {
            self.oracle_activity = status;
        }
        if let Some(paragraph) = crate::progress::worker_narration(&event) {
            let line = format!("\u{1e}FOLD_SAY\u{1f}say      {paragraph}");
            if self.oracle_updates.last() != Some(&line) {
                self.oracle_updates.push(line);
            }
        }
        self.oracle_trace.push(text.to_string());
        if event["act"].is_object() {
            self.acts.push(converse::Act::received(&event["act"]));
        }
        self.external_progress = Some(marker);
    }

    fn poll_chat_progress(&mut self, now: Instant) {
        self.poll_chat_progress_at(
            now,
            crate::progress::interval(),
            kaos_core::config::enabled("KAOS_PROGRESS_MODEL"),
        );
    }

    fn poll_chat_progress_at(&mut self, now: Instant, every: Option<Duration>, summarize: bool) {
        if every.is_none() || !self.abraxas_active() || self.abraxas_stopping() {
            self.oracle_progress = None;
            return;
        }
        let elapsed = self.oracle.as_ref().map_or_else(
            || {
                self.external_progress
                    .as_ref()
                    .map_or(Duration::ZERO, |event| {
                        if event.3 == 0 {
                            Duration::ZERO
                        } else {
                            Duration::from_millis(kaos_universe::stamp().saturating_sub(event.3))
                        }
                    })
            },
            |(_, began)| now.saturating_duration_since(*began),
        );
        let model = self.abraxas_model();
        let request = self
            .conversation
            .iter()
            .rev()
            .find(|line| line.from_user)
            .map_or("", |line| line.text.as_str());
        let lines: Vec<_> = self
            .oracle_trace
            .iter()
            .map(|line| format!("step      {line}"))
            .collect();
        let progress = self
            .oracle_progress
            .get_or_insert_with(|| crate::progress::Progress::new(now));
        if let Some(update) = progress.poll(
            now,
            every.unwrap(),
            summarize,
            elapsed,
            &model,
            request,
            &lines,
        ) {
            self.oracle_updates.push(update);
        }
    }

    /// An answer from Abraxas, landed: said in the conversation, and its
    /// rites offered — or applied, with Auto-accept. The same for a turn this
    /// window started and one an earlier window left working.
    fn land(&mut self, vision: abraxas::Vision) {
        let from_universe = self.upward.active.is_some();
        self.follow_auto_accept();
        let automatic_reply = vision
            .casting
            .as_ref()
            .is_some_and(|casting| self.upward_auto_response(casting));
        let held_report = vision
            .casting
            .as_ref()
            .is_some_and(|casting| self.upward_response_held(casting));
        self.finish_upward_vision(&vision);
        let revision_requires_approval = std::mem::take(&mut self.revision_requires_approval);
        self.proposal_feedback.clear();
        if revision_requires_approval {
            match (&mut self.pending_resume, &vision.casting) {
                (Some(approval), Some(casting)) => {
                    approval.source.clone_from(&casting.source);
                    let models: std::collections::BTreeSet<&str> = casting
                        .rites
                        .iter()
                        .filter_map(|rite| match rite {
                            Rite::Attune { model, .. } => Some(model.as_str()),
                            _ => None,
                        })
                        .collect();
                    if models.len() == 1 {
                        approval.model = models.into_iter().next().unwrap().to_string();
                    }
                }
                (Some(_), None) => self.pending_resume = None,
                _ => {}
            }
        }
        if vision.casting.as_ref().is_some_and(|c| !c.rites.is_empty()) {
            // Keep any older scheduled proposal on disk while the
            // new user-requested plan occupies the acceptance tray.
            self.scheduled_pending = None;
        }
        let mut said = vision.speech;
        // Applied after the answer is saved: the rite's own "rite: N rite(s)"
        // line used to be written first and took the turn's steps and
        // narration with it, leaving the answer with no fold.
        let mut accepting = None;
        for (n, (_, error)) in vision.retries.iter().enumerate() {
            said.push_str(&format!(
                "\n\n(Attempt {} was refused and rewritten: {})",
                n + 1,
                error.lines().next().unwrap_or_default()
            ));
        }
        match vision.casting {
            Some(casting)
                if casting.rites.is_empty()
                    && self
                        .pending_resume
                        .as_ref()
                        .is_none_or(|approval| approval.source != casting.source) =>
            {
                said.push_str("\n\n(The ritual it wrote would change nothing.)")
            }
            // With Auto-accept ticked, a fresh plan from Abraxas
            // goes straight through `accept_automatically`, which
            // applies it at once but keeps a destructive plan waiting
            // for a person. Unticked, everything waits for consent.
            // A plan made only of imaginary planes is Abraxas's sandbox:
            // nothing real changes, so it goes through without asking.
            Some(casting)
                if (self.auto_accept || automatic_reply || casting.imaginary())
                    && !revision_requires_approval
                    && !held_report =>
            {
                accepting = Some(casting);
            }
            Some(casting) => {
                self.pending_review_source =
                    revision_requires_approval.then(|| casting.source.clone());
                self.pending = Some(casting);
                // Held proposals stay in the chat while Auto-accept is on.
                self.consent_asking = !self.auto_accept;
            }
            None => {}
        }
        self.remember_on(
            false,
            if said.trim().is_empty() {
                "Here is the ritual.".into()
            } else {
                said
            },
            None,
            from_universe,
        );
        if let Some(casting) = accepting {
            self.accept_automatically(casting);
        }
    }

    /// Finding a lock owner walks process file descriptors. Never do that on
    /// the window thread, and never interpret an unfinished read as idle.
    fn poll_turn_holder(&mut self) -> Option<Option<abraxas::schedule::Holder>> {
        if let Some(reading) = &self.holder_reading {
            match reading.try_recv() {
                Ok(holder) => {
                    self.holder_reading = None;
                    return Some(holder);
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => self.holder_reading = None,
            }
        }
        if self.holder_checked.elapsed() >= Duration::from_millis(500) {
            self.holder_checked = Instant::now();
            let (send, receive) = channel();
            self.holder_reading = Some(receive);
            let dir = self.oracle_session_dir.clone();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                let holder = abraxas::schedule::turn_holder(&dir)
                    .filter(|holder| holder.pid != std::process::id());
                let _ = send.send(holder);
                if let Some(wake) = wake {
                    wake.request_repaint();
                }
            });
        }
        None
    }

    /// A turn left working by an earlier window, taken up by this one: shown
    /// as working while its worker runs, stoppable, and its answer landed when
    /// the worker writes it. Checked on the schedules' beat.
    fn adopt_orphan(&mut self) {
        if self.oracle.is_some()
            || self
                .scheduled_jobs
                .iter()
                .any(|job| job["status"] == "running")
        {
            return;
        }
        let Some(holder) = self.poll_turn_holder() else {
            return;
        };
        match holder {
            Some(holder) => {
                if self.adopted.as_ref() != Some(&holder) {
                    self.oracle_activity = match self.surface_of(&holder) {
                        Some(surface) => format!("Answering a message from {surface}"),
                        None => "Still working on a turn an earlier window started".into(),
                    };
                    self.adopted = Some(holder);
                    self.view_dirty = true;
                }
            }
            None => {
                // The worker may already be finished before this window opens.
                // Its receipt survives until the answer has been displayed.
                if let Some(holder) = self.adopted.take() {
                    self.view_dirty = true;
                    // Another surface's turn (Telegram) is that surface's to
                    // land and apply: here it is only shown, from the shared
                    // conversation, never applied a second time.
                    if let Some(surface) = self.surface_of(&holder) {
                        self.mirror_turn(&surface);
                        return;
                    }
                    if let Some(result) = holder.result {
                        if !result.with_extension("receipt").exists() {
                            if let Some(value) = std::fs::read_to_string(&result)
                                .ok()
                                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                            {
                                self.land_retained_result(&value);
                                abraxas::worker::acknowledge(&result);
                            }
                        }
                    }
                }
                if self.pending.is_none() && self.applying.is_none() {
                    self.collect_retained_turn();
                }
            }
        }
    }

    /// The surface a turn belongs to when it is not a window's: its result
    /// sits in that surface's folder under the catalogue (`telegram/`), where
    /// a window's own results sit in the catalogue itself.
    fn surface_of(&self, holder: &abraxas::schedule::Holder) -> Option<String> {
        let parent = holder.result.as_ref()?.parent()?;
        if parent == self.root() {
            return None;
        }
        let name = parent.file_name()?.to_string_lossy().to_string();
        let mut chars = name.chars();
        Some(
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or(name),
        )
    }

    /// Show the last exchange of the shared conversation, which another
    /// surface's turn just saved, as that surface's.
    fn mirror_turn(&mut self, surface: &str) {
        let chat = abraxas::Chat::open_in(&self.oracle_session_dir, abraxas::CHAT_ID);
        let turns = chat.turns();
        let Some(answer) = turns
            .iter()
            .rposition(|turn| turn.role == kaos_core::sessions::Role::Model)
        else {
            return;
        };
        let asked = turns[..answer]
            .iter()
            .rev()
            .take_while(|turn| turn.role == kaos_core::sessions::Role::User)
            .map(|turn| turn.text.clone())
            .collect::<Vec<_>>();
        for request in asked.into_iter().rev() {
            self.remember_line(true, format!("(from {surface}) {request}"));
        }
        let text = turns[answer].text.clone();
        self.remember_line(false, text);
        self.oracle_activity.clear();
    }

    fn land_retained_result(&mut self, value: &Value) {
        if self.oracle_paused {
            if let Ok(vision) = abraxas::worker::decode(value) {
                self.pending_review_source = vision
                    .casting
                    .as_ref()
                    .map(|casting| casting.source.clone());
                self.pending = vision.casting;
                self.remember_line(
                    false,
                    format!(
                        "{}\n\nStopped. Any proposed actions are held for review.",
                        vision.speech
                    ),
                );
                self.save_now();
                return;
            }
        }
        match abraxas::worker::decode(value) {
            Ok(vision) => self.land(vision),
            Err(error) => self.remember_line(
                false,
                format!("Abraxas could not complete the turn: {error}"),
            ),
        }
    }

    fn collect_retained_turn(&mut self) {
        let Ok(entries) = std::fs::read_dir(self.root()) else {
            return;
        };
        let mut receipts: Vec<_> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension().is_some_and(|ext| ext == "receipt")
                    && path
                        .file_name()
                        .is_some_and(|name| name.to_string_lossy().starts_with("abraxas-"))
            })
            .collect();
        receipts.sort();
        for receipt in receipts {
            let result = receipt.with_extension("result");
            let claim = match abraxas::worker::ReceiptClaim::poll(&result) {
                Ok(Some(claim)) => claim,
                Ok(None) => continue,
                Err(error) => {
                    self.notice = Some(error);
                    continue;
                }
            };
            let input = &claim.input;
            let Some(value) = claim.retained_result() else {
                continue;
            };
            // Retain the original target and explicit pushback across a
            // restart. The ordinary Auto-accept tick is a live setting, not
            // the value captured when this worker happened to start.
            if let Some(id) = input["multiverse"].as_str() {
                let Ok(target) = self.catalog().and_then(|catalog| catalog.resolve(id)) else {
                    continue;
                };
                if target.id != self.open.id {
                    self.enter(&target);
                }
            }
            if let Some(universe) = input["universe"].as_str() {
                self.focus = universe.to_string();
            }
            if value["error"].is_null() {
                self.revision_requires_approval |=
                    input["revision_requires_approval"].as_bool().unwrap_or_else(|| {
                        // Older receipts encoded pushback only in the request.
                        input["request"].as_str().is_some_and(|request| request.starts_with(
                            "The pending proposal was not approved. Revise it in response to this pushback:"
                        ))
                    });
            }
            self.land_retained_result(&value);
            abraxas::worker::acknowledge(&result);
            break;
        }
    }

    /// Where the one Auto-accept for every Abraxas view is kept.
    fn auto_accept_flag(&self) -> PathBuf {
        self.root().join("abraxas.auto-accept")
    }

    /// Tick or untick Auto-accept, for this view and every other.
    fn set_auto_accept(&mut self, on: bool) {
        let path = self.auto_accept_flag();
        let written = if on {
            std::fs::write(&path, "")
        } else {
            std::fs::remove_file(&path).or_else(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(error)
                }
            })
        };
        match written {
            Ok(()) => {
                self.auto_accept = on;
                self.auto_seen = on;
                self.view_dirty = true;
                if on {
                    self.consent_asking = false;
                }
                self.accept_waiting();
            }
            Err(error) => self.notice = Some(format!("Auto-accept: {error}")),
        }
    }

    /// Ticked with a plan already waiting in the tray: it is accepted now, as
    /// it would have been had the tick come first. A plan that destroys work
    /// still waits — `accept_automatically` keeps it in the tray.
    fn accept_waiting(&mut self) {
        if !self.voice || !self.auto_accept || self.oracle_paused {
            return;
        }
        let Some(casting) = self.pending.clone() else {
            return;
        };
        if casting.destructive()
            || self.pending_review_source.as_deref() == Some(casting.source.as_str())
            || self.upward_response_held_async(&casting)
        {
            return;
        }
        self.accept_automatically(casting);
    }

    /// Take up an Auto-accept changed in another view, on the beat.
    fn follow_auto_accept(&mut self) {
        let flag = self.auto_accept_flag().exists();
        if flag != self.auto_seen {
            self.auto_seen = flag;
            self.auto_accept = flag;
            self.view_dirty = true;
        }
        // A proposal can arrive while stopped or after the flag was already
        // enabled. Reconcile on every beat, not just checkbox transitions.
        if self.auto_accept {
            self.consent_asking = false;
        }
        self.accept_waiting();
    }

    fn rites_awaiting_dispatch(&self) -> bool {
        self.requests
            .iter()
            .any(|request| matches!(request, Request::Cast(..) | Request::CastInBackground(..)))
    }

    /// "Keep working when closed": off, a turn ends with the window that
    /// started it; on, it runs on and the next window takes it up. One flag
    /// for the Home Abraxas and the Multiverse Abraxas alike.
    pub(crate) fn keeps_working_when_closed(&self) -> bool {
        abraxas::keeps_working(&self.oracle_session_dir)
    }

    pub(crate) fn keep_working_toggle(&mut self, ui: &mut egui::Ui) {
        let mut on = self.keep_working;
        if ui
            .checkbox(&mut on, "Keep working when closed")
            .on_hover_text(
                "Off: closing Kaos stops its attached work. On: closing hides the windows \
                 while agents and queues keep running. Reopen Kaos to return.",
            )
            .changed()
        {
            match abraxas::keep_working(&self.oracle_session_dir, on) {
                Ok(()) => self.keep_working = on,
                Err(error) => self.notice = Some(error),
            }
        }
    }

    /// The model Abraxas asks: the one typed beside it, else KAOS_MODEL as
    /// it is right now — so changing the setting takes effect at once.
    fn abraxas_model(&self) -> String {
        let selected = self.model.trim();
        if selected.is_empty() {
            crate::runs::configured_model()
        } else {
            // `sim` can be an intentional panel choice, so only an empty
            // selector follows the global model.
            selected.to_string()
        }
    }

    /// What the empty model field says it will use.
    fn model_hint(&self) -> String {
        crate::runs::default_label()
    }

    /// Said beside the composer when the model Abraxas would ask is the
    /// simulated one, which answers nothing: better before the ask than as the
    /// ask's failure.
    fn offline_warning(&self, ui: &mut egui::Ui, ink: Ink) {
        let model = self.abraxas_model();
        if kaos_agent::provider::Spec::parse(&model).kind == kaos_agent::provider::Kind::Simulated {
            ui.colored_label(
                ink.danger,
                "KAOS_MODEL is not set \u{2014} set it in Settings, or choose a model here",
            );
        }
    }

    fn start_followup(&mut self) {
        #[cfg(test)]
        if self.hold_followups {
            return;
        }
        if self.oracle_paused
            || self.oracle.is_some()
            || self.adopted.is_some()
            || self.applying.is_some()
            || self.pending.is_some()
            || self.rites_awaiting_dispatch()
        {
            return;
        }
        if abraxas::followups_paused(&self.oracle_session_dir) {
            return;
        }
        if let Some(message) = self.oracle_unread.pop_front() {
            self.start_turn(message, false);
        } else if let Some(message) = self.take_queued() {
            // Re-enter through `summon`, not straight into the model. Besides
            // doing the normal host setup, this preserves deterministic app
            // commands such as `resume MULTIVERSE with MODEL` even when they
            // waited behind an earlier turn.
            self.summon(message);
        } else if let Some(message) = self.take_upward() {
            self.start_turn(message, false);
        } else if let Some((claim, note)) = abraxas::due_followup() {
            self.start_turn(format!("Scheduled follow-up is due. Inspect current evidence and act on this reminder: {note}"), true);
            abraxas::finish_followup(&claim, self.oracle.is_some());
        }
    }

    fn acknowledge_schedule(&mut self) {
        if let Some(path) = self.scheduled_pending.take() {
            if let Err(error) = abraxas::schedule::acknowledge(&self.oracle_session_dir, &path) {
                self.notice = Some(error);
            }
        }
    }

    fn collect_schedules(&mut self) {
        if self.scheduled_checked.elapsed() < Duration::from_millis(500) {
            return;
        }
        self.scheduled_checked = Instant::now();
        let paused = abraxas::followups_paused(&self.oracle_session_dir);
        if self.oracle_paused != paused {
            self.oracle_paused = paused;
            self.view_dirty = true;
        }
        if self
            .scheduled_pending
            .as_ref()
            .is_some_and(|path| !path.exists())
        {
            self.scheduled_pending = None;
            self.pending = None;
            self.pending_review_source = None;
        }
        self.keep_working = abraxas::keeps_working(&self.oracle_session_dir);
        self.follow_auto_accept();
        let root = self.root();
        self.scheduled_jobs = abraxas::schedule::list(&self.oracle_session_dir)
            .into_iter()
            .filter(|j| {
                j["catalogue"]
                    .as_str()
                    .is_some_and(|p| Path::new(p) == root)
            })
            .collect();
        if self.oracle.is_none() {
            if let Some(job) = self
                .scheduled_jobs
                .iter()
                .find(|j| j["status"] == "running")
            {
                self.oracle_activity = format!(
                    "Scheduled run: {}",
                    job["note"].as_str().unwrap_or_default()
                );
            }
        }
        // Startup/restart recovery also restarts a scheduler lost in a reboot.
        if self.scheduled_host_checked.elapsed() >= Duration::from_secs(5)
            && self
                .scheduled_jobs
                .iter()
                .any(|j| matches!(j["status"].as_str(), Some("pending" | "running")))
            && !self.oracle_paused
        {
            self.scheduled_host_checked = Instant::now();
            let dir = self.oracle_session_dir.clone();
            let executable = crate::runs::kaos_executable();
            std::thread::spawn(move || {
                let _ = abraxas::schedule::ensure_host(&dir, &executable);
            });
        }
        if self.oracle.is_some() || self.pending.is_some() || self.applying.is_some() {
            return;
        }
        for (path, event) in abraxas::schedule::events(&self.oracle_session_dir, &root) {
            let Ok(_delivery) = abraxas::schedule::lock_now(&path.with_extension("lock")) else {
                continue;
            };
            if !path.exists() {
                continue;
            }
            // Applying always uses the original multiverse. A result from a
            // different one stays in the schedule list until it is opened.
            if event["acceptance"] == true
                && event["context"]["registry"]
                    .as_str()
                    .is_some_and(|p| Path::new(p) != self.open.root)
            {
                continue;
            }
            let seen = path.with_extension("seen");
            let result = abraxas::worker::decode(&event["result"]);
            if !seen.exists() {
                let answer = match &result {
                    Ok(vision) => vision.speech.clone(),
                    Err(error) => format!("Scheduled run: {error}"),
                };
                self.remember_event(
                    false,
                    format!(
                        "Scheduled: {}\n\n{answer}",
                        event["note"].as_str().unwrap_or_default()
                    ),
                );
                let _ = kaos_universe::atomic_write(&seen, "shown");
            }
            if let Ok(vision) = result {
                if let Some(casting) = vision.casting.filter(|c| !c.rites.is_empty()) {
                    self.scheduled_pending = Some(path);
                    if self.auto_accept || casting.imaginary() {
                        self.accept_automatically(casting);
                    } else {
                        self.pending = Some(casting);
                    }
                    break;
                }
            }
            if let Err(error) = abraxas::schedule::acknowledge(&self.oracle_session_dir, &path) {
                self.notice = Some(error);
            }
        }
    }

    fn schedules_ui(&mut self, ui: &mut egui::Ui, ink: Ink) {
        if self.scheduled_jobs.is_empty() {
            return;
        }
        let paused = abraxas::followups_paused(&self.oracle_session_dir);
        ui.collapsing(
            if paused {
                "Schedules · paused"
            } else {
                "Schedules"
            },
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if paused {
                        if ui.button("Resume schedules").clicked() {
                            self.oracle_paused = false;
                            self.view_dirty = true;
                            if let Err(error) =
                                abraxas::pause_followups(&self.oracle_session_dir, false)
                            {
                                self.notice = Some(error);
                            }
                        }
                    } else if ui.button("Pause schedules").clicked() {
                        self.stop_abraxas();
                    }
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(
                                "Runs even with the window closed. Rites still await acceptance.",
                            )
                            .color(ink.faint),
                        )
                        .wrap(),
                    );
                });
                for job in self.scheduled_jobs.clone().iter().rev().take(32) {
                    ui.add(egui::Label::new(abraxas::schedule::describe(job)).wrap());
                    ui.horizontal_wrapped(|ui| {
                        if matches!(
                            job["status"].as_str(),
                            Some("pending" | "running" | "awaiting_acceptance")
                        ) && ui.small_button("Cancel schedule").clicked()
                        {
                            if let Err(error) = abraxas::schedule::cancel(
                                &self.oracle_session_dir,
                                job["id"].as_str().unwrap_or_default(),
                            ) {
                                self.notice = Some(error);
                            }
                        }
                        if job["status"] == "awaiting_acceptance"
                            && ui.small_button("Review rites").clicked()
                        {
                            if let Some(registry) = job["context"]["registry"].as_str() {
                                if let Ok((_, multiverse)) =
                                    kaos_universe::Catalog::around(Path::new(registry))
                                {
                                    self.enter(&multiverse);
                                }
                            }
                        }
                    });
                    ui.separator();
                }
            },
        );
    }

    /// What this place has done, and what the open multiverse has seen.
    fn activity_tab(&mut self, ui: &mut egui::Ui, ink: Ink) {
        ui.horizontal(|ui| {
            ui.label(crate::theme::overline("FROM HERE", ink));
            if !self.log.is_empty() && ui.small_button("Clear").clicked() {
                self.log.clear();
            }
        });
        if self.log.is_empty() {
            ui.colored_label(
                ink.faint,
                "Nothing yet. Rites cast from this place are listed here.",
            );
        }
        for (text, at) in self.log.iter().rev() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ink.faint, crate::timestamp::millis(*at));
                ui.label(text);
            });
        }
        ui.add_space(10.0);
        ui.label(crate::theme::overline("IN THE CHRONICLE", ink));
        if self.facts.is_empty() {
            ui.colored_label(ink.faint, "This universe remembers nothing yet.");
        }
        for fact in self.facts.iter().rev().take(40) {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ink.faint, crate::timestamp::millis(fact.at));
                ui.label(egui::RichText::new(&fact.subject).strong());
                ui.colored_label(ink.accent, &fact.verb);
                ui.label(&fact.object);
                if !fact.text.is_empty() {
                    ui.colored_label(ink.faint, &fact.text);
                }
            });
        }
    }

    fn laws_tab(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let Ok(registry) = self.registry() else {
            return;
        };
        let Ok(universe) = registry.resolve(&self.focus) else {
            return;
        };
        ui.label(format!(
            "Laws in force in {} — every being in it reads these at the start of every turn.",
            universe.name
        ));
        let laws = law::in_force(&registry, &universe);
        if laws.is_empty() {
            ui.small("No laws.");
        }
        for law in &laws {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&law.name).strong());
                    if law.universe != universe.id {
                        ui.colored_label(ink.faint, format!("inherited from {}", law.universe));
                    }
                    if !law.god.is_empty() {
                        ui.colored_label(ink.faint, format!("God {} only", law.god));
                    }
                    ui.colored_label(ink.faint, chronicle::ago(law.decreed));
                    if law.universe == universe.id {
                        if ui
                            .small_button("Edit")
                            .on_hover_text("Decreeing the same name replaces it")
                            .clicked()
                        {
                            self.decree_name = law.name.clone();
                            self.decree_text = law.text.clone();
                        }
                        if ui
                            .small_button(egui::RichText::new("Repeal").color(ink.danger))
                            .clicked()
                        {
                            self.ask = Some(Ask::Repeal {
                                universe: universe.id.clone(),
                                name: law.name.clone(),
                            });
                        }
                    }
                });
                ui.label(&law.text);
            });
        }
        ui.separator();
        let replacing = laws
            .iter()
            .any(|law| law.universe == universe.id && law.name == self.decree_name.trim());
        ui.strong(if replacing {
            "Amend a law"
        } else {
            "Decree a law"
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.decree_name)
                .hint_text("Short name")
                .desired_width(f32::INFINITY),
        );
        ui.add(
            egui::TextEdit::multiline(&mut self.decree_text)
                .hint_text("What every being must do, or must never do")
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        if ui
            .add_enabled(
                !self.decree_name.trim().is_empty() && !self.decree_text.trim().is_empty(),
                egui::Button::new(if replacing { "Amend" } else { "Decree" }),
            )
            .clicked()
        {
            let law = Law::new(&self.decree_name, &self.decree_text, &universe.id);
            self.cast(
                Rite::Decree {
                    universe: universe.id.clone(),
                    law,
                },
                &universe.id,
            );
            self.decree_name.clear();
            self.decree_text.clear();
        }
        ui.small("For laws in a stronger voice — forbid, require, verify, budget — write a ritual with (# pleroma/fate).");
    }

    fn memory_tab(&mut self, ui: &mut egui::Ui, ink: Ink) {
        ui.collapsing("Remember a fact", |ui| {
            ui.horizontal(|ui| {
                let width = ((ui.available_width() - 80.0) / 3.0).max(60.0);
                for (n, hint) in ["subject", "verb", "object"].into_iter().enumerate() {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.fact[n])
                            .hint_text(hint)
                            .desired_width(width),
                    );
                }
                let ready = self.fact.iter().all(|part| !part.trim().is_empty());
                if ui
                    .add_enabled(ready, egui::Button::new("Remember"))
                    .clicked()
                {
                    let [subject, verb, object] =
                        std::mem::take(&mut self.fact).map(|part| part.trim().to_string());
                    let universe = self.focus.clone();
                    self.cast(
                        Rite::Remember {
                            universe: universe.clone(),
                            subject,
                            verb,
                            object,
                            text: String::new(),
                        },
                        &universe,
                    );
                }
            });
        });
        let memory = &self.memory;
        ui.label(format!(
            "{} facts · {} entities · {} relations, including memory reached through bonds.",
            memory.facts,
            memory.entities.len(),
            memory.relations.len()
        ));
        ui.add(
            egui::TextEdit::singleline(&mut self.recall)
                .hint_text("Recall: words that appear in a fact")
                .desired_width(f32::INFINITY),
        );
        let tokens: Vec<String> = self
            .recall
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        if memory.facts == 0 {
            ui.small("Nothing has happened in this universe yet.");
            return;
        }
        if tokens.is_empty() {
            let heaviest = memory
                .actors(1)
                .first()
                .map(|(_, e)| e.weight)
                .unwrap_or(1)
                .max(1);
            ui.strong("Most active");
            for (name, entity) in memory.actors(8) {
                ui.horizontal(|ui| {
                    let (bar, _) =
                        ui.allocate_exact_size(egui::vec2(72.0, 6.0), egui::Sense::hover());
                    ui.painter().rect_filled(bar, 3.0, ink.rule);
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(
                            bar.min,
                            egui::vec2(
                                bar.width()
                                    * (entity.weight as f32 / heaviest as f32).clamp(0.03, 1.0),
                                bar.height(),
                            ),
                        ),
                        3.0,
                        ink.accent,
                    );
                    ui.label(&name);
                    ui.colored_label(
                        ink.faint,
                        format!("{}× · {}", entity.mentions, chronicle::ago(entity.last)),
                    );
                });
            }
            ui.strong("Strongest relations");
            for ((from, to), relation) in memory.strongest(6) {
                let verb = relation
                    .verbs
                    .iter()
                    .max_by_key(|(_, c)| **c)
                    .map(|(v, _)| v.clone())
                    .unwrap_or_default();
                ui.horizontal_wrapped(|ui| {
                    ui.label(&from);
                    ui.colored_label(ink.accent, format!("{verb} →"));
                    ui.label(&to);
                    ui.colored_label(ink.faint, format!("{}×", relation.weight));
                });
            }
            let habits = memory.habits(6);
            if !habits.is_empty() {
                ui.strong("Recurring");
                for ((verb, object), count) in habits {
                    ui.label(format!("{verb} {object} · {count}×"));
                }
            }
        }
        ui.strong(if tokens.is_empty() {
            "Latest"
        } else {
            "Recalled"
        });
        for fact in self
            .facts
            .iter()
            .filter(|f| tokens.is_empty() || f.matches(&tokens))
            .rev()
            .take(60)
        {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ink.faint, crate::timestamp::millis(fact.at));
                ui.label(egui::RichText::new(&fact.subject).strong());
                ui.colored_label(ink.accent, &fact.verb);
                ui.label(&fact.object);
                if !fact.text.is_empty() {
                    ui.colored_label(ink.faint, &fact.text);
                }
            });
        }
    }

    fn rituals_tab(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let Ok(registry) = self.registry() else {
            return;
        };
        let Ok(universe) = registry.resolve(&self.focus) else {
            return;
        };
        ui.label("A ritual fires no model. Planning shows every rite; nothing is applied until you consent.");
        let written = library::written(&universe);
        if written.is_empty() {
            ui.small("No rituals written in this universe.");
        }
        for (name, path) in written {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&name).strong());
                ui.colored_label(ink.faint, format!("(# rituals/{name})"));
                if ui
                    .small_button("Effects")
                    .on_hover_text("What this ritual would do, rite by rite")
                    .clicked()
                {
                    let source = std::fs::read_to_string(&path).unwrap_or_default();
                    match self.plan(&source, &format!("ritual:{name}")) {
                        Ok(casting) => {
                            self.effects.insert(
                                name.clone(),
                                casting.rites.iter().map(|rite| rite.describe()).collect(),
                            );
                        }
                        Err(error) => self.notice = Some(error),
                    }
                }
                if ui.small_button("Plan").clicked() {
                    let source = std::fs::read_to_string(&path).unwrap_or_default();
                    match self.plan(&source, &format!("ritual:{name}")) {
                        Ok(casting) => {
                            self.pending = Some(casting);
                            self.remember_line(
                                false,
                                format!("Planned the ritual {name}. Review the rites below."),
                            );
                        }
                        Err(error) => self.notice = Some(error),
                    }
                }
                if ui.small_button("Edit").clicked() {
                    self.ritual_name = name.clone();
                    self.ritual_source = std::fs::read_to_string(&path).unwrap_or_default();
                }
                if ui
                    .small_button(egui::RichText::new("Delete").color(ink.danger))
                    .clicked()
                {
                    self.ask = Some(Ask::DeleteRitual {
                        name: name.clone(),
                        path: path.clone(),
                    });
                }
            });
            if let Some(described) = self.effects.get(&name) {
                if described.is_empty() {
                    ui.small(format!("{name}: this ritual fires no rites."));
                } else {
                    ui.collapsing(format!("{name} effects"), |ui| {
                        for (n, text) in described.iter().enumerate() {
                            ui.monospace(format!("{}. {}", n + 1, text));
                        }
                    });
                }
            }
        }
        ui.separator();
        ui.collapsing("Shell view", |ui| {
            // The same listing `kaos pleroma rituals` prints, so the shell,
            // the TUI and this tab agree on what is written here.
            match kaos_universe::command::run(
                &["rituals".into()],
                kaos_universe::command::Ink::plain(),
            ) {
                Ok(text) => ui.monospace(text),
                Err(error) => ui.colored_label(ink.danger, error),
            }
        });
        ui.strong(if self.ritual_name.is_empty() {
            "New ritual"
        } else {
            "Edit ritual"
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.ritual_name)
                .hint_text("Name")
                .desired_width(f32::INFINITY),
        );
        ui.add(
            egui::TextEdit::multiline(&mut self.ritual_source)
                .code_editor()
                .desired_rows(8)
                .desired_width(f32::INFINITY)
                .hint_text(
                    "((# pleroma/hierarchies)\n (pantheon \"Ledger\" \"Make billing trustworthy.\"))",
                ),
        );
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.ritual_name.trim().is_empty() && !self.ritual_source.trim().is_empty(),
                    egui::Button::new("Save"),
                )
                .clicked()
            {
                match library::save(&universe, &self.ritual_name, &self.ritual_source) {
                    Ok(path) => self.landed(format!("Saved {}", path.display())),
                    Err(error) => self.notice = Some(error),
                }
            }
            if ui
                .add_enabled(
                    !self.ritual_source.trim().is_empty(),
                    egui::Button::new("Plan"),
                )
                .clicked()
            {
                match self.plan(&self.ritual_source.clone(), "cosmos") {
                    Ok(casting) => self.pending = Some(casting),
                    Err(error) => self.notice = Some(error),
                }
            }
        });
        ui.separator();
        ui.strong("The framework");
        for (module, source) in library::MODULES {
            ui.collapsing(module, |ui| crate::paint_rebis_source(ui, source, ink));
        }
    }

    /// The imaginary space of the focused universe: every `{ … }` note and
    /// `(imagine …)` draft written in its rituals and genesis. A dry run plans
    /// one apart and shows what it would cast; nothing here applies a rite.
    fn imaginary_tab(&mut self, ui: &mut egui::Ui, ink: Ink) {
        use kaos_universe::imaginary::{self, Kind, Reading};
        let Ok(registry) = self.registry() else {
            return;
        };
        let Ok(universe) = registry.resolve(&self.focus) else {
            return;
        };
        ui.label("Ideas held without casting. A { … } note plans to zero rites; an (imagine …) draft reports what it would cast and casts nothing. Dry-run one before it costs anything.");
        let ideas = imaginary::ideas(&universe);
        if ideas.is_empty() {
            ui.small("Nothing imagined in this universe yet.");
        }
        let mut place = String::new();
        for idea in &ideas {
            if idea.place.label != place {
                place.clone_from(&idea.place.label);
                ui.add_space(6.0);
                ui.label(egui::RichText::new(&place).color(ink.faint).small());
            }
            let prose = idea.prose();
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(&idea.id).strong());
                ui.colored_label(
                    ink.accent,
                    if prose { "prose" } else { idea.kind.label() },
                );
                ui.colored_label(ink.faint, format!("line {}", idea.line));
                if ui
                    .small_button("Dry run")
                    .on_hover_text("Plan what it holds, apart: the rites it would cast, or the refusal it would meet. Nothing is applied and no model is called.")
                    .clicked()
                {
                    let god = self
                        .world
                        .in_universe(&universe)
                        .first()
                        .map(|g| g.id.clone())
                        .unwrap_or_default();
                    let reading = imaginary::dry_run(
                        idea,
                        &Officiant {
                            registry: &registry,
                            cosmos: &self.world,
                            universe: universe.clone(),
                            god,
                            by: "imagined".into(),
                        },
                    );
                    self.dry_runs.insert(idea.id.clone(), reading);
                }
                if ui.small_button("Edit").clicked() {
                    let draft = match idea.kind {
                        Kind::Note if prose => idea.gist(),
                        _ => idea.body.clone(),
                    };
                    self.idea_edit = Some((idea.id.clone(), idea.text.clone(), draft));
                }
                if ui
                    .add_enabled(!prose, egui::Button::new("Realize").small())
                    .on_hover_text("Take it out of the space: its forms become part of the mystery and are cast with it from now on")
                    .on_disabled_hover_text("Words alone: write a rite into it before it can be realized")
                    .clicked()
                {
                    match imaginary::realize(&universe, &idea.id, &idea.text) {
                        Ok(done) => {
                            self.dry_runs.remove(&idea.id);
                            self.landed(done);
                        }
                        Err(error) => self.notice = Some(error),
                    }
                }
                if ui
                    .small_button(egui::RichText::new("Forget").color(ink.danger))
                    .clicked()
                {
                    self.ask = Some(Ask::ForgetIdea {
                        universe: universe.id.clone(),
                        id: idea.id.clone(),
                        seen: idea.text.clone(),
                    });
                }
            });
            let editing = self
                .idea_edit
                .as_ref()
                .is_some_and(|(id, _, _)| *id == idea.id);
            if editing {
                let mut done = None;
                if let Some((id, seen, draft)) = self.idea_edit.as_mut() {
                    ui.add(
                        egui::TextEdit::multiline(draft)
                            .id_salt(("imaginary-edit", id.as_str()))
                            .code_editor()
                            .desired_rows(4)
                            .desired_width(f32::INFINITY),
                    );
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!draft.trim().is_empty(), egui::Button::new("Save"))
                            .clicked()
                        {
                            done = Some(Some(imaginary::edit(&universe, id, seen, draft)));
                        }
                        if ui.button("Cancel").clicked() {
                            done = Some(None);
                        }
                    });
                }
                match done {
                    Some(Some(Ok(edited))) => {
                        self.dry_runs.remove(&edited.id);
                        self.idea_edit = None;
                        self.landed(format!("{} rewritten", edited.id));
                    }
                    Some(Some(Err(error))) => self.notice = Some(error),
                    Some(None) => self.idea_edit = None,
                    None => {}
                }
            } else if prose {
                ui.label(egui::RichText::new(idea.gist()).italics().color(ink.mid));
            } else {
                crate::paint_rebis_source(ui, &idea.text, ink);
            }
            if let Some(reading) = self.dry_runs.get(&idea.id) {
                let colour = match reading {
                    Reading::Refused(_) => ink.danger,
                    Reading::Thinks => ink.warning(),
                    Reading::Rites(_) => ink.faint,
                };
                ui.colored_label(colour, reading.describe());
            }
        }
        ui.separator();
        ui.strong("Imagine");
        let places: Vec<String> = imaginary::places(&universe)
            .into_iter()
            .map(|place| place.name)
            .collect();
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.idea_new.0)
                    .id_salt("imaginary-new-ritual")
                    .hint_text("Ritual it goes in")
                    .desired_width(160.0),
            );
            egui::ComboBox::from_id_salt("imaginary-new-place")
                .selected_text("…")
                .width(28.0)
                .show_ui(ui, |ui| {
                    for name in &places {
                        if ui
                            .selectable_label(self.idea_new.0 == *name, name)
                            .clicked()
                        {
                            self.idea_new.0.clone_from(name);
                        }
                    }
                });
        });
        ui.add(
            egui::TextEdit::multiline(&mut self.idea_new.1)
                .id_salt("imaginary-new-text")
                .code_editor()
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("A sentence keeps it as a note; (forms) keep it as Rebis that plans when dry-run"),
        );
        if ui
            .add_enabled(
                !self.idea_new.0.trim().is_empty() && !self.idea_new.1.trim().is_empty(),
                egui::Button::new("Imagine"),
            )
            .on_hover_text("Write it into the ritual as a { … } block; nothing is cast")
            .clicked()
        {
            match imaginary::imagine(&universe, &self.idea_new.0, &self.idea_new.1) {
                Ok(idea) => {
                    self.idea_new.1.clear();
                    self.landed(format!("Imagined {} in {}", idea.id, idea.place.label));
                }
                Err(error) => self.notice = Some(error),
            }
        }
        ui.collapsing("Shell view", |ui| {
            // What `kaos pleroma imaginary` and `/pleroma imaginary` print.
            match kaos_universe::command::run(
                &[
                    "imaginary".into(),
                    "--mv".into(),
                    self.open.id.clone(),
                    "--in".into(),
                    universe.id.clone(),
                ],
                kaos_universe::command::Ink::plain(),
            ) {
                Ok(text) => ui.monospace(text),
                Err(error) => ui.colored_label(ink.danger, error),
            }
        });
    }

    fn genesis_tab(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let Ok(registry) = self.registry() else {
            return;
        };
        let Ok(universe) = registry.resolve(&self.focus) else {
            return;
        };
        ui.label("Genesis is how a universe grows its own Gods: rules over its own state, evaluated by every open God in it.");
        match library::genesis(&universe) {
            Some(source) => {
                crate::paint_rebis_panel(ui, &source, ink);
                ui.horizontal(|ui| {
                    if ui.button("Evaluate now").clicked() {
                        match self.plan(&source, "genesis") {
                            Ok(casting) if casting.rites.is_empty() => {
                                self.landed("Genesis: no rule fired".into())
                            }
                            Ok(casting) => self.pending = Some(casting),
                            Err(error) => self.notice = Some(error),
                        }
                    }
                    if ui.button("Edit").clicked() {
                        self.genesis_draft = source.clone();
                    }
                    if ui
                        .button(egui::RichText::new("Clear").color(ink.danger))
                        .clicked()
                    {
                        self.ask = Some(Ask::ClearGenesis {
                            universe: universe.id.clone(),
                        });
                    }
                });
            }
            None => {
                ui.small("This universe has no genesis.");
                if ui
                    .button("Use the recommended rules")
                    .on_hover_text(
                        "A Steward when empty, a Coordinator when crowded, an Archivist when quiet",
                    )
                    .clicked()
                {
                    if let Err(error) =
                        library::set_genesis(&universe, "((# pleroma/emanation)\n (seeded-aeon))")
                    {
                        self.notice = Some(error);
                    }
                }
            }
        }
        ui.separator();
        ui.add(egui::TextEdit::multiline(&mut self.genesis_draft).code_editor().desired_rows(6).desired_width(f32::INFINITY).hint_text("((# pleroma/emanation)\n (when-archonless \"Steward\" \"Take stock of this Aeon.\"))"));
        if ui
            .add_enabled(
                !self.genesis_draft.trim().is_empty(),
                egui::Button::new("Save genesis"),
            )
            .clicked()
        {
            match library::set_genesis(&universe, &self.genesis_draft) {
                Ok(()) => {
                    self.genesis_draft.clear();
                    self.landed(format!("{} has a new genesis", universe.name));
                }
                Err(error) => self.notice = Some(error),
            }
        }
    }

    /// Words and consent, in the workspace's usual modal form.
    pub(crate) fn dialog(&mut self, ctx: &egui::Context, ink: Ink) {
        let Some(ask) = self.ask.clone() else { return };
        let forking = self.text.starts_with("fork:") && ask == Ask::Universe;
        let (title, name_hint, text_hint, needs_text, danger) = match &ask {
            Ask::Found { .. } => (
                "Found God",
                "Name",
                "Objective — what this God is for",
                true,
                false,
            ),
            Ask::Summon { .. } => (
                "Summon being",
                "Name",
                "Assignment, and the evidence its answer must carry",
                true,
                false,
            ),
            Ask::Charge { .. } => (
                "Charge being",
                "",
                "What it should do now; it wakes to act on this",
                true,
                false,
            ),
            Ask::Multiverse => ("New multiverse", "Name", "", false, false),
            Ask::DissolveMultiverse { .. } => ("Dissolve multiverse?", "", "", false, true),
            Ask::Universe if forking => ("Fork universe", "Name", "", false, false),
            Ask::Universe => ("New universe", "Name", "", false, false),
            Ask::Banish { .. } => ("Banish being?", "", "", false, true),
            Ask::Erase { .. } => ("Erase being?", "", "", false, true),
            Ask::Unmake { .. } => ("Unmake God?", "", "", false, true),
            Ask::Forget { .. } => ("Forget everything?", "", "", false, true),
            Ask::Dissolve { universe } if universe.as_str() == kaos_universe::universes::ORIGIN => {
                ("Unmake its Gods?", "", "", false, true)
            }
            Ask::Dissolve { .. } => ("Dissolve universe?", "", "", false, true),
            Ask::Proclaim { .. } => (
                "Proclaim",
                "",
                "What every God it reaches should hear",
                true,
                false,
            ),
            Ask::StopAll { .. } => ("Stop all agents?", "", "", false, true),
            Ask::StopMultiverse { .. } => ("Stop multiverse?", "", "", false, true),
            Ask::DeleteRitual { .. } => ("Delete ritual?", "", "", false, true),
            Ask::ClearGenesis { .. } => ("Clear genesis?", "", "", false, true),
            Ask::ForgetIdea { .. } => ("Forget idea?", "", "", false, true),
            Ask::Repeal { .. } => ("Repeal law?", "", "", false, true),
            Ask::Leap { .. } => ("Leap forward?", "", "", false, false),
            Ask::Demiurge { verb: "rest", .. } => ("Rest the Demiurge?", "", "", false, false),
            Ask::Demiurge { .. } => ("Restart the Demiurge?", "", "", false, false),
            Ask::Batch { cover, .. } => {
                let (hint, text) = Self::loom_batch_text_hint(&ask);
                (
                    Self::loom_batch_title(&ask),
                    "",
                    hint,
                    text,
                    *cover == loom::control::Cover::Destructive,
                )
            }
        };
        let _ = crate::modal_backdrop(ctx, egui::Id::new("cosmos-backdrop"), 140.0 / 255.0);
        let mut close = false;
        let mut confirm = false;
        let window = egui::Window::new(title)
            .id(egui::Id::new("cosmos-ask"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width(400.0)
            .show(ctx, |ui| {
                match &ask {
                    Ask::Charge { label, .. } => {
                        ui.label(format!("A message for {label}."));
                    }
                    Ask::Erase { label, .. } => {
                        ui.label(format!("Remove {label} and everything under it — its transcript, its links, its mail? Banishing only stops it; this cannot be undone."));
                    }
                    Ask::Unmake { label, .. } => {
                        ui.label(format!("Remove the God {label} entirely: its workspace, its agents, its programs, its conversation and its history. Its runs stay in Runs. This cannot be undone."));
                    }
                    Ask::Forget { universe } => {
                        ui.label(format!("{universe} forgets every fact it has kept. The folded picture — who is active, which relations are strong, what recurs — goes with it. This cannot be undone."));
                    }
                    Ask::Banish { label, .. } => {
                        ui.label(format!("Stop {label} and every being under it? Their transcripts are kept."));
                    }
                    Ask::Dissolve { universe } => {
                        let gods = self.gods_of_universe(universe);
                        if universe.as_str() == kaos_universe::universes::ORIGIN {
                            ui.label(format!(
                                "Origin itself stays — every God needs somewhere to be. {}",
                                Self::gods_fate(
                                    &gods,
                                    true,
                                    "",
                                    "are unmade with their workspaces, agents and history"
                                )
                            ));
                        } else {
                            ui.label(format!(
                                "Dissolve {universe}? Its laws, rituals and memory are deleted. {}",
                                Self::gods_fate(
                                    &gods,
                                    self.dissolve_gods,
                                    "return to origin with their work intact",
                                    "are unmade with their workspaces, agents and history"
                                )
                            ));
                            Self::gods_toggle(ui, ink, &mut self.dissolve_gods, &gods);
                        }
                    }
                    Ask::Found { universe } | Ask::Summon { universe, .. } => {
                        ui.small(format!("In universe {universe}"));
                    }
                    Ask::Multiverse => {
                        ui.label("A multiverse of its own: its own universes, laws, memory and rituals. Nothing crosses between two of them but Abraxas.");
                    }
                    Ask::DissolveMultiverse { multiverse } => {
                        let gods = self.gods_of_multiverse(multiverse);
                        ui.label(format!(
                            "Dissolve {multiverse}? Every universe in it goes, with their laws, rituals and memory. {}",
                            Self::gods_fate(
                                &gods,
                                self.dissolve_gods,
                                "keep their workspaces and belong to nothing",
                                "are unmade with their workspaces, agents and history"
                            )
                        ));
                        Self::gods_toggle(ui, ink, &mut self.dissolve_gods, &gods);
                    }
                    Ask::Universe => {}
                    Ask::Proclaim { universe } => {
                        ui.small(format!("From {universe}, to the top God of every God this reaches through proclamation bonds."));
                    }
                    Ask::StopAll { label, .. } => {
                        ui.label(format!("Stop every agent of {label}, clear their queues and hold new work? Transcripts are kept."));
                    }
                    Ask::StopMultiverse { label, .. } => {
                        ui.label(format!(
                            "Pause {label}? Every background host covering it is stopped, every agent is stopped, and queued agent work is cleared. Abraxas keeps its turn; use Stop Abraxas for that. Transcripts and workspaces are kept. A wider host is also stopped if it covers other multiverses."
                        ));
                    }
                    Ask::DeleteRitual { name, .. } => {
                        ui.label(format!("Delete the ritual {name}? This cannot be undone."));
                    }
                    Ask::ClearGenesis { universe } => {
                        ui.label(format!("{universe} stops growing its own Gods. The rules are deleted."));
                    }
                    Ask::ForgetIdea { id, .. } => {
                        ui.label(format!("Forget {id}? Its text is cut from the file it is written in."));
                    }
                    Ask::Repeal { universe, name } => {
                        ui.label(format!("Repeal {name} in {universe}? Beings stop reading it from their next turn."));
                    }
                    Ask::Leap { label, seconds, falls, .. } => {
                        ui.label(format!(
                            "Move {label}'s time {} ahead at once, and everything below it with it? Time does not run back: this cannot be undone.",
                            kaos_universe::time::span(*seconds)
                        ));
                        ui.small(match falls {
                            0 => "No watch or genesis falls due because of it.".to_string(),
                            1 => "One watch or genesis falls due on the next beat.".to_string(),
                            n => format!("{n} watches and geneses fall due on the next beat."),
                        });
                    }
                    Ask::Batch { .. } => self.loom_batch_body(ui, ink, &ask),
                    Ask::Demiurge { verb, .. } => {
                        ui.label(if *verb == "rest" {
                            "Pause this Pleroma and let its Demiurge stop. Queues wait intact; turns in flight finish. Play raises it again."
                        } else {
                            "Replace this Pleroma's Demiurge with a fresh one now. A hung turn is requeued; nothing queued is lost."
                        });
                    }
                }
                if !name_hint.is_empty() {
                    ui.label(name_hint);
                    ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY));
                }
                if needs_text {
                    ui.label(text_hint);
                    ui.add(egui::TextEdit::multiline(&mut self.text).desired_rows(3).desired_width(f32::INFINITY));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let ready = (name_hint.is_empty() || !self.name.trim().is_empty())
                        && (!needs_text || !self.text.trim().is_empty())
                        && self.loom_batch_answered(&ask);
                    let verb = title.trim_end_matches('?').split_whitespace().next().unwrap_or("Confirm");
                    let label = if danger { egui::RichText::new(verb).color(ink.danger) } else { egui::RichText::new(verb) };
                    if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                        confirm = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        crate::lift_modal(ctx, &window);
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if confirm {
            let name = self.name.trim().to_string();
            let text = self.text.trim().to_string();
            let with_gods = self.dissolve_gods;
            let gods = if with_gods {
                kaos_universe::universes::Gods::Unmake
            } else {
                kaos_universe::universes::Gods::Return
            };
            match ask {
                Ask::Found { universe } => self.cast(
                    Rite::Found {
                        universe: universe.clone(),
                        name,
                        objective: text,
                        by: "cosmos".into(),
                    },
                    &universe,
                ),
                Ask::Summon {
                    god,
                    under,
                    universe,
                } => self.cast(
                    Rite::Invoke {
                        god,
                        name,
                        role: "worker".into(),
                        under,
                        model: String::new(),
                        domain: text,
                    },
                    &universe,
                ),
                Ask::Multiverse => {
                    let made = self.catalog().and_then(|mut catalog| catalog.create(&name));
                    match made {
                        Ok(multiverse) => {
                            self.note(format!("Multiverse {} created", multiverse.name));
                            self.enter(&multiverse);
                        }
                        Err(error) => self.notice = Some(error),
                    }
                }
                Ask::DissolveMultiverse { multiverse } => {
                    let result = self.catalog().and_then(|mut catalog| {
                        let target = catalog.resolve(&multiverse)?;
                        catalog
                            .dissolve_with(&target, gods)
                            .map(|displaced| (target, displaced))
                    });
                    match result {
                        Ok((target, displaced)) => {
                            self.note(format!(
                                "{} dissolved · {} God(s) {}",
                                target.name,
                                displaced.len(),
                                if with_gods {
                                    "unmade with their workspaces"
                                } else {
                                    "now belong to no universe"
                                }
                            ));
                            if self.open.id == target.id {
                                if let Ok(primordial) = self.catalog().and_then(|catalog| {
                                    catalog.resolve(kaos_universe::multiverse::PRIMORDIAL)
                                }) {
                                    self.enter(&primordial);
                                }
                            }
                            self.trail = Trail::default();
                        }
                        Err(error) => self.notice = Some(error),
                    }
                    self.stale();
                }
                Ask::Universe if forking => {
                    let source = text.trim_start_matches("fork:").to_string();
                    let result = self.registry().and_then(|mut registry| {
                        let from = registry.resolve(&source)?;
                        registry.fork(&from, &name).map(|forked| forked.id)
                    });
                    match result {
                        Ok(id) => {
                            self.focus = id.clone();
                            self.landed(format!("Forked {source} into {id}"));
                        }
                        Err(error) => self.notice = Some(error),
                    }
                }
                Ask::Universe => {
                    let id = Registry::slug(&name);
                    self.cast(Rite::Create { name }, &id);
                    self.focus = id;
                }
                Ask::Charge {
                    god,
                    being,
                    universe,
                    ..
                } => self.cast(
                    Rite::Charge {
                        god,
                        being: being.to_string(),
                        message: text,
                    },
                    &universe,
                ),
                Ask::Banish {
                    god,
                    being,
                    universe,
                    ..
                } => self.cast(
                    Rite::Banish {
                        god,
                        being: being.to_string(),
                    },
                    &universe,
                ),
                Ask::Erase {
                    god,
                    being,
                    universe,
                    ..
                } => {
                    if self.trail.agent == Some(being) {
                        self.trail = self.trail.up_to(Level::God);
                    }
                    self.cast(
                        Rite::Erase {
                            god,
                            being: being.to_string(),
                        },
                        &universe,
                    );
                }
                Ask::Unmake { god, universe, .. } => {
                    self.trail = self.trail.up_to(Level::Universe);
                    self.cast(Rite::Unmake { god }, &universe);
                }
                Ask::Forget { universe } => self.cast(
                    Rite::Forget {
                        universe: universe.clone(),
                    },
                    &universe,
                ),
                Ask::Dissolve { universe } => {
                    self.selected = None;
                    self.trail = self.trail.up_to(Level::Multiverse);
                    self.cast(
                        Rite::Dissolve { universe, gods },
                        kaos_universe::universes::ORIGIN,
                    );
                }
                Ask::Proclaim { universe } => self.cast(
                    Rite::Proclaim {
                        universe: universe.clone(),
                        text,
                    },
                    &universe,
                ),
                Ask::StopAll { god, .. } => {
                    if let Some(root) = self
                        .world
                        .gods
                        .iter()
                        .find(|found| found.id == god)
                        .map(|found| found.root.clone())
                    {
                        self.order(&root, crate::god::Order::StopAll);
                    }
                }
                Ask::StopMultiverse { multiverse, .. } => {
                    self.stop_multiverse(&multiverse);
                }
                Ask::DeleteRitual { name, path } => match std::fs::remove_file(&path) {
                    Ok(()) => self.note(format!("Ritual {name} deleted")),
                    Err(error) => self.notice = Some(error.to_string()),
                },
                Ask::ForgetIdea { universe, id, seen } => {
                    let result = self
                        .registry()
                        .and_then(|registry| registry.resolve(&universe))
                        .and_then(|found| kaos_universe::imaginary::forget(&found, &id, &seen));
                    match result {
                        Ok(done) => {
                            self.dry_runs.remove(&id);
                            self.note(done);
                        }
                        Err(error) => self.notice = Some(error),
                    }
                }
                Ask::ClearGenesis { universe } => {
                    let result = self
                        .registry()
                        .and_then(|registry| registry.resolve(&universe))
                        .and_then(|found| library::set_genesis(&found, ""));
                    if let Err(error) = result {
                        self.notice = Some(error);
                    }
                }
                Ask::Repeal { universe, name } => self.cast(
                    Rite::Repeal {
                        universe: universe.clone(),
                        name,
                    },
                    &universe,
                ),
                Ask::Leap {
                    scope,
                    seconds,
                    label,
                    universe,
                    ..
                } => {
                    self.cast_all(
                        vec![Rite::Tempo {
                            scope,
                            change: kaos_universe::time::Change::Leap(seconds),
                        }],
                        &universe,
                        "loom",
                    );
                    self.note(format!(
                        "Loom: {label} leaps {} ahead",
                        kaos_universe::time::span(seconds)
                    ));
                }
                ask @ Ask::Batch { .. } => self.loom_batch_apply(ask, &name, &text),
                Ask::Demiurge { verb, label } => {
                    self.loom_demiurge(vec![verb.to_string()], label.to_lowercase())
                }
            }
            close = true;
        }
        if close {
            self.ask = None;
            self.text.clear();
            // The tickbox is a yes for this one dialog, never a setting.
            self.dissolve_gods = false;
        }
    }
}

/// A vigil interval, in the largest whole unit.
fn every_label(seconds: u64) -> String {
    match seconds {
        s if s >= 86_400 && s % 86_400 == 0 => format!("{}d", s / 86_400),
        s if s >= 3600 && s % 3600 == 0 => format!("{}h", s / 3600),
        s if s >= 60 && s % 60 == 0 => format!("{}m", s / 60),
        s => format!("{s}s"),
    }
}

/// The window, as the host a Cosmos casting runs on: a God open here performs
/// its rites now; a closed God gets them in its inbox and is opened so they run.
struct EditorHost<'a> {
    editor: &'a mut crate::Editor,
    store: PathBuf,
    /// The multiverse the casting belongs to; a God founded by it is placed there.
    home: kaos_universe::Multiverse,
    /// How many workspaces this casting may still wake. See [`MAX_WAKES`].
    wakes: usize,
}

/// A rite for a God that is not open here is left in its inbox and the God is
/// opened in the background so the rite runs — which is the honest way to reach
/// a closed God. It is also unbounded: one proclamation to a universe of two
/// hundred Gods opens two hundred workspaces in one frame, each of them with
/// its own agents, and the window stops painting. So a casting wakes a few, and
/// the rest wait in their inboxes for the beat that opens them in turn.
pub(crate) const MAX_WAKES: usize = 8;

impl delivery::Host for EditorHost<'_> {
    fn god_rite(&mut self, god: &str, rite: &Rite) -> Result<Landing, String> {
        // Unmaking is the window's own work: the workspace has to be stopped,
        // its tab closed and its lock released before the directory can go.
        if matches!(rite, Rite::Unmake { .. }) {
            let root = self.store.join(god);
            if !root.join("workspace.json").is_file() {
                return Err(format!("no God {god} to unmake"));
            }
            self.editor.delete_god(&root);
            return Ok(Landing::done("unmade, with everything in it"));
        }
        let root = self.store.join(god);
        let open_here = self
            .editor
            .tabs
            .iter()
            .any(|tab| matches!(&tab.content, crate::Pane::God(w) if w.god_id() == god));
        if !open_here {
            if !root.join("workspace.json").is_file() {
                return Err(format!("no God {god} to carry this out"));
            }
            if kaos_universe::cosmos::locked(&root) {
                delivery::post(
                    &root.join("universe").join("inbox"),
                    std::slice::from_ref(rite),
                )?;
                return Ok(Landing::waiting(format!(
                    "delivered to God {god}, open in another window"
                )));
            }
            if self.wakes == 0 {
                // This casting has already woken all the workspaces it is
                // allowed to. The rite is not lost — it waits in the God's own
                // inbox and runs the next time that God is open — but one
                // proclamation no longer opens the whole store at once.
                delivery::post(
                    &root.join("universe").join("inbox"),
                    std::slice::from_ref(rite),
                )?;
                return Ok(Landing::waiting(format!(
                    "left for God {god} in its inbox; this cast woke {MAX_WAKES} Gods already"
                )));
            }
            self.wakes -= 1;
            // Opened here, the God performs the rite now, so a refusal comes
            // back to whoever cast it instead of landing in a background tab.
            self.editor.open_god_quietly(&root)?;
        }
        for tab in self.editor.tabs.iter_mut() {
            if let crate::Pane::God(workspace) = &mut tab.content {
                if workspace.god_id() == god {
                    return workspace.perform_rite(rite).map(Landing::done);
                }
            }
        }
        Err(format!("God {god} could not be opened here"))
    }

    fn found(
        &mut self,
        universe: &Universe,
        name: &str,
        objective: &str,
    ) -> Result<Landing, String> {
        self.editor
            .found_god(universe, name, objective)
            .map(Landing::done)
    }

    fn founded(&mut self, universe: &Universe, name: &str) -> Option<String> {
        let registry = self.home.registry().ok()?;
        delivery::founded_god(&World::read_in(&self.store, &registry), universe, name)
    }
}

impl crate::Editor {
    /// Conversations and due reminders keep running when another tab is selected.
    pub(crate) fn poll_abraxas(&mut self, ctx: &egui::Context) {
        let mut tabs = Vec::new();
        for tab in self.tabs.iter_mut() {
            if let crate::Pane::Multiverse(studio) = &mut tab.content {
                studio.collect_abraxas();
                studio.collect_applied();
                tabs.push(tab.id);
            }
        }
        if let Some(abraxas) = self.abraxas.as_deref_mut() {
            abraxas.collect_abraxas();
            abraxas.collect_applied();
            if abraxas.wake.is_none() {
                abraxas.wake = Some(ctx.clone());
            }
            abraxas.sync(false);
            if abraxas.abraxas_active() || abraxas.applying.is_some() {
                ctx.request_repaint_after(LIVE);
            }
            abraxas.save_background_view();
        }
        if !tabs.is_empty() || self.abraxas.is_some() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        for tab in tabs {
            self.multiverse_requests(tab);
        }
        self.studio_requests(Where::Abraxas);
        self.sync_abraxas_queue();
        self.refresh_inbox(false);
        self.revive_hosts();
    }

    /// Restart a background host that should be running and is not.
    ///
    /// Hosts were reconciled once, when the window opened. One that died
    /// afterwards — killed, crashed, its binary replaced by an install —
    /// left every queued being in its multiverse idle until something else
    /// happened to start another: a manager sat 84 minutes with six charges
    /// queued. Checked once a minute; starts only what is missing and never
    /// stops, pauses or re-scopes anything, which stays
    /// [`Self::reconcile_sequencer`]'s.
    fn revive_hosts(&mut self) {
        static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
        if cfg!(test) {
            return; // never spawn real hosts from a unit test's window
        }
        {
            let Ok(mut last) = LAST.lock() else { return };
            // The first look waits a minute too: startup's reconciliation
            // has just queued its hosts, which register as they start.
            let Some(at) = *last else {
                *last = Some(Instant::now());
                return;
            };
            if at.elapsed() < Duration::from_secs(60) {
                return;
            }
            *last = Some(Instant::now());
        }
        let root = kaos_universe::root::Root::active();
        let Ok(catalog) =
            kaos_universe::Catalog::open_in(&kaos_universe::universe_dir_in(&root.god_store()))
        else {
            return;
        };
        let global = kaos_agent::inference::sequential();
        let mut background = std::collections::BTreeSet::new();
        if let Some(studio) = self.abraxas.as_deref() {
            if studio.background_cast {
                background.insert(studio.open.id.clone());
            }
        }
        for tab in self.tabs.iter() {
            if let crate::Pane::Multiverse(studio) = &tab.content {
                if studio.background_cast {
                    background.insert(studio.open.id.clone());
                }
            }
        }
        let model = kaos_agent::provider::global_model();
        let cwd = self.cwd.clone();
        let mut revived = Vec::new();
        for multiverse in catalog.all() {
            let sequential = global || kaos_agent::inference::scope_sequential(&multiverse.root);
            let Some(parallel) = runtime_parallel(sequential, background.contains(&multiverse.id))
            else {
                continue;
            };
            if catalog.is_paused(&multiverse) {
                continue;
            }
            let scope = kaos_universe::host::Scope {
                multiverse: Some(multiverse.id.clone()),
                universe: None,
                parallel,
            };
            if root
                .scoped(|| kaos_universe::host::conflicting(&scope))
                .is_some()
            {
                continue;
            }
            root.scoped(|| {
                self.actions.submit_universe_host(
                    &scope,
                    Some(multiverse.root.as_path()),
                    &cwd,
                    &model,
                );
            });
            revived.push(multiverse.name.clone());
        }
        if !revived.is_empty() {
            self.notice = Some(format!(
                "restarted the background host for {} — the previous one had stopped",
                revived.join(", ")
            ));
        }
    }

    fn sync_abraxas_queue(&mut self) {
        let Some(voice) = self.abraxas.as_deref() else {
            return;
        };
        let queue = &voice.queued;
        let can_steer = voice.steering_inbox().is_some();
        for tab in self.tabs.iter_mut() {
            if let crate::Pane::Multiverse(studio) = &mut tab.content {
                if !studio.voice {
                    // Messages are immutable while queued. Compare identities
                    // so quiet frames do not copy every queued prompt.
                    if !studio
                        .mirrored_queue
                        .iter()
                        .map(|queued| &queued.id)
                        .eq(queue.iter().map(|queued| &queued.id))
                    {
                        studio.mirrored_queue.clone_from(queue);
                    }
                    studio.mirrored_can_steer = can_steer;
                }
            }
        }
    }

    /// Abraxas thinking, for the rail's activity badge.
    pub(crate) fn multiverse_active_count(&self) -> usize {
        self.tabs
            .iter()
            .filter_map(|tab| match &tab.content {
                crate::Pane::Multiverse(studio) => Some(studio.active_count()),
                _ => None,
            })
            .sum::<usize>()
            + self
                .abraxas
                .as_ref()
                .map_or(0, |abraxas| abraxas.active_count())
    }

    pub(crate) fn open_multiverse(&mut self) {
        let existing = self
            .tabs
            .iter()
            // Loom's own tab is another app; the Multiverse is the Classic one.
            .find_map(|tab| {
                matches!(&tab.content, crate::Pane::Multiverse(studio) if !studio.loom_app)
                    .then_some(tab.id)
            });
        match existing {
            Some(id) => {
                self.tabs.select(id);
            }
            None => {
                self.tabs.open(
                    "multiverse",
                    crate::Pane::Multiverse(Box::new({
                        let mut studio = Studio::open();
                        // With the app's Abraxas awake, this tab speaks through it.
                        studio.voice = self.abraxas.is_none();
                        studio
                    })),
                );
            }
        }
    }

    /// Open a God in the background, keeping the tab the person is on.
    pub(crate) fn open_god_quietly(&mut self, root: &Path) -> Result<(), String> {
        let already = self
            .tabs
            .iter()
            .any(|tab| matches!(&tab.content, crate::Pane::God(w) if w.root_path() == root));
        if already {
            return Ok(());
        }
        let active = self.tabs.active_id();
        // A God its background host is running opens as the hosted view, so
        // an order from the Multiverse or Loom (mute, arm, retry, stop) reaches
        // it through the host's inbox — or is refused saying why — instead of
        // failing on the lock the host holds for the whole turn.
        let mut workspace = crate::god::Workspace::open_root_or_hosted(root)?;
        workspace.migrate_run_ownership(&mut self.runs);
        self.tabs.open("god", crate::Pane::God(Box::new(workspace)));
        if let Some(active) = active {
            self.tabs.select(active);
        }
        Ok(())
    }

    /// Create a God in a universe, give it its objective, and open it in the
    /// background so it starts.
    pub(crate) fn found_god(
        &mut self,
        universe: &Universe,
        name: &str,
        objective: &str,
    ) -> Result<String, String> {
        let root = crate::god::Workspace::create(&self.cwd)?;
        let mut workspace = crate::god::Workspace::open_root(&root)?;
        workspace.rename(name)?;
        let id = workspace.god_id();
        // A universe's directory sits inside its multiverse's, so the registry
        // that owns this universe is the one beside it — not the root one.
        let registry_root = universe
            .root
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| universe.root.clone());
        kaos_universe::place(&Registry::open_in(&registry_root)?, &id, universe)?;
        workspace.assign(objective)?;
        workspace.migrate_run_ownership(&mut self.runs);
        let active = self.tabs.active_id();
        self.tabs.open("god", crate::Pane::God(Box::new(workspace)));
        if let Some(active) = active {
            self.tabs.select(active);
        }
        Ok(format!(
            "God {name} ({id}) founded in {} and started",
            universe.name
        ))
    }

    /// Carry out what the Cosmos asked for this frame.
    pub(crate) fn multiverse_requests(&mut self, tab: kaos_core::tabs::TabId) {
        self.studio_requests(Where::Tab(tab));
    }

    /// The Studio a request came from: a Multiverse tab, or the app's Abraxas.
    fn studio_at(&mut self, at: Where) -> Option<&mut Studio> {
        match at {
            Where::Tab(tab) => match self.tabs.get_mut(tab) {
                Some(crate::Pane::Multiverse(studio)) => Some(studio),
                _ => None,
            },
            Where::Abraxas => self.abraxas.as_deref_mut(),
        }
    }

    fn studio_requests(&mut self, at: Where) {
        let Some(studio) = self.studio_at(at) else {
            return;
        };
        let requests = std::mem::take(&mut studio.requests);
        // The mind the rites were decided with is the mind what they bring
        // forth runs on, when no other is named: a window whose KAOS_MODEL is
        // empty handed its children the offline provider, and every God and
        // Angel Abraxas founded sat failing on it.
        let model = studio.abraxas_model();
        let store = studio.store.clone();
        for request in requests {
            let mut from_abraxas = false;
            let mut background_apply = false;
            let result = match request {
                Request::OpenGod(root) => {
                    self.queue_god_open(&root, true);
                    Ok("Opening God…".to_string())
                }
                Request::Order { root, order } => {
                    let opened = match self.god_tab_for(&root) {
                        Some(_) => Ok(()),
                        None => self.open_god_quietly(&root),
                    };
                    opened.and_then(|()| {
                        let id = self
                            .god_tab_for(&root)
                            .ok_or("that God could not be opened here")?;
                        match self.tabs.get_mut(id) {
                            Some(crate::Pane::God(workspace)) => workspace.obey(&order),
                            _ => Err("that God could not be opened here".to_string()),
                        }
                    })
                }
                Request::Cast(casting, home) => {
                    from_abraxas = casting.by == "abraxas";
                    let mut registry = match home.registry() {
                        Ok(registry) => registry,
                        Err(error) => {
                            if let Some(studio) = self.studio_at(at) {
                                studio.notice = Some(error);
                            }
                            continue;
                        }
                    };
                    let mut host = EditorHost {
                        editor: self,
                        store: store.clone(),
                        home,
                        wakes: MAX_WAKES,
                    };
                    let outcome = delivery::apply(&mut registry, &casting, &mut host);
                    let mut lines = vec![outcome.summary()];
                    lines.extend(
                        outcome
                            .applied
                            .iter()
                            .chain(&outcome.queued)
                            .map(|(rite, answer)| format!("{rite} — {answer}")),
                    );
                    lines.extend(
                        outcome
                            .failed
                            .iter()
                            .map(|(rite, error)| format!("{rite} — failed: {error}")),
                    );
                    if outcome.ok() {
                        Ok(lines.join("\n"))
                    } else {
                        Err(lines.join("\n"))
                    }
                }
                Request::CastInBackground(casting, home) => {
                    from_abraxas = casting.by == "abraxas";
                    background_apply = true;
                    let cwd = self.cwd.clone();
                    match self
                        .actions
                        .submit_universe_cast(&casting, &home.id, &home.root, &cwd, &model)
                    {
                        Ok(task) => Ok(format!(
                            "started as background task #{task} \u{2014} see the Actions tab"
                        )),
                        Err(error) => Err(error),
                    }
                }
                // The tickbox. The host is a detached process like any other
                // background task, so the window it was started from is free to
                // close: what keeps it alive is the process registry, not this
                // tab.
                Request::Host {
                    registry,
                    scope,
                    model: host_model,
                } => {
                    let cwd = self.cwd.clone();
                    let what = scope.describe();
                    // Said here rather than left to the child, which would
                    // exit into a log with the tickbox still showing on.
                    if let Some(other) = kaos_universe::host::conflicting(&scope) {
                        if let Some(studio) = self.studio_at(at) {
                            studio.notice = Some(format!(
                                "a background host ({}) is already tending {}",
                                other.id,
                                kaos_universe::host::Scope::of(&other.argv).describe()
                            ));
                        }
                        continue;
                    }
                    let registry = scope.multiverse.is_some().then_some(registry.as_path());
                    let host_model = host_model.as_deref().unwrap_or(&model);
                    let task = self
                        .actions
                        .submit_universe_host(&scope, registry, &cwd, host_model);
                    Ok(format!(
                        "hosting {what} in the background \u{2014} task #{task} in the Actions tab"
                    ))
                }
                Request::StopHost(process) => kaos_universe::host::stop(&process)
                    .map(|()| "the background host stopped".to_string()),
                Request::StopMultiverse {
                    multiverse,
                    gods,
                    root,
                } => {
                    // A Multiverse tab is only a mirror when the app's main
                    // Abraxas is awake, so the owner's background runtime is
                    // switched off too. Abraxas's own turn is its own button.
                    if let Some(abraxas) = self.abraxas.as_deref_mut() {
                        if abraxas.open.id == multiverse.id {
                            abraxas.background_cast = false;
                            abraxas.view_dirty = true;
                        }
                    }
                    for tab in self.tabs.iter_mut() {
                        if let crate::Pane::Multiverse(studio) = &mut tab.content {
                            if studio.open.id == multiverse.id {
                                studio.background_cast = false;
                                studio.view_dirty = true;
                            }
                        }
                    }
                    let result = (|| {
                        let (mut catalog, _) = kaos_universe::Catalog::around(&multiverse.root)?;
                        catalog.pause(&multiverse)?;
                        let registry = multiverse.registry()?;
                        let universes = registry.all();
                        let mut errors = Vec::new();
                        let mut stopped_hosts = 0usize;
                        for record in kaos_universe::host::running().into_iter().filter(|record| {
                            if kaos_universe::host::root_of(&record.argv) != root {
                                return false;
                            }
                            let scope = kaos_universe::host::Scope::of(&record.argv);
                            universes.iter().any(|universe| {
                                scope.covers(
                                    (&multiverse.id, &multiverse.name),
                                    (&universe.id, &universe.name),
                                )
                            })
                        }) {
                            match kaos_universe::host::stop(&record.id) {
                                Ok(()) => stopped_hosts += 1,
                                Err(error) => errors.push(error),
                            }
                        }

                        let gods: std::collections::BTreeMap<String, PathBuf> =
                            gods.into_iter().collect();
                        let mut stopped_gods = std::collections::BTreeSet::new();
                        for tab in self.tabs.iter_mut() {
                            let crate::Pane::God(workspace) = &mut tab.content else {
                                continue;
                            };
                            if !gods.contains_key(&workspace.god_id()) {
                                continue;
                            }
                            let id = workspace.god_id();
                            workspace.stop_all();
                            stopped_gods.insert(id);
                        }
                        for (id, god_root) in &gods {
                            if stopped_gods.contains(id) {
                                continue;
                            }
                            match kaos_universe::workspace::stop_all(god_root) {
                                Ok(_) => {
                                    stopped_gods.insert(id.clone());
                                }
                                Err(error) => {
                                    errors.push(format!("could not stop God {id}: {error}"));
                                }
                            }
                        }
                        let summary = format!(
                            "{} paused; {stopped_hosts} background host(s) stopped; {} God(s) stopped and their queues cleared",
                            multiverse.name,
                            stopped_gods.len()
                        );
                        if errors.is_empty() {
                            Ok(summary)
                        } else {
                            Err(format!("{summary}. {}", errors.join("; ")))
                        }
                    })();
                    result
                }
                Request::ReconcileSequencer { root } => {
                    self.reconcile_sequencer(&store, &root, &model)
                }
                // Said to a Multiverse tab: it is the app's Abraxas that
                // answers, and the answer is on Home.
                Request::Ask { said, model } => match self.abraxas.as_deref_mut() {
                    Some(abraxas) => {
                        // This panel is another view of the same Abraxas. Its
                        // explicit model choice must reach the voice before
                        // the turn is started (an empty choice still means the
                        // global KAOS_MODEL, exactly as it does on Home).
                        abraxas.hear_with_model(said, model);
                        Ok("sent to Abraxas — its answer is on Home".to_string())
                    }
                    None => Err("Abraxas is not awake in this window".to_string()),
                },
                Request::ReportDirection(said) => match self.abraxas.as_deref_mut() {
                    Some(abraxas) => {
                        abraxas.remember_line(true, said);
                        Ok("report reply queued for Abraxas".into())
                    }
                    None => Err("Reply queued; Abraxas will handle it when available".into()),
                },
                Request::Steer(said) => {
                    let result = self
                        .abraxas
                        .as_deref_mut()
                        .ok_or_else(|| "Abraxas is not awake in this window".to_string())
                        .and_then(|abraxas| abraxas.steer_message(&said));
                    if result.is_ok() {
                        if let Some(studio) = self.studio_at(at) {
                            if studio.draft == said {
                                studio.draft.clear();
                            }
                        }
                    }
                    result.map(|()| "sent to the running Abraxas turn".into())
                }
                Request::App(app) => self.loom_app_request(at, app),
                Request::QueueControl { action, id } => self
                    .abraxas
                    .as_deref_mut()
                    .ok_or_else(|| "Abraxas is not awake in this window".to_string())
                    .and_then(|abraxas| {
                        let index = abraxas
                            .queued
                            .iter()
                            .position(|queued| queued.id == id)
                            .ok_or("That message is no longer queued")?;
                        abraxas.control_queue(action, index).map(|_| {
                            if action == "steer" {
                                "sent to the running Abraxas turn".to_string()
                            } else {
                                "queued message canceled".to_string()
                            }
                        })
                    }),
            };
            if let Some(studio) = self.studio_at(at) {
                // What the rites actually did goes back into the conversation
                // that proposed them; the proposal alone is not a result.
                if from_abraxas {
                    let (Ok(text) | Err(text)) = &result;
                    studio.remember_event(false, text.clone());
                    // A background cast has only been started: its outcome is
                    // not known yet for Abraxas to follow up on. Following up
                    // before it lands sees nothing applied and proposes the
                    // same work again — forever when Auto-accept is on.
                    if !background_apply {
                        studio.continue_after_rites(text);
                    }
                }
                match result {
                    Ok(summary) => studio.landed(summary),
                    Err(error) => studio.notice = Some(error),
                }
            }
        }
    }

    /// Make persistent Universe hosts agree with background and scheduling
    /// state. Background mode keeps the open multiverse executing across a
    /// restart; global/local sequence checks choose a sequential host, while
    /// background with both checks off chooses a parallel host. With neither,
    /// the multiverse pauses and its queued work waits intact.
    pub(crate) fn reconcile_sequencer(
        &mut self,
        store: &Path,
        root: &kaos_universe::root::Root,
        model: &str,
    ) -> Result<String, String> {
        let mut catalog = kaos_universe::Catalog::open_in(&kaos_universe::universe_dir_in(store))?;
        let global = kaos_agent::inference::sequential();
        let mut background = std::collections::BTreeSet::new();
        if let Some(studio) = self.abraxas.as_deref() {
            if studio.background_cast {
                background.insert(studio.open.id.clone());
            }
        }
        for tab in self.tabs.iter() {
            if let crate::Pane::Multiverse(studio) = &tab.content {
                if studio.background_cast {
                    background.insert(studio.open.id.clone());
                }
            }
        }
        // `(multiverse, parallel)`: sequence is a scheduling choice. A
        // background-enabled multiverse still runs when it is not sequenced.
        let mut desired = Vec::new();
        for multiverse in catalog.all() {
            let sequential = global || kaos_agent::inference::scope_sequential(&multiverse.root);
            let mode = runtime_parallel(sequential, background.contains(&multiverse.id));
            if let Some(parallel) = mode {
                catalog.resume(&multiverse)?;
                desired.push((multiverse, parallel));
            } else {
                catalog.pause(&multiverse)?;
            }
        }
        let desired_ids: std::collections::BTreeSet<&str> = desired
            .iter()
            .map(|(multiverse, _)| multiverse.id.as_str())
            .collect();
        let mut errors = Vec::new();
        let mut open_gods_changed = 0usize;
        let mut hosted_gods_unchanged = 0usize;
        for tab in self.tabs.iter_mut() {
            let crate::Pane::God(workspace) = &mut tab.content else {
                continue;
            };
            // A hosted God is already being reconciled by its background
            // owner.  Asking the read-only view to resume/pause agent 0
            // races that owner and turns an otherwise successful runtime
            // update into a misleading error (especially while a turn is
            // running).  The catalogue and host state above are the source
            // of truth; leave the hosted workspace untouched.
            if !workspace.owns() {
                hosted_gods_unchanged += 1;
                continue;
            }
            let home = catalog.home_of(&workspace.god_id());
            let action = if desired_ids.contains(home.id.as_str()) {
                "resume"
            } else {
                "pause"
            };
            match workspace.obey(&crate::god::Order::Agent {
                id: 0,
                action: action.into(),
            }) {
                Ok(_) => open_gods_changed += 1,
                Err(error) => errors.push(format!(
                    "could not {action} God {}: {error}",
                    workspace.god_id()
                )),
            }
        }

        let exact = |scope: &kaos_universe::host::Scope,
                     multiverse: &kaos_universe::Multiverse,
                     parallel: bool| {
            scope.universe.is_none()
                && scope.parallel == parallel
                && scope.multiverse.as_ref().is_some_and(|selector| {
                    selector.eq_ignore_ascii_case(&multiverse.id)
                        || selector.eq_ignore_ascii_case(&multiverse.name)
                })
        };
        let mut already = std::collections::BTreeSet::new();
        let mut stopped = 0usize;
        for record in kaos_universe::host::running()
            .into_iter()
            .filter(|record| kaos_universe::host::root_of(&record.argv) == *root)
        {
            let scope = kaos_universe::host::Scope::of(&record.argv);
            if let Some((multiverse, _)) = desired
                .iter()
                .find(|(multiverse, parallel)| exact(&scope, multiverse, *parallel))
            {
                already.insert(multiverse.id.clone());
                continue;
            }
            match kaos_universe::host::stop(&record.id) {
                Ok(()) => stopped += 1,
                Err(error) => errors.push(error),
            }
        }

        let cwd = self.cwd.clone();
        let mut started = 0usize;
        for (multiverse, parallel) in &desired {
            if already.contains(&multiverse.id) {
                continue;
            }
            let scope = kaos_universe::host::Scope {
                multiverse: Some(multiverse.id.clone()),
                universe: None,
                parallel: *parallel,
            };
            root.scoped(|| {
                self.actions.submit_universe_host(
                    &scope,
                    Some(multiverse.root.as_path()),
                    &cwd,
                    model,
                );
            });
            started += 1;
        }

        let parallel = desired.iter().filter(|(_, parallel)| *parallel).count();
        let sequential = desired.len() - parallel;
        let summary = format!(
            "runtime updated: {sequential} sequential, {parallel} parallel multiverse(s), {started} host(s) started, {stopped} stopped, {open_gods_changed} open God(s) updated, {hosted_gods_unchanged} hosted God(s) left to its host",
        );
        if errors.is_empty() {
            Ok(summary)
        } else {
            Err(format!("{summary}. {}", errors.join("; ")))
        }
    }

    fn god_tab_for(&self, root: &Path) -> Option<kaos_core::tabs::TabId> {
        self.tabs.iter().find_map(|tab| match &tab.content {
            crate::Pane::God(workspace) if workspace.root_path() == root => Some(tab.id),
            _ => None,
        })
    }
}

/// Messages whose delivery failed after the window stopped waiting for it.
/// [`Studio::collect_abraxas`] puts them back in the queue.
fn undelivered() -> std::sync::MutexGuard<'static, Vec<String>> {
    static UNDELIVERED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    UNDELIVERED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A message for a running Abraxas turn, appended in order off the window's
/// thread: a busy disk once held this send, and the window with it, for 28s.
///
/// The window waits a moment for the answer, so an ordinary failure is
/// reported as before and the caller keeps the message. Past that the window
/// carries on; a failure arriving later sends the message back to the queue,
/// so it is never dropped. One lock decides which side handles a failure.
fn deliver_follow_up(inbox: PathBuf, message: String) -> Result<(), String> {
    type Slot = (
        std::sync::Mutex<(bool, Option<Result<(), String>>)>,
        std::sync::Condvar,
    );
    let slot: std::sync::Arc<Slot> = std::sync::Arc::default();
    let task = slot.clone();
    kaos_core::write_behind::run(move || {
        let sent = kaos_core::inbox::send(&inbox, &message)
            .map_err(|error| error.to_string())
            .and_then(|()| {
                kaos_universe::append_line(
                    &inbox.with_extension("history"),
                    &serde_json::to_string(&message).unwrap_or_default(),
                )
            });
        let mut state = task
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.0 {
            state.1 = Some(sent);
            task.1.notify_all();
            return Ok(());
        }
        // The window moved on: a failure is ours to recover and report.
        sent.inspect_err(|_| undelivered().push(message))
            .map_err(|error| {
                format!("Could not deliver your message to Abraxas; it is queued again: {error}")
            })
    });
    let mut state = slot
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let deadline = Instant::now() + Duration::from_millis(250);
    while state.1.is_none() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            state.0 = true;
            return Ok(());
        }
        state = slot
            .1
            .wait_timeout(state, left)
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0;
    }
    state.1.take().unwrap_or(Ok(()))
}
#[cfg(test)]
mod tests {
    #[test]
    fn closing_abraxas_obeys_the_live_background_flag() {
        for background in [false, true] {
            let store = scratch("closing-background");
            let mut studio = Studio::open_in(store.clone());
            studio.oracle_session_dir = store.join("sessions");
            abraxas::keep_working(&studio.oracle_session_dir, background).unwrap();
            studio.keep_working = !background; // The live flag wins a stale view.
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            studio.oracle_cancel = Some(cancel.clone());
            drop(studio);
            assert_eq!(
                cancel.load(std::sync::atomic::Ordering::Relaxed),
                !background
            );
            let _ = std::fs::remove_dir_all(store);
        }
    }

    #[test]
    fn reopening_after_a_background_turn_finishes_recovers_its_answer_once() {
        let store = scratch("completed-background");
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.auto_accept = true;
        let result = studio.root().join("abraxas-fixture.result");
        std::fs::write(
            result.with_extension("receipt"),
            json!({
                "visual":true,"multiverse":studio.open.id,"universe":studio.focus,
                "auto_accept":false
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            &result,
            abraxas::worker::encode(&Ok(abraxas::Vision {
                speech: "The background work finished while the window was closed.".into(),
                source: None,
                casting: None,
                retries: Vec::new(),
            }))
            .to_string(),
        )
        .unwrap();
        studio.collect_retained_turn();
        assert_eq!(
            studio
                .conversation
                .iter()
                .filter(|line| line.text.contains("finished while the window was closed"))
                .count(),
            1
        );
        // The acknowledgement removes the receipt on the spot and queues the
        // sibling files for the write-behind thread; wait for it here.
        kaos_core::write_behind::flush();
        assert!(!result.exists());
        assert!(!result.with_extension("receipt").exists());
        studio.collect_retained_turn();
        assert_eq!(
            studio
                .conversation
                .iter()
                .filter(|line| line.text.contains("finished while the window was closed"))
                .count(),
            1
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn owner_and_reopened_window_land_a_completed_rite_exactly_once() {
        for orphan_first in [false, true] {
            let store = scratch("two-window-result");
            let mut owner = Studio::open_in(store.clone());
            owner.oracle_session_dir = store.join("sessions");
            owner.hold_followups = true;
            owner.set_auto_accept(true);
            owner.background_cast = true;
            let mut other = Studio::open_in(store.clone());
            other.oracle_session_dir = owner.oracle_session_dir.clone();
            other.hold_followups = true;
            other.background_cast = true;
            let result = owner.root().join("abraxas-two-windows.result");
            let casting = proposed_law(&owner);
            let value = abraxas::worker::encode(&Ok(abraxas::Vision {
                speech: "The recovery rite is ready.".into(),
                source: Some(casting.source.clone()),
                casting: Some(casting),
                retries: vec![],
            }));
            std::fs::write(
                result.with_extension("receipt"),
                json!({
                    "worker_pid":u32::MAX, "multiverse":owner.open.id, "universe":owner.focus,
                })
                .to_string(),
            )
            .unwrap();
            std::fs::write(&result, value.to_string()).unwrap();
            let (sender, receiver) = channel();
            sender.send(abraxas::worker::decode(&value)).unwrap();
            owner.oracle = Some((receiver, Instant::now()));
            owner.oracle_inbox = Some(result.with_extension("inbox"));
            owner.scheduled_checked = Instant::now();
            if orphan_first {
                other.collect_retained_turn();
            }
            owner.collect_abraxas();
            other.collect_retained_turn();
            owner.collect_retained_turn();
            assert_eq!(
                owner
                    .requests
                    .iter()
                    .chain(&other.requests)
                    .filter(|request| matches!(request, Request::CastInBackground(..)))
                    .count(),
                1
            );
            let lines: Vec<_> = owner
                .conversation
                .iter()
                .chain(&other.conversation)
                .collect();
            assert_eq!(
                lines
                    .iter()
                    .filter(|line| line.text == "The recovery rite is ready.")
                    .count(),
                1
            );
            assert!(!lines
                .iter()
                .any(|line| line.text.contains("could not complete")
                    || line.text.contains("before saving")));
            // The acknowledgement removes the receipt on the spot and queues
            // the sibling files for the write-behind thread; wait for it here.
            kaos_core::write_behind::flush();
            assert!(!result.exists());
            drop(owner);
            drop(other);
            let _ = std::fs::remove_dir_all(store);
        }
    }

    #[test]
    fn background_executes_parallel_when_sequence_is_off() {
        assert_eq!(runtime_parallel(false, true), Some(true));
        assert_eq!(runtime_parallel(true, true), Some(false));
        assert_eq!(runtime_parallel(true, false), Some(false));
        assert_eq!(runtime_parallel(false, false), None);
    }

    #[test]
    fn chain_search_matches_across_fields_without_changing_case() {
        assert!(chain_matches(
            "WORKING luna",
            &["Scribe", "worker", "working", "codex:luna"]
        ));
        assert!(chain_matches("a1b2", &["Ledger", "a1b2"]));
        assert!(!chain_matches(
            "paused luna",
            &["Scribe", "working", "codex:luna"]
        ));
        assert!(chain_matches("  ", &["anything"]));
    }

    #[test]
    fn upward_god_message_reaches_abraxas_and_survives_in_its_chat() {
        let store = scratch("upward-to-abraxas");
        let catalogue = kaos_universe::universe_dir_in(&store);
        kaos_universe::upward::post(
            &catalogue,
            "a1b2",
            "Ledger",
            "pm-lab",
            "origin",
            "question",
            "Should the release proceed?",
        )
        .unwrap();
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.hold_followups = true;
        studio.collect_upward();
        studio.await_upward_scan();

        let relayed = studio
            .conversation
            .last()
            .expect("Abraxas relays the message");
        assert!(!relayed.from_user);
        assert!(relayed.text.contains("NEEDS YOUR OPINION"));
        assert!(relayed.text.contains("Should the release proceed?"));
        assert!(studio.wants_attention());
        let chat = abraxas::Chat::open_in(&studio.oracle_session_dir, abraxas::CHAT_ID);
        assert!(chat
            .turns()
            .last()
            .is_some_and(|turn| turn.text.contains("Should the release proceed?")));
        assert!(kaos_universe::upward::drain(&catalogue).is_empty());
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn resuming_schedules_from_another_surface_releases_the_chat_pause() {
        let store = scratch("scheduled-resume");
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.hold_followups = true;
        studio.stop_abraxas();
        assert!(studio.oracle_paused);
        abraxas::pause_followups(&studio.oracle_session_dir, false).unwrap();
        studio.collect_schedules();
        assert!(!studio.oracle_paused);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn saving_a_mirror_cannot_resurrect_a_stale_abraxas_pause() {
        let store = scratch("live-pause-save");
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.oracle_paused = true; // A mirror loaded this before another surface resumed.
        abraxas::pause_followups(&studio.oracle_session_dir, false).unwrap();
        studio.save_now();
        let view: Value = serde_json::from_str(
            &std::fs::read_to_string(studio.root().join("cosmos.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(view["abraxasPaused"], false);
        assert!(!studio.oracle_paused);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[cfg(unix)]
    #[test]
    fn scheduled_results_reach_chat_and_keep_rites_in_the_acceptance_tray() {
        use std::os::unix::fs::PermissionsExt;
        // The worker opens its process log after spawning. Another test must
        // not switch or delete the shared process registry between those steps.
        let _guard = crate::runs::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let store = scratch("scheduled-chat");
        std::env::set_var(kaos_core::processes::ROOT_ENV, store.join("processes"));
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.scheduled_host_checked = Instant::now();
        studio.hold_followups = true;
        let registry = studio.registry().unwrap();
        let cosmos = World::read(&registry);
        let source = "(decree \"scheduled review\" \"Check the evidence\")";
        let casting = plan(
            source,
            &Officiant {
                registry: &registry,
                cosmos: &cosmos,
                universe: registry.active(),
                god: String::new(),
                by: "abraxas".into(),
            },
        )
        .unwrap();
        let reply = store.join("reply.json");
        std::fs::write(
            &reply,
            abraxas::worker::encode(&Ok(abraxas::Vision {
                speech: "Ready for scheduled review.".into(),
                source: Some(source.into()),
                casting: Some(casting),
                retries: Vec::new(),
            }))
            .to_string(),
        )
        .unwrap();
        let executable = store.join("worker");
        let context = abraxas::schedule::Context {
            registry: registry.root.clone(),
            universe: registry.active().id,
            model: "sim".into(),
            cwd: store.clone(),
            executable: executable.clone(),
        };
        let id = abraxas::schedule::create(
            &studio.oracle_session_dir,
            &context,
            "Check the scheduled evidence",
            abraxas::schedule::Options::default(),
        )
        .unwrap();
        let output = studio
            .oracle_session_dir
            .join("abraxas-schedules")
            .join(format!("{id}.result"));
        let quote = |path: &Path| format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"));
        std::fs::write(
            &executable,
            format!(
                "#!/bin/sh\ncat >/dev/null\ncp -- {} {}\n",
                quote(&reply),
                quote(&output)
            ),
        )
        .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let session_dir = studio.oracle_session_dir.clone();
        let host = std::thread::spawn(move || abraxas::schedule::host(&session_dir));
        let deadline = Instant::now() + Duration::from_secs(4);
        while studio.pending.is_none() && Instant::now() < deadline {
            studio.collect_schedules();
            std::thread::sleep(Duration::from_millis(20));
        }
        let received = studio.pending.is_some() && studio.scheduled_pending.is_some();
        let says = studio
            .conversation
            .iter()
            .filter(|line| line.text.contains("Ready for scheduled review."))
            .count();
        assert!(law::in_force(&registry, &registry.active()).is_empty());
        if received {
            studio.pending = None; // Dismiss, exactly as the consent tray does.
            studio.acknowledge_schedule();
        } else {
            abraxas::schedule::cancel(&studio.oracle_session_dir, &id).unwrap();
        }
        host.join().unwrap().unwrap();
        assert!(
            received,
            "the headless result must become a pending proposal"
        );
        assert_eq!(says, 1);
        assert!(abraxas::schedule::events(&studio.oracle_session_dir, &studio.root()).is_empty());
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    /// A message written while Abraxas works waits for its own turn: not
    /// while the turn runs, not while its plan waits for consent, not while
    /// Abraxas is stopped. It keeps its place in line, and a restart keeps
    /// the line.
    #[test]
    fn a_queued_message_waits_for_abraxas_to_be_free_and_survives_a_restart() {
        let store = scratch("abraxas-queue");
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.model = "unused".into();
        let (tx, rx) = channel();
        studio.oracle = Some((rx, Instant::now()));
        studio.queue_message("first".into());
        studio.queue_message("   ".into());
        studio.queue_message("second".into());
        assert_eq!(
            studio
                .queued
                .iter()
                .map(|queued| queued.message.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"],
            "blank asks are not queued"
        );

        studio.start_followup();
        assert_eq!(studio.queued.len(), 2, "a running turn is not interrupted");
        assert_eq!(studio.take_queued(), None);

        // The turn ends with a plan waiting for consent: the queue still waits.
        tx.send(Ok(abraxas::Vision {
            speech: "here is the plan".into(),
            source: Some("(plan)".into()),
            casting: Some(Casting {
                source: "(plan)".into(),
                universe: "origin".into(),
                god: String::new(),
                by: "abraxas".into(),
                at: 0,
                rites: vec![Rite::Forget {
                    universe: "origin".into(),
                }],
                steps: Vec::new(),
            }),
            retries: Vec::new(),
        }))
        .unwrap();
        studio.collect_abraxas();
        assert!(studio.oracle.is_none() && studio.pending.is_some());
        assert_eq!(
            studio.queued.len(),
            2,
            "a plan waiting for consent holds the queue"
        );

        // Stopped, it is held too, whatever else is free.
        studio.pending = None;
        studio.oracle_paused = true;
        studio.start_followup();
        assert_eq!(studio.queued.len(), 2, "Stop holds the queue");

        studio.save_now();
        let mut reopened = Studio::open_in(store.clone());
        assert_eq!(
            reopened
                .queued
                .iter()
                .map(|queued| queued.message.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"],
            "the line survives a restart"
        );
        assert_eq!(
            reopened.take_queued().as_deref(),
            Some("first"),
            "oldest first"
        );
        assert_eq!(reopened.queued[0].message, "second");
        drop(reopened);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn queued_message_buttons_cancel_and_steer_without_interrupting_the_turn() {
        let store = scratch("queue-controls");
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.model = "active-model".into();
        let (_send, receive) = channel();
        studio.oracle = Some((receive, Instant::now()));
        let inbox = store.join("active.inbox");
        studio.oracle_inbox = Some(inbox.clone());
        for message in ["keep", "cancel this", "steer this"] {
            studio.queue_message_with_model(message.into(), "next-model".into());
        }
        studio.save_now();
        let mut mirror = Studio::open_in(store.clone());
        mirror.voice = false;
        let ctx = crate::test_context();
        let click = |studio: &mut Studio, label: &str, index: usize| {
            let mut frame = |events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(300.0, 800.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| studio.queued_ui(ui, Ink::load()));
                    },
                )
            };
            for _ in 0..3 {
                let _ = frame(vec![]);
            }
            let output = frame(vec![]);
            let pos = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .nth(index)
                .expect("queue control is visible");
            for pressed in [true, false] {
                let _ = frame(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
        };
        click(&mut studio, "Cancel", 1);
        assert_eq!(
            studio
                .queued
                .iter()
                .map(|queued| queued.message.as_str())
                .collect::<Vec<_>>(),
            ["keep", "steer this"]
        );
        assert!(kaos_core::inbox::drain(&inbox).is_empty());
        click(&mut studio, "Steer now", 1);
        assert_eq!(kaos_core::inbox::drain(&inbox), ["steer this"]);
        assert_eq!(studio.queued.len(), 1);
        assert!(studio.oracle.is_some(), "the current turn stays active");
        assert_eq!(
            studio.model, "active-model",
            "steering keeps the running model"
        );
        assert_eq!(
            studio
                .conversation
                .iter()
                .filter(|line| line.from_user && line.text == "steer this")
                .count(),
            1
        );
        mirror.save_now();
        let reopened = Studio::open_in(store.clone());
        assert_eq!(
            reopened.queued, studio.queued,
            "a mirror save or restart cannot resurrect removed messages"
        );
        drop(reopened);
        drop(mirror);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    /// Abraxas resumes and pauses a Pleroma through the app, wholly: the
    /// catalogue flag, what keeps it running, its follow-ups and its host.
    #[test]
    fn abraxas_resumes_and_pauses_a_pleroma_wholly() {
        let store = scratch("resume-control");
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        abraxas::pause_followups(&studio.oracle_session_dir, true).unwrap();
        studio.oracle_paused = true;
        let open = studio.open.clone();
        studio.catalog().unwrap().pause(&open).unwrap();

        let resumed = studio.app_control(&json!({"action":"resume"})).unwrap();
        assert_eq!(resumed["kept_running_by"], "background");
        assert_eq!(
            resumed["status"],
            "catalogue resumed; host reconciliation is queued for the next frame; raise paused, held or failed beings with rites"
        );
        assert!(!studio.catalog().unwrap().is_paused(&open));
        assert!(studio.background_cast);
        assert!(!studio.oracle_paused);
        assert!(!abraxas::followups_paused(&studio.oracle_session_dir));
        assert!(studio
            .requests
            .iter()
            .any(|request| matches!(request, Request::ReconcileSequencer { .. })));

        if !kaos_agent::inference::sequential() {
            studio.requests.clear();
            studio.app_control(&json!({"action":"pause"})).unwrap();
            assert!(studio.catalog().unwrap().is_paused(&open));
            assert!(!studio.background_cast);
            assert!(studio
                .requests
                .iter()
                .any(|request| matches!(request, Request::ReconcileSequencer { .. })));
        }
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn queued_message_steering_preserves_failed_delivery_and_supports_adopted_workers() {
        let store = scratch("queue-steering");
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.queue_message("change direction".into());
        assert!(studio.control_queue("steer", 0).is_err());
        let inbox = store.join("turn.inbox");
        std::fs::create_dir_all(&inbox).unwrap();
        studio.adopted = Some(abraxas::schedule::Holder {
            pid: 123,
            result: Some(inbox.with_extension("result")),
        });
        assert!(
            studio.control_queue("steer", 0).is_err(),
            "failed writes retain the message"
        );
        assert_eq!(studio.queued.len(), 1);
        std::fs::remove_dir(&inbox).unwrap();
        std::fs::write(inbox.with_extension("result"), "{}").unwrap();
        assert!(
            studio.control_queue("steer", 0).is_err(),
            "a finished worker cannot take steering"
        );
        std::fs::remove_file(inbox.with_extension("result")).unwrap();
        studio.control_queue("steer", 0).unwrap();
        assert_eq!(kaos_core::inbox::drain(&inbox), ["change direction"]);
        assert!(studio.queued.is_empty());
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn a_clear_action_drains_every_queued_ask_and_reports_each_one() {
        let store = scratch("queue-clear");
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.queue_message("first ask".into());
        studio.queue_message_with_model("second ask".into(), "other-model".into());
        studio.queue_message("third ask".into());
        assert_eq!(studio.queued.len(), 3);

        let cleared = studio.control_queue("clear", 0).unwrap();
        assert_eq!(
            cleared["cleared"]
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| entry["message"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["first ask", "second ask", "third ask"],
            "clear reports every drained message in queue order"
        );
        assert_eq!(
            cleared["cleared"][1]["model"].as_str(),
            Some("other-model"),
            "each report carries the model the ask was queued with"
        );
        assert!(studio.queued.is_empty(), "clear empties the backlog");
        assert_eq!(
            cleared["queued"].as_array().map(Vec::len),
            Some(0),
            "the answer mirrors the emptied queue"
        );

        studio.queue_message("kept ask".into());
        studio.save_now();
        drop(studio);
        let reopened = Studio::open_in(store.clone());
        assert_eq!(
            reopened
                .queued
                .iter()
                .map(|queued| queued.message.as_str())
                .collect::<Vec<_>>(),
            ["kept ask"],
            "the queue restores on reopen, and the cleared asks are not resurrected"
        );
        drop(reopened);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn mirrored_queue_controls_follow_message_identity_as_the_queue_moves() {
        let store = scratch("queue-mirror");
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let mut voice = Studio::open_in(store.clone());
        voice.oracle_session_dir = store.join("sessions");
        voice.queue_message("same text".into());
        voice.queue_message("same text".into());
        let first = voice.queued[0].id.clone();
        let second = voice.queued[1].id.clone();
        editor.abraxas = Some(Box::new(voice));
        let mut panel = Studio::open_in(store.clone());
        panel.voice = false;
        let tab = editor
            .tabs
            .open("multiverse", crate::Pane::Multiverse(Box::new(panel)));
        editor.sync_abraxas_queue();
        editor
            .abraxas
            .as_mut()
            .unwrap()
            .control_queue("cancel", 0)
            .unwrap();
        if let Some(crate::Pane::Multiverse(panel)) = editor.tabs.get_mut(tab) {
            assert_eq!(panel.mirrored_queue.len(), 2);
            panel.request_queue_control("cancel", first);
        }
        editor.multiverse_requests(tab);
        assert_eq!(
            editor.abraxas.as_ref().unwrap().queued[0].id,
            second,
            "a stale click cannot cancel the next message"
        );
        if let Some(crate::Pane::Multiverse(panel)) = editor.tabs.get_mut(tab) {
            panel.request_queue_control("cancel", second);
        }
        editor.multiverse_requests(tab);
        editor.sync_abraxas_queue();
        assert!(editor.abraxas.as_ref().unwrap().queued.is_empty());
        assert!(
            matches!(editor.tabs.get(tab), Some(crate::Pane::Multiverse(panel)) if panel.mirrored_queue.is_empty())
        );
        drop(editor);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn abraxas_progress_survives_reopening_without_entering_the_answer() {
        let store = scratch("abraxas-progress");
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.model = "sim".into();
        studio.remember_line(true, "Inspect the project".into());
        let before = studio.said_count();
        let now = Instant::now();
        let every = Duration::from_secs(15);
        let (send, receive) = channel();
        studio.oracle = Some((receive, now));
        studio.poll_chat_progress_at(now, Some(every), false);
        assert_eq!(studio.oracle_updates.len(), 1);
        studio.oracle_trace.push("Reading the project files".into());
        studio.poll_chat_progress_at(now + Duration::from_secs(14), Some(every), false);
        assert_eq!(studio.oracle_updates.len(), 1);
        studio.poll_chat_progress_at(now + every, Some(every), false);
        assert_eq!(studio.oracle_updates.len(), 2);
        assert!(
            studio.oracle_updates[1].contains("Reading"),
            "{}",
            studio.oracle_updates[1]
        );
        assert!(studio.answer_after(before).is_none());
        send.send(Ok(abraxas::Vision {
            speech: "The project is ready.".into(),
            source: None,
            casting: None,
            retries: Vec::new(),
        }))
        .unwrap();
        studio.collect_abraxas();
        assert!(studio.oracle_progress.is_none());
        assert!(studio.oracle_updates.is_empty());
        assert_eq!(
            studio.answer_after(before).as_deref(),
            Some("The project is ready.")
        );
        let answer = studio.conversation.last().unwrap();
        assert_eq!(answer.updates.len(), 2);
        assert!(answer.saved_speech().get("updates").is_none());
        let reopened = read_conversation(&studio.root());
        assert_eq!(reopened.last().unwrap().updates, answer.updates);
        studio.poll_chat_progress_at(now + every * 2, Some(every), false);
        assert!(
            studio.oracle_updates.is_empty(),
            "completed turns cannot keep posting"
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn another_surfaces_turn_is_shown_here_never_landed_or_applied() {
        let store = scratch("telegram-turn");
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        // What the Telegram bot's worker saved, and the result only the bot
        // may land (a plan the window must not apply a second time).
        let mut chat = abraxas::Chat::open_in(&studio.oracle_session_dir, abraxas::CHAT_ID);
        chat.record("how is the shop?", "The shop is green.")
            .unwrap();
        let result = studio.root().join("telegram").join("abraxas-1.result");
        kaos_universe::atomic_write(
            &result,
            &json!({"speech":"The shop is green.","source":null,"casting":null,"retries":[]})
                .to_string(),
        )
        .unwrap();
        let holder = abraxas::schedule::Holder {
            pid: std::process::id(),
            result: Some(result.clone()),
        };
        assert_eq!(studio.surface_of(&holder).as_deref(), Some("Telegram"));
        let own = abraxas::schedule::Holder {
            pid: 1,
            result: Some(studio.root().join("abraxas-2.result")),
        };
        assert_eq!(
            studio.surface_of(&own),
            None,
            "a window's own turn is still adopted and landed"
        );

        let (send, receive) = channel();
        studio.holder_reading = Some(receive);
        send.send(Some(holder.clone())).unwrap();
        studio.adopt_orphan();
        assert_eq!(studio.oracle_activity, "Answering a message from Telegram");
        let (send, receive) = channel();
        studio.holder_reading = Some(receive);
        send.send(None).unwrap();
        studio.adopt_orphan();
        let shown: Vec<&str> = studio
            .conversation
            .iter()
            .map(|line| line.text.as_str())
            .collect();
        assert!(
            shown.contains(&"(from Telegram) how is the shop?"),
            "{shown:?}"
        );
        assert!(shown.contains(&"The shop is green."), "{shown:?}");
        assert!(result.exists(), "the bot's result is the bot's to collect");
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn a_slow_holder_probe_keeps_the_active_worker_until_it_answers() {
        let store = scratch("holder-probe");
        let mut studio = Studio::open_in(store.clone());
        let holder = abraxas::schedule::Holder {
            pid: 123,
            result: None,
        };
        studio.adopted = Some(holder.clone());
        let (send, receive) = channel();
        studio.holder_reading = Some(receive);
        studio.adopt_orphan();
        assert_eq!(studio.adopted, Some(holder));
        assert!(studio.holder_reading.is_some());
        send.send(None).unwrap();
        studio.adopt_orphan();
        assert!(studio.adopted.is_none());
        assert!(studio.holder_reading.is_none());
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn abraxas_progress_mirror_reads_real_worker_activity_without_repeating_it() {
        let store = scratch("progress-mirror");
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        let result = store.join("turn.result");
        studio.adopted = Some(abraxas::schedule::Holder {
            pid: std::process::id(),
            result: Some(result.clone()),
        });
        kaos_universe::atomic_write(
            &result.with_extension("progress"),
            &json!({"step":"Starting read README.md","at":1}).to_string(),
        )
        .unwrap();
        studio.collect_external_progress();
        assert!(
            studio.oracle_activity.starts_with("Reading `README.md`"),
            "{}",
            studio.oracle_activity
        );
        let now = Instant::now();
        let every = Duration::from_secs(15);
        studio.poll_chat_progress_at(now, Some(every), false);
        studio.collect_external_progress();
        studio.poll_chat_progress_at(now + every, Some(every), false);
        assert_eq!(studio.oracle_trace.len(), 1);
        assert_eq!(studio.oracle_updates.len(), 2);
        assert!(
            studio.oracle_updates[1].contains("(still going,"),
            "{}",
            studio.oracle_updates[1]
        );
        kaos_universe::atomic_write(
            &result.with_extension("progress"),
            &json!({"step":"Starting bash cargo test","at":2}).to_string(),
        )
        .unwrap();
        studio.collect_external_progress();
        studio.poll_chat_progress_at(now + every * 2, Some(every), false);
        assert_eq!(studio.oracle_updates.len(), 3);
        assert!(
            studio.oracle_updates[2].contains("Running the tests"),
            "{}",
            studio.oracle_updates[2]
        );
        assert!(!studio.oracle_updates[2].contains("cargo test"));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn stopping_rejects_late_rites_and_keeps_followups_paused_after_reopening() {
        let store = scratch("abraxas-stop");
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.auto_accept = true;
        studio.model = "unused".into();
        let (tx, rx) = channel();
        studio.oracle = Some((rx, Instant::now()));
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        studio.oracle_cancel = Some(cancel.clone());
        studio
            .oracle_unread
            .push_back("a queued continuation".into());
        studio.stop_abraxas();
        assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
        assert!(
            studio.oracle.is_some(),
            "keep ownership until the worker exits"
        );
        tx.send(Ok(abraxas::Vision {
            speech: "late reply".into(),
            source: Some("late ritual".into()),
            casting: Some(Casting {
                source: "late ritual".into(),
                universe: "origin".into(),
                god: String::new(),
                by: "abraxas".into(),
                at: 0,
                rites: Vec::new(),
                steps: Vec::new(),
            }),
            retries: Vec::new(),
        }))
        .unwrap();
        studio.collect_abraxas();
        assert!(studio.oracle.is_none());
        assert!(studio.pending.is_none());
        assert!(studio.accepted.is_empty());
        assert!(studio.applying.is_none());
        assert_eq!(studio.oracle_unread.len(), 1);
        assert!(abraxas::followups_paused(&studio.oracle_session_dir));
        assert!(studio
            .conversation
            .last()
            .unwrap()
            .text
            .starts_with("Stopped."));
        let reopened = Studio::open_in(store.clone());
        assert!(reopened.oracle_paused);
        drop(reopened);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn narrow_abraxas_panel_keeps_both_sides_of_the_conversation_readable() {
        let store = scratch("abraxas-narrow-messages");
        let mut studio = Studio::open_in(store.clone());
        let message = format!(
            "## MESSAGE heading\n\nMESSAGE {}\n\nMESSAGE {}\n\n- **MESSAGE detail:** {}\n\nMESSAGE final words remain reachable.",
            "A longer paragraph should wrap within this panel. ".repeat(8),
            "/a_long_path_without_spaces".repeat(8),
            "More details should also stay inside the conversation. ".repeat(6),
        );
        for from_user in [false, true] {
            studio.conversation = vec![Line {
                from_universe: false,
                from_user,
                text: message.clone(),
                at: 0,
                rite: None,
                acts: Vec::new(),
                updates: Vec::new(),
            }];
            let ctx = crate::test_context();
            // Reuse the context so narrowing also checks cached row heights.
            for (width, height) in [
                (700.0, 520.0),
                (260.0, 520.0),
                (220.0, 360.0),
                (180.0, 360.0),
                (360.0, 520.0),
            ] {
                let mut output = None;
                for _ in 0..4 {
                    output = Some(ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(width, height),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default()
                                .show(ctx, |ui| studio.abraxas_panel(ui, Ink::load()));
                        },
                    ));
                }
                let mut ending = None;
                for shape in output.unwrap().shapes {
                    if let egui::Shape::Text(text) = shape.shape {
                        if !text.galley.text().contains("MESSAGE") {
                            continue;
                        }
                        assert!(
                            !text.galley.elided,
                            "message truncated at {width}, user={from_user}"
                        );
                        for row in &text.galley.rows {
                            let bounds = row.rect.translate(text.pos.to_vec2());
                            if bounds.bottom() <= shape.clip_rect.top()
                                || bounds.top() >= shape.clip_rect.bottom()
                            {
                                continue;
                            }
                            assert!(
                                bounds.left() >= shape.clip_rect.left() - 1.0
                                    && bounds.right() <= shape.clip_rect.right() + 1.0,
                                "message clipped at {width}, user={from_user}: {bounds:?}, clip {:?}: {}",
                                shape.clip_rect, text.galley.text(),
                            );
                        }
                        if text.galley.text().contains("final words") {
                            let last = text
                                .galley
                                .rows
                                .last()
                                .unwrap()
                                .rect
                                .translate(text.pos.to_vec2());
                            ending = Some((last, shape.clip_rect));
                        }
                    }
                }
                assert!(
                    ending.is_some_and(|(bounds, clip)| clip.contains_rect(bounds)),
                    "message ending unreachable at {width}×{height}, user={from_user}: {ending:?}"
                );
            }
        }
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    /// A finished answer keeps its narration folded under it: one closed
    /// line, shown even when the turn took no tool steps, with heartbeats
    /// left out of the count.
    #[test]
    fn an_answer_folds_its_narration_under_it() {
        let store = scratch("abraxas-fold");
        let mut studio = Studio::open_in(store.clone());
        studio.conversation.push(Line { from_universe: false,
            from_user: false,
            text: "The answer itself.".into(),
            at: 0, rite: None, acts: Vec::new(), updates: vec![
                "\u{1e}FOLD_SAY\u{1f}say      Checking the ledger before answering.".into(),
                "\u{1e}FOLD_SAY\u{1f}say      Progress · 00:00:25 · 12:00:00 local · The run is still active, but no new progress or result has arrived. I’m waiting for the current operation to return.".into(),
            ] });
        let ctx = crate::test_context();
        let mut texts = Vec::new();
        for _ in 0..3 {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700.0, 600.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| studio.abraxas_panel(ui, Ink::load()));
                },
            );
            texts = output
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Text(text) => Some((text.pos.y, text.galley.text().to_string())),
                    _ => None,
                })
                .collect();
        }
        let y = |needle: &str| {
            texts
                .iter()
                .find(|(_, t)| t.contains(needle))
                .map(|(y, _)| *y)
        };
        let answer = y("The answer itself.").expect("the answer is drawn");
        let fold = y("worked · 1 note").unwrap_or_else(|| panic!("no fold: {texts:?}"));
        assert!(fold > answer, "the fold sits under the answer");
        assert!(
            y("Checking the ledger").is_none(),
            "the narration starts folded"
        );
        assert!(y("still active").is_none(), "heartbeats are not narration");
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn compact_abraxas_panel_keeps_the_red_stop_above_the_chat_and_answer_visible() {
        let store = scratch("abraxas-layout");
        let mut studio = Studio::open_in(store.clone());
        let (_tx, rx) = channel();
        studio.oracle = Some((rx, Instant::now()));
        studio.oracle_activity =
            "Checking a long tool path /this/is/a/long/path/inside/the/workspace".into();
        studio.queue_message("Queued direction stays visible".into());
        studio.conversation.push(Line { from_universe: false,
            from_user: false,
            text: "- **Status:** A long answer with several details to wrap inside the conversation.\nLast answer line.".into(),
            at: 0, rite: None, acts: Vec::new(), updates: Vec::new() });
        for width in [260.0, 360.0, 700.0] {
            let ctx = crate::test_context();
            for _ in 0..3 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 520.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| studio.abraxas_panel(ui, Ink::load()));
                    },
                );
                let mut stop_y = None;
                let mut stops = 0;
                let mut queued_y = None;
                let mut answer_y = None;
                for shape in output.shapes {
                    if let egui::Shape::Text(text) = shape.shape {
                        if ["Stop Abraxas", "Stop multiverse…"].contains(&text.galley.text()) {
                            stop_y = Some(text.pos.y);
                            stops += 1;
                            assert!(
                                shape
                                    .clip_rect
                                    .contains_rect(text.galley.rect.translate(text.pos.to_vec2())),
                                "{:?} is clipped at width {width}",
                                text.galley.text()
                            );
                        }
                        if text.galley.text().contains("Last answer") {
                            answer_y = Some(text.pos.y);
                            assert!(!text.galley.elided);
                            assert!(
                                shape
                                    .clip_rect
                                    .contains_rect(text.galley.rect.translate(text.pos.to_vec2())),
                                "the end of the answer is clipped at width {width}: galley={:?} translated={:?} clip={:?}",
                                text.galley.rect, text.galley.rect.translate(text.pos.to_vec2()), shape.clip_rect
                            );
                        }
                        if text
                            .galley
                            .text()
                            .contains("Queued direction stays visible")
                        {
                            queued_y = Some(text.pos.y);
                            assert!(
                                shape
                                    .clip_rect
                                    .contains_rect(text.galley.rect.translate(text.pos.to_vec2())),
                                "the queued message is clipped at width {width}"
                            );
                        }
                    }
                }
                assert_eq!(stops, 2, "both Stop buttons are drawn at width {width}");
                let stop_y = stop_y.expect("the Stop buttons are reachable");
                let queued_y = queued_y.expect("the queued message is visible");
                let answer_y = answer_y.expect("the answer is visible");
                assert!(
                    stop_y < answer_y,
                    "the Stop buttons stay above the conversation at width {width}"
                );
                assert!(
                    stop_y < queued_y,
                    "the queue stays under the top controls at width {width}"
                );
            }
        }
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    /// A turn under way on Home does not make the transcript lay itself out
    /// twice on every frame: a steady screen settles, and only a change in
    /// height asks for another pass.
    #[test]
    fn a_working_abraxas_does_not_redraw_home_forever() {
        let store = scratch("home-steady");
        let mut studio = Studio::open_in(store.clone());
        studio.hold_followups = true;
        for n in 0..30 {
            studio.remember_line(n % 2 == 0, format!("line {n}: {}", "words ".repeat(40)));
        }
        let (_sender, receiver) = channel();
        studio.oracle = Some((receiver, Instant::now()));
        studio.oracle_activity = "Reading the state".into();
        let ctx = crate::test_context();
        let mut discards = Vec::new();
        for frame in 0..30 {
            let before = crate::DISCARDS.with(std::cell::Cell::get);
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 800.0),
                    )),
                    time: Some(frame as f64 / 60.0),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        studio.abraxas_chat(ui, Ink::load(), 600.0);
                    });
                },
            );
            discards.push(crate::DISCARDS.with(std::cell::Cell::get) - before);
        }
        let late: usize = discards[10..].iter().sum();
        assert!(late <= 2, "a steady screen kept discarding: {discards:?}");
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn accepted_abraxas_receipt_queues_continuation_instead_of_ending_at_the_ui() {
        let store =
            std::env::temp_dir().join(format!("abraxas-receipt-{}", kaos_universe::stamp()));
        let mut studio = Studio::open_in(store.clone());
        studio.hold_followups = true; // This test never calls a provider.
        let (tx, rx) = channel();
        studio.applying = Some(rx);
        studio.applying_abraxas = true;
        tx.send(Ok(vec!["1 rite queued; execution pending".into()]))
            .unwrap();
        studio.collect_applied();
        assert!(studio.applying.is_none());
        assert_eq!(studio.oracle_unread.len(), 1);
        let message = studio.oracle_unread.pop_front().unwrap();
        assert!(message.contains("1 rite queued"));
        assert!(message.contains("queued is not applied or complete"));
        assert!(message.contains("original task"));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn followup_reaches_the_active_turn_without_restarting_it() {
        let store = std::env::temp_dir().join(format!("abraxas-steer-{}", kaos_universe::stamp()));
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        let (_sender, receiver) = channel();
        studio.oracle = Some((receiver, Instant::now()));
        let inbox = store.join("turn.inbox");
        studio.oracle_inbox = Some(inbox.clone());
        studio.summon("Check Lifewright first".into());
        assert!(studio.oracle.is_some(), "the original turn is still owned");
        assert_eq!(
            kaos_core::inbox::drain(&inbox),
            vec!["Check Lifewright first"]
        );
        assert_eq!(
            studio.conversation.last().unwrap().text,
            "Check Lifewright first"
        );
        assert!(std::fs::read_to_string(inbox.with_extension("history"))
            .unwrap()
            .contains("Lifewright"));
        studio.await_reading(true);
        drop(studio);
        std::fs::remove_dir_all(store).unwrap();
    }

    use super::*;

    /// What was said while the saved conversation was still being read stays,
    /// after it, and is not repeated when the read already found it in the file.
    #[test]
    fn a_late_history_lands_under_what_was_said_meanwhile() {
        let store = scratch("late-history");
        let mut studio = Studio::open_in(store.clone());
        let line = |at, text: &str| Line {
            from_user: true,
            from_universe: false,
            text: text.into(),
            at,
            rite: None,
            updates: Vec::new(),
            acts: Vec::new(),
        };
        studio.conversation = vec![line(3, "already in the file"), line(4, "only in memory")];
        studio.land_conversation(vec![line(1, "old"), line(3, "already in the file")]);
        let texts: Vec<&str> = studio
            .conversation
            .iter()
            .map(|l| l.text.as_str())
            .collect();
        assert_eq!(texts, ["old", "already in the file", "only in memory"]);
        let _ = std::fs::remove_dir_all(store);
    }

    /// Nothing that consults history runs until history has arrived: a report
    /// scanned against an empty conversation would be shown a second time.
    #[test]
    fn nothing_consults_history_before_it_lands() {
        let store = scratch("history-gate");
        let mut studio = Studio::open_in(store.clone());
        let (send, receive) = channel();
        studio.conversation_loading = Some(receive);
        studio.collect_abraxas();
        assert!(
            studio.conversation_loading.is_some(),
            "it waits for the read"
        );
        assert!(
            studio.upward.scanning.is_none(),
            "reports were scanned too early"
        );
        send.send(Vec::new()).unwrap();
        studio.collect_abraxas();
        assert!(studio.conversation_loading.is_none());
        let _ = std::fs::remove_dir_all(store);
    }

    pub(super) fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "kaos-cosmos-{name}-{}-{}",
            std::process::id(),
            kaos_universe::stamp()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    /// A God on disk, as the visual workspace writes one.
    pub(super) fn write_god(store: &Path, id: &str, name: &str) {
        let root = store.join(id);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("workspace.json"),
            json!({"version":1,"cwd":"/tmp","agents":[
                {"id":0,"name":name,"role":"manager","manager":null,"status":"idle","task":"Keep the books","queue":[]},
                {"id":1,"name":"Scribe","role":"worker","manager":0,"status":"idle","task":"Write it down","queue":[],
                 "vigil":{"every":900,"charge":"Check the ledger","last":0}}]}).to_string(),
        )
        .unwrap();
        std::fs::write(root.join("meta.json"), json!({"name":name}).to_string()).unwrap();
        let mut session =
            kaos_core::sessions::Session::new("claude".to_string(), "/tmp".to_string());
        session.push(kaos_core::sessions::Role::User, "Write it down");
        session.push(
            kaos_core::sessions::Role::Model,
            "Written, with the ledger attached.",
        );
        std::fs::create_dir_all(root.join("sessions")).unwrap();
        std::fs::write(root.join("sessions").join("0.session"), session.encode()).unwrap();
        std::fs::write(root.join("sessions").join("1.session"), session.encode()).unwrap();
    }

    /// "Open workspace" on a God's detail page takes you to the God's tab.
    #[test]
    fn opening_a_god_from_its_detail_page_shows_its_tab() {
        let store = scratch("detail-page-open");
        write_god(&store, "a1b2", "Ledger");
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let mut studio = Studio::open_in(store.clone());
        studio.await_reading(true);
        let tab = editor
            .tabs
            .open("multiverse", crate::Pane::Multiverse(Box::new(studio)));
        let root = store.join("a1b2");
        // The click the detail page performs.
        if let Some(crate::Pane::Multiverse(studio)) = editor.tabs.get_mut(tab) {
            studio.requests.push(super::Request::OpenGod(root.clone()));
        }
        editor.multiverse_requests(tab);
        assert_eq!(
            editor.notice.as_deref(),
            Some("Opening God…"),
            "the click must say it is opening"
        );
        assert!(
            !kaos_universe::workspace::open_wanted(&root),
            "only Take over tells a host to start no new turn; opening shows it live"
        );
        let ctx = crate::test_context();
        let deadline = Instant::now() + Duration::from_secs(10);
        while editor.god_tab(&root).is_none() && Instant::now() < deadline {
            editor.poll_god(&ctx);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            editor.god_tab(&root).is_some(),
            "the God's tab never appeared; notice is {:?}",
            editor.notice
        );
        assert!(
            !kaos_universe::workspace::open_wanted(&root),
            "once open, the God is the window's and the mark is gone"
        );
        drop(editor);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn a_multiverse_sequence_tick_is_live_state_not_a_queued_change() {
        let store = scratch("sequence-live-state");
        let mut studio = Studio::open_in(store.clone());
        studio.await_reading(true);
        let multiverse = studio.open.clone();

        studio.set_multiverse_sequential(&multiverse, true).unwrap();
        assert!(
            kaos_agent::inference::scope_sequential(&multiverse.root),
            "the running inference path sees the tick immediately"
        );
        assert_eq!(
            studio
                .multiverses
                .iter()
                .find(|(candidate, _)| candidate.id == multiverse.id)
                .map(|(_, state)| &state["sequential"]),
            Some(&Value::Bool(true)),
            "the Studio moves to the same new multiverse state in that call"
        );
        assert!(matches!(
            studio.requests.as_slice(),
            [Request::ReconcileSequencer { .. }]
        ));

        studio.sync(true);
        assert_eq!(
            studio
                .multiverses
                .iter()
                .find(|(candidate, _)| candidate.id == multiverse.id)
                .map(|(_, state)| &state["sequential"]),
            Some(&Value::Bool(true)),
            "a fresh store reading carries the live mode forward"
        );

        studio
            .set_multiverse_sequential(&multiverse, false)
            .unwrap();
        assert!(!kaos_agent::inference::scope_sequential(&multiverse.root));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn the_stop_buttons_clear_multiverse_and_abraxas_work_separately() {
        let store = scratch("stop-whole-multiverse");
        write_god(&store, "a1b2", "Ledger");
        write_god(&store, "c3d4", "Archive");
        std::fs::copy(
            store.join("a1b2/sessions/1.session"),
            store.join("a1b2/sessions/0.session"),
        )
        .unwrap();
        std::fs::copy(
            store.join("c3d4/sessions/1.session"),
            store.join("c3d4/sessions/0.session"),
        )
        .unwrap();
        for id in ["a1b2", "c3d4"] {
            let workspace_path = store.join(id).join("workspace.json");
            let mut workspace: Value =
                serde_json::from_str(&std::fs::read_to_string(&workspace_path).unwrap()).unwrap();
            workspace["auto"] = false.into();
            workspace["dispatch_enabled"] = false.into();
            workspace["agents"][0]["queue"] = json!(["discard this queued work"]);
            std::fs::write(&workspace_path, workspace.to_string()).unwrap();
        }

        let root = kaos_universe::universe_dir_in(&store);
        let catalog = kaos_universe::Catalog::open_in(&root).unwrap();
        let multiverse = catalog.open_one();
        let registry = multiverse.registry().unwrap();
        registry.place("a1b2", &registry.active()).unwrap();
        registry.place("c3d4", &registry.active()).unwrap();

        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        editor.open_god_quietly(&store.join("a1b2")).unwrap();
        let mut abraxas = Studio::open_in(store.clone());
        abraxas.oracle_session_dir = store.join("sessions");
        abraxas.await_reading(true);
        abraxas.queued.push_back(QueuedAsk::new(
            "discard this queued ask".into(),
            "sim".into(),
        ));
        let selector = abraxas.open.id.clone();
        // Never inspect or stop a real host while this regression test runs.
        kaos_universe::root::Root::Project(store.join("isolated-host-root"))
            .scoped(|| abraxas.stop_multiverse(&selector));
        assert!(
            !abraxas.oracle_paused,
            "stopping the multiverse leaves Abraxas alone"
        );
        assert_eq!(abraxas.queued.len(), 1);
        assert!(matches!(
            abraxas.requests.as_slice(),
            [Request::StopMultiverse { multiverse: requested, gods, .. }]
                if requested.id == multiverse.id
                    && gods.iter().map(|(id, _)| id.as_str())
                        .collect::<std::collections::BTreeSet<_>>()
                        == std::collections::BTreeSet::from(["a1b2", "c3d4"])
        ));

        editor.abraxas = Some(Box::new(abraxas));
        editor.studio_requests(Where::Abraxas);
        let catalog = kaos_universe::Catalog::open_in(&root).unwrap();
        assert!(catalog.is_paused(&multiverse));
        assert!(!editor.abraxas.as_ref().unwrap().oracle_paused);
        assert!(
            !editor.abraxas.as_ref().unwrap().background_cast,
            "the multiverse stop must not restart the background runtime on the next launch"
        );
        let abraxas = editor.abraxas.as_deref_mut().unwrap();
        abraxas.stop_abraxas_now();
        assert!(abraxas.oracle_paused);
        assert!(
            abraxas.queued.is_empty(),
            "Stop Abraxas clears its own queue"
        );

        for id in ["a1b2", "c3d4"] {
            let saved: Value = serde_json::from_str(
                &std::fs::read_to_string(store.join(id).join("workspace.json")).unwrap(),
            )
            .unwrap();
            let manager = saved["agents"]
                .as_array()
                .unwrap()
                .iter()
                .find(|agent| agent["id"] == 0)
                .unwrap();
            assert_eq!(manager["status"], "stopped", "{id}");
            assert_eq!(manager["held"], true, "{id}");
            assert_eq!(manager["queue"], json!([]), "{id}");
        }

        drop(editor);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn explicit_resume_resolves_the_multiverse_and_carries_its_model_to_work() {
        // Host discovery consults the process registry. Isolate it so a real
        // Kaos host cannot suppress this test's startup request.
        let _guard = crate::runs::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let processes = std::env::temp_dir().join(format!(
            "kaos-direct-resume-processes-{}-{}",
            std::process::id(),
            kaos_universe::stamp()
        ));
        std::fs::create_dir_all(&processes).unwrap();
        std::env::set_var(kaos_core::processes::ROOT_ENV, &processes);

        let store = scratch("direct-resume");
        let root = kaos_universe::universe_dir_in(&store);
        let mut catalog = kaos_universe::Catalog::open_in(&root).unwrap();
        let pm_lab = catalog.create("pm-lab").unwrap();
        let registry = pm_lab.registry().unwrap();
        let origin = registry.active();
        write_god(&store, "a1b2", "Modeler");
        registry.place("a1b2", &origin).unwrap();
        catalog.claim("a1b2", &pm_lab).unwrap();
        catalog.pause(&pm_lab).unwrap();

        let workspace = store.join("a1b2/workspace.json");
        let mut state: Value =
            serde_json::from_str(&std::fs::read_to_string(&workspace).unwrap()).unwrap();
        state["agents"][0]["status"] = "failed".into();
        state["agents"][0]["model"] = "ollama:qwen".into();
        state["agents"][0]["last_prompt"] = "Improve the model".into();
        state["agents"][1]["status"] = "done".into();
        state["agents"][1]["model"] = "".into();
        kaos_universe::atomic_write(&workspace, &state.to_string()).unwrap();

        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        // Land the rites on the apply thread in this unit test. The default
        // background route is exercised by the editor request tests and needs
        // the outer Editor to launch its task process.
        studio.background_cast = false;
        assert_eq!(studio.open.id, kaos_universe::multiverse::PRIMORDIAL);
        studio.summon("resume the pm-lab with anthropic:opus".into());
        // A binding records where it runs: the studio carries the canonical id.
        assert!(
            studio.oracle.is_none(),
            "the explicit command is resolved, not guessed by a model turn"
        );
        assert_eq!(
            studio.open.id,
            kaos_universe::multiverse::PRIMORDIAL,
            "a proposal does not switch or resume the multiverse"
        );
        assert!(studio.pending.is_some() && studio.consent_asking);
        assert!(studio.applying.is_none());
        assert!(studio.requests.is_empty(), "nothing starts before Apply");
        let untouched: Value =
            serde_json::from_str(&std::fs::read_to_string(&workspace).unwrap()).unwrap();
        assert_eq!(untouched["agents"][0]["model"], "ollama:qwen");
        assert_eq!(untouched["agents"][0]["status"], "failed");
        let waiting_catalog = kaos_universe::Catalog::open_in(&root).unwrap();
        assert!(waiting_catalog.is_paused(&pm_lab));
        assert_eq!(
            waiting_catalog.open_one().id,
            kaos_universe::multiverse::PRIMORDIAL
        );

        let approved = studio.pending.clone().unwrap();
        studio.accept(approved);
        assert_eq!(studio.open.id, pm_lab.id);
        assert!(studio.requests.iter().any(|request| matches!(
            request,
            Request::Host {
                model: Some(model),
                ..
            } if model == "anthropic:claude-opus-5"
        )));

        for _ in 0..600 {
            studio.collect_applied();
            if studio.applying.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(studio.applying.is_none(), "the direct resume rites landed");
        let landed: Value =
            serde_json::from_str(&std::fs::read_to_string(&workspace).unwrap()).unwrap();
        assert_eq!(landed["agents"][0]["model"], "anthropic:claude-opus-5");
        assert_eq!(landed["agents"][1]["model"], "anthropic:claude-opus-5");
        assert_eq!(landed["agents"][0]["status"], "queued");
        assert_eq!(landed["agents"][0]["queue"], json!(["Improve the model"]));
        let session = kaos_core::sessions::Session::decode(
            &std::fs::read_to_string(store.join("a1b2/sessions/1.session")).unwrap(),
        )
        .unwrap();
        assert_eq!(session.model, "anthropic:claude-opus-5");
        let catalog = kaos_universe::Catalog::open_in(&root).unwrap();
        assert!(!catalog.is_paused(&pm_lab));
        assert_eq!(catalog.open_one().id, pm_lab.id);

        drop(studio);
        let _ = std::fs::remove_dir_all(store);
        let _ = std::fs::remove_dir_all(processes);
    }

    #[test]
    fn pushback_discards_the_rejected_rites_and_revised_rites_require_approval() {
        let store = scratch("proposal-pushback");
        let mut studio = Studio::open_in(store.clone());
        studio.voice = false; // hand the revision request off; never call a model in this test
        let rejected = Casting {
            source: "((charge \"0\" \"do the wrong thing\"))".into(),
            universe: kaos_universe::universes::ORIGIN.into(),
            god: "a1b2".into(),
            by: "abraxas".into(),
            at: 1,
            rites: vec![Rite::Charge {
                god: "a1b2".into(),
                being: "0".into(),
                message: "do the wrong thing".into(),
            }],
            steps: Vec::new(),
        };
        studio.pending = Some(rejected.clone());
        studio.pending_resume = Some(ResumeApproval {
            source: rejected.source.clone(),
            multiverse: studio.open.clone(),
            model: "anthropic:claude-opus-5".into(),
        });
        studio.proposal_feedback = "Use the auditor, and do not touch Modeler".into();
        studio.push_back_on(&rejected);

        assert!(studio.pending.is_none());
        assert!(studio.applying.is_none(), "rejected rites were not applied");
        assert!(studio.revision_requires_approval);
        assert!(studio.pending_resume.is_some());
        let Request::Ask { said, .. } = studio.requests.pop().unwrap() else {
            panic!("pushback is sent to Abraxas as a revision request");
        };
        assert!(said.contains("Use the auditor"));
        assert!(said.contains("do the wrong thing"));

        // Even a globally enabled Auto-accept cannot make the corrected plan
        // skip the approval the person explicitly asked to see again.
        studio.auto_accept = true;
        let revised = Casting {
            source: "((attune \"1\" \"claude:sonnet\") (charge \"1\" \"audit only\"))".into(),
            rites: vec![
                Rite::Attune {
                    god: "a1b2".into(),
                    being: "1".into(),
                    model: "claude:sonnet".into(),
                },
                Rite::Charge {
                    god: "a1b2".into(),
                    being: "1".into(),
                    message: "audit only".into(),
                },
            ],
            ..rejected
        };
        studio.land(abraxas::Vision {
            speech: "Revised as requested.".into(),
            source: Some(revised.source.clone()),
            casting: Some(revised.clone()),
            retries: Vec::new(),
        });
        assert!(studio
            .pending
            .as_ref()
            .is_some_and(|pending| pending.source == revised.source));
        assert!(studio
            .pending_resume
            .as_ref()
            .is_some_and(|approval| approval.source == revised.source));
        assert_eq!(
            studio.pending_resume.as_ref().unwrap().model,
            "claude:sonnet"
        );
        assert!(studio.applying.is_none());
        assert!(!studio.revision_requires_approval);

        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    /// A store the size of a busy multiverse: many Gods, many agents, several
    /// universes, several multiverses, and a chronicle with a real history in
    /// it. Times what the place does on every beat.
    fn populate(store: &Path, multiverses: usize, universes: usize, gods: usize, agents: usize) {
        let root = kaos_universe::universe_dir_in(store);
        let mut catalog = kaos_universe::Catalog::open_in(&root).unwrap();
        let mut worlds = vec![catalog.open_one()];
        for m in 1..multiverses {
            worlds.push(catalog.create(&format!("World {m}")).unwrap());
        }
        let mut n = 0usize;
        for world in &worlds {
            let mut registry = world.registry().unwrap();
            let mut all = vec![registry.resolve(kaos_universe::universes::ORIGIN).unwrap()];
            for u in 1..universes {
                all.push(
                    registry
                        .create(&format!("u{u}"), &format!("Universe {u}"))
                        .unwrap(),
                );
            }
            for universe in &all {
                for l in 0..8 {
                    kaos_universe::law::decree(
                        universe,
                        &Law::new(&format!("law{l}"), "Ship tested.", &universe.id),
                    )
                    .unwrap();
                }
                let chronicle = Chronicle::open(universe);
                for f in 0..600 {
                    chronicle
                        .remember(&Fact::new(
                            &universe.id,
                            &format!("god{}", f % 7),
                            "did",
                            "thing",
                            "a line of text about it",
                        ))
                        .unwrap();
                }
                for _ in 0..(gods / universes).max(1) {
                    let id = format!("{n:06x}");
                    n += 1;
                    big_god(store, &id, &format!("God {id}"), agents);
                    registry.place(&id, universe).unwrap();
                }
            }
        }
    }

    fn big_god(store: &Path, id: &str, name: &str, agents: usize) {
        let root = store.join(id);
        std::fs::create_dir_all(&root).unwrap();
        let mut list = vec![
            json!({"id":0,"name":name,"role":"manager","manager":null,"status":"idle","task":"Keep the books","queue":[],
            "tokens":{"prompt":1200,"output":400,"calls":3}}),
        ];
        for a in 1..agents {
            list.push(json!({"id":a,"name":format!("agent{a}"),"role":"worker","manager":(a-1)/3,"status":"idle",
                "task":"Write it down","queue":[], "tokens":{"prompt":900,"output":300,"calls":2}}));
        }
        std::fs::write(
            root.join("workspace.json"),
            json!({"version":1,"cwd":"/tmp","agents":list}).to_string(),
        )
        .unwrap();
        std::fs::write(root.join("meta.json"), json!({"name":name}).to_string()).unwrap();
    }

    /// What the place costs at a size, rather than at a fixture.
    ///
    /// Run with
    /// `MULTIVERSE_SCALE=3,5,500,50 cargo test -p kaos-visual --lib --release
    /// scale_bench -- --ignored --nocapture`, where the four numbers are
    /// multiverses, universes each, Gods and agents each. It prints rather
    /// than asserts: a wall-clock number is not a thing CI can hold honest.
    /// What it shows is the shape — the window's own thread must do no reading
    /// at all, and a frame must not grow with the store.
    #[test]
    #[ignore = "builds a whole multiverse on disk and prints timings"]
    fn scale_bench() {
        let store = scratch("scale");
        let (mv, un, gods, agents) = std::env::var("MULTIVERSE_SCALE")
            .ok()
            .and_then(|v| {
                let bits: Vec<usize> = v.split(',').filter_map(|b| b.parse().ok()).collect();
                (bits.len() == 4).then(|| (bits[0], bits[1], bits[2], bits[3]))
            })
            .unwrap_or((3usize, 5usize, 60usize, 24usize));
        let built = Instant::now();
        populate(&store, mv, un, gods, agents);
        eprintln!("built in {:?}", built.elapsed());

        let opened = Instant::now();
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.hold_followups = true;
        let returned = opened.elapsed();
        studio.await_reading(true);
        eprintln!(
            "Studio::open_in            {returned:?} to open, {:?} to fill · Gods {} · agents {}",
            opened.elapsed(),
            studio.world.gods.len(),
            studio
                .world
                .gods
                .iter()
                .map(|g| g.beings.len())
                .sum::<usize>()
        );

        // What the window's own thread spends on a beat. This is the number
        // that used to be a stutter: everything below it happens elsewhere.
        for _ in 0..4 {
            studio.synced = Instant::now() - RESYNC * 2;
            let t = Instant::now();
            studio.sync(false);
            eprintln!("beat, on the window       {:?}", t.elapsed());
            studio.await_reading(true);
        }

        // What one reading costs the reader, quiet and after a God moved.
        for (what, touch) in [("quiet", false), ("after a God is written", true)] {
            if touch {
                let god = studio.world.gods[0].root.join("workspace.json");
                let text = std::fs::read_to_string(&god).unwrap();
                std::fs::write(&god, text).unwrap();
            }
            let wish = studio.wish(false);
            let t = Instant::now();
            let reading = read(wish);
            eprintln!("reading, {what:<22} {:?}", t.elapsed());
            studio.adopt(reading);
        }
        let wish = studio.wish(true);
        let t = Instant::now();
        let reading = read(wish);
        eprintln!("reading, the slow beat     {:?}", t.elapsed());
        studio.adopt(reading);

        // What growing the whole picture costs: a body per agent of every God
        // there is, and the one thing here that is not bounded by the beat.
        let t = Instant::now();
        let grove = grow_grove(
            &studio.multiverses,
            &studio.world,
            &studio.open.id,
            &studio.flights,
            false,
        );
        eprintln!(
            "the whole grove            {:?}  bodies={}",
            t.elapsed(),
            grove.roots.iter().map(tree::Limb::count).sum::<usize>()
        );
        drop(grove);

        // A whole frame, drawn headless, as the window draws one.
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 1000.0),
            )),
            ..Default::default()
        };
        for face in [Face::Home, Face::Workspace] {
            studio.face = face;
            let _ = ctx.run(input(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| studio.ui(ui, Ink::load()));
            });
            let (mut worst, mut total, rounds) = (Duration::ZERO, Duration::ZERO, 30);
            for _ in 0..rounds {
                let t = Instant::now();
                let _ = ctx.run(input(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| studio.ui(ui, Ink::load()));
                });
                let each = t.elapsed();
                worst = worst.max(each);
                total += each;
            }
            eprintln!(
                "frame {face:?}: mean {:?}  worst {:?}  bodies {}",
                total / rounds,
                worst,
                studio.grove.roots.len()
            );
        }
        let _ = std::fs::remove_dir_all(&store);
    }

    #[test]
    #[ignore = "prints release timings for Abraxas rendering and message arrival"]
    fn performance_audit_abraxas_chat() {
        for count in [20, 500, 2000] {
            for width in [360.0, 1100.0] {
                let store = scratch(&format!("perf-abraxas-{count}-{width}"));
                let mut studio = Studio::open_in(store.clone());
                studio.oracle_session_dir = store.join("sessions");
                studio.hold_followups = true;
                studio.voice = false;
                let line = |n, text| Line {
                    from_universe: false,
                    from_user: n % 2 == 0,
                    text,
                    at: n,
                    rite: None,
                    acts: Vec::new(),
                    updates: Vec::new(),
                };
                studio.conversation = (0..count)
                    .map(|n| {
                        line(
                            n,
                            format!(
                                "Message {n}: {}",
                                "The **result** is checked. Evidence is in `output.txt`.\n\n"
                                    .repeat(8)
                            ),
                        )
                    })
                    .collect();
                let ctx = crate::test_context();
                let frame = |studio: &mut Studio| {
                    let start = Instant::now();
                    let _ = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(width, 800.0),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default()
                                .show(ctx, |ui| studio.abraxas_panel(ui, Ink::load()));
                        },
                    );
                    start.elapsed().as_secs_f64() * 1000.0
                };
                let cold_ms = frame(&mut studio);
                let mut times: Vec<_> = (0..30).map(|_| frame(&mut studio)).collect();
                times.sort_by(f64::total_cmp);
                let answer = "## Progress\n\nI read the code, checked the test output, and verified the result.\n\n- First finding\n- Second finding\n\n".repeat(100);
                let arrival_bytes = answer.len();
                studio.conversation.push(line(count + 1, answer));
                let arrival_max_ms = (0..5).map(|_| frame(&mut studio)).fold(0.0, f64::max);
                println!(
                    "PERF {}",
                    json!({"case":"abraxas_chat","messages":count,"width":width,
                    "cold_ms":cold_ms,"p50_ms":times[15],"p95_ms":times[28],"max_ms":times[29],
                    "arrival_bytes":arrival_bytes,"arrival_max_ms":arrival_max_ms})
                );
                drop(studio);
                let _ = std::fs::remove_dir_all(store);
            }
        }
    }

    #[test]
    fn unchanged_reader_results_do_not_wake_the_window() {
        let store = scratch("reader-wake");
        write_god(&store, "aaaa", "Warden");
        let mut studio = Studio::open_in(store.clone());
        studio.await_reading(true);
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let _ = ctx.run(egui::RawInput::default(), |_| {});
        }
        let (wake, heard) = channel();
        ctx.set_request_repaint_callback(move |_| {
            let _ = wake.send(());
        });
        studio.wake = Some(ctx);
        studio.synced = Instant::now() - RESYNC * 2;
        studio.sync(false);
        studio.await_reading(true);
        assert!(
            heard.recv_timeout(Duration::from_millis(30)).is_err(),
            "an unchanged read must stay quiet"
        );

        write_god(&store, "bbbb", "Scribe");
        studio.synced = Instant::now() - RESYNC * 2;
        studio.sync(false);
        studio.await_reading(true);
        heard
            .recv_timeout(Duration::from_secs(2))
            .expect("changed state wakes the window");
        assert_eq!(studio.world.gods.len(), 2);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    /// The window does no reading. The beat sends a wish and comes straight
    /// back; a quiet store is not copied again and the picture is not grown
    /// again; and whatever the reader is doing, the window never loses the
    /// world and the picture it is drawing from.
    ///
    /// This is the whole of why a multiverse with many Gods in it stopped
    /// stuttering, so it is the thing to break a build over.
    #[test]
    fn the_window_reads_nothing_and_keeps_what_it_is_drawing() {
        let store = scratch("reader");
        write_god(&store, "aaaa", "Warden");
        let mut studio = Studio::open_in(store.clone());
        assert!(
            studio.unread && studio.reading,
            "the place opens by asking, not by waiting"
        );
        assert!(
            studio.registry().is_ok(),
            "but the world it opens on is founded before it returns"
        );
        studio.await_reading(true);
        assert!(!studio.unread, "the first reading lands");
        assert!(!studio.world.gods.is_empty(), "and brings a world");
        assert!(!studio.grove.roots.is_empty(), "and a picture");

        // A quiet beat finds nothing worth sending back, and takes nothing.
        let reading = read(studio.wish(false));
        assert!(
            reading.world.is_none(),
            "a store that has not moved is not copied again"
        );
        assert!(
            reading.grove.is_none(),
            "and its picture is not grown again"
        );
        studio.adopt(reading);
        assert!(!studio.world.gods.is_empty(), "the world is still there");
        assert!(!studio.grove.roots.is_empty(), "and so is the picture");

        // A God founded is read, and regrows the picture.
        write_god(&store, "bbbb", "Scribe");
        let reading = read(studio.wish(false));
        assert!(reading.world.is_some(), "a store that moved is read again");
        assert!(reading.grove.is_some(), "and its picture grown again");
        studio.adopt(reading);
        assert_eq!(studio.world.gods.len(), 2);
        assert_eq!(studio.tally.beings, 4, "the counts are counted with it");

        // The beat the window itself runs: a wish goes out and it returns at
        // once, still holding everything it draws from.
        studio.synced = Instant::now() - RESYNC * 2;
        let at = Instant::now();
        studio.sync(false);
        let beat = at.elapsed();
        assert!(studio.reading, "a wish went out");
        assert!(
            beat < Duration::from_millis(50),
            "the window waits on nothing: {beat:?}"
        );
        // Nothing the window draws from may go out with the wish. The frame
        // that asks is the frame that draws, so anything lent to the reader
        // rather than copied for it is missing from the picture at exactly the
        // beat — which is what the chain flickering was.
        assert!(!studio.grove.roots.is_empty(), "the picture stayed");
        assert!(!studio.world.gods.is_empty(), "the world stayed");
        assert!(
            !studio.multiverses.is_empty(),
            "the multiverses stayed — the chain is drawn from them"
        );
        assert!(!studio.universes.is_empty(), "and so are their universes");
        studio.await_reading(true);
        assert!(!studio.reading);

        // Turning laws on regrows the picture without reading the store.
        let before = studio.grove.roots[0].count();
        kaos_universe::law::decree(
            &studio.registry().unwrap().resolve("").unwrap(),
            &Law::new("tested", "Ship tested.", "origin"),
        )
        .unwrap();
        studio.tree.layers.laws = true;
        studio.grove_laws = true;
        studio.grove_open = studio.open.id.clone();
        studio.grove = studio.grow_grove();
        assert!(
            studio.grove.roots[0].count() > before,
            "a law hangs in the picture when the layer is on"
        );
        let _ = std::fs::remove_dir_all(&store);
    }

    /// A household whose managers report to each other, and one whose manager
    /// is gone: the picture ends, and nobody in it is lost.
    /// The "Runs in the background" tickbox answers from the processes, and it
    /// has to be right about *which* row may switch a host off. A host started
    /// for a whole multiverse keeps every universe in it running, and a
    /// universe row that offered to end it from there would stop four other
    /// universes without saying so.
    #[test]
    fn the_background_tickbox_says_who_is_hosting_and_who_may_switch_it_off() {
        // The tickbox answers from the machine-wide process registry, and this
        // crate's other tests point that registry (a process-wide env var) at
        // their own scratch directories under REGISTRY_LOCK. Without the same
        // guard this test reads whatever registry the parallel tests happen to
        // have left pointed at — or the real one, with the desk's live hosts in
        // it — and its "nothing is hosting yet" assertion answers to that, not
        // to the fixture.
        let _guard = crate::runs::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // The var persists after another test releases the lock, so the lock
        // alone is not enough: point the registry at an empty scratch of our
        // own for the duration, as the actions/runs tests do.
        let registry = std::env::temp_dir().join(format!(
            "kaos-multiverse-hosting-registry-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&registry).expect("registry");
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);
        let store = scratch("hosting");
        let mut studio = Studio::open_in(store.clone());
        studio.sync(true);
        let here = studio.open.id.clone();
        let origin = Registry::open_in(&kaos_universe::universe_dir_in(&store))
            .unwrap()
            .resolve(kaos_universe::universes::ORIGIN)
            .unwrap();
        let host = |argv: &[&str]| kaos_core::processes::Record {
            id: "h0".into(),
            pid: std::process::id(),
            label: format!("{} · test", kaos_universe::host::LABEL),
            cwd: store.clone(),
            started: 0,
            argv: argv.iter().map(|word| (*word).to_string()).collect(),
        };

        assert!(
            studio.host_of_universe(&origin).is_none(),
            "nothing is hosting yet"
        );
        assert!(studio.host_of_multiverse().is_none());

        // A host for every universe of this multiverse.
        studio.hosts = vec![host(&["universe", "run", "--foreground", "--mv", &here])];
        assert_eq!(
            studio.host_of_multiverse().map(|(_, mine)| mine),
            Some(true),
            "the multiverse row started it, so the multiverse row may end it"
        );
        assert_eq!(
            studio.host_of_universe(&origin).map(|(_, mine)| mine),
            Some(false),
            "origin is running, but ending that host is not this row's to offer"
        );

        // A host for one universe: the narrow row owns the switch, and the
        // multiverse above it is not being hosted at all.
        studio.hosts = vec![host(&[
            "universe",
            "run",
            "--foreground",
            "--mv",
            &here,
            "--in",
            &origin.id,
        ])];
        assert_eq!(
            studio.host_of_universe(&origin).map(|(_, mine)| mine),
            Some(true)
        );
        assert!(
            studio.host_of_multiverse().is_none(),
            "one universe of it is not the whole multiverse"
        );

        // A host for everything there is covers this universe too, and is
        // nobody here's to end.
        studio.hosts = vec![host(&["universe", "run", "--foreground"])];
        assert_eq!(
            studio.host_of_universe(&origin).map(|(_, mine)| mine),
            Some(false)
        );
        assert_eq!(
            studio.host_of_multiverse().map(|(_, mine)| mine),
            Some(false)
        );
        std::fs::remove_dir_all(&store).ok();
        let _ = std::fs::remove_dir_all(&registry);
    }

    #[test]
    fn a_knot_of_managers_ends_the_branch_instead_of_growing_it_forever() {
        let store = scratch("knot");
        let root = store.join("c3d4");
        std::fs::create_dir_all(&root).unwrap();
        let agent = |id: u64, name: &str, manager: Value| json!({"id":id,"name":name,"role":"worker","manager":manager,"status":"idle","task":"Work","queue":[]});
        std::fs::write(
            root.join("workspace.json"),
            json!({"version":1,"cwd":"/tmp","agents":[
                agent(0, "Head", Value::Null),
                // Two managers who report to each other, reachable from nobody.
                agent(1, "Knot", json!(2)),
                agent(2, "Tangle", json!(1)),
                // A being whose manager was erased.
                agent(3, "Orphan", json!(97))]})
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            root.join("meta.json"),
            json!({"name":"Tangled"}).to_string(),
        )
        .unwrap();
        let mut studio = Studio::open_in(store.clone());
        studio.sync(true);

        let grove = studio.grow_grove();
        let mut names = Vec::new();
        let mut stack: Vec<&tree::Limb> = grove.roots.iter().collect();
        while let Some(limb) = stack.pop() {
            names.push(limb.label.clone());
            stack.extend(limb.children.iter());
        }
        for name in ["Head", "Knot", "Tangle", "Orphan"] {
            assert_eq!(
                names.iter().filter(|label| *label == name).count(),
                1,
                "{name} is drawn exactly once: {names:?}"
            );
        }
        std::fs::remove_dir_all(&store).ok();
    }

    /// The system is one chain: Abraxas speaks to all of it, and the ladder
    /// walks multiverses → universes → Gods → agents. Every face draws at
    /// desktop and compact widths, the picture shows every multiverse and the
    /// ties across it, a second multiverse shares nothing with the first, and
    /// the view survives reopening.
    /// The front page as a person meets it, rendered to PNGs in both themes
    /// when KAOS_SKY_SHOTS names a directory: the Abraxas box above, the
    /// Pleroma below it.
    #[test]
    fn home_shots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for light in [false, true] {
            let store = scratch("home-shot");
            let mut studio = Studio::open_in(store.clone());
            let ink = Ink::in_mode(light);
            let ctx = crate::test_context();
            crate::theme::install_theme(&ctx, ink);
            crate::theme::install_fonts(&ctx);
            let mut atlas = shot::Atlas::default();
            for n in 0..60 {
                // Hold the store's reading off so the fixture stays drawn.
                studio.grove = heavens::tests::grove(4, 6);
                studio.grove_laws = studio.tree.layers.laws;
                studio.grove_open = studio.open.id.clone();
                studio.unread = false;
                studio.synced = Instant::now();
                studio.face = Face::Home;
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 1000.0),
                        )),
                        time: Some(1.0 + n as f64 * 0.1),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| studio.ui(ui, ink));
                    },
                );
                atlas.absorb(&output);
                if n == 59 {
                    shot::rasterise(&ctx, output, ink, &atlas)
                        .save_png(
                            dir.join(format!("home-{}.png", if light { "light" } else { "dark" })),
                        )
                        .unwrap();
                }
            }
            drop(studio);
            let _ = std::fs::remove_dir_all(store);
        }
    }

    /// There is one Abraxas. A Studio that is not its voice (a Multiverse tab
    /// once the app's Abraxas is awake) never runs a turn of its own: what is
    /// said to it, asked or queued, goes to the voice as a request.
    #[test]
    fn a_tab_that_is_not_the_voice_hands_what_is_said_to_abraxas() {
        let store = scratch("not-the-voice");
        let mut tab = Studio::open_in(store.clone());
        tab.voice = false;
        tab.model = "sim".into();
        tab.summon("what is running?".into());
        tab.queue_message("and then this".into());
        assert!(tab.oracle.is_none(), "no turn of its own");
        assert!(tab.queued.is_empty(), "no queue of its own");
        let asked: Vec<&str> = tab
            .requests
            .iter()
            .filter_map(|r| match r {
                Request::Ask { said, .. } => Some(said.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(asked, ["what is running?", "and then this"]);
        assert!(
            tab.requests.iter().all(|request| matches!(
                request,
                Request::Ask { model, .. } if model == "sim"
            )),
            "the mirrored panel carries its model choice to the one Abraxas voice"
        );
        drop(tab);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn the_abraxas_voice_uses_the_model_selected_in_its_multiverse_panel() {
        let store = scratch("panel-model");
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let mut voice = Studio::open_in(store.clone());
        // Keep the request queued so this regression test observes routing
        // without launching a provider process.
        let (_sender, receiver) = channel();
        voice.oracle = Some((receiver, Instant::now()));
        editor.abraxas = Some(Box::new(voice));

        let mut panel = Studio::open_in(store.clone());
        panel.voice = false;
        panel.model = "ollama:qwen3:14b".into();
        panel.summon("which model are you using?".into());
        let tab = editor
            .tabs
            .open("multiverse", crate::Pane::Multiverse(Box::new(panel)));
        editor.multiverse_requests(tab);

        let voice = editor.abraxas.as_deref_mut().expect("Abraxas voice");
        assert_eq!(
            voice.queued.front().map(|queued| queued.message.as_str()),
            Some("which model are you using?")
        );
        assert_eq!(
            voice.queued.front().map(|queued| queued.model.as_str()),
            Some("ollama:qwen3:14b"),
            "a busy Abraxas keeps the model with the queued turn"
        );
        voice.oracle = None;
        assert_eq!(
            voice.take_queued().as_deref(),
            Some("which model are you using?")
        );
        assert_eq!(
            voice.model, "ollama:qwen3:14b",
            "the selected model becomes active with that turn"
        );
        let _ = std::fs::remove_dir_all(store);
    }

    /// Abraxas's chat as Home draws it — a question, a set answer with a
    /// table, a chart and a flow, the fold of the work that made it, and a
    /// turn under way saying what it does — rendered when KAOS_SKY_SHOTS
    /// names a directory.
    #[test]
    fn live_probe() {
        let store = scratch("live-probe");
        let mut studio = Studio::open_in(store.clone());
        studio.conversation = vec![Line {
            from_universe: false,
            from_user: true,
            text: "probe".into(),
            at: 0,
            rite: None,
            updates: Vec::new(),
            acts: Vec::new(),
        }];
        let act = |kind: &str, tool: &str, say: Option<(&str, &str)>| {
            let mut v = json!({"kind": kind, "tool": tool, "took_ms": 10, "tokens_out": 5,
                "thought": "Thinking hard."});
            if let Some((what, why)) = say {
                v["say"] = json!({"what": what, "why": why, "how": "1k written"});
            }
            converse::Act::of(&v)
        };
        let (_tx, rx) = channel();
        studio.oracle = Some((rx, Instant::now()));
        studio.acts = (0..15)
            .map(|n| {
                act(
                    "bash",
                    &format!("bash: step {n}"),
                    Some(("bash: step", &format!("Step number {n} of many"))),
                )
            })
            .collect();
        studio.oracle_updates = vec!["A narrated paragraph lands here.".into()];
        let ink = Ink::load();
        for (w, h) in [
            (900.0, 700.0),
            (700.0, 520.0),
            (700.0, 260.0),
            (420.0, 520.0),
            (420.0, 260.0),
            (260.0, 520.0),
        ] {
            let ctx = crate::test_context();
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w, h),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| studio.abraxas_panel(ui, ink));
                    },
                ));
            }
            for s in output.unwrap().shapes.iter() {
                if let egui::Shape::Text(t) = &s.shape {
                    let text = t.galley.text();
                    if text.contains("earlier steps")
                        || text.contains("Step number 14")
                        || text.contains("A narrated paragraph")
                        || text.contains("Thinking hard.")
                        || text.contains("probe")
                    {
                        println!(
                            "SIZE {w}x{h} clip={:?} pos={:?} rect={:?} text={:?}",
                            s.clip_rect, t.pos, t.galley.rect, text
                        );
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn abraxas_chat_shots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let act = |kind: &str, tool: &str, ms: u64, say: Option<(&str, &str)>| {
            let mut v = json!({"kind": kind, "tool": tool, "took_ms": ms, "tokens_out": 420,
                "thought": "Reading the spend ledger for each Aeon before charting it."});
            if let Some((what, why)) = say {
                v["say"] = json!({"what": what, "why": why, "how": "1.2k written · 38s"});
            }
            converse::Act::of(&v)
        };
        let answer = "## Spend this week\n\nThree Aeons ran work; **Origin** carried most of it.\n\n| Aeon | Runs | Spend |\n|---|---:|---:|\n| Origin | 14 | $0.42 |\n| Ledger | 5 | $0.13 |\n| Kenoma | 2 | $0.04 |\n\n```chart\ntitle: Spend by Aeon\nunit: $\nOrigin: 0.42\nLedger: 0.13\nKenoma: 0.04\n```\n\n> [!NOTE] Ledger's watcher is idle; nothing is stuck.\n\n```flow\nAbraxas -> Origin: charges\nOrigin -> Lead\nLead -> Scribe: reports\n```\n\n- [x] spend read from receipts\n- [ ] Kenoma has no Fate yet";
        for light in [false, true] {
            let store = scratch("abraxas-shot");
            let mut studio = Studio::open_in(store.clone());
            studio.model = "ollama:qwen3:4b".into();
            studio.conversation = vec![
                Line {
                    from_universe: false,
                    from_user: true,
                    text: "What did each Aeon spend this week? Chart it.".into(),
                    at: 0,
                    rite: None,
                    updates: Vec::new(),
                    acts: Vec::new(),
                },
                Line {
                    from_universe: false,
                    from_user: false,
                    text: answer.into(),
                    at: 0,
                    rite: None,
                    updates: vec![
                        "\u{1e}FOLD_SAY\u{1f}say      I'm reading each Aeon's receipts to total what it spent.".into(),
                        "\u{1e}FOLD_SAY\u{1f}say      Origin carries most of the spend; checking Ledger's watcher before charting.".into(),
                    ],
                    acts: vec![
                        act(
                            "bash",
                            "bash: kaos pleroma receipts --mv home",
                            2300,
                            Some((
                                "bash: kaos pleroma receipts",
                                "Reading every receipt to total the spend",
                            )),
                        ),
                        act("read", "read_file .pleroma/rituals/main.rebis", 40, None),
                        act("bash", "bash: kaos app state", 120, None),
                    ],
                },
                Line {
                    from_universe: false,
                    from_user: true,
                    text: "Now open the Runs tab and check the last failure.".into(),
                    at: 0,
                    rite: None,
                    updates: Vec::new(),
                    acts: Vec::new(),
                },
            ];
            let (_tx, rx) = channel();
            studio.oracle = Some((rx, Instant::now()));
            studio.oracle_updates = vec![
                "\u{1e}FOLD_SAY\u{1f}say      Opening Runs so you can follow along, then reading the last failed run's log.".into(),
            ];
            studio.acts = vec![
                act(
                    "bash",
                    "bash: kaos app open runs",
                    90,
                    Some((
                        "bash: kaos app open runs",
                        "Opening Runs so you can see what I am reading",
                    )),
                ),
                act("bash", "bash: kaos app state", 60, None),
                act("read", "read_file /home/facu/.kaos/runs/81/log", 30, None),
            ];
            let ink = Ink::in_mode(light);
            let ctx = crate::test_context();
            crate::theme::install_theme(&ctx, ink);
            crate::theme::install_fonts(&ctx);
            let mut atlas = shot::Atlas::default();
            for n in 0..6 {
                studio.synced = Instant::now();
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(900.0, 1500.0),
                        )),
                        time: Some(1.0 + n as f64 * 0.1),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| studio.abraxas_chat(ui, ink, 1300.0));
                    },
                );
                atlas.absorb(&output);
                if n == 5 {
                    shot::rasterise(&ctx, output, ink, &atlas)
                        .save_png(dir.join(format!(
                            "abraxas-{}.png",
                            if light { "light" } else { "dark" }
                        )))
                        .unwrap();
                }
            }
            studio.oracle = None;
            drop(studio);
            let _ = std::fs::remove_dir_all(store);
        }
    }

    #[test]
    fn map_inspector_stays_inside_a_split_panel_and_its_close_button_works() {
        let store = scratch("map-inspector-bounds");
        write_god(
            &store,
            "a1b2",
            "Bot Stewardship with a very long workspace title",
        );
        let mut studio = Studio::open_in(store.clone());
        studio.sync(true);
        studio.tree.mode = tree::Mode::Map;
        let ctx = crate::test_context();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut atlas = shot::Atlas::default();
        for (size, tab) in [egui::vec2(640.0, 600.0), egui::vec2(300.0, 250.0)]
            .into_iter()
            .flat_map(|size| {
                [Inspector::Detail, Inspector::Output, Inspector::Activity].map(|tab| (size, tab))
            })
        {
            let panel = egui::Rect::from_min_size(egui::pos2(480.0, 200.0), size);
            studio.apply_tree(vec![tree::Action::Inspect(
                tree::Spot::at(&studio.open.id, Key::God("a1b2".into())),
                tab,
            )]);
            let frame = |studio: &mut Studio, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 900.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(panel), |ui| {
                                ui.set_clip_rect(panel);
                                studio.tree.map.ui(
                                    ui,
                                    Ink::load(),
                                    &studio.grove,
                                    studio.tree.layers,
                                    None,
                                    panel.height(),
                                    false,
                                );
                            });
                        });
                        studio.map_inspector_ui(ctx, Ink::load());
                    },
                )
            };
            let mut output = None;
            for _ in 0..5 {
                let next = frame(&mut studio, vec![]);
                atlas.absorb(&next);
                output = Some(next);
            }
            let rect = egui::containers::AreaState::load(&ctx, egui::Id::new("map-item-inspector"))
                .unwrap()
                .rect();
            assert!(
                panel.contains_rect(rect),
                "inspector escaped {panel:?}: {rect:?}"
            );
            let pos = egui::pos2(rect.right() - 14.0, rect.top() + 14.0);
            let next = frame(
                &mut studio,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
            );
            atlas.absorb(&next);
            assert!(
                !studio.map_inspector,
                "inspector close button unreachable at {size:?}"
            );
            if let Some(dir) = std::env::var_os("KAOS_LAYOUT_SHOTS") {
                let dir = PathBuf::from(dir);
                std::fs::create_dir_all(&dir).unwrap();
                shot::rasterise(&ctx, output.unwrap(), Ink::load(), &atlas)
                    .save_png(dir.join(format!("map-inspector-{}-{}.png", size.x, size.y)))
                    .unwrap();
            }
        }
        drop(studio);
        std::fs::remove_dir_all(store).unwrap();
    }

    #[test]
    fn chain_search_follows_its_list_instead_of_hiding_the_next_rung() {
        let store = scratch("chain-scope");
        let mut studio = Studio::open_in(store.clone());
        let mv = studio.open.id.clone();
        studio.trail = Trail::to_universe(&mv, "origin");
        studio.refresh_chain_scope();
        studio.chain_query = "Ledger".into();
        studio.trail = Trail::to_god(&mv, "origin", "a1b2");
        studio.refresh_chain_scope();
        assert!(studio.chain_query.is_empty());
        studio.chain_query = "worker".into();
        studio.trail = Trail::to_agent(&mv, "origin", "a1b2", 1);
        studio.refresh_chain_scope();
        assert_eq!(
            studio.chain_query, "worker",
            "same agent list preserves its search"
        );
        studio.trail = Trail::to_god(&mv, "origin", "c3d4");
        studio.refresh_chain_scope();
        assert!(studio.chain_query.is_empty());
        studio.await_reading(true);
        drop(studio);
        std::fs::remove_dir_all(store).unwrap();
    }

    #[test]
    fn expand_map_and_return_preserve_the_workspace_and_rack() {
        let store = scratch("expand-map");
        write_god(&store, "a1b2", "Ledger");
        let mut studio = Studio::open_in(store.clone());
        studio.sync(true);
        studio.tree.mode = tree::Mode::Map;
        studio.face = Face::Workspace;
        let ctx = crate::test_context();
        let frame = |studio: &mut Studio, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1300.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| studio.ui(ui, Ink::load()));
                },
            )
        };
        for (label, expanded) in [("Expand Map", true), ("Return to panels", false)] {
            let mut last = None;
            for _ in 0..4 {
                last = Some(frame(&mut studio, vec![]));
            }
            let output = last.unwrap();
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{label} is missing"));
            frame(&mut studio, vec![egui::Event::PointerMoved(pos)]);
            frame(
                &mut studio,
                vec![
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
            );
            frame(&mut studio, vec![]);
            assert_eq!(studio.tree.map.expanded, expanded);
            assert_eq!(studio.face, Face::Workspace);
            if expanded {
                assert!(studio.tree.map.bounds().unwrap().width() > 1200.0);
            }
        }
        studio.await_reading(true);
        drop(studio);
        std::fs::remove_dir_all(store).unwrap();
    }

    #[test]
    fn expanded_map_plays_the_whole_multiverse_as_a_rack() {
        let store = scratch("rack");
        write_god(&store, "a1b2", "Ledger");
        let mut studio = Studio::open_in(store.clone());
        studio.sync(true);
        studio.tree.mode = tree::Mode::Map;
        studio.tree.map.expanded = true;
        studio.face = Face::Workspace;
        let ctx = crate::test_context();
        let mut atlas = shot::Atlas::default();
        let size = egui::vec2(1600.0, 1000.0);
        let mut frame = |studio: &mut Studio, events| {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| studio.ui(ui, Ink::load()));
                },
            );
            atlas.absorb(&output);
            output
        };
        let texts = |output: &egui::FullOutput| -> Vec<String> {
            output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                    _ => None,
                })
                .collect()
        };
        for _ in 0..4 {
            frame(&mut studio, vec![]);
        }
        let kinds: Vec<_> = studio.tree.map.rack().iter().map(|m| m.kind).collect();
        assert_eq!(
            kinds.len(),
            rack::Kind::ALL.len(),
            "the full rack is laid out"
        );
        for kind in rack::Kind::ALL {
            assert!(kinds.contains(&kind), "{kind:?} is in the rack");
        }
        let playing: Vec<_> = studio.tree.map.frames().iter().map(|f| f.kind).collect();
        assert!(
            playing.contains(&rack::Kind::Abraxas) && playing.contains(&rack::Kind::Output),
            "Abraxas and a scope play in the first view: {playing:?}"
        );
        let output = frame(&mut studio, vec![]);
        let seen = texts(&output);
        assert!(
            seen.iter().any(|t| t.contains("Choose a God or agent")),
            "an unpatched scope follows the empty selection"
        );
        // Patch the scope to the God: it plays that God's output on its own,
        // while the place's selection stays where it was.
        let scope = studio
            .tree
            .map
            .rack()
            .iter()
            .find(|m| m.kind == rack::Kind::Output)
            .unwrap()
            .id;
        let god = tree::Spot::at(&studio.open.id, Key::God("a1b2".into()));
        studio.tree.map.retarget(scope, Some(god.clone()));
        let mut output = None;
        for _ in 0..4 {
            output = Some(frame(&mut studio, vec![]));
        }
        assert_eq!(
            studio.selected, None,
            "patching a scope leaves the selection"
        );
        assert!(
            studio.lenses.contains_key(&scope),
            "the scope keeps its own feed"
        );
        let seen = texts(output.as_ref().unwrap());
        assert!(
            !seen.iter().any(|t| t.contains("Choose a God or agent")),
            "the patched scope plays its God: {seen:?}"
        );
        // The rack is part of the Map's saved layout.
        let saved = studio.tree.map.saved();
        let mut map = map::Map::default();
        map.restore(&saved);
        assert_eq!(map.rack(), studio.tree.map.rack());
        if let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            shot::rasterise(&ctx, output.unwrap(), Ink::load(), &atlas)
                .save_png(dir.join("rack.png"))
                .unwrap();
        }
        studio.await_reading(true);
        drop(studio);
        std::fs::remove_dir_all(store).unwrap();
    }

    #[test]
    fn patch_dock_keeps_every_inspector_inside_its_panel_and_close_reachable() {
        let store = scratch("patch-dock");
        write_god(&store, "a1b2", "Ledger");
        let mut studio = Studio::open_in(store.clone());
        studio.sync(true);
        studio.tree.mode = tree::Mode::Map;
        let mut atlas = shot::Atlas::default();
        for size in [egui::vec2(420.0, 700.0), egui::vec2(1100.0, 800.0)] {
            let ctx = crate::test_context();
            let panel = egui::Rect::from_min_size(egui::pos2(55.0, 40.0), size);
            for tab in Inspector::ALL {
                studio.apply_tree(vec![tree::Action::Inspect(
                    tree::Spot::at(&studio.open.id, Key::God("a1b2".into())),
                    tab,
                )]);
                let frame = |studio: &mut Studio, events| {
                    ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(1280.0, 900.0),
                            )),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(panel), |ui| {
                                    ui.set_clip_rect(panel);
                                    studio.tree.map.set_inspector_open(studio.map_inspector);
                                    studio.tree.map.ui(
                                        ui,
                                        Ink::load(),
                                        &studio.grove,
                                        studio.tree.layers,
                                        None,
                                        panel.height(),
                                        false,
                                    );
                                });
                            });
                            studio.map_inspector_ui(ctx, Ink::load());
                        },
                    )
                };
                let mut last = None;
                for _ in 0..4 {
                    let next = frame(&mut studio, vec![]);
                    atlas.absorb(&next);
                    last = Some(next);
                }
                let dock = studio.tree.map.inspector_bounds().expect("space reserved");
                assert!(panel.contains_rect(dock));
                let area =
                    egui::containers::AreaState::load(&ctx, egui::Id::new("map-patch-inspector"))
                        .unwrap()
                        .rect();
                assert!(
                    dock.expand(1.0).contains_rect(area),
                    "{tab:?} escaped {dock:?}: {area:?}"
                );
                if let Some(dir) = std::env::var_os("KAOS_LAYOUT_SHOTS") {
                    let dir = PathBuf::from(dir);
                    std::fs::create_dir_all(&dir).unwrap();
                    shot::rasterise(&ctx, last.unwrap(), Ink::load(), &atlas)
                        .save_png(dir.join(format!("patch-dock-{}-{}.png", size.x, tab.title())))
                        .unwrap();
                }
                let pos = dock.min + egui::vec2(20.0, 9.0);
                frame(&mut studio, vec![egui::Event::PointerMoved(pos)]);
                frame(
                    &mut studio,
                    vec![
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: Default::default(),
                        },
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: Default::default(),
                        },
                    ],
                );
                assert!(
                    !studio.map_inspector,
                    "Close was unreachable for {tab:?} at {size:?}"
                );
            }
        }
        drop(studio);
        std::fs::remove_dir_all(store).unwrap();
    }

    #[test]
    fn map_inspection_targets_each_kind_and_foreign_scopes_without_waiting_on_the_reader() {
        let store = scratch("map-inspect");
        write_god(&store, "a1b2", "Ledger");
        let mut studio = Studio::open_in(store.clone());
        studio.sync(true);
        let here = studio.open.id.clone();
        let mut catalog = studio.catalog().unwrap();
        let other = catalog.create("Elsewhere").unwrap();
        studio.tree.layers.laws = true;
        let registry = studio.registry().unwrap();
        law::decree(
            &registry.resolve("origin").unwrap(),
            &Law::new("quiet", "Say less.", "origin"),
        )
        .unwrap();
        studio.sync(true);
        studio.face = Face::Home;
        for (key, level) in [
            (None, Level::Multiverse),
            (Some(Key::Universe("origin".into())), Level::Universe),
            (Some(Key::God("a1b2".into())), Level::God),
            (Some(Key::Being("a1b2".into(), 1)), Level::Agent),
            (
                Some(Key::Law("origin".into(), "quiet".into())),
                Level::Universe,
            ),
        ] {
            let spot = key
                .clone()
                .map(|k| tree::Spot::at(&here, k))
                .unwrap_or_else(|| tree::Spot::multiverse(&here));
            studio.apply_tree(vec![tree::Action::Inspect(spot, Inspector::Detail)]);
            assert!(studio.map_inspector);
            assert_eq!(studio.selected, key);
            assert_eq!(studio.trail.level(), level);
            assert_eq!(studio.face, Face::Home);
        }
        // Pretend an older read is still in flight, with no reply queued.
        // Navigation must return without the synchronous reader wait.
        studio.reading = true;
        studio.apply_tree(vec![tree::Action::Inspect(
            tree::Spot::multiverse(&other.id),
            Inspector::Detail,
        )]);
        assert_eq!(studio.open.id, other.id);
        assert!(studio.selected.is_none());
        assert_eq!(studio.trail.level(), Level::Multiverse);
        assert_ne!(
            studio.grove_open, studio.open.id,
            "controls wait for the target scope's snapshot"
        );
        studio.reading = false;
        studio.sync(true);
        studio.apply_tree(vec![tree::Action::Open(tree::Spot::multiverse(&other.id))]);
        assert_eq!(studio.face, Face::Workspace);
        assert!(!studio.map_inspector);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn map_navigation_does_not_retarget_queued_controls_or_background_rites() {
        let store = scratch("map-dispatch-scope");
        let mut studio = Studio::open_in(store.clone());
        studio.sync(true);
        let original = studio.open.clone();
        let other = studio.catalog().unwrap().create("Other room").unwrap();
        studio.cast(
            Rite::Decree {
                universe: "origin".into(),
                law: Law::new("first", "First room only.", "origin"),
            },
            "origin",
        );
        studio.background_cast = true;
        studio.accept_automatically(proposed_law(&studio));
        studio.enter_for_proposal(&other);
        assert!(studio.requests.iter().any(|request| matches!(request,
            Request::Cast(_, home) if home.id == original.id && home.root == original.root)));
        assert!(studio.requests.iter().any(|request| matches!(request,
            Request::CastInBackground(_, home) if home.id == original.id && home.root == original.root)));
        assert_eq!(studio.open.id, other.id);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    /// The map's editor speaks rites: each change becomes the typed rite
    /// that makes it, held until applied together; a change that cannot be
    /// undone asks for its confirmation instead; a change aimed elsewhere, or
    /// that makes no sense, says so and stages nothing.
    #[test]
    fn edits_on_the_map_become_staged_rites_and_apply_together() {
        let store = scratch("editor");
        let mut studio = Studio::open_in(store.clone());
        let here = studio.open.id.clone();
        let origin = tree::Spot::at(&here, Key::Universe("origin".into()));
        let archon = tree::Spot::at(&here, Key::God("a1b2".into()));
        let scribe = tree::Spot::at(&here, Key::Being("a1b2".into(), 1));
        let lead = tree::Spot::at(&here, Key::Being("a1b2".into(), 0));
        use tree::Edit as E;
        for edit in [
            E::CreateAeon {
                name: "Wilds".into(),
            },
            E::FoundArchon {
                aeon: origin.clone(),
                name: "Ledger".into(),
                objective: "Keep the books".into(),
            },
            E::Decree {
                aeon: origin.clone(),
                name: "tested".into(),
                text: "Ship tests.".into(),
            },
            E::Invoke {
                parent: archon.clone(),
                name: "Clerk".into(),
                task: "File it".into(),
                manager: false,
            },
            E::Invoke {
                parent: scribe.clone(),
                name: "Page".into(),
                task: "Fetch it".into(),
                manager: false,
            },
            E::Watch {
                being: scribe.clone(),
                every: 900,
                vigil: "Check the ledger".into(),
            },
            E::Link {
                a: scribe.clone(),
                b: lead.clone(),
            },
            E::Charge {
                being: archon.clone(),
                message: "Begin".into(),
            },
            E::Grant {
                aeon: origin.clone(),
                shots: 3,
                every: 6,
            },
        ] {
            studio.stage(edit);
        }
        let rites: Vec<&Rite> = studio.staged.iter().map(|(rite, _)| rite).collect();
        assert_eq!(rites.len(), 9, "{:?}", studio.notice);
        assert!(matches!(rites[0], Rite::Create { name } if name == "Wilds"));
        assert!(
            matches!(rites[1], Rite::Found { universe, name, .. } if universe == "origin" && name == "Ledger")
        );
        assert!(matches!(rites[2], Rite::Decree { law, .. } if law.name == "tested"));
        assert!(
            matches!(rites[3], Rite::Invoke { god, under, role, .. } if god == "a1b2" && under.is_empty() && role == "worker")
        );
        assert!(
            matches!(rites[4], Rite::Invoke { under, .. } if under == "1"),
            "a being under a being"
        );
        assert!(matches!(rites[5], Rite::Consecrate { being, .. } if being == "1"));
        assert!(matches!(rites[6], Rite::Bind { a, b, .. } if a == "1" && b == "0"));
        assert!(
            matches!(rites[7], Rite::Charge { being, .. } if being == "0"),
            "an Archon is its top being"
        );

        // What cannot be undone asks first, and stages nothing.
        studio.stage(E::Erase {
            being: scribe.clone(),
            label: "Scribe".into(),
        });
        assert!(matches!(studio.ask, Some(Ask::Erase { being: 1, .. })));
        assert_eq!(studio.staged.len(), 9);
        // A link across Archons, an empty name, another Pleroma: each refused.
        studio.stage(E::Link {
            a: scribe.clone(),
            b: tree::Spot::at(&here, Key::Being("other".into(), 3)),
        });
        assert!(studio
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("one Archon")));
        studio.stage(E::CreateAeon { name: "  ".into() });
        studio.stage(E::Decree {
            aeon: tree::Spot::at("elsewhere", Key::Universe("origin".into())),
            name: "x".into(),
            text: "y".into(),
        });
        assert!(studio
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("another Pleroma")));
        assert_eq!(studio.staged.len(), 9);

        // Applied together: every one becomes a cast, in order, and the tray empties.
        let before = studio.requests.len();
        studio.apply_staged();
        assert!(studio.staged.is_empty());
        let casts: Vec<&Rite> = studio.requests[before..]
            .iter()
            .filter_map(|r| match r {
                Request::Cast(casting, _) => casting.rites.first(),
                _ => None,
            })
            .collect();
        assert_eq!(casts.len(), 9);
        assert!(matches!(casts[0], Rite::Create { .. }));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn the_system_is_one_chain_from_abraxas_down_to_an_agent() {
        let store = scratch("studio");
        write_god(&store, "a1b2", "Ledger");
        let mut studio = Studio::open_in(store.clone());
        {
            let registry = Registry::open_in(&kaos_universe::universe_dir_in(&store)).unwrap();
            registry
                .place(
                    "a1b2",
                    &registry.resolve(kaos_universe::universes::ORIGIN).unwrap(),
                )
                .unwrap();
        }
        let ctx = crate::test_context();

        // A universe, a law and a bond, through the Cosmos's own requests, applied
        // by the window's host path.
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        editor.tabs.open(
            "multiverse",
            crate::Pane::Multiverse(Box::new(Studio::open_in(store.clone()))),
        );
        let tab = editor.tabs.active_id().unwrap();
        let Some(crate::Pane::Multiverse(live)) = editor.tabs.get_mut(tab) else {
            panic!("multiverse tab")
        };
        live.cast(
            Rite::Create {
                name: "Wilds".into(),
            },
            "wilds",
        );
        let origin = kaos_universe::universes::ORIGIN.to_string();
        live.cast(
            Rite::Decree {
                universe: origin.clone(),
                law: Law::new("calm", "Be calm.", &origin),
            },
            &origin,
        );
        editor.multiverse_requests(tab);
        let Some(crate::Pane::Multiverse(live)) = editor.tabs.get_mut(tab) else {
            panic!("multiverse tab")
        };
        live.cast(
            Rite::Bond {
                from: "wilds".into(),
                to: origin.clone(),
                flows: vec!["law".into(), "memory".into(), "proclaim".into()],
            },
            "wilds",
        );
        editor.multiverse_requests(tab);
        let registry = Registry::open_in(&kaos_universe::universe_dir_in(&store)).unwrap();
        assert!(registry.resolve("wilds").is_ok(), "the universe exists");
        assert_eq!(
            law::read(&registry.resolve(&origin).unwrap()).len(),
            1,
            "the law is in force"
        );
        assert_eq!(
            registry.bonds_from("wilds").len(),
            1,
            "the galaxies are bonded"
        );

        // The one chain draws at every rung, at desktop and compact widths:
        // multiverse, a universe, a God, an agent.
        studio.sync(true);
        let god = studio.world.gods.first().map(|god| god.id.clone());
        let here = studio.open.id.clone();
        let rungs = [
            Trail::default(),
            Trail::to_multiverse(&here),
            Trail::to_universe(&here, &origin),
            god.clone()
                .map(|god| Trail::to_god(&here, &origin, &god))
                .unwrap_or_default(),
            god.map(|god| Trail::to_agent(&here, &origin, &god, 0))
                .unwrap_or_default(),
        ];
        // Every face draws at every rung, at desktop and compact widths, with
        // every inspector tab: the place is three faces, not a set of rules
        // about which panels exist.
        for rung in rungs {
            let level = rung.level();
            studio.trail = rung;
            for face in Face::ALL {
                studio.face = face;
                for inspector in Inspector::ALL {
                    studio.inspector = inspector;
                    for width in [1400.0, 760.0] {
                        let output = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(egui::Rect::from_min_size(
                                    egui::Pos2::ZERO,
                                    egui::vec2(width, 860.0),
                                )),
                                ..Default::default()
                            },
                            |ctx| {
                                egui::CentralPanel::default()
                                    .show(ctx, |ui| studio.ui(ui, Ink::load()));
                            },
                        );
                        assert!(
                            !output.shapes.is_empty(),
                            "{face:?}/{inspector:?} at {level:?} drew nothing at {width}"
                        );
                    }
                }
            }
        }

        // Abraxas is usable the moment the place opens: a model is chosen, the
        // conversation has its own section and the message box has its own, so
        // the composer is never pushed out of the panel.
        assert!(
            !studio.abraxas_model().trim().is_empty(),
            "Abraxas has the configured model"
        );
        studio.draft = "a sandbox for the billing rewrite".into();
        studio.remember_line(true, studio.draft.clone());
        studio.remember_line(false, "Here is the ritual.".into());
        let reopened = Studio::open_in(store.clone());
        assert_eq!(
            reopened.conversation.len(),
            2,
            "the conversation is kept and reloaded"
        );
        drop(reopened);
        studio.draft.clear();

        // The whole view: every multiverse a trunk, a universe a bough, a God a
        // branch, an agent hanging under the agent it reports to — with the
        // ties across it, and every body carrying what its card says.
        {
            studio.sync(true);
            // Fates are drawn by default now; start from the bare grove so
            // turning them on below is a change.
            studio.tree.layers.laws = false;
            let grove = studio.grow_grove();
            assert_eq!(
                grove.roots.len(),
                studio.multiverses.len(),
                "every multiverse is a trunk of the picture"
            );
            let here = grove
                .roots
                .iter()
                .find(|root| root.spot.multiverse == studio.open.id)
                .expect("the open multiverse is a trunk");
            assert!(here.note.contains("Aeons"), "a trunk says what is in it");
            let bough = here
                .children
                .iter()
                .find(|limb| limb.label == "Origin")
                .expect("origin is a bough");
            let branch = bough.children.first().expect("the God is a branch");
            assert!(
                branch
                    .children
                    .iter()
                    .any(|twig| twig.children.iter().any(|leaf| leaf.label == "Scribe")),
                "a report hangs under its manager"
            );
            assert!(!grove.bonds.is_empty(), "a bond between universes is a tie");

            // Laws are leaves only when that layer is on.
            studio.tree.layers.laws = true;
            let with_laws = studio.grow_grove();
            let boughs = |grove: &tree::Grove| {
                grove
                    .roots
                    .iter()
                    .find(|root| root.spot.multiverse == studio.open.id)
                    .and_then(|root| root.children.iter().find(|limb| limb.label == "Origin"))
                    .map_or(0, |bough| bough.children.len())
            };
            assert!(
                boughs(&with_laws) > boughs(&grove),
                "a law is a leaf when asked for"
            );
            studio.tree.layers.laws = false;

            // Diving roots the picture at one body; surfacing puts it back.
            let god = branch.spot.clone();
            studio.apply_tree(vec![tree::Action::Dive(god.clone())]);
            assert_eq!(studio.tree.focus, Some(god.clone()));
            studio.apply_tree(vec![tree::Action::Surface]);
            assert_eq!(studio.tree.focus, None);
            // Opening a God walks the chain to its own output and chat.
            studio.apply_tree(vec![tree::Action::Open(god.clone())]);
            assert_eq!(studio.selected, god.key);
            assert_eq!(
                (studio.face, studio.inspector),
                (Face::Workspace, Inspector::Output)
            );

            for mode in tree::Mode::ALL {
                studio.tree.mode = mode;
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1200.0, 860.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let grove = studio.grow_grove();
                            let _ = studio.tree.ui(ui, Ink::load(), &grove, None, 300.0, false);
                        });
                    },
                );
                assert!(!output.shapes.is_empty(), "{mode:?} drew nothing");
            }
        }

        // Home really paints the tree: the picture, not only the group title.
        {
            studio.face = Face::Home;
            studio.trail = Trail::default();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 900.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| studio.ui(ui, Ink::load()));
                },
            );
            let mut painted = Vec::new();
            fn collect(shape: &egui::epaint::Shape, into: &mut Vec<String>) {
                match shape {
                    egui::epaint::Shape::Text(text) => into.push(text.galley.text().to_string()),
                    egui::epaint::Shape::Vec(shapes) => {
                        shapes.iter().for_each(|shape| collect(shape, into))
                    }
                    _ => {}
                }
            }
            for shape in &output.shapes {
                collect(&shape.shape, &mut painted);
            }
            assert!(
                painted
                    .iter()
                    .any(|text| text.contains("bodies") && text.contains("ties")),
                "the picture itself is on Home: {painted:?}"
            );
            assert!(
                painted.iter().any(|text| text.contains("Origin")),
                "and its boughs are named"
            );
        }

        // You land on Home, and which face and tab you left survives, as a
        // God's does.
        studio.trail = Trail::default();
        assert_eq!(
            Studio::open_in(store.clone()).face,
            Face::Home,
            "Home is where you land"
        );
        studio.tree.mode = tree::Mode::Tunnel;
        studio.show(Face::Workspace, Some(Inspector::Memory));
        studio.save_now();
        let reopened = Studio::open_in(store.clone());
        assert_eq!(
            (reopened.face, reopened.inspector),
            (Face::Workspace, Inspector::Memory)
        );
        assert_eq!(
            reopened.tree.mode,
            tree::Mode::Tunnel,
            "how the chain is drawn is part of the view"
        );
        drop(reopened);
        studio.reset_layouts();
        assert_eq!(
            (studio.face, studio.inspector),
            (Face::Home, Inspector::Detail),
            "a reset puts you back at the front page"
        );

        // A plan waits for consent and is not applied by planning.
        let casting = studio
            .plan(
                "((# pleroma/core) (decree \"quiet\" \"Say less.\"))",
                "test",
            )
            .unwrap();
        studio.pending = Some(casting);
        assert!(
            law::read(&registry.resolve("wilds").unwrap()).is_empty(),
            "planning changes nothing"
        );

        // A second multiverse shares nothing with the first, and entering it
        // takes the whole page with it.
        let far = studio.catalog().unwrap().create("Far Shore").unwrap();
        studio.enter(&far);
        studio.sync(true); // This assertion waits for the asynchronous navigation read.
        assert_eq!(studio.open.id, "far-shore");
        assert_eq!(studio.trail, Trail::to_multiverse("far-shore"));
        assert_eq!(
            studio.universes.len(),
            1,
            "a new multiverse has only its own origin"
        );
        assert!(
            studio.universes.iter().all(|(u, _)| u.id == origin),
            "and it is not the first one's"
        );
        assert!(
            law::read(&studio.registry().unwrap().resolve(&origin).unwrap()).is_empty(),
            "nor its laws"
        );
        assert!(
            studio.grow_grove().roots.len() >= 2,
            "a second multiverse is a second trunk, whichever one is open"
        );
        {
            // A God is placed in one multiverse and drawn under that trunk
            // alone — never copied under every other trunk in the picture.
            let grove = studio.grow_grove();
            let mut trunks = 0;
            let mut stack: Vec<&tree::Limb> = grove.roots.iter().collect();
            while let Some(limb) = stack.pop() {
                trunks += usize::from(limb.spot.key == Some(Key::God("a1b2".into())));
                stack.extend(limb.children.iter());
            }
            assert_eq!(
                trunks, 1,
                "a God hangs under the one multiverse it is placed in"
            );
        }
        let reopened = Studio::open_in(store.clone());
        assert_eq!(
            reopened.open.id, "far-shore",
            "which multiverse is open survives"
        );
        drop(reopened);
        studio.enter(
            &studio
                .catalog()
                .unwrap()
                .resolve(kaos_universe::multiverse::PRIMORDIAL)
                .unwrap(),
        );
        assert_eq!(
            law::read(&studio.registry().unwrap().resolve(&origin).unwrap()).len(),
            1,
            "the first one kept its law"
        );

        // A God placed in a multiverse reads that multiverse's registry, not
        // the root one: the whole system follows the chain.
        {
            let catalog =
                kaos_universe::Catalog::open_in(&kaos_universe::universe_dir_in(&store)).unwrap();
            let far = catalog.resolve("far").unwrap();
            far.registry()
                .unwrap()
                .resolve(&origin)
                .unwrap()
                .admit("a1b2")
                .unwrap();
            catalog.claim("a1b2", &far).unwrap();
            assert_eq!(catalog.home_of("a1b2").id, "far-shore");
            far.registry()
                .unwrap()
                .resolve(&origin)
                .unwrap()
                .expel("a1b2")
                .unwrap();
        }

        // Total control through the window's own host path: a universe forgets,
        // a God is unmade, and even the primordial multiverse can be dissolved.
        {
            let origin_universe = studio.registry().unwrap().resolve(&origin).unwrap();
            kaos_universe::chronicle::Chronicle::open(&origin_universe)
                .remember(&kaos_universe::Fact::new(
                    &origin, "Scribe", "wrote", "ledger", "",
                ))
                .unwrap();
        }
        let Some(crate::Pane::Multiverse(live)) = editor.tabs.get_mut(tab) else {
            panic!("multiverse tab")
        };
        live.cast(
            Rite::Forget {
                universe: origin.clone(),
            },
            &origin,
        );
        editor.multiverse_requests(tab);
        let origin_universe = Registry::open_in(&kaos_universe::universe_dir_in(&store))
            .unwrap()
            .resolve(&origin)
            .unwrap();
        // Everything it knew is gone; the one fact left is that it forgot.
        let left = kaos_universe::chronicle::Chronicle::open(&origin_universe).recent(10);
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(left[0].verb, "forgot");

        assert!(store.join("a1b2").join("workspace.json").is_file());
        let Some(crate::Pane::Multiverse(live)) = editor.tabs.get_mut(tab) else {
            panic!("multiverse tab")
        };
        live.cast(Rite::Unmake { god: "a1b2".into() }, &origin);
        editor.multiverse_requests(tab);
        assert!(
            !store.join("a1b2").exists(),
            "the God is unmade, workspace and all"
        );

        {
            let mut catalog = studio.catalog().unwrap();
            let primordial = catalog
                .resolve(kaos_universe::multiverse::PRIMORDIAL)
                .unwrap();
            catalog.dissolve(&primordial).unwrap();
            assert!(
                primordial.registry().unwrap().resolve("wilds").is_err(),
                "even the first multiverse can be emptied"
            );
        }

        // Every level can be renamed in place, and a team lists in the order
        // of command.
        {
            let mut catalog = studio.catalog().unwrap();
            let far = catalog.resolve("far-shore").unwrap();
            assert_eq!(
                catalog.rename(&far, "Near Shore").unwrap().name,
                "Near Shore"
            );
            assert_eq!(
                catalog.resolve("far-shore").unwrap().name,
                "Near Shore",
                "the id stays"
            );
            assert!(catalog.rename(&far, " ").is_err());
            let mut registry = far.registry().unwrap();
            let origin_there = registry.resolve(&origin).unwrap();
            registry.rename(&origin_there, "Cradle").unwrap();
            assert_eq!(
                far.registry().unwrap().resolve(&origin).unwrap().name,
                "Cradle"
            );
        }
        let being = |id: u64, manager: Option<u64>| kaos_universe::cosmos::Being {
            id,
            name: format!("b{id}"),
            role: "worker".into(),
            manager,
            task: String::new(),
            status: "idle".into(),
            model: String::new(),
            paused: false,
            held: false,
            queued: 0,
            runtime_pid: None,
            vigil: None,
            tokens: kaos_core::tokens::Usage::default(),
        };
        let team = Studio::team(&[
            being(0, None),
            being(1, Some(0)),
            being(2, Some(0)),
            being(3, Some(1)),
            being(4, Some(9)),
        ]);
        let order: Vec<(usize, u64)> = team.iter().map(|(depth, b)| (*depth, b.id)).collect();
        assert_eq!(
            order,
            vec![(0, 0), (1, 1), (2, 3), (1, 2), (0, 4)],
            "managers first, reports indented, orphans kept"
        );

        // The view is saved and restored: the face, the tab, and how the
        // picture is drawn, to the last layer.
        studio.tree.mode = tree::Mode::Tunnel;
        studio.tree.layers.links = false;
        studio.tree.layers.laws = true;
        studio.show(Face::Workspace, Some(Inspector::Activity));
        studio.tree.map.restore(&json!({"modular":true,"expanded":true,"patch":{"rack":true,"center":[210,370],"zoom":0.75,"positions":[[["mv",["god","a1b2"]],[24,48]]],"presets":[{"name":"My rack","view":{"rack":true}}]}}));
        let map_view = studio.tree.map.saved();
        studio.tree.map.dirty = true;
        studio.save_now();
        let reopened = Studio::open_in(store.clone());
        assert_eq!(
            (reopened.face, reopened.inspector),
            (Face::Workspace, Inspector::Activity)
        );
        assert_eq!(reopened.tree.mode, tree::Mode::Tunnel);
        assert_eq!(
            reopened.tree.map.saved(),
            map_view,
            "rack positions and presets survive a restart"
        );
        let mut mirror = Studio::open_in(store.clone());
        mirror.tree.map.restore(&json!({"patch":{"center":[0,0]}}));
        mirror.save_now();
        let saved: Value = serde_json::from_str(
            &std::fs::read_to_string(mirror.root().join("cosmos.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            saved["map"], map_view,
            "a stale mirror cannot reset the rack"
        );
        mirror.await_reading(true);
        drop(mirror);
        assert!(
            !reopened.tree.layers.links,
            "a layer you turned off stays off"
        );
        assert!(reopened.tree.layers.laws);
        assert!(
            reopened.tree.layers.bonds,
            "what was never touched keeps its default"
        );
        assert_eq!(Inspector::of(Inspector::Activity.id()), Inspector::Activity);
        std::fs::remove_dir_all(&store).ok();
    }

    /// The Auto-accept tickbox under the composer: ticked, a fresh plan from
    /// Abraxas applies itself the moment it lands — except a plan that
    /// destroys work, which still waits for a person; unticked, everything
    /// waits for Apply. The tick is saved with the view and survives a
    /// restart, either way.
    /// Auto-accept is one setting for every Abraxas view: ticked in one, the
    /// other takes it up on its next beat, and so does a view opened later.
    #[test]
    fn auto_accept_is_one_setting_for_every_abraxas_view() {
        let store = scratch("auto-accept-shared");
        let mut home = Studio::open_in(store.clone());
        let mut pleroma = Studio::open_in(store.clone());
        assert!(!home.auto_accept && !pleroma.auto_accept);
        home.set_auto_accept(true);
        pleroma.follow_auto_accept();
        assert!(pleroma.auto_accept, "the other view follows");
        assert!(
            Studio::open_in(store.clone()).auto_accept,
            "and a later one opens ticked"
        );
        pleroma.set_auto_accept(false);
        home.follow_auto_accept();
        assert!(!home.auto_accept, "and unticking reaches back");
        let _ = std::fs::remove_dir_all(store);
    }

    fn proposed_law(studio: &Studio) -> Casting {
        studio
            .plan(
                "((# pleroma/core) (decree \"quiet\" \"Say less.\"))",
                "abraxas",
            )
            .unwrap()
    }

    #[test]
    fn auto_accept_follows_the_other_view_before_landing_or_showing_a_modal() {
        for before_landing in [false, true] {
            let store = scratch(if before_landing {
                "auto-before-land"
            } else {
                "auto-before-modal"
            });
            let mut home = Studio::open_in(store.clone());
            let mut other = Studio::open_in(store.clone());
            other.voice = false;
            let casting = proposed_law(&home);
            if before_landing {
                other.set_auto_accept(true);
            }
            home.land(abraxas::Vision {
                speech: "A quieter universe.".into(),
                source: Some(casting.source.clone()),
                casting: Some(casting),
                retries: Vec::new(),
            });
            if !before_landing {
                assert!(home.consent_asking);
                other.set_auto_accept(true);
            }
            let ctx = crate::test_context();
            for _ in 0..2 {
                let output = ctx.run(egui::RawInput::default(), |ctx| {
                    home.consent_popup(ctx, Ink::load());
                });
                assert!(!output.shapes.iter().any(|shape| matches!(
                    &shape.shape,
                    egui::Shape::Text(text) if text.galley.text() == "Abraxas proposes"
                )));
            }
            assert!(home.pending.is_none());
            assert!(!home.consent_asking);
            assert_eq!(
                home.requests
                    .iter()
                    .filter(|r| matches!(r, Request::CastInBackground(..)))
                    .count(),
                1
            );
            drop(other);
            drop(home);
            let _ = std::fs::remove_dir_all(store);
        }
    }

    #[test]
    fn auto_accept_never_displays_a_stale_proposal_modal_in_either_view() {
        for voice in [false, true] {
            let store = scratch(&format!("auto-modal-held-{voice}"));
            let mut studio = Studio::open_in(store.clone());
            studio.voice = voice;
            studio.set_auto_accept(true);
            let casting = Casting {
                source: "((# a1b2) (erase \"1\"))".into(),
                rites: vec![Rite::Erase {
                    god: "a1b2".into(),
                    being: "1".into(),
                }],
                ..proposed_law(&studio)
            };
            studio.pending = Some(casting.clone());
            // No flag change for follow_auto_accept to notice: Auto-accept
            // was already on when another path requested this modal.
            studio.consent_asking = true;
            let ctx = crate::test_context();
            for _ in 0..2 {
                let output = ctx.run(egui::RawInput::default(), |ctx| {
                    studio.consent_popup(ctx, Ink::load());
                });
                assert!(
                    output.shapes.is_empty(),
                    "neither modal nor backdrop should be painted"
                );
                assert!(!studio.consent_asking);
            }
            assert_eq!(
                studio.pending.as_ref().map(|c| &c.source),
                Some(&casting.source)
            );
            assert!(
                studio.requests.is_empty(),
                "holding for review does not authorize erasure"
            );
            // The proposal and its manual Apply remain reachable in the chat.
            let mut labels = Vec::new();
            for _ in 0..2 {
                let output = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        studio.consent_ui(ui, Ink::load(), &casting);
                    });
                });
                for shape in output.shapes {
                    if let egui::Shape::Text(text) = shape.shape {
                        labels.push(text.galley.text().to_string());
                    }
                }
            }
            assert!(labels.iter().any(|text| text == "Proposed rites"));
            assert!(labels
                .iter()
                .any(|text| text == "Apply, including destructive rites"));
            drop(studio);
            let _ = std::fs::remove_dir_all(store);
        }
    }

    #[test]
    fn auto_accept_keeps_revised_proposals_inline_instead_of_opening_a_modal() {
        let store = scratch("auto-revised-inline");
        let mut studio = Studio::open_in(store.clone());
        studio.set_auto_accept(true);
        studio.revision_requires_approval = true;
        let casting = proposed_law(&studio);
        studio.land(abraxas::Vision {
            speech: "Revised as requested.".into(),
            source: Some(casting.source.clone()),
            casting: Some(casting),
            retries: Vec::new(),
        });
        assert!(studio.pending.is_some());
        assert!(studio.requests.is_empty());
        assert!(
            !studio.consent_asking,
            "Auto-accept does not raise review modals"
        );
        studio.follow_auto_accept();
        studio.set_auto_accept(false);
        studio.set_auto_accept(true);
        assert!(
            studio.pending.is_some(),
            "explicit review survives periodic reconciliation and reticking"
        );
        assert!(studio.requests.is_empty());
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn auto_accept_clears_a_modal_while_another_apply_is_running() {
        let store = scratch("auto-busy-apply");
        let mut studio = Studio::open_in(store.clone());
        studio.background_cast = false;
        let (send, receive) = channel();
        studio.applying = Some(receive);
        studio.pending = Some(proposed_law(&studio));
        studio.consent_asking = true;
        studio.set_auto_accept(true);
        assert!(studio.pending.is_none());
        assert!(!studio.consent_asking);
        assert_eq!(studio.waiting.len(), 1);
        studio.accept_waiting();
        assert_eq!(
            studio.waiting.len(),
            1,
            "the accepted plan cannot be queued twice"
        );
        send.send(Ok(Vec::new())).unwrap();
        studio.collect_applied();
        for _ in 0..600 {
            studio.collect_applied();
            if studio.applying.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(studio.applying.is_none());
        assert!(studio.waiting.is_empty());
        let registry = studio.registry().unwrap();
        assert!(law::in_force(&registry, &registry.active())
            .iter()
            .any(|law| law.name == "quiet"));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn auto_accept_recovered_answers_use_the_live_tick_and_preserve_pushback() {
        for (on, captured, revision, legacy) in [
            (true, false, false, false),
            (false, true, false, false),
            (true, false, true, false),
            (true, false, true, true),
            (true, false, false, true),
        ] {
            let store = scratch(&format!("auto-recovered-{on}-{revision}-{legacy}"));
            let mut studio = Studio::open_in(store.clone());
            studio.oracle_session_dir = store.join("sessions");
            studio.set_auto_accept(on);
            let casting = proposed_law(&studio);
            let result = studio.root().join("abraxas-test.result");
            let mut receipt = json!({
                "visual": true, "multiverse": studio.open.id, "universe": studio.focus,
                "auto_accept": captured, "revision_requires_approval": revision
            });
            if legacy {
                receipt
                    .as_object_mut()
                    .unwrap()
                    .remove("revision_requires_approval");
                receipt["request"] = if revision {
                    "The pending proposal was not approved. Revise it in response to this pushback:\n\nUse a quiet law."
                } else {
                    "Make the universe quieter."
                }.into();
            }
            std::fs::write(result.with_extension("receipt"), receipt.to_string()).unwrap();
            std::fs::write(
                &result,
                abraxas::worker::encode(&Ok(abraxas::Vision {
                    speech: "Finished the proposal in the background.".into(),
                    source: Some(casting.source.clone()),
                    casting: Some(casting),
                    retries: Vec::new(),
                }))
                .to_string(),
            )
            .unwrap();
            studio.collect_retained_turn();
            studio.collect_retained_turn();
            let automatic = on && !revision;
            assert_eq!(studio.pending.is_none(), automatic);
            assert_eq!(studio.consent_asking, !on);
            assert_eq!(
                studio
                    .requests
                    .iter()
                    .filter(|r| matches!(r, Request::CastInBackground(..)))
                    .count(),
                usize::from(automatic)
            );
            kaos_core::write_behind::flush();
            assert!(!result.exists());
            drop(studio);
            let _ = std::fs::remove_dir_all(store);
        }
    }

    #[test]
    fn auto_accept_resumes_an_explicitly_named_multiverse_without_a_modal() {
        let _guard = crate::runs::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let store = scratch("auto-direct-resume");
        let processes = store.join("processes");
        std::fs::create_dir_all(&processes).unwrap();
        std::env::set_var(kaos_core::processes::ROOT_ENV, &processes);
        let root = kaos_universe::universe_dir_in(&store);
        let mut catalog = kaos_universe::Catalog::open_in(&root).unwrap();
        let target = catalog.create("resume-fixture").unwrap();
        let registry = target.registry().unwrap();
        write_god(&store, "a1b2", "Ledger");
        registry.place("a1b2", &registry.active()).unwrap();
        catalog.claim("a1b2", &target).unwrap();
        catalog.pause(&target).unwrap();
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.set_auto_accept(true);
        studio.summon("resume resume-fixture with anthropic:opus".into());
        assert!(studio.pending.is_none());
        assert!(studio.pending_resume.is_none());
        assert!(!studio.consent_asking);
        assert_eq!(studio.open.id, target.id);
        assert!(!studio.catalog().unwrap().is_paused(&target));
        assert!(studio
            .requests
            .iter()
            .any(|r| matches!(r, Request::CastInBackground(c, _) if !c.rites.is_empty())));
        assert!(studio.requests.iter().any(
            |r| matches!(r, Request::Host { model: Some(m), .. } if m == "anthropic:claude-opus-5")
        ));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn auto_accept_reconciles_a_waiting_plan_without_another_checkbox_change() {
        for voice in [false, true] {
            let store = scratch(&format!("auto-reconcile-{voice}"));
            let mut studio = Studio::open_in(store.clone());
            studio.voice = voice;
            studio.set_auto_accept(true);
            studio.pending = Some(proposed_law(&studio));
            studio.oracle_paused = true;
            studio.follow_auto_accept();
            assert!(studio.pending.is_some(), "Stop still holds the proposal");
            studio.oracle_paused = false;
            studio.follow_auto_accept();
            studio.follow_auto_accept();
            assert_eq!(studio.pending.is_none(), voice);
            assert_eq!(studio.accepted.len(), usize::from(voice));
            assert_eq!(
                studio
                    .requests
                    .iter()
                    .filter(|r| matches!(r, Request::CastInBackground(..)))
                    .count(),
                usize::from(voice)
            );
            drop(studio);
            let _ = std::fs::remove_dir_all(store);
        }
    }

    #[test]
    fn an_unrelated_resume_sentence_is_not_rejected_by_the_multiverse_shortcut() {
        let store = scratch("resume-sentence-pending");
        let mut studio = Studio::open_in(store.clone());
        studio.pending = Some(proposed_law(&studio));
        assert!(!studio
            .resume_multiverse_command("resume the last task")
            .unwrap());
        assert!(studio.pending.is_some());
        assert!(studio.requests.is_empty());
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn auto_accept_drains_previous_rites_before_resuming_another_multiverse() {
        let _guard = crate::runs::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let store = scratch("auto-resume-pending");
        std::fs::create_dir_all(store.join("processes")).unwrap();
        std::env::set_var(kaos_core::processes::ROOT_ENV, store.join("processes"));
        let mut studio = Studio::open_in(store.clone());
        studio.oracle_session_dir = store.join("sessions");
        studio.background_cast = false;
        studio.followed_up = true; // this fixture tests the queued user command
        let original = studio.open.clone();
        let mut catalog = studio.catalog().unwrap();
        let target = catalog.create("resume-next").unwrap();
        catalog.pause(&target).unwrap();
        studio.set_auto_accept(true);
        studio.pending = Some(proposed_law(&studio));
        studio.summon("resume resume-next with sim".into());
        assert!(studio.pending.is_none());
        assert_eq!(studio.queued.len(), 1);
        assert_eq!(
            studio.open.id, original.id,
            "the older rites keep their original target"
        );
        for _ in 0..600 {
            studio.collect_applied();
            if studio.applying.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(studio.applying.is_none());
        let registry = original.registry().unwrap();
        assert!(law::in_force(&registry, &registry.active())
            .iter()
            .any(|law| law.name == "quiet"));
        let queued = studio.take_queued().unwrap();
        studio.summon(queued);
        assert!(studio.queued.is_empty());
        assert!(studio.pending.is_none());
        assert_eq!(studio.open.id, target.id);
        assert!(!studio.catalog().unwrap().is_paused(&target));
        for _ in 0..600 {
            studio.collect_applied();
            if studio.applying.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!studio
            .conversation
            .iter()
            .any(|line| line.text.contains("Could not resume")));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn every_queued_apply_reports_its_outcome_even_when_the_worker_disconnects() {
        let store = scratch("auto-apply-receipts");
        let mut studio = Studio::open_in(store.clone());
        studio.background_cast = false;
        let (sender, receiver) = channel();
        studio.applying = Some(receiver);
        studio.applying_abraxas = true;
        let mut next = proposed_law(&studio);
        next.by = "user".into();
        let original = studio.open.clone();
        studio.waiting.push_back((next, original.clone()));
        let other = studio
            .catalog()
            .unwrap()
            .create("Unrelated map room")
            .unwrap();
        studio.enter_for_proposal(&other);
        drop(sender);
        studio.collect_applied();
        assert!(studio
            .notice
            .as_deref()
            .unwrap()
            .contains("ended without a result"));
        assert!(studio
            .oracle_unread
            .front()
            .unwrap()
            .contains("ended without a result"));
        assert!(
            studio.applying.is_some(),
            "a failed worker does not strand the next plan"
        );
        for _ in 0..600 {
            studio.collect_applied();
            if studio.applying.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(studio.applying.is_none());
        assert!(studio
            .conversation
            .iter()
            .any(|line| line.text.contains("1 applied")));
        let registry = original.registry().unwrap();
        assert!(law::in_force(&registry, &registry.active())
            .iter()
            .any(|law| law.name == "quiet"));
        let registry = other.registry().unwrap();
        assert!(
            law::in_force(&registry, &registry.active()).is_empty(),
            "map navigation cannot redirect accepted work"
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn manual_apply_can_accept_a_destructive_plan_with_auto_accept_on() {
        let store = scratch("auto-manual-destructive");
        let mut studio = Studio::open_in(store.clone());
        studio.set_auto_accept(true);
        let casting = Casting {
            rites: vec![Rite::Erase {
                god: "a1b2".into(),
                being: "1".into(),
            }],
            ..proposed_law(&studio)
        };
        studio.accept_automatically(casting.clone());
        assert!(studio.pending.is_some());
        assert!(studio.requests.is_empty());
        studio.consent_asking = true;
        studio.accept(casting);
        assert!(studio.pending.is_none());
        assert!(!studio.consent_asking);
        assert_eq!(
            studio
                .requests
                .iter()
                .filter(|r| matches!(r, Request::CastInBackground(..)))
                .count(),
            1
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    /// Ticking Auto-accept with a plan already waiting in the tray applies
    /// it then and there, as if the tick had come first — Abraxas no longer
    /// has a plan sitting unaccepted under a ticked box. One that destroys
    /// work still waits.
    /// Live, end to end, through the window: the Home Abraxas asked to set
    /// something up, answered by a real model in its worker process, landed
    /// in the Studio, and then — with Auto-accept ticked — cast and hosted
    /// until the Pleroma holds what was asked for; unticked, waiting in the
    /// tray as a plan to accept. Everything in scratch stores.
    ///
    /// `KAOS_LIVE_MODEL=ollama:… KAOS_BIN=target/debug/kaos KAOS_LIVE_AUTO=1
    /// cargo test -p kaos-visual --lib live_abraxas -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_abraxas_sets_up_what_it_is_asked_for() {
        let Ok(model) = std::env::var("KAOS_LIVE_MODEL") else {
            return;
        };
        let auto = std::env::var("KAOS_LIVE_AUTO").ok().as_deref() == Some("1");
        let home = scratch("live-abraxas");
        for (key, dir) in [
            ("KAOS_PLEROMA", "pleroma"),
            ("KAOS_SESSION_DIR", "sessions"),
            (kaos_core::processes::ROOT_ENV, "processes"),
        ] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
            std::env::set_var(key, home.join(dir));
        }
        let ctx = crate::test_context();
        let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
        let mut studio = Studio::open();
        studio.oracle_session_dir = home.join("sessions");
        studio.model = model;
        studio.set_auto_accept(auto);
        studio.start_turn(
            "set up a Trading archon with an Angel that watches the BTC price every hour and an Angel that backtests strategies".into(),
            true,
        );
        editor.abraxas = Some(Box::new(studio));
        let began = std::time::Instant::now();
        let gods = || {
            let studio_store = kaos_universe::god_store();
            let registry =
                kaos_universe::Catalog::open_in(&kaos_universe::universe_dir_in(&studio_store))
                    .ok()
                    .map(|catalog| catalog.open_one())
                    .and_then(|multiverse| multiverse.registry().ok());
            registry
                .map(|registry| {
                    World::read(&registry)
                        .gods
                        .iter()
                        .map(|god| god.name.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        let mut landed_at = None;
        loop {
            let _ = ctx.run(egui::RawInput::default(), |ctx| editor.frame(ctx));
            let studio = editor.abraxas.as_deref().unwrap();
            if landed_at.is_none() && studio.oracle.is_none() {
                landed_at = Some(began.elapsed());
                eprintln!(
                    "LANDED after {:?}: {:?}",
                    began.elapsed(),
                    studio.conversation.last().map(|line| &line.text)
                );
                if !auto {
                    assert!(
                        studio.pending.is_some(),
                        "unticked, the plan waits in the tray to be accepted"
                    );
                    break;
                }
            }
            if auto && !gods().is_empty() {
                eprintln!("FOUNDED after {:?}: {:?}", began.elapsed(), gods());
                // And what was founded runs on a live mind — the one the
                // rites were decided with — not the offline provider.
                let store = kaos_universe::god_store();
                let registry =
                    kaos_universe::Catalog::open_in(&kaos_universe::universe_dir_in(&store))
                        .unwrap()
                        .open_one()
                        .registry()
                        .unwrap();
                let world = World::read(&registry);
                for god in &world.gods {
                    let lord = god.being("0").expect("a founded God has its lord");
                    assert!(
                        !lord.model.trim().is_empty(),
                        "{}'s lord names its mind",
                        god.name
                    );
                    // An Angel with no mind of its own answers on its lord's.
                    for being in god.beings.iter().filter(|b| !b.model.trim().is_empty()) {
                        let spec = kaos_agent::provider::Spec::parse(&being.model);
                        assert_ne!(
                            spec.kind,
                            kaos_agent::provider::Kind::Simulated,
                            "{}'s {} runs on {:?}",
                            god.name,
                            being.name,
                            being.model
                        );
                    }
                }
                break;
            }
            assert!(
                began.elapsed() < std::time::Duration::from_secs(900),
                "nothing came of it in 15 minutes; said: {:?}",
                studio
                    .conversation
                    .iter()
                    .map(|l| &l.text)
                    .collect::<Vec<_>>()
            );
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }

    #[test]
    fn ticking_auto_accept_applies_the_plan_already_waiting() {
        let _guard = crate::runs::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registry = std::env::temp_dir().join(format!(
            "kaos-multiverse-auto-waiting-registry-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&registry).expect("registry");
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);
        let store = scratch("auto-accept-waiting");
        write_god(&store, "a1b2", "Ledger");
        let casting = |rite: Rite, source: &str| Casting {
            source: source.into(),
            universe: kaos_universe::universes::ORIGIN.to_string(),
            god: "a1b2".into(),
            by: "abraxas".into(),
            at: kaos_universe::stamp(),
            rites: vec![rite],
            steps: Vec::new(),
        };
        let mut studio = Studio::open_in(store.clone());
        studio.background_cast = false;
        studio.pending = Some(casting(
            Rite::Erase {
                god: "a1b2".into(),
                being: "1".into(),
            },
            "((# a1b2) (erase \"Scribe\"))",
        ));
        studio.consent_asking = true;
        studio.set_auto_accept(true);
        assert!(studio.pending.is_some(), "a destroying plan still waits");
        assert!(
            !studio.consent_asking,
            "enabling Auto-accept closes an existing modal"
        );
        assert!(studio.applying.is_none());

        studio.set_auto_accept(false);
        studio.pending = Some(casting(
            Rite::Charge {
                god: "a1b2".into(),
                being: "0".into(),
                message: "check the books".into(),
            },
            "((# a1b2) (charge \"0\" \"check the books\"))",
        ));
        studio.set_auto_accept(true);
        assert!(
            studio.pending.is_none(),
            "the waiting plan was accepted by the tick"
        );
        assert!(studio.applying.is_some(), "and is being applied");
        let _ = std::fs::remove_dir_all(store);
        let _ = std::fs::remove_dir_all(&registry);
    }

    #[test]
    fn auto_accept_applies_abraxas_plans_until_they_destroy_work() {
        // Same registry coupling as the tickbox test above: accept() consults
        // the machine-wide process registry, so the test must hold the lock
        // that serialises KAOS_PROCESSES_DIR across this crate's tests or its
        // "exactly one Host request" assertion counts some other test's — or
        // the desk's real — hosts.
        let _guard = crate::runs::REGISTRY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registry = std::env::temp_dir().join(format!(
            "kaos-multiverse-auto-accept-registry-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&registry).expect("registry");
        std::env::set_var(kaos_core::processes::ROOT_ENV, &registry);
        let store = scratch("auto-accept");
        write_god(&store, "a1b2", "Ledger");
        let mut studio = Studio::open_in(store.clone());
        let gentle = Casting {
            source: "((# a1b2) (charge \"0\" \"check the books\"))".into(),
            universe: kaos_universe::universes::ORIGIN.to_string(),
            god: "a1b2".into(),
            by: "abraxas".into(),
            at: kaos_universe::stamp(),
            rites: vec![Rite::Charge {
                god: "a1b2".into(),
                being: "0".into(),
                message: "check the books".into(),
            }],
            steps: Vec::new(),
        };
        let razing = Casting {
            source: "((# a1b2) (erase \"Scribe\"))".into(),
            universe: kaos_universe::universes::ORIGIN.to_string(),
            god: "a1b2".into(),
            by: "abraxas".into(),
            at: kaos_universe::stamp(),
            rites: vec![Rite::Erase {
                god: "a1b2".into(),
                being: "1".into(),
            }],
            steps: Vec::new(),
        };
        assert!(!gentle.destructive());
        assert!(razing.destructive());

        // A vision arrives; this is the channel `collect_abraxas` watches.
        fn oracle(studio: &mut Studio, vision: abraxas::Vision) {
            let (send, recv) = std::sync::mpsc::channel();
            send.send(Ok(vision)).unwrap();
            studio.oracle = Some((recv, std::time::Instant::now()));
            studio.collect_abraxas();
        }

        // Unticked — the default: the plan waits, nothing is cast. The
        // background tick is on by default (its default and persistence are
        // the background_cast test below), so it is pinned off here: these
        // assertions read the foreground channel. The background route is
        // covered explicitly further down.
        assert!(!studio.auto_accept);
        studio.background_cast = false;
        oracle(
            &mut studio,
            abraxas::Vision {
                speech: "Here is the ritual.".into(),
                source: Some(gentle.source.clone()),
                casting: Some(gentle.clone()),
                retries: Vec::new(),
            },
        );
        assert!(
            studio.pending.is_some(),
            "unticked, the plan waits for consent"
        );
        assert!(studio.requests.is_empty(), "unticked, nothing was cast");
        assert!(studio.accepted.is_empty());
        studio.pending = None;

        // Ticked — the plan applies itself as it arrives. Both sequence
        // switches are still off, so applying the rite must not quietly start
        // a sequential runtime behind the unchecked controls.
        studio.auto_accept = true;
        oracle(
            &mut studio,
            abraxas::Vision {
                speech: String::new(),
                source: Some(gentle.source.clone()),
                casting: Some(gentle.clone()),
                retries: Vec::new(),
            },
        );
        assert!(studio.pending.is_none(), "ticked, nothing waits");
        // The "Run in background" tick is pinned off here, so the plan
        // applies itself on the rite thread at once: no request leaves,
        // and the frame never blocks on the rites.
        assert!(
            studio.applying.is_some(),
            "ticked, the plan is applied off the UI thread"
        );
        assert!(
            studio.requests.is_empty(),
            "accepted work stays waiting while both sequence switches are off"
        );
        studio.requests.clear();
        assert_eq!(studio.accepted.len(), 1, "the applied plan is remembered");
        assert!(
            studio
                .conversation
                .iter()
                .any(|line| line.text.contains("rite:")),
            "the conversation says what Auto-accept did"
        );
        studio.requests.clear();

        // Background is execution, not merely detached application. With both
        // sequence checks still off, the same gentle plan starts a PARALLEL
        // runtime and its apply leaves through the detached cast channel.
        studio.accepted.clear();
        studio.background_cast = true;
        oracle(
            &mut studio,
            abraxas::Vision {
                speech: String::new(),
                source: Some(gentle.source.clone()),
                casting: Some(gentle.clone()),
                retries: Vec::new(),
            },
        );
        assert!(studio.pending.is_none(), "ticked, nothing waits");
        assert_eq!(studio.requests.len(), 2);
        assert!(
            matches!(
                &studio.requests[1],
                Request::Host { scope, .. } if scope.parallel
            ),
            "background rites start a parallel runtime when sequencing is off"
        );
        assert!(
            matches!(studio.requests[0], Request::CastInBackground(..)),
            "the background tick routes the cast to the background"
        );
        studio.requests.clear();
        studio.background_cast = false;

        // Destructive: even ticked, erasing waits for a person.
        oracle(
            &mut studio,
            abraxas::Vision {
                speech: String::new(),
                source: Some(razing.source.clone()),
                casting: Some(razing),
                retries: Vec::new(),
            },
        );
        assert!(
            studio.pending.is_some(),
            "a plan that destroys work still waits"
        );
        assert!(
            studio.requests.is_empty(),
            "Auto-accept never casts erasure on its own"
        );
        assert_eq!(
            studio.accepted.len(),
            1,
            "the refused plan is not counted as applied"
        );
        assert!(
            studio
                .conversation
                .iter()
                .any(|line| line.text.contains("kept its hands off")),
            "the conversation says why it waited"
        );

        // The fold travels with the transcript: the line that said what
        // Auto-accept did carries the source, and it is still there —
        // verbatim — after the window reopens.
        let folded = studio
            .conversation
            .iter()
            .find(|line| line.text.contains("rite:"))
            .expect("the applied plan is a foldable line");
        assert_eq!(
            folded.rite.as_deref(),
            Some(gentle.source.as_str()),
            "the line keeps the source exactly as cast"
        );
        assert!(
            !folded.from_user,
            "the fold hangs under Abraxas' message, not the user's"
        );
        studio.save_now();
        let reopened = Studio::open_in(store.clone());
        let refolded = reopened
            .conversation
            .iter()
            .find(|line| line.text.contains("rite:"))
            .expect("the fold is reloaded with the transcript");
        assert_eq!(
            refolded.rite.as_deref(),
            Some(gentle.source.as_str()),
            "the fold survives a restart, verbatim"
        );

        // The tick itself survives a restart, both ways.
        studio.save_now();
        assert!(Studio::open_in(store.clone()).auto_accept, "on stays on");
        // Unticked as the tickbox does it: for every view, not only this one.
        studio.set_auto_accept(false);
        studio.save_now();
        assert!(!Studio::open_in(store.clone()).auto_accept, "off stays off");
        std::fs::remove_dir_all(&store).ok();
        let _ = std::fs::remove_dir_all(&registry);
    }

    /// The manual Accept button must answer at once: the rites land on the
    /// rite thread, the window keeps painting, and the result arrives as
    /// conversation lines when the work is done. This is the regression test
    /// for the Abraxas freeze: accepting a wide ritual used to run the apply
    /// synchronously on the UI thread, hanging the window long enough to
    /// trip the desktop's force-quit prompt.
    #[test]
    fn accept_answers_at_once_and_applies_off_thread() {
        let store = scratch("accept-off-thread");
        write_god(&store, "a1b2", "Ledger");
        let mut studio = Studio::open_in(store.clone());
        studio.background_cast = false;
        let wide = Casting {
            source: "((# a1b2) (charge \"0\" \"check the books\"))".into(),
            universe: kaos_universe::universes::ORIGIN.to_string(),
            god: "a1b2".into(),
            by: "abraxas".into(),
            at: kaos_universe::stamp(),
            rites: (0..40)
                .map(|n| Rite::Charge {
                    god: "a1b2".into(),
                    being: "0".into(),
                    message: format!("tick {n}"),
                })
                .collect(),
            steps: Vec::new(),
        };
        assert!(!wide.destructive(), "charges apply without ceremony");

        // Pressing Accept queues the apply and answers in the same frame:
        // no request is left for the window to perform synchronously.
        studio.accept(wide.clone());
        assert!(
            studio.applying.is_some(),
            "the apply is in flight off the UI thread"
        );
        assert!(
            studio
                .requests
                .iter()
                .all(|r| matches!(r, Request::Host { .. })),
            "only runtime startup is queued on the frame"
        );
        assert!(studio.pending.is_none(), "consent is spent");
        assert!(
            studio
                .conversation
                .iter()
                .any(|line| line.text.contains("Applying 40 rite(s)")),
            "the pending line says the rites are running"
        );
        // The fold rides on the line itself: the verbatim source, exactly as
        // cast, on the assistant message that carried the plan.
        assert!(
            studio
                .conversation
                .iter()
                .any(|line| line.rite.as_deref() == Some(wide.source.as_str())),
            "the accepted line carries the verbatim source"
        );
        assert!(
            studio
                .conversation
                .iter()
                .any(|line| line.text.contains("rite:")),
            "the summary line keeps the foldable source"
        );

        // The result lands through `collect_applied` at the top of a frame —
        // never mid-paint — and reads the store again, because the rites may
        // have grown it.
        for _ in 0..600 {
            studio.collect_applied();
            if studio.applying.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(studio.applying.is_none(), "the thread finished and landed");
        let said = studio
            .conversation
            .iter()
            .map(|line| line.text.clone())
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            said.contains("40 applied"),
            "the result says what the rites did: {said}"
        );
        assert!(
            said.contains("tick 39"),
            "every rite of the wide plan is accounted for: {said}"
        );
        assert!(
            studio
                .requests
                .iter()
                .all(|r| matches!(r, Request::Host { .. })),
            "the window only starts the runtime; it never applies these rites synchronously"
        );

        // A second Accept while the first apply is still in flight must not
        // be dropped: it waits its turn in the apply queue, consent already
        // spent — it is not handed back to the tray to be consented twice.
        let (sender, receiver) = channel();
        sender
            .send(Ok(vec!["first, still landing".into()]))
            .unwrap();
        studio.applying = Some(receiver);
        studio.accept(wide.clone());
        assert!(
            studio.waiting.len() == 1,
            "the second plan waits its turn, not dropped"
        );
        assert!(
            studio
                .waiting
                .front()
                .is_some_and(|(queued, _)| queued.source == wide.source),
            "the queued plan is the one that was accepted"
        );
        assert!(
            studio.pending.is_none(),
            "consent was spent at Accept; the tray does not ask twice"
        );
        if let Some(in_flight) = &studio.applying {
            assert!(
                matches!(
                    in_flight.recv_timeout(Duration::ZERO),
                    Ok(Ok(lines)) if lines == ["first, still landing"]
                ),
                "the first thread's result is still the one in flight"
            );
        } else {
            panic!("the first apply's receiver must still be held");
        }
        assert!(
            studio
                .conversation
                .iter()
                .any(|line| line.text.contains("waits its turn")),
            "the person is told why nothing happened yet"
        );

        std::fs::remove_dir_all(&store).ok();
    }

    /// The background tick is part of the view too: a cosmos that has never
    /// heard of it opens ticked — casting in the background is the ordinary
    /// way to run — and after that it stays how it was left, the same way
    /// Auto-accept does.
    #[test]
    fn background_cast_opens_ticked_and_survives_a_restart() {
        let store = scratch("background-cast");
        write_god(&store, "a1b2", "Ledger");
        let mut studio = Studio::open_in(store.clone());
        assert!(
            studio.background_cast,
            "a fresh cosmos casts in the background"
        );
        assert!(
            std::fs::read_to_string(studio.root().join("cosmos.json"))
                .unwrap_or_default()
                .contains("\"backgroundCast\":true")
                || Studio::open_in(store.clone()).background_cast,
            "the default holds without a cosmos.json saying so"
        );

        // Unticked, saved, reopened: off stays off, and the untouched
        // Auto-accept default is not dragged along with it.
        studio.background_cast = false;
        studio.save_now();
        let reopened = Studio::open_in(store.clone());
        assert!(!reopened.background_cast, "off stays off");
        assert!(!reopened.auto_accept, "Auto-accept keeps its own default");

        // Ticked again: on stays on.
        let mut reopened = reopened;
        reopened.background_cast = true;
        reopened.save_now();
        assert!(
            Studio::open_in(store.clone()).background_cast,
            "on stays on"
        );
        std::fs::remove_dir_all(&store).ok();
    }

    /// A multiverse can be paused and resumed, and the pause is a fact of the
    /// multiverse itself: it is written in the catalogue, it survives a
    /// restart, and the multiverse's state says which way it is.
    #[test]
    fn a_paused_multiverse_stays_paused_until_it_is_resumed() {
        let store = scratch("pause-multiverse");
        write_god(&store, "a1b2", "Ledger");
        let studio = Studio::open_in(store.clone());
        let open = studio.open.clone();

        // Fresh: running, and the state says so.
        {
            let catalog = studio.catalog().unwrap();
            assert!(!catalog.is_paused(&open), "a fresh multiverse is running");
            assert_eq!(
                catalog.state(&open)["paused"],
                false,
                "the state names a running multiverse as running"
            );
        }

        // Pause: the flag lands in the catalogue and shows in the state.
        studio
            .catalog()
            .unwrap()
            .pause(&open)
            .unwrap_or_else(|error| panic!("pause: {error}"));
        {
            let catalog = studio.catalog().unwrap();
            assert!(catalog.is_paused(&open), "paused is paused");
            assert_eq!(
                catalog.state(&open)["paused"],
                true,
                "the state names a paused multiverse as paused"
            );
        }

        // A restart does not wake it: the pause is on disk, not in memory.
        let reopened = Studio::open_in(store.clone());
        {
            let mut catalog = reopened.catalog().unwrap();
            assert!(catalog.is_paused(&open), "the pause survives a restart");
            catalog
                .resume(&open)
                .unwrap_or_else(|error| panic!("resume: {error}"));
            assert!(!catalog.is_paused(&open), "resumed is running");
        }
        assert!(
            !Studio::open_in(store.clone())
                .catalog()
                .unwrap()
                .is_paused(&open),
            "the resume survives a restart too"
        );
    }

    #[test]
    fn the_accepted_rites_verbatim_source_folds_and_survives_a_restart() {
        let store = scratch("rite-fold-restart");
        write_god(&store, "a1b2", "Ledger");
        let mut studio = Studio::open_in(store.clone());
        studio.background_cast = false;
        let source = "((# a1b2) (charge \"0\" \"write the rite down verbatim.\"))";
        let casting = Casting {
            source: source.into(),
            universe: kaos_universe::universes::ORIGIN.to_string(),
            god: "a1b2".into(),
            by: "abraxas".into(),
            at: kaos_universe::stamp(),
            rites: vec![Rite::Charge {
                god: "a1b2".into(),
                being: "0".into(),
                message: "write the rite down verbatim.".into(),
            }],
            steps: Vec::new(),
        };

        // Accept, then let the off-thread apply land through `collect_applied`
        // the way a frame does it: the source must ride on the assistant
        // message, not on a line that exists only while the window is open.
        studio.accept(casting.clone());
        for _ in 0..600 {
            studio.collect_applied();
            if studio.applying.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(studio.applying.is_none(), "the apply landed");
        let carried = studio
            .conversation
            .iter()
            .find_map(|line| line.rite.clone())
            .expect("an assistant line keeps the foldable rite source");
        assert_eq!(
            carried, source,
            "the fold holds the verbatim source, exactly as cast"
        );

        // Reopening the workspace reads the transcript back from disk: the
        // fold, collapsed by default, must come with it.
        let reopened = Studio::open_in(store.clone());
        let kept = reopened
            .conversation
            .iter()
            .find_map(|line| line.rite.clone())
            .expect("the rite source is persisted with the transcript");
        assert_eq!(kept, source, "the verbatim source survives the restart");
        drop(reopened);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }
}
