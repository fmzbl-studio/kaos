//! The application shell: the app bar, the navigation rail, the status bar
//! and the command palette.
//!
//! Everything a person uses to find their way around the window lives here,
//! so the panes themselves only draw their own work. Tabs are shown where
//! they are arranged — in the dock's own tab strips — and this shell answers
//! the questions a strip cannot: where am I, what can I open, what is running,
//! and what can I do next.

use eframe::egui;
use egui::{Align, Color32, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use kaos_core::tabs::TabId;
use kaos_system::ui::confirmation::Confirmation;
use kaos_system::ui::docking::DockLayout;

use crate::icons::{self, Icon};
use crate::theme::{blend, install_theme};
use crate::{
    completing_field, star_label, ChatPane, Doc, Editor, FilePickerAction, Pane, SigilPane,
    SourcePane, GENESIS_SOURCE,
};

const APP_BAR_HEIGHT: f32 = 52.0;

/// The header edits the actual binding, while its compact pill shows the
/// effective offline fallback when that binding is empty.
fn global_model_text(configured: Option<String>) -> (String, String) {
    let editable = configured.unwrap_or_default();
    let shown = if editable.trim().is_empty() {
        "sim".to_string()
    } else {
        editable.clone()
    };
    (editable, shown)
}
const STATUS_BAR_HEIGHT: f32 = 28.0;
const RAIL_COLLAPSED: f32 = 60.0;
const RAIL_EXPANDED: f32 = 228.0;
/// Three fixed 36px actions plus their vertical rhythm at the foot of the rail.
const RAIL_FOOTER_HEIGHT: f32 = 116.0;

/// The kinds of place the rail can take you. Several panes share a kind
/// (a lone run is still "runs"), which is what the rail highlights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Home,
    Inbox,
    Chat,
    Mandala,
    Source,
    God,
    Multiverse,
    /// The Multiverse as a workstation, in a tab of its own.
    Loom,
    System,
    Sigils,
    Drawn,
    Generation,
    Sound,
    Runs,
    Actions,
    Processes,
    #[cfg(feature = "browser")]
    Web,
    Settings,
    Plugins,
    Fork,
}

/// The experimental places, folded into the rail's Studio group.
const STUDIO: &[Place] = &[
    Place::Drawn,
    Place::Generation,
    Place::Sound,
    #[cfg(feature = "browser")]
    Place::Web,
];

impl Place {
    pub(crate) fn of(pane: &Pane) -> Place {
        match pane {
            Pane::Home(_) => Place::Home,
            Pane::Inbox(_) => Place::Inbox,
            Pane::Chat(_) => Place::Chat,
            Pane::Mandala(_) => Place::Mandala,
            Pane::Source(_) => Place::Source,
            Pane::God(_) => Place::God,
            Pane::Multiverse(studio) if studio.loom_app => Place::Loom,
            Pane::Multiverse(_) => Place::Multiverse,
            Pane::System(_) => Place::System,
            Pane::Sigils(_) => Place::Sigils,
            Pane::Ink(_) => Place::Drawn,
            Pane::Automata(_) => Place::Generation,
            Pane::Music(_) => Place::Sound,
            Pane::Runs | Pane::Run(_) | Pane::Graph(_) => Place::Runs,
            Pane::Actions => Place::Actions,
            Pane::Processes(_) => Place::Processes,
            #[cfg(feature = "browser")]
            Pane::Web(_) => Place::Web,
            Pane::Settings(_) => Place::Settings,
            Pane::Plugins(_) => Place::Plugins,
            Pane::Fork => Place::Fork,
        }
    }

    pub(crate) fn icon(self) -> Icon {
        match self {
            Place::Home => Icon::Home,
            Place::Inbox => Icon::Chat,
            Place::Chat => Icon::Chat,
            Place::Mandala => Icon::Mandala,
            Place::Source => Icon::Code,
            Place::God => Icon::Hierarchy,
            Place::Multiverse => Icon::Sparkles,
            Place::Loom => Icon::Loom,
            Place::System => Icon::Layers,
            Place::Sigils => Icon::Star,
            Place::Drawn => Icon::Pen,
            Place::Generation => Icon::Grid,
            Place::Sound => Icon::Waveform,
            Place::Runs => Icon::Activity,
            Place::Actions => Icon::Zap,
            Place::Processes => Icon::Terminal,
            #[cfg(feature = "browser")]
            Place::Web => Icon::Globe,
            Place::Settings => Icon::Sliders,
            Place::Plugins => Icon::Cube,
            Place::Fork => Icon::Fork,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Place::Home => "Home",
            Place::Inbox => "Abraxas Inbox",
            Place::Chat => "Chat",
            Place::Mandala => "Mandala",
            Place::Source => "Source",
            Place::God => "God",
            Place::Multiverse => "Multiverse",
            Place::Loom => "Loom",
            Place::System => "System",
            Place::Sigils => "Sigils",
            Place::Drawn => "Drawn sigils",
            Place::Generation => "Generation",
            Place::Sound => "Sound",
            Place::Runs => "Runs",
            Place::Actions => "Actions",
            Place::Processes => "Processes",
            #[cfg(feature = "browser")]
            Place::Web => "Web",
            Place::Settings => "Settings",
            Place::Plugins => "Plugins",
            Place::Fork => "Fork",
        }
    }

    /// Whether this place can hold more than one tab at once, and so is
    /// worth a "+" beside its row. The rest (Multiverse, System, Runs, Actions,
    /// Processes, Web, Settings, Fork) are singletons the row already
    /// raises or focuses.
    fn supports_new(self) -> bool {
        matches!(
            self,
            Place::Chat
                | Place::Mandala
                | Place::Source
                | Place::Sigils
                | Place::Drawn
                | Place::Generation
                | Place::Sound
        )
    }

    fn description(self) -> &'static str {
        match self {
            Place::Home => "Start something new or pick up where you left off",
            Place::Inbox => "Messages, questions, and requests for help from Abraxas",
            Place::Chat => "Ask, build, and refine with a model",
            Place::Mandala => "Compose a workflow as forms and flows",
            Place::Source => "Write, check, and run Rebis source",
            Place::God => "Direct a manager and its workers",
            Place::Multiverse => "Orchestrate universes, managers, and agents",
            Place::Loom => "The Multiverse as a workstation: transport, tracks, mixer",
            Place::System => "Design, price, inspect, and run an AI system",
            Place::Sigils => "Reuse your sigils and the standard library",
            Place::Drawn => "Sketch intent for a model to interpret",
            Place::Generation => "Explore a program as a cellular automaton",
            Place::Sound => "Hear a program as a Fibonacci reading",
            Place::Runs => "Follow live work and review retained output",
            Place::Actions => "Run rites and inspection commands",
            Place::Processes => "Control work that outlives this window",
            #[cfg(feature = "browser")]
            Place::Web => "Read and search the open web",
            Place::Settings => "Configure Kaos and its working environment",
            Place::Plugins => "Manage Scheme plugins and test automation hooks",
            Place::Fork => "Resolve a run waiting for a decision",
        }
    }
}

/// Everything the command palette and the rail can do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Command {
    Go(Place),
    New(Place),
    NewChat,
    /// A fresh side chat beside any chat already in flight — the visual
    /// counterpart of the terminal's `/btw QUESTION`.
    NewBtw,
    NewMandala,
    NewSource,
    Genesis,
    GoToTab(TabId),
    NextTab,
    PreviousTab,
    CloseTab,
    FloatTab,
    TearTab,
    LayoutTogether,
    LayoutColumns,
    LayoutRows,
    LayoutSpiral,
    LayoutReset,
    ToggleTheme,
    ToggleChroma,
    ToggleRail,
    ChangeDirectory,
    StopAll,
}

pub(crate) struct Entry {
    icon: Icon,
    label: String,
    detail: String,
    shortcut: &'static str,
    pub(crate) command: Command,
}

/// The palette's state between frames.
#[derive(Default)]
pub(crate) struct CommandPalette {
    open: bool,
    query: String,
    selected: usize,
    just_opened: bool,
}

/// The shell's own state between frames.
pub(crate) struct Shell {
    pub(crate) palette: CommandPalette,
    rail_expanded: bool,
    /// Whether the Studio group in the rail is unfolded.
    studio_open: bool,
}

impl Default for Shell {
    fn default() -> Self {
        Self {
            palette: CommandPalette::default(),
            rail_expanded: true,
            studio_open: false,
        }
    }
}

/// Subsequence match with a bonus for contiguous runs and word starts.
/// `None` when the query is not in the text at all.
pub(crate) fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    let query: Vec<char> = query
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if query.is_empty() {
        return Some(0);
    }
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let mut score = 0;
    let mut at = 0;
    let mut previous: Option<usize> = None;
    for wanted in query {
        let found = (at..text.len()).find(|&index| text[index] == wanted)?;
        score += 1;
        if previous == Some(found.wrapping_sub(1)) {
            score += 4;
        }
        if found == 0 || !text[found - 1].is_alphanumeric() {
            score += 3;
        }
        score -= i32::try_from(found - at).unwrap_or(i32::MAX).min(6);
        previous = Some(found);
        at = found + 1;
    }
    Some(score)
}

pub(crate) fn kbd(ui: &mut egui::Ui, text: &str) {
    let visuals = ui.visuals().clone();
    egui::Frame::none()
        .fill(visuals.widgets.inactive.weak_bg_fill)
        .stroke(visuals.widgets.noninteractive.bg_stroke)
        .rounding(4.0)
        .inner_margin(egui::Margin::symmetric(5.0, 1.0))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size(11.0)
                    .color(visuals.weak_text_color()),
            );
        });
}

impl Editor {
    /// The whole shell, in the order egui needs panels declared.
    pub(crate) fn chrome(&mut self, ctx: &egui::Context) {
        self.header(ctx);
        self.status_bar(ctx);
        self.nav_rail(ctx);
    }

