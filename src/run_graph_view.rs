//! Watching a run: the terminal's live picture of a Rebis run's run graph.
//!
//! A parallel run's own stream buffers each branch until its square joins, so
//! the stream cannot say what concurrent lanes are doing. The run graph can
//! (see [`kaos_core::run_graph`]): the run writes every branch, call, step and
//! join to it as they happen. This module draws that file — a branch tree, a
//! timeline of calls and the focused call in full — and nothing else: it reads
//! the shared [`RunGraph`](kaos_core::run_graph::RunGraph) model through a [`Tail`](kaos_core::run_graph::Tail), so it shows exactly what
//! the visual desk shows.
//!
//! Opened full-screen by `kaos rebis watch`, or over the TUI with `G` in the
//! run browser and `/watch`. `kaos rebis watch --once` prints `RunGraphView::snapshot`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyModifiers};
use kaos_core::run_graph::{self, BranchState, Call, CallStatus, Control, RunGraph, Tail};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;

/// How often the file is read.
const POLL: Duration = Duration::from_millis(250);
/// Joined squares kept as their own rows under a branch; older ones fold into
/// one history row, so a lane that has looped for hours stays one screen.
const KEEP_JOINED: usize = 3;
/// Prompt lines shown before the prompt is expanded.
const PROMPT_LINES: usize = 6;
/// Timeline scales, in milliseconds per column.
const LEVELS: [u64; 23] = [
    50, 100, 250, 500, 1_000, 1_500, 2_000, 3_000, 5_000, 7_500, 10_000, 15_000, 20_000, 30_000,
    45_000, 60_000, 90_000, 120_000, 180_000, 300_000, 600_000, 900_000, 1_800_000,
];
/// Tick spacings for the time axis.
const TICKS: [u64; 14] = [
    1_000, 2_000, 5_000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000, 600_000, 900_000,
    1_800_000, 3_600_000, 7_200_000,
];

/// What a key asked the host to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Stay,
    Close,
}

/// The pane holding the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Tree,
    Timeline,
    Detail,
}

/// What the detail pane shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// The focused row's calls, newest first; `sel` counts from the newest.
    List { sel: usize },
    /// One call in full; `index` is into [`RunGraph::calls`], `scroll` is in
    /// wrapped rows.
    Call { index: usize, scroll: usize },
}

/// Whether a row hides or shows what is beneath it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    Leaf,
    Open,
    Closed,
}

/// One line of the branch tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// A branch, by scope.
    Branch(String),
    /// A joined square under `parent`: `square` is its id (`s14`).
    Square {
        parent: String,
        square: String,
        children: Vec<String>,
    },
    /// The joined squares under `parent` older than the last few.
    History {
        parent: String,
        squares: usize,
        children: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub depth: usize,
    pub kind: RowKind,
    pub fold: Fold,
}

impl Row {
    /// A stable identity, so focus survives the tree growing around it.
    fn key(&self) -> String {
        match &self.kind {
            RowKind::Branch(scope) => format!("b:{scope}"),
            RowKind::Square { parent, square, .. } => square_key(parent, square),
            RowKind::History { parent, .. } => history_key(parent),
        }
    }
}

fn square_key(parent: &str, square: &str) -> String {
    format!("q:{parent}|{square}")
}

fn history_key(parent: &str) -> String {
    format!("h:{parent}")
}

/// The square a scope's last step belongs to: `s3:b0/s7:b2` → `s7`.
fn square_of(scope: &str) -> &str {
    let last = scope.rsplit('/').next().unwrap_or(scope);
    last.split(':').next().unwrap_or(last)
}

/// Children grouped by the square that opened them, in opening order.
fn squares(children: &[String]) -> Vec<(String, Vec<String>)> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for child in children {
        let square = square_of(child);
        match groups.iter_mut().find(|(s, _)| s == square) {
            Some((_, kids)) => kids.push(child.clone()),
            None => groups.push((square.to_string(), vec![child.clone()])),
        }
    }
    groups
}

// ── formatting ─────────────────────────────────────────────────────────────

/// A duration, short: `850ms`, `12.3s`, `4m05s`, `1h02m`.
pub fn duration(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else if ms < 3_600_000 {
        format!("{}m{:02}s", ms / 60_000, (ms / 1000) % 60)
    } else {
        format!("{}h{:02}m", ms / 3_600_000, (ms / 60_000) % 60)
    }
}

/// A clock offset: `3:07`, `1:02:09`.
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn char_width(c: char) -> usize {
    let mut buf = [0u8; 4];
    Span::raw(&*c.encode_utf8(&mut buf)).width()
}

/// Cut `text` to `width` columns, ending in `…` when cut.
fn fit(text: &str, width: usize) -> String {
    if Span::raw(text).width() <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = char_width(c);
        if used + w + 1 > width {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

fn first_line(text: &str) -> &str {
    text.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
}

fn state_word(state: BranchState) -> &'static str {
    match state {
        BranchState::Waiting => "WAITING",
        BranchState::Firing => "FIRING",
        BranchState::Active => "ACTIVE",
        BranchState::Joined => "JOINED",
    }
}

fn status_word(call: &Call) -> &'static str {
    match call.status {
        None => "FIRING",
        Some(CallStatus::Ok) => "OK",
        Some(CallStatus::Empty) => "EMPTY",
        Some(CallStatus::Error) => "ERROR",
    }
}

// ── call documents ─────────────────────────────────────────────────────────

/// One logical line of a call document, before wrapping: a gutter (a time
/// offset, a status word) and text.
pub(crate) struct DocLine {
    gutter: String,
    gutter_style: Style,
    text: String,
    style: Style,
}

impl DocLine {
    fn plain(text: String, style: Style) -> Self {
        Self {
            gutter: String::new(),
            gutter_style: Style::new(),
            text,
            style,
        }
    }
}

/// What a call printed: its transcript, or — from a graph written before
/// transcripts existed — its narration steps.
fn transcript(call: &Call) -> Vec<(u64, bool, &str)> {
    if call.transcript.is_empty() {
        call.steps
            .iter()
            .map(|(at, text)| (*at, true, text.as_str()))
            .collect()
    } else {
        call.transcript
            .iter()
            .map(|(at, narrated, text)| (*at, *narrated, text.as_str()))
            .collect()
    }
}

/// Text fit for a terminal cell grid: no escape sequences, no tabs, no other
/// control characters.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => {
                // CSI: ESC [ … final byte in @..~ ; anything else: drop ESC + one.
                if chars.peek() == Some(&'[') {
                    chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                } else {
                    chars.next();
                }
            }
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Split `text` into pieces of at most `width` columns.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows = vec![String::new()];
    let mut used = 0;
    for c in text.chars() {
        let w = char_width(c);
        if used + w > width && used > 0 {
            rows.push(String::new());
            used = 0;
        }
        rows.last_mut().unwrap().push(c);
        used += w;
    }
    rows
}

/// `text` in `style`, with every (ASCII case-insensitive) occurrence of
/// `needle` marked. Returns the spans and whether anything matched.
fn highlight(text: &str, style: Style, needle: &str, marked: Style) -> (Vec<Span<'static>>, bool) {
    if needle.is_empty() {
        return (vec![Span::styled(text.to_string(), style)], false);
    }
    let hay = text.to_ascii_lowercase();
    let needle = needle.to_ascii_lowercase();
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(at) = hay[from..].find(&needle).map(|i| i + from) {
        let end = at + needle.len();
        if !text.is_char_boundary(at) || !text.is_char_boundary(end) {
            break;
        }
        if at > from {
            spans.push(Span::styled(text[from..at].to_string(), style));
        }
        spans.push(Span::styled(text[at..end].to_string(), marked));
        from = end;
    }
    let hit = from > 0;
    if from < text.len() {
        spans.push(Span::styled(text[from..].to_string(), style));
    }
    (spans, hit)
}

