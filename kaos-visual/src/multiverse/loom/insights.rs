//! Insights and the host log: how the Pleroma is performing, and what its
//! background host is doing right now.
//!
//! *Insights* reads the turns the arrangement paired out of the chronicle and
//! measures them — over the time selection if there is one, else the stretch
//! in view, and over the selected Archon unless the reader asks for the whole
//! Pleroma. Every figure is counted from those turns, the chronicle's facts or
//! the households themselves; where a figure has nothing under it the panel
//! says so instead of drawing a zero that means "unknown". The work is done
//! once per change — new facts, a new model, a moved scope — and kept.
//!
//! *Log* is a live tail of the host's dispatch log, the one file where every
//! take, answer, failure and skip of a background pass is written. A thread
//! reads only what was appended since it last looked (and starts again when
//! the file is cut short or replaced), so a log of any size costs the window
//! nothing but the lines it shows.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use kaos_core::tokens::Usage;
use kaos_universe::chronicle::Fact;
use kaos_universe::simulation::Key;

use super::arrange::{Clip, Outcome, MINUTE};
use super::{clip, counted, now_ms, Cell, Model};
use crate::multiverse::Studio;

/// Which heatmap row a turn lands on: its label, its tooltip name, and the body it selects.
type RowOf<'a> = dyn Fn(&Clip) -> (String, String, Option<Key>) + 'a;
use crate::theme::{blend, Ink, State};

/// The upper edges of the turn-length bins, in minutes: under one, one to
/// two, two to five, … and forty or more. Roughly doubling, because turn
/// lengths spread over orders of magnitude and a linear axis would put every
/// short turn in one bar.
const BIN_EDGES: [u64; 6] = [1, 2, 5, 10, 20, 40];
const BIN_LABELS: [&str; 7] = ["<1m", "1–2", "2–5", "5–10", "10–20", "20–40", "40m+"];
/// Heatmap rows before the rest fold into "Other".
const HEAT_ROWS: usize = 8;
/// Rows a ranked table shows.
const RANKED: usize = 6;
/// Scope bounds are compared in steps this long, so a window that follows
/// now does not recount every frame; the facts move only every 5 s anyway.
const SCOPE_STEP: u64 = 5_000;
/// Log lines kept in the window: the newest.
const LOG_KEPT: usize = 8_000;
/// How much of an existing log is read when the tail starts: its end.
const LOG_FIRST_READ: u64 = 2 * 1024 * 1024;
/// How often the tail looks for new lines.
const LOG_EVERY: Duration = Duration::from_millis(700);
const LOG_ROW: f32 = 22.0;

/// What the Insights and Log tabs keep between frames.
#[derive(Default)]
pub(crate) struct Insights {
    /// Measure the whole Pleroma even when an Archon is selected.
    whole: bool,
    cache: Option<(Stamp, Arc<Stats>)>,
    log: LogView,
}

/// What the measured figures were computed from.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Stamp {
    facts: usize,
    last: u64,
    model: u64,
    clips: usize,
    from: u64,
    to: u64,
    archon: Option<String>,
}

/// What is being measured: a stretch of time, and one Archon or every one.
#[derive(Clone, Debug)]
pub(super) struct Scope {
    pub(super) from: u64,
    pub(super) to: u64,
    pub(super) archon: Option<String>,
}

/// Finished turns that came back answered and failed, in one bucket.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) struct Split {
    pub(super) done: usize,
    pub(super) failed: usize,
}

impl Split {
    fn total(self) -> usize {
        self.done + self.failed
    }

    fn add(&mut self, failed: bool) {
        if failed {
            self.failed += 1;
        } else {
            self.done += 1;
        }
    }
}

/// One heatmap row: who, and the turns it finished in each local hour.
#[derive(Clone, Debug)]
pub(super) struct HeatRow {
    pub(super) label: String,
    pub(super) key: Option<Key>,
    pub(super) hours: [Split; 24],
}

/// One row of a ranked table.
#[derive(Clone, Debug)]
pub(super) struct Rank {
    pub(super) key: Key,
    pub(super) name: String,
    /// Where it lives: its Aeon for an Archon, its Archon for an Angel.
    pub(super) home: String,
    pub(super) turns: usize,
    pub(super) failed: usize,
    pub(super) median: Option<u64>,
}

impl Rank {
    fn failure_rate(&self) -> f32 {
        if self.turns == 0 {
            0.0
        } else {
            self.failed as f32 / self.turns as f32
        }
    }
}

/// One instrument: a model, the Angels that think with it, their turns.
#[derive(Clone, Debug)]
pub(super) struct ModelRow {
    pub(super) model: String,
    pub(super) angels: usize,
    pub(super) split: Split,
    pub(super) median: Option<u64>,
}

/// Everything Insights draws, measured once per change.
#[derive(Clone, Debug, Default)]
pub(super) struct Stats {
    /// Turns that came back in the window: answered or failed.
    pub(super) finished: Split,
    /// Turns opened in the window whose end the chronicle never recorded and
    /// that are not running now.
    pub(super) unended: usize,
    /// Turns running now that opened in or before the window.
    pub(super) live: usize,
    /// Finished turns whose start and end were both recorded.
    pub(super) measured: usize,
    pub(super) median: Option<u64>,
    pub(super) p90: Option<u64>,
    /// Chronicle events in the window and scope.
    pub(super) events: usize,
    pub(super) bins: [Split; 7],
    /// What a heatmap row is: "Aeon", "Archon" or "Angel".
    pub(super) heat_by: &'static str,
    pub(super) heat: Vec<HeatRow>,
    /// The local hours of day the window touches at all.
    pub(super) covered: [bool; 24],
    pub(super) archons: Vec<Rank>,
    pub(super) angels: Vec<Rank>,
    pub(super) models: Vec<ModelRow>,
}

/// The median of sorted values: the middle one, or the mean of the middle
/// two.
pub(super) fn median(sorted: &[u64]) -> Option<u64> {
    let n = sorted.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(sorted[n / 2]),
        _ => Some((sorted[n / 2 - 1] + sorted[n / 2]) / 2),
    }
}

/// A percentile of sorted values by nearest rank: the smallest value with at
/// least `p` of them at or below it. Always a value that was measured.
pub(super) fn percentile(sorted: &[u64], p: f64) -> Option<u64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = (p * sorted.len() as f64).ceil() as usize;
    Some(sorted[rank.clamp(1, sorted.len()) - 1])
}

/// Which length bin a turn falls in.
pub(super) fn bin_of(length: u64) -> usize {
    BIN_EDGES
        .iter()
        .take_while(|edge| length >= **edge * MINUTE)
        .count()
}

/// The local hour of day an instant falls in, by the conversion every
/// timestamp in the app uses.
fn local_hour(at: u64) -> Option<usize> {
    crate::timestamp::millis(at)
        .get(11..13)?
        .parse()
        .ok()
        .filter(|h| *h < 24)
}

/// A turn's length, when both its ends were recorded and it came back.
fn measured_length(clip: &Clip) -> Option<u64> {
    match (clip.outcome, &clip.opened, clip.end) {
        (Outcome::Done | Outcome::Failed, Some(_), Some(end)) => {
            Some(end.saturating_sub(clip.start()))
        }
        _ => None,
    }
}