    /// Window-level shortcuts that belong to the shell.
    pub(crate) fn shell_keys(&mut self, ctx: &egui::Context) {
        if self.confirmation.is_some() || self.pending_run.is_some() {
            return;
        }
        // Loom answers Ctrl+K with its own palette while it is on screen; its
        // Window menu still reaches this one.
        let loom = matches!(self.tabs.active(), Some(Pane::Multiverse(studio)) if studio.in_loom());
        let (palette, settings, rail, number) = ctx.input_mut(|i| {
            let palette = !loom
                && (i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)
                    || i.consume_key(
                        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                        egui::Key::P,
                    ));
            let settings = i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma);
            let rail = i.consume_key(egui::Modifiers::COMMAND, egui::Key::B);
            let keys = [
                egui::Key::Num1,
                egui::Key::Num2,
                egui::Key::Num3,
                egui::Key::Num4,
                egui::Key::Num5,
                egui::Key::Num6,
                egui::Key::Num7,
                egui::Key::Num8,
                egui::Key::Num9,
            ];
            let number = keys
                .iter()
                .position(|key| i.consume_key(egui::Modifiers::COMMAND, *key));
            (palette, settings, rail, number)
        });
        if palette {
            self.toggle_palette();
        }
        if settings {
            self.execute(ctx, Command::Go(Place::Settings));
        }
        if rail {
            self.execute(ctx, Command::ToggleRail);
        }
        if let Some(index) = number {
            let count = self.tabs.len();
            // Ctrl+9 is always the last tab, as in a browser.
            let index = if index == 8 {
                count.saturating_sub(1)
            } else {
                index
            };
            let target = self.tabs.iter().nth(index).map(|tab| tab.id);
            if let Some(id) = target {
                self.tabs.select(id);
            }
        }
    }

    /// Open the palette, or leave it open: Loom's Window menu reaches it.
    pub(crate) fn open_palette(&mut self) {
        if !self.shell.palette.open {
            self.toggle_palette();
        }
    }

    fn toggle_palette(&mut self) {
        let palette = &mut self.shell.palette;
        palette.open = !palette.open;
        palette.query.clear();
        palette.selected = 0;
        palette.just_opened = palette.open;
    }

    // ── app bar ──────────────────────────────────────────────────────────

    /// The top bar: where you are, search, and the session context
    /// (directory, model, work in flight, appearance).
    pub(crate) fn header(&mut self, ctx: &egui::Context) {
        let k = self.ink;
        egui::TopBottomPanel::top("header")
            .exact_height(APP_BAR_HEIGHT)
            .frame(
                egui::Frame::none()
                    .fill(k.chrome)
                    .inner_margin(egui::Margin::symmetric(14.0, 0.0))
                    .stroke(Stroke::new(1.0, k.rule)),
            )
            .show(ctx, |ui| {
                if self.confirmation.is_some() {
                    ui.disable();
                }
                let bar = ui.max_rect();
                // The lockup sits over the sidebar, so the brand and the
                // navigation read as one column and the rest of the bar
                // belongs to the work.
                let lockup_width = if self.shell.rail_expanded {
                    RAIL_EXPANDED - 14.0
                } else {
                    RAIL_COLLAPSED - 14.0
                };
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.allocate_ui_with_layout(
                        Vec2::new(lockup_width, bar.height()),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_width(lockup_width);
                            if self.shell.rail_expanded {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(
                                    RichText::new("Kaos")
                                        .font(kaos_system::ui::theme::semibold(19.0))
                                        .color(k.ink),
                                );
                            }
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        self.appearance_controls(ui);
                        self.work_indicator(ui);
                        ui.add_space(6.0);
                        self.model_picker(ui);
                        self.directory_chip(ui);
                        ui.add_space(4.0);
                        // Talking to Abraxas, from anywhere in the app, and
                        // whether it talks back.
                        self.mute_toggle(ui);
                        self.mic_button(ui);
                        // The command bar takes the middle of what is left.
                        let room = ui.available_width();
                        let width = room.min(460.0);
                        if width > 160.0 {
                            ui.add_space(((room - width) * 0.5).max(8.0));
                            self.search_button(ui, width);
                        }
                    });
                });
            });
    }

    fn search_button(&mut self, ui: &mut egui::Ui, width: f32) {
        let k = self.ink;
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::click());
        let hovered = response.hovered();
        // An input's edge is the control tone, stronger than a divider: it
        // is something to act on, not structure.
        ui.painter().rect(
            rect,
            6.0,
            k.ground,
            Stroke::new(1.0, if hovered { k.ink } else { k.control() }),
        );
        let icon = Rect::from_center_size(
            egui::pos2(rect.left() + 16.0, rect.center().y),
            Vec2::splat(14.0),
        );
        icons::paint(ui, Icon::Search, icon, k.mid);
        ui.painter().text(
            egui::pos2(rect.left() + 32.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Search, go anywhere, or run a command",
            FontId::proportional(13.0),
            k.faint,
        );
        if width > 300.0 {
            let chip = Rect::from_center_size(
                egui::pos2(rect.right() - 30.0, rect.center().y),
                Vec2::new(46.0, 20.0),
            );
            ui.painter()
                .rect(chip, 4.0, k.chrome, Stroke::new(1.0, k.rule));
            ui.painter().text(
                chip.center(),
                egui::Align2::CENTER_CENTER,
                "Ctrl K",
                FontId::monospace(10.5),
                k.mid,
            );
        }
        if response
            .on_hover_cursor(egui::CursorIcon::Text)
            .on_hover_text("Command palette · Ctrl+K")
            .clicked()
        {
            self.toggle_palette();
        }
    }

    /// A context pill in the header: an icon and a short value, a hover wash,
    /// the whole of it the click target.
    fn pill(ui: &mut egui::Ui, k: crate::Ink, icon: Icon, text: &str) -> egui::Response {
        let galley =
            ui.painter()
                .layout_no_wrap(text.to_string(), FontId::proportional(12.5), k.ink);
        let width = (galley.size().x + 38.0).min(220.0);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, 6.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        icons::paint(
            ui,
            icon,
            Rect::from_center_size(
                egui::pos2(rect.left() + 15.0, rect.center().y),
                Vec2::splat(14.0),
            ),
            k.mid,
        );
        let clip = Rect::from_min_max(
            egui::pos2(rect.left() + 28.0, rect.top()),
            egui::pos2(rect.right() - 8.0, rect.bottom()),
        );
        ui.painter_at(clip).galley(
            egui::pos2(clip.left(), rect.center().y - galley.size().y * 0.5),
            galley,
            k.ink,
        );
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn directory_chip(&mut self, ui: &mut egui::Ui) {
        let directory = self.cwd.display().to_string();
        let name = self
            .cwd
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| directory.clone());
        if Self::pill(ui, self.ink, Icon::Folder, &name)
            .on_hover_text(format!(
                "{directory}\nClick to change the working directory"
            ))
            .clicked()
        {
            self.execute(ui.ctx(), Command::ChangeDirectory);
        }
    }

    /// The global model, as a pill with its short name; the pill opens a
    /// search over every model the providers offer.
    ///
    /// Per-chat and per-run overrides live beside those things. The header is
    /// the one ubiquitous control, so its choice is the durable KAOS_MODEL
    /// binding used by Abraxas and every surface that follows the default.
    fn model_picker(&mut self, ui: &mut egui::Ui) {
        let k = self.ink;
        let catalogue = kaos_agent::catalogue::snapshot();
        let tab_id = self.tabs.active_id();
        // Keep the editable value empty when KAOS_MODEL is unset. `sim` is
        // the effective fallback shown by the pill, not text to inject back
        // into the field: injecting it made Delete self-undo every frame.
        let (mut model, shown) = global_model_text(kaos_core::config::setting("KAOS_MODEL"));
        // The bound model is always offered, even when no endpoint advertises
        // it: a picker must never open on a value it cannot show.
        let choices = kaos_agent::catalogue::picker_choices("", Some(&shown));
        let short = shown
            .rsplit(['/', ':'])
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&shown)
            .to_string();
        let pill = Self::pill(ui, k, Icon::Cpu, &short).on_hover_text(if model.is_empty() {
            "Global model (KAOS_MODEL): unset; using sim".to_string()
        } else {
            format!("Global model (KAOS_MODEL): {model}")
        });
        // Not an egui popup: the field inside opens its own completion list,
        // and egui keeps one popup at a time, so a popup here would close the
        // moment the list opened.
        let open_id = ui.make_persistent_id(("header-model-open", tab_id));
        let mut open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
        if pill.clicked() {
            open = !open;
        }
        let mut changed = false;
        if open {
            let area = egui::Area::new(open_id.with("area"))
                .order(egui::Order::Foreground)
                .fixed_pos(pill.rect.left_bottom() + Vec2::new(0.0, 6.0))
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_min_width(320.0);
                        ui.label(crate::kit::signpost("Global model (KAOS_MODEL)", k));
                        ui.add_space(4.0);
                        changed = completing_field(
                            ui,
                            &format!("header-model-{tab_id:?}"),
                            &mut model,
                            &choices,
                            "provider:model",
                            k.faint,
                        );
                        ui.add_space(4.0);
                        // What is known right now, in the popup's own words: how
                        // many minds run without adding anything, where they came
                        // from, and whether a fetch is still out.
                        let (line, colour) = if kaos_agent::catalogue::is_refreshing() {
                            ("refreshing the model catalogue…".to_string(), k.faint)
                        } else if let Some(error) = &catalogue.error {
                            (format!("last fetch failed: {error}"), k.danger)
                        } else {
                            (
                                format!(
                                    "{} ready · {} listed · empty uses the offline model",
                                    catalogue.available_count(),
                                    catalogue.selectors.len(),
                                ),
                                k.faint,
                            )
                        };
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(line).size(11.0).color(colour));
                            if ui
                                .add(egui::Button::new(RichText::new("refresh").size(11.0)))
                                .clicked()
                            {
                                kaos_agent::catalogue::begin_refresh();
                            }
                        });
                        if !catalogue.sources.is_empty() {
                            let detail = catalogue
                                .sources
                                .iter()
                                .map(|s| match &s.note {
                                    Some(note) => format!("{}: {note}", s.source.label()),
                                    None => format!("{}: {}", s.source.label(), s.found),
                                })
                                .collect::<Vec<_>>()
                                .join("\n");
                            ui.label(RichText::new(detail).size(10.5).color(k.faint));
                        }
                    });
                });
            let outside = ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|at| {
                        !area.response.rect.contains(at) && !pill.rect.contains(at)
                    })
            });
            let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
            // A click in the completion list lands outside the frame but is
            // the field's own; only a click that changed nothing closes it.
            if (outside && !changed && !ui.ctx().memory(|m| m.any_popup_open())) || escape {
                open = false;
            }
        }
        ui.data_mut(|d| d.insert_temp(open_id, open));
        if changed {
            if let Err(error) = self.set_global_model(&model) {
                self.notice = Some(error);
            }
        }
    }

    /// Change the process-wide default model and persist it. Explicit model
    /// choices owned by an individual chat, run, or Abraxas panel remain
    /// overrides; unpinned work observes this value immediately.
    pub(crate) fn set_global_model(&mut self, model: &str) -> Result<(), String> {
        let model = model.trim();
        kaos_core::config::set_value("KAOS_MODEL", model)?;
        for tab in self.tabs.iter_mut() {
            if let Pane::Settings(settings) = &mut tab.content {
                settings.reflect_saved_value("KAOS_MODEL", model);
            }
        }
        Ok(())
    }

    fn work_indicator(&mut self, ui: &mut egui::Ui) {
        let k = self.ink;
        let active =
            self.runs.active_count() + self.actions.active_count() + self.god_active_count();
        if active == 0 {
            return;
        }
        if icons::button(ui, Icon::Stop, "Stop all active runs and model tasks").clicked() {
            self.execute(ui.ctx(), Command::StopAll);
        }
        let response = egui::Frame::none()
            .fill(blend(k.chrome, k.accent, 0.18))
            .rounding(12.0)
            .inner_margin(egui::Margin::symmetric(9.0, 3.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.label(star_label(ui, &k));
                    ui.label(
                        RichText::new(format!("{active} running"))
                            .color(k.ink)
                            .size(12.0),
                    );
                });
            })
            .response
            .interact(Sense::click());
        if response.on_hover_text("Open runs").clicked() {
            self.execute(ui.ctx(), Command::Go(Place::Runs));
        }
    }

    fn appearance_controls(&mut self, ui: &mut egui::Ui) {
        let light = !self.ink.dark();
        let (icon, hint) = if light {
            (Icon::Moon, "Switch to dark theme")
        } else {
            (Icon::Sun, "Switch to light theme")
        };
        if icons::button(ui, icon, hint).clicked() {
            self.execute(ui.ctx(), Command::ToggleTheme);
        }
        if icons::toggle(
            ui,
            Icon::Droplet,
            self.psychedelia.enabled(),
            "Chroma: colour the type as you work",
        )
        .clicked()
        {
            self.execute(ui.ctx(), Command::ToggleChroma);
        }
    }

    // ── navigation rail ──────────────────────────────────────────────────

    fn nav_rail(&mut self, ctx: &egui::Context) {
        let k = self.ink;
        let expanded = self.shell.rail_expanded;
        egui::SidePanel::left("nav_rail")
            .resizable(false)
            .exact_width(if expanded {
                RAIL_EXPANDED
            } else {
                RAIL_COLLAPSED
            })
            .frame(
                egui::Frame::none()
                    .fill(k.chrome)
                    .inner_margin(egui::Margin::symmetric(8.0, 10.0))
                    .stroke(Stroke::new(1.0, k.rule)),
            )
            .show(ctx, |ui| {
                if self.confirmation.is_some() {
                    ui.disable();
                }
                // A God is a place inside the Multiverse, so its tab lights the
                // Multiverse row rather than a row of its own.
                let current = self.tabs.active().map(Place::of).map(|place| {
                    if place == Place::God {
                        Place::Multiverse
                    } else {
                        place
                    }
                });
                let mut chosen: Option<Command> = None;
                let waiting = self.waiting().len();

                ui.spacing_mut().item_spacing.y = 2.0;

                egui::ScrollArea::vertical()
                    .id_salt("nav_rail_scroll")
                    .auto_shrink([false, false])
                    .max_height((ui.available_height() - RAIL_FOOTER_HEIGHT).max(0.0))
                    .show(ui, |ui| {
                        if rail_item(
                            ui,
                            k,
                            Place::Home.icon(),
                            Place::Home.label(),
                            current == Some(Place::Home),
                            waiting,
                            0,
                            expanded,
                            false,
                        )
                        .0
                        .on_hover_text(Place::Home.description())
                        .clicked()
                        {
                            chosen = Some(Command::Go(Place::Home));
                        }
                        ui.add_space(6.0);
                        // Grouped by what the person is doing, not by what the
                        // tool is: making something, handing it to agents,
                        // watching it run. The studio experiments fold away
                        // until they are wanted.
                        let studio_open = self.shell.studio_open
                            || current.is_some_and(|place| STUDIO.contains(&place));
                        let sections: [(&str, &[Place]); 4] = [
                            (
                                "Work",
                                &[Place::Chat, Place::Source, Place::Mandala, Place::Sigils],
                            ),
                            (
                                "Agents",
                                &[Place::Inbox, Place::Multiverse, Place::Loom],
                            ),
                            (
                                "Activity",
                                &[
                                    Place::Runs,
                                    Place::Actions,
                                    Place::Processes,
                                    Place::Plugins,
                                ],
                            ),
                            (
                                "Studio",
                                if studio_open || !expanded {
                                    STUDIO
                                } else {
                                    &[]
                                },
                            ),
                        ];
                        for (index, (title, places)) in sections.iter().enumerate() {
                            if index > 0 {
                                ui.add_space(8.0);
                            }
                            if expanded && *title == "Studio" {
                                ui.add_space(2.0);
                                let header = ui.add(
                                    egui::Button::image_and_text(
                                        icons::image(
                                            ui.ctx(),
                                            if studio_open {
                                                Icon::ChevronDown
                                            } else {
                                                Icon::ChevronRight
                                            },
                                            11.0,
                                            k.faint,
                                        ),
                                        crate::kit::signpost("Studio", k),
                                    )
                                    .frame(false),
                                );
                                if header
                                    .on_hover_text(
                                        "Experimental ways to draw, hear, and grow programs",
                                    )
                                    .clicked()
                                {
                                    self.shell.studio_open = !studio_open;
                                }
                                ui.add_space(2.0);
                            } else if expanded {
                                ui.add_space(2.0);
                                ui.add_space(4.0);
                                ui.label(crate::kit::signpost(title, k));
                                ui.add_space(2.0);
                            } else if index > 0 {
                                let y = ui.cursor().top() - 4.0;
                                let x = ui.max_rect().x_range();
                                ui.painter().hline(
                                    x.min + 8.0..=x.max - 8.0,
                                    y,
                                    Stroke::new(1.0, k.rule),
                                );
                            }
                            for place in *places {
                                let badge = match place {
                                    Place::Inbox => self.inbox_count(),
                                    Place::Runs => self.runs.active_count(),
                                    Place::Actions => self.actions.active_count(),
                                    Place::Multiverse => {
                                        self.multiverse_active_count() + self.god_active_count()
                                    }
                                    _ => 0,
                                };
                                let open = self
                                    .tabs
                                    .iter()
                                    .filter(|tab| {
                                        let of = Place::of(&tab.content);
                                        of == *place
                                            || (*place == Place::Multiverse && of == Place::God)
                                    })
                                    .count();
                                let (row, plus) = rail_item(
                                    ui,
                                    k,
                                    place.icon(),
                                    place.label(),
                                    current == Some(*place),
                                    badge,
                                    open,
                                    expanded,
                                    place.supports_new(),
                                );
                                // Its verbs on a right-click too: go there,
                                // open another, or give it a window.
                                row.context_menu(|ui| {
                                    if menu_item(ui, &format!("Go to {}", place.label()), "") {
                                        chosen = Some(Command::Go(*place));
                                    }
                                    if place.supports_new()
                                        && menu_item(ui, &format!("New {}", place.label()), "")
                                    {
                                        chosen = Some(Command::New(*place));
                                    }
                                    if open > 0
                                        && current == Some(*place)
                                        && menu_item(ui, "Own window", "")
                                    {
                                        chosen = Some(Command::TearTab);
                                    }
                                });
                                if plus {
                                    chosen = Some(Command::New(*place));
                                } else if row.on_hover_text(place.description()).clicked() {
                                    chosen = Some(Command::Go(*place));
                                }
                            }
                        }
                    });

                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    let (icon, label) = if expanded {
                        (Icon::ChevronLeft, "Collapse")
                    } else {
                        (Icon::ChevronRight, "Expand")
                    };
                    if rail_item(ui, k, icon, label, false, 0, 0, expanded, false)
                        .0
                        .on_hover_text("Toggle sidebar · Ctrl+B")
                        .clicked()
                    {
                        chosen = Some(Command::ToggleRail);
                    }
                    if rail_item(
                        ui,
                        k,
                        Icon::Sliders,
                        "Settings",
                        current == Some(Place::Settings),
                        0,
                        0,
                        expanded,
                        false,
                    )
                    .0
                    .on_hover_text("Settings · Ctrl+,")
                    .clicked()
                    {
                        chosen = Some(Command::Go(Place::Settings));
                    }
                    let layout =
                        rail_item(ui, k, Icon::Layout, "Layout", false, 0, 0, expanded, false).0;
                    let popup = ui.make_persistent_id("rail_layout_menu");
                    if layout.clicked() {
                        ui.memory_mut(|memory| memory.toggle_popup(popup));
                    }
                    egui::popup::popup_above_or_below_widget(
                        ui,
                        popup,
                        &layout,
                        egui::AboveOrBelow::Above,
                        egui::PopupCloseBehavior::CloseOnClick,
                        |ui| {
                            ui.set_min_width(220.0);
                            if let Some(command) = layout_menu(ui) {
                                chosen = Some(command);
                            }
                        },
                    );
                });

                if let Some(command) = chosen {
                    self.execute(ctx, command);
                }
            });
    }

    // ── status bar ───────────────────────────────────────────────────────

    fn status_bar(&mut self, ctx: &egui::Context) {
        let k = self.ink;
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(STATUS_BAR_HEIGHT)
            .frame(
                egui::Frame::none()
                    .fill(k.chrome)
                    .inner_margin(egui::Margin::symmetric(12.0, 0.0))
                    .stroke(Stroke::new(1.0, k.rule)),
            )
            .show(ctx, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let active = self.runs.active_count()
                        + self.actions.active_count()
                        + self.god_active_count();
                    let (dot, state) = if active > 0 {
                        (
                            k.accent,
                            format!("{active} task{} running", crate::plural(active)),
                        )
                    } else {
                        (k.success(), "Ready".to_string())
                    };
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 3.5, dot);
                    ui.label(RichText::new(state).size(11.5).color(k.mid));
                    let waiting = self.waiting().len();
                    if waiting > 0 {
                        ui.label(RichText::new("·").color(k.rule));
                        let label = format!("{waiting} waiting for you",);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(label).size(11.5).strong().color(k.warning()),
                                )
                                .frame(false),
                            )
                            .on_hover_text("Open Home to see what needs an answer")
                            .clicked()
                        {
                            self.execute(ui.ctx(), Command::Go(Place::Home));
                        }
                    }
                    ui.label(RichText::new("·").color(k.rule));
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                    icons::paint(ui, Icon::Folder, rect, k.faint);
                    ui.add(
                        egui::Label::new(
                            RichText::new(self.cwd.display().to_string())
                                .size(11.5)
                                .color(k.faint),
                        )
                        .truncate(),
                    );
                    let mut dismiss = false;
                    if let Some(note) = &self.notice {
                        ui.label(RichText::new("·").color(k.rule));
                        ui.add(
                            egui::Label::new(RichText::new(note).size(11.5).color(k.ink))
                                .truncate(),
                        );
                        dismiss = ui
                            .add(
                                egui::Button::new(RichText::new("✕").size(10.0).color(k.faint))
                                    .frame(false),
                            )
                            .on_hover_text("Dismiss")
                            .clicked();
                    }
                    if dismiss {
                        self.notice = None;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let small = |text: String| RichText::new(text).size(11.5).color(k.faint);
                        ui.label(small(if k.dark() {
                            "Dark".into()
                        } else {
                            "Light".into()
                        }));
                        ui.label(RichText::new("·").color(k.rule));
                        let tabs = self.tabs.len();
                        ui.label(small(format!("{tabs} tab{}", crate::plural(tabs))));
                        if self.psychedelia.enabled() {
                            ui.label(RichText::new("·").color(k.rule));
                            ui.label(small(format!("Chroma {}", self.psychedelia.interactions())));
                        }
                    });
                });
            });
    }

    // ── command palette ──────────────────────────────────────────────────

    pub(crate) fn palette_entries(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        let mut add = |icon, label: &str, detail: &str, shortcut, command| {
            entries.push(Entry {
                icon,
                label: label.to_string(),
                detail: detail.to_string(),
                shortcut,
                command,
            });
        };
        add(
            Icon::Home,
            "Go home",
            "Start something or pick up where you left off",
            "",
            Command::Go(Place::Home),
        );
        add(
            Icon::Chat,
            "Abraxas Inbox",
            "Questions and messages needing your attention",
            "",
            Command::Go(Place::Inbox),
        );
        add(Icon::Chat, "New chat", "Create", "", Command::NewChat);
        add(
            Icon::Chat,
            "New btw chat",
            "Create",
            "Ctrl+J",
            Command::NewBtw,
        );
        add(
            Icon::Mandala,
            "New mandala",
            "Create",
            "Ctrl+T",
            Command::NewMandala,
        );
        add(
            Icon::Code,
            "New source file",
            "Create",
            "",
            Command::NewSource,
        );
        add(
            Icon::Sparkles,
            "New genesis program",
            "Create",
            "",
            Command::Genesis,
        );
        for place in [
            Place::Chat,
            Place::Mandala,
            Place::Source,
            Place::Multiverse,
            Place::Loom,
            Place::System,
            Place::Sigils,
            Place::Drawn,
            Place::Generation,
            Place::Sound,
            Place::Runs,
            Place::Actions,
            Place::Processes,
            Place::Plugins,
            #[cfg(feature = "browser")]
            Place::Web,
            Place::Settings,
        ] {
            let shortcut = if place == Place::Settings {
                "Ctrl+,"
            } else {
                ""
            };
            add(
                place.icon(),
                &format!("Open {}", place.label()),
                place.description(),
                shortcut,
                Command::Go(place),
            );
        }
        for (index, tab) in self.tabs.iter().enumerate() {
            let shortcut = [
                "Ctrl+1", "Ctrl+2", "Ctrl+3", "Ctrl+4", "Ctrl+5", "Ctrl+6", "Ctrl+7", "Ctrl+8",
            ]
            .get(index)
            .copied()
            .unwrap_or("");
            add(
                Place::of(&tab.content).icon(),
                &format!("Go to {}", tab.title),
                "Tab",
                shortcut,
                Command::GoToTab(tab.id),
            );
        }
        add(
            Icon::ChevronRight,
            "Next tab",
            "Tabs",
            "Ctrl+Tab",
            Command::NextTab,
        );
        add(
            Icon::ChevronLeft,
            "Previous tab",
            "Tabs",
            "Ctrl+Shift+Tab",
            Command::PreviousTab,
        );
        add(
            Icon::Close,
            "Close tab",
            "Tabs",
            "Ctrl+W",
            Command::CloseTab,
        );
        add(Icon::Float, "Float tab", "Tabs", "", Command::FloatTab);
        add(
            Icon::External,
            "Open tab in native window",
            "Tabs",
            "",
            Command::TearTab,
        );
        add(
            Icon::Layout,
            "Layout: tabs together",
            "Layout",
            "",
            Command::LayoutTogether,
        );
        add(
            Icon::Layout,
            "Layout: columns",
            "Layout",
            "",
            Command::LayoutColumns,
        );
        add(
            Icon::Layout,
            "Layout: rows",
            "Layout",
            "",
            Command::LayoutRows,
        );
        add(
            Icon::Layout,
            "Layout: golden spiral",
            "Layout",
            "",
            Command::LayoutSpiral,
        );
        add(
            Icon::Layout,
            "Layout: reset to default",
            "Layout",
            "",
            Command::LayoutReset,
        );
        add(
            Icon::Folder,
            "Change working directory",
            "Session",
            "",
            Command::ChangeDirectory,
        );
        add(Icon::Stop, "Stop all work", "Session", "", Command::StopAll);
        add(
            if self.ink.dark() {
                Icon::Sun
            } else {
                Icon::Moon
            },
            "Toggle light / dark theme",
            "Appearance",
            "",
            Command::ToggleTheme,
        );
        add(
            Icon::Droplet,
            "Toggle chroma",
            "Appearance",
            "",
            Command::ToggleChroma,
        );
        add(
            Icon::ChevronLeft,
            "Toggle sidebar",
            "Appearance",
            "Ctrl+B",
            Command::ToggleRail,
        );
        entries
    }

    /// Search everything the window can do, and do it.
    pub(crate) fn command_palette(&mut self, ctx: &egui::Context) {
        if !self.shell.palette.open {
            return;
        }
        if self.confirmation.is_some() {
            self.shell.palette.open = false;
            return;
        }
        let k = self.ink;
        let entries = self.palette_entries();
        let query = self.shell.palette.query.clone();
        let mut ranked: Vec<(i32, usize)> = entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                // Labels match loosely; descriptions only on a plain substring,
                // so a short query does not drag in every long sentence.
                let needle = query.trim().to_lowercase();
                fuzzy_score(&query, &entry.label)
                    .or_else(|| {
                        (!needle.is_empty() && entry.detail.to_lowercase().contains(&needle))
                            .then_some(-20)
                    })
                    .map(|score| (score, index))
            })
            .collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));

        let (up, down, enter, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            )
        });
        let palette = &mut self.shell.palette;
        if escape {
            palette.open = false;
            return;
        }
        let count = ranked.len();
        if count == 0 {
            palette.selected = 0;
        } else {
            if down {
                palette.selected = (palette.selected + 1) % count;
            }
            if up {
                palette.selected = (palette.selected + count - 1) % count;
            }
            palette.selected = palette.selected.min(count - 1);
        }
        let mut chosen = if enter {
            ranked
                .get(palette.selected)
                .map(|(_, index)| entries[*index].command)
        } else {
            None
        };

        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("command_palette_backdrop"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let response = ui.allocate_rect(screen, Sense::click());
                ui.painter().rect_filled(
                    screen,
                    0.0,
                    Color32::from_black_alpha(if k.dark() { 110 } else { 50 }),
                );
                if response.clicked() {
                    self.shell.palette.open = false;
                }
            });
        let width = 600.0_f32.min(screen.width() - 40.0);
        egui::Area::new(egui::Id::new("command_palette"))
            .order(egui::Order::Tooltip)
            .fixed_pos(egui::pos2(
                screen.center().x - width / 2.0,
                screen.top() + 72.0,
            ))
            .show(ctx, |ui| {
                egui::Frame::window(ui.style())
                    .inner_margin(0.0)
                    .show(ui, |ui| {
                        ui.set_width(width);
                        let palette = &mut self.shell.palette;
                        egui::Frame::none()
                            .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (rect, _) =
                                        ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                                    icons::paint(ui, Icon::Search, rect, k.faint);
                                    let field = ui.add(
                                        egui::TextEdit::singleline(&mut palette.query)
                                            .id_salt("command_palette_query")
                                            .hint_text("Search places, tabs, and commands…")
                                            .frame(false)
                                            .font(FontId::proportional(15.0))
                                            .desired_width(f32::INFINITY),
                                    );
                                    if palette.just_opened {
                                        field.request_focus();
                                        palette.just_opened = false;
                                    }
                                    if field.changed() {
                                        palette.selected = 0;
                                    }
                                });
                            });
                        let separator = ui.cursor().top();
                        ui.painter().hline(
                            ui.max_rect().x_range(),
                            separator,
                            Stroke::new(1.0, k.rule),
                        );
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .max_height(380.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                if ranked.is_empty() {
                                    ui.add_space(18.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(
                                            RichText::new("No matching commands").color(k.faint),
                                        )
                                    });
                                    ui.add_space(18.0);
                                }
                                let mut previous_group: Option<&str> = None;
                                for (row, (_, index)) in ranked.iter().enumerate() {
                                    let entry = &entries[*index];
                                    if query.is_empty()
                                        && previous_group != Some(entry.detail_group())
                                    {
                                        previous_group = Some(entry.detail_group());
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            ui.add_space(14.0);
                                            ui.label(
                                                RichText::new(entry.detail_group().to_uppercase())
                                                    .size(10.5)
                                                    .strong()
                                                    .color(k.faint),
                                            );
                                        });
                                    }
                                    let selected = row == palette.selected;
                                    let response = palette_row(ui, k, entry, selected);
                                    if selected && (up || down) {
                                        response.scroll_to_me(None);
                                    }
                                    if response.hovered()
                                        && ui.input(|i| i.pointer.delta() != Vec2::ZERO)
                                    {
                                        palette.selected = row;
                                    }
                                    if response.clicked() {
                                        chosen = Some(entry.command);
                                    }
                                }
                                ui.add_space(6.0);
                            });
                        let top = ui.cursor().top();
                        ui.painter()
                            .hline(ui.max_rect().x_range(), top, Stroke::new(1.0, k.rule));
                        egui::Frame::none()
                            .inner_margin(egui::Margin::symmetric(14.0, 7.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    kbd(ui, "↑↓");
                                    ui.label(RichText::new("navigate").size(11.0).color(k.faint));
                                    ui.add_space(8.0);
                                    kbd(ui, "Enter");
                                    ui.label(RichText::new("run").size(11.0).color(k.faint));
                                    ui.add_space(8.0);
                                    kbd(ui, "Esc");
                                    ui.label(RichText::new("close").size(11.0).color(k.faint));
                                });
                            });
                    });
            });

        if let Some(command) = chosen {
            self.shell.palette.open = false;
            self.execute(ctx, command);
        }
    }

    // ── commands ─────────────────────────────────────────────────────────

    /// Focus the most recent tab of a multi-instance kind, or open a fresh
    /// one when none is open. Repeated clicks cycle through them.
    fn go_to_kind(&mut self, place: Place, open: impl FnOnce(&mut Self)) {
        let ids: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|tab| Place::of(&tab.content) == place)
            .map(|tab| tab.id)
            .collect();
        if ids.is_empty() {
            open(self);
            return;
        }
        let next = match self
            .tabs
            .active_id()
            .and_then(|active| ids.iter().position(|id| *id == active))
        {
            Some(at) => ids[(at + 1) % ids.len()],
            None => ids[ids.len() - 1],
        };
        self.tabs.select(next);
    }

    pub(crate) fn execute(&mut self, ctx: &egui::Context, command: Command) {
        match command {
            Command::Go(place) => match place {
                Place::Home => self.open_home(),
                Place::Inbox => self.open_inbox(None),
                Place::Chat => self.go_to_kind(place, |app| {
                    app.tabs.open("chat", Pane::Chat(ChatPane::default()));
                }),
                Place::Mandala => self.go_to_kind(place, |app| {
                    app.tabs.open("mandala", Pane::Mandala(Doc::default()));
                }),
                Place::Source => self.go_to_kind(place, |app| {
                    app.tabs.open("source", Pane::Source(SourcePane::default()));
                }),
                Place::Sigils => self.go_to_kind(place, |app| {
                    app.tabs.open("sigils", Pane::Sigils(SigilPane::default()));
                }),
                Place::Drawn => self.go_to_kind(place, |app| {
                    app.tabs
                        .open("sigils · drawn", Pane::Ink(crate::InkPane::default()));
                }),
                Place::Generation => self.go_to_kind(place, Self::open_generation),
                Place::Sound => self.go_to_kind(place, Self::open_music),
                Place::God => self.open_god(),
                Place::Multiverse => self.open_multiverse(),
                Place::Loom => self.open_loom(),
                Place::System => self.open_system(ctx),
                Place::Runs => self.open_runs(),
                Place::Actions => self.open_actions(),
                Place::Processes => self.open_processes(),
                #[cfg(feature = "browser")]
                Place::Web => self.open_web(),
                Place::Settings => self.open_settings(),
                Place::Plugins => self.open_plugins(),
                Place::Fork => self.open_fork(),
            },
            Command::New(place) => match place {
                Place::Chat => self.execute(ctx, Command::NewChat),
                Place::Mandala => self.execute(ctx, Command::NewMandala),
                Place::Source => self.execute(ctx, Command::NewSource),
                Place::Sigils => {
                    self.tabs.open("sigils", Pane::Sigils(SigilPane::default()));
                }
                Place::Drawn => {
                    self.tabs
                        .open("sigils · drawn", Pane::Ink(crate::InkPane::default()));
                }
                Place::Generation => self.open_generation(),
                Place::Sound => self.open_music(),
                _ => self.execute(ctx, Command::Go(place)),
            },
            Command::NewChat => {
                self.tabs.open("chat", Pane::Chat(ChatPane::default()));
            }
            Command::NewBtw => self.open_btw(None),
            Command::NewMandala => {
                self.tabs.open("mandala", Pane::Mandala(Doc::default()));
            }
            Command::NewSource => {
                self.tabs
                    .open("source", Pane::Source(SourcePane::default()));
            }
            Command::Genesis => {
                // A program that writes a program, with you in the loop: the
                // buffer is seeded rather than run invisibly, and it runs as a
                // chat because it asks what to build.
                self.runs.as_chat = true;
                self.tabs.open(
                    "genesis",
                    Pane::Source(SourcePane::with_text(GENESIS_SOURCE.to_string())),
                );
            }
            Command::GoToTab(id) => {
                self.tabs.select(id);
            }
            Command::NextTab => self.tabs.next(),
            Command::PreviousTab => self.tabs.prev(),
            Command::CloseTab => {
                if self.tabs.len() > 1 {
                    if let Some(id) = self.tabs.active_id() {
                        self.close_tab(id);
                    }
                }
            }
            Command::FloatTab => {
                if let Some(id) = self.tabs.active_id() {
                    let screen = ctx.screen_rect();
                    self.layout.float(
                        u64::from(id.0),
                        Rect::from_min_size(
                            screen.min + egui::vec2(RAIL_EXPANDED + 40.0, 100.0),
                            egui::vec2(720.0, 560.0).min(screen.size()),
                        ),
                    );
                }
            }
            Command::TearTab => {
                if let Some(id) = self.tabs.active_id() {
                    self.tear_off(id);
                }
            }
            Command::LayoutTogether => self.layout = DockLayout::default(),
            Command::LayoutColumns => self.layout = DockLayout::columns(&self.tab_weights()),
            Command::LayoutRows => self.layout = DockLayout::rows(&self.tab_weights()),
            Command::LayoutSpiral => {
                let ids: Vec<u64> = self.tab_weights().into_iter().map(|(id, _)| id).collect();
                self.layout = DockLayout::fib(&ids);
            }
            Command::LayoutReset => self.reset_layouts(ctx),
            Command::ToggleTheme => {
                let next = if self.ink.dark() {
                    kaos_core::theme::Mode::Light
                } else {
                    kaos_core::theme::Mode::Dark
                };
                match kaos_core::theme::set_mode(next) {
                    Ok(()) => {
                        self.ink = self.psychedelia.ink();
                        install_theme(ctx, self.ink);
                        ctx.request_repaint();
                    }
                    Err(error) => self.notice = Some(error),
                }
            }
            Command::ToggleChroma => {
                let on = !self.psychedelia.enabled();
                match self.psychedelia.set_enabled(on) {
                    Ok(()) => {
                        self.ink = self.psychedelia.ink();
                        install_theme(ctx, self.ink);
                        ctx.request_repaint();
                    }
                    Err(error) => self.notice = Some(error),
                }
            }
            Command::ToggleRail => self.shell.rail_expanded = !self.shell.rail_expanded,
            Command::ChangeDirectory => {
                self.start_file_picker(ctx, FilePickerAction::ChangeDirectory)
            }
            Command::StopAll => {
                if self.runs.active_count() + self.actions.active_count() + self.god_active_count()
                    > 0
                {
                    Confirmation::ask(
                        &mut self.confirmation,
                        "Stop all work?",
                        "Stop all active runs and model tasks in this window and discard queued chat messages?",
                        Self::stop_all_work,
                    );
                } else {
                    self.notice = Some("nothing is running".to_string());
                }
            }
        }
    }

    fn tab_weights(&self) -> Vec<(u64, f32)> {
        self.tabs
            .iter()
            .map(|tab| (u64::from(tab.id.0), 1.0))
            .collect()
    }

    /// The mandala's own toolbar, above its canvas: projection, zoom, and
    /// what can be done with the drawing.
    pub(crate) fn mandala_toolbar(&mut self, ui: &mut egui::Ui) {
        use crate::{open_in_terminal, zoom_label, CanvasMode, Mandala, SpatialCamera};
        let k = self.ink;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let mut mode = self.doc().canvas_mode;
            for (candidate, icon, label, hint) in [
                (
                    CanvasMode::Planar,
                    Icon::Mandala,
                    "Planar",
                    "Edit the drawing on a flat plane",
                ),
                (
                    CanvasMode::Spatial,
                    Icon::Cube,
                    "Spatial",
                    "Orbit the drawing in depth",
                ),
            ] {
                let on = mode == candidate;
                let tint = if on {
                    ui.visuals().selection.stroke.color
                } else {
                    ui.visuals().text_color()
                };
                let image = icons::image(ui.ctx(), icon, 14.0, tint);
                if ui
                    .add(egui::Button::image_and_text(image, label).selected(on))
                    .on_hover_text(hint)
                    .clicked()
                {
                    mode = candidate;
                }
            }
            if mode != self.doc().canvas_mode {
                self.doc_mut().canvas_mode = mode;
                if mode == CanvasMode::Planar {
                    self.doc_mut().fit_pending = true;
                }
            }
            let zoom = match mode {
                CanvasMode::Planar => self.doc().view.zoom,
                CanvasMode::Spatial => f64::from(self.doc().camera.zoom),
            };
            ui.label(RichText::new(zoom_label(zoom)).color(k.faint));
            if icons::button(ui, Icon::Focus, "Reset view").clicked() {
                let doc = self.doc_mut();
                match doc.canvas_mode {
                    CanvasMode::Planar => doc.show_everything(),
                    CanvasMode::Spatial => doc.camera = SpatialCamera::default(),
                }
            }
            ui.separator();
            let on_accent = k.on_accent();
            let drawn = !self.doc().mandala.is_empty();
            let image = icons::image(ui.ctx(), Icon::Play, 13.0, on_accent);
            if ui
                .add_enabled(
                    drawn,
                    egui::Button::image_and_text(image, RichText::new("Run").color(on_accent))
                        .fill(k.accent),
                )
                .on_hover_text("Run this mandala")
                .on_disabled_hover_text("Place a form first — there is nothing to run yet")
                .clicked()
            {
                self.run_mandala();
            }
            if icons::labeled(ui, Icon::FileText, "Edit as text")
                .on_hover_text("Open the drawing's exact source")
                .clicked()
            {
                self.open_generated_source();
            }
            let can_export = !self.doc().mandala.is_empty();
            ui.add_enabled_ui(can_export, |ui| {
                if icons::labeled(ui, Icon::Download, "Export PDF")
                    .on_hover_text("Save the complete planar mandala as a one-page vector PDF")
                    .clicked()
                {
                    self.export_mandala_pdf();
                }
            });
            let built = self.doc_mut().mandala.to_rebis();
            ui.add_enabled_ui(built.is_ok(), |ui| {
                if icons::button(ui, Icon::Terminal, "Open in terminal").clicked() {
                    self.notice = Some(match &built {
                        Ok(src) => match open_in_terminal(src, &self.cwd) {
                            Ok(()) => "opened in terminal".to_string(),
                            Err(e) => e,
                        },
                        Err(e) => e.to_string(),
                    });
                }
            });
            let editable = mode != CanvasMode::Spatial && !self.doc().mandala.is_empty();
            ui.add_enabled_ui(editable, |ui| {
                if icons::button(ui, Icon::Trash, "Clear the mandala").clicked() {
                    self.confirm_doc(
                        "Clear mandala?",
                        "Remove every form from this mandala?",
                        |doc| {
                            if !doc.mandala.is_empty() {
                                doc.checkpoint();
                                doc.mandala = Mandala::new();
                                doc.reset_interaction();
                            }
                        },
                    );
                }
            });
        });
    }
}

