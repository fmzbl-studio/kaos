//! Monitor: the Pleroma live, as a wall of meters.
//!
//! Insights measures a stretch of the chronicle after the fact; the Monitor
//! watches it happen. Its window slides with now — the last fifteen minutes,
//! hour, six hours or day — and every panel is read again each second: the
//! headline figures with their trends, the throughput of the chronicle by
//! kind, how many voices were busy at once, the turns running this moment,
//! the failures as they land, the load on every Aeon, the models doing the
//! work, the background hosts and Abraxas's schedules — and time: the clock
//! map (every part's rate against the wall on a log2 axis, a row per Aeon,
//! what stands still hollow) and the cost of time (each Aeon's spend beside
//! the being-time its beings lived through the window).
//!
//! Every control on it is the real one. Retry is the Angel's retry order,
//! Pause and Stop are its pause and stop, Charge opens the charge, Hold is the
//! Archon's mute, Stop on a host stops that host, Cancel on a schedule cancels
//! it, and a click on a chart selects that stretch of time for the Events
//! panel. Hold view only stops the window sliding, so a person can read it; the
//! Pleroma goes on.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use kaos_core::tokens::Usage;
use kaos_universe::simulation::Key;

use super::arrange::{ClipKey, Outcome, HOUR, MINUTE};
use super::insights::{card, chip, empty_note, key as legend, length, percent, span};
use super::tempo::hatch;
use super::{
    clip, counted, now_ms, paint_cell, segmented, spent, Angel, Bottom, Cell, Counts, Model, Thread,
};
use crate::multiverse::{Ask, Request, Studio};
use crate::theme::{blend, Ink, State};

/// The windows the Monitor slides over.
pub(super) const WINDOWS: [(u64, &str, &str); 4] = [
    (15 * MINUTE, "15m", "The last fifteen minutes"),
    (HOUR, "1h", "The last hour"),
    (6 * HOUR, "6h", "The last six hours"),
    (24 * HOUR, "24h", "The last day"),
];
/// Columns in every chart, whatever the window.
const BINS: usize = 60;
/// How often the live figures are sampled.
const SAMPLE_EVERY: Duration = Duration::from_secs(2);
/// How long the samples are kept: the widest window.
const SAMPLES_KEPT: u64 = 24 * HOUR;
/// Rows a list card shows before it says how many more there are.
const ROWS: usize = 9;
const ROW: f32 = 26.0;
/// How often a host's log is looked at for its last line.
const TAIL_EVERY: Duration = Duration::from_secs(2);

/// One reading of the live figures: what the chronicle cannot say later.
#[derive(Clone, Copy, Debug)]
struct Sample {
    at: u64,
    counts: Counts,
    tokens: u64,
}

/// What the Monitor keeps between frames.
pub(crate) struct Monitor {
    pub(super) window: u64,
    /// The moment the window is pinned at while frozen.
    pub(super) frozen: Option<u64>,
    /// Only the selected Archon, rather than the whole Pleroma.
    pub(super) mine: bool,
    samples: VecDeque<Sample>,
    sampled: Option<Instant>,
    cache: Option<(Stamp, Arc<Board>)>,
    /// Each host's last log line, and when it was read.
    tails: HashMap<String, (Instant, String)>,
    /// The clock map and the cost of time, as last measured.
    time: Option<(TimeStamp, Arc<TimeBoard>)>,
}

impl Default for Monitor {
    fn default() -> Self {
        Self {
            window: HOUR,
            frozen: None,
            mine: false,
            samples: VecDeque::new(),
            sampled: None,
            cache: None,
            tails: HashMap::new(),
            time: None,
        }
    }
}

impl Monitor {
    /// Read the live figures, at most every two seconds; a day of them is
    /// kept, so the widest window has a trend from the moment Loom opened.
    pub(super) fn sample(&mut self, model: &Model) {
        if self.sampled.is_some_and(|at| at.elapsed() < SAMPLE_EVERY) {
            return;
        }
        self.sampled = Some(Instant::now());
        let spend = model.spend();
        let now = now_ms();
        self.samples.push_back(Sample {
            at: now,
            counts: model.counts(),
            tokens: spend.prompt + spend.output,
        });
        while self
            .samples
            .front()
            .is_some_and(|s| s.at + SAMPLES_KEPT < now)
        {
            self.samples.pop_front();
        }
    }

    /// The end of the window: now, or the frozen moment.
    pub(super) fn now(&self) -> u64 {
        self.frozen.unwrap_or_else(now_ms)
    }

    /// The last line a host wrote, read again every two seconds.
    fn tail(&mut self, id: &str, path: &std::path::Path) -> String {
        if let Some((at, line)) = self.tails.get(id) {
            if at.elapsed() < TAIL_EVERY {
                return line.clone();
            }
        }
        let line = last_line(path).unwrap_or_default();
        self.tails
            .insert(id.to_string(), (Instant::now(), line.clone()));
        line
    }
}

#[cfg(test)]
impl super::Loom {
    /// Pin a host's last log line, so a shot does not depend on the clock.
    pub(in crate::multiverse) fn monitor_tail_for_shot(&mut self, id: &str, line: &str) {
        self.monitor.tails.insert(
            id.to_string(),
            (
                Instant::now() + Duration::from_secs(3_600),
                line.to_string(),
            ),
        );
    }
}

/// The last non-empty line of a file, from its last few kilobytes.
fn last_line(path: &std::path::Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(4096))).ok()?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).ok()?;
    String::from_utf8_lossy(&tail)
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

/// What the board was measured from: it is measured again when any of it
/// moves, and at most once a second as the window slides.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Stamp {
    facts: usize,
    last: u64,
    clips: usize,
    model: u64,
    second: u64,
    window: u64,
    archon: Option<String>,
}

/// A turn running now.
#[derive(Clone, Debug)]
pub(super) struct Live {
    pub(super) clip: ClipKey,
    pub(super) angel: Angel,
    pub(super) archon: String,
    pub(super) aeon: String,
    pub(super) root: std::path::PathBuf,
    pub(super) universe: String,
}

/// A turn that came back failed.
#[derive(Clone, Debug)]
pub(super) struct Failure {
    pub(super) clip: ClipKey,
    pub(super) at: u64,
    pub(super) who: String,
    pub(super) archon: String,
    pub(super) text: String,
    /// The Angel, while it still exists and has not been retried since.
    pub(super) angel: Option<(u64, Cell)>,
    pub(super) root: std::path::PathBuf,
}

/// One Aeon's load over the window.
#[derive(Clone, Debug)]
pub(super) struct Load {
    pub(super) key: Key,
    pub(super) name: String,
    pub(super) events: usize,
    pub(super) done: usize,
    pub(super) failed: usize,
    pub(super) counts: Counts,
    pub(super) spend: Usage,
    pub(super) held: usize,
    pub(super) archons: Vec<String>,
}

/// One model's work over the window.
#[derive(Clone, Debug, Default)]
pub(super) struct Voice {
    pub(super) model: String,
    pub(super) voices: usize,
    pub(super) working: usize,
    pub(super) done: usize,
    pub(super) failed: usize,
    pub(super) lengths: Vec<u64>,
    pub(super) spend: Usage,
}

/// Everything the Monitor draws, measured once per stamp.
#[derive(Debug, Default)]
pub(super) struct Board {
    pub(super) from: u64,
    pub(super) to: u64,
    /// Chronicle events per column, by thread: work, outcome, failure, rite.
    pub(super) threads: Vec<[usize; 4]>,
    /// Turns that ended per column: answered, failed.
    pub(super) ended: Vec<(usize, usize)>,
    /// Turns running at once in each column.
    pub(super) busy: Vec<usize>,
    pub(super) events: usize,
    pub(super) done: usize,
    pub(super) failed: usize,
    pub(super) median: Option<u64>,
    pub(super) live: Vec<Live>,
    pub(super) failures: Vec<Failure>,
    pub(super) loads: Vec<Load>,
    pub(super) voices: Vec<Voice>,
}

fn thread_index(thread: Thread) -> usize {
    match thread {
        Thread::Work => 0,
        Thread::Outcome => 1,
        Thread::Failure => 2,
        Thread::Rite => 3,
    }
}

/// Measure the board over `[to - window, to]`, for one Archon or all.
pub(super) fn measure(
    model: &Model,
    clips: &[super::arrange::Clip],
    facts: &[kaos_universe::chronicle::Fact],
    to: u64,
    window: u64,
    archon: Option<&str>,
) -> Board {
    let from = to.saturating_sub(window);
    let bin = (window / BINS as u64).max(1);
    let column = |at: u64| ((at.saturating_sub(from)) / bin).min(BINS as u64 - 1) as usize;
    let mut board = Board {
        from,
        to,
        threads: vec![[0; 4]; BINS],
        ended: vec![(0, 0); BINS],
        busy: vec![0; BINS],
        ..Board::default()
    };
    let scoped = |god: &str| archon.is_none_or(|id| id == god);
    // Who each fact is about: an Archon's id or name, as the pairing reads it.
    let mut ids: HashMap<&str, &str> = HashMap::new();
    for found in model.aeons.iter().flat_map(|a| &a.archons) {
        ids.insert(found.id.as_str(), found.id.as_str());
        ids.insert(found.name.as_str(), found.id.as_str());
    }
    for fact in facts.iter().filter(|f| f.at >= from && f.at <= to) {
        if let Some(id) = archon {
            let god = ids
                .get(fact.god.as_str())
                .or_else(|| ids.get(fact.object.as_str()));
            if god != Some(&id) {
                continue;
            }
        }
        board.threads[column(fact.at)][thread_index(Thread::of(&fact.verb))] += 1;
        board.events += 1;
    }
    // Every Angel by its address, and whether it is at work.
    let mut angels: HashMap<(&str, u64), (&super::Archon, &Angel)> = HashMap::new();
    for found in model.aeons.iter().flat_map(|a| &a.archons) {
        for angel in &found.angels {
            angels.insert((found.id.as_str(), angel.id), (found, angel));
        }
    }
    let aeon_name = |id: &str| {
        model
            .aeons
            .iter()
            .find(|a| a.id == id)
            .map_or(id.to_string(), |a| a.name.clone())
    };
    let mut lengths: Vec<u64> = Vec::new();
    let mut by_model: HashMap<String, Voice> = HashMap::new();
    // The newest turn each Angel took: a failure is only retryable while it
    // is the Angel's latest.
    let mut latest: HashMap<(&str, u64), u64> = HashMap::new();
    for turn in clips {
        if let Some(being) = turn.key.being {
            let at = latest.entry((turn.key.god.as_str(), being)).or_default();
            *at = (*at).max(turn.start());
        }
    }
    let mut seen_live: HashSet<(String, u64)> = HashSet::new();
    for turn in clips.iter().rev() {
        if !scoped(&turn.key.god) {
            continue;
        }
        let found = turn
            .key
            .being
            .and_then(|b| angels.get(&(turn.key.god.as_str(), b)).copied());
        let working = found.is_some_and(|(_, a)| a.cell == Cell::Working);
        let live = turn.live(working);
        let end = turn.drawn_end(live, to);
        if end < from || turn.start() > to {
            continue;
        }
        // Busy: every column the turn overlaps.
        for c in column(turn.start().max(from))..=column(end.min(to)) {
            board.busy[c] += 1;
        }
        let model_name = found.map_or_else(String::new, |(_, a)| a.model.clone());
        if let Some(at) = turn.end {
            if at >= from && at <= to && turn.outcome != Outcome::Open {
                let failed = turn.outcome == Outcome::Failed;
                let entry = &mut board.ended[column(at)];
                if failed {
                    entry.1 += 1;
                    board.failed += 1;
                } else {
                    entry.0 += 1;
                    board.done += 1;
                }
                let took = at.saturating_sub(turn.start());
                if !failed {
                    lengths.push(took);
                }
                let voice = by_model.entry(model_name.clone()).or_default();
                if failed {
                    voice.failed += 1;
                } else {
                    voice.done += 1;
                    voice.lengths.push(took);
                }
                if failed && board.failures.len() < 60 {
                    let (archon_name, root) = model
                        .archon(&turn.key.god)
                        .map_or((turn.key.god.clone(), std::path::PathBuf::new()), |a| {
                            (a.name.clone(), a.root.clone())
                        });
                    let still = turn.key.being.is_some_and(|b| {
                        latest.get(&(turn.key.god.as_str(), b)) == Some(&turn.start())
                    });
                    board.failures.push(Failure {
                        clip: turn.key.clone(),
                        at,
                        who: found.map_or_else(
                            || {
                                turn.key
                                    .being
                                    .map_or("the lead".into(), |b| format!("agent {b}"))
                            },
                            |(_, a)| a.name.clone(),
                        ),
                        archon: archon_name,
                        text: turn
                            .closed
                            .as_ref()
                            .map_or_else(String::new, |f| f.text.clone()),
                        angel: found.filter(|_| still).map(|(_, a)| (a.id, a.cell)),
                        root,
                    });
                }
            }
        }
        if live {
            if let Some((owner, angel)) = found {
                if seen_live.insert((owner.id.clone(), angel.id)) {
                    board.live.push(Live {
                        clip: turn.key.clone(),
                        angel: angel.clone(),
                        archon: owner.name.clone(),
                        aeon: aeon_name(&owner.universe),
                        root: owner.root.clone(),
                        universe: owner.universe.clone(),
                    });
                }
            }
        }
    }
    board.live.sort_by_key(|l| l.clip.start);
    lengths.sort_unstable();
    board.median = super::insights::median(&lengths);
    // The load on every Aeon.
    for aeon in &model.aeons {
        let archons: Vec<&super::Archon> = aeon.archons.iter().filter(|a| scoped(&a.id)).collect();
        if archons.is_empty() {
            continue;
        }
        let ids: HashSet<&str> = archons.iter().map(|a| a.id.as_str()).collect();
        let events = facts
            .iter()
            .filter(|f| f.at >= from && f.at <= to && f.universe == aeon.id)
            .filter(|f| archon.is_none() || ids.contains(f.god.as_str()))
            .count();
        let (done, failed) = clips
            .iter()
            .filter(|c| ids.contains(c.key.god.as_str()))
            .filter_map(|c| {
                c.end
                    .filter(|at| *at >= from && *at <= to)
                    .map(|_| c.outcome)
            })
            .fold((0, 0), |(d, f), o| match o {
                Outcome::Done => (d + 1, f),
                Outcome::Failed => (d, f + 1),
                Outcome::Open => (d, f),
            });
        let mut counts = Counts::default();
        for angel in archons.iter().flat_map(|a| &a.angels) {
            counts.add(angel.cell);
        }
        board.loads.push(Load {
            key: aeon.key.clone(),
            name: aeon.name.clone(),
            events,
            done,
            failed,
            counts,
            spend: archons
                .iter()
                .fold(Usage::default(), |sum, a| sum + a.spend),
            held: archons.iter().filter(|a| a.held).count(),
            archons: archons.iter().map(|a| a.id.clone()).collect(),
        });
    }
    // The models at work, and what they did in the window.
    for found in model
        .aeons
        .iter()
        .flat_map(|a| &a.archons)
        .filter(|a| scoped(&a.id))
    {
        for angel in &found.angels {
            let voice = by_model.entry(angel.model.clone()).or_default();
            voice.voices += 1;
            voice.working += usize::from(angel.cell == Cell::Working);
            voice.spend = voice.spend + angel.spend;
        }
    }
    let mut voices: Vec<Voice> = by_model
        .into_iter()
        .map(|(model, mut voice)| {
            voice.model = model;
            voice.lengths.sort_unstable();
            voice
        })
        .collect();
    voices.sort_by(|a, b| {
        (b.working, b.done + b.failed, b.voices)
            .cmp(&(a.working, a.done + a.failed, a.voices))
            .then_with(|| a.model.cmp(&b.model))
    });
    board.voices = voices;
    board
}