/// Measure the turns, facts and households inside a scope.
pub(super) fn measure(model: &Model, clips: &[Clip], facts: &[Fact], scope: &Scope) -> Stats {
    let (from, to) = (scope.from, scope.to);
    let in_scope = |god: &str| scope.archon.as_deref().is_none_or(|archon| archon == god);
    let mut archons: HashMap<&str, (&super::Archon, &str)> = HashMap::new();
    let mut angels: HashMap<(&str, u64), (&super::Angel, &super::Archon)> = HashMap::new();
    for aeon in &model.aeons {
        for archon in &aeon.archons {
            archons.insert(archon.id.as_str(), (archon, aeon.name.as_str()));
            for angel in &archon.angels {
                angels.insert((archon.id.as_str(), angel.id), (angel, archon));
            }
        }
    }
    let angel_of = |clip: &Clip| {
        clip.key
            .being
            .and_then(|id| angels.get(&(clip.key.god.as_str(), id)).copied())
    };

    let mut stats = Stats::default();
    let mut lengths = Vec::new();
    // Per Archon and per Angel: finished turns, failures, measured lengths.
    let mut by_archon: HashMap<&str, (Split, Vec<u64>)> = HashMap::new();
    let mut by_angel: HashMap<(&str, u64), (Split, Vec<u64>)> = HashMap::new();
    let mut by_model: HashMap<&str, (Split, Vec<u64>)> = HashMap::new();
    let mut finished_clips: Vec<(&Clip, bool, u64)> = Vec::new();
    for clip in clips.iter().filter(|c| in_scope(&c.key.god)) {
        let working = angel_of(clip).is_some_and(|(angel, _)| angel.cell == Cell::Working);
        match clip.outcome {
            Outcome::Done | Outcome::Failed => {
                let Some(end) = clip.end else { continue };
                if end < from || end > to {
                    continue;
                }
                let failed = clip.outcome == Outcome::Failed;
                stats.finished.add(failed);
                let length = measured_length(clip);
                if let Some(length) = length {
                    lengths.push(length);
                    stats.bins[bin_of(length)].add(failed);
                }
                let entry = by_archon.entry(clip.key.god.as_str()).or_default();
                entry.0.add(failed);
                entry.1.extend(length);
                if let Some(being) = clip.key.being {
                    let entry = by_angel.entry((clip.key.god.as_str(), being)).or_default();
                    entry.0.add(failed);
                    entry.1.extend(length);
                }
                let instrument = angel_of(clip).map_or("", |(angel, _)| angel.model.as_str());
                let entry = by_model.entry(instrument).or_default();
                entry.0.add(failed);
                entry.1.extend(length);
                finished_clips.push((clip, failed, end));
            }
            Outcome::Open => {
                if clip.live(working) {
                    if clip.start() <= to {
                        stats.live += 1;
                    }
                } else if clip.start() >= from && clip.start() <= to {
                    stats.unended += 1;
                }
            }
        }
    }
    lengths.sort_unstable();
    stats.measured = lengths.len();
    stats.median = median(&lengths);
    stats.p90 = percentile(&lengths, 0.9);

    let archon_name = scope
        .archon
        .as_deref()
        .and_then(|id| archons.get(id))
        .map(|(a, _)| a.name.as_str());
    stats.events = facts
        .iter()
        .filter(|f| f.at >= from && f.at <= to)
        .filter(|f| match (scope.archon.as_deref(), archon_name) {
            (None, _) => true,
            (Some(id), name) => {
                f.god == id || name.is_some_and(|name| f.object == name || f.god == name)
            }
        })
        .count();

    // Which hours of the day the window touches: every one once it spans a
    // day, else the ones its quarter hours fall in.
    if to.saturating_sub(from) >= 24 * 60 * MINUTE {
        stats.covered = [true; 24];
    } else {
        let mut at = from;
        while at <= to {
            if let Some(hour) = local_hour(at) {
                stats.covered[hour] = true;
            }
            at += 15 * MINUTE;
        }
        if let Some(hour) = local_hour(to) {
            stats.covered[hour] = true;
        }
    }

    // The heatmap's rows: Aeons when the whole Pleroma has several, Archons
    // when it has one, Angels when one Archon is in scope.
    let mut rows: HashMap<String, HeatRow> = HashMap::new();
    let (heat_by, row_of): (&'static str, Box<RowOf<'_>>) = if scope.archon.is_some() {
        (
            "Angel",
            Box::new(|clip: &Clip| match angel_of(clip) {
                Some((angel, _)) => (
                    format!("{}/{}", clip.key.god, angel.id),
                    angel.name.clone(),
                    Some(angel.key.clone()),
                ),
                None => ("?".into(), "Unresolved".into(), None),
            }),
        )
    } else if model.aeons.len() > 1 {
        (
            "Aeon",
            Box::new(
                |clip: &Clip| match model.aeons.iter().find(|a| a.id == clip.aeon) {
                    Some(aeon) => (aeon.id.clone(), aeon.name.clone(), Some(aeon.key.clone())),
                    None => ("?".into(), "Unresolved".into(), None),
                },
            ),
        )
    } else {
        (
            "Archon",
            Box::new(|clip: &Clip| match archons.get(clip.key.god.as_str()) {
                Some((archon, _)) => (
                    archon.id.clone(),
                    archon.name.clone(),
                    Some(archon.key.clone()),
                ),
                None => ("?".into(), "Unresolved".into(), None),
            }),
        )
    };
    for (clip, failed, end) in &finished_clips {
        let Some(hour) = local_hour(*end) else {
            continue;
        };
        let (id, label, key) = row_of(clip);
        rows.entry(id)
            .or_insert_with(|| HeatRow {
                label,
                key,
                hours: [Split::default(); 24],
            })
            .hours[hour]
            .add(*failed);
    }
    drop(row_of);
    let mut heat: Vec<HeatRow> = rows.into_values().collect();
    if heat_by == "Aeon" {
        // Aeons keep the arrangement's order, every one of them, busy or not.
        for aeon in &model.aeons {
            if !heat.iter().any(|row| row.key.as_ref() == Some(&aeon.key)) {
                heat.push(HeatRow {
                    label: aeon.name.clone(),
                    key: Some(aeon.key.clone()),
                    hours: [Split::default(); 24],
                });
            }
        }
        let order = |row: &HeatRow| {
            model
                .aeons
                .iter()
                .position(|a| Some(&a.key) == row.key.as_ref())
                .unwrap_or(usize::MAX)
        };
        heat.sort_by_key(order);
    } else {
        let total = |row: &HeatRow| row.hours.iter().map(|s| s.total()).sum::<usize>();
        heat.sort_by(|a, b| total(b).cmp(&total(a)).then_with(|| a.label.cmp(&b.label)));
    }
    if heat.len() > HEAT_ROWS {
        let rest = heat.split_off(HEAT_ROWS - 1);
        let mut other = HeatRow {
            label: format!("Other {}", rest.len()),
            key: None,
            hours: [Split::default(); 24],
        };
        for row in rest {
            for (cell, add) in other.hours.iter_mut().zip(row.hours) {
                cell.done += add.done;
                cell.failed += add.failed;
            }
        }
        heat.push(other);
    }
    stats.heat_by = heat_by;
    stats.heat = heat;

    stats.archons = by_archon
        .into_iter()
        .filter_map(|(id, (split, mut lengths))| {
            let (archon, aeon) = archons.get(id)?;
            lengths.sort_unstable();
            Some(Rank {
                key: archon.key.clone(),
                name: archon.name.clone(),
                home: (*aeon).to_string(),
                turns: split.total(),
                failed: split.failed,
                median: median(&lengths),
            })
        })
        .collect();
    stats.archons.sort_by(|a, b| {
        b.median
            .cmp(&a.median)
            .then_with(|| b.turns.cmp(&a.turns))
            .then_with(|| a.name.cmp(&b.name))
    });
    stats.angels = by_angel
        .into_iter()
        .filter_map(|((god, id), (split, mut lengths))| {
            let (angel, archon) = angels.get(&(god, id))?;
            lengths.sort_unstable();
            Some(Rank {
                key: angel.key.clone(),
                name: angel.name.clone(),
                home: archon.name.clone(),
                turns: split.total(),
                failed: split.failed,
                median: median(&lengths),
            })
        })
        .collect();
    stats.angels.sort_by(|a, b| {
        b.turns
            .cmp(&a.turns)
            .then_with(|| a.home.cmp(&b.home))
            .then_with(|| a.name.cmp(&b.name))
    });

    // Every instrument the scope's Angels hold, busy or not.
    let mut held: HashMap<&str, usize> = HashMap::new();
    for archon in model
        .aeons
        .iter()
        .flat_map(|a| &a.archons)
        .filter(|a| in_scope(&a.id))
    {
        for angel in &archon.angels {
            *held.entry(angel.model.as_str()).or_default() += 1;
        }
    }
    let names: HashSet<&str> = held.keys().chain(by_model.keys()).copied().collect();
    stats.models = names
        .into_iter()
        .map(|name| {
            let (split, mut lengths) = by_model.remove(name).unwrap_or_default();
            lengths.sort_unstable();
            ModelRow {
                model: if name.is_empty() {
                    "No model recorded".into()
                } else {
                    name.to_string()
                },
                angels: held.get(name).copied().unwrap_or(0),
                split,
                median: median(&lengths),
            }
        })
        .collect();
    stats.models.sort_by(|a, b| {
        b.split
            .total()
            .cmp(&a.split.total())
            .then_with(|| b.angels.cmp(&a.angels))
            .then_with(|| a.model.cmp(&b.model))
    });
    stats
}

/// A turn length, briefly: 45s, 3m 20s, 1h 05m.
pub(super) fn length(ms: u64) -> String {
    let s = ms / 1_000;
    if s < 60 {
        format!("{s}s")
    } else if s < 3_600 {
        format!("{}m {:02}s", s / 60, s % 60)
    } else {
        format!("{}h {:02}m", s / 3_600, (s % 3_600) / 60)
    }
}

/// A stretch of time, briefly: 45m, 3h, 2d 4h.
pub(super) fn span(ms: u64) -> String {
    let m = ms / MINUTE;
    if m < 60 {
        format!("{m}m")
    } else if m < 24 * 60 {
        if m.is_multiple_of(60) {
            format!("{}h", m / 60)
        } else {
            format!("{}h {:02}m", m / 60, m % 60)
        }
    } else {
        format!("{}d {}h", m / (24 * 60), (m % (24 * 60)) / 60)
    }
}

pub(super) fn percent(part: usize, whole: usize) -> String {
    if whole == 0 {
        "—".into()
    } else {
        format!("{:.0}%", 100.0 * part as f64 / whole as f64)
    }
}

// ---------------------------------------------------------------------------
// The host log.
// ---------------------------------------------------------------------------

/// What kind of line the host wrote, read from its first word.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Kind {
    Take,
    Answered,
    Failed,
    Requeue,
    Skip,
    Mail,
    Rites,
    Sweep,
    Pass,
    Other,
}

impl Kind {
    const ALL: [Self; 10] = [
        Self::Take,
        Self::Answered,
        Self::Failed,
        Self::Requeue,
        Self::Skip,
        Self::Mail,
        Self::Rites,
        Self::Sweep,
        Self::Pass,
        Self::Other,
    ];

    pub(super) fn of(verb: &str) -> Self {
        match verb {
            "take" => Self::Take,
            "answered" => Self::Answered,
            "failed" => Self::Failed,
            "requeue" => Self::Requeue,
            "skip" => Self::Skip,
            "mail" => Self::Mail,
            "rites" => Self::Rites,
            "sweep" | "decay" => Self::Sweep,
            "pass" | "joins" => Self::Pass,
            _ => Self::Other,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Take => "take",
            Self::Answered => "answered",
            Self::Failed => "failed",
            Self::Requeue => "requeue",
            Self::Skip => "skip",
            Self::Mail => "mail",
            Self::Rites => "rites",
            Self::Sweep => "sweep",
            Self::Pass => "pass",
            Self::Other => "other",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Take => "A queued charge taken to the model",
            Self::Answered => "A turn that came back with an answer",
            Self::Failed => "A turn that came back failed",
            Self::Requeue => "A failed turn put back for the next pass",
            Self::Skip => "Work left alone this pass, and why",
            Self::Mail => "Letters delivered between Gods",
            Self::Rites => "Waiting rites applied from a God's inbox",
            Self::Sweep => "Housekeeping: stale labels cleared, duplicate charges dropped",
            Self::Pass => "A pass beginning, joining and ending",
            Self::Other => "Anything else the host wrote",
        }
    }

    fn colour(self, k: Ink) -> Color32 {
        match self {
            Self::Take => k.ink,
            Self::Answered => k.success(),
            Self::Failed => k.danger,
            Self::Requeue | Self::Skip => k.warning(),
            Self::Mail | Self::Rites => k.secondary,
            Self::Sweep | Self::Pass | Self::Other => k.mid,
        }
    }
}

/// A small shape per kind, so a line never reads by colour alone.
fn glyph(painter: &egui::Painter, c: Pos2, kind: Kind, colour: Color32) {
    let s = Stroke::new(1.6, colour);
    match kind {
        Kind::Take => {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(-3.0, -4.0),
                    c + Vec2::new(4.0, 0.0),
                    c + Vec2::new(-3.0, 4.0),
                ],
                colour,
                Stroke::NONE,
            ));
        }
        Kind::Answered => {
            painter.line_segment([c + Vec2::new(-4.0, 0.0), c + Vec2::new(-1.0, 3.0)], s);
            painter.line_segment([c + Vec2::new(-1.0, 3.0), c + Vec2::new(4.5, -3.5)], s);
        }
        Kind::Failed => {
            painter.line_segment([c + Vec2::new(-3.5, -3.5), c + Vec2::new(3.5, 3.5)], s);
            painter.line_segment([c + Vec2::new(-3.5, 3.5), c + Vec2::new(3.5, -3.5)], s);
        }
        Kind::Requeue => {
            painter.circle_stroke(c, 3.6, s);
            painter.circle_filled(c + Vec2::new(3.6, -1.0), 1.6, colour);
        }
        Kind::Skip => {
            painter.line_segment([c + Vec2::new(-4.0, 0.0), c + Vec2::new(4.0, 0.0)], s);
            painter.line_segment([c + Vec2::new(1.5, -3.0), c + Vec2::new(4.0, 0.0)], s);
            painter.line_segment([c + Vec2::new(1.5, 3.0), c + Vec2::new(4.0, 0.0)], s);
        }
        Kind::Mail => {
            let r = Rect::from_center_size(c, Vec2::new(9.0, 6.5));
            painter.rect_stroke(r, 1.0, Stroke::new(1.2, colour));
            painter.line_segment([r.left_top(), r.center()], Stroke::new(1.2, colour));
            painter.line_segment([r.right_top(), r.center()], Stroke::new(1.2, colour));
        }
        Kind::Rites => {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(0.0, -4.5),
                    c + Vec2::new(4.5, 0.0),
                    c + Vec2::new(0.0, 4.5),
                    c + Vec2::new(-4.5, 0.0),
                ],
                colour,
                Stroke::NONE,
            ));
        }
        Kind::Sweep => {
            painter.line_segment([c + Vec2::new(-4.0, 3.5), c + Vec2::new(4.0, -3.5)], s);
        }
        Kind::Pass => {
            painter.line_segment([c + Vec2::new(0.0, -4.5), c + Vec2::new(0.0, 4.5)], s);
        }
        Kind::Other => {
            painter.circle_filled(c, 2.0, colour);
        }
    }
}