impl Entry {
    fn detail_group(&self) -> &str {
        match self.command {
            Command::Go(_) => "Go to",
            _ => self.detail.as_str(),
        }
    }
}

fn layout_menu(ui: &mut egui::Ui) -> Option<Command> {
    let mut chosen = None;
    for (label, hint, command) in [
        (
            "Tabs together",
            "Every tab in one group",
            Command::LayoutTogether,
        ),
        ("Arrange in columns", "Side by side", Command::LayoutColumns),
        ("Arrange in rows", "Stacked", Command::LayoutRows),
        (
            "Golden spiral",
            "Each tab takes the divine section of the space left",
            Command::LayoutSpiral,
        ),
        (
            "Reset to default",
            "Every panel back where it opens",
            Command::LayoutReset,
        ),
    ] {
        if menu_row(ui, Icon::Layout, label, "")
            .on_hover_text(hint)
            .clicked()
        {
            chosen = Some(command);
        }
    }
    ui.separator();
    ui.label(
        RichText::new("Drag tabs to edges to split, to the centre to group. Alt-drag to float.")
            .size(11.0)
            .weak(),
    );
    chosen
}

fn menu_row(ui: &mut egui::Ui, icon: Icon, label: &str, shortcut: &str) -> egui::Response {
    let width = ui.available_width().max(180.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    let visuals = ui.visuals();
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, 6.0, visuals.widgets.hovered.weak_bg_fill);
    }
    let text = visuals.text_color();
    let weak = visuals.weak_text_color();
    icons::paint(
        ui,
        icon,
        Rect::from_center_size(
            egui::pos2(rect.left() + 16.0, rect.center().y),
            Vec2::splat(15.0),
        ),
        text,
    );
    ui.painter().text(
        egui::pos2(rect.left() + 34.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        text,
    );
    if !shortcut.is_empty() {
        ui.painter().text(
            egui::pos2(rect.right() - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            shortcut,
            FontId::proportional(11.5),
            weak,
        );
    }
    response
}

fn palette_row(ui: &mut egui::Ui, k: crate::Ink, entry: &Entry, selected: bool) -> egui::Response {
    let width = ui.available_width();
    let (outer, response) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::click());
    let rect = outer.shrink2(Vec2::new(6.0, 1.0));
    if selected {
        ui.painter()
            .rect_filled(rect, 6.0, ui.visuals().selection.bg_fill);
    }
    let text = if selected {
        k.ink
    } else {
        ui.visuals().text_color()
    };
    icons::paint(
        ui,
        entry.icon,
        Rect::from_center_size(
            egui::pos2(rect.left() + 18.0, rect.center().y),
            Vec2::splat(16.0),
        ),
        if selected { k.accent } else { k.faint },
    );
    let label = ui.painter().text(
        egui::pos2(rect.left() + 38.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        &entry.label,
        FontId::proportional(13.5),
        text,
    );
    if !matches!(entry.command, Command::GoToTab(_))
        && !entry.detail.is_empty()
        && entry.detail.len() > 12
    {
        let room = rect.right() - 110.0 - (label.right() + 12.0);
        if room > 80.0 {
            let detail = ui.painter().layout(
                entry.detail.clone(),
                FontId::proportional(11.5),
                k.faint,
                room,
            );
            if detail.rows.len() == 1 {
                ui.painter().galley(
                    egui::pos2(
                        label.right() + 12.0,
                        rect.center().y - detail.size().y / 2.0,
                    ),
                    detail,
                    k.faint,
                );
            }
        }
    }
    if !entry.shortcut.is_empty() {
        ui.painter().text(
            egui::pos2(rect.right() - 12.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            entry.shortcut,
            FontId::proportional(11.5),
            k.faint,
        );
    }
    response
}

#[allow(clippy::too_many_arguments)]
fn rail_item(
    ui: &mut egui::Ui,
    k: crate::Ink,
    icon: Icon,
    label: &str,
    selected: bool,
    badge: usize,
    open: usize,
    expanded: bool,
    plus: bool,
) -> (egui::Response, bool) {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    let hovered = response.hovered() && ui.is_enabled();
    if selected {
        ui.painter()
            .rect_filled(rect, 6.0, ui.visuals().selection.bg_fill);
        let bar = Rect::from_min_size(
            egui::pos2(rect.left() - 8.0, rect.top() + 8.0),
            Vec2::new(3.0, rect.height() - 16.0),
        );
        ui.painter().rect_filled(bar, 2.0, k.accent);
    } else if hovered {
        ui.painter()
            .rect_filled(rect, 6.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let icon_centre = if expanded {
        egui::pos2(rect.left() + 18.0, rect.center().y)
    } else {
        rect.center()
    };
    let tint = if selected {
        k.accent
    } else if hovered {
        k.ink
    } else {
        k.mid
    };
    icons::paint(
        ui,
        icon,
        Rect::from_center_size(icon_centre, Vec2::splat(18.0)),
        tint,
    );
    let show_plus = expanded && plus;
    let plus_zone = if show_plus { 26.0 } else { 0.0 };
    if expanded {
        ui.painter().text(
            egui::pos2(rect.left() + 38.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            if selected {
                kaos_system::ui::theme::weighted(ui.ctx(), kaos_system::ui::theme::medium(13.5))
            } else {
                FontId::proportional(13.5)
            },
            if selected || hovered { k.ink } else { k.mid },
        );
        if open > 1 && badge == 0 {
            ui.painter().text(
                egui::pos2(rect.right() - 10.0 - plus_zone, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                open.to_string(),
                FontId::proportional(11.0),
                k.faint,
            );
        }
    }
    if badge > 0 {
        let text = if badge > 99 {
            "99+".to_string()
        } else {
            badge.to_string()
        };
        let centre = if expanded {
            egui::pos2(rect.right() - 16.0 - plus_zone, rect.center().y)
        } else {
            icon_centre + egui::vec2(10.0, -9.0)
        };
        let galley = ui
            .painter()
            .layout_no_wrap(text, FontId::proportional(10.0), k.on_accent());
        let pill =
            Rect::from_center_size(centre, Vec2::new((galley.size().x + 8.0).max(16.0), 16.0));
        ui.painter().rect_filled(pill, 8.0, k.accent);
        ui.painter()
            .galley(pill.center() - galley.size() / 2.0, galley, k.on_accent());
    }
    let mut plus_clicked = false;
    if show_plus {
        let plus_rect = Rect::from_center_size(
            egui::pos2(rect.right() - 15.0, rect.center().y),
            Vec2::splat(22.0),
        );
        let plus_response = ui.interact(plus_rect, response.id.with("new"), Sense::click());
        let plus_hovered = plus_response.hovered() && ui.is_enabled();
        if plus_hovered {
            ui.painter()
                .rect_filled(plus_rect, 5.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        icons::paint(
            ui,
            Icon::Plus,
            plus_rect.shrink(5.0),
            if plus_hovered { k.ink } else { k.faint },
        );
        let plus_response = plus_response.on_hover_text(format!("New {}", label.to_lowercase()));
        plus_clicked = plus_response.clicked();
    }
    let response = if expanded {
        response
    } else {
        response.on_hover_text(label)
    };
    (response, plus_clicked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unset_global_model_stays_empty_in_the_editor() {
        let (editable, shown) = global_model_text(None);
        assert!(
            editable.is_empty(),
            "Delete must not put sim back in the field"
        );
        assert_eq!(
            shown, "sim",
            "the header still names the effective fallback"
        );
    }

    #[test]
    fn fuzzy_matching_prefers_word_starts_and_contiguous_runs() {
        assert!(fuzzy_score("xyz", "New chat").is_none());
        assert_eq!(fuzzy_score("", "anything"), Some(0));
        let start = fuzzy_score("run", "Open Runs").unwrap();
        let scattered =
            fuzzy_score("run", "Reset to default layout: rows unaligned").unwrap_or(i32::MIN);
        assert!(start > scattered, "{start} <= {scattered}");
        assert!(fuzzy_score("nm", "New mandala").is_some());
    }

    #[test]
    fn every_pane_kind_has_a_place_with_an_icon_and_label() {
        assert_eq!(Place::Multiverse.label(), "Multiverse");
        assert_eq!(Place::Plugins.label(), "Plugins");
        for place in [
            Place::Chat,
            Place::Mandala,
            Place::Source,
            Place::God,
            Place::System,
            Place::Sigils,
            Place::Drawn,
            Place::Generation,
            Place::Sound,
            Place::Runs,
            Place::Actions,
            Place::Processes,
            Place::Plugins,
            Place::Settings,
            Place::Multiverse,
            Place::Loom,
            Place::Fork,
        ] {
            assert!(!place.label().is_empty());
            assert!(!place.description().is_empty());
            let _ = place.icon();
        }
    }

    #[test]
    fn the_palette_opens_and_runs_a_command_from_the_keyboard() {
        let mut editor = Editor::new(kaos_core::visual::Mandala::new());
        let ctx = crate::test_context();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1200.0, 800.0));
        let frame = |editor: &mut Editor, events: Vec<egui::Event>| {
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    editor.shell_keys(ctx);
                    editor.chrome(ctx);
                    editor.command_palette(ctx);
                },
            );
        };
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(
            &mut editor,
            vec![key(egui::Key::K, egui::Modifiers::COMMAND)],
        );
        assert!(editor.shell.palette.open, "Ctrl+K opens the palette");
        frame(&mut editor, vec![egui::Event::Text("new chat".to_string())]);
        assert_eq!(editor.shell.palette.query, "new chat");
        let before = editor.tabs.len();
        frame(
            &mut editor,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        assert!(
            !editor.shell.palette.open,
            "running a command closes the palette"
        );
        assert_eq!(editor.tabs.len(), before + 1);
        assert!(matches!(editor.tabs.active(), Some(Pane::Chat(_))));
    }

    #[test]
    fn going_to_a_kind_reuses_an_open_tab_before_opening_another() {
        let mut editor = Editor::new(kaos_core::visual::Mandala::new());
        let ctx = crate::test_context();
        let before = editor.tabs.len();
        editor.execute(&ctx, Command::Go(Place::Mandala));
        assert_eq!(editor.tabs.len(), before, "the open mandala was focused");
        editor.execute(&ctx, Command::Go(Place::Chat));
        assert_eq!(
            editor.tabs.len(),
            before + 1,
            "no chat was open, so one opened"
        );
        editor.execute(&ctx, Command::Go(Place::Chat));
        assert_eq!(editor.tabs.len(), before + 1, "the second click focuses it");
    }
}

#[cfg(test)]
mod header_shot {
    use eframe::egui;

    /// The header as a person sees it, in both themes, when KAOS_SKY_SHOTS
    /// names a directory: the star, the name in its colours, the band.
    #[test]
    fn header_shots() {
        let Some(dir) = std::env::var_os("KAOS_SKY_SHOTS") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for light in [false, true] {
            let ink = crate::theme::Ink::in_mode(light);
            let ctx = crate::test_context();
            crate::theme::install_theme(&ctx, ink);
            crate::theme::install_fonts(&ctx);
            let mut editor = crate::Editor::new(kaos_core::visual::Mandala::new());
            editor.ink = ink;
            let mut atlas = crate::multiverse::shot::Atlas::default();
            for n in 0..4 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 140.0),
                        )),
                        time: Some(n as f64 * 0.1),
                        ..Default::default()
                    },
                    |ctx| {
                        editor.header(ctx);
                        egui::CentralPanel::default().show(ctx, |_| {});
                    },
                );
                atlas.absorb(&output);
                if n == 3 {
                    crate::multiverse::shot::rasterise(&ctx, output, ink, &atlas)
                        .save_png(dir.join(format!(
                            "header-{}.png",
                            if light { "light" } else { "dark" }
                        )))
                        .unwrap();
                }
            }
        }
    }
}

