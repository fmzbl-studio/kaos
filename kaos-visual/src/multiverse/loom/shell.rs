//! Loom's application chrome: the menu bar, the command palette, the status
//! bar and the shortcuts overlay.
//!
//! Everything Loom can be asked to do is one [`Action`], listed once in
//! [`MENUS`]. The menu bar draws that table, the palette searches it, the
//! shortcuts overlay prints it and the keyboard dispatches through it — so a
//! key cannot do something its menu item does not, and no menu item can exist
//! without doing the real thing. An action that needs something first (a
//! selected track, a time selection, a waiting plan) is shown disabled, with
//! the reason on hover, rather than hidden or faked.

use std::borrow::Cow;

use eframe::egui;
use egui::{
    Align2, Color32, FontId, Key as K, Modifiers, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};
use kaos_universe::chronicle::Fact;
use kaos_universe::simulation::Key;
use serde_json::{json, Value};

use super::arrange::HOUR;
use super::control::Verb;
use super::transport::Running;
use super::{clip, counted, now_ms, Bottom, Cell, Loom, Page, Shelf};
use crate::multiverse::{App, Ask, Request, Studio, Where};
use crate::theme::{Ink, State};

/// What the chrome keeps between frames.
pub(crate) struct Chrome {
    /// The command palette, while it is open.
    palette: Option<Palette>,
    /// Which card is over the workstation: the shortcuts, or what Loom is.
    overlay: Option<Overlay>,
    /// Whether Abraxas's panel stands at the right.
    pub(super) abraxas: bool,
}

impl Default for Chrome {
    fn default() -> Self {
        Self {
            palette: None,
            overlay: None,
            abraxas: true,
        }
    }
}

#[derive(Default)]
struct Palette {
    query: String,
    selected: usize,
    /// The field takes the keyboard on the frame the palette opens.
    focus: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Overlay {
    Shortcuts,
    About,
}

/// Every verb Loom has. Each maps to the control that already does it
/// elsewhere in the Multiverse — the transport's buttons, a track's context
/// menu, the Rites panel's Apply — never to a second implementation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Action {
    // File
    CopyEvents,
    CopyTurns,
    OpenGod,
    OpenClassic,
    OpenLoomTab,
    Close,
    // Edit
    SelectTurnTime,
    ClearTime,
    /// Pick every body; drop every pick; flip them.
    PickAll,
    PickNone,
    PickInvert,
    /// Selection: one verb over the picked bodies (or the selection).
    Batch(Verb),
    Deselect,
    ClearSolo,
    FoldAll,
    UnfoldAll,
    // View
    Page(Page),
    FlipPage,
    Panel(Bottom),
    Shelf(Shelf),
    Browser,
    DetailPanel,
    Follow,
    /// A tempo lane under every Aeon and Archon in the arrangement.
    TempoLanes,
    ZoomIn,
    ZoomOut,
    ZoomSelection,
    Fit(u8),
    /// Stop the Monitor's window sliding: a view, not time.
    HoldMonitor,
    // Edit: what the Loom did, taken back
    Undo,
    Redo,
    // Time
    Tempo,
    Hasten,
    Slow,
    TimeFreeze,
    TimeRestore,
    Leap,
    StopTheWorld,
    // Transport
    PlayPause,
    Play,
    Pause,
    Stop,
    Record,
    Loop,
    Seq,
    RetryAll,
    ResumeAll,
    StartHost,
    StopHost,
    /// The Demiurge's own verbs, through `kaos pleroma demiurge`.
    DemiurgeRaise,
    DemiurgeWake,
    DemiurgeRest,
    DemiurgeRestart,
    ReviveAll,
    // Insert
    InsertAeon,
    InsertArchon,
    InsertAngel,
    InsertPlane,
    FastDream,
    StandingWork,
    Breathe,
    RemoveAngel,
    RemoveArchon,
    RemoveAeon,
    // Track
    Mute,
    Solo,
    Arm,
    Lanes,
    Charge,
    StopArchon,
    AngelRetry,
    AngelHold,
    AngelStop,
    RetryFailed,
    ResumeHeld,
    // Rites
    ApplyPlan,
    DismissPlan,
    ApplyStaged,
    StopAbraxas,
    ResumeAbraxas,
    // Window
    Abraxas,
    Settings,
    Home,
    KaosPalette,
    // Help
    Palette,
    Shortcuts,
    About,
}

/// One line of a menu.
pub(super) enum Item {
    Do(Action),
    /// A submenu of a few related actions.
    Sub(&'static str, &'static [Action]),
    Rule,
}

use Action as A;
use Item::{Do, Rule, Sub};

/// The menu bar, and with it the one list of everything Loom can do.
pub(super) const MENUS: &[(&str, &[Item])] = &[
    (
        "File",
        &[
            Do(A::OpenGod),
            Do(A::OpenClassic),
            Do(A::OpenLoomTab),
            Rule,
            Do(A::CopyEvents),
            Do(A::CopyTurns),
            Rule,
            Do(A::Close),
        ],
    ),
    (
        "Edit",
        &[
            Do(A::Undo),
            Do(A::Redo),
            Rule,
            Do(A::SelectTurnTime),
            Do(A::ClearTime),
            Do(A::Deselect),
            Do(A::PickAll),
            Do(A::PickNone),
            Do(A::PickInvert),
            Rule,
            Do(A::ClearSolo),
            Do(A::FoldAll),
            Do(A::UnfoldAll),
        ],
    ),
    (
        "View",
        &[
            Do(A::Page(Page::Arrange)),
            Do(A::Page(Page::Session)),
            Do(A::Page(Page::Mixer)),
            Do(A::Page(Page::Editor)),
            Do(A::Page(Page::Monitor)),
            Do(A::FlipPage),
            Rule,
            Sub(
                "Panel",
                &[
                    A::Panel(Bottom::Devices),
                    A::Panel(Bottom::Clip),
                    A::Panel(Bottom::Events),
                    A::Panel(Bottom::Rites),
                    A::Panel(Bottom::Insights),
                    A::Panel(Bottom::Log),
                    A::Panel(Bottom::Details),
                    A::Panel(Bottom::Time),
                    A::Panel(Bottom::Stalls),
                ],
            ),
            Do(A::Browser),
            Do(A::DetailPanel),
            Sub(
                "Browser shelf",
                &[
                    A::Shelf(Shelf::Tracks),
                    A::Shelf(Shelf::Instruments),
                    A::Shelf(Shelf::Programs),
                    A::Shelf(Shelf::Rituals),
                    A::Shelf(Shelf::Imaginary),
                    A::Shelf(Shelf::Planes),
                    A::Shelf(Shelf::Lineage),
                ],
            ),
            Rule,
            Do(A::Follow),
            Do(A::TempoLanes),
            Do(A::ZoomIn),
            Do(A::ZoomOut),
            Do(A::ZoomSelection),
            Do(A::Fit(1)),
            Do(A::Fit(6)),
            Do(A::Fit(24)),
            Rule,
            Do(A::HoldMonitor),
        ],
    ),
    (
        "Transport",
        &[
            Do(A::PlayPause),
            Do(A::Play),
            Do(A::Pause),
            Do(A::Stop),
            Rule,
            Do(A::Record),
            Do(A::Loop),
            Do(A::Seq),
            Rule,
            Do(A::RetryAll),
            Do(A::ResumeAll),
            Rule,
            Do(A::StartHost),
            Do(A::StopHost),
            Sub(
                "Demiurge",
                &[
                    A::DemiurgeRaise,
                    A::DemiurgeWake,
                    A::ReviveAll,
                    A::DemiurgeRest,
                    A::DemiurgeRestart,
                ],
            ),
        ],
    ),
    (
        "Insert",
        &[
            Do(A::InsertAeon),
            Do(A::InsertArchon),
            Do(A::InsertAngel),
            Rule,
            Do(A::InsertPlane),
            Do(A::FastDream),
            Rule,
            Do(A::StandingWork),
            Do(A::Breathe),
            Rule,
            Sub("Remove", &[A::RemoveAngel, A::RemoveArchon, A::RemoveAeon]),
        ],
    ),
    (
        "Time",
        &[
            Do(A::Tempo),
            Rule,
            Do(A::Hasten),
            Do(A::Slow),
            Do(A::TimeFreeze),
            Do(A::TimeRestore),
            Do(A::Leap),
            Rule,
            Do(A::StopTheWorld),
            Rule,
            Do(A::Undo),
            Do(A::Redo),
            Do(A::Panel(Bottom::Time)),
        ],
    ),
    (
        "Track",
        &[
            Do(A::Mute),
            Do(A::Solo),
            Do(A::Arm),
            Do(A::Lanes),
            Rule,
            Do(A::Charge),
            Do(A::StopArchon),
            Rule,
            Do(A::AngelRetry),
            Do(A::AngelHold),
            Do(A::AngelStop),
            Rule,
            Do(A::RetryFailed),
            Do(A::ResumeHeld),
        ],
    ),
    (
        "Selection",
        &[
            Do(A::PickAll),
            Do(A::PickNone),
            Do(A::PickInvert),
            Rule,
            Do(A::Batch(Verb::Freeze)),
            Do(A::Batch(Verb::Thaw)),
            Do(A::Batch(Verb::Faster)),
            Do(A::Batch(Verb::Slower)),
            Do(A::Batch(Verb::Restore)),
            Rule,
            Do(A::Batch(Verb::Hold)),
            Do(A::Batch(Verb::Release)),
            Do(A::Batch(Verb::AutoOn)),
            Do(A::Batch(Verb::AutoOff)),
            Rule,
            Do(A::Batch(Verb::Retry)),
            Do(A::Batch(Verb::Resume)),
            Do(A::Batch(Verb::Charge)),
            Do(A::Batch(Verb::Attune)),
            Rule,
            Do(A::Batch(Verb::Stop)),
            Do(A::Batch(Verb::Banish)),
        ],
    ),
    (
        "Rites",
        &[
            Do(A::Panel(Bottom::Rites)),
            Do(A::Page(Page::Editor)),
            Rule,
            Do(A::ApplyPlan),
            Do(A::DismissPlan),
            Do(A::ApplyStaged),
            Do(A::Record),
            Rule,
            Do(A::StopAbraxas),
            Do(A::ResumeAbraxas),
        ],
    ),
    (
        "Window",
        &[
            Do(A::Abraxas),
            Do(A::Browser),
            Do(A::DetailPanel),
            Rule,
            Do(A::OpenClassic),
            Do(A::OpenLoomTab),
            Do(A::Home),
            Do(A::Settings),
            Rule,
            Do(A::KaosPalette),
        ],
    ),
    (
        "Help",
        &[Do(A::Palette), Do(A::Shortcuts), Rule, Do(A::About)],
    ),
];

/// Every action in the table, in menu order, each once, with the menu it is
/// first found in.
pub(super) fn every_action() -> Vec<(Action, &'static str)> {
    let mut out: Vec<(Action, &'static str)> = Vec::new();
    let mut add = |action: Action, menu: &'static str| {
        if !out.iter().any(|(a, _)| *a == action) {
            out.push((action, menu));
        }
    };
    for (menu, items) in MENUS {
        for item in *items {
            match item {
                Do(action) => add(*action, menu),
                Sub(_, actions) => actions.iter().for_each(|a| add(*a, menu)),
                Rule => {}
            }
        }
    }
    out
}

/// A key that runs an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Binding {
    pub(super) mods: Modifiers,
    pub(super) key: K,
    /// Matched as the character typed rather than the key pressed: `?` and
    /// `+` need Shift on some keyboards and not on others.
    loose: bool,
    /// The window handles it (Ctrl+, for Settings); Loom only names it.
    by_app: bool,
    /// A chord a text field answers too (Ctrl+Z): it waits while a field
    /// has the keyboard, as plain keys do.
    yields: bool,
}

const fn bind(mods: Modifiers, key: K) -> Binding {
    Binding {
        mods,
        key,
        loose: false,
        by_app: false,
        yields: false,
    }
}

const fn yielding(mods: Modifiers, key: K) -> Binding {
    Binding {
        mods,
        key,
        loose: false,
        by_app: false,
        yields: true,
    }
}

const fn plain(key: K) -> Binding {
    bind(Modifiers::NONE, key)
}

const fn typed(key: K) -> Binding {
    Binding {
        mods: Modifiers::NONE,
        key,
        loose: true,
        by_app: false,
        yields: false,
    }
}

const CTRL_SHIFT: Modifiers = Modifiers {
    alt: false,
    ctrl: false,
    shift: true,
    mac_cmd: false,
    command: true,
};

impl Binding {
    /// As a person reads it beside a menu item.
    pub(super) fn text(self) -> String {
        let mut out = String::new();
        if self.mods.command || self.mods.ctrl {
            out.push_str("Ctrl+");
        }
        if self.mods.alt {
            out.push_str("Alt+");
        }
        if self.mods.shift {
            out.push_str("Shift+");
        }
        out.push_str(match self.key {
            K::Space => "Space",
            K::Tab => "Tab",
            K::Home => "Home",
            K::Escape => "Esc",
            K::Equals => "=",
            K::Plus => "+",
            K::Minus => "−",
            K::Questionmark => "?",
            K::Comma => ",",
            K::Num1 => "1",
            K::Num2 => "2",
            K::Num3 => "3",
            K::Num4 => "4",
            K::Num5 => "5",
            K::Num6 => "6",
            K::Num7 => "7",
            K::Num8 => "8",
            K::Num9 => "9",
            K::OpenBracket => "[",
            K::CloseBracket => "]",
            other => other.name(),
        });
        out
    }

