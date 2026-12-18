//! The browser: what can be put on a track.
//!
//! Tracks is the Pleroma as an outline. Instruments are the models a voice can
//! think with — pick one, then load it onto the selected Angel or Archon, which
//! casts the Attune rite. Programs are the Rebis an Archon has inscribed and
//! the Angels that run one. Rituals are the saved Rebis this Pleroma can cast,
//! and `{ }` is the imaginary space beside them: the notes and drafts written
//! in those rituals that are held without being cast. Kin is the lineage:
//! who brought forth whom, how deep each sits in the chain of clocks and
//! what time it may bend there, and which Archon stewards the Pleroma.

use eframe::egui;
use egui::{RichText, Vec2};
use kaos_universe::rite::Rite;
use kaos_universe::simulation::Key;

use super::{clip, counted, segmented, Bottom, Shelf};
use crate::multiverse::{tree, Studio};
use crate::theme::{Ink, State};

impl Studio {
    pub(super) fn loom_browser(&mut self, ui: &mut egui::Ui, ink: Ink) {
        ui.label(crate::kit::signpost("Browser", ink));
        ui.add_space(6.0);
        let shelves = [
            (Shelf::Tracks, "Tracks", "Every Aeon, Archon and Angel"),
            (Shelf::Instruments, "Models", "Instruments: the models a voice thinks with"),
            (Shelf::Programs, "Programs", "Rebis programs Archons have inscribed, and the Angels that run them"),
            (Shelf::Rituals, "Rituals", "Saved Rebis this Pleroma can cast"),
            (Shelf::Imaginary, "{ }", "The imaginary space: notes and drafts held without casting, each one dry-run, edited, realized or forgotten"),
            (Shelf::Planes, "✧", "Imaginary planes: forks of the Pleroma where everything runs and nothing is kept"),
            (Shelf::Lineage, "Kin", "The lineage: who brought forth whom, each one's depth and time window, and the steward"),
        ];
        if let Some(shelf) = segmented(ui, ink, &shelves, self.loom.shelf) {
            self.loom.shelf = shelf;
        }
        ui.add_space(8.0);
        match self.loom.shelf {
            Shelf::Tracks => self.loom_strata(ui, ink),
            Shelf::Instruments => self.loom_instruments(ui, ink),
            Shelf::Programs => self.loom_programs(ui, ink),
            Shelf::Rituals => {
                egui::ScrollArea::vertical()
                    .id_salt("loom-rituals")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                        ui.push_id("loom-rituals-body", |ui| self.rituals_tab(ui, ink));
                    });
            }
            // The same instrument as Classic's Imaginary inspector, so both
            // interfaces tend one space.
            Shelf::Imaginary => {
                ui.label(crate::kit::signpost("Imaginary space", ink));
                egui::ScrollArea::vertical()
                    .id_salt("loom-imaginary")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                        ui.push_id("loom-imaginary-body", |ui| self.imaginary_tab(ui, ink));
                    });
            }
            Shelf::Lineage => self.loom_lineage(ui, ink),
            Shelf::Planes => {
                ui.label(crate::kit::signpost("Imaginary planes", ink));
                egui::ScrollArea::vertical()
                    .id_salt("loom-planes")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                        ui.push_id("loom-planes-body", |ui| self.planes_tab(ui, ink));
                    });
            }
        }
    }

    /// Where a loaded instrument goes: the selected Angel, or the Archon
    /// itself (being 0), with the names a person reads.
    fn loom_load_target(&self) -> Option<(String, String, String, String)> {
        match &self.selected {
            Some(Key::Being(god, being)) => {
                let archon = self.loom.model.archon(god)?;
                let angel = archon.angels.iter().find(|a| a.id == *being)?;
                Some((
                    god.clone(),
                    being.to_string(),
                    angel.name.clone(),
                    archon.universe.clone(),
                ))
            }
            Some(Key::God(god)) => {
                let archon = self.loom.model.archon(god)?;
                Some((
                    god.clone(),
                    "0".into(),
                    archon.name.clone(),
                    archon.universe.clone(),
                ))
            }
            _ => None,
        }
    }

    fn loom_instruments(&mut self, ui: &mut egui::Ui, ink: Ink) {
        ui.add(
            egui::TextEdit::singleline(&mut self.loom.instrument_query)
                .id_salt("loom-instrument-search")
                .hint_text("Find a model")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(6.0);
        let target = self.loom_load_target();
        // The load bar sits above the list, so it never scrolls away.
        egui::Frame::none()
            .fill(ink.wash(State::Info))
            .rounding(8.0)
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                match (&target, &self.loom.instrument) {
                    (Some((_, _, name, _)), Some(model)) => {
                        ui.label(
                            RichText::new(format!("Load {} onto {name}", clip(model, 32)))
                                .size(12.5)
                                .color(ink.ink),
                        );
                        ui.label(
                            RichText::new(
                                "Casts Attune: it thinks with this model from its next turn.",
                            )
                            .size(11.0)
                            .color(ink.mid),
                        );
                    }
                    (Some((_, _, name, _)), None) => {
                        ui.label(
                            RichText::new(format!("Pick a model to load onto {name}."))
                                .size(12.5)
                                .color(ink.mid),
                        );
                    }
                    (None, _) => {
                        ui.label(
                            RichText::new(
                                "Select an Angel or an Archon, then pick a model to load onto it.",
                            )
                            .size(12.5)
                            .color(ink.mid),
                        );
                    }
                }
                ui.add_space(4.0);
                let ready = target.is_some() && self.loom.instrument.is_some();
                if ui
                    .add_enabled_ui(ready, |ui| crate::kit::primary(ui, ink, "Load instrument"))
                    .inner
                    .clicked()
                    && ready
                {
                    if let (Some((god, being, name, universe)), Some(model)) =
                        (target.clone(), self.loom.instrument.clone())
                    {
                        self.cast(
                            Rite::Attune {
                                god,
                                being,
                                model: model.clone(),
                            },
                            &universe,
                        );
                        self.landed(format!("{name} attuned to {model}"));
                    }
                }
            });
        ui.add_space(8.0);
        let query = self.loom.instrument_query.trim().to_lowercase();
        let choices: Vec<String> = kaos_agent::provider::model_choices()
            .into_iter()
            .filter(|m| query.is_empty() || m.to_lowercase().contains(&query))
            .collect();
        // How many voices each model already plays.
        let mut playing: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for angel in self.loom.model.angels() {
            *playing.entry(angel.model.as_str()).or_default() += 1;
        }
        let mut picked = None;
        egui::ScrollArea::vertical()
            .id_salt("loom-instruments")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut provider = String::new();
                for model in &choices {
                    let group = model.split(':').next().unwrap_or_default().to_string();
                    if group != provider {
                        ui.add_space(6.0);
                        ui.label(crate::kit::signpost(&group, ink));
                        provider = group;
                    }
                    let chosen = self.loom.instrument.as_deref() == Some(model.as_str());
                    let (rect, response) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 24.0),
                        egui::Sense::click(),
                    );
                    if chosen {
                        ui.painter().rect_filled(rect, 5.0, ink.wash(State::Info));
                    } else if response.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            5.0,
                            crate::theme::blend(ink.chrome, ink.fill, 0.6),
                        );
                    }
                    let short = model
                        .split_once(':')
                        .map_or(model.as_str(), |(_, rest)| rest);
                    ui.painter().text(
                        rect.left_center() + Vec2::new(8.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        clip(short, 30),
                        egui::FontId::proportional(12.5),
                        ink.ink,
                    );
                    if let Some(n) = playing.get(model.as_str()) {
                        ui.painter().text(
                            rect.right_center() - Vec2::new(8.0, 0.0),
                            egui::Align2::RIGHT_CENTER,
                            counted(*n, "voice", "voices"),
                            egui::FontId::monospace(10.0),
                            ink.faint,
                        );
                    }
                    if response.on_hover_text(model).clicked() {
                        picked = Some(model.clone());
                    }
                }
                if choices.is_empty() {
                    ui.label(RichText::new("No model matches.").color(ink.mid));
                }
            });
        if let Some(model) = picked {
            self.loom.instrument = Some(model);
        }
    }

    fn loom_programs(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let mut picked = None;
        egui::ScrollArea::vertical()
            .id_salt("loom-programs")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut any = false;
                for archon in self.loom.model.aeons.iter().flat_map(|aeon| &aeon.archons) {
                    if archon.programs.is_empty() {
                        continue;
                    }
                    any = true;
                    ui.add_space(4.0);
                    if ui.add(egui::Label::new(RichText::new(&archon.name).font(kaos_system::ui::theme::medium(13.0)).color(ink.ink)).sense(egui::Sense::click())).clicked() {
                        picked = Some(archon.key.clone());
                    }
                    for title in archon.programs.iter().rev() {
                        ui.horizontal(|ui| {
                            ui.add_space(10.0);
                            ui.label(RichText::new("◆").size(10.0).color(ink.accent));
                            ui.label(RichText::new(clip(title, 34)).size(12.5).color(ink.mid));
                        });
                    }
                }
                // Angels animated by a program, from the picture of the Pleroma.
                let mut animated: Vec<&tree::Limb> = Vec::new();
                fn walk<'a>(limb: &'a tree::Limb, out: &mut Vec<&'a tree::Limb>) {
                    if limb.program.is_some() {
                        out.push(limb);
                    }
                    for child in &limb.children {
                        walk(child, out);
                    }
                }
                for root in self.grove.roots.iter().filter(|root| root.spot.multiverse == self.open.id) {
                    walk(root, &mut animated);
                }
                if !animated.is_empty() {
                    ui.add_space(10.0);
                    ui.label(crate::kit::signpost("Program Angels", ink));
                    for limb in animated {
                        any = true;
                        let response = ui.add(
                            egui::Label::new(RichText::new(format!("◆ {}", limb.label)).size(12.5).color(if limb.hot { ink.accent } else { ink.secondary }))
                                .sense(egui::Sense::click()),
                        );
                        if response.on_hover_text("Its program and last performance are under Rites").clicked() {
                            picked = limb.spot.key.clone();
                        }
                    }
                }
                if !any {
                    ui.label(RichText::new("No Archon has inscribed a Rebis program yet. Ask Abraxas to write one.").size(12.5).color(ink.mid));
                }
            });
        if let Some(key) = picked {
            let modifiers = ui.input(|i| i.modifiers);
            if !(modifiers.command || modifiers.ctrl || modifiers.shift) {
                self.loom.bottom = if matches!(key, Key::Being(..)) {
                    Bottom::Rites
                } else {
                    Bottom::Devices
                };
            }
            self.loom_pick(key, modifiers);
        }
    }
}

