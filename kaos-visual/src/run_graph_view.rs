//! A run's live graph, drawn: every branch as a card in the tree its squares
//! open, every model call as a bar on a timeline, and an inspector for the
//! one a person is reading.
//!
//! The run's own stream cannot show a parallel run — the language buffers a
//! branch's events until its square joins — so this reads the graph file the
//! run writes live ([`kaos_core::run_graph`]) through the same [`Tail`] and
//! into the same [`RunGraph`] the terminal watcher uses. Nothing here parses
//! the file; it only lays the model out and draws it.
//!
//! Layout is left to right: a branch's card, then to its right one box per
//! square it opened, holding that square's branches (a grid when they are
//! leaves, a stack when they open squares of their own). A square that has
//! joined folds to a one-line chip, and a branch's run of joined squares folds
//! further into one "earlier squares" chip, so a lane that has looped for a
//! day is still one card and two lines tall.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use kaos_core::run_graph::{self, BranchState, Call, CallStatus, Control, RunGraph, Tail};

use crate::theme::{blend, Ink, State};

// ── geometry ───────────────────────────────────────────────────────────────

/// A branch card at zoom 1.
pub(crate) const CARD: Vec2 = Vec2::new(236.0, 84.0);
/// A folded square (or run of squares) at zoom 1.
pub(crate) const CHIP: Vec2 = Vec2::new(236.0, 30.0);
/// Between a card and the squares it opened.
const GAP_X: f32 = 44.0;
/// Between stacked or gridded things.
const GAP_Y: f32 = 10.0;
/// Inside a square's box.
const PAD: f32 = 10.0;
/// A square box's caption band.
const HEAD: f32 = 22.0;
/// The widest a square's grid of leaf branches gets.
const COLS: usize = 3;

/// The timeline's label gutter, row height and axis band.
const GUTTER: f32 = 176.0;
const ROW_H: f32 = 24.0;
const AXIS_H: f32 = 22.0;

/// The most transcript lines a log draws; copy-all still copies every one.
const LOG_CAP: usize = 3000;

/// How often the file is read while the run is alive.
const POLL: Duration = Duration::from_millis(250);

// ── the model, shaped for drawing ─────────────────────────────────────────

/// `s0:b2/s11:b3` → `s11:b3`; `root` → `root`.
pub(crate) fn short(scope: &str) -> &str {
    scope.rsplit('/').next().unwrap_or(scope)
}

/// The square a branch belongs to: `s0:b2/s11:b3` → `s11`.
pub(crate) fn square_of(scope: &str) -> &str {
    let last = short(scope);
    last.split(':').next().unwrap_or(last)
}

/// Something the graph draws: a branch's card, a folded square, or a folded
/// run of a branch's earlier squares.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Branch(String),
    Group { parent: String, square: String },
    History(String),
}

impl Key {
    /// The spelling kept in the expanded set.
    fn token(&self) -> String {
        match self {
            Key::Branch(scope) => format!("b|{scope}"),
            Key::Group { parent, square } => format!("g|{parent}|{square}"),
            Key::History(parent) => format!("h|{parent}"),
        }
    }

    /// The branch this thing hangs from (a card's own parent branch).
    fn parent(&self) -> Option<String> {
        match self {
            Key::Branch(scope) => run_graph::parent_scope(scope),
            Key::Group { parent, .. } | Key::History(parent) => Some(parent.clone()),
        }
    }
}

/// One drawn thing, in world coordinates (zoom 1, origin top-left).
#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub(crate) key: Key,
    pub(crate) rect: Rect,
    pub(crate) depth: usize,
    /// The calls drawn on this node's timeline row: a card's own, or every
    /// call under a chip.
    pub(crate) calls: Vec<usize>,
    /// How many branches a chip stands for (1 for a card).
    pub(crate) branches: usize,
    pub(crate) errors: usize,
    pub(crate) firing: bool,
    /// For a chip: how many squares it folds.
    pub(crate) squares: usize,
}

/// The box around one open square.
#[derive(Clone, Debug)]
pub(crate) struct GroupBox {
    pub(crate) parent: String,
    pub(crate) square: String,
    pub(crate) rect: Rect,
    pub(crate) joined: Option<u64>,
    pub(crate) count: usize,
}

/// A line from a card to something it opened.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Edge {
    pub(crate) from: Pos2,
    pub(crate) to: Pos2,
    pub(crate) live: bool,
}

/// The graph laid out.
#[derive(Clone, Debug, Default)]
pub(crate) struct Layout {
    /// In tree order: the order of the timeline's rows too.
    pub(crate) nodes: Vec<Node>,
    pub(crate) groups: Vec<GroupBox>,
    pub(crate) edges: Vec<Edge>,
    pub(crate) size: Vec2,
}

impl Layout {
    pub(crate) fn find(&self, key: &Key) -> Option<usize> {
        self.nodes.iter().position(|node| &node.key == key)
    }
}

/// What a person narrowed the view to.
#[derive(Clone, Debug, Default)]
pub(crate) struct Filter {
    pub(crate) text: String,
    pub(crate) firing: bool,
    pub(crate) errors: bool,
}

impl Filter {
    pub(crate) fn active(&self) -> bool {
        self.firing || self.errors || !self.text.trim().is_empty()
    }
}

/// The branches a filter keeps: every match and every ancestor of one, so a
/// match is always drawn where it lives. `None` when nothing is filtered.
pub(crate) fn visible(g: &RunGraph, filter: &Filter) -> Option<HashSet<String>> {
    if !filter.active() {
        return None;
    }
    let needle = filter.text.trim().to_lowercase();
    let mut out: HashSet<String> = HashSet::new();
    for (scope, branch) in &g.branches {
        let errs = || {
            branch
                .calls
                .iter()
                .any(|&i| g.calls[i].status == Some(CallStatus::Error))
        };
        let text = || {
            needle.is_empty()
                || scope.to_lowercase().contains(&needle)
                || branch.calls.iter().any(|&i| {
                    let call = &g.calls[i];
                    call.label.to_lowercase().contains(&needle)
                        || contains(&call.output, &needle)
                        || call
                            .transcript
                            .iter()
                            .any(|(_, _, line)| contains(line, &needle))
                })
        };
        if (!filter.firing || g.firing(scope)) && (!filter.errors || errs()) && text() {
            let mut at = Some(scope.clone());
            while let Some(scope) = at {
                if !out.insert(scope.clone()) {
                    break;
                }
                at = g.branches.get(&scope).and_then(|b| b.parent.clone());
            }
        }
    }
    out.insert("root".to_string());
    Some(out)
}

/// What the layout needs besides the graph.
pub(crate) struct Shape<'a> {
    /// Tokens of joined squares and histories a person opened.
    pub(crate) expanded: &'a BTreeSet<String>,
    /// Branches whose squares a person folded away.
    pub(crate) folded: &'a BTreeSet<String>,
    pub(crate) visible: Option<&'a HashSet<String>>,
}

struct Placer<'a> {
    g: &'a RunGraph,
    shape: &'a Shape<'a>,
    out: Layout,
}

/// Every call, branch, error and firing flag under a set of branches.
fn gather(g: &RunGraph, scopes: &[&str]) -> (Vec<usize>, usize, usize, bool) {
    let mut calls = Vec::new();
    let mut branches = 0;
    let mut stack: Vec<&str> = scopes.to_vec();
    while let Some(scope) = stack.pop() {
        let Some(b) = g.branches.get(scope) else {
            continue;
        };
        branches += 1;
        calls.extend_from_slice(&b.calls);
        stack.extend(b.children.iter().map(String::as_str));
    }
    calls.sort_unstable();
    let errors = calls
        .iter()
        .filter(|&&i| g.calls[i].status == Some(CallStatus::Error))
        .count();
    let firing = calls.iter().any(|&i| g.calls[i].running());
    (calls, branches, errors, firing)
}

impl<'a> Placer<'a> {
    fn shown(&self, scope: &str) -> bool {
        self.shape.visible.is_none_or(|v| v.contains(scope))
    }

    /// The squares under a branch that are drawn, in the order they opened.
    fn groups(&self, scope: &str) -> Vec<(&'a str, Vec<&'a str>)> {
        let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
        if self.shape.folded.contains(scope) {
            return groups;
        }
        let Some(branch) = self.g.branches.get(scope) else {
            return groups;
        };
        for child in &branch.children {
            if !self.shown(child) {
                continue;
            }
            let square = square_of(child);
            match groups.iter_mut().find(|(s, _)| *s == square) {
                Some((_, kids)) => kids.push(child),
                None => groups.push((square, vec![child])),
            }
        }
        groups
    }

    fn joined(&self, kids: &[&str]) -> Option<u64> {
        kids.iter()
            .map(|k| self.g.branches.get(*k).and_then(|b| b.joined))
            .try_fold(0u64, |acc, at| at.map(|at| acc.max(at)))
    }

    fn chip(&mut self, key: Key, at: Pos2, depth: usize, scopes: &[&str], squares: usize) -> Rect {
        let (calls, branches, errors, firing) = gather(self.g, scopes);
        let rect = Rect::from_min_size(at, CHIP);
        self.out.nodes.push(Node {
            key,
            rect,
            depth,
            calls,
            branches,
            errors,
            firing,
            squares,
        });
        rect
    }

    /// Place a branch's card at `at` and everything it opened to its right;
    /// returns the size the whole subtree took.
    fn place(&mut self, scope: &str, at: Pos2, depth: usize) -> Vec2 {
        let own = self
            .g
            .branches
            .get(scope)
            .map(|b| b.calls.clone())
            .unwrap_or_default();
        let errors = own
            .iter()
            .filter(|&&i| self.g.calls[i].status == Some(CallStatus::Error))
            .count();
        self.out.nodes.push(Node {
            key: Key::Branch(scope.to_string()),
            rect: Rect::from_min_size(at, CARD),
            depth,
            firing: self.g.firing(scope),
            calls: own,
            branches: 1,
            errors,
            squares: 0,
        });
        let groups = self.groups(scope);
        if groups.is_empty() {
            return CARD;
        }
        let filtering = self.shape.visible.is_some();
        let collapsed: Vec<bool> = groups
            .iter()
            .map(|(square, kids)| {
                let key = Key::Group {
                    parent: scope.to_string(),
                    square: square.to_string(),
                };
                !filtering
                    && self.joined(kids).is_some()
                    && !self.shape.expanded.contains(&key.token())
            })
            .collect();
        let folded_count = collapsed.iter().filter(|c| **c).count();
        let history = folded_count >= 2
            && !self
                .shape
                .expanded
                .contains(&Key::History(scope.to_string()).token());

        let anchor = Pos2::new(at.x + CARD.x, at.y + CARD.y * 0.5);
        let gx = at.x + CARD.x + GAP_X;
        let mut gy = at.y;
        let mut width: f32 = 0.0;
        if history {
            let scopes: Vec<&str> = groups
                .iter()
                .zip(&collapsed)
                .filter(|(_, c)| **c)
                .flat_map(|((_, kids), _)| kids.iter().copied())
                .collect();
            let rect = self.chip(
                Key::History(scope.to_string()),
                Pos2::new(gx, gy),
                depth + 1,
                &scopes,
                folded_count,
            );
            self.out.edges.push(Edge {
                from: anchor,
                to: rect.left_center(),
                live: false,
            });
            gy = rect.bottom() + GAP_Y;
            width = width.max(rect.width());
        }
        for ((square, kids), folded) in groups.iter().zip(&collapsed) {
            if *folded {
                if history {
                    continue;
                }
                let rect = self.chip(
                    Key::Group {
                        parent: scope.to_string(),
                        square: square.to_string(),
                    },
                    Pos2::new(gx, gy),
                    depth + 1,
                    kids,
                    1,
                );
                self.out.edges.push(Edge {
                    from: anchor,
                    to: rect.left_center(),
                    live: false,
                });
                gy = rect.bottom() + GAP_Y;
                width = width.max(rect.width());
                continue;
            }
            let leaves = kids.iter().all(|kid| self.groups(kid).is_empty());
            let top = gy + HEAD;
            let inner = if leaves {
                let n = kids.len();
                let cols = match n {
                    0..=3 => n.max(1),
                    4 => 2,
                    _ => COLS,
                };
                let rows = n.div_ceil(cols);
                for (i, kid) in kids.iter().enumerate() {
                    let (col, row) = (i % cols, i / cols);
                    let pos = Pos2::new(
                        gx + PAD + col as f32 * (CARD.x + GAP_Y),
                        top + row as f32 * (CARD.y + GAP_Y),
                    );
                    self.place(kid, pos, depth + 1);
                }
                Vec2::new(
                    cols as f32 * CARD.x + (cols as f32 - 1.0) * GAP_Y,
                    rows as f32 * CARD.y + (rows as f32 - 1.0).max(0.0) * GAP_Y,
                )
            } else {
                let mut cy = top;
                let mut w: f32 = 0.0;
                for kid in kids {
                    let size = self.place(kid, Pos2::new(gx + PAD, cy), depth + 1);
                    cy += size.y + GAP_Y;
                    w = w.max(size.x);
                }
                Vec2::new(w, cy - GAP_Y - top)
            };
            let rect = Rect::from_min_size(
                Pos2::new(gx, gy),
                Vec2::new(inner.x + PAD * 2.0, HEAD + inner.y + PAD),
            );
            let joined = self.joined(kids);
            self.out.groups.push(GroupBox {
                parent: scope.to_string(),
                square: square.to_string(),
                rect,
                joined,
                count: kids.len(),
            });
            self.out.edges.push(Edge {
                from: anchor,
                to: Pos2::new(rect.left(), rect.top() + HEAD * 0.5),
                live: joined.is_none() && kids.iter().any(|k| self.g.busy(k)),
            });
            gy = rect.bottom() + GAP_Y;
            width = width.max(rect.width());
        }
        Vec2::new(CARD.x + GAP_X + width, (gy - GAP_Y - at.y).max(CARD.y))
    }
}

/// Lay the graph out. Pure: the same graph and shape give the same layout.
pub(crate) fn layout(g: &RunGraph, shape: &Shape) -> Layout {
    let mut placer = Placer {
        g,
        shape,
        out: Layout::default(),
    };
    if g.branches.contains_key("root") {
        placer.out.size = placer.place("root", Pos2::ZERO, 0);
    }
    placer.out
}

// ── time ───────────────────────────────────────────────────────────────────

/// Maps run time (ms since the epoch) onto the timeline's x axis.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TimeMap {
    pub(crate) left: f32,
    pub(crate) width: f32,
    pub(crate) start: f64,
    pub(crate) end: f64,
}

impl TimeMap {
    pub(crate) fn x(&self, t: f64) -> f32 {
        self.left + ((t - self.start) / (self.end - self.start).max(1.0)) as f32 * self.width
    }
    pub(crate) fn t(&self, x: f32) -> f64 {
        self.start
            + f64::from(x - self.left) / f64::from(self.width.max(1.0)) * (self.end - self.start)
    }
    pub(crate) fn ms_per_px(&self) -> f64 {
        (self.end - self.start) / f64::from(self.width.max(1.0))
    }
    /// A call's bar, clipped to the visible span; `None` when off screen.
    pub(crate) fn bar(&self, call: &Call, now: u64) -> Option<(f32, f32)> {
        let start = call.started as f64;
        let end = call.finished.unwrap_or(now).max(call.started) as f64;
        if end < self.start || start > self.end {
            return None;
        }
        let x0 = self.x(start.max(self.start));
        let x1 = self.x(end.min(self.end)).max(x0 + 2.0);
        Some((x0, x1))
    }
}

