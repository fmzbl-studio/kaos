//! The Matrix: the inspector tab that shows the Pleroma as the Rebis it is
//! (its Logos), alive.
//!
//! Four views, one at a time. **Program** is the current program — every Aeon, Fate,
//! Archon, Angel and living program of the open Pleroma, in the framework's
//! own words — or any kept generation of it; **What changed** is what that
//! generation changed. **Generations** is how the program has evolved: one line per change, what
//! changed and when, newest first. **Living** is the part of it that runs: the
//! geneses the Demiurge evaluates and the program Angels, with the lineage of
//! every program that has rewritten itself.
//!
//! The reader thread speaks the Logos on its slow beat (see
//! [`kaos_universe::logos::breathe`]), so a change anywhere in the Pleroma —
//! by a person, Abraxas, a genesis, a performance or an evolution — shows up
//! here as a new generation within a few seconds, whether or not a
//! background Demiurge is running.

use std::path::PathBuf;

use eframe::egui;
use kaos_universe::cosmos::Cosmos;
use kaos_universe::logos::{self, Change, Generation, Kind, Logos};
use kaos_universe::universes::Registry;

use crate::theme::Ink;

/// One program Angel's evolution, as the Living panel shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Lineage {
    /// "Aeon/Archon/Angel", the path its part has in the Logos.
    pub(crate) path: String,
    /// `(generation, at, reason)`, oldest first. Empty when it never evolved.
    pub(crate) generations: Vec<(u64, u64, String)>,
    /// How many performances are kept for it, and the last thing it said.
    pub(crate) performed: usize,
    pub(crate) said: Option<String>,
}

/// What a reading brings back about the Logos.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    pub(crate) logos: Logos,
    pub(crate) generations: Vec<Generation>,
    pub(crate) lineages: Vec<Lineage>,
    pub(crate) root: PathBuf,
}

/// Speak the open Pleroma, keep a generation if it changed, and gather what
/// the face shows. Runs on the reader thread.
pub(crate) fn read(name: &str, registry: &Registry, world: &Cosmos) -> Option<Seen> {
    let (logos, _) =
        logos::breathe(name, registry, world, &kaos_universe::host::running()).ok()?;
    let generations = logos::generations(&registry.root);
    let names: std::collections::BTreeMap<String, String> =
        registry.all().into_iter().map(|u| (u.id, u.name)).collect();
    let mut lineages = Vec::new();
    for god in &world.gods {
        let aeon = names.get(&god.universe).cloned().unwrap_or_default();
        for being in god.beings.iter().filter(|b| b.role == "program") {
            let generations = kaos_universe::theurgy::lineage(&god.root, &being.name)
                .iter()
                .filter_map(|line| {
                    Some((
                        line["generation"].as_u64()?,
                        line["at"].as_u64().unwrap_or(0),
                        line["reason"].as_str().unwrap_or_default().to_string(),
                    ))
                })
                .collect();
            let performed = std::fs::read_to_string(kaos_universe::theurgy::performances_of(
                &god.root,
                &being.name,
            ))
            .map(|text| text.lines().count())
            .unwrap_or(0);
            let said = kaos_universe::theurgy::latest(&god.root, &being.name)
                .and_then(|last| last["said"].as_str().map(str::to_string));
            lineages.push(Lineage {
                path: format!("{aeon}/{}/{}", god.name, being.name),
                generations,
                performed,
                said,
            });
        }
    }
    Some(Seen {
        logos,
        generations,
        lineages,
        root: registry.root.clone(),
    })
}

/// How the program is shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Mode {
    #[default]
    Source,
    Changes,
    Generations,
    Living,
}

/// The face's own state.
#[derive(Default)]
pub(crate) struct View {
    pub(crate) seen: Option<Seen>,
    /// A kept generation being read, or `None` to follow the living one.
    pick: Option<u64>,
    /// The picked generation's text and the one before it, read once.
    picked: Option<(u64, String, String)>,
    mode: Mode,
    /// Only parts of this kind are outlined, when set.
    filter: Option<Kind>,
    /// The lines of the part last chosen in the outline.
    focus: Option<(usize, usize)>,
    /// A line to bring into view on the next frame.
    scroll_to: Option<usize>,
}

impl View {
    /// Take a fresh reading. A generation being read stays picked.
    pub(crate) fn adopt(&mut self, seen: Seen) {
        self.seen = Some(seen);
    }

