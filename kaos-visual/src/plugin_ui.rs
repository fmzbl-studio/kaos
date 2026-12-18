//! One live surface per window. No Scheme execution on the paint thread.
use crate::Editor;
use eframe::egui::{self, Color32, Ui};
use kaos_plugin::{
    registry::Registry,
    ui::{Mount, Node, Surface},
    Manifest,
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Clone, PartialEq, Debug)]
struct Entry {
    id: String,
    title: String,
    scope: &'static str,
    source: String,
    warning: Option<String>,
}
fn discover(reg: &Registry) -> Result<Vec<Entry>, String> {
    let mut entries = vec![];
    for id in reg.names()? {
        if !reg.is_enabled(&id)? {
            continue;
        }
        let Ok(source) = reg.source(&id) else {
            continue;
        };
        if !source.contains("ui") {
            continue;
        }
        let Ok(m) = Manifest::parse(&source) else {
            continue;
        };
        if !m.hooks.get("ui").is_some_and(|h| h.params.len() == 2) {
            continue;
        }
        if let Some((title, _)) = m.pages.iter().find(|(_, hook)| *hook == "ui") {
            entries.push(Entry {
                scope: reg.scope(&id),
                warning: reg.collision_warning(&id),
                id,
                title: title.clone(),
                source,
            });
        }
    }
    Ok(entries)
}
fn invoke(reg: &Registry, entry: &Entry, event: &str, value: &str) -> Result<Surface, String> {
    let plugin = reg.load(&entry.id)?;
    if reg.scope(&entry.id) != entry.scope || plugin.source() != entry.source {
        return Err("Plugin changed. Reopen it before submitting.".into());
    }
    plugin.surface(event, value)
}

enum Reply {
    List(Result<Vec<Entry>, String>),
    View(Entry, Result<Surface, String>),
}
#[derive(Default)]
pub(super) struct Live {
    root: PathBuf,
    entries: Vec<Entry>,
    active: Option<Entry>,
    surface: Option<Surface>,
    pending: Option<mpsc::Receiver<Reply>>,
    scan: Option<Instant>,
    error: Option<String>,
    fields: BTreeMap<String, String>,
    event: Option<(String, String)>,
    link: Option<String>,
}
impl Live {
    fn close(&mut self) {
        self.active = None;
        self.surface = None;
        self.error = None;
        self.fields.clear();
        self.event = None;
    }
    fn open(&mut self, entry: Entry) {
        self.close();
        self.active = Some(entry);
        self.event = Some(("open".into(), String::new()));
    }
    fn receive(&mut self, reply: Reply) {
        match reply {
            Reply::List(Ok(list)) => {
                if let Some(active) = &self.active {
                    match list.iter().find(|e| e.id == active.id) {
                        None => self.close(),
                        Some(new) if active.scope != new.scope => {
                            self.close();
                            self.error = Some(
                                "Plugin scope changed. Reopen the plugin to use the selected copy."
                                    .into(),
                            );
                        }
                        Some(new) if active.source != new.source => self.open(new.clone()),
                        Some(new) => self.active = Some(new.clone()),
                    }
                }
                self.entries = list
            }
            Reply::List(Err(e)) => {
                self.close();
                self.entries.clear();
                self.error = Some(e)
            }
            Reply::View(entry, result) if self.active.as_ref() == Some(&entry) => match result {
                Ok(view) => {
                    self.surface = Some(view);
                    self.error = None
                }
                Err(e) => self.error = Some(e),
            },
            _ => {}
        }
    }
    fn poll(&mut self, ctx: &egui::Context, root: PathBuf) {
        if self.root != root {
            *self = Self {
                root,
                ..Default::default()
            }
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(reply) => {
                    self.pending = None;
                    self.receive(reply)
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(60));
                    return;
                }
                Err(_) => {
                    self.pending = None;
                    self.error = Some("Plugin worker stopped".into())
                }
            }
        }
        let request = self.active.clone().zip(self.event.take());
        if request.is_none() {
            let interval = Duration::from_secs(2);
            if let Some(wait) = self
                .scan
                .and_then(|last| interval.checked_sub(last.elapsed()))
            {
                ctx.request_repaint_after(wait);
                return;
            }
            self.scan = Some(Instant::now());
        }
        let root = self.root.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let reg = Registry::for_project(root);
            let reply = if let Some((entry, (event, value))) = request {
                let result = invoke(&reg, &entry, &event, &value);
                Reply::View(entry, result)
            } else {
                Reply::List(discover(&reg))
            };
            let _ = tx.send(reply);
            ctx.request_repaint();
        });
    }
    fn strip(&mut self, ctx: &egui::Context) {
        if self.entries.is_empty() && self.error.is_none() {
            return;
        }
        egui::TopBottomPanel::top("plugin strip").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if self.active.is_some() && ui.button("Back to Kaos").clicked() {
                    self.close()
                }
                for i in 0..self.entries.len() {
                    let entry = &self.entries[i];
                    let active = self.active.as_ref() == Some(entry);
                    if ui
                        .selectable_label(active, &entry.title)
                        .on_hover_text(format!("{} · {}", entry.id, entry.scope))
                        .clicked()
                    {
                        self.open(entry.clone())
                    }
                }
                if let Some(active) = &self.active {
                    if let Some(w) = &active.warning {
                        ui.colored_label(ui.visuals().warn_fg_color, w);
                    }
                    if ui.button("Refresh").clicked() {
                        self.event = Some(("open".into(), String::new()))
                    }
                    if self.pending.is_some() {
                        ui.spinner();
                    }
                }
                if let Some(e) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                    if ui.button("Dismiss").clicked() {
                        self.error = None
                    }
                }
            });
        });
    }
    fn draw(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let Some(view) = &self.surface else { return };
        let enabled = self.pending.is_none() && self.event.is_none();
        let mut painter = Painter {
            editor,
            fields: &mut self.fields,
            event: &mut self.event,
            link: &mut self.link,
            enabled,
        };
        egui::ScrollArea::vertical()
            .id_salt(("live", self.active.as_ref().map(|a| &a.id)))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                painter.children(ui, &view.children)
            });
    }
    pub(super) fn frame(&mut self, editor: &mut Editor, ctx: &egui::Context, ground: Color32) {
        self.poll(ctx, editor.plugin_root());
        self.strip(ctx);
        let mount = self.surface.as_ref().map(|v| v.mount);
        let mut show = |ui: &mut Ui| self.draw(ui, editor);
        match mount {
            Some(Mount::Left) => {
                egui::SidePanel::left("plugin left")
                    .resizable(true)
                    .show(ctx, &mut show);
            }
            Some(Mount::Right) => {
                egui::SidePanel::right("plugin right")
                    .resizable(true)
                    .show(ctx, &mut show);
            }
            Some(Mount::Top) => {
                egui::TopBottomPanel::top("plugin top")
                    .resizable(true)
                    .default_height(150.)
                    .show(ctx, &mut show);
            }
            Some(Mount::Bottom) => {
                egui::TopBottomPanel::bottom("plugin bottom")
                    .resizable(true)
                    .default_height(150.)
                    .show(ctx, &mut show);
            }
            Some(Mount::Window) => {
                egui::Window::new("Plugin")
                    .id(egui::Id::new("live window"))
                    .show(ctx, &mut show);
            }
            _ => {}
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(ground))
            .show(ctx, |ui| {
                if mount == Some(Mount::Workspace) {
                    self.draw(ui, editor)
                } else {
                    editor.workspace_content(ui)
                }
            });
        if let Some(target) = self.link.take() {
            self.close();
            match target.as_str() {
                "runs" => editor.open_runs(),
                "plugins" => editor.open_plugins(),
                "settings" => editor.open_settings(),
                "actions" => editor.open_actions(),
                _ => {}
            }
            ctx.request_repaint()
        }
        if self.event.is_some() {
            ctx.request_repaint()
        }
    }
}