const STEPS: [u64; 16] = [
    1_000, 2_000, 5_000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000, 600_000, 900_000,
    1_800_000, 3_600_000, 7_200_000, 21_600_000, 43_200_000,
];

/// The tick interval that leaves at least `min_px` between labels.
pub(crate) fn tick_step(ms_per_px: f64, min_px: f64) -> u64 {
    STEPS
        .iter()
        .copied()
        .find(|step| *step as f64 / ms_per_px.max(1e-9) >= min_px)
        .unwrap_or(86_400_000)
}

/// Ticks for the span, at multiples of the step since `origin`, labelled as
/// time into the run.
pub(crate) fn ticks(map: &TimeMap, origin: u64) -> Vec<(f32, String)> {
    let step = tick_step(map.ms_per_px(), 84.0) as f64;
    let origin = origin as f64;
    let mut t = ((map.start - origin) / step).ceil() * step + origin;
    let mut out = Vec::new();
    while t <= map.end && out.len() < 200 {
        // Before the run began there is nothing to count: a gridline, no label.
        let label = if t < origin {
            String::new()
        } else {
            clock((t - origin) as u64)
        };
        out.push((map.x(t), label));
        t += step;
    }
    out
}

/// `m:ss`, or `h:mm:ss` past an hour.
pub(crate) fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// A duration a person reads at a glance.
pub(crate) fn duration(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else if ms < 3_600_000 {
        format!("{}m{:02}s", ms / 60_000, ms / 1000 % 60)
    } else {
        format!("{}h{:02}m", ms / 3_600_000, ms / 60_000 % 60)
    }
}

// ── a call's output ───────────────────────────────────────────────────────

/// ASCII-case-insensitive `contains`; `needle` already lowercase. Byte
/// offsets stay valid, which highlighting needs.
fn contains(hay: &str, needle: &str) -> bool {
    !needle.is_empty() && hay.to_ascii_lowercase().contains(needle)
}

/// The call a branch shows: the one it is firing, else its latest.
pub(crate) fn current_call(g: &RunGraph, scope: &str) -> Option<usize> {
    let b = g.branches.get(scope)?;
    b.calls
        .iter()
        .rev()
        .find(|&&i| g.calls[i].running())
        .or(b.calls.last())
        .copied()
}

/// A call's lines in order as `(at, narration, text)`: its transcript, or
/// its steps for a graph written before transcripts existed.
pub(crate) fn lines(call: &Call) -> Vec<(u64, bool, &str)> {
    if call.transcript.is_empty() {
        call.steps
            .iter()
            .map(|(at, t)| (*at, true, t.as_str()))
            .collect()
    } else {
        call.transcript
            .iter()
            .map(|(at, n, t)| (*at, *n, t.as_str()))
            .collect()
    }
}

/// Whether a line says anything: a lone `{` or `],` of printed JSON is not a
/// preview.
fn says_something(text: &str) -> bool {
    text.chars().filter(|c| c.is_alphanumeric()).count() >= 3
}

/// One line, its runs of spaces closed up.
fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The latest line worth previewing: printed output first, narration if the
/// call has printed nothing else.
pub(crate) fn last_line(call: &Call) -> Option<String> {
    let all = lines(call);
    all.iter()
        .rev()
        .find(|(_, n, t)| !*n && says_something(t))
        .or_else(|| all.iter().rev().find(|(_, _, t)| says_something(t)))
        .map(|(_, _, t)| squeeze(t))
}

/// The last `n` lines worth reading, oldest first.
pub(crate) fn tail_lines(call: &Call, n: usize) -> Vec<String> {
    let mut out: Vec<String> = lines(call)
        .iter()
        .rev()
        .filter(|(_, _, t)| !t.trim().is_empty())
        .take(n)
        .map(|(_, _, t)| t.trim_end().to_string())
        .collect();
    out.reverse();
    out
}

/// How many lines of a call's log match `needle` (lowercase).
pub(crate) fn match_count(call: &Call, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    lines(call)
        .iter()
        .filter(|(_, _, t)| contains(t, needle))
        .count()
}

/// The whole log as text, for copy-all.
pub(crate) fn log_text(call: &Call) -> String {
    lines(call)
        .iter()
        .map(|(at, narration, t)| {
            format!(
                "+{} {}{}",
                clock(at.saturating_sub(call.started)),
                if *narration { "» " } else { "" },
                t
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A hover card of a call's last lines.
fn tail_tooltip(ui: &mut egui::Ui, k: Ink, call: &Call) {
    let tail = tail_lines(call, 8);
    if tail.is_empty() {
        ui.colored_label(k.faint, "nothing printed yet");
        return;
    }
    ui.set_max_width(560.0);
    for line in tail {
        let line: String = if line.chars().count() > 110 {
            line.chars().take(109).collect::<String>() + "\u{2026}"
        } else {
            line
        };
        ui.label(
            egui::RichText::new(line)
                .monospace()
                .size(11.0)
                .color(k.ink),
        );
    }
}

/// One log line: its offset, then its text, matches marked.
fn log_job(
    k: Ink,
    start: u64,
    at: u64,
    narration: bool,
    text: &str,
    needle: &str,
    current: bool,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let mono =
        |size: f32, colour: Color32| egui::TextFormat::simple(FontId::monospace(size), colour);
    job.append(
        &format!("+{:<6}", clock(at.saturating_sub(start))),
        0.0,
        mono(10.5, k.faint),
    );
    let colour = if narration { k.secondary } else { k.ink };
    if narration {
        job.append("\u{00bb} ", 0.0, mono(11.5, k.secondary));
    }
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    if !needle.is_empty() {
        while let Some(found) = lower[from..].find(needle) {
            let a = from + found;
            let b = a + needle.len();
            job.append(&text[from..a], 0.0, mono(11.5, colour));
            let mut mark = mono(11.5, if current { k.on_accent() } else { k.ink });
            mark.background = if current {
                k.warning()
            } else {
                k.wash(State::Warning)
            };
            job.append(&text[a..b], 0.0, mark);
            from = b;
        }
    }
    job.append(&text[from..], 0.0, mono(11.5, colour));
    job
}

/// What a person did to a log this frame.
#[derive(Default)]
struct LogOut {
    at_bottom: bool,
}

/// A call's whole log, live: newest at the bottom and followed there until
/// the reader scrolls up. `current` is the match ordinal to mark; `jump`
/// scrolls it into view; `to_bottom` returns to live.
#[allow(clippy::too_many_arguments)]
fn log_view(
    ui: &mut egui::Ui,
    k: Ink,
    call: &Call,
    needle: &str,
    current: Option<usize>,
    jump: bool,
    to_bottom: bool,
    salt: impl std::hash::Hash,
    max_height: f32,
) -> LogOut {
    // Following the bottom is egui's stick-to-bottom, except while a match
    // is being brought into view, which it would otherwise undo.
    let stick = !jump;
    let all = lines(call);
    let skip = all.len().saturating_sub(LOG_CAP);
    let mut ordinal = all[..skip]
        .iter()
        .filter(|(_, _, t)| contains(t, needle))
        .count();
    let output = egui::ScrollArea::vertical()
        .id_salt(salt)
        .stick_to_bottom(stick)
        .auto_shrink([false, false])
        .max_height(max_height.max(60.0))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if skip > 0 {
                ui.colored_label(
                    k.faint,
                    format!("{skip} earlier lines not drawn \u{00b7} copy all has them"),
                );
            }
            if all.is_empty() {
                ui.colored_label(
                    k.faint,
                    if call.running() {
                        "nothing printed yet"
                    } else {
                        "this call printed nothing"
                    },
                );
            }
            for (at, narration, text) in &all[skip..] {
                let matched = contains(text, needle);
                let is_current = matched && current == Some(ordinal);
                let mut job = log_job(k, call.started, *at, *narration, text, needle, is_current);
                job.wrap.max_width = ui.available_width();
                let response = ui.add(egui::Label::new(job).selectable(true));
                if matched {
                    if is_current && jump {
                        response.scroll_to_me(Some(egui::Align::Center));
                    }
                    ordinal += 1;
                }
            }
            if to_bottom {
                ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
            }
        });
    LogOut {
        at_bottom: output.state.offset.y + output.inner_rect.height()
            >= output.content_size.y - 6.0,
    }
}

// ── colour ─────────────────────────────────────────────────────────────────

fn state_colour(k: Ink, state: BranchState) -> Color32 {
    match state {
        BranchState::Firing => k.accent,
        BranchState::Active => k.secondary,
        BranchState::Waiting => k.faint,
        BranchState::Joined => k.success(),
    }
}

fn state_word(state: BranchState) -> &'static str {
    match state {
        BranchState::Firing => "firing",
        BranchState::Active => "idle",
        BranchState::Waiting => "waiting",
        BranchState::Joined => "joined",
    }
}

fn call_colour(k: Ink, call: &Call) -> Color32 {
    let base = match call.status {
        None => k.accent,
        Some(CallStatus::Ok) => k.success(),
        Some(CallStatus::Empty) => k.warning(),
        Some(CallStatus::Error) => k.danger,
    };
    if call.replay {
        blend(base, k.ground, 0.6)
    } else {
        base
    }
}

fn call_word(call: &Call) -> &'static str {
    match call.status {
        None => "firing",
        Some(CallStatus::Ok) => "ok",
        Some(CallStatus::Empty) => "empty",
        Some(CallStatus::Error) => "error",
    }
}

/// One line of text cut to `width` with an ellipsis.
fn fit(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    colour: Color32,
    width: f32,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.replace('\n', " "),
        egui::TextFormat::simple(font, colour),
    );
    job.wrap = egui::text::TextWrapping {
        max_width: width.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('\u{2026}'),
    };
    painter.layout_job(job)
}

// ── the run's state, as a chip ────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunState {
    Starting,
    Running,
    Paused,
    Ended,
    Dead,
}

impl RunState {
    fn word(self) -> &'static str {
        match self {
            RunState::Starting => "STARTING",
            RunState::Running => "RUNNING",
            RunState::Paused => "PAUSED",
            RunState::Ended => "ENDED",
            RunState::Dead => "DEAD",
        }
    }
    fn tone(self) -> State {
        match self {
            RunState::Starting => State::Info,
            RunState::Running => State::Accent,
            RunState::Paused => State::Warning,
            RunState::Ended => State::Success,
            RunState::Dead => State::Danger,
        }
    }
}

// ── the view ───────────────────────────────────────────────────────────────

/// One run graph, followed live.
pub(crate) struct GraphView {
    tail: Tail,
    graph: RunGraph,
    error: Option<String>,
    polled: Option<Instant>,
    alive: bool,
    paused: bool,
    /// Bumped whenever the drawn shape may have changed.
    generation: u64,
    laid: Option<(u64, Layout)>,
    /// A fixed "now", for tests.
    clock: Option<u64>,

    pub(crate) filter: Filter,
    expanded: BTreeSet<String>,
    folded: BTreeSet<String>,
    focus: Option<Key>,
    focus_call: Option<usize>,
    follow: bool,

    zoom: f32,
    pan: Vec2,
    auto_fit: bool,
    reveal: bool,

    span_ms: f64,
    tl_end: f64,
    tl_scroll: f32,

    confirm_stop: bool,
    notice: Option<String>,
    focus_filter: bool,

    /// A branch's earlier call a person picked; `None` follows its live one.
    pick: Option<usize>,
    /// The inspector log: which match is current, whether to scroll to it,
    /// and whether to return to the live bottom.
    hit: usize,
    /// Frames left to keep a match in view: the log's own stick-to-bottom
    /// settles a frame after new content, and must not win the first one.
    jump: u8,
    to_bottom: bool,
    at_bottom: bool,
    last_needle: String,
    /// Logs popped out into windows of their own, to watch side by side.
    pins: Vec<Pin>,
    pin_serial: u64,
    canvas_rect: Option<Rect>,
}

/// What a popped-out log follows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PinTarget {
    /// Whatever the branch is firing now, or did last.
    Branch(String),
    /// One call.
    Call(usize),
}

#[derive(Clone, Debug)]
pub(crate) struct Pin {
    pub(crate) target: PinTarget,
    id: u64,
    to_bottom: bool,
}

impl GraphView {
    /// Start following the graph at `path`.
    pub(crate) fn open(path: PathBuf) -> Self {
        let mut view = Self {
            tail: Tail::new(&path),
            graph: RunGraph::default(),
            error: None,
            polled: None,
            alive: false,
            paused: false,
            generation: 0,
            laid: None,
            clock: None,
            filter: Filter::default(),
            expanded: BTreeSet::new(),
            folded: BTreeSet::new(),
            focus: None,
            focus_call: None,
            follow: true,
            zoom: 1.0,
            pan: Vec2::splat(16.0),
            auto_fit: true,
            reveal: false,
            span_ms: 0.0,
            tl_end: 0.0,
            tl_scroll: 0.0,
            confirm_stop: false,
            notice: None,
            focus_filter: false,
            pick: None,
            hit: 0,
            jump: 0,
            to_bottom: false,
            at_bottom: true,
            last_needle: String::new(),
            pins: Vec::new(),
            pin_serial: 0,
            canvas_rect: None,
        };
        view.poll();
        view
    }

    /// A view of a graph already in memory, at a fixed time: for tests.
    #[cfg(test)]
    pub(crate) fn fixed(graph: RunGraph, now: u64) -> Self {
        let mut view = Self::open(PathBuf::from("/nonexistent/fixture.graph"));
        view.graph = graph;
        view.error = None;
        view.clock = Some(now);
        view.alive = true;
        view.polled = Some(Instant::now() + Duration::from_secs(3600));
        view
    }

    pub(crate) fn path(&self) -> &Path {
        self.tail.path()
    }

    /// The tab's title.
    pub(crate) fn title(&self) -> String {
        match self.graph.pid {
            Some(pid) => format!("graph \u{00b7} {pid}"),
            None => format!(
                "graph \u{00b7} {}",
                self.path()
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("run")
            ),
        }
    }