    /// The text being shown and the text it is compared with.
    fn texts(&mut self) -> Option<(u64, String, String)> {
        let seen = self.seen.as_ref()?;
        let latest = seen.generations.last().map_or(0, |g| g.n);
        let n = self.pick.unwrap_or(latest);
        if self.picked.as_ref().is_some_and(|(at, ..)| *at == n) {
            return self.picked.clone();
        }
        let now = if self.pick.is_none() {
            seen.logos.source.clone()
        } else {
            logos::source_of(&seen.root, n)?
        };
        let before = logos::source_of(&seen.root, n.saturating_sub(1)).unwrap_or_default();
        self.picked = Some((n, now, before));
        self.picked.clone()
    }

    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, ink: Ink, pleroma: &str) {
        if self.seen.is_none() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                crate::kit::spinner(ui);
                ui.label(egui::RichText::new("Speaking the Matrix…").color(ink.faint));
            });
            return;
        }
        // A new living generation replaces the cached text of the latest.
        if self.pick.is_none() {
            let live = self
                .seen
                .as_ref()
                .map(|s| s.generations.last().map_or(0, |g| g.n));
            if self.picked.as_ref().map(|(n, ..)| *n) != live {
                self.picked = None;
            }
        }
        self.strip(ui, ink, pleroma);
        ui.separator();
        match self.mode {
            Mode::Source | Mode::Changes => self.program_panel(ui, ink),
            Mode::Generations => {
                egui::ScrollArea::vertical()
                    .id_salt("matrix-generations")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.generations_panel(ui, ink));
            }
            Mode::Living => {
                egui::ScrollArea::vertical()
                    .id_salt("matrix-living")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.living_panel(ui, ink));
            }
        }
    }

    /// The lines above the view: which Pleroma, which generation, and which
    /// of the four views is showing. Narrow enough for the inspector.
    fn strip(&mut self, ui: &mut egui::Ui, ink: Ink, pleroma: &str) {
        let Some(seen) = &self.seen else { return };
        let latest = seen.generations.last().cloned();
        let mut mode = self.mode;
        let mut follow = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::kit::title(
                &format!("The Matrix of {pleroma}"),
                ink,
                16.0,
            ));
            if let Some(latest) = &latest {
                let text = match self.pick {
                    Some(n) if n != latest.n => format!("reading generation {n} of {}", latest.n),
                    _ => format!(
                        "generation {} · {} lines · changed {}",
                        latest.n,
                        latest.lines,
                        crate::home::ago(latest.at)
                    ),
                };
                ui.label(egui::RichText::new(text).size(11.0).color(ink.faint));
            }
            if self.pick.is_some() && ui.link("follow the living program").clicked() {
                follow = true;
            }
        });
        ui.label(
            egui::RichText::new(
                "This Pleroma as the Rebis program that brings it forth. The Demiurge speaks it \
                 again on every pass; every change is a generation, and living programs are \
                 performed and evolve.",
            )
            .size(11.0)
            .color(ink.mid),
        );
        ui.horizontal_wrapped(|ui| {
            for (value, label) in [
                (Mode::Source, "Program".to_string()),
                (Mode::Changes, "What changed".to_string()),
                (
                    Mode::Generations,
                    format!("Generations {}", seen.generations.len()),
                ),
                (Mode::Living, "Living".to_string()),
            ] {
                if ui.selectable_label(mode == value, label).clicked() {
                    mode = value;
                }
            }
        });
        self.mode = mode;
        if follow {
            self.pick = None;
            self.picked = None;
        }
    }

    /// The kinds of thing in the program, as chips that narrow the outline.
    fn census_chips(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let Some(seen) = &self.seen else { return };
        let census = seen.logos.census();
        let mut filter = self.filter;
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(
                    filter.is_none(),
                    format!("all {}", seen.logos.distinct().len()),
                )
                .clicked()
            {
                filter = None;
            }
            for (kind, count) in &census {
                let label = format!("{} {}", count, kind.label().to_lowercase());
                let text = if kind.lives() {
                    egui::RichText::new(label).color(ink.accent)
                } else {
                    egui::RichText::new(label)
                };
                if ui.selectable_label(filter == Some(*kind), text).clicked() {
                    filter = if filter == Some(*kind) {
                        None
                    } else {
                        Some(*kind)
                    };
                }
            }
        });
        self.filter = filter;
    }

    /// The program itself, or what its generation changed.
    fn program_panel(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let Some((n, now, before)) = self.texts() else {
            ui.label(egui::RichText::new("That generation is no longer kept.").color(ink.faint));
            return;
        };
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let row = ui.fonts(|f| f.row_height(&font)) + 1.0;
        // Rows are painted edge to edge; the scroll area counts spacing too.
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = egui::ScrollArea::both()
            .id_salt(("matrix-program", self.mode == Mode::Changes))
            .auto_shrink([false, false]);
        if let Some(line) = self.scroll_to.take() {
            area = area.vertical_scroll_offset((line as f32 * row - 3.0 * row).max(0.0));
        }
        match self.mode {
            Mode::Source => {
                let lines: Vec<&str> = now.lines().collect();
                let focus = if self.pick.is_none() {
                    self.focus
                } else {
                    None
                };
                let width = lines.len().to_string().len();
                area.show_rows(ui, row, lines.len(), |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for at in range {
                        let lit = focus.is_some_and(|(a, b)| at >= a && at < b);
                        paint_line(ui, ink, at, width, lines[at], lit, None);
                    }
                });
            }
            Mode::Changes | Mode::Generations | Mode::Living => {
                let diff = logos::diff(&before, &now);
                let changed = diff.iter().filter(|(c, _)| *c != Change::Same).count();
                ui.label(
                    egui::RichText::new(format!(
                        "generation {n} against {} · {changed} lines changed",
                        n.saturating_sub(1)
                    ))
                    .size(11.0)
                    .color(ink.faint),
                );
                // Unchanged runs fold to their edges, as a review does.
                let mut shown: Vec<(Option<Change>, &str)> = Vec::new();
                let near = |at: usize| {
                    diff[at.saturating_sub(2)..(at + 3).min(diff.len())]
                        .iter()
                        .any(|(c, _)| *c != Change::Same)
                };
                let mut skipped = 0;
                for (at, (change, line)) in diff.iter().enumerate() {
                    if *change == Change::Same && !near(at) {
                        skipped += 1;
                        continue;
                    }
                    if skipped > 0 {
                        shown.push((None, ""));
                        skipped = 0;
                    }
                    shown.push((Some(*change), line));
                }
                if skipped > 0 {
                    shown.push((None, ""));
                }
                area.show_rows(ui, row, shown.len(), |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for at in range {
                        let (change, line) = shown[at];
                        match change {
                            None => paint_line(ui, ink, at, 0, "⋯", false, Some(Change::Same)),
                            Some(change) => paint_line(ui, ink, at, 0, line, false, Some(change)),
                        }
                    }
                });
            }
        }
    }

    /// How the program has changed, newest first; a click reads that
    /// generation.
    fn generations_panel(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let Some(seen) = &self.seen else { return };
        let latest = seen.generations.last().map_or(0, |g| g.n);
        let mut pick = None;
        for generation in seen.generations.iter().rev() {
            let current = self.pick.unwrap_or(latest) == generation.n;
            let head = format!(
                "gen {} · +{} −{} · {}",
                generation.n,
                generation.added,
                generation.removed,
                crate::home::ago(generation.at)
            );
            let response =
                ui.selectable_label(current, egui::RichText::new(head).strong().size(12.0));
            if response.clicked() {
                pick = Some(generation.n);
            }
            for cause in generation.cause.iter().take(4) {
                let tone = match cause.chars().next() {
                    Some('+') => ink.accent,
                    Some('−') => ink.danger,
                    _ => ink.secondary,
                };
                ui.label(
                    egui::RichText::new(format!("   {cause}"))
                        .size(11.0)
                        .color(tone),
                );
            }
            if generation.cause.len() > 4 {
                ui.label(
                    egui::RichText::new(format!("   and {} more", generation.cause.len() - 4))
                        .size(11.0)
                        .color(ink.faint),
                );
            }
            ui.add_space(4.0);
        }
        if let Some(n) = pick {
            self.pick = (n != latest).then_some(n);
            self.picked = None;
            self.mode = Mode::Changes;
        }
    }

    /// What runs: the living parts, each program Angel with the generations
    /// its program has gone through, then the outline of everything else.
    fn living_panel(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let Some(seen) = &self.seen else { return };
        let mut go: Option<(usize, usize)> = None;
        crate::kit::section(ui, ink, "Living", "performed by the Demiurge");
        let living: Vec<_> = seen.logos.parts.iter().filter(|p| p.kind.lives()).collect();
        if living.is_empty() {
            ui.label(
                egui::RichText::new(
                    "Nothing here runs yet. A genesis, a ritual or an Angel animated by a program \
                     (animate …) is living code.",
                )
                .size(11.0)
                .color(ink.faint),
            );
        }
        for part in living {
            if ui
                .link(
                    egui::RichText::new(format!("● {} {}", part.kind.label(), part.path))
                        .color(ink.accent),
                )
                .clicked()
            {
                go = Some(part.lines);
            }
            if part.kind == Kind::Program {
                if let Some(lineage) = seen.lineages.iter().find(|l| l.path == part.path) {
                    let generation = lineage.generations.last().map_or(1, |g| g.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "   program generation {generation} · {} performance{} kept",
                            lineage.performed,
                            if lineage.performed == 1 { "" } else { "s" }
                        ))
                        .size(11.0)
                        .color(ink.faint),
                    );
                    for (n, at, reason) in lineage.generations.iter().rev().take(3) {
                        let when = if *at == 0 {
                            "as animated".to_string()
                        } else {
                            crate::home::ago(*at)
                        };
                        ui.label(
                            egui::RichText::new(format!("   ↳ gen {n} · {when} · {reason}"))
                                .size(11.0)
                                .color(ink.secondary),
                        );
                    }
                    if let Some(said) = &lineage.said {
                        let said: String = said.chars().take(140).collect();
                        ui.label(
                            egui::RichText::new(format!("   last said: {said}"))
                                .size(11.0)
                                .italics()
                                .color(ink.mid),
                        );
                    }
                }
            }
        }
        crate::kit::section(ui, ink, "Outline", "click to find it in the program");
        self.census_chips(ui, ink);
        let Some(seen) = &self.seen else { return };
        for part in seen
            .logos
            .distinct()
            .into_iter()
            .filter(|p| self.filter.is_none_or(|kind| p.kind == kind))
        {
            let depth = part.path.matches('/').count().min(3);
            let text = format!(
                "{}{} {}",
                "  ".repeat(depth),
                part.kind.label(),
                part.path.rsplit('/').next().unwrap_or(&part.path)
            );
            let tone = if part.kind.lives() {
                ink.accent
            } else {
                ink.ink
            };
            if ui
                .selectable_label(
                    self.focus == Some(part.lines),
                    egui::RichText::new(text).size(11.5).color(tone),
                )
                .on_hover_text(&part.path)
                .clicked()
            {
                go = Some(part.lines);
            }
        }
        if let Some(lines) = go {
            self.focus = Some(lines);
            self.scroll_to = Some(lines.0);
            self.pick = None;
            self.picked = None;
            self.mode = Mode::Source;
        }
    }
}

