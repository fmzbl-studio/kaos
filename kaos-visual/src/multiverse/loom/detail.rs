//! The panel under the main area: what the selection is made of.
//!
//! *Devices* is a track's chain, left to right as signal flows: the instrument
//! (the model its lead thinks with, swappable in place), its Rebis programs,
//! the Fates that bind it (Decree…, Repeal), the hint shots Sophia grants it
//! (Grant…, Withhold) — both read from the Atlas, so from disk only when their
//! files move — and what came out of it lately. *Clip* is one turn and
//! its controls. *Events* is the chronicle in the time selection — or in view
//! — as a table you can copy. *Rites* and *Details* are the Rebis tray and
//! Classic's inspector.

use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, RichText, Sense, Stroke, Vec2};
use kaos_universe::hints::Grant;
use kaos_universe::law::{self, Law};
use kaos_universe::rite::Rite;
use kaos_universe::simulation::Key;

use super::arrange::Outcome;
use super::{clip, counted, now_ms, segmented, spent, Bottom, Cell, Thread};
use crate::multiverse::{tree, Ask, Request, Studio};
use crate::theme::{Ink, State};

/// A Fate being written in the Devices panel, before Decree.
#[derive(Clone, Debug, Default)]
pub(crate) struct Decree {
    pub(crate) name: String,
    pub(crate) text: String,
    pub(crate) alone: bool,
}

/// A hint grant being written in the Devices panel, before Grant.
#[derive(Clone, Debug)]
pub(crate) struct GrantDraft {
    shots: usize,
    every: usize,
    oracle: String,
    error: Option<String>,
}

impl Default for GrantDraft {
    fn default() -> Self {
        Self {
            shots: 3,
            every: 8,
            oracle: String::new(),
            error: None,
        }
    }
}

/// The Devices panel's drafts: a Fate and a hint grant being written.
#[derive(Default)]
pub(crate) struct Drafts {
    pub(crate) decree: Option<Decree>,
    grant: Option<GrantDraft>,
}

/// A device: a titled box in the chain.
fn device(
    ui: &mut egui::Ui,
    k: Ink,
    kind: &str,
    title: &str,
    tone: Color32,
    width: f32,
    add: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::none()
        .fill(k.ground)
        .stroke(Stroke::new(1.0, k.rule))
        .rounding(8.0)
        .inner_margin(egui::Margin {
            left: 0.0,
            right: 0.0,
            top: 0.0,
            bottom: 10.0,
        })
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.set_min_height(ui.available_height().min(190.0));
                // The device's header bar, as hardware wears it.
                let (bar, _) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::hover());
                ui.painter().rect_filled(
                    bar,
                    egui::Rounding {
                        nw: 8.0,
                        ne: 8.0,
                        sw: 0.0,
                        se: 0.0,
                    },
                    crate::theme::blend(k.chrome, tone, 0.14),
                );
                ui.painter()
                    .circle_filled(Pos2::new(bar.left() + 12.0, bar.center().y), 3.5, tone);
                ui.painter().text(
                    Pos2::new(bar.left() + 22.0, bar.center().y),
                    Align2::LEFT_CENTER,
                    kind,
                    FontId::monospace(9.5),
                    k.mid,
                );
                ui.painter().text(
                    Pos2::new(bar.right() - 10.0, bar.center().y),
                    Align2::RIGHT_CENTER,
                    clip(title, 22),
                    kaos_system::ui::theme::medium(12.0),
                    k.ink,
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                        ui.set_width(width - 20.0);
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                        add(ui);
                    });
                });
            })
        });
}

/// The arrow between two devices.
fn wire(ui: &mut egui::Ui, k: Ink) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(22.0, 120.0), Sense::hover());
    let y = rect.top() + 13.0;
    ui.painter().line_segment(
        [
            Pos2::new(rect.left() + 3.0, y),
            Pos2::new(rect.right() - 5.0, y),
        ],
        Stroke::new(1.5, k.mid),
    );
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(rect.right() - 2.0, y),
            Pos2::new(rect.right() - 8.0, y - 4.0),
            Pos2::new(rect.right() - 8.0, y + 4.0),
        ],
        k.mid,
        Stroke::NONE,
    ));
}