    fn poll(&mut self) {
        if self.clock.is_some() {
            return;
        }
        if self.polled.is_some_and(|at| at.elapsed() < POLL) {
            return;
        }
        self.polled = Some(Instant::now());
        match self.tail.poll(&mut self.graph) {
            Ok(applied) => {
                self.error = None;
                if applied > 0 {
                    self.generation += 1;
                }
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        self.alive = self.graph.alive();
        self.paused = self.alive && self.graph.pid.is_some_and(run_graph::paused);
    }

    fn now(&self) -> u64 {
        if let Some(now) = self.clock {
            return now;
        }
        if let Some((at, _, _)) = &self.graph.ended {
            return *at;
        }
        if self.alive {
            run_graph::now_ms()
        } else {
            self.graph.last
        }
    }

    pub(crate) fn run_state(&self) -> RunState {
        if self.graph.ended.is_some() {
            RunState::Ended
        } else if self.graph.pid.is_none() {
            RunState::Starting
        } else if !self.alive {
            RunState::Dead
        } else if self.paused {
            RunState::Paused
        } else {
            RunState::Running
        }
    }

    fn touch(&mut self) {
        self.generation += 1;
    }

    pub(crate) fn layout(&mut self) -> &Layout {
        let fresh = matches!(&self.laid, Some((g, _)) if *g == self.generation);
        if !fresh {
            let visible = visible(&self.graph, &self.filter);
            let laid = layout(
                &self.graph,
                &Shape {
                    expanded: &self.expanded,
                    folded: &self.folded,
                    visible: visible.as_ref(),
                },
            );
            self.laid = Some((self.generation, laid));
        }
        &self.laid.as_ref().expect("just laid").1
    }

    fn control(&mut self, action: Control) {
        let Some(pid) = self.graph.pid else {
            return;
        };
        match run_graph::control(pid, action) {
            Ok(()) => {
                self.notice = None;
                self.polled = None;
                self.poll();
            }
            Err(error) => self.notice = Some(error),
        }
    }

    /// Open or fold a chip / an open joined square.
    fn toggle(&mut self, key: &Key) {
        let token = key.token();
        if !self.expanded.remove(&token) {
            self.expanded.insert(token);
        }
        self.touch();
    }

    fn set_focus(&mut self, key: Option<Key>) {
        self.focus = key;
        self.focus_call = None;
        self.pick = None;
        self.reveal = true;
    }

    /// The call the inspector shows: the focused call, or the focused
    /// branch's picked call, or its live one.
    pub(crate) fn shown_call(&self) -> Option<usize> {
        let g = &self.graph;
        if let Some(ci) = self.focus_call.filter(|ci| *ci < g.calls.len()) {
            return Some(ci);
        }
        let Some(Key::Branch(scope)) = &self.focus else {
            return None;
        };
        self.pick
            .filter(|ci| g.calls.get(*ci).is_some_and(|c| &c.scope == scope))
            .or_else(|| current_call(g, scope))
    }

    /// Pop a log out into a window of its own.
    pub(crate) fn pin(&mut self, target: PinTarget) {
        if self.pins.iter().any(|p| p.target == target) {
            return;
        }
        self.pin_serial += 1;
        self.pins.push(Pin {
            target,
            id: self.pin_serial,
            to_bottom: false,
        });
    }

    fn pins_ui(&mut self, ctx: &egui::Context, k: Ink, now: u64, area: Rect) {
        let needle = self.filter.text.trim().to_ascii_lowercase();
        let mut closed = Vec::new();
        let mut live = Vec::new();
        let base = egui::Id::new(("run_graph_pin", self.path().to_path_buf()));
        for (n, pin) in self.pins.iter().enumerate() {
            let g = &self.graph;
            let ci = match &pin.target {
                PinTarget::Branch(scope) => current_call(g, scope),
                PinTarget::Call(ci) => Some(*ci).filter(|ci| *ci < g.calls.len()),
            };
            let title = match &pin.target {
                PinTarget::Branch(scope) => format!("{scope} \u{00b7} live"),
                PinTarget::Call(ci) => g.calls.get(*ci).map_or("call".to_string(), |c| {
                    format!("{} \u{00b7} call {}", c.scope, c.call)
                }),
            };
            let mut open = true;
            // Side by side across the graph, then a new row slightly lower.
            let across = ((area.width() - 24.0) / 432.0).floor().max(1.0) as usize;
            let offset = Vec2::new(
                12.0 + 432.0 * (n % across) as f32,
                12.0 + 36.0 * (n / across) as f32,
            );
            egui::Window::new(egui::RichText::new(title).monospace().size(12.5))
                .id(base.with(pin.id))
                .default_pos(area.left_top() + offset)
                .default_size([420.0, 360.0])
                .resizable(true)
                .collapsible(true)
                .frame(
                    egui::Frame::window(&ctx.style())
                        .fill(k.chrome)
                        .stroke(Stroke::new(1.0, k.control())),
                )
                .open(&mut open)
                .show(ctx, |ui| {
                    let Some(ci) = ci else {
                        ui.colored_label(k.faint, "no call yet");
                        return;
                    };
                    let call = &g.calls[ci];
                    let mut back = false;
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(call_word(call))
                                .monospace()
                                .size(11.0)
                                .color(call_colour(k, call)),
                        );
                        ui.label(
                            egui::RichText::new(duration(call.millis(now)))
                                .monospace()
                                .size(11.0)
                                .color(k.mid),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&call.label).size(12.0).color(k.ink),
                            )
                            .truncate(),
                        );
                    });
                    let out = log_view(
                        ui,
                        k,
                        call,
                        &needle,
                        None,
                        false,
                        pin.to_bottom,
                        ("pin_log", pin.id),
                        ui.available_height() - 4.0,
                    );
                    if !out.at_bottom {
                        let at = ui.min_rect().right_bottom() - Vec2::new(70.0, 30.0);
                        back = ui
                            .put(
                                Rect::from_min_size(at, Vec2::new(64.0, 22.0)),
                                egui::Button::new("\u{2193} live").small(),
                            )
                            .clicked();
                    }
                    if back {
                        live.push(n);
                    }
                });
            if !open {
                closed.push(n);
            }
        }
        for pin in &mut self.pins {
            pin.to_bottom = false;
        }
        for n in live {
            self.pins[n].to_bottom = true;
        }
        for n in closed.into_iter().rev() {
            self.pins.remove(n);
        }
    }

    // ── frame ──

    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, k: Ink) {
        self.poll();
        let now = self.now();
        self.keys(ui);
        let id = egui::Id::new(("run_graph_view", self.path().to_path_buf()));
        let width = ui.available_width();

        egui::TopBottomPanel::top(id.with("bar"))
            .frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(12.0, 8.0)))
            .show_inside(ui, |ui| self.toolbar(ui, k, now));
        egui::SidePanel::right(id.with("inspector"))
            .resizable(true)
            .default_width((width * 0.3).clamp(240.0, 420.0))
            .min_width(220.0)
            .max_width((width * 0.5).max(260.0))
            .frame(
                egui::Frame::none()
                    .fill(k.chrome)
                    .inner_margin(egui::Margin::same(12.0)),
            )
            .show_inside(ui, |ui| self.inspector(ui, k, now));
        egui::TopBottomPanel::bottom(id.with("timeline"))
            .resizable(true)
            .default_height((ui.available_height() * 0.38).clamp(140.0, 340.0))
            .min_height(110.0)
            .frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(8.0, 6.0)))
            .show_inside(ui, |ui| self.timeline(ui, k, now));
        egui::CentralPanel::default()
            .frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(8.0, 6.0)))
            .show_inside(ui, |ui| self.canvas(ui, k, now));
        if !self.pins.is_empty() {
            // Popped-out logs open over the graph, never over the controls.
            let area = self.canvas_rect.unwrap_or_else(|| ui.max_rect());
            self.pins_ui(&ui.ctx().clone(), k, now, area);
        }

        if self.clock.is_none() && (self.alive || self.graph.pid.is_none()) {
            let firing = self.graph.running().next().is_some();
            let every = if firing && !self.paused {
                Duration::from_millis(125)
            } else {
                POLL
            };
            ui.ctx().request_repaint_after(every);
        }
    }

    fn keys(&mut self, ui: &mut egui::Ui) {
        // A text field keeps its keys; and modified keys belong to the app.
        if ui.ctx().memory(|m| m.focused().is_some()) || ui.ctx().wants_keyboard_input() {
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                ui.ctx().memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            }
            return;
        }
        let (up, down, left, right, enter, f, slash, space, esc, plain) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::F),
                i.key_pressed(egui::Key::Slash),
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::Escape),
                i.modifiers.is_none(),
            )
        });
        if !plain {
            return;
        }
        if f {
            self.follow = !self.follow;
        }
        if slash {
            self.focus_filter = true;
        }
        if space {
            match self.run_state() {
                RunState::Running => self.control(Control::Pause),
                RunState::Paused => self.control(Control::Resume),
                _ => {}
            }
        }
        if esc {
            if self.confirm_stop {
                self.confirm_stop = false;
            } else {
                self.focus = None;
                self.focus_call = None;
            }
        }
        if up || down || left || right || enter {
            let focus = self.focus.clone();
            let layout = self.layout().clone();
            if layout.nodes.is_empty() {
                return;
            }
            let at = focus.as_ref().and_then(|key| layout.find(key));
            let next = match (at, up, down, left, right) {
                (None, ..) => Some(0),
                (Some(i), true, ..) => Some(i.saturating_sub(1)),
                (Some(i), _, true, ..) => Some((i + 1).min(layout.nodes.len() - 1)),
                (Some(i), _, _, true, _) => layout.nodes[i]
                    .key
                    .parent()
                    .and_then(|p| layout.find(&Key::Branch(p)))
                    .or(Some(i)),
                (Some(i), _, _, _, true) => {
                    let node = &layout.nodes[i];
                    match &node.key {
                        Key::Branch(_) => layout
                            .nodes
                            .get(i + 1)
                            .filter(|n| {
                                n.depth == node.depth + 1 && n.key.parent() == key_scope(&node.key)
                            })
                            .map(|_| i + 1)
                            .or(Some(i)),
                        chip => {
                            let chip = chip.clone();
                            self.toggle(&chip);
                            Some(i)
                        }
                    }
                }
                (Some(i), ..) => {
                    if enter {
                        let key = layout.nodes[i].key.clone();
                        match &key {
                            Key::Branch(scope) => {
                                if !self.folded.remove(scope) {
                                    self.folded.insert(scope.clone());
                                }
                                self.touch();
                            }
                            chip => self.toggle(chip),
                        }
                    }
                    Some(i)
                }
            };
            if let Some(next) = next {
                let key = layout.nodes[next].key.clone();
                if Some(&key) != self.focus.as_ref() {
                    self.set_focus(Some(key));
                }
            }
        }
    }

    // ── toolbar ──

    fn toolbar(&mut self, ui: &mut egui::Ui, k: Ink, now: u64) {
        let g = &self.graph;
        let state = self.run_state();
        let program = Path::new(&g.program)
            .file_name()
            .and_then(|s| s.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| {
                if g.program.is_empty() {
                    "waiting for the run line".to_string()
                } else {
                    g.program.clone()
                }
            });
        let elapsed = g.started.map(|s| now.saturating_sub(s));
        let (calls, firing, failed, branches) = g.totals();
        let mut pause = false;
        let mut resume = false;
        let mut stop = false;
        let mut ask_stop = false;
        let mut cancel_stop = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(crate::kit::title(&program, k, 18.0))
                .on_hover_text(format!("{}\n{}", g.program, self.tail.path().display()));
            crate::kit::badge(ui, k, state.tone(), state.word());
            if let Some(pid) = g.pid {
                ui.label(
                    egui::RichText::new(format!("pid {pid}"))
                        .monospace()
                        .color(k.mid),
                );
            }
            if let Some(ms) = elapsed {
                ui.label(egui::RichText::new(clock(ms)).monospace().color(k.ink))
                    .on_hover_text("time since the run started");
            }
            ui.add_space(8.0);
            let alive = matches!(state, RunState::Running | RunState::Paused);
            if alive && !self.confirm_stop {
                if state == RunState::Paused {
                    if crate::kit::quiet(ui, k, "Resume")
                        .on_hover_text("continue the run (Space)")
                        .clicked()
                    {
                        resume = true;
                    }
                } else if crate::kit::quiet(ui, k, "Pause")
                    .on_hover_text("suspend the run process and everything it started (Space)")
                    .clicked()
                {
                    pause = true;
                }
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("Stop").color(k.danger))
                            .min_size(Vec2::new(0.0, 30.0)),
                    )
                    .on_hover_text("stop the run and everything it started")
                    .clicked()
                {
                    ask_stop = true;
                }
            }
            if alive && self.confirm_stop {
                ui.colored_label(
                    k.danger,
                    format!("Stop pid {} and everything it started?", g.pid.unwrap_or(0)),
                );
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("Stop run").color(k.on_accent()))
                            .fill(k.danger),
                    )
                    .clicked()
                {
                    stop = true;
                }
                if ui.button("Keep running").clicked() {
                    cancel_stop = true;
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let field = |ui: &mut egui::Ui, name: &str, value: &str| {
                ui.label(crate::kit::signpost(name, k));
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(value)
                            .monospace()
                            .size(12.0)
                            .color(k.ink),
                    )
                    .extend(),
                );
            };
            if !g.config.is_empty() {
                field(ui, "config", &g.config);
            }
            if !g.model.is_empty() {
                field(ui, "model", &g.model);
            }
            field(
                ui,
                "lanes",
                &if g.parallel {
                    format!("parallel \u{00d7}{}", g.limit)
                } else {
                    "sequential".to_string()
                },
            );
            ui.label(crate::kit::signpost("calls", k));
            // Each figure is one unbreakable label: a wrap must never leave
            // "27" on one line and "firing" on the next.
            for (text, colour) in [
                (calls.to_string(), k.ink),
                (
                    format!("{firing} firing"),
                    if firing > 0 { k.accent } else { k.mid },
                ),
                (
                    format!("{failed} failed"),
                    if failed > 0 { k.danger } else { k.mid },
                ),
                (format!("{branches} branches"), k.mid),
            ] {
                ui.add(
                    egui::Label::new(egui::RichText::new(text).monospace().color(colour)).extend(),
                );
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let filter_id = ui.make_persistent_id("run_graph_filter");
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.filter.text)
                    .id(filter_id)
                    .desired_width(220.0)
                    .hint_text("filter branches and calls  /"),
            );
            if self.focus_filter {
                edit.request_focus();
                self.focus_filter = false;
            }
            if edit.changed() {
                self.generation += 1;
            }
            if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.hit += 1;
                self.jump = 3;
            }
            if ui
                .selectable_label(self.filter.firing, "firing only")
                .clicked()
            {
                self.filter.firing = !self.filter.firing;
                self.generation += 1;
            }
            if ui
                .selectable_label(self.filter.errors, "errors only")
                .clicked()
            {
                self.filter.errors = !self.filter.errors;
                self.generation += 1;
            }
            if self.filter.active() && ui.small_button("clear").clicked() {
                self.filter = Filter::default();
                self.generation += 1;
            }
            ui.separator();
            if ui
                .selectable_label(self.follow, "follow")
                .on_hover_text("keep the timeline's right edge at now (F)")
                .clicked()
            {
                self.follow = !self.follow;
            }
            if let Some(error) = &self.error {
                ui.colored_label(k.danger, format!("cannot read the graph: {error}"));
            }
            if let Some(notice) = &self.notice {
                ui.colored_label(k.danger, notice);
            }
            if let Some((_, status, text)) = &self.graph.ended {
                ui.colored_label(
                    k.mid,
                    format!("ended {status}: {}", text.lines().next().unwrap_or("")),
                );
            }
        });
        if pause {
            self.control(Control::Pause);
        }
        if resume {
            self.control(Control::Resume);
        }
        if ask_stop {
            self.confirm_stop = true;
        }
        if cancel_stop {
            self.confirm_stop = false;
        }
        if stop {
            self.confirm_stop = false;
            self.control(Control::Stop);
        }
    }

    // ── graph canvas ──

    fn canvas(&mut self, ui: &mut egui::Ui, k: Ink, now: u64) {
        let mut refit = false;
        let mut zoom_by = 1.0f32;
        ui.horizontal(|ui| {
            ui.label(crate::kit::signpost("graph", k));
            if ui.available_width() > 520.0 {
                legend(ui, k);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("fit")
                    .on_hover_text("fit the whole graph in view")
                    .clicked()
                {
                    refit = true;
                }
                if ui.small_button("+").clicked() {
                    zoom_by = 1.25;
                }
                if ui.small_button("\u{2212}").clicked() {
                    zoom_by = 0.8;
                }
                ui.label(
                    egui::RichText::new(format!("{:.0}%", self.zoom * 100.0))
                        .monospace()
                        .size(11.0)
                        .color(k.faint),
                );
            });
        });
        let rect = ui.available_rect_before_wrap();
        if rect.width() < 8.0 || rect.height() < 8.0 {
            return;
        }
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        self.canvas_rect = Some(rect);
        let size = self.layout().size;
        if refit {
            // Everything in view, however small that makes it.
            let z = ((rect.width() - 24.0) / size.x.max(1.0))
                .min((rect.height() - 24.0) / size.y.max(1.0))
                .clamp(0.15, 1.0);
            self.zoom = z;
            let room = rect.size() - size * z;
            self.pan = Vec2::new((room.x * 0.5).max(12.0), (room.y * 0.5).max(12.0));
            self.auto_fit = false;
        } else if self.auto_fit {
            // Until a person moves it: the width fits, never below a size a
            // card can still be read at, and the tree hangs from the top.
            let z = ((rect.width() - 24.0) / size.x.max(1.0)).clamp(0.62, 1.0);
            self.zoom = z;
            self.pan = Vec2::new(((rect.width() - size.x * z) * 0.5).max(12.0), 12.0);
        }
        // Input: drag pans, wheel and pinch zoom about the pointer.
        if response.dragged() {
            self.pan += response.drag_delta();
            self.auto_fit = false;
        }
        let mut factor = zoom_by;
        if response.hovered() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
            factor *= pinch * (scroll.y * 0.0025).exp();
            if scroll.x != 0.0 {
                self.pan.x += scroll.x;
                self.auto_fit = false;
            }
        }
        if (factor - 1.0).abs() > 1e-4 {
            let pivot = response
                .hover_pos()
                .filter(|_| zoom_by == 1.0)
                .unwrap_or(rect.center());
            let world = (pivot - rect.min - self.pan) / self.zoom;
            self.zoom = (self.zoom * factor).clamp(0.15, 2.5);
            self.pan = pivot - rect.min - world * self.zoom;
            self.auto_fit = false;
        }
        let (zoom, origin) = (self.zoom, rect.min + self.pan);
        let to_screen =
            |r: Rect| Rect::from_min_size(origin + r.min.to_vec2() * zoom, r.size() * zoom);

        // Keep a focused node in view when the keyboard moved to it.
        if self.reveal && !self.auto_fit {
            if let Some(i) = self.focus.clone().and_then(|key| self.layout().find(&key)) {
                let r = to_screen(self.layout().nodes[i].rect);
                let view = rect.shrink(16.0);
                let mut shift = Vec2::ZERO;
                if r.left() < view.left() {
                    shift.x = view.left() - r.left();
                } else if r.right() > view.right() {
                    shift.x = (view.right() - r.right()).max(view.left() - r.left());
                }
                if r.top() < view.top() {
                    shift.y = view.top() - r.top();
                } else if r.bottom() > view.bottom() {
                    shift.y = (view.bottom() - r.bottom()).max(view.top() - r.top());
                }
                self.pan += shift;
            }
        }
        self.reveal = false;
        let origin = rect.min + self.pan;
        let to_screen =
            |r: Rect| Rect::from_min_size(origin + r.min.to_vec2() * zoom, r.size() * zoom);

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 8.0, k.ground);
        let time = ui.input(|i| i.time) as f32;
        let layout = self.layout().clone();
        let g = &self.graph;

        // Square boxes, then the lines into them, then the cards on top.
        for group in &layout.groups {
            let r = to_screen(group.rect);
            if !r.intersects(rect) {
                continue;
            }
            let live = group.joined.is_none();
            painter.rect(
                r,
                10.0 * zoom.max(0.5),
                blend(k.ground, k.fill, if live { 0.55 } else { 0.3 }),
                Stroke::new(1.0, if live { k.control() } else { k.rule }),
            );
            let caption = match group.joined {
                None => format!(
                    "square {} \u{00b7} {} branches \u{00b7} live",
                    group.square, group.count
                ),
                Some(at) => format!(
                    "square {} \u{00b7} {} branches \u{00b7} joined {} ago  \u{25be} fold",
                    group.square,
                    group.count,
                    duration(now.saturating_sub(at))
                ),
            };
            let size = (11.0 * zoom).max(9.0);
            if r.height() >= 24.0 && HEAD * zoom >= 9.0 {
                let galley = fit(
                    &painter,
                    &caption,
                    FontId::proportional(size),
                    if live { k.mid } else { k.faint },
                    r.width() - 16.0 * zoom,
                );
                painter.galley(
                    Pos2::new(
                        r.left() + PAD * zoom,
                        r.top() + (HEAD * zoom - galley.size().y) * 0.5,
                    ),
                    galley,
                    k.mid,
                );
            }
        }
        for edge in &layout.edges {
            let a = origin + edge.from.to_vec2() * zoom;
            let b = origin + edge.to.to_vec2() * zoom;
            if !Rect::from_two_pos(a, b).expand(4.0).intersects(rect) {
                continue;
            }
            let bend = (b.x - a.x) * 0.5;
            let colour = if edge.live {
                blend(k.rule, k.accent, 0.55)
            } else {
                k.rule
            };
            painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                [a, a + Vec2::new(bend, 0.0), b - Vec2::new(bend, 0.0), b],
                false,
                Color32::TRANSPARENT,
                Stroke::new(if edge.live { 1.6 } else { 1.0 }, colour),
            ));
        }
        let pulse = 0.5 + 0.5 * (time * 3.2).sin();
        for node in &layout.nodes {
            let r = to_screen(node.rect);
            if !r.intersects(rect) {
                continue;
            }
            let focused = self.focus.as_ref() == Some(&node.key);
            match &node.key {
                Key::Branch(scope) => {
                    paint_card(&painter, k, g, node, scope, r, zoom, now, focused, pulse)
                }
                key => paint_chip(&painter, k, node, key, r, zoom, focused),
            }
        }
        if layout.nodes.is_empty() {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                if self.filter.active() {
                    "nothing matches the filter"
                } else {
                    "waiting for the run to write its first branch"
                },
                FontId::proportional(13.0),
                k.faint,
            );
        }

        // Clicks: a card focuses, a chip opens, a joined square's caption
        // folds it again; a double-click folds or unfolds a card's squares.
        let hit = |p: Pos2| -> Option<usize> {
            let world = ((p - origin) / zoom).to_pos2();
            layout.nodes.iter().rposition(|n| n.rect.contains(world))
        };
        let head_hit = |p: Pos2| -> Option<&GroupBox> {
            let world = ((p - origin) / zoom).to_pos2();
            layout.groups.iter().find(|b| {
                b.joined.is_some()
                    && Rect::from_min_size(b.rect.min, Vec2::new(b.rect.width(), HEAD))
                        .contains(world)
            })
        };
        let mut hover_call: Option<usize> = None;
        if let Some(pos) = response.hover_pos() {
            if hit(pos).is_some() || head_hit(pos).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if !response.dragged() {
                if let Some(Key::Branch(scope)) = hit(pos).map(|i| &layout.nodes[i].key) {
                    hover_call = current_call(g, scope);
                }
            }
        }
        if response.double_clicked() {
            if let Some(Key::Branch(scope)) = response
                .interact_pointer_pos()
                .and_then(hit)
                .map(|i| layout.nodes[i].key.clone())
            {
                if !self.folded.remove(&scope) {
                    self.folded.insert(scope);
                }
                self.touch();
            }
        } else if response.clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                if let Some(i) = hit(pos) {
                    let key = layout.nodes[i].key.clone();
                    if !matches!(key, Key::Branch(_)) {
                        self.toggle(&key);
                    }
                    self.focus = Some(key);
                    self.focus_call = None;
                    self.pick = None;
                } else if let Some(group) = head_hit(pos) {
                    let key = Key::Group {
                        parent: group.parent.clone(),
                        square: group.square.clone(),
                    };
                    self.expanded.remove(&key.token());
                    self.touch();
                } else {
                    self.focus = None;
                    self.focus_call = None;
                }
            }
        }
        // Hovering a card shows the last lines its call printed.
        if let Some(ci) = hover_call {
            let call = &self.graph.calls[ci];
            response.on_hover_ui_at_pointer(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} \u{00b7} {}", call.scope, call.label)).strong(),
                );
                tail_tooltip(ui, k, call);
            });
        }
    }

    // ── timeline ──

    fn timeline(&mut self, ui: &mut egui::Ui, k: Ink, now: u64) {
        let origin = self
            .graph
            .started
            .unwrap_or_else(|| self.graph.calls.first().map_or(now, |c| c.started));
        if self.span_ms <= 0.0 {
            self.span_ms = (now.saturating_sub(origin) as f64 * 1.05).clamp(10_000.0, 600_000.0);
        }
        let mut zoom_by = 1.0f64;
        let mut to_now = false;
        ui.horizontal(|ui| {
            ui.label(crate::kit::signpost("timeline", k));
            ui.label(egui::RichText::new("since start").size(11.0).color(k.faint));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .selectable_label(self.follow, "now")
                    .on_hover_text("follow: keep the right edge at now (F)")
                    .clicked()
                {
                    to_now = true;
                }
                if ui.small_button("+").clicked() {
                    zoom_by = 1.5;
                }
                if ui.small_button("\u{2212}").clicked() {
                    zoom_by = 1.0 / 1.5;
                }
                ui.label(
                    egui::RichText::new(format!("{} shown", duration(self.span_ms as u64)))
                        .monospace()
                        .size(11.0)
                        .color(k.faint),
                );
            });
        });
        if to_now {
            self.follow = !self.follow;
        }
        let rect = ui.available_rect_before_wrap();
        if rect.width() < GUTTER + 40.0 || rect.height() < AXIS_H + ROW_H {
            return;
        }
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let plot = Rect::from_min_max(
            Pos2::new(rect.left() + GUTTER, rect.top()),
            Pos2::new(rect.right() - 6.0, rect.bottom()),
        );
        let end = if self.follow {
            now as f64 + self.span_ms * 0.03
        } else {
            self.tl_end
        };
        let mut map = TimeMap {
            left: plot.left(),
            width: plot.width(),
            start: end - self.span_ms,
            end,
        };

        // Input: wheel scrolls rows, pinch/ctrl-wheel zooms time, a sideways
        // wheel or a drag pans time (which stops following).
        let mut zoom = zoom_by;
        let mut pan_ms = 0.0;
        if response.hovered() {
            let (scroll, pinch, ctrl) =
                ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.command));
            zoom *= f64::from(pinch);
            if ctrl {
                zoom *= f64::from((scroll.y * 0.003).exp());
            } else {
                self.tl_scroll -= scroll.y;
            }
            pan_ms -= f64::from(scroll.x) * map.ms_per_px();
        }
        if response.dragged() {
            let d = response.drag_delta();
            pan_ms -= f64::from(d.x) * map.ms_per_px();
            self.tl_scroll -= d.y;
        }
        if (zoom - 1.0).abs() > 1e-6 {
            let pivot = if self.follow {
                end
            } else {
                response
                    .hover_pos()
                    .filter(|_| zoom_by == 1.0)
                    .map_or(end - self.span_ms * 0.5, |p| map.t(p.x))
            };
            self.span_ms = (self.span_ms / zoom).clamp(2_000.0, 7.0 * 86_400_000.0);
            let new_end = pivot + (end - pivot) / zoom;
            map = TimeMap {
                start: new_end - self.span_ms,
                end: new_end,
                ..map
            };
        }
        if pan_ms.abs() > 1e-6 {
            self.follow = false;
            map.start += pan_ms;
            map.end += pan_ms;
        }
        self.tl_end = map.end;

        let layout = self.layout().clone();
        let rows_h = (rect.height() - AXIS_H).max(ROW_H);
        let max_scroll = (layout.nodes.len() as f32 * ROW_H - rows_h).max(0.0);
        self.tl_scroll = self.tl_scroll.clamp(0.0, max_scroll);
        if self.reveal {
            if let Some(i) = self.focus.as_ref().and_then(|key| layout.find(key)) {
                let y = i as f32 * ROW_H;
                if y < self.tl_scroll {
                    self.tl_scroll = y;
                } else if y + ROW_H > self.tl_scroll + rows_h {
                    self.tl_scroll = y + ROW_H - rows_h;
                }
            }
        }

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 8.0, k.ground);
        painter.rect_filled(
            Rect::from_min_max(rect.min, Pos2::new(plot.left(), rect.bottom())),
            0.0,
            blend(k.ground, k.fill, 0.35),
        );
        // Axis and grid.
        let x_now = map.x(now as f64);
        for (x, label) in ticks(&map, origin) {
            if x < plot.left() || x > plot.right() {
                continue;
            }
            painter.line_segment(
                [
                    Pos2::new(x, rect.top() + AXIS_H - 4.0),
                    Pos2::new(x, rect.bottom()),
                ],
                Stroke::new(1.0, blend(k.ground, k.rule, 0.7)),
            );
            // A label that would run off the plot or under "now" is left to
            // its gridline.
            let clear_of_now = !(x_now - 30.0..x_now + 4.0).contains(&(x + 3.0));
            if !label.is_empty() && x + 48.0 <= plot.right() && clear_of_now {
                painter.text(
                    Pos2::new(x + 3.0, rect.top() + 3.0),
                    Align2::LEFT_TOP,
                    label,
                    FontId::monospace(10.5),
                    k.mid,
                );
            }
        }
        painter.line_segment(
            [
                Pos2::new(rect.left(), rect.top() + AXIS_H - 1.0),
                Pos2::new(rect.right(), rect.top() + AXIS_H - 1.0),
            ],
            Stroke::new(1.0, k.rule),
        );

        let rows_top = rect.top() + AXIS_H;
        let first = (self.tl_scroll / ROW_H).floor() as usize;
        let count = (rows_h / ROW_H).ceil() as usize + 1;
        let row_painter = painter.with_clip_rect(Rect::from_min_max(
            Pos2::new(rect.left(), rows_top),
            rect.max,
        ));
        let pointer = response.hover_pos();
        let mut hovered: Option<(usize, usize)> = None;
        let mut gutter_hit: Option<usize> = None;
        let g = &self.graph;
        for (i, node) in layout.nodes.iter().enumerate().skip(first).take(count) {
            let top = rows_top + i as f32 * ROW_H - self.tl_scroll;
            let row =
                Rect::from_min_size(Pos2::new(rect.left(), top), Vec2::new(rect.width(), ROW_H));
            let focused = self.focus.as_ref() == Some(&node.key);
            if focused {
                row_painter.rect_filled(row, 0.0, k.wash(State::Info));
            } else if i % 2 == 1 {
                row_painter.rect_filled(row, 0.0, blend(k.ground, k.fill, 0.18));
            }
            // Label.
            let indent = (node.depth as f32 * 9.0).min(GUTTER * 0.4);
            let (dot, title) = match &node.key {
                Key::Branch(scope) => {
                    let state = g.state(scope);
                    (state_colour(k, state), short(scope).to_string())
                }
                Key::Group { square, .. } => (
                    k.success(),
                    format!("\u{25b8} {square} \u{00d7}{}", node.branches),
                ),
                Key::History(_) => (k.success(), format!("\u{25b8} {} squares", node.squares)),
            };
            row_painter.circle_filled(
                Pos2::new(rect.left() + 8.0 + indent, row.center().y),
                3.5,
                dot,
            );
            let label_w = GUTTER - 20.0 - indent;
            let galley = fit(
                &row_painter,
                &title,
                FontId::monospace(11.5),
                if focused { k.ink } else { k.mid },
                label_w,
            );
            row_painter.galley(
                Pos2::new(
                    rect.left() + 15.0 + indent,
                    row.center().y - galley.size().y * 0.5,
                ),
                galley,
                k.mid,
            );
            if pointer.is_some_and(|p| row.contains(p) && p.x < plot.left()) {
                gutter_hit = Some(i);
            }
            // Bars.
            let bar_painter = row_painter.with_clip_rect(Rect::from_min_max(
                Pos2::new(plot.left(), rows_top),
                plot.max,
            ));
            let chip = !matches!(node.key, Key::Branch(_));
            let h = if chip { 8.0 } else { 15.0 };
            for &ci in &node.calls {
                let call = &g.calls[ci];
                let Some((x0, x1)) = map.bar(call, now) else {
                    continue;
                };
                let bar = Rect::from_min_max(
                    Pos2::new(x0, row.center().y - h * 0.5),
                    Pos2::new(x1, row.center().y + h * 0.5),
                );
                let colour = call_colour(k, call);
                let selected = self.focus_call == Some(ci);
                if call.running() {
                    // Live work reads differently from a failure even where
                    // the accent and the alarm are close: an open bar with a
                    // solid head at now.
                    bar_painter.rect(bar, 3.0, k.wash(State::Accent), Stroke::new(1.0, colour));
                    let head = Rect::from_min_max(
                        Pos2::new((bar.right() - 4.0).max(bar.left()), bar.top()),
                        bar.max,
                    );
                    bar_painter.rect_filled(head, 2.0, colour);
                } else {
                    bar_painter.rect_filled(
                        bar,
                        3.0,
                        if chip {
                            blend(colour, k.ground, 0.25)
                        } else {
                            colour
                        },
                    );
                }
                // A wide enough bar carries its call's latest printed line.
                if !chip && bar.width() > 64.0 {
                    if let Some(line) = last_line(call) {
                        let ink = if call.running() { k.ink } else { k.on_accent() };
                        let text = fit(
                            &bar_painter,
                            &line,
                            FontId::monospace(10.0),
                            ink,
                            bar.width() - 12.0,
                        );
                        let at = Pos2::new(bar.left() + 5.0, bar.center().y - text.size().y * 0.5);
                        bar_painter
                            .with_clip_rect(bar.intersect(plot))
                            .galley(at, text, ink);
                    }
                }
                if selected {
                    bar_painter.rect_stroke(bar.expand(2.0), 4.0, Stroke::new(2.0, k.focus()));
                }
                if pointer.is_some_and(|p| {
                    p.x >= plot.left() && bar.expand2(Vec2::new(1.5, 4.0)).contains(p)
                }) {
                    hovered = Some((i, ci));
                }
            }
        }
        // Now.
        if x_now >= plot.left() && x_now <= plot.right() {
            painter.line_segment(
                [
                    Pos2::new(x_now, rect.top() + AXIS_H - 6.0),
                    Pos2::new(x_now, rect.bottom()),
                ],
                Stroke::new(1.5, k.accent),
            );
            painter.text(
                Pos2::new(x_now - 3.0, rect.top() + 3.0),
                Align2::RIGHT_TOP,
                "now",
                FontId::proportional(10.5),
                k.accent,
            );
        }
        if layout.nodes.is_empty() {
            painter.text(
                plot.center(),
                Align2::CENTER_CENTER,
                "no calls yet",
                FontId::proportional(12.0),
                k.faint,
            );
        }

        if response.clicked() {
            if let Some((row, ci)) = hovered {
                self.focus = Some(layout.nodes[row].key.clone());
                self.focus_call = Some(ci);
            } else if let Some(row) = gutter_hit {
                self.focus = Some(layout.nodes[row].key.clone());
                self.focus_call = None;
                self.reveal = true;
            }
        }
        if let Some((_, ci)) = hovered {
            let call = &g.calls[ci];
            response.on_hover_ui_at_pointer(|ui| {
                ui.label(egui::RichText::new(&call.label).strong());
                ui.label(egui::RichText::new(&call.scope).monospace().color(k.mid));
                ui.label(format!(
                    "{} \u{00b7} {}{}",
                    call_word(call),
                    duration(call.millis(now)),
                    if call.replay {
                        " \u{00b7} replayed"
                    } else {
                        ""
                    }
                ));
                ui.separator();
                tail_tooltip(ui, k, call);
            });
        }
    }

    // ── inspector ──

    fn inspector(&mut self, ui: &mut egui::Ui, k: Ink, now: u64) {
        if let Some(ci) = self.shown_call() {
            self.call_inspector(ui, k, ci, now);
            return;
        }
        let mut go_call: Option<usize> = None;
        let mut go_branch: Option<String> = None;
        let mut open_chip: Option<Key> = None;
        egui::ScrollArea::vertical()
            .id_salt("run_graph_inspector")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let g = &self.graph;
                if let Some(key) = self.focus.clone() {
                    let layout = self.laid.as_ref().map(|(_, l)| l);
                    let node = layout.and_then(|l| l.find(&key).map(|i| &l.nodes[i]));
                    match &key {
                        Key::Branch(scope) => {
                            ui.label(crate::kit::signpost("branch", k));
                            ui.label(crate::kit::title(scope, k, 15.0));
                            let state = g.state(scope);
                            let tone = match state {
                                BranchState::Firing => State::Accent,
                                BranchState::Active => State::Info,
                                BranchState::Waiting => State::Warning,
                                BranchState::Joined => State::Success,
                            };
                            ui.horizontal_wrapped(|ui| {
                                crate::kit::badge(ui, k, tone, state_word(state));
                                if let Some(b) = g.branches.get(scope) {
                                    ui.colored_label(
                                        k.mid,
                                        format!(
                                            "{} calls \u{00b7} {} squares opened",
                                            b.calls.len(),
                                            {
                                                let mut s: Vec<&str> = b
                                                    .children
                                                    .iter()
                                                    .map(|c| square_of(c))
                                                    .collect();
                                                s.dedup();
                                                s.len()
                                            }
                                        ),
                                    );
                                    if let Some(at) = b.joined {
                                        ui.colored_label(
                                            k.faint,
                                            format!(
                                                "joined {} ago",
                                                duration(now.saturating_sub(at))
                                            ),
                                        );
                                    }
                                }
                            });
                            if let Some(parent) = run_graph::parent_scope(scope) {
                                if ui.link(format!("\u{2190} {parent}")).clicked() {
                                    go_branch = Some(parent);
                                }
                            }
                            ui.add_space(8.0);
                            let calls = g
                                .branches
                                .get(scope)
                                .map(|b| b.calls.clone())
                                .unwrap_or_default();
                            call_list(ui, k, g, &calls, now, &mut go_call);
                        }
                        chip => {
                            ui.label(crate::kit::signpost("folded", k));
                            if let Some(node) = node {
                                ui.label(crate::kit::title(&chip_title(chip, node), k, 15.0));
                                ui.colored_label(
                                    k.mid,
                                    format!(
                                        "{} branches \u{00b7} {} calls \u{00b7} {} errors",
                                        node.branches,
                                        node.calls.len(),
                                        node.errors
                                    ),
                                );
                                if crate::kit::quiet(ui, k, "Expand").clicked() {
                                    open_chip = Some(chip.clone());
                                }
                                ui.add_space(8.0);
                                let calls = node.calls.clone();
                                call_list(ui, k, g, &calls, now, &mut go_call);
                            } else {
                                ui.colored_label(k.faint, "no longer folded here");
                            }
                        }
                    }
                } else {
                    ui.label(crate::kit::signpost("run", k));
                    ui.label(crate::kit::title(
                        if g.program.is_empty() {
                            "run"
                        } else {
                            &g.program
                        },
                        k,
                        15.0,
                    ));
                    ui.colored_label(k.faint, self.tail.path().display().to_string());
                    ui.add_space(8.0);
                    ui.colored_label(
                        k.mid,
                        "Click a card or a bar to read it. Arrows move, Esc clears.",
                    );
                    ui.add_space(8.0);
                    let running: Vec<usize> = g
                        .calls
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| c.running())
                        .map(|(i, _)| i)
                        .collect();
                    ui.label(crate::kit::signpost(
                        &format!("firing now \u{00b7} {}", running.len()),
                        k,
                    ));
                    call_list(ui, k, g, &running, now, &mut go_call);
                }
                ui.add_space(12.0);
                crate::kit::rule(ui, k);
                diagnostics(ui, k, g, self.focus.is_none());
            });
        if let Some(ci) = go_call {
            let scope = self.graph.calls[ci].scope.clone();
            let key = Key::Branch(scope);
            let shown = self.layout().find(&key).is_some();
            if shown || self.focus.is_none() {
                self.focus = Some(key);
            }
            self.focus_call = Some(ci);
            self.reveal = true;
        }
        if let Some(scope) = go_branch {
            self.set_focus(Some(Key::Branch(scope)));
        }
        if let Some(chip) = open_chip {
            self.toggle(&chip);
            self.focus = None;
        }
    }
}