/// Wrap a document to `width`, marking `needle`. Returns the rows and the
/// rows that hold a match; the match row `cursor` is marked more loudly.
fn layout_doc(
    doc: &[DocLine],
    width: usize,
    needle: &str,
    cursor: Option<usize>,
    ink: &Ink,
) -> (Vec<Line<'static>>, Vec<usize>) {
    let mut rows = Vec::new();
    let mut matches = Vec::new();
    for line in doc {
        let gutter_w = Span::raw(&line.gutter).width();
        let room = width.saturating_sub(gutter_w).max(8);
        for (k, piece) in wrap(&line.text, room).into_iter().enumerate() {
            let row = rows.len();
            let marked = if cursor == Some(row) {
                Style::new()
                    .fg(ink.ground)
                    .bg(ink.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::new().fg(ink.ground).bg(ink.warn)
            };
            let (spans, hit) = highlight(&piece, line.style, needle, marked);
            if hit {
                matches.push(row);
            }
            let gutter = if k == 0 {
                Span::styled(line.gutter.clone(), line.gutter_style)
            } else {
                Span::raw(" ".repeat(gutter_w))
            };
            rows.push(Line::from(
                std::iter::once(gutter).chain(spans).collect::<Vec<_>>(),
            ));
        }
    }
    (rows, matches)
}

/// A call's whole transcript as plain text, from line `from` on (for `--call`
/// and `--follow`).
fn plain_transcript(call: &Call, from: usize) -> Vec<String> {
    let mut out = Vec::new();
    let entries = transcript(call);
    // An offset is printed when it changes, so a burst reads as one block.
    let mut last = from
        .checked_sub(1)
        .and_then(|i| entries.get(i))
        .map(|(at, ..)| format!("+{}", duration(at.saturating_sub(call.started))))
        .unwrap_or_default();
    for (at, narrated, text) in entries.into_iter().skip(from) {
        let offset = format!("+{}", duration(at.saturating_sub(call.started)));
        for (k, line) in text.split('\n').enumerate() {
            let mark = match (k, narrated) {
                (0, true) => "▸ ",
                _ => "  ",
            };
            let gutter = if k == 0 && offset != last {
                last = offset.clone();
                format!("{offset:>7}")
            } else {
                " ".repeat(7)
            };
            out.push(format!("{gutter} {mark}{}", clean(line)));
        }
    }
    out
}

// ── colours ────────────────────────────────────────────────────────────────

/// The palette in force, as terminal colours. Same roles as the rest of the
/// TUI: accent = live work, secondary = flow, danger = failure.
struct Ink {
    ground: Color,
    fill: Color,
    ink: Color,
    mid: Color,
    faint: Color,
    rule: Color,
    accent: Color,
    secondary: Color,
    danger: Color,
    warn: Color,
}

fn ink() -> Ink {
    let tone = |(r, g, b): (u8, u8, u8)| Color::Rgb(r, g, b);
    let p = crate::theme::current();
    // A warning is the ink, with a word beside it: Contour has no amber.
    let warn = p.ink;
    Ink {
        ground: tone(p.ground),
        fill: tone(p.fill),
        ink: tone(p.ink),
        mid: tone(p.mid),
        faint: tone(p.faint),
        rule: tone(p.rule),
        accent: tone(p.accent),
        secondary: tone(p.secondary),
        danger: tone(p.danger),
        warn: tone(warn),
    }
}

fn status_color(ink: &Ink, status: Option<CallStatus>) -> Color {
    match status {
        None => ink.accent,
        Some(CallStatus::Ok) => ink.secondary,
        Some(CallStatus::Empty) => ink.warn,
        Some(CallStatus::Error) => ink.danger,
    }
}

// ── the view ───────────────────────────────────────────────────────────────

pub struct RunGraphView {
    reader: Tail,
    pub graph: RunGraph,
    read_error: Option<String>,
    last_poll: Option<Instant>,
    opened_at: Instant,
    alive: bool,
    paused: bool,
    rows: Vec<Row>,
    focus: usize,
    focus_key: String,
    tree_top: usize,
    pub pane: Pane,
    /// Branch scopes the reader folded.
    collapsed: BTreeSet<String>,
    /// Joined squares and history rows the reader unfolded.
    opened: BTreeSet<String>,
    pub follow: bool,
    /// Index into [`LEVELS`]; `None` fits the whole run.
    zoom: Option<usize>,
    pan_start: u64,
    pub filter: String,
    filtering: bool,
    /// Per call: whether it matches the filter (finished calls only).
    filter_cache: Vec<Option<bool>>,
    pub detail: Detail,
    prompt_open: bool,
    help: bool,
    confirm_stop: bool,
    notice: Option<(Instant, String)>,
    dirty: bool,
    last_draw: Option<Instant>,
    // Measured at the last render, for keys that page or pan.
    tree_rows: usize,
    detail_rows: usize,
    timeline_cols: usize,
    /// The clock the view treats as "now"; tests pin it.
    pinned_now: Option<u64>,
    /// The detail call was chosen by the view for the focused branch, so it
    /// moves on to the branch's next call by itself.
    auto: bool,
    /// Keep the detail scrolled to the newest line (`tail -f`).
    pub tail: bool,
    /// The focused call's transcript, full-screen.
    pub output_mode: bool,
    /// Wrapped rows of the call document holding a search match, and the
    /// last match `n`/`N` moved to. Measured at the last render.
    match_rows: Vec<usize>,
    match_cursor: Option<usize>,
    /// The call document's last scrollable row, measured at the last render.
    doc_max: usize,
}

impl RunGraphView {
    /// Watch the graph file at `path`.
    pub fn open(path: &Path) -> Self {
        let mut view = Self {
            reader: Tail::new(path),
            graph: RunGraph::default(),
            read_error: None,
            last_poll: None,
            opened_at: Instant::now(),
            alive: false,
            paused: false,
            rows: Vec::new(),
            focus: 0,
            focus_key: String::new(),
            tree_top: 0,
            pane: Pane::Tree,
            collapsed: BTreeSet::new(),
            opened: BTreeSet::new(),
            follow: true,
            zoom: None,
            pan_start: 0,
            filter: String::new(),
            filtering: false,
            filter_cache: Vec::new(),
            detail: Detail::List { sel: 0 },
            prompt_open: false,
            help: false,
            confirm_stop: false,
            notice: None,
            dirty: true,
            last_draw: None,
            tree_rows: 20,
            detail_rows: 10,
            timeline_cols: 60,
            pinned_now: None,
            auto: true,
            tail: true,
            output_mode: false,
            match_rows: Vec::new(),
            match_cursor: None,
            doc_max: 0,
        };
        view.tick();
        view
    }

    /// Resolve `latest`, a pid or a path, and open it.
    pub fn locate(spec: &str) -> Result<Self, String> {
        let path = run_graph::locate(spec).ok_or_else(|| {
            format!(
                "no run graph for `{}` (looked in {})",
                if spec.trim().is_empty() {
                    "latest"
                } else {
                    spec.trim()
                },
                run_graph::graphs_dir().display()
            )
        })?;
        Ok(Self::open(&path))
    }

    /// The file being watched.
    pub fn path(&self) -> &Path {
        self.reader.path()
    }

    /// Pin "now" (tests and snapshots of dead runs).
    pub fn pin_now(&mut self, now: u64) {
        self.pinned_now = Some(now);
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn focus(&self) -> usize {
        self.focus
    }

    /// Read whatever the run appended, at most every `POLL`. Returns whether
    /// anything changed.
    pub fn tick(&mut self) -> bool {
        if self.last_poll.is_some_and(|at| at.elapsed() < POLL) {
            return false;
        }
        self.last_poll = Some(Instant::now());
        let mut changed = false;
        match self.reader.poll(&mut self.graph) {
            Ok(applied) => {
                changed = applied > 0;
                if self.read_error.take().is_some() {
                    changed = true;
                }
            }
            Err(error) => {
                let error = error.to_string();
                if self.read_error.as_deref() != Some(&error) {
                    self.read_error = Some(error);
                    changed = true;
                }
            }
        }
        let alive = self.graph.alive();
        let paused = alive && self.graph.pid.is_some_and(run_graph::paused);
        if alive != self.alive || paused != self.paused {
            self.alive = alive;
            self.paused = paused;
            changed = true;
        }
        if changed {
            self.rebuild();
            self.sync_detail();
            self.dirty = true;
        }
        changed
    }

    /// Whether a host loop should redraw now: something changed, a call is
    /// firing (the spinners turn), or the run is alive (its clock moves).
    pub fn needs_draw(&self) -> bool {
        let since = self.last_draw.map_or(Duration::MAX, |at| at.elapsed());
        self.dirty
            || self.notice.is_some()
            || (self.graph.running().next().is_some() && since >= Duration::from_millis(120))
            || (self.alive && since >= Duration::from_secs(1))
    }

    fn now(&self) -> u64 {
        if let Some(now) = self.pinned_now {
            return now;
        }
        if let Some((at, ..)) = &self.graph.ended {
            return *at;
        }
        if self.alive {
            run_graph::now_ms()
        } else {
            self.graph.last
        }
    }

    fn run_start(&self) -> u64 {
        self.graph
            .started
            .or_else(|| self.graph.branches.get("root").map(|b| b.opened))
            .unwrap_or(self.graph.last)
    }

    fn say(&mut self, text: impl Into<String>) {
        self.notice = Some((Instant::now(), text.into()));
        self.dirty = true;
    }

    /// RUNNING, PAUSED, ENDED or DEAD.
    pub fn run_state(&self) -> &'static str {
        if self.graph.ended.is_some() {
            "ENDED"
        } else if self.paused {
            "PAUSED"
        } else if self.alive {
            "RUNNING"
        } else {
            "DEAD"
        }
    }

    /// A call's name: the shared model's label, so both views agree.
    fn label(&self, call: &Call) -> String {
        call.label.clone()
    }

    fn branch_label(&self, scope: &str) -> String {
        self.graph.branch_label(scope)
    }

    // ── the tree ───────────────────────────────────────────────────────────

    fn call_matches(&mut self, index: usize) -> bool {
        if self.filter_cache.len() < self.graph.calls.len() {
            self.filter_cache.resize(self.graph.calls.len(), None);
        }
        if let Some(hit) = self.filter_cache[index] {
            return hit;
        }
        let needle = self.filter.to_lowercase();
        let call = &self.graph.calls[index];
        let hit = call.label.to_lowercase().contains(&needle)
            || call.prompt.to_lowercase().contains(&needle)
            || call.output.to_lowercase().contains(&needle)
            || call.scope.to_lowercase().contains(&needle)
            || call
                .transcript
                .iter()
                .any(|(_, _, text)| text.to_lowercase().contains(&needle));
        if !call.running() {
            self.filter_cache[index] = Some(hit);
        }
        hit
    }

    /// With a filter: every scope that is, or holds, a match.
    fn matching(&mut self) -> Option<BTreeSet<String>> {
        if self.filter.is_empty() {
            return None;
        }
        let mut hits: BTreeSet<String> = BTreeSet::new();
        for index in 0..self.graph.calls.len() {
            if self.call_matches(index) {
                hits.insert(self.graph.calls[index].scope.clone());
            }
        }
        let needle = self.filter.to_lowercase();
        for scope in self.graph.branches.keys() {
            if scope.to_lowercase().contains(&needle) {
                hits.insert(scope.clone());
            }
        }
        let mut keep = BTreeSet::new();
        for hit in hits {
            let mut scope = Some(hit);
            while let Some(s) = scope {
                scope = run_graph::parent_scope(&s);
                if !keep.insert(s) {
                    break;
                }
            }
        }
        Some(keep)
    }

    fn rebuild(&mut self) {
        let keep = self.matching();
        let mut rows = Vec::new();
        if self.graph.branches.contains_key("root") {
            self.push_branch("root", 0, keep.as_ref(), &mut rows);
        }
        self.rows = rows;
        if let Some(i) = self.rows.iter().position(|r| r.key() == self.focus_key) {
            self.focus = i;
        } else {
            self.focus = self.focus.min(self.rows.len().saturating_sub(1));
        }
        self.focus_key = self.rows.get(self.focus).map(Row::key).unwrap_or_default();
        self.dirty = true;
    }

    fn push_branch(
        &self,
        scope: &str,
        depth: usize,
        keep: Option<&BTreeSet<String>>,
        rows: &mut Vec<Row>,
    ) {
        if keep.is_some_and(|k| !k.contains(scope)) {
            return;
        }
        let Some(branch) = self.graph.branches.get(scope) else {
            return;
        };
        let filtering = keep.is_some();
        let fold = if branch.children.is_empty() {
            Fold::Leaf
        } else if !filtering && self.collapsed.contains(scope) {
            Fold::Closed
        } else {
            Fold::Open
        };
        rows.push(Row {
            depth,
            kind: RowKind::Branch(scope.to_string()),
            fold,
        });
        if fold != Fold::Open {
            return;
        }
        let groups = squares(&branch.children);
        let joined: Vec<bool> = groups
            .iter()
            .map(|(_, kids)| kids.iter().all(|k| self.graph.branches[k].joined.is_some()))
            .collect();
        let joined_count = joined.iter().filter(|j| **j).count();
        let older = if !filtering && joined_count > KEEP_JOINED {
            joined_count - KEEP_JOINED
        } else {
            0
        };
        let history_open = self.opened.contains(&history_key(scope));
        let mut seen = 0;
        for ((square, kids), is_joined) in groups.iter().zip(&joined) {
            if !is_joined {
                for kid in kids {
                    self.push_branch(kid, depth + 1, keep, rows);
                }
                continue;
            }
            seen += 1;
            if seen == 1 && older > 0 {
                let children: Vec<String> = groups
                    .iter()
                    .zip(&joined)
                    .filter(|(_, j)| **j)
                    .take(older)
                    .flat_map(|((_, kids), _)| kids.iter().cloned())
                    .collect();
                rows.push(Row {
                    depth: depth + 1,
                    kind: RowKind::History {
                        parent: scope.to_string(),
                        squares: older,
                        children,
                    },
                    fold: if history_open {
                        Fold::Open
                    } else {
                        Fold::Closed
                    },
                });
            }
            if seen <= older && !history_open {
                continue;
            }
            if keep.is_some_and(|k| !kids.iter().any(|kid| k.contains(kid))) {
                continue;
            }
            let open = filtering || self.opened.contains(&square_key(scope, square));
            let inner = if seen <= older { depth + 2 } else { depth + 1 };
            rows.push(Row {
                depth: inner,
                kind: RowKind::Square {
                    parent: scope.to_string(),
                    square: square.clone(),
                    children: kids.clone(),
                },
                fold: if open { Fold::Open } else { Fold::Closed },
            });
            if open {
                for kid in kids {
                    self.push_branch(kid, inner + 1, keep, rows);
                }
            }
        }
    }

    /// Every call at or below `scope`.
    fn subtree_calls(&self, scope: &str, out: &mut Vec<usize>) {
        if let Some(branch) = self.graph.branches.get(scope) {
            out.extend(&branch.calls);
            for child in &branch.children {
                self.subtree_calls(child, out);
            }
        }
    }

    /// The calls a row stands for: a branch's own, or everything in a folded
    /// square. In firing order.
    fn row_calls(&self, row: &Row) -> Vec<usize> {
        match &row.kind {
            RowKind::Branch(scope) => self
                .graph
                .branches
                .get(scope)
                .map(|b| b.calls.clone())
                .unwrap_or_default(),
            RowKind::Square { children, .. } | RowKind::History { children, .. } => {
                let mut out = Vec::new();
                for child in children {
                    self.subtree_calls(child, &mut out);
                }
                out.sort_unstable();
                out
            }
        }
    }

    /// The focused row's calls, newest first, honouring the filter.
    fn detail_calls(&mut self) -> Vec<usize> {
        let Some(row) = self.rows.get(self.focus).cloned() else {
            return Vec::new();
        };
        let mut calls = self.row_calls(&row);
        calls.reverse();
        if !self.filter.is_empty() {
            calls.retain(|&i| self.call_matches(i));
        }
        calls
    }

    fn set_focus(&mut self, index: usize) {
        if self.rows.is_empty() {
            return;
        }
        let index = index.min(self.rows.len() - 1);
        if index != self.focus {
            self.detail = Detail::List { sel: 0 };
            self.auto = true;
        }
        self.focus = index;
        self.focus_key = self.rows[index].key();
        self.sync_detail();
        self.dirty = true;
    }

    /// The call a branch shows by itself: its newest firing call, otherwise
    /// its latest.
    fn auto_call(&self, scope: &str) -> Option<usize> {
        let branch = self.graph.branches.get(scope)?;
        branch
            .calls
            .iter()
            .rev()
            .find(|&&i| self.graph.calls[i].running())
            .or(branch.calls.last())
            .copied()
    }

    /// The call in the detail pane, if one is.
    pub fn detail_call(&self) -> Option<usize> {
        match self.detail {
            Detail::Call { index, .. } if index < self.graph.calls.len() => Some(index),
            _ => None,
        }
    }

    fn show_call(&mut self, index: usize, tail: bool) {
        if self.detail_call() != Some(index) {
            self.prompt_open = false;
            self.match_cursor = None;
        }
        self.detail = Detail::Call { index, scroll: 0 };
        self.tail = tail;
        self.dirty = true;
    }

    /// A focused branch shows its live call: the one firing now, or the
    /// latest, moving on by itself as the branch fires the next — unless the
    /// reader picked another with `,`/`.`, `e` or `r`.
    fn sync_detail(&mut self) {
        let Some(RowKind::Branch(scope)) = self.rows.get(self.focus).map(|r| r.kind.clone()) else {
            return;
        };
        if !(self.auto || self.detail_call().is_none()) {
            return;
        }
        if let Some(index) = self.auto_call(&scope) {
            self.auto = true;
            if self.detail_call() != Some(index) {
                self.show_call(index, true);
            }
        }
    }

    /// Step through the focused row's calls: `-1` older, `1` newer.
    fn cycle_call(&mut self, delta: isize) {
        let Some(row) = self.rows.get(self.focus).cloned() else {
            return;
        };
        let mut calls = self.row_calls(&row);
        if !self.filter.is_empty() {
            calls.retain(|&i| self.call_matches(i));
        }
        if calls.is_empty() {
            self.say("no calls here");
            return;
        }
        let at = self
            .detail_call()
            .and_then(|i| calls.iter().position(|&c| c == i))
            .unwrap_or(calls.len() - 1);
        let next = (at as isize + delta).clamp(0, calls.len() as isize - 1) as usize;
        let index = calls[next];
        let running = self.graph.calls[index].running();
        self.show_call(index, running);
        self.auto = match &row.kind {
            RowKind::Branch(scope) => self.auto_call(scope) == Some(index),
            _ => false,
        };
        self.say(format!("call {}/{}", next + 1, calls.len()));
    }

    /// `n`/`N`: move to the next/previous search match in the call document.
    fn next_match(&mut self, forward: bool) {
        if self.filter.is_empty() {
            self.say("type / and a word to search the transcript");
            return;
        }
        let Some(index) = self.detail_call() else {
            self.say("open a call to search its transcript");
            return;
        };
        if self.match_rows.is_empty() {
            self.say(format!("no “{}” in this call", self.filter));
            return;
        }
        let here = self.match_cursor.unwrap_or(match self.detail {
            Detail::Call { scroll, .. } if !forward => scroll + 1,
            Detail::Call { scroll, .. } => scroll.saturating_sub(1),
            _ => 0,
        });
        let found = if forward {
            self.match_rows
                .iter()
                .copied()
                .find(|&m| self.match_cursor.map_or(m >= here, |c| m > c))
                .unwrap_or(self.match_rows[0])
        } else {
            self.match_rows
                .iter()
                .rev()
                .copied()
                .find(|&m| m < here)
                .unwrap_or(*self.match_rows.last().unwrap())
        };
        let position = self
            .match_rows
            .iter()
            .position(|&m| m == found)
            .unwrap_or(0);
        self.match_cursor = Some(found);
        self.tail = false;
        self.detail = Detail::Call {
            index,
            scroll: found.saturating_sub(2),
        };
        self.say(format!("match {}/{}", position + 1, self.match_rows.len()));
    }

    /// Scroll keys over the call document. Returns whether `code` was one.
    fn scroll_call(&mut self, code: KeyCode) -> bool {
        let Detail::Call { index, scroll } = self.detail else {
            return false;
        };
        let scroll = if self.tail { self.doc_max } else { scroll };
        let page = self.detail_rows.max(2) - 1;
        let next = match code {
            KeyCode::Up | KeyCode::Char('k') => scroll.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => scroll + 1,
            KeyCode::PageUp => scroll.saturating_sub(page),
            KeyCode::PageDown | KeyCode::Char(' ') => scroll + page,
            KeyCode::Char('g') | KeyCode::Home => 0,
            KeyCode::Char('G') | KeyCode::End => {
                self.tail = true;
                self.dirty = true;
                return true;
            }
            _ => return false,
        };
        // Scrolling up lets go of the tail; reaching the bottom takes it again.
        self.tail = next >= self.doc_max && next >= scroll;
        self.detail = Detail::Call {
            index,
            scroll: next.min(self.doc_max),
        };
        self.dirty = true;
        true
    }

    fn move_focus(&mut self, delta: isize) {
        let next = (self.focus as isize + delta).max(0) as usize;
        self.set_focus(next);
    }

    /// Fold or unfold the focused row; `Some(open)` forces a direction.
    /// Returns whether anything changed.
    fn fold_focused(&mut self, open: Option<bool>) -> bool {
        let Some(row) = self.rows.get(self.focus).cloned() else {
            return false;
        };
        let is_open = match row.fold {
            Fold::Leaf => return false,
            Fold::Open => true,
            Fold::Closed => false,
        };
        let want = open.unwrap_or(!is_open);
        if want == is_open {
            return false;
        }
        match &row.kind {
            RowKind::Branch(scope) => {
                if want {
                    self.collapsed.remove(scope);
                } else {
                    self.collapsed.insert(scope.clone());
                }
            }
            _ => {
                let key = row.key();
                if want {
                    self.opened.insert(key);
                } else {
                    self.opened.remove(&key);
                }
            }
        }
        self.rebuild();
        true
    }

    fn focus_parent(&mut self) {
        let depth = self.rows.get(self.focus).map_or(0, |r| r.depth);
        if let Some(i) = (0..self.focus).rev().find(|&i| self.rows[i].depth < depth) {
            self.set_focus(i);
        }
    }

    /// Unfold whatever hides `scope` and focus its row.
    pub fn reveal(&mut self, scope: &str) {
        let mut child = scope.to_string();
        while let Some(parent) = run_graph::parent_scope(&child) {
            self.collapsed.remove(&parent);
            let square = square_of(&child).to_string();
            if let Some(branch) = self.graph.branches.get(&parent) {
                let groups = squares(&branch.children);
                let joined: Vec<&String> = groups
                    .iter()
                    .filter(|(_, kids)| {
                        kids.iter().all(|k| self.graph.branches[k].joined.is_some())
                    })
                    .map(|(s, _)| s)
                    .collect();
                if let Some(position) = joined.iter().position(|s| **s == square) {
                    self.opened.insert(square_key(&parent, &square));
                    if joined.len() > KEEP_JOINED && position < joined.len() - KEEP_JOINED {
                        self.opened.insert(history_key(&parent));
                    }
                }
            }
            child = parent;
        }
        self.rebuild();
        let key = format!("b:{scope}");
        if let Some(i) = self.rows.iter().position(|r| r.key() == key) {
            self.set_focus(i);
        }
    }

    /// Focus the next call (after the one in the detail pane) that `want`s.
    fn jump(&mut self, want: fn(&Call) -> bool, none: &str) {
        let n = self.graph.calls.len();
        let from = match self.detail {
            Detail::Call { index, .. } => index + 1,
            Detail::List { .. } => 0,
        };
        let mut found = None;
        for i in (from..n).chain(0..from.min(n)) {
            if want(&self.graph.calls[i]) && (self.filter.is_empty() || self.call_matches(i)) {
                found = Some(i);
                break;
            }
        }
        let Some(index) = found else {
            self.say(none.to_string());
            return;
        };
        let scope = self.graph.calls[index].scope.clone();
        self.reveal(&scope);
        self.show_call(index, true);
        self.auto = self.auto_call(&scope) == Some(index);
    }

    fn control(&mut self, action: Control) {
        let Some(pid) = self.graph.pid else {
            self.say("this graph names no process");
            return;
        };
        if !self.alive {
            self.say(format!("pid {pid} is not running"));
            return;
        }
        match run_graph::control(pid, action) {
            Ok(()) => {
                self.paused = action == Control::Pause;
                self.say(match action {
                    Control::Pause => format!("paused pid {pid}"),
                    Control::Resume => format!("resumed pid {pid}"),
                    Control::Stop => format!("stopping pid {pid}"),
                });
                self.last_poll = None;
            }
            Err(error) => self.say(error.to_string()),
        }
    }

    // ── timeline geometry ──────────────────────────────────────────────────

    fn level(&self, cols: usize, now: u64) -> usize {
        self.zoom.unwrap_or_else(|| {
            let span = now.saturating_sub(self.run_start()).max(1);
            LEVELS
                .iter()
                .position(|mpc| mpc * cols.max(1) as u64 >= span)
                .unwrap_or(LEVELS.len() - 1)
        })
    }

    /// (start ms, ms per column) of the visible window.
    fn window(&self, cols: usize, now: u64) -> (u64, u64) {
        let mpc = LEVELS[self.level(cols, now)];
        let width = mpc * cols.max(1) as u64;
        let start = if self.follow {
            let run_start = self.run_start();
            if now.saturating_sub(run_start) < width {
                run_start
            } else {
                now + mpc - width
            }
        } else {
            self.pan_start
        };
        (start, mpc)
    }

    fn zoom_by(&mut self, delta: isize) {
        let now = self.now();
        let cols = self.timeline_cols;
        let (start, _) = self.window(cols, now);
        let level = self.level(cols, now) as isize + delta;
        self.zoom = Some(level.clamp(0, LEVELS.len() as isize - 1) as usize);
        if !self.follow {
            self.pan_start = start;
        }
        self.dirty = true;
    }

    fn pan(&mut self, direction: i64) {
        let now = self.now();
        let cols = self.timeline_cols;
        let (start, mpc) = self.window(cols, now);
        let step = (mpc * cols as u64 / 4).max(mpc);
        let next = if direction < 0 {
            start.saturating_sub(step)
        } else {
            start + step
        };
        self.follow = false;
        self.pan_start = next;
        // Panning past now picks the live edge back up.
        if direction > 0 && next + mpc * cols as u64 > now + mpc {
            self.follow = true;
        }
        self.dirty = true;
    }

    // ── keys ───────────────────────────────────────────────────────────────

    pub fn key(&mut self, code: KeyCode, mods: KeyModifiers) -> Action {
        self.dirty = true;
        let ctrl = mods.contains(KeyModifiers::CONTROL);
        if ctrl && code == KeyCode::Char('c') {
            return Action::Close;
        }
        if self.confirm_stop {
            self.confirm_stop = false;
            if matches!(code, KeyCode::Char('y' | 'Y')) {
                self.control(Control::Stop);
            } else {
                self.say("stop cancelled");
            }
            return Action::Stay;
        }
        if self.help {
            self.help = false;
            return if code == KeyCode::Char('q') {
                Action::Close
            } else {
                Action::Stay
            };
        }
        if self.filtering {
            match code {
                KeyCode::Esc => {
                    self.filtering = false;
                    self.set_filter(String::new());
                }
                KeyCode::Enter => self.filtering = false,
                KeyCode::Backspace => {
                    let mut f = self.filter.clone();
                    f.pop();
                    self.set_filter(f);
                }
                KeyCode::Char('u') if ctrl => self.set_filter(String::new()),
                KeyCode::Char(c) if !ctrl => {
                    let f = format!("{}{c}", self.filter);
                    self.set_filter(f);
                }
                _ => {}
            }
            return Action::Stay;
        }
        let aggregate = !matches!(
            self.rows.get(self.focus).map(|r| &r.kind),
            Some(RowKind::Branch(_)) | None
        );
        match code {
            // Output mode is a zoom, not a place: q and Esc leave it first.
            KeyCode::Char('q' | 'o') | KeyCode::Esc if self.output_mode => {
                self.output_mode = false;
            }
            KeyCode::Char('q') => return Action::Close,
            KeyCode::Esc => {
                if self.detail_call().is_some() && aggregate {
                    self.detail = Detail::List { sel: 0 };
                } else if !self.filter.is_empty() {
                    self.set_filter(String::new());
                } else {
                    return Action::Close;
                }
            }
            KeyCode::Char('?') => self.help = true,
            KeyCode::Char('o') => {
                if self.detail_call().is_none() {
                    let sel = match self.detail {
                        Detail::List { sel } => sel,
                        _ => 0,
                    };
                    if let Some(&index) = self.detail_calls().get(sel) {
                        self.show_call(index, true);
                    }
                }
                if self.detail_call().is_some() {
                    self.output_mode = true;
                } else {
                    self.say("no call to show");
                }
            }
            KeyCode::Char('n') => self.next_match(true),
            KeyCode::Char('N') => self.next_match(false),
            KeyCode::Char(',' | '<') => self.cycle_call(-1),
            KeyCode::Char('.' | '>') => self.cycle_call(1),
            KeyCode::Char('f') if self.detail_call().is_some() && !self.tail => {
                self.tail = true;
                self.say("autoscroll on");
            }
            KeyCode::Char('f') => {
                self.follow = !self.follow;
                if !self.follow {
                    self.pan_start = self.window(self.timeline_cols, self.now()).0;
                }
                self.say(if self.follow {
                    "follow on"
                } else {
                    "follow off"
                });
            }
            KeyCode::Char('/') => {
                self.filtering = true;
            }
            KeyCode::Char('e') => {
                self.jump(|c| c.status == Some(CallStatus::Error), "no failed calls")
            }
            KeyCode::Char('r') => self.jump(Call::running, "nothing is firing"),
            KeyCode::Char('+' | '=') => self.zoom_by(-1),
            KeyCode::Char('-' | '_') => self.zoom_by(1),
            KeyCode::Char('0') => self.zoom = None,
            KeyCode::Char('[') => self.pan(-1),
            KeyCode::Char(']') => self.pan(1),
            KeyCode::Char('p') => {
                let action = if self.paused {
                    Control::Resume
                } else {
                    Control::Pause
                };
                self.control(action);
            }
            KeyCode::Char('s') => {
                if self.alive {
                    self.confirm_stop = true;
                } else {
                    self.say("the run is not running");
                }
            }
            KeyCode::Tab => {
                self.pane = match self.pane {
                    Pane::Tree => Pane::Timeline,
                    Pane::Timeline => Pane::Detail,
                    Pane::Detail => Pane::Tree,
                }
            }
            KeyCode::BackTab => {
                self.pane = match self.pane {
                    Pane::Tree => Pane::Detail,
                    Pane::Timeline => Pane::Tree,
                    Pane::Detail => Pane::Timeline,
                }
            }
            _ if self.output_mode => {
                self.scroll_call(code);
            }
            _ => match self.pane {
                Pane::Tree | Pane::Timeline => self.tree_key(code),
                Pane::Detail => self.detail_key(code),
            },
        }
        Action::Stay
    }

    fn set_filter(&mut self, filter: String) {
        if filter != self.filter {
            self.filter = filter;
            self.filter_cache.clear();
            self.rebuild();
        }
    }

    fn tree_key(&mut self, code: KeyCode) {
        let timeline = self.pane == Pane::Timeline;
        match code {
            KeyCode::Up | KeyCode::Char('k') => self.move_focus(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_focus(1),
            KeyCode::PageUp => self.move_focus(-(self.tree_rows.max(2) as isize - 1)),
            KeyCode::PageDown => self.move_focus(self.tree_rows.max(2) as isize - 1),
            KeyCode::Char('g') | KeyCode::Home => self.set_focus(0),
            KeyCode::Char('G') | KeyCode::End => self.set_focus(usize::MAX),
            KeyCode::Left | KeyCode::Char('h') if timeline => self.pan(-1),
            KeyCode::Right | KeyCode::Char('l') if timeline => self.pan(1),
            KeyCode::Left | KeyCode::Char('h') => {
                if !self.fold_focused(Some(false)) {
                    self.focus_parent();
                }
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if !self.fold_focused(Some(true)) {
                    self.pane = Pane::Detail;
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                let branch = matches!(
                    self.rows.get(self.focus).map(|r| &r.kind),
                    Some(RowKind::Branch(_))
                );
                if !branch && self.fold_focused(None) {
                    return;
                }
                if self.detail_call().is_none() {
                    if let Some(&index) = self.detail_calls().first() {
                        self.show_call(index, true);
                    }
                }
                if self.detail_call().is_some() {
                    self.pane = Pane::Detail;
                } else {
                    self.fold_focused(None);
                }
            }
            _ => {}
        }
    }

    fn detail_key(&mut self, code: KeyCode) {
        match self.detail {
            Detail::List { sel } => {
                let count = self.detail_calls().len();
                let last = count.saturating_sub(1);
                let sel = match code {
                    KeyCode::Up | KeyCode::Char('k') => sel.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => (sel + 1).min(last),
                    KeyCode::PageUp => sel.saturating_sub(self.detail_rows.max(2)),
                    KeyCode::PageDown => (sel + self.detail_rows.max(2)).min(last),
                    KeyCode::Char('g') | KeyCode::Home => 0,
                    KeyCode::Char('G') | KeyCode::End => last,
                    KeyCode::Left | KeyCode::Char('h') => {
                        self.pane = Pane::Tree;
                        sel
                    }
                    KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                        if let Some(&index) = self.detail_calls().get(sel) {
                            self.show_call(index, self.graph.calls[index].running());
                        }
                        return;
                    }
                    _ => sel,
                };
                self.detail = Detail::List { sel };
            }
            Detail::Call { index, .. } => {
                if self.scroll_call(code) {
                    return;
                }
                match code {
                    KeyCode::Enter => self.prompt_open = !self.prompt_open,
                    KeyCode::Left | KeyCode::Char('h') | KeyCode::Backspace => {
                        let branch = matches!(
                            self.rows.get(self.focus).map(|r| &r.kind),
                            Some(RowKind::Branch(_))
                        );
                        if branch {
                            self.pane = Pane::Tree;
                        } else {
                            let sel = self
                                .detail_calls()
                                .iter()
                                .position(|&i| i == index)
                                .unwrap_or(0);
                            self.detail = Detail::List { sel };
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // ── drawing ────────────────────────────────────────────────────────────

    /// Draw the whole view into `area`.
    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        self.dirty = false;
        self.last_draw = Some(Instant::now());
        if self
            .notice
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() > Duration::from_secs(4))
        {
            self.notice = None;
        }
        let ink = ink();
        f.render_widget(Clear, area);
        f.render_widget(
            Block::default().style(Style::new().bg(ink.ground).fg(ink.ink)),
            area,
        );
        if self.output_mode {
            self.render_output(f, area, &ink);
            if self.output_mode {
                self.render_overlays(f, area, &ink);
                return;
            }
        }
        let diag_lines = self.diagnostic_lines();
        let diag_h = if diag_lines.is_empty() || area.height < 16 {
            0
        } else {
            diag_lines.len().min(3) as u16 + 2
        };
        let [header, body, diag, footer] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(3),
            Constraint::Length(diag_h),
            Constraint::Length(1),
        ])
        .areas(area);
        self.render_header(f, header, &ink);
        let tree_w = (body.width * 2 / 5)
            .max(40.min(body.width / 2))
            .clamp(24.min(body.width), 64);
        let [left, right] =
            Layout::horizontal([Constraint::Length(tree_w), Constraint::Min(0)]).areas(body);
        let timeline_h = (self.rows.len() as u16 + 3).clamp(5, (right.height / 2).max(5));
        let [timeline, detail] =
            Layout::vertical([Constraint::Length(timeline_h), Constraint::Min(0)]).areas(right);
        self.render_tree(f, left, &ink);
        self.render_timeline(f, timeline, &ink);
        self.render_detail(f, detail, &ink);
        if diag_h > 0 {
            let block = Block::default()
                .borders(Borders::ALL)
                .border_style(Style::new().fg(ink.rule))
                .title(Span::styled(
                    format!(" DIAGNOSTICS · {} ", diag_lines.len()),
                    Style::new().fg(ink.danger).add_modifier(Modifier::BOLD),
                ));
            let shown: Vec<Line> = diag_lines
                .iter()
                .rev()
                .take(3)
                .rev()
                .map(|l| Line::styled(l.clone(), Style::new().fg(ink.mid)))
                .collect();
            f.render_widget(Paragraph::new(shown).block(block), diag);
        }
        self.render_footer(f, footer, &ink);
        self.render_overlays(f, area, &ink);
    }

    fn render_overlays(&mut self, f: &mut Frame, area: Rect, ink: &Ink) {
        if self.help {
            render_help(f, area, ink);
        }
        if self.confirm_stop {
            let pid = self.graph.pid.unwrap_or_default();
            let w = area.width.min(46);
            let h = 5.min(area.height);
            let popup = Rect::new(
                area.x + (area.width - w) / 2,
                area.y + (area.height - h) / 2,
                w,
                h,
            );
            f.render_widget(Clear, popup);
            f.render_widget(
                Paragraph::new(vec![
                    Line::raw(format!("Stop run pid {pid}?")),
                    Line::raw(""),
                    Line::styled("y stop · any other key cancels", Style::new().fg(ink.faint)),
                ])
                .alignment(Alignment::Center)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(" STOP ")
                        .style(Style::new().bg(ink.ground).fg(ink.danger)),
                ),
                popup,
            );
        }
    }

    fn diagnostic_lines(&self) -> Vec<String> {
        let start = self.run_start();
        let mut lines: Vec<String> = self
            .graph
            .diagnostics
            .iter()
            .map(|(at, text)| format!("+{} {}", clock(at.saturating_sub(start)), first_line(text)))
            .collect();
        if let Some(error) = &self.read_error {
            lines.push(format!("cannot read {}: {error}", self.path().display()));
        }
        lines
    }

    fn render_header(&self, f: &mut Frame, area: Rect, ink: &Ink) {
        let g = &self.graph;
        let program = if g.program.is_empty() {
            self.path().display().to_string()
        } else {
            g.program.clone()
        };
        let mut first = vec![
            Span::styled(
                " RUN GRAPH ",
                Style::new().fg(ink.accent).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                program,
                Style::new().fg(ink.ink).add_modifier(Modifier::BOLD),
            ),
        ];
        let mut facts = Vec::new();
        if let Some(pid) = g.pid {
            facts.push(format!("pid {pid}"));
        }
        if !g.config.is_empty() {
            facts.push(format!("config {}", g.config));
        }
        facts.push(if g.parallel {
            format!("parallel ×{}", g.limit)
        } else {
            "serial".to_string()
        });
        if !g.model.is_empty() {
            facts.push(g.model.clone());
        }
        first.push(Span::styled(
            format!("  {}", facts.join(" · ")),
            Style::new().fg(ink.faint),
        ));
        let state = self.run_state();
        let badge = match state {
            "RUNNING" => ink.accent,
            "PAUSED" => ink.warn,
            "ENDED" => ink.secondary,
            _ => ink.danger,
        };
        let now = self.now();
        let (calls, firing, failed, branches) = g.totals();
        let mut second = vec![
            Span::styled(
                format!(" {state} "),
                Style::new()
                    .fg(ink.ground)
                    .bg(badge)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" {} ", clock(now.saturating_sub(self.run_start()))),
                Style::new().fg(ink.ink),
            ),
            Span::styled(format!(" {calls} calls"), Style::new().fg(ink.mid)),
            Span::styled(" · ", Style::new().fg(ink.rule)),
            Span::styled(
                format!("{firing} firing"),
                Style::new().fg(if firing > 0 { ink.accent } else { ink.mid }),
            ),
            Span::styled(" · ", Style::new().fg(ink.rule)),
            Span::styled(
                format!("{failed} failed"),
                Style::new().fg(if failed > 0 { ink.danger } else { ink.mid }),
            ),
            Span::styled(" · ", Style::new().fg(ink.rule)),
            Span::styled(format!("{branches} branches"), Style::new().fg(ink.mid)),
            Span::styled(" · ", Style::new().fg(ink.rule)),
            Span::styled(
                format!("follow {}", if self.follow { "on" } else { "off" }),
                Style::new().fg(if self.follow {
                    ink.secondary
                } else {
                    ink.faint
                }),
            ),
        ];
        if let Some((_, status, text)) = &g.ended {
            second.push(Span::styled(" · ", Style::new().fg(ink.rule)));
            second.push(Span::styled(
                format!("ended {status} {}", first_line(text)),
                Style::new().fg(ink.faint),
            ));
        }
        if !self.filter.is_empty() {
            second.push(Span::styled(" · ", Style::new().fg(ink.rule)));
            second.push(Span::styled(
                format!("filter “{}”", self.filter),
                Style::new().fg(ink.warn),
            ));
        }
        f.render_widget(
            Paragraph::new(vec![Line::from(first), Line::from(second)]),
            area,
        );
    }

    fn pane_block<'a>(&self, title: String, pane: Pane, ink: &Ink) -> Block<'a> {
        let focused = self.pane == pane;
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(if focused { ink.accent } else { ink.rule }))
            .title(Span::styled(
                title,
                Style::new()
                    .fg(if focused { ink.accent } else { ink.mid })
                    .add_modifier(Modifier::BOLD),
            ))
    }

    /// The glyph and colour a row's state draws with.
    fn glyph(&self, state: BranchState, ink: &Ink) -> (String, Style) {
        match state {
            BranchState::Firing if self.paused => (
                "‖".into(),
                Style::new().fg(ink.warn).add_modifier(Modifier::BOLD),
            ),
            BranchState::Firing => (
                kaos_core::star::at(self.opened_at.elapsed()),
                Style::new().fg(ink.accent).add_modifier(Modifier::BOLD),
            ),
            BranchState::Active => ("●".into(), Style::new().fg(ink.secondary)),
            BranchState::Waiting => ("○".into(), Style::new().fg(ink.faint)),
            BranchState::Joined => ("✓".into(), Style::new().fg(ink.faint)),
        }
    }

    /// (state, label, errors, calls, elapsed ms) of a row.
    fn row_facts(&self, row: &Row, now: u64) -> (BranchState, String, usize, usize, u64) {
        let calls = self.row_calls(row);
        let errors = calls
            .iter()
            .filter(|&&i| self.graph.calls[i].status == Some(CallStatus::Error))
            .count();
        match &row.kind {
            RowKind::Branch(scope) => {
                let branch = &self.graph.branches[scope];
                let elapsed = branch.joined.unwrap_or(now).saturating_sub(branch.opened);
                (
                    self.graph.state(scope),
                    self.branch_label(scope),
                    errors,
                    calls.len(),
                    elapsed,
                )
            }
            RowKind::Square {
                square, children, ..
            } => {
                let opened = children
                    .iter()
                    .filter_map(|c| self.graph.branches.get(c).map(|b| b.opened))
                    .min()
                    .unwrap_or(now);
                let joined = children
                    .iter()
                    .filter_map(|c| self.graph.branches.get(c).and_then(|b| b.joined))
                    .max()
                    .unwrap_or(now);
                let lead = children
                    .first()
                    .and_then(|c| self.graph.branches.get(c))
                    .and_then(|b| b.calls.first())
                    .map(|&i| self.label(&self.graph.calls[i]))
                    .unwrap_or_default();
                let mut label = format!("{square} ×{} joined", children.len());
                if !lead.is_empty() {
                    label.push_str(" · ");
                    label.push_str(&lead);
                }
                (
                    BranchState::Joined,
                    label,
                    errors,
                    calls.len(),
                    joined.saturating_sub(opened),
                )
            }
            RowKind::History {
                squares, children, ..
            } => {
                let span = calls
                    .first()
                    .map(|&i| self.graph.calls[i].started)
                    .zip(
                        calls
                            .iter()
                            .filter_map(|&i| self.graph.calls[i].finished)
                            .max(),
                    )
                    .map_or(0, |(a, b)| b.saturating_sub(a));
                (
                    BranchState::Joined,
                    format!(
                        "⋯ {squares} earlier square{} · {} branches",
                        if *squares == 1 { "" } else { "s" },
                        children.len()
                    ),
                    errors,
                    calls.len(),
                    span,
                )
            }
        }
    }

    fn render_tree(&mut self, f: &mut Frame, area: Rect, ink: &Ink) {
        let block = self.pane_block(
            format!(" BRANCHES · {} ", self.graph.branches.len()),
            Pane::Tree,
            ink,
        );
        let inner = block.inner(area);
        f.render_widget(block, area);
        if inner.height == 0 || inner.width == 0 {
            return;
        }
        let width = inner.width as usize;
        let rows_h = inner.height.saturating_sub(1) as usize;
        self.tree_rows = rows_h;
        if self.focus < self.tree_top {
            self.tree_top = self.focus;
        } else if rows_h > 0 && self.focus >= self.tree_top + rows_h {
            self.tree_top = self.focus + 1 - rows_h;
        }
        self.tree_top = self
            .tree_top
            .min(self.rows.len().saturating_sub(rows_h.max(1)));
        let now = self.now();
        let mut lines = vec![Line::styled(
            fit(
                &format!(
                    "{:<w$}{:>14}",
                    "branch",
                    "calls    time",
                    w = width.saturating_sub(14)
                ),
                width,
            ),
            Style::new().fg(ink.faint),
        )];
        if self.rows.is_empty() {
            lines.push(Line::styled(
                if self.filter.is_empty() {
                    "  waiting for the run to write its graph…".to_string()
                } else {
                    format!("  no branch matches “{}”", self.filter)
                },
                Style::new().fg(ink.faint),
            ));
        }
        for (i, row) in self
            .rows
            .iter()
            .enumerate()
            .skip(self.tree_top)
            .take(rows_h)
        {
            lines.push(self.tree_line(row, i == self.focus, width, now, ink));
        }
        f.render_widget(Paragraph::new(lines), inner);
    }

    fn tree_line(
        &self,
        row: &Row,
        focused: bool,
        width: usize,
        now: u64,
        ink: &Ink,
    ) -> Line<'static> {
        let (state, label, errors, calls, elapsed) = self.row_facts(row, now);
        let (glyph, glyph_style) = self.glyph(state, ink);
        let indent = "  ".repeat(row.depth.min(10));
        let fold = match row.fold {
            Fold::Leaf => " ",
            Fold::Open => "▾",
            Fold::Closed => "▸",
        };
        let right = format!(" {calls:>4}c {:>6}", clock(elapsed));
        let err = if errors > 0 {
            format!(" ✗{errors}")
        } else {
            String::new()
        };
        let lead = format!("{indent}{fold} ");
        let used = Span::raw(&lead).width() + Span::raw(&glyph).width() + 1;
        let room = width.saturating_sub(used + right.chars().count() + err.chars().count());
        let label = fit(&label, room);
        let pad = room.saturating_sub(Span::raw(&label).width());
        let dim = state == BranchState::Joined;
        let mut label_style = Style::new().fg(if dim { ink.faint } else { ink.ink });
        if matches!(row.kind, RowKind::History { .. }) {
            label_style = label_style.add_modifier(Modifier::ITALIC);
        }
        let mut spans = vec![
            Span::styled(lead, Style::new().fg(ink.rule)),
            Span::styled(glyph, glyph_style),
            Span::raw(" "),
            Span::styled(label, label_style),
            Span::raw(" ".repeat(pad)),
            Span::styled(
                err,
                Style::new().fg(ink.danger).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                right,
                Style::new().fg(if dim { ink.rule } else { ink.faint }),
            ),
        ];
        if focused {
            let bg = if self.pane == Pane::Detail {
                ink.ground
            } else {
                ink.fill
            };
            for span in &mut spans {
                span.style = span.style.bg(bg);
            }
            if self.pane != Pane::Detail {
                spans[3].style = spans[3].style.add_modifier(Modifier::BOLD).fg(ink.ink);
            } else {
                spans[3].style = spans[3].style.add_modifier(Modifier::UNDERLINED);
            }
        }
        Line::from(spans)
    }

    fn render_timeline(&mut self, f: &mut Frame, area: Rect, ink: &Ink) {
        let now = self.now();
        let cols_guess = area.width.saturating_sub(4) as usize;
        let level = self.level(cols_guess.max(1), now);
        let title = format!(
            " TIMELINE · {}/col{}{} ",
            duration(LEVELS[level]),
            if self.zoom.is_none() { " fit" } else { "" },
            if self.follow { " · follow" } else { "" },
        );
        let block = self.pane_block(title, Pane::Timeline, ink);
        let inner = block.inner(area);
        f.render_widget(block, area);
        if inner.width < 4 || inner.height < 2 {
            return;
        }
        let cols = inner.width as usize - 2;
        self.timeline_cols = cols;
        let (start, mpc) = self.window(cols, now);
        let run_start = self.run_start();
        let col_of = |t: u64| -> i64 { (t as i64 - start as i64).div_euclid(mpc as i64) };
        let now_col = col_of(now);
        // The axis.
        let tick = TICKS
            .iter()
            .copied()
            .find(|t| t / mpc >= 10)
            .unwrap_or(*TICKS.last().unwrap());
        let mut axis: Vec<(char, Style)> = vec![(' ', Style::new().fg(ink.faint)); cols];
        let first = run_start + (start.saturating_sub(run_start)).div_ceil(tick) * tick;
        let mut t = first;
        let mut free_from = 0usize;
        while t < start + mpc * cols as u64 {
            let col = col_of(t);
            if col >= 0 && (col as usize) >= free_from {
                let label = format!("╵{}", clock(t.saturating_sub(run_start)));
                let chars: Vec<char> = label.chars().collect();
                let c = col as usize;
                if c + chars.len() <= cols {
                    for (k, ch) in chars.iter().enumerate() {
                        axis[c + k] = (*ch, Style::new().fg(ink.faint));
                    }
                    free_from = c + chars.len() + 1;
                }
            }
            t += tick;
        }
        if (0..cols as i64).contains(&now_col) && axis[now_col as usize].0 == ' ' {
            axis[now_col as usize] = (
                '▾',
                Style::new().fg(ink.accent).add_modifier(Modifier::BOLD),
            );
        }
        let mut lines = vec![Line::from(
            std::iter::once(Span::raw("  "))
                .chain(
                    axis.into_iter()
                        .map(|(c, s)| Span::styled(c.to_string(), s)),
                )
                .collect::<Vec<_>>(),
        )];
        // Rows: the tree's window, scrolled further only to keep focus visible.
        let rows_h = inner.height as usize - 1;
        let mut top = self.tree_top;
        if self.focus >= top + rows_h {
            top = self.focus + 1 - rows_h;
        }
        for (i, row) in self.rows.iter().enumerate().skip(top).take(rows_h) {
            let focused = i == self.focus;
            let (state, ..) = self.row_facts(row, now);
            let (glyph, glyph_style) = self.glyph(state, ink);
            let mut cells: Vec<(u8, bool)> = vec![(0, false); cols];
            for index in self.row_calls(row) {
                let call = &self.graph.calls[index];
                let c0 = col_of(call.started);
                let c1 = col_of(call.finished.unwrap_or(now)).max(c0);
                if c1 < 0 || c0 >= cols as i64 {
                    continue;
                }
                let rank = match call.status {
                    Some(CallStatus::Ok) => 1,
                    Some(CallStatus::Empty) => 2,
                    None => 3,
                    Some(CallStatus::Error) => 4,
                };
                for c in c0.max(0)..=c1.min(cols as i64 - 1) {
                    let cell = &mut cells[c as usize];
                    if rank >= cell.0 {
                        // Mark where a call starts only when it is long
                        // enough for the mark to read as a boundary.
                        *cell = (rank, c == c0 && c0 > 0 && c1 - c0 >= 2);
                    }
                }
            }
            let bg = if focused { ink.fill } else { ink.ground };
            let mut spans = vec![
                Span::styled(glyph, glyph_style.bg(bg)),
                Span::styled(" ", Style::new().bg(bg)),
            ];
            let aggregate = !matches!(row.kind, RowKind::Branch(_));
            for (c, (rank, starts)) in cells.into_iter().enumerate() {
                let (ch, color) = match rank {
                    0 if c as i64 == now_col => ('│', ink.accent),
                    0 => (' ', ink.rule),
                    r => {
                        let color = match r {
                            1 => ink.secondary,
                            2 => ink.warn,
                            3 => ink.accent,
                            _ => ink.danger,
                        };
                        let ch = if aggregate {
                            '─'
                        } else if starts {
                            '╺'
                        } else {
                            '━'
                        };
                        (ch, color)
                    }
                };
                let mut style = Style::new().fg(color).bg(bg);
                if rank == 3 {
                    style = style.add_modifier(Modifier::BOLD);
                }
                spans.push(Span::styled(ch.to_string(), style));
            }
            lines.push(Line::from(spans));
        }
        f.render_widget(Paragraph::new(lines), inner);
    }

    fn render_detail(&mut self, f: &mut Frame, area: Rect, ink: &Ink) {
        let now = self.now();
        let start = self.run_start();
        match self.detail {
            Detail::Call { index, .. } if index < self.graph.calls.len() => {
                let call = self.graph.calls[index].clone();
                let block = self.pane_block(
                    format!(
                        " CALL · {} #{}{} · , . calls · o full · {} ",
                        call.scope,
                        call.call,
                        self.call_position(index),
                        if self.tail {
                            "↓ live"
                        } else {
                            "scrolled · f live"
                        }
                    ),
                    Pane::Detail,
                    ink,
                );
                let inner = block.inner(area);
                f.render_widget(block, area);
                let doc = self.call_doc(&call, true, now, start, ink);
                self.render_doc(f, inner, doc, ink);
            }
            _ => {
                let calls = self.detail_calls();
                let sel = match self.detail {
                    Detail::List { sel } => sel.min(calls.len().saturating_sub(1)),
                    _ => 0,
                };
                self.detail = Detail::List { sel };
                let row = self.rows.get(self.focus).cloned();
                let block = self.pane_block(
                    format!(" CALLS · {} · Enter open ", calls.len()),
                    Pane::Detail,
                    ink,
                );
                let inner = block.inner(area);
                f.render_widget(block, area);
                if inner.height == 0 {
                    return;
                }
                let width = inner.width as usize;
                let mut lines = Vec::new();
                if let Some(row) = &row {
                    let (state, label, errors, count, elapsed) = self.row_facts(row, now);
                    let (glyph, glyph_style) = self.glyph(state, ink);
                    let scope = match &row.kind {
                        RowKind::Branch(scope) => scope.clone(),
                        RowKind::Square { parent, square, .. } => format!("{parent} ▸ {square}"),
                        RowKind::History { parent, .. } => format!("{parent} ▸ history"),
                    };
                    lines.push(Line::from(vec![
                        Span::styled(glyph, glyph_style),
                        Span::raw(" "),
                        Span::styled(
                            state_word(state),
                            Style::new()
                                .fg(match state {
                                    BranchState::Firing => ink.accent,
                                    BranchState::Active => ink.secondary,
                                    _ => ink.faint,
                                })
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            fit(
                                &format!(
                                    "  {scope} · {count} calls · {}{}",
                                    clock(elapsed),
                                    if errors > 0 {
                                        format!(" · {errors} failed")
                                    } else {
                                        String::new()
                                    }
                                ),
                                width.saturating_sub(10),
                            ),
                            Style::new().fg(ink.mid),
                        ),
                    ]));
                    let label = match &row.kind {
                        RowKind::Branch(_) => label
                            .split_once(" · ")
                            .map_or(label.as_str(), |(_, l)| l)
                            .to_string(),
                        _ => label,
                    };
                    lines.push(Line::styled(fit(&label, width), Style::new().fg(ink.faint)));
                }
                let rows_h = (inner.height as usize).saturating_sub(lines.len()).max(1);
                self.detail_rows = rows_h;
                let top = sel.saturating_sub(rows_h.saturating_sub(1));
                if calls.is_empty() {
                    lines.push(Line::styled(
                        if self.filter.is_empty() {
                            "no calls yet"
                        } else {
                            "no matching calls"
                        },
                        Style::new().fg(ink.faint),
                    ));
                }
                for (k, &index) in calls.iter().enumerate().skip(top).take(rows_h) {
                    let call = &self.graph.calls[index];
                    let selected = k == sel;
                    let color = status_color(ink, call.status);
                    let glyph = if call.running() {
                        kaos_core::star::at(self.opened_at.elapsed())
                    } else {
                        match call.status {
                            Some(CallStatus::Error) => "✗".into(),
                            Some(CallStatus::Empty) => "∅".into(),
                            _ => "·".into(),
                        }
                    };
                    let head = format!(
                        "{glyph} {:<6} {:>7} #{:<3} ",
                        status_word(call),
                        duration(call.millis(now)),
                        call.call
                    );
                    let mut what = self.label(call);
                    if matches!(
                        row.as_ref().map(|r| &r.kind),
                        Some(RowKind::Square { .. } | RowKind::History { .. })
                    ) {
                        what = format!("{} · {what}", call.scope);
                    }
                    if let Some((_, _, line)) = call.transcript.last().filter(|_| call.running()) {
                        what = format!("{what} — {}", clean(first_line(line)));
                    }
                    let room = width.saturating_sub(Span::raw(&head).width());
                    let bg = if selected && self.pane == Pane::Detail {
                        ink.fill
                    } else {
                        ink.ground
                    };
                    let mut label_style = Style::new().fg(ink.ink).bg(bg);
                    if selected {
                        label_style = label_style.add_modifier(Modifier::BOLD);
                    }
                    lines.push(Line::from(vec![
                        Span::styled(head, Style::new().fg(color).bg(bg)),
                        Span::styled(fit(&what, room), label_style),
                    ]));
                }
                f.render_widget(Paragraph::new(lines), inner);
            }
        }
    }

    /// ` · 3/7` — where the detail call sits among the focused row's calls.
    fn call_position(&self, index: usize) -> String {
        let Some(row) = self.rows.get(self.focus) else {
            return String::new();
        };
        let calls = self.row_calls(row);
        match calls.iter().position(|&i| i == index) {
            Some(at) => format!(" · {}/{}", at + 1, calls.len()),
            None => String::new(),
        }
    }

    /// A call as a document: header and prompt (when `with_prompt`), then
    /// everything it printed — narration and output, with offsets — then its
    /// answer or error.
    fn call_doc(
        &self,
        call: &Call,
        with_prompt: bool,
        now: u64,
        start: u64,
        ink: &Ink,
    ) -> Vec<DocLine> {
        let mut doc = Vec::new();
        let heading = |text: String| {
            DocLine::plain(text, Style::new().fg(ink.mid).add_modifier(Modifier::BOLD))
        };
        if with_prompt {
            doc.push(DocLine::plain(
                self.label(call),
                Style::new().fg(ink.ink).add_modifier(Modifier::BOLD),
            ));
            doc.push(DocLine {
                gutter: status_word(call).to_string(),
                gutter_style: Style::new()
                    .fg(status_color(ink, call.status))
                    .add_modifier(Modifier::BOLD),
                text: format!(
                    " {} · call {} · seq {} · {} · at +{}{}",
                    call.scope,
                    call.call,
                    call.seq,
                    duration(call.millis(now)),
                    clock(call.started.saturating_sub(start)),
                    if call.replay { " · replayed" } else { "" }
                ),
                style: Style::new().fg(ink.faint),
            });
            doc.push(DocLine::plain(String::new(), Style::new()));
            let prompt: Vec<&str> = call.prompt.lines().collect();
            let shown = if self.prompt_open {
                prompt.len()
            } else {
                prompt.len().min(PROMPT_LINES)
            };
            doc.push(heading(format!(
                "PROMPT · {} lines{}",
                prompt.len(),
                if prompt.len() > PROMPT_LINES {
                    if self.prompt_open {
                        " · Enter folds"
                    } else {
                        " · Enter expands"
                    }
                } else {
                    ""
                }
            )));
            for line in &prompt[..shown] {
                doc.push(DocLine::plain(clean(line), Style::new().fg(ink.faint)));
            }
            if shown < prompt.len() {
                doc.push(DocLine::plain(
                    format!("… {} more lines", prompt.len() - shown),
                    Style::new().fg(ink.rule),
                ));
            }
            doc.push(DocLine::plain(String::new(), Style::new()));
        }
        doc.push(heading(format!("OUTPUT · {} lines", call.transcript.len())));
        let narration = Style::new()
            .fg(ink.secondary)
            .add_modifier(Modifier::ITALIC);
        let output = Style::new().fg(ink.ink);
        let mut last_gutter = String::new();
        for (at, narrated, text) in transcript(call) {
            let offset = format!("+{}", duration(at.saturating_sub(call.started)));
            for (k, line) in text.split('\n').enumerate() {
                let gutter = if k == 0 && offset != last_gutter {
                    last_gutter = offset.clone();
                    format!("{offset:>7} ")
                } else {
                    " ".repeat(8)
                };
                let (mark, style) = if narrated {
                    ("▸ ", narration)
                } else {
                    ("  ", output)
                };
                doc.push(DocLine {
                    gutter,
                    gutter_style: Style::new().fg(ink.rule),
                    text: format!("{}{}", if k == 0 { mark } else { "  " }, clean(line)),
                    style,
                });
            }
        }
        doc.push(DocLine::plain(String::new(), Style::new()));
        let (title, style) = match call.status {
            None => (
                format!(
                    "{} FIRING · {}",
                    kaos_core::star::at(self.opened_at.elapsed()),
                    duration(call.millis(now))
                ),
                Style::new().fg(ink.accent),
            ),
            Some(CallStatus::Ok) => ("ANSWER".to_string(), Style::new().fg(ink.ink)),
            Some(CallStatus::Empty) => ("EMPTY ANSWER".to_string(), Style::new().fg(ink.warn)),
            Some(CallStatus::Error) => ("ERROR".to_string(), Style::new().fg(ink.danger)),
        };
        doc.push(DocLine::plain(title, style.add_modifier(Modifier::BOLD)));
        for line in call.output.lines() {
            doc.push(DocLine::plain(clean(line), style));
        }
        doc
    }

    /// Wrap, highlight and draw a call document into `area`, honouring the
    /// tail and the scroll, and remember where the search matches fell.
    fn render_doc(&mut self, f: &mut Frame, area: Rect, doc: Vec<DocLine>, ink: &Ink) {
        let Detail::Call { index, scroll } = self.detail else {
            return;
        };
        let height = area.height as usize;
        let (rows, matches) = layout_doc(
            &doc,
            area.width as usize,
            &self.filter,
            self.match_cursor,
            ink,
        );
        self.match_rows = matches;
        self.doc_max = rows.len().saturating_sub(height);
        let scroll = if self.tail {
            self.doc_max
        } else {
            scroll.min(self.doc_max)
        };
        self.detail = Detail::Call { index, scroll };
        self.detail_rows = height;
        let shown: Vec<Line> = rows.into_iter().skip(scroll).take(height).collect();
        f.render_widget(Paragraph::new(shown), area);
    }

    /// `o`: the focused call's output, using the whole screen.
    fn render_output(&mut self, f: &mut Frame, area: Rect, ink: &Ink) {
        let Some(index) = self.detail_call() else {
            self.output_mode = false;
            return;
        };
        let now = self.now();
        let call = self.graph.calls[index].clone();
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(area);
        let first = Line::from(vec![
            Span::styled(
                " OUTPUT ",
                Style::new().fg(ink.accent).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    "{} #{}{} ",
                    call.scope,
                    call.call,
                    self.call_position(index)
                ),
                Style::new().fg(ink.ink).add_modifier(Modifier::BOLD),
            ),
            Span::styled(self.label(&call), Style::new().fg(ink.mid)),
        ]);
        let second = Line::from(vec![
            Span::styled(
                format!(" {} ", status_word(&call)),
                Style::new()
                    .fg(ink.ground)
                    .bg(status_color(ink, call.status))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    " {} · {} lines · {}{}",
                    duration(call.millis(now)),
                    call.transcript.len(),
                    if self.tail {
                        "↓ live"
                    } else {
                        "scrolled · f or End resumes"
                    },
                    if self.filter.is_empty() {
                        String::new()
                    } else {
                        format!(" · “{}” {} rows · n N", self.filter, self.match_rows.len())
                    }
                ),
                Style::new().fg(ink.faint),
            ),
            Span::styled(
                format!(" · run {}", self.run_state()),
                Style::new().fg(ink.faint),
            ),
        ]);
        f.render_widget(Paragraph::new(vec![first, second]), header);
        let doc = self.call_doc(&call, false, now, self.run_start(), ink);
        self.render_doc(f, body, doc, ink);
        self.render_footer(f, footer, ink);
    }

    fn render_footer(&self, f: &mut Frame, area: Rect, ink: &Ink) {
        let line = if self.filtering {
            Line::from(vec![
                Span::styled(
                    " / ",
                    Style::new().fg(ink.accent).add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!("{}▏", self.filter), Style::new().fg(ink.ink)),
                Span::styled("  Enter keep · Esc clear", Style::new().fg(ink.faint)),
            ])
        } else if let Some((_, notice)) = &self.notice {
            Line::styled(format!(" {notice}"), Style::new().fg(ink.secondary))
        } else {
            let hints = if self.output_mode {
                "o/Esc back · ↑↓ PgUp PgDn scroll · End/f live · , . calls · / search · n N match · e r jump · p pause · s stop"
            } else {
                "↑↓ move · ←→ fold · Tab pane · Enter open · , . calls · o output · f follow · / filter · n N match · e error · r firing · +- zoom · [] pan · p pause · s stop · ? help · q close"
            };
            Line::styled(
                fit(&format!(" {hints}"), area.width as usize),
                Style::new().fg(ink.faint),
            )
        };
        f.render_widget(Paragraph::new(line), area);
    }

    // ── plain text ─────────────────────────────────────────────────────────

    /// A compact plain-text picture of the run: header, tree with states,
    /// firing calls, recent failures, diagnostics.
    pub fn snapshot(&self) -> String {
        use std::fmt::Write as _;
        let g = &self.graph;
        let now = self.now();
        let mut out = String::new();
        let (calls, firing, failed, branches) = g.totals();
        let _ = writeln!(out, "graph     {}", self.path().display());
        let mut facts = vec![if g.program.is_empty() {
            "(no run line yet)".to_string()
        } else {
            g.program.clone()
        }];
        if let Some(pid) = g.pid {
            facts.push(format!("pid {pid}"));
        }
        facts.push(self.run_state().to_string());
        facts.push(clock(now.saturating_sub(self.run_start())));
        if !g.model.is_empty() {
            facts.push(g.model.clone());
        }
        facts.push(if g.parallel {
            format!("parallel ×{}", g.limit)
        } else {
            "serial".into()
        });
        let _ = writeln!(out, "run       {}", facts.join(" · "));
        let _ = writeln!(
            out,
            "totals    {calls} calls · {firing} firing · {failed} failed · {branches} branches"
        );
        if let Some((_, status, text)) = &g.ended {
            let _ = writeln!(out, "ended     {status} {}", first_line(text));
        }
        let _ = writeln!(out, "\ntree");
        for row in &self.rows {
            let (state, label, errors, count, elapsed) = self.row_facts(row, now);
            let glyph = match state {
                BranchState::Firing => "◆",
                BranchState::Active => "●",
                BranchState::Waiting => "○",
                BranchState::Joined => "✓",
            };
            let fold = match row.fold {
                Fold::Closed => "▸ ",
                _ => "",
            };
            let err = if errors > 0 {
                format!(" · ERROR ×{errors}")
            } else {
                String::new()
            };
            let _ = writeln!(
                out,
                "  {}{glyph} {fold}{} [{} · {count} calls · {}{err}]",
                "  ".repeat(row.depth),
                fit(&label, 80),
                state_word(state),
                clock(elapsed),
            );
        }
        let running: Vec<&Call> = g.running().collect();
        if !running.is_empty() {
            let _ = writeln!(out, "\nfiring ({})", running.len());
            for call in running {
                let _ = writeln!(
                    out,
                    "  {} #{} · {} · {}",
                    call.scope,
                    call.call,
                    duration(call.millis(now)),
                    fit(&self.label(call), 80)
                );
                if let Some((_, _, line)) = call.transcript.last() {
                    let _ = writeln!(
                        out,
                        "      last line: {}",
                        fit(&clean(first_line(line)), 100)
                    );
                } else if let Some((_, step)) = call.steps.last() {
                    let _ = writeln!(out, "      last step: {}", fit(first_line(step), 100));
                }
            }
        }
        let errors: Vec<&Call> = g
            .calls
            .iter()
            .filter(|c| c.status == Some(CallStatus::Error))
            .collect();
        if !errors.is_empty() {
            let _ = writeln!(
                out,
                "\nerrors ({}, last {})",
                errors.len(),
                errors.len().min(5)
            );
            for call in errors.iter().rev().take(5).rev() {
                let _ = writeln!(
                    out,
                    "  {} #{} · ERROR · {}",
                    call.scope,
                    call.call,
                    fit(&self.label(call), 80)
                );
                let _ = writeln!(out, "      {}", fit(first_line(&call.output), 110));
            }
        }
        let diags = self.diagnostic_lines();
        if !diags.is_empty() {
            let _ = writeln!(out, "\ndiagnostics");
            for line in diags.iter().rev().take(5).rev() {
                let _ = writeln!(out, "  {line}");
            }
        }
        out
    }
}

