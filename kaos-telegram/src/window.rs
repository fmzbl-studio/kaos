//! `kaos telegram visual`: the bot's window, in the app's Contour.
//!
//! The window is a remote for the background bot — it starts, restarts and
//! stops it, and closing it leaves the bot answering — and a look at the
//! Abraxas the bot speaks for: its state, what needs the person, the
//! auto-accept flag every window shares, and the same dashboard picture the
//! bot sends to Telegram.

use crate::{
    abraxas::{self, Place},
    config, draw,
    ui::{App, LABELS},
};
use eframe::egui::{self, Color32, FontFamily, FontId, RichText, Rounding, Stroke, Vec2};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

/// Contour, in both modes: black and white, green for what is in order, red for
/// what needs a person.
#[derive(Clone, Copy)]
pub(crate) struct Ink {
    pub(crate) paper: Color32,
    panel: Color32,
    sunk: Color32,
    ink: Color32,
    dim: Color32,
    rule: Color32,
    accent: Color32,
    info: Color32,
    moss: Color32,
    amber: Color32,
}

impl Ink {
    pub(crate) fn light() -> Self {
        Self {
            paper: Color32::from_rgb(255, 255, 255),
            panel: Color32::from_rgb(255, 255, 255),
            sunk: Color32::from_rgb(245, 245, 245),
            ink: Color32::from_rgb(17, 17, 17),
            dim: Color32::from_rgb(94, 94, 94),
            rule: Color32::from_rgb(235, 235, 235),
            accent: Color32::from_rgb(188, 51, 51),
            info: Color32::from_rgb(17, 17, 17),
            moss: Color32::from_rgb(31, 122, 76),
            amber: Color32::from_rgb(17, 17, 17),
        }
    }
    pub(crate) fn dark() -> Self {
        Self {
            paper: Color32::from_rgb(17, 17, 17),
            panel: Color32::from_rgb(26, 26, 26),
            sunk: Color32::from_rgb(36, 36, 36),
            ink: Color32::from_rgb(245, 245, 245),
            dim: Color32::from_rgb(163, 163, 163),
            rule: Color32::from_rgb(46, 46, 46),
            accent: Color32::from_rgb(240, 138, 128),
            info: Color32::from_rgb(245, 245, 245),
            moss: Color32::from_rgb(111, 207, 151),
            amber: Color32::from_rgb(245, 245, 245),
        }
    }
    fn current() -> Self {
        if kaos_core::theme::mode() == kaos_core::theme::Mode::Light {
            Self::light()
        } else {
            Self::dark()
        }
    }
}

/// What the window knows about Abraxas, read on a worker thread: the
/// multiverse is files on disk, and a frame must never wait on them.
#[derive(Default)]
pub(crate) struct Glance {
    where_: String,
    needs_you: Vec<String>,
    auto: bool,
    sovereign: bool,
    busy: bool,
    picture: Option<(usize, usize, Vec<u8>)>,
    error: Option<String>,
}

#[derive(Default)]
pub(crate) struct Glances {
    now: Option<Glance>,
    coming: Option<mpsc::Receiver<Glance>>,
    at: Option<Instant>,
    texture: Option<egui::TextureHandle>,
    sending: Option<mpsc::Receiver<Result<(), String>>>,
}

fn look() -> Glance {
    let place = match Place::find("") {
        Ok(place) => place,
        Err(error) => {
            return Glance {
                error: Some(error),
                ..Glance::default()
            }
        }
    };
    let busy = abraxas::busy(&place);
    Glance {
        where_: format!("{} · {}", place.multiverse, place.universe.name),
        needs_you: abraxas::needs_you(&place)
            .into_iter()
            .map(|item| item.title)
            .collect(),
        auto: abraxas::auto_accept(&place),
        sovereign: abraxas::sovereign(&place),
        busy,
        picture: draw::rgba(&abraxas::dashboard(&place, busy)).ok(),
        error: None,
    }
}

