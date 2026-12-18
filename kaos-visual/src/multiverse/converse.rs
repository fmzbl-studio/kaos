//! Abraxas's conversation, as the centre of the app: a page you talk to.
//!
//! Three things make it more than a transcript.
//!
//! - **It says what it is doing, while it does it.** Every step of a turn
//!   arrives as an [`Act`] — the tool, the mind's own words around it, what it
//!   took — and is drawn as it lands, one quiet row each, the way a coding
//!   agent's terminal shows its work. On the steps where the agent loop's
//!   narrator has a line due (on a growing schedule of written tokens: dense
//!   at the start of a turn, sparse as it settles), that line stands out
//!   above the rows: what, why, and what it has cost so far. A status line
//!   heads it all: the step, the time, the tokens, and Stop.
//! - **The work stays with the answer.** When the turn ends its steps fold
//!   into one line above the answer they produced — "worked 1m 12s · 7 steps"
//!   — openable in place, and saved with it.
//! - **Answers are set, not dumped.** See [`crate::prose`]: headings, lists,
//!   tables, callouts, code, and charts, progress, trees and flows drawn from
//!   fenced blocks.

use eframe::egui;
use egui::{Align, Layout, RichText, Stroke, Vec2};
use serde_json::{json, Value};

use super::Studio;
use crate::theme::{Ink, State};

/// One step of a turn, as it is drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Act {
    at: u64,
    /// The tool's name: bash, read, edit, search…
    kind: String,
    /// The action as the loop describes it.
    tool: String,
    /// What the mind said around the action.
    thought: String,
    /// The start of what came back.
    seen: String,
    took_ms: u64,
    tokens_out: u64,
    /// The narrator's line, on the steps where one was due: what, why, how.
    say: Option<(String, String, String)>,
}

impl Act {
    pub(crate) fn of(value: &Value) -> Self {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_string();
        let say = value["say"].as_object().map(|say| {
            let part = |key: &str| {
                say.get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            (part("what"), part("why"), part("how"))
        });
        Self {
            at: value["at"].as_u64().unwrap_or_default(),
            kind: text("kind"),
            tool: text("tool"),
            thought: text("thought"),
            seen: text("seen"),
            took_ms: value["took_ms"].as_u64().unwrap_or_default(),
            tokens_out: value["tokens_out"].as_u64().unwrap_or_default(),
            say,
        }
    }

    /// Kept with the answer: enough to draw the fold, not the evidence (that
    /// stays in the session's own record).
    pub(crate) fn saved(&self) -> Value {
        let mut saved = json!({
            "at": self.at,
            "kind": self.kind,
            "tool": self.tool.chars().take(240).collect::<String>(),
            "took_ms": self.took_ms,
            "tokens_out": self.tokens_out,
        });
        if let Some((what, why, how)) = &self.say {
            saved["say"] = json!({"what": what, "why": why, "how": how});
        }
        saved
    }

    pub(crate) fn received(value: &Value) -> Self {
        let mut act = Self::of(value);
        if act.at == 0 {
            act.at = kaos_universe::stamp();
        }
        act
    }

    /// The verb a row starts with, and what it acted on.
    fn row(&self) -> (&'static str, String) {
        let verb = match self.kind.as_str() {
            "bash" => "Run",
            "read" => "Read",
            "write" => "Write",
            "edit" => "Edit",
            "search" | "site_search" => "Search",
            "fetch" | "browse" | "crawl" => "Fetch",
            "recall" => "Recall",
            "keep" => "Remember",
            "timer" => "Schedule",
            "rebis" => "Rebis",
            "budget" => "Budget",
            "hint" => "Hint",
            "finish" => "Finish",
            _ => "Step",
        };
        // The describe line is `kind: what` or `kind what`; keep the what.
        let what = self
            .tool
            .split_once(": ")
            .map(|(_, what)| what)
            .or_else(|| self.tool.split_once(' ').map(|(_, what)| what))
            .unwrap_or(&self.tool)
            .trim()
            .to_string();
        (verb, what)
    }
}

/// How long, said briefly.
fn took(ms: u64) -> String {
    let secs = ms / 1000;
    if ms < 1000 {
        format!("{ms}ms")
    } else if secs < 60 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        format!("{}m {}s", secs / 60, secs % 60)
    }
}

fn tokens(n: u64) -> String {
    if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else {
        n.to_string()
    }
}