// ── right-click menus ─────────────────────────────────────────────────────

/// Every place, in the rail's order: what "Go to" offers.
const EVERY_PLACE: &[Place] = &[
    Place::Home,
    Place::Inbox,
    Place::Chat,
    Place::Mandala,
    Place::Source,
    Place::Sigils,
    Place::Multiverse,
    Place::Loom,
    Place::System,
    Place::Runs,
    Place::Actions,
    Place::Processes,
    Place::Plugins,
    Place::Drawn,
    Place::Generation,
    Place::Sound,
    #[cfg(feature = "browser")]
    Place::Web,
    Place::Settings,
];

/// The window's own right-click menu: what a right-click anywhere opens when
/// nothing under the pointer has a menu of its own.
///
/// So every surface answers a right-click. Where the thing clicked has its
/// own verbs — a tab, a message, a run, a body on the map — its menu comes
/// first and this one does not open; everywhere else this one does, with the
/// edits for the text field that had focus and the verbs of the whole app,
/// the same `Command`s the palette runs.
#[derive(Default)]
pub(crate) struct AppMenu {
    /// Where it is open, when it is.
    at: Option<Pos2>,
    /// What was under the pointer when it opened, innermost first: its own
    /// verbs come at the top of the menu.
    targets: Vec<Target>,
    /// The widget that had the keyboard when the right button went down: the
    /// text field Cut, Copy and Paste act on.
    focus: Option<egui::Id>,
    /// The frame it opened on, so the click that opened it does not close it.
    opened: u64,
}