impl Glances {
    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(coming) = &self.coming {
            if let Ok(glance) = coming.try_recv() {
                if let Some((w, h, pixels)) = &glance.picture {
                    let image = egui::ColorImage::from_rgba_unmultiplied([*w, *h], pixels);
                    self.texture = Some(ctx.load_texture(
                        "abraxas-dashboard",
                        image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                self.now = Some(glance);
                self.coming = None;
            }
        }
        let due = self
            .at
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(8));
        if due && self.coming.is_none() {
            let (send, receive) = mpsc::channel();
            let wake = ctx.clone();
            std::thread::spawn(move || {
                let _ = send.send(look());
                wake.request_repaint();
            });
            self.coming = Some(receive);
            self.at = Some(Instant::now());
        }
    }
    fn refresh(&mut self) {
        self.at = None;
    }
}

pub(crate) fn fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [
        (
            "plex",
            &include_bytes!("../../kaos-system/assets/fonts/contour/plex-sans-regular.ttf")[..],
        ),
        (
            "plex-medium",
            &include_bytes!("../../kaos-system/assets/fonts/contour/plex-sans-medium.ttf")[..],
        ),
        (
            "inter",
            &include_bytes!("../../kaos-system/assets/fonts/contour/inter-tight-medium.ttf")[..],
        ),
        (
            "plex-mono",
            &include_bytes!("../../kaos-system/assets/fonts/contour/plex-mono-regular.ttf")[..],
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), egui::FontData::from_static(bytes));
    }
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "plex".into());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "plex-mono".into());
    fonts.families.insert(
        FontFamily::Name("display".into()),
        vec!["inter".into(), "plex".into()],
    );
    fonts.families.insert(
        FontFamily::Name("medium".into()),
        vec!["plex-medium".into(), "plex".into()],
    );
    ctx.set_fonts(fonts);
}

pub(crate) fn style(ctx: &egui::Context, k: Ink) {
    let mut visuals = if k.paper.r() > 128 {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    visuals.panel_fill = k.paper;
    visuals.window_fill = k.panel;
    visuals.extreme_bg_color = k.panel;
    visuals.faint_bg_color = k.sunk;
    visuals.override_text_color = Some(k.ink);
    visuals.hyperlink_color = k.info;
    visuals.selection.bg_fill = k.info.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0, k.info);
    for (widget, fill) in [
        (&mut visuals.widgets.inactive, k.panel),
        (&mut visuals.widgets.hovered, k.sunk),
        (&mut visuals.widgets.active, k.sunk),
        (&mut visuals.widgets.open, k.sunk),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0, k.rule);
        widget.fg_stroke = Stroke::new(1.0, k.ink);
        widget.rounding = Rounding::same(6.0);
    }
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, k.rule);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, k.ink);
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(12.0, 6.0);
        style
            .text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, FontId::proportional(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Small, FontId::proportional(12.0));
        style
            .text_styles
            .insert(egui::TextStyle::Monospace, FontId::monospace(12.5));
    });
}

fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

/// A Contour card: a panel on the paper, a hairline, a quiet mono signpost.
fn card<R>(ui: &mut egui::Ui, k: Ink, title: &str, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none()
        .fill(k.panel)
        .stroke(Stroke::new(1.0, k.rule))
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(title.to_uppercase())
                    .font(FontId::monospace(11.0))
                    .color(k.dim),
            );
            ui.add_space(6.0);
            body(ui)
        })
        .inner
}

fn primary(ui: &mut egui::Ui, k: Ink, text: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(k.paper).font(medium(14.0)))
            .fill(k.ink)
            .stroke(Stroke::NONE),
    )
    .clicked()
}

fn quiet(ui: &mut egui::Ui, text: &str, enabled: bool) -> bool {
    ui.add_enabled(enabled, egui::Button::new(text)).clicked()
}