/// The steps of one turn, drawn: narrator lines above their rows.
fn acts_ui(ui: &mut egui::Ui, k: Ink, acts: &[Act], live: bool) {
    for (n, act) in acts.iter().enumerate() {
        if act.at > 0 {
            ui.small(crate::timestamp::millis(act.at))
                .on_hover_text("Activity received at this local time");
        }
        if let Some((what, why, how)) = &act.say {
            ui.add_space(4.0);
            ui.horizontal_top(|ui| {
                let (dot, _) = ui.allocate_exact_size(Vec2::new(10.0, 16.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 3.5, k.focus());
                ui.vertical(|ui| {
                    let said = if why.trim().is_empty() {
                        what.clone()
                    } else {
                        why.clone()
                    };
                    ui.add(egui::Label::new(RichText::new(said).size(13.5).color(k.ink)).wrap());
                    ui.label(RichText::new(how).size(11.5).color(k.faint));
                });
            });
        }
        let last = live && n + 1 == acts.len();
        let (verb, what) = act.row();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_space(14.0);
            ui.add_sized(
                Vec2::new(64.0, 18.0),
                egui::Label::new(RichText::new(verb).size(12.0).color(if last {
                    k.ink
                } else {
                    k.mid
                })),
            );
            // What it acted on reads straight after the verb; the time sits
            // at the right edge, where a column of them can be compared.
            let room = (ui.available_width() - 56.0).max(40.0);
            ui.allocate_ui_with_layout(
                Vec2::new(room, 18.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&what).monospace().size(11.5).color(if last {
                                k.ink
                            } else {
                                k.faint
                            }),
                        )
                        .truncate(),
                    )
                    .on_hover_text(if act.seen.is_empty() {
                        act.tool.clone()
                    } else {
                        format!("{}\n\n{}", act.tool, act.seen)
                    });
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(took(act.took_ms))
                        .monospace()
                        .size(11.0)
                        .color(k.faint),
                );
            });
        });
    }
}

/// Abraxas's question and its answers as buttons. Answers the message the
/// pressed button sends; an answered question shows its options quietly.
fn choice_ui(
    ui: &mut egui::Ui,
    k: Ink,
    choice: &kaos_universe::abraxas::choice::Choice,
    answered: bool,
) -> Option<String> {
    let mut picked = None;
    ui.add_space(6.0);
    egui::Frame::none()
        .fill(k.chrome)
        .stroke(egui::Stroke::new(
            1.0,
            k.accent.gamma_multiply(if answered { 0.25 } else { 0.6 }),
        ))
        .rounding(egui::Rounding::same(6.0))
        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
        .show(ui, |ui| {
            if !choice.question.is_empty() {
                ui.label(
                    RichText::new(&choice.question)
                        .size(13.5)
                        .strong()
                        .color(k.ink),
                );
                ui.add_space(4.0);
            }
            ui.horizontal_wrapped(|ui| {
                for (index, option) in choice.options.iter().enumerate() {
                    let button = ui.add_enabled(
                        !answered,
                        egui::Button::new(RichText::new(&option.label).size(13.0)),
                    );
                    let button = if option.detail.is_empty() {
                        button
                    } else {
                        button.on_hover_text(&option.detail)
                    };
                    if button.clicked() {
                        picked = choice.answer(index);
                    }
                }
            });
            for option in choice
                .options
                .iter()
                .filter(|option| !option.detail.is_empty())
            {
                ui.label(
                    RichText::new(format!("{} — {}", option.label, option.detail))
                        .size(12.0)
                        .color(k.faint),
                );
            }
        });
    picked
}

