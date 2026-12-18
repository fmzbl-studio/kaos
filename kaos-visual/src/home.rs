//! Home: the place Kaos opens on.
//!
//! Every other tab is a tool. Home is the question before the tool: what are
//! you working on? It answers with one composer that starts a conversation,
//! the few ways to begin a workflow, and the state of the work already under
//! way — what is waiting for you first, then what is running, then what you
//! can pick up again. Nothing here is a second implementation of a tool; each
//! row hands off to the tab that owns the work.

use eframe::egui;
use egui::{Align, Color32, Layout, RichText, Sense, Stroke, Vec2};
use kaos_core::run_model::State;

use crate::chrome::{Command, Place};
use crate::icons::{self, Icon};
use crate::theme::blend;
use crate::{ChatPane, Editor, Ink, Pane};

/// How many retained conversations Home offers to resume.
const RECENT: usize = 5;

/// What Home keeps between frames: the conversations it last read from disk.
/// (The draft is Abraxas's own.) Sessions are disk state, so they are read on arrival and
/// on request, never per frame.
#[derive(Default)]
pub(crate) struct HomePane {
    recent: Vec<kaos_core::sessions::Summary>,
    loaded: bool,
    /// The list being read: every saved conversation is opened to summarise it,
    /// which a window that has yet to paint should not wait for.
    reading: Option<std::sync::mpsc::Receiver<Vec<kaos_core::sessions::Summary>>>,
}

impl HomePane {
    fn ensure_loaded(&mut self, ctx: &egui::Context) {
        if let Some(reading) = &self.reading {
            match reading.try_recv() {
                Ok(recent) => {
                    self.recent = recent;
                    self.reading = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.reading = None,
            }
        }
        if self.loaded {
            return;
        }
        self.loaded = true;
        let (send, receive) = std::sync::mpsc::channel();
        let wake = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("home-recent".into())
            .spawn(move || {
                let mut recent = kaos_core::sessions::Store::default_store().list();
                recent.sort_by(|a, b| b.updated.cmp(&a.updated));
                recent.retain(|summary| summary.turns > 0);
                recent.truncate(RECENT);
                let _ = send.send(recent);
                wake.request_repaint();
            });
        if spawned.is_ok() {
            self.reading = Some(receive);
        }
    }

    /// Read the list again; what is showing stays until the new one arrives.
    fn refresh(&mut self) {
        self.loaded = false;
    }
}

/// Something on Home that wants the person, most urgent first.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Waiting {
    /// A run stopped before a model call it needs permission for.
    Permission { run: u64, label: String },
    /// A run stopped at a `&` port or a fork, waiting for an answer.
    Answer { run: u64, label: String },
    /// A conversation answered while its tab was not being looked at.
    Reply {
        tab: kaos_core::tabs::TabId,
        title: String,
    },
}

/// A handoff from Home to the tab that owns the work.
enum Go {
    Command(Command),
    Resume(String),
    Run(u64),
    Tab(kaos_core::tabs::TabId),
    Refresh,
    Inbox(Option<String>),
}

/// A run's name in a list: its file when it has one, else its first line.
pub(crate) fn run_label(run: &crate::runs::Run) -> String {
    run.source_path
        .as_deref()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| run.preview())
}

impl Editor {
    /// Open Home, or bring it to the front if it is already open.
    pub(crate) fn open_home(&mut self) {
        let existing = self
            .tabs
            .iter()
            .find_map(|tab| matches!(tab.content, Pane::Home(_)).then_some(tab.id));
        match existing {
            Some(id) => {
                self.tabs.select(id);
            }
            None => {
                self.tabs.open("home", Pane::Home(HomePane::default()));
            }
        }
        if let Some(Pane::Home(home)) = self.tabs.active_mut() {
            home.refresh();
        }
    }

    /// Open on Home rather than on a blank canvas. A drawing or program named
    /// on the command line is still what opens; only the empty start changes.
    pub(crate) fn land_on_home(&mut self) {
        let blank: Vec<kaos_core::tabs::TabId> = self
            .tabs
            .iter()
            .filter(|tab| matches!(&tab.content, Pane::Mandala(doc) if doc.mandala.is_empty()))
            .map(|tab| tab.id)
            .collect();
        if blank.len() != self.tabs.len() {
            return;
        }
        self.open_home();
        for id in blank {
            self.tabs.close(id);
        }
    }

