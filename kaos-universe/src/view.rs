//! The multiverse in a terminal: `kaos pleroma view` (and `/pleroma view`).
//!
//! One picture of every pattern inside its greater one: the Pleroma and the
//! Logos that generates it — and that it speaks back — then each Aeon as a box
//! holding its Archons, each Archon its court as a tree of Powers and Angels,
//! the syzygies between Aeons, and the imaginary planes: whole Pleromas inside
//! this one, holding planes of their own.

use crate::command::Ink;
use crate::cosmos::{Being, Cosmos, God};
use crate::plane::Plane;
use crate::universes::{Registry, Universe};

/// Beings drawn per Archon before the rest are counted.
const BEINGS: usize = 14;

fn chars(text: &str) -> usize {
    text.chars().count()
}

fn cut(text: &str, width: usize) -> String {
    if chars(text) <= width {
        return text.to_string();
    }
    let kept: String = text.chars().take(width.saturating_sub(1)).collect();
    format!("{kept}…")
}

/// A line of the picture: the plain text that sets its width, and the same
/// text as it is shown (coloured when the terminal wants colour).
struct Line {
    plain: String,
    shown: String,
}

impl Line {
    fn new(ink: Ink, parts: &[(&str, Style)]) -> Self {
        let mut line = Self {
            plain: String::new(),
            shown: String::new(),
        };
        for (text, style) in parts {
            line.plain.push_str(text);
            line.shown.push_str(&match style {
                Style::Plain => (*text).to_string(),
                Style::Title => ink.title(text),
                Style::Strong => ink.strong(text),
                Style::Faint => ink.faint(text),
                Style::Mark => ink.mark(text),
                Style::Warn => ink.warn(text),
            });
        }
        line
    }
}

#[derive(Clone, Copy)]
enum Style {
    Plain,
    Title,
    Strong,
    Faint,
    Mark,
    Warn,
}

/// A box around `lines`, `width` wide in all, titled.
fn framed(out: &mut String, ink: Ink, width: usize, title: &Line, lines: &[Line]) {
    let inner = width.saturating_sub(4);
    let rule = width.saturating_sub(5 + chars(&title.plain));
    out.push_str(&format!(
        "{}{}{}\n",
        ink.faint("╭─ "),
        title.shown,
        ink.faint(&format!(" {}╮", "─".repeat(rule)))
    ));
    for line in lines {
        let (plain, shown) = if chars(&line.plain) > inner {
            let cut = cut(&line.plain, inner);
            (cut.clone(), cut)
        } else {
            (line.plain.clone(), line.shown.clone())
        };
        out.push_str(&format!(
            "{} {}{} {}\n",
            ink.faint("│"),
            shown,
            " ".repeat(inner - chars(&plain)),
            ink.faint("│")
        ));
    }
    out.push_str(&ink.faint(&format!("╰{}╯\n", "─".repeat(width.saturating_sub(2)))));
}

/// A being's glyph and state: what it is, and whether it is at work.
fn being(b: &Being) -> (&'static str, String, Style) {
    let glyph = if b.role == "program" {
        "⬡"
    } else if b.role == "manager" || b.manager.is_none() {
        "◆"
    } else {
        "•"
    };
    let (state, style) = if b.held {
        ("held".to_string(), Style::Warn)
    } else if b.paused {
        ("paused".to_string(), Style::Faint)
    } else if b.runtime_pid.is_some() || b.status == "running" {
        ("at work".to_string(), Style::Mark)
    } else if b.status.is_empty() {
        ("idle".to_string(), Style::Faint)
    } else {
        (b.status.clone(), Style::Faint)
    };
    let state = if b.queued > 0 {
        format!("{state} · {} queued", b.queued)
    } else {
        state
    };
    let state = if b.vigil.is_some() {
        format!("{state} · watched")
    } else {
        state
    };
    (glyph, state, style)
}