/// What a click on the Monitor asked for, done after the frame.
enum Do {
    Select(Key),
    Clip(ClipKey),
    Time(u64, u64),
    Order(std::path::PathBuf, u64, &'static str),
    Charge {
        god: String,
        being: u64,
        label: String,
        universe: String,
    },
    Hold(Vec<String>),
    StopHost(String),
    StartHost,
    Cancel(String),
    Schedules(bool),
    RetryAll,
    ResumeAll,
    Browse(String),
}

/// A small text button on a painted card.
#[allow(clippy::too_many_arguments)]
fn mini(
    ui: &mut egui::Ui,
    k: Ink,
    rect: Rect,
    id: egui::Id,
    label: &str,
    tone: Color32,
    enabled: bool,
    tip: &str,
) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, id, sense).on_hover_text(tip);
    let hovered = enabled && response.hovered();
    let stroke = if !enabled {
        blend(k.chrome, k.rule, 0.7)
    } else if hovered {
        tone
    } else {
        k.control()
    };
    ui.painter().rect(
        rect,
        4.0,
        if hovered {
            blend(k.ground, tone, 0.12)
        } else {
            k.ground
        },
        Stroke::new(1.0, stroke),
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::monospace(10.0),
        if enabled {
            if hovered {
                tone
            } else {
                k.ink
            }
        } else {
            k.faint
        },
    );
    enabled
        && response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
}

/// A trend under a figure: a line over the columns, its area washed.
fn trend(painter: &egui::Painter, rect: Rect, series: &[Option<f32>], colour: Color32, k: Ink) {
    let peak = series.iter().flatten().fold(0.0f32, |m, v| m.max(*v));
    painter.hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(1.0, blend(k.ground, k.rule, 0.6)),
    );
    if peak <= 0.0 || series.len() < 2 {
        return;
    }
    let w = rect.width() / (series.len() - 1) as f32;
    let mut run: Vec<Pos2> = Vec::new();
    let flush = |run: &mut Vec<Pos2>| {
        if run.len() >= 2 {
            for pair in run.windows(2) {
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        pair[0],
                        pair[1],
                        Pos2::new(pair[1].x, rect.bottom()),
                        Pos2::new(pair[0].x, rect.bottom()),
                    ],
                    blend(k.ground, colour, 0.14),
                    Stroke::NONE,
                ));
            }
            painter.add(egui::Shape::line(run.clone(), Stroke::new(1.3, colour)));
        }
        run.clear();
    };
    for (n, value) in series.iter().enumerate() {
        match value {
            Some(v) => run.push(Pos2::new(
                rect.left() + w * n as f32,
                rect.bottom() - v / peak * rect.height(),
            )),
            None => flush(&mut run),
        }
    }
    flush(&mut run);
}

/// A headline figure as the Monitor lists it: its label, value and note, a
/// mark beside the value, its trend, and the trend's colour.
type Figure<'a> = (
    &'a str,
    String,
    String,
    Option<Color32>,
    Vec<Option<f32>>,
    Color32,
);

/// A headline figure with its trend across the window.
#[allow(clippy::too_many_arguments)]
fn figure(
    painter: &egui::Painter,
    k: Ink,
    rect: Rect,
    label: &str,
    value: &str,
    note: &str,
    mark: Option<Color32>,
    series: &[Option<f32>],
    colour: Color32,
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
    let shown = painter.text(
        Pos2::new(left, rect.top() + 36.0),
        Align2::LEFT_CENTER,
        value,
        kaos_system::ui::theme::semibold(20.0),
        k.ink,
    );
    if let Some(mark) = mark {
        painter.circle_filled(
            Pos2::new(shown.right() + 8.0, shown.center().y + 1.0),
            3.5,
            mark,
        );
    }
    painter.text(
        Pos2::new(left, rect.top() + 57.0),
        Align2::LEFT_CENTER,
        clip(note, room + 2),
        FontId::proportional(10.5),
        k.faint,
    );
    let area = Rect::from_min_max(
        Pos2::new(left, rect.top() + 68.0),
        Pos2::new(rect.right() - 12.0, rect.bottom() - 8.0),
    );
    trend(painter, area, series, colour, k);
}

/// Times under a chart: its start, its middle and its end.
fn axis(painter: &egui::Painter, k: Ink, area: Rect, from: u64, to: u64) {
    for (x, at, align) in [
        (area.left(), from, Align2::LEFT_TOP),
        (area.center().x, from + (to - from) / 2, Align2::CENTER_TOP),
        (area.right(), to, Align2::RIGHT_TOP),
    ] {
        let clock = crate::timestamp::millis(at);
        painter.text(
            Pos2::new(x, area.bottom() + 4.0),
            align,
            clock.get(11..16).unwrap_or_default(),
            FontId::monospace(9.5),
            k.faint,
        );
    }
}

/// The column of a chart under the pointer, if any.
fn hovered_column(response: &egui::Response, area: Rect) -> Option<usize> {
    let at = response.hover_pos()?;
    area.x_range().contains(at.x).then(|| {
        (((at.x - area.left()) / area.width()) * BINS as f32)
            .floor()
            .clamp(0.0, BINS as f32 - 1.0) as usize
    })
}

impl Studio {
    /// The Archon the Monitor is scoped to, if any.
    fn monitor_scope(&self) -> Option<String> {
        if !self.loom.monitor.mine {
            return None;
        }
        self.loom_selected_archon()
            .filter(|id| self.loom.model.archon(id).is_some())
    }

    fn monitor_board(&mut self) -> Arc<Board> {
        let to = self.loom.monitor.now();
        let archon = self.monitor_scope();
        let loom = &mut self.loom;
        let stamp = Stamp {
            facts: loom.facts.len(),
            last: loom.facts.last().map_or(0, |f| f.at),
            clips: loom.session.clips.len(),
            model: loom.model.stamp,
            second: to / 1_000,
            window: loom.monitor.window,
            archon: archon.clone(),
        };
        if let Some((cached, board)) = &loom.monitor.cache {
            if *cached == stamp {
                return board.clone();
            }
        }
        let board = Arc::new(measure(
            &loom.model,
            &loom.session.clips,
            &loom.facts,
            to,
            loom.monitor.window,
            archon.as_deref(),
        ));
        loom.monitor.cache = Some((stamp, board.clone()));
        board
    }

    /// Every failed Angel — of one Archon, or the whole Pleroma — sent its
    /// retry order. Returns how many.
    pub(super) fn loom_retry_failed(&mut self, archon: Option<&str>) -> usize {
        let orders: Vec<(std::path::PathBuf, u64)> = self
            .loom
            .model
            .aeons
            .iter()
            .flat_map(|a| &a.archons)
            .filter(|a| archon.is_none_or(|id| a.id == id))
            .flat_map(|a| {
                a.angels
                    .iter()
                    .filter(|x| x.cell == Cell::Failed)
                    .map(|x| (a.root.clone(), x.id))
            })
            .collect();
        for (root, id) in &orders {
            self.order(
                root,
                crate::god::Order::Agent {
                    id: *id,
                    action: "retry".into(),
                },
            );
        }
        if !orders.is_empty() {
            self.landed(format!(
                "Retrying {}",
                counted(orders.len(), "failed Angel", "failed Angels")
            ));
        }
        orders.len()
    }

    /// Every held Angel — of one Archon, or the whole Pleroma — let go on.
    pub(super) fn loom_resume_held(&mut self, archon: Option<&str>) -> usize {
        let orders: Vec<(std::path::PathBuf, u64)> = self
            .loom
            .model
            .aeons
            .iter()
            .flat_map(|a| &a.archons)
            .filter(|a| archon.is_none_or(|id| a.id == id))
            .flat_map(|a| {
                a.angels
                    .iter()
                    .filter(|x| x.cell == Cell::Held)
                    .map(|x| (a.root.clone(), x.id))
            })
            .collect();
        for (root, id) in &orders {
            self.order(
                root,
                crate::god::Order::Agent {
                    id: *id,
                    action: "resume".into(),
                },
            );
        }
        if !orders.is_empty() {
            self.landed(format!(
                "Resuming {}",
                counted(orders.len(), "held Angel", "held Angels")
            ));
        }
        orders.len()
    }

