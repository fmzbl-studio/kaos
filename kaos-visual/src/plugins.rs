//! Project plugins inherit the user registry. Explicit Global mode manages it. Scheme values stay on the worker thread.
use crate::{
    kit,
    theme::{Ink, State},
    Editor, Pane,
};
use eframe::egui;
use kaos_plugin::{automation::Action, registry::Registry, Manifest};
use std::{collections::BTreeMap, path::PathBuf, sync::mpsc};

type Settings = BTreeMap<String, String>;

impl Editor {
    pub(super) fn open_plugins(&mut self) {
        let existing = self
            .tabs
            .iter()
            .find_map(|t| matches!(t.content, Pane::Plugins(_)).then_some(t.id));
        if let Some(id) = existing {
            self.tabs.select(id);
        } else {
            self.tabs.open("plugins", Pane::Plugins(Box::default()));
        }
        if let Some(Pane::Plugins(page)) = self.tabs.active_mut() {
            page.refresh = true;
        }
    }

    pub(super) fn plugin_root(&self) -> PathBuf {
        self.tabs
            .iter()
            .find_map(|t| match &t.content {
                Pane::Multiverse(studio) => Some(studio.root()),
                _ => None,
            })
            .or_else(|| self.abraxas.as_ref().map(|studio| studio.root()))
            .unwrap_or_else(kaos_universe::universe_dir)
            .join("plugins")
    }

    pub(super) fn plugins(&mut self, ui: &mut egui::Ui) {
        let root = self.plugin_root();
        if let Some(Pane::Plugins(page)) = self.tabs.active_mut() {
            if page.root != root {
                **page = Plugins {
                    root,
                    refresh: true,
                    ..Default::default()
                };
            }
            page.show(ui, self.ink);
        }
        self.dispatch_reviewed_operation(ui.ctx());
    }

    pub(super) fn dispatch_reviewed_operation(&mut self, ctx: &egui::Context) {
        let Some(tab) = self.tabs.active_id() else {
            return;
        };
        let Some(Pane::Plugins(page)) = self.tabs.get_mut(tab) else {
            return;
        };
        let Some((name, id)) = page.reviewed.take() else {
            return;
        };
        let registry = page.registry();
        let result = registry.and_then(|reg| self.run_plugin_operation(&reg, ctx, &name, &id));
        if let Some(Pane::Plugins(page)) = self.tabs.get_mut(tab) {
            page.start(ctx.clone(), Task::Refresh);
            match result {
                Ok(message) => page.notice = Some(message),
                Err(error) => page.error = Some(error),
            }
        }
    }
}

struct Form {
    title: String,
    hook: String,
    params: Vec<String>,
    named: bool,
}

struct Details {
    defaults: Settings,
    forms: Vec<Form>,
    summary: String,
    capabilities: String,
    declarations: Vec<String>,
    saves_state: bool,
}

impl From<Manifest> for Details {
    fn from(m: Manifest) -> Self {
        let caps = m.capabilities.into_iter().collect::<Vec<_>>();
        let summary = if m.pages.is_empty() {
            m.hooks.keys().cloned().collect::<Vec<_>>()
        } else {
            m.pages.keys().cloned().collect()
        }
        .join(", ");
        let mut forms = Vec::new();
        for (title, name) in &m.pages {
            if let Some(hook) = m.hooks.get(name) {
                forms.push(Form {
                    title: title.clone(),
                    hook: name.clone(),
                    params: hook.params.clone(),
                    named: true,
                });
            }
        }
        for (name, hook) in m.hooks {
            if !m.pages.values().any(|page| page == &name) {
                forms.push(Form {
                    title: format!("{name} ({})", hook.params.join(" ")),
                    hook: name,
                    params: hook.params,
                    named: false,
                });
            }
        }
        let declarations = m
            .schedules
            .into_iter()
            .map(|(hook, seconds)| format!("Schedule · {hook} every {seconds} s"))
            .chain(
                m.tools
                    .into_iter()
                    .map(|(hook, desc)| format!("Tool · {hook} · {desc}")),
            )
            .collect();
        Self {
            defaults: m.settings,
            saves_state: caps.iter().any(|cap| cap == "state"),
            declarations,
            forms,
            summary,
            capabilities: if caps.is_empty() {
                "None".into()
            } else {
                caps.join(", ")
            },
        }
    }
}
struct Configuration {
    saved: Settings,
    draft: Settings,
}

impl Configuration {
    fn new(saved: Settings) -> Self {
        Self {
            draft: saved.clone(),
            saved,
        }
    }

    fn overrides(&self, defaults: &Settings) -> Settings {
        self.draft
            .iter()
            .filter(|(key, value)| defaults.get(*key) != Some(*value))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }
}

struct Entry {
    configuration: Result<Configuration, String>,
    id: String,
    enabled: bool,
    bundled: bool,
    inherited: bool,
    warning: Option<String>,
    details: Result<Details, String>,
    actions: Result<Vec<Action>, String>,
}

