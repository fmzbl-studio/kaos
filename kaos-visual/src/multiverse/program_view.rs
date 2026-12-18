//! A program Angel's program, drawn as what it does.
//!
//! An Angel animated by a Rebis program (see `kaos_universe::theurgy`)
//! carries its behaviour as code. The card shows that code not as text but as
//! a flow of its operators, top to bottom, each a pill coloured by what it
//! does — so a person can read, at a glance, how the being decides:
//!
//! - **model calls** — `ask`, `judge`, a prose prompt — in the information blue;
//! - **gates** — `%` — in amber, their branches marked *yes* and *no*;
//! - **input** — `(&)`, the charge — in moss;
//! - **rites** — what it does to the Pleroma — in ink;
//! - **structure** — `->` arrows, `=` binds, `$` weaving, `/` routes, `[vote]`
//!   conclaves — quiet, as the joints between the rest.
//!
//! It reads the program with its own small reader of Rebis's surface
//! (parentheses, strings, atoms, quotes), so a program that does not yet
//! parse is still drawn as far as it goes.

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

use crate::theme::Ink;

/// A form of the program.
#[derive(Clone, Debug, PartialEq)]
enum Node {
    Atom(String),
    Text(String),
    List(Vec<Node>),
}

fn read(source: &str) -> Vec<Node> {
    let chars: Vec<char> = source.chars().collect();
    let mut at = 0;
    let mut out = Vec::new();
    while at < chars.len() {
        match form(&chars, &mut at) {
            Some(node) => out.push(node),
            None => at += 1,
        }
    }
    out
}

fn form(chars: &[char], at: &mut usize) -> Option<Node> {
    while *at < chars.len()
        && (chars[*at].is_whitespace() || chars[*at] == '\'' || chars[*at] == ',')
    {
        *at += 1;
    }
    let c = *chars.get(*at)?;
    match c {
        '(' => {
            *at += 1;
            let mut items = Vec::new();
            loop {
                while *at < chars.len() && chars[*at].is_whitespace() {
                    *at += 1;
                }
                match chars.get(*at) {
                    None => break,
                    Some(')') => {
                        *at += 1;
                        break;
                    }
                    Some(_) => match form(chars, at) {
                        Some(node) => items.push(node),
                        None => *at += 1,
                    },
                }
            }
            Some(Node::List(items))
        }
        ')' => None,
        '"' => {
            *at += 1;
            let mut text = String::new();
            while let Some(&c) = chars.get(*at) {
                *at += 1;
                match c {
                    '\\' => {
                        if let Some(&next) = chars.get(*at) {
                            text.push(next);
                            *at += 1;
                        }
                    }
                    '"' => break,
                    c => text.push(c),
                }
            }
            Some(Node::Text(text))
        }
        _ => {
            let mut atom = String::new();
            while let Some(&c) = chars.get(*at) {
                if c.is_whitespace() || c == '(' || c == ')' {
                    break;
                }
                atom.push(c);
                *at += 1;
            }
            Some(Node::Atom(atom))
        }
    }
}

/// What an operator does, for its colour and glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    Think,
    Gate,
    Input,
    Rite,
    Joint,
}

/// One row of the drawing.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    depth: usize,
    /// "yes", "no", "1.", … — how it hangs from the row above.
    edge: String,
    glyph: &'static str,
    title: String,
    detail: String,
    does: Does,
    /// For a model call: the literal text its prompt starts from, which the
    /// question it asked at run time begins with too.
    probe: String,
}

/// The first literal text inside a form: what a prompt is built from.
fn first_text(node: &Node) -> String {
    match node {
        Node::Text(text) => text.clone(),
        Node::Atom(_) => String::new(),
        Node::List(items) => items
            .iter()
            .map(first_text)
            .find(|t| !t.is_empty())
            .unwrap_or_default(),
    }
}

