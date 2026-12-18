//! What a mind writes, set as a page: Markdown made into structure, and a few
//! fenced blocks made into pictures.
//!
//! Abraxas is told to answer in this shape (see its role), so the chat reads
//! like a well-set document rather than a terminal: headings rank, lists
//! indent, a table is a table, a callout stands out on its wash, code sits on
//! its own plane. And where numbers or structure are the point, a fenced block
//! draws them:
//!
//! ````text
//! ```chart            bar (default) or line; `label: value` per line
//! type: bar
//! title: Spend by Aeon
//! Origin: 0.42
//! Ledger: 0.13
//! ```
//! ```progress         `label: done/total` or `label: 60%`
//! ```tree             an indented outline, drawn with its branches
//! ```flow             `A -> B` or `A -> B: why`, drawn as boxes and arrows
//! ````
//!
//! Everything else is Contour: ink for type, the information blue for data,
//! hairlines to group, washes for states.

use eframe::egui;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

use crate::theme::{Ink, State};

/// A block of the page.
#[derive(Clone, Debug, PartialEq)]
enum Block {
    Heading(u8, String),
    Paragraph(String),
    /// Items: how deep, a task's tick if it is one, the text.
    List {
        ordered: bool,
        items: Vec<(usize, Option<bool>, String)>,
    },
    Callout {
        state: State,
        title: String,
        body: String,
    },
    Code {
        lang: String,
        body: String,
    },
    Table {
        head: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Rule,
    Chart(Chart),
    Progress(Vec<(String, f32, String)>),
    Tree(Vec<(usize, String)>),
    Flow(Vec<(String, String, String)>),
}

#[derive(Clone, Debug, PartialEq)]
struct Chart {
    line: bool,
    title: String,
    unit: String,
    data: Vec<(String, f64)>,
}

/// Pretty mode: whether chats are set by this renderer, with its pictures,
/// or by the plain one. One setting for every chat in the app, saved as
/// `KAOS_PRETTY` (on unless it says otherwise), read once and then kept here
/// so a frame never touches the config file.
static PRETTY: std::sync::OnceLock<std::sync::atomic::AtomicBool> = std::sync::OnceLock::new();

fn pretty_cell() -> &'static std::sync::atomic::AtomicBool {
    PRETTY.get_or_init(|| {
        let on = kaos_core::config::setting("KAOS_PRETTY").is_none_or(|value| {
            !matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "off" | "no"
            )
        });
        std::sync::atomic::AtomicBool::new(on)
    })
}

/// Whether chats are in pretty mode.
pub(crate) fn pretty() -> bool {
    pretty_cell().load(std::sync::atomic::Ordering::Relaxed)
}

/// Turn pretty mode on or off, everywhere at once, and keep it.
pub(crate) fn set_pretty(on: bool) {
    pretty_cell().store(on, std::sync::atomic::Ordering::Relaxed);
    let _ = kaos_core::config::set_value("KAOS_PRETTY", if on { "1" } else { "0" });
}