    /// Everything waiting for the person, most urgent first.
    pub(crate) fn waiting(&self) -> Vec<Waiting> {
        let mut out = Vec::new();
        for run in &self.runs.runs {
            if run.state == State::AwaitingPermission {
                out.push(Waiting::Permission {
                    run: run.id,
                    label: run_label(run),
                });
            } else if run.awaiting_port().is_some() {
                out.push(Waiting::Answer {
                    run: run.id,
                    label: run_label(run),
                });
            }
        }
        for tab in self.tabs.iter() {
            if let Pane::Chat(chat) = &tab.content {
                if chat.wants_attention {
                    out.push(Waiting::Reply {
                        tab: tab.id,
                        title: tab.title.clone(),
                    });
                }
            }
        }
        out
    }

    /// Start a conversation that opens on `said` already sent.
    pub(crate) fn ask(&mut self, said: String) {
        let said = said.trim().to_string();
        if said.is_empty() {
            return;
        }
        let default_model = self.runs.model.trim().to_string();
        let mut chat = ChatPane::default();
        chat.session.cwd = self.cwd.display().to_string();
        chat.begin_from_browser(&default_model);
        let session = chat.session.id.clone();
        let title: String = said
            .lines()
            .next()
            .unwrap_or("chat")
            .chars()
            .take(28)
            .collect();
        self.tabs.open(title, Pane::Chat(chat));
        self.dispatch_chat_turn(&session, said);
    }

    /// Open a retained conversation, reusing its tab when it has one.
    pub(crate) fn resume_chat(&mut self, session: &str) {
        let found = self.tabs.iter().find_map(|tab| {
            matches!(&tab.content, Pane::Chat(chat) if chat.session.id == session).then_some(tab.id)
        });
        if let Some(tab) = found {
            self.tabs.select(tab);
            return;
        }
        match kaos_core::sessions::Store::default_store().load(session) {
            Ok(loaded) => {
                let title = loaded.title();
                let mut chat = ChatPane {
                    browsing: false,
                    session: loaded,
                    ..ChatPane::default()
                };
                chat.restore_usage();
                let title = if title.trim().is_empty() {
                    "chat".to_string()
                } else {
                    title.chars().take(28).collect()
                };
                self.tabs.open(title, Pane::Chat(chat));
            }
            Err(error) => self.notice = Some(format!("could not open conversation: {error}")),
        }
    }

    /// Bring one run to the front on its own tab.
    pub(crate) fn focus_run(&mut self, id: u64) {
        let existing = self
            .tabs
            .iter()
            .find_map(|tab| matches!(tab.content, Pane::Run(open) if open == id).then_some(tab.id));
        match existing {
            Some(tab) => {
                self.tabs.select(tab);
            }
            None => {
                self.tabs.open(format!("run #{id}"), Pane::Run(id));
            }
        }
        self.runs.selected = Some(id);
    }