    fn pressed(self, i: &egui::InputState) -> bool {
        i.key_pressed(self.key)
            && if self.loose {
                i.modifiers.matches_logically(self.mods)
            } else {
                i.modifiers.matches_exact(self.mods)
            }
    }
}

impl Action {
    /// Its name, the same in the menu, the palette and the overlay.
    pub(super) fn name(self) -> &'static str {
        match self {
            A::CopyEvents => "Copy events as CSV",
            A::CopyTurns => "Copy turns in the time selection as CSV",
            A::OpenGod => "Open the track's God",
            A::OpenClassic => "Open the Classic Multiverse",
            A::OpenLoomTab => "Open Loom in its own tab",
            A::Close => "Close Loom",
            A::SelectTurnTime => "Select the clip's time",
            A::ClearTime => "Clear the time selection",
            A::Deselect => "Deselect",
            A::PickAll => "Pick all",
            A::PickNone => "Pick none",
            A::PickInvert => "Invert the picks",
            A::Batch(verb) => verb.name(),
            A::ClearSolo => "Unsolo every track",
            A::FoldAll => "Fold every Aeon",
            A::UnfoldAll => "Unfold every Aeon",
            A::Page(Page::Arrange) => "Arrangement",
            A::Page(Page::Session) => "Session",
            A::Page(Page::Mixer) => "Mixer",
            A::Page(Page::Editor) => "Rebis editor",
            A::Page(Page::Monitor) => "Monitor",
            A::FlipPage => "Flip arrangement and mixer",
            A::Panel(Bottom::Devices) => "Devices panel",
            A::Panel(Bottom::Clip) => "Clip panel",
            A::Panel(Bottom::Events) => "Events panel",
            A::Panel(Bottom::Rites) => "Rites panel",
            A::Panel(Bottom::Insights) => "Insights panel",
            A::Panel(Bottom::Log) => "Log panel",
            A::Panel(Bottom::Details) => "Details panel",
            A::Panel(Bottom::Time) => "Chain panel",
            A::Panel(Bottom::Stalls) => "Stalls panel",
            A::Shelf(Shelf::Tracks) => "Browse tracks",
            A::Shelf(Shelf::Instruments) => "Browse models",
            A::Shelf(Shelf::Programs) => "Browse programs",
            A::Shelf(Shelf::Rituals) => "Browse rituals",
            A::Shelf(Shelf::Imaginary) => "Browse the imaginary space",
            A::Shelf(Shelf::Planes) => "Browse the imaginary planes",
            A::Shelf(Shelf::Lineage) => "Browse the lineage",
            A::Browser => "Browser",
            A::DetailPanel => "Bottom panel",
            A::Follow => "Follow the playhead",
            A::TempoLanes => "Show tempo lanes",
            A::ZoomIn => "Zoom in",
            A::ZoomOut => "Zoom out",
            A::ZoomSelection => "Zoom to the time selection",
            A::Fit(1) => "Show the last hour",
            A::Fit(6) => "Show the last 6 hours",
            A::Fit(_) => "Show the last 24 hours",
            A::HoldMonitor => "Hold the Monitor's view",
            A::Undo => "Undo",
            A::Redo => "Redo",
            A::Tempo => "Tempo…",
            A::Hasten => "Hasten: double the clock",
            A::Slow => "Slow: halve the clock",
            A::TimeFreeze => "Freeze or thaw the clock",
            A::TimeRestore => "Restore the clock",
            A::Leap => "Leap forward…",
            A::StopTheWorld => "Stop or resume the world",
            A::PlayPause => "Play / Pause",
            A::Play => "Play",
            A::Pause => "Pause",
            A::Stop => "Stop everything…",
            A::Record => "Record: Auto-accept rites",
            A::Loop => "Loop: keep working when closed",
            A::Seq => "Seq: one model call at a time",
            A::RetryAll => "Retry every failed Angel",
            A::ResumeAll => "Resume every held Angel",
            A::StartHost => "Start the background host",
            A::StopHost => "Stop the background host",
            A::DemiurgeRaise => "Raise the Demiurge",
            A::DemiurgeWake => "Wake the Demiurge now",
            A::DemiurgeRest => "Rest the Demiurge…",
            A::DemiurgeRestart => "Restart the Demiurge…",
            A::ReviveAll => "Revive every sleeping being",
            A::InsertAeon => "New Aeon…",
            A::InsertArchon => "New Archon…",
            A::InsertAngel => "New Angel…",
            A::InsertPlane => "New imaginary plane…",
            A::FastDream => "Fast dream…",
            A::StandingWork => "Standing work for Abraxas…",
            A::Breathe => "Breathe: keep this generation",
            A::RemoveAngel => "Remove the Angel…",
            A::RemoveArchon => "Remove the Archon…",
            A::RemoveAeon => "Remove the Aeon…",
            A::Mute => "Mute: hold new work",
            A::Solo => "Solo",
            A::Arm => "Arm: Auto",
            A::Lanes => "Angel lanes",
            A::Charge => "Charge…",
            A::StopArchon => "Stop the track's agents…",
            A::AngelRetry => "Retry the Angel",
            A::AngelHold => "Pause or resume the Angel",
            A::AngelStop => "Stop the Angel",
            A::RetryFailed => "Retry the track's failed Angels",
            A::ResumeHeld => "Resume the track's held Angels",
            A::ApplyPlan => "Apply the waiting plan",
            A::DismissPlan => "Dismiss the waiting plan",
            A::ApplyStaged => "Apply staged edits",
            A::StopAbraxas => "Stop Abraxas",
            A::ResumeAbraxas => "Resume Abraxas's schedules",
            A::Abraxas => "Abraxas panel",
            A::Settings => "Settings",
            A::Home => "Home",
            A::KaosPalette => "Kaos command palette…",
            A::Palette => "Search actions…",
            A::Shortcuts => "Keyboard shortcuts",
            A::About => "What is Loom",
        }
    }

    /// Its name as the menus and the palette show it now: a batch says what
    /// it acts on ("Freeze 4 picked").
    pub(super) fn shown(self, s: &Studio) -> String {
        match self {
            A::Batch(verb) => s.loom_batch_shown(verb),
            _ => self.name().to_string(),
        }
    }

    /// What it does, in a sentence: the palette's second line and the
    /// menu's hover.
    pub(super) fn about(self) -> &'static str {
        match self {
            A::CopyEvents => "Every chronicle event in the time selection, or in view, to the clipboard",
            A::CopyTurns => "Every turn that overlaps the time selection: when, where, who and how it ended",
            A::OpenGod => "The selected Archon's workspace, in its own tab",
            A::OpenClassic => "Home and the docked Workspace, as you arranged them",
            A::OpenLoomTab => "Loom as an app of its own, beside the Multiverse",
            A::Close => "Close this view of Loom",
            A::SelectTurnTime => "Make the selected clip's start and end the time selection",
            A::ClearTime => "Events goes back to what is in view",
            A::Deselect => "No Aeon, Archon or Angel selected",
            A::PickAll => "Pick every Aeon, Archon and Angel: the Selection menu acts on them all",
            A::PickNone => "Drop every pick; with none picked, clear the time selection",
            A::PickInvert => "Pick what is not picked, and drop what is",
            A::Batch(verb) => verb.about(),
            A::ClearSolo => "Every track shown again, in the arrangement and the mixer",
            A::FoldAll => "Fold every Aeon's folder track shut",
            A::UnfoldAll => "Open every Aeon's folder track",
            A::Page(Page::Arrange) => "The timeline: every Archon a track, every turn a clip",
            A::Page(Page::Session) => "The launcher: every Archon a column of its Angels' turns",
            A::Page(Page::Mixer) => "The console: a strip per Archon, a bus per Aeon, the Pleroma as master",
            A::Page(Page::Editor) => "Rebis: compose, check, cast and save rituals",
            A::Page(Page::Monitor) => "The Pleroma live: figures with trends, throughput, concurrency, live turns, failures, Aeons, models, hosts and schedules",
            A::FlipPage => "Between the arrangement and the mixer",
            A::Panel(bottom) => bottom.about(),
            A::Shelf(Shelf::Tracks) => "The browser on every Aeon, Archon and Angel",
            A::Shelf(Shelf::Instruments) => "The browser on the models a voice can think with",
            A::Shelf(Shelf::Programs) => "The browser on Rebis programs and the Angels that run them",
            A::Shelf(Shelf::Rituals) => "The browser on the saved Rebis this Pleroma can cast",
            A::Shelf(Shelf::Imaginary) => "The browser on the { … } notes and (imagine …) drafts held without casting",
            A::Shelf(Shelf::Planes) => "The browser on imaginary planes: forks of the Pleroma that run and are never kept",
            A::Shelf(Shelf::Lineage) => "The browser on who brought forth whom: depth, time window and the steward",
            A::Browser => "Show or hide the browser at the left",
            A::DetailPanel => "Show or hide the panel under the main area, giving the page the whole height",
            A::Follow => "Keep now at the right edge of the arrangement",
            A::TempoLanes => "Draw each Aeon's and Archon's pace under its track: rate on a log2 axis, freezes hatched, leaps marked",
            A::ZoomIn => "Half the time in view",
            A::ZoomOut => "Twice the time in view",
            A::ZoomSelection => "Fit the time selection to the arrangement",
            A::Fit(_) => "The arrangement on the latest stretch of the chronicle, following now",
            A::HoldMonitor => "Stop the Monitor's window sliding so it can be read; the Pleroma and its time go on",
            A::Undo => "Take back the last change the Loom made, if nothing changed it since",
            A::Redo => "Make again the change last undone",
            A::Tempo => "The selection's clock — or the Pleroma's — to bend: rate, freeze, restore, leap",
            A::Hasten => "Run the selection's clock (or the Pleroma's) at the next power of two up",
            A::Slow => "Run the selection's clock (or the Pleroma's) at the next power of two down",
            A::TimeFreeze => "Stand the selection's time still — no watch counts, charges wait — or let it run again",
            A::TimeRestore => "Thaw the selection's clock and run it at its parent's pace again",
            A::Leap => "Move the selection's time forward at once; asks first, as it cannot be undone",
            A::StopTheWorld => "Freeze the Pleroma's own clock, and everything with it; again to thaw. Unlike Pause, turns in flight finish",
            A::PlayPause => "Pause the Pleroma when it plays; play it when it does not",
            A::Play => "Resume the Pleroma and start the host that keeps it running",
            A::Pause => "Nothing in the Pleroma runs until Play; nothing is lost",
            A::Stop => "Stop every agent and host of this Pleroma, including queued work (asks first)",
            A::Record => "Rites Abraxas writes apply as they arrive; destructive ones still wait",
            A::Loop => "Agents and queues keep running when Kaos closes",
            A::Seq => "Every model call on this machine runs one at a time",
            A::RetryAll => "Send every failed Angel in the Pleroma its retry order",
            A::ResumeAll => "Let every held Angel in the Pleroma go on",
            A::StartHost => "Start the host that keeps this Pleroma running with Kaos closed, without resuming a pause",
            A::StopHost => "Stop this Pleroma's own background host; agents mid-turn finish",
            A::DemiurgeRaise => "Unpause this Pleroma and start its Demiurge, or wake the one running; the answer goes to the Log",
            A::DemiurgeWake => "Make every running Demiurge pass now instead of after its sleep",
            A::DemiurgeRest => "Pause this Pleroma and let its Demiurge stop; queues wait intact (asks first)",
            A::DemiurgeRestart => "Replace this Pleroma's Demiurge with a fresh one: a stuck or stale host (asks first)",
            A::ReviveAll => "Raise every paused, held, failed or stopped being here in place, then the Demiurge",
            A::InsertAeon => "A new Aeon in this Pleroma, with its own Archons, Fates and memory",
            A::InsertArchon => "Found an Archon in the selected Aeon (or the focused one)",
            A::InsertAngel => "Summon an Angel under the selected Angel, or the track's lead",
            A::InsertPlane => "Open an imaginary plane: a fork of this Pleroma where everything runs and nothing is kept",
            A::FastDream => "A plane with an Archon at work in it, its whole time running faster than this one",
            A::StandingWork => "Abraxas takes a turn on a task every so many minutes of the Pleroma's time",
            A::Breathe => "Speak this Pleroma as its Logos and keep it as the next generation",
            A::RemoveAngel => "Erase the selected Angel and everything under it (asks first)",
            A::RemoveArchon => "Unmake the selected Archon: its workspace, Angels, programs and history (asks first)",
            A::RemoveAeon => "Dissolve the selected Aeon (asks first)",
            A::Mute => "Hold the selected Archon's new work, or release it",
            A::Solo => "Show only the soloed tracks; nothing else stops running",
            A::Arm => "The selected Archon coordinates on its own",
            A::Lanes => "Show the selected Archon's Angels as lanes under its track",
            A::Charge => "Give the selected Angel — or the track's lead — a charge",
            A::StopArchon => "Stop every agent of the selected Archon and hold new work (asks first)",
            A::AngelRetry => "Run the selected Angel's last turn again",
            A::AngelHold => "Hold the selected Angel, or let it go on",
            A::AngelStop => "Stop the selected Angel's turn",
            A::RetryFailed => "Send every failed Angel of the selected Archon its retry order",
            A::ResumeHeld => "Let every held Angel of the selected Archon go on",
            A::ApplyPlan => "Apply the rites Abraxas proposed, as the Rites panel's Apply does",
            A::DismissPlan => "Drop the proposal without applying it",
            A::ApplyStaged => "Cast the edits waiting from the map",
            A::StopAbraxas => "Stop Abraxas's turn, clear its queue and pause its follow-ups; agents keep working",
            A::ResumeAbraxas => "Let Abraxas's schedules and follow-ups run again",
            A::Abraxas => "Show or hide Abraxas at the right",
            A::Settings => "Kaos settings, in their tab",
            A::Home => "Kaos Home, where Abraxas speaks",
            A::KaosPalette => "Every place, tab and command of the whole window",
            A::Palette => "Search every Loom action, and go to any Archon or Angel",
            A::Shortcuts => "Every key and gesture Loom answers",
            A::About => "Loom in a paragraph",
        }
    }

    /// The keys that run it. The first is the one shown beside its name.
    pub(super) fn keys(self) -> &'static [Binding] {
        const ALT: Modifiers = Modifiers::ALT;
        const CTRL: Modifiers = Modifiers::COMMAND;
        match self {
            A::CopyEvents => const { &[bind(CTRL_SHIFT, K::C)] },
            A::OpenGod => const { &[plain(K::O)] },
            A::ClearTime => const { &[bind(Modifiers::SHIFT, K::Escape)] },
            A::PickNone => const { &[plain(K::Escape)] },
            A::PickAll => const { &[yielding(CTRL, K::A)] },
            A::ClearSolo => const { &[bind(Modifiers::SHIFT, K::S)] },
            A::Page(Page::Arrange) => const { &[bind(ALT, K::Num1)] },
            A::Page(Page::Session) => const { &[bind(ALT, K::Num2)] },
            A::Page(Page::Mixer) => const { &[bind(ALT, K::Num3)] },
            A::Page(Page::Editor) => const { &[bind(ALT, K::Num4)] },
            A::Page(Page::Monitor) => const { &[bind(ALT, K::Num5)] },
            A::FlipPage => const { &[plain(K::Tab)] },
            A::Panel(Bottom::Devices) => const { &[plain(K::Num1)] },
            A::Panel(Bottom::Clip) => const { &[plain(K::Num2)] },
            A::Panel(Bottom::Events) => const { &[plain(K::Num3)] },
            A::Panel(Bottom::Rites) => const { &[plain(K::Num4)] },
            A::Panel(Bottom::Insights) => const { &[plain(K::Num5)] },
            A::Panel(Bottom::Log) => const { &[plain(K::Num6)] },
            A::Panel(Bottom::Details) => const { &[plain(K::Num7)] },
            A::Panel(Bottom::Time) => const { &[plain(K::Num8)] },
            A::Panel(Bottom::Stalls) => const { &[plain(K::Num9)] },
            A::Undo => const { &[yielding(CTRL, K::Z)] },
            A::Redo => const { &[yielding(CTRL_SHIFT, K::Z)] },
            A::Tempo => const { &[plain(K::T)] },
            A::Hasten => const { &[typed(K::CloseBracket)] },
            A::Slow => const { &[typed(K::OpenBracket)] },
            A::TimeFreeze => const { &[bind(Modifiers::SHIFT, K::T)] },
            A::StopTheWorld => {
                const { &[bind(Modifiers::SHIFT, K::Space), bind(CTRL_SHIFT, K::Space)] }
            }
            A::Browser => const { &[plain(K::B)] },
            A::DetailPanel => const { &[plain(K::P)] },
            A::Follow => const { &[plain(K::F), plain(K::Home)] },
            A::ZoomIn => const { &[typed(K::Equals), typed(K::Plus)] },
            A::ZoomOut => const { &[typed(K::Minus)] },
            A::ZoomSelection => const { &[plain(K::Z)] },
            A::PlayPause => const { &[plain(K::Space)] },
            A::Record => const { &[plain(K::R)] },
            A::Loop => const { &[plain(K::L)] },
            A::Mute => const { &[plain(K::M)] },
            A::Solo => const { &[plain(K::S)] },
            A::Arm => const { &[plain(K::A)] },
            A::Lanes => const { &[plain(K::E)] },
            A::RetryFailed => const { &[bind(Modifiers::SHIFT, K::R)] },
            A::HoldMonitor => const { &[bind(Modifiers::SHIFT, K::F)] },
            A::Charge => const { &[plain(K::C)] },
            A::Abraxas => const { &[bind(CTRL_SHIFT, K::A)] },
            A::Settings => {
                const {
                    &[Binding {
                        mods: CTRL,
                        key: K::Comma,
                        loose: false,
                        by_app: true,
                        yields: false,
                    }]
                }
            }
            A::Palette => const { &[bind(CTRL, K::K), bind(CTRL_SHIFT, K::P)] },
            A::Shortcuts => const { &[plain(K::F1), typed(K::Questionmark)] },
            _ => &[],
        }
    }

    /// Whether it can run now, and why not when it cannot.
    pub(super) fn ready(self, s: &Studio) -> Result<(), Cow<'static, str>> {
        self.ready_static(s).map_err(Cow::Borrowed)?;
        let clock = || {
            let scope = s.loom_time_scope();
            let (rate, frozen) = s
                .loom
                .atlas
                .as_deref()
                .and_then(|atlas| atlas.time().clock(&scope))
                .map_or((kaos_universe::time::Rate::ONE, false), |c| {
                    (c.rate(), c.frozen())
                });
            (scope, rate, frozen)
        };
        let reach = s.loom_reach();
        let owned = |why: String| Cow::Owned(why);
        match self {
            A::Hasten | A::Slow => {
                let (_, rate, _) = clock();
                reach
                    .step(rate, self == A::Hasten)
                    .map(|_| ())
                    .map_err(owned)
            }
            A::TimeFreeze | A::StopTheWorld => reach
                .admits(&kaos_universe::time::Change::Freeze)
                .map_err(owned),
            A::TimeRestore => {
                let (_, rate, frozen) = clock();
                if rate == kaos_universe::time::Rate::ONE && !frozen {
                    Err(Cow::Borrowed("Its clock already runs at its parent's pace"))
                } else {
                    reach
                        .admits(&kaos_universe::time::Change::Dilate(
                            kaos_universe::time::Rate::ONE,
                        ))
                        .map_err(owned)
                }
            }
            A::Leap | A::Tempo if !reach.open() => reach
                .admits(&kaos_universe::time::Change::Freeze)
                .map_err(owned),
            A::FastDream => super::insert::dream_window(reach)
                .admits(&kaos_universe::time::Change::Freeze)
                .map_err(owned),
            A::Batch(verb) => s.loom_batch_ready(verb).map_err(owned),
            _ => Ok(()),
        }
    }

    fn ready_static(self, s: &Studio) -> Result<(), &'static str> {
        const NO_TRACK: &str = "Select an Archon or one of its Angels first";
        const NO_ANGEL: &str = "Select an Angel first";
        const NO_TIME: &str = "Drag across the ruler to select a stretch of time first";
        let archon = || s.loom_track().ok_or(NO_TRACK).map(|_| ());
        let angel = || s.loom_angel().ok_or(NO_ANGEL).map(|_| ());
        let time = || s.loom.arrange.selection.ok_or(NO_TIME).map(|_| ());
        match self {
            A::CopyTurns | A::ClearTime | A::ZoomSelection => time(),
            A::OpenGod | A::Mute | A::Solo | A::Arm | A::Lanes | A::StopArchon => archon(),
            A::Charge => {
                archon()?;
                let track = s.loom_track().ok_or(NO_TRACK)?;
                (s.loom_angel().is_some() || track.angels.iter().any(|a| a.manager))
                    .then_some(())
                    .ok_or("This track has no lead to charge; select an Angel")
            }
            A::AngelRetry | A::AngelHold | A::AngelStop => angel(),
            A::OpenLoomTab if s.loom_app => Err("This is Loom's own tab"),
            A::SelectTurnTime => s
                .loom
                .arrange
                .clip
                .as_ref()
                .and_then(|key| s.loom.session.find(key))
                .map(|_| ())
                .ok_or("Click a clip in the arrangement first"),
            A::Deselect => s
                .selected
                .is_some()
                .then_some(())
                .ok_or("Nothing is selected"),
            A::PickAll | A::PickInvert if s.loom.model.aeons.is_empty() => {
                Err("No Aeon is here yet")
            }
            A::PickNone if s.loom.picked.is_empty() && s.loom.arrange.selection.is_none() => {
                Err("Nothing is picked")
            }
            A::ClearSolo => (!s.loom.solo.is_empty())
                .then_some(())
                .ok_or("No track is soloed"),
            A::FoldAll | A::UnfoldAll if s.loom.model.aeons.is_empty() => {
                Err("No Aeon is here yet")
            }
            A::Pause if s.loom_paused() => Err("The Pleroma is already paused"),
            A::ApplyPlan => match &s.pending {
                None => Err("No plan is waiting for consent"),
                Some(casting) if casting.destructive() => {
                    Err("This plan destroys work: read it and apply it in the Rites panel")
                }
                Some(_) => Ok(()),
            },
            A::DismissPlan => s
                .pending
                .is_some()
                .then_some(())
                .ok_or("No plan is waiting for consent"),
            A::RetryAll => (s.loom.model.counts().of(Cell::Failed) > 0)
                .then_some(())
                .ok_or("No Angel has failed"),
            A::ResumeAll => (s.loom.model.counts().of(Cell::Held) > 0)
                .then_some(())
                .ok_or("No Angel is held"),
            A::StartHost => s
                .host_of_multiverse()
                .is_none()
                .then_some(())
                .ok_or("A host already keeps this Pleroma running"),
            A::StopHost => match s.host_of_multiverse() {
                None => Err("No background host runs this Pleroma"),
                Some((_, false)) => {
                    Err("A broader host covers this Pleroma; stop it from Settings")
                }
                Some((_, true)) => Ok(()),
            },
            A::RetryFailed => {
                let track = s.loom_track().ok_or(NO_TRACK)?;
                (track.counts().of(Cell::Failed) > 0)
                    .then_some(())
                    .ok_or("No Angel of this track has failed")
            }
            A::ResumeHeld => {
                let track = s.loom_track().ok_or(NO_TRACK)?;
                (track.counts().of(Cell::Held) > 0)
                    .then_some(())
                    .ok_or("No Angel of this track is held")
            }
            A::ApplyStaged => (!s.staged.is_empty())
                .then_some(())
                .ok_or("No edits are staged"),
            A::DemiurgeRaise
            | A::DemiurgeWake
            | A::DemiurgeRest
            | A::DemiurgeRestart
            | A::ReviveAll
                if s.loom.stalls.busy() =>
            {
                Err("The Demiurge is answering the last verb")
            }
            A::InsertAngel => archon(),
            A::RemoveArchon => archon(),
            A::RemoveAngel => {
                let angel = s.loom_angel().ok_or(NO_ANGEL)?;
                (!angel.manager || angel.boss.is_some())
                    .then_some(())
                    .ok_or("The lead goes with its Archon: remove the Archon instead")
            }
            A::RemoveAeon => s
                .loom_insert_aeon()
                .map(|_| ())
                .ok_or("Select an Aeon, or a track in it, first"),
            A::StopAbraxas if s.abraxas_stopping() => Err("Abraxas is already stopping"),
            A::ResumeAbraxas => s
                .oracle_paused
                .then_some(())
                .ok_or("Abraxas's schedules are running"),
            A::Undo => (!s.loom.ledger.done.is_empty())
                .then_some(())
                .ok_or("Nothing the Loom did can be undone"),
            A::Redo => (!s.loom.ledger.undone.is_empty())
                .then_some(())
                .ok_or("Nothing was undone"),
            A::Hasten | A::Slow | A::TimeFreeze | A::TimeRestore if s.loom.atlas.is_none() => {
                Err("Reading the clocks…")
            }
            _ => Ok(()),
        }
    }

    /// Its state, for the actions that are switches (a tick) or choices (a
    /// dot): never colour alone.
    fn mark(self, s: &Studio) -> Mark {
        let track = s.loom_track();
        match self {
            A::Page(page) => Mark::Radio(s.loom.page == page),
            A::Panel(bottom) => Mark::Radio(s.loom.bottom == bottom),
            A::Shelf(shelf) => Mark::Radio(s.loom.browser && s.loom.shelf == shelf),
            A::Browser => Mark::Check(s.loom.browser),
            A::DetailPanel => Mark::Check(s.loom.detail),
            A::Abraxas => Mark::Check(s.loom.shell.abraxas),
            A::Follow => Mark::Check(s.loom.arrange.following()),
            A::TempoLanes => Mark::Check(s.loom.arrange.tempo_all),
            A::Play => Mark::Radio(s.loom_running() == Running::Playing),
            A::Pause => Mark::Radio(s.loom_paused()),
            A::Record => Mark::Check(s.auto_accept),
            A::Loop => Mark::Check(s.keep_working),
            A::Seq => Mark::Check(s.sequential),
            A::HoldMonitor => Mark::Check(s.loom.monitor.frozen.is_some()),
            A::TimeFreeze => Mark::Check(
                s.loom
                    .atlas
                    .as_deref()
                    .and_then(|a| a.time().clock(&s.loom_time_scope()))
                    .is_some_and(|c| c.frozen()),
            ),
            A::StopTheWorld => Mark::Check(
                s.loom
                    .atlas
                    .as_deref()
                    .and_then(|a| a.time().clock(&kaos_universe::time::Scope::Pleroma))
                    .is_some_and(|c| c.frozen()),
            ),
            A::Mute => Mark::Check(track.is_some_and(|t| t.held)),
            A::Solo => Mark::Check(track.is_some_and(|t| s.loom.solo.contains(&t.id))),
            A::Arm => Mark::Check(track.is_some_and(|t| t.auto)),
            A::Lanes => Mark::Check(track.is_some_and(|t| s.loom.opened.contains(&t.id))),
            _ => Mark::None,
        }
    }

    /// Do it.
    pub(super) fn run(self, s: &mut Studio, ctx: &egui::Context) {
        if self.ready(s).is_err() {
            return;
        }
        let now = now_ms();
        let track = s.loom_track().map(|t| {
            (
                t.id.clone(),
                t.name.clone(),
                t.root.clone(),
                t.universe.clone(),
            )
        });
        match self {
            A::CopyEvents => {
                let (from, to, _) = s.loom_scope(now);
                let facts: Vec<&Fact> = s
                    .loom
                    .facts
                    .iter()
                    .filter(|f| f.at >= from && f.at <= to)
                    .collect();
                let n = facts.len();
                ctx.output_mut(|o| o.copied_text = events_csv(facts.into_iter()));
                s.landed(format!("Copied {}", counted(n, "event", "events")));
            }
            A::CopyTurns => {
                let (csv, n) = s.loom_turns_csv(now);
                ctx.output_mut(|o| o.copied_text = csv);
                s.landed(format!("Copied {}", counted(n, "turn", "turns")));
            }
            A::OpenGod => {
                if let Some((_, _, root, _)) = track {
                    s.requests.push(Request::OpenGod(root));
                }
            }
            A::OpenClassic => {
                if s.loom_app {
                    s.requests.push(Request::App(App::Classic));
                } else {
                    s.interface = super::Interface::Classic;
                    s.view_dirty = true;
                }
            }
            A::OpenLoomTab => s.requests.push(Request::App(App::Loom)),
            A::Close => {
                if s.loom_app {
                    s.requests.push(Request::App(App::Close));
                } else {
                    s.interface = super::Interface::Classic;
                    s.view_dirty = true;
                }
            }
            A::SelectTurnTime => {
                let turn = s
                    .loom
                    .arrange
                    .clip
                    .as_ref()
                    .and_then(|key| s.loom.session.find(key))
                    .cloned();
                if let Some(turn) = turn {
                    let working = s
                        .loom
                        .model
                        .archon(&turn.key.god)
                        .and_then(|a| {
                            a.angels
                                .iter()
                                .find(|angel| Some(angel.id) == turn.key.being)
                        })
                        .is_some_and(|angel| angel.cell == Cell::Working);
                    s.loom.arrange.selection =
                        Some((turn.start(), turn.drawn_end(turn.live(working), now)));
                }
            }
            A::ClearTime => s.loom.arrange.selection = None,
            A::PickAll => s.loom_pick_all(),
            A::PickInvert => s.loom_pick_invert(),
            A::PickNone => {
                if s.loom.picked.is_empty() {
                    s.loom.arrange.selection = None;
                } else {
                    s.loom.picked.clear();
                }
            }
            A::Batch(verb) => {
                let _ = s.loom_batch(verb);
            }
            A::Deselect => {
                s.selected = None;
                s.view_dirty = true;
            }
            A::ClearSolo => s.loom.solo.clear(),
            A::FoldAll => s.loom.folded = s.loom.model.aeons.iter().map(|a| a.id.clone()).collect(),
            A::UnfoldAll => s.loom.folded.clear(),
            A::Page(page) => s.loom.page = page,
            A::FlipPage => {
                s.loom.page = if s.loom.page == Page::Arrange {
                    Page::Mixer
                } else {
                    Page::Arrange
                }
            }
            A::Panel(bottom) => {
                s.loom.bottom = bottom;
                s.loom.detail = true;
            }
            A::Shelf(shelf) => {
                s.loom.browser = true;
                s.loom.shelf = shelf;
            }
            A::Browser => s.loom.browser = !s.loom.browser,
            A::DetailPanel => s.loom.detail = !s.loom.detail,
            A::Follow => s.loom.arrange.follow(),
            A::TempoLanes => {
                s.loom.arrange.tempo_all = !s.loom.arrange.tempo_all;
                s.loom.page = Page::Arrange;
            }
            A::ZoomIn | A::ZoomOut => {
                let anchor = if s.loom.arrange.following() { 1.0 } else { 0.5 };
                s.loom
                    .arrange
                    .zoom(if self == A::ZoomIn { 0.5 } else { 2.0 }, anchor, now);
            }
            A::ZoomSelection => {
                if let Some((a, b)) = s.loom.arrange.selection {
                    s.loom.arrange.show(a, b, now);
                }
            }
            A::Fit(hours) => {
                s.loom
                    .arrange
                    .show(now.saturating_sub(u64::from(hours) * HOUR), now, now)
            }
            A::PlayPause => s.loom_play_pause(),
            A::Play => s.loom_play(),
            A::Pause => s.loom_pause(),
            A::Stop => {
                s.ask = Some(Ask::StopMultiverse {
                    multiverse: s.open.id.clone(),
                    label: s.open.name.clone(),
                })
            }
            A::Record => s.loom_record(),
            A::Loop => s.loom_loop(),
            A::Seq => s.loom_seq(),
            A::HoldMonitor => {
                s.loom.monitor.frozen = if s.loom.monitor.frozen.is_some() {
                    None
                } else {
                    Some(now)
                }
            }
            A::Undo => {
                let _ = s.loom_undo();
            }
            A::Redo => {
                let _ = s.loom_redo();
            }
            A::Tempo | A::Leap => {
                // Hung under the transport, where the Pleroma's clock is read.
                let screen = ctx.screen_rect();
                let from = Rect::from_min_size(
                    Pos2::new(screen.center().x - 190.0, screen.top() + 96.0),
                    Vec2::ZERO,
                );
                s.loom_tempo_open(s.loom_time_scope(), from, ctx);
            }
            A::Hasten | A::Slow | A::TimeFreeze | A::TimeRestore | A::StopTheWorld => {
                use super::command::Command;
                use kaos_universe::time::{Change, Rate, Scope};
                let scope = if self == A::StopTheWorld {
                    Scope::Pleroma
                } else {
                    s.loom_time_scope()
                };
                let (rate, frozen) = s
                    .loom
                    .atlas
                    .as_deref()
                    .and_then(|atlas| atlas.time().clock(&scope))
                    .map_or((Rate::ONE, false), |c| (c.rate(), c.frozen()));
                let command = match self {
                    A::Hasten | A::Slow => match s.loom_reach().step(rate, self == A::Hasten) {
                        Ok(next) => Command::Tempo {
                            scope,
                            change: Change::Dilate(next),
                        },
                        Err(why) => {
                            s.notice = Some(why);
                            return;
                        }
                    },
                    A::TimeRestore => Command::Clock {
                        scope,
                        rate: Rate::ONE,
                        frozen: false,
                    },
                    _ => Command::Tempo {
                        scope,
                        change: if frozen { Change::Thaw } else { Change::Freeze },
                    },
                };
                let _ = s.issue(command);
            }
            A::RetryAll => {
                s.loom_retry_failed(None);
            }
            A::ResumeAll => {
                s.loom_resume_held(None);
            }
            A::StartHost => s.loom_start_host(),
            A::StopHost => s.loom_stop_host(),
            A::RetryFailed | A::ResumeHeld => {
                let Some((id, ..)) = track else { return };
                if self == A::RetryFailed {
                    s.loom_retry_failed(Some(&id));
                } else {
                    s.loom_resume_held(Some(&id));
                }
            }
            A::Mute | A::Solo | A::Arm | A::Lanes => {
                let Some((id, ..)) = track else { return };
                match self {
                    A::Mute => s.loom_mute(&id),
                    A::Solo => s.loom_solo(&id),
                    A::Arm => s.loom_arm(&id),
                    _ => {
                        if !s.loom.opened.remove(&id) {
                            s.loom.opened.insert(id);
                        }
                    }
                }
            }
            A::Charge => {
                let Some((god, _, _, universe)) = track else {
                    return;
                };
                let voice = s.loom_angel().or_else(|| {
                    s.loom_track()
                        .and_then(|t| t.angels.iter().find(|a| a.manager))
                });
                if let Some(angel) = voice.map(|a| (a.id, a.name.clone())) {
                    s.ask(Ask::Charge {
                        god,
                        being: angel.0,
                        label: angel.1,
                        universe,
                    });
                }
            }
            A::StopArchon => {
                if let Some((god, label, ..)) = track {
                    s.ask(Ask::StopAll { god, label });
                }
            }
            A::AngelRetry | A::AngelHold | A::AngelStop => {
                let Some(angel) = s.loom_angel().map(|a| (a.id, a.cell)) else {
                    return;
                };
                let Some((id, ..)) = track else { return };
                use super::command::{AgentAct, Command};
                let act = match self {
                    A::AngelRetry => AgentAct::Retry,
                    A::AngelStop => AgentAct::Stop,
                    _ if angel.1 == Cell::Held => AgentAct::Resume,
                    _ => AgentAct::Pause,
                };
                let _ = s.issue(Command::Agent {
                    archon: id,
                    being: angel.0,
                    act,
                });
            }
            A::ApplyPlan => {
                if let Some(casting) = s.pending.clone() {
                    s.accept(casting);
                }
            }
            A::DismissPlan => {
                s.pending = None;
                s.pending_review_source = None;
                s.pending_resume = None;
                s.proposal_feedback.clear();
                s.acknowledge_schedule();
            }
            A::ApplyStaged => s.apply_staged(),
            A::StopAbraxas => s.stop_abraxas_now(),
            A::ResumeAbraxas => {
                s.oracle_paused = false;
                s.view_dirty = true;
                if let Err(error) =
                    kaos_universe::abraxas::pause_followups(&s.oracle_session_dir, false)
                {
                    s.notice = Some(error);
                }
            }
            A::Abraxas => s.loom.shell.abraxas = !s.loom.shell.abraxas,
            A::Settings => s.requests.push(Request::App(App::Settings)),
            A::Home => s.requests.push(Request::App(App::Home)),
            A::KaosPalette => s.requests.push(Request::App(App::Palette)),
            A::Palette => {
                s.loom.shell.palette = Some(Palette {
                    focus: true,
                    ..Palette::default()
                })
            }
            A::Shortcuts => {
                s.loom.shell.overlay = toggled(s.loom.shell.overlay, Overlay::Shortcuts)
            }
            A::About => s.loom.shell.overlay = toggled(s.loom.shell.overlay, Overlay::About),
            A::DemiurgeRaise => s.loom_demiurge(vec!["raise".into()], "raise".into()),
            A::DemiurgeWake => s.loom_demiurge(vec!["wake".into()], "wake".into()),
            A::ReviveAll => {
                s.loom_demiurge(vec!["revive".into(), "--all".into()], "revive all".into())
            }
            A::DemiurgeRest => s.ask(Ask::Demiurge {
                verb: "rest",
                label: "Rest the Demiurge".into(),
            }),
            A::DemiurgeRestart => s.ask(Ask::Demiurge {
                verb: "restart",
                label: "Restart the Demiurge".into(),
            }),
            A::InsertAeon => s.ask(Ask::Universe),
            A::InsertArchon => {
                let universe = s.loom_insert_aeon().unwrap_or_else(|| s.focus.clone());
                s.ask(Ask::Found { universe });
            }
            A::InsertAngel => {
                if let Some(track) = s.loom_track() {
                    let under = s
                        .loom_angel()
                        .or_else(|| track.angels.iter().find(|a| a.manager && a.boss.is_none()))
                        .map_or(0, |a| a.id);
                    let (god, universe) = (track.id.clone(), track.universe.clone());
                    s.ask(Ask::Summon {
                        god,
                        under: under.to_string(),
                        universe,
                    });
                }
            }
            A::InsertPlane => s.loom_insert(super::insert::Form::Plane),
            A::FastDream => s.loom_insert(super::insert::Form::Dream),
            A::StandingWork => s.loom_insert(super::insert::Form::Standing),
            A::Breathe => {
                s.cast_all(vec![kaos_universe::rite::Rite::Breathe], "", "loom");
                s.note(
                    "Loom: breathe — this Pleroma spoken as its Logos, kept as the next generation",
                );
            }
            A::RemoveAngel => {
                if let (Some(track), Some(angel)) = (s.loom_track(), s.loom_angel()) {
                    let ask = Ask::Erase {
                        god: track.id.clone(),
                        being: angel.id,
                        label: angel.name.clone(),
                        universe: track.universe.clone(),
                    };
                    s.ask(ask);
                }
            }
            A::RemoveArchon => {
                if let Some(track) = s.loom_track() {
                    let ask = Ask::Unmake {
                        god: track.id.clone(),
                        label: track.name.clone(),
                        universe: track.universe.clone(),
                    };
                    s.ask(ask);
                }
            }
            A::RemoveAeon => {
                if let Some(universe) = s.loom_insert_aeon() {
                    s.ask(Ask::Dissolve { universe });
                }
            }
        }
        // A switch in Loom's own view is part of the saved view.
        s.view_dirty = true;
    }
}