/// Set the mode for a measurement, without saving it.
#[cfg(test)]
pub(crate) fn set_pretty_for_test(on: bool) {
    pretty_cell().store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The "Pretty mode" tickbox every chat carries.
pub(crate) fn toggle(ui: &mut Ui) {
    let mut on = pretty();
    if ui
        .checkbox(&mut on, "Pretty mode")
        .on_hover_text(
            "Set answers as a page — headings, tables, callouts, and charts, progress bars, trees and flows drawn from fenced blocks. Off shows them plainly. Applies to every chat.",
        )
        .changed()
    {
        set_pretty(on);
    }
}

#[derive(Default)]
struct Parser;
impl egui::util::cache::ComputerMut<&str, std::sync::Arc<Vec<Block>>> for Parser {
    fn compute(&mut self, text: &str) -> std::sync::Arc<Vec<Block>> {
        std::sync::Arc::new(parse(text))
    }
}
type Parsed = egui::util::cache::FrameCache<std::sync::Arc<Vec<Block>>, Parser>;

/// Parse unchanged messages once, and lay out only the visible portion of a
/// long answer. Off-screen paragraphs should not stall an arriving message.
pub(crate) fn show(ui: &mut Ui, k: Ink, text: &str) {
    let blocks = ui
        .ctx()
        .memory_mut(|memory| memory.caches.cache::<Parsed>().get(text));
    ui.spacing_mut().item_spacing.y = 6.0;
    let paint = |ui: &mut Ui, n| {
        ui.push_id(("prose", n), |ui| draw(ui, k, &blocks[n]));
    };
    if blocks.len() < 24 {
        for n in 0..blocks.len() {
            paint(ui, n);
        }
    } else {
        let width = ui.available_width();
        let content = crate::lazy::key_of(text);
        crate::lazy::rows(
            ui,
            "prose-blocks",
            blocks.len(),
            |n| crate::lazy::key_of((content, n)),
            |n| estimate(&blocks[n], width),
            paint,
        );
    }
}

fn estimate(block: &Block, width: f32) -> f32 {
    match block {
        Block::Paragraph(text) | Block::Heading(_, text) => {
            crate::lazy::estimate_len(text.len(), width)
        }
        Block::Code { body, .. } => body.lines().count() as f32 * 18.0 + 40.0,
        Block::List { items, .. } => items.len() as f32 * 26.0,
        Block::Table { rows, .. } => (rows.len() + 1) as f32 * 28.0,
        Block::Callout { body, .. } => crate::lazy::estimate_len(body.len(), width) + 40.0,
        Block::Rule => 12.0,
        _ => 250.0,
    }
}

fn parse(text: &str) -> Vec<Block> {
    let lines: Vec<&str> = text.lines().collect();
    let mut blocks = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    let flush = |paragraph: &mut Vec<&str>, blocks: &mut Vec<Block>| {
        if !paragraph.is_empty() {
            blocks.push(Block::Paragraph(paragraph.join(" ")));
            paragraph.clear();
        }
    };
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end();
        let trimmed = line.trim_start();
        // A fence: code, or one of the pictures.
        if let Some(lang) = trimmed.strip_prefix("```") {
            flush(&mut paragraph, &mut blocks);
            let lang = lang.trim().to_lowercase();
            let mut body = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                body.push(lines[i]);
                i += 1;
            }
            i += 1;
            blocks.push(fenced(&lang, &body));
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut paragraph, &mut blocks);
            i += 1;
            continue;
        }
        if matches!(trimmed, "---" | "***" | "___") {
            flush(&mut paragraph, &mut blocks);
            blocks.push(Block::Rule);
            i += 1;
            continue;
        }
        if let Some((level, rest)) = heading(trimmed) {
            flush(&mut paragraph, &mut blocks);
            blocks.push(Block::Heading(level, rest.to_string()));
            i += 1;
            continue;
        }
        // A table: a row of cells over a row of dashes.
        if trimmed.contains('|') && lines.get(i + 1).is_some_and(|next| separator(next)) {
            flush(&mut paragraph, &mut blocks);
            let head = cells(trimmed);
            let mut rows = Vec::new();
            i += 2;
            while i < lines.len() && lines[i].contains('|') && !lines[i].trim().is_empty() {
                rows.push(cells(lines[i]));
                i += 1;
            }
            blocks.push(Block::Table { head, rows });
            continue;
        }
        if trimmed.starts_with('>') {
            flush(&mut paragraph, &mut blocks);
            let mut quoted = Vec::new();
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                quoted.push(lines[i].trim_start()[1..].trim().to_string());
                i += 1;
            }
            blocks.push(callout(&quoted));
            continue;
        }
        if item(line).is_some() {
            flush(&mut paragraph, &mut blocks);
            let ordered = item(line).is_some_and(|(_, ordered, _)| ordered);
            let mut items = Vec::new();
            while i < lines.len() {
                let Some((depth, _, text)) = item(lines[i]) else {
                    // A wrapped continuation of the item above.
                    let next = lines[i].trim();
                    if !next.is_empty() && lines[i].starts_with("  ") && heading(next).is_none() {
                        if let Some((_, _, last)) = items.last_mut() {
                            let last: &mut String = last;
                            last.push(' ');
                            last.push_str(next);
                        }
                        i += 1;
                        continue;
                    }
                    break;
                };
                let (tick, text) = task(&text);
                items.push((depth, tick, text));
                i += 1;
            }
            blocks.push(Block::List { ordered, items });
            continue;
        }
        paragraph.push(trimmed);
        i += 1;
    }
    flush(&mut paragraph, &mut blocks);
    blocks
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    (1..=4).contains(&hashes).then(|| {
        line[hashes..]
            .strip_prefix(' ')
            .map(|rest| (hashes as u8, rest.trim()))
    })?
}

/// A list item: its depth, whether it is numbered, its text.
fn item(line: &str) -> Option<(usize, bool, String)> {
    let indent = line.len() - line.trim_start().len();
    let body = line.trim_start();
    let depth = indent / 2;
    if let Some(rest) = body
        .strip_prefix("- ")
        .or_else(|| body.strip_prefix("* "))
        .or_else(|| body.strip_prefix("+ "))
    {
        return Some((depth, false, rest.to_string()));
    }
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && digits < 4 {
        if let Some(rest) = body[digits..]
            .strip_prefix(". ")
            .or_else(|| body[digits..].strip_prefix(") "))
        {
            return Some((depth, true, rest.to_string()));
        }
    }
    None
}

fn task(text: &str) -> (Option<bool>, String) {
    for (mark, done) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
        if let Some(rest) = text.strip_prefix(mark) {
            return (Some(done), rest.to_string());
        }
    }
    (None, text.to_string())
}

fn separator(line: &str) -> bool {
    let cells = cells(line);
    cells.len() > 1
        && cells.iter().all(|cell| {
            let dashes = cell.trim_matches(':');
            dashes.len() >= 3 && dashes.chars().all(|c| c == '-')
        })
}

fn cells(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect()
}