/// One line of the dispatch log, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LogLine {
    /// When it was written, if the line carried a stamp.
    pub(super) at: Option<u64>,
    pub(super) verb: String,
    pub(super) kind: Kind,
    pub(super) god: Option<String>,
    pub(super) being: Option<String>,
    pub(super) text: String,
    /// The whole line, as written.
    pub(super) raw: String,
    /// The whole line in lower case, for the search.
    hay: String,
}

/// Read one line the host wrote: `<epoch ms> <verb> <god>[/<being>]: <text>`,
/// or `<epoch ms> <words…>` for the pass's own lines. A line that does not
/// start with a stamp is kept whole, as text, so nothing written is lost.
pub(super) fn parse(raw: &str) -> LogLine {
    let raw = raw.trim_end_matches(['\r', '\n']);
    let mut line = LogLine {
        at: None,
        verb: String::new(),
        kind: Kind::Other,
        god: None,
        being: None,
        text: raw.to_string(),
        raw: raw.to_string(),
        hay: raw.to_lowercase(),
    };
    let Some((stamp, rest)) = raw.split_once(' ') else {
        return line;
    };
    // Milliseconds since the epoch: thirteen digits for the next few
    // centuries; anything much shorter is not a stamp.
    let Some(at) = stamp
        .parse::<u64>()
        .ok()
        .filter(|at| *at >= 1_000_000_000_000)
    else {
        return line;
    };
    line.at = Some(at);
    let (verb, after) = rest.split_once(' ').unwrap_or((rest, ""));
    line.verb = verb.to_string();
    line.kind = Kind::of(verb);
    line.text = after.to_string();
    if verb == "joins" {
        // `joins pass: <god>`
        if let Some(god) = after.strip_prefix("pass: ") {
            line.god = Some(god.trim().to_string());
            line.text = "joined the pass".into();
        }
        return line;
    }
    if line.kind == Kind::Pass {
        return line;
    }
    if let Some((target, text)) = after
        .split_once(": ")
        .or_else(|| after.strip_suffix(':').map(|t| (t, "")))
    {
        if !target.is_empty() && !target.contains(char::is_whitespace) {
            let (god, being) = match target.split_once('/') {
                Some((god, being)) => (god, Some(being)),
                None => (target, None),
            };
            if !god.is_empty() {
                line.god = Some(god.to_string());
                line.being = being.filter(|b| !b.is_empty()).map(str::to_string);
                line.text = text.to_string();
            }
        }
    }
    line
}

/// What one look at the log found.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Poll {
    /// The file is not there.
    pub(super) missing: bool,
    /// What was read before no longer stands: the file was cut short,
    /// replaced or removed. Drop it and take `lines` as the whole.
    pub(super) reset: bool,
    pub(super) lines: Vec<String>,
}

/// Reads a growing file a piece at a time: remembers how far it read, reads
/// only what was appended, and holds a last line until its newline arrives.
pub(super) struct Tailer {
    path: PathBuf,
    offset: u64,
    identity: Option<(u64, u64)>,
    partial: Vec<u8>,
    seen: bool,
}

/// What makes a file the same file: its device and inode, where there are
/// such things.
fn identity(meta: &std::fs::Metadata) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some((meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        None
    }
}

impl Tailer {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            offset: 0,
            identity: None,
            partial: Vec::new(),
            seen: false,
        }
    }

    pub(super) fn poll(&mut self) -> Poll {
        let mut poll = Poll::default();
        let Ok(meta) = std::fs::metadata(&self.path) else {
            if self.seen {
                poll.reset = true;
            }
            *self = Self::new(std::mem::take(&mut self.path));
            poll.missing = true;
            return poll;
        };
        let id = identity(&meta);
        let len = meta.len();
        if self.seen && (len < self.offset || (id.is_some() && id != self.identity)) {
            // Truncated, or rotated and replaced: start again from the top.
            poll.reset = true;
            self.offset = 0;
            self.partial.clear();
        }
        self.seen = true;
        self.identity = id;
        if len == self.offset {
            return poll;
        }
        let Ok(mut file) = std::fs::File::open(&self.path) else {
            return poll;
        };
        // A long log is joined at its end: a line cut by the jump is dropped.
        let mut skip_first = false;
        if self.offset == 0 && len > LOG_FIRST_READ {
            self.offset = len - LOG_FIRST_READ;
            skip_first = true;
        }
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return poll;
        }
        let mut bytes = Vec::new();
        let Ok(read) = file.take(len - self.offset).read_to_end(&mut bytes) else {
            return poll;
        };
        self.offset += read as u64;
        self.partial.extend_from_slice(&bytes);
        let Some(last) = self.partial.iter().rposition(|b| *b == b'\n') else {
            return poll;
        };
        let complete: Vec<u8> = self.partial.drain(..=last).collect();
        let mut lines = String::from_utf8_lossy(&complete)
            .split('\n')
            .filter(|line| !line.trim().is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>();
        if skip_first && !lines.is_empty() {
            lines.remove(0);
        }
        poll.lines = lines;
        poll
    }
}

/// A batch the reading thread hands the window.
struct Batch {
    missing: bool,
    reset: bool,
    lines: Vec<LogLine>,
}

/// The reading thread for one log file. Dropping it stops the thread.
struct Tail {
    path: PathBuf,
    batches: Receiver<Batch>,
    _stop: Sender<()>,
}

impl Tail {
    fn start(path: PathBuf, wake: Option<egui::Context>) -> Self {
        let (send, batches) = channel();
        let (stop, stopped) = channel::<()>();
        let mut tailer = Tailer::new(path.clone());
        let _ = std::thread::Builder::new()
            .name("kaos-loom-log".into())
            .spawn(move || {
                let mut was_missing = None;
                loop {
                    let poll = tailer.poll();
                    let news =
                        poll.reset || !poll.lines.is_empty() || was_missing != Some(poll.missing);
                    was_missing = Some(poll.missing);
                    if news {
                        let batch = Batch {
                            missing: poll.missing,
                            reset: poll.reset,
                            lines: poll.lines.iter().map(|line| parse(line)).collect(),
                        };
                        if send.send(batch).is_err() {
                            break;
                        }
                        if let Some(wake) = &wake {
                            wake.request_repaint();
                        }
                    }
                    match stopped.recv_timeout(LOG_EVERY) {
                        Err(RecvTimeoutError::Timeout) => {}
                        _ => break,
                    }
                }
            });
        Self {
            path,
            batches,
            _stop: stop,
        }
    }
}

/// The Log tab's state: the lines read, and the reader's filters.
struct LogView {
    tail: Option<Tail>,
    lines: VecDeque<LogLine>,
    /// Whether the first look at the file has come back.
    read: bool,
    missing: bool,
    hidden: HashSet<Kind>,
    query: String,
    /// Only the selected Archon's lines.
    selection_only: bool,
    /// Only lines of Gods in the open Pleroma (and the pass's own lines).
    here_only: bool,
    follow: bool,
}

impl Default for LogView {
    fn default() -> Self {
        Self {
            tail: None,
            lines: VecDeque::new(),
            read: false,
            missing: false,
            hidden: HashSet::new(),
            query: String::new(),
            selection_only: false,
            here_only: true,
            follow: true,
        }
    }
}

impl LogView {
    /// Start reading `path` if it is not the one being read, and take in what
    /// the thread has read since the last frame.
    fn pump(&mut self, path: &Path, wake: Option<&egui::Context>) {
        if self.tail.as_ref().is_none_or(|tail| tail.path != path) {
            self.tail = Some(Tail::start(path.to_path_buf(), wake.cloned()));
            self.lines.clear();
            self.read = false;
            self.missing = false;
            // A shot or a test draws a handful of frames at once: let the
            // first look land before the first of them.
            #[cfg(test)]
            if let Some(tail) = &self.tail {
                if let Ok(batch) = tail.batches.recv_timeout(Duration::from_secs(2)) {
                    self.take(batch);
                }
            }
        }
        let Some(tail) = &self.tail else { return };
        let batches: Vec<Batch> = tail.batches.try_iter().collect();
        for batch in batches {
            self.take(batch);
        }
    }

    fn take(&mut self, batch: Batch) {
        self.read = true;
        self.missing = batch.missing;
        if batch.reset {
            self.lines.clear();
        }
        self.lines.extend(batch.lines);
        while self.lines.len() > LOG_KEPT {
            self.lines.pop_front();
        }
    }
}

/// Where the background host writes its dispatch log for the open Pleroma:
/// `<god store>/.universe/dispatch.log`, the store the open registry lives in.
pub(super) fn log_path(registry_root: &Path) -> PathBuf {
    kaos_universe::universe_dir_in(&kaos_universe::god_store_of(registry_root)).join("dispatch.log")
}

// ---------------------------------------------------------------------------
// Drawing.
// ---------------------------------------------------------------------------