// Starter sources share the file review path. Nothing executes on discovery.
const EXAMPLES: &[(&str, &str, &str)] = &[
    (
        "Commit Check",
        "Check Git titles against your own prefix and length limit.",
        include_str!("../../examples/plugins/commit-check.scm"),
    ),
    (
        "Change Impact",
        "Trace affected packages from a dependency graph.",
        include_str!("../../examples/plugins/change-impact.scm"),
    ),
    (
        "Test Shards",
        "Balance CI workers using measured test durations.",
        include_str!("../../examples/plugins/test-shards.scm"),
    ),
    (
        "Case Reducer",
        "Shrink a failing fixture by testing smaller candidates.",
        include_str!("../../examples/plugins/case-reducer.scm"),
    ),
    (
        "Route Lab",
        "Solve a delivery route. Try A1 and J1A9J9.",
        include_str!("../../examples/plugins/route-lab.scm"),
    ),
    (
        "Cell Studio",
        "Grow a pattern. Try rule 90 and 8 generations.",
        include_str!("../../examples/plugins/cell-studio.scm"),
    ),
    (
        "Incident Desk",
        "Record three failed checks and draft an investigation.",
        include_str!("../../examples/plugins/incident-desk.scm"),
    ),
    (
        "Invoice Review",
        "Queue one request per invoice reference.",
        include_str!("../../examples/plugins/invoice-review.scm"),
    ),
    (
        "Work Requests",
        "Let Abraxas propose runs for review.",
        include_str!("../../examples/plugins/work-requests.scm"),
    ),
    (
        "Shift Report",
        "Collect completed jobs for a daily report.",
        include_str!("../../examples/plugins/shift-report.scm"),
    ),
    (
        "Credit Budget",
        "Limit dispatch using remaining credit.",
        include_str!("../../examples/plugins/credit-budget.scm"),
    ),
];

enum Task {
    PreviewSource(String),
    CopySource(String),
    Configure(String, Settings),
    Tick,
    Decide(String, String, bool),
    Deliver(String, String, String),
    Source(String),
    Refresh,
    Restore,
    Check(PathBuf),
    CheckUpdate(String, PathBuf),
    Install(String),
    Replace(String),
    Enable(String, bool),
    Remove(String),
    Run(String, String, Vec<String>, bool),
}

enum Outcome {
    Configured(String, Settings),
    Source(String),
    List(Vec<Entry>),
    Preview(String, String, Details),
    Output(String),
    Notice(String),
}
type Reply = Result<Outcome, String>;

fn execute(reg: &Registry, task: Task) -> Reply {
    match task {
        Task::Configure(name, values) => {
            reg.configure(&name, values)?;
            let saved = reg.settings(&name)?;
            return Ok(Outcome::Configured(name, saved));
        }
        Task::Tick => {
            let messages = reg.tick()?;
            return Ok(Outcome::Notice(if messages.is_empty() {
                "No schedules due.".into()
            } else {
                messages.join("\n")
            }));
        }
        Task::Deliver(name, id, connector) => {
            kaos_universe::plugins::deliver(reg, &name, &id, &connector)?;
            return Ok(Outcome::Notice(format!("Delivered {id} to {connector}.")));
        }
        Task::Decide(name, id, approve) => {
            return reg.decide(&name, &id, approve).map(Outcome::Notice)
        }
        Task::Source(name) => return reg.source(&name).map(Outcome::Source),
        Task::Refresh => {}
        Task::Restore => {
            reg.restore_defaults()?;
        }
        Task::CheckUpdate(id, path) => {
            let preview = execute(reg, Task::Check(path))?;
            if let Outcome::Preview(_, name, _) = &preview {
                if *name != id {
                    return Err(format!("Expected a replacement for {id}, found {name}."));
                }
            }
            return Ok(preview);
        }
        Task::Check(file) => {
            let source =
                std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            return execute(reg, Task::PreviewSource(source));
        }
        Task::CopySource(name) => return execute(reg, Task::PreviewSource(reg.source(&name)?)),
        Task::PreviewSource(source) => {
            let manifest = kaos_plugin::check(&source)?;
            return Ok(Outcome::Preview(
                source,
                manifest.name.clone(),
                manifest.into(),
            ));
        }
        Task::Install(source) => reg.install(&source)?,
        Task::Replace(source) => reg.update(&source)?,
        Task::Enable(name, on) => reg.set_enabled(&name, on)?,
        Task::Remove(name) => reg.remove(&name)?,
        Task::Run(name, hook, args, lines) => {
            let plugin = reg.load(&name)?;
            let mut output = String::new();
            let mut invoke = |inputs: &[String]| -> Result<(), String> {
                let Some(text) = plugin.invoke_text(&hook, inputs, lines)? else {
                    return Ok(());
                };
                output.push_str(&text);
                output.push('\n');
                if output.len() > 1024 * 1024 {
                    return Err("Output exceeded 1 MiB".into());
                }
                Ok(())
            };
            if lines {
                for (index, line) in args[0].lines().enumerate() {
                    invoke(&[line.into()]).map_err(|e| format!("Line {}: {e}", index + 1))?;
                }
            } else {
                invoke(&args)?;
            }
            return Ok(Outcome::Output(output));
        }
    }
    Ok(Outcome::List(
        reg.entries()?
            .into_iter()
            .map(|(id, enabled, m)| Entry {
                configuration: if m
                    .as_ref()
                    .is_ok_and(|manifest| !manifest.settings.is_empty())
                {
                    reg.settings(&id).map(Configuration::new)
                } else {
                    Ok(Configuration::new(Settings::new()))
                },
                actions: reg.actions(&id),
                bundled: reg.is_bundled(&id),
                inherited: reg.inherited(&id),
                warning: reg.collision_warning(&id),
                id,
                enabled,
                details: m.map(Into::into),
            })
            .collect(),
    ))
}