/// A quote, or — when it opens with `[!NOTE]` or `**Warning:**` — a callout.
fn callout(quoted: &[String]) -> Block {
    let first = quoted.first().cloned().unwrap_or_default();
    let kinds: [(&str, State, &str); 8] = [
        ("note", State::Info, "Note"),
        ("info", State::Info, "Note"),
        ("tip", State::Success, "Tip"),
        ("done", State::Success, "Done"),
        ("success", State::Success, "Done"),
        ("warning", State::Warning, "Warning"),
        ("important", State::Warning, "Important"),
        ("caution", State::Danger, "Caution"),
    ];
    let lower = first.to_lowercase();
    for (word, state, title) in kinds {
        let marked = [
            format!("[!{word}]"),
            format!("**{word}:**"),
            format!("**{word}**:"),
            format!("{word}:"),
        ];
        if let Some(mark) = marked.iter().find(|mark| lower.starts_with(mark.as_str())) {
            let rest = first[mark.len()..].trim().to_string();
            let body = std::iter::once(rest)
                .chain(quoted[1..].iter().cloned())
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            return Block::Callout {
                state,
                title: title.into(),
                body,
            };
        }
    }
    Block::Callout {
        state: State::Accent,
        title: String::new(),
        body: quoted.join(" "),
    }
}

fn fenced(lang: &str, body: &[&str]) -> Block {
    match lang {
        "chart" | "bar" | "line" => Block::Chart(chart(lang, body)),
        "progress" => Block::Progress(
            body.iter()
                .filter_map(|line| {
                    let (label, value) = line.rsplit_once(':')?;
                    let value = value.trim();
                    let share = if let Some(pct) = value.strip_suffix('%') {
                        pct.trim().parse::<f32>().ok()? / 100.0
                    } else if let Some((done, total)) = value.split_once('/') {
                        let total = total.trim().parse::<f32>().ok()?;
                        (total > 0.0)
                            .then(|| done.trim().parse::<f32>().ok().map(|d| d / total))??
                    } else {
                        value.parse::<f32>().ok()?
                    };
                    Some((
                        label.trim().to_string(),
                        share.clamp(0.0, 1.0),
                        value.to_string(),
                    ))
                })
                .collect(),
        ),
        "tree" => Block::Tree(
            body.iter()
                .filter(|line| !line.trim().is_empty())
                .map(|line| tree_line(line))
                .collect(),
        ),
        "flow" | "graph" | "mermaid" => Block::Flow(
            body.iter()
                .filter_map(|line| {
                    let line = line.trim().trim_end_matches(';');
                    let (from, rest) = line.split_once("->").or_else(|| line.split_once("-->"))?;
                    let rest = rest.trim_start_matches('>');
                    let (to, why) = rest.split_once(':').unwrap_or((rest, ""));
                    let clean = |s: &str| {
                        s.trim()
                            .trim_matches(|c: char| "[](){}\"".contains(c))
                            .to_string()
                    };
                    let (from, to) = (clean(from), clean(to));
                    (!from.is_empty() && !to.is_empty()).then(|| (from, to, why.trim().to_string()))
                })
                .collect(),
        ),
        _ => Block::Code {
            lang: lang.to_string(),
            body: body.join("\n"),
        },
    }
}

/// One row of a tree: its depth and its label. Two ways of writing depth are
/// read: indentation (two spaces a level, with or without list bullets), and
/// the box-drawn branches a `tree` command prints (`├── `, `│   └── `), four
/// columns a level.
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

fn chart(lang: &str, body: &[&str]) -> Chart {
    let mut chart = Chart {
        line: lang == "line",
        title: String::new(),
        unit: String::new(),
        data: Vec::new(),
    };
    for line in body {
        // Tolerant of a spec written inside parentheses or as a list.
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
            "type" => chart.line = value.eq_ignore_ascii_case("line"),
            "title" => chart.title = value.to_string(),
            "unit" => chart.unit = value.to_string(),
            _ => {
                let number = value
                    .trim_start_matches(['$', '€', '£'])
                    .trim_end_matches(['%', 's'])
                    .replace(',', "");
                if let Ok(number) = number.trim().parse::<f64>() {
                    chart.data.push((key.to_string(), number));
                }
            }
        }
    }
    chart
}

// ------------------------------------------------------------------ drawing