/// A toggle chip: a box that is ticked or not, and its words — on a quiet
/// wash when on, so the state reads by the tick as much as by colour.
pub(super) fn chip(
    ui: &mut egui::Ui,
    k: Ink,
    text: &str,
    on: bool,
    about: &str,
    mark: Option<(Kind, Color32)>,
) -> egui::Response {
    let font = FontId::proportional(12.0);
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_string(), font, if on { k.ink } else { k.mid });
    let lead = if mark.is_some() { 14.0 } else { 0.0 };
    let size = Vec2::new(galley.size().x + 34.0 + lead, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hovered = response.hovered();
    ui.painter().rect(
        rect,
        12.0,
        if on {
            k.wash(State::Info)
        } else if hovered {
            blend(k.chrome, k.fill, 0.6)
        } else {
            Color32::TRANSPARENT
        },
        Stroke::new(
            1.0,
            if on {
                k.focus()
            } else if hovered {
                k.ink
            } else {
                k.control()
            },
        ),
    );
    let tick = Rect::from_center_size(
        Pos2::new(rect.left() + 13.0, rect.center().y),
        Vec2::splat(9.0),
    );
    if on {
        ui.painter().rect_filled(tick, 2.0, k.focus());
        let c = tick.center();
        let s = Stroke::new(1.4, k.wash(State::Info));
        ui.painter()
            .line_segment([c + Vec2::new(-2.6, 0.2), c + Vec2::new(-0.6, 2.2)], s);
        ui.painter()
            .line_segment([c + Vec2::new(-0.6, 2.2), c + Vec2::new(2.8, -2.0)], s);
    } else {
        ui.painter()
            .rect_stroke(tick, 2.0, Stroke::new(1.0, k.control()));
    }
    let mut x = tick.right() + 6.0;
    if let Some((kind, colour)) = mark {
        glyph(
            ui.painter(),
            Pos2::new(x + 5.0, rect.center().y),
            kind,
            if on {
                colour
            } else {
                blend(colour, k.chrome, 0.4)
            },
        );
        x += lead;
    }
    ui.painter().galley(
        Pos2::new(x, rect.center().y - galley.size().y * 0.5),
        galley,
        k.ink,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(about)
}

/// A card: a hairline box on the page ground, its title as a signpost and a
/// note at the right. Returns the body.
pub(super) fn card(painter: &egui::Painter, k: Ink, rect: Rect, title: &str, note: &str) -> Rect {
    painter.rect(rect, 8.0, k.ground, Stroke::new(1.0, k.rule));
    let y = rect.top() + 15.0;
    let title = painter.text(
        Pos2::new(rect.left() + 12.0, y),
        Align2::LEFT_CENTER,
        title.to_uppercase(),
        FontId::monospace(9.5),
        k.mid,
    );
    let room = ((rect.right() - 12.0 - title.right() - 12.0) / 5.8).max(0.0) as usize;
    painter.text(
        Pos2::new(rect.right() - 12.0, y),
        Align2::RIGHT_CENTER,
        clip(note, room),
        FontId::proportional(11.0),
        k.faint,
    );
    Rect::from_min_max(
        rect.min + Vec2::new(12.0, 30.0),
        rect.max - Vec2::new(12.0, 10.0),
    )
}

/// A note in the middle of an empty body, saying what is missing.
pub(super) fn empty_note(painter: &egui::Painter, k: Ink, body: Rect, text: &str) {
    let galley = painter.layout(
        text.to_string(),
        FontId::proportional(12.0),
        k.mid,
        body.width() - 16.0,
    );
    let at = body.center() - galley.size() * 0.5;
    painter.galley(at, galley, k.mid);
}

/// One headline figure: what it is, the value, and what it was counted from.
pub(super) fn tile(
    painter: &egui::Painter,
    k: Ink,
    rect: Rect,
    label: &str,
    value: &str,
    note: &str,
    mark: Option<Color32>,
) {
    painter.rect(rect, 8.0, k.ground, Stroke::new(1.0, k.rule));
    let left = rect.left() + 12.0;
    let room = ((rect.width() - 24.0) / 5.6).max(4.0) as usize;
    painter.text(
        Pos2::new(left, rect.top() + 14.0),
        Align2::LEFT_CENTER,
        clip(label, room),
        FontId::proportional(11.0),
        k.mid,
    );
    let value = painter.text(
        Pos2::new(left, rect.top() + 35.0),
        Align2::LEFT_CENTER,
        value,
        kaos_system::ui::theme::semibold(19.0),
        k.ink,
    );
    if let Some(colour) = mark {
        painter.circle_filled(
            Pos2::new(value.right() + 8.0, value.center().y + 1.0),
            3.5,
            colour,
        );
    }
    painter.text(
        Pos2::new(left, rect.bottom() - 11.0),
        Align2::LEFT_CENTER,
        clip(note, room + 2),
        FontId::proportional(10.5),
        k.faint,
    );
}

/// A legend key: a small swatch and its words.
pub(super) fn key(
    painter: &egui::Painter,
    k: Ink,
    right: Pos2,
    swatch: impl FnOnce(&egui::Painter, Rect),
    text: &str,
) -> f32 {
    let galley = painter.layout_no_wrap(text.to_string(), FontId::proportional(10.5), k.mid);
    let width = galley.size().x + 16.0;
    let left = right.x - width;
    swatch(
        painter,
        Rect::from_center_size(Pos2::new(left + 4.5, right.y), Vec2::splat(9.0)),
    );
    painter.galley(
        Pos2::new(left + 13.0, right.y - galley.size().y * 0.5),
        galley,
        k.mid,
    );
    left - 12.0
}

/// A failure mark: a small corner triangle, the heatmap's "some failed".
fn failure_mark(painter: &egui::Painter, cell: Rect, colour: Color32) {
    let size = (cell.height().min(cell.width()) * 0.45).clamp(4.0, 8.0);
    let c = cell.right_top();
    painter.add(egui::Shape::convex_polygon(
        vec![c, c + Vec2::new(0.0, size), c + Vec2::new(-size, 0.0)],
        colour,
        Stroke::NONE,
    ));
}

impl Studio {
    /// The stretch Insights and the Log measure: the time selection, else the
    /// view, and whether it was selected.
    fn insight_window(&self, now: u64) -> (u64, u64, bool) {
        match self.loom.arrange.selection {
            Some((a, b)) => (a.min(b), a.max(b), true),
            None => {
                let (a, b) = self.loom.arrange.range(now);
                (a, b, false)
            }
        }
    }

    /// The figures for the current scope, measured again only when what they
    /// are measured from moved.
    fn insight_stats(&mut self, scope: &Scope) -> Arc<Stats> {
        let loom = &mut self.loom;
        let stamp = Stamp {
            facts: loom.facts.len(),
            last: loom.facts.last().map_or(0, |f| f.at),
            model: loom.model.stamp,
            clips: loom.session.clips.len(),
            from: scope.from / SCOPE_STEP,
            to: scope.to / SCOPE_STEP,
            archon: scope.archon.clone(),
        };
        if let Some((cached, stats)) = &loom.insights.cache {
            if *cached == stamp {
                return stats.clone();
            }
        }
        let stats = Arc::new(measure(
            &loom.model,
            &loom.session.clips,
            &loom.facts,
            scope,
        ));
        loom.insights.cache = Some((stamp, stats.clone()));
        stats
    }

    pub(super) fn loom_insights(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let now = now_ms();
        let (from, to, selected) = self.insight_window(now);
        let chosen = self
            .loom_selected_archon()
            .filter(|id| self.loom.model.archon(id).is_some());
        let archon = chosen.clone().filter(|_| !self.loom.insights.whole);
        let scope = Scope {
            from,
            to,
            archon: archon.clone(),
        };
        let stats = self.insight_stats(&scope);
        let k = ink;

        // The scope line: what is measured, over when, and the way out of it.
        ui.horizontal(|ui| {
            ui.label(crate::kit::signpost("Scope", k));
            let who = match archon.as_deref().and_then(|id| self.loom.model.archon(id)) {
                Some(found) => {
                    let aeon = self.loom.model.aeons.iter().find(|a| a.id == found.universe).map_or(found.universe.as_str(), |a| a.name.as_str());
                    format!("{} in {aeon}", found.name)
                }
                None => format!("The whole Pleroma · {}", self.open.name),
            };
            ui.label(RichText::new(who).font(kaos_system::ui::theme::medium(13.0)).color(k.ink));
            ui.label(RichText::new("·").color(k.faint));
            ui.label(
                RichText::new(format!(
                    "{} {} · {} → {}",
                    span(to.saturating_sub(from)),
                    if selected { "selected" } else { "in view" },
                    crate::timestamp::millis(from).get(5..16).unwrap_or_default(),
                    crate::timestamp::millis(to).get(11..16).unwrap_or_default(),
                ))
                .size(12.0)
                .color(k.mid),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if selected && chip(ui, k, "Time selection", true, "Measuring the time selected on the ruler; click to measure the view instead", None).clicked() {
                    self.loom.arrange.selection = None;
                }
                if chosen.is_some() {
                    let whole = self.loom.insights.whole;
                    if chip(ui, k, "Whole Pleroma", whole, "Measure every Archon, not only the selected one", None).clicked() {
                        self.loom.insights.whole = !whole;
                    }
                }
            });
        });
        ui.add_space(6.0);

        let mut picked: Option<Key> = None;
        egui::ScrollArea::vertical()
            .id_salt("loom-insights")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.insight_tiles(ui, k, &stats, archon.as_deref(), from, to);
                ui.add_space(10.0);
                let width = ui.available_width();
                let gap = 10.0;
                // The charts: the length distribution and the hours.
                let (row, _) = ui.allocate_exact_size(Vec2::new(width, 206.0), Sense::hover());
                if width >= 860.0 {
                    let left = (width - gap) * 0.36;
                    let hist = Rect::from_min_size(row.min, Vec2::new(left, row.height()));
                    let heat =
                        Rect::from_min_max(Pos2::new(hist.right() + gap, row.top()), row.max);
                    histogram(ui, k, hist, &stats);
                    picked = picked.take().or(heatmap(ui, k, heat, &stats));
                } else {
                    histogram(ui, k, row, &stats);
                    ui.add_space(gap);
                    let (row, _) = ui.allocate_exact_size(Vec2::new(width, 206.0), Sense::hover());
                    picked = picked.take().or(heatmap(ui, k, row, &stats));
                }
                ui.add_space(gap);
                // The tables: who is slow, who fails, who works, what with.
                let height = 40.0 + RANKED as f32 * 24.0;
                let columns = if width >= 1100.0 { 4 } else { 2 };
                let tables: [Table; 4] = [
                    Table::Slowest,
                    Table::Failing,
                    Table::Busiest,
                    Table::Models,
                ];
                for chunk in tables.chunks(columns) {
                    let (row, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
                    let w = (width - gap * (columns as f32 - 1.0)) / columns as f32;
                    for (n, table) in chunk.iter().enumerate() {
                        let rect = Rect::from_min_size(
                            Pos2::new(row.left() + n as f32 * (w + gap), row.top()),
                            Vec2::new(w, height),
                        );
                        let selected = self.selected.clone();
                        if let Some(key) = ranked(ui, k, rect, *table, &stats, selected.as_ref()) {
                            picked = Some(key);
                        }
                    }
                    ui.add_space(gap);
                }
            });
        if let Some(key) = picked {
            self.loom_select(key);
        }
    }

    /// The headline row: eight figures, each with what it was counted from.
    fn insight_tiles(
        &self,
        ui: &mut egui::Ui,
        k: Ink,
        stats: &Stats,
        archon: Option<&str>,
        from: u64,
        to: u64,
    ) {
        let scoped: Vec<&super::Archon> = self
            .loom
            .model
            .aeons
            .iter()
            .flat_map(|a| &a.archons)
            .filter(|a| archon.is_none_or(|id| a.id == id))
            .collect();
        let angels = scoped.iter().map(|a| a.angels.len()).sum::<usize>();
        let working = scoped
            .iter()
            .flat_map(|a| &a.angels)
            .filter(|a| a.cell == Cell::Working)
            .count();
        let spend = scoped.iter().fold(Usage::default(), |sum, a| sum + a.spend);
        let finished = stats.finished.total();
        let minutes = to.saturating_sub(from) as f64 / MINUTE as f64;
        let rate = if minutes > 0.0 {
            stats.events as f64 / minutes
        } else {
            0.0
        };
        let pending = stats.unended + stats.live;
        let tiles: [(&str, String, String, Option<Color32>); 8] = [
            (
                "Turns finished",
                finished.to_string(),
                if pending > 0 {
                    format!("{} live · {} no end", stats.live, stats.unended)
                } else {
                    "came back in the window".into()
                },
                None,
            ),
            (
                "Success rate",
                percent(stats.finished.done, finished),
                format!("{} answered", stats.finished.done),
                Some(k.success()),
            ),
            (
                "Failure rate",
                percent(stats.finished.failed, finished),
                format!("{} failed", stats.finished.failed),
                Some(k.danger),
            ),
            (
                "Median turn",
                stats.median.map_or("—".into(), length),
                if stats.measured == 0 {
                    "no turn with both ends".into()
                } else {
                    format!("of {} measured", stats.measured)
                },
                None,
            ),
            (
                "p90 turn",
                stats.p90.map_or("—".into(), length),
                "9 in 10 at or under".into(),
                None,
            ),
            (
                "Events / min",
                if minutes > 0.0 {
                    format!("{rate:.1}")
                } else {
                    "—".into()
                },
                format!(
                    "{} over {}",
                    counted(stats.events, "event", "events"),
                    span(to.saturating_sub(from))
                ),
                None,
            ),
            (
                "Live voices",
                working.to_string(),
                format!("at work now, of {angels}"),
                if working > 0 { Some(k.accent) } else { None },
            ),
            (
                "Tokens, lifetime",
                super::spent(spend),
                if spend.is_empty() {
                    "none recorded".into()
                } else {
                    format!(
                        "{} in · {} out",
                        kaos_core::tokens::compact(spend.prompt),
                        kaos_core::tokens::compact(spend.output)
                    )
                },
                None,
            ),
        ];
        let width = ui.available_width();
        let per_row = if width >= 880.0 {
            8
        } else if width >= 520.0 {
            4
        } else {
            2
        };
        let gap = 8.0;
        let w = (width - gap * (per_row as f32 - 1.0)) / per_row as f32;
        for chunk in tiles.chunks(per_row) {
            let (row, _) = ui.allocate_exact_size(Vec2::new(width, 62.0), Sense::hover());
            for (n, (label, value, note, mark)) in chunk.iter().enumerate() {
                let rect = Rect::from_min_size(
                    Pos2::new(row.left() + n as f32 * (w + gap), row.top()),
                    Vec2::new(w, row.height()),
                );
                tile(ui.painter(), k, rect, label, value, note, *mark);
            }
            ui.add_space(gap);
        }
    }

    pub(super) fn loom_log(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let k = ink;
        let path = log_path(&self.open.root);
        self.loom.insights.log.pump(&path, self.wake.as_ref());
        let chosen = self.loom_selected_archon();

        // The filters, in one row above the lines they scope.
        let mut copy = false;
        ui.horizontal(|ui| {
            let log = &mut self.loom.insights.log;
            ui.add(
                egui::TextEdit::singleline(&mut log.query)
                    .id_salt("loom-log-search")
                    .hint_text("Search the log")
                    .desired_width(200.0),
            );
            ui.add_space(4.0);
            let here = log.here_only;
            if chip(ui, k, "This Pleroma", here, "Only Gods of the open Pleroma, and the pass's own lines: the log is written for the whole store", None).clicked() {
                log.here_only = !here;
            }
            let only = log.selection_only;
            let about = if chosen.is_some() { "Only lines about the selected Archon" } else { "Only lines about the selected Archon — select one first" };
            if chip(ui, k, "Selected Archon", only, about, None).clicked() {
                log.selection_only = !only;
            }
            let follow = log.follow;
            if chip(ui, k, "Follow tail", follow, "Keep the newest line in view as lines arrive", None).clicked() {
                log.follow = !follow;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                copy = crate::kit::quiet(ui, k, "Copy visible").on_hover_text("Every line the filters leave, as written").clicked();
            });
        });
        ui.add_space(4.0);

        let archons: HashMap<&str, &super::Archon> = self
            .loom
            .model
            .aeons
            .iter()
            .flat_map(|a| &a.archons)
            .map(|a| (a.id.as_str(), a))
            .collect();
        let log = &self.loom.insights.log;
        let query: Vec<String> = log
            .query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let selection = chosen.as_deref().filter(|_| log.selection_only);
        let mut counts: HashMap<Kind, usize> = HashMap::new();
        let mut elsewhere = 0usize;
        let visible: Vec<usize> = log
            .lines
            .iter()
            .enumerate()
            .filter(|(_, line)| {
                let here = line
                    .god
                    .as_deref()
                    .is_none_or(|god| archons.contains_key(god));
                if log.here_only && !here {
                    elsewhere += 1;
                    return false;
                }
                if let Some(god) = selection {
                    if line.god.as_deref() != Some(god) {
                        return false;
                    }
                }
                if !query
                    .iter()
                    .all(|needle| line.hay.contains(needle.as_str()))
                {
                    return false;
                }
                *counts.entry(line.kind).or_default() += 1;
                !log.hidden.contains(&line.kind)
            })
            .map(|(n, _)| n)
            .collect();

        // The verb chips, each with how many lines it holds under the other
        // filters.
        let mut flip = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for kind in Kind::ALL {
                let n = counts.get(&kind).copied().unwrap_or(0);
                if n == 0 && !log.hidden.contains(&kind) {
                    continue;
                }
                let on = !log.hidden.contains(&kind);
                if chip(ui, k, &format!("{} {n}", kind.label()), on, kind.about(), Some((kind, kind.colour(k)))).clicked() {
                    flip = Some(kind);
                }
            }
            ui.add_space(8.0);
            let mut note = format!("{} of {}", counted(visible.len(), "line", "lines"), log.lines.len());
            if elsewhere > 0 {
                note.push_str(&format!(" · {elsewhere} elsewhere"));
            }
            ui.label(RichText::new(note).size(11.5).color(k.faint))
                .on_hover_text(format!(
                    "Read from {}{}",
                    path.display(),
                    if elsewhere > 0 { format!("\n{elsewhere} lines name Gods of other Pleromas; This Pleroma hides them") } else { String::new() }
                ));
        });
        ui.add_space(4.0);

        if copy {
            let text: String = visible
                .iter()
                .map(|n| format!("{}\n", log.lines[*n].raw))
                .collect();
            ui.output_mut(|o| o.copied_text = text);
        }

        // An honest word when there is nothing to show.
        let blank = if !log.read {
            Some(("Reading the log…", String::new()))
        } else if log.missing {
            Some((
                "No background host has written a log for this Pleroma yet.",
                format!(
                    "Once a host runs a pass it writes every take, answer, failure and skip to {}. Play starts one.",
                    path.display()
                ),
            ))
        } else if log.lines.is_empty() {
            Some((
                "The host's log is empty.",
                "Lines appear here as the next pass writes them.".to_string(),
            ))
        } else if visible.is_empty() {
            Some((
                "No line matches these filters.",
                "Clear the search, turn a verb back on, or show other Pleromas' lines.".to_string(),
            ))
        } else {
            None
        };
        if let Some((line, body)) = blank {
            ui.add_space(18.0);
            ui.label(crate::kit::editorial(line, k, 17.0));
            if !body.is_empty() {
                ui.add_space(2.0);
                ui.label(RichText::new(body).size(12.5).color(k.mid));
            }
            if let Some(kind) = flip {
                let hidden = &mut self.loom.insights.log.hidden;
                if !hidden.remove(&kind) {
                    hidden.insert(kind);
                }
            }
            return;
        }

        // The table.
        let columns: [(&str, f32); 4] = [
            ("TIME", 112.0),
            ("VERB", 96.0),
            ("ARCHON", 150.0),
            ("ANGEL", 120.0),
        ];
        let header = ui
            .allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover())
            .0;
        let mut x = header.left() + 6.0;
        for (label, width) in columns {
            ui.painter().text(
                Pos2::new(x, header.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::monospace(9.5),
                k.faint,
            );
            x += width;
        }
        ui.painter().text(
            Pos2::new(x, header.center().y),
            Align2::LEFT_CENTER,
            "TEXT",
            FontId::monospace(9.5),
            k.faint,
        );
        ui.painter()
            .hline(header.x_range(), header.bottom(), Stroke::new(1.0, k.rule));

        let follow = log.follow;
        let mut area = egui::ScrollArea::vertical()
            .id_salt("loom-log")
            .auto_shrink([false, false]);
        if follow {
            // The bottom exactly: an offset past the content would leave the
            // rows' range empty for a frame.
            let content = visible.len() as f32 * (LOG_ROW + ui.spacing().item_spacing.y);
            area = area.vertical_scroll_offset((content - ui.available_height()).max(0.0));
        }
        let today = crate::timestamp::millis(now_ms())
            .get(0..10)
            .unwrap_or_default()
            .to_string();
        let selected = self.selected.clone();
        let mut picked: Option<Key> = None;
        let output = area.show_rows(ui, LOG_ROW, visible.len(), |ui, range| {
            for n in &visible[range] {
                let line = &log.lines[*n];
                let (rect, response) = ui
                    .allocate_exact_size(Vec2::new(ui.available_width(), LOG_ROW), Sense::click());
                let painter = ui.painter_at(rect);
                let archon = line
                    .god
                    .as_deref()
                    .and_then(|god| archons.get(god).copied());
                let angel = archon.and_then(|a| {
                    let id = line.being.as_deref()?.parse::<u64>().ok()?;
                    a.angels.iter().find(|x| x.id == id)
                });
                let target = angel
                    .map(|a| a.key.clone())
                    .or_else(|| archon.map(|a| a.key.clone()));
                let mine = match (&selected, &target) {
                    (Some(Key::Being(..)), Some(target)) => selected.as_ref() == Some(target),
                    (Some(Key::God(god)), Some(_)) => line.god.as_deref() == Some(god.as_str()),
                    _ => false,
                };
                if mine {
                    painter.rect_filled(rect, 3.0, k.wash(State::Info));
                } else if response.hovered() {
                    painter.rect_filled(rect, 3.0, blend(k.chrome, k.fill, 0.7));
                }
                let y = rect.center().y;
                let mut x = rect.left() + 6.0;
                let when = line.at.map(crate::timestamp::millis).unwrap_or_default();
                let time = if when.get(0..10) == Some(today.as_str()) {
                    when.get(11..19).unwrap_or_default().to_string()
                } else {
                    when.get(5..19).unwrap_or_default().to_string()
                };
                painter.text(
                    Pos2::new(x, y),
                    Align2::LEFT_CENTER,
                    if line.at.is_some() {
                        time
                    } else {
                        "—".into()
                    },
                    FontId::monospace(11.0),
                    k.mid,
                );
                x += columns[0].1;
                let colour = line.kind.colour(k);
                glyph(&painter, Pos2::new(x + 5.0, y), line.kind, colour);
                painter.text(
                    Pos2::new(x + 16.0, y),
                    Align2::LEFT_CENTER,
                    clip(&line.verb, 11),
                    FontId::proportional(12.0),
                    if line.kind == Kind::Other {
                        k.mid
                    } else {
                        k.ink
                    },
                );
                x += columns[1].1;
                let (archon_text, archon_colour) = match (archon, &line.god) {
                    (Some(a), _) => (a.name.clone(), k.ink),
                    (None, Some(god)) => (god.clone(), k.faint),
                    (None, None) => (String::new(), k.faint),
                };
                painter.text(
                    Pos2::new(x, y),
                    Align2::LEFT_CENTER,
                    clip(&archon_text, 20),
                    FontId::proportional(12.0),
                    archon_colour,
                );
                x += columns[2].1;
                let angel_text = match (angel, &line.being) {
                    (Some(a), _) => a.name.clone(),
                    (None, Some(being)) => format!("#{being}"),
                    (None, None) => String::new(),
                };
                painter.text(
                    Pos2::new(x, y),
                    Align2::LEFT_CENTER,
                    clip(&angel_text, 16),
                    FontId::proportional(12.0),
                    if angel.is_some() { k.ink } else { k.faint },
                );
                x += columns[3].1;
                let room = ((rect.right() - x - 6.0) / 6.2).max(0.0) as usize;
                painter.text(
                    Pos2::new(x, y),
                    Align2::LEFT_CENTER,
                    clip(&line.text, room),
                    FontId::proportional(11.5),
                    if line.kind == Kind::Failed {
                        k.ink
                    } else {
                        k.mid
                    },
                );
                let response = response.on_hover_text(&line.raw);
                if response.clicked() {
                    picked = target.clone();
                }
                if target.is_some() {
                    response.on_hover_cursor(egui::CursorIcon::PointingHand);
                }
            }
        });
        // A wheel or drag upward lets go of the tail; reaching the bottom
        // again takes it back.
        let bottom = (output.content_size.y - output.inner_rect.height()).max(0.0);
        let scrolled_up = ui.rect_contains_pointer(output.inner_rect)
            && ui.input(|i| i.smooth_scroll_delta.y > 0.5);
        let log = &mut self.loom.insights.log;
        if follow && scrolled_up {
            log.follow = false;
        } else if !follow
            && output.state.offset.y >= bottom - 2.0
            && ui.input(|i| i.smooth_scroll_delta.y < -0.5)
        {
            log.follow = true;
        }
        if let Some(kind) = flip {
            if !log.hidden.remove(&kind) {
                log.hidden.insert(kind);
            }
        }
        if let Some(key) = picked {
            self.loom_select(key);
        }
    }
}