    /// Start the background host that keeps the open Pleroma running.
    pub(super) fn loom_start_host(&mut self) {
        if self.host_of_multiverse().is_some() {
            return;
        }
        let open = self.open.clone();
        self.requests.push(Request::Host {
            registry: open.root.clone(),
            scope: kaos_universe::host::Scope {
                multiverse: Some(open.id.clone()),
                universe: None,
                ..kaos_universe::host::Scope::default()
            },
            model: None,
        });
        self.stale();
    }

    /// Stop the host keeping the open Pleroma running, when it is its own.
    pub(super) fn loom_stop_host(&mut self) {
        if let Some((record, true)) = self.host_of_multiverse() {
            self.requests.push(Request::StopHost(record.id));
            self.stale();
        }
    }

    /// The Monitor page.
    pub(super) fn loom_monitor(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let k = ink;
        if self.loom.monitor.frozen.is_none() {
            // The clocks on live turns tick; a still Pleroma costs a frame a second.
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        let board = self.monitor_board();
        let mut asks: Vec<Do> = Vec::new();
        let chosen = self
            .loom_selected_archon()
            .filter(|id| self.loom.model.archon(id).is_some());
        let scope = self.monitor_scope();
        let counts = match scope.as_deref().and_then(|id| self.loom.model.archon(id)) {
            Some(found) => found.counts(),
            None => self.loom.model.counts(),
        };

        // The header: scope, window, freeze, and the two big hands.
        egui::Frame::none().inner_margin(egui::Margin { left: 14.0, right: 14.0, top: 10.0, bottom: 6.0 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Monitor").font(kaos_system::ui::theme::semibold(17.0)).color(k.ink));
                let who = match scope.as_deref().and_then(|id| self.loom.model.archon(id)) {
                    Some(found) => found.name.clone(),
                    None => format!("the whole Pleroma · {}", self.open.name),
                };
                ui.label(RichText::new(who).size(13.0).color(k.mid));
                if let Some(at) = self.loom.monitor.frozen {
                    crate::kit::badge(ui, k, State::Warning, &format!("held at {}", crate::timestamp::millis(at).get(11..19).unwrap_or_default()));
                } else {
                    crate::kit::badge(ui, k, State::Success, "live");
                }
                ui.add_space(10.0);
                let options: Vec<(u64, &str, &str)> = WINDOWS.iter().map(|(w, l, a)| (*w, *l, *a)).collect();
                if let Some(window) = segmented(ui, k, &options, self.loom.monitor.window) {
                    self.loom.monitor.window = window;
                }
                ui.add_space(6.0);
                let frozen = self.loom.monitor.frozen.is_some();
                if chip(ui, k, "Hold view", frozen, "Stop the window sliding so it can be read; the Pleroma and its time go on running", None).clicked() {
                    self.loom.monitor.frozen = if frozen { None } else { Some(now_ms()) };
                }
                if chosen.is_some() {
                    let mine = self.loom.monitor.mine;
                    if chip(ui, k, "Selected track", mine, "Watch only the selected Archon, not the whole Pleroma", None).clicked() {
                        self.loom.monitor.mine = !mine;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let failed = counts.of(Cell::Failed);
                    let held = counts.of(Cell::Held);
                    let retry = ui
                        .add_enabled(failed > 0, egui::Button::new(format!("Retry {}", counted(failed, "failure", "failures"))))
                        .on_hover_text("Send every failed Angel in scope its retry order")
                        .on_disabled_hover_text("No Angel in scope has failed");
                    if retry.clicked() {
                        asks.push(Do::RetryAll);
                    }
                    let resume = ui
                        .add_enabled(held > 0, egui::Button::new(format!("Resume {held} held")))
                        .on_hover_text("Let every held Angel in scope go on")
                        .on_disabled_hover_text("No Angel in scope is held");
                    if resume.clicked() {
                        asks.push(Do::ResumeAll);
                    }
                });
            });
        });

