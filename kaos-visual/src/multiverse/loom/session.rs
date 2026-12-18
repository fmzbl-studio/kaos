//! Session: the clip launcher.
//!
//! Where the arrangement reads the Pleroma over time, the Session view reads
//! it as a launcher does: what each voice can be made to do right now. Every
//! Archon is a column under its Aeon, its header a strip top with Mute, Solo
//! and Arm. Every Angel is a slot in that column holding its assignment and
//! its last turn, as the chronicle paired it — live and red while it runs,
//! moss when it answered, the danger colour when it failed, amber when it is
//! held or waiting — and a slot launches the real thing:
//!
//! - ▶ on an Angel that is not working runs its last assignment again (the
//!   workspace's `retry`, which refuses a turn in flight or a being that never
//!   had one, so it is offered only where neither is the case).
//! - ■ on a working or waiting Angel stops it and its branch (`stop`); a paused
//!   one resumes (`resume`); pause is in its menu.
//! - A double click, or Charge…, gives it a message: the same dialog Classic
//!   and the arrangement open.
//!
//! The square under each column stops that whole Archon, and Stop all clips
//! the whole multiverse — both after the same confirmation Classic asks for.
//! The column at the right lists the multiverse's saved rituals as scenes;
//! launching one plans it in its own Aeon and leaves the plan waiting for
//! consent exactly as the Rituals shelf does, so Auto-accept takes it or the
//! Rites panel asks.
//!
//! The arrows move the slot cursor (which is the selection), Enter launches
//! it, Delete or Backspace stops it when it works. Space stays the transport.
//!
//! Under each column's Angels, the empty slots hold their queued work, item
//! by item, read off each workspace on a thread. Click, Ctrl- and
//! Shift-click pick items; the right-click pushes them together into the
//! next turn (PushQueue), keeps the first ones and drops the rest
//! (DropQueue), or retires every item holding some words (RetireQueue);
//! dragging an item along its Angel's queue reorders it (RemakeQueue). An
//! Angel whose time stands frozen says so, and its queued charges wait.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use kaos_universe::simulation::Key;
use kaos_universe::universes::Universe;

use super::arrange::{Clip, ClipKey, Outcome, Session};
use super::{
    clip, counted, now_ms, paint_cell, spent, state_bar, Angel, Archon, Bottom, Cell, Model,
};
use crate::multiverse::{Ask, Studio};
use crate::theme::{Ink, State};

/// A column: one Archon's slots.
const COLUMN: f32 = 184.0;
/// The space between two columns of one Aeon.
const GUTTER: f32 = 4.0;
/// The space between two Aeons.
const AEON_GAP: f32 = 18.0;
/// The Aeon's band over its columns.
const BAND: f32 = 26.0;
/// The Archon's header under the band.
const TRACK: f32 = 82.0;
/// Everything above the first slot.
const HEAD: f32 = BAND + TRACK + 8.0;
/// One slot, with the space under it.
const ROW: f32 = 48.0;
const SLOT: f32 = 44.0;
/// The track-stop row under the slots.
const STOPS: f32 = 42.0;
/// The scene column at the right.
const SCENES: f32 = 256.0;
const SCENE_ROW: f32 = 58.0;
/// How often the rituals on disk are listed again.
const SCENES_EVERY: Duration = Duration::from_secs(5);
/// How often the queues are read again while the launcher is drawn.
const QUEUES_EVERY: Duration = Duration::from_secs(3);
/// The most queued items shown under one Angel.
const QUEUE_SHOWN: usize = 6;

/// One queued item: its Archon, its Angel, its place in that queue.
pub(super) type Item = (String, u64, usize);

/// Every Angel's queue, by (Archon, Angel).
type Read = HashMap<(String, u64), Vec<String>>;

/// Every Angel's queued work, as its workspace holds it, read off the
/// window: on a thread every few seconds while the launcher is drawn, and
/// at once when a count the households report moves.
#[derive(Default)]
pub(crate) struct Queues {
    pub(super) items: HashMap<(String, u64), Vec<String>>,
    job: Option<Receiver<Read>>,
    read_at: Option<Instant>,
    /// The households' own counts when last read: a change reads again.
    counted: Vec<usize>,
    pinned: bool,
}

impl Queues {
    fn follow(&mut self, model: &Model, wake: Option<&egui::Context>) {
        if self.pinned {
            return;
        }
        if let Some(job) = &self.job {
            if let Ok(items) = job.try_recv() {
                self.items = items;
                self.job = None;
            }
        }
        let counted: Vec<usize> = model.angels().map(|a| a.queued).collect();
        let moved = counted != self.counted;
        let due = moved || self.read_at.is_none_or(|at| at.elapsed() >= QUEUES_EVERY);
        if !due || self.job.is_some() {
            return;
        }
        self.counted = counted;
        self.read_at = Some(Instant::now());
        let roots: Vec<(String, PathBuf)> = model
            .aeons
            .iter()
            .flat_map(|a| &a.archons)
            .map(|a| (a.id.clone(), a.root.clone()))
            .collect();
        let wake = wake.cloned();
        let (send, receive) = channel();
        std::thread::spawn(move || {
            let mut items = HashMap::new();
            for (god, root) in roots {
                let Some(state) = std::fs::read_to_string(root.join("workspace.json"))
                    .ok()
                    .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                else {
                    continue;
                };
                for agent in state["agents"].as_array().into_iter().flatten() {
                    let (Some(id), Some(queue)) = (agent["id"].as_u64(), agent["queue"].as_array())
                    else {
                        continue;
                    };
                    let queue: Vec<String> = queue
                        .iter()
                        .filter_map(|m| m.as_str().map(str::to_string))
                        .collect();
                    if !queue.is_empty() {
                        items.insert((god.clone(), id), queue);
                    }
                }
            }
            let _ = send.send(items);
            if let Some(wake) = wake {
                wake.request_repaint();
            }
        });
        self.job = Some(receive);
    }

    /// Stand queues in for the disk, for a test or a shot.
    #[cfg(test)]
    pub(super) fn pin(&mut self, items: HashMap<(String, u64), Vec<String>>) {
        self.pinned = true;
        self.items = items;
    }
}

/// What the right-click on picked queued items does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QueueAct {
    /// Push them together into the next turn (PushQueue).
    Push,
    /// Keep the queue up to the last picked item, drop what follows (DropQueue).
    Keep,
    /// Retire every item holding some words (RetireQueue).
    Retire,
}

/// What a slot reads as: its Angel's state, and when the Angel rests, how its
/// last turn ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tone {
    /// A turn in flight.
    Live,
    /// Work waiting for it, nothing running.
    Queued,
    /// Paused, or stopped and holding new work.
    Held,
    /// It failed, or its last turn did.
    Failed,
    /// Resting; its last turn answered.
    Done,
    /// Resting, with no turn the chronicle remembers.
    Idle,
}

impl Tone {
    fn colour(self, k: Ink) -> Color32 {
        match self {
            Self::Live => k.accent,
            Self::Queued | Self::Held => k.warning(),
            Self::Failed => k.danger,
            Self::Done => k.success(),
            Self::Idle => k.control(),
        }
    }
}

/// What a slot can be made to do. Each is one real order or dialog.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Launch {
    /// Run the last assignment again: `retry`.
    Retry,
    /// Stop it and its branch, clearing their queues: `stop`.
    Stop,
    /// Pause it and its branch: `pause`.
    Pause,
    /// Resume it and its branch, releasing a hold: `resume`.
    Resume,
    /// Give it a message: the Charge dialog.
    Charge,
}

impl Launch {
    /// The workspace order this is, if it is one.
    pub(super) fn action(self) -> Option<&'static str> {
        match self {
            Self::Retry => Some("retry"),
            Self::Stop => Some("stop"),
            Self::Pause => Some("pause"),
            Self::Resume => Some("resume"),
            Self::Charge => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Retry => "Launch again",
            Self::Stop => "Stop",
            Self::Pause => "Pause",
            Self::Resume => "Resume",
            Self::Charge => "Charge…",
        }
    }

    fn tip(self) -> &'static str {
        match self {
            Self::Retry => "Run its last assignment again",
            Self::Stop => "Stop its turn and its branch, and clear their queues",
            Self::Pause => "Pause it and its branch",
            Self::Resume => "Resume it and its branch, and release its hold",
            Self::Charge => "Give it a message; it wakes to act on it",
        }
    }

    /// What the order reads as once sent: sent, not done — the workspace
    /// answers in a notice when it refuses.
    fn sent(self, name: &str) -> String {
        match self {
            Self::Retry => format!("{name}: launched again"),
            Self::Stop => format!("{name}: stop sent"),
            Self::Pause => format!("{name}: pause sent"),
            Self::Resume => format!("{name}: resume sent"),
            Self::Charge => String::new(),
        }
    }
}

/// One slot, derived from its Angel and its last turn.
#[derive(Clone, Debug)]
pub(super) struct Slot {
    pub(super) tone: Tone,
    /// The state in a word, drawn beside its colour.
    pub(super) word: String,
    /// The second line: how long, how long ago, or what it is on.
    pub(super) detail: String,
    /// Everything it offers, the launch button first.
    pub(super) offers: Vec<Launch>,
    pub(super) turn: Option<ClipKey>,
    /// When the live turn started, for its progress.
    pub(super) since: Option<u64>,
}

impl Slot {
    pub(super) fn primary(&self) -> Option<Launch> {
        self.offers.first().copied()
    }
}

/// A length of time, briefly.
pub(super) fn length(ms: u64) -> String {
    let s = ms / 1_000;
    match s {
        0..=59 => format!("{s}s"),
        60..=599 => format!("{}m {}s", s / 60, s % 60),
        600..=3_599 => format!("{}m", s / 60),
        3_600..=86_399 => format!("{}h {}m", s / 3_600, (s % 3_600) / 60),
        _ => format!("{}d", s / 86_400),
    }
}

fn ago(at: u64, now: u64) -> String {
    let s = now.saturating_sub(at) / 1_000;
    match s {
        0..=59 => "just now".into(),
        60..=3_599 => format!("{}m ago", s / 60),
        3_600..=86_399 => format!("{}h ago", s / 3_600),
        _ => format!("{}d ago", s / 86_400),
    }
}

/// The newest turn of every Angel, by (God, being).
pub(super) fn last_turns(session: &Session) -> HashMap<(&str, u64), &Clip> {
    let mut last: HashMap<(&str, u64), &Clip> = HashMap::new();
    for turn in &session.clips {
        let Some(being) = turn.key.being else {
            continue;
        };
        let entry = last.entry((turn.key.god.as_str(), being)).or_insert(turn);
        if turn.start() >= entry.start() {
            *entry = turn;
        }
    }
    last
}