fn render_help(f: &mut Frame, area: Rect, ink: &Ink) {
    let keys: &[(&str, &str)] = &[
        ("↑↓ j k", "move focus (calls / scroll in the detail pane)"),
        ("← h", "fold the row, or go to its parent"),
        ("→ l", "unfold the row, or go to the detail pane"),
        ("Tab ⇧Tab", "cycle panes: branches · timeline · detail"),
        (
            "Enter",
            "go to the call · open the selected call · expand the prompt",
        ),
        (", .", "older / newer call of the focused node"),
        ("o", "full-screen output of the call (live)"),
        ("g G", "top / bottom"),
        (
            "f End",
            "resume the live tail of a call scrolled up · f: timeline follow",
        ),
        ("/", "filter labels, prompts and output (Esc clears)"),
        ("n N", "next / previous match of the filter in the call"),
        ("e  r", "jump to the next failed / firing call"),
        ("+ -  0", "zoom the timeline in / out / fit the run"),
        ("[ ]", "pan the timeline (← → too, in the timeline pane)"),
        ("p", "pause / resume the run process"),
        ("s", "stop the run (asks first)"),
        (
            "q Esc",
            "close (Esc first leaves a call, then clears a filter)",
        ),
    ];
    let w = area.width.min(74);
    let h = (keys.len() as u16 + 4).min(area.height);
    let popup = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    let mut lines = vec![Line::styled(
        "Glyphs: ↑↗→ firing · ● active · ○ waiting · ✓ joined · ✗N failed calls",
        Style::new().fg(ink.faint),
    )];
    lines.push(Line::raw(""));
    for (key, what) in keys {
        lines.push(Line::from(vec![
            Span::styled(
                format!("{key:>9}  "),
                Style::new().fg(ink.accent).add_modifier(Modifier::BOLD),
            ),
            Span::styled(*what, Style::new().fg(ink.ink)),
        ]));
    }
    f.render_widget(Clear, popup);
    f.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: false }).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::new().fg(ink.accent))
                .title(Span::styled(
                    " WATCHING A RUN · any key closes ",
                    Style::new().fg(ink.accent).add_modifier(Modifier::BOLD),
                ))
                .style(Style::new().bg(ink.ground)),
        ),
        popup,
    );
}