        egui::ScrollArea::vertical()
            .id_salt("loom-monitor")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::none()
                    .inner_margin(egui::Margin {
                        left: 14.0,
                        right: 14.0,
                        top: 2.0,
                        bottom: 14.0,
                    })
                    .show(ui, |ui| {
                        let width = ui.available_width();
                        let gap = 10.0;
                        self.monitor_figures(ui, k, &board, counts, scope.as_deref());
                        ui.add_space(gap);
                        // The charts.
                        let (row, _) =
                            ui.allocate_exact_size(Vec2::new(width, 210.0), Sense::hover());
                        let left = if width >= 760.0 {
                            (width - gap) * 0.58
                        } else {
                            width
                        };
                        let flow = Rect::from_min_size(row.min, Vec2::new(left, row.height()));
                        if let Some(time) = throughput(ui, k, flow, &board) {
                            asks.push(time);
                        }
                        let busy_rect = if width >= 760.0 {
                            Rect::from_min_max(Pos2::new(flow.right() + gap, row.top()), row.max)
                        } else {
                            ui.add_space(gap);
                            ui.allocate_exact_size(Vec2::new(width, 210.0), Sense::hover())
                                .0
                        };
                        if let Some(time) = concurrency(ui, k, busy_rect, &board, counts.total()) {
                            asks.push(time);
                        }
                        ui.add_space(gap);
                        // Now playing and the failures.
                        let height = 58.0 + ROWS as f32 * ROW;
                        let (row, _) =
                            ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
                        let left = if width >= 760.0 {
                            (width - gap) * 0.55
                        } else {
                            width
                        };
                        let live = Rect::from_min_size(row.min, Vec2::new(left, height));
                        self.monitor_live(ui, k, live, &board, &mut asks);
                        let failures = if width >= 760.0 {
                            Rect::from_min_max(Pos2::new(live.right() + gap, row.top()), row.max)
                        } else {
                            ui.add_space(gap);
                            ui.allocate_exact_size(Vec2::new(width, height), Sense::hover())
                                .0
                        };
                        self.monitor_failures(ui, k, failures, &board, &mut asks);
                        ui.add_space(gap);
                        // Aeons, models, hosts and schedules.
                        let columns = if width >= 1100.0 {
                            3
                        } else if width >= 700.0 {
                            2
                        } else {
                            1
                        };
                        let cards: [u8; 3] = [0, 1, 2];
                        for chunk in cards.chunks(columns) {
                            // A card left alone on its row takes the row.
                            let w = (width - gap * (chunk.len() as f32 - 1.0)) / chunk.len() as f32;
                            let (row, _) =
                                ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
                            for (n, which) in chunk.iter().enumerate() {
                                let rect = Rect::from_min_size(
                                    Pos2::new(row.left() + n as f32 * (w + gap), row.top()),
                                    Vec2::new(w, height),
                                );
                                match which {
                                    0 => self.monitor_loads(ui, k, rect, &board, &mut asks),
                                    1 => self.monitor_models(ui, k, rect, &board, &mut asks),
                                    _ => self.monitor_hosts(ui, k, rect, &mut asks),
                                }
                            }
                            ui.add_space(gap);
                        }
                        // Time: the clock map, and what the time lived cost.
                        let time = self.monitor_time_board(&board);
                        let (row, _) =
                            ui.allocate_exact_size(Vec2::new(width, 230.0), Sense::hover());
                        let left = if width >= 760.0 {
                            (width - gap) * 0.58
                        } else {
                            width
                        };
                        let map = Rect::from_min_size(row.min, Vec2::new(left, row.height()));
                        self.monitor_clock_map(ui, k, map, time.as_deref(), &mut asks);
                        let cost = if width >= 760.0 {
                            Rect::from_min_max(Pos2::new(map.right() + gap, row.top()), row.max)
                        } else {
                            ui.add_space(gap);
                            ui.allocate_exact_size(Vec2::new(width, 230.0), Sense::hover())
                                .0
                        };
                        self.monitor_time_cost(ui, k, cost, time.as_deref(), &mut asks);
                    });
            });

        for ask in asks {
            match ask {
                Do::Select(key) => self.loom_select(key),
                Do::Clip(clip) => {
                    self.loom.arrange.clip = Some(clip.clone());
                    if let Some(being) = clip.being {
                        self.loom_select(Key::Being(clip.god, being));
                    } else {
                        self.loom_select(Key::God(clip.god));
                    }
                    self.loom.bottom = Bottom::Clip;
                    self.loom.detail = true;
                }
                Do::Time(from, to) => {
                    self.loom.arrange.selection = Some((from, to));
                    self.loom.bottom = Bottom::Events;
                    self.loom.detail = true;
                }
                Do::Order(root, id, action) => self.order(
                    &root,
                    crate::god::Order::Agent {
                        id,
                        action: action.into(),
                    },
                ),
                Do::Charge {
                    god,
                    being,
                    label,
                    universe,
                } => self.ask(Ask::Charge {
                    god,
                    being,
                    label,
                    universe,
                }),
                Do::Hold(archons) => {
                    for id in archons {
                        self.loom_mute(&id);
                    }
                }
                Do::StopHost(id) => {
                    self.requests.push(Request::StopHost(id));
                    self.stale();
                }
                Do::StartHost => self.loom_start_host(),
                Do::Cancel(id) => {
                    match kaos_universe::abraxas::schedule::cancel(&self.oracle_session_dir, &id) {
                        Ok(()) => self.landed(format!("Schedule {id} cancelled")),
                        Err(error) => self.notice = Some(error),
                    }
                }
                Do::Schedules(run) => {
                    if run {
                        self.oracle_paused = false;
                        self.view_dirty = true;
                        if let Err(error) =
                            kaos_universe::abraxas::pause_followups(&self.oracle_session_dir, false)
                        {
                            self.notice = Some(error);
                        }
                    } else {
                        self.stop_abraxas();
                    }
                }
                Do::RetryAll => {
                    self.loom_retry_failed(scope.as_deref());
                }
                Do::ResumeAll => {
                    self.loom_resume_held(scope.as_deref());
                }
                Do::Browse(model) => {
                    self.loom.browser = true;
                    self.loom.shelf = super::Shelf::Instruments;
                    self.loom.instrument_query = model;
                }
            }
        }
    }

    /// The headline figures, each with its trend across the window.
    fn monitor_figures(
        &self,
        ui: &mut egui::Ui,
        k: Ink,
        board: &Board,
        counts: Counts,
        scope: Option<&str>,
    ) {
        let minutes = (board.to - board.from) as f64 / MINUTE as f64;
        let bin = (board.to - board.from) / BINS as u64;
        let finished = board.done + board.failed;
        let working = counts.of(Cell::Working);
        // The samples in the window, one per column where there is one.
        let samples: Vec<&Sample> = self
            .loom
            .monitor
            .samples
            .iter()
            .filter(|s| s.at >= board.from && s.at <= board.to)
            .collect();
        let mut tokens: Vec<Option<f32>> = vec![None; BINS];
        let mut attention: Vec<Option<f32>> = vec![None; BINS];
        let mut working_now: Vec<Option<f32>> = vec![None; BINS];
        let mut first: Vec<Option<&Sample>> = vec![None; BINS];
        let mut last: Vec<Option<&Sample>> = vec![None; BINS];
        for sample in &samples {
            let c = ((sample.at - board.from) / bin.max(1)).min(BINS as u64 - 1) as usize;
            first[c].get_or_insert(sample);
            last[c] = Some(sample);
            attention[c] =
                Some((sample.counts.of(Cell::Failed) + sample.counts.of(Cell::Held)) as f32);
            working_now[c] = Some(sample.counts.of(Cell::Working) as f32);
        }
        for c in 0..BINS {
            if let (Some(a), Some(b)) = (first[c], last[c]) {
                let minutes = (b.at - a.at) as f32 / MINUTE as f32;
                if minutes > 0.0 {
                    tokens[c] = Some(b.tokens.saturating_sub(a.tokens) as f32 / minutes);
                }
            }
        }
        let rate = self.loom.transport.per_minute();
        let awaiting = usize::from(self.pending.is_some()) + self.waiting.len() + self.staged.len();
        let needs = counts.of(Cell::Failed) + counts.of(Cell::Held);
        let longest = board
            .live
            .first()
            .map(|l| (board.to.saturating_sub(l.clip.start), l.angel.name.clone()));
        let series = |f: &dyn Fn(usize) -> f32| -> Vec<Option<f32>> {
            (0..BINS).map(|c| Some(f(c))).collect()
        };
        let window = span(board.to - board.from);
        let figures: Vec<Figure> = vec![
            (
                "Voices at work",
                format!("{working}/{}", counts.total()),
                format!(
                    "peak {} at once in {window}",
                    board.busy.iter().max().copied().unwrap_or(0)
                ),
                (working > 0).then_some(k.accent),
                series(&|c| board.busy[c] as f32),
                k.accent,
            ),
            (
                "Turns / min",
                if minutes > 0.0 {
                    format!("{:.1}", finished as f64 / minutes)
                } else {
                    "—".into()
                },
                format!("{} ended in {window}", counted(finished, "turn", "turns")),
                None,
                series(&|c| (board.ended[c].0 + board.ended[c].1) as f32),
                k.success(),
            ),
            (
                "Failure rate",
                percent(board.failed, finished),
                format!("{} failed", board.failed),
                (board.failed > 0).then_some(k.danger),
                series(&|c| board.ended[c].1 as f32),
                k.danger,
            ),
            (
                "Median turn",
                board.median.map_or("—".into(), length),
                format!("of {} answered", board.done),
                None,
                series(&|c| board.ended[c].0 as f32),
                k.mid,
            ),
            (
                "Events / min",
                if minutes > 0.0 {
                    format!("{:.1}", board.events as f64 / minutes)
                } else {
                    "—".into()
                },
                counted(board.events, "chronicle event", "chronicle events"),
                None,
                series(&|c| board.threads[c].iter().sum::<usize>() as f32),
                k.secondary,
            ),
            (
                "Tokens / min",
                if scope.is_some() {
                    "—".into()
                } else {
                    rate.filter(|r| *r > 0.0)
                        .map_or("—".into(), |r| kaos_core::tokens::compact(r as u64))
                },
                if scope.is_some() {
                    "measured for the whole Pleroma".into()
                } else {
                    "sampled while Loom is open".into()
                },
                None,
                if scope.is_some() {
                    vec![None; BINS]
                } else {
                    tokens
                },
                k.secondary,
            ),
            (
                "Needs you",
                (needs + awaiting).to_string(),
                format!(
                    "{} failed · {} held · {awaiting} plans",
                    counts.of(Cell::Failed),
                    counts.of(Cell::Held)
                ),
                (needs + awaiting > 0).then_some(k.warning()),
                attention,
                k.warning(),
            ),
            (
                "Longest live turn",
                longest.as_ref().map_or("—".into(), |(ms, _)| length(*ms)),
                longest.map_or("nothing running".into(), |(_, who)| who),
                None,
                working_now,
                k.mid,
            ),
        ];
        let width = ui.available_width();
        let per_row = if width >= 1100.0 {
            8
        } else if width >= 560.0 {
            4
        } else {
            2
        };
        let gap = 8.0;
        let w = (width - gap * (per_row as f32 - 1.0)) / per_row as f32;
        for chunk in figures.chunks(per_row) {
            let (row, _) = ui.allocate_exact_size(Vec2::new(width, 104.0), Sense::hover());
            for (n, (label, value, note, mark, series, colour)) in chunk.iter().enumerate() {
                let rect = Rect::from_min_size(
                    Pos2::new(row.left() + n as f32 * (w + gap), row.top()),
                    Vec2::new(w, row.height()),
                );
                figure(
                    ui.painter(),
                    k,
                    rect,
                    label,
                    value,
                    note,
                    *mark,
                    series,
                    *colour,
                );
            }
            ui.add_space(gap);
        }
    }

    /// The turns running now, longest first, with their controls.
    fn monitor_live(
        &self,
        ui: &mut egui::Ui,
        k: Ink,
        rect: Rect,
        board: &Board,
        asks: &mut Vec<Do>,
    ) {
        let painter = ui.painter_at(rect);
        let body = card(
            &painter,
            k,
            rect,
            "Now playing",
            &format!(
                "{} · longest first",
                counted(board.live.len(), "live turn", "live turns")
            ),
        );
        if board.live.is_empty() {
            empty_note(
                &painter,
                k,
                body,
                "No turn is running. Charge an Angel, or press Play to let the host hand out work.",
            );
            return;
        }
        let pulse = super::pulse(ui);
        let scale = board.median.map_or(10 * MINUTE, |m| (m * 3).max(MINUTE));
        let now = now_ms();
        for (n, live) in board.live.iter().take(ROWS).enumerate() {
            let row = Rect::from_min_size(
                Pos2::new(body.left(), body.top() + n as f32 * ROW),
                Vec2::new(body.width(), ROW - 2.0),
            );
            let hit = ui.interact(row, ui.id().with(("monitor-live", n)), Sense::click());
            if hit.hovered() {
                painter.rect_filled(
                    row.expand2(Vec2::new(4.0, 0.0)),
                    4.0,
                    blend(k.ground, k.fill, 0.6),
                );
            }
            let cell = Rect::from_center_size(
                Pos2::new(row.left() + 6.0, row.center().y),
                Vec2::splat(10.0),
            );
            paint_cell(&painter, cell, &live.angel, k, pulse);
            let name = painter.text(
                Pos2::new(row.left() + 18.0, row.center().y),
                Align2::LEFT_CENTER,
                clip(&live.angel.name, 16),
                FontId::proportional(12.5),
                k.ink,
            );
            let place = painter.text(
                Pos2::new(name.right() + 8.0, row.center().y),
                Align2::LEFT_CENTER,
                clip(&format!("{} · {}", live.archon, live.aeon), 26),
                FontId::proportional(11.0),
                k.faint,
            );
            // The buttons at the right, then the clock and its bar before them.
            let buttons = 3.0 * 52.0;
            let clock_right = row.right() - buttons - 8.0;
            let took = self
                .loom
                .monitor
                .frozen
                .unwrap_or(now)
                .saturating_sub(live.clip.start);
            painter.text(
                Pos2::new(clock_right, row.center().y),
                Align2::RIGHT_CENTER,
                length(took),
                FontId::monospace(11.0),
                if took > scale { k.warning() } else { k.ink },
            );
            let bar_left = (place.right() + 10.0).max(row.left() + 200.0);
            let mut bar_right = clock_right - 58.0;
            let model = live
                .angel
                .model
                .rsplit(['/', ':'])
                .next()
                .unwrap_or_default();
            if !model.is_empty() && bar_right - bar_left > 150.0 {
                let shown = painter.text(
                    Pos2::new(bar_right, row.center().y),
                    Align2::RIGHT_CENTER,
                    clip(model, 16),
                    FontId::monospace(9.5),
                    k.faint,
                );
                bar_right = shown.left() - 8.0;
            }
            if bar_right - bar_left > 30.0 {
                let bar = Rect::from_min_max(
                    Pos2::new(bar_left, row.center().y - 3.0),
                    Pos2::new(bar_right, row.center().y + 3.0),
                );
                painter.rect_filled(bar, 3.0, blend(k.ground, k.fill, 0.9));
                let share = (took as f32 / scale as f32).min(1.0);
                painter.rect_filled(
                    Rect::from_min_size(bar.min, Vec2::new(bar.width() * share, bar.height())),
                    3.0,
                    if took > scale { k.warning() } else { k.accent },
                );
            }
            let mut x = row.right() - buttons;
            for (label, action, tip) in [
                ("CHARGE", "", "Give this Angel a charge"),
                ("PAUSE", "pause", "Hold this Angel"),
                ("STOP", "stop", "Stop this turn"),
            ] {
                let b =
                    Rect::from_min_size(Pos2::new(x, row.top() + 2.0), Vec2::new(48.0, ROW - 6.0));
                let tone = if action == "stop" {
                    k.danger
                } else {
                    k.focus()
                };
                if mini(
                    ui,
                    k,
                    b,
                    ui.id().with(("monitor-live-do", n, label)),
                    label,
                    tone,
                    true,
                    tip,
                ) {
                    let Key::Being(god, being) = &live.angel.key else {
                        continue;
                    };
                    asks.push(if action.is_empty() {
                        Do::Charge {
                            god: god.clone(),
                            being: *being,
                            label: live.angel.name.clone(),
                            universe: live.universe.clone(),
                        }
                    } else {
                        Do::Order(live.root.clone(), *being, action)
                    });
                }
                x += 52.0;
            }
            if hit.on_hover_text(super::angel_tip(&live.angel)).clicked() {
                asks.push(Do::Clip(live.clip.clone()));
            }
        }
        if board.live.len() > ROWS {
            painter.text(
                Pos2::new(body.right(), body.bottom()),
                Align2::RIGHT_BOTTOM,
                format!("+{} more", board.live.len() - ROWS),
                FontId::proportional(11.0),
                k.faint,
            );
        }
    }

    /// The failures as they land, newest first.
    fn monitor_failures(
        &self,
        ui: &mut egui::Ui,
        k: Ink,
        rect: Rect,
        board: &Board,
        asks: &mut Vec<Do>,
    ) {
        let painter = ui.painter_at(rect);
        let body = card(
            &painter,
            k,
            rect,
            "Failures",
            &format!(
                "{} in {}",
                board.failures.len(),
                span(board.to - board.from)
            ),
        );
        if board.failures.is_empty() {
            empty_note(&painter, k, body, "No turn failed in this window.");
            return;
        }
        for (n, failure) in board.failures.iter().take(ROWS).enumerate() {
            let row = Rect::from_min_size(
                Pos2::new(body.left(), body.top() + n as f32 * ROW),
                Vec2::new(body.width(), ROW - 2.0),
            );
            let hit = ui.interact(row, ui.id().with(("monitor-failure", n)), Sense::click());
            if hit.hovered() {
                painter.rect_filled(
                    row.expand2(Vec2::new(4.0, 0.0)),
                    4.0,
                    blend(k.ground, k.fill, 0.6),
                );
            }
            let c = Pos2::new(row.left() + 6.0, row.center().y);
            painter.rect_filled(Rect::from_center_size(c, Vec2::splat(10.0)), 2.0, k.danger);
            let d = 2.6;
            let s = Stroke::new(1.4, k.on_accent());
            painter.line_segment([c + Vec2::new(-d, -d), c + Vec2::new(d, d)], s);
            painter.line_segment([c + Vec2::new(-d, d), c + Vec2::new(d, -d)], s);
            let ago = kaos_universe::chronicle::ago(failure.at);
            let when = painter.text(
                Pos2::new(row.left() + 18.0, row.center().y),
                Align2::LEFT_CENTER,
                clip(&ago, 9),
                FontId::monospace(10.0),
                k.faint,
            );
            let who = painter.text(
                Pos2::new((row.left() + 64.0).max(when.right() + 8.0), row.center().y),
                Align2::LEFT_CENTER,
                clip(&failure.who, 12),
                FontId::proportional(12.0),
                k.ink,
            );
            let button = Rect::from_min_size(
                Pos2::new(row.right() - 48.0, row.top() + 2.0),
                Vec2::new(48.0, ROW - 6.0),
            );
            let room = ((button.left() - who.right() - 14.0) / 5.8).max(0.0) as usize;
            let text = format!(
                "{} · {}",
                failure.archon,
                failure.text.lines().next().unwrap_or("failed")
            );
            painter.text(
                Pos2::new(who.right() + 8.0, row.center().y),
                Align2::LEFT_CENTER,
                clip(&text, room),
                FontId::proportional(11.0),
                k.mid,
            );
            let retryable = failure.angel.is_some_and(|(_, cell)| cell == Cell::Failed);
            let tip = if retryable {
                "Run this Angel's failed turn again"
            } else {
                "The Angel has moved on since; nothing to retry"
            };
            if mini(
                ui,
                k,
                button,
                ui.id().with(("monitor-retry", n)),
                "RETRY",
                k.accent,
                retryable,
                tip,
            ) {
                if let Some((id, _)) = failure.angel {
                    asks.push(Do::Order(failure.root.clone(), id, "retry"));
                }
            }
            if hit
                .on_hover_text(if failure.text.is_empty() {
                    "failed"
                } else {
                    failure.text.as_str()
                })
                .clicked()
            {
                asks.push(Do::Clip(failure.clip.clone()));
            }
        }
        if board.failures.len() > ROWS {
            painter.text(
                Pos2::new(body.right(), body.bottom()),
                Align2::RIGHT_BOTTOM,
                format!("+{} more", board.failures.len() - ROWS),
                FontId::proportional(11.0),
                k.faint,
            );
        }
    }

    /// The load on every Aeon: its events, its turns, its voices.
    fn monitor_loads(
        &self,
        ui: &mut egui::Ui,
        k: Ink,
        rect: Rect,
        board: &Board,
        asks: &mut Vec<Do>,
    ) {
        let painter = ui.painter_at(rect);
        let body = card(
            &painter,
            k,
            rect,
            "Aeons",
            &format!("load over {}", span(board.to - board.from)),
        );
        if board.loads.is_empty() {
            empty_note(&painter, k, body, "No Aeon is here yet.");
            return;
        }
        let peak = board
            .loads
            .iter()
            .map(|l| l.events)
            .max()
            .unwrap_or(0)
            .max(1) as f32;
        let minutes = (board.to - board.from) as f32 / MINUTE as f32;
        let per = ((body.height() - 4.0) / board.loads.len().min(ROWS / 2 + 1) as f32)
            .clamp(ROW, 2.0 * ROW);
        for (n, load) in board.loads.iter().take(ROWS / 2 + 1).enumerate() {
            let row = Rect::from_min_size(
                Pos2::new(body.left(), body.top() + n as f32 * per),
                Vec2::new(body.width(), per - 4.0),
            );
            let hit = ui.interact(
                Rect::from_min_size(row.min, Vec2::new(row.width() - 56.0, row.height())),
                ui.id().with(("monitor-aeon", n)),
                Sense::click(),
            );
            if hit.hovered() {
                painter.rect_filled(
                    row.expand2(Vec2::new(4.0, 0.0)),
                    4.0,
                    blend(k.ground, k.fill, 0.6),
                );
            }
            let top = row.top() + 10.0;
            painter.text(
                Pos2::new(row.left(), top),
                Align2::LEFT_CENTER,
                clip(&load.name, 18),
                kaos_system::ui::theme::medium(12.5),
                k.ink,
            );
            painter.text(
                Pos2::new(row.right() - 56.0, top),
                Align2::RIGHT_CENTER,
                format!(
                    "{:.1} ev/min · {}/{} at work",
                    load.events as f32 / minutes.max(1.0),
                    load.counts.of(Cell::Working),
                    load.counts.total()
                ),
                FontId::monospace(10.0),
                k.mid,
            );
            let bar = Rect::from_min_size(
                Pos2::new(row.left(), top + 9.0),
                Vec2::new(row.width() - 62.0, 5.0),
            );
            painter.rect_filled(bar, 2.5, blend(k.ground, k.fill, 0.9));
            painter.rect_filled(
                Rect::from_min_size(
                    bar.min,
                    Vec2::new(bar.width() * load.events as f32 / peak, bar.height()),
                ),
                2.5,
                k.secondary,
            );
            if row.height() > 34.0 {
                super::state_bar(
                    &painter,
                    Rect::from_min_size(
                        Pos2::new(bar.left(), bar.bottom() + 4.0),
                        Vec2::new(bar.width(), 3.0),
                    ),
                    load.counts,
                    k,
                );
                painter.text(
                    Pos2::new(row.left(), bar.bottom() + 16.0),
                    Align2::LEFT_CENTER,
                    format!(
                        "{} answered · {} failed · {} tok{}",
                        load.done,
                        load.failed,
                        spent(load.spend),
                        if load.held > 0 {
                            format!(" · {} held", counted(load.held, "Archon", "Archons"))
                        } else {
                            String::new()
                        }
                    ),
                    FontId::proportional(10.5),
                    if load.failed > 0 { k.danger } else { k.faint },
                );
            }
            let all_held = load.held == load.archons.len();
            let b = Rect::from_min_size(
                Pos2::new(row.right() - 50.0, row.top() + 2.0),
                Vec2::new(50.0, 20.0),
            );
            if mini(
                ui,
                k,
                b,
                ui.id().with(("monitor-hold", n)),
                if all_held { "RELEASE" } else { "HOLD" },
                k.warning(),
                true,
                if all_held {
                    "Let every Archon of this Aeon take new work again"
                } else {
                    "Hold new work in every Archon of this Aeon"
                },
            ) {
                let flip: Vec<String> = self
                    .loom
                    .model
                    .aeons
                    .iter()
                    .flat_map(|a| &a.archons)
                    .filter(|a| load.archons.contains(&a.id) && a.held == all_held)
                    .map(|a| a.id.clone())
                    .collect();
                asks.push(Do::Hold(flip));
            }
            if hit
                .on_hover_text(format!("{} — click to select", load.name))
                .clicked()
            {
                asks.push(Do::Select(load.key.clone()));
            }
        }
    }

    /// The models at work, busiest first.
    fn monitor_models(
        &self,
        ui: &mut egui::Ui,
        k: Ink,
        rect: Rect,
        board: &Board,
        asks: &mut Vec<Do>,
    ) {
        let painter = ui.painter_at(rect);
        let body = card(
            &painter,
            k,
            rect,
            "Models",
            &counted(board.voices.len(), "instrument", "instruments"),
        );
        if board.voices.is_empty() {
            empty_note(&painter, k, body, "No voice is here yet.");
            return;
        }
        let columns: [(&str, f32); 5] = [
            ("AT WORK", 0.0),
            ("TURNS", 0.0),
            ("FAIL", 0.0),
            ("MEDIAN", 0.0),
            ("TOKENS", 0.0),
        ];
        let widths = [56.0, 44.0, 40.0, 56.0, 50.0];
        let right_block: f32 = widths.iter().sum();
        let name_room = body.width() - right_block;
        let header = Rect::from_min_size(body.min, Vec2::new(body.width(), 16.0));
        painter.text(
            Pos2::new(header.left(), header.center().y),
            Align2::LEFT_CENTER,
            "MODEL",
            FontId::monospace(9.0),
            k.faint,
        );
        let mut x = header.left() + name_room;
        for ((label, _), w) in columns.iter().zip(widths) {
            painter.text(
                Pos2::new(x + w, header.center().y),
                Align2::RIGHT_CENTER,
                *label,
                FontId::monospace(9.0),
                k.faint,
            );
            x += w;
        }
        painter.hline(
            header.x_range(),
            header.bottom() + 1.0,
            Stroke::new(1.0, k.rule),
        );
        let peak = board
            .voices
            .iter()
            .map(|v| v.done + v.failed)
            .max()
            .unwrap_or(0)
            .max(1) as f32;
        for (n, voice) in board.voices.iter().take(ROWS - 1).enumerate() {
            let row = Rect::from_min_size(
                Pos2::new(body.left(), header.bottom() + 4.0 + n as f32 * ROW),
                Vec2::new(body.width(), ROW - 2.0),
            );
            let hit = ui.interact(row, ui.id().with(("monitor-model", n)), Sense::click());
            if hit.hovered() {
                painter.rect_filled(
                    row.expand2(Vec2::new(4.0, 0.0)),
                    4.0,
                    blend(k.ground, k.fill, 0.6),
                );
            }
            let short = if voice.model.is_empty() {
                "default".to_string()
            } else {
                voice
                    .model
                    .rsplit(['/', ':'])
                    .next()
                    .unwrap_or(&voice.model)
                    .to_string()
            };
            // A bar of its turns behind its name.
            let share = (voice.done + voice.failed) as f32 / peak;
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(row.left(), row.bottom() - 3.0),
                    Vec2::new((name_room - 10.0) * share, 2.0),
                ),
                1.0,
                blend(k.ground, k.secondary, 0.6),
            );
            painter.text(
                Pos2::new(row.left(), row.center().y - 1.0),
                Align2::LEFT_CENTER,
                clip(&short, ((name_room - 10.0) / 6.6) as usize),
                FontId::monospace(11.0),
                k.ink,
            );
            let fail = percent(voice.failed, voice.done + voice.failed);
            let cells = [
                (
                    format!("{}/{}", voice.working, voice.voices),
                    if voice.working > 0 { k.accent } else { k.ink },
                ),
                ((voice.done + voice.failed).to_string(), k.ink),
                (fail, if voice.failed > 0 { k.danger } else { k.mid }),
                (
                    super::insights::median(&voice.lengths).map_or("—".into(), length),
                    k.mid,
                ),
                (spent(voice.spend), k.mid),
            ];
            let mut x = row.left() + name_room;
            for ((text, colour), w) in cells.into_iter().zip(widths) {
                painter.text(
                    Pos2::new(x + w, row.center().y),
                    Align2::RIGHT_CENTER,
                    text,
                    FontId::monospace(10.5),
                    colour,
                );
                x += w;
            }
            if hit
                .on_hover_text(format!(
                    "{}\nClick to find it in the Models shelf",
                    if voice.model.is_empty() {
                        "the default model"
                    } else {
                        &voice.model
                    }
                ))
                .clicked()
            {
                asks.push(Do::Browse(voice.model.clone()));
            }
        }
    }

    /// The background hosts and Abraxas's schedules: what keeps running when
    /// nobody is looking.
    fn monitor_hosts(&mut self, ui: &mut egui::Ui, k: Ink, rect: Rect, asks: &mut Vec<Do>) {
        let painter = ui.painter_at(rect);
        let mine = self.host_of_multiverse().map(|(r, own)| (r.id, own));
        let hosts = self.hosts.clone();
        let body = card(
            &painter,
            k,
            rect,
            "Hosts & schedules",
            &format!(
                "{} · {}",
                counted(hosts.len(), "host", "hosts"),
                counted(self.scheduled_jobs.len(), "schedule", "schedules")
            ),
        );
        // Wide, the hosts stand at the left and the schedules at the right.
        let (left, right) = if body.width() >= 640.0 {
            let half = (body.width() - 24.0) / 2.0;
            (
                Rect::from_min_size(body.min, Vec2::new(half, body.height())),
                Rect::from_min_max(Pos2::new(body.right() - half, body.top()), body.max),
            )
        } else {
            (body, body)
        };
        let split = left != right;
        let body = left;
        let mut y = body.top();
        let now_s = now_ms() / 1_000;
        if hosts.is_empty() {
            painter.text(
                Pos2::new(body.left(), y + 10.0),
                Align2::LEFT_CENTER,
                "No background host is running.",
                FontId::proportional(12.0),
                k.mid,
            );
            let b = Rect::from_min_size(Pos2::new(body.right() - 92.0, y), Vec2::new(92.0, 20.0));
            if mini(
                ui,
                k,
                b,
                ui.id().with("monitor-start-host"),
                "START HOST",
                k.success(),
                true,
                "Start the host that keeps this Pleroma running with Kaos closed",
            ) {
                asks.push(Do::StartHost);
            }
            y += 30.0;
        }
        for (n, record) in hosts.iter().take(3).enumerate() {
            let running = matches!(record.state(), kaos_core::processes::State::Running);
            let ours = mine.as_ref().is_some_and(|(id, _)| *id == record.id);
            let dot = Pos2::new(body.left() + 4.0, y + 9.0);
            if running {
                painter.circle_filled(dot, 4.0, k.success());
            } else {
                painter.circle_stroke(dot, 3.5, Stroke::new(1.2, k.mid));
            }
            let name = painter.text(
                Pos2::new(body.left() + 14.0, y + 9.0),
                Align2::LEFT_CENTER,
                clip(&record.label, 26),
                kaos_system::ui::theme::medium(12.0),
                k.ink,
            );
            painter.text(
                Pos2::new(name.right() + 8.0, y + 9.0),
                Align2::LEFT_CENTER,
                format!(
                    "pid {} · up {}{}",
                    record.pid,
                    span(now_s.saturating_sub(record.started) * 1_000),
                    if ours { " · this Pleroma" } else { "" }
                ),
                FontId::monospace(10.0),
                if ours { k.focus() } else { k.faint },
            );
            let scope = kaos_universe::host::Scope::of(&record.argv);
            let tail = self.loom.monitor.tail(&record.id, &record.log());
            let room = ((body.width() - 60.0) / 5.8) as usize;
            painter.text(
                Pos2::new(body.left() + 14.0, y + 25.0),
                Align2::LEFT_CENTER,
                clip(&format!("{} · {}", scope.describe(), scope.mode()), room),
                FontId::proportional(10.5),
                k.mid,
            );
            painter.text(
                Pos2::new(body.left() + 14.0, y + 40.0),
                Align2::LEFT_CENTER,
                clip(
                    if tail.is_empty() {
                        "(nothing logged yet)"
                    } else {
                        &tail
                    },
                    room,
                ),
                FontId::monospace(9.5),
                k.faint,
            );
            let b = Rect::from_min_size(Pos2::new(body.right() - 48.0, y), Vec2::new(48.0, 20.0));
            if mini(
                ui,
                k,
                b,
                ui.id().with(("monitor-stop-host", n)),
                "STOP",
                k.danger,
                running,
                &format!("Stop {} (pid {})", record.label, record.pid),
            ) {
                asks.push(Do::StopHost(record.id.clone()));
            }
            y += 54.0;
        }
        if hosts.len() > 3 {
            painter.text(
                Pos2::new(body.right(), y - 6.0),
                Align2::RIGHT_BOTTOM,
                format!("+{} more", hosts.len() - 3),
                FontId::proportional(11.0),
                k.faint,
            );
        }
        // Schedules.
        let body = right;
        if split {
            painter.vline(body.left() - 12.0, body.y_range(), Stroke::new(1.0, k.rule));
            y = body.top() - 8.0;
        } else {
            painter.hline(body.x_range(), y, Stroke::new(1.0, k.rule));
        }
        y += 8.0;
        let paused = self.oracle_paused
            || kaos_universe::abraxas::followups_paused(&self.oracle_session_dir);
        painter.text(
            Pos2::new(body.left(), y + 9.0),
            Align2::LEFT_CENTER,
            "ABRAXAS SCHEDULES",
            FontId::monospace(9.0),
            k.mid,
        );
        if paused {
            painter.text(
                Pos2::new(body.left() + 124.0, y + 9.0),
                Align2::LEFT_CENTER,
                "paused",
                FontId::proportional(11.0),
                k.warning(),
            );
        }
        let b = Rect::from_min_size(Pos2::new(body.right() - 64.0, y), Vec2::new(64.0, 20.0));
        if mini(
            ui,
            k,
            b,
            ui.id().with("monitor-schedules"),
            if paused { "RESUME" } else { "PAUSE" },
            k.warning(),
            !self.scheduled_jobs.is_empty() || paused,
            if paused {
                "Let Abraxas's schedules and follow-ups run again"
            } else {
                "Stop Abraxas and pause its schedules; agents keep working"
            },
        ) {
            asks.push(Do::Schedules(paused));
        }
        y += 26.0;
        if self.scheduled_jobs.is_empty() {
            painter.text(
                Pos2::new(body.left(), y + 9.0),
                Align2::LEFT_CENTER,
                "Nothing scheduled. Ask Abraxas to do something later or on repeat.",
                FontId::proportional(11.5),
                k.faint,
            );
            return;
        }
        let now = now_ms();
        for (n, job) in self.scheduled_jobs.iter().enumerate() {
            if y + 34.0 > body.bottom() + 6.0 {
                break;
            }
            let status = job["status"].as_str().unwrap_or("unknown");
            let tone = match status {
                "running" => k.accent,
                "awaiting_acceptance" => k.warning(),
                "failed" => k.danger,
                "pending" => k.ink,
                _ => k.mid,
            };
            let next = job["next_at"]
                .as_u64()
                .filter(|at| *at > now)
                .map_or(String::new(), |at| {
                    format!(" · next in {}", length(at - now))
                });
            let head = painter.text(
                Pos2::new(body.left(), y + 8.0),
                Align2::LEFT_CENTER,
                status.replace('_', " "),
                FontId::monospace(10.0),
                tone,
            );
            painter.text(
                Pos2::new(head.right() + 8.0, y + 8.0),
                Align2::LEFT_CENTER,
                format!(
                    "{} · {}{next}",
                    job["id"].as_str().unwrap_or("?"),
                    counted(job["runs"].as_u64().unwrap_or(0) as usize, "run", "runs")
                ),
                FontId::monospace(10.0),
                k.faint,
            );
            let room = ((body.width() - 60.0) / 5.8) as usize;
            painter.text(
                Pos2::new(body.left(), y + 23.0),
                Align2::LEFT_CENTER,
                clip(job["note"].as_str().unwrap_or_default(), room),
                FontId::proportional(11.5),
                k.ink,
            );
            let live = matches!(status, "pending" | "running" | "awaiting_acceptance");
            let b = Rect::from_min_size(Pos2::new(body.right() - 56.0, y), Vec2::new(56.0, 20.0));
            if mini(
                ui,
                k,
                b,
                ui.id().with(("monitor-cancel", n)),
                "CANCEL",
                k.danger,
                live,
                "Cancel this schedule",
            ) {
                if let Some(id) = job["id"].as_str() {
                    asks.push(Do::Cancel(id.to_string()));
                }
            }
            y += 36.0;
        }
    }
}