fn toggled(now: Option<Overlay>, card: Overlay) -> Option<Overlay> {
    (now != Some(card)).then_some(card)
}

/// What a menu row shows in its gutter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mark {
    None,
    Check(bool),
    Radio(bool),
}

/// The chronicle as comma-separated values: the Events panel's Copy and the
/// File menu's share it.
pub(super) fn events_csv<'a>(facts: impl Iterator<Item = &'a Fact>) -> String {
    let mut csv = String::from("time,aeon,god,subject,verb,object,text\n");
    for f in facts {
        let row = [
            crate::timestamp::millis(f.at),
            f.universe.clone(),
            f.god.clone(),
            f.subject.clone(),
            f.verb.clone(),
            f.object.clone(),
            f.text.clone(),
        ];
        csv.push_str(&row.iter().map(|s| quote(s)).collect::<Vec<_>>().join(","));
        csv.push('\n');
    }
    csv
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// What the palette lists: an action, or a body to go to.
#[derive(Clone, Debug, PartialEq)]
enum Pick {
    Do(Action),
    Go(Key),
}

#[derive(Clone, Debug)]
struct Entry {
    pick: Pick,
    name: String,
    /// The menu it lives in, or where the body is.
    group: String,
    keys: String,
    /// `None` when it can run; the reason when it cannot.
    blocked: Option<Cow<'static, str>>,
}

/// Rank entries for a query: the name matches loosely, the group and the
/// description only as plain words, so a short query does not pull in every
/// long sentence. Best first, the table's order among equals.
fn rank(entries: &[Entry], query: &str) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    let mut ranked: Vec<(i32, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(n, entry)| {
            crate::chrome::fuzzy_score(query, &entry.name)
                .or_else(|| {
                    let about = match &entry.pick {
                        Pick::Do(action) => action.about(),
                        Pick::Go(_) => "",
                    };
                    (!needle.is_empty()
                        && needle.split_whitespace().all(|word| {
                            entry.group.to_lowercase().contains(word)
                                || about.to_lowercase().contains(word)
                        }))
                    .then_some(-30)
                })
                .map(|score| (score, n))
        })
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    ranked.into_iter().map(|(_, n)| n).collect()
}