/// A slot from its Angel and its last turn, as of `now`.
///
/// What a slot offers follows what the workspace accepts: `retry` refuses a
/// being with a turn in flight and one that never had a turn, so it is
/// offered only to a resting Angel with an assignment or a remembered turn;
/// `stop` and `pause` only where something runs or waits; `resume` where it
/// is held. Charge is always there.
pub(super) fn slot_of(angel: &Angel, last: Option<&Clip>, now: u64) -> Slot {
    let task = angel
        .task
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let ran = last.is_some() || !task.is_empty();
    let tone = match angel.cell {
        Cell::Working => Tone::Live,
        Cell::Waiting => Tone::Queued,
        Cell::Held => Tone::Held,
        Cell::Failed => Tone::Failed,
        Cell::Idle => match last.map(|turn| turn.outcome) {
            Some(Outcome::Done) => Tone::Done,
            Some(Outcome::Failed) => Tone::Failed,
            _ => Tone::Idle,
        },
    };
    let paused = angel.status == "paused";
    let offers = match tone {
        Tone::Live | Tone::Queued => vec![Launch::Stop, Launch::Pause, Launch::Charge],
        Tone::Held if paused => vec![Launch::Resume, Launch::Stop, Launch::Charge],
        // Stopped: held, nothing in flight. Running it again releases it.
        Tone::Held if ran => vec![Launch::Retry, Launch::Resume, Launch::Charge],
        Tone::Held => vec![Launch::Resume, Launch::Charge],
        Tone::Failed | Tone::Done | Tone::Idle if ran => vec![Launch::Retry, Launch::Charge],
        Tone::Failed | Tone::Done | Tone::Idle => vec![Launch::Charge],
    };
    // A turn that started under the live Angel is the live one.
    let live_turn = last.filter(|turn| turn.live(angel.cell == Cell::Working));
    let since = live_turn.map(Clip::start);
    let ended = |turn: &Clip| turn.end.map(|end| (end, end.saturating_sub(turn.start())));
    let word = match tone {
        Tone::Live => "live".to_string(),
        Tone::Queued => "queued".to_string(),
        Tone::Held if paused => "paused".to_string(),
        Tone::Held => "held".to_string(),
        Tone::Failed if angel.cell == Cell::Failed => "failed".to_string(),
        Tone::Failed => "last failed".to_string(),
        Tone::Done => last.map_or("answered", |turn| turn.word(false)).to_string(),
        Tone::Idle => "idle".to_string(),
    };
    let detail = match (tone, last) {
        (Tone::Live, _) => match since {
            Some(start) => format!("running {}", length(now.saturating_sub(start))),
            None => "running".to_string(),
        },
        (Tone::Queued, _) => {
            if angel.queued > 0 {
                counted(angel.queued, "message waiting", "messages waiting")
            } else {
                "work waiting".to_string()
            }
        }
        (_, Some(turn)) => match ended(turn) {
            Some((end, took)) => format!("{} · took {}", ago(end, now), length(took)),
            None => format!("started {} · no end recorded", ago(turn.start(), now)),
        },
        (_, None) if !task.is_empty() => clip(task, 60),
        (_, None) => "no turn yet".to_string(),
    };
    Slot {
        tone,
        word,
        detail,
        offers,
        turn: last.map(|turn| turn.key.clone()),
        since,
    }
}

/// A saved ritual, launchable.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Scene {
    pub(super) name: String,
    pub(super) path: PathBuf,
    /// The Aeon it is written in, by id, and by name.
    pub(super) universe: String,
    pub(super) aeon: String,
    /// One line: its own first comment, or the rites it performs.
    pub(super) about: String,
}

/// Every ritual written in these Aeons, in their order and then by name.
pub(super) fn scenes(universes: &[&Universe]) -> Vec<Scene> {
    let mut out = Vec::new();
    for universe in universes {
        for (name, path) in kaos_universe::library::written(universe) {
            let source = std::fs::read_to_string(&path).unwrap_or_default();
            out.push(Scene {
                name,
                path,
                universe: universe.id.clone(),
                aeon: universe.name.clone(),
                about: about(&source),
            });
        }
    }
    out
}

/// A ritual in one line: the first thing its author said about it in a
/// comment, or else the rites it performs, by name, in order.
pub(super) fn about(source: &str) -> String {
    let said = source
        .lines()
        .map(str::trim)
        .take_while(|line| line.is_empty() || line.starts_with(';'))
        .map(|line| line.trim_start_matches(';').trim())
        .find(|line| !line.is_empty());
    if let Some(said) = said {
        return clip(said, 90);
    }
    // Heads of forms, by depth: a ritual is either a list of forms or forms
    // one after another, so whichever depth names rites is the one read.
    let mut heads: [Vec<String>; 2] = [Vec::new(), Vec::new()];
    let mut depth = 0usize;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ';' => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '"' => {
                let mut escaped = false;
                for c in chars.by_ref() {
                    if escaped {
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else if c == '"' {
                        break;
                    }
                }
            }
            '(' => {
                depth += 1;
                let mut head = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_whitespace() || c == '(' || c == ')' || c == '"' {
                        break;
                    }
                    head.push(c);
                    chars.next();
                }
                if (1..=2).contains(&depth) {
                    heads[depth - 1].push(head);
                }
            }
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    let named = |heads: &Vec<String>| heads.iter().any(|h| !h.is_empty() && h != "#");
    let chosen = if named(&heads[0]) {
        &heads[0]
    } else {
        &heads[1]
    };
    let mut rites: Vec<&str> = Vec::new();
    for head in chosen {
        if !head.is_empty() && head != "#" && head != "=" && !rites.contains(&head.as_str()) {
            rites.push(head);
        }
    }
    match rites.len() {
        0 => "no rites".into(),
        1..=4 => rites.join(" · "),
        n => format!("{} · +{} more", rites[..3].join(" · "), n - 3),
    }
}

/// The launcher's own state: the cursor, and the scenes read off disk.
#[derive(Default)]
pub(crate) struct Launcher {
    /// The slot the keys act on, by (God, being).
    pub(super) cursor: Option<(String, u64)>,
    pub(super) scenes: Vec<Scene>,
    read_at: Option<Instant>,
    read_for: String,
    /// Scroll the cursor into view on the next frame.
    reveal: bool,
    /// The selection last scrolled to, so a selection made anywhere else
    /// — the strata, the arrangement, the palette — is brought into view once.
    followed: Option<Key>,
    /// Every Angel's queued work.
    pub(crate) queues: Queues,
    /// The queued items picked.
    pub(super) queue_picked: BTreeSet<Item>,
    /// The queued item being dragged, and where it would land.
    dragging: Option<Item>,
    drop_at: Option<usize>,
}

/// What a click or key asked for, done after the frame.
enum Do {
    Select {
        key: Key,
        turn: Option<ClipKey>,
    },
    /// A slot clicked with Ctrl or Shift: picked with the others.
    Pick(Key, egui::Modifiers),
    Batch(super::control::Verb),
    QueuePick(Item, egui::Modifiers),
    Queue(QueueAct),
    DragStart(Item),
    /// Drop a dragged item at a new place in its Angel's queue (its own
    /// place: the drag ends and nothing changes).
    Reorder {
        item: Item,
        to: usize,
    },
    Launch {
        root: PathBuf,
        god: String,
        universe: String,
        id: u64,
        name: String,
        launch: Launch,
    },
    StopTrack {
        god: String,
        label: String,
    },
    StopEverything,
    Scene(Scene),
    Mute(String),
    Solo(String),
    Arm(String),
    Rituals,
}

/// One column's place on the page.
struct Column {
    aeon: usize,
    archon: usize,
    x: f32,
}

/// The order a launch is, for a slot of `archon`.
fn launching(archon: &Archon, angel: &Angel, launch: Launch) -> Do {
    Do::Launch {
        root: archon.root.clone(),
        god: archon.id.clone(),
        universe: archon.universe.clone(),
        id: angel.id,
        name: angel.name.clone(),
        launch,
    }
}

/// Where the cursor goes on an arrow: across columns it keeps its row as far
/// as the next column has one; within a column it stops at the ends.
pub(super) fn step(
    grid: &[Vec<u64>],
    at: Option<(usize, usize)>,
    dx: i32,
    dy: i32,
) -> Option<(usize, usize)> {
    let first = grid.iter().position(|column| !column.is_empty())?;
    let Some((c, r)) = at else {
        return Some((first, 0));
    };
    if dx != 0 {
        let mut next = c as i32;
        loop {
            next += dx;
            if next < 0 || next as usize >= grid.len() {
                return Some((c, r));
            }
            let column = &grid[next as usize];
            if !column.is_empty() {
                return Some((next as usize, r.min(column.len() - 1)));
            }
        }
    }
    let rows = grid[c].len();
    let r = (r as i32 + dy).clamp(0, rows.saturating_sub(1) as i32) as usize;
    Some((c, r))
}