/// An Archon's court as a tree: each being under the one that commands it.
fn court(ink: Ink, god: &God, inner: usize, lines: &mut Vec<Line>) {
    let awake = god
        .beings
        .iter()
        .filter(|b| b.runtime_pid.is_some() || b.status == "running")
        .count();
    lines.push(Line::new(
        ink,
        &[
            ("◈ ", Style::Mark),
            (&god.name, Style::Strong),
            (
                &format!(
                    "  {} being(s){}",
                    god.beings.len(),
                    if awake > 0 {
                        format!(" · {awake} at work")
                    } else {
                        String::new()
                    }
                ),
                Style::Faint,
            ),
        ],
    ));
    let mut drawn = 0usize;
    fn walk(
        ink: Ink,
        beings: &[Being],
        parent: Option<u64>,
        prefix: &str,
        inner: usize,
        lines: &mut Vec<Line>,
        drawn: &mut usize,
    ) {
        let children: Vec<&Being> = beings.iter().filter(|b| b.manager == parent).collect();
        for (index, child) in children.iter().enumerate() {
            if *drawn >= BEINGS {
                return;
            }
            *drawn += 1;
            let last = index + 1 == children.len();
            let (glyph, state, style) = being(child);
            let branch = format!("{prefix}{}", if last { "└─ " } else { "├─ " });
            let room = inner.saturating_sub(chars(&branch) + chars(&state) + 6);
            lines.push(Line::new(
                ink,
                &[
                    (&branch, Style::Faint),
                    (glyph, Style::Mark),
                    (" ", Style::Plain),
                    (&cut(&child.name, room), Style::Plain),
                    ("  ", Style::Plain),
                    (&state, style),
                ],
            ));
            let deeper = format!("{prefix}{}", if last { "   " } else { "│  " });
            walk(ink, beings, Some(child.id), &deeper, inner, lines, drawn);
        }
    }
    // Beings whose commander is not in this court still belong to it.
    let ids: Vec<u64> = god.beings.iter().map(|b| b.id).collect();
    let mut beings = god.beings.clone();
    for b in &mut beings {
        if b.manager.is_some_and(|m| !ids.contains(&m)) {
            b.manager = None;
        }
    }
    walk(ink, &beings, None, "  ", inner, lines, &mut drawn);
    if god.beings.len() > drawn {
        lines.push(Line::new(
            ink,
            &[(
                &format!("  … {} more", god.beings.len() - drawn),
                Style::Faint,
            )],
        ));
    }
}

fn aeon(
    out: &mut String,
    ink: Ink,
    width: usize,
    registry: &Registry,
    cosmos: &Cosmos,
    universe: &Universe,
) {
    let fates = crate::law::read(universe).len();
    let mut gods: Vec<&God> = cosmos.in_universe(universe);
    gods.sort_by(|a, b| a.name.cmp(&b.name));
    let title = Line::new(
        ink,
        &[
            ("Aeon ", Style::Faint),
            (&universe.name, Style::Title),
            (
                &format!("  {} Archon(s) · {fates} Fate(s)", gods.len()),
                Style::Faint,
            ),
        ],
    );
    let inner = width.saturating_sub(4);
    let mut lines = Vec::new();
    if gods.is_empty() {
        lines.push(Line::new(ink, &[("no Archons yet", Style::Faint)]));
    }
    for (index, god) in gods.iter().enumerate() {
        if index > 0 {
            lines.push(Line::new(ink, &[("", Style::Plain)]));
        }
        court(ink, god, inner, &mut lines);
    }
    let _ = registry;
    framed(out, ink, width, &title, &lines);
}