struct Painter<'a> {
    editor: &'a mut Editor,
    fields: &'a mut BTreeMap<String, String>,
    event: &'a mut Option<(String, String)>,
    link: &'a mut Option<String>,
    enabled: bool,
}
impl Painter<'_> {
    fn children(&mut self, ui: &mut Ui, children: &[Node]) {
        for (index, child) in children.iter().enumerate() {
            ui.push_id(index, |ui| self.node(ui, child));
        }
    }
    fn node(&mut self, ui: &mut Ui, node: &Node) {
        match node {
            Node::Group(kind, items) => match kind.as_str() {
                "columns" if ui.available_width() >= 210. * items.len() as f32 => {
                    ui.columns(items.len(), |cols| {
                        for (col, item) in cols.iter_mut().zip(items) {
                            self.node(col, item)
                        }
                    });
                }
                "row" => {
                    ui.horizontal_wrapped(|ui| self.children(ui, items));
                }
                "card" => {
                    egui::Frame::group(ui.style()).show(ui, |ui| self.children(ui, items));
                }
                _ => {
                    ui.vertical(|ui| self.children(ui, items));
                }
            },
            Node::Text(kind, s) => {
                match kind.as_str() {
                    "heading" => ui.heading(s),
                    "code" => ui.monospace(s),
                    "small" => ui.small(s),
                    "strong" => ui.strong(s),
                    _ => ui.label(s),
                };
            }
            Node::Rule => {
                ui.separator();
            }
            Node::Color(rgb, s) => {
                ui.colored_label(Color32::from_rgb(rgb[0], rgb[1], rgb[2]), s);
            }
            Node::Progress(n, s) => {
                ui.add(egui::ProgressBar::new(*n as f32 / 100.).text(s));
            }
            Node::Button(e, s) => {
                if ui.add_enabled(self.enabled, egui::Button::new(s)).clicked() {
                    *self.event = Some((e.clone(), String::new()))
                }
            }
            Node::Copy(s, v) => {
                if ui.button(s).clicked() {
                    ui.ctx().copy_text(v.clone())
                }
            }
            Node::Link(target, s) => {
                if ui.link(s).clicked() {
                    *self.link = Some(target.clone())
                }
            }
            Node::Native => self.editor.workspace_content(ui),
            Node::Input(kind, e, h, s) => {
                let v = self.fields.entry(e.clone()).or_default();
                let edit = if kind == "input" {
                    egui::TextEdit::singleline(v)
                } else {
                    egui::TextEdit::multiline(v)
                };
                ui.add_enabled(
                    self.enabled,
                    edit.hint_text(h)
                        .char_limit(16384)
                        .desired_width(f32::INFINITY),
                );
                if ui.add_enabled(self.enabled, egui::Button::new(s)).clicked() {
                    *self.event = Some((e.clone(), std::mem::take(v)))
                }
            }
            Node::Chart(values) => {
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 72.),
                    egui::Sense::hover(),
                );
                let min = *values.iter().min().unwrap() as f64;
                let max = *values.iter().max().unwrap() as f64;
                let points = values
                    .iter()
                    .enumerate()
                    .map(|(i, n)| {
                        egui::pos2(
                            rect.left() + rect.width() * i as f32 / (values.len() - 1) as f32,
                            rect.bottom()
                                - rect.height() * ((*n as f64 - min) / (max - min).max(1.)) as f32,
                        )
                    })
                    .collect();
                ui.painter().add(egui::Shape::line(
                    points,
                    egui::Stroke::new(2., ui.visuals().hyperlink_color),
                ));
            }
        }
    }
}