/// The turn-length distribution: a column per bin, answered at its foot and
/// failed above it, its total on its cap.
fn histogram(ui: &mut egui::Ui, k: Ink, rect: Rect, stats: &Stats) {
    let painter = ui.painter_at(rect.expand(1.0));
    let note = if stats.measured == 0 {
        "no measured turn".to_string()
    } else {
        format!("{} measured", stats.measured)
    };
    let body = card(&painter, k, rect, "Turn length", &note);
    if stats.measured == 0 {
        empty_note(
            &painter,
            k,
            body,
            "No turn in this scope came back with both its start and its end in the chronicle.",
        );
        return;
    }
    // The legend, top right of the body.
    let mut right = Pos2::new(body.right(), body.top() + 5.0);
    right.x = key(
        &painter,
        k,
        right,
        |p, r| {
            p.rect_filled(r, 2.0, k.danger);
        },
        "failed",
    );
    key(
        &painter,
        k,
        right,
        |p, r| {
            p.rect_filled(r, 2.0, k.success());
        },
        "answered",
    );
    let plot = Rect::from_min_max(
        Pos2::new(body.left(), body.top() + 26.0),
        Pos2::new(body.right(), body.bottom() - 18.0),
    );
    let max = stats
        .bins
        .iter()
        .map(|b| b.total())
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    let slot = plot.width() / 7.0;
    let bar = (slot * 0.62).min(30.0);
    painter.hline(plot.x_range(), plot.bottom(), Stroke::new(1.0, k.rule));
    let response = ui.interact(plot, ui.id().with("loom-insight-hist"), Sense::hover());
    let hovered = response
        .hover_pos()
        .map(|p| (((p.x - plot.left()) / slot) as usize).min(6));
    for (n, bin) in stats.bins.iter().enumerate() {
        let cx = plot.left() + slot * (n as f32 + 0.5);
        painter.text(
            Pos2::new(cx, plot.bottom() + 9.0),
            Align2::CENTER_CENTER,
            BIN_LABELS[n],
            FontId::monospace(10.0),
            k.mid,
        );
        if hovered == Some(n) {
            painter.rect_filled(
                Rect::from_center_size(
                    Pos2::new(cx, plot.center().y),
                    Vec2::new(slot - 2.0, plot.height()),
                ),
                4.0,
                blend(k.ground, k.fill, 0.6),
            );
        }
        let total = bin.total();
        if total == 0 {
            continue;
        }
        let h = |n: usize| (plot.height() - 16.0) * n as f32 / max;
        let x = cx - bar * 0.5;
        let done_h = h(bin.done);
        let failed_h = h(bin.failed);
        let mut top = plot.bottom();
        if bin.done > 0 {
            let r = Rect::from_min_max(Pos2::new(x, top - done_h), Pos2::new(x + bar, top));
            let round = if bin.failed == 0 {
                egui::Rounding {
                    nw: 3.0,
                    ne: 3.0,
                    sw: 0.0,
                    se: 0.0,
                }
            } else {
                egui::Rounding::ZERO
            };
            painter.rect_filled(r, round, k.success());
            top = r.top();
        }
        if bin.failed > 0 {
            // A surface gap between the two parts of the stack.
            let gap = if bin.done > 0 { 2.0 } else { 0.0 };
            let r = Rect::from_min_max(
                Pos2::new(x, top - gap - failed_h.max(2.0)),
                Pos2::new(x + bar, top - gap),
            );
            painter.rect_filled(
                r,
                egui::Rounding {
                    nw: 3.0,
                    ne: 3.0,
                    sw: 0.0,
                    se: 0.0,
                },
                k.danger,
            );
            top = r.top();
        }
        painter.text(
            Pos2::new(cx, top - 7.0),
            Align2::CENTER_CENTER,
            total.to_string(),
            FontId::monospace(10.5),
            k.ink,
        );
    }
    if let Some(n) = hovered {
        let bin = stats.bins[n];
        response.on_hover_text_at_pointer(format!(
            "{} · {} · {} answered · {} failed ({})",
            BIN_LABELS[n],
            counted(bin.total(), "turn", "turns"),
            bin.done,
            bin.failed,
            percent(bin.failed, bin.total())
        ));
    }
}

