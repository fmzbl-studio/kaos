//! Pictures for a phone: the fenced blocks Abraxas writes (```chart,
//! ```progress, ```tree, ```flow) and the bot's own dashboards, drawn as SVG
//! and rasterised to PNG with the Contour faces the window uses.
//!
//! The fence grammar is the window's (`kaos-visual/src/prose.rs`) so one
//! answer reads the same on Home and in Telegram; this side adds `pie`, and
//! accepts a one-line spec (`a: 1, b: 2`) for hand-typed commands.

use resvg::{tiny_skia, usvg};
use std::fmt::Write as _;
use std::sync::{Arc, OnceLock};

/// Logical width of every picture; rendered at twice this for phone screens.
pub(crate) const W: f32 = 720.0;
pub(crate) const SCALE: f32 = 2.0;
pub(crate) const PAD: f32 = 28.0;

// Contour, light: white and black, greys for data, green for what is in order,
// red for what needs a person.
pub(crate) const PAPER: &str = "#ffffff";
pub(crate) const PANEL: &str = "#ffffff";
pub(crate) const SUNK: &str = "#f5f5f5";
pub(crate) const INK: &str = "#111111";
pub(crate) const DIM: &str = "#5e5e5e";
pub(crate) const RULE: &str = "#ebebeb";
pub(crate) const ACCENT: &str = "#bc3333";
pub(crate) const INFO: &str = "#111111";
pub(crate) const MOSS: &str = "#1f7a4c";
pub(crate) const AMBER: &str = "#5e5e5e";
/// Categorical order for pies and multi-part data.
pub(crate) const SERIES: [&str; 8] = [
    "#111111", "#5e5e5e", "#8a8a8a", "#d4d4d4", "#1a1a1a", "#ebebeb", "#8a8a8a", "#5e5e5e",
];

pub(crate) const SANS: &str = "IBM Plex Sans";
pub(crate) const DISPLAY: &str = "Inter Tight";
pub(crate) const MONO: &str = "IBM Plex Mono";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Ink,
    Info,
    Moss,
    Amber,
    Accent,
}