/// Something on screen that has verbs of its own for the right-click menu.
///
/// A surface says what it drew and where with [`note_target`], which costs
/// nothing and changes no clicks — a widget laid over a message to catch the
/// right button would steal the left one from the message's own links and
/// folds. The window's menu, opened by a right-click nothing else answered,
/// looks up what is under the pointer and offers its verbs first.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Target {
    /// Text worth copying, named by what it is: "message", "path", "answer".
    Copy { what: String, text: String },
    /// A turn of a conversation: its words, and the work behind them.
    Turn { text: String, trace: String },
    /// A run on the desk, by its id.
    Run(u64),
    /// A process in the registry, by its id.
    Process(String),
    /// A setting: its key and the value it holds.
    Setting { key: String, value: String },
}

const TARGETS: &str = "kaos-menu-targets";

/// Say that `rect` shows `target`, for the right-click menu. Clipped to what
/// is visible, so a row scrolled out of view is not found under the pointer.
pub(crate) fn note_target(ui: &egui::Ui, rect: Rect, target: Target) {
    let rect = rect.intersect(ui.clip_rect());
    if !rect.is_positive() {
        return;
    }
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<(Rect, Target)>>(egui::Id::new(TARGETS))
            .push((rect, target));
    });
}

/// One menu entry: a label, and the keys that do the same thing, faint on
/// the right — so a menu also teaches the shortcut.
pub(crate) fn menu_item(ui: &mut egui::Ui, label: &str, keys: &str) -> bool {
    let button = egui::Button::new(label).shortcut_text(keys);
    let clicked = ui.add(button).clicked();
    if clicked {
        ui.close_menu();
    }
    clicked
}