/// Throughput by local hour: a row per Aeon (or Archon, or Angel), a cell per
/// hour of the day, deeper for more turns finished. A corner mark says some
/// of them failed; a hollow cell is an hour the window never touched.
fn heatmap(ui: &mut egui::Ui, k: Ink, rect: Rect, stats: &Stats) -> Option<Key> {
    let painter = ui.painter_at(rect.expand(1.0));
    let total: usize = stats
        .heat
        .iter()
        .flat_map(|r| r.hours.iter())
        .map(|s| s.total())
        .sum();
    let body = card(
        &painter,
        k,
        rect,
        "Throughput by hour",
        &format!(
            "turns finished per {}, local time",
            stats.heat_by.to_lowercase()
        ),
    );
    if total == 0 {
        empty_note(
            &painter,
            k,
            body,
            "No turn finished in this scope and window, so there is no hour to count.",
        );
        return None;
    }
    // The legend: the ramp, the failure mark, the hollow hour.
    let max = stats
        .heat
        .iter()
        .flat_map(|r| r.hours.iter())
        .map(|s| s.total())
        .max()
        .unwrap_or(1)
        .max(1);
    let shade = |n: usize| {
        blend(
            blend(k.ground, k.secondary, 0.14),
            k.secondary,
            (n as f32 / max as f32).sqrt(),
        )
    };
    let mut right = Pos2::new(body.right(), body.top() + 5.0);
    right.x = key(
        &painter,
        k,
        right,
        |p, r| {
            p.rect_stroke(r.shrink(0.5), 2.0, Stroke::new(1.0, k.rule));
        },
        "outside window",
    );
    right.x = key(
        &painter,
        k,
        right,
        |p, r| {
            p.rect_filled(r, 2.0, k.fill);
            failure_mark(p, r, k.danger);
        },
        "some failed",
    );
    let ramp = Rect::from_min_max(
        Pos2::new(right.x - 60.0, right.y - 4.0),
        Pos2::new(right.x, right.y + 4.0),
    );
    for i in 0..12 {
        let part = Rect::from_min_size(
            Pos2::new(ramp.left() + i as f32 * 5.0, ramp.top()),
            Vec2::new(5.0, ramp.height()),
        );
        painter.rect_filled(part, 0.0, shade((max * (i + 1)).div_ceil(12)));
    }
    painter.text(
        Pos2::new(ramp.left() - 4.0, right.y),
        Align2::RIGHT_CENTER,
        "1",
        FontId::monospace(9.5),
        k.mid,
    );
    painter.text(
        Pos2::new(ramp.right() + 4.0, right.y),
        Align2::LEFT_CENTER,
        max.to_string(),
        FontId::monospace(9.5),
        k.mid,
    );
    let label_w = 112.0;
    let grid = Rect::from_min_max(
        Pos2::new(body.left() + label_w, body.top() + 24.0),
        Pos2::new(body.right() - 40.0, body.bottom() - 16.0),
    );
    let cell_w = grid.width() / 24.0;
    let rows = stats.heat.len().max(1);
    let cell_h = (grid.height() / rows as f32).min(22.0);
    let response = ui.interact(grid, ui.id().with("loom-insight-heat"), Sense::click());
    let mut hover: Option<(usize, usize)> = None;
    if let Some(p) = response.hover_pos() {
        let col = ((p.x - grid.left()) / cell_w) as usize;
        let row = ((p.y - grid.top()) / cell_h) as usize;
        if col < 24 && row < stats.heat.len() {
            hover = Some((row, col));
        }
    }
    for (r, row) in stats.heat.iter().enumerate() {
        let y = grid.top() + r as f32 * cell_h;
        painter.text(
            Pos2::new(body.left(), y + cell_h * 0.5),
            Align2::LEFT_CENTER,
            clip(&row.label, 16),
            FontId::proportional(11.5),
            if hover.is_some_and(|h| h.0 == r) {
                k.ink
            } else {
                k.mid
            },
        );
        let sum: usize = row.hours.iter().map(|s| s.total()).sum();
        painter.text(
            Pos2::new(body.right(), y + cell_h * 0.5),
            Align2::RIGHT_CENTER,
            sum.to_string(),
            FontId::monospace(10.5),
            k.ink,
        );
        for (h, split) in row.hours.iter().enumerate() {
            let cell = Rect::from_min_size(
                Pos2::new(grid.left() + h as f32 * cell_w, y),
                Vec2::new(cell_w, cell_h),
            )
            .shrink(1.0);
            if !stats.covered[h] {
                painter.rect_stroke(
                    cell.shrink(0.5),
                    2.0,
                    Stroke::new(1.0, blend(k.ground, k.rule, 0.7)),
                );
            } else if split.total() == 0 {
                painter.rect_filled(cell, 2.0, k.fill);
            } else {
                painter.rect_filled(cell, 2.0, shade(split.total()));
                if split.failed > 0 {
                    failure_mark(&painter, cell, k.danger);
                }
            }
            if hover == Some((r, h)) {
                painter.rect_stroke(cell.expand(1.0), 2.0, Stroke::new(1.5, k.ink));
            }
        }
    }
    for h in (0..24).step_by(3) {
        painter.text(
            Pos2::new(
                grid.left() + (h as f32 + 0.5) * cell_w,
                grid.top() + rows as f32 * cell_h + 8.0,
            ),
            Align2::CENTER_CENTER,
            format!("{h:02}"),
            FontId::monospace(10.0),
            k.mid,
        );
    }
    if let Some((r, h)) = hover {
        let row = &stats.heat[r];
        let split = row.hours[h];
        let text = if stats.covered[h] {
            format!(
                "{} · {h:02}:00–{:02}:00 · {}{}",
                row.label,
                (h + 1) % 24,
                counted(split.total(), "turn", "turns"),
                if split.failed > 0 {
                    format!(", {} failed", split.failed)
                } else {
                    String::new()
                }
            )
        } else {
            format!("{} · {h:02}:00 is outside the window", row.label)
        };
        let clicked = response.clicked();
        response.on_hover_text_at_pointer(text);
        if clicked {
            return row.key.clone();
        }
    }
    None
}

/// Which ranked table.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Table {
    Slowest,
    Failing,
    Busiest,
    Models,
}