impl Studio {
    /// The Archon the selection is in, as the model reads it.
    pub(super) fn loom_track(&self) -> Option<&super::Archon> {
        self.loom.model.archon(&self.loom_selected_archon()?)
    }

    /// The Aeon Insert and Remove act in: the selected one, or the selected
    /// track's.
    pub(super) fn loom_insert_aeon(&self) -> Option<String> {
        match &self.selected {
            Some(Key::Universe(id)) if self.loom.model.aeons.iter().any(|a| &a.id == id) => {
                Some(id.clone())
            }
            _ => self.loom_track().map(|track| track.universe.clone()),
        }
    }

    /// The selected Angel, when an Angel is what is selected.
    pub(super) fn loom_angel(&self) -> Option<&super::Angel> {
        let Some(Key::Being(god, id)) = &self.selected else {
            return None;
        };
        self.loom
            .model
            .archon(god)?
            .angels
            .iter()
            .find(|a| a.id == *id)
    }

    /// The stretch Events reads: the time selection, or what is in view.
    pub(super) fn loom_scope(&self, now: u64) -> (u64, u64, bool) {
        match self.loom.arrange.selection {
            Some((a, b)) => (a.min(b), a.max(b), true),
            None => {
                let (a, b) = self.loom.arrange.range(now);
                (a, b, false)
            }
        }
    }