/// The run's diagnostics and its end, folded under one header.
fn diagnostics(ui: &mut egui::Ui, k: Ink, g: &RunGraph, open: bool) {
    egui::CollapsingHeader::new(crate::theme::section(
        &format!("Diagnostics \u{00b7} {}", g.diagnostics.len()),
        k,
    ))
    .id_salt("rg_diagnostics")
    .default_open(open && !g.diagnostics.is_empty())
    .show(ui, |ui| {
        if g.diagnostics.is_empty() {
            ui.colored_label(k.faint, "none");
        }
        let start = g.started.unwrap_or(0);
        for (at, text) in g.diagnostics.iter().rev().take(200) {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(clock(at.saturating_sub(start)))
                        .monospace()
                        .size(11.0)
                        .color(k.faint),
                );
                wrapped(ui, text, FontId::proportional(12.0), k.ink);
            });
        }
        if let Some((at, status, text)) = &g.ended {
            ui.add_space(4.0);
            ui.colored_label(
                k.mid,
                format!("ended {status} at {}", clock(at.saturating_sub(start))),
            );
            selectable(ui, text);
        }
    });
}

impl GraphView {
    /// One call, read live: who it is, its prompt folded, its whole log
    /// following the bottom, and its answer or error under that.
    fn call_inspector(&mut self, ui: &mut egui::Ui, k: Ink, ci: usize, now: u64) {
        let needle = self.filter.text.trim().to_ascii_lowercase();
        if needle != self.last_needle {
            self.last_needle = needle.clone();
            self.hit = 0;
            self.jump = if needle.is_empty() { 0 } else { 3 };
        }
        let branch_mode = self.focus_call.is_none();
        let mut pick: Option<Option<usize>> = None;
        let mut go_branch: Option<String> = None;
        let mut step: i64 = 0;
        let mut pop = false;
        let mut back_to_live = false;
        let g = &self.graph;
        let call = &g.calls[ci];
        let matches = match_count(call, &needle);
        let current = (matches > 0).then(|| self.hit % matches);

        if branch_mode {
            let scope = call.scope.clone();
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::kit::signpost("branch", k));
                ui.label(
                    egui::RichText::new(&scope)
                        .monospace()
                        .strong()
                        .color(k.ink),
                );
                let state = g.state(&scope);
                ui.label(
                    egui::RichText::new(state_word(state))
                        .monospace()
                        .size(11.0)
                        .color(state_colour(k, state)),
                );
                if let Some(parent) = run_graph::parent_scope(&scope) {
                    if ui.link(format!("\u{2190} {parent}")).clicked() {
                        go_branch = Some(parent);
                    }
                }
            });
            let calls = g
                .branches
                .get(&scope)
                .map(|b| b.calls.clone())
                .unwrap_or_default();
            let following = self.pick.is_none();
            let caption = |c: &Call| {
                let text = format!(
                    "call {} \u{00b7} {} \u{00b7} {}",
                    c.call,
                    call_word(c),
                    c.label
                );
                // Short enough that the picker never widens the panel.
                if text.chars().count() > 56 {
                    text.chars().take(55).collect::<String>() + "\u{2026}"
                } else {
                    text
                }
            };
            egui::ComboBox::from_id_salt(("rg_pick", scope.as_str()))
                .width(ui.available_width().min(420.0))
                .selected_text(if following {
                    format!("live \u{00b7} {}", caption(call))
                } else {
                    caption(call)
                })
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(following, "live: the call it is firing, or its latest")
                        .clicked()
                    {
                        pick = Some(None);
                    }
                    for &c in calls.iter().rev().take(300) {
                        if ui
                            .selectable_label(!following && c == ci, caption(&g.calls[c]))
                            .clicked()
                        {
                            pick = Some(Some(c));
                        }
                    }
                });
            ui.add_space(6.0);
        } else {
            ui.label(crate::kit::signpost("call", k));
        }
        ui.add(egui::Label::new(crate::kit::title(&call.label, k, 15.0)).truncate())
            .on_hover_text(&call.label);
        ui.horizontal_wrapped(|ui| {
            let tone = match call.status {
                None => State::Accent,
                Some(CallStatus::Ok) => State::Success,
                Some(CallStatus::Empty) => State::Warning,
                Some(CallStatus::Error) => State::Danger,
            };
            crate::kit::badge(ui, k, tone, call_word(call));
            ui.label(
                egui::RichText::new(duration(call.millis(now)))
                    .monospace()
                    .color(k.ink),
            );
            if !branch_mode
                && ui
                    .link(egui::RichText::new(&call.scope).monospace())
                    .on_hover_text("focus this branch")
                    .clicked()
            {
                go_branch = Some(call.scope.clone());
            }
            ui.colored_label(
                k.mid,
                format!("call {} \u{00b7} seq {}", call.call, call.seq),
            );
            if let Some(start) = g.started {
                ui.colored_label(
                    k.faint,
                    format!("at {}", clock(call.started.saturating_sub(start))),
                );
            }
            if call.replay {
                ui.colored_label(k.faint, "replayed");
            }
        });
        ui.add_space(4.0);
        egui::CollapsingHeader::new(crate::theme::section(
            &format!("Prompt \u{00b7} {} chars", call.prompt.chars().count()),
            k,
        ))
        .id_salt(("rg_prompt", ci))
        .default_open(false)
        .show(ui, |ui| {
            if ui.small_button("copy prompt").clicked() {
                ui.ctx().copy_text(call.prompt.clone());
            }
            egui::ScrollArea::vertical()
                .id_salt(("rg_prompt_text", ci))
                .max_height(220.0)
                .show(ui, |ui| selectable(ui, &call.prompt));
        });
        ui.add_space(4.0);
        let total = lines(call).len();
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::kit::signpost(&format!("log \u{00b7} {total} lines"), k));
            if call.running() {
                ui.label(egui::RichText::new("\u{25cf} live").size(11.0).color(k.accent));
            }
            if !needle.is_empty() {
                ui.label(
                    egui::RichText::new(match current {
                        Some(i) => format!("{}/{matches}", i + 1),
                        None => "no match".to_string(),
                    })
                    .monospace()
                    .size(11.0)
                    .color(if matches > 0 { k.ink } else { k.faint }),
                )
                .on_hover_text("matches of the filter text in this log; Enter in the filter box goes to the next");
                if ui.add_enabled(matches > 0, egui::Button::new("\u{2039}").small()).on_hover_text("previous match").clicked() {
                    step = -1;
                }
                if ui.add_enabled(matches > 0, egui::Button::new("\u{203a}").small()).on_hover_text("next match").clicked() {
                    step = 1;
                }
            }
            if ui.small_button("copy all").on_hover_text("every line of this log, with offsets").clicked() {
                ui.ctx().copy_text(log_text(call));
            }
            if ui.small_button("pop out").on_hover_text("watch this log in a window of its own, beside others").clicked() {
                pop = true;
            }
            if !self.at_bottom && ui.small_button("\u{2193} live").on_hover_text("back to the newest line, and follow it").clicked() {
                back_to_live = true;
            }
        });
        let answer_room = if call.running() { 40.0 } else { 150.0 };
        let height = ui.available_height() - answer_room - 40.0;
        let out = log_view(
            ui,
            k,
            call,
            &needle,
            current,
            self.jump > 0,
            self.to_bottom,
            ("rg_log", ci),
            height,
        );
        ui.add_space(6.0);
        let error = call.status == Some(CallStatus::Error);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(if error { "ERROR" } else { "ANSWER" })
                    .monospace()
                    .size(10.5)
                    .color(if error { k.danger } else { k.faint }),
            );
            if !call.output.is_empty() && ui.small_button("copy").clicked() {
                ui.ctx().copy_text(call.output.clone());
            }
        });
        if call.running() {
            ui.colored_label(k.accent, "still firing");
        } else if call.output.is_empty() {
            ui.colored_label(k.faint, "nothing was answered");
        } else {
            egui::ScrollArea::vertical()
                .id_salt(("rg_answer", ci))
                .max_height((ui.available_height() - 34.0).max(40.0))
                .show(ui, |ui| selectable(ui, &call.output));
        }
        diagnostics(ui, k, g, false);

        let target = if branch_mode && self.pick.is_none() {
            PinTarget::Branch(call.scope.clone())
        } else {
            PinTarget::Call(ci)
        };
        self.at_bottom = out.at_bottom;
        self.jump = self.jump.saturating_sub(1);
        self.to_bottom = back_to_live;
        if step != 0 && matches > 0 {
            self.hit = ((self.hit % matches) as i64 + step).rem_euclid(matches as i64) as usize;
            self.jump = 3;
        }
        if let Some(p) = pick {
            self.pick = p;
            self.to_bottom = true;
        }
        if pop {
            self.pin(target);
        }
        if let Some(scope) = go_branch {
            self.set_focus(Some(Key::Branch(scope)));
        }
    }
}