/// The work behind a completed Abraxas answer, folded under it: what it
/// narrated as it went and the steps it took, in one closed line —
/// "worked 1m 12s · 7 steps · 2.1K written". Shared by Home and the
/// Multiverse panel so the same conversation keeps its shape in both.
/// Heartbeats ("still waiting") are left out: they kept a turn visibly alive
/// and say nothing once it has answered.
pub(super) fn completed_work_ui(
    ui: &mut egui::Ui,
    k: Ink,
    acts: &[Act],
    updates: &[String],
    scope: &'static str,
    n: usize,
) {
    let narration: Vec<String> = updates
        .iter()
        .filter(|line| !crate::progress::is_heartbeat(line))
        .cloned()
        .collect();
    if acts.is_empty() && narration.is_empty() {
        return;
    }
    let spent: u64 = acts.iter().map(|act| act.took_ms).sum();
    let written: u64 = acts.iter().map(|act| act.tokens_out).sum();
    let title = if acts.is_empty() {
        format!(
            "worked · {} note{}",
            narration.len(),
            crate::plural(narration.len())
        )
    } else {
        format!(
            "worked {} · {} step{} · {} written",
            took(spent),
            acts.len(),
            crate::plural(acts.len()),
            tokens(written)
        )
    };
    egui::CollapsingHeader::new(RichText::new(title).size(12.0).color(k.faint))
        .id_salt((scope, n))
        .default_open(false)
        .show(ui, |ui| {
            crate::paint_stream_sections(ui, &narration, k, scope);
            if !acts.is_empty() {
                if !narration.is_empty() {
                    ui.add_space(6.0);
                }
                acts_ui(ui, k, acts, false);
            }
        });
}

impl Studio {
    /// How many lines the conversation holds.
    pub(crate) fn said_count(&self) -> usize {
        self.conversation.len()
    }

    /// How many progress updates the live turn has shown.
    pub(crate) fn updates_count(&self) -> usize {
        self.oracle_updates.len()
    }

    /// The progress update after the ones already narrated, once there is one.
    pub(crate) fn update_after(&self, from: usize) -> Option<String> {
        self.oracle_updates.get(from).cloned()
    }

    /// Abraxas's latest answer after line `from`, once there is one.
    pub(crate) fn answer_after(&self, from: usize) -> Option<String> {
        self.conversation
            .get(from..)?
            .iter()
            .rev()
            .find(|line| !line.from_user && !line.from_universe)
            .map(|line| line.text.clone())
    }

    /// The conversation as the centre of Home: status, transcript, the live
    /// turn, what waits, and the composer. `height` is the room for the
    /// transcript; the composer keeps its own.
    pub(crate) fn abraxas_chat(&mut self, ui: &mut egui::Ui, k: Ink, height: f32) {
        if self.wake.is_none() {
            self.wake = Some(ui.ctx().clone());
        }
        crate::DockLayout::stored(
            ui,
            "abraxas-home-conversation-window",
            crate::DockLayout::default,
            &[crate::DockPanel::new(0, "Conversation", [260.0, 340.0])],
            None,
            |ui, _| {
                let active = self.abraxas_active();
                self.status_line(ui, k, active);
                let composer_height = if ui.available_width() < 620.0 {
                    240.0
                } else {
                    170.0
                };
                crate::DockLayout::stored(
                    ui,
                    "abraxas-home-sections",
                    || crate::DockLayout::rows(&[(0, height.max(120.0)), (1, composer_height)]),
                    &[
                        crate::DockPanel::new(0, "Messages", [200.0, 120.0]).without_header(),
                        crate::DockPanel::new(1, "Message", [200.0, composer_height])
                            .without_header(),
                    ],
                    None,
                    |ui, id| {
                        if id == 0 {
                            self.abraxas_feeds(ui, k, ui.available_height(), true);
                        } else {
                            egui::ScrollArea::vertical()
                                .id_salt("abraxas-home-composer")
                                .min_scrolled_height(0.0)
                                .auto_shrink([false, false])
                                .show(ui, |ui| self.composer_ui(ui, k, active));
                        }
                    },
                );
            },
        );
    }

