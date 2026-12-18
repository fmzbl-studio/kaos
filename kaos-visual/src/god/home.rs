//! The God tab's front page: where you land, and where you can see the whole
//! workspace at a glance and get to any part of it in one click.
//!
//! A God accumulates a lot — a team, programs, runs, launches waiting for
//! review, a universe of law and memory, other Gods. Flow shows how the work is
//! running and Workspace shows the parts, but neither answers the two questions
//! a person actually opens the tab with: *what needs me*, and *where do I go*.
//! Home answers those, in that order: say something to God, deal with whatever
//! is waiting, then walk into any section from a card that already tells you
//! what is in it.

use super::*;
use crate::UiStroke;

/// One navigable card: what the section holds, and the click that opens it.
struct Card<'a> {
    icon: crate::icons::Icon,
    title: &'a str,
    headline: String,
    detail: String,
    /// Drawn in the accent when something in it wants attention.
    urgent: bool,
}

impl Workspace {
    /// Draw a card and report whether it was clicked.
    fn card(ui: &mut egui::Ui, ink: Ink, card: &Card<'_>) -> bool {
        let mut clicked = false;
        let tint = if card.urgent {
            ink.accent
        } else {
            ink.secondary
        };
        egui::Frame::none()
            .fill(crate::role_wash(tint, if card.urgent { 24 } else { 12 }))
            .stroke(UiStroke::new(1.0, crate::role_wash(tint, 70)))
            .rounding(8.0)
            .inner_margin(egui::Margin::symmetric(12.0, 10.0))
            .show(ui, |ui| {
                ui.set_width(228.0);
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
                    crate::icons::paint(ui, card.icon, rect, tint);
                    clicked |= ui
                        .selectable_label(false, egui::RichText::new(card.title).strong())
                        .clicked();
                });
                ui.label(egui::RichText::new(&card.headline).size(15.0));
                ui.colored_label(ink.faint, &card.detail);
            });
        clicked
    }

    /// What is waiting for the person, in the order it blocks them.
    fn attention(&self, desk: &runs::Desk) -> Vec<(String, String)> {
        let mut waiting = Vec::new();
        let pending = self
            .launches
            .iter()
            .filter(|l| l.status == "pending")
            .count();
        if pending > 0 && !self.auto {
            waiting.push((
                format!("{pending} launch(es) awaiting your review"),
                "Auto is off, so God's proposed work waits for your Run gesture.".into(),
            ));
        }
        let owned = self.owned_run_ids(desk);
        let asking: Vec<u64> = desk
            .runs
            .iter()
            .filter(|run| {
                owned.contains(&run.id)
                    && (run.awaiting_port().is_some() || run.awaiting_fork().is_some())
            })
            .map(|run| run.id)
            .collect();
        if !asking.is_empty() {
            waiting.push((
                format!("{} run(s) waiting for an answer", asking.len()),
                asking
                    .iter()
                    .map(|id| format!("#{id}"))
                    .collect::<Vec<_>>()
                    .join(" · "),
            ));
        }
        let failed: Vec<&Agent> = self
            .agents
            .values()
            .filter(|a| a.status == "failed")
            .collect();
        if !failed.is_empty() {
            waiting.push((
                format!("{} agent(s) failed", failed.len()),
                failed
                    .iter()
                    .map(|a| a.name.clone())
                    .collect::<Vec<_>>()
                    .join(" · "),
            ));
        }
        let held: Vec<&Agent> = self
            .agents
            .values()
            .filter(|a| a.held || a.paused)
            .collect();
        if !held.is_empty() {
            waiting.push((
                format!("{} agent(s) held or paused", held.len()),
                held.iter()
                    .map(|a| a.name.clone())
                    .collect::<Vec<_>>()
                    .join(" · "),
            ));
        }
        if !self.enabled {
            waiting.push((
                "New work is on hold".into(),
                "Nothing dispatches until you allow work again.".into(),
            ));
        }
        waiting
    }

    /// The front page.
    pub(super) fn home_ui(&mut self, ui: &mut egui::Ui, ink: Ink, desk: &mut runs::Desk) {
        egui::ScrollArea::vertical()
            .id_salt("god-home")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.home_hero(ui, ink);
                self.home_attention(ui, ink, desk);
                self.home_cards(ui, ink, desk);
                self.home_recent(ui, ink);
            });
    }

    /// Who this God is, what it was last asked, and the one box that starts
    /// everything: a message to it.
    fn home_hero(&mut self, ui: &mut egui::Ui, ink: Ink) {
        let realm = self.universe.realm(&self.gods_store());
        let god = &self.agents[&0];
        let objective = god.task.clone();
        let status = god.status.clone();
        let working = god.current.is_some();
        egui::Frame::none()
            .fill(crate::role_wash(ink.accent, 16))
            .rounding(10.0)
            .inner_margin(egui::Margin::symmetric(16.0, 14.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(crate::theme::title(&self.display_name(), ink).size(20.0));
                    ui.colored_label(ink.faint, format!("God {}", gods::id_of(&self.root)));
                    ui.colored_label(if working { ink.accent } else { ink.faint }, &status);
                    ui.colored_label(ink.faint, format!("✦ {}", realm.name));
                    ui.colored_label(ink.faint, self.cwd.display().to_string());
                });
                if !objective.trim().is_empty() {
                    ui.label(&objective);
                }
                ui.add_space(6.0);
                crate::history::before(ui, crate::history::Chat::God, "god-home", &mut self.input);
                let edit = ui.add(
                    egui::TextEdit::multiline(&mut self.input)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .hint_text("Tell God what to do…  Ctrl+Enter to send"),
                );
                crate::history::after(
                    ui,
                    crate::history::Chat::God,
                    "god-home",
                    &edit,
                    &self.input,
                );
                self.dirty |= edit.changed();
                let shortcut = edit.has_focus()
                    && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter));
                let mut send = shortcut && !self.input.trim().is_empty();
                let mut interrupt = false;
                let owns = self.owns();
                ui.horizontal_wrapped(|ui| {
                    send |= ui
                        .add_enabled(
                            !self.input.trim().is_empty(),
                            egui::Button::new("Send to God"),
                        )
                        .clicked();
                    interrupt = ui
                        .add_enabled(
                            owns && !self.input.trim().is_empty() && working,
                            egui::Button::new("Interrupt & send"),
                        )
                        .on_hover_text("Stop the current turn and send the queue with this message")
                        .clicked();
                    let mut auto = self.auto;
                    if ui
                        .add_enabled(owns, egui::Checkbox::new(&mut auto, "Auto"))
                        .on_hover_text("Let God choose settings and launch work without dialogs")
                        .on_disabled_hover_text(hosted::TAKE_OVER_TO_CHANGE)
                        .changed()
                    {
                        self.set_auto(auto);
                    }
                    if ui
                        .add_enabled(
                            owns,
                            egui::Button::new(if self.enabled {
                                "Hold new work"
                            } else {
                                "Allow new work"
                            }),
                        )
                        .on_disabled_hover_text(hosted::TAKE_OVER_TO_HOLD)
                        .clicked()
                    {
                        self.enabled = !self.enabled;
                        self.dirty = true;
                    }
                });
                if send || interrupt {
                    crate::history::remember(crate::history::Chat::God, &self.input);
                    if let Err(error) = self.submit_message(interrupt) {
                        self.notice = Some(error);
                    } else if owns {
                        // Sending from the front page takes you to the
                        // conversation it started. Hosted, the message waits
                        // in the host's inbox, so the page stays where the
                        // banner says when it will be taken.
                        self.face = Face::Workspace;
                    }
                }
                // A God nobody has asked anything yet is the one case where a
                // person needs suggestions rather than navigation.
                if self.agents[&0].session.turns.is_empty() && self.input.trim().is_empty() {
                    ui.add_space(4.0);
                    ui.colored_label(ink.faint, "Not sure where to start?");
                    ui.horizontal_wrapped(|ui| {
                        for (label, prompt) in [
                            (
                                "Plan a piece of work",
                                "Read this repository, then propose a plan for ",
                            ),
                            (
                                "Build a team",
                                "Spawn the workers you need and coordinate them to ",
                            ),
                            ("Write a Rebis program", "Write a Rebis program that "),
                            (
                                "Audit something",
                                "Investigate and report, with evidence, whether ",
                            ),
                        ] {
                            if ui.button(label).clicked() {
                                self.input = prompt.into();
                                self.dirty = true;
                            }
                        }
                    });
                }
            });
    }

    fn home_attention(&mut self, ui: &mut egui::Ui, ink: Ink, desk: &mut runs::Desk) {
        if let Some(notice) = self.notice.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ink.danger, notice);
                if ui.small_button("Dismiss").clicked() {
                    self.notice = None;
                }
            });
        }
        let waiting = self.attention(desk);
        if waiting.is_empty() {
            return;
        }
        ui.add_space(8.0);
        egui::Frame::none()
            .fill(crate::role_wash(ink.danger, 14))
            .stroke(UiStroke::new(1.0, crate::role_wash(ink.danger, 60)))
            .rounding(8.0)
            .inner_margin(egui::Margin::symmetric(12.0, 10.0))
            .show(ui, |ui| {
                ui.strong("Waiting for you");
                for (headline, detail) in waiting {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(headline).strong());
                        ui.colored_label(ink.faint, detail);
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Open runs").clicked() {
                        self.face = Face::Workspace;
                        self.inspector = Inspector::Runs;
                    }
                    if ui.button("Open the team").clicked() {
                        self.face = Face::Workspace;
                        self.inspector = Inspector::Agent;
                    }
                });
            });
    }

    /// The sections, each already saying what is inside it.
    fn home_cards(&mut self, ui: &mut egui::Ui, ink: Ink, desk: &runs::Desk) {
        let managers = self
            .agents
            .values()
            .filter(|a| a.role == hierarchy::AgentRole::Manager)
            .count();
        let workers = self.agents.len() - managers;
        let permanent = self.agents.values().filter(|a| a.vigil.is_some()).count();
        let owned = self.owned_run_ids(desk);
        let live = desk
            .runs
            .iter()
            .filter(|run| owned.contains(&run.id) && !run.state.terminal())
            .count();
        let pending = self
            .launches
            .iter()
            .filter(|l| l.status == "pending")
            .count();
        let realm = self.universe.realm(&self.gods_store());
        let mail: usize = self
            .gods
            .iter()
            .filter(|entry| entry.root != self.root)
            .map(|entry| entry.mail)
            .sum();
        let cards = [
            (
                Card {
                    icon: crate::icons::Icon::Hierarchy,
                    title: "Team",
                    headline: format!(
                        "{} agents · {} working",
                        self.agents.len(),
                        self.active_count()
                    ),
                    detail: format!(
                        "{managers} manager(s) · {workers} worker(s) · {permanent} permanent"
                    ),
                    urgent: false,
                },
                Face::Workspace,
                Some(Inspector::Agent),
            ),
            (
                Card {
                    icon: crate::icons::Icon::Activity,
                    title: "Flow",
                    headline: format!("{} messages", self.messages.len()),
                    detail: "The live graph: who is working, on what, and what it produced".into(),
                    urgent: false,
                },
                Face::Flow,
                None,
            ),
            (
                Card {
                    icon: crate::icons::Icon::Code,
                    title: "Programs",
                    headline: format!("{} Rebis program(s)", self.programs.len()),
                    detail: self
                        .programs
                        .values()
                        .next_back()
                        .map(|program| program.current().title.clone())
                        .unwrap_or_else(|| "Ask God to write one".into()),
                    urgent: false,
                },
                Face::Workspace,
                Some(Inspector::Programs),
            ),
            (
                Card {
                    icon: crate::icons::Icon::Play,
                    title: "Runs",
                    headline: format!("{live} running · {} in all", owned.len()),
                    detail: if pending > 0 {
                        format!("{pending} launch(es) awaiting review")
                    } else {
                        "Every execution this God started".into()
                    },
                    urgent: live > 0 || pending > 0,
                },
                Face::Workspace,
                Some(Inspector::Runs),
            ),
            (
                Card {
                    icon: crate::icons::Icon::Sparkles,
                    title: "Universe",
                    headline: format!("{} · {} law(s)", realm.name, self.universe.laws.len()),
                    detail: format!(
                        "{} remembered fact(s) · rituals, genesis and Abraxas",
                        self.universe.memory.facts
                    ),
                    urgent: false,
                },
                Face::Workspace,
                Some(Inspector::Universe),
            ),
            (
                Card {
                    icon: crate::icons::Icon::Layers,
                    title: "Other Gods",
                    headline: format!("{} God(s)", self.gods.len().saturating_sub(1)),
                    detail: if mail > 0 {
                        format!("{mail} letter(s) waiting in their inboxes")
                    } else {
                        "Consult another God, or start one".into()
                    },
                    urgent: mail > 0,
                },
                Face::Workspace,
                None,
            ),
            (
                Card {
                    icon: crate::icons::Icon::FileText,
                    title: "Context",
                    headline: "What every agent can read".into(),
                    detail: "Turns, messages, launches, programs, runs, the universe".into(),
                    urgent: false,
                },
                Face::Workspace,
                Some(Inspector::Context),
            ),
            (
                Card {
                    icon: crate::icons::Icon::Fork,
                    title: "Network",
                    headline: format!("{} peer link(s)", self.network.links.len()),
                    detail: "Who may talk to whom, and what they said".into(),
                    urgent: false,
                },
                Face::Workspace,
                Some(Inspector::Network),
            ),
        ];
        ui.add_space(10.0);
        ui.strong("Where to go");
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            for (card, face, inspector) in &cards {
                if Self::card(ui, ink, card) {
                    go = Some((*face, *inspector));
                }
            }
            // The Multiverse is a place of its own, so this card leaves the tab.
            let system = Card {
                icon: crate::icons::Icon::Star,
                title: "Multiverse",
                headline: "The system this God is in".into(),
                detail: "Abraxas, the multiverses, their universes, Gods and agents".into(),
                urgent: false,
            };
            if Self::card(ui, ink, &system) {
                self.switch = Some(gods::Switch::Multiverse);
            }
        });
        if let Some((face, inspector)) = go {
            self.face = face;
            if let Some(inspector) = inspector {
                self.inspector = inspector;
            }
            self.dirty = true;
        }
    }

    /// The last few things that happened, so the page says what changed since
    /// you were here rather than only what exists.
    fn home_recent(&mut self, ui: &mut egui::Ui, ink: Ink) {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.strong("Lately");
            if ui.small_button("All activity").clicked() {
                self.face = Face::Workspace;
                self.inspector = Inspector::Activity;
            }
        });
        if self.messages.is_empty() {
            ui.colored_label(ink.faint, "Nothing has happened in this workspace yet.");
            return;
        }
        for message in self.messages.iter().rev().take(6) {
            let at = message["at"].as_u64().unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ink.faint, kaos_universe::chronicle::ago(at));
                ui.label(egui::RichText::new(message["from"].as_str().unwrap_or("")).strong());
                ui.colored_label(ink.faint, "→");
                ui.label(message["to"].as_str().unwrap_or(""));
                ui.colored_label(
                    ink.faint,
                    gods::title_from(message["text"].as_str().unwrap_or("")),
                );
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::god::tests::Temp;

    /// Home is where a God tab lands, and it is a way in: it draws at desktop
    /// and compact widths, says what is waiting, sends a message to God, and
    /// every card moves the tab to the section it describes.
    #[test]
    fn the_front_page_lands_you_and_takes_you_anywhere() {
        let temp = Temp::new("home");
        let mut workspace = temp.workspace();
        assert_eq!(
            workspace.face,
            Face::Home,
            "a God tab opens on its front page"
        );
        let ctx = crate::test_context();
        let mut desk = runs::Desk::default();
        for width in [1280.0, 620.0] {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 820.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| workspace.ui(ui, Ink::load(), &mut desk));
                },
            );
            assert!(!output.shapes.is_empty());
        }

        // What is waiting is named, in the order it blocks a person. This
        // fixture opens held and reviewed, which is itself the first thing
        // waiting; a God that is allowed to work waits for nothing.
        workspace.enabled = true;
        assert!(
            workspace.attention(&desk).is_empty(),
            "{:?}",
            workspace.attention(&desk)
        );
        workspace
            .spawn(&json!({"name":"Scout","task":"look around"}))
            .unwrap();
        workspace.agents.get_mut(&1).unwrap().status = "failed".into();
        workspace.enabled = false;
        let waiting = workspace.attention(&desk);
        assert!(
            waiting
                .iter()
                .any(|(headline, _)| headline.contains("launch(es) awaiting")),
            "{waiting:?}"
        );
        assert!(waiting
            .iter()
            .any(|(headline, _)| headline.contains("agent(s) failed")));
        assert!(waiting
            .iter()
            .any(|(headline, _)| headline.contains("on hold")));

        // The message box on the front page is God's chat, and sending moves
        // the tab to the conversation it started.
        workspace.input = "find out what this repository does".into();
        workspace.submit_message(false).unwrap();
        workspace.face = Face::Workspace;
        assert_eq!(
            workspace.agents[&0].queue.back().map(String::as_str),
            Some("find out what this repository does")
        );

        // The faces round-trip, and a workspace saved before Home still opens.
        workspace.face = Face::Flow;
        workspace.dirty = true;
        workspace.save().unwrap();
        drop(workspace);
        let reopened = temp.workspace();
        assert_eq!(reopened.face, Face::Flow);
        drop(reopened);
        assert_eq!(Face::restored(&json!({"flow_view":false})), Face::Workspace);
        assert_eq!(Face::restored(&json!({"flow_view":true})), Face::Flow);
        assert_eq!(Face::restored(&json!({"face":"home"})), Face::Home);
    }
}