impl Studio {
    /// The Session page.
    pub(super) fn loom_session(&mut self, ui: &mut egui::Ui, ink: Ink) {
        self.loom_scenes_refresh();
        let loom = &mut self.loom;
        loom.launcher.queues.follow(&loom.model, self.wake.as_ref());
        if let Some(Key::Being(god, id)) = &self.selected {
            self.loom.launcher.cursor = Some((god.clone(), *id));
        }
        if self.loom.launcher.followed != self.selected {
            self.loom.launcher.followed.clone_from(&self.selected);
            self.loom.launcher.reveal = true;
        }
        let now = now_ms();
        let mut asks: Vec<Do> = Vec::new();

        // Lay the columns out: Aeons left to right, their audible Archons in
        // each, a gap between Aeons.
        let mut columns: Vec<Column> = Vec::new();
        let mut bands: Vec<(usize, f32, f32)> = Vec::new();
        let mut x = 14.0;
        for (a, aeon) in self.loom.model.aeons.iter().enumerate() {
            let start = x;
            for (g, archon) in aeon.archons.iter().enumerate() {
                if self.loom.audible(&archon.id) {
                    columns.push(Column {
                        aeon: a,
                        archon: g,
                        x,
                    });
                    x += COLUMN + GUTTER;
                }
            }
            if x > start {
                bands.push((a, start, x - GUTTER));
                x += AEON_GAP - GUTTER;
            }
        }
        let width = x + 10.0;
        let rows = columns
            .iter()
            .map(|c| {
                let archon = &self.loom.model.aeons[c.aeon].archons[c.archon];
                archon.angels.len() + queue_rows(archon, &self.loom.launcher.queues).len()
            })
            .max()
            .unwrap_or(0);

        // The keys, against the grid as laid out.
        self.loom_session_keys(ui, &columns, &mut asks);

        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let scenes_rect = Rect::from_min_max(
            Pos2::new(area.right() - SCENES, area.top()),
            area.right_bottom(),
        );
        let grid_rect = Rect::from_min_max(
            area.left_top(),
            Pos2::new(scenes_rect.left(), area.bottom()),
        );
        ui.painter().rect_filled(
            grid_rect,
            0.0,
            crate::theme::blend(ink.ground, ink.fill, 0.35),
        );

        let reveal = std::mem::take(&mut self.loom.launcher.reveal);
        let pulse = super::pulse(ui);
        let time = ui.input(|i| i.time);
        let modifiers = ui.input(|i| i.modifiers);
        let selected = self.selected.clone();
        let cursor = self.loom.launcher.cursor.clone();
        let mut drop_at: Option<usize> = None;
        let studio: &Studio = self;
        let model: &Model = &studio.loom.model;
        let session: &Session = &studio.loom.session;
        let solo = &studio.loom.solo;
        let launcher = &studio.loom.launcher;
        let atlas = studio.loom.atlas.as_deref();
        let stands = |key: &Key| -> Option<super::tempo::Pace> {
            let pace = super::tempo::Pace::of(atlas?, &studio.loom_clock(key)?, now);
            pace.stands().then_some(pace)
        };
        let last = last_turns(session);

        if columns.is_empty() {
            let painter = ui.painter_at(grid_rect);
            let centre = grid_rect.center();
            let (title, more) = if model.aeons.iter().all(|aeon| aeon.archons.is_empty()) {
                ("No Archon is here yet.", "Found one from Abraxas, or from an Aeon in the Classic view; its Angels become slots here.")
            } else {
                (
                    "Nothing is soloed in view.",
                    "Every Archon is hidden by Solo. Clear Solo on a track to see its slots.",
                )
            };
            painter.text(
                centre - Vec2::new(0.0, 12.0),
                Align2::CENTER_CENTER,
                title,
                kaos_system::ui::theme::medium(15.0),
                ink.ink,
            );
            painter.text(
                centre + Vec2::new(0.0, 12.0),
                Align2::CENTER_CENTER,
                more,
                FontId::proportional(12.5),
                ink.mid,
            );
        } else {
            let mut grid_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(grid_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            egui::ScrollArea::both()
                .id_salt("loom-session")
                .auto_shrink([false, false])
                .show_viewport(&mut grid_ui, |ui, viewport| {
                    let height = HEAD + rows as f32 * ROW + STOPS + 16.0;
                    let (content, _) = ui.allocate_exact_size(Vec2::new(width.max(viewport.width()), height.max(viewport.height())), Sense::hover());
                    let origin = content.min;
                    let visible = viewport.translate(origin.to_vec2());
                    let painter = ui.painter_at(visible);
                    // The slot band: under the pinned headers, over the pinned stops.
                    let slots_bottom = (origin.y + HEAD + rows as f32 * ROW + 4.0).min(visible.bottom() - STOPS);
                    let band = Rect::from_min_max(Pos2::new(visible.left(), visible.top() + HEAD), Pos2::new(visible.right(), slots_bottom));
                    let slot_painter = painter.with_clip_rect(band);
                    let first_row = (((band.top() - origin.y - HEAD) / ROW).floor().max(0.0)) as usize;
                    let last_row = ((((band.bottom() - origin.y - HEAD) / ROW).ceil()) as usize).min(rows);

                    for column in &columns {
                        let left = origin.x + column.x;
                        let archon = &model.aeons[column.aeon].archons[column.archon];
                        if reveal {
                            // Bring the selection into view: the column for
                            // an Archon, the slot for an Angel, clear of the
                            // pinned headers and stops.
                            if selected.as_ref() == Some(&archon.key) {
                                ui.scroll_to_rect(Rect::from_min_size(Pos2::new(left - 8.0, visible.top()), Vec2::new(COLUMN + 16.0, HEAD)), None);
                            } else if let Some(r) = archon.angels.iter().position(|a| selected.as_ref() == Some(&a.key)) {
                                let rect = Rect::from_min_size(Pos2::new(left, origin.y + HEAD + r as f32 * ROW), Vec2::new(COLUMN, SLOT));
                                ui.scroll_to_rect(Rect::from_min_max(rect.min - Vec2::new(8.0, HEAD + 4.0), rect.max + Vec2::new(8.0, STOPS + 4.0)), None);
                            }
                        }
                        if left > visible.right() || left + COLUMN < visible.left() {
                            continue;
                        }
                        // The column's well, so empty slots read as a grid;
                        // the first of them hold the Angels' queued work.
                        let queued = queue_rows(archon, &launcher.queues);
                        for r in first_row..last_row {
                            let rect = Rect::from_min_size(Pos2::new(left, origin.y + HEAD + r as f32 * ROW), Vec2::new(COLUMN, SLOT));
                            let Some(angel) = archon.angels.get(r) else {
                                let Some(row) = queued.get(r - archon.angels.len()) else {
                                    slot_painter.rect_stroke(rect.shrink(0.5), 5.0, Stroke::new(1.0, crate::theme::blend(ink.ground, ink.rule, 0.55)));
                                    continue;
                                };
                                let item: Item = (archon.id.clone(), row.angel.id, row.index);
                                let response = ui
                                    .interact(rect.intersect(band), ui.id().with(("loom-queued", &item)), Sense::click_and_drag())
                                    .on_hover_cursor(egui::CursorIcon::Grab);
                                let frozen = stands(&row.angel.key).is_some();
                                let picked = launcher.queue_picked.contains(&item);
                                let dragged = launcher.dragging.as_ref() == Some(&item);
                                paint_queued(&slot_painter, rect, row, picked, response.hovered() || dragged, frozen, ink);
                                // Where a dragged item of this queue would land.
                                if let Some((g, b, _)) = &launcher.dragging {
                                    if *g == archon.id && *b == row.angel.id && response.contains_pointer() {
                                        drop_at = Some(row.index);
                                        slot_painter.hline(rect.x_range(), rect.top() - 2.0, Stroke::new(2.0, ink.focus()));
                                    }
                                }
                                if response.drag_started() {
                                    asks.push(Do::DragStart(item.clone()));
                                }
                                if response.drag_stopped() {
                                    if let Some(to) = launcher.drop_at.filter(|to| *to != row.index) {
                                        asks.push(Do::Reorder { item: item.clone(), to });
                                    } else {
                                        asks.push(Do::Reorder { item: item.clone(), to: row.index });
                                    }
                                }
                                if response.clicked() {
                                    asks.push(Do::QueuePick(item.clone(), modifiers));
                                }
                                let response = response.on_hover_text(format!(
                                    "{} · queued {} of {}{}\n{}\nClick picks · Ctrl/Shift-click picks more · drag to reorder · right-click to push, keep or retire",
                                    row.angel.name,
                                    row.index + 1,
                                    row.total,
                                    if frozen { " · its time stands frozen: this charge waits for a thaw" } else { "" },
                                    clip(row.text, 300)
                                ));
                                response.context_menu(|ui| {
                                    let n = launcher.queue_picked.len().max(1);
                                    ui.label(egui::RichText::new(format!("{} queued", counted(n, "item", "items"))).strong());
                                    if ui.button("Push together").on_hover_text("Hand them to the next turn together, with everything queued before them (PushQueue)").clicked() {
                                        if !picked {
                                            asks.push(Do::QueuePick(item.clone(), egui::Modifiers::NONE));
                                        }
                                        asks.push(Do::Queue(QueueAct::Push));
                                        ui.close_menu();
                                    }
                                    if ui.button("Keep the first, drop the rest…").on_hover_text("Keep each queue up to its last picked item; drop what follows (DropQueue, asks first)").clicked() {
                                        if !picked {
                                            asks.push(Do::QueuePick(item.clone(), egui::Modifiers::NONE));
                                        }
                                        asks.push(Do::Queue(QueueAct::Keep));
                                        ui.close_menu();
                                    }
                                    if ui.button("Retire matching…").on_hover_text("Retire every queued item holding some words, saved under the Archon's retired/ (RetireQueue, asks first)").clicked() {
                                        if !picked {
                                            asks.push(Do::QueuePick(item.clone(), egui::Modifiers::NONE));
                                        }
                                        asks.push(Do::Queue(QueueAct::Retire));
                                        ui.close_menu();
                                    }
                                });
                                continue;
                            };
                            let mut slot = slot_of(angel, last.get(&(archon.id.as_str(), angel.id)).copied(), now);
                            let frozen = stands(&angel.key);
                            if frozen.is_some() {
                                slot.word = "frozen".into();
                                let waiting = launcher.queues.items.get(&(archon.id.clone(), angel.id)).map_or(angel.queued, Vec::len);
                                if waiting > 0 {
                                    slot.detail = format!("{} for a thaw", counted(waiting, "charge waits", "charges wait"));
                                }
                            }
                            let chosen = selected.as_ref() == Some(&angel.key) || studio.loom.picked.contains(&angel.key);
                            let at_cursor = cursor.as_ref().is_some_and(|(g, id)| g == &archon.id && *id == angel.id);
                            let response = ui
                                .interact(rect.intersect(band), ui.id().with(("loom-slot", &archon.id, angel.id)), Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            paint_slot(&slot_painter, rect, angel, &slot, chosen || at_cursor, response.hovered(), ink, pulse, time);
                            if frozen.is_some() {
                                super::tempo::hatch(&slot_painter, rect.shrink(1.5), crate::theme::blend(ink.chrome, ink.focus(), 0.22), 7.0);
                            }
                            if studio.loom.picked.contains(&angel.key) {
                                paint_picked(&slot_painter, Pos2::new(rect.right() - 15.0, rect.bottom() - 14.0), ink);
                            }
                            // The launch button, over the slot.
                            let button = launch_rect(rect);
                            if let Some(primary) = slot.primary() {
                                if band.contains_rect(button) {
                                    let hit = ui
                                        .interact(button, ui.id().with(("loom-launch", &archon.id, angel.id)), Sense::click())
                                        .on_hover_text(format!("{} — {}", primary.label(), primary.tip()));
                                    paint_launch(&slot_painter, button, primary, slot.tone, hit.hovered(), ink, pulse);
                                    if hit.clicked() {
                                        asks.push(Do::Select { key: angel.key.clone(), turn: slot.turn.clone() });
                                        asks.push(launching(archon, angel, primary));
                                    }
                                } else {
                                    paint_launch(&slot_painter, button, primary, slot.tone, false, ink, pulse);
                                }
                            }
                            if response.double_clicked() {
                                asks.push(launching(archon, angel, Launch::Charge));
                            } else if response.clicked() && (modifiers.command || modifiers.ctrl || modifiers.shift) {
                                asks.push(Do::Pick(angel.key.clone(), modifiers));
                            } else if response.clicked() {
                                asks.push(Do::Select { key: angel.key.clone(), turn: slot.turn.clone() });
                            }
                            let mut tip = slot_tip(angel, &slot, last.get(&(archon.id.as_str(), angel.id)).copied());
                            match &frozen {
                                Some(super::tempo::Pace::Still { by }) => tip.push_str(&format!("\nIts time stands still: {} is frozen. Charges wait for a thaw", by.describe())),
                                Some(_) => tip.push_str("\nIts own time stands frozen. Charges wait for a thaw"),
                                None => {}
                            }
                            let response = response.on_hover_ui(|ui| {
                                ui.set_max_width(360.0);
                                ui.label(egui::RichText::new(tip).size(12.0).color(ink.ink));
                                ui.label(
                                    egui::RichText::new("Click selects · ▶/■ or Enter launches · double-click charges · right-click for more")
                                        .size(10.5)
                                        .color(ink.faint),
                                );
                            });
                            response.context_menu(|ui| {
                                // A picked slot acts with the others.
                                if studio.loom.picked.contains(&angel.key) {
                                    if let Some(verb) = super::control::batch_items(ui, studio) {
                                        asks.push(Do::Batch(verb));
                                    }
                                    return;
                                }
                                ui.label(egui::RichText::new(format!("{} · {}", angel.name, slot.word)).strong());
                                for launch in &slot.offers {
                                    if ui.button(launch.label()).on_hover_text(launch.tip()).clicked() {
                                        asks.push(Do::Select { key: angel.key.clone(), turn: slot.turn.clone() });
                                        asks.push(launching(archon, angel, *launch));
                                        ui.close_menu();
                                    }
                                }
                                ui.separator();
                                if ui.button("Select").clicked() {
                                    asks.push(Do::Select { key: angel.key.clone(), turn: slot.turn.clone() });
                                    ui.close_menu();
                                }
                            });
                        }
                        // The track's stop, pinned under its slots.
                        let stop = Rect::from_min_size(Pos2::new(left, slots_bottom + 6.0), Vec2::new(COLUMN, STOPS - 12.0));
                        let counts = archon.counts();
                        let moving = counts.of(Cell::Working) + counts.of(Cell::Waiting);
                        let hit = ui
                            .interact(stop, ui.id().with(("loom-track-stop", &archon.id)), Sense::click())
                            .on_hover_text(format!("Stop every Angel of {} and hold its new work — asks first", archon.name));
                        paint_track_stop(&painter, stop, moving, hit.hovered(), ink);
                        if hit.clicked() {
                            asks.push(Do::StopTrack { god: archon.id.clone(), label: archon.name.clone() });
                        }
                    }

                    // The headers, pinned at the top.
                    let head = Rect::from_min_max(visible.left_top(), Pos2::new(visible.right(), visible.top() + HEAD));
                    painter.rect_filled(head, 0.0, crate::theme::blend(ink.ground, ink.fill, 0.35));
                    painter.hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1.0, ink.rule));
                    for (a, start, end) in &bands {
                        let aeon = &model.aeons[*a];
                        let r = Rect::from_min_max(Pos2::new(origin.x + start, visible.top() + 4.0), Pos2::new(origin.x + end, visible.top() + BAND - 2.0));
                        if r.right() < visible.left() || r.left() > visible.right() {
                            continue;
                        }
                        let chosen = selected.as_ref() == Some(&aeon.key);
                        painter.rect(r, 5.0, crate::theme::blend(ink.chrome, ink.fill, 0.55), Stroke::new(1.0, if chosen { ink.focus() } else { ink.rule }));
                        // The name stays readable while the band scrolls past.
                        let text_left = r.left().max(visible.left() + 4.0) + 10.0;
                        let name = painter.text(Pos2::new(text_left, r.center().y), Align2::LEFT_CENTER, "AEON", FontId::monospace(9.0), ink.faint);
                        let name = painter.text(Pos2::new(name.right() + 8.0, r.center().y), Align2::LEFT_CENTER, clip(&aeon.name, 28), kaos_system::ui::theme::semibold(12.5), ink.ink);
                        let counts = aeon.counts();
                        painter.text(
                            Pos2::new(name.right() + 10.0, r.center().y),
                            Align2::LEFT_CENTER,
                            format!("{} · {}", counted(aeon.archons.len(), "Archon", "Archons"), counted(counts.total(), "Angel", "Angels")),
                            FontId::proportional(11.0),
                            ink.mid,
                        );
                        if ui.interact(r, ui.id().with(("loom-session-aeon", a)), Sense::click()).clicked() {
                            asks.push(Do::Select { key: aeon.key.clone(), turn: None });
                        }
                    }
                    for column in &columns {
                        let left = origin.x + column.x;
                        if left > visible.right() || left + COLUMN < visible.left() {
                            continue;
                        }
                        let archon = &model.aeons[column.aeon].archons[column.archon];
                        let rect = Rect::from_min_size(Pos2::new(left, visible.top() + BAND + 2.0), Vec2::new(COLUMN, TRACK));
                        let picked = studio.loom.picked.contains(&archon.key);
                        let chosen = selected.as_ref() == Some(&archon.key) || picked;
                        track_head(ui, &painter, rect, archon, chosen, solo.contains(&archon.id), ink, &mut asks, studio);
                        if picked {
                            paint_picked(&painter, Pos2::new(rect.right() - 15.0, rect.top() + 6.0), ink);
                        }
                        if let Some(pace) = stands(&archon.key) {
                            // The whole column stands: said in a word, and hatched.
                            let tag = Rect::from_min_size(Pos2::new(rect.right() - 80.0, rect.top() + 6.0), Vec2::new(58.0, 16.0));
                            painter.rect(tag, 3.0, ink.wash(State::Info), Stroke::new(1.0, crate::theme::blend(ink.chrome, ink.focus(), 0.5)));
                            super::tempo::hatch(&painter, tag.shrink(1.0), crate::theme::blend(ink.chrome, ink.focus(), 0.25), 5.0);
                            painter.text(tag.center(), Align2::CENTER_CENTER, pace.chip(), FontId::monospace(9.5), ink.focus());
                        }
                    }
                });
        }
        self.loom.launcher.drop_at = drop_at;

        self.loom_scene_column(ui, scenes_rect, ink, &mut asks);
        self.loom_session_do(asks);
    }