/// `kaos rebis watch [spec]`: the view, full-screen, until q.
pub fn watch(spec: &str) -> std::io::Result<()> {
    use crossterm::event::{self, Event, KeyEventKind};
    let mut view = RunGraphView::locate(spec).map_err(std::io::Error::other)?;
    let mut terminal = ratatui::init();
    let result = (|| -> std::io::Result<()> {
        loop {
            view.tick();
            if view.needs_draw() {
                terminal.draw(|f| view.render(f, f.area()))?;
            }
            if event::poll(Duration::from_millis(80))? {
                match event::read()? {
                    Event::Key(key) if key.kind != KeyEventKind::Release => {
                        if view.key(key.code, key.modifiers) == Action::Close {
                            return Ok(());
                        }
                    }
                    Event::Resize(..) => view.dirty = true,
                    _ => {}
                }
            }
        }
    })();
    ratatui::restore();
    result
}

/// `kaos rebis watch --once [spec]`: the snapshot, or why there is none.
pub fn snapshot(spec: &str) -> Result<String, String> {
    let view = RunGraphView::locate(spec)?;
    Ok(view.snapshot())
}

/// Find `SCOPE:CALL` (`s0:b1:0`, `root:2`) in a graph: the latest call with
/// that scope and index.
pub fn find_call(graph: &RunGraph, spec: &str) -> Result<Option<usize>, String> {
    let (scope, call) = spec
        .trim()
        .rsplit_once(':')
        .ok_or_else(|| format!("`{spec}`: expected SCOPE:CALL, such as s0:b1:0 or root:0"))?;
    let call: usize = call
        .parse()
        .map_err(|_| format!("`{call}` is not a call number (expected SCOPE:CALL)"))?;
    Ok(graph
        .calls
        .iter()
        .rposition(|c| c.scope == scope && c.call == call))
}