/// One line of the program: its number, its Rebis colouring, and — in a
/// difference — whether it came or went. Painted into one row of exactly
/// `row` height, so a long program reads as code, not as a list of widgets.
fn paint_line(
    ui: &mut egui::Ui,
    ink: Ink,
    at: usize,
    width: usize,
    line: &str,
    lit: bool,
    change: Option<Change>,
) {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let row = ui.fonts(|f| f.row_height(&font)) + 1.0;
    let (gutter, tone) = match change {
        Some(Change::Added) => ("+".to_string(), ink.accent),
        Some(Change::Removed) => ("−".to_string(), ink.danger),
        Some(Change::Same) => (" ".to_string(), ink.faint),
        None => (format!("{:>width$}", at + 1), ink.faint),
    };
    let job = crate::rebis_layout_job(line, ink, font.size, &|_| false, None);
    let galley = ui.fonts(|f| f.layout_job(job));
    let number = ui.fonts(|f| f.layout_no_wrap(gutter, font.clone(), tone));
    let gap = 10.0;
    let wide = number.size().x + gap + galley.size().x + 8.0;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(wide.max(ui.available_width()), row),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    if lit || matches!(change, Some(Change::Added | Change::Removed)) {
        let wash = if lit { ink.secondary } else { tone };
        painter.rect_filled(rect, 0.0, wash.gamma_multiply(0.10));
    }
    let top = rect.top() + (row - galley.size().y) * 0.5;
    painter.galley(egui::pos2(rect.left(), top), number.clone(), tone);
    let x = rect.left() + number.size().x + gap;
    painter.galley(egui::pos2(x, top), galley.clone(), ink.ink);
    if change == Some(Change::Removed) {
        painter.hline(
            x..=x + galley.size().x,
            rect.center().y,
            egui::Stroke::new(1.0, ink.danger.gamma_multiply(0.5)),
        );
    }
}