    /// Arrows, Enter and Delete, when no field has the keyboard.
    fn loom_session_keys(&mut self, ui: &egui::Ui, columns: &[Column], asks: &mut Vec<Do>) {
        if ui.memory(|m| m.focused().is_some()) || ui.ctx().wants_keyboard_input() {
            return;
        }
        let pressed = |key: egui::Key| ui.input(|i| i.key_pressed(key) && i.modifiers.is_none());
        let grid: Vec<Vec<u64>> = columns
            .iter()
            .map(|c| {
                self.loom.model.aeons[c.aeon].archons[c.archon]
                    .angels
                    .iter()
                    .map(|a| a.id)
                    .collect()
            })
            .collect();
        let at = self.loom.launcher.cursor.as_ref().and_then(|(god, id)| {
            let c = columns
                .iter()
                .position(|c| self.loom.model.aeons[c.aeon].archons[c.archon].id == *god)?;
            Some((c, grid[c].iter().position(|a| a == id)?))
        });
        let moves = [
            (egui::Key::ArrowLeft, -1, 0),
            (egui::Key::ArrowRight, 1, 0),
            (egui::Key::ArrowUp, 0, -1),
            (egui::Key::ArrowDown, 0, 1),
        ];
        for (key, dx, dy) in moves {
            if !pressed(key) {
                continue;
            }
            if let Some((c, r)) = step(&grid, at, dx, dy) {
                let archon = &self.loom.model.aeons[columns[c].aeon].archons[columns[c].archon];
                let angel = &archon.angels[r];
                let last = last_turns(&self.loom.session);
                let slot = slot_of(
                    angel,
                    last.get(&(archon.id.as_str(), angel.id)).copied(),
                    now_ms(),
                );
                self.loom.launcher.cursor = Some((archon.id.clone(), angel.id));
                self.loom.launcher.reveal = true;
                asks.push(Do::Select {
                    key: angel.key.clone(),
                    turn: slot.turn,
                });
            }
            return;
        }
        let Some((c, r)) = at else { return };
        let archon = &self.loom.model.aeons[columns[c].aeon].archons[columns[c].archon];
        let angel = &archon.angels[r];
        let last = last_turns(&self.loom.session);
        let slot = slot_of(
            angel,
            last.get(&(archon.id.as_str(), angel.id)).copied(),
            now_ms(),
        );
        if pressed(egui::Key::Enter) {
            if let Some(primary) = slot.primary() {
                asks.push(launching(archon, angel, primary));
            }
        } else if (pressed(egui::Key::Delete) || pressed(egui::Key::Backspace))
            && matches!(slot.tone, Tone::Live | Tone::Queued)
        {
            asks.push(launching(archon, angel, Launch::Stop));
        }
    }

    /// List the rituals again when the multiverse changed or a few seconds
    /// passed: they are files a person or Abraxas may write at any time.
    fn loom_scenes_refresh(&mut self) {
        let launcher = &mut self.loom.launcher;
        let due = launcher
            .read_at
            .is_none_or(|at| at.elapsed() >= SCENES_EVERY)
            || launcher.read_for != self.open.id;
        if !due {
            return;
        }
        let universes: Vec<&Universe> = self
            .universes
            .iter()
            .map(|(universe, _)| universe)
            .collect();
        launcher.scenes = scenes(&universes);
        launcher.read_at = Some(Instant::now());
        launcher.read_for.clone_from(&self.open.id);
    }