fn draw(ui: &mut Ui, k: Ink, block: &Block) {
    match block {
        Block::Heading(level, text) => {
            let (size, colour) = match level {
                1 => (20.0, k.ink),
                2 => (17.0, k.ink),
                3 => (14.5, k.ink),
                _ => (13.0, k.mid),
            };
            ui.add_space(if *level <= 2 { 8.0 } else { 4.0 });
            ui.label(
                RichText::new(text)
                    .font(kaos_system::ui::theme::semibold(size))
                    .color(colour),
            );
            if *level == 1 {
                crate::kit::rule(ui, k);
            }
        }
        // A paragraph with a link keeps it clickable.
        Block::Paragraph(text) if text.contains("](http") || text.contains("](mailto:") => {
            crate::god::render::inline(ui, text, k, 14.0);
        }
        Block::Paragraph(text) => {
            ui.label(inline(ui, k, text, 14.0, k.ink));
        }
        Block::List { ordered, items } => {
            let mut number = [0usize; 8];
            for (depth, tick, text) in items {
                let depth = (*depth).min(7);
                number[depth] += 1;
                for deeper in number.iter_mut().skip(depth + 1) {
                    *deeper = 0;
                }
                ui.horizontal_top(|ui| {
                    ui.add_space(4.0 + depth as f32 * 18.0);
                    let marker = match tick {
                        Some(true) => RichText::new("☑").color(k.success()),
                        Some(false) => RichText::new("☐").color(k.faint),
                        None if *ordered => {
                            RichText::new(format!("{}.", number[depth])).color(k.faint)
                        }
                        None => RichText::new(if depth == 0 { "•" } else { "◦" }).color(k.faint),
                    };
                    ui.add_sized(Vec2::new(16.0, 18.0), egui::Label::new(marker.size(13.5)));
                    let colour = if *tick == Some(true) { k.mid } else { k.ink };
                    ui.label(inline(ui, k, text, 14.0, colour));
                });
            }
        }
        Block::Callout { state, title, body } => {
            egui::Frame::none()
                .fill(k.wash(*state))
                .rounding(6.0)
                .inner_margin(egui::Margin::symmetric(12.0, 9.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if !title.is_empty() {
                        ui.label(
                            RichText::new(title)
                                .font(kaos_system::ui::theme::semibold(12.5))
                                .color(k.state(*state)),
                        );
                    }
                    ui.label(inline(ui, k, body, 13.5, k.ink));
                });
        }
        // Rebis is painted in its own syntax roles, folded, as everywhere.
        Block::Code { lang, body } if lang == "rebis" => crate::paint_rebis_panel(ui, body, k),
        Block::Code { lang, body } => code(ui, k, lang, body),
        Block::Table { head, rows } => table(ui, k, head, rows),
        Block::Rule => crate::kit::rule(ui, k),
        Block::Chart(chart) => {
            if chart.line {
                line_chart(ui, k, chart);
            } else {
                bar_chart(ui, k, chart);
            }
        }
        Block::Progress(rows) => progress(ui, k, rows),
        Block::Tree(nodes) => tree(ui, k, nodes),
        Block::Flow(edges) => flow(ui, k, edges),
    }
}

/// A run of text with its inline marks: **strong**, *emphasis*, `code`,
/// ~~struck~~ and [links](…).
fn inline(ui: &Ui, k: Ink, text: &str, size: f32, colour: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = ui.available_width();
    let plain = TextFormat {
        font_id: FontId::proportional(size),
        color: colour,
        ..Default::default()
    };
    let mut strong = false;
    let mut emphasis = false;
    let mut struck = false;
    let mut rest = text;
    let mut run = String::new();
    let format = |strong: bool, emphasis: bool, struck: bool| {
        let mut format = plain.clone();
        if strong {
            format.font_id = kaos_system::ui::theme::semibold(size);
        }
        if emphasis {
            format.italics = true;
        }
        if struck {
            format.strikethrough = Stroke::new(1.0, k.faint);
            format.color = k.mid;
        }
        format
    };
    let flush = |job: &mut LayoutJob, run: &mut String, f: TextFormat| {
        if !run.is_empty() {
            job.append(run, 0.0, f);
            run.clear();
        }
    };
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("**") || rest.starts_with("__") {
            flush(&mut job, &mut run, format(strong, emphasis, struck));
            strong = !strong;
            rest = &rest[2..];
        } else if rest.starts_with("~~") {
            flush(&mut job, &mut run, format(strong, emphasis, struck));
            struck = !struck;
            rest = &rest[2..];
        } else if c == '*' && rest[1..].contains('*') {
            flush(&mut job, &mut run, format(strong, emphasis, struck));
            emphasis = !emphasis;
            rest = &rest[1..];
        } else if c == '`' {
            if let Some(end) = rest[1..].find('`') {
                flush(&mut job, &mut run, format(strong, emphasis, struck));
                job.append(
                    &rest[1..=end],
                    0.0,
                    TextFormat {
                        font_id: FontId::monospace(size - 1.5),
                        color: k.ink,
                        background: k.wash(State::Info),
                        ..Default::default()
                    },
                );
                rest = &rest[end + 2..];
            } else {
                run.push(c);
                rest = &rest[1..];
            }
        } else if c == '[' {
            let link = rest.find("](").and_then(|mid| {
                let end = rest[mid..].find(')')? + mid;
                Some((mid, end))
            });
            if let Some((mid, end)) = link {
                flush(&mut job, &mut run, format(strong, emphasis, struck));
                let mut f = format(strong, emphasis, struck);
                f.color = k.focus();
                f.underline = Stroke::new(1.0, k.focus());
                job.append(&rest[1..mid], 0.0, f);
                rest = &rest[end + 1..];
            } else {
                run.push(c);
                rest = &rest[1..];
            }
        } else {
            run.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    flush(&mut job, &mut run, format(strong, emphasis, struck));
    job
}

fn code(ui: &mut Ui, k: Ink, lang: &str, body: &str) {
    egui::Frame::none()
        .fill(crate::theme::blend(k.ground, k.ink, 0.05))
        .stroke(Stroke::new(1.0, k.rule))
        .rounding(6.0)
        .inner_margin(egui::Margin::symmetric(12.0, 9.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !lang.is_empty() {
                ui.label(crate::kit::signpost(lang, k));
            }
            egui::ScrollArea::horizontal()
                .id_salt("code")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(body).monospace().size(12.5).color(k.ink))
                            .extend(),
                    );
                });
        });
}