/// A state chip: a coloured dot and a word.
fn chip(ui: &mut egui::Ui, k: Ink, colour: Color32, text: &str) {
    egui::Frame::none()
        .fill(k.panel)
        .stroke(Stroke::new(1.0, k.rule))
        .rounding(Rounding::same(14.0))
        .inner_margin(egui::Margin::symmetric(12.0, 5.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.5, colour);
                ui.label(RichText::new(text).font(medium(13.0)));
            });
        });
}

fn uptime(started: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let s = now.saturating_sub(started);
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m", s / 60),
        3600..=86_399 => format!("{}h {}m", s / 3600, s / 60 % 60),
        _ => format!("{}d {}h", s / 86_400, s / 3600 % 24),
    }
}

impl App {
    /// The window's whole frame, separate from eframe so a test can draw it.
    pub(crate) fn frame(&mut self, ctx: &egui::Context, k: Ink) {
        self.tick();
        self.glance.poll(ctx);
        if let Some(sending) = &self.glance.sending {
            if let Ok(result) = sending.try_recv() {
                self.notice = match result {
                    Ok(()) => "Test message sent: check Telegram.".into(),
                    Err(error) => format!("Test message failed: {error}"),
                };
                self.glance.sending = None;
            }
        }
        let snapshot = self.snapshot();
        let running = self.running();
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::none()
                    .fill(k.paper)
                    .inner_margin(egui::Margin::symmetric(24.0, 16.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Abraxas").font(display(26.0)));
                    ui.label(
                        RichText::new("on Telegram")
                            .font(display(26.0))
                            .color(k.dim),
                    );
                    ui.add_space(12.0);
                    let (colour, text) = if self.restart {
                        (k.amber, "Restarting".to_string())
                    } else if running {
                        let started = self.service.as_ref().map_or(0, |s| s.started);
                        let connected = snapshot
                            .status
                            .strip_prefix("Connected as ")
                            .map(|s| s.split(' ').next().unwrap_or(s).to_string());
                        let text = match connected {
                            Some(bot) => format!("Running · {bot} · up {}", uptime(started)),
                            None => snapshot.status.clone(),
                        };
                        (
                            if snapshot.status.starts_with("Reconnecting") {
                                k.amber
                            } else {
                                k.moss
                            },
                            text,
                        )
                    } else if snapshot.status.starts_with("Stopped:") {
                        (k.accent, snapshot.status.clone())
                    } else {
                        (k.dim, "Not running".to_string())
                    };
                    chip(ui, k, colour, &text);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if quiet(ui, "Stop", running && !self.restart) {
                            self.stop();
                        }
                        let label = if running {
                            "Restart"
                        } else {
                            "Start in background"
                        };
                        if primary(ui, k, label, self.probe.is_none() && !self.restart) {
                            self.start();
                        }
                    });
                });
            });
        egui::TopBottomPanel::bottom("notice")
            .frame(
                egui::Frame::none()
                    .fill(k.paper)
                    .inner_margin(egui::Margin::symmetric(24.0, 10.0)),
            )
            .show(ctx, |ui| {
                ui.label(RichText::new(&self.notice).color(k.dim));
            });
        egui::SidePanel::left("configuration")
            .resizable(false)
            .exact_width(380.0)
            .frame(
                egui::Frame::none()
                    .fill(k.paper)
                    .inner_margin(egui::Margin::symmetric(20.0, 18.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.settings(ui, k, running));
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(k.paper)
                    .inner_margin(egui::Margin::symmetric(20.0, 18.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("main")
                    .show(ui, |ui| self.overview(ui, k, &snapshot));
            });
    }

    fn settings(&mut self, ui: &mut egui::Ui, k: Ink, running: bool) {
        card(ui, k, "Bot", |ui| {
            for i in [0, 1] {
                ui.label(RichText::new(LABELS[i]).font(medium(13.0)));
                ui.add(
                    egui::TextEdit::singleline(&mut self.fields[i])
                        .password(i == 0)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                if quiet(ui, "Test / find IDs", self.probe.is_none()) {
                    self.test();
                }
                ui.hyperlink_to("@BotFather → /newbot", "https://t.me/BotFather");
            });
            ui.label(RichText::new("No approved users yet? Save: the bot starts and answers /start with your ID. Add it above, save, Restart.").small().color(k.dim));
        });
        ui.add_space(12.0);
        card(ui, k, "Where it works", |ui| {
            for (i, label) in LABELS.iter().enumerate().skip(2) {
                ui.label(RichText::new(*label).font(medium(13.0)));
                ui.add(
                    egui::TextEdit::singleline(&mut self.fields[i]).desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                if primary(ui, k, "Save", true) {
                    self.save();
                }
                if quiet(ui, "Reload", true) {
                    self.reload();
                }
            });
            if running {
                ui.label(
                    RichText::new("Saved changes apply on Restart.")
                        .small()
                        .color(k.dim),
                );
            }
        });
        ui.add_space(12.0);
        card(ui, k, "Background", |ui| {
            let mut autostart = self.autostart;
            if ui.checkbox(&mut autostart, "Start at login").changed() {
                self.toggle_autostart();
            }
            ui.label(RichText::new("The bot runs on its own: close this window and it keeps answering; open it again and it is here.").small().color(k.dim));
            if let Some(state) = self.service.as_ref().filter(|s| s.alive()) {
                ui.label(
                    RichText::new(format!("Process {}", state.pid))
                        .small()
                        .color(k.dim),
                );
            }
            if let Some(log) = self.service.as_ref().and_then(|s| s.log.clone()) {
                ui.label(
                    RichText::new(format!("Log: {}", log.display()))
                        .small()
                        .color(k.dim),
                );
            }
            if let Ok(path) = config::path() {
                ui.label(
                    RichText::new(format!("Settings: {}", path.display()))
                        .small()
                        .color(k.dim),
                );
            }
        });
    }

    fn overview(&mut self, ui: &mut egui::Ui, k: Ink, snapshot: &crate::runtime::Snapshot) {
        let running = snapshot.running;
        let mut look_again = false;
        card(ui, k, "Abraxas", |ui| match &self.glance.now {
            None => {
                ui.label(RichText::new("Reading the multiverse…").color(k.dim));
            }
            Some(Glance {
                error: Some(error), ..
            }) => {
                ui.label(RichText::new(error).color(k.accent));
            }
            Some(glance) => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&glance.where_).font(display(18.0)));
                    ui.add_space(8.0);
                    let (colour, text) = if glance.busy {
                        (k.amber, "Working")
                    } else {
                        (k.moss, "Listening")
                    };
                    chip(ui, k, colour, text);
                    if glance.sovereign {
                        chip(ui, k, k.accent, "Sovereign");
                    }
                });
                ui.add_space(6.0);
                let mut auto = glance.auto;
                let toggled = ui
                    .checkbox(&mut auto, "Auto-accept rites (every window shares this)")
                    .on_hover_text(
                        "Plans apply as they come; a plan that destroys work still asks.",
                    )
                    .changed();
                if toggled {
                    self.notice = match Place::find("")
                        .and_then(|place| abraxas::set_auto_accept(&place, auto))
                    {
                        Ok(()) => if auto {
                            "Auto-accept on in every window."
                        } else {
                            "Auto-accept off: plans wait for Apply."
                        }
                        .into(),
                        Err(error) => error,
                    };
                    look_again = true;
                }
                if glance.needs_you.is_empty() {
                    ui.label(RichText::new("Nothing needs you.").color(k.dim));
                } else {
                    ui.label(
                        RichText::new(format!(
                            "{} need{} you",
                            glance.needs_you.len(),
                            if glance.needs_you.len() == 1 { "s" } else { "" }
                        ))
                        .font(medium(14.0))
                        .color(k.accent),
                    );
                    for title in glance.needs_you.iter().take(4) {
                        ui.label(format!("•  {title}"));
                    }
                }
            }
        });
        if look_again {
            self.glance.refresh();
        }
        ui.add_space(12.0);
        card(ui, k, "What the bot sends for /dashboard", |ui| {
            match &self.glance.texture {
                Some(texture) => {
                    let width = ui.available_width().min(720.0);
                    ui.add(
                        egui::Image::new(texture)
                            .max_width(width)
                            .rounding(Rounding::same(6.0)),
                    );
                }
                None => {
                    ui.label(RichText::new("Drawing…").color(k.dim));
                }
            }
            ui.horizontal(|ui| {
                if quiet(ui, "Refresh", self.glance.coming.is_none()) {
                    self.glance.refresh();
                }
                let can_send = running && self.glance.sending.is_none();
                if quiet(ui, "Send a test message", can_send) {
                    let (send, receive) = mpsc::channel();
                    std::thread::spawn(move || {
                        let _ = send.send(crate::send(&[
                            "Abraxas is listening here. /dashboard shows the multiverse.".into(),
                        ]));
                    });
                    self.glance.sending = Some(receive);
                    self.notice = "Sending a test message to the approved users…".into();
                }
            });
        });
        ui.add_space(12.0);
        card(ui, k, "Jobs", |ui| {
            ui.horizontal(|ui| {
                if quiet(ui, "Cancel all", running && !snapshot.jobs.is_empty()) {
                    self.cancel("all");
                }
                if let Some(id) = self.selected_job.clone() {
                    if quiet(ui, "Refresh output", true) {
                        self.select_job(id.clone());
                    }
                    if quiet(ui, "Cancel selected", running) {
                        self.cancel(&id);
                    }
                }
            });
            if snapshot.jobs.is_empty() {
                ui.label(RichText::new("No jobs. Messages are Abraxas turns; /chat, /code and /run start jobs here.").color(k.dim));
            }
            egui::ScrollArea::vertical()
                .id_salt("jobs")
                .max_height(160.0)
                .show(ui, |ui| {
                    for job in snapshot.jobs.iter().rev() {
                        let colour = match job.status.as_str() {
                            "running" => k.amber,
                            "completed" => k.moss,
                            s if s.starts_with("failed") || s.starts_with("timed") => k.accent,
                            _ => k.dim,
                        };
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                            ui.painter().circle_filled(rect.center(), 3.5, colour);
                            let selected = self.selected_job.as_deref() == Some(&job.id);
                            if ui
                                .selectable_label(
                                    selected,
                                    RichText::new(format!(
                                        "{}  ·  {}  ·  {}",
                                        job.command, job.status, job.id
                                    ))
                                    .font(FontId::monospace(12.5)),
                                )
                                .clicked()
                            {
                                self.select_job(job.id.clone());
                            }
                        });
                    }
                });
            if self.selected_job.is_some() {
                ui.separator();
                egui::ScrollArea::both()
                    .id_salt("output")
                    .max_height(200.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&self.log).monospace()).selectable(true),
                        );
                    });
            }
        });
        ui.add_space(12.0);
        card(ui, k, "Activity", |ui| {
            if snapshot.events.is_empty() {
                ui.label(RichText::new("Nothing yet.").color(k.dim));
            }
            egui::ScrollArea::vertical()
                .id_salt("activity")
                .max_height(180.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for event in &snapshot.events {
                        ui.label(
                            RichText::new(event)
                                .font(FontId::monospace(12.0))
                                .color(k.dim),
                        );
                    }
                });
        });
    }
}