    /// The scene column: every saved ritual, and the master stop.
    fn loom_scene_column(&mut self, ui: &mut egui::Ui, rect: Rect, ink: Ink, asks: &mut Vec<Do>) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, ink.chrome);
        painter.vline(
            rect.left() + 0.5,
            rect.y_range(),
            Stroke::new(1.0, ink.rule),
        );
        let inner = rect.shrink2(Vec2::new(14.0, 0.0));
        // The heading, level with the track headers.
        painter.text(
            Pos2::new(inner.left(), rect.top() + 12.0),
            Align2::LEFT_TOP,
            "SCENES",
            FontId::monospace(9.0),
            ink.faint,
        );
        painter.text(
            Pos2::new(inner.left(), rect.top() + 28.0),
            Align2::LEFT_TOP,
            "Rituals",
            kaos_system::ui::theme::semibold(15.0),
            ink.ink,
        );
        let scenes = self.loom.launcher.scenes.clone();
        painter.text(
            Pos2::new(inner.right(), rect.top() + 32.0),
            Align2::RIGHT_TOP,
            counted(scenes.len(), "ritual", "rituals"),
            FontId::proportional(11.0),
            ink.mid,
        );
        painter.text(
            Pos2::new(inner.left(), rect.top() + 54.0),
            Align2::LEFT_TOP,
            if self.pending.is_some() {
                "A plan waits for consent in Rites"
            } else {
                "Launch plans it; nothing applies until consent"
            },
            FontId::proportional(11.0),
            if self.pending.is_some() {
                ink.warning()
            } else {
                ink.faint
            },
        );
        painter.hline(
            rect.x_range(),
            rect.top() + HEAD - 0.5,
            Stroke::new(1.0, ink.rule),
        );
        let list = Rect::from_min_max(
            Pos2::new(rect.left() + 1.0, rect.top() + HEAD),
            Pos2::new(rect.right(), rect.bottom() - STOPS - 8.0),
        );
        let mut list_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(list)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        egui::ScrollArea::vertical()
            .id_salt("loom-scenes")
            .auto_shrink([false, false])
            .show(&mut list_ui, |ui| {
                if scenes.is_empty() {
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.vertical(|ui| {
                            ui.set_max_width(SCENES - 36.0);
                            ui.label(egui::RichText::new("No ritual is saved in this Pleroma.").size(12.5).color(ink.ink));
                            ui.label(
                                egui::RichText::new("A ritual is Rebis kept to cast again. Write one in the browser's Rituals shelf and it appears here as a scene.")
                                    .size(11.5)
                                    .color(ink.mid),
                            );
                            ui.add_space(6.0);
                            if crate::kit::quiet(ui, ink, "Open Rituals").clicked() {
                                asks.push(Do::Rituals);
                            }
                        });
                    });
                    return;
                }
                for (n, scene) in scenes.iter().enumerate() {
                    let (row, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), SCENE_ROW), Sense::click());
                    if !ui.is_rect_visible(row) {
                        continue;
                    }
                    let p = ui.painter_at(row);
                    let card = row.shrink2(Vec2::new(10.0, 3.0));
                    let hovered = response.hovered();
                    p.rect(
                        card,
                        6.0,
                        if hovered { crate::theme::blend(ink.chrome, ink.fill, 0.7) } else { crate::theme::blend(ink.chrome, ink.fill, 0.35) },
                        Stroke::new(1.0, ink.rule),
                    );
                    let button = Rect::from_center_size(Pos2::new(card.left() + 18.0, card.center().y), Vec2::splat(22.0));
                    p.circle(button.center(), 11.0, if hovered { ink.ink } else { ink.chrome }, Stroke::new(1.0, if hovered { ink.ink } else { ink.control() }));
                    triangle(&p, button.center(), 4.6, if hovered { ink.chrome } else { ink.ink });
                    let text_left = button.right() + 10.0;
                    let room = card.right() - 8.0 - text_left;
                    let chip = p.layout_no_wrap(clip(&scene.aeon, 14), FontId::monospace(9.5), ink.secondary);
                    let chip_rect = Rect::from_min_size(Pos2::new(card.right() - 8.0 - chip.size().x - 10.0, card.top() + 8.0), chip.size() + Vec2::new(10.0, 4.0));
                    p.rect(chip_rect, 3.0, ink.wash(State::Info), Stroke::NONE);
                    p.galley(chip_rect.min + Vec2::new(5.0, 2.0), chip, ink.secondary);
                    let name_room = ((chip_rect.left() - 6.0 - text_left) / 7.0).max(4.0) as usize;
                    p.text(Pos2::new(text_left, card.top() + 9.0), Align2::LEFT_TOP, clip(&scene.name, name_room), kaos_system::ui::theme::medium(12.5), ink.ink);
                    p.text(
                        Pos2::new(text_left, card.top() + 29.0),
                        Align2::LEFT_TOP,
                        clip(&scene.about, (room / 5.8).max(6.0) as usize),
                        FontId::proportional(11.0),
                        ink.mid,
                    );
                    let launch = ui.interact(button.expand(2.0), ui.id().with(("loom-scene-launch", n)), Sense::click());
                    let response = response.on_hover_text(format!(
                        "{}\n{} · {}\n{}\nLaunch plans it in {}; it waits for consent in Rites, or Auto-accept applies it.",
                        scene.name,
                        scene.aeon,
                        scene.about,
                        scene.path.display(),
                        scene.aeon
                    ));
                    if launch.clicked() || response.double_clicked() {
                        asks.push(Do::Scene(scene.clone()));
                    }
                }
            });
        // The master stop, level with the track stops.
        let stop = Rect::from_min_max(
            Pos2::new(inner.left(), rect.bottom() - STOPS + 2.0),
            Pos2::new(inner.right(), rect.bottom() - 8.0),
        );
        let hit = ui
            .interact(stop, ui.id().with("loom-stop-all-clips"), Sense::click())
            .on_hover_text(
                "Stop every agent of this multiverse, its hosts and queued work — asks first",
            );
        let p = ui.painter_at(rect);
        p.rect(
            stop,
            6.0,
            if hit.hovered() {
                ink.wash(State::Danger)
            } else {
                ink.chrome
            },
            Stroke::new(
                1.0,
                if hit.hovered() {
                    ink.danger
                } else {
                    ink.control()
                },
            ),
        );
        let square = Rect::from_center_size(
            Pos2::new(stop.left() + 18.0, stop.center().y),
            Vec2::splat(9.0),
        );
        p.rect_filled(
            square,
            1.5,
            if hit.hovered() { ink.danger } else { ink.ink },
        );
        p.text(
            Pos2::new(square.right() + 10.0, stop.center().y),
            Align2::LEFT_CENTER,
            "Stop all clips",
            kaos_system::ui::theme::medium(12.5),
            ink.ink,
        );
        if hit.clicked() {
            asks.push(Do::StopEverything);
        }
    }

    /// Do what the frame asked.
    fn loom_session_do(&mut self, asks: Vec<Do>) {
        for ask in asks {
            match ask {
                Do::Select { key, turn } => {
                    if let Key::Being(god, id) = &key {
                        self.loom.launcher.cursor = Some((god.clone(), *id));
                    }
                    if let Some(turn) = turn {
                        self.loom.arrange.clip = Some(turn);
                        self.loom.bottom = Bottom::Clip;
                    }
                    self.loom_select(key);
                }
                Do::Pick(key, modifiers) => self.loom_pick(key, modifiers),
                Do::Batch(verb) => {
                    let _ = self.loom_batch(verb);
                }
                Do::QueuePick(item, modifiers) => self.loom_queue_pick(item, modifiers),
                Do::Queue(act) => self.loom_queue_act(act),
                Do::DragStart(item) => {
                    if !self.loom.launcher.queue_picked.contains(&item) {
                        self.loom_queue_pick(item.clone(), egui::Modifiers::NONE);
                    }
                    self.loom.launcher.dragging = Some(item);
                }
                Do::Reorder { item, to } => {
                    self.loom.launcher.dragging = None;
                    self.loom.launcher.drop_at = None;
                    if to != item.2 {
                        self.loom_queue_move(&item, to);
                    }
                }
                Do::Launch {
                    launch: Launch::Charge,
                    god,
                    universe,
                    id,
                    name,
                    ..
                } => {
                    self.ask(Ask::Charge {
                        god,
                        being: id,
                        label: name,
                        universe,
                    });
                }
                Do::Launch {
                    root,
                    id,
                    name,
                    launch,
                    ..
                } => {
                    if let Some(action) = launch.action() {
                        self.order(
                            &root,
                            crate::god::Order::Agent {
                                id,
                                action: action.into(),
                            },
                        );
                        self.landed(launch.sent(&name));
                    }
                }
                Do::StopTrack { god, label } => self.ask(Ask::StopAll { god, label }),
                Do::StopEverything => {
                    let (multiverse, label) = (self.open.id.clone(), self.open.name.clone());
                    self.ask(Ask::StopMultiverse { multiverse, label });
                }
                Do::Scene(scene) => self.loom_launch_scene(&scene),
                Do::Mute(id) => self.loom_mute(&id),
                Do::Solo(id) => self.loom_solo(&id),
                Do::Arm(id) => self.loom_arm(&id),
                Do::Rituals => {
                    self.loom.browser = true;
                    self.loom.shelf = super::Shelf::Rituals;
                }
            }
        }
    }

    /// Launch a scene: plan the ritual in its own Aeon, and leave the plan
    /// waiting for consent, as the Rituals shelf's Plan does. A plan already
    /// waiting is never replaced: it may be Abraxas's.
    fn loom_launch_scene(&mut self, scene: &Scene) {
        if self.pending.is_some() {
            self.notice = Some("A plan already waits for your consent in Rites. Apply or dismiss it, then launch this scene.".into());
            self.loom.bottom = Bottom::Rites;
            return;
        }
        let source = match std::fs::read_to_string(&scene.path) {
            Ok(source) => source,
            Err(error) => {
                self.notice = Some(format!("Could not read the ritual {}: {error}", scene.name));
                return;
            }
        };
        // `plan` reads the universe it plans in from the focus; plan in the
        // scene's own Aeon, then put the focus back.
        let focus = std::mem::replace(&mut self.focus, scene.universe.clone());
        let planned = self.plan(&source, &format!("ritual:{}", scene.name));
        self.focus = focus;
        match planned {
            Ok(casting) if casting.rites.is_empty() => {
                self.landed(format!("The ritual {} fires no rites", scene.name));
            }
            Ok(casting) => {
                self.pending = Some(casting);
                self.remember_line(
                    false,
                    format!("Planned the ritual {}. Review the rites below.", scene.name),
                );
                self.loom.bottom = Bottom::Rites;
            }
            Err(error) => self.notice = Some(error),
        }
    }
}

/// One queued item laid out in a column's empty slots.
pub(super) struct QueueRow<'a> {
    pub(super) angel: &'a Angel,
    pub(super) index: usize,
    pub(super) text: &'a str,
    pub(super) total: usize,
}

/// The queued items an Archon's column shows under its Angels, Angel by
/// Angel in their order, at most [`QUEUE_SHOWN`] of each.
pub(super) fn queue_rows<'a>(archon: &'a Archon, queues: &'a Queues) -> Vec<QueueRow<'a>> {
    let mut rows = Vec::new();
    for angel in &archon.angels {
        let Some(items) = queues.items.get(&(archon.id.clone(), angel.id)) else {
            continue;
        };
        for (index, text) in items.iter().enumerate().take(QUEUE_SHOWN) {
            rows.push(QueueRow {
                angel,
                index,
                text,
                total: items.len(),
            });
        }
    }
    rows
}

/// A queued item: a dashed-edged card under its Angel — its place in the
/// queue, whose it is, and its first line. Picked items carry a tick.
fn paint_queued(
    p: &egui::Painter,
    r: Rect,
    row: &QueueRow,
    picked: bool,
    hovered: bool,
    frozen: bool,
    k: Ink,
) {
    let r = r.shrink2(Vec2::new(6.0, 3.0));
    let fill = if picked {
        k.wash(State::Info)
    } else if hovered {
        crate::theme::blend(k.chrome, k.fill, 0.55)
    } else {
        crate::theme::blend(k.ground, k.chrome, 0.6)
    };
    p.rect_filled(r, 4.0, fill);
    // Dashes along the edge: waiting, not yet a turn.
    let edge = if picked {
        k.focus()
    } else {
        crate::theme::blend(k.chrome, k.mid, 0.45)
    };
    p.add(egui::Shape::dashed_line(
        &[
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ],
        Stroke::new(1.0, edge),
        4.0,
        3.0,
    ));
    if frozen {
        super::tempo::hatch(
            p,
            r.shrink(1.0),
            crate::theme::blend(fill, k.focus(), 0.18),
            7.0,
        );
    }
    let mut left = r.left() + 8.0;
    if picked {
        let check = Rect::from_center_size(Pos2::new(left + 5.0, r.center().y), Vec2::splat(11.0));
        p.rect_filled(check, 2.5, k.focus());
        let c = check.center();
        p.line_segment(
            [c + Vec2::new(-3.0, 0.0), c + Vec2::new(-0.8, 2.6)],
            Stroke::new(1.5, k.on_accent()),
        );
        p.line_segment(
            [c + Vec2::new(-0.8, 2.6), c + Vec2::new(3.4, -2.6)],
            Stroke::new(1.5, k.on_accent()),
        );
        left += 16.0;
    }
    let place = p.text(
        Pos2::new(left, r.top() + 4.0),
        Align2::LEFT_TOP,
        format!("#{}", row.index + 1),
        FontId::monospace(10.0),
        k.mid,
    );
    let whose = if frozen {
        format!("{} · waits, frozen", row.angel.name)
    } else {
        row.angel.name.clone()
    };
    p.text(
        Pos2::new(place.right() + 6.0, r.top() + 4.0),
        Align2::LEFT_TOP,
        clip(&whose, 22),
        FontId::proportional(10.5),
        if frozen { k.focus() } else { k.faint },
    );
    let first = row
        .text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    let room = ((r.right() - 8.0 - left) / 5.8).max(4.0) as usize;
    p.text(
        Pos2::new(left, r.bottom() - 4.0),
        Align2::LEFT_BOTTOM,
        clip(first, room),
        FontId::proportional(11.0),
        k.ink,
    );
}

/// A picked body's mark: a filled tick with its corner at `at`, so a pick
/// never rests on colour alone.
fn paint_picked(p: &egui::Painter, at: Pos2, k: Ink) {
    let check = Rect::from_min_size(at, Vec2::splat(11.0));
    p.rect_filled(check, 2.5, k.focus());
    let c = check.center();
    p.line_segment(
        [c + Vec2::new(-3.0, 0.0), c + Vec2::new(-0.8, 2.6)],
        Stroke::new(1.5, k.on_accent()),
    );
    p.line_segment(
        [c + Vec2::new(-0.8, 2.6), c + Vec2::new(3.4, -2.6)],
        Stroke::new(1.5, k.on_accent()),
    );
}

impl Studio {
    /// A click on a queued item: alone, Ctrl to add or drop it, Shift for
    /// the run of its Angel's queue from the last picked item to it.
    fn loom_queue_pick(&mut self, item: Item, modifiers: egui::Modifiers) {
        let picked = &mut self.loom.launcher.queue_picked;
        if modifiers.command || modifiers.ctrl {
            if !picked.remove(&item) {
                picked.insert(item);
            }
        } else if modifiers.shift {
            let from = picked
                .iter()
                .filter(|(g, b, _)| *g == item.0 && *b == item.1)
                .map(|(.., i)| *i)
                .max()
                .unwrap_or(item.2);
            let (a, b) = (from.min(item.2), from.max(item.2));
            for index in a..=b {
                picked.insert((item.0.clone(), item.1, index));
            }
        } else {
            picked.clear();
            picked.insert(item);
        }
    }

    /// The picked items, Angel by Angel: (Archon, Aeon, Angel, the highest
    /// picked place, how many it has queued).
    fn loom_queue_groups(&self) -> Vec<(String, String, u64, usize, usize)> {
        let mut groups: Vec<(String, String, u64, usize, usize)> = Vec::new();
        for (god, being, index) in &self.loom.launcher.queue_picked {
            let Some(archon) = self.loom.model.archon(god) else {
                continue;
            };
            let total = self
                .loom
                .launcher
                .queues
                .items
                .get(&(god.clone(), *being))
                .map_or(0, Vec::len);
            match groups.iter_mut().find(|g| g.0 == *god && g.2 == *being) {
                Some(group) => group.3 = group.3.max(*index),
                None => groups.push((god.clone(), archon.universe.clone(), *being, *index, total)),
            }
        }
        groups
    }