    /// Every turn overlapping the time selection, as CSV, and how many.
    fn loom_turns_csv(&self, now: u64) -> (String, usize) {
        let Some((a, b)) = self.loom.arrange.selection else {
            return (String::new(), 0);
        };
        let (from, to) = (a.min(b), a.max(b));
        let mut csv = String::from("start,end,aeon,archon,angel,outcome\n");
        let mut n = 0;
        for turn in &self.loom.session.clips {
            let archon = self.loom.model.archon(&turn.key.god);
            let angel = archon.and_then(|a| {
                a.angels
                    .iter()
                    .find(|angel| Some(angel.id) == turn.key.being)
            });
            let live = turn.live(angel.is_some_and(|a| a.cell == Cell::Working));
            let end = turn.drawn_end(live, now);
            if turn.start() > to || end < from {
                continue;
            }
            n += 1;
            let row = [
                crate::timestamp::millis(turn.start()),
                if turn.end.is_some() || live {
                    crate::timestamp::millis(end)
                } else {
                    String::new()
                },
                self.loom
                    .model
                    .aeons
                    .iter()
                    .find(|x| x.id == turn.aeon)
                    .map_or(turn.aeon.clone(), |x| x.name.clone()),
                archon.map_or(turn.key.god.clone(), |x| x.name.clone()),
                angel.map_or_else(
                    || turn.key.being.map(|b| b.to_string()).unwrap_or_default(),
                    |x| x.name.clone(),
                ),
                turn.word(live).to_string(),
            ];
            csv.push_str(&row.iter().map(|s| quote(s)).collect::<Vec<_>>().join(","));
            csv.push('\n');
        }
        (csv, n)
    }

    /// Everything the palette offers: every action, then every Archon and
    /// Angel to go to.
    fn loom_palette_entries(&self) -> Vec<Entry> {
        let mut entries: Vec<Entry> = every_action()
            .into_iter()
            .map(|(action, menu)| Entry {
                pick: Pick::Do(action),
                name: action.shown(self),
                group: menu.to_string(),
                keys: action.keys().first().map(|k| k.text()).unwrap_or_default(),
                blocked: action.ready(self).err(),
            })
            .collect();
        for aeon in &self.loom.model.aeons {
            entries.push(Entry {
                pick: Pick::Go(aeon.key.clone()),
                name: format!("Go to {}", aeon.name),
                group: format!(
                    "Aeon · {}",
                    counted(aeon.archons.len(), "Archon", "Archons")
                ),
                keys: String::new(),
                blocked: None,
            });
            for archon in &aeon.archons {
                entries.push(Entry {
                    pick: Pick::Go(archon.key.clone()),
                    name: format!("Go to {}", archon.name),
                    group: format!(
                        "Archon in {} · {}",
                        aeon.name,
                        counted(archon.angels.len(), "Angel", "Angels")
                    ),
                    keys: String::new(),
                    blocked: None,
                });
                for angel in &archon.angels {
                    entries.push(Entry {
                        pick: Pick::Go(angel.key.clone()),
                        name: format!("Go to {}", angel.name),
                        group: format!("Angel of {} · {}", archon.name, angel.cell.label()),
                        keys: String::new(),
                        blocked: None,
                    });
                }
            }
        }
        entries
    }