/// Text reduced to what survives weaving: letters and digits, lowercase.
fn normal(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The rites and model calls of the framework, by the name a program calls.
fn thinking(head: &str) -> bool {
    matches!(
        head,
        "ask" | "ask-as" | "judge" | "consensus" | "writ" | "discern" | "staffed"
    )
}

/// A short, readable account of a form's text, for a pill.
fn gist(node: &Node) -> String {
    let text = match node {
        Node::Text(text) => text.clone(),
        Node::Atom(atom) => atom.clone(),
        // Woven text reads as the text: the `$` is how, not what.
        Node::List(items) if matches!(items.first(), Some(Node::Atom(a)) if a == "$") => {
            items[1..].iter().map(gist).collect::<Vec<_>>().join(" ")
        }
        Node::List(items) => items.iter().map(gist).collect::<Vec<_>>().join(" "),
    };
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > 64 {
        format!("{}…", flat.chars().take(63).collect::<String>())
    } else {
        flat
    }
}

fn rows(node: &Node, depth: usize, edge: &str, out: &mut Vec<Row>) {
    let row = |glyph, title: &str, detail: String, does| Row {
        depth,
        edge: edge.to_string(),
        glyph,
        title: title.to_string(),
        detail,
        does,
        probe: if does == Does::Think {
            first_text(node)
        } else {
            String::new()
        },
    };
    match node {
        Node::Text(text) => out.push(row(
            "◇",
            "ask",
            gist(&Node::Text(text.clone())),
            Does::Think,
        )),
        Node::Atom(atom) => out.push(row("·", atom, String::new(), Does::Joint)),
        Node::List(items) => {
            let Some(head) = items.first() else {
                out.push(row("∅", "nothing", String::new(), Does::Joint));
                return;
            };
            let rest = &items[1..];
            let name = match head {
                Node::Atom(atom) => atom.as_str(),
                // A list of forms: a sequence.
                _ => {
                    for (n, item) in items.iter().enumerate() {
                        rows(item, depth, &format!("{}.", n + 1), out);
                    }
                    return;
                }
            };
            match name {
                "%" => {
                    out.push(row(
                        "◆",
                        "gate",
                        rest.first().map(gist).unwrap_or_default(),
                        Does::Gate,
                    ));
                    if let Some(condition) = rest.first() {
                        rows(condition, depth + 1, "if", out);
                    }
                    if let Some(yes) = rest.get(1) {
                        rows(yes, depth + 1, "yes", out);
                    }
                    if let Some(no) = rest.get(2) {
                        rows(no, depth + 1, "no", out);
                    }
                }
                "->" | "<-" => {
                    out.push(row(
                        "↓",
                        "in turn",
                        format!("{} stages", rest.len()),
                        Does::Joint,
                    ));
                    for (n, stage) in rest.iter().enumerate() {
                        rows(stage, depth + 1, &format!("{}.", n + 1), out);
                    }
                }
                "=" => {
                    let bound = rest.first().map(gist).unwrap_or_default();
                    out.push(row(
                        "≔",
                        &format!("let {bound}"),
                        String::new(),
                        Does::Joint,
                    ));
                    if let Some(value) = rest.get(1) {
                        rows(value, depth + 1, "is", out);
                    }
                    if let Some(body) = rest.get(2) {
                        rows(body, depth + 1, "then", out);
                    }
                }
                "&" | "&:" => out.push(row(
                    "⇥",
                    "the charge",
                    rest.first().map(gist).unwrap_or_default(),
                    Does::Input,
                )),
                "$" => out.push(row("∿", "woven", gist(node), Does::Joint)),
                "/" => {
                    out.push(row(
                        "⇢",
                        "on",
                        rest.first().map(gist).unwrap_or_default(),
                        Does::Joint,
                    ));
                    for body in rest.iter().skip(1) {
                        rows(body, depth + 1, "", out);
                    }
                }
                head if head.starts_with('[') => {
                    out.push(row(
                        "⚖",
                        &format!("conclave {head}"),
                        format!("{} voices", rest.len()),
                        Does::Gate,
                    ));
                    for (n, voice) in rest.iter().enumerate() {
                        rows(voice, depth + 1, &format!("{}.", n + 1), out);
                    }
                }
                head if thinking(head) => {
                    out.push(row(
                        "◇",
                        head,
                        rest.iter().map(gist).collect::<Vec<_>>().join(" · "),
                        Does::Think,
                    ));
                }
                head => {
                    // A rite: its first argument is usually the name it acts
                    // on; the rest is what it is given.
                    let detail = rest.iter().map(gist).collect::<Vec<_>>().join(" · ");
                    out.push(row("▣", head, detail, Does::Rite));
                    // Rites with model calls or gates inside show them.
                    for argument in rest {
                        if let Node::List(inner) = argument {
                            if matches!(inner.first(), Some(Node::Atom(a)) if thinking(a) || a == "%" || a == "&")
                            {
                                rows(argument, depth + 1, "", out);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The program as rows, top to bottom.
fn flow(source: &str) -> Vec<Row> {
    let mut out = Vec::new();
    for node in read(source) {
        rows(&node, 0, "", &mut out);
    }
    out
}

/// How many model calls, gates and rites a program has, for its caption.
pub(crate) fn census(source: &str) -> (usize, usize, usize) {
    let rows = flow(source);
    let count = |does| rows.iter().filter(|row| row.does == does).count();
    (count(Does::Think), count(Does::Gate), count(Does::Rite))
}

/// A performance laid over the flow: which questions were asked, in order,
/// and how many of them to show — a replay reveals them one by one.
pub(crate) struct Trace<'a> {
    pub(crate) asked: &'a [(String, String)],
    pub(crate) reveal: usize,
}

/// How a row stood in a performance.
#[derive(Clone, Debug, Default, PartialEq)]
struct Lit {
    /// Asked, as the `n`th question, with this answer.
    fired: Option<(usize, String)>,
    /// On the path the performance took (true), on a branch it did not
    /// take (false), or not decided by a gate (None).
    path: Option<bool>,
}

/// Lay a performance over the rows: each model call matched to the question
/// it asked (by the literal text its prompt starts from, which weaving never
/// changes), each gate's branch lit by its condition's verdict.
fn light(rows: &[Row], trace: &Trace) -> Vec<Lit> {
    let mut lit = vec![Lit::default(); rows.len()];
    let mut used = vec![false; trace.asked.len()];
    for (n, row) in rows.iter().enumerate() {
        if row.does != Does::Think || row.probe.is_empty() {
            continue;
        }
        let probe: String = normal(&row.probe).chars().take(40).collect();
        if probe.is_empty() {
            continue;
        }
        if let Some(k) =
            (0..trace.asked.len()).find(|&k| !used[k] && normal(&trace.asked[k].0).contains(&probe))
        {
            used[k] = true;
            if k < trace.reveal {
                lit[n].fired = Some((k, trace.asked[k].1.clone()));
            }
        }
    }
    // A gate: its condition's verdict chooses the branch.
    for (g, gate) in rows.iter().enumerate() {
        if gate.title != "gate" {
            continue;
        }
        let inside = |i: usize| rows[i].depth > gate.depth;
        let Some(condition) = (g + 1..rows.len())
            .take_while(|&i| inside(i))
            .find(|&i| rows[i].depth == gate.depth + 1 && rows[i].edge == "if")
        else {
            continue;
        };
        let verdict = (condition..rows.len())
            .take_while(|&i| i == condition || rows[i].depth > gate.depth + 1)
            .find_map(|i| lit[i].fired.as_ref())
            .and_then(|(_, answer)| {
                answer
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .find_map(|w| match w {
                        "1" => Some(true),
                        "0" => Some(false),
                        _ => None,
                    })
            });
        let Some(verdict) = verdict else { continue };
        let taken = if verdict { "yes" } else { "no" };
        let mut branch: Option<bool> = None;
        for i in g + 1..rows.len() {
            if !inside(i) {
                break;
            }
            if rows[i].depth == gate.depth + 1 {
                branch = match rows[i].edge.as_str() {
                    "yes" | "no" => Some(rows[i].edge == taken),
                    _ => None,
                };
            }
            if let Some(on) = branch {
                lit[i].path = Some(on);
            }
        }
    }
    lit
}

/// Draw the program's flow into `ui`, at most `most` rows.
pub(crate) fn show(ui: &mut egui::Ui, ink: Ink, source: &str, most: usize, trace: Option<&Trace>) {
    let rows = flow(source);
    let lit = trace.map(|trace| light(&rows, trace));
    let shown = rows.len().min(most);
    let row_h = 22.0;
    let indent = 16.0;
    let width = ui.available_width();
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(width, shown as f32 * row_h + 4.0), Sense::hover());
    let painter = ui.painter_at(rect.expand(2.0));
    let tone = |does: Does| -> Color32 {
        match does {
            Does::Think => ink.focus(),
            Does::Gate => ink.warning(),
            Does::Input => ink.success(),
            Does::Rite => ink.ink,
            Does::Joint => ink.faint,
        }
    };
    let mut anchors: Vec<Pos2> = Vec::new();
    for (n, row) in rows.iter().take(shown).enumerate() {
        let y = rect.top() + n as f32 * row_h + row_h * 0.5;
        let x = rect.left() + 6.0 + row.depth as f32 * indent;
        let dot = Pos2::new(x, y);
        // A connector from the nearest row above at a shallower depth.
        if let Some(parent) = rows[..n].iter().rposition(|above| above.depth < row.depth) {
            let from = anchors[parent];
            painter.line_segment([from, Pos2::new(from.x, y)], Stroke::new(1.0, ink.rule));
            painter.line_segment(
                [Pos2::new(from.x, y), Pos2::new(x - 5.0, y)],
                Stroke::new(1.0, ink.rule),
            );
        }
        anchors.push(dot);
        let state = lit.as_ref().map(|lit| &lit[n]);
        let fired = state.and_then(|state| state.fired.as_ref());
        // With a performance over it, what did not run steps back.
        let dim = state.is_some_and(|state| state.path == Some(false))
            || (state.is_some() && row.does == Does::Think && fired.is_none());
        let colour = if dim {
            tone(row.does).gamma_multiply(0.35)
        } else {
            tone(row.does)
        };
        if fired.is_some() {
            painter.circle_filled(dot, 7.5, colour);
            painter.text(
                dot,
                Align2::CENTER_CENTER,
                row.glyph,
                FontId::proportional(9.5),
                ink.ground,
            );
        } else {
            painter.circle_filled(dot, 7.5, crate::theme::blend(ink.ground, colour, 0.16));
            painter.circle_stroke(dot, 7.5, Stroke::new(1.0, colour));
            painter.text(
                dot,
                Align2::CENTER_CENTER,
                row.glyph,
                FontId::proportional(9.5),
                colour,
            );
        }
        let mut cursor = x + 12.0;
        if !row.edge.is_empty() {
            let edge = painter.text(
                Pos2::new(cursor, y),
                Align2::LEFT_CENTER,
                &row.edge,
                FontId::monospace(10.0),
                ink.faint,
            );
            cursor = edge.right() + 6.0;
        }
        let title = painter.text(
            Pos2::new(cursor, y),
            Align2::LEFT_CENTER,
            &row.title,
            kaos_system::ui::theme::semibold(11.5),
            colour,
        );
        // What it answered, when it fired, in place of what it asks.
        let detail = match fired {
            Some((k, answer)) => {
                format!("#{} → {}", k + 1, answer.lines().next().unwrap_or_default())
            }
            None => row.detail.clone(),
        };
        if !detail.is_empty() {
            let room = (rect.right() - title.right() - 8.0).max(0.0);
            let chars = (room / 6.2) as usize;
            let shown: String = if detail.chars().count() > chars {
                format!(
                    "{}…",
                    detail
                        .chars()
                        .take(chars.saturating_sub(1))
                        .collect::<String>()
                )
            } else {
                detail.clone()
            };
            painter.text(
                Pos2::new(title.right() + 7.0, y),
                Align2::LEFT_CENTER,
                shown,
                FontId::proportional(11.0),
                if fired.is_some() {
                    ink.ink
                } else if dim {
                    ink.faint
                } else {
                    ink.mid
                },
            );
        }
    }
    if rows.len() > shown {
        ui.label(
            egui::RichText::new(format!("… {} more steps", rows.len() - shown))
                .size(10.5)
                .color(ink.faint),
        );
    }
    let _ = Rect::NOTHING;
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRIAGE: &str = r#"(= message (&)
   (% (judge ($ "Is this a bug? " message))
      (= fixer (emanate "Fixer" ($ "Fix: " message))
         (ask ($ "Tell the customer an engineer has it: " message)))
      (ask ($ "Reply to: " message))))"#;

    #[test]
    fn a_program_reads_as_what_it_does() {
        let rows = flow(TRIAGE);
        let titles: Vec<(&str, &str, usize)> = rows
            .iter()
            .map(|row| (row.edge.as_str(), row.title.as_str(), row.depth))
            .collect();
        assert_eq!(titles[0], ("", "let message", 0));
        assert_eq!(titles[1], ("is", "the charge", 1));
        assert_eq!(titles[2], ("then", "gate", 1));
        assert_eq!(titles[3], ("if", "judge", 2));
        assert!(titles.contains(&("yes", "let fixer", 2)));
        assert!(titles.iter().any(|(_, t, _)| *t == "emanate"));
        assert!(titles.contains(&("no", "ask", 2)));
        assert_eq!(census(TRIAGE), (3, 1, 1), "three calls, one gate, one rite");
    }

    #[test]
    fn a_performance_lights_the_path_it_took() {
        let rows = flow(TRIAGE);
        let asked = vec![
            (
                "Is this a bug? The checkout crashes.".to_string(),
                "1".to_string(),
            ),
            (
                "Tell the customer an engineer has it: The checkout crashes.".to_string(),
                "We're on it.".to_string(),
            ),
        ];
        let lit = light(
            &rows,
            &Trace {
                asked: &asked,
                reveal: 2,
            },
        );
        let at = |title: &str, edge: &str| {
            rows.iter()
                .position(|row| row.title == title && row.edge == edge)
                .unwrap_or_else(|| panic!("{title} {edge}: {rows:#?}"))
        };
        assert_eq!(lit[at("judge", "if")].fired.as_ref().map(|f| f.0), Some(0));
        assert_eq!(
            lit[at("let fixer", "yes")].path,
            Some(true),
            "the yes branch ran"
        );
        assert_eq!(
            lit[at("ask", "no")].path,
            Some(false),
            "the no branch did not"
        );
        assert!(lit[at("ask", "no")].fired.is_none());
        // A replay shows one question at a time.
        let first = light(
            &rows,
            &Trace {
                asked: &asked,
                reveal: 1,
            },
        );
        assert_eq!(first.iter().filter(|l| l.fired.is_some()).count(), 1);
    }

    #[test]
    fn a_program_that_does_not_parse_is_drawn_as_far_as_it_goes() {
        let rows = flow(r#"(-> (&) "Classify this." (% (judge "Bug?") "#);
        assert!(rows.iter().any(|row| row.title == "the charge"));
        assert!(rows.iter().any(|row| row.title == "judge"));
    }
}