    pub(crate) fn home_tab(&mut self, ui: &mut egui::Ui) {
        self.refresh_inbox(false);
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
        let inbox_items = self.inbox.items.clone();
        let k = self.ink;
        let waiting = self.waiting();
        let running: Vec<(u64, String, String, std::time::Duration)> = self
            .runs
            .runs
            .iter()
            .filter(|run| !run.state.terminal() && run.state != State::AwaitingPermission)
            .filter(|run| run.awaiting_port().is_none())
            .map(|run| (run.id, run_label(run), run.status_label(), run.elapsed()))
            .collect();
        let Some(Pane::Home(home)) = self.tabs.active_mut() else {
            return;
        };
        home.ensure_loaded(ui.ctx());
        let mut go: Option<Go> = None;

        // Abraxas is the page: the conversation takes the main column and
        // the height of the tab; everything else Home used to lead with —
        // what needs you, what runs, where to pick up, how the Multiverse
        // stands — is the column beside it, or below it when there is no
        // room beside.
        let page = ui.available_rect_before_wrap();
        let wide = page.width() >= 1080.0;
        let gutter = 24.0;
        let side_width = if wide {
            320.0
        } else {
            page.width() - 2.0 * gutter
        };
        let main_width = if wide {
            (page.width() - side_width - 3.0 * gutter).min(880.0)
        } else {
            page.width() - 2.0 * gutter
        };
        let left = if wide {
            page.left() + ((page.width() - main_width - side_width - gutter) / 2.0).max(gutter)
        } else {
            page.left() + gutter
        };
        let main = egui::Rect::from_min_size(
            egui::pos2(left, page.top() + 16.0),
            Vec2::new(
                main_width,
                if wide {
                    page.height() - 24.0
                } else {
                    (page.height() * 0.72).max(420.0)
                },
            ),
        );
        let side = if wide {
            egui::Rect::from_min_max(
                egui::pos2(main.right() + gutter, page.top() + 16.0),
                egui::pos2(main.right() + gutter + side_width, page.bottom() - 8.0),
            )
        } else {
            egui::Rect::from_min_max(
                egui::pos2(left, main.bottom() + 16.0),
                egui::pos2(left + side_width, page.bottom() - 8.0),
            )
        };

        let mut abraxas = self.abraxas.take();
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(main), |ui| {
            match abraxas.as_deref_mut() {
                Some(abraxas) => {
                    // The composer and the status line keep their own room.
                    let transcript = (main.height() - 190.0).max(200.0);
                    abraxas.abraxas_chat(ui, k, transcript);
                }
                None => {
                    ui.label(
                        RichText::new("Opening chat…")
                            .size(14.0)
                            .color(k.mid),
                    );
                }
            }
        });
        let glance = abraxas.as_deref_mut().map(|studio| studio.glance(ui.ctx()));
        if let Some(studio) = abraxas.as_deref_mut() {
            studio.read_attention();
        }
        self.abraxas = abraxas;
        let Some(Pane::Home(home)) = self.tabs.active_mut() else {
            return;
        };

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(side), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("home_side")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(side.width());
                    ui.spacing_mut().item_spacing.y = 6.0;
                    if let Some(selected) = crate::inbox::preview(ui, k, &inbox_items) {
                        go = Some(Go::Inbox(selected));
                    }
                    ui.add_space(18.0);
                    // The Multiverse, said in a sentence with the way there.
                    if multiverse_glance(ui, k, glance.as_ref()) {
                        go = Some(Go::Command(Command::Go(Place::Multiverse)));
                    }

                    if !waiting.is_empty() {
                        ui.add_space(18.0);
                        section(ui, k, "Needs you");
                        for item in &waiting {
                            let (icon, title, detail, tone, next) = match item {
                                Waiting::Permission { run, label } => (
                                    Icon::Zap,
                                    label.clone(),
                                    format!("Run #{run} asks to call a model"),
                                    k.accent,
                                    Go::Run(*run),
                                ),
                                Waiting::Answer { run, label } => (
                                    Icon::Fork,
                                    label.clone(),
                                    format!("Run #{run} waits for your answer"),
                                    k.accent,
                                    Go::Run(*run),
                                ),
                                Waiting::Reply { tab, title } => (
                                    Icon::Chat,
                                    title.clone(),
                                    "A reply is ready".to_string(),
                                    k.secondary,
                                    Go::Tab(*tab),
                                ),
                            };
                            if row(ui, k, icon, &title, &detail, Some(tone), "Open").clicked() {
                                go = Some(next);
                            }
                        }
                    }