    /// Push, keep or retire the picked items: through the batch card, which
    /// asks first for what drops or retires work.
    fn loom_queue_act(&mut self, act: QueueAct) {
        use super::control::{Built, Input};
        let groups = self.loom_queue_groups();
        if groups.is_empty() {
            self.notice = Some("Pick a queued item first".into());
            return;
        }
        let name = |s: &Self, god: &str, being: u64| {
            s.loom
                .model
                .archon(god)
                .and_then(|a| a.angels.iter().find(|x| x.id == being))
                .map_or_else(|| format!("{god}/{being}"), |a| a.name.clone())
        };
        let mut built = Built::default();
        let label = match act {
            QueueAct::Push => {
                for (god, universe, being, last, _) in &groups {
                    built.rites.push((
                        universe.clone(),
                        kaos_universe::rite::Rite::PushQueue {
                            god: god.clone(),
                            beings: vec![being.to_string()],
                            count: Some(last + 1),
                        },
                    ));
                }
                let n: usize = groups.iter().map(|g| g.3 + 1).sum();
                format!(
                    "Push {} together into the next turn",
                    counted(n, "queued item", "queued items")
                )
            }
            QueueAct::Keep => {
                for (god, universe, being, last, total) in &groups {
                    if last + 1 >= *total {
                        built.refused.push((
                            name(self, god, *being),
                            "nothing follows its last picked item".into(),
                        ));
                        continue;
                    }
                    built.rites.push((
                        universe.clone(),
                        kaos_universe::rite::Rite::DropQueue {
                            god: god.clone(),
                            beings: vec![being.to_string()],
                            keep: kaos_universe::task_queue::Keep::First(last + 1),
                        },
                    ));
                }
                let dropped: usize = groups.iter().map(|g| g.4.saturating_sub(g.3 + 1)).sum();
                format!(
                    "Keep the first queued items, drop {}",
                    counted(dropped, "item", "items")
                )
            }
            QueueAct::Retire => {
                let mut by_god: Vec<(String, String, Vec<String>)> = Vec::new();
                for (god, universe, being, ..) in &groups {
                    match by_god.iter_mut().find(|g| g.0 == *god) {
                        Some(g) => g.2.push(being.to_string()),
                        None => {
                            by_god.push((god.clone(), universe.clone(), vec![being.to_string()]))
                        }
                    }
                }
                for (god, universe, beings) in by_god {
                    built.rites.push((
                        universe,
                        kaos_universe::rite::Rite::RetireQueue {
                            god,
                            beings,
                            needle: None,
                            keep: 0,
                        },
                    ));
                }
                "Retire matching queued work".to_string()
            }
        };
        if built.rites.is_empty() {
            self.notice = Some(built.refused.first().map_or_else(
                || "Nothing to do".to_string(),
                |(what, why)| format!("{what}: {why}"),
            ));
            return;
        }
        let first = self
            .loom
            .launcher
            .queue_picked
            .iter()
            .next()
            .and_then(|(g, b, i)| {
                self.loom
                    .launcher
                    .queues
                    .items
                    .get(&(g.clone(), *b))
                    .and_then(|q| q.get(*i))
            })
            .map(|text| {
                text.split_whitespace()
                    .take(3)
                    .collect::<Vec<_>>()
                    .join(" ")
            });
        self.loom_ask_batch(
            label,
            built,
            if act == QueueAct::Retire {
                Input::Needle
            } else {
                Input::Nothing
            },
        );
        if act == QueueAct::Retire {
            self.name = first.unwrap_or_default();
        }
        if act == QueueAct::Push {
            self.loom.launcher.queue_picked.clear();
        }
    }

    /// Move a queued item to `to` in its Angel's queue: the whole queue is
    /// remade in the new order. Kept here at once, so the slot does not jump
    /// back before the next read.
    fn loom_queue_move(&mut self, item: &Item, to: usize) {
        let (god, being, from) = item.clone();
        let Some(universe) = self.loom.model.archon(&god).map(|a| a.universe.clone()) else {
            return;
        };
        let Some(queue) = self
            .loom
            .launcher
            .queues
            .items
            .get_mut(&(god.clone(), being))
        else {
            return;
        };
        if from >= queue.len() {
            return;
        }
        let moved = queue.remove(from);
        let to = to.min(queue.len());
        queue.insert(to, moved);
        let items = queue.clone();
        self.loom.launcher.queue_picked.clear();
        self.loom
            .launcher
            .queue_picked
            .insert((god.clone(), being, to));
        let built = super::control::Built {
            rites: vec![(
                universe,
                kaos_universe::rite::Rite::RemakeQueue {
                    god,
                    beings: vec![being.to_string()],
                    items,
                },
            )],
            ..Default::default()
        };
        self.loom_ask_batch(
            format!("Move queued item {} to {}", from + 1, to + 1),
            built,
            super::control::Input::Nothing,
        );
    }
}

/// The launch button's place in a slot.
fn launch_rect(slot: Rect) -> Rect {
    Rect::from_center_size(
        Pos2::new(slot.left() + 19.0, slot.center().y),
        Vec2::splat(22.0),
    )
}

fn triangle(p: &egui::Painter, c: Pos2, r: f32, colour: Color32) {
    p.add(egui::Shape::convex_polygon(
        vec![
            c + Vec2::new(-r * 0.75, -r),
            c + Vec2::new(r * 1.05, 0.0),
            c + Vec2::new(-r * 0.75, r),
        ],
        colour,
        Stroke::NONE,
    ));
}

/// The launch button: its glyph says what it does, so state never rests on
/// colour alone — ▶ again, ■ stop, ▷ charge.
fn paint_launch(
    p: &egui::Painter,
    r: Rect,
    launch: Launch,
    tone: Tone,
    hovered: bool,
    k: Ink,
    pulse: f32,
) {
    let c = r.center();
    let live = tone == Tone::Live;
    let (fill, edge, glyph) = if live {
        (
            if hovered { k.accent_hover() } else { k.accent },
            k.accent,
            k.on_accent(),
        )
    } else if hovered {
        (k.ink, k.ink, k.chrome)
    } else {
        (k.chrome, k.control(), k.ink)
    };
    if live && pulse > 0.0 {
        p.circle_filled(
            c,
            11.0 + 3.0 * pulse,
            crate::theme::blend(k.chrome, k.accent, 0.22 * (1.0 - pulse)),
        );
    }
    p.circle(c, 10.5, fill, Stroke::new(1.0, edge));
    match launch {
        Launch::Stop => {
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(7.5)), 1.0, glyph);
        }
        Launch::Pause => {
            for dx in [-2.2, 2.2] {
                p.rect_filled(
                    Rect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(2.4, 8.0)),
                    0.5,
                    glyph,
                );
            }
        }
        Launch::Retry | Launch::Resume => triangle(p, c + Vec2::new(0.6, 0.0), 4.4, glyph),
        Launch::Charge => {
            let r = 4.4;
            let c = c + Vec2::new(0.6, 0.0);
            p.add(egui::Shape::closed_line(
                vec![
                    c + Vec2::new(-r * 0.75, -r),
                    c + Vec2::new(r * 1.05, 0.0),
                    c + Vec2::new(-r * 0.75, r),
                ],
                Stroke::new(1.3, glyph),
            ));
        }
    }
}

/// One slot: a card in its tone, its Angel's cell and name, its state word,
/// and a second line of what its last turn did. A live slot sweeps.
#[allow(clippy::too_many_arguments)]
fn paint_slot(
    p: &egui::Painter,
    r: Rect,
    angel: &Angel,
    slot: &Slot,
    chosen: bool,
    hovered: bool,
    k: Ink,
    pulse: f32,
    time: f64,
) {
    let tone = slot.tone.colour(k);
    let wash = match slot.tone {
        Tone::Live => 0.16,
        Tone::Idle => 0.0,
        _ => 0.08,
    };
    let base = if hovered {
        crate::theme::blend(k.chrome, k.fill, 0.55)
    } else {
        k.chrome
    };
    let fill = crate::theme::blend(base, tone, wash);
    let edge = if slot.tone == Tone::Idle {
        k.rule
    } else {
        crate::theme::blend(k.chrome, tone, 0.45)
    };
    p.rect(r, 5.0, fill, Stroke::new(1.0, edge));
    // The tone along the left edge.
    if slot.tone != Tone::Idle {
        p.rect_filled(
            Rect::from_min_size(
                r.left_top() + Vec2::new(0.0, 0.0),
                Vec2::new(3.0, r.height()),
            ),
            egui::Rounding {
                nw: 5.0,
                sw: 5.0,
                ne: 0.0,
                se: 0.0,
            },
            tone,
        );
    }
    let text_left = r.left() + 38.0;
    let top = r.top() + 7.0;
    // The state word at the right, in the tone, with a shape for it.
    let word = p.layout_no_wrap(
        slot.word.clone(),
        FontId::proportional(10.5),
        tone_text(slot.tone, k),
    );
    let word_pos = Pos2::new(r.right() - 8.0 - word.size().x, top + 1.0);
    let cell = Rect::from_center_size(Pos2::new(word_pos.x - 12.0, top + 7.5), Vec2::splat(8.0));
    paint_cell(
        p,
        cell,
        angel,
        k,
        if angel.cell == Cell::Working {
            pulse
        } else {
            0.0
        },
    );
    p.galley(word_pos, word, k.ink);
    let room = ((cell.left() - 6.0 - text_left) / 6.6).max(3.0) as usize;
    p.text(
        Pos2::new(text_left, top),
        Align2::LEFT_TOP,
        clip(&angel.name, room),
        kaos_system::ui::theme::medium(12.5),
        k.ink,
    );
    let detail_room = ((r.right() - 8.0 - text_left) / 5.7).max(4.0) as usize;
    p.text(
        Pos2::new(text_left, top + 17.0),
        Align2::LEFT_TOP,
        clip(&slot.detail, detail_room),
        FontId::proportional(11.0),
        if slot.tone == Tone::Idle {
            k.faint
        } else {
            k.mid
        },
    );
    if slot.tone == Tone::Live {
        // Progress with no known end: a sweep along the foot.
        let track = Rect::from_min_max(
            Pos2::new(text_left, r.bottom() - 4.0),
            Pos2::new(r.right() - 8.0, r.bottom() - 2.0),
        );
        p.rect_filled(track, 1.0, crate::theme::blend(k.chrome, k.accent, 0.18));
        let phase = (time % 2.4 / 2.4) as f32;
        let w = track.width() * 0.28;
        let x = track.left() - w + (track.width() + w) * phase;
        let bar = Rect::from_min_max(
            Pos2::new(x.max(track.left()), track.top()),
            Pos2::new((x + w).min(track.right()), track.bottom()),
        );
        if bar.width() > 0.0 {
            p.rect_filled(bar, 1.0, k.accent);
        }
    }
    if chosen {
        p.rect_stroke(r.expand(1.0), 6.0, Stroke::new(1.6, k.focus()));
    }
}

/// A state word's colour: the tone, but readable as text on paper.
fn tone_text(tone: Tone, k: Ink) -> Color32 {
    match tone {
        Tone::Idle => k.faint,
        tone => tone.colour(k),
    }
}

/// Everything a slot's hover should say.
fn slot_tip(angel: &Angel, slot: &Slot, last: Option<&Clip>) -> String {
    let mut lines = vec![super::angel_tip(angel)];
    if let Some(since) = slot.since {
        lines.push(format!(
            "Live since {}",
            crate::timestamp::millis(since)
                .get(11..19)
                .unwrap_or_default()
        ));
    }
    if let Some(turn) = last {
        let text = turn
            .closed
            .as_ref()
            .or(turn.opened.as_ref())
            .map(|f| f.text.trim().to_string())
            .unwrap_or_default();
        lines.push(format!("Last turn: {} · {}", slot.word, slot.detail));
        if !text.is_empty() {
            lines.push(clip(&text, 200));
        }
    }
    lines.join("\n")
}