impl Tone {
    pub(crate) fn colour(self) -> &'static str {
        match self {
            Tone::Ink => INK,
            Tone::Info => INFO,
            Tone::Moss => MOSS,
            Tone::Amber => AMBER,
            Tone::Accent => ACCENT,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bar,
    Line,
    Pie,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub kind: Kind,
    pub title: String,
    pub unit: String,
    pub data: Vec<(String, f64)>,
}

/// One row of a dashboard's list: a name, what it is doing, a share filled.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub detail: String,
    pub share: f32,
    pub tone: Tone,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dashboard {
    pub title: String,
    pub subtitle: String,
    pub state: (String, Tone),
    /// Big numbers: value, label, tone.
    pub tiles: Vec<(String, String, Tone)>,
    pub heading: String,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Visual {
    Chart(Chart),
    Progress {
        title: String,
        rows: Vec<(String, f32, String)>,
    },
    Tree {
        title: String,
        nodes: Vec<(usize, String)>,
    },
    Flow {
        title: String,
        edges: Vec<(String, String, String)>,
    },
    Dashboard(Dashboard),
    /// A figure built from scratch in a ```viz fence.
    Figure(Box<crate::viz::Figure>),
}

impl Visual {
    /// A caption for the photo: the title, or what kind of picture it is.
    pub fn caption(&self) -> String {
        let (title, kind) = match self {
            Visual::Chart(chart) => (
                chart.title.as_str(),
                match chart.kind {
                    Kind::Bar => "Bar chart",
                    Kind::Line => "Line chart",
                    Kind::Pie => "Pie chart",
                },
            ),
            Visual::Progress { title, .. } => (title.as_str(), "Progress"),
            Visual::Tree { title, .. } => (title.as_str(), "Tree"),
            Visual::Flow { title, .. } => (title.as_str(), "Flow"),
            Visual::Dashboard(board) => (board.title.as_str(), "Dashboard"),
            Visual::Figure(figure) => return figure.caption(),
        };
        if title.is_empty() {
            kind.into()
        } else {
            title.into()
        }
    }

    /// Whether there is anything to draw.
    pub fn is_empty(&self) -> bool {
        match self {
            Visual::Chart(chart) => chart.data.is_empty(),
            Visual::Progress { rows, .. } => rows.is_empty(),
            Visual::Tree { nodes, .. } => nodes.is_empty(),
            Visual::Flow { edges, .. } => edges.is_empty(),
            Visual::Dashboard(_) => false,
            Visual::Figure(figure) => figure.panels.is_empty(),
        }
    }
}

/// The languages a fenced block may name to become a picture.
pub fn is_visual(lang: &str) -> bool {
    matches!(
        lang,
        "chart"
            | "bar"
            | "line"
            | "pie"
            | "donut"
            | "progress"
            | "tree"
            | "flow"
            | "graph"
            | "mermaid"
            | "viz"
            | "figure"
    )
}

/// Read a fenced block. `None` when the language is not a picture or the body
/// holds nothing drawable, so the caller can show the source instead.
pub fn fenced(lang: &str, body: &[&str]) -> Option<Visual> {
    if matches!(lang, "viz" | "figure") {
        return crate::viz::parse(&body.join("\n"))
            .ok()
            .map(|figure| Visual::Figure(Box::new(figure)));
    }
    let (title, body) = take_title(body);
    let visual = match lang {
        "chart" | "bar" | "line" | "pie" | "donut" => Visual::Chart(chart(lang, &title, &body)),
        "progress" => Visual::Progress {
            title,
            rows: body.iter().filter_map(|line| progress_row(line)).collect(),
        },
        "tree" => Visual::Tree {
            title,
            nodes: body
                .iter()
                .filter(|line| !line.trim().is_empty())
                .map(|line| tree_line(line))
                .collect(),
        },
        "flow" | "graph" | "mermaid" => Visual::Flow {
            title,
            edges: body.iter().filter_map(|line| flow_edge(line)).collect(),
        },
        _ => return None,
    };
    (!visual.is_empty()).then_some(visual)
}

/// A hand-typed spec: several lines as they are, or one line split on commas
/// and semicolons (`Mon: 3, Tue: 5`). Trees keep their indentation.
pub fn spec_lines(text: &str) -> Vec<String> {
    if text.contains('\n') {
        return text.lines().map(str::to_string).collect();
    }
    text.split([';', ','])
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

/// `title: …` may lead any block; a chart reads its own keys.
fn take_title<'a>(body: &[&'a str]) -> (String, Vec<&'a str>) {
    let mut title = String::new();
    let mut rest = Vec::new();
    for line in body {
        let trimmed = line.trim();
        if title.is_empty() && rest.is_empty() {
            if let Some(value) = trimmed
                .strip_prefix("title:")
                .or_else(|| trimmed.strip_prefix("Title:"))
            {
                title = value.trim().to_string();
                continue;
            }
        }
        rest.push(*line);
    }
    (title, rest)
}

fn chart(lang: &str, title: &str, body: &[&str]) -> Chart {
    let mut chart = Chart {
        kind: match lang {
            "line" => Kind::Line,
            "pie" | "donut" => Kind::Pie,
            _ => Kind::Bar,
        },
        title: title.to_string(),
        unit: String::new(),
        data: Vec::new(),
    };
    for line in body {
        // Tolerant of a spec written inside parentheses or as a list, as the
        // window's reader is: models copy the shape they were shown.
        let line = line
            .trim()
            .trim_start_matches(['(', '-', '*'])
            .trim_end_matches([')', ','])
            .trim();
        let Some((key, value)) = line.rsplit_once(':').or_else(|| line.rsplit_once(',')) else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key.to_lowercase().as_str() {
            "type" | "kind" => {
                chart.kind = match value.to_lowercase().as_str() {
                    "line" => Kind::Line,
                    "pie" | "donut" => Kind::Pie,
                    _ => Kind::Bar,
                }
            }
            "title" => chart.title = value.to_string(),
            "unit" => chart.unit = value.to_string(),
            _ => {
                if let Some(number) = number(value) {
                    chart.data.push((key.to_string(), number));
                }
            }
        }
    }
    chart
}

fn number(value: &str) -> Option<f64> {
    let cleaned = value
        .trim()
        .trim_start_matches(['$', '€', '£'])
        .trim_end_matches(['%', 's'])
        .replace(',', "");
    cleaned.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

fn progress_row(line: &str) -> Option<(String, f32, String)> {
    let (label, value) = line.rsplit_once(':')?;
    let value = value.trim();
    let share = if let Some(pct) = value.strip_suffix('%') {
        pct.trim().parse::<f32>().ok()? / 100.0
    } else if let Some((done, total)) = value.split_once('/') {
        let total = total.trim().parse::<f32>().ok()?;
        if total <= 0.0 {
            return None;
        }
        done.trim().parse::<f32>().ok()? / total
    } else {
        value.parse::<f32>().ok()?
    };
    share.is_finite().then(|| {
        (
            label
                .trim()
                .trim_start_matches(['-', '*'])
                .trim()
                .to_string(),
            share.clamp(0.0, 1.0),
            value.to_string(),
        )
    })
}

/// Depth by indentation (two spaces a level) or by box-drawn branches (four
/// columns a level), the two ways trees arrive.
fn tree_line(line: &str) -> (usize, String) {
    const BRANCH: [char; 6] = ['├', '└', '│', '─', '|', '`'];
    if line.chars().any(|c| "├└│".contains(c)) {
        let prefix = line
            .chars()
            .take_while(|c| *c == ' ' || BRANCH.contains(c) || *c == '\u{a0}')
            .count();
        let label: String = line.chars().skip(prefix).collect();
        return (prefix.div_ceil(4), label.trim().to_string());
    }
    let indent = line.len() - line.trim_start().len();
    let label = line
        .trim()
        .trim_start_matches(['-', '*', '+'])
        .trim()
        .to_string();
    (indent / 2, label)
}

fn flow_edge(line: &str) -> Option<(String, String, String)> {
    let line = line.trim().trim_end_matches(';');
    let (from, rest) = line.split_once("->")?;
    let rest = rest.trim_start_matches('>');
    let from = from.trim_end_matches('-');
    let (to, why) = rest.split_once(':').unwrap_or((rest, ""));
    let clean = |s: &str| {
        s.trim()
            .trim_matches(|c: char| "[](){}\"".contains(c))
            .to_string()
    };
    let (from, to) = (clean(from), clean(to));
    (!from.is_empty() && !to.is_empty()).then(|| (from, to, why.trim().to_string()))
}

// ------------------------------------------------------------------ drawing

pub(crate) fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Approximate advance of `text` at `size` in Plex Sans: layout here needs
/// widths before the rasteriser has shaped anything.
pub(crate) fn width(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|c| match c {
            'i' | 'l' | 'j' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.27,
            'f' | 't' | 'r' | ' ' | '(' | ')' | '[' | ']' => 0.36,
            'm' | 'w' | 'M' | 'W' | '@' => 0.82,
            c if c.is_ascii_uppercase() => 0.64,
            c if c.is_ascii_digit() => 0.56,
            c if c.is_ascii() => 0.52,
            // CJK and emoji are wide.
            c if (c as u32) > 0x2e80 => 1.0,
            _ => 0.58,
        })
        .sum::<f32>()
        * size
}

/// `text` cut with an ellipsis to fit `max` at `size`.
pub(crate) fn fit(text: &str, size: f32, max: f32) -> String {
    if width(text, size) <= max {
        return text.to_string();
    }
    let mut kept = String::new();
    for c in text.chars() {
        if width(&kept, size) + width(&format!("{c}…"), size) > max {
            break;
        }
        kept.push(c);
    }
    format!("{}…", kept.trim_end())
}

struct Svg {
    body: String,
    height: f32,
}

impl Svg {
    fn new() -> Self {
        Self {
            body: String::new(),
            height: 0.0,
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        x: f32,
        y: f32,
        size: f32,
        weight: u16,
        fill: &str,
        anchor: &str,
        family: &str,
        text: &str,
    ) {
        let _ = write!(
            self.body,
            r#"<text x="{x:.1}" y="{y:.1}" font-family="{family}" font-size="{size}" font-weight="{weight}" fill="{fill}" text-anchor="{anchor}">{}</text>"#,
            esc(text)
        );
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, fill: &str) {
        let _ = write!(
            self.body,
            r#"<rect x="{x:.1}" y="{y:.1}" width="{:.1}" height="{:.1}" rx="{r}" fill="{fill}"/>"#,
            w.max(0.0),
            h.max(0.0)
        );
    }
    #[allow(clippy::too_many_arguments)]
    fn stroke_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, fill: &str, stroke: &str) {
        let _ = write!(
            self.body,
            r#"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" rx="{r}" fill="{fill}" stroke="{stroke}" stroke-width="1"/>"#
        );
    }
    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, stroke: &str, width: f32) {
        let _ = write!(
            self.body,
            r#"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="{stroke}" stroke-width="{width}" stroke-linecap="round"/>"#
        );
    }
    fn circle(&mut self, x: f32, y: f32, r: f32, fill: &str) {
        let _ = write!(
            self.body,
            r#"<circle cx="{x:.1}" cy="{y:.1}" r="{r}" fill="{fill}"/>"#
        );
    }
    fn raw(&mut self, text: &str) {
        self.body.push_str(text);
    }
    /// The title band every picture opens with; returns the y below it.
    fn header(&mut self, title: &str, sub: &str) -> f32 {
        let mut y = PAD;
        if !title.is_empty() {
            y += 24.0;
            self.text(
                PAD,
                y,
                24.0,
                500,
                INK,
                "start",
                DISPLAY,
                &fit(title, 24.0, W - 2.0 * PAD),
            );
        }
        if !sub.is_empty() {
            y += 22.0;
            self.text(
                PAD,
                y,
                14.0,
                400,
                DIM,
                "start",
                SANS,
                &fit(sub, 14.0, W - 2.0 * PAD),
            );
        }
        if title.is_empty() && sub.is_empty() {
            y
        } else {
            y + 22.0
        }
    }
    fn finish(self) -> String {
        let h = self.height.ceil();
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{h}" viewBox="0 0 {W} {h}"><defs><marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0,0 L10,5 L0,10 z" fill="{DIM}"/></marker></defs><rect width="{W}" height="{h}" fill="{PAPER}"/>{}<text x="{:.1}" y="{:.1}" font-family="{SANS}" font-size="11" fill="{DIM}" text-anchor="end" opacity="0.7">Abraxas · Kaos</text></svg>"#,
            self.body,
            W - PAD,
            h - 12.0
        )
    }
}