                    if !running.is_empty() {
                        ui.add_space(18.0);
                        section(ui, k, "In progress");
                        for (id, label, status, elapsed) in &running {
                            let detail = format!(
                                "#{id} · {} · {}",
                                sentence(status),
                                kaos_core::run_model::clock(*elapsed)
                            );
                            if row(ui, k, Icon::Activity, label, &detail, None, "Follow").clicked()
                            {
                                go = Some(Go::Run(*id));
                            }
                        }
                    }

                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        section(ui, k, "Pick up where you left off");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icons::button(ui, Icon::Refresh, "Refresh the list").clicked() {
                                go = Some(Go::Refresh);
                            }
                        });
                    });
                    if home.recent.is_empty() {
                        ui.label(
                            RichText::new("Your conversations are kept here to come back to.")
                                .size(12.5)
                                .color(k.faint),
                        );
                    }
                    for summary in &home.recent {
                        let title = if summary.title.trim().is_empty() {
                            "Untitled conversation".to_string()
                        } else {
                            summary.title.clone()
                        };
                        let detail = format!(
                            "{} turn{} · {}",
                            summary.turns,
                            crate::plural(summary.turns),
                            ago(summary.updated)
                        );
                        if row(ui, k, Icon::Chat, &title, &detail, None, "Resume").clicked() {
                            go = Some(Go::Resume(summary.id.clone()));
                        }
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("All conversations →").size(12.5).color(k.mid),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        go = Some(Go::Command(Command::Go(Place::Chat)));
                    }

                    ui.add_space(18.0);
                    section(ui, k, "Start with a workflow");
                    for (icon, title, detail, command) in [
                        (
                            Icon::Sparkles,
                            "Generate a workflow",
                            "A model drafts the Rebis",
                            Command::Genesis,
                        ),
                        (
                            Icon::Code,
                            "Write Rebis",
                            "Open source, check it, run it",
                            Command::NewSource,
                        ),
                        (
                            Icon::Mandala,
                            "Draw a workflow",
                            "Kaos writes the source",
                            Command::NewMandala,
                        ),
                    ] {
                        if row(ui, k, icon, title, detail, None, "Open").clicked() {
                            go = Some(Go::Command(command));
                        }
                    }
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new("Ctrl K opens every place and command")
                            .monospace()
                            .size(11.0)
                            .color(k.faint),
                    );
                    ui.add_space(24.0);
                });
        });

        match go {
            Some(Go::Command(command)) => self.execute(ui.ctx(), command),
            Some(Go::Inbox(selected)) => self.open_inbox(selected),
            Some(Go::Resume(session)) => self.resume_chat(&session),
            Some(Go::Run(id)) => self.focus_run(id),
            Some(Go::Tab(tab)) => {
                self.tabs.select(tab);
            }
            Some(Go::Refresh) => {
                if let Some(Pane::Home(home)) = self.tabs.active_mut() {
                    home.refresh();
                }
            }
            None => {}
        }
    }
}

/// The Multiverse as one short card: where it stands, in a sentence and a
/// state, and the button that goes there. Answers whether it was pressed.
fn multiverse_glance(
    ui: &mut egui::Ui,
    k: Ink,
    glance: Option<&crate::multiverse::Glance>,
) -> bool {
    use crate::theme::State;
    let mut open = false;
    section(ui, k, "The Multiverse");
    egui::Frame::none()
        .stroke(egui::Stroke::new(1.0, k.rule))
        .rounding(12.0)
        .inner_margin(egui::Margin::symmetric(18.0, 14.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // A narrow column's card: the words, then the way there.
            {
                {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let empty = glance.is_none_or(|g| g.aeons == 0 && g.archons == 0);
                    let name = glance
                        .map(|g| g.name.trim())
                        .filter(|name| !name.is_empty())
                        .unwrap_or("The Pleroma");
                    ui.label(
                        RichText::new(name)
                            .font(kaos_system::ui::theme::semibold(15.0))
                            .color(k.ink),
                    );
                    ui.label(
                        RichText::new(match glance {
                            Some(g) if !empty => describe(g),
                            _ => "Nothing brought forth yet. Ask Abraxas to shape an Aeon, or build one on the map.".to_string(),
                        })
                        .size(13.0)
                        .color(k.mid),
                    );
                    if let Some(g) = glance.filter(|_| !empty) {
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let mut any = false;
                            if g.awaiting > 0 {
                                crate::kit::badge(ui, k, State::Warning, &format!("{} to review", g.awaiting));
                                any = true;
                            }
                            if g.failed > 0 {
                                crate::kit::badge(ui, k, State::Danger, &format!("{} failed", g.failed));
                                any = true;
                            }
                            if g.working > 0 {
                                crate::kit::badge(ui, k, State::Info, &format!("{} working", g.working));
                                any = true;
                            }
                            if g.held > 0 {
                                crate::kit::badge(ui, k, State::Accent, &format!("{} paused", g.held));
                                any = true;
                            }
                            if !any {
                                crate::kit::badge(ui, k, State::Success, "Quiet");
                            }
                        });
                    }
                }
                ui.add_space(8.0);
                if crate::kit::quiet(ui, k, "Open the Multiverse →")
                    .on_hover_text("The map, and every Aeon, Archon and Angel")
                    .clicked()
                {
                    open = true;
                }
            }
        });
    open
}