fn key_scope(key: &Key) -> Option<String> {
    match key {
        Key::Branch(scope) => Some(scope.clone()),
        _ => None,
    }
}

fn chip_title(key: &Key, node: &Node) -> String {
    match key {
        Key::History(_) => format!("{} earlier squares", node.squares),
        Key::Group { square, .. } => format!("square {square} \u{00b7} joined"),
        Key::Branch(scope) => scope.clone(),
    }
}

/// Text that wraps anywhere, so a long path cannot widen the panel.
fn wrapped(ui: &mut egui::Ui, text: &str, font: FontId, colour: Color32) {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat::simple(font, colour),
    );
    job.wrap = egui::text::TextWrapping {
        max_width: ui.available_width().max(40.0),
        // Words break at spaces; a word longer than the line still breaks.
        break_anywhere: false,
        ..Default::default()
    };
    ui.label(job);
}

/// Read-only, selectable, monospace text.
fn selectable(ui: &mut egui::Ui, text: &str) {
    let mut view = text;
    ui.add(
        egui::TextEdit::multiline(&mut view)
            .font(egui::TextStyle::Monospace)
            // The panel's width, not infinity: an infinite field would push a
            // resizable side panel wider than it was set.
            .desired_width(ui.available_width())
            .desired_rows(1),
    );
}