/// A menu entry that destroys or stops something, in the danger colour.
pub(crate) fn menu_danger(ui: &mut egui::Ui, label: &str, ink: crate::theme::Ink) -> bool {
    let clicked = ui
        .add(egui::Button::new(
            egui::RichText::new(label).color(ink.danger),
        ))
        .clicked();
    if clicked {
        ui.close_menu();
    }
    clicked
}

/// Put `text` on the clipboard, from a menu. Whether it was chosen.
pub(crate) fn menu_copy(ui: &mut egui::Ui, label: &str, text: &str) -> bool {
    let chosen = menu_item(ui, label, "");
    if chosen {
        ui.ctx().copy_text(text.to_string());
    }
    chosen
}

impl Editor {
    /// Note which widget has the keyboard as a right-click begins, before
    /// anything this frame can move it.
    pub(crate) fn app_menu_note_focus(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary)) {
            self.app_menu.focus = ctx.memory(|m| m.focused());
        }
        // Targets are this frame's: what the last frame drew is forgotten.
        ctx.data_mut(|d| d.remove::<Vec<(Rect, Target)>>(egui::Id::new(TARGETS)));
    }

    /// The verbs of what the menu was opened on, at its top. Whether one
    /// was chosen.
    fn target_items(&mut self, ui: &mut egui::Ui, target: &Target) -> bool {
        let k = self.ink;
        let mut chosen = false;
        match target {
            Target::Copy { what, text } => {
                chosen |= menu_copy(ui, &format!("Copy {what}"), text);
            }
            Target::Turn { text, trace } => {
                chosen |= menu_copy(ui, "Copy message", text);
                if !trace.trim().is_empty() {
                    chosen |= menu_copy(ui, "Copy the work behind it", trace);
                }
            }
            Target::Run(id) => {
                if menu_item(ui, &format!("Open run #{id}"), "") {
                    self.open_run(*id);
                    chosen = true;
                }
                let live = self
                    .runs
                    .runs
                    .iter()
                    .any(|run| run.id == *id && !run.state.terminal());
                if live && menu_danger(ui, "Stop this run", k) {
                    self.runs.selected = Some(*id);
                    let cwd = self.cwd.clone();
                    self.runs.cancel_selected(&cwd);
                    chosen = true;
                }
                chosen |= menu_copy(ui, "Copy run number", &id.to_string());
            }
            Target::Process(id) => {
                if menu_danger(ui, "Stop this process", k) {
                    if let Err(error) = kaos_core::processes::stop(id) {
                        self.notice = Some(error);
                    }
                    chosen = true;
                }
                chosen |= menu_copy(ui, "Copy process id", id);
            }
            Target::Setting { key, value } => {
                if let Some(default) = kaos_core::config::default_value(key) {
                    if default != *value && menu_item(ui, "Reset to default", "") {
                        self.reset_setting(key, &default);
                        chosen = true;
                    }
                }
                chosen |= menu_copy(ui, "Copy value", value);
                chosen |= menu_copy(ui, "Copy setting name", key);
            }
        }
        chosen
    }

    /// The run's own tab: raised when it is open, opened when it is not.
    fn open_run(&mut self, id: u64) {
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

    /// A setting back at its documented default, in the Settings pane that
    /// shows it and in the file.
    fn reset_setting(&mut self, key: &str, default: &str) {
        for tab in self.tabs.iter_mut() {
            if let Pane::Settings(pane) = &mut tab.content {
                pane.values.insert(key.to_string(), default.to_string());
                if let Err(error) = pane.save_key(key) {
                    self.notice = Some(error);
                }
                return;
            }
        }
        if let Err(error) = kaos_core::config::set_value(key, default) {
            self.notice = Some(error);
        }
    }

    /// Open the window's menu for a right-click nothing else answered, and
    /// draw it while it is open. Called after everything else has drawn, so
    /// a widget's own menu has had its chance to open first.
    pub(crate) fn app_menu(&mut self, ctx: &egui::Context) {
        let frame = ctx.cumulative_pass_nr();
        if ctx.input(|i| i.pointer.secondary_clicked()) && !ctx.is_context_menu_open() {
            let at = ctx.input(|i| i.pointer.interact_pos());
            self.app_menu.at = at;
            self.app_menu.opened = frame;
            // What is under the pointer, the smallest first: a message
            // inside a transcript inside a pane offers the message's verbs.
            let mut under: Vec<(Rect, Target)> = ctx
                .data(|d| d.get_temp::<Vec<(Rect, Target)>>(egui::Id::new(TARGETS)))
                .unwrap_or_default()
                .into_iter()
                .filter(|(rect, _)| at.is_some_and(|at| rect.contains(at)))
                .collect();
            under.sort_by(|a, b| a.0.area().total_cmp(&b.0.area()));
            let mut targets: Vec<Target> = Vec::new();
            for (_, target) in under {
                if !targets.contains(&target) {
                    targets.push(target);
                }
            }
            targets.truncate(2);
            self.app_menu.targets = targets;
        }
        let Some(at) = self.app_menu.at else {
            return;
        };
        let k = self.ink;
        let focus = self.app_menu.focus;
        let active =
            self.runs.active_count() + self.actions.active_count() + self.god_active_count();
        let mut chosen: Option<Command> = None;
        let mut edit: Option<egui::ViewportCommand> = None;
        let mut palette = false;
        let targets = self.app_menu.targets.clone();
        let mut acted = false;
        let area = egui::Area::new(egui::Id::new("kaos-app-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .constrain(true)
            .show(ctx, |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    ui.set_min_width(210.0);
                    ui.set_max_width(260.0);
                    for target in &targets {
                        acted |= self.target_items(ui, target);
                        ui.separator();
                    }
                    if focus.is_some() {
                        if menu_item(ui, "Cut", "Ctrl+X") {
                            edit = Some(egui::ViewportCommand::RequestCut);
                        }
                        if menu_item(ui, "Copy", "Ctrl+C") {
                            edit = Some(egui::ViewportCommand::RequestCopy);
                        }
                        if menu_item(ui, "Paste", "Ctrl+V") {
                            edit = Some(egui::ViewportCommand::RequestPaste);
                        }
                        ui.separator();
                    }
                    if menu_item(ui, "New chat", "") {
                        chosen = Some(Command::NewChat);
                    }
                    if menu_item(ui, "New btw chat", "Ctrl+J") {
                        chosen = Some(Command::NewBtw);
                    }
                    ui.menu_button("New", |ui| {
                        for place in EVERY_PLACE.iter().filter(|p| p.supports_new()) {
                            if menu_item(ui, place.label(), "") {
                                chosen = Some(Command::New(*place));
                            }
                        }
                    });
                    ui.menu_button("Go to", |ui| {
                        for place in EVERY_PLACE {
                            if menu_item(ui, place.label(), "") {
                                chosen = Some(Command::Go(*place));
                            }
                        }
                    });
                    if menu_item(ui, "Command palette…", "Ctrl+K") {
                        palette = true;
                    }
                    ui.separator();
                    ui.menu_button("Tab", |ui| {
                        if menu_item(ui, "Next tab", "Ctrl+Tab") {
                            chosen = Some(Command::NextTab);
                        }
                        if menu_item(ui, "Previous tab", "Ctrl+Shift+Tab") {
                            chosen = Some(Command::PreviousTab);
                        }
                        if menu_item(ui, "Float in this window", "") {
                            chosen = Some(Command::FloatTab);
                        }
                        if menu_item(ui, "Own window", "") {
                            chosen = Some(Command::TearTab);
                        }
                        if menu_item(ui, "Close tab", "Ctrl+W") {
                            chosen = Some(Command::CloseTab);
                        }
                    });
                    ui.menu_button("Layout", |ui| {
                        for (label, command) in [
                            ("Together", Command::LayoutTogether),
                            ("Columns", Command::LayoutColumns),
                            ("Rows", Command::LayoutRows),
                            ("Spiral", Command::LayoutSpiral),
                            ("Reset", Command::LayoutReset),
                        ] {
                            if menu_item(ui, label, "") {
                                chosen = Some(command);
                            }
                        }
                    });
                    if menu_item(
                        ui,
                        if k.dark() {
                            "Light theme"
                        } else {
                            "Dark theme"
                        },
                        "",
                    ) {
                        chosen = Some(Command::ToggleTheme);
                    }
                    if menu_item(ui, "Show or hide the rail", "") {
                        chosen = Some(Command::ToggleRail);
                    }
                    if menu_item(ui, "Settings", "") {
                        chosen = Some(Command::Go(Place::Settings));
                    }
                    if active > 0 {
                        ui.separator();
                        if menu_danger(ui, &format!("Stop all work ({active})"), k) {
                            chosen = Some(Command::StopAll);
                        }
                    }
                });
            });
        // Closed by a choice, by Escape, or by a click anywhere else — but
        // not by the click that opened it.
        // A press on a submenu is not "away": menus and their submenus are
        // drawn on the foreground layer, and everything they float over is not.
        let on_a_menu = ctx
            .input(|i| i.pointer.interact_pos())
            .and_then(|pos| ctx.layer_id_at(pos))
            .is_some_and(|layer| layer.order == egui::Order::Foreground);
        let clicked_away = frame > self.app_menu.opened
            && ctx.input(|i| i.pointer.any_pressed())
            && !area.response.contains_pointer()
            && !on_a_menu;
        let dismissed = ctx.input(|i| i.key_pressed(egui::Key::Escape)) || clicked_away;
        if acted || chosen.is_some() || edit.is_some() || palette || dismissed {
            self.app_menu.at = None;
        }
        if let Some(command) = edit {
            // Give the text field back the keyboard, then ask the platform to
            // cut, copy or paste into it — the same path as the keys.
            if let Some(id) = focus {
                ctx.memory_mut(|m| m.request_focus(id));
            }
            ctx.send_viewport_cmd(command);
        }
        if palette {
            self.toggle_palette();
        }
        if let Some(command) = chosen {
            self.execute(ctx, command);
        }
        ctx.request_repaint();
    }
}