/// One ranked table in a card: rows that select what they name, each with
/// its figure and a bar against the table's largest.
fn ranked(
    ui: &mut egui::Ui,
    k: Ink,
    rect: Rect,
    table: Table,
    stats: &Stats,
    selected: Option<&Key>,
) -> Option<Key> {
    let painter = ui.painter_at(rect.expand(1.0));
    let (title, note) = match table {
        Table::Slowest => ("Slowest Archons", "median turn · turns"),
        Table::Failing => ("Most failing Angels", "failed / finished"),
        Table::Busiest => ("Busiest Angels", "turns finished"),
        Table::Models => ("Instruments", "turns · success · median"),
    };
    let body = card(&painter, k, rect, title, note);
    // (key, name, home, figure, bar 0–1, bar colour, tooltip)
    type Line = (Option<Key>, String, String, String, f32, Color32, String);
    let lines: Vec<Line> = match table {
        Table::Slowest => {
            let rows: Vec<&Rank> = stats
                .archons
                .iter()
                .filter(|r| r.median.is_some())
                .take(RANKED)
                .collect();
            let max = rows
                .iter()
                .filter_map(|r| r.median)
                .max()
                .unwrap_or(1)
                .max(1) as f32;
            rows.iter()
                .map(|r| {
                    let m = r.median.unwrap_or(0);
                    (
                        Some(r.key.clone()),
                        r.name.clone(),
                        r.home.clone(),
                        format!("{} · {}", length(m), r.turns),
                        m as f32 / max,
                        k.secondary,
                        format!(
                            "{} in {}: median turn {} over {}",
                            r.name,
                            r.home,
                            length(m),
                            counted(r.turns, "finished turn", "finished turns")
                        ),
                    )
                })
                .collect()
        }
        Table::Failing => {
            let mut rows: Vec<&Rank> = stats.angels.iter().filter(|r| r.failed > 0).collect();
            rows.sort_by(|a, b| {
                b.failure_rate()
                    .total_cmp(&a.failure_rate())
                    .then_with(|| b.failed.cmp(&a.failed))
                    .then_with(|| a.name.cmp(&b.name))
            });
            rows.into_iter()
                .take(RANKED)
                .map(|r| {
                    (
                        Some(r.key.clone()),
                        r.name.clone(),
                        r.home.clone(),
                        format!(
                            "{} / {} · {}",
                            r.failed,
                            r.turns,
                            percent(r.failed, r.turns)
                        ),
                        r.failure_rate(),
                        k.danger,
                        format!(
                            "{} in {}: {} of {} finished turns failed",
                            r.name, r.home, r.failed, r.turns
                        ),
                    )
                })
                .collect()
        }
        Table::Busiest => {
            let rows: Vec<&Rank> = stats.angels.iter().take(RANKED).collect();
            let max = rows.first().map_or(1, |r| r.turns).max(1) as f32;
            rows.iter()
                .map(|r| {
                    (
                        Some(r.key.clone()),
                        r.name.clone(),
                        r.home.clone(),
                        r.turns.to_string(),
                        r.turns as f32 / max,
                        k.secondary,
                        format!(
                            "{} in {}: {}, {} failed{}",
                            r.name,
                            r.home,
                            counted(r.turns, "turn", "turns"),
                            r.failed,
                            r.median
                                .map_or(String::new(), |m| format!(", median {}", length(m)))
                        ),
                    )
                })
                .collect()
        }
        Table::Models => stats
            .models
            .iter()
            .take(RANKED)
            .map(|m| {
                let total = m.split.total();
                (
                    None,
                    m.model.clone(),
                    counted(m.angels, "Angel", "Angels"),
                    format!(
                        "{total} · {} · {}",
                        percent(m.split.done, total),
                        m.median.map_or("—".into(), length)
                    ),
                    if total == 0 {
                        0.0
                    } else {
                        m.split.done as f32 / total as f32
                    },
                    k.success(),
                    format!(
                        "{} · held by {} · {} finished, {} answered, {} failed{}",
                        m.model,
                        counted(m.angels, "Angel", "Angels"),
                        total,
                        m.split.done,
                        m.split.failed,
                        m.median
                            .map_or(String::new(), |l| format!(", median {}", length(l)))
                    ),
                )
            })
            .collect(),
    };
    if lines.is_empty() {
        let text = match table {
            Table::Slowest => "No Archon has a turn with both ends recorded in this window.",
            Table::Failing => "No Angel failed a turn in this window.",
            Table::Busiest => "No Angel finished a turn in this window.",
            Table::Models => "No Angel in scope names a model.",
        };
        empty_note(&painter, k, body, text);
        return None;
    }
    let mut picked = None;
    let row_h = 24.0;
    for (n, (key, name, home, figure, bar, colour, tip)) in lines.into_iter().enumerate() {
        let row = Rect::from_min_size(
            Pos2::new(body.left() - 6.0, body.top() + n as f32 * row_h),
            Vec2::new(body.width() + 12.0, row_h),
        );
        let response = ui.interact(
            row,
            ui.id().with(("loom-insight-rank", table as u8, n)),
            if key.is_some() {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if key.is_some() && key.as_ref() == selected {
            painter.rect_filled(row, 4.0, k.wash(State::Info));
            painter.rect_filled(
                Rect::from_min_size(
                    row.left_top() + Vec2::new(0.0, 5.0),
                    Vec2::new(2.0, row_h - 10.0),
                ),
                1.0,
                k.focus(),
            );
        } else if response.hovered() {
            painter.rect_filled(row, 4.0, blend(k.ground, k.fill, 0.7));
        }
        let y = row.center().y - 2.0;
        let fig = painter.layout_no_wrap(figure, FontId::monospace(10.5), k.ink);
        let fig_x = body.right() - fig.size().x;
        let name_room = ((fig_x - body.left() - 10.0) / 6.4).max(4.0) as usize;
        let name_g =
            painter.layout_no_wrap(clip(&name, name_room), FontId::proportional(12.0), k.ink);
        let name_w = name_g.size().x;
        painter.galley(
            Pos2::new(body.left(), y - name_g.size().y * 0.5),
            name_g,
            k.ink,
        );
        let home_room = ((fig_x - body.left() - name_w - 18.0) / 5.8).max(0.0) as usize;
        if home_room > 3 {
            painter.text(
                Pos2::new(body.left() + name_w + 6.0, y),
                Align2::LEFT_CENTER,
                clip(&home, home_room),
                FontId::proportional(11.0),
                k.faint,
            );
        }
        painter.galley(Pos2::new(fig_x, y - fig.size().y * 0.5), fig, k.ink);
        // The bar under the row: its share of the table's largest.
        let track = Rect::from_min_size(
            Pos2::new(body.left(), row.bottom() - 5.0),
            Vec2::new(body.width(), 2.0),
        );
        painter.rect_filled(track, 1.0, blend(k.ground, k.rule, 0.6));
        painter.rect_filled(
            Rect::from_min_size(
                track.min,
                Vec2::new(track.width() * bar.clamp(0.0, 1.0), 2.0),
            ),
            1.0,
            colour,
        );
        let clicked = response.clicked();
        let response = response.on_hover_text(tip);
        if key.is_some() {
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        if clicked {
            picked = key;
        }
    }
    picked
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::arrange::ClipKey;
    use super::super::{Aeon, Angel, Archon};
    use super::*;

    fn angel(god: &str, id: u64, model: &str, cell: Cell) -> Angel {
        Angel {
            key: Key::Being(god.into(), id),
            id,
            name: format!("Angel {id}"),
            task: String::new(),
            model: model.into(),
            status: String::new(),
            cell,
            manager: false,
            boss: None,
            program: false,
            permanent: false,
            queued: 0,
            spend: Usage::default(),
        }
    }

    fn model() -> Model {
        let archon = |id: &str, angels: Vec<Angel>| Archon {
            key: Key::God(id.into()),
            id: id.into(),
            name: format!("Archon {id}"),
            universe: "u".into(),
            root: PathBuf::new(),
            auto: false,
            held: false,
            programs: Vec::new(),
            angels,
            spend: Usage::default(),
        };
        Model {
            aeons: vec![Aeon {
                key: Key::Universe("u".into()),
                id: "u".into(),
                name: "Aeon".into(),
                archons: vec![
                    archon(
                        "a",
                        vec![
                            angel("a", 1, "m1", Cell::Idle),
                            angel("a", 2, "m2", Cell::Working),
                        ],
                    ),
                    archon("b", vec![angel("b", 1, "m1", Cell::Idle)]),
                ],
                spend: Usage::default(),
            }],
            stamp: 1,
        }
    }

    fn fact(at: u64, verb: &str) -> Fact {
        Fact {
            at,
            universe: "u".into(),
            god: "a".into(),
            subject: "1".into(),
            verb: verb.into(),
            object: String::new(),
            weight: 1,
            text: String::new(),
        }
    }

    fn turn(god: &str, being: u64, start: u64, minutes: f64, outcome: Outcome) -> Clip {
        let end = start + (minutes * MINUTE as f64) as u64;
        Clip {
            key: ClipKey {
                god: god.into(),
                being: Some(being),
                start,
            },
            aeon: "u".into(),
            end: (outcome != Outcome::Open).then_some(end),
            outcome,
            opened: Some(fact(start, "dispatched")),
            closed: (outcome != Outcome::Open).then(|| {
                fact(
                    end,
                    if outcome == Outcome::Failed {
                        "failed"
                    } else {
                        "answered"
                    },
                )
            }),
        }
    }

    const T0: u64 = 1_790_000_000_000;

    #[test]
    fn medians_and_percentiles_are_measured_values() {
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[5]), Some(5));
        assert_eq!(median(&[1, 3, 9]), Some(3));
        assert_eq!(median(&[1, 3, 5, 9]), Some(4));
        let ten: Vec<u64> = (1..=10).collect();
        assert_eq!(percentile(&ten, 0.9), Some(9));
        assert_eq!(percentile(&ten, 1.0), Some(10));
        assert_eq!(percentile(&[7], 0.9), Some(7));
        assert_eq!(percentile(&[], 0.9), None);
    }

    #[test]
    fn turn_lengths_fall_in_their_bins() {
        assert_eq!(bin_of(30_000), 0);
        assert_eq!(bin_of(MINUTE), 1);
        assert_eq!(bin_of(2 * MINUTE - 1), 1);
        assert_eq!(bin_of(2 * MINUTE), 2);
        assert_eq!(bin_of(7 * MINUTE), 3);
        assert_eq!(bin_of(15 * MINUTE), 4);
        assert_eq!(bin_of(39 * MINUTE), 5);
        assert_eq!(bin_of(90 * MINUTE), 6);
    }

    #[test]
    fn a_scope_measures_only_its_turns() {
        let model = model();
        let clips = vec![
            turn("a", 1, T0, 0.5, Outcome::Done),
            turn("a", 1, T0 + 10 * MINUTE, 3.0, Outcome::Done),
            turn("a", 2, T0 + 20 * MINUTE, 12.0, Outcome::Failed),
            turn("a", 2, T0 + 40 * MINUTE, 45.0, Outcome::Done),
            turn("b", 1, T0 + 5 * MINUTE, 1.5, Outcome::Failed),
            // Opened in the window, never closed, its Angel idle: no end.
            turn("a", 1, T0 + 30 * MINUTE, 0.0, Outcome::Open),
            // Running now: its Angel is at work.
            turn("a", 2, T0 + 100 * MINUTE, 0.0, Outcome::Open),
            // Finished after the window: not counted.
            turn("a", 1, T0 + 200 * MINUTE, 2.0, Outcome::Done),
        ];
        let facts: Vec<Fact> = (0..30).map(|n| fact(T0 + n * MINUTE, "answered")).collect();
        let whole = Scope {
            from: T0,
            to: T0 + 120 * MINUTE,
            archon: None,
        };
        let stats = measure(&model, &clips, &facts, &whole);
        assert_eq!(stats.finished, Split { done: 3, failed: 2 });
        assert_eq!(stats.unended, 1);
        assert_eq!(stats.live, 1);
        assert_eq!(stats.measured, 5);
        // Lengths 0.5, 1.5, 3, 12, 45 minutes.
        assert_eq!(stats.median, Some(3 * MINUTE));
        assert_eq!(stats.p90, Some(45 * MINUTE));
        assert_eq!(stats.bins[0], Split { done: 1, failed: 0 });
        assert_eq!(stats.bins[1], Split { done: 0, failed: 1 });
        assert_eq!(stats.bins[2], Split { done: 1, failed: 0 });
        assert_eq!(stats.bins[4], Split { done: 0, failed: 1 });
        assert_eq!(stats.bins[6], Split { done: 1, failed: 0 });
        assert_eq!(stats.events, 30);
        assert_eq!(
            stats.heat_by, "Archon",
            "one Aeon: its Archons are the rows"
        );
        let cells: usize = stats
            .heat
            .iter()
            .flat_map(|r| r.hours.iter())
            .map(|s| s.total())
            .sum();
        assert_eq!(cells, 5, "every finished turn lands in one hour");
        // Slowest Archon first: a's median of 0.5, 3, 12, 45 is 7.5 minutes.
        assert_eq!(stats.archons[0].key, Key::God("a".into()));
        assert_eq!(stats.archons[0].median, Some(450_000));
        // Busiest Angel: both of a's have two; the failing one is b's 1/1.
        assert_eq!(stats.angels[0].turns, 2);
        let failing = stats
            .angels
            .iter()
            .find(|r| r.key == Key::Being("b".into(), 1))
            .unwrap();
        assert_eq!((failing.failed, failing.turns), (1, 1));
        // Instruments: m1 held by a/1 and b/1, m2 by a/2.
        let m1 = stats.models.iter().find(|m| m.model == "m1").unwrap();
        assert_eq!((m1.angels, m1.split), (2, Split { done: 2, failed: 1 }));
        let m2 = stats.models.iter().find(|m| m.model == "m2").unwrap();
        assert_eq!((m2.angels, m2.split), (1, Split { done: 1, failed: 1 }));

        let one = Scope {
            archon: Some("b".into()),
            ..whole
        };
        let stats = measure(&model, &clips, &facts, &one);
        assert_eq!(stats.finished, Split { done: 0, failed: 1 });
        assert_eq!(stats.events, 0, "b wrote nothing in the facts");
        assert_eq!(stats.heat_by, "Angel");
        assert_eq!(stats.models.len(), 1, "only b's instrument");
    }

    #[test]
    fn an_empty_scope_says_nothing_was_measured() {
        let stats = measure(
            &model(),
            &[],
            &[],
            &Scope {
                from: T0,
                to: T0 + MINUTE,
                archon: None,
            },
        );
        assert_eq!(stats.finished.total(), 0);
        assert_eq!(stats.median, None);
        assert_eq!(stats.p90, None);
        assert!(stats.archons.is_empty() && stats.angels.is_empty());
        assert_eq!(
            stats.models.len(),
            2,
            "instruments held are listed even with no turns"
        );
    }

    #[test]
    fn log_lines_are_read_into_their_parts() {
        let line = parse("1790000000123 take kenoma-0/12: Reconcile the ledger: today");
        assert_eq!(line.at, Some(1_790_000_000_123));
        assert_eq!(line.kind, Kind::Take);
        assert_eq!(line.god.as_deref(), Some("kenoma-0"));
        assert_eq!(line.being.as_deref(), Some("12"));
        assert_eq!(line.text, "Reconcile the ledger: today");

        let line = parse("1790000000123 failed origin-1/3: openrouter: bad json\n");
        assert_eq!(
            (line.kind, line.god.as_deref(), line.being.as_deref()),
            (Kind::Failed, Some("origin-1"), Some("3"))
        );
        assert_eq!(line.text, "openrouter: bad json");

        let line = parse("1790000000123 skip origin-1: god is held open");
        assert_eq!(
            (line.kind, line.god.as_deref(), line.being),
            (Kind::Skip, Some("origin-1"), None)
        );

        let line = parse("1790000000123 pass ends: 4 turn(s) run");
        assert_eq!((line.kind, line.god.as_ref()), (Kind::Pass, None));
        assert_eq!(line.text, "ends: 4 turn(s) run");

        let line = parse("1790000000123 joins pass: ledger-2");
        assert_eq!(
            (line.kind, line.god.as_deref()),
            (Kind::Pass, Some("ledger-2"))
        );

        let line = parse("1790000000123 served-set write failed: disk full");
        assert_eq!((line.kind, line.god.as_ref()), (Kind::Other, None));

        let line = parse("1790000000123 decay dropped 2 duplicate charge(s) in ledger-2");
        assert_eq!(line.kind, Kind::Sweep);
        assert_eq!(line.god, None);
    }

    #[test]
    fn malformed_log_lines_are_kept_whole() {
        for raw in [
            "",
            "garbage",
            "12 take a/1: too short a stamp",
            "notanumber take a/1: x",
            "1790000000123",
        ] {
            let line = parse(raw);
            if raw == "1790000000123" {
                assert_eq!(line.at, None, "a stamp with nothing after it is not a line");
            }
            assert_eq!(line.raw, raw);
            assert_eq!(line.kind, Kind::Other);
            assert_eq!(line.god, None);
        }
        // A target with a space in it is text, not a God.
        let line = parse("1790000000123 take some words: here");
        assert_eq!(line.god, None);
        assert_eq!(line.text, "some words: here");
    }

    #[test]
    fn the_tail_reads_only_what_was_appended() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-loom-tail-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dispatch.log");
        let mut tail = Tailer::new(path.clone());
        assert_eq!(
            tail.poll(),
            Poll {
                missing: true,
                reset: false,
                lines: vec![]
            }
        );

        std::fs::write(&path, "1 one\n2 two\n3 thr").unwrap();
        let poll = tail.poll();
        assert!(!poll.missing && !poll.reset);
        assert_eq!(
            poll.lines,
            vec!["1 one", "2 two"],
            "the unfinished line waits"
        );

        let append = |text: &str| {
            use std::io::Write;
            std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap()
                .write_all(text.as_bytes())
                .unwrap();
        };
        append("ee\n4 four\n");
        assert_eq!(tail.poll().lines, vec!["3 three", "4 four"]);
        assert_eq!(tail.poll(), Poll::default(), "nothing new, nothing read");

        // Cut short: everything read before is gone; read from the top.
        std::fs::write(&path, "5 five\n").unwrap();
        let poll = tail.poll();
        assert!(poll.reset);
        assert_eq!(poll.lines, vec!["5 five"]);

        // Replaced by a new, longer file: a new file, read from the top.
        let fresh = dir.join("fresh");
        std::fs::write(&fresh, "6 six\n7 seven\n8 eight\n9 nine\n").unwrap();
        std::fs::rename(&fresh, &path).unwrap();
        let poll = tail.poll();
        if cfg!(unix) {
            assert!(poll.reset);
            assert_eq!(poll.lines, vec!["6 six", "7 seven", "8 eight", "9 nine"]);
        }

        // Removed: said, and what was read is dropped.
        std::fs::remove_file(&path).unwrap();
        let poll = tail.poll();
        assert!(poll.missing && poll.reset);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_long_log_is_joined_at_its_end() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-loom-long-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dispatch.log");
        let line = format!("1790000000000 take a/1: {}\n", "x".repeat(200));
        let count = (LOG_FIRST_READ as usize / line.len()) * 2;
        std::fs::write(&path, line.repeat(count)).unwrap();
        let lines = Tailer::new(path).poll().lines;
        assert!(
            lines.len() < count && lines.len() >= count / 2 - 1,
            "{} of {count}",
            lines.len()
        );
        assert!(
            lines.iter().all(|l| l.len() == line.len() - 1),
            "no line cut by the jump"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Insights and the Log drawn alone, at the panel sizes a person drags
    /// them to, in both themes — PNGs when KAOS_SKY_SHOTS names a directory.
    #[test]
    fn insights_shots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for light in [false, true] {
            for (name, size, whole, log) in [
                ("insights-archon", Vec2::new(1040.0, 640.0), false, false),
                ("insights-whole", Vec2::new(1400.0, 600.0), true, false),
                ("insights-narrow", Vec2::new(700.0, 420.0), false, false),
                ("insights-short", Vec2::new(1040.0, 200.0), false, false),
                ("log-tall", Vec2::new(1040.0, 420.0), false, true),
            ] {
                let store = std::env::temp_dir().join(format!(
                    "kaos-insight-shot-{}-{}",
                    std::process::id(),
                    now_ms()
                ));
                std::fs::create_dir_all(&store).unwrap();
                let mut studio = Studio::open_in(store.clone());
                if log {
                    fixture_log(&studio.open.root);
                }
                let ink = Ink::in_mode(light);
                let ctx = crate::test_context();
                crate::theme::install_theme(&ctx, ink);
                crate::theme::install_fonts(&ctx);
                let mut atlas = crate::multiverse::shot::Atlas::default();
                for n in 0..12 {
                    super::super::tests::populate(&mut studio, &store);
                    if n == 2 {
                        studio.loom_select(Key::God("kenoma-0".into()));
                        studio.loom.insights.whole = whole;
                    }
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                            time: Some(1.0 + n as f64 * 0.1),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default()
                                .frame(
                                    egui::Frame::none()
                                        .fill(ink.chrome)
                                        .inner_margin(egui::Margin::symmetric(14.0, 8.0)),
                                )
                                .show(ctx, |ui| {
                                    let open = studio.open.id.clone();
                                    studio.loom.refresh(
                                        &open,
                                        &studio.universes,
                                        &studio.world,
                                        &studio.grove,
                                        None,
                                    );
                                    if log {
                                        studio.loom_log(ui, ink);
                                    } else {
                                        studio.loom_insights(ui, ink);
                                    }
                                });
                        },
                    );
                    atlas.absorb(&output);
                    if n == 11 {
                        crate::multiverse::shot::rasterise(&ctx, output, ink, &atlas)
                            .save_png(dir.join(format!(
                                "{name}-{}.png",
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

    /// A dispatch log for the shots, at the path the Log tab reads under the
    /// test store, naming the fixture's Gods and one from elsewhere.
    pub(crate) fn fixture_log(registry_root: &Path) {
        let path = log_path(registry_root);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let now = now_ms();
        let mut text = String::new();
        let mut at = now - 60 * MINUTE;
        let gods = [
            "origin-0",
            "kenoma-0",
            "kenoma-1",
            "ledger-2",
            "elsewhere-9",
        ];
        for n in 0..90u64 {
            at += 20_000 + (n * 7_919) % 17_000;
            let god = gods[(n as usize * 3) % gods.len()];
            let being = 10 + n % 4;
            let line = match n % 11 {
                0 => "pass begins (within \"kenoma\")".to_string(),
                1 => format!("joins pass: {god}"),
                2 | 5 => format!(
                    "take {god}/{being}: Reconcile the ledger against yesterday's settlements"
                ),
                3 | 6 => format!(
                    "answered {god}/{being}: Reconciled 412 rows; 3 mismatches flagged for review"
                ),
                4 => format!(
                    "failed {god}/{being}: openrouter: bad json: timed out reading response"
                ),
                7 => format!("requeue {god}/{being}: transient failure, one attempt per pass"),
                8 => format!("mail {god}: 2 letter(s) delivered"),
                9 => format!("skip {god}: god is held open"),
                _ => format!("rites {god}: 1 applied"),
            };
            text.push_str(&format!("{at} {line}\n"));
        }
        text.push_str(&format!("{} pass ends: 6 turn(s) run\n", now - 20_000));
        std::fs::write(path, text).unwrap();
    }
}