/// `kaos rebis watch --call SCOPE:CALL` prints one call in full: prompt,
/// transcript, answer. With `follow`, waits for the call if it has not fired
/// yet and prints its transcript as it grows until it finishes (or the run
/// stops).
pub fn print_call(
    spec: &str,
    call_spec: &str,
    follow: bool,
    out: &mut dyn std::io::Write,
) -> Result<(), String> {
    // A reader that hung up (`| head`) has read all it wanted.
    match write_call(spec, call_spec, follow, out) {
        Err(error) if error == BROKEN_PIPE => Ok(()),
        other => other,
    }
}

const BROKEN_PIPE: &str = "\0broken pipe";

fn write_call(
    spec: &str,
    call_spec: &str,
    follow: bool,
    out: &mut dyn std::io::Write,
) -> Result<(), String> {
    let io = |e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::BrokenPipe {
            BROKEN_PIPE.to_string()
        } else {
            e.to_string()
        }
    };
    let mut view = RunGraphView::locate(spec)?;
    let wait = |view: &mut RunGraphView| {
        std::thread::sleep(POLL);
        view.last_poll = None;
        view.tick();
    };
    let index = loop {
        if let Some(index) = find_call(&view.graph, call_spec)? {
            break index;
        }
        if !follow || !view.alive {
            return Err(format!(
                "no call {call_spec} in {}{}",
                view.path().display(),
                if follow {
                    " (and the run is not running)"
                } else {
                    ""
                }
            ));
        }
        wait(&mut view);
    };
    let start = view.run_start();
    {
        let call = &view.graph.calls[index];
        writeln!(
            out,
            "call      {} #{} · seq {} · at +{} · {}",
            call.scope,
            call.call,
            call.seq,
            clock(call.started.saturating_sub(start)),
            view.label(call)
        )
        .map_err(io)?;
        writeln!(out, "prompt").map_err(io)?;
        for line in call.prompt.lines() {
            writeln!(out, "  {}", clean(line)).map_err(io)?;
        }
        writeln!(out, "output").map_err(io)?;
    }
    let mut printed = 0;
    loop {
        let call = &view.graph.calls[index];
        for line in plain_transcript(call, printed) {
            writeln!(out, "{line}").map_err(io)?;
        }
        printed = transcript(call).len();
        if !call.running() {
            let now = view.now();
            writeln!(
                out,
                "{} · {}",
                status_word(call),
                duration(call.millis(now))
            )
            .map_err(io)?;
            for line in call.output.lines() {
                writeln!(out, "  {}", clean(line)).map_err(io)?;
            }
            break;
        }
        if !follow {
            writeln!(out, "FIRING · still running (--follow tails it)").map_err(io)?;
            break;
        }
        if !view.alive {
            writeln!(out, "the run is no longer running; the call never finished").map_err(io)?;
            break;
        }
        out.flush().map_err(io)?;
        wait(&mut view);
    }
    out.flush().map_err(io)
}