struct Update {
    result: Reply,
    // A hook can queue an action even if a later line fails.
    actions: Vec<(String, Result<Vec<Action>, String>)>,
}

#[derive(Default)]
pub(super) struct Plugins {
    reviewed: Option<(String, String)>,
    notice: Option<String>,
    root: PathBuf,
    global: bool,
    entries: Vec<Entry>,
    refresh: bool,
    pending: Option<mpsc::Receiver<Update>>,
    path: String,
    preview: Option<(String, String, Details)>,
    focus_preview: bool,
    error: Option<String>,
    source: Option<String>,
    installing: bool,
    selected: String,
    confirm: bool,
    hook: usize,
    args: Vec<String>,
    lines: bool,
    output: Option<String>,
}

impl Plugins {
    fn registry(&self) -> Result<Registry, String> {
        let reg = Registry::for_project(&self.root);
        if self.global {
            reg.global_view()
        } else {
            Ok(reg)
        }
    }

    fn switch_scope(&mut self, global: bool) {
        let selected = self.selected.clone();
        *self = Self {
            root: self.root.clone(),
            selected,
            global,
            refresh: true,
            ..Default::default()
        };
    }

    fn start(&mut self, ctx: egui::Context, task: Task) {
        self.error = None;
        self.notice = None;
        if !matches!(task, Task::Decide(..) | Task::Source(_) | Task::Tick) {
            self.output = None;
        }
        self.confirm = false;
        self.installing = matches!(task, Task::Install(_) | Task::Replace(_));
        if matches!(
            task,
            Task::Check(_) | Task::CheckUpdate(..) | Task::PreviewSource(_)
        ) {
            self.preview = None;
        }
        let reg = match self.registry() {
            Ok(reg) => reg,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let changed = match &task {
            Task::Run(name, ..) | Task::Decide(name, ..) | Task::Deliver(name, ..) => {
                vec![name.clone()]
            }
            Task::Tick => self.entries.iter().map(|e| e.id.clone()).collect(),
            _ => vec![],
        };
        std::thread::spawn(move || {
            let result = execute(&reg, task);
            let actions = changed
                .into_iter()
                .map(|id| {
                    let items = reg.actions(&id);
                    (id, items)
                })
                .collect();
            let _ = tx.send(Update { result, actions });
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        let Some(rx) = &self.pending else { return };
        let result = match rx.try_recv() {
            Ok(update) => {
                for (id, actions) in update.actions {
                    if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
                        entry.actions = actions;
                    }
                }
                update.result
            }
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("Plugin worker stopped".into()),
        };
        self.pending = None;
        match result {
            Err(e) => self.error = Some(e),
            Ok(Outcome::Configured(id, saved)) => {
                if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
                    entry.configuration = Ok(Configuration::new(saved));
                    self.notice = Some(format!("Saved settings for {id}."));
                }
            }
            Ok(Outcome::Notice(text)) => self.notice = Some(text),
            Ok(Outcome::Source(text)) => self.source = Some(text),
            Ok(Outcome::Output(text)) => self.output = Some(text),
            Ok(Outcome::Preview(source, name, details)) => {
                self.focus_preview = true;
                self.preview = Some((source, name, details))
            }
            Ok(Outcome::List(mut entries)) => {
                // Background refreshes and enable/disable must not wipe an open form.
                for entry in &mut entries {
                    if let Some(old) = self
                        .entries
                        .iter()
                        .find(|old| old.id == entry.id && old.inherited == entry.inherited)
                    {
                        if let (Ok(current), Ok(previous)) =
                            (&mut entry.configuration, &old.configuration)
                        {
                            for (key, value) in &mut current.draft {
                                if let Some(edit) = previous
                                    .draft
                                    .get(key)
                                    .filter(|v| Some(*v) != previous.saved.get(key))
                                {
                                    value.clone_from(edit);
                                }
                            }
                        }
                    }
                }
                self.source = None;
                if self.installing {
                    if let Some((_, name, _)) = self.preview.take() {
                        self.selected = name;
                    }
                }
                if !entries.iter().any(|e| e.id == self.selected) {
                    self.selected = entries.first().map(|e| e.id.clone()).unwrap_or_default();
                }
                self.entries = entries;
                self.hook = 0;
                self.args.clear();
                self.lines = false;
            }
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, k: Ink) {
        self.poll();
        if self.refresh && self.pending.is_none() {
            self.refresh = false;
            self.start(ui.ctx().clone(), Task::Refresh);
        }
        let mut next = None;
        let width = ui.available_width().min(kit::READABLE);
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.set_width(width);
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.add_space(kit::space::XL);
                    ui.label(kit::title("Plugins", k, 26.));
                    let dirty=self.entries.iter().any(|e|e.configuration.as_ref().is_ok_and(|c|c.draft != c.saved));
                    ui.add_enabled_ui(!dirty && self.pending.is_none(), |ui| {
                        ui.horizontal(|ui| {
                            for (global,label) in [(false,"Project"),(true,"Global")] {
                                if ui.selectable_label(self.global == global,label).clicked() && self.global != global {
                                    self.switch_scope(global);
                                    ui.ctx().request_repaint();
                                }
                            }
                        });
                    });
                    if dirty { ui.label("Save or discard edits before switching scope."); }
                    if self.global {
                        ui.label("Global installations share settings, saved data and schedules across projects. Changes affect every project using this copy.");
                    } else {
                        ui.label("Project plugins take priority. Global plugins are available here unless a project copy has the same name.");
                    }
                    if let Ok(reg) = self.registry() {
                        ui.colored_label(k.mid, reg.path().display().to_string());
                    }
                    if self.pending.is_some() {
                        kit::spinner(ui);
                    }
                    if let Some(e) = &self.error {
                        ui.colored_label(k.danger, e);
                    }
                    ui.add_enabled_ui(self.pending.is_none(), |ui| {
                        next = self.controls(ui, k);
                    });
                });
            });
        });
        if let Some(task) = next {
            self.start(ui.ctx().clone(), task);
        }
    }

    fn controls(&mut self, ui: &mut egui::Ui, k: Ink) -> Option<Task> {
        let next = self.install_controls(ui, k);
        self.installed_list(ui, k);
        let manage = self.management(ui, k);
        let settings = self.configuration(ui, k);
        let test = self.hook_form(ui, k);
        let decision = self.action_review(ui, k);
        next.or(manage).or(settings).or(test).or(decision)
    }

    fn install_controls(&mut self, ui: &mut egui::Ui, k: Ink) -> Option<Task> {
        let mut next = None;
        ui.add_space(kit::space::M);
        ui.horizontal_wrapped(|ui| {
            if kit::primary(ui, k, "Choose file…").clicked() {
                if let Some(file) = rfd::FileDialog::new().pick_file() {
                    self.path = file.display().to_string();
                    next = Some(Task::Check(file));
                }
            }
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.path).hint_text("Path to a Scheme plugin"),
                )
                .changed()
            {
                self.preview = None;
            }
            if ui
                .add_enabled(!self.path.is_empty(), egui::Button::new("Check"))
                .clicked()
            {
                next = Some(Task::Check(self.path.clone().into()));
            }
            ui.hyperlink_to(
                "Browse plugin catalog",
                "https://github.com/fmzbl-studio/kaos-plugins",
            );
            if kit::quiet(ui, k, "Refresh").clicked() {
                next = Some(Task::Refresh);
            }
            if kit::quiet(ui, k, "Run due schedules").clicked() {
                next = Some(Task::Tick);
            }
            if !self.global && kit::quiet(ui, k, "Restore defaults").clicked() {
                next = Some(Task::Restore);
            }
        });
        ui.collapsing("Explore examples", |ui| {
            ui.label(
                "Choose an example to review its source and capabilities before installation.",
            );
            for &(title, description, source) in EXAMPLES {
                ui.horizontal_wrapped(|ui| {
                    if kit::quiet(ui, k, title).clicked() {
                        self.path.clear();
                        next = Some(Task::PreviewSource(source.to_owned()));
                    }
                    ui.label(description);
                });
            }
        });
        if let Some(text) = &self.notice {
            ui.label(text);
        }
        if let Some((source, name, d)) = &self.preview {
            ui.group(|ui| {
                if std::mem::take(&mut self.focus_preview){ui.scroll_to_cursor(Some(egui::Align::Min));}
                ui.strong(format!("Review plugin · {name}"));
                ui.label(format!("Capabilities · {}", d.capabilities));
                for declaration in &d.declarations {
                    ui.label(declaration);
                }
                for (key,value) in &d.defaults {ui.label(format!("Default · {key} = {value}"));}
                for form in &d.forms {
                    if form.named {
                        ui.label(&form.title);
                    }
                    ui.monospace(format!("{} ({})", form.hook, form.params.join(" ")));
                }
                ui.collapsing("Review source", |ui| {
                    ui.monospace(source);
                });
                if self.entries.iter().any(|e|&e.id==name && e.inherited) {
                    ui.colored_label(k.danger,"Name conflict. Installing a project copy overrides Global in this project, with separate settings and data.");
                    if kit::primary(ui,k,"Install project override").clicked() {
                        next=Some(Task::Install(source.clone()));
                    }
                } else if self.entries.iter().any(|e|&e.id==name && !e.bundled){
                    ui.label("Updating keeps state and pending actions. Review changes before replacing the installed source.");
                    if kit::primary(ui,k,"Update installed plugin").clicked(){
                        next=Some(Task::Replace(source.clone()));
                    }
                } else if kit::primary(ui, k, if self.global { "Install globally" } else { "Install" }).clicked() {
                    next = Some(Task::Install(source.clone()));
                }
            });
        }
        next
    }

    fn installed_list(&mut self, ui: &mut egui::Ui, k: Ink) {
        ui.add_space(kit::space::L);
        kit::section(
            ui,
            k,
            "Installed",
            &format!("{} plugins", self.entries.len()),
        );
        if self.entries.is_empty() && self.pending.is_none() {
            ui.label("Choose a Scheme file to check and install, or restore the bundled plugins.");
        }
        for entry in &self.entries {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(self.selected == entry.id, &entry.id)
                    .clicked()
                {
                    self.source = None;
                    self.selected = entry.id.clone();
                    self.confirm = false;
                    self.hook = 0;
                    self.lines = false;
                    self.args.clear();
                    self.output = None;
                    self.error = None;
                }
                if entry
                    .configuration
                    .as_ref()
                    .is_ok_and(|c| c.draft != c.saved)
                {
                    kit::badge(ui, k, State::Warning, "Unsaved");
                }
                if entry.details.is_err() {
                    kit::badge(ui, k, State::Danger, "Broken");
                }
                if entry.enabled {
                    kit::badge(ui, k, State::Success, "Enabled");
                } else {
                    kit::badge(ui, k, State::Info, "Disabled");
                }
                ui.colored_label(
                    k.mid,
                    if entry.bundled {
                        "Bundled"
                    } else if entry.inherited || self.global {
                        "Global"
                    } else {
                        "Project"
                    },
                );
                if entry.warning.is_some() {
                    kit::badge(ui, k, State::Warning, "Name conflict");
                }
                if let Ok(actions) = &entry.actions {
                    let pending = actions.iter().filter(|a| a.status == "pending").count();
                    if pending > 0 {
                        kit::badge(ui, k, State::Warning, &format!("{pending} pending"));
                    }
                }
                if let Ok(details) = &entry.details {
                    ui.colored_label(k.mid, &details.summary);
                }
            });
            if let Some(message) = &entry.warning {
                ui.colored_label(k.danger, message);
            }
        }
    }

    fn management(&mut self, ui: &mut egui::Ui, k: Ink) -> Option<Task> {
        let mut next = None;
        let entry = self.entries.iter().find(|e| e.id == self.selected)?;
        ui.add_space(kit::space::L);
        kit::rule(ui, k);
        if entry.inherited {
            ui.label(kit::title(&entry.id, k, 21.));
            ui.label("This plugin uses Global settings and data. Switch to Global to manage it or review actions.");
            if kit::quiet(ui, k, "Review a project copy").clicked() {
                return Some(Task::CopySource(entry.id.clone()));
            }
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(kit::title(&entry.id, k, 21.));
            if kit::quiet(ui, k, if entry.enabled { "Disable" } else { "Enable" }).clicked() {
                next = Some(Task::Enable(entry.id.clone(), !entry.enabled));
            }
            if !entry.bundled && kit::quiet(ui, k, "Update from file…").clicked() {
                if let Some(file) = rfd::FileDialog::new().pick_file() {
                    self.path = file.display().to_string();
                    next = Some(Task::CheckUpdate(entry.id.clone(), file));
                }
            }
            if self.source.is_some() {
                if kit::quiet(ui, k, "Hide source").clicked() {
                    self.source = None;
                }
            } else if kit::quiet(ui, k, "View source").clicked() {
                next = Some(Task::Source(entry.id.clone()));
            }
            if kit::quiet(ui, k, "Remove").clicked() {
                self.confirm = true;
            }
        });
        if let Some(source) = &self.source {
            if ui.button("Copy source").clicked() {
                ui.ctx().copy_text(source.clone());
            }
            egui::ScrollArea::both().max_height(260.).show(ui, |ui| {
                ui.monospace(source);
            });
        }
        if self.confirm {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    k.danger,
                    if self.global {
                        format!("Remove {} from Global for all projects?", entry.id)
                    } else if entry.warning.is_some() {
                        format!("Remove {} and reveal the global copy?", entry.id)
                    } else {
                        format!("Remove {} from this project?", entry.id)
                    },
                );
                if ui.button("Confirm removal").clicked() {
                    next = Some(Task::Remove(entry.id.clone()));
                }
                if ui.button("Cancel").clicked() {
                    self.confirm = false;
                }
            });
        }
        next
    }

    fn configuration(&mut self, ui: &mut egui::Ui, k: Ink) -> Option<Task> {
        let entry = self.entries.iter_mut().find(|e| e.id == self.selected)?;
        if entry.inherited {
            return None;
        }
        let defaults = &entry.details.as_ref().ok()?.defaults;
        if defaults.is_empty() {
            return None;
        }
        let config = match &mut entry.configuration {
            Ok(config) => config,
            Err(error) => {
                ui.colored_label(k.danger, format!("Could not load settings · {error}"));
                return None;
            }
        };
        let mut task = None;
        ui.add_space(kit::space::M);
        kit::section(
            ui,
            k,
            "Configuration",
            if self.global {
                "Shared across projects"
            } else {
                "Saved for this project"
            },
        );
        for (key, value) in &mut config.draft {
            let default = defaults.get(key).map(String::as_str).unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                ui.strong(key);
                ui.colored_label(k.mid, format!("Default · {default}"));
            });
            ui.add(
                egui::TextEdit::singleline(value)
                    .id(egui::Id::new(("plugin-setting", &entry.id, key)))
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(kit::space::S);
        }
        let changed = config.draft != config.saved;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled_ui(changed, |ui| kit::primary(ui, k, "Save settings"))
                .inner
                .clicked()
            {
                task = Some(Task::Configure(
                    entry.id.clone(),
                    config.overrides(defaults),
                ));
            }
            if ui
                .add_enabled(changed, egui::Button::new("Discard edits"))
                .clicked()
            {
                config.draft.clone_from(&config.saved);
            }
            if ui
                .add_enabled(config.draft != *defaults, egui::Button::new("Use defaults"))
                .clicked()
            {
                config.draft.clone_from(defaults);
            }
        });
        if changed {
            ui.colored_label(
                k.mid,
                "Save to apply your edits. Hooks still use the saved values.",
            );
        }
        ui.add_space(kit::space::M);
        task
    }

    fn action_review(&mut self, ui: &mut egui::Ui, k: Ink) -> Option<Task> {
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.id == self.selected)?;
        if entry.inherited {
            return None;
        }
        let actions = match &entry.actions {
            Ok(actions) if actions.is_empty() => return None,
            Ok(actions) => actions,
            Err(error) => {
                ui.colored_label(k.danger, format!("Could not read actions · {error}"));
                return None;
            }
        };
        let mut next = None;
        let pending = actions.iter().filter(|a| a.status == "pending").count();
        if pending > 0 {
            kit::section(ui, k, "Review actions", &format!("{pending} pending"));
            ui.label("Review the request before approving. Approval records your decision for the connector. It does not send anything.");
            for action in actions.iter().filter(|a| a.status == "pending") {
                ui.push_id((&entry.id, &action.id), |ui| {
                    ui.group(|ui| {
                        ui.strong(&action.connector);
                        ui.colored_label(
                            k.mid,
                            format!(
                                "{} · {} · {}",
                                action.hook,
                                crate::timestamp::seconds(action.created),
                                action.id
                            ),
                        );
                        ui.add(
                            egui::Label::new(egui::RichText::new(&action.payload).monospace())
                                .wrap(),
                        );
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(entry.enabled, egui::Button::new("Approve"))
                                .clicked()
                            {
                                next =
                                    Some(Task::Decide(entry.id.clone(), action.id.clone(), true));
                            }
                            if kit::quiet(ui, k, "Reject").clicked() {
                                next =
                                    Some(Task::Decide(entry.id.clone(), action.id.clone(), false));
                            }
                        });
                    });
                });
            }
        }
        for action in actions.iter().filter(|a| a.status == "approved") {
            ui.push_id((&entry.id, &action.id), |ui| {
                ui.group(|ui| {
                    let app = action.connector == "kaos-app";
                    if app {
                        ui.strong("Approved Kaos operation");
                    } else {
                        ui.strong(format!("Approved request to {}", action.connector));
                    }
                    ui.colored_label(k.mid, format!("{} · {}", action.hook, action.id));
                    ui.add(
                        egui::Label::new(egui::RichText::new(&action.payload).monospace()).wrap(),
                    );
                    if ui
                        .add_enabled(
                            entry.enabled,
                            egui::Button::new(if app {
                                "Run reviewed operation"
                            } else {
                                "Send via HTTPS"
                            }),
                        )
                        .clicked()
                    {
                        if app {
                            self.reviewed = Some((entry.id.clone(), action.id.clone()));
                        } else {
                            next = Some(Task::Deliver(
                                entry.id.clone(),
                                action.id.clone(),
                                action.connector.clone(),
                            ));
                        }
                    }
                });
            });
        }
        if pending < actions.len() {
            kit::section(ui, k, "Recent actions", "Latest 10");
            for action in actions
                .iter()
                .rev()
                .filter(|a| a.status != "pending")
                .take(10)
            {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&action.connector);
                    ui.label(&action.status);
                    ui.colored_label(
                        k.mid,
                        format!(
                            "{} · {} · {}",
                            action.hook,
                            crate::timestamp::seconds(action.decided.unwrap_or(action.created)),
                            action.id
                        ),
                    );
                });
            }
        }
        ui.add_space(kit::space::L);
        next
    }

    fn hook_form(&mut self, ui: &mut egui::Ui, k: Ink) -> Option<Task> {
        let mut next = None;
        let entry = self.entries.iter().find(|e| e.id == self.selected)?;
        let d = match &entry.details {
            Ok(d) => d,
            Err(e) => {
                ui.colored_label(k.danger, e);
                return next;
            }
        };
        ui.label(format!("Capabilities · {}", d.capabilities));
        for declaration in &d.declarations {
            ui.label(declaration);
        }
        if d.saves_state {
            ui.colored_label(k.mid, "Running a hook can change this plugin’s saved data.");
        }
        ui.add_space(kit::space::M);
        if d.forms.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                for (i, form) in d.forms.iter().enumerate() {
                    if ui.selectable_label(self.hook == i, &form.title).clicked() {
                        self.hook = i;
                        self.lines = false;
                        self.args.clear();
                        self.output = None;
                        self.error = None;
                    }
                }
            });
        }
        let form = d.forms.get(self.hook)?;
        let hook = &form.hook;
        let params = &form.params;
        if form.named || d.forms.len() == 1 {
            ui.add_space(kit::space::S);
            ui.label(kit::title(&form.title, k, 19.));
        }
        ui.colored_label(
            k.mid,
            if hook == "gate-charge" {
                "Enter the charge and remaining balance in whole cents."
            } else {
                "Enter text for each argument. Review requested actions below."
            },
        );
        if params.len() == 1 {
            ui.checkbox(&mut self.lines, "Run once per line and skip #f results");
        }
        self.args.resize(params.len(), String::new());
        for (param, arg) in params.iter().zip(&mut self.args) {
            ui.label(param);
            ui.add(
                egui::TextEdit::multiline(arg)
                    .desired_rows(if self.lines { 5 } else { 1 })
                    .desired_width(f32::INFINITY),
            );
        }
        if ui
            .add_enabled_ui(entry.enabled, |ui| {
                kit::primary(ui, k, if form.named { "Run" } else { "Run hook" })
            })
            .inner
            .clicked()
        {
            next = Some(Task::Run(
                entry.id.clone(),
                hook.clone(),
                self.args.clone(),
                self.lines,
            ));
        }
        if !entry.enabled {
            ui.colored_label(k.mid, "Enable this plugin to run its hooks.");
        }
        if let Some(output) = &self.output {
            ui.horizontal(|ui| {
                ui.strong("Result");
                if ui.button("Copy").clicked() {
                    ui.ctx().copy_text(output.clone());
                }
            });
            if output.is_empty() {
                ui.label("No output");
            } else {
                ui.monospace(output);
            }
        }
        ui.add_space(kit::space::XL);
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> (PathBuf, Registry) {
        let root = std::env::temp_dir().join(format!(
            "kaos-visual-plugins-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let registry = Registry::new(root.join("plugins"));
        (root, registry)
    }

    #[test]
    fn project_and_global_lists_show_a_collision_and_clear_it_on_removal() {
        let (root, _) = scratch();
        let local = Registry::layered(root.join("project"), root.join("global"));
        let global = local.global_view().unwrap();
        let src = r#"(plugin "labels" (hook run () "here"))"#;
        let entry = |reg: &Registry| {
            let Outcome::List(rows) = execute(reg, Task::Refresh).unwrap() else {
                panic!()
            };
            rows.into_iter().find(|e| e.id == "labels").unwrap()
        };
        global.install(src).unwrap();
        assert!(entry(&local).inherited);
        local.install(src).unwrap();
        assert!(!entry(&local).inherited);
        assert!(entry(&local).warning.is_some());
        assert!(entry(&global).warning.is_some());
        local.remove("labels").unwrap();
        assert!(entry(&local).warning.is_none());
        let mut page = Plugins {
            root: root.join("project"),
            selected: "labels".into(),
            confirm: true,
            output: Some("private".into()),
            ..Default::default()
        };
        page.switch_scope(true);
        assert!(page.global && page.refresh && !page.confirm && page.output.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn examples_preview_without_installing_or_running() {
        let (root, registry) = scratch();
        for &(_, _, source) in EXAMPLES {
            let Outcome::Preview(checked, name, _) =
                execute(&registry, Task::PreviewSource(source.to_owned())).unwrap()
            else {
                panic!("expected source review")
            };
            assert_eq!(checked, source);
            assert!(registry.source(&name).is_err());
        }
        assert!(registry.entries().unwrap().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn configuration_form_edits_saves_and_resets_an_installed_plugin() {
        let (root, registry) = scratch();
        let source =
            r#"(plugin "greet" (setting "prefix" "Hi") (hook run () (kaos/setting "prefix")))"#;
        let Outcome::List(entries) = execute(&registry, Task::Install(source.into())).unwrap()
        else {
            panic!()
        };
        let mut page = Plugins {
            entries,
            selected: "greet".into(),
            ..Default::default()
        };
        let ctx = crate::test_context();
        let ink = Ink::load();
        let mut frame = |events: Vec<egui::Event>| {
            let mut task = None;
            let out = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        task = page.configuration(ui, ink);
                    });
                },
            );
            let save = out.shapes.into_iter().find_map(|shape| match shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == "Save settings" => {
                    Some(egui::Rect::from_min_size(text.pos, text.galley.size()).center())
                }
                _ => None,
            });
            (task, save)
        };
        frame(vec![]);
        ctx.memory_mut(|m| m.request_focus(egui::Id::new(("plugin-setting", "greet", "prefix"))));
        let (_, save) = frame(vec![egui::Event::Text("!".into())]);
        let pos = save.expect("save control rendered");
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), click(true)]);
        let (task, _) = frame(vec![click(false)]);
        let Outcome::Configured(id, settings) =
            execute(&registry, task.expect("save click")).unwrap()
        else {
            panic!()
        };
        assert!(settings["prefix"].contains('!'));
        let Outcome::Output(output) = execute(
            &registry,
            Task::Run(id.clone(), "run".into(), vec![], false),
        )
        .unwrap() else {
            panic!()
        };
        assert_eq!(output.trim(), settings["prefix"]);
        execute(&registry, Task::Configure(id.clone(), Settings::new())).unwrap();
        assert_eq!(registry.settings(&id).unwrap()["prefix"], "Hi");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reviewed_plugin_operation_reaches_window_once() {
        crate::tests::scratch_session_store();
        let (root, registry) = scratch();
        let name = "window-request";
        registry
            .install(
                r#"(plugin "window-request"
            (capability app)
            (hook request (payload) (kaos/app payload)))"#,
            )
            .unwrap();
        let id = registry
            .load(name)
            .unwrap()
            .invoke_text("request", &[r#"{"op":"window.show"}"#.into()], false)
            .unwrap()
            .unwrap();
        let mut editor = Editor::new(crate::Mandala::new());
        let ctx = crate::test_context();
        assert!(editor
            .run_plugin_operation(&registry, &ctx, name, &id)
            .is_err());
        registry.decide(name, &id, true).unwrap();
        let result = editor
            .run_plugin_operation(&registry, &ctx, name, &id)
            .unwrap();
        assert_eq!(result, r#"{"visible":true}"#);
        assert_eq!(registry.actions(name).unwrap()[0].status, "delivered");
        assert!(editor
            .run_plugin_operation(&registry, &ctx, name, &id)
            .is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn workflow_requests_remain_pending_until_reviewed() {
        let (root, registry) = scratch();
        let source = r#"(plugin "receipts"
            (page "Send invoice" request)
            (capability propose)
            (hook request (body) (kaos/propose "accounting" body)))"#;
        execute(&registry, Task::Install(source.into())).unwrap();
        let name = "receipts".to_string();
        let Outcome::Output(id) = execute(
            &registry,
            Task::Run(
                name.clone(),
                "request".into(),
                vec!["Invoice 123".into()],
                false,
            ),
        )
        .unwrap() else {
            panic!()
        };
        let Outcome::List(entries) = execute(&registry, Task::Refresh).unwrap() else {
            panic!()
        };
        let actions = entries[0].actions.as_ref().unwrap();
        assert_eq!(actions.len(), 1);
        let action = &actions[0];
        assert_eq!(action.id, id.trim());
        assert_eq!(action.status, "pending");
        assert_eq!(action.connector, "accounting");
        assert_eq!(action.payload, "Invoice 123");
        assert!(matches!(
            execute(
                &registry,
                Task::Decide(name.clone(), action.id.clone(), false)
            )
            .unwrap(),
            Outcome::Notice(_)
        ));
        assert_eq!(registry.actions(&name).unwrap()[0].status, "rejected");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preview_install_test_toggle_and_remove() {
        let (root, registry) = scratch();
        let path = root.join("test.scm");
        let source = r#"(plugin "echo" (page "Echo text" run) (hook run (line) (if (equal? line "skip") #f line)))"#;
        std::fs::write(&path, source).unwrap();
        let Outcome::Preview(checked, name, _) = execute(&registry, Task::Check(path)).unwrap()
        else {
            panic!()
        };
        assert!(registry.list().unwrap().is_empty());
        let Outcome::List(entries) = execute(&registry, Task::Install(checked)).unwrap() else {
            panic!()
        };
        assert_eq!(entries[0].id, name);
        let details = entries[0].details.as_ref().unwrap();
        assert_eq!(details.forms.len(), 1);
        assert_eq!(details.forms[0].hook, "run");
        assert_eq!(details.forms[0].title, "Echo text");
        assert_eq!(details.forms[0].params, ["line"]);
        assert!(matches!(
            execute(&registry, Task::Tick).unwrap(),
            Outcome::Notice(_)
        ));
        let test = || {
            Task::Run(
                name.clone(),
                "run".into(),
                vec!["first\nskip\nlast".into()],
                true,
            )
        };
        let Outcome::Output(out) = execute(&registry, test()).unwrap() else {
            panic!()
        };
        assert_eq!(out, "first\nlast\n");
        execute(&registry, Task::Enable(name.clone(), false)).unwrap();
        assert!(execute(&registry, test()).is_err());
        execute(&registry, Task::Remove(name)).unwrap();
        assert!(registry.list().unwrap().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}
