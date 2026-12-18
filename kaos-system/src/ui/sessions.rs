//! The session picker.
//!
//! Everything you have built, with this project's work at the top.
//!
//! Sessions live in one place globally rather than as dotfiles scattered
//! through every project — you should be able to find work you did without
//! remembering where you were standing when you did it. But where you were
//! is most of what tells one session from another, so the list is *sorted*
//! by it: open a studio in a project and that project's floors come first,
//! with everything else still reachable underneath.

use crate::ui::theme::Ink;
use crate::Session;

/// What the picker returns.
pub enum Pick {
    /// Open this one. Boxed because a `Session` carries a whole system and
    /// its transcript, and every other choice here is a path or nothing —
    /// an enum sized by its largest variant would make "start clean" cost
    /// what "open" costs.
    Open(Box<Session>),
    /// Start clean.
    Fresh,
    /// Leave the picker be.
    Nothing,
    /// Throw one away.
    Forget(std::path::PathBuf),
    /// Throw every saved session away.
    ClearAll,
}

pub struct Picker {
    /// Read once when the picker opens rather than every frame — a
    /// directory listing on every repaint is a spinning fan.
    listing: Vec<(std::path::PathBuf, Session)>,
    here: std::path::PathBuf,
    pub open: bool,
    filter: String,
}

impl Default for Picker {
    fn default() -> Self {
        Picker {
            listing: Vec::new(),
            here: std::env::current_dir().unwrap_or_default(),
            open: false,
            filter: String::new(),
        }
    }
}

impl Picker {
    pub fn reopen(&mut self) {
        self.here = std::env::current_dir().unwrap_or_default();
        self.listing = Session::sorted_for(&self.here);
        self.open = true;
    }

    pub fn show(&mut self, ctx: &egui::Context, ink: Ink) -> Pick {
        if !self.open {
            return Pick::Nothing;
        }
        let mut pick = Pick::Nothing;
        let mut still_open = true;

        egui::Window::new("sessions")
            .open(&mut still_open)
            .collapsible(false)
            .resizable(false)
            .default_width(480.0)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 60.0])
            .frame(
                egui::Frame::none()
                    .fill(ink.panel)
                    .stroke(egui::Stroke::new(1.2, ink.ink))
                    .inner_margin(egui::Margin::same(9.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(here_label(&self.here))
                            .size(12.0)
                            .color(ink.dim),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("clear all")
                            .on_hover_text("delete every saved system session")
                            .clicked()
                        {
                            pick = Pick::ClearAll;
                        }
                        if ui.button("new floor").clicked() {
                            pick = Pick::Fresh;
                        }
                    });
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text("find a session")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);

                if self.listing.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "Nothing kept yet. A session is saved as you work — the floor, what \
                             was said about it, and every take.",
                        )
                        .size(12.0)
                        .color(ink.faint),
                    );
                    return;
                }

                let want = self.filter.trim().to_lowercase();
                let mut shown_here = false;
                let mut shown_elsewhere = false;

                egui::ScrollArea::vertical()
                    .max_height(420.0)
                    .show(ui, |ui| {
                        for (path, session) in &self.listing {
                            if !want.is_empty()
                                && !session.title.to_lowercase().contains(&want)
                                && !session.folder.to_lowercase().contains(&want)
                            {
                                continue;
                            }
                            let mine = session.belongs_to(&self.here);
                            // Two headings, and only where there is
                            // something under them.
                            if mine && !shown_here {
                                shown_here = true;
                                heading(ui, "HERE", ink);
                            }
                            if !mine && !shown_elsewhere {
                                shown_elsewhere = true;
                                heading(ui, "ELSEWHERE", ink);
                            }
                            if let Some(chosen) = row(ui, session, path, mine, ink) {
                                pick = chosen;
                            }
                        }
                    });
            });

        if !still_open {
            self.open = false;
        }
        if !matches!(pick, Pick::Nothing) {
            self.open = false;
        }
        pick
    }
}

fn heading(ui: &mut egui::Ui, text: &str, ink: Ink) {
    ui.add_space(5.0);
    ui.label(egui::RichText::new(text).size(11.0).color(ink.faint));
    ui.separator();
}

fn row(
    ui: &mut egui::Ui,
    session: &Session,
    path: &std::path::Path,
    mine: bool,
    ink: Ink,
) -> Option<Pick> {
    let mut pick = None;
    let response = ui
        .scope(|ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(if session.title.is_empty() {
                            "untitled".to_string()
                        } else {
                            session.title.clone()
                        })
                        .size(13.0)
                        .color(ink.ink),
                    );
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(session.when())
                                .size(11.5)
                                .monospace()
                                .color(ink.faint),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "· {} element{} · {} take{}",
                                session.system.graph().map_or(0, |g| g.nodes.len()),
                                if session.system.graph().map_or(0, |g| g.nodes.len()) == 1 {
                                    ""
                                } else {
                                    "s"
                                },
                                session.takes.kept.len(),
                                if session.takes.kept.len() == 1 {
                                    ""
                                } else {
                                    "s"
                                }
                            ))
                            .size(11.5)
                            .color(ink.faint),
                        );
                        // Where it was, but only when that is news — a
                        // path repeated on every row of the HERE group is
                        // noise.
                        if !mine {
                            ui.label(
                                egui::RichText::new(session.place())
                                    .size(11.5)
                                    .monospace()
                                    .color(ink.dim),
                            );
                        }
                    });
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("forget")
                        .on_hover_text("delete this session")
                        .clicked()
                    {
                        pick = Some(Pick::Forget(path.to_path_buf()));
                    }
                });
            });
        })
        .response
        .interact(egui::Sense::click());

    if response.hovered() {
        ui.painter()
            .rect_filled(response.rect, 1.0, ink.gold.gamma_multiply(0.08));
    }
    if response.clicked() && pick.is_none() {
        pick = Some(Pick::Open(Box::new(session.clone())));
    }
    ui.add_space(2.0);
    pick
}

/// The current directory, shortened the way a person writes it.
fn here_label(here: &std::path::Path) -> String {
    let shown = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .and_then(|home| {
            here.strip_prefix(&home)
                .ok()
                .map(|rest| format!("~/{}", rest.display()))
        })
        .unwrap_or_else(|| here.display().to_string());
    format!("in {shown}")
}