/// A branch's (or a chip's) calls, newest first; a click focuses one.
fn call_list(
    ui: &mut egui::Ui,
    k: Ink,
    g: &RunGraph,
    calls: &[usize],
    now: u64,
    go: &mut Option<usize>,
) {
    if calls.is_empty() {
        ui.colored_label(k.faint, "no calls");
        return;
    }
    for &ci in calls.iter().rev().take(300) {
        let call = &g.calls[ci];
        let width = ui.available_width();
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click());
        let painter = ui.painter();
        if response.hovered() {
            painter.rect_filled(rect, 4.0, k.fill);
        }
        let colour = call_colour(k, call);
        painter.circle_filled(Pos2::new(rect.left() + 7.0, rect.center().y), 3.5, colour);
        let word = fit(
            painter,
            call_word(call),
            FontId::monospace(10.5),
            colour,
            44.0,
        );
        painter.galley(
            Pos2::new(rect.left() + 15.0, rect.center().y - word.size().y * 0.5),
            word,
            colour,
        );
        let dur = fit(
            painter,
            &duration(call.millis(now)),
            FontId::monospace(10.5),
            k.mid,
            70.0,
        );
        let dur_w = dur.size().x;
        painter.galley(
            Pos2::new(
                rect.right() - dur_w - 4.0,
                rect.center().y - dur.size().y * 0.5,
            ),
            dur,
            k.mid,
        );
        let label = fit(
            painter,
            &call.label,
            FontId::proportional(12.0),
            k.ink,
            rect.width() - 70.0 - dur_w - 8.0,
        );
        painter.galley(
            Pos2::new(rect.left() + 62.0, rect.center().y - label.size().y * 0.5),
            label,
            k.ink,
        );
        if response.on_hover_text(&call.scope).clicked() {
            *go = Some(ci);
        }
    }
    if calls.len() > 300 {
        ui.colored_label(k.faint, format!("and {} older", calls.len() - 300));
    }
}

fn legend(ui: &mut egui::Ui, k: Ink) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter()
        .circle_stroke(rect.center(), 3.5, Stroke::new(1.5, k.accent));
    ui.label(egui::RichText::new("firing").size(11.0).color(k.faint));
    for (colour, word) in [
        (k.secondary, "idle"),
        (k.success(), "joined/ok"),
        (k.warning(), "empty"),
        (k.danger, "error"),
    ] {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.5, colour);
        ui.label(egui::RichText::new(word).size(11.0).color(k.faint));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_card(
    painter: &egui::Painter,
    k: Ink,
    g: &RunGraph,
    node: &Node,
    scope: &str,
    r: Rect,
    zoom: f32,
    now: u64,
    focused: bool,
    pulse: f32,
) {
    let state = g.state(scope);
    let colour = state_colour(k, state);
    let round = 6.0 * zoom.max(0.5);
    if state == BranchState::Firing {
        let glow = r.expand(2.0 + 3.0 * pulse * zoom);
        painter.rect_stroke(
            glow,
            round + 2.0,
            Stroke::new(2.0, colour.gamma_multiply(0.2 + 0.45 * (1.0 - pulse))),
        );
    }
    painter.rect(
        r,
        round,
        if state == BranchState::Joined {
            blend(k.chrome, k.ground, 0.5)
        } else {
            k.chrome
        },
        Stroke::new(
            if focused { 2.0 } else { 1.0 },
            if focused {
                k.focus()
            } else if state == BranchState::Firing {
                colour
            } else {
                k.control()
            },
        ),
    );
    let bar = Rect::from_min_max(r.min, Pos2::new(r.left() + 4.0 * zoom.max(0.5), r.bottom()));
    painter.rect_filled(
        bar,
        egui::Rounding {
            nw: round,
            sw: round,
            ne: 0.0,
            se: 0.0,
        },
        colour,
    );

    let left = r.left() + (12.0 * zoom).max(6.0);
    let inner = r.width() - (20.0 * zoom).max(10.0);
    // Below a readable size the card keeps only its name, set no smaller
    // than 9.5 px: a tree of blank boxes says nothing.
    let title_size = (13.0 * zoom).max(9.5);
    if inner < 24.0 {
        return;
    }
    let running = node
        .calls
        .iter()
        .rev()
        .find(|&&i| g.calls[i].running())
        .copied();
    let latest = running.or_else(|| node.calls.last().copied());
    let ink = if state == BranchState::Joined {
        k.mid
    } else {
        k.ink
    };
    // Line 1: the branch, and its counts at the right.
    let counts = if node.errors > 0 {
        format!("{} calls \u{00b7} {} err", node.calls.len(), node.errors)
    } else {
        format!("{} calls", node.calls.len())
    };
    if zoom < 0.6 {
        let title = fit(
            painter,
            short(scope),
            FontId::monospace(title_size),
            ink,
            inner,
        );
        let at = Pos2::new(left, r.center().y - title.size().y * 0.5);
        painter.galley(at, title, ink);
        return;
    }
    let counts = fit(
        painter,
        &counts,
        FontId::monospace(10.5 * zoom),
        if node.errors > 0 { k.danger } else { k.faint },
        inner * 0.5,
    );
    let cw = counts.size().x;
    let y1 = r.top() + 7.0 * zoom;
    painter.galley(
        Pos2::new(r.right() - 8.0 * zoom - cw, y1 + 1.0 * zoom),
        counts,
        k.faint,
    );
    let title = fit(
        painter,
        short(scope),
        FontId::monospace(title_size),
        ink,
        inner - cw - 6.0 * zoom,
    );
    painter.galley(Pos2::new(left, y1), title, ink);
    // Line 2: what it is doing (or last did).
    let label = latest.map_or("no call yet", |i| g.calls[i].label.as_str());
    let line = fit(
        painter,
        label,
        FontId::proportional(12.0 * zoom),
        if latest.is_some() { ink } else { k.faint },
        inner,
    );
    painter.galley(Pos2::new(left, r.top() + 26.0 * zoom), line, ink);
    // Line 3: the latest thing that call printed, live.
    let preview = latest.and_then(|i| last_line(&g.calls[i]));
    let preview = fit(
        painter,
        preview.as_deref().unwrap_or("\u{2014}"),
        FontId::monospace(10.5 * zoom),
        if state == BranchState::Firing {
            k.mid
        } else {
            k.faint
        },
        inner,
    );
    painter.galley(Pos2::new(left, r.top() + 45.0 * zoom), preview, k.faint);
    // Line 4: state in words, and the live clock.
    let detail = match (state, running) {
        (BranchState::Firing, Some(i)) => {
            format!("FIRING \u{00b7} {}", clock(g.calls[i].millis(now)))
        }
        (BranchState::Joined, _) => {
            let at = g.branches.get(scope).and_then(|b| b.joined).unwrap_or(now);
            format!("JOINED \u{00b7} {} ago", duration(now.saturating_sub(at)))
        }
        (BranchState::Active, _) => {
            let quiet = latest
                .and_then(|i| g.calls[i].finished)
                .map_or(0, |at| now.saturating_sub(at));
            format!("IDLE \u{00b7} {}", duration(quiet))
        }
        (s, _) => state_word(s).to_uppercase(),
    };
    let detail = fit(
        painter,
        &detail,
        FontId::monospace(10.5 * zoom),
        colour,
        inner,
    );
    painter.galley(Pos2::new(left, r.top() + 63.0 * zoom), detail, colour);
}

fn paint_chip(
    painter: &egui::Painter,
    k: Ink,
    node: &Node,
    key: &Key,
    r: Rect,
    zoom: f32,
    focused: bool,
) {
    let round = r.height() * 0.5;
    painter.rect(
        r,
        round,
        k.wash(State::Success),
        Stroke::new(
            if focused || node.firing { 2.0 } else { 1.0 },
            if focused {
                k.focus()
            } else if node.firing {
                k.accent
            } else {
                blend(k.wash(State::Success), k.success(), 0.45)
            },
        ),
    );
    let size = (11.5 * zoom).max(9.5);
    if r.width() < 40.0 {
        return;
    }
    let mut text = format!("\u{25b8} {}", chip_title(key, node));
    text.push_str(&format!(" \u{00b7} {} calls", node.calls.len()));
    let left = r.left() + 12.0 * zoom;
    let mut room = r.width() - 24.0 * zoom;
    if node.errors > 0 {
        let err = fit(
            painter,
            &format!("{} err", node.errors),
            FontId::monospace(10.5 * zoom),
            k.danger,
            room * 0.4,
        );
        let w = err.size().x;
        painter.galley(
            Pos2::new(
                r.right() - 12.0 * zoom - w,
                r.center().y - err.size().y * 0.5,
            ),
            err,
            k.danger,
        );
        room -= w + 6.0 * zoom;
    }
    let galley = fit(
        painter,
        &text,
        FontId::proportional(size),
        k.success(),
        room,
    );
    painter.galley(
        Pos2::new(left, r.center().y - galley.size().y * 0.5),
        galley,
        k.success(),
    );
}

// ── finding graphs ─────────────────────────────────────────────────────────

thread_local! {
    static ANNOUNCED: std::cell::RefCell<std::collections::HashMap<u64, PathBuf>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The graph file a run announced on its stream (`graph PATH`), or the one
/// its pid would have written by default.
pub(crate) fn announced(run: &crate::runs::Run) -> Option<PathBuf> {
    if let Some(path) = ANNOUNCED.with(|a| a.borrow().get(&run.id).cloned()) {
        return Some(path);
    }
    let found = announced_in(run.output.as_slice().iter().map(String::as_str))
        .or_else(|| run.pid.map(run_graph::default_path).filter(|p| p.is_file()));
    if let Some(path) = &found {
        ANNOUNCED.with(|a| a.borrow_mut().insert(run.id, path.clone()));
    }
    found
}

/// The first `graph PATH` line among `lines` naming a file that exists.
pub(crate) fn announced_in<'a>(lines: impl Iterator<Item = &'a str>) -> Option<PathBuf> {
    lines.take(4000).find_map(|line| {
        let rest = line.trim().strip_prefix(run_graph::ANNOUNCE)?.trim();
        let path = Path::new(rest);
        (path.is_absolute() && path.is_file()).then(|| path.to_path_buf())
    })
}

/// A run's "Graph" control, on its row. Returns the path when clicked.
pub(crate) fn graph_link(ui: &mut egui::Ui, k: Ink, run: &crate::runs::Run) -> Option<PathBuf> {
    let path = announced(run)?;
    let mut open = false;
    ui.horizontal(|ui| {
        if ui
            .button("Graph")
            .on_hover_text(format!(
                "Open this run's live graph: every branch, the call each is firing, a timeline \
                 and the full text of every answer.\n{}",
                path.display()
            ))
            .clicked()
        {
            open = true;
        }
        ui.colored_label(k.faint, "live branches, calls and timeline");
    });
    open.then_some(path)
}