/// The chronicle's throughput: events per column, stacked by kind. A click
/// selects the column's stretch of time.
fn throughput(ui: &mut egui::Ui, k: Ink, rect: Rect, board: &Board) -> Option<Do> {
    let painter = ui.painter_at(rect);
    let body = card(
        &painter,
        k,
        rect,
        "Throughput",
        &format!(
            "{} · events per {}",
            counted(board.events, "event", "events"),
            length((board.to - board.from) / BINS as u64)
        ),
    );
    let order = [Thread::Outcome, Thread::Work, Thread::Rite, Thread::Failure];
    let mut right = Pos2::new(body.right(), body.top() + 2.0);
    for (thread, word) in [
        (Thread::Failure, "failed"),
        (Thread::Rite, "rites"),
        (Thread::Work, "work"),
        (Thread::Outcome, "came back"),
    ] {
        right.x = legend(
            &painter,
            k,
            right,
            |p, r| {
                p.rect_filled(r.shrink(1.0), 2.0, thread.colour(k));
            },
            word,
        );
    }
    let area = Rect::from_min_max(
        body.min + Vec2::new(0.0, 16.0),
        body.max - Vec2::new(0.0, 14.0),
    );
    painter.hline(area.x_range(), area.bottom(), Stroke::new(1.0, k.rule));
    axis(&painter, k, area, board.from, board.to);
    let peak = board
        .threads
        .iter()
        .map(|c| c.iter().sum::<usize>())
        .max()
        .unwrap_or(0);
    if peak == 0 {
        empty_note(&painter, k, area, "The chronicle is quiet in this window.");
        return None;
    }
    painter.text(
        area.left_top(),
        Align2::LEFT_TOP,
        peak.to_string(),
        FontId::monospace(9.0),
        k.faint,
    );
    let w = area.width() / BINS as f32;
    let response = ui.interact(area, ui.id().with("monitor-throughput"), Sense::click());
    let hover = hovered_column(&response, area);
    for (c, column) in board.threads.iter().enumerate() {
        let x = area.left() + w * c as f32;
        if hover == Some(c) {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x, area.top()), Pos2::new(x + w, area.bottom())),
                0.0,
                blend(k.ground, k.focus(), 0.12),
            );
        }
        let mut y = area.bottom();
        for thread in order {
            let n = column[thread_index(thread)];
            if n == 0 {
                continue;
            }
            let h = area.height() * n as f32 / peak as f32;
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x + 0.5, y - h), Pos2::new(x + w - 0.5, y)),
                0.0,
                thread.colour(k),
            );
            y -= h;
        }
    }
    let bin = (board.to - board.from) / BINS as u64;
    let column = hover?;
    let from = board.from + bin * column as u64;
    let c = board.threads[column];
    let response = response.on_hover_text(format!(
        "{} → {}\n{} work · {} came back · {} failed · {} rites\nClick to select this stretch",
        crate::timestamp::millis(from)
            .get(11..19)
            .unwrap_or_default(),
        crate::timestamp::millis(from + bin)
            .get(11..19)
            .unwrap_or_default(),
        c[0],
        c[1],
        c[2],
        c[3]
    ));
    response.clicked().then_some(Do::Time(from, from + bin))
}