/// The track stop: a square, louder when there is something to stop.
fn paint_track_stop(p: &egui::Painter, r: Rect, moving: usize, hovered: bool, k: Ink) {
    let fill = if hovered {
        k.wash(State::Danger)
    } else {
        k.chrome
    };
    p.rect(
        r,
        5.0,
        fill,
        Stroke::new(1.0, if hovered { k.danger } else { k.rule }),
    );
    let square = Rect::from_center_size(Pos2::new(r.left() + 16.0, r.center().y), Vec2::splat(9.0));
    p.rect_filled(
        square,
        1.5,
        if hovered {
            k.danger
        } else if moving > 0 {
            k.ink
        } else {
            k.control()
        },
    );
    let text = if moving > 0 {
        format!("Stop · {moving} moving")
    } else {
        "Stop track".to_string()
    };
    p.text(
        Pos2::new(square.right() + 9.0, r.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(11.5),
        if moving > 0 { k.ink } else { k.mid },
    );
}

/// One Archon's header: a strip top, as the mixer's.
#[allow(clippy::too_many_arguments)]
fn track_head(
    ui: &mut egui::Ui,
    p: &egui::Painter,
    rect: Rect,
    archon: &Archon,
    chosen: bool,
    soloed: bool,
    k: Ink,
    asks: &mut Vec<Do>,
    studio: &Studio,
) {
    let counts = archon.counts();
    let working = counts.of(Cell::Working);
    p.rect(
        rect,
        6.0,
        k.chrome,
        Stroke::new(
            if chosen { 1.6 } else { 1.0 },
            if chosen { k.focus() } else { k.rule },
        ),
    );
    let strip = if counts.of(Cell::Failed) > 0 {
        k.danger
    } else if working > 0 {
        k.accent
    } else if archon.held || counts.of(Cell::Held) > 0 {
        k.warning()
    } else {
        crate::theme::blend(k.chrome, k.mid, 0.4)
    };
    p.rect_filled(
        Rect::from_min_size(
            rect.left_top() + Vec2::new(8.0, 0.0),
            Vec2::new(rect.width() - 16.0, 3.0),
        ),
        1.0,
        strip,
    );
    let left = rect.left() + 10.0;
    let head = ui.interact(
        Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), rect.top() + 46.0)),
        ui.id().with(("loom-session-track", &archon.id)),
        Sense::click(),
    );
    let lead = archon.angels.iter().find(|a| a.manager);
    let head = head.on_hover_text(format!(
        "{}\n{} · {} tokens{}",
        archon.name,
        counted(archon.angels.len(), "Angel", "Angels"),
        spent(archon.spend),
        lead.map_or(String::new(), |lead| format!("\nLed by {}", lead.name))
    ));
    let modifiers = ui.input(|i| i.modifiers);
    if head.clicked() && (modifiers.command || modifiers.ctrl || modifiers.shift) {
        asks.push(Do::Pick(archon.key.clone(), modifiers));
    } else if head.clicked() {
        asks.push(Do::Select {
            key: archon.key.clone(),
            turn: None,
        });
    }
    if studio.loom.picked.contains(&archon.key) {
        head.context_menu(|ui| {
            if let Some(verb) = super::control::batch_items(ui, studio) {
                asks.push(Do::Batch(verb));
            }
        });
    }
    p.text(
        Pos2::new(left, rect.top() + 11.0),
        Align2::LEFT_TOP,
        clip(&archon.name, 20),
        kaos_system::ui::theme::semibold(13.0),
        k.ink,
    );
    let state = if working > 0 {
        format!("{working} at work")
    } else if counts.of(Cell::Failed) > 0 {
        format!("{} failed", counts.of(Cell::Failed))
    } else if archon.held {
        "muted · holding work".to_string()
    } else {
        "resting".to_string()
    };
    p.text(
        Pos2::new(left, rect.top() + 30.0),
        Align2::LEFT_TOP,
        format!(
            "{} · {state}",
            counted(archon.angels.len(), "Angel", "Angels")
        ),
        FontId::proportional(11.0),
        if working > 0 { k.ink } else { k.mid },
    );
    state_bar(
        p,
        Rect::from_min_size(
            Pos2::new(left, rect.top() + 49.0),
            Vec2::new(rect.width() - 20.0, 4.0),
        ),
        counts,
        k,
    );
    // M · S · A along the foot.
    let y = rect.bottom() - 25.0;
    let w = 26.0;
    let m = Rect::from_min_size(Pos2::new(left, y), Vec2::new(w, 18.0));
    let s = m.translate(Vec2::new(w + 4.0, 0.0));
    let a = s.translate(Vec2::new(w + 4.0, 0.0));
    if toggle(
        ui,
        k,
        m,
        ui.id().with(("loom-session-m", &archon.id)),
        "M",
        archon.held,
        k.warning(),
        "Mute: hold this Archon's new work",
    ) {
        asks.push(Do::Mute(archon.id.clone()));
    }
    if toggle(
        ui,
        k,
        s,
        ui.id().with(("loom-session-s", &archon.id)),
        "S",
        soloed,
        k.focus(),
        "Solo: show only soloed columns — nothing else stops",
    ) {
        asks.push(Do::Solo(archon.id.clone()));
    }
    if toggle(
        ui,
        k,
        a,
        ui.id().with(("loom-session-a", &archon.id)),
        "A",
        archon.auto,
        k.accent,
        "Arm: Auto — the Archon coordinates without asking",
    ) {
        asks.push(Do::Arm(archon.id.clone()));
    }
    p.text(
        Pos2::new(rect.right() - 10.0, y + 9.0),
        Align2::RIGHT_CENTER,
        format!("{} tok", spent(archon.spend)),
        FontId::monospace(10.0),
        k.faint,
    );
}