    /// The keyboard, through the action table. Plain keys wait while a field
    /// has the keyboard or a card is open; chords always answer.
    pub(super) fn loom_shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.memory(|m| m.focused().is_some()) || ctx.wants_keyboard_input();
        let covered = self.loom.shell.palette.is_some() || self.loom.shell.overlay.is_some();
        let mut fire = Vec::new();
        ctx.input(|i| {
            for (action, _) in every_action() {
                for binding in action.keys() {
                    if binding.by_app || !binding.pressed(i) || (binding.yields && typing) {
                        continue;
                    }
                    let chord = binding.mods.command
                        || binding.mods.ctrl
                        || binding.mods.alt
                        || binding.key == K::F1;
                    if covered && action != A::Palette && action != A::Shortcuts {
                        continue;
                    }
                    if (typing || covered) && !chord {
                        continue;
                    }
                    if !fire.contains(&action) {
                        fire.push(action);
                    }
                }
            }
        });
        for action in fire {
            if action == A::Palette && self.loom.shell.palette.is_some() {
                self.loom.shell.palette = None;
                continue;
            }
            if action == A::Shortcuts && self.loom.shell.palette.is_some() {
                continue;
            }
            action.run(self, ctx);
        }
    }

    /// The menu bar across the top of the app.
    pub(super) fn loom_menu(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let mut picked: Option<Action> = None;
        let frame = egui::Frame::none()
            .fill(ink.chrome)
            .inner_margin(egui::Margin {
                left: 8.0,
                right: 12.0,
                top: 2.0,
                bottom: 2.0,
            });
        let shown = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::menu::bar(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (menu, items) in MENUS {
                    ui.menu_button(RichText::new(*menu).size(13.0).color(ink.ink), |ui| {
                        ui.set_min_width(320.0);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for item in *items {
                            match item {
                                Do(action) => {
                                    if menu_row(ui, ink, *action, self) {
                                        picked = Some(*action);
                                        ui.close_menu();
                                    }
                                }
                                Sub(label, actions) => {
                                    ui.menu_button(
                                        RichText::new(*label).size(13.0).color(ink.ink),
                                        |ui| {
                                            ui.set_min_width(300.0);
                                            ui.spacing_mut().item_spacing.y = 0.0;
                                            for action in *actions {
                                                if menu_row(ui, ink, *action, self) {
                                                    picked = Some(*action);
                                                    ui.close_menu();
                                                }
                                            }
                                        },
                                    );
                                }
                                Rule => {
                                    ui.add_space(3.0);
                                    let y = ui.cursor().top();
                                    ui.painter().hline(
                                        ui.max_rect().x_range(),
                                        y,
                                        Stroke::new(1.0, ink.rule),
                                    );
                                    ui.add_space(4.0);
                                }
                            }
                        }
                    });
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // The way into the palette, for a person who has not
                    // learnt Ctrl+K yet: it looks like the field it opens.
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::new(260.0, 22.0), Sense::click());
                    let hovered = response.hovered();
                    let p = ui.painter();
                    p.rect(
                        rect,
                        5.0,
                        if hovered {
                            crate::theme::blend(ink.fill, ink.chrome, 0.4)
                        } else {
                            ink.fill
                        },
                        Stroke::new(1.0, if hovered { ink.control() } else { ink.rule }),
                    );
                    let lens = Pos2::new(rect.left() + 13.0, rect.center().y - 1.0);
                    p.circle_stroke(lens, 4.0, Stroke::new(1.3, ink.faint));
                    p.line_segment(
                        [lens + Vec2::new(3.0, 3.0), lens + Vec2::new(6.0, 6.0)],
                        Stroke::new(1.3, ink.faint),
                    );
                    p.text(
                        Pos2::new(rect.left() + 24.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        "Search actions, Archons, Angels",
                        FontId::proportional(12.0),
                        ink.faint,
                    );
                    p.text(
                        Pos2::new(rect.right() - 8.0, rect.center().y),
                        Align2::RIGHT_CENTER,
                        "Ctrl+K",
                        FontId::monospace(10.5),
                        ink.mid,
                    );
                    if response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(A::Palette.about())
                        .clicked()
                    {
                        picked = Some(A::Palette);
                    }
                });
            });
        });
        let rect = shown.response.rect;
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, ink.rule),
        );
        if let Some(action) = picked {
            action.run(self, ui.ctx());
        }
    }

    /// The status bar along the bottom of the app: how the transport stands,
    /// what runs it, and what is selected — every figure in mono.
    pub(super) fn loom_status(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let now = now_ms();
        let running = self.loom_running();
        let counts = self.loom.model.counts();
        let working = counts.of(Cell::Working);
        let rate = self
            .loom
            .facts
            .iter()
            .rev()
            .take_while(|f| f.at + 10 * 60_000 >= now)
            .count() as f64
            / 10.0;
        let top = ui.clip_rect().top() + 0.5;
        ui.painter()
            .hline(ui.clip_rect().x_range(), top, Stroke::new(1.0, ink.rule));
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // The transport: a glyph and a word, in the state's colour.
            let (word, tone) = match running {
                Running::Playing => ("PLAYING", ink.success()),
                Running::Paused => ("PAUSED", ink.warning()),
                Running::Idle => ("STOPPED", ink.mid),
            };
            let (glyph, _) = ui.allocate_exact_size(Vec2::new(12.0, 16.0), Sense::hover());
            let c = glyph.center();
            match running {
                Running::Playing => {
                    ui.painter().add(egui::Shape::convex_polygon(
                        vec![c + Vec2::new(-3.5, -4.5), c + Vec2::new(4.5, 0.0), c + Vec2::new(-3.5, 4.5)],
                        tone,
                        Stroke::NONE,
                    ));
                }
                Running::Paused => {
                    for dx in [-2.5, 2.5] {
                        ui.painter().rect_filled(Rect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(2.5, 9.0)), 0.5, tone);
                    }
                }
                Running::Idle => {
                    ui.painter().rect_filled(Rect::from_center_size(c, Vec2::splat(8.0)), 1.0, tone);
                }
            }
            ui.add_space(4.0);
            ui.label(RichText::new(word).font(FontId::monospace(10.5)).color(tone))
                .on_hover_text("The transport: Play, Pause and Stop are in the Transport menu (Space)");
            divider(ui, ink);
            let (host, host_tip) = match self.host_of_multiverse() {
                Some((record, mine)) => (
                    format!("pid {}", record.pid),
                    format!(
                        "{} — {}\nstarted {}",
                        record.label,
                        if mine { "this Pleroma's own host" } else { "a broader host that covers this Pleroma" },
                        kaos_universe::chronicle::ago(record.started * 1000)
                    ),
                ),
                None => ("none".into(), "No background host runs this Pleroma; Play starts one".into()),
            };
            field(ui, ink, "HOST", &host, ink.ink, &host_tip);
            divider(ui, ink);
            let model = self.abraxas_model();
            let short = model.rsplit(['/', ':']).next().unwrap_or(&model).to_string();
            field(ui, ink, "MODEL", &clip(&short, 26), ink.ink, &format!("Abraxas thinks with {model}"));
            divider(ui, ink);
            field(ui, ink, "EV/MIN", &format!("{rate:.1}"), ink.ink, "Chronicle events a minute, over the last ten minutes");
            divider(ui, ink);
            field(
                ui,
                ink,
                "VOICES",
                &format!("{working}/{}", counts.total()),
                if working > 0 { ink.accent } else { ink.ink },
                "Angels at work, of every Angel in the Pleroma",
            );
            divider(ui, ink);
            let selected = self.loom_selection_summary();
            field(ui, ink, "SEL", &clip(&selected, 34), if self.selected.is_some() { ink.focus() } else { ink.mid }, "What is selected: Track and the Devices panel act on it");
            if let Some(picked) = self.loom_picked_summary() {
                divider(ui, ink);
                field(ui, ink, "PICK", &clip(&picked, 40), ink.focus(), "Picked together (Ctrl- or Shift-click): the Selection menu acts on them. Esc drops them");
            }
            if let Some((a, b)) = self.loom.arrange.selection {
                divider(ui, ink);
                let took = kaos_core::run_model::took(std::time::Duration::from_millis(a.abs_diff(b)));
                field(
                    ui,
                    ink,
                    "TIME",
                    &took,
                    ink.focus(),
                    &format!(
                        "Time selection {} → {}",
                        crate::timestamp::millis(a.min(b)).get(11..19).unwrap_or_default(),
                        crate::timestamp::millis(a.max(b)).get(11..19).unwrap_or_default()
                    ),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let hint = ui.add(
                    egui::Label::new(RichText::new("F1 keys · Ctrl+K search").font(FontId::monospace(10.0)).color(ink.faint)).sense(Sense::click()),
                );
                if hint.on_hover_text("Every Loom key, and the palette").clicked() {
                    A::Shortcuts.run(self, ui.ctx());
                }
                // What just happened, or what went wrong.
                let fresh = self.log.back().filter(|(_, at)| now.saturating_sub(*at) < 8_000).map(|(text, _)| text.clone());
                let said = match (&self.notice, fresh) {
                    (Some(notice), _) => Some((notice.clone(), ink.danger, "!")),
                    (None, Some(text)) => Some((text, ink.mid, "✓")),
                    _ => None,
                };
                if let Some((text, tone, mark)) = said {
                    ui.add_space(14.0);
                    let room = (ui.available_width() / 6.5).max(12.0) as usize;
                    ui.label(RichText::new(clip(&text, room.min(90))).size(11.5).color(tone)).on_hover_text(text);
                    ui.add_space(5.0);
                    ui.label(RichText::new(mark).font(FontId::monospace(11.0)).color(tone));
                }
            });
        });
    }

    /// The selection, in words: where it is and what it is.
    fn loom_selection_summary(&self) -> String {
        match &self.selected {
            Some(Key::Being(..)) => match (self.loom_angel(), self.loom_track()) {
                (Some(angel), Some(track)) => {
                    format!("{} · {} · {}", angel.name, track.name, angel.cell.label())
                }
                _ => "an Angel".into(),
            },
            Some(Key::God(_)) => match self.loom_track() {
                Some(track) => format!(
                    "{} · {}{}",
                    track.name,
                    counted(track.angels.len(), "Angel", "Angels"),
                    if track.held { " · muted" } else { "" }
                ),
                None => "an Archon".into(),
            },
            Some(Key::Universe(id)) => self
                .loom
                .model
                .aeons
                .iter()
                .find(|aeon| &aeon.id == id)
                .map_or_else(
                    || id.clone(),
                    |aeon| {
                        format!(
                            "{} · {}",
                            aeon.name,
                            counted(aeon.archons.len(), "Archon", "Archons")
                        )
                    },
                ),
            Some(_) => "selected".into(),
            None => "nothing".into(),
        }
    }

    /// Floating layers: the command palette and the shortcuts overlay.
    pub(super) fn loom_overlays(&mut self, ctx: &egui::Context, ink: Ink) {
        if self.loom.shell.palette.is_some() {
            self.loom_palette(ctx, ink);
        }
        self.loom_tempo_popover(ctx, ink);
        self.loom_insert_card(ctx, ink);
        if let Some(card) = self.loom.shell.overlay {
            let escape = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, K::Escape));
            let mut close = escape;
            modal(
                ctx,
                ink,
                "loom-card",
                if card == Overlay::Shortcuts {
                    1040.0
                } else {
                    560.0
                },
                &mut close,
                |ui| match card {
                    Overlay::Shortcuts => shortcuts_card(ui, ink),
                    Overlay::About => about_card(ui, ink),
                },
            );
            if close {
                self.loom.shell.overlay = None;
            }
        }
    }

    fn loom_palette(&mut self, ctx: &egui::Context, ink: Ink) {
        let entries = self.loom_palette_entries();
        let query = self
            .loom
            .shell
            .palette
            .as_ref()
            .map(|p| p.query.clone())
            .unwrap_or_default();
        let ranked = rank(&entries, &query);
        let (up, down, enter, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, K::ArrowUp),
                i.consume_key(Modifiers::NONE, K::ArrowDown),
                i.consume_key(Modifiers::NONE, K::Enter),
                i.consume_key(Modifiers::NONE, K::Escape),
            )
        });
        let Some(palette) = self.loom.shell.palette.as_mut() else {
            return;
        };
        let count = ranked.len();
        if count == 0 {
            palette.selected = 0;
        } else {
            if down {
                palette.selected = (palette.selected + 1) % count;
            }
            if up {
                palette.selected = (palette.selected + count - 1) % count;
            }
            palette.selected = palette.selected.min(count - 1);
        }
        let mut chosen: Option<usize> = if enter {
            ranked.get(palette.selected).copied()
        } else {
            None
        };
        let mut close = escape;
        modal(ctx, ink, "loom-palette", 640.0, &mut close, |ui| {
            egui::Frame::none()
                .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        crate::icons::paint(ui, crate::icons::Icon::Search, rect, ink.faint);
                        let field = ui.add(
                            egui::TextEdit::singleline(&mut palette.query)
                                .id_salt("loom-palette-query")
                                .hint_text("Search Loom: actions, Archons, Angels…")
                                .frame(false)
                                .font(FontId::proportional(15.0))
                                .desired_width(f32::INFINITY),
                        );
                        if palette.focus {
                            field.request_focus();
                            palette.focus = false;
                        }
                        if field.changed() {
                            palette.selected = 0;
                        }
                    });
                });
            let y = ui.cursor().top();
            ui.painter()
                .hline(ui.max_rect().x_range(), y, Stroke::new(1.0, ink.rule));
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt("loom-palette-list")
                .max_height(420.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if ranked.is_empty() {
                        ui.add_space(18.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("Nothing in Loom matches").color(ink.faint))
                        });
                        ui.add_space(18.0);
                    }
                    // A long list is for searching, not scrolling: the first
                    // hundred are what a query reaches.
                    for (row, n) in ranked.iter().take(120).enumerate() {
                        let entry = &entries[*n];
                        let selected = row == palette.selected;
                        let response = palette_row(ui, ink, entry, selected);
                        if selected && (up || down) {
                            response.scroll_to_me(None);
                        }
                        if response.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                            palette.selected = row;
                        }
                        if response.clicked() {
                            chosen = Some(*n);
                        }
                    }
                    ui.add_space(6.0);
                });
            let y = ui.cursor().top();
            ui.painter()
                .hline(ui.max_rect().x_range(), y, Stroke::new(1.0, ink.rule));
            egui::Frame::none()
                .inner_margin(egui::Margin::symmetric(14.0, 7.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (key, what) in [("↑↓", "navigate"), ("Enter", "run"), ("Esc", "close")]
                        {
                            crate::chrome::kbd(ui, key);
                            ui.label(RichText::new(what).size(11.0).color(ink.faint));
                            ui.add_space(8.0);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(counted(ranked.len(), "match", "matches"))
                                    .font(FontId::monospace(10.5))
                                    .color(ink.faint),
                            );
                        });
                    });
                });
        });
        let picked = chosen
            .and_then(|n| entries.get(n))
            .filter(|e| e.blocked.is_none())
            .map(|e| e.pick.clone());
        if close || picked.is_some() {
            self.loom.shell.palette = None;
        }
        match picked {
            Some(Pick::Do(action)) => action.run(self, ctx),
            Some(Pick::Go(key)) => {
                if let Key::Universe(id) = &key {
                    self.loom.folded.remove(id);
                }
                self.loom_select(key);
            }
            None => {}
        }
    }
}

/// A thin upright rule between status fields.
fn divider(ui: &mut egui::Ui, k: Ink) {
    ui.add_space(10.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(1.0, 12.0), Sense::hover());
    ui.painter()
        .vline(rect.center().x, rect.y_range(), Stroke::new(1.0, k.rule));
    ui.add_space(10.0);
}

/// One status field: a small label, then its value in mono.
fn field(ui: &mut egui::Ui, k: Ink, label: &str, value: &str, tone: Color32, tip: &str) {
    let response = ui
        .horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.label(
                RichText::new(label)
                    .font(FontId::monospace(9.0))
                    .color(k.faint),
            );
            ui.label(
                RichText::new(value)
                    .font(FontId::monospace(11.0))
                    .color(tone),
            );
        })
        .response;
    response.on_hover_text(tip);
}

/// One menu row: its mark in the gutter, its name, its key at the right. A
/// row that cannot run is drawn faint and says why on hover. Returns whether
/// it was clicked.
fn menu_row(ui: &mut egui::Ui, k: Ink, action: Action, s: &Studio) -> bool {
    let blocked = action.ready(s).err();
    let width = ui.available_width().max(300.0);
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width, 26.0),
        if blocked.is_none() {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let painter = ui.painter_at(rect);
    if response.hovered() && blocked.is_none() {
        painter.rect_filled(rect, 4.0, k.wash(State::Info));
    }
    let text = if blocked.is_some() { k.faint } else { k.ink };
    let gutter = Pos2::new(rect.left() + 12.0, rect.center().y);
    match action.mark(s) {
        Mark::Check(true) => {
            let tick = Stroke::new(
                1.7,
                if blocked.is_some() {
                    k.faint
                } else {
                    k.focus()
                },
            );
            painter.line_segment(
                [gutter + Vec2::new(-4.0, 0.0), gutter + Vec2::new(-1.0, 3.5)],
                tick,
            );
            painter.line_segment(
                [gutter + Vec2::new(-1.0, 3.5), gutter + Vec2::new(5.0, -4.0)],
                tick,
            );
        }
        Mark::Radio(true) => {
            painter.circle_filled(
                gutter,
                3.5,
                if blocked.is_some() {
                    k.faint
                } else {
                    k.focus()
                },
            );
        }
        Mark::Radio(false) => {
            painter.circle_stroke(gutter, 3.5, Stroke::new(1.0, k.rule));
        }
        Mark::Check(false) | Mark::None => {}
    }
    painter.text(
        Pos2::new(rect.left() + 26.0, rect.center().y),
        Align2::LEFT_CENTER,
        action.shown(s),
        FontId::proportional(13.0),
        text,
    );
    if let Some(binding) = action.keys().first() {
        painter.text(
            Pos2::new(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            binding.text(),
            FontId::monospace(11.0),
            k.faint,
        );
    }
    let response = match blocked {
        Some(reason) => response.on_hover_text(reason),
        None => response
            .on_hover_text(action.about())
            .on_hover_cursor(egui::CursorIcon::PointingHand),
    };
    response.clicked()
}

/// One palette row: the name and where it lives, its key at the right.
fn palette_row(ui: &mut egui::Ui, k: Ink, entry: &Entry, selected: bool) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
    let painter = ui.painter_at(rect);
    let inner = rect.shrink2(Vec2::new(8.0, 2.0));
    if selected {
        painter.rect_filled(inner, 6.0, k.wash(State::Info));
        painter.rect_filled(
            Rect::from_min_size(
                inner.left_top() + Vec2::new(0.0, 8.0),
                Vec2::new(2.0, inner.height() - 16.0),
            ),
            1.0,
            k.focus(),
        );
    }
    let tone = if entry.blocked.is_some() {
        k.faint
    } else {
        k.ink
    };
    let left = inner.left() + 14.0;
    painter.text(
        Pos2::new(left, inner.top() + 12.0),
        Align2::LEFT_CENTER,
        &entry.name,
        FontId::proportional(13.5),
        tone,
    );
    let second = match (&entry.blocked, &entry.pick) {
        (Some(reason), _) => format!("{} · {reason}", entry.group),
        (None, Pick::Do(action)) => format!("{} · {}", entry.group, action.about()),
        (None, Pick::Go(_)) => entry.group.clone(),
    };
    let room = ((inner.width() - 120.0) / 6.0).max(20.0) as usize;
    painter.text(
        Pos2::new(left, inner.top() + 27.0),
        Align2::LEFT_CENTER,
        clip(&second, room),
        FontId::proportional(11.0),
        k.faint,
    );
    if !entry.keys.is_empty() {
        let galley = painter.layout_no_wrap(entry.keys.clone(), FontId::monospace(10.5), k.mid);
        let chip = Rect::from_min_size(
            Pos2::new(
                inner.right() - 12.0 - galley.size().x - 10.0,
                inner.center().y - 9.0,
            ),
            Vec2::new(galley.size().x + 10.0, 18.0),
        );
        painter.rect(chip, 4.0, k.fill, Stroke::new(1.0, k.rule));
        painter.galley(chip.center() - galley.size() * 0.5, galley, k.mid);
    }
    response.on_hover_cursor(if entry.blocked.is_some() {
        egui::CursorIcon::NotAllowed
    } else {
        egui::CursorIcon::PointingHand
    })
}