    /// Two independent transcripts share the one composer below them. Compact
    /// Narrow panels put Universe messages above Conversation, or use tabs when
    /// short, preserving reading width.
    pub(super) fn abraxas_feeds(&mut self, ui: &mut egui::Ui, k: Ink, height: f32, home: bool) {
        let wide = ui.available_width() >= 620.0;
        // Loom's Abraxas column is narrow and tall: tabs, not two stacked
        // docks with an empty Universe one taking half of it.
        let tabbed = !wide && (height < 300.0 || self.interface == super::loom::Interface::Loom);
        if tabbed {
            // A second full docking header would consume most of a short
            // transcript. Small tabs leave enough height to read its last line.
            let id = ui.id().with("abraxas-compact-feed");
            let mut universe = ui
                .ctx()
                .data(|data| data.get_temp::<bool>(id).unwrap_or(false));
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), height.max(0.0)),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_max_height(height.max(0.0));
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut universe, false, "Chat");
                        ui.selectable_value(&mut universe, true, "Universe")
                            .on_hover_text("Universe messages and upward reports");
                    });
                    self.abraxas_feed(ui, k, universe, home);
                },
            );
            ui.ctx().data_mut(|data| data.insert_temp(id, universe));
            return;
        }
        let panels = [
            crate::DockPanel::new(0, "Chat", [160.0, 70.0]).attached(),
            crate::DockPanel::new(1, "Universe messages", [160.0, 70.0]),
        ];
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), height.max(0.0)),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_max_height(height.max(0.0));
                crate::DockLayout::stored(
                    ui,
                    (
                        if wide {
                            "abraxas-feeds"
                        } else {
                            "abraxas-feeds-universe-first"
                        },
                        wide,
                        tabbed,
                    ),
                    || {
                        if wide {
                            crate::DockLayout::columns(&[(0, 1.7), (1, 1.0)])
                        } else {
                            crate::DockLayout::rows(&[(1, 1.0), (0, 1.7)])
                        }
                    },
                    &panels,
                    None,
                    |ui, id| self.abraxas_feed(ui, k, id == 1, home),
                );
            },
        );
    }

    fn abraxas_feed(&mut self, ui: &mut egui::Ui, k: Ink, universe: bool, home: bool) {
        crate::pinned_scroll(
            ui,
            egui::ScrollArea::vertical()
                .id_salt(("abraxas-feed-scroll", universe))
                .min_scrolled_height(0.0)
                .stick_to_bottom(true)
                .auto_shrink([false, false]),
            |ui| {
                ui.set_width(ui.available_width());
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                let visible: Vec<usize> = self
                    .conversation
                    .iter()
                    .enumerate()
                    .filter_map(|(n, line)| (line.from_universe == universe).then_some(n))
                    .collect();
                if visible.is_empty() {
                    if universe {
                        ui.colored_label(k.faint, "Incoming universe updates and God reports appear here. Reply using the main input below.");
                    } else if !self.abraxas_active() {
                        self.opening(ui, k);
                    }
                }
                let width = ui.available_width();
                let pretty = crate::prose::pretty();
                let sized: Vec<_> = visible
                    .iter()
                    .map(|n| {
                        let line = &self.conversation[*n];
                        (
                            crate::lazy::key_of((
                                *n,
                                line.at,
                                line.text.len(),
                                line.acts.len(),
                                line.updates.len(),
                                line.rite.is_some(),
                                pretty,
                            )),
                            // The work is folded under the answer: one
                            // header's height until it is opened.
                            crate::lazy::estimate_len(line.text.len(), width)
                                + if line.acts.is_empty() && line.updates.is_empty() {
                                    0.0
                                } else {
                                    24.0
                                },
                        )
                    })
                    .collect();
                crate::lazy::rows(
                    ui,
                    ("abraxas-feed-lines", universe),
                    visible.len(),
                    |n| sized[n].0,
                    |n| sized[n].1,
                    |ui, n| {
                        let index = visible[n];
                        let drawn = ui
                            .push_id(("abraxas-feed-line", index), |ui| {
                                self.line_ui(ui, k, index)
                            })
                            .response
                            .rect;
                        self.note_line(ui, drawn, index);
                    },
                );
                if universe {
                    self.upward_ui(ui, k);
                    self.schedules_ui(ui, k);
                } else {
                    if self.abraxas_active() {
                        // One narration for both surfaces: the paragraphs as
                        // they land, then the turn's steps folding under the
                        // spinner. `universe` keeps the fold's id distinct
                        // from Home's.
                        self.live_ui(
                            ui,
                            k,
                            if universe {
                                "abraxas-panel"
                            } else {
                                "abraxas-home"
                            },
                        );
                    }
                    if home {
                        self.queued_ui(ui, k);
                    }
                    if let Some(casting) = self.pending.clone() {
                        self.consent_ui(ui, k, &casting);
                    }
                    if let Some(notice) = self.notice.clone() {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(k.danger, notice);
                            if ui.small_button("Dismiss").clicked() {
                                self.notice = None;
                            }
                        });
                    }
                }
                // Keep the last baseline inside the clip after fractional
                // dock sizing and scroll offsets are rounded to pixels.
                ui.add_space(1.0);
            },
        );
    }

    /// What the running turn is doing, for the header and the spinner line:
    /// the latest paragraph it wrote, else the shared status. Never the step
    /// row — that is a command, and it stays in the rows below.
    fn live_status(&self) -> String {
        self.acts
            .iter()
            .rev()
            .find_map(|a| {
                a.say
                    .as_ref()
                    .map(|(_, why, _)| kaos_agent::progress::paragraph(why))
                    .filter(|why| !why.is_empty())
            })
            .unwrap_or_else(|| self.oracle_activity.clone())
    }

    /// One line across the top: who, what it is doing, and what it has cost.
    fn status_line(&mut self, ui: &mut egui::Ui, k: Ink, active: bool) {
        ui.horizontal(|ui| {
            ui.label(crate::kit::title("Abraxas", k, 18.0));
            ui.label(crate::kit::editorial("of the Pleroma", k, 15.0));
            ui.add_space(6.0);
            if active {
                let seconds = self
                    .oracle
                    .as_ref()
                    .map_or(0, |(_, began)| began.elapsed().as_secs());
                let written: u64 = self.acts.iter().map(|a| a.tokens_out).sum();
                let doing = self.live_status();
                crate::kit::badge(ui, k, State::Info, "working");
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "step {} · {} · {} written · {}",
                            self.acts.len(),
                            if seconds < 60 {
                                format!("{seconds}s")
                            } else {
                                took(seconds * 1000)
                            },
                            tokens(written),
                            doing.lines().next().unwrap_or_default()
                        ))
                        .size(12.0)
                        .color(k.faint),
                    )
                    .truncate(),
                );
            } else if self.pending.is_some() {
                crate::kit::badge(ui, k, State::Warning, "rites await you");
            } else if self.oracle_paused {
                crate::kit::badge(ui, k, State::Warning, "paused");
            } else {
                crate::kit::badge(ui, k, State::Success, "ready");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if active
                    && ui
                        .add_enabled(!self.abraxas_stopping(), egui::Button::new("Stop"))
                        .clicked()
                {
                    self.stop_abraxas();
                }
            });
        });
    }

    /// Nothing said yet: who this is, and a few ways to begin.
    fn opening(&mut self, ui: &mut egui::Ui, k: Ink) {
        ui.add_space(18.0);
        ui.label(
            RichText::new("What are we working on?")
                .font(kaos_system::ui::theme::semibold(28.0))
                .color(k.ink),
        );
        ui.label(
            RichText::new(
                "Abraxas runs this app: it reads and changes code, runs checks, drives every tab, and shapes the Multiverse — every change to it waits for your acceptance.",
            )
            .size(14.0)
            .color(k.mid),
        );
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            for suggestion in [
                "What is running right now, and is any of it stuck?",
                "Build a Pleroma that shows off the framework, spending at most $1",
                "Open the Runs tab and summarise the last five runs as a table",
                "Chart what each Aeon has spent",
            ] {
                if crate::kit::quiet(ui, k, suggestion).clicked() {
                    self.draft = suggestion.to_string();
                }
            }
        });
        ui.add_space(12.0);
        // Contour's one motif, measured: the golden spiral, a hairline in the
        // empty room under the introduction, behind nothing.
        let room = egui::Rect::from_min_max(
            egui::pos2(ui.max_rect().left(), ui.cursor().top() + 12.0),
            egui::pos2(ui.max_rect().right(), ui.clip_rect().bottom()),
        )
        .intersect(ui.clip_rect());
        if room.height() > 160.0 && room.width() > 420.0 {
            crate::kit::spiral(
                ui,
                room,
                egui::pos2(room.right() - 150.0, room.top() + room.height() * 0.45),
                2.2,
                2.45,
                k.rule,
            );
        }
    }

    /// What a right-click on line `n` offers: its words, and the mystery it
    /// carried when it carried one.
    pub(crate) fn note_line(&self, ui: &egui::Ui, drawn: egui::Rect, n: usize) {
        let Some(line) = self.conversation.get(n) else {
            return;
        };
        crate::chrome::note_target(
            ui,
            drawn,
            crate::chrome::Target::Copy {
                what: "message".into(),
                text: line.text.clone(),
            },
        );
        if let Some(source) = &line.rite {
            crate::chrome::note_target(
                ui,
                drawn,
                crate::chrome::Target::Copy {
                    what: "mystery".into(),
                    text: source.clone(),
                },
            );
        }
    }

    fn line_ui(&mut self, ui: &mut egui::Ui, k: Ink, n: usize) {
        let line = &self.conversation[n];
        ui.add_space(10.0);
        if line.from_user {
            crate::god::render::person_message(
                ui,
                &line.text,
                k,
                &crate::timestamp::millis(line.at),
            );
            return;
        }
        let (acts, updates, text, rite) = (
            line.acts.clone(),
            line.updates.clone(),
            line.text.clone(),
            line.rite.clone(),
        );
        // A question with fixed answers is asked with buttons, not shown as
        // the block Abraxas wrote it in.
        let (text, choice) = match kaos_universe::abraxas::choice::split(&text) {
            Some((rest, choice)) => (rest, Some(choice)),
            None => (text, None),
        };
        crate::god::render::reply_message(
            ui,
            &text,
            k,
            None,
            Some(&crate::timestamp::millis(line.at)),
        );
        if let Some(choice) = choice {
            // Answered once the person has said anything after it.
            let answered = self
                .conversation
                .iter()
                .rposition(|line| line.from_user)
                .is_some_and(|said| said > n);
            if let Some(answer) = choice_ui(ui, k, &choice, answered) {
                self.hear(answer);
            }
        }
        if let Some(source) = &rite {
            crate::paint_rite_fold(ui, source, k);
        }
        completed_work_ui(ui, k, &acts, &updates, "abraxas-home-work", n);
    }

    /// The turn under way, on either surface: its narrated paragraphs as they
    /// land, the spinner with the phrase being narrated, the turn's steps
    /// (long turns fold the earlier ones), and the mind's last thought.
    /// `scope` keeps the fold's state distinct between the panes.
    fn live_ui(&mut self, ui: &mut egui::Ui, k: Ink, scope: &'static str) {
        // The turn flows in the transcript like the answer it becomes: its
        // narration, then the spinner and its steps — no box of its own and
        // no scroll of its own. The feed is the one scroll, pinned to the
        // bottom, so the newest line stays in view. A long turn stays short by
        // folding what is older behind a header, never by nesting a scroll.
        ui.add_space(10.0);
        const SAID: usize = 6;
        let updates = &self.oracle_updates;
        if updates.len() > SAID {
            egui::CollapsingHeader::new(
                RichText::new(format!("{} earlier updates", updates.len() - SAID))
                    .size(12.0)
                    .color(k.faint),
            )
            .id_salt((scope, "earlier-updates"))
            .show(ui, |ui| {
                crate::paint_stream_sections(
                    ui,
                    &updates[..updates.len() - SAID],
                    k,
                    "abraxas-live-updates-earlier",
                );
            });
        }
        crate::paint_stream_sections(
            ui,
            &updates[updates.len().saturating_sub(SAID)..],
            k,
            "abraxas-live-updates",
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            crate::kit::spinner(ui);
            let said = self.live_status();
            ui.add(egui::Label::new(RichText::new(said).size(13.0).color(k.mid)).truncate());
        });
        // Long turns keep the last dozen rows in view; the rest fold.
        const SHOWN: usize = 12;
        let acts = self.acts.clone();
        if acts.len() > SHOWN {
            egui::CollapsingHeader::new(
                RichText::new(format!("{} earlier steps", acts.len() - SHOWN))
                    .size(12.0)
                    .color(k.faint),
            )
            .id_salt((scope, "earlier"))
            .show(ui, |ui| acts_ui(ui, k, &acts[..acts.len() - SHOWN], false));
        }
        acts_ui(ui, k, &acts[acts.len().saturating_sub(SHOWN)..], true);
        if let Some(thought) = acts.last().map(|a| a.thought.trim().to_string()) {
            if !thought.is_empty() {
                ui.add_space(4.0);
                let shown: String = thought.chars().take(400).collect();
                ui.label(RichText::new(shown).italics().size(12.5).color(k.mid));
            }
        }
    }

    fn composer_ui(&mut self, ui: &mut egui::Ui, k: Ink, active: bool) {
        let mut send = false;
        let mut queue = false;
        let mut btw = false;
        self.btw_card(ui, k);
        egui::Frame::none()
            .fill(k.chrome)
            .stroke(Stroke::new(1.0, k.control()))
            .rounding(12.0)
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                self.upward_reply_ui(ui, k);
                let busy = active || self.applying.is_some() || self.abraxas_stopping();
                crate::history::before(ui, crate::history::Chat::Abraxas, "abraxas-home", &mut self.draft);
                let edit = ui.add(
                    egui::TextEdit::multiline(&mut self.draft)
                        .id(ui.make_persistent_id("abraxas-home-draft"))
                        .frame(false)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .font(egui::FontId::proportional(15.0))
                        .hint_text(if self.upward.reply_to.is_some() {
                            "Your reply to the selected report…"
                        } else if busy {
                            "Abraxas is working — Enter queues this for after, Steer sends it into this turn, btw asks on the side"
                        } else {
                            "Ask Abraxas anything, or tell it what should be true…"
                        }),
                );
                crate::history::after(ui, crate::history::Chat::Abraxas, "abraxas-home", &edit, &self.draft);
                let entered = edit.has_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                if entered {
                    while self.draft.ends_with('\n') {
                        self.draft.pop();
                    }
                }
                ui.add_space(6.0);
                let model_width = ui.available_width().min(210.0);
                ui.horizontal_wrapped(|ui| {
                    ui.allocate_ui(Vec2::new(model_width, 24.0), |ui| {
                        ui.set_max_width(model_width);
                        let hint = self.model_hint();
                        crate::completing_field(
                            ui,
                            "abraxas-home-model",
                            &mut self.model,
                            &kaos_agent::provider::model_choices(),
                            &hint,
                            k.faint,
                        );
                    });
                    crate::prose::toggle(ui);
                    let mut on = self.auto_accept;
                    if ui
                        .checkbox(&mut on, "Auto-accept")
                        .on_hover_text("Proposed rites apply as they arrive; destructive plans still wait for you. One setting for every Abraxas view.")
                        .changed()
                    {
                        self.set_auto_accept(on);
                    }
                    self.keep_working_toggle(ui);
                });
                ui.horizontal_wrapped(|ui| {
                    let written = !self.draft.trim().is_empty();
                    ui.add_enabled_ui(written, |ui| {
                        if busy {
                            queue = crate::kit::primary(ui, k, "Queue").clicked() || (entered && written);
                            if active
                                && self.upward.reply_to.is_none()
                                && !self.abraxas_stopping()
                                && crate::kit::quiet(ui, k, "Steer now")
                                    .on_hover_text("Deliver into the running turn at its next step")
                                    .clicked()
                            {
                                send = true;
                            }
                        } else {
                            send = crate::kit::primary(ui, k, "Ask").clicked() || (entered && written);
                        }
                        if crate::kit::quiet(ui, k, "btw")
                            .on_hover_text("Open a side chat with Abraxas beside this one: answered at once while the turn keeps going, and nothing joins the conversation. A draft here is asked there (or start a message with /btw)")
                            .clicked()
                        {
                            btw = true;
                        }
                    });
                });
                if kaos_agent::provider::Spec::parse(&self.abraxas_model()).kind
                    == kaos_agent::provider::Kind::Simulated
                {
                    ui.colored_label(k.danger, "KAOS_MODEL is not set \u{2014} set it in Settings");
                } else if ui.available_width() > 250.0 {
                    ui.label(
                        RichText::new("Enter to send · Shift+Enter for a new line")
                            .size(11.5)
                            .color(k.faint),
                    );
                }
            });
        if btw {
            let question = std::mem::take(&mut self.draft);
            let question = question
                .trim()
                .strip_prefix("/btw")
                .unwrap_or(question.trim())
                .trim()
                .to_string();
            self.ask_btw(question);
        } else if (queue || send) && self.try_btw() {
        } else if queue {
            let message = std::mem::take(&mut self.draft);
            crate::history::remember(crate::history::Chat::Abraxas, &message);
            if !self.submit_upward_reply(&message) {
                self.queue_message(message);
            }
        } else if send {
            let message = std::mem::take(&mut self.draft);
            crate::history::remember(crate::history::Chat::Abraxas, &message);
            if !self.submit_upward_reply(&message) {
                self.summon(message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incoming_messages_sit_beside_or_above_chat_with_one_composer() {
        let store = super::super::tests::scratch("parallel-feeds");
        let mut studio = Studio::open_in(store.clone());
        // Keep the warning assertion independent of the developer's ambient
        // KAOS_MODEL; this fixture intentionally exercises the simulated path.
        studio.model = "sim".into();
        studio.oracle_session_dir = store.join("sessions");
        studio.remember_line(false, "MAIN_CHAT_MARKER".into());
        studio.remember_event(false, "UNIVERSE_EVENT_MARKER".into());
        for light in [true, false] {
            for width in [1200.0, 380.0] {
                let ctx = crate::test_context();
                let ink = Ink::in_mode(light);
                crate::theme::install_theme(&ctx, ink);
                let mut atlas = super::super::shot::Atlas::default();
                let mut output = None;
                for _ in 0..5 {
                    let drawn = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                Vec2::new(width, 900.0),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default()
                                .show(ctx, |ui| studio.abraxas_chat(ui, ink, 500.0));
                        },
                    );
                    atlas.absorb(&drawn);
                    output = Some(drawn);
                }
                let output = output.unwrap();
                let labels: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) => Some((
                            text.galley.text(),
                            text.galley.rect.translate(text.pos.to_vec2()),
                            shape.clip_rect,
                        )),
                        _ => None,
                    })
                    .collect();
                let visible = |label| {
                    labels
                        .iter()
                        .find(|(text, rect, clip)| text.contains(label) && rect.intersects(*clip))
                        .unwrap_or_else(|| panic!("Missing visible {label} at {width}"))
                };
                let main = visible("MAIN_CHAT_MARKER").1;
                let event = visible("UNIVERSE_EVENT_MARKER").1;
                if width >= 620.0 {
                    assert!(event.left() > main.right());
                } else {
                    assert!(event.bottom() < main.top());
                }
                assert_eq!(
                    labels
                        .iter()
                        .filter(|(text, _, _)| text.contains("Ask Abraxas anything"))
                        .count(),
                    1
                );
                assert!(
                    visible("Ask Abraxas anything").1.top() >= main.bottom().max(event.bottom())
                );
                assert!(!labels
                    .iter()
                    .any(|(text, _, _)| text.contains("Your direction or reply for this God")));

                let control_labels = [
                    "Auto-accept",
                    "Keep working when closed",
                    "KAOS_MODEL is not set",
                    "Ask",
                ];
                let controls: Vec<_> = labels
                    .iter()
                    .filter(|(text, _, _)| {
                        control_labels.iter().any(|label| {
                            *text == *label || (*label != "Ask" && text.starts_with(label))
                        })
                    })
                    .collect();
                assert_eq!(controls.len(), 4);
                for (n, (_, rect, clip)) in controls.iter().enumerate() {
                    assert!(
                        clip.contains_rect(*rect),
                        "composer control clipped at {width}"
                    );
                    for (_, other, _) in &controls[n + 1..] {
                        assert!(
                            !rect.intersects(*other),
                            "composer controls overlap at {width}: {rect:?} versus {other:?}"
                        );
                    }
                }
                if let Some(dir) = std::env::var_os("KAOS_FEED_SHOTS") {
                    let dir = std::path::PathBuf::from(dir);
                    std::fs::create_dir_all(&dir).unwrap();
                    super::super::shot::rasterise(&ctx, output, ink, &atlas)
                        .save_png(dir.join(format!(
                            "feeds-{}-{width}.png",
                            if light { "light" } else { "dark" }
                        )))
                        .unwrap();
                }
            }
        }
        drop(studio);
        let _ = std::fs::remove_dir_all(store);
    }

    #[test]
    fn a_step_reads_as_a_verb_and_what_it_acted_on() {
        let act = Act::of(&json!({
            "kind": "bash", "tool": "bash: cargo test -p kaos", "took_ms": 2300,
            "tokens_out": 1200, "say": {"what": "bash: cargo test", "why": "Checking the fix", "how": "1.2k written · 40s"}
        }));
        assert_eq!(act.row(), ("Run", "cargo test -p kaos".to_string()));
        assert_eq!(act.say.as_ref().unwrap().1, "Checking the fix");
        assert_eq!(
            Act::of(&act.saved()),
            Act {
                thought: String::new(),
                seen: String::new(),
                ..act.clone()
            }
        );
        let read = Act::of(&json!({"kind": "read", "tool": "read_file src/lib.rs"}));
        assert_eq!(read.row(), ("Read", "src/lib.rs".to_string()));
        assert_eq!(took(2300), "2.3s");
        assert_eq!(took(125_000), "2m 5s");
        assert_eq!(tokens(14_200), "14.2k");
    }
}