fn table(ui: &mut Ui, k: Ink, head: &[String], rows: &[Vec<String>]) {
    let columns = head.len().max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let numeric: Vec<bool> = (0..columns)
        .map(|c| {
            rows.iter().all(|row| {
                row.get(c).is_none_or(|cell| {
                    cell.trim_start_matches(['$', '€', '-', '+'])
                        .trim_end_matches(['%', 's', 'k', 'K', 'M'])
                        .replace(',', "")
                        .trim()
                        .parse::<f64>()
                        .is_ok()
                        || cell.is_empty()
                })
            }) && !rows.is_empty()
        })
        .collect();
    egui::Frame::none()
        .stroke(Stroke::new(1.0, k.rule))
        .rounding(6.0)
        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
        .show(ui, |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("table")
                .auto_shrink([true, true])
                .show(ui, |ui| {
                    egui::Grid::new("grid")
                        .spacing(Vec2::new(18.0, 7.0))
                        .striped(false)
                        .show(ui, |ui| {
                            for (c, cell) in head.iter().enumerate() {
                                let text = RichText::new(cell)
                                    .font(kaos_system::ui::theme::semibold(12.5))
                                    .color(k.mid);
                                if numeric.get(c).copied().unwrap_or(false) {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| ui.add(egui::Label::new(text).extend()),
                                    );
                                } else {
                                    ui.add(egui::Label::new(text).extend());
                                }
                            }
                            ui.end_row();
                            for row in rows {
                                for c in 0..columns {
                                    let cell = row.get(c).map_or("", String::as_str);
                                    // A cell sizes to its text; a table
                                    // wider than the page scrolls sideways.
                                    let mut job = inline(ui, k, cell, 13.0, k.ink);
                                    job.wrap.max_width = f32::INFINITY;
                                    if numeric.get(c).copied().unwrap_or(false) {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| ui.add(egui::Label::new(job).extend()),
                                        );
                                    } else {
                                        ui.add(egui::Label::new(job).extend());
                                    }
                                }
                                ui.end_row();
                            }
                        });
                });
        });
}

fn figure(ui: &mut Ui, k: Ink, title: &str, height: f32) -> (Rect, egui::Painter) {
    if !title.is_empty() {
        ui.label(crate::kit::signpost(title, k));
    }
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    (rect, ui.painter_at(rect.expand(2.0)))
}

fn amount(value: f64, unit: &str) -> String {
    let body = if value.abs() >= 1000.0 {
        format!("{:.1}k", value / 1000.0)
    } else if value.fract().abs() < 1e-9 {
        format!("{value:.0}")
    } else {
        format!("{value:.2}")
    };
    match unit {
        "$" | "€" | "£" => format!("{unit}{body}"),
        "" => body,
        unit => format!("{body} {unit}"),
    }
}

fn bar_chart(ui: &mut Ui, k: Ink, chart: &Chart) {
    if chart.data.is_empty() {
        return;
    }
    let max = chart
        .data
        .iter()
        .map(|(_, v)| v.abs())
        .fold(0.0_f64, f64::max)
        .max(f64::EPSILON);
    let row = 22.0;
    let height = chart.data.len() as f32 * row;
    let (rect, painter) = figure(ui, k, &chart.title, height);
    let font = FontId::proportional(12.5);
    let label_width = chart
        .data
        .iter()
        .map(|(label, _)| {
            painter
                .layout_no_wrap(label.clone(), font.clone(), k.ink)
                .size()
                .x
        })
        .fold(0.0_f32, f32::max)
        .min(rect.width() * 0.35)
        + 12.0;
    let value_width = 64.0;
    let track = (rect.width() - label_width - value_width).max(40.0);
    let top = chart
        .data
        .iter()
        .enumerate()
        .max_by(|a, b| a.1 .1.total_cmp(&b.1 .1))
        .map(|(n, _)| n);
    for (n, (label, value)) in chart.data.iter().enumerate() {
        let y = rect.top() + n as f32 * row + row * 0.5;
        painter.text(
            Pos2::new(rect.left() + label_width - 12.0, y),
            Align2::RIGHT_CENTER,
            label,
            font.clone(),
            k.mid,
        );
        let left = rect.left() + label_width;
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(left, y - 1.0), Vec2::new(track, 2.0)),
            1.0,
            k.rule,
        );
        let width = (value.abs() / max) as f32 * track;
        let colour = if Some(n) == top {
            k.focus()
        } else {
            crate::theme::blend(k.ground, k.focus(), 0.55)
        };
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(left, y - 6.0), Vec2::new(width.max(2.0), 12.0)),
            3.0,
            colour,
        );
        painter.text(
            Pos2::new(left + width + 8.0, y),
            Align2::LEFT_CENTER,
            amount(*value, &chart.unit),
            FontId::monospace(11.5),
            k.ink,
        );
    }
}