/// The graph a run announced on its stream, if `line` is that announcement.
pub fn announced(line: &str) -> Option<PathBuf> {
    line.trim()
        .strip_prefix(run_graph::ANNOUNCE)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaos_core::run_graph::{Event, Writer};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    const T0: u64 = 1_700_000_000_000;

    fn fixture(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "kaos-graph-view-{name}-{}-{}",
            std::process::id(),
            run_graph::now_ms()
        ));
        let path = dir.join("run.graph");
        Writer::create(&path).unwrap();
        // Writer stamps the wall clock; a fixture needs fixed times, so
        // encode the lines directly with the shared encoder.
        let pre = "You are working in the research repository. ";
        let events: Vec<(u64, Event)> = vec![
            (
                0,
                Event::Run {
                    pid: 0,
                    program: "rebis/main.rebis".into(),
                    config: "rebis/config.rebis".into(),
                    parallel: true,
                    limit: 64,
                    model: "sim:model".into(),
                },
            ),
            (
                0,
                Event::Call {
                    scope: "root".into(),
                    call: 0,
                    seq: 1,
                    replay: false,
                    prompt: format!("{pre}Prepare the run"),
                },
            ),
            (
                1_000,
                Event::Done {
                    scope: "root".into(),
                    call: 0,
                    status: CallStatus::Ok,
                    ms: 1000,
                    text: "prepared".into(),
                },
            ),
            (
                1_000,
                Event::Square {
                    parent: "root".into(),
                    children: vec!["s1:b0".into(), "s1:b1".into(), "s1:b2".into()],
                },
            ),
            (
                1_100,
                Event::Call {
                    scope: "s1:b0".into(),
                    call: 0,
                    seq: 2,
                    replay: false,
                    prompt: format!("{pre}Scout the kalshi market\nline two\nline three"),
                },
            ),
            (
                1_200,
                Event::Call {
                    scope: "s1:b1".into(),
                    call: 0,
                    seq: 3,
                    replay: false,
                    prompt: format!("{pre}Audit the fee schedule"),
                },
            ),
            (
                1_300,
                Event::Step {
                    scope: "s1:b1".into(),
                    call: 0,
                    text: "◇ read rebis/log/markets.tsv".into(),
                },
            ),
            (
                4_000,
                Event::Done {
                    scope: "s1:b1".into(),
                    call: 0,
                    status: CallStatus::Error,
                    ms: 2800,
                    text: "model failed · timeout after 600s".into(),
                },
            ),
            (
                4_100,
                Event::Square {
                    parent: "s1:b2".into(),
                    children: vec!["s1:b2/s2:b0".into(), "s1:b2/s2:b1".into()],
                },
            ),
            (
                4_200,
                Event::Call {
                    scope: "s1:b2/s2:b0".into(),
                    call: 0,
                    seq: 4,
                    replay: false,
                    prompt: format!("{pre}Lens one proposes a hypothesis"),
                },
            ),
            (
                4_300,
                Event::Call {
                    scope: "s1:b2/s2:b1".into(),
                    call: 0,
                    seq: 5,
                    replay: false,
                    prompt: format!("{pre}Lens two proposes a hypothesis"),
                },
            ),
            (
                5_000,
                Event::Done {
                    scope: "s1:b2/s2:b0".into(),
                    call: 0,
                    status: CallStatus::Ok,
                    ms: 800,
                    text: "HYPOTHESIS: fees dominate".into(),
                },
            ),
            (
                5_500,
                Event::Done {
                    scope: "s1:b2/s2:b1".into(),
                    call: 0,
                    status: CallStatus::Empty,
                    ms: 1200,
                    text: "".into(),
                },
            ),
            (
                5_600,
                Event::Join {
                    parent: "s1:b2".into(),
                    children: vec!["s1:b2/s2:b0".into(), "s1:b2/s2:b1".into()],
                },
            ),
            (
                1_400,
                Event::Out {
                    scope: "s1:b1".into(),
                    call: 0,
                    text: "$ wc -l fees.tsv".into(),
                },
            ),
            (
                1_500,
                Event::Out {
                    scope: "s1:b1".into(),
                    call: 0,
                    text: "→ exit 1 · no such file".into(),
                },
            ),
            (
                1_600,
                Event::Out {
                    scope: "s1:b0".into(),
                    call: 0,
                    text: "model    generating turn 1".into(),
                },
            ),
            (
                6_000,
                Event::Diag {
                    text: "lane s1:b1 retried once".into(),
                },
            ),
        ];
        {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap();
            for (at, event) in events {
                writeln!(file, "{}", event.encode(T0 + at)).unwrap();
            }
        }
        (dir, path)
    }

    fn view(name: &str) -> (PathBuf, RunGraphView) {
        let (dir, path) = fixture(name);
        let mut view = RunGraphView::open(&path);
        view.pin_now(T0 + 10_000);
        (dir, view)
    }

    fn screen(view: &mut RunGraphView, w: u16, h: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| view.render(f, f.area())).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let mut out = String::new();
        for y in 0..h {
            for x in 0..w {
                out.push_str(buffer[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    fn keys(view: &mut RunGraphView, codes: &[KeyCode]) {
        for code in codes {
            view.key(*code, KeyModifiers::NONE);
        }
    }

    fn scopes(view: &RunGraphView) -> Vec<String> {
        view.rows()
            .iter()
            .map(|r| match &r.kind {
                RowKind::Branch(s) => s.clone(),
                RowKind::Square { square, .. } => format!("[{square}]"),
                RowKind::History { .. } => "[history]".into(),
            })
            .collect()
    }

    #[test]
    fn joined_squares_fold_by_default_and_unfold_on_demand() {
        let (dir, mut view) = view("fold");
        assert_eq!(
            scopes(&view),
            vec!["root", "s1:b0", "s1:b1", "s1:b2", "[s2]"]
        );
        // Focus the joined square and open it.
        keys(&mut view, &[KeyCode::Char('G'), KeyCode::Right]);
        assert_eq!(
            scopes(&view),
            vec![
                "root",
                "s1:b0",
                "s1:b1",
                "s1:b2",
                "[s2]",
                "s1:b2/s2:b0",
                "s1:b2/s2:b1"
            ]
        );
        // Left on the square folds it again; left again goes to its parent.
        keys(&mut view, &[KeyCode::Left]);
        assert_eq!(view.rows().len(), 5);
        keys(&mut view, &[KeyCode::Left]);
        assert_eq!(scopes(&view)[view.focus()], "s1:b2");
        // Folding a branch hides its subtree.
        keys(&mut view, &[KeyCode::Left]);
        assert_eq!(scopes(&view), vec!["root", "s1:b0", "s1:b1", "s1:b2"]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn errors_firing_and_filter_navigate_the_tree() {
        let (dir, mut view) = view("nav");
        keys(&mut view, &[KeyCode::Char('e')]);
        assert_eq!(scopes(&view)[view.focus()], "s1:b1");
        assert!(matches!(view.detail, Detail::Call { index: 2, .. }));
        keys(&mut view, &[KeyCode::Char('r')]);
        assert_eq!(scopes(&view)[view.focus()], "s1:b0");
        // Filtering keeps only the matching subtree and unfolds joined squares.
        keys(&mut view, &[KeyCode::Esc, KeyCode::Char('/')]);
        for c in "lens two".chars() {
            view.key(KeyCode::Char(c), KeyModifiers::NONE);
        }
        keys(&mut view, &[KeyCode::Enter]);
        assert_eq!(view.filter, "lens two");
        assert_eq!(scopes(&view), vec!["root", "s1:b2", "[s2]", "s1:b2/s2:b1"]);
        keys(&mut view, &[KeyCode::Esc]);
        assert!(view.filter.is_empty());
        assert_eq!(view.rows().len(), 5);
        // f toggles follow; q closes.
        keys(&mut view, &[KeyCode::Char('f')]);
        assert!(!view.follow);
        assert_eq!(
            view.key(KeyCode::Char('q'), KeyModifiers::NONE),
            Action::Close
        );
        std::fs::remove_dir_all(dir).ok();
    }

    fn append(path: &Path, events: &[(u64, Event)]) {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
        for (at, event) in events {
            writeln!(file, "{}", event.encode(T0 + at)).unwrap();
        }
    }

    fn poll(view: &mut RunGraphView) {
        view.last_poll = None;
        view.tick();
    }

    fn out(scope: &str, call: usize, text: &str) -> Event {
        Event::Out {
            scope: scope.into(),
            call,
            text: text.into(),
        }
    }

    #[test]
    fn panes_cycle_and_a_focused_branch_shows_its_live_call() {
        let (dir, mut view) = view("detail");
        keys(&mut view, &[KeyCode::Tab]);
        assert_eq!(view.pane, Pane::Timeline);
        keys(&mut view, &[KeyCode::Tab]);
        assert_eq!(view.pane, Pane::Detail);
        keys(&mut view, &[KeyCode::BackTab, KeyCode::BackTab]);
        assert_eq!(view.pane, Pane::Tree);
        // Focusing a branch shows its firing call, without Enter.
        keys(&mut view, &[KeyCode::Down]);
        assert_eq!(view.detail_call(), Some(1));
        assert!(view.tail);
        keys(&mut view, &[KeyCode::Down]);
        assert_eq!(view.detail_call(), Some(2), "s1:b1's latest call");
        keys(&mut view, &[KeyCode::Enter]);
        assert_eq!(view.pane, Pane::Detail);
        // Enter now expands the prompt; Left goes back to the tree.
        keys(&mut view, &[KeyCode::Left]);
        assert_eq!(view.pane, Pane::Tree);
        // A folded square lists its calls; Esc leaves an opened one first.
        keys(&mut view, &[KeyCode::Char('G')]);
        assert_eq!(view.detail, Detail::List { sel: 0 });
        keys(&mut view, &[KeyCode::Char('.')]);
        assert!(view.detail_call().is_some());
        assert_eq!(view.key(KeyCode::Esc, KeyModifiers::NONE), Action::Stay);
        assert_eq!(view.detail, Detail::List { sel: 0 });
        assert_eq!(view.key(KeyCode::Esc, KeyModifiers::NONE), Action::Close);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_transcript_streams_and_scrolling_up_pauses_it() {
        let (dir, mut view) = view("tail");
        let path = view.path().to_path_buf();
        view.reveal("s1:b0");
        view.pane = Pane::Detail;
        let first = screen(&mut view, 100, 30);
        assert!(first.contains("generating turn 1"), "{first}");
        assert!(first.contains("OUTPUT · 1 lines"), "{first}");
        let lines: Vec<(u64, Event)> = (0..60)
            .map(|i| (7_000 + i, out("s1:b0", 0, &format!("tool line {i}"))))
            .collect();
        append(&path, &lines);
        poll(&mut view);
        let live = screen(&mut view, 100, 30);
        assert!(
            live.contains("tool line 59"),
            "the tail follows new lines:\n{live}"
        );
        assert!(!live.contains("tool line 3 "), "{live}");
        // Up lets go of the tail: new lines arrive below, unseen.
        keys(&mut view, &[KeyCode::Up, KeyCode::Up]);
        assert!(!view.tail);
        append(&path, &[(8_000, out("s1:b0", 0, "late arrival"))]);
        poll(&mut view);
        let held = screen(&mut view, 100, 30);
        assert!(!held.contains("late arrival"), "{held}");
        assert!(held.contains("scrolled"), "{held}");
        // f (or End) takes the tail again.
        keys(&mut view, &[KeyCode::Char('f')]);
        assert!(view.tail);
        let resumed = screen(&mut view, 100, 30);
        assert!(resumed.contains("late arrival"), "{resumed}");
        // g goes to the top, where the prompt is.
        keys(&mut view, &[KeyCode::Char('g')]);
        let top = screen(&mut view, 100, 30);
        assert!(top.contains("PROMPT · 3 lines"), "{top}");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn output_mode_is_full_screen_and_searchable() {
        let (dir, mut view) = view("output");
        view.reveal("s1:b1");
        keys(&mut view, &[KeyCode::Char('o')]);
        assert!(view.output_mode);
        let full = screen(&mut view, 80, 24);
        for want in [
            "OUTPUT",
            "s1:b1 #0",
            "ERROR",
            "$ wc -l fees.tsv",
            "exit 1",
            "timeout after 600s",
            "o/Esc back",
        ] {
            assert!(full.contains(want), "missing {want:?} in\n{full}");
        }
        assert!(!full.contains("BRANCHES"), "{full}");
        // Search: / sets the query, n moves to its match.
        keys(&mut view, &[KeyCode::Char('/')]);
        for c in "EXIT".chars() {
            view.key(KeyCode::Char(c), KeyModifiers::NONE);
        }
        keys(&mut view, &[KeyCode::Enter]);
        let _ = screen(&mut view, 80, 24);
        assert_eq!(view.match_rows.len(), 1, "one row says exit");
        keys(&mut view, &[KeyCode::Char('n')]);
        assert_eq!(view.match_cursor, Some(view.match_rows[0]));
        assert!(!view.tail);
        keys(&mut view, &[KeyCode::Char('N')]);
        assert_eq!(view.match_cursor, Some(view.match_rows[0]));
        // The match is marked in the drawn cells.
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|f| view.render(f, f.area())).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let marked = buffer.content().windows(4).any(|w| {
            w.iter().map(|c| c.symbol()).collect::<String>() == "exit"
                && w[0].bg != w[0].fg
                && w[0].bg != ink().ground
        });
        assert!(marked, "the match is highlighted");
        // Esc leaves output mode before anything else.
        assert_eq!(view.key(KeyCode::Esc, KeyModifiers::NONE), Action::Stay);
        assert!(!view.output_mode);
        std::fs::remove_dir_all(dir).ok();
    }

    /// A branch with two finished calls and a live third, firing as this
    /// process so the run reads as alive.
    fn calls_fixture(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "kaos-graph-calls-{name}-{}-{}",
            std::process::id(),
            run_graph::now_ms()
        ));
        let path = dir.join("c.graph");
        Writer::create(&path).unwrap();
        let call = |n: usize, prompt: &str| Event::Call {
            scope: "s1:b0".into(),
            call: n,
            seq: n,
            replay: false,
            prompt: prompt.into(),
        };
        let done = |n: usize, text: &str| Event::Done {
            scope: "s1:b0".into(),
            call: n,
            status: CallStatus::Ok,
            ms: 5,
            text: text.into(),
        };
        append(
            &path,
            &[
                (
                    0,
                    Event::Run {
                        pid: std::process::id(),
                        program: "c.rebis".into(),
                        config: String::new(),
                        parallel: true,
                        limit: 2,
                        model: "sim".into(),
                    },
                ),
                (
                    0,
                    Event::Square {
                        parent: "root".into(),
                        children: vec!["s1:b0".into()],
                    },
                ),
                (10, call(0, "First survey the files")),
                (
                    20,
                    Event::Step {
                        scope: "s1:b0".into(),
                        call: 0,
                        text: "Rebis agent 1".into(),
                    },
                ),
                (30, out("s1:b0", 0, "$ ls\na.txt\nb.txt")),
                (40, done(0, "two files")),
                (50, call(1, "Then count the lines")),
                (60, out("s1:b0", 1, "$ wc -l a.txt")),
                (70, done(1, "2 a.txt")),
            ],
        );
        (dir, path)
    }

    #[test]
    fn comma_and_dot_cycle_a_branchs_calls() {
        let (dir, path) = calls_fixture("cycle");
        let mut view = RunGraphView::open(&path);
        view.reveal("s1:b0");
        assert_eq!(view.detail_call(), Some(1), "the latest call");
        keys(&mut view, &[KeyCode::Char(',')]);
        assert_eq!(view.detail_call(), Some(0));
        assert!(!view.auto, "a picked call stays put");
        keys(&mut view, &[KeyCode::Char(',')]);
        assert_eq!(view.detail_call(), Some(0), "clamped at the oldest");
        keys(&mut view, &[KeyCode::Char('.')]);
        assert_eq!(view.detail_call(), Some(1));
        assert!(view.auto, "back at the newest, it follows the branch again");
        // A new call on the branch takes over the pane by itself.
        append(
            &path,
            &[(
                80,
                Event::Call {
                    scope: "s1:b0".into(),
                    call: 2,
                    seq: 2,
                    replay: false,
                    prompt: "Now write it".into(),
                },
            )],
        );
        poll(&mut view);
        assert_eq!(view.detail_call(), Some(2));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_call_prints_in_full_and_follows_live() {
        let (dir, path) = calls_fixture("print");
        let spec = path.to_str().unwrap().to_string();
        let mut text = Vec::new();
        print_call(&spec, "s1:b0:0", false, &mut text).unwrap();
        let text = String::from_utf8(text).unwrap();
        for want in [
            "call      s1:b0 #0",
            "First survey the files",
            "▸ Rebis agent 1",
            "  $ ls",
            "b.txt",
            "OK · ",
            "two files",
        ] {
            assert!(text.contains(want), "missing {want:?} in\n{text}");
        }
        assert!(print_call(&spec, "s1:b0", false, &mut Vec::new()).is_err());
        assert!(print_call(&spec, "s1:b0:9", false, &mut Vec::new()).is_err());
        // --follow: the call does not exist yet; it fires, prints, finishes.
        let writer = path.clone();
        let feeder = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            append(
                &writer,
                &[(
                    100,
                    Event::Call {
                        scope: "s1:b0".into(),
                        call: 2,
                        seq: 2,
                        replay: false,
                        prompt: "Write it".into(),
                    },
                )],
            );
            std::thread::sleep(Duration::from_millis(400));
            append(&writer, &[(200, out("s1:b0", 2, "wrote notes.md"))]);
            std::thread::sleep(Duration::from_millis(400));
            append(
                &writer,
                &[(
                    300,
                    Event::Done {
                        scope: "s1:b0".into(),
                        call: 2,
                        status: CallStatus::Error,
                        ms: 200,
                        text: "disk full".into(),
                    },
                )],
            );
        });
        let mut live = Vec::new();
        print_call(&spec, "s1:b0:2", true, &mut live).unwrap();
        feeder.join().unwrap();
        let live = String::from_utf8(live).unwrap();
        for want in ["Write it", "wrote notes.md", "ERROR", "disk full"] {
            assert!(live.contains(want), "missing {want:?} in\n{live}");
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_screen_shows_branches_markers_totals_and_detail() {
        let (dir, mut view) = view("render");
        let wide = screen(&mut view, 120, 40);
        for want in [
            "RUN GRAPH",
            "rebis/main.rebis",
            "parallel ×64",
            "DEAD",
            "5 calls",
            "1 firing",
            "1 failed",
            "BRANCHES",
            "s1:b0 · Scout",
            "s1:b1 · Audit the fee",
            "s2 ×2 joined",
            "✗1",
            "TIMELINE",
            "DIAGNOSTICS",
            "lane s1:b1 retried once",
        ] {
            assert!(wide.contains(want), "missing {want:?} in\n{wide}");
        }
        // The firing branch's detail names its state and the running call.
        keys(&mut view, &[KeyCode::Char('r')]);
        let firing = screen(&mut view, 120, 40);
        assert!(firing.contains("FIRING"), "{firing}");
        assert!(firing.contains("Scout the kalshi market"), "{firing}");
        assert!(firing.contains("line three"), "{firing}");
        // The failed call, in full.
        keys(&mut view, &[KeyCode::Char('e')]);
        let failed = screen(&mut view, 120, 40);
        assert!(failed.contains("ERROR"), "{failed}");
        assert!(failed.contains("timeout after 600s"), "{failed}");
        assert!(failed.contains("read rebis/log/markets.tsv"), "{failed}");
        // Small terminals still draw every pane.
        let small = screen(&mut view, 80, 24);
        for want in ["BRANCHES", "TIMELINE", "CALL", "DEAD"] {
            assert!(small.contains(want), "missing {want:?} in\n{small}");
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_snapshot_is_plain_text_with_states_and_errors() {
        let (dir, view) = view("snapshot");
        let text = view.snapshot();
        for want in [
            "rebis/main.rebis",
            "DEAD",
            "5 calls · 1 firing · 1 failed · 6 branches",
            "s1:b0 · Scout the kalshi market",
            "[FIRING",
            "[JOINED",
            "ERROR ×1",
            "firing (1)",
            "errors (1, last 1)",
            "model failed · timeout after 600s",
            "lane s1:b1 retried once",
        ] {
            assert!(text.contains(want), "missing {want:?} in\n{text}");
        }
        assert!(!text.contains('\x1b'));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn history_folds_old_joined_squares_and_reveal_unfolds_them() {
        let dir =
            std::env::temp_dir().join(format!("kaos-graph-view-hist-{}", run_graph::now_ms()));
        let path = dir.join("h.graph");
        Writer::create(&path).unwrap();
        {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap();
            for s in 0..6 {
                let kids = vec![format!("s{s}:b0"), format!("s{s}:b1")];
                let t = T0 + s * 100;
                writeln!(
                    file,
                    "{}",
                    Event::Square {
                        parent: "root".into(),
                        children: kids.clone()
                    }
                    .encode(t)
                )
                .unwrap();
                for (k, kid) in kids.iter().enumerate() {
                    writeln!(
                        file,
                        "{}",
                        Event::Call {
                            scope: kid.clone(),
                            call: 0,
                            seq: 0,
                            replay: false,
                            prompt: format!("round {s} lens {k}")
                        }
                        .encode(t + 1)
                    )
                    .unwrap();
                    let status = if s == 0 && k == 1 {
                        CallStatus::Error
                    } else {
                        CallStatus::Ok
                    };
                    writeln!(
                        file,
                        "{}",
                        Event::Done {
                            scope: kid.clone(),
                            call: 0,
                            status,
                            ms: 5,
                            text: "x".into()
                        }
                        .encode(t + 5)
                    )
                    .unwrap();
                }
                writeln!(
                    file,
                    "{}",
                    Event::Join {
                        parent: "root".into(),
                        children: kids
                    }
                    .encode(t + 9)
                )
                .unwrap();
            }
        }
        let mut view = RunGraphView::open(&path);
        assert_eq!(
            scopes(&view),
            vec!["root", "[history]", "[s3]", "[s4]", "[s5]"]
        );
        keys(&mut view, &[KeyCode::Char('e')]);
        assert_eq!(scopes(&view)[view.focus()], "s0:b1");
        assert!(scopes(&view).contains(&"[s0]".to_string()));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_announcement_names_the_graph() {
        assert_eq!(
            announced("graph /tmp/x.graph"),
            Some(PathBuf::from("/tmp/x.graph"))
        );
        assert_eq!(announced("agent   graph theory"), None);
        assert_eq!(duration(12_300), "12.3s");
        assert_eq!(clock(3_725_000), "1:02:05");
    }
}