/// How many turns ran at once: a stepped area over the window, against the
/// number of voices there are.
fn concurrency(ui: &mut egui::Ui, k: Ink, rect: Rect, board: &Board, voices: usize) -> Option<Do> {
    let painter = ui.painter_at(rect);
    let peak = board.busy.iter().max().copied().unwrap_or(0);
    let body = card(
        &painter,
        k,
        rect,
        "Concurrency",
        &format!("peak {peak} · {}", counted(voices, "voice", "voices")),
    );
    let area = Rect::from_min_max(
        body.min + Vec2::new(0.0, 6.0),
        body.max - Vec2::new(0.0, 14.0),
    );
    painter.hline(area.x_range(), area.bottom(), Stroke::new(1.0, k.rule));
    axis(&painter, k, area, board.from, board.to);
    if peak == 0 {
        empty_note(&painter, k, area, "No turn ran in this window.");
        return None;
    }
    let scale = peak.max(1) as f32 * 1.15;
    let w = area.width() / BINS as f32;
    let response = ui.interact(area, ui.id().with("monitor-concurrency"), Sense::click());
    let hover = hovered_column(&response, area);
    let mut line: Vec<Pos2> = Vec::new();
    for (c, n) in board.busy.iter().enumerate() {
        let x = area.left() + w * c as f32;
        let y = area.bottom() - area.height() * *n as f32 / scale;
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(x, y), Pos2::new(x + w, area.bottom())),
            0.0,
            blend(
                k.ground,
                k.accent,
                if hover == Some(c) { 0.32 } else { 0.16 },
            ),
        );
        line.push(Pos2::new(x, y));
        line.push(Pos2::new(x + w, y));
    }
    painter.add(egui::Shape::line(line, Stroke::new(1.4, k.accent)));
    // The peak, as a dashed line with its figure.
    let y = area.bottom() - area.height() * peak as f32 / scale;
    let mut x = area.left();
    while x < area.right() {
        painter.hline(x..=(x + 4.0).min(area.right()), y, Stroke::new(1.0, k.mid));
        x += 8.0;
    }
    painter.text(
        Pos2::new(area.left() + 2.0, y - 2.0),
        Align2::LEFT_BOTTOM,
        format!("peak {peak}"),
        FontId::monospace(9.0),
        k.mid,
    );
    let bin = (board.to - board.from) / BINS as u64;
    let column = hover?;
    let from = board.from + bin * column as u64;
    let response = response.on_hover_text(format!(
        "{} → {}\n{} running at once\nClick to select this stretch",
        crate::timestamp::millis(from)
            .get(11..19)
            .unwrap_or_default(),
        crate::timestamp::millis(from + bin)
            .get(11..19)
            .unwrap_or_default(),
        counted(board.busy[column], "turn", "turns")
    ));
    response.clicked().then_some(Do::Time(from, from + bin))
}

// ---------------------------------------------------------------------------
// Time: the clock map, and what time costs.
// ---------------------------------------------------------------------------

/// What the time cards were measured from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct TimeStamp {
    generation: u64,
    second: u64,
    window: u64,
    board: usize,
}

/// One part of the Pleroma on the clock map.
#[derive(Clone, Debug)]
pub(super) struct Dot {
    pub(super) key: Option<Key>,
    pub(super) title: String,
    pub(super) kind: kaos_universe::atlas::Kind,
    /// The row it is drawn in: 0 for the Pleroma, then one per Aeon.
    pub(super) row: usize,
    /// Its rate against the wall at the window's end; 0 while it stands.
    pub(super) rate: f64,
    pub(super) frozen_by: Option<kaos_universe::time::Scope>,
    /// The slowest and fastest it ran (still apart) across the window.
    pub(super) lo: f64,
    pub(super) hi: f64,
    /// Whether it stood still for some of the window.
    pub(super) stood: bool,
    /// A small spread so dots at one rate do not hide each other.
    jitter: f32,
}

/// One Aeon: what it spent in the window, and how much being-time its
/// beings lived through it.
#[derive(Clone, Debug)]
pub(super) struct Cost {
    pub(super) key: Key,
    pub(super) name: String,
    pub(super) beings: usize,
    /// Being-time lived across the window, summed over its beings (ms).
    pub(super) lived: u64,
    /// What they would have lived with the wall: beings × the window (ms).
    pub(super) wall: u64,
    pub(super) spend: Usage,
}