/// One Archon's row in the lineage, laid out before it is drawn.
struct Kin {
    key: Key,
    name: String,
    aeon: String,
    universe: String,
    generation: usize,
    depth: u32,
    window: kaos_universe::time::Window,
    /// "Archon 0.0/Angel 0 · 2h ago", when a being brought it forth.
    begot_by: Option<String>,
    steward: bool,
    picked: bool,
}

impl Studio {
    /// The Kin shelf: every Archon of the Pleroma under the one that
    /// brought it forth, with its depth, its window and the steward star.
    fn loom_lineage(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let root = self.open.root.clone();
        let open = self.open.id.clone();
        self.loom.control.follow(&root, &open, self.wake.as_ref());
        let Some(atlas) = self.loom.atlas.clone() else {
            ui.label(
                RichText::new("Reading the Pleroma's lineage…")
                    .size(12.5)
                    .color(ink.mid),
            );
            return;
        };
        let steward = self.loom.control.steward.clone();
        let now = super::now_ms();
        let ledger = &atlas.sections.lineage;
        // Depth-first from every Archon nobody here brought forth.
        let mut rows: Vec<Kin> = Vec::new();
        let mut stack: Vec<(kaos_universe::atlas::NodeId, usize)> = atlas
            .nodes()
            .iter()
            .filter(|n| {
                n.kind == kaos_universe::atlas::Kind::Archon && atlas.begetter(n.id).is_none()
            })
            .map(|n| (n.id, 0))
            .rev()
            .collect();
        let mut seen = std::collections::HashSet::new();
        while let Some((id, generation)) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let node = atlas.node(id);
            let Some(key) = node.key.clone() else {
                continue;
            };
            let god = node.god.clone().unwrap_or_default();
            let begot_by = ledger
                .iter()
                .rev()
                .find(|b| b.kind == "archon" && b.id == god)
                .map(|b| format!("{} · {}", b.by_name, kaos_universe::chronicle::ago(b.at)));
            let universe = node.aeon.clone().unwrap_or_default();
            let aeon = self
                .loom
                .model
                .aeons
                .iter()
                .find(|a| a.id == universe)
                .map_or_else(|| universe.clone(), |a| a.name.clone());
            rows.push(Kin {
                picked: self.loom.picked.contains(&key),
                key,
                name: node.name.clone(),
                aeon,
                universe,
                generation,
                depth: node.depth,
                window: node.window,
                begot_by,
                steward: steward.as_deref() == Some(god.as_str()),
            });
            for child in atlas.begot(id).into_iter().rev() {
                stack.push((child, generation + 1));
            }
        }
        let begettings = ledger
            .iter()
            .filter(|b| b.kind == "archon" && b.pleroma == open)
            .count();
        ui.label(crate::kit::signpost("Lineage", ink));
        ui.label(
            RichText::new(match &steward {
                Some(god) => format!("★ {} stewards this Pleroma", self.loom.model.archon(god).map_or(god.as_str(), |a| a.name.as_str())),
                None => "No Archon stewards this Pleroma".into(),
            })
            .size(12.0)
            .color(if steward.is_some() { ink.ink } else { ink.mid }),
        )
        .on_hover_text("The steward tends the Pleroma: it hands out work, links Archons and recovers stalled ones. A record, not a gate: Abraxas still speaks to every Archon");
        ui.label(
            RichText::new(format!(
                "{} · {}",
                counted(begettings, "begetting", "begettings"),
                counted(rows.len(), "Archon", "Archons")
            ))
            .font(egui::FontId::monospace(10.5))
            .color(ink.faint),
        );
        ui.add_space(6.0);
        let mut picked: Option<Key> = None;
        let mut steward_of: Option<(String, String, String)> = None;
        egui::ScrollArea::vertical().id_salt("loom-lineage").auto_shrink([false, false]).show(ui, |ui| {
            if rows.is_empty() {
                ui.label(RichText::new("No Archon is here yet.").size(12.5).color(ink.mid));
            }
            for kin in &rows {
                let indent = 14.0 * kin.generation.min(6) as f32;
                let height = if kin.begot_by.is_some() { 58.0 } else { 44.0 };
                let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), egui::Sense::click());
                let p = ui.painter_at(rect);
                let selected = self.selected.as_ref() == Some(&kin.key);
                if kin.picked || selected {
                    p.rect_filled(rect.shrink(1.0), 5.0, ink.wash(State::Info));
                } else if response.hovered() {
                    p.rect_filled(rect.shrink(1.0), 5.0, crate::theme::blend(ink.chrome, ink.fill, 0.6));
                }
                let left = rect.left() + 6.0 + indent;
                if kin.generation > 0 {
                    // The line it descends from: an elbow into the row.
                    let x = left - 8.0;
                    let rule = egui::Stroke::new(1.0, ink.rule);
                    p.line_segment([egui::Pos2::new(x, rect.top()), egui::Pos2::new(x, rect.top() + 14.0)], rule);
                    p.line_segment([egui::Pos2::new(x, rect.top() + 14.0), egui::Pos2::new(left - 2.0, rect.top() + 14.0)], rule);
                }
                // The pick, as a mark and not by colour alone.
                let check = egui::Rect::from_min_size(egui::Pos2::new(left, rect.top() + 7.0), Vec2::splat(12.0));
                if kin.picked {
                    p.rect_filled(check, 2.5, ink.focus());
                    let c = check.center();
                    let tick = egui::Stroke::new(1.6, ink.on_accent());
                    p.line_segment([c + Vec2::new(-3.5, 0.0), c + Vec2::new(-1.0, 3.0)], tick);
                    p.line_segment([c + Vec2::new(-1.0, 3.0), c + Vec2::new(4.0, -3.0)], tick);
                }
                let star = egui::Pos2::new(left + (if kin.picked { 18.0 } else { 0.0 }), rect.top() + 13.0);
                let star_text = if kin.steward { "★" } else { "☆" };
                let star_rect = p.text(star, egui::Align2::LEFT_CENTER, star_text, egui::FontId::proportional(13.0), if kin.steward { ink.warning() } else { ink.faint });
                let name = p.text(
                    egui::Pos2::new(star_rect.right() + 6.0, rect.top() + 13.0),
                    egui::Align2::LEFT_CENTER,
                    clip(&kin.name, 22),
                    kaos_system::ui::theme::medium(12.5),
                    ink.ink,
                );
                p.text(egui::Pos2::new(name.right() + 6.0, rect.top() + 13.0), egui::Align2::LEFT_CENTER, clip(&kin.aeon, 12), egui::FontId::proportional(11.0), ink.faint);
                p.text(
                    egui::Pos2::new(left, rect.top() + 30.0),
                    egui::Align2::LEFT_CENTER,
                    format!("depth {} · {}", kin.depth, super::control::window_words(&kin.window)),
                    egui::FontId::monospace(10.0),
                    if kin.window.open() { ink.mid } else { ink.faint },
                );
                if let Some(by) = &kin.begot_by {
                    p.text(egui::Pos2::new(left, rect.top() + 45.0), egui::Align2::LEFT_CENTER, clip(&format!("begot by {by}"), 40), egui::FontId::proportional(11.0), ink.mid);
                }
                // Make steward, at the right, for every Archon but the steward.
                if !kin.steward {
                    let button = egui::Rect::from_min_size(egui::Pos2::new(rect.right() - 30.0, rect.top() + 4.0), Vec2::new(24.0, 20.0));
                    let hit = ui
                        .interact(button, ui.id().with(("loom-make-steward", &kin.key)), egui::Sense::click())
                        .on_hover_text(format!("Make {} this Pleroma's steward (asks first)", kin.name));
                    if hit.hovered() {
                        p.rect(button, 4.0, ink.fill, egui::Stroke::new(1.0, ink.control()));
                    }
                    p.text(button.center(), egui::Align2::CENTER_CENTER, "★+", egui::FontId::proportional(11.5), if hit.hovered() { ink.ink } else { ink.faint });
                    if hit.clicked() {
                        if let Key::God(god) = &kin.key {
                            steward_of = Some((god.clone(), kin.name.clone(), kin.universe.clone()));
                        }
                    }
                }
                let response = response.on_hover_text(format!(
                    "{}\nDepth {} in the chain of clocks: a being here {}.\n{}Click selects · Ctrl/Shift-click picks",
                    kin.name,
                    kin.depth,
                    super::control::window_words(&kin.window),
                    kin.begot_by.as_ref().map_or(String::new(), |by| format!("Begot by {by}\n")),
                ));
                if response.clicked() {
                    picked = Some(kin.key.clone());
                }
            }
            // What beings here brought forth that is not an Archon.
            let others: Vec<_> = ledger.iter().filter(|b| b.kind != "archon" && b.pleroma == open).collect();
            if !others.is_empty() {
                ui.add_space(8.0);
                ui.label(crate::kit::signpost("Also brought forth", ink));
                for b in others {
                    ui.label(RichText::new(format!("{} {} · by {} · {}", b.kind, b.name, b.by_name, kaos_universe::chronicle::ago(b.at))).size(11.5).color(ink.mid));
                }
            }
            let _ = now;
        });
        if let Some(key) = picked {
            let modifiers = ui.input(|i| i.modifiers);
            self.loom_pick(key, modifiers);
        }
        if let Some((god, name, universe)) = steward_of {
            let rite = Rite::Remember {
                universe: universe.clone(),
                subject: god,
                verb: kaos_universe::steward::VERB.into(),
                object: "pleroma".into(),
                text: format!("{name} is this Pleroma's steward: it tends the Pleroma, and every Archon may still speak to Abraxas."),
            };
            let built = super::control::Built {
                rites: vec![(universe, rite)],
                ..Default::default()
            };
            self.loom_ask_batch(
                format!("Make {name} the steward of {}", self.open.name),
                built,
                super::control::Input::Nothing,
            );
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use kaos_universe::atlas::{Atlas, Inputs, Sections};
    use kaos_universe::dominion::Begetting;

    /// The fixture's clocks with a lineage: `kenoma-0`'s Angel 0 begot
    /// `kenoma-2`, which begot `kenoma-3`; an Aeon was brought forth too.
    pub(crate) fn pin_lineage(studio: &mut Studio) {
        let now = super::super::now_ms() / 60_000 * 60_000;
        let begot =
            |kind: &str, id: &str, name: &str, by_god: &str, by_name: &str, ago: u64| Begetting {
                kind: kind.into(),
                id: id.into(),
                name: name.into(),
                pleroma: studio.open.id.clone(),
                by_god: by_god.into(),
                by_being: "10".into(),
                by_name: by_name.into(),
                at: now - ago * 60_000,
            };
        let lineage = vec![
            begot(
                "archon",
                "kenoma-2",
                "Archon 1.2",
                "kenoma-0",
                "Archon 1.0/Angel 0",
                300,
            ),
            begot(
                "archon",
                "kenoma-3",
                "Archon 1.3",
                "kenoma-2",
                "Archon 1.2/Lead",
                90,
            ),
            begot(
                "aeon",
                "ledger",
                "Ledger",
                "kenoma-0",
                "Archon 1.0/Lead",
                200,
            ),
        ];
        let built = Atlas::build(
            Inputs {
                pleroma: studio.open.clone(),
                universes: studio.universes.iter().map(|(u, _)| u.clone()).collect(),
                gods: studio.world.gods.clone(),
                sections: Sections::of(
                    crate::multiverse::loom::atlas::tests::fixture_time(now),
                    lineage,
                ),
                plane_depth: 0,
            },
            None,
        );
        let loom = &mut studio.loom;
        loom.atlas_reader.pin(&mut loom.atlas, built);
        loom.control.pin(Some("kenoma-0".into()));
    }

    /// What `loom_shots` does for this file's case.
    pub(crate) fn shot(studio: &mut Studio, name: &str, n: usize) {
        match (name, n) {
            ("lineage", 0) => {
                pin_lineage(studio);
                studio.loom.browser = true;
                studio.loom.shelf = Shelf::Lineage;
            }
            ("lineage", 21) => {
                studio.loom.picked = [Key::God("kenoma-3".into()), Key::God("origin-1".into())]
                    .into_iter()
                    .collect();
            }
            _ => {}
        }
    }

    #[test]
    fn the_lineage_reads_depth_by_generation_and_making_a_steward_asks() {
        let store = std::env::temp_dir().join(format!(
            "kaos-loom-lineage-{}-{}",
            std::process::id(),
            super::super::now_ms()
        ));
        std::fs::create_dir_all(&store).unwrap();
        let mut studio = Studio::open_in(store.clone());
        super::super::tests::populate(&mut studio, &store);
        pin_lineage(&mut studio);
        let atlas = studio.loom.atlas.clone().unwrap();
        let depth = |god: &str| atlas.find(&Key::God(god.into())).unwrap().depth;
        assert_eq!(
            (depth("kenoma-0"), depth("kenoma-2"), depth("kenoma-3")),
            (3, 4, 5)
        );
        assert_eq!(
            super::super::control::window_words(
                &atlas.find(&Key::God("kenoma-3".into())).unwrap().window
            ),
            "may set ×1/2–×2, leap 5h"
        );
        let rite = Rite::Remember {
            universe: "kenoma".into(),
            subject: "kenoma-3".into(),
            verb: kaos_universe::steward::VERB.into(),
            object: "pleroma".into(),
            text: String::new(),
        };
        let built = super::super::control::Built {
            rites: vec![("kenoma".into(), rite)],
            ..Default::default()
        };
        studio.loom_ask_batch(
            "Make Archon 1.3 the steward".into(),
            built,
            super::super::control::Input::Nothing,
        );
        assert!(
            studio
                .requests
                .iter()
                .all(|r| !matches!(r, crate::multiverse::Request::Cast(..))),
            "stewardship asks first"
        );
        assert!(matches!(
            studio.ask,
            Some(crate::multiverse::Ask::Batch {
                cover: super::super::control::Cover::Confirm,
                ..
            })
        ));
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }
}