thread_local! {
    /// Graphs followed for a summary chip, by path: read incrementally and at
    /// most twice a second, so a focus page costs one small read per poll.
    static SUMMARIES: std::cell::RefCell<std::collections::HashMap<PathBuf, (Tail, RunGraph, Instant)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// `(firing, branches, failed, alive)` for the graph at `path`, kept current.
pub(crate) fn summary(path: &Path) -> Option<(usize, usize, usize, bool)> {
    SUMMARIES.with(|cache| {
        let mut cache = cache.borrow_mut();
        let entry = cache.entry(path.to_path_buf()).or_insert_with(|| {
            (
                Tail::new(path),
                RunGraph::default(),
                Instant::now() - Duration::from_secs(5),
            )
        });
        if entry.2.elapsed() >= Duration::from_millis(500) {
            entry.2 = Instant::now();
            entry.0.poll(&mut entry.1).ok()?;
        }
        let (_, firing, failed, branches) = entry.1.totals();
        Some((firing, branches, failed, entry.1.alive()))
    })
}

/// The focus page's Graph control: a button that opens the run's graph tab,
/// with a live "N firing · M branches" note beside it. Disabled, and saying
/// why, when the run has announced no graph. Returns the path when clicked.
pub(crate) fn focus_graph_button(
    ui: &mut egui::Ui,
    k: Ink,
    path: Option<&Path>,
) -> Option<PathBuf> {
    let size = Vec2::new(0.0, 30.0);
    let Some(path) = path else {
        ui.add_enabled(false, egui::Button::new("Graph").min_size(size))
            .on_disabled_hover_text("this run has not announced a live graph (it writes one once `kaos rebis run` starts firing)");
        return None;
    };
    let clicked = ui
        .add(egui::Button::new("Graph").min_size(size))
        .on_hover_text(format!(
            "open this run's live graph: every branch, what each is firing, a timeline and every call's full output\n{}",
            path.display()
        ))
        .clicked();
    let mut chip = false;
    if let Some((firing, branches, failed, alive)) = summary(path) {
        let mut text = format!("{firing} firing \u{00b7} {branches} branches");
        if failed > 0 {
            text.push_str(&format!(" \u{00b7} {failed} failed"));
        }
        let colour = if firing > 0 && alive { k.accent } else { k.mid };
        chip = ui
            .add(
                egui::Label::new(
                    egui::RichText::new(text)
                        .monospace()
                        .size(11.5)
                        .color(colour),
                )
                .sense(Sense::click()),
            )
            .on_hover_text("open the graph")
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked();
        if alive {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
    }
    (clicked || chip).then(|| path.to_path_buf())
}

/// One graph file on disk, as the watch list shows it.
#[derive(Clone, Debug)]
pub(crate) struct Listing {
    pub(crate) path: PathBuf,
    pub(crate) pid: Option<u32>,
    pub(crate) program: String,
    pub(crate) modified: std::time::SystemTime,
    pub(crate) ended: bool,
    pub(crate) alive: bool,
}

/// Read a graph's first and last few kilobytes: who wrote it, and whether it
/// has ended. The events are decoded by the shared model's own decoder.
fn peek(path: &Path) -> (Option<u32>, String, bool) {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return (None, String::new(), false);
    };
    let len = file.metadata().map_or(0, |m| m.len());
    let mut head = vec![0u8; 8192.min(len as usize)];
    let _ = file.read_exact(&mut head);
    let mut pid = None;
    let mut program = String::new();
    for line in String::from_utf8_lossy(&head).lines() {
        if let Some((
            _,
            run_graph::Event::Run {
                pid: p,
                program: name,
                ..
            },
        )) = run_graph::Event::decode(line)
        {
            pid = Some(p);
            program = name;
            break;
        }
    }
    let mut ended = false;
    if len > 0 {
        let from = len.saturating_sub(8192);
        if file.seek(SeekFrom::Start(from)).is_ok() {
            let mut tail = Vec::new();
            let _ = file.read_to_end(&mut tail);
            ended = String::from_utf8_lossy(&tail).lines().any(|line| {
                matches!(
                    run_graph::Event::decode(line),
                    Some((_, run_graph::Event::End { .. }))
                )
            });
        }
    }
    (pid, program, ended)
}

/// Every graph in `dir`, newest first.
pub(crate) fn listings(dir: &Path) -> Vec<Listing> {
    let mut out: Vec<Listing> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("graph"))
        .filter_map(|e| {
            let path = e.path();
            let modified = e.metadata().and_then(|m| m.modified()).ok()?;
            let (pid, program, ended) = peek(&path);
            let alive = !ended && pid.is_some_and(|p| Path::new(&format!("/proc/{p}")).exists());
            Some(Listing {
                path,
                pid,
                program,
                modified,
                ended,
                alive,
            })
        })
        .collect();
    out.sort_by(|a, b| b.modified.cmp(&a.modified));
    out
}

/// "Watch run…": every run graph on this machine, newest first; returns the
/// one picked.
pub(crate) fn watch_menu(ui: &mut egui::Ui, k: Ink) -> Option<PathBuf> {
    let mut picked = None;
    ui.menu_button("Watch run\u{2026}", |ui| {
        ui.set_min_width(420.0);
        ui.label(crate::kit::signpost("run graphs", k));
        ui.colored_label(k.faint, run_graph::graphs_dir().display().to_string());
        ui.separator();
        let list = listings(&run_graph::graphs_dir());
        if list.is_empty() {
            ui.colored_label(
                k.mid,
                "No run has written a graph yet. Every `kaos rebis run` writes one.",
            );
        }
        egui::ScrollArea::vertical()
            .max_height(360.0)
            .show(ui, |ui| {
                for item in list.iter().take(60) {
                    let (state, tone) = if item.alive {
                        ("running", k.accent)
                    } else if item.ended {
                        ("ended", k.success())
                    } else {
                        ("dead", k.faint)
                    };
                    let age = item.modified.elapsed().map_or(0, |d| d.as_millis() as u64);
                    let program = Path::new(&item.program)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&item.program);
                    let response = ui
                        .horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!("{state:<7}"))
                                    .monospace()
                                    .size(11.0)
                                    .color(tone),
                            );
                            let clicked = ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(format!(
                                            "pid {:<8} {}  \u{00b7} {} ago",
                                            item.pid.map_or("?".to_string(), |p| p.to_string()),
                                            if program.is_empty() { "?" } else { program },
                                            duration(age)
                                        ))
                                        .monospace()
                                        .size(12.0),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text(format!("{}\n{}", item.program, item.path.display()))
                                .clicked();
                            clicked
                        })
                        .inner;
                    if response {
                        picked = Some(item.path.clone());
                        ui.close_menu();
                    }
                }
            });
        ui.separator();
        if ui.button("Open graph file\u{2026}").clicked() {
            ui.close_menu();
            picked = rfd::FileDialog::new()
                .add_filter("run graph", &["graph"])
                .set_directory(run_graph::graphs_dir())
                .pick_file();
        }
    });
    picked
}

// ── the tab ────────────────────────────────────────────────────────────────

impl crate::Editor {
    /// Show the graph at `path` in its own tab, reusing one already open.
    pub(crate) fn open_run_graph(&mut self, path: PathBuf) {
        let existing = self.tabs.iter().find_map(|tab| match &tab.content {
            crate::Pane::Graph(view) if view.path() == path => Some(tab.id),
            _ => None,
        });
        if let Some(id) = existing {
            self.tabs.select(id);
        } else {
            let view = GraphView::open(path);
            let title = view.title();
            self.tabs.open(title, crate::Pane::Graph(Box::new(view)));
        }
    }

    pub(crate) fn run_graph_tab(&mut self, ui: &mut egui::Ui) {
        let k = self.ink;
        if let Some(crate::Pane::Graph(view)) = self.tabs.active_mut() {
            view.ui(ui, k);
        }
    }
}

// ── tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use kaos_core::run_graph::Event;

    const T0: u64 = 1_800_000_000_000;

    fn call(g: &mut RunGraph, at: u64, scope: &str, n: usize, what: &str) {
        g.apply(
            at,
            Event::Call {
                scope: scope.into(),
                call: n,
                seq: g.calls.len() + 1,
                replay: false,
                prompt: format!("You are working in the research repository. Other lanes run concurrently. {what}"),
            },
        );
        g.apply(
            at + 400,
            Event::Step {
                scope: scope.into(),
                call: n,
                text: "\u{25c7} read rebis/log/markets.tsv".into(),
            },
        );
        for (i, line) in [
            "model    generating turn 1 \u{00b7} openrouter:z-ai/glm-5.3-flash",
            "model    {",
            "   1 $ grep -c KXBTCD rebis/log/markets.tsv",
            "     \u{2192} exit 0 \u{00b7} 42",
            "model    The market KXBTCD has 42 rows; fees look like 0.7%.",
        ]
        .iter()
        .enumerate()
        {
            g.apply(
                at + 600 + i as u64 * 700,
                Event::Out {
                    scope: scope.into(),
                    call: n,
                    text: (*line).into(),
                },
            );
        }
    }

    fn done(g: &mut RunGraph, at: u64, scope: &str, n: usize, status: CallStatus) {
        g.apply(
            at,
            Event::Done {
                scope: scope.into(),
                call: n,
                status,
                ms: 0,
                text: "MARKET: kalshi:KXBTCD | STATE: HARVEST".into(),
            },
        );
    }

    /// Six lanes, each with two joined squares behind it and one live square
    /// (9 or 5 branches) firing now; a few errors. Like the simulator, in
    /// miniature and deterministic. Returns the graph and its "now".
    pub(crate) fn fixture() -> (RunGraph, u64) {
        let mut g = RunGraph::default();
        g.apply(
            T0,
            Event::Run {
                pid: 4_000_000,
                program: "rebis/main.rebis".into(),
                config: "rebis/config.rebis".into(),
                parallel: true,
                limit: 64,
                model: "openrouter:z-ai/glm-5.3-flash".into(),
            },
        );
        call(
            &mut g,
            T0,
            "root",
            0,
            "Prepare this run. Every file in rebis/log/ is append-only",
        );
        done(&mut g, T0 + 20_000, "root", 0, CallStatus::Ok);
        let lanes: Vec<String> = (0..6).map(|i| format!("s0:b{i}")).collect();
        g.apply(
            T0 + 21_000,
            Event::Square {
                parent: "root".into(),
                children: lanes.clone(),
            },
        );
        let mut square = 10;
        let mut t = T0 + 22_000;
        for (li, lane) in lanes.iter().enumerate() {
            let mut n = 0;
            let mut lt = t + li as u64 * 1_500;
            for round in 0..3 {
                for what in [
                    "READ ONLY build a bounded proposal memory",
                    "Choose exactly ONE market for this lane and CLAIM it",
                ] {
                    call(&mut g, lt, lane, n, what);
                    done(
                        &mut g,
                        lt + 9_000,
                        lane,
                        n,
                        if (li + n) % 7 == 3 {
                            CallStatus::Empty
                        } else {
                            CallStatus::Ok
                        },
                    );
                    n += 1;
                    lt += 10_000;
                }
                square += 1;
                let width = if (li + round) % 2 == 0 { 9 } else { 5 };
                let kids: Vec<String> = (0..width)
                    .map(|b| format!("{lane}/s{square}:b{b}"))
                    .collect();
                g.apply(
                    lt,
                    Event::Square {
                        parent: lane.clone(),
                        children: kids.clone(),
                    },
                );
                for (bi, kid) in kids.iter().enumerate() {
                    call(
                        &mut g,
                        lt + bi as u64 * 300,
                        kid,
                        0,
                        &format!("lens {}: propose one hypothesis", bi + 1),
                    );
                    if round < 2 || bi % 3 == 0 {
                        let status = if (li * 9 + bi + round) % 17 == 5 {
                            CallStatus::Error
                        } else {
                            CallStatus::Ok
                        };
                        done(&mut g, lt + 20_000 + bi as u64 * 900, kid, 0, status);
                    }
                }
                if round < 2 {
                    g.apply(
                        lt + 30_000,
                        Event::Join {
                            parent: lane.clone(),
                            children: kids,
                        },
                    );
                    lt += 32_000;
                    call(
                        &mut g,
                        lt,
                        lane,
                        n,
                        "Select exactly ONE proposal from the lenses above",
                    );
                    done(&mut g, lt + 6_000, lane, n, CallStatus::Ok);
                    n += 1;
                    lt += 7_000;
                }
            }
            t = t.max(lt);
        }
        g.apply(
            t + 1_000,
            Event::Diag {
                text: "lane s0:b3 retried a timed-out call".into(),
            },
        );
        let now = t + 25_000;
        g.last = now;
        (g, now)
    }

    fn shape_layout(
        g: &RunGraph,
        expanded: &BTreeSet<String>,
        folded: &BTreeSet<String>,
        filter: &Filter,
    ) -> Layout {
        let visible = visible(g, filter);
        layout(
            g,
            &Shape {
                expanded,
                folded,
                visible: visible.as_ref(),
            },
        )
    }

    fn assert_disjoint(l: &Layout) {
        for (i, a) in l.nodes.iter().enumerate() {
            for b in &l.nodes[i + 1..] {
                assert!(
                    !a.rect.shrink(0.5).intersects(b.rect.shrink(0.5)),
                    "{:?} overlaps {:?}",
                    a.key,
                    b.key
                );
            }
            assert!(
                a.rect.max.x <= l.size.x + 0.5 && a.rect.max.y <= l.size.y + 0.5,
                "{:?} outside size",
                a.key
            );
        }
        for (i, a) in l.groups.iter().enumerate() {
            for b in &l.groups[i + 1..] {
                let nested = a.rect.contains_rect(b.rect) || b.rect.contains_rect(a.rect);
                assert!(
                    nested || !a.rect.shrink(0.5).intersects(b.rect.shrink(0.5)),
                    "box {} overlaps {}",
                    a.square,
                    b.square
                );
            }
        }
    }

    #[test]
    fn the_tree_lays_out_without_overlap_and_folds_joined_squares() {
        let (g, _) = fixture();
        let none = BTreeSet::new();
        let l = shape_layout(&g, &none, &none, &Filter::default());
        assert_disjoint(&l);
        // root, 6 lanes, a history chip per lane, and the live square's branches.
        let cards = l
            .nodes
            .iter()
            .filter(|n| matches!(n.key, Key::Branch(_)))
            .count();
        let histories = l
            .nodes
            .iter()
            .filter(|n| matches!(n.key, Key::History(_)))
            .count();
        assert_eq!(histories, 6);
        let live: usize = (0..6).map(|li| if (li + 2) % 2 == 0 { 9 } else { 5 }).sum();
        assert_eq!(cards, 1 + 6 + live);
        // Every live branch sits inside its square's box; boxes are live only.
        for group in &l.groups {
            assert!(group.joined.is_none() || group.parent == "root");
        }
        for node in &l.nodes {
            if let Key::Branch(scope) = &node.key {
                if scope.contains('/') {
                    let parent = run_graph::parent_scope(scope).unwrap();
                    let b = l
                        .groups
                        .iter()
                        .find(|b| b.parent == parent && b.square == square_of(scope))
                        .expect("box");
                    assert!(b.rect.contains_rect(node.rect), "{scope} escapes its box");
                }
            }
        }
        // Tree order: a lane's chip and branches follow its card.
        let order: Vec<&Key> = l.nodes.iter().map(|n| &n.key).collect();
        let lane0 = order
            .iter()
            .position(|k| **k == Key::Branch("s0:b0".into()))
            .unwrap();
        assert_eq!(*order[lane0 + 1], Key::History("s0:b0".into()));
        assert!(matches!(order[lane0 + 2], Key::Branch(s) if s.starts_with("s0:b0/")));
        // Nine leaves are a 3×3 grid, not a column.
        let nine: Vec<&Node> = l
            .nodes
            .iter()
            .filter(|n| matches!(&n.key, Key::Branch(s) if s.starts_with("s0:b0/")))
            .collect();
        assert_eq!(nine.len(), 9);
        let rows: BTreeSet<i32> = nine.iter().map(|n| n.rect.top() as i32).collect();
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn expanding_history_and_a_square_and_folding_a_lane() {
        let (g, _) = fixture();
        let none = BTreeSet::new();
        let mut expanded = BTreeSet::new();
        expanded.insert(Key::History("s0:b0".into()).token());
        let l = shape_layout(&g, &expanded, &none, &Filter::default());
        assert_disjoint(&l);
        let lane_chips = l
            .nodes
            .iter()
            .filter(|n| matches!(&n.key, Key::Group { parent, .. } if parent == "s0:b0"))
            .count();
        assert_eq!(lane_chips, 2, "history opens into its squares");
        let square = l
            .nodes
            .iter()
            .find_map(|n| match &n.key {
                Key::Group { parent, square } if parent == "s0:b0" => Some(square.clone()),
                _ => None,
            })
            .unwrap();
        expanded.insert(
            Key::Group {
                parent: "s0:b0".into(),
                square: square.clone(),
            }
            .token(),
        );
        let l2 = shape_layout(&g, &expanded, &none, &Filter::default());
        assert_disjoint(&l2);
        assert!(l2
            .groups
            .iter()
            .any(|b| b.square == square && b.joined.is_some()));
        assert!(l2.nodes.len() > l.nodes.len());

        let mut folded = BTreeSet::new();
        folded.insert("s0:b0".to_string());
        let l3 = shape_layout(&g, &none, &folded, &Filter::default());
        assert!(!l3
            .nodes
            .iter()
            .any(|n| n.key.parent().as_deref() == Some("s0:b0")));
        assert_disjoint(&l3);
    }

    #[test]
    fn filters_keep_matches_with_their_ancestors() {
        let (g, _) = fixture();
        let none = BTreeSet::new();
        let errors = Filter {
            errors: true,
            ..Filter::default()
        };
        let l = shape_layout(&g, &none, &none, &errors);
        assert_disjoint(&l);
        let erring: Vec<&str> = g
            .calls
            .iter()
            .filter(|c| c.status == Some(CallStatus::Error))
            .map(|c| c.scope.as_str())
            .collect();
        assert!(!erring.is_empty());
        for scope in &erring {
            assert!(
                l.find(&Key::Branch(scope.to_string())).is_some(),
                "{scope} hidden by errors-only"
            );
        }
        assert!(l.find(&Key::Branch("root".into())).is_some());
        let firing = Filter {
            firing: true,
            ..Filter::default()
        };
        let l = shape_layout(&g, &none, &none, &firing);
        for node in &l.nodes {
            if let Key::Branch(scope) = &node.key {
                assert!(g.busy(scope), "{scope} is not firing");
            }
        }
        let text = Filter {
            text: "lens 3".into(),
            ..Filter::default()
        };
        let l = shape_layout(&g, &none, &none, &text);
        assert!(l.nodes.iter().all(|n| match &n.key {
            Key::Branch(s) => !s.contains('/') || s.ends_with(":b2"),
            _ => true,
        }));
    }

    #[test]
    fn time_maps_both_ways_and_ticks_are_readable() {
        let map = TimeMap {
            left: 100.0,
            width: 600.0,
            start: 0.0,
            end: 60_000.0,
        };
        assert_eq!(map.x(0.0), 100.0);
        assert_eq!(map.x(60_000.0), 700.0);
        assert!((map.t(400.0) - 30_000.0).abs() < 1e-6);
        assert_eq!(tick_step(map.ms_per_px(), 84.0), 10_000);
        let ticks = ticks(&map, 0);
        assert_eq!(ticks.first().unwrap().1, "0:00");
        assert_eq!(ticks[1].1, "0:10");
        for pair in ticks.windows(2) {
            assert!(pair[1].0 - pair[0].0 >= 84.0);
        }
        // Long spans read in hours.
        let day = TimeMap {
            left: 0.0,
            width: 800.0,
            start: 0.0,
            end: 6.0 * 3_600_000.0,
        };
        let t = super::ticks(&day, 0);
        assert!(t.len() >= 3 && t.len() <= 10, "{t:?}");
        assert_eq!(t[1].1, "1:00:00");
        // A running call grows to now; an off-screen one is skipped; a tiny
        // one keeps two pixels.
        let (g, now) = fixture();
        let running = g.calls.iter().find(|c| c.running()).unwrap();
        let span = TimeMap {
            left: 0.0,
            width: 1000.0,
            start: (now - 100_000) as f64,
            end: now as f64,
        };
        let (_, x1) = span.bar(running, now).unwrap();
        assert!((x1 - 1000.0).abs() < 0.01);
        let early = TimeMap {
            start: 0.0,
            end: 1000.0,
            ..span
        };
        assert!(early.bar(running, now).is_none());
        assert_eq!(clock(3_725_000), "1:02:05");
        assert_eq!(duration(1_500), "1.5s");
    }

    #[test]
    fn a_graph_line_on_the_stream_names_the_file() {
        let dir = std::env::temp_dir().join(format!("kaos-rgv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("7.graph");
        std::fs::write(&path, format!("{}\n", run_graph::HEADER)).unwrap();
        let lines = [
            "run started",
            &format!("graph {}", path.display()),
            "graph not-a-path",
        ];
        assert_eq!(announced_in(lines.iter().copied()), Some(path.clone()));
        assert_eq!(announced_in(["graph relative.graph"].into_iter()), None);
        let listed = listings(&dir);
        assert_eq!(listed.len(), 1);
        assert!(!listed[0].alive);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_calls_output_previews_and_searches() {
        let (g, _) = fixture();
        let call = g.calls.iter().find(|c| c.running()).unwrap();
        // The preview skips a lone brace and closes up runs of spaces.
        assert_eq!(
            last_line(call).as_deref(),
            Some("model The market KXBTCD has 42 rows; fees look like 0.7%.")
        );
        let tail = tail_lines(call, 3);
        assert_eq!(tail.len(), 3);
        assert!(tail[0].contains("$ grep"));
        assert_eq!(match_count(call, "kxbtcd"), 2);
        assert_eq!(match_count(call, ""), 0);
        let text = log_text(call);
        assert!(text.starts_with("+0:00 \u{00bb} \u{25c7} read"), "{text}");
        assert_eq!(text.lines().count(), lines(call).len());
        // The live call of a branch is the firing one; a filter finds output.
        let scope = call.scope.clone();
        assert_eq!(
            current_call(&g, &scope).map(|i| g.calls[i].running()),
            Some(true)
        );
        let found = visible(
            &g,
            &Filter {
                text: "fees look".into(),
                ..Filter::default()
            },
        )
        .unwrap();
        assert!(found.contains(&scope));
        // Matches are marked without disturbing the text.
        let job = log_job(
            Ink::in_mode(true),
            0,
            1_000,
            false,
            "a KXBTCD b kxbtcd",
            "kxbtcd",
            true,
        );
        assert_eq!(job.text, "+0:01  a KXBTCD b kxbtcd");
        assert_eq!(
            job.sections
                .iter()
                .filter(|s| s.format.background != Color32::TRANSPARENT)
                .count(),
            2
        );
    }

    #[test]
    fn a_branch_shows_its_live_call_unless_one_is_picked_and_pins_dedupe() {
        let (g, now) = fixture();
        let mut view = GraphView::fixed(g, now);
        let scope = "s0:b0".to_string();
        view.set_focus(Some(Key::Branch(scope.clone())));
        let live = view.shown_call().unwrap();
        assert_eq!(Some(live), current_call(&view.graph, &scope));
        let first = view.graph.branches[&scope].calls[0];
        view.pick = Some(first);
        assert_eq!(view.shown_call(), Some(first));
        // A pick from another branch is ignored.
        view.pick = Some(view.graph.branches["root"].calls[0]);
        assert_eq!(view.shown_call(), Some(live));
        view.pin(PinTarget::Branch(scope.clone()));
        view.pin(PinTarget::Branch(scope));
        view.pin(PinTarget::Call(first));
        assert_eq!(view.pins.len(), 2);
    }

    #[test]
    fn the_view_follows_a_file_as_it_grows() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("kaos-rgv-tail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("9.graph");
        let writer = run_graph::Writer::create(&path).unwrap();
        writer.emit(&Event::Run {
            pid: u32::MAX - 7,
            program: "p.rebis".into(),
            config: String::new(),
            parallel: true,
            limit: 4,
            model: "sim".into(),
        });
        let mut view = GraphView::open(path.clone());
        assert_eq!(view.graph.pid, Some(u32::MAX - 7));
        assert_eq!(view.run_state(), RunState::Dead, "no such process");
        assert_eq!(view.title(), format!("graph \u{00b7} {}", u32::MAX - 7));
        writer.emit(&Event::Square {
            parent: "root".into(),
            children: vec!["s1:b0".into(), "s1:b1".into()],
        });
        writer.emit(&Event::Call {
            scope: "s1:b1".into(),
            call: 0,
            seq: 1,
            replay: false,
            prompt: "go".into(),
        });
        view.polled = None;
        view.poll();
        assert_eq!(view.layout().nodes.len(), 3);
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        writeln!(
            f,
            "{}",
            Event::End {
                status: "answered".into(),
                text: "ok".into()
            }
            .encode(run_graph::now_ms())
        )
        .unwrap();
        view.polled = None;
        view.poll();
        assert_eq!(view.run_state(), RunState::Ended);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Draw the whole view headless, in both themes and three widths; with
    /// `KAOS_LAYOUT_SHOTS` set, write PNGs. `KAOS_RUN_GRAPH_FIXTURE` swaps in
    /// a real graph file (e.g. one the simulator wrote).
    #[test]
    fn the_view_renders_legibly_in_both_themes() {
        let (graph, now) = match std::env::var_os("KAOS_RUN_GRAPH_FIXTURE") {
            Some(path) => {
                let g = run_graph::read(Path::new(&path)).unwrap();
                let now = g.last;
                (g, now)
            }
            None => fixture(),
        };
        for light in [true, false] {
            for (w, h) in [(1500.0, 950.0), (1100.0, 800.0), (760.0, 700.0)] {
                for focus in [false, true] {
                    let ink = Ink::in_mode(light);
                    let ctx = crate::test_context();
                    crate::theme::install_theme(&ctx, ink);
                    let mut view = GraphView::fixed(graph.clone(), now);
                    if focus {
                        // A firing branch, followed live, searched, and two
                        // logs popped out beside it.
                        let ci = view
                            .graph
                            .calls
                            .iter()
                            .rposition(|c| c.running() && !c.transcript.is_empty())
                            .or_else(|| {
                                view.graph
                                    .calls
                                    .iter()
                                    .rposition(|c| !c.transcript.is_empty())
                            })
                            .unwrap_or(0);
                        let scope = view.graph.calls[ci].scope.clone();
                        view.set_focus(Some(Key::Branch(scope)));
                        view.filter.text = std::env::var("KAOS_RUN_GRAPH_NEEDLE")
                            .unwrap_or_else(|_| "exit".into());
                        let others: Vec<String> = view
                            .graph
                            .calls
                            .iter()
                            .rev()
                            .filter(|c| !c.transcript.is_empty())
                            .map(|c| c.scope.clone())
                            .filter(|s| *s != view.graph.calls[ci].scope)
                            .take(2)
                            .collect();
                        for other in others {
                            view.pin(PinTarget::Branch(other));
                        }
                    }
                    let mut atlas = crate::multiverse::shot::Atlas::default();
                    let mut last = None;
                    for n in 0..4 {
                        let output = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                                // Time moves, so windows finish fading in.
                                time: Some(1.0 + n as f64 * 0.5),
                                ..Default::default()
                            },
                            |ctx| {
                                egui::CentralPanel::default().show(ctx, |ui| view.ui(ui, ink));
                            },
                        );
                        atlas.absorb(&output);
                        last = Some(output);
                    }
                    let output = last.unwrap();
                    assert!(!view.layout().nodes.is_empty());
                    if let Some(dir) = std::env::var_os("KAOS_LAYOUT_SHOTS") {
                        let dir = PathBuf::from(dir);
                        std::fs::create_dir_all(&dir).unwrap();
                        let name = format!(
                            "run-graph-{}-{}{}.png",
                            if light { "light" } else { "dark" },
                            w as u32,
                            if focus { "-focus" } else { "" }
                        );
                        crate::multiverse::shot::rasterise(&ctx, output, ink, &atlas)
                            .save_png(dir.join(name))
                            .unwrap();
                    }
                }
            }
        }
    }

    /// The focused run tab with its Graph button, and the graph tab it
    /// opens, drawn by the real frame. PNGs when KAOS_SKY_SHOTS is set.
    #[test]
    fn the_focus_page_opens_the_graph() {
        use crate::{install_fonts, install_theme, Editor, Pane};
        let dir = std::env::temp_dir().join(format!("kaos-rgv-focus-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("4242.graph");
        let (g, _) = fixture();
        let _ = g;
        // A real file for the run to announce: the fixture, re-encoded.
        let source = std::env::var_os("KAOS_RUN_GRAPH_FIXTURE").map(PathBuf::from);
        match &source {
            Some(from) => {
                std::fs::copy(from, &path).unwrap();
            }
            None => {
                let writer = run_graph::Writer::create(&path).unwrap();
                writer.emit(&Event::Run {
                    pid: u32::MAX - 3,
                    program: "p.rebis".into(),
                    config: String::new(),
                    parallel: true,
                    limit: 2,
                    model: "sim".into(),
                });
                writer.emit(&Event::Square {
                    parent: "root".into(),
                    children: vec!["s0:b0".into(), "s0:b1".into()],
                });
                writer.emit(&Event::Call {
                    scope: "s0:b0".into(),
                    call: 0,
                    seq: 1,
                    replay: false,
                    prompt: "count lines".into(),
                });
                writer.emit(&Event::Out {
                    scope: "s0:b0".into(),
                    call: 0,
                    text: "   1 $ wc -l a.txt".into(),
                });
            }
        }
        let shots = std::env::var_os("KAOS_SKY_SHOTS").map(|d| PathBuf::from(d).join("run-graph"));
        for light in [false, true] {
            let ink = Ink::in_mode(light);
            let ctx = crate::test_context();
            install_theme(&ctx, ink);
            install_fonts(&ctx);
            let mut editor = Editor::new(kaos_core::visual::Mandala::new());
            editor.ink = ink;
            let lines = vec![
                "run      started".to_string(),
                format!("graph {}", path.display()),
            ];
            let mut run = crate::runs::Run::from_parts(7, "(\"count lines\")", "", lines);
            run.state = crate::runs::State::Running;
            assert_eq!(announced(&run), Some(path.clone()));
            editor.runs.runs.push(run);
            let id = editor.tabs.open("run #7", Pane::Run(7));
            editor.tabs.select(id);
            let mut atlas = crate::multiverse::shot::Atlas::default();
            let mut saw_button = false;
            for n in 0..6 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(1440.0, 900.0),
                        )),
                        time: Some(1.0 + n as f64 * 0.1),
                        ..Default::default()
                    },
                    |ctx| editor.frame(ctx),
                );
                atlas.absorb(&output);
                saw_button |= output.shapes.iter().any(
                    |s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "Graph"),
                );
                if n == 5 {
                    if let Some(dir) = &shots {
                        std::fs::create_dir_all(dir).unwrap();
                        crate::multiverse::shot::rasterise(&ctx, output, ink, &atlas)
                            .save_png(dir.join(format!(
                                "focus-{}.png",
                                if light { "light" } else { "dark" }
                            )))
                            .unwrap();
                    }
                }
            }
            assert!(saw_button, "the focus page has a Graph button");
            // What the button does: the run's graph opens in its own tab.
            editor.apply_run_acts(&ctx, 7, vec![crate::RunAct::Graph]);
            assert!(matches!(editor.tabs.active(), Some(Pane::Graph(view)) if view.path() == path));
            editor.apply_run_acts(&ctx, 7, vec![crate::RunAct::Graph]);
            assert_eq!(
                editor
                    .tabs
                    .iter()
                    .filter(|t| matches!(t.content, Pane::Graph(_)))
                    .count(),
                1,
                "a second press switches, not duplicates"
            );
            for n in 0..4 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(1440.0, 900.0),
                        )),
                        time: Some(2.0 + n as f64 * 0.1),
                        ..Default::default()
                    },
                    |ctx| editor.frame(ctx),
                );
                atlas.absorb(&output);
                if n == 3 {
                    if let Some(dir) = &shots {
                        crate::multiverse::shot::rasterise(&ctx, output, ink, &atlas)
                            .save_png(
                                dir.join(format!(
                                    "tab-{}.png",
                                    if light { "light" } else { "dark" }
                                )),
                            )
                            .unwrap();
                    }
                }
            }
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