/// The time cards, measured once per second (or when the Atlas moves).
#[derive(Clone, Debug, Default)]
pub(super) struct TimeBoard {
    pub(super) from: u64,
    pub(super) to: u64,
    pub(super) rows: Vec<(String, Option<Key>)>,
    pub(super) dots: Vec<Dot>,
    pub(super) costs: Vec<Cost>,
}

/// Measure the clock map and the cost of time over `[from, to]`: every
/// part's rate at `to` and its range across the window, from the Atlas's
/// segments, and each Aeon's spend (from the board) beside the being-time
/// its beings lived.
pub(super) fn measure_time(
    atlas: &kaos_universe::atlas::Atlas,
    from: u64,
    to: u64,
    loads: &[Load],
) -> TimeBoard {
    use kaos_universe::atlas::Kind;
    let mut board = TimeBoard {
        from,
        to,
        rows: vec![(atlas.pleroma_node().title(), None)],
        ..TimeBoard::default()
    };
    let mut row_of: HashMap<String, usize> = HashMap::new();
    for node in atlas.nodes().iter().filter(|n| n.kind == Kind::Aeon) {
        if let Some(aeon) = &node.aeon {
            row_of.insert(aeon.clone(), board.rows.len());
            board.rows.push((node.name.clone(), node.key.clone()));
        }
    }
    let mut lived_by: HashMap<String, (usize, u64)> = HashMap::new();
    for node in atlas.nodes() {
        let segments = atlas.segments(node.id, from, to);
        let running = segments.iter().filter(|s| s.rate > 0.0).map(|s| s.rate);
        let lo = running.clone().fold(f64::INFINITY, f64::min);
        let hi = running.fold(0.0_f64, f64::max);
        let reading = atlas.reading(node.id, to);
        let row = node
            .aeon
            .as_ref()
            .and_then(|aeon| row_of.get(aeon).copied())
            .unwrap_or(0);
        let jitter = ((node.id.0.wrapping_mul(2_654_435_761) >> 7) % 9) as f32 - 4.0;
        board.dots.push(Dot {
            key: node.key.clone(),
            title: node.title(),
            kind: node.kind,
            row,
            rate: reading.rate,
            frozen_by: reading.frozen_by,
            lo: if lo.is_finite() { lo } else { 0.0 },
            hi,
            stood: segments.iter().any(|s| s.rate == 0.0),
            jitter,
        });
        if matches!(node.kind, Kind::Archon | Kind::Power | Kind::Angel) {
            if let Some(aeon) = &node.aeon {
                let entry = lived_by.entry(aeon.clone()).or_default();
                entry.0 += 1;
                entry.1 += segments
                    .iter()
                    .map(kaos_universe::time::Segment::lived)
                    .sum::<u64>();
            }
        }
    }
    for node in atlas.nodes().iter().filter(|n| n.kind == Kind::Aeon) {
        let (Some(aeon), Some(key)) = (&node.aeon, &node.key) else {
            continue;
        };
        let (beings, lived) = lived_by.get(aeon).copied().unwrap_or_default();
        let spend = loads
            .iter()
            .find(|load| load.key == *key)
            .map_or_else(Usage::default, |load| load.spend);
        board.costs.push(Cost {
            key: key.clone(),
            name: node.name.clone(),
            beings,
            lived,
            wall: beings as u64 * to.saturating_sub(from),
            spend,
        });
    }
    board
}

/// Where a rate falls on the clock map's log2 axis, ×1/64 … ×64.
fn rate_x(area: Rect, rate: f64) -> f32 {
    let octaves = rate.max(1e-9).log2().clamp(-6.0, 6.0) as f32;
    area.left() + (octaves + 6.0) / 12.0 * area.width()
}

/// Hours and minutes of being-time: "8h 00m", "45m", "3d 2h".
fn being_time(ms: u64) -> String {
    span(ms)
}

impl Studio {
    fn monitor_time_board(&mut self, board: &Board) -> Option<Arc<TimeBoard>> {
        let atlas = self.loom.atlas.clone()?;
        let stamp = TimeStamp {
            generation: atlas.generation,
            second: board.to / 1_000,
            window: board.to - board.from,
            board: board.loads.len(),
        };
        if let Some((cached, measured)) = &self.loom.monitor.time {
            if *cached == stamp {
                return Some(measured.clone());
            }
        }
        let measured = Arc::new(measure_time(&atlas, board.from, board.to, &board.loads));
        self.loom.monitor.time = Some((stamp, measured.clone()));
        Some(measured)
    }

    /// The clock map: every part's rate against the wall at the window's
    /// end, on a log2 axis, a row per Aeon; a line behind a dot spans how
    /// far its rate ranged in the window; what stands still sits hollow in
    /// the hatched column at the left. A click selects the part.
    fn monitor_clock_map(
        &self,
        ui: &mut egui::Ui,
        k: Ink,
        rect: Rect,
        time: Option<&TimeBoard>,
        asks: &mut Vec<Do>,
    ) {
        use kaos_universe::atlas::Kind;
        let painter = ui.painter_at(rect);
        let Some(time) = time else {
            let body = card(&painter, k, rect, "Time", "reading the clocks…");
            empty_note(&painter, k, body, "The clocks are being read.");
            return;
        };
        let at = crate::timestamp::millis(time.to);
        let body = card(
            &painter,
            k,
            rect,
            "Time",
            &format!(
                "rate against the wall at {} · lines: range over {}",
                at.get(11..16).unwrap_or_default(),
                span(time.to - time.from)
            ),
        );
        let names = 96.0;
        let still_w = 44.0;
        let axis_area = Rect::from_min_max(
            Pos2::new(body.left() + names + still_w + 10.0, body.top() + 4.0),
            Pos2::new(body.right() - 8.0, body.bottom() - 16.0),
        );
        let still = Rect::from_min_max(
            Pos2::new(body.left() + names, axis_area.top()),
            Pos2::new(body.left() + names + still_w, axis_area.bottom()),
        );
        hatch(&painter, still, blend(k.ground, k.mid, 0.18), 6.0);
        painter.text(
            Pos2::new(still.center().x, axis_area.bottom() + 3.0),
            Align2::CENTER_TOP,
            "still",
            FontId::monospace(9.0),
            k.faint,
        );
        for octave in (-6..=6).step_by(2) {
            let x = axis_area.left() + (octave as f32 + 6.0) / 12.0 * axis_area.width();
            let unit = octave == 0;
            painter.vline(
                x,
                axis_area.y_range(),
                Stroke::new(
                    1.0,
                    if unit {
                        blend(k.ground, k.mid, 0.6)
                    } else {
                        blend(k.ground, k.rule, 0.6)
                    },
                ),
            );
            painter.text(
                Pos2::new(x, axis_area.bottom() + 3.0),
                Align2::CENTER_TOP,
                format!("×{}", kaos_universe::time::Rate::of_octaves(octave).label()),
                FontId::monospace(9.0),
                if unit { k.mid } else { k.faint },
            );
        }
        let rows = time.rows.len().max(1);
        let per = (axis_area.height() / rows as f32).min(34.0);
        let y_of = |row: usize| axis_area.top() + per * (row as f32 + 0.5);
        for (n, (name, _)) in time.rows.iter().enumerate() {
            let y = y_of(n);
            if n > 0 {
                painter.hline(
                    body.left()..=body.right(),
                    y - per * 0.5,
                    Stroke::new(1.0, blend(k.ground, k.rule, 0.5)),
                );
            }
            painter.text(
                Pos2::new(body.left(), y),
                Align2::LEFT_CENTER,
                clip(name, 13),
                kaos_system::ui::theme::medium(11.5),
                k.ink,
            );
        }
        // Where each dot is drawn.
        let place = |dot: &Dot| -> Pos2 {
            let lift = match dot.kind {
                Kind::Pleroma | Kind::Aeon => -per * 0.22,
                Kind::Archon => -per * 0.05,
                Kind::Power | Kind::Angel => per * 0.18,
            };
            let y = y_of(dot.row) + lift + dot.jitter * per * 0.025;
            if dot.rate > 0.0 {
                Pos2::new(rate_x(axis_area, dot.rate) + dot.jitter * 0.9, y)
            } else {
                Pos2::new(still.center().x + dot.jitter * 2.4, y)
            }
        };
        let selected = self.selected.as_ref();
        for dot in &time.dots {
            let p = place(dot);
            let tone = match dot.kind {
                Kind::Pleroma | Kind::Aeon => k.ink,
                Kind::Archon => k.secondary,
                Kind::Power | Kind::Angel => blend(k.ground, k.mid, 0.75),
            };
            if dot.lo > 0.0 && dot.hi / dot.lo > 1.0001 {
                painter.hline(
                    rate_x(axis_area, dot.lo)..=rate_x(axis_area, dot.hi),
                    p.y,
                    Stroke::new(1.0, blend(k.ground, tone, 0.5)),
                );
            }
            let r = match dot.kind {
                Kind::Pleroma | Kind::Aeon => 4.0,
                Kind::Archon => 3.2,
                Kind::Power | Kind::Angel => 2.2,
            };
            if dot.rate > 0.0 {
                painter.circle_filled(p, r, tone);
            } else {
                painter.circle(p, r + 0.6, k.ground, Stroke::new(1.3, k.focus()));
            }
            if dot.key.is_some() && dot.key.as_ref() == selected {
                painter.circle_stroke(p, r + 3.5, Stroke::new(1.5, k.focus()));
            }
        }
        let hit = ui.interact(body, ui.id().with("monitor-clock-map"), Sense::click());
        if let Some(pointer) = hit.hover_pos() {
            let near = time
                .dots
                .iter()
                .map(|dot| (dot, place(dot).distance(pointer)))
                .filter(|(_, d)| *d < 8.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(dot, _)| dot);
            if let Some(dot) = near {
                painter.circle_stroke(place(dot), 7.0, Stroke::new(1.0, k.ink));
                let pace = match &dot.frozen_by {
                    Some(by) => format!("stands still · {} is frozen", by.describe()),
                    None => format!("×{} against the wall", super::tempo::rate_label(dot.rate)),
                };
                let range = if dot.lo > 0.0 && dot.hi / dot.lo > 1.0001 {
                    format!(
                        "\nran ×{} to ×{} over {}",
                        super::tempo::rate_label(dot.lo),
                        super::tempo::rate_label(dot.hi),
                        span(time.to - time.from)
                    )
                } else {
                    String::new()
                };
                let stood = if dot.stood && dot.rate > 0.0 {
                    "\nstood still for part of the window"
                } else {
                    ""
                };
                let tip = format!(
                    "{} · {pace}{range}{stood}{}",
                    dot.title,
                    if dot.key.is_some() {
                        "\nClick to select it"
                    } else {
                        ""
                    }
                );
                let clicked = hit
                    .clone()
                    .on_hover_text(tip)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
                if clicked {
                    if let Some(key) = &dot.key {
                        asks.push(Do::Select(key.clone()));
                    }
                }
            }
        }
    }