/// A short number: 1.2K, 3.4M, 0.42, with the unit where it reads.
pub fn amount(value: f64, unit: &str) -> String {
    let magnitude = value.abs();
    let short = |n: f64, suffix: &str| {
        let text = format!("{n:.1}");
        format!("{}{suffix}", text.strip_suffix(".0").unwrap_or(&text))
    };
    let text = if magnitude >= 1e9 {
        short(value / 1e9, "B")
    } else if magnitude >= 1e6 {
        short(value / 1e6, "M")
    } else if magnitude >= 1e4 {
        short(value / 1e3, "K")
    } else if value.fract() == 0.0 || magnitude >= 100.0 {
        format!("{value:.0}")
    } else if magnitude >= 1.0 {
        format!("{value:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    } else {
        format!("{value:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    };
    match unit {
        "" => text,
        "$" | "€" | "£" => format!("{unit}{text}"),
        "%" => format!("{text}%"),
        _ => format!("{text} {unit}"),
    }
}

/// Round tick positions covering `[lo, hi]`.
pub(crate) fn ticks(lo: f64, hi: f64, count: usize) -> Vec<f64> {
    let span = (hi - lo).max(1e-9);
    let raw = span / count.max(1) as f64;
    let power = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .iter()
        .map(|m| m * power)
        .find(|s| *s >= raw)
        .unwrap_or(10.0 * power);
    let start = (lo / step).floor() * step;
    let mut out = vec![start];
    // Up to and including the first tick at or above the top value, so the
    // highest point never rises out of the plot.
    while *out.last().unwrap() < hi - 1e-9 && out.len() < 12 {
        out.push(out.last().unwrap() + step);
    }
    out
}

pub fn svg(visual: &Visual) -> String {
    match visual {
        Visual::Chart(chart) => match chart.kind {
            Kind::Bar => bar(chart),
            Kind::Line => line_chart(chart),
            Kind::Pie => pie(chart),
        },
        Visual::Progress { title, rows } => progress(title, rows),
        Visual::Tree { title, nodes } => tree(title, nodes),
        Visual::Flow { title, edges } => flow(title, edges),
        Visual::Dashboard(board) => dashboard(board),
        Visual::Figure(figure) => crate::viz::svg(figure),
    }
}

/// Horizontal bars: labels stay readable on a phone however many there are.
fn bar(chart: &Chart) -> String {
    let mut s = Svg::new();
    let sub = if chart.unit.is_empty() {
        String::new()
    } else {
        format!("in {}", chart.unit)
    };
    let mut y = s.header(&chart.title, &sub);
    let data: Vec<_> = chart.data.iter().take(40).collect();
    let label_w = data
        .iter()
        .map(|(label, _)| width(label, 15.0))
        .fold(60.0f32, f32::max)
        .min(W * 0.36);
    let lo = data.iter().map(|(_, v)| *v).fold(0.0f64, f64::min);
    let hi = data.iter().map(|(_, v)| *v).fold(0.0f64, f64::max);
    let span = (hi - lo).max(1e-9);
    let x0 = PAD + label_w + 14.0;
    let track = W - x0 - PAD - 74.0;
    let zero = x0 + ((0.0 - lo) / span) as f32 * track;
    let row = 36.0;
    if lo < 0.0 {
        s.line(zero, y - 6.0, zero, y + row * data.len() as f32, RULE, 1.0);
    }
    for (index, (label, value)) in data.iter().enumerate() {
        let top = y + index as f32 * row;
        let mid = top + row / 2.0;
        s.text(
            PAD,
            mid + 5.0,
            15.0,
            400,
            INK,
            "start",
            SANS,
            &fit(label, 15.0, label_w),
        );
        s.rect(x0, mid - 9.0, track, 18.0, 4.0, SUNK);
        let end = x0 + ((*value - lo) / span) as f32 * track;
        let (from, to) = if *value < 0.0 {
            (end, zero)
        } else {
            (zero, end)
        };
        let colour = if *value < 0.0 { ACCENT } else { INFO };
        s.rect(from, mid - 9.0, (to - from).max(2.0), 18.0, 4.0, colour);
        s.text(
            x0 + track + 10.0,
            mid + 5.0,
            14.0,
            500,
            INK,
            "start",
            MONO,
            &amount(*value, &chart.unit),
        );
    }
    y += row * data.len() as f32;
    if chart.data.len() > data.len() {
        y += 18.0;
        s.text(
            PAD,
            y,
            13.0,
            400,
            DIM,
            "start",
            SANS,
            &format!("+{} more not drawn", chart.data.len() - data.len()),
        );
    }
    s.height = y + 40.0;
    s.finish()
}

fn line_chart(chart: &Chart) -> String {
    let mut s = Svg::new();
    let sub = if chart.unit.is_empty() {
        String::new()
    } else {
        format!("in {}", chart.unit)
    };
    let top = s.header(&chart.title, &sub) + 8.0;
    let data = &chart.data;
    let lo = data
        .iter()
        .map(|(_, v)| *v)
        .fold(f64::INFINITY, f64::min)
        .min(0.0);
    let hi = data
        .iter()
        .map(|(_, v)| *v)
        .fold(f64::NEG_INFINITY, f64::max);
    let ticks = ticks(lo, if hi > lo { hi } else { lo + 1.0 }, 4);
    let (lo, hi) = (ticks[0], *ticks.last().unwrap());
    let span = (hi - lo).max(1e-9);
    let left = PAD
        + ticks
            .iter()
            .map(|t| width(&amount(*t, ""), 12.0))
            .fold(0.0, f32::max)
        + 10.0;
    let right = W - PAD;
    let height = 260.0;
    let bottom = top + height;
    let x = |i: usize| {
        if data.len() <= 1 {
            (left + right) / 2.0
        } else {
            left + (right - left) * i as f32 / (data.len() - 1) as f32
        }
    };
    let y = |v: f64| bottom - ((v - lo) / span) as f32 * height;
    for t in &ticks {
        s.line(left, y(*t), right, y(*t), RULE, 1.0);
        s.text(
            left - 8.0,
            y(*t) + 4.0,
            12.0,
            400,
            DIM,
            "end",
            MONO,
            &amount(*t, ""),
        );
    }
    let points: Vec<(f32, f32)> = data
        .iter()
        .enumerate()
        .map(|(i, (_, v))| (x(i), y(*v)))
        .collect();
    if let (Some(first), Some(last)) = (points.first(), points.last()) {
        let mut area = format!("M{:.1},{:.1}", first.0, bottom);
        for (px, py) in &points {
            let _ = write!(area, " L{px:.1},{py:.1}");
        }
        let _ = write!(area, " L{:.1},{:.1} Z", last.0, bottom);
        s.raw(&format!(
            r#"<path d="{area}" fill="{INFO}" fill-opacity="0.12"/>"#
        ));
        let path: Vec<String> = points
            .iter()
            .map(|(px, py)| format!("{px:.1},{py:.1}"))
            .collect();
        s.raw(&format!(
            r#"<polyline points="{}" fill="none" stroke="{INFO}" stroke-width="2.5" stroke-linejoin="round" stroke-linecap="round"/>"#,
            path.join(" ")
        ));
    }
    if points.len() <= 40 {
        for (px, py) in &points {
            s.circle(*px, *py, 3.5, INFO);
        }
    }
    // The last value is usually the point of a line chart.
    if let (Some((px, py)), Some((_, v))) = (points.last(), data.last()) {
        s.text(
            *px - 6.0,
            py - 10.0,
            13.0,
            500,
            INK,
            "end",
            MONO,
            &amount(*v, &chart.unit),
        );
    }
    let every = data.len().div_ceil(8).max(1);
    for (i, (label, _)) in data.iter().enumerate() {
        if i % every == 0 || i + 1 == data.len() {
            let anchor = if i == 0 && data.len() > 1 {
                "start"
            } else if i + 1 == data.len() && data.len() > 1 {
                "end"
            } else {
                "middle"
            };
            s.text(
                x(i),
                bottom + 20.0,
                12.0,
                400,
                DIM,
                anchor,
                SANS,
                &fit(label, 12.0, 90.0),
            );
        }
    }
    s.height = bottom + 56.0;
    s.finish()
}

fn pie(chart: &Chart) -> String {
    let mut s = Svg::new();
    let top = s.header(
        &chart.title,
        &if chart.unit.is_empty() {
            String::new()
        } else {
            format!("in {}", chart.unit)
        },
    );
    let data: Vec<_> = chart
        .data
        .iter()
        .filter(|(_, v)| *v > 0.0)
        .take(12)
        .collect();
    let total: f64 = data.iter().map(|(_, v)| *v).sum();
    let (cx, cy, r, inner) = (PAD + 130.0, top + 140.0, 124.0, 74.0);
    let mut angle = -std::f64::consts::FRAC_PI_2;
    for (index, (_, value)) in data.iter().enumerate() {
        let colour = SERIES[index % SERIES.len()];
        let sweep = value / total.max(1e-9) * std::f64::consts::TAU;
        if sweep >= std::f64::consts::TAU - 1e-6 {
            s.circle(cx, cy, r, colour);
        } else {
            let (a0, a1) = (angle, angle + sweep);
            let p = |a: f64, rad: f32| (cx + rad * a.cos() as f32, cy + rad * a.sin() as f32);
            let (x0, y0) = p(a0, r);
            let (x1, y1) = p(a1, r);
            let large = i32::from(sweep > std::f64::consts::PI);
            s.raw(&format!(
                r#"<path d="M{cx:.1},{cy:.1} L{x0:.1},{y0:.1} A{r},{r} 0 {large} 1 {x1:.1},{y1:.1} Z" fill="{colour}" stroke="{PAPER}" stroke-width="2"/>"#
            ));
        }
        angle += sweep;
    }
    s.circle(cx, cy, inner, PAPER);
    s.text(
        cx,
        cy + 4.0,
        22.0,
        500,
        INK,
        "middle",
        DISPLAY,
        &amount(total, &chart.unit),
    );
    s.text(cx, cy + 24.0, 12.0, 400, DIM, "middle", SANS, "total");
    let lx = cx + r + 40.0;
    let mut ly = top + 30.0;
    for (index, (label, value)) in data.iter().enumerate() {
        let colour = SERIES[index % SERIES.len()];
        s.rect(lx, ly - 11.0, 14.0, 14.0, 3.0, colour);
        let pct = value / total.max(1e-9) * 100.0;
        s.text(
            lx + 22.0,
            ly + 1.0,
            15.0,
            400,
            INK,
            "start",
            SANS,
            &fit(label, 15.0, W - lx - 22.0 - PAD - 110.0),
        );
        s.text(
            W - PAD,
            ly + 1.0,
            14.0,
            500,
            DIM,
            "end",
            MONO,
            &format!("{} · {pct:.0}%", amount(*value, &chart.unit)),
        );
        ly += 26.0;
    }
    s.height = (top + 290.0).max(ly + 30.0);
    s.finish()
}

fn progress(title: &str, rows: &[(String, f32, String)]) -> String {
    let mut s = Svg::new();
    let mean = rows.iter().map(|(_, share, _)| share).sum::<f32>() / rows.len().max(1) as f32;
    let mut y = s.header(
        if title.is_empty() { "Progress" } else { title },
        &format!("{:.0}% overall", mean * 100.0),
    );
    for (label, share, value) in rows.iter().take(30) {
        y += 6.0;
        s.text(
            PAD,
            y + 14.0,
            15.0,
            500,
            INK,
            "start",
            SANS,
            &fit(label, 15.0, W - 2.0 * PAD - 120.0),
        );
        let shown = if value.contains('/') || value.ends_with('%') {
            value.clone()
        } else {
            format!("{:.0}%", share * 100.0)
        };
        s.text(W - PAD, y + 14.0, 14.0, 500, DIM, "end", MONO, &shown);
        let colour = if *share >= 1.0 {
            MOSS
        } else if *share < 0.25 {
            AMBER
        } else {
            INFO
        };
        s.rect(PAD, y + 24.0, W - 2.0 * PAD, 10.0, 5.0, SUNK);
        s.rect(
            PAD,
            y + 24.0,
            ((W - 2.0 * PAD) * share).max(if *share > 0.0 { 10.0 } else { 0.0 }),
            10.0,
            5.0,
            colour,
        );
        y += 48.0;
    }
    s.height = y + 36.0;
    s.finish()
}

fn tree(title: &str, nodes: &[(usize, String)]) -> String {
    let mut s = Svg::new();
    let mut y = s.header(title, "");
    let row = 30.0;
    let step = 24.0;
    let nodes: Vec<_> = nodes.iter().take(60).collect();
    // Normalise depth so a tree that starts indented starts at the margin.
    let base = nodes.iter().map(|(depth, _)| *depth).min().unwrap_or(0);
    let mut positions: Vec<(usize, f32, f32)> = Vec::new();
    for (depth, label) in &nodes {
        let depth = depth - base;
        let x = PAD + 8.0 + depth as f32 * step;
        let mid = y + row / 2.0;
        // The parent: the nearest earlier node that is shallower.
        if let Some((_, px, py)) = positions.iter().rev().find(|(d, _, _)| *d < depth) {
            let _ = write!(
                s.body,
                r#"<path d="M{px:.1},{:.1} L{px:.1},{mid:.1} L{:.1},{mid:.1}" fill="none" stroke="{RULE}" stroke-width="1.5"/>"#,
                py + 6.0,
                x - 6.0
            );
        }
        let (fill, weight, size) = if depth == 0 {
            (INK, 500, 16.0)
        } else {
            (INK, 400, 15.0)
        };
        let colour = if label.ends_with('/') || depth == 0 {
            INFO
        } else {
            DIM
        };
        s.circle(x, mid, if depth == 0 { 5.0 } else { 3.5 }, colour);
        s.text(
            x + 12.0,
            mid + 5.0,
            size,
            weight,
            fill,
            "start",
            SANS,
            &fit(label, size, W - x - 12.0 - PAD),
        );
        positions.push((depth, x, mid));
        y += row;
    }
    s.height = y + 40.0;
    s.finish()
}

/// Boxes and arrows, top to bottom: each node sits one layer below the
/// furthest node pointing at it, so a pipeline reads down the screen.
fn flow(title: &str, edges: &[(String, String, String)]) -> String {
    let mut s = Svg::new();
    let top = s.header(title, "");
    let mut names: Vec<&str> = Vec::new();
    for (from, to, _) in edges {
        for name in [from.as_str(), to.as_str()] {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names.truncate(24);
    let index = |name: &str| names.iter().position(|n| *n == name);
    let links: Vec<(usize, usize)> = edges
        .iter()
        .filter_map(|(from, to, _)| Some((index(from)?, index(to)?)))
        .collect();
    let back = back_edges(names.len(), &links);
    // Longest path over the edges that go forward: a cycle's closing edge is
    // drawn as a loop back up instead of pushing nodes down forever.
    let mut layer = vec![0usize; names.len()];
    for _ in 0..names.len() {
        let mut moved = false;
        for (k, (a, b)) in links.iter().enumerate() {
            if !back[k] && a != b && layer[*b] < layer[*a] + 1 {
                layer[*b] = layer[*a] + 1;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    let layers = layer.iter().copied().max().unwrap_or(0) + 1;
    let gap_y = 92.0;
    let box_h = 38.0;
    let mut pos = vec![(0.0f32, 0.0f32, 0.0f32); names.len()];
    for l in 0..layers {
        let members: Vec<usize> = (0..names.len()).filter(|i| layer[*i] == l).collect();
        let slots = members.len().max(1) as f32;
        let slot = (W - 2.0 * PAD) / slots;
        for (k, i) in members.iter().enumerate() {
            let w = (width(names[*i], 15.0) + 28.0).clamp(70.0, slot - 12.0);
            let cx = PAD + slot * (k as f32 + 0.5);
            pos[*i] = (cx, top + 10.0 + l as f32 * gap_y, w);
        }
    }
    for (from, to, why) in edges {
        let (Some(a), Some(b)) = (index(from), index(to)) else {
            continue;
        };
        let (ax, ay, _) = pos[a];
        let (bx, by, bw) = pos[b];
        if layer[b] > layer[a] {
            let (sy, ey) = (ay + box_h, by - 2.0);
            let my = (sy + ey) / 2.0;
            s.raw(&format!(
                r#"<path d="M{ax:.1},{sy:.1} C{ax:.1},{my:.1} {bx:.1},{my:.1} {bx:.1},{ey:.1}" fill="none" stroke="{DIM}" stroke-width="1.5" marker-end="url(#arrow)"/>"#
            ));
            if !why.is_empty() {
                let label = fit(why, 12.0, 180.0);
                let lx = (ax + bx) / 2.0;
                let lw = width(&label, 12.0) + 12.0;
                s.rect(lx - lw / 2.0, my - 10.0, lw, 18.0, 9.0, PAPER);
                s.text(lx, my + 3.0, 12.0, 400, DIM, "middle", SANS, &label);
            }
        } else {
            // A loop back up: an arc on the right of both boxes.
            let side = ax.max(bx) + bw / 2.0 + 26.0;
            let (sy, ey) = (ay + box_h / 2.0, by + box_h / 2.0);
            s.raw(&format!(
                r#"<path d="M{:.1},{sy:.1} C{side:.1},{sy:.1} {side:.1},{ey:.1} {:.1},{ey:.1}" fill="none" stroke="{AMBER}" stroke-width="1.5" stroke-dasharray="5 4" marker-end="url(#arrow)"/>"#,
                ax + pos[a].2 / 2.0,
                bx + bw / 2.0 + 2.0
            ));
            if !why.is_empty() {
                // The curve's own midpoint, on a wash so it reads over lines.
                let (x0, x1) = (ax + pos[a].2 / 2.0, bx + bw / 2.0 + 2.0);
                let mx = (0.125 * x0 + 0.75 * side + 0.125 * x1).min(W - PAD - 40.0);
                let label = fit(why, 12.0, 160.0);
                let lw = width(&label, 12.0) + 12.0;
                let my = (sy + ey) / 2.0;
                s.rect(mx - lw / 2.0, my - 10.0, lw, 18.0, 9.0, PAPER);
                s.text(mx, my + 3.0, 12.0, 400, AMBER, "middle", SANS, &label);
            }
        }
    }
    let sources: Vec<bool> = (0..names.len())
        .map(|i| !edges.iter().any(|(_, to, _)| index(to) == Some(i)))
        .collect();
    for (i, name) in names.iter().enumerate() {
        let (cx, y, w) = pos[i];
        let stroke = if sources[i] { INFO } else { RULE };
        s.stroke_rect(cx - w / 2.0, y, w, box_h, 8.0, PANEL, stroke);
        s.text(
            cx,
            y + 24.0,
            15.0,
            500,
            INK,
            "middle",
            SANS,
            &fit(name, 15.0, w - 16.0),
        );
    }
    s.height = top + 10.0 + (layers - 1) as f32 * gap_y + box_h + 50.0;
    s.finish()
}

/// Which edges close a cycle, found by depth-first search from each node in
/// the order the person wrote them, so the first-written direction wins.
fn back_edges(nodes: usize, links: &[(usize, usize)]) -> Vec<bool> {
    fn visit(node: usize, links: &[(usize, usize)], state: &mut [u8], back: &mut [bool]) {
        state[node] = 1;
        for (k, (a, b)) in links.iter().enumerate() {
            if *a != node {
                continue;
            }
            match state[*b] {
                0 => visit(*b, links, state, back),
                1 => back[k] = true,
                _ => {}
            }
        }
        state[node] = 2;
    }
    let mut state = vec![0u8; nodes];
    let mut back = vec![false; links.len()];
    for node in 0..nodes {
        if state[node] == 0 {
            visit(node, links, &mut state, &mut back);
        }
    }
    back
}

fn dashboard(board: &Dashboard) -> String {
    let mut s = Svg::new();
    let mut y = PAD + 26.0;
    s.text(
        PAD,
        y,
        28.0,
        500,
        INK,
        "start",
        DISPLAY,
        &fit(&board.title, 28.0, W - 2.0 * PAD - 180.0),
    );
    let (state, tone) = &board.state;
    let chip_w = width(state, 14.0) + 44.0;
    let chip_x = W - PAD - chip_w;
    s.stroke_rect(chip_x, y - 24.0, chip_w, 30.0, 15.0, PANEL, RULE);
    s.circle(chip_x + 16.0, y - 9.0, 5.0, tone.colour());
    s.text(chip_x + 28.0, y - 4.0, 14.0, 500, INK, "start", SANS, state);
    if !board.subtitle.is_empty() {
        y += 24.0;
        s.text(
            PAD,
            y,
            14.0,
            400,
            DIM,
            "start",
            SANS,
            &fit(&board.subtitle, 14.0, W - 2.0 * PAD),
        );
    }
    y += 22.0;
    let columns = 4usize;
    let gap = 10.0;
    let tile_w = (W - 2.0 * PAD - gap * (columns as f32 - 1.0)) / columns as f32;
    let tile_h = 78.0;
    for (index, (value, label, tone)) in board.tiles.iter().enumerate() {
        let col = index % columns;
        let row = index / columns;
        let x = PAD + col as f32 * (tile_w + gap);
        let ty = y + row as f32 * (tile_h + gap);
        s.stroke_rect(x, ty, tile_w, tile_h, 10.0, PANEL, RULE);
        s.rect(x, ty + 12.0, 3.0, tile_h - 24.0, 1.5, tone.colour());
        s.text(
            x + 16.0,
            ty + 40.0,
            26.0,
            500,
            INK,
            "start",
            DISPLAY,
            &fit(value, 26.0, tile_w - 24.0),
        );
        s.text(
            x + 16.0,
            ty + 62.0,
            12.0,
            400,
            DIM,
            "start",
            SANS,
            &fit(label, 12.0, tile_w - 24.0),
        );
    }
    y += board.tiles.len().div_ceil(columns) as f32 * (tile_h + gap) + 14.0;
    if !board.rows.is_empty() {
        s.text(
            PAD,
            y + 8.0,
            13.0,
            500,
            DIM,
            "start",
            SANS,
            &board.heading.to_uppercase(),
        );
        y += 22.0;
        for row in board.rows.iter().take(18) {
            s.line(PAD, y, W - PAD, y, RULE, 1.0);
            s.circle(PAD + 6.0, y + 22.0, 5.0, row.tone.colour());
            s.text(
                PAD + 20.0,
                y + 27.0,
                15.0,
                500,
                INK,
                "start",
                SANS,
                &fit(&row.name, 15.0, 230.0),
            );
            s.text(
                PAD + 262.0,
                y + 27.0,
                13.0,
                400,
                DIM,
                "start",
                SANS,
                &fit(&row.detail, 13.0, W - PAD - 262.0 - 150.0),
            );
            let bar_x = W - PAD - 130.0;
            s.rect(bar_x, y + 18.0, 130.0, 8.0, 4.0, SUNK);
            if row.share > 0.0 {
                s.rect(
                    bar_x,
                    y + 18.0,
                    (130.0 * row.share.clamp(0.0, 1.0)).max(8.0),
                    8.0,
                    4.0,
                    row.tone.colour(),
                );
            }
            y += 42.0;
        }
        if board.rows.len() > 18 {
            y += 18.0;
            s.text(
                PAD,
                y,
                13.0,
                400,
                DIM,
                "start",
                SANS,
                &format!("+{} more", board.rows.len() - 18),
            );
        }
    }
    s.height = y + 40.0;
    s.finish()
}

// --------------------------------------------------------------- raster

fn fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            for face in [
                &include_bytes!("../../kaos-system/assets/fonts/contour/plex-sans-regular.ttf")[..],
                &include_bytes!("../../kaos-system/assets/fonts/contour/plex-sans-medium.ttf")[..],
                &include_bytes!("../../kaos-system/assets/fonts/contour/inter-tight-medium.ttf")[..],
                &include_bytes!("../../kaos-system/assets/fonts/contour/plex-mono-regular.ttf")[..],
            ] {
                db.load_font_data(face.to_vec());
            }
            db.set_sans_serif_family(SANS);
            db.set_monospace_family(MONO);
            // Labels in scripts the brand faces lack still need glyphs.
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone()
}

/// Rasterise SVG to PNG at phone resolution.
pub fn rasterise(svg: &str) -> Result<Vec<u8>, String> {
    pixmap(svg)?
        .encode_png()
        .map_err(|e| format!("picture: {e}"))
}

/// The picture as RGBA pixels, for a window to show without a PNG round trip.
/// Every picture is drawn on opaque paper, so premultiplied is plain RGBA.
pub fn rgba(visual: &Visual) -> Result<(usize, usize, Vec<u8>), String> {
    let pixmap = pixmap(&svg(visual))?;
    Ok((
        pixmap.width() as usize,
        pixmap.height() as usize,
        pixmap.data().to_vec(),
    ))
}

fn pixmap(svg: &str) -> Result<tiny_skia::Pixmap, String> {
    let options = usvg::Options {
        fontdb: fonts(),
        font_family: SANS.into(),
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_str(svg, &options).map_err(|e| format!("picture: {e}"))?;
    let size = tree.size();
    // Telegram refuses photos whose sides sum past 10000 px: a tall figure
    // is drawn smaller rather than cut.
    let scale = SCALE.min(9800.0 / (size.width() + size.height()));
    let (w, h) = (
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    );
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("picture is too large")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Ok(pixmap)
}

pub fn png(visual: &Visual) -> Result<Vec<u8>, String> {
    rasterise(&svg(visual))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(source: &str) -> Visual {
        let mut lines = source.lines();
        let lang = lines.next().unwrap().trim_start_matches("```");
        let body: Vec<&str> = lines.filter(|l| *l != "```").collect();
        fenced(lang, &body).unwrap()
    }

    #[test]
    fn the_windows_fence_grammar_reads_the_same_here() {
        let Visual::Chart(chart) =
            read("```chart\ntype: line\ntitle: Spend\nunit: $\nMon: 1.5\nTue: $2,000\n```")
        else {
            panic!()
        };
        assert_eq!(chart.kind, Kind::Line);
        assert_eq!(chart.title, "Spend");
        assert_eq!(
            chart.data,
            vec![("Mon".into(), 1.5), ("Tue".into(), 2000.0)]
        );
        let Visual::Chart(chart) =
            read("```chart\n(type: bar\ntitle: T\nAeons: 1\nArchons: 0)\n```")
        else {
            panic!()
        };
        assert_eq!(chart.data.len(), 2, "a parenthesised spec still reads");
        assert_eq!(
            read("```progress\nTests: 3/4\nDocs: 50%\n```"),
            Visual::Progress {
                title: String::new(),
                rows: vec![
                    ("Tests".into(), 0.75, "3/4".into()),
                    ("Docs".into(), 0.5, "50%".into())
                ]
            }
        );
        assert_eq!(
            read("```tree\n.pleroma/\n├── manifest.rebis\n│   └── org.rebis\n└── tests/\n```"),
            Visual::Tree {
                title: String::new(),
                nodes: vec![
                    (0, ".pleroma/".into()),
                    (1, "manifest.rebis".into()),
                    (2, "org.rebis".into()),
                    (1, "tests/".into())
                ]
            }
        );
        assert_eq!(
            read("```flow\nAbraxas -> Archon: charges\nArchon --> Angel\n```"),
            Visual::Flow {
                title: String::new(),
                edges: vec![
                    ("Abraxas".into(), "Archon".into(), "charges".into()),
                    ("Archon".into(), "Angel".into(), String::new())
                ]
            }
        );
        assert!(fenced("rust", &["fn main() {}"]).is_none());
        assert!(
            fenced("chart", &["nothing here"]).is_none(),
            "an empty chart shows its source"
        );
    }

    #[test]
    fn a_typed_spec_may_be_one_line() {
        let lines = spec_lines("Mon: 3, Tue: 5; Wed: 2");
        assert_eq!(lines, ["Mon: 3", "Tue: 5", "Wed: 2"]);
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let Some(Visual::Chart(chart)) = fenced("pie", &refs) else {
            panic!()
        };
        assert_eq!(chart.kind, Kind::Pie);
        assert_eq!(chart.data.len(), 3);
    }

    #[test]
    fn every_picture_rasterises_with_text() {
        let pictures = [
            read("```chart\ntitle: Tokens by Archon\nunit: tok\nHub: 120000\nShop: 43000\nOps: -2000\nA very long archon name that will be cut: 5\n```"),
            read("```line\ntitle: Turns a day\nMon: 3\nTue: 8\nWed: 5\nThu: 12\n```"),
            read("```pie\ntitle: Spend\nunit: $\nOrigin: 0.42\nLedger: 0.13\nDocs: 0.2\n```"),
            read("```progress\ntitle: Release\nTests: 3/4\nDocs: 100%\nShip: 0/3\n```"),
            read("```tree\nPleroma\n  Origin\n    Hub\n    Shop\n  Ledger\n```"),
            read("```flow\nAbraxas -> Hub: charges\nHub -> Shop\nHub -> Ops: links\nShop -> Hub: reports\n```"),
            Visual::Dashboard(Dashboard {
                title: "Abraxas".into(),
                subtitle: "Primordial · Origin".into(),
                state: ("Working".into(), Tone::Amber),
                tiles: vec![("3".into(), "Archons".into(), Tone::Info), ("1".into(), "Needs you".into(), Tone::Accent)],
                heading: "Archons".into(),
                rows: vec![Row { name: "Hub".into(), detail: "2/3 working".into(), share: 0.66, tone: Tone::Moss }],
            }),
        ];
        for picture in &pictures {
            let svg = svg(picture);
            let png = rasterise(&svg).unwrap_or_else(|e| panic!("{e}\n{svg}"));
            assert_eq!(&png[1..4], b"PNG");
            // Text must have become paths: an SVG with labels but no fonts
            // renders a picture of empty boxes, which is the failure to catch.
            let options = usvg::Options {
                fontdb: fonts(),
                ..usvg::Options::default()
            };
            let tree = usvg::Tree::from_str(&svg, &options).unwrap();
            assert!(has_text(tree.root()), "{}", picture.caption());
            if let Ok(dir) = std::env::var("KAOS_TELEGRAM_SHOTS") {
                std::fs::create_dir_all(&dir).unwrap();
                let name = picture.caption().to_lowercase().replace(' ', "-");
                std::fs::write(format!("{dir}/{name}.png"), &png).unwrap();
            }
        }
    }

    fn has_text(group: &usvg::Group) -> bool {
        group.children().iter().any(|node| match node {
            usvg::Node::Text(text) => !text.flattened().children().is_empty(),
            usvg::Node::Group(group) => has_text(group),
            _ => false,
        })
    }

    #[test]
    fn amounts_read_short() {
        assert_eq!(amount(1234567.0, ""), "1.2M");
        assert_eq!(amount(0.42, "$"), "$0.42");
        assert_eq!(amount(12.0, "%"), "12%");
        assert_eq!(amount(15300.0, "tok"), "15.3K tok");
        assert_eq!(esc("<a & 'b'>"), "&lt;a &amp; &apos;b&apos;&gt;");
    }
}