struct Window {
    app: App,
    ink: Ink,
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(400));
        self.app.frame(ctx, self.ink);
    }
}

pub fn visual() -> Result<(), String> {
    let app = App::new()?;
    let ink = Ink::current();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Abraxas on Telegram")
            .with_inner_size([1120.0, 780.0])
            .with_min_inner_size([860.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Abraxas on Telegram",
        options,
        Box::new(move |cc| {
            fonts(&cc.egui_ctx);
            style(&cc.egui_ctx, ink);
            Ok(Box::new(Window { app, ink }))
        }),
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{runtime::JobInfo, service};
    use kaos_universe::root::Root;

    /// egui's triangles, filled with vertex colours, the font atlas and any
    /// image textures: enough to show a person what the window draws.
    fn shot(
        ctx: &egui::Context,
        outputs: &[egui::FullOutput],
        last: egui::FullOutput,
        ground: Color32,
    ) -> Vec<u8> {
        let mut font: Option<(usize, usize, Vec<f32>)> = None;
        let mut images = std::collections::HashMap::new();
        for output in outputs.iter().chain(std::iter::once(&last)) {
            for (id, delta) in &output.textures_delta.set {
                match &delta.image {
                    egui::ImageData::Font(f) => match (&mut font, delta.pos) {
                        (Some((w, _, data)), Some([x, y])) => {
                            for row in 0..f.size[1] {
                                for col in 0..f.size[0] {
                                    data[(y + row) * *w + x + col] =
                                        f.pixels[row * f.size[0] + col];
                                }
                            }
                        }
                        _ => font = Some((f.size[0], f.size[1], f.pixels.clone())),
                    },
                    egui::ImageData::Color(image) if delta.pos.is_none() => {
                        images.insert(*id, (image.size[0], image.size[1], image.pixels.clone()));
                    }
                    _ => {}
                }
            }
        }
        let (aw, ah, atlas) = font.expect("fonts arrived");
        let screen = ctx.screen_rect();
        let (w, h) = (screen.width() as usize, screen.height() as usize);
        let base = [ground.r(), ground.g(), ground.b()].map(|c| c as f32 / 255.0);
        let mut canvas = vec![base; w * h];
        for clipped in ctx.tessellate(last.shapes, 1.0) {
            let egui::epaint::Primitive::Mesh(mesh) = clipped.primitive else {
                continue;
            };
            let clip = clipped.clip_rect;
            let is_font = mesh.texture_id == egui::TextureId::default();
            for tri in mesh.indices.chunks(3) {
                let v = [0, 1, 2].map(|k| &mesh.vertices[tri[k] as usize]);
                let xs = v.map(|v| v.pos.x);
                let ys = v.map(|v| v.pos.y);
                let lo_x = xs
                    .iter()
                    .copied()
                    .fold(f32::MAX, f32::min)
                    .max(clip.left())
                    .max(0.0);
                let hi_x = xs
                    .iter()
                    .copied()
                    .fold(f32::MIN, f32::max)
                    .min(clip.right())
                    .min(w as f32 - 1.0);
                let lo_y = ys
                    .iter()
                    .copied()
                    .fold(f32::MAX, f32::min)
                    .max(clip.top())
                    .max(0.0);
                let hi_y = ys
                    .iter()
                    .copied()
                    .fold(f32::MIN, f32::max)
                    .min(clip.bottom())
                    .min(h as f32 - 1.0);
                let area = (xs[1] - xs[0]) * (ys[2] - ys[0]) - (xs[2] - xs[0]) * (ys[1] - ys[0]);
                if hi_x < lo_x || hi_y < lo_y || area.abs() < 1e-6 {
                    continue;
                }
                for y in lo_y as usize..=hi_y as usize {
                    for x in lo_x as usize..=hi_x as usize {
                        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                        let w0 = ((xs[1] - px) * (ys[2] - py) - (xs[2] - px) * (ys[1] - py)) / area;
                        let w1 = ((xs[2] - px) * (ys[0] - py) - (xs[0] - px) * (ys[2] - py)) / area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                            continue;
                        }
                        let weights = [w0, w1, w2];
                        let mut c = [0.0f32; 4];
                        for (k, weight) in weights.into_iter().enumerate() {
                            for (ch, value) in v[k].color.to_array().into_iter().enumerate() {
                                c[ch] += value as f32 / 255.0 * weight;
                            }
                        }
                        let u: f32 = (0..3).map(|k| v[k].uv.x * weights[k]).sum();
                        let t: f32 = (0..3).map(|k| v[k].uv.y * weights[k]).sum();
                        if is_font {
                            let coverage = atlas[((t * ah as f32) as usize).min(ah - 1) * aw
                                + ((u * aw as f32) as usize).min(aw - 1)]
                            .powf(0.55);
                            c.iter_mut().for_each(|ch| *ch *= coverage);
                        } else if let Some((iw, ih, pixels)) = images.get(&mesh.texture_id) {
                            let texel = pixels[((t * *ih as f32) as usize).min(ih - 1) * iw
                                + ((u * *iw as f32) as usize).min(iw - 1)]
                            .to_array();
                            for (ch, value) in c.iter_mut().zip(texel) {
                                *ch *= value as f32 / 255.0;
                            }
                        }
                        let out = &mut canvas[y * w + x];
                        for k in 0..3 {
                            out[k] = c[k] + out[k] * (1.0 - c[3]);
                        }
                    }
                }
            }
        }
        let mut pixmap = resvg::tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
        for (n, px) in pixmap.pixels_mut().iter_mut().enumerate() {
            let [r, g, b] = canvas[n].map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8);
            *px = resvg::tiny_skia::PremultipliedColorU8::from_rgba(r, g, b, 255).unwrap();
        }
        pixmap.encode_png().unwrap()
    }

    #[test]
    fn window_shots() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-telegram-window-{}-{}",
            std::process::id(),
            kaos_universe::stamp()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Root::Project(dir.clone()).scoped(|| {
            for (name, k) in [("light", Ink::light()), ("dark", Ink::dark())] {
                for running in [true, false] {
                    let mut app = App::new().unwrap();
                    app.fields[0] = "123:abcdefghijklmnopqrstuvwxyz".into();
                    app.fields[1] = "42".into();
                    app.autostart = running;
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
                    app.service = Some(service::State {
                        pid: std::process::id(),
                        running,
                        status: if running { "Connected as @kaos_abraxas_bot".into() } else { "Stopped".into() },
                        events: ["@kaos_abraxas_bot listening for 1 approved user(s)", "Abraxas turn for 42", "Abraxas worked 0:16 for 42", "Started 42-17 · code", "42-17 · completed"].map(String::from).into(),
                        jobs: vec![JobInfo { id: "42-17".into(), chat: 42, command: "code".into(), status: "completed".into(), log: dir.join("none") }],
                        started: now - 3720,
                        at: now,
                        log: Some(dir.join("processes/telegram.log")),
                        restarted: String::new(),
                    });
                    app.notice = "The bot is running in the background (process 4242). Closing this screen leaves it running.".into();
                    let ctx = egui::Context::default();
                    fonts(&ctx);
                    style(&ctx, k);
                    // The look the worker thread would take, taken here so it
                    // reads the scratch multiverse.
                    let glance = look();
                    assert!(glance.error.is_none(), "{:?}", glance.error);
                    let (send, receive) = mpsc::channel();
                    send.send(glance).unwrap();
                    app.glance.coming = Some(receive);
                    app.glance.at = Some(Instant::now());
                    let input = || egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1120.0, 900.0))),
                        ..Default::default()
                    };
                    let mut outputs = Vec::new();
                    for _ in 0..3 {
                        app.read_at = Instant::now();
                        outputs.push(ctx.run(input(), |ctx| app.frame(ctx, k)));
                    }
                    assert!(app.glance.texture.is_some(), "the dashboard picture is on screen");
                    let last = outputs.pop().unwrap();
                    let png = shot(&ctx, &outputs, last, k.paper);
                    if let Ok(shots) = std::env::var("KAOS_TELEGRAM_SHOTS") {
                        std::fs::write(format!("{shots}/window-{name}-{}.png", if running { "running" } else { "stopped" }), png).unwrap();
                    }
                }
            }
        });
        std::fs::remove_dir_all(dir).unwrap();
    }
}