/// The numbers, as a sentence.
fn describe(g: &crate::multiverse::Glance) -> String {
    let count =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut line = format!(
        "{}, {} and {}",
        count(g.aeons, "Aeon", "Aeons"),
        count(g.archons, "Archon", "Archons"),
        count(g.angels, "Angel", "Angels"),
    );
    if let Some(spend) = &g.spend {
        line.push_str(&format!(" · spent {spend}"));
    }
    line.push('.');
    line
}

fn section(ui: &mut egui::Ui, k: Ink, title: &str) {
    ui.label(
        RichText::new(title.to_uppercase())
            .monospace()
            .size(11.0)
            .color(k.faint),
    );
}

/// One line of work: icon, what it is, where it stands, and the next step.
fn row(
    ui: &mut egui::Ui,
    k: Ink,
    icon: Icon,
    title: &str,
    detail: &str,
    tone: Option<Color32>,
    action: &str,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 48.0), Sense::click());
    let hovered = response.hovered();
    let fill = match (tone, hovered) {
        (Some(tone), _) => blend(k.chrome, tone, if hovered { 0.14 } else { 0.08 }),
        (None, true) => blend(k.chrome, k.ink, 0.04),
        (None, false) => k.chrome,
    };
    ui.painter().rect(
        rect,
        8.0,
        fill,
        Stroke::new(1.0, tone.map_or(k.rule, |tone| blend(k.rule, tone, 0.45))),
    );
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 22.0, rect.center().y),
        Vec2::splat(16.0),
    );
    icons::paint(ui, icon, icon_rect, tone.unwrap_or(k.mid));
    let text_width = (width - 150.0).max(80.0);
    let title_galley = ui.painter().layout(
        title.lines().next().unwrap_or_default().to_string(),
        kaos_system::ui::theme::medium(13.5),
        k.ink,
        text_width,
    );
    let title_galley = if title_galley.rows.len() > 1 {
        let mut job = egui::text::LayoutJob::simple_singleline(
            title.lines().next().unwrap_or_default().to_string(),
            kaos_system::ui::theme::medium(13.5),
            k.ink,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(text_width);
        ui.fonts(|fonts| fonts.layout_job(job))
    } else {
        title_galley
    };
    ui.painter().galley(
        egui::pos2(rect.left() + 42.0, rect.top() + 7.0),
        title_galley,
        k.ink,
    );
    ui.painter().text(
        egui::pos2(rect.left() + 42.0, rect.top() + 27.0),
        egui::Align2::LEFT_TOP,
        detail,
        egui::FontId::proportional(12.0),
        k.mid,
    );
    let label = format!("{action} →");
    ui.painter().text(
        egui::pos2(rect.right() - 14.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        label,
        kaos_system::ui::theme::medium(12.5),
        if hovered { k.accent } else { k.mid },
    );
    ui.add_space(2.0);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// `RUNNING · background` as `Running · background`.
fn sentence(label: &str) -> String {
    label
        .split(" \u{00b7} ")
        .enumerate()
        .map(|(index, part)| {
            if index == 0 {
                let lower = part.to_lowercase();
                let mut chars = lower.chars();
                chars
                    .next()
                    .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
                    .unwrap_or_default()
            } else {
                part.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" \u{00b7} ")
}

/// A Unix time as "just now", "12 minutes ago", "3 days ago".
pub(crate) fn ago(updated: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Sessions record seconds; tolerate a store that wrote milliseconds.
    let updated = if updated > 100_000_000_000 {
        updated / 1000
    } else {
        updated
    };
    let seconds = now.saturating_sub(updated);
    let (count, unit) = match seconds {
        0..=59 => return "just now".to_string(),
        60..=3599 => (seconds / 60, "minute"),
        3600..=86_399 => (seconds / 3600, "hour"),
        _ => (seconds / 86_400, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Home says the Multiverse in one sentence, counted properly.
    #[test]
    fn the_multiverse_is_one_sentence_on_home() {
        let g = crate::multiverse::Glance {
            aeons: 1,
            archons: 3,
            angels: 7,
            spend: Some("$0.42".into()),
            ..Default::default()
        };
        assert_eq!(
            describe(&g),
            "1 Aeon, 3 Archons and 7 Angels · spent $0.42."
        );
    }
    use kaos_core::visual::Mandala;

    /// The same scratch store the editor's own tests use, so nothing here
    /// writes into a real `~/.kaos`.
    fn scratch_session_store() {
        use std::sync::Once;
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let dir = std::env::temp_dir()
                .join(format!("kaos-visual-test-sessions-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            std::env::set_var("KAOS_SESSION_DIR", &dir);
        });
    }

    #[test]
    fn an_empty_start_lands_on_home() {
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        editor.land_on_home();
        assert_eq!(
            editor.tabs.len(),
            1,
            "the blank canvas is replaced, not joined"
        );
        assert!(matches!(editor.tabs.active(), Some(Pane::Home(_))));
    }

    #[test]
    fn a_drawing_named_at_launch_still_opens_on_the_drawing() {
        scratch_session_store();
        let mandala = Mandala::from_rebis("(-> \"a\" \"b\")").expect("parses");
        let mut editor = Editor::new(mandala);
        editor.land_on_home();
        assert!(matches!(editor.tabs.active(), Some(Pane::Mandala(_))));
        assert!(!editor
            .tabs
            .iter()
            .any(|tab| matches!(tab.content, Pane::Home(_))));
    }

    #[test]
    fn opening_home_twice_keeps_one_home() {
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        editor.open_home();
        editor.execute(&egui::Context::default(), Command::NewSource);
        editor.open_home();
        let homes = editor
            .tabs
            .iter()
            .filter(|tab| matches!(tab.content, Pane::Home(_)))
            .count();
        assert_eq!(homes, 1);
        assert!(matches!(editor.tabs.active(), Some(Pane::Home(_))));
    }

    #[test]
    fn asking_from_home_opens_a_named_conversation_holding_the_question() {
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        editor.land_on_home();
        editor.ask("  What is a sigil?\nmore detail  ".to_string());
        let tab = editor
            .tabs
            .iter()
            .find(|tab| matches!(tab.content, Pane::Chat(_)))
            .expect("a conversation opened");
        assert_eq!(tab.title, "What is a sigil?");
        assert_eq!(
            editor.tabs.active_id(),
            Some(tab.id),
            "it came to the front"
        );
        let Some(Pane::Chat(chat)) = editor.tabs.get(tab.id) else {
            unreachable!()
        };
        assert!(
            !chat.browsing,
            "it opens on the conversation, not the history"
        );
        // No authority has been chosen yet, so the question is held, not lost.
        assert_eq!(
            chat.pending.as_deref(),
            Some("What is a sigil?\nmore detail")
        );
    }

    #[test]
    fn a_blank_question_opens_nothing() {
        scratch_session_store();
        let mut editor = Editor::new(Mandala::new());
        editor.land_on_home();
        editor.ask("   \n ".to_string());
        assert_eq!(editor.tabs.len(), 1);
    }

    #[test]
    fn home_is_in_the_command_palette() {
        let editor = Editor::new(Mandala::new());
        assert!(editor
            .palette_entries()
            .iter()
            .any(|entry| entry.command == Command::Go(Place::Home)));
    }

    #[test]
    fn a_status_label_reads_as_a_sentence() {
        assert_eq!(sentence("RUNNING"), "Running");
        assert_eq!(
            sentence("RUNNING \u{00b7} background"),
            "Running \u{00b7} background"
        );
    }

    #[test]
    fn ages_are_plain_language() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert_eq!(ago(now), "just now");
        assert_eq!(ago(now - 120), "2 minutes ago");
        assert_eq!(ago(now - 3600), "1 hour ago");
        assert_eq!(ago(now - 3 * 86_400), "3 days ago");
    }
}