    /// The cost of time: each Aeon's spend in the window beside the
    /// being-time its beings lived through it — a bent clock buys more
    /// being-time per wall hour, and this is what it was paid for.
    fn monitor_time_cost(
        &self,
        ui: &mut egui::Ui,
        k: Ink,
        rect: Rect,
        time: Option<&TimeBoard>,
        asks: &mut Vec<Do>,
    ) {
        let painter = ui.painter_at(rect);
        let Some(time) = time else {
            let body = card(&painter, k, rect, "Cost of time", "");
            empty_note(&painter, k, body, "The clocks are being read.");
            return;
        };
        let body = card(
            &painter,
            k,
            rect,
            "Cost of time",
            &format!("spend vs being-time lived in {}", span(time.to - time.from)),
        );
        if time.costs.is_empty() {
            empty_note(&painter, k, body, "No Aeon is here yet.");
            return;
        }
        let longest = time
            .costs
            .iter()
            .map(|c| c.lived.max(c.wall))
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        let dearest = time
            .costs
            .iter()
            .map(|c| c.spend.prompt + c.spend.output)
            .max()
            .unwrap_or(0)
            .max(1) as f32;
        let per = ((body.height() - 4.0) / time.costs.len() as f32).clamp(ROW, 2.4 * ROW);
        for (n, cost) in time.costs.iter().enumerate() {
            let row = Rect::from_min_size(
                Pos2::new(body.left(), body.top() + n as f32 * per),
                Vec2::new(body.width(), per - 6.0),
            );
            let hit = ui.interact(row, ui.id().with(("monitor-cost", n)), Sense::click());
            if hit.hovered() {
                painter.rect_filled(
                    row.expand2(Vec2::new(4.0, 0.0)),
                    4.0,
                    blend(k.ground, k.fill, 0.6),
                );
            }
            let top = row.top() + 9.0;
            painter.text(
                Pos2::new(row.left(), top),
                Align2::LEFT_CENTER,
                clip(&cost.name, 16),
                kaos_system::ui::theme::medium(12.5),
                k.ink,
            );
            let pace = if cost.wall == 0 {
                0.0
            } else {
                cost.lived as f64 / cost.wall as f64
            };
            painter.text(
                Pos2::new(row.right(), top),
                Align2::RIGHT_CENTER,
                format!(
                    "{} lived · ×{:.2} the wall · {}",
                    being_time(cost.lived),
                    pace,
                    counted(cost.beings, "being", "beings")
                ),
                FontId::monospace(10.0),
                k.mid,
            );
            let lane = row.width() * 0.5;
            // Being-time lived, with a tick where the wall would have left it.
            let lived = Rect::from_min_size(Pos2::new(row.left(), top + 9.0), Vec2::new(lane, 5.0));
            painter.rect_filled(lived, 2.5, blend(k.ground, k.fill, 0.9));
            painter.rect_filled(
                Rect::from_min_size(
                    lived.min,
                    Vec2::new(lane * cost.lived as f32 / longest, 5.0),
                ),
                2.5,
                k.secondary,
            );
            let wall_x = lived.left() + lane * cost.wall as f32 / longest;
            painter.vline(
                wall_x,
                lived.top() - 3.0..=lived.bottom() + 3.0,
                Stroke::new(1.5, k.ink),
            );
            // Tokens spent.
            let tokens = cost.spend.prompt + cost.spend.output;
            let spent_bar = Rect::from_min_size(
                Pos2::new(row.left(), lived.bottom() + 5.0),
                Vec2::new(lane, 5.0),
            );
            painter.rect_filled(spent_bar, 2.5, blend(k.ground, k.fill, 0.9));
            painter.rect_filled(
                Rect::from_min_size(
                    spent_bar.min,
                    Vec2::new(lane * tokens as f32 / dearest, 5.0),
                ),
                2.5,
                k.accent,
            );
            let hours = cost.lived as f64 / HOUR as f64;
            let rate = if hours > 0.0 && tokens > 0 {
                format!(
                    "{}/being-hour",
                    kaos_core::tokens::compact((tokens as f64 / hours).round() as u64)
                )
            } else if tokens > 0 {
                "spent while still".into()
            } else {
                "nothing spent".into()
            };
            painter.text(
                Pos2::new(row.right(), lived.bottom() + 2.0),
                Align2::RIGHT_CENTER,
                format!("{} tok · {rate}", spent(cost.spend)),
                FontId::proportional(10.5),
                k.faint,
            );
            let tip = format!(
                "{}: its {} lived {} of their own time in {} of the wall (the tick: {} with the wall), and spent {} tokens. Click to select it",
                cost.name,
                counted(cost.beings, "being", "beings"),
                being_time(cost.lived),
                span(time.to - time.from),
                being_time(cost.wall),
                spent(cost.spend)
            );
            if hit.on_hover_text(tip).clicked() {
                asks.push(Do::Select(cost.key.clone()));
            }
        }
        // The key, in words as well as colour.
        let y = body.bottom() - 2.0;
        let x = legend(
            &painter,
            k,
            Pos2::new(body.right(), y),
            |p, r| {
                p.rect_filled(r.shrink2(Vec2::new(0.0, 2.0)), 1.5, k.accent);
            },
            "tokens",
        );
        let x = legend(
            &painter,
            k,
            Pos2::new(x, y),
            |p, r| {
                p.vline(r.center().x, r.y_range(), Stroke::new(1.5, k.ink));
            },
            "with the wall",
        );
        legend(
            &painter,
            k,
            Pos2::new(x, y),
            |p, r| {
                p.rect_filled(r.shrink2(Vec2::new(0.0, 2.0)), 1.5, k.secondary);
            },
            "being-time",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::arrange::Clip;
    use super::super::{Aeon, Archon};
    use super::*;
    use kaos_universe::chronicle::Fact;

    fn angel(god: &str, id: u64, cell: Cell) -> Angel {
        Angel {
            key: Key::Being(god.into(), id),
            id,
            name: format!("Angel {id}"),
            task: String::new(),
            model: if id.is_multiple_of(2) {
                "ollama:qwen3:14b".into()
            } else {
                "openrouter:z-ai/glm-5.3".into()
            },
            status: String::new(),
            cell,
            manager: id == 1,
            boss: None,
            program: false,
            permanent: false,
            queued: 0,
            spend: Usage::default(),
        }
    }

    fn model() -> Model {
        let archon = |id: &str, held: bool, angels: Vec<Angel>| Archon {
            key: Key::God(id.into()),
            id: id.into(),
            name: id.to_uppercase(),
            universe: "u".into(),
            root: std::path::PathBuf::from(id),
            auto: true,
            held,
            programs: Vec::new(),
            angels,
            spend: Usage::default(),
        };
        Model {
            aeons: vec![Aeon {
                key: Key::Universe("u".into()),
                id: "u".into(),
                name: "U".into(),
                archons: vec![
                    archon(
                        "a",
                        false,
                        vec![
                            angel("a", 1, Cell::Working),
                            angel("a", 2, Cell::Failed),
                            angel("a", 3, Cell::Idle),
                        ],
                    ),
                    archon(
                        "b",
                        true,
                        vec![angel("b", 1, Cell::Held), angel("b", 2, Cell::Idle)],
                    ),
                ],
                spend: Usage::default(),
            }],
            stamp: 1,
        }
    }

    fn turn(god: &str, being: u64, start: u64, end: Option<u64>, outcome: Outcome) -> Clip {
        Clip {
            key: ClipKey {
                god: god.into(),
                being: Some(being),
                start,
            },
            aeon: "u".into(),
            end,
            outcome,
            opened: None,
            closed: end.map(|at| Fact {
                at,
                universe: "u".into(),
                god: god.into(),
                subject: being.to_string(),
                verb: "failed".into(),
                object: String::new(),
                weight: 1,
                text: "boom".into(),
            }),
        }
    }

    #[test]
    fn the_board_counts_live_turns_failures_and_concurrency() {
        let to = 10 * HOUR;
        let clips = vec![
            turn(
                "a",
                2,
                to - 50 * MINUTE,
                Some(to - 40 * MINUTE),
                Outcome::Failed,
            ),
            turn(
                "a",
                3,
                to - 30 * MINUTE,
                Some(to - 20 * MINUTE),
                Outcome::Done,
            ),
            turn(
                "b",
                2,
                to - 25 * MINUTE,
                Some(to - 15 * MINUTE),
                Outcome::Done,
            ),
            turn("a", 1, to - 5 * MINUTE, None, Outcome::Open),
            // Before the window: not counted.
            turn(
                "b",
                2,
                to - 3 * HOUR,
                Some(to - 3 * HOUR + MINUTE),
                Outcome::Failed,
            ),
        ];
        let board = measure(&model(), &clips, &[], to, HOUR, None);
        assert_eq!((board.done, board.failed), (2, 1));
        assert_eq!(board.live.len(), 1, "the working Angel's open turn is live");
        assert_eq!(board.live[0].angel.id, 1);
        assert_eq!(board.failures.len(), 1);
        assert_eq!(
            board.failures[0].angel.map(|(id, _)| id),
            Some(2),
            "a failure is retryable while it is the Angel's latest"
        );
        assert_eq!(
            board.busy.iter().max(),
            Some(&2),
            "two turns overlapped between -25m and -20m"
        );
        assert_eq!(board.median, Some(10 * MINUTE));
        assert_eq!(
            board.voices.first().map(|v| v.working),
            Some(1),
            "the busiest model leads"
        );
    }

    #[test]
    fn the_clock_map_and_the_cost_of_time_read_the_fixture_clocks() {
        let store = std::env::temp_dir().join(format!(
            "kaos-loom-monitor-time-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&store).unwrap();
        let mut studio = Studio::open_in(store.clone());
        super::super::tests::populate(&mut studio, &store);
        super::super::atlas::tests::pin_time_fixture(&mut studio);
        let atlas = studio.loom.atlas.clone().unwrap();
        let now = now_ms() / MINUTE * MINUTE;
        let time = measure_time(&atlas, now - HOUR, now, &[]);
        assert_eq!(time.rows.len(), 4, "the Pleroma and three Aeons");
        let dot = |key: Key| {
            time.dots
                .iter()
                .find(|d| d.key.as_ref() == Some(&key))
                .unwrap()
                .clone()
        };
        let kenoma = dot(Key::Universe("kenoma".into()));
        assert!((kenoma.rate - 2.0).abs() < 1e-9);
        assert_eq!(time.rows[kenoma.row].0, "Kenoma");
        let frozen = dot(Key::God("kenoma-1".into()));
        assert_eq!(frozen.rate, 0.0);
        assert!(
            frozen.stood && (frozen.hi - 2.0).abs() < 1e-9,
            "ran ×2 until it froze: {frozen:?}"
        );
        let angel = dot(Key::Being("kenoma-0".into(), 10));
        assert!((angel.rate - 1.0).abs() < 1e-9 && !angel.stood);
        let cost = |id: &str| {
            time.costs
                .iter()
                .find(|c| c.key == Key::Universe(id.into()))
                .unwrap()
                .clone()
        };
        let origin = cost("origin");
        assert_eq!(origin.lived, origin.wall, "Origin runs with the wall");
        let kenoma = cost("kenoma");
        assert!(
            kenoma.lived > kenoma.wall,
            "×2 lives more than the wall, frozen or not: {kenoma:?}"
        );
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn a_scope_keeps_only_its_archon() {
        let to = 10 * HOUR;
        let clips = vec![
            turn(
                "a",
                3,
                to - 30 * MINUTE,
                Some(to - 20 * MINUTE),
                Outcome::Done,
            ),
            turn(
                "b",
                2,
                to - 25 * MINUTE,
                Some(to - 15 * MINUTE),
                Outcome::Done,
            ),
        ];
        let board = measure(&model(), &clips, &[], to, HOUR, Some("b"));
        assert_eq!(board.done, 1);
        assert_eq!(board.loads.len(), 1);
        assert_eq!(board.loads[0].archons, vec!["b".to_string()]);
        assert_eq!(board.loads[0].held, 1);
    }

    #[test]
    fn a_failure_the_angel_moved_on_from_is_not_retryable() {
        let to = 10 * HOUR;
        let clips = vec![
            turn(
                "a",
                2,
                to - 50 * MINUTE,
                Some(to - 40 * MINUTE),
                Outcome::Failed,
            ),
            turn(
                "a",
                2,
                to - 30 * MINUTE,
                Some(to - 20 * MINUTE),
                Outcome::Done,
            ),
        ];
        let board = measure(&model(), &clips, &[], to, HOUR, None);
        assert_eq!(board.failures.len(), 1);
        assert!(board.failures[0].angel.is_none());
    }

    #[test]
    fn the_last_line_of_a_log_is_read_from_its_tail() {
        let dir = std::env::temp_dir().join(format!("kaos-monitor-tail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("host.log");
        let mut text = "x".repeat(9_000);
        text.push_str("\nfirst\nsecond pass done\n\n");
        std::fs::write(&path, text).unwrap();
        assert_eq!(last_line(&path).as_deref(), Some("second pass done"));
        assert_eq!(last_line(&dir.join("missing.log")), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