fn planes(out: &mut String, ink: Ink) {
    fn walk(out: &mut String, ink: Ink, plane: &Plane, depth: usize) {
        let (aeons, archons, beings) = plane.census();
        let running = plane.running().len();
        let indent = "    ".repeat(depth);
        out.push_str(&format!(
            "  {indent}{} {}  {}\n",
            ink.mark(if depth == 0 { "✧" } else { "↳" }),
            ink.strong(&plane.id),
            ink.faint(&format!(
                "{} · {aeons} Aeon(s) · {archons} Archon(s) · {beings} being(s){}",
                if plane.from == "blank" {
                    "blank"
                } else {
                    "fork"
                },
                if running > 0 {
                    format!(" · {running} running")
                } else {
                    String::new()
                }
            ))
        ));
        for inner in plane.within() {
            walk(out, ink, &inner, depth + 1);
        }
    }
    let all = Plane::all();
    out.push_str(&format!(
        "\n{}\n",
        ink.title("✧ IMAGINARY PLANES — whole Pleromas inside this one")
    ));
    if all.is_empty() {
        out.push_str(&format!(
            "  {}\n",
            ink.faint("none open · (plane \"name\") in a mystery, or `kaos plane open NAME`")
        ));
    }
    for plane in &all {
        walk(out, ink, plane, 0);
    }
}

/// The whole picture, `width` columns wide.
#[must_use]
pub fn render(name: &str, registry: &Registry, cosmos: &Cosmos, ink: Ink, width: usize) -> String {
    let width = width.clamp(60, 160);
    let universes = registry.all();
    let archons: usize = universes.iter().map(|u| cosmos.in_universe(u).len()).sum();
    let beings: usize = universes
        .iter()
        .flat_map(|u| cosmos.in_universe(u))
        .map(|g| g.beings.len())
        .sum();
    let generation = crate::logos::generations(&registry.root)
        .last()
        .map_or(0, |g| g.n);
    let mut out = String::new();
    out.push_str(&format!(
        "\n{} {}  {}\n",
        ink.title("✦"),
        ink.title(&name.to_uppercase()),
        ink.faint(&format!(
            "{} Aeon(s) · {archons} Archon(s) · {beings} being(s) · Logos generation {generation}",
            universes.len()
        ))
    ));
    // The circle: the pattern generates the world, the world speaks the pattern.
    out.push_str(&format!(
        "  {} {} {} {} {}   {}\n\n",
        ink.strong("Logos"),
        ink.faint("──cast──▶"),
        ink.strong("world"),
        ink.faint("──breathe──▶"),
        ink.strong("Logos"),
        ink.faint("the pattern that speaks itself · kaos plane unfold-logos proves it")
    ));
    for universe in &universes {
        aeon(&mut out, ink, width, registry, cosmos, universe);
    }
    let names: std::collections::BTreeMap<String, String> = universes
        .iter()
        .map(|u| (u.id.clone(), u.name.clone()))
        .collect();
    let mut syzygies = Vec::new();
    for universe in &universes {
        for (to, flows) in registry.bonds_from(&universe.id) {
            let flows: Vec<&str> = flows.iter().map(|f| f.label()).collect();
            syzygies.push((
                universe.name.clone(),
                names.get(&to).cloned().unwrap_or(to),
                flows.join(","),
            ));
        }
    }
    if !syzygies.is_empty() {
        out.push_str(&format!(
            "\n{}\n",
            ink.title("↔ SYZYGIES — what reaches whom")
        ));
        for (from, to, flows) in syzygies {
            out.push_str(&format!(
                "  {} {} {}  {}\n",
                ink.strong(&from),
                ink.faint("◀──"),
                ink.strong(&to),
                ink.faint(&flows)
            ));
        }
    }
    planes(&mut out, ink);
    out.push_str(&format!(
        "\n  {}\n",
        ink.faint(
            "◆ commands · • works · ⬡ runs a program · ◈ Archon · ✧ plane · ↳ plane within a plane"
        )
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_hold_their_width_and_the_circle_is_drawn() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-view-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        let mut registry = Registry::open_in(&dir.join(".universe")).unwrap();
        registry.create("ledger", "Ledger").unwrap();
        let cosmos = Cosmos::read_in(&dir, &registry);
        let text = render("Fixture", &registry, &cosmos, Ink::plain(), 80);
        assert!(text.contains("Logos ──cast──▶ world ──breathe──▶ Logos"));
        assert!(text.contains("Aeon Ledger"));
        for line in text
            .lines()
            .filter(|l| l.starts_with('│') || l.starts_with('╭') || l.starts_with('╰'))
        {
            assert_eq!(line.chars().count(), 80, "{line:?}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