/// A card over a dimmed workstation. A click outside it, or `close` set by
/// the caller, closes it.
pub(super) fn modal(
    ctx: &egui::Context,
    k: Ink,
    id: &str,
    width: f32,
    close: &mut bool,
    body: impl FnOnce(&mut egui::Ui),
) {
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new((id, "backdrop")))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let response = ui.allocate_rect(screen, Sense::click());
            ui.painter().rect_filled(
                screen,
                0.0,
                Color32::from_black_alpha(if k.dark() { 120 } else { 56 }),
            );
            if response.clicked() {
                *close = true;
            }
        });
    let width = width.min(screen.width() - 40.0);
    egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Tooltip)
        .fixed_pos(Pos2::new(
            screen.center().x - width / 2.0,
            screen.top() + 80.0,
        ))
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(k.chrome)
                .stroke(Stroke::new(1.0, k.rule))
                .rounding(10.0)
                .shadow(egui::epaint::Shadow {
                    offset: Vec2::new(0.0, 10.0),
                    blur: 32.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(if k.dark() { 110 } else { 40 }),
                })
                .show(ui, |ui| {
                    ui.set_width(width);
                    body(ui);
                });
        });
}

/// What the pointer does in Loom, beside what the keys do.
const GESTURES: &[(&str, &str)] = &[
    ("Wheel", "Scroll the tracks"),
    ("Ctrl+Wheel", "Zoom time around the pointer"),
    ("Shift+Wheel", "Pan time"),
    ("Alt+Wheel", "Size the tracks"),
    ("Drag ruler", "Select a stretch of time"),
    ("Click ruler", "Set the cursor"),
    ("Drag lanes", "Pan time"),
    ("Click a clip", "Select its turn"),
    ("Double-click clip", "Open its God"),
    ("Right-click", "A clip's or track's controls"),
    ("Ctrl+click", "Pick a body, or drop its pick"),
    ("Shift+click", "Pick every body from the selection to it"),
];

/// The shortcuts card's groups: each menu's keyed actions, then the
/// pointer, as (heading, rows of keys and what they do).
fn shortcut_groups() -> Vec<(&'static str, Vec<(String, &'static str)>)> {
    let mut groups: Vec<(&'static str, Vec<(String, &'static str)>)> = Vec::new();
    for (action, menu) in every_action() {
        let keys: Vec<String> = action.keys().iter().map(|b| b.text()).collect();
        if keys.is_empty() {
            continue;
        }
        let row = (keys.join(" / "), action.name());
        match groups.iter_mut().find(|(m, _)| *m == menu) {
            Some((_, rows)) => rows.push(row),
            None => groups.push((menu, vec![row])),
        }
    }
    groups.push((
        "Pointer",
        GESTURES
            .iter()
            .map(|(g, what)| ((*g).to_string(), *what))
            .collect(),
    ));
    groups
}

/// Share groups out over `columns` so the columns stand about level: the
/// tallest group first into the shortest column, then each column in the
/// menus' own order.
fn balance(heights: &[usize], columns: usize) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..heights.len()).collect();
    order.sort_by_key(|n| std::cmp::Reverse(heights[*n]));
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); columns];
    let mut used = vec![0; columns];
    for n in order {
        let shortest = (0..columns).min_by_key(|c| used[*c]).unwrap_or(0);
        used[shortest] += heights[n];
        out[shortest].push(n);
    }
    for column in &mut out {
        column.sort_unstable();
    }
    out
}

fn shortcuts_card(ui: &mut egui::Ui, k: Ink) {
    egui::Frame::none().inner_margin(egui::Margin::symmetric(22.0, 18.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Keyboard shortcuts").font(kaos_system::ui::theme::semibold(18.0)).color(k.ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new("Esc to close").font(FontId::monospace(10.5)).color(k.faint));
            });
        });
        ui.label(
            RichText::new("Single keys answer when no field has the keyboard. Every one is also in a menu and in the palette.")
                .size(12.0)
                .color(k.mid),
        );
        ui.add_space(14.0);
        let groups = shortcut_groups();
        let heights: Vec<usize> = groups.iter().map(|(_, rows)| rows.len() + 2).collect();
        let columns = balance(&heights, 3);
        let room = (ui.ctx().screen_rect().height() - 240.0).max(200.0);
        egui::ScrollArea::vertical().id_salt("loom-shortcuts").max_height(room).min_scrolled_height(room).auto_shrink([false, true]).show(ui, |ui| {
            ui.columns(3, |cols| {
                for (ui, column) in cols.iter_mut().zip(&columns) {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // The keys stand in a column as wide as this column's
                    // longest, so a chord never runs into its name.
                    let keys_width = column
                        .iter()
                        .flat_map(|n| &groups[*n].1)
                        .map(|(keys, _)| ui.painter().layout_no_wrap(keys.clone(), FontId::monospace(11.0), k.focus()).size().x)
                        .fold(0.0_f32, f32::max)
                        + 14.0;
                    for n in column {
                        let (menu, rows) = &groups[*n];
                        ui.label(crate::kit::signpost(menu, k));
                        ui.add_space(4.0);
                        for (keys, what) in rows {
                            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 21.0), Sense::hover());
                            let p = ui.painter_at(rect);
                            p.text(rect.left_center(), Align2::LEFT_CENTER, keys, FontId::monospace(11.0), k.focus());
                            p.text(rect.left_center() + Vec2::new(keys_width, 0.0), Align2::LEFT_CENTER, *what, FontId::proportional(12.5), k.ink);
                        }
                        ui.add_space(14.0);
                    }
                }
            });
        });
    });
}

fn about_card(ui: &mut egui::Ui, k: Ink) {
    egui::Frame::none().inner_margin(egui::Margin::symmetric(24.0, 20.0)).show(ui, |ui| {
        ui.label(RichText::new("Loom").font(kaos_system::ui::theme::semibold(22.0)).color(k.ink));
        ui.add_space(10.0);
        for line in [
            "A digital audio workstation is built for many voices at once, each on its own track, over time. The Multiverse is that shape, so Loom draws it as one.",
            "An Aeon is a folder track, an Archon a track, an Angel a lane. A clip is one turn — handed out, then answered or failed, or still live under the playhead. Rites are markers.",
            "The transport starts and holds the whole Pleroma; the mixer shows every Archon's level; Devices shows the model and programs a track sounds with. Every control is the real one: nothing here is a picture of a button.",
        ] {
            ui.label(RichText::new(line).size(13.0).color(k.mid));
            ui.add_space(6.0);
        }
        ui.add_space(4.0);
        ui.label(RichText::new("F1 lists every key · Ctrl+K searches every action · Esc closes").font(FontId::monospace(10.5)).color(k.faint));
    });
}

impl Loom {
    /// Loom's own choices, saved with the view: which page, which panel,
    /// what stands beside them.
    pub(in crate::multiverse) fn saved(&self) -> Value {
        let page = match self.page {
            Page::Arrange => "arrange",
            Page::Session => "session",
            Page::Mixer => "mixer",
            Page::Editor => "editor",
            Page::Monitor => "monitor",
        };
        json!({
            "page": page,
            "bottom": self.bottom.label().to_lowercase(),
            "browser": self.browser,
            "detail": self.detail,
            "abraxas": self.shell.abraxas,
            "monitor_window": self.monitor.window,
        })
    }

    /// Take the saved choices back; anything missing keeps its default.
    pub(in crate::multiverse) fn restore(&mut self, saved: &Value) {
        if let Some(page) = saved["page"].as_str() {
            self.page = match page {
                "session" => Page::Session,
                "mixer" => Page::Mixer,
                "editor" => Page::Editor,
                "monitor" => Page::Monitor,
                _ => Page::Arrange,
            };
        }
        if let Some(bottom) = saved["bottom"].as_str() {
            if let Some(found) = Bottom::ALL
                .into_iter()
                .find(|b| b.label().eq_ignore_ascii_case(bottom))
            {
                self.bottom = found;
            }
        }
        if let Some(on) = saved["browser"].as_bool() {
            self.browser = on;
        }
        if let Some(on) = saved["detail"].as_bool() {
            self.detail = on;
        }
        if let Some(on) = saved["abraxas"].as_bool() {
            self.shell.abraxas = on;
        }
        if let Some(window) = saved["monitor_window"].as_u64() {
            if super::monitor::WINDOWS.iter().any(|(w, ..)| *w == window) {
                self.monitor.window = window;
            }
        }
    }
}

impl Studio {
    /// Make this Studio Loom's own tab.
    pub(crate) fn pin_loom(&mut self) {
        self.loom_app = true;
        self.interface = super::Interface::Loom;
    }

    /// Whether this Studio is drawing Loom now — the window gives Loom its
    /// own Ctrl+K while it does.
    pub(crate) fn in_loom(&self) -> bool {
        self.loom_app || self.interface == super::Interface::Loom
    }
}

impl crate::Editor {
    /// Loom in a tab of its own: the one already open, or a new one.
    pub(crate) fn open_loom(&mut self) {
        self.open_loom_in(kaos_universe::god_store());
    }

    pub(crate) fn open_loom_in(&mut self, store: std::path::PathBuf) {
        let existing = self.tabs.iter().find_map(|tab| {
            matches!(&tab.content, crate::Pane::Multiverse(s) if s.loom_app).then_some(tab.id)
        });
        if let Some(id) = existing {
            self.tabs.select(id);
            return;
        }
        let mut studio = Studio::open_in(store);
        // With the app's Abraxas awake, this tab speaks through it.
        studio.voice = self.abraxas.is_none();
        studio.pin_loom();
        self.tabs
            .open("loom", crate::Pane::Multiverse(Box::new(studio)));
    }