/// A small toggle: a letter in a square, lit when on.
#[allow(clippy::too_many_arguments)]
fn toggle(
    ui: &mut egui::Ui,
    k: Ink,
    rect: Rect,
    id: egui::Id,
    letter: &str,
    on: bool,
    lit: Color32,
    tip: &str,
) -> bool {
    let response = ui.interact(rect, id, Sense::click()).on_hover_text(tip);
    let fill = if on {
        lit
    } else if response.hovered() {
        crate::theme::blend(k.chrome, k.fill, 0.9)
    } else {
        k.chrome
    };
    ui.painter().rect(
        rect,
        3.0,
        fill,
        Stroke::new(1.0, if on { lit } else { k.control() }),
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        FontId::monospace(10.5),
        if on { k.on_accent() } else { k.mid },
    );
    response.clicked()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use kaos_core::tokens::Usage;
    use kaos_universe::chronicle::Fact;

    /// Queued work on two of Origin's first Archon's Angels, the second of
    /// them frozen twenty minutes ago — over the time fixture.
    pub(crate) fn pin_queues(studio: &mut Studio) {
        let now = now_ms() / 60_000 * 60_000;
        let mut time = crate::multiverse::loom::atlas::tests::fixture_time(now);
        time.alter(
            &kaos_universe::time::chain(
                Some("origin"),
                Some("origin-0"),
                &["Lead".into(), "Angel 1".into()],
            ),
            &kaos_universe::time::Change::Freeze,
            now - 20 * 60_000,
        );
        crate::multiverse::loom::atlas::tests::pin_atlas(studio, time);
        let items = |texts: &[&str]| texts.iter().map(|t| (*t).to_string()).collect::<Vec<_>>();
        studio.loom.launcher.queues.pin(
            [
                (
                    ("origin-0".to_string(), 10),
                    items(&[
                        "Re-run the settlement diff for March",
                        "Post the diff to #finance",
                        "Archive the March statements",
                    ]),
                ),
                (
                    ("origin-0".to_string(), 11),
                    items(&["Draft the reply to the auditor", "Attach the signed ledger"]),
                ),
                (
                    ("origin-2".to_string(), 1),
                    items(&["Hand the backtest summary to the Ledger lead"]),
                ),
            ]
            .into_iter()
            .collect(),
        );
    }

    /// What `loom_shots` does for this file's case.
    pub(crate) fn shot(studio: &mut Studio, name: &str, n: usize) {
        match (name, n) {
            ("session-queue", 0) => {
                pin_queues(studio);
                studio.loom.shell.abraxas = false;
            }
            ("session-queue", 21) => {
                studio.loom_select(Key::Being("origin-0".into(), 10));
                studio.loom_queue_pick(("origin-0".into(), 10, 0), egui::Modifiers::NONE);
                studio.loom_queue_pick(("origin-0".into(), 10, 1), egui::Modifiers::SHIFT);
                studio.loom.picked = [
                    Key::God("origin-1".into()),
                    Key::Being("origin-0".into(), 11),
                ]
                .into_iter()
                .collect();
            }
            _ => {}
        }
    }

    #[test]
    fn queued_items_push_keep_retire_and_reorder_through_their_rites() {
        use crate::multiverse::Request;
        use kaos_universe::rite::Rite;
        let (mut studio, store) = super::super::control::tests::peopled("queue");
        pin_queues(&mut studio);
        let archon = studio.loom.model.archon("origin-0").unwrap();
        assert_eq!(
            queue_rows(archon, &studio.loom.launcher.queues).len(),
            5,
            "three of Angel 0's, two of Angel 1's"
        );
        let cast = |studio: &Studio| -> Vec<Rite> {
            studio
                .requests
                .iter()
                .filter_map(|r| match r {
                    Request::Cast(c, _) => Some(c.rites.clone()),
                    _ => None,
                })
                .flatten()
                .collect()
        };
        // Push the first two of Angel 0's together: at once.
        studio.loom_queue_pick(("origin-0".into(), 10, 0), egui::Modifiers::NONE);
        studio.loom_queue_pick(("origin-0".into(), 10, 1), egui::Modifiers::SHIFT);
        studio.loom_queue_act(QueueAct::Push);
        assert_eq!(
            cast(&studio),
            vec![Rite::PushQueue {
                god: "origin-0".into(),
                beings: vec!["10".into()],
                count: Some(2)
            }]
        );
        assert!(studio.ask.is_none());
        // Keep the first two: asks, and drops one.
        studio.requests.clear();
        studio.loom_queue_pick(("origin-0".into(), 10, 1), egui::Modifiers::NONE);
        studio.loom_queue_act(QueueAct::Keep);
        assert!(cast(&studio).is_empty());
        let Some(crate::multiverse::Ask::Batch { rites, cover, .. }) = studio.ask.clone() else {
            panic!("{:?}", studio.ask)
        };
        assert_eq!(cover, super::super::control::Cover::Confirm);
        assert_eq!(
            rites[0].1,
            Rite::DropQueue {
                god: "origin-0".into(),
                beings: vec!["10".into()],
                keep: kaos_universe::task_queue::Keep::First(2)
            }
        );
        // Keeping the last item drops nothing, and says so.
        studio.ask = None;
        studio.loom_queue_pick(("origin-0".into(), 11, 1), egui::Modifiers::NONE);
        studio.loom_queue_act(QueueAct::Keep);
        assert!(studio.ask.is_none());
        assert!(
            studio
                .notice
                .as_deref()
                .is_some_and(|n| n.contains("nothing follows")),
            "{:?}",
            studio.notice
        );
        // Retire matching: asks for the words, offered from the item.
        studio.loom_queue_pick(("origin-0".into(), 11, 0), egui::Modifiers::NONE);
        studio.loom_queue_act(QueueAct::Retire);
        let ask = studio.ask.clone().unwrap();
        assert!(matches!(
            &ask,
            crate::multiverse::Ask::Batch {
                input: super::super::control::Input::Needle,
                ..
            }
        ));
        assert_eq!(studio.name, "Draft the reply");
        studio.loom_batch_apply(ask, "auditor", "");
        assert_eq!(
            cast(&studio),
            vec![Rite::RetireQueue {
                god: "origin-0".into(),
                beings: vec!["11".into()],
                needle: Some("auditor".into()),
                keep: 0
            }]
        );
        // Drag the third of Angel 0's to the top: the queue is remade.
        studio.requests.clear();
        studio.ask = None;
        studio.loom_queue_move(&("origin-0".into(), 10, 2), 0);
        assert_eq!(
            cast(&studio),
            vec![Rite::RemakeQueue {
                god: "origin-0".into(),
                beings: vec!["10".into()],
                items: vec![
                    "Archive the March statements".into(),
                    "Re-run the settlement diff for March".into(),
                    "Post the diff to #finance".into()
                ],
            }]
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    fn angel(cell: Cell, status: &str, task: &str) -> Angel {
        Angel {
            key: Key::Being("g".into(), 3),
            id: 3,
            name: "Scribe".into(),
            task: task.into(),
            model: String::new(),
            status: status.into(),
            cell,
            manager: false,
            boss: None,
            program: false,
            permanent: false,
            queued: 0,
            spend: Usage::default(),
        }
    }

    fn turn(start: u64, end: Option<u64>, outcome: Outcome) -> Clip {
        let fact = |at: u64, verb: &str| Fact {
            at,
            universe: "u".into(),
            god: "g".into(),
            subject: "3".into(),
            verb: verb.into(),
            object: String::new(),
            weight: 1,
            text: String::new(),
        };
        Clip {
            key: ClipKey {
                god: "g".into(),
                being: Some(3),
                start,
            },
            aeon: "u".into(),
            end,
            outcome,
            opened: Some(fact(start, "dispatched")),
            closed: end.map(|at| {
                fact(
                    at,
                    if outcome == Outcome::Failed {
                        "failed"
                    } else {
                        "answered"
                    },
                )
            }),
        }
    }

    const NOW: u64 = 10_000_000;

    #[test]
    fn a_working_angel_offers_stop_and_never_retry() {
        let live = turn(NOW - 90_000, None, Outcome::Open);
        let slot = slot_of(&angel(Cell::Working, "running", "Draft"), Some(&live), NOW);
        assert_eq!(slot.tone, Tone::Live);
        assert_eq!(slot.primary(), Some(Launch::Stop));
        assert!(
            !slot.offers.contains(&Launch::Retry),
            "retry refuses a turn in flight"
        );
        assert_eq!(slot.since, Some(NOW - 90_000));
        assert_eq!(slot.detail, "running 1m 30s");
    }

    #[test]
    fn a_resting_angel_launches_its_last_assignment_again() {
        let done = turn(NOW - 600_000, Some(NOW - 240_000), Outcome::Done);
        let slot = slot_of(&angel(Cell::Idle, "idle", "Draft"), Some(&done), NOW);
        assert_eq!(slot.tone, Tone::Done);
        assert_eq!(slot.primary(), Some(Launch::Retry));
        assert_eq!(slot.word, "answered");
        assert_eq!(slot.detail, "4m ago · took 6m 0s");
        assert_eq!(slot.turn, Some(done.key.clone()));
        let failed = turn(NOW - 600_000, Some(NOW - 60_000), Outcome::Failed);
        let slot = slot_of(&angel(Cell::Idle, "idle", ""), Some(&failed), NOW);
        assert_eq!(
            (slot.tone, slot.word.as_str()),
            (Tone::Failed, "last failed")
        );
        assert_eq!(slot.primary(), Some(Launch::Retry));
    }

    #[test]
    fn an_angel_that_never_ran_is_only_charged() {
        let slot = slot_of(&angel(Cell::Idle, "idle", ""), None, NOW);
        assert_eq!(slot.tone, Tone::Idle);
        assert_eq!(
            slot.offers,
            vec![Launch::Charge],
            "retry refuses a being with no previous turn"
        );
        assert_eq!(slot.detail, "no turn yet");
        // An assignment it was summoned with is a turn to launch again.
        let slot = slot_of(
            &angel(Cell::Idle, "idle", "Triage the inbox\nthen report"),
            None,
            NOW,
        );
        assert_eq!(slot.primary(), Some(Launch::Retry));
        assert_eq!(slot.detail, "Triage the inbox");
    }

    #[test]
    fn held_angels_resume_or_launch_again() {
        let paused = slot_of(&angel(Cell::Held, "paused", "Draft"), None, NOW);
        assert_eq!(paused.word, "paused");
        assert_eq!(paused.primary(), Some(Launch::Resume));
        assert!(
            !paused.offers.contains(&Launch::Retry),
            "a paused turn may still be in flight"
        );
        let stopped = slot_of(&angel(Cell::Held, "stopped", "Draft"), None, NOW);
        assert_eq!(stopped.primary(), Some(Launch::Retry));
        assert!(stopped.offers.contains(&Launch::Resume));
        let queued = slot_of(&angel(Cell::Waiting, "queued", "Draft"), None, NOW);
        assert_eq!(queued.tone, Tone::Queued);
        assert_eq!(
            queued.offers,
            vec![Launch::Stop, Launch::Pause, Launch::Charge]
        );
    }

    #[test]
    fn every_launch_but_charge_is_a_workspace_order() {
        for launch in [Launch::Retry, Launch::Stop, Launch::Pause, Launch::Resume] {
            let action = launch.action().unwrap();
            assert!(["retry", "stop", "pause", "resume"].contains(&action));
        }
        assert_eq!(Launch::Charge.action(), None);
    }

    #[test]
    fn the_newest_turn_is_the_slot_s() {
        let mut session = Session::default();
        session.clips = vec![
            turn(100, Some(200), Outcome::Done),
            turn(500, None, Outcome::Open),
            turn(300, Some(400), Outcome::Failed),
        ];
        let last = last_turns(&session);
        assert_eq!(last[&("g", 3)].start(), 500);
    }

    #[test]
    fn the_cursor_steps_across_and_down() {
        let grid = vec![vec![1, 2, 3], vec![], vec![7]];
        assert_eq!(
            step(&grid, None, 0, 1),
            Some((0, 0)),
            "the first arrow lands on the first slot"
        );
        assert_eq!(
            step(&grid, Some((0, 2)), 1, 0),
            Some((2, 0)),
            "empty columns are skipped, the row clamps"
        );
        assert_eq!(
            step(&grid, Some((2, 0)), 1, 0),
            Some((2, 0)),
            "the right edge holds"
        );
        assert_eq!(
            step(&grid, Some((0, 2)), 0, 1),
            Some((0, 2)),
            "the foot holds"
        );
        assert_eq!(step(&grid, Some((0, 1)), 0, -1), Some((0, 0)));
        assert_eq!(step(&[vec![], vec![]], None, 1, 0), None);
    }

    #[test]
    fn a_ritual_reads_as_its_comment_or_its_rites() {
        assert_eq!(
            about("; Open the books for the quarter.\n((# pleroma/core) (decree \"x\"))"),
            "Open the books for the quarter."
        );
        assert_eq!(
            about("((# pleroma/hierarchies)\n (pantheon \"Ledger\" \"Make (billing) trustworthy.\")\n (set-watch (emanate \"W\" \"k\") \"600\" \"c\"))"),
            "pantheon · set-watch"
        );
        assert_eq!(
            about(
                "(# pleroma/core)\n(decree \"a\")\n(= court (crew \"x\"))\n(place court \"lab\")"
            ),
            "decree · place"
        );
        assert_eq!(about(""), "no rites");
        assert_eq!(about("((a) (b) (c) (d) (e))"), "a · b · c · +2 more");
    }

    #[test]
    fn scenes_list_every_aeon_s_rituals() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-loom-scenes-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let origin = Universe {
            id: "origin".into(),
            name: "Origin".into(),
            root: dir.join("origin"),
        };
        let ledger = Universe {
            id: "ledger".into(),
            name: "Ledger".into(),
            root: dir.join("ledger"),
        };
        std::fs::create_dir_all(origin.rituals_dir()).unwrap();
        std::fs::create_dir_all(ledger.rituals_dir()).unwrap();
        std::fs::write(
            origin.rituals_dir().join("nightly.rebis"),
            "; The nightly digest.\n((decree \"x\"))",
        )
        .unwrap();
        std::fs::write(
            origin.rituals_dir().join("audit.rebis"),
            "((pantheon \"Audit\" \"y\"))",
        )
        .unwrap();
        std::fs::write(origin.rituals_dir().join("notes.txt"), "not a ritual").unwrap();
        std::fs::write(ledger.rituals_dir().join("close.rebis"), "(decree \"z\")").unwrap();
        let listed = scenes(&[&origin, &ledger]);
        let names: Vec<(&str, &str, &str)> = listed
            .iter()
            .map(|s| (s.name.as_str(), s.universe.as_str(), s.about.as_str()))
            .collect();
        assert_eq!(
            names,
            vec![
                ("audit", "origin", "pantheon"),
                ("nightly", "origin", "The nightly digest."),
                ("close", "ledger", "decree")
            ]
        );
        assert_eq!(listed[2].aeon, "Ledger");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The Session view with scenes on disk and a live slot under the cursor,
    /// in both themes, rendered when KAOS_SKY_SHOTS names a directory.
    #[test]
    fn session_shots() {
        use crate::multiverse::{shot, Studio};
        use egui::RawInput;
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for light in [false, true] {
            let store = std::env::temp_dir().join(format!(
                "kaos-loom-session-shot-{}-{}",
                std::process::id(),
                now_ms()
            ));
            std::fs::create_dir_all(&store).unwrap();
            for (aeon, name, source) in [
                ("origin", "nightly-digest", "; Gather the day's answers into one digest for the morning.\n((decree \"digest\"))"),
                ("origin", "steward", "((# pleroma/emanation) (seeded-aeon))"),
                ("kenoma", "triage-crew", "((# pleroma/hierarchies)\n (= court (crew \"Triage\" \"Route reports\"))\n (place court \"inbox\")\n (set-watch (emanate \"Warden\" \"Keep it green.\") \"600\" \"Check.\"))"),
                ("ledger", "quarter-close", "; Close the books: reconcile, then report to the lead.\n((pantheon \"Close\" \"Close the quarter.\"))"),
            ] {
                let rituals = store.join(aeon).join("rituals");
                std::fs::create_dir_all(&rituals).unwrap();
                std::fs::write(rituals.join(format!("{name}.rebis")), source).unwrap();
            }
            let mut studio = Studio::open_in(store.clone());
            let ink = Ink::in_mode(light);
            let ctx = crate::test_context();
            crate::theme::install_theme(&ctx, ink);
            crate::theme::install_fonts(&ctx);
            let mut atlas = shot::Atlas::default();
            studio.loom.page = super::super::Page::Session;
            studio.loom.bottom = Bottom::Clip;
            for n in 0..40 {
                super::super::tests::populate(&mut studio, &store);
                if n == 20 {
                    let key = Key::Being("kenoma-0".into(), 90);
                    let turn = last_turns(&studio.loom.session)
                        .get(&("kenoma-0", 90))
                        .map(|c| c.key.clone());
                    studio.loom.arrange.clip = turn;
                    studio.loom_select(key);
                }
                let output = ctx.run(
                    RawInput {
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
                if n == 39 {
                    shot::rasterise(&ctx, output, ink, &atlas)
                        .save_png(dir.join(format!(
                            "loom-session-scenes-{}.png",
                            if light { "light" } else { "dark" }
                        )))
                        .unwrap();
                }
            }
            drop(studio);
            let _ = std::fs::remove_dir_all(store);
        }
    }

    #[test]
    fn lengths_read_briefly() {
        assert_eq!(length(42_000), "42s");
        assert_eq!(length(252_000), "4m 12s");
        assert_eq!(length(38 * 60_000), "38m");
        assert_eq!(length(80 * 60_000), "1h 20m");
    }
}