fn line_chart(ui: &mut Ui, k: Ink, chart: &Chart) {
    if chart.data.len() < 2 {
        bar_chart(ui, k, chart);
        return;
    }
    let (rect, painter) = figure(ui, k, &chart.title, 150.0);
    let plot = Rect::from_min_max(
        rect.min + Vec2::new(44.0, 6.0),
        rect.max - Vec2::new(8.0, 22.0),
    );
    let (lo, hi) = chart
        .data
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), (_, v)| {
            (lo.min(*v), hi.max(*v))
        });
    let span = (hi - lo).max(f64::EPSILON);
    let point = |n: usize, v: f64| {
        Pos2::new(
            plot.left() + plot.width() * n as f32 / (chart.data.len() - 1) as f32,
            plot.bottom() - plot.height() * ((v - lo) / span) as f32,
        )
    };
    for share in [0.0, 0.5, 1.0] {
        let y = plot.bottom() - plot.height() * share;
        painter.hline(plot.x_range(), y, Stroke::new(1.0, k.rule));
        painter.text(
            Pos2::new(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            amount(lo + span * f64::from(share), &chart.unit),
            FontId::monospace(10.5),
            k.faint,
        );
    }
    let points: Vec<Pos2> = chart
        .data
        .iter()
        .enumerate()
        .map(|(n, (_, v))| point(n, *v))
        .collect();
    let mut area = points.clone();
    area.push(Pos2::new(plot.right(), plot.bottom()));
    area.push(Pos2::new(plot.left(), plot.bottom()));
    painter.add(egui::Shape::line(
        points.clone(),
        Stroke::new(2.0, k.focus()),
    ));
    for p in &points {
        painter.circle_filled(*p, 2.6, k.focus());
    }
    let every = (chart.data.len() / 6).max(1);
    for (n, (label, _)) in chart.data.iter().enumerate() {
        if n % every == 0 || n == chart.data.len() - 1 {
            painter.text(
                Pos2::new(points[n].x, plot.bottom() + 6.0),
                Align2::CENTER_TOP,
                label,
                FontId::proportional(10.5),
                k.faint,
            );
        }
    }
}

fn progress(ui: &mut Ui, k: Ink, rows: &[(String, f32, String)]) {
    for (label, share, said) in rows {
        ui.horizontal(|ui| {
            ui.add_sized(
                Vec2::new(150.0, 18.0),
                egui::Label::new(RichText::new(label).size(13.0).color(k.mid)).truncate(),
            );
            let (rect, _) = ui.allocate_exact_size(
                Vec2::new((ui.available_width() - 70.0).max(60.0), 8.0),
                Sense::hover(),
            );
            ui.painter().rect_filled(rect, 4.0, k.rule);
            let colour = if *share >= 0.999 {
                k.success()
            } else {
                k.focus()
            };
            ui.painter().rect_filled(
                Rect::from_min_size(rect.min, Vec2::new(rect.width() * share, rect.height())),
                4.0,
                colour,
            );
            ui.label(RichText::new(said).monospace().size(11.5).color(k.ink));
        });
    }
}

fn tree(ui: &mut Ui, k: Ink, nodes: &[(usize, String)]) {
    // Each row's branch: for every level above it, whether a later sibling
    // still hangs from that level (a │), then its own ├ or └.
    let mut text = String::new();
    for (n, (depth, label)) in nodes.iter().enumerate() {
        let later = |level: usize| {
            nodes[n + 1..]
                .iter()
                .take_while(|(d, _)| *d >= level)
                .any(|(d, _)| *d == level)
        };
        for level in 1..*depth {
            text.push_str(if later(level) { "│  " } else { "   " });
        }
        if *depth > 0 {
            text.push_str(if later(*depth) { "├─ " } else { "└─ " });
        }
        text.push_str(label);
        text.push('\n');
    }
    egui::Frame::none()
        .inner_margin(egui::Margin::symmetric(4.0, 2.0))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text.trim_end())
                    .monospace()
                    .size(12.5)
                    .color(k.ink),
            );
        });
}