    /// Carry out what a Studio asked of the window.
    pub(in crate::multiverse) fn loom_app_request(
        &mut self,
        at: Where,
        app: App,
    ) -> Result<String, String> {
        match app {
            App::Classic => {
                self.open_multiverse();
                Ok("Opened the Classic Multiverse".into())
            }
            App::Loom => {
                self.open_loom();
                Ok("Opened Loom".into())
            }
            App::Settings => {
                self.open_settings();
                Ok("Opened Settings".into())
            }
            App::Home => {
                self.open_home();
                Ok("Opened Home".into())
            }
            App::Palette => {
                self.open_palette();
                Ok("Opened the command palette".into())
            }
            App::Close => match at {
                Where::Tab(tab) => {
                    self.close_tab(tab);
                    Ok("Closed Loom".into())
                }
                Where::Abraxas => Err("Abraxas is not a tab".into()),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiverse::loom::tests::populate;

    /// The fixture, read into Loom's model as a frame would read it.
    fn peopled(studio: &mut Studio, store: &std::path::Path) {
        populate(studio, store);
        let open = studio.open.id.clone();
        studio
            .loom
            .refresh(&open, &studio.universes, &studio.world, &studio.grove, None);
        assert!(!studio.loom.model.aeons.is_empty());
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaos-loom-shell-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The chrome as a person sees it — the bars, the palette mid-search,
    /// the shortcuts card and a menu dropped open — rendered to PNGs when
    /// KAOS_SKY_SHOTS names a directory.
    #[test]
    fn shell_shots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for light in [false, true] {
            for name in ["palette", "shortcuts", "menu"] {
                let store = scratch("shot");
                let mut studio = Studio::open_in(store.clone());
                let ink = Ink::in_mode(light);
                let ctx = crate::test_context();
                crate::theme::install_theme(&ctx, ink);
                crate::theme::install_fonts(&ctx);
                let mut atlas = crate::multiverse::shot::Atlas::default();
                for n in 0..30 {
                    populate(&mut studio, &store);
                    if n == 10 {
                        studio.loom_select(Key::God("kenoma-0".into()));
                        match name {
                            "palette" => {
                                A::Palette.run(&mut studio, &ctx);
                                studio.loom.shell.palette.as_mut().unwrap().query = "mute".into();
                            }
                            "shortcuts" => A::Shortcuts.run(&mut studio, &ctx),
                            _ => {}
                        }
                    }
                    let mut events = Vec::new();
                    // The Track menu, clicked open where the bar draws it.
                    let at = Pos2::new(190.0, 71.0);
                    if name == "menu" && n == 12 {
                        events.push(egui::Event::PointerMoved(at));
                        events.push(egui::Event::PointerButton {
                            pos: at,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: Modifiers::NONE,
                        });
                    }
                    if name == "menu" && n == 13 {
                        events.push(egui::Event::PointerButton {
                            pos: at,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: Modifiers::NONE,
                        });
                    }
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                Vec2::new(1680.0, 1000.0),
                            )),
                            time: Some(1.0 + n as f64 * 0.1),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| studio.ui(ui, ink));
                        },
                    );
                    atlas.absorb(&output);
                    if n == 29 {
                        crate::multiverse::shot::rasterise(&ctx, output, ink, &atlas)
                            .save_png(dir.join(format!(
                                "loom-shell-{name}-{}.png",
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

    #[test]
    fn every_action_is_in_a_menu_and_in_the_palette() {
        let store = scratch("table");
        let mut studio = Studio::open_in(store.clone());
        peopled(&mut studio, &store);
        let entries = studio.loom_palette_entries();
        let listed = every_action();
        // Every variant is reachable: one of each kind is in the table.
        let all = [
            A::CopyEvents,
            A::CopyTurns,
            A::OpenGod,
            A::OpenClassic,
            A::OpenLoomTab,
            A::Close,
            A::SelectTurnTime,
            A::ClearTime,
            A::Deselect,
            A::ClearSolo,
            A::FoldAll,
            A::UnfoldAll,
            A::FlipPage,
            A::Browser,
            A::DetailPanel,
            A::Follow,
            A::TempoLanes,
            A::ZoomIn,
            A::ZoomOut,
            A::ZoomSelection,
            A::PlayPause,
            A::Play,
            A::Pause,
            A::Stop,
            A::Record,
            A::Loop,
            A::Seq,
            A::Mute,
            A::Solo,
            A::Arm,
            A::Lanes,
            A::Charge,
            A::StopArchon,
            A::AngelRetry,
            A::AngelHold,
            A::AngelStop,
            A::RetryFailed,
            A::ResumeHeld,
            A::RetryAll,
            A::ResumeAll,
            A::StartHost,
            A::StopHost,
            A::HoldMonitor,
            A::Undo,
            A::Redo,
            A::Tempo,
            A::Hasten,
            A::Slow,
            A::TimeFreeze,
            A::TimeRestore,
            A::Leap,
            A::StopTheWorld,
            A::ApplyPlan,
            A::DismissPlan,
            A::ApplyStaged,
            A::StopAbraxas,
            A::ResumeAbraxas,
            A::PickAll,
            A::PickNone,
            A::PickInvert,
            A::DemiurgeRaise,
            A::DemiurgeWake,
            A::DemiurgeRest,
            A::DemiurgeRestart,
            A::ReviveAll,
            A::InsertAeon,
            A::InsertArchon,
            A::InsertAngel,
            A::InsertPlane,
            A::FastDream,
            A::StandingWork,
            A::Breathe,
            A::RemoveAngel,
            A::RemoveArchon,
            A::RemoveAeon,
            A::Abraxas,
            A::Settings,
            A::Home,
            A::KaosPalette,
            A::Palette,
            A::Shortcuts,
            A::About,
        ];
        for action in all {
            assert!(
                listed.iter().any(|(a, _)| *a == action),
                "{action:?} is in no menu"
            );
        }
        for page in [
            Page::Arrange,
            Page::Session,
            Page::Mixer,
            Page::Editor,
            Page::Monitor,
        ] {
            assert!(listed.iter().any(|(a, _)| *a == A::Page(page)), "{page:?}");
        }
        for bottom in Bottom::ALL {
            assert!(
                listed.iter().any(|(a, _)| *a == A::Panel(bottom)),
                "{bottom:?}"
            );
        }
        for verb in Verb::ALL {
            assert!(listed.iter().any(|(a, _)| *a == A::Batch(verb)), "{verb:?}");
        }
        for shelf in [
            Shelf::Tracks,
            Shelf::Instruments,
            Shelf::Programs,
            Shelf::Rituals,
            Shelf::Imaginary,
            Shelf::Planes,
            Shelf::Lineage,
        ] {
            assert!(
                listed.iter().any(|(a, _)| *a == A::Shelf(shelf)),
                "{shelf:?}"
            );
        }
        for (action, _) in &listed {
            assert!(
                !action.name().is_empty() && !action.about().is_empty(),
                "{action:?}"
            );
            assert!(
                entries
                    .iter()
                    .any(|e| e.pick == Pick::Do(*action) && e.name == action.shown(&studio)),
                "{action:?} is not in the palette"
            );
        }
        // Names are unique, so the palette never offers two of one thing.
        let mut names: Vec<&str> = listed.iter().map(|(a, _)| a.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), listed.len());
        // No key runs two actions.
        let mut keys: Vec<Binding> = listed
            .iter()
            .flat_map(|(a, _)| a.keys().iter().copied())
            .collect();
        let before = keys.len();
        keys.dedup_by(|a, b| a == b);
        keys.sort_by_key(|b| b.text());
        keys.dedup();
        assert_eq!(keys.len(), before, "a key is bound twice");
        // And the palette can go to every Archon and Angel.
        for angel in studio.loom.model.angels() {
            assert!(
                entries
                    .iter()
                    .any(|e| e.pick == Pick::Go(angel.key.clone())),
                "{}",
                angel.name
            );
        }
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn the_palette_finds_by_loose_spelling_and_says_why_not() {
        let store = scratch("rank");
        let mut studio = Studio::open_in(store.clone());
        peopled(&mut studio, &store);
        let entries = studio.loom_palette_entries();
        let first = |query: &str| {
            rank(&entries, query)
                .first()
                .map(|n| entries[*n].name.clone())
        };
        assert_eq!(
            first("zoom sel").as_deref(),
            Some("Zoom to the time selection")
        );
        assert_eq!(first("mute").as_deref(), Some("Mute: hold new work"));
        assert_eq!(first("mixer").as_deref(), Some("Mixer"));
        assert_eq!(first("archon 1.0").as_deref(), Some("Go to Archon 1.0"));
        assert_eq!(first("triage").as_deref(), Some("Go to Triage"));
        // A description word reaches an action whose name does not hold it.
        assert!(rank(&entries, "clipboard")
            .iter()
            .any(|n| entries[*n].pick == Pick::Do(A::CopyEvents)));
        assert!(rank(&entries, "qqxz").is_empty());
        assert_eq!(
            rank(&entries, "").len(),
            entries.len(),
            "an empty query lists everything"
        );
        // Without a selection, Track actions are listed and say why not.
        let mute = entries
            .iter()
            .find(|e| e.pick == Pick::Do(A::Mute))
            .unwrap();
        assert!(mute.blocked.is_some());
        studio.loom_select(Key::God("kenoma-0".into()));
        let entries = studio.loom_palette_entries();
        assert!(entries
            .iter()
            .find(|e| e.pick == Pick::Do(A::Mute))
            .unwrap()
            .blocked
            .is_none());
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn keys_and_the_palette_run_the_table() {
        let store = scratch("keys");
        let mut studio = Studio::open_in(store.clone());
        peopled(&mut studio, &store);
        let ctx = crate::test_context();
        let ink = Ink::in_mode(false);
        let frame = |studio: &mut Studio, events: Vec<egui::Event>| {
            let modifiers = events
                .iter()
                .find_map(|e| match e {
                    egui::Event::Key { modifiers, .. } => Some(*modifiers),
                    _ => None,
                })
                .unwrap_or_default();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1600.0, 960.0))),
                    events,
                    modifiers,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| studio.ui(ui, ink));
                },
            );
        };
        let press = |key: K, modifiers: Modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(&mut studio, Vec::new());
        frame(&mut studio, vec![press(K::Num3, Modifiers::NONE)]);
        assert_eq!(studio.loom.bottom, Bottom::Events);
        frame(&mut studio, vec![press(K::B, Modifiers::NONE)]);
        assert!(!studio.loom.browser);
        frame(&mut studio, vec![press(K::Num3, Modifiers::ALT)]);
        assert_eq!(studio.loom.page, Page::Mixer);
        // The palette opens on Ctrl+K, filters, and runs the chosen action.
        frame(&mut studio, vec![press(K::K, Modifiers::COMMAND)]);
        assert!(studio.loom.shell.palette.is_some());
        frame(&mut studio, vec![egui::Event::Text("show browser".into())]);
        frame(&mut studio, Vec::new());
        assert_eq!(
            studio.loom.shell.palette.as_ref().unwrap().query,
            "show browser"
        );
        frame(&mut studio, vec![press(K::Enter, Modifiers::NONE)]);
        assert!(studio.loom.shell.palette.is_none(), "Enter runs and closes");
        assert!(studio.loom.browser, "the Browser action ran");
        // Plain keys wait while the palette has the keyboard.
        frame(&mut studio, vec![press(K::K, Modifiers::COMMAND)]);
        frame(&mut studio, vec![press(K::Num1, Modifiers::NONE)]);
        assert_eq!(studio.loom.bottom, Bottom::Events);
        frame(&mut studio, vec![press(K::Escape, Modifiers::NONE)]);
        assert!(studio.loom.shell.palette.is_none());
        // F1 toggles the shortcuts card; Esc closes it.
        frame(&mut studio, vec![press(K::F1, Modifiers::NONE)]);
        assert_eq!(studio.loom.shell.overlay, Some(Overlay::Shortcuts));
        frame(&mut studio, vec![press(K::Escape, Modifiers::NONE)]);
        assert_eq!(studio.loom.shell.overlay, None);
        // Chords answer even while the Rebis editor has the keyboard.
        frame(&mut studio, vec![press(K::Num4, Modifiers::ALT)]);
        assert_eq!(studio.loom.page, Page::Editor);
        frame(&mut studio, Vec::new());
        frame(&mut studio, vec![press(K::Num1, Modifiers::ALT)]);
        assert_eq!(studio.loom.page, Page::Arrange);
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn loom_opens_as_a_tab_of_its_own() {
        let store = scratch("tab");
        // Everything the window opens is read from this scratch root, never
        // from the person's own store.
        kaos_universe::root::Root::Project(store.clone()).scoped(|| {
            let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
            editor.open_loom();
            let loom = editor.tabs.active_id().unwrap();
            match editor.tabs.get(loom) {
                Some(pane @ crate::Pane::Multiverse(studio)) => {
                    assert!(studio.loom_app && studio.in_loom());
                    assert_eq!(crate::chrome::Place::of(pane), crate::chrome::Place::Loom);
                }
                _ => panic!("Loom is a Multiverse pane pinned to Loom"),
            }
            assert_eq!(
                editor.tabs.iter().find(|t| t.id == loom).unwrap().title,
                "loom"
            );
            // Opening it again goes back to it rather than opening a second.
            let count = editor.tabs.len();
            editor.open_loom();
            assert_eq!(editor.tabs.len(), count);
            assert_eq!(editor.tabs.active_id(), Some(loom));
            // The Multiverse place is the Classic tab, never Loom's.
            editor.open_multiverse();
            let classic = editor.tabs.active_id().unwrap();
            assert_ne!(classic, loom);
            assert!(
                matches!(editor.tabs.get(classic), Some(crate::Pane::Multiverse(s)) if !s.loom_app)
            );
            // File › Open in its own tab, from the Classic tab drawn as Loom,
            // asks the window, which returns to the one Loom tab.
            if let Some(crate::Pane::Multiverse(studio)) = editor.tabs.get_mut(classic) {
                studio.interface = super::super::Interface::Loom;
                A::OpenLoomTab.run(studio, &crate::test_context());
            }
            editor.multiverse_requests(classic);
            assert_eq!(editor.tabs.active_id(), Some(loom));
            // Open the Classic Multiverse, from Loom's tab, goes to that tab
            // and leaves Loom as it is.
            if let Some(crate::Pane::Multiverse(studio)) = editor.tabs.get_mut(loom) {
                A::OpenClassic.run(studio, &crate::test_context());
                assert!(studio.in_loom(), "Loom's tab never turns Classic");
            }
            editor.multiverse_requests(loom);
            assert_eq!(editor.tabs.active_id(), Some(classic));
            // Close asks the window to close Loom's tab.
            if let Some(crate::Pane::Multiverse(studio)) = editor.tabs.get_mut(loom) {
                A::Close.run(studio, &crate::test_context());
            }
            editor.multiverse_requests(loom);
            assert!(editor.tabs.get(loom).is_none(), "Close closed the Loom tab");
            assert!(editor.tabs.get(classic).is_some());
        });
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn loom_keeps_its_view_and_leaves_the_classic_choice_alone() {
        let store = scratch("persist");
        let mut classic = Studio::open_in(store.clone());
        classic.interface = super::super::Interface::Classic;
        classic.save_now();
        drop(classic);
        let mut loom = Studio::open_in(store.clone());
        loom.pin_loom();
        loom.loom.page = Page::Mixer;
        loom.loom.bottom = Bottom::Log;
        loom.loom.browser = false;
        loom.loom.shell.abraxas = false;
        loom.save_now();
        drop(loom);
        let reopened = Studio::open_in(store.clone());
        assert_eq!(
            reopened.interface,
            super::super::Interface::Classic,
            "the Multiverse tab's choice survives Loom"
        );
        assert_eq!(reopened.loom.page, Page::Mixer);
        assert_eq!(reopened.loom.bottom, Bottom::Log);
        assert!(!reopened.loom.browser);
        assert!(!reopened.loom.shell.abraxas);
        drop(reopened);
        let _ = std::fs::remove_dir_all(store);
    }
}