impl Studio {
    pub(super) fn loom_detail(&mut self, ui: &mut egui::Ui, ink: Ink) {
        ui.horizontal(|ui| {
            let tabs: Vec<(Bottom, &str, &str)> = Bottom::ALL
                .iter()
                .map(|b| (*b, b.label(), b.about()))
                .collect();
            if let Some(bottom) = segmented(ui, ink, &tabs, self.loom.bottom) {
                self.loom.bottom = bottom;
            }
            ui.add_space(10.0);
            // Cut to the panel: a long line must not widen everything under it.
            ui.add(
                egui::Label::new(
                    RichText::new(self.loom.bottom.about())
                        .size(11.5)
                        .color(ink.faint),
                )
                .truncate(),
            );
        });
        ui.add_space(6.0);
        match self.loom.bottom {
            Bottom::Devices => self.loom_devices(ui, ink),
            Bottom::Clip => {
                egui::ScrollArea::vertical()
                    .id_salt("loom-clip")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.loom_clip(ui, ink));
            }
            Bottom::Events => self.loom_events(ui, ink),
            Bottom::Rites => {
                egui::ScrollArea::vertical()
                    .id_salt("loom-rites")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.push_id("loom-rites-body", |ui| self.loom_rites(ui, ink))
                    });
            }
            Bottom::Insights => self.loom_insights(ui, ink),
            Bottom::Log => self.loom_log(ui, ink),
            Bottom::Details => self.loom_details(ui, ink),
            Bottom::Time => self.loom_chain(ui, ink),
            Bottom::Stalls => self.loom_stalls(ui, ink),
        }
    }

    /// The selected track's device chain.
    fn loom_devices(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let Some(god) = self.loom_selected_archon() else {
            ui.add_space(16.0);
            ui.label(crate::kit::editorial(
                "Select a track to see its chain.",
                ink,
                16.0,
            ));
            ui.label(RichText::new("An Archon's instrument is its model, its inserts are its Rebis programs, and its Aeon's laws shape everything it plays.").size(12.5).color(ink.mid));
            return;
        };
        let Some(archon) = self.loom.model.archon(&god).cloned() else {
            return;
        };
        // The voice being shown: the selected Angel, else the lead.
        let voice = match &self.selected {
            Some(Key::Being(g, b)) if *g == god => {
                archon.angels.iter().find(|a| a.id == *b).cloned()
            }
            _ => archon.angels.iter().find(|a| a.manager).cloned(),
        };
        // The Fates binding this Archon and the hint grant it gets, from
        // the Atlas: its sections are read again only when their files move.
        let atlas = self.loom.atlas.clone();
        let fates: Option<Vec<Law>> = atlas.as_deref().map(|atlas| {
            atlas
                .sections
                .fates
                .get(&archon.universe)
                .map_or_else(Vec::new, |laws| law::binding(laws.to_vec(), &god))
        });
        let grant: Option<Option<Grant>> = atlas.as_deref().map(|atlas| {
            let grants = atlas
                .sections
                .hints
                .get(&archon.universe)
                .map_or(&[][..], |grants| grants.as_slice());
            grants
                .iter()
                .find(|g| g.god == god)
                .or_else(|| grants.iter().find(|g| g.god.is_empty()))
                .cloned()
        });
        let mut cast: Vec<Rite> = Vec::new();
        let mut repeal: Option<String> = None;
        let animated: Vec<(String, String, Option<tree::Performed>)> = {
            let mut out = Vec::new();
            if let Some(limb) = self
                .grove
                .find(&tree::Spot::at(&self.open.id, archon.key.clone()))
            {
                fn walk(
                    limb: &tree::Limb,
                    out: &mut Vec<(String, String, Option<tree::Performed>)>,
                ) {
                    if let Some(program) = &limb.program {
                        out.push((limb.label.clone(), program.clone(), limb.performed.clone()));
                    }
                    for child in &limb.children {
                        walk(child, out);
                    }
                }
                walk(limb, &mut out);
            }
            out
        };
        let recent: Vec<(Outcome, String, u64)> = self
            .loom
            .session
            .clips
            .iter()
            .rev()
            .filter(|c| c.key.god == god)
            .take(6)
            .map(|c| {
                let who = c
                    .key
                    .being
                    .and_then(|b| archon.angels.iter().find(|a| a.id == b))
                    .map_or_else(String::new, |a| a.name.clone());
                (c.outcome, who, c.end.unwrap_or(c.key.start))
            })
            .collect();
        let mut load: Option<(String, String)> = None;
        let mut open_god = false;
        egui::ScrollArea::horizontal()
            .id_salt("loom-devices")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    // Instrument.
                    let model = voice.as_ref().map_or(String::new(), |v| v.model.clone());
                    let title = voice.as_ref().map_or(archon.name.clone(), |v| v.name.clone());
                    device(ui, ink, "INSTRUMENT", &title, ink.secondary, 250.0, |ui| {
                        ui.label(RichText::new(if model.is_empty() { "the default model" } else { &model }).monospace().size(12.0).color(ink.ink));
                        if let Some(v) = &voice {
                            ui.label(RichText::new(format!("{} · {} tokens", v.cell.label(), spent(v.spend))).size(11.5).color(ink.mid));
                        }
                        ui.add_space(6.0);
                        ui.label(RichText::new("Swap the instrument").size(11.0).color(ink.faint));
                        if self.loom.device_model.is_empty() {
                            self.loom.device_model.clone_from(&model);
                        }
                        crate::completing_field(ui, "loom-device-model", &mut self.loom.device_model, &kaos_agent::provider::model_choices(), "provider:model", ink.faint);
                        let changed = !self.loom.device_model.trim().is_empty() && self.loom.device_model.trim() != model;
                        if ui.add_enabled(changed, egui::Button::new("Load")).on_hover_text("Casts Attune: from its next turn").clicked() {
                            let being = voice.as_ref().map_or("0".to_string(), |v| v.id.to_string());
                            load = Some((being, self.loom.device_model.trim().to_string()));
                        }
                    });
                    wire(ui, ink);
                    // Programs: the inscribed Rebis, then the Angels it animates.
                    let titles = archon.programs.clone();
                    device(ui, ink, "REBIS", &counted(titles.len() + animated.len(), "program", "programs"), ink.accent, 280.0, |ui| {
                        if titles.is_empty() && animated.is_empty() {
                            ui.label(RichText::new("No program inscribed. Abraxas can write one as an Inscribe rite.").size(12.0).color(ink.mid));
                        }
                        for title in titles.iter().rev().take(4) {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("◆").size(10.0).color(ink.accent));
                                ui.label(RichText::new(clip(title, 34)).size(12.0).color(ink.ink));
                            });
                        }
                        for (n, (name, program, performed)) in animated.iter().enumerate() {
                            ui.add_space(4.0);
                            ui.label(RichText::new(format!("{name} runs")).size(11.5).color(ink.secondary));
                            if let Some(performed) = performed {
                                ui.label(RichText::new(clip(&performed.charge, 80)).size(11.5).color(ink.mid));
                            }
                            egui::CollapsingHeader::new(RichText::new("Source").size(11.0))
                                .id_salt(("loom-device-source", n))
                                .show(ui, |ui| crate::paint_rebis_source(ui, program, ink));
                        }
                    });
                    wire(ui, ink);
                    // Fates: the laws its Angels read before their charges.
                    let title = fates.as_ref().map_or_else(|| "reading…".to_string(), |laws| counted(laws.len(), "fate", "fates"));
                    device(ui, ink, "FATES", &title, ink.warning(), 260.0, |ui| {
                        let Some(laws) = &fates else {
                            ui.label(RichText::new("Reading the Fates…").size(12.0).color(ink.mid));
                            return;
                        };
                        if laws.is_empty() {
                            ui.label(RichText::new("No Fate binds this Archon yet.").size(12.0).color(ink.mid));
                        }
                        for law in laws.iter().take(5) {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(clip(&law.name, 20)).font(kaos_system::ui::theme::medium(12.0)).color(ink.ink));
                                if !law.god.is_empty() {
                                    ui.label(RichText::new("ITS OWN").monospace().size(9.0).color(ink.faint))
                                        .on_hover_text("Decreed for this Archon alone");
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button(RichText::new("Repeal").color(ink.danger)).on_hover_text("Repeal it at every scope (asks first)").clicked() {
                                        repeal = Some(law.name.clone());
                                    }
                                });
                            });
                            ui.label(RichText::new(clip(&law.text, 90)).size(11.5).color(ink.mid)).on_hover_text(&law.text);
                        }
                        if laws.len() > 5 {
                            ui.label(RichText::new(format!("… {} more in the Details panel", laws.len() - 5)).size(11.0).color(ink.faint));
                        }
                        ui.add_space(4.0);
                        let drafts = &mut self.loom.devices;
                        match &mut drafts.decree {
                            None => {
                                if ui.small_button("Decree…").on_hover_text("A standing instruction its Angels read from their next turn").clicked() {
                                    drafts.decree = Some(Decree::default());
                                }
                            }
                            Some(decree) => {
                                ui.add(egui::TextEdit::singleline(&mut decree.name).hint_text("name").desired_width(f32::INFINITY));
                                ui.add(egui::TextEdit::multiline(&mut decree.text).hint_text("what every being must keep to").desired_rows(2).desired_width(f32::INFINITY));
                                ui.checkbox(&mut decree.alone, "For this Archon alone");
                                let mut close = false;
                                ui.horizontal(|ui| {
                                    let ready = !decree.name.trim().is_empty() && !decree.text.trim().is_empty();
                                    if ui.add_enabled(ready, egui::Button::new("Decree")).on_hover_text("Decreeing a name again replaces it").clicked() {
                                        let law = Law::new(&decree.name, &decree.text, &archon.universe);
                                        let law = if decree.alone { law.for_god(&god) } else { law };
                                        cast.push(Rite::Decree { universe: archon.universe.clone(), law });
                                        close = true;
                                    }
                                    if ui.small_button("Cancel").clicked() {
                                        close = true;
                                    }
                                });
                                if close {
                                    drafts.decree = None;
                                }
                            }
                        }
                    });
                    wire(ui, ink);
                    // Sophia: the hint shots its Angels may draw on.
                    let title = match &grant {
                        None => "reading…".to_string(),
                        Some(None) => "none".to_string(),
                        Some(Some(grant)) => counted(grant.shots, "shot", "shots"),
                    };
                    device(ui, ink, "HINTS", &title, ink.secondary, 240.0, |ui| {
                        let Some(grant) = &grant else {
                            ui.label(RichText::new("Reading the grants…").size(12.0).color(ink.mid));
                            return;
                        };
                        match grant {
                            None => {
                                ui.label(RichText::new("No hints granted: its Angels work alone.").size(12.0).color(ink.mid));
                            }
                            Some(grant) => {
                                ui.label(RichText::new(grant.describe()).size(12.0).color(ink.ink));
                                ui.label(
                                    RichText::new(if grant.god.is_empty() { "the Aeon's grant, for every Archon in it" } else { "its own grant" })
                                        .size(11.0)
                                        .color(ink.faint),
                                );
                                let whose = if grant.god.is_empty() { "the Aeon's" } else { "its own" };
                                if ui
                                    .small_button(RichText::new("Withhold").color(ink.danger))
                                    .on_hover_text(format!("Take {whose} grant away; from their next turn"))
                                    .clicked()
                                {
                                    cast.push(Rite::Withhold { universe: archon.universe.clone(), god: grant.god.clone() });
                                }
                            }
                        }
                        ui.add_space(4.0);
                        let drafts = &mut self.loom.devices;
                        match &mut drafts.grant {
                            None => {
                                if ui.small_button("Grant…").on_hover_text("Hint shots for this Archon's Angels").clicked() {
                                    drafts.grant = Some(GrantDraft::default());
                                }
                            }
                            Some(draft) => {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("shots").size(11.5).color(ink.mid));
                                    ui.add(egui::DragValue::new(&mut draft.shots).range(1..=kaos_agent::hint::MAX_SHOTS));
                                    ui.label(RichText::new("one back every").size(11.5).color(ink.mid));
                                    ui.add(egui::DragValue::new(&mut draft.every).range(kaos_agent::hint::MIN_EVERY..=64));
                                });
                                ui.add(egui::TextEdit::singleline(&mut draft.oracle).hint_text("oracle model (empty: its own)").desired_width(f32::INFINITY));
                                let mut close = false;
                                ui.horizontal(|ui| {
                                    if ui.button("Grant").on_hover_text("This Archon's own grant; it replaces the Aeon's for it").clicked() {
                                        match Grant::new(draft.shots, draft.every, &draft.oracle) {
                                            Ok(made) => {
                                                cast.push(Rite::Grant { universe: archon.universe.clone(), grant: made.for_god(&god) });
                                                close = true;
                                            }
                                            Err(why) => draft.error = Some(why),
                                        }
                                    }
                                    if ui.small_button("Cancel").clicked() {
                                        close = true;
                                    }
                                });
                                if let Some(error) = &draft.error {
                                    ui.colored_label(ink.danger, error);
                                }
                                if close {
                                    drafts.grant = None;
                                }
                            }
                        }
                    });
                    wire(ui, ink);
                    // Output: what came out lately.
                    device(ui, ink, "OUTPUT", &format!("{} tok", spent(archon.spend)), ink.success(), 250.0, |ui| {
                        if recent.is_empty() {
                            ui.label(RichText::new("No turn in the chronicle yet.").size(12.0).color(ink.mid));
                        }
                        for (outcome, who, at) in &recent {
                            ui.horizontal(|ui| {
                                let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                                let colour = match outcome {
                                    Outcome::Done => ink.success(),
                                    Outcome::Failed => ink.danger,
                                    Outcome::Open => ink.mid,
                                };
                                ui.painter().circle_filled(dot.center(), 3.5, colour);
                                ui.label(RichText::new(clip(who, 14)).size(12.0).color(ink.ink));
                                ui.label(RichText::new(kaos_universe::chronicle::ago(*at)).size(11.0).color(ink.faint));
                            });
                        }
                        ui.add_space(4.0);
                        open_god = ui.button("Open output & chat").clicked();
                    });
                });
            });
        if let Some((being, model)) = load {
            self.cast(
                Rite::Attune {
                    god: god.clone(),
                    being,
                    model: model.clone(),
                },
                &archon.universe,
            );
            self.landed(format!(
                "{} attuned to {model}",
                voice.map_or(archon.name.clone(), |v| v.name)
            ));
        }
        if open_god {
            self.requests.push(Request::OpenGod(archon.root.clone()));
        }
        if !cast.is_empty() {
            let said: Vec<String> = cast.iter().map(Rite::describe).collect();
            self.cast_all(cast, &archon.universe, "loom");
            self.note(format!("Loom: {}", said.join("; ")));
        }
        if let Some(name) = repeal {
            self.ask(Ask::Repeal {
                universe: archon.universe.clone(),
                name,
            });
        }
    }

    /// The selected turn.
    fn loom_clip(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let Some(key) = self.loom.arrange.clip.clone() else {
            ui.add_space(16.0);
            ui.label(crate::kit::editorial(
                "Click a clip in the arrangement.",
                ink,
                16.0,
            ));
            ui.label(
                RichText::new(
                    "A clip is one turn: the work handed to an Angel, and what came back.",
                )
                .size(12.5)
                .color(ink.mid),
            );
            return;
        };
        let Some(turn) = self.loom.session.find(&key).cloned() else {
            ui.label(
                RichText::new("That turn has scrolled out of the chronicle window.").color(ink.mid),
            );
            return;
        };
        let Some(archon) = self.loom.model.archon(&key.god).cloned() else {
            return;
        };
        let angel = key
            .being
            .and_then(|b| archon.angels.iter().find(|a| a.id == b))
            .cloned();
        let live = turn.live(angel.as_ref().is_some_and(|a| a.cell == Cell::Working));
        let now = now_ms();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(angel.as_ref().map_or("A turn", |a| a.name.as_str()))
                    .font(kaos_system::ui::theme::semibold(17.0))
                    .color(ink.ink),
            );
            ui.label(
                RichText::new(format!("in {}", archon.name))
                    .size(13.0)
                    .color(ink.mid),
            );
            let (state, label) = match (turn.outcome, live) {
                (Outcome::Done, _) => (State::Success, "answered"),
                (Outcome::Failed, _) => (State::Danger, "failed"),
                (Outcome::Open, true) => (State::Accent, "live"),
                (Outcome::Open, false) => (State::Warning, "no end recorded"),
            };
            crate::kit::badge(ui, ink, state, label);
        });
        let end = turn.drawn_end(live, now);
        let took = end.saturating_sub(turn.start());
        ui.label(
            RichText::new(format!(
                "{} → {} · {}",
                crate::timestamp::millis(turn.start()),
                if turn.end.is_some() || live {
                    crate::timestamp::millis(end)
                } else {
                    "?".into()
                },
                kaos_core::run_model::took(std::time::Duration::from_millis(took))
            ))
            .monospace()
            .size(11.5)
            .color(ink.mid),
        );
        ui.add_space(8.0);
        for (label, fact) in [("HANDED OUT", &turn.opened), ("CAME BACK", &turn.closed)] {
            if let Some(fact) = fact {
                ui.label(crate::kit::signpost(label, ink));
                let who = angel
                    .as_ref()
                    .filter(|a| a.id.to_string() == fact.subject)
                    .map_or(fact.subject.as_str(), |a| a.name.as_str());
                ui.label(
                    RichText::new(format!("{who} {} {}", fact.verb, fact.object))
                        .size(12.5)
                        .color(ink.ink),
                );
                if !fact.text.trim().is_empty() {
                    ui.label(RichText::new(fact.text.trim()).size(12.0).color(ink.mid));
                }
                ui.add_space(6.0);
            }
        }
        if let Some(angel) = &angel {
            if !angel.task.trim().is_empty() {
                ui.label(crate::kit::signpost("ITS ASSIGNMENT", ink));
                ui.label(
                    RichText::new(clip(angel.task.trim(), 400))
                        .size(12.0)
                        .color(ink.mid),
                );
                ui.add_space(6.0);
            }
        }
        ui.horizontal_wrapped(|ui| {
            if let Some(angel) = &angel {
                if crate::kit::quiet(ui, ink, "Focus the Angel").clicked() {
                    self.loom_select(angel.key.clone());
                }
                if crate::kit::quiet(ui, ink, "Charge…").clicked() {
                    self.ask(Ask::Charge {
                        god: archon.id.clone(),
                        being: angel.id,
                        label: angel.name.clone(),
                        universe: archon.universe.clone(),
                    });
                }
                for (action, label) in [
                    ("retry", "Retry"),
                    (
                        if angel.cell == Cell::Held {
                            "resume"
                        } else {
                            "pause"
                        },
                        if angel.cell == Cell::Held {
                            "Resume"
                        } else {
                            "Pause"
                        },
                    ),
                    ("stop", "Stop"),
                ] {
                    if crate::kit::quiet(ui, ink, label).clicked() {
                        self.order(
                            &archon.root,
                            crate::god::Order::Agent {
                                id: angel.id,
                                action: action.into(),
                            },
                        );
                    }
                }
            }
            if crate::kit::quiet(ui, ink, "Select its time").clicked() {
                self.loom.arrange.selection = Some((turn.start(), end));
            }
            if crate::kit::quiet(ui, ink, "Open the God").clicked() {
                self.requests.push(Request::OpenGod(archon.root.clone()));
            }
        });
    }

    /// The chronicle as a table: the time selection, or what is in view.
    fn loom_events(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let now = now_ms();
        let (from, to, scoped) = match self.loom.arrange.selection {
            Some((a, b)) => (a, b, true),
            None => {
                let (a, b) = self.loom.arrange.range(now);
                (a, b, false)
            }
        };
        let rows: Vec<usize> = self
            .loom
            .facts
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, f)| f.at >= from && f.at <= to)
            .map(|(n, _)| n)
            .collect();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(counted(rows.len(), "event", "events"))
                    .font(kaos_system::ui::theme::medium(13.0))
                    .color(ink.ink),
            );
            ui.label(
                RichText::new(format!(
                    "{} {} → {}",
                    if scoped { "selected" } else { "in view" },
                    crate::timestamp::millis(from)
                        .get(11..19)
                        .unwrap_or_default(),
                    crate::timestamp::millis(to).get(11..19).unwrap_or_default()
                ))
                .size(11.5)
                .color(ink.faint),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::kit::quiet(ui, ink, "Copy as CSV")
                    .on_hover_text("Every event listed, as comma-separated values")
                    .clicked()
                {
                    let csv =
                        super::shell::events_csv(rows.iter().rev().map(|n| &self.loom.facts[*n]));
                    ui.output_mut(|o| o.copied_text = csv);
                    self.landed(format!("Copied {}", counted(rows.len(), "event", "events")));
                }
                if scoped {
                    if crate::kit::quiet(ui, ink, "Clear selection").clicked() {
                        self.loom.arrange.selection = None;
                    }
                    if crate::kit::quiet(ui, ink, "Zoom to selection").clicked() {
                        self.loom.arrange.show(from, to, now);
                    }
                }
            });
        });
        ui.add_space(4.0);
        let columns = [
            ("TIME", 70.0),
            ("AEON", 90.0),
            ("", 18.0),
            ("SUBJECT", 120.0),
            ("VERB", 100.0),
            ("OBJECT", 150.0),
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
                ink.faint,
            );
            x += width;
        }
        ui.painter().text(
            Pos2::new(x, header.center().y),
            Align2::LEFT_CENTER,
            "TEXT",
            FontId::monospace(9.5),
            ink.faint,
        );
        ui.painter().hline(
            header.x_range(),
            header.bottom(),
            Stroke::new(1.0, ink.rule),
        );
        let mut jump = None;
        egui::ScrollArea::vertical()
            .id_salt("loom-events")
            .auto_shrink([false, false])
            .show_rows(ui, 22.0, rows.len(), |ui, range| {
                for n in &rows[range] {
                    let fact = &self.loom.facts[*n];
                    let (rect, response) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::click());
                    let painter = ui.painter_at(rect);
                    if response.hovered() {
                        painter.rect_filled(
                            rect,
                            3.0,
                            crate::theme::blend(ink.chrome, ink.fill, 0.7),
                        );
                    }
                    let thread = Thread::of(&fact.verb);
                    // A subject that is a being id reads as its Angel's name.
                    let subject = fact
                        .subject
                        .parse::<u64>()
                        .ok()
                        .and_then(|id| {
                            self.loom
                                .model
                                .aeons
                                .iter()
                                .flat_map(|a| &a.archons)
                                .find(|a| a.id == fact.god || a.name == fact.object)
                                .and_then(|a| a.angels.iter().find(|x| x.id == id))
                                .map(|x| x.name.clone())
                        })
                        .unwrap_or_else(|| fact.subject.clone());
                    let aeon = self
                        .loom
                        .model
                        .aeon_index(&fact.universe)
                        .map_or(fact.universe.as_str(), |i| {
                            self.loom.model.aeons[i].name.as_str()
                        });
                    let cells = [
                        (
                            crate::timestamp::millis(fact.at)
                                .get(11..19)
                                .unwrap_or_default()
                                .to_string(),
                            FontId::monospace(11.0),
                            ink.mid,
                        ),
                        (clip(aeon, 12), FontId::proportional(12.0), ink.mid),
                        (String::new(), FontId::proportional(12.0), ink.mid),
                        (clip(&subject, 16), FontId::proportional(12.0), ink.ink),
                        (
                            clip(&fact.verb, 13),
                            FontId::proportional(12.0),
                            thread.colour(ink),
                        ),
                        (clip(&fact.object, 20), FontId::proportional(12.0), ink.ink),
                    ];
                    let mut x = rect.left() + 6.0;
                    for ((text, font, colour), (_, width)) in cells.into_iter().zip(columns) {
                        if width == 18.0 {
                            painter.circle_filled(
                                Pos2::new(x + 5.0, rect.center().y),
                                3.5,
                                thread.colour(ink),
                            );
                        } else {
                            painter.text(
                                Pos2::new(x, rect.center().y),
                                Align2::LEFT_CENTER,
                                text,
                                font,
                                colour,
                            );
                        }
                        x += width;
                    }
                    let room = ((rect.right() - x) / 6.2).max(0.0) as usize;
                    painter.text(
                        Pos2::new(x, rect.center().y),
                        Align2::LEFT_CENTER,
                        clip(fact.text.lines().next().unwrap_or_default(), room),
                        FontId::proportional(11.5),
                        ink.faint,
                    );
                    if response.on_hover_text(&fact.text).clicked() {
                        jump = Some(fact.clone());
                    }
                }
            });
        if rows.is_empty() {
            ui.label(RichText::new("No event in this stretch. Drag across the ruler to select another, or zoom out.").size(12.5).color(ink.mid));
        }
        if let Some(fact) = jump {
            self.loom.arrange.cursor = Some(fact.at);
            let archon = self
                .loom
                .model
                .aeons
                .iter()
                .flat_map(|a| &a.archons)
                .find(|a| a.id == fact.god || a.name == fact.object || a.name == fact.subject)
                .map(|a| a.key.clone());
            if let Some(key) = archon {
                self.loom_select(key);
            }
        }
    }
}