/// `A -> B` edges as boxes and arrows, in rows by how far from a source.
fn flow(ui: &mut Ui, k: Ink, edges: &[(String, String, String)]) {
    let mut nodes: Vec<String> = Vec::new();
    for (from, to, _) in edges {
        for name in [from, to] {
            if !nodes.contains(name) {
                nodes.push(name.clone());
            }
        }
    }
    if nodes.is_empty() {
        return;
    }
    let index = |name: &str| nodes.iter().position(|n| n == name).unwrap_or(0);
    // Longest path from any source; a cycle stops growing after n passes.
    let mut row = vec![0usize; nodes.len()];
    for _ in 0..nodes.len() {
        for (from, to, _) in edges {
            let (a, b) = (index(from), index(to));
            if a != b && row[b] < row[a] + 1 && row[a] + 1 < nodes.len() {
                row[b] = row[a] + 1;
            }
        }
    }
    let rows = row.iter().max().copied().unwrap_or(0) + 1;
    let (box_h, gap) = (30.0, 34.0);
    let height = rows as f32 * box_h + (rows - 1) as f32 * gap;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(rect.expand(4.0));
    let font = FontId::proportional(12.5);
    let mut boxes = vec![Rect::NOTHING; nodes.len()];
    for r in 0..rows {
        let members: Vec<usize> = (0..nodes.len()).filter(|&n| row[n] == r).collect();
        let widths: Vec<f32> = members
            .iter()
            .map(|&n| {
                (painter
                    .layout_no_wrap(nodes[n].clone(), font.clone(), k.ink)
                    .size()
                    .x
                    + 22.0)
                    .min(rect.width() / members.len() as f32 - 10.0)
            })
            .collect();
        let total: f32 = widths.iter().sum::<f32>() + (members.len() - 1) as f32 * 14.0;
        let mut x = rect.center().x - total * 0.5;
        let y = rect.top() + r as f32 * (box_h + gap);
        for (&n, w) in members.iter().zip(widths) {
            boxes[n] = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, box_h));
            x += w + 14.0;
        }
    }
    for (from, to, why) in edges {
        let (a, b) = (boxes[index(from)], boxes[index(to)]);
        let (start, end) = if b.top() > a.bottom() {
            (a.center_bottom(), b.center_top())
        } else {
            (a.right_center(), b.left_center())
        };
        painter.line_segment([start, end], Stroke::new(1.2, k.control()));
        let dir = (end - start).normalized();
        let side = Vec2::new(-dir.y, dir.x) * 4.0;
        painter.add(egui::Shape::convex_polygon(
            vec![end, end - dir * 8.0 + side, end - dir * 8.0 - side],
            k.control(),
            Stroke::NONE,
        ));
        if !why.is_empty() {
            painter.text(
                start + (end - start) * 0.5 + Vec2::new(6.0, 0.0),
                Align2::LEFT_CENTER,
                why,
                FontId::proportional(10.5),
                k.faint,
            );
        }
    }
    for (n, name) in nodes.iter().enumerate() {
        let r = boxes[n];
        painter.rect(r, 6.0, k.fill, Stroke::new(1.0, k.control()));
        painter.text(r.center(), Align2::CENTER_CENTER, name, font.clone(), k.ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_answers_reuse_parsing_and_only_lay_out_visible_blocks() {
        let ctx = crate::test_context();
        let text = (0..2000)
            .map(|n| format!("Paragraph {n} with some **evidence**.\n\n"))
            .collect::<String>();
        let first = ctx.memory_mut(|memory| memory.caches.cache::<Parsed>().get(text.as_str()));
        let second = ctx.memory_mut(|memory| memory.caches.cache::<Parsed>().get(text.as_str()));
        assert!(std::sync::Arc::ptr_eq(&first, &second));
        let mut bottom_offset = 0.0;
        for bottom in [false, true] {
            let mut output = None;
            for _ in 0..5 {
                output = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(320.0, 400.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let scroll = egui::ScrollArea::vertical();
                            let scroll = if bottom {
                                scroll.vertical_scroll_offset(bottom_offset)
                            } else {
                                scroll
                            };
                            let shown = scroll.show(ui, |ui| show(ui, Ink::in_mode(false), &text));
                            bottom_offset =
                                (shown.content_size.y - shown.inner_rect.height()).max(0.0);
                        });
                    },
                ));
            }
            let texts: Vec<_> = output
                .as_ref()
                .unwrap()
                .shapes
                .iter()
                .filter_map(|shape| {
                    if let egui::Shape::Text(text) = &shape.shape {
                        Some(text.galley.text())
                    } else {
                        None
                    }
                })
                .collect();
            assert!(
                texts.len() < 100,
                "only visible blocks are drawn: {}",
                texts.len()
            );
            let expected = if bottom {
                "Paragraph 1999"
            } else {
                "Paragraph 0"
            };
            assert!(
                texts.iter().any(|text| text.contains(expected)),
                "{expected} must stay reachable: {texts:?}"
            );
        }
    }

    #[test]
    fn markdown_becomes_structure() {
        let blocks = parse(
            "# Plan\n\nIt is **ready** now.\n\n- one\n  - two\n- [x] done\n\n1. first\n2. second\n\n| Aeon | Spend |\n|---|---:|\n| Origin | 0.42 |\n\n> [!WARNING] careful\n> here\n\n```rust\nfn x() {}\n```\n---",
        );
        assert_eq!(blocks[0], Block::Heading(1, "Plan".into()));
        assert_eq!(blocks[1], Block::Paragraph("It is **ready** now.".into()));
        assert_eq!(
            blocks[2],
            Block::List {
                ordered: false,
                items: vec![
                    (0, None, "one".into()),
                    (1, None, "two".into()),
                    (0, Some(true), "done".into())
                ]
            }
        );
        assert!(matches!(&blocks[3], Block::List { ordered: true, items } if items.len() == 2));
        assert!(
            matches!(&blocks[4], Block::Table { head, rows } if head.len() == 2 && rows.len() == 1)
        );
        assert_eq!(
            blocks[5],
            Block::Callout {
                state: State::Warning,
                title: "Warning".into(),
                body: "careful here".into()
            }
        );
        assert!(matches!(&blocks[6], Block::Code { lang, .. } if lang == "rust"));
        assert_eq!(blocks[7], Block::Rule);
    }

    #[test]
    fn fences_become_pictures() {
        let blocks = parse(
            "```chart\ntype: line\ntitle: Spend\nunit: $\nMon: 1.5\nTue: $2,000\n```\n```progress\nTests: 3/4\nDocs: 50%\n```\n```tree\nPleroma\n  Origin\n    Archon\n  Ledger\n```\n```flow\nAbraxas -> Archon: charges\nArchon -> Angel\n```",
        );
        assert_eq!(
            blocks[0],
            Block::Chart(Chart {
                line: true,
                title: "Spend".into(),
                unit: "$".into(),
                data: vec![("Mon".into(), 1.5), ("Tue".into(), 2000.0)],
            })
        );
        assert_eq!(
            parse("```tree\n.pleroma/\n├── manifest.rebis\n├── modules/\n│   └── bookshop/\n│       └── org.rebis\n└── tests/\n```")[0],
            Block::Tree(vec![
                (0, ".pleroma/".into()),
                (1, "manifest.rebis".into()),
                (1, "modules/".into()),
                (2, "bookshop/".into()),
                (3, "org.rebis".into()),
                (1, "tests/".into())
            ]),
            "a tree drawn with branches keeps its depth"
        );
        assert_eq!(
            parse("```chart\n(type: bar\ntitle: T\nAeons: 1\nArchons: 0)\n```")[0],
            Block::Chart(Chart {
                line: false,
                title: "T".into(),
                unit: String::new(),
                data: vec![("Aeons".into(), 1.0), ("Archons".into(), 0.0)],
            }),
            "a spec written in parentheses still reads"
        );
        assert_eq!(
            blocks[1],
            Block::Progress(vec![
                ("Tests".into(), 0.75, "3/4".into()),
                ("Docs".into(), 0.5, "50%".into())
            ])
        );
        assert_eq!(
            blocks[2],
            Block::Tree(vec![
                (0, "Pleroma".into()),
                (1, "Origin".into()),
                (2, "Archon".into()),
                (1, "Ledger".into())
            ])
        );
        assert_eq!(
            blocks[3],
            Block::Flow(vec![
                ("Abraxas".into(), "Archon".into(), "charges".into()),
                ("Archon".into(), "Angel".into(), String::new())
            ])
        );
    }

    /// Pretty mode is the difference between a chart drawn and a chart's
    /// source shown: every chat goes through `god::render::text`, and that
    /// is where the mode is honoured.
    #[test]
    fn pretty_mode_draws_what_plain_mode_shows_as_source() {
        let answer = "```chart\nOrigin: 0.42\nLedger: 0.13\n```";
        let texts = |pretty: bool| {
            let ctx = crate::test_context();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        crate::god::render::text_as(ui, answer, Ink::in_mode(true), pretty)
                    });
                },
            );
            let mut found = String::new();
            for clipped in &output.shapes {
                if let egui::Shape::Text(text) = &clipped.shape {
                    found.push_str(text.galley.text());
                    found.push('\n');
                }
            }
            found
        };
        let (pretty, plain) = (texts(true), texts(false));
        assert!(
            pretty.contains("$0.42") || pretty.contains("0.42"),
            "{pretty}"
        );
        assert!(
            !pretty.contains("Origin: 0.42"),
            "drawn, not listed: {pretty}"
        );
        assert!(
            plain.contains("Origin: 0.42"),
            "plain shows the source: {plain}"
        );
    }

    /// Every kind of block draws, in both modes, at a narrow and a wide width.
    #[test]
    fn every_block_draws() {
        let text = "# H\n\n**b** *i* `c` ~~s~~ [l](u)\n\n- a\n  - b\n\n| a | 1 |\n|---|---|\n| b | 2 |\n\n> note: n\n\n```chart\na: 1\nb: 2\n```\n```line\na: 1\nb: 3\nc: 2\n```\n```progress\nx: 1/2\n```\n```tree\nr\n  c\n```\n```flow\na -> b\nb -> a\n```\n```sh\nls\n```";
        for light in [true, false] {
            for width in [320.0, 900.0] {
                let ctx = crate::test_context();
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(width, 1600.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| show(ui, Ink::in_mode(light), text));
                    },
                );
            }
        }
    }
}
